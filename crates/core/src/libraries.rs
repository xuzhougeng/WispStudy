//! The libraries under the data folder. Each library is its own folder with
//! a `library.json` (name, topic, colour), a database and its attachments;
//! nothing is shared between two libraries, so a folder can be copied,
//! backed up or handed to someone else on its own.

use crate::model::new_id;
use crate::store::{DB_FILE, Store};
use crate::time::now_iso;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const INFO_FILE: &str = "library.json";
/// The accent colours a library can take by name; the app maps the key to a colour. A library (or a tag) may
/// also have a colour of its own, written `#RRGGBB` (`hex_color`).
pub const COLORS: [&str; 7] = ["blue", "green", "amber", "rose", "violet", "teal", "slate"];
/// How many colours of their own a person keeps in the palette (`Settings::palette`).
pub const PALETTE_MAX: usize = 12;

/// A colour as typed (`#123456`, `123456`, `#abc`, spaces around) in the one form it is kept in: `#RRGGBB`.
pub fn hex_color(text: &str) -> Option<String> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) { return None }
    let full: String = match digits.len() {
        6 => digits.into(),
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        _ => return None,
    };
    Some(format!("#{}", full.to_ascii_uppercase()))
}

/// The value of a colour kept as `#RRGGBB`; a key of `COLORS` is none.
pub fn hex_value(color: &str) -> Option<u32> {
    color.strip_prefix('#').filter(|digits| digits.len() == 6).and_then(|digits| u32::from_str_radix(digits, 16).ok())
}

/// A colour a library or a tag can have: a key of `COLORS`, or `#RRGGBB` as `hex_color` writes it.
pub fn is_color(color: &str) -> bool {
    COLORS.contains(&color) || (hex_value(color).is_some() && hex_color(color).as_deref() == Some(color))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LibraryInfo {
    pub id: String,
    pub name: String,
    /// What this library is about. Shown on its card and given to the
    /// assistant as background when questions are asked.
    pub topic: String,
    pub color: String,
    /// What a paper must be about to be included, in the owner's words: the
    /// assistant screens against it. Empty means the topic alone.
    pub criteria: String,
    /// Run the enabled saved searches on their own every this many hours; 0 is never.
    pub auto_sync_hours: u32,
    /// The levels of 简报 made here on their own (`bulletin`). Not written while there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bulletins: Vec<crate::bulletin::Level>,
    /// Whom 简报 listens to on X (`xposts`). Not written while it was never set.
    #[serde(skip_serializing_if = "crate::xposts::Watch::is_off")]
    pub x: crate::xposts::Watch,
    /// The paper list's last order (`Filters::sort`), so the library opens as it was left.
    pub sort: String,
    /// How 筛选's queue is ordered (`screening::ORDERS`): empty is by the assistant's suggestions. Not written
    /// while empty: a library's file stays as before.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub screen_order: String,
    pub created_at: String,
    /// Last time the library was opened: shown on its card, and the conversations not yet made libraries are listed by it.
    pub opened_at: String,
    /// A conversation started from the home page that has not been made a library yet: the home page lists it
    /// under 最近对话, not among the libraries, and the tools of `wisp` and MCP see it only when it is named by
    /// its id. It is a library in every other way (its own folder, database, papers and manuscripts), so making
    /// it one (`promote`) only names it and clears this. Not written while false: a library's file stays as before.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// Such a conversation that was begun as a manuscript (the home page's 稿件, `create_writing`): its window
    /// opens on the manuscript beside the conversation, empty as it is, and it is named after the manuscript's
    /// title. Not written while false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub writing: bool,
    /// How the sidebar lists the tags: their order, the ones kept at the top, their colours. Not written while plain.
    #[serde(skip_serializing_if = "crate::taglook::TagLook::is_plain")]
    pub tag_look: crate::taglook::TagLook,
    /// The papers whose PDF another library holds and the person said is not needed here (`elsewhere`): the list does
    /// not offer theirs again, 缺 PDF does. Not written while empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pdfs_declined: Vec<String>,
    /// Such a conversation made of a PDF handed over to be read, with nothing done in it so far (`glance`): once it is
    /// left it goes. Not written while there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glance: Option<crate::glance::Glance>,
    /// A conversation the window made before anything was put in it: left with nothing in it, it goes (`glance::blank`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub blank: bool,
    /// The library this one was made out of, when it was (延伸, `derive`). Not written while there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(skip)]
    pub dir: PathBuf,
    #[serde(skip)]
    pub paper_count: usize,
}

/// Where a library came from, when it was made out of another one (`derive`): a record of how it began and nothing
/// more. The two are apart from then on, each with its own papers, criteria and searches; nothing is kept in step.
/// It is in the library's own file, so it goes where the folder goes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Origin {
    /// The library it was made out of, by id.
    pub library: String,
    /// What that library was called then: what is said once it is renamed out of knowing, removed, or on another machine.
    pub name: String,
    /// When.
    pub at: String,
    /// How: empty when the person made it out of that library's papers (延伸出新库), `citing` when it holds the works
    /// that cite a paper of that library (`tools::citing_library`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub how: String,
}

