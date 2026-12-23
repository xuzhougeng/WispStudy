//! 对照译文 (#178): the PDF beside itself, the original at the left and at
//! the right the same pages with each paragraph replaced by its translation.
//! The paragraphs are `translation::passages` of the file's glyphs, each with
//! the box it stands in; each is translated on its own through
//! `translate_text`, a few at a time, so it is kept in the library as soon
//! as it is back, a run stopped halfway goes on from there, and what is kept
//! is shown without a model. The viewer draws them (`PdfView::set_facing`)
//! and scrolls its two halves as one.

use crate::app::{Cmd, Pick, Tab, Translated, Workspace};
use crate::i18n::t;
use crate::menus::MenuKind;
use crate::pdf::FacingPiece;
use crate::theme::{Theme, text_px};
use crate::translate::{Run, TranslationRun};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use std::path::PathBuf;
use wisp_core::ai;
use wisp_core::settings::Task;
use wisp_core::store::translation_key;
use wisp_core::translation::{self, Batch, Fault, Kept, Passage};

/// The narrowest viewer that shows a page and its translation side by side; under it the translation stands below.
pub const FACING_MIN: f32 = 640.;

/// A run gives up after this many paragraphs failed with none translated: a missing key fails each the same way.
const GIVE_UP: usize = 3;

/// How the paragraphs of the file stand.
#[derive(PartialEq)]
pub enum Standing {
    Ready,
    /// The file's glyphs are being read in the background.
    Reading,
    /// No paragraphs came of the file.
    Failed,
}

/// The paragraphs of the file on show, with what their translations are kept under.
pub struct Facing {
    /// The file they are of: a resource id.
    pub file: String,
    /// The paper the file is of: its own terms are kept by it.
    pub paper: String,
    pub standing: Standing,
    pub passages: Vec<Passage>,
    /// Each paragraph's `translation_key`, under the instructions in force (`Workspace::rekey_facing`): the
    /// person's own and the terms the paragraph holds, so a term changed gives only its paragraphs another key.
    pub keys: Vec<String>,
    /// What each paragraph is asked under.
    prompts: Vec<String>,
    /// Each paragraph's key under the instructions without any terms, where that is another one: what a
    /// build before there were terms kept it under.
    plain_keys: Vec<Option<String>>,
    /// Each paragraph by its words alone (`translation::text_key`), and what is kept of it by that.
    text_keys: Vec<String>,
    kept: Vec<Kept>,
    /// The language most of the file is in and the one it is read in, codes of `manuscript::LANGUAGES`.
    from: &'static str,
    to: &'static str,
    /// The terms in force for this paper: the library's table, then the paper's own (`translation::terms`).
    pub(crate) pairs: Vec<(String, String)>,
    /// What was found wrong with each paragraph's translation, with the words it was found in: looked over
    /// again only when those change.
    faults: Vec<(String, Vec<Fault>)>,
    /// The paper's own terms were asked for in this session, whatever came of it: a run does not ask twice.
    asked_terms: bool,
}

/// How a file's translation stands (`Workspace::standing_of`).
#[derive(Default)]
struct Stand {
    /// The paragraphs that show a translation, of `total`; `stale` of them made before their terms changed.
    done: usize,
    stale: usize,
    total: usize,
    running: bool,
    stopping: bool,
    /// The paper's own terms are being asked for, before its first paragraph.
    terms: bool,
    error: Option<String>,
}

impl Stand {
    /// The one thing to do next, as its button says it; none while it is done or nothing is left to do.
    fn next(&self) -> Option<String> {
        if self.running || self.terms || self.total == 0 { return None }
        if self.done < self.total { return Some(if self.error.is_some() { t("重试") } else if self.done == 0 { t("翻译全文") } else { t("继续翻译") }.to_string()) }
        (self.stale > 0).then(|| tf!("重译 {} 段", "Redo {} paragraphs", self.stale))
    }
}

/// How the translation a paragraph shows came to stand there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum How {
    /// The person's own words (修改译文): no model's take their place.
    Own,
    /// Made under the instructions and terms in force.
    Fresh,
    /// Made before a term the paragraph holds was set or changed: shown until it is made again.
    Stale,
}

impl Facing {
    fn new(file: String, paper: String) -> Facing {
        Facing { file, paper, standing: Standing::Reading, passages: vec![], keys: vec![], prompts: vec![], plain_keys: vec![], text_keys: vec![], kept: vec![], from: "en", to: "zh", pairs: vec![], faults: vec![], asked_terms: false }
    }

