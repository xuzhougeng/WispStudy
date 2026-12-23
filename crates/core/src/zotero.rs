//! Read a local Zotero library without modifying its database or attachments.
//! Field names are looked up in Zotero's schema, never assumed to have fixed IDs.

use crate::model::{Paper, clean_strings, normalize_doi, normalize_pmid, strip_markup};
use crate::store::Store;
use crate::structure::is_cjk;
use anyhow::{Result, anyhow, bail};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};

pub mod marks;
pub mod since;

/// An item as every copy of its Zotero library knows it: `itemID` is the database's own, the key is not.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Item {
    /// `user`, or `group/` and the group's id at zotero.org.
    pub library: String,
    pub key: String,
}

/// A file of an item to be read here, a PDF or an EPUB: the attachment's key in Zotero, and the file, or why there is none to copy.
#[derive(Clone, Debug)]
pub struct Pdf {
    pub key: String,
    pub file: Result<PathBuf, String>,
    /// What was written on it in Zotero's own reader.
    pub marks: Vec<marks::Drawn>,
}

#[derive(Clone)]
pub struct Entry {
    /// Whose record it is in Zotero; empty for a file that came another way.
    pub item: Item,
    pub paper: Paper,
    pub pdfs: Vec<Pdf>,
}

/// What an import was asked for: a library (`Item::library`), one collection of it by its key, or with neither every library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub library: String,
    pub collection: String,
    /// As the person knows it: the library's name or the collection's path.
    pub name: String,
}

#[derive(Default)]
pub struct Import {
    pub entries: Vec<Entry>,
    pub other_attachments: usize,
    /// The database read, what was asked of it, and every item it holds: how a library remembers where its papers are from (`since`).
    pub path: PathBuf,
    pub scopes: Vec<Scope>,
    pub items: HashSet<Item>,
}

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub title: String,
    pub paper_id: Option<String>,
    pub added: bool,
    pub in_trash: bool,
    pub files_added: usize,
    pub files_existing: usize,
    /// The annotations that became marks here (`marks`), those written into the PDFs themselves among them.
    #[serde(skip_serializing_if = "none")]
    pub marks_added: usize,
    pub file_ids: Vec<String>,
    /// Which attachment (its key in Zotero) became which file here.
    #[serde(skip)]
    pub came: Vec<(String, String)>,
    /// Of a paper already here, the fields brought up to what Zotero has now, the tags and the PDFs among them (`since::update`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub updated: Vec<String>,
    pub problems: Vec<String>,
}

fn none(count: &usize) -> bool { *count == 0 }

/// One library of a Zotero database that can be imported: 我的文库 or a group.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    /// Zotero's `libraryID`, what `read` takes.
    pub id: i64,
    /// `user` or `group`.
    pub kind: String,
    /// The group's name; `MY_LIBRARY` for the person's own.
    pub name: String,
    /// The group's id at zotero.org, for a group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<i64>,
    /// How many items `read` takes from it.
    pub items: usize,
}

impl Library {
    pub fn is_user(&self) -> bool { self.kind == "user" }
}

/// One collection (分类) of a library, what `read` can be narrowed to.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    /// Zotero's `collectionID`, what `read` takes.
    pub id: i64,
    /// The `Library::id` it belongs to.
    pub library: i64,
    pub name: String,
    /// The collection it is in; `None` at the top of its library.
    pub parent: Option<i64>,
    /// The names from the top down, `植物/根`, as an imported paper's tag `Zotero/植物/根` says it.
    pub path: String,
    /// 0 for a collection at the top of its library.
    pub depth: usize,
    /// How many items `read` takes from it and its subcollections.
    pub items: usize,
    /// Those items (`itemID`, sorted), so that a choice of several can be counted without counting one twice.
    #[serde(skip)]
    pub members: Vec<i64>,
}

/// How many items a choice of collections takes, each once.
pub fn count_items<'a>(chosen: impl IntoIterator<Item = &'a Collection>) -> usize {
    chosen.into_iter().flat_map(|c| c.members.iter()).collect::<HashSet<_>>().len()
}

/// Whether a collection is under one of those picked (not itself one of them): it is taken in with that one.
pub fn under_picked(collections: &[Collection], picked: &[i64], id: i64) -> bool {
    let parent = |id: i64| collections.iter().find(|c| c.id == id).and_then(|c| c.parent);
    let mut next = parent(id);
    for _ in 0..collections.len() {
        let Some(up) = next else { return false };
        if picked.contains(&up) { return true }
        next = parent(up);
    }
    false
}

/// What Zotero calls the person's own library, as the tools say it.
pub const MY_LIBRARY: &str = "我的文库";

/// The items `read` takes: of the person's own library and the groups, no notes, attachments,
/// annotations or what is in Zotero's trash. `?1` is one `libraryID`, or NULL for all of them.
const ITEMS: &str = "FROM items i JOIN itemTypes t USING(itemTypeID) JOIN libraries l USING(libraryID) WHERE l.type IN ('user', 'group') AND t.typeName NOT IN ('attachment', 'note', 'annotation') AND NOT EXISTS (SELECT 1 FROM deletedItems d WHERE d.itemID = i.itemID) AND (?1 IS NULL OR i.libraryID = ?1)";

/// Read from a copy, as every reader here does (`since::copied`), so a Zotero that is running is no obstacle.
/// `library` is one `Library::id`; `None` reads every library.
/// `collections` (`Collection::id`) narrows it to the items in them or their subcollections; empty is the whole library.
pub fn read(path: &Path, library: Option<i64>, collections: &[i64]) -> Result<Import> {
    explained(path, |db| {
        let tree = Tree::read(db)?;
        let wanted = (!collections.is_empty()).then(|| tree.items(collections));
        let mut imported = read_items(db, &tree, folder(path), library, wanted.as_ref())?;
        imported.path = path.to_path_buf();
        imported.scopes = scopes(db, &tree, library, collections)?;
        imported.items = every_item(db)?;
        Ok(imported)
    })
}

/// The data folder a database is in, where `storage` lies beside it.
fn folder(path: &Path) -> &Path { path.parent().unwrap_or_else(|| Path::new(".")) }

/// A library's `libraryID` with what it is called wherever its database is (`Item::library`) and what the person calls it.
fn owners(db: &Connection) -> Result<BTreeMap<i64, (String, String)>> {
    Ok(list_libraries(db)?.into_iter().map(|library| {
        let owner = if library.is_user() { "user".to_string() } else { format!("group/{}", library.group_id.unwrap_or(library.id)) };
        (library.id, (owner, library.name))
    }).collect())
}

fn scopes(db: &Connection, tree: &Tree, library: Option<i64>, collections: &[i64]) -> Result<Vec<Scope>> {
    let owners = owners(db)?;
    if collections.is_empty() {
        return Ok(vec![library.and_then(|id| owners.get(&id)).map_or_else(Scope::default, |(owner, name)| Scope { library: owner.clone(), name: name.clone(), ..Default::default() })])
    }
    Ok(collections.iter().filter_map(|id| {
        let node = tree.nodes.get(id)?;
        Some(Scope { library: owners.get(&node.library)?.0.clone(), collection: node.key.clone(), name: tree.path(*id)? })
    }).collect())
}

