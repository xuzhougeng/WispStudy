//! EPUB books as full texts: the package read (`META-INF/container.xml` → the OPF), its record (title, authors,
//! year), its table of contents, and its chapters in reading order as pieces to draw (`Piece`).
//!
//! An EPUB has no pages, and everything that works on a full text counts by them: the search for passages, a
//! citation `[P3 p.12 "…"]`, the parts of `read_fulltext`. So a book is cut into pages here (`paged`): stretches of
//! about a printed page, ended between two paragraphs, at each file of the book and at each large heading. They are
//! the same for the same file every time, so the text kept in the database (`texts`) and the pages the window draws
//! are one count. **A change to how pages are cut, or to what of a chapter is read, moves the numbers of citations
//! made before**: the kept texts have to be read again with it.
//!
//! The XHTML is read by a reader of its own that forgives what is not closed: books in the wild are often HTML
//! with another name.

use crate::annotation::Place;
use crate::docx::Zip;
use crate::markdown::{Marks, Rich};
use crate::model::Paper;
use crate::structure::is_cjk;
use crate::webpage::{attributes, percent_decoded};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

pub const EXTENSION: &str = "epub";

/// Said of a file that is no EPUB, or one with its insides damaged.
pub const BROKEN: &str = "解析不了这个 EPUB：文件不完整，或者不是 EPUB 格式。";
/// Said of a book sold with a lock on it.
pub const PROTECTED: &str = "这本 EPUB 带版权保护（DRM），内容是加密的，只能在购买它的应用里阅读。";
/// Said of a book of pictures.
pub const NO_WORDS: &str = "这本 EPUB 里没有文字，多半是整页的图片。";

/// Whether a path names an EPUB: a file, or the folder Apple Books keeps one as (`packed`).
pub fn is_epub(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION)) && (path.is_file() || path.join("META-INF/container.xml").is_file())
}

/// How much text makes a page, a Chinese character counting as `CJK_WEIGHT` letters.
const PAGE: usize = 2600;
const CJK_WEIGHT: usize = 3;
/// A large heading begins a page of its own once the page before it is this full.
const ENOUGH: usize = PAGE / 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// Its level, 1 to 6.
    Heading(u8),
    /// An item of a list, with what stands before it (`•`, `3.`); empty for a further paragraph of the same item.
    Item(String),
    /// Kept as it is broken into lines.
    Code,
    /// Rows of cells; the first `head` rows are headings.
    Table { rows: Vec<Vec<Rich>>, head: usize },
    /// The book's own path of a picture (`Book::picture`), and what it says of it.
    Picture { file: String, alt: String },
    /// A formula that stands alone, its TeX.
    Math(String),
    Rule,
}

/// A paragraph, a heading, a picture: what is drawn as one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub kind: Kind,
    /// Its words with their marks. A link inside the book is `#` and the piece it leads to (`#120`).
    pub text: Rich,
    /// How deep it stands in lists and quotations.
    pub indent: usize,
    pub quote: bool,
}

impl Piece {
    /// Its words as a full text has them.
    pub fn words(&self) -> String {
        match &self.kind {
            Kind::Table { rows, .. } => rows.iter().map(|row| row.iter().map(|cell| cell.text.replace('\n', " ")).collect::<Vec<_>>().join(" | ")).collect::<Vec<_>>().join("\n"),
            Kind::Item(mark) if !mark.is_empty() => format!("{mark} {}", self.text.text),
            Kind::Math(tex) => crate::math::linear(tex),
            _ => self.text.text.clone(),
        }
    }
}

/// A line of the table of contents: how deep, what it says, and the piece it leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub depth: usize,
    pub title: String,
    pub piece: usize,
}

/// A book read.
pub struct Book {
    pub record: Paper,
    pub contents: Vec<Entry>,
    pub pieces: Vec<Piece>,
    /// The first piece of each page.
    pub pages: Vec<usize>,
    /// The file it was read from, where its pictures are; for a file that is no archive (`flowing`), the pictures written into it.
    zip: Zip,
}

impl Book {
    pub fn open(path: &Path) -> Result<Book> {
        Book::read(&bytes(path)?)
    }

    pub fn read(bytes: &[u8]) -> Result<Book> {
        // `Zip` speaks of Word files.
        let zip = Zip::read(bytes).map_err(|_| anyhow!(BROKEN))?;
        let text = |name: &str| zip.text(name).unwrap_or_default();
        let Some(opf) = opf_of(&zip) else { bail!(BROKEN) };
        let package = Package::read(&text(&opf), &opf);
        let locked = locked(&text("META-INF/encryption.xml"));
        if package.spine.iter().any(|part| locked.contains(part)) { bail!(PROTECTED) }
        let mut reader = Reader::default();
        for part in package.spine.iter().filter(|part| zip.has(part)) {
            reader.part(part, &text(part));
        }
        if reader.pieces.is_empty() { bail!(BROKEN) }
        let contents = package.contents(&zip).into_iter().filter_map(|(depth, title, to)| Some(Entry { depth, title, piece: place(&reader.places, &to)? })).collect();
        Ok(Book::of(package.record, contents, reader, zip))
    }

    /// What was read put together: its links led to the pieces they name, its pages cut. `zip` has its pictures.
    pub(crate) fn of(record: Paper, contents: Vec<Entry>, read: Reader, zip: Zip) -> Book {
        let Reader { mut pieces, places, starts, .. } = read;
        for piece in &mut pieces {
            let cells = match &mut piece.kind { Kind::Table { rows, .. } => rows.as_mut_slice(), _ => &mut [] };
            for rich in std::iter::once(&mut piece.text).chain(cells.iter_mut().flatten()) { lead(rich, &places) }
        }
        let pages = paged(&pieces, &starts);
        Book { record, contents, pieces, pages, zip }
    }

    /// The pieces of the page `n`, counted from 0.
    pub fn page(&self, n: usize) -> std::ops::Range<usize> {
        let at = |n: usize| self.pages.get(n).copied().unwrap_or(self.pieces.len());
        at(n)..at(n + 1)
    }

    /// The page a piece is on, counted from 0.
    pub fn page_of(&self, piece: usize) -> usize {
        self.pages.partition_point(|start| *start <= piece).saturating_sub(1)
    }

    /// The text of each page.
    pub fn texts(&self) -> Vec<String> {
        (0..self.pages.len()).map(|n| self.pieces[self.page(n)].iter().map(Piece::words).filter(|words| !words.trim().is_empty()).collect::<Vec<_>>().join("\n\n")).collect()
    }

    /// The bytes of a picture of the book.
    pub fn picture(&self, file: &str) -> Option<Vec<u8>> {
        self.zip.get(file).ok().flatten()
    }