    /// The translation a paragraph shows, by its place among the file's, and how it came to stand there.
    pub(crate) fn said<'a>(&'a self, at: usize, translations: &'a HashMap<String, Translated>) -> Option<(&'a str, How)> {
        let kept = self.kept.get(at);
        if let Some(kept) = kept.filter(|kept| !kept.own.is_empty()) { return Some((&kept.own, How::Own)) }
        let done = |key: &str| match translations.get(key) { Some(Translated::Done(text)) => Some(text.as_str()), _ => None };
        let key = self.keys.get(at)?;
        if let Some(text) = done(key) { return Some((text, How::Fresh)) }
        let last = kept.map(|kept| kept.last_key.as_str()).filter(|last| !last.is_empty() && last != key).and_then(done);
        last.or_else(|| self.plain_keys.get(at)?.as_deref().and_then(done)).map(|text| (text, How::Stale))
    }

    /// The language most of the file is in, and the one it is read in.
    pub(crate) fn from(&self) -> &'static str { self.from }
    pub(crate) fn to(&self) -> &'static str { self.to }

    /// Whether a paragraph's translation is to be made again: made before a term it holds was set or changed, and
    /// not saying that term as it is now. One that says it already (the model's own word was the one settled) or
    /// whose term was taken out has nothing to gain by another request.
    fn due(&self, at: usize, translations: &HashMap<String, Translated>) -> bool {
        matches!(self.said(at, translations), Some((_, How::Stale))) && self.faults.get(at).is_some_and(|(_, faults)| faults.iter().any(|fault| matches!(fault, Fault::Term { .. })))
    }

    /// How many paragraphs are to be made again by the terms as they stand.
    pub(crate) fn stale(&self, translations: &HashMap<String, Translated>) -> usize {
        (0..self.passages.len()).filter(|at| self.due(*at, translations)).count()
    }

    /// The paragraphs a run asks for: those with no translation and those to be made again (`due`).
    fn wanting(&self, translations: &HashMap<String, Translated>) -> Vec<usize> {
        (0..self.passages.len()).filter(|at| self.said(*at, translations).is_none() || self.due(*at, translations)).collect()
    }

    /// What is to be looked at in a paragraph's translation, in words: what was found wrong with it. For one made
    /// before a term changed that is the term it does not say.
    pub(crate) fn remark(&self, at: usize, translations: &HashMap<String, Translated>) -> Option<String> {
        let (_, how) = self.said(at, translations)?;
        let mut parts: Vec<String> = vec![];
        // The person's own words are theirs to judge.
        if how != How::Own {
            for fault in self.faults.get(at).map(|(_, faults)| faults.as_slice()).unwrap_or_default() {
                parts.push(match fault {
                    Fault::Term { source, wanted } => tf!("{source} 没有译作「{wanted}」", "{source} is not rendered as “{wanted}”"),
                    Fault::Number(number) => tf!("原文的 {number} 不在译文里", "{number} of the original is not in the translation"),
                    Fault::Same => t("和原文一样，没有译").into(),
                    Fault::Short => t("比原文短得多，可能漏了内容").into(),
                    Fault::Cut => t("字数太多，这一格里显示不全").into(),
                });
            }
        }
        (!parts.is_empty()).then(|| parts.join(t("；")))
    }

    /// Whether a paragraph is one of the list of those to look at: something was found in it, and it is not about
    /// to be made again anyway (the bar says those by 「重译 N 段」; on the page both are marked).
    fn listed(&self, at: usize, translations: &HashMap<String, Translated>) -> bool {
        matches!(self.said(at, translations), Some((_, How::Fresh | How::Stale))) && !self.due(at, translations) && self.faults.get(at).is_some_and(|(_, faults)| !faults.is_empty())
    }

    /// How many paragraphs the list has: counted every frame for the bar, so without their words.
    fn remarks(&self, translations: &HashMap<String, Translated>) -> usize {
        (0..self.passages.len()).filter(|at| self.listed(*at, translations)).count()
    }

    /// The paragraphs to look at, in the order of the pages, each with what was found.
    pub(crate) fn remarked(&self, translations: &HashMap<String, Translated>) -> Vec<(usize, String)> {
        (0..self.passages.len()).filter(|at| self.listed(*at, translations)).filter_map(|at| Some((at, self.remark(at, translations)?))).collect()
    }
}

impl Workspace {
    /// Keep the paragraphs of the file read while its translation is on show: read them when the switch
    /// is turned on or another file is shown, leave them alone otherwise.
    pub(crate) fn load_facing(&mut self, cx: &mut Context<Self>) {
        self.load_pinned_facing(cx);
        let Some(lib) = self.lib.as_mut() else { return };
        let file = if lib.facing_shown() { lib.selected.as_deref().and_then(|id| lib.pdf_file(id)).cloned() } else { None };
        let Some(file) = file else {
            // Put away, or a paper without a PDF: nothing more is asked for; what was asked is still kept.
            (lib.facing_text, lib.facing_run, lib.facing_start) = (None, None, false);
            return self.sync_facing(cx);
        };
        if lib.facing_text.as_ref().is_some_and(|facing| facing.file == file.id) { return self.sync_facing(cx) }
        // A run for the file left stops asking; one for a paper kept beside goes on.
        if lib.facing_text.as_ref().is_some_and(|facing| facing.file == lib.facing_for) { lib.facing_run = None }
        lib.facing_text = Some(Facing::new(file.id.clone(), file.paper_id.clone()));
        let (library, path, id) = (lib.info.id.clone(), lib.store.file_path(&file), file.id);
        self.sync_facing(cx);
        cx.spawn(async move |this, cx| {
            let passages = cx.background_executor().spawn(async move { std::fs::read(&path).ok().and_then(wisp_core::pdftext::file_marks).map(|pages| wisp_core::translation::passages(&pages)) }).await;
            this.update(cx, |this, cx| {
                // Another file, another library, or the switch turned off since.
                let Some(facing) = this.lib.as_mut().filter(|lib| lib.info.id == library).and_then(|lib| lib.facing_text.as_mut()).filter(|facing| facing.file == id) else { return };
                facing.passages = passages.unwrap_or_default();
                facing.standing = if facing.passages.is_empty() { Standing::Failed } else { Standing::Ready };
                let failed = facing.standing == Standing::Failed;
                this.rekey_facing();
                let start = this.lib.as_mut().is_some_and(|lib| std::mem::take(&mut lib.facing_start));
                if failed { this.fail(t("没有从这个 PDF 里读出成段的文字，无法对照翻译。扫描件要先有文字层。"), cx) } else if start { this.run_facing(cx) }
                this.sync_facing(cx);
                cx.notify();
            }).ok();
        }).detach();
    }

