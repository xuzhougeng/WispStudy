//! 圆桌 in the window: the talk of `wisp_core::roundtable` as a column beside the conversation, with the stage over it
//! (`stage.rs`). It begins on the home page (the start 开一场圆桌: the question in the box, whether the table waits
//! after every round and how many guests come, `Setup`), which makes a conversation and hands the steps to the
//! background as `Roundtable::next_job` gives them (`roundtable_pump`). `roundtable_back` writes what came of one and
//! hands out the next; the record is kept after every step (`Store::save_roundtable`), so the column is there again
//! when its library is opened.
//!
//! The column is read by parts (`Shown`): 概览 (who is at the table, what the round under way is doing, the host's
//! summing up, who held and who moved), 实录 (every round, every speech, with what it cites and whether that was
//! found) and 报告. The person opens the table, sends a guest away, gives one another model, asks for one more, says
//! something to the next round, chooses what it asks, and closes the table: `Cmd::Roundtable(Do)`.
//!
//! The speeches of the last round are said on the stage one after another as they come (`Seating::turns`): a turn
//! begins when the stage first draws it, so the stage's beats and the turns keep together. A guest chosen on the
//! stage is read in the record's place (`Seating::spot`): what it said in a round, whom it answered, what it cites.

use crate::app::{Cmd, Talk, Workspace};
use crate::explore::Held;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::stage::{self, Doing, Figure, Host, Scene};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::{collections::{HashMap, HashSet, VecDeque}, time::Instant};
use wisp_core::ai;
use wisp_core::roundtable::{self, Aim, Checked, Cite, Guest, Kind, Outcome, Outside, Pace, Plan, Progress, Round, Roundtable, Speech, Stance, State, Wait};
use wisp_core::settings::Task;

/// Steps done at once: the first round's guests speak side by side.
const AT_ONCE: usize = 6;
/// How wide the column's text is read at most.
const READ_W: f32 = 720.;
/// The guests a table may be asked to have, and the rounds an `Auto` table goes to.
pub(crate) const SEATS: [usize; 3] = [3, 4, 5];

/// What the home page's box holds of a talk before it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub pace: Pace,
    pub seats: usize,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { pace: Pace::Pause, seats: Plan::default().seats }
    }
}

/// Which part of the record the column shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Overview,
    Transcript,
    Report,
}

/// What the person can do with a talk.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Hand out no more steps; those under way come back.
    Stop,
    /// Go on, the steps that did not come tried again.
    Go,
    Show(Shown),
    /// Open the table: the first round.
    Confirm,
    /// A guest sent away before the table opened, or asked back.
    Away(usize, bool),
    /// The model a guest speaks with, a profile's id; empty for the conversation's.
    Model(usize, String),
    /// The field for a guest of one's own, open or closed; what it holds asked for.
    Own(bool),
    AddOwn,
    /// What the field at the foot holds: words for the next round, or what it asks once the table waits for that.
    Say,
    /// The next round, on this topic (none: the host's choice).
    Next(Option<String>),
    /// Close the table: the report.
    Conclude,
    /// The report written anew, of this kind.
    Rewrite(Aim),
    /// Whether the table waits after every round.
    Pace(Pace),
    /// 实录 of one guest, or of all.
    Filter(Option<usize>),
    /// The whole record to the conversation, or to the clipboard.
    Hand,
    Copy,
    /// The column beside the conversation, or closed so the conversation has the page.
    Beside(bool),
    /// The guests' walking in, or the speeches being said on the stage, cut short.
    Skip,
    /// A guest read in the record's place (chosen again, or none: the part that was read); a round of it.
    Spot(Option<usize>),
    SpotRound(usize),
    /// 实录 of one guest.
    Read(usize),
}

/// A library's talk as the window holds it.
pub(crate) struct Seating {
    pub run: Roundtable,
    /// Steps handed out and not yet back.
    pub out: usize,
    pub stopped: bool,
    pub error: String,
    /// What is being done for the steps under way, in words.
    doing: HashMap<usize, String>,
    held: Held<Outcome>,
    shown: Option<Shown>,
    pub away: bool,
    own: Entity<TextInput>,
    adding: bool,
    say: Entity<TextInput>,
    filter: Option<usize>,
    /// Something was done since the window has it: its end is worth saying.
    pub ran: bool,
    scroll: ScrollHandle,
    /// The guests the stage has had walk in, and the walking in under way: from which guest, to which, since when.
    entered: usize,
    entrance: Option<(usize, usize, Instant)>,
    /// The speeches the stage has had said, by round and guest; those to be said, by round, guest and how long; and
    /// when the first of them began.
    said: HashSet<(usize, usize)>,
    turns: VecDeque<(usize, usize, std::time::Duration)>,
    floor: Option<Instant>,
    /// The guest read in the record's place, and the round of it chosen.
    spot: Option<usize>,
    spot_round: Option<usize>,
    _heard: Vec<Subscription>,
}

impl Seating {
    fn new(run: Roundtable, fresh: bool, window: &mut Window, cx: &mut Context<Workspace>) -> Seating {
        let own = cx.new(|cx| TextInput::new("想再请谁？如「临床一线的医生」，回车请他来", cx));
        let say = cx.new(|cx| TextInput::new("插一句：下一轮各位嘉宾会照你的原话回应", cx));
        let heard = vec![
            cx.subscribe_in(&own, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Submit => this.run_roundtable(Do::AddOwn, window, cx),
                InputEvent::Cancel => this.run_roundtable(Do::Own(false), window, cx),
                _ => {}
            }),
            cx.subscribe_in(&say, window, |this, _, event: &InputEvent, window, cx| if let InputEvent::Submit = event { this.run_roundtable(Do::Say, window, cx) }),
        ];
        // Read back with steps waiting, it waits for the person: opening a library asks nothing of a model. Its
        // guests are seated already.
        let stopped = !fresh && !run.queue().is_empty();
        let entered = if fresh { 0 } else { run.seated().filter(|guest| !guest.name.is_empty()).count() };
        // What was said before the window had it is not said again.
        let said = run.rounds.iter().flat_map(|round| round.speeches.iter().map(|speech| (round.n, speech.guest))).collect();
        Seating { run, out: 0, stopped, error: String::new(), doing: HashMap::new(), held: Held::default(), shown: None, away: false, own, adding: false, say, filter: None, ran: false, scroll: ScrollHandle::new(), entered, entrance: None, said, turns: VecDeque::new(), floor: None, spot: None, spot_round: None, _heard: heard }
    }

    /// Whether it is at work: steps under way, the next about to be handed out, or steps waiting to be tried again.
    pub fn busy(&self) -> bool {
        self.error.is_empty() && (self.out > 0 || !self.held.waiting.is_empty() || (!self.stopped && !self.run.queue().is_empty()))
    }

    fn put_back(&mut self, held: Vec<(usize, Outcome)>) {
        for (step, outcome) in held {
            self.doing.remove(&step);
            self.run.put_back(step, outcome);
        }
    }

    /// The part on show: the one chosen, else the report once there is one, else 概览.
    fn showing(&self) -> Shown {
        match self.shown {
            Some(Shown::Report) if !self.run.closing && self.run.report.is_none() => Shown::Overview,
            Some(shown) => shown,
            None if self.run.report.is_some() => Shown::Report,
            None => Shown::Overview,
        }
    }

    /// The guests at the table with a name, as the stage has them.
    fn figures(&self) -> Vec<(usize, &Guest)> {
        self.run.guests.iter().enumerate().filter(|(_, guest)| !guest.gone && !guest.name.is_empty()).collect()
    }

    /// The guest read in the record's place, while it is at the table.
    fn spotted(&self) -> Option<usize> {
        self.spot.filter(|id| self.figures().iter().any(|(_, guest)| guest.id == *id))
    }

    /// The turns of the stage as the time has them: the one said ended gives the floor to the next, which begins now;
    /// a speech of the last round that came since is given a turn after those waiting, once every guest has walked
    /// in. Under the setting that turns 工作动画 off nothing is said on the stage.
    fn take_turns(&mut self, now: Instant) {
        let animated = crate::theme::work_animation();
        if self.entrance.is_none() && let Some(round) = self.run.rounds.last() {
            for speech in &round.speeches {
                if !self.said.insert((round.n, speech.guest)) || !animated { continue }
                self.turns.push_back((round.n, speech.guest, stage::turn_length(&turn_of(&self.run, round, speech))));
            }
        }
        // Earlier rounds that came while the stage was not drawn are not said.
        for round in self.run.rounds.iter().rev().skip(1) {
            for speech in &round.speeches { self.said.insert((round.n, speech.guest)); }
        }
        while let Some(&(.., length)) = self.turns.front() {
            match self.floor {
                Some(began) if began + length <= now => {
                    self.turns.pop_front();
                    self.floor = None;
                }
                Some(_) => break,
                None => {
                    self.floor = Some(now);
                    break;
                }
            }
        }
        if self.turns.is_empty() { self.floor = None }
    }
}

