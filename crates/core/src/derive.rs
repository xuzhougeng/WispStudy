//! 延伸出新库: a library made out of another one. A topic narrows, or a side question grows into a question of its own:
//! that is one more library (a library is one topic), and it rarely starts from nothing. The new library takes the
//! papers the person chose as 复制到文献库 brings them (`Store::copy_papers`: files, marks, notes, conversations; no
//! screening decision, which was made against the other library's goal: they are included by being chosen, and
//! 继续筛 narrows them against the new one), and what the person ticked of the other
//! library's setting-out: its criteria, its saved searches, its custom fields. The tag colours come with the tags.
//!
//! What it leaves behind is one line in the new library's file, `LibraryInfo::origin`: which library it was made out
//! of and when. That is a record and no tie. The two are apart from then on; nothing one of them does reaches the
//! other, and the library it came from is not changed at all.

use crate::libraries::{self, LibraryInfo, Origin};
use crate::model::{FieldDef, new_id};
use crate::store::{SavedSearch, Store};
use crate::time::now_iso;
use crate::transfer::Held;
use anyhow::{Context, Result, bail};
use std::path::Path;

/// What of the other library's setting-out the new one starts with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Carry {
    /// 收录标准.
    pub criteria: bool,
    /// The saved searches, as they are written and switched; none of their runs, and no schedule.
    pub searches: bool,
    /// The custom fields, and with them the values the papers taken hold.
    pub fields: bool,
}

/// What came of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Derived {
    pub info: LibraryInfo,
    /// Papers in the new library.
    pub papers: usize,
    pub searches: usize,
    pub fields: usize,
}

/// Make a library called `name` out of the library `from`, with the papers `papers` of it (ids; none is a library
/// that starts with the setting-out alone). Made in a folder apart and moved to its place once whole, so one that
/// fails leaves nothing on the home page.
pub fn derive(root: &Path, from: &LibraryInfo, name: &str, topic: &str, color: &str, carry: Carry, papers: &[String]) -> Result<Derived> {
    if from.draft { bail!("这段对话还不是文献库：先把它建成文献库，再从它延伸。") }
    let criteria = if carry.criteria { from.criteria.clone() } else { String::new() };
    libraries::check(name, topic, &criteria, color)?;
    let id = new_id("L");
    let (staging, dir) = (root.join(format!(".deriving-{id}")), root.join(&id));
    let made = fill(&staging, from, carry, papers).and_then(|(papers, searches, fields)| {
        std::fs::rename(&staging, &dir).with_context(|| format!("无法创建文件夹 {}", dir.display()))?;
        let now = now_iso();
        let info = LibraryInfo { id, name: name.trim().into(), topic: topic.trim().into(), color: color.into(), criteria, tag_look: from.tag_look.clone(), created_at: now.clone(), opened_at: now, origin: Some(Origin::of(from, "")), dir: dir.clone(), ..Default::default() };
        libraries::save(&info)?;
        Ok(Derived { info, papers, searches, fields })
    });
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_dir_all(&dir);
    }
    made
}

/// How many papers a proposal is asked from, and how much of each abstract is given.
pub const PROPOSAL_PAPERS: usize = 40;
const PROPOSAL_ABSTRACT: usize = 400;

