//! A file translated where it stands (工具 › 翻译): a Word file, slides, Markdown, an EPUB or a PDF goes in, and the same file
//! comes out with other words in it. Its layout, pictures, tables, formulas and citations are not made again, they are
//! what they were.
//!
//! - `tags`    a paragraph as a model is sent it, what is no text standing in it as signs
//! - `office`  .docx and .pptx
//! - `md`      .md
//! - `epub`    .epub
//! - `pdf`     .pdf: the words taken out of the page (`content`) and others set in their boxes, in the fonts of `fonts`
//!
//! What is common is here: the paragraphs worth asking about (`Document::wanted`), several of them to a request
//! (`chunks`), what the request says (`instructions`), and the answer read back (`read_answer`). Who sends the
//! requests is `wisp_net::inplace`.

mod content;
mod epub;
mod fonts;
mod md;
mod office;
mod pdf;
mod tags;

use crate::structure::{self, is_cjk};
use anyhow::{Result, bail};
use std::collections::HashSet;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind { Word, Slides, Markdown, Epub, Pdf }

/// The endings of the files taken in.
pub const EXTENSIONS: [&str; 6] = ["pdf", "docx", "pptx", "epub", "md", "markdown"];

impl Kind {
    pub fn of(path: &Path) -> Option<Kind> {
        Some(match path.extension()?.to_str()?.to_lowercase().as_str() {
            "docx" => Kind::Word,
            "pptx" => Kind::Slides,
            "md" | "markdown" => Kind::Markdown,
            "epub" => Kind::Epub,
            "pdf" => Kind::Pdf,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self { Kind::Word => "Word", Kind::Slides => "PowerPoint", Kind::Markdown => "Markdown", Kind::Epub => "EPUB", Kind::Pdf => "PDF" }
    }
}

/// A paragraph of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    /// As it is sent, signs included.
    pub text: String,
    pub heading: bool,
    /// Left as it is in any language: an entry of a list of references.
    pub skip: bool,
    /// Paragraphs of two groups are not sent together (a slide's and its notes').
    pub group: usize,
}

enum Body {
    Office(office::File),
    Markdown(md::File),
    Epub(epub::File),
    Pdf(Box<pdf::File>),
}

/// A file read, ready to be written again with other words.
pub struct Document {
    pub kind: Kind,
    pub units: Vec<Unit>,
    body: Body,
}

/// A file written.
#[derive(Debug, Default)]
pub struct Written {
    pub bytes: Vec<u8>,
    /// Pages of a PDF whose own words could not be taken out: they are covered.
    pub covered: usize,
    /// Paragraphs of a PDF whose words are smaller than can be read well.
    pub small: usize,
}

/// The colour a page has at a place (points from its top left), for a page whose words can only be covered: the page's
/// number from 0, and the box.
pub type Ground<'a> = &'a (dyn Fn(usize, [f32; 4]) -> Option<[u8; 3]> + Sync);

impl Document {
    pub fn read(kind: Kind, bytes: Vec<u8>) -> Result<Document> {
        let (units, body) = match kind {
            Kind::Word | Kind::Slides => {
                let mut file = if kind == Kind::Word { office::word(&bytes)? } else { office::slides(&bytes)? };
                (file.units(), Body::Office(file))
            }
            Kind::Markdown => {
                let Ok(text) = String::from_utf8(bytes) else { bail!("这个文件不是 UTF-8 编码的文本，读不了。") };
                let file = md::read(&text);
                (file.units(), Body::Markdown(file))
            }
            Kind::Epub => {
                let file = epub::read(&bytes)?;
                (file.units(), Body::Epub(file))
            }
            Kind::Pdf => {
                let file = pdf::read(bytes)?;
                (file.units(), Body::Pdf(Box::new(file)))
            }
        };
        if units.is_empty() { bail!("没有从这个文件里读出要翻译的文字。") }
        Ok(Document { kind, units, body })
    }

    /// Whether the file had revisions that are not accepted yet: a translated paragraph reads as if they were.
    pub fn revised(&self) -> bool {
        matches!(&self.body, Body::Office(file) if file.revised)
    }

    /// The language most of it is written in, a code of `manuscript::LANGUAGES`.
    pub fn language(&self) -> &'static str {
        let mut text = String::new();
        for unit in self.units.iter().filter(|unit| !unit.skip) {
            text.push_str(&tags::plain(&unit.text));
            text.push('\n');
            if text.len() > 40_000 { break }
        }
        crate::glossary::text_language(&text, "en")
    }

    /// The units to be translated into `to`: not those that say nothing in words, nor those in that language already.
    pub fn wanted(&self, to: &str) -> Vec<usize> {
        let from = self.language();
        self.units.iter().enumerate().filter(|(_, unit)| !unit.skip && worth(&tags::plain(&unit.text), from, to)).map(|(at, _)| at).collect()
    }

