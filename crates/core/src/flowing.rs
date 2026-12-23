//! The files read as running text, where a PDF's pages would be: an EPUB (`epub`), Markdown, plain text, a page of the
//! web saved as HTML, and a Word file (`docx::reading`). Each is read into the same `epub::Book`: pieces in order,
//! a table of contents, and pages cut by how much they hold. So the window, the page numbers of citations, the marks
//! and a phone know one thing, and a further format is a further way to make a `Book`.
//!
//! What a file only points at is not fetched: a picture beside it, or on the web, is a piece with its address and no
//! bytes (`Book::picture` says none), which the window says as it is.

use crate::epub::{Book, Entry, Kind, NO_WORDS as NO_WORDS_IN_BOOK, Piece, Reader, entities, plain, trimmed, year};
use crate::markdown::{self, Block, Marker, Marks, Rich};
use crate::model::Paper;
use crate::structure::is_cjk;
use crate::webpage;
use anyhow::{Result, anyhow, bail};
use std::path::Path;

/// The formats, by the ending a file's name has.
pub const EXTENSIONS: [&str; 7] = ["epub", "docx", "md", "markdown", "txt", "html", "htm"];

/// Said of a file with nothing to read in it (`fulltext::failure_kind` knows it by its beginning).
pub const NO_WORDS: &str = "文件里没有可提取的文字。";

/// Whether files of this format are read here (`PaperFile::format`).
pub fn flows(format: &str) -> bool {
    EXTENSIONS.iter().any(|known| known.eq_ignore_ascii_case(format))
}

/// The name of a format, as a tab or a status says it.
pub fn label(format: &str) -> &'static str {
    match format.to_ascii_lowercase().as_str() {
        "epub" => "EPUB",
        "docx" => "Word",
        "md" | "markdown" => "Markdown",
        "html" | "htm" => "网页",
        "txt" => "文本",
        _ => "PDF",
    }
}

/// What a record made of a file of this format says it came from.
pub fn source(format: &str) -> &'static str {
    match label(format) {
        "EPUB" => "EPUB 导入",
        "Word" => "Word 导入",
        "Markdown" => "Markdown 导入",
        "网页" => "网页导入",
        "文本" => "文本导入",
        _ => "PDF 导入",
    }
}

pub fn format_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Whether a path names a file read here: one that is there, or the folder Apple Books keeps an EPUB as.
pub fn is_flowing(path: &Path) -> bool {
    crate::epub::is_epub(path) || (path.is_file() && flows(&format_of(path)))
}

pub fn open(path: &Path) -> Result<Book> {
    let format = format_of(path);
    if format == "epub" { return Book::open(path) }
    let bytes = std::fs::read(path).map_err(|e| anyhow!("无法读取文件：{e}"))?;
    read(&bytes, &format)
}

/// The file of these bytes, by its format.
pub fn read(bytes: &[u8], format: &str) -> Result<Book> {
    let book = match format {
        "epub" => return Book::read(bytes),
        "docx" => crate::docx::reading::book(bytes)?,
        "md" | "markdown" => marked(&decoded(bytes)),
        "html" | "htm" => page(&decoded(bytes)),
        "txt" => text(&decoded(bytes)),
        other => bail!("不支持提取 .{other} 文件的文字。"),
    };
    if book.pieces.is_empty() { bail!(NO_WORDS) }
    Ok(book)
}

/// A file about to join a library: the record it gives of itself, when it says a title, and its text page by page.
pub fn taken(path: &Path) -> (Option<Paper>, Result<Vec<String>, String>) {
    if format_of(path) == "epub" { return crate::epub::taken(path) }
    let book = match open(path) { Ok(book) => book, Err(e) => return (None, Err(e.to_string())) };
    let pages = book.texts();
    let pages = if pages.iter().all(|page| page.trim().is_empty()) { Err(NO_WORDS.into()) } else { Ok(pages) };
    (Some(book.record).filter(|record| !record.title.is_empty()), pages)
}

/// Whether a kept failure says a file has no words, of a book or of any other.
pub fn wordless(message: &str) -> bool {
    message == NO_WORDS_IN_BOOK || message.starts_with("文件里没有可提取的文字")
}

/// A file's bytes as text: by its mark, as UTF-8, by the encoding a web page names, as Chinese Windows programs write
/// it (GB 18030), and last as Western ones do.
fn decoded(bytes: &[u8]) -> String {
    use encoding_rs::{Encoding, GB18030, UTF_8, WINDOWS_1252};
    if let Some((encoding, mark)) = Encoding::for_bom(bytes) { return encoding.decode_without_bom_handling(&bytes[mark..]).0.into_owned() }
    if let Ok(text) = std::str::from_utf8(bytes) { return text.to_string() }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    let named = head.find("charset=").and_then(|at| Encoding::for_label(head[at + 8..].trim_start_matches(['"', '\'']).split(|c: char| !c.is_ascii_alphanumeric() && !"-_".contains(c)).next()?.as_bytes()));
    for encoding in named.into_iter().chain([GB18030]) {
        if encoding == UTF_8 { continue }
        if let Some(text) = encoding.decode_without_bom_handling_and_without_replacement(bytes) { return text.into_owned() }
    }
    // A byte or two gone wrong in what is UTF-8 otherwise: most of what is no ASCII reads as it.
    let forgiven = String::from_utf8_lossy(bytes);
    let (broken, read) = forgiven.chars().filter(|c| !c.is_ascii()).fold((0, 0), |(broken, read), c| if c == '\u{fffd}' { (broken + 1, read) } else { (broken, read + 1) });
    if read > broken { return forgiven.into_owned() }
    WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned()
}

