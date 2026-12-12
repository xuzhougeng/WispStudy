//! 笔记 as one list: what a person wrote down and marked while reading, whichever paper it is on. A library
//! keeps these in two places, a paper's own notes (`papers.notes`, 我的笔记) and the marks on its PDFs
//! (`annotation`), and each was only reached through its paper. Here they are read together as `Entry`s, each
//! of one kind (`Kind`) and each naming its paper, its file and its page: the list goes from a note to the place
//! it was made at, and narrowed to one paper it is that paper's notes. A note is read and
//! changed where it stands, and nothing is kept here; what is written is a choice of them going together
//! (`Store::remove_notes`) and coming back (`Store::put_back_notes`).

use crate::annotation::{self, Annotation};
use crate::libraries::LibraryInfo;
use crate::model::{Paper, PaperFile};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// What a note is, in the order the page's switch names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A paper's own notes (我的笔记).
    Note,
    /// Words written on a page: a sticky note, a text box, a box with something written on it (批注).
    Comment,
    /// A highlight, with what was written on it when something was (高亮).
    Highlight,
    /// An underline, the same (下划线).
    Underline,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Note, Kind::Comment, Kind::Highlight, Kind::Underline];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Note => "notes",
            Kind::Comment => "comments",
            Kind::Highlight => "highlights",
            Kind::Underline => "underlines",
        }
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

/// One note.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    /// The mark it is; `None` for a paper's own notes.
    pub mark: Option<annotation::Kind>,
    /// The mark's id; the paper's for its own notes.
    pub id: String,
    pub paper_id: String,
    /// The file (`resources.id`) the mark is on; empty for a paper's own notes.
    pub file: String,
    /// Which attachment that file is, as `S1`, `S2`, … count them; 0 for the main text and for a paper's own notes.
    pub attachment: usize,
    /// The 1-based page of the file; 0 for a paper's own notes.
    pub page: usize,
    /// The text marked: a highlight's or an underline's. Empty for the rest.
    pub quote: String,
    /// What the person wrote: the notes, a sticky note's or a text box's words, the note on a mark.
    pub note: String,
    /// A highlight's or a box's colour (a key of `annotation::COLORS`); empty for the rest.
    pub color: String,
    /// Where on the page the mark is (`Annotation::boxes`).
    pub boxes: Vec<[f32; 4]>,
    /// When it was last written. A paper's own notes have no time of their own: the record's.
    pub at: String,
}

impl Entry {
    /// A mark as a note, or `None` for one with nothing to read: a box with nothing written on it, a sticky
    /// note left blank, a piece marked to be cut out.
    fn of_mark(mark: Annotation, attachment: usize) -> Option<Entry> {
        let kind = match mark.kind {
            annotation::Kind::Highlight => Kind::Highlight,
            annotation::Kind::Underline => Kind::Underline,
            annotation::Kind::Note | annotation::Kind::Text | annotation::Kind::Box if !mark.note.trim().is_empty() => Kind::Comment,
            _ => return None,
        };
        Some(Entry { kind, mark: Some(mark.kind), id: mark.id, paper_id: mark.paper_id, file: mark.resource_id, attachment, page: mark.page, quote: mark.quote, note: mark.note, color: mark.color, boxes: mark.boxes, at: mark.updated_at })
    }

    /// Whether every word is found in what the note says or in the record of its paper.
    /// The words are lowercase already (`figure::search_words`).
    pub fn matches(&self, paper: Option<&Paper>, words: &[String]) -> bool {
        if words.is_empty() { return true }
        let mut hay = format!("{}\n{}", self.quote, self.note);
        if let Some(paper) = paper {
            hay.push_str(&format!("\n{}\n{}\n{}\n{}", paper.title, paper.authors, paper.journal, paper.year.map(|y| y.to_string()).unwrap_or_default()));
            for tag in &paper.tags { hay.push('\n'); hay.push_str(tag) }
        }
        let hay = hay.to_lowercase();
        words.iter().all(|word| hay.contains(word.as_str()))
    }
}

