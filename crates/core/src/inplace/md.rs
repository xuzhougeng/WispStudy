//! Markdown translated where it stands: the words of its paragraphs, headings, items, quotations and table cells, and
//! nothing of what makes it Markdown. Code, formulas, HTML, addresses, footnote marks and citations are signs in what
//! is sent (`tags`), so a model cannot rewrite them; the marks of bold and italics stay as they are, which models keep.

use super::tags::{Atom, Line, Node};
use super::{Unit, reference_heading};
use crate::structure::is_cjk;

/// A stretch of the file.
enum Block {
    /// As written: blank lines, code, formulas, HTML, rules, the frontmatter.
    Kept(String),
    Words(Box<Words>),
}

#[derive(Clone, Copy, PartialEq)]
enum What { Paragraph, Heading, Item, Cell }

struct Words {
    what: What,
    /// What stands before the words on their first line (`> `, `- `, `## `), and before every line after it.
    first: String,
    rest: String,
    /// The lines as written.
    raw: String,
    line: Line,
    /// What ends it: a line break, a heading's closing marks, a cell's bar.
    end: String,
    listed: bool,
}

pub(super) struct File {
    blocks: Vec<Block>,
}

/// Where the address in brackets that opens at `at` ends: `(https://a.b "title")`, brackets within it counted.
fn bracketed(text: &str, at: usize, open: u8, close: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&open) { return None }
    let (mut depth, mut i) = (0, at);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'\n' if bytes.get(i + 1) == Some(&b'\n') => return None,
            b if b == open => depth += 1,
            b if b == close => {
                depth -= 1;
                if depth == 0 { return Some(i + 1) }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// What of a paragraph is no word: the length of the piece at `at` that goes through whole.
fn thing(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    let bytes = rest.as_bytes();
    let start = text[..at].chars().next_back();
    match bytes[0] {
        // Code, as many back quotes closing it as opened it.
        b'`' => {
            let ticks = bytes.iter().take_while(|b| **b == b'`').count();
            let mut from = ticks;
            while let Some(found) = rest[from..].find(&rest[..ticks]) {
                let end = from + found + ticks;
                let run = rest[from + found..].bytes().take_while(|b| *b == b'`').count();
                if run == ticks { return Some(end) }
                from += found + run;
            }
            None
        }
        b'$' => {
            if bytes.get(1) == Some(&b'$') { return rest[2..].find("$$").map(|end| end + 4) }
            // `$5 and $6` is money: a formula opens before a letter and closes after one, no digit following.
            let next = rest[1..].chars().next().filter(|c| !c.is_whitespace())?;
            let mut from = 1 + next.len_utf8() * usize::from(next != '\\');
            loop {
                let end = from + rest.get(from..)?.find('$')?;
                let before = rest[..end].chars().next_back()?;
                if before == '\\' { from = end + 1; continue }
                return (!before.is_whitespace() && !rest[end + 1..].starts_with(|c: char| c.is_ascii_digit()) && !rest[..end].contains("\n\n")).then_some(end + 1);
            }
        }
        b'\\' => {
            for (open, close) in [("\\(", "\\)"), ("\\[", "\\]")] {
                if rest.starts_with(open) && let Some(end) = rest.find(close) { return Some(end + 2) }
            }
            None
        }
        b'<' => {
            if let Some(tail) = rest.strip_prefix("<!--") { return tail.find("-->").map(|end| end + 7) }
            let next = *bytes.get(1)?;
            if !(next.is_ascii_alphabetic() || next == b'/') { return None }
            rest.find('>').map(|end| end + 1).filter(|end| !rest[..*end].contains('\n'))
        }
        // A footnote's mark, a citation: `[^1]`, `[@Smith2020]`.
        b'[' if rest.starts_with("[^") || rest.starts_with("[@") => bracketed(rest, 0, b'[', b']'),
        b'h' if (rest.starts_with("http://") || rest.starts_with("https://")) && !start.is_some_and(char::is_alphanumeric) => {
            let end = rest.find(|c: char| c.is_whitespace() || is_cjk(c) || matches!(c, '<' | '>' | ')' | '，' | '。' | '；' | '）' | '`')).unwrap_or(rest.len());
            Some(rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']).len())
        }
        _ => None,
    }
}

/// A link or a picture at `at`: how long what opens it is, where its words end and where it ends.
fn linked(text: &str, at: usize) -> Option<(usize, usize, usize)> {
    let open = if text[at..].starts_with("![") { 2 } else if text[at..].starts_with('[') { 1 } else { return None };
    let words = bracketed(text, at + open - 1, b'[', b']')?;
    let end = bracketed(text, words, b'(', b')').or_else(|| bracketed(text, words, b'[', b']').filter(|_| !text[words..].starts_with("[^") && !text[words..].starts_with("[@")))?;
    Some((open, words - 1, end))
}

/// A stretch of text as nodes: a link is something round its words.
fn nodes(text: &str, nodes: &mut Vec<Node>) {
    let (mut from, mut at) = (0, 0);
    while at < text.len() {
        if thing(text, at).is_none() && let Some((open, words, end)) = linked(text, at) {
            if at > from { nodes.push(Node::Text(0, text[from..at].to_string())) }
            let mut inner = vec![];
            self::nodes(&text[at + open..words], &mut inner);
            nodes.push(Node::Wrap { open: text[at..at + open].to_string(), close: text[words..end].to_string(), once: false, inner });
            (from, at) = (end, end);
            continue;
        }
        match thing(text, at) {
            Some(len) => {
                if at > from { nodes.push(Node::Text(0, text[from..at].to_string())) }
                let raw = text[at..at + len].to_string();
                nodes.push(Node::Atom(Atom { shown: raw.clone(), raw, copy: true }));
                at += len;
                from = at;
            }
            None => {
                // What a backslash escapes opens nothing.
                if text[at..].starts_with('\\') { at += 1 }
                at += text[at..].chars().next().map_or(0, char::len_utf8);
            }
        }
    }
    if from < text.len() { nodes.push(Node::Text(0, text[from..].to_string())) }
}

fn line(text: &str) -> Line {
    with_breaks(text, &[])
}

/// The lines of a paragraph as one, without the breaks its writer put in for width; one they meant (two spaces, a
/// backslash) goes through as it is.
fn joined(lines: &[&str], rest: &str) -> (String, Vec<String>) {
    let (mut out, mut breaks) = (String::new(), vec![]);
    for (n, line) in lines.iter().enumerate() {
        if n + 1 == lines.len() { out.push_str(line.trim_end()); break }
        let hard = line.ends_with("  ") || (line.ends_with('\\') && !line.ends_with("\\\\"));
        let body = line.trim_end().trim_end_matches(if hard { '\\' } else { '\0' });
        out.push_str(body);
        if hard {
            breaks.push(format!("{}\n{rest}", &line[body.len()..]));
            out.push('\u{E000}');
        } else if !(body.ends_with(is_cjk) && lines[n + 1].starts_with(is_cjk)) {
            out.push(' ');
        }
    }
    (out, breaks)
}

/// The marks a line opens with that are not of its words: quotation marks, then one of a list. The length, and whether
/// there is a list's.
fn marks(line: &str) -> (usize, bool) {
    let mut at = 0;
    loop {
        let rest = &line[at..];
        let body = rest.trim_start_matches(' ');
        if !body.starts_with('>') { break }
        at += rest.len() - body.len() + 1;
        if line[at..].starts_with(' ') { at += 1 }
    }
    let rest = &line[at..];
    let body = rest.trim_start();
    let indent = rest.len() - body.len();
    // `[^1]: ` begins a footnote as a bullet does an item.
    if body.starts_with("[^") && let Some(end) = body.find("]:") && !body[..end].contains(' ') {
        let end = end + 2;
        return (at + indent + end + body[end..].len() - body[end..].trim_start_matches(' ').len(), true);
    }
    let bullet = if body.starts_with(['-', '*', '+']) { 1 } else {
        let digits = body.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=9).contains(&digits) && body[digits..].starts_with(['.', ')']) { digits + 1 } else { 0 }
    };
    if bullet == 0 || !body[bullet..].starts_with([' ', '\t']) { return (at, false) }
    let mut end = bullet + body[bullet..].len() - body[bullet..].trim_start().len();
    if ["[ ] ", "[x] ", "[X] "].iter().any(|tick| body[end..].starts_with(tick)) { end += 4 }
    (at + indent + end, true)
}

fn rule(body: &str) -> bool {
    let body: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    body.len() >= 3 && ['-', '*', '_', '='].iter().any(|mark| body.chars().all(|c| c == *mark))
}

fn table_rule(line: &str) -> bool {
    line.contains('-') && line.contains('|') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t' | '>'))
}

/// The cells of a table's row, each with the bar and the spaces after it; the bar it opens with is the first's.
fn cells(row: &str) -> Vec<(usize, usize)> {
    let (mut out, mut from, mut at) = (vec![], 0, 0);
    while at < row.len() {
        if let Some(len) = thing(row, at).filter(|_| row[at..].starts_with(['`', '$'])) { at += len; continue }
        if row[at..].starts_with('\\') { at += 1 } else if row[at..].starts_with('|') {
            out.push((from, at));
            from = at + 1;
        }
        at += row[at..].chars().next().map_or(0, char::len_utf8);
    }
    out.push((from, row.len()));
    out
}

pub(super) fn read(text: &str) -> File {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut blocks: Vec<Block> = vec![];
    let kept = |blocks: &mut Vec<Block>, line: &str| match blocks.last_mut() { Some(Block::Kept(text)) => text.push_str(line), _ => blocks.push(Block::Kept(line.to_string())) };
    let bare = |line: &str| line.trim_end_matches(['\n', '\r']).to_string();
    // The frontmatter.
    if lines.first().is_some_and(|line| line.trim_end() == "---") && let Some(end) = lines.iter().skip(1).position(|line| matches!(line.trim_end(), "---" | "...")) {
        for line in lines.drain(..end + 2) { kept(&mut blocks, line) }
    }
    let (mut at, mut listing) = (0, false);
    while at < lines.len() {
        let line = bare(lines[at]);
        let (start, item) = marks(&line);
        let body = &line[start..];
        let trimmed = body.trim_start();
        // A fence, of code or of a formula, to its end or the file's.
        let fence = ["```", "~~~", "$$"].iter().find(|fence| trimmed.starts_with(**fence));
        if let Some(fence) = fence && !(*fence == "$$" && trimmed.len() > 4 && trimmed.trim_end().ends_with("$$")) {
            let mark: String = trimmed.chars().take_while(|c| fence.starts_with(*c)).collect();
            kept(&mut blocks, lines[at]);
            at += 1;
            while at < lines.len() {
                let line = lines[at].trim().trim_start_matches('>').trim();
                kept(&mut blocks, lines[at]);
                at += 1;
                if line.starts_with(&mark) || (*fence == "$$" && line.ends_with("$$")) { break }
            }
            continue;
        }
        let blank = |line: &str| line.trim_matches([' ', '\t', '\r', '\n', '>']).is_empty();
        let after_blank = at == 0 || blank(lines[at - 1]);
        let defined = trimmed.starts_with('[') && trimmed.find("]:").is_some_and(|end| !trimmed[..end].contains(' ') && !trimmed.starts_with("[^"));
        if blank(&line) || rule(body) || defined || (!item && after_blank && (body.starts_with("    ") || body.starts_with('\t')) && !in_list(&blocks)) {
            kept(&mut blocks, lines[at]);
            at += 1;
            continue;
        }
        // HTML stands to the next blank line.
        if after_blank && trimmed.starts_with('<') && trimmed[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') && !trimmed.starts_with("<http") {
            while at < lines.len() && !blank(lines[at]) { kept(&mut blocks, lines[at]); at += 1 }
            continue;
        }
        // A table: a row, and under it the line that says how its columns are set.
        if line.contains('|') && lines.get(at + 1).is_some_and(|next| table_rule(next.trim())) {
            let mut n = 0;
            while at < lines.len() && !blank(lines[at]) && lines[at].contains('|') {
                if n == 1 { kept(&mut blocks, lines[at]) } else {
                    let row = bare(lines[at]);
                    let spots = cells(&row);
                    for (k, (from, to)) in spots.iter().enumerate() {
                        let cell = &row[*from..*to];
                        let words = cell.trim();
                        let bar = if k + 1 < spots.len() { "|" } else { &lines[at][row.len()..] };
                        let lead = &cell[..cell.len() - cell.trim_start().len()];
                        let read = self::line(words);
                        if words.is_empty() || read.empty() { kept(&mut blocks, &format!("{cell}{bar}")); continue }
                        blocks.push(Block::Words(Box::new(Words { what: What::Cell, first: lead.to_string(), rest: String::new(), raw: words.to_string(), line: read, end: format!("{}{bar}", &cell[lead.len() + words.len()..]), listed: listing })));
                    }
                }
                n += 1;
                at += 1;
            }
            continue;
        }
        let end = |line: &str| line[line.trim_end_matches(['\n', '\r']).len()..].to_string();
        let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with([' ', '\t']) {
            let words = trimmed[hashes..].trim();
            let words = if words.ends_with('#') && words.trim_end_matches('#').ends_with(' ') { words.trim_end_matches('#').trim_end() } else { words };
            let from = line.find(words).filter(|_| !words.is_empty()).unwrap_or(line.len());
            if let Some(reference) = reference_heading(words, true) { listing = reference }
            let read = self::line(words);
            if read.empty() { kept(&mut blocks, lines[at]) } else {
                blocks.push(Block::Words(Box::new(Words { what: What::Heading, first: line[..from].to_string(), rest: String::new(), raw: words.to_string(), line: read, end: format!("{}{}", &line[from + words.len()..], end(lines[at])), listed: false })));
            }
            at += 1;
            continue;
        }
        // A paragraph or an item: this line and those after it that begin nothing of their own.
        let mark = &line[..start];
        let indent = body.len() - trimmed.len();
        let first = line[..start + indent].to_string();
        let quoted: String = mark[..mark.rfind('>').map_or(0, |at| at + 1)].to_string();
        let mut own = vec![trimmed.to_string()];
        let mut rest: Option<String> = None;
        let mut next = at + 1;
        while next < lines.len() {
            let line = bare(lines[next]);
            let (from, item) = marks(&line);
            let body = &line[from..];
            let trimmed = body.trim_start();
            let begins = item || blank(&line) || rule(body) || trimmed.starts_with("```") || trimmed.starts_with("~~~") || trimmed.starts_with("$$")
                || (trimmed.starts_with('#') && trimmed.trim_start_matches('#').starts_with(' '))
                || (line.contains('|') && lines.get(next + 1).is_some_and(|after| table_rule(after.trim())))
                || line[..from].matches('>').count() > quoted.matches('>').count();
            if begins {
                break;
            }
            rest.get_or_insert_with(|| line[..line.len() - trimmed.len()].to_string());
            own.push(trimmed.to_string());
            next += 1;
        }
        // `Title` over `=====` is a heading.
        let under = lines.get(next).is_some_and(|line| rule(line.trim()) && line.trim().starts_with(['=', '-']) && !line.trim().contains(' '));
        let rest = rest.unwrap_or_else(|| if item { format!("{quoted}{}", " ".repeat(first.chars().count() - quoted.chars().count())) } else { first.clone() });
        let own: Vec<&str> = own.iter().map(String::as_str).collect();
        let (words, breaks) = joined(&own, &rest);
        let read = with_breaks(&words, &breaks);
        let said = super::tags::plain(&read.sent);
        if !item && let Some(reference) = reference_heading(said.trim_matches(['*', '_', ' ']), under) { listing = reference }
        let raw: String = lines[at..next].concat();
        let ending = end(lines[next - 1]);
        if read.empty() { kept(&mut blocks, &raw) } else {
            let raw = raw[first.len()..raw.len() - ending.len()].to_string();
            let what = if under { What::Heading } else if item { What::Item } else { What::Paragraph };
            let listed = listing && reference_heading(&said, under).is_none();
            blocks.push(Block::Words(Box::new(Words { what, first, rest, raw, line: read, end: ending, listed })));
        }
        at = next;
    }
    File { blocks }
}

/// Whether what is indented now goes on an item before it.
fn in_list(blocks: &[Block]) -> bool {
    blocks.iter().rev().find_map(|block| match block { Block::Words(words) => Some(words.what == What::Item || words.first.starts_with("  ")), Block::Kept(text) if text.trim().is_empty() => None, Block::Kept(_) => Some(false) }).unwrap_or(false)
}

/// A paragraph's line, the breaks its writer meant as signs in it.
fn with_breaks(words: &str, breaks: &[String]) -> Line {
    let (mut all, mut breaks) = (vec![], breaks.iter());
    for (n, piece) in words.split('\u{E000}').enumerate() {
        if n > 0 && let Some(raw) = breaks.next() { all.push(Node::Atom(Atom { raw: raw.clone(), shown: raw.clone(), copy: true })) }
        nodes(piece, &mut all);
    }
    Line::new(all, &|_, text| text.to_string())
}

impl File {
    pub fn units(&self) -> Vec<Unit> {
        self.blocks.iter().filter_map(|block| match block { Block::Words(words) => Some(Unit { text: words.line.sent.clone(), heading: words.what == What::Heading, skip: words.listed, group: 0 }), Block::Kept(_) => None }).collect()
    }

    pub fn write(&self, said: &dyn Fn(usize) -> Option<String>, both: bool) -> Vec<u8> {
        let (mut out, mut n) = (String::new(), 0);
        for block in &self.blocks {
            let words = match block {
                Block::Kept(text) => { out.push_str(text); continue }
                Block::Words(words) => words,
            };
            n += 1;
            out.push_str(&words.first);
            let Some(text) = said(n - 1) else {
                out.push_str(&words.raw);
                out.push_str(&words.end);
                continue;
            };
            // One paragraph stays one: a line a model broke is no break of the file's.
            let text = text.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ");
            // The things keep their own bars; one a model wrote would end the cell.
            let text = if words.what == What::Cell { text.replace("\\|", "|").replace('|', "\\|") } else { text };
            let made = words.line.written(&text, false, &|_, text| text.to_string());
            if both {
                out.push_str(&words.raw);
                match words.what {
                    What::Heading => out.push_str(" / "),
                    What::Cell => out.push_str("<br>"),
                    What::Item => out.push_str(&format!("  \n{}", words.rest)),
                    What::Paragraph => out.push_str(&format!("\n{}\n{}", words.rest.trim_end(), words.first)),
                }
            }
            out.push_str(&made);
            out.push_str(&words.end);
        }
        out.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "---\ntitle: Roots\n---\n# Roots of *Arabidopsis* #\n\nRoots grow\nslowly in `soil`, see [the site](https://a.b/c_(d)) and $x_1$ [@Smith2020].  \nA new line.\n\n- first item\n  goes on\n- [ ] second $5 item\n\n> quoted words\n> go on\n\n```r\nprint(1)\n```\n\n| Gene | What it does |\n|---|:--|\n| `SHR` | moves \\| stays |\n\n![A root](root.png)\n\n<div>\nhtml\n</div>\n\n## References\n\n1. Smith J. Roots.\n\n## Appendix\n\nLast words\n";

    fn sent(text: &str) -> Vec<String> { read(text).units().into_iter().filter(|unit| !unit.skip).map(|unit| unit.text).collect() }

    #[test]
    fn what_is_sent_is_the_words() {
        assert_eq!(sent(TEXT), [
            "Roots of *Arabidopsis*", "Roots grow slowly in <x1/>, see <g2>the site</g2> and <x3/> <x4/>.<x5/>A new line.", "first item goes on", "second $5 item", "quoted words go on",
            "Gene", "What it does", "moves \\| stays", "A root", "References", "Appendix", "Last words",
        ]);
        assert_eq!(sent("根系在紧实的\n土壤中变慢\n"), ["根系在紧实的土壤中变慢"]);
        assert_eq!(sent("Title\n=====\n\n    code\n\nText\n"), ["Title", "Text"]);
    }

    #[test]
    fn a_footnote_keeps_its_mark() {
        assert_eq!(sent("A[^1] b\n\n[^1]: Three *runs*.\n"), ["A<x1/> b", "Three *runs*."]);
    }

    #[test]
    fn nothing_said_gives_the_file_back() {
        assert_eq!(String::from_utf8(read(TEXT).write(&|_| None, false)).unwrap(), TEXT);
        for text in ["", "no end", "a\r\nb\r\n\r\n* x\r\n", "$$\na\n$$\n$$b$$ c\n", "> > deep\n> less\n", "|a|b|\n|-|-|\n|c|\n", "1) one\n\n   more of it\n\n\tcode?\n"] {
            assert_eq!(String::from_utf8(read(text).write(&|_| None, false)).unwrap(), text);
        }
    }

    #[test]
    fn a_translation_stands_in_the_marks_of_the_original() {
        let units = read(TEXT).units();
        let said = |n: usize| match units[n].text.as_str() {
            "Roots of *Arabidopsis*" => Some("*拟南芥*的根".to_string()),
            text if text.starts_with("Roots grow") => Some("根在<x1/>里\n长得慢，见<g2>网站</g2>和<x3/><x4/>。<x5/>新的一行。".into()),
            "first item goes on" => Some("第一项".into()),
            "quoted words go on" => Some("引文".into()),
            "Gene" => Some("基因|名".into()),
            "A root" => Some("一条根".into()),
            _ => None,
        };
        let one = String::from_utf8(read(TEXT).write(&said, false)).unwrap();
        for part in ["# *拟南芥*的根 #\n", "根在`soil`里 长得慢，见[网站](https://a.b/c_(d))和$x_1$[@Smith2020]。  \n新的一行。\n", "- 第一项\n- [ ] second", "> 引文\n\n", "| 基因\\|名 | What", "![一条根](root.png)"] { assert!(one.contains(part), "{part}\n{one}") }
        let both = String::from_utf8(read(TEXT).write(&said, true)).unwrap();
        for part in ["# Roots of *Arabidopsis* / *拟南芥*的根 #\n", "A new line.\n\n根在`soil`里", "- first item\n  goes on  \n  第一项\n", "> quoted words\n> go on\n>\n> 引文\n", "| Gene<br>基因\\|名 |"] { assert!(both.contains(part), "{part}\n{both}") }
    }
}