/// The table of contents of a file that has only its headings: how deep each stands below the largest of them.
pub(crate) fn contents(pieces: &[Piece]) -> Vec<Entry> {
    let heads: Vec<(usize, u8, &str)> = pieces.iter().enumerate().filter_map(|(at, piece)| match piece.kind { Kind::Heading(level) => Some((at, level, piece.text.text.as_str())), _ => None }).collect();
    let top = heads.iter().map(|(_, level, _)| *level).min().unwrap_or(1);
    heads.into_iter().map(|(piece, level, title)| Entry { depth: (level - top) as usize, title: title.replace('\n', " "), piece }).collect()
}

/// The file put together: its contents from its headings, the pictures written into it kept with it.
pub(crate) fn bound(record: Paper, mut read: Reader, mut zip: crate::docx::Zip) -> Book {
    // The file is one: no piece of it begins a page for standing where HTML was read, and a link to a place it has not leads nowhere.
    read.starts.clear();
    read.places.remove("");
    for (name, bytes) in std::mem::take(&mut read.held) { zip.set(&name, &bytes) }
    let contents = contents(&read.pieces);
    Book::of(record, contents, read, zip)
}

// ---- lines

/// The lines of a paragraph as a program wrapped them, which are one: each but the last about as wide as the next, and
/// no wider than an editor wraps at. Lines a person ended (an address, a poem, a paragraph to a line) are not.
fn wrapped<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    let widths: Vec<usize> = lines.map(markdown::width).collect();
    let Some((_, full)) = widths.split_last().filter(|(_, full)| !full.is_empty()) else { return false };
    let (least, most) = full.iter().fold((usize::MAX, 0), |(least, most), &width| (least.min(width), most.max(width)));
    least >= 50 && most <= 130 && most - least <= 30
}

/// A paragraph's lines as they are to be read: joined when they were only wrapped; each a paragraph when one of them is
/// as long as a paragraph; else kept as lines.
fn unwrapped(rich: Rich) -> Vec<Rich> {
    if !rich.text.contains('\n') { return vec![rich] }
    if !wrapped(rich.text.split('\n')) {
        if rich.text.split('\n').all(|line| markdown::width(line) < 100) { return vec![rich] }
        let mut out = vec![Rich::default()];
        for (range, marks) in rich.spans() {
            for (n, part) in rich.text[range].split('\n').enumerate() {
                if n > 0 { out.push(Rich::default()) }
                if let Some(last) = out.last_mut() { last.push(part, marks.clone()) }
            }
        }
        return out.into_iter().map(trimmed).filter(|rich| !rich.text.is_empty()).collect();
    }
    let mut out = Rich::default();
    for (range, marks) in rich.spans() {
        for (n, part) in rich.text[range.clone()].split('\n').enumerate() {
            let part = if n > 0 { part.trim_start() } else { part };
            // Chinese has no space where a line was broken.
            let next = part.chars().next().or_else(|| rich.text[range.end..].chars().next());
            if n > 0 && !(out.text.ends_with(is_cjk) && next.is_some_and(is_cjk)) && !out.text.ends_with(' ') { out.push(" ", Marks::default()) }
            out.push(part, marks.clone());
        }
    }
    vec![out]
}

// ---- Markdown

fn marked(text: &str) -> Book {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let (mut record, body) = front(&text);
    let mut read = Reader::web();
    let mut held: Vec<&str> = vec![];
    // Lines with their pictures taken out are lines of their own making.
    let lines: Vec<&str> = body.split('\n').collect();
    let mut code: Option<(char, usize)> = None;
    let made: Vec<(String, Vec<(String, String)>)> = lines.iter().map(|line| {
        match (code, markdown::fence(line)) {
            (None, Some((mark, n, _))) => { code = Some((mark, n)); return (line.to_string(), vec![]) }
            (Some((mark, n)), Some((other, m, rest))) if other == mark && m >= n && rest.is_empty() => { code = None; return (line.to_string(), vec![]) }
            (Some(_), _) => return (line.to_string(), vec![]),
            (None, None) => {}
        }
        pictures(line)
    }).collect();
    let mut waiting: Vec<(String, String)> = vec![];
    let mut at = 0;
    let mut code: Option<(char, usize)> = None;
    while at < made.len() {
        let (line, shown) = &made[at];
        let fence = markdown::fence(line);
        let was = code;
        match (code, fence) {
            (None, Some((mark, n, _))) => code = Some((mark, n)),
            (Some((mark, n)), Some((other, m, rest))) if other == mark && m >= n && rest.is_empty() => code = None,
            _ => {}
        }
        if was.is_some() || code.is_some() { held.push(line); at += 1; continue }
        if let Some(until) = html_block(&lines[at..]) {
            put(&mut held, &mut waiting, &mut read);
            read.part("", &lines[at..at + until].join("\n"));
            at += until;
            continue;
        }
        waiting.extend(shown.iter().cloned());
        // A line that was pictures alone parts what is above it from them.
        if !shown.is_empty() && line.trim().is_empty() { put(&mut held, &mut waiting, &mut read) } else { held.push(line) }
        if line.trim().is_empty() && !waiting.is_empty() { put(&mut held, &mut waiting, &mut read) }
        at += 1;
    }
    put(&mut held, &mut waiting, &mut read);
    if record.title.is_empty() { record.title = title(&read.pieces) }
    bound(record, read, Default::default())
}

