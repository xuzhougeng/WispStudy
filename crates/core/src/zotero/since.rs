//! What changed in Zotero since a library was imported from it (#788). An import leaves behind where its papers are
//! from (`Scope`) and, for each item, what Zotero had of it then (`Seen`); `look` holds that against the database as
//! it is now and gives what is new, what changed and what is gone. Nothing of it is taken in by itself: `take` is the
//! normal import for the new items a person chose, `update` writes the fields chosen for a paper already here, and
//! `ignore` is for what they do not want to be told of again. A paper deleted in Zotero is only named.
//!
//! The database is never opened where it lies. Zotero holds it locked for as long as it runs, a reader's lock could
//! stand in the way of Zotero starting, and reading a database with a write-ahead log makes a file beside it: `look`
//! reads a copy, made by reading the files alone and only when they changed since the last look found nothing.

use super::marks::{self, Met, News};
use super::{Entry, Import, Item, Pdf, Row, Scope, Tree, attach, every_item, folder, import_paper, owners, read_items};
use crate::annotation::Annotation;
use crate::complete;
use crate::model::{Paper, PaperFile, clean_strings, new_id};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) const SCHEMA: &str = r#"
-- A Zotero database papers were imported from. An empty path is one of another computer (a library exported and
-- taken in there); the next import that finds the same items says where it is now.
CREATE TABLE IF NOT EXISTS zotero_sources (
    id TEXT PRIMARY KEY NOT NULL,
    path TEXT NOT NULL,
    -- The files as they were when a look found nothing (`stamp`): not read again until they change.
    stamp TEXT NOT NULL DEFAULT ''
);
-- What was asked of it (`zotero::Scope`), by what the library and the collection are called on every computer.
CREATE TABLE IF NOT EXISTS zotero_scopes (
    source_id TEXT NOT NULL REFERENCES zotero_sources(id) ON DELETE CASCADE,
    library TEXT NOT NULL,
    collection TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (source_id, library, collection)
);
-- Each item dealt with: the paper it is here (not a reference: one deleted here is not offered again), the import
-- that added that paper, and what Zotero had of it (`Seen`, JSON).
CREATE TABLE IF NOT EXISTS zotero_items (
    source_id TEXT NOT NULL REFERENCES zotero_sources(id) ON DELETE CASCADE,
    library TEXT NOT NULL,
    item_key TEXT NOT NULL,
    paper_id TEXT NOT NULL DEFAULT '',
    batch_id TEXT NOT NULL DEFAULT '',
    state TEXT NOT NULL,
    seen TEXT NOT NULL,
    PRIMARY KEY (source_id, library, item_key)
);
CREATE INDEX IF NOT EXISTS idx_zotero_items_paper ON zotero_items(paper_id);
"#;

/// It is a paper here.
const HELD: &str = "held";
/// The person does not want it, or its paper lies in the trash.
const LEFT: &str = "left";
/// It could not be taken in as it was: offered again once it changed in Zotero.
const FAILED: &str = "failed";

/// How `read` turns an item into a paper. Raise it when the same item would read differently (another text of its
/// notes, another field for its journal): what was seen by the older reading is then taken to be as it reads now,
/// instead of every paper of every library being called changed.
const READING: u32 = 2;

/// The fields that are compared, with their names. The tags and the PDFs of a changed paper are chosen under keys of
/// their own, `TAGS`, `PDFS` and `MARKS`.
pub const FIELDS: [(&str, &str); 13] = [("title", "题目"), ("authors", "作者"), ("year", "年份"), ("journal", "期刊"), ("volume", "卷"), ("issue", "期"), ("pages", "起止页码"), ("status", "发表状态"), ("doi", "DOI"), ("pmid", "PMID"), ("url", "网址"), ("abstract", "摘要"), ("notes", "笔记")];
pub const TAGS: &str = "tags";
pub const PDFS: &str = "pdfs";
/// The annotations made in Zotero's reader on a PDF that is here (`marks`).
pub const MARKS: &str = "marks";

fn value(paper: &Paper, key: &str) -> String {
    match key {
        "url" => paper.url.clone(),
        "notes" => paper.notes.trim().to_string(),
        _ => complete::value(paper, key),
    }
}

fn copy(paper: &mut Paper, from: &Paper, key: &str) {
    match key {
        "url" => paper.url = from.url.clone(),
        "notes" => paper.notes = from.notes.clone(),
        _ => complete::copy(paper, from, key),
    }
}

/// What a text is known by afterwards: enough to tell that it changed, not to say what it was. Nothing for nothing.
pub(crate) fn print(text: &str) -> String {
    use sha2::{Digest, Sha256};
    if text.is_empty() { return String::new() }
    Sha256::digest(text).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// The `print` of a field. Notes are known by their words: how these are laid out in lines is `read`'s doing.
fn print_of(key: &str, text: &str) -> String {
    if key == "notes" { print(&text.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>()) } else { print(text) }
}

/// What a file is known by without reading it: its size and the time it was written. Nothing for one that is not there.
fn file_stamp(path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(path) else { return String::new() };
    let at = meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |at| at.as_millis());
    format!("{}:{at}", meta.len())
}

/// What Zotero had of an item when it was last dealt with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    reading: u32,
    /// The `print` of each field that said something.
    fields: BTreeMap<String, String>,
    tags: Vec<String>,
    /// The attachments whose PDF was there to be copied. One not downloaded yet is not among them, and is news once it is.
    pdfs: Vec<String>,
    /// The files that came of them here, for taking an import back.
    files: Vec<String>,
    /// Which file here an attachment became, and the `file_stamp` it had: another PDF put in its place in Zotero, or the
    /// same one written in by another program, keeps its key.
    pub(super) came: BTreeMap<String, String>,
    stamps: BTreeMap<String, String>,
    /// The annotations dealt with, by their keys in Zotero, and those that were in the PDFs themselves.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) marks: BTreeMap<String, Met>,
    /// The items gone from Zotero whose paper this one has taken over (`fold`), as `library/key`.
    merged: Vec<String>,
}

impl Seen {
    fn of(there: &Paper, pdfs: &[Pdf]) -> Self {
        Seen {
            reading: READING,
            fields: FIELDS.iter().map(|(key, _)| (key.to_string(), print_of(key, &value(there, key)))).filter(|(_, print)| !print.is_empty()).collect(),
            tags: there.tags.clone(),
            pdfs: pdfs.iter().filter(|pdf| pdf.file.is_ok()).map(|pdf| pdf.key.clone()).collect(),
            stamps: pdfs.iter().filter_map(|pdf| Some((pdf.key.clone(), file_stamp(pdf.file.as_ref().ok()?)))).collect(),
            ..Default::default()
        }
    }

    /// These attachments have been dealt with as they are now.
    fn met<'a>(&mut self, pdfs: impl IntoIterator<Item = &'a Pdf>) {
        for pdf in pdfs {
            if !self.pdfs.contains(&pdf.key) { self.pdfs.push(pdf.key.clone()) }
            if let Ok(path) = &pdf.file { self.stamps.insert(pdf.key.clone(), file_stamp(path)); }
        }
    }

    fn holds(&self, key: &str, text: &str) -> bool {
        self.fields.get(key).map_or("", String::as_str) == print_of(key, text)
    }

    /// `holds` for what the first reading wrote, where notes were known by every character.
    fn holds_as_before(&self, key: &str, text: &str) -> bool { self.fields.get(key).map_or("", String::as_str) == print(text) }

    fn set(&mut self, key: &str, text: &str) {
        match print_of(key, text) {
            print if print.is_empty() => { self.fields.remove(key); }
            print => { self.fields.insert(key.to_string(), print); }
        }
    }

    fn same_record(&self, other: &Seen) -> bool { self.fields == other.fields && self.tags == other.tags }

    /// Whether the notes, tags and files of a paper all came from Zotero: none of them is the person's.
    fn all_of(&self, paper: &Paper, files: &[String]) -> bool {
        self.holds("notes", &value(paper, "notes")) && paper.tags.iter().all(|tag| self.tags.contains(tag)) && files.iter().all(|file| self.files.contains(file))
    }
}

/// A database a library was imported from, as it is kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub id: String,
    pub path: PathBuf,
    pub scopes: Vec<Scope>,
    stamp: String,
}

/// An import under way: the database it is from and the record it can be undone by (`Store::undo_batch`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub source: String,
    pub batch: String,
}

/// An item not in the library yet.
#[derive(Clone)]
pub struct Fresh {
    pub source: String,
    pub entry: Entry,
}

/// A field Zotero changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: &'static str,
    pub here: String,
    /// What it becomes: Zotero's, or for notes written in on both sides the paper's with what is new in Zotero's after them (`joined`).
    pub there: String,
    /// What is here is not what Zotero had either: written over only when the person says so.
    pub edited: bool,
    pub joined: bool,
}

/// A paper of the library whose item is not what it was in Zotero.
#[derive(Clone)]
pub struct Changed {
    pub source: String,
    pub item: Item,
    pub paper_id: String,
    pub title: String,
    pub fields: Vec<Field>,
    /// The tags Zotero has now that the paper has not, and those it no longer has that the paper still holds. The
    /// person's own are in neither.
    pub tags_added: Vec<String>,
    pub tags_removed: Vec<String>,
    pub pdfs: Vec<Pdf>,
    /// The attachments that hold another file than the one that was taken in.
    pub replaced: Vec<Replaced>,
    /// The annotations that are new, or that changed there and not here.
    pub marks: Vec<News>,
    there: Paper,
}

