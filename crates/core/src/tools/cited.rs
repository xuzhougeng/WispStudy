//! Every citation of a text with what can be held against it, for `/citecheck` of a whole paper (`citecheck::WHOLE`):
//! `read_citations` goes through a paper's PDF, `read_manuscript_citations` through a manuscript of 写作. Both give the
//! sentences that cite, a batch at a time, each with the works it cites and, of those whose text is here, the sentences
//! nearest to it (`passage::nearest`), so that a model need not look each one up. What cannot be held against anything
//! is said once, with the first batch, never left out. `import_cited_works` takes in works of a paper's list that the
//! library has not got.

mod evidence;
mod ledger;
#[cfg(test)]
mod regression;

use super::{extract_missing, named_manuscript, number, text};
use crate::cite::{self, Found};
use crate::citecheck::{Ref, State};
use crate::model::Paper;
use crate::passage::{self, Candidate};
use crate::reflist::{self, Entry};
use crate::sources::{self, Download, Fetch};
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// The sentences of a batch when not told, and the most.
const BATCH: (usize, usize) = (10, 20);
/// A batch ends once it cites so many works, whatever it was told: each brings sentences of its own.
const BATCH_WORKS: usize = 24;
/// The sentences of a work given beside one that cites it, when its full text is here. Of one known by its abstract
/// alone that is given whole, once a batch: there is nothing else to look in.
const NEAREST: usize = 3;
/// The works named with their words among those not checked; the others by number alone.
const NAMED: usize = 60;
/// The most works one call takes in.
const TAKEN: usize = 30;
/// No further work is begun once a call has taken this long: the rest is said to be left.
const TIME_TO_TAKE: Duration = Duration::from_secs(600);

/// A sentence that cites.
struct Citing {
    /// Where it stands, as the result says it: a page, or a section.
    at: (&'static str, Value),
    /// Empty when it could not be read off the page.
    sentence: String,
    /// By their places among the works.
    works: Vec<usize>,
}

/// A work cited.
struct Work {
    /// How the text cites it: its number, or its key in a manuscript.
    called: Value,
    entry: String,
    held: Option<Paper>,
    state: State,
    /// An explicitly fetched journal abstract can make a record-only citation checkable.
    published: Option<String>,
}

impl Work {
    fn new(store: &Store, called: Value, record: Ref, held: Option<Paper>) -> Result<Self> {
        let state = record.state(held.as_ref(), false, false);
        let published = if let Some(paper) = &held && state != State::Ready && paper.abstract_text.trim().is_empty() && !paper.doi.is_empty() {
            store.db.query_row("SELECT body FROM citation_abstracts WHERE doi=?1", [&paper.doi], |row| row.get(0)).optional()?
        } else { None };
        let entry = if called.is_string() { String::new() } else { record.entry };
        Ok(Self { called, entry, held, state, published })
    }

    /// What there is to hold a sentence against.
    fn has(&self) -> &'static str {
        match (&self.held, self.state) {
            (Some(_), State::Ready) => "fullText",
            (Some(paper), _) if !paper.abstract_text.trim().is_empty() || self.published.is_some() => "abstract",
            (Some(_), _) => "record",
            (None, State::Unlisted) => "notRead",
            _ => "notInLibrary",
        }
    }

    fn checkable(&self) -> bool {
        matches!(self.has(), "fullText" | "abstract")
    }
}

/// The papers the library holds, those that wait in 筛选 too: they are here, and can be read.
fn held(store: &mut Store, id: &str) -> Result<Paper> {
    extract_missing(store, Some(id))?;
    let mut paper = store.get_paper(id)?;
    // A previous version may have indexed broken font mappings as a successful read.
    if paper.fulltext == "stored" && !store.db.query_row(
        "SELECT EXISTS(SELECT 1 FROM resources r JOIN sentences s ON s.resource_id=r.id WHERE r.paper_id=?1 AND r.resource_type='fulltext')", [id], |r| r.get::<_,bool>(0))?
        && let Some(pages) = store.paper_pages(id)? && crate::fulltext::garbled(pages.iter().flat_map(|p| p.chars())) {
        paper.fulltext = "textless".into();
    }
    Ok(paper)
}

/// The number an entry is cited by; in a list without numbers, its place. As `list_references` counts them.
fn cited_by(entries: &[Entry], at: usize) -> Option<u32> {
    if entries.iter().any(|entry| entry.number.is_some()) { entries[at].number } else { Some(at as u32 + 1) }
}

