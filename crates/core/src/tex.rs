//! LaTeX as a manuscript is written in it (`manuscript::Format::Tex`): the text of a section is LaTeX, and everything
//! the app does with a manuscript reads it here.
//!
//! Two readings of one text. `lines` is the editor's: line by line, what each stretch looks like, in the shapes
//! Markdown is drawn from (`markdown::Line`), so that a word in `\textbf{…}` stands bold with its command out of
//! sight, as `**…**` does. `read` is the reader's: the text said in the Markdown the app draws and exports, each
//! stretch of it with the bytes of LaTeX it came from (`Read::source`), so that what is selected in the preview is
//! found in the text. The preview, a Word file, a Markdown file and the clipboard are made from that second reading;
//! the PDF is not: LaTeX sets it from the text as it was written (`latex::project`).
//!
//! It is no TeX: a command it does not know gives its words, a surrounding it does not know gives what stands in it.
//! What a person defines (`\newcommand`, in the manuscript's own preamble or in a section) is put in where it is
//! used, as far as text goes.

use crate::manuscript::{self, Head, Manuscript, PictureLine, Section};
use crate::markdown::{self, Line, Marker, Marks, Part, Piece};
use std::collections::HashMap;
use std::ops::Range;

mod draw;
pub mod file;
mod scan;
mod signs;
pub use draw::lines;
use scan::*;

/// The commands of headings, from a section's own down: how deep each stands in the manuscript.
pub const HEADINGS: [&str; 5] = ["section", "subsection", "subsubsection", "paragraph", "subparagraph"];

/// The commands that cite papers of the library by their keys, and how each reads.
const CITES: &[(&str, Cite)] = &[
    ("cite", Cite::Beside), ("citep", Cite::Beside), ("citealp", Cite::Beside), ("parencite", Cite::Beside), ("autocite", Cite::Beside), ("footcite", Cite::Beside), ("supercite", Cite::Beside), ("Citep", Cite::Beside), ("Parencite", Cite::Beside), ("Autocite", Cite::Beside),
    ("citet", Cite::Named), ("citealt", Cite::Named), ("textcite", Cite::Named), ("Citet", Cite::Named), ("Textcite", Cite::Named),
    ("citeauthor", Cite::Author), ("Citeauthor", Cite::Author),
    ("citeyear", Cite::Year), ("citeyearpar", Cite::Year), ("citedate", Cite::Year),
    ("nocite", Cite::Unsaid),
];

/// How a citation reads: beside the words (`(Zhang et al., 2024)`, `[3]`), its authors a part of the sentence
/// (`Zhang et al. (2024)`), only one of the two, or not at all (`\nocite`: only in the list).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cite {
    Beside,
    Named,
    Author,
    Year,
    Unsaid,
}

/// One citation command of a text: all of it, how it reads, and where each of its keys stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cited {
    pub whole: Range<usize>,
    pub reads: Cite,
    pub keys: Vec<Range<usize>>,
}

/// The citation command that starts at `at`, if one does.
fn cite_at(text: &str, at: usize) -> Option<Cited> {
    let (name, mut end) = command(text, at)?;
    let (_, reads) = *CITES.iter().find(|(known, _)| *known == name.trim_end_matches('*'))?;
    // `\citep[see][p. 5]{…}`: what is said before and after. On one line, as a citation is written.
    for _ in 0..2 { if let Some(note) = optional(text, end).filter(|note| !text[note.clone()].contains('\n')) { end = note.end + 1 } }
    let keys = group(text, end)?;
    let mut out = vec![];
    let mut from = keys.start;
    for key in text[keys.clone()].split(',') {
        let lead = key.len() - key.trim_start().len();
        let word = key.trim();
        if !word.is_empty() && !word.contains(['\\', '{', '}', '%', '#']) && word != "*" { out.push(from + lead..from + lead + word.len()) }
        from += key.len() + 1;
    }
    (!out.is_empty()).then_some(Cited { whole: at..keys.end + 1, reads, keys: out })
}

/// The citation commands of a text, in order; none in a comment or in text set as typed.
pub fn cites(text: &str) -> Vec<Cited> {
    // Most texts a citation is looked for in are Markdown.
    if !text.contains("\\") || !(text.contains("cite") || text.contains("Cite")) { return vec![] }
    let mut out = vec![];
    let mut at = 0;
    while at < text.len() {
        match text.as_bytes()[at] {
            b'%' => at = comment(text, at),
            b'\\' => {
                if let Some(cited) = cite_at(text, at) {
                    at = cited.whole.end;
                    out.push(cited);
                } else if let Some((_, _, after)) = begins(text, at).filter(|(name, ..)| typed(name)) {
                    at = after;
                } else {
                    at = command(text, at).map_or(at + 1, |(_, end)| end);
                }
            }
            _ => at += 1,
        }
    }
    out
}

/// Whether what is written is one whole citation: Markdown's brackets, or a command.
pub fn is_cite(written: &str) -> bool {
    (written.starts_with('[') && written.ends_with(']')) || (written.starts_with('\\') && cite_at(written, 0).is_some_and(|cited| cited.whole.end == written.len()))
}

/// How a citation as written reads: a command by its name, brackets beside the words, `[-@Key]` without its authors.
pub fn reads(written: &str) -> Cite {
    if written.starts_with('\\') { return cite_at(written, 0).map_or(Cite::Beside, |cited| cited.reads) }
    if written.starts_with("[-@") { Cite::Year } else { Cite::Beside }
}

/// A citation of a paper as a text of LaTeX has it.
pub fn citation(keys: &[&str]) -> String {
    format!("\\citep{{{}}}", keys.join(","))
}

// ---- what a manuscript defines and counts

/// A command a person defined: how many arguments it takes, what the first is when it is left out, and what it says.
#[derive(Clone, Debug, PartialEq)]
struct Macro {
    takes: usize,
    usual: Option<String>,
    says: String,
}

/// What a label names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Named {
    Section,
    Figure,
    Table,
    Equation,
    Theorem,
}

/// How far each count has come.
#[derive(Clone, Debug, Default, PartialEq)]
struct Count {
    figure: usize,
    table: usize,
    equation: usize,
    theorems: HashMap<String, usize>,
}

/// What a section's text cannot say by itself: what the manuscript defines, what each label's number is, and where
/// its counts stand as the section begins. Made from the whole manuscript (`Numbers::of`), as the PDF numbers it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers {
    labels: HashMap<String, (Named, String)>,
    macros: HashMap<String, Macro>,
    theorems: HashMap<String, String>,
    /// By section id.
    starts: HashMap<String, Start>,
    chinese: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Start {
    count: Count,
    level: u8,
    /// The section's number, and those of the headings written in it, in order.
    numbers: Vec<String>,
}

impl Numbers {
    pub fn of(manuscript: &Manuscript) -> Numbers {
        let mut numbers = Numbers { chinese: matches!(manuscript.language.as_str(), "zh" | "ja"), ..Default::default() };
        numbers.define(&manuscript.preamble);
        for section in &manuscript.sections { numbers.define(&section.body) }
        // As the PDF numbers them, which is not as the outline does: the abstract has no number there.
        let mut named = crate::latex::numbers(manuscript);
        let mut count = Count::default();
        for (at, section) in manuscript.sections.iter().enumerate() {
            numbers.starts.insert(section.id.clone(), Start { count: count.clone(), level: section.level, numbers: named.get_mut(at).map(std::mem::take).unwrap_or_default() });
            let mut reader = Reader::new(&numbers, &section.id, &[], None, false);
            let mut out = Read::default();
            reader.flow(&Src::here(&section.body), 0, section.body.len(), &mut out);
            count = reader.count;
            let found = reader.found;
            numbers.labels.extend(found);
        }
        numbers
    }

    /// Takes in what a text defines: `\newcommand`, `\def`, `\DeclareMathOperator`, `\newtheorem`.
    fn define(&mut self, text: &str) {
        let mut at = 0;
        while at < text.len() {
            match text.as_bytes()[at] {
                b'%' => at = comment(text, at),
                b'\\' => {
                    let Some((name, end)) = command(text, at) else { break };
                    at = self.definition(text, name.trim_end_matches('*'), end).unwrap_or(end);
                }
                _ => at += 1,
            }
        }
    }

