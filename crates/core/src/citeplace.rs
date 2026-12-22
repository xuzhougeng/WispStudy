//! Where a citation stands beside the marks of a Chinese sentence: against the words it supports, before the mark
//! that ends them (`这一现象[1]。`), as every example in 10.1 of GB/T 7714—2015 has it. A model often writes it after the mark,
//! as an answer in a conversation is cited (`这一现象。[1]`), and there the number reads as the next sentence's and
//! is carried to the next line alone (#855).
//!
//! The words of a manuscript are what the page, the preview and every export are made of, so it is put right in the
//! words, when they are written into the manuscript, and nowhere else: what is seen is what is kept. Only words an
//! assistant wrote are put right by themselves (`settled`); what stands in a manuscript already is the person's, and
//! is changed when they ask (`compose::settle_cites`).
//!
//! Only the full-width marks are looked at: an English journal may well set a raised number after the stop. And a
//! citation that begins what follows (`此外，[1]指出…`) stays where it is, as does one that cannot be told apart from
//! that: left alone it is where it was written, moved wrongly it says another thing.

use crate::tex::{self, Cite};
use std::ops::Range;

/// The marks a citation goes before. A colon and a `、` lead on to what follows them, a citation too.
const MARKS: [char; 5] = ['。', '，', '；', '？', '！'];

/// What a sentence whose subject is the citation goes on with.
const GOES_ON: [&str; 15] = ["等", "的", "中的", "指出", "认为", "报道", "发现", "证明", "证实", "提出", "表明", "显示", "描述", "所述", "一文"];

/// A clause of so few characters leads in what follows it (此外，其中，例如，结果显示，): the citation after it is not for it.
const LEADS_IN: usize = 4;

/// Citations written after the mark they belong before.
#[derive(Clone, Debug, PartialEq)]
struct Late {
    marks: Range<usize>,
    /// One citation or several side by side, which go together.
    cites: Range<usize>,
    /// Where the text goes on: the blanks after the citations are of no use after a full-width mark.
    after: usize,
}

fn blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{a0}' | '\u{3000}')
}

/// The citations written late, and where every citation of the text ends.
fn late(text: &str) -> (Vec<Late>, Vec<usize>) {
    // Most texts looked at have no such mark, or cite nothing.
    if !text.contains(MARKS) || !text.contains(['@', '\\']) { return (vec![], vec![]) }
    let mut groups: Vec<Range<usize>> = vec![];
    for (group, _) in crate::cite::keys_and_groups(text) {
        if groups.last() != Some(&group) { groups.push(group) }
    }
    // Side by side: `[@A][@B]`, `[@A] [@B]`.
    let mut runs: Vec<(Range<usize>, bool)> = vec![];
    for group in groups {
        // One that is read as a part of the sentence (`\citet`, `[-@Key]`) is where the sentence has it.
        let beside = tex::reads(&text[group.clone()]) == Cite::Beside;
        match runs.last_mut() {
            Some((run, all)) if text[run.end..group.start].chars().all(blank) => (run.end, *all) = (group.end, *all && beside),
            _ => runs.push((group, beside)),
        }
    }
    let ends: Vec<usize> = runs.iter().map(|(run, _)| run.end).collect();
    let mut out = vec![];
    for (cites, beside) in runs {
        if !beside { continue }
        let marked = text[..cites.start].trim_end_matches(blank);
        let words = marked.trim_end_matches(MARKS);
        let marks = words.len()..marked.len();
        // Against words of the same line.
        if marks.is_empty() || !words.chars().last().is_some_and(|c| !c.is_whitespace()) { continue }
        let rest = &text[cites.end..];
        let after = cites.end + rest.len() - rest.trim_start_matches(blank).len();
        let next = &text[after..];
        // With a mark of its own after it, it is no slip of one place.
        if next.starts_with(MARKS) || GOES_ON.iter().any(|goes| next.starts_with(goes)) { continue }
        if text[marks.clone()].ends_with('，') || text[marks.clone()].ends_with('；') {
            // `[@A]，[@B]`: the mark is between two citations, not after words.
            if ends.contains(&marks.start) { continue }
            let clause = words.rsplit(|c: char| MARKS.contains(&c) || matches!(c, '：' | '\n')).next().unwrap_or("");
            if clause.trim().chars().count() <= LEADS_IN { continue }
        }
        // At a line's end the blanks stay: two of them are a line break in Markdown.
        let after = if next.is_empty() || next.starts_with(['\n', '\r']) { cites.end } else { after };
        out.push(Late { marks, cites, after });
    }
    (out, ends)
}

/// What goes between words and a citation: a blank after a word of Latin letters, none after Chinese.
pub(crate) fn gap(words: &str) -> &'static str {
    if words.chars().last().is_some_and(|c| c.is_ascii() && !c.is_whitespace() && !"([".contains(c)) { " " } else { "" }
}

/// How many places of `text` have a citation after the mark it belongs before.
pub fn count(text: &str) -> usize {
    late(text).0.len()
}

/// `text` with those citations before their marks; as it was when there are none.
pub fn settled(text: &str) -> String {
    settled_at(text, &mut [])
}