/// The main PDF of a paper read for what it cites.
fn paper_citations(store: &mut Store, paper: &Paper) -> Result<(Vec<crate::citegraph::Passage>, Vec<Entry>)> {
    let file = store.paper_files(&paper.id)?.into_iter().find(|file| file.kind == "fulltext" && file.format.eq_ignore_ascii_case("pdf")).ok_or_else(|| anyhow!("「{}」没有保存 PDF 全文，读不出它在哪里引用了什么。添加 PDF 后再核查。", paper.title))?;
    let path = store.file_path(&file);
    let bytes = std::fs::read(&path).with_context(|| format!("这个 PDF 读不出来：{}", path.display()))?;
    let (passages, cited) = crate::citegraph::all_passages(bytes).ok_or_else(|| anyhow!("无法解析「{}」的 PDF。", paper.title))?;
    if cited.entries.is_empty() { bail!("「{}」的 PDF 里没有认出参考文献表，没法知道正文的引用各指哪一篇。", paper.title) }
    Ok((passages, cited.entries))
}

/// `read_citations`.
pub(super) fn read_citations(store: &mut Store, args: &Value) -> Result<Value> {
    read_paper(store, args, false)
}

fn read_paper(store: &mut Store, args: &Value, save: bool) -> Result<Value> {
    let paper = store.get_paper(text(args, "paperId")?)?;
    let only = numbers(args)?;
    let (passages, entries) = paper_citations(store, &paper)?;
    let mut works: Vec<Work> = vec![];
    let mut known: HashMap<(Option<u32>, Option<usize>), usize> = HashMap::new();
    let holding = reflist::holding(&entries, &store.papers_with_inbox()?);
    let mut cites: Vec<Citing> = vec![];
    for passage in passages {
        let mut places = vec![];
        for (number, entry) in passage.selected.cited {
            let at = match known.get(&(number, entry)) {
                Some(at) => *at,
                None => {
                    let held = match entry.and_then(|entry| holding[entry].as_deref()) { Some(id) => Some(held(store, id)?), None => None };
                    let called = entry.and_then(|entry| cited_by(&entries, entry)).or(number);
                    let record = Ref { number, entry: entry.map(|entry| entries[entry].text.clone()).unwrap_or_default(), looked: true, ..Default::default() };
                    works.push(Work::new(store, json!(called), record, held)?);
                    known.insert((number, entry), works.len() - 1);
                    works.len() - 1
                }
            };
            places.push(at);
        }
        cites.push(Citing { at: ("page", json!(passage.page)), sentence: passage.selected.text, works: places });
    }
    if cites.is_empty() { bail!("「{}」的参考文献表有 {} 条，但正文里没有认出引用它们的地方。可以选中一句带引用的话，用「引文核查」逐句核查。", paper.title, entries.len()) }
    let mut out = report(store, &paper.id, cites, works, &only, args, save)?;
    (out["paperId"], out["title"], out["listed"]) = (json!(paper.id), json!(paper.title), json!(entries.len()));
    if out["unchecked"].is_object() {
        let met: BTreeSet<usize> = known.keys().filter_map(|(_, entry)| *entry).collect();
        let never: Vec<u32> = (0..entries.len()).filter(|at| !met.contains(at)).filter_map(|at| cited_by(&entries, at)).collect();
        if !never.is_empty() { out["unchecked"]["neverCited"] = json!(never) }
    }
    Ok(out)
}

/// `read_manuscript_citations`.
pub(super) fn read_manuscript_citations(store: &mut Store, args: &Value) -> Result<Value> {
    read_draft(store, args, false)
}

/// The same enumeration on save prevents invented numbers, sources from another
/// manuscript and stale page references. A read never saves model judgments.
pub(super) fn record(store: &mut Store, args: &Value) -> Result<Value> {
    match (text(args, "paperId")?.is_empty(), text(args, "manuscript")?.is_empty()) {
        (false,true) => read_paper(store, args, true),
        (true,false) => read_draft(store, args, true),
        _ => bail!("请指定一份稿件 manuscript 或一篇论文 paperId。"),
    }
}

