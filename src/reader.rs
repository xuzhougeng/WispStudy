//! The window papers are read in apart from the library's (#194, #874): the PDF there, the library's window free for
//! the list, another paper's abstract or the conversation. The window holds the viewers and a strip over them;
//! everything a viewer does (marks, quotes, translations of a selection) goes to the library's window, which
//! made the viewer and keeps it (`Library::windows`), as it does for the PDF in its own panel.
//!
//! It is the reading window (`reading.rs`): every paper read apart is a tab of it, once there are two: a paper of
//! the library on show, a PDF handed over from outside, a paper of another library a conversation cites. Its tabs
//! are closed one by one, the window with the last. A tab moved out (移到单独窗口) is a window of the same kind
//! with that one paper, for a second screen.

use crate::app::{Cmd, Toast, Workspace};
use crate::i18n::t;
use crate::pdf::{PdfView, Zoom, ZoomTo};
use crate::shelve::Sat;
use crate::shortcuts::{ZoomFit, ZoomIn, ZoomOut};
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use wisp_core::page_color::PageColor;

// The keys of the reading window's tabs (`shortcuts::rebuild`): the one read is closed, the next and the one before.
actions!(reader, [CloseLeaf, NextLeaf, PrevLeaf]);

/// A paper read in the window: its viewer, and the library that keeps it.
pub struct Leaf {
    pub library: String,
    pub paper: String,
    pub title: SharedString,
    /// What its tab says (`reading::tab_label`): who and when before the title, which a tab cuts short.
    pub label: SharedString,
    /// The colour of the paper's library, which the window draws in whatever another window is at (`windows.rs`).
    pub accent: String,
    pub view: Entity<PdfView>,
    /// It is in no library yet (a conversation that is this one PDF, `shelve::read_alone`): 收进文献库 stands on the strip.
    pub loose: bool,
    /// How long it was in front of the person: read for long, it was no look (`glance`).
    sat: Sat,
}

impl Leaf {
    pub fn new(library: String, paper: String, (title, label): (SharedString, SharedString), accent: String, view: Entity<PdfView>, loose: bool) -> Self {
        Leaf { library, paper, title, label, accent, view, loose, sat: Sat::default() }
    }
}

/// A row of 收进文献库's menu: a library by id, its name and how many papers it holds.
pub type Shelf = (String, SharedString, SharedString);

/// The strip stays in opening order. A comparison only changes which leaves are on screen.
#[derive(Default)]
struct Tabs {
    on: usize,
    previous: Option<usize>,
    /// Left and right, one of them always `on`.
    pair: Option<[usize; 2]>,
}

#[derive(Clone, Copy)]
enum Side { Left, Right }

impl Tabs {
    fn turn(&mut self, to: usize) {
        if to == self.on { return }
        if let Some([left, right]) = &mut self.pair && to != *left && to != *right {
            if *left == self.on { *left = to } else { *right = to }
        }
        self.previous = Some(self.on);
        self.on = to;
    }

    /// A visible tab dragged across swaps sides. A third tab replaces only the side it lands on.
    fn split(&mut self, at: usize, side: Side) {
        let other = match self.pair {
            Some([left, right]) if at == left => right,
            Some([left, right]) if at == right => left,
            Some([left, right]) => match side { Side::Left => right, Side::Right => left },
            None if at != self.on => self.on,
            None => self.previous.unwrap_or(if at == 0 { 1 } else { at - 1 }),
        };
        self.pair = Some(match side { Side::Left => [at, other], Side::Right => [other, at] });
        self.turn(at);
    }

    /// Closing either half leaves the other in front, even with unrelated tabs after it.
    fn remove(&mut self, at: usize, remaining: usize) {
        let shift = |i: usize| if i > at { i - 1 } else { i };
        self.previous = self.previous.filter(|&i| i != at).map(shift);
        if let Some([left, right]) = self.pair && (left == at || right == at) {
            self.on = if left == at { right } else { left };
            self.pair = None;
        }
        self.pair = self.pair.map(|pair| pair.map(shift));
        self.on = shift(self.on).min(remaining - 1);
        self.previous = self.previous.filter(|&i| i != self.on);
    }
}

#[derive(Clone)]
struct TabDrag {
    view: EntityId,
    label: SharedString,
}

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().items_center().gap(px(6.)).h(text_px(28.)).max_w(px(240.)).px(px(10.))
            .rounded(px(6.)).bg(Theme::bg_body()).border_1().border_color(Theme::line_strong()).shadow(theme::shadow_panel())
            .child(ui::icon("columns-2", 14., Theme::accent()))
            .child(div().min_w_0().truncate().text_size(text_px(12.)).child(ui::one_line(&self.label)))
    }
}

