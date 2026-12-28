//! 版面模型 in 设置 › AI › 任务 › 文字识别 (`wisp_core::doclayout`): the row that fetches PP-DocLayoutV4, or takes a file
//! of it the person has already, switches it off and on, and removes it. The app does not bring the model and never
//! fetches it by itself: 137 MB, for those who read scans. Without it pages are read as before.
//!
//! Under it, once the model is there, the row 加快版面模型: ONNX Runtime, fetched or removed the same way. It is tried on
//! this computer before it is kept, so there is nothing to switch: it is there and used, or it is not there.
//!
//! A download is the window's and not the page's: 设置 may be closed while it runs.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::places::{Choose, Pick};
use crate::settings::{button, link_button, switch};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use wisp_core::doclayout;

/// What the row's buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Fetch,
    Stop,
    /// Take a file of the model the person has.
    Choose,
    /// Stop using the person's own file; the file is left where it is.
    Forget,
    /// Delete the one the app fetched.
    Remove,
    Toggle,
    /// ONNX Runtime, which runs the model faster.
    FetchRuntime,
    StopRuntime,
    RemoveRuntime,
}

/// Where fetching the model stands.
#[derive(Default)]
pub(crate) enum Fetch {
    #[default]
    Idle,
    /// How many bytes came, and the word to stop.
    Running(Arc<(AtomicU64, AtomicBool)>),
    Failed(String),
}

/// Bytes as the row counts them.
fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

impl Fetch {
    fn stop(&self) {
        if let Fetch::Running(state) = self { state.1.store(true, Ordering::Relaxed) }
    }
}