    /// The translations of the papers kept beside the one on show (#194), read as its own is: while the switch
    /// is on and the pages are on show, each pane's file once.
    fn load_pinned_facing(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let wanted = lib.facing_shown();
        let mut reads = vec![];
        for pin in lib.pins.iter_mut() {
            if !wanted {
                pin.facing = None;
                continue;
            }
            let file = pin.view.read(cx).resource_id().to_string();
            if pin.facing.as_ref().is_some_and(|facing| facing.file == file) { continue }
            pin.facing = Some(Facing::new(file.clone(), pin.paper.clone()));
            if let Some(paper_file) = lib.files.iter().find(|f| f.id == file) { reads.push((file, lib.store.file_path(paper_file))) }
        }
        for (id, path) in reads {
            let library = lib.info.id.clone();
            cx.spawn(async move |this, cx| {
                let passages = cx.background_executor().spawn(async move { std::fs::read(&path).ok().and_then(wisp_core::pdftext::file_marks).map(|pages| wisp_core::translation::passages(&pages)) }).await;
                this.update(cx, |this, cx| {
                    // Another library, the pane closed, or the switch turned off since.
                    let Some(facing) = this.lib.as_mut().filter(|lib| lib.info.id == library).and_then(|lib| lib.pins.iter_mut().filter_map(|pin| pin.facing.as_mut()).find(|facing| facing.file == id && facing.standing == Standing::Reading)) else { return };
                    facing.passages = passages.unwrap_or_default();
                    facing.standing = if facing.passages.is_empty() { Standing::Failed } else { Standing::Ready };
                    this.rekey_facing();
                    this.sync_facing(cx);
                    cx.notify();
                }).ok();
            }).detach();
        }
    }

    /// What each paragraph's translation is kept under, with the instructions now in force and the terms it
    /// holds, and what an earlier session made: there at once, without a model. The paper on show's and those kept
    /// beside it. Called again whenever the instructions or a term change.
    pub(crate) fn rekey_facing(&mut self) {
        let base = ai::translation_prompt(&self.settings.translation_prompt).to_string();
        let to = translation::target(&base);
        let Some(lib) = self.lib.as_mut() else { return };
        for facing in lib.facing_text.iter_mut().chain(lib.pins.iter_mut().filter_map(|pin| pin.facing.as_mut())) {
            if facing.passages.is_empty() { continue }
            if facing.text_keys.is_empty() {
                facing.text_keys = facing.passages.iter().map(|passage| translation::text_key(&passage.text)).collect();
                facing.from = wisp_core::glossary::text_language(&translation::terms_text(&facing.passages), "en");
            }
            let own = lib.store.paper_terms(&facing.paper).unwrap_or_default();
            let pairs = translation::terms(&lib.glossary.terms, &own, facing.from, to);
            // What was found in a translation was found by the terms: with others it is looked over again.
            if pairs != facing.pairs || to != facing.to { facing.faults.clear() }
            (facing.pairs, facing.to) = (pairs, to);
            facing.prompts = facing.passages.iter().map(|passage| translation::instructions(&base, &passage.text, &facing.pairs)).collect();
            facing.keys = facing.passages.iter().zip(&facing.prompts).map(|(passage, prompt)| translation_key(&passage.text, prompt)).collect();
            facing.plain_keys = facing.passages.iter().zip(&facing.prompts).map(|(passage, prompt)| (*prompt != base).then(|| translation_key(&passage.text, &base))).collect();
            let kept = lib.store.passages_kept(&facing.text_keys).unwrap_or_default();
            facing.kept = facing.text_keys.iter().map(|key| kept.get(key).cloned().unwrap_or_default()).collect();
            let wanted = facing.keys.iter().chain(facing.kept.iter().map(|kept| &kept.last_key)).chain(facing.plain_keys.iter().flatten()).filter(|key| !key.is_empty());
            for key in wanted {
                if !lib.translations.contains_key(key) && let Ok(Some(text)) = lib.store.translation(key) {
                    lib.translations.insert(key.clone(), Translated::Done(text));
                }
            }
        }
        self.settle_facing();
    }