/// What a model is asked for the new library's name and topic: the papers that go with it say what it is about,
/// the library they come from what it is a part of. A person gathers widely first and knows what they are after
/// only once some papers were picked out; the papers picked are that knowledge, and this puts it into words. The
/// answer is read by `libraries::parse_proposal`. `papers` beyond `PROPOSAL_PAPERS` are counted, not shown.
pub fn proposal_prompt(from: &LibraryInfo, papers: &[crate::model::Paper]) -> (String, String) {
    let system = "用户有一个收得比较宽的文献库，现在从里面挑出一批文献，要分出一个主题更具体的新文献库。你根据挑出的这批文献，归纳新文献库的名称和主题描述。\n\
要求：\n\
1. name：新文献库的名称，像一个研究主题，简短具体，不超过 20 个字，不加引号和书名号。它说的是这批文献共同关心的问题，要比原文献库的主题窄，不要照抄原库的名称。\n\
2. topic：主题描述，两三句话：这个文献库收集什么（对象、问题、方法各是什么），关注哪些问题，哪些相邻的内容不在其内。以后助手拟检索式、筛选新文献和回答问题都以它为背景，所以要具体到能据此判断一篇新文献该不该收。不超过 300 字。\n\
3. 只依据给出的题目和摘要归纳，不添加其中没有的研究方向。文献之间差别很大、归不成一个主题时，按占多数的那一类写，并在 topic 末尾用一句话指出还混着哪一类。\n\
4. 用原文献库名称和主题所用的语言；没有主题时用文献题目的语言。\n\
5. 只输出一个 JSON 对象，不要其他文字、不要代码块标记：{\"name\": \"…\", \"topic\": \"…\"}";
    let mut prompt = format!("原文献库：{}\n", from.name);
    if !from.topic.trim().is_empty() { prompt.push_str(&format!("原文献库的主题：{}\n", from.topic.trim())) }
    prompt.push_str(&format!("\n挑出的文献（共 {} 篇{}）：\n", papers.len(), if papers.len() > PROPOSAL_PAPERS { format!("，下面是前 {PROPOSAL_PAPERS} 篇") } else { String::new() }));
    for (at, paper) in papers.iter().take(PROPOSAL_PAPERS).enumerate() {
        let year = paper.year.map(|year| format!("（{year}）")).unwrap_or_default();
        prompt.push_str(&format!("{}. {}{year}\n", at + 1, paper.title.split_whitespace().collect::<Vec<_>>().join(" ")));
        let text = paper.abstract_text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            let cut: String = text.chars().take(PROPOSAL_ABSTRACT).collect();
            prompt.push_str(&format!("   摘要：{cut}{}\n", if cut.len() < text.len() { "…" } else { "" }));
        }
        if !paper.tags.is_empty() { prompt.push_str(&format!("   标签：{}\n", paper.tags.join("、"))) }
    }
    (system.to_string(), prompt)
}

/// The papers of `ids` a proposal is asked from: the first `PROPOSAL_PAPERS` read whole, the rest only counted
/// (the same paper stands in for each of them, unread by `proposal_prompt`).
pub fn proposal_papers(from: &LibraryInfo, ids: &[String]) -> Result<Vec<crate::model::Paper>> {
    let store = Store::open(&from.dir)?;
    let mut papers = vec![];
    for id in ids.iter().take(PROPOSAL_PAPERS) { papers.push(store.get_paper(id)?) }
    papers.extend(ids.iter().skip(PROPOSAL_PAPERS).map(|id| crate::model::Paper { id: id.clone(), ..Default::default() }));
    Ok(papers)
}

