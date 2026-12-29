//! 工具 › 图片转 SVG: pictures drawn anew as SVG files by a model that looks at what it drew and corrects it, round after
//! round (`wisp_core::vectorize`; the assistant's tool for it is `picture_to_svg`, called by `/svg`). A picture is put on
//! the page as a file or pasted. Every round is a request that is billed, so nothing begins before 开始; one picture is
//! drawn at a time, on when the page is left, and each round is shown as it comes. Stopped, the likest round is kept.

use crate::app::{Cmd, Workspace};
use crate::chat_state::ChatImage;
use crate::file_translate::option;
use crate::i18n::t;
use crate::menus::MenuKind;
use crate::picture::KINDS;
use crate::places::{Choose, Pick};
use crate::settings::segmented;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use wisp_core::model::new_id;
use wisp_core::settings::Task;
use wisp_core::vectorize::{Ended, Job, ROUNDS, Round, Shown};

/// How many rounds the page offers; the middle one is what the assistant's tool draws too.
const OFFERED: [usize; 3] = [3, ROUNDS, 12];

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Open,
    Close,
    Ask,
    Paste,
    Rounds(usize),
    Model(String),
    Start,
    /// The picture being drawn is good enough, or one waiting is not to be drawn after all.
    Stop(usize),
    Remove(usize),
    /// A result opened, in the program the system has for it.
    Show(PathBuf),
    /// Where a result goes whose folder took none.
    Save(usize),
}

enum State {
    Ready,
    Waiting,
    Running(Arc<AtomicBool>),
    Failed(String),
    /// Drawn: how it ended, how large, and where. With no path yet, no folder has taken it and `svg` is what is to be written.
    Done { note: Option<String>, size: u64, path: Option<PathBuf>, svg: String },
}

struct Entry {
    id: usize,
    name: String,
    /// None for a picture that was pasted.
    path: Option<PathBuf>,
    /// The picture as the window draws it.
    picture: ChatImage,
    /// The picture as the model is given it: the file itself where it is of a kind that is read, as it was.
    bytes: Arc<Vec<u8>>,
    state: State,
    /// What the rounds drew, of the last run.
    rounds: Vec<(ChatImage, Shown)>,
    /// The round being drawn.
    at: usize,
}

pub struct ToSvg {
    pub(crate) open: bool,
    files: Vec<Entry>,
    count: usize,
    rounds: usize,
    /// The model picked on the page, for as long as the window is open; else the assistant's.
    model: Option<String>,
    running: bool,
    scroll: ScrollHandle,
}

impl Default for ToSvg {
    fn default() -> Self { ToSvg { open: false, files: vec![], count: 0, rounds: ROUNDS, model: None, running: false, scroll: ScrollHandle::new() } }
}

impl ToSvg {
    pub(crate) fn busy(&self) -> bool { self.running }

    fn entry(&mut self, id: usize) -> Option<&mut Entry> { self.files.iter_mut().find(|file| file.id == id) }
}

/// What is said of a drawing over how alike it is: only where it did not end by itself.
fn ending(ended: &Ended) -> Option<String> {
    match ended {
        Ended::Done | Ended::Settled => None,
        Ended::Rounds => Some(t("轮数用完时模型还在改，多给几轮可能更像。").into()),
        Ended::Stopped => Some(t("中途停止了，保存的是最像的一版。").into()),
        Ended::Failed(why) => Some(tf!("后面一轮没有成功，保存的是最像的一版：{}", "A later round failed; the closest drawing was saved: {}", crate::i18n::phrase(why))),
    }
}