    /// One definition whose command ends at `end`, and where it ends.
    fn definition(&mut self, text: &str, name: &str, end: usize) -> Option<usize> {
        match name {
            "newcommand" | "renewcommand" | "providecommand" | "DeclareRobustCommand" => {
                let (named, mut at) = argument(text, end)?;
                let takes = optional(text, at).map(|n| { at = n.end + 1; text[n].trim().parse().unwrap_or(0) }).unwrap_or(0);
                let usual = optional(text, at).map(|usual| { at = usual.end + 1; text[usual].to_string() });
                let (says, at) = argument(text, at)?;
                let named = text[named].trim().trim_start_matches('\\').to_string();
                if !named.is_empty() { self.macros.insert(named, Macro { takes, usual, says: text[says].to_string() }); }
                Some(at)
            }
            "DeclareMathOperator" => {
                let (named, at) = argument(text, end)?;
                let (says, at) = argument(text, at)?;
                self.macros.insert(text[named].trim().trim_start_matches('\\').to_string(), Macro { takes: 0, usual: None, says: format!("\\operatorname{{{}}}", &text[says]) });
                Some(at)
            }
            // `\def\x{…}`, without arguments of its own.
            "def" => {
                let (named, at) = command(text, skip_blanks(text, end))?;
                let says = group(text, at)?;
                self.macros.insert(named.to_string(), Macro { takes: 0, usual: None, says: text[says.clone()].to_string() });
                Some(says.end + 1)
            }
            "newtheorem" => {
                let (named, mut at) = argument(text, end)?;
                if let Some(counter) = optional(text, at) { at = counter.end + 1 }
                let (title, at) = argument(text, at)?;
                self.theorems.insert(text[named].trim().to_string(), text[title].trim().to_string());
                Some(at)
            }
            _ => None,
        }
    }

    /// What a kind of statement is called: as the person named it, else as its name says.
    fn theorem(&self, name: &str) -> Option<String> {
        if let Some(title) = self.theorems.get(name) { return Some(title.clone()) }
        let (_, english, chinese) = THEOREMS.iter().find(|(known, ..)| *known == name)?;
        Some(if self.chinese { chinese } else { english }.to_string())
    }
}

/// The statements a manuscript may use without defining them: the name, and what it is called.
pub(crate) const THEOREMS: [(&str, &str, &str); 9] = [
    ("theorem", "Theorem", "定理"), ("lemma", "Lemma", "引理"), ("proposition", "Proposition", "命题"), ("corollary", "Corollary", "推论"), ("definition", "Definition", "定义"),
    ("remark", "Remark", "注"), ("example", "Example", "例"), ("assumption", "Assumption", "假设"), ("conjecture", "Conjecture", "猜想"),
];

// ---- the reading

/// A text of LaTeX said in the app's Markdown, and where each stretch of it came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub md: String,
    /// In order: bytes of `md`, the bytes of the text they came from, and whether the two are the same letters.
    from: Vec<(Range<usize>, Range<usize>, bool)>,
}

impl Read {
    fn push(&mut self, words: &str, src: Range<usize>, same: bool) {
        if words.is_empty() { return }
        let at = self.md.len()..self.md.len() + words.len();
        self.md.push_str(words);
        if same && let Some(last) = self.from.last_mut() && last.2 && last.0.end == at.start && last.1.end == src.start {
            (last.0.end, last.1.end) = (at.end, src.end);
            return;
        }
        self.from.push((at, src, same));
    }

    /// `other`, or the stretch `range` of it, after what is here.
    fn append(&mut self, other: &Read, range: Range<usize>) {
        let base = self.md.len();
        self.md.push_str(&other.md[range.clone()]);
        for (at, src, same) in &other.from {
            let (start, end) = (at.start.max(range.start), at.end.min(range.end));
            if start >= end { continue }
            let src = if *same { src.start + (start - at.start)..src.start + (end - at.start) } else { src.clone() };
            self.from.push((base + start - range.start..base + end - range.start, src, *same));
        }
    }

    fn cut(&mut self, to: usize) {
        self.md.truncate(to);
        while let Some(last) = self.from.last_mut() {
            if last.0.start >= to { self.from.pop(); continue }
            if last.0.end > to {
                if last.2 { last.1.end -= last.0.end - to }
                last.0.end = to;
            }
            break;
        }
    }

    /// Where the words are, without the blanks round them.
    fn trimmed(&self) -> Range<usize> {
        let lead = self.md.len() - self.md.trim_start().len();
        lead..self.md.trim_end().len().max(lead)
    }

    /// The bytes of the text that a stretch of the Markdown came from: from the first letter's to the last one's.
    pub fn source(&self, range: Range<usize>) -> Option<Range<usize>> {
        let mut out: Option<Range<usize>> = None;
        for (at, src, same) in &self.from {
            let (start, end) = (at.start.max(range.start), at.end.min(range.end));
            if start >= end { continue }
            let src = if *same { src.start + (start - at.start)..src.start + (end - at.start) } else { src.clone() };
            out = Some(match out { None => src, Some(out) => out.start.min(src.start)..out.end.max(src.end) });
        }
        out
    }

    /// Where bytes of the text stand in the Markdown; none when nothing of them is said there.
    pub fn said(&self, range: Range<usize>) -> Option<Range<usize>> {
        let mut out: Option<Range<usize>> = None;
        for (at, src, same) in &self.from {
            let (start, end) = (src.start.max(range.start), src.end.min(range.end));
            if start >= end { continue }
            let at = if *same { at.start + (start - src.start)..at.start + (end - src.start) } else { at.clone() };
            out = Some(match out { None => at, Some(out) => out.start.min(at.start)..out.end.max(at.end) });
        }
        out
    }

    /// What follows stands in a paragraph of its own.
    fn part(&mut self) {
        let end = self.md.trim_end().len();
        self.cut(end);
        if end > 0 { self.md.push_str("\n\n") }
    }

    /// A blank between words: one, and none where a line begins.
    fn space(&mut self, src: Range<usize>) {
        if !self.md.is_empty() && !self.md.ends_with(char::is_whitespace) { self.push(" ", src, false) }
    }

    /// Whether what comes next begins a line, but for blanks and the mark of a list.
    fn begins_line(&self) -> bool {
        self.md[self.md.rfind('\n').map_or(0, |at| at + 1)..].trim().is_empty()
    }
}

/// A text being read: the section's own, or what a command of the person's says, all of which came from where the command stands.
struct Src<'a> {
    text: &'a str,
    whole: Option<Range<usize>>,
}

impl<'a> Src<'a> {
    fn here(text: &'a str) -> Src<'a> {
        Src { text, whole: None }
    }

    fn at(&self, range: Range<usize>) -> Range<usize> {
        self.whole.clone().unwrap_or(range)
    }
}

/// How a citation's keys read where the manuscript is written out: the authors of the paper with a key.
pub type Names<'a> = &'a dyn Fn(&str) -> Option<String>;

struct Reader<'a> {
    numbers: &'a Numbers,
    /// How the citations read, by where they are written (`cite::Formatter::labels`).
    labels: &'a [(Range<usize>, String)],
    names: Option<Names<'a>>,
    /// Whether a formula says its number (`\tag`): the window's typesetting knows it, Word's equations do not.
    tags: bool,
    level: u8,
    count: Count,
    /// The numbers of the headings to come, and the one that stands now.
    ahead: Vec<String>,
    /// What a `\label` written now would name.
    here: (Named, String),
    found: Vec<(String, (Named, String))>,
    /// Everything goes on one line: an item of a list, a cell of a table, a caption.
    flat: bool,
    cell: bool,
    /// How deep in lists.
    lists: usize,
    /// In a float whose caption is set by it.
    captioned: bool,
    /// The caption of the one picture of a figure.
    caption: Option<Read>,
    deep: usize,
    /// What the person's own commands put in so far (`MOST_PUT_IN`).
    put: std::cell::Cell<usize>,
}

/// How deep commands and surroundings are followed into one another.
const DEEPEST: usize = 40;
/// How many characters the person's own commands may put into one text: one that says itself twice doubles with every
/// step, which `DEEPEST` alone does not end.
const MOST_PUT_IN: usize = 300_000;

impl<'a> Reader<'a> {
    fn new(numbers: &'a Numbers, section: &str, labels: &'a [(Range<usize>, String)], names: Option<Names<'a>>, tags: bool) -> Reader<'a> {
        let start = numbers.starts.get(section).cloned().unwrap_or_default();
        let mut ahead: Vec<String> = start.numbers.into_iter().rev().collect();
        let here = (Named::Section, ahead.pop().unwrap_or_default());
        Reader { numbers, labels, names, tags, level: start.level.max(1), count: start.count, ahead, here, found: vec![], flat: false, cell: false, lists: 0, captioned: false, caption: None, deep: 0, put: Default::default() }
    }

    /// A command the person defined, while there is room for what it says.
    fn own(&self, name: &str) -> Option<&'a Macro> {
        self.numbers.macros.get(name).filter(|_| self.put.get() < MOST_PUT_IN)
    }

    /// A stretch of its own, to be put somewhere: `flat` on one line.
    fn aside(&mut self, src: &Src, range: Range<usize>, flat: bool) -> Read {
        let was = self.flat;
        self.flat |= flat;
        let mut out = Read::default();
        self.flow(src, range.start, range.end, &mut out);
        self.flat = was;
        let end = out.md.trim_end().len();
        out.cut(end);
        out
    }