/// `Origin::how` of a library made of the works citing a paper.
pub const CITING: &str = "citing";

impl Origin {
    pub fn of(from: &LibraryInfo, how: &str) -> Origin {
        Origin { library: from.id.clone(), name: from.name.clone(), at: now_iso(), how: how.into() }
    }

    /// What the library it names is called: as it is called now while it is among `all`, else as it was called then.
    pub fn name_now<'a>(&'a self, all: &'a [LibraryInfo]) -> &'a str {
        all.iter().find(|info| info.id == self.library).map_or(self.name.as_str(), |info| info.name.as_str())
    }
}

/// The libraries of `all` that were made out of the library `id`, in the order they were made.
pub fn offshoots<'a>(all: &'a [LibraryInfo], id: &str) -> Vec<&'a LibraryInfo> {
    let mut made: Vec<&LibraryInfo> = all.iter().filter(|info| !info.draft && info.origin.as_ref().is_some_and(|origin| origin.library == id)).collect();
    made.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
    made
}

pub(crate) fn check(name: &str, topic: &str, criteria: &str, color: &str) -> Result<()> {
    if name.trim().is_empty() { bail!("请填写文献库名称。") }
    if name.chars().count() > 60 { bail!("文献库名称不能超过 60 个字符。") }
    if topic.chars().count() > 2000 { bail!("主题描述不能超过 2000 个字符。") }
    if criteria.chars().count() > 4000 { bail!("筛选标准不能超过 4000 个字符。") }
    if !is_color(color) { bail!("不支持的颜色：{color}（可以是 {} 之一，或 #RRGGBB）", COLORS.join("、")) }
    Ok(())
}

thread_local! {
    /// The libraries `list` passes over on this thread (`without`).
    static PASSED_OVER: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
}

/// Run `f` with the libraries of these ids not there for it: whatever it lists, finds by name or names in a refusal
/// (`list`, and all that goes through it) is without them. What the window's assistant runs while libraries are hidden
/// (`Settings::hides`), so that no tool says a name the person put out of sight. Of this thread only.
pub fn without<R>(ids: &[String], f: impl FnOnce() -> R) -> R {
    // Put back however `f` ends: a thread of a pool runs other things after it.
    struct Back(Vec<String>);
    impl Drop for Back {
        fn drop(&mut self) { PASSED_OVER.set(std::mem::take(&mut self.0)) }
    }
    let _back = Back(PASSED_OVER.replace(ids.to_vec()));
    f()
}

/// Every library under `root`, most recently opened first. A folder without
/// a readable `library.json` is not a library and is left alone.
pub fn list(root: &Path) -> Vec<LibraryInfo> {
    let mut found = vec![];
    let Ok(entries) = std::fs::read_dir(root) else { return found };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(text) = std::fs::read_to_string(dir.join(INFO_FILE)) else { continue };
        let Ok(mut info) = serde_json::from_str::<LibraryInfo>(&text) else { continue };
        if info.id.is_empty() || info.name.is_empty() || PASSED_OVER.with_borrow(|ids| ids.contains(&info.id)) { continue }
        info.paper_count = Store::count_papers(&dir.join(DB_FILE));
        info.dir = dir;
        found.push(info);
    }
    found.sort_by(|a, b| b.opened_at.cmp(&a.opened_at).then_with(|| b.created_at.cmp(&a.created_at)));
    found
}

/// `root` holds a library, of any kind: asked before a folder is taken for one in use, without reading what it holds.
pub fn any(root: &Path) -> bool {
    std::fs::read_dir(root).is_ok_and(|entries| entries.flatten().any(|entry| entry.path().join(INFO_FILE).is_file()))
}

pub fn create(root: &Path, name: &str, topic: &str, color: &str) -> Result<LibraryInfo> {
    make(root, name, topic, color, false)
}

fn make(root: &Path, name: &str, topic: &str, color: &str, draft: bool) -> Result<LibraryInfo> {
    check(name, topic, "", color)?;
    let id = new_id("L");
    let dir = root.join(&id);
    std::fs::create_dir_all(&dir).with_context(|| format!("无法创建文件夹 {}", dir.display()))?;
    let now = now_iso();
    let info = LibraryInfo { id, name: name.trim().into(), topic: topic.trim().into(), color: color.into(), created_at: now.clone(), opened_at: now, draft, dir, ..Default::default() };
    save(&info)?;
    // Create the database now so a broken folder shows up here, not later.
    Store::open(&info.dir)?;
    Ok(info)
}

/// The libraries on the shelf: every one under `root` but the conversations not yet made libraries.
pub fn shelved(root: &Path) -> Vec<LibraryInfo> {
    list(root).into_iter().filter(|info| !info.draft).collect()
}

/// The libraries of `all` that stand on the home page, in the order they keep there: the ones in `order` (ids, as
/// the person dragged them) first, then the rest in the order they were made. Opening one does not move it.
pub fn shelf<'a>(all: &'a [LibraryInfo], order: &[String]) -> Vec<&'a LibraryInfo> {
    let mut shelf: Vec<&LibraryInfo> = all.iter().filter(|info| !info.draft).collect();
    let place = |info: &LibraryInfo| order.iter().position(|id| *id == info.id).unwrap_or(usize::MAX);
    shelf.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.created_at.cmp(&b.created_at)).then_with(|| a.id.cmp(&b.id)));
    shelf
}