    /// The book as a phone draws it (`read_book`, `docs/dev/mobile.md`, "The EPUB reader"): the first piece of each page,
    /// the contents and the pieces, everything counted from 0. What is empty or not so of a piece is left out.
    pub fn json(&self) -> Value {
        let pieces: Vec<Value> = self.pieces.iter().map(|piece| {
            let mut out = match &piece.kind {
                Kind::Text => json!({"kind": "text"}),
                Kind::Heading(level) => json!({"kind": "heading", "level": level}),
                Kind::Item(mark) => json!({"kind": "item", "mark": mark}),
                Kind::Code => json!({"kind": "code"}),
                Kind::Rule => json!({"kind": "rule"}),
                Kind::Table { rows, head } => json!({"kind": "table", "head": head, "rows": rows.iter().map(|row| row.iter().map(runs).collect()).collect::<Vec<Vec<Value>>>()}),
                Kind::Math(tex) => json!({"kind": "math", "tex": tex, "said": crate::math::linear(tex)}),
                Kind::Picture { file, alt } => {
                    let size = self.picture(file).and_then(|bytes| image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok());
                    let mut out = json!({"kind": "picture", "file": file, "alt": alt});
                    if let Some((width, height)) = size { (out["width"], out["height"]) = (json!(width), json!(height)) }
                    out
                }
            };
            if !piece.text.text.is_empty() { out["text"] = runs(&piece.text) }
            if piece.indent > 0 { out["indent"] = json!(piece.indent) }
            if piece.quote { out["quote"] = json!(true) }
            out
        }).collect();
        let contents: Vec<Value> = self.contents.iter().map(|entry| json!({"depth": entry.depth, "title": entry.title, "piece": entry.piece})).collect();
        json!({"title": self.record.title, "pages": self.pages, "contents": contents, "pieces": pieces})
    }

    /// Where words marked stand now: where they were marked, while those are the words there, else in the piece the
    /// quotation is found in nearest to the page `n` (from 0).
    pub fn marked(&self, place: Option<&Place>, n: usize, quote: &str) -> Option<Place> {
        let cell = |piece: usize, cell: usize| match &self.pieces.get(piece)?.kind { Kind::Table { rows, .. } => rows.iter().flatten().nth(cell), _ => (cell == 0).then_some(&self.pieces[piece].text) };
        if let Some(place) = place && cell(place.piece, place.cell).and_then(|rich| rich.text.get(place.start..place.end)) == Some(quote) { return Some(place.clone()) }
        let within = |piece: usize| (0..).map_while(|at| Some((at, cell(piece, at)?))).find_map(|(at, rich)| {
            let range = crate::fulltext::find_text(&rich.text, quote).into_iter().next()?;
            Some(Place { piece, cell: at, start: range.start, end: range.end })
        });
        // A word or two is too little to be looked for as a quotation is: the nearest place that has it.
        let from = place.map_or_else(|| self.page(n).start, |place| place.piece);
        self.find(n, quote).and_then(within).or_else(|| {
            let mut near: Vec<usize> = (0..self.pieces.len()).collect();
            near.sort_by_key(|piece| piece.abs_diff(from));
            near.into_iter().find_map(within)
        })
    }

    /// The piece on the page `n` (from 0) a quotation begins in, or the nearest page's that has it.
    pub fn find(&self, n: usize, quote: &str) -> Option<usize> {
        let whole = crate::fulltext::bare(quote);
        let mut pages: Vec<usize> = (0..self.pages.len()).collect();
        pages.sort_by_key(|page| page.abs_diff(n));
        for length in [whole.chars().count(), 40, 20] {
            let wanted: String = whole.chars().take(length).collect();
            if wanted.chars().count() < 6 { break }
            for &page in &pages {
                // A quotation may run over the end of a paragraph: found in the page, then in which piece it begins.
                let mut text = String::new();
                let starts: Vec<(usize, usize)> = self.page(page).map(|at| { let from = text.len(); text.push_str(&crate::fulltext::bare(&self.pieces[at].words())); (from, at) }).collect();
                if let Some(at) = text.find(&wanted) { return starts.iter().rev().find(|(from, _)| *from <= at).map(|(_, piece)| *piece) }
            }
        }
        None
    }
}

/// A text as its runs, each `[words]`, `[words, marks]` or `[words, marks, link]`. The marks are letters: `b` bold,
/// `i` italic, `s` struck out, `u` underlined, `c` code, `m` a formula in words, `^` raised, `_` lowered.
fn runs(rich: &Rich) -> Value {
    rich.spans().map(|(range, marks)| {
        let letters: String = [(marks.bold, 'b'), (marks.italic, 'i'), (marks.strike, 's'), (marks.underline, 'u'), (marks.code, 'c'), (marks.math, 'm'), (marks.sup, '^'), (marks.sub, '_')].into_iter().filter(|(on, _)| *on).map(|(_, letter)| letter).collect();
        let words = &rich.text[range];
        match &marks.link {
            Some(link) => json!([words, letters, link]),
            None if letters.is_empty() => json!([words]),
            None => json!([words, letters]),
        }
    }).collect()
}

/// The text of the EPUB at `path`, page by page, as `fulltext::file_pages` keeps it.
pub fn file_pages(path: &Path) -> Result<Vec<String>, String> {
    taken(path).1
}

/// A book about to join a library: the record it gives of itself, and its text page by page. One that cannot be read
/// has neither, and one behind a lock still says what it is.
pub fn taken(path: &Path) -> (Option<Paper>, Result<Vec<String>, String>) {
    let read = bytes(path).map(|bytes| (package(&bytes), Book::read(&bytes)));
    let (record, book) = match read { Ok(read) => read, Err(e) => return (None, Err(e.to_string())) };
    let pages = book.map_err(|e| e.to_string()).map(|book| book.texts()).and_then(|pages| if pages.iter().all(|page| page.trim().is_empty()) { Err(NO_WORDS.into()) } else { Ok(pages) });
    (record.filter(|record| !record.title.is_empty()), pages)
}

fn package(bytes: &[u8]) -> Option<Paper> {
    let zip = Zip::read(bytes).ok()?;
    let opf = opf_of(&zip)?;
    Some(Package::read(&zip.text(&opf).ok()?, &opf).record)
}

/// A book's file with the names of what a translation of it changes (`inplace::epub`).
pub(crate) struct Parts {
    pub zip: Zip,
    pub opf: String,
    /// The chapters in reading order, those that are there.
    pub spine: Vec<String>,
    pub nav: Option<String>,
    pub ncx: Option<String>,
}

impl Parts {
    pub fn read(bytes: &[u8]) -> Result<Parts> {
        // `Zip` speaks of Word files.
        let zip = Zip::read(bytes).map_err(|_| anyhow!(BROKEN))?;
        let Some(opf) = opf_of(&zip) else { bail!(BROKEN) };
        let Package { mut spine, nav, ncx, .. } = Package::read(&zip.text(&opf).unwrap_or_default(), &opf);
        let locked = locked(&zip.text("META-INF/encryption.xml").unwrap_or_default());
        if spine.iter().any(|part| locked.contains(part)) { bail!(PROTECTED) }
        spine.retain(|part| zip.has(part));
        if spine.is_empty() { bail!(BROKEN) }
        let there = |name: &String| zip.has(name);
        let (nav, ncx) = (nav.filter(there), ncx.filter(there));
        Ok(Parts { zip, opf, spine, nav, ncx })
    }
}

/// Where the book's package document is in its file.
fn opf_of(zip: &Zip) -> Option<String> {
    let named = elements(&zip.text("META-INF/container.xml").unwrap_or_default()).find(|(name, _, _)| name == "rootfile").and_then(|(_, attrs, _)| value(&attrs, "full-path")).map(|path| percent_decoded(&path)).filter(|path| zip.has(path));
    named.or_else(|| zip.names().find(|name| name.ends_with(".opf")).map(str::to_string))
}

/// The bytes of an EPUB: the file's, or the folder's of Apple Books as the one file it is anywhere else.
pub fn bytes(path: &Path) -> Result<Vec<u8>> {
    if path.is_dir() { packed(path) } else { std::fs::read(path).map_err(|e| anyhow!("无法读取文件：{e}")) }
}

