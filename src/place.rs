//! Where the libraries are kept, said by the person at a first start. Until then the home page is not drawn and
//! nothing is made on the disk: one page has a folder chosen (none is offered: there is no default to agree to
//! unread), shows where the libraries would go for it, and only then lets 「开始使用」 be pressed. Whether a start is a first one is `wisp_core::settings::place_due`:
//! who used the app before the question is not asked. Quit on the page, the next start asks again.
//!
//! The page is the whole window, with none of the workspace's keys and no way to its other pages: a library made
//! before the answer would lie where nobody chose. A file handed over meanwhile (打开方式, a link) waits for the answer.
//!
//! The place changed later (设置 › 通用 › 更改…) takes the libraries along (`data_dir_to`, `wisp_core::relocate`):
//! they are moved to the folder chosen, off the main thread, while a page of the same make says how far it is and
//! keeps everything else out of reach. A folder that holds libraries already is only changed to, as before.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::places::{Choose, Pick};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use wisp_core::settings::{Language, default_root, placed_in};
use wisp_core::{libraries, relocate, storage};

/// The question while it is open.
pub struct Placing {
    /// The folder the libraries would go into, once one was chosen.
    dir: Option<PathBuf>,
    /// The folder the person chose, where the libraries go into a folder of the app's inside it (`placed_in`).
    inside: Option<PathBuf>,
    /// How many libraries the folder holds already, counted when it was named.
    held: usize,
    /// Why the folder could not be used, the last time it was tried.
    error: String,
    /// Files handed over from outside meanwhile: read once the libraries have a place.
    waiting: Vec<PathBuf>,
}

impl Placing {
    pub(crate) fn new() -> Self {
        Placing { dir: None, inside: None, held: 0, error: String::new(), waiting: vec![] }
    }

    /// `picked` is the folder meant from now on.
    fn name(&mut self, picked: PathBuf) {
        let dir = placed_in(&picked);
        self.held = libraries::list(&dir).iter().filter(|info| !info.draft && info.glance.is_none()).count();
        self.inside = (dir != picked).then_some(picked);
        self.dir = Some(dir);
        self.error.clear();
    }
}

/// The libraries on their way to another folder.
pub struct Moving {
    /// Where they go.
    to: PathBuf,
    /// The bytes in place and the bytes in all, as the move says them from its thread.
    at: Arc<(AtomicU64, AtomicU64)>,
    /// They are all there, and what was copied is being taken out of the old folder.
    clearing: bool,
    /// Files handed over from outside meanwhile: read once the libraries are there.
    waiting: Vec<PathBuf>,
}

/// What the page's buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Choose a folder in the system's panel.
    Pick,
    /// The folder on show is the one: the app begins. With none chosen yet, the panel.
    Use,
}

/// The column the page is set in: a path and two sentences, read as a line of text is.
const COLUMN_W: f32 = 560.;

/// What of the column's width is not the path's: the gap to the button and its padding and border, the box's own, and its icon.
const PATH_TRIM: f32 = 8. + 26. + 22. + 23. + 4.;

/// `text` as it is while it `fits`, else with as little of its middle left out as makes it fit, "…" in its place.
fn middle_cut(text: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(text) { return text.to_string() }
    let chars: Vec<char> = text.chars().collect();
    let without = |cut: usize| {
        let head = (chars.len() - cut) / 2;
        chars[..head].iter().chain(std::iter::once(&'…')).chain(&chars[head + cut..]).collect::<String>()
    };
    // The fewest characters left out that fit: more left out is never wider.
    let (mut low, mut high) = (1, chars.len());
    while low < high {
        let cut = (low + high) / 2;
        if fits(&without(cut)) { high = cut } else { low = cut + 1 }
    }
    without(low)
}

impl Workspace {
    /// The question is open: the page is all the window shows.
    pub(crate) fn placing(&self) -> bool {
        self.placing.is_some()
    }

