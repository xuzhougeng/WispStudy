//! A Markdown manuscript laid out in every layout (`typeset::LAYOUTS`), as a Word file and as a LaTeX project, to look at:
//!
//!     cargo run -p wisp_core --example typeset -- draft.md NEW_OUTPUT_DIR [refs.bib] [--numeric | --style style.csl]
//!
//! `NEW_OUTPUT_DIR/<layout>.docx` and `NEW_OUTPUT_DIR/<layout>/main.tex` with what belongs to it. The library is one of
//! its own under the output folder; the pictures are read from beside the draft.

use anyhow::{Context, Result};
use std::path::Path;
use wisp_core::cite::Style;
use wisp_core::{import, manuscript, store::Store, typeset};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let named = args.iter().position(|arg| arg == "--style").and_then(|at| args.get(at + 1));
    let plain: Vec<&String> = args.iter().filter(|arg| !arg.starts_with("--") && Some(*arg) != named).collect();
    let (draft, out) = (Path::new(plain.first().context("which draft?")?), Path::new(plain.get(1).context("a new folder to write to?")?));
    std::fs::create_dir(out)?;
    let mut store = Store::in_memory(&out.join("library"))?;
    if let Some(refs) = plain.get(2) { store.import_papers(import::parse_bibtex(&std::fs::read_to_string(refs)?))?; }
    let mut read = manuscript::from_markdown(&std::fs::read_to_string(draft)?, "draft.md");
    let pictures = manuscript::read_pictures(&read, draft.parent().unwrap_or(Path::new(".")), &|_| None);
    store.bring_pictures(&mut read, pictures)?;
    let made = store.import_manuscript(&read, "markdown", "draft.md", None)?;
    let style = match named {
        Some(path) => Style::Csl(std::sync::Arc::new(wisp_core::csl::parse(&std::fs::read_to_string(path)?, Path::new(path).parent().unwrap_or(Path::new(".")))?)),
        None if args.iter().any(|arg| arg == "--numeric") => Style::Numeric,
        None => Style::AuthorYear,
    };
    for (_, key, ..) in typeset::LAYOUTS {
        store.set_manuscript_layout(&made.id, key)?;
        let manuscript = store.manuscript(&made.id)?.context("gone")?;
        let (word, _) = store.manuscript_word(&manuscript, &[], false, "", style.clone())?;
        std::fs::write(out.join(format!("{key}.docx")), &word.bytes)?;
        let project = store.manuscript_latex(&manuscript, &style)?;
        let folder = out.join(key);
        std::fs::create_dir_all(folder.join("figures"))?;
        std::fs::write(folder.join("main.tex"), &project.tex)?;
        if !project.bib.is_empty() { std::fs::write(folder.join("references.bib"), &project.bib)? }
        for (path, bytes) in &project.pictures { std::fs::write(folder.join(path), bytes)? }
        println!("{key}: {} pictures, {} left out, {} unknown citations{}", project.pictures.len(), project.left_out.len(), project.unknown, if project.xelatex { ", XeLaTeX" } else { "" });
    }
    Ok(())
}
