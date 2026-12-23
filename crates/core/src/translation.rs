//! A batch translates one field of a fixed selection. Identical texts share
//! a request, but progress counts papers, including those without that field.
//! A paper's full text is a batch of its own (`passages`, `Batch::texts`):
//! one text per paragraph, counted in paragraphs, each kept under its own
//! `translation_key`, so a run stopped halfway goes on from what is kept.

use crate::{ai, glossary, model::Paper, pdftext, store::{Store, translation_key}, structure, time::now_iso};
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    Abstract,
    /// The paragraphs of one paper's full text (`Batch::texts`): no field of a record.
    Body,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self { Self::Title => "标题", Self::Abstract => "摘要", Self::Body => "全文" }
    }

    fn text(self, paper: &Paper) -> &str {
        match self { Self::Title => &paper.title, Self::Abstract => &paper.abstract_text, Self::Body => "" }
    }
}

/// A paragraph or a heading of a paper as one page shows it: what is
/// translated, and where the translation is set in its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    /// The 1-based page it is on.
    pub page: usize,
    /// The box it stands in: `[left, top, right, bottom]`, points from the page's top left.
    pub rect: [f32; 4],
    /// The size it is set in.
    pub size: f32,
    pub text: String,
    pub heading: bool,
}

/// What a reference list is headed with, as `reference_list` compares it.
const REFERENCE_LISTS: [&str; 16] = ["references", "reference", "literature cited", "bibliography", "literatur", "literaturverzeichnis", "références", "bibliographie", "referencias", "bibliografía", "referências", "bibliografia", "参考文献", "參考文獻", "引用文献", "참고문헌"];

/// Whether a heading opens the list of references: `References`, `7. REFERENCES`, `参考文献`.
pub(crate) fn reference_list(heading: &str) -> bool {
    let name: String = heading.to_lowercase().chars().map(|c| if c.is_alphabetic() { c } else { ' ' }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    REFERENCE_LISTS.iter().any(|list| name == *list || name.strip_suffix(list).is_some_and(|before| before.ends_with(' ')))
}

/// Running text, as against the letters of a figure (`B C D E`, `batlow`,
/// `1.5 0.5`): five words of three letters or more, or a dozen Chinese,
/// Japanese or Korean characters.
pub(crate) fn wordy(text: &str) -> bool {
    text.split_whitespace().filter(|word| word.chars().filter(|c| c.is_alphabetic()).count() >= 3).count() >= 5 || text.chars().filter(|c| structure::is_cjk(*c)).count() >= 12
}

/// What of a paper's pages is translated, page by page in the order each
/// is drawn: the paragraphs and headings as the page shows them
/// (`pdftext::page_paragraphs`, given the glyphs of every page), each a
/// request of its own, so only what is worth one. Left out are the list of
/// references, which reads the same in any language (it ends where a part
/// of the paper begins again: the methods after the references, Nature's
/// way), what comes back on three pages or more (running headers and
/// footers), the words standing in figures (`wordy`), and a short line that
/// is neither the name of a part of the paper nor set apart (bold, or
/// larger than the text) over a paragraph: a label of a figure.
pub fn passages(pages: &[Vec<pdftext::Mark>]) -> Vec<Passage> {
    let paragraphs: Vec<(usize, pdftext::Paragraph)> = pages.iter().enumerate().flat_map(|(index, marks)| pdftext::page_paragraphs(marks).into_iter().map(move |paragraph| (index + 1, paragraph))).collect();
    // A paragraph with its digits blanked, and the pages it is on.
    let shape = |text: &str| text.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect::<String>().to_lowercase();
    let mut seen = HashMap::<String, HashSet<usize>>::new();
    for (page, paragraph) in &paragraphs { seen.entry(shape(&paragraph.text)).or_default().insert(*page); }
    // The size most of the text is set in.
    let mut sizes = HashMap::<i32, usize>::new();
    for (_, paragraph) in &paragraphs { *sizes.entry((paragraph.size * 2.).round() as i32).or_default() += paragraph.text.len() }
    let body = sizes.into_iter().max_by_key(|(_, bytes)| *bytes).map_or(10., |(size, _)| size as f32 / 2.);
    let prose = |at: usize| paragraphs.get(at).is_some_and(|(_, paragraph)| paragraph.lines >= 2 && wordy(&paragraph.text));
    let mut listing = false;
    let mut out = vec![];
    for (index, (page, paragraph)) in paragraphs.iter().enumerate() {
        let text = paragraph.text.trim();
        let short = paragraph.lines <= 2 && text.chars().count() <= 120 && !text.ends_with(['.', '。', ',', '，', ';', '；']);
        let part = if short { structure::canonical(text) } else { None };
        if short && reference_list(text) { listing = true } else if part.is_some_and(|part| part != structure::SKIP) { listing = false }
        if listing || seen[&shape(&paragraph.text)].len() >= 3 || text.chars().filter(|c| c.is_alphabetic()).count() < 2 { continue }
        let apart = paragraph.bold || paragraph.size > body * 1.12;
        let heading = short && (part.is_some() || (apart && (prose(index + 1) || prose(index + 2))));
        if heading || wordy(text) { out.push(Passage { page: *page, rect: paragraph.rect, size: paragraph.size, text: text.to_string(), heading }) }
    }
    out
}

/// How wide a text runs when set at size 1: a Chinese, Japanese or Korean
/// character takes a square, a letter about half of one.
fn em(c: char) -> f32 {
    if structure::is_cjk(c) || ('\u{3000}'..='\u{303f}').contains(&c) || ('\u{ff00}'..='\u{ffef}').contains(&c) { 1. } else { 0.55 }
}

/// How many lines a text takes in a box `width` wide, in the widths of `em`, broken the way the window
/// breaks it: at any Chinese character, space or mark, never inside a run of letters, digits and the marks
/// that hold a word together (a DOI's `10.3389`, `fpls.2022.988594`), unless the run is longer than a line;
/// a line break of the text's own starts a line. The lines of a narrow box end well before its edge when
/// what comes next is such a run, so the text's length over the box's width counts too few of them.
fn lines(text: &str, width: f32) -> usize {
    let width = width.max(1.);
    // As gpui's line wrapper has it (`LineWrapper::is_word_char`).
    let word = |c: char| c.is_ascii_alphanumeric() || ('\u{c0}'..='\u{24f}').contains(&c) || ('\u{400}'..='\u{4ff}').contains(&c) || "-_.'$%@#^~,=:".contains(c);
    let mut count = 0;
    for line in text.split('\n') {
        count += 1;
        let (mut used, mut chars) = (0., line.chars().peekable());
        while let Some(c) = chars.next() {
            let mut run = em(c);
            if word(c) { while let Some(next) = chars.next_if(|next| word(*next)) { run += em(next) } }
            if used > 0. && used + run > width {
                count += 1;
                used = 0.;
                // The space a line is broken at is not carried to the next.
                if c == ' ' { continue }
            }
            // A run longer than a line is broken where the line ends.
            while run > width {
                count += 1;
                run -= width;
            }
            used += run;
        }
    }
    count
}

/// How far apart the lines of a translation are set, by its size.
pub const LEADING: f32 = 1.3;

/// The size a translation is set in so that it stands in the box of the
/// paragraph it replaces (`width` by `height`, in points): the size of the
/// paragraph where it fits, else the largest that does, and never under
/// `SMALLEST`, where it is cut off instead of being too small to read.
pub fn fit(text: &str, width: f32, height: f32, size: f32) -> f32 {
    let mut at = size.max(SMALLEST);
    while at > SMALLEST {
        // The letters are measured roughly: the box is taken a little narrower than it is.
        let lines = lines(text, width.max(1.) / (at * 1.05)) as f32;
        // A line of the page is given a little more than its letters take.
        if lines * at * LEADING <= height.max(size * LEADING) + at * 0.3 { break }
        at -= 0.25;
    }
    at.max(SMALLEST)
}

/// The smallest size a translation is set in, in points.
pub const SMALLEST: f32 = 4.5;

/// A paragraph or a heading of a translation written out (`written`).
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub heading: bool,
    pub text: String,
}

