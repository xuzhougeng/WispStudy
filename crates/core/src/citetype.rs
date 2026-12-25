//! A paper cited by typing in a manuscript: `@` and a few letters of an author, a title or a year, and the paper taken
//! from the list the window offers becomes a citation where the `@` stands. What is typed is read here (`typing`), and
//! what it becomes (`put`), as one change of the text: the same citation 引用 writes, so one typed right behind another
//! joins its group (`cite::joins`), and one typed after the mark that ends a sentence goes before that mark
//! (`citeplace::place_for`). Which papers are offered is `mention::matching_ranked`'s to say, as in a question.

use crate::cite;
use crate::citeplace;
use crate::manuscript::Format;
use crate::mention::QUERY_MAX;
use std::ops::Range;

/// The `@` being typed before the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typing {
    /// From the `@` to the caret.
    pub at: Range<usize>,
    /// It stands in a citation's brackets already (`[@Zhang2024; @li`, or `[@li` typed as the text has it): the key
    /// alone goes there, not another pair of brackets.
    pub inside: bool,
}

/// The change that puts a paper's citation where its `@` was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Put {
    pub range: Range<usize>,
    pub text: String,
    /// Where the caret goes, in the text as changed.
    pub caret: usize,
}

/// The `@` being typed before the caret of a manuscript: from it to the caret, on one line and at most `QUERY_MAX`
/// characters. Not an address (`a@b.com`), nor an `@` that is escaped or code (`\@`, `` `@ ``), nor one with a blank
/// after it (`5 µM @ 20 °C`): nothing is being looked for there.
pub fn typing(text: &str, caret: usize, format: Format) -> Option<Typing> {
    let before = text.get(..caret)?;
    let start = before.char_indices().rev().take(QUERY_MAX + 1).take_while(|(_, c)| !matches!(c, '\n' | '[' | ']')).find(|(_, c)| *c == '@')?.0;
    if before[start + 1..].starts_with(char::is_whitespace) { return None }
    let line = &before[before[..start].rfind('\n').map_or(0, |at| at + 1)..start];
    if line.chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '\\' | '`')) { return None }
    // Open brackets that hold a citation, or nothing yet: `[1, 2) @` is words.
    let open = line.rfind('[').map(|at| &line[at + 1..]).filter(|held| !held.contains(']'));
    let inside = format == Format::Markdown && open.is_some_and(|held| matches!(held, "" | "-") || held.starts_with('@') || held.starts_with("-@"));
    // LaTeX cites by a command: an `@` in its brackets is an argument's (`\begin{tabular}[@…`).
    if format == Format::Tex && open == Some("") { return None }
    Some(Typing { at: start..caret, inside })
}

/// What the `@` typed at `typing` becomes when the paper cited by `key` is taken for it.
pub fn put(text: &str, typing: &Typing, key: &str, format: Format) -> Put {
    let Range { start, end } = typing.at;
    let rest = &text[end..];
    if typing.inside {
        // The brackets are closed when their end comes before another's beginning on the line; the caret goes past it where it is next.
        let closed = rest.find([']', '[', '\n']).is_some_and(|at| rest[at..].starts_with(']'));
        let text = if closed { format!("@{key}") } else { format!("@{key}]") };
        let caret = start + text.len() + usize::from(rest.starts_with(']'));
        return Put { range: start..end, text, caret };
    }
    let written = format.cited(cite::written(key));
    let spot = citeplace::place_for(&format!("{}{rest}", &text[..start]), start, &written).unwrap_or(start);
    // The mark the citation goes before, and what stood between it and the `@`.
    let mark = &text[spot..start];
    let (from, cited) = match cite::joins(text, spot, key).filter(|_| format == Format::Markdown) {
        // The blank typed to part the `@` from the group goes with it.
        Some((close, there)) => (close, if there { "]".to_string() } else { format!("; @{key}]") }),
        None => (spot, format!("{}{written}", citeplace::gap(&text[..spot]))),
    };
    let put = format!("{cited}{mark}");
    Put { range: from..end, caret: from + put.len(), text: put }
}

/// `put` for a software taken by its name (`software::Found`): the name is a word of the sentence, so it stays, with
/// the citation behind it (`用 @fas` becomes `用 fastp [@Chen2025]`). Written right before the `@` already, or cited
/// within brackets, the citation alone is put.
pub fn put_named(text: &str, typing: &Typing, name: &str, key: &str, format: Format) -> Put {
    let Range { start, end } = typing.at;
    let before = text[..start].trim_end_matches(' ');
    let named = before.len().checked_sub(name.len()).and_then(|at| Some((before.get(..at)?, before.get(at..)?))).is_some_and(|(rest, last)| last.eq_ignore_ascii_case(name) && !rest.ends_with(|c: char| c.is_ascii_alphanumeric()));
    if typing.inside || named { return put(text, typing, key, format) }
    let name = if format == Format::Tex { name.replace('_', "\\_") } else { name.to_string() };
    let put = format!("{name}{}{}", citeplace::gap(&name), format.cited(cite::written(key)));
    Put { range: start..end, caret: start + put.len(), text: put }
}

