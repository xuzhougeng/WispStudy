//! Is a PDF taken for the paper it is? Every PDF given (or found in a folder given, its folders included) is read as
//! an import reads it, the DOIs of its first two pages are asked about, and each record's title is held against the
//! pages (`lookup::is_of`, what `lookup::recognise` goes by):
//!
//!     cargo run --release -p wisp_net --example pdf_probe -- <a.pdf | folder>…
//!
//! A line a DOI: whether it is taken, how much of the title the pages show, the title. At the end, each record found is held against
//! the pages of every other file: the highest shares are how near a wrong record comes to being taken (`+` is one that is). Only the DOIs
//! are sent, to Crossref and Europe PMC; nothing of a library is read or written.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use wisp_core::lookup::{self, Identifier};
use wisp_core::model::Paper;

const WORKERS: usize = 6;

/// The first two pages of a file, a line on each DOI they print, and the records found.
fn read(file: &Path) -> (String, String, Vec<Paper>) {
    let (mut said, mut found) = (String::new(), vec![]);
    let pages = match wisp_core::fulltext::file_pages(file) {
        Ok(pages) => pages,
        Err(why) => return (String::new(), format!("    no text: {why}\n"), found),
    };
    let text = pages.iter().take(2).cloned().collect::<Vec<_>>().join("\n");
    for doi in lookup::find_dois(&text).into_iter().take(4) {
        match lookup::find(&Identifier::Doi(doi.clone()), &wisp_net::get_text) {
            Ok(paper) => {
                said.push_str(&format!("    {} {:.2} {doi} {}\n", if lookup::is_of(&paper, &text) { "taken  " } else { "refused" }, lookup::title_shown(&paper.title, &text), paper.title));
                found.push(paper);
            }
            Err(why) => said.push_str(&format!("    ---- {doi} {why}\n")),
        }
    }
    (text, said, found)
}

fn main() {
    let mut files: Vec<PathBuf> = vec![];
    for arg in std::env::args().skip(1).map(PathBuf::from) {
        if arg.is_dir() { files.extend(wisp_core::import::folder_pdfs(&arg).into_iter().map(|(path, _)| path)) } else { files.push(arg) }
    }
    // A few files side by side, as an import reads them; what each gave is printed in the order of the files.
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, String, String, Vec<Paper>)>> = Mutex::default();
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                while let Some((n, file)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|n| files.get(n).map(|file| (n, file))) {
                    let (text, said, found) = read(file);
                    done.lock().unwrap().push((n, text, said, found));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(n, ..)| *n);
    for (n, _, said, _) in &done { print!("{n} {}\n{said}", files[*n].file_name().unwrap_or_default().to_string_lossy()) }
    let texts: Vec<&str> = done.iter().map(|(_, text, ..)| text.as_str()).collect();
    let records: Vec<(usize, &Paper)> = done.iter().flat_map(|(n, _, _, found)| found.iter().map(move |paper| (*n, paper))).collect();
    let mut others: Vec<(bool, f32, usize, &str)> = records.iter().flat_map(|(of, paper)| texts.iter().enumerate().filter(move |(n, _)| *n != *of).map(|(n, text)| (lookup::is_of(paper, text), lookup::title_shown(&paper.title, text), n, paper.title.as_str()))).collect();
    others.sort_by(|a, b| (b.0, b.1).partial_cmp(&(a.0, a.1)).unwrap());
    println!("\n{} records against the pages of other files, the highest:", others.len());
    for (taken, share, n, title) in others.iter().take(25) { println!("  {} {share:.2} file {n}: {title}", if *taken { '+' } else { ' ' }) }
}
