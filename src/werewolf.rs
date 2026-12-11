//! 狼人杀 in the window: a game of `wisp_core::werewolf` as a column beside a conversation, with 圆桌's stage over it
//! (`stage.rs`). It has no entrance to be seen: `/狼人杀` or `/werewolf` typed in full (`ai::WEREWOLF`) opens it, on
//! the home page in a conversation made for it (`werewolf_begin`), in a conversation already open beside it
//! (`werewolf_open`). The column first asks how the game is played (`Setup`: how many players, 屠边 or 屠城, whether
//! the person takes a seat); dealing it spreads the seats over the person's model services as 圆桌 spreads its guests.
//!
//! The game runs as the engine says what it waits for (`Game::pending`): every decision of a seat a model plays is
//! asked in the background (`play::decide`), those that do not wait on each other at once, and written into the game
//! when it comes, if the game still waits for it (`werewolf_back`). A decision of the person's seat waits for the
//! person, at the column's foot (`werewolf_foot`): the seats it may pick, a field for what is said. The game is kept
//! after every decision (`Store::save_werewolf`), so it is there again when the conversation is opened; nothing is
//! asked then until the person says 继续.
//!
//! The record shows what the viewer may know: the person's seat's `view` while the person plays and the game is on,
//! everything otherwise (上帝视角), what each seat thought among it unless the person hides it. The speeches are said
//! on the stage one after another as they come (`Table::turns`), as 圆桌's are.

use crate::app::{Cmd, Talk, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::stage::{self, Doing, Figure, Host, Scene};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};
use wisp_core::ai;
use wisp_core::roundtable::Retort;
use wisp_core::settings::Task;
use wisp_core::werewolf::{self, play, Act, Answer, Ask, Event, Game, How, Played, Role, Rules, Seen, Stage, What, Win};

/// How wide the record is read at most.
const READ_W: f32 = 720.;
/// How long a speech's line on the stage is at most.
const GIST: usize = 26;

/// How a game is to be played, before it is dealt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub players: usize,
    pub win: Win,
    /// The person takes a seat (one drawn by lot) rather than watching.
    pub sit: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { players: 9, win: Win::Edge, sit: false }
    }
}

/// What the person can do with a game.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Players(usize),
    Win(Win),
    Sit(bool),
    /// Deal the game set up, or a new one as the last was set up.
    Deal,
    Again,
    /// The person's seat picks a seat, or none (to pass, abstain, hold the gun).
    Pick(Option<usize>),
    /// The person's seat, the witch, uses the antidote.
    Rescue,
    /// The person's seat says what the field holds: a speech, last words.
    Say,
    Stop,
    Go,
    /// The seats' thoughts in the record, or not.
    Thoughts(bool),
    /// The column beside the conversation, or closed so the conversation has the page.
    Beside(bool),
    /// The speeches waiting to be said on the stage, cut short.
    Skip,
}

/// A library's game as the window holds it.
pub(crate) struct Table {
    /// The game, once dealt; the setup it was dealt from, or is to be.
    pub played: Option<Played>,
    pub setup: Setup,
    /// The seats whose decision is being asked of their model.
    out: HashSet<usize>,
    pub stopped: bool,
    pub error: String,
    pub away: bool,
    thoughts: bool,
    say: Entity<TextInput>,
    scroll: ScrollHandle,
    /// How many events of the log the stage has had: speeches after it are said in turn, each with its length, the
    /// first since `floor`.
    said: usize,
    turns: VecDeque<(usize, Duration)>,
    floor: Option<Instant>,
    /// How many events the record had when last drawn: one more scrolls it to its foot.
    heard: usize,
    _heard: Vec<Subscription>,
}

impl Table {
    fn new(played: Option<Played>, cx: &mut Context<Workspace>) -> Table {
        let say = cx.new(|cx| TextInput::new(t("你要说的话"), cx));
        let heard = vec![cx.subscribe(&say, |this, _, event: &InputEvent, cx| if let InputEvent::Submit = event { this.run_werewolf(Do::Say, cx) })];
        // Read back, it waits for the person: opening a conversation asks nothing of a model.
        let stopped = played.as_ref().is_some_and(|played| !played.game.over());
        let said = played.as_ref().map_or(0, |played| played.game.log.len());
        let setup = played.as_ref().map_or_else(Setup::default, |played| Setup { players: played.game.seats.len(), win: played.game.rules.win, sit: played.person.is_some() });
        Table { played, setup, out: HashSet::new(), stopped, error: String::new(), away: false, thoughts: true, say, scroll: ScrollHandle::new(), said, turns: VecDeque::new(), floor: None, heard: said, _heard: heard }
    }

    /// The seat whose eyes the record is seen through: the person's while the game is on; none is everything.
    fn viewer(&self) -> Option<usize> {
        self.played.as_ref().filter(|played| !played.game.over()).and_then(|played| played.person)
    }

    /// The decision waiting for the person, if any.
    fn yours(&self) -> Option<Ask> {
        let played = self.played.as_ref()?;
        let person = played.person?;
        played.game.pending().into_iter().find(|ask| ask.seat == person)
    }