    /// Reads `from..end` of a text onto `out`.
    fn flow(&mut self, src: &Src, from: usize, end: usize, out: &mut Read) {
        if self.deep > DEEPEST { return }
        self.deep += 1;
        let text = src.text;
        let mut i = from;
        while i < end {
            let c = text[i..].chars().next().unwrap_or(' ');
            match c {
                '%' => i = comment(text, i).min(end),
                c if c.is_whitespace() => {
                    let to = i + text[i..end].find(|c: char| !c.is_whitespace()).unwrap_or(end - i);
                    if text[i..to].matches('\n').count() > 1 { self.part(out) } else { out.space(src.at(i..to)) }
                    i = to;
                }
                '\\' => i = self.command(src, i, end, out).clamp(i + 1, end),
                '$' => i = self.dollars(src, i, end, out),
                '{' => match group(text, i).filter(|inner| inner.end < end) {
                    Some(inner) => {
                        self.flow(src, inner.start, inner.end, out);
                        i = inner.end + 1;
                    }
                    None => i += 1,
                },
                '}' => i += 1,
                '~' => {
                    out.space(src.at(i..i + 1));
                    i += 1;
                }
                '-' => {
                    let run = text[i..end].bytes().take_while(|b| *b == b'-').count();
                    match run {
                        2 => out.push("–", src.at(i..i + 2), false),
                        3 => out.push("—", src.at(i..i + 3), false),
                        _ => self.letters(src, i..i + run, out),
                    }
                    i += run;
                }
                '`' | '\'' => {
                    let two = text[i + 1..end].starts_with(c);
                    let said = match (c, two) { ('`', true) => "“", ('`', false) => "‘", (_, true) => "”", _ => "’" };
                    let width = 1 + usize::from(two);
                    out.push(said, src.at(i..i + width), false);
                    i += width;
                }
                // A citation the assistant or an older text wrote as Markdown has it stays one (`cite::find`).
                '[' if text[i..end].starts_with("[@") || text[i..end].starts_with("[-@") => match text[i..end].find(']').map(|at| i + at + 1) {
                    Some(to) => {
                        self.cited(src, i..to, out);
                        i = to;
                    }
                    None => {
                        self.letters(src, i..i + 1, out);
                        i += 1;
                    }
                },
                _ => {
                    let to = i + text[i..end].find(|c: char| c.is_whitespace() || "%\\${}~-`'[".contains(c)).filter(|at| *at > 0).unwrap_or_else(|| if c == '[' { 1 } else { end - i });
                    self.letters(src, i..to, out);
                    i = to;
                }
            }
        }
        self.deep -= 1;
    }

    fn part(&mut self, out: &mut Read) {
        if self.flat { let at = out.from.last().map_or(0..0, |last| last.1.end..last.1.end); out.space(at) } else { out.part() }
    }

    /// Letters as they are, those Markdown would read as its own written so that they are not.
    fn letters(&mut self, src: &Src, range: Range<usize>, out: &mut Read) {
        self.say(&src.text[range.clone()], |at| src.at(range.start + at.start..range.start + at.end), src.whole.is_none(), out);
    }