/// Where the `@…` that was typed at `at` stands now, the text having been written on in since: there, or else the
/// nearest place that reads the same. None when it is gone.
pub fn still(text: &str, typed: &str, at: usize) -> Option<Range<usize>> {
    let start = text.match_indices(typed).map(|(start, _)| start).min_by_key(|start| start.abs_diff(at))?;
    Some(start..start + typed.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with the paper `Li2019` taken for the `@` typed before `|`, the caret as `|` again.
    fn taken_in(format: Format, text: &str) -> Option<String> {
        let caret = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        let put = put(&text, &typing(&text, caret, format)?, "Li2019", format);
        let mut now = text;
        now.replace_range(put.range, &put.text);
        now.insert(put.caret, '|');
        Some(now)
    }

    fn taken(text: &str) -> String {
        taken_in(Format::Markdown, text).unwrap()
    }

    #[test]
    fn a_paper_typed_after_an_at_is_cited_there() {
        assert_eq!(taken("Roots sense it @li| and grow."), "Roots sense it [@Li2019]| and grow.");
        assert_eq!(taken("根系能感知压实@李 根|，并"), "根系能感知压实[@Li2019]|，并");
        assert_eq!(taken("@|"), "[@Li2019]|");
        // A blank after Latin letters where none was typed.
        assert_eq!(taken("(HSCs)@li|"), "(HSCs) [@Li2019]|");
        assert_eq!(taken("(see @li|)"), "(see [@Li2019]|)");
        // The years and names in the line above are not it.
        assert_eq!(taken("a@b.com\n@2019|"), "a@b.com\n[@Li2019]|");
    }

    #[test]
    fn one_typed_behind_a_citation_joins_it() {
        assert_eq!(taken("Roots [@Zhang2024] @li| grow."), "Roots [@Zhang2024; @Li2019]| grow.");
        assert_eq!(taken("根系[@Zhang2024]@li|。"), "根系[@Zhang2024; @Li2019]|。");
        // Cited there already: once is enough.
        assert_eq!(taken("根系[@Li2019, p. 5]@li|。"), "根系[@Li2019, p. 5]|。");
    }

    #[test]
    fn one_typed_after_the_end_of_a_sentence_goes_before_its_mark() {
        assert_eq!(taken("已有研究报道了这一现象。@li|"), "已有研究报道了这一现象[@Li2019]。|");
        assert_eq!(taken("Roots sense it. @li|"), "Roots sense it [@Li2019]. |");
        assert_eq!(taken("这一现象[@Zhang2024]。@li|后来"), "这一现象[@Zhang2024; @Li2019]。|后来");
        // `et al.` ends no sentence.
        assert_eq!(taken("as shown by Li et al. @li|"), "as shown by Li et al. [@Li2019]|");
    }

    #[test]
    fn in_the_brackets_of_a_citation_only_the_key_is_put() {
        assert_eq!(taken("Roots [@Zhang2024; @li|] grow."), "Roots [@Zhang2024; @Li2019]| grow.");
        assert_eq!(taken("Roots [@li|"), "Roots [@Li2019]|");
        assert_eq!(taken("Roots [@li| grow [@Zhang2024]."), "Roots [@Li2019]| grow [@Zhang2024].");
        assert_eq!(taken("Roots [@li|, p. 5]."), "Roots [@Li2019|, p. 5].");
        // Brackets that hold no citation are words.
        assert_eq!(taken("the interval [1, 2) @li|"), "the interval [1, 2) [@Li2019]|");
    }

    #[test]
    fn a_software_keeps_its_name_before_its_citation() {
        let named = |format: Format, name: &str, text: &str| {
            let caret = text.find('|').unwrap();
            let mut now = text.replacen('|', "", 1);
            let put = put_named(&now, &typing(&now, caret, format).unwrap(), name, "Chen2025", format);
            now.replace_range(put.range, &put.text);
            now.insert(put.caret, '|');
            now
        };
        let fastp = |text: &str| named(Format::Markdown, "fastp", text);
        assert_eq!(fastp("用@fas|过滤"), "用fastp [@Chen2025]|过滤");
        assert_eq!(fastp("Reads were trimmed with @fastp|."), "Reads were trimmed with fastp [@Chen2025]|.");
        assert_eq!(fastp("数据过滤。@fastp|"), "数据过滤。fastp [@Chen2025]|");
        // Named just before: it is not said twice.
        assert_eq!(fastp("用 Fastp @fastp|过滤"), "用 Fastp [@Chen2025]|过滤");
        assert_eq!(fastp("with myfastp @fastp|"), "with myfastp fastp [@Chen2025]|");
        assert_eq!(fastp("根系 @fastp|"), "根系 fastp [@Chen2025]|");
        assert_eq!(fastp("tools [@Li2019; @fas|]"), "tools [@Li2019; @Chen2025]|");
        assert_eq!(named(Format::Tex, "purge_dups", "with @purge|"), "with purge\\_dups \\citep{Chen2025}|");
    }

    #[test]
    fn what_was_typed_is_found_where_it_stands_now() {
        assert_eq!(still("用 @fastp 过滤", "@fastp", 4), Some(4..10));
        assert_eq!(still("先用 @fastp，再用 @fastp", "@fastp", 22), Some(23..29));
        assert_eq!(still("用 fastp 过滤", "@fastp", 4), None);
    }

    #[test]
    fn a_latex_manuscript_cites_by_its_command() {
        let tex = |text: &str| taken_in(Format::Tex, text);
        assert_eq!(tex("Roots sense it @li| and").unwrap(), "Roots sense it \\citep{Li2019}| and");
        assert_eq!(tex("这一现象。@li|").unwrap(), "这一现象\\citep{Li2019}。|");
        assert_eq!(tex("\\begin{tabular}[@|"), None);
    }

    #[test]
    fn an_at_that_looks_for_nothing_is_left_alone() {
        let none = |text: &str| assert_eq!(typing(text, text.len(), Format::Markdown), None, "{text}");
        for text in ["", "zhang", "me@li", "\\@li", "`@li", "5 µM @ 20", "[@Li2019] and", "@li\nnext", "@@li"] { none(text) }
        none(&format!("@{}", "a".repeat(QUERY_MAX + 1)));
        // A caret that is in no place of the text.
        assert_eq!(typing("根", 1, Format::Markdown), None);
        assert_eq!(typing("@li", 9, Format::Markdown), None);
    }
}
