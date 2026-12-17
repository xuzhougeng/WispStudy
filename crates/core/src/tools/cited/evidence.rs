//! Evidence omitted from the prose index, especially short identifiers and tables.
//! Keep the text a user can locate on the page. Matching a term is never a verdict.

use super::{Candidate, Paper, Store, Work, passage};
use anyhow::Result;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;

static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9]+(?:[-_.][A-Za-z0-9]+)*").unwrap());
static FORMATTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]\n]*)\]\{color=[^}]*\}").unwrap());
static ITALIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*([A-Za-z][A-Za-z0-9._-]{2,39})\*").unwrap());
// Do not award a table score to software versions followed by citation lists such as "3.1.2 [101,102]".
static INTERVAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?\s*[(\[]\s*\d+(?:\.\d+)?\s*[-–—]\s*\d").unwrap());
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[0-9]+(?:\.[0-9]+)?\b").unwrap());
static QUANTITY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b\d+(?:\.\d+)?(?:\s*[–—-]\s*\d+(?:\.\d+)?)?\s*(?:Ma\b|Mya\b|years?\b|%|mg\b|kg\b|mm\b|cm\b|µm\b|nm\b|h\b|days?\b|fold\b|°C\b)",
    )
    .unwrap()
});
static ATTRIBUTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:et al\.|reported by|previous (?:studies|work)|according to|earlier (?:work|studies)|as reported|reviewed by)|据.{0,15}报道|前人研究").unwrap()
});
static TABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:fig(?:ure)?s?|table|supplementary table)\.?\s*[A-Z]?\d+|[图表]\s*\d").unwrap());

/// A raised author affiliation, its matching footnote, or a math power. Keep ordinary
/// citations in introductions and abstracts and keep bracketed references even in front matter.
pub(super) fn typed(body: &str, heading: &str) -> usize {
    let front = matches!(
        heading.trim().to_lowercase().as_str(),
        "front matter" | "authors" | "affiliations" | "作者" | "作者信息" | "作者单位" | "署名"
    );
    crate::restyle::typed_numbers(body)
        .iter()
        .filter(|(span, numbers, raised)| {
            if !raised {
                return true;
            }
            let before = &body[..span.start];
            let line = before.rsplit('\n').next().unwrap_or("").trim();
            if front
                && (line.is_empty()
                    || (!line.contains(". ")
                        && !line.ends_with(['.', '。'])
                        && line.split_whitespace().next_back().is_some_and(|s| s.starts_with(char::is_uppercase))))
            {
                return false;
            }
            !(matches!(numbers.as_slice(), [2 | 3])
                && (line.ends_with('~')
                    || line.ends_with("diameter")
                    || line.ends_with("radius")
                    || line.ends_with("直径")
                    || line.ends_with("半径"))
                && line.contains(['/', '=', '÷', '×']))
        })
        .count()
}

/// Keep the clause immediately preceding this reference when several sources cover different claims.
/// The full sentence remains available to both the model and the ordinary ranking.
pub(super) fn focus(sentence: &str, work: &Work) -> String {
    let marker = match &work.called {
        Value::String(s) => s.clone(),
        Value::Number(n) => format!("[{n}]"),
        _ => return String::new(),
    };
    let clean = FORMATTED.replace_all(sentence, "$1");
    let Some((before, _)) = clean.split_once(&marker) else { return String::new() };
    let before = if before.rfind('[') > before.rfind(']') { before.rsplit_once('[').unwrap().0 } else { before };
    let before = before.trim_end_matches([' ', '.']);
    let before = if before.ends_with(')')
        && let Some((left, end)) = before.rsplit_once('(')
        && (TABLE.is_match(end) || end.starts_with("Supplementary "))
    {
        left.trim_end()
    } else {
        before
    };
    let part = before.rsplit([']', ';', '；', '。']).next().unwrap_or("").trim_matches(|c: char| c.is_whitespace() || ",，^".contains(c));
    let part = if let Some((_, comparison)) = part.rsplit_once(", ")
        && ["resembling ", "similar to ", "consistent with ", "as reported "].iter().any(|s| comparison.starts_with(s))
    {
        comparison
    } else {
        part
    };
    if part.chars().count() < 5 {
        return String::new();
    }
    part.to_string()
}

