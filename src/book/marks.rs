//! Words highlighted or underlined in a text read here, and what is noted on them: the bar over the selection makes one,
//! a click on it opens its card (its colours, its note, 删除). They are the marks a PDF has (`wisp_core::annotation`), so
//! 笔记, the search and the assistant find them the same, but stand by their words (`annotation::Place`), not on a page.

use super::{Do, KEY, Reading};
use crate::app::{Cmd, Library, Workspace};
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use wisp_core::annotation::{Annotation, COLORS, Kind, Place};

/// The card of a mark, open by its words.
pub(super) struct Card {
    id: String,
    /// Its note is being written.
    writing: bool,
    /// The text the mark stands in as it was last laid out, by the key it is drawn under.
    key: SharedString,
    layout: Rc<RefCell<TextLayout>>,
    at: Range<usize>,
}

const CARD_W: f32 = 300.;

/// The key a text of the book is drawn under.
pub(super) fn key(piece: usize, cell: usize) -> SharedString {
    format!("{KEY}{piece}-{cell}").into()
}

/// The piece and the cell a key names.
pub(super) fn of_key(key: &str) -> Option<(usize, usize)> {
    let (piece, cell) = key.strip_prefix(KEY)?.split_once('-')?;
    Some((piece.parse().ok()?, cell.parse().ok()?))
}

impl Reading {
    /// The marks of the file as they now are, and where each stands in the book.
    pub(super) fn marks_now(&mut self, marks: Vec<Annotation>) {
        self.stood = match self.book() {
            Some(book) => marks.iter().map(|mark| book.marked(mark.place.as_ref(), mark.page.saturating_sub(1), &mark.quote)).collect(),
            None => vec![],
        };
        self.marks = marks;
        if self.card.as_ref().is_some_and(|card| !self.marks.iter().any(|mark| mark.id == card.id)) { self.card = None }
    }

    /// The marks in one text of the book, the shorter ones last: a mark within another is the one drawn and clicked.
    pub(super) fn marks_in(&self, piece: usize, cell: usize) -> Vec<(&Annotation, Range<usize>)> {
        let mut out: Vec<_> = self.marks.iter().zip(&self.stood).filter_map(|(mark, place)| place.as_ref().filter(|place| (place.piece, place.cell) == (piece, cell)).map(|place| (mark, place.start..place.end))).collect();
        out.sort_by_key(|(_, range)| std::cmp::Reverse(range.len()));
        out
    }

    /// Bring a mark into view, lit as a cited sentence is.
    pub(super) fn seek_mark(&mut self, id: &str) {
        if self.book().is_none() { self.wanted_mark = Some(id.to_string()); return }
        let Some(n) = self.marks.iter().position(|mark| mark.id == id) else { return };
        match self.stood.get(n).cloned().flatten() {
            Some(place) => {
                self.cited = vec![(place.piece, place.cell, place.start..place.end)];
                self.go(place.piece.saturating_sub(1));
            }
            None => { let (page, quote) = (self.marks[n].page, self.marks[n].quote.clone()); self.seek(page, &quote) }
        }
    }
}

impl Library {
    /// The marks of a file were written: the book shows them, when it is the file on show.
    pub(crate) fn book_marked(&mut self, file: &str, marks: &[Annotation]) {
        if let Some(book) = self.book.as_mut().filter(|book| book.file == file) { book.marks_now(marks.to_vec()) }
    }

    /// The book's card notes the layout of the text it stands by, each time that text is drawn (`select.rs`).
    pub(crate) fn book_laid(&self, key: &SharedString, layout: &TextLayout) {
        if let Some(card) = self.book.as_ref().and_then(|book| book.card.as_ref()).filter(|card| card.key == *key) { card.layout.replace(layout.clone()); }
    }
}

impl Workspace {
    /// The words selected are marked; with `note`, the card opens to write on them.
    pub(super) fn mark_book(&mut self, kind: Kind, note: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((lib, picked)) = self.lib.as_ref().zip(self.picked.as_ref()) else { return };
        let (Some(quote), Some((piece, cell))) = (lib.book_quote(picked), of_key(&picked.key)) else { return };
        // The blanks a drag took along at either end are no part of what is marked.
        let start = picked.range().start + picked.chosen().len() - picked.chosen().trim_start().len();
        let place = Place { piece, cell, start, end: start + quote.text.len() };
        let mut made = None;
        self.change_pdf_annotation(&quote.file_id, |store| { made = Some(store.add_text_mark(&quote.paper_id, &quote.file_id, quote.page, kind, &quote.text, &place)?.id); Ok(()) }, cx);
        let Some(id) = made else { return };
        self.picked = None;
        if note { self.open_mark(&id, true, window, cx) }
        cx.notify();
    }