/// Whether a paragraph goes on in the next one: cut where its column or its page ends, it has no end of a sentence,
/// and the next, set in the same size, begins in the middle of one.
fn goes_on(passage: &Passage, next: &Passage) -> bool {
    !passage.heading && !next.heading && (passage.size - next.size).abs() < 0.6
        && !passage.text.trim_end().ends_with(['.', '!', '?', ':', ';', '。', '！', '？', '：', '；', ')', '）', '”', '"'])
        && next.text.trim_start().starts_with(|c: char| c.is_lowercase())
}

/// A file's translation as a text of its own, to be kept outside the app (#554): its paragraphs in the order they
/// are read, one broken over a column or a page whole again. `translated` is a paragraph's translation by its
/// place; one that has none yet stands in its own words, and how many do is the second.
pub fn written<'a>(passages: &'a [Passage], translated: impl Fn(usize) -> Option<&'a str>) -> (Vec<Written>, usize) {
    let (mut out, mut left) = (Vec::<Written>::new(), 0);
    for (at, passage) in passages.iter().enumerate() {
        let text = translated(at).map(str::trim).filter(|text| !text.is_empty()).unwrap_or_else(|| {
            left += 1;
            passage.text.trim()
        });
        match out.last_mut().filter(|_| at > 0 && goes_on(&passages[at - 1], passage)) {
            Some(before) => {
                let spaced = !before.text.ends_with(|c| structure::is_cjk(c) || structure::cjk_mark(c)) && !text.starts_with(structure::is_cjk);
                if spaced { before.text.push(' ') }
                before.text.push_str(text);
            }
            None => out.push(Written { heading: passage.heading, text: text.to_string() }),
        }
    }
    (out, left)
}

/// That text as Markdown under the paper's title; `source` is the line that says which paper it is (empty for none).
/// What a translation has of Markdown's signs is its own characters, and stays so.
pub fn markdown(title: &str, source: &str, written: &[Written]) -> String {
    let lines = |text: &str| text.lines().map(|line| crate::manuscript::escape_markdown(line.trim())).filter(|line| !line.is_empty()).collect::<Vec<_>>();
    let mut out = format!("# {}\n", lines(title).join(" "));
    if !source.is_empty() { out.push_str(&format!("\n{}\n", lines(source).join(" "))) }
    for one in written {
        if one.heading { out.push_str(&format!("\n## {}\n", lines(&one.text).join(" "))) } else { out.push_str(&format!("\n{}\n", lines(&one.text).join("\\\n"))) }
    }
    out
}

/// That text as a Word file, the same way.
pub fn docx(title: &str, source: &str, written: &[Written]) -> Vec<u8> {
    let source = (!source.is_empty()).then_some((0, source));
    crate::manuscript::plain_docx(title, "zh", source.into_iter().chain(written.iter().map(|one| (one.heading as u8, one.text.as_str()))))
}

// ---- A paper read with its terms: what a paragraph is asked under, how its translation stands, what is wrong with it

/// Beside the library's own tables, made with them; an older build leaves them alone.
pub(crate) const SCHEMA: &str = r#"
-- A paragraph read in translation (对照译文), by its words alone (`text_key`), whatever the instructions.
CREATE TABLE IF NOT EXISTS passage_kept (
    text_key TEXT PRIMARY KEY NOT NULL,
    -- The `translation_key` the translation last on show was made under. Once the terms the paragraph holds
    -- change it has another key, and this one says which translation to go on showing until it is made again.
    last_key TEXT NOT NULL DEFAULT '',
    -- The person's own words for it, which no model's take the place of; empty for none.
    own TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);
-- A paper's own terms: what a model settled for it before its first paragraph was translated, so that a word is
-- the same on its first page and its last. The library's 术语表 (`glossary_terms`), the person's, goes before them.
CREATE TABLE IF NOT EXISTS paper_terms (
    paper_id TEXT NOT NULL,
    zh TEXT NOT NULL,
    other TEXT NOT NULL,
    language TEXT NOT NULL DEFAULT 'en',
    PRIMARY KEY (paper_id, zh, language)
);
-- The papers whose terms were asked for, with or without any found: not asked twice.
CREATE TABLE IF NOT EXISTS paper_terms_read (
    paper_id TEXT PRIMARY KEY NOT NULL,
    at TEXT NOT NULL
);
"#;

/// The names a prompt says a language by, each with its code of `manuscript::LANGUAGES`; Chinese last, since a
/// prompt that asks for another language may still be written in Chinese words about it.
const SAID: [(&str, &[&str]); 6] = [
    ("en", &["英文", "英语", "english"]),
    ("de", &["德文", "德语", "german", "deutsch"]),
    ("fr", &["法文", "法语", "french", "français"]),
    ("es", &["西班牙文", "西班牙语", "spanish", "español"]),
    ("ja", &["日文", "日语", "japanese", "日本語"]),
    ("zh", &["中文", "汉语", "chinese"]),
];

/// The language the instructions for reading translate into (`ai::translation_prompt`): the first one they name,
/// Chinese when they name none. The terms a paragraph is sent with are those from its own language into this one.
pub fn target(prompt: &str) -> &'static str {
    let prompt = ai::translation_prompt(prompt).to_lowercase();
    SAID.iter().filter_map(|(code, names)| names.iter().filter_map(|name| prompt.find(name)).min().map(|at| (at, *code))).min().map_or("zh", |(_, code)| code)
}

/// What a paragraph is kept under by its words alone (`passage_kept`).
pub fn text_key(text: &str) -> String {
    translation_key(text, "")
}

