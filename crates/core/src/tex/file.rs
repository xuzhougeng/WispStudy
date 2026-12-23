//! A `.tex` file written elsewhere as a manuscript (`manuscript::from_tex`): what it is made of, taken apart.
//!
//! The file is one that its writer's TeX sets already, so nothing of it is said anew. What stands before the text (the
//! class, the packages, the title page in the class's own commands) is kept whole as the manuscript's preamble, with
//! `\begin{document}` in it and the title page after that (`latex::project` writes it back as it was); the abstract is
//! taken out of there, since it is a section to write in, and its place is left open (`abstract_in`). The text is cut
//! at its headings. The files it is put together from (`\input`) are read into it, those it is set with (a class or a
//! style that lies beside it) go along with the manuscript, and the works it cites are read from its `.bib`.

use super::*;
use crate::model::Paper;
use std::path::{Path, PathBuf};

/// What a `.tex` file gives a manuscript besides its sections (`manuscript::Draft::tex`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    /// `Manuscript::preamble`: all before `\begin{document}`, that, and the title page. Empty for a file that is
    /// only a piece of a document.
    pub preamble: String,
    /// The works it cites that a `.bib` beside it has, by the key it cites them with.
    pub works: Vec<(String, Paper)>,
    /// The keys it cites that no `.bib` beside it has.
    pub unknown: Vec<String>,
    /// The files it puts in (`\input`) that are not there.
    pub missing: Vec<String>,
    /// The folders its pictures are looked for in, after its own (`\graphicspath`).
    pub graphics: Vec<PathBuf>,
    /// What it is set with that no TeX has of itself, by the paths from its folder: a journal's class, its styles.
    pub support: Vec<(String, Vec<u8>)>,
    /// It cites by authors and years.
    pub authors: bool,
    /// The files read: the ones put in, the `.bib`s, `support`.
    pub read: Vec<PathBuf>,
}

/// A piece of a file's text: a heading as written with how deep it is and its name, or what stands under it.
pub(crate) enum Cut {
    Heading { level: u8, name: String },
    Text(String),
}

/// A file taken apart: its title in words, its abstract, its text in order.
pub(crate) struct Taken {
    pub title: String,
    pub summary: Option<String>,
    pub text: Vec<Cut>,
    pub file: File,
}

/// How deep files put in by files are followed, and how many there may be.
const DEEPEST: usize = 8;
const MOST_FILES: usize = 400;
/// What a file set with may be at the most, and how many there may be.
const MOST_SUPPORT: usize = 60;
const LARGEST_SUPPORT: u64 = 4_000_000;

/// The endings of the files a document is set with.
const SET_WITH: [&str; 9] = ["cls", "sty", "bst", "bbx", "cbx", "clo", "def", "cfg", "ldf"];
/// The endings of what a run of TeX leaves behind: never something to import.
const LEFT_BY_TEX: [&str; 17] = ["aux", "log", "out", "toc", "lof", "lot", "bbl", "blg", "bcf", "fls", "fdb_latexmk", "synctex", "gz", "nav", "snm", "vrb", "xdv"];

/// Whether a file is LaTeX, by its name.
pub fn is_tex(path: &Path) -> bool {
    ending(path).is_some_and(|e| e == "tex" || e == "ltx")
}

fn ending(path: &Path) -> Option<String> {
    path.extension().map(|e| e.to_string_lossy().to_lowercase())
}

/// A file's letters: UTF-8, else the Chinese of older files when it is that, else Latin letters of one byte.
fn letters(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) { return crate::import::decode(bytes) }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => {
            let (text, _, wrong) = encoding_rs::GBK.decode(bytes);
            // A Latin letter with an accent and the letter after it are one rare Chinese character: a text of Chinese has many, side by side.
            let eastern = text.chars().filter(|c| crate::structure::is_cjk(*c)).count();
            if !wrong && eastern * 10 > text.chars().filter(|c| c.is_alphabetic()).count() { text.into_owned() } else { encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned() }
        }
    };
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n")
}