/// Every item `read` would take from the whole database.
fn every_item(db: &Connection) -> Result<HashSet<Item>> {
    let owners = owners(db)?;
    let mut keys = db.prepare(&format!("SELECT i.libraryID, i.key {ITEMS}"))?;
    let keys = keys.query_map([None::<i64>], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(keys.into_iter().filter_map(|(library, key)| Some(Item { library: owners.get(&library)?.0.clone(), key })).collect())
}

/// The collections of every library `libraries` lists, a library's after one another as Zotero shows
/// them: each followed by its subcollections, names in alphabetical order. Collections in Zotero's trash are left out.
pub fn collections(path: &Path) -> Result<Vec<Collection>> {
    explained(path, |db| {
        let tree = Tree::read(db)?;
        Ok(list_libraries(db)?.iter().flat_map(|library| tree.listed(library.id)).collect())
    })
}

/// The collections a caller named, each by its `id`, its path (`植物/根`) or its name when only one has it.
/// A name that fits none, or several, is refused with the collections there are.
pub fn choose_collections(collections: &[Collection], wanted: &[String]) -> Result<Vec<i64>> {
    let path_key = |path: &str| path.split('/').map(|part| part.trim().to_lowercase()).collect::<Vec<_>>().join("/");
    let listed = || {
        let mut names = collections.iter().take(40).map(|c| format!("{}（id {}，{} 条）", c.path, c.id, c.items)).collect::<Vec<_>>();
        if collections.len() > 40 { names.push(format!("等 {} 个", collections.len())) }
        if names.is_empty() { "没有分类".to_string() } else { names.join("、") }
    };
    let mut chosen = vec![];
    for wanted in wanted.iter().map(|w| w.trim().trim_matches('/')).filter(|w| !w.is_empty()) {
        let number = wanted.parse::<i64>().ok().filter(|n| collections.iter().any(|c| c.id == *n));
        let found: Vec<&Collection> = match number {
            Some(n) => collections.iter().filter(|c| c.id == n).collect(),
            None => {
                let by_path: Vec<_> = collections.iter().filter(|c| path_key(&c.path) == path_key(wanted)).collect();
                if by_path.is_empty() { collections.iter().filter(|c| c.name.trim().to_lowercase() == wanted.to_lowercase()).collect() } else { by_path }
            }
        };
        match found.as_slice() {
            [one] => if !chosen.contains(&one.id) { chosen.push(one.id) },
            [] => bail!("没有名为「{wanted}」的 Zotero 分类。可选的分类：{}。", listed()),
            several => bail!("有不止一个分类叫「{wanted}」，请用路径或 id 指定：{}。", several.iter().map(|c| format!("{}（id {}）", c.path, c.id)).collect::<Vec<_>>().join("、")),
        }
    }
    Ok(chosen)
}

/// The libraries `read` can import, the person's own first, then the groups by name.
pub fn libraries(path: &Path) -> Result<Vec<Library>> {
    explained(path, list_libraries)
}

/// The library a caller named: its `id`, a group's id at zotero.org, a group's name, or
/// 我的文库 (also `user`, `My Library`). Empty, 全部 or `all` is every library. A name that
/// fits none, or two groups, is refused with the libraries there are.
pub fn choose(libraries: &[Library], wanted: &str) -> Result<Option<i64>> {
    let wanted = wanted.trim();
    if wanted.is_empty() || wanted == "全部" || wanted.eq_ignore_ascii_case("all") { return Ok(None) }
    let own = [MY_LIBRARY, "user", "my library"].iter().any(|name| wanted.eq_ignore_ascii_case(name));
    let number = wanted.parse::<i64>().ok();
    let fits = |l: &&Library| {
        if own { return l.is_user() }
        match number {
            Some(n) if libraries.iter().any(|l| l.id == n) => l.id == n,
            Some(n) => l.group_id == Some(n),
            None => l.name.trim().to_lowercase() == wanted.to_lowercase(),
        }
    };
    let found: Vec<&Library> = libraries.iter().filter(fits).collect();
    let listed = libraries.iter().map(|l| format!("{}（id {}，{} 条）", l.name, l.id, l.items)).collect::<Vec<_>>().join("、");
    match found.as_slice() {
        [one] => Ok(Some(one.id)),
        [] => bail!("这个 Zotero 数据库里没有「{wanted}」。其中的文献库：{listed}；不指定时导入全部。"),
        _ => bail!("有不止一个名为「{wanted}」的群组，请用 id 指定：{listed}。"),
    }
}

/// What `read` makes of a copy of the database, and in words for the person what stood in the way of one.
fn explained<T>(path: &Path, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    let (copy, _) = since::copied(path).map_err(|why| match why {
        since::Why::Missing => anyhow!("找不到 Zotero 数据库：{}", path.display()),
        since::Why::Busy => anyhow!("Zotero 正在写入数据库。等它同步完，再导入同一个 zotero.sqlite。"),
        since::Why::Held => anyhow!("Zotero 数据库正在被占用。请在 Zotero 中选择「退出」，等待 Zotero 后台进程结束，再重新导入同一个 zotero.sqlite；仅关闭窗口可能仍在后台运行。"),
        since::Why::Unreadable(error) => anyhow!("读不了 {}：{error}", path.display()),
    })?;
    read(copy.db()).map_err(|error| error.context("无法读取 Zotero 数据库，请选择 Zotero 数据目录中的 zotero.sqlite（不是导出文件或 Wisp Study 数据库）"))
}

/// Where Zotero keeps its database unless the person moved it.
pub fn default_database() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join("Zotero").join("zotero.sqlite")).filter(|path| path.is_file())
}

/// The folder the paths `attachments:…` of linked files start at (链接附件基础目录): a setting of Zotero's, which it keeps
/// not in the database but in the profile that uses this data folder.
fn base_folder(root: &Path) -> Option<PathBuf> {
    let home = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let profiles = if cfg!(windows) { home("APPDATA")?.join("Zotero/Zotero/Profiles") }
        else if cfg!(target_os = "macos") { home("HOME")?.join("Library/Application Support/Zotero/Profiles") }
        else { home("HOME")?.join(".zotero/zotero") };
    base_among(&profiles, root, default_database().as_deref().map(folder))
}

/// `usual`: the data folder of a profile that names none.
fn base_among(profiles: &Path, root: &Path, usual: Option<&Path>) -> Option<PathBuf> {
    let same = |a: &Path, b: &Path| a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    std::fs::read_dir(profiles).ok()?.flatten().find_map(|profile| {
        let written = std::fs::read_to_string(profile.path().join("prefs.js")).ok()?;
        let said = |name: &str| written.lines().find_map(|line| {
            let pair = line.trim().strip_prefix("user_pref(")?.strip_suffix(");")?;
            let (key, value) = serde_json::from_str::<(String, serde_json::Value)>(&format!("[{pair}]")).ok()?;
            (key.strip_prefix("extensions.zotero.") == Some(name)).then_some(value)
        });
        let of = said("dataDir").filter(|_| said("useDataDir") != Some(false.into())).and_then(|dir| Some(PathBuf::from(dir.as_str()?))).or_else(|| usual.map(Path::to_path_buf))?;
        let base = PathBuf::from(said("baseAttachmentPath")?.as_str()?);
        (same(&of, root) && base.is_absolute()).then_some(base)
    })
}

fn list_libraries(db: &Connection) -> Result<Vec<Library>> {
    let mut rows = db.prepare("SELECT l.libraryID, l.type, g.groupID, g.name FROM libraries l LEFT JOIN groups g USING(libraryID) WHERE l.type IN ('user', 'group') ORDER BY l.type != 'user', g.name COLLATE NOCASE, l.libraryID")?;
    let rows = rows.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<String>>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut count = db.prepare(&format!("SELECT count(*) {ITEMS}"))?;
    rows.into_iter().map(|(id, kind, group_id, name)| {
        let items = count.query_row([id], |r| r.get::<_, i64>(0))? as usize;
        let name = if kind == "user" { MY_LIBRARY.to_string() } else { name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("群组 {}", group_id.unwrap_or(id))) };
        Ok(Library { id, kind, name, group_id, items })
    }).collect()
}