/// The folder Apple Books keeps a book as, as the one file it is anywhere else.
pub fn packed(folder: &Path) -> Result<Vec<u8>> {
    fn walk(dir: &Path, root: &Path, zip: &mut Zip) -> Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        for path in entries {
            if path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')) || path.is_symlink() { continue }
            if path.is_dir() { walk(&path, root, zip)?; continue }
            let name = path.strip_prefix(root)?.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            if name != "mimetype" { zip.set(&name, &std::fs::read(&path)?) }
        }
        Ok(())
    }
    let mut zip = Zip::default();
    // First in the file, and not packed: what a reader tells an EPUB by.
    zip.set("mimetype", b"application/epub+zip");
    walk(folder, folder, &mut zip)?;
    Ok(zip.write())
}

// ---- the package

#[derive(Default)]
struct Package {
    record: Paper,
    /// The chapters' files in reading order.
    spine: Vec<String>,
    /// The navigation document of EPUB 3, and the NCX of EPUB 2.
    nav: Option<String>,
    ncx: Option<String>,
}

impl Package {
    fn read(xml: &str, opf: &str) -> Package {
        let mut out = Package::default();
        let mut manifest: HashMap<String, String> = HashMap::new();
        let (mut titles, mut authors, mut dois) = (vec![], vec![], vec![]);
        let mut roles: HashMap<String, String> = HashMap::new();
        for (name, attrs, inner) in elements(xml) {
            let said = || plain(inner);
            match name.as_str() {
                "item" => {
                    let (Some(id), Some(href)) = (value(&attrs, "id"), value(&attrs, "href")) else { continue };
                    let path = beside(opf, &href);
                    if value(&attrs, "properties").is_some_and(|p| p.split_whitespace().any(|p| p == "nav")) { out.nav = Some(path.clone()) }
                    if value(&attrs, "media-type").is_some_and(|kind| kind == "application/x-dtbncx+xml") { out.ncx = Some(path.clone()) }
                    manifest.insert(id, path);
                }
                // What stands apart from the reading order (`linear="no"`: notes, a large table) is part of the book all the same.
                "itemref" => out.spine.extend(value(&attrs, "idref").and_then(|id| manifest.get(&id).cloned())),
                "title" => titles.push(said()),
                "creator" => authors.push((value(&attrs, "id").unwrap_or_default(), value(&attrs, "role").unwrap_or_default(), said())),
                "meta" if value(&attrs, "property").as_deref() == Some("role") => { roles.insert(value(&attrs, "refines").unwrap_or_default().trim_start_matches('#').to_string(), said()); }
                "date" if out.record.year.is_none() => out.record.year = year(&said()),
                "publisher" if out.record.journal.is_empty() => out.record.journal = said(),
                "description" if out.record.abstract_text.is_empty() => {
                    // Often HTML written as text: its tags go once more.
                    out.record.abstract_text = plain(&entities(inner));
                }
                "identifier" | "source" => dois.extend(crate::lookup::find_dois(&said())),
                _ => {}
            }
        }
        let written = |id: &String, role: &String| { let role = if role.is_empty() { roles.get(id).map_or("", String::as_str) } else { role }; role.is_empty() || role == "aut" };
        let mut names: Vec<String> = authors.iter().filter(|(id, role, _)| written(id, role)).map(|(.., name)| name.clone()).collect();
        // A book with editors alone.
        if names.is_empty() { names = authors.into_iter().map(|(.., name)| name).collect() }
        out.record.authors = names.into_iter().filter(|name| !name.is_empty()).collect::<Vec<_>>().join("; ");
        out.record.title = titles.into_iter().find(|title| !title.is_empty()).unwrap_or_default();
        out.record.doi = dois.into_iter().next().unwrap_or_default();
        out.record.publication_status = "published".into();
        out
    }

    /// The table of contents: how deep, the words, and the file with its `#` the line leads to.
    fn contents(&self, zip: &Zip) -> Vec<(usize, String, String)> {
        let mut out = vec![];
        if let Some(nav) = &self.nav { out = nav_lines(&zip.text(nav).unwrap_or_default(), nav) }
        if let Some(ncx) = self.ncx.as_ref().filter(|_| out.is_empty()) { out = ncx_lines(&zip.text(ncx).unwrap_or_default(), ncx) }
        out
    }
}

/// The year a date says: its first four digits in a row, when a book could be of it.
pub(crate) fn year(date: &str) -> Option<i32> {
    date.split(|c: char| !c.is_ascii_digit()).find(|part| part.len() == 4).and_then(|part| part.parse().ok()).filter(|year| (1400..2100).contains(year))
}

fn nav_lines(html: &str, file: &str) -> Vec<(usize, String, String)> {
    let (mut out, mut depth, mut inside): (Vec<(usize, String, String)>, usize, bool) = (vec![], 0, false);
    let mut link: Option<(String, String)> = None;
    for token in tokens(html) {
        match token {
            // The first list of a file that does not say which it is (`toc`, `page-list`, `landmarks`).
            Token::Open(name, attrs, _) if name == "nav" => inside = value(&attrs, "type").is_none_or(|kind| kind.split_whitespace().any(|kind| kind == "toc")) && out.is_empty(),
            Token::Close(name) if name == "nav" => inside = false,
            _ if !inside => {}
            Token::Open(name, ..) if name == "ol" => depth += 1,
            Token::Close(name) if name == "ol" => depth = depth.saturating_sub(1),
            Token::Open(name, attrs, _) if name == "a" => link = value(&attrs, "href").map(|href| (beside(file, &href), String::new())),
            Token::Close(name) if name == "a" => if let Some((to, said)) = link.take() {
                let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
                if !said.is_empty() { out.push((depth.saturating_sub(1), said, to)) }
            },
            Token::Text(text) => if let Some((_, said)) = &mut link { said.push_str(&entities(text)) },
            _ => {}
        }
    }
    out
}

fn ncx_lines(xml: &str, file: &str) -> Vec<(usize, String, String)> {
    let (mut out, mut depth, mut label): (Vec<(usize, String, String)>, usize, Option<String>) = (vec![], 0, None);
    let mut said = String::new();
    for token in tokens(xml) {
        match token {
            Token::Open(name, ..) if name == "navpoint" => depth += 1,
            Token::Close(name) if name == "navpoint" => depth = depth.saturating_sub(1),
            Token::Open(name, ..) if name == "navlabel" && depth > 0 => label = Some(String::new()),
            Token::Close(name) if name == "navlabel" => said = label.take().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "),
            Token::Open(name, attrs, _) if name == "content" && depth > 0 => if let Some(src) = value(&attrs, "src").filter(|_| !said.is_empty()) { out.push((depth - 1, std::mem::take(&mut said), beside(file, &src))) },
            Token::Text(text) => if let Some(label) = &mut label { label.push_str(&entities(text)) },
            _ => {}
        }
    }
    out
}

/// The files that are encrypted. Fonts are scrambled in many a free book, which is no lock on its words.
fn locked(xml: &str) -> Vec<String> {
    elements(xml).filter(|(name, ..)| name == "cipherreference").filter_map(|(_, attrs, _)| value(&attrs, "uri")).map(|uri| percent_decoded(uri.trim_start_matches('/'))).collect()
}

