//! 筛选 at work: the state of the page (`Screen`), the queue the assistant reads through, and its run
//! (`screen_start`, `screen_next`): a few papers at a time, each answer a suggestion the person decides on.
//! The faces of the page are `screen.rs`, `screen_single.rs`, `screen_titles.rs` and `screen_confirm.rs`.

use crate::app::{Cmd, Library, Step, Workspace};
use crate::i18n::t;
use crate::input::TextInput;
use gpui::*;
use std::cell::RefCell;
use std::rc::Rc;
use wisp_core::ai;
use wisp_core::model::*;
use wisp_core::screening::{Confirming, Round, Standing};
use wisp_core::settings::Task;
use wisp_core::store::Suggestion;

/// The screening page: what to screen against, and the assistant's run
/// over the papers still waiting for a decision.
pub struct Screen {
    pub criteria: Entity<TextInput>,
    /// Papers the assistant has yet to be asked about in this run, last first.
    pub(crate) todo: Vec<String>,
    /// The papers being read right now, in the order they were started.
    pub reading: Vec<String>,
    pub total: usize,
    pub done: usize,
    /// Papers of the run the assistant gave no usable answer for.
    pub failed: usize,
    /// Failures since the last answer that could be used.
    streak: usize,
    /// The model the run was started with. It reads the run to its end: another one chosen meanwhile (under a
    /// conversation's box, in 设置) is for the next run.
    pub with: ai::Profile,
    /// Which part of the queue is on show: a suggested verdict, `none` for the papers without a suggestion, empty for all.
    pub filter: String,
    pub error: String,
    /// Bumped when a run starts or stops, so answers to an earlier one are dropped.
    pub(crate) run: u64,
    /// How the queue is worked through.
    pub mode: ScreenMode,
    /// 逐篇: the papers of this round and the one on show (`screen_single.rs`).
    pub round: Round,
    /// 确认: what the person changed in the list of suggestions (`screen_confirm.rs`).
    pub confirm: Confirming,
    /// 过标题: the rows ticked and the one the keys are on (`screen_titles.rs`); its field narrows the rows by words of their titles.
    pub titles: crate::screen_titles::Titles,
    pub titles_find: Entity<TextInput>,
    pub titles_scroll: UniformListScrollHandle,
    /// 归纳: what the decisions tell about the waiting papers (`screen_learn.rs`).
    pub learn: crate::screen_learn::Learning,
    /// What the last confirmation wrote, until the page is left: shown in place of the list, and how it is taken back.
    pub confirmed: Option<Confirmed>,
    /// The queue as it stands and what it was made of: the goal, the order, how many papers, waiting ones and
    /// suggestions there were (`Library::standing`).
    standing: RefCell<Option<((String, String, [usize; 3]), Rc<Standing>)>>,
    /// The write of 筛选记录 that decisions go into: this round's of 逐篇, or this visit's to the queue (`screen_record.rs`).
    pub open: Option<i64>,
    /// What this visit to the page wrote, the last last: what Z and ⌘Z take back.
    pub steps: Vec<Step>,
    pub rail_scroll: UniformListScrollHandle,
    pub confirm_scroll: UniformListScrollHandle,
    pub paper_scroll: ScrollHandle,
}

/// The faces of 筛选.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenMode {
    /// The queue as a list, with the assistant's run over it.
    #[default]
    Batch,
    /// One paper at a time, decided with a key.
    Single,
    /// The waiting papers by their titles, many decided at once.
    Titles,
    /// The assistant's suggestions looked over and written together.
    Confirm,
    /// What the decisions made so far tell about the papers still waiting.
    Learn,
}

/// What a confirmation wrote.
pub struct Confirmed {
    /// Its write in 筛选记录, which is how it is taken back.
    pub write: i64,
    pub papers: usize,
    /// How many papers got each status, in the order of `SCREENINGS`.
    pub counts: [usize; 4],
}