/// `settled`, with places of `text` (where citations open) moved to where they are now.
pub(crate) fn settled_at(text: &str, places: &mut [&mut usize]) -> String {
    let (late, ends) = late(text);
    if late.is_empty() { return text.to_string() }
    let mut out = String::with_capacity(text.len() + late.len());
    // Each stretch kept, and where it stands now.
    let mut kept: Vec<(Range<usize>, usize)> = vec![];
    let mut at = 0;
    let mut keep = |range: Range<usize>, out: &mut String| {
        kept.push((range.clone(), out.len()));
        out.push_str(&text[range]);
    };
    for one in late {
        keep(at..one.marks.start, &mut out);
        // Against a citation that stands before the mark already, nothing goes between.
        if !ends.contains(&one.marks.start) {
            let gap = gap(&out);
            out.push_str(gap);
        }
        keep(one.cites, &mut out);
        keep(one.marks, &mut out);
        at = one.after;
    }
    keep(at..text.len(), &mut out);
    for place in places {
        if let Some((range, now)) = kept.iter().find(|(range, _)| range.contains(place)) { **place = now + **place - range.start }
    }
    out
}

/// Where a citation put in at `caret` belongs: before the mark the caret stands after, when what `written` says
/// there would be such a citation; else None, and it goes in at the caret.
pub fn place_for(text: &str, caret: usize, written: &str) -> Option<usize> {
    let (before, after) = (text.get(..caret)?, text.get(caret..)?);
    late(&format!("{before}{written}{after}")).0.into_iter().find(|one| one.cites.start == caret).map(|one| one.marks.start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_citation_after_a_chinese_mark_goes_before_it() {
        // The three of the issue.
        assert_eq!(settled("已有研究报道了这一现象。[@A2020] 后续研究……"), "已有研究报道了这一现象[@A2020]。后续研究……");
        assert_eq!(settled("甲组有所改善，[@B2020] 乙组变化较小。"), "甲组有所改善[@B2020]，乙组变化较小。");
        assert_eq!(settled("多项研究支持这一结论。[@A2020][@B2020]"), "多项研究支持这一结论[@A2020][@B2020]。");
        // Several places, one group of several papers with a page, a blank before the citation, the end of a line.
        assert_eq!(settled("甲如此。 [@A2020; @B2020, p. 5]乙亦然！[@C2020]\n\n丙呢？[@A2020] [@B2020]  \n丁。"), "甲如此[@A2020; @B2020, p. 5]。乙亦然[@C2020]！\n\n丙呢[@A2020] [@B2020]？  \n丁。");
        // After a Latin word a blank, as 配引用 writes it.
        assert_eq!(settled("静止中心依赖 WOX5。[@A2020]"), "静止中心依赖 WOX5 [@A2020]。");
        // One citation before the stop and one after: both are the sentence's.
        assert_eq!(settled("这一现象[@A2020]。[@B2020]后来"), "这一现象[@A2020][@B2020]。后来");
        // LaTeX's own way of citing.
        assert_eq!(settled("这一现象。\\citep{A2020}后来"), "这一现象\\citep{A2020}。后来");
        let once = settled("甲组有所改善，[@B2020] 乙组变化较小。[@A2020]");
        assert_eq!((settled(&once), count(&once)), (once.clone(), 0));
    }

    #[test]
    fn what_is_no_slip_stays_as_written() {
        for text in [
            "这一现象[@A2020]。后续",
            // English journals differ in this.
            "Roots sense it. [@A2020] Ethylene builds up.",
            "Roots sense it.[@A2020]",
            // The citation begins what follows.
            "此外，[@A2020]在水稻里也看到了。",
            "根尖有干细胞微环境，[@A2020]指出它由静止中心维持。",
            "根尖有干细胞微环境。[@A2020] 等认为它由静止中心维持。",
            "根尖有干细胞微环境。\\citet{A2020}在水稻里也看到了。",
            // Between citations, after a colon, at the head of a paragraph.
            "见前人的几项工作[@A2020]，[@B2020]。",
            "可参见以下几篇综述：[@A2020]",
            "上一段。\n\n[@A2020]是第一篇。",
            // A quotation closed after its stop, and brackets that cite nothing.
            "他写道：“根是向下长的。”[@A2020]",
            "这一现象。[1] 后续",
            "这一现象。[注] 后续 @A2020",
        ] {
            assert_eq!(settled(text), text);
        }
    }

    #[test]
    fn places_go_with_their_citations() {
        let text = "甲如此。[@A2020] 乙亦然[@B2020]。丙也。[@C2020][@D2020]";
        let mut at: Vec<usize> = text.match_indices('[').map(|(at, _)| at).collect();
        let now = settled_at(text, &mut at.iter_mut().collect::<Vec<_>>());
        assert_eq!(now, "甲如此[@A2020]。乙亦然[@B2020]。丙也[@C2020][@D2020]。");
        assert_eq!(at, now.match_indices('[').map(|(at, _)| at).collect::<Vec<_>>());
    }

    #[test]
    fn where_a_citation_put_in_at_the_caret_belongs() {
        let at = |text: &str| { let caret = text.find('|').unwrap(); place_for(&text.replace('|', ""), caret, "[@A2020]") };
        assert_eq!(at("这一现象。|后续研究"), Some("这一现象".len()));
        assert_eq!(at("这一现象|。后续研究"), None);
        assert_eq!(at("此外，|"), None);
        assert_eq!(at("Roots sense it.|"), None);
        assert_eq!(at("上一段。\n|"), None);
    }
}