fn read_draft(store: &mut Store, args: &Value, save: bool) -> Result<Value> {
    let manuscripts = store.manuscripts()?;
    let manuscript = named_manuscript(&manuscripts, args)?.clone();
    let (papers, trash, kept) = (store.papers_with_inbox()?, store.list_trash()?, store.cite_keys()?);
    let index = cite::Index::new(&papers, trash.iter().map(|entry| &entry.paper), &kept);
    let mut works: Vec<Work> = vec![];
    let mut known: HashMap<String, usize> = HashMap::new();
    let mut cites: Vec<Citing> = vec![];
    let mut typed = 0;
    for section in &manuscript.sections {
        let found = cite::find(&section.body, &index);
        typed += evidence::typed(&section.body, &section.name) + found.iter().filter(|one| one.old && one.found.paper().is_none()).count();
        let sentences = crate::citefind::whole_sentences(&section.body);
        let mut last: Option<std::ops::Range<usize>> = None;
        // An old-style citation that names no paper is words in parentheses, counted among the typed ones.
        for one in found.iter().filter(|one| !one.old || one.found.paper().is_some()) {
            let Some(n) = sentences.iter().position(|range| range.start <= one.range.start && one.range.start < range.end) else { continue };
            let mut range = sentences[n].clone();
            // A citation written after the full stop belongs to the sentence before it.
            if n > 0 && !passage::claim(&section.body[range.clone()]).chars().any(char::is_alphanumeric) && !section.body[sentences[n - 1].end..range.start].contains('\n') { range.start = sentences[n - 1].start }
            let key = one.found.paper().map_or_else(|| one.written.clone(), str::to_string);
            let at = match known.get(&key) {
                Some(at) => *at,
                None => {
                    let held = match &one.found { Found::Paper(id) => Some(held(store, id)?), _ => None };
                    let record = Ref { entry: one.written.clone(), looked: true, ..Default::default() };
                    works.push(Work::new(store, json!(one.written), record, held)?);
                    known.insert(key, works.len() - 1);
                    works.len() - 1
                }
            };
            if last.as_ref() == Some(&range) && let Some(citing) = cites.last_mut() {
                if !citing.works.contains(&at) { citing.works.push(at) }
                continue;
            }
            cites.push(Citing { at: ("section", json!(section.name)), sentence: section.body[range.clone()].to_string(), works: vec![at] });
            last = Some(range);
        }
    }
    if cites.is_empty() && typed > 0 { bail!("《{}》里没有文献库的引用（[@Key]），只有 {typed} 处手打的引用，不知道各指哪一篇。先用 /linkcites 把它们换成文献库的引用，再核查。", manuscript.shown_title()) }
    if cites.is_empty() { bail!("《{}》里还没有引用。", manuscript.shown_title()) }
    let mut out = report(store, &manuscript.id, cites, works, &[], args, save)?;
    (out["manuscript"], out["title"]) = (json!(manuscript.id), json!(manuscript.shown_title()));
    if typed > 0 && out["unchecked"].is_object() { out["unchecked"]["typed"] = json!(typed) }
    Ok(out)
}

/// A DOI lookup is explicit. No manuscript text goes into a remote query and a
/// result from a different version cannot silently replace an existing PDF.
pub(super) fn published(store: &Store, args: &Value, fetch: Fetch) -> Result<Value> {
    use crate::lookup::{self, Identifier};
    let paper = store.get_paper(text(args, "paperId")?)?;
    let Some(id @ Identifier::Doi(_)) = lookup::parse_identifier(&paper.doi) else { bail!("没有可核对的 DOI。") };
    let mut notes = vec![];
    for (url, parse) in [
        (lookup::crossref_url(&paper.doi), lookup::crossref_paper as fn(&Value) -> Option<Paper>),
        (lookup::europepmc_url(&id), lookup::europepmc_paper),
    ] {
        let body = match fetch(&url) {
            Ok(body) => body,
            Err(error) => { notes.push(error); continue }
        };
        let Some(found) = serde_json::from_str(&body).ok().as_ref().and_then(parse) else { continue };
        if !found.doi.eq_ignore_ascii_case(&paper.doi) || found.publication_status!="published" || found.abstract_text.trim().is_empty()
            || crate::complete::similarity(&paper.title, &found.title)<0.75 { continue }
        store.db.execute("INSERT INTO citation_abstracts(doi,body,fetched,paper_id) VALUES(?1,?2,?3,?4) ON CONFLICT(doi) DO UPDATE SET body=excluded.body,fetched=excluded.fetched,paper_id=excluded.paper_id",
            rusqlite::params![paper.doi,found.abstract_text,crate::time::now_millis(),paper.id])?;
        return Ok(json!({"paperId":paper.id,"doi":found.doi,"title":found.title,"source":found.source,"abstract":found.abstract_text,"basis":"publishedAbstract"}))
    }
    bail!("没有取得 DOI 和题名相符的发表版摘要，无法据此排除原文支持。{}",notes.join(" "))
}