impl Workspace {
    pub(crate) fn run_layout_model(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Fetch => self.fetch_for_layout(false, cx),
            Do::Stop => self.layout_fetch.stop(),
            Do::FetchRuntime => self.fetch_for_layout(true, cx),
            Do::StopRuntime => self.runtime_fetch.stop(),
            Do::RemoveRuntime => if let Some(runtime) = doclayout::Runtime::here() {
                let folder = runtime.place();
                // On Windows a library that is reading a file just now cannot be removed.
                if let Err(err) = std::fs::remove_dir_all(&folder) && folder.exists() { self.fail(tf!("ONNX Runtime 没有删掉：{err}", "ONNX Runtime was not deleted: {err}"), cx) }
            },
            Do::Choose => self.choose_layout_model(cx),
            Do::Forget => {
                self.settings.ocr.layout_file.clear();
                self.save_settings(cx);
            }
            Do::Remove => {
                let file = doclayout::place();
                if let Err(err) = std::fs::remove_file(&file) && file.exists() { self.fail(tf!("模型没有删掉：{err}", "The model was not deleted: {err}"), cx) }
                // Its own folder goes with it, unless something else was put there.
                if let Some(folder) = file.parent() { std::fs::remove_dir(folder).ok(); }
            }
            Do::Toggle => {
                self.settings.ocr.layout_off = !self.settings.ocr.layout_off;
                self.save_settings(cx);
            }
        }
        cx.notify();
    }

    /// Fetch the model, or ONNX Runtime for it.
    fn fetch_for_layout(&mut self, runtime: bool, cx: &mut Context<Self>) {
        let fetch = move |this: &mut Self, now: Fetch| *(if runtime { &mut this.runtime_fetch } else { &mut this.layout_fetch }) = now;
        let running = move |this: &Self| matches!(if runtime { &this.runtime_fetch } else { &this.layout_fetch }, Fetch::Running(_));
        if running(self) { return }
        let state = Arc::new((AtomicU64::new(0), AtomicBool::new(false)));
        fetch(self, Fetch::Running(state.clone()));
        let model = self.layout_model_file();
        let work = cx.background_executor().spawn(async move {
            let told = |bytes| {
                state.0.store(bytes, Ordering::Relaxed);
                !state.1.load(Ordering::Relaxed)
            };
            if runtime { wisp_net::doclayout::fetch_runtime(&model, &told) } else { wisp_net::doclayout::fetch(&told) }
        });
        // The count on the row moves twice a second, while the row is on show.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let more = this.update(cx, |this, cx| {
                    if this.settings_view.is_some() { cx.notify() }
                    running(this)
                });
                if !more.unwrap_or(false) { break }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                fetch(this, Fetch::Idle);
                match done {
                    Ok(()) if runtime => this.say(t("ONNX Runtime 已下载好，版面模型之后用它来跑。"), cx),
                    Ok(()) => {
                        // Asked for: it is used, whatever was switched off before it was there.
                        this.settings.ocr.layout_off = false;
                        this.save_settings(cx);
                        let used = wisp_core::ocr::ready(&this.settings, "").is_ok_and(|ready| ready.layout.is_some());
                        this.say(if used { t("版面模型已下载好，之后识别扫描件时会用上。") } else { t("版面模型已下载好，改用系统文字识别后会用上。") }, cx);
                    }
                    Err(why) if why == wisp_net::doclayout::STOPPED => {}
                    Err(why) => fetch(this, Fetch::Failed(why)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The model's file: the person's own, or where the app keeps the one it fetches.
    fn layout_model_file(&self) -> PathBuf {
        let own = self.settings.ocr.layout_file.trim();
        if own.is_empty() { doclayout::place() } else { PathBuf::from(own) }
    }

    fn choose_layout_model(&mut self, cx: &mut Context<Self>) {
        let picked = self.pick_paths(Pick::LayoutModel, Choose::File, t("选择"), Some(vec!["onnx".into()]), cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(file) = paths.into_iter().next() else { return };
            // Read once now: another model is told here, and not at the first scan.
            let asked = file.clone();
            let opened = cx.background_executor().spawn(async move { wisp_net::doclayout::Layout::open(&asked).map(drop) }).await;
            this.update(cx, |this, cx| match opened {
                Ok(()) => {
                    this.settings.ocr.layout_file = file.display().to_string();
                    this.settings.ocr.layout_off = false;
                    this.layout_fetch = Fetch::Idle;
                    this.save_settings(cx);
                    cx.notify();
                }
                Err(_) => this.fail(tf!("「{}」不是 {}，没有使用。", "“{}” is not {}, so it is not used.", file.file_name().unwrap_or_default().to_string_lossy(), doclayout::NAME), cx),
            })
            .ok();
        })
        .detach();
    }

    /// The row under the engines of 文字识别, set in as they are.
    pub(crate) fn layout_model_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let set = &self.settings.ocr;
        let own = set.layout_file.trim();
        let there = self.layout_model_file().is_file();
        let link = |id: &'static str, label: &'static str, what: Do, cx: &mut Context<Self>| link_button(id, label).on_click(self.on(Cmd::LayoutModel(what), cx));
        let about = t("可选，配合系统文字识别用：先认出标题、正文、表格、图和图注，按阅读顺序读，把横着、倒着、拍歪的页摆正。在这台电脑上运行，文件不上传。");
        let mut lines: Vec<(SharedString, Hsla)> = vec![(about.into(), Theme::text_tertiary())];
        // Another engine reads the pages: said before 137 MB are fetched for nothing, too.
        let engine = wisp_core::ocr::ready(&self.settings, "").ok().map(|ready| ready.engine);
        if let Some(engine) = engine.filter(|engine| engine.key != wisp_core::ocr::SYSTEM) {
            let name = t(engine.name);
            lines.push((tf!("现在用的是{name}，改用系统文字识别后它才起作用。", "{name} is in use now; this takes effect once system text recognition is used.").into(), Theme::text_secondary()));
        }
        let mut controls = div().flex().flex_none().items_center().gap(px(8.));
        match &self.layout_fetch {
            Fetch::Running(state) => {
                let (came, all) = (megabytes(state.0.load(Ordering::Relaxed)), megabytes(doclayout::BYTES));
                lines.push((tf!("正在下载：{came} / {all} MB", "Downloading: {came} of {all} MB").into(), Theme::text_secondary()));
                controls = controls.child(button("layout-stop", t("停止")).on_click(self.on(Cmd::LayoutModel(Do::Stop), cx)));
            }
            _ if there => {
                if !own.is_empty() { lines.push((tf!("使用你选的文件：{own}", "Using the file you chose: {own}").into(), Theme::text_tertiary())) }
                controls = controls
                    .child(if own.is_empty() { link("layout-remove", t("删除"), Do::Remove, cx) } else { link("layout-forget", t("不用这个文件"), Do::Forget, cx) })
                    .child(switch("layout-on", !set.layout_off).on_click(self.on(Cmd::LayoutModel(Do::Toggle), cx)));
            }
            _ if !own.is_empty() => {
                lines.push((tf!("找不到你选的文件：{own}", "The file you chose is not there: {own}").into(), Theme::danger()));
                controls = controls.child(link("layout-forget", t("不用这个文件"), Do::Forget, cx)).child(button("layout-choose", t("重新选择")).on_click(self.on(Cmd::LayoutModel(Do::Choose), cx)));
            }
            state => {
                let failed = if let Fetch::Failed(why) = state { Some(why) } else { None };
                if let Some(why) = failed { lines.push((tf!("没有下载好：{}", "Not downloaded: {}", crate::i18n::reasons(why)).into(), Theme::danger())) }
                let size = megabytes(doclayout::BYTES);
                controls = controls
                    .child(link("layout-choose", t("选择本地文件"), Do::Choose, cx))
                    .child(button("layout-fetch", if failed.is_some() { t("重试").to_string() } else { tf!("下载（{size} MB）", "Download ({size} MB)") }).on_click(self.on(Cmd::LayoutModel(Do::Fetch), cx)));
            }
        }
        let in_use = there && !set.layout_off && wisp_core::ocr::ready(&self.settings, "").is_ok_and(|ready| ready.layout.is_some());
        layout_row(t("版面模型"), doclayout::NAME.into(), in_use, lines, controls)
    }

    /// The row under it: what runs the model faster. Only with the model there, and where there is one for the computer.
    pub(crate) fn layout_runtime_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let runtime = doclayout::Runtime::here()?;
        let there = doclayout::runtime().is_some();
        if !there && !self.layout_model_file().is_file() { return None }
        let about = t("可选，用 ONNX Runtime 跑版面模型，比自带的快几倍；页数多的文件还会试着用显卡，确实更快才用。");
        let mut lines: Vec<(SharedString, Hsla)> = vec![(about.into(), Theme::text_tertiary())];
        let (came, all) = (|state: &Arc<(AtomicU64, AtomicBool)>| state.0.load(Ordering::Relaxed), megabytes(runtime.bytes));
        let controls = div().flex().flex_none().items_center().gap(px(8.));
        let controls = match &self.runtime_fetch {
            Fetch::Running(state) if came(state) >= runtime.bytes => {
                lines.push((t("下载好了，正在试运行…").into(), Theme::text_secondary()));
                controls
            }
            Fetch::Running(state) => {
                let came = megabytes(came(state));
                lines.push((tf!("正在下载：{came} / {all} MB", "Downloading: {came} of {all} MB").into(), Theme::text_secondary()));
                controls.child(button("runtime-stop", t("停止")).on_click(self.on(Cmd::LayoutModel(Do::StopRuntime), cx)))
            }
            _ if there => controls.child(link_button("runtime-remove", t("删除")).on_click(self.on(Cmd::LayoutModel(Do::RemoveRuntime), cx))),
            state => {
                let failed = if let Fetch::Failed(why) = state { Some(why) } else { None };
                if let Some(why) = failed { lines.push((tf!("没有装好：{}", "Not installed: {}", crate::i18n::reasons(why)).into(), Theme::danger())) }
                controls.child(button("runtime-fetch", if failed.is_some() { t("重试").to_string() } else { tf!("下载（{all} MB）", "Download ({all} MB)") }).on_click(self.on(Cmd::LayoutModel(Do::FetchRuntime), cx)))
            }
        };
        // On trial it is there already, and may yet be taken away.
        let in_use = there && !matches!(self.runtime_fetch, Fetch::Running(_)) && wisp_core::ocr::ready(&self.settings, "").is_ok_and(|ready| ready.layout.is_some());
        Some(layout_row(t("加快版面模型"), format!("ONNX Runtime {}", runtime.version).into(), in_use, lines, controls))
    }
}

/// A row of 文字识别 with what it is called, whose it is, whether it is in use, what is said of it and its buttons.
fn layout_row(title: &'static str, name: SharedString, in_use: bool, lines: Vec<(SharedString, Hsla)>, controls: Div) -> AnyElement {
    crate::settings_find::marked(div(), title)
        .flex()
        .items_center()
        .gap(px(16.))
        .w_full()
        .min_h(px(48.))
        .pl(px(64.))
        .pr(px(16.))
        .py(px(8.))
        .child(
            div().flex().flex_col().flex_1().min_w_0().gap(px(2.))
                .child(div().flex().items_center().gap(px(8.)).min_h(text_px(22.)).child(div().flex_none().child(title)).child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(name)).when(in_use, |d| d.child(ui::chip(t("使用中"), Theme::accent(), Theme::accent_soft()))))
                .children(lines.into_iter().map(|(said, color)| div().text_size(text_px(12.)).line_height(text_px(17.)).text_color(color).child(said))),
        )
        .child(controls)
        .into_any_element()
}
