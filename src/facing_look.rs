//! 对照译文 looked over and set right (`facing.rs` makes it): the list of paragraphs with something to look at,
//! a paragraph's own menu (重译这一段, 修改译文…), the dialog its translation is written by hand in, and the terms
//! of the paper read: the library's 术语表 and the paper's own, a word of the paper settled from where it is read.
//!
//! What the person settles here is theirs: a paragraph's words by hand stand whatever a model says later
//! (`Store::set_own_translation`), and a term is written into the library's table (`glossary_terms`), which 写作
//! uses too. The paper's own terms are a model's (`Workspace::settle_terms`): shown, taken out, or made the
//! person's by changing them.

use crate::app::{Cmd, MenuItem, Modal, Workspace};
use crate::facing::How;
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::glossary;

/// A term the paper holds, as the dialog lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct TermRow {
    /// The word as the paper has it, and how it is translated.
    pub word: String,
    pub said: String,
    /// The paper's own (a model's), not a row of the library's table.
    pub own: bool,
}

/// One line of a text, at most `most` characters.
fn brief(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most { line } else { format!("{}…", line.chars().take(most).collect::<String>()) }
}

impl Workspace {
    /// The paragraphs of a file's translation with something to look at, each a way to it.
    pub(crate) fn facing_remark_items(&self, file: &str) -> Vec<MenuItem> {
        let Some((lib, facing)) = self.lib.as_ref().zip(self.facing_of(file)) else { return vec![] };
        facing.remarked(&lib.translations).into_iter().map(|(at, remark)| {
            let page = facing.passages[at].page;
            MenuItem { label: tf!("第 {page} 页 · {}", "p. {page} · {}", brief(&remark, 46)).into(), checked: false, note: None, cmd: Cmd::FacingGo(file.to_string(), at) }
        }).collect()
    }

    /// What can be done with one translated paragraph.
    pub(crate) fn facing_piece_items(&self, file: &str, at: usize) -> Vec<MenuItem> {
        let Some((lib, facing)) = self.lib.as_ref().zip(self.facing_of(file)) else { return vec![] };
        let item = |label: &str, cmd: Cmd| MenuItem { label: label.to_string().into(), checked: false, note: None, cmd };
        let mut items = vec![item(t("重译这一段"), Cmd::FacingRedo(file.to_string(), at)), item(t("修改译文…"), Cmd::FacingEdit(file.to_string(), at))];
        if matches!(facing.said(at, &lib.translations), Some((_, How::Own))) { items.push(item(t("恢复模型的译文"), Cmd::FacingRestore(file.to_string(), at))) }
        items
    }

    /// The terms in force that the paper holds, the library's first as they stand in its table, then the paper's own.
    fn facing_term_rows(&self, file: &str) -> Vec<TermRow> {
        let Some((lib, facing)) = self.lib.as_ref().zip(self.facing_of(file)) else { return vec![] };
        let own = lib.store.paper_terms(&facing.paper).unwrap_or_default();
        let of_paper = |word: &str, said: &str| own.iter().any(|term| (term.zh == word && term.other == said) || (term.other == word && term.zh == said));
        let of_library = |word: &str, said: &str| lib.glossary.terms.iter().any(|term| (term.zh == word && term.other == said) || (term.other == word && term.zh == said));
        facing.pairs.iter().filter(|(word, _)| facing.passages.iter().any(|passage| glossary::occurs(&passage.text, word))).map(|(word, said)| TermRow { word: word.clone(), said: said.clone(), own: of_paper(word, said) && !of_library(word, said) }).collect()
    }

