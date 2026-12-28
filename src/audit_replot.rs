//! 对图 in the window: the record of `wisp_core::audit::replot` as the third module of 核查's column (`audit_desk.rs`).
//! It takes nothing of its own: the figures are those the figures' module read from the paper's PDF, the sheets those of
//! the table files the tables' module holds. They are paired by name when the module is gone to (`replot_pair`), and
//! the page says which figure has which sheets, and which sheets name no figure.
//!
//! Nothing runs before the person presses 开始对图, and that press is their yes, once, to what follows: a model writes
//! Python or R that runs on this computer without asking again (the owner's decision of December 2026), as the foot's
//! words under the button say. Then the figures are checked one after another in the background (`replot_pump`,
//! `wisp_net::replot::check`), each in a folder of its own (`Figured::folder`), with the figure's picture copied there; it
//! is one of the runs that go on when the library is left. A stop ends the run under way at once; what is done stays.
//!
//! The record's page is a list of the figures, each with where it is and its counts, and the one open: the figure as the
//! paper has it, then a card a panel with the picture drawn again from the data and every check, those that do not agree
//! first and those that do folded under them, then every run of code with what it printed, so that each number can be
//! traced. A check is struck out or handed to the conversation as a lead of the other modules is, and says it is a lead.
//!
//! What stands in no document (the mode is hidden): this comment and those of `wisp_core::audit::replot`, `wisp_net::replot`
//! and the probe `replot_probe`, which measured it in December 2026 on the owner's Nature paper with its ten source-data files.

use crate::app::{Cmd, Workspace};
use crate::audit::Do;
use crate::audit_desk::{fold_line, Foot};
use crate::i18n::t;
use crate::theme::{text_px, Theme, MONO_FONT};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use wisp_core::audit::replot::{self, Figure, Figured, Ran, Record, Sheet, State, Verdict, FIGURE};
use wisp_core::settings::Task;

/// How wide the list of figures is beside the one open, and the column under which it is a row over it.
const LIST_W: f32 = 210.;
const STACK_UNDER: f32 = 620.;
/// How much of a run's output is shown under its code.
const SHOWN_OUTPUT: usize = 40;

/// Words of this file a label table would hold: said in English too (`audit::tests`).
#[cfg(test)]
pub(crate) const LABELS: [&str; 12] = ["对图", "配对", "结果", "图注", "数据表", "重画", "不一致", "看不清", "一致", "论文", "原始数据", "说明"];

/// What is done here.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Pair the figures and the sheets anew, from what the other two modules hold now.
    Pair,
    Unpair(usize, usize),
    Choose(usize),
    Assign(usize, usize),
    Trace(usize, usize),
    Report,
    /// The person's yes: the check begins.
    Start,
    Stop,
    /// Go on after a stop, the figures that failed tried again.
    Go,
    /// The figure on show, by its place.
    Open(usize),
    /// A check struck out or taken up again: figure, panel, check.
    Cut((usize, usize, usize), bool),
    /// The checks that agree of a panel unfolded; the runs of the figure on show.
    Agreed(usize, usize),
    Runs,
    /// One check, or the whole record, to the conversation; the record to the clipboard.
    Hand(Option<(usize, usize, usize)>),
    Copy,
}

/// The module as the window holds it: the pairs proposed before it begins, then the record.
pub(crate) struct Replotting {
    pub run: Record,
    /// The check runs: what stops it, and the runs heard of the figure being worked on.
    busy: bool,
    halt: Arc<AtomicBool>,
    live: Vec<Ran>,
    /// Something was found since the window has it: worth saying on the module's switch.
    pub ran: bool,
    pub open: usize,
    agreed: HashSet<(usize, usize)>,
    runs: bool,
    manual: bool,
    chooser: Option<usize>,
    traces: HashSet<(usize, usize)>,
    /// Why it cannot begin, or why the last step failed.
    pub error: String,
    scroll: ScrollHandle,
}

impl Replotting {
    fn new(run: Record) -> Replotting {
        Replotting { run, busy: false, halt: Arc::new(AtomicBool::new(false)), live: vec![], ran: false, open: 0, agreed: HashSet::new(), runs: false, manual: false, chooser: None, traces: HashSet::new(), error: String::new(), scroll: ScrollHandle::new() }
    }

    /// Whether the person has said yes: a record has an id from then on.
    pub(crate) fn begun(&self) -> bool {
        !self.run.id.is_empty()
    }

    pub(crate) fn working(&self) -> bool {
        self.busy
    }

    /// The checks that do not agree, for the module's switch when it is not on show.
    pub(crate) fn unseen(&self, on_show: bool) -> usize {
        if on_show || !self.ran { 0 } else { self.run.counts().0 }
    }
}

/// The colour a verdict is said in.
fn verdict_colour(verdict: Verdict) -> Hsla {
    match verdict {
        Verdict::Differs => Theme::warning(),
        Verdict::Unclear => Theme::text_secondary(),
        Verdict::Agrees => Theme::success(),
    }
}

impl Workspace {
    fn replot_act(act: Act) -> Cmd {
        Cmd::Audit(Do::Replot(act))
    }

    /// The record a library just opened was last left with.
    pub(crate) fn replot_take_up(&mut self) {
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.replotting.is_none() && let (Some(ck), Some(lk)) = (&lib.auditing, &lib.picturing)
            && let Some(mut run) = lib.store.replottings().ok().and_then(|runs| runs.into_iter().find(|r| r.tables == ck.run.id && r.figures == lk.run.id && replot::leaf(&r.id))) {
            // Kept by an earlier build, an answer may still have panels the figure has no data for.
            for (pair, result) in run.pairs.iter().zip(run.results.iter_mut()) { result.answer = std::mem::take(&mut result.answer).of(pair) }
            lib.replotting = Some(Replotting::new(run));
        }
    }

