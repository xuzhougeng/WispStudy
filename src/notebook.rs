//! 笔记: what was written down and marked while reading, as one list (`wisp_core::notebook`). A paper's own
//! notes (我的笔记) and the marks on its PDFs (a highlight, an underline, a sticky note, a text box, a box with
//! words on it) were each reached only through their paper; here they stand together, the latest written first,
//! each row saying what it is, what it says and which paper and page it is on.
//!
//! It goes both ways. From a note to its paper: a click on a row opens the paper beside the list, its PDF at
//! the page with the mark lit, or its record with the notes. From a paper to its notes: 「全部笔记 N」 over the
//! paper's notes, and 查看这篇的笔记 in its menu, keep the list to that paper, which stays open beside it.
//!
//! A library has the page in its sidebar (`Page::Notes`, state `Library::notebook`); the home page has the same
//! list for every library on the shelf (`Workspace::notebooks`), a catalogue as 收藏's is (`collected.rs`): a row
//! names its library and goes to it, at that note. Nothing is changed from either list: a note is written,
//! changed and removed where it stands.

use crate::app::{Cmd, Library, Page, Tab, Workspace};
use crate::figures::{collection_groove, collection_side};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use wisp_core::annotation;
use wisp_core::figure::search_words;
use wisp_core::find::{Hit, MarkHit, Place};
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::model::Paper;
use wisp_core::notebook::{self, Entry, Held};
use wisp_core::time;

pub use wisp_core::notebook::Kind;

/// The height of a note's row: what it says, what was written on it, and where it is.
const ROW_H: f32 = 76.;
/// How wide the list of libraries is on the home page's list: 收藏's.
const SIDEBAR_W: f32 = 256.;
/// The widest the name of a row's library is written.
const OWNER_W: f32 = 200.;
/// Under this width the switch says its kinds without how many each has.
const COUNTED_W: f32 = 640.;
/// Under this width the search field is a line of its own under the switch.
const STACKED_W: f32 = 520.;
/// The ids of the switch's sides: every note, then each kind.
const SIDES: [&str; 5] = ["notebook-all", "notebook-notes", "notebook-comments", "notebook-highlights", "notebook-underlines"];

/// What the page can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The notebook on the home page: the notes of every library.
    Open,
    /// ← 返回, or Esc.
    Close,
    /// Every note, or those of one kind: on the list on show, a library's or the home page's.
    Show(Option<Kind>),
    /// The home page's list kept to one library, by its id; none is all of them.
    Library(Option<String>),
    /// A row of the home page's list: to its library, at the note with this id.
    Go(String, String),
    /// A row of a library's list: the place of the note with this id.
    At(String),
    /// A library's list kept to one paper's notes, the paper open beside it; none is every paper's again.
    Of(Option<String>),
}

/// The notes of the open library, and what its page needs to show them.
pub struct Notebook {
    /// Every note, the latest written first (`notebook::entries`).
    pub entries: Vec<Entry>,
    /// How many notes each paper has.
    pub noted: HashMap<String, usize>,
    pub kind: Option<Kind>,
    /// The paper the list is kept to.
    pub paper: Option<String>,
    pub search: Entity<TextInput>,
    /// What the search holds, as the words looked for.
    words: Vec<String>,
    /// The notes on show, by their places in `entries`, and how many of each kind there are before a kind is
    /// chosen: worked out when one of the above changes (`Library::notebook_list`), not in a frame.
    shown: Rc<Vec<usize>>,
    tally: [usize; 4],
    /// The note last gone to: its row is the one marked.
    pub at: Option<String>,
    pub scroll: UniformListScrollHandle,
}

impl Notebook {
    pub fn new(subscriptions: &mut Vec<Subscription>, cx: &mut Context<Workspace>) -> Notebook {
        let search = cx.new(|cx| TextInput::new("搜索笔记、标出的原文，或所属文献…", cx));
        subscriptions.push(cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
            if *event != InputEvent::Changed { return }
            let words = search_words(input.read(cx).text());
            // Other words, another set of rows: from its top. The same (the field emptied with the list already told so) change nothing.
            if let Some(lib) = this.lib.as_mut().filter(|lib| lib.notebook.words != words) {
                (lib.notebook.words, lib.notebook.scroll) = (words, UniformListScrollHandle::new());
                lib.notebook_list();
            }
            cx.notify();
        }));
        Notebook { entries: vec![], noted: HashMap::new(), kind: None, paper: None, search, words: vec![], shown: Rc::new(vec![]), tally: [0; 4], at: None, scroll: UniformListScrollHandle::new() }
    }
}