/// The Markdown held so far as pieces, then the pictures that stood among it.
fn put(held: &mut Vec<&str>, waiting: &mut Vec<(String, String)>, read: &mut Reader) {
    if held.iter().any(|line| !line.trim().is_empty()) { pieces(markdown::parse(&held.join("\n")), 0, false, read) }
    held.clear();
    for (alt, src) in waiting.drain(..) {
        let file = read.shown(&src);
        read.piece(Kind::Picture { file, alt }, Rich::default());
    }
}

/// The title a file gives itself: the heading it opens with. Not one as short as `Introduction` or `README`: papers are
/// told apart by their titles, and a second file headed so would be taken for the first. Nor the first of several
/// headings as high: a file of chapters opens with a chapter's.
pub(crate) fn title(pieces: &[Piece]) -> String {
    let says = |title: &String| title.chars().filter(|c| c.is_alphanumeric()).map(|c| if is_cjk(c) { 3 } else { 1 }).sum::<usize>() > 12;
    let level = |piece: &Piece| if let Kind::Heading(level) = piece.kind { level } else { u8::MAX };
    let alone = |first: &&Piece| pieces.iter().filter(|piece| level(piece) <= level(first)).count() == 1;
    pieces.iter().find(|piece| !matches!(piece.kind, Kind::Picture { .. } | Kind::Rule)).filter(|piece| level(piece) <= 2 && heading(piece.text.text.trim()).is_none()).filter(alone).map(|piece| piece.text.text.replace('\n', " ")).filter(says).unwrap_or_default()
}

/// What a file says of itself between two `---` at its head (YAML), and the rest of it.
fn front(text: &str) -> (Paper, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let mut record = Paper::default();
    let Some(rest) = text.strip_prefix("---\n") else { return (record, text) };
    let Some(end) = rest.match_indices('\n').map(|(at, _)| at).find(|at| { let line = rest[at + 1..].split('\n').next().unwrap_or("").trim_end(); line == "---" || line == "..." }) else { return (record, text) };
    let said = &rest[..end];
    // Two rules with words between them, and no record.
    if !said.lines().any(|line| line.split_once(':').is_some_and(|(key, _)| !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || "-_ ".contains(c)))) { return (record, text) }
    let mut list: Option<&str> = None;
    let mut authors: Vec<String> = vec![];
    let bare = |value: &str| value.trim().trim_matches(['"', '\'']).trim().to_string();
    for line in said.lines() {
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            if list == Some("author") { authors.push(bare(item.strip_prefix("name:").unwrap_or(item))) }
            continue;
        }
        let Some((key, value)) = line.split_once(':').filter(|(key, _)| !key.starts_with([' ', '\t'])) else { continue };
        let value = value.trim();
        list = None;
        match key.trim().to_ascii_lowercase().as_str() {
            "title" => record.title = bare(value),
            "author" | "authors" => { list = Some("author"); authors.extend(value.trim_matches(['[', ']']).split([',', ';', '，', '；', '、']).map(bare).filter(|name| !name.is_empty())) }
            "date" | "year" => record.year = year(value),
            "doi" => record.doi = crate::lookup::find_doi(value).unwrap_or_default(),
            "journal" => record.journal = bare(value),
            "url" | "source" if value.contains("://") => record.url = bare(value),
            _ => {}
        }
    }
    record.authors = authors.join("; ");
    let after = &rest[end + 1..];
    (record, after.split_once('\n').map_or("", |(_, body)| body))
}