    fn say(&self, words: &str, src: impl Fn(Range<usize>) -> Range<usize>, same: bool, out: &mut Read) {
        for (at, c) in words.char_indices() {
            let here = src(at..at + c.len_utf8());
            let next = words[at + c.len_utf8()..].chars().next();
            let before = out.md.chars().next_back();
            let guarded = match c {
                '*' | '$' | '^' | '~' | '`' | '\\' => true,
                '|' => self.cell,
                '_' => !(before.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)),
                '=' => next == Some('=') || before == Some('='),
                ']' => next == Some('(') || next == Some('{'),
                '<' => self.cell || next.is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!'),
                '#' | '>' | '+' | '-' => out.begins_line() && next.is_none_or(|c| c.is_whitespace() || c == '#' || c == '>' || c == '-'),
                // `2024. ` at the head of a paragraph is no item of a list.
                '.' | ')' => { let line = out.md[out.md.rfind('\n').map_or(0, |at| at + 1)..].trim_start(); !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()) }
                _ => false,
            };
            if guarded { out.push("\\", here.clone(), false) }
            out.push(&words[at..at + c.len_utf8()], here, same);
        }
    }

    /// Words that stand for a command.
    fn stand(&self, words: &str, src: Range<usize>, out: &mut Read) {
        self.say(words, |_| src.clone(), false, out);
    }

    /// What `inner` says between two marks of Markdown, blanks at its ends outside them.
    fn marked(&mut self, open: &str, close: &str, inner: &Read, head: Range<usize>, tail: Range<usize>, out: &mut Read) {
        let words = inner.trimmed();
        if words.is_empty() { return out.append(inner, 0..inner.md.len()) }
        // Marks hold within one paragraph.
        if inner.md[words.clone()].contains('\n') { return out.append(inner, 0..inner.md.len()) }
        if words.start > 0 { out.space(head.clone()) }
        out.push(open, head, false);
        out.append(inner, words.clone());
        out.push(close, tail.clone(), false);
        if words.end < inner.md.len() { out.space(tail) }
    }

    /// The words of a `look` (a command's name) round what is in `inner`.
    fn dressed(&mut self, look: &str, inner: Read, head: Range<usize>, tail: Range<usize>, out: &mut Read) {
        let marks = match look {
            "textbf" | "bfseries" | "bf" | "textsb" => ("**", "**"),
            "textit" | "emph" | "textsl" | "itshape" | "slshape" | "it" | "em" | "sl" => ("*", "*"),
            "underline" | "uline" | "ul" => ("[", "]{.underline}"),
            "sout" | "st" | "xout" => ("~~", "~~"),
            "hl" => ("==", "=="),
            "texttt" | "ttfamily" | "tt" => {
                // Code is said as it is: nothing in it is guarded.
                let words = markdown::plain(&inner.md);
                if words.trim().is_empty() || words.contains('`') { return out.append(&inner, 0..inner.md.len()) }
                return out.push(&format!("`{}`", words.trim()), head.start..tail.end, false);
            }
            "textsuperscript" | "up" => {
                let words = inner.md.trim();
                if words.contains(char::is_whitespace) || words.contains(['$', '{', '}', '_', '^', '[']) || words.is_empty() { return out.append(&inner, 0..inner.md.len()) }
                ("^", "^")
            }
            "textsubscript" => {
                let words = inner.md.trim().to_string();
                let fits = (1..=12).contains(&words.len()) && words.chars().all(|c| c.is_ascii_alphanumeric() || "+-−".contains(c));
                if fits && out.md.chars().next_back().is_some_and(|c| c.is_alphabetic() || ")]*}^".contains(c)) { ("~", "~") } else {
                    return match markdown::lowered(&words) { Some(low) => out.push(&low, head.start..tail.end, false), None => out.append(&inner, 0..inner.md.len()) };
                }
            }
            _ => return out.append(&inner, 0..inner.md.len()),
        };
        self.marked(marks.0, marks.1, &inner, head, tail, out);
    }

    /// `$…$` and `$$…$$`, where one starts at `i`.
    fn dollars(&mut self, src: &Src, i: usize, end: usize, out: &mut Read) -> usize {
        let text = src.text;
        let mark = if text[i..end].starts_with("$$") { "$$" } else { "$" };
        let Some(close) = closing(text, i + mark.len(), end, mark) else {
            self.letters(src, i..i + 1, out);
            return i + 1;
        };
        let after = close + mark.len();
        self.formula(&text[i + mark.len()..close], src.at(i..after), mark == "$$", None, text[after..].starts_with(|c: char| c.is_ascii_digit()), out);
        after
    }

    /// A formula, said in the marks the app reads one by. `number` is what it is numbered; `tight` is whether a figure follows it.
    fn formula(&mut self, tex: &str, src: Range<usize>, display: bool, number: Option<String>, tight: bool, out: &mut Read) {
        let tex = self.math(tex, 0);
        let tex = tex.split_whitespace().collect::<Vec<_>>().join(" ");
        if tex.is_empty() { return }
        if display && !self.flat {
            out.part();
            let tag = number.filter(|_| self.tags && !tex.contains("\\tag")).map(|n| format!(" \\tag{{{n}}}")).unwrap_or_default();
            out.push(&format!("$${tex}{tag}$$"), src, false);
            return out.part();
        }
        // `$x$2` would be two prices to a reader of Markdown.
        let tex = if self.cell { tex.replace('|', "\\vert ") } else { tex };
        out.push(&if tight || tex.contains('$') || tex.ends_with('\\') { format!("\\({tex}\\)") } else { format!("${tex}$") }, src, false);
    }

    /// The TeX of a formula with the person's own commands put in, and without what is no formula in it.
    fn math(&self, tex: &str, deep: usize) -> String {
        let mut out = String::with_capacity(tex.len());
        let mut i = 0;
        while i < tex.len() {
            let c = tex[i..].chars().next().unwrap_or(' ');
            if c == '%' {
                i = comment(tex, i);
                continue;
            }
            let Some((name, end)) = command(tex, i).filter(|_| c == '\\') else {
                out.push(c);
                i += c.len_utf8();
                continue;
            };
            match name {
                "label" => i = argument(tex, end).map_or(end, |(_, end)| end),
                "nonumber" | "notag" => i = end,
                "bm" => { out.push_str("\\boldsymbol"); i = end }
                "mbox" => { out.push_str("\\text"); i = end }
                name => match self.own(name).filter(|_| deep < 12) {
                    Some(own) => {
                        let (said, after) = put_in(own, tex, end);
                        self.put.set(self.put.get() + said.len() + 1);
                        // A command at the end of what it says must not run into the letter after it.
                        out.push_str(&self.math(&said, deep + 1));
                        if said.ends_with(|c: char| c.is_ascii_alphabetic()) && said.contains('\\') && tex[after..].starts_with(|c: char| c.is_ascii_alphabetic()) { out.push(' ') }
                        i = after;
                    }
                    None => {
                        out.push_str(&tex[i..end]);
                        i = end;
                    }
                },
            }
        }
        out
    }

    /// A citation as it reads: its label where the preview has one, else in Markdown's brackets for the exports to write.
    fn cited(&mut self, src: &Src, range: Range<usize>, out: &mut Read) {
        let at = src.at(range.clone());
        if src.whole.is_none() && let Some((_, label)) = self.labels.iter().find(|(place, _)| *place == range) { return out.push(label, at, false) }
        let written = &src.text[range.clone()];
        let Some(cited) = cite_at(written, 0).filter(|_| written.starts_with('\\')) else { return out.push(written, at, src.whole.is_none()) };
        let keys: Vec<&str> = cited.keys.iter().map(|key| &written[key.clone()]).collect();
        let name = |key: &str| self.names.and_then(|names| names(key));
        let beside = |keys: &[&str]| format!("[{}]", keys.iter().map(|key| format!("@{key}")).collect::<Vec<_>>().join("; "));
        let said = match cited.reads {
            Cite::Beside => beside(&keys),
            Cite::Unsaid => return,
            Cite::Year => keys.iter().map(|key| format!("[-@{key}]")).collect::<Vec<_>>().join(" "),
            Cite::Author => keys.iter().map(|key| name(key).unwrap_or_else(|| format!("[@{key}]"))).collect::<Vec<_>>().join("; "),
            Cite::Named => keys.iter().map(|key| match name(key) { Some(name) => format!("{name} [-@{key}]"), None => format!("[@{key}]") }).collect::<Vec<_>>().join("; "),
        };
        out.push(&said, at, false);
    }

    /// The command at `i`; where reading goes on.
    fn command(&mut self, src: &Src, i: usize, end: usize, out: &mut Read) -> usize {
        let text = src.text;
        let Some((name, after)) = command(text, i) else { return i + 1 };
        if name.starts_with(|c: char| !c.is_ascii_alphabetic()) { return self.sign(src, i, after, end, out) }
        let name = name.trim_end_matches('*');
        if let Some(cited) = cite_at(text, i).filter(|cited| cited.whole.end <= end) {
            self.cited(src, cited.whole.clone(), out);
            return cited.whole.end;
        }
        if let Some(own) = self.own(name).filter(|_| self.deep < DEEPEST) {
            let (said, to) = put_in(own, text, after);
            self.put.set(self.put.get() + said.len() + 1);
            let to = to.min(end);
            let whole = src.at(i..to);
            self.flow(&Src { text: &said, whole: Some(whole) }, 0, said.len(), out);
            return to;
        }
        let arg = |at: usize| argument(text, at).filter(|(_, to)| *to <= end);
        // A command that says a sign takes the blank after it, and an empty pair of braces.
        let past = |at: usize| if text[at..end].starts_with("{}") { at + 2 } else if text[at..end].starts_with([' ', '\t']) { at + 1 } else { at };
        if let Some(said) = signs::named(name) {
            self.stand(said, src.at(i..after), out);
            return past(after);
        }
        match name {
            "begin" => return self.surrounding(src, i, end, out),
            // One whose beginning is not here.
            "end" => return arg(after).map_or(after, |(_, to)| to),
            "textbf" | "textsb" | "textit" | "emph" | "textsl" | "underline" | "uline" | "ul" | "sout" | "st" | "xout" | "hl" | "texttt" | "textsuperscript" | "up" | "textsubscript" => {
                let Some((inner, to)) = arg(after) else { return after };
                let words = self.aside(src, inner.clone(), true);
                self.dressed(name, words, src.at(i..inner.start), src.at(inner.end..to), out);
                return to;
            }
            // From here to the end of the group.
            "bfseries" | "bf" | "itshape" | "slshape" | "it" | "em" | "sl" | "ttfamily" | "tt" => {
                let words = self.aside(src, after..end, false);
                self.dressed(name, words, src.at(i..after), src.at(end..end), out);
                return end;
            }
            "textcolor" | "colorbox" => {
                let model = optional(text, after);
                let from = model.as_ref().map_or(after, |model| model.end + 1);
                let Some((color, to)) = arg(from) else { return after };
                let Some((inner, to)) = arg(to) else { return to };
                let named = text[color].trim();
                let key = match model.map(|model| text[model].trim().to_string()).as_deref() {
                    Some("HTML") => crate::tint::key(&format!("#{named}")),
                    Some(_) => None,
                    None => crate::tint::key(&named.to_lowercase()),
                };
                let words = self.aside(src, inner.clone(), true);
                match key {
                    Some(key) => self.marked("[", &format!("]{{{}={key}}}", if name == "colorbox" { "bg" } else { "color" }), &words, src.at(i..inner.start), src.at(inner.end..to), out),
                    None => out.append(&words, 0..words.md.len()),
                }
                return to;
            }
            "color" => {
                let from = optional(text, after).map_or(after, |model| model.end + 1);
                return arg(from).map_or(from, |(_, to)| to);
            }
            "verb" | "lstinline" => {
                let from = optional(text, after).filter(|_| name == "lstinline").map_or(after, |set| set.end + 1);
                let Some(mark) = text[from..end].chars().next() else { return end };
                let from = from + mark.len_utf8();
                let Some(to) = text[from..end].find(if mark == '{' { '}' } else { mark }).map(|at| from + at) else { return from };
                if !text[from..to].contains('`') && from < to { out.push(&format!("`{}`", &text[from..to]), src.at(i..to + 1), false) }
                return to + 1;
            }
            "href" => {
                let Some((address, to)) = arg(after) else { return after };
                let Some((inner, to)) = arg(to) else { return to };
                let words = self.aside(src, inner.clone(), true);
                let address = text[address].replace("\\%", "%").replace("\\#", "#").replace("\\_", "_").replace(')', "%29").replace(' ', "%20");
                self.marked("[", &format!("]({address})"), &words, src.at(i..inner.start), src.at(inner.end..to), out);
                return to;
            }
            "url" | "path" | "nolinkurl" => {
                let Some((inner, to)) = arg(after) else { return after };
                out.push(&text[inner.clone()].replace("\\_", "_").replace("\\%", "%").replace("\\#", "#"), src.at(inner), false);
                return to;
            }
            "ref" | "eqref" | "autoref" | "cref" | "Cref" | "cpageref" | "pageref" | "nameref" | "vref" | "hyperref" => {
                if name == "hyperref" && let Some(_label) = optional(text, after) {
                    let from = optional(text, after).map_or(after, |label| label.end + 1);
                    let Some((inner, to)) = arg(from) else { return from };
                    self.flow(src, inner.start, inner.end, out);
                    return to;
                }
                let Some((inner, to)) = arg(after) else { return after };
                let said = self.referred(name, &text[inner]);
                self.stand(&said, src.at(i..to), out);
                return to;
            }
            "label" => {
                let Some((inner, to)) = arg(after) else { return after };
                self.found.push((text[inner].trim().to_string(), self.here.clone()));
                return to;
            }
            "caption" | "captionof" | "subcaption" => {
                let from = if name == "captionof" { arg(after).map_or(after, |(_, to)| to) } else { after };
                let from = optional(text, from).map_or(from, |short| short.end + 1);
                let Some((inner, to)) = arg(from) else { return from };
                // A float has said it already (`float`).
                if self.captioned && name != "subcaption" { return to }
                let words = self.aside(src, inner, true);
                self.part(out);
                out.append(&words, 0..words.md.len());
                self.part(out);
                return to;
            }
            "includegraphics" => {
                let from = optional(text, after).map_or(after, |set| set.end + 1);
                let Some((inner, to)) = arg(from) else { return from };
                // A picture stands on a line of its own; one in a sentence, a cell or an item is not shown there.
                if self.flat { return to }
                let caption = self.caption.take().unwrap_or_default();
                out.part();
                out.push("![", src.at(i..i + 1), false);
                out.append(&caption, 0..caption.md.len());
                out.push("](", src.at(i..i + 1), false);
                out.push(text[inner.clone()].trim(), src.at(inner), false);
                out.push(")", src.at(to - 1..to), false);
                out.part();
                return to;
            }
            "subfloat" | "subfigure" | "subcaptionbox" => {
                // `\subfloat[caption]{picture}`, `\subcaptionbox{caption}{picture}`.
                let said = if name == "subcaptionbox" { arg(after) } else { optional(text, after).map(|inner| (inner.clone(), inner.end + 1)) };
                let from = said.as_ref().map_or(after, |(_, to)| *to);
                let Some((inner, to)) = arg(from) else { return from };
                if let Some((words, _)) = said { self.caption = Some(self.aside(src, words, true)).filter(|words| !words.md.is_empty()) }
                self.flow(src, inner.start, inner.end, out);
                self.caption = None;
                return to;
            }
            "footnote" | "footnotetext" | "endnote" => {
                let Some((inner, to)) = arg(after) else { return after };
                let words = self.aside(src, inner, true);
                if words.md.is_empty() { return to }
                let (open, close) = if self.numbers.chinese { ("（", "）") } else { (" (", ")") };
                out.push(open, src.at(i..after), false);
                out.append(&words, 0..words.md.len());
                out.push(close, src.at(to - 1..to), false);
                return to;
            }
            "ensuremath" => {
                let Some((inner, to)) = arg(after) else { return after };
                self.formula(&text[inner], src.at(i..to), false, None, text[to..].starts_with(|c: char| c.is_ascii_digit()), out);
                return to;
            }
            "ce" | "cf" => {
                let Some((inner, to)) = arg(after) else { return after };
                out.push(&signs::chemistry(&text[inner]), src.at(i..to), false);
                return to;
            }
            "SI" | "qty" | "si" | "unit" | "num" | "ang" | "SIrange" | "qtyrange" | "numrange" => {
                let from = optional(text, after).map_or(after, |set| set.end + 1);
                let (mut args, mut to) = (vec![], from);
                let takes = match name { "SI" | "qty" | "numrange" => 2, "SIrange" | "qtyrange" => 3, _ => 1 };
                while args.len() < takes && let Some((inner, next)) = arg(to) {
                    args.push(text[inner].to_string());
                    to = next;
                }
                let said = signs::quantity(name, &args);
                out.push(&said, src.at(i..to), false);
                return to;
            }
            "par" | "newline" | "linebreak" | "\\" => {
                if name == "par" { self.part(out) } else { self.broken(src.at(i..after), out) }
                return after;
            }
            "quad" | "qquad" | "enspace" | "thinspace" | "space" | "hfill" | "hspace" | "nobreakspace" => {
                out.space(src.at(i..after));
                return if name == "hspace" { arg(after).map_or(after, |(_, to)| to) } else { past(after) };
            }
            "item" => {
                // One that stands in no list.
                self.part(out);
                return after;
            }
            "newcommand" | "renewcommand" | "providecommand" | "DeclareRobustCommand" | "DeclareMathOperator" | "def" | "newtheorem" => {
                let mut taken = Numbers::default();
                return taken.definition(text, name, after).unwrap_or(after).min(end);
            }
            _ => {}
        }
        if let Some(level) = HEADINGS.iter().position(|known| *known == name) {
            let from = optional(text, after).map_or(after, |short| short.end + 1);
            let Some((inner, to)) = arg(from) else { return from };
            let words = self.aside(src, inner.clone(), true);
            if words.md.trim().is_empty() { return to }
            if let Some(number) = self.ahead.pop() { self.here = (Named::Section, number) }
            let down = (level as u8 + 1).saturating_sub(self.level).max(1);
            out.part();
            out.push(&format!("{} ", "#".repeat(down as usize + 1)), src.at(i..inner.start), false);
            out.append(&words, words.trimmed());
            out.part();
            return to;
        }
        // Commands that set something and say nothing, with the arguments they take.
        if let Some(takes) = signs::silent(name) {
            let mut to = after;
            for _ in 0..takes {
                while let Some(set) = optional(text, to).filter(|set| set.end < end) { to = set.end + 1 }
                let Some((_, next)) = arg(to) else { break };
                to = next;
            }
            return if takes == 0 { past(after) } else { to };
        }
        // An accent by a letter: `\c{c}`, `\v s`.
        if let Some(accent) = signs::accent(name) && let Some((inner, to)) = arg(after) {
            self.stand(&signs::accented(&text[inner], accent), src.at(i..to), out);
            return to;
        }
        // Unknown: the command goes, its words (the groups after it) are read on.
        if let Some(set) = optional(text, after).filter(|set| set.end < end && text[set.end + 1..].starts_with('{')) { return set.end + 1 }
        if text[after..end].starts_with(' ') { after + 1 } else { after }
    }

    /// A line ended by hand.
    fn broken(&mut self, src: Range<usize>, out: &mut Read) {
        if self.cell && !out.md.trim().is_empty() { out.push("<br>", src, false) } else if self.flat { out.space(src) } else { out.part() }
    }

    /// A backslash before what is no letter: `\%`, `\\`, `\,`, `\(`, `\'e`.
    fn sign(&mut self, src: &Src, i: usize, after: usize, end: usize, out: &mut Read) -> usize {
        let text = src.text;
        let c = text[i + 1..after].chars().next().unwrap_or(' ');
        match c {
            '(' | '[' => {
                let mark = if c == '(' { "\\)" } else { "\\]" };
                let Some(close) = text[after..end].find(mark).map(|at| after + at) else { return after };
                self.formula(&text[after..close], src.at(i..close + 2), c == '[', None, text[close + 2..].starts_with(|c: char| c.is_ascii_digit()), out);
                close + 2
            }
            '\\' => {
                let mut to = after + usize::from(text[after..end].starts_with('*'));
                if let Some(gap) = optional(text, to).filter(|gap| gap.start == to + 1) { to = gap.end + 1 }
                self.broken(src.at(i..to), out);
                to
            }
            ',' | ';' | ':' | ' ' | '\n' | '\t' => { out.space(src.at(i..after)); after }
            '!' | '-' | '/' | '@' => after,
            c => {
                if let Some(accent) = signs::accent(&text[i + 1..after]) && let Some((inner, to)) = argument(text, after).filter(|(_, to)| *to <= end) {
                    self.stand(&signs::accented(&text[inner], accent), src.at(i..to), out);
                    return to;
                }
                let mut buffer = [0; 4];
                self.stand(c.encode_utf8(&mut buffer), src.at(i..after), out);
                after
            }
        }
    }

    /// What a reference says: the number of what the label names, with its name where the command says it.
    fn referred(&self, name: &str, labels: &str) -> String {
        let said: Vec<String> = labels.split(',').map(|label| {
            let Some((kind, number)) = self.numbers.labels.get(label.trim()) else { return "??".to_string() };
            match name {
                "eqref" => format!("({number})"),
                "autoref" | "cref" | "Cref" => {
                    let what = match (kind, self.numbers.chinese) {
                        (Named::Section, false) => "Section", (Named::Section, true) => "第",
                        (Named::Figure, false) => "Figure", (Named::Figure, true) => "图",
                        (Named::Table, false) => "Table", (Named::Table, true) => "表",
                        (Named::Equation, false) => "Equation", (Named::Equation, true) => "式",
                        (Named::Theorem, false) => "Theorem", (Named::Theorem, true) => "定理",
                    };
                    let number = if *kind == Named::Equation && name != "autoref" { format!("({number})") } else { number.clone() };
                    if self.numbers.chinese && *kind == Named::Section { format!("第 {number} 节") } else { format!("{what} {number}") }
                }
                // Pages are the PDF's to know.
                "pageref" | "cpageref" | "vref" => "??".to_string(),
                _ => number.clone(),
            }
        }).collect();
        said.join(", ")
    }

    // ---- surroundings

    /// `\begin{…}` at `i` with what stands in it; where reading goes on.
    fn surrounding(&mut self, src: &Src, i: usize, end: usize, out: &mut Read) -> usize {
        let text = src.text;
        let Some((name, inner, after)) = begins(text, i) else { return argument(text, i + 6).map_or(i + 6, |(_, to)| to).min(end) };
        let (inner, after) = (inner.start..inner.end.min(end), after.min(end));
        let whole = src.at(i..after);
        let plain = name.trim_end_matches('*');
        let starred = name.ends_with('*');
        match plain {
            "comment" => {}
            _ if typed(name) => {
                let from = optional(text, inner.start).filter(|set| set.start == inner.start + 1).map_or(inner.start, |set| set.end + 1);
                let from = if plain == "minted" { argument(text, from).map_or(from, |(_, to)| to) } else { from };
                self.typed(src, from..inner.end.max(from), whole, out);
            }
            "tikzpicture" | "pgfpicture" | "algorithm" | "algorithmic" | "algorithm2e" | "forest" | "circuitikz" => self.typed(src, inner, whole, out),
            "math" => self.formula(&text[inner], whole, false, None, false, out),
            "equation" | "displaymath" | "align" | "gather" | "multline" | "eqnarray" | "flalign" | "alignat" | "dmath" | "subequations" => self.equation(src, plain, starred, inner, whole, out),
            "figure" | "table" | "wrapfigure" | "wraptable" | "sidewaysfigure" | "sidewaystable" | "SCfigure" | "algorithm*" => self.float(src, plain.contains("table"), inner, out),
            "tabular" | "tabularx" | "tabulary" | "longtable" | "supertabular" | "xltabular" | "tblr" | "longtblr" => {
                let mut from = inner.start;
                // The width comes before the columns.
                if matches!(plain, "tabularx" | "tabulary" | "xltabular") || (plain == "tabular" && starred) { from = argument(text, from).map_or(from, |(_, to)| to) }
                if let Some(set) = optional(text, from) { from = set.end + 1 }
                let (columns, from) = argument(text, from).map_or((String::new(), from), |(set, to)| (text[set].to_string(), to));
                self.table(src, &columns, from.min(inner.end)..inner.end, whole, out);
            }
            "itemize" | "enumerate" | "description" | "compactitem" | "compactenum" | "inparaenum" => {
                let from = optional(text, inner.start).map_or(inner.start, |set| set.end + 1);
                self.list(src, plain.contains("enum"), from..inner.end, out);
            }
            "quote" | "quotation" | "verse" | "displayquote" => {
                let words = self.aside(src, inner, false);
                self.part(out);
                let mut at = 0;
                for paragraph in words.md.split("\n\n") {
                    if !paragraph.trim().is_empty() {
                        if !self.flat { out.push("> ", whole.clone(), false) }
                        out.append(&words, at..at + paragraph.len());
                        self.part(out);
                    }
                    at += paragraph.len() + 2;
                }
            }
            "thebibliography" => {
                let from = argument(text, inner.start).map_or(inner.start, |(_, to)| to);
                self.flow(src, from.min(inner.end), inner.end, out);
            }
            "proof" => {
                let said = optional(text, inner.start).map(|said| said.end + 1);
                self.part(out);
                out.push(if self.numbers.chinese { "*证明* " } else { "*Proof.* " }, src.at(i..inner.start), false);
                self.flow(src, said.unwrap_or(inner.start), inner.end, out);
                out.space(whole.clone());
                out.push("∎", whole, false);
                self.part(out);
            }
            _ if self.numbers.theorem(name).is_some() || self.numbers.theorem(plain).is_some() => {
                let title = self.numbers.theorem(name).or_else(|| self.numbers.theorem(plain)).unwrap_or_default();
                let number = if starred { String::new() } else {
                    let count = self.count.theorems.entry(plain.to_string()).or_default();
                    *count += 1;
                    count.to_string()
                };
                let was = std::mem::replace(&mut self.here, (Named::Theorem, number.clone()));
                let said = optional(text, inner.start);
                self.part(out);
                let stop = if self.numbers.chinese { "" } else { "." };
                let head = src.at(i..inner.start);
                out.push(&format!("**{title}{}", if number.is_empty() { String::new() } else { format!(" {number}") }), head.clone(), false);
                if let Some(said) = said.clone() {
                    let words = self.aside(src, said, true);
                    let (open, close) = if self.numbers.chinese { ("（", "）") } else { (" (", ")") };
                    out.push(open, head.clone(), false);
                    out.append(&words, 0..words.md.len());
                    out.push(close, head.clone(), false);
                }
                out.push(&format!("{stop}** "), head, false);
                self.flow(src, said.map_or(inner.start, |said| said.end + 1), inner.end, out);
                self.part(out);
                self.here = was;
            }
            "subfigure" | "subtable" => {
                let (from, caption) = (skip_settings(text, inner.clone()), self.caption_in(src, inner.clone()));
                self.caption = caption.filter(|words| !words.md.is_empty());
                let was = std::mem::replace(&mut self.captioned, true);
                self.flow(src, from, inner.end, out);
                (self.captioned, self.caption) = (was, None);
            }
            // What only places what stands in it, and what is not known.
            _ => {
                let from = if matches!(plain, "minipage" | "adjustbox" | "multicols" | "spacing" | "tablenotes" | "threeparttable" | "adjustwidth" | "landscape" | "turn" | "rotate" | "scope" | "resizebox") { skip_settings(text, inner.clone()) } else { optional(text, inner.start).filter(|set| set.start == inner.start + 1).map_or(inner.start, |set| set.end + 1) };
                self.part(out);
                self.flow(src, from, inner.end, out);
                self.part(out);
            }
        }
        after
    }

    /// Text set as it is typed: a block of code.
    fn typed(&mut self, src: &Src, inner: Range<usize>, whole: Range<usize>, out: &mut Read) {
        let raw = &src.text[inner.clone()];
        let lead = raw.find(|c: char| c != ' ' && c != '\t').filter(|at| raw[*at..].starts_with('\n')).map_or(0, |at| at + 1);
        let words = raw[lead..].trim_end();
        if self.flat { return if !words.contains(['`', '\n']) && !words.is_empty() { out.push(&format!("`{words}`"), whole, false) } }
        out.part();
        let fence = if words.contains("```") { "~~~~" } else { "```" };
        out.push(&format!("{fence}\n"), whole.clone(), false);
        let from = inner.start + lead;
        out.push(words, src.at(from..from + words.len()), src.whole.is_none());
        out.push(&format!("\n{fence}"), whole, false);
        out.part();
    }

    fn equation(&mut self, src: &Src, name: &str, starred: bool, inner: Range<usize>, whole: Range<usize>, out: &mut Read) {
        let text = &src.text[inner.clone()];
        if name == "subequations" { return self.flow(src, inner.start, inner.end, out) }
        let counted = !starred && name != "displaymath";
        let lined = matches!(name, "align" | "gather" | "eqnarray" | "flalign" | "alignat");
        let columns = if name == "alignat" { argument(text, 0).map_or(0, |(_, to)| to) } else { 0 };
        let body = &text[columns..];
        // Each line has a number unless it says it has none.
        let mut numbers = vec![];
        for row in rows_of(body, lined) {
            let labels = labels_in(&body[row.clone()]);
            let silent = !counted || body[row.clone()].contains("\\nonumber") || body[row.clone()].contains("\\notag") || body[row.clone()].trim().is_empty();
            if !silent {
                self.count.equation += 1;
                numbers.push(self.count.equation);
            }
            for label in labels { self.found.push((label, (Named::Equation, if silent { "??".into() } else { self.count.equation.to_string() }))) }
        }
        let number = match numbers.as_slice() { [] => None, [one] => Some(one.to_string()), [first, .., last] => Some(format!("{first}–{last}")) };
        let tex = match name {
            "align" | "eqnarray" | "flalign" | "alignat" => {
                // `a &=& b` is how eqnarray aligns.
                let body = if name == "eqnarray" { body.replace("&=&", "&=") } else { body.to_string() };
                format!("\\begin{{aligned}}{}\\end{{aligned}}", body.trim().trim_end_matches("\\\\"))
            }
            "gather" | "multline" => format!("\\begin{{gathered}}{}\\end{{gathered}}", body.trim().trim_end_matches("\\\\")),
            _ => body.to_string(),
        };
        self.formula(&tex, whole, true, number, false, out);
    }

    /// The caption written right in a float, not one of a part of it.
    fn caption_in(&mut self, src: &Src, inner: Range<usize>) -> Option<Read> {
        let text = src.text;
        let mut at = inner.start;
        while at < inner.end {
            match text.as_bytes()[at] {
                b'%' => at = comment(text, at),
                b'\\' => {
                    let Some((name, end)) = command(text, at) else { break };
                    match name.trim_end_matches('*') {
                        "caption" => {
                            let from = optional(text, end).map_or(end, |short| short.end + 1);
                            let (words, _) = argument(text, from)?;
                            return Some(self.aside(src, words, true));
                        }
                        "begin" => match begins(text, at).filter(|(name, ..)| name.starts_with("sub") || typed(name)) {
                            Some((_, _, after)) => at = after,
                            None => at = end,
                        },
                        _ => at = end,
                    }
                }
                _ => at += 1,
            }
        }
        None
    }

    fn float(&mut self, src: &Src, table: bool, inner: Range<usize>, out: &mut Read) {
        let from = skip_settings(src.text, inner.clone());
        let caption = self.caption_in(src, inner.clone());
        let shown = pictures_in(&src.text[inner.clone()]);
        let was = self.here.clone();
        let count = if table { &mut self.count.table } else { &mut self.count.figure };
        if caption.is_some() { *count += 1 }
        let number = count.to_string();
        self.here = (if table { Named::Table } else { Named::Figure }, number.clone());
        // The number LaTeX will print, unless the words begin with one typed by hand.
        let legend = caption.map(|words| {
            let mut said = Read::default();
            let at = words.from.first().map_or(inner.start..inner.start, |first| first.1.start..first.1.start);
            if manuscript::legend_label(&markdown::plain(&words.md)).is_none() {
                let label = match (table, self.numbers.chinese) { (true, true) => "表", (true, false) => "Table", (false, true) => "图", (false, false) => "Figure" };
                said.push(&format!("{label} {number}{}", if self.numbers.chinese { " " } else { ". " }), at, false);
            }
            said.append(&words, 0..words.md.len());
            said
        });
        let was_captioned = std::mem::replace(&mut self.captioned, true);
        let one = !table && shown == 1;
        if one { self.caption = legend.clone() }
        self.part(out);
        // A table's title stands over it, wherever it is written.
        if table && let Some(words) = &legend { out.append(words, 0..words.md.len()); self.part(out) }
        self.flow(src, from, inner.end, out);
        self.part(out);
        if !table && !one && let Some(words) = &legend { out.append(words, 0..words.md.len()); self.part(out) }
        (self.captioned, self.caption, self.here) = (was_captioned, None, was);
    }

    fn list(&mut self, src: &Src, counts: bool, inner: Range<usize>, out: &mut Read) {
        let text = src.text;
        let nested = self.lists > 0;
        // A list in a cell or a caption is its words.
        let inline = self.flat && !nested;
        if !inline { if nested { let end = out.md.trim_end_matches(' ').len(); out.cut(end) } else { out.part() } }
        self.lists += 1;
        for (n, (mark, item)) in items(text, inner).into_iter().enumerate() {
            let own = optional(text, item.start).filter(|own| text[item.start..own.start].trim() == "[");
            let from = own.as_ref().map_or(item.start, |own| own.end + 1);
            if !inline {
                if !out.md.is_empty() && !out.md.ends_with('\n') { out.md.push('\n') }
                let bullet = if counts && own.is_none() { format!("{}. ", n + 1) } else { "- ".to_string() };
                out.push(&format!("{}{bullet}", "   ".repeat(self.lists - 1)), src.at(mark), false);
            } else if n > 0 { out.space(src.at(mark)) }
            if let Some(own) = own {
                let words = self.aside(src, own.clone(), true);
                if counts { out.append(&words, 0..words.md.len()) } else { self.marked("**", "**", &words, src.at(own.start..own.start), src.at(own.end..own.end), out) }
                out.space(src.at(own.end..own.end));
            }
            let words = self.aside(src, from..item.end, true);
            let lead = words.md.len() - words.md.trim_start_matches(' ').len();
            out.append(&words, lead..words.md.len());
        }
        self.lists -= 1;
        if !inline { if nested { out.md.push('\n') } else { out.part() } }
    }

    fn table(&mut self, src: &Src, columns: &str, inner: Range<usize>, whole: Range<usize>, out: &mut Read) {
        let text = src.text;
        let sides = sides(columns);
        let mut grid: Vec<Vec<Read>> = vec![];
        // How many rows each column is still under a cell from above, by where that cell stands.
        let mut under: Vec<usize> = vec![];
        let was = (self.flat, self.cell, self.lists);
        (self.flat, self.cell, self.lists) = (true, true, 0);
        let marked = |mark: &str| Read { md: mark.to_string(), from: vec![(0..mark.len(), whole.clone(), false)] };
        for row in table_rows(text, inner) {
            let mut cells: Vec<Read> = vec![];
            for cell in row {
                let (mut cell, mut wide, mut high) = (cell, 1, 1);
                // `\multicolumn{2}{c}{…}`, `\multirow{2}{*}{…}`, either in the other.
                while let Some((name, end)) = command(text, skip_blanks(text, cell.start)).filter(|(name, _)| matches!(*name, "multicolumn" | "multirow" | "multirowcell" | "SetCell")) {
                    let mut at = end;
                    if let Some(set) = optional(text, at) { at = set.end + 1 }
                    let Some((n, mut at)) = argument(text, at) else { break };
                    let n = text[n].trim().trim_start_matches('-').parse::<usize>().unwrap_or(1).clamp(1, 60);
                    if let Some(set) = optional(text, at) { at = set.end + 1 }
                    let Some((_, mut at)) = argument(text, at) else { break };
                    if let Some(set) = optional(text, at) { at = set.end + 1 }
                    let Some((words, _)) = argument(text, at) else { break };
                    if name == "multicolumn" { wide = n } else { high = n }
                    cell = words;
                }
                let words = self.aside(src, cell, true);
                let c = cells.len();
                if under.len() < c + wide { under.resize(c + wide, 0) }
                let words = Read { md: words.md.clone(), from: words.from.clone() };
                if under[c] > 0 && words.md.trim().is_empty() {
                    for column in &mut under[c..c + wide] { *column = column.saturating_sub(1) }
                    cells.push(marked("^"));
                } else {
                    for column in &mut under[c..c + wide] { *column = high - 1 }
                    cells.push(words);
                }
                for _ in 1..wide { cells.push(marked("<")) }
            }
            if cells.iter().all(|cell| cell.md.trim().is_empty()) { continue }
            grid.push(cells);
        }
        (self.flat, self.cell, self.lists) = was;
        let width = grid.iter().map(Vec::len).max().unwrap_or(0).max(sides.len().min(60));
        if grid.is_empty() || width == 0 { return }
        if self.flat {
            for cell in grid.iter().flatten().filter(|cell| !matches!(cell.md.as_str(), "" | "<" | "^")) { out.space(whole.clone()); out.append(cell, 0..cell.md.len()) }
            return;
        }
        out.part();
        for (r, row) in grid.iter().enumerate() {
            if r > 0 { out.md.push('\n') }
            out.md.push('|');
            for c in 0..width {
                out.md.push(' ');
                if let Some(cell) = row.get(c) { let words = cell.trimmed(); out.append(cell, words) }
                out.md.push_str(" |");
            }
            if r == 0 {
                out.md.push_str("\n|");
                for c in 0..width { out.md.push_str(match sides.get(c) { Some('c') => ":---:|", Some('r') => "---:|", _ => "---|" }) }
            }
        }
        out.part();
    }
}