    pub(super) fn open_mark(&mut self, id: &str, writing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(book) = self.lib.as_mut().and_then(|lib| lib.book.as_mut()) else { return };
        let Some((mark, place)) = book.marks.iter().zip(&book.stood).find(|(mark, _)| mark.id == id).and_then(|(mark, place)| Some((mark, place.clone()?))) else { return };
        // Its layout is known already when the card was open; else once the text is drawn again, in this frame.
        let layout = book.card.take().filter(|card| card.id == id).map(|card| card.layout).unwrap_or_default();
        book.note.update(cx, |input, cx| input.set_text(&mark.note, cx));
        if writing { book.note.read(cx).focus(window) }
        book.card = Some(Card { id: id.to_string(), writing, key: key(place.piece, place.cell), layout, at: place.start..place.end });
        cx.notify();
    }

    /// What is written on the card is the mark's note.
    pub(super) fn save_book_note(&mut self, cx: &mut Context<Self>) {
        let Some(book) = self.lib.as_mut().and_then(|lib| lib.book.as_mut()) else { return };
        let Some(card) = book.card.as_mut().filter(|card| card.writing) else { return };
        card.writing = false;
        let (file, id, note) = (book.file.clone(), card.id.clone(), book.note.read(cx).text().trim().to_string());
        if book.marks.iter().any(|mark| mark.id == id && mark.note != note) { self.change_pdf_annotation(&file, |store| store.update_pdf_annotation_note(&file, &id, &note), cx) }
        cx.notify();
    }

