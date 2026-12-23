//! What a person wrote on a PDF in Zotero's own reader (highlights, underlines, notes, text, areas, ink), taken over as
//! this app's marks on the copied file, with what other readers wrote into the file itself (`annotin`).
//!
//! Zotero 6 and later keep an annotation as an item of its own (`itemAnnotations`), under the attachment it was made
//! on. Its `position` is JSON: `pageIndex` from 0 and `rects` in the PDF's own space, in points from the bottom left,
//! whatever the page's `/Rotate` and crop box (seen with Zotero 11). A highlight over the end of a page goes on in
//! `nextPageRects`. A row with `isExternal` is what Zotero's reader found in the PDF file: it knows some kinds only
//! and only of files that were opened, so those are read from the file and the rows passed by.
//!
//! Each annotation dealt with is kept in the item's `Seen::marks` by its key (`Met`): the marks it became and the
//! moment each was last changed. So one taken over is not taken over again, one deleted here does not come back, and
//! one changed here is the person's (`Store::zotero_marks`). They go only on the file that holds the bytes Zotero's does
//! or did (`Store::file_of`).

use super::Pdf;
use super::since::{Seen, print};
use crate::annotation::{Annotation, Kind};
use crate::annotin::{self, Draft, Sheets, color_of, hex, ink_of};
use crate::model::PaperFile;
use crate::store::Store;
use anyhow::{Result, anyhow};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// An annotation of Zotero's reader, as its database has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub key: String,
    kind: i64,
    text: String,
    comment: String,
    color: String,
    position: String,
    tags: Vec<String>,
    /// Who made it, when that is somebody else of a group.
    by: String,
    made: String,
    changed: String,
}

// `itemAnnotations.type`.
const HIGHLIGHT: i64 = 1;
const NOTE: i64 = 2;
const IMAGE: i64 = 3;
const INK: i64 = 4;
const UNDERLINE: i64 = 5;
const TEXT: i64 = 6;

/// What became of an annotation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Met {
    /// The `print` of what it was.
    print: String,
    /// The marks it became, each with the moment it was last changed. None for one passed over.
    ids: BTreeMap<String, String>,
    /// The import that put it on a paper the library had already: undone with it (`Store::take_off_zotero_marks`).
    #[serde(skip_serializing_if = "String::is_empty")]
    batch: String,
}

impl Met {
    /// Whether every mark of it is as it was put here. `now`: the marks there are, by id, and when each was changed.
    fn as_put(&self, now: &HashMap<String, String>) -> bool {
        !self.ids.is_empty() && self.ids.iter().all(|(id, at)| now.get(id) == Some(at))
    }

    /// Whether the person took all of it away.
    fn gone(&self, now: &HashMap<String, String>) -> bool { !self.ids.is_empty() && !self.ids.keys().any(|id| now.contains_key(id)) }
}