/// What a person's command says with its arguments put in, read from `at`; and where the arguments end.
fn put_in(own: &Macro, text: &str, mut at: usize) -> (String, usize) {
    let mut args: Vec<String> = vec![];
    if let Some(usual) = &own.usual {
        match optional(text, at) {
            Some(said) => { args.push(text[said.clone()].to_string()); at = said.end + 1 }
            None => args.push(usual.clone()),
        }
    }
    while args.len() < own.takes && let Some((said, end)) = argument(text, at) {
        args.push(text[said].to_string());
        at = end;
    }
    let mut out = own.says.clone();
    for n in (1..=own.takes.min(9)).rev() { out = out.replace(&format!("#{n}"), args.get(n - 1).map_or("", String::as_str)) }
    if own.takes == 0 && text[at..].starts_with("{}") { at += 2 }
    (out, at)
}

// ---- a section, read

/// A section's text as the preview draws it: its citations as `labels` (`cite::Formatter::labels` of that text) say
/// they read, its references as the numbers the PDF gives.
pub fn read(section: &str, body: &str, numbers: &Numbers, labels: &[(Range<usize>, String)]) -> Read {
    let mut out = Read::default();
    Reader::new(numbers, section, labels, None, true).flow(&Src::here(body), 0, body.len(), &mut out);
    let end = out.md.trim_end().len();
    out.cut(end);
    out
}