impl Library {
    /// Read the notes again: with the library (`reload`), and when a mark was made, changed or removed.
    pub(crate) fn notebook_read(&mut self) -> anyhow::Result<()> {
        // A candidate waiting in a search's inbox can be read and marked as any paper.
        let papers: Vec<&Paper> = self.papers.iter().chain(&self.inbox).collect();
        self.notebook.entries = notebook::entries(&papers, &self.files, self.store.pdf_annotations("", "")?);
        self.notebook.noted = notebook::by_paper(&self.notebook.entries);
        // The paper the list was kept to has left the library: every paper's again.
        if self.notebook.paper.as_ref().is_some_and(|id| self.paper(id).is_none()) { self.notebook.paper = None }
        self.notebook_list();
        Ok(())
    }

    /// Which notes are on show, after the notes, the kind, the paper or the words changed.
    pub(crate) fn notebook_list(&mut self) {
        let papers: HashMap<&str, &Paper> = self.papers.iter().chain(&self.inbox).map(|paper| (paper.id.as_str(), paper)).collect();
        let book = &self.notebook;
        let paper = |id: &str| papers.get(id).copied();
        let within = notebook::listed(&book.entries, paper, None, book.paper.as_deref(), &book.words);
        let tally = notebook::counts(within.iter().map(|&at| &book.entries[at]));
        let shown = match book.kind {
            Some(kind) => within.into_iter().filter(|&at| book.entries[at].kind == kind).collect(),
            None => within,
        };
        (self.notebook.shown, self.notebook.tally) = (Rc::new(shown), tally);
    }
}

/// The notes of every library, as the window holds them while their page is open over the home page and under
/// a library gone to from it.
pub struct Notebooks {
    /// What each library holds, in the shelf's order, and every note across them, the latest written first.
    held: Vec<Held>,
    order: Vec<(usize, usize)>,
    /// The libraries that could not be read, by name.
    failed: Vec<String>,
    /// Read at least once: before that the page says nothing of what there is.
    loaded: bool,
    /// Counts the readings: one that comes back after a later one began is dropped.
    run: u64,
    kind: Option<Kind>,
    library: Option<String>,
    search: Entity<TextInput>,
    _typed: Subscription,
    /// As `Notebook::shown` and `tally`.
    shown: Rc<Vec<(usize, usize)>>,
    tally: [usize; 4],
    scroll: UniformListScrollHandle,
    side: ScrollHandle,
}

impl Notebooks {
    /// Which notes are on show, after a reading, or the kind, the library or the words changed.
    fn list(&mut self, cx: &App) {
        let words = search_words(self.search.read(cx).text());
        let within = notebook::shown(&self.held, &self.order, None, self.library.as_deref(), &words);
        self.tally = notebook::counts(within.iter().filter_map(|&(library, at)| self.held.get(library)?.entries.get(at)));
        let shown = match self.kind {
            Some(kind) => within.into_iter().filter(|&(library, at)| self.held[library].entries[at].kind == kind).collect(),
            None => within,
        };
        (self.shown, self.scroll) = (Rc::new(shown), UniformListScrollHandle::new());
    }
}

/// What the page is called: in English the list is 「Notes」, one of its kinds 「Note」.
pub(crate) fn title() -> &'static str {
    if crate::i18n::is_english() { "Notes" } else { "笔记" }
}

/// What the switch's sides say for these counts: 全部, 笔记, 批注, 高亮, 下划线, each with how many while there is room.
fn side_labels(tally: [usize; 4], counted: bool) -> [String; 5] {
    let names = [t("全部"), t("笔记"), t("批注"), t("高亮"), t("下划线")];
    let counts = [tally.iter().sum(), tally[0], tally[1], tally[2], tally[3]];
    std::array::from_fn(|n| if counted { format!("{} {}", names[n], counts[n]) } else { names[n].to_string() })
}

/// What a note is, in a word: 笔记, 高亮, 下划线, or the tool a comment was written with.
fn kind_label(entry: &Entry) -> &'static str {
    match entry.mark {
        None => t("笔记"),
        Some(annotation::Kind::Highlight) => t("高亮"),
        Some(annotation::Kind::Underline) => t("下划线"),
        Some(annotation::Kind::Note) => t("便签"),
        Some(annotation::Kind::Text) => t("文本框"),
        Some(annotation::Kind::Box) => t("方框"),
        Some(annotation::Kind::Cut) => t("标记"),
    }
}

/// Where in its paper a note is: 第 5 页, S1 第 2 页; nothing for a paper's own notes.
fn page_label(entry: &Entry) -> Option<String> {
    if entry.page == 0 { return None }
    Some(if entry.attachment > 0 { tf!("S{} 第 {} 页", "S{} p. {}", entry.attachment, entry.page) } else { tf!("第 {} 页", "p. {}", entry.page) })
}