/// The order to keep after the library `moved` was dragged onto `onto`: it takes that one's place, the others
/// between them step aside. Every library on the shelf is named, so the order holds as libraries come and go.
pub fn reorder(all: &[LibraryInfo], order: &[String], moved: &str, onto: &str) -> Vec<String> {
    let mut ids: Vec<String> = shelf(all, order).into_iter().map(|info| info.id.clone()).collect();
    if let (Some(from), Some(to)) = (ids.iter().position(|id| id == moved), ids.iter().position(|id| id == onto)) {
        let id = ids.remove(from);
        ids.insert(to, id);
    }
    ids
}

/// 文库组: a folder of the home page, holding libraries the person put together. It has a name and nothing else: no topic,
/// no criteria, no assistant of its own, so it is a place on the shelf and never a library of libraries. Which library
/// is in which group is how this person's shelf is arranged, kept with the shelf's order in the settings
/// (`Settings::library_groups`), not in a library's own file, which is shared and copied.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    /// The libraries in it, by id. In what order they stand is the shelf's (`shelf`), not this list's. One removed
    /// since stays named: restored, it is back in its group.
    pub libraries: Vec<String>,
    /// Folded to its heading on the home page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
}

/// How long a group's name may be, in characters.
pub const GROUP_NAME_CHARS: usize = 40;

/// One stretch of the home page: the libraries in no group (`group` is None), or a group and its libraries.
#[derive(Clone, Debug, PartialEq)]
pub struct Section<'g, 'l> {
    pub group: Option<&'g Group>,
    pub libraries: Vec<&'l LibraryInfo>,
}

/// The shelf by groups: first the libraries in no group, then every group in the order the groups keep, each with its
/// libraries in the shelf's order. `shelf` is what is on show (`shelf`, without the hidden ones). The first stretch is
/// always there, empty or not, and so is a group with no library on show. A library named by two groups is in the first.
pub fn sections<'g, 'l>(shelf: &[&'l LibraryInfo], groups: &'g [Group]) -> Vec<Section<'g, 'l>> {
    let mut sections = vec![Section { group: None, libraries: vec![] }];
    sections.extend(groups.iter().map(|group| Section { group: Some(group), libraries: vec![] }));
    for &info in shelf {
        let at = groups.iter().position(|group| group.libraries.contains(&info.id)).map_or(0, |at| at + 1);
        sections[at].libraries.push(info);
    }
    sections
}

/// The group a library is in, if any.
pub fn group_of<'a>(groups: &'a [Group], library: &str) -> Option<&'a Group> {
    groups.iter().find(|group| group.libraries.iter().any(|id| id == library))
}

fn group_name(groups: &[Group], name: &str, but: &str) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { bail!("请填写文库组的名称。") }
    if name.chars().count() > GROUP_NAME_CHARS { bail!("文库组的名称不能超过 {GROUP_NAME_CHARS} 个字符。") }
    if groups.iter().any(|group| group.id != but && group.name.to_lowercase() == name.to_lowercase()) { bail!("已经有一个文库组叫「{name}」。") }
    Ok(name)
}

/// A new group of this name, after the others, with these libraries taken into it; its id.
pub fn add_group(groups: &mut Vec<Group>, name: &str, libraries: &[String]) -> Result<String> {
    let name = group_name(groups, name, "")?;
    let id = new_id("G");
    groups.push(Group { id: id.clone(), name, ..Default::default() });
    for library in libraries { put_in_group(groups, library, Some(&id)) }
    Ok(id)
}

pub fn rename_group(groups: &mut [Group], id: &str, name: &str) -> Result<()> {
    let name = group_name(groups, name, id)?;
    let Some(group) = groups.iter_mut().find(|group| group.id == id) else { bail!("这个文库组已经不在了。") };
    group.name = name;
    Ok(())
}

/// A library put into a group, or with None into none: it leaves the one it was in. A group that is not there takes nothing.
pub fn put_in_group(groups: &mut [Group], library: &str, group: Option<&str>) {
    if group.is_some_and(|id| !groups.iter().any(|group| group.id == id)) { return }
    for one in groups.iter_mut() {
        one.libraries.retain(|id| id != library);
        if Some(one.id.as_str()) == group { one.libraries.push(library.into()) }
    }
}

/// A group taken apart: it is gone, its libraries stand on the shelf in no group. Nothing of a library is touched.
pub fn disband_group(groups: &mut Vec<Group>, id: &str) -> Option<Group> {
    let at = groups.iter().position(|group| group.id == id)?;
    Some(groups.remove(at))
}

/// The group `moved` dragged onto the group `onto`: it takes that one's place, the ones between step aside.
pub fn move_group(groups: &mut Vec<Group>, moved: &str, onto: &str) {
    if let (Some(from), Some(to)) = (groups.iter().position(|group| group.id == moved), groups.iter().position(|group| group.id == onto)) {
        let group = groups.remove(from);
        groups.insert(to, group);
    }
}