/// A line without the pictures in it (`![…](…)`, one that is a link too), and those pictures: what each says, where it is.
fn pictures(line: &str) -> (String, Vec<(String, String)>) {
    let (mut out, mut found, mut rest) = (String::new(), vec![], line);
    while let Some(at) = rest.find("![") {
        let quoted = out.matches('`').count() + rest[..at].matches('`').count();
        let read = (quoted % 2 == 0).then(|| {
            let mid = at + rest[at..].find("](")?;
            let alt = &rest[at + 2..mid];
            // An address may hold brackets of its own, in pairs.
            let mut depth = 0;
            let end = rest[mid + 1..].char_indices().find(|(_, c)| { match c { '(' => depth += 1, ')' => depth -= 1, _ => {} } depth == 0 })?.0 + mid + 1;
            let inner = rest[mid + 2..end].trim();
            let src = match inner.strip_prefix('<') { Some(inner) => inner.split('>').next()?, None => inner.split(" \"").next()?.split(" '").next()?.trim() };
            (!src.is_empty()).then(|| (alt.to_string(), src.to_string(), end + 1))
        }).flatten();
        let Some((alt, src, end)) = read else { out.push_str(&rest[..at + 2]); rest = &rest[at + 2..]; continue };
        found.push((alt, src));
        // `[![…](…)](…)`: the link round it goes with it.
        let linked = rest[..at].strip_suffix('[').and_then(|before| Some((before, rest[end..].strip_prefix("](")?.split_once(')')?.1)));
        match linked {
            Some((before, after)) => { out.push_str(before); rest = after }
            None => { out.push_str(&rest[..at]); rest = &rest[end..] }
        }
    }
    out.push_str(rest);
    (out, found)
}

/// How many of these lines are a block of HTML: from one that opens with a tag that makes a block, to a blank line, a
/// table to its end. Tables and pictures come so out of many a program that writes Markdown.
fn html_block(lines: &[&str]) -> Option<usize> {
    const TAGS: [&str; 22] = ["table", "div", "p", "img", "figure", "details", "summary", "center", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "dl", "blockquote", "pre", "section", "picture", "hr"];
    let first = lines.first()?.trim_start();
    if first.starts_with("<!--") { return Some(lines.iter().position(|line| line.contains("-->")).map_or(1, |n| n + 1)) }
    let name = first.strip_prefix('<')?.trim_start_matches('/').split(|c: char| !c.is_ascii_alphanumeric()).next()?.to_ascii_lowercase();
    if !TAGS.contains(&name.as_str()) { return None }
    let blank = lines.iter().position(|line| line.trim().is_empty()).unwrap_or(lines.len());
    if !matches!(name.as_str(), "table" | "pre") { return Some(blank) }
    let close = format!("</{name}");
    Some(lines.iter().position(|line| line.to_ascii_lowercase().contains(&close)).map_or(blank, |n| n + 1))
}

fn pieces(blocks: Vec<Block>, depth: usize, quote: bool, read: &mut Reader) {
    let add = |read: &mut Reader, kind: Kind, text: Rich, indent: usize| {
        let text = if kind == Kind::Code { text } else { tagged(text) };
        read.pieces.push(Piece { kind, text, indent, quote });
    };
    for block in blocks {
        match block {
            Block::Paragraph(rich) => for rich in unwrapped(rich) { add(read, if depth > 0 { Kind::Item(String::new()) } else { Kind::Text }, rich, depth) },
            Block::Heading(level, rich) => {
                // As the services that draw Markdown name a heading, for a contents written by hand to lead to it.
                let slug: String = rich.text.to_lowercase().chars().filter_map(|c| if c.is_alphanumeric() || "-_".contains(c) { Some(c) } else if c == ' ' { Some('-') } else { None }).collect();
                read.places.entry(format!("#{slug}")).or_insert(read.pieces.len());
                add(read, Kind::Heading(level), rich, depth);
            }
            Block::Item { marker, text, mut children } => {
                let mark = match marker { Marker::Bullet => "•".to_string(), Marker::Number(n) => format!("{n}."), Marker::Todo(done) => if done { "☑" } else { "☐" }.to_string() };
                let mut text = text;
                // An item whose words went on on the next line.
                if let Some(Block::Paragraph(more)) = children.first() && markdown::width(&text.text) >= 50 && !text.text.ends_with(['.', '。', '：', ':', '；', ';', '！', '!', '？', '?']) {
                    let mut whole = text.clone();
                    if !(whole.text.ends_with(is_cjk) && more.text.starts_with(is_cjk)) { whole.push(" ", Marks::default()) }
                    for more in unwrapped(more.clone()) { for (range, marks) in more.spans() { whole.push(&more.text[range], marks.clone()) } }
                    text = whole;
                    children.remove(0);
                }
                add(read, Kind::Item(mark), text, depth + 1);
                pieces(children, depth + 1, quote, read);
            }
            Block::Code { text, .. } => if !text.trim().is_empty() { add(read, Kind::Code, Rich::plain(&text), depth) },
            Block::Quote(children) => pieces(children, depth, true, read),
            Block::Rule => add(read, Kind::Rule, Rich::default(), depth),
            Block::Math { tex, .. } => add(read, Kind::Math(tex), Rich::default(), depth),
            Block::Table { mut rows, .. } => {
                for cell in rows.iter_mut().flatten() { *cell = tagged(std::mem::take(cell)) }
                // A table written without headings has an empty row of them.
                let head = if rows.first().is_some_and(|row| row.iter().all(|cell| cell.text.trim().is_empty())) { rows.remove(0); 0 } else { 1 };
                if !rows.is_empty() { read.table(rows, head) }
            }
        }
    }
}