impl Screen {
    pub(crate) fn new(criteria: &str, cx: &mut App) -> Screen {
        let criteria = cx.new(|cx| TextInput::new("例如：只收以人类样本做单细胞测序的原始研究；综述、方法学文章不收。留空则按文献库的主题判断。", cx).multiline(3).with_text(criteria));
        let titles_find = cx.new(|cx| TextInput::new("题目里有这些词", cx));
        Screen { criteria, todo: vec![], reading: vec![], total: 0, done: 0, failed: 0, streak: 0, with: ai::Profile::default(), filter: String::new(), error: String::new(), run: 0, mode: ScreenMode::Batch, round: Round::default(), confirm: Confirming::default(), titles: Default::default(), titles_find, titles_scroll: UniformListScrollHandle::new(), learn: Default::default(), confirmed: None, standing: Default::default(), open: None, steps: vec![], rail_scroll: UniformListScrollHandle::new(), confirm_scroll: UniformListScrollHandle::new(), paper_scroll: ScrollHandle::new() }
    }

    /// Whether the assistant is working through the papers right now.
    pub fn running(&self) -> bool {
        !self.reading.is_empty() || !self.todo.is_empty()
    }
}

/// A run of the screening assistant gives up after this many papers in a
/// row without a usable answer: a wrong key or a service that is down
/// would fail every paper the same way.
pub(crate) const SCREEN_GIVE_UP: usize = 3;

impl Library {
    /// The suggestion that counts for a paper: one made against the
    /// screening goal as it is now. An older one is shown, but not acted on.
    pub fn current_suggestion(&self, paper_id: &str) -> Option<&Suggestion> {
        self.suggestions.get(paper_id).filter(|s| s.made_for(&self.info.criteria))
    }

    /// The papers waiting for a decision, and the decided ones back for another look, in the order the person keeps
    /// (`wisp_core::screening::queue`): every face of 筛选 follows it.
    pub fn screen_queue(&self) -> Vec<&Paper> {
        self.standing().queue.iter().filter_map(|&at| self.papers.get(at).or_else(|| self.inbox.get(at - self.papers.len()))).collect()
    }

    /// The queue and what the page counts of it (`wisp_core::screening::Standing`), kept until what it is made of
    /// changes: a frame reads it, and works nothing out over thousands of papers. The goal, the order and the numbers
    /// of papers and suggestions are compared here; whatever else changes a paper or a suggestion in place says so
    /// with `standing_changed`, as `reload` does.
    pub fn standing(&self) -> Rc<Standing> {
        let made_of = (self.info.criteria.clone(), self.info.screen_order.clone(), [self.papers.len(), self.inbox.len(), self.suggestions.len()]);
        if let Some((of, standing)) = self.screen.standing.borrow().as_ref() && *of == made_of { return standing.clone() }
        let papers: Vec<&Paper> = self.screenable().collect();
        let standing = Rc::new(Standing::of(&papers, &self.suggestions, &self.info.criteria, &self.info.screen_order));
        *self.screen.standing.borrow_mut() = Some((made_of, standing.clone()));
        standing
    }

    /// A paper or a suggestion is another one than it was: the queue is made again when it is next asked for.
    pub fn standing_changed(&mut self) {
        self.screen.standing.take();
    }

    /// Which part of the queue a paper belongs to (`wisp_core::screening::group`). It takes the paper, not its id: it
    /// is asked of one paper after another, and to find each by its id again goes through the whole library every time.
    pub fn screen_group(&self, paper: &Paper) -> &str {
        wisp_core::screening::group(paper, self.suggestions.get(&paper.id), &self.info.criteria)
    }

    /// The papers the assistant is still to be asked about against the
    /// goal as it is now: those waiting for a decision, or, with `decided`,
    /// those the person has decided.
    pub fn screen_unasked(&self, decided: bool) -> Vec<&Paper> {
        self.screenable().filter(|p| (p.screening != "pending") == decided && self.current_suggestion(&p.id).is_none()).collect()
    }

    /// The papers judged irrelevant: what 把排除的移到回收站 takes. Those left as 不确定 are not among them: they
    /// are the next round's.
    pub fn unincluded(&self) -> Vec<String> {
        self.papers.iter().filter(|p| p.screening == "irrelevant").map(|p| p.id.clone()).collect()
    }

    /// The papers left as 不确定, in the list or still outside it: what the next round looks at again.
    pub fn uncertain(&self) -> Vec<&Paper> {
        self.screenable().filter(|p| p.screening == "uncertain").collect()
    }

