//! What is about the manuscript on show, changed from its title over the outline: a click on the title opens a
//! card under it with the title, the manuscript's standing requirement (the same one 术语 shows, `glossary.rs`)
//! and the memories 写作 is given (写作时也带上, `memory.rs`). The title and the requirement are kept as they are
//! typed, as they are where else they are typed; a memory with Enter, or when the card is closed over it. The outline
//! itself shows two lines of the title, the whole of it on hover.
//!
//! The card is drawn in the menu's layer (`MenuKind::ManuscriptAbout`), so it closes as a menu does; its own
//! commands (`Cmd::About`) leave it open.

use crate::app::{Cmd, Library, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::menus::{MenuKind, MenuSide};
use crate::settings::SettingsPage;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::memory::{self, Memory, Scope};

/// How wide the card is, and the room around what it holds.
const WIDTH: f32 = 380.;
const PAD: f32 = 14.;
/// How many lines of the title the outline shows.
pub(crate) const TITLE_LINES: usize = 2;
/// How tall the requirement's field grows before it scrolls in itself.
const REQUIREMENT_HEIGHT: f32 = 132.;

/// What the card can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// A memory's words, in a field in its place.
    Edit(Scope, String),
    /// Leave a memory out of 写作: it stays a memory.
    Leave(Scope, String),
    /// The line typed under them, kept as a memory of the library that 写作 is given.
    Add,
    /// To 设置 › 记忆, where all of them are.
    Manage,
}