    pub(crate) fn run_facing_dialog(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Cmd::FacingEdit(file, at) => {
                let Some((source, said)) = self.lib.as_ref().zip(self.facing_of(&file)).and_then(|(lib, facing)| Some((facing.passages.get(at)?.text.clone(), facing.said(at, &lib.translations).map(|(text, _)| text.to_string()).unwrap_or_default()))) else { return };
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let words = self.modal_input("这一段的译文", &said, true, window, cx);
                words.read(cx).focus(window);
                self.modal = Some(Modal::FacingEdit { file, at, source, words });
            }
            Cmd::FacingTerms(file, word) => self.open_facing_terms(file, &word, cx),
            Cmd::FacingTermPick(picked, now) => {
                let Some(Modal::FacingTerms { word, said, .. }) = self.modal.as_ref() else { return };
                let (word, said) = (word.clone(), said.clone());
                word.update(cx, |input, cx| input.set_text(&picked, cx));
                said.update(cx, |input, cx| input.set_text(&now, cx));
                said.read(cx).focus(window);
                self.modal_error.clear();
            }
            Cmd::FacingTermRemove(picked) => {
                let Some(Modal::FacingTerms { file, .. }) = self.modal.as_ref() else { return };
                let file = file.clone();
                let Some((paper, language, to)) = self.facing_of(&file).and_then(|facing| Some((facing.paper.clone(), wisp_core::inplace::terms_language(facing.from(), facing.to())?.to_string(), facing.to()))) else { return };
                // The row of the paper's own whose side in the paper's language is this word.
                let Some(zh) = self.lib.as_ref().and_then(|lib| lib.store.paper_terms(&paper).ok()).and_then(|terms| terms.into_iter().find(|term| if to == "zh" { term.other == picked } else { term.zh == picked }).map(|term| term.zh)) else { return };
                if !self.glossary_write(cx, |store| store.remove_paper_term(&paper, &zh, &language)) { return }
                self.facing_terms_changed(&file, cx);
            }
            Cmd::FacingTermsAsk => {
                let Some(Modal::FacingTerms { file, .. }) = self.modal.as_ref() else { return };
                let file = file.clone();
                if self.lib.as_ref().is_some_and(|lib| lib.facing_run.as_ref().is_some_and(|run| run.batch.running()) || lib.facing_terms.is_some()) { return self.modal_error = t("译文还在翻译：等它完成或先停止，再提取术语。").into() }
                if !self.settle_terms(&file, false, cx) { return self.modal_error = t("这篇的原文和译文之间没有术语表可用：术语表是中文和另一种语言之间的。").into() }
                self.run(Cmd::CloseModal, window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// 术语 of a file's paper, with a word of the paper to settle already in its field. Asked by the viewer too (its
    /// selection bar), which has no window to hand: the field to type in is focused when the dialog is first drawn.
    pub(crate) fn open_facing_terms(&mut self, file: String, word: &str, cx: &mut Context<Self>) {
        if self.facing_of(&file).is_none() { return }
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let word = brief(word, 80);
        // A word the paper has a term for comes with how it is translated now, to be changed.
        let rows = self.facing_term_rows(&file);
        let now = rows.iter().find(|row| row.word.eq_ignore_ascii_case(&word)).map(|row| row.said.clone()).unwrap_or_default();
        let mut input = |placeholder: &'static str, text: &str| {
            let input = cx.new(|cx| crate::input::TextInput::new(placeholder, cx).with_text(text));
            let subscription = cx.subscribe(&input, |this, _, event: &crate::input::InputEvent, cx| if *event == crate::input::InputEvent::Submit { this.submit_facing_term(cx) });
            self.modal_subscriptions.push(subscription);
            input
        };
        let (word, said) = (input("原文里的词", &word), input("译作", &now));
        self.modal = Some(Modal::FacingTerms { file, word, said, rows, focus: true });
        cx.notify();
    }

    /// The field of 术语 to type in is focused, once after the dialog came or a term was saved: the word's where
    /// there is none yet, else how it is translated.
    pub(crate) fn focus_facing_terms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::FacingTerms { word, said, focus, .. }) = self.modal.as_mut() else { return };
        if !std::mem::take(focus) { return }
        if word.read(cx).text().trim().is_empty() { word.read(cx).focus(window) } else { said.read(cx).focus(window) }
    }

    /// After a term of the paper read was set, changed or taken out: the paragraphs that hold it have another key,
    /// and the dialog lists the terms as they stand.
    fn facing_terms_changed(&mut self, file: &str, cx: &mut Context<Self>) {
        self.rekey_facing();
        self.sync_facing(cx);
        let rows = self.facing_term_rows(file);
        if let Some(Modal::FacingTerms { rows: shown, .. }) = self.modal.as_mut() { *shown = rows }
        cx.notify();
    }