/// A file here whose attachment in Zotero is another file now.
#[derive(Clone, Debug)]
pub struct Replaced {
    pub pdf: Pdf,
    /// The file here (`PaperFile::id`).
    pub file: String,
    /// The person marked it, or cut something out of it: it stays, and the new one is put beside it.
    pub marked: bool,
}

impl Changed {
    /// Everything that can be chosen, in the order it is shown.
    pub fn keys(&self) -> Vec<&'static str> {
        let tags = (!self.tags_added.is_empty() || !self.tags_removed.is_empty()).then_some(TAGS);
        self.fields.iter().map(|field| field.key).chain(tags).chain((!self.pdfs.is_empty() || !self.replaced.is_empty()).then_some(PDFS)).chain((!self.marks.is_empty()).then_some(MARKS)).collect()
    }

    /// What is chosen until the person says otherwise: all that takes nothing of theirs away and empties no field.
    pub fn suggested(&self) -> Vec<&'static str> {
        self.keys().into_iter().filter(|key| self.fields.iter().find(|field| field.key == *key).is_none_or(|field| !field.edited && !field.there.is_empty())).collect()
    }
}

/// Why a database could not be looked at.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// It is not there: moved, on a disk not plugged in, or of another computer.
    Missing,
    /// Zotero was writing all the while.
    Busy,
    /// A running Zotero lets no other program read the file (Windows).
    Held,
    Unreadable(String),
}

#[derive(Clone, Default)]
pub struct Look {
    pub new: Vec<Fresh>,
    pub changed: Vec<Changed>,
    /// Papers here whose item is in Zotero's trash or gone from it: (id, title).
    pub gone: Vec<(String, String)>,
    pub unread: Vec<(PathBuf, Why)>,
}

impl Look {
    pub fn is_empty(&self) -> bool { self.new.is_empty() && self.changed.is_empty() }
}

/// What `update` did to a paper, to take it back.
#[derive(Clone, Default)]
pub struct Done {
    paper_id: String,
    /// The paper before and after, when its record was written.
    record: Option<(Paper, Paper)>,
    keys: Vec<&'static str>,
    files: Vec<String>,
    swapped: Vec<Swapped>,
    /// The annotations taken: the key of each, and the marks it was before and became.
    marks: Vec<marks::Taken>,
    item: Item,
    source: String,
    seen: Seen,
}

/// A file put in another's place.
#[derive(Clone)]
struct Swapped {
    new: String,
    old: PaperFile,
    /// Where the old one's bytes are now, what it was taken in from (`Store::former_of`), and the marks on it.
    aside: PathBuf,
    former: Vec<(String, u64)>,
    marks: Vec<Annotation>,
}

impl Done {
    pub fn is_empty(&self) -> bool { self.record.is_none() && self.files.is_empty() && self.swapped.is_empty() && self.marks.is_empty() }
}

#[derive(Clone)]
struct Link { paper_id: String, state: String, seen: Seen }