/// A speech as the stage says it: its line, and the guest at the table it answers first.
fn turn_of(run: &Roundtable, round: &Round, speech: &Speech) -> stage::Turn {
    let to = speech.replies.iter().find_map(|reply| {
        let to = reply.to.trim();
        run.seated().find(|guest| guest.id != speech.guest && !guest.name.is_empty() && !to.is_empty() && (to.contains(guest.name.as_str()) || guest.name.contains(to))).map(|guest| guest.id)
    });
    stage::Turn { key: format!("{}-{}", round.n, speech.guest).into(), speaker: speech.guest, to, gist: speech.gist.clone().into(), shifts: speech.stance == Stance::Shifts }
}

/// What is being done for a step, in a few words.
fn doing_words(run: &Roundtable, kind: Kind, of: usize, progress: &Progress) -> String {
    let name = run.guest(of).map_or(String::new(), |guest| guest.name.clone());
    match (kind, progress) {
        (_, Progress::Searching(query)) => tf!("检索：{}", "Searching: {}", query),
        (Kind::Check, Progress::Checking(done, total)) => tf!("核对出处 {} / {}", "Checking sources {} / {}", done + 1, total),
        (_, Progress::Checking(done, total)) => tf!("核对嘉宾的代表作 {} / {}", "Checking the guests' works {} / {}", done + 1, total),
        (Kind::Cast, _) => t("主持人在查资料、请嘉宾…").into(),
        (Kind::Guest, _) => t("主持人去请新嘉宾…").into(),
        (Kind::Speak, _) => tf!("「{}」正在发言…", "“{}” is speaking…", name),
        (Kind::Check, _) => t("核对这一轮引用的出处…").into(),
        (Kind::Digest, _) => t("主持人在整理这一轮…").into(),
        (Kind::Report, _) => t("主持人在写报告…").into(),
    }
}

/// Under the home page's box while 开一场圆桌 is chosen: what sending sets going.
pub(crate) fn setup_line(setup: Setup) -> String {
    match setup.pace {
        Pace::Pause => tf!("写下要讨论的问题。主持人先查资料、请 {} 位嘉宾，你确认后开始；每轮结束停下来，由你定下一轮问什么", "Write the question. The host looks it up and asks {} guests; you open the table, and after every round you say what the next asks", setup.seats),
        Pace::Auto => tf!("写下要讨论的问题。主持人先查资料、请 {} 位嘉宾，你确认后自动讨论 {} 轮并写报告；随时可以插话", "Write the question. The host looks it up and asks {} guests; once you open the table they talk {} rounds by themselves and the report is written. Speak up at any time", setup.seats, Plan::default().rounds),
    }
}

/// A citation's state as a chip's words and colour.
fn checked_chip(checked: Checked) -> AnyElement {
    let colour = match checked {
        Checked::Verified => Theme::success(),
        Checked::Unverified => Theme::warning(),
        Checked::Unchecked => Theme::text_tertiary(),
    };
    ui::chip(t(checked.label()), colour, Theme::bg_sunken()).flex_none().into_any_element()
}

/// A guest's face, small, beside its name: the stage's figure, still.
fn face(look: usize, grey: bool) -> AnyElement {
    let colour = if grey { Theme::text_tertiary() } else { guest_colour(look) };
    div().flex_none().w(px(24.)).h(px(18.)).child(canvas(|_, _, _| (), move |bounds, _, window, _| {
        let cell = crate::mascot::whole_cell(2., window.scale_factor(), false);
        crate::mascot::paint_guest(bounds.origin, cell, if grey { crate::mascot::Gaze::Shut } else { crate::mascot::Gaze::Out }, [true, true], false, colour, window);
    }).size_full()).into_any_element()
}

/// A guest's colour on the stage, by its place among those asked.
fn guest_colour(look: usize) -> Hsla {
    const ORDER: [usize; 7] = [3, 1, 2, 4, 5, 6, 0];
    crate::theme::ACCENTS[ORDER[look.saturating_sub(1) % ORDER.len()]].strong()
}

