//! One current result per citing sentence. A new file, changed text or a newly
//! resolved reference invalidates only the rows that depend on it. The revision
//! guards an entire submission against numbering changes since the read.
use super::{Citing, Store, Work, evidence, text};
use anyhow::{Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const VERDICTS: [&str; 6] = ["supported", "partial", "secondary", "missing", "contradicted", "uncertain"];

pub(super) struct Progress {
    pub revision: String,
    pub(super) saved: BTreeMap<usize, Value>,
}

impl Progress {
    pub fn review(&self, n: usize) -> Option<&Value> {
        self.saved.get(&n).filter(|row| row["pendingReview"] == true)
    }

    pub fn finished(&self, n: usize) -> bool {
        self.saved.contains_key(&n) && self.review(n).is_none()
    }

    pub fn summary(&self, total: usize, checkable: &[usize], details: bool) -> Value {
        let mut counts: BTreeMap<&str, usize> = VERDICTS.into_iter().map(|v| (v, 0)).collect();
        let mut reasons = vec![];
        let mut basis = BTreeMap::new();
        let mut review = vec![];
        let mut attention = vec![];
        let mut incomplete = vec![];
        for (&n, row) in &self.saved {
            if self.review(n).is_some() {
                review.push(n);
                continue;
            }
            let Some(verdict) = row["verdict"].as_str() else { continue };
            if row.get("uncheckedSources").is_some() {
                incomplete.push(n)
            }
            if row["needsAttention"] == true {
                attention.push(n);
                reasons.push(json!({"n":n,"needsAttention":true,"reason":row["reason"]}));
                continue;
            }
            *counts.entry(verdict).or_default() += 1;
            *basis.entry(row["basis"].as_str().unwrap_or("none")).or_insert(0usize) += 1;
            if verdict != "supported" {
                reasons.push(json!({"n":n,"verdict":verdict,"reason":row["reason"]}))
            }
        }
        let checked: usize = counts.values().sum();
        let remaining: Vec<_> = checkable.iter().map(|i| i + 1).filter(|n| !self.saved.contains_key(n)).collect();
        let unavailable: Vec<_> = (0..total).filter(|n| checkable.binary_search(n).is_err()).map(|i| i + 1).collect();
        let mut out = json!({"total":total,"checked":checked,"counts":counts,"basis":basis,
            "incompleteSources":incomplete, "pendingReview":review,"needsAttention":attention,"remaining":remaining,"unavailable":unavailable,
            "complete":checked==total, "finishedReadable":remaining.is_empty() && review.is_empty()});
        if details || out["finishedReadable"] == true {
            out["issues"] = json!(reasons)
        }
        out
    }
}

fn hash(value: &Value) -> String {
    format!("{:x}", Sha256::digest(value.to_string()))
}

fn stamps(store: &Store, cites: &[Citing], works: &[Work]) -> Result<Vec<String>> {
    let mut stmt = store.db.prepare("SELECT r.id,r.sha256,coalesce(t.extracted_at,'') FROM resources r LEFT JOIN fulltext_text t ON r.id=t.resource_id WHERE r.paper_id=?1 ORDER BY r.id")?;
    let mut refs = vec![];
    for work in works {
        let stamp = if let Some(p) = &work.held {
            let files =
                stmt.query_map([&p.id], |r| Ok([r.get::<_, String>(0)?, r.get(1)?, r.get(2)?]))?.collect::<rusqlite::Result<Vec<_>>>()?;
            json!([p.id, p.title, p.doi, p.abstract_text, work.published, work.has(), files])
        } else {
            json!(work.entry)
        };
        refs.push(hash(&json!([work.called, stamp])));
    }
    Ok(cites.iter().map(|c| hash(&json!([c.at, c.sentence, c.works.iter().map(|at| &refs[*at]).collect::<Vec<_>>()]))).collect())
}

// PDFs can insert a discretionary soft hyphen (U+00AD) before a line
// break. Preserve visible hyphens, signs, decimals, inequalities and case.
fn contains(original: &str, quote: &str) -> bool {
    let fold = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '\u{ad}').collect::<String>();
    let key = fold(quote);
    key.chars().any(char::is_alphanumeric) && fold(original).contains(&key)
}