/// The library `moved` dragged onto the library `onto`, on a shelf with groups: it goes where that one is. In the same
/// group (or both in none) it takes that one's place as `reorder` has it; from another it joins that one's group (or
/// leaves its own, when that one is in none) and stands before it. The order to keep is returned, the groups are changed.
pub fn drop_onto(all: &[LibraryInfo], order: &[String], groups: &mut [Group], moved: &str, onto: &str) -> Vec<String> {
    if moved == onto { return shelf(all, order).into_iter().map(|info| info.id.clone()).collect() }
    let (was, to) = (group_of(groups, moved).map(|group| group.id.clone()), group_of(groups, onto).map(|group| group.id.clone()));
    if was == to { return reorder(all, order, moved, onto) }
    let mut ids: Vec<String> = shelf(all, order).into_iter().map(|info| info.id.clone()).collect();
    if !ids.iter().any(|id| id == onto) { return ids }
    if let Some(from) = ids.iter().position(|id| id == moved) {
        let id = ids.remove(from);
        let before = ids.iter().position(|id| id == onto).unwrap_or(ids.len());
        ids.insert(before, id);
        put_in_group(groups, moved, to.as_deref());
    }
    ids
}

/// How long the name a conversation gets from its first question is, in characters.
pub const DRAFT_TITLE_CHARS: usize = 24;

/// What a conversation started from the home page is called until it is named: its first question on one
/// line, cut on a whole character with 「…」. A question with no words (only a file) is named after the file.
pub fn draft_title(question: &str) -> String {
    let line = question.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= DRAFT_TITLE_CHARS { return line }
    format!("{}…", line.chars().take(DRAFT_TITLE_CHARS - 1).collect::<String>().trim_end())
}

/// A conversation started from the home page: a library folder like any other, marked `draft`, named after
/// `about` (the first question, or the file it came with). Made only when that first question is sent.
pub fn create_draft(root: &Path, about: &str) -> Result<LibraryInfo> {
    let name = draft_title(about);
    make(root, if name.is_empty() { "新对话" } else { &name }, "", "blue", true)
}

/// A manuscript begun on the home page, in no library (未绑定): a conversation like `create_draft`'s, marked
/// `writing`, holding one manuscript that is a piece of text under no heading (`Store::create_piece`), in
/// `language`. It is named after the manuscript, which has no title yet: `name` is what such a manuscript is
/// called where the person reads it. The second value is the manuscript's id.
pub fn create_writing(root: &Path, name: &str, language: &str) -> Result<(LibraryInfo, String)> {
    let mut info = make(root, name, "", "blue", true)?;
    info.writing = true;
    save(&info)?;
    let made = Store::open(&info.dir)?.create_piece("", language)?;
    Ok((info, made.id))
}

/// 建成文献库: the conversation becomes a library on the shelf under this name, topic and colour. Nothing
/// is copied or moved: its papers, conversations and manuscripts are the library's from now on.
pub fn promote(info: &mut LibraryInfo, name: &str, topic: &str, color: &str) -> Result<()> {
    check(name, topic, &info.criteria, color)?;
    let mut made = LibraryInfo { name: name.trim().into(), topic: topic.trim().into(), color: color.into(), draft: false, writing: false, glance: None, blank: false, ..info.clone() };
    made.dir = info.dir.clone();
    save(&made)?;
    *info = made;
    Ok(())
}

/// What a model is asked for a library's name and topic, from the conversation it grows out of (`said`: the
/// questions and answers as text, the latest kept when it is long).
pub fn proposal_prompt(said: &str) -> (String, String) {
    const MOST: usize = 12_000;
    let said = said.trim();
    let said = if said.len() > MOST { &said[said.floor_char_boundary(said.len() - MOST)..] } else { said };
    let system = "你帮用户给一个文献库起名字、写主题描述。文献库是从下面这段对话发展来的：用户和助手围绕一个研究想法或一份稿件聊过，找过文献。\n\
要求：\n\
1. name：文献库的名称，像一个研究主题，简短具体，不超过 20 个字，不加引号和书名号，用对话所用的语言。\n\
2. topic：主题描述，一两句话，说这个文献库收集什么、关注哪些问题，会作为以后向助手提问的背景。不超过 200 字。\n\
3. 只输出一个 JSON 对象，不要其他文字、不要代码块标记：{\"name\": \"…\", \"topic\": \"…\"}";
    (system.to_string(), format!("对话：\n{said}"))
}

/// The name and topic in a model's answer to `proposal_prompt`, made to fit what a library takes.
pub fn parse_proposal(reply: &str) -> Result<(String, String), String> {
    let wrong = "模型的回答不是要求的格式。";
    let (start, end) = reply.find('{').zip(reply.rfind('}')).filter(|(start, end)| start < end).ok_or(wrong)?;
    let value: serde_json::Value = serde_json::from_str(&reply[start..=end]).map_err(|_| wrong)?;
    let field = |key: &str| value[key].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(|c| matches!(c, '"' | '「' | '」' | '《' | '》')).to_string();
    let (name, topic) = (field("name"), field("topic"));
    if name.is_empty() { return Err(wrong.into()) }
    Ok((name.chars().take(60).collect(), topic.chars().take(2000).collect()))
}