/// The first and the second line of a note's row: what it says, and what was written on the text it marks.
/// A highlight or an underline says the text marked, with the person's words under it when there are some;
/// everything else says the person's words, a formula among them as words (`math::worded`, as the note's card has it).
fn row_lines(entry: &Entry) -> (String, Option<String>) {
    let (quote, note) = (ui::one_line(&entry.quote), ui::one_line(&wisp_core::math::worded(&entry.note)));
    if quote.is_empty() { (note, None) } else { (quote, (!note.is_empty()).then_some(note)) }
}

/// Whose a note is: the paper's authors and year, then its title.
fn paper_line(paper: Option<&Paper>) -> String {
    let Some(paper) = paper else { return t("文献已不在库里").to_string() };
    let mut parts = vec![];
    let who = crate::i18n::short_authors(paper);
    if !who.is_empty() { parts.push(who) }
    if let Some(year) = paper.year { parts.push(year.to_string()) }
    let title = ui::one_line(&paper.title);
    if !title.is_empty() { parts.push(title) }
    parts.join(" · ")
}

/// When a note was last written: the hour for today's and yesterday's, the day of this year's, else the date.
fn when(at: &str) -> String {
    match time::ago_today(at) {
        time::Ago::Today | time::Ago::Yesterday | time::Ago::Week => time::short_time(at),
        _ => time::date_text(at),
    }
}

/// The mark a row begins with, by its kind: a swatch of a highlight's colour, a line for an underline, the
/// tool's icon for words written on a page, the notebook for a paper's own notes.
fn row_mark(entry: &Entry) -> AnyElement {
    let frame = div().flex().flex_none().items_center().justify_center().size(px(18.));
    match entry.mark {
        Some(annotation::Kind::Highlight) => frame.child(div().w(px(12.)).h(px(12.)).rounded(px(3.)).bg(Theme::highlight_swatch(&entry.color))).into_any_element(),
        Some(annotation::Kind::Underline) => frame.child(div().w(px(12.)).h(px(10.)).border_b_2().border_color(Theme::underline_mark())).into_any_element(),
        Some(annotation::Kind::Text) => frame.child(ui::icon("type", 14., Theme::text_tertiary())).into_any_element(),
        Some(annotation::Kind::Box) => frame.child(ui::icon("square", 14., Theme::text_tertiary())).into_any_element(),
        Some(_) => frame.child(ui::icon("sticky-note", 14., Theme::text_tertiary())).into_any_element(),
        None => frame.child(ui::icon("notebook-text", 14., Theme::text_tertiary())).into_any_element(),
    }
}

/// A note's row, drawn the same in a library's list and in the list across libraries: its mark, what it says
/// and when it was written; under that what was written on the text marked; then what it is, its page and its
/// paper (`paper`, left out by a list kept to one paper), and at the end the library it is in (`owner`, in a list
/// across libraries). `current` is the note last gone to. What a click does is the caller's.
pub(crate) fn note_row(id: SharedString, entry: &Entry, paper: Option<String>, owner: Option<String>, current: bool) -> Stateful<Div> {
    let (said, written) = row_lines(entry);
    let mut place = vec![kind_label(entry).to_string()];
    place.extend(page_label(entry));
    place.extend(paper);
    div()
        .id(id)
        .flex()
        .gap(px(10.))
        .w_full()
        .h(text_px(ROW_H))
        .px(px(16.))
        .border_b_1()
        .border_color(Theme::line())
        .cursor_pointer()
        .when(current, |d| d.bg(Theme::pressed()))
        .when(!current, |d| d.hover(|s| s.bg(Theme::hover())))
        .child(div().flex().flex_none().items_center().h(text_px(20.)).mt(text_px(if written.is_some() { 8. } else { 17. })).child(row_mark(entry)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .justify_center()
                .gap(px(1.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(10.))
                        .child(div().flex_1().min_w_0().truncate().child(said))
                        .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(when(&entry.at))),
                )
                .when_some(written, |d, written| d.child(div().flex_none().truncate().text_color(Theme::text_secondary()).child(written)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(10.))
                        .text_size(text_px(12.))
                        .text_color(Theme::text_tertiary())
                        // The paper's title gives way first: the library's name stays whole.
                        .child(div().flex_1().min_w_0().truncate().child(place.join(" · ")))
                        .when_some(owner, |d, owner| d.child(div().flex_none().max_w(px(OWNER_W)).truncate().child(owner))),
                ),
        )
}