/// The commands of a text, in order: where each stands, its name without a star, where it ends. None of a comment, nor
/// of a text set as typed.
fn commands(text: &str) -> Vec<(usize, &str, usize)> {
    let (mut out, mut at) = (vec![], 0);
    while at < text.len() {
        match text.as_bytes()[at] {
            b'%' => at = comment(text, at),
            b'\\' => {
                let Some((name, end)) = command(text, at) else { break };
                out.push((at, name.trim_end_matches('*'), end));
                at = begins(text, at).filter(|(name, ..)| typed(name)).map_or(end, |(_, _, after)| after);
            }
            _ => at += 1,
        }
    }
    out
}

/// The first `\begin{document}`: where it stands and where it ends.
fn opens(text: &str) -> Option<(usize, usize)> {
    commands(text).into_iter().find_map(|(at, name, end)| (name == "begin" && group(text, end).is_some_and(|inner| &text[inner] == "document")).then_some((at, end + "{document}".len())))
}

/// A path as a document writes it, from `folder`; none for one that leads anywhere on the disk by its own.
fn beside(folder: &Path, written: &str) -> Option<PathBuf> {
    let written = written.trim().trim_matches('"');
    let path = Path::new(written);
    if written.is_empty() || written.contains(['\\', '#', '~', '{']) || path.is_absolute() || written.contains(':') { return None }
    Some(folder.join(written.strip_prefix("./").unwrap_or(written)))
}

/// Reads the files a document is put together from into it.
struct Joined<'a> {
    folder: &'a Path,
    read: Vec<PathBuf>,
    missing: Vec<String>,
}

impl Joined<'_> {
    /// `text` with what it puts in; `told`: a file that is not there is said, as one of the text is (`\input{glyphtounicode}`
    /// before it is TeX's own).
    fn whole(&mut self, text: &str, told: bool, depth: usize) -> String {
        let (mut out, mut from) = (String::with_capacity(text.len()), 0);
        for (at, name, end) in commands(text) {
            if at < from { continue }
            let (folder, inner, after) = match name {
                "input" | "include" | "subfile" | "subfileinclude" => match group(text, end) {
                    Some(inner) => (self.folder.to_path_buf(), inner.clone(), inner.end + 1),
                    // `\input chapters/one`, as TeX itself has it.
                    None if name == "input" => {
                        let start = end + text[end..].len() - text[end..].trim_start_matches(' ').len();
                        let stop = text[start..].find(char::is_whitespace).map_or(text.len(), |n| start + n);
                        (self.folder.to_path_buf(), start..stop, stop)
                    }
                    None => continue,
                },
                "import" | "subimport" => {
                    let Some(dir) = group(text, end) else { continue };
                    let Some(inner) = group(text, dir.end + 1) else { continue };
                    let Some(dir) = beside(self.folder, &format!("{}/", &text[dir])) else { continue };
                    (dir, inner.clone(), inner.end + 1)
                }
                _ => continue,
            };
            let written = text[inner].trim();
            let Some(path) = beside(&folder, written) else { continue };
            // The name with its ending added is meant before one without any.
            let named = PathBuf::from(format!("{}.tex", path.display()));
            let Some(path) = [named, path].into_iter().find(|path| path.is_file()) else {
                if told && !self.missing.iter().any(|known| known == written) { self.missing.push(written.to_string()) }
                continue;
            };
            if depth >= DEEPEST || self.read.len() >= MOST_FILES { continue }
            let Ok(bytes) = std::fs::read(&path) else { continue };
            if !self.read.contains(&path) { self.read.push(path) }
            let mut put = letters(&bytes);
            // A document of its own (`subfiles`, `standalone`) gives its text.
            if let Some((_, start)) = opens(&put) { put = put[start..closes(&put, start)].to_string() }
            let put = self.whole(put.trim_end(), told, depth + 1);
            out.push_str(&text[from..at]);
            if name.contains("include") { out.push_str("\n\n") }
            out.push_str(&put);
            // What follows on the line is not the comment's that the file ends with.
            if name.contains("include") { out.push_str("\n\n") } else if put.rsplit('\n').next().is_some_and(|line| line.contains('%')) { out.push('\n') }
            from = after;
        }
        out + &text[from.min(text.len())..]
    }
}