    /// After anything that changes what the paragraphs show: each one's translation under the terms in force is
    /// noted as the one on show (so it goes on being shown once a term changes), and what shows is looked over.
    fn settle_facing(&mut self) {
        let Some(lib) = self.lib.as_mut() else { return };
        let mut noted: Vec<(String, String)> = vec![];
        for facing in lib.facing_text.iter_mut().chain(lib.pins.iter_mut().filter_map(|pin| pin.facing.as_mut())) {
            if facing.keys.len() != facing.passages.len() || facing.kept.len() != facing.passages.len() { continue }
            facing.faults.resize(facing.passages.len(), (String::new(), vec![]));
            for at in 0..facing.passages.len() {
                let key = &facing.keys[at];
                if facing.kept[at].last_key != *key && matches!(lib.translations.get(key), Some(Translated::Done(_))) {
                    facing.kept[at].last_key = key.clone();
                    noted.push((facing.text_keys[at].clone(), key.clone()));
                }
                let said = facing.said(at, &lib.translations).map(|(text, _)| text.to_string()).unwrap_or_default();
                if facing.faults[at].0 != said {
                    let found = if said.is_empty() { vec![] } else { translation::faults(&facing.passages[at], &said, &facing.pairs, facing.to) };
                    facing.faults[at] = (said, found);
                }
            }
        }
        // Not kept, a term changed later shows the paragraph's own words until it is translated again: nothing is lost.
        if !noted.is_empty() { let _ = lib.store.note_passage_keys(&noted); }
    }

    /// Hand each viewer the paragraphs as they stand: translated, being asked for, or still the page's own.
    pub(crate) fn sync_facing(&mut self, cx: &mut Context<Self>) {
        self.settle_facing();
        let Some(lib) = self.lib.as_ref() else { return };
        let views = lib.pdf.iter().map(|view| (view, lib.facing_text.as_ref())).chain(lib.pins.iter().map(|pin| (&pin.view, pin.facing.as_ref())));
        let mut updates = vec![];
        for (view, facing) in views {
            let pieces = facing.filter(|facing| view.read(cx).resource_id() == facing.file).map(|facing| pieces(facing, &lib.translations));
            if pieces.is_none() && !view.read(cx).facing() { continue }
            updates.push((view.clone(), pieces));
        }
        // Beside the pages or on them, as the reader has it (`Settings::facing_in_place`).
        let (in_place, on) = (self.settings.facing_in_place, lib.facing);
        for (view, pieces) in updates {
            view.update(cx, |pdf, cx| {
                pdf.set_in_place(in_place, cx);
                // Only out of sight (another tab): the columns are the same again when the pages are back.
                if pieces.is_none() && on { pdf.rest_facing(cx) } else { pdf.set_facing(pieces, cx) }
            })
        }
    }

    /// Show the translation beside the pages and begin translating, or put it away. Put away, nothing more is asked for.
    pub(crate) fn toggle_facing(&mut self, cx: &mut Context<Self>) {
        // The translation is a column more beside the pages. A file split on itself in two viewers (分屏 自由) is one
        // viewer showing it twice again, so its second half stays as the third column, as it does under 固定; another
        // file of the paper in the other half is put away (two viewers have no third column yet).
        if self.lib.as_ref().is_some_and(|lib| !lib.facing) {
            if self.lib.as_ref().is_some_and(|lib| lib.beside_itself(cx)) { self.join_itself(cx) } else { self.close_beside(cx) }
        }
        let Some(lib) = self.lib.as_mut() else { return };
        lib.facing = !lib.facing;
        if !lib.facing && let Some(pdf) = lib.pdf.clone() { pdf.update(cx, |pdf, _| pdf.forget_wanted()) }
        // The click is the request: this paper is translated as soon as its paragraphs are read.
        lib.facing_start = lib.facing;
        if lib.facing && lib.selected.is_some() && !lib.pdf_on_show() { lib.tab = Tab::Pdf }
        let ready = lib.facing && lib.facing_text.as_ref().is_some_and(|facing| facing.standing == Standing::Ready);
        self.ensure_pdf(cx);
        if ready { self.run_facing(cx) }
        // Put away under 分屏 自由: the two halves left are two viewers again, each zoomed on its own.
        if self.settings.pdf_split_free && self.lib.as_ref().is_some_and(|lib| !lib.facing) { self.part_itself(cx) }
        cx.notify();
    }

    /// Translate the paragraphs that are not translated yet, and those whose terms changed since they were, a few
    /// at a time, from the page being read onwards and then from the start. Those kept already cost nothing: this
    /// is also how a run goes on. A paper none of which is translated has its own terms settled first (`settle_terms`).
    pub(crate) fn run_facing(&mut self, cx: &mut Context<Self>) {
        self.rekey_facing();
        let Some(lib) = self.lib.as_mut() else { return };
        lib.facing_start = false;
        let Some(file) = lib.facing_text.as_ref().filter(|facing| facing.standing == Standing::Ready).map(|facing| facing.file.clone()) else { return };
        let page = lib.pdf.as_ref().map_or(1, |pdf| pdf.read(cx).current_page());
        self.run_facing_of(&file, page, t("旁边那篇的译文还在翻译：先停止它。"), cx);
    }

    /// Translate a paper kept beside the one on show, as `run_facing` does that one: one run at a time.
    pub(crate) fn run_pinned_facing(&mut self, paper: &str, cx: &mut Context<Self>) {
        self.rekey_facing();
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(pin) = lib.pins.iter().find(|pin| pin.paper == paper) else { return };
        let Some(file) = pin.facing.as_ref().filter(|facing| facing.standing == Standing::Ready).map(|facing| facing.file.clone()) else { return };
        let page = pin.view.read(cx).current_page();
        self.run_facing_of(&file, page, t("另一篇的译文还在翻译：先停止它。"), cx);
    }