    pub fn busy(&self) -> bool {
        !self.out.is_empty() || (!self.stopped && self.error.is_empty() && self.played.as_ref().is_some_and(|played| !played.game.over() && self.yours().is_none()))
    }

    /// The speeches the stage is to say, as the time has them: a speech that came since is given a turn after those
    /// waiting; the one said ended gives the floor to the next.
    fn take_turns(&mut self, now: Instant) {
        let Some(played) = self.played.as_ref() else { return };
        let viewer = self.viewer();
        let animated = crate::theme::work_animation();
        for (at, event) in played.game.log.iter().enumerate().skip(self.said) {
            if !animated || !viewer.is_none_or(|seat| event.seen_by(seat)) { continue }
            if let Some(turn) = turn_of(at, event) { self.turns.push_back((at, stage::turn_length(&turn))) }
        }
        self.said = played.game.log.len();
        while let Some(&(_, length)) = self.turns.front() {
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

/// A speech of the log as the stage says it: its seat, its first words.
fn turn_of(at: usize, event: &Event) -> Option<stage::Turn> {
    let What::Said { seat, words, .. } = &event.what else { return None };
    let first = words.split(['。', '！', '？', '\n']).next().unwrap_or("").trim();
    let mut gist: String = first.chars().take(GIST).collect();
    if first.chars().count() > GIST { gist.push('…') }
    Some(stage::Turn { key: format!("ww-{at}").into(), speaker: *seat, to: None, retort: Retort::Answer, gist: gist.into(), shifts: false })
}

/// A role's name as the window shows it.
fn role_name(role: Role) -> &'static str {
    t(role.label())
}

fn seat_name(seat: usize) -> String {
    tf!("{} 号", "Seat {}", seat)
}

fn seats_words(seats: &[usize]) -> String {
    if seats.is_empty() { return t("无").into() }
    seats.iter().map(|&seat| seat_name(seat)).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" })
}

/// An event in words, as the viewer is told it: `you` when it is the viewer's own.
fn line(event: &Event, game: &Game, viewer: Option<usize>) -> String {
    let who = |seat: usize| if viewer == Some(seat) { t("你").to_string() } else { tf!("{} 号{}", "Seat {} ({})", seat, role_name(game.role(seat))) };
    let holder = |seen: &Seen| match seen { Seen::Seats(seats) if seats.len() == 1 => who(seats[0]), _ => String::new() };
    match &event.what {
        What::Dealt { role } => tf!("你的身份是{}。", "You are the {}.", role_name(*role)),
        What::Pack { wolves } => tf!("狼人是：{}。", "The wolves are {}.", seats_words(wolves)),
        What::Night => tf!("第 {} 夜，天黑请闭眼。", "Night {}: everyone closes their eyes.", event.day),
        What::Guarded { target } => match target { Some(target) => tf!("{}守护了 {} 号。", "{} guarded seat {}.", holder(&event.seen), target), None => tf!("{}今晚没有守护任何人。", "{} guarded nobody tonight.", holder(&event.seen)) },
        What::Bite { seat, target, words } => {
            let aim = target.map_or_else(|| t("空刀").to_string(), |target| tf!("想刀 {} 号", "wants seat {}", target));
            if words.trim().is_empty() { tf!("{}：{}。", "{}: {}.", who(*seat), aim) } else { tf!("{}：{}（{}）", "{}: {} ({})", who(*seat), words.trim(), aim) }
        }
        What::Bitten { target } => target.map_or_else(|| t("狼队今晚空刀。").to_string(), |target| tf!("狼队今晚刀了 {} 号。", "The pack bit seat {} tonight.", target)),
        What::Victim { target } => target.map_or_else(|| t("今晚没有人被刀。").to_string(), |target| tf!("今晚 {} 号被刀了。", "Seat {} was bitten tonight.", target)),
        What::Brewed { saved, poisoned } => match (saved, poisoned) {
            (Some(saved), _) => tf!("{}用解药救了 {} 号。", "{} saved seat {} with the antidote.", holder(&event.seen), saved),
            (_, Some(poisoned)) => tf!("{}用毒药毒了 {} 号。", "{} poisoned seat {}.", holder(&event.seen), poisoned),
            _ => tf!("{}今晚没有用药。", "{} used no potion tonight.", holder(&event.seen)),
        },
        What::Checked { target, wolf } => tf!("{}查验了 {} 号：{}。", "{} checked seat {}: {}.", holder(&event.seen), target, if *wolf { t("狼人") } else { t("好人") }),
        What::Dawn { dead } => if dead.is_empty() { t("天亮了，昨晚是平安夜。").into() } else { tf!("天亮了，昨晚 {} 死亡。", "Day breaks. {} died in the night.", seats_words(dead)) },
        What::Died { seat, role, cause } => tf!("{} 号（{}）{}。", "Seat {} ({}) {}.", seat, role_name(*role), t(cause.label())),
        What::Said { seat, words, .. } => tf!("{}：{}", "{}: {}", who(*seat), words.trim()),
        What::Votes { votes, pk } => {
            let votes = votes.iter().map(|(voter, target)| target.map_or_else(|| tf!("{} 弃票", "{} abstained", voter), |target| format!("{voter}→{target}"))).collect::<Vec<_>>();
            tf!("{}：{}", "{}: {}", if *pk { t("PK 投票") } else { t("投票") }, votes.join(if crate::i18n::is_english() { ", " } else { "，" }))
        }
        What::Tied { seats } => tf!("{} 平票，进入 PK。", "{} are tied: they speak again.", seats_words(seats)),
        What::Exiled { seat } => seat.map_or_else(|| t("没有人被放逐。").to_string(), |seat| tf!("{} 号被放逐。", "Seat {} is exiled.", seat)),
        What::Shot { by, target } => target.map_or_else(|| tf!("{} 号猎人没有开枪。", "The hunter, seat {}, held the gun.", by), |target| tf!("{} 号是猎人，开枪带走了 {} 号。", "Seat {} is the hunter and shot seat {}.", by, target)),
        What::Thought { words, .. } => words.trim().to_string(),
        What::Over { winner, .. } => winner.map_or_else(|| t("游戏结束，没有胜者。").to_string(), |winner| tf!("游戏结束，{}获胜。", "Game over: {} won.", t(winner.label()))),
    }
}

/// What the person's seat is asked, in words.
fn asked(ask: &Ask, game: &Game) -> String {
    match &ask.act {
        Act::Guard => t("今晚守护谁？").into(),
        Act::Bite => t("狼队今晚刀谁？可以先在框里对狼队友说一句。").into(),
        Act::Check => t("今晚查验谁？").into(),
        Act::Brew { victim, .. } => match victim {
            Some(victim) if *victim == ask.seat => t("今晚被刀的是你自己，女巫不能自救。要用毒药吗？").into(),
            Some(victim) => tf!("今晚 {} 号被刀了。用药吗？一晚只能用一瓶。", "Seat {} was bitten tonight. Use a potion? One a night.", victim),
            None => t("今晚用药吗？").into(),
        },
        Act::Shoot => t("你出局了。开枪带走一人吗？").into(),
        Act::Talk { pk: false } => tf!("第 {} 天，轮到你发言。", "Day {}: your turn to speak.", game.day),
        Act::Talk { pk: true } => t("你在平票的人里，再说一次：让大家别投你。").into(),
        Act::Words => t("你出局了，留下遗言。").into(),
        Act::Vote { pk } => if *pk { t("PK 投票：在平票的人里投一个。").into() } else { t("投票放逐谁？").into() },
    }
}

/// What picking nobody is called for an act.
fn pass_words(act: &Act) -> &'static str {
    match act {
        Act::Guard => t("不守"),
        Act::Bite => t("空刀"),
        Act::Brew { .. } => t("都不用"),
        Act::Shoot => t("不开枪"),
        Act::Vote { .. } => t("弃票"),
        _ => t("跳过"),
    }
}

impl Workspace {
    /// Whether the game's column stands beside the conversation.
    pub(crate) fn werewolf_on_show(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.werewolf.as_ref().is_some_and(|table| !table.away))
    }