pub struct Reader {
    workspace: WeakEntity<Workspace>,
    /// The papers read here, a tab each once there are two.
    leaves: Vec<Leaf>,
    tabs: Tabs,
    focus: FocusHandle,
    /// Scrolling with the middle button (`autoscroll.rs`).
    autoscroll: Entity<crate::autoscroll::Autoscroll>,
    /// 收进文献库's menu while it is open, under its button.
    shelves: Option<Vec<Shelf>>,
    shelve_at: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// A tab's menu while it is open (a right click on it): which tab, and where the pointer was.
    menu: Option<(usize, Point<Pixels>)>,
    /// What the library's window has to say of what was done here is said here.
    toast: Option<Toast>,
}

impl Reader {
    pub fn new(workspace: WeakEntity<Workspace>, leaf: Leaf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Closed by the person: the library's window lets the viewers go and keeps where each was read.
        let (closing, me, here) = (workspace.clone(), cx.weak_entity(), window.window_handle());
        window.on_window_should_close(cx, move |_, cx| {
            let leaves = me.update(cx, |reader, _| std::mem::take(&mut reader.leaves)).unwrap_or_default();
            closing.update(cx, |workspace, cx| {
                for leaf in leaves { workspace.paper_window_closed(&leaf.library, &leaf.paper, leaf.sat, cx) }
                workspace.reader_gone(here, cx);
            }).ok();
            true
        });
        // Moved or sized: the library's window keeps where, for the next start and the next such window (`frames.rs`).
        cx.observe_window_bounds(window, |this, window, cx| {
            let (frame, here) = (crate::frames::frame_of(window, cx), window.window_handle());
            this.workspace.update(cx, |workspace, cx| workspace.reader_moved(here, frame, cx)).ok();
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus);
        let autoscroll = crate::autoscroll::Autoscroll::new(window, cx);
        Reader { workspace, leaves: vec![leaf], tabs: Tabs::default(), focus, autoscroll, shelves: None, shelve_at: Default::default(), menu: None, toast: None }
    }

    fn at(&self, library: &str, paper: &str) -> Option<usize> {
        self.leaves.iter().position(|leaf| leaf.library == library && leaf.paper == paper)
    }

    /// Another viewer of a paper read here: its file was put in another's place, or taken off and another PDF of it is read (`Workspace::reopen_viewers`).
    pub(crate) fn show(&mut self, library: &str, paper: &str, view: Entity<PdfView>, cx: &mut Context<Self>) {
        if let Some(at) = self.at(library, paper) { self.leaves[at].view = view }
        cx.notify();
    }

    /// One more paper to read here: a tab after the others, and the one read.
    pub(crate) fn add(&mut self, leaf: Leaf, window: &mut Window, cx: &mut Context<Self>) {
        self.leaves.push(leaf);
        self.turn(self.leaves.len() - 1, window, cx);
    }

    /// The paper is read here already: its tab comes up.
    pub(crate) fn turn_to(&mut self, library: &str, paper: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(at) = self.at(library, paper) { self.turn(at, window, cx) }
    }

    pub(crate) fn turn(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if to >= self.leaves.len() { return }
        self.tabs.turn(to);
        self.focus_tab(window, cx);
    }

    fn focus_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.shelves, self.menu) = (None, None);
        window.set_window_title(&self.leaves[self.tabs.on].title);
        window.focus(&self.focus);
        cx.notify();
        // Which tab is read is kept for the next start (`Workspace::keep_session`), once this turn is over: the
        // library's window may be the one that asked for it.
        let workspace = self.workspace.clone();
        cx.defer(move |cx| { workspace.update(cx, |_, cx| cx.notify()).ok(); });
    }

    fn split(&mut self, at: usize, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaves.len() < 2 || at >= self.leaves.len() { return }
        self.tabs.split(at, side);
        self.focus_tab(window, cx);
    }

    fn unsplit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.pair = None;
        self.focus_tab(window, cx);
    }

    /// The tabs in their order, each by its library and paper, and which is read: what the next start opens again.
    pub(crate) fn tabs(&self) -> (Vec<(String, String)>, usize) {
        (self.leaves.iter().map(|leaf| (leaf.library.clone(), leaf.paper.clone())).collect(), self.tabs.on)
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.leaves.len() as isize;
        if count > 1 { self.turn((self.tabs.on as isize + by).rem_euclid(count) as usize, window, cx) }
    }

    /// A paper is where another was, in its tab: taken into a library, or put back out of one (`shelve.rs`). It was
    /// in front as long as the other was.
    pub(crate) fn replace(&mut self, library: &str, paper: &str, mut leaf: Leaf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.at(library, paper) else { return };
        leaf.sat = std::mem::take(&mut self.leaves[at].sat);
        self.leaves[at] = leaf;
        if at == self.tabs.on { window.set_window_title(&self.leaves[at].title) }
        cx.notify();
    }

    /// A paper leaves the window without the person closing it (shown in the library's window instead, its library
    /// removed): how long it was read here. The window goes with its last paper; the second says so.
    pub(crate) fn take(&mut self, library: &str, paper: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<(Sat, bool)> {
        let at = self.at(library, paper)?;
        let leaf = self.pull(at, window, cx);
        Some((leaf.sat, self.leaves.is_empty()))
    }

    fn pull(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> Leaf {
        let leaf = self.leaves.remove(at);
        (self.shelves, self.menu) = (None, None);
        if self.leaves.is_empty() {
            window.remove_window();
            return leaf;
        }
        self.tabs.remove(at, self.leaves.len());
        self.focus_tab(window, cx);
        leaf
    }

    /// A paper has another title (what was looked up for its file filled its record) or is in a library now.
    pub(crate) fn retitle(&mut self, library: &str, paper: &str, (title, label): (SharedString, SharedString), loose: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.at(library, paper) else { return };
        (self.leaves[at].title, self.leaves[at].label, self.leaves[at].loose) = (title, label, loose);
        if at == self.tabs.on { window.set_window_title(&self.leaves[at].title) }
        cx.notify();
    }

    /// Said here instead of in the library's window, and as long.
    pub(crate) fn say(&mut self, toast: Toast, cx: &mut Context<Self>) {
        let at = toast.at;
        let seconds = toast.seconds();
        self.toast = Some(toast);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(seconds)).await;
            this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|toast| toast.at == at) {
                    this.toast = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Something for the library's window to do, once this window's own turn is over: it may change this window in
    /// turn. What it says of it is said here.
    fn ask(&self, window: &Window, cx: &mut App, what: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static) {
        let (workspace, here) = (self.workspace.clone(), window.window_handle().downcast::<Reader>());
        cx.defer(move |cx| {
            let Some(workspace) = workspace.upgrade() else { return };
            let main = workspace.read(cx).main_window;
            main.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.speaking_in(here, |this| what(this, window, cx)))).ok();
        });
    }

    /// The tab's ×, the key, the middle button: the paper is no longer read here.
    pub(crate) fn close(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if at >= self.leaves.len() { return }
        let leaf = self.pull(at, window, cx);
        let (gone, here) = (self.leaves.is_empty(), window.window_handle());
        self.ask(window, cx, move |workspace, _, cx| {
            workspace.paper_window_closed(&leaf.library, &leaf.paper, leaf.sat, cx);
            if gone { workspace.reader_gone(here, cx) }
        });
    }

    /// The paper read goes to the library's window, where it is asked about.
    pub(crate) fn show_in_main(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_main(self.tabs.on, window, cx)
    }

    /// 主窗口, and 在主窗口打开 of a tab's menu: the paper of the tab `at` is read in the library's window instead.
    fn in_main(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(leaf) = self.leaves.get(at) else { return };
        let (library, paper) = (leaf.library.clone(), leaf.paper.clone());
        self.menu = None;
        self.ask(window, cx, move |workspace, window, cx| workspace.tab_to_main(&library, &paper, false, window, cx));
    }

    /// 移到单独窗口 of a tab's menu: the tab leaves this window for one of its own, its viewer as it is (the page,
    /// the size, what is selected), to stand beside this one or on another screen. The window's only paper has
    /// nowhere to go: it is in a window of its own already.
    pub(crate) fn apart(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaves.len() < 2 || at >= self.leaves.len() { return }
        let leaf = self.pull(at, window, cx);
        // Where this window stands: the new one opens clear of it.
        let from = (window.display(cx).map(|display| display.id()), crate::frames::frame_of(window, cx));
        self.ask(window, cx, move |workspace, _, cx| workspace.tab_apart(leaf, from, cx));
    }

    /// A right click on a tab: its menu, where the pointer is.
    pub(crate) fn open_menu(&mut self, at: usize, by: Point<Pixels>, cx: &mut Context<Self>) {
        if at >= self.leaves.len() { return }
        (self.menu, self.shelves) = (Some((at, by)), None);
        cx.notify();
    }

    /// 在访达中显示: the file read, by the library's window, which keeps it.
    pub(crate) fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(leaf) = self.leaves.get(self.tabs.on) else { return };
        let (library, file) = (leaf.library.clone(), leaf.view.read(cx).resource_id().to_string());
        self.ask(window, cx, move |workspace, _, cx| { workspace.in_library(&library, cx, |this, cx| this.reveal_file(&file, cx)); });
    }

    /// 收进文献库: its menu under the button, the libraries as the library's window orders them.
    pub(crate) fn shelve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shelves.take().is_some() { return cx.notify() }
        let shelves = self.workspace.upgrade().map(|workspace| workspace.read(cx).shelf_rows()).unwrap_or_default();
        // With no library yet there is one thing to do: make it one.
        if shelves.is_empty() { return self.shelve_into(None, window, cx) }
        self.shelves = Some(shelves);
        cx.notify();
    }

    /// A row of the menu: a library, or none for 新建文献库….
    pub(crate) fn shelve_into(&mut self, to: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.shelves = None;
        cx.notify();
        let Some(from) = self.leaves.get(self.tabs.on).filter(|leaf| leaf.loose).map(|leaf| leaf.library.clone()) else { return };
        self.ask(window, cx, move |workspace, window, cx| workspace.shelve_from_tab(from, to, window, cx));
    }

    /// The libraries of the menu, for a scripted run that chooses one by its name.
    #[cfg(debug_assertions)]
    pub(crate) fn shelf_named(&self, name: &str) -> Option<String> {
        self.shelves.as_ref()?.iter().find(|(_, shelf, _)| shelf.as_ref() == name).map(|(id, ..)| id.clone())
    }

    /// The viewer of the tab read, for a scripted run that selects, marks or quotes in it.
    #[cfg(debug_assertions)]
    pub(crate) fn viewer(&self) -> Option<Entity<PdfView>> {
        self.leaves.get(self.tabs.on).map(|leaf| leaf.view.clone())
    }

    /// The button of what is being said here, pressed by a scripted run.
    #[cfg(debug_assertions)]
    pub(crate) fn press_toast(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, cmd)) = self.toast.take().and_then(|toast| toast.action) else { return };
        self.ask(window, cx, move |workspace, window, cx| workspace.run(cmd, window, cx));
        cx.notify();
    }

    /// The tab read was in front for so many minutes more, for a scripted run.
    #[cfg(debug_assertions)]
    pub(crate) fn sat_add(&mut self, minutes: u64) {
        if let Some(leaf) = self.leaves.get_mut(self.tabs.on) { leaf.sat.add(minutes) }
    }

    /// The tabs as a line, for a scripted run: each as its tab says it, the one read starred, one in no library in brackets, and what is being said.
    #[cfg(debug_assertions)]
    pub(crate) fn said(&self, cx: &App) -> String {
        let tabs: Vec<String> = self.leaves.iter().enumerate().map(|(at, leaf)| format!("{}{}{}{}", if at == self.tabs.on { "*" } else { "" }, if leaf.loose { "[" } else { "" }, leaf.label, if leaf.loose { "]" } else { "" })).collect();
        let pair = self.tabs.pair.map_or(String::new(), |[left, right]| {
            let place = |at: usize| {
                let pdf = self.leaves[at].view.read(cx);
                format!("p{} {:.0}%", pdf.current_page(), pdf.percent())
            };
            format!(" | split: {left}, {right} ({} / {})", place(left), place(right))
        });
        format!("{}{pair} | toast: {} | menu: {}", tabs.join(" | "), self.toast.as_ref().map_or("-".into(), |toast| toast.message.to_string()), self.shelves.as_ref().map_or("-".into(), |shelves| shelves.iter().map(|(_, name, _)| name.to_string()).collect::<Vec<_>>().join(", ")))
    }

    fn zoom(&mut self, to: ZoomTo, cx: &mut Context<Self>) {
        if let Some(leaf) = self.leaves.get(self.tabs.on) { leaf.view.update(cx, |pdf, cx| pdf.zoom_to(to, cx)) }
        cx.notify();
    }

    /// The tabs, in the window's title bar once there are two: each a paper by who wrote it and when, then its title
    /// (a tab is narrow, and the titles of one library begin alike), the one read marked, a × on it and on the one
    /// under the pointer. A right click is the tab's menu.
    fn render_tabs(&self, cx: &mut Context<Self>) -> Div {
        div().flex_1().min_w_0().h_full().flex().items_center().gap(px(2.)).overflow_hidden().children(self.leaves.iter().enumerate().map(|(at, leaf)| {
            let on = at == self.tabs.on;
            let side = self.tabs.pair.and_then(|pair| pair.iter().position(|&i| i == at));
            div()
                .id(("reader-tab", at))
                .group("reader-tab")
                .occlude()
                .flex_1()
                .min_w(px(44.))
                .max_w(px(220.))
                .h(text_px(26.))
                .pl(px(10.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(on, |d| d.bg(Theme::hover()).text_color(Theme::text()).font_weight(FontWeight::MEDIUM))
                .when(!on, |d| d.text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover())))
                .tooltip(ui::tip(leaf.title.to_string()))
                .on_drag(TabDrag { view: leaf.view.entity_id(), label: leaf.label.clone() }, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.turn(at, window, cx)))
                .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close(at, window, cx);
                }))
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_menu(at, ev.position, cx);
                }))
                .when_some(side, |d, side| d.child(ui::icon(if side == 0 { "panel-left" } else { "panel-right" }, 14., if on { Theme::accent() } else { Theme::text_secondary() })))
                .child(div().flex_1().min_w_0().truncate().child(ui::one_line(&leaf.label)))
                .child(
                    div()
                        .id(("reader-tab-close", at))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .rounded(px(4.))
                        .when(!on, |d| d.invisible().group_hover("reader-tab", |s| s.visible()))
                        .hover(|s| s.bg(Theme::hover()))
                        .child(ui::icon("x", 12., Theme::text_tertiary()))
                        .tooltip(ui::tip(tf!("关闭这个标签 {}", "Close this tab {}", crate::shortcuts::pretty(CLOSE_KEY)).trim_end().to_string()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close(at, window, cx);
                        })),
                )
        }))
    }

    /// These two hitboxes sit above the pages without occluding them. A press makes the side
    /// current before the viewer handles the same press (text selection, focus, scrolling).
    fn drop_half(&self, side: Side, cx: &mut Context<Self>) -> Div {
        let (index, group, sign, hint) = match side {
            Side::Left => (0, "reader-left", "reader-left-hint", t("松开，在左侧分屏")),
            Side::Right => (1, "reader-right", "reader-right-hint", t("松开，在右侧分屏")),
        };
        div().group(group).flex_1().min_w_0().h_full().relative()
            .when_some(self.tabs.pair, |d, pair| {
                let at = pair[index];
                if self.tabs.on == at {
                    d.child(div().absolute().top_0().left_0().right_0().h(px(2.)).bg(Theme::accent()))
                } else {
                    let activate = move |this: &mut Self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>| this.turn(at, window, cx);
                    d.on_mouse_down(MouseButton::Left, cx.listener(activate))
                        .on_mouse_down(MouseButton::Middle, cx.listener(activate))
                        .on_mouse_down(MouseButton::Right, cx.listener(activate))
                }
            })
            .on_drop(cx.listener(move |this, drag: &TabDrag, window, cx| {
                if let Some(at) = this.leaves.iter().position(|leaf| leaf.view.entity_id() == drag.view) {
                    this.split(at, side, window, cx);
                }
            }))
            .child(div().group(sign).absolute().inset(px(5.)).flex().items_center().justify_center()
                .border_2().border_color(Theme::accent()).rounded(px(8.)).bg(Theme::accent().opacity(0.1))
                .invisible().group_drag_over::<TabDrag>(group, |style| style.visible())
                .child(div().flex().items_center().gap(px(6.)).rounded(px(8.)).px(px(12.)).py(px(7.))
                    .bg(Theme::bg_body()).text_color(Theme::accent()).shadow(theme::shadow_panel())
                    .child(ui::icon("columns-2", 16., Theme::accent())).child(hint)))
    }

    /// A tab's menu, where it was clicked: out of this window into one of its own, to the library's window, closed.
    fn render_tab_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (at, by) = self.menu.filter(|(at, _)| *at < self.leaves.len())?;
        let row = |id: &'static str, label: &str, what: fn(&mut Self, usize, &mut Window, &mut Context<Self>), cx: &mut Context<Self>| {
            ui::menu_row(id, label.to_string(), false, None).on_click(cx.listener(move |this, _, window, cx| {
                this.menu = None;
                cx.notify();
                what(this, at, window, cx)
            })).into_any_element()
        };
        let mut rows = vec![
            row("reader-tab-left", t("在左侧分屏"), |this, at, window, cx| this.split(at, Side::Left, window, cx), cx),
            row("reader-tab-right", t("在右侧分屏"), |this, at, window, cx| this.split(at, Side::Right, window, cx), cx),
        ];
        if self.tabs.pair.is_some() {
            rows.push(row("reader-tab-unsplit", t("退出分屏"), |this, _, window, cx| this.unsplit(window, cx), cx));
        }
        rows.extend([
            div().flex_none().h(px(1.)).mx(px(6.)).my(px(4.)).bg(Theme::line()).into_any_element(),
            row("reader-tab-apart", t("移到单独窗口"), Self::apart, cx),
            row("reader-tab-main", t("在主窗口打开"), Self::in_main, cx),
            div().flex_none().h(px(1.)).mx(px(6.)).my(px(4.)).bg(Theme::line()).into_any_element(),
            row("reader-tab-shut", t("关闭标签"), Self::close, cx),
        ]);
        let close = |this: &mut Self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>| {
            this.menu = None;
            cx.notify();
        };
        Some(
            div()
                .id("reader-tab-menu-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(close))
                .on_mouse_down(MouseButton::Right, cx.listener(close))
                .child(anchored().anchor(Corner::TopLeft).position(by).snap_to_window_with_margin(px(8.)).child(ui::popover().id("reader-tab-menu").on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(rows)))
                .into_any_element(),
        )
    }

    /// 收进文献库's menu, under its button: the libraries, and 新建文献库… after a line.
    fn render_shelves(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shelves = self.shelves.as_ref()?;
        let mut rows: Vec<AnyElement> = shelves.iter().enumerate().map(|(at, (id, name, count))| {
            let to = id.clone();
            ui::menu_row(("reader-shelf", at), name.clone(), false, Some(count.clone())).on_click(cx.listener(move |this, _, window, cx| this.shelve_into(Some(to.clone()), window, cx))).into_any_element()
        }).collect();
        rows.push(div().flex_none().h(px(1.)).mx(px(6.)).my(px(4.)).bg(Theme::line()).into_any_element());
        rows.push(ui::menu_row("reader-shelf-new", t("新建文献库…"), false, None).on_click(cx.listener(|this, _, window, cx| this.shelve_into(None, window, cx))).into_any_element());
        let by = self.shelve_at.get().unwrap_or_else(|| Bounds::new(point(window.viewport_size().width - px(200.), px(8.)), size(px(1.), px(28.))));
        let close = |this: &mut Self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>| {
            this.shelves = None;
            cx.notify();
        };
        Some(
            div()
                .id("reader-menu-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(close))
                .on_mouse_down(MouseButton::Right, cx.listener(close))
                .child(anchored().anchor(Corner::TopRight).position(point(by.right(), by.bottom() + px(4.))).snap_to_window_with_margin(px(8.)).child(ui::popover().id("reader-menu").max_h(px(520.)).overflow_y_scroll().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(rows)))
                .into_any_element(),
        )
    }

    /// As the library's window says it (`render_toast`); its buttons are done there.
    fn render_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        if let crate::app::ToastKind::Passage(view) = toast.kind && self.leaves.get(self.tabs.on)?.view.entity_id() != view { return None }
        let (mark, color) = toast.mark();
        let button = |id: &'static str, (label, cmd): (SharedString, Cmd), cx: &mut Context<Self>| {
            div().id(id).flex_none().px(px(8.)).py(px(2.)).rounded(px(6.)).cursor_pointer().text_color(Theme::accent()).font_weight(FontWeight::MEDIUM).hover(|s| s.bg(Theme::hover())).child(label).on_click(cx.listener(move |this, _, window, cx| {
                this.toast = None;
                cx.notify();
                let cmd = cmd.clone();
                this.ask(window, cx, move |workspace, window, cx| workspace.run(cmd, window, cx));
            }))
        };
        Some(
            div()
                .absolute()
                .top(px(ui::strip_h() + 12.))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .occlude()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .max_w(px(560.))
                        .mx(px(16.))
                        .px(px(14.))
                        .py(px(9.))
                        .rounded(px(10.))
                        .bg(Theme::bg_body())
                        .border_1()
                        .border_color(Theme::line())
                        .shadow(theme::shadow_panel())
                        .child(ui::icon(mark, 14., color))
                        .child(div().min_w_0().child(toast.message.clone()))
                        .when_some(toast.action.clone(), |d, action| d.child(button("reader-toast-action", action, cx).ml(px(4.))))
                        .when_some(toast.also.clone(), |d, also| d.child(button("reader-toast-also", also, cx))),
                )
                .into_any_element(),
        )
    }
}