/// The terms a paper's paragraphs are translated by, from the language it is written in into `to`: the library's
/// table, then the paper's own where the library has none for the word. Nothing between a language and itself.
pub fn terms(library: &[glossary::Term], paper: &[glossary::Term], from: &str, to: &str) -> Vec<(String, String)> {
    if from == to { return vec![] }
    let all: Vec<glossary::Term> = library.iter().chain(paper).cloned().collect();
    glossary::pairs(&all, from, to)
}

/// What one paragraph is asked under: `base` (`ai::translation_prompt`) and the terms of `pairs` it holds. Without
/// any it is `base` itself, so what was kept before there were terms still stands, and a term changed asks again
/// only for the paragraphs that hold it.
pub fn instructions(base: &str, text: &str, pairs: &[(String, String)]) -> String {
    glossary::instructions(base, &glossary::occurring(text, pairs), "")
}

/// The words of a paper a model is asked to find terms in: its paragraphs from the first, as far as one request reads.
pub fn terms_text(passages: &[Passage]) -> String {
    let mut out = String::new();
    for passage in passages {
        if out.len() + passage.text.len() > glossary::PROPOSE_LIMIT { break }
        out.push_str(passage.text.trim());
        out.push('\n');
    }
    out
}

/// What is wrong with a paragraph's translation, found with no model. Each is something to look at, not a verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The paragraph has `source`, a term, and the translation not `wanted`, its counterpart.
    Term { source: String, wanted: String },
    /// A number of the paragraph, as it is written there, that the translation does not have.
    Number(String),
    /// The translation is the paragraph's own words: nothing was translated.
    Same,
    /// The translation is far shorter than the paragraph can be said in: part of it is missing.
    Short,
    /// It does not stand in the paragraph's box even at the smallest size: its end is cut off on the page.
    Cut,
}

/// Letters, digits and characters of a text, without its spaces and marks: what its length is counted in.
fn weight(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

/// Whether a translation set at the smallest size still stands in the box of its paragraph (`fit`).
fn stands(text: &str, width: f32, height: f32, size: f32) -> bool {
    lines(text, width.max(1.) / (SMALLEST * 1.05)) as f32 * SMALLEST * LEADING <= height.max(size * LEADING) + SMALLEST * 0.3
}

/// The words after a number that a language counts by in other steps than another: `1.98 million` is 198 万.
const SCALES: [&str; 9] = ["thousand", "million", "billion", "trillion", "千", "万", "亿", "萬", "億"];

/// Whether a number of the paragraph that the translation does not have as written is there in another writing, so
/// that nothing is missing: a power the PDF's text lost its raised figure of and the translation wrote out
/// (`105` as `10^5` or `10⁵`), or a number counted in another step (`1.98 million` as `198 万`, `3 亿` as
/// `300 million`): only where a word of `SCALES` follows it, and the translation has it moved by whole places.
fn said_another_way(source: &str, translation: &str, number: &str) -> bool {
    let plain: String = translation.chars().filter(|c| *c != '^').map(|c| match c { '⁰' => '0', '¹' => '1', '²' => '2', '³' => '3', '⁴' => '4', '⁵' => '5', '⁶' => '6', '⁷' => '7', '⁸' => '8', '⁹' => '9', c => c }).collect();
    if plain.contains(number) { return true }
    let scaled = source.match_indices(number).any(|(at, _)| { let rest = source[at + number.len()..].trim_start(); SCALES.iter().any(|word| rest.starts_with(word)) });
    let Some(value) = number.replace(',', "").parse::<f64>().ok().filter(|value| scaled && *value > 0.) else { return false };
    // The numbers the translation has, without the commas between their thousands.
    let mut found: Vec<f64> = vec![];
    let mut run = String::new();
    for c in translation.chars().chain([' ']) {
        if c.is_ascii_digit() || (matches!(c, '.' | ',') && !run.is_empty()) { run.push(c) } else if !run.is_empty() {
            if let Ok(n) = run.trim_end_matches(['.', ',']).replace(',', "").parse::<f64>() { found.push(n) }
            run.clear();
        }
    }
    (1..=4).flat_map(|places| [value * 10f64.powi(places), value / 10f64.powi(places)]).any(|moved| found.iter().any(|n| (n - moved).abs() <= moved * 1e-9))
}

/// What a model is asked for a paper's own terms: `inplace::terms_prompt` over the paper's text, told the
/// library's words, and what is no term of a paper read beside its original. Asked without it, one model gave
/// the names of programs and databases a description for a translation (`scBaseCount` as 「单细胞数据库」,
/// `PubMed` as 「生物医学文献」), which a translation then either followed or was marked for not following.
pub fn terms_prompt(passages: &[Passage], other: &str, known: &[(String, String)], usual: &str) -> (String, String) {
    let (system, message) = crate::inplace::terms_prompt(&terms_text(passages), other, known, usual);
    (system + "\n\n这份术语表用来翻译这篇论文，译文和原文对照着读。软件、数据库、工具、公司和产品的名字，以及缩写和符号，在译文里保留原样，不要列。只列有通用译法的术语，拿不准译法的不要列。", message)
}

/// Whether a word is a name written with a capital inside it (`scBaseCount`, `PubMed`, `ReCount`): a program's or a
/// product's, which stays as it is written.
fn named(word: &str) -> bool {
    word.split(|c: char| !c.is_alphanumeric()).any(|part| part.chars().skip(1).any(char::is_uppercase) && part.chars().any(char::is_lowercase))
}

/// A paper's own terms out of what a model proposed for it (Chinese, other), beside the `known` ones of the
/// library's table: `inplace::settle` first, then without those that would do harm in a paragraph read beside its
/// original. A side that is the other again says nothing. An abbreviation or a symbol (`FST`, `SNP`, `PCA`: no small
/// letter in it) stays as the paper writes it: written out it would stand in formulas (`FST = 1` came back as
/// 「群体分化指数 = 1」) and take a line's room at every place. So does a name with a capital inside it (`named`).
pub fn own_terms(known: &[(String, String)], proposed: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut table = known.to_vec();
    crate::inplace::settle(&mut table, proposed);
    table.split_off(known.len()).into_iter().filter(|(zh, other)| zh.trim() != other.trim() && other.chars().any(char::is_lowercase) && !named(other)).collect()
}

/// What a paragraph's translation into `to` lacks or has wrong: the terms of `pairs` and the numbers
/// (`glossary::check`), a translation that is the paragraph again, one far too short, one that is cut off where
/// it stands. Few and sure: a length is only said to be short where it is a fraction of what the language takes.
pub fn faults(passage: &Passage, translation: &str, pairs: &[(String, String)], to: &str) -> Vec<Fault> {
    let (source, translation) = (passage.text.trim(), translation.trim());
    if translation.is_empty() { return vec![] }
    let from = glossary::text_language(source, "en");
    let squeezed = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if from != to && wordy(source) && squeezed(source) == squeezed(translation) { return vec![Fault::Same] }
    let mut out: Vec<Fault> = glossary::check(source, translation, pairs).into_iter().filter_map(|lack| match lack {
        glossary::Lack::Term { source, wanted } => Some(Fault::Term { source, wanted }),
        glossary::Lack::Number(number) => (!said_another_way(source, translation, &number)).then_some(Fault::Number(number)),
    }).collect();
    // A square says about what three letters do: under a fraction of that, sentences are missing.
    let (had, got) = (weight(source), weight(translation));
    let square = |code: &str| matches!(code, "zh" | "ja");
    let short = match (square(from), square(to)) {
        (false, true) => had >= 200 && got * 8 < had,
        (true, false) => had >= 60 && got < had,
        _ => had >= 200 && got * 3 < had,
    };
    if short { out.push(Fault::Short) }
    let [left, top, right, bottom] = passage.rect;
    if !stands(translation, right - left, bottom - top, passage.size) { out.push(Fault::Cut) }
    out
}

/// How a paragraph's translation is kept apart from the instructions it was made under (`passage_kept`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub last_key: String,
    pub own: String,
}

