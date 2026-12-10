//! The shelf as an assistant inside one library reaches it (`tools::GROUPS`, the group `shelf`): `search_shelf`
//! finds papers in the other libraries by their records, and `copy_papers` brings papers of another library into
//! this one, which the person agrees to first (`tools::CONFIRMING`).
//!
//! Finding is a tool of its own, not a `library` on the tools that read: the table of a library's conversation
//! stays as it was sent, and the two come in at its end when they are asked for. A paper found is then read with
//! the tools there are: the window names it by a label that says its library (`ai::resolve_labels`), `wisp` and
//! MCP by its id and `library`. Nothing here changes another library: the copy only reads the one it copies from.

use super::{data_root, find_library, number, text, texts};
use crate::libraries::{self, LibraryInfo};
use crate::shelf_find;
use crate::store::Store;
use crate::transfer::Held;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::Path;

/// How many ways of saying it one call may try: models write a dozen at once (deepseek-flash wrote nine where eight
/// were allowed, and lost a step to being told so).
const QUERIES_MAX: usize = 16;
/// How many papers of one library a call lists when not told, and at most.
const FOUND: (usize, usize) = (20, 100);
/// How many papers one call copies at most: what the person is asked about is read before the yes.
const COPIED_MAX: usize = 200;

/// The libraries a call names, among those on the shelf but `own`; all of them when it names none.
fn chosen(root: &Path, wanted: &[String], own: Option<&LibraryInfo>) -> Result<Vec<LibraryInfo>> {
    let mut shelf: Vec<LibraryInfo> = libraries::list(root).into_iter().filter(|info| !info.draft && own.is_none_or(|own| own.id != info.id)).collect();
    if wanted.is_empty() { return Ok(shelf) }
    let mut out: Vec<LibraryInfo> = vec![];
    for name in wanted {
        if own.is_some_and(|own| own.id == *name || own.name.eq_ignore_ascii_case(name)) { bail!("「{name}」就是这个文献库：在其中找文献用 list_papers。") }
        let Some(at) = shelf.iter().position(|info| info.id == *name || info.name.to_lowercase() == name.to_lowercase()) else {
            if out.iter().any(|info| info.id == *name || info.name.to_lowercase() == name.to_lowercase()) { continue }
            let names: Vec<String> = shelf.iter().chain(&out).map(|info| format!("「{}」", info.name)).collect();
            bail!("没有这个文献库：{name}。书架上别的文献库：{}", if names.is_empty() { "没有".to_string() } else { names.join("、") });
        };
        out.push(shelf.remove(at));
    }
    Ok(out)
}