/// A link to a heading of the file (`[words](#heading)`) or to a file beside it, which `markdown::inline` leaves as
/// written: the first as a link, the second as its words.
fn led(rich: Rich) -> Rich {
    if !rich.text.contains("](") { return rich }
    let mut out = Rich::default();
    for (range, marks) in rich.spans() {
        if marks.code || marks.math { out.push(&rich.text[range], marks.clone()); continue }
        let mut rest = &rich.text[range];
        while let Some(mid) = rest.find("](") {
            let (Some(from), Some(end)) = (rest[..mid].rfind('['), rest[mid..].find(')').map(|end| mid + end)) else { break };
            let to = &rest[mid + 2..end];
            if to.is_empty() || to.contains(char::is_whitespace) { break }
            out.push(&rest[..from], marks.clone());
            out.push(&rest[from + 1..mid], Marks { link: to.starts_with('#').then(|| to.to_lowercase()), ..marks.clone() });
            rest = &rest[end + 1..];
        }
        out.push(rest, marks.clone());
    }
    out
}

/// The few tags of HTML that stand among words in Markdown, read; any other `<` is itself.
fn tagged(rich: Rich) -> Rich {
    let rich = led(rich);
    if !rich.text.contains(['<', '&']) { return rich }
    let mut out = Rich::default();
    let (mut sup, mut sub, mut bold, mut italic, mut underline) = (0i32, 0i32, 0i32, 0i32, 0i32);
    for (range, marks) in rich.spans() {
        if marks.code || marks.math { out.push(&rich.text[range], marks.clone()); continue }
        let mut rest = &rich.text[range];
        loop {
            let at = rest.find('<').unwrap_or(rest.len());
            let now = Marks { sup: marks.sup || sup > 0, sub: marks.sub || sub > 0, bold: marks.bold || bold > 0, italic: marks.italic || italic > 0, underline: marks.underline || underline > 0, ..marks.clone() };
            out.push(&entities(&rest[..at]), now.clone());
            rest = &rest[at..];
            if rest.is_empty() { break }
            let tag = rest.find('>').map(|end| rest[1..end].trim_end_matches('/').trim().to_ascii_lowercase()).unwrap_or_default();
            let (name, step) = tag.strip_prefix('/').map_or((tag.as_str(), 1), |name| (name, -1));
            let count = match name { "sup" => &mut sup, "sub" => &mut sub, "b" | "strong" => &mut bold, "i" | "em" => &mut italic, "u" => &mut underline, "br" => { out.push("\n", Marks::default()); rest = &rest[rest.find('>').map_or(1, |end| end + 1)..]; continue } _ => { out.push("<", now); rest = &rest[1..]; continue } };
            *count = (*count + step).max(0);
            rest = &rest[tag.len().max(1)..];
            rest = &rest[rest.find('>').map_or(0, |end| end + 1)..];
        }
    }
    trimmed(out)
}

// ---- HTML

fn page(html: &str) -> Book {
    let lower = html.to_ascii_lowercase();
    let (meta, article) = (webpage::meta(html, ""), webpage::article(html, ""));
    let mut record = meta.paper();
    if record.title.is_empty() { record.title = article.title }
    if record.journal.is_empty() { record.journal = article.site }
    if record.year.is_none() { record.year = article.year }
    record.title = record.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut read = Reader::web();
    let (dialog, page) = dialog_of(html, &lower);
    let lower = page.to_ascii_lowercase();
    // Saved with a dialog open over the page: that is what was being read, and it goes by its own heading. Two dialogs of
    // one page are then two texts, not one paper with two files.
    if let Some((dialog, true)) = dialog {
        read.part("", dialog);
        if let Some(head) = read.pieces.iter().find(|piece| matches!(piece.kind, Kind::Heading(_))) {
            record = Paper { title: head.text.text.split_whitespace().collect::<Vec<_>>().join(" "), journal: record.journal, ..Default::default() };
            return bound(record, read, Default::default());
        }
        read = Reader::web();
    }
    read.part("", main_of(&page, &lower));
    if let Some((dialog, _)) = dialog {
        read.piece(Kind::Rule, Rich::default());
        read.part("", dialog);
    }
    // `<title>` names the site after the page's own heading (`… - Plant Blog`).
    let headed = title(&read.pieces);
    if !headed.is_empty() && record.title.strip_prefix(headed.as_str()).is_some_and(|rest| rest.trim_start().starts_with(['-', '|', '–', '—', '_', '·'])) { record.title = headed }
    // A page whose text stands in what is left out (a letter written as a form) is read whole.
    if read.pieces.iter().all(|piece| piece.words().trim().is_empty()) {
        read = Reader::default();
        read.part("", html);
    }
    if record.title.is_empty() { record.title = title(&read.pieces) }
    bound(record, read, Default::default())
}

/// The part of a page that is its text: an `<article>` or its `<main>` when most of what the page says is in that one
/// element. A page of many articles (a list of them, each a card) is none of them, and what stands before them is its text too.
fn main_of<'a>(html: &'a str, lower: &str) -> &'a str {
    let said = |part: &str| plain(part).chars().count();
    let whole = said(lower);
    for name in ["article", "main"] {
        let Some(at) = lower.find(&format!("<{name}")) else { continue };
        let Some(end) = end_of(lower, at, name) else { continue };
        if said(&lower[at..end]) * 5 >= whole * 2 { return &html[at..end] }
    }
    html
}