    /// Files handed over while the question is open, or while the libraries are on their way, are kept for after
    /// it; false when neither is so.
    pub(crate) fn place_holds(&mut self, paths: &[PathBuf]) -> bool {
        let Some(waiting) = self.placing.as_mut().map(|placing| &mut placing.waiting).or(self.moving.as_mut().map(|moving| &mut moving.waiting)) else { return false };
        waiting.extend(paths.iter().cloned());
        true
    }

    /// 设置 › 通用: keep the libraries in the folder chosen (`placed_in` says where in it); `None` is the default folder.
    pub fn set_data_dir(&mut self, dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let root = dir.map(|dir| placed_in(&dir)).unwrap_or_else(default_root);
        self.data_dir_to(root, window, cx);
    }

    /// Keep the libraries in `root` from now on, and take them there: what is the app's in the folder left is moved
    /// (`relocate`). A folder that holds libraries already is changed to as it is, and those here stay where they
    /// are: two shelves are not made one unasked.
    pub(crate) fn data_dir_to(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if root == self.root || self.moving.is_some() { return }
        // The other windows have libraries of the folder that would be left (`windows.rs`).
        if self.has_other_windows(cx) { return self.fail(t("先关掉其他窗口，再更换数据目录。"), cx) }
        // A library at work has its database open, and what it is doing would end with the folder.
        if self.lib.as_ref().is_some_and(|lib| lib.at_work()) || !self.parked.is_empty() { return self.fail(t("有文献库还在做事（回答、筛选、翻译…），等它做完再更改数据目录。"), cx) }
        if self.looking { return self.fail(t("正在自动更新检索，稍等一会儿再更改数据目录。"), cx) }
        if let Err(err) = std::fs::create_dir_all(&root) {
            return self.fail(tf!("无法使用这个目录：{err}", "Cannot use this folder: {err}"), cx);
        }
        // Half a library, left by a move the app was quit in the middle of, is no library there.
        relocate::sweep(&root);
        // The open library belongs to the old folder.
        self.close_reading(cx);
        if let Some(mut lib) = self.lib.take() { lib.let_pictures_go(cx) }
        self.bell.forget(None);
        crate::theme::set_accent("blue");
        let from = self.root.clone();
        let mine = !relocate::own(&from).is_empty();
        if !mine || libraries::any(&root) {
            self.data_dir_is(root, cx);
            let said = if mine { tf!("数据目录已改为 {}，改用那里已有的文献库；原来的文献库留在原处。", "Data folder changed to {}; the libraries already there are used, and the ones here stay where they are.", self.root.display()) } else { tf!("数据目录已改为 {}", "Data folder changed to {}", self.root.display()) };
            return self.say(said, cx);
        }
        // Nothing of the old folder is asked for by an agent or a phone while it is being emptied.
        self.mcp.follow(&root);
        self.phones.follow(&root);
        let at = Arc::new((AtomicU64::new(0), AtomicU64::new(0)));
        self.moving = Some(Moving { to: root.clone(), at: at.clone(), clearing: false, waiting: vec![] });
        let moved = cx.background_executor().spawn({
            let (from, to) = (from.clone(), root.clone());
            async move {
                relocate::move_all(&from, &to, &|done, total| {
                    at.0.store(done, Ordering::Relaxed);
                    at.1.store(total, Ordering::Relaxed);
                })
                .map_err(|err| format!("{err:#}"))
            }
        });
        // The page is drawn anew while it has something to say.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
                if !this.update(cx, |this, cx| { cx.notify(); this.moving.is_some() }).unwrap_or(false) { break }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let moved = match moved.await {
                Ok(moved) => moved,
                Err(why) => {
                    return this.update(cx, |this, cx| {
                        this.moving = None;
                        this.mcp.follow(&this.root);
                        this.phones.follow(&this.root);
                        this.fail(why, cx);
                    }).unwrap_or(());
                }
            };
            // The new folder is the one in use before anything is taken out of the old: a start in between finds its libraries.
            let written = this.update(cx, |this, cx| {
                this.data_dir_is(root.clone(), cx);
                if let Some(moving) = this.moving.as_mut() { moving.clearing = true }
                cx.notify();
            });
            if written.is_err() { return }
            let originals = moved.originals.clone();
            let left = cx.background_executor().spawn(async move { relocate::clear(&originals) }).await;
            this.update_in(cx, |this, window, cx| {
                let waiting = this.moving.take().map(|moving| moving.waiting).unwrap_or_default();
                // As many as the home page shows: a conversation not yet made a library is no library to the person.
                let shelved = this.libraries.iter().filter(|info| !info.draft && info.glance.is_none()).count();
                let said = tn!("数据目录已改为 {}，{n} 个文献库已搬过去。", "Data folder changed to {}; {n} moved there.", shelved, "library", root.display());
                // What would not go is still a copy of what is in use: said, since it takes room.
                if left.is_empty() { this.say_undoable(said, Cmd::DataDirTo(from.clone()), cx) } else { this.say_with(tf!("{said}原文件夹里有 {} 项没能删掉，可以手动删除。", "{said} {} items in the old folder could not be deleted; you can delete them by hand.", left.len()), crate::ui::reveal_label(), Cmd::RevealDir(from.clone()), cx) }
                if !waiting.is_empty() { this.open_handed(waiting, window, cx) }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `root` is where the libraries are kept from now on: written down, and what goes by the folder follows.
    fn data_dir_is(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        // The default folder is stored as "unset", so it follows the person's Documents folder.
        self.settings.data_dir = if root == default_root() { String::new() } else { root.to_string_lossy().to_string() };
        self.root = root;
        self.mcp.follow(&self.root);
        self.phones.follow(&self.root);
        self.parked.clear();
        self.libraries = libraries::list(&self.root);
        self.save_settings(cx);
    }

    pub(crate) fn place_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Pick => self.place_pick(cx),
            Do::Use => self.place_use(window, cx),
        }
    }

    fn place_pick(&mut self, cx: &mut Context<Self>) {
        let picked = self.pick_paths(Pick::DataFolder, Choose::Folder, t("选择"), None, cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(picked) = paths.into_iter().next() else { return };
            this.update(cx, |this, cx| this.place_named(picked, cx)).ok();
        })
        .detach();
    }