    /// The file with what `said` gives for a unit in its place, or after it with `both`.
    pub fn write(&self, said: &dyn Fn(usize) -> Option<String>, both: bool, to: &str, ground: Ground) -> Result<Written> {
        Ok(match &self.body {
            Body::Office(file) => Written { bytes: file.write(said, both, to), ..Written::default() },
            Body::Markdown(file) => Written { bytes: file.write(said, both), ..Written::default() },
            Body::Epub(file) => Written { bytes: file.write(said, both, self.language(), to), ..Written::default() },
            Body::Pdf(file) => file.write(said, both, to, ground)?,
        })
    }
}

/// Whether a paragraph is worth a request: words, and not of the language asked for.
fn worth(text: &str, from: &str, to: &str) -> bool {
    let far = text.chars().filter(|c| is_cjk(*c)).count();
    let letters = text.chars().filter(|c| c.is_alphabetic()).count() - far;
    if far + letters == 0 { return false }
    let kana = text.chars().any(|c| matches!(c, '\u{3041}'..='\u{30fa}'));
    match (to, from) {
        // A character says about as much as three letters do.
        ("zh", _) if !kana && far * 3 >= letters => false,
        ("ja", _) if kana => false,
        ("zh" | "ja", _) => letters >= 2 || far > 0,
        // Out of Chinese: what stands in Latin letters already is a name, a formula, the English abstract.
        (_, "zh" | "ja") => far > 0,
        _ => letters >= 2,
    }
}

/// Whether a line opens the list of references, ends it (a heading of something else), or neither.
fn reference_heading(text: &str, heading: bool) -> Option<bool> {
    let text = text.trim();
    if text.chars().count() > 60 || (!heading && text.ends_with(['.', '。', ',', '，', ';', '；'])) { return None }
    if crate::translation::reference_list(text) { return Some(true) }
    (heading || structure::canonical(text).is_some_and(|part| part != structure::SKIP)).then_some(false)
}

/// As much of a file as goes into one request: in bytes, and in paragraphs.
const CHUNK: usize = 3600;
const CHUNK_UNITS: usize = 24;

/// The units `wanted`, each text once, as they are sent together: neighbours, so that a model reads each paragraph
/// with those around it.
pub fn chunks(units: &[Unit], wanted: &[usize]) -> Vec<Vec<usize>> {
    let (mut out, mut seen): (Vec<Vec<usize>>, HashSet<&str>) = (vec![], HashSet::new());
    let mut size = 0;
    for &at in wanted {
        let unit = &units[at];
        if !seen.insert(&unit.text) { continue }
        match out.last_mut().filter(|chunk| size + unit.text.len() <= CHUNK && chunk.len() < CHUNK_UNITS && units[chunk[0]].group == unit.group) {
            Some(chunk) => { chunk.push(at); size += unit.text.len() }
            None => { out.push(vec![at]); size = unit.text.len() }
        }
    }
    out
}

fn name_of(code: &str) -> &'static str {
    match code { "zh" => "简体中文", code => crate::manuscript::LANGUAGES.iter().find(|(known, _)| *known == code).map_or("英文", |(_, name)| name) }
}

/// What a model is told of a chunk: `terms` are the file's own (source, translation) that stand in it, `usual` what
/// the person asks of every translation (设置 › 任务).
pub fn instructions(kind: Kind, to: &str, terms: &[(String, String)], usual: &str) -> String {
    let language = name_of(to);
    let mut out = format!(
        "你是翻译助手。用户给出一份{}文件里先后相连的几段文字，每段写在 <pN> 和 </pN> 之间，N 是段号。把每一段都译成{language}：意思准确，用这个领域惯用的说法，读起来像直接用{language}写的，不逐字直译；数字、公式、变量、基因名、物种学名、人名和网址原样。\n\
         段里的记号要留在译文里：<gN>…</gN> 包住的词是链接、加粗、斜体、上标一类，译文里用同样的记号包住对应的词；<xN/> 是图、公式、引文一类不译的东西，原样放在对应的位置，每个恰好出现一次。不要自己加记号。\n",
        kind.label()
    );
    match kind {
        Kind::Markdown => out.push_str("Markdown 的记号（**加粗**、*斜体*、\\ 转义）照原样留在对应的词上。\n"),
        Kind::Slides => out.push_str("这是幻灯片：译文和原文一样简短。\n"),
        Kind::Pdf => out.push_str("文字是从版面上读出来的：断开的词、混进来的行号和乱掉的空格按意思理顺。上标写成 ¹²³ 这样的字，原样保留。\n"),
        Kind::Epub => out.push_str("这是一本书的正文，连同它的书名和目录。\n"),
        Kind::Word => {}
    }
    out.push_str("每段译文写在同号的 <pN> 和 </pN> 之间，一段对一段：不合并、不拆分、不漏段。只输出这些，不加解释。");
    if !usual.trim().is_empty() { out.push_str(&format!("\n\n用户平时对翻译的要求如下，译成什么语言、怎样写段号以上面说的为准：\n{}", usual.trim())) }
    crate::glossary::instructions(&out, terms, "")
}

