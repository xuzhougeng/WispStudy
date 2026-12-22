//! A manuscript written in LaTeX, set: the button PDF of its bar has the person's own TeX (`tex_page.rs`) set the whole
//! of it (`Store::manuscript_latex`, `wisp_net::tex::compile`) and shows the pages in the manuscript's place, as 预览
//! does, with what LaTeX had to say of it: each fault in the person's words, a click on it goes to its line in the
//! section it is of. The eye needs no TeX: it reads the LaTeX itself (`tex::read`, `Workspace::section_read`).
//!
//! It is set in a folder of its own beside the settings (`tex/<manuscript>`), not in the library: what LaTeX leaves
//! there makes the next time quicker and is nothing to sync. One manuscript is set at a time; asked again, the run
//! before is stopped.

use crate::app::{Cmd, Library, MenuKind, Modal, Workspace};
use crate::i18n::t;
use crate::input::TextInput;
use crate::pdf::{Reply, Request, worker};
use crate::places::Pick;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use wisp_core::manuscript::{Format, Manuscript};
use wisp_core::tex;
use wisp_core::texrun::{self, Fault};

/// The widest a page is drawn, and the room between two and round them.
const PAGE_W: f32 = 860.;
const GAP: f32 = 14.;
/// Pages' pictures kept: those farthest from the view go first.
const KEEP: usize = 10;
/// Faults listed over the pages; how many more there are is said.
const LISTED: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// TeX in 设置 › 写作: look for a TeX again, read the prompt that has one installed or put it away, copy it; to that setting.
    Find,
    Prompt,
    CopyPrompt,
    Settings,
    /// 新建稿件's dialog: what the manuscript is written in.
    Format(Format),
    /// 设置 › 写作: what a new one is written in unless its dialog says otherwise.
    NewFormat(Format),
    /// The pages in the manuscript's place, or the manuscript again.
    Show(bool),
    /// 重新排版.
    Set,
    /// To the line a fault is of.
    Fault(usize),
    /// 存为 PDF….
    Save,
    /// 导言区…: its dialog.
    Preamble,
}

/// What came of setting a manuscript.
struct Shown {
    manuscript: String,
    /// What it was set from (`print`): the text may have changed since.
    from: u64,
    pages: Option<Entity<Pages>>,
    pdf: Option<PathBuf>,
    /// Each fault, with the section it is of (none for the preamble) and the line there.
    faults: Vec<(Fault, Option<(Option<String>, usize)>)>,
    /// Nothing came of it: why.
    error: Option<String>,
}

#[derive(Default)]
pub struct Setting {
    pub shown: bool,
    done: Option<Shown>,
    /// The manuscript being set, and what stops that.
    running: Option<(String, Stop)>,
}

/// Stops a run when it is let go of: another was asked for, or the library was closed.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What a manuscript is set from.
fn print(manuscript: &Manuscript, style: &str) -> u64 {
    let sections: Vec<(&str, u8, &str)> = manuscript.sections.iter().map(|s| (s.name.as_str(), s.level, s.body.as_str())).collect();
    crate::memo::key((&manuscript.title, &manuscript.language, &manuscript.layout, &manuscript.preamble, style, sections))
}

/// What the numbers a section's text shows are made of: the sections before it, whose headings, figures and
/// labels it counts on from and refers to.
pub(crate) fn numbered(manuscript: &Manuscript) -> u64 {
    print(manuscript, "")
}

// ---- a section as the preview reads it

/// A section's text for the preview: Markdown, and the labels of its citations. One in LaTeX is read as Markdown with
/// its citations already in it, and places go between the two (`tex::Read`).
#[derive(Clone)]
pub(crate) struct Sheet<'a> {
    /// As it is written.
    pub written: &'a str,
    pub text: Cow<'a, str>,
    pub labels: &'a [(Range<usize>, String)],
    read: Option<Rc<tex::Read>>,
}

impl<'a> Sheet<'a> {
    pub fn plain(written: &'a str, labels: &'a [(Range<usize>, String)]) -> Sheet<'a> {
        Sheet { written, text: Cow::Borrowed(written), labels, read: None }
    }

    /// The bytes as written that a stretch of `text` came from.
    pub fn source(&self, range: Range<usize>) -> Option<Range<usize>> {
        match &self.read { Some(read) => read.source(range), None => Some(range) }
    }

    /// Where bytes as written stand in `text`.
    pub fn said(&self, range: Range<usize>) -> Option<Range<usize>> {
        match &self.read { Some(read) => read.said(range), None => Some(range) }
    }
}