    /// `picked` was chosen: the page shows where the libraries would go for it.
    pub(crate) fn place_named(&mut self, picked: PathBuf, cx: &mut Context<Self>) {
        let Some(placing) = self.placing.as_mut() else { return };
        placing.name(picked);
        cx.notify();
    }

    /// The libraries are kept in the folder on show from now on, and the window is the app's: what a start does
    /// with its folder is done now, and what was handed over meanwhile is read. Nothing begins before a folder was
    /// chosen: Enter then opens the panel, as the page's one filled button does.
    fn place_use(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(placing) = self.placing.as_mut() else { return };
        let Some(dir) = placing.dir.clone() else { return self.place_pick(cx) };
        if let Err(err) = std::fs::create_dir_all(&dir) {
            placing.error = tf!("无法使用这个文件夹：{err}", "Cannot use this folder: {err}");
            return cx.notify();
        }
        let Some(placing) = self.placing.take() else { return };
        // The default folder is stored as "unset", so it follows the person's Documents folder.
        self.settings.data_dir = if dir == default_root() { String::new() } else { dir.to_string_lossy().to_string() };
        self.settings.data_dir_pending = false;
        self.root = dir;
        self.mcp.follow(&self.root);
        self.phones.follow(&self.root);
        // A folder carried over from another computer may hold what a start clears away.
        wisp_core::glance::sweep(&self.root);
        self.libraries = libraries::list(&self.root);
        self.save_settings(cx);
        // The guide begins with the shelf it now finds.
        self.tour_start();
        window.focus(&self.focus);
        if !placing.waiting.is_empty() { self.open_handed(placing.waiting, window, cx) }
        cx.notify();
    }

