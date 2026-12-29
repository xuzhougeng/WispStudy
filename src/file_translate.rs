//! 工具 › 翻译: files translated where they stand. A PDF, a Word file, slides, an EPUB or Markdown goes in and the same file comes
//! out with other words in it, beside the original under a name of its own (`wisp_core::inplace` reads and writes them,
//! `wisp_net::inplace` asks the model). The files are gone through one after another, each with as many requests at once
//! as 设置 › AI › 任务 says, and the run goes on when the page is left.
//!
//! What was translated is kept with the file while it is on the list, by language and model: after a stop, a failure or
//! another look (只要译文, 双语对照) only what is missing is asked for. So there is one button for all of it: 开始翻译 brings
//! every file of the list to what the options say.
//!
//! The files are of one table of terms: it is settled over all that wait before the first is translated, and one that
//! comes later is asked about with what is settled, so that a word is said one way in the proposal, the slides and
//! the protocol.

use crate::app::{Cmd, MenuKind, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::menus::{MenuItem, MenuSide};
use crate::places::{Choose, Pick as Panel};
use crate::settings::{link_button, segmented};
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wisp_core::ai::Profile;
use wisp_core::inplace::{Document, EXTENSIONS, Kind, terms_language};
use wisp_core::settings::Task;
use wisp_core::{epub, manuscript, pdfpages};
use wisp_net::inplace::{Grounds, Job, Progress, Terms};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Open,
    Close,
    /// 添加文件: the panel, then the files.
    Ask,
    /// The language, empty for the one the file itself suggests; the original kept beside its translation; the model.
    To(String),
    Both(bool),
    Model(String),
    /// The prompt emptied, so that the one of 设置 counts again.
    ResetPrompt,
    Start,
    /// A file's run ended before it is through, or its turn given up; the file taken off the list.
    Stop(u64),
    Remove(u64),
    /// The result opened: a PDF is read here, another file in the program it belongs to.
    Show(PathBuf),
    /// Where a result goes whose folder took none.
    SaveAs(u64),
}

/// How wide the text of the prompt's card is.
const PROMPT_WIDTH: f32 = 380.;

/// What a translation was made with: the language, the model and what the person asks of translations.
type Made = (String, String, String);

/// The terms settled for the files of the list, for a language beside Chinese, a model and what the person asks.
#[derive(Clone, Default)]
struct Table { pairs: Vec<(String, String)>, read: HashSet<u64> }

/// A result: what it was made with, and what the person should know of it.
struct Done {
    made: Made,
    both: bool,
    /// None while no folder has taken it: `bytes` are what is to be written.
    path: Option<PathBuf>,
    bytes: Vec<u8>,
    /// Paragraphs left in the original, for want of a translation.
    missing: usize,
    covered: usize,
    small: usize,
}

enum State {
    Reading,
    Ready,
    Waiting,
    Running,
    Writing,
    Failed(String),
}

struct Entry {
    id: u64,
    path: PathBuf,
    name: String,
    kind: Kind,
    bytes: u64,
    state: State,
    file: Option<Arc<Document>>,
    from: &'static str,
    /// Paragraphs to be translated into the language they were last counted for.
    wanted: (String, usize),
    said: Option<(Made, HashMap<String, String>)>,
    progress: Progress,
    done: Option<Done>,
}

#[derive(Default)]
pub struct FileTranslate {
    pub(crate) open: bool,
    files: Vec<Entry>,
    count: u64,
    /// The model picked on the page, for as long as the window is open; else the one of 设置 › AI › 任务.
    model: Option<String>,
    /// The file that is being gone through, and what ends that.
    run: Option<(u64, Arc<AtomicBool>)>,
    terms: HashMap<Made, Table>,
    scroll: ScrollHandle,
    /// The prompt being written, while its card is open (`MenuKind::FilePrompt`).
    prompt: Option<(Entity<TextInput>, Subscription)>,
}

impl FileTranslate {
    pub(crate) fn busy(&self) -> bool { self.run.is_some() }

    fn entry(&mut self, id: u64) -> Option<&mut Entry> { self.files.iter_mut().find(|file| file.id == id) }
}

/// The language a file is translated into: the one chosen, or Chinese for what is not in it and English for what is.
fn target(chosen: &str, from: &str) -> String {
    if chosen.is_empty() { if from == "zh" { "en" } else { "zh" }.into() } else { chosen.into() }
}