/// Write `library.json`; the temporary file keeps a crash from leaving half of one.
pub fn save(info: &LibraryInfo) -> Result<()> {
    check(&info.name, &info.topic, &info.criteria, &info.color)?;
    let path = info.dir.join(INFO_FILE);
    let temporary = info.dir.join(format!("{INFO_FILE}.tmp"));
    std::fs::write(&temporary, serde_json::to_string_pretty(info)?).with_context(|| format!("无法写入 {}", temporary.display()))?;
    std::fs::rename(&temporary, &path).with_context(|| format!("无法写入 {}", path.display()))?;
    Ok(())
}

/// A library (or home-page conversation) waiting in `removed/` under the data folder.
#[derive(Clone, Debug, PartialEq)]
pub struct RemovedLibrary {
    pub info: LibraryInfo,
    /// Its folder name under `removed/` (e.g. `L-abc-1700000000000`).
    pub folder: String,
    /// When it was removed (milliseconds since the Unix epoch), read from the folder name when present.
    pub removed_at: Option<i64>,
}

/// Take a library off the home page. Its folder moves to `removed/` under
/// the data folder, papers and files intact, so it can be restored or deleted from 存储空间.
pub fn remove(root: &Path, info: &LibraryInfo) -> Result<PathBuf> {
    let removed = root.join("removed");
    std::fs::create_dir_all(&removed)?;
    let target = removed.join(format!("{}-{}", info.id, crate::time::now_millis()));
    std::fs::rename(&info.dir, &target).with_context(|| format!("无法移动 {}（是否有文件正被其他程序使用？）", info.dir.display()))?;
    Ok(target)
}

/// Every removed library under `root/removed/`, most recently removed first.
/// Entries without a readable `library.json` or symlinks are left alone.
pub fn list_removed(root: &Path) -> Vec<RemovedLibrary> {
    let mut found = vec![];
    let Ok(entries) = std::fs::read_dir(root.join("removed")) else { return found };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&dir) else { continue };
        if meta.file_type().is_symlink() || !meta.is_dir() { continue }
        let Ok(text) = std::fs::read_to_string(dir.join(INFO_FILE)) else { continue };
        let Ok(mut info) = serde_json::from_str::<LibraryInfo>(&text) else { continue };
        if info.id.is_empty() || info.name.is_empty() { continue }
        info.paper_count = Store::count_papers(&dir.join(DB_FILE));
        info.dir = dir;
        let folder = entry.file_name().to_string_lossy().to_string();
        let removed_at = folder.strip_prefix(&format!("{}-", info.id)).and_then(|tail| tail.parse::<i64>().ok()).filter(|&ms| ms > 0);
        found.push(RemovedLibrary { info, folder, removed_at });
    }
    found.sort_by(|a, b| b.removed_at.cmp(&a.removed_at).then_with(|| a.info.name.cmp(&b.info.name)));
    found
}

