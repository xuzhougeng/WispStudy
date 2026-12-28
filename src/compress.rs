//! 工具 › 压缩文档: PDFs, Word files, slides and workbooks made smaller, each as a new file beside the original
//! (`wisp_core::shrink`). There is one rule and nothing to choose, so a file put on the page is worked on at once: no
//! button begins it. The files go one after another (one takes every core), on when the page is left. A file that would
//! not come out a tenth smaller gets no copy, and its row says why.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::places::{Choose, Pick as Panel};
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use wisp_core::model::file_size;
use wisp_core::pdfpages;
use wisp_core::shrink::{self, EXTENSIONS, Kind};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Open,
    Close,
    /// 添加文件: the panel, then the files.
    Ask,
    /// The page opened with this file on it: a PDF just put together (`pdf_mode.rs`).
    Take(PathBuf),
    /// A file taken off the list; one being worked on leaves nothing behind.
    Remove(u64),
    /// The result opened: a PDF is read here, another file in the program it belongs to.
    Show(PathBuf),
    /// Where a result goes whose folder took none.
    SaveAs(u64),
}

enum State {
    Waiting,
    Running,
    /// Smaller: how large, and where. With no path yet, no folder has taken it and `bytes` are what is to be written.
    Done { after: u64, path: Option<PathBuf>, bytes: Vec<u8> },
    /// Not a tenth smaller, so there is no copy; what video and sound in it weigh.
    Same { films: u64 },
    Failed(String),
}

/// What tells a file changed since from the one that was worked on.
type Stamp = (u64, Option<SystemTime>);

struct Entry {
    id: u64,
    path: PathBuf,
    name: String,
    kind: Kind,
    stamp: Stamp,
    state: State,
}

#[derive(Default)]
pub struct Compress {
    pub(crate) open: bool,
    files: Vec<Entry>,
    count: u64,
    scroll: ScrollHandle,
    running: bool,
}

impl Compress {
    pub(crate) fn busy(&self) -> bool { self.running }

    fn entry(&mut self, id: u64) -> Option<&mut Entry> { self.files.iter_mut().find(|file| file.id == id) }
}

fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).map_or((0, None), |meta| (meta.len(), meta.modified().ok()))
}

/// How much smaller, in percent: never all of it.
fn percent(before: u64, after: u64) -> u64 {
    (100 - (after * 100).div_ceil(before.max(1)).min(100)).min(99)
}

impl Workspace {
    pub(crate) fn compress_shown(&self) -> bool {
        self.compress.open && !self.pdf_mode_open() && self.lib.is_none() && self.settings_view.is_none() && self.tutorials.is_none() && !self.home.open
    }