/// The notes of a library, the latest written first: the notes of each of `papers` that has some, and those of
/// `marks` that are on a paper among them and have something to read. `files` says which attachment a mark's file is.
pub fn entries(papers: &[&Paper], files: &[PaperFile], marks: Vec<Annotation>) -> Vec<Entry> {
    let known: HashMap<&str, &Paper> = papers.iter().map(|paper| (paper.id.as_str(), *paper)).collect();
    // A paper's PDF attachments in the order of `files`, as `Store::attachment_pages` counts them.
    let mut attachments: HashMap<&str, usize> = HashMap::new();
    let mut counted: HashMap<&str, usize> = HashMap::new();
    for file in files.iter().filter(|file| file.kind != "fulltext" && file.format == "pdf") {
        let n = counted.entry(file.paper_id.as_str()).or_default();
        *n += 1;
        attachments.insert(file.id.as_str(), *n);
    }
    let mut all: Vec<Entry> = papers
        .iter()
        .filter(|paper| !paper.notes.trim().is_empty())
        .map(|paper| Entry { kind: Kind::Note, mark: None, id: paper.id.clone(), paper_id: paper.id.clone(), file: String::new(), attachment: 0, page: 0, quote: String::new(), note: paper.notes.clone(), color: String::new(), boxes: vec![], at: paper.updated_at.clone() })
        .collect();
    for mark in marks {
        if !known.contains_key(mark.paper_id.as_str()) { continue }
        let attachment = attachments.get(mark.resource_id.as_str()).copied().unwrap_or(0);
        all.extend(Entry::of_mark(mark, attachment));
    }
    // Of two written in the same moment, the one earlier in its paper first.
    all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| (&a.paper_id, a.attachment, a.page).cmp(&(&b.paper_id, b.attachment, b.page))));
    all
}

/// How many notes of each kind there are, in the order of `Kind::ALL`.
pub fn counts<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> [usize; 4] {
    let mut counts = [0; 4];
    for entry in entries { counts[entry.kind as usize] += 1 }
    counts
}

/// How many notes each paper has.
pub fn by_paper(entries: &[Entry]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for entry in entries { *counts.entry(entry.paper_id.clone()).or_default() += 1 }
    counts
}

/// Those of a library's notes on show, by their places in `entries`: of one kind when one is chosen, of one paper
/// when one is, and saying every word searched for. `paper` finds a note's paper, and is asked only while words are
/// searched for.
pub fn listed<'a>(entries: &[Entry], paper: impl Fn(&str) -> Option<&'a Paper>, kind: Option<Kind>, only: Option<&str>, words: &[String]) -> Vec<usize> {
    entries.iter().enumerate().filter(|(_, entry)| kind.is_none_or(|kind| entry.kind == kind) && only.is_none_or(|id| entry.paper_id == id) && (words.is_empty() || entry.matches(paper(&entry.paper_id), words))).map(|(at, _)| at).collect()
}

/// The notes of one library, for the list across the shelf.
#[derive(Clone, Debug, Default)]
pub struct Held {
    /// The library's id, its name and its folder.
    pub library: String,
    pub name: String,
    pub dir: PathBuf,
    /// Its notes, the latest written first.
    pub entries: Vec<Entry>,
    /// The papers those notes are on.
    pub papers: Vec<Paper>,
}

impl Held {
    /// What `store`, the library `library` called `name`, holds: the notes on its papers, those still waiting
    /// in a search's inbox too, since a candidate can be read and marked. Not those in the trash.
    pub fn of(library: &str, name: &str, store: &Store) -> Result<Held> {
        let mut papers = store.list_papers()?;
        papers.extend(store.inbox()?);
        let entries = entries(&papers.iter().collect::<Vec<_>>(), &store.list_files()?, store.pdf_annotations("", "")?);
        let noted = by_paper(&entries);
        papers.retain(|paper| noted.contains_key(&paper.id));
        Ok(Held { library: library.into(), name: name.into(), dir: store.root().to_path_buf(), entries, papers })
    }

