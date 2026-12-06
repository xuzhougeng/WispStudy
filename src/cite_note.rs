//! What became of the citations of a file a manuscript was just made of, said over the manuscript until the person
//! puts it away. The line that says an import is done is gone in seconds, and what it would have to say here
//! changes the library and the text: the fields of EndNote, Zotero or Mendeley became the manuscript's own
//! citations and their works papers of the library (`manuscript::WordCites`), or the file cites by words typed by
//! hand, which stay words an export leaves alone (`manuscript::TypedCites`). For those the note asks: the
//! assistant makes them the manuscript's citations (`ai::LINK_CITES`), each change agreed to as any of its
//! changes to a manuscript is.
//!
//! The note is the window's and lasts as long as the library is open: a manuscript opened again later says
//! nothing, and the command is still there to be typed.

use crate::app::{Cmd, Talk, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::manuscript::{Draft, TypedCites};

/// The fields of a reference manager that became the manuscript's citations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Taken {
    /// `EndNote`, `Zotero` or `Mendeley`.
    pub manager: String,
    pub cites: usize,
    /// The papers they name, and how many of those came into the library with the file.
    pub papers: usize,
    pub new: usize,
    /// The fields that stay as the file has them.
    pub left: usize,
}

/// What a manuscript's file did with its citations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CiteNote {
    pub taken: Option<Taken>,
    pub typed: Option<TypedCites>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// Put the note of the manuscript on show away.
    Close,
    /// Have the assistant make the typed citations the manuscript's own.
    Link,
}

impl CiteNote {
    /// The note of a draft about to be a manuscript; `new` of the papers its fields name are not in the library yet.
    /// None for a file that cites nothing a note is about.
    pub fn of(draft: &Draft, new: usize) -> Option<CiteNote> {
        let taken = draft.cites.as_ref().map(|cites| Taken { manager: cites.manager.clone(), cites: cites.cites.len(), papers: cites.works.len(), new, left: cites.left });
        (taken.is_some() || draft.typed.is_some()).then_some(CiteNote { taken, typed: draft.typed })
    }

    /// What it says, in one paragraph.
    pub fn said(&self) -> String {
        let mut said = String::new();
        if let Some(taken) = &self.taken {
            said.push_str(&tf!("文件里的 {} 处 {} 引用已经换成稿件的引用，关联到文献库的 {} 篇文献", "{} {} citations of the file are the manuscript's own now, tied to {} papers of the library", taken.cites, taken.manager, taken.papers));
            if taken.new > 0 { said.push_str(&tf!("（其中 {} 篇随文件新收进了文献库）", " ({} of them came into the library with the file)", taken.new)) }
            if taken.left > 0 { said.push_str(&tf!("；另有 {} 处留着文件里的写法（在表格、脚注里，或带页码、前缀）", "; {} more stay as the file wrote them (in tables or notes, or with a page or a prefix)", taken.left)) }
            said.push_str(&tf!("。导出时它们按所选的引用格式重排，文件原来的参考文献表由新排出的代替。", ". An export writes them in the citation style chosen, and the list it writes stands in place of the file's own."));
        }
        if let Some(typed) = &self.typed {
            if typed.citations() == 0 {
                said.push_str(&tf!("这份稿件带着 {} 条参考文献的列表，正文里没有认出引用。列表是普通文字，导出时不会按引用格式重排。", "This manuscript came with a reference list of {} entries, and no citation was recognised in its text. The list is plain words: an export does not restyle it.", typed.entries));
            } else {
                let kinds: Vec<&str> = [(typed.bracketed, t("方括号编号")), (typed.raised, t("上标编号")), (typed.named, t("作者-年份"))].into_iter().filter(|(count, _)| *count > 0).map(|(_, kind)| kind).collect();
                said.push_str(&tf!("这份稿件里有 {} 处像是手打的引用（{}）和 {} 条参考文献。它们是普通文字，不是文献库的引用，导出时不会按引用格式重排。", "This manuscript has {} citations that look typed by hand ({}) and a reference list of {} entries. They are plain words, not citations of the library: an export does not restyle them.", typed.citations(), kinds.join(if crate::i18n::is_english() { ", " } else { "、" }), typed.entries));
            }
        }
        said
    }
}