    /// The card is put away, and what was being written on it kept. Whether one was open.
    pub(crate) fn close_book_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.save_book_note(cx);
        let Some(book) = self.lib.as_mut().and_then(|lib| lib.book.as_mut()) else { return false };
        if book.note.read(cx).focus_handle(cx).is_focused(window) { window.focus(&self.focus) }
        let open = book.card.take().is_some();
        if open { cx.notify() }
        open
    }

    /// 取消 while a note is written: the card says what it said, and one opened to write the first note goes.
    pub(super) fn leave_book_note(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(book) = self.lib.as_mut().and_then(|lib| lib.book.as_mut()) else { return };
        let bare = book.card.as_ref().is_some_and(|card| book.marks.iter().any(|mark| mark.id == card.id && mark.note.is_empty()));
        if bare { book.card = None } else if let Some(card) = &mut book.card { card.writing = false }
        if let Some(window) = window { window.focus(&self.focus) }
        cx.notify();
    }

    pub(super) fn recolor_book_mark(&mut self, color: &'static str, cx: &mut Context<Self>) {
        let Some((file, id)) = self.book_card() else { return };
        self.change_pdf_annotation(&file, |store| store.recolor_pdf_annotation(&file, &id, color), cx)
    }

    pub(super) fn remove_book_mark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((file, id)) = self.book_card() else { return };
        self.change_pdf_annotation(&file, |store| store.remove_pdf_annotation(&file, &id), cx);
        window.focus(&self.focus);
    }

    /// The file and the mark of the card open.
    fn book_card(&self) -> Option<(String, String)> {
        let book = self.lib.as_ref()?.book.as_ref()?;
        Some((book.file.clone(), book.card.as_ref()?.id.clone()))
    }

    /// ⌘Z (`back`) or ⇧⌘Z with a book on show: the last change of its marks is taken back, or done again, as in a PDF
    /// (`step_marks`). False when no book is on show.
    pub(crate) fn step_book_marks(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        if self.settings_view.is_some() || self.modal.is_some() { return false }
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.book_shown()) else { return false };
        let Some(file) = lib.book.as_ref().map(|book| book.file.clone()) else { return false };
        let mut history = lib.mark_history.remove(&file).unwrap_or_default();
        let stepped = lib.store.step_pdf_marks(&file, &mut history, back).and_then(|change| Ok((change, lib.store.pdf_annotations("", &file)?)));
        lib.mark_history.insert(file.clone(), history);
        match stepped {
            Ok((None, _)) => self.say(if back { t("没有可以撤销的标注改动") } else { t("没有可以重做的标注改动") }, cx),
            Ok((Some(_), marks)) => {
                lib.book_marked(&file, &marks);
                if let Err(error) = lib.notebook_read() { self.fail(format!("{error:#}"), cx) }
                self.say(if back { t("已撤销标注改动") } else { t("已重做标注改动") }, cx);
            }
            Err(error) => self.fail(format!("{error:#}"), cx),
        }
        cx.notify();
        true
    }

    /// The card of the mark clicked, by its words and scrolled with them.
    pub(super) fn render_book_card(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let book = self.lib.as_ref()?.book.as_ref()?;
        let card = book.card.as_ref()?;
        let mark = book.marks.iter().find(|mark| mark.id == card.id)?;
        let button = |id: &'static str, label: &'static str| ui::ghost_button(id, None, Some(label.into())).h(text_px(24.)).text_size(text_px(12.));
        let rule = || div().flex_none().w(px(1.)).h(px(16.)).mx(px(4.)).bg(Theme::line());
        let highlight = mark.kind == Kind::Highlight;
        let swatches = highlight.then(|| COLORS.iter().zip(crate::pdf::COLOR_NAMES).map(|(&color, name)| {
            div().id(SharedString::from(format!("book-mark-{color}"))).flex().flex_none().items_center().justify_center().size(px(24.)).rounded_full().cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .when(mark.color == color, |d| d.border_2().border_color(Theme::text_secondary()))
                .child(div().size(px(13.)).rounded_full().bg(Theme::highlight_swatch(color))).tooltip(ui::tip(t(name))).on_click(self.on(Cmd::Book(Do::Recolor(color)), cx))
        }).collect::<Vec<_>>());
        let wide = card.writing || !mark.note.is_empty();
        let tools = div().flex().items_center().gap(px(1.)).children(swatches.into_iter().flatten()).when(highlight, |d| d.child(rule()))
            .when(wide, |d| d.child(div().flex_1()))
            .when(!card.writing, |d| d.child(button("book-mark-note", if mark.note.is_empty() { t("写批注") } else { t("编辑") }).on_click(self.on(Cmd::Book(Do::Open(mark.id.clone(), true)), cx))))
            .child(button("book-mark-remove", t("删除")).text_color(Theme::danger()).on_click(self.on(Cmd::Book(Do::Unmark), cx)));
        let body = if card.writing {
            Some(div().flex().flex_col().gap(px(6.)).px(px(5.)).pb(px(4.)).child(ui::field(&book.note, window, cx))
                .child(div().flex().items_center().gap(px(4.)).child(button("book-note-save", t("保存")).text_color(Theme::accent()).on_click(self.on(Cmd::Book(Do::SaveNote), cx))).child(button("book-note-cancel", t("取消")).on_click(self.on(Cmd::Book(Do::LeaveNote), cx)))))
        } else {
            (!mark.note.is_empty()).then(|| div().px(px(8.)).pb(px(6.)).child(div().id("book-note").max_h(px(220.)).overflow_y_scroll().text_size(text_px(13.)).line_height(theme::body_line(20.)).child(wisp_core::math::worded(&mark.note).into_owned())))
        };
        let popover = div().id("book-mark-card").flex().flex_col().gap(px(4.)).p(px(3.)).when(wide, |d| d.w(px(CARD_W))).rounded(px(8.)).bg(Theme::bg_body()).border_1().border_color(Theme::line_strong()).shadow(theme::shadow_card()).text_size(text_px(12.)).occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, window, cx| { this.close_book_card(window, cx); }))
            .child(tools).children(body);
        let (layout, at) = (card.layout.clone(), card.at.clone());
        let piece = of_key(&card.key)?.0;
        Some(super::by_words(book.list.clone(), piece, move || crate::select::spot_of(&layout.borrow(), &at), popover.into_any_element()))
    }

    /// The notes written on the words of a piece, as signs in the margin beside it: a click opens the note.
    pub(super) fn book_margin(&self, book: &Reading, piece: usize, cx: &mut Context<Self>) -> Option<Div> {
        let noted: Vec<_> = book.marks.iter().zip(&book.stood).filter(|(mark, place)| !mark.note.is_empty() && place.as_ref().is_some_and(|place| place.piece == piece)).collect();
        if noted.is_empty() { return None }
        Some(div().absolute().top(px(4.)).right(px(-24.)).flex().flex_col().gap(px(2.)).children(noted.into_iter().map(|(mark, _)| {
            div().id(SharedString::from(format!("book-noted-{}", mark.id))).p(px(2.)).rounded(px(4.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).child(ui::icon("message-square", 13., Theme::text_tertiary()))
                .tooltip(ui::tip(ui::one_line(&mark.note).to_string())).on_click(self.on(Cmd::Book(Do::Open(mark.id.clone(), false)), cx))
        })))
    }
}