fn language_label(code: &str) -> &'static str {
    manuscript::LANGUAGES.iter().find(|(known, _)| *known == code).map_or("英文", |(_, name)| name)
}

impl Entry {
    /// Whether the options ask for something the file has not got yet.
    fn behind(&self, chosen: &str, both: bool, model: &str, usual: &str) -> bool {
        if matches!(self.state, State::Reading | State::Waiting | State::Running | State::Writing) || self.file.is_none() || self.wanted.1 == 0 { return false }
        let to = target(chosen, self.from);
        !self.done.as_ref().is_some_and(|done| done.made == (to, model.to_string(), usual.to_string()) && done.both == both && done.missing == 0)
    }

    fn count(&mut self, chosen: &str) {
        let to = target(chosen, self.from);
        if self.wanted.0 != to && let Some(file) = &self.file { self.wanted = (to.clone(), file.wanted(&to).len()) }
    }
}

impl Workspace {
    pub(crate) fn file_translate_shown(&self) -> bool {
        self.file_translate.open && !self.pdf_mode_open() && self.lib.is_none() && self.settings_view.is_none() && self.tutorials.is_none() && !self.home.open
    }

    pub(crate) fn file_translate_profile(&self) -> Profile {
        self.file_translate.model.as_ref().and_then(|model| self.settings.profile(model)).unwrap_or_else(|| self.settings.profile_for_or_default(Task::Translate))
    }