/// `search_shelf`: the papers of the other libraries that one of `queries` finds, library by library, those whose
/// title says it first. With `own` (the library the conversation is in) that library is left out, and a paper it
/// already holds is marked `here`.
pub fn search(root: &Path, args: &Value, own: Option<(&Store, &LibraryInfo)>) -> Result<Value> {
    let queries: Vec<Vec<String>> = texts(args, "queries")?.iter().map(|query| query.to_lowercase().split_whitespace().map(str::to_string).collect::<Vec<_>>()).filter(|words| !words.is_empty()).collect();
    if queries.is_empty() { bail!("参数 queries 至少要有一条：要找的词，几种说法各写一条。") }
    if queries.len() > QUERIES_MAX { bail!("参数 queries 一次最多 {QUERIES_MAX} 条。") }
    let limit = number(args, "limit", FOUND.0, FOUND.1)?.max(1);
    let libraries = chosen(root, &texts(args, "libraries")?, own.map(|(_, info)| info))?;
    if libraries.is_empty() { bail!("书架上没有别的文献库。") }
    let shelf = shelf_find::read(&libraries);
    let (mut out, mut total) = (vec![], 0);
    for (at, (id, name, _)) in shelf.libraries.iter().enumerate() {
        let Some(info) = libraries.iter().find(|info| info.id == *id) else { continue };
        // Each paper with the queries that found it; a title that holds one comes before the rest.
        let (mut titled, mut rest) = (vec![], vec![]);
        for one in shelf.papers.iter().filter(|one| one.library == at) {
            let by: Vec<(usize, bool)> = queries.iter().enumerate().filter_map(|(n, words)| one.holds(words).map(|title| (n, title))).collect();
            if by.is_empty() { continue }
            if by.iter().any(|(_, title)| *title) { titled.push((one, by)) } else { rest.push((one, by)) }
        }
        let matched = titled.len() + rest.len();
        total += matched;
        let shown: Vec<_> = titled.into_iter().chain(rest).take(limit).collect();
        // Those this library holds already: the same record, or one of the same files (`Store::held_papers`).
        let held: Vec<String> = match own {
            Some((store, _)) if !shown.is_empty() => {
                let ids: Vec<String> = shown.iter().map(|(one, _)| one.paper.id.clone()).collect();
                Store::open(&info.dir).and_then(|from| store.held_papers(&from, &ids, true)).unwrap_or_default()
            }
            _ => vec![],
        };
        let found: Vec<Value> = shown
            .iter()
            .map(|(one, by)| {
                let paper = &one.paper;
                let mut row = json!({
                    "id": paper.id, "title": paper.title, "authors": crate::mention::cut(&paper.authors, 60), "year": paper.year, "journal": paper.journal, "fulltext": paper.fulltext,
                    "by": by.iter().map(|(n, _)| queries[*n].join(" ")).collect::<Vec<_>>(),
                });
                if held.contains(&paper.id) { row["here"] = json!(true) }
                row
            })
            .collect();
        out.push(json!({"library": name, "libraryId": id, "papers": info.paper_count, "topic": info.topic, "matched": matched, "found": found}));
    }
    let mut value = json!({"matched": total, "libraries": out});
    if !shelf.failed.is_empty() { value["unread"] = json!(shelf.failed) }
    if total == 0 { value["note"] = json!("这些文献库的题目、作者、期刊、摘要、标签和笔记里都没有这些词。换几种说法再试（英文、同义词、缩写），或把一条里的词减少。") }
    Ok(value)
}

/// The library a copy reads, and the papers of it that are to come: each id once, every one of them there.
fn asked(info: &LibraryInfo, args: &Value) -> Result<(LibraryInfo, Store, Vec<String>)> {
    let named = text(args, "from")?;
    if named.is_empty() { bail!("参数 from 不能为空：文献所在的文献库的 ID 或名称。") }
    let from = find_library(&data_root(info), named).map_err(|e| anyhow!(e))?;
    if from.id == info.id { bail!("「{}」就是这个文献库：文献已经在这里。", from.name) }
    let mut ids: Vec<String> = vec![];
    for id in texts(args, "papers")? { if !ids.contains(&id) { ids.push(id) } }
    if ids.is_empty() { bail!("参数 papers 不能为空：要复制的文献。") }
    if ids.len() > COPIED_MAX { bail!("一次最多复制 {COPIED_MAX} 篇，这里是 {} 篇：分几次来。", ids.len()) }
    let store = Store::open(&from.dir)?;
    let missing: Vec<&str> = ids.iter().filter(|id| store.get_paper(id).is_err()).map(String::as_str).collect();
    if !missing.is_empty() { bail!("文献库「{}」里没有这些文献：{}。用 search_shelf 找到它们，再照结果里的写。", from.name, missing.join("、")) }
    Ok((from, store, ids))
}