/// A path as a file of the book names it, from the book's root, its `#` kept.
fn beside(file: &str, href: &str) -> String {
    let (path, fragment) = href.trim().split_once('#').map_or((href.trim(), None), |(path, fragment)| (path, Some(fragment)));
    let path = percent_decoded(path);
    let mut parts: Vec<&str> = if path.is_empty() { file.split('/').collect() } else if path.starts_with('/') { vec![] } else { file.split('/').collect::<Vec<_>>().split_last().map_or(vec![], |(_, folder)| folder.to_vec()) };
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => { parts.pop(); }
            part => parts.push(part),
        }
    }
    let path = parts.join("/");
    match fragment { Some(fragment) if !fragment.is_empty() => format!("{path}#{}", percent_decoded(fragment)), _ => path }
}

/// The piece a file and its `#` lead to; the file's beginning, when it has no such place.
fn place(places: &HashMap<String, usize>, to: &str) -> Option<usize> {
    places.get(to).or_else(|| places.get(to.split('#').next()?)).copied()
}

/// The links of a text to places of the book as the pieces they lead to; one that leads nowhere is words.
fn lead(rich: &mut Rich, places: &HashMap<String, usize>) {
    if !rich.runs.iter().any(|(_, marks)| marks.link.is_some()) { return }
    let whole = std::mem::take(rich);
    for (range, marks) in whole.spans() {
        let link = marks.link.as_ref().and_then(|link| if outside(link) { Some(link.clone()) } else { place(places, link).map(|piece| format!("#{piece}")) });
        rich.push(&whole.text[range], Marks { link, ..marks.clone() });
    }
}

pub(crate) fn outside(link: &str) -> bool {
    ["http://", "https://", "mailto:"].iter().any(|scheme| link.get(..scheme.len()).is_some_and(|head| head.eq_ignore_ascii_case(scheme)))
}

/// Where pages begin: at each file of the book (`starts`), at a large heading with enough before it, and where a page is
/// full. A page without words (a cover, a plate) is one with what follows it.
fn paged(pieces: &[Piece], starts: &[usize]) -> Vec<usize> {
    let (mut pages, mut size) = (vec![0], 0);
    for (at, piece) in pieces.iter().enumerate() {
        let weight: usize = piece.words().chars().map(|c| if is_cjk(c) { CJK_WEIGHT } else { 1 }).sum();
        let large = matches!(piece.kind, Kind::Heading(1..=2)) && size >= ENOUGH;
        // A heading does not stand alone at the foot of a page.
        let headed = at > 0 && matches!(pieces[at - 1].kind, Kind::Heading(_)) && size < PAGE;
        let full = size + weight / 2 > PAGE && !headed;
        if size > 0 && at > *pages.last().unwrap_or(&0) && (starts.binary_search(&at).is_ok() || large || full) {
            pages.push(at);
            size = 0;
        }
        size += weight;
    }
    pages
}

// ---- XML and XHTML

enum Token<'a> {
    /// A name in lowercase without its prefix, its attributes, and whether it closed itself.
    Open(String, Vec<(String, String)>, bool),
    Close(String),
    Text(&'a str),
}

/// A name without its prefix (`dc:title`, `epub:type`, `opf:role`).
pub(crate) fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase()
}

pub(crate) fn value(attrs: &[(String, String)], name: &str) -> Option<String> {
    attrs.iter().find(|(known, _)| known == name).or_else(|| attrs.iter().find(|(known, _)| local(known) == name)).map(|(_, value)| value.clone())
}

fn tokens(text: &str) -> impl Iterator<Item = Token<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        loop {
            let rest = text.get(at..).filter(|rest| !rest.is_empty())?;
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                at += end;
                return Some(Token::Text(&rest[..end]));
            }
            let after = |close: &str| rest.find(close).map_or(rest.len(), |n| n + close.len());
            if rest.starts_with("<!--") { at += after("-->"); continue }
            if let Some(kept) = rest.strip_prefix("<![CDATA[") {
                at += after("]]>");
                return Some(Token::Text(&kept[..kept.find("]]>").unwrap_or(kept.len())]));
            }
            if rest.starts_with("<!") || rest.starts_with("<?") { at += after(">"); continue }
            let closing = rest.starts_with("</");
            let from = if closing { 2 } else { 1 };
            let length = rest[from..].find(|c: char| c.is_whitespace() || matches!(c, '>' | '/')).unwrap_or(rest.len() - from);
            // `a < b`, not escaped.
            if length == 0 || !rest[from..].starts_with(|c: char| c.is_alphabetic()) { at += 1; return Some(Token::Text(&rest[..1])) }
            let name = local(&rest[from..from + length]);
            let (attrs, end) = attributes(rest, from + length);
            at += end;
            if closing { return Some(Token::Close(name)) }
            return Some(Token::Open(name, attrs, rest[..end].ends_with("/>")));
        }
    })
}

/// Every element with what stands in it as it is written, up to the first end of an element of its name.
fn elements(xml: &str) -> impl Iterator<Item = (String, Vec<(String, String)>, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        loop {
            let rest = &xml[at..];
            let open = rest.find('<')?;
            let tag = &rest[open..];
            if tag.starts_with("<!--") { at += open + tag.find("-->").map_or(tag.len(), |n| n + 3); continue }
            let length = tag[1..].find(|c: char| c.is_whitespace() || matches!(c, '>' | '/')).unwrap_or(tag.len() - 1);
            if length == 0 || !tag[1..].starts_with(|c: char| c.is_alphabetic()) { at += open + 1; continue }
            let written = &tag[1..1 + length];
            let (attrs, end) = attributes(tag, 1 + length);
            at += open + end;
            let inner = if tag[..end].ends_with("/>") { "" } else { tag[end..].find(&format!("</{written}")).map_or("", |n| &tag[end..end + n]) };
            return Some((local(written), attrs, inner));
        }
    })
}