    /// The papers of the list that are included by coming in and were never judged: what the person brought in
    /// themselves (`Paper::taken_as_it_came`). They are no candidates, unless the person says so (`screen_own`).
    pub fn taken(&self) -> Vec<&Paper> {
        self.papers.iter().filter(|p| p.taken_as_it_came()).collect()
    }

    /// The part of the queue on show, and its filter. A part that has
    /// emptied (the last of its papers was decided) gives way to the whole queue.
    pub fn screen_view(&self) -> (Vec<&Paper>, &str) {
        let queue = self.screen_queue();
        let filter = self.screen.filter.as_str();
        if filter.is_empty() || self.standing().part(filter) == 0 { return (queue, "") }
        (queue.into_iter().filter(|p| self.screen_group(p) == filter).collect(), filter)
    }
}

impl Workspace {
    /// Have the queue in another order (a key of `screening::ORDERS`), kept
    /// with the library as the list's is. 过标题 shows it from its top.
    pub(crate) fn screen_order(&mut self, order: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.info.screen_order = order;
        lib.screen.titles_scroll.scroll_to_item(0, ScrollStrategy::Top);
        if let Err(err) = wisp_core::libraries::save(&lib.info) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    /// Start asking the assistant about the pending papers it has not judged
    /// against the goal as it is now (with `decided`, the decided ones),
    /// several at a time (设置 › AI says how many, and with which model).
    /// What it says is saved as a suggestion; the decision stays with the
    /// person, and a decided paper it sees otherwise comes back to the queue.
    /// With `only`, it is asked about those papers, whatever it said of them before.
    /// `scope` is which papers a run over the queue takes: `pending`, the
    /// `included` ones (继续筛), all `decided` ones, or `all` papers there are,
    /// whatever was said of them before; such a run begins a round of the
    /// funnel when the goal is new (`Store::begin_round`).
    pub(crate) fn screen_start(&mut self, scope: &str, only: Option<Vec<String>>, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Screen);
        let workers = self.settings.screen_workers;
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.screen.running() { return }
        lib.screen.error.clear();
        // The key and address are checked once here, not once per paper.
        if let Err(err) = if profile.judges() { wisp_core::judge::ready(&profile) } else { ai::plain_request(&profile, "s", "p").map(|_| ()) } {
            lib.screen.error = err;
            return cx.notify();
        }
        let whole = only.is_none();
        let mut todo: Vec<String> = only.unwrap_or_else(|| if scope == "all" { lib.screenable().map(|p| p.id.clone()).collect() } else { lib.screen_unasked(scope != "pending").iter().filter(|p| scope != "included" || p.screening == "included").map(|p| p.id.clone()).collect() });
        if todo.is_empty() {
            lib.screen.error = match scope {
                "pending" => t("待判断的文献都已经有按当前目标的建议了。"),
                "included" => t("已纳入的文献都有按当前目标的建议了。"),
                _ => t("已判断的文献都有按当前目标的建议了。"),
            }.into();
            return cx.notify();
        }
        // A round is over the waiting papers, the included or the decided: one over all of them goes by the decided, once there are any.
        let scope = if scope != "all" { scope } else if lib.screenable().any(|p| p.screening != "pending") { "decided" } else { "pending" };
        // A run over the queue is part of the funnel; asking about one paper is not.
        if whole && lib.store.begin_round(&lib.info.criteria, scope).is_ok() && let Ok(rounds) = lib.store.screening_rounds() { lib.rounds = rounds }
        todo.reverse();
        let screen = &mut lib.screen;
        screen.run += 1;
        (screen.total, screen.done, screen.failed, screen.streak, screen.todo) = (todo.len(), 0, 0, 0, todo);
        screen.reading.clear();
        screen.with = profile;
        let run = screen.run;
        for _ in 0..workers {
            self.screen_next(run, cx);
        }
        cx.notify();
    }

    /// 继续筛 before its goal is written: the caret goes to the end of 筛选目标, where the next level's condition is added.
    /// The button that led here starts the run once the goal is another one.
    pub(crate) fn screen_next_level(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        lib.screen.criteria.update(cx, |input, cx| {
            let end = input.text().len();
            input.select_range(end..end, cx);
            input.focus(window);
        });
    }