    pub fn paper(&self, id: &str) -> Option<&Paper> {
        self.papers.iter().find(|paper| paper.id == id)
    }
}

/// The notes the library `info` holds, read from its folder.
pub fn read(info: &LibraryInfo) -> Result<Held> {
    Held::of(&info.id, &info.name, &Store::open(&info.dir)?)
}

/// Every note of the libraries, as (library, place in its notes), the latest written first whichever library it
/// is in; of two written in the same moment, the one of the library earlier on the shelf goes first.
pub fn merged(held: &[Held]) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize, &str)> = held.iter().enumerate().flat_map(|(library, one)| one.entries.iter().enumerate().map(move |(at, entry)| (library, at, entry.at.as_str()))).collect();
    all.sort_by(|a, b| b.2.cmp(a.2));
    all.into_iter().map(|(library, at, _)| (library, at)).collect()
}

/// Those of `order` on show: of one kind when one is chosen, of one library when one is, and saying every word
/// searched for.
pub fn shown(held: &[Held], order: &[(usize, usize)], kind: Option<Kind>, library: Option<&str>, words: &[String]) -> Vec<(usize, usize)> {
    order
        .iter()
        .copied()
        .filter(|&(of, at)| {
            let Some((one, entry)) = held.get(of).and_then(|one| one.entries.get(at).map(|entry| (one, entry))) else { return false };
            library.is_none_or(|id| one.library == id) && kind.is_none_or(|kind| entry.kind == kind) && (words.is_empty() || entry.matches(one.paper(&entry.paper_id), words))
        })
        .collect()
}

/// What was taken out of a library when a choice of its notes was removed, as `Store::put_back_notes` takes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Removed {
    /// The papers whose own notes were emptied: the paper, what they said, and when its record was last written.
    pub notes: Vec<(String, String, String)>,
    pub marks: Vec<Annotation>,
}

impl Removed {
    /// How many notes went.
    pub fn count(&self) -> usize {
        self.notes.len() + self.marks.len()
    }

    /// The files whose marks are among them, each once.
    pub fn files(&self) -> Vec<String> {
        let mut files: Vec<String> = self.marks.iter().map(|mark| mark.resource_id.clone()).collect();
        files.sort();
        files.dedup();
        files
    }
}

impl Store {
    /// Remove these notes together, all of them or none: a mark goes from its page with what was written on it, a
    /// paper's own notes are emptied and the paper stays. One that is gone already is passed over.
    pub fn remove_notes(&mut self, chosen: &[Entry]) -> Result<Removed> {
        self.notes_together(|store| {
            let ids: HashSet<&str> = chosen.iter().filter(|entry| entry.mark.is_some()).map(|entry| entry.id.as_str()).collect();
            let mut removed = Removed::default();
            if !ids.is_empty() { removed.marks = store.pdf_annotations("", "")?.into_iter().filter(|mark| ids.contains(mark.id.as_str())).collect() }
            for mark in &removed.marks { store.remove_pdf_annotation(&mark.resource_id, &mark.id)? }
            for entry in chosen.iter().filter(|entry| entry.mark.is_none()) {
                let Some((notes, at)) = store.notes_now(&entry.paper_id)?.filter(|(notes, _)| !notes.trim().is_empty()) else { continue };
                store.db.execute("UPDATE papers SET notes = '', updated_at = ?2 WHERE id = ?1", params![entry.paper_id, now_iso()])?;
                removed.notes.push((entry.paper_id.clone(), notes, at));
            }
            Ok(removed)
        })
    }