    /// The page: the app's name where the home page has it, and under it the folder and the button that goes on.
    /// One button is filled at a time, the next thing to do: choosing a folder, then beginning. Enter is that one.
    pub(crate) fn render_placing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(placing) = self.placing.as_ref() else { return div().into_any_element() };
        let chosen = placing.dir.is_some();
        let path = placing.dir.as_ref().map(|dir| dir.display().to_string()).unwrap_or_default();
        // The end of a path says the most (the folder itself), so one too long for its box loses its middle.
        let pick_label = if chosen { t("选择其他文件夹…") } else { t("选择文件夹…") };
        let room = COLUMN_W.min(f32::from(window.viewport_size().width) - 80.) - ui::text_width(pick_label, text_px(13.), window) - PATH_TRIM;
        let shown = middle_cut(&ui::one_line(&path), |text| ui::text_width(text, text_px(13.), window) <= room);
        // What the folder is now says what the button will do with it (design 42: the line says what holds).
        let held = placing.held;
        let state = if !chosen {
            t("选好文件夹，才能开始使用。").to_string()
        } else if let Some(inside) = &placing.inside {
            tf!("「{}」里还有别的东西，文献库放进其中新建的这个文件夹。", "“{}” holds other things, so the libraries go into this new folder inside it.", inside.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| inside.display().to_string()))
        } else if held > 0 {
            tn!("这个文件夹里已有 {n} 个文献库，会接着用。", "This folder already holds {n}; they are used as they are.", held, "library")
        } else if placing.dir.as_ref().is_some_and(|dir| dir.is_dir()) {
            t("这个文件夹是空的。").to_string()
        } else {
            t("这个文件夹还不存在，开始使用时新建。").to_string()
        };
        let language = crate::settings::segmented("place-language", vec![("中文", Cmd::SetLanguage(Language::Zh)), ("English", Cmd::SetLanguage(Language::En))], usize::from(self.settings.language == Language::En), self, cx);
        let folder = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(
                div()
                    .id("place-path")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .h(text_px(32.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if placing.error.is_empty() { Theme::line_strong() } else { Theme::danger() })
                    .bg(Theme::bg_body())
                    .child(ui::icon("folder-open", 15., Theme::text_tertiary()))
                    .cursor_pointer()
                    .on_click(self.on(Cmd::Place(Do::Pick), cx))
                    .when(chosen, |d| d.child(div().flex_1().min_w_0().truncate().child(shown.clone())))
                    .when(!chosen, |d| d.child(div().flex_1().min_w_0().truncate().text_color(Theme::text_placeholder()).child(t("还没有选择文件夹"))))
                    .when(shown != path, |d| d.tooltip(ui::tip(path.clone()))),
            )
            .child(if chosen { ui::secondary_button("place-pick", pick_label) } else { ui::primary_button("place-pick", pick_label) }.on_click(self.on(Cmd::Place(Do::Pick), cx)));
        // Not to be pressed before a folder was chosen, and drawn so: the filled button is then the one that chooses.
        let begin = if chosen { ui::primary_button("place-use", t("开始使用")).on_click(self.on(Cmd::Place(Do::Use), cx)) } else { div().id("place-use").flex().flex_none().items_center().justify_center().h(text_px(32.)).px(px(14.)).rounded(px(8.)).border_1().border_color(Theme::line()).text_color(Theme::text_placeholder()).font_weight(FontWeight::MEDIUM).child(t("开始使用")) };
        let column = div()
            .flex()
            .flex_col()
            .w(px(COLUMN_W))
            .max_w_full()
            .gap(px(12.))
            .child(div().text_size(text_px(15.)).font_weight(FontWeight::MEDIUM).child(t("文献库放在哪里？")))
            .child(div().text_color(Theme::text_secondary()).child(t("选一个文件夹来存放文献库：文献、PDF、笔记和对话都保存在里面，每个文献库是其中的一个子文件夹。文件留在你的电脑上。")))
            .child(folder)
            .child(if placing.error.is_empty() { div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(state) } else { div().text_size(text_px(12.)).text_color(Theme::danger()).child(placing.error.clone()) })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pt(px(12.))
                    .child(begin)
                    .child(div().flex_1().min_w_0().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("以后可以在「设置 › 通用」里更改。"))),
            );
        self.place_frame("placing", t("开始之前，先定一件事。"), Some(language.into_any_element()), column.into_any_element(), window, cx)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() { this.place_use(window, cx) }
            }))
            .into_any_element()
    }

    /// The page while the libraries are on their way: where to, and how far it is.
    pub(crate) fn render_moving(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(moving) = self.moving.as_ref() else { return div().into_any_element() };
        let (done, total) = (moving.at.0.load(Ordering::Relaxed), moving.at.1.load(Ordering::Relaxed));
        let path = moving.to.display().to_string();
        let room = COLUMN_W.min(f32::from(window.viewport_size().width) - 80.) - 45.;
        let shown = middle_cut(&ui::one_line(&path), |text| ui::text_width(text, text_px(13.), window) <= room);
        let share = if moving.clearing || total == 0 { if moving.clearing { 1. } else { 0. } } else { (done as f32 / total as f32).clamp(0., 1.) };
        let state = if moving.clearing { t("正在清理原来的文件夹…").to_string() } else if total == 0 { t("正在准备…").to_string() } else { format!("{} / {}", storage::human(done), storage::human(total)) };
        let column = div()
            .flex()
            .flex_col()
            .w(px(COLUMN_W))
            .max_w_full()
            .gap(px(12.))
            .child(div().text_size(text_px(15.)).font_weight(FontWeight::MEDIUM).child(t("正在搬文献库")))
            .child(div().text_color(Theme::text_secondary()).child(t("文献库正在搬到新的文件夹，搬完之前请不要退出。")))
            .child(
                div()
                    .id("moving-path")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .w_full()
                    .h(text_px(32.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(Theme::line_strong())
                    .bg(Theme::bg_body())
                    .child(ui::icon("folder-open", 15., Theme::text_tertiary()))
                    .child(div().flex_1().min_w_0().truncate().child(shown.clone()))
                    .when(shown != path, |d| d.tooltip(ui::tip(path.clone()))),
            )
            .child(div().w_full().h(px(6.)).rounded_full().bg(Theme::groove()).child(div().h_full().w(relative(share)).rounded_full().bg(Theme::accent())))
            .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(state));
        self.place_frame("moving", t("数据目录"), None, column.into_any_element(), window, cx).into_any_element()
    }

    /// The window as these two pages have it: the app's name where the home page has it, something to its right,
    /// and a column under it. None of the workspace's actions is on it.
    fn place_frame(&mut self, id: &'static str, under: &str, right: Option<AnyElement>, column: AnyElement, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(id)
            .key_context("Placing")
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(Theme::bg_window())
            .font(crate::theme::ui_font())
            .text_size(text_px(13.))
            .line_height(text_px(20.))
            .text_color(Theme::text())
            .child(ui::title_strip())
            .child(
                div().id("placing-page").flex_1().min_h_0().w_full().overflow_y_scroll().child(
                    // The home page's column and its title, so that going on moves nothing above the question.
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .max_w(px(1280.))
                        .mx_auto()
                        .px(px(40.))
                        .py(px(32.))
                        .gap(px(40.))
                        .child(
                            div()
                                .flex()
                                .items_end()
                                .justify_between()
                                .gap(px(16.))
                                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.)).child(div().text_size(text_px(24.)).line_height(text_px(32.)).font_weight(FontWeight::SEMIBOLD).child("Wisp Study")).child(div().text_color(Theme::text_secondary()).child(under.to_string())))
                                .children(right),
                        )
                        .child(column),
                ),
            )
            .children(self.render_toast(cx))
            .children(ui::window_controls(window))
    }
}

#[cfg(test)]
mod tests {
    use super::middle_cut;

    #[test]
    fn a_long_path_loses_its_middle_and_keeps_its_ends() {
        let path = "/Users/someone/Documents/WispStudy";
        assert_eq!(middle_cut(path, |_| true), path);
        let cut = middle_cut(path, |text| text.chars().count() <= 20);
        assert_eq!((cut.chars().count(), cut.starts_with("/Users/so"), cut.ends_with("WispStudy")), (20, true, true));
        // Nothing fits: all of it is left out, and nothing breaks.
        assert_eq!(middle_cut("文献库", |_| false), "…");
    }
}
