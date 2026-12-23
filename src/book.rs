//! An EPUB read in the window (`wisp_core::epub`), or a Word, Markdown, web page or text file read into the same pieces
//! (`wisp_core::flowing`), where a paper's PDF would be: on the paper's tab, or beside its conversation. A book flows: it is set in the interface's own letters at the reading width (设置 › 外观), so ⌘+ and
//! ⌘- are the size of its text as of all other text. The pages the bar counts are the stretches the full text is kept
//! by, the same a citation names.
//!
//! There is one book open, the paper's on show (`Library::book`), put away with its paper as the PDF viewer is
//! (`Library::close_pdf`). It is a `list` of the book's pieces: only those in view are built.

mod marks;

use crate::app::{Cmd, Library, Tab, Talk, Workspace};
use crate::carry::Held;
use crate::chat_state::{ChatQuote, MAX_QUOTES};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::menus::MenuKind;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use wisp_core::annotation::{self, Annotation};
use wisp_core::epub::{Book, Kind, Piece};
use wisp_core::flowing;
use wisp_core::markdown::Rich;
use wisp_core::model::{FULLTEXTS, Paper, PaperFile};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The table of contents, out or away.
    Contents,
    /// To a piece of the book: a line of the contents, a link among its words.
    Go(usize),
    /// Back to where it was read before the last `Go`.
    Back,
    Find(bool),
    /// To the next place found, or the one before.
    Step(bool),
    /// What is selected goes with the next question.
    Quote,
    /// What is selected is highlighted or underlined; with the note's card open to write on it (`book/marks.rs`).
    Mark(annotation::Kind, bool),
    /// The card of a mark, by its id, open to write its note or only to read it.
    Open(String, bool),
    /// Of the mark whose card is open: another colour, its note kept as written or left as it was, the mark gone.
    Recolor(&'static str),
    SaveNote,
    LeaveNote,
    Unmark,
}

/// Where words stand: the piece, which cell of it (0 but in a table), and the bytes.
type Hit = (usize, usize, Range<usize>);

/// What a book opened gave: the book, the size of each picture in it, and the pictures that cannot be drawn.
struct Opened {
    book: Arc<Book>,
    sizes: HashMap<String, (f32, f32)>,
    missing: HashSet<String>,
}

/// A book on show.
pub struct Reading {
    pub file: String,
    paper: String,
    /// None while it is read from its file.
    opened: Option<Result<Opened, String>>,
    list: ListState,
    contents: bool,
    /// The contents stand beside the text, as it was last drawn; else over it.
    beside: bool,
    contents_scroll: UniformListScrollHandle,
    pub(crate) find: Entity<TextInput>,
    finding: bool,
    hits: Vec<Hit>,
    at: usize,
    /// The sentence a citation led to.
    cited: Vec<Hit>,
    /// A page and a sentence asked for before the book was read.
    wanted: Option<(usize, String)>,
    back: Option<ListOffset>,
    /// The file's marks, and where each stands in the book (`marks_now`).
    marks: Vec<Annotation>,
    stood: Vec<Option<annotation::Place>>,
    card: Option<marks::Card>,
    note: Entity<TextInput>,
    /// A mark to be shown once the book is read.
    wanted_mark: Option<String>,
    _typed: [Subscription; 2],
}

impl Reading {
    fn book(&self) -> Option<&Arc<Book>> {
        self.opened.as_ref()?.as_ref().ok().map(|opened| &opened.book)
    }

    /// The page read at, from 1, and how many there are.
    pub fn pages(&self) -> Option<(usize, usize)> {
        let book = self.book()?;
        Some((book.page_of(self.list.logical_scroll_top().item_ix) + 1, book.pages.len()))
    }

    /// Where it is read, as the library keeps the place of a file: the page from 0, and how far through its pieces.
    pub fn place(&self) -> Option<(usize, f32)> {
        let (book, top) = (self.book()?, self.list.logical_scroll_top().item_ix);
        let page = book.page_of(top);
        let range = book.page(page);
        Some((page, (top - range.start) as f32 / range.len().max(1) as f32))
    }

    fn go(&mut self, piece: usize) {
        self.list.scroll_to(ListOffset { item_ix: piece, offset_in_item: px(0.) });
    }

    /// To a page (from 1), and the sentence `quote` on it or near it, which is marked.
    fn seek(&mut self, page: usize, quote: &str) {
        let Some(book) = self.book().cloned() else { self.wanted = Some((page, quote.to_string())); return };
        let page = page.clamp(1, book.pages.len()) - 1;
        self.cited.clear();
        let Some(piece) = book.find(page, quote) else { return self.go(book.page(page).start) };
        self.cited = hits_in(&book.pieces[piece], piece, quote);
        // The sentence runs on into the next paragraph, or drifts from the book's words: the paragraph it begins in.
        if self.cited.is_empty() { self.cited = cells(&book.pieces[piece]).enumerate().map(|(cell, rich)| (piece, cell, 0..rich.text.len())).collect() }
        self.go(piece.saturating_sub(1).max(book.page(book.page_of(piece)).start));
    }