/// The `n`-th section of a manuscript as the preview reads it. What is made of LaTeX is kept for the next frame: the
/// numbers of the whole manuscript, and the section read with them.
pub(crate) fn sheet<'a>(manuscript: &'a Manuscript, n: usize, labels: &'a [(Range<usize>, String)]) -> Option<Sheet<'a>> {
    let section = manuscript.sections.get(n)?;
    if section.format == Format::Markdown { return Some(Sheet::plain(&section.body, labels)) }
    crate::memo!(NUMBERS: Rc<tex::Numbers>, 4);
    crate::memo!(SHEETS: Rc<tex::Read>, 1 << 21);
    let key = print(manuscript, "");
    let numbers = NUMBERS.with(|memo| memo.get(key, || Rc::new(tex::Numbers::of(manuscript))));
    let read = SHEETS.with(|memo| memo.get_weighed(crate::memo::key((key, &section.id, &section.body, labels)), section.body.len(), || Rc::new(tex::read(&section.id, &section.body, &numbers, labels))));
    Some(Sheet { written: &section.body, text: Cow::Owned(read.md.clone()), labels: &[], read: Some(read) })
}

/// A text of a manuscript apart from it (an earlier version, a comment's words) in the Markdown it is drawn from.
pub(crate) fn aside(format: Format, text: &str) -> Cow<'_, str> {
    format.reads(text)
}

impl Library {
    pub(crate) fn sheet(&self, n: usize) -> Option<Sheet<'_>> {
        sheet(self.writing.current()?, n, self.citing.read.whole.get(n).map(Vec::as_slice).unwrap_or(&[]))
    }
}

// ---- the pages

/// The pages of a PDF one under the other, as wide as there is room for: those near the view are drawn.
struct Pages {
    sizes: Vec<(f32, f32)>,
    images: HashMap<usize, (Arc<RenderImage>, f32)>,
    pending: HashSet<usize>,
    broken: HashSet<usize>,
    failed: bool,
    requests: mpsc::Sender<Request>,
    scroll: ScrollHandle,
    _replies: Task<()>,
}

impl Pages {
    fn new(path: PathBuf, scroll: ScrollHandle, cx: &mut Context<Self>) -> Pages {
        let (requests, request_rx) = mpsc::channel();
        let (reply_tx, replies) = async_channel::unbounded();
        std::thread::Builder::new().name("tex-pages".into()).spawn(move || worker(path, request_rx, reply_tx)).ok();
        let told = cx.spawn(async move |this, cx| {
            while let Ok(reply) = replies.recv().await {
                if this.update(cx, |this: &mut Pages, cx| this.receive(reply, cx)).is_err() { break }
            }
        });
        // A page's picture stays in the window's atlas until it is let go of there.
        cx.on_release(|this: &mut Self, cx| ui::let_go(this.images.drain().map(|(_, (image, _))| image), cx)).detach();
        Pages { sizes: vec![], images: HashMap::new(), pending: HashSet::new(), broken: HashSet::new(), failed: false, requests, scroll, _replies: told }
    }

    fn receive(&mut self, reply: Reply, cx: &mut Context<Self>) {
        match reply {
            Reply::Opened(sizes) => self.sizes = sizes,
            Reply::Failed(_) | Reply::Gone(_) => self.failed = true,
            Reply::Skipped(page) => { self.pending.remove(&page); }
            Reply::Page(page, scale, _, width, height, bytes) => {
                self.pending.remove(&page);
                match image::RgbaImage::from_raw(width, height, bytes).filter(|_| width > 0 && height > 0) {
                    Some(buffer) => {
                        let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
                        if let Some((old, _)) = self.images.insert(page, (image, scale)) { ui::let_go(Some(old), cx) }
                    }
                    None => { self.broken.insert(page); }
                }
            }
            _ => return,
        }
        cx.notify();
    }
}