impl Store {
    /// What is kept of each of these paragraphs (`text_key`), those with nothing kept left out.
    pub fn passages_kept(&self, text_keys: &[String]) -> Result<HashMap<String, Kept>> {
        let mut out = HashMap::new();
        let mut stmt = self.db.prepare("SELECT last_key, own FROM passage_kept WHERE text_key = ?1")?;
        for key in text_keys {
            if let Some(kept) = stmt.query_row([key], |r| Ok(Kept { last_key: r.get(0)?, own: r.get(1)? })).optional()? { out.insert(key.clone(), kept); }
        }
        Ok(out)
    }

    /// What each paragraph of a paper's file shows, read from the library alone: for a reader that is not the window
    /// (the phone's, `tools/facing.rs`), which answers the same from what it holds (`Facing::said` there). The
    /// person's own words for it; else its translation under the terms in force; else the one last shown, made
    /// before a term changed; else the one under the instructions without any terms. `bases` are the instructions a
    /// translation may have been asked under, the ones in force first.
    pub fn shown_translations(&self, paper_id: &str, passages: &[Passage], bases: &[String]) -> Result<Vec<Option<String>>> {
        let text_keys: Vec<String> = passages.iter().map(|passage| text_key(&passage.text)).collect();
        let kept = self.passages_kept(&text_keys)?;
        let (library, own) = (self.glossary()?, self.paper_terms(paper_id)?);
        let from = glossary::text_language(&terms_text(passages), "en");
        let tables: Vec<Vec<(String, String)>> = bases.iter().map(|base| terms(&library, &own, from, target(base))).collect();
        passages.iter().zip(&text_keys).map(|(passage, text_key)| {
            let kept = kept.get(text_key);
            if let Some(kept) = kept.filter(|kept| !kept.own.is_empty()) { return Ok(Some(kept.own.clone())) }
            for (base, pairs) in bases.iter().zip(&tables) {
                if let Some(said) = self.translation(&translation_key(&passage.text, &instructions(base, &passage.text, pairs)))? { return Ok(Some(said)) }
            }
            if let Some(said) = kept.filter(|kept| !kept.last_key.is_empty()).map(|kept| self.translation(&kept.last_key)).transpose()?.flatten() { return Ok(Some(said)) }
            for base in bases {
                if let Some(said) = self.translation(&translation_key(&passage.text, base))? { return Ok(Some(said)) }
            }
            Ok(None)
        }).collect()
    }