impl Workspace {
    pub(crate) fn run_cite_note(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let manuscript = lib.writing.manuscript.clone();
        // Answered either way, it is not said again.
        if lib.writing.cite_notes.remove(&manuscript).is_none() { return }
        if what == Do::Link {
            // The assistant writes, on this manuscript, and is asked as the command asks.
            self.run_agent(crate::write_agent::Do::Mode(true), window, cx);
            self.agent_attend(cx);
            if let Some(lib) = self.lib.as_ref() { lib.write_chat.input.update(cx, |input, cx| input.set_text(&format!("/{}", wisp_core::ai::LINK_CITES), cx)) }
            self.ask(Talk::Write, cx);
        }
        cx.notify();
    }

    /// The note over the manuscript on show, `width` wide: what its file's citations became, a button for the
    /// typed ones, and one to put it away.
    pub(crate) fn render_cite_note(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
        let lib = self.lib.as_ref()?;
        let note = lib.writing.cite_notes.get(&lib.writing.manuscript)?;
        // The conversation of a file handed in to be read has no one writing it: nothing is offered there.
        let asks = note.typed.is_some() && !lib.info.draft;
        // The words in a width of their own, in pixels: what is beside them is not theirs to wrap under.
        let words = (width - 22. - if asks { 104. } else { 0. } - 34.).max(160.);
        Some(
            div()
                .flex()
                .flex_none()
                .items_start()
                .gap(px(8.))
                .mx(px(16.))
                .mt(px(10.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(10.))
                .border_1()
                .border_color(Theme::line())
                .bg(Theme::bg_body())
                .child(div().w(px(words)).text_size(text_px(12.)).line_height(crate::theme::body_line(19.)).text_color(Theme::text_secondary()).child(note.said()))
                .child(div().flex_1())
                .when(asks, |d| d.child(ui::primary_button("cite-note-link", t("让助手替换")).flex_none().h(text_px(22.)).px(px(9.)).text_size(text_px(12.)).tooltip(ui::tip(t("让助手把这些引用换成文献库的引用：改稿件之前会先问你"))).on_click(self.on(Cmd::CiteNote(Do::Link), cx))))
                .child(ui::ghost_button("cite-note-close", Some("x"), None).flex_none().size(px(22.)).min_w(px(22.)).tooltip(ui::tip(t("知道了"))).on_click(self.on(Cmd::CiteNote(Do::Close), cx))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{CiteNote, Taken};
    use wisp_core::manuscript::{Draft, TypedCites};

    #[test]
    fn a_note_says_what_became_of_the_citations() {
        // A file that cites nothing says nothing.
        assert_eq!(CiteNote::of(&Draft::default(), 0), None);
        let typed = |typed: TypedCites| CiteNote::of(&Draft { typed: Some(typed), ..Default::default() }, 0).unwrap().said();
        let said = typed(TypedCites { bracketed: 12, raised: 30, named: 0, entries: 63 });
        assert!(said.contains("42 处像是手打的引用（方括号编号、上标编号）和 63 条参考文献"), "{said}");
        assert!(typed(TypedCites { entries: 63, ..Default::default() }).contains("63 条参考文献的列表，正文里没有认出引用"));
        let taken = CiteNote { taken: Some(Taken { manager: "EndNote".into(), cites: 46, papers: 38, new: 12, left: 3 }), typed: None }.said();
        assert_eq!(taken, "文件里的 46 处 EndNote 引用已经换成稿件的引用，关联到文献库的 38 篇文献（其中 12 篇随文件新收进了文献库）；另有 3 处留着文件里的写法（在表格、脚注里，或带页码、前缀）。导出时它们按所选的引用格式重排，文件原来的参考文献表由新排出的代替。");
    }
}