    /// Put back what `remove_notes` took, as it was: the marks with their ids and times, the papers' notes. Notes
    /// written on a paper since are kept, under the ones that come back.
    pub fn put_back_notes(&mut self, removed: &Removed) -> Result<()> {
        self.notes_together(|store| {
            for mark in &removed.marks { store.restore_pdf_annotation(mark)? }
            for (paper, notes, at) in &removed.notes {
                let Some((since, _)) = store.notes_now(paper)? else { continue };
                let (notes, at) = if since.trim().is_empty() { (notes.clone(), at.clone()) } else { (format!("{}\n\n{since}", notes.trim_end()), now_iso()) };
                store.db.execute("UPDATE papers SET notes = ?2, updated_at = ?3 WHERE id = ?1", params![paper, notes, at])?;
            }
            Ok(())
        })
    }

    /// A paper's own notes and when its record was last written.
    fn notes_now(&self, paper: &str) -> Result<Option<(String, String)>> {
        Ok(self.db.query_row("SELECT notes, updated_at FROM papers WHERE id = ?1", [paper], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    /// Several writes as one: all of them are kept, or none.
    fn notes_together<T>(&mut self, write: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        self.db.execute_batch("SAVEPOINT notes_together")?;
        let written = write(self);
        self.db.execute_batch(if written.is_ok() { "RELEASE notes_together" } else { "ROLLBACK TO notes_together; RELEASE notes_together" })?;
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::TextStyle;
    use crate::figure::search_words;
    use crate::model::new_id;

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("wisp-notebook-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// A library of two papers: one with notes of its own, a highlight with a note on it and an underline in its
    /// main text and a sticky note in its attachment; one with a text box, and marks that say nothing.
    fn library(name: &str) -> (PathBuf, Store) {
        let root = folder(name);
        let source = root.join("source.pdf");
        std::fs::write(&source, b"%PDF-1.4 test source").unwrap();
        let mut store = Store::open(&root).unwrap();
        let roots = store.add_paper(Paper { title: "Auxin and the root stem cell niche".into(), authors: "Zhang, Wei; Li, Na".into(), year: Some(2021), tags: vec!["根".into()], notes: "先看图 3，再回头读方法。".into(), ..Default::default() }).unwrap();
        let leaves = store.add_paper(Paper { title: "Stomata under drought".into(), authors: "Okada, K".into(), year: Some(2019), ..Default::default() }).unwrap();
        let main = store.import_file(&roots.id, &source, "fulltext").unwrap();
        // Other bytes: the same file again would be the paper's main text again.
        let supplement = root.join("supplement.pdf");
        std::fs::write(&supplement, b"%PDF-1.4 test supplement").unwrap();
        let extra = store.import_file(&roots.id, &supplement, "supplement").unwrap();
        let other = store.import_file(&leaves.id, &source, "fulltext").unwrap();
        let lines = vec![[10., 20., 80., 30.]];
        let highlight = store.add_pdf_annotation(&roots.id, &main.id, 2, annotation::Kind::Highlight, "PLT gradients follow auxin maxima", &lines).unwrap();
        store.update_pdf_annotation_note(&main.id, &highlight.id, "和 Okada 2019 的结论相反").unwrap();
        store.add_pdf_annotation(&roots.id, &main.id, 5, annotation::Kind::Underline, "the quiescent centre", &lines).unwrap();
        store.add_pdf_shape(&roots.id, &extra.id, 1, annotation::Kind::Note, [40., 40., 40., 40.], "补充表 2 的样本量太小").unwrap();
        store.add_pdf_text(&leaves.id, &other.id, 3, [10., 10., 120., 40.], "ABA 处理 30 分钟", &TextStyle::default()).unwrap();
        // Nothing to read: a box with nothing written on it, a piece marked to be cut out.
        store.add_pdf_shape(&leaves.id, &other.id, 3, annotation::Kind::Box, [10., 60., 120., 90.], "").unwrap();
        store.add_pdf_shape(&leaves.id, &other.id, 4, annotation::Kind::Cut, [10., 60., 120., 90.], "").unwrap();
        (root, store)
    }

    #[test]
    fn a_library_s_notes_are_one_list() {
        let (root, mut store) = library("one");
        let held = Held::of("one", "One", &store).unwrap();
        assert_eq!(counts(&held.entries), [1, 2, 1, 1]);
        assert_eq!(held.entries.len(), 5);
        // Each names its paper, its file and its page; the attachment is counted as S1.
        let sticky = held.entries.iter().find(|entry| entry.mark == Some(annotation::Kind::Note)).unwrap();
        assert_eq!((sticky.kind, sticky.attachment, sticky.page, sticky.note.as_str()), (Kind::Comment, 1, 1, "补充表 2 的样本量太小"));
        let highlight = held.entries.iter().find(|entry| entry.kind == Kind::Highlight).unwrap();
        assert_eq!((highlight.attachment, highlight.page, highlight.quote.as_str(), highlight.note.as_str(), highlight.color.as_str()), (0, 2, "PLT gradients follow auxin maxima", "和 Okada 2019 的结论相反", annotation::COLORS[0]));
        assert_eq!(held.paper(&highlight.paper_id).map(|paper| paper.year), Some(Some(2021)));
        let own = held.entries.iter().find(|entry| entry.kind == Kind::Note).unwrap();
        assert_eq!((own.id.as_str(), own.mark, own.page, own.file.as_str()), (own.paper_id.as_str(), None, 0, ""));
        // The latest written first.
        assert!(held.entries.windows(2).all(|pair| pair[0].at >= pair[1].at));
        // Both papers have notes, and how many each has is what its row says.
        assert_eq!(held.papers.len(), 2);
        let noted = by_paper(&held.entries);
        assert_eq!(noted.get(&own.paper_id).copied(), Some(4));

        // A paper in the trash takes its notes out of the list; they come back with it.
        store.trash_paper(&own.paper_id).unwrap();
        let left = Held::of("one", "One", &store).unwrap();
        assert_eq!((counts(&left.entries), left.papers.len()), ([0, 1, 0, 0], 1));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn notes_are_narrowed_by_kind_paper_and_words() {
        let (root, store) = library("narrowed");
        let held = Held::of("narrowed", "Narrowed", &store).unwrap();
        let paper = |id: &str| held.paper(id);
        let all = listed(&held.entries, paper, None, None, &[]);
        assert_eq!(all, (0..5).collect::<Vec<_>>());
        let comments = listed(&held.entries, paper, Some(Kind::Comment), None, &[]);
        assert!(comments.len() == 2 && comments.iter().all(|&at| held.entries[at].kind == Kind::Comment));
        // One paper's alone: what the paper's own way to its notes shows.
        let roots = held.papers.iter().find(|paper| paper.year == Some(2021)).unwrap().id.clone();
        assert_eq!(listed(&held.entries, paper, None, Some(&roots), &[]).len(), 4);
        assert_eq!(listed(&held.entries, paper, Some(Kind::Comment), Some(&roots), &[]).len(), 1);
        // A word of the text marked, of what was written, or of the paper it is on.
        assert_eq!(listed(&held.entries, paper, None, None, &search_words("plt GRADIENTS")).len(), 1);
        assert_eq!(listed(&held.entries, paper, None, None, &search_words("样本量")).len(), 1);
        assert_eq!(listed(&held.entries, paper, None, None, &search_words("stomata")).len(), 1);
        assert_eq!(listed(&held.entries, paper, None, None, &search_words("zhang 根")).len(), 4);
        assert!(listed(&held.entries, paper, Some(Kind::Underline), None, &search_words("样本量")).is_empty());
        assert_eq!((Kind::from_key("highlights"), Kind::from_key("papers")), (Some(Kind::Highlight), None));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn libraries_are_listed_together() {
        let (first, one) = library("first");
        let (second, other) = library("second");
        let mut held = [Held::of("first", "First", &one).unwrap(), Held::of("second", "Second", &other).unwrap()];
        // Whatever the clock gave them: the second library's are the later, but for one of the first's.
        for (n, entry) in held[0].entries.iter_mut().enumerate() { entry.at = format!("2026-01-0{}", n + 1) }
        for (n, entry) in held[1].entries.iter_mut().enumerate() { entry.at = format!("2026-03-0{}", n + 1) }
        held[0].entries[4].at = "2026-05-06".into();
        let order = merged(&held);
        assert_eq!(order.len(), 10);
        assert_eq!((order[0], order[1], order[9]), ((0, 4), (1, 4), (0, 0)));
        // Written in the same moment: the library earlier on the shelf first.
        held[1].entries[4].at = "2026-05-06".into();
        assert_eq!(&merged(&held)[..2], [(0, 4), (1, 4)]);

        assert_eq!(shown(&held, &order, None, None, &[]), order);
        assert_eq!(shown(&held, &order, None, Some("second"), &[]).len(), 5);
        assert_eq!(shown(&held, &order, Some(Kind::Highlight), None, &[]).len(), 2);
        assert_eq!(shown(&held, &order, Some(Kind::Highlight), Some("first"), &search_words("auxin")).len(), 1);
        assert!(shown(&held, &order, None, Some("none"), &[]).is_empty());
        for root in [first, second] { let _ = std::fs::remove_dir_all(root); }
    }

    #[test]
    fn a_mark_on_a_paper_not_listed_is_left_out() {
        let (root, store) = library("left-out");
        let papers = store.list_papers().unwrap();
        let roots: Vec<&Paper> = papers.iter().filter(|paper| paper.year == Some(2021)).collect();
        let all = entries(&roots, &store.list_files().unwrap(), store.pdf_annotations("", "").unwrap());
        assert_eq!(counts(&all), [1, 1, 1, 1]);
        assert!(all.iter().all(|entry| entry.paper_id == roots[0].id));
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn notes_removed_together_come_back_as_they_were() {
        let (root, mut store) = library("removed");
        let before = Held::of("removed", "Removed", &store).unwrap().entries;
        let marks = store.pdf_annotations("", "").unwrap();
        // The paper's own notes, its highlight and the other paper's text box; the rest stays.
        let chosen: Vec<Entry> = before.iter().filter(|entry| matches!(entry.kind, Kind::Note | Kind::Highlight) || entry.mark == Some(annotation::Kind::Text)).cloned().collect();
        let removed = store.remove_notes(&chosen).unwrap();
        assert_eq!((removed.count(), removed.notes.len(), removed.files().len()), (3, 1, 2));
        let left = Held::of("removed", "Removed", &store).unwrap();
        assert_eq!(counts(&left.entries), [0, 1, 0, 1]);
        // The papers are all there, and the marks that say nothing too.
        assert_eq!((store.list_papers().unwrap().len(), store.pdf_annotations("", "").unwrap().len()), (2, marks.len() - 2));
        // Removed again, there is nothing left to take.
        assert_eq!(store.remove_notes(&chosen).unwrap(), Removed::default());

        store.put_back_notes(&removed).unwrap();
        assert_eq!(Held::of("removed", "Removed", &store).unwrap().entries, before);
        assert_eq!(store.pdf_annotations("", "").unwrap(), marks);

        // Notes written meanwhile are kept, under those that come back.
        let removed = store.remove_notes(&chosen).unwrap();
        let paper = removed.notes[0].0.clone();
        let mut written = store.get_paper(&paper).unwrap();
        written.notes = "后来写的".into();
        store.save_paper(&mut written).unwrap();
        store.put_back_notes(&removed).unwrap();
        assert_eq!(store.get_paper(&paper).unwrap().notes, "先看图 3，再回头读方法。\n\n后来写的");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn notes_come_back_all_or_none() {
        let (root, mut store) = library("together");
        let before = Held::of("together", "Together", &store).unwrap().entries;
        let mut removed = store.remove_notes(&before).unwrap();
        assert!(Held::of("together", "Together", &store).unwrap().entries.is_empty());
        // A mark whose file is gone cannot stand anywhere: nothing of the rest is written either.
        removed.marks.last_mut().unwrap().resource_id = "gone".into();
        assert!(store.put_back_notes(&removed).is_err());
        assert!(Held::of("together", "Together", &store).unwrap().entries.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
}