    /// The paragraphs of a file on show (the paper's, or one kept beside it), by the file.
    pub(crate) fn facing_of(&self, file: &str) -> Option<&Facing> {
        let lib = self.lib.as_ref()?;
        lib.facing_text.iter().chain(lib.pins.iter().filter_map(|pin| pin.facing.as_ref())).find(|facing| facing.file == file)
    }

    fn facing_of_mut(&mut self, file: &str) -> Option<&mut Facing> {
        let lib = self.lib.as_mut()?;
        lib.facing_text.iter_mut().chain(lib.pins.iter_mut().filter_map(|pin| pin.facing.as_mut())).find(|facing| facing.file == file)
    }

    /// The viewer a file's translation is shown in.
    fn facing_view(&self, file: &str, cx: &App) -> Option<Entity<crate::pdf::PdfView>> {
        let lib = self.lib.as_ref()?;
        lib.pdf.iter().chain(lib.pins.iter().map(|pin| &pin.view)).find(|view| view.read(cx).resource_id() == file).cloned()
    }

    /// One run at a time: `busy` is said when another file's is going.
    fn run_facing_of(&mut self, file: &str, page: usize, busy: &str, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Translate);
        let prompt = self.settings.translation_prompt.clone();
        let workers = self.settings.translate_workers;
        let Some(lib) = self.lib.as_ref() else { return };
        if lib.facing_run.as_ref().is_some_and(|run| run.batch.running()) || lib.facing_terms.is_some() {
            if lib.facing_for != file { self.say(busy.to_string(), cx) }
            return;
        }
        let Some(facing) = self.facing_of(file) else { return };
        // A paper not begun: its terms first, so that its first paragraph and its last say a word the same way.
        if !facing.asked_terms && facing.wanting(&lib.translations).len() == facing.passages.len() && self.settle_terms(file, true, cx) { return }
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(facing) = lib.facing_text.iter().chain(lib.pins.iter().filter_map(|pin| pin.facing.as_ref())).find(|facing| facing.file == file) else { return };
        let wanting = facing.wanting(&lib.translations);
        let start = wanting.iter().position(|at| facing.passages[*at].page >= page).unwrap_or(0);
        let order = wanting[start..].iter().chain(&wanting[..start]);
        let batch = Batch::under(order.map(|at| (facing.passages[*at].text.as_str(), facing.prompts[*at].as_str())));
        if batch.total == 0 { return }
        lib.facing_for = file.to_string();
        lib.facing_run = Some(TranslationRun { batch, model: profile.labelled(), profile, prompt, workers });
        self.translation_next(Run::Facing, cx);
        self.sync_facing(cx);
        cx.notify();
    }

    /// Ask a model for a paper's own terms: the words of the field it holds, each with how the library's table
    /// would say it if it had it. What comes is kept with the paper and used for every paragraph after; the
    /// library's table, the person's, goes before it. `then_run` goes on to translate once they are back, whatever
    /// came. False when there is nothing to ask (asked before, or the two languages have no table between them).
    pub(crate) fn settle_terms(&mut self, file: &str, then_run: bool, cx: &mut Context<Self>) -> bool {
        let profile = self.settings.profile_for_or_default(Task::Translate);
        let usual = self.settings.translation_prompt.clone();
        let Some(lib) = self.lib.as_mut() else { return false };
        if lib.facing_terms.is_some() { return false }
        let Some(facing) = lib.facing_text.iter_mut().chain(lib.pins.iter_mut().filter_map(|pin| pin.facing.as_mut())).find(|facing| facing.file == file) else { return false };
        let Some(language) = wisp_core::inplace::terms_language(facing.from, facing.to).map(str::to_string) else { return false };
        if then_run && lib.store.paper_terms_read(&facing.paper).unwrap_or(true) { return false }
        facing.asked_terms = true;
        // The library's words are told, so that they are not settled another way nor listed again.
        let known: Vec<(String, String)> = lib.glossary.terms.iter().filter(|term| term.language == language).map(|term| (term.zh.clone(), term.other.clone())).collect();
        let (system, message) = translation::terms_prompt(&facing.passages, &language, &known, &usual);
        let Ok(request) = ai::plain_request(&profile, &system, &message) else { return false };
        let (library, paper, file, protocol) = (lib.info.id.clone(), facing.paper.clone(), file.to_string(), profile.protocol);
        lib.facing_terms = Some(file.clone());
        lib.facing_for = file.clone();
        let work = cx.background_executor().spawn(async move { wisp_net::complete(request, protocol) });
        cx.spawn(async move |this, cx| {
            let said = work.await;
            this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.facing_terms.as_deref() == Some(file.as_str())) else { return };
                lib.facing_terms = None;
                let found = match said {
                    Ok(said) => {
                        let new = translation::own_terms(&known, wisp_core::glossary::parse_proposals(&said));
                        lib.store.settle_paper_terms(&paper, &language, &new).map(|()| new.len()).map_err(|e| format!("{e:#}"))
                    }
                    Err(error) => Err(error),
                };
                this.rekey_facing();
                match (found, then_run) {
                    // A run says what went wrong itself, on its first paragraphs.
                    (_, true) => {
                        let page = this.facing_view(&file, cx).map_or(1, |view| view.read(cx).current_page());
                        this.run_facing_of(&file, page, "", cx);
                    }
                    (Ok(0), false) => this.say(t("没有找到需要统一译法的术语。"), cx),
                    (Ok(count), false) => this.say(tf!("定了 {count} 个术语，用到它们的段落会按它们来译。", "{count} terms settled; the paragraphs that hold them are translated by them."), cx),
                    (Err(error), false) => this.fail(tf!("没有取得术语：{error}", "The terms did not come: {error}"), cx),
                }
                this.sync_facing(cx);
                cx.notify();
            })).ok();
        }).detach();
        self.sync_facing(cx);
        cx.notify();
        true
    }

    /// Translate one paragraph anew, in place of what it shows: the person's own words for it are let go of.
    pub(crate) fn redo_facing(&mut self, file: &str, at: usize, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Translate);
        self.rekey_facing();
        let Some(facing) = self.facing_of_mut(file) else { return };
        let (Some(passage), Some(prompt), Some(text_key)) = (facing.passages.get(at), facing.prompts.get(at).cloned(), facing.text_keys.get(at).cloned()) else { return };
        let text = passage.text.clone();
        let had_own = facing.kept.get_mut(at).is_some_and(|kept| !std::mem::take(&mut kept.own).is_empty());
        if had_own && !self.glossary_write(cx, |store| store.set_own_translation(&text_key, "")) { return }
        self.rekey_facing();
        self.translate_text(&text, &profile, &prompt, true, true, cx);
        self.sync_facing(cx);
        cx.notify();
    }

    /// The person's own words for a paragraph (修改译文), which stand whatever a model says later; empty words give
    /// the paragraph back to the model's.
    pub(crate) fn own_facing(&mut self, file: &str, at: usize, words: &str, cx: &mut Context<Self>) -> bool {
        let Some(text_key) = self.facing_of(file).and_then(|facing| facing.text_keys.get(at).cloned()) else { return false };
        let words = words.trim().to_string();
        if !self.glossary_write(cx, |store| store.set_own_translation(&text_key, &words)) { return false }
        self.rekey_facing();
        self.sync_facing(cx);
        cx.notify();
        true
    }

    /// Go to a paragraph of a file's translation, by its place among the file's.
    pub(crate) fn go_facing(&mut self, file: &str, at: usize, cx: &mut Context<Self>) {
        let Some((page, top)) = self.facing_of(file).and_then(|facing| facing.passages.get(at)).map(|passage| (passage.page, passage.rect[1])) else { return };
        if let Some(view) = self.facing_view(file, cx) { view.update(cx, |pdf, cx| pdf.go_to_place(page, top, cx)) }
    }

    pub(crate) fn stop_facing(&mut self, cx: &mut Context<Self>) {
        if let Some(lib) = self.lib.as_mut() {
            // The terms asked for are not waited for any more: what comes is dropped.
            lib.facing_terms = None;
            if let Some(run) = lib.facing_run.as_mut() { run.batch.stop() }
        }
        self.sync_facing(cx);
        cx.notify();
    }

    /// After every answer of the run: one that fails from its first paragraphs on sends nothing more.
    pub(crate) fn facing_gave_up(&mut self) {
        if let Some(run) = self.lib.as_mut().and_then(|lib| lib.facing_run.as_mut()) && run.batch.failed >= GIVE_UP && run.batch.translated == 0 { run.batch.stop() }
    }

    /// Beside the switch on the PDF's bar while it is on: how far the translation is, and the one thing to do next.
    /// `brief` leaves the count to the tooltip of what stands there. Each with the width it takes on the bar.
    pub(crate) fn facing_controls(&self, brief: bool, window: &Window, cx: &mut Context<Self>) -> Vec<(AnyElement, f32)> {
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.facing) else { return vec![] };
        let Some(facing) = lib.facing_text.as_ref() else { return vec![] };
        self.controls_of(facing, "facing", Cmd::FacingRun, brief, window, cx)
    }

    /// The same for a paper kept beside (its index among them), on the label over its pane.
    pub(crate) fn pinned_facing_controls(&self, n: usize, brief: bool, window: &Window, cx: &mut Context<Self>) -> Vec<(AnyElement, f32)> {
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.facing) else { return vec![] };
        let Some(pin) = lib.pins.get(n) else { return vec![] };
        let Some(facing) = pin.facing.as_ref() else { return vec![] };
        self.controls_of(facing, &format!("pin-facing-{}", pin.paper), Cmd::FacingRunPane(pin.paper.clone()), brief, window, cx)
    }

    /// How a file's translation stands: its paragraphs that show one of all, those whose terms changed since theirs
    /// was made, whether it is being translated now (and being stopped), its terms being asked for, and why its
    /// run ended early.
    fn standing_of(&self, facing: &Facing) -> Stand {
        let Some(lib) = self.lib.as_ref() else { return Stand::default() };
        let total = facing.keys.len();
        let done = (0..total).filter(|at| facing.said(*at, &lib.translations).is_some()).count();
        // The run is this file's only while it translates this file.
        let run = lib.facing_run.as_ref().filter(|_| lib.facing_for == facing.file);
        let running = run.is_some_and(|run| run.batch.running());
        let stopping = running && run.is_some_and(|run| run.batch.stopped);
        let error = run.filter(|run| !running && !run.batch.error.is_empty()).map(|run| run.batch.error.clone());
        Stand { done, stale: facing.stale(&lib.translations), total, running, stopping, terms: lib.facing_terms.as_deref() == Some(facing.file.as_str()), error }
    }

    /// The file on show whose translation has something to save and is not being made right now.
    pub(crate) fn facing_kept(&self) -> Option<String> {
        let facing = self.lib.as_ref().filter(|lib| lib.facing)?.facing_text.as_ref()?;
        let stand = self.standing_of(facing);
        (stand.done > 0 && !stand.running).then(|| facing.file.clone())
    }

    /// The translation of a file on show (the paper's, or one kept beside it) written where the person picks, as Word or
    /// Markdown, or at `to` (a scripted run). What is not translated yet stands in its own words, and is said to.
    pub(crate) fn save_facing(&mut self, file: &str, word: bool, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(facing) = lib.facing_text.iter().chain(lib.pins.iter().filter_map(|pin| pin.facing.as_ref())).find(|facing| facing.file == file) else { return };
        let Some(paper) = lib.files.iter().find(|f| f.id == file).and_then(|f| lib.paper(&f.paper_id)) else { return };
        let (written, left) = wisp_core::translation::written(&facing.passages, |at| facing.said(at, &lib.translations).map(|(text, _)| text));
        if left == facing.passages.len() { return self.say(t("这篇还没有译好的段落，没有可保存的译文。"), cx) }
        let source = [paper.authors.clone(), paper.journal.clone(), paper.year.map(|year| year.to_string()).unwrap_or_default(), if paper.doi.is_empty() { String::new() } else { format!("https://doi.org/{}", paper.doi) }].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        let bytes = if word { wisp_core::translation::docx(&paper.title, &source, &written) } else { wisp_core::translation::markdown(&paper.title, &source, &written).into_bytes() };
        let extension = if word { "docx" } else { "md" };
        let stem = wisp_core::archive::file_stem(&paper.title.chars().take(80).collect::<String>(), "paper");
        let name = tf!("{stem}（译文）.{extension}", "{stem} (translation).{extension}");
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = to.is_none().then(|| self.pick_new_path(Pick::Translation, &directory, &name, cx));
        cx.spawn(async move |this, cx| {
            let mut path = match (picked, to) {
                (Some(picked), _) => match picked.await { Ok(Ok(Some(path))) => path, _ => return },
                (None, Some(to)) => to,
                (None, None) => return,
            };
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
                let mut named = path.into_os_string();
                named.push(format!(".{extension}"));
                path = PathBuf::from(named);
            }
            let kept = std::fs::write(&path, bytes);
            this.update(cx, |this, cx| match kept {
                Ok(()) if left > 0 => this.say_with(tf!("已保存到 {}（{left} 段还没有译，保留了原文）", "Saved to {} ({left} untranslated paragraphs kept as they are)", path.display()), ui::reveal_label(), Cmd::RevealPath(path), cx),
                Ok(()) => this.say_with(tf!("已保存到 {}", "Saved to {}", path.display()), ui::reveal_label(), Cmd::RevealPath(path), cx),
                Err(error) => this.fail(tf!("无法写入 {}：{}", "Cannot write {}: {}", path.display(), error), cx),
            })
            .ok();
        })
        .detach();
    }

    /// The one thing to do next with the translation of the paper on show, as a row of the bar's ⋯ menu where the bar has no room for it.
    pub(crate) fn facing_next(&self) -> Option<(String, Cmd)> {
        let lib = self.lib.as_ref().filter(|lib| lib.facing)?;
        let facing = lib.facing_text.as_ref().filter(|facing| facing.standing != Standing::Reading)?;
        let stand = self.standing_of(facing);
        let (done, total) = (stand.done, stand.total);
        if total == 0 || stand.stopping { return None }
        if stand.running || stand.terms { return Some((tf!("停止翻译（{done} / {total} 段）", "Stop translating ({done} / {total} paragraphs)"), Cmd::FacingStop)) }
        let label = stand.next()?;
        Some((tf!("{label}（{done} / {total} 段）", "{label} ({done} / {total} paragraphs)"), Cmd::FacingRun))
    }

    /// How far a file's translation is, and the one thing to do next: `run` goes on with it. `id` makes the ids of
    /// its elements. Each is a child of the bar, with its width.
    fn controls_of(&self, facing: &Facing, id: &str, run_it: Cmd, brief: bool, window: &Window, cx: &mut Context<Self>) -> Vec<(AnyElement, f32)> {
        let name = |part: &str| SharedString::from(format!("{id}-{part}"));
        let wide = |text: &str| ui::text_width(text, text_px(12.), window);
        let small = |part: &str, label: &str| ui::ghost_button(name(part), None, Some(label.to_string().into())).h(text_px(24.)).px(px(6.)).text_size(text_px(12.));
        let mut out: Vec<(AnyElement, f32)> = vec![];
        if facing.standing == Standing::Reading {
            out.push((div().id(name("reading-mark")).flex_none().child(ui::spinner(name("reading"), 13., Theme::text_tertiary())).when(brief, |d| d.tooltip(ui::tip(t("正在读取段落…")))).into_any_element(), 13.));
            if !brief {
                out.push((div().flex_none().child(t("正在读取段落…")).into_any_element(), wide(t("正在读取段落…"))));
            }
            return out;
        }
        let stand = self.standing_of(facing);
        let (done, total, running, stopping) = (stand.done, stand.total, stand.running, stand.stopping);
        if total == 0 { return vec![] }
        let run = self.lib.as_ref().and_then(|lib| lib.facing_run.as_ref().filter(|_| lib.facing_for == facing.file));
        let with = tf!("{} · 同时 {} 段", "{} · {} paragraphs at a time", run.filter(|_| running).map_or_else(|| self.settings.profile_for_or_default(Task::Translate).labelled(), |run| run.model.clone()), self.settings.translate_workers);
        let count = tf!("{done} / {total} 段", "{done} / {total} paragraphs");
        if running || stand.terms {
            // Brief and being stopped, the mark is all there is: it says so itself.
            out.push((div().id(name("running-mark")).flex_none().child(ui::spinner(name("running"), 13., Theme::accent())).when(brief && stopping, |d| d.tooltip(ui::tip(format!("{count} · {}", t("正在停止…"))))).into_any_element(), 13.));
        }
        if !brief {
            // Before the first paragraph, what is being done is the paper's terms.
            let said = if stand.terms { t("正在定术语…").to_string() } else { count.clone() };
            let tip = if stand.terms { t("先读一遍这篇文献，定下术语的译法，这样同一个词前后译得一样；然后开始翻译").to_string() } else { with };
            let width = wide(&said);
            out.push((div().id(name("count")).flex_none().child(said).tooltip(ui::tip(tip)).into_any_element(), width));
        }
        // Brief, the count is said by what stands in its place.
        let said = |what: Option<String>| if brief { Some(what.map_or(count.clone(), |what| format!("{count} · {what}"))) } else { what };
        if stopping {
            if !brief {
                out.push((div().flex_none().child(t("正在停止…")).into_any_element(), wide(t("正在停止…"))));
            }
        } else if running || stand.terms {
            out.push((small("stop", t("停止")).when_some(said(None), |d, tip| d.tooltip(ui::tip(tip))).on_click(self.on(Cmd::FacingStop, cx)).into_any_element(), wide(t("停止")) + 12.));
        } else if let Some(label) = stand.next() {
            // What went wrong is said where the way on is: on the button that tries again. Paragraphs to make again
            // say why: their terms changed.
            let why = stand.error.clone().or_else(|| (done >= total).then(|| t("术语改了：这几段还是按原来的译的，点一下只重译它们").to_string()));
            let width = wide(&label) + 12.;
            out.push((small("run", &label).text_color(if stand.error.is_some() { Theme::danger() } else { Theme::accent() }).when_some(said(why), |d, tip| d.tooltip(ui::tip(tip))).on_click(self.on(run_it, cx)).into_any_element(), width));
        }
        if !running && !stand.terms {
            // What is to be looked at in the translation, as a list to go through: nothing while there is nothing.
            let remarked = self.lib.as_ref().map_or(0, |lib| facing.remarks(&lib.translations));
            if remarked > 0 {
                let label = remarked.to_string();
                let width = 24. + wide(&label);
                let look = div().id(name("remarks")).flex().flex_none().items_center().gap(px(3.)).h(text_px(24.)).px(px(5.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).text_size(text_px(12.)).text_color(Theme::warning())
                    .child(ui::icon("triangle-alert", 13., Theme::warning())).child(label)
                    .tooltip(ui::tip(tf!("{remarked} 段译文要看一眼：少了数字、没照术语译、漏译或显示不全。点开逐段去看", "{remarked} translated paragraphs to look at: a number missing, a term not followed, something left out or cut off. Open the list to go through them")));
                out.push((look.on_click(self.on_menu(MenuKind::FacingRemarks(facing.file.clone()), cx)).into_any_element(), width));
            }
            // The terms the paragraphs are translated by.
            let terms = ui::ghost_button(name("terms"), Some("book-open"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("术语：这篇文献里的词怎么译")));
            out.push((terms.on_click(self.on(Cmd::FacingTerms(facing.file.clone(), String::new()), cx)).into_any_element(), 24.));
        }
        // What there is of it can be kept as a file, once it is not being made.
        if done > 0 && !running {
            let save = ui::ghost_button(name("save"), Some("export"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("保存译文：存成 Word 或 Markdown 文件")));
            out.push((save.on_click(self.on_menu(MenuKind::FacingSave(facing.file.clone()), cx)).into_any_element(), 24.));
        }
        out
    }
}

/// What stands in place of what on each page (0-based) of a file's translation: each paragraph translated, being asked for, or still the page's own.
fn pieces(facing: &Facing, translations: &HashMap<String, Translated>) -> HashMap<usize, Vec<FacingPiece>> {
    let mut pages = HashMap::<usize, Vec<FacingPiece>>::new();
    for (at, (passage, key)) in facing.passages.iter().zip(&facing.keys).enumerate() {
        let said = facing.said(at, translations);
        let busy = matches!(translations.get(key), Some(Translated::Busy));
        pages.entry(passage.page - 1).or_default().push(FacingPiece {
            rect: passage.rect,
            size: passage.size,
            text: said.map(|(text, _)| SharedString::from(text.to_string())),
            busy,
            at,
            // One being made again says nothing against what it still shows.
            remark: if busy { None } else { facing.remark(at, translations).map(SharedString::from) },
        });
    }
    pages
}