/// What the card says before `copy_papers` runs: where from, how many, which, and how many of them are here already.
pub fn preview(store: &Store, info: &LibraryInfo, args: &Value) -> Result<Vec<String>> {
    let (from, there, ids) = asked(info, args)?;
    let held = store.held_papers(&there, &ids, true)?;
    let mut lines = vec![format!("从文献库「{}」复制 {} 篇到这里，连同 PDF、附件、标注和笔记；「{}」不变。", from.name, ids.len(), from.name)];
    if !held.is_empty() { lines.push(format!("其中 {} 篇这里已经有：并到已有的条目上，已有的内容不改，空着的补上。", held.len())) }
    const LISTED: usize = 12;
    for id in ids.iter().take(LISTED) {
        let paper = there.get_paper(id)?;
        // By who and when, and by its title: the person agrees to papers, not to labels.
        let title = crate::mention::cut(&paper.title, 90);
        let named = match crate::mention::byline(&paper) {
            by if by.is_empty() || title.is_empty() => format!("{by}{title}"),
            by => format!("{by} · {title}"),
        };
        lines.push(format!("{named}{}", if held.contains(id) { "（这里已有）" } else { "" }));
    }
    if ids.len() > LISTED { lines.push(format!("……等 {} 篇", ids.len())) }
    Ok(lines)
}