impl Store {
    /// The Zotero databases this library was imported from.
    pub fn zotero_sources(&self) -> Result<Vec<Source>> {
        let rows = self.db.prepare("SELECT id, path, stamp FROM zotero_sources ORDER BY rowid")?.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut scopes = self.db.prepare("SELECT library, collection, name FROM zotero_scopes WHERE source_id = ?1 ORDER BY rowid")?;
        rows.into_iter().map(|(id, path, stamp)| {
            let scopes = scopes.query_map([&id], |r| Ok(Scope { library: r.get(0)?, collection: r.get(1)?, name: r.get(2)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Source { id, path: PathBuf::from(path), scopes, stamp })
        }).collect()
    }

    fn zotero_links(&self, source: &str) -> Result<HashMap<Item, Link>> {
        let mut rows = self.db.prepare("SELECT library, item_key, paper_id, state, seen FROM zotero_items WHERE source_id = ?1")?;
        let rows = rows.query_map([source], |r| Ok((Item { library: r.get(0)?, key: r.get(1)? }, Link { paper_id: r.get(2)?, state: r.get(3)?, seen: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default() })))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn zotero_link(&self, source: &str, item: &Item) -> Result<Option<Link>> {
        Ok(self.db.query_row("SELECT paper_id, state, seen FROM zotero_items WHERE source_id = ?1 AND library = ?2 AND item_key = ?3", params![source, item.library, item.key], |r| {
            Ok(Link { paper_id: r.get(0)?, state: r.get(1)?, seen: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default() })
        }).optional()?)
    }

    /// `batch`: the import that added the paper; an item dealt with again keeps the one it has.
    fn keep_zotero_link(&self, source: &str, item: &Item, link: &Link, batch: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO zotero_items(source_id, library, item_key, paper_id, batch_id, state, seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT(source_id, library, item_key) DO UPDATE SET paper_id = excluded.paper_id, state = excluded.state, seen = excluded.seen, \
                batch_id = CASE WHEN excluded.batch_id = '' AND excluded.paper_id = zotero_items.paper_id THEN zotero_items.batch_id ELSE excluded.batch_id END",
            params![source, item.library, item.key, link.paper_id, batch, link.state, serde_json::to_string(&link.seen)?],
        )?;
        Ok(())
    }

    /// Whether a paper the Zotero import `batch` added holds nothing but what it brought: its tags, notes and PDFs are
    /// Zotero's, as are its marks, and nothing was marked, cut out or kept of it here. Such a paper leaves when the import is undone.
    pub(crate) fn only_from_zotero(&self, batch: &str, paper: &Paper, files: &[String]) -> Result<bool> {
        let seen: Option<String> = self.db.query_row("SELECT seen FROM zotero_items WHERE paper_id = ?1 AND batch_id = ?2", [paper.id.as_str(), batch], |r| r.get(0)).optional()?;
        let Some(seen) = seen.and_then(|seen| serde_json::from_str::<Seen>(&seen).ok()) else { return Ok(false) };
        if !seen.all_of(paper, files) { return Ok(false) }
        if self.has_own_marks(&paper.id, "")? { return Ok(false) }
        for table in ["figures", "excerpts", "mind_maps"] {
            if self.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE paper_id = ?1)"), [&paper.id], |r| r.get::<_, bool>(0))? { return Ok(false) }
        }
        Ok(true)
    }

    /// An import was undone: the items whose papers left are as if never seen, and looked for again.
    pub(crate) fn forget_zotero_batch(&self, batch: &str) -> Result<()> {
        self.db.execute("UPDATE zotero_sources SET stamp = '' WHERE id IN (SELECT source_id FROM zotero_items WHERE batch_id = ?1)", [batch])?;
        self.db.execute("DELETE FROM zotero_items WHERE batch_id = ?1 AND paper_id NOT IN (SELECT id FROM papers)", [batch])?;
        Ok(())
    }
}

/// Remember where an import is from, and open the record it can be undone by. A database known under another path that
/// holds the same items is that database, moved (or its backup, or the same library on another computer): what was
/// asked of it goes on at the new place.
pub fn begin(store: &mut Store, imported: &Import) -> Result<Run> {
    let path = imported.path.to_string_lossy().to_string();
    let sources = store.zotero_sources()?;
    let mut known = sources.iter().find(|source| source.path == imported.path);
    if known.is_none() {
        for source in &sources {
            if store.zotero_links(&source.id)?.keys().any(|item| imported.items.contains(item)) { known = Some(source); break }
        }
    }
    let id = known.map_or_else(|| new_id("Z"), |source| source.id.clone());
    let had = known.map(|source| source.scopes.clone()).unwrap_or_default();
    let within = |wide: &Scope, scope: &Scope| wide.library.is_empty() || (wide.library == scope.library && (wide.collection.is_empty() || wide.collection == scope.collection));
    let tx = store.db.transaction()?;
    tx.execute("INSERT INTO zotero_sources(id, path) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET path = excluded.path, stamp = ''", [&id, &path])?;
    for scope in &imported.scopes {
        // The whole library holds each of its collections, whichever was asked for first.
        if had.iter().any(|had| within(had, scope) && !within(scope, had)) { continue }
        for narrow in had.iter().filter(|had| within(scope, had)) {
            tx.execute("DELETE FROM zotero_scopes WHERE source_id = ?1 AND library = ?2 AND collection = ?3", [&id, &narrow.library, &narrow.collection])?;
        }
        tx.execute("INSERT OR REPLACE INTO zotero_scopes(source_id, library, collection, name) VALUES (?1, ?2, ?3, ?4)", [&id, &scope.library, &scope.collection, &scope.name])?;
    }
    tx.commit()?;
    let names: Vec<&str> = imported.scopes.iter().map(|scope| scope.name.as_str()).filter(|name| !name.is_empty()).collect();
    Ok(Run { source: id, batch: open_batch(store, &names.join("、"))? })
}

/// The record an import from Zotero can be undone by; what was asked for, by name.
pub fn open_batch(store: &mut Store, names: &str) -> Result<String> {
    let batch = new_id("B");
    let label = if names.is_empty() { "Zotero".to_string() } else { format!("Zotero：{names}") };
    store.db.execute("INSERT INTO import_batches(id, label, started_at) VALUES (?1, ?2, ?3)", params![batch, label, now_iso()])?;
    Ok(batch)
}

/// `import_entry` for an item of Zotero, with the annotations on its PDFs: what it was then is kept with the paper it
/// became, and the paper with the import. A paper that was linked to the item already keeps what had been seen, so that
/// a change nobody was shown is still one after the same database was imported again.
pub fn take(store: &mut Store, run: &Run, entry: Entry) -> Row {
    let item = entry.item.clone();
    let mut seen = Seen::of(&normal(&entry.paper), &entry.pdfs);
    let mut row = import_paper(store, entry.paper);
    if let Some(id) = row.paper_id.clone() {
        let result = (|| -> Result<()> {
            if let Some(before) = store.zotero_link(&run.source, &item)?.filter(|before| before.state == HELD && before.paper_id == id) {
                let now = std::mem::replace(&mut seen, before.seen);
                seen.pdfs = clean_strings(seen.pdfs.iter().chain(&now.pdfs));
                seen.stamps.extend(now.stamps);
            }
            let batch = if row.added { "" } else { run.batch.as_str() };
            attach(store, &id, entry.pdfs, &mut row, Some((&mut seen, batch)))
        })();
        if let Err(err) = result { row.problems.push(format!("{err:#}")) }
    }
    let kept = (|| -> Result<()> {
        store.db.execute("UPDATE import_batches SET fetched = fetched + 1, added = added + ?2, skipped = skipped + ?3 WHERE id = ?1", params![run.batch, row.added as i64, (!row.added && (row.in_trash || row.paper_id.is_some())) as i64])?;
        if row.added && let Some(id) = &row.paper_id {
            store.db.execute("INSERT OR IGNORE INTO batch_papers(batch_id, paper_id) VALUES (?1, ?2)", [&run.batch, id])?;
        }
        let state = match &row.paper_id {
            Some(_) => HELD,
            None if row.in_trash => LEFT,
            None => FAILED,
        };
        let paper_id = row.paper_id.clone().unwrap_or_default();
        seen.came.extend(row.came.iter().cloned());
        seen.files = clean_strings(seen.files.iter().chain(&row.file_ids));
        store.keep_zotero_link(&run.source, &item, &Link { paper_id, state: state.into(), seen }, if row.added { &run.batch } else { "" })
    })();
    if let Err(err) = kept { row.problems.push(format!("{err:#}")) }
    row
}

/// The paper as the library would hold it, which is how what is here is compared with what is there.
fn normal(paper: &Paper) -> Paper {
    let mut paper = paper.clone();
    paper.normalize();
    paper
}

/// What `look` holds a database against. Raise it when it looks at more: a database it had found nothing in is then
/// read once more. 2: the annotations.
const LOOKING: &str = "2";

/// The files of a database as they are: each one's size and the time it was written.
fn stamp(path: &Path) -> String {
    std::iter::once(LOOKING.to_string()).chain(["", "-wal", "-journal"].iter().map(|tail| {
        let Ok(meta) = std::fs::metadata(beside(path, tail)) else { return "-".to_string() };
        let at = meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |at| at.as_nanos());
        format!("{}:{at}", meta.len())
    })).collect::<Vec<_>>().join(" ")
}

fn beside(path: &Path, tail: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(tail);
    PathBuf::from(name)
}

/// A copy of the database, gone again when it is let go of.
pub(super) struct Copied { dir: PathBuf, db: Option<Connection> }

impl Copied {
    pub(super) fn db(&self) -> &Connection { self.db.as_ref().expect("open until it is dropped") }
}

impl Drop for Copied {
    fn drop(&mut self) {
        // Closed before it is removed, for Windows.
        self.db.take();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The database with what lies beside it, copied while nobody wrote: SQLite then makes of the copy what it would make
/// of the original after a power cut, the last transaction that was finished. With the `stamp` of what was copied.
pub(super) fn copied(path: &Path) -> std::result::Result<(Copied, String), Why> {
    // Not there, or not to be read at all: said at once, before a folder is made for it.
    if !path.is_file() { return Err(Why::Missing) }
    for wait in [0, 300, 1200] {
        std::thread::sleep(Duration::from_millis(wait));
        let before = stamp(path);
        let mut copy = Copied { dir: std::env::temp_dir().join(new_id("wisp-zotero")), db: None };
        let target = copy.dir.join("zotero.sqlite");
        let written = std::fs::create_dir_all(&copy.dir).and_then(|()| std::fs::copy(path, &target)).and_then(|_| {
            for tail in ["-wal", "-journal"] {
                if beside(path, tail).is_file() { std::fs::copy(beside(path, tail), beside(&target, tail))?; }
            }
            Ok(())
        });
        if stamp(path) != before { continue }
        written.map_err(|err| match err.raw_os_error() {
            // Windows: another process has the file, or a part of it, to itself.
            Some(32 | 33) if cfg!(windows) => Why::Held,
            _ if path.is_file() => Why::Unreadable(err.to_string()),
            _ => Why::Missing,
        })?;
        copy.db = Some(Connection::open(&target).map_err(|err| Why::Unreadable(err.to_string()))?);
        return Ok((copy, before))
    }
    Err(Why::Busy)
}

/// What changed in the databases of this library since they were last dealt with. One that has not been written since a
/// look found nothing is not read, unless the person asked (`asked`). A database that cannot be read is named in
/// `unread` and stops nothing. What needs no word of the person's is noted: a change made on both sides alike, an item
/// that is a paper here already.
pub fn look(store: &mut Store, asked: bool) -> Result<Look> {
    let mut found = Look::default();
    for source in store.zotero_sources()? {
        if source.path.as_os_str().is_empty() || !source.path.is_file() {
            found.unread.push((source.path, Why::Missing));
            continue
        }
        if !asked && !source.stamp.is_empty() && source.stamp == stamp(&source.path) { continue }
        let (copy, stamp) = match copied(&source.path) {
            Ok(copied) => copied,
            Err(why) => { found.unread.push((source.path, why)); continue }
        };
        let now = match read_now(store, copy.db(), &source) {
            Ok(now) => now,
            Err(err) => { found.unread.push((source.path, Why::Unreadable(format!("{err:#}")))); continue }
        };
        drop(copy);
        let before = (found.new.len(), found.changed.len());
        compare(store, &source, now, &mut found)?;
        let stamp = if before == (found.new.len(), found.changed.len()) { stamp } else { String::new() };
        if stamp != source.stamp { store.db.execute("UPDATE zotero_sources SET stamp = ?2 WHERE id = ?1", [&source.id, &stamp])?; }
    }
    Ok(found)
}

/// The items asked for and those known already, as they are now.
struct Now {
    entries: Vec<Entry>,
    /// Those in what was asked for: only they can be new.
    asked: HashSet<Item>,
    /// All there are.
    items: HashSet<Item>,
    links: HashMap<Item, Link>,
}

fn read_now(store: &Store, db: &Connection, source: &Source) -> Result<Now> {
    let links = store.zotero_links(&source.id)?;
    let (tree, owners) = (Tree::read(db)?, owners(db)?);
    let owner = |library: i64| owners.get(&library).map_or("", |(owner, _)| owner.as_str());
    // A collection that is gone asks for nothing: never for the whole library.
    let picked: Vec<i64> = tree.nodes.iter().filter(|(_, node)| source.scopes.iter().any(|scope| !scope.collection.is_empty() && scope.collection == node.key && scope.library == owner(node.library))).map(|(id, _)| *id).collect();
    let picked = tree.items(&picked);
    let mut ids = db.prepare(&format!("SELECT i.itemID, i.libraryID, i.key {}", super::ITEMS))?;
    let ids = ids.query_map([None::<i64>], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let (mut wanted, mut asked) = (BTreeSet::new(), HashSet::new());
    for (id, library, key) in ids {
        let item = Item { library: owner(library).to_string(), key };
        let within = picked.contains(&id) || source.scopes.iter().any(|scope| scope.collection.is_empty() && (scope.library.is_empty() || scope.library == item.library));
        if within || links.contains_key(&item) { wanted.insert(id); }
        if within { asked.insert(item); }
    }
    Ok(Now { entries: read_items(db, &tree, folder(&source.path), None, Some(&wanted))?.entries, asked, items: every_item(db)?, links })
}

fn compare(store: &mut Store, source: &Source, now: Now, found: &mut Look) -> Result<()> {
    let papers: HashMap<String, Paper> = store.papers_with_inbox()?.into_iter().map(|paper| (paper.id.clone(), paper)).collect();
    let mut noted: Vec<(Item, Link)> = vec![];
    // Two records of one paper in Zotero are one paper here. When one of them goes, by 合并条目 or by hand, the paper
    // has not gone from Zotero: the record that stays speaks for it.
    let mut left: HashMap<&str, Vec<(&Item, &Link)>> = HashMap::new();
    for (item, link) in now.links.iter().filter(|(item, link)| link.state == HELD && !now.items.contains(item)) { left.entry(&link.paper_id).or_default().push((item, link)) }
    let mut alive: HashSet<String> = now.links.iter().filter(|(item, link)| link.state == HELD && now.items.contains(item)).map(|(_, link)| link.paper_id.clone()).collect();
    for entry in now.entries {
        let there = normal(&entry.paper);
        let link = match now.links.get(&entry.item) {
            Some(link) => link.clone(),
            None if !now.asked.contains(&entry.item) => continue,
            None => {
                let held = store.existing_paper(&there)?;
                // Not here, or waiting in the inbox of a search, which an import lets in.
                let Some(id) = held.filter(|id| !store.in_inbox(id).unwrap_or(false)) else {
                    found.new.push(Fresh { source: source.id.clone(), entry });
                    continue
                };
                // A paper that came another way: its record is the library's own, as an import leaves it, and its PDF
                // is worth a word only when the library has none.
                let mut seen = Seen::of(&there, &entry.pdfs);
                let state = if papers.contains_key(&id) { HELD } else { LEFT };
                if papers.get(&id).is_some_and(|paper| !matches!(paper.fulltext.as_str(), "stored" | "textless")) { seen.pdfs.clear() }
                let link = Link { paper_id: id, state: state.into(), seen };
                noted.push((entry.item.clone(), link.clone()));
                if link.state == HELD { alive.insert(link.paper_id.clone()); }
                link
            }
        };
        if link.state == FAILED && !link.seen.same_record(&Seen::of(&there, &[])) {
            found.new.push(Fresh { source: source.id.clone(), entry });
            continue
        }
        if link.state != HELD { continue }
        // In the trash, or gone from the library: nothing to bring up to date, and not a new paper either.
        let Some(paper) = papers.get(&link.paper_id) else { continue };
        let mut seen = link.seen.clone();
        match seen.reading {
            READING => {}
            // What reads differently since: the lines of a note and what of Extra is one, a Chinese name, where a preprint is.
            1 => {
                for key in ["notes", "authors", "journal"] {
                    let (here, now) = (value(paper, key), value(&there, key));
                    // Said anew only by the new reading, or changed here and nobody can tell: as it reads now. Else Zotero changed it.
                    let changed = seen.holds_as_before(key, &here) && !same_reading(key, &here, &now, &there);
                    seen.set(key, if changed { &here } else { &now });
                }
                seen.reading = READING;
            }
            _ => seen = Seen { pdfs: seen.pdfs, files: seen.files, came: seen.came, stamps: seen.stamps, marks: seen.marks, ..Seen::of(&there, &[]) },
        }
        for (item, gone) in left.get(link.paper_id.as_str()).into_iter().flatten() { fold(&mut seen, item, &gone.seen, paper, &there) }
        let changed = differences(store, source, paper, &there, &entry, &mut seen)?;
        if seen != link.seen { noted.push((entry.item.clone(), Link { seen, ..link })) }
        if !changed.keys().is_empty() { found.changed.push(changed) }
    }
    for (item, link) in &now.links {
        if link.state == HELD && !now.items.contains(item) && !alive.contains(&link.paper_id) && let Some(paper) = papers.get(&link.paper_id) { found.gone.push((paper.id.clone(), paper.title.clone())) }
    }
    found.gone.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    found.gone.dedup();
    for (item, link) in noted { store.keep_zotero_link(&source.id, &item, &link, "")? }
    Ok(())
}

/// Whether what the first reading made of a field (`before`) and what this one makes of it (`now`) can be the same words in Zotero.
fn same_reading(key: &str, before: &str, now: &str, there: &Paper) -> bool {
    match key {
        // The note itself, without what followed of Extra.
        "notes" => {
            let own = |text: &str| print_of(key, text.split("Zotero Extra：").next().unwrap_or(""));
            own(before) == own(now)
        }
        // `三 张` is `张三` now.
        "authors" => {
            let letters = |text: &str| { let mut all: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect(); all.sort_unstable(); all };
            letters(before) == letters(now)
        }
        // A preprint, a thesis or a report had no journal.
        _ => before == now || before.is_empty() && there.publication_status != "published",
    }
}

/// `item` has gone from Zotero and its paper has another record there, which had been seen as `seen`. What the paper
/// still holds of the one that went was Zotero's too, not the person's: where the other says something else, that is a
/// change of Zotero's. Once for each that goes, so that what is then ignored stays ignored.
fn fold(seen: &mut Seen, item: &Item, gone: &Seen, paper: &Paper, there: &Paper) {
    let name = format!("{}/{}", item.library, item.key);
    if gone.reading == 0 || seen.merged.contains(&name) { return }
    // One that leaves a field empty says nothing about it.
    for (key, _) in FIELDS.iter().filter(|(key, _)| !value(there, key).is_empty()) {
        let here = value(paper, key);
        if gone.holds(key, &here) || gone.reading < READING && gone.holds_as_before(key, &here) { seen.set(key, &here) }
    }
    seen.tags = clean_strings(seen.tags.iter().chain(&gone.tags));
    // Its files went over to the record that stays.
    seen.pdfs = clean_strings(seen.pdfs.iter().chain(&gone.pdfs));
    seen.files = clean_strings(seen.files.iter().chain(&gone.files));
    for (key, file) in &gone.came { seen.came.entry(key.clone()).or_insert_with(|| file.clone()); }
    for (key, met) in &gone.marks { seen.marks.entry(key.clone()).or_insert_with(|| met.clone()); }
    for (key, stamp) in &gone.stamps { seen.stamps.entry(key.clone()).or_insert_with(|| stamp.clone()); }
    seen.merged.push(name);
}

/// The paragraphs of `there` that `here` does not say, put after it; `None` when it says them all.
fn joined(here: &str, there: &str) -> Option<String> {
    let more: Vec<&str> = there.split("\n\n").map(str::trim).filter(|part| !part.is_empty() && !here.contains(part)).collect();
    (!more.is_empty()).then(|| format!("{here}\n\n{}", more.join("\n\n")))
}

/// What Zotero changed of a paper and the paper does not have. A change the paper has already goes into `seen`.
fn differences(store: &Store, source: &Source, paper: &Paper, there: &Paper, entry: &Entry, seen: &mut Seen) -> Result<Changed> {
    let mut fields = vec![];
    for (key, _) in FIELDS {
        let (here, now) = (value(paper, key), value(there, key));
        if seen.holds(key, &now) { continue }
        let edited = !seen.holds(key, &here);
        // Notes written in on both sides: what the person wrote stays, and only what it lacks is added.
        let both = key == "notes" && edited && !here.is_empty();
        let becomes = if both { joined(&here, &now) } else { (here != now).then(|| now.clone()) };
        match becomes {
            Some(there) => fields.push(Field { key, here, there, edited, joined: both }),
            None => seen.set(key, &now),
        }
    }
    let tags_added: Vec<String> = there.tags.iter().filter(|tag| !seen.tags.contains(tag) && !paper.tags.contains(tag)).cloned().collect();
    let tags_removed: Vec<String> = seen.tags.iter().filter(|tag| !there.tags.contains(tag) && paper.tags.contains(tag)).cloned().collect();
    if tags_added.is_empty() && tags_removed.is_empty() { seen.tags = there.tags.clone() }
    let (mut pdfs, mut replaced) = (vec![], vec![]);
    let files = if entry.pdfs.is_empty() { vec![] } else { store.paper_files(&paper.id)? };
    for pdf in &entry.pdfs {
        // One not downloaded, or that cannot be read, is no news yet.
        let Ok(path) = &pdf.file else { continue };
        let known = seen.pdfs.contains(&pdf.key);
        if known && seen.stamps.get(&pdf.key).is_some_and(|stamp| *stamp == file_stamp(path)) { continue }
        // The file it became. An import from before that was written down leaves it to be told by the file's name.
        let became = match seen.came.get(&pdf.key) {
            Some(id) => files.iter().find(|file| file.id == *id),
            None => files.iter().find(|file| seen.files.contains(&file.id) && path.file_name().is_some_and(|name| *name.to_string_lossy() == *file.title)),
        };
        if known {
            let as_large = |file: &PaperFile| std::fs::metadata(path).is_ok_and(|meta| meta.len() == file.size_bytes);
            // The person took the file away or put another in its place: theirs to say. And of an old import, the same size is the same file.
            if became.is_none_or(|file| !seen.stamps.contains_key(&pdf.key) && as_large(file)) { seen.met([pdf]); continue }
        }
        match store.paper_holding(path) {
            Ok(Some(holder)) if holder == paper.id => seen.met([pdf]),
            Ok(_) => match became.filter(|_| known) {
                Some(file) => replaced.push(Replaced { pdf: pdf.clone(), file: file.id.clone(), marked: marked(store, &paper.id, &file.id)? }),
                None => pdfs.push(pdf.clone()),
            },
            Err(_) => {}
        }
    }
    // Those of a file that is news itself come with it.
    let coming: HashSet<&str> = pdfs.iter().chain(replaced.iter().map(|one| &one.pdf)).map(|pdf| pdf.key.as_str()).collect();
    let marks = marks::news(store, &paper.id, &entry.pdfs, &coming, seen)?;
    Ok(Changed { source: source.id.clone(), item: entry.item.clone(), paper_id: paper.id.clone(), title: paper.title.clone(), fields, tags_added, tags_removed, pdfs, replaced, marks, there: there.clone() })
}

/// Whether the person wrote in a file or cut something out of it, here: what came from Zotero is there still.
fn marked(store: &Store, paper: &str, file: &str) -> Result<bool> {
    if store.has_own_marks(paper, file)? { return Ok(true) }
    for table in ["figures", "excerpts"] {
        if store.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE resource_id = ?1)"), [file], |r| r.get::<_, bool>(0))? { return Ok(true) }
    }
    Ok(false)
}

/// Write what the person chose (`keys`) of a change into the paper. A field that is no longer what they were shown is
/// left as it is, said in the row, and shown with its new value by the next look.
pub fn update(store: &mut Store, changed: &Changed, keys: &[&'static str]) -> (Row, Done) {
    let mut row = Row { title: changed.title.clone(), paper_id: Some(changed.paper_id.clone()), ..Default::default() };
    let mut done = Done { paper_id: changed.paper_id.clone(), item: changed.item.clone(), source: changed.source.clone(), ..Default::default() };
    let result = (|| -> Result<()> {
        let Some(link) = store.zotero_link(&changed.source, &changed.item)?.filter(|link| link.paper_id == changed.paper_id) else { bail!("这篇文献和 Zotero 条目的对应已经不在了，请重新查看更新。") };
        if store.in_trash(&changed.paper_id)? { bail!("这篇文献已经在回收站里，没有写入。") }
        done.seen = link.seen.clone();
        let mut seen = link.seen.clone();
        let mut paper = store.get_paper(&changed.paper_id)?;
        let before = paper.clone();
        let mut wrote = vec![];
        for field in changed.fields.iter().filter(|field| keys.contains(&field.key)) {
            if value(&paper, field.key) != field.here {
                let name = FIELDS.iter().find(|(key, _)| *key == field.key).map_or(field.key, |(_, name)| *name);
                row.problems.push(format!("{name}在查看之后又被改过，没有写入。"));
                continue
            }
            if field.joined { paper.notes = field.there.clone() } else { copy(&mut paper, &changed.there, field.key) }
            seen.set(field.key, &value(&changed.there, field.key));
            wrote.push(field.key);
        }
        if keys.contains(&TAGS) && changed.keys().contains(&TAGS) {
            paper.tags.retain(|tag| !changed.tags_removed.contains(tag));
            paper.tags = clean_strings(paper.tags.iter().chain(&changed.tags_added));
            seen.tags = changed.there.tags.clone();
            wrote.push(TAGS);
        }
        if !wrote.is_empty() {
            store.save_paper(&mut paper)?;
            row.updated = wrote.iter().map(|key| key.to_string()).collect();
            done.record = Some((before, paper));
            done.keys = wrote;
        }
        if keys.contains(&PDFS) {
            let had: HashSet<String> = store.paper_files(&changed.paper_id)?.into_iter().map(|file| file.id).collect();
            attach(store, &changed.paper_id, changed.pdfs.clone(), &mut row, Some((&mut seen, "")))?;
            done.files = row.file_ids.iter().filter(|id| !had.contains(*id)).cloned().collect();
            for one in &changed.replaced { replace(store, &changed.paper_id, one, &mut seen, &mut row, &mut done) }
            if !done.files.is_empty() || !done.swapped.is_empty() { row.updated.push(PDFS.into()) }
            // One that could not be copied is still to be had.
            let met = |pdf: &&Pdf| row.came.iter().any(|(key, _)| *key == pdf.key) || pdf.file.is_err();
            seen.met(changed.pdfs.iter().chain(changed.replaced.iter().map(|one| &one.pdf)).filter(met));
            seen.came.extend(row.came.iter().cloned());
            seen.files = clean_strings(seen.files.iter().chain(&row.file_ids));
        }
        if keys.contains(&MARKS) {
            for news in &changed.marks {
                match marks::take(store, &changed.paper_id, news, &mut seen, &mut done.marks) {
                    Ok(count) => row.marks_added += count,
                    Err(err) => row.problems.push(format!("PDF 里的批注没有带过来：{err:#}")),
                }
            }
            if !done.marks.is_empty() { row.updated.push(MARKS.into()) }
        }
        store.keep_zotero_link(&changed.source, &changed.item, &Link { seen, ..link }, "")
    })();
    if let Err(err) = result { row.problems.push(format!("{err:#}")) }
    (row, done)
}

/// The file an attachment holds now in place of the one it became here (`Store::swap_file`), or beside it when the person marked that one.
fn replace(store: &mut Store, paper: &str, one: &Replaced, seen: &mut Seen, row: &mut Row, done: &mut Done) {
    let result = (|| -> Result<()> {
        let path = one.pdf.file.clone().map_err(anyhow::Error::msg)?;
        let old = store.paper_files(paper)?.into_iter().find(|file| file.id == one.file);
        // Asked again: it may have been marked since the list was shown.
        let mut after = seen.clone();
        marks::loosen(store, paper, &one.pdf, &mut after)?;
        let (new, embedded) = match old.filter(|_| !marked(store, paper, &one.file).unwrap_or(true)) {
            Some(old) => {
                let (marks, former) = (store.pdf_annotations(paper, &old.id)?, store.former_of(&old.id)?);
                let (new, embedded) = marks::swap(store, &old.id, &path)?;
                let aside = Path::new(&old.local_path).file_name().map(|name| store.root().join("removed").join(name)).unwrap_or_default();
                done.swapped.push(Swapped { new: new.id.clone(), old, aside, former, marks });
                (new, embedded)
            }
            None => {
                let (new, embedded) = marks::copy(store, paper, &path, "supplement")?;
                done.files.push(new.id.clone());
                (new, embedded)
            }
        };
        *seen = after;
        match marks::put(store, paper, &new, &one.pdf, embedded, seen, "") {
            Ok(count) => row.marks_added += count,
            Err(err) => row.problems.push(format!("PDF 里的批注没有带过来：{err:#}")),
        }
        row.files_added += 1;
        row.came.push((one.pdf.key.clone(), new.id.clone()));
        row.file_ids.push(new.id);
        Ok(())
    })();
    if let Err(err) = result { row.problems.push(format!("{err:#}")) }
}

/// Not to be told of again: these items, unless they are asked for by an import, and these fields of papers, until
/// Zotero changes them once more. Nothing of the library's papers changes.
pub fn ignore(store: &mut Store, new: &[Fresh], changed: &[(Changed, Vec<&'static str>)]) -> Result<()> {
    for fresh in new {
        let seen = Seen::of(&normal(&fresh.entry.paper), &fresh.entry.pdfs);
        store.keep_zotero_link(&fresh.source, &fresh.entry.item, &Link { paper_id: String::new(), state: LEFT.into(), seen }, "")?;
    }
    for (changed, keys) in changed {
        let Some(mut link) = store.zotero_link(&changed.source, &changed.item)? else { continue };
        for key in keys {
            match *key {
                TAGS => link.seen.tags = changed.there.tags.clone(),
                MARKS => for news in &changed.marks { news.pass(&mut link.seen) },
                PDFS => link.seen.met(changed.pdfs.iter().chain(changed.replaced.iter().map(|one| &one.pdf))),
                key => link.seen.set(key, &value(&changed.there, key)),
            }
        }
        store.keep_zotero_link(&changed.source, &changed.item, &link, "")?;
    }
    Ok(())
}

/// Take back what `update` wrote, the last first: each field that still holds what was written gets back what it held,
/// each tag and each file goes the way it came (a file to `removed/`), and what had been seen of the item is again what
/// it was. What was changed since is the person's and stays. How many papers were put back.
pub fn undo(store: &mut Store, done: &[Done]) -> Result<usize> {
    let mut back = 0;
    for done in done.iter().rev().filter(|done| !done.is_empty()) {
        let Ok(mut paper) = store.get_paper(&done.paper_id) else { continue };
        if let Some((before, after)) = &done.record {
            for key in &done.keys {
                if *key == TAGS {
                    paper.tags.retain(|tag| before.tags.contains(tag) || !after.tags.contains(tag));
                    paper.tags = clean_strings(paper.tags.iter().chain(before.tags.iter().filter(|tag| !after.tags.contains(tag))));
                } else if value(&paper, key) == value(after, key) { copy(&mut paper, before, key) }
            }
            store.save_paper(&mut paper)?;
        }
        let link = store.zotero_link(&done.source, &done.item)?;
        let now = link.as_ref().map(|link| link.seen.clone()).unwrap_or_default();
        let mut seen = done.seen.clone();
        for file in &done.files {
            // A PDF written in since stays with what was written.
            if marked(store, &done.paper_id, file)? { now.keep_marks_of(&mut seen, file, store, &done.paper_id)? } else { store.remove_file(file)? }
        }
        for Swapped { new, old, aside, former, marks } in &done.swapped {
            if !aside.is_file() || marked(store, &done.paper_id, new)? || !store.paper_files(&done.paper_id)?.iter().any(|file| file.id == *new) { now.keep_marks_of(&mut seen, new, store, &done.paper_id)?; continue }
            let back = store.swap_file(new, aside)?;
            store.db.execute("UPDATE resources SET title = ?2 WHERE id = ?1", [&back.id, &old.title])?;
            store.hold_former(&back.id, former)?;
            for mark in marks { store.restore_pdf_annotation(&Annotation { resource_id: back.id.clone(), ..mark.clone() })? }
            for id in seen.came.values_mut().chain(&mut seen.files) { if *id == old.id { *id = back.id.clone() } }
        }
        marks::give_back(store, &done.paper_id, &done.marks, &now, &mut seen)?;
        if let Some(link) = link { store.keep_zotero_link(&done.source, &done.item, &Link { seen, ..link }, "")? }
        store.db.execute("UPDATE zotero_sources SET stamp = '' WHERE id = ?1", [&done.source])?;
        back += 1;
    }
    Ok(back)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zotero::tests::Fixture;
    use crate::zotero::read;

    /// The two items of the fixture imported into a new library: 「Root atlas」 with its PDF, and the group's preprint.
    fn imported(fixture: &Fixture) -> (Store, Run) {
        let mut store = Store::in_memory(&fixture.root.join("library")).unwrap();
        let run = import(&mut store, fixture, None, &[]);
        (store, run)
    }

    fn import(store: &mut Store, fixture: &Fixture, library: Option<i64>, collections: &[i64]) -> Run {
        let mut imported = read(&fixture.path(), library, collections).unwrap();
        let entries = std::mem::take(&mut imported.entries);
        let run = begin(store, &imported).unwrap();
        for entry in entries { take(store, &run, entry); }
        run
    }

    fn titles(look: &Look) -> Vec<&str> { look.new.iter().map(|fresh| fresh.entry.paper.title.as_str()).collect() }

    fn by_title(store: &Store, title: &str) -> Paper { store.list_papers().unwrap().into_iter().find(|paper| paper.title == title).unwrap() }

    /// An article `id` with this title, in the person's own library and in this collection.
    fn add(fixture: &Fixture, id: i64, title: &str, collection: i64) {
        fixture.db.execute_batch(&format!("INSERT INTO items VALUES({id}, 1, 1, 'NEWITEM{id}'); INSERT INTO itemDataValues VALUES({id}, '{title}'); INSERT INTO itemData VALUES({id}, 101, {id}); INSERT INTO collectionItems VALUES({collection}, {id});")).unwrap();
    }

    #[test]
    fn nothing_is_said_until_zotero_changes() {
        let fixture = Fixture::new();
        let (mut store, _) = imported(&fixture);
        for asked in [false, true] {
            let look = look(&mut store, asked).unwrap();
            assert!(look.is_empty() && look.gone.is_empty() && look.unread.is_empty());
        }
        let source = &store.zotero_sources().unwrap()[0];
        assert_eq!((source.path.clone(), source.scopes.clone()), (fixture.path(), vec![Scope::default()]));
        // Nothing found: the same files are not read again. A look that finds something is made again at the next opening.
        assert_eq!(source.stamp, stamp(&fixture.path()));
        add(&fixture, 20, "Leaf atlas", 5);
        assert_eq!(titles(&look(&mut store, false).unwrap()), ["Leaf atlas"]);
        assert_eq!(titles(&look(&mut store, false).unwrap()), ["Leaf atlas"]);
        // A library no import from Zotero was made into asks nothing.
        let mut other = Store::in_memory(&fixture.root.join("other")).unwrap();
        assert!(look(&mut other, true).unwrap().is_empty() && other.zotero_sources().unwrap().is_empty());
    }

    #[test]
    fn new_items_are_those_of_what_was_imported() {
        let fixture = Fixture::new();
        let mut store = Store::in_memory(&fixture.root.join("library")).unwrap();
        import(&mut store, &fixture, None, &[2]);
        assert_eq!(store.zotero_sources().unwrap()[0].scopes, [Scope { library: "user".into(), collection: "COLROOT1".into(), name: "植物/根".into() }]);
        add(&fixture, 20, "Elsewhere", 5);
        add(&fixture, 21, "Root hairs", 2);
        assert_eq!(titles(&look(&mut store, false).unwrap()), ["Root hairs"]);
        // A second collection is looked after with the first, a whole library takes the place of its collections, and
        // one asked for afterwards adds nothing.
        import(&mut store, &fixture, None, &[4]);
        let names = |store: &Store| store.zotero_sources().unwrap()[0].scopes.iter().map(|scope| scope.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&store), ["植物/根", "Lab shelf"]);
        import(&mut store, &fixture, Some(1), &[]);
        import(&mut store, &fixture, None, &[1]);
        assert_eq!(names(&store), ["Lab shelf", "我的文库"]);
        // A collection deleted in Zotero asks for nothing, not for everything.
        let mut narrow = Store::in_memory(&fixture.root.join("narrow")).unwrap();
        import(&mut narrow, &fixture, None, &[5]);
        fixture.db.execute_batch("DELETE FROM collectionItems WHERE collectionID = 5; DELETE FROM collections WHERE collectionID = 5;").unwrap();
        add(&fixture, 22, "Anything", 2);
        let found = look(&mut narrow, false).unwrap();
        assert!(found.new.is_empty());
        // The paper that was in it has lost the collection's tag there.
        assert_eq!((found.changed.len(), found.changed[0].tags_removed.clone()), (1, vec!["Zotero/植物/叶".to_string()]));
    }

    #[test]
    fn changes_are_shown_field_by_field_and_written_only_as_chosen() {
        let fixture = Fixture::new();
        let (mut store, _) = imported(&fixture);
        // Here: the journal is put right, a tag and a note added. There: title, journal, tags, note and a PDF.
        let mut paper = by_title(&store, "Root atlas");
        paper.journal = "The Plant Journal".into();
        paper.tags.push("必读".into());
        paper.notes.push_str("\n\nMine");
        store.save_paper(&mut paper).unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        std::fs::create_dir_all(fixture.root.join("storage/PDFKEY02")).unwrap();
        std::fs::write(fixture.root.join("storage/PDFKEY02/new.pdf"), b"%PDF-1.4 another").unwrap();
        fixture.db.execute_batch("
            INSERT INTO itemDataValues VALUES(30, 'Root atlas, corrected'), (31, 'Plant J.');
            UPDATE itemData SET valueID = 30 WHERE itemID = 1 AND fieldID = 101;
            UPDATE itemData SET valueID = 31 WHERE itemID = 1 AND fieldID = 104;
            DELETE FROM itemData WHERE itemID = 1 AND fieldID = 107;
            INSERT INTO tags VALUES(2, '发育'); UPDATE itemTags SET tagID = 2;
            INSERT INTO items VALUES(31, 2, 1, 'NOTE0002'), (32, 3, 1, 'PDFKEY02');
            INSERT INTO itemNotes VALUES(31, 1, '<p>From Zotero</p>');
            INSERT INTO itemAttachments VALUES(32, 1, 0, 'application/pdf', 'storage:new.pdf');
        ").unwrap();
        let found = look(&mut store, false).unwrap();
        assert!(found.new.is_empty() && found.changed.len() == 1);
        let changed = &found.changed[0];
        let field = |key: &str| changed.fields.iter().find(|field| field.key == key).unwrap();
        assert_eq!(changed.keys(), ["title", "journal", "url", "notes", TAGS, PDFS]);
        assert_eq!((field("title").here.as_str(), field("title").there.as_str(), field("title").edited), ("Root atlas", "Root atlas, corrected", false));
        assert_eq!((field("journal").here.as_str(), field("journal").there.as_str(), field("journal").edited), ("The Plant Journal", "Plant J.", true));
        assert_eq!((changed.tags_added.clone(), changed.tags_removed.clone()), (vec!["发育".to_string()], vec!["单细胞".to_string()]));
        // The person's note stays before what is new in Zotero's.
        assert!(field("notes").joined && field("notes").there.contains("Mine\n\nFrom Zotero") && field("notes").there.starts_with("Keep & compare"));
        // Neither what was changed here nor an emptied field is chosen unasked.
        assert_eq!(changed.suggested(), ["title", TAGS, PDFS]);

        let (row, done) = update(&mut store, changed, &changed.suggested());
        assert!(row.problems.is_empty(), "{:?}", row.problems);
        assert_eq!((row.updated.clone(), row.files_added), (vec!["title".to_string(), "tags".to_string(), "pdfs".to_string()], 1));
        let now = store.get_paper(&paper.id).unwrap();
        assert_eq!((now.title.as_str(), now.journal.as_str(), now.url.as_str()), ("Root atlas, corrected", "The Plant Journal", "https://example.org/paper"));
        assert_eq!(now.tags, ["Zotero/植物/根", "必读", "发育"]);
        assert_eq!(store.paper_files(&paper.id).unwrap().len(), 2);
        // What was not chosen is still there to choose, until it is ignored.
        let rest = look(&mut store, false).unwrap();
        assert_eq!(rest.changed[0].keys(), ["journal", "url", "notes"]);
        ignore(&mut store, &[], &[(rest.changed[0].clone(), rest.changed[0].keys())]).unwrap();
        assert!(look(&mut store, false).unwrap().is_empty());
        assert_eq!(store.get_paper(&paper.id).unwrap().journal, "The Plant Journal");
        fixture.db.execute_batch("UPDATE itemDataValues SET value = 'Plant Journal 2' WHERE valueID = 31").unwrap();
        assert_eq!(look(&mut store, false).unwrap().changed[0].keys(), ["journal"]);

        assert_eq!(undo(&mut store, &[done]).unwrap(), 1);
        let back = store.get_paper(&paper.id).unwrap();
        assert_eq!((back.title.as_str(), back.tags.iter().collect::<BTreeSet<_>>()), ("Root atlas", paper.tags.iter().collect()));
        assert_eq!(store.paper_files(&paper.id).unwrap().len(), 1);
        assert!(look(&mut store, false).unwrap().changed[0].keys().contains(&"title"));
    }

    fn files(store: &Store, paper: &str) -> Vec<(String, String, Vec<u8>)> {
        store.paper_files(paper).unwrap().into_iter().map(|file| { let bytes = std::fs::read(store.file_path(&file)).unwrap(); (file.kind, file.title, bytes) }).collect()
    }

    #[test]
    fn a_pdf_replaced_in_zotero_takes_the_old_ones_place() {
        let fixture = Fixture::new();
        let (mut store, _) = imported(&fixture);
        let paper = by_title(&store, "Root atlas").id;
        let there = fixture.root.join("storage/PDFKEY01/研究.pdf");
        // Written again with the same bytes, as a sync does: no news.
        std::fs::write(&there, b"%PDF-1.4 fixture attachment").unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        std::fs::write(&there, b"%PDF-1.4 the published version").unwrap();
        let found = look(&mut store, true).unwrap();
        assert_eq!((found.changed.len(), found.changed[0].keys(), found.changed[0].suggested(), found.changed[0].replaced[0].marked), (1, vec![PDFS], vec![PDFS], false));
        let (row, done) = update(&mut store, &found.changed[0], &[PDFS]);
        assert_eq!((row.problems.len(), row.files_added, row.updated.clone()), (0, 1, vec![PDFS.to_string()]));
        assert_eq!(files(&store, &paper), [("fulltext".to_string(), "研究.pdf".to_string(), b"%PDF-1.4 the published version".to_vec())]);
        assert!(look(&mut store, true).unwrap().is_empty());
        // Taken back, it is the file it was, under the name it had, and Zotero's is offered again.
        assert_eq!(undo(&mut store, &[done]).unwrap(), 1);
        assert_eq!(files(&store, &paper), [("fulltext".to_string(), "研究.pdf".to_string(), b"%PDF-1.4 fixture attachment".to_vec())]);
        let found = look(&mut store, true).unwrap();
        assert_eq!(found.changed[0].replaced.len(), 1);
        // Not wanted: not told of again until it is another file once more.
        ignore(&mut store, &[], &[(found.changed[0].clone(), vec![PDFS])]).unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        std::fs::write(&there, b"%PDF-1.4 a third one, with a correction").unwrap();
        // One the person marked stays, and the new one is put beside it.
        let file = store.paper_files(&paper).unwrap().remove(0).id;
        store.db.execute("INSERT INTO figures(id, paper_id, resource_id, page, local_path, added_at, updated_at) VALUES ('F1', ?1, ?2, 1, 'x', '', '')", [&paper, &file]).unwrap();
        let found = look(&mut store, true).unwrap();
        assert!(found.changed[0].replaced[0].marked);
        let (_, done) = update(&mut store, &found.changed[0], &[PDFS]);
        assert_eq!(files(&store, &paper).into_iter().map(|(kind, _, bytes)| (kind, bytes.len())).collect::<Vec<_>>(), [("fulltext".to_string(), 27), ("supplement".to_string(), 39)]);
        assert!(look(&mut store, true).unwrap().is_empty());
        undo(&mut store, &[done]).unwrap();
        assert_eq!(files(&store, &paper).len(), 1);
        // The person took the file away: what becomes of it in Zotero is no news.
        store.remove_file(&file).unwrap();
        std::fs::write(&there, b"%PDF-1.4 a fourth").unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
    }

    #[test]
    fn records_merged_in_zotero_are_still_there() {
        let fixture = Fixture::new();
        // The same paper twice in Zotero: item 1 and a poorer record of it, one paper here.
        fixture.db.execute_batch("INSERT INTO items VALUES(40, 1, 1, 'TWIN0001'); INSERT INTO itemDataValues VALUES(40, 'Root atlas (epub ahead)'); INSERT INTO itemData VALUES(40, 101, 40), (40, 102, 2);").unwrap();
        let (mut store, _) = imported(&fixture);
        let paper = by_title(&store, "Root atlas");
        assert!(look(&mut store, true).unwrap().is_empty());
        // Merged into the poorer one, which gets the note, the PDF and a tag; the person had renamed one tag meanwhile.
        fixture.db.execute_batch("INSERT INTO deletedItems VALUES(1); UPDATE itemNotes SET parentItemID = 40, note = '<p>Keep &amp; compare</p><p>Again</p>' WHERE itemID = 2; UPDATE itemAttachments SET parentItemID = 40 WHERE itemID = 3; INSERT INTO tags VALUES(3, 'single cell'); INSERT INTO itemTags VALUES(40, 3);").unwrap();
        let found = look(&mut store, true).unwrap();
        assert!(found.gone.is_empty(), "{:?}", found.gone);
        let changed = &found.changed[0];
        assert_eq!((found.changed.len(), changed.keys()), (1, vec!["title", "notes", TAGS]));
        // What is here came from the record that went: the person changed nothing, and the note is not written twice.
        assert!(changed.fields.iter().all(|field| !field.edited && !field.joined));
        assert_eq!(changed.fields[1].there, "Keep & compare\n\nAgain");
        assert_eq!(changed.tags_removed, ["单细胞", "Zotero/植物/根"]);
        // Said no to, it stays so.
        ignore(&mut store, &[], &[(changed.clone(), changed.keys())]).unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        assert_eq!(by_title(&store, "Root atlas").tags, paper.tags);
        fixture.db.execute_batch("INSERT INTO deletedItems VALUES(40)").unwrap();
        assert_eq!(look(&mut store, true).unwrap().gone, [(paper.id, "Root atlas".to_string())]);
    }

    #[test]
    fn an_older_import_is_read_anew_without_losing_a_change() {
        let fixture = Fixture::new();
        fixture.db.execute_batch("INSERT INTO creators VALUES(5, '三', '张', 0); INSERT INTO itemCreators VALUES(1, 5, 8, 3); INSERT INTO fieldsCombined VALUES(120, 'repository'); INSERT INTO itemDataValues VALUES(50, 'bioRxiv'); INSERT INTO itemData VALUES(9, 120, 50); UPDATE itemNotes SET note = '<p>One</p><ul><li>two</li></ul>' WHERE itemID = 2;").unwrap();
        let (mut store, _) = imported(&fixture);
        // As the first reading left it: notes in one line with Extra after them, names apart, no place of a preprint, no word of which file came of what.
        let older = |store: &Store| for (title, authors, journal, notes) in [("Root atlas", "Jane Doe; Atlas Consortium; 三 张", "Plant Journal", "One two\n\nZotero Extra：\nPMID: 12345678"), ("Group preprint", "", "", "")] {
            let mut paper = by_title(store, title);
            (paper.authors, paper.journal, paper.notes) = (authors.into(), journal.into(), notes.into());
            store.db.execute("UPDATE papers SET notes = ?2, journal = ?3, authors_json = ?4 WHERE id = ?1", params![paper.id, notes, journal, serde_json::to_string(&authors.split("; ").filter(|a| !a.is_empty()).collect::<Vec<_>>()).unwrap()]).unwrap();
            let (key, seen): (String, String) = store.db.query_row("SELECT item_key, seen FROM zotero_items WHERE paper_id = ?1", [&paper.id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            let mut seen: serde_json::Value = serde_json::from_str(&seen).unwrap();
            seen["reading"] = 1.into();
            for (field, text) in [("authors", authors), ("journal", journal), ("notes", notes)] {
                let fields = seen["fields"].as_object_mut().unwrap();
                if text.is_empty() { fields.remove(field); } else { fields.insert(field.into(), print(text).into()); }
            }
            for gone in ["came", "stamps", "merged"] { seen.as_object_mut().unwrap().remove(gone); }
            store.db.execute("UPDATE zotero_items SET seen = ?2 WHERE item_key = ?1", params![key, seen.to_string()]).unwrap();
        };
        older(&store);
        // The same words read otherwise are no change.
        let found = look(&mut store, true).unwrap();
        assert!(found.is_empty(), "{:?}", found.changed.iter().map(|changed| &changed.fields).collect::<Vec<_>>());
        // What did change in Zotero since that import is one, and so is a PDF put in the place of the one taken in.
        older(&store);
        fixture.db.execute_batch("UPDATE itemNotes SET note = '<p>One</p><ul><li>three</li></ul>' WHERE itemID = 2; UPDATE itemDataValues SET value = 'The Plant Journal' WHERE valueID = 4;").unwrap();
        std::fs::write(fixture.root.join("storage/PDFKEY01/研究.pdf"), b"%PDF-1.4 the published version").unwrap();
        let found = look(&mut store, true).unwrap();
        assert_eq!((found.changed.len(), found.changed[0].keys(), found.changed[0].suggested()), (1, vec!["journal", "notes", PDFS], vec!["journal", "notes", PDFS]));
        assert_eq!(found.changed[0].fields[1].there, "One\n\n- three");
    }

    #[test]
    fn a_field_changed_after_it_was_shown_is_not_written_over() {
        let fixture = Fixture::new();
        let (mut store, _) = imported(&fixture);
        fixture.db.execute_batch("UPDATE itemDataValues SET value = 'Root atlas II' WHERE valueID = 1").unwrap();
        let found = look(&mut store, false).unwrap();
        let mut paper = by_title(&store, "Root atlas");
        paper.title = "My own title".into();
        store.save_paper(&mut paper).unwrap();
        let (row, done) = update(&mut store, &found.changed[0], &["title"]);
        assert!(row.updated.is_empty() && done.is_empty() && row.problems[0].contains("题目在查看之后又被改过"));
        assert_eq!(store.get_paper(&paper.id).unwrap().title, "My own title");
        assert!(look(&mut store, false).unwrap().changed[0].fields[0].edited);
        // The same change made here by hand needs no word.
        paper.title = "Root atlas II".into();
        store.save_paper(&mut paper).unwrap();
        assert!(look(&mut store, false).unwrap().is_empty());
    }

    #[test]
    fn a_running_zotero_is_read_from_a_copy_and_left_as_it_is() {
        let fixture = Fixture::new();
        let (mut store, _) = imported(&fixture);
        add(&fixture, 20, "Leaf atlas", 5);
        let listed = || {
            let mut names: Vec<_> = std::fs::read_dir(&fixture.root).unwrap().map(|entry| entry.unwrap().file_name()).collect();
            names.sort();
            (names, std::fs::read(fixture.path()).unwrap())
        };
        // Zotero holds the database for as long as it runs, here in the middle of writing more than its cache takes:
        // what it had finished before is what is read.
        fixture.db.execute_batch("PRAGMA locking_mode = EXCLUSIVE; PRAGMA cache_size = 2; BEGIN EXCLUSIVE;").unwrap();
        for n in 100..400 { fixture.db.execute("INSERT INTO itemDataValues VALUES(?1, ?2)", params![n, "x".repeat(900)]).unwrap(); }
        fixture.db.execute_batch("UPDATE itemDataValues SET value = 'Half written' WHERE valueID = 1").unwrap();
        let before = listed();
        let found = look(&mut store, false).unwrap();
        assert_eq!((titles(&found), found.changed.len(), found.unread.len()), (vec!["Leaf atlas"], 0, 0));
        assert!(before == listed());
        fixture.db.execute_batch("ROLLBACK").unwrap();
        // The same with a write-ahead log, where a finished change may still be in the log.
        fixture.db.pragma_update(None, "journal_mode", "WAL").unwrap();
        add(&fixture, 21, "Flower atlas", 5);
        fixture.db.execute_batch("BEGIN IMMEDIATE; UPDATE itemDataValues SET value = 'Half written' WHERE valueID = 1").unwrap();
        let before = listed();
        let found = look(&mut store, false).unwrap();
        assert_eq!((titles(&found), found.changed.len()), (vec!["Leaf atlas", "Flower atlas"], 0));
        assert!(before == listed());
        fixture.db.execute_batch("ROLLBACK").unwrap();
    }

    #[test]
    fn a_database_moved_is_followed_by_the_next_import() {
        let fixture = Fixture::new();
        let (mut store, _) = imported(&fixture);
        fixture.db.execute_batch("UPDATE itemDataValues SET value = 'Root atlas II' WHERE valueID = 1").unwrap();
        let moved = fixture.root.join("moved.sqlite");
        std::fs::copy(fixture.path(), &moved).unwrap();
        // Gone from where it was: named, and no error.
        store.db.execute("UPDATE zotero_sources SET path = ?1", [fixture.root.join("absent.sqlite").to_string_lossy()]).unwrap();
        let found = look(&mut store, false).unwrap();
        assert!(found.is_empty() && found.gone.is_empty());
        assert_eq!(found.unread, [(fixture.root.join("absent.sqlite"), Why::Missing)]);
        // Imported from its new place: one database still, and the change nobody was shown is one yet.
        let mut again = read(&moved, None, &[]).unwrap();
        let entries = std::mem::take(&mut again.entries);
        let run = begin(&mut store, &again).unwrap();
        for entry in entries { assert!(!take(&mut store, &run, entry).added); }
        assert_eq!(store.zotero_sources().unwrap().iter().map(|source| source.path.clone()).collect::<Vec<_>>(), [moved]);
        assert_eq!(look(&mut store, false).unwrap().changed[0].fields[0].there, "Root atlas II");
        // What is no Zotero database is named as such.
        std::fs::write(fixture.root.join("notes.txt"), "not a database, only a text that is long enough to be read as one").unwrap();
        store.db.execute("UPDATE zotero_sources SET path = ?1", [fixture.root.join("notes.txt").to_string_lossy()]).unwrap();
        assert!(matches!(look(&mut store, false).unwrap().unread[0].1, Why::Unreadable(_)));
    }

    #[test]
    fn deleted_there_is_named_and_deleted_here_is_not_offered_again() {
        let fixture = Fixture::new();
        let (mut store, _) = imported(&fixture);
        let (atlas, preprint) = (by_title(&store, "Root atlas"), by_title(&store, "Group preprint"));
        fixture.db.execute_batch("INSERT INTO deletedItems VALUES(1); UPDATE itemDataValues SET value = 'Group preprint 2' WHERE valueID = 9").unwrap();
        store.trash_paper(&preprint.id).unwrap();
        let found = look(&mut store, false).unwrap();
        assert!(found.is_empty());
        assert_eq!(found.gone, [(atlas.id.clone(), "Root atlas".to_string())]);
        assert!(store.get_paper(&atlas.id).is_ok());
        store.empty_trash().unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        // Asked for again by an import, it comes back.
        import(&mut store, &fixture, None, &[]);
        assert_eq!(by_title(&store, "Group preprint 2").notes, preprint.notes);
    }

    #[test]
    fn an_import_is_undone_with_all_it_brought_and_offered_again() {
        let fixture = Fixture::new();
        let (mut store, run) = imported(&fixture);
        let batch = store.list_batches(5).unwrap().remove(0);
        assert_eq!((batch.id.as_str(), batch.label.as_str(), batch.fetched, batch.added, batch.skipped), (run.batch.as_str(), "Zotero", 2, 2, 0));
        // A tag of the person's keeps the one; the other goes although it has Zotero's notes, tags and PDF.
        let mut kept = by_title(&store, "Group preprint");
        kept.tags.push("mine".into());
        store.save_paper(&mut kept).unwrap();
        let undone = store.undo_batch(&run.batch).unwrap();
        assert_eq!((undone.removed, undone.kept.len()), (1, 1));
        assert_eq!(titles(&look(&mut store, false).unwrap()), ["Root atlas"]);
        // Taken again as the list would, then ignored after another undoing: not offered, not lost to an import.
        let found = look(&mut store, false).unwrap();
        let batch = open_batch(&mut store, "").unwrap();
        for fresh in found.new.clone() { assert!(take(&mut store, &Run { source: fresh.source, batch: batch.clone() }, fresh.entry).added); }
        assert!(look(&mut store, false).unwrap().is_empty());
        store.undo_batch(&batch).unwrap();
        ignore(&mut store, &found.new, &[]).unwrap();
        fixture.db.execute_batch("UPDATE itemDataValues SET value = 'Root atlas II' WHERE valueID = 1").unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        import(&mut store, &fixture, None, &[]);
        by_title(&store, "Root atlas II");
    }

    #[test]
    fn an_item_that_could_not_be_taken_in_waits_for_its_correction() {
        let fixture = Fixture::new();
        fixture.db.execute_batch("UPDATE itemDataValues SET value = 'not a doi' WHERE valueID = 2").unwrap();
        let (mut store, _) = imported(&fixture);
        assert_eq!(store.list_papers().unwrap().len(), 1);
        assert!(look(&mut store, true).unwrap().is_empty());
        fixture.db.execute_batch("UPDATE itemDataValues SET value = '10.1234/atlas' WHERE valueID = 2").unwrap();
        assert_eq!(titles(&look(&mut store, false).unwrap()), ["Root atlas"]);
    }

    #[test]
    fn a_paper_that_came_another_way_is_not_new() {
        let fixture = Fixture::new();
        let mut store = Store::in_memory(&fixture.root.join("library")).unwrap();
        import(&mut store, &fixture, Some(2), &[]);
        import(&mut store, &fixture, Some(1), &[5]);
        let paper = store.add_paper(Paper { title: "Another title".into(), doi: "10.1234/atlas".into(), ..Default::default() }).unwrap();
        fixture.db.execute_batch("INSERT INTO collectionItems VALUES(5, 1)").unwrap();
        // Its record stays the library's own; only the PDF it lacks is worth a word.
        let found = look(&mut store, false).unwrap();
        assert_eq!((found.new.len(), found.changed.len(), found.changed[0].keys(), found.changed[0].paper_id.clone()), (0, 1, vec![PDFS], paper.id.clone()));
        assert_eq!(update(&mut store, &found.changed[0], &[PDFS]).0.files_added, 1);
        assert!(look(&mut store, false).unwrap().is_empty());
        assert_eq!(store.get_paper(&paper.id).unwrap().title, "Another title");
    }
}