impl Render for Pages {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.failed { return ui::empty_state("image-broken", t("排出的 PDF 打不开"), t("再排一次；还是这样，用「存为 PDF…」存出来看看。")).size_full().into_any_element() }
        let (view, offset) = (self.scroll.bounds(), -f32::from(self.scroll.offset().y));
        let (room, height) = (f32::from(view.size.width), f32::from(view.size.height));
        // Not laid out yet: the next frame knows how wide it is.
        if room <= 0. { window.request_animation_frame() }
        let width = (room - 2. * GAP).clamp(1., PAGE_W);
        let device = window.scale_factor();
        let mut top = GAP;
        let mut near = vec![];
        let mut sheets = vec![];
        for (n, &(w, h)) in self.sizes.iter().enumerate() {
            let tall = (width * h / w.max(1.)).round();
            // A page is asked for a view's height before it comes into it.
            if room > 0. && top < offset + 2. * height && top + tall > offset - height {
                near.push(n);
                let scale = width * device / w.max(1.);
                if !self.broken.contains(&n) && self.images.get(&n).is_none_or(|(_, drawn)| (drawn / scale - 1.).abs() > 0.02) && self.pending.insert(n) { let _ = self.requests.send(Request::Page(n, scale, 0)); }
            }
            let image = self.images.get(&n).map(|(image, _)| image.clone());
            sheets.push(div().flex_none().w(px(width)).h(px(tall)).bg(gpui::white()).border_1().border_color(Theme::line_strong()).children(image.map(|image| img(image).size_full())));
            top += tall + GAP;
        }
        if self.images.len() > KEEP {
            let middle = near.get(near.len() / 2).copied().unwrap_or(0);
            let mut far: Vec<usize> = self.images.keys().copied().filter(|page| !near.contains(page)).collect();
            far.sort_by_key(|page| std::cmp::Reverse(page.abs_diff(middle)));
            let gone: Vec<Arc<RenderImage>> = far.into_iter().take(self.images.len() - KEEP).filter_map(|page| self.images.remove(&page).map(|(image, _)| image)).collect();
            ui::let_go(gone, cx);
        }
        div().id("tex-pages").size_full().overflow_y_scroll().track_scroll(&self.scroll).bg(Theme::bg_sunken())
            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            .child(div().flex().flex_col().items_center().gap(px(GAP)).py(px(GAP)).children(sheets))
            .into_any_element()
    }
}

impl Workspace {
    /// What the manuscript on show is written in.
    pub(crate) fn writes(&self) -> Format {
        self.lib.as_ref().and_then(|lib| lib.writing.current()).map(|m| m.format).unwrap_or_default()
    }

    pub(crate) fn writes_tex(&self) -> bool {
        self.writes() == Format::Tex
    }

    /// The pages stand in the manuscript's place.
    pub(crate) fn tex_shown(&self) -> bool {
        self.writes_tex() && self.lib.as_ref().is_some_and(|lib| lib.writing.tex.shown)
    }

