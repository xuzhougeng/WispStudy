//! The papers of every library on the shelf, looked through at once: what the palette (⌘K / Ctrl+K) finds on the
//! home page, where no library is open. Each library is read once when the palette opens, and what each paper is
//! found by is made then (`filter::haystack`, what a library's search box looks through), so a keystroke only
//! looks through words already made. Nothing is written.

use crate::filter;
use crate::libraries::LibraryInfo;
use crate::model::Paper;
use crate::store::{DB_FILE, Store};

/// A paper of a library on the shelf, as the palette lists it.
#[derive(Clone, Debug)]
pub struct Shelved {
    /// Its place in the shelf the papers were read from.
    pub library: usize,
    /// The paper's record, but for its abstract: that is in `hay`.
    pub paper: Paper,
    title: String,
    hay: String,
}

impl Shelved {
    /// Whether the paper holds every one of `words` (lower case): `Some(true)` in its title, `Some(false)` only in the
    /// rest of what a search looks through, None when a word is nowhere.
    pub fn holds(&self, words: &[String]) -> Option<bool> {
        if words.iter().all(|word| self.title.contains(word.as_str())) { return Some(true) }
        words.iter().all(|word| self.hay.contains(word.as_str())).then_some(false)
    }
}

/// What a library on the shelf is called and coloured, beside its papers.
#[derive(Clone, Debug)]
pub struct Shelf {
    pub libraries: Vec<(String, String, String)>,
    pub papers: Vec<Shelved>,
    /// The libraries that could not be read (their folder is gone, their database is a newer build's), by name.
    pub failed: Vec<String>,
}

impl Shelf {
    /// The id, name and colour of the library a paper is in.
    pub fn library(&self, at: usize) -> Option<(&str, &str, &str)> {
        self.libraries.get(at).map(|(id, name, color)| (id.as_str(), name.as_str(), color.as_str()))
    }
}

/// Read the papers of the libraries `shelf`, in its order, each library's newest first. Those waiting in 筛选
/// and those in the trash are not read: they are not in a library's list either.
pub fn read(shelf: &[LibraryInfo]) -> Shelf {
    let (mut libraries, mut papers, mut failed) = (vec![], vec![], vec![]);
    for info in shelf {
        // `Store::open` makes a library where there is none: one gone stays gone.
        if !info.dir.join(DB_FILE).is_file() {
            failed.push(info.name.clone());
            continue;
        }
        let listed = Store::open(&info.dir).and_then(|store| store.list_papers());
        let Ok(listed) = listed else {
            failed.push(info.name.clone());
            continue;
        };
        let library = libraries.len();
        libraries.push((info.id.clone(), info.name.clone(), info.color.clone()));
        papers.extend(listed.into_iter().map(|mut paper| {
            let hay = filter::haystack(&paper);
            paper.abstract_text = String::new();
            Shelved { library, title: paper.title.to_lowercase(), paper, hay }
        }));
    }
    Shelf { libraries, papers, failed }
}

/// The papers that hold every word of `query`, at most `most` of them: those whose title holds them all first, then
/// the rest, each in the shelf's order. Nothing for a query of no words.
pub fn find(papers: &[Shelved], query: &str, most: usize) -> Vec<usize> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    if words.is_empty() { return vec![] }
    let holds = |text: &str| words.iter().all(|word| text.contains(word.as_str()));
    let (mut titled, mut rest) = (vec![], vec![]);
    for (at, one) in papers.iter().enumerate() {
        if holds(&one.title) { titled.push(at) } else if holds(&one.hay) && rest.len() < most { rest.push(at) }
        if titled.len() >= most { break }
    }
    titled.extend(rest);
    titled.truncate(most);
    titled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::new_id;
    use std::path::PathBuf;

    fn library(name: &str, papers: &[Paper]) -> (PathBuf, LibraryInfo) {
        let root = std::env::temp_dir().join(format!("wisp-shelf-find-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&root).unwrap();
        let mut store = Store::open(&root).unwrap();
        for paper in papers { store.add_paper(paper.clone()).unwrap(); }
        (root.clone(), LibraryInfo { id: format!("L-{name}"), name: name.into(), color: "blue".into(), dir: root, ..Default::default() })
    }

    #[test]
    fn papers_of_every_library_are_found_title_first() {
        let (first, roots) = library("roots", &[
            Paper { title: "Auxin and the root stem cell niche".into(), authors: "Zhang, Wei".into(), year: Some(2021), ..Default::default() },
            Paper { title: "Lateral roots".into(), abstract_text: "Auxin maxima mark where a lateral root begins.".into(), ..Default::default() },
        ]);
        let (second, leaves) = library("leaves", &[Paper { title: "Stomata under drought".into(), tags: vec!["auxin".into()], authors: "Okada, K".into(), ..Default::default() }]);
        // A folder no system has: `/nonexistent` is on drive D: of a Windows machine, and anyone may make it there.
        let missing = std::env::temp_dir().join(format!("wisp-shelf-find-gone-{}", new_id("T")));
        let gone = LibraryInfo { id: "L-gone".into(), name: "gone".into(), dir: missing.clone(), ..Default::default() };
        let shelf = read(&[roots, gone, leaves]);
        assert_eq!(shelf.failed, ["gone"]);
        // Reading made nothing in its place.
        assert!(!missing.exists());
        assert_eq!(shelf.libraries.len(), 2);
        assert_eq!(shelf.papers.len(), 3);
        // The abstract is looked through, and not kept twice.
        assert!(shelf.papers.iter().all(|one| one.paper.abstract_text.is_empty()));

        let titles = |found: Vec<usize>| found.into_iter().map(|at| shelf.papers[at].paper.title.clone()).collect::<Vec<_>>();
        // The title that says it first, then the abstract and the tag, in the shelf's order; whatever the case.
        assert_eq!(titles(find(&shelf.papers, "AUXIN", 10)), ["Auxin and the root stem cell niche", "Lateral roots", "Stomata under drought"]);
        assert_eq!(shelf.library(shelf.papers[find(&shelf.papers, "stomata", 10)[0]].library).map(|(id, ..)| id), Some("L-leaves"));
        // Every word, wherever each is; the year and the authors too.
        assert_eq!(titles(find(&shelf.papers, "zhang 2021", 10)), ["Auxin and the root stem cell niche"]);
        assert_eq!(titles(find(&shelf.papers, "Zhang2021", 10)), ["Auxin and the root stem cell niche"]);
        assert_eq!(titles(find(&shelf.papers, "auxin drought", 10)), ["Stomata under drought"]);
        assert_eq!(find(&shelf.papers, "auxin", 2).len(), 2);
        assert!(find(&shelf.papers, "  ", 10).is_empty());
        assert!(find(&shelf.papers, "cytokinin", 10).is_empty());
        for root in [first, second] { let _ = std::fs::remove_dir_all(root); }
    }
}