/// The foot's sentence: how many notes are on show, of how many, on how many papers.
fn status(count: usize, total: usize, papers: usize, libraries: Option<usize>) -> String {
    if total == 0 {
        String::new()
    } else if count != total {
        tf!("显示 {count} / {total} 条", "Showing {count} / {total}")
    } else {
        // The English says its words by the count: "1 note on 1 paper in 1 library".
        let count = crate::i18n::count;
        match libraries {
            Some(libraries) if crate::i18n::is_english() => format!("{} on {} in {}", count(total, "note"), count(papers, "paper"), if libraries == 1 { "1 library".to_string() } else { format!("{libraries} libraries") }),
            None if crate::i18n::is_english() => format!("{} on {}", count(total, "note"), count(papers, "paper")),
            Some(libraries) => format!("共 {total} 条，来自 {libraries} 个文献库的 {papers} 篇文献"),
            None => format!("共 {total} 条，来自 {papers} 篇文献"),
        }
    }
}

impl Workspace {
    pub(crate) fn notebook_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open => {
                self.bell.open = false;
                // One page over the home page at a time.
                if self.collected.is_some() { self.run(Cmd::Collected(crate::collected::Do::Close), window, cx) }
                if self.written.is_some() { self.run(Cmd::Written(crate::written::Do::Close), window, cx) }
                if self.pdf_mode_open() { self.run(Cmd::PdfMode(crate::pdf_mode::Do::Close), window, cx) }
                self.home.talks.every = None;
                // From the palette on the assistant's page, which would be drawn over it.
                (self.home.open, self.home.listing) = (false, false);
                if self.notebooks.is_none() {
                    let search = cx.new(|cx| TextInput::new("搜索笔记、标出的原文，或所属文献…", cx));
                    let typed = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                        if *event != InputEvent::Changed { return }
                        if let Some(view) = this.notebooks.as_mut() { view.list(cx) }
                        cx.notify();
                    });
                    self.notebooks = Some(Notebooks { held: vec![], order: vec![], failed: vec![], loaded: false, run: 0, kind: None, library: None, search, _typed: typed, shown: Rc::new(vec![]), tally: [0; 4], scroll: UniformListScrollHandle::new(), side: ScrollHandle::new() });
                }
                self.notebooks_read(cx);
                window.focus(&self.focus);
            }
            Do::Close => {
                self.notebooks = None;
                window.focus(&self.focus);
            }
            Do::Show(kind) => {
                if let Some(lib) = self.lib.as_mut() {
                    if lib.notebook.kind != kind {
                        (lib.notebook.kind, lib.notebook.scroll) = (kind, UniformListScrollHandle::new());
                        lib.notebook_list();
                    }
                } else if let Some(view) = self.notebooks.as_mut().filter(|view| view.kind != kind) {
                    view.kind = kind;
                    view.list(cx);
                }
            }
            Do::Library(library) => {
                if let Some(view) = self.notebooks.as_mut().filter(|view| view.library != library) {
                    view.library = library;
                    view.list(cx);
                }
            }
            Do::Go(library, id) => {
                self.run(Cmd::OpenLibrary(library.clone()), window, cx);
                // Not opened (its folder is gone, its database is a newer build's): said by the opening.
                if self.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
                // Its own list of notes, every one of them, and the note there.
                self.run(Cmd::SetPage(Page::Notes), window, cx);
                if let Some(lib) = self.lib.as_mut() {
                    (lib.notebook.kind, lib.notebook.paper, lib.notebook.words) = (None, None, vec![]);
                    lib.notebook.search.update(cx, |input, cx| input.set_text("", cx));
                    lib.notebook_list();
                    if let Some(row) = lib.notebook.shown.iter().position(|&at| lib.notebook.entries[at].id == id) { lib.notebook.scroll.scroll_to_item(row, ScrollStrategy::Center) }
                }
                self.notebook_at(&id, window, cx);
            }
            Do::At(id) => self.notebook_at(&id, window, cx),
            Do::Of(paper) => {
                let Some(lib) = self.lib.as_mut() else { return };
                if paper.as_ref().is_some_and(|id| lib.paper(id).is_none()) { return }
                (lib.notebook.paper, lib.notebook.kind, lib.notebook.scroll) = (paper.clone(), None, UniformListScrollHandle::new());
                lib.notebook_list();
                let Some(paper) = paper else { return cx.notify() };
                if lib.page == Page::Notes { return cx.notify() }
                // The paper stays open beside its notes, on the tab it was read on.
                let tab = if lib.selected.as_deref() == Some(paper.as_str()) { lib.tab } else { Tab::Info };
                self.run(Cmd::SetPage(Page::Notes), window, cx);
                self.select(Some(paper), window, cx);
                if let Some(lib) = self.lib.as_mut() { lib.tab = if tab == Tab::Ask { Tab::Info } else { tab } }
                self.ensure_pdf(cx);
            }
        }
        cx.notify();
    }

    /// Go to a note of the open library: its paper beside the list, the PDF at the page with the mark lit, or the
    /// record with the paper's own notes.
    fn notebook_at(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(entry) = lib.notebook.entries.iter().find(|entry| entry.id == id).cloned() else { return };
        lib.notebook.at = Some(entry.id.clone());
        if lib.paper(&entry.paper_id).is_none() { return self.fail(t("这条笔记的文献已不在库里。"), cx) }
        let (place, mark) = match entry.mark {
            Some(kind) => (Place::Mark, Some(MarkHit { id: entry.id.clone(), kind, boxes: entry.boxes.clone(), written: false })),
            None => (Place::Notes, None),
        };
        self.go_to_hit(Hit { paper_id: entry.paper_id, place, file: entry.file, page: entry.page, passage: String::new(), found: 0..0, cut: (false, false), at: 0..0, mark, reference: String::new() }, window, cx);
        cx.notify();
    }

    /// Read the notes of the libraries on the shelf, off the main thread: when the page opens, and when a library
    /// gone to from it is left. What was read before stays on show until the new reading is in.
    pub(crate) fn notebooks_read(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.notebooks.as_mut() else { return };
        view.run += 1;
        let run = view.run;
        let shelf: Vec<LibraryInfo> = libraries::shelf(&self.libraries, &self.settings.library_order).into_iter().cloned().collect();
        let work = cx.background_executor().spawn(async move {
            let (mut held, mut failed) = (vec![], vec![]);
            for info in &shelf {
                match notebook::read(info) {
                    Ok(one) => held.push(one),
                    Err(_) => failed.push(info.name.clone()),
                }
            }
            let order = notebook::merged(&held);
            (held, order, failed)
        });
        cx.spawn(async move |this, cx| {
            let (held, order, failed) = work.await;
            this.update(cx, |this, cx| {
                let Some(view) = this.notebooks.as_mut().filter(|view| view.run == run) else { return };
                // The same rows read again stay where they were scrolled to.
                let scroll = view.scroll.clone();
                let same = view.loaded && view.order.len() == order.len();
                (view.held, view.order, view.failed, view.loaded) = (held, order, failed, true);
                // The library looked at alone is gone, or has no notes any more: all of them.
                if view.library.as_ref().is_some_and(|id| !view.held.iter().any(|one| one.library == *id && !one.entries.is_empty())) { view.library = None }
                view.list(cx);
                if same { view.scroll = scroll }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// What the debug step `notebook` stands for (`dev.rs`): the home page's list opened or closed, a kind or a
    /// library shown, the n-th row on show clicked, a library's list kept to the paper on show.
    #[cfg(debug_assertions)]
    pub(crate) fn notebook_step(&self, arg: &str) -> Option<Cmd> {
        let (what, n) = arg.split_once(':').map_or((arg, None), |(what, n)| (what, n.parse::<usize>().ok()));
        Some(Cmd::Notebook(match what {
            "" if self.lib.is_some() => return Some(Cmd::SetPage(Page::Notes)),
            "" => Do::Open,
            "close" => Do::Close,
            "all" => Do::Show(None),
            "library" => Do::Library(n.and_then(|n| self.notebooks.as_ref()?.held.iter().filter(|one| !one.entries.is_empty()).nth(n)).map(|one| one.library.clone())),
            "paper" => Do::Of(self.lib.as_ref()?.selected.clone()),
            "every" => Do::Of(None),
            "go" => match (self.lib.as_ref(), self.notebooks.as_ref()) {
                (Some(lib), _) => Do::At(lib.notebook.entries.get(*lib.notebook.shown.get(n.unwrap_or(0))?)?.id.clone()),
                (None, Some(view)) => {
                    let &(library, at) = view.shown.get(n.unwrap_or(0))?;
                    let one = view.held.get(library)?;
                    Do::Go(one.library.clone(), one.entries.get(at)?.id.clone())
                }
                _ => return None,
            },
            kind => Do::Show(Some(Kind::from_key(kind)?)),
        }))
    }

    /// Esc on the home page's list, one layer at a time (design.md rule 53): the search field gives the keyboard
    /// back, then what is typed in it goes, then the page.
    pub(crate) fn notebooks_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.notebooks.as_ref() else { return };
        if view.search.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus);
        } else if !view.search.read(cx).text().is_empty() {
            view.search.update(cx, |input, cx| input.set_text("", cx));
        } else {
            self.run(Cmd::Notebook(Do::Close), window, cx);
        }
        cx.notify();
    }

    /// The search key on a list of notes: its field.
    pub(crate) fn notebook_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (self.lib.as_ref(), self.notebooks.as_ref()) {
            (Some(lib), _) => lib.notebook.search.read(cx).focus(window),
            (None, Some(view)) => view.search.read(cx).focus(window),
            _ => {}
        }
        cx.notify();
    }

    /// The switch of a list of notes and its search field, as one head.
    fn notebook_head(&self, kind: Option<Kind>, tally: [usize; 4], width: f32, search: &Entity<TextInput>, window: &Window, cx: &mut Context<Self>) -> Div {
        let chosen = kind.map_or(0, |kind| kind as usize + 1);
        let kinds = [None, Some(Kind::Note), Some(Kind::Comment), Some(Kind::Highlight), Some(Kind::Underline)];
        let switch = collection_groove().children(SIDES.into_iter().zip(side_labels(tally, width >= COUNTED_W)).zip(kinds).enumerate().map(|(n, ((id, label), of))| collection_side(id, label, n == chosen).on_click(self.on(Cmd::Notebook(Do::Show(of)), cx))));
        // Five sides are wider than a narrow column (the paper open beside the list, larger text, English): the
        // switch gives way and is scrolled, and the field goes under it, so neither is pushed over the edge.
        let switch = div().id("notebook-switch").flex().min_w_0().overflow_x_scroll().child(switch);
        let focused = search.focus_handle(cx).is_focused(window);
        let field = div().flex().flex_1().min_w(px(80.)).items_center().gap(px(8.)).h(text_px(34.)).px(px(10.)).rounded(px(8.)).bg(Theme::bg_sunken()).border_1().border_color(if focused { Theme::accent() } else { Theme::bg_sunken() }).child(ui::icon("search", 15., Theme::text_tertiary())).child(search.clone());
        if width >= STACKED_W { return ui::column_head().gap(px(8.)).child(switch).child(field) }
        div().flex().flex_col().flex_none().border_b_1().border_color(Theme::line()).child(ui::column_head().border_b_0().child(switch)).child(div().flex().px(px(16.)).pb(px(10.)).child(field))
    }

    /// The foot of a list of notes: how many, and what a click does.
    fn notebook_foot(status: String, fault: Option<String>, hint: &'static str) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(text_px(30.))
            .px(px(16.))
            .border_t_1()
            .border_color(Theme::line())
            .text_size(text_px(12.))
            .text_color(Theme::text_tertiary())
            .gap(px(12.))
            .child(div().flex_none().child(status))
            .child(match fault {
                Some(fault) => div().min_w_0().truncate().text_color(Theme::danger()).child(fault),
                None => div().min_w_0().truncate().child(hint),
            })
    }

    /// 笔记 of the open library.
    pub fn render_notebook(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let book = &lib.notebook;
        let shown = book.shown.clone();
        let searching = !book.words.is_empty();
        // The paper the list is kept to, as a chip that lets it go again.
        let only = book.paper.as_ref().and_then(|id| lib.paper(id));
        let total = match &book.paper {
            Some(id) => book.noted.get(id).copied().unwrap_or(0),
            None => book.entries.len(),
        };
        let count = shown.len();

        let body = if total == 0 && only.is_some() {
            ui::empty_state("notebook-text", t("这篇文献还没有笔记"), t("在它的 PDF 上选中文字加高亮或下划线、写便签，或者在「信息」页写「我的笔记」，都会列在这里。")).into_any_element()
        } else if total == 0 {
            ui::empty_state("notebook-text", t("还没有笔记"), t("读 PDF 时选中文字加高亮或下划线，用「便签」「文本框」把想法写在页面上，或者在文献的「信息」页写「我的笔记」，都会列在这里。点一条回到它所在的文献和页面。")).into_any_element()
        } else if count == 0 {
            ui::empty_state("search", t("没有匹配的笔记"), if searching { t("换一个搜索词，或者点「全部」看所有笔记。") } else { t("点「全部」看所有笔记。") }).into_any_element()
        } else {
            let rows = shown.clone();
            uniform_list("notebook-rows", count, cx.processor(move |this, range: Range<usize>, _, cx| this.notebook_rows(range, &rows, cx))).track_scroll(book.scroll.clone()).flex_1().into_any_element()
        };
        let papers = shown.iter().map(|&at| book.entries[at].paper_id.as_str()).collect::<std::collections::HashSet<_>>().len();
        let chip = only.map(|paper| {
            div().flex().flex_none().items_center().px(px(16.)).pt(px(10.)).pb(px(4.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .max_w_full()
                    .h(text_px(26.))
                    .pl(px(10.))
                    .pr(px(4.))
                    .rounded(px(13.))
                    .bg(Theme::accent_soft())
                    .text_size(text_px(12.))
                    .text_color(Theme::accent())
                    .child(div().flex_1().min_w_0().truncate().child(tf!("只看这篇：{}", "This paper only: {}", paper_line(Some(paper)))))
                    .child(ui::icon_action("notebook-every", "x", Theme::accent(), t("看所有文献的笔记")).on_click(self.on(Cmd::Notebook(Do::Of(None)), cx))),
            )
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.notebook_head(book.kind, book.tally, width, &book.search, window, cx))
            .children(chip)
            .child(div().flex().flex_col().flex_1().min_h_0().child(body))
            .child(Self::notebook_foot(status(count, total, papers, None), None, t("点一条到它所在的文献和页面，在那里查看和修改")))
            .into_any_element()
    }

    fn notebook_rows(&mut self, range: Range<usize>, shown: &[usize], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let book = &lib.notebook;
        range
            .filter_map(|row| shown.get(row).and_then(|&at| book.entries.get(at)))
            .map(|entry| {
                // Whose it is, is written only while several papers' notes are listed together.
                let paper = book.paper.is_none().then(|| paper_line(lib.paper(&entry.paper_id)));
                note_row(SharedString::from(format!("note-{}", entry.id)), entry, paper, None, book.at.as_deref() == Some(entry.id.as_str())).on_click(self.on(Cmd::Notebook(Do::At(entry.id.clone())), cx)).into_any_element()
            })
            .collect()
    }

    /// 笔记 of every library: the page the notebook on the home page opens.
    pub(crate) fn render_notebooks(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.notebooks.as_ref() else { return div().into_any_element() };
        let width = (f32::from(window.viewport_size().width) - SIDEBAR_W - 1.).max(240.);
        let shown = view.shown.clone();
        let searching = !view.search.read(cx).text().trim().is_empty();
        // Whose a row is, is written only while several libraries are listed together.
        let across = view.library.is_none();
        let total: usize = view.held.iter().filter(|one| view.library.as_ref().is_none_or(|id| one.library == *id)).map(|one| one.entries.len()).sum();
        let count = shown.len();
        let sidebar = self.notebooks_sidebar(view, cx);

        let body = if !view.loaded {
            div().flex_1().into_any_element()
        } else if total == 0 {
            ui::empty_state("notebook-text", t("还没有笔记"), t("在任何一个文献库里读 PDF 时加的高亮、下划线、便签和文本框，和写在文献「我的笔记」里的话，都列在这里，点一条回到它所在的文献库。")).into_any_element()
        } else if count == 0 {
            ui::empty_state("search", t("没有匹配的笔记"), if searching { t("换一个搜索词，或者点「全部」看所有笔记。") } else { t("点「全部」看所有笔记。") }).into_any_element()
        } else {
            let rows = shown.clone();
            uniform_list("notebooks-rows", count, cx.processor(move |this, range: Range<usize>, _, cx| this.notebooks_rows(range, &rows, across, cx))).track_scroll(view.scroll.clone()).flex_1().into_any_element()
        };
        let papers = shown.iter().filter_map(|&(library, at)| Some((library, view.held.get(library)?.entries.get(at)?.paper_id.as_str()))).collect::<std::collections::HashSet<_>>().len();
        let libraries = shown.iter().map(|&(library, _)| library).collect::<std::collections::HashSet<_>>().len();
        let failed = (!view.failed.is_empty()).then(|| tf!("没有读出来的文献库：{}", "Libraries that could not be read: {}", view.failed.join(if crate::i18n::is_english() { ", " } else { "、" })));
        let foot = Self::notebook_foot(if view.loaded { status(count, total, papers, across.then_some(libraries)) } else { String::new() }, failed, t("点一条回到它所在的文献库，在那里查看和修改"));
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .bg(Theme::bg_body())
            .border_l_1()
            .border_color(Theme::line())
            .child(ui::title_strip())
            .child(self.notebook_head(view.kind, view.tally, width, &view.search, window, cx))
            .child(div().flex().flex_col().flex_1().min_h_0().child(body))
            .child(foot);
        div().flex().size_full().min_h_0().overflow_hidden().child(sidebar).child(content).into_any_element()
    }

    /// The list down the left: back, all the libraries together, then each library that has notes.
    fn notebooks_sidebar(&self, view: &Notebooks, cx: &mut Context<Self>) -> AnyElement {
        let row = |id: ElementId, label: String, count: usize, active: bool, cmd: Cmd, this: &Self, cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(text_px(30.))
                .px(px(8.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(active, |d| d.bg(Theme::pressed()).font_weight(FontWeight::MEDIUM))
                .when(!active, |d| d.text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover())))
                .on_click(this.on(cmd, cx))
                .child(div().flex_1().min_w_0().truncate().child(label))
                // A number says there is something: none is written for none.
                .when(count > 0, |d| d.child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(count.to_string())))
                .into_any_element()
        };
        let all: usize = view.held.iter().map(|one| one.entries.len()).sum();
        let mut rows = vec![row("notebooks-all".into(), t("全部文献库").to_string(), all, view.library.is_none(), Cmd::Notebook(Do::Library(None)), self, cx)];
        for one in view.held.iter().filter(|one| !one.entries.is_empty()) {
            rows.push(row(ElementId::Name(format!("notebooks-of-{}", one.library).into()), one.name.clone(), one.entries.len(), view.library.as_deref() == Some(one.library.as_str()), Cmd::Notebook(Do::Library(Some(one.library.clone()))), self, cx));
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SIDEBAR_W))
            .h_full()
            .min_h_0()
            .pt(px(Self::corner_top()))
            // The way back stands where 收藏's does: in the window's top-left corner.
            .child(
                div().px(px(10.)).child(
                    ui::title_strip()
                        .when(!ui::custom_titlebar(), |d| d.h(text_px(28.)))
                        .pl(px(ui::traffic_lights_width()))
                        .child(ui::ghost_button("notebooks-back", Some("arrow-left"), Some(t("返回").into())).occlude().on_click(self.on(Cmd::Notebook(Do::Close), cx))),
                ),
            )
            .child(div().flex_none().px(px(18.)).pt(px(10.)).pb(px(8.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_secondary()).child(title()))
            .child(div().id("notebooks-libraries").flex().flex_col().flex_1().min_h_0().px(px(10.)).pb(px(16.)).gap(px(1.)).overflow_y_scroll().track_scroll(&view.side).children(rows))
            .into_any_element()
    }

    fn notebooks_rows(&mut self, range: Range<usize>, shown: &[(usize, usize)], across: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(view) = self.notebooks.as_ref() else { return vec![] };
        range
            .filter_map(|row| shown.get(row).and_then(|&(library, at)| view.held.get(library).and_then(|one| one.entries.get(at).map(|entry| (one, entry)))))
            .map(|(one, entry)| {
                note_row(SharedString::from(format!("notes-{}-{}", one.library, entry.id)), entry, Some(paper_line(one.paper(&entry.paper_id))), across.then(|| one.name.clone()), false)
                    .on_click(self.on(Cmd::Notebook(Do::Go(one.library.clone(), entry.id.clone())), cx))
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{page_label, paper_line, row_lines, status};
    use wisp_core::model::Paper;
    use wisp_core::notebook::{Entry, Kind};

    fn entry(quote: &str, note: &str) -> Entry {
        Entry { kind: Kind::Highlight, mark: Some(wisp_core::annotation::Kind::Highlight), id: "A-1".into(), paper_id: "P-1".into(), file: "R-1".into(), attachment: 0, page: 5, quote: quote.into(), note: note.into(), color: "yellow".into(), boxes: vec![], at: String::new() }
    }

    #[test]
    fn a_row_says_the_text_marked_then_what_was_written_on_it() {
        assert_eq!(row_lines(&entry("PLT gradients\nfollow auxin", "和 Okada 相反")), ("PLT gradients follow auxin".to_string(), Some("和 Okada 相反".to_string())));
        assert_eq!(row_lines(&entry("PLT gradients", " ")), ("PLT gradients".to_string(), None));
        // Words written on the page, or a paper's own notes: they are what the row says.
        assert_eq!(row_lines(&entry("", "先看图 3，\n再读方法")), ("先看图 3， 再读方法".to_string(), None));
        // A formula pasted into a note is read, not spelt out (#617).
        assert_eq!(row_lines(&entry("", "$\\text{DAPI}^-$ 的一群")), ("DAPI⁻ 的一群".to_string(), None));
    }

    #[test]
    fn a_row_says_where_it_is() {
        assert_eq!(page_label(&entry("a", "")), Some("第 5 页".to_string()));
        assert_eq!(page_label(&Entry { attachment: 2, ..entry("a", "") }), Some("S2 第 5 页".to_string()));
        assert_eq!(page_label(&Entry { page: 0, ..entry("", "b") }), None);
        let paper = Paper { authors: "Zhang Wei; Li Na; Wang Fang".into(), year: Some(2021), title: "Auxin and\n the root".into(), ..Default::default() };
        assert_eq!(paper_line(Some(&paper)), "Zhang Wei 等 · 2021 · Auxin and the root");
        assert_eq!(paper_line(None), "文献已不在库里");
    }

    #[test]
    fn the_foot_counts_what_is_on_show() {
        assert_eq!(status(0, 0, 0, None), "");
        assert_eq!(status(12, 12, 3, None), "共 12 条，来自 3 篇文献");
        assert_eq!(status(4, 12, 2, None), "显示 4 / 12 条");
        assert_eq!(status(12, 12, 3, Some(2)), "共 12 条，来自 2 个文献库的 3 篇文献");
        assert_eq!(status(12, 12, 3, Some(1)), "共 12 条，来自 1 个文献库的 3 篇文献");
    }
}