    /// The figures read and the sheets of the table files, paired by their names; a record begun is kept as it is.
    pub(crate) fn replot_pair(&mut self) {
        let Some(lib) = self.lib.as_mut() else { return };
        if let Some(rp) = &lib.replotting && (rp.working() || (lib.auditing.as_ref().is_some_and(|ck| ck.run.id == rp.run.tables)
            && lib.picturing.as_ref().is_some_and(|lk| lk.run.id == rp.run.figures) && (rp.begun() || rp.manual))) { return }
        let figures: Vec<Figure> = lib.picturing.as_ref().map(|lk| lk.run.figures.iter().filter(|figure| !figure.label.is_empty()).map(|figure| Figure { id: figure.id, label: figure.label.clone() }).collect()).unwrap_or_default();
        let mut sheets = vec![];
        let mut error = String::new();
        if let Some(ck) = lib.auditing.as_ref() {
            let held = lib.store.paper_files(&ck.run.paper).unwrap_or_default();
            for material in &ck.run.materials {
                let Some(file) = held.iter().find(|file| file.id == material.file) else { continue };
                let path = lib.store.file_path(file);
                match wisp_core::table::open(&path) {
                    Ok(book) => sheets.extend(book.sheets.into_iter().map(|sheet| Sheet {
                        file: material.file.clone(), file_name: material.name.clone(),
                        sheet: if sheet.is_empty() { std::path::Path::new(&material.name).file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { sheet },
                        panels: String::new()
                    })),
                    Err(err) => error = format!("{}：{err}", material.name),
                }
            }
        }
        let (pairs, unpaired) = replot::pair(&figures, sheets);
        let title = lib.auditing.as_ref().map(|ck| ck.run.title.clone()).filter(|title| !title.is_empty()).or_else(|| lib.picturing.as_ref().map(|lk| lk.run.title.clone())).unwrap_or_default();
        let (tables, pictures) = (lib.auditing.as_ref().map(|ck| ck.run.id.clone()).unwrap_or_default(), lib.picturing.as_ref().map(|lk| lk.run.id.clone()).unwrap_or_default());
        let language = if crate::i18n::is_english() { "英文" } else { "中文" };
        let mut proposed = Replotting::new(Record::new("", &title, &tables, &pictures, pairs, unpaired, language));
        proposed.error = error;
        lib.replotting = Some(proposed);
    }

    pub(crate) fn run_replot(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(rp) = lib.replotting.as_mut() else {
            if act == Act::Pair { self.replot_pair() }
            return cx.notify();
        };
        match act {
            Act::Pair => if !rp.busy { lib.replotting = None; self.replot_pair() },
            Act::Unpair(at, index) => {
                rp.manual = true;
                rp.run.unpair(at, index);
                rp.chooser = rp.run.unpaired.len().checked_sub(1);
            }
            Act::Choose(index) => rp.chooser = (rp.chooser != Some(index)).then_some(index),
            Act::Assign(index, id) => if let Some(f) = lib.picturing.as_ref().and_then(|lk| lk.run.figures.iter().find(|f| f.id == id)) {
                rp.manual = true;
                rp.run.assign(index, Figure { id, label: f.label.clone() });
                rp.chooser = None;
            },
            Act::Trace(f, p) => if !rp.traces.remove(&(f, p)) { rp.traces.insert((f, p)); },
            Act::Report => {
                cx.write_to_clipboard(ClipboardItem::new_string(rp.run.report()));
                return self.say(t("核查记录已复制。"), cx);
            }
            Act::Start => return self.replot_start(cx),
            Act::Stop => {
                rp.halt.store(true, Ordering::Relaxed);
                return cx.notify();
            }
            Act::Go => {
                if rp.busy || !rp.begun() { return }
                rp.run.again();
                rp.error.clear();
                return self.replot_pump(cx);
            }
            Act::Open(at) => {
                rp.open = at.min(rp.run.pairs.len().saturating_sub(1));
                rp.scroll.set_offset(point(px(0.), px(0.)));
            }
            Act::Cut(place, cut) => {
                if let Some(check) = rp.run.check_mut(place) { check.cut = cut }
                return self.replot_keep(cx);
            }
            Act::Agreed(figure, panel) => if !rp.agreed.remove(&(figure, panel)) { rp.agreed.insert((figure, panel)); },
            Act::Runs => rp.runs = !rp.runs,
            Act::Hand(place) => {
                let text = match place {
                    Some(place) => rp.run.check_in_words(place).map(|words| format!("《{}》对图核查里的一项。{}\n{words}", rp.run.title, wisp_core::audit::DISCLAIMER)).unwrap_or_default(),
                    None => rp.run.in_words(),
                };
                if text.is_empty() { return }
                lib.library_chat.input.read(cx).focus(window);
                self.audit_chat_back();
                return self.attach_long_pastes(crate::mention::Place::Chat(crate::app::Talk::Library), vec![text], cx);
            }
            Act::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(rp.run.in_words()));
                return self.say(t("核查记录已复制。"), cx);
            }
        }
        cx.notify();
    }

    /// The person's yes: a record is made of the pairs, each figure's picture put in its folder, and the first figure begun.
    fn replot_start(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(rp) = lib.replotting.as_mut().filter(|rp| !rp.begun() && !rp.run.pairs.is_empty()) else { return };
        if !cfg!(target_os = "macos") && std::env::var("WISP_STUDY_REPLOT_IMAGE").ok().is_none_or(|s| s.trim().is_empty()) {
            rp.error = t("请用 WISP_STUDY_REPLOT_IMAGE 指定已安装 Python、R 和所需包的本地 Docker 镜像。").into();
            return cx.notify();
        }
        if let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            rp.error = t(missing).to_string();
            return cx.notify();
        }
        rp.run.id = wisp_core::model::new_id("replot");
        rp.run.created_at = wisp_core::time::now_iso();
        rp.ran = true;
        self.replot_keep(cx);
        self.replot_pump(cx);
    }

    /// Keep the record in the library as it stands.
    fn replot_keep(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(rp) = lib.replotting.as_ref().filter(|rp| rp.begun()) else { return cx.notify() };
        if let Err(err) = lib.store.save_replotting(&rp.run) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    /// Begin the next figure that waits, in the background, unless one is under way.
    fn replot_pump(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        let Some(rp) = lib.replotting.as_mut().filter(|rp| rp.begun() && !rp.busy) else { return };
        let Some(at) = rp.run.next() else { return self.replot_keep(cx) };
        rp.halt.store(false, Ordering::Relaxed);
        let pair = rp.run.pairs[at].clone();
        let folder = lib.store.check_folder(&rp.run.id);
        let name = wisp_core::model::new_id(&replot::folder(&pair.label));
        let work = folder.join(&name);
        let mut evidence = replot::Evidence::default();
        let mut related = vec![];
        let mut context = vec![];
        let mut picture = None;
        let mut files: Vec<(PathBuf, String)> = vec![];
        let mut text = String::new();
        if let (Some(ck), Some(lk)) = (&lib.auditing, &lib.picturing)
            && rp.run.tables == ck.run.id && rp.run.figures == lk.run.id && replot::leaf(&lk.run.id)
            && let Some(figure) = lk.run.figures.iter().find(|f| f.id == pair.figure && f.label == pair.label && replot::leaf(&f.picture)) {
            let folder = lib.store.check_folder(&lk.run.id);
            picture = Some(folder.join(&figure.picture));
            evidence.page = figure.page;
            if lk.run.sources.get(figure.source).is_some_and(|s| !s.from.is_empty() && s.from == ck.run.pdf_from) {
                text = lib.store.paper_pages(ck.run.text_of()).ok().flatten().unwrap_or_default().join("\n\n");
            }
            let held = lib.store.paper_files(&ck.run.paper).unwrap_or_default();
            for sheet in &pair.sheets {
                // Only library attachments of this check, never an absolute path supplied by a saved record.
                if let Some(file) = held.iter().find(|file| ck.run.materials.iter().any(|m| m.file == file.id && m.name == sheet.file_name)
                    && (file.id == sheet.file || lib.store.file_path(file).to_string_lossy() == sheet.file)) {
                    let path = lib.store.file_path(file);
                    if path.canonicalize().ok().zip(lib.store.root().canonicalize().ok()).is_some_and(|(p, root)| p.starts_with(root))
                        && !files.iter().any(|(p, _)| p == &path) { files.push((path, sheet.file_name.clone())) }
                }
            }
            let matches = |i: usize, table: &str| ck.run.materials.get(i).is_some_and(|m| pair.sheets.iter().any(|s| s.file == m.file && (s.sheet == table
                || ck.run.sheets.iter().any(|t| t.file == i && t.name == table && t.worksheet == s.sheet))));
            for lead in ck.run.leads.iter().filter(|l| l.open() && (matches(l.file, &l.table) || l.sides.iter().any(|s| matches(s.file, &s.table)))).take(8) {
                context.push(ck.run.lead_in_words(lead));
            }
            for lead in lk.run.leads.iter().filter(|l| !l.cut && l.panels().any(|id| lk.run.panel(id).is_some_and(|p| p.figure == pair.figure))).take(6) {
                context.push(lk.run.lead_in_words(lead));
                if replot::leaf(&lead.evidence) { related.push(folder.join(&lead.evidence)) }
            }
        }
        evidence.context = context.join("\n").chars().take(5000).collect();
        let result = &mut rp.run.results[at];
        *result = Figured { state: State::Working, folder: name, ..Default::default() };
        let (profile, runtime) = (self.settings.profile_for_or_default(Task::Chat), self.settings.plugin_runtime.clone());
        let (title, language) = (rp.run.title.clone(), rp.run.language.clone());
        let missing = t("找不到这张图，请在「图片」里重新读入 PDF 或 DOCX。").to_string();
        rp.busy = true;
        rp.live.clear();
        let (id, halt) = (rp.run.id.clone(), rp.halt.clone());
        let (said, heard) = async_channel::unbounded::<Ran>();
        let task = cx.background_executor().spawn(async move {
            let started = Instant::now();
            evidence.legend = replot::legend(&text, &pair.label).unwrap_or_default();
            evidence.statistics = replot::statistics(&text);
            let done = picture.filter(|p| p.is_file()).ok_or(missing).and_then(|picture| {
                let job = wisp_net::replot::Job { profile: &profile, runtime: &runtime, work: &work, picture: &picture, files, pair: &pair, title: &title, language: &language, evidence, related };
                wisp_net::replot::check(&job, &|| halt.load(Ordering::Relaxed), &mut |ran| { let _ = said.try_send(ran.clone()); })
            });
            (done, started.elapsed().as_secs())
        });
        let (library_heard, id_heard) = (library.clone(), id.clone());
        cx.spawn(async move |this, cx| {
            while let Ok(ran) = heard.recv().await {
                let told = this.update(cx, |this, cx| {
                    let lib = this.lib.as_mut().filter(|lib| lib.info.id == library_heard).or_else(|| this.parked.iter_mut().find(|lib| lib.info.id == library_heard));
                    let Some(rp) = lib.and_then(|lib| lib.replotting.as_mut()).filter(|rp| rp.run.id == id_heard && rp.busy) else { return };
                    rp.live.push(ran);
                    cx.notify();
                });
                if told.is_err() { break }
            }
        }).detach();
        cx.spawn(async move |this, cx| {
            let (done, seconds) = task.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(rp) = this.lib.as_mut().and_then(|lib| lib.replotting.as_mut()).filter(|rp| rp.run.id == id) else { return };
                rp.busy = false;
                let stopped = rp.halt.load(Ordering::Relaxed);
                let live = std::mem::take(&mut rp.live);
                let result = &mut rp.run.results[at];
                result.seconds = seconds;
                match done {
                    Ok(done) => {
                        (result.state, result.answer, result.ran, result.used) = (State::Done, done.answer, done.ran, done.used);
                        result.evidence = done.evidence;
                        rp.ran = true;
                    }
                    // A stop leaves the figure waiting, with nothing of it kept: it is begun again on going on.
                    Err(_) if stopped => *result = Figured::default(),
                    Err(error) => (result.state, result.error, result.ran) = (State::Failed, error, live),
                }
                this.replot_keep(cx);
                if !stopped { this.replot_pump(cx) }
            }));
        }).detach();
        self.replot_keep(cx);
    }

    /// The module's state in a line, for the column's head.
    pub(crate) fn replot_state(&self) -> String {
        let Some(rp) = self.lib.as_ref().and_then(|lib| lib.replotting.as_ref()) else { return String::new() };
        if !rp.begun() { return tf!("{} 张图配上了数据", "{} figures paired with data", rp.run.pairs.len()) }
        let (d, u, a) = rp.run.counts();
        tf!("不一致 {} · 看不清 {} · 一致 {}", "{} differ · {} unclear · {} agree", d, u, a)
    }

    /// Where the module is among its steps: pairing, checking, the record.
    pub(crate) fn replot_step(&self) -> usize {
        let Some(rp) = self.lib.as_ref().and_then(|lib| lib.replotting.as_ref()) else { return 0 };
        if !rp.begun() { 0 } else if rp.run.ended() { 2 } else { 1 }
    }

    /// The module's page and its foot.
    pub(crate) fn replot_page(&mut self, width: f32, cx: &mut Context<Self>) -> (Div, Option<Foot>) {
        let Some(rp) = self.lib.as_ref().and_then(|lib| lib.replotting.as_ref()) else { return (div(), None) };
        if !rp.begun() { return self.replot_pairs_page(width, cx) }
        let foot = self.replot_foot(cx);
        let narrow = width < STACK_UNDER;
        let list = self.replot_list(narrow, cx);
        let figure = self.replot_figure(if narrow { width } else { width - LIST_W }, cx);
        let page = if narrow { div().flex().flex_col().flex_1().min_h_0().child(list).child(figure) } else { div().flex().flex_1().min_h_0().child(list).child(figure) };
        (page, Some(foot))
    }

    /// Before the yes: each figure with its sheets, the sheets that name none, and what pressing the button lets happen.
    fn replot_pairs_page(&self, width: f32, cx: &mut Context<Self>) -> (Div, Option<Foot>) {
        let Some(lib) = self.lib.as_ref() else { return (div(), None) };
        let Some(rp) = lib.replotting.as_ref() else { return (div(), None) };
        let read = (width - 40.).clamp(120., 860.);
        let (figures, tables) = (lib.picturing.as_ref().is_some_and(|lk| !lk.run.figures.is_empty()), lib.auditing.as_ref().is_some_and(|ck| !ck.run.materials.is_empty()));
        let wants = match (figures, tables) {
            (false, _) => Some(t("先在「图片」里读入论文的 PDF 或 DOCX。")),
            (true, false) => Some(t("先在「数据」里放进论文附带的原始数据表（source data）。")),
            _ if rp.run.pairs.is_empty() => Some(t("请为工作表选择对应的图。")),
            _ => None,
        };
        let rows: Vec<_> = rp.run.pairs.iter().enumerate().map(|(at, pair)| {
            let page = lib.picturing.as_ref().and_then(|lk| lk.run.figures.iter().find(|f| f.id == pair.figure)).map_or(0, |f| f.page);
            let chips: Vec<_> = pair.sheets.iter().enumerate().map(|(index, sheet)| {
                let label = ui::one_line(&format!("{} / {}", sheet.file_name, sheet.sheet));
                div().max_w(px(read)).flex().items_center().px(px(8.)).gap(px(4.)).rounded(px(6.)).bg(Theme::bg_sunken()).text_size(text_px(12.)).text_color(Theme::text_secondary())
                    .child(div().min_w_0().truncate().child(label))
                    .child(ui::icon_action(("replot-unpair", at * 10000 + index), "x", Theme::text_tertiary(), t("取消配对")).on_click(self.on(Self::replot_act(Act::Unpair(at, index)), cx)))
            }).collect();
            div().id(("replot-pair", at)).flex().flex_col().gap(px(6.)).py(px(8.)).border_b_1().border_color(Theme::line())
                .child(div().text_size(text_px(13.5)).line_height(text_px(21.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(format!("{} · p.{}", pair.label, page)))
                .child(div().flex().flex_wrap().gap(px(6.)).children(chips))
        }).collect();
        let unpaired: Vec<_> = rp.run.unpaired.iter().enumerate().map(|(index, sheet)| {
            let choices = lib.picturing.iter().flat_map(|lk| &lk.run.figures).filter(|_| rp.chooser == Some(index)).map(|f| {
                ui::secondary_button(("replot-place", f.id), format!("{} · p.{} · #{}", f.label, f.page, f.id)).h(text_px(26.)).on_click(self.on(Self::replot_act(Act::Assign(index, f.id)), cx))
            }).collect::<Vec<_>>();
            div().flex().flex_col().gap(px(6.)).text_size(text_px(12.5)).text_color(Theme::text_secondary())
                .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(format!("{} / {}", sheet.file_name, sheet.sheet)))
                    .child(ui::secondary_button(("replot-choose", index), t("选择对应的图")).h(text_px(26.)).on_click(self.on(Self::replot_act(Act::Choose(index)), cx))))
                .child(div().flex().flex_wrap().gap(px(6.)).children(choices))
        }).collect();
        let says = div().flex().flex_col().gap(px(6.)).px(px(14.)).py(px(12.)).rounded(px(10.)).bg(Theme::bg_sunken()).text_size(text_px(12.5)).line_height(text_px(20.)).text_color(Theme::text_secondary())
            .child(t("对每张图，模型会读原始数据、按图注说的检验重算统计量、照原图的样子重画，再和图注、数据表自带的统计结果、原图逐项对照。"))
            .child(div().text_color(Theme::warning()).child(t("开始后会把图、图注、相关数据和运行结果发给所选模型。Python 或 R 在隔离目录运行，不联网，不再逐次询问。")))
            .child(t(if cfg!(target_os = "macos") { "请先在设置 › 自定义 › 插件 › Python 与 R 配置解释器并备好所需包。运行中不安装包。" } else { "请用 WISP_STUDY_REPLOT_IMAGE 指定已安装 Python、R 和所需包的本地 Docker 镜像。" }))
            .child(div().text_color(Theme::text_tertiary()).child(t(wisp_core::audit::DISCLAIMER)));
        let page = div().flex().flex_col().flex_1().min_h_0().child(div().id("replot-pairs").flex_1().min_h_0().overflow_y_scroll().px(px(20.)).py(px(18.)).flex().items_start().justify_center()
            .child(div().flex_none().w(px(read)).flex().flex_col().gap(px(12.))
                .children(wants.map(|wants| div().text_size(text_px(13.5)).line_height(text_px(21.)).text_color(Theme::text()).child(wants)))
                .child(div().flex().flex_col().children(rows))
                .children(unpaired)
                .when(!rp.error.is_empty(), |d| d.child(div().text_size(text_px(12.5)).text_color(Theme::warning()).child(rp.error.clone())))
                .child(says)));
        let ready = !rp.run.pairs.is_empty();
        let sheets: usize = rp.run.pairs.iter().map(|pair| pair.sheets.len()).sum();
        let state = if ready { tf!("{} 张图，{} 个工作表", "{} figures, {} sheets", rp.run.pairs.len(), sheets) } else { t("还没有可以对的图").to_string() };
        let act = div().flex().flex_none().items_center().gap(px(8.))
            .child(ui::secondary_button("replot-pair-again", t("重新配对")).h(text_px(30.)).tooltip(ui::tip(t("按「图片」和「数据」里现在的文件重新配对"))).on_click(self.on(Self::replot_act(Act::Pair), cx)))
            .when(ready, |d| d.child(ui::primary_button("replot-start", t("开始对图")).h(text_px(30.)).tooltip(ui::tip(t("同意让模型写的代码在这台电脑上运行，不再逐次询问"))).on_click(self.on(Self::replot_act(Act::Start), cx))));
        (page, Some(Foot::words(state, act.into_any_element())))
    }

    /// The foot of the record: where the run is, and its one button.
    fn replot_foot(&self, cx: &mut Context<Self>) -> Foot {
        let Some(rp) = self.lib.as_ref().and_then(|lib| lib.replotting.as_ref()) else { return Foot::words(String::new(), div().into_any_element()) };
        let all = rp.run.pairs.len();
        let done = rp.run.results.iter().filter(|result| result.state == State::Done).count();
        let failed = rp.run.results.iter().filter(|result| result.state == State::Failed).count();
        if rp.busy {
            let at = rp.run.results.iter().position(|result| result.state == State::Working).unwrap_or(0);
            let stopping = rp.halt.load(Ordering::Relaxed);
            let state = tf!("正在查 {}（第 {} / {} 张），已运行 {} 段代码", "Checking {} ({} of {}), {} runs of code so far", rp.run.pairs[at].label, at + 1, all, rp.live.len());
            let act = if stopping { Foot::none("正在停止…") } else { ui::secondary_button("replot-stop", t("停止")).h(text_px(30.)).on_click(self.on(Self::replot_act(Act::Stop), cx)).into_any_element() };
            return Foot::words(state, act);
        }
        let waiting = all - done - failed;
        if waiting > 0 || failed > 0 {
            let state = tf!("查完 {} / {} 张，{} 张没查完", "{} of {} done, {} not", done, all, waiting + failed);
            let act = div().flex().flex_wrap().gap(px(8.))
                .child(ui::secondary_button("replot-repair", t("重新配对")).h(text_px(30.)).on_click(self.on(Self::replot_act(Act::Pair), cx)))
                .child(ui::primary_button("replot-go", if waiting > 0 { t("继续") } else { t("重试没查完的") }).h(text_px(30.)).on_click(self.on(Self::replot_act(Act::Go), cx)));
            return Foot::words(state, act.into_any_element());
        }
        let seconds: u64 = rp.run.results.iter().map(|result| result.seconds).sum();
        let gaps = rp.run.pairs.iter().zip(&rp.run.results).filter(|(p, r)| !r.gaps(p).is_empty()).count();
        let state = tf!("{} 张图 · {} 张有遗漏 · {} 个表未配对 · {} 分钟", "{} figures · {} incomplete · {} unpaired sheets · {} min", all, gaps, rp.run.unpaired.len(), seconds.div_ceil(60));
        Foot::words(state, ui::secondary_button("replot-anew", t("重新配对")).h(text_px(30.)).tooltip(ui::tip(t("按现在的文件重新配对，再查一遍；这次的记录还留着"))).on_click(self.on(Self::replot_act(Act::Pair), cx)).into_any_element())
    }

    /// The figures, each with where it is: a column beside the one open, or a row over it.
    fn replot_list(&self, narrow: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(rp) = self.lib.as_ref().and_then(|lib| lib.replotting.as_ref()) else { return div().id("replot-list") };
        let rows = rp.run.pairs.iter().zip(&rp.run.results).enumerate().map(|(at, (pair, result))| {
            let on = rp.open == at;
            let (d, u, a) = result.answer.panels.iter().flat_map(|panel| &panel.checks).filter(|check| !check.cut).fold((0, 0, 0), |(d, u, a), check| match check.verdict { Verdict::Differs => (d + 1, u, a), Verdict::Unclear => (d, u + 1, a), Verdict::Agrees => (d, u, a + 1) });
            let state: AnyElement = match result.state {
                State::Working => ui::spinner(("replot-working", at), 12., Theme::accent()).into_any_element(),
                State::Waiting => div().text_color(Theme::text_tertiary()).child(t("等待")).into_any_element(),
                State::Failed => ui::icon("triangle-alert", 12., Theme::warning()).into_any_element(),
                State::Done => div().flex().gap(px(6.))
                    .when(d > 0, |e| e.child(div().text_color(Theme::warning()).font_weight(FontWeight::MEDIUM).child(format!("✗{d}"))))
                    .when(u > 0, |e| e.child(div().text_color(Theme::text_secondary()).child(format!("?{u}"))))
                    .child(div().text_color(Theme::success()).child(format!("✓{a}"))).into_any_element(),
            };
            div().id(("replot-figure", at)).flex().flex_none().items_center().gap(px(8.)).h(text_px(32.)).px(px(10.)).rounded(px(7.)).cursor_pointer().text_size(text_px(12.5))
                .when(on, |e| e.bg(Theme::accent_soft()).text_color(Theme::accent()).font_weight(FontWeight::MEDIUM))
                .when(!on, |e| e.text_color(Theme::text()).hover(|s| s.bg(Theme::hover())))
                .when(!narrow, |e| e.w_full())
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(ui::one_line(&pair.label))))
                .child(div().flex_none().text_size(text_px(11.5)).child(state))
                .on_click(self.on(Self::replot_act(Act::Open(at)), cx))
        });
        if narrow { return div().id("replot-list").flex().flex_none().gap(px(4.)).px(px(12.)).py(px(6.)).overflow_x_scroll().border_b_1().border_color(Theme::line()).children(rows) }
        div().id("replot-list").flex().flex_col().flex_none().w(px(LIST_W)).h_full().gap(px(2.)).p(px(8.)).overflow_y_scroll().border_r_1().border_color(Theme::line()).children(rows)
    }

    /// The figure open: what it is and its summary, its picture, a card a panel, and the runs of code.
    fn replot_figure(&self, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(lib) = self.lib.as_ref() else { return div().id("replot-figure-page") };
        let Some(rp) = lib.replotting.as_ref() else { return div().id("replot-figure-page") };
        let at = rp.open;
        let (Some(pair), Some(result)) = (rp.run.pairs.get(at), rp.run.results.get(at)) else { return div().id("replot-figure-page") };
        let read = (width - 40.).clamp(160., 900.);
        let work = lib.store.check_folder(&rp.run.id).join(&result.folder);
        let has_folder = !result.folder.is_empty() && result.state == State::Done;
        let gaps = if result.state == State::Done { result.gaps(pair) } else { vec![] };
        let evidence = &result.evidence;
        let review = if result.intact() { evidence.review.clone() } else { String::new() };
        let head = div().flex().flex_col().gap(px(4.))
            .child(div().text_size(text_px(16.)).line_height(text_px(24.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(pair.label.clone()))
            .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(pair.sheets.iter().map(|sheet| format!("{} / {}", sheet.file_name, sheet.sheet)).collect::<Vec<_>>().join("，")))
            .when(!gaps.is_empty(), |d| d.child(div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::warning()).child(tf!("待核实 · {}", "Unverified · {}", gaps.join(" / ")))))
            .when(!review.is_empty(), |d| d.child(self.selectable(format!("replot-review-{at}"), tf!("独立复核 · {}", "Independent review · {}", review), cx).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text())))
            .when(result.intact() && !result.answer.summary.is_empty(), |d| d.child(self.selectable(format!("replot-summary-{at}"), result.answer.summary.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary())));
        let details = has_folder.then(|| {
            let mut section = div().flex().flex_col().gap(px(6.));
            let open = rp.traces.contains(&(at, usize::MAX));
            section = section.child(fold_line(("replot-evidence", at), tf!("图注与关联线索 · 第 {} 页", "Legend and related leads · p.{}", evidence.page), open)
                .on_click(self.on(Self::replot_act(Act::Trace(at, usize::MAX)), cx)));
            if open {
                let words = [&evidence.legend, &evidence.statistics, &evidence.context].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n\n");
                section = section.child(self.selectable(format!("replot-source-{at}"), words, cx).text_size(text_px(12.5)).line_height(text_px(20.)).text_color(Theme::text_secondary()));
            }
            section.child(div().flex().child(ui::secondary_button("replot-report", t("复制完整证据（含代码和已划去项）")).h(text_px(27.)).on_click(self.on(Self::replot_act(Act::Report), cx))))
        });
        let figure = has_folder.then(|| div().flex().justify_center().p(px(8.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(gpui::white())
            .child(img(crate::loaded::file(work.join(FIGURE))).max_w(px(read - 18.)).max_h(px(340.)).object_fit(ObjectFit::Contain)));
        let body: Vec<AnyElement> = match result.state {
            State::Waiting => vec![div().text_size(text_px(13.)).text_color(Theme::text_tertiary()).child(t("还没有查。")).into_any_element()],
            State::Working => vec![div().flex().items_center().gap(px(8.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner("replot-figure-working", 13., Theme::accent())).child(tf!("模型正在读数据、写代码，已运行 {} 段", "The model is reading the data and writing code: {} runs so far", rp.live.len())).into_any_element()],
            State::Failed => vec![div().text_size(text_px(13.)).text_color(Theme::warning()).child(tf!("没有查完：{}", "Not finished: {}", result.error)).into_any_element()],
            State::Done => result.answer.panels.iter().enumerate().map(|(p, _)| self.replot_panel(at, p, read, &work, cx).into_any_element()).collect(),
        };
        let runs: &[Ran] = if result.state == State::Working { &rp.live } else { &result.ran };
        let runs = (!runs.is_empty()).then(|| {
            let open = rp.runs;
            div().flex().flex_col().gap(px(8.))
                .child(fold_line("replot-runs", tf!("运行了 {} 段代码，每个数字都出自这里", "{} runs of code: every number comes from them", runs.len()), open).on_click(self.on(Self::replot_act(Act::Runs), cx)))
                .when(open, |d| d.children(runs.iter().enumerate().map(|(n, ran)| self.replot_ran(at, n, ran, cx))))
        });
        div().id("replot-figure-page").flex_1().min_w_0().min_h_0().overflow_y_scroll().track_scroll(&rp.scroll).px(px(20.)).py(px(16.)).flex().items_start().justify_center()
            .child(div().flex_none().w(px(read)).flex().flex_col().gap(px(14.)).child(head).children(details).children(figure).children(body).children(runs))
    }

    /// A panel's card: its picture drawn again beside its checks, those that do not agree first, those that do under a fold.
    fn replot_panel(&self, figure: usize, at: usize, read: f32, work: &std::path::Path, cx: &mut Context<Self>) -> Div {
        let Some(rp) = self.lib.as_ref().and_then(|lib| lib.replotting.as_ref()) else { return div() };
        let Some(panel) = rp.run.results.get(figure).and_then(|result| result.answer.panels.get(at)) else { return div() };
        let mut order: Vec<usize> = (0..panel.checks.len()).collect();
        order.sort_by_key(|&c| (panel.checks[c].cut, panel.checks[c].verdict));
        let (agreed, open): (Vec<usize>, bool) = (order.iter().copied().filter(|&c| panel.checks[c].verdict == Verdict::Agrees && !panel.checks[c].cut).collect(), rp.agreed.contains(&(figure, at)));
        let shown: Vec<usize> = order.iter().copied().filter(|&c| !agreed.contains(&c)).collect();
        let side = read >= 560. && !panel.replot.is_empty();
        let picture = (!panel.replot.is_empty()).then(|| div().flex().flex_none().flex_col().gap(px(4.)).when(side, |d| d.w(px(read * 0.38)))
            .child(div().flex().justify_center().p(px(6.)).rounded(px(7.)).border_1().border_color(Theme::line()).bg(gpui::white()).child(img(crate::loaded::file(work.join(&panel.replot))).max_w(px(if side { read * 0.38 - 14. } else { read - 30. })).max_h(px(300.)).object_fit(ObjectFit::Contain)))
            .child(div().text_center().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(t("用原始数据重画"))));
        let checks = div().flex().flex_col().flex_1().min_w_0().gap(px(2.))
            .children(shown.iter().map(|&c| self.replot_check((figure, at, c), cx)))
            .when(!agreed.is_empty(), |d| d.child(div().pt(px(4.)).child(fold_line(("replot-agreed", figure * 1000 + at), tf!("一致 {} 项", "{} agree", agreed.len()), open).on_click(self.on(Self::replot_act(Act::Agreed(figure, at)), cx)))))
            .when(open, |d| d.children(agreed.iter().map(|&c| self.replot_check((figure, at, c), cx))));
        let expanded = rp.traces.contains(&(figure, at));
        let trace = (!panel.trace.is_empty() || !panel.source.selection.is_empty()).then(|| {
            let note = format!("{}\n{}", panel.source.selection, panel.trace.join("\n"));
            div().flex().flex_col().gap(px(6.)).child(fold_line(("replot-trace", figure * 1000 + at), t("数据范围与候选检验").to_string(), expanded)
                .on_click(self.on(Self::replot_act(Act::Trace(figure, at)), cx)))
                .when(expanded, |d| d.child(self.selectable(format!("replot-math-{figure}-{at}"), note, cx).text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary())))
        });
        let body = if side { div().flex().items_start().gap(px(14.)).children(picture).child(checks) } else { div().flex().flex_col().gap(px(10.)).children(picture).child(checks) };
        div().flex().flex_col().gap(px(10.)).p(px(12.)).rounded(px(10.)).border_1().border_color(Theme::line())
            .child(div().flex().items_baseline().gap(px(8.))
                .child(div().text_size(text_px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(format!("panel {}", panel.panel)))
                .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(panel.sheet.clone())))
            .child(body).children(trace)
    }

    /// One check: its verdict and what it is about, what the paper says and what the data gives, the note; struck out or handed on.
    fn replot_check(&self, place: (usize, usize, usize), cx: &mut Context<Self>) -> Div {
        let Some(check) = self.lib.as_ref().and_then(|lib| lib.replotting.as_ref()).and_then(|rp| rp.run.results.get(place.0)?.answer.panels.get(place.1)?.checks.get(place.2)) else { return div() };
        let key = place.0 * 1_000_000 + place.1 * 1000 + place.2;
        let colour = if check.cut { Theme::text_tertiary() } else { verdict_colour(check.verdict) };
        let dim = if check.cut { Theme::text_tertiary() } else { Theme::text_secondary() };
        let lines: Vec<Div> = [("论文", &check.paper, "paper"), ("原始数据", &check.data, "data"), ("说明", &check.note, "note")].into_iter().filter(|(_, text, _)| !check.cut && !text.is_empty()).map(|(name, text, part)| {
            div().flex().gap(px(8.)).text_size(text_px(12.5)).line_height(text_px(19.))
                .child(div().flex_none().w(text_px(56.)).text_color(Theme::text_tertiary()).child(t(name)))
                .child(self.selectable(format!("replot-{part}-{key}"), text.to_string(), cx).flex_1().min_w_0().text_color(dim))
        }).collect();
        div().flex().flex_col().gap(px(3.)).py(px(7.)).border_b_1().border_color(Theme::line())
            .child(div().flex().items_center().gap(px(8.))
                .child(div().flex_none().h(text_px(20.)).px(px(6.)).flex().items_center().rounded(px(5.)).bg(if check.verdict == Verdict::Differs && !check.cut { Theme::note() } else { Theme::bg_sunken() }).text_size(text_px(11.)).font_weight(FontWeight::MEDIUM).text_color(colour).child(t(check.verdict.label())))
                .child(div().flex_none().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(t(check.about.label())))
                .child(div().flex_1().min_w_0().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(if check.cut { Theme::text_tertiary() } else { Theme::text() }).when(check.cut, |d| d.line_through()).child(check.item.clone()))
                .when(!check.cut && check.verdict != Verdict::Agrees, |d| d.child(ui::icon_action(("replot-hand", key), "quote", Theme::text_tertiary(), t("把这一项交给对话")).on_click(self.on_alone(Self::replot_act(Act::Hand(Some(place))), cx))))
                .child(ui::icon_action(("replot-cut", key), if check.cut { "undo-2" } else { "x" }, Theme::text_tertiary(), if check.cut { t("恢复这一项").to_string() } else { t("划掉：核对过了，或者不必看；交给对话或复制时不带它").to_string() }).on_click(self.on_alone(Self::replot_act(Act::Cut(place, !check.cut)), cx))))
            .children(lines)
    }

    /// One run of code: what was run, and the first lines of what it printed.
    fn replot_ran(&self, figure: usize, n: usize, ran: &Ran, cx: &mut Context<Self>) -> Div {
        let output: String = ran.output.lines().take(SHOWN_OUTPUT).collect::<Vec<_>>().join("\n");
        let more = ran.output.lines().count().saturating_sub(SHOWN_OUTPUT);
        let what = if ran.tool == wisp_core::plugin::INSTALL { tf!("安装 {} 的包", "Packages for {}", ran.language) } else { ran.language.clone() };
        div().flex().flex_col().gap(px(4.)).p(px(10.)).rounded(px(8.)).bg(Theme::bg_sunken())
            .child(div().flex().gap(px(8.)).text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(format!("{} · {what}", n + 1)).when(ran.failed, |d| d.child(div().text_color(Theme::warning()).child(t("失败")))).when(!ran.pictures.is_empty(), |d| d.child(ran.pictures.join("、"))))
            .child(self.selectable(format!("replot-code-{figure}-{n}"), ran.code.clone(), cx).font_family(MONO_FONT).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text()))
            .when(!output.trim().is_empty(), |d| d.child(div().pt(px(4.)).border_t_1().border_color(Theme::line()).child(self.selectable(format!("replot-out-{figure}-{n}"), output, cx).font_family(MONO_FONT).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_secondary()))))
            .when(more > 0, |d| d.child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(tf!("（后面还有 {} 行）", "({} more lines)", more))))
    }
}