/// Where the document opened before `start` closes.
fn closes(text: &str, start: usize) -> usize {
    commands(&text[start..]).into_iter().find_map(|(at, name, end)| (name == "end" && group(&text[start..], end).is_some_and(|inner| &text[start..][inner] == "document")).then_some(start + at)).unwrap_or(text.len())
}

/// The surroundings and the commands a title page is made of, in the classes of the journals.
const FRONT: [&str; 22] = ["frontmatter", "abstract", "keyword", "keywords", "IEEEkeywords", "CCSXML", "titlepage", "highlights", "graphicalabstract", "teaserfigure", "affiliations", "addendum", "dedication", "keypoints", "significancestatement", "plainlanguagesummary", "extrainfo", "authors", "key", "PACS", "AMS", "MSCcodes"];
const FRONT_COMMANDS: [&str; 61] = ["maketitle", "IEEEpeerreviewmaketitle", "IEEEdisplaynontitleabstractindextext", "IEEEtitleabstractindextext", "title", "subtitle", "titlerunning", "shorttitle", "runningtitle", "author", "authorrunning", "shortauthors", "shortauthor", "runningauthor", "Author", "Title", "address", "affiliation", "affil", "affiliations", "altaffiliation", "institute", "institution", "email", "ead", "orcid", "orcidlink", "corref", "cortext", "fnmark", "fntext", "tnotetext", "tnotemark", "corresp", "correspondingauthor", "equalcont", "thanks", "date", "received", "accepted", "revised", "published", "abstract", "keywords", "keyword", "pacs", "ccsdesc", "journal", "doi", "acmConference", "acmDOI", "acmYear", "acmJournal", "setcopyright", "copyrightyear", "subjclass", "classification", "leadauthor", "authorcontributions", "significancestatement", "editor"];

/// The blanks, braces and brackets after a command at `end`: where its arguments end.
fn arguments(text: &str, end: usize) -> usize {
    let mut at = end;
    loop {
        let next = skip_blanks(text, at);
        let Some(inner) = group(text, next).or_else(|| optional(text, next)) else { return at };
        at = inner.end + 1;
    }
}

/// Where the title page of a document's text ends: after the last of what one is made of, before the first heading.
/// What only sets something (`\linenumbers`, `\tableofcontents`) between it and the text is of it.
fn front_of(text: &str) -> usize {
    let stop = commands(text).into_iter().find(|(_, name, _)| HEADINGS.contains(name) || matches!(*name, "part" | "chapter")).map_or(text.len(), |(at, ..)| at);
    let (mut end, mut from) = (0, 0);
    for (at, name, after) in commands(&text[..stop]) {
        if at < from { continue }
        if name == "begin" {
            let Some((name, _, after)) = begins(text, at) else { continue };
            if FRONT.contains(&name.trim_end_matches('*')) { end = after }
            from = after;
        } else if FRONT_COMMANDS.contains(&name) {
            end = arguments(text, after);
            from = end;
        }
    }
    let end = end.min(stop);
    if aside(&text[end..stop]).md.trim().is_empty() && !text[end..stop].contains("\\begin") { stop } else { end }
}

/// Where the abstract stands in what comes before a document's text: inside its surrounding, or in the braces of its
/// command (`\abstract{…}` of Springer's and MDPI's classes).
pub fn abstract_in(text: &str) -> Option<Range<usize>> {
    let mut before = "";
    for (at, name, end) in commands(text) {
        if name == "begin" && let Some((_, inner, _)) = begins(text, at).filter(|(name, ..)| *name == "abstract") { return Some(inner) }
        // Not where the command is given another meaning.
        if name == "abstract" && !before.ends_with("command") && !before.starts_with("Declare") && !matches!(before, "def" | "let") && let Some(inner) = group(text, optional(text, end).map_or(end, |set| set.end + 1)) { return Some(inner) }
        before = name;
    }
    None
}