/// In order of usefulness: accessions, short all-cap names, then quantitative
/// anchors. Keep the limit per reference independent of manuscript length.
fn anchors(query: &str) -> Vec<String> {
    let mut found = vec![];
    for m in TOKEN.find_iter(query) {
        let t = m.as_str();
        if !(3..=48).contains(&t.len()) || !t.chars().any(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let id = t.chars().any(|c| c.is_ascii_digit());
        if !id && (t.chars().filter(char::is_ascii_uppercase).count() < 2 || t.contains('-')) {
            continue;
        }
        if matches!(t, "DNA" | "RNA" | "PCR" | "PDF" | "DOI" | "Fig" | "WT" | "CRISPR") {
            continue;
        }
        found.push((if id { 0 } else { 1 }, t.to_string()));
    }
    for m in ITALIC.captures_iter(query) {
        found.push((1, m[1].to_owned()));
    }
    for m in QUANTITY.find_iter(query) {
        found.push((2, m.as_str().to_string()));
        // Decimal values in a table will seldom reproduce a rounded interval.
        for t in TOKEN.find_iter(&query[..m.start()]).collect::<Vec<_>>().into_iter().rev().take(4) {
            if t.len() >= 5 && t.as_str().starts_with(char::is_uppercase) {
                found.push((1, t.as_str().to_string()));
                break;
            }
        }
    }
    found.sort_by_key(|(priority, term)| (*priority, std::cmp::Reverse(term.len())));
    let mut seen = HashSet::new();
    found.into_iter().map(|(_, t)| t).filter(|t| seen.insert(t.to_ascii_lowercase())).take(6).collect()
}

/// These signals are a request to look again, never a negative verdict.
/// A valid quotation may still describe the wrong accession or someone else's estimate.
pub(super) fn review_for(claim: &str, quotes: &[&str]) -> Option<&'static str> {
    if quotes.is_empty() {
        return None;
    }
    if quotes.iter().all(|s| ATTRIBUTION.is_match(s)) {
        return Some("摘录可能在转引其他研究，请复核归属");
    }
    let quoted = quotes.join(" ").to_ascii_lowercase();
    let ids: Vec<_> = anchors(claim)
        .into_iter()
        .filter(|s| {
            s.len() >= 4
                && s.chars().any(|c| c.is_ascii_digit())
                && s.chars().any(|c| c.is_ascii_alphabetic())
                && !QUANTITY.is_match(s)
                && !TABLE.is_match(s)
        })
        .collect();
    if !ids.is_empty()
        && !ids.iter().any(|s| {
            quoted.match_indices(&s.to_ascii_lowercase()).any(|(at, word)| {
                !quoted[..at].ends_with(|c: char| c.is_ascii_alphanumeric())
                    && !quoted[at + word.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
            })
        })
    {
        return Some("摘录未包含论断中的标识符，请核对编号或别名");
    }
    for quantity in QUANTITY.find_iter(claim) {
        // Rounding, converted units and crown/stem intervals need human or model review, too.
        if NUMBER.find_iter(quantity.as_str()).any(|wanted| !NUMBER.find_iter(&quoted).any(|n| n.as_str() == wanted.as_str())) {
            return Some("摘录未对上全部数值，请核对区间、单位、舍入和对象");
        }
    }
    None
}

fn window(s: &str, start: usize, end: usize, room: usize) -> String {
    let from = s[..start].char_indices().rev().nth(room).map_or(0, |(n, _)| n);
    let to = s[end..].char_indices().nth(room).map_or(s.len(), |(n, _)| end + n);
    s[from..to].to_string()
}

fn version_warning(paper: &Paper, first: &str, version: &str) -> bool {
    let start = first.chars().take(3200).collect::<String>().to_lowercase();
    paper.publication_status == "preprint"
        || matches!(version, "submittedVersion" | "acceptedVersion" | "preprint")
        || [
            "biorxiv preprint",
            "medrxiv preprint",
            "not certified by peer review",
            "research square",
            "researchsquare.com",
            "10.21203/rs.",
            "arxiv:",
        ]
        .iter()
        .any(|mark| start.contains(mark))
        || (!paper.doi.is_empty()
            && paper.title.split_whitespace().count() >= 6
            && !start.is_empty()
            && !start.contains(&paper.doi.to_ascii_lowercase())
            && paper.title.split_whitespace().filter(|s| start.contains(&s.to_lowercase())).count() * 2 < paper.title.split_whitespace().count())
}

pub(super) struct Source {
    sentences: Vec<Candidate>,
    pages: Vec<String>,
    supplements: Vec<(String, Vec<String>)>,
    files: Vec<Value>,
    version: bool,
}

impl Source {
    pub(super) fn load(store: &Store, paper: &Paper) -> Result<Self> {
        let pages = store.paper_pages(&paper.id)?.unwrap_or_default();
        let mut files = vec![];
        let mut version = String::new();
        for file in store.paper_files(&paper.id)? {
            if file.kind != "fulltext" && (file.format == "pdf" || crate::table::is_table(&file.format)) {
                files.push(json!({"resourceId":file.id,"title":file.title,"format":file.format}));
            } else if file.kind == "fulltext" && version.is_empty() {
                version =
                    store
                        .db
                        .query_row("SELECT coalesce((SELECT version FROM file_origins WHERE resource_id=?1),'')", [&file.id], |r| r.get(0))?;
            }
        }
        let version = version_warning(paper, pages.first().map_or("", String::as_str), &version);
        let supplements = store.attachment_pages(&paper.id)?.into_iter().map(|(f, p)| (f.id, p)).collect();
        Ok(Self { sentences: passage::sentences_of(paper, &store.section_sentences("", &paper.id)?), pages, supplements, files, version })
    }

    pub(super) fn add(&self, row: &mut Value, claim: &str, focus: &str, review: bool) {
        let main = if focus.is_empty() { claim } else { focus };
        let keys = anchors(main);
        let mut queries = vec![claim.to_string()];
        if main != claim {
            queries.push(main.to_string())
        }
        queries.extend(keys.iter().cloned());
        let nearest = passage::nearest(&self.sentences, &queries, if review { 6 } else { super::NEAREST });
        let mut candidates = vec![];
        let mut flagged = false;
        for (at, fair) in nearest {
            let one = &self.sentences[at];
            let mut entry = json!({"text":one.text,"in":one.part,"fair":fair});
            if one.page > 0 {
                entry["page"] = json!(one.page)
            }
            let attribution = ATTRIBUTION.is_match(&one.text);
            if attribution {
                entry["possibleSecondary"] = json!(true);
                flagged = true
            }
            if (review || attribution || QUANTITY.is_match(main))
                && one.page > 0
                && let Some(page) = self.pages.get(one.page - 1)
                && let Some(pos) = crate::fulltext::find_text(page, &one.text).first()
            {
                entry["context"] = json!(window(page, pos.start, pos.end, 180));
            }
            candidates.push(entry);
        }
        let mut hits = vec![];
        let mut seen = HashSet::new();
        for key in &keys {
            let pattern = format!(
                r"(?i)(?:^|[^a-z0-9])({}{})(?:$|[^a-z0-9])",
                regex::escape(key),
                if key.chars().all(|c| c.is_ascii_uppercase()) { "s?" } else { "" }
            );
            let Ok(re) = Regex::new(&pattern) else { continue };
            let mut best = vec![];
            let unit =
                |s: &str| s.trim_start_matches(|c: char| c.is_ascii_digit() || c.is_whitespace() || ".–—-".contains(c)).to_ascii_lowercase();
            let units: Vec<_> = QUANTITY.find_iter(main).map(|m| unit(m.as_str())).collect();
            let numbers = !units.is_empty();
            for (id, pages) in std::iter::once(("", &self.pages)).chain(self.supplements.iter().map(|(id, p)| (id.as_str(), p))) {
                for (index, page) in pages.iter().enumerate() {
                    for hit in re.captures_iter(page).take(32) {
                        let m = hit.get(1).unwrap();
                        let snippet = window(page, m.start(), m.end(), if review { 320 } else { 175 });
                        let quantitative = numbers && snippet.chars().filter(char::is_ascii_digit).count() >= 8;
                        // Lower-case mutant symbols and upper-case gene/protein names often coexist.
                        // For a range prefer both the source table and prose stating an estimate in units.
                        let same_case = key.chars().all(|c| c.is_ascii_lowercase()) && m.as_str() == key;
                        let estimate = numbers && QUANTITY.find_iter(&snippet).any(|m| units.contains(&unit(m.as_str())));
                        // A quoted estimate is useful for distinguishing attribution. Give an actual
                        // interval the first slot even if the column header with its unit is off screen.
                        let attributed = ATTRIBUTION.is_match(&snippet);
                        let score = 16 * usize::from(quantitative && INTERVAL.is_match(&snippet))
                            + 3 * usize::from(quantitative)
                            + 4 * usize::from(same_case)
                            + 8 * usize::from(estimate)
                            + 4 * usize::from(estimate && attributed)
                            + 2 * usize::from(TABLE.is_match(&snippet))
                            + usize::from(!attributed);
                        best.push((score, index + 1, id, snippet));
                    }
                }
            }
            best.sort_by_key(|e| std::cmp::Reverse(e.0));
            let mut left = if review {
                3
            } else if numbers {
                2
            } else {
                1
            };
            for (_, page, id, snippet) in best {
                if !seen.insert((id, page, key)) {
                    continue;
                }
                let mut hit = json!({"term":key, "page":page,"text":snippet});
                if !id.is_empty() {
                    hit["resourceId"] = json!(id)
                }
                if ATTRIBUTION.is_match(&snippet) {
                    hit["possibleSecondary"] = json!(true);
                    flagged = true
                }
                hits.push(hit);
                left -= 1;
                if left == 0 {
                    break;
                }
            }
            if hits.len() >= (if review { 6 } else { 3 }) {
                break;
            }
        }
        if !hits.is_empty() {
            row["matches"] = json!(hits)
        }
        if !keys.is_empty() {
            row["anchors"] = json!(keys)
        }
        if !self.files.is_empty() {
            row["supplements"] = json!(self.files)
        }
        if self.version {
            row["versionWarning"] = json!("附件可能为其他版本。核对 DOI 和题名，必要时用 check_published_abstract。")
        }
        if flagged || candidates.iter().all(|v| v["fair"] != true) || QUANTITY.is_match(main) {
            row["checkContext"] = json!(true)
        }
        row["candidates"] = json!(candidates);
    }
}

/// A single sentence can cite dozens of papers. Remove lower-ranked context
/// across *all* its sources before the generic output limit can drop whole sources.
pub(super) fn fit(row: &mut Value, abstracts: &mut [Value], room: usize) {
    row["evidenceNote"] = json!("本句引用多篇，已缩短候选。需要更多原文时按 paperId 查阅，摘要可用 get_paper。");
    let fits = |row: &Value, summaries: &[Value]| row.to_string().len() + summaries.iter().map(|s| s.to_string().len()).sum::<usize>() <= room;
    for keep in [3, 2, 1, 0] {
        for source in row["cites"].as_array_mut().into_iter().flatten() {
            if let Some(candidates) = source["candidates"].as_array_mut() {
                candidates.truncate(keep);
                for item in candidates.iter_mut().skip(usize::from(keep > 2)) {
                    if let Some(fields) = item.as_object_mut() {
                        fields.remove("context");
                    }
                }
            }
            if let Some(hits) = source["matches"].as_array_mut() {
                hits.truncate(keep.min(2));
            }
            if keep == 0
                && let Some(fields) = source.as_object_mut()
            {
                fields.remove("focus");
                fields.remove("supplements");
            }
        }
        if fits(row, abstracts) {
            return;
        }
    }
    for summary in abstracts {
        if let Some(fields) = summary.as_object_mut() {
            fields.remove("text");
        }
    }
}