    /// 下一轮: every paper left as 不确定 waits for a decision again, as one write of 筛选记录 that Z takes back whole.
    /// What was said of each stays with it (the reason, the assistant's suggestion), for the second look.
    pub(crate) fn screen_next_round(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let decisions: Vec<_> = lib.uncertain().into_iter().map(|paper| crate::screen_record::decision(paper, "pending", &paper.screening_reason)).collect();
        if decisions.is_empty() { return }
        let criteria = lib.info.criteria.clone();
        let mut written = None;
        if !self.change(cx, |lib| {
            written = Some(lib.store.record_screenings(None, "next", &criteria, &decisions)?);
            Ok(())
        }) { return }
        let Some(lib) = self.lib.as_mut() else { return };
        if let Some(id) = written { lib.screen.steps.push(Step::Confirmation(id)) }
        self.say(tn!("不确定的 {n} 篇回到了待判断。按 Z 撤销。", "{n} back in the queue. Press Z to undo.", decisions.len(), "uncertain paper"), cx);
    }

    /// 放进筛选: the papers the person brought in themselves wait for a decision after all. A file of records
    /// downloaded from a database is a search's results, and only the person knows that it was one. A write of the
    /// record like any other, so Z and 筛选记录 take it back.
    pub(crate) fn screen_own(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let decisions: Vec<_> = lib.taken().into_iter().map(|paper| crate::screen_record::decision(paper, "pending", "")).collect();
        if decisions.is_empty() { return }
        let criteria = lib.info.criteria.clone();
        let mut written = None;
        if !self.change(cx, |lib| {
            written = Some(lib.store.record_screenings(None, "own", &criteria, &decisions)?);
            Ok(())
        }) { return }
        let Some(lib) = self.lib.as_mut() else { return };
        if let Some(id) = written { lib.screen.steps.push(Step::Confirmation(id)) }
        self.say(tn!("{n} 篇放进了筛选，等你判断。按 Z 撤销。", "{n} now waiting in screening. Press Z to undo.", decisions.len(), "paper"), cx);
    }

    /// Ask about the next paper of the run, and about the one after it once
    /// the answer is in. A paper without a usable answer is counted and
    /// left waiting; several of them in a row end the run.
    fn screen_next(&mut self, run: u64, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut().filter(|l| l.screen.run == run) else { return };
        let profile = lib.screen.with.clone();
        let Some(id) = lib.screen.todo.pop() else { return };
        // A paper that left the library meanwhile is done with, so the run still ends at its total.
        let Some(paper) = lib.paper(&id).cloned() else {
            lib.screen.done += 1;
            return self.screen_next(run, cx);
        };
        let pages = lib.store.paper_pages(&id).ok().flatten();
        let (system, prompt, basis) = ai::screen_prompt(&lib.info.topic, &lib.info.criteria, &paper, pages.as_deref());
        let author = profile.labelled();
        // What it is judged against, kept with the answer: the goal may change while it is read.
        let criteria = Some(lib.info.criteria.clone());
        // Nothing to read: say so without asking, rather than have the model guess from a title.
        if basis == "none" {
            let mut suggestion = Suggestion { paper_id: id, verdict: "uncertain".into(), reason: t("这篇文献没有摘要，也没有保存全文，无法判断。").into(), basis: basis.into(), author, criteria, ..Default::default() };
            let saved = lib.store.save_suggestion(&mut suggestion);
            lib.screen.done += 1;
            if saved.is_ok() {
                lib.suggestions.insert(suggestion.paper_id.clone(), suggestion);
                lib.standing_changed();
            }
            return self.screen_next(run, cx);
        }
        // A model that judges is asked its own way, about the abstract (the first pages without one): it answers
        // with a verdict and how sure it is, and no reason. Any other model is asked in words and reads the full text.
        let judge = profile.judges().then(|| wisp_core::judge::screen_request(&profile, &lib.info.topic, &lib.info.criteria, &paper, pages.as_deref()));
        let (request, basis) = match judge {
            Some(Ok((request, basis))) => (Ok(request), basis),
            Some(Err(err)) => (Err(err), basis),
            None => (ai::plain_request(&profile, &system, &prompt), basis),
        };
        let request = match request {
            Ok(request) => request,
            Err(err) => {
                lib.screen.error = err;
                lib.screen.todo.clear();
                return;
            }
        };
        lib.screen.reading.push(id);
        let (library, protocol, judges) = (lib.info.id.clone(), profile.protocol, profile.judges());
        let work = cx.background_executor().spawn(async move {
            let judged = if judges { wisp_net::judge(request).and_then(|reply| wisp_core::judge::read_screening(&reply)) } else { wisp_net::complete(request, protocol).and_then(|reply| ai::parse_judgement(&reply, &paper, pages.as_deref())) };
            (paper, judged)
        });
        cx.spawn(async move |this, cx| {
            let (paper, judged) = work.await;
            // The library on show, or one left while this run went on (`in_library`).
            this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|l| l.screen.run == run) else { return };
                lib.screen.reading.retain(|reading| *reading != paper.id);
                lib.screen.done += 1;
                let saved = judged.and_then(|j| {
                    let mut suggestion = Suggestion { paper_id: paper.id.clone(), verdict: j.verdict, reason: j.reason, excerpt: j.excerpt, page: j.page, basis: basis.into(), confidence: j.confidence, author, criteria, ..Default::default() };
                    lib.store.save_suggestion(&mut suggestion).map(|()| suggestion).map_err(|e| format!("{e:#}"))
                });
                match saved {
                    Ok(suggestion) => {
                        lib.screen.streak = 0;
                        lib.suggestions.insert(suggestion.paper_id.clone(), suggestion);
                        lib.standing_changed();
                        this.screen_next(run, cx);
                    }
                    Err(err) => {
                        lib.screen.failed += 1;
                        lib.screen.streak += 1;
                        if lib.screen.streak >= SCREEN_GIVE_UP {
                            lib.screen.error = tf!("连续 {SCREEN_GIVE_UP} 篇没有得到可用的回答，已停止。最后一篇「{}」：{err}", "Stopped after {SCREEN_GIVE_UP} consecutive unusable responses. Last paper “{}”: {err}", paper.title);
                            lib.screen.todo.clear();
                        } else {
                            lib.screen.error = tf!("「{}」没有判断成，留待下一轮：{err}", "Could not screen “{}”; left for the next round: {err}", paper.title);
                            this.screen_next(run, cx);
                        }
                    }
                }
                cx.notify();
            }))
            .ok();
        })
        .detach();
    }
}

