//! Exercise a DOCX in a disposable library, optionally after importing an older draft.
//! cargo run -p wisp_core --example endnote_roundtrip -- input.docx NEW_OUTPUT_DIR [prior.docx]
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};
use wisp_core::{cite::Style, docx, endnote, manuscript, store::Store};

fn import(store: &mut Store, path: &Path) -> Result<manuscript::Manuscript> {
    let bytes = fs::read(path)?;
    let read = docx::read(&bytes)?;
    let mut draft = manuscript::from_word_file(&bytes, &read, "input.docx", None);
    let cites = draft.cites.as_ref().context("No editable citations")?;
    let health = &draft.endnote_health;
    println!("groups={} works={} new={} comments={} tracked={} risky_ids={} deleted={} lf={} issues={:?}",
        cites.cites.len(), cites.works.len(), store.word_cites_new(cites), draft.comments.len(),
        draft.tracked, health.large_numbers.len(), health.deleted, health.short_read_risk, health.issues);
    let pictures = manuscript::read_word_pictures(&bytes, &read, &draft, &|_| None);
    store.bring_pictures(&mut draft, pictures)?;
    let doc = store.import_manuscript(&draft, "docx", "input.docx", Some(&bytes))?;
    if draft.tracked { store.track_from_word(&doc, &bytes, "input.docx")?; }
    Ok(doc)
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let input = args.next().context("input.docx required")?;
    let output = args.next().context("new output directory required")?;
    let root = Path::new(&output);
    fs::create_dir(root)?;
    let mut store = Store::in_memory(&root.join("scratch"))?;
    if let Some(prior) = args.next() { import(&mut store, Path::new(&prior))?; }
    let doc = import(&mut store, Path::new(&input))?;
    let section = doc.sections.last().context("No section to edit")?;
    store.save_section_body(&section.id, &format!("{}\n\nRound trip test.", section.body))?;
    let doc = store.manuscript(&doc.id)?.context("Missing edited manuscript")?;
    let comments = store.comments(&doc.id)?;
    let (word, from_file) = store.manuscript_word_for_endnote(&doc, &comments, "Test", Style::Numeric)?;
    ensure!(from_file && word.left_out.is_empty(), "Missing source or pictures");
    println!("fields={} records={} warnings={:?}", word.fields, word.endnote_records.len(), word.endnote_warnings);
    let path = root.join("export.docx");
    fs::write(&path, &word.bytes)?;
    ensure!(fs::read(&path)? == word.bytes, "Word file changed on disk");
    endnote::library(&root.join("export.enl"), &word.endnote_records)?;
    ensure!(word.endnote_warnings.is_empty(), "Review warnings above");
    Ok(())
}