/// A chunk as the message that is sent.
pub fn message(units: &[Unit], chunk: &[usize]) -> String {
    chunk.iter().enumerate().map(|(n, at)| format!("<p{0}>{1}</p{0}>", n + 1, units[*at].text)).collect::<Vec<_>>().join("\n")
}

/// The answer to a chunk: each unit's translation, none for one left out.
pub fn read_answer(units: &[Unit], chunk: &[usize], answer: &str) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = (1..=chunk.len()).map(|n| {
        let (open, close) = (format!("<p{n}>"), format!("</p{n}>"));
        let start = answer.find(&open)? + open.len();
        let rest = &answer[start..];
        // One not closed ends where the next begins.
        let end = rest.find(&close).or_else(|| rest.find(&format!("<p{}>", n + 1))).unwrap_or(rest.len());
        Some(rest[..end].trim().to_string()).filter(|text| !text.is_empty())
    }).collect();
    // Asked for one, a model may answer with that alone.
    if chunk.len() == 1 && out[0].is_none() && !answer.contains("<p") && !answer.trim().is_empty() { out[0] = Some(answer.trim().to_string()) }
    for (said, at) in out.iter_mut().zip(chunk) {
        // Far longer than what it translates: the model wrote on, or ran two together.
        if said.as_ref().is_some_and(|said| said.len() > units[*at].text.len() * 6 + 200) { *said = None }
    }
    out
}

/// Whether a translation has all the signs its source has.
pub fn whole(unit: &Unit, said: &str) -> bool {
    tags::kept(&unit.text, said)
}

/// The text a model is asked to find the file's terms in: its paragraphs without their signs, as many as are read.
pub fn terms_text(units: &[Unit], wanted: &[usize]) -> String {
    let mut out = String::new();
    for &at in wanted {
        if out.len() > crate::glossary::PROPOSE_LIMIT { break }
        out.push_str(&tags::plain(&units[at].text));
        out.push('\n');
    }
    out
}

/// The terms of a table (Chinese, other) as a translation from `from` to `to` goes by them.
pub fn directed(terms: Vec<(String, String)>, from: &str, to: &str) -> Vec<(String, String)> {
    if to == "zh" { terms.into_iter().map(|(zh, other)| (other, zh)).collect() } else if from == "zh" { terms } else { vec![] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(text: &str) -> Unit { Unit { text: text.into(), heading: false, skip: false, group: 0 } }

    #[test]
    fn what_is_in_the_language_already_is_not_asked_for() {
        assert!(worth("Roots grow", "en", "zh") && !worth("根系生长（root）", "zh", "zh") && !worth("12.5 ± 3", "en", "zh"));
        assert!(worth("根系生长", "zh", "en") && !worth("Zhang San, CO2", "zh", "en") && worth("Wurzeln", "en", "en"));
        assert!(worth("根が伸びる", "ja", "zh") && worth("根系", "zh", "ja") && !worth("根が伸びる", "en", "ja"));
    }

    #[test]
    fn neighbours_go_together_and_what_is_said_twice_once() {
        let mut units = vec![unit("a b"), unit("c d"), unit("a b"), unit(&"x ".repeat(2000)), unit("e f")];
        units[4].group = 1;
        assert_eq!(chunks(&units, &[0, 1, 2, 3, 4]), [vec![0, 1], vec![3], vec![4]]);
        assert_eq!(message(&units, &[0, 1]), "<p1>a b</p1>\n<p2>c d</p2>");
    }

    #[test]
    fn an_answer_is_read_whatever_is_missing_in_it() {
        let units = [unit("one"), unit("two <x1/>"), unit("three")];
        let read = |chunk: &[usize], answer: &str| read_answer(&units, chunk, answer);
        assert_eq!(read(&[0, 1, 2], "好的：<p1>一</p1>\n<p2>二 <x1/>\n<p3>三</p3>"), [Some("一".into()), Some("二 <x1/>".into()), Some("三".into())]);
        assert_eq!(read(&[0, 1, 2], "<p1>一</p1><p3></p3>"), [Some("一".to_string()), None, None]);
        assert_eq!(read(&[0], "一"), [Some("一".to_string())]);
        assert!(whole(&units[1], "二<x1/>") && !whole(&units[1], "二"));
        assert_eq!(read(&[0], &format!("<p1>{}</p1>", "很长".repeat(200))), [None]);
    }

    #[test]
    fn a_list_of_references_is_known_by_its_heading() {
        assert_eq!((reference_heading("参考文献", false), reference_heading("7. References", true), reference_heading("Methods", false), reference_heading("Anything", true), reference_heading("Some text", false)), (Some(true), Some(true), Some(false), Some(false), None));
    }
}
