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
//! names its library, and a click shows the note in full beside the list, the page staying as it is. Its library
//! is gone to when the person means to: the button over the note, Enter, or a second click on the row.
//!
//! A note is written and changed where it stands, not in a list. What a library's own list does is to take many away
//! at once: the box a row's mark turns into under the pointer ticks it (`Ticks`), and the foot then says how many are
//! ticked and removes them, after asking and with a way back (`notes_remove`, `notes_put_back`). The list across
//! libraries removes nothing: it is a catalogue.
//!
//! The arrow keys move along either list (`notebook_nav`): on the home page the note beside the list follows; in
//! a library they move the row marked, and Enter goes to it as a click does.

use crate::app::{Cmd, Library, Modal, Page, Tab, Workspace};
use crate::context::Nav;
use crate::figures::{collection_groove, collection_side};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::pdf::PdfView;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use wisp_core::annotation::{self, Change};
use wisp_core::figure::search_words;
use wisp_core::find::{Hit, MarkHit, Place};
use wisp_core::libraries::LibraryInfo;
use wisp_core::model::Paper;
use wisp_core::notebook::{self, Entry, Held, Removed};
use wisp_core::store::Store;
use wisp_core::time;

pub use wisp_core::notebook::Kind;

/// How long after the last letter typed into a paper's notes the library is read again (`Workspace::notes_typed`).
const NOTES_SETTLED: std::time::Duration = std::time::Duration::from_millis(400);
/// The height of a note's row: what it says, what was written on it, and where it is.
const ROW_H: f32 = 76.;
/// How wide the column of a row's mark is, the row's left edge and the space before its words in it.
const MARK_W: f32 = 44.;
/// How wide the list of libraries is on the home page's list: 收藏's.
const SIDEBAR_W: f32 = 256.;
/// The widest the name of a row's library is written.
const OWNER_W: f32 = 200.;
/// Under this width the switch says its kinds without how many each has.
const COUNTED_W: f32 = 640.;
/// Under this width the search field is a line of its own under the switch.
const STACKED_W: f32 = 520.;
/// The note shown in full beside the home page's list: this share of the page, between these widths, and never
/// so wide that the list is left less than `LIST_MIN`.
const BESIDE_SHARE: f32 = 0.42;
const BESIDE_W: (f32, f32) = (320., 480.);
const LIST_MIN: f32 = 300.;
/// Under this width the way to the note's library is its icon alone.
const BESIDE_WORDED_W: f32 = 360.;
/// The ids of the switch's sides: every note, then each kind.
const SIDES: [&str; 5] = ["notebook-all", "notebook-notes", "notebook-comments", "notebook-highlights", "notebook-underlines"];

/// What a click on something does.
type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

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
    /// A row of the home page's list, by its library and its id: the note in full beside the list. None puts it away.
    Pick(Option<(String, String)>),
    /// The way on from there: to its library, at the note with this id.
    Go(String, String),
    /// A row of a library's list: the place of the note with this id.
    At(String),
    /// A library's list kept to one paper's notes, the paper open beside it; none is every paper's again.
    Of(Option<String>),
    /// The box of a row of a library's list: ticked or not; with Shift, the stretch from the last one ticked.
    Tick(String, bool),
    /// Every row on show ticked, or none.
    TickAll(bool),
    /// 删除 in the foot, or the Delete key: asks about the ticked rows on show. Then these notes go, by their ids.
    AskRemove,
    Remove(Vec<String>),
    /// The message's 撤销: what was removed from the library with this id comes back.
    PutBack(String, Removed),
}

/// The rows ticked in a library's list, by their notes' ids. One ticked and then filtered out of sight stays ticked,
/// but counts for nothing until it is on show again (`Notebook::ticked`): what is removed is what is seen ticked.
#[derive(Default)]
pub struct Ticks {
    ids: HashSet<String>,
    /// Where a Shift-click or a Shift-arrow stretches the ticks from.
    anchor: Option<String>,
}

impl Ticks {
    /// A click on the box of `id`, one of `rows`. `at` is the row marked, where a stretch begins with nothing ticked yet.
    fn tick(&mut self, rows: &[String], id: &str, at: Option<&str>, stretch: bool) {
        let place = |id: &str| rows.iter().position(|row| row == id);
        match (self.anchor.as_deref().or(at).filter(|_| stretch).and_then(place), place(id)) {
            (Some(from), Some(to)) => self.ids.extend(rows[from.min(to)..=from.max(to)].iter().cloned()),
            _ => if !self.ids.remove(id) { self.ids.insert(id.to_string()); },
        }
        self.anchor = Some(id.to_string());
    }

    /// Shift with an arrow: the stretch from where it began reaches from the row `from` to the next, `to`. Coming
    /// back towards where it began, the row left is let go.
    fn sweep(&mut self, rows: &[String], from: usize, to: usize) {
        let start = *self.anchor.get_or_insert_with(|| rows[from].clone()) == rows[from];
        let began = if start { from } else { self.anchor.as_ref().and_then(|id| rows.iter().position(|row| row == id)).unwrap_or(from) };
        if to.abs_diff(began) < from.abs_diff(began) { self.ids.remove(&rows[from]); } else { self.ids.insert(rows[from].clone()); }
        self.ids.insert(rows[to].clone());
    }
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
    pub(crate) ticks: Ticks,
    pub scroll: UniformListScrollHandle,
}