/// Resolve a single folder name under `root/removed/` and read its `library.json`,
/// refusing symlinks, path traversal and folders that are not libraries.
fn removed_entry(root: &Path, folder: &str) -> Result<(PathBuf, LibraryInfo)> {
    let mut components = Path::new(folder).components();
    if !matches!((components.next(), components.next()), (Some(std::path::Component::Normal(_)), None)) {
        bail!("无效的文件夹名称：{folder}");
    }
    let dir = root.join("removed").join(folder);
    let meta = std::fs::symlink_metadata(&dir).with_context(|| format!("找不到已移除的文献库 {}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        bail!("不是有效的文献库文件夹：{}", dir.display());
    }
    let text = std::fs::read_to_string(dir.join(INFO_FILE)).with_context(|| format!("无法读取 {}", dir.join(INFO_FILE).display()))?;
    let mut info: LibraryInfo = serde_json::from_str(&text).with_context(|| format!("无法解析 {}", dir.join(INFO_FILE).display()))?;
    if info.id.is_empty() || info.name.is_empty() {
        bail!("文献库信息不完整：{}", dir.display());
    }
    info.dir = dir.clone();
    Ok((dir, info))
}

/// Put a removed library back under `root`. If another library already holds its id or folder name,
/// a fresh id is assigned so nothing is overwritten.
pub fn restore(root: &Path, folder: &str) -> Result<LibraryInfo> {
    let (source, mut info) = removed_entry(root, folder)?;
    let clash = root.join(&info.id).exists() || list(root).iter().any(|existing| existing.id == info.id);
    if clash {
        info.id = new_id("L");
    }
    let target = root.join(&info.id);
    std::fs::rename(&source, &target).with_context(|| format!("无法恢复 {}（是否有文件正被其他程序使用？）", source.display()))?;
    info.dir = target;
    if clash { save(&info)? }
    info.paper_count = Store::count_papers(&info.dir.join(DB_FILE));
    let _ = std::fs::remove_dir(root.join("removed"));
    Ok(info)
}

/// Delete a removed library's folder from `root/removed/` permanently.
pub fn purge_removed(root: &Path, folder: &str) -> Result<LibraryInfo> {
    let (target, info) = removed_entry(root, folder)?;
    std::fs::remove_dir_all(&target).with_context(|| format!("无法彻底删除 {}（是否有文件正被其他程序使用？）", target.display()))?;
    let _ = std::fs::remove_dir(root.join("removed"));
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Paper;

    #[test]
    fn a_colour_of_ones_own() {
        assert_eq!(hex_color(" #12ab5f "), Some("#12AB5F".into()));
        assert_eq!(hex_color("12ab5f"), Some("#12AB5F".into()));
        assert_eq!(hex_color("#abc"), Some("#AABBCC".into()));
        for wrong in ["", "#", "#12345", "#1234567", "#12345g", "blue", "#+12345"] { assert_eq!(hex_color(wrong), None, "{wrong}") }
        assert_eq!(hex_value("#12AB5F"), Some(0x12AB5F));
        assert_eq!(hex_value("blue"), None);
        assert!(is_color("teal") && is_color("#12AB5F"));
        // Only the form it is kept in: a library's file never holds two spellings of one colour.
        assert!(!is_color("#12ab5f") && !is_color("12AB5F") && !is_color("pink"));
        let root = std::env::temp_dir().join(format!("wisp-libs-{}", new_id("T")));
        let made = create(&root, "自己的颜色", "", "#12AB5F").unwrap();
        assert_eq!(list(&root)[0].color, made.color);
        assert!(create(&root, "x", "", "#12ab5").is_err());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn libraries_are_independent() {
        let root = std::env::temp_dir().join(format!("wisp-libs-{}", new_id("T")));
        std::fs::create_dir_all(root.join("not-a-library")).unwrap();
        assert!(list(&root).is_empty());
        assert!(create(&root, " ", "", "blue").is_err());
        assert!(create(&root, "x", "", "pink").is_err());

        let roots = create(&root, "植物根单细胞", "根尖发育的单细胞转录组研究", "green").unwrap();
        let mut llm = create(&root, "LLM agents", "", "violet").unwrap();
        Store::open(&roots.dir).unwrap().add_paper(Paper { title: "Root atlas".into(), ..Default::default() }).unwrap();

        let listed = list(&root);
        assert_eq!(listed.len(), 2);
        let count = |name: &str| listed.iter().find(|l| l.name == name).unwrap().paper_count;
        assert_eq!((count("植物根单细胞"), count("LLM agents")), (1, 0));
        assert_eq!(Store::open(&llm.dir).unwrap().list_papers().unwrap().len(), 0);

        llm.name = "Agents".into();
        llm.opened_at = "9999".into();
        save(&llm).unwrap();
        assert_eq!(list(&root)[0].name, "Agents");

        let moved = remove(&root, &roots).unwrap();
        assert!(moved.join(DB_FILE).exists());
        assert_eq!(list(&root).len(), 1);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn the_shelf_by_groups() {
        let lib = |id: &str, made: &str| LibraryInfo { id: id.into(), name: id.into(), created_at: made.into(), ..Default::default() };
        let all = vec![lib("a", "1"), lib("b", "2"), lib("c", "3"), lib("d", "4"), LibraryInfo { draft: true, ..lib("talk", "5") }];
        let ids = |sections: &[Section]| sections.iter().map(|s| (s.group.map(|g| g.name.clone()), s.libraries.iter().map(|l| l.id.clone()).collect::<Vec<_>>().join(""))).collect::<Vec<_>>();
        let mut groups = vec![];
        let mut order: Vec<String> = vec![];
        // No group: one stretch, the shelf as it was.
        assert_eq!(ids(&sections(&shelf(&all, &order), &groups)), [(None, "abcd".to_string())]);
        let roots = add_group(&mut groups, "  根系   发育 ", &["b".to_string(), "d".to_string()]).unwrap();
        let cells = add_group(&mut groups, "单细胞", &[]).unwrap();
        assert_eq!(groups[0].name, "根系 发育");
        assert!(add_group(&mut groups, "", &[]).is_err() && add_group(&mut groups, "单细胞", &[]).is_err() && add_group(&mut groups, &"长".repeat(GROUP_NAME_CHARS + 1), &[]).is_err());
        // A group may keep its name, not take another's.
        assert!(rename_group(&mut groups, &cells, "单细胞").is_ok() && rename_group(&mut groups, &cells, "根系 发育").is_err());
        // Those in no group first, then the groups, an empty one too; a conversation is in none of them.
        assert_eq!(ids(&sections(&shelf(&all, &order), &groups)), [(None, "ac".to_string()), (Some("根系 发育".into()), "bd".into()), (Some("单细胞".into()), String::new())]);
        assert_eq!(group_of(&groups, "d").map(|g| g.id.as_str()), Some(roots.as_str()));
        // A library is in one group: put into another it leaves the first; into one that is not there, it stays.
        put_in_group(&mut groups, "d", Some(&cells));
        put_in_group(&mut groups, "b", Some("gone"));
        assert_eq!((groups[0].libraries.join(""), groups[1].libraries.join("")), ("b".to_string(), "d".to_string()));
        // Dropped onto a library of another group it joins that group, before the one it was dropped on.
        order = drop_onto(&all, &order, &mut groups, "a", "d");
        assert_eq!(ids(&sections(&shelf(&all, &order), &groups)), [(None, "c".to_string()), (Some("根系 发育".into()), "b".into()), (Some("单细胞".into()), "ad".into())]);
        // In the same group it takes the other's place; onto one in no group, it leaves its group.
        order = drop_onto(&all, &order, &mut groups, "a", "d");
        assert_eq!(ids(&sections(&shelf(&all, &order), &groups))[2].1, "da");
        order = drop_onto(&all, &order, &mut groups, "d", "c");
        assert_eq!(ids(&sections(&shelf(&all, &order), &groups)), [(None, "dc".to_string()), (Some("根系 发育".into()), "b".into()), (Some("单细胞".into()), "a".into())]);
        // The groups keep an order of their own; one taken apart leaves its libraries on the shelf.
        move_group(&mut groups, &cells, &roots);
        assert_eq!(groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["单细胞", "根系 发育"]);
        assert_eq!(disband_group(&mut groups, &cells).map(|g| g.libraries), Some(vec!["a".to_string()]));
        assert_eq!(ids(&sections(&shelf(&all, &order), &groups)), [(None, "dca".to_string()), (Some("根系 发育".into()), "b".into())]);
        // Written only when folded, and read without it.
        assert_eq!(serde_json::to_value(&groups[0]).unwrap(), serde_json::json!({"id": roots, "name": "根系 发育", "libraries": ["b"]}));
    }

    #[test]
    fn a_library_passed_over_is_not_there_for_the_tools() {
        use crate::tools;
        use serde_json::json;
        let root = std::env::temp_dir().join(format!("wisp-hidden-{}", new_id("T")));
        let [own, seen, hidden] = ["这里", "叶", "未发表"].map(|name| create(&root, name, "", "blue").unwrap());
        for info in [&seen, &hidden] { Store::open(&info.dir).unwrap().add_paper(Paper { title: "Auxin".into(), ..Default::default() }).unwrap(); }
        let store = Store::open(&own.dir).unwrap();
        without(std::slice::from_ref(&hidden.id), || {
            assert_eq!(list(&root).len(), 2);
            let found = tools::search_shelf(&root, &json!({"queries": ["auxin"]}), Some((&store, &own))).unwrap();
            assert_eq!((found["matched"].as_u64(), found["libraries"][0]["library"].as_str()), (Some(1), Some("叶")));
            // Asked for by its id it is not there, and a refusal names the others alone.
            let refused = tools::across(&root, &own, "list_papers", &json!({"library": hidden.id})).unwrap_err();
            assert!(refused.contains("「叶」") && !refused.contains("未发表"), "{refused}");
        });
        // Back once that is done, also when it was cut short.
        assert_eq!(list(&root).len(), 3);
        assert!(std::panic::catch_unwind(|| without(std::slice::from_ref(&hidden.id), || panic!("cut short"))).is_err());
        assert_eq!(list(&root).len(), 3);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_conversation_is_a_library_off_the_shelf_until_it_is_made_one() {
        let root = std::env::temp_dir().join(format!("wisp-drafts-{}", new_id("T")));
        std::fs::create_dir_all(&root).unwrap();
        let shelf = create(&root, "根", "", "green").unwrap();
        let mut draft = create_draft(&root, "  帮我调研一下拟南芥根毛发育中\n乙烯和生长素的相互作用，最近五年有什么进展  ").unwrap();
        assert!(draft.draft && draft.dir.join(DB_FILE).exists());
        assert_eq!(draft.name, "帮我调研一下拟南芥根毛发育中 乙烯和生长素的相…");
        assert_eq!(draft.name.chars().count(), DRAFT_TITLE_CHARS);
        // Listed with the rest, and told apart by those who list.
        assert_eq!(list(&root).len(), 2);
        assert_eq!(shelved(&root).iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), [shelf.id.as_str()]);
        // A library's file says nothing of drafts; a draft's says it is one, and reads back so.
        assert!(!std::fs::read_to_string(shelf.dir.join(INFO_FILE)).unwrap().contains("draft"));
        assert!(list(&root).iter().find(|l| l.id == draft.id).unwrap().draft);
        assert_eq!(create_draft(&root, "   ").unwrap().name, "新对话");
        assert_eq!(draft_title("short one"), "short one");

        Store::open(&draft.dir).unwrap().add_paper(Paper { title: "Ethylene and root hairs".into(), ..Default::default() }).unwrap();
        assert!(promote(&mut draft, " ", "", "blue").is_err() && draft.draft);
        promote(&mut draft, "根毛发育", "乙烯与生长素在根毛发育中的相互作用", "teal").unwrap();
        assert!(!draft.draft && draft.name == "根毛发育" && draft.color == "teal");
        let shelf_now = shelved(&root);
        let made = shelf_now.iter().find(|l| l.id == draft.id).unwrap();
        // The same folder, its papers with it.
        assert_eq!((made.dir.clone(), made.paper_count, made.topic.as_str()), (draft.dir.clone(), 1, "乙烯与生长素在根毛发育中的相互作用"));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn the_shelf_keeps_its_order() {
        let made = |id: &str, created: &str, opened: &str, draft: bool| LibraryInfo { id: id.into(), name: id.into(), created_at: created.into(), opened_at: opened.into(), draft, ..Default::default() };
        // As `list` gives them: the latest opened first.
        let all = [made("c", "3", "9", false), made("d", "4", "8", true), made("a", "1", "7", false), made("b", "2", "1", false)];
        let ids = |shelf: Vec<&LibraryInfo>| shelf.into_iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        // Never dragged: the order they were made, the conversation left out.
        assert_eq!(ids(shelf(&all, &[])), ["a", "b", "c"]);
        // Dragged: that order, and one made since (or not named) after it.
        assert_eq!(ids(shelf(&all, &["c".into(), "gone".into(), "a".into()])), ["c", "a", "b"]);
        // Dragging takes the place of the one let go on, either way.
        assert_eq!(reorder(&all, &[], "c", "a"), ["c", "a", "b"]);
        assert_eq!(reorder(&all, &[], "a", "c"), ["b", "c", "a"]);
        assert_eq!(reorder(&all, &[], "a", "b"), ["b", "a", "c"]);
        // Let go on itself or on something not there: the order as it stands.
        assert_eq!(reorder(&all, &["b".into()], "b", "b"), ["b", "a", "c"]);
        assert_eq!(reorder(&all, &[], "d", "a"), ["a", "b", "c"]);
    }

    #[test]
    fn a_name_and_topic_are_read_off_a_proposal() {
        let (system, message) = proposal_prompt(&format!("{}问：根毛", "旧".repeat(20_000)));
        assert!(system.contains("JSON") && message.ends_with("问：根毛") && message.len() < 13_000);
        assert_eq!(parse_proposal("好的：```json\n{\"name\": \"《根毛发育》\", \"topic\": \"乙烯与生长素\\n如何调控根毛。\"}\n```").unwrap(), ("根毛发育".to_string(), "乙烯与生长素 如何调控根毛。".to_string()));
        assert!(parse_proposal("{\"name\": \"\", \"topic\": \"x\"}").is_err());
        assert!(parse_proposal("根毛发育").is_err());
    }

    #[test]
    fn removed_libraries_can_be_listed_restored_and_purged() {
        let root = std::env::temp_dir().join(format!("wisp-removed-{}", new_id("T")));
        let first = create(&root, "第一库", "主题一", "green").unwrap();
        let second = create(&root, "第二库", "", "blue").unwrap();
        Store::open(&first.dir).unwrap().add_paper(Paper { title: "Alpha".into(), ..Default::default() }).unwrap();

        // Removing puts the folder in removed/ and list_removed picks it up with its paper count and timestamp.
        let moved_first = remove(&root, &first).unwrap();
        let folder_first = moved_first.file_name().unwrap().to_string_lossy().to_string();
        let moved_second = remove(&root, &second).unwrap();
        let folder_second = moved_second.file_name().unwrap().to_string_lossy().to_string();
        // A non-library directory in removed/ is ignored and cannot be restored or purged.
        std::fs::create_dir_all(root.join("removed").join("not-a-library")).unwrap();

        let removed = list_removed(&root);
        assert_eq!(removed.len(), 2);
        let entry = removed.iter().find(|r| r.folder == folder_first).unwrap();
        assert_eq!((entry.info.id.as_str(), entry.info.name.as_str(), entry.info.paper_count), (first.id.as_str(), "第一库", 1));
        assert!(entry.removed_at.is_some());

        // Path traversal and non-library folders are refused.
        assert!(restore(&root, "../escape").is_err());
        assert!(restore(&root, "not-a-library").is_err());
        assert!(purge_removed(&root, "../escape").is_err());
        assert!(purge_removed(&root, "not-a-library").is_err());

        // Restore moves the library back under root with its original id and papers intact.
        let restored = restore(&root, &folder_first).unwrap();
        assert_eq!((restored.id.as_str(), restored.name.as_str(), restored.paper_count), (first.id.as_str(), "第一库", 1));
        assert_eq!(restored.dir, root.join(&first.id));
        assert_eq!(list(&root).len(), 1);
        assert_eq!(list_removed(&root).len(), 1);

        // If a folder with the same id already exists under root, restore assigns a fresh id without overwriting.
        let clash_dir = root.join(&second.id);
        std::fs::create_dir_all(&clash_dir).unwrap();
        let restored_second = restore(&root, &folder_second).unwrap();
        assert_ne!(restored_second.id, second.id);
        assert_eq!(restored_second.name, "第二库");
        assert!(clash_dir.exists() && restored_second.dir.exists());

        // Remove again and purge permanently.
        let moved_again = remove(&root, &restored_second).unwrap();
        let folder_again = moved_again.file_name().unwrap().to_string_lossy().to_string();
        let purged = purge_removed(&root, &folder_again).unwrap();
        assert_eq!(purged.name, "第二库");
        assert!(!moved_again.exists());
        assert!(list_removed(&root).is_empty());

        std::fs::remove_dir_all(root).ok();
    }
}