/// The card while it is open: its fields, and the memories as last read (never read while drawing).
pub struct About {
    /// The manuscript it is about: were another on show by now (this one removed elsewhere), nothing typed here is that one's.
    of: String,
    title: Entity<TextInput>,
    requirement: Entity<TextInput>,
    add: Entity<TextInput>,
    /// The memories 写作 is given, the person's first, and how many more are on that only conversations are given.
    memories: Vec<Memory>,
    others: usize,
    editing: Option<(Scope, String, Entity<TextInput>, Subscription)>,
    /// What had the keyboard before the card, given it back when the card closes.
    before: Option<FocusHandle>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// Of the memories that are on, those 写作 is given (the person's first, the earliest made first, as `memory::for_writing` gives
/// them), and how many are left for conversations alone.
fn for_card(mine: Vec<Memory>, library: Vec<Memory>) -> (Vec<Memory>, usize) {
    let (mut given, others): (Vec<Memory>, Vec<Memory>) = mine.into_iter().chain(library).filter(|memory| !memory.off && !memory.text.trim().is_empty()).partition(|memory| memory.writing);
    given.sort_by(|a, b| (a.scope == Scope::Library).cmp(&(b.scope == Scope::Library)).then_with(|| a.created_at.cmp(&b.created_at)).then_with(|| a.id.cmp(&b.id)));
    (given, others.len())
}

/// The title as the outline shows it: whole, or as much of it as `TITLE_LINES` lines of `width` hold with 「…」 at its end.
/// GPUI's own clamp cuts by the width of the lines put end to end: what wrapping at words leaves empty has the 「…」 on a line not drawn.
/// Kept for the next frame by what it is made of (`memo.rs`).
fn title_shown(title: &str, size: Pixels, width: f32, window: &Window) -> String {
    crate::memo!(TITLES: String, 16);
    let font = Font { weight: FontWeight::SEMIBOLD, ..window.text_style().font() };
    TITLES.with(|memo| memo.get(crate::memo::key((title, f32::from(size).to_bits(), width.to_bits(), &font.family)), || {
        fitted(title, |text| {
            let run = TextRun { len: text.len(), font: font.clone(), color: Theme::text(), background_color: None, underline: None, strikethrough: None };
            let lines = window.text_system().shape_text(text.to_string().into(), size, &[run], Some(px(width)), None);
            lines.map_or(0, |lines| lines.iter().map(|line| line.wrap_boundaries().len() + 1).sum::<usize>()) <= TITLE_LINES
        })
    }))
}

/// The text whole when it `fits`, else the longest beginning of it that does with 「…」 after it.
fn fitted(text: &str, fits: impl Fn(&str) -> bool) -> String {
    if text.is_empty() || fits(text) { return text.to_string() }
    let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let with = |end: usize| format!("{}…", text[..end].trim_end());
    // A longer beginning never takes fewer lines: the last that fits is found by halves.
    let n = ends.partition_point(|&end| fits(&with(end)));
    with(ends[n.saturating_sub(1)])
}

impl Library {
    /// The memories of the card (`for_card`), read from the folder and the library.
    fn about_memories(&self, dir: &std::path::Path) -> (Vec<Memory>, usize) {
        for_card(memory::mine(dir), self.store.memories().unwrap_or_default())
    }
}

impl Workspace {
    /// The title over the outline was clicked: the card under it, with the keyboard in the title's field.
    fn about_open(&mut self, from: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.memory_dir();
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(manuscript) = lib.writing.current() else { return };
        let of = manuscript.id.clone();
        let (memories, others) = lib.about_memories(&dir);
        // A title is one line however it is typed; the field shows all of it.
        let title = cx.new(|cx| {
            let mut input = TextInput::new("输入稿件题目…", cx).multiline(1).with_text(&manuscript.title);
            input.submit_on_enter = true;
            input
        });
        let requirement = cx.new(|cx| {
            let mut input = TextInput::new("例如：美式拼写；第一人称用 we；数字和单位按 Nature 的习惯", cx).multiline(2).with_text(&manuscript.requirement);
            input.follow = Some(ScrollHandle::new());
            input
        });
        let add = cx.new(|cx| TextInput::new("加一条，例如：数字和单位之间留一个空格", cx));
        let subscriptions = vec![
            cx.subscribe_in(&title, window, |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Changed if this.about_here() => {
                    let typed = input.read(cx).text().replace(['\n', '\r'], " ");
                    this.write_title_typed(typed.clone(), cx);
                    // The field in the manuscript's bar says the same.
                    if let Some(lib) = this.lib.as_ref() { lib.writing.title.update(cx, |input, cx| input.absorb(&typed, cx)) }
                }
                InputEvent::Submit => this.about_close(window, cx),
                _ => {}
            }),
            cx.subscribe(&requirement, |this, input, event: &InputEvent, cx| {
                if *event != InputEvent::Changed || !this.about_here() { return }
                let typed = input.read(cx).text().to_string();
                this.requirement_typed(typed.clone(), cx);
                if let Some(lib) = this.lib.as_ref() { lib.glossary.requirement.update(cx, |input, cx| input.absorb(&typed, cx)) }
            }),
            cx.subscribe_in(&add, window, |this, _, event: &InputEvent, window, cx| if *event == InputEvent::Submit { this.run_about(Do::Add, window, cx) }),
        ];
        let before = window.focused(cx);
        title.read(cx).focus(window);
        if let Some(lib) = self.lib.as_mut() { lib.writing.about = Some(About { of, title, requirement, add, memories, others, editing: None, before, scroll: ScrollHandle::new(), _subscriptions: subscriptions }) }
        self.menu = None;
        self.open_menu(MenuKind::ManuscriptAbout, from.origin, cx);
        if let Some(menu) = self.menu.as_mut() { menu.from = Some((from, MenuSide::Below)) }
    }