/// The collections not in Zotero's trash, with the items `read` would take from each.
struct Tree {
    nodes: BTreeMap<i64, Node>,
    /// A collection's own items (`itemID`), not its subcollections'.
    own: BTreeMap<i64, Vec<i64>>,
    /// The collections under each (`None`: at the top), by library, names in alphabetical order.
    kids: BTreeMap<(i64, Option<i64>), Vec<i64>>,
}

struct Node { name: String, parent: Option<i64>, library: i64, key: String }

impl Tree {
    fn read(db: &Connection) -> Result<Self> {
        // Zotero 7 keeps a collection in the trash in `deletedCollections`; Zotero 6 has no such table.
        let trash: bool = db.query_row("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'deletedCollections'", [], |r| r.get(0))?;
        let live = if trash { " WHERE NOT EXISTS (SELECT 1 FROM deletedCollections d WHERE d.collectionID = c.collectionID)" } else { "" };
        let mut nodes = db.prepare(&format!("SELECT c.collectionID, c.collectionName, c.parentCollectionID, c.libraryID, c.key FROM collections c{live}"))?;
        let nodes = nodes.query_map([], |r| Ok((r.get::<_, i64>(0)?, Node { name: r.get::<_, Option<String>>(1)?.unwrap_or_default(), parent: r.get(2)?, library: r.get(3)?, key: r.get(4)? })))?.collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        let mut own = db.prepare(&format!("SELECT ci.collectionID, ci.itemID FROM collectionItems ci WHERE ci.itemID IN (SELECT i.itemID {ITEMS}) ORDER BY ci.itemID"))?;
        let mut kids: BTreeMap<(i64, Option<i64>), Vec<i64>> = BTreeMap::new();
        for (id, node) in &nodes { kids.entry((node.library, node.parent)).or_default().push(*id) }
        for children in kids.values_mut() { children.sort_by_cached_key(|id| (nodes[id].name.to_lowercase(), *id)) }
        let mut tree = Tree { nodes, own: BTreeMap::new(), kids };
        for pair in own.query_map([None::<i64>], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (collection, item) = pair?;
            tree.own.entry(collection).or_default().push(item);
        }
        Ok(tree)
    }

    /// The names from the top down; `None` for one whose parent is gone or that is its own ancestor.
    fn path(&self, id: i64) -> Option<String> {
        let mut parts = vec![];
        let mut seen = HashSet::new();
        let mut next = Some(id);
        while let Some(id) = next {
            if !seen.insert(id) { return None }
            let node = self.nodes.get(&id)?;
            parts.push(node.name.as_str());
            next = node.parent;
        }
        parts.reverse();
        Some(parts.join("/"))
    }

    fn children(&self, id: Option<i64>, library: i64) -> &[i64] {
        self.kids.get(&(library, id)).map_or(&[], Vec::as_slice)
    }

    /// The collection and every one under it, each once, in Zotero's order.
    fn under(&self, id: i64) -> Vec<i64> {
        let Some(library) = self.nodes.get(&id).map(|n| n.library) else { return vec![] };
        let (mut found, mut seen, mut next) = (vec![], HashSet::new(), vec![id]);
        while let Some(id) = next.pop() {
            if !seen.insert(id) { continue }
            found.push(id);
            next.extend(self.children(Some(id), library).iter().rev());
        }
        found
    }

    fn items(&self, ids: &[i64]) -> BTreeSet<i64> {
        ids.iter().flat_map(|&id| self.under(id)).flat_map(|id| self.own.get(&id).into_iter().flatten().copied()).collect()
    }

    /// A library's collections as `collections` lists them. One whose parent is gone, or in the trash, is not shown.
    fn listed(&self, library: i64) -> Vec<Collection> {
        self.children(None, library).iter().flat_map(|&top| self.under(top)).filter_map(|id| {
            let path = self.path(id)?;
            let members: Vec<i64> = self.items(&[id]).into_iter().collect();
            Some(Collection { id, library, name: self.nodes[&id].name.clone(), parent: self.nodes[&id].parent, depth: path.matches('/').count(), path, items: members.len(), members })
        }).collect()
    }
}

/// `only`: these items (`itemID`) of the library, or all of them.
fn read_items(db: &Connection, tree: &Tree, root: &Path, library: Option<i64>, only: Option<&BTreeSet<i64>>) -> Result<Import> {
    let owners = owners(db)?;
    let mut items = db.prepare(&format!("SELECT i.itemID, t.typeName, i.libraryID, i.key {ITEMS} ORDER BY i.itemID"))?;
    let mut items = items.query_map([library], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if let Some(only) = only { items.retain(|(id, ..)| only.contains(id)) }
    let mut fields = db.prepare("SELECT f.fieldName, CAST(v.value AS TEXT) FROM itemData d JOIN fieldsCombined f USING(fieldID) JOIN itemDataValues v USING(valueID) WHERE d.itemID = ?1")?;
    let mut creators = db.prepare("SELECT c.firstName, c.lastName, c.fieldMode FROM itemCreators ic JOIN creators c USING(creatorID) JOIN creatorTypes ct USING(creatorTypeID) WHERE ic.itemID = ?1 AND ct.creatorType = 'author' ORDER BY ic.orderIndex")?;
    let mut tags = db.prepare("SELECT t.name FROM itemTags it JOIN tags t USING(tagID) WHERE it.itemID = ?1 ORDER BY t.name")?;
    let mut notes = db.prepare("SELECT n.note FROM itemNotes n WHERE n.parentItemID = ?1 AND NOT EXISTS (SELECT 1 FROM deletedItems d WHERE d.itemID = n.itemID) ORDER BY n.itemID")?;
    let mut attachments = db.prepare("SELECT i.key, a.path, a.contentType, a.linkMode, a.itemID FROM itemAttachments a JOIN items i USING(itemID) WHERE a.parentItemID = ?1 AND NOT EXISTS (SELECT 1 FROM deletedItems d WHERE d.itemID = a.itemID) ORDER BY a.itemID")?;
    let mut memberships = db.prepare("SELECT collectionID FROM collectionItems WHERE itemID = ?1 ORDER BY collectionID")?;
    let base = base_folder(root);
    let mut drawn = marks::read(db)?;
    let mut imported = Import::default();
    for (id, kind, library, key) in items {
        let values = fields.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        let get = |key: &str| values.get(key).cloned().unwrap_or_default();
        let authors = creators.query_map([id], |r| {
            let first = r.get::<_, Option<String>>(0)?.unwrap_or_default();
            let last = r.get::<_, Option<String>>(1)?.unwrap_or_default();
            Ok(if r.get::<_, i64>(2)? == 1 { last } else { full_name(first.trim(), last.trim()) })
        })?.collect::<rusqlite::Result<Vec<_>>>()?.join("; ");
        let mut paper_tags = tags.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for collection in memberships.query_map([id], |r| r.get::<_, i64>(0))? {
            if let Some(path) = tree.path(collection?) { paper_tags.push(format!("Zotero/{path}")) }
        }
        let mut paper_notes = notes.query_map([id], |r| r.get::<_, Option<String>>(0))?.collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter().flatten().map(|note| note_text(&note)).filter(|note| !note.is_empty()).collect::<Vec<_>>();
        let extra = get("extra");
        let said = own_extra(&extra);
        if !said.is_empty() { paper_notes.push(format!("Zotero Extra：\n{said}")) }
        let extra_field = |key: &str| extra.lines().find_map(|line| line.split_once(':').filter(|(name, _)| name.trim().eq_ignore_ascii_case(key)).map(|(_, value)| value.trim().to_string())).unwrap_or_default();
        let doi = get("DOI");
        let date = get("date");
        // The first four digits that are a year a paper can have: Zotero writes a date it could not read as `0000-00-00 in press`.
        let year = date.split(|c: char| !c.is_ascii_digit()).filter(|word| word.len() == 4).filter_map(|word| word.parse::<i32>().ok()).find(|year| (1800..=2200).contains(year));
        let paper = Paper {
            title: strip_markup(&get("title")), authors, year,
            doi: normalize_doi(&if doi.is_empty() { extra_field("DOI") } else { doi }),
            pmid: normalize_pmid(&extra_field("PMID")),
            journal: [get("publicationTitle"), get("bookTitle"), get("proceedingsTitle"), get("conferenceName"), get("repository"), get("university"), get("institution"), get("publisher")].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
            volume: get("volume"), issue: get("issue"), pages: crate::model::clean_pages(&get("pages")),
            publication_status: match kind.as_str() { "preprint" => "preprint", "journalArticle" | "conferencePaper" | "book" | "bookSection" => "published", _ => "unknown" }.into(),
            url: get("url"), abstract_text: strip_markup(&get("abstractNote")),
            tags: clean_strings(paper_tags), notes: paper_notes.join("\n\n"), source: "Zotero 本地导入".into(),
            ..Default::default()
        };
        let mut pdfs = vec![];
        for file in attachments.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, Option<String>>(2)?.unwrap_or_default(), r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))? {
            let (key, path, mime, mode, id) = file?;
            let is = |kind: &str, tail: &str| mime.eq_ignore_ascii_case(kind) || path.to_lowercase().ends_with(tail);
            if is("application/pdf", ".pdf") || is("application/epub+zip", ".epub") {
                pdfs.push(Pdf { file: attachment_path(root, base.as_deref(), &key, &path, mode), key, marks: drawn.remove(&id).unwrap_or_default() });
            } else { imported.other_attachments += 1 }
        }
        // The first becomes the full text: a PDF before an EPUB of the same.
        pdfs.sort_by_key(|pdf: &Pdf| pdf.file.as_ref().is_ok_and(|file| crate::epub::is_epub(file)));
        let item = Item { library: owners.get(&library).map(|(owner, _)| owner.clone()).unwrap_or_default(), key };
        imported.entries.push(Entry { item, paper, pdfs });
    }
    Ok(imported)
}