/// A manuscript written in LaTeX as one written in Markdown, for everything that is made from Markdown: a Word file,
/// a Markdown file, the clipboard. `names` gives the authors of the paper with a key, for a citation that says them
/// in the sentence. One written in Markdown is given back as it is.
pub fn as_markdown(manuscript: &Manuscript, names: Option<Names>) -> Manuscript {
    if manuscript.format != Format::Tex { return manuscript.clone() }
    let numbers = Numbers::of(manuscript);
    let line = |words: &str| {
        let mut out = Read::default();
        let mut reader = Reader::new(&numbers, "", &[], names, false);
        reader.flat = true;
        reader.flow(&Src::here(words), 0, words.len(), &mut out);
        out.md.trim().to_string()
    };
    let sections = manuscript.sections.iter().map(|section| {
        let mut out = Read::default();
        Reader::new(&numbers, &section.id, &[], names, false).flow(&Src::here(&section.body), 0, section.body.len(), &mut out);
        Section { name: markdown::plain(&line(&section.name)).trim().to_string(), body: out.md.trim_end().to_string(), format: Format::Markdown, ..section.clone() }
    }).collect();
    Manuscript { title: line(&manuscript.title), sections, format: Format::Markdown, preamble: String::new(), ..manuscript.clone() }
}