fn verify(store: &Store, work: &Work, item: &Value) -> Result<&'static str> {
    let Some(paper) = &work.held else { bail!("文献不在库内") };
    let quote = text(item, "quote")?.trim();
    ensure!((3..=1500).contains(&quote.chars().count()), "请给出 3–1500 字的原文摘录");
    let resource = text(item, "resourceId")?;
    let page = item["page"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| anyhow::anyhow!("缺少页码，摘要请填 0"))?;
    if !resource.is_empty() {
        let file = store.paper_files(&paper.id)?.into_iter().find(|f| f.id == resource).ok_or_else(|| anyhow::anyhow!("附件不属于该文献"))?;
        if crate::table::is_table(&file.format) {
            let book = crate::table::open(&store.file_path(&file)).map_err(anyhow::Error::msg)?;
            let sheet = item["sheet"].as_u64().unwrap_or(1);
            ensure!(sheet > 0 && sheet <= book.sheets.len() as u64 && page > 0, "副表的表页与行号从 1 开始");
            let mut found = false;
            book.sheet(sheet as usize - 1).map_err(anyhow::Error::msg)?.rows(&mut |n, cells| {
                if n == page {
                    found = contains(&cells.join(" "), quote)
                }
                n < page
            });
            ensure!(found, "未在指定表页、行找到摘录");
            return Ok("table");
        }
        ensure!(page > 0 && file.format == "pdf", "附件需要 PDF 页码或副表行号");
    }
    if item["published"] == true || (page == 0 && work.published.is_some()) {
        ensure!(page == 0 && resource.is_empty(), "发表版摘要页码应为 0");
        let body: Option<String> =
            store.db.query_row("SELECT body FROM citation_abstracts WHERE doi=?1", [&paper.doi], |r| r.get(0)).optional()?;
        ensure!(body.is_some_and(|s| contains(&s, quote)), "先用 check_published_abstract 核对同一 DOI 的摘要和摘录");
        return Ok("publishedAbstract");
    }
    if page == 0 {
        ensure!(contains(&paper.abstract_text, quote), "摘要中没有这段摘录");
        return Ok("abstract");
    }
    let pages = if resource.is_empty() { store.paper_pages(&paper.id)? } else { store.fulltext_pages(resource)?.and_then(Result::ok) };
    if !pages.as_ref().and_then(|p| p.get(page - 1)).is_some_and(|s| contains(s, quote)) {
        // A locator is a hint for the reviewer, never permission to change
        // pages or silently substitute an abstract for a full-text quote.
        if resource.is_empty() && contains(&paper.abstract_text, quote) {
            bail!("第 {page} 页没有这段原文，记录摘要中有匹配。请核实后用 page=0");
        }
        if let Some(found) = pages.as_ref().and_then(|pages| pages.iter().position(|s| contains(s, quote))) {
            bail!("第 {page} 页没有这段原文，第 {} 页有匹配，请核对上下文", found + 1);
        }
        bail!("第 {page} 页没有这段原文，请核对页码、数字与摘录");
    }
    // Figure labels and captions are verifiable text. Reading the colours or axes
    // remains a model judgment, recorded separately from a text-only comparison.
    Ok(if item["visual"] == true {
        "figure"
    } else if resource.is_empty() {
        "text"
    } else {
        "supplement"
    })
}

fn validate(store: &Store, citing: &Citing, works: &[Work], item: &Value, previous: Option<&Value>, defer: bool) -> Result<Value> {
    let verdict = text(item, "verdict")?;
    ensure!(VERDICTS.contains(&verdict), "未知结论 {verdict}");
    let reason = text(item, "reason")?.trim();
    ensure!(reason.chars().count() <= 600 && (verdict == "supported" || !reason.is_empty()), "请用至多 600 字说明理由");
    let reviewed = item["reviewed"] == true;
    let pending = previous.is_some_and(|v| v["pendingReview"] == true || v["reviewed"] == true || v["needsAttention"] == true);
    ensure!(!reviewed || pending, "只有上次返回 review 的条目可以提交复核结果");
    ensure!(!reviewed || !reason.is_empty(), "复核时请说明结论的依据");
    let mut seen = BTreeSet::new();
    let mut evidence = vec![];
    let mut basis = BTreeSet::new();
    let mut problems = Vec::new();
    if !item["evidence"].is_null() {
        ensure!(item["evidence"].is_array(), "evidence 应为数组")
    }
    for entry in item["evidence"].as_array().into_iter().flatten() {
        let source = entry["source"].as_u64().unwrap_or(0) as usize;
        ensure!(source > 0 && source <= citing.works.len(), "source 应为本句 cites 中的序号");
        let work = &works[citing.works[source - 1]];
        let kind = match verify(store, work, entry) {
            Ok(kind) => kind,
            Err(err) if defer && !err.is::<rusqlite::Error>() && !err.is::<std::io::Error>() => {
                let cite = work.called.as_str().map(str::to_owned).unwrap_or_else(|| work.called.to_string());
                problems.push(format!("来源 {source}（{cite}）{err}"));
                continue;
            }
            Err(err) => return Err(err.context(format!("来源 {source}（{}）", work.called))),
        };
        seen.insert(source);
        basis.insert(kind);
        let mut kept = entry.clone();
        kept["cite"] = work.called.clone();
        kept["basis"] = json!(kind);
        evidence.push(kept);
    }
    let missing: Vec<_> = (1..=citing.works.len()).filter(|n| !seen.contains(n)).collect();
    if verdict == "missing" && (!citing.works.iter().all(|i| works[*i].has() == "fullText") || text(item, "searched")?.trim().is_empty()) {
        problems.push("找不到依据要有可读全文并说明检索范围 searched，否则请用 uncertain".to_owned());
    }
    if !matches!(verdict, "missing" | "uncertain") && !missing.is_empty() {
        problems.push(format!("本次提交缺少来源 {missing:?} 的有效摘录，请补足原文证据或标 uncertain"));
    }
    if verdict == "partial" && !basis.iter().any(|k| !matches!(*k, "abstract" | "publishedAbstract")) {
        problems.push("只凭摘要无法确定正文有没有补足其余论断，请用 uncertain 或核对全文".to_owned());
    }
    // A failed check is never a verdict. Keep verified excerpts for the second
    // pass. Only an explicit review can exhaust that pass, never a replay.
    if !problems.is_empty() {
        let why = problems.join("。");
        ensure!(defer, "{why}");
        if let Some(old) = previous {
            for entry in old["evidence"].as_array().into_iter().flatten() {
                if !evidence.contains(entry) {
                    evidence.push(entry.clone());
                    seen.insert(entry["source"].as_u64().unwrap_or(0) as usize);
                }
            }
        }
        let unchecked: Vec<_> = (1..=citing.works.len()).filter(|n| !seen.contains(n)).collect();
        let mut row = json!({"n":item["n"],"verdict":"uncertain","reason":crate::mention::cut(&why,600),
            "evidence":evidence,"pendingReview":!reviewed,"reviewed":false,"needsAttention":reviewed,"validationFailed":true});
        if !unchecked.is_empty() {
            row["uncheckedSources"] = json!(unchecked);
        }
        return Ok(row);
    }
    let kind = if basis.len() > 1 { "mixed" } else { basis.first().copied().unwrap_or("none") };
    let mut review_for = vec![];
    if verdict == "supported" && !reviewed {
        for (index, at) in citing.works.iter().enumerate() {
            let mut claim = evidence::focus(&citing.sentence, &works[*at]);
            if claim.is_empty() {
                claim = crate::passage::claim(&citing.sentence);
            }
            let quotes = evidence.iter().filter(|e| e["source"] == index + 1).filter_map(|e| e["quote"].as_str()).collect::<Vec<_>>();
            if let Some(why) = evidence::review_for(&claim, &quotes) {
                review_for.push(json!({"source":index+1,"why":why}));
            }
        }
    }
    let mut value = json!({"n":item["n"],"verdict":verdict,"reason":reason,"evidence":evidence,"basis":kind,
        "pendingReview":(verdict!="supported" || !review_for.is_empty()) && !reviewed,"reviewed":reviewed});
    if !review_for.is_empty() {
        value["reviewFor"] = json!(review_for);
    }
    if !missing.is_empty() {
        value["uncheckedSources"] = json!(missing)
    }
    if verdict == "missing" {
        value["searched"] = item["searched"].clone()
    }
    Ok(value)
}