    /// Look for what the field says, from the place read at on.
    fn look(&mut self, cx: &App) {
        let query = self.find.read(cx).text().trim().to_string();
        let Some(book) = self.book().cloned() else { return };
        self.hits = if query.is_empty() { vec![] } else { book.pieces.iter().enumerate().flat_map(|(n, piece)| hits_in(piece, n, &query)).collect() };
        let top = self.list.logical_scroll_top().item_ix;
        self.at = self.hits.iter().position(|(piece, ..)| *piece >= top).unwrap_or(0);
        self.show_hit();
    }

    fn step(&mut self, on: bool) {
        let count = self.hits.len();
        if count == 0 { return }
        self.at = (self.at + if on { 1 } else { count - 1 }) % count;
        self.show_hit();
    }

    fn put_away_find(&mut self) {
        (self.finding, self.hits) = (false, vec![]);
    }

    /// The line of the contents the place read at is under.
    fn entry(&self) -> Option<usize> {
        let top = self.list.logical_scroll_top().item_ix;
        self.book()?.contents.iter().rposition(|entry| entry.piece <= top)
    }

    fn show_hit(&mut self) {
        let (Some((piece, _, range)), Some(book)) = (self.hits.get(self.at).cloned(), self.book()) else { return };
        // On show with some room under it: the page stays.
        let view = self.list.viewport_bounds();
        if self.list.bounds_for_item(piece).is_some_and(|item| item.top() >= view.top() && item.bottom() + px(48.) <= view.bottom()) { return }
        let kept = &book.pieces[piece];
        // Far down a long block of code: its own line, not the block's first.
        let above = if kept.kind == Kind::Code { kept.text.text[..range.start].matches('\n').count() } else { 0 };
        if above > 12 { return self.list.scroll_to(ListOffset { item_ix: piece, offset_in_item: theme::body_line(19.) * (above - 6) as f32 }) }
        // The paragraph before it stays in view, when it is a short one.
        self.go(if piece > 0 && !matches!(book.pieces[piece - 1].kind, Kind::Picture { .. } | Kind::Table { .. }) && book.pieces[piece - 1].text.text.len() < 600 { piece - 1 } else { piece });
    }
}

/// The texts of a piece: its own, or the cells of its table.
fn cells(piece: &Piece) -> Box<dyn Iterator<Item = &Rich> + '_> {
    match &piece.kind { Kind::Table { rows, .. } => Box::new(rows.iter().flatten()), _ => Box::new(std::iter::once(&piece.text)) }
}

fn hits_in(piece: &Piece, n: usize, words: &str) -> Vec<Hit> {
    cells(piece).enumerate().flat_map(|(cell, rich)| wisp_core::fulltext::find_text(&rich.text, words).into_iter().map(move |range| (n, cell, range))).collect()
}

/// The sizes of a book's pictures, read off the head of each: a page does not move under the reader as they come. And
/// those that cannot be drawn: one that is on the web or beside the file, a chart, a kind of picture not known here.
fn sizes(book: &Book) -> (HashMap<String, (f32, f32)>, HashSet<String>) {
    let (mut out, mut missing) = (HashMap::new(), HashSet::new());
    for piece in &book.pieces {
        let Kind::Picture { file, .. } = &piece.kind else { continue };
        if out.contains_key(file) || missing.contains(file) { continue }
        let bytes = book.picture(file).filter(|bytes| crate::loaded::format_of(bytes).is_ok());
        if bytes.is_none() { missing.insert(file.clone()); }
        let size = bytes.and_then(|bytes| image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok());
        if let Some((w, h)) = size { out.insert(file.clone(), (w as f32, h as f32)); }
    }
    (out, missing)
}

/// Whether a file of this format is read in the window: a PDF in its viewer, or one read here.
pub fn opens(format: &str) -> bool {
    format == "pdf" || flowing::flows(format)
}

/// `bar` by some words of the page, over it and scrolled with it. `spot` says where the words stand, which is known once
/// the text was laid out: the list does that before this is.
fn by_words(list: ListState, piece: usize, spot: impl Fn() -> Option<(Point<Pixels>, Point<Pixels>, Pixels)> + 'static, bar: AnyElement) -> AnyElement {
    canvas(move |bounds, window, cx| {
        let shown = list.bounds_for_item(piece).filter(|item| item.intersects(&bounds));
        let (start, end, line) = shown.and_then(|_| spot())?;
        let mut bar = bar;
        let size = bar.layout_as_root(AvailableSpace::min_size(), window, cx);
        let (start, end) = (start - bounds.origin, end - bounds.origin);
        let (x, y) = crate::chat::beside_selection((bounds.size.width.into(), bounds.size.height.into()), (start.x.into(), start.y.into()), (end.x.into(), end.y.into()), line.into(), (size.width.into(), size.height.into()))?;
        bar.prepaint_at(bounds.origin + point(px(x), px(y)), window, cx);
        Some(bar)
    }, |_, bar, window, cx| if let Some(mut bar) = bar { bar.paint(window, cx) }).absolute().top_0().left_0().size_full().into_any_element()
}

/// The least width the contents stand beside the text at; narrower, they come over it.
const BESIDE_MIN: f32 = 720.;
const CONTENTS_W: f32 = 240.;
/// The size the text of a book is set in.
const SIZE: f32 = 15.;
/// The key of a book's texts among the window's selectable ones (`select.rs`).
const KEY: &str = "book-";