/// A few words of LaTeX as the Markdown they read as, by themselves: a comment's quotation, a proposal on a card.
pub fn aside(text: &str) -> Read {
    let mut out = Read::default();
    let numbers = Numbers::default();
    Reader::new(&numbers, "", &[], None, false).flow(&Src::here(text), 0, text.len(), &mut out);
    let end = out.md.trim_end().len();
    out.cut(end);
    out
}

/// A text of LaTeX as its words alone.
pub fn plain(text: &str) -> String {
    markdown::plain(&aside(text).md)
}

/// The headings written in the text of a section `level` deep, as `manuscript::heads` gives those of Markdown.
pub fn heads(body: &str, level: u8) -> Vec<Head> {
    headings(body).into_iter().filter_map(|(at, end, depth, words)| {
        let line = body[..at].rfind('\n').map_or(0, |n| n + 1)..body[end..].find('\n').map_or(body.len(), |n| end + n);
        let name = plain(&body[words]).split_whitespace().collect::<Vec<_>>().join(" ");
        (!name.is_empty()).then_some(Head { line, down: depth.saturating_sub(level).max(1), name })
    }).collect()
}

/// How deep each heading written in a text is in the manuscript, and whether it is one without a number.
pub(crate) fn written_heads(body: &str) -> Vec<(u8, bool)> {
    headings(body).into_iter().filter(|(.., words)| !aside(&body[words.clone()]).md.trim().is_empty()).map(|(at, _, depth, _)| (depth, command(body, at).is_some_and(|(name, _)| name.ends_with('*')))).collect()
}