pub(super) fn progress(store: &mut Store, target: &str, cites: &[Citing], works: &[Work], args: &Value, save: bool) -> Result<Progress> {
    let fingerprints = stamps(store, cites, works)?;
    let revision = hash(&json!([target, fingerprints]))[..24].to_owned();
    let mut saved = BTreeMap::new();
    {
        let mut stmt = store.db.prepare("SELECT n,fingerprint,result FROM citation_verdicts WHERE target=?1")?;
        let rows = stmt.query_map([target], |r| Ok((r.get::<_, usize>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        for row in rows {
            let (n, stamp, result) = row?;
            if n > 0 && fingerprints.get(n - 1) == Some(&stamp) {
                saved.insert(n, serde_json::from_str(&result)?);
            }
        }
    }
    let mut progress = Progress { revision, saved };
    if !save {
        return Ok(progress);
    }
    ensure!(text(args, "revision")? == progress.revision, "稿件、编号或证据已变动，请重新读取并用 resume 继续。");
    let rows = args["results"].as_array().ok_or_else(|| anyhow::anyhow!("请提交 results 数组"))?;
    ensure!((1..=20).contains(&rows.len()), "每批保存 1–20 处");
    let defer = args["deferInvalid"] == true;
    let mut seen = BTreeSet::new();
    let transaction = store.db.unchecked_transaction()?;
    for row in rows {
        let n = row["n"].as_u64().unwrap_or(0) as usize;
        ensure!(n > 0 && n <= cites.len() && seen.insert(n), "第 {n} 处编号重复或越界");
        let citing = &cites[n - 1];
        ensure!(citing.works.iter().any(|at| works[*at].checkable()), "第 {n} 处没有可核查的文献");
        // A retry of a previous automatic batch must not reopen final results
        // or turn a repeated first submission into a review.
        if defer && progress.saved.contains_key(&n) && (progress.finished(n) || row["reviewed"] != true) {
            continue;
        }
        let entry = validate(store, citing, works, row, progress.saved.get(&n), defer)
            .map_err(|err| anyhow::anyhow!("第 {n} 处未通过，本批未保存。{err:#}"))?;
        transaction.execute(
            "INSERT INTO citation_verdicts(target,n,fingerprint,result) VALUES(?1,?2,?3,?4)
            ON CONFLICT(target,n) DO UPDATE SET fingerprint=excluded.fingerprint,result=excluded.result",
            params![target, n, fingerprints[n - 1], entry.to_string()],
        )?;
        progress.saved.insert(n, entry);
    }
    transaction.commit()?;
    Ok(progress)
}