impl Notebook {
    /// The rows on show that are ticked, in the list's order.
    pub(crate) fn ticked(&self) -> impl Iterator<Item = &Entry> {
        let rows: &[usize] = if self.ticks.ids.is_empty() { &[] } else { &self.shown };
        rows.iter().map(|&at| &self.entries[at]).filter(|entry| self.ticks.ids.contains(&entry.id))
    }

    /// The ids of the rows on show, in their order.
    fn rows(&self) -> Vec<String> {
        self.shown.iter().map(|&at| self.entries[at].id.clone()).collect()
    }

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
        Notebook { entries: vec![], noted: HashMap::new(), kind: None, paper: None, search, words: vec![], shown: Rc::new(vec![]), tally: [0; 4], at: None, ticks: Ticks::default(), scroll: UniformListScrollHandle::new() }
    }
}

impl Library {
    /// Read the notes again: with the library (`reload`), and when a mark was made, changed or removed.
    pub(crate) fn notebook_read(&mut self) -> anyhow::Result<()> {
        // A candidate waiting in a search's inbox can be read and marked as any paper.
        let papers: Vec<&Paper> = self.papers.iter().chain(&self.inbox).collect();
        self.notebook.entries = notebook::entries(&papers, &self.files, self.store.pdf_annotations("", "")?);
        self.notebook.noted = notebook::by_paper(&self.notebook.entries);
        // A note gone is no longer ticked.
        if !self.notebook.ticks.ids.is_empty() {
            let known: HashSet<&str> = self.notebook.entries.iter().map(|entry| entry.id.as_str()).collect();
            self.notebook.ticks.ids.retain(|id| known.contains(id.as_str()));
        }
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

impl Library {
    /// Every viewer showing this file: the paper's on show and the one beside it, the panes, the papers' windows.
    pub(crate) fn views_of(&self, file: &str, cx: &App) -> Vec<Entity<PdfView>> {
        self.pdf.iter().chain(self.beside.as_ref().map(|beside| &beside.view)).chain(self.pins.iter().map(|pin| &pin.view)).chain(self.windows.iter().map(|w| &w.view)).filter(|view| view.read(cx).resource_id() == file).cloned().collect()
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
    /// The note shown in full beside the list: its row is the one marked, and where the arrow keys go on from.
    at: Option<Chosen>,
    beside: ScrollHandle,
}

/// The note of the home page's list that is shown beside it.
struct Chosen {
    /// Its library's id and its own: what it is still known by when the libraries are read again.
    library: String,
    id: String,
    /// Where it is in `held`, until the next reading.
    place: (usize, usize),
    /// The text marked as one paragraph, and what was written with a formula as words (as the note's card has
    /// it): made when the note is chosen, not in a frame.
    quote: SharedString,
    note: SharedString,
}

impl Notebooks {
    /// The note at this place of `held`, as the one shown beside the list.
    fn chosen(&self, place: (usize, usize)) -> Option<Chosen> {
        let one = self.held.get(place.0)?;
        let entry = one.entries.get(place.1)?;
        Some(Chosen { library: one.library.clone(), id: entry.id.clone(), place, quote: ui::one_line(&entry.quote).into(), note: wisp_core::math::worded(entry.note.trim()).to_string().into() })
    }

    /// Show the note of this row of the list beside it, from its top.
    fn choose(&mut self, row: usize) {
        let Some(&place) = self.shown.get(row) else { return };
        (self.at, self.beside) = (self.chosen(place), ScrollHandle::new());
    }

    /// Which row of the list the note beside it is.
    fn row(&self) -> Option<usize> {
        let place = self.at.as_ref()?.place;
        self.shown.iter().position(|&shown| shown == place)
    }

    /// Which notes are on show, after a reading, or the kind, the library or the words changed.
    fn list(&mut self, cx: &App) {
        let words = search_words(self.search.read(cx).text());
        let within = notebook::shown(&self.held, &self.order, None, self.library.as_deref(), &words);
        self.tally = notebook::counts(within.iter().filter_map(|&(library, at)| self.held.get(library)?.entries.get(at)));
        let shown = match self.kind {
            Some(kind) => within.into_iter().filter(|&(library, at)| self.held[library].entries[at].kind == kind).collect(),
            None => within,
        };
        // The note beside the list is the same one after a reading, wherever it is now; one no longer listed is put away.
        let known = |&(library, at): &(usize, usize), chosen: &Chosen| self.held.get(library).is_some_and(|one| one.library == chosen.library && one.entries.get(at).is_some_and(|entry| entry.id == chosen.id));
        self.at = self.at.take().and_then(|chosen| shown.iter().find(|place| known(place, &chosen)).and_then(|&place| self.chosen(place)));
        (self.shown, self.scroll) = (Rc::new(shown), UniformListScrollHandle::new());
    }
}

/// Where a key takes the row marked in a list of `count` rows: `at` is the one marked now, a `screenful` what
/// Page Up and Page Down move by. Nothing when the key moves nothing; with no row marked yet, every key but End
/// begins at the top, where the eye is.
fn stepped(nav: Nav, at: Option<usize>, count: usize, screenful: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let to = match (nav, at) {
        (Nav::Last, _) => last,
        (Nav::First, _) | (Nav::Up | Nav::Down | Nav::PageUp | Nav::PageDown, None) => 0,
        (Nav::Up, Some(at)) => at.saturating_sub(1),
        (Nav::Down, Some(at)) => (at + 1).min(last),
        (Nav::PageUp, Some(at)) => at.saturating_sub(screenful),
        (Nav::PageDown, Some(at)) => (at + screenful).min(last),
        _ => return None,
    };
    (Some(to) != at).then_some(to)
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
        Some(annotation::Kind::Picture) => t("图片"),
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
fn row_mark(entry: &Entry) -> Div {
    let frame = div().flex().flex_none().items_center().justify_center().size(px(18.));
    match entry.mark {
        Some(annotation::Kind::Highlight) => frame.child(div().w(px(12.)).h(px(12.)).rounded(px(3.)).bg(Theme::highlight_swatch(&entry.color))),
        Some(annotation::Kind::Underline) => frame.child(div().w(px(12.)).h(px(10.)).border_b_2().border_color(Theme::underline_mark())),
        Some(annotation::Kind::Text) => frame.child(ui::icon("type", 14., Theme::text_tertiary())),
        Some(annotation::Kind::Box) => frame.child(ui::icon("square", 14., Theme::text_tertiary())),
        Some(_) => frame.child(ui::icon("sticky-note", 14., Theme::text_tertiary())),
        None => frame.child(ui::icon("notebook-text", 14., Theme::text_tertiary())),
    }
}

/// A note's row, drawn the same in a library's list and in the list across libraries: its mark, what it says
/// and when it was written; under that what was written on the text marked; then what it is, its page and its
/// paper (`paper`, left out by a list kept to one paper), and at the end the library it is in (`owner`, in a list
/// across libraries). `current` is the note last gone to. What a click does is the caller's. `tick`, in a list whose
/// rows can be ticked, is whether this one is and what a click on its box does: the mark gives its place to the box
/// under the pointer and while the row is ticked (design.md rule 105).
fn note_row(id: SharedString, entry: &Entry, paper: Option<String>, owner: Option<String>, current: bool, tick: Option<(bool, ClickHandler)>) -> Stateful<Div> {
    let (said, written) = row_lines(entry);
    let mut place = vec![kind_label(entry).to_string()];
    place.extend(page_label(entry));
    place.extend(paper);
    let ticked = tick.as_ref().is_some_and(|(on, _)| *on);
    // The mark's column, as high as the row and from its left edge: all of it is the box's to click.
    let mark = div().flex().flex_none().justify_center().w(px(MARK_W)).h_full().pt(text_px(if written.is_some() { 8. } else { 17. }));
    let line = || div().flex().flex_none().items_center().h(text_px(20.));
    let mark = match tick {
        None => mark.child(line().child(row_mark(entry))).into_any_element(),
        Some((on, click)) => mark
            .id(SharedString::from(format!("{id}-tick")))
            .cursor_pointer()
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                click(event, window, cx);
            })
            .child(
                line()
                    .relative()
                    .child(row_mark(entry).when(on, |d| d.invisible()).group_hover(id.clone(), |s| s.invisible()))
                    .child(div().absolute().inset_0().flex().items_center().justify_center().when(!on, |d| d.invisible().group_hover(id.clone(), |s| s.visible())).child(crate::extract::tick_box(on, true))),
            )
            .into_any_element(),
    };
    div()
        .id(id.clone())
        .group(id)
        .flex()
        .w_full()
        .h(text_px(ROW_H))
        .pr(px(16.))
        .border_b_1()
        .border_color(Theme::line())
        .cursor_pointer()
        .when(ticked, |d| d.bg(Theme::accent_soft()))
        .when(current && !ticked, |d| d.bg(Theme::pressed()))
        .when(!current && !ticked, |d| d.hover(|s| s.bg(Theme::hover())))
        .child(mark)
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

/// What removing these many notes of each kind does, for the dialog that asks: the marks go from the pages with what
/// was written on them, a paper's own notes are emptied.
fn removal(tally: [usize; 4]) -> String {
    let [notes, comments, highlights, underlines] = tally;
    let english = crate::i18n::is_english();
    let count = crate::i18n::count;
    let marks: Vec<String> = [(highlights, "高亮", "highlight"), (underlines, "下划线", "underline"), (comments, "批注", "comment")]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, zh, en)| if english { count(n, en) } else { format!("{zh} {n} 条") })
        .collect();
    let mut said = vec![];
    if !marks.is_empty() { said.push(if english { format!("Taken off the PDF pages, with anything written on them: {}.", marks.join(", ")) } else { format!("{}会从 PDF 页面上去掉，写在上面的话一起删除。", marks.join("、")) }) }
    if notes > 0 { said.push(if english { format!("“My notes” is emptied for {}.", count(notes, "paper")) } else { format!("{notes} 篇文献的「我的笔记」会清空。") }) }
    said.push(t("文献和 PDF 文件都不动。").to_string());
    said.join(if english { " " } else { "" })
}

impl Workspace {
    /// A letter typed into a paper's notes: the paper is saved at once and stands in the list as it was saved. What
    /// else is made of the papers (the list as filtered, 笔记's rows, the counts beside the views) is read again once
    /// no letter came for `NOTES_SETTLED`, not with each of them: reading a library again costs by how many papers it
    /// holds (`Library::reload`), which a letter should not.
    pub(crate) fn notes_typed(&mut self, id: &str, text: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        // Notes written in stay open for the paper: what was just typed does not fold away when the field lets go.
        lib.keep_open(id, crate::app::Fold::Notes);
        let saved = lib.store.get_paper(id).and_then(|mut paper| {
            paper.notes = text;
            lib.store.save_paper(&mut paper)?;
            Ok(paper)
        });
        cx.notify();
        let paper = match saved {
            Ok(paper) => paper,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        if let Some(held) = lib.papers.iter_mut().chain(&mut lib.inbox).find(|held| held.id == paper.id) { *held = paper }
        lib.standing_changed();
        lib.notes_typed += 1;
        let (typed, library) = (lib.notes_typed, lib.info.id.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTES_SETTLED).await;
            this.update(cx, |this, cx| {
                if this.lib.as_ref().is_some_and(|lib| lib.info.id == library && lib.notes_typed == typed) { this.change(cx, |_| Ok(())); }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn notebook_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open => {
                self.bell.open = false;
                // One page over the home page at a time.
                if self.collected.is_some() { self.run(Cmd::Collected(crate::collected::Do::Close), window, cx) }
                if self.written.is_some() { self.run(Cmd::Written(crate::written::Do::Close), window, cx) }
                self.leave_tools(window, cx);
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
                    self.notebooks = Some(Notebooks { held: vec![], order: vec![], failed: vec![], loaded: false, run: 0, kind: None, library: None, search, _typed: typed, shown: Rc::new(vec![]), tally: [0; 4], scroll: UniformListScrollHandle::new(), side: ScrollHandle::new(), at: None, beside: ScrollHandle::new() });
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
            Do::Pick(note) => {
                let Some(view) = self.notebooks.as_mut() else { return };
                let Some((library, id)) = note else {
                    view.at = None;
                    return cx.notify();
                };
                let row = view.shown.iter().position(|&(of, at)| view.held.get(of).is_some_and(|one| one.library == library && one.entries.get(at).is_some_and(|entry| entry.id == id)));
                if let Some(row) = row.filter(|&row| view.row() != Some(row)) { view.choose(row) }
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
            Do::Tick(id, stretch) => {
                let Some(lib) = self.lib.as_mut() else { return };
                let rows = lib.notebook.rows();
                lib.notebook.ticks.tick(&rows, &id, lib.notebook.at.as_deref(), stretch);
                // The keyboard goes to the page, for Shift-arrows, ⌘A, Delete and Esc.
                window.focus(&self.focus);
            }
            Do::TickAll(all) => {
                let Some(lib) = self.lib.as_mut() else { return };
                if all { lib.notebook.ticks.ids.extend(lib.notebook.rows()) } else { lib.notebook.ticks = Ticks::default() }
            }
            Do::AskRemove => {
                let Some(lib) = self.lib.as_ref() else { return };
                let ids: Vec<String> = lib.notebook.ticked().map(|entry| entry.id.clone()).collect();
                if ids.is_empty() { return }
                let message = removal(notebook::counts(lib.notebook.ticked()));
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title: tn!("删除所选的 {n} 条笔记？", "Delete {n}?", ids.len(), "selected note"), message, action: t("删除").into(), cmd: Cmd::Notebook(Do::Remove(ids)) });
            }
            Do::Remove(ids) => {
                self.modal = None;
                self.notes_remove(&ids, cx);
                window.focus(&self.focus);
            }
            Do::PutBack(library, removed) => self.notes_put_back(&library, &removed, cx),
        }
        cx.notify();
    }

    /// The notes with these ids leave the open library together.
    fn notes_remove(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let library = lib.info.id.clone();
        let chosen: Vec<Entry> = lib.notebook.entries.iter().filter(|entry| ids.contains(&entry.id)).cloned().collect();
        let files = chosen.iter().filter(|entry| entry.mark.is_some()).map(|entry| entry.file.clone()).collect();
        let Some(removed) = self.notes_change(files, false, |store| store.remove_notes(&chosen), cx) else { return };
        self.notes_shown(&removed, cx);
        if removed.count() == 0 { return self.say(t("这些笔记已经不在了。"), cx) }
        self.say_undoable(tn!("已删除 {n} 条笔记。", "Deleted {n}.", removed.count(), "note"), Cmd::Notebook(Do::PutBack(library, removed)), cx);
    }

    /// What was removed comes back, to the library it was in, wherever the window has gone since.
    fn notes_put_back(&mut self, library: &str, removed: &Removed, cx: &mut Context<Self>) {
        let held = self.in_library(library, cx, |this, cx| {
            let back = this.notes_change(removed.files(), true, |store| store.put_back_notes(removed), cx).is_some();
            this.notes_shown(removed, cx);
            back
        });
        let back = match held {
            Some(back) => back,
            None => {
                if self.elsewhere(library, cx) { return }
                let Some(dir) = self.libraries.iter().find(|info| info.id == library).map(|info| info.dir.clone()) else { return };
                let back = Store::open(&dir).and_then(|mut store| store.put_back_notes(removed));
                if let Err(error) = &back { self.fail(format!("{error:#}"), cx) }
                back.is_ok()
            }
        };
        if !back { return }
        // The list of every library, when it is what is on show by now.
        self.notebooks_read(cx);
        self.say(tn!("已恢复 {n} 条笔记。", "Put back {n}.", removed.count(), "note"), cx);
    }

    /// A write to several notes of the open library at once: each file's marks before and after it are one step of
    /// that file's undo in the PDF (`back`: it takes the last step back), its viewers show them as they now are, and
    /// the library is read again. None when it failed, which is said.
    fn notes_change<R>(&mut self, mut files: Vec<String>, back: bool, write: impl FnOnce(&mut Store) -> anyhow::Result<R>, cx: &mut Context<Self>) -> Option<R> {
        files.sort();
        files.dedup();
        let lib = self.lib.as_mut()?;
        let marks = |store: &Store| files.iter().map(|file| store.pdf_annotations("", file)).collect::<anyhow::Result<Vec<_>>>();
        let written = marks(&lib.store).and_then(|before| Ok((before, write(&mut lib.store)?, marks(&lib.store)?)));
        let (before, done, after) = match written {
            Ok(written) => written,
            Err(error) => {
                self.fail(format!("{error:#}"), cx);
                return None;
            }
        };
        for ((file, before), after) in files.iter().zip(before).zip(after) {
            let (change, history) = (Change::between(&before, &after), lib.mark_history.entry(file.clone()).or_default());
            if back { history.take_back(change) } else { history.record(change) }
            for view in lib.views_of(file, cx) { view.update(cx, |pdf, cx| pdf.annotations_saved(after.clone(), cx)) }
            lib.book_marked(file, &after);
        }
        self.change(cx, |_| Ok(()));
        Some(done)
    }

    /// 我的笔记 of the paper on show says what the paper now holds, when it was among these: the next letter typed
    /// there would write the old words back.
    fn notes_shown(&mut self, removed: &Removed, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(paper) = lib.selected_paper().filter(|paper| removed.notes.iter().any(|(id, ..)| *id == paper.id)) else { return };
        let notes = paper.notes.clone();
        lib.notes.update(cx, |input, cx| input.set_text(&notes, cx));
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
        let shelf: Vec<LibraryInfo> = self.settings.shelf(&self.libraries).into_iter().cloned().collect();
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
    /// library shown, the n-th row on show clicked (`pick`, which on the home page shows it beside the list) or gone
    /// to (`go`), a library's list kept to the paper on show, its n-th row ticked (`tick`, every one with no number)
    /// and 删除 in its foot (`remove`).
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
            "pick" if n.is_none() => Do::Pick(None),
            "tick" => match n {
                Some(n) => { let book = &self.lib.as_ref()?.notebook; Do::Tick(book.entries.get(*book.shown.get(n)?)?.id.clone(), false) }
                None => Do::TickAll(true),
            },
            "remove" => Do::AskRemove,
            "go" | "pick" => match (self.lib.as_ref(), self.notebooks.as_ref()) {
                (Some(lib), _) => Do::At(lib.notebook.entries.get(*lib.notebook.shown.get(n.unwrap_or(0))?)?.id.clone()),
                (None, Some(view)) => {
                    let &(library, at) = view.shown.get(n.unwrap_or(0))?;
                    let one = view.held.get(library)?;
                    let note = (one.library.clone(), one.entries.get(at)?.id.clone());
                    if what == "go" { Do::Go(note.0, note.1) } else { Do::Pick(Some(note)) }
                }
                _ => return None,
            },
            kind => Do::Show(Some(Kind::from_key(kind)?)),
        }))
    }

