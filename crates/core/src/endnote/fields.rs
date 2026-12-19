//! Word also passes retained fields (including deletions and the nested EN.CITE.DATA copy)
//! to CWYW. Walk the XML independently of the editor's view of accepted paragraphs. Patch only
//! text ranges: serialising the whole tree can change whitespace, namespace declarations and runs.

use super::{CITE, MAX_NUMBER, Records, data_lines};
use crate::docx::{Rewritten, Zip};
use anyhow::{Context, Result, bail, ensure};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Health {
    pub groups: usize,
    pub large_numbers: BTreeSet<(String, String)>,
    pub deleted: usize,
    /// Count groups, even when both copies need a line ending.
    pub short_read_risk: usize,
    pub issues: Vec<String>,
}

#[derive(Default)]
struct Field {
    paragraph: usize,
    deleted: bool,
    code: String,
    instructions: Vec<Range<usize>>,
    data: Option<Range<usize>>,
    parent: Option<usize>,
    complete: bool,
}

fn word(node: Node<'_, '_>) -> bool {
    matches!(node.tag_name().namespace(),
        Some("http://schemas.openxmlformats.org/wordprocessingml/2006/main" | "http://purl.oclc.org/ooxml/wordprocessingml/main"))
}

fn fields(doc: &Document<'_>) -> Vec<Field> {
    let mut fields = Vec::<Field>::new();
    let mut stack = Vec::<usize>::new();
    let mut paragraph = 0;
    for node in doc.descendants().filter(|n| n.is_element() && word(*n)) {
        match node.tag_name().name() {
            "p" => paragraph += 1,
            "fldChar" => match node.attributes().find(|a| a.name() == "fldCharType").map(|a| a.value()) {
                Some("begin") => {
                    let data = node.children().find(|n| word(*n) && n.tag_name().name() == "fldData")
                        .and_then(|n| n.first_child()).filter(|n| n.is_text()).map(|n| n.range());
                    let deleted = node.ancestors().any(|n| word(n) && matches!(n.tag_name().name(), "del" | "moveFrom"));
                    fields.push(Field { paragraph, deleted, data, parent: stack.last().copied(), ..Default::default() });
                    stack.push(fields.len() - 1);
                }
                Some("end") => if let Some(n) = stack.pop() { fields[n].complete = true },
                _ => {}
            },
            "instrText" | "delInstrText" => if let Some(&n) = stack.last() {
                for text in node.children().filter(Node::is_text) {
                    fields[n].code.push_str(text.text().unwrap_or_default());
                    fields[n].instructions.push(text.range());
                }
            },
            _ => {}
        }
    }
    fields
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.has_tag_name(name))
}

fn value(node: Node<'_, '_>, name: &str) -> String {
    node.descendants().find(|n| n.has_tag_name(name)).map(|n| {
        n.descendants().filter(Node::is_text).filter_map(|n| n.text()).collect::<String>().trim().to_string()
    }).unwrap_or_default()
}

#[derive(Default, PartialEq)]
struct Record {
    library: String,
    number: String,
    key: String,
    doi: String,
    accession: String,
    title: String,
    authors: String,
    year: String,
    volume: String,
    pages: String,
}

impl Record {
    fn read(node: Node<'_, '_>) -> Self {
        let key = child(node, "foreign-keys").and_then(|keys| child(keys, "key"));
        Self {
            library: key.and_then(|n| n.attribute("db-id")).unwrap_or_default().to_string(),
            number: value(node, "rec-number"),
            key: key.and_then(|n| n.text()).unwrap_or_default().trim().to_string(),
            doi: value(node, "electronic-resource-num").to_lowercase(),
            accession: value(node, "accession-num"),
            title: value(node, "title"),
            authors: value(node, "authors"),
            year: value(node, "year"),
            volume: value(node, "volume"),
            pages: value(node, "pages"),
        }
    }

    // A source number alone (even with a library id) cannot identify a work across libraries.
    fn same(&self, other: &Self) -> bool {
        if !self.doi.is_empty() && !other.doi.is_empty() { return self.doi == other.doi }
        if !self.accession.is_empty() && !other.accession.is_empty() { return self.accession == other.accession }
        !self.title.is_empty() && self.title == other.title && !self.authors.is_empty()
            && self.authors == other.authors && self.year == other.year
    }
}