/// The words of a stretch of XML, on one line.
pub(crate) fn plain(xml: &str) -> String {
    // A tag within a line (`<b>`) parts no words; one that ends a line does.
    let parts = |name: &str| !matches!(name, "a" | "b" | "i" | "em" | "strong" | "span" | "sub" | "sup" | "small" | "u" | "font" | "cite" | "code" | "wbr");
    let words: String = tokens(xml).map(|token| match token {
        Token::Text(text) => entities(text),
        Token::Open(name, ..) | Token::Close(name) => if parts(&name) { " ".into() } else { String::new() },
    }).collect();
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text with its entities read, the named ones of HTML that books write among them.
pub(crate) fn entities(text: &str) -> String {
    if !text.contains('&') { return text.to_string() }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let read = rest.bytes().take(12).position(|b| b == b';').and_then(|end| {
            let name = &rest[1..end];
            let c = match name.strip_prefix('#') {
                Some(number) => number.strip_prefix(['x', 'X']).map_or_else(|| number.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok()).and_then(char::from_u32),
                None => NAMED.iter().find(|(known, _)| *known == name).map(|(_, c)| *c),
            }?;
            Some((c, end + 1))
        });
        let (c, used) = read.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

const NAMED: [(&str, char); 54] = [
    ("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("nbsp", '\u{a0}'), ("shy", '\u{ad}'), ("ensp", ' '), ("emsp", ' '), ("thinsp", ' '), ("mdash", '—'), ("ndash", '–'), ("hellip", '…'),
    ("lsquo", '‘'), ("rsquo", '’'), ("ldquo", '“'), ("rdquo", '”'), ("laquo", '«'), ("raquo", '»'), ("bull", '•'), ("middot", '·'), ("copy", '©'), ("reg", '®'), ("trade", '™'), ("deg", '°'), ("plusmn", '±'),
    ("times", '×'), ("divide", '÷'), ("minus", '−'), ("le", '≤'), ("ge", '≥'), ("ne", '≠'), ("asymp", '≈'), ("infin", '∞'), ("alpha", 'α'), ("beta", 'β'), ("gamma", 'γ'), ("delta", 'δ'), ("mu", 'μ'), ("micro", 'µ'),
    ("eacute", 'é'), ("egrave", 'è'), ("aacute", 'á'), ("agrave", 'à'), ("iacute", 'í'), ("oacute", 'ó'), ("uacute", 'ú'), ("uuml", 'ü'), ("ouml", 'ö'), ("auml", 'ä'), ("ntilde", 'ñ'), ("ccedil", 'ç'), ("szlig", 'ß'), ("sect", '§'),
];

/// An element that is open, and what its end undoes.
struct Open {
    name: String,
    marks: Marks,
    /// How many lists, quotations it added; whether it began a block.
    list: bool,
    quote: bool,
    block: bool,
}

/// A table being read: rows, the cell being filled, how many rows are of headings.
#[derive(Default)]
struct Table {
    rows: Vec<Vec<Rich>>,
    head: usize,
    /// All cells of the row being read are headings.
    heads: bool,
    cell: bool,
}

/// The chapters read one after another into pieces.
#[derive(Default)]
pub(crate) struct Reader {
    pub pieces: Vec<Piece>,
    /// The file, and the file with each `id` in it, by the piece that stands there.
    pub places: HashMap<String, usize>,
    /// The first piece of each file.
    pub starts: Vec<usize>,
    file: String,
    open: Vec<Open>,
    text: Rich,
    marks: Marks,
    /// The lists open: the number of the next item, none for a list of bullets.
    lists: Vec<Option<u32>>,
    quotes: usize,
    /// What the block being read is, and the mark of an item not written yet.
    kind: Option<Kind>,
    item: Option<String>,
    pre: usize,
    table: Option<Table>,
    /// A page of the web and no chapter of a book: what stands round its text is left out (`ROUND`), and a picture may
    /// be on the web or written into the page itself.
    pub web: bool,
    /// The pictures written into the page, by the name their pieces have them under.
    pub held: Vec<(String, Vec<u8>)>,
}

/// What says nothing to a reader of the words.
const UNREAD: [&str; 9] = ["head", "script", "style", "template", "audio", "video", "object", "iframe", "rt"];
/// What stands round the text of a web page, or is there for a program.
const ROUND: [&str; 9] = ["nav", "footer", "aside", "form", "button", "select", "noscript", "svg", "textarea"];
const VOID: [&str; 12] = ["br", "hr", "img", "image", "input", "meta", "link", "col", "source", "wbr", "area", "track"];
const BLOCKS: [&str; 29] = ["p", "div", "section", "article", "aside", "header", "footer", "main", "body", "figure", "figcaption", "blockquote", "ul", "ol", "li", "dl", "dt", "dd", "pre", "table", "caption", "h1", "h2", "h3", "h4", "h5", "h6", "nav", "address"];

impl Reader {
    /// A reader of anything but the chapters of an EPUB (`web`).
    pub fn web() -> Reader {
        Reader { web: true, ..Default::default() }
    }

    pub fn part(&mut self, file: &str, html: &str) {
        self.file = file.to_string();
        let first = self.pieces.len();
        self.places.insert(file.to_string(), first);
        let mut unread: Option<(String, usize)> = None;
        // A formula is read whole, once it is closed.
        let mut math: Option<(usize, bool)> = None;
        let mut formula = vec![];
        for token in tokens(html) {
            if let Some((name, depth)) = &mut unread {
                match &token {
                    Token::Open(open, _, closed) if open == name && !closed => *depth += 1,
                    Token::Close(close) if close == name => *depth -= 1,
                    _ => {}
                }
                if *depth == 0 { unread = None }
                continue;
            }
            if let Some((_, alone)) = math {
                let end = matches!(&token, Token::Close(name) if name == "math");
                if !end { formula.push(token); continue }
                math = None;
                self.math(&tex_of(&std::mem::take(&mut formula)), alone);
                continue;
            }
            match token {
                Token::Open(name, _, false) if UNREAD.contains(&name.as_str()) => unread = Some((name, 1)),
                // KaTeX and MathJax write a formula twice: for the eye, hidden from what reads it, and as MathML.
                Token::Open(name, attrs, false) if self.web && (ROUND.contains(&name.as_str()) || matches!(name.as_str(), "span" | "div") && value(&attrs, "aria-hidden").as_deref() == Some("true")) => unread = Some((name, 1)),
                Token::Open(name, attrs, false) if name == "math" => {
                    math = Some((0, value(&attrs, "display").is_some_and(|d| d == "block")));
                    // A formula may say itself in TeX.
                    if let Some(tex) = value(&attrs, "alttext").filter(|tex| tex.contains('\\')) { formula.push(Token::Open("tex".into(), vec![("tex".into(), tex)], true)) }
                }
                Token::Open(name, attrs, closed) => self.opened(name, attrs, closed),
                Token::Close(name) => self.closed(&name),
                Token::Text(text) => self.words(&entities(text)),
            }
        }
        while let Some(open) = self.open.last() {
            let name = open.name.clone();
            self.closed(&name);
        }
        self.flush();
        if self.pieces.len() > first { self.starts.push(first) }
    }

    fn opened(&mut self, name: String, attrs: Vec<(String, String)>, closed: bool) {
        let name_str = name.as_str();
        let block = BLOCKS.contains(&name_str);
        let in_cell = self.table.as_ref().is_some_and(|table| table.cell);
        if block && !in_cell { self.flush() } else if block && !self.text.text.is_empty() && !self.text.text.ends_with('\n') { self.text.push("\n", Marks::default()) }
        for key in ["id", "name"] {
            if key == "name" && name != "a" { continue }
            if let Some(id) = value(&attrs, key).filter(|id| !id.is_empty()) { self.places.entry(format!("{}#{id}", self.file)).or_insert(self.pieces.len()); }
        }
        let mut open = Open { name: name.clone(), marks: self.marks.clone(), list: false, quote: false, block };
        match name_str {
            "br" => self.text.push("\n", Marks::default()),
            "hr" => { self.flush(); self.piece(Kind::Rule, Rich::default()) }
            "img" | "image" => {
                if let Some(src) = self.source_of(&attrs) {
                    let picture = Kind::Picture { file: self.shown(&src), alt: value(&attrs, "alt").unwrap_or_default() };
                    // One among the words (a letter drawn, an icon) would break the line it is in: it stands after its paragraph's words so far.
                    if self.table.is_none() { self.flush(); self.piece(picture, Rich::default()) }
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.kind = Some(Kind::Heading(name.as_bytes()[1] - b'0')),
            "b" | "strong" | "dt" | "th" => self.marks.bold = true,
            "i" | "em" | "cite" | "var" | "dfn" => self.marks.italic = true,
            "code" | "kbd" | "samp" | "tt" => self.marks.code = self.pre == 0,
            "s" | "del" | "strike" => self.marks.strike = true,
            "u" | "ins" => self.marks.underline = true,
            "sup" => self.marks.sup = true,
            "sub" => self.marks.sub = true,
            "a" => if let Some(href) = value(&attrs, "href").filter(|href| !href.is_empty()) {
                self.marks.link = Some(if outside(&href) { href } else { beside(&self.file, &href) });
            },
            "pre" => { self.pre += 1; if self.table.is_none() { self.kind = Some(Kind::Code) } }
            "blockquote" => { self.quotes += 1; open.quote = true }
            "ul" | "ol" => {
                self.lists.push((name == "ol").then(|| value(&attrs, "start").and_then(|n| n.parse().ok()).unwrap_or(1)));
                open.list = true;
            }
            "li" => self.item = Some(match self.lists.last_mut() {
                Some(Some(number)) => { *number += 1; format!("{}.", *number - 1) }
                _ => "•".into(),
            }),
            "dd" => { self.lists.push(None); open.list = true }
            "table" if self.table.is_none() => self.table = Some(Table::default()),
            "tr" => if let Some(table) = &mut self.table { table.rows.push(vec![]); table.heads = true },
            _ => {}
        }
        if matches!(name_str, "td" | "th") && let Some(table) = &mut self.table {
            table.cell = true;
            table.heads &= name == "th";
        }
        if closed || VOID.contains(&name_str) { self.marks = open.marks; if closed && !VOID.contains(&name_str) { self.undo(open.list, open.quote, name_str) } return }
        self.open.push(open);
    }

    /// Where a picture is. A page that shows its pictures as they come into view names them apart, with a blank in their place.
    fn source_of(&self, attrs: &[(String, String)]) -> Option<String> {
        let src = value(attrs, "src").or_else(|| value(attrs, "href")).filter(|src| !src.is_empty());
        if !self.web || src.as_ref().is_some_and(|src| !src.starts_with("data:image/gif") && !src.starts_with("data:image/svg")) { return src }
        ["data-src", "data-original", "data-lazy-src"].iter().find_map(|key| value(attrs, key)).filter(|src| !src.is_empty()).or(src)
    }

    /// The name a picture's piece has it under: its path in the book, its address on the web, or that of the bytes the
    /// page has it as (`data:`), which are kept in `held`.
    pub fn shown(&mut self, src: &str) -> String {
        if !self.web { return beside(&self.file, src) }
        if let Some(bytes) = src.strip_prefix("data:").and_then(|data| data.split_once(";base64,")).and_then(|(_, data)| crate::imagegen::unbase64(&data.split_whitespace().collect::<String>())) {
            let name = format!("data-{}", self.held.len() + 1);
            self.held.push((name.clone(), bytes));
            return name;
        }
        src.to_string()
    }

    fn undo(&mut self, list: bool, quote: bool, name: &str) {
        if list { self.lists.pop(); }
        if quote { self.quotes = self.quotes.saturating_sub(1) }
        match name {
            "pre" => self.pre = self.pre.saturating_sub(1),
            "li" => self.item = None,
            "td" | "th" => if let Some(table) = &mut self.table {
                table.cell = false;
                let cell = trimmed(std::mem::take(&mut self.text));
                if let Some(row) = table.rows.last_mut() { row.push(cell) }
            },
            "tr" => if let Some(table) = &mut self.table && table.heads && table.head + 1 == table.rows.len() { table.head += 1 },
            "table" => if let Some(table) = self.table.take() { self.tabled(table) },
            _ => {}
        }
    }

    /// The end of an element: those left open inside it end with it; an end of nothing open is passed over.
    fn closed(&mut self, name: &str) {
        let Some(at) = self.open.iter().rposition(|open| open.name == name) else { return };
        while self.open.len() > at {
            let Some(open) = self.open.pop() else { break };
            if open.block && self.table.is_none() { self.flush() }
            self.undo(open.list, open.quote, &open.name);
            self.marks = open.marks;
        }
    }

    fn words(&mut self, text: &str) {
        // Between the cells of a table there is only the way its source is written.
        if self.table.as_ref().is_some_and(|table| !table.cell) && text.trim().is_empty() { return }
        if self.pre > 0 { return self.text.push(text, self.marks.clone()) }
        let mut out = String::with_capacity(text.len());
        let mut spaced = self.text.text.is_empty() || self.text.text.ends_with([' ', '\n']);
        for c in text.chars().filter(|c| *c != '\u{ad}') {
            // A no-break space holds two words together, and is how some books indent: a space here.
            let space = c.is_whitespace() && c != '\u{3000}';
            if space && spaced { continue }
            out.push(if space { ' ' } else { c });
            spaced = space;
        }
        self.text.push(&out, self.marks.clone());
    }

    /// What was read of the block so far becomes a piece.
    fn flush(&mut self) {
        let text = std::mem::take(&mut self.text);
        let kind = self.kind.clone();
        let text = if kind == Some(Kind::Code) { let end = text.text.trim_end().len(); cut(&text, text.text.len() - text.text.trim_start_matches('\n').len()..end) } else { trimmed(text) };
        if text.text.trim().is_empty() { return }
        self.kind = None;
        let kind = match kind {
            Some(kind) => kind,
            None if !self.lists.is_empty() => Kind::Item(self.item.as_mut().map(std::mem::take).unwrap_or_default()),
            None => Kind::Text,
        };
        self.piece(kind, text);
    }

    pub fn piece(&mut self, kind: Kind, text: Rich) {
        self.pieces.push(Piece { kind, text, indent: self.lists.len(), quote: self.quotes > 0 });
    }

    /// A table read. One of a single column is how some books set a box of text or a picture: paragraphs.
    pub fn table(&mut self, rows: Vec<Vec<Rich>>, head: usize) {
        self.tabled(Table { rows, head, ..Default::default() })
    }

    fn tabled(&mut self, mut table: Table) {
        table.rows.retain(|row| row.iter().any(|cell| !cell.text.is_empty()));
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns < 2 {
            for cell in table.rows.into_iter().flatten() { self.piece(Kind::Text, cell) }
            return;
        }
        for row in &mut table.rows { row.resize(columns, Rich::default()) }
        let head = table.head.min(table.rows.len());
        self.piece(Kind::Table { rows: table.rows, head }, Rich::default());
    }

    fn math(&mut self, tex: &str, alone: bool) {
        if tex.trim().is_empty() { return }
        if alone && self.table.is_none() {
            self.flush();
            return self.piece(Kind::Math(tex.trim().to_string()), Rich::default());
        }
        self.text.push(&crate::math::linear(tex), Marks { math: true, ..self.marks.clone() });
    }
}

/// A stretch of a text with its marks.
fn cut(rich: &Rich, range: std::ops::Range<usize>) -> Rich {
    let mut out = Rich::default();
    for (at, marks) in rich.spans() {
        let (from, to) = (at.start.max(range.start), at.end.min(range.end));
        if from < to { out.push(&rich.text[from..to], marks.clone()) }
    }
    out
}

/// Without the space around it. The two wide spaces Chinese books indent by go too: the page indents.
pub(crate) fn trimmed(rich: Rich) -> Rich {
    let text = rich.text.trim_end();
    cut(&rich, text.len() - text.trim_start().len()..text.len())
}

/// MathML as TeX: what a formula of a textbook is made of. What is not known here is its words.
fn tex_of(tokens: &[Token]) -> String {
    /// An element with its children, or words.
    enum Node { Element(String, Vec<Node>), Words(String) }
    // A formula may carry its TeX.
    if let Some(tex) = tokens.iter().find_map(|token| match token { Token::Open(name, attrs, _) if name == "tex" => value(attrs, "tex"), _ => None }) { return tex }
    let annotated = tokens.iter().position(|token| matches!(token, Token::Open(name, attrs, _) if name == "annotation" && value(attrs, "encoding").is_some_and(|e| e.contains("tex") || e.contains("TeX"))));
    if let Some(Token::Text(tex)) = annotated.and_then(|at| tokens.get(at + 1)) { return entities(tex).trim().to_string() }
    let mut stack = vec![(String::new(), vec![])];
    for token in tokens {
        match token {
            Token::Open(name, _, false) => stack.push((name.clone(), vec![])),
            Token::Open(name, _, true) => if let Some((_, children)) = stack.last_mut() { children.push(Node::Element(name.clone(), vec![])) },
            Token::Close(_) if stack.len() > 1 => {
                let Some((name, children)) = stack.pop() else { break };
                if let Some((_, parent)) = stack.last_mut() { parent.push(Node::Element(name, children)) }
            }
            Token::Close(_) => {}
            Token::Text(text) => {
                let text = entities(text);
                if !text.trim().is_empty() && let Some((_, children)) = stack.last_mut() { children.push(Node::Words(text.trim().to_string())) }
            }
        }
    }
    fn escaped(text: &str) -> String {
        text.chars().fold(String::new(), |mut out, c| { if matches!(c, '{' | '}' | '%' | '#' | '&' | '_' | '$') { out.push('\\') } out.push(c); out })
    }
    fn write(nodes: &[Node]) -> String {
        nodes.iter().map(one).collect()
    }
    fn one(node: &Node) -> String {
        let (name, children) = match node { Node::Words(text) => return escaped(text), Node::Element(name, children) => (name.as_str(), children) };
        let child = |n: usize| children.get(n).map(one).unwrap_or_default();
        match name {
            "mfrac" => format!("\\frac{{{}}}{{{}}}", child(0), child(1)),
            "msqrt" => format!("\\sqrt{{{}}}", write(children)),
            "mroot" => format!("\\sqrt[{}]{{{}}}", child(1), child(0)),
            "msup" => format!("{{{}}}^{{{}}}", child(0), child(1)),
            "msub" => format!("{{{}}}_{{{}}}", child(0), child(1)),
            "msubsup" => format!("{{{}}}_{{{}}}^{{{}}}", child(0), child(1), child(2)),
            "munder" => format!("\\underset{{{}}}{{{}}}", child(1), child(0)),
            "mover" => format!("\\overset{{{}}}{{{}}}", child(1), child(0)),
            "munderover" => format!("{{{}}}_{{{}}}^{{{}}}", child(0), child(1), child(2)),
            "mtable" => format!("\\begin{{matrix}}{}\\end{{matrix}}", children.iter().map(one).collect::<Vec<_>>().join("\\\\ ")),
            "mtr" => children.iter().map(one).collect::<Vec<_>>().join(" & "),
            "mtext" => format!("\\text{{{}}}", write(children)),
            "mi" => { let name = write(children); if name.chars().count() > 1 && !name.contains('\\') { format!("\\mathrm{{{name}}}") } else { name } }
            "mspace" => "\\ ".into(),
            "annotation" | "annotation-xml" | "mphantom" => String::new(),
            _ => write(children),
        }
    }
    stack.into_iter().map(|(_, children)| write(&children)).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small book: two chapters, a picture, a table of contents in EPUB 3's way.
    pub(crate) fn book(extra: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = Zip::default();
        zip.set("mimetype", b"application/epub+zip");
        for (name, text) in [
            ("META-INF/container.xml", r#"<container><rootfiles><rootfile full-path="OEBPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#),
            ("OEBPS/book.opf", r##"<package xmlns:dc="x"><metadata><dc:title>Roots &amp; Water</dc:title><dc:creator id="a">Ann Lee</dc:creator><dc:creator opf:role="trl">Bo Li</dc:creator><dc:creator id="e">Ed Wu</dc:creator><meta refines="#e" property="role">edt</meta><dc:date>2021-03-04</dc:date><dc:publisher>Field Press</dc:publisher><dc:description>&lt;p&gt;How roots &lt;b&gt;grow&lt;/b&gt;.&lt;/p&gt;</dc:description></metadata>
                <manifest><item id="nav" href="nav.xhtml" properties="nav"/><item id="one" href="text/ch%201.xhtml"/><item id="two" href="text/ch2.xhtml"/><item id="p" href="img/root.png"/></manifest><spine><itemref idref="one"/><itemref idref="two"/></spine></package>"##),
            ("OEBPS/nav.xhtml", r##"<nav epub:type="landmarks"><ol><li><a href="text/ch2.xhtml">x</a></li></ol></nav><nav epub:type="toc"><ol><li><a href="text/ch%201.xhtml">One</a><ol><li><a href="text/ch%201.xhtml#how">How <i>it</i> is</a></li></ol></li><li><a href="text/ch2.xhtml">Two</a></li></ol></nav>"##),
            ("OEBPS/text/ch 1.xhtml", r##"<html><head><title>no</title></head><body><h1>One</h1><p>Roots grow
                toward <b>water</b>&nbsp;&mdash; see <a href="ch2.xhtml#n1"><sup>1</sup></a>.</p><img src="../img/root.png" alt="A root"/><h2 id="how">How</h2><ul><li>First<li>Second<ol start="3"><li><p>Deep</p><p>More</p></li></ol></li></ul></body></html>"##),
            ("OEBPS/text/ch2.xhtml", r##"<body><p>Two<br/>lines</p><blockquote><p>Said</p></blockquote><pre><code>a  = 1
  b</code></pre><table><tr><th>Gene</th><th>Value</th></tr><tr><td>WOX5</td><td>3</td></tr></table><p id="n1">A note, <a href="https://example.org">there</a>.</p><math display="block"><mfrac><mi>a</mi><msup><mi>b</mi><mn>2</mn></msup></mfrac></math></body>"##),
            ("OEBPS/img/root.png", "png"),
        ].iter().chain(extra) { zip.set(name, text.as_bytes()) }
        zip.write()
    }

    /// The book as Apple Books keeps it.
    pub(crate) fn unpack(bytes: &[u8], dir: &Path) {
        let zip = Zip::read(bytes).unwrap();
        for name in zip.names() {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, zip.get(name).unwrap().unwrap()).unwrap();
        }
    }

    #[test]
    fn a_locked_book_still_says_what_it_is() {
        let path = std::env::temp_dir().join(format!("wisp-epub-locked-{}.epub", std::process::id()));
        std::fs::write(&path, book(&[("META-INF/encryption.xml", r#"<encryption><EncryptedData><CipherData><CipherReference URI="OEBPS/text/ch2.xhtml"/></CipherData></EncryptedData></encryption>"#)])).unwrap();
        let (record, pages) = taken(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!((record.unwrap().title.as_str(), pages.unwrap_err().as_str()), ("Roots & Water", PROTECTED));
    }

    #[test]
    fn a_book_is_read_in_its_order_with_its_record() {
        let book = Book::read(&book(&[])).unwrap();
        let record = &book.record;
        assert_eq!((record.title.as_str(), record.authors.as_str(), record.year, record.journal.as_str(), record.abstract_text.as_str()), ("Roots & Water", "Ann Lee", Some(2021), "Field Press", "How roots grow."));
        let kinds: Vec<(&Kind, &str, usize)> = book.pieces.iter().map(|p| (&p.kind, p.text.text.as_str(), p.indent)).collect();
        assert_eq!(kinds[0], (&Kind::Heading(1), "One", 0));
        assert_eq!(kinds[1], (&Kind::Text, "Roots grow toward water — see 1.", 0));
        assert_eq!(kinds[2].0, &Kind::Picture { file: "OEBPS/img/root.png".into(), alt: "A root".into() });
        assert_eq!(kinds[4..8], [(&Kind::Item("•".into()), "First", 1), (&Kind::Item("•".into()), "Second", 1), (&Kind::Item("3.".into()), "Deep", 2), (&Kind::Item(String::new()), "More", 2)]);
        assert_eq!((kinds[8].1, kinds[9].1, book.pieces[9].quote), ("Two\nlines", "Said", true));
        assert_eq!(kinds[10], (&Kind::Code, "a  = 1\n  b", 0));
        assert!(matches!(kinds[11].0, Kind::Table { rows, head: 1 } if rows.len() == 2 && rows[1][0].text == "WOX5"));
        assert_eq!(kinds[13].0, &Kind::Math("\\frac{a}{{b}^{2}}".into()));
        assert_eq!(book.picture("OEBPS/img/root.png").as_deref(), Some(&b"png"[..]));
    }

    #[test]
    fn a_phone_is_given_the_book_piece_by_piece() {
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbImage::new(4, 3).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let mut zip = Zip::read(&book(&[])).unwrap();
        zip.set("OEBPS/img/root.png", png.get_ref());
        let read = Book::read(&zip.write()).unwrap();
        let sent = read.json();
        assert_eq!((sent["title"].clone(), sent["pages"].clone()), (json!("Roots & Water"), json!(read.pages)));
        assert_eq!(sent["contents"][1], json!({"depth": 1, "title": "How it is", "piece": 3}));
        let pieces = sent["pieces"].as_array().unwrap();
        assert_eq!(pieces.len(), read.pieces.len());
        assert_eq!(pieces[0], json!({"kind": "heading", "level": 1, "text": [["One"]]}));
        assert_eq!(pieces[1]["text"], json!([["Roots grow toward "], ["water", "b"], [" — see "], ["1", "^", "#12"], ["."]]));
        assert_eq!(pieces[2], json!({"kind": "picture", "file": "OEBPS/img/root.png", "alt": "A root", "width": 4, "height": 3}));
        assert_eq!(pieces[6], json!({"kind": "item", "mark": "3.", "text": [["Deep"]], "indent": 2}));
        assert_eq!((pieces[9]["quote"].clone(), pieces[11]["head"].clone(), pieces[11]["rows"][1][0].clone()), (json!(true), json!(1), json!([["WOX5"]])));
        assert_eq!(pieces[13]["tex"], "\\frac{a}{{b}^{2}}");
        // A picture whose size cannot be read is still one.
        assert!(Book::read(&book(&[])).unwrap().json()["pieces"][2].get("width").is_none());
    }

    #[test]
    fn links_and_contents_lead_to_pieces() {
        let book = Book::read(&book(&[])).unwrap();
        assert_eq!(book.contents.iter().map(|e| (e.depth, e.title.as_str(), e.piece)).collect::<Vec<_>>(), [(0, "One", 0), (1, "How it is", 3), (0, "Two", 8)]);
        let link = |piece: usize| book.pieces[piece].text.runs.iter().find_map(|(_, marks)| marks.link.clone());
        assert_eq!((link(1), link(12)), (Some("#12".into()), Some("https://example.org".into())));
    }

    #[test]
    fn an_older_book_has_its_contents_in_an_ncx() {
        let xml = r#"<ncx><docTitle><text>Book</text></docTitle><navMap><navPoint id="a"><navLabel><text>第一章</text></navLabel><content src="a.html"/><navPoint><navLabel><text>1.1 节</text></navLabel><content src="a.html#s1"/></navPoint></navPoint></navMap></ncx>"#;
        assert_eq!(ncx_lines(xml, "OPS/toc.ncx"), [(0, "第一章".to_string(), "OPS/a.html".to_string()), (1, "1.1 节".to_string(), "OPS/a.html#s1".to_string())]);
    }

    #[test]
    fn pages_are_about_as_long_as_printed_ones() {
        let long: String = (0..60).map(|n| format!("<p>{n} {}</p>", "word ".repeat(60))).collect();
        let read = Book::read(&book(&[("OEBPS/text/ch2.xhtml", &format!("<body>{long}<h2>Next</h2><p>after</p></body>"))])).unwrap();
        let texts = read.texts();
        assert!(texts[0].starts_with("One\n\nRoots grow") && texts[1].starts_with("0 word"), "each file begins a page");
        assert!((7..=9).contains(&texts.len()) && texts.iter().all(|text| text.len() < PAGE * 3 / 2), "{:?}", texts.iter().map(String::len).collect::<Vec<_>>());
        for (n, start) in read.pages.iter().enumerate() { assert_eq!(read.page_of(*start), n) }
        assert_eq!(read.pages.iter().enumerate().map(|(n, _)| read.page(n).len()).sum::<usize>(), read.pieces.len());
        // Chinese says as much in fewer characters.
        let read = Book::read(&book(&[("OEBPS/text/ch2.xhtml", &format!("<body>{}</body>", format!("<p>{}</p>", "根系生长".repeat(50)).repeat(20)))])).unwrap();
        assert!(read.pages.len() >= 5, "{}", read.pages.len());
    }

    #[test]
    fn a_quotation_is_found_on_its_page_or_near_it() {
        let book = Book::read(&book(&[])).unwrap();
        assert_eq!((book.find(0, "roots grow toward water"), book.find(0, "A note, there"), book.find(1, "nothing of the sort")), (Some(1), Some(12), None));
    }

    #[test]
    fn marked_words_are_found_again_when_the_pieces_moved() {
        let book = Book::read(&book(&[])).unwrap();
        let place = |piece, cell, start, end| Place { piece, cell, start, end };
        assert_eq!(book.marked(Some(&place(1, 0, 0, 5)), 0, "Roots"), Some(place(1, 0, 0, 5)));
        assert_eq!(book.marked(Some(&place(4, 0, 0, 10)), 0, "Roots grow"), Some(place(1, 0, 0, 10)));
        assert_eq!(book.marked(Some(&place(11, 2, 0, 4)), 1, "WOX5"), Some(place(11, 2, 0, 4)));
        assert_eq!(book.marked(Some(&place(2, 0, 0, 5)), 0, "Roots"), Some(place(1, 0, 0, 5)), "a word alone, in the nearest piece");
        assert_eq!(book.marked(None, 0, "not a word of it"), None);
    }

    #[test]
    fn a_lock_is_told_from_scrambled_fonts() {
        let lock = |uri: &str| format!(r#"<encryption><enc:EncryptedData><enc:CipherData><enc:CipherReference URI="{uri}"/></enc:CipherData></enc:EncryptedData></encryption>"#);
        assert!(Book::read(&book(&[("META-INF/encryption.xml", &lock("OEBPS/fonts/a.otf"))])).is_ok());
        assert_eq!(Book::read(&book(&[("META-INF/encryption.xml", &lock("OEBPS/text/ch2.xhtml"))])).err().unwrap().to_string(), PROTECTED);
        assert_eq!(Book::read(b"no book").err().unwrap().to_string(), BROKEN);
    }

    #[test]
    fn a_folder_of_apple_books_is_packed_into_the_file_it_is() {
        let dir = std::env::temp_dir().join(format!("wisp-epub-{}", std::process::id())).join("Roots.epub");
        unpack(&book(&[]), &dir);
        assert!(is_epub(&dir));
        let packed = packed(&dir).unwrap();
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
        assert!(packed[30..].starts_with(b"mimetypeapplication/epub+zip"));
        assert_eq!(Book::read(&packed).unwrap().pieces, Book::read(&book(&[])).unwrap().pieces);
    }
}