impl Library {
    /// The file read here of a paper, an EPUB or another of running text: the one chosen (`read_file`), or its main text when that is one (`main_file`).
    pub fn book_file(&self, id: &str) -> Option<&PaperFile> {
        let files = self.paper_files(id);
        let chosen = self.read_file.get(id).and_then(|chosen| files.iter().find(|f| &f.id == chosen));
        chosen.copied().or_else(|| self.main_file(id)).filter(|f| flowing::flows(&f.format))
    }

    /// Whether the paper on show is read here now, on its tab or beside its conversation.
    pub fn book_shown(&self) -> bool {
        self.pdf_on_show() && self.selected.as_deref().is_some_and(|id| self.book_file(id).is_some())
    }

    /// Whether a paper has a file read in the window (`opens`).
    pub fn readable(&self, id: &str) -> bool {
        self.pdf_file(id).is_some() || self.book_file(id).is_some()
    }

    /// How it stands with a paper's full text, in the words of the list: a file that is no PDF is not called one.
    pub fn fulltext_label<'a>(&self, paper: &'a Paper) -> &'a str {
        let words = match self.main_file(&paper.id).map(|f| flowing::label(&f.format)) {
            Some("EPUB") => ["已存 EPUB", "EPUB 无文字"],
            Some("Word") => ["已存 Word", "Word 无文字"],
            Some("Markdown") => ["已存 MD", "MD 无文字"],
            Some("网页") => ["已存网页", "网页无文字"],
            Some("文本") => ["已存文本", "文本无文字"],
            _ => return crate::i18n::label(&FULLTEXTS, &paper.fulltext),
        };
        match paper.fulltext.as_str() { "stored" => t(words[0]), "textless" => t(words[1]), other => crate::i18n::label(&FULLTEXTS, other) }
    }

    /// The page a book's selected text begins on, its paper and file, and the words.
    fn book_quote(&self, picked: &crate::select::Picked) -> Option<ChatQuote> {
        let reading = self.book.as_ref()?;
        let (piece, _) = marks::of_key(&picked.key)?;
        let page = reading.book()?.page_of(piece) + 1;
        Some(ChatQuote { paper_id: reading.paper.clone(), file_id: reading.file.clone(), page, last: page, text: picked.chosen().trim().to_string() }).filter(|quote| !quote.text.is_empty())
    }
}