/// The key that closes the tab read, as `shortcuts::rebuild` binds it.
pub const CLOSE_KEY: &str = "secondary-w";

impl Render for Reader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The colour of the library of the paper read: of the tab in front, in the reading window.
        if let Some(leaf) = self.leaves.get(self.tabs.on) { theme::set_accent(&leaf.accent) }
        let width = f32::from(window.viewport_size().width);
        let in_front = window.is_window_active();
        let now = Instant::now();
        let pane_width = if self.tabs.pair.is_some() { (width - 1.) / 2. } else { width };
        for (at, leaf) in self.leaves.iter_mut().enumerate() {
            let visible = at == self.tabs.on || self.tabs.pair.is_some_and(|pair| pair.contains(&at));
            leaf.sat.note(now, visible && in_front);
            if visible { leaf.view.update(cx, |pdf, _| pdf.set_width(pane_width)) }
        }
        let Some(leaf) = self.leaves.get(self.tabs.on) else { return div().id("reader").size_full().bg(Theme::bg_body()) };
        let (view, loose) = (leaf.view.clone(), leaf.loose);
        let (page, count, percent, zoom, contents, overview, finding, turned, trimmed) = { let view = view.read(cx); (view.current_page(), view.page_count(), view.percent(), view.zoom(), view.contents_open(), view.overview_open(), view.finding(), view.page_turned(), view.trimmed()) };
        // Asked of the pages: the workspace may be in the middle of its own update while this window is drawn.
        let color = view.read(cx).color();
        let find_tip = if finding { t("收起查找").to_string() } else { tf!("在 PDF 里查找 {}", "Find in PDF {}", crate::shortcuts::shown("search", cx)).trim_end().to_string() };
        let many = self.leaves.len() > 1;
        // The tabs, once there are two, have the window's title bar to themselves: sharing it with the tools left each
        // of five tabs the width of a word. The paper read and the tools are then a row under them.
        let tabs = many.then(|| {
            ui::title_strip().h(px(ui::TITLE_H))
                .pl(px(12. + ui::traffic_lights_width()))
                .pr(px(if cfg!(target_os = "windows") { 3. * ui::CONTROL_W + 8. } else { 12. }))
                .text_size(text_px(12.))
                .child(self.render_tabs(cx))
                .when(self.tabs.pair.is_some(), |d| d.child(
                    ui::ghost_button("reader-unsplit", Some("columns-2"), (width >= 640.).then(|| t("退出分屏").into()))
                        .occlude().tooltip(ui::tip(t("退出分屏")))
                        .on_click(cx.listener(|this, _, window, cx| this.unsplit(window, cx)))
                ))
        });
        let head = div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(ui::one_line(&self.leaves[self.tabs.on].title));
        let tool = |id: &'static str, icon: &'static str| ui::ghost_button(id, Some(icon), None).h(text_px(24.)).min_w(px(24.)).occlude();
        let on = |to: ZoomTo| cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.zoom(to, cx));
        let pdf = |f: fn(&mut PdfView, &mut Window, &mut Context<PdfView>)| cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| if let Some(leaf) = this.leaves.get(this.tabs.on) { leaf.view.update(cx, |pdf, cx| f(pdf, window, cx)) });
        let back = ui::ghost_button("reader-main", Some("app-window"), Some(t("主窗口").into())).tooltip(ui::tip(t("在主窗口里打开这篇：向助手提问，用上全部工具")));
        let shelve_at = self.shelve_at.clone();
        // Over the pages, a strip that is the window's title bar (under the tabs, a row of the window): the paper, where it is read, its size, and the way to the library's window.
        let strip = if many { div().flex().flex_none().items_center().w_full().h(px(ui::TITLE_H)).px(px(12.)) } else { ui::title_strip().pl(px(12. + ui::traffic_lights_width())).pr(px(if cfg!(target_os = "windows") { 3. * ui::CONTROL_W + 8. } else { 12. })) };
        let strip = strip
            .gap(px(8.))
            .border_b_1()
            .border_color(Theme::line())
            .text_size(text_px(12.))
            .text_color(Theme::text_tertiary())
            .child(head)
            .when(count > 0, |d| {
                d.child(ui::ghost_button(if contents { "reader-contents-close" } else { "reader-contents" }, None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon("list", 14., if contents { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(if contents { t("收起目录") } else { t("目录") })).on_click(pdf(|view, _, cx| view.toggle_contents(cx))))
                    .child(ui::ghost_button(if finding { "reader-find-close" } else { "reader-find" }, None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon("search", 14., if finding { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(find_tip)).on_click(cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| if let Some(leaf) = this.leaves.get(this.tabs.on) { leaf.view.update(cx, |pdf, cx| pdf.show_finder(!finding, window, cx)) })))
                    .child(ui::ghost_button("reader-overview", None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon("layout-grid", 14., if overview { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(t("页面总览"))).on_click(pdf(|view, _, cx| view.toggle_overview(cx))))
                    .child(div().flex_none().child(tf!("{page} / {count} 页", "{page} / {count} pages")))
                    .child(tool("reader-zoom-out", "minus").on_click(on(ZoomTo::Out)))
                    .child(ui::ghost_button("reader-zoom", None, Some(format!("{}%", percent.round()).into())).h(text_px(24.)).px(px(6.)).text_size(text_px(12.)).occlude().tooltip(ui::tip(t("适应宽度"))).on_click(on(ZoomTo::Set(Zoom::FitWidth))))
                    .child(tool("reader-zoom-in", "plus").on_click(on(ZoomTo::In)))
                    .child(ui::ghost_button("reader-zoom-page", None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon("scan", 16., if zoom == Zoom::FitPage { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(t("适应整页"))).on_click(on(ZoomTo::Set(Zoom::FitPage))))
                    .child(ui::ghost_button("reader-trim", None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon("crop", 16., if trimmed { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(t("裁去白边：不显示页面四周的空白，正文更大"))).on_click(cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| { let _ = this.workspace.update(cx, |workspace, cx| workspace.set_trim(!trimmed, cx)); })))
                    .child(ui::ghost_button("reader-color", None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon("palette", 16., if color == PageColor::Plain { Theme::text_secondary() } else { Theme::accent() })).tooltip(ui::tip(tf!("页面颜色：{}。点一下换下一种", "Page color: {}. Click for the next one", t(color.name())))).on_click(cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| { let _ = this.workspace.update(cx, |workspace, cx| workspace.next_page_color(cx)); })))
                    .child(ui::ghost_button("reader-turn", None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon("rotate-cw-square", 16., if turned { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(if turned { t("本页已旋转：再点继续顺时针旋转，转满一圈复原") } else { t("顺时针旋转本页") })).on_click(pdf(|view, _, cx| view.turn_page(None, cx))))
            })
            // Where the file lies, a PDF that cannot be read among them.
            .child(ui::ghost_button("reader-reveal", None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon("folder-open", 16., Theme::text_secondary())).tooltip(ui::tip(ui::reveal_label())).on_click(cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| this.reveal(window, cx))))
            // In no library yet: taken into one from here, and read on in this tab.
            .when(loose, |d| {
                d.child(ui::ghost_button("reader-shelve", Some("book-plus"), None).h(text_px(24.)).min_w(px(24.)).relative().occlude().tooltip(ui::tip(t("收进文献库：标注和读到的位置都带着，在这里接着读"))).on_click(cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| this.shelve(window, cx)))
                    .child(canvas(move |bounds, _, _| shelve_at.set(Some(bounds)), |_, _, _, _| {}).absolute().top_0().left_0().size_full()))
            })
            // To the library's window, with this paper open there.
            .child(back.h(text_px(24.)).px(px(6.)).text_size(text_px(12.)).occlude().on_click(cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| this.show_in_main(window, cx))));
        div()
            .id("reader")
            .key_context("Reader")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(ZoomTo::In, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(ZoomTo::Out, cx)))
            .on_action(cx.listener(|this, _: &ZoomFit, _, cx| this.zoom(ZoomTo::Set(Zoom::FitWidth), cx)))
            // The search key anywhere in the window: the viewer hears it itself once it has the keyboard.
            .on_action(cx.listener(|this, _: &crate::pdf::FindInPdf, window, cx| if let Some(leaf) = this.leaves.get(this.tabs.on) { leaf.view.update(cx, |pdf, cx| pdf.show_finder(true, window, cx)) }))
            // The tabs' keys. With one paper the key that closes a tab closes the window.
            .on_action(cx.listener(|this, _: &CloseLeaf, window, cx| this.close(this.tabs.on, window, cx)))
            .on_action(cx.listener(|this, _: &NextLeaf, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PrevLeaf, window, cx| this.step(-1, window, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(Theme::bg_body())
            .font(theme::ui_font())
            .text_size(text_px(13.))
            .line_height(text_px(20.))
            .text_color(Theme::text())
            .child(crate::autoscroll::Autoscroll::ear(&self.autoscroll))
            .children(tabs)
            .child(strip)
            .child(div().relative().flex().flex_1().min_w_0().min_h_0()
                .map(|d| if let Some([left, right]) = self.tabs.pair {
                    let pane = |at: usize| div().flex_1().min_w_0().h_full().overflow_hidden().child(self.leaves[at].view.clone());
                    d.child(pane(left)).child(div().flex_none().w(px(1.)).h_full().bg(Theme::line_strong())).child(pane(right))
                } else {
                    d.child(view)
                })
                .when(many, |d| d.child(div().absolute().inset_0().flex()
                    .child(self.drop_half(Side::Left, cx)).child(self.drop_half(Side::Right, cx)))))
            .children(self.render_shelves(window, cx))
            .children(self.render_tab_menu(cx))
            .children(self.render_toast(cx))
            .child(self.autoscroll.clone())
            .children(ui::window_controls(window))
    }
}

/// What a window of papers is opened with: the reading window, and one a tab was moved out to (`reading.rs`).
pub(crate) fn reader_options(title: SharedString, bounds: WindowBounds, display_id: Option<DisplayId>, focus: bool) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        app_id: Some(crate::APP_ID.into()),
        titlebar: Some(TitlebarOptions { title: Some(title), appears_transparent: ui::custom_titlebar(), traffic_light_position: Some(point(px(14.), px(11.))) }),
        window_min_size: Some(size(px(crate::frames::READER_LEAST.0 as f32), px(crate::frames::READER_LEAST.1 as f32))),
        // A scripted debug start must not take the keyboard from whatever the user is doing.
        focus: focus && wisp_core::settings::env("DEV").is_none(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{Side, Tabs};

    #[test]
    fn drag_a_background_tab_or_the_current_one() {
        let mut tabs = Tabs::default();
        tabs.turn(2);
        tabs.split(1, Side::Left);
        assert_eq!((tabs.on, tabs.pair), (1, Some([1, 2])));
        tabs.pair = None;
        tabs.split(1, Side::Right);
        assert_eq!(tabs.pair, Some([2, 1]));
        let mut first = Tabs::default();
        first.split(0, Side::Right);
        assert_eq!(first.pair, Some([1, 0]));
    }

    #[test]
    fn turning_and_dropping_replace_only_the_intended_half() {
        let mut tabs = Tabs::default();
        tabs.split(1, Side::Right);
        tabs.turn(0);
        assert_eq!((tabs.on, tabs.pair), (0, Some([0, 1])));
        tabs.turn(2);
        assert_eq!(tabs.pair, Some([2, 1]));
        tabs.split(0, Side::Right);
        assert_eq!((tabs.on, tabs.pair), (0, Some([2, 0])));
        tabs.split(2, Side::Right);
        assert_eq!((tabs.on, tabs.pair), (2, Some([0, 2])));
    }

    #[test]
    fn removing_tabs_keeps_indices_and_the_surviving_document() {
        let mut tabs = Tabs::default();
        tabs.turn(3);
        tabs.split(1, Side::Left);
        tabs.remove(0, 3);
        assert_eq!((tabs.on, tabs.pair), (0, Some([0, 2])));
        tabs.remove(0, 2);
        assert_eq!((tabs.on, tabs.pair), (1, None));
        tabs.split(1, Side::Left);
        assert_eq!(tabs.pair, Some([1, 0]));
        tabs.remove(0, 1);
        assert_eq!((tabs.on, tabs.pair), (0, None));
    }
}