    pub(crate) fn file_translate_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open => {
                self.clear_for_tools(window, cx);
                self.file_translate.open = true;
                window.focus(&self.focus);
            }
            // The list stays, and so does the run: a result is found again where it was left.
            Do::Close => {
                self.file_translate.open = false;
                window.focus(&self.focus);
            }
            Do::Ask => {
                let picked = self.pick_paths(Panel::Documents, Choose::Files, t("添加"), Some(EXTENSIONS.map(SharedString::from).to_vec()), cx);
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else { return };
                    this.update(cx, |this, cx| this.file_translate_add(paths, cx)).ok();
                })
                .detach();
            }
            Do::To(language) => {
                for file in &mut self.file_translate.files { file.count(&language) }
                self.settings.file_language = language;
                self.save_settings(cx);
            }
            Do::Both(both) => {
                self.settings.file_both = both;
                self.save_settings(cx);
            }
            Do::Model(model) => self.file_translate.model = Some(model),
            Do::ResetPrompt => {
                if let Some((input, _)) = &self.file_translate.prompt { input.update(cx, |input, cx| input.set_text("", cx)) }
                self.settings.file_prompt.clear();
                self.save_settings(cx);
            }
            Do::Start => {
                let profile = self.file_translate_profile();
                if let Some(missing) = profile.missing() {
                    return self.say_with(tf!("翻译用的模型{}。", "The model for translating is not set up yet: {}.", t(missing)), t("去设置"), Cmd::OpenSettings(crate::settings::SettingsPage::Ai), cx);
                }
                let (to, both, usual) = (self.settings.file_language.clone(), self.settings.file_both, self.settings.prompt_for_files().to_string());
                for file in &mut self.file_translate.files {
                    if file.behind(&to, both, &profile.id, &usual) { file.state = State::Waiting }
                }
                self.file_translate_next(cx);
            }
            Do::Stop(id) => {
                if let Some((running, stop)) = &self.file_translate.run && *running == id { stop.store(true, Ordering::Relaxed) }
                if let Some(file) = self.file_translate.entry(id) && matches!(file.state, State::Waiting) { file.state = State::Ready }
            }
            Do::Remove(id) => {
                if let Some((running, stop)) = &self.file_translate.run && *running == id { stop.store(true, Ordering::Relaxed) }
                self.file_translate.files.retain(|file| file.id != id);
            }
            Do::Show(path) => {
                if !path.exists() { return self.fail(t("这个文件已经不在原处了。"), cx) }
                if Kind::of(&path) == Some(Kind::Pdf) { self.read_pdf(path, false, window, cx) } else { cx.open_with_system(&path) }
            }
            Do::SaveAs(id) => {
                let Some(file) = self.file_translate.entry(id) else { return };
                let Some(done) = file.done.as_ref().filter(|done| done.path.is_none()) else { return };
                let (stem, ending) = result_name(&file.path, done.both);
                let folder = file.path.parent().unwrap_or(Path::new("")).to_path_buf();
                let picked = self.pick_new_path(Panel::DocumentsOut, &folder, &format!("{stem}.{ending}"), cx);
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(path))) = picked.await else { return };
                    this.update(cx, |this, cx| {
                        let Some(done) = this.file_translate.entry(id).and_then(|file| file.done.as_mut()) else { return };
                        match pdfpages::write(&path, &done.bytes) {
                            Ok(()) => (done.path, done.bytes) = (Some(path), vec![]),
                            Err(err) => this.fail(format!("{err:#}"), cx),
                        }
                        cx.notify();
                    }).ok();
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// The prompt opened under its button, with what counts while it is empty in its place.
    fn file_prompt_open(&mut self, from: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let general = self.settings.translation_prompt.split_whitespace().collect::<Vec<_>>().join(" ");
        let general = if general.chars().count() > 120 { general.chars().take(119).chain(['…']).collect() } else { general };
        let empty = if general.is_empty() { t("例如：「叶枕」一律写作 lamina joint；用正式的书面语").to_string() } else { tf!("现在用的是设置里的：{general}", "In use now, from Settings: {general}") };
        let text = self.settings.file_prompt.clone();
        let input = cx.new(|cx| {
            let mut input = TextInput::new(empty, cx).multiline(3).with_text(&text);
            input.follow = Some(ScrollHandle::new());
            input
        });
        let heard = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if *event != InputEvent::Changed { return }
            this.settings.file_prompt = input.read(cx).text().trim().to_string();
            this.save_settings(cx);
            cx.notify();
        });
        input.read(cx).focus(window);
        self.file_translate.prompt = Some((input, heard));
        self.menu = None;
        self.open_menu(MenuKind::FilePrompt, from.origin, cx);
        if let Some(menu) = self.menu.as_mut() { menu.from = Some((from, MenuSide::Below)) }
    }

    /// Its card closed, however it was: what was typed is kept already.
    pub(crate) fn file_prompt_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_translate.prompt.take().is_none() { return }
        self.menu = None;
        window.focus(&self.focus);
        cx.notify();
    }

    /// Files put on the list, each read at once: how much there is to translate is known before anything is sent.
    pub(crate) fn file_translate_add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut refused = 0;
        for path in paths {
            let Some(kind) = Kind::of(&path).filter(|kind| path.is_file() || (*kind == Kind::Epub && epub::is_epub(&path))) else { refused += 1; continue };
            if self.file_translate.files.iter().any(|file| file.path == path) { continue }
            self.file_translate.count += 1;
            let id = self.file_translate.count;
            let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            let bytes = std::fs::metadata(&path).map_or(0, |meta| meta.len());
            self.file_translate.files.push(Entry { id, path: path.clone(), name, kind, bytes, state: State::Reading, file: None, from: "en", wanted: Default::default(), said: None, progress: Progress::default(), done: None });
            let read = cx.background_executor().spawn(async move {
                // Apple Books keeps a book as a folder.
                let bytes = if kind == Kind::Epub { epub::bytes(&path).map_err(|err| format!("{err:#}"))? } else { std::fs::read(&path).map_err(|err| err.to_string())? };
                let size = bytes.len() as u64;
                let file = Document::read(kind, bytes).map_err(|err| format!("{err:#}"))?;
                let from = file.language();
                Ok::<_, String>((Arc::new(file), from, size))
            });
            cx.spawn(async move |this, cx| {
                let read = read.await;
                this.update(cx, |this, cx| {
                    let chosen = this.settings.file_language.clone();
                    let Some(entry) = this.file_translate.entry(id) else { return };
                    match read {
                        Ok((file, from, size)) => {
                            (entry.file, entry.from, entry.bytes, entry.state) = (Some(file), from, size, State::Ready);
                            entry.count(&chosen);
                        }
                        Err(err) => entry.state = State::Failed(err),
                    }
                    cx.notify();
                }).ok();
            })
            .detach();
        }
        if refused > 0 { self.fail(t("能翻译的是 PDF、Word（.docx）、PowerPoint（.pptx）、EPUB 和 Markdown。旧的 .doc 和 .ppt 请先另存为新格式。"), cx) }
        cx.notify();
    }

    /// The next file that waits, once none is under way.
    fn file_translate_next(&mut self, cx: &mut Context<Self>) {
        if self.file_translate.busy() { return }
        let profile = self.file_translate_profile();
        let (chosen, both) = (self.settings.file_language.clone(), self.settings.file_both);
        let (usual, workers) = (self.settings.prompt_for_files().to_string(), self.settings.translate_workers);
        let Some(entry) = self.file_translate.files.iter_mut().find(|file| matches!(file.state, State::Waiting)) else { return };
        let Some(file) = entry.file.clone() else { return };
        let (id, path, entry_from, to) = (entry.id, entry.path.clone(), entry.from, target(&chosen, entry.from));
        let made: Made = (to.clone(), profile.id.clone(), usual.clone());
        let known = entry.said.take().filter(|(with, _)| *with == made).map(|(_, said)| said).unwrap_or_default();
        entry.count(&chosen);
        (entry.state, entry.progress) = (State::Running, Progress { total: entry.wanted.1, ..Progress::default() });
        let progress = Arc::new(Mutex::new(entry.progress));
        let stop = Arc::new(AtomicBool::new(false));
        self.file_translate.run = Some((id, stop.clone()));
        cx.notify();
        // The terms of every file that is to be translated and was not read for them, this one among them; none where
        // this one has all its paragraphs and is only written anew.
        let other = terms_language(entry_from, &to).map(str::to_string);
        let of: Made = (other.clone().unwrap_or_default(), profile.id.clone(), usual.clone());
        let mut table = self.file_translate.terms.get(&of).cloned().unwrap_or_default();
        let whole = file.wanted(&to).iter().all(|at| known.contains_key(&file.units[*at].text));
        let unread: Vec<(u64, Arc<Document>)> = self.file_translate.files.iter()
            .filter(|entry| !whole && !table.read.contains(&entry.id) && (entry.id == id || matches!(entry.state, State::Waiting)))
            .filter(|entry| other.is_some() && terms_language(entry.from, &target(&chosen, entry.from)) == other.as_deref())
            .filter_map(|entry| Some((entry.id, entry.file.clone()?))).collect();
        let mut job = Job::new(&file, &to, profile.clone(), &usual, workers);
        let run = cx.background_executor().spawn({
            let (progress, stop, chosen) = (progress.clone(), stop.clone(), chosen.clone());
            async move {
                if let Some(other) = other && !unread.is_empty() {
                    progress.lock().unwrap().terms = true;
                    let files: Vec<&Document> = unread.iter().map(|(_, file)| file.as_ref()).collect();
                    let settled = Terms::new(&files, &other, |file| target(&chosen, file.language()), profile, &usual).settle(&mut table.pairs, &stop);
                    if settled { table.read.extend(unread.iter().map(|(id, _)| *id)) }
                    job.refused = !settled;
                }
                job.terms.clone_from(&table.pairs);
                (job.run(known, &stop, &|now| *progress.lock().unwrap() = now), table)
            }
        });
        cx.spawn(async move |this, cx| {
            // How far it is, a few times a second: the threads that ask do not draw.
            let ended = Arc::new(AtomicBool::new(false));
            cx.spawn({
                let (this, ended) = (this.clone(), ended.clone());
                async move |cx| {
                    while !ended.load(Ordering::Relaxed) {
                        cx.background_executor().timer(Duration::from_millis(200)).await;
                        let now = *progress.lock().unwrap();
                        let gone = this.update(cx, |this, cx| {
                            if let Some(entry) = this.file_translate.entry(id) && entry.progress != now {
                                entry.progress = now;
                                cx.notify();
                            }
                        });
                        if gone.is_err() { return }
                    }
                }
            })
            .detach();
            let (outcome, table) = run.await;
            ended.store(true, Ordering::Relaxed);
            let stopped = stop.load(Ordering::Relaxed);
            let missing = file.wanted(&to).iter().filter(|at| !outcome.said.contains_key(&file.units[**at].text)).count();
            let write = !outcome.said.is_empty() && !(stopped && missing > 0);
            this.update(cx, |this, cx| {
                this.file_translate.terms.insert(of, table);
                if let Some(entry) = this.file_translate.entry(id) {
                    entry.said = Some((made.clone(), outcome.said.clone()));
                    if write { entry.state = State::Writing }
                }
                cx.notify();
            }).ok();
            let written = if !write { None } else {
                let (said, original) = (outcome.said, path.clone());
                Some(cx.background_executor().spawn(async move {
                    // Only a PDF whose words cannot be taken out has its pages drawn, for their colour.
                    let grounds = if file.kind == Kind::Pdf { std::fs::read(&original).ok().map(Grounds::new) } else { None };
                    let made = file.write(&|at| said.get(&file.units[at].text).cloned(), both, &to, &|page, rect| grounds.as_ref()?.at(page, rect)).map_err(|err| format!("{err:#}"))?;
                    let (stem, ending) = result_name(&original, both);
                    let path = pdfpages::write_beside_as(original.parent().unwrap_or(Path::new("")), &stem, &ending, &made.bytes).ok();
                    Ok::<_, String>((path, made))
                }).await)
            };
            this.update(cx, |this, cx| {
                this.file_translate.run = None;
                let shown = this.file_translate_shown();
                let mut told = None;
                if let Some(entry) = this.file_translate.entry(id) {
                    match written {
                        None if stopped => entry.state = State::Ready,
                        None => entry.state = State::Failed(outcome.error.unwrap_or_else(|| t("模型没有给出译文。").into())),
                        Some(Err(err)) => entry.state = State::Failed(err),
                        Some(Ok((path, written))) => {
                            // Some paragraphs came back and others not: the file is there, and why it is not whole is said.
                            entry.state = match outcome.error.filter(|_| missing > 0) { Some(err) => State::Failed(err), None => State::Ready };
                            told = Some((entry.name.clone(), path.clone()));
                            entry.done = Some(Done { made, both, bytes: if path.is_some() { vec![] } else { written.bytes }, path, missing, covered: written.covered, small: written.small });
                        }
                    }
                }
                // Told only where the page is not on show: there the row says it.
                if !shown && let Some((name, path)) = told {
                    match path.filter(|_| missing == 0) {
                        Some(path) => this.say_with(tf!("「{name}」译好了", "“{name}” is translated"), t("打开"), Cmd::FileTranslate(Do::Show(path)), cx),
                        None => this.say_with(tf!("「{name}」译完了，还有地方要看一下", "“{name}” is done, with something to look at"), t("查看"), Cmd::FileTranslate(Do::Open), cx),
                    }
                }
                this.file_translate_next(cx);
                cx.notify();
            }).ok();
        })
        .detach();
    }

    pub(crate) fn file_language_menu(&self) -> (Vec<MenuItem>, Vec<usize>) {
        let chosen = self.settings.file_language.as_str();
        let item = |label: SharedString, code: &str| MenuItem { label, checked: chosen == code, note: None, cmd: Cmd::FileTranslate(Do::To(code.into())) };
        let mut items = vec![item(t("自动（中英互译）").into(), "")];
        items.extend(manuscript::LANGUAGES.iter().map(|(code, name)| item(t(name).into(), code)));
        (items, vec![1])
    }

    pub(crate) fn render_file_translate(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let empty = self.file_translate.files.is_empty();
        let head = ui::column_head()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("翻译文档")))
            .when(!empty, |d| d.child(ui::ghost_button("file-translate-add", Some("plus"), Some(t("添加文件").into())).on_click(self.on(Cmd::FileTranslate(Do::Ask), cx))));
        let body = div().flex().flex_col().flex_1().min_h_0().child(self.file_translate_options(cx)).child(if empty { self.file_translate_empty(cx) } else { self.file_translate_list(cx) });
        crate::toolbox::tool_page("file-translate", self.on(Cmd::FileTranslate(Do::Close), cx), head, body)
    }

    /// What the files are made into, and the button that makes them.
    fn file_translate_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let profile = self.file_translate_profile();
        let (chosen, both) = (self.settings.file_language.as_str(), self.settings.file_both);
        let ready = self.file_translate.files.iter().any(|file| file.behind(chosen, both, &profile.id, self.settings.prompt_for_files()));
        let language = if chosen.is_empty() { t("自动（中英互译）") } else { t(language_label(chosen)) };
        let model = if profile.missing().is_some() { t("未配置模型").to_string() } else { profile.model.trim().to_string() };
        let to = option("file-translate-to", t("译成"), language, self.on_menu(MenuKind::FileLanguage, cx));
        let model = option("file-translate-model", t("模型"), &model, self.on_menu(MenuKind::FileModel, cx));
        let prompt = option("file-translate-prompt", t("提示词"), if self.settings.file_prompt.is_empty() { t("默认") } else { t("自定义") }, cx.listener(|this, event: &ClickEvent, window, cx| this.file_prompt_open(event.bounds(), window, cx)));
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .px(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(Theme::line())
            .child(to)
            .child(segmented("file-translate-both", vec![(t("只要译文"), Cmd::FileTranslate(Do::Both(false))), (t("双语对照"), Cmd::FileTranslate(Do::Both(true)))], usize::from(both), self, cx))
            .child(model)
            .child(prompt)
            .child(div().flex_1())
            .child(ui::primary_button("file-translate-start", t("开始翻译")).when(!ready, |d| d.opacity(0.4).cursor_default()).when(ready, |d| d.on_click(self.on(Cmd::FileTranslate(Do::Start), cx))))
            .into_any_element()
    }

    /// The prompt over the page, from its button and in the menu's layer: what the person asks of these translations.
    pub(crate) fn render_file_prompt(&self, from: Option<(Bounds<Pixels>, MenuSide)>, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (input, _) = self.file_translate.prompt.as_ref()?;
        let foot = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .w(px(PROMPT_WIDTH))
            .min_h(text_px(26.))
            .child(div().flex_1().min_w_0().px(px(2.)).text_size(text_px(12.)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(t("只管翻译文档；留空则用设置里翻译的提示词")))
            .when(!self.settings.file_prompt.is_empty(), |d| d.child(link_button("file-translate-prompt-reset", t("恢复默认")).on_click(self.on(Cmd::FileTranslate(Do::ResetPrompt), cx))));
        let card = ui::popover()
            .id("file-translate-prompt-card")
            .max_w(px(PROMPT_WIDTH + 22.))
            .p(px(10.))
            .gap(px(6.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(div().w(px(PROMPT_WIDTH)).child(ui::field_up_to("file-translate-prompt-text", 240., input, window, cx)))
            .child(foot);
        let at = from.map_or(at, |(bounds, _)| point(bounds.left(), bounds.bottom() + px(4.)));
        let close = |this: &mut Self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>| this.file_prompt_close(window, cx);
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

    /// Nothing put in yet: the page is the place to put files, and says what becomes of each kind.
    fn file_translate_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let entry = |name: &'static str, words: &'static str| div().flex().gap(px(12.)).child(div().flex_none().w(text_px(84.)).font_weight(FontWeight::MEDIUM).child(name)).child(div().flex_1().min_w_0().text_color(Theme::text_secondary()).child(t(words)));
        div()
            .id("file-translate-empty")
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
                    .child(ui::icon("languages", 34., Theme::text_placeholder()))
                    .child(div().text_size(text_px(16.)).child(t("把要翻译的文件拖到这里")))
                    .child(div().id("file-translate-pick").px(px(6.)).py(px(2.)).rounded(px(6.)).cursor_pointer().text_color(Theme::accent()).hover(|s| s.bg(Theme::hover())).child(t("或选择文件…")).on_click(self.on(Cmd::FileTranslate(Do::Ask), cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(520.))
                    .max_w_full()
                    .gap(px(10.))
                    .child(entry("PDF", "译文排进原来的位置，图、公式和分栏不动；对照时原文页在左，译文页在右。"))
                    .child(entry("Word", "样式、表格、图片、脚注和引用域都保留，译完还能接着改。"))
                    .child(entry("PowerPoint", "连同表格和备注一起译，字放不下时自动缩小。"))
                    .child(entry("EPUB", "章节、目录、插图、注释和书的样式都保留；对照时每段原文下面跟着译文。"))
                    .child(entry("Markdown", "代码、公式、链接和引用键原样不动。")),
            )
            .child(div().max_w(px(520.)).text_center().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("原文件不会被改动，译文存在它旁边。文字会发给上面选的模型。参考文献列表保留原文。")))
            .into_any_element()
    }

    fn file_translate_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = self.file_translate.files.iter().map(|file| self.file_translate_row(file, cx)).collect();
        div()
            .id("file-translate-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.file_translate.scroll)
            .child(div().flex().flex_col().px(px(16.)).pb(px(20.)).children(rows))
            .into_any_element()
    }

    /// A file: what it is, how far it is, and once it is through its result under it.
    fn file_translate_row(&self, file: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let id = file.id;
        let icon = match file.kind { Kind::Pdf => "files", Kind::Word => "file-text", Kind::Slides => "presentation", Kind::Epub => "book-open", Kind::Markdown => "code" };
        let active = matches!(file.state, State::Waiting | State::Running | State::Writing);
        let done = file.done.as_ref();
        let to = t(language_label(&file.wanted.0));
        let (words, colour) = match &file.state {
            State::Reading => (t("正在读取…").to_string(), Theme::text_tertiary()),
            State::Waiting => (t("排队中").to_string(), Theme::text_tertiary()),
            State::Running if file.progress.terms => (t("正在统一术语…").to_string(), Theme::text_secondary()),
            State::Running => (tf!("{} / {} 段", "{} of {} paragraphs", file.progress.done, file.progress.total), Theme::text_secondary()),
            State::Writing => (t("正在写入文件…").to_string(), Theme::text_secondary()),
            State::Failed(err) => (t(err).to_string(), Theme::danger()),
            State::Ready if file.wanted.1 == 0 => (tf!("已经是{to}，没有要翻译的", "Already in {to}: nothing to translate"), Theme::text_tertiary()),
            State::Ready if done.is_none() => {
                let had = file.said.as_ref().filter(|(made, _)| made.0 == file.wanted.0).map_or(0, |(_, said)| said.len());
                if had > 0 { (tf!("已停止，译了 {} / {} 段；再点「开始翻译」接着译", "Stopped after {} of {} paragraphs. “Translate” goes on from there", file.progress.done, file.progress.total), Theme::text_secondary()) } else { (tn!("{n} 段，译成{to}", "{n}, into {to}", file.wanted.1, "paragraph"), Theme::text_secondary()) }
            }
            State::Ready => (String::new(), Theme::text_secondary()),
        };
        let bar = matches!(file.state, State::Running).then(|| ui::progress_bar(file.progress.total, &[(file.progress.done, "", theme::accent_of("blue").strong())]).h(px(4.)).mt(px(4.)).max_w(px(420.)));
        let result = done.map(|done| {
            let name = done.path.as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().to_string());
            let mut notes: Vec<String> = vec![];
            if done.missing > 0 { notes.push(tf!("{} 段没有译出，保留了原文；再点「开始翻译」只补这些", "{} paragraphs were not translated and stay as they were. “Translate” asks for these alone", done.missing)) }
            if done.covered > 0 { notes.push(tf!("{} 页的原文取不出来，是盖住后写上译文的", "On {} pages the original could not be taken out and is covered instead", done.covered)) }
            if done.small > 0 { notes.push(tf!("{} 段译文较长，字号缩小了", "{} longer paragraphs are set smaller", done.small)) }
            if file.file.as_ref().is_some_and(|file| file.revised()) { notes.push(t("修订按已接受处理").into()) }
            let line = match (&done.path, name) {
                (Some(path), Some(name)) => div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .child(ui::icon("check", 13., Theme::success()))
                    .child(
                        div()
                            .id(("file-translate-open", id as usize))
                            .min_w_0()
                            .truncate()
                            .px(px(4.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_color(Theme::accent())
                            .hover(|s| s.bg(Theme::hover()))
                            .tooltip(ui::tip(path.display().to_string()))
                            .child(ui::one_line(&name))
                            .on_click(self.on(Cmd::FileTranslate(Do::Show(path.clone())), cx)),
                    )
                    .child(ui::icon_action(("file-translate-reveal", id as usize), "folder-open", Theme::text_tertiary(), ui::reveal_label()).on_click(self.on(Cmd::RevealPath(path.clone()), cx))),
                _ => div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_color(Theme::warning()).child(t("译好了，但原文件所在的文件夹写不进去。")))
                    .child(ui::secondary_button(("file-translate-save", id as usize), t("另存为…")).h(text_px(26.)).on_click(self.on(Cmd::FileTranslate(Do::SaveAs(id)), cx))),
            };
            div().flex().flex_col().gap(px(2.)).min_w_0().child(line).children((!notes.is_empty()).then(|| div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(notes.join(t("；")))))
        });
        let action = if active && !matches!(file.state, State::Writing) {
            Some(ui::ghost_button(("file-translate-stop", id as usize), None, Some(t(if matches!(file.state, State::Waiting) { "取消" } else { "停止" }).into())).on_click(self.on(Cmd::FileTranslate(Do::Stop(id)), cx)))
        } else if active { None } else {
            Some(ui::icon_action(("file-translate-remove", id as usize), "x", Theme::text_tertiary(), t("从列表移走，文件不动")).on_click(self.on(Cmd::FileTranslate(Do::Remove(id)), cx)))
        };
        div()
            .id(("file-translate-row", id as usize))
            .flex()
            .w_full()
            .gap(px(12.))
            .py(px(14.))
            .border_b_1()
            .border_color(Theme::line())
            .child(div().flex_none().pt(px(1.)).child(if matches!(file.state, State::Reading | State::Running | State::Writing) { ui::spinner(("file-translate-busy", id as usize), 17., theme::accent_of("blue").strong()).into_any_element() } else { ui::icon(icon, 17., Theme::text_tertiary()).into_any_element() }))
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
                            .child(div().id(("file-translate-name", id as usize)).min_w_0().truncate().font_weight(FontWeight::MEDIUM).tooltip(ui::tip(file.path.display().to_string())).child(ui::one_line(&file.name)))
                            .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(format!("{} · {}", file.kind.label(), wisp_core::model::file_size(file.bytes)))),
                    )
                    .when(!words.is_empty(), |d| d.child(div().text_color(colour).child(words)))
                    .children(bar)
                    .children(result),
            )
            .child(div().flex_none().mt(px(-4.)).children(action))
            .into_any_element()
    }

    /// The scripted steps: `filetranslate` opens the page, `filetranslate:add=<file>|<file>` puts files on it, `to=<code>`,
    /// `both` / `one` and `model=<id>` set the options, `prompt` opens the prompt, `prompt=<text>` writes it, `start`, `stop=<n>` and `remove=<n>` (from 0), `show=<n>` opens a
    /// result, `close` leaves.
    #[cfg(debug_assertions)]
    pub(crate) fn file_translate_step(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (what, rest) = arg.split_once('=').unwrap_or((arg, ""));
        let nth = rest.parse::<usize>().ok().and_then(|n| self.file_translate.files.get(n));
        let what = match what {
            "" => Do::Open,
            "close" => Do::Close,
            "add" => return self.file_translate_add(rest.split('|').map(PathBuf::from).collect(), cx),
            "to" => Do::To(rest.into()),
            "both" | "one" => Do::Both(what == "both"),
            "model" => Do::Model(rest.into()),
            "prompt" if rest.is_empty() => return self.file_prompt_open(Bounds::new(point(px(545.), px(106.)), size(px(69.), px(28.))), window, cx),
            // `\n` for a new line.
            "prompt" => {
                self.settings.file_prompt = rest.replace("\\n", "\n");
                if let Some((input, _)) = &self.file_translate.prompt { input.update(cx, |input, cx| input.set_text(&self.settings.file_prompt, cx)) }
                return self.save_settings(cx);
            }
            "start" => Do::Start,
            "stop" => { let Some(file) = nth else { return }; Do::Stop(file.id) }
            "remove" => { let Some(file) = nth else { return }; Do::Remove(file.id) }
            "show" => { let Some(path) = nth.and_then(|file| file.done.as_ref()?.path.clone()) else { return }; Do::Show(path) }
            _ => return,
        };
        self.run(Cmd::FileTranslate(what), window, cx);
    }
}