impl Workspace {
    /// The field at the foot (or, `own`, the one for a guest of one's own) filled by a scripted step.
    #[cfg(debug_assertions)]
    pub(crate) fn roundtable_field(&mut self, own: bool, words: &str, cx: &mut Context<Self>) {
        if let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) { (if own { &rt.own } else { &rt.say }).update(cx, |input, cx| input.set_text(words, cx)) }
    }

    /// The last round's speeches said on the stage again, by a scripted step.
    #[cfg(debug_assertions)]
    pub(crate) fn roundtable_replay(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_mut().and_then(|lib| lib.roundtable.as_mut()) else { return };
        let Some(last) = rt.run.rounds.last().map(|round| round.n) else { return };
        rt.said.retain(|(round, _)| *round != last);
        (rt.turns, rt.floor) = (VecDeque::new(), None);
        cx.notify();
    }

    /// Whether the talk's column stands beside the library's conversation.
    pub(crate) fn roundtable_on_show(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.roundtable.as_ref().is_some_and(|rt| !rt.away))
    }

    /// The talk a library just opened was last left with.
    pub(crate) fn roundtable_take_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.lib.as_ref().filter(|lib| lib.roundtable.is_none()).and_then(|lib| lib.store.roundtables().ok()).and_then(|runs| runs.into_iter().next()) else { return };
        let seating = Seating::new(run, false, window, cx);
        if let Some(lib) = self.lib.as_mut() { lib.roundtable = Some(seating) }
    }

    /// From the home page's box: a conversation is made for the talk, and the host sets to work.
    pub(crate) fn roundtable_begin(&mut self, question: String, setup: Setup, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("圆桌需要一个模型服务（{}）。在设置 › AI 里配置后再开始。", "A round table needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        let about: String = ui::one_line(&question).chars().take(40).collect();
        let info = match wisp_core::libraries::create_draft(&self.root, &tf!("圆桌：{}", "Round table: {}", about)) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = wisp_core::libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        let language = if crate::i18n::is_english() { "en" } else { "zh" };
        let plan = Plan { question: question.trim().to_string(), pace: setup.pace, seats: setup.seats, language: language.into(), ..Default::default() };
        let seating = Seating::new(Roundtable::new(plan), true, window, cx);
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.id == info.id) else { return };
        lib.roundtable = Some(seating);
        self.roundtable_pump(cx);
    }

    /// Hand steps to the background while some can be done and fewer than `AT_ONCE` are out, and keep the record.
    fn roundtable_pump(&mut self, cx: &mut Context<Self>) {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        let profiles = self.settings.profiles();
        // The web is searched only when a search is set up: a host that asks it otherwise hears a refusal for each query.
        let web = wisp_core::websearch::ready(&self.settings, "").is_ok();
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        let Some(rt) = lib.roundtable.as_mut() else { return };
        let mut jobs = vec![];
        while !rt.stopped && rt.out + jobs.len() < AT_ONCE {
            let Some(job) = rt.run.next_job() else { break };
            jobs.push(job);
        }
        rt.out += jobs.len();
        if !jobs.is_empty() { rt.ran = true }
        let run = rt.run.id.clone();
        for job in jobs {
            let (step, kind, of) = (job.step, job.kind, job.of);
            rt.doing.insert(step, doing_words(&rt.run, kind, of, &Progress::Asking));
            let (said, heard) = async_channel::unbounded::<Progress>();
            let (chat, profiles) = (chat.clone(), profiles.clone());
            let work = cx.background_executor().spawn(async move {
                let fetch = |url: &str| wisp_net::get_text(url);
                let complete = |profile: &wisp_core::ai::Profile, system: &str, prompt: &str| ai::talk_request(profile, system, &[prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));
                // A guest's own model; when it does not answer, the conversation's once in its place.
                let ask = |model: &str, system: &str, prompt: &str| -> Result<(String, String, bool), String> {
                    match profiles.iter().find(|profile| !model.is_empty() && profile.id == model && profile.missing().is_none()) {
                        Some(own) => match complete(own, system, prompt) {
                            Ok(answer) => Ok((answer, own.title(), false)),
                            Err(_) => complete(&chat, system, prompt).map(|answer| (answer, chat.title(), true)),
                        },
                        None => complete(&chat, system, prompt).map(|answer| (answer, chat.title(), false)),
                    }
                };
                let report = |progress: Progress| { let _ = said.try_send(progress); };
                let search: Option<wisp_core::websearch::Search> = if web { Some(&wisp_net::web_search) } else { None };
                roundtable::work(&job, &Outside { fetch: &fetch, search, ask: &ask }, &report)
            });
            let (at, on) = (library.clone(), run.clone());
            cx.spawn(async move |this, cx| {
                while let Ok(progress) = heard.recv().await {
                    if this.update(cx, |this, cx| this.roundtable_heard(&at, &on, step, kind, of, &progress, cx)).is_err() { break }
                }
            }).detach();
            let (at, on) = (library.clone(), run.clone());
            cx.spawn(async move |this, cx| {
                let outcome = work.await;
                let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.roundtable_back(&on, step, outcome, cx)));
            }).detach();
        }
        self.roundtable_keep(cx);
    }

    /// A step's progress was said, for the library on show or one left at work.
    #[allow(clippy::too_many_arguments)]
    fn roundtable_heard(&mut self, library: &str, run: &str, step: usize, kind: Kind, of: usize, progress: &Progress, cx: &mut Context<Self>) {
        let lib = self.lib.as_mut().filter(|lib| lib.info.id == library).or_else(|| self.parked.iter_mut().find(|lib| lib.info.id == library));
        let Some(rt) = lib.and_then(|lib| lib.roundtable.as_mut()).filter(|rt| rt.run.id == run) else { return };
        if rt.doing.contains_key(&step) {
            let words = doing_words(&rt.run, kind, of, progress);
            rt.doing.insert(step, words);
        }
        cx.notify();
    }

    /// The models guests are spread over when they come: the conversation's (empty) first, then the first model set
    /// up of each other service, so that a table speaks with as many services as the person has.
    fn spread_models(&self) -> Vec<String> {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        let mut models = vec![String::new()];
        let mut services = vec![chat.provider.clone()];
        for profile in self.settings.profiles().into_iter().filter(|profile| profile.missing().is_none()) {
            if services.contains(&profile.provider) { continue }
            services.push(profile.provider.clone());
            models.push(profile.id);
        }
        models
    }

    /// A step came back: what it came to goes into the record, and the next steps are handed out.
    fn roundtable_back(&mut self, run: &str, step: usize, outcome: Outcome, cx: &mut Context<Self>) {
        let models = self.spread_models();
        let Some(rt) = self.lib.as_mut().and_then(|lib| lib.roundtable.as_mut()).filter(|rt| rt.run.id == run) else { return };
        rt.out = rt.out.saturating_sub(1);
        rt.doing.remove(&step);
        let outcome = match outcome.unreached().map(String::from) {
            Some(_) if rt.stopped => {
                rt.run.put_back(step, outcome);
                return self.roundtable_keep(cx);
            }
            Some(why) => match rt.held.hold(step, &why, outcome) {
                Ok(wait) => {
                    rt.doing.insert(step, t("没有做成，等一会儿再试").into());
                    if let Some((wait, turn)) = wait {
                        let (library, run) = (self.lib.as_ref().map(|lib| lib.info.id.clone()).unwrap_or_default(), run.to_string());
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(wait).await;
                            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| this.roundtable_wake(&run, turn, cx)));
                        }).detach();
                    }
                    return self.roundtable_pump(cx);
                }
                Err(outcome) => outcome,
            },
            None => outcome,
        };
        rt.held.came(step);
        let came = rt.run.steps.get(step).map(|step| (step.kind, step.of));
        rt.run.finish(step, outcome);
        // Guests that just came are spread over the services the person has; the cards say which, to be changed.
        let ids: Vec<usize> = match came {
            Some((Kind::Cast, _)) => rt.run.guests.iter().map(|guest| guest.id).collect(),
            Some((Kind::Guest, of)) => vec![of],
            _ => vec![],
        };
        if !ids.is_empty() { rt.run.spread(&ids, &models) }
        self.roundtable_pump(cx);
    }

    fn roundtable_wake(&mut self, run: &str, turn: usize, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_mut().and_then(|lib| lib.roundtable.as_mut()).filter(|rt| rt.run.id == run) else { return };
        let back = rt.held.wake(turn);
        if back.is_empty() { return }
        rt.put_back(back);
        self.roundtable_pump(cx);
    }

    /// Keep the record in the library as it stands.
    fn roundtable_keep(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(rt) = lib.roundtable.as_ref().filter(|rt| !rt.run.id.is_empty()) else { return cx.notify() };
        if let Err(err) = lib.store.save_roundtable(&rt.run) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    pub(crate) fn run_roundtable(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(rt) = lib.roundtable.as_mut() else { return };
        match what {
            Do::Stop => {
                rt.stopped = true;
                let held = rt.held.let_go(false);
                rt.put_back(held);
            }
            Do::Go => {
                (rt.stopped, rt.error) = (false, String::new());
                let held = rt.held.let_go(true);
                rt.put_back(held);
                rt.run.retry();
                return self.roundtable_pump(cx);
            }
            Do::Show(shown) => {
                if rt.shown != Some(shown) || rt.spot.is_some() { rt.scroll = ScrollHandle::new() }
                (rt.shown, rt.spot) = (Some(shown), None);
                return cx.notify();
            }
            Do::Spot(spot) => {
                rt.spot = if spot == rt.spotted() { None } else { spot };
                (rt.spot_round, rt.scroll) = (None, ScrollHandle::new());
                return cx.notify();
            }
            Do::SpotRound(round) => {
                rt.spot_round = Some(round);
                return cx.notify();
            }
            Do::Read(id) => {
                (rt.filter, rt.shown, rt.spot, rt.scroll) = (Some(id), Some(Shown::Transcript), None, ScrollHandle::new());
                return cx.notify();
            }
            Do::Confirm => {
                if !rt.run.confirm() { return cx.notify() }
                rt.stopped = false;
                return self.roundtable_pump(cx);
            }
            Do::Away(id, gone) => rt.run.send_away(id, gone),
            Do::Model(id, model) => rt.run.set_model(id, &model),
            Do::Own(open) => {
                rt.adding = open;
                if open { rt.own.read(cx).focus(window) } else { window.focus(&self.focus) }
                return cx.notify();
            }
            Do::AddOwn => {
                let what = rt.own.read(cx).text().trim().to_string();
                rt.adding = false;
                rt.own.update(cx, |input, cx| input.set_text("", cx));
                if rt.run.add_guest(&what).is_none() { return cx.notify() }
                rt.stopped = false;
                return self.roundtable_pump(cx);
            }
            Do::Say => {
                let words = rt.say.read(cx).text().trim().to_string();
                // Waiting for the next round, the words are what it asks; else they go to the next round as said.
                if rt.run.awaiting() == Some(Wait::Next) {
                    if !rt.run.next_round(&words) { return cx.notify() }
                } else if !rt.run.interject(&words) {
                    return cx.notify();
                }
                rt.say.update(cx, |input, cx| input.set_text("", cx));
                rt.stopped = false;
                return self.roundtable_pump(cx);
            }
            Do::Next(topic) => {
                if !rt.run.next_round(topic.as_deref().unwrap_or("")) { return cx.notify() }
                rt.stopped = false;
                return self.roundtable_pump(cx);
            }
            Do::Conclude => {
                if !rt.run.conclude() { return cx.notify() }
                (rt.stopped, rt.shown) = (false, Some(Shown::Report));
                return self.roundtable_pump(cx);
            }
            Do::Rewrite(aim) => {
                if !rt.run.rewrite(aim) { return cx.notify() }
                rt.stopped = false;
                return self.roundtable_pump(cx);
            }
            Do::Pace(pace) => {
                rt.run.plan.pace = pace;
                // Set going while it waits for the next round: it goes on by itself, a round more at least.
                if pace == Pace::Auto {
                    rt.run.plan.rounds = rt.run.plan.rounds.max(rt.run.rounds.len() + 1);
                    if rt.run.next_round("") {
                        rt.stopped = false;
                        return self.roundtable_pump(cx);
                    }
                }
            }
            Do::Filter(guest) => {
                rt.filter = guest;
                return cx.notify();
            }
            Do::Hand => {
                let text = rt.run.record();
                lib.library_chat.input.read(cx).focus(window);
                return self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
            }
            Do::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(rt.run.record()));
                return self.say(t("圆桌记录已复制。"), cx);
            }
            Do::Beside(show) => {
                rt.away = !show;
                return cx.notify();
            }
            Do::Skip => {
                rt.entered = rt.figures().len();
                rt.entrance = None;
                // The speeches not yet said are taken as said.
                rt.take_turns(Instant::now());
                (rt.turns, rt.floor) = (VecDeque::new(), None);
                return cx.notify();
            }
        }
        self.roundtable_keep(cx);
    }

    /// The assistant's page with the talk beside the conversation.
    pub(crate) fn render_with_roundtable(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let column = self.render_roundtable(self.beside_width(width), window, cx);
        self.render_beside_conversation(width, column, window, cx)
    }

    /// What the stage shows of the record as it stands; the guests walking in, by when they began to.
    fn roundtable_scene(&mut self, width: f32) -> Option<Scene> {
        let rt = self.lib.as_mut()?.roundtable.as_mut()?;
        rt.take_turns(Instant::now());
        let run = &rt.run;
        // The speech being said, and the guests whose speeches wait for their turns.
        let turn = rt.turns.front().filter(|_| rt.floor.is_some()).and_then(|(n, guest, _)| {
            let round = run.rounds.iter().find(|round| round.n == *n)?;
            Some(turn_of(run, round, round.speeches.iter().find(|speech| speech.guest == *guest)?))
        });
        let queued: Vec<usize> = rt.turns.iter().skip(1).map(|(_, guest, _)| *guest).collect();
        let state_of = |kind: Kind| run.steps.iter().filter(|step| step.kind == kind).map(|step| step.state).collect::<Vec<_>>();
        let working = |kind: Kind| state_of(kind).contains(&State::Working);
        let last = run.rounds.last();
        let speaking = run.speaking();
        let figures: Vec<Figure> = rt.figures().into_iter().map(|(n, guest)| {
            let failed = last.is_some_and(|round| run.step(Kind::Speak, round.n, guest.id).is_some_and(|step| step.state == State::Failed));
            let doing = if speaking.contains(&guest.id) { Doing::Speaking } else if failed { Doing::Failed } else { Doing::Sitting };
            let moved = last.and_then(|round| round.digest.as_ref()).is_some_and(|digest| digest.moves.iter().any(|m| m.guest == guest.id && !m.holds));
            Figure { id: guest.id, name: guest.name.clone().into(), look: n + 1, doing, moved, intro: guest.intro.clone().into(), queued: queued.contains(&guest.id) }
        }).collect();
        let cast = run.steps.first().map(|step| step.state);
        let host = if matches!(cast, Some(State::Working | State::Waiting)) && !rt.stopped || working(Kind::Check) {
            Host::Searching
        } else if working(Kind::Digest) || working(Kind::Report) || working(Kind::Guest) {
            Host::Writing
        } else if run.report.is_some() {
            Host::Glad
        } else if run.awaiting().is_some() {
            Host::Waiting
        } else {
            Host::Resting
        };
        let doing = |kind: Kind| run.steps.iter().enumerate().find(|(_, step)| step.kind == kind && step.state == State::Working).and_then(|(at, _)| rt.doing.get(&at).cloned());
        let host_line: Option<String> = if !rt.error.is_empty() {
            Some(t("出了点问题，看下面。").into())
        } else if matches!(cast, Some(State::Failed)) {
            Some(t("没请到嘉宾，看下面。").into())
        } else if matches!(cast, Some(State::Working)) {
            doing(Kind::Cast).or_else(|| Some(t("我先查查资料，看该请谁来…").into()))
        } else if working(Kind::Guest) {
            Some(t("稍等，我再去请一位…").into())
        } else if run.awaiting() == Some(Wait::Cast) {
            Some(t("嘉宾到齐了！看看合不合适，再点「开始第一轮」。").into())
        } else if working(Kind::Digest) {
            Some(t("我来整理一下这一轮…").into())
        } else if working(Kind::Report) {
            Some(t("我来把讨论写成报告…").into())
        } else if working(Kind::Speak) {
            Some(if run.rounds.len() <= 1 { t("第一轮，请各位亮观点！").into() } else { tf!("第 {} 轮，有请各位！", "Round {}: over to you!", run.rounds.len()) })
        } else if run.awaiting() == Some(Wait::Next) {
            Some(tf!("第 {} 轮结束。下一轮问什么？", "Round {} is over. What should the next one ask?", run.rounds.len()))
        } else if run.report.is_some() {
            Some(t("报告写好了，在「报告」里。").into())
        } else if rt.stopped && !run.done() {
            Some(t("先停一下，点继续接着聊。").into())
        } else {
            None
        };
        let words: Vec<&String> = run.rounds.iter().flat_map(|round| round.words.iter()).chain(run.words.iter()).collect();
        let said = words.last().map(|words_said| (SharedString::from(format!("{}", words.len())), SharedString::from((*words_said).clone())));
        // The walking in: begun for guests the stage has not had yet, ended once it has played.
        let count = figures.len();
        if count < rt.entered { rt.entered = count }
        let spot = rt.spotted();
        let mut scene = Scene { id: run.id.clone(), width, seats: run.plan.seats, host, host_line: host_line.map(SharedString::from), figures, entering: rt.entered, said, done: run.report.is_some(), turn, spot };
        match rt.entrance {
            Some((from, to, began)) if to == count => {
                scene.entering = from;
                if began.elapsed() >= stage::entrance_length(&scene) {
                    (rt.entered, rt.entrance, scene.entering) = (to, None, to);
                }
            }
            _ if count > rt.entered => {
                rt.entrance = Some((rt.entered, count, Instant::now()));
                scene.entering = rt.entered;
            }
            _ => rt.entrance = None,
        }
        Some(scene)
    }

    /// The talk's column: its head, the stage, the parts to read, the record, and the field at the foot.
    fn render_roundtable(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let scene = self.roundtable_scene(width);
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return div() };
        let run = &rt.run;
        let busy = rt.busy();
        let (done, total) = run.progress();
        let state = if !rt.error.is_empty() {
            t("没有开始").to_string()
        } else if rt.stopped && rt.out > 0 {
            t("正在停下：等正在做的做完").to_string()
        } else if !rt.held.waiting.is_empty() {
            tn!("{n} 步没有做成，等着再试", "{n} did not come and will be tried again", rt.held.waiting.len(), "step")
        } else if run.guests.is_empty() {
            t("主持人在查资料、请嘉宾").to_string()
        } else if run.report.is_some() {
            tf!("{} 位嘉宾 · {} 轮 · 报告写好了", "{} guests · {} rounds · report written", run.seated().count(), run.rounds.len())
        } else if busy {
            tf!("{} 位嘉宾 · 第 {} 轮 · {} / {} 步", "{} guests · round {} · step {} of {}", run.seated().count(), run.rounds.len().max(1), done, total)
        } else {
            tf!("{} 位嘉宾 · {} 轮", "{} guests · {} rounds", run.seated().count(), run.rounds.len())
        };
        let act = |id: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, Theme::text_secondary(), tip).on_click(this.on(Cmd::Roundtable(cmd), cx));
        let waiting = !run.queue().is_empty() || !run.failed().is_empty();
        let title = if run.title.is_empty() { t("圆桌").to_string() } else { run.title.clone() };
        let head = ui::column_head()
            .child(ui::icon("users", 15., Theme::text_secondary()))
            .child(div().flex_1().min_w_0().flex().flex_col().pl(px(4.))
                .child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(SharedString::from(ui::one_line(&title))))
                .child(div().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(state)))
            .when(busy, |d| d.child(act("rt-stop", "pause", t("停下：正在做的做完，不再做下一步").into(), Do::Stop, self, cx)))
            .when(!busy && waiting, |d| d.child(act("rt-go", "play", t("继续").into(), Do::Go, self, cx)))
            .when(!run.rounds.is_empty(), |d| d.child(act("rt-hand", "quote", t("把整场圆桌的记录交给对话").into(), Do::Hand, self, cx)).child(act("rt-copy", "copy", t("复制圆桌记录").into(), Do::Copy, self, cx)))
            .child(act("rt-close", "x", t("收起圆桌，只留对话").into(), Do::Beside(false), self, cx));
        let entering = rt.entrance.is_some();
        // While the guests walk in, or more than one speech waits to be said, a way to have it all done at once.
        let skip = if entering { Some(t("跳过入场")) } else if rt.turns.len() > 1 { Some(t("跳过发言")) } else { None };
        let stage = scene.map(|scene| {
            // Each guest's place is a way to read what it said.
            let seats: Vec<AnyElement> = scene.figures.iter().zip(stage::seats(&scene)).map(|(figure, (id, x, w))| {
                div().id(("rt-seat", id)).absolute().left(px(x - w / 2.)).top(px(48.)).w(px(w)).h(px(100.)).cursor_pointer()
                    .tooltip(ui::tip(tf!("看「{}」说了什么", "Read what “{}” said", figure.name)))
                    .on_click(self.on(Cmd::Roundtable(Do::Spot(Some(id))), cx))
                    .into_any_element()
            }).collect();
            div().id("rt-stage").relative().flex_none().w(px(width)).h(px(stage::STAGE_H)).border_b_1().border_color(Theme::line()).bg(Theme::bg_body())
                .child(stage::stage(scene))
                .children(seats)
                .children(skip.map(|words| div().absolute().top(px(8.)).right(px(10.)).child(ui::ghost_button("rt-skip", Some("chevron-right"), Some(words.into())).h(text_px(22.)).text_size(text_px(11.)).on_click(self.on(Cmd::Roundtable(Do::Skip), cx)))))
        });
        let tabs = self.roundtable_tabs(cx);
        let rows = self.roundtable_rows(window, cx);
        let foot = self.roundtable_foot(window, cx);
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return div() };
        let read = (width - 40.).clamp(120., READ_W);
        let column = |inner: Div| div().flex().justify_center().child(inner.flex_none().w(px(read)));
        div().flex().flex_col().size_full().bg(Theme::bg_body())
            .child(head)
            .children(stage)
            .child(div().flex_none().px(px(20.)).py(px(8.)).border_b_1().border_color(Theme::line()).child(column(div().flex().flex_wrap().items_center().gap(px(6.)).children(tabs))))
            .child(div().id("rt-record").flex_1().min_h_0().overflow_y_scroll().track_scroll(&rt.scroll).px(px(20.)).py(px(14.)).flex().flex_col().gap(px(8.))
                .children(rows.into_iter().map(|row| column(div().flex().flex_col().child(row)))))
            .children(foot)
    }

    fn roundtable_tabs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return vec![] };
        let showing = rt.showing();
        let speeches: usize = rt.run.rounds.iter().map(|round| round.speeches.len()).sum();
        let mut tabs = vec![(Shown::Overview, t("概览").to_string()), (Shown::Transcript, if speeches > 0 { tf!("实录 {}", "Transcript {}", speeches) } else { t("实录").to_string() })];
        if rt.run.closing || rt.run.report.is_some() { tabs.push((Shown::Report, t("报告").to_string())) }
        tabs.into_iter().map(|(shown, words)| {
            let chosen = shown == showing && rt.spotted().is_none();
            div().id(SharedString::from(format!("rt-tab-{shown:?}"))).flex().flex_none().items_center().h(text_px(28.)).px(px(10.)).rounded(px(7.)).border_1().border_color(if chosen { Theme::accent() } else { Theme::line() }).bg(if chosen { Theme::accent_soft() } else { Theme::bg_body() }).text_size(text_px(12.5)).text_color(if chosen { Theme::accent() } else { Theme::text_secondary() }).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .child(words)
                .on_click(self.on(Cmd::Roundtable(Do::Show(shown)), cx))
                .into_any_element()
        }).collect()
    }

    /// The field at the foot: words for the next round, or what it asks; with the field for a guest of one's own over
    /// it while that is open.
    fn roundtable_foot(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let rt = self.lib.as_ref()?.roundtable.as_ref()?;
        let run = &rt.run;
        if rt.adding {
            return Some(div().flex().flex_none().items_center().gap(px(8.)).px(px(16.)).py(px(8.)).border_t_1().border_color(Theme::line())
                .child(div().flex_1().min_w_0().child(ui::field(&rt.own, window, cx)))
                .child(ui::icon_action("rt-own-close", "x", Theme::text_tertiary(), t("不请了")).on_click(self.on(Cmd::Roundtable(Do::Own(false)), cx))));
        }
        if !run.confirmed || run.report.is_some() || run.closing { return None }
        let next = run.awaiting() == Some(Wait::Next);
        let hint = if next { t("自己写下一轮的问题，回车开始；不写就用主持人推荐的第一个") } else { t("插一句：下一轮各位嘉宾会照你的原话正面回应") };
        rt.say.update(cx, |input, _| input.set_placeholder(hint));
        Some(div().flex().flex_none().items_center().gap(px(8.)).px(px(16.)).py(px(8.)).border_t_1().border_color(Theme::line())
            .child(ui::icon(if next { "message-square" } else { "mic" }, 14., Theme::text_tertiary()))
            .child(div().flex_1().min_w_0().child(ui::field(&rt.say, window, cx)))
            .child(ui::icon_action("rt-say", "send", Theme::accent(), if next { t("开始下一轮") } else { t("说给下一轮") }).on_click(self.on(Cmd::Roundtable(Do::Say), cx))))
    }

    fn roundtable_rows(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return vec![] };
        let run = &rt.run;
        let mut rows: Vec<AnyElement> = vec![];
        if !rt.error.is_empty() {
            rows.push(ui::error_line(&rt.error).into_any_element());
            return rows;
        }
        if !rt.held.waiting.is_empty() {
            rows.push(div().flex().items_center().gap(px(10.))
                .child(ui::error_line(&format!("{}{} {}", crate::i18n::reasons(&rt.held.why).trim_end_matches(['。', '.']), tf!("。", "."), t("过一会儿自动再试。"))).flex_1().min_w_0())
                .child(ui::secondary_button("rt-now", t("现在再试")).on_click(self.on(Cmd::Roundtable(Do::Go), cx))).into_any_element());
        }
        // What failed, with the way to try again.
        let failed = run.failed();
        if !failed.is_empty() && !rt.busy() {
            let why = failed.iter().map(|step| crate::i18n::reasons(&step.error)).next().unwrap_or_default();
            rows.push(div().flex().items_center().gap(px(10.))
                .child(ui::error_line(&tn!("{n} 步没有做成：{}", "{n} did not come: {}", failed.len(), "step", why)).flex_1().min_w_0())
                .child(ui::secondary_button("rt-again", t("再试一次")).on_click(self.on(Cmd::Roundtable(Do::Go), cx))).into_any_element());
        }
        if let Some(id) = rt.spotted() {
            self.roundtable_spot(&mut rows, id, window, cx);
            rows.push(div().h(px(16.)).into_any_element());
            return rows;
        }
        match rt.showing() {
            Shown::Overview => self.roundtable_overview(&mut rows, window, cx),
            Shown::Transcript => self.roundtable_transcript(&mut rows, cx),
            Shown::Report => self.roundtable_report(&mut rows, cx),
        }
        rows.push(div().h(px(16.)).into_any_element());
        rows
    }

    /// What is under way, in a line with a spinner.
    fn roundtable_doing(&self, rows: &mut Vec<AnyElement>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let mut doing: Vec<(&usize, &String)> = rt.doing.iter().collect();
        doing.sort();
        for (at, words) in doing {
            rows.push(div().flex().items_center().gap(px(8.)).text_size(text_px(12.5)).text_color(Theme::text_secondary()).child(ui::spinner(("rt-doing", *at), 12., Theme::accent())).child(words.clone()).into_any_element());
        }
    }

    fn roundtable_overview(&self, rows: &mut Vec<AnyElement>, window: &Window, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        let body = |d: Div| d.text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text());
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        rows.push(div().flex().items_start().gap(px(8.)).child(div().flex_none().pt(px(3.)).child(ui::icon("message-square", 13., Theme::text_tertiary()))).child(body(self.selectable("rt-question", run.plan.question.clone(), cx)).flex_1().min_w_0().font_weight(FontWeight::MEDIUM)).into_any_element());
        if run.guests.is_empty() {
            if rt.stopped && rt.out == 0 && run.failed().is_empty() { rows.push(quiet(t("还没有开始。点上方的继续。").into()).into_any_element()) }
            self.roundtable_doing(rows);
            return;
        }
        match run.awaiting() {
            // Before the table opens: who was asked, and what can be changed.
            Some(Wait::Cast) => {
                let coming = run.steps.iter().any(|step| step.kind == Kind::Guest && matches!(step.state, State::Waiting | State::Working));
                rows.push(div().flex().flex_col().gap(px(10.)).mt(px(6.)).p(px(14.)).rounded(px(10.)).bg(Theme::accent_soft())
                    .child(div().text_size(text_px(13.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("请到了 {} 位嘉宾", "{} guests have come", run.seated().count())))
                    .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(t("开场前看看请的人合不合适。你在设置 › AI 里配了几家服务，嘉宾就分别用各家的模型，更容易聊出真分歧；可以请走一位、给某一位换个模型，或者再请一位。嘉宾是观点的化身，不是真实人物。")))
                    .child(div().flex().flex_wrap().items_center().gap(px(10.))
                        .child(crate::draft::switch("rt-pace", vec![(t("每轮停下"), Cmd::Roundtable(Do::Pace(Pace::Pause))), (t("自动推进"), Cmd::Roundtable(Do::Pace(Pace::Auto)))], usize::from(run.plan.pace == Pace::Auto), self, cx))
                        .child(div().flex_1())
                        .child(ui::secondary_button("rt-own", t("再请一位")).on_click(self.on(Cmd::Roundtable(Do::Own(true)), cx)))
                        .child(if coming { ui::secondary_button("rt-confirm-wait", t("等新嘉宾入座…")).opacity(0.6) } else { ui::primary_button("rt-confirm", t("开始第一轮")).on_click(self.on(Cmd::Roundtable(Do::Confirm), cx)) }))
                    .into_any_element());
                self.roundtable_doing(rows);
                rows.push(ui::caption(t("嘉宾档案")).pt(px(10.)).into_any_element());
                for (n, guest) in run.guests.iter().enumerate() { rows.push(self.roundtable_guest_card(n, guest, true, window, cx)) }
                return;
            }
            // Between two rounds: what the next asks, or the report.
            Some(Wait::Next) => {
                let suggested = run.rounds.last().and_then(|round| round.digest.as_ref()).map_or(vec![], |digest| digest.next.clone());
                rows.push(div().flex().flex_col().gap(px(8.)).mt(px(6.)).p(px(14.)).rounded(px(10.)).bg(Theme::accent_soft())
                    .child(div().text_size(text_px(13.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("第 {} 轮结束。下一轮问什么？", "Round {} is over. What should the next one ask?", run.rounds.len())))
                    .child(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t("点一个主持人的建议，或在下面的框里自己写；也可以收官，让主持人写报告。")))
                    .children(suggested.into_iter().enumerate().map(|(n, topic)| {
                        div().id(("rt-next", n)).flex().items_start().gap(px(8.)).px(px(10.)).py(px(7.)).rounded(px(7.)).bg(Theme::bg_body()).border_1().border_color(Theme::line()).cursor_pointer().hover(|s| s.border_color(Theme::accent()))
                            .child(div().flex_none().pt(px(2.)).child(ui::icon("chevron-right", 12., Theme::accent())))
                            .child(div().flex_1().min_w_0().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text()).child(topic.clone()))
                            .on_click(self.on(Cmd::Roundtable(Do::Next(Some(topic))), cx))
                    }))
                    .child(div().flex().flex_wrap().items_center().gap(px(10.)).pt(px(4.))
                        .child(crate::draft::switch("rt-pace", vec![(t("每轮停下"), Cmd::Roundtable(Do::Pace(Pace::Pause))), (t("自动推进"), Cmd::Roundtable(Do::Pace(Pace::Auto)))], usize::from(run.plan.pace == Pace::Auto), self, cx))
                        .child(div().flex_1())
                        .child(ui::secondary_button("rt-conclude", t("收官，写报告")).on_click(self.on(Cmd::Roundtable(Do::Conclude), cx))))
                    .into_any_element());
            }
            None => self.roundtable_doing(rows),
        }
        // The host's summing up of the last round that has one.
        if let Some(round) = run.rounds.iter().rev().find(|round| round.digest.is_some()) {
            let digest = round.digest.as_ref().unwrap();
            let name = |id: usize| run.guest(id).map_or_else(|| "？".to_string(), |guest| guest.name.clone());
            rows.push(ui::caption(tf!("第 {} 轮小结", "Round {} summed up", round.n)).pt(px(10.)).into_any_element());
            rows.push(body(self.selectable(format!("rt-summary-{}", round.n), digest.summary.clone(), cx)).into_any_element());
            let list = |icon: &'static str, colour: Hsla, items: &[String], key: &str, this: &Self, cx: &mut Context<Self>| -> Vec<AnyElement> {
                items.iter().enumerate().map(|(n, item)| div().flex().items_start().gap(px(8.)).child(div().flex_none().pt(px(4.)).child(ui::icon(icon, 12., colour))).child(body(this.selectable(format!("rt-{key}-{n}"), item.clone(), cx)).flex_1().min_w_0()).into_any_element()).collect()
            };
            if !digest.splits.is_empty() {
                rows.push(ui::caption(t("仍在争的焦点")).pt(px(8.)).into_any_element());
                for (n, split) in digest.splits.iter().enumerate() {
                    rows.push(div().flex().flex_col().gap(px(4.)).p(px(10.)).rounded(px(8.)).border_1().border_color(Theme::line())
                        .child(body(self.selectable(format!("rt-split-{n}"), split.point.clone(), cx)).font_weight(FontWeight::MEDIUM))
                        .children(split.sides.iter().map(|side| {
                            let look = run.guests.iter().position(|guest| guest.id == side.guest).map_or(0, |at| at + 1);
                            div().flex().items_start().gap(px(6.)).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary())
                                .child(face(look, false))
                                .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(guest_colour(look)).child(name(side.guest)))
                                .child(div().flex_1().min_w_0().child(side.position.clone()))
                        }))
                        .into_any_element());
                }
            }
            if !digest.consensus.is_empty() {
                rows.push(ui::caption(t("已有共识")).pt(px(8.)).into_any_element());
                rows.extend(list("check", Theme::success(), &digest.consensus, "consensus", self, cx));
            }
            if !digest.open.is_empty() {
                rows.push(ui::caption(t("还没展开的问题")).pt(px(8.)).into_any_element());
                rows.extend(list("info", Theme::text_tertiary(), &digest.open, "open", self, cx));
            }
            self.roundtable_stances(rows);
        }
        let (verified, checked) = run.checked();
        if checked > 0 { rows.push(quiet(tf!("出处：核对了 {} 条引用，{} 条已核实（查到网页、DOI 或文献记录），其余标「待核实」", "Sources: {} citations checked, {} verified (a page, a DOI or a record was found); the rest are marked unverified", checked, verified)).pt(px(10.)).into_any_element()) }
        rows.push(ui::caption(t("嘉宾")).pt(px(10.)).into_any_element());
        for (n, guest) in run.guests.iter().enumerate().filter(|(_, guest)| !guest.gone && !guest.name.is_empty()) { rows.push(self.roundtable_guest_card(n, guest, false, window, cx)) }
        if !run.sources.is_empty() {
            rows.push(ui::caption(tf!("主持人查到的资料 {}", "What the host found {}", run.sources.len())).pt(px(10.)).into_any_element());
            for source in &run.sources {
                let place = [source.site.as_str(), source.year.as_str()].iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
                rows.push(div().flex().items_start().gap(px(8.)).text_size(text_px(12.)).line_height(text_px(18.))
                    .child(div().flex_none().w(px(30.)).text_color(Theme::text_tertiary()).child(format!("S{}", source.n)))
                    .child(div().flex_1().min_w_0().flex().flex_col()
                        .child(self.selectable(format!("rt-source-{}", source.n), source.title.clone(), cx).text_color(Theme::text()))
                        .child(div().text_color(Theme::text_tertiary()).child(SharedString::from([place, if source.doi.is_empty() { source.url.clone() } else { format!("doi:{}", source.doi) }].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")))))
                    .into_any_element());
            }
        }
    }

    /// Who held and who moved, round by round: a row a guest, a mark a round.
    fn roundtable_stances(&self, rows: &mut Vec<AnyElement>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        let summed: Vec<&roundtable::Round> = run.rounds.iter().filter(|round| round.digest.is_some()).collect();
        if summed.is_empty() { return }
        rows.push(ui::caption(t("立场变化")).pt(px(8.)).into_any_element());
        for (n, guest) in run.guests.iter().enumerate().filter(|(_, guest)| !guest.gone && !guest.name.is_empty()) {
            let marks = summed.iter().map(|round| {
                let moved = round.digest.as_ref().and_then(|digest| digest.moves.iter().find(|m| m.guest == guest.id));
                let (icon, colour, tip) = match moved {
                    Some(m) if !m.holds => ("refresh-cw", Theme::warning(), tf!("第 {} 轮调整了：{}", "Round {} moved: {}", round.n, m.note)),
                    Some(m) => ("check", Theme::success(), tf!("第 {} 轮坚持：{}", "Round {} held: {}", round.n, m.note)),
                    None => ("minus", Theme::text_tertiary(), tf!("第 {} 轮没有说", "Round {}: not said", round.n)),
                };
                div().id(SharedString::from(format!("rt-stance-{}-{}", guest.id, round.n))).flex().flex_none().items_center().justify_center().size(px(22.)).rounded(px(5.)).bg(Theme::bg_sunken()).tooltip(ui::tip(tip)).child(ui::icon(icon, 12., colour))
            });
            rows.push(div().flex().items_center().gap(px(8.)).child(face(n + 1, false)).child(div().w(px(110.)).flex_none().truncate().text_size(text_px(12.5)).text_color(guest_colour(n + 1)).child(guest.name.clone())).child(div().flex().gap(px(4.)).children(marks)).into_any_element());
        }
    }

    /// A guest's card: its face and name, who it speaks for and what it holds, the works it stands on, its model;
    /// before the table opens, the way to send it away.
    fn roundtable_guest_card(&self, n: usize, guest: &Guest, editable: bool, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return div().into_any_element() };
        let id = guest.id;
        if guest.name.is_empty() {
            let failed = rt.run.steps.iter().any(|step| step.kind == Kind::Guest && step.of == id && step.state == State::Failed);
            return div().flex().items_center().gap(px(8.)).p(px(10.)).rounded(px(8.)).border_1().border_color(Theme::line()).text_size(text_px(12.5)).text_color(Theme::text_secondary())
                .child(if failed { ui::icon("triangle-alert", 12., Theme::warning()).into_any_element() } else { ui::spinner(("rt-coming", id), 12., Theme::accent()).into_any_element() })
                .child(if failed { tf!("没请到「{}」", "Could not ask “{}”", guest.role) } else { tf!("正在请「{}」…", "Asking “{}”…", guest.role) })
                .into_any_element();
        }
        let model = self.guest_model_title(guest);
        let model_chip = div().id(("rt-model", id)).flex().flex_none().items_center().gap(px(3.)).h(text_px(22.)).px(px(7.)).rounded(px(5.)).bg(Theme::bg_sunken()).text_size(text_px(11.5)).text_color(Theme::text_secondary()).cursor_pointer().hover(|s| s.bg(Theme::hover()))
            .tooltip(ui::tip(t("这位嘉宾用哪个模型发言：不同模型知识面和习惯不同，更容易聊出真分歧")))
            .child(ui::icon("sparkle", 11., Theme::text_tertiary())).child(div().max_w(px(160.)).truncate().child(model)).child(ui::icon("chevron-down", 10., Theme::text_tertiary()))
            .on_click(self.on_menu(crate::menus::MenuKind::GuestModel(id), cx));
        let away = editable.then(|| if guest.gone {
            ui::ghost_button(("rt-back", id), Some("undo-2"), Some(t("请回来").into())).h(text_px(22.)).text_size(text_px(11.5)).on_click(self.on(Cmd::Roundtable(Do::Away(id, false)), cx)).into_any_element()
        } else {
            ui::icon_action(SharedString::from(format!("rt-away-{id}")), "x", Theme::text_tertiary(), t("请走这位嘉宾")).on_click(self.on(Cmd::Roundtable(Do::Away(id, true)), cx)).into_any_element()
        });
        let works: Vec<Div> = guest.works.iter().enumerate().map(|(w, work)| {
            div().flex().items_start().gap(px(6.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())
                .child(checked_chip(work.checked))
                .child(self.selectable(format!("rt-work-{id}-{w}"), roundtable::cite_words(work, &rt.run.sources), cx).flex_1().min_w_0())
        }).collect();
        let stance = self.selectable(format!("rt-stance-text-{id}"), guest.stance.clone(), cx);
        div().flex().flex_col().gap(px(6.)).p(px(12.)).rounded(px(10.)).border_1().border_color(Theme::line()).when(guest.gone, |d| d.opacity(0.55))
            .child(div().flex().items_center().gap(px(8.))
                .child(face(n + 1, guest.gone))
                .child(div().flex_1().min_w_0().flex().flex_col()
                    .child(div().truncate().text_size(text_px(13.5)).font_weight(FontWeight::MEDIUM).text_color(if guest.gone { Theme::text_tertiary() } else { guest_colour(n + 1) }).when(guest.gone, |d| d.line_through()).child(guest.name.clone()))
                    .child(div().text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(guest.role.clone())))
                .when(!guest.gone, |d| d.child(model_chip))
                .children(away))
            .when(!guest.gone, |d| d
                .child(div().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text()).child(stance))
                .when(!guest.intro.is_empty(), |d| d.child(div().text_size(text_px(12.)).line_height(text_px(18.)).italic().text_color(Theme::text_secondary()).child(format!("“{}”", guest.intro))))
                .children(works))
            .into_any_element()
    }

    /// The model a guest speaks with, by its title: its own, or the conversation's.
    pub(crate) fn guest_model_title(&self, guest: &Guest) -> String {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        match self.settings.profiles().into_iter().find(|profile| !guest.model.is_empty() && profile.id == guest.model) {
            Some(own) => own.title(),
            None => tf!("跟对话一样（{}）", "As the conversation ({})", chat.title()),
        }
    }

    fn roundtable_transcript(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        if run.rounds.is_empty() {
            rows.push(div().text_size(text_px(12.5)).text_color(Theme::text_tertiary()).py(px(12.)).child(t("还没有人发言。嘉宾到齐、你点「开始第一轮」以后，完整发言记在这里。")).into_any_element());
            return;
        }
        // Who to read: all, or one guest.
        let chip = |key: String, words: String, chosen: bool, cmd: Do, colour: Hsla, this: &Self, cx: &mut Context<Self>| {
            div().id(SharedString::from(key)).flex().flex_none().items_center().h(text_px(24.)).px(px(8.)).rounded(px(6.)).border_1().border_color(if chosen { colour } else { Theme::line() }).text_size(text_px(12.)).text_color(if chosen { colour } else { Theme::text_secondary() }).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .child(words).on_click(this.on(Cmd::Roundtable(cmd), cx))
        };
        let mut chips = vec![chip("rt-filter-all".into(), t("全部").into(), rt.filter.is_none(), Do::Filter(None), Theme::accent(), self, cx)];
        for (n, guest) in run.guests.iter().enumerate().filter(|(_, guest)| !guest.gone && !guest.name.is_empty()) { chips.push(chip(format!("rt-filter-{}", guest.id), guest.name.clone(), rt.filter == Some(guest.id), Do::Filter(Some(guest.id)), guest_colour(n + 1), self, cx)) }
        rows.push(div().flex().flex_wrap().gap(px(6.)).children(chips).into_any_element());
        for round in &run.rounds {
            rows.push(div().flex().items_baseline().gap(px(8.)).pt(px(14.)).pb(px(2.)).border_b_1().border_color(Theme::line())
                .child(div().flex_none().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(Theme::accent()).child(tf!("第 {} 轮", "Round {}", round.n)))
                .child(div().flex_1().min_w_0().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(round.topic.clone()))
                .into_any_element());
            for (w, words) in round.words.iter().enumerate() {
                rows.push(div().flex().items_start().gap(px(6.)).px(px(10.)).py(px(6.)).rounded(px(7.)).bg(Theme::accent_soft()).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::accent())
                    .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(t("你：")))
                    .child(self.selectable(format!("rt-words-{}-{w}", round.n), words.clone(), cx).flex_1().min_w_0())
                    .into_any_element());
            }
            for (n, guest) in run.guests.iter().enumerate().filter(|(_, guest)| !guest.gone && !guest.name.is_empty() && rt.filter.is_none_or(|only| only == guest.id)) {
                let step = run.steps.iter().enumerate().find(|(_, step)| step.kind == Kind::Speak && step.round == round.n && step.of == guest.id);
                let speech = round.speeches.iter().find(|speech| speech.guest == guest.id);
                let name_row = div().flex().items_center().gap(px(6.)).child(face(n + 1, false)).child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(guest_colour(n + 1)).child(guest.name.clone()));
                let Some(speech) = speech else {
                    match step.map(|(_, step)| step.state) {
                        Some(State::Working) => rows.push(name_row.child(ui::spinner(("rt-speaking", guest.id * 100 + round.n), 11., Theme::accent())).child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("正在发言…"))).pt(px(8.)).into_any_element()),
                        Some(State::Failed) => rows.push(div().flex().flex_col().gap(px(4.)).pt(px(8.)).child(name_row).child(ui::error_line(&crate::i18n::reasons(&step.map_or(String::new(), |(_, step)| step.error.clone())))).into_any_element()),
                        Some(State::Waiting) => rows.push(name_row.child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("等着发言"))).pt(px(8.)).into_any_element()),
                        _ => {}
                    }
                    continue;
                };
                rows.push(self.roundtable_speech(round.n, n + 1, guest, speech, true, cx).pt(px(10.)).into_any_element());
            }
            if let Some(digest) = &round.digest && rt.filter.is_none() {
                rows.push(div().flex().items_start().gap(px(8.)).mt(px(8.)).p(px(10.)).rounded(px(8.)).bg(Theme::bg_sunken())
                    .child(face(0, false))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                        .child(div().text_size(text_px(11.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::accent()).child(t("主持人小结")))
                        .child(self.selectable(format!("rt-digest-{}", round.n), digest.summary.clone(), cx).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text())))
                    .into_any_element());
            }
        }
    }

    /// A speech in full: whether it moved, the model it was said with, its words, whom it answered, what moved and
    /// what it cites; with the guest's face and name over it when `named`.
    fn roundtable_speech(&self, round: usize, look: usize, guest: &Guest, speech: &Speech, named: bool, cx: &mut Context<Self>) -> Div {
        let stance = (speech.stance == Stance::Shifts).then(|| ui::chip(t("调整了看法"), Theme::warning(), Theme::bg_sunken()).flex_none());
        let by = div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(if speech.stood_in { tf!("{}（指定的模型没有回应，换它代答）", "{} (stood in for the model chosen, which did not answer)", speech.by) } else { speech.by.clone() });
        let head = div().flex().items_center().gap(px(6.))
            .when(named, |d| d.child(face(look, false)).child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(guest_colour(look)).child(guest.name.clone())))
            .children(stance).child(div().flex_1()).child(by);
        let mut card = div().flex().flex_col().gap(px(6.))
            .child(head)
            .child(crate::markdown::render(&format!("rt-speech-{round}-{}", guest.id), &speech.text, None, None).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text()));
        for (r, reply) in speech.replies.iter().enumerate() {
            card = card.child(div().flex().items_start().gap(px(6.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())
                .child(div().flex_none().pt(px(3.)).child(ui::icon("arrow-left-right", 11., Theme::text_tertiary())))
                .child(self.selectable(format!("rt-reply-{round}-{}-{r}", guest.id), tf!("回应「{}」：{}", "To “{}”: {}", reply.to, reply.point), cx).flex_1().min_w_0()));
        }
        if speech.stance == Stance::Shifts && !speech.shift.is_empty() { card = card.child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::warning()).child(tf!("改了什么：{}", "What moved: {}", speech.shift))) }
        for (c, cite) in speech.cites.iter().enumerate() { card = card.child(self.roundtable_cite(format!("rt-cite-{round}-{}-{c}", guest.id), cite, cx)) }
        card
    }

    /// A guest chosen on the stage, in the record's place: who it is, and what it said in a round (the last it spoke
    /// in, or the one chosen), what the host made of it, and the way to all it said.
    fn roundtable_spot(&self, rows: &mut Vec<AnyElement>, id: usize, window: &Window, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        let Some((n, guest)) = run.guests.iter().enumerate().find(|(_, guest)| guest.id == id) else { return };
        let look = n + 1;
        rows.push(div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(10.)).rounded(px(10.)).bg(Theme::accent_soft())
            .child(face(look, false))
            .child(div().flex_1().min_w_0().flex().flex_col()
                .child(div().truncate().text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(guest_colour(look)).child(guest.name.clone()))
                .child(div().text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_secondary()).child(guest.role.clone())))
            .child(ui::icon_action("rt-spot-close", "x", Theme::text_tertiary(), t("不看这位了")).on_click(self.on(Cmd::Roundtable(Do::Spot(None)), cx)))
            .into_any_element());
        // The rounds it has something in: a speech, or one being written or waited for.
        let rounds: Vec<&Round> = run.rounds.iter().filter(|round| round.speeches.iter().any(|speech| speech.guest == id) || run.step(Kind::Speak, round.n, id).is_some()).collect();
        let Some(latest) = rounds.last() else {
            // Not yet spoken: who it is, what it holds and stands on.
            rows.push(self.roundtable_guest_card(n, guest, false, window, cx));
            return;
        };
        let spoke = |round: &Round| round.speeches.iter().any(|speech| speech.guest == id);
        let chosen = rt.spot_round.filter(|chosen| rounds.iter().any(|round| round.n == *chosen))
            .or_else(|| rounds.iter().rev().find(|round| spoke(round)).map(|round| round.n))
            .unwrap_or(latest.n);
        if rounds.len() > 1 {
            rows.push(div().flex().flex_wrap().gap(px(6.)).children(rounds.iter().map(|round| {
                let on = round.n == chosen;
                div().id(("rt-spot-round", round.n)).flex().flex_none().items_center().h(text_px(24.)).px(px(8.)).rounded(px(6.)).border_1().border_color(if on { guest_colour(look) } else { Theme::line() }).text_size(text_px(12.)).text_color(if on { guest_colour(look) } else { Theme::text_secondary() }).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                    .child(tf!("第 {} 轮", "Round {}", round.n))
                    .on_click(self.on(Cmd::Roundtable(Do::SpotRound(round.n)), cx))
            })).into_any_element());
        }
        let Some(round) = rounds.iter().find(|round| round.n == chosen) else { return };
        rows.push(div().flex().items_baseline().gap(px(8.)).pt(px(6.)).pb(px(2.)).border_b_1().border_color(Theme::line())
            .child(div().flex_none().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(Theme::accent()).child(tf!("第 {} 轮", "Round {}", round.n)))
            .child(div().flex_1().min_w_0().text_size(text_px(12.5)).text_color(Theme::text_secondary()).child(round.topic.clone()))
            .into_any_element());
        match round.speeches.iter().find(|speech| speech.guest == id) {
            Some(speech) => rows.push(self.roundtable_speech(round.n, look, guest, speech, false, cx).pt(px(6.)).into_any_element()),
            None => {
                let step = run.step(Kind::Speak, round.n, id);
                let quiet = |words: String| div().flex().items_center().gap(px(8.)).pt(px(6.)).text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(words);
                rows.push(match step.map(|step| step.state) {
                    Some(State::Working) => quiet(t("正在发言…").into()).child(ui::spinner(("rt-spot-speaking", id), 11., Theme::accent())).into_any_element(),
                    Some(State::Failed) => ui::error_line(&crate::i18n::reasons(&step.map_or(String::new(), |step| step.error.clone()))).into_any_element(),
                    _ => quiet(t("等着发言").into()).into_any_element(),
                });
            }
        }
        // What the host made of it in summing the round up.
        if let Some(moved) = round.digest.as_ref().and_then(|digest| digest.moves.iter().find(|m| m.guest == id)) {
            let (icon, colour, words) = if moved.holds { ("check", Theme::success(), tf!("主持人看：坚持了。{}", "The host: it held. {}", moved.note)) } else { ("refresh-cw", Theme::warning(), tf!("主持人看：调整了。{}", "The host: it moved. {}", moved.note)) };
            rows.push(div().flex().items_start().gap(px(8.)).mt(px(6.)).p(px(10.)).rounded(px(8.)).bg(Theme::bg_sunken()).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())
                .child(div().flex_none().pt(px(3.)).child(ui::icon(icon, 12., colour)))
                .child(self.selectable(format!("rt-spot-move-{}-{id}", round.n), words, cx).flex_1().min_w_0())
                .into_any_element());
        }
        rows.push(div().flex().pt(px(8.)).child(ui::ghost_button("rt-spot-all", Some("chevron-right"), Some(t("在实录里看这位的全部发言").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::Roundtable(Do::Read(id)), cx))).into_any_element());
    }

    fn roundtable_cite(&self, key: String, cite: &Cite, cx: &mut Context<Self>) -> AnyElement {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return div().into_any_element() };
        let mut words = roundtable::cite_words(cite, &rt.run.sources);
        if let Some(n) = cite.source { words = format!("S{n} · {words}") }
        if !cite.record.is_empty() { words = tf!("{}（查到：{}）", "{} (found: {})", words, cite.record) }
        div().flex().items_start().gap(px(6.)).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_secondary())
            .child(checked_chip(cite.checked))
            .child(self.selectable(key, words, cx).flex_1().min_w_0())
            .into_any_element()
    }

    fn roundtable_report(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        let Some(report) = run.report.as_ref() else {
            self.roundtable_doing(rows);
            if rt.doing.is_empty() { rows.push(div().text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(t("这一轮讲完，主持人就写报告。")).into_any_element()) }
            return;
        };
        let writing = run.steps.iter().any(|step| step.kind == Kind::Report && matches!(step.state, State::Working | State::Waiting));
        let other = if report.aim == Aim::Insight { Aim::Action } else { Aim::Insight };
        rows.push(div().flex().flex_wrap().items_center().gap(px(8.))
            .child(ui::chip(t(report.aim.label()), Theme::accent(), Theme::accent_soft()).flex_none())
            .child(div().flex_1())
            .when(!writing, |d| d.child(ui::ghost_button("rt-rewrite", Some("refresh-cw"), Some(tf!("改写成{}", "Rewrite as {}", t(other.label())).into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::Roundtable(Do::Rewrite(other)), cx))))
            .child(ui::ghost_button("rt-report-hand", Some("quote"), Some(t("交给对话").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::Roundtable(Do::Hand), cx)))
            .into_any_element());
        if writing { self.roundtable_doing(rows) }
        rows.push(div().pt(px(6.)).text_size(text_px(20.)).line_height(text_px(28.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(run.title.clone()).into_any_element());
        // The byline: every guest, who it speaks for and the model it spoke with last.
        let by = |guest: &Guest| run.rounds.iter().rev().flat_map(|round| round.speeches.iter()).find(|speech| speech.guest == guest.id).map_or_else(|| self.guest_model_title(guest), |speech| speech.by.clone());
        let byline = run.byline(&by);
        rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(tf!("联合署名：{}", "By: {}", byline.join("、"))).into_any_element());
        rows.push(div().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(t("嘉宾是模型扮演的观点，不是真实人物；结论请对照出处再用。")).into_any_element());
        rows.push(crate::markdown::render("rt-report", &report.body, None, None).pt(px(6.)).text_size(text_px(13.5)).line_height(text_px(22.)).text_color(Theme::text()).into_any_element());
        let refs = run.references();
        if !refs.is_empty() {
            rows.push(ui::caption(t("参考文献")).pt(px(14.)).into_any_element());
            for (n, cite) in refs.iter().enumerate() {
                rows.push(div().flex().items_start().gap(px(8.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())
                    .child(div().flex_none().w(px(26.)).text_color(Theme::text_tertiary()).child(format!("[{}]", n + 1)))
                    .child(self.selectable(format!("rt-ref-{n}"), roundtable::cite_words(cite, &run.sources), cx).flex_1().min_w_0())
                    .into_any_element());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::doing_words;
    use wisp_core::roundtable::{Guest, Kind, Progress, Roundtable};

    #[test]
    fn what_is_being_done_is_said_in_a_few_words() {
        let run = Roundtable { guests: vec![Guest { id: 1, name: "先看数据派".into(), ..Default::default() }], ..Default::default() };
        assert_eq!(doing_words(&run, Kind::Speak, 1, &Progress::Asking), "「先看数据派」正在发言…");
        assert_eq!(doing_words(&run, Kind::Check, 0, &Progress::Checking(2, 5)), "核对出处 3 / 5");
    }
}
