//! 对照译文 as the phone reads it (`read_pdf_translation`): what the window translated of a PDF (`facing.rs` there,
//! `translation::passages`), each paragraph with the page and the box it stands in, so another reader can draw the
//! translation on the same page at the same place. Nothing is asked for here: a paragraph the window has not
//! translated is left out, and the count says how many there are.

use super::text;
use crate::libraries::LibraryInfo;
use crate::model::PaperFile;
use crate::store::Store;
use crate::{ai, pdftext, settings, translation};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

/// The PDF of a paper read: the one named, else the paper's main text.
fn pdf_of(store: &Store, paper: &str, file: &str) -> Result<PaperFile> {
    let files = store.paper_files(paper)?;
    let is_pdf = |f: &PaperFile| f.format.eq_ignore_ascii_case("pdf");
    if !file.is_empty() {
        let found = files.into_iter().find(|f| f.id == file).ok_or_else(|| anyhow!("这篇文献没有 {file} 这个附件。"))?;
        if !is_pdf(&found) { bail!("附件「{}」不是 PDF。", found.title) }
        return Ok(found);
    }
    files.into_iter().find(|f| f.kind == "fulltext" && is_pdf(f)).ok_or_else(|| anyhow!("这篇文献没有 PDF 全文。"))
}

/// The instructions a translation may have been kept under: the person's (read from the settings, as the window
/// keys them), then the default ones.
fn prompts() -> Vec<String> {
    let custom = settings::Settings::load(&settings::settings_file()).map(|s| s.translation_prompt).unwrap_or_default();
    let mut prompts = vec![ai::translation_prompt(&custom).to_string()];
    if prompts[0] != ai::TRANSLATION_PROMPT { prompts.push(ai::TRANSLATION_PROMPT.to_string()) }
    prompts
}

pub(super) fn read_pdf_translation(store: &Store, info: &LibraryInfo, args: &Value) -> Result<Value> {
    let paper = store.get_paper(text(args, "paperId")?)?;
    let file = pdf_of(store, &paper.id, text(args, "fileId")?.trim())?;
    let bytes = std::fs::read(store.file_path(&file)).map_err(|e| anyhow!("读不到这份 PDF：{e}"))?;
    let passages = pdftext::file_marks(bytes).map(|pages| translation::passages(&pages)).unwrap_or_default();
    // What the window shows of each: the person's own words, the terms in force, what was made before a term changed.
    let shown = store.shown_translations(&paper.id, &passages, &prompts())?;
    let rows: Vec<Value> = passages.iter().zip(shown).filter_map(|(passage, translated)| {
        let translated = translated?;
        let [left, top, right, bottom] = passage.rect;
        let size = translation::fit(&translated, right - left, bottom - top, passage.size);
        Some(json!({"page": passage.page, "rect": passage.rect, "size": size, "heading": passage.heading, "text": translated}))
    }).collect();
    Ok(json!({"library": info.id, "paperId": paper.id, "fileId": file.id, "paragraphs": passages.len(), "translated": rows.len(), "passages": rows}))
}