/// An option that is chosen from a menu: what it is, and what it is now.
pub(crate) fn option(id: &'static str, label: &'static str, value: &str, open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Div {
    let short: String = if value.chars().count() > 36 { value.chars().take(35).chain(['…']).collect() } else { value.into() };
    let button = ui::secondary_button(id, short)
        .h(text_px(28.))
        .gap(px(5.))
        .child(ui::icon("chevron-down", 12., Theme::text_tertiary()))
        .on_click(open);
    div().flex().items_center().gap(px(6.)).min_w_0().child(div().flex_none().text_color(Theme::text_tertiary()).child(label)).child(button)
}

/// What a result is called, and its ending: 「paper（译文）.docx」, 「paper（双语）.docx」.
fn result_name(original: &Path, both: bool) -> (String, String) {
    let stem = original.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
    let ending = original.extension().map(|ending| ending.to_string_lossy().to_string()).unwrap_or_default();
    (if both { tf!("{stem}（双语）", "{stem} (bilingual)") } else { tf!("{stem}（译文）", "{stem} (translated)") }, ending)
}

#[cfg(test)]
mod tests {
    use super::{result_name, target};
    use std::path::Path;

    #[test]
    fn a_file_goes_into_the_other_language_unless_one_is_chosen() {
        assert_eq!((target("", "en"), target("", "zh"), target("", "ja"), target("fr", "zh")), ("zh".into(), "en".into(), "zh".into(), "fr".into()));
    }

    #[test]
    fn a_result_is_named_after_its_file() {
        crate::i18n::set_language(wisp_core::settings::Language::Zh);
        assert_eq!(result_name(Path::new("/a/v1.2 paper.docx"), false), ("v1.2 paper（译文）".into(), "docx".into()));
        assert_eq!(result_name(Path::new("/a/x.MD"), true), ("x（双语）".into(), "MD".into()));
    }
}