impl Workspace {
    /// The library's screening goal made `goal`: one step of the field's Undo, kept as the field's own typing is. True when it was kept.
    pub(crate) fn criteria_set(&mut self, goal: &str, cx: &mut Context<Self>) -> bool {
        let Some(lib) = self.lib.as_mut() else { return false };
        if lib.info.criteria == goal { return true }
        lib.screen.criteria.update(cx, |input, cx| { let all = 0..input.text().len(); input.replace_range(all, goal, cx) });
        lib.info.criteria = goal.to_string();
        if let Err(err) = wisp_core::libraries::save(&lib.info) {
            self.fail(tf!("筛选目标没有保存：{err:#}", "Screening criteria not saved: {err:#}"), cx);
            return false;
        }
        true
    }

    /// 用这个目标重新筛选: the goal of an earlier write again, and the assistant asked about every paper under it, those
    /// it was asked about before and those decided too.
    pub(crate) fn screen_again(&mut self, goal: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.lib.as_ref().is_none_or(|lib| lib.screen.running()) { return }
        self.modal = None;
        if !self.criteria_set(&goal, cx) { return }
        self.run(Cmd::ScreenMode(ScreenMode::Batch), window, cx);
        self.screen_start("all", None, cx);
    }

    /// A line added to the library's screening goal, as the assistant's card (`offer::KINDS`, `screening_criteria`)
    /// showed it would read: one step of the field's Undo, kept as the field's own typing is. True when it was kept.
    pub(crate) fn criteria_add(&mut self, line: &str, cx: &mut Context<Self>) -> bool {
        let Some(lib) = self.lib.as_mut().filter(|lib| !lib.info.draft) else { return false };
        let now = wisp_core::habit::with_line(&lib.info.criteria, line);
        if now.chars().count() > 4000 {
            self.fail(t("筛选目标不能超过 4000 个字符。"), cx);
            return false;
        }
        if !self.criteria_set(&now, cx) { return false }
        self.say(tf!("已加进筛选目标：{line}", "Added to the screening criteria: {line}"), cx);
        true
    }
}