/// A person's name in one line, as it is said: a Chinese, Japanese or Korean one has its family name first and no space.
fn full_name(first: &str, last: &str) -> String {
    let ours = |name: &str| !name.is_empty() && name.chars().all(is_cjk);
    if ours(first) && ours(last) { format!("{last}{first}") } else { format!("{first} {last}").trim().to_string() }
}

/// What Zotero and its translators write into Extra for want of a field, one to a line: `PMID: 123` stands in every
/// record taken from PubMed. None of it is a note of the person's.
const EXTRA: [&str; 26] = ["pmid", "pmcid", "doi", "isbn", "issn", "arxiv", "oclc", "lccn", "citation key", "publisher", "publisher-place", "place", "section", "number", "edition", "type", "genre", "medium", "original-date", "page version id", "ads bibcode", "google-books-id", "container-title", "event-place", "issued", "_eprint"];

/// The lines of Extra a person may have written.
fn own_extra(extra: &str) -> String {
    let filled = |line: &str| line.split_once(':').is_some_and(|(name, _)| {
        let name = name.trim().to_lowercase();
        name.starts_with("tex.") || EXTRA.contains(&name.as_str())
    });
    extra.lines().filter(|line| !filled(line)).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// A note of Zotero's (HTML) as plain text, its paragraphs an empty line apart and each item of a list on a line of its own.
fn note_text(html: &str) -> String {
    let mut lines: Vec<String> = vec![];
    let (mut line, mut item, mut depth) = (String::new(), false, 0usize);
    // Ends the line under way; `apart`: with an empty line after it.
    let mut end = |line: &mut String, item: &mut bool, apart: bool| {
        let text = strip_markup(line);
        line.clear();
        if !text.is_empty() { lines.push(if std::mem::take(item) { format!("- {text}") } else { text }) }
        if apart && lines.last().is_some_and(|last| !last.is_empty()) { lines.push(String::new()) }
    };
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        line.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(close) = after.find('>') else { line.push_str(&rest[at..]); rest = ""; break };
        let closing = after.starts_with('/');
        let name = after[..close].trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
        match name.as_str() {
            "ul" | "ol" => {
                end(&mut line, &mut item, false);
                depth = if closing { depth.saturating_sub(1) } else { depth + 1 };
                if closing && depth == 0 { end(&mut line, &mut item, true) }
            }
            "li" => { end(&mut line, &mut item, false); item = !closing }
            "br" | "tr" => end(&mut line, &mut item, false),
            "p" | "div" | "blockquote" | "pre" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => end(&mut line, &mut item, depth == 0),
            _ => line.push_str(&rest[at..at + close + 2]),
        }
        rest = &after[close + 1..];
    }
    line.push_str(rest);
    end(&mut line, &mut item, false);
    lines.join("\n").trim().to_string()
}

fn attachment_path(root: &Path, base: Option<&Path>, key: &str, value: &str, mode: i64) -> Result<PathBuf, String> {
    let path = if let Some(name) = value.strip_prefix("storage:") {
        let relative = Path::new(name);
        if key.is_empty() || !key.bytes().all(|c| c.is_ascii_alphanumeric()) || name.is_empty() || name.contains(['\\', ':']) || relative.components().any(|part| !matches!(part, Component::Normal(_))) {
            return Err(format!("附件路径无效：{value}"));
        }
        let base = root.join("storage").join(key);
        let path = base.join(relative);
        // Also reject symlinks leading outside the selected Zotero storage.
        if let (Ok(storage), Ok(file)) = (root.join("storage").canonicalize(), path.canonicalize()) && !file.starts_with(storage) {
            return Err(format!("附件路径超出 Zotero storage 目录：{value}"));
        }
        path
    } else if let Some(name) = value.strip_prefix("attachments:") {
        let relative = Path::new(name);
        if name.is_empty() || relative.components().any(|part| !matches!(part, Component::Normal(_))) { return Err(format!("附件路径无效：{value}")) }
        match base {
            Some(base) => base.join(relative),
            None => return Err(format!("没有找到 Zotero 设置里的链接附件基础目录，请在 Zotero 中改用绝对路径或在 Wisp Study 中手动添加：{value}")),
        }
    } else if mode == 2 && Path::new(value).is_absolute() {
        PathBuf::from(value)
    } else {
        return Err(format!("附件没有可用的本地路径，请先在 Zotero 中下载：{value}"));
    };
    if !path.is_file() { return Err(format!("找不到文件，请先在 Zotero 中下载或修复路径：{}", path.display())) }
    Ok(path)
}

/// One record at a time: a bad item or a missing PDF does not discard the rest.
/// Existing papers keep their metadata; missing PDFs can still be filled in.
pub fn import_entry(store: &mut Store, entry: Entry) -> Row {
    let mut row = import_paper(store, entry.paper);
    if let Some(id) = row.paper_id.clone() && let Err(err) = attach(store, &id, entry.pdfs, &mut row, None) { row.problems.push(format!("{err:#}")) }
    row
}

