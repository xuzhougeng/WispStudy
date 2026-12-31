//! Where the libraries are kept, said by the person at a first start. Until then the home page is not drawn and
//! nothing is made on the disk: one page has a folder chosen (none is offered: there is no default to agree to
//! unread), shows where the libraries would go for it, and only then lets 「开始使用」 be pressed. Whether a start is a first one is `wisp_core::settings::place_due`:
//! who used the app before the question is not asked. Quit on the page, the next start asks again.
//!
//! The page is the whole window, with none of the workspace's keys and no way to its other pages: a library made
//! before the answer would lie where nobody chose. A file handed over meanwhile (打开方式, a link) waits for the answer.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::places::{Choose, Pick};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use wisp_core::libraries;
use wisp_core::settings::{Language, default_root, placed_in};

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

    /// Files handed over while the question is open are kept for after it; false when it is not open.
    pub(crate) fn place_holds(&mut self, paths: &[PathBuf]) -> bool {
        let Some(placing) = self.placing.as_mut() else { return false };
        placing.waiting.extend(paths.iter().cloned());
        true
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
        div()
            .id("placing")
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() { this.place_use(window, cx) }
            }))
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
                                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.)).child(div().text_size(text_px(24.)).line_height(text_px(32.)).font_weight(FontWeight::SEMIBOLD).child("Wisp Study")).child(div().text_color(Theme::text_secondary()).child(t("开始之前，先定一件事。"))))
                                .child(language),
                        )
                        .child(column),
                ),
            )
            .children(self.render_toast(cx))
            .children(ui::window_controls(window))
            .into_any_element()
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