    /// Each paragraph (`text_key`) with the `translation_key` its translation on show was made under.
    pub fn note_passage_keys(&mut self, shown: &[(String, String)]) -> Result<()> {
        if shown.is_empty() { return Ok(()) }
        let tx = self.db.transaction()?;
        for (text_key, key) in shown {
            tx.execute("INSERT INTO passage_kept(text_key, last_key, updated_at) VALUES (?1, ?2, ?3) ON CONFLICT(text_key) DO UPDATE SET last_key = excluded.last_key, updated_at = excluded.updated_at", params![text_key, key, now_iso()])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The person's own words for a paragraph, which stand whatever a model says from now on; empty takes them
    /// back, and the paragraph is a model's again.
    pub fn set_own_translation(&mut self, text_key: &str, text: &str) -> Result<()> {
        self.db.execute("INSERT INTO passage_kept(text_key, own, updated_at) VALUES (?1, ?2, ?3) ON CONFLICT(text_key) DO UPDATE SET own = excluded.own, updated_at = excluded.updated_at", params![text_key, text.trim(), now_iso()])?;
        Ok(())
    }

    /// A paper's own terms, as rows of a table (their ids are 0: they are no rows of the library's).
    pub fn paper_terms(&self, paper_id: &str) -> Result<Vec<glossary::Term>> {
        let mut stmt = self.db.prepare("SELECT zh, other, language FROM paper_terms WHERE paper_id = ?1 ORDER BY rowid")?;
        let rows = stmt.query_map([paper_id], |r| Ok(glossary::Term { id: 0, zh: r.get(0)?, other: r.get(1)?, language: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Whether a paper's terms were asked for already.
    pub fn paper_terms_read(&self, paper_id: &str) -> Result<bool> {
        Ok(self.db.query_row("SELECT 1 FROM paper_terms_read WHERE paper_id = ?1", [paper_id], |_| Ok(())).optional()?.is_some())
    }

    /// Keep what a model settled for a paper (`zh`, `other` in `language`) and that it was asked. A word the paper
    /// has a term for already keeps it.
    pub fn settle_paper_terms(&mut self, paper_id: &str, language: &str, terms: &[(String, String)]) -> Result<()> {
        let tx = self.db.transaction()?;
        for (zh, other) in terms.iter().filter(|(zh, other)| !zh.trim().is_empty() && !other.trim().is_empty()) {
            tx.execute("INSERT INTO paper_terms(paper_id, zh, other, language) VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING", params![paper_id, zh.trim(), other.trim(), language])?;
        }
        tx.execute("INSERT INTO paper_terms_read(paper_id, at) VALUES (?1, ?2) ON CONFLICT DO NOTHING", params![paper_id, now_iso()])?;
        tx.commit()?;
        Ok(())
    }

    /// Take one of a paper's own terms out: the person has no use for it, or wrote it into the library's table.
    pub fn remove_paper_term(&mut self, paper_id: &str, zh: &str, language: &str) -> Result<()> {
        self.db.execute("DELETE FROM paper_terms WHERE paper_id = ?1 AND zh = ?2 AND language = ?3", params![paper_id, zh, language])?;
        Ok(())
    }
}


#[derive(Clone)]
pub struct Job {
    pub key: String,
    pub text: String,
    pub papers: usize,
    /// The instructions this text is asked under where they are its own (`Batch::under`: a paragraph with the
    /// terms it holds); empty for the batch's.
    pub prompt: String,
}

pub struct Batch {
    pub field: Field,
    /// Waiting to be sent, in the order of the selection.
    pub jobs: VecDeque<Job>,
    /// In flight: sent by this batch, or already asked for by the detail panel.
    pub working: Vec<Job>,
    pub total: usize,
    pub translated: usize,
    pub cached: usize,
    pub skipped: usize,
    pub failed: usize,
    pub stopped: bool,
    pub error: String,
}

impl Batch {
    pub fn new<'a>(papers: impl IntoIterator<Item = &'a Paper>, field: Field, prompt: &str) -> Self {
        let mut batch = Self { field, jobs: VecDeque::new(), working: vec![], total: 0, translated: 0, cached: 0, skipped: 0, failed: 0, stopped: false, error: String::new() };
        let mut ids = HashSet::new();
        let mut positions = HashMap::<String, usize>::new();
        for paper in papers {
            if !ids.insert(&paper.id) { continue }
            batch.total += 1;
            let text = field.text(paper).trim();
            if text.is_empty() { batch.skipped += 1; continue }
            let key = translation_key(text, ai::translation_prompt(prompt));
            if let Some(&at) = positions.get(&key) {
                batch.jobs[at].papers += 1;
            } else {
                positions.insert(key.clone(), batch.jobs.len());
                batch.jobs.push_back(Job { key, text: text.to_string(), papers: 1, prompt: String::new() });
            }
        }
        batch
    }

    /// A batch of texts in the order given, each counted once: the
    /// paragraphs of a full text. Those said twice share a request.
    pub fn texts<'a>(texts: impl IntoIterator<Item = &'a str>, prompt: &str) -> Self {
        let mut batch = Self::under(texts.into_iter().map(|text| (text, prompt)));
        for job in batch.jobs.iter_mut() { job.prompt.clear() }
        batch
    }

    /// A batch of texts, each asked under instructions of its own (a paragraph and the terms it holds,
    /// `instructions`): kept under its text and those, so the same words under other terms are another request.
    pub fn under<'a>(texts: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut batch = Self { field: Field::Body, jobs: VecDeque::new(), working: vec![], total: 0, translated: 0, cached: 0, skipped: 0, failed: 0, stopped: false, error: String::new() };
        let mut positions = HashMap::<String, usize>::new();
        for (text, prompt) in texts {
            batch.total += 1;
            let text = text.trim();
            if text.is_empty() { batch.skipped += 1; continue }
            let key = translation_key(text, ai::translation_prompt(prompt));
            if let Some(&at) = positions.get(&key) {
                batch.jobs[at].papers += 1;
            } else {
                positions.insert(key.clone(), batch.jobs.len());
                batch.jobs.push_back(Job { key, text: text.to_string(), papers: 1, prompt: prompt.to_string() });
            }
        }
        batch
    }

    pub fn done(&self) -> usize { self.translated + self.cached + self.skipped + self.failed }
    pub fn running(&self) -> bool { !self.jobs.is_empty() || !self.working.is_empty() }

    /// The next text to ask for, counted as in flight until `finish`.
    pub fn take(&mut self) -> Option<Job> {
        let job = self.jobs.pop_front()?;
        self.working.push(job.clone());
        Some(job)
    }

    /// Send nothing more. The answers to the requests already sent are still kept.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.jobs.clear();
    }

    pub fn finish(&mut self, key: &str, result: Result<(), String>, cached: bool) {
        let Some(at) = self.working.iter().position(|job| job.key == key) else { return };
        let job = self.working.remove(at);
        match result {
            Ok(()) if cached => self.cached += job.papers,
            Ok(()) => self.translated += job.papers,
            Err(error) => {
                self.failed += job.papers;
                self.error = error;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, title: &str, abstract_text: &str) -> Paper {
        Paper { id: id.into(), title: title.into(), abstract_text: abstract_text.into(), ..Default::default() }
    }

    fn term(zh: &str, other: &str) -> glossary::Term {
        glossary::Term { id: 0, zh: zh.into(), other: other.into(), language: "en".into() }
    }

    fn passage(text: &str, rect: [f32; 4]) -> Passage {
        Passage { page: 1, rect, size: 10., text: text.into(), heading: false }
    }

    #[test]
    fn a_paragraph_is_asked_under_the_terms_it_holds_and_no_others() {
        let base = ai::translation_prompt("");
        // The library's word goes before the paper's own for the same term; a term of the paper alone is used.
        let pairs = terms(&[term("根毛", "root hair")], &[term("根须", "root hair"), term("静止中心", "quiescent center")], "en", "zh");
        assert_eq!(pairs, [("root hair".to_string(), "根毛".to_string()), ("quiescent center".to_string(), "静止中心".to_string())]);
        // A paragraph without any is asked as before there were terms, so what was kept for it still stands.
        let plain = "Auxin moves toward the root tip.";
        assert_eq!(instructions(base, plain, &pairs), base);
        assert_eq!(translation_key(plain, &instructions(base, plain, &pairs)), translation_key(plain, base));
        let held = "Root hairs grow from the epidermis.";
        let under = instructions(base, held, &pairs);
        assert!(under.starts_with(base) && under.contains("root hair → 根毛") && !under.contains("静止中心"), "{under}");
        // The term said another way: only the paragraph that holds it has another key.
        let other = terms(&[term("根毛细胞", "root hair")], &[], "en", "zh");
        assert_ne!(translation_key(held, &under), translation_key(held, &instructions(base, held, &other)));
        assert_eq!(instructions(base, plain, &other), base);
        // Nothing between a language and itself: a paper already in the language asked for.
        assert!(terms(&[term("根毛", "root hair")], &[], "zh", "zh").is_empty());
    }

    #[test]
    fn the_language_read_into_is_the_one_the_instructions_name() {
        assert_eq!((target(""), target("译成日语，保留术语。"), target("Translate into English."), target("把文字翻译成简体中文")), ("zh", "ja", "en", "zh"));
        // A prompt in Chinese words about another language, and one that names none.
        assert_eq!((target("请把中文术语保留，全文译成英文"), target("只输出译文")), ("zh", "zh"));
        assert_eq!(target("Translate to German; keep Chinese names"), "de");
    }

    #[test]
    fn what_is_wrong_with_a_translation_is_found_without_a_model() {
        let pairs = vec![("root hair".to_string(), "根毛".to_string())];
        let wide = [0., 0., 400., 60.];
        let source = passage("Root hair length fell by 37.5% in the mutant (n = 124), a change not seen in the wild type under the same light.", wide);
        assert!(faults(&source, "突变体的根毛长度下降了 37.5%（n = 124），相同光照下的野生型没有这种变化。", &pairs, "zh").is_empty());
        assert_eq!(faults(&source, "突变体的根须长度下降了 37.5%（n = 124），相同光照下的野生型没有这种变化。", &pairs, "zh"), [Fault::Term { source: "root hair".into(), wanted: "根毛".into() }]);
        assert_eq!(faults(&source, "突变体的根毛长度下降了约四成（n = 124），相同光照下的野生型没有这种变化。", &pairs, "zh"), [Fault::Number("37.5".into())]);
        // A number counted in another step, and a power the translation wrote out, are there.
        let counted = passage("The number of analyzed SNPs ranged from 1.98 million in Cassini to 8.42 million in Decula, with an effective size around 105 in both.", wide);
        assert!(faults(&counted, "所分析的 SNP 数量从 Cassini 的 198 万个到 Decula 的 842 万个不等，两者的有效种群大小约为 10^5。", &[], "zh").is_empty());
        assert_eq!(faults(&counted, "所分析的 SNP 数量从 Cassini 的 198 万个到 Decula 的数百万个不等，两者的有效种群大小约为 10⁵。", &[], "zh"), [Fault::Number("8.42".into())]);
        // Without such a word after it, a number moved by places is another number.
        assert_eq!(faults(&passage("Growth fell by 1.98 units in the mutant under the same light as the wild type.", wide), "突变体在与野生型相同的光照下生长下降了 198 个单位。", &[], "zh"), [Fault::Number("1.98".into())]);
        // The paragraph given back as it is; a heading in one word is not read as that.
        assert_eq!(faults(&source, &source.text.to_uppercase(), &pairs, "zh"), [Fault::Same]);
        assert!(faults(&passage("Results", wide), "Results", &pairs, "zh").is_empty());
        // A paper already in the language asked for comes back as itself, rightly.
        assert!(faults(&passage("根毛的长度在突变体中下降，而相同光照下的野生型没有这种变化。", wide), "根毛的长度在突变体中下降，而相同光照下的野生型没有这种变化。", &pairs, "zh").is_empty());
        // Far shorter than the paragraph can be said in.
        let long = passage(&"The epidermis of the root is made of files of cells that differ in what they become. ".repeat(4), [0., 0., 400., 120.]);
        assert_eq!(faults(&long, "根的表皮由细胞列组成。", &[], "zh"), [Fault::Short]);
        assert!(faults(&long, &"根的表皮由一列列细胞组成，它们各自分化成不同的细胞。".repeat(4), &[], "zh").is_empty());
        // Too much for its box even at the smallest size: cut off where it stands.
        let narrow = passage("Root hairs.", [0., 0., 40., 10.]);
        assert_eq!(faults(&narrow, &"根毛从表皮细胞长出，伸进土壤里吸收水分和养分。".repeat(6), &[], "zh"), [Fault::Cut]);
        assert!(faults(&narrow, "根毛。", &[], "zh").is_empty());
        // Nothing to say of what is not translated yet.
        assert!(faults(&source, "  ", &pairs, "zh").is_empty());
    }

    #[test]
    fn a_paragraphs_translation_is_kept_apart_from_what_it_was_asked_under() {
        let mut store = Store::in_memory(std::path::Path::new("/tmp")).unwrap();
        let (first, second) = (text_key("Root hairs grow."), text_key("Auxin moves."));
        assert!(first != second && first == text_key(" Root hairs grow. ") && first != translation_key("Root hairs grow.", ai::TRANSLATION_PROMPT));
        assert!(store.passages_kept(&[first.clone(), second.clone()]).unwrap().is_empty());
        store.note_passage_keys(&[(first.clone(), "k1".into()), (second.clone(), "k2".into())]).unwrap();
        store.set_own_translation(&first, " 根毛生长。 ").unwrap();
        // Made again under other terms: the key moves on, the person's words stay.
        store.note_passage_keys(&[(first.clone(), "k3".into())]).unwrap();
        let kept = store.passages_kept(&[first.clone(), second.clone(), text_key("none")]).unwrap();
        assert_eq!((kept.len(), &kept[&first], &kept[&second]), (2, &Kept { last_key: "k3".into(), own: "根毛生长。".into() }, &Kept { last_key: "k2".into(), own: String::new() }));
        store.set_own_translation(&first, "").unwrap();
        assert_eq!(store.passages_kept(std::slice::from_ref(&first)).unwrap()[&first], Kept { last_key: "k3".into(), own: String::new() });
        // Words of the person's for a paragraph no model translated yet.
        store.set_own_translation(&text_key("New."), "新的。").unwrap();
        assert_eq!(store.passages_kept(&[text_key("New.")]).unwrap()[&text_key("New.")], Kept { last_key: String::new(), own: "新的。".into() });
    }

    #[test]
    fn a_papers_own_terms_leave_out_symbols_and_what_the_library_has() {
        let known = vec![("周期蝉".to_string(), "periodical cicadas".to_string())];
        let proposed = vec![("周期蝉".to_string(), "periodical cicadas".to_string()), ("群体分化指数".to_string(), "FST".to_string()), ("若虫".to_string(), "nymph".to_string()), ("miR-137".to_string(), "miR-137".to_string()), ("单细胞数据库".to_string(), "scBaseCount".to_string()), ("生物医学文献".to_string(), "PubMed".to_string()), ("羟基脲".to_string(), "hydroxyurea (HU)".to_string())];
        assert_eq!(own_terms(&known, proposed), [("若虫".to_string(), "nymph".to_string()), ("羟基脲".to_string(), "hydroxyurea".to_string())]);
    }

    #[test]
    fn a_reader_outside_the_window_is_shown_what_the_window_shows() {
        let mut store = Store::in_memory(std::path::Path::new("/tmp")).unwrap();
        let base = ai::translation_prompt("").to_string();
        let wide = [0., 0., 400., 60.];
        let passages = [passage("Root hairs grow from the epidermis of the root.", wide), passage("Auxin moves towards the tip.", wide), passage("Nothing was translated here.", wide)];
        let bases = [base.clone()];
        // Before there were terms: each under the instructions alone.
        store.save_translation(&translation_key(&passages[0].text, &base), "根须从根的表皮长出。", "test").unwrap();
        store.save_translation(&translation_key(&passages[1].text, &base), "生长素向根尖移动。", "test").unwrap();
        assert_eq!(store.shown_translations("P-1", &passages, &bases).unwrap(), [Some("根须从根的表皮长出。".to_string()), Some("生长素向根尖移动。".to_string()), None]);
        // A term settled: the paragraph that holds it still shows what it showed, until it is translated under the term.
        store.add_term("根毛", "root hair", "en").unwrap();
        assert_eq!(store.shown_translations("P-1", &passages, &bases).unwrap()[0].as_deref(), Some("根须从根的表皮长出。"));
        let pairs = terms(&store.glossary().unwrap(), &[], "en", "zh");
        store.save_translation(&translation_key(&passages[0].text, &instructions(&base, &passages[0].text, &pairs)), "根毛从根的表皮长出。", "test").unwrap();
        assert_eq!(store.shown_translations("P-1", &passages, &bases).unwrap()[0].as_deref(), Some("根毛从根的表皮长出。"));
        // The person's own words stand before either.
        store.set_own_translation(&text_key(&passages[1].text), "生长素朝根尖运输。").unwrap();
        assert_eq!(store.shown_translations("P-1", &passages, &bases).unwrap()[1].as_deref(), Some("生长素朝根尖运输。"));
    }

    #[test]
    fn a_papers_own_terms_are_settled_once_and_kept() {
        let mut store = Store::in_memory(std::path::Path::new("/tmp")).unwrap();
        assert!(!store.paper_terms_read("P1").unwrap() && store.paper_terms("P1").unwrap().is_empty());
        store.settle_paper_terms("P1", "en", &[("静止中心".into(), "quiescent center".into()), ("根毛".into(), " root hair ".into()), ("".into(), "x".into())]).unwrap();
        // Asked again, a word that has its term keeps it; with nothing found the paper still counts as asked.
        store.settle_paper_terms("P1", "en", &[("根毛".into(), "root-hair".into())]).unwrap();
        store.settle_paper_terms("P2", "en", &[]).unwrap();
        assert_eq!(store.paper_terms("P1").unwrap(), [term("静止中心", "quiescent center"), term("根毛", "root hair")]);
        assert!(store.paper_terms_read("P1").unwrap() && store.paper_terms_read("P2").unwrap() && store.paper_terms("P2").unwrap().is_empty());
        store.remove_paper_term("P1", "根毛", "en").unwrap();
        assert_eq!(store.paper_terms("P1").unwrap(), [term("静止中心", "quiescent center")]);
        // What is read for terms is the paper from its first paragraph, as far as one request takes.
        let many: Vec<Passage> = (0..40).map(|n| passage(&format!("{n} {}", "word ".repeat(400)), [0.; 4])).collect();
        let text = terms_text(&many);
        assert!(text.starts_with("0 word") && text.len() <= glossary::PROPOSE_LIMIT + 1 && text.len() > glossary::PROPOSE_LIMIT - 2100, "{}", text.len());
    }

    #[test]
    fn paragraphs_asked_under_their_own_terms_share_nothing_by_their_words_alone() {
        let batch = Batch::under([("Root hairs grow.", "译成中文\n\n- root hair → 根毛"), ("Auxin moves.", ""), ("Root hairs grow.", "译成中文\n\n- root hair → 根毛"), ("Root hairs grow.", "译成中文"), ("  ", "x")]);
        assert_eq!((batch.total, batch.skipped, batch.jobs.len()), (5, 1, 3));
        assert_eq!(batch.jobs.iter().map(|job| (job.papers, job.prompt.as_str())).collect::<Vec<_>>(), [(2, "译成中文\n\n- root hair → 根毛"), (1, ""), (1, "译成中文")]);
        assert_eq!(batch.jobs[1].key, translation_key("Auxin moves.", ai::TRANSLATION_PROMPT));
        // A batch under one set of instructions leaves each job's own empty: the run's are sent.
        assert!(Batch::texts(["a", "b"], "译成日语").jobs.iter().all(|job| job.prompt.is_empty()));
    }

    #[test]
    fn only_the_requested_field_of_the_selection_is_translated() {
        let papers = [paper("1", " First title ", "One abstract"), paper("2", "Second title", "  "), paper("3", "Not selected", "Not selected")];
        let titles = Batch::new([&papers[0], &papers[1], &papers[0]], Field::Title, "");
        assert_eq!((titles.total, titles.skipped, titles.jobs.len()), (2, 0, 2));
        assert_eq!(titles.jobs.iter().map(|job| job.text.as_str()).collect::<Vec<_>>(), ["First title", "Second title"]);
        let abstracts = Batch::new([&papers[0], &papers[1]], Field::Abstract, "");
        assert_eq!((abstracts.total, abstracts.skipped, abstracts.jobs.len()), (2, 1, 1));
        assert_eq!(abstracts.jobs[0].text, "One abstract");
        assert_eq!(abstracts.jobs[0].key, translation_key("One abstract", ai::TRANSLATION_PROMPT));
        let other = Batch::new([&papers[0]], Field::Abstract, "Translate to French");
        assert_ne!(abstracts.jobs[0].key, other.jobs[0].key);
    }

    /// A line of text set on a page: one mark a letter, 5 points wide.
    fn line(text: &str, x: f32, y: f32, size: f32, bold: bool) -> Vec<pdftext::Mark> {
        text.chars().enumerate().map(|(i, c)| pdftext::Mark { text: c.to_string(), x0: x + i as f32 * 5., x1: x + (i + 1) as f32 * 5., y, size, bold }).collect()
    }

    #[test]
    fn a_full_text_is_the_paragraphs_of_its_pages_without_figures_and_references() {
        let sentence = "Roots grow more slowly in compacted soil because ethylene stays.";
        let footer = |page: usize| line(&format!("JOURNAL OF ROOTS | (2020) 11:5444 | www.example.org/roots {page}"), 50., 800., 7., false);
        let paragraph = |y: f32| [line(sentence, 50., y, 10., false), line(sentence, 50., y + 12., 10., false), line("It does so here.", 50., y + 24., 10., false)].concat();
        let pages = [
            [line("A study of roots in compacted soil", 50., 60., 18., true), line("Introduction", 50., 100., 10., true), paragraph(120.), line("B C D E F G H I", 300., 300., 6., false), line("batlow", 300., 340., 6., false), footer(1),
                line("References", 50., 500., 10., true), line("1. Smith J. Roots and soil in the field. Nature 1, 1-2 (2020).", 50., 520., 8., false)].concat(),
            [line("3. Wang Q. More on roots and soil in pots. Science 6, 7-8 (2022).", 50., 60., 8., false), line("Methods", 50., 100., 10., true), paragraph(120.), footer(2)].concat(),
            [line("根系在紧实土壤中生长变慢，因为乙烯无法离开组织。", 50., 60., 10., false), footer(3)].concat(),
        ];
        let found = passages(&pages);
        let body = format!("{sentence} {sentence} It does so here.");
        let texts: Vec<&str> = found.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["A study of roots in compacted soil", "Introduction", body.as_str(), "Methods", body.as_str(), "根系在紧实土壤中生长变慢，因为乙烯无法离开组织。"]);
        assert_eq!(found.iter().map(|p| (p.page, p.heading)).collect::<Vec<_>>(), [(1, true), (1, true), (1, false), (2, true), (2, false), (3, false)]);
        // Each stands where the page sets it: three lines of ten points from the first's capitals to the last's descenders.
        assert_eq!(found[2].rect, [50., 112., 50. + 5. * sentence.len() as f32, 146.5]);
        assert!(reference_list("7. REFERENCES") && reference_list("参考文献") && !reference_list("Cross-references in the text"));
        // Each paragraph is a text of its own; the two that say the same share one request.
        let mut batch = Batch::texts(texts.iter().copied().chain(["  "]), "");
        assert_eq!((batch.field, batch.total, batch.skipped, batch.jobs.len()), (Field::Body, 7, 1, 5));
        assert_eq!(batch.jobs[2].papers, 2);
        let job = batch.take().unwrap();
        assert_eq!(job.key, translation_key("A study of roots in compacted soil", ai::TRANSLATION_PROMPT));
        batch.finish(&job.key, Ok(()), true);
        assert_eq!((batch.done(), batch.cached), (2, 1));
    }

    #[test]
    fn a_translation_is_written_out_as_a_text_of_its_own() {
        let passage = |page: usize, text: &str, heading: bool, size: f32| Passage { page, rect: [0.; 4], size, text: text.into(), heading };
        let passages = [
            passage(1, "Introduction", true, 12.), passage(1, "Roots grow more slowly in soil that", false, 10.), passage(2, "is compacted.", false, 10.),
            passage(2, "Not translated yet.", false, 10.), passage(2, "it begins small but the one before it ended.", false, 10.), passage(2, "Figure 1 shows", false, 8.), passage(2, "a root.", false, 10.),
        ];
        let said = ["引言", "在紧实的土壤中，", "根长得更慢。", "", "*星号*\n第二行", "图 1 显示", "一条根。"];
        let (written, left) = written(&passages, |at| (!said[at].is_empty()).then_some(said[at]));
        // The paragraph broken over the page is one; a caption (another size) is not run into the text after it.
        assert_eq!(written.iter().map(|one| one.text.as_str()).collect::<Vec<_>>(), ["引言", "在紧实的土壤中，根长得更慢。", "Not translated yet.", "*星号*\n第二行", "图 1 显示", "一条根。"]);
        assert_eq!((left, written.iter().filter(|one| one.heading).count()), (1, 1));
        let text = markdown("Roots", "Wang · 2020", &written[..4]);
        assert_eq!(text, "# Roots\n\nWang · 2020\n\n## 引言\n\n在紧实的土壤中，根长得更慢。\n\nNot translated yet.\n\n\\*星号\\*\\\n第二行\n");
        let word = crate::docx::Zip::read(&docx("Roots", "", &written)).unwrap().text("word/document.xml").unwrap();
        assert!(word.contains("<w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t xml:space=\"preserve\">引言</w:t>") && word.contains("*星号*</w:t><w:br/><w:t xml:space=\"preserve\">第二行</w:t>"), "{word}");
    }

    #[test]
    fn a_translation_is_set_to_stand_in_the_paragraphs_box() {
        // Chinese says it in less room: the paragraph's own size.
        assert_eq!(fit(&"根".repeat(60), 240., 60., 10.), 10.);
        // More than the box holds at that size: smaller, until it stands in it.
        let size = fit(&"根".repeat(200), 240., 60., 10.);
        assert!(size < 10. && size > SMALLEST, "{size}");
        assert!((200. * size * 1.05 / 240.).ceil() * size * LEADING <= 60. + size * 0.3);
        // A heading's one line keeps its size; what cannot fit is cut off, not set unreadably small.
        assert_eq!(fit("方法", 60., 12.5, 10.), 10.);
        assert_eq!(fit(&"根".repeat(5000), 240., 60., 10.), SMALLEST);
    }

    #[test]
    fn lines_are_counted_as_they_break() {
        // Chinese breaks anywhere: ten to a line.
        assert_eq!((lines(&"根".repeat(10), 10.), lines(&"根".repeat(11), 10.), lines(&"根".repeat(30), 10.)), (1, 2, 3));
        // A run of letters and digits goes to the next line whole, leaving the rest of this one empty; the
        // length alone (17.6 of 10) would say two lines.
        assert_eq!(lines("期刊 fpls.2022.988594 植物科学 2022 年", 10.), 3);
        // The space a line breaks at is not counted on the next; a run longer than a line is broken.
        assert_eq!(lines("abcdefghij klmnopqrst", 5.6), 2);
        assert_eq!(lines(&"a".repeat(40), 5.6), 4);
        // The text's own line breaks, an empty line among them.
        assert_eq!(lines("类型\n\n日期", 10.), 3);

        // The box at the head of a journal's first page: three short lines, 75 points wide. Its translation
        // runs together and ends in a DOI that breaks only at its slash: it is set small enough for the
        // lines it really takes, so the DOI's end is not cut off under the box.
        let head = "类型：原创研究 发表日期：2022年10月19日 DOI：10.3389/fpls.2022.988594";
        let (width, height, size) = (75., 22., 5.5);
        let set = fit(head, width, height, size);
        assert!(set < size && set >= SMALLEST, "{set}");
        assert!(lines(head, width / (set * 1.05)) as f32 * set * LEADING <= height + set * 0.3);
        // By its length alone it was thought to stand in three lines at its own size.
        assert!((head.chars().map(em).sum::<f32>() * size * 1.05 / width).ceil() <= 3.);
        assert_eq!(lines(head, width / (size * 1.05)), 4);
    }

    #[test]
    fn shared_texts_count_each_paper_and_failures_do_not_drop_the_rest() {
        let papers = [paper("1", " Same ", ""), paper("2", "Same", ""), paper("3", "Fails", ""), paper("4", "Works", "")];
        let mut batch = Batch::new(&papers, Field::Title, "");
        assert_eq!(batch.jobs.len(), 3);
        let jobs: Vec<Job> = std::iter::from_fn(|| batch.take()).collect();
        assert_eq!((jobs.len(), batch.working.len()), (3, 3));
        // Answers come back in any order.
        batch.finish(&jobs[1].key, Err("Service unavailable".into()), false);
        batch.finish(&jobs[0].key, Ok(()), true);
        assert!(batch.running());
        batch.finish(&jobs[1].key, Ok(()), false);
        assert_eq!(batch.failed, 1);
        batch.finish(&jobs[2].key, Ok(()), false);
        assert_eq!((batch.done(), batch.cached, batch.failed, batch.translated), (4, 2, 1, 1));
        assert!(!batch.running());
    }

    #[test]
    fn stopping_keeps_only_the_inflight_results_and_retry_can_replan() {
        let papers = [paper("1", "First", ""), paper("2", "Second", ""), paper("3", "Third", "")];
        let mut batch = Batch::new(&papers, Field::Title, "");
        let (first, second) = (batch.take().unwrap(), batch.take().unwrap());
        batch.stop();
        assert!(batch.running());
        assert_eq!((batch.jobs.len(), batch.working.len()), (0, 2));
        assert!(batch.take().is_none());
        batch.finish(&second.key, Ok(()), false);
        assert!(batch.running());
        batch.finish(&first.key, Ok(()), false);
        assert!(batch.stopped && !batch.running());
        assert_eq!((batch.done(), batch.total), (2, 3));
        let mut retry = Batch::new(&papers[..2], Field::Title, "");
        let first = retry.take().unwrap();
        retry.finish(&first.key, Ok(()), true);
        assert_eq!(retry.jobs[0].text, "Second");
        retry.stop();
        assert!(!retry.running());
    }
}