/// The annotations of every attachment, by its `itemID`, in the order they stand in the file. None of a database of
/// Zotero 5, of what is in the trash, of other files than a PDF, and none that says nothing.
pub(super) fn read(db: &Connection) -> Result<HashMap<i64, Vec<Drawn>>> {
    let has = |table: &str| -> Result<bool> { Ok(db.query_row("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |r| r.get(0))?) };
    let mut out: HashMap<i64, Vec<Drawn>> = HashMap::new();
    if !has("itemAnnotations")? { return Ok(out) }
    // In a group each item has its maker; the account of this Zotero is the person themself.
    let makers = has("groupItems")? && has("users")? && has("settings")?;
    let maker = if makers { "(SELECT u.name FROM groupItems g JOIN users u ON u.userID = g.createdByUserID WHERE g.itemID = a.itemID AND NOT EXISTS (SELECT 1 FROM settings s WHERE s.setting = 'account' AND s.key = 'userID' AND CAST(s.value AS TEXT) = CAST(g.createdByUserID AS TEXT)))" } else { "NULL" };
    let mut rows = db.prepare(&format!("SELECT a.itemID, a.parentItemID, i.key, a.type, a.text, a.comment, a.color, a.position, {maker}, i.dateAdded, i.dateModified FROM itemAnnotations a JOIN items i USING(itemID) \
        WHERE NOT a.isExternal AND NOT EXISTS (SELECT 1 FROM deletedItems d WHERE d.itemID = a.itemID) ORDER BY a.parentItemID, a.sortIndex, a.itemID"))?;
    let mut tags = db.prepare("SELECT t.name FROM itemTags it JOIN tags t USING(tagID) WHERE it.itemID = ?1 ORDER BY t.name")?;
    let mut rows = rows.query([])?;
    while let Some(r) = rows.next()? {
        let text = |at: usize| -> rusqlite::Result<String> { Ok(r.get::<_, Option<String>>(at)?.unwrap_or_default()) };
        // Kept in UTC, `2026-12-23 01:15:11`.
        let moment = |said: String| crate::time::utc(&format!("{}Z", said.replacen(' ', "T", 1))).unwrap_or_default();
        let drawn = Drawn {
            key: r.get(2)?, kind: r.get(3)?, text: plain(&text(4)?), comment: plain(&text(5)?), color: text(6)?, position: text(7)?,
            tags: tags.query_map([r.get::<_, i64>(0)?], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?,
            by: text(8)?, made: moment(text(9)?), changed: moment(text(10)?),
        };
        if drawn.says() { out.entry(r.get(1)?).or_default().push(drawn) }
    }
    Ok(out)
}

/// A text of Zotero's reader without the four tags it sets words in. All else is as it was written: `p < 0.05` is no tag.
fn plain(text: &str) -> String {
    let mut out = text.to_string();
    for tag in ["<b>", "</b>", "<i>", "</i>", "<sub>", "</sub>", "<sup>", "</sup>"] { out = out.replace(tag, "") }
    out.trim().to_string()
}

type Rects = Vec<[f64; 4]>;

impl Drawn {
    fn place(&self) -> Option<(usize, Value)> {
        let place: Value = serde_json::from_str(&self.position).ok()?;
        Some((place["pageIndex"].as_u64()? as usize, place))
    }

    /// Whether there is a mark to make of it: a place in a PDF, and for text some words.
    fn says(&self) -> bool { (HIGHLIGHT..=TEXT).contains(&self.kind) && self.place().is_some() && (self.kind != TEXT || !self.comment.is_empty()) }

    pub(super) fn print(&self) -> String {
        print(&[&self.kind.to_string(), &self.text, &self.comment, &self.color, &self.position, &self.tags.join("\n")].map(String::as_str).join("\u{1}"))
    }

    /// What was written with it: the comment, its tags, and who wrote it when that was somebody else.
    fn note(&self) -> String {
        let tags = self.tags.iter().map(|tag| format!("#{}", tag.split_whitespace().collect::<Vec<_>>().join("_"))).collect::<Vec<_>>().join(" ");
        let by = if self.by.is_empty() { String::new() } else { format!("— {}", self.by) };
        [self.comment.clone(), tags, by].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n")
    }

    /// The marks it is here.
    fn drafts(&self, sheets: &Sheets) -> Vec<Draft> {
        let Some((page, place)) = self.place().filter(|(page, _)| *page < sheets.len()) else { return vec![] };
        let numbers = |value: &Value| value.as_array().map(|all| all.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).unwrap_or_default();
        let rects = |key: &str| -> Rects { place[key].as_array().map(|all| all.iter().filter_map(|rect| numbers(rect).try_into().ok()).collect()).unwrap_or_default() };
        let (own, note, rgb) = (rects("rects"), self.note(), hex(&self.color).unwrap_or([1., 0.83, 0.]));
        let color = color_of(rgb);
        match self.kind {
            HIGHLIGHT | UNDERLINE => {
                let kind = if self.kind == HIGHLIGHT { Kind::Highlight } else { Kind::Underline };
                let next = rects("nextPageRects");
                if next.is_empty() || page + 1 >= sheets.len() { return sheets.on_words(page, kind, &own, &self.text, &note, color).into_iter().collect() }
                // Over two pages it is two marks, as a selection made here is: each with its own words, the note with the first.
                let mut both: Vec<Draft> = [(page, &own, note.as_str()), (page + 1, &next, "")].into_iter().filter_map(|(page, rects, note)| sheets.on_words(page, kind, rects, "", note, color)).collect();
                for draft in both.iter_mut().filter(|draft| draft.kind == Some(Kind::Box)) { *draft = Draft { kind: Some(kind), quote: self.text.clone(), color: if kind == Kind::Highlight { color.into() } else { String::new() }, ..draft.clone() } }
                both.retain(|draft| draft.kind != Some(Kind::Box) && !draft.quote.is_empty());
                both
            }
            NOTE => own.first().and_then(|rect| sheets.sticky(page, *rect, &note)).into_iter().collect(),
            IMAGE => own.first().and_then(|rect| sheets.frame(page, *rect, &note, color)).into_iter().collect(),
            TEXT => own.first().and_then(|rect| sheets.text(page, *rect, &note, ink_of(rgb), "none", place["fontSize"].as_f64().unwrap_or(14.) as f32)).into_iter().collect(),
            INK => {
                let paths: Vec<Vec<(f64, f64)>> = place["paths"].as_array().map(|all| all.iter().map(|path| numbers(path).as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect()).collect()).unwrap_or_default();
                sheets.strokes(page, &paths, place["width"].as_f64().unwrap_or(1.) as f32, rgb, &note)
            }
            _ => vec![],
        }
    }
}

/// A file of an item copied to a paper, or found there: what it holds of marks goes on it, but for those the person has
/// been given before. How many annotations there were. `batch` is the import, for a paper that was here already. What was
/// in the file itself is not marked with it: a PDF an import gave a paper stays when that is undone, and so do its words.
pub(super) fn put(store: &mut Store, paper: &str, file: &PaperFile, pdf: &Pdf, embedded: Embedded, seen: &mut Seen, batch: &str) -> Result<usize> {
    let mut count = 0;
    for (name, made, drafts) in embedded {
        let key = format!("@{}/{name}", pdf.key);
        if seen.marks.contains_key(&key) { continue }
        let ids = store.put_drafts(paper, &file.id, &drafts, &made, "")?;
        count += usize::from(!ids.is_empty());
        seen.marks.insert(key, Met { print: name, ids, ..Default::default() });
    }
    if pdf.marks.iter().all(|drawn| seen.marks.contains_key(&drawn.key)) { return Ok(count) }
    Ok(count + put_drawn(store, paper, file, &pdf.marks, &sheets_of(store, file)?, seen, batch)?)
}

/// Where the pages of a file lie, for marks to be put on them.
fn sheets_of(store: &Store, file: &PaperFile) -> Result<Sheets> {
    std::fs::read(store.file_path(file)).ok().and_then(Sheets::read).ok_or_else(|| anyhow!(UNREADABLE))
}

/// Said of a PDF whose pages cannot be read: there is no telling where on them an annotation is.
const UNREADABLE: &str = "读不出这个 PDF 的页面";

/// Those of `drawn` not seen before, as marks on `file`. How many.
fn put_drawn(store: &mut Store, paper: &str, file: &PaperFile, drawn: &[Drawn], sheets: &Sheets, seen: &mut Seen, batch: &str) -> Result<usize> {
    let mut count = 0;
    let fresh: Vec<&Drawn> = drawn.iter().filter(|drawn| !seen.marks.contains_key(&drawn.key)).collect();
    for drawn in fresh {
        let ids = store.put_drafts(paper, &file.id, &drawn.drafts(sheets), &drawn.made, &drawn.changed)?;
        count += usize::from(!ids.is_empty());
        seen.marks.insert(drawn.key.clone(), Met { print: drawn.print(), ids, batch: batch.into() });
    }
    Ok(count)
}

/// The marks that were written into a PDF, as `annotin::lifted` names them.
type Embedded = Vec<(String, String, Vec<Draft>)>;

/// The PDF of an attachment as it is to be copied: clean, with the marks that were in it. `None`: as it is.
fn cleaned(path: &Path) -> Option<annotin::Lifted> {
    if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pdf")) { return None }
    annotin::lifted(&std::fs::read(path).ok()?)
}

/// `Store::import_file` of an attachment, clean. One that is here already is as it is, whatever is in it.
pub(super) fn copy(store: &mut Store, paper: &str, path: &Path, kind: &str) -> Result<(PaperFile, Embedded)> {
    let clean = if store.file_of(paper, path)?.is_some() { None } else { cleaned(path) };
    let file = store.import_file_as(paper, path, kind, clean.as_ref().map(|clean| clean.bytes.as_slice()))?;
    Ok((file, clean.map(|clean| clean.marks).unwrap_or_default()))
}

/// `Store::swap_file` for an attachment, clean.
pub(super) fn swap(store: &mut Store, old: &str, path: &Path) -> Result<(PaperFile, Embedded)> {
    let clean = cleaned(path);
    let file = store.swap_file_as(old, path, clean.as_ref().map(|clean| clean.bytes.as_slice()))?;
    Ok((file, clean.map(|clean| clean.marks).unwrap_or_default()))
}

/// A file taken in anew where the one the attachment had become is gone from the paper (`here`: those it has): its marks
/// went with it, not one by one, and come back with it.
pub(super) fn forget_lost(pdf: &Pdf, seen: &mut Seen, here: &HashSet<String>) {
    if seen.came.get(&pdf.key).is_none_or(|file| here.contains(file)) { return }
    let own = Own::of(pdf);
    seen.marks.retain(|key, _| !own.has(key));
}

/// The keys of an attachment's annotations.
struct Own<'a> { embedded: String, keys: HashSet<&'a str> }

impl<'a> Own<'a> {
    fn of(pdf: &'a Pdf) -> Self { Own { embedded: format!("@{}/", pdf.key), keys: pdf.marks.iter().map(|drawn| drawn.key.as_str()).collect() } }

    fn has(&self, key: &str) -> bool { self.keys.contains(key) || key.starts_with(&self.embedded) }
}

/// The file here an attachment is, for marks to go on: the one with its bytes, or when it is not on this computer the
/// one it became. None when Zotero has another file there by now: what is drawn on that one is not of this.
pub(super) fn file_of(store: &Store, paper: &str, pdf: &Pdf, seen: &Seen) -> Result<Option<PaperFile>> {
    let file = match &pdf.file {
        Ok(path) => store.file_of(paper, path)?,
        Err(_) => match seen.came.get(&pdf.key) { Some(id) => store.paper_files(paper)?.into_iter().find(|file| file.id == *id), None => None },
    };
    Ok(file.filter(|file| file.format == "pdf"))
}

/// Before another file takes the place of the one an attachment became, or is put beside it: its marks are to go on the
/// new one, but for those the person took away.
pub(super) fn loosen(store: &Store, paper: &str, pdf: &Pdf, seen: &mut Seen) -> Result<()> {
    let now = store.marks_now(paper)?;
    let own = Own::of(pdf);
    seen.marks.retain(|key, met| !own.has(key) || met.ids.is_empty() || met.gone(&now));
    Ok(())
}

/// What Zotero has of annotations on a file here that the paper has not.
#[derive(Clone, Debug)]
pub struct News {
    pub pdf: Pdf,
    /// The file here (`PaperFile::id`).
    pub file: String,
    /// The keys of those not seen before, and of those changed there since and not here.
    pub new: Vec<String>,
    pub changed: Vec<String>,
}

impl News {
    fn drawn(&self) -> impl Iterator<Item = &Drawn> { self.pdf.marks.iter().filter(|drawn| self.new.contains(&drawn.key) || self.changed.contains(&drawn.key)) }

    /// Not to be told of again until they change once more.
    pub(super) fn pass(&self, seen: &mut Seen) {
        for drawn in self.drawn() { seen.marks.entry(drawn.key.clone()).or_default().print = drawn.print() }
    }

    /// The first words of those that are new or changed, for the person to know them by.
    pub fn said(&self) -> impl Iterator<Item = &str> {
        self.drawn().map(|drawn| if drawn.comment.is_empty() { drawn.text.as_str() } else { drawn.comment.as_str() }).filter(|said| !said.is_empty())
    }
}

/// `News` of the attachments of an item, but for `taken`, whose files are news themselves and bring their marks along.
/// An annotation changed both there and here, or deleted here, is the person's: noted in `seen` and not said.
pub(super) fn news(store: &Store, paper: &str, pdfs: &[Pdf], taken: &HashSet<&str>, seen: &mut Seen) -> Result<Vec<News>> {
    let mut out = vec![];
    for pdf in pdfs.iter().filter(|pdf| !pdf.marks.is_empty() && !taken.contains(pdf.key.as_str())) {
        let differs = |drawn: &&Drawn| seen.marks.get(&drawn.key).is_none_or(|met| met.print != drawn.print());
        let other: Vec<&Drawn> = pdf.marks.iter().filter(differs).collect();
        if other.is_empty() { continue }
        let Some(file) = file_of(store, paper, pdf, seen)? else { continue };
        let now = store.marks_now(paper)?;
        let (mut new, mut changed) = (vec![], vec![]);
        for drawn in other {
            match seen.marks.get_mut(&drawn.key) {
                None => new.push(drawn.key.clone()),
                Some(met) if met.as_put(&now) => changed.push(drawn.key.clone()),
                Some(met) => met.print = drawn.print(),
            }
        }
        if !new.is_empty() || !changed.is_empty() { out.push(News { pdf: pdf.clone(), file: file.id, new, changed }) }
    }
    Ok(out)
}

/// An annotation `take` wrote: its key, the marks it had been here, and those it is now.
#[derive(Clone, Debug)]
pub(super) struct Taken { key: String, before: Vec<Annotation>, after: Vec<Annotation> }

/// Write `News`: the new ones put on their file, the changed ones made anew where the person has not touched them since.
/// How many; what was done is added to `did`.
pub(super) fn take(store: &mut Store, paper: &str, news: &News, seen: &mut Seen, did: &mut Vec<Taken>) -> Result<usize> {
    let Some(file) = store.paper_files(paper)?.into_iter().find(|file| file.id == news.file) else { return Ok(0) };
    let sheets = sheets_of(store, &file)?;
    let mut before: HashMap<String, Vec<Annotation>> = HashMap::new();
    let (here, now) = (store.pdf_annotations(paper, "")?, store.marks_now(paper)?);
    let mut some: Vec<Drawn> = news.drawn().cloned().collect();
    // One the person changed since the list was shown is theirs: the next look notes it.
    some.retain(|drawn| seen.marks.get(&drawn.key).is_none_or(|met| met.as_put(&now)));
    for drawn in &some {
        let Some(met) = seen.marks.remove(&drawn.key) else { continue };
        let old: Vec<Annotation> = here.iter().filter(|mark| met.ids.contains_key(&mark.id)).cloned().collect();
        for mark in &old { store.remove_pdf_annotation(&mark.resource_id, &mark.id)?; }
        before.insert(drawn.key.clone(), old);
    }
    let count = put_drawn(store, paper, &file, &some, &sheets, seen, "")?;
    let here = store.pdf_annotations(paper, &file.id)?;
    for drawn in &some {
        let after = seen.marks.get(&drawn.key).map(|met| here.iter().filter(|mark| met.ids.contains_key(&mark.id)).cloned().collect()).unwrap_or_default();
        did.push(Taken { key: drawn.key.clone(), before: before.remove(&drawn.key).unwrap_or_default(), after });
    }
    Ok(count)
}

/// Undo `take`: each annotation still as it was written is what it was before. `now` is what is kept of the item until
/// then and `seen` what will be: one the person changed or deleted since stays theirs, and stays known.
pub(super) fn give_back(store: &mut Store, paper: &str, taken: &[Taken], now: &Seen, seen: &mut Seen) -> Result<()> {
    let here = store.marks_now(paper)?;
    for Taken { key, before, after } in taken.iter().rev() {
        if !after.iter().all(|mark| here.get(&mark.id) == Some(&mark.updated_at)) {
            if let Some(met) = now.marks.get(key) { seen.marks.insert(key.clone(), met.clone()); }
            continue
        }
        for mark in after { store.remove_pdf_annotation(&mark.resource_id, &mark.id)? }
        for mark in before { store.restore_pdf_annotation(mark)? }
    }
    Ok(())
}

impl Seen {
    /// A file an update brought stays although the update is undone: its marks stay known to `seen`, what is kept from then on.
    pub(super) fn keep_marks_of(&self, seen: &mut Seen, file: &str, store: &Store, paper: &str) -> Result<()> {
        let there: HashSet<String> = store.pdf_annotations(paper, file)?.into_iter().map(|mark| mark.id).collect();
        for (key, met) in self.marks.iter().filter(|(_, met)| met.ids.keys().any(|id| there.contains(id))) { seen.marks.insert(key.clone(), met.clone()); }
        Ok(())
    }
}

impl Store {
    /// The marks on a paper's files, by id, and when each was last changed.
    fn marks_now(&self, paper: &str) -> Result<HashMap<String, String>> {
        Ok(self.pdf_annotations(paper, "")?.into_iter().map(|mark| (mark.id, mark.updated_at)).collect())
    }

    /// The marks of a paper that came from Zotero, by id, and the moment each was last changed when it came. The paper may
    /// be several items there.
    fn zotero_marks(&self, paper: &str) -> Result<HashMap<String, String>> {
        let mut rows = self.db.prepare("SELECT seen FROM zotero_items WHERE paper_id = ?1")?;
        let rows = rows.query_map([paper], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.iter().filter_map(|seen| serde_json::from_str::<Seen>(seen).ok()).flat_map(|seen| seen.marks.into_values().flat_map(|met| met.ids)).collect())
    }

    /// Whether any mark of a paper, or of one file of it, is the person's: made here, or changed here since it came from Zotero.
    pub(super) fn has_own_marks(&self, paper: &str, file: &str) -> Result<bool> {
        let came = self.zotero_marks(paper)?;
        Ok(self.pdf_annotations(paper, file)?.iter().any(|mark| came.get(&mark.id) != Some(&mark.updated_at)))
    }

    /// An import was undone: the marks it put on files that were here before go again, but for those changed since. How
    /// many annotations. They are then as if never seen.
    pub(crate) fn take_off_zotero_marks(&mut self, batch: &str) -> Result<usize> {
        let rows = self.db.prepare("SELECT source_id, library, item_key, paper_id, seen FROM zotero_items WHERE instr(seen, ?1) > 0")?.query_map([format!("\"{batch}\"")], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut count = 0;
        for (source, library, key, paper, seen) in rows {
            let Ok(mut seen) = serde_json::from_str::<Seen>(&seen) else { continue };
            let here: HashMap<String, Annotation> = self.pdf_annotations(&paper, "")?.into_iter().map(|mark| (mark.id.clone(), mark)).collect();
            let now = here.iter().map(|(id, mark)| (id.clone(), mark.updated_at.clone())).collect();
            for (name, met) in std::mem::take(&mut seen.marks) {
                if met.batch != batch { seen.marks.insert(name, met); continue }
                // Changed since: the person's. It keeps its key, so that the next import does not bring it a second time.
                if !met.as_put(&now) && !met.gone(&now) && !met.ids.is_empty() { seen.marks.insert(name, Met { batch: String::new(), ..met }); continue }
                for id in met.ids.keys() { if let Some(mark) = here.get(id) { self.remove_pdf_annotation(&mark.resource_id, id)?; } }
                count += usize::from(met.as_put(&now));
            }
            self.db.execute("UPDATE zotero_items SET seen = ?4 WHERE source_id = ?1 AND library = ?2 AND item_key = ?3", params![source, library, key, serde_json::to_string(&seen)?])?;
            self.db.execute("UPDATE zotero_sources SET stamp = '' WHERE id = ?1", [&source])?;
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotin::tests::{ROOTS, sheet};
    use crate::zotero::since::{Look, MARKS, PDFS, Run, begin, ignore, look, take, undo, update};
    use crate::zotero::tests::Fixture;
    use crate::zotero::{Row, read as read_zotero};

    const PDF: &str = "storage/PDFKEY01/研究.pdf";
    /// 「Roots」 and 「toward」 of `sheet`, as Zotero writes a place.
    const PLACE: &str = r#"{"pageIndex":0,"rects":[[72,717,104.6,731]]}"#;
    const TOWARD: &str = r#"{"pageIndex":0,"rects":[[137,717,174,731]]}"#;

    /// The fixture with a real page as its PDF, `annots` in it, and the tables Zotero 6 and later has for annotations.
    fn fixture(annots: &[&str]) -> Fixture {
        let fixture = Fixture::new();
        std::fs::write(fixture.root.join(PDF), sheet("", annots)).unwrap();
        fixture.db.execute_batch("
            ALTER TABLE items ADD COLUMN dateAdded TEXT DEFAULT '2026-12-01 08:00:00'; ALTER TABLE items ADD COLUMN dateModified TEXT DEFAULT '2026-12-02 09:30:00';
            CREATE TABLE itemAnnotations(itemID INTEGER PRIMARY KEY, parentItemID INT, type INT, authorName TEXT, text TEXT, comment TEXT, color TEXT, pageLabel TEXT, sortIndex TEXT, position TEXT, isExternal INT DEFAULT 0);
            CREATE TABLE users(userID INTEGER PRIMARY KEY, name TEXT); CREATE TABLE groupItems(itemID INTEGER PRIMARY KEY, createdByUserID INT, lastModifiedByUserID INT); CREATE TABLE settings(setting TEXT, key TEXT, value);
        ").unwrap();
        fixture
    }

    /// Annotation `id` on the attachment `on`, with the key `MARK{id}`.
    fn draw(fixture: &Fixture, id: i64, on: i64, kind: i64, text: &str, comment: &str, color: &str, position: &str) {
        fixture.db.execute("INSERT INTO items(itemID, itemTypeID, libraryID, key) VALUES(?1, 4, 1, ?2)", params![id, format!("MARK{id}")]).unwrap();
        fixture.db.execute("INSERT INTO itemAnnotations(itemID, parentItemID, type, text, comment, color, sortIndex, position) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)", params![id, on, kind, text, comment, color, format!("{id:05}"), position]).unwrap();
    }

    fn import(store: &mut Store, fixture: &Fixture) -> (Run, Vec<Row>) {
        let mut imported = read_zotero(&fixture.path(), None, &[]).unwrap();
        let entries = std::mem::take(&mut imported.entries);
        let run = begin(store, &imported).unwrap();
        let rows = entries.into_iter().map(|entry| take(store, &run, entry)).collect();
        (run, rows)
    }

    fn library(fixture: &Fixture) -> Store { Store::in_memory(&fixture.root.join("library")).unwrap() }

    fn atlas(store: &Store) -> String { store.list_papers().unwrap().into_iter().find(|paper| paper.title == "Root atlas").unwrap().id }

    fn marks(store: &Store) -> Vec<Annotation> { store.pdf_annotations(&atlas(store), "").unwrap() }

    fn notes(store: &Store) -> Vec<String> { marks(store).into_iter().map(|mark| mark.note).collect() }

    fn offered(look: &Look) -> Vec<(Vec<&str>, usize, usize)> { look.changed.iter().map(|one| (one.keys(), one.marks.iter().map(|news| news.new.len()).sum(), one.marks.iter().map(|news| news.changed.len()).sum())).collect() }

    #[test]
    fn annotations_become_marks_on_the_copied_pdf() {
        let fixture = fixture(&[]);
        draw(&fixture, 40, 3, HIGHLIGHT, "Roots", "关键 <b>定义</b>：p < 0.05", "#5fb236", PLACE);
        draw(&fixture, 41, 3, UNDERLINE, "toward", "", "#ff6666", TOWARD);
        draw(&fixture, 42, 3, NOTE, "", "看这里", "#ffd400", r#"{"pageIndex":0,"rects":[[300,600,322,622]]}"#);
        draw(&fixture, 43, 3, IMAGE, "", "图", "#a28ae5", r#"{"pageIndex":0,"rects":[[100,100,200,180]]}"#);
        draw(&fixture, 44, 3, INK, "", "", "#2ea8e5", r#"{"pageIndex":0,"width":2,"paths":[[100,300,150,340,200,300]]}"#);
        draw(&fixture, 45, 3, TEXT, "", "写在页上", "#ff6666", r#"{"pageIndex":0,"fontSize":14,"rotation":0,"rects":[[300,300,420,330]]}"#);
        // Nothing is made of an empty text box, one found in the file by Zotero, one in the trash, a page that is not
        // there, a place in an EPUB, or one on a file that could not be copied.
        draw(&fixture, 46, 3, TEXT, "", "", "#ff6666", r#"{"pageIndex":0,"fontSize":14,"rects":[[300,300,420,330]]}"#);
        draw(&fixture, 47, 3, HIGHLIGHT, "Roots", "external", "#ffd400", PLACE);
        draw(&fixture, 48, 3, HIGHLIGHT, "Roots", "trashed", "#ffd400", PLACE);
        draw(&fixture, 49, 3, HIGHLIGHT, "Roots", "page 8", "#ffd400", r#"{"pageIndex":7,"rects":[[72,717,104.6,731]]}"#);
        draw(&fixture, 50, 3, HIGHLIGHT, "Roots", "epub", "#ffd400", r#"{"type":"FragmentSelector","value":"epubcfi(/6/4)"}"#);
        draw(&fixture, 51, 6, HIGHLIGHT, "Roots", "elsewhere", "#ffd400", PLACE);
        fixture.db.execute_batch("UPDATE itemAnnotations SET isExternal = 1 WHERE itemID = 47; INSERT INTO deletedItems VALUES(48); INSERT INTO tags VALUES(5, '方法 部分'); INSERT INTO itemTags VALUES(40, 5);
            INSERT INTO users VALUES(1, 'Me'), (2, 'Ann'); INSERT INTO settings VALUES('account', 'userID', 1); INSERT INTO groupItems VALUES(41, 2, 2), (42, 1, 1);").unwrap();
        let mut store = library(&fixture);
        let (_, rows) = import(&mut store, &fixture);
        assert_eq!((rows[0].files_added, rows[0].marks_added), (1, 6));
        let all = marks(&store);
        let of = |kind: Kind| all.iter().find(|mark| mark.kind == kind).unwrap();
        assert_eq!(all.len(), 6);
        let highlight = of(Kind::Highlight);
        assert_eq!((highlight.quote.as_str(), highlight.note.as_str(), highlight.color.as_str(), highlight.page), ("Roots", "关键 定义：p < 0.05\n#方法_部分", "green", 1));
        assert!(highlight.boxes[0].iter().zip([72., 61., 104.6, 75.]).all(|(a, b)| (a - b).abs() < 0.01), "{:?}", highlight.boxes);
        assert_eq!((highlight.created_at.as_str(), highlight.updated_at.as_str()), ("2026-12-01T08:00:00.000Z", "2026-12-02T09:30:00.000Z"));
        assert_eq!((of(Kind::Underline).quote.as_str(), of(Kind::Underline).note.as_str()), ("toward", "— Ann"));
        assert_eq!((of(Kind::Note).note.as_str(), of(Kind::Note).boxes[0]), ("看这里", [300., 170., 300., 170.]));
        assert_eq!((of(Kind::Box).color.as_str(), of(Kind::Box).boxes[0]), ("purple", [100., 612., 200., 692.]));
        let style = of(Kind::Text).style.clone().unwrap();
        assert_eq!((of(Kind::Text).note.as_str(), style.ink.as_str(), style.fill.as_str(), style.size), ("写在页上", "red", "none", 14.));
        assert!(store.pdf_picture_path(of(Kind::Picture)).is_file());

        // The same import again, and a look: nothing twice, and no news.
        assert_eq!(import(&mut store, &fixture).1[0].marks_added, 0);
        assert_eq!(marks(&store).len(), 6);
        assert!(look(&mut store, true).unwrap().is_empty());
    }

    #[test]
    fn a_highlight_over_two_pages_is_one_on_each() {
        let fixture = fixture(&[]);
        std::fs::write(fixture.root.join(PDF), crate::fulltext::text_pdf(&["First words", "Second words"])).unwrap();
        draw(&fixture, 40, 3, HIGHLIGHT, "First words Second words", "both", "#ffd400", r#"{"pageIndex":0,"rects":[[72,717,140,731]],"nextPageRects":[[72,717,150,731]]}"#);
        let mut store = library(&fixture);
        import(&mut store, &fixture);
        assert_eq!(marks(&store).iter().map(|mark| (mark.page, mark.quote.as_str(), mark.note.as_str())).collect::<Vec<_>>(), [(1, "First words", "both"), (2, "Second words", "")]);
    }

    #[test]
    fn marks_written_into_a_pdf_are_ours_and_the_copy_is_clean() {
        let fixture = fixture(&[&format!("/Subtype /Highlight {ROOTS} /C [1 1 0] /Contents (inside)"), "/Subtype /Link /Rect [72 600 90 610]"]);
        let original = std::fs::read(fixture.root.join(PDF)).unwrap();
        let mut store = library(&fixture);
        let (_, rows) = import(&mut store, &fixture);
        assert_eq!((rows[0].files_added, rows[0].marks_added, notes(&store)), (1, 1, vec!["inside".to_string()]));
        let file = store.paper_files(&atlas(&store)).unwrap().remove(0);
        let copy = std::fs::read(store.file_path(&file)).unwrap();
        assert!(annotin::lifted(&copy).is_none() && copy != original && file.size_bytes == copy.len() as u64);
        assert_eq!(std::fs::read(fixture.root.join(PDF)).unwrap(), original);
        // It is known as the file it came from, and was not made smaller.
        assert_eq!(store.file_of(&atlas(&store), &fixture.root.join(PDF)).unwrap().unwrap().id, file.id);
        assert!(!store.shrunk_files().unwrap().contains(&file.id));
        assert!(look(&mut store, true).unwrap().is_empty());
        let again = import(&mut store, &fixture).1;
        assert_eq!((again[0].files_added, again[0].files_existing, again[0].marks_added, marks(&store).len()), (0, 1, 0, 1));
        // Deleted here it stays deleted. With the whole file deleted, it is there again when the file is.
        store.remove_pdf_annotation(&file.id, &marks(&store)[0].id).unwrap();
        import(&mut store, &fixture);
        assert!(marks(&store).is_empty());
        store.remove_file(&file.id).unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        assert_eq!(import(&mut store, &fixture).1[0].marks_added, 1);
        // Another program writes one more into it: the file is news and brings only what is new; taking it back gives the old one back.
        let paper = atlas(&store);
        std::fs::write(fixture.root.join(PDF), sheet("", &[&format!("/Subtype /Highlight {ROOTS} /C [1 1 0] /Contents (inside)"), "/Subtype /Text /Rect [200 200 220 220] /Contents (later)"])).unwrap();
        let found = look(&mut store, true).unwrap();
        assert_eq!(found.changed[0].keys(), [PDFS]);
        assert!(!found.changed[0].replaced[0].marked);
        let (row, done) = update(&mut store, &found.changed[0], &[PDFS]);
        assert!(row.problems.is_empty(), "{:?}", row.problems);
        let mut now = notes(&store);
        now.sort();
        assert_eq!((now, store.paper_files(&paper).unwrap().len()), (vec!["inside".to_string(), "later".to_string()], 1));
        assert!(look(&mut store, true).unwrap().is_empty());
        assert_eq!(undo(&mut store, &[done]).unwrap(), 1);
        assert_eq!((notes(&store), store.paper_files(&paper).unwrap().len()), (vec!["inside".to_string()], 1));
        std::fs::write(fixture.root.join(PDF), &original).unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
    }

    #[test]
    fn what_was_changed_or_deleted_here_stays_so() {
        let fixture = fixture(&[]);
        for (id, comment) in [(40, "one"), (41, "two"), (42, "three")] { draw(&fixture, id, 3, NOTE, "", comment, "#ffd400", &format!(r#"{{"pageIndex":0,"rects":[[{},600,122,622]]}}"#, id)) }
        let mut store = library(&fixture);
        import(&mut store, &fixture);
        let sorted = |store: &Store| { let mut all = notes(store); all.sort(); all };
        let of = |store: &Store, note: &str| marks(store).into_iter().find(|mark| mark.note == note).unwrap();
        let (one, two) = (of(&store, "one"), of(&store, "two"));
        store.remove_pdf_annotation(&one.resource_id, &one.id).unwrap();
        store.update_pdf_annotation_note(&two.resource_id, &two.id, "two, mine").unwrap();
        import(&mut store, &fixture);
        assert_eq!(sorted(&store), ["three", "two, mine"]);
        assert!(look(&mut store, true).unwrap().is_empty());
        // All three changed in Zotero, one of them only there: that one alone is offered, and one drawn since.
        fixture.db.execute_batch("UPDATE itemAnnotations SET comment = comment || ' again'").unwrap();
        draw(&fixture, 43, 3, HIGHLIGHT, "Roots", "four", "#ffd400", PLACE);
        let found = look(&mut store, false).unwrap();
        assert_eq!(offered(&found), [(vec![MARKS], 1, 1)]);
        assert_eq!((found.changed[0].suggested(), found.changed[0].marks[0].said().collect::<Vec<_>>()), (vec![MARKS], vec!["three again", "four"]));
        let (row, done) = update(&mut store, &found.changed[0], &[MARKS]);
        assert_eq!((row.problems.len(), row.marks_added, row.updated), (0, 2, vec![MARKS.to_string()]));
        assert_eq!(sorted(&store), ["four", "three again", "two, mine"]);
        assert!(look(&mut store, true).unwrap().is_empty());
        // Taken back: the changed one is as it was, the new one gone, and both are offered again.
        assert_eq!(undo(&mut store, std::slice::from_ref(&done)).unwrap(), 1);
        assert_eq!(sorted(&store), ["three", "two, mine"]);
        let found = look(&mut store, false).unwrap();
        assert_eq!(offered(&found), [(vec![MARKS], 1, 1)]);
        // Written in after it was taken: undoing leaves that one, and it is not offered a second time.
        let (_, done) = update(&mut store, &found.changed[0], &[MARKS]);
        let four = of(&store, "four");
        store.update_pdf_annotation_note(&four.resource_id, &four.id, "four, mine").unwrap();
        undo(&mut store, &[done]).unwrap();
        assert_eq!(sorted(&store), ["four, mine", "three", "two, mine"]);
        let found = look(&mut store, false).unwrap();
        assert_eq!(offered(&found), [(vec![MARKS], 0, 1)]);
        // Ignored, until it changes once more.
        ignore(&mut store, &[], &[(found.changed[0].clone(), vec![MARKS])]).unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        fixture.db.execute_batch("UPDATE itemAnnotations SET comment = 'last' WHERE itemID = 42").unwrap();
        assert_eq!(offered(&look(&mut store, false).unwrap()), [(vec![MARKS], 0, 1)]);
        // Deleted in Zotero, it stays here and is no news.
        fixture.db.execute_batch("DELETE FROM itemAnnotations").unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
        assert_eq!(marks(&store).len(), 3);
    }

    #[test]
    fn an_import_undone_takes_its_marks_out() {
        let fixture = fixture(&[]);
        draw(&fixture, 40, 3, HIGHLIGHT, "Roots", "one", "#ffd400", PLACE);
        draw(&fixture, 41, 3, UNDERLINE, "toward", "two", "#ffd400", TOWARD);
        // A paper with Zotero's marks alone leaves with them; one the person marked stays.
        let mut store = library(&fixture);
        let (run, _) = import(&mut store, &fixture);
        assert_eq!(store.undo_batch(&run.batch).unwrap().removed, 2);
        let (run, _) = import(&mut store, &fixture);
        let (paper, file) = (atlas(&store), marks(&store)[0].resource_id.clone());
        assert_eq!(marks(&store).len(), 2);
        store.add_pdf_shape(&paper, &file, 1, Kind::Note, [10., 10., 10., 10.], "mine").unwrap();
        assert_eq!(store.undo_batch(&run.batch).unwrap().kept.len(), 1);

        // The paper and its PDF were here before: the marks alone go, but for the one written in, and are offered again.
        let mut store = Store::in_memory(&fixture.root.join("other")).unwrap();
        let entry = read_zotero(&fixture.path(), Some(1), &[]).unwrap().entries.remove(0);
        let paper = store.import_papers(vec![entry.paper]).unwrap().added.remove(0).id;
        store.import_file(&paper, &fixture.root.join(PDF), "fulltext").unwrap();
        let (run, rows) = import(&mut store, &fixture);
        assert_eq!((rows[0].added, rows[0].files_existing, rows[0].marks_added), (false, 1, 2));
        let one = marks(&store).into_iter().find(|mark| mark.note == "one").unwrap();
        store.update_pdf_annotation_note(&one.resource_id, &one.id, "one, mine").unwrap();
        assert_eq!(store.undo_batch(&run.batch).unwrap().marks, 1);
        assert_eq!((notes(&store), store.paper_files(&paper).unwrap().len()), (vec!["one, mine".to_string()], 1));
        assert_eq!(offered(&look(&mut store, false).unwrap()), [(vec![MARKS], 1, 0)]);
        assert_eq!(import(&mut store, &fixture).1[0].marks_added, 1);
        assert_eq!(marks(&store).len(), 2);
    }

    #[test]
    fn marks_go_only_on_the_file_they_were_made_on() {
        let fixture = fixture(&[]);
        let mut store = library(&fixture);
        import(&mut store, &fixture);
        // Another file in its place here: what is drawn on Zotero's is not of this one.
        let file = store.paper_files(&atlas(&store)).unwrap().remove(0);
        let other = fixture.root.join("other.pdf");
        std::fs::write(&other, sheet("/Rotate 90", &[])).unwrap();
        store.swap_file(&file.id, &other).unwrap();
        draw(&fixture, 40, 3, HIGHLIGHT, "Roots", "one", "#ffd400", PLACE);
        assert!(look(&mut store, false).unwrap().is_empty() && marks(&store).is_empty());

        // A PDF replaced in Zotero takes its place although Zotero's marks are on it, and they go over to the new one; with
        // one of the person's own on the old it is put beside it.
        for own in [false, true] {
            let fixture = super::tests::fixture(&[]);
            draw(&fixture, 40, 3, HIGHLIGHT, "Roots", "one", "#ffd400", PLACE);
            draw(&fixture, 41, 3, NOTE, "", "two", "#ffd400", PLACE);
            let mut store = library(&fixture);
            import(&mut store, &fixture);
            let two = marks(&store).into_iter().find(|mark| mark.note == "two").unwrap();
            store.remove_pdf_annotation(&two.resource_id, &two.id).unwrap();
            if own { store.add_pdf_shape(&atlas(&store), &two.resource_id, 1, Kind::Note, [10., 10., 10., 10.], "mine").unwrap(); }
            std::fs::write(fixture.root.join(PDF), sheet("/CropBox [0 0 612 780]", &[])).unwrap();
            let found = look(&mut store, true).unwrap();
            assert_eq!((found.changed[0].keys(), found.changed[0].replaced[0].marked), (vec![PDFS], own));
            let (row, done) = update(&mut store, &found.changed[0], &[PDFS]);
            assert_eq!((row.problems.len(), row.marks_added), (0, 1));
            let files = store.paper_files(&atlas(&store)).unwrap();
            assert_eq!(files.len(), if own { 2 } else { 1 });
            let moved = marks(&store).into_iter().find(|mark| mark.resource_id != two.resource_id).unwrap();
            // The page is cut 12 points lower.
            assert!((moved.boxes[0][1] - 49.).abs() < 0.01 && moved.note == "one", "{:?}", moved.boxes);
            assert!(look(&mut store, true).unwrap().is_empty());
            undo(&mut store, &[done]).unwrap();
            let mut left = notes(&store);
            left.sort();
            assert_eq!(left, if own { vec!["mine", "one"] } else { vec!["one"] });
            assert_eq!(store.paper_files(&atlas(&store)).unwrap().len(), 1);
            assert_eq!(look(&mut store, true).unwrap().changed[0].keys(), [PDFS]);
        }
    }

    #[test]
    fn a_pdf_that_cannot_be_read_is_said() {
        let fixture = fixture(&[]);
        std::fs::write(fixture.root.join(PDF), b"%PDF-1.7 cut short").unwrap();
        draw(&fixture, 40, 3, HIGHLIGHT, "Roots", "one", "#ffd400", PLACE);
        let mut store = library(&fixture);
        let (_, rows) = import(&mut store, &fixture);
        let row = rows.iter().find(|row| row.title == "Root atlas").unwrap();
        // The file is taken in as it is, and the annotation is still one the paper has not.
        assert!(row.problems.iter().any(|problem| problem.contains(UNREADABLE)) && row.marks_added == 0 && row.files_added == 1, "{:?}", row.problems);
        let found = look(&mut store, true).unwrap();
        assert_eq!(offered(&found), [(vec![MARKS], 1, 0)]);
        let (row, _) = update(&mut store, &found.changed[0], &[MARKS]);
        assert!(row.problems.iter().any(|problem| problem.contains(UNREADABLE)) && row.marks_added == 0, "{:?}", row.problems);
    }

    #[test]
    fn a_library_imported_before_is_offered_its_annotations() {
        let fixture = fixture(&[]);
        let mut store = library(&fixture);
        import(&mut store, &fixture);
        look(&mut store, false).unwrap();
        // As a build before this one left it: the annotations there, never spoken of, and the database found to hold nothing new.
        draw(&fixture, 40, 3, HIGHLIGHT, "Roots", "one", "#ffd400", PLACE);
        let source = &store.zotero_sources().unwrap()[0];
        let meta = std::fs::metadata(&source.path).unwrap();
        let old = format!("{}:{} - -", meta.len(), meta.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
        store.db.execute("UPDATE zotero_sources SET stamp = ?1", [old]).unwrap();
        assert_eq!(offered(&look(&mut store, false).unwrap()), [(vec![MARKS], 1, 0)]);
        // A Zotero without them, version 5, reads as before.
        fixture.db.execute_batch("DROP TABLE itemAnnotations").unwrap();
        assert!(look(&mut store, true).unwrap().is_empty());
    }
}