fn fill(dir: &Path, from: &LibraryInfo, carry: Carry, papers: &[String]) -> Result<(usize, usize, usize)> {
    std::fs::create_dir_all(dir).with_context(|| format!("无法创建文件夹 {}", dir.display()))?;
    let source = Store::open(&from.dir)?;
    let mut store = Store::open(dir)?;
    let (mut searches, mut fields) = (0, 0);
    // The fields first: a paper's values go to the fields of the same name and kind.
    if carry.fields {
        for field in source.list_fields()? {
            store.save_field(&mut FieldDef { id: String::new(), ..field })?;
            fields += 1;
        }
    }
    if carry.searches {
        for search in source.list_searches()? {
            store.save_search(&mut SavedSearch { id: String::new(), last_run: None, ..search })?;
            searches += 1;
        }
    }
    let mut taken: Vec<String> = store.copy_papers(&source, papers, Held::Append)?.into_iter().map(|taken| taken.paper).collect();
    taken.sort();
    taken.dedup();
    Ok((taken.len(), searches, fields))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FieldKind, Paper};

    #[test]
    fn a_library_made_out_of_another() {
        let root = std::env::temp_dir().join(format!("wisp-derive-{}", new_id("T")));
        let mut from = libraries::create(&root, "根系发育", "根的发育", "green").unwrap();
        from.criteria = "只收拟南芥".into();
        libraries::save(&from).unwrap();
        let mut store = Store::open(&from.dir).unwrap();
        store.save_field(&mut FieldDef { name: "物种".into(), kind: FieldKind::Text, in_table: true, ..Default::default() }).unwrap();
        store.save_search(&mut SavedSearch { kind: "pubmed".into(), query: "root hair".into(), max_results: 50, enabled: true, ..Default::default() }).unwrap();
        let field = store.list_fields().unwrap().remove(0);
        let mut hair = store.add_paper(Paper { title: "Root hairs and ethylene".into(), doi: "10.1234/hair".into(), screening: "included".into(), tags: vec!["根毛".into()], ..Default::default() }).unwrap();
        hair.fields.insert(field.id.clone(), vec!["拟南芥".into()]);
        store.save_paper(&mut hair).unwrap();
        let cap = store.add_paper(Paper { title: "The root cap".into(), ..Default::default() }).unwrap();
        drop(store);

        // The chosen paper with what was ticked; the screening decision does not come, the field's value does.
        let made = derive(&root, &from, " 根毛 ", "根毛的起始", "blue", Carry { criteria: true, searches: true, fields: true }, std::slice::from_ref(&hair.id)).unwrap();
        assert_eq!((made.papers, made.searches, made.fields, made.info.name.as_str(), made.info.criteria.as_str()), (1, 1, 1, "根毛", "只收拟南芥"));
        let origin = made.info.origin.clone().unwrap();
        assert_eq!((origin.library.as_str(), origin.name.as_str(), origin.how.as_str()), (from.id.as_str(), "根系发育", ""));
        let there = Store::open(&made.info.dir).unwrap();
        let papers = there.list_papers().unwrap();
        let new_field = there.list_fields().unwrap().remove(0);
        assert_eq!((papers.len(), papers[0].title.as_str(), papers[0].screening.as_str(), papers[0].tags.join("")), (1, "Root hairs and ethylene", "included", "根毛".to_string()));
        assert_eq!((new_field.name.as_str(), papers[0].fields.get(&new_field.id).map(|values| values.join(""))), ("物种", Some("拟南芥".to_string())));
        let searches = there.list_searches().unwrap();
        assert_eq!((searches.len(), searches[0].query.as_str(), searches[0].last_run.is_none()), (1, "root hair", true));
        // All of a library is its list without what was judged irrelevant there.
        let mut source = Store::open(&from.dir).unwrap();
        let mut out = source.add_paper(Paper { title: "A leaf".into(), ..Default::default() }).unwrap();
        out.screening = "irrelevant".into();
        source.save_paper(&mut out).unwrap();
        let mut kept = source.kept_ids().unwrap();
        kept.sort();
        let mut both = vec![hair.id.clone(), cap.id.clone()];
        both.sort();
        assert_eq!(kept, both);
        source.trash_paper(&out.id).unwrap();
        drop(source);
        // The library it came from is as it was, and its file says nothing new.
        assert_eq!(Store::open(&from.dir).unwrap().list_papers().unwrap().len(), 2);
        assert!(!std::fs::read_to_string(from.dir.join(libraries::INFO_FILE)).unwrap().contains("origin"));

        // Read back from the shelf, with the record; the other library knows what was made out of it, and the name
        // said is the one it has now.
        let plain = derive(&root, &from, "根冠", "", "blue", Carry::default(), std::slice::from_ref(&cap.id)).unwrap();
        assert_eq!((plain.info.criteria.as_str(), plain.searches, plain.fields), ("", 0, 0));
        from.name = "根".into();
        libraries::save(&from).unwrap();
        let all = libraries::list(&root);
        assert_eq!(libraries::offshoots(&all, &from.id).iter().map(|info| info.name.as_str()).collect::<Vec<_>>(), ["根毛", "根冠"]);
        let read = all.iter().find(|info| info.id == made.info.id).unwrap();
        assert_eq!(read.origin.as_ref().unwrap().name_now(&all), "根");
        assert_eq!(read.origin.as_ref().unwrap().name_now(&[]), "根系发育");

        // What a model is asked for the new library's name and topic: where the papers come from, and each of them.
        let asked = proposal_papers(&from, &[hair.id.clone(), cap.id.clone()]).unwrap();
        let (system, prompt) = proposal_prompt(&from, &asked);
        assert!(system.contains("\"name\"") && prompt.starts_with("原文献库：根\n原文献库的主题：根的发育\n") && prompt.contains("共 2 篇）") && prompt.contains("1. Root hairs and ethylene\n   标签：根毛\n2. The root cap\n"), "{prompt}");
        let many: Vec<String> = (0..PROPOSAL_PAPERS + 3).map(|_| hair.id.clone()).collect();
        let (_, prompt) = proposal_prompt(&from, &proposal_papers(&from, &many).unwrap());
        assert!(prompt.contains(&format!("共 {} 篇，下面是前 {PROPOSAL_PAPERS} 篇", PROPOSAL_PAPERS + 3)) && !prompt.contains(&format!("{}. ", PROPOSAL_PAPERS + 1)), "{prompt}");

        // One that cannot be made leaves no folder behind: a name refused, a paper that is not there.
        let folders = || std::fs::read_dir(&root).unwrap().count();
        let before = folders();
        assert!(derive(&root, &from, "", "", "blue", Carry::default(), &[]).is_err());
        assert!(derive(&root, &from, "没有的", "", "blue", Carry::default(), &["P-none".to_string()]).is_err());
        assert_eq!(folders(), before);
        // A conversation is not a library to make one out of.
        let talk = libraries::create_draft(&root, "一个问题").unwrap();
        assert!(derive(&root, &talk, "从对话", "", "blue", Carry::default(), &[]).is_err());
        std::fs::remove_dir_all(root).ok();
    }
}