/// What a text uses: its commands, `\\name`, and its surroundings, `name`.
pub(crate) fn used(text: &str) -> Vec<String> {
    let (mut out, mut at) = (vec![], 0);
    while at < text.len() {
        match text.as_bytes()[at] {
            b'%' => at = comment(text, at),
            b'\\' => {
                let Some((name, end)) = command(text, at) else { break };
                out.push(format!("\\{}", name.trim_end_matches('*')));
                if name == "begin" && let Some(inner) = group(text, end) { out.push(text[inner].trim_end_matches('*').to_string()) }
                at = begins(text, at).filter(|(name, ..)| typed(name)).map_or(end, |(_, _, after)| after);
            }
            _ => at += 1,
        }
    }
    out
}

/// A text without its comments.
pub(crate) fn uncommented(text: &str) -> String {
    text.split('\n').map(|line| {
        let mut escaped = false;
        let end = line.char_indices().find(|(_, c)| { let ends = *c == '%' && !escaped; escaped = *c == '\\' && !escaped; ends }).map_or(line.len(), |(at, _)| at);
        &line[..end]
    }).collect::<Vec<_>>().join("\n")
}

/// The statements texts define (`\newtheorem`).
pub(crate) fn theorems_in(texts: &[&str]) -> Vec<String> {
    let mut numbers = Numbers::default();
    for text in texts { numbers.define(text) }
    numbers.theorems.into_keys().collect()
}

/// The pictures of a text, in order: each with the whole of what shows it, a figure with its caption or the command alone.
pub fn pictures(body: &str) -> Vec<PictureLine> {
    let mut out = vec![];
    let mut at = 0;
    // The float being read: where it ends, its place and its caption.
    let mut float: Option<(Range<usize>, String)> = None;
    while at < body.len() {
        if float.as_ref().is_some_and(|(whole, _)| at >= whole.end) { float = None }
        match body.as_bytes()[at] {
            b'%' => at = comment(body, at),
            b'\\' => {
                let Some((name, end)) = command(body, at) else { break };
                match name.trim_end_matches('*') {
                    "begin" => match begins(body, at) {
                        Some((name, _, after)) if typed(name) => at = after,
                        Some((name, inner, after)) => {
                            if name.trim_end_matches('*').ends_with("figure") && float.is_none() {
                                let caption = captions_in(&body[inner.clone()]).into_iter().next().map(|words| body[inner.start + words.start..inner.start + words.end].to_string()).unwrap_or_default();
                                float = Some((at..after, caption));
                            }
                            at = end;
                        }
                        None => at = end,
                    },
                    "includegraphics" => {
                        let from = optional(body, end).map_or(end, |set| set.end + 1);
                        let Some((inner, to)) = argument(body, from) else { at = end; continue };
                        let word = body[inner.clone()].trim();
                        let lead = body[inner.clone()].len() - body[inner.clone()].trim_start().len();
                        let place = inner.start + lead..inner.start + lead + word.len();
                        let (line, caption) = float.clone().unwrap_or((at..to, String::new()));
                        out.push(PictureLine { line, caption, address: word.to_string(), place });
                        at = to;
                    }
                    _ => at = end,
                }
            }
            _ => at += 1,
        }
    }
    out
}

// ---- writing it

/// Words with the citations Markdown has (`[@Key, p. 5]`) as commands: what the assistant wrote or a list of papers
/// gave, before it is put into a text of LaTeX. natbib has no page of its own for each of several papers: it goes.
pub fn commanded(text: &str) -> String {
    let mut out = text.to_string();
    let mut groups: Vec<(Range<usize>, Vec<Range<usize>>)> = vec![];
    for (group, key) in crate::cite::keys_and_groups(text) {
        match groups.last_mut().filter(|(last, _)| *last == group) { Some((_, keys)) => keys.push(key), None => groups.push((group, vec![key])) }
    }
    for (group, keys) in groups.into_iter().rev().filter(|(group, _)| text[group.clone()].starts_with('[')) {
        let named: Vec<&str> = keys.iter().map(|key| text[key.clone()].trim_start_matches('@')).collect();
        let after = text[keys[keys.len() - 1].end..group.end - 1].trim().trim_start_matches([',', '，']).trim();
        let page = if keys.len() == 1 && !after.is_empty() { format!("[{}]", after.replacen("p. ", "p.~", 1).replace('%', "\\%").replace('_', "\\_")) } else { String::new() };
        // `[-@Key]`: the year alone, its authors in the sentence.
        let command = if text[group.clone()].starts_with("[-@") { "citeyearpar" } else { "citep" };
        out.replace_range(group, &format!("\\{command}{page}{{{}}}", named.join(",")));
    }
    out
}

/// A table to begin with (`manuscript::starter`) as LaTeX.
pub fn starter(kind: manuscript::Starter, language: &str) -> String {
    crate::latex::from_markdown(&format!("Table 1. {}\n\n{}", if language == "zh" { "表题" } else { "Caption" }, manuscript::starter(kind, language)), 1, language == "zh")
        .replace("\\label{tab:1}", "\\label{tab:}")
}

/// A figure to stand in a text: the picture, its caption, and a label to refer to it by. The label is short enough to
/// be typed: the first words of the caption (`fig:number-of-cells`), or the end of the file's name when it has none in
/// letters a label is written in.
pub fn figure(caption: &str, address: &str) -> String {
    let caption = caption.split_whitespace().collect::<Vec<_>>().join(" ");
    let said = plain(&caption);
    let words: Vec<String> = said.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).take(3).map(str::to_ascii_lowercase).collect();
    let label = if words.len() == 3 && said.is_ascii() { words.join("-") } else {
        let stem: Vec<char> = address.rsplit('/').next().and_then(|name| name.split('.').next()).unwrap_or("").chars().filter(char::is_ascii_alphanumeric).collect();
        stem[stem.len().saturating_sub(6)..].iter().collect()
    };
    format!("\\begin{{figure}}[htbp]\n\\centering\n\\includegraphics[width=\\linewidth]{{{address}}}\n\\caption{{{caption}}}\n\\label{{fig:{label}}}\n\\end{{figure}}")
}

/// A heading `depth` deep in the manuscript.
pub fn heading(depth: u8, name: &str) -> String {
    format!("\\{}{{{name}}}", HEADINGS[(depth.clamp(1, 5) - 1) as usize])
}

/// Words put in `command`, or taken out of it when they stand in it already: what `text` becomes, as one change
/// (the stretch replaced and what with), and what is selected then. Blanks at the ends stay outside.
pub fn wrap(text: &str, sel: Range<usize>, command_name: &str) -> (Range<usize>, String, Range<usize>) {
    let words = &text[sel.clone()];
    let sel = sel.start + words.len() - words.trim_start().len()..sel.end - (words.len() - words.trim_end().len());
    let sel = if sel.start > sel.end { sel.end..sel.end } else { sel };
    let open = format!("\\{command_name}{{");
    // All of it selected, command and braces.
    if text[sel.clone()].starts_with(&open) && group(text, sel.start + open.len() - 1).is_some_and(|inner| inner.end + 1 == sel.end) {
        let inner = &text[sel.start + open.len()..sel.end - 1];
        return (sel.clone(), inner.to_string(), sel.start..sel.start + inner.len());
    }
    if text[..sel.start].ends_with(&open) && group(text, sel.start - 1).is_some_and(|inner| inner.end == sel.end) {
        let whole = sel.start - open.len()..sel.end + 1;
        return (whole.clone(), text[sel.clone()].to_string(), whole.start..whole.start + sel.len());
    }
    let from = sel.start + open.len();
    (sel.clone(), format!("{open}{}}}", &text[sel.clone()]), from..from + sel.len())
}

pub use manuscript::Format;

/// Whether the words round `at` are where an item of a list is written, and what a new line there begins with; the
/// second is whether the item is empty, which ends the list.
pub fn continued(text: &str, at: usize) -> Option<(String, bool, usize)> {
    let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let line = &text[start..text[at..].find('\n').map_or(text.len(), |n| at + n)];
    let lead = line.len() - line.trim_start().len();
    let rest = line[lead..].strip_prefix("\\item").filter(|rest| !rest.starts_with(|c: char| c.is_ascii_alphabetic()))?;
    if at < start + lead + 5 { return None }
    Some((format!("{}\\item ", &line[..lead]), rest.trim().is_empty(), start))
}

#[cfg(test)]
mod tests;