/// The argument of the last `\name{…}` in a text.
fn argument_of(text: &str, names: &[&str]) -> Option<Range<usize>> {
    commands(text).into_iter().filter(|(_, name, _)| names.contains(name)).filter_map(|(_, _, end)| group(text, optional(text, end).map_or(end, |set| set.end + 1))).next_back()
}

/// A title or a heading as words, when it says no more than that; else as it is written.
fn named(written: &str) -> String {
    let line = uncommented(written).split_whitespace().collect::<Vec<_>>().join(" ");
    let bare = ["\\&", "\\%", "\\_", "\\#"].iter().fold(line.clone(), |text, sign| text.replace(sign, ""));
    if bare.contains(['\\', '$', '{']) { line } else { plain(&line).trim().to_string() }
}

/// The title in words: without its notes, its breaks and what it is set in.
fn title_words(written: &str) -> String {
    let mut out = String::new();
    let mut from = 0;
    for (at, name, end) in commands(written) {
        if at < from { continue }
        let skip = match name {
            "thanks" | "footnote" | "tnoteref" | "titlenote" | "footnotemark" | "vspace" => arguments(written, end),
            "\\" | "newline" | "linebreak" => optional(written, end).map_or(end, |set| set.end + 1),
            _ => continue,
        };
        out.push_str(&written[from..at]);
        out.push(' ');
        from = skip;
    }
    out.push_str(&written[from..]);
    plain(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Takes the commands of the list of references out of a text: the list is written from the library. The styles they
/// name (`\bibliographystyle{…}`, whole) and the files.
fn unlisted(text: &str) -> (String, Vec<String>, Vec<String>) {
    let (mut out, mut from, mut styles, mut files) = (String::with_capacity(text.len()), 0, vec![], vec![]);
    for (at, name, end) in commands(text) {
        if at < from { continue }
        let after = match name {
            "bibliography" | "addbibresource" | "bibliographystyle" => {
                let Some(inner) = group(text, optional(text, end).map_or(end, |set| set.end + 1)) else { continue };
                if name == "bibliographystyle" { styles.push(text[at..inner.end + 1].to_string()) } else { files.extend(text[inner.clone()].split(',').map(|file| file.trim().to_string()).filter(|file| !file.is_empty())) }
                inner.end + 1
            }
            "printbibliography" => optional(text, end).map_or(end, |set| set.end + 1),
            _ => continue,
        };
        out.push_str(&text[from..at]);
        from = after;
    }
    out.push_str(&text[from..]);
    (out, styles, files)
}

/// The surroundings whose lines are lines of a text, to be read on as such.
const FLOWS: [&str; 12] = ["itemize", "enumerate", "description", "quote", "quotation", "abstract", "proof", "center", "flushleft", "appendices", "spacing", "sloppypar"];

/// A text with the lines of each paragraph as one: a file is written at eighty letters to a line, and what is written in
/// is as wide as the window. TeX reads both the same. What is set by its lines (a formula, a table, a figure, a text as
/// typed), a line with a comment and one that only sets something stay as they are.
pub(crate) fn unwrapped(text: &str) -> String {
    let mut held: Vec<Range<usize>> = vec![];
    let mut from = 0;
    for (at, name, end) in commands(text) {
        if at < from { continue }
        let whole = match name {
            "begin" => match begins(text, at) {
                Some((name, _, after)) if !FLOWS.contains(&name.trim_end_matches('*')) && !THEOREMS.iter().any(|(known, ..)| *known == name) => at..after,
                _ => continue,
            },
            "[" => at..text[end..].find("\\]").map_or(text.len(), |n| end + n + 2),
            _ => continue,
        };
        from = whole.end;
        held.push(whole);
    }
    let mut dollars = text.match_indices("$$").map(|(at, _)| at).filter(|at| !text[..*at].ends_with('\\'));
    while let (Some(open), Some(close)) = (dollars.next(), dollars.next()) { held.push(open..close + 2) }

    let mut out: Vec<String> = vec![];
    // Whether the next line of words goes on with the last one.
    let mut open = false;
    let mut at = 0;
    for line in text.split('\n') {
        let range = at..at + line.len();
        at = range.end + 1;
        let words = line.trim();
        if words.is_empty() {
            if out.last().is_some_and(|last| !last.is_empty()) { out.push(String::new()) }
            open = false;
            continue;
        }
        if held.iter().any(|whole| whole.start <= range.end && range.start < whole.end) {
            out.push(line.trim_end().to_string());
            open = false;
            continue;
        }
        let first = command(words, 0).map(|(name, _)| name.trim_end_matches('*'));
        let item = first == Some("item");
        let sets = !item && first.is_some_and(|name| matches!(name, "begin" | "end" | "label" | "def" | "newcommand" | "renewcommand" | "setlength") || HEADINGS.contains(&name) || aside(words).md.trim().is_empty());
        let noted = uncommented(words) != words;
        if open && !item && !sets && let Some(last) = out.last_mut() {
            // Chinese is written without spaces between the lines of a paragraph.
            let eastern = |c: char| crate::structure::unspaced(c) || crate::structure::cjk_mark(c);
            // Curly quotes, dashes and dots are of both scripts: between two of them alone the space stays.
            let ends = [last.chars().next_back(), words.chars().next()];
            if !(ends.iter().flatten().all(|c| eastern(*c)) && ends.iter().flatten().any(|c| *c >= '\u{3000}')) { last.push(' ') }
            last.push_str(words);
        } else {
            out.push(if item { line.trim_end().to_string() } else { words.to_string() });
        }
        open = !sets && !noted && !words.ends_with("\\\\");
    }
    out.join("\n").trim().to_string()
}

/// The text of a document cut at the headings the outline has (`MOST_LEVELS`), deeper ones staying in it. A heading
/// without a number, where others have one, stays in the text too unless it is one that never has (`致谢`): cut, it
/// would be given a number. The second value: none of them has a number.
fn cut(text: &str) -> (Vec<Cut>, bool) {
    let starred = |at: usize| command(text, at).is_some_and(|(name, _)| name.ends_with('*'));
    let found: Vec<(usize, usize, u8, Range<usize>)> = headings(text).into_iter().filter(|(_, _, level, words)| *level <= manuscript::MOST_LEVELS && !text[words.clone()].contains('#') && !aside(&text[words.clone()]).md.trim().is_empty()).collect();
    let plainly = |words: &Range<usize>| { let name = plain(&text[words.clone()]); crate::latex::beside_the_paper(&name) || crate::structure::canonical(&name) == Some("abstract") };
    let bare = !found.is_empty() && found.iter().all(|(at, _, _, words)| starred(*at) || plainly(words)) && found.iter().any(|(at, _, _, words)| starred(*at) && !plainly(words));
    let (mut out, mut from) = (vec![], 0);
    // A note of the writer's to itself before the first heading is no section of its own: it goes under the heading.
    let mut noted = "";
    for (at, end, level, words) in found {
        if starred(at) && !bare && !plainly(&words) { continue }
        let before = &text[from..at];
        if out.is_empty() && aside(before).md.trim().is_empty() { noted = before.trim(); out.push(Cut::Text(String::new())) }
        else { out.push(Cut::Text(format!("{noted}\n{}", before.trim_start()))); noted = "" }
        out.push(Cut::Heading { level, name: named(&text[words]) });
        from = end;
    }
    out.push(Cut::Text(format!("{noted}\n{}", text[from..].trim_start())));
    (out, bare)
}

/// Whether a document cites by authors and years, as far as its packages and styles say.
fn by_authors(preamble: &str, styles: &[String]) -> bool {
    let said = uncommented(preamble);
    let line = |package: &str| said.lines().find(|line| line.contains(&format!("{{{package}}}")) && line.contains("\\usepackage")).map(str::to_string);
    if let Some(line) = line("biblatex") { return ["authoryear", "apa", "chicago", "mla"].iter().any(|style| line.contains(style)) }
    if ["IEEEtran", "{cite}", "superscriptaddress", "revtex"].iter().any(|word| said.contains(word)) { return false }
    if ["numbers", "super", "sort&compress"].iter().any(|word| line("natbib").is_some_and(|line| line.contains(word)) || said.contains(&format!("\\setcitestyle{{{word}"))) { return false }
    if said.contains("authoryear") || said.contains("apacite") { return true }
    let style = styles.last().map(|style| style.to_lowercase()).unwrap_or_default();
    ["apalike", "plainnat", "abbrvnat", "agsm", "apj", "chicago", "harvard", "authoryear", "author-year", "elsarticle-harv", "apa}"].iter().any(|name| style.contains(name)) || (line("natbib").is_some() && !["unsrt", "num", "nature", "ieee", "vancouver"].iter().any(|name| style.contains(name)))
}

/// The files a document is set with that lie in its folder, or one folder under it: those it names, and those these name.
fn support(folder: &Path, text: &str) -> Vec<(PathBuf, String, Vec<u8>)> {
    let files = |folder: &Path| -> Vec<PathBuf> { std::fs::read_dir(folder).map(|all| all.flatten().map(|entry| entry.path()).collect()).unwrap_or_default() };
    let mut near: Vec<PathBuf> = files(folder);
    let under: Vec<PathBuf> = near.iter().filter(|path| path.is_dir()).take(MOST_SUPPORT).flat_map(|path| files(path)).collect();
    near.extend(under);
    near.retain(|path| path.is_file() && ending(path).is_some_and(|e| SET_WITH.contains(&e.as_str())) && std::fs::metadata(path).is_ok_and(|file| file.len() <= LARGEST_SUPPORT));
    near.sort();
    let mut out: Vec<(PathBuf, String, Vec<u8>)> = vec![];
    let mut told = vec![text.to_string()];
    while let Some(said) = told.pop() {
        let (named, rest): (Vec<PathBuf>, Vec<PathBuf>) = near.into_iter().partition(|path| path.file_stem().is_some_and(|stem| stem.len() > 2 && said.contains(&*stem.to_string_lossy())));
        near = rest;
        for path in named {
            if out.len() >= MOST_SUPPORT { return out }
            let (Ok(bytes), Ok(place)) = (std::fs::read(&path), path.strip_prefix(folder)) else { continue };
            told.push(letters(&bytes));
            out.push((path.clone(), place.to_string_lossy().replace('\\', "/"), bytes));
        }
    }
    out
}

/// The entries of `.bib` files that are cited, by the keys they are cited with; keys are the same without their case.
fn works(texts: &[String], cited: &[String]) -> (Vec<(String, Paper)>, Vec<String>) {
    let mut entries: HashMap<String, Paper> = HashMap::new();
    for text in texts { for (key, paper) in crate::import::parse_bibtex_keyed(text) { entries.entry(key.to_lowercase()).or_insert(paper); } }
    let (mut works, mut unknown) = (vec![], vec![]);
    for key in cited {
        match entries.get(&key.to_lowercase()) { Some(paper) => works.push((key.clone(), paper.clone())), None => unknown.push(key.clone()) }
    }
    (works, unknown)
}

/// The keys a text cites, each once, in order.
pub(crate) fn cited_keys(texts: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for text in texts { for cited in cites(text) { for key in cited.keys { if !out.iter().any(|known| *known == text[key.clone()]) { out.push(text[key].to_string()) } } } }
    out
}

/// A text with its keys written as `now` has them.
pub(crate) fn rekeyed(text: &str, now: &HashMap<String, String>) -> String {
    let mut out = text.to_string();
    for key in cites(text).into_iter().flat_map(|cited| cited.keys).rev() {
        if let Some(name) = now.get(&text[key.clone()]).filter(|name| **name != text[key.clone()]) { out.replace_range(key, name) }
    }
    out
}

/// A text without what an import writes anew in it: its keys, and where its pictures are.
pub(crate) fn unnamed(text: &str) -> String {
    let mut places: Vec<Range<usize>> = cites(text).into_iter().flat_map(|cited| cited.keys).chain(pictures(text).into_iter().map(|picture| picture.place)).collect();
    places.sort_by_key(|place| place.start);
    let mut out = text.to_string();
    for place in places.into_iter().rev() { out.replace_range(place, "") }
    out
}

/// Takes a file in `folder` apart.
pub(crate) fn take(bytes: &[u8], folder: &Path) -> Taken {
    let text = letters(bytes);
    let mut joined = Joined { folder, read: vec![], missing: vec![] };
    let (before, body) = match opens(&text) {
        Some((at, start)) => (Some(joined.whole(&text[..at], false, 0)), joined.whole(&text[start..closes(&text, start)], true, 0)),
        None => (None, joined.whole(&text, true, 0)),
    };
    let mut file = File { missing: joined.missing, read: joined.read, ..Default::default() };
    let whole = before.is_some();
    let (before, mut styles, mut bibs) = unlisted(&before.unwrap_or_default());
    let (body, named_styles, named_bibs) = unlisted(&body);
    styles.extend(named_styles);
    bibs.extend(named_bibs);

    let front = if whole { front_of(&body) } else { 0 };
    // The abstract is a section; what stood round it waits for it.
    let mut page = body[..front].trim().to_string();
    let mut head = before.trim_end().to_string();
    let mut summary = None;
    for part in [&mut page, &mut head] {
        if summary.is_some() { continue }
        let Some(place) = abstract_in(part) else { continue };
        let said = unwrapped(&part[place.clone()]);
        if said.is_empty() { continue }
        part.replace_range(place.clone(), if part[..place.start].ends_with("{abstract}") { "\n" } else { "" });
        summary = Some(said);
    }
    let title = argument_of(&page, &["title", "Title"]).map(|at| title_words(&page[at])).or_else(|| argument_of(&head, &["title", "Title"]).map(|at| title_words(&head[at]))).unwrap_or_default();
    let (mut pieces, bare) = cut(&body[front..]);
    for piece in &mut pieces { if let Cut::Text(text) = piece { *text = unwrapped(text) } }

    if whole {
        // What the file says of its list of references, said of the one the library writes.
        if crate::latex::loaded(&head, "biblatex") { head.push_str(&format!("\n\\addbibresource{{{}}}", crate::latex::REFERENCES)) } else if let Some(style) = styles.last() { head.push_str(&format!("\n{style}")) }
        if bare { head.push_str("\n\\setcounter{secnumdepth}{0}") }
        // A document without a title page is one: a line says so, that none is made for it.
        if page.is_empty() { page = "%".into() }
        file.preamble = format!("{head}\n\\begin{{document}}\n{page}");
    }
    file.graphics = argument_paths(&head, &body, folder);
    file.authors = by_authors(&head, &styles);
    let mut texts = vec![];
    for named in &bibs {
        let Some(path) = beside(folder, named) else { continue };
        let Some(path) = [PathBuf::from(format!("{}.bib", path.display())), path].into_iter().find(|path| path.is_file()) else {
            file.missing.push(if named.ends_with(".bib") { named.clone() } else { format!("{named}.bib") });
            continue;
        };
        if let Ok(bytes) = std::fs::read(&path) { texts.push(letters(&bytes)) }
        file.read.push(path);
    }
    let said: Vec<&str> = [page.as_str(), summary.as_deref().unwrap_or("")].into_iter().chain(pieces.iter().filter_map(|piece| match piece { Cut::Text(text) => Some(text.as_str()), Cut::Heading { .. } => None })).collect();
    (file.works, file.unknown) = works(&texts, &cited_keys(&said));
    // A list typed in the file (`thebibliography`) has its keys there.
    let typed: Vec<&str> = commands(&body).into_iter().filter(|(_, name, _)| *name == "bibitem").filter_map(|(_, _, end)| group(&body, optional(&body, end).map_or(end, |set| set.end + 1))).map(|key| body[key].trim()).collect();
    file.unknown.retain(|key| !typed.contains(&key.as_str()));
    for (path, place, bytes) in support(folder, &format!("{}\n{}", uncommented(&head), styles.join("\n"))) {
        file.read.push(path);
        file.support.push((place, bytes));
    }
    Taken { title, summary, text: pieces, file }
}

/// The folders of `\graphicspath{{a/}{b/}}`.
fn argument_paths(head: &str, body: &str, folder: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for text in [head, body] {
        let Some(all) = argument_of(text, &["graphicspath"]) else { continue };
        let (inner, mut at) = (&text[all], 0);
        while let Some(open) = inner[at..].find('{').map(|n| at + n) {
            let Some(one) = group(inner, open) else { break };
            out.extend(beside(folder, &inner[one.clone()]));
            at = one.end + 1;
        }
    }
    out
}

/// The file a picture is, as LaTeX looks for it: beside the document, then in its folders of pictures; by the name as
/// written, then with the endings a picture has. One that is kept here is taken before one that must be drawn first.
pub(crate) fn picture_file(address: &str, folder: &Path, graphics: &[PathBuf]) -> Option<PathBuf> {
    let folders = || std::iter::once(folder).chain(graphics.iter().map(PathBuf::as_path));
    let named = |ending: &str| folders().filter_map(|folder| beside(folder, &format!("{address}{ending}"))).find(|path| path.is_file());
    ["", ".png", ".jpg", ".jpeg", ".PNG", ".JPG", ".pdf", ".PDF", ".eps", ".ps"].into_iter().find_map(named)
}

/// Of files handed over together, the ones that are documents, and those that belong to none: a chapter put in by
/// another of them, a `.bib`, a class or a picture one uses and what a run of TeX left are no files to take in by
/// themselves. Without a `.tex` among them nothing is changed.
pub fn sorted(paths: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (documents, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| is_tex(path) && path.is_file());
    if documents.is_empty() { return (documents, rest) }
    let mut used: Vec<PathBuf> = vec![];
    for path in &documents {
        let (Ok(bytes), folder) = (std::fs::read(path), path.parent().unwrap_or(Path::new(""))) else { continue };
        let taken = take(&bytes, folder);
        used.extend(taken.file.read);
        used.extend(taken.text.iter().filter_map(|piece| match piece { Cut::Text(text) => Some(pictures(text)), Cut::Heading { .. } => None }).flatten().filter_map(|picture| picture_file(&picture.address, folder, &taken.file.graphics)));
    }
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let used: Vec<PathBuf> = used.iter().map(|path| real(path)).collect();
    let apart = |path: &PathBuf| !used.contains(&real(path));
    let left = |path: &PathBuf| ending(path).is_some_and(|e| LEFT_BY_TEX.contains(&e.as_str()) || SET_WITH.contains(&e.as_str()));
    (documents.into_iter().filter(apart).collect(), rest.into_iter().filter(|path| apart(path) && !left(path)).collect())
}

/// The document of a project's folder: the one `.tex` in it that is whole (`\begin{document}`). With several there, the
/// one called `main`; none when that does not tell.
pub fn main_in(folder: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).filter(|path| is_tex(path) && std::fs::read(path).is_ok_and(|bytes| opens(&letters(&bytes)).is_some())).collect();
    if found.len() > 1 { found.retain(|path| path.file_stem().is_some_and(|stem| stem.eq_ignore_ascii_case("main"))) }
    if found.len() == 1 { found.pop() } else { None }
}
