//! What `read_layout` makes of PDFs: each page's columns and the pieces it is read in, and how many figures,
//! mentions, citations and references were found, with the time it took and the size of the answer.
//!
//!     cargo run --release -p wisp_core --example layout -- a.pdf [b.pdf …] [--json]

use wisp_core::pagemap;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|arg| arg == "--json");
    for path in args.iter().filter(|arg| !arg.starts_with("--")) {
        let Ok(data) = std::fs::read(path) else { println!("{path}: cannot be read"); continue };
        let started = std::time::Instant::now();
        let Some(map) = pagemap::read(data, pagemap::PAGES) else { println!("{path}: cannot be parsed"); continue };
        let took = started.elapsed();
        let answer = map.json(&[]);
        let size = serde_json::to_string(&answer).map_or(0, |text| text.len());
        if json { println!("{}", serde_json::to_string_pretty(&answer).unwrap_or_default()); continue }
        println!("{path}: {} pages, {} figures, {} mentions, {} citations, {} references, {} ms, {} KB", map.pages.len(), map.index.places().len(), map.mentions.len(), map.cited.places.len(), map.cited.entries.len(), took.as_millis(), size / 1024);
        for (at, page) in map.pages.iter().enumerate() {
            let pieces: Vec<String> = page.pieces.iter().map(|(kind, [x0, y0, x1, y1])| format!("{} {x0:.0},{y0:.0}–{x1:.0},{y1:.0}", kind.key())).collect();
            println!("  p{} ({} col): {}", at + 1, page.columns, pieces.join(" | "));
        }
    }
}