/// The numbers a call names; one number is meant as a list of one.
fn numbers(args: &Value) -> Result<Vec<u32>> {
    let given = &args["numbers"];
    let found: Vec<u32> = given.as_array().map_or(std::slice::from_ref(given), Vec::as_slice).iter().filter_map(|number| number.as_u64().or_else(|| number.as_str()?.trim().parse().ok())).filter_map(|number| u32::try_from(number).ok()).collect();
    if found.is_empty() && !given.is_null() && *given != json!([]) { bail!("参数 numbers 应为编号的列表，如 [12, 15]。") }
    Ok(found)
}

/// The numbers a sentence of a paper cites by, as `Cited::selected` writes them: no words to look for.
static NUMBERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\[[\d\s,，;–—‐−-]+\]").unwrap());

/// What both tools give: a batch of the sentences that cite something to read, and with the first what there is nothing for.
fn report(store: &mut Store, target: &str, cites: Vec<Citing>, works: Vec<Work>, only: &[u32], args: &Value, save: bool) -> Result<Value> {
    let progress = ledger::progress(store, target, &cites, &works, args, save)?;
    let resume = save || args["resume"] == true;
    let from = number(args, "from", 1, usize::MAX)?.max(1);
    let limit = number(args, "limit", BATCH.0, BATCH.1)?.max(1);
    let asked = |citing: &Citing| only.is_empty() || citing.works.iter().any(|at| works[*at].called.as_u64().is_some_and(|number| only.iter().any(|one| u64::from(*one) == number)));
    let checkable: Vec<usize> = (0..cites.len()).filter(|n| asked(&cites[*n]) && cites[*n].works.iter().any(|at| works[*at].checkable())).collect();
    let all_readable = (0..cites.len()).filter(|n| cites[*n].works.iter().any(|at| works[*at].checkable())).collect::<Vec<_>>();
    let mut remaining = checkable.iter().copied().filter(|n| !resume || !progress.finished(*n + 1)).collect::<Vec<_>>();
    if resume { remaining.sort_by_key(|n| progress.review(*n + 1).is_some()); }
    let mut batch: Vec<usize> = vec![];
    let mut taken = 0;
    for n in remaining.iter().copied().filter(|n| resume || n + 1 >= from) {
        let readable = cites[n].works.iter().filter(|at| works[**at].checkable()).count();
        if batch.len() == limit || (!batch.is_empty() && taken + readable > BATCH_WORKS) { break }
        taken += readable;
        batch.push(n);
    }
    // A work's own sentences, read once a batch.
    let mut own: HashMap<usize, evidence::Source> = HashMap::new();
    let mut room = super::MAX_OUTPUT_BYTES.saturating_sub(8_000);
    let mut rows: Vec<Value> = vec![];
    let mut abstracts: Vec<Value> = vec![];
    let mut told: BTreeSet<usize> = BTreeSet::new();
    for n in &batch {
        let citing = &cites[*n];
        let before = abstracts.len();
        let claim = NUMBERS.replace_all(&passage::claim(&citing.sentence), "").trim().to_string();
        let mut cited: Vec<Value> = vec![];
        let review = progress.review(*n + 1);
        for (index, at) in citing.works.iter().enumerate() {
            let work = &works[*at];
            let mut row = json!({"cite": work.called, "has": work.has(), "source":index+1});
            if let Some(paper) = &work.held {
                (row["paperId"], row["title"]) = (json!(paper.id), json!(paper.title));
                if work.state == State::Unreadable { row["unreadable"] = json!("PDF 无可用文字或编码异常，需 OCR。") }
                if work.has() == "abstract" && told.insert(*at) {
                    let mut summary = json!({"cite": work.called, "paperId": paper.id, "page":0, "text": work.published.as_deref().unwrap_or(&paper.abstract_text).trim()});
                    if work.published.is_some() { summary["published"] = json!(true) }
                    abstracts.push(summary);
                }
                let focus = evidence::focus(&citing.sentence, work);
                if !focus.is_empty() && focus != claim { row["focus"] = json!(focus) }
                if work.has() == "fullText" && !claim.is_empty() {
                    if let std::collections::hash_map::Entry::Vacant(slot) = own.entry(*at) {
                        slot.insert(evidence::Source::load(store, paper)?);
                    }
                    own[at].add(&mut row, &claim, &focus, review.is_some());
                }
            }
            cited.push(row);
        }
        let mut row = json!({"n": n + 1, "sentence": citing.sentence, "cites": cited});
        row[citing.at.0] = citing.at.1.clone();
        if args["details"] == true && let Some(previous) = progress.saved.get(&(*n+1)) { row["saved"] = previous.clone() }
        if let Some(previous) = review { row["review"] = previous.clone() }
        if citing.sentence.is_empty() { row["note"] = json!("这一处引用所在的句子没有读出来：用 read_fulltext 读这一页。") }
        let size = |row: &Value, notes: &[Value]| row.to_string().len() + notes.iter().map(|v| v.to_string().len()).sum::<usize>();
        if size(&row, &abstracts[before..]) > room {
            if !rows.is_empty() { abstracts.truncate(before); break }
            evidence::fit(&mut row, &mut abstracts, room);
        }
        room = room.saturating_sub(size(&row, &abstracts[before..]));
        rows.push(row);
    }
    batch.truncate(rows.len());
    let count = |has: &str| works.iter().filter(|work| work.has() == has).count();
    let mut out = json!({
        "sentences": cites.len(), "checkable": checkable.len(),
        "works": {"cited": works.len(), "fullText": count("fullText"), "abstract": count("abstract"), "record": count("record"), "notInLibrary": count("notInLibrary"), "notRead": count("notRead")},
        "citations": rows,
    });
    out["revision"] = json!(progress.revision);
    out["progress"] = progress.summary(cites.len(), &all_readable, args["details"] == true);
    if save && args["deferInvalid"] == true {
        let deferred: Vec<_> = args["results"].as_array().into_iter().flatten()
            .filter_map(|r| r["n"].as_u64()).filter(|n| progress.review(*n as usize).is_some_and(|v| v["validationFailed"] == true)).collect();
        if !deferred.is_empty() { out["deferred"] = json!(deferred) }
    }
    if resume && out["progress"]["finishedReadable"] == false {
        out["nextAction"] = json!(if rows.is_empty() {
            "仍有未完成的引用。用同一目标、resume=true 重新读取，去掉 numbers 筛选。"
        } else {
            "只处理当前 citations 并调用 record_citation_checks 保存。deferred 已排入复核，不要重交上一批。带 review 的条目须二次核对后填 reviewed=true 和理由，无法验证时仅保留已核实的摘录并标 uncertain。不要等待用户确认下一批。"
        });
    }
    if !abstracts.is_empty() { out["abstracts"] = json!(abstracts) }
    if let Some(next) = batch.last().and_then(|last| remaining.iter().skip_while(|n| *n != last).nth(1)) { out["next"] = json!(next + 1) }
    if from == 1 && only.is_empty() {
        // Where each work is cited: the sentences by their numbers.
        let mut wheres: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (n, citing) in cites.iter().enumerate() { for at in &citing.works { wheres.entry(*at).or_default().push(n + 1) } }
        let mut unchecked = json!({"sentences": cites.len() - checkable.len()});
        for has in ["notInLibrary", "record", "notRead"] {
            let of: Vec<(usize, &Work)> = works.iter().enumerate().filter(|(_, work)| work.has() == has).collect();
            if of.is_empty() { continue }
            unchecked[has] = json!(of.iter().enumerate().map(|(place, (at, work))| {
                let mut row = json!({"cite": work.called, "n": wheres.get(at)});
                if let Some(paper) = &work.held { (row["paperId"], row["title"]) = (json!(paper.id), json!(paper.title)) } else if !work.entry.is_empty() && place < NAMED { row["text"] = json!(crate::mention::cut(&work.entry, 160)) }
                row
            }).collect::<Vec<_>>());
        }
        let unreadable: Vec<_> = works.iter().enumerate().filter(|(_, work)|work.state==State::Unreadable)
            .map(|(at,work)| json!({"cite":work.called,"n":wheres.get(&at),"paperId":work.held.as_ref().map(|p|&p.id),"action":"检查文字编码，必要时使用 ocr_pdf"})).collect();
        if !unreadable.is_empty() { unchecked["unreadable"]=json!(unreadable) }
        out["unchecked"] = unchecked;
    }
    Ok(out)
}