    /// 保存 in 修改译文: the words typed are the person's for this paragraph. None left, the model's stand again.
    pub(crate) fn submit_facing_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::FacingEdit { file, at, words, .. }) = self.modal.as_ref() else { return };
        let (file, at, words) = (file.clone(), *at, words.read(cx).text().trim().to_string());
        // The same words as the model's are no words of the person's own.
        let same = self.lib.as_ref().zip(self.facing_of(&file)).is_some_and(|(lib, facing)| matches!(facing.said(at, &lib.translations), Some((said, How::Fresh | How::Stale)) if said.trim() == words));
        if same || self.own_facing(&file, at, &words, cx) { self.run(Cmd::CloseModal, window, cx) }
    }

    /// 保存 in 术语: the word is translated this way from now on, as a row of the library's table. The dialog stays,
    /// for the next word.
    pub(crate) fn submit_facing_term(&mut self, cx: &mut Context<Self>) {
        self.modal_error.clear();
        let Some(Modal::FacingTerms { file, word, said, .. }) = self.modal.as_ref() else { return };
        let (file, word_input, said_input) = (file.clone(), word.clone(), said.clone());
        let (word, said) = (word_input.read(cx).text().trim().to_string(), said_input.read(cx).text().trim().to_string());
        if word.is_empty() || said.is_empty() { return self.modal_error = t("两格都要填：原文里的词，和它译作什么。").into() }
        let Some((paper, from, to)) = self.facing_of(&file).map(|facing| (facing.paper.clone(), facing.from(), facing.to())) else { return };
        let Some(language) = wisp_core::inplace::terms_language(from, to).map(str::to_string) else { return self.modal_error = t("术语表是中文和另一种语言之间的，这篇的原文和译文都不是中文，还用不上。").into() };
        // The row's Chinese side and its other one, whichever way the paper is read.
        let (zh, other) = if to == "zh" { (said.clone(), word.clone()) } else { (word.clone(), said.clone()) };
        // A word the library's table has already keeps its row; the paper's own term for it gives way.
        let row = self.lib.as_ref().and_then(|lib| lib.glossary.terms.iter().find(|term| term.language == language && if to == "zh" { term.other.eq_ignore_ascii_case(&other) } else { term.zh == zh }).map(|term| term.id));
        let had: Vec<String> = self.lib.as_ref().and_then(|lib| lib.store.paper_terms(&paper).ok()).unwrap_or_default().into_iter().filter(|term| term.language == language && if to == "zh" { term.other.eq_ignore_ascii_case(&other) } else { term.zh == zh }).map(|term| term.zh).collect();
        let written = self.glossary_write(cx, |store| {
            match row { Some(id) => store.set_term(id, &zh, &other)?, None => { store.add_term(&zh, &other, &language)?; } }
            for zh in &had { store.remove_paper_term(&paper, zh, &language)? }
            Ok(())
        });
        if !written { return }
        self.facing_terms_changed(&file, cx);
        word_input.update(cx, |input, cx| input.set_text("", cx));
        said_input.update(cx, |input, cx| input.set_text("", cx));
        if let Some(Modal::FacingTerms { focus, .. }) = self.modal.as_mut() { *focus = true }
        cx.notify();
    }

    /// 修改译文: the paragraph as the paper has it, and its translation to write.
    pub(crate) fn render_facing_edit(&self, source: &str, words: &Entity<crate::input::TextInput>, window: &Window, cx: &mut Context<Self>) -> Div {
        ui::dialog(560.)
            .child(ui::dialog_title(t("修改译文")))
            .child(
                div().id("modal-body").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(10.)).px(px(20.)).py(px(8.))
                    .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(self.selectable("facing-edit-source", source.to_string(), cx)))
                    .child(ui::field(words, window, cx))
                    .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("你改过的这一段以后不会被重译覆盖。想回到模型的译文，在这一段上点右键选「恢复模型的译文」。")))
                    .child(ui::error_line(&self.modal_error)),
            )
            .child(
                div().flex().flex_none().justify_end().gap(px(8.)).px(px(20.)).py(px(14.))
                    .child(ui::secondary_button("modal-cancel", t("取消")).on_click(self.on(Cmd::CloseModal, cx)))
                    .child(ui::primary_button("modal-ok", t("保存")).on_click(self.on(Cmd::SubmitModal, cx))),
            )
    }

    /// 术语: a word of the paper and how it is translated, to set; under it the terms the paper holds.
    pub(crate) fn render_facing_terms(&self, file: &str, word: &Entity<crate::input::TextInput>, said: &Entity<crate::input::TextInput>, rows: &[TermRow], window: &Window, cx: &mut Context<Self>) -> Div {
        // How many paragraphs wait to be made again by the terms as they stand now.
        let stale = self.lib.as_ref().zip(self.facing_of(file)).map_or(0, |(lib, facing)| facing.stale(&lib.translations));
        let asked = self.lib.as_ref().zip(self.facing_of(file)).is_some_and(|(lib, facing)| lib.store.paper_terms_read(&facing.paper).unwrap_or(false));
        let list = rows.iter().enumerate().map(|(n, row)| {
            div().id(("facing-term", n)).group("facing-term").flex().items_center().gap(px(8.)).h(text_px(30.)).px(px(8.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .on_click(self.on(Cmd::FacingTermPick(row.word.clone(), row.said.clone()), cx))
                .child(div().flex_1().min_w_0().child(ui::one_line(&format!("{} → {}", row.word, row.said))))
                .when(row.own, |d| {
                    d.child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(crate::i18n::tc("facing.own_term", "本文")))
                        // Shown on the row the pointer is on, as the rows of 写作's 术语 have theirs.
                        .child(div().flex_none().invisible().group_hover("facing-term", |s| s.visible()).child(ui::ghost_button(("facing-term-remove", n), Some("x"), None).h(text_px(22.)).min_w(px(22.)).tooltip(ui::tip(t("去掉这个术语"))).on_click(self.on(Cmd::FacingTermRemove(row.word.clone()), cx))))
                })
        }).collect::<Vec<_>>();
        ui::dialog(520.)
            .child(
                div().flex().flex_none().items_center()
                    .child(div().flex_1().min_w_0().child(ui::dialog_title(t("这篇的术语"))))
                    .when(!asked, |d| d.child(div().flex_none().pr(px(16.)).child(ui::ghost_button("facing-terms-ask", Some("sparkle"), None).h(text_px(26.)).min_w(px(26.)).tooltip(ui::tip(t("提取术语：让模型读一遍这篇文献，定下术语的译法"))).on_click(self.on(Cmd::FacingTermsAsk, cx))))),
            )
            .child(
                div().id("modal-body").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(10.)).px(px(20.)).py(px(8.))
                    .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(ui::field(word, window, cx))).child(div().flex_none().text_color(Theme::text_tertiary()).child("→")).child(div().flex_1().min_w_0().child(ui::field(said, window, cx))))
                    .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("定下的译法，用到这个词的每一段都照着译；它记在文献库的术语表里，写作时也用。标着「本文」的是模型为这一篇提取的，点一条可以改。")))
                    .child(ui::error_line(&self.modal_error))
                    .when(stale > 0, |d| d.child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::warning()).child(tf!("有 {stale} 段是按原来的术语译的。关掉这里，点译文旁的「重译 {stale} 段」只重译它们。", "{stale} paragraphs were translated by the earlier terms. Close this and use “Redo {stale} paragraphs” beside the translation to make only those again."))))
                    .when(!rows.is_empty(), |d| d.child(div().flex().flex_col().children(list)))
                    .when(rows.is_empty(), |d| d.child(div().text_size(text_px(12.)).text_color(Theme::text_placeholder()).child(t("这篇文献还没有定下译法的术语。")))),
            )
            .child(
                div().flex().flex_none().justify_end().gap(px(8.)).px(px(20.)).py(px(14.))
                    .child(ui::secondary_button("modal-cancel", crate::i18n::tc("dialog.close", "关闭")).on_click(self.on(Cmd::CloseModal, cx)))
                    .child(ui::primary_button("modal-ok", t("保存")).on_click(self.on(Cmd::SubmitModal, cx))),
            )
    }
}