    /// An arrow key, Page Up or Down, Home, End or Enter on a list of notes (`Workspace::nav`). On the home page
    /// the note beside the list is the row the keys move, so what is read follows them, and Enter goes to its
    /// library. In a library they move the row marked and Enter goes to it, as a click does: a row gone to opens
    /// its paper, and a paper's own notes take the keyboard, so the keys do not open one after another.
    pub(crate) fn notebook_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        // A screenful of rows, less one so that the eye keeps its place: the window less its strip, the head and the foot.
        let room = f32::from(window.viewport_size().height) - ui::strip_h() - f32::from(ui::head_h()) - f32::from(text_px(30.));
        let screenful = ((room / f32::from(text_px(ROW_H))).floor() as usize).max(2) - 1;
        let way = |at: Option<usize>, to: usize| if at.is_some_and(|at| to < at) { ScrollStrategy::Top } else { ScrollStrategy::Bottom };
        if let Some(lib) = self.lib.as_mut() {
            let book = &mut lib.notebook;
            let at = book.at.as_ref().and_then(|id| book.shown.iter().position(|&at| book.entries[at].id == *id));
            if nav == Nav::Open {
                let Some(id) = at.map(|row| book.entries[book.shown[row]].id.clone()) else { return };
                return self.notebook_at(&id, window, cx);
            }
            // Delete is for the ticked rows, never for the one only marked; ⌘A ticks every row on show.
            if nav == Nav::Trash { return self.run(Cmd::Notebook(Do::AskRemove), window, cx) }
            if nav == Nav::MarkAll { return self.run(Cmd::Notebook(Do::TickAll(true)), window, cx) }
            let stretch = matches!(nav, Nav::MarkUp | Nav::MarkDown);
            let step = match nav { Nav::MarkUp => Nav::Up, Nav::MarkDown => Nav::Down, nav => nav };
            let Some(to) = stepped(step, at, book.shown.len(), screenful) else { return };
            // With Shift the ticks stretch along; without it the next stretch begins at the row gone to.
            if stretch { let rows = book.rows(); book.ticks.sweep(&rows, at.unwrap_or(to), to) } else { book.ticks.anchor = None }
            book.at = Some(book.entries[book.shown[to]].id.clone());
            // Only as far as brings the row into view.
            book.scroll.scroll_to_item(to, way(at, to));
        } else if let Some(view) = self.notebooks.as_mut() {
            let at = view.row();
            if nav == Nav::Open {
                let Some(go) = view.at.as_ref().map(|chosen| Do::Go(chosen.library.clone(), chosen.id.clone())) else { return };
                return self.run(Cmd::Notebook(go), window, cx);
            }
            let Some(to) = stepped(nav, at, view.shown.len(), screenful) else { return };
            view.choose(to);
            view.scroll.scroll_to_item(to, way(at, to));
        }
        cx.notify();
    }

    /// Esc on the home page's list, one layer at a time (design.md rule 53): the search field gives the keyboard
    /// back, then the note beside the list is put away, then what is typed in the field goes, then the page.
    pub(crate) fn notebooks_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.notebooks.as_mut() else { return };
        if view.search.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus);
        } else if view.at.take().is_some() {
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

    /// The foot while rows are ticked, in the place of what it says otherwise: how many, every row, and 删除. The
    /// words give way in a narrow column, the buttons stay whole.
    fn notebook_ticked_foot(&self, ticked: usize, all: bool, cx: &mut Context<Self>) -> Div {
        let small = |button: Stateful<Div>| button.h(text_px(24.)).text_size(text_px(12.));
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(text_px(30.))
            .pl(px(10.))
            .pr(px(10.))
            .border_t_1()
            .border_color(Theme::line())
            .text_size(text_px(12.))
            .gap(px(4.))
            .child(ui::icon_action("notebook-untick", "x", Theme::text_secondary(), t("取消选择（Esc）")).on_click(self.on(Cmd::Notebook(Do::TickAll(false)), cx)))
            .child(div().flex_1().min_w_0().truncate().text_color(Theme::text_secondary()).child(tf!("已选 {ticked} 条", "{ticked} selected")))
            .when(!all, |d| d.child(small(ui::ghost_button("notebook-tick-all", None, Some(t("全选").into()))).on_click(self.on(Cmd::Notebook(Do::TickAll(true)), cx))))
            .child(small(ui::ghost_button("notebook-remove", Some("bin"), Some(t("删除…").into()))).text_color(Theme::danger()).on_click(self.on(Cmd::Notebook(Do::AskRemove), cx)))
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
        let ticked = book.ticked().count();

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
            .child(div().flex().flex_none().justify_end().px(px(12.)).py(px(4.)).child(
                ui::ghost_button("notebook-vault", Some("notebook-text"), Some(t("Obsidian 导出与同步").into()))
                    .h(text_px(26.)).on_click(self.on(Cmd::Vault(crate::notes::Action::Manage), cx))))
            .children(chip)
            .child(div().flex().flex_col().flex_1().min_h_0().child(body))
            .child(if ticked > 0 { self.notebook_ticked_foot(ticked, ticked == count, cx) } else { Self::notebook_foot(status(count, total, papers, None), None, t("点一条到它所在的文献和页面，在那里修改；勾选行首的方框可以批量删除")) })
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
                let (id, boxed) = (entry.id.clone(), entry.id.clone());
                let tick = Box::new(cx.listener(move |this, event: &ClickEvent, window, cx| this.run(Cmd::Notebook(Do::Tick(boxed.clone(), event.modifiers().shift)), window, cx)));
                // A click goes to the note; with ⌘ / Ctrl it ticks it, with Shift a stretch, as in the list of papers.
                note_row(SharedString::from(format!("note-{}", entry.id)), entry, paper, None, book.at.as_deref() == Some(entry.id.as_str()), Some((book.ticks.ids.contains(&entry.id), tick)))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        let held = event.modifiers();
                        this.run(Cmd::Notebook(if held.shift || held.secondary() { Do::Tick(id.clone(), held.shift) } else { Do::At(id.clone()) }), window, cx)
                    }))
                    .into_any_element()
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
            ui::empty_state("notebook-text", t("还没有笔记"), t("在任何一个文献库里读 PDF 时加的高亮、下划线、便签和文本框，和写在文献「我的笔记」里的话，都列在这里。点一条在旁边看它的全文，需要时再到它所在的文献库。")).into_any_element()
        } else if count == 0 {
            ui::empty_state("search", t("没有匹配的笔记"), if searching { t("换一个搜索词，或者点「全部」看所有笔记。") } else { t("点「全部」看所有笔记。") }).into_any_element()
        } else {
            let rows = shown.clone();
            uniform_list("notebooks-rows", count, cx.processor(move |this, range: Range<usize>, _, cx| this.notebooks_rows(range, &rows, across, cx))).track_scroll(view.scroll.clone()).flex_1().into_any_element()
        };
        let papers = shown.iter().filter_map(|&(library, at)| Some((library, view.held.get(library)?.entries.get(at)?.paper_id.as_str()))).collect::<std::collections::HashSet<_>>().len();
        let libraries = shown.iter().map(|&(library, _)| library).collect::<std::collections::HashSet<_>>().len();
        let failed = (!view.failed.is_empty()).then(|| tf!("没有读出来的文献库：{}", "Libraries that could not be read: {}", view.failed.join(if crate::i18n::is_english() { ", " } else { "、" })));
        let foot = Self::notebook_foot(if view.loaded { status(count, total, papers, across.then_some(libraries)) } else { String::new() }, failed, t("点一条在旁边看全文；双击或按 Enter 到它所在的文献库"));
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
            // The head and the foot keep the page's width: the note takes its room from the rows only.
            .child(div().flex().flex_1().min_h_0().child(div().flex().flex_col().flex_1().min_w_0().min_h_0().child(body)).children(self.notebooks_beside(view, width, cx)))
            .child(foot);
        div().flex().size_full().min_h_0().overflow_hidden().child(sidebar).child(content).into_any_element()
    }

    /// The note chosen in the home page's list, in full beside its rows: the text marked, what was written on it,
    /// then whose it is and where. Nothing is changed here; the way to where it is, is the button over it (as
    /// Enter and a second click on its row).
    fn notebooks_beside(&self, view: &Notebooks, width: f32, cx: &mut Context<Self>) -> Option<Div> {
        let chosen = view.at.as_ref()?;
        let one = view.held.get(chosen.place.0)?;
        let entry = one.entries.get(chosen.place.1)?;
        let wide = (width * BESIDE_SHARE).clamp(BESIDE_W.0, BESIDE_W.1).min(width - LIST_MIN).max(240.);
        let mut what = vec![kind_label(entry).to_string()];
        what.extend(page_label(entry));
        let go = ui::ghost_button("notebooks-go", Some("library"), (wide >= f32::from(text_px(BESIDE_WORDED_W))).then(|| t("到文献库里看").into()))
            .tooltip(ui::tip(t("打开它所在的文献库，停在这一处（Enter，或双击这一行）")))
            .on_click(self.on(Cmd::Notebook(Do::Go(one.library.clone(), entry.id.clone())), cx));
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(text_px(44.))
            .pl(px(16.))
            .pr(px(10.))
            .child(row_mark(entry))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(what.join(" · ")))
            .child(go)
            .child(ui::icon_action("notebooks-beside-close", "x", Theme::text_secondary(), t("收起（Esc）")).on_click(self.on(Cmd::Notebook(Do::Pick(None)), cx)));
        // The text marked stands behind a line of its mark's colour, as a quotation; what was written is plain.
        let bar = match entry.mark {
            Some(annotation::Kind::Highlight) => Theme::highlight_swatch(&entry.color),
            Some(annotation::Kind::Underline) => Theme::underline_mark(),
            _ => Theme::line_strong(),
        };
        let quote = (!chosen.quote.is_empty()).then(|| self.selectable(format!("notebooks-quote-{}-{}", one.library, entry.id), chosen.quote.clone(), cx).flex_none().pl(px(12.)).border_l_2().border_color(bar).line_height(relative(1.6)).when(!chosen.note.is_empty(), |d| d.text_color(Theme::text_secondary())));
        let note = (!chosen.note.is_empty()).then(|| self.selectable(format!("notebooks-note-{}-{}", one.library, entry.id), chosen.note.clone(), cx).flex_none().line_height(relative(1.6)));
        let paper = one.paper(&entry.paper_id);
        let title = paper.map(|paper| ui::one_line(&paper.title)).filter(|title| !title.is_empty()).unwrap_or_else(|| if paper.is_some() { t("未命名文献") } else { t("文献已不在库里") }.to_string());
        let mut by = paper.map(|paper| vec![crate::i18n::short_authors(paper), paper.year.map(|year| year.to_string()).unwrap_or_default(), ui::one_line(&paper.journal)]).unwrap_or_default();
        by.retain(|part| !part.is_empty());
        let whose = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(3.))
            .pt(px(6.))
            .text_size(text_px(12.))
            .text_color(Theme::text_tertiary())
            .child(div().text_size(text_px(13.)).text_color(Theme::text_secondary()).child(title))
            .when(!by.is_empty(), |d| d.child(by.join(" · ")))
            .child(format!("{} · {}", one.name, when(&entry.at)));
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(wide))
                .min_h_0()
                .border_l_1()
                .border_color(Theme::line())
                .child(head)
                .child(div().id("notebooks-beside").flex().flex_col().flex_1().min_h_0().gap(px(12.)).px(px(16.)).pb(px(20.)).overflow_y_scroll().track_scroll(&view.beside).children(quote).children(note).child(whose)),
        )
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
        let beside = view.at.as_ref().map(|chosen| chosen.place);
        range
            .filter_map(|row| shown.get(row).and_then(|&place| view.held.get(place.0).and_then(|one| one.entries.get(place.1).map(|entry| (place, one, entry)))))
            .map(|(place, one, entry)| {
                let (library, id) = (one.library.clone(), entry.id.clone());
                note_row(SharedString::from(format!("notes-{}-{}", one.library, entry.id)), entry, Some(paper_line(one.paper(&entry.paper_id))), across.then(|| one.name.clone()), beside == Some(place), None)
                    // A click reads the note where the list is; the second click of two goes to its library.
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.run(Cmd::Notebook(if event.click_count() >= 2 { Do::Go(library.clone(), id.clone()) } else { Do::Pick(Some((library.clone(), id.clone()))) }), window, cx)))
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{Ticks, page_label, paper_line, removal, row_lines, status, stepped};
    use crate::context::Nav;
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
    fn the_keys_move_the_row_marked() {
        // Nothing marked yet: the first key begins at the top, End at the bottom.
        assert_eq!(stepped(Nav::Down, None, 5, 3), Some(0));
        assert_eq!(stepped(Nav::Up, None, 5, 3), Some(0));
        assert_eq!(stepped(Nav::Last, None, 5, 3), Some(4));
        assert_eq!(stepped(Nav::Down, Some(1), 5, 3), Some(2));
        assert_eq!(stepped(Nav::Up, Some(1), 5, 3), Some(0));
        assert_eq!(stepped(Nav::PageDown, Some(1), 5, 3), Some(4));
        assert_eq!(stepped(Nav::PageDown, Some(0), 9, 3), Some(3));
        assert_eq!(stepped(Nav::PageUp, Some(4), 9, 3), Some(1));
        assert_eq!(stepped(Nav::First, Some(4), 9, 3), Some(0));
        // At an end the key moves nothing, as do the keys that are not for a list, and any key in an empty one.
        assert_eq!(stepped(Nav::Down, Some(4), 5, 3), None);
        assert_eq!(stepped(Nav::Up, Some(0), 5, 3), None);
        assert_eq!(stepped(Nav::Left, Some(2), 5, 3), None);
        assert_eq!(stepped(Nav::Open, Some(2), 5, 3), None);
        assert_eq!(stepped(Nav::Down, None, 0, 3), None);
    }

    #[test]
    fn rows_are_ticked_one_by_one_and_by_the_stretch() {
        let rows: Vec<String> = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
        let held = |ticks: &Ticks| rows.iter().filter(|id| ticks.ids.contains(*id)).map(String::as_str).collect::<String>();
        let mut ticks = Ticks::default();
        ticks.tick(&rows, "b", None, false);
        ticks.tick(&rows, "d", None, true);
        assert_eq!(held(&ticks), "bcd");
        ticks.tick(&rows, "c", None, false);
        assert_eq!(held(&ticks), "bd");
        // Nothing ticked yet: the stretch begins at the row marked, or is the one row with none.
        let mut ticks = Ticks::default();
        ticks.tick(&rows, "d", Some("b"), true);
        assert_eq!(held(&ticks), "bcd");
        let mut ticks = Ticks::default();
        ticks.tick(&rows, "d", None, true);
        assert_eq!(held(&ticks), "d");
        // Shift with the arrows: out from a row and back over it, to its other side.
        let mut ticks = Ticks::default();
        for (from, to) in [(2, 3), (3, 4)] { ticks.sweep(&rows, from, to) }
        assert_eq!(held(&ticks), "cde");
        for (from, to) in [(4, 3), (3, 2), (2, 1)] { ticks.sweep(&rows, from, to) }
        assert_eq!(held(&ticks), "bc");
    }

    #[test]
    fn the_dialog_says_what_goes() {
        assert_eq!(removal([0, 2, 5, 3]), "高亮 5 条、下划线 3 条、批注 2 条会从 PDF 页面上去掉，写在上面的话一起删除。文献和 PDF 文件都不动。");
        assert_eq!(removal([2, 0, 0, 0]), "2 篇文献的「我的笔记」会清空。文献和 PDF 文件都不动。");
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