    pub(crate) fn run_tex(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Find => self.find_tex(true, cx),
            Do::Prompt => self.toggle_tex_prompt(cx),
            Do::CopyPrompt => self.copy_tex_prompt(cx),
            Do::Settings => self.open_tex_settings(window, cx),
            Do::Format(to) => {
                if let Some(Modal::Template { format, .. }) = self.modal.as_mut() { *format = to }
                if to == Format::Tex { self.find_tex(false, cx) }
            }
            Do::NewFormat(to) => {
                self.settings.write_format = to.key().to_string();
                self.save_settings(cx);
            }
            Do::Show(on) => {
                if on && !self.writes_tex() { return }
                self.read_letgo(cx);
                if on { self.write_snapshot("leave") }
                let Some(lib) = self.lib.as_mut() else { return };
                lib.writing.tex.shown = on;
                if on {
                    window.focus(&self.focus);
                    self.set_tex_once(cx);
                } else if !lib.writing.reading { lib.writing.editor.read(cx).focus(window) }
            }
            Do::Set => self.set_tex(cx),
            Do::Fault(n) => self.go_to_fault(n, window, cx),
            Do::Save => self.save_tex_pdf(cx),
            Do::Preamble => {
                let Some(preamble) = self.lib.as_ref().and_then(|lib| lib.writing.current()).map(|m| m.preamble.clone()) else { return };
                let input = cx.new(|cx| TextInput::new(t("例如 \\usepackage{siunitx}、\\newcommand{\\gene}[1]{\\textit{#1}}"), cx).multiline(12).with_text(&preamble));
                input.read(cx).focus(window);
                self.modal_error.clear();
                self.modal = Some(Modal::Preamble { input });
            }
        }
        cx.notify();
    }

    /// Set the manuscript, unless it is being set or was as it is now.
    fn set_tex_once(&mut self, cx: &mut Context<Self>) {
        let style = self.cite_style_key();
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(manuscript) = lib.writing.current() else { return };
        let setting = &lib.writing.tex;
        if setting.running.as_ref().is_some_and(|(id, _)| *id == manuscript.id) { return }
        if setting.done.as_ref().is_some_and(|done| done.manuscript == manuscript.id && done.from == print(manuscript, &style) && done.error.is_none()) { return }
        self.set_tex(cx)
    }

    /// A TeX was found, or none: pages waiting for one are set.
    pub(crate) fn tex_ready(&mut self, cx: &mut Context<Self>) {
        if self.tex_shown() && self.tex_found.engine().is_some() { self.set_tex_once(cx) }
    }

    fn set_tex(&mut self, cx: &mut Context<Self>) {
        self.find_tex(self.tex_found.none(), cx);
        let Some(engine) = self.tex_found.engine().cloned() else { return };
        let style = self.cite_style_key();
        let Some(manuscript) = self.lib.as_ref().and_then(|lib| lib.writing.current()).cloned() else { return };
        let (id, from) = (manuscript.id.clone(), print(&manuscript, &style));
        let failed = move |id: &str, why: String| Shown { manuscript: id.to_string(), from, pages: None, pdf: None, faults: vec![], error: Some(why) };
        let project = wisp_core::csl::style(&style, &self.data_root()).and_then(|style| self.lib.as_ref().unwrap().store.manuscript_latex(&manuscript, &style));
        let folder = self.settings_path.parent().map(Path::to_path_buf).unwrap_or_default().join("tex").join(&id);
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        let project = match project {
            Ok(project) => project,
            Err(err) => { lib.writing.tex.done = Some(failed(&id, format!("{err:#}"))); return cx.notify() }
        };
        let stop = Arc::new(AtomicBool::new(false));
        lib.writing.tex.running = Some((id.clone(), Stop(stop.clone())));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let halted = stop.clone();
            let (set, project) = cx.background_executor().spawn(async move {
                let set = wisp_net::tex::compile(&engine, &project, &folder, &|| halted.load(Ordering::Relaxed));
                // The next run writes over its file: what is shown is a copy of its own.
                let set = set.map(|mut set| {
                    if let Some(pdf) = &set.pdf {
                        let kept = pdf.with_file_name("shown.pdf");
                        if std::fs::copy(pdf, &kept).is_ok() { set.pdf = Some(kept) }
                    }
                    set
                });
                (set, project)
            }).await;
            if stop.load(Ordering::Relaxed) { return }
            this.update(cx, |this, cx| {
                this.in_library(&library, cx, |this, cx| {
                    let Some(lib) = this.lib.as_mut() else { return };
                    lib.writing.tex.running = None;
                    lib.writing.tex.done = Some(match set {
                        Err(why) => failed(&id, why),
                        Ok(set) => {
                            // The place in the pages stays from one setting to the next.
                            let scroll = lib.writing.tex.done.take().filter(|done| done.manuscript == id).and_then(|done| done.pages).map(|pages| pages.read(cx).scroll.clone()).unwrap_or_default();
                            Shown {
                                manuscript: id.clone(),
                                from,
                                pages: set.pdf.clone().map(|pdf| cx.new(|cx| Pages::new(pdf, scroll, cx))),
                                error: set.pdf.is_none().then(|| if set.faults.is_empty() { tf!("TeX 没有排出 PDF：{}", "TeX produced no PDF: {}", set.said.trim()) } else { t("TeX 没有排出 PDF：先改好下面的问题。").to_string() }),
                                pdf: set.pdf,
                                faults: set.faults.into_iter().map(|fault| { let place = fault.line.and_then(|line| project.place(line)).map(|(section, line)| (section.map(str::to_string), line + 1)); (fault, place) }).collect(),
                            }
                        }
                    });
                    cx.notify();
                });
            })
            .ok();
        })
        .detach();
    }

    fn go_to_fault(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some((fault, Some((section, line)))) = lib.writing.tex.done.as_ref().and_then(|done| done.faults.get(n)).cloned() else { return };
        // Of the preamble.
        let Some(section) = section else { return self.run_tex(Do::Preamble, window, cx) };
        let Some(manuscript) = lib.writing.current() else { return };
        let Some(body) = manuscript.section(&section).map(|s| s.body.clone()) else { return self.say(t("这一节已经不在了，重新排版看看。"), cx) };
        let id = manuscript.id.clone();
        // The line, or the end of a text made shorter since.
        let start = body.split_inclusive('\n').take(line.saturating_sub(1)).map(str::len).sum::<usize>().min(body.len());
        let end = body[start..].find('\n').map_or(body.len(), |at| start + at);
        let near = fault.near.trim();
        let at = Some(near).filter(|near| !near.is_empty()).and_then(|near| body[start..end].find(near)).map_or(start..end, |at| start + at..start + at + near.len());
        // TeX says all it had read of the line: what it stumbled on is the command that ends it.
        let at = body[at.clone()].rfind('\\').filter(|_| at.end < end).map_or(at.clone(), |n| at.start + n..at.end);
        if let Some(lib) = self.lib.as_mut() { (lib.writing.tex.shown, lib.writing.reading) = (false, false) }
        if self.lib.as_ref().is_some_and(|lib| lib.writing.section_id != section) { self.write_show(id, section, cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        lib.writing.editor.update(cx, |input, cx| input.select_quietly(at.clone(), cx));
        lib.writing.editor.read(cx).focus(window);
        lib.writing.seek.reveal_at(at.start);
    }

    /// The text being written is drawn as what it is written in, however its section came to be on show. Before a draw.
    pub(crate) fn tex_tend(&mut self, cx: &mut Context<Self>) {
        let tex = self.writes_tex();
        if let Some(lib) = self.lib.as_ref() { lib.writing.editor.update(cx, |input, cx| input.set_tex(tex, cx)) }
    }

    /// 插入表格 in a manuscript written in LaTeX: a table to write over after the paragraph the caret is in, the caret in its caption.
    pub(crate) fn insert_tex_table(&mut self, kind: wisp_core::manuscript::Starter, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        (lib.writing.reading, lib.writing.tex.shown) = (false, false);
        let table = tex::starter(kind, lib.writing.language());
        let caret = lib.writing.editor.update(cx, |input, cx| {
            let (at, words, lead) = wisp_core::manuscript::place_picture(input.text(), input.caret(), &table);
            input.replace_range(at..at, &words, cx);
            // The words in its caption are there to be written over.
            let caret = at + lead + table.find("\\caption{").map_or(0, |at| at + 9);
            let end = input.text()[caret..].find('}').map_or(caret, |n| caret + n);
            input.select_quietly(caret..end, cx);
            caret
        });
        lib.writing.seek.reveal_at(caret);
        lib.writing.editor.read(cx).focus(window);
        cx.notify();
    }

    fn save_tex_pdf(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(manuscript) = lib.writing.current() else { return };
        let Some(pdf) = lib.writing.tex.done.as_ref().filter(|done| done.manuscript == manuscript.id).and_then(|done| done.pdf.clone()) else { return };
        let name = format!("{}.pdf", crate::manuscripts::file_name(crate::i18n::manuscript_title(manuscript)));
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = self.pick_new_path(Pick::Manuscript, &directory, &name, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut path))) = picked.await {
                if path.extension().is_none() { path.set_extension("pdf"); }
                let result = std::fs::copy(&pdf, &path);
                this.update(cx, |this, cx| match result {
                    Ok(_) => this.say(tf!("已导出到 {}", "Exported to {}", path.display()), cx),
                    Err(err) => this.fail(tf!("无法写入 {}：{err}", "Cannot write {}: {err}", path.display()), cx),
                })
                .ok();
            }
        })
        .detach();
    }

    /// The dialog's 保存.
    pub(crate) fn submit_preamble(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::Preamble { input }) = &self.modal else { return };
        let text = input.read(cx).text().trim_end().to_string();
        let Some(lib) = self.lib.as_mut() else { return };
        let id = lib.writing.manuscript.clone();
        if let Err(err) = lib.store.set_manuscript_preamble(&id, &text) { self.modal_error = format!("{err:#}"); return cx.notify() }
        if let Some(manuscript) = lib.writing.manuscripts.iter_mut().find(|manuscript| manuscript.id == id) { manuscript.preamble = text }
        self.modal = None;
        if self.tex_shown() { self.set_tex_once(cx) }
        cx.notify();
    }

    pub(crate) fn render_preamble_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Modal::Preamble { input }) = &self.modal else { return None };
        Some(
            ui::dialog(620.)
                .child(ui::dialog_title(t("导言区")))
                .child(div().flex().flex_col().gap(px(10.)).px(px(20.)).pb(px(6.))
                    .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(if input.read(cx).text().contains("\\documentclass") { t("这份稿件用自己的文档类：\\begin{document} 之前是导言区，之后是标题页（题目、作者、单位）。摘要写在稿件的摘要一节，排版时放回标题页。") } else { t("写在 \\begin{document} 之前的宏包和自定义命令，整份稿件都用。文档类和常用宏包由版式给出，不用写；这里写了同名的宏包，以这里的为准。") }))
                    .child(div().font_family(crate::theme::MONO_FONT).text_size(text_px(12.5)).child(ui::field(input, window, cx)))
                    .when(!self.modal_error.is_empty(), |d| d.child(ui::error_line(&self.modal_error))))
                .child(div().flex().flex_none().justify_end().gap(px(8.)).px(px(20.)).py(px(14.))
                    .child(ui::secondary_button("modal-cancel", t("取消")).on_click(self.on(Cmd::CloseModal, cx)))
                    .child(ui::primary_button("modal-ok", t("保存")).on_click(self.on(Cmd::SubmitModal, cx)))),
        )
    }

    /// The button PDF of the manuscript's bar, where a Markdown one has 译稿. Lit while the pages are on show.
    pub(crate) fn render_tex_button(&self, named: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = self.tex_shown();
        div()
            .id("write-tex")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(text_px(26.))
            .px(px(if named { 8. } else { 6. }))
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(text_px(12.))
            .border_1()
            .when(on, |d| d.bg(Theme::accent_soft()).text_color(Theme::accent()).border_color(Theme::accent().opacity(0.35)).font_weight(FontWeight::MEDIUM))
            .when(!on, |d| d.border_color(Theme::line()).text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover())))
            .on_click(self.on(Cmd::Tex(Do::Show(!on)), cx))
            .tooltip(ui::tip(if on { t("PDF：再点一下回到稿件") } else { t("PDF：用你电脑上的 TeX 排出全文") }))
            .child(ui::icon("file-text", 14., if on { Theme::accent() } else { Theme::text_secondary() }))
            .when(named, |d| d.child("PDF"))
            .into_any_element()
    }

    /// The manuscript set, in its place: how it stands and what to do, what LaTeX had to say, the pages.
    pub(crate) fn render_tex(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let Some(manuscript) = lib.writing.current() else { return div().into_any_element() };
        let setting = &lib.writing.tex;
        let running = setting.running.as_ref().is_some_and(|(id, _)| *id == manuscript.id);
        let done = setting.done.as_ref().filter(|done| done.manuscript == manuscript.id);
        if self.tex_found.none() && done.is_none_or(|done| done.pages.is_none()) {
            return ui::empty_state("file-text", t("还没有找到 TeX"), t("排成 PDF 要用你电脑上的 TeX，Wisp Study 不自带。设置里有一段提示词，交给 WispTerm 这类助手就能装好；没有它，也可以点眼睛图标预览。"))
                .child(div().flex().flex_wrap().justify_center().gap(px(8.))
                    .child(ui::primary_button("tex-to-settings", t("去设置 TeX")).on_click(self.on(Cmd::Tex(Do::Settings), cx)))
                    .child(ui::secondary_button("tex-find", t("重新检测")).on_click(self.on(Cmd::Tex(Do::Find), cx))))
                .flex_1().min_h_0().into_any_element();
        }
        let stale = done.is_some_and(|done| done.from != print(manuscript, &self.cite_style_key()));
        let faults = done.map(|done| done.faults.as_slice()).unwrap_or(&[]);
        let (wrong, warned) = (faults.iter().filter(|(fault, _)| !fault.warning).count(), faults.iter().filter(|(fault, _)| fault.warning).count());
        let count = done.and_then(|done| done.pages.as_ref()).map_or(0, |pages| pages.read(cx).sizes.len());
        let mut said: Vec<String> = vec![];
        if running { said.push(t("正在排版…第一次会慢一些").to_string()) }
        if !running && self.tex_found.engine().is_none() { said.push(t("正在检测 TeX…").to_string()) }
        if !running && stale { said.push(t("稿件改过了，点重新排版").to_string()) }
        if count > 0 { said.push(tn!("{n} 页", "{n}", count, "page")) }
        if wrong > 0 { said.push(tn!("{n} 处错误", "{n}", wrong, "error")) }
        if warned > 0 { said.push(tn!("{n} 处提醒", "{n}", warned, "warning")) }
        let act = |id: &'static str, icon: &'static str, tip: &'static str| ui::icon_action(id, icon, Theme::text_secondary(), tip);
        let strip = div().flex().flex_none().items_center().gap(px(4.)).h(text_px(34.)).px(px(16.)).border_b_1().border_color(Theme::line())
            .when(running, |d| d.child(ui::spinner("tex-running", 13., Theme::text_tertiary())))
            .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(said.join(" · ")))
            .child(act("tex-again", "refresh-cw", t("重新排版")).when(stale && !running, |d| d.bg(Theme::accent_soft())).on_click(self.on(Cmd::Tex(Do::Set), cx)))
            .child(act("tex-layout", "layout-template", t("版式")).on_click(self.on_menu(MenuKind::ManuscriptLayout, cx)))
            .child(act("tex-preamble", "code", t("导言区：宏包和自定义命令")).on_click(self.on(Cmd::Tex(Do::Preamble), cx)))
            .when(done.is_some_and(|done| done.pdf.is_some()), |d| d.child(act("tex-save", "export", t("存为 PDF…")).on_click(self.on(Cmd::Tex(Do::Save), cx))));
        let place = |place: &Option<(Option<String>, usize)>| match place {
            Some((Some(id), line)) => { let name = manuscript.section(id).map(|s| s.name.clone()).unwrap_or_default(); tf!("{name} · 第 {line} 行", "{name} · line {line}") }
            Some((None, line)) => tf!("导言区 · 第 {line} 行", "Preamble · line {line}"),
            None => t("全文").to_string(),
        };
        // The errors first: a warning leaves the page as it should be but for a number.
        let mut order: Vec<usize> = (0..faults.len()).collect();
        order.sort_by_key(|&n| faults[n].0.warning);
        let rows: Vec<AnyElement> = order.iter().take(LISTED).map(|&n| {
            let (fault, at) = &faults[n];
            let goes = at.is_some();
            div().id(("tex-fault", n)).flex().items_start().w_full().gap(px(8.)).px(px(8.)).py(px(4.)).rounded(px(6.)).text_size(text_px(12.)).line_height(text_px(18.))
                .when(goes, |d| d.cursor_pointer().hover(|s| s.bg(Theme::hover())).on_click(self.on(Cmd::Tex(Do::Fault(n)), cx)))
                .tooltip(ui::tip(fault.said.clone()))
                .child(div().flex_none().pt(px(2.)).child(ui::icon(if fault.warning { "info" } else { "triangle-alert" }, 13., if fault.warning { Theme::text_tertiary() } else { Theme::danger() })))
                .child(div().flex_1().min_w_0().text_color(Theme::text()).child(texrun::explained(fault, crate::i18n::is_english())))
                .child(div().flex_none().max_w(px(220.)).truncate().text_color(if goes { Theme::accent() } else { Theme::text_tertiary() }).child(place(at)))
                .into_any_element()
        }).collect();
        let more = faults.len().saturating_sub(LISTED);
        let error = done.and_then(|done| done.error.clone());
        let list = (!rows.is_empty() || error.is_some()).then(|| div().flex().flex_col().flex_none().px(px(8.)).py(px(6.)).border_b_1().border_color(Theme::line())
            .children(error.map(|error| div().px(px(8.)).py(px(4.)).child(ui::error_line(&error))))
            .children(rows)
            .when(more > 0, |d| d.child(div().px(px(8.)).py(px(2.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(tf!("另有 {more} 处，改好上面的再排一次常常就没有了", "{more} more: fixing those above often clears them")))));
        let pages = match done.and_then(|done| done.pages.clone()) {
            Some(pages) => div().flex_1().min_h_0().child(pages).into_any_element(),
            None => div().flex_1().min_h_0().into_any_element(),
        };
        div().flex().flex_col().flex_1().min_h_0().w_full().child(strip).children(list).child(pages).into_any_element()
    }
}