/// Where the element `name` that opens at `at` closes: its own end, past others of the name inside it (the comments under
/// an article).
fn end_of(lower: &str, at: usize, name: &str) -> Option<usize> {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let mut depth = 0;
    for (n, _) in lower[at..].match_indices('<') {
        let here = &lower[at + n..];
        if here.starts_with(&open) { depth += 1 } else if here.starts_with(&close) { depth -= 1; if depth == 0 { return Some(at + n) } }
    }
    None
}

/// A dialog that stands over the page with a text of its own in it, outside the page's main part, and whether it was
/// surely open when the page was saved. Most pages say so (`<dialog open>`, or `hidden` on the dialogs that are not); one
/// that hides its dialogs in its style sheet does not, and what it holds is then read after the page, not instead of it.
/// A dialog that asks about cookies is no text. With it, the page without its dialogs, open or not.
fn dialog_of<'a>(html: &'a str, lower: &str) -> (Option<(&'a str, bool)>, String) {
    let main = lower.find("<main").and_then(|at| Some(at..end_of(lower, at, "main")?)).unwrap_or(0..0);
    let (mut found, mut hides, mut page, mut from) = (None, false, String::new(), 0);
    for (at, _) in lower.match_indices('<') {
        // Within a dialog already taken.
        if at < from { continue }
        let tag = &lower[at..at + lower[at..].find('>').map_or(0, |end| end + 1)];
        let element = tag.starts_with("<dialog");
        if !element && !tag.contains("aria-modal=\"true\"") || tag.starts_with("<!--") || main.contains(&at) { continue }
        let name = tag[1..].split(|c: char| !c.is_ascii_alphanumeric() && c != '-').next().unwrap_or_default();
        let Some(end) = end_of(lower, at, name) else { continue };
        page.push_str(&html[from..at]);
        from = end;
        let says = |word: &str| tag.split(|c: char| c.is_whitespace() || c == '>').any(|part| part == word || part.strip_prefix(word).is_some_and(|rest| rest.starts_with('=')));
        if says("hidden") || tag.contains("aria-hidden=\"true\"") || tag.replace(' ', "").contains("display:none") || element && !says("open") { hides = true; continue }
        if ["cookie", "consent", "onetrust", "privacy", "gdpr"].iter().any(|word| tag.contains(word)) { continue }
        if plain(&lower[at..end]).chars().count() >= DIALOG { found = Some((&html[at..end], element)) }
    }
    page.push_str(&html[from..]);
    (found.map(|(dialog, open)| (dialog, open || hides)), page)
}

/// How many letters make a dialog a text to read, and not a question or a form.
const DIALOG: usize = 400;

// ---- plain text

fn text(text: &str) -> Book {
    let text = text.replace("\r\n", "\n").replace(['\r', '\u{c}'], "\n");
    let mut read = Reader::web();
    let lines: Vec<&str> = text.split('\n').collect();
    for block in lines.split(|line| line.trim().is_empty()).filter(|block| !block.is_empty()) {
        // Columns held by spaces: kept as they stand.
        let columns = block.iter().filter(|line| line.trim().contains("   ") || line.trim().contains('\t')).count();
        if block.len() > 1 && columns * 2 > block.len() { read.piece(Kind::Code, Rich::plain(&block.join("\n"))); continue }
        let mut held: Vec<&str> = vec![];
        let put = |held: &mut Vec<&str>, read: &mut Reader| {
            if !held.is_empty() { for rich in unwrapped(Rich::plain(&held.join("\n"))) { read.piece(Kind::Text, trimmed(rich)) } }
            held.clear();
        };
        for line in block {
            // A line that begins further in begins a paragraph, as books in Chinese have them.
            if line.starts_with('\u{3000}') || line.starts_with("  ") { put(&mut held, &mut read) }
            match heading(line.trim()) {
                Some(level) => { put(&mut held, &mut read); read.piece(Kind::Heading(level), Rich::plain(line.trim())) }
                None => held.push(line),
            }
        }
        put(&mut held, &mut read);
    }
    bound(Paper::default(), read, Default::default())
}

/// The level of a line that heads a part or a chapter by what it says: `第三章 …`, `Chapter 3 …`. No other line of a
/// plain text says of itself that it is a heading.
fn heading(line: &str) -> Option<u8> {
    if line.chars().count() > 40 || line.ends_with(['。', '，', ',', '；', ';', '.']) { return None }
    if let Some(rest) = line.strip_prefix('第') {
        let number = rest.chars().take_while(|c| c.is_ascii_digit() || "零〇一二三四五六七八九十百千两".contains(*c)).map(char::len_utf8).sum::<usize>();
        let unit = rest[number..].chars().next().filter(|_| number > 0)?;
        let after = rest[number + unit.len_utf8()..].chars().next();
        if after.is_some_and(|c| !c.is_whitespace() && !"：:、.".contains(c)) { return None }
        return match unit { '部' | '卷' | '篇' => Some(1), '章' | '回' => Some(2), '节' => Some(3), _ => None };
    }
    let (word, rest) = line.split_once(' ')?;
    let number = rest.split([' ', ':', '.', '—', '-']).next()?;
    let numbered = !number.is_empty() && (number.chars().all(|c| c.is_ascii_digit()) || number.chars().all(|c| "IVXLC".contains(c)));
    match word.to_ascii_lowercase().as_str() { "part" if numbered => Some(1), "chapter" if numbered => Some(2), _ => None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(book: &Book) -> Vec<(&Kind, &str, usize)> {
        book.pieces.iter().map(|p| (&p.kind, p.text.text.as_str(), p.indent)).collect()
    }

    fn picture(file: &str, alt: &str) -> Kind {
        Kind::Picture { file: file.into(), alt: alt.into() }
    }

    #[test]
    fn markdown_is_read_into_the_pieces_of_a_book() {
        let text = "---\ntitle: \"Roots: a note\"\nauthors:\n  - Ann Lee\n  - Bo Li\ndate: 2024-05-01\n---\n\n# Roots\n\nWater **moves** H<sub>2</sub>O, see [how](#how-it-is).\n\n- one\n  1. deep\n- [x] done\n\n> said\n\n![A root](img/root.png)\n\n```r\n![no](x)\n```\n\n| Gene | n |\n|---|---|\n| WOX5 | 3 |\n\n$$x^2$$\n\n## How it is\n\nwords ![in](https://a.org/b.png) after\n";
        let book = read(text.as_bytes(), "md").unwrap();
        assert_eq!((book.record.title.as_str(), book.record.authors.as_str(), book.record.year), ("Roots: a note", "Ann Lee; Bo Li", Some(2024)));
        let bullet = |mark: &str| Kind::Item(mark.into());
        let kinds = kinds(&book);
        assert_eq!(kinds[..5], [(&Kind::Heading(1), "Roots", 0), (&Kind::Text, "Water moves H2O, see how.", 0), (&bullet("•"), "one", 1), (&bullet("1."), "deep", 2), (&bullet("☑"), "done", 1)]);
        assert!(book.pieces[5].quote && kinds[6].0 == &picture("img/root.png", "A root"));
        assert_eq!(kinds[7], (&Kind::Code, "![no](x)", 0));
        assert!(matches!(kinds[8].0, Kind::Table { rows, head: 1 } if rows[1][0].text == "WOX5"));
        assert_eq!(kinds[9].0, &Kind::Math("x^2".into()));
        assert_eq!(kinds[10..], [(&Kind::Heading(2), "How it is", 0), (&Kind::Text, "words  after", 0), (&picture("https://a.org/b.png", "in"), "", 0)]);
        assert!(book.pieces[1].text.runs.iter().any(|(_, marks)| marks.link.as_deref() == Some("#10")));
        assert_eq!(book.contents.iter().map(|e| (e.depth, e.piece)).collect::<Vec<_>>(), [(0, 0), (1, 10)]);
    }

    #[test]
    fn html_in_markdown_is_read_as_html() {
        let book = read(b"# Results\n\n<table><tr><th>a</th><th>b</th></tr>\n\n<tr><td>1</td><td>2</td></tr></table>\n\nafter\n\n<p align=\"center\"><img src=\"data:image/png;base64,cG5n\" alt=\"fig\"></p>\n", "md").unwrap();
        assert!(matches!(&book.pieces[1].kind, Kind::Table { rows, head: 1 } if rows.len() == 2));
        assert_eq!((book.pieces[2].text.text.as_str(), &book.pieces[3].kind), ("after", &picture("data-1", "fig")));
        assert_eq!(book.picture("data-1").as_deref(), Some(&b"png"[..]));
        assert_eq!((book.pages.len(), book.record.title.as_str()), (1, ""), "a title that names no one paper is none");
        assert_eq!(read("# 根系吸水的机制\n\n水。".as_bytes(), "md").unwrap().record.title, "根系吸水的机制");
        assert_eq!(read("# 根系吸水的机制\n\n水。\n\n# 根系的结构\n\n根。".as_bytes(), "md").unwrap().record.title, "", "the first of several chapters");
    }

    #[test]
    fn lines_a_program_wrapped_are_one_paragraph_and_others_are_not() {
        let wide = "The roots of a plant take up water and what is dissolved in it,";
        let one = |text: &str, format: &str| read(text.as_bytes(), format).unwrap().pieces.iter().map(|p| p.text.text.clone()).collect::<Vec<_>>();
        assert_eq!(one(&format!("{wide}\n{wide}\nand more."), "md"), [format!("{wide} {wide} and more.")]);
        assert_eq!(one("根系从土壤中吸收水分以及溶解在其中的养分并且运送到地上\n部分供给叶片使用。", "txt"), ["根系从土壤中吸收水分以及溶解在其中的养分并且运送到地上部分供给叶片使用。"]);
        assert_eq!(one("a rose\nis a rose", "md"), ["a rose\nis a rose"]);
        let long = "word ".repeat(40);
        assert_eq!(one(&format!("{long}\n{long}\nend"), "md").len(), 3, "a paragraph to a line, as articles from the web are kept");
    }

    #[test]
    fn a_plain_text_has_its_chapters() {
        let book = read("第一章 根\n　　根系生长。\n　　水分吸收。\n第二章的内容很多，\n\ngene   n   p\na      1   2\nb      3   4\n".as_bytes(), "txt").unwrap();
        assert_eq!(kinds(&book)[..3], [(&Kind::Heading(2), "第一章 根", 0), (&Kind::Text, "根系生长。", 0), (&Kind::Text, "水分吸收。\n第二章的内容很多，", 0)]);
        assert_eq!((&book.pieces[3].kind, book.contents.len()), (&Kind::Code, 1));
        // As Notepad saved it in Chinese Windows of years ago, and as a Western one did.
        assert_eq!(read(&encoding_rs::GB18030.encode("根系生长需要水").0, "txt").unwrap().texts(), ["根系生长需要水"]);
        assert_eq!(read(b"caf\xe9 au lait", "txt").unwrap().texts(), ["café au lait"]);
        assert_eq!(read(b" \n ", "txt").err().unwrap().to_string(), NO_WORDS);
    }

    #[test]
    fn a_saved_page_is_read_without_what_stands_round_its_text() {
        let html = r##"<html><head><title>Root water - Site</title><meta name="citation_title" content="Root water uptake"><meta name="citation_doi" content="10.1234/abc"><meta name="citation_author" content="Lee, Ann"></head>
            <body><nav><a href="/">Home</a></nav><article><h1 id="t">Root water uptake</h1><p>Roots take up <span class="katex"><span class="katex-mathml"><math><mi>a</mi></math></span><span aria-hidden="true">a<span>a</span></span></span> water.</p>
            <img data-src="https://a.org/x.png" src="data:image/gif;base64,R0" alt="x"><p>See <a href="#t">top</a>.</p></article><aside>More to read</aside><footer>© 2024</footer></body></html>"##;
        let book = read(html.as_bytes(), "html").unwrap();
        assert_eq!((book.record.title.as_str(), book.record.doi.as_str(), book.record.authors.as_str()), ("Root water uptake", "10.1234/abc", "Lee, Ann"));
        assert_eq!(kinds(&book), [(&Kind::Heading(1), "Root water uptake", 0), (&Kind::Text, "Roots take up a water.", 0), (&picture("https://a.org/x.png", "x"), "", 0), (&Kind::Text, "See top.", 0)]);
        assert!(book.pieces[3].text.runs.iter().any(|(_, marks)| marks.link.as_deref() == Some("#0")));
        // A page of cards, each an article: what stands before and between them is its text too.
        let card = |n: usize| format!("<article><h3>Card {n}</h3><p>What the {n}th study found about the roots of plants.</p></article>");
        let cards = format!("<html><head><title>Roots in 2026, a review - Site</title></head><body><nav>Home</nav><main><h1>Roots in 2026, a review</h1><ol><li><p>First finding.</p></li></ol>{}{}</main></body></html>", card(1), card(2));
        let book = read(cards.as_bytes(), "html").unwrap();
        assert_eq!((book.record.title.as_str(), book.pieces[0].text.text.as_str(), book.pieces.len()), ("Roots in 2026, a review", "Roots in 2026, a review", 6));
        // The comments under an article are not where it ends.
        let html = "<body><p>Menu</p><article><p>The long text of the article itself.</p><article>A comment</article><p>Its end.</p></article><p>Else</p></body>";
        assert!(read(html.as_bytes(), "html").unwrap().texts()[0].ends_with("Its end."));
        // Saved with a dialog open over it: the dialog is the text, under its own heading.
        let modal = |more: &str| format!("<div class=\"d\" aria-modal=\"true\"{more}><button>Close</button><h2>RFdiffusion3 designs enzymes</h2><p>{}</p></div>", "What the paper found. ".repeat(30));
        let page = |dialogs: &str| read(cards.replace("</main>", &format!("</main>{dialogs}")).as_bytes(), "html").unwrap();
        let open = page(&format!("{}<div aria-modal=\"true\" hidden=\"\"></div>", modal("")));
        assert_eq!((open.record.title.as_str(), open.pieces.len()), ("RFdiffusion3 designs enzymes", 2));
        // Closed, it is not read; where the page does not say which is open, nothing of either is lost.
        assert_eq!((page(&modal(" hidden=\"\"")).pieces.len(), page(&modal(" id=\"cookie-box\"")).pieces.len()), (6, 6));
        let unsaid = page(&modal(""));
        assert_eq!((unsaid.record.title.as_str(), unsaid.pieces.len()), ("Roots in 2026, a review", 9));
        let gbk = encoding_rs::GBK.encode("<meta charset=\"gb2312\"><p>根系</p>").0.into_owned();
        assert_eq!(read(&gbk, "htm").unwrap().texts(), ["根系"]);
    }
}
