//! 工具 › 转换文档. Office files go to PDF. Only PDFs need a choice of format and layout.
//! Jobs remember the options at Start, even when more files are added or the page is left.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::places::{Choose, Pick};
use crate::settings::segmented;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::{Path, PathBuf};
use wisp_core::{convert::{Kind, EXTENSIONS}, model::file_size};

#[derive(Clone, Debug, PartialEq)]
pub enum Do { Open, Close, Ask, Slides(bool), Image(bool), Start, Remove(usize), Save(usize), Show(PathBuf) }

#[derive(Clone, Copy, PartialEq)]
struct Job { target: Kind, image: bool }

enum State {
    Ready,
    Waiting(Job),
    Running(Job),
    Failed(String),
    Done { job: Job, pages: usize, pictures: usize, size: u64, path: Option<PathBuf>, bytes: Vec<u8> },
}

struct Entry {
    id: usize,
    source: Kind,
    path: PathBuf,
    state: State,
}

impl Entry {
    fn pending(&self, pdf: Job) -> Option<Job> {
        let job = if self.source == Kind::Pdf { pdf } else { Job { target: Kind::Pdf, image: false } };
        match self.state {
            State::Ready | State::Failed(_) => Some(job),
            State::Done { job: last, path: Some(_), .. } if job != last => Some(job),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Convert {
    pub(crate) open: bool,
    files: Vec<Entry>,
    count: usize,
    slides: bool,
    image: bool,
    running: bool,
    scroll: ScrollHandle,
}

impl Convert {
    pub(crate) fn busy(&self) -> bool { self.running }

    fn pdf(&self) -> Job { Job { target: if self.slides { Kind::Slides } else { Kind::Word }, image: self.image } }

    fn entry(&mut self, id: usize) -> Option<&mut Entry> { self.files.iter_mut().find(|file| file.id == id) }
}

impl Workspace {
    pub(crate) fn convert_shown(&self) -> bool {
        self.convert.open && !self.pdf_mode_open() && self.lib.is_none() && self.settings_view.is_none() && self.tutorials.is_none() && !self.home.open
    }

    pub(crate) fn convert_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open | Do::Close => {
                if what == Do::Open { self.clear_for_tools(window, cx) }
                self.convert.open = what == Do::Open;
                window.focus(&self.focus);
            }
            Do::Ask => {
                let picked = self.pick_paths(Pick::Documents, Choose::Files, t("添加"), Some(EXTENSIONS.map(SharedString::from).to_vec()), cx);
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else { return };
                    this.update(cx, |this, cx| this.convert_add(paths, cx)).ok();
                }).detach();
            }
            Do::Image(image) => self.convert.image = image,
            Do::Slides(slides) => self.convert.slides = slides,
            Do::Start => {
                let pdf = self.convert.pdf();
                for entry in &mut self.convert.files {
                    if let Some(job) = entry.pending(pdf) { entry.state = State::Waiting(job) }
                }
                self.convert_next(cx);
            }
            Do::Remove(id) => self.convert.files.retain(|file| file.id != id),
            Do::Show(path) => {
                if !path.exists() { return self.fail(t("这个文件已经不在原处了。"), cx) }
                if Kind::of(&path) == Some(Kind::Pdf) { self.read_pdf(path, false, window, cx) } else { cx.open_with_system(&path) }
            }
            Do::Save(id) => {
                let Some(file) = self.convert.entry(id) else { return };
                let State::Done { job, path: None, .. } = file.state else { return };
                let suggested = file.path.with_extension(job.target.extension());
                let picked = self.pick_new_path(Pick::DocumentsOut, suggested.parent().unwrap_or(Path::new("")), &suggested.file_name().unwrap_or_default().to_string_lossy(), cx);
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(to))) = picked.await else { return };
                    this.update(cx, |this, cx| {
                        let Some(State::Done { path, bytes, .. }) = this.convert.entry(id).map(|file| &mut file.state) else { return };
                        if path.is_some() { return }
                        match wisp_net::convert::save(&to, bytes, false) {
                            Ok(saved) => (*path, *bytes) = (Some(saved), vec![]),
                            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => this.fail(t("文件已存在，请换一个名字。"), cx),
                            Err(err) => this.fail(err.to_string(), cx),
                        }
                        cx.notify();
                    }).ok();
                }).detach();
            }
        }
        cx.notify();
    }

    pub(crate) fn convert_add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut refused = false;
        for path in paths {
            let Some(source) = Kind::of(&path).filter(|_| path.is_file()) else { refused = true; continue };
            if let Some(entry) = self.convert.files.iter_mut().find(|entry| entry.path == path) {
                if matches!(entry.state, State::Done { path: Some(_), .. } | State::Failed(_)) { entry.state = State::Ready }
                continue;
            }
            self.convert.count += 1;
            self.convert.files.push(Entry { id: self.convert.count, source, path, state: State::Ready });
        }
        if refused { self.fail(t("请选择 PDF、Word（.doc、.docx）或 PowerPoint（.ppt、.pptx）。"), cx) }
        cx.notify();
    }

    fn convert_next(&mut self, cx: &mut Context<Self>) {
        if self.convert.running { return }
        let Some(entry) = self.convert.files.iter_mut().find(|e| matches!(e.state, State::Waiting(_))) else { return };
        let State::Waiting(job) = entry.state else { return };
        entry.state = State::Running(job);
        let (id, input) = (entry.id, entry.path.clone());
        self.convert.running = true;
        let path = input.clone();
        let work = cx.background_executor().spawn(async move { wisp_net::convert::file(&path, job.target, !job.image) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let wanted = this.update(cx, |this, _| this.convert.entry(id).is_some()).unwrap_or(false);
            let state = match result {
                Ok(made) if wanted => cx.background_executor().spawn(async move {
                    let path = wisp_net::convert::save(&input.with_extension(job.target.extension()), &made.bytes, true).ok();
                    State::Done { job, pages: made.pages, pictures: made.pictures, size: made.bytes.len() as u64, bytes: if path.is_some() { vec![] } else { made.bytes }, path }
                }).await,
                Ok(_) => State::Ready,
                Err(err) => State::Failed(crate::i18n::phrase(&err.to_string())),
            };
            this.update(cx, |this, cx| {
                this.convert.running = false;
                if let Some(file) = this.convert.entry(id) { file.state = state }
                this.convert_next(cx);
                if !this.convert_shown() && !this.convert.running && !this.convert.files.is_empty() {
                    this.say_with(t("文档转换结束"), t("查看"), Cmd::Convert(Do::Open), cx);
                }
                cx.notify();
            }).ok();
        }).detach();
    }

    pub(crate) fn render_convert(&self, cx: &mut Context<Self>) -> AnyElement {
        let files = &self.convert.files;
        let pdf = self.convert.pdf();
        let ready = files.iter().any(|entry| entry.pending(pdf).is_some());
        let has_pdf = files.is_empty() || files.iter().any(|entry| entry.source == Kind::Pdf);
        let head = ui::column_head().gap(px(8.))
            .child(div().flex_1().min_w_0().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("转换文档")))
            .child(ui::ghost_button("convert-add", Some("plus"), Some(t("添加文件").into())).on_click(self.on(Cmd::Convert(Do::Ask), cx)));
        let options = div().flex().flex_wrap().flex_none().items_center().gap(px(12.)).px(px(16.)).py(px(12.)).border_b_1().border_color(Theme::line())
            .when(has_pdf, |d| d.child(t("PDF 转为"))
                .child(segmented("convert-format", vec![("Word", Cmd::Convert(Do::Slides(false))), ("PowerPoint", Cmd::Convert(Do::Slides(true)))], usize::from(self.convert.slides), self, cx))
                .child(segmented("convert-layout", vec![(t("可编辑文字"), Cmd::Convert(Do::Image(false))), (t("整页图片"), Cmd::Convert(Do::Image(true)))], usize::from(self.convert.image), self, cx)))
            .when(!has_pdf, |d| d.child(t("Word 和 PowerPoint 转为 PDF")))
            .child(div().flex_1())
            .child(ui::primary_button("convert-start", t("开始转换")).when(!ready, |d| d.opacity(0.4).cursor_default()).when(ready, |d| d.on_click(self.on(Cmd::Convert(Do::Start), cx))));
        let mut list = div().id("convert-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.convert.scroll).px(px(16.)).pb(px(16.));
        if files.is_empty() {
            list = list.child(div().flex().flex_col().items_center().gap(px(10.)).pt(px(72.)).pb(px(24.))
                .child(ui::icon("arrow-left-right", 34., Theme::text_placeholder()))
                .child(div().text_size(text_px(16.)).child(t("把 PDF、Word 或 PowerPoint 文件拖到这里")))
                .child(ui::secondary_button("convert-pick", t("或选择文件…")).on_click(self.on(Cmd::Convert(Do::Ask), cx))));
        }
        let hint = if self.convert.image { t("每页保留为一张图片，文字不可编辑。") } else { t("尽量还原文字和版式，字体与间距可能变化。图形、扫描页和无法分离的文字保留为图片。") };
        list = list.child(div().flex().flex_col().gap(px(5.)).py(px(14.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
            .when(has_pdf, |d| d.child(hint))
            .child(t("Word 和 PowerPoint 文件会转为 PDF，需要本机安装 LibreOffice 或 Windows 版 Microsoft Office。"))
            .child(t("转换在本机完成，结果保存在原文件旁边。")));
        for entry in files { list = list.child(self.convert_row(entry, cx)) }
        crate::toolbox::tool_page("convert", self.on(Cmd::Convert(Do::Close), cx), head, div().flex().flex_col().flex_1().min_h_0().child(options).child(list))
    }

    fn convert_row(&self, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let id = entry.id;
        let pending = entry.pending(self.convert.pdf());
        let icon = match entry.source { Kind::Pdf => "files", Kind::Word => "file-text", Kind::Slides => "presentation" };
        let (job, status) = match &entry.state {
            State::Ready => (pending.unwrap(), String::new()),
            State::Waiting(job) => (*job, t("排队中").into()),
            State::Running(job) => (*job, t("正在转换…").into()),
            State::Failed(why) => (pending.unwrap(), why.clone()),
            State::Done { job, pages, pictures, size, .. } => {
                let mut status = tf!("{pages} 页 · {}", "{pages} pages · {}", file_size(*size));
                if *pictures > 0 && !job.image { status.push_str(&tf!(" · 其中 {pictures} 页为图片", " · {pictures} image-only")) }
                (*job, status)
            }
        };
        let route = format!("{} → {}", entry.source.label(), job.target.label());
        let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
        let mut info = div().flex().flex_col().flex_1().min_w_0().gap(px(5.))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().id(("convert-name", id)).min_w_0().truncate().font_weight(FontWeight::MEDIUM).tooltip(ui::tip(entry.path.display().to_string())).child(ui::one_line(&name)))
                .child(div().flex_none().text_color(Theme::text_secondary()).child(route)))
            .when(!status.is_empty(), |d| d.child(div().text_color(if matches!(entry.state, State::Failed(_)) { Theme::danger() } else { Theme::text_secondary() }).child(status)));
        if let State::Done { path, .. } = &entry.state {
            if let Some(path) = path {
                info = info.child(div().flex().items_center().gap(px(6.))
                    .child(ui::icon("check", 13., Theme::success()))
                    .child(div().id(("convert-show", id)).min_w_0().truncate().cursor_pointer().text_color(Theme::accent()).tooltip(ui::tip(path.display().to_string()))
                        .child(ui::one_line(&path.file_name().unwrap_or_default().to_string_lossy())).on_click(self.on(Cmd::Convert(Do::Show(path.clone())), cx)))
                    .child(ui::icon_action(("convert-folder", id), "folder-open", Theme::text_tertiary(), ui::reveal_label()).on_click(self.on(Cmd::RevealPath(path.clone()), cx))));
            } else {
                info = info.child(div().flex().items_center().gap(px(8.)).child(t("原文件所在的文件夹写不进去。"))
                    .child(ui::secondary_button(("convert-save", id), t("另存为…")).on_click(self.on(Cmd::Convert(Do::Save(id)), cx))));
            }
        }
        div().flex().w_full().gap(px(12.)).py(px(14.)).border_b_1().border_color(Theme::line())
            .child(if matches!(entry.state, State::Running(_)) { ui::spinner(("convert-busy", id), 17., Theme::accent()).into_any_element() } else { ui::icon(icon, 17., Theme::text_tertiary()).into_any_element() })
            .child(info)
            .child(ui::icon_action(("convert-remove", id), "x", Theme::text_tertiary(), t("从列表移走，文件不动")).on_click(self.on(Cmd::Convert(Do::Remove(id)), cx)))
            .into_any_element()
    }
}