/// The record alone, without its files.
fn import_paper(store: &mut Store, paper: Paper) -> Row {
    let mut row = Row { title: paper.title.clone(), ..Default::default() };
    match store.import_papers(vec![paper]) {
        Ok(mut result) => if let Some(paper) = result.added.pop() {
            row.added = true;
            row.paper_id = Some(paper.id);
        } else if let Some(skipped) = result.skipped.pop() {
            if skipped.in_trash { row.in_trash = true } else { row.paper_id = Some(skipped.existing_id) }
        } else { row.problems.push("没有返回文献导入结果".into()) },
        Err(err) => row.problems.push(format!("{err:#}")),
    }
    row
}

/// Files copied to a paper: the first is its full text when it has none. What became of each goes into the row.
/// `keep`, of an import from Zotero: what was seen of the item before, and the import the marks go again with (empty:
/// none, or the paper does). A PDF is then copied clean, and what was written on it goes on the copy as marks (`marks`).
fn attach(store: &mut Store, id: &str, pdfs: Vec<Pdf>, row: &mut Row, mut keep: Option<(&mut since::Seen, &str)>) -> Result<()> {
    let files = store.paper_files(id)?;
    let mut known: HashSet<String> = files.iter().map(|f| f.id.clone()).collect();
    let mut fulltext = files.iter().any(|f| f.kind == "fulltext");
    for pdf in pdfs {
        let kind = if fulltext { "supplement" } else { "fulltext" };
        let saved = pdf.file.clone().map_err(anyhow::Error::msg).and_then(|path| match keep {
            Some(_) => marks::copy(store, id, &path, kind),
            None => Ok((store.import_file(id, &path, kind)?, vec![])),
        });
        match saved {
            Ok((file, embedded)) => {
                if let Some((seen, batch)) = &mut keep {
                    if !known.contains(&file.id) { marks::forget_lost(&pdf, seen, &known) }
                    match marks::put(store, id, &file, &pdf, embedded, seen, batch) {
                        Ok(count) => row.marks_added += count,
                        Err(err) => row.problems.push(format!("PDF 里的批注没有带过来：{err:#}")),
                    }
                }
                fulltext |= file.kind == "fulltext";
                row.came.push((pdf.key, file.id.clone()));
                row.file_ids.push(file.id.clone());
                if known.insert(file.id) { row.files_added += 1 } else { row.files_existing += 1 }
            }
            Err(err) => row.problems.push(format!("{err:#}")),
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::new_id;

    pub(crate) struct Fixture { pub root: PathBuf, pub db: Connection }

    impl Fixture {
        pub(crate) fn new() -> Self {
            let root = std::env::temp_dir().join(new_id("wisp-zotero-test"));
            std::fs::create_dir_all(root.join("storage/PDFKEY01")).unwrap();
            std::fs::write(root.join("storage/PDFKEY01/研究.pdf"), b"%PDF-1.4 fixture attachment").unwrap();
            let db = Connection::open(root.join("zotero.sqlite")).unwrap();
            // Minimal Zotero 6/7 schema, with deliberately nonstandard field IDs.
            db.execute_batch("
                CREATE TABLE libraries(libraryID INTEGER PRIMARY KEY, type TEXT);
                CREATE TABLE itemTypes(itemTypeID INTEGER PRIMARY KEY, typeName TEXT);
                CREATE TABLE items(itemID INTEGER PRIMARY KEY, itemTypeID INT, libraryID INT, key TEXT);
                CREATE TABLE fieldsCombined(fieldID INTEGER PRIMARY KEY, fieldName TEXT);
                CREATE TABLE itemDataValues(valueID INTEGER PRIMARY KEY, value TEXT);
                CREATE TABLE itemData(itemID INT, fieldID INT, valueID INT);
                CREATE TABLE creatorTypes(creatorTypeID INTEGER PRIMARY KEY, creatorType TEXT);
                CREATE TABLE creators(creatorID INTEGER PRIMARY KEY, firstName TEXT, lastName TEXT, fieldMode INT);
                CREATE TABLE itemCreators(itemID INT, creatorID INT, creatorTypeID INT, orderIndex INT);
                CREATE TABLE tags(tagID INTEGER PRIMARY KEY, name TEXT);
                CREATE TABLE itemTags(itemID INT, tagID INT);
                CREATE TABLE itemNotes(itemID INTEGER PRIMARY KEY, parentItemID INT, note TEXT);
                CREATE TABLE itemAttachments(itemID INTEGER PRIMARY KEY, parentItemID INT, linkMode INT, contentType TEXT, path TEXT);
                CREATE TABLE deletedItems(itemID INTEGER PRIMARY KEY);
                CREATE TABLE collections(collectionID INTEGER PRIMARY KEY, collectionName TEXT, parentCollectionID INT, libraryID INT, key TEXT);
                CREATE TABLE deletedCollections(collectionID INTEGER PRIMARY KEY);
                CREATE TABLE collectionItems(collectionID INT, itemID INT);
                CREATE TABLE groups(groupID INTEGER PRIMARY KEY, libraryID INT, name TEXT);
                INSERT INTO libraries VALUES(1, 'user'), (2, 'group'), (3, 'feed'), (4, 'group');
                INSERT INTO groups VALUES(4711, 2, 'Root Lab'), (99, 4, 'Empty Lab');
                INSERT INTO itemTypes VALUES(1, 'journalArticle'), (2, 'note'), (3, 'attachment'), (4, 'annotation'), (5, 'preprint');
                INSERT INTO items VALUES(1, 1, 1, 'PAPER001'), (2, 2, 1, 'NOTE0001'), (3, 3, 1, 'PDFKEY01'), (4, 1, 1, 'TRASH001'), (5, 2, 1, 'LOOSE001'), (6, 3, 1, 'MISSING1'), (7, 3, 1, 'HTML0001'), (8, 4, 1, 'ANNOT001'), (9, 5, 2, 'GROUP001'), (10, 1, 3, 'FEED0001'), (11, 2, 1, 'DELNOTE1'), (12, 3, 1, 'DELPDF01');
                INSERT INTO fieldsCombined VALUES(101, 'title'), (102, 'DOI'), (103, 'date'), (104, 'publicationTitle'), (105, 'abstractNote'), (106, 'extra'), (107, 'url'), (108, 'volume'), (109, 'issue'), (110, 'pages');
                INSERT INTO itemDataValues VALUES(1, 'Root <i>atlas</i>'), (2, 'https://doi.org/10.1234/ATLAS'), (3, '2024-03-20'), (4, 'Plant Journal'), (5, 'Cells &amp; roots'), (6, 'PMID: 12345678'), (7, 'https://example.org/paper'), (8, 'Deleted'), (9, 'Group preprint'), (10, '117'), (11, '4'), (12, '1024–1039');
                INSERT INTO itemData VALUES(1,101,1), (1,102,2), (1,103,3), (1,104,4), (1,105,5), (1,106,6), (1,107,7), (1,108,10), (1,109,11), (1,110,12), (4,101,8), (9,101,9), (10,101,1);
                INSERT INTO creatorTypes VALUES(8, 'author'), (9, 'editor');
                INSERT INTO creators VALUES(1, 'Jane', 'Doe', 0), (2, '', 'Atlas Consortium', 1), (3, 'An', 'Editor', 0);
                INSERT INTO itemCreators VALUES(1,2,8,1), (1,1,8,0), (1,3,9,2);
                INSERT INTO tags VALUES(1, '单细胞');
                INSERT INTO itemTags VALUES(1,1);
                INSERT INTO itemNotes VALUES(2,1,'<p>Keep &amp; compare</p>'), (5,NULL,'Standalone'), (11,1,'Deleted note');
                INSERT INTO itemAttachments VALUES(3,1,0,'application/pdf','storage:研究.pdf'), (6,1,0,'application/pdf','storage:missing.pdf'), (7,1,1,'text/html','storage:snapshot.html'), (12,1,0,'application/pdf','storage:deleted.pdf');
                INSERT INTO deletedItems VALUES(4), (11), (12);
                INSERT INTO collections VALUES(1, '植物', NULL, 1, 'COLPLANT'), (2, '根', 1, 1, 'COLROOT1'), (3, 'Trashed', NULL, 1, 'COLTRASH'), (4, 'Lab shelf', NULL, 2, 'COLSHELF'), (5, '叶', 1, 1, 'COLLEAF1');
                INSERT INTO collectionItems VALUES(2,1), (3,1), (1,4), (4,9);
                INSERT INTO deletedCollections VALUES(3);
            ").unwrap();
            Self { root, db }
        }

        pub(crate) fn read(&self) -> Import { read(&self.path(), None, &[]).unwrap() }

        pub(crate) fn path(&self) -> PathBuf { self.root.join("zotero.sqlite") }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // Close before removing on Windows.
            let db = std::mem::replace(&mut self.db, Connection::open_in_memory().unwrap());
            drop(db);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn tool_import_reports_partial_failures_and_repeated_attachments() {
        let fixture = Fixture::new();
        let before = std::fs::read(fixture.root.join("zotero.sqlite")).unwrap();
        let root = fixture.root.join("wisp");
        let call = |name: &str, args: serde_json::Value| crate::tools::call(&root, name, &args, &crate::tools::tests::offline, &crate::tools::tests::no_download).unwrap();
        call("create_library", serde_json::json!({"name": "Imported Zotero"}));
        let args = serde_json::json!({"path": fixture.root.join("zotero.sqlite")});
        let first = call("import_zotero", args.clone());
        assert_eq!((first["total"].as_u64(), first["added"].as_u64(), first["filesAdded"].as_u64(), first["failed"].as_u64(), first["otherAttachments"].as_u64()), (Some(2), Some(2), Some(1), Some(1), Some(1)));
        assert!(first["results"][0]["problems"][0].as_str().unwrap().contains("找不到文件"));
        let second = call("import_zotero", args);
        assert_eq!((second["added"].as_u64(), second["skipped"].as_u64(), second["filesAdded"].as_u64(), second["filesExisting"].as_u64()), (Some(0), Some(2), Some(0), Some(1)));
        assert_eq!(before, std::fs::read(fixture.root.join("zotero.sqlite")).unwrap());
    }

    #[test]
    fn lists_the_libraries_with_what_each_would_import() {
        let fixture = Fixture::new();
        let listed = libraries(&fixture.path()).unwrap();
        // The person's own first, then the groups by name; no feed. Trash, notes and attachments are not counted.
        let seen: Vec<_> = listed.iter().map(|l| (l.id, l.kind.as_str(), l.name.as_str(), l.group_id, l.items)).collect();
        assert_eq!(seen, [(1, "user", MY_LIBRARY, None, 1), (4, "group", "Empty Lab", Some(99), 0), (2, "group", "Root Lab", Some(4711), 1)]);
        assert_eq!(listed.iter().map(|l| l.items).sum::<usize>(), fixture.read().entries.len());
        let wrong = fixture.root.join("wrong.sqlite");
        drop(Connection::open(&wrong).unwrap());
        assert!(libraries(&wrong).err().unwrap().to_string().contains("无法读取 Zotero"));
    }

    #[test]
    fn reads_only_the_library_chosen() {
        let fixture = Fixture::new();
        let own = read(&fixture.path(), Some(1), &[]).unwrap();
        assert_eq!(own.entries.iter().map(|e| e.paper.title.as_str()).collect::<Vec<_>>(), ["Root atlas"]);
        assert_eq!(own.other_attachments, 1);
        let group = read(&fixture.path(), Some(2), &[]).unwrap();
        assert_eq!(group.entries.iter().map(|e| e.paper.title.as_str()).collect::<Vec<_>>(), ["Group preprint"]);
        assert_eq!(group.other_attachments, 0);
        assert!(read(&fixture.path(), Some(4), &[]).unwrap().entries.is_empty());
        // A feed is never imported, even when asked for by id.
        assert!(read(&fixture.path(), Some(3), &[]).unwrap().entries.is_empty());
    }

    #[test]
    fn lists_the_collections_as_zotero_shows_them() {
        let fixture = Fixture::new();
        let listed = collections(&fixture.path()).unwrap();
        // 我的文库's first, each followed by what is under it; the one in Zotero's trash is left out.
        // A collection counts what is under it, and only the items `read` would take (not item 4, in Zotero's trash).
        let seen: Vec<_> = listed.iter().map(|c| (c.id, c.library, c.path.as_str(), c.depth, c.items)).collect();
        assert_eq!(seen, [(1, 1, "植物", 0, 1), (5, 1, "植物/叶", 1, 0), (2, 1, "植物/根", 1, 1), (4, 2, "Lab shelf", 0, 1)]);
        assert_eq!(count_items([&listed[0], &listed[2]]), 1);
        assert_eq!(count_items(&listed), 2);
        assert!(under_picked(&listed, &[1], 2) && !under_picked(&listed, &[2], 2) && !under_picked(&listed, &[2], 1) && !under_picked(&listed, &[4], 5));
        // Zotero 6 has no trash for collections.
        fixture.db.execute_batch("DROP TABLE deletedCollections").unwrap();
        assert!(collections(&fixture.path()).unwrap().iter().any(|c| c.path == "Trashed"));
    }

    #[test]
    fn reads_only_the_collections_chosen() {
        let fixture = Fixture::new();
        let titles = |library, only: &[i64]| read(&fixture.path(), library, only).unwrap().entries.into_iter().map(|e| e.paper.title).collect::<Vec<_>>();
        assert_eq!(titles(None, &[2]), ["Root atlas"]);
        // A collection takes its subcollections' items too.
        assert_eq!(titles(None, &[1]), ["Root atlas"]);
        assert!(titles(None, &[5]).is_empty());
        assert_eq!(titles(None, &[1, 4, 2]), ["Root atlas", "Group preprint"]);
        assert!(titles(Some(1), &[4]).is_empty());
        let one = read(&fixture.path(), None, &[2]).unwrap();
        assert_eq!((one.entries[0].paper.tags.clone(), one.other_attachments), (vec!["单细胞".to_string(), "Zotero/植物/根".to_string()], 1));
    }

    #[test]
    fn a_collection_is_chosen_by_path_name_or_id() {
        let fixture = Fixture::new();
        let listed = collections(&fixture.path()).unwrap();
        let chosen = |wanted: &[&str]| choose_collections(&listed, &wanted.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        for (wanted, ids) in [(vec!["植物/根"], vec![2]), (vec![" 植物 / 根 "], vec![2]), (vec!["根"], vec![2]), (vec!["2"], vec![2]), (vec!["lab SHELF"], vec![4]), (vec!["根", "2", "植物"], vec![2, 1]), (vec!["", " "], vec![])] {
            assert_eq!(chosen(&wanted).unwrap(), ids, "{wanted:?}");
        }
        let error = chosen(&["茎"]).unwrap_err().to_string();
        assert!(error.contains("没有名为「茎」") && error.contains("植物/根（id 2，1 条）"), "{error}");
        let twins = [listed[2].clone(), Collection { id: 9, path: "别处/根".into(), ..listed[2].clone() }];
        let error = choose_collections(&twins, &["根".into()]).unwrap_err().to_string();
        assert!(error.contains("用路径或 id") && error.contains("别处/根（id 9）"), "{error}");
        assert_eq!(choose_collections(&twins, &["别处/根".into()]).unwrap(), [9]);
    }

    #[test]
    fn a_library_is_chosen_by_name_or_id() {
        let fixture = Fixture::new();
        let listed = libraries(&fixture.path()).unwrap();
        for (wanted, id) in [("", None), ("全部", None), ("ALL", None), ("我的文库", Some(1)), ("My Library", Some(1)), ("root lab", Some(2)), (" Root Lab ", Some(2)), ("2", Some(2)), ("4711", Some(2)), ("99", Some(4))] {
            assert_eq!(choose(&listed, wanted).unwrap(), id, "{wanted}");
        }
        let error = choose(&listed, "Shoot Lab").unwrap_err().to_string();
        assert!(error.contains("没有「Shoot Lab」") && error.contains("Root Lab（id 2，1 条）") && error.contains("我的文库"), "{error}");
        let twins = [listed[2].clone(), Library { id: 5, group_id: Some(5000), ..listed[2].clone() }];
        assert!(choose(&twins, "Root Lab").unwrap_err().to_string().contains("用 id 指定"));
        assert_eq!(choose(&twins, "5").unwrap(), Some(5));
    }

    #[test]
    fn tool_imports_one_library_and_lists_them() {
        let fixture = Fixture::new();
        let root = fixture.root.join("wisp");
        let call = |name: &str, args: serde_json::Value| crate::tools::call(&root, name, &args, &crate::tools::tests::offline, &crate::tools::tests::no_download);
        call("create_library", serde_json::json!({"name": "Imported Zotero"})).unwrap();
        let listed = call("list_zotero_libraries", serde_json::json!({"path": fixture.path()})).unwrap();
        assert_eq!(listed["libraries"].as_array().unwrap().len(), 3);
        assert_eq!((listed["libraries"][2]["name"].as_str(), listed["libraries"][2]["groupId"].as_i64(), listed["libraries"][2]["items"].as_u64()), (Some("Root Lab"), Some(4711), Some(1)));
        let group = call("import_zotero", serde_json::json!({"path": fixture.path(), "zoteroLibrary": "Root Lab"})).unwrap();
        assert_eq!((group["total"].as_u64(), group["added"].as_u64(), group["zoteroLibrary"].as_str()), (Some(1), Some(1), Some("Root Lab")));
        assert_eq!(group["results"][0]["title"], "Group preprint");
        assert_eq!(listed["collections"].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap()).collect::<Vec<_>>(), ["植物", "植物/叶", "植物/根", "Lab shelf"]);
        assert!(listed["collections"][0].get("members").is_none());
        let shelf = call("import_zotero", serde_json::json!({"path": fixture.path(), "zoteroCollections": ["植物"]})).unwrap();
        assert_eq!((shelf["total"].as_u64(), shelf["zoteroCollections"].clone()), (Some(1), serde_json::json!(["植物"])));
        // A collection of another library than the one named is not there.
        let elsewhere = call("import_zotero", serde_json::json!({"path": fixture.path(), "zoteroLibrary": "Root Lab", "zoteroCollections": "植物"})).unwrap_err();
        assert!(elsewhere.contains("没有名为「植物」") && elsewhere.contains("Lab shelf"), "{elsewhere}");
        let wrong = call("import_zotero", serde_json::json!({"path": fixture.path(), "zoteroLibrary": "Nobody"})).unwrap_err();
        assert!(wrong.contains("Root Lab") && wrong.contains("Empty Lab"), "{wrong}");
        let cli = crate::tools::cli_args(&crate::tools::catalog().into_iter().find(|t| t.name == "import_zotero").unwrap().input_schema, &["--path".into(), "x".into(), "--zotero-library".into(), "我的文库".into()]).unwrap();
        assert_eq!(cli["zoteroLibrary"], "我的文库");
        let cli = crate::tools::cli_args(&crate::tools::catalog().into_iter().find(|t| t.name == "import_zotero").unwrap().input_schema, &["--path".into(), "x".into(), "--zotero-collections".into(), "植物/根".into()]).unwrap();
        assert_eq!(cli["zoteroCollections"], serde_json::json!(["植物/根"]));
    }

    #[test]
    fn reads_metadata_notes_collections_and_local_pdfs_without_changing_source() {
        let fixture = Fixture::new();
        let before = std::fs::read(fixture.root.join("zotero.sqlite")).unwrap();
        let imported = fixture.read();
        assert_eq!(imported.entries.len(), 2); // User and group; no feed/trash/child items.
        assert_eq!(imported.other_attachments, 1);
        let entry = &imported.entries[0];
        assert_eq!(entry.paper.title, "Root atlas");
        assert_eq!(entry.paper.authors, "Jane Doe; Atlas Consortium");
        assert_eq!(entry.paper.doi, "10.1234/atlas");
        assert_eq!(entry.paper.pmid, "12345678");
        assert_eq!(entry.paper.year, Some(2024));
        assert_eq!(entry.paper.journal, "Plant Journal");
        assert_eq!((entry.paper.volume.as_str(), entry.paper.issue.as_str(), entry.paper.pages.as_str()), ("117", "4", "1024-1039"));
        assert_eq!(entry.paper.abstract_text, "Cells & roots");
        assert_eq!(entry.paper.tags, ["单细胞", "Zotero/植物/根"]);
        assert_eq!(entry.paper.notes, "Keep & compare");
        assert_eq!(entry.pdfs[0].file.as_ref().unwrap(), &fixture.root.join("storage/PDFKEY01/研究.pdf"));
        assert!(entry.pdfs[1].file.as_ref().unwrap_err().contains("找不到文件"));
        assert_eq!(imported.entries[1].paper.publication_status, "preprint");
        assert_eq!(before, std::fs::read(fixture.root.join("zotero.sqlite")).unwrap());
    }

    #[test]
    fn copies_pdfs_deduplicates_and_preserves_existing_edits_and_trash() {
        let fixture = Fixture::new();
        let mut store = Store::in_memory(&fixture.root.join("destination")).unwrap();
        let first = import_entry(&mut store, fixture.read().entries.remove(0));
        assert!(first.added);
        assert_eq!((first.files_added, first.problems.len()), (1, 1));
        let id = first.paper_id.unwrap();
        let mut paper = store.get_paper(&id).unwrap();
        assert_eq!((paper.screening.as_str(), paper.taken_as_it_came()), ("included", true), "the person's own library is no candidate");
        assert_eq!(paper.reading, "unread");
        paper.notes = "Edited in Wisp".into();
        store.save_paper(&mut paper).unwrap();
        let repeated = import_entry(&mut store, fixture.read().entries.remove(0));
        assert!(!repeated.added);
        assert_eq!(repeated.paper_id.as_deref(), Some(id.as_str()));
        assert_eq!((repeated.files_added, repeated.files_existing), (0, 1));
        assert_eq!(store.get_paper(&id).unwrap().notes, "Edited in Wisp");
        let files = store.paper_files(&id).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].kind, "fulltext");
        let copy = store.file_path(&files[0]);
        std::fs::remove_file(fixture.root.join("storage/PDFKEY01/研究.pdf")).unwrap();
        assert_eq!(std::fs::read(copy).unwrap(), b"%PDF-1.4 fixture attachment");
        store.trash_paper(&id).unwrap();
        let trashed = import_entry(&mut store, fixture.read().entries.remove(0));
        assert!(trashed.in_trash);
        assert!(trashed.paper_id.is_none());
        assert_eq!(store.list_trash().unwrap().len(), 1);
    }

    #[test]
    fn fills_existing_paper_pdfs_and_reports_bad_records_independently() {
        let fixture = Fixture::new();
        let mut store = Store::in_memory(&fixture.root.join("destination")).unwrap();
        let entry = fixture.read().entries.remove(0);
        let existing = store.add_paper(entry.paper.clone()).unwrap();
        let row = import_entry(&mut store, entry);
        assert!(!row.added);
        assert_eq!(row.paper_id, Some(existing.id));
        assert_eq!(row.files_added, 1);
        let bad = import_entry(&mut store, Entry { item: Item::default(), paper: Paper { title: "Bad DOI".into(), doi: "invalid".into(), ..Default::default() }, pdfs: vec![] });
        assert!(bad.paper_id.is_none());
        assert!(bad.problems[0].contains("DOI"));
        assert!(import_entry(&mut store, fixture.read().entries.remove(1)).added);
    }

    #[test]
    fn reads_committed_wal_and_rejects_other_databases() {
        let fixture = Fixture::new();
        fixture.db.pragma_update(None, "journal_mode", "WAL").unwrap();
        fixture.db.execute("UPDATE itemDataValues SET value = 'Updated through WAL' WHERE valueID = 1", []).unwrap();
        assert_eq!(fixture.read().entries[0].paper.title, "Updated through WAL");
        let wrong = fixture.root.join("wrong.sqlite");
        drop(Connection::open(&wrong).unwrap());
        assert!(read(&wrong, None, &[]).err().unwrap().to_string().contains("无法读取 Zotero"));
        let missing = fixture.root.join("absent.sqlite");
        assert!(read(&missing, None, &[]).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn a_running_zotero_is_no_obstacle_and_is_left_as_it_is() {
        let fixture = Fixture::new();
        fixture.db.pragma_update(None, "journal_mode", "WAL").unwrap();
        fixture.db.execute_batch("UPDATE itemDataValues SET value = 'Finished' WHERE valueID = 1; BEGIN EXCLUSIVE; UPDATE itemDataValues SET value = 'Half written' WHERE valueID = 1").unwrap();
        let names = || { let mut names: Vec<_> = std::fs::read_dir(&fixture.root).unwrap().map(|entry| entry.unwrap().file_name()).collect(); names.sort(); names };
        let before = names();
        assert_eq!(fixture.read().entries[0].paper.title, "Finished");
        assert_eq!((libraries(&fixture.path()).unwrap().len(), collections(&fixture.path()).unwrap().len()), (3, 4));
        assert_eq!(names(), before);
        fixture.db.execute_batch("ROLLBACK").unwrap();
        assert!(format!("{:#}", read(&fixture.root.join("absent.sqlite"), None, &[]).err().unwrap()).contains("找不到"));
    }

    #[test]
    fn a_note_keeps_its_lines_and_extra_only_what_was_written() {
        let zotero = "<div class=\"zotero-note znv1\" data-schema-version=\"9\"><h1>读后</h1>\n<p>第一段 &amp; <strong>重</strong>点，p &lt; 0.05。<br>接着</p>\n<ul>\n<li>\n甲\n</li>\n<li>\n<p>乙</p>\n<ul><li>丙</li></ul></li>\n</ul>\n<p>第二段</p>\n</div>";
        assert_eq!(note_text(zotero), "读后\n\n第一段 & 重点，p < 0.05。\n接着\n\n- 甲\n- 乙\n- 丙\n\n第二段");
        assert_eq!((note_text("plain words"), note_text("<p></p>"), note_text("a < b")), ("plain words".to_string(), String::new(), "a < b".to_string()));
        assert_eq!(own_extra("PMID: 123\nPMCID: PMC9\ntex.key: doe2023\nCitation Key: doe\n要重读：图 3\nNote: ask Li"), "要重读：图 3\nNote: ask Li");
        assert_eq!(own_extra("PMID: 123\n"), "");
        assert_eq!((full_name("三", "张"), full_name("Wei", "张"), full_name("Jane", "Doe"), full_name("", "李四")), ("张三".into(), "Wei 张".into(), "Jane Doe".into(), "李四".into()));
    }

    #[test]
    fn linked_files_start_at_the_folder_zotero_is_set_to() {
        let fixture = Fixture::new();
        let (profiles, base) = (fixture.root.join("Profiles"), fixture.root.join("网盘"));
        for name in ["a.default", "b.other"] { std::fs::create_dir_all(profiles.join(name)).unwrap(); }
        std::fs::create_dir_all(base.join("2024")).unwrap();
        std::fs::write(base.join("2024/a.pdf"), b"%PDF-1.4 linked").unwrap();
        let line = |name: &str, value: serde_json::Value| format!("user_pref(\"extensions.zotero.{name}\", {value});\n");
        std::fs::write(profiles.join("a.default/prefs.js"), line("dataDir", "/elsewhere".into()) + &line("useDataDir", true.into()) + &line("baseAttachmentPath", "/wrong".into())).unwrap();
        std::fs::write(profiles.join("b.other/prefs.js"), "// Mozilla User Preferences\n".to_string() + &line("dataDir", fixture.root.to_string_lossy().into()) + &line("baseAttachmentPath", base.to_string_lossy().into())).unwrap();
        assert_eq!(base_among(&profiles, &fixture.root, None), Some(base.clone()));
        assert_eq!(base_among(&profiles, &fixture.root.join("other"), None), None);
        assert_eq!(attachment_path(&fixture.root, Some(&base), "KEY", "attachments:2024/a.pdf", 2).unwrap(), base.join("2024/a.pdf"));
        assert!(attachment_path(&fixture.root, Some(&base), "KEY", "attachments:../a.pdf", 2).is_err());
        // A profile that names no data folder uses the usual one.
        std::fs::write(profiles.join("a.default/prefs.js"), line("baseAttachmentPath", base.to_string_lossy().into())).unwrap();
        assert_eq!(base_among(&profiles, &fixture.root.join("usual"), Some(&fixture.root.join("usual"))), Some(base));
    }

    #[test]
    fn resolves_linked_files_and_rejects_escaping_storage_paths() {
        let fixture = Fixture::new();
        let absolute = fixture.root.join("storage/PDFKEY01/研究.pdf");
        assert_eq!(attachment_path(&fixture.root, None, "KEY", &absolute.to_string_lossy(), 2).unwrap(), absolute);
        assert!(attachment_path(&fixture.root, None, "KEY", "attachments:papers/a.pdf", 2).unwrap_err().contains("基础目录"));
        for path in ["storage:../outside.pdf", "storage:/outside.pdf", "storage:C:\\outside.pdf", "storage:..\\outside.pdf", "storage:"] {
            assert!(attachment_path(&fixture.root, None, "KEY", path, 0).is_err(), "{path}");
        }
        assert!(attachment_path(&fixture.root, None, "../bad", "storage:paper.pdf", 0).is_err());
        let node = |name: &str, parent| Node { name: name.into(), parent: Some(parent), library: 1, key: String::new() };
        let cycle = Tree { nodes: BTreeMap::from([(1, node("one", 2)), (2, node("two", 1))]), own: BTreeMap::new(), kids: BTreeMap::new() };
        assert!(cycle.path(1).is_none());
    }
}