/// What the person is asked before `import_cited_works` runs. Their entries are not read here: the list is the PDF's.
pub(super) fn preview(store: &Store, args: &Value) -> Result<Vec<String>> {
    let paper = store.get_paper(text(args, "paperId")?)?;
    let numbers = numbers(args)?;
    if numbers.is_empty() { bail!("用 numbers 指定要收进哪几条。") }
    // One line: the card gives what stands before 「》：」 one row, cut at its end, and the rest as many as it needs.
    Ok(vec![format!("《{}》：把参考文献第 {} 条（共 {} 篇）收进文献库，已有的不重复添加，没有全文的查找开放获取的 PDF。会把条目的文字发给 Crossref，把 DOI 发给 OpenAlex、Europe PMC 和出版商。", paper.title, numbers.iter().map(u32::to_string).collect::<Vec<_>>().join("、"), numbers.len())])
}

/// `import_cited_works`: entries of a paper's own list taken into the library, as the 「+」 of 参考文献 takes one
/// (`add_reference`), with their open full texts.
pub(super) fn import_cited_works(store: &mut Store, args: &Value, fetch: Fetch, download: Download) -> Result<Value> {
    let paper = store.get_paper(text(args, "paperId")?)?;
    let mut wanted = numbers(args)?;
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() { bail!("用 numbers 指定要收进哪几条：参考文献的编号，列表没有编号时是第几条。") }
    if wanted.len() > TAKEN { bail!("一次最多收进 {TAKEN} 条，这里有 {} 条：分几次调用。", wanted.len()) }
    let (_, entries) = paper_citations(store, &paper)?;
    let began = Instant::now();
    let (mut rows, mut left, mut unknown): (Vec<Value>, Vec<u32>, Vec<u32>) = (vec![], vec![], vec![]);
    for number in wanted {
        let Some(at) = (0..entries.len()).find(|at| cited_by(&entries, *at) == Some(number)) else { unknown.push(number); continue };
        if began.elapsed() > TIME_TO_TAKE { left.push(number); continue }
        // One that cannot be taken in is no reason to leave the others.
        let mut row = super::web::add_reference(store, &entries[at].text, "", fetch, download).unwrap_or_else(|error| json!({"outcome": "failed", "reason": sources::reasons(&[format!("{error:#}")])}));
        row["reference"] = json!(crate::mention::cut(&entries[at].text, 160));
        row["cite"] = json!(number);
        rows.push(row);
    }
    let of = |outcome: &str| rows.iter().filter(|row| row["outcome"] == outcome).count();
    let texts = rows.iter().filter(|row| row["pdf"] == "saved" || row["pdf"] == "had").count();
    let mut out = json!({"paperId": paper.id, "added": of("added"), "held": of("held"), "withFullText": texts, "notFound": of("not_found") + of("failed"), "works": rows});
    if !left.is_empty() { out["left"] = json!(left) }
    if !unknown.is_empty() { out["notInList"] = json!(unknown) }
    out["next"] = json!("用 read_citations 的 numbers（填这次收进的编号）取引用它们的句子，接着核对；没有找到全文的只有摘要可依据。left 里的是时间不够没有处理的，可以再调用一次。");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::libraries;
    use crate::model::{Paper, new_id};
    use crate::pagemap::tests::laid_pdf;
    use crate::store::Store;
    use crate::tools::tests::{no_download, offline};
    use serde_json::{Value, json};
    use std::path::Path;

    const TITLES: [&str; 4] = ["Roots and the water they find", "The hairs of roots in dry sand", "Salt at the tip of the root", "How a root cap turns downward"];

    /// A paper of two pages that cites its list of four by number, the last of them never.
    fn citing() -> Vec<u8> {
        let lines = ["Plants have to look for what they live on, and most of it lies in the ground.", "Roots grow toward wet soil when one side of them is dry [1].", "Root hairs reach water held in dry sand [2], and salt slows the tip of a growing root [2, 3].", "Nothing of this was seen in leaves, which have no such cells."];
        let first = std::iter::once((60., 740., 16., "What roots look for".to_string())).chain(lines.iter().enumerate().map(|(n, line)| (60., 700. - 14. * n as f32, 9., line.to_string()))).collect();
        let list = std::iter::once((60., 740., 11., "References".to_string())).chain(TITLES.iter().enumerate().map(|(n, title)| (60., 706. - 14. * n as f32, 9., format!("{}. Name{}, A. B. {title}. Plant J. {}1, 10-2{} (2011).", n + 1, char::from(b'b' + n as u8), n + 1, n + 1)))).collect();
        laid_pdf(&[(first, vec![]), (list, vec![])])
    }

    pub(super) fn call(root: &Path, name: &str, args: Value) -> Result<Value, String> {
        crate::tools::call(root, name, &args, &offline, &no_download)
    }

    #[test]
    fn every_citation_of_a_paper_comes_with_what_it_rests_on() {
        let root = std::env::temp_dir().join(format!("wisp-cited-{}", new_id("T")));
        let info = libraries::create(&root, "根", "", "green").unwrap();
        let mut store = Store::open(&info.dir).unwrap();
        let paper = store.add_paper(Paper { title: "What roots look for".into(), ..Default::default() }).unwrap().id;
        assert!(call(&root, "read_citations", json!({"paperId": paper})).unwrap_err().contains("没有保存 PDF"));
        let path = root.join("citing.pdf");
        std::fs::write(&path, citing()).unwrap();
        store.import_file(&paper, &path, "fulltext").unwrap();
        // Nothing it cites is here: nothing to check, and every work said, with the sentences that cite it.
        let read = call(&root, "read_citations", json!({"paperId": paper})).unwrap();
        assert_eq!((read["sentences"].clone(), read["checkable"].clone(), read["listed"].clone(), read["citations"].clone()), (json!(2), json!(0), json!(4), json!([])), "{read}");
        assert_eq!(read["unchecked"]["notInLibrary"].as_array().unwrap().iter().map(|work| (work["cite"].as_u64().unwrap(), work["n"].clone())).collect::<Vec<_>>(), [(1, json!([1])), (2, json!([2])), (3, json!([2]))]);
        assert_eq!((read["unchecked"]["neverCited"].clone(), read["works"]["notInLibrary"].clone()), (json!([4]), json!(3)));
        assert_eq!(crate::tools::describe_result(&Ok(read)), "2 处引用，0 处可以核对");
        // One with its full text, one with its abstract.
        let first = store.add_paper(Paper { title: TITLES[0].into(), authors: "Nameb, A. B.".into(), year: Some(2011), ..Default::default() }).unwrap().id;
        let text = root.join("first.txt");
        std::fs::write(&text, "words").unwrap();
        let file = store.import_file(&first, &text, "fulltext").unwrap();
        store.save_fulltext_pages(&file.id, &Ok(vec!["Results\n\nWe split the soil around each plant into two halves and kept one of them dry. Roots grew toward the wet soil when the other side was dry. The shoots did not change their growth in any of the pots that we looked at.".into()])).unwrap();
        let second = store.add_paper(Paper { title: TITLES[1].into(), abstract_text: "Hairs of the root take up water from sand.".into(), ..Default::default() }).unwrap().id;
        let read = call(&root, "read_citations", json!({"paperId": paper, "limit": 1})).unwrap();
        assert_eq!((read["checkable"].clone(), read["next"].clone()), (json!(2), json!(2)));
        let one = &read["citations"][0];
        assert_eq!((one["n"].clone(), one["page"].clone(), one["cites"][0]["has"].clone(), one["cites"][0]["paperId"].clone()), (json!(1), json!(1), json!("fullText"), json!(first)));
        assert!(one["sentence"].as_str().unwrap().starts_with("Roots grow toward wet soil") && one["cites"][0]["candidates"][0]["text"].as_str().unwrap().contains("toward the wet soil"), "{one}");
        // The next batch, which says nothing again of what cannot be checked. A work not here stands beside one that is.
        let next = call(&root, "read_citations", json!({"paperId": paper, "from": 2})).unwrap();
        assert!(next["unchecked"].is_null() && next["next"].is_null());
        assert_eq!(next["citations"][0]["cites"].as_array().unwrap().iter().map(|cite| cite["has"].as_str().unwrap()).collect::<Vec<_>>(), ["abstract", "notInLibrary"]);
        assert_eq!(next["abstracts"], json!([{"cite": 2, "paperId": second, "page": 0, "text": "Hairs of the root take up water from sand."}]));
        // Those that cite a work just taken in.
        let of = |numbers: Value| call(&root, "read_citations", json!({"paperId": paper, "numbers": numbers})).unwrap()["citations"].as_array().unwrap().iter().map(|row| row["n"].as_u64().unwrap()).collect::<Vec<_>>();
        assert_eq!((of(json!([3])), of(json!([1])), of(json!([4]))), (vec![2], vec![1], vec![]));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn works_of_the_list_are_taken_in_by_their_numbers() {
        let root = std::env::temp_dir().join(format!("wisp-cited-{}", new_id("T")));
        let info = libraries::create(&root, "根", "", "green").unwrap();
        let mut store = Store::open(&info.dir).unwrap();
        let paper = store.add_paper(Paper { title: "What roots look for".into(), ..Default::default() }).unwrap().id;
        let path = root.join("citing.pdf");
        std::fs::write(&path, citing()).unwrap();
        store.import_file(&paper, &path, "fulltext").unwrap();
        // Crossref knows the second and the third; the fifth is no entry.
        let crossref = |url: &str| -> Result<String, String> {
            let work = |n: usize| json!({"DOI": format!("10.1234/w{n}"), "title": [TITLES[n - 1]], "author": [{"family": format!("Name{}", char::from(b'a' + n as u8)), "given": "A. B."}], "issued": {"date-parts": [[2011]]}, "type": "journal-article", "abstract": "Seen in sand."});
            let found = (2..=3).find(|n| url.contains(&format!("10.1234%2Fw{n}")) || url.contains(&format!("10.1234/w{n}")) || url.contains(&crate::lookup::encode(TITLES[n - 1])));
            if !url.contains("crossref") { return Err("offline".into()) }
            Ok(match found { Some(n) if url.contains("query.bibliographic") => json!({"message": {"items": [work(n)]}}), Some(n) => json!({"message": work(n)}), None => json!({"message": {"items": []}}) }.to_string())
        };
        let take = |args: Value| crate::tools::call(&root, "import_cited_works", &args, &crossref, &no_download);
        let args = json!({"paperId": paper, "numbers": [3, 2, 2, 4, 9]});
        let asked = crate::tools::preview_call(&store, "import_cited_works", &json!({"paperId": paper, "numbers": [2, 3]})).unwrap();
        assert!(asked.len() == 1 && asked[0].starts_with("《What roots look for》：把参考文献第 2、3 条（共 2 篇）收进文献库"), "{asked:?}");
        let done = take(args.clone()).unwrap();
        assert_eq!((done["added"].clone(), done["notFound"].clone(), done["notInList"].clone()), (json!(2), json!(1), json!([9])), "{done}");
        assert_eq!(done["works"].as_array().unwrap().iter().map(|row| (row["cite"].as_u64().unwrap(), row["outcome"].as_str().unwrap().to_string())).collect::<Vec<_>>(), [(2, "added".into()), (3, "added".into()), (4, "not_found".into())]);
        // Once more adds nothing, and what is here now is there to check.
        assert_eq!(take(args).unwrap()["held"], 2);
        let read = call(&root, "read_citations", json!({"paperId": paper})).unwrap();
        assert_eq!((read["checkable"].clone(), read["works"]["abstract"].clone()), (json!(1), json!(2)));
        assert!(take(json!({"paperId": paper, "numbers": (1..40).collect::<Vec<_>>()})).unwrap_err().contains("最多"));
        assert!(take(json!({"paperId": paper, "numbers": []})).is_err());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_manuscript_is_gone_through_by_its_sections() {
        let root = std::env::temp_dir().join(format!("wisp-cited-{}", new_id("T")));
        let info = libraries::create(&root, "根", "", "green").unwrap();
        let mut store = Store::open(&info.dir).unwrap();
        let zhang = store.add_paper(Paper { title: "Root stem cell niche".into(), authors: "Zhang, Wei".into(), year: Some(2021), abstract_text: "WOX5 maintains the quiescent centre.".into(), ..Default::default() }).unwrap().id;
        store.add_paper(Paper { title: "Leaf development".into(), authors: "Li, Na".into(), year: Some(2019), ..Default::default() }).unwrap();
        let made = store.create_manuscript("根的综述", "zh").unwrap();
        let read = |args: Value| call(&root, "read_manuscript_citations", args);
        assert!(read(json!({})).unwrap_err().contains("还没有引用"));
        store.save_section_body(&made.sections[0].id, "手打的引用 [1]。").unwrap();
        assert!(read(json!({})).unwrap_err().contains("/linkcites"));
        store.save_section_body(&made.sections[1].id, "静止中心由 WOX5 维持 [@Zhang2021; @Li2019]。叶也是这样 [@Li2019]。没有引用的一句。没有这篇 [@Nobody2000]。").unwrap();
        let found = read(json!({"manuscript": "根的综述"})).unwrap();
        assert_eq!((found["sentences"].clone(), found["checkable"].clone(), found["unchecked"]["typed"].clone()), (json!(3), json!(1), json!(1)), "{found}");
        let one = &found["citations"][0];
        assert_eq!((one["section"].as_str(), one["sentence"].as_str()), (Some(made.sections[1].name.as_str()), Some("静止中心由 WOX5 维持 [@Zhang2021; @Li2019]。")));
        assert_eq!(one["cites"].as_array().unwrap().iter().map(|cite| (cite["cite"].as_str().unwrap(), cite["has"].as_str().unwrap())).collect::<Vec<_>>(), [("@Zhang2021", "abstract"), ("@Li2019", "record")]);
        assert_eq!((found["abstracts"][0]["paperId"].clone(), found["unchecked"]["record"][0]["n"].clone(), found["unchecked"]["notInLibrary"][0]["cite"].clone()), (json!(zhang), json!([1, 2]), json!("@Nobody2000")));
        std::fs::remove_dir_all(root).ok();
    }
}
