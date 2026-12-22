//! What an EPUB is read as: its record, how many pages and pieces, the first lines of its contents, and what looks
//! wrong. `cargo run -p wisp_core --example epub -- FILE… [--page N]` (a folder of Apple Books is packed first).

use std::path::Path;
use wisp_core::epub::{Book, Kind, packed};

fn main() {
    let (mut files, mut page) = (vec![], None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() { if arg == "--page" { page = args.next().and_then(|n| n.parse::<usize>().ok()) } else { files.push(arg) } }
    for file in files {
        let path = Path::new(&file);
        let started = std::time::Instant::now();
        let bytes = if path.is_dir() { packed(path).map_err(|e| e.to_string()) } else { std::fs::read(path).map_err(|e| e.to_string()) };
        let book = match bytes.and_then(|bytes| Book::read(&bytes).map_err(|e| e.to_string())) { Ok(book) => book, Err(why) => { println!("✗ {file}: {why}"); continue } };
        let texts = book.texts();
        if let Some(n) = page { println!("{}", texts.get(n.saturating_sub(1)).map_or("no such page", String::as_str)); continue }
        let count = |test: fn(&Kind) -> bool| book.pieces.iter().filter(|piece| test(&piece.kind)).count();
        let pictures: Vec<&str> = book.pieces.iter().filter_map(|piece| match &piece.kind { Kind::Picture { file, .. } => Some(file.as_str()), _ => None }).collect();
        println!("✓ {} | {} | {:?} | {} | {:?}", book.record.title, book.record.authors, book.record.year, book.record.journal, started.elapsed());
        println!("  pages {} pieces {} longest page {} bytes, blank pages {}; headings {} items {} tables {} code {} formulas {} pictures {} (missing {})", texts.len(), book.pieces.len(), texts.iter().map(String::len).max().unwrap_or(0), texts.iter().filter(|text| text.trim().is_empty()).count(),
            count(|k| matches!(k, Kind::Heading(_))), count(|k| matches!(k, Kind::Item(_))), count(|k| matches!(k, Kind::Table { .. })), count(|k| matches!(k, Kind::Code)), count(|k| matches!(k, Kind::Math(_))), pictures.len(), pictures.iter().filter(|file| book.picture(file).is_none()).count());
        println!("  contents {}: {}", book.contents.len(), book.contents.iter().take(6).map(|entry| format!("{}{} →p.{}", "·".repeat(entry.depth), entry.title, book.page_of(entry.piece) + 1)).collect::<Vec<_>>().join(" / "));
    }
}