/// `copy_papers`: papers of the library `from` copied into this one (`Store::copy_papers`), one already held joined
/// to what is here with nothing of it changed (`Held::Append`). The other library is only read.
pub fn copy(store: &mut Store, info: &LibraryInfo, args: &Value) -> Result<Value> {
    let (from, there, ids) = asked(info, args)?;
    let taken = store.copy_papers(&there, &ids, Held::Append)?;
    let joined = taken.iter().filter(|one| one.joined).count();
    let papers: Vec<Value> = taken.iter().map(|one| json!({"id": one.paper, "title": store.get_paper(&one.paper).map(|paper| paper.title).unwrap_or_default(), "joined": one.joined})).collect();
    Ok(json!({
        "from": from.name, "copied": taken.len() - joined, "joined": joined, "papers": papers,
        "note": "这些文献现在是这个文献库的文献（joined 的是这里原来就有、这次并上的）：之后读和引用它们用这里的 id 或 label。",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Paper, new_id};
    use std::path::PathBuf;

    /// A data folder with three libraries: 「roots」 and 「leaves」 with papers, 「here」 holding one of 「roots」 already.
    fn shelf() -> (PathBuf, LibraryInfo) {
        let root = std::env::temp_dir().join(format!("wisp-shelf-tools-{}", new_id("T")));
        let make = |name: &str, papers: &[Paper]| {
            let info = libraries::create(&root, name, "", "blue").unwrap();
            let mut store = Store::open(&info.dir).unwrap();
            for paper in papers { store.add_paper(paper.clone()).unwrap(); }
            info
        };
        make("roots", &[
            Paper { title: "Heterochrony in root development".into(), authors: "Zhang, Wei".into(), year: Some(2021), doi: "10.1000/roots.1".into(), ..Default::default() },
            Paper { title: "Auxin transport".into(), abstract_text: "An evo-devo view of how lateral roots came to be.".into(), doi: "10.1000/roots.2".into(), ..Default::default() },
            Paper { title: "Nitrate uptake kinetics".into(), ..Default::default() },
        ]);
        make("leaves", &[Paper { title: "Leaf shape and deep homology".into(), tags: vec!["evo-devo".into()], ..Default::default() }]);
        let here = make("here", &[Paper { title: "Heterochrony in root development".into(), doi: "10.1000/roots.1".into(), ..Default::default() }]);
        (root, here)
    }

    #[test]
    fn the_other_libraries_are_searched_by_any_of_the_queries() {
        let (root, here) = shelf();
        let own = Store::open(&here.dir).unwrap();
        let found = search(&root, &json!({"queries": ["evo-devo", "heterochrony", "  "]}), Some((&own, &here))).unwrap();
        assert_eq!(found["matched"], 3);
        let libraries = found["libraries"].as_array().unwrap();
        // The library asked from is not among them.
        assert!(libraries.iter().all(|library| library["library"] != "here") && libraries.len() == 2);
        let roots = libraries.iter().find(|library| library["library"] == "roots").unwrap();
        assert_eq!((roots["matched"].as_u64(), roots["papers"].as_u64()), (Some(2), Some(3)));
        // The title that says it first; each with the query that found it, and whether it is here already.
        assert_eq!(roots["found"][0]["title"], "Heterochrony in root development");
        assert_eq!((roots["found"][0]["by"][0].as_str(), roots["found"][0]["here"].as_bool()), (Some("heterochrony"), Some(true)));
        assert_eq!((roots["found"][1]["title"].as_str(), roots["found"][1]["here"].as_bool()), (Some("Auxin transport"), None));
        // A tag is looked through as the abstract is.
        assert_eq!(libraries.iter().find(|library| library["library"] == "leaves").unwrap()["found"][0]["by"][0], "evo-devo");

        // Only the libraries named, by name or id; its own and one that is not there are said.
        let only = search(&root, &json!({"queries": ["evo-devo"], "libraries": ["LEAVES"]}), Some((&own, &here))).unwrap();
        assert_eq!((only["libraries"].as_array().unwrap().len(), only["matched"].as_u64()), (1, Some(1)));
        assert!(search(&root, &json!({"queries": ["evo-devo"], "libraries": ["here"]}), Some((&own, &here))).unwrap_err().to_string().contains("就是这个文献库"));
        assert!(search(&root, &json!({"queries": ["evo-devo"], "libraries": ["stems"]}), Some((&own, &here))).unwrap_err().to_string().contains("「roots」"));
        // Asked from outside every library, all of them are looked through.
        assert_eq!(search(&root, &json!({"queries": "heterochrony"}), None).unwrap()["matched"], 2);
        // Nothing found says what to try; no query is said.
        assert!(search(&root, &json!({"queries": ["cytokinin"]}), None).unwrap()["note"].as_str().unwrap().contains("换几种说法"));
        assert!(search(&root, &json!({"queries": []}), None).is_err());
        // One library's limit.
        assert_eq!(search(&root, &json!({"queries": ["evo-devo", "heterochrony"], "limit": 1, "libraries": ["roots"]}), None).unwrap()["libraries"][0]["found"].as_array().unwrap().len(), 1);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn papers_of_another_library_are_copied_and_one_held_is_joined() {
        let (root, here) = shelf();
        let roots = find_library(&root, "roots").unwrap();
        let there = Store::open(&roots.dir).unwrap();
        let id = |title: &str| there.list_papers().unwrap().into_iter().find(|paper| paper.title == title).unwrap().id;
        let (held, new) = (id("Heterochrony in root development"), id("Auxin transport"));
        let mut own = Store::open(&here.dir).unwrap();
        let args = json!({"from": "roots", "papers": [held, new, new]});
        let lines = preview(&own, &here, &args).unwrap();
        assert!(lines[0].contains("从文献库「roots」复制 2 篇") && lines[1].contains("其中 1 篇这里已经有"), "{lines:?}");
        assert_eq!(lines[2..], ["Zhang 2021 · Heterochrony in root development（这里已有）", "Auxin transport"]);
        let copied = copy(&mut own, &here, &args).unwrap();
        assert_eq!((copied["copied"].as_u64(), copied["joined"].as_u64(), copied["from"].as_str()), (Some(1), Some(1), Some("roots")));
        assert_eq!(own.list_papers().unwrap().len(), 2);
        // The library copied from keeps all of its papers.
        assert_eq!(there.list_papers().unwrap().len(), 3);
        // A paper that is not there, this library itself and no library at all are said.
        assert!(copy(&mut own, &here, &json!({"from": "roots", "papers": ["P-none"]})).unwrap_err().to_string().contains("没有这些文献：P-none"));
        assert!(copy(&mut own, &here, &json!({"from": "here", "papers": [new]})).unwrap_err().to_string().contains("就是这个文献库"));
        assert!(copy(&mut own, &here, &json!({"papers": [new]})).is_err());
        std::fs::remove_dir_all(root).ok();
    }
}