    /// The game a conversation just opened was last left with.
    pub(crate) fn werewolf_take_up(&mut self, cx: &mut Context<Self>) {
        let Some(played) = self.lib.as_ref().filter(|lib| lib.werewolf.is_none()).and_then(|lib| lib.store.werewolves().ok()).and_then(|games| games.into_iter().next()) else { return };
        let table = Table::new(Some(played), cx);
        if let Some(lib) = self.lib.as_mut() { lib.werewolf = Some(table) }
    }

    /// From the home page's box: a conversation is made for the game, and its column asks how it is played.
    pub(crate) fn werewolf_begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let info = match wisp_core::libraries::create_draft(&self.root, t("狼人杀")) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = wisp_core::libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        self.werewolf_open(cx);
    }

    /// The column beside the conversation on show: the game it has, or a new one to set up.
    pub(crate) fn werewolf_open(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        match lib.werewolf.as_mut() {
            Some(table) => table.away = false,
            None => {
                let table = Table::new(None, cx);
                if let Some(lib) = self.lib.as_mut() { lib.werewolf = Some(table) }
            }
        }
        cx.notify();
    }

    /// The seats spread over the person's model services: the conversation's first, then the first model of each other
    /// service, over and over.
    fn werewolf_models(&self, players: usize) -> (Vec<String>, Vec<String>) {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        let mut picked = vec![(String::new(), chat.title())];
        let mut services = vec![chat.provider.clone()];
        for profile in self.settings.profiles().into_iter().filter(|profile| profile.missing().is_none()) {
            if services.contains(&profile.provider) { continue }
            services.push(profile.provider.clone());
            picked.push((profile.id.clone(), profile.title()));
        }
        (0..players).map(|seat| picked[seat % picked.len()].clone()).unzip()
    }

    fn werewolf_deal(&mut self, cx: &mut Context<Self>) {
        if let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("狼人杀需要一个模型服务（{}）。在设置 › AI 里配置后再开始。", "A game needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        let Some(setup) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()).map(|table| table.setup) else { return };
        let (models, titles) = self.werewolf_models(setup.players);
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64);
        let game = Game::new(Rules { win: setup.win, ..Rules::standard(setup.players) }, seed);
        let person = setup.sit.then(|| (seed.rotate_left(17) % game.seats.len() as u64) as usize + 1);
        let played = Played { id: format!("W-{seed:x}"), created_at: wisp_core::time::now_iso(), game, models, titles, person };
        let table = Table::new(Some(played), cx);
        let Some(lib) = self.lib.as_mut() else { return };
        lib.werewolf = Some(Table { stopped: false, said: 0, heard: 0, ..table });
        self.werewolf_pump(cx);
    }

    /// Ask every seat a model plays whose decision the game waits for and is not being asked already, and keep the game.
    fn werewolf_pump(&mut self, cx: &mut Context<Self>) {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        let profiles = self.settings.profiles();
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        let Some(table) = lib.werewolf.as_mut() else { return };
        let Some(played) = table.played.as_ref() else { return };
        if table.stopped || !table.error.is_empty() || played.game.over() { return self.werewolf_keep(cx) }
        let asks: Vec<Ask> = played.game.pending().into_iter().filter(|ask| Some(ask.seat) != played.person && !table.out.contains(&ask.seat)).collect();
        for ask in asks {
            table.out.insert(ask.seat);
            let model = played.models.get(ask.seat - 1).cloned().unwrap_or_default();
            let profile = profiles.iter().find(|profile| !model.is_empty() && profile.id == model && profile.missing().is_none()).cloned().unwrap_or_else(|| chat.clone());
            let (game, id) = (played.game.clone(), played.id.clone());
            let held = ask.clone();
            let work = cx.background_executor().spawn(async move {
                let model = |system: &str, turns: &[&str]| ai::talk_request(&profile, system, turns).and_then(|request| wisp_net::complete(request, profile.protocol));
                play::decide(&game, &held, &model)
            });
            let at = library.clone();
            cx.spawn(async move |this, cx| {
                let decided = work.await;
                let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.werewolf_back(&id, ask, decided, cx)));
            }).detach();
        }
        self.werewolf_keep(cx);
    }

    /// A seat's decision came: it goes into the game if the game still waits for it, and the next are asked.
    fn werewolf_back(&mut self, id: &str, ask: Ask, decided: Result<play::Decided, String>, cx: &mut Context<Self>) {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) else { return };
        let Some(played) = table.played.as_mut().filter(|played| played.id == id) else { return };
        table.out.remove(&ask.seat);
        match decided {
            Ok(decided) if played.game.pending().contains(&ask) => if let Err(err) = played.game.answer(ask.seat, decided.answer) { table.error = err },
            Ok(_) => {}
            // A model that did not answer stops the game: 继续 asks it again.
            Err(err) => {
                table.error = tf!("{} 号的模型没有回答：{}", "Seat {}'s model did not answer: {}", ask.seat, err);
                table.stopped = true;
            }
        }
        self.werewolf_pump(cx);
    }

    /// Keep the game in the library as it stands.
    fn werewolf_keep(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(played) = lib.werewolf.as_ref().and_then(|table| table.played.as_ref()) else { return cx.notify() };
        if let Err(err) = lib.store.save_werewolf(played) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    /// The person's seat decides.
    fn werewolf_answer(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) else { return };
        let Some(ask) = table.yours() else { return };
        let Some(played) = table.played.as_mut() else { return };
        match played.game.answer(ask.seat, answer) {
            Ok(()) => {
                table.error.clear();
                table.say.update(cx, |input, cx| input.set_text("", cx));
                table.scroll.scroll_to_bottom();
            }
            Err(err) => table.error = err,
        }
        self.werewolf_pump(cx);
    }

    pub(crate) fn run_werewolf(&mut self, what: Do, cx: &mut Context<Self>) {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) else { return };
        match what {
            Do::Players(players) => table.setup.players = players.clamp(werewolf::LEAST_PLAYERS, werewolf::MOST_PLAYERS),
            Do::Win(win) => table.setup.win = win,
            Do::Sit(sit) => table.setup.sit = sit,
            Do::Deal => return self.werewolf_deal(cx),
            Do::Again => {
                table.played = None;
                table.out.clear();
                table.error.clear();
            }
            Do::Pick(pick) => {
                let words = table.say.read(cx).text().trim().to_string();
                return self.werewolf_answer(Answer { pick, words, ..Answer::default() }, cx);
            }
            Do::Rescue => return self.werewolf_answer(Answer::rescue(), cx),
            Do::Say => {
                let words = table.say.read(cx).text().trim().to_string();
                if words.is_empty() || table.yours().is_none_or(|ask| !matches!(ask.act, Act::Talk { .. } | Act::Words)) { return }
                return self.werewolf_answer(Answer::say(&words), cx);
            }
            Do::Stop => table.stopped = true,
            Do::Go => {
                table.stopped = false;
                table.error.clear();
                return self.werewolf_pump(cx);
            }
            Do::Thoughts(on) => table.thoughts = on,
            Do::Beside(on) => table.away = !on,
            Do::Skip => (table.turns, table.floor) = (VecDeque::new(), None),
        }
        cx.notify();
    }

    /// The conversation's page with the game beside it.
    pub(crate) fn render_with_werewolf(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let column = self.render_werewolf(self.beside_width(width), window, cx);
        self.render_beside_conversation(width, column, window, cx)
    }

    /// What the stage shows of the game as it stands.
    fn werewolf_scene(&mut self, width: f32) -> Option<Scene> {
        let table = self.lib.as_mut()?.werewolf.as_mut()?;
        table.take_turns(Instant::now());
        let played = table.played.as_ref()?;
        let game = &played.game;
        let turn = table.turns.front().filter(|_| table.floor.is_some()).and_then(|(at, _)| turn_of(*at, &game.log[*at]));
        let queued: Vec<usize> = table.turns.iter().skip(1).filter_map(|(at, _)| match &game.log[*at].what { What::Said { seat, .. } => Some(*seat), _ => None }).collect();
        let pending: Vec<usize> = game.pending().iter().map(|ask| ask.seat).collect();
        let figures = (1..=game.seats.len()).map(|seat| {
            let doing = if !game.alive(seat) && !pending.contains(&seat) { Doing::Failed } else if pending.contains(&seat) && turn.is_none() { Doing::Speaking } else { Doing::Sitting };
            let name = if played.person == Some(seat) { tf!("{} 号（你）", "Seat {} (you)", seat) } else { seat_name(seat) };
            Figure { id: seat, name: name.into(), look: seat, doing, moved: false, intro: SharedString::default(), queued: queued.contains(&seat) }
        }).collect();
        let yours = table.yours().is_some();
        let host = if game.over() { Host::Glad } else if yours { Host::Waiting } else if matches!(game.stage, Stage::Night) { Host::Resting } else { Host::Writing };
        let host_line = if !table.error.is_empty() {
            t("出了点问题，看下面。").to_string()
        } else if let Some(winner) = game.winner() {
            tf!("{}获胜！", "Over: {} won!", t(winner.label()))
        } else if game.over() {
            t("游戏结束，没有胜者。").into()
        } else if table.stopped {
            t("先停一下，点继续接着玩。").into()
        } else if yours {
            t("轮到你了。").into()
        } else {
            match &game.stage {
                Stage::Night => tf!("第 {} 夜，天黑请闭眼…", "Night {}: eyes closed…", game.day),
                Stage::Talk { order, at, pk } => order.get(*at).map_or_else(String::new, |seat| if *pk { tf!("PK：{} 号发言", "Tie: seat {} speaks", seat) } else { tf!("{} 号发言", "Seat {} speaks", seat) }),
                Stage::Vote { pk, .. } => if *pk { t("PK 投票…").into() } else { t("大家投票…").into() },
                Stage::Due { .. } => t("出局的人留遗言…").into(),
                Stage::Over { .. } => String::new(),
            }
        };
        Some(Scene { id: played.id.clone(), width, seats: game.seats.len(), host, host_line: Some(host_line.into()), entering: game.seats.len(), figures, said: None, done: game.over(), turn, spot: None })
    }

    fn render_werewolf(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let scene = self.werewolf_scene(width);
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) else { return div() };
        let count = table.played.as_ref().map_or(0, |played| played.game.log.len());
        if count > table.heard { table.scroll.scroll_to_bottom() }
        table.heard = count;
        let Some(table) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()) else { return div() };
        let act = |id: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, Theme::text_secondary(), tip).on_click(this.on(Cmd::Werewolf(cmd), cx));
        let state = match table.played.as_ref() {
            None => t("还没发牌").to_string(),
            Some(played) if played.game.over() => played.game.winner().map_or_else(|| t("没有胜者").to_string(), |winner| tf!("{}获胜 · {} 天", "Won by {} · {} days", t(winner.label()), played.game.day)),
            Some(_) if !table.error.is_empty() => t("停下了").into(),
            Some(_) if table.yours().is_some() => t("等你决定").into(),
            Some(played) => tf!("{} 人 · 第 {} 天 · 活着 {} 人", "{} players · day {} · {} alive", played.game.seats.len(), played.game.day, played.game.living().len()),
        };
        let yours = table.yours().is_some();
        let over = table.played.as_ref().is_some_and(|played| played.game.over());
        let watching = table.viewer().is_none() && table.played.is_some();
        let busy = table.busy();
        let head = ui::column_head()
            .child(ui::icon("users", 15., Theme::text_secondary()))
            .child(div().flex_1().min_w_0().flex().flex_col().pl(px(4.))
                .child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("狼人杀")))
                .child(div().truncate().text_size(text_px(11.)).text_color(if yours { Theme::warning() } else { Theme::text_tertiary() }).child(state)))
            .when(table.played.is_some() && !over && busy && !table.stopped, |d| d.child(act("ww-stop", "pause", t("停下：正在问的问完，不再问下一个").into(), Do::Stop, self, cx)))
            .when(table.played.is_some() && !over && (table.stopped || !table.error.is_empty()), |d| d.child(act("ww-go", "play", t("继续").into(), Do::Go, self, cx)))
            .when(watching, |d| d.child(act("ww-thoughts", if table.thoughts { "eye" } else { "eye-off" }, if table.thoughts { t("藏起每个人的心声").into() } else { t("显示每个人的心声").into() }, Do::Thoughts(!table.thoughts), self, cx)))
            .when(over, |d| d.child(act("ww-again", "refresh-cw", t("再来一局").into(), Do::Again, self, cx)))
            .child(act("ww-close", "x", t("收起牌桌，只留对话").into(), Do::Beside(false), self, cx));
        let skip = (table.turns.len() > 1).then(|| t("跳过发言"));
        let stage = scene.map(|scene| div().id("ww-stage").relative().flex_none().w(px(width)).h(px(stage::STAGE_H)).border_b_1().border_color(Theme::line()).bg(Theme::bg_body())
            .child(stage::stage(scene))
            .children(skip.map(|words| div().absolute().top(px(8.)).right(px(10.)).child(ui::ghost_button("ww-skip", Some("chevron-right"), Some(words.into())).h(text_px(22.)).text_size(text_px(11.)).on_click(self.on(Cmd::Werewolf(Do::Skip), cx))))));
        let read = (width - 40.).clamp(120., READ_W);
        let column = |inner: Div| div().flex().justify_center().child(inner.flex_none().w(px(read)));
        let rows = match table.played.as_ref() {
            None => vec![self.werewolf_setup(cx)],
            Some(played) => self.werewolf_rows(played, table),
        };
        let record = div().id("ww-record").size_full().overflow_y_scroll().track_scroll(&table.scroll).px(px(20.)).py(px(14.)).flex().flex_col().gap(px(8.))
            .children(rows.into_iter().map(|row| column(div().flex().flex_col().child(row))));
        let foot = self.werewolf_foot(read, window, cx);
        div().flex().flex_col().size_full().bg(Theme::bg_body())
            .child(head)
            .children(stage)
            .children(table.played.as_ref().map(|played| div().flex_none().px(px(20.)).py(px(8.)).border_b_1().border_color(Theme::line()).child(column(self.werewolf_seats(played, table)))))
            .child(div().flex_1().min_h_0().child(record))
            .children(foot)
    }

    /// Before the deal: how many play, how the wolves win, whether the person sits, and which models play.
    fn werewolf_setup(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(setup) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()).map(|table| table.setup) else { return div().into_any_element() };
        let choice = |id: SharedString, words: String, on: bool, cmd: Do, this: &Self, cx: &mut Context<Self>| {
            let button = if on { ui::primary_button(id, words) } else { ui::secondary_button(id, words) };
            button.h(text_px(26.)).text_size(text_px(12.)).on_click(this.on(Cmd::Werewolf(cmd), cx)).into_any_element()
        };
        let row = |label: &'static str, items: Vec<AnyElement>| div().flex().flex_wrap().items_center().gap(px(6.)).child(div().w(px(64.)).flex_none().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t(label))).children(items);
        let players = (werewolf::LEAST_PLAYERS..=werewolf::MOST_PLAYERS).map(|n| choice(format!("ww-players-{n}").into(), n.to_string(), setup.players == n, Do::Players(n), self, cx)).collect();
        let wins = vec![
            choice("ww-edge".into(), t("屠边").into(), setup.win == Win::Edge, Do::Win(Win::Edge), self, cx),
            choice("ww-city".into(), t("屠城").into(), setup.win == Win::City, Do::Win(Win::City), self, cx),
        ];
        let sits = vec![
            choice("ww-watch".into(), t("旁观").into(), !setup.sit, Do::Sit(false), self, cx),
            choice("ww-sit".into(), t("入座").into(), setup.sit, Do::Sit(true), self, cx),
        ];
        let roles = Rules::standard(setup.players).roles;
        let makeup = [Role::Wolf, Role::Seer, Role::Witch, Role::Hunter, Role::Guard, Role::Villager].iter().filter_map(|&role| {
            let count = roles.iter().filter(|had| **had == role).count();
            (count > 0).then(|| tf!("{} {}", "{1} ×{0}", count, role_name(role)))
        }).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
        let (_, titles) = self.werewolf_models(setup.players);
        let mut kinds: Vec<(String, usize)> = vec![];
        for title in titles {
            match kinds.iter_mut().find(|(had, _)| *had == title) {
                Some(kind) => kind.1 += 1,
                None => kinds.push((title, 1)),
            }
        }
        let models = kinds.iter().map(|(title, n)| format!("{title} ×{n}")).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
        let win_words = match setup.win {
            Win::Edge => t("屠边：狼人杀光所有村民，或杀光所有神职，就赢。"),
            Win::City => t("屠城：狼人要杀光所有好人才赢。"),
        };
        let sit_words = if setup.sit { t("入座：你随机拿到一个座位和身份，只看得见这个座位知道的事；轮到你时，在底部选人或发言。") } else { t("旁观：每个座位都由模型来玩，你看得见所有人的身份、夜里的动作和每个人的心声。") };
        div().flex().flex_col().gap(px(12.)).p(px(14.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken())
            .child(div().text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("开一局狼人杀")))
            .child(row("人数", players))
            .child(div().pl(px(70.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(makeup))
            .child(row("胜负", wins))
            .child(div().pl(px(70.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(win_words))
            .child(row("你", sits))
            .child(div().pl(px(70.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(sit_words))
            .child(div().flex().gap(px(6.)).child(div().w(px(64.)).flex_none().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t("模型"))).child(div().flex_1().min_w_0().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(models)))
            .child(div().pl(px(70.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("座位按你配置的模型服务轮流分配，每个服务用它的第一个模型。")))
            .child(div().flex().justify_end().child(ui::primary_button("ww-deal", t("发牌开始")).on_click(self.on(Cmd::Werewolf(Do::Deal), cx))))
            .into_any_element()
    }

    /// Who sits where: each seat's number, whether it is alive, its model, and its role where the viewer knows it.
    fn werewolf_seats(&self, played: &Played, table: &Table) -> Div {
        let game = &played.game;
        let viewer = table.viewer();
        let pack = game.pack();
        let known = |seat: usize| match viewer {
            None => true,
            Some(own) => own == seat || (game.role(own) == Role::Wolf && pack.contains(&seat)),
        };
        div().flex().flex_wrap().gap(px(6.)).children((1..=game.seats.len()).map(|seat| {
            let alive = game.alive(seat);
            let title = if played.person == Some(seat) { t("你").to_string() } else { played.titles.get(seat - 1).map_or_else(String::new, |title| title.rsplit('/').next().unwrap_or(title).to_string()) };
            let role = known(seat).then(|| role_name(game.role(seat)));
            let colour = if alive { Theme::text_secondary() } else { Theme::text_tertiary() };
            div().id(("ww-seat", seat)).flex().items_center().gap(px(4.)).px(px(6.)).py(px(2.)).rounded(px(6.)).border_1().border_color(Theme::line())
                .when(!alive, |d| d.opacity(0.55))
                .tooltip(ui::tip(played.titles.get(seat - 1).cloned().unwrap_or_default()))
                .child(crate::roundtable::face(seat, !alive))
                .child(div().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(colour).child(seat_name(seat)))
                .children(role.map(|role| div().text_size(text_px(11.)).text_color(if game.role(seat) == Role::Wolf { Theme::danger() } else { Theme::accent() }).child(role)))
                .child(div().max_w(px(110.)).truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(title))
        }))
    }

    /// The game's record as the viewer may see it: a heading at each night and day, speeches as cards, the rest a line.
    fn werewolf_rows(&self, played: &Played, table: &Table) -> Vec<AnyElement> {
        let game = &played.game;
        let viewer = table.viewer();
        let mut rows = vec![];
        for (at, event) in game.log.iter().enumerate() {
            if let Some(seat) = viewer && !event.seen_by(seat) { continue }
            let private = matches!(event.seen, Seen::Seats(_) | Seen::Nobody);
            match &event.what {
                What::Dealt { .. } | What::Pack { .. } if viewer.is_none() => continue,
                What::Thought { .. } if !table.thoughts => continue,
                What::Night | What::Dawn { .. } => {
                    let heading = match event.what { What::Night => tf!("第 {} 夜", "Night {}", event.day), _ => tf!("第 {} 天", "Day {}", event.day) };
                    rows.push(div().id(("ww-row", at)).flex().items_center().gap(px(8.)).pt(px(10.))
                        .child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(heading))
                        .child(div().flex_1().h(px(1.)).bg(Theme::line()))
                        .into_any_element());
                    if matches!(event.what, What::Dawn { .. }) { rows.push(div().text_size(text_px(13.)).text_color(Theme::text_secondary()).child(line(event, game, viewer)).into_any_element()) }
                }
                What::Said { seat, words, how } => {
                    let label = match how { How::Talk => t("发言"), How::Pk => t("PK 发言"), How::Words => t("遗言") };
                    let name = if viewer == Some(*seat) || played.person == Some(*seat) { tf!("{} 号（你）", "Seat {} (you)", seat) } else { seat_name(*seat) };
                    let role = viewer.is_none().then(|| role_name(game.role(*seat)));
                    rows.push(div().id(("ww-row", at)).flex().gap(px(8.)).p(px(10.)).rounded(px(8.)).bg(Theme::bg_sunken())
                        .child(crate::roundtable::face(*seat, false))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                            .child(div().flex().items_center().gap(px(6.))
                                .child(div().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(crate::roundtable::guest_colour(*seat)).child(name))
                                .children(role.map(|role| div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(role)))
                                .child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(label)))
                            .child(div().text_size(text_px(13.)).text_color(Theme::text()).child(words.trim().to_string())))
                        .into_any_element());
                }
                What::Thought { seat, .. } => {
                    let whose = if viewer == Some(*seat) { t("你心里想").to_string() } else { tf!("{} 号心里想", "Seat {} thinks", seat) };
                    rows.push(div().id(("ww-row", at)).flex().gap(px(6.)).pl(px(32.)).text_size(text_px(12.)).text_color(Theme::text_tertiary())
                        .child(div().flex_none().child(whose))
                        .child(div().flex_1().min_w_0().italic().child(line(event, game, viewer)))
                        .into_any_element());
                }
                What::Over { roles, .. } => {
                    let roles = roles.iter().enumerate().map(|(n, role)| tf!("{} 号{}", "{}: {}", n + 1, role_name(*role))).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "，" });
                    let winner = game.winner();
                    let won = played.person.and_then(|seat| winner.map(|winner| game.role(seat).side() == winner));
                    let verdict = match won { Some(true) => t("你赢了！").to_string(), Some(false) => t("你输了。").to_string(), None => String::new() };
                    rows.push(div().id(("ww-row", at)).flex().flex_col().gap(px(6.)).mt(px(10.)).p(px(12.)).rounded(px(8.)).border_1().border_color(Theme::accent())
                        .child(div().text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(format!("{} {verdict}", line(event, game, viewer))))
                        .child(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(roles))
                        .into_any_element());
                }
                _ => {
                    let important = matches!(event.what, What::Exiled { .. } | What::Shot { target: Some(_), .. } | What::Tied { .. });
                    rows.push(div().id(("ww-row", at)).flex().items_start().gap(px(6.)).text_size(text_px(12.))
                        .text_color(if important { Theme::text() } else if private { Theme::text_tertiary() } else { Theme::text_secondary() })
                        .when(private, |d| d.child(div().pt(px(2.)).child(ui::icon("lock", 11., Theme::text_tertiary()))))
                        .child(div().flex_1().min_w_0().child(line(event, game, viewer)))
                        .into_any_element());
                }
            }
        }
        if let Some(waiting) = self.werewolf_waiting(played, table) { rows.push(div().pt(px(4.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(waiting).into_any_element()) }
        if !table.error.is_empty() { rows.push(ui::error_line(&table.error).into_any_element()) }
        rows
    }

    /// Who is being waited for, in words, while the game goes on.
    fn werewolf_waiting(&self, played: &Played, table: &Table) -> Option<String> {
        if played.game.over() || table.yours().is_some() || table.out.is_empty() { return None }
        let mut seats: Vec<usize> = table.out.iter().copied().collect();
        seats.sort();
        Some(match (&played.game.stage, table.viewer()) {
            (Stage::Night, Some(_)) => t("夜里，其他人在行动…").into(),
            _ => tf!("在等 {} …", "Waiting for {}…", seats_words(&seats)),
        })
    }

    /// The person's decision, when the game waits for it: what is asked, the seats to pick, the field for words.
    fn werewolf_foot(&self, read: f32, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let table = self.lib.as_ref()?.werewolf.as_ref()?;
        let played = table.played.as_ref()?;
        let ask = table.yours()?;
        let speaks = matches!(ask.act, Act::Talk { .. } | Act::Words | Act::Bite);
        let prefix = match ask.act { Act::Brew { .. } => t("毒 "), Act::Shoot => t("带走 "), _ => "" };
        let mut buttons: Vec<AnyElement> = vec![];
        if let Act::Brew { victim: Some(victim), antidote: true, .. } = ask.act {
            buttons.push(ui::primary_button("ww-rescue", tf!("用解药救 {} 号", "Save seat {}", victim)).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(Cmd::Werewolf(Do::Rescue), cx)).into_any_element());
        }
        for &seat in &ask.options {
            buttons.push(ui::secondary_button(("ww-pick", seat), format!("{prefix}{}", seat_name(seat))).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(Cmd::Werewolf(Do::Pick(Some(seat))), cx)).into_any_element());
        }
        if ask.may_pass && !matches!(ask.act, Act::Talk { .. } | Act::Words) {
            buttons.push(ui::ghost_button("ww-pass", None, Some(t(pass_words(&ask.act)).into())).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(Cmd::Werewolf(Do::Pick(None)), cx)).into_any_element());
        }
        let field = speaks.then(|| div().flex().items_end().gap(px(6.))
            .child(div().flex_1().min_w_0().child(ui::field_up_to("ww-say", 120., &table.say, window, cx)))
            .when(!matches!(ask.act, Act::Bite), |d| d.child(ui::primary_button("ww-send", t("说出")).h(text_px(28.)).on_click(self.on(Cmd::Werewolf(Do::Say), cx)))));
        Some(div().flex_none().px(px(20.)).py(px(10.)).border_t_1().border_color(Theme::line()).bg(Theme::bg_sunken()).flex().justify_center()
            .child(div().flex_none().w(px(read)).flex().flex_col().gap(px(8.))
                .child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::warning()).child(asked(&ask, &played.game)))
                .when(!buttons.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).children(buttons)))
                .children(field)))
    }

    /// The field at the foot filled by a scripted step.
    #[cfg(debug_assertions)]
    pub(crate) fn werewolf_field(&mut self, words: &str, cx: &mut Context<Self>) {
        if let Some(table) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()) { table.say.update(cx, |input, cx| input.set_text(words, cx)) }
    }

    /// Whether a library's conversation can take `/狼人杀`: on show in a draft or on 助手's page.
    pub(crate) fn werewolf_here(&self, talk: Talk) -> bool {
        talk == Talk::Library && self.lib.as_ref().is_some_and(|lib| lib.info.draft || lib.page == crate::app::Page::Ask)
    }
}