struct Companion<'a> {
    records: &'a Records,
    expected: Vec<Record>,
}

impl<'a> Companion<'a> {
    fn new(records: &'a Records) -> Result<Self> {
        let mut expected = Vec::new();
        for (i, (number, xml)) in records.iter().enumerate() {
            let doc = Document::parse(xml).context("EndNote 配套库中的题录 XML 无效")?;
            let record = Record::read(doc.root_element());
            ensure!(*number == (i + 1) as i64 && record.number == number.to_string() && record.key == record.number
                && !record.library.is_empty(), "EndNote 配套库第 {} 条的编号不符", i + 1);
            expected.push(record);
        }
        Ok(Self { records, expected })
    }

    fn lookup(&self, record: &Record) -> Option<usize> {
        let mut matches = self.expected.iter().enumerate().filter(|(_, r)| r.same(record));
        let (n, _) = matches.next()?;
        matches.next().is_none().then_some(n)
    }
}

#[derive(Default)]
struct Scan {
    health: Health,
    supplements: Supplements,
    live: Vec<Vec<usize>>,
    seen: BTreeSet<usize>,
}

/// Only use information already in this manuscript. Missing data in one occurrence can be
/// recovered from another occurrence (even a deletion), but a conflict is for the author.
#[derive(Default)]
pub(crate) struct Supplements(BTreeMap<String, BTreeMap<&'static str, BTreeSet<String>>>);

impl Supplements {
    fn consider(&mut self, record: &Record, place: &str, issues: &mut Vec<String>) {
        if !record.doi.starts_with("10.") || !record.doi.contains('/') { return }
        let fields = self.0.entry(record.doi.clone()).or_default();
        for (name, value) in [("pages", &record.pages), ("volume", &record.volume), ("year", &record.year)] {
            if value.is_empty() { continue }
            let values = fields.entry(name).or_default();
            if values.insert(value.clone()) && values.len() == 2 {
                issues.push(format!("{place}，{} 的 {name} 有多个值", record.doi));
            }
        }
    }

    pub(crate) fn fill(&self, known: &mut super::Known) {
        let xml = format!("<record>{}</record>", known.record);
        let Ok(doc) = Document::parse(&xml) else { return };
        let root = doc.root_element();
        let Some(fields) = self.0.get(&value(root, "electronic-resource-num").to_lowercase()) else { return };
        let mut edits = vec![];
        for name in ["pages", "volume"] {
            let Some(values) = fields.get(name).filter(|v| v.len() == 1) else { continue };
            if !value(root, name).is_empty() { continue }
            let at = ["periodical", "titles"].into_iter().find_map(|tag| child(root, tag)).map_or(0, |n| n.range().end - "<record>".len());
            let range = child(root, name).map(|n| n.range().start - "<record>".len()..n.range().end - "<record>".len()).unwrap_or(at..at);
            let mut tag = String::new();
            crate::export::en_element(&mut tag, name, values.first().unwrap());
            edits.push((range, tag));
        }
        if !edits.is_empty() { known.record = patched(std::mem::take(&mut known.record), edits) }
    }
}

type Edits = Vec<(Range<usize>, String)>;

fn patched(mut text: String, mut edits: Edits) -> String {
    edits.sort_by_key(|(range, _)| range.start);
    for (range, replacement) in edits.into_iter().rev() {
        text.replace_range(range, &replacement);
    }
    text
}

impl Scan {
    /// Keep the citation's options, locator and display text. Reconcile only unambiguous records.
    fn citation(&mut self, xml: &str, field: &Field, companion: Option<&Companion>, place: &str) -> Result<String> {
        let doc = Document::parse(xml.trim_end_matches(['\0', '\r', '\n', ' ', '\t']))?;
        let root = doc.root_element();
        ensure!(root.has_tag_name("EndNote"), "引用数据不是 EndNote XML");
        let mut edits = vec![];
        let mut group = vec![];
        let mut count = 0;
        for cite in root.children().filter(|n| n.has_tag_name("Cite")) {
            count += 1;
            let record = child(cite, "record").context("引用缺少题录")?;
            let current = Record::read(record);
            if companion.is_none() { self.supplements.consider(&current, place, &mut self.health.issues) }
            let number = value(cite, "RecNum");
            for source in [&number, &current.number, &current.key] {
                if source.parse::<u64>().is_ok_and(|n| n > MAX_NUMBER as u64) {
                    self.health.large_numbers.insert((current.library.clone(), source.clone()));
                }
            }
            let Some(plan) = companion else { continue };
            let index = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            let mapped = index.filter(|&i| plan.expected.get(i) == Some(&current));
            let Some(i) = mapped.or_else(|| plan.lookup(&current)) else {
                self.health.issues.push(format!("{place}，第 {count} 篇（#{number}）未能唯一匹配，保留原域数据"));
                continue;
            };
            if mapped.is_none() {
                let (id, replacement) = &plan.records[i];
                // A retained revision can have different metadata. Never silently discard a
                // conflicting value or a field present only there.
                let expected = &plan.expected[i];
                for (name, a, b) in [("DOI", &current.doi, &expected.doi), ("年份", &current.year, &expected.year),
                    ("卷号", &current.volume, &expected.volume), ("页码", &current.pages, &expected.pages)] {
                    if !a.is_empty() && a != b {
                        self.health.issues.push(format!("{place}，第 {count} 篇的{name}不同，已保留原域"));
                        return Ok(xml.to_string());
                    }
                }
                let range = child(cite, "RecNum").map(|n| n.range()).unwrap_or_else(|| record.range().start..record.range().start);
                edits.push((range, format!("<RecNum>{id}</RecNum>")));
                edits.push((record.range(), replacement.clone()));
            }
            if !field.deleted {
                group.push(i);
                self.seen.insert(i);
            }
        }
        ensure!(count > 0, "EndNote 域没有引用");
        if !field.deleted && companion.is_some() { self.live.push(group) }
        Ok(patched(xml.to_string(), edits))
    }

    fn part(&mut self, name: &str, text: &str, plan: Option<&Companion>) -> Result<Edits> {
        let doc = Document::parse(text).with_context(|| format!("无法检查 {name}"))?;
        let all = fields(&doc);
        let mut edits = vec![];
        let mut risks = BTreeSet::new();
        let mut payloads = vec![None; all.len()];
        for (n, field) in all.iter().enumerate() {
            let Some(rest) = field.code.trim_start().strip_prefix(CITE) else { continue };
            let inner = rest.trim() == ".DATA";
            if !inner && !(rest.is_empty() || rest.starts_with(char::is_whitespace) || rest.starts_with('<')) { continue }
            let place = format!("{name} 第 {} 段", field.paragraph);
            if !inner { self.health.groups += 1 }
            if !inner && field.deleted { self.health.deleted += 1 }
            let group = if inner { field.parent.unwrap_or(n) } else { n };
            let binary = field.data.as_ref().map(|range| &text[range.clone()]);
            if binary.is_some_and(|s| !s.ends_with('\n')) { risks.insert(group); }
            let decoded = binary.and_then(crate::imagegen::unbase64).and_then(|bytes| String::from_utf8(bytes).ok());
            let inline = rest.find("<EndNote>").map(|start| &rest[start..]);
            let Some(xml) = inline.or(decoded.as_deref()) else {
                self.health.issues.push(format!("{place}，无法读取 EndNote 域数据"));
                continue;
            };
            if !field.complete {
                self.health.issues.push(format!("{place}，EndNote 域没有结束标记"));
                continue;
            }
            let replacement = if inner {
                let Some((outer, replacement)) = &payloads[group] else {
                    self.health.issues.push(format!("{place}，找不到对应的 EndNote 外层域"));
                    continue;
                };
                if xml != *outer {
                    self.health.issues.push(format!("{place}，EndNote 内外层数据不一致"));
                    continue;
                }
                String::clone(replacement)
            } else {
                match self.citation(xml, field, plan, &place) {
                    Ok(replacement) => {
                        payloads[n] = Some((xml.to_string(), replacement.clone()));
                        replacement
                    }
                    Err(err) => {
                        self.health.issues.push(format!("{place}，EndNote 域损坏（{err}）"));
                        continue;
                    }
                }
            };
            if inline.is_some() && replacement != xml {
                let code = format!(" {CITE} {} ", replacement.trim_end())
                    .replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                for (j, range) in field.instructions.iter().enumerate() {
                    edits.push((range.clone(), if j == 0 { code.clone() } else { String::new() }));
                }
            }
            if let (Some(range), Some(encoded)) = (&field.data, binary) {
                if replacement != xml {
                    edits.push((range.clone(), data_lines(&replacement)));
                } else if !encoded.ends_with('\n') {
                    // LF alone, without touching padding or the decoded bytes.
                    edits.push((range.end..range.end, "\n".into()));
                }
            }
        }
        self.health.short_read_risk += risks.len();
        Ok(edits)
    }

    fn package(&mut self, zip: &mut Zip, plan: Option<&Companion>, repair: bool) -> Result<bool> {
        let mut changed = false;
        let parts: Vec<String> = zip.names().filter(|s| s.ends_with(".xml")).map(String::from).collect();
        for name in parts {
            let text = zip.text(&name)?;
            if !text.contains("fldData") && !text.contains("EN.CITE") && !text.contains("instrText") && !text.contains("delInstrText") { continue }
            let edits = self.part(&name, &text, plan)?;
            if !edits.is_empty() {
                changed = true;
                if repair { zip.set(&name, patched(text, edits).as_bytes()) }
            }
        }
        Ok(changed)
    }
}

pub fn health(bytes: &[u8]) -> Health {
    inspect(bytes).0
}

pub(crate) fn inspect(bytes: &[u8]) -> (Health, Supplements) {
    let mut scan = Scan::default();
    if let Err(err) = Zip::read(bytes).and_then(|mut zip| scan.package(&mut zip, None, false)) {
        scan.health.issues.push(format!("{err:#}"));
    }
    (scan.health, scan.supplements)
}

/// Match each planned body citation in order, including repeated works and the display text.
/// Retained fields can occur between them. Tables and notes are covered by the package pass.
pub(crate) fn check_body(wanted: &[crate::docx::Wanted], bytes: &[u8]) -> Result<()> {
    let marks = crate::docx::marks(bytes)?;
    let mut actual = marks.fields.iter().filter(|f| f.whole);
    for (i, field) in wanted.iter().flat_map(|p| &p.fields).enumerate() {
        ensure!(actual.any(|saved| saved.code.trim() == field.code.trim() && saved.data == field.data),
            "Word 正文第 {} 组 EndNote 引用与预期不符，已停止导出。", i + 1);
    }
    if wanted.iter().any(|p| p.opens.as_deref() == Some(super::LIST)) {
        ensure!(marks.fields.iter().any(|f| f.whole && f.code.trim() == super::LIST), "导出的 Word 缺少 EndNote 参考文献表域");
    }
    Ok(())
}

pub(crate) fn finish(done: &mut Rewritten, paired: bool) -> Result<()> {
    let plan = paired.then(|| Companion::new(&done.endnote_records)).transpose()?;
    let mut zip = Zip::read(&done.bytes)?;
    let mut scan = Scan::default();
    if scan.package(&mut zip, plan.as_ref(), true)? {
        done.bytes = zip.write();
    }
    if paired {
        let mut check = Scan::default();
        ensure!(!check.package(&mut Zip::read(&done.bytes)?, plan.as_ref(), false)?, "EndNote 域修复后回读仍有差异");
        ensure!(scan.live == check.live, "EndNote 域回读时引用次序发生变化");
        if check.live.len() < done.fields || check.seen.len() != done.endnote_records.len() {
            bail!("EndNote 引用核对失败，回读到 {} 处引用、{} 篇文献，预期至少 {} 处、{} 篇。", check.live.len(), check.seen.len(), done.fields, done.endnote_records.len());
        }
        done.endnote_warnings = check.health.issues;
    } else {
        done.endnote_warnings = scan.health.issues;
    }
    Ok(())
}
