//! 对照译文 kept as a PDF (保存译文 › PDF, `Cmd::SaveFacingPdf`): the pages as they are with each translated paragraph in
//! the original's place, or beside the original on pages twice as wide. What is written is what the library has kept;
//! nothing is asked of a model (`wisp_core::inplace::kept_pdf`).

use crate::app::{Cmd, Pick, Workspace};
use crate::i18n::t;
use crate::ui;
use gpui::Context;
use std::path::PathBuf;
use wisp_core::inplace::kept_pdf;
use wisp_net::inplace::Grounds;

impl Workspace {
    /// The translation of a file on show (the paper's, or one kept beside it) written as a PDF where the person picks, or
    /// at `to` (a scripted run). Paragraphs without a translation, and those the page has no place for, keep their own
    /// words, and it is said how many.
    pub(crate) fn save_facing_pdf(&mut self, file: &str, both: bool, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(facing) = lib.facing_text.iter().chain(lib.pins.iter().filter_map(|pin| pin.facing.as_ref())).find(|facing| facing.file == file) else { return };
        let Some(resource) = lib.files.iter().find(|f| f.id == file) else { return };
        let Some(paper) = lib.paper(&resource.paper_id) else { return };
        let passages = facing.passages.clone();
        // What each paragraph shows (`Facing::said`): the person's own words for it before a model's.
        let said: Vec<Option<String>> = (0..passages.len()).map(|at| facing.said(at, &lib.translations).map(|(text, _)| text.to_string())).collect();
        if said.iter().all(Option::is_none) { return self.say(t("这篇还没有译好的段落，没有可保存的译文。"), cx) }
        let source = lib.store.file_path(resource);
        let stem = wisp_core::archive::file_stem(&paper.title.chars().take(80).collect::<String>(), "paper");
        let name = if both { tf!("{stem}（双语）.pdf", "{stem} (bilingual).pdf") } else { tf!("{stem}（译文）.pdf", "{stem} (translation).pdf") };
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = to.is_none().then(|| self.pick_new_path(Pick::Translation, &directory, &name, cx));
        cx.spawn(async move |this, cx| {
            let mut path = match (picked, to) {
                (Some(picked), _) => match picked.await { Ok(Ok(Some(path))) => path, _ => return },
                (None, Some(to)) => to,
                (None, None) => return,
            };
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
                let mut named = path.into_os_string();
                named.push(".pdf");
                path = PathBuf::from(named);
            }
            // A long paper takes a few seconds.
            this.update(cx, |this, cx| this.say(t("正在写译文的 PDF…"), cx)).ok();
            let target = path.clone();
            let made = cx.background_executor().spawn(async move {
                // The library's own file is what the translation is of: it is not written over.
                if wisp_core::pdfpages::is_source(&target, std::slice::from_ref(&source)) { return Err(t("这是文献库里的原文件，译文请存到别处。").to_string()) }
                let data = std::fs::read(&source).map_err(|err| tf!("无法读取 {}：{err}", "Cannot read {}: {err}", source.display()))?;
                let grounds = Grounds::new(data.clone());
                let made = kept_pdf(data, &passages, &|at| said[at].as_deref(), both, &|page, rect| grounds.at(page, rect)).map_err(|err| t(&format!("{err:#}")).to_string())?;
                wisp_core::pdfpages::write(&target, &made.written.bytes).map_err(|err| t(&format!("{err:#}")).to_string())?;
                Ok((made.left, made.unplaced.len(), made.written.covered))
            }).await;
            this.update(cx, |this, cx| match made {
                Ok((left, unplaced, covered)) => {
                    let mut notes = vec![];
                    if left > 0 { notes.push(tf!("{left} 段还没有译，保留了原文", "{left} untranslated paragraphs kept as they are")) }
                    if unplaced > 0 { notes.push(tf!("{unplaced} 段是表格、图中标注或在页面上对不上位置，保留了原文", "{unplaced} paragraphs that are tables, labels in figures or without a matching place on the page kept as they are")) }
                    if covered > 0 { notes.push(tf!("{covered} 页的原文取不出来，是盖住后写上译文的", "on {covered} pages the original could not be taken out and is covered instead")) }
                    let notes = notes.join(t("；"));
                    let told = if notes.is_empty() { tf!("已保存到 {}", "Saved to {}", path.display()) } else { tf!("已保存到 {}（{notes}）", "Saved to {} ({notes})", path.display()) };
                    this.say_with(told, ui::reveal_label(), Cmd::RevealPath(path), cx)
                }
                Err(err) => this.fail(tf!("没有保存：{err}", "Not saved: {err}"), cx),
            })
            .ok();
        })
        .detach();
    }
}