impl Workspace {
    /// Open the paper's book when its place is on show, and read it in the background.
    pub(crate) fn ensure_book(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.pdf_on_show()) else { return };
        let Some(file) = lib.selected.as_deref().and_then(|id| lib.book_file(id)).cloned() else { return };
        if lib.book.as_ref().is_some_and(|book| book.file == file.id) { return }
        let (library, path) = (lib.info.id.clone(), lib.store.file_path(&file));
        let marks = lib.store.pdf_annotations(&file.paper_id, &file.id).unwrap_or_default();
        let flows = file.format != wisp_core::epub::EXTENSION;
        let find = cx.new(|cx| TextInput::new("在文中查找…", cx));
        let note = cx.new(|cx| TextInput::new("写下想法…", cx).multiline(4));
        let noted = cx.subscribe(&note, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Submit => this.save_book_note(cx),
            InputEvent::Cancel => this.leave_book_note(None, cx),
            _ => {}
        });
        let typed = cx.subscribe(&find, |this, _, event: &InputEvent, cx| {
            let Some(book) = this.lib.as_mut().and_then(|lib| lib.book.as_mut()) else { return };
            match event {
                InputEvent::Changed => book.look(cx),
                InputEvent::Submit => book.step(true),
                InputEvent::Cancel => book.put_away_find(),
                _ => return,
            }
            cx.notify();
        });
        let id = file.id.clone();
        if let Some(lib) = self.lib.as_mut() {
            lib.book = Some(Reading { file: file.id, paper: file.paper_id, opened: None, list: ListState::new(0, ListAlignment::Top, px(400.)), contents: false, beside: true, contents_scroll: UniformListScrollHandle::new(), find, finding: false, hits: vec![], at: 0, cited: vec![], wanted: None, back: None, marks, stood: vec![], card: None, note, wanted_mark: None, _typed: [typed, noted] });
        }
        cx.spawn(async move |this, cx| {
            let opened = cx.background_executor().spawn(async move {
                let book = flowing::open(&path).map_err(|e| e.to_string())?;
                let (sizes, missing) = sizes(&book);
                let texts = if flows { book.texts() } else { vec![] };
                Ok::<_, String>((Opened { book: Arc::new(book), sizes, missing }, texts))
            }).await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library) else { return };
                let place = lib.file_places.get(&id).copied();
                let opened = opened.map(|(opened, texts)| {
                    // Text kept by an earlier build, which read the file as one long page: kept anew by the pages shown.
                    let old = |kept: Option<Result<Vec<String>, String>>| !matches!(kept, Some(Ok(pages)) if pages == texts);
                    if texts.iter().any(|text| !text.trim().is_empty()) && lib.store.fulltext_pages(&id).is_ok_and(old) && !lib.store.sorted_by_model(&id).unwrap_or(true) { lib.store.save_fulltext_pages(&id, &Ok(texts)).ok(); }
                    opened
                });
                let Some(reading) = lib.book.as_mut().filter(|book| book.file == id) else { return };
                reading.opened = Some(opened);
                let marks = std::mem::take(&mut reading.marks);
                reading.marks_now(marks);
                if let Some(book) = reading.book().cloned() {
                    reading.list.reset(book.pieces.len());
                    if let Some(mark) = reading.wanted_mark.take() {
                        reading.seek_mark(&mark);
                    } else if let Some((page, quote)) = reading.wanted.take() {
                        reading.seek(page, &quote);
                    } else if let Some((page, through)) = place {
                        let range = book.page(page.min(book.pages.len().saturating_sub(1)));
                        reading.go((range.start + (through * range.len() as f32).round() as usize).min(book.pieces.len() - 1));
                    }
                }
                cx.notify();
            }).ok();
        })
        .detach();
        cx.notify();
    }

    /// To a page of the book on show (from 1), and a sentence cited from it. False when there is no book.
    pub(crate) fn book_to(&mut self, page: usize, quote: &str, cx: &mut Context<Self>) -> bool {
        let Some(book) = self.lib.as_mut().and_then(|lib| lib.book.as_mut()) else { return false };
        book.seek(page, quote);
        cx.notify();
        true
    }

    /// To a mark of the book on show, lit there. False when there is no book.
    pub(crate) fn book_to_mark(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(book) = self.lib.as_mut().and_then(|lib| lib.book.as_mut()) else { return false };
        book.seek_mark(id);
        cx.notify();
        true
    }

    pub(crate) fn book_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Quote => return self.quote_book(cx),
            Do::Mark(kind, note) => return self.mark_book(kind, note, window, cx),
            Do::Open(id, writing) => return self.open_mark(&id, writing, window, cx),
            Do::Recolor(color) => return self.recolor_book_mark(color, cx),
            Do::SaveNote => { self.save_book_note(cx); return window.focus(&self.focus) }
            Do::LeaveNote => return self.leave_book_note(Some(window), cx),
            Do::Unmark => return self.remove_book_mark(window, cx),
            _ => {}
        }
        let Some(book) = self.lib.as_mut().and_then(|lib| lib.book.as_mut()) else { return };
        match what {
            Do::Contents => {
                book.contents = !book.contents;
                if book.contents && let Some(at) = book.entry() { book.contents_scroll.scroll_to_item(at, ScrollStrategy::Center) }
            }
            Do::Go(piece) => {
                book.back = Some(book.list.logical_scroll_top());
                book.cited.clear();
                book.go(piece);
                if !book.beside { book.contents = false }
            }
            Do::Back => if let Some(back) = book.back.take() { book.list.scroll_to(back) },
            Do::Find(true) => {
                self.picked = None;
                book.finding = true;
                let find = book.find.clone();
                find.update(cx, |input, cx| { let all = 0..input.text().len(); input.select_range(all, cx) });
                find.read(cx).focus(window);
            }
            Do::Find(false) => {
                book.put_away_find();
                window.focus(&self.focus);
            }
            Do::Step(on) => book.step(on),
            _ => {}
        }
        cx.notify();
    }

    /// Whether what is selected is a book's, to offer it to the next question.
    pub(crate) fn book_picked(&self) -> bool {
        self.lib.as_ref().zip(self.picked.as_ref()).is_some_and(|(lib, picked)| lib.book_quote(picked).is_some())
    }

    /// The words selected go before the next question about the paper, as a passage of a PDF does (`PdfEvent::Quote`).
    fn quote_book(&mut self, cx: &mut Context<Self>) {
        let Some((lib, picked)) = self.lib.as_mut().zip(self.picked.as_ref()) else { return };
        let Some(quote) = lib.book_quote(picked) else { return };
        let chat = lib.chat_mut(Talk::Paper);
        if chat.quotes.contains(&quote) { return }
        if chat.quotes.len() >= MAX_QUOTES { return self.fail(tf!("一个问题最多带 {MAX_QUOTES} 段原文。先发出去，或者去掉一段。", "A question can include at most {MAX_QUOTES} passages. Send it first or remove one."), cx) }
        chat.quotes.push(quote);
        chat.history = None;
        lib.focus_box = Some(Talk::Paper);
        self.picked = None;
        self.show_paper_chat(cx);
        cx.notify();
    }

    /// The book of the paper on show, its bar over it, `width` wide.
    pub(crate) fn render_book(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_mut() else { return div().into_any_element() };
        // The figures of a PDF are found on its pages; a book's stand among its words.
        if lib.tab == Tab::Figures {
            let kind = lib.selected.as_deref().and_then(|id| lib.book_file(id)).map_or("", |file| t(flowing::label(&file.format)));
            return ui::empty_state("images", t("图在正文里"), &tf!("图库列出的是 PDF 页面上找出来的图。这个文件的图和文字排在一起，在「{kind}」页里翻看。", "This tab lists the figures found on the pages of a PDF. The pictures of this file stand among its text: see them in the {kind} tab.")).size_full().into_any_element()
        }
        let Some(book) = lib.book.as_mut() else { return div().into_any_element() };
        book.beside = width >= BESIDE_MIN;
        let (contents, beside, list) = (book.contents, book.beside, book.list.clone());
        let bar = self.render_book_bar(cx);
        let Some(book) = self.lib.as_ref().and_then(|lib| lib.book.as_ref()) else { return div().into_any_element() };
        let page = match &book.opened {
            None => div().size_full().flex().items_center().justify_center().child(ui::spinner("book-opening", 18., Theme::text_tertiary())).into_any_element(),
            Some(Err(why)) => ui::empty_state("file-text", t("打不开这个文件"), &crate::i18n::text_failure(why)).size_full().into_any_element(),
            Some(Ok(_)) => {
                let room = width - if contents && beside { CONTENTS_W } else { 0. };
                let column = (room - 56.).min(crate::chat::reading_width()).max(120.);
                let says = list.clone();
                let counted = book.book().cloned();
                div().size_full().relative().bg(Theme::bg_body())
                    .child(gpui::list(list.clone(), cx.processor(move |this, n: usize, window, cx| this.render_book_piece(n, column, window, cx))).size_full())
                    .child(crate::scrollbar::scrollbar("book-scroll", list).saying(move || counted.as_ref().map(|book| tf!("第 {} 页", "Page {}", book.page_of(says.logical_scroll_top().item_ix) + 1)).unwrap_or_default().into()))
                    .children(self.render_book_picked(cx))
                    .children(self.render_book_card(window, cx))
                    .into_any_element()
            }
        };
        let finder = book.finding.then(|| self.render_book_finder(book, width, window, cx));
        let side = (contents && book.book().is_some()).then(|| self.render_book_contents(book, cx));
        div().flex().flex_col().size_full().child(bar).children(finder)
            .child(div().flex().flex_1().min_h_0().relative()
                .when(beside, |d| d.children(side.map(|side| div().flex_none().w(px(CONTENTS_W)).h_full().border_r_1().border_color(Theme::line()).child(side))))
                .child(div().flex_1().min_w_0().h_full().child(page))
                .when(!beside, |d| d.children(self.lib.as_ref().and_then(|lib| lib.book.as_ref()).filter(|book| contents && book.book().is_some()).map(|book| div().absolute().top_0().left_0().h_full().w(px(CONTENTS_W.min(width * 0.85))).occlude().border_r_1().border_color(Theme::line_strong()).shadow(theme::shadow_card()).child(self.render_book_contents(book, cx))))))
            .into_any_element()
    }

    fn render_book_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let bar = div().flex().flex_none().items_center().gap(px(ui::BAR_GAP)).h(text_px(crate::detail::BAR_H)).px(px(12.)).overflow_hidden().border_b_1().border_color(Theme::line()).text_size(text_px(12.)).text_color(Theme::text_tertiary());
        let Some(lib) = self.lib.as_ref() else { return bar.into_any_element() };
        let Some(book) = &lib.book else { return bar.into_any_element() };
        let title = lib.files.iter().find(|file| file.id == book.file).map(|file| file.title.clone()).unwrap_or_default();
        let held = || Held::Paper(book.paper.clone());
        let others = lib.pdf_choices(&book.paper).len() > 1;
        let tool = |id: &'static str, icon: &'static str, lit: bool, tip: String, what: Do, cx: &mut Context<Self>| {
            ui::ghost_button(id, None, None).h(text_px(24.)).min_w(px(24.)).flex_none().child(ui::icon(icon, 14., if lit { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(tip)).on_click(self.on(Cmd::Book(what), cx))
        };
        let ready = book.book().is_some();
        let has_contents = book.book().is_some_and(|book| !book.contents.is_empty());
        let find_key = crate::shortcuts::pretty(&crate::shortcuts::key_of("search", &self.settings.shortcuts));
        bar.when(has_contents, |d| d.child(tool(if book.contents { "book-contents-close" } else { "book-contents" }, "list", book.contents, if book.contents { t("收起目录") } else { t("目录") }.to_string(), Do::Contents, cx)))
            .child(self.held_by(if others {
                div().id("book-files").flex().flex_shrink().min_w_0().max_w(px(320.)).items_center().gap(px(4.)).cursor_pointer().rounded(px(5.)).hover(|s| s.text_color(Theme::text_secondary())).child(div().min_w_0().truncate().child(title)).child(ui::icon("chevron-down", 11., Theme::text_tertiary())).on_click(self.on_menu(MenuKind::PdfFiles, cx))
            } else {
                div().id("book-files").flex_shrink().min_w_0().truncate().child(title.clone()).tooltip(ui::tip(title))
            }, held(), !others, cx))
            .child(self.held_by(div().id("book-bar-space").flex_1().h_full(), held(), true, cx))
            .when(book.back.is_some(), |d| d.child(tool("book-back", "undo-2", false, t("回到刚才读的地方").to_string(), Do::Back, cx)))
            .when(ready, |d| d.child(tool(if book.finding { "book-find-close-bar" } else { "book-find" }, "search", book.finding, if book.finding { t("收起查找").to_string() } else { tf!("在文中查找 {}", "Find in text {}", find_key).trim_end().to_string() }, Do::Find(!book.finding), cx)))
            .when_some(book.pages(), |d, (page, count)| d.child(div().id("book-pages").flex_none().rounded(px(5.)).cursor_pointer().hover(|s| s.text_color(Theme::text_secondary())).child(tf!("{} / {} 页", "{} / {} pages", page, count)).tooltip(ui::tip(t("跳到第几页…"))).on_click(self.on(Cmd::AskPdfPage, cx))))
            .when(lib.split && lib.tab == Tab::Ask, |d| d.child(ui::ghost_button("book-beside-close", Some("x"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("收起对照的正文"))).on_click(self.on(Cmd::BesidePdf(false), cx))))
            .into_any_element()
    }

    /// What can be done with the words selected, by the selection, as on a PDF's page: over the pages, scrolled with them.
    fn render_book_picked(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picked = self.picked.as_ref().filter(|picked| !picked.held && self.book_picked())?;
        let list = self.lib.as_ref()?.book.as_ref()?.list.clone();
        let (piece, _) = marks::of_key(&picked.key)?;
        let button = |id: &'static str, label: &'static str| ui::ghost_button(id, None, Some(label.into())).h(text_px(24.)).text_size(text_px(12.));
        let bar = div().id("book-picked").flex().items_center().gap(px(2.)).p(px(3.)).rounded(px(8.)).bg(Theme::bg_body()).border_1().border_color(Theme::line_strong()).shadow(theme::shadow_card()).occlude()
            // A press on the bar is not a press on the page, which would end the selection.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(button("book-picked-copy", t("复制")).on_click(self.on(Cmd::CopySelected, cx)))
            .child(button("book-picked-underline", t("下划线")).on_click(self.on(Cmd::Book(Do::Mark(annotation::Kind::Underline, false)), cx)))
            .child(button("book-picked-highlight", t("高亮")).on_click(self.on(Cmd::Book(Do::Mark(annotation::Kind::Highlight, false)), cx)))
            .child(button("book-picked-note", t("写批注")).on_click(self.on(Cmd::Book(Do::Mark(annotation::Kind::Highlight, true)), cx)))
            .child(button("book-picked-quote", t("添加到对话")).text_color(Theme::accent()).on_click(self.on(Cmd::Book(Do::Quote), cx)));
        Some(by_words(list, piece, picked.spot(), bar.into_any_element()))
    }

    fn render_book_finder(&self, book: &Reading, width: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let said = if book.find.read(cx).text().trim().is_empty() { String::new() } else if book.hits.is_empty() { t("没有找到").to_string() } else { format!("{} / {}", book.at + 1, book.hits.len()) };
        let step = |id: &'static str, icon: &'static str, tip: &'static str, what: Do, cx: &mut Context<Self>| ui::ghost_button(id, Some(icon), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(tip)).on_click(self.on(Cmd::Book(what), cx));
        div().flex().flex_none().items_center().gap(px(6.)).px(px(12.)).py(px(6.)).border_b_1().border_color(Theme::line()).text_size(text_px(12.)).text_color(Theme::text_tertiary())
            .child(div().flex_none().w(px((width - 170.).clamp(80., 360.))).child(ui::field(&book.find, window, cx)))
            .child(div().flex_none().child(said))
            .child(step("book-find-back", "chevron-up", t("上一处"), Do::Step(false), cx))
            .child(step("book-find-next", "chevron-down", t("下一处"), Do::Step(true), cx))
            .child(div().flex_1())
            .child(step("book-find-close", "x", t("收起查找"), Do::Find(false), cx))
            .into_any_element()
    }

    fn render_book_contents(&self, reading: &Reading, cx: &mut Context<Self>) -> AnyElement {
        let Some(book) = reading.book().cloned() else { return div().into_any_element() };
        let now = reading.entry();
        let rows = uniform_list("book-contents-rows", book.contents.len(), cx.processor(move |this, range: Range<usize>, _, cx| {
            range.map(|n| {
                let entry = &book.contents[n];
                div().id(("book-entry", n)).w_full().h(text_px(28.)).flex().items_center().gap(px(8.)).pl(px(14. + 12. * entry.depth.min(4) as f32)).pr(px(14.)).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                    .text_size(text_px(12.5)).text_color(if now == Some(n) { Theme::accent() } else if entry.depth == 0 { Theme::text() } else { Theme::text_secondary() })
                    .child(div().flex_1().min_w_0().truncate().child(ui::one_line(&entry.title)))
                    .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child((book.page_of(entry.piece) + 1).to_string()))
                    .tooltip(ui::tip(entry.title.clone()))
                    .on_click(this.on(Cmd::Book(Do::Go(entry.piece)), cx))
                    .into_any_element()
            }).collect::<Vec<_>>()
        }));
        div().size_full().relative().bg(Theme::bg_sunken()).py(px(6.))
            .child(rows.track_scroll(reading.contents_scroll.clone()).size_full())
            .child(crate::scrollbar::scrollbar("book-contents-scroll", reading.contents_scroll.clone()))
            .into_any_element()
    }

    /// The `n`-th piece of the book, in a column `column` wide in the middle.
    fn render_book_piece(&mut self, n: usize, column: f32, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(reading) = self.lib.as_ref().and_then(|lib| lib.book.as_ref()) else { return div().into_any_element() };
        let Some(Ok(Opened { book, sizes, missing })) = &reading.opened else { return div().into_any_element() };
        let Some(piece) = book.pieces.get(n) else { return div().into_any_element() };
        let indent = 22. * piece.indent.min(6) as f32 + if piece.quote { 14. } else { 0. };
        let inner = (column - indent).max(80.);
        let mut text = || self.book_text(reading, n, 0, &piece.text, cx);
        let gap = f32::from(theme::paragraph_gap(12.));
        let (above, drawn) = match &piece.kind {
            Kind::Text => (gap, text().text_size(text_px(SIZE)).line_height(theme::body_line(25.)).into_any_element()),
            Kind::Heading(level) => {
                let (size, line, above) = match level { 1 => (23., 32., 30.), 2 => (19., 28., 26.), 3 => (17., 26., 20.), _ => (15., 24., 16.) };
                (above, text().text_size(text_px(size)).line_height(theme::body_line(line)).font_weight(FontWeight::SEMIBOLD).into_any_element())
            }
            Kind::Item(mark) => (gap / 2., div().relative().w_full().text_size(text_px(SIZE)).line_height(theme::body_line(25.))
                .child(div().absolute().top_0().left(px(-28.)).w(px(22.)).text_right().text_color(Theme::text_secondary()).child(mark.clone()))
                .child(text()).into_any_element()),
            Kind::Code => (gap, div().px(px(12.)).py(px(10.)).rounded(px(6.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken()).font_family(theme::MONO_FONT).text_size(text_px(12.5)).line_height(theme::body_line(19.)).child(text()).into_any_element()),
            Kind::Rule => (gap * 1.5, div().h(px(1.)).w_full().bg(Theme::line()).into_any_element()),
            Kind::Picture { file, alt } if missing.contains(file) => (gap, self.book_no_picture(n, file, alt, cx)),
            Kind::Picture { file, alt } => (gap, self.book_picture(reading, book, file, alt, sizes.get(file).copied(), inner)),
            Kind::Math(tex) => {
                let id = format!("{KEY}math-{n}");
                (gap, match crate::formula::set(tex, f32::from(text_px(SIZE))) {
                    Ok(set) => crate::formula::picture(&id, tex, &set),
                    Err(_) => div().text_size(text_px(SIZE)).child(wisp_core::math::linear(tex)).into_any_element(),
                })
            }
            Kind::Table { rows, head } => {
                let columns = rows.first().map_or(1, Vec::len).max(1);
                let widths: Vec<Vec<usize>> = rows.iter().map(|row| row.iter().map(|cell| wisp_core::markdown::width(&cell.text)).collect()).collect();
                let shares = wisp_core::markdown::column_shares(&widths);
                let lines = rows.iter().enumerate().map(|(r, row)| div().flex().w_full().when(r < *head, |d| d.bg(Theme::bg_sunken())).children(row.iter().enumerate().map(|(c, cell)| {
                    div().w(relative(shares.get(c).copied().unwrap_or(1. / columns as f32))).min_w_0().px(px(10.)).py(px(6.)).border_color(Theme::line()).when(c > 0, |d| d.border_l_1()).when(r > 0, |d| d.border_t_1()).child(self.book_text(reading, n, r * columns + c, cell, cx))
                })));
                (gap, div().flex().flex_col().rounded(px(8.)).border_1().border_color(Theme::line()).overflow_hidden().text_size(text_px(13.)).line_height(theme::body_line(20.)).children(lines).into_any_element())
            }
        };
        let last = n + 1 == book.pieces.len();
        // A page's first piece says where the page begins, in the margin's quiet way.
        let begins = (n > 0 && book.pages.binary_search(&n).is_ok()).then(|| div().flex().items_center().gap(px(10.)).pt(px(18.)).text_size(text_px(11.)).text_color(Theme::text_placeholder())
            .child(div().flex_1().h(px(1.)).bg(Theme::line())).child((book.page_of(n) + 1).to_string()));
        div().w_full().flex().justify_center()
            .child(div().w(px(column)).flex_none().children(begins).pt(px(if n == 0 { 28. } else { 0. })).when(last, |d| d.pb(px(80.)))
                .child(div().pt(px(if n == 0 { 0. } else { above })).pl(px(22. * piece.indent.min(6) as f32))
                    .child(div().w_full().relative().children(self.book_margin(reading, n, cx)).when(piece.quote, |d| d.pl(px(12.)).border_l_2().border_color(Theme::line_strong()).text_color(Theme::text_secondary())).child(drawn))))
            .into_any_element()
    }

    fn book_picture(&self, reading: &Reading, book: &Arc<Book>, file: &str, alt: &str, size: Option<(f32, f32)>, room: f32) -> AnyElement {
        let (from, name) = (book.clone(), file.to_string());
        let source = crate::loaded::within((&reading.file, file), move || from.picture(&name));
        let picture = img(source).object_fit(ObjectFit::Contain);
        // A picture whose size is not known (an SVG) has the width of the text.
        let picture = match size {
            Some((w, h)) if w > 0. && h > 0. => { let scale = (room / w).min(1.).min(900. / h); picture.w(px(w * scale)).h(px(h * scale)) }
            _ => picture.w(px(room)).max_h(px(700.)),
        };
        div().w_full().flex().justify_center().id(SharedString::from(format!("{KEY}picture-{file}"))).when(!alt.trim().is_empty(), |d| d.tooltip(ui::tip(alt.trim().to_string()))).child(picture).into_any_element()
    }

    /// Where a picture stands that is not here to be drawn: what it is, and the way to it on the web, which is gone only
    /// when the person asks.
    fn book_no_picture(&self, n: usize, file: &str, alt: &str, cx: &mut Context<Self>) -> AnyElement {
        let web = file.starts_with("http://") || file.starts_with("https://");
        let why = if web { t("网上的图片，没有下载") } else { t("这里显示不了这张图") };
        div().w_full().flex().items_center().gap(px(10.)).px(px(12.)).py(px(10.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken()).text_size(text_px(12.5)).line_height(theme::body_line(19.))
            .child(ui::icon("image", 16., Theme::text_tertiary()))
            .child(div().flex_1().min_w_0().flex().flex_col().when(!alt.trim().is_empty(), |d| d.child(div().text_color(Theme::text_secondary()).child(alt.trim().to_string()))).child(div().text_color(Theme::text_tertiary()).child(why)))
            .when(web, |d| d.child(ui::ghost_button(("book-picture-web", n), None, Some(t("在浏览器中打开").into())).flex_none().h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::OpenUrl(file.to_string()), cx))))
            .into_any_element()
    }

    /// A text of the book, its words marked as the book has them, what is found and what was cited on their grounds.
    fn book_text(&self, reading: &Reading, piece: usize, cell: usize, rich: &Rich, cx: &mut Context<Self>) -> Div {
        let here = |hits: &[Hit]| -> Vec<Range<usize>> { hits.iter().filter(|(p, c, _)| (*p, *c) == (piece, cell)).map(|(.., range)| range.clone()).collect() };
        // The places found are in the book's order: those of this piece stand together.
        let first = reading.hits.partition_point(|(p, ..)| *p < piece);
        let found = here(&reading.hits[first..first + reading.hits[first..].partition_point(|(p, ..)| *p == piece)]);
        let now = reading.hits.get(reading.at).filter(|(p, c, _)| (*p, *c) == (piece, cell)).map(|(.., range)| range.clone());
        let cited = here(&reading.cited);
        let marked: Vec<(&Annotation, Range<usize>)> = reading.marks_in(piece, cell).into_iter().filter(|(_, range)| rich.text.get(range.clone()).is_some()).collect();
        let mut edges: Vec<usize> = rich.spans().flat_map(|(range, _)| [range.start, range.end]).chain(found.iter().chain(&cited).chain(marked.iter().map(|(_, range)| range)).flat_map(|range| [range.start, range.end])).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut spans = rich.spans().peekable();
        let within = |ranges: &[Range<usize>], at: usize| ranges.iter().any(|range| range.contains(&at));
        let mut styles = vec![];
        for pair in edges.windows(2) {
            while spans.next_if(|(range, _)| range.end <= pair[0]).is_some() {}
            let Some((_, marks)) = spans.peek() else { break };
            let mut style = HighlightStyle::default();
            if marks.bold { style.font_weight = Some(FontWeight::SEMIBOLD) }
            if marks.italic { style.font_style = Some(FontStyle::Italic) }
            if marks.strike { style.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None }) }
            if marks.underline { style.underline = Some(UnderlineStyle { thickness: px(1.), color: None, wavy: false }) }
            if marks.sup || marks.sub { style.color = Some(Theme::text_secondary()) }
            if marks.code { style.background_color = Some(Theme::groove()) }
            for (mark, _) in marked.iter().filter(|(_, range)| range.contains(&pair[0])) {
                if mark.kind == annotation::Kind::Underline { style.underline = Some(UnderlineStyle { thickness: px(2.), color: Some(Theme::underline_mark()), wavy: false }) } else { style.background_color = Some(Theme::highlight(&mark.color)) }
            }
            if within(&cited, pair[0]) { style.background_color = Some(Theme::note_strong()) }
            if within(&found, pair[0]) { style.background_color = Some(if now.as_ref().is_some_and(|now| now.contains(&pair[0])) { Theme::found_current() } else { Theme::found() }) }
            if style != HighlightStyle::default() { styles.push((pair[0]..pair[1], style)) }
        }
        let links = rich.spans().filter_map(|(range, marks)| {
            let link = marks.link.as_ref()?;
            Some((range, Some(match link.strip_prefix('#').and_then(|piece| piece.parse().ok()) { Some(piece) => Cmd::Book(Do::Go(piece)), None => Cmd::OpenUrl(link.clone()) })))
        }).collect();
        let open = marked.iter().rev().map(|(mark, range)| (range.clone(), Cmd::Book(Do::Open(mark.id.clone(), false)))).collect();
        self.selectable_read(marks::key(piece, cell), rich.text.clone(), &styles, links, open, cx)
    }
}