    /// The card closed, however it was: a memory's words still in their field are kept, and the keyboard goes back.
    pub(crate) fn about_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lib.as_ref().is_none_or(|lib| lib.writing.about.is_none()) { return }
        self.about_save(window, cx);
        self.menu = None;
        if let Some(about) = self.lib.as_mut().and_then(|lib| lib.writing.about.take()) && let Some(before) = about.before { window.focus(&before) }
        cx.notify();
    }

    /// Whether the manuscript the card is about is the one on show.
    fn about_here(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.writing.about.as_ref().is_some_and(|about| about.of == lib.writing.manuscript))
    }

    fn about_mut(&mut self) -> Option<&mut About> {
        self.lib.as_mut()?.writing.about.as_mut()
    }

    /// The memories read again after one changed.
    fn about_tend(&mut self, cx: &mut Context<Self>) {
        let dir = self.memory_dir();
        let Some(lib) = self.lib.as_mut() else { return };
        let read = lib.about_memories(&dir);
        if let Some(about) = lib.writing.about.as_mut() { (about.memories, about.others) = read }
        cx.notify();
    }

    /// The words of the memory being changed, kept; emptied, they are left as they were.
    fn about_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(about) = self.about_mut() else { return };
        let Some((scope, id, input, _)) = about.editing.take() else { return };
        about.add.read(cx).focus(window);
        let text = input.read(cx).text().trim().to_string();
        let same = about.memories.iter().any(|memory| memory.scope == scope && memory.id == id && memory.text == text);
        if !text.is_empty() && !same { self.memory_reword(scope, &id, &text, cx); }
        self.about_tend(cx);
    }

    pub(crate) fn run_about(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Edit(scope, id) => {
                self.about_save(window, cx);
                let Some(text) = self.about_mut().and_then(|about| about.memories.iter().find(|memory| memory.scope == scope && memory.id == id)).map(|memory| memory.text.clone()) else { return };
                let input = cx.new(|cx| {
                    let mut input = TextInput::new("一句以后照做的话", cx).multiline(1).with_text(&text);
                    input.submit_on_enter = true;
                    // Esc leaves the memory as it was, and the card open.
                    input.choosing = true;
                    input
                });
                let typed = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Submit => this.about_save(window, cx),
                    InputEvent::Cancel => {
                        if let Some(about) = this.about_mut() {
                            about.editing = None;
                            about.add.read(cx).focus(window);
                        }
                        cx.notify();
                    }
                    _ => {}
                });
                input.read(cx).focus(window);
                if let Some(about) = self.about_mut() { about.editing = Some((scope, id, input, typed)) }
            }
            Do::Leave(scope, id) => {
                self.about_save(window, cx);
                self.memory_change(crate::memory::Do::Writing(scope, id, false), cx);
                self.about_tend(cx);
            }
            Do::Add => {
                let Some(input) = self.about_mut().map(|about| about.add.clone()) else { return };
                let text = input.read(cx).text().trim().to_string();
                if text.is_empty() { return }
                if self.keep_memory(&text, Scope::Library, None, true, cx) { input.update(cx, |input, cx| input.set_text("", cx)) }
                self.about_tend(cx);
            }
            Do::Manage => {
                self.about_close(window, cx);
                self.run(Cmd::OpenSettings(SettingsPage::Memory), window, cx);
            }
        }
        cx.notify();
    }

    /// The manuscript's title over the outline, two lines of it at most: a click opens the card, and held it carries the
    /// outline to another place in the row. The whole title is said on hover when it does not fit.
    pub(crate) fn render_outline_title(&self, title: &str, width: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (size, line) = (text_px(15.), text_px(21.));
        let shown = title_shown(title, size, width - 16., window);
        let cut = shown != title;
        let open = self.menu.as_ref().is_some_and(|menu| menu.kind == MenuKind::ManuscriptAbout);
        self.held_by(div().id("outline-title"), crate::carry::Held::Pane("outline"), false, cx)
            .w(px(width))
            .px(px(8.))
            .py(px(3.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(open, |d| d.bg(Theme::hover()))
            .hover(|s| s.bg(Theme::hover()))
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                // Let go after it carried the outline along: that was no click.
                if let ClickEvent::Mouse(mouse) = event && wisp_core::floating::is_drag((f32::from(mouse.up.position.x - mouse.down.position.x), f32::from(mouse.up.position.y - mouse.down.position.y))) { return }
                this.about_open(event.bounds(), window, cx);
            }))
            .when(cut, |d| d.tooltip(ui::tip(title.to_string())))
            .child(div().w_full().text_size(size).line_height(line).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(shown))
            .into_any_element()
    }

    /// The card under the title, in the menu's layer.
    pub(crate) fn render_about_layer(&self, from: Option<(Bounds<Pixels>, MenuSide)>, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let about = self.lib.as_ref()?.writing.about.as_ref()?;
        // Widths in pixels: a field under a share of a width is measured at another than it is drawn.
        let inner = WIDTH - 2. * PAD - 2.;
        let heading = |text: &'static str| div().text_size(text_px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(t(text));
        let quiet = |text: &str| div().text_size(text_px(11.)).line_height(text_px(16.)).text_color(Theme::text_tertiary()).child(text.to_string());
        let part = || div().flex().flex_col().flex_none().w(px(inner)).gap(px(6.));
        let rows: Vec<AnyElement> = about.memories.iter().enumerate().map(|(n, memory)| {
            if let Some((_, _, input, _)) = about.editing.as_ref().filter(|(scope, id, ..)| *scope == memory.scope && *id == memory.id) {
                return div().w(px(inner)).child(ui::field(input, window, cx)).into_any_element();
            }
            let (scope, id) = (memory.scope, memory.id.clone());
            div()
                .id(("about-memory", n))
                .group("about-memory")
                .flex()
                .items_start()
                .gap(px(8.))
                .w(px(inner + 12.))
                .mx(px(-6.))
                .px(px(6.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(Theme::hover()))
                .on_click(self.on(Cmd::About(Do::Edit(scope, id.clone())), cx))
                .child(div().flex_1().min_w_0().text_size(text_px(13.)).line_height(text_px(19.)).text_color(Theme::text()).child(memory.text.clone()))
                .child(div().flex_none().text_size(text_px(11.)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(if scope == Scope::Me { t("关于我") } else { t("这个文献库") }))
                .child(
                    div()
                        .id(("about-leave", n))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(text_px(19.))
                        .rounded(px(5.))
                        .invisible()
                        .group_hover("about-memory", |s| s.visible())
                        .hover(|s| s.bg(Theme::pressed()))
                        .tooltip(ui::tip(t("写作时不再带上。这条记忆还在，设置 › 记忆 里可以再勾上。")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            // Not the row under it as well.
                            cx.stop_propagation();
                            this.run(Cmd::About(Do::Leave(scope, id.clone())), window, cx);
                        }))
                        .child(ui::icon("x", 12., Theme::text_tertiary())),
                )
                .into_any_element()
        }).collect();
        let off = self.settings.memory_off;
        let manage = div().id("about-manage").flex_none().cursor_pointer().text_size(text_px(11.)).line_height(text_px(16.)).text_color(Theme::accent()).hover(|s| s.underline()).on_click(self.on(Cmd::About(Do::Manage), cx)).child(if off { t("在设置里打开") } else { t("管理记忆") });
        let memories = if off {
            part().child(heading("写作时带上的记忆")).child(quiet(t("记忆已关掉，写作时不带。"))).child(div().flex().child(manage))
        } else {
            let foot = div().flex().items_start().justify_between().gap(px(12.));
            part()
                .child(heading("写作时带上的记忆"))
                .children(rows)
                .child(ui::field(&about.add, window, cx))
                .child(quiet(t("按回车记下，这个文献库里的稿件都照做；只管这一份的，写进上面的要求。")))
                .child(if about.others > 0 { foot.child(quiet(&tf!("另有 {} 条只在对话里带上", "{} more for conversations only", about.others)).flex_1().min_w_0()) } else { foot }.child(manage))
        };
        let rule = || div().flex_none().h(px(1.)).bg(Theme::line());
        let tall = window.viewport_size().height;
        let card = ui::popover()
            .id("manuscript-about")
            .w(px(WIDTH))
            .max_w(px(WIDTH))
            .max_h(tall - px(16.))
            .overflow_y_scroll()
            .track_scroll(&about.scroll)
            .p(px(PAD))
            .gap(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(part().child(heading("题目")).child(ui::field(&about.title, window, cx)))
            .child(rule())
            .child(
                part()
                    .child(heading("这份稿件的要求"))
                    .child(ui::field_up_to("about-requirement", REQUIREMENT_HEIGHT, &about.requirement, window, cx))
                    .child(quiet(t("翻译、换个说法、润色和仿写这份稿件时都照这个来。"))),
            )
            .child(rule())
            .child(memories);
        // Under the title wherever that stands: the window's margin moves the card up when it is taller than what is left.
        let at = from.map_or(at, |(bounds, _)| point(bounds.left(), bounds.bottom() + px(4.)));
        let close = |this: &mut Self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>| this.about_close(window, cx);
        Some(
            div()
                .id("menu-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(close))
                .on_mouse_down(MouseButton::Right, cx.listener(close))
                .child(anchored().anchor(Corner::TopLeft).position(at).snap_to_window_with_margin(px(8.)).child(card))
                .into_any_element(),
        )
    }

    /// `about` opens the card, `about:title;<text>` / `about:requirement;<text>` type into it, `about:add;<text>` keeps a memory,
    /// `about:edit;<n>` / `about:leave;<n>` are a click on the n-th memory and on its ×, `about:type;<text>` fills the field that opened
    /// (`key:enter` keeps it), `about:close` closes it (`WISP_STUDY_DEV`).
    #[cfg(debug_assertions)]
    pub(crate) fn about_step(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (what, rest) = arg.split_once(';').unwrap_or((arg, ""));
        if what.is_empty() { return self.about_open(Bounds::new(point(px(10.), px(50.)), size(px(204.), px(48.))), window, cx) }
        if what == "close" { return self.about_close(window, cx) }
        let Some(about) = self.about_mut() else { return };
        let nth = rest.parse::<usize>().ok().and_then(|n| about.memories.get(n)).map(|memory| (memory.scope, memory.id.clone()));
        let field = match what {
            "title" => Some(about.title.clone()),
            "requirement" => Some(about.requirement.clone()),
            "add" => Some(about.add.clone()),
            "type" => about.editing.as_ref().map(|editing| editing.2.clone()),
            _ => None,
        };
        // As typed: the field says it changed.
        if let Some(field) = field { field.update(cx, |input, cx| { let all = 0..input.text().len(); input.replace_range(all, rest, cx) }) }
        match (what, nth) {
            ("add", _) => self.run(Cmd::About(Do::Add), window, cx),
            ("edit", Some((scope, id))) => self.run(Cmd::About(Do::Edit(scope, id)), window, cx),
            ("leave", Some((scope, id))) => self.run(Cmd::About(Do::Leave(scope, id)), window, cx),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{fitted, for_card};
    use wisp_core::memory::{Memory, Scope};

    #[test]
    fn the_card_lists_what_writing_is_given_and_counts_the_rest() {
        let memory = |id: &str, scope: Scope, at: &str, writing: bool, off: bool| Memory { id: id.into(), scope, text: id.into(), created_at: at.into(), writing, off, ..Default::default() };
        let mine = vec![memory("later", Scope::Me, "2026-03-01", true, false), memory("answers", Scope::Me, "2026-01-01", false, false), memory("off", Scope::Me, "2026-01-01", true, true), memory("first", Scope::Me, "2026-02-01", true, false)];
        let library = vec![memory("here", Scope::Library, "2025-01-01", true, false), memory("silent", Scope::Library, "2025-01-01", false, true)];
        let (given, others) = for_card(mine.clone(), library.clone());
        assert_eq!(given.iter().map(|memory| memory.id.as_str()).collect::<Vec<_>>(), ["first", "later", "here"]);
        // Those switched off are given to nothing, so they are not among the rest either.
        assert_eq!(others, 1);
        // The order is that of the requests.
        assert_eq!(given.iter().map(|memory| memory.text.clone()).collect::<Vec<_>>(), wisp_core::memory::for_writing(&mine, &library));
    }

    #[test]
    fn a_long_title_ends_in_an_ellipsis_that_fits() {
        // Twelve letters a line, wrapped at words, two lines.
        let lines = |text: &str| text.split(' ').fold((1, 0), |(lines, used), word| {
            let long = word.chars().count();
            if used > 0 && used + 1 + long > 12 { (lines + 1, long) } else { (lines, used + long + usize::from(used > 0)) }
        }).0;
        let fits = |text: &str| lines(text) <= 2;
        assert_eq!(fitted("Root atlas", fits), "Root atlas");
        assert_eq!(fitted("Single-cell atlas of maize roots", fits), "Single-cell atlas of ma…");
        // Cut at whole letters, whatever they take in bytes.
        assert_eq!(fitted("玉米根尖单细胞转录组图谱", |text| text.chars().count() <= 5), "玉米根尖…");
        assert_eq!(fitted("", |_| false), "");
    }
}