    pub(crate) fn compress_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open | Do::Take(_) => {
                self.clear_for_tools(window, cx);
                self.compress.open = true;
                window.focus(&self.focus);
                if let Do::Take(path) = what { self.compress_add(vec![path], cx) }
            }
            // The list stays, and so does the run.
            Do::Close => {
                self.compress.open = false;
                window.focus(&self.focus);
            }
            Do::Ask => {
                let picked = self.pick_paths(Panel::Documents, Choose::Files, t("添加"), Some(EXTENSIONS.map(SharedString::from).to_vec()), cx);
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else { return };
                    this.update(cx, |this, cx| this.compress_add(paths, cx)).ok();
                })
                .detach();
            }
            Do::Remove(id) => self.compress.files.retain(|file| file.id != id),
            Do::Show(path) => {
                if !path.exists() { return self.fail(t("这个文件已经不在原处了。"), cx) }
                if Kind::of(&path) == Some(Kind::Pdf) { self.read_pdf(path, false, window, cx) } else { cx.open_with_system(&path) }
            }
            Do::SaveAs(id) => {
                let Some(file) = self.compress.entry(id) else { return };
                if !matches!(file.state, State::Done { path: None, .. }) { return }
                let (stem, ending) = result_name(&file.path);
                let folder = file.path.parent().unwrap_or(Path::new("")).to_path_buf();
                let picked = self.pick_new_path(Panel::DocumentsOut, &folder, &format!("{stem}.{ending}"), cx);
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(to))) = picked.await else { return };
                    this.update(cx, |this, cx| {
                        let Some(State::Done { path, bytes, .. }) = this.compress.entry(id).map(|file| &mut file.state) else { return };
                        match pdfpages::write(&to, bytes) {
                            Ok(()) => (*path, *bytes) = (Some(to), vec![]),
                            Err(err) => this.fail(crate::i18n::phrase(&format!("{err:#}")), cx),
                        }
                        cx.notify();
                    }).ok();
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// Files put on the list, and the work begun. One that is there already is worked on again only when it was changed
    /// since, or when it failed.
    pub(crate) fn compress_add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut refused = false;
        for path in paths {
            let Some(kind) = Kind::of(&path).filter(|_| path.is_file()) else { refused = true; continue };
            let now = stamp(&path);
            if let Some(at) = self.compress.files.iter().position(|file| file.path == path) {
                let known = &self.compress.files[at];
                if matches!(known.state, State::Waiting | State::Running) || known.stamp == now && !matches!(known.state, State::Failed(_)) { continue }
                self.compress.files.remove(at);
            }
            self.compress.count += 1;
            let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            self.compress.files.push(Entry { id: self.compress.count, path, name, kind, stamp: now, state: State::Waiting });
        }
        if refused { self.fail(t("能压缩的是 PDF、Word（.docx）、PowerPoint（.pptx）和 Excel（.xlsx）。旧的 .doc、.ppt 和 .xls 请先另存为新格式。"), cx) }
        self.compress_next(cx);
        cx.notify();
    }

    /// The next file that waits, once none is under way.
    fn compress_next(&mut self, cx: &mut Context<Self>) {
        if self.compress.running { return }
        let Some(entry) = self.compress.files.iter_mut().find(|file| matches!(file.state, State::Waiting)) else { return };
        entry.state = State::Running;
        let (id, kind, path) = (entry.id, entry.kind, entry.path.clone());
        self.compress.running = true;
        let work = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                let data = std::fs::read(&path).map_err(|err| tf!("无法读取文件：{err}", "Cannot read file: {err}"))?;
                shrink::file(kind, &data).map_err(|err| crate::i18n::phrase(&format!("{err:#}")))
            }
        });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            // Taken off the list while it was worked on: nothing is written.
            let wanted = this.update(cx, |this, _| this.compress.entry(id).is_some()).unwrap_or(false);
            let state = match made {
                Err(why) => State::Failed(why),
                Ok(made) if !made.worth() => State::Same { films: made.films as u64 },
                Ok(made) if wanted => cx.background_executor().spawn(async move {
                    let (stem, ending) = result_name(&path);
                    let after = made.bytes.len() as u64;
                    let to = pdfpages::write_beside_as(path.parent().unwrap_or(Path::new("")), &stem, &ending, &made.bytes).ok();
                    State::Done { after, bytes: if to.is_some() { vec![] } else { made.bytes }, path: to }
                }).await,
                Ok(_) => State::Waiting,
            };
            this.update(cx, |this, cx| {
                this.compress.running = false;
                let shown = this.compress_shown();
                if let Some(entry) = this.compress.entry(id) { entry.state = state }
                this.compress_next(cx);
                // Told once, when all are through, and only where the page is not on show: there the rows say it.
                if !shown && !this.compress.running && !this.compress.files.is_empty() {
                    this.say_with(t("文档压缩完了"), t("查看"), Cmd::Compress(Do::Open), cx);
                }
                cx.notify();
            }).ok();
        })
        .detach();
    }

    pub(crate) fn render_compress(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let empty = self.compress.files.is_empty();
        let head = ui::column_head()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("压缩文档")))
            .when(!empty, |d| d.child(ui::ghost_button("compress-add", Some("plus"), Some(t("添加文件").into())).on_click(self.on(Cmd::Compress(Do::Ask), cx))));
        let body = if empty { self.compress_empty(cx) } else { self.compress_list(cx) };
        crate::toolbox::tool_page("compress", self.on(Cmd::Compress(Do::Close), cx), head, body)
    }

    /// Nothing put in yet: the page is the place to put files, and says what becomes of them.
    fn compress_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let entry = |name: &'static str, words: &'static str| div().flex().gap(px(12.)).child(div().flex_none().w(text_px(84.)).font_weight(FontWeight::MEDIUM).child(name)).child(div().flex_1().min_w_0().text_color(Theme::text_secondary()).child(t(words)));
        div()
            .id("compress-empty")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(28.))
            .p(px(24.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::icon("shrink", 34., Theme::text_placeholder()))
                    .child(div().text_size(text_px(16.)).child(t("把要压缩的文件拖到这里")))
                    .child(div().text_color(Theme::text_secondary()).child(t("PDF、Word、PowerPoint、Excel，放进来就开始")))
                    .child(div().id("compress-pick").px(px(6.)).py(px(2.)).rounded(px(6.)).cursor_pointer().text_color(Theme::accent()).hover(|s| s.bg(Theme::hover())).child(t("或选择文件…")).on_click(self.on(Cmd::Compress(Do::Ask), cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(520.))
                    .max_w_full()
                    .gap(px(10.))
                    .child(entry(crate::i18n::tc("compress.pictures", "图片"), "长边超过 2400 像素的图片缩到 2400 像素；照片存为 JPEG，线条图、图表和截图保持无损。"))
                    .child(entry(t("其余"), "文字、字体、版面、批注和公式都和原来一样，里面的视频也不动。")),
            )
            .child(div().max_w(px(520.)).text_center().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("原文件不会被改动，压缩好的存在它旁边。全在本机完成，不上传。")))
            .into_any_element()
    }

    fn compress_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = self.compress.files.iter().map(|file| self.compress_row(file, cx)).collect();
        div()
            .id("compress-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.compress.scroll)
            .child(div().flex().flex_col().px(px(16.)).pb(px(20.)).children(rows))
            .into_any_element()
    }

    /// A file: what it is, what came of it, and its result under it.
    fn compress_row(&self, file: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let id = file.id;
        let before = file.stamp.0;
        let icon = match file.kind { Kind::Pdf => "files", Kind::Word => "file-text", Kind::Slides => "presentation", Kind::Sheet => "table" };
        let (words, colour) = match &file.state {
            State::Waiting => (t("排队中").to_string(), Theme::text_tertiary()),
            State::Running => (t("正在压缩…").to_string(), Theme::text_secondary()),
            State::Done { after, .. } => (tf!("{} → {}，小了 {}%", "{} → {}, {}% smaller", file_size(before), file_size(*after), percent(before, *after)), Theme::text()),
            State::Same { films } if films * 2 > before => (tf!("没有另存：大的是里面的视频和音频（{}），这里不压缩它们", "No copy made: most of it is video and sound ({}), which are not compressed here", file_size(*films)), Theme::text_tertiary()),
            State::Same { .. } => (t("没有另存：图片没有什么可压缩的，省不下一成").to_string(), Theme::text_tertiary()),
            State::Failed(why) => (why.clone(), Theme::danger()),
        };
        let result = match &file.state {
            State::Done { path: Some(path), .. } => {
                let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
                Some(div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .child(ui::icon("check", 13., Theme::success()))
                    .child(
                        div()
                            .id(("compress-open", id as usize))
                            .min_w_0()
                            .truncate()
                            .px(px(4.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_color(Theme::accent())
                            .hover(|s| s.bg(Theme::hover()))
                            .tooltip(ui::tip(path.display().to_string()))
                            .child(ui::one_line(&name))
                            .on_click(self.on(Cmd::Compress(Do::Show(path.clone())), cx)),
                    )
                    .child(ui::icon_action(("compress-reveal", id as usize), "folder-open", Theme::text_tertiary(), ui::reveal_label()).on_click(self.on(Cmd::RevealPath(path.clone()), cx))))
            }
            State::Done { path: None, .. } => Some(div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(div().text_color(Theme::warning()).child(t("压缩好了，但原文件所在的文件夹写不进去。")))
                .child(ui::secondary_button(("compress-save", id as usize), t("另存为…")).h(text_px(26.)).on_click(self.on(Cmd::Compress(Do::SaveAs(id)), cx)))),
            _ => None,
        };
        div()
            .id(("compress-row", id as usize))
            .flex()
            .w_full()
            .gap(px(12.))
            .py(px(14.))
            .border_b_1()
            .border_color(Theme::line())
            .child(div().flex_none().pt(px(1.)).child(if matches!(file.state, State::Running) { ui::spinner(("compress-busy", id as usize), 17., theme::accent_of("blue").strong()).into_any_element() } else { ui::icon(icon, 17., Theme::text_tertiary()).into_any_element() }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().id(("compress-name", id as usize)).min_w_0().truncate().font_weight(FontWeight::MEDIUM).tooltip(ui::tip(file.path.display().to_string())).child(ui::one_line(&file.name)))
                            .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(format!("{} · {}", file.kind.label(), file_size(before)))),
                    )
                    .child(div().text_color(colour).child(words))
                    .children(result),
            )
            .child(div().flex_none().mt(px(-4.)).child(ui::icon_action(("compress-remove", id as usize), "x", Theme::text_tertiary(), t("从列表移走，文件不动")).on_click(self.on(Cmd::Compress(Do::Remove(id)), cx))))
            .into_any_element()
    }

    /// The scripted steps: `filecompress` opens the page, `filecompress:add=<file>|<file>` puts files on it, `take=<file>` opens it
    /// with one, `remove=<n>` (from 0), `show=<n>` opens a result, `close` leaves.
    #[cfg(debug_assertions)]
    pub(crate) fn compress_step(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (what, rest) = arg.split_once('=').unwrap_or((arg, ""));
        let nth = rest.parse::<usize>().ok().and_then(|n| self.compress.files.get(n));
        let what = match what {
            "" => Do::Open,
            "close" => Do::Close,
            "add" => return self.compress_add(rest.split('|').map(PathBuf::from).collect(), cx),
            "take" => Do::Take(rest.into()),
            "remove" => { let Some(file) = nth else { return }; Do::Remove(file.id) }
            "show" => { let Some(State::Done { path: Some(path), .. }) = nth.map(|file| &file.state) else { return }; Do::Show(path.clone()) }
            _ => return,
        };
        self.run(Cmd::Compress(what), window, cx);
    }
}

/// What a result is called, and its ending: 「paper（压缩）.docx」.
fn result_name(original: &Path) -> (String, String) {
    let stem = original.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
    let ending = original.extension().map(|ending| ending.to_string_lossy().to_string()).unwrap_or_default();
    (tf!("{stem}（压缩）", "{stem} (compressed)"), ending)
}

#[cfg(test)]
mod tests {
    use super::{percent, result_name};
    use std::path::Path;

    #[test]
    fn a_result_is_named_after_its_file() {
        crate::i18n::set_language(wisp_core::settings::Language::Zh);
        assert_eq!(result_name(Path::new("/a/v1.2 汇报.pptx")), ("v1.2 汇报（压缩）".into(), "pptx".into()));
    }

    #[test]
    fn how_much_smaller_is_not_said_larger_than_it_is() {
        assert_eq!((percent(100, 90), percent(1000, 181), percent(1_000_000, 1), percent(0, 0)), (10, 81, 99, 99));
    }
}