/// A picture as the model is given it: as it is when it is a PNG, JPEG or WebP, else as it was made to be shown, which
/// for a GIF is a PNG of its first frame.
fn given(bytes: Vec<u8>, shown: &Image) -> Result<Vec<u8>, String> {
    if wisp_core::figure::picture_kind(&bytes).is_some() { return Ok(bytes) }
    if wisp_core::figure::picture_kind(&shown.bytes).is_some() { return Ok(shown.bytes.clone()) }
    let mut out = std::io::Cursor::new(vec![]);
    image::load_from_memory(&shown.bytes).and_then(|picture| picture.write_to(&mut out, image::ImageFormat::Png)).map_err(|why| why.to_string())?;
    Ok(out.into_inner())
}

impl Workspace {
    pub(crate) fn svg_shown(&self) -> bool {
        self.to_svg.open && !self.pdf_mode_open() && self.lib.is_none() && self.settings_view.is_none() && self.tutorials.is_none() && !self.home.open
    }

    pub(crate) fn svg_profile(&self) -> wisp_core::ai::Profile {
        self.to_svg.model.as_ref().and_then(|model| self.settings.profile(model)).unwrap_or_else(|| self.settings.profile_for_or_default(Task::Chat))
    }

    pub(crate) fn svg_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open | Do::Close => {
                if what == Do::Open { self.clear_for_tools(window, cx) }
                self.to_svg.open = what == Do::Open;
                window.focus(&self.focus);
            }
            Do::Ask => {
                let picked = self.pick_paths(Pick::Picture, Choose::Files, t("添加"), Some(KINDS.map(SharedString::from).to_vec()), cx);
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else { return };
                    this.update(cx, |this, cx| this.svg_add(paths, cx)).ok();
                })
                .detach();
            }
            Do::Paste => self.svg_paste(window, cx),
            Do::Rounds(rounds) => self.to_svg.rounds = rounds,
            Do::Model(model) => self.to_svg.model = Some(model),
            Do::Start => {
                if let Some(missing) = self.svg_profile().missing() {
                    return self.say_with(tf!("助手的模型{}。", "The assistant’s model is not set up yet: {}.", t(missing)), t("去设置"), Cmd::OpenSettings(crate::settings::SettingsPage::Ai), cx);
                }
                for file in &mut self.to_svg.files {
                    if matches!(file.state, State::Ready | State::Failed(_)) { file.state = State::Waiting }
                }
                self.svg_next(cx);
            }
            Do::Stop(id) => {
                let Some(file) = self.to_svg.entry(id) else { return };
                match &file.state {
                    State::Running(stop) => stop.store(true, Ordering::Relaxed),
                    State::Waiting => file.state = State::Ready,
                    _ => {}
                }
            }
            Do::Remove(id) => {
                if let Some(State::Running(stop)) = self.to_svg.entry(id).map(|file| &file.state) { stop.store(true, Ordering::Relaxed) }
                self.to_svg.files.retain(|file| file.id != id);
            }
            Do::Show(path) => {
                if !path.exists() { return self.fail(t("这个文件已经不在原处了。"), cx) }
                cx.open_with_system(&path);
            }
            Do::Save(id) => {
                let Some(file) = self.to_svg.entry(id) else { return };
                if !matches!(file.state, State::Done { path: None, .. }) { return }
                let name = format!("{}.svg", file.name);
                let picked = self.pick_new_path(Pick::Picture, Path::new(""), &name, cx);
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(to))) = picked.await else { return };
                    this.update(cx, |this, cx| {
                        let Some(State::Done { path, svg, .. }) = this.to_svg.entry(id).map(|file| &mut file.state) else { return };
                        if path.is_some() { return }
                        match wisp_net::convert::save(&to, svg.as_bytes(), false) {
                            Ok(saved) => (*path, *svg) = (Some(saved), String::new()),
                            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => this.fail(t("文件已存在，请换一个名字。"), cx),
                            Err(err) => this.fail(err.to_string(), cx),
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// Picture files put on the page.
    pub(crate) fn svg_add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let refused = paths.iter().any(|path| !crate::picture::is_picture(path));
        let known = |path: &PathBuf| self.to_svg.files.iter().any(|file| file.path.as_ref() == Some(path));
        let taken: Vec<_> = paths.into_iter().filter(|path| crate::picture::is_picture(path) && !known(path)).map(|path| (Some(path), vec![])).collect();
        if refused { self.fail(t("请选择图片：PNG、JPEG、WebP。"), cx) }
        self.svg_take(taken, cx);
    }

    /// ⌘V / Ctrl+V on 工具 or on this page: the pictures on the clipboard are put here.
    pub(crate) fn svg_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pictures: Vec<(Option<PathBuf>, Vec<u8>)> = cx.read_from_clipboard().map(|item| item.into_entries().filter_map(|entry| match entry { ClipboardEntry::Image(image) => Some((None, image.bytes)), _ => None }).collect()).unwrap_or_default();
        if pictures.is_empty() {
            // On the page with the cards another thing may have been meant.
            if self.to_svg.open { self.say(t("剪贴板里没有图片。"), cx) }
            return;
        }
        if !self.to_svg.open { self.run(Cmd::ToSvg(Do::Open), window, cx) }
        self.svg_take(pictures, cx);
    }

    /// Read pictures in, off the main thread, and put them on the list: files by their paths, pasted ones by their bytes.
    fn svg_take(&mut self, pictures: Vec<(Option<PathBuf>, Vec<u8>)>, cx: &mut Context<Self>) {
        if pictures.is_empty() { return }
        let read = cx.background_executor().spawn(async move {
            pictures.into_iter().map(|(path, bytes)| {
                let bytes = match &path {
                    Some(path) => std::fs::read(path).map_err(|err| tf!("无法读取 {}：{err}", "Cannot read {}: {err}", path.display()))?,
                    None => bytes,
                };
                let shown = crate::picture::prepare(bytes.clone())?;
                Ok((path, given(bytes, &shown)?, shown))
            })
            .collect::<Vec<Result<_, String>>>()
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                for picture in read {
                    let (path, bytes, shown) = match picture { Ok(picture) => picture, Err(why) => { this.fail(why, cx); continue } };
                    this.to_svg.count += 1;
                    let name = path.as_deref().and_then(Path::file_stem).map_or_else(|| t("粘贴的图片").to_string(), |name| name.to_string_lossy().to_string());
                    this.to_svg.files.push(Entry { id: this.to_svg.count, name, path, picture: ChatImage { id: new_id("I"), image: Arc::new(shown) }, bytes: Arc::new(bytes), state: State::Ready, rounds: vec![], at: 1 });
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The next picture that waits is drawn, unless one is.
    fn svg_next(&mut self, cx: &mut Context<Self>) {
        if self.to_svg.running { return }
        let (profile, limit) = (self.svg_profile(), self.to_svg.rounds);
        let Some(file) = self.to_svg.files.iter_mut().find(|file| matches!(file.state, State::Waiting)) else { return };
        let stop = Arc::new(AtomicBool::new(false));
        file.state = State::Running(stop.clone());
        (file.rounds, file.at) = (vec![], 1);
        let (id, name, path, picture) = (file.id, file.name.clone(), file.path.clone(), file.bytes.clone());
        // A scripted run writes nothing into the person's documents.
        let documents = if wisp_core::settings::env("DEV").is_some() { Some(self.root.clone()) } else { dirs::document_dir() };
        self.to_svg.running = true;
        let (sender, heard) = async_channel::unbounded::<(Round, Option<ChatImage>)>();
        let work = cx.background_executor().spawn(async move {
            let traced = wisp_net::vectorize::trace_with(&profile, &Job { picture: &picture, rounds: limit, wish: "" }, &|| stop.load(Ordering::Relaxed), &mut |round| {
                let _ = sender.try_send((round.clone(), crate::chat_run::round_picture(&round.svg)));
            })?;
            Ok::<_, String>(traced)
        });
        cx.spawn(async move |this, cx| {
            while let Ok((round, picture)) = heard.recv().await {
                this.update(cx, |this, cx| {
                    let Some(file) = this.to_svg.entry(id) else { return };
                    file.at = round.number + 1;
                    if let (Some(picture), Some(likeness)) = (picture, round.likeness) { file.rounds.push((picture, Shown { number: round.number, likeness: likeness as f64, kept: round.kept, saved: false })) }
                    cx.notify();
                })
                .ok();
            }
            let traced = work.await;
            // Taken off the list meanwhile, it leaves nothing behind.
            let wanted = this.update(cx, |this, _| this.to_svg.entry(id).is_some()).unwrap_or(false);
            let (state, saved) = match traced {
                Ok(_) if !wanted => (State::Ready, 0),
                Ok(traced) => {
                    let saved = traced.saved;
                    let state = cx.background_executor().spawn(async move {
                        // Beside the picture; a pasted one has no folder, and what is made of it goes to the person's documents.
                        let to = path.map(|path| path.with_extension("svg")).or_else(|| Some(documents?.join(format!("{name}.svg"))));
                        let path = to.and_then(|to| wisp_net::convert::save(&to, traced.svg.as_bytes(), true).ok());
                        State::Done { note: ending(&traced.ended), size: traced.svg.len() as u64, svg: if path.is_some() { String::new() } else { traced.svg }, path }
                    });
                    (state.await, saved)
                }
                Err(why) => (State::Failed(crate::i18n::phrase(&why)), 0),
            };
            this.update(cx, |this, cx| {
                this.to_svg.running = false;
                if let Some(file) = this.to_svg.entry(id) {
                    // Stopped before anything was drawn: as it was, not a failure.
                    let stopped = matches!(&file.state, State::Running(stop) if stop.load(Ordering::Relaxed));
                    file.state = if stopped && matches!(state, State::Failed(_)) { State::Ready } else { state };
                    for (_, shown) in &mut file.rounds { shown.saved = shown.number == saved }
                }
                this.svg_next(cx);
                if !this.svg_shown() && !this.to_svg.running && !this.to_svg.files.is_empty() {
                    this.say_with(t("图片转 SVG 结束"), t("查看"), Cmd::ToSvg(Do::Open), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn render_to_svg(&self, cx: &mut Context<Self>) -> AnyElement {
        let files = &self.to_svg.files;
        let ready = files.iter().any(|file| matches!(file.state, State::Ready | State::Failed(_)));
        let profile = self.svg_profile();
        let model = if profile.missing().is_some() { t("未配置模型").to_string() } else { profile.model.trim().to_string() };
        let paste = crate::shortcuts::pretty("secondary-v");
        let head = ui::column_head()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("图片转 SVG")))
            .when(!files.is_empty(), |d| {
                d.child(ui::ghost_button("to-svg-paste", None, Some(tf!("粘贴图片 {paste}", "Paste a picture {paste}").into())).on_click(self.on(Cmd::ToSvg(Do::Paste), cx)))
                    .child(ui::ghost_button("to-svg-add", Some("plus"), Some(t("添加图片").into())).on_click(self.on(Cmd::ToSvg(Do::Ask), cx)))
            });
        let options = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(Theme::line())
            .child(option("to-svg-model", t("模型"), &model, self.on_menu(MenuKind::SvgModel, cx)))
            .child(div().flex().items_center().gap(px(6.)).child(div().flex_none().text_color(Theme::text_tertiary()).child(t("最多几轮"))).child(segmented(
                "to-svg-rounds",
                vec![("3", Cmd::ToSvg(Do::Rounds(OFFERED[0]))), ("6", Cmd::ToSvg(Do::Rounds(OFFERED[1]))), ("12", Cmd::ToSvg(Do::Rounds(OFFERED[2])))],
                OFFERED.iter().position(|n| *n == self.to_svg.rounds).unwrap_or(1),
                self,
                cx,
            )))
            .child(div().flex_1())
            .child(ui::primary_button("to-svg-start", t("开始")).when(!ready, |d| d.opacity(0.4).cursor_default()).when(ready, |d| d.on_click(self.on(Cmd::ToSvg(Do::Start), cx))));
        let mut list = div().id("to-svg-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.to_svg.scroll).px(px(16.)).pb(px(16.));
        if files.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .pt(px(72.))
                    .pb(px(24.))
                    .child(ui::icon("image", 34., Theme::text_placeholder()))
                    .child(div().text_size(text_px(16.)).child(tf!("把图片拖到这里，或者直接粘贴（{paste}）", "Drop pictures here, or paste one ({paste})")))
                    .child(ui::secondary_button("to-svg-pick", t("或选择文件…")).on_click(self.on(Cmd::ToSvg(Do::Ask), cx))),
            );
        }
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .py(px(14.))
                .text_size(text_px(12.))
                .text_color(Theme::text_secondary())
                .child(t("适合示意图、流程图、统计图和图标；照片画不成。图片会发给上面选的模型，每一轮是一次请求，越强的模型画得越像。"))
                .child(t("结果保存在原图旁边，粘贴的图片保存到「文档」文件夹。图是照着重画的，请对照原图核对文字、数字和数据点。")),
        );
        for file in files { list = list.child(self.svg_row(file, cx)) }
        crate::toolbox::tool_page("to-svg", self.on(Cmd::ToSvg(Do::Close), cx), head, div().flex().flex_col().flex_1().min_h_0().child(options).child(list))
    }

    fn svg_row(&self, file: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let id = file.id;
        let secondary = Theme::text_secondary();
        let (status, color) = match &file.state {
            State::Ready => (String::new(), secondary),
            State::Waiting => (t("排队中").into(), secondary),
            State::Running(stop) if stop.load(Ordering::Relaxed) => (t("正在停止…").into(), secondary),
            State::Running(_) => (tf!("正在画第 {} 轮…", "Drawing round {}…", file.at), secondary),
            State::Failed(why) => (why.clone(), Theme::danger()),
            State::Done { note, .. } => (note.clone().unwrap_or_default(), secondary),
        };
        let running = matches!(&file.state, State::Running(stop) if !stop.load(Ordering::Relaxed));
        let stop = match &file.state {
            State::Running(_) if running && !file.rounds.is_empty() => Some(t("停止，用最像的一版")),
            State::Running(_) if running => Some(t("停止")),
            State::Waiting => Some(t("取消")),
            _ => None,
        };
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(text_px(24.))
            .when(matches!(file.state, State::Running(_)), |d| d.child(ui::spinner(("to-svg-busy", id), 15., Theme::accent())))
            .child(div().id(("to-svg-name", id)).min_w_0().truncate().font_weight(FontWeight::MEDIUM).when_some(file.path.as_ref(), |d, path| d.tooltip(ui::tip(path.display().to_string()))).child(ui::one_line(&file.name)))
            .when(!status.is_empty() && !matches!(file.state, State::Failed(_)), |d| d.child(div().flex_none().text_color(color).child(status.clone())))
            .when_some(stop, |d, words| d.child(ui::secondary_button(("to-svg-stop", id), words).h(text_px(24.)).px(px(8.)).text_size(text_px(12.)).on_click(self.on(Cmd::ToSvg(Do::Stop(id)), cx))))
            .child(div().flex_1())
            .child(ui::icon_action(("to-svg-remove", id), "x", Theme::text_tertiary(), t("从列表移走，文件不动")).on_click(self.on(Cmd::ToSvg(Do::Remove(id)), cx)));
        let made = match &file.state {
            State::Done { path: Some(path), size, .. } => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(ui::icon("check", 13., Theme::success()))
                    .child(
                        div()
                            .id(("to-svg-show", id))
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .text_color(Theme::accent())
                            .tooltip(ui::tip(path.display().to_string()))
                            .child(ui::one_line(&path.file_name().unwrap_or_default().to_string_lossy()))
                            .on_click(self.on(Cmd::ToSvg(Do::Show(path.clone())), cx)),
                    )
                    .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(wisp_core::model::file_size(*size)))
                    .child(ui::icon_action(("to-svg-folder", id), "folder-open", Theme::text_tertiary(), ui::reveal_label()).on_click(self.on(Cmd::RevealPath(path.clone()), cx))),
            ),
            State::Done { path: None, .. } => Some(div().flex().items_center().gap(px(8.)).child(t("没有写进文件夹。")).child(ui::secondary_button(("to-svg-save", id), t("另存为…")).on_click(self.on(Cmd::ToSvg(Do::Save(id)), cx)))),
            _ => None,
        };
        let pictures = div()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(crate::chat::figure(SharedString::from(format!("to-svg-own-{id}")), &file.picture, self, cx).w(px(232.)).h(px(156.)))
                    .child(div().px(px(2.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("原图"))),
            )
            .children(file.rounds.iter().map(|(picture, shown)| crate::chat::round(SharedString::from(format!("to-svg-{id}-{}", shown.number)), picture, *shown, self, cx)));
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(10.))
            .py(px(14.))
            .border_b_1()
            .border_color(Theme::line())
            .child(line)
            .when(matches!(file.state, State::Failed(_)), |d| d.child(div().text_color(color).line_height(text_px(20.)).child(status)))
            .children(made)
            .child(pictures)
            .into_any_element()
    }

    /// Steps of a scripted window (`WISP_STUDY_DEV`): `filesvg` opens the page, `add=<file>|<file>`, `paste` (what the
    /// clipboard holds; `paste=<file>` a file as if it were), `rounds=<n>`, `start`, `stop=<n>` and `remove=<n>` (from 0), `close`.
    #[cfg(debug_assertions)]
    pub(crate) fn svg_step(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, rest) = arg.split_once('=').unwrap_or((arg, ""));
        let nth = rest.parse::<usize>().ok().and_then(|n| self.to_svg.files.get(n)).map(|file| file.id);
        let what = match name {
            "" => Do::Open,
            "add" => return self.svg_add(rest.split('|').map(PathBuf::from).collect(), cx),
            // As pasted, without taking the clipboard from whoever is at the computer.
            "paste" if !rest.is_empty() => return self.svg_take(std::fs::read(rest).ok().map(|bytes| (None, bytes)).into_iter().collect(), cx),
            "paste" => Do::Paste,
            "rounds" => Do::Rounds(rest.parse().unwrap_or(ROUNDS)),
            "start" => Do::Start,
            "stop" => { let Some(id) = nth else { return }; Do::Stop(id) }
            "remove" => { let Some(id) = nth else { return }; Do::Remove(id) }
            "close" => Do::Close,
            _ => return,
        };
        self.run(Cmd::ToSvg(what), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::given;
    use std::io::Cursor;

    #[test]
    fn a_model_is_given_a_kind_of_picture_it_reads() {
        let encoded = |format| {
            let mut out = Cursor::new(vec![]);
            image::DynamicImage::ImageRgb8(image::RgbImage::new(40, 30)).write_to(&mut out, format).unwrap();
            out.into_inner()
        };
        // As it was where it can be; what the clipboard hands over as TIFF, and a GIF, as a PNG.
        for (format, kept) in [(image::ImageFormat::Png, true), (image::ImageFormat::Jpeg, true), (image::ImageFormat::Tiff, false), (image::ImageFormat::Gif, false)] {
            let bytes = encoded(format);
            let made = given(bytes.clone(), &crate::picture::prepare(bytes.clone()).unwrap()).unwrap();
            assert!(wisp_core::figure::picture_kind(&made).is_some());
            assert_eq!(made == bytes, kept);
        }
    }
}
