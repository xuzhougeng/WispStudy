//! 狼人杀 in the window: a game of `wisp_core::werewolf` as a column beside a conversation, with 圆桌's stage over it
//! (`stage.rs`). A hidden command opens it (`ai::WEREWOLF`, `/werewolf` or `/狼人杀` typed in full, never offered or listed), on
//! the home page in a conversation made for it (`werewolf_begin`), in a conversation already open beside it
//! (`werewolf_open`). The column first asks how the game is played (`Setup`: how many players, 屠边 or 屠城, whether
//! the person takes a seat); dealing it spreads the seats over the person's model services as 圆桌 spreads its guests.
//!
//! The game runs as the engine says what it waits for (`Game::pending`): every decision of a seat a model plays is
//! asked in the background (`play::decide`), those that do not wait on each other at once, and written into the game
//! when it comes, if the game still waits for it (`werewolf_back`). A seat whose service does not answer is asked
//! again; failing twice, a model of another of the person's services takes the seat for the rest of the game (`spare`). A decision of the person's seat waits for the
//! person, at the column's foot (`werewolf_foot`): the seats it may pick, a field for what is said. The game is kept
//! after every decision (`Store::save_werewolf`), so it is there again when the conversation is opened; nothing is
//! asked then until the person says 继续.
//!
//! The record shows what the viewer may know: the person's seat's `view` while the person plays and the game is on,
//! everything otherwise (上帝视角), what each seat thought among it unless the person hides it. The speeches are said
//! on the stage one after another as they come (`Table::turns`), as 圆桌's are. A player chosen on the stage or in
//! the strip of seats (`Table::spot`) stands in a light, and the record keeps to what concerns it (`concerns`).
//!
//! In more detail (this mode is hidden, so what a maintainer needs is kept here and not in `docs/dev/`):
//!
//! - `Table` is the game as the window holds it (`Library::werewolf`): the `Played` record, the seats being asked,
//!   stopped, the error. `werewolf_pump` asks every seat a model plays that the game waits for (`Game::pending`) and is
//!   not asked already, each in the background through `play::decide`; `werewolf_back` writes a decision into the game
//!   only while it still waits for that one, and pumps again. A seat whose service does not answer (a dropped
//!   connection, a service down) is asked again after `AGAIN`; failing twice, the model of another of the person's
//!   services takes the seat for the rest of the game (the first of `werewolf_round` with another provider):
//!   `Played::models` and `titles` are changed, so the strip shows it, and a notice says which seat changed to what.
//!   Only with no other service, or when that one fails too, the game stops with the reason; 继续 asks again. Every
//!   decision is kept (`Store::save_werewolf`); a conversation opened again has its last game (`werewolf_take_up`)
//!   waiting for 继续, so opening one asks nothing of a model.
//! - 入座 gives the person a seat by lot. The record and the seats' strip then show only that seat's `view` (its role,
//!   its pack if a wolf) until the game is over, and its decision waits at the column's foot (`werewolf_foot`): what is
//!   asked, a button for each seat it may pick, one to pass in the act's own word (空刀, 弃票, 不开枪), the antidote's, and
//!   the field for a speech, last words or a word to the pack. 旁观 shows everything (上帝视角), with each seat's thought in
//!   italics under its own line unless the eye in the head hides them.
//! - A speech is said on the stage as 圆桌's are (`Table::turns`, the first sentence as its line), one after another as
//!   they come; 跳过发言 cuts the queue. A seat out of the game is grey; seats being asked have the dots.
//! - A player clicked on the stage or in the strip of seats (`Do::Spot`; clicked again, or the bar's 看全部, to leave it)
//!   stands in the stage's light, and the record keeps to its history (`concerns`): what it said and thought, its words
//!   to the pack, its own vote out of each count, what it did at night, how it left, under a heading for each night and
//!   day with something in it. What the viewer may not see stays out as before, so a seated person reads another
//!   player's speeches and votes only.
//! - A speech is acted out by what it marked (`Stand`, `turn_of`): a wolf reported is shouted at the one reported (查杀！,
//!   the stage's `Turn::cry`), as is a role claimed that another seat claimed first (对跳！ at that seat, `rival`: only
//!   the first time this seat claims it, and only a role there is one of); a seat cleared (金水) or named (点名) is written
//!   over the line before its name (`Turn::tag`), unshouted. The strip of seats says what the speeches told of each
//!   (`claims`): the role it last claimed when that is news to the viewer, and the checks reported on it, by whom; a
//!   speech's card in the record has its marks beside its label (`marks`). The person's speech, last words included,
//!   has them read out of its words wherever it goes into the game (`werewolf_answer`, `play::stand_in`), so the
//!   person's 查杀 is shouted as a model's is.
//! - Scripted: `wwspot:<seat>` (0 for everyone); 局域网: `wwdo:host|unhost|leave`, `wwjoin:<address>;<code>` (a debug
//!   build's room takes the code of `WISP_STUDY_LAN_CODE`, as 掼蛋's does).
//! - The seats waiting have the dots on the stage only where the viewer may know of them (`Game::waits_for`): by day
//!   the speaker and the voters, at night nobody but the viewer's own seat and its pack biting, so a seated person no
//!   longer learns who the guard, the seer and the witch are from who is asked at night.
//!
//! 局域网 (`werewolf/lan.rs`, over `crate::lan_table`, `wisp_core::lan` and `wisp_net::lan`, as 掼蛋's): 开放给局域网
//! in the setup opens the game to Wisp Study on the other computers of the network, which join from their own setup
//! with the address and the room code and sit at 2, 3, … as they come; the person sits at 1 while the room is open,
//! and the seats nobody took are the models'. The game stays this window's: a guest's seat (`Played::models` `LAN`)
//! waits for the guest while it is there and is played by the conversation's model while it is away (`lan::GONE`
//! without a word from it), and a guest is sent only what its seat may see (`werewolf::lan::sight`: its own role and
//! its pack's, its own night, no vote before the count, no lot; everything once the game is over), with what it is
//! asked and whom the game waits for beside it. A guest's column holds that, never runs the game and keeps nothing in
//! its library; its decisions go to the host, whose rules take them or say why not, and what its speech marks (查杀,
//! 金水, 跳…) is read out of its words there. A guest whose app started again takes its seat back with the same code.
//! A guest's decision has the setup's time (限时: 1 to 3 minutes, 2 unless chosen, or none), counted on the host from
//! when the seat is first asked (`Table::deadlines`, looked at every second by `werewolf_clock`,
//! cleared while the game stands and begun again by 继续); when it is up the conversation's model
//! decides for the seat as for one away, and the guest's own decision is still taken if it comes first. The guest is
//! sent how long it has left (`Sight::left`) and counts it down at its foot, drawn every second while it runs.
//! Tried on one Mac with two windows of their own data folders; not between two computers, nor through a firewall's
//! prompt on Windows.
//! - Scripted: `werewolf`, `wwload:<game.json>[;seat=N][;from=E]` (a `werewolf_probe` record or a kept one; `from` has
//!   the stage say its speeches from event E on, to see a shout of a record), `wwdo:…`, `wwpick:…`, `wwsay:…`
//!   (`src/dev.rs`).
//!
//! Left out: on the network, a time limit for the host's own seat, watching as a guest, and finding a room without
//! typing its address; a game shared with
//! 圆桌's queue of steps (the two pumps stay apart until a third feature wants one), choosing each seat's model by
//! hand, and saying more than one sentence of a speech on the stage.

mod lan;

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
use wisp_core::werewolf::lan::LAN;
use wisp_core::werewolf::{self, play, Act, Answer, Ask, Event, Game, How, Played, Role, Rules, Seen, Stage, What, Win};

/// How wide the record is read at most.
const READ_W: f32 = 720.;
/// How long a seat whose service did not answer waits before it is asked again.
const AGAIN: Duration = Duration::from_secs(4);
/// How long a speech's line on the stage is at most.
const GIST: usize = 26;
/// How many seconds a guest has for a decision unless the setup says otherwise.
const LIMIT: u64 = 120;
/// The limits the setup offers, in seconds.
const LIMITS: [u64; 3] = [60, 120, 180];

/// How a game is to be played, before it is dealt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub players: usize,
    pub win: Win,
    /// The person takes a seat (one drawn by lot) rather than watching.
    pub sit: bool,
    /// How many seconds a guest has for a decision at a table open to the network, none for no limit.
    pub limit: Option<u64>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { players: 9, win: Win::Edge, sit: false, limit: Some(LIMIT) }
    }
}

/// What the person can do with a game.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Players(usize),
    Win(Win),
    Sit(bool),
    /// The record kept to one player, chosen again to show everyone.
    Spot(Option<usize>),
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
    /// The game opened to the other computers of the network, or closed to them.
    Host(bool),
    /// Sit at the game another computer opened, at the address and with the code typed.
    Join,
    /// Get up from the game of another computer.
    Leave,
    /// The room's address and code onto the clipboard.
    CopyRoom,
    /// How many seconds a guest has for a decision, none for no limit.
    Limit(Option<u64>),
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
    /// The player whose history the record shows.
    spot: Option<usize>,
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
    /// The room this window opened, or the seat it took at another computer's, and what it was told there.
    host: Option<lan::Hosting>,
    /// When each decision a guest is asked at this window's table is up, counted from when it was first asked:
    /// the model decides for the seat then.
    deadlines: Vec<(Ask, Instant)>,
    /// A clock is running: the column is drawn anew every second while a guest's time counts down, on either side.
    clock: bool,
    guest: Option<lan::Seated>,
    told: lan::Told,
    /// Where that game is and its code, as typed.
    pub(crate) address: Entity<TextInput>,
    pub(crate) code: Entity<TextInput>,
}

impl Table {
    fn new(played: Option<Played>, cx: &mut Context<Workspace>) -> Table {
        let say = cx.new(|cx| TextInput::new(t("你要说的话"), cx));
        let address = cx.new(|cx| TextInput::new(t("房主的地址，例如 192.168.1.5"), cx));
        let code = cx.new(|cx| TextInput::new(t("房间码"), cx));
        let heard = vec![
            cx.subscribe(&say, |this, _, event: &InputEvent, cx| if let InputEvent::Submit = event { this.run_werewolf(Do::Say, cx) }),
            cx.subscribe(&code, |this, _, event: &InputEvent, cx| if let InputEvent::Submit = event { this.run_werewolf(Do::Join, cx) }),
        ];
        // Read back, it waits for the person: opening a conversation asks nothing of a model.
        let stopped = played.as_ref().is_some_and(|played| !played.game.over());
        let said = played.as_ref().map_or(0, |played| played.game.log.len());
        let setup = played.as_ref().map_or_else(Setup::default, |played| Setup { players: played.game.seats.len(), win: played.game.rules.win, sit: played.person.is_some(), ..Setup::default() });
        Table { played, setup, out: HashSet::new(), stopped, error: String::new(), away: false, thoughts: true, spot: None, say, scroll: ScrollHandle::new(), said, turns: VecDeque::new(), floor: None, heard: said, _heard: heard, host: None, deadlines: Vec::new(), clock: false, guest: None, told: lan::Told::default(), address, code }
    }

    /// The stage says the speeches of the log from event `from` on again (a debug step's, `wwload`).
    #[cfg(debug_assertions)]
    pub(crate) fn replay_from(&mut self, from: usize) {
        self.said = from.min(self.played.as_ref().map_or(0, |played| played.game.log.len()));
        self.turns.clear();
        self.floor = None;
    }

    /// The seat whose eyes the record is seen through: the person's while the game is on; none is everything.
    fn viewer(&self) -> Option<usize> {
        self.played.as_ref().filter(|played| !played.game.over()).and_then(|played| played.person)
    }

    /// The decision waiting for the person, if any: at another computer's table, what the seat was told it is asked,
    /// while no decision is on its way.
    fn yours(&self) -> Option<Ask> {
        if let Some(seated) = self.guest.as_ref() { return self.told.ask.clone().filter(|_| !seated.sending && !seated.closed) }
        let played = self.played.as_ref()?;
        let person = played.person?;
        played.game.pending().into_iter().find(|ask| ask.seat == person)
    }

    /// The seats the game waits for that the viewer may know of (`Game::waits_for`): at another computer's table, as
    /// it was told.
    fn waiting(&self) -> Vec<usize> {
        if self.guest.is_some() { return self.told.waiting.clone() }
        self.played.as_ref().map(|played| played.game.waits_for(self.viewer())).unwrap_or_default()
    }

    pub fn busy(&self) -> bool {
        if self.guest.is_some() { return self.played.as_ref().is_some_and(|played| !played.game.over()) && self.yours().is_none() && !self.told.paused }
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
            if let Some(turn) = turn_of(&played.game, at) { self.turns.push_back((at, stage::turn_length(&turn))) }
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

/// A speech of the log as the stage says it: its seat, its first words, and whom it goes for and how, by what it
/// marked (`Stand`). A wolf reported is shouted (查杀！), and so is a role claimed that another claimed first (对跳！,
/// at that one); a seat cleared (金水) or named (点名) is written over the line, unshouted.
fn turn_of(game: &Game, at: usize) -> Option<stage::Turn> {
    let What::Said { seat, words, stand, .. } = &game.log[at].what else { return None };
    let first = words.split(['。', '！', '？', '\n']).next().unwrap_or("").trim();
    let mut gist: String = first.chars().take(GIST).collect();
    if first.chars().count() > GIST { gist.push('…') }
    let rival = rival(game, at, *seat, stand.claim);
    let (to, cry, tag) = match (stand.check, rival, stand.aim) {
        (Some(check), ..) if check.wolf => (Some(check.seat), Some("查杀！"), Some("查杀")),
        (_, Some(rival), _) => (Some(rival), Some("对跳！"), Some("对跳")),
        (Some(check), ..) => (Some(check.seat), None, Some("金水")),
        (.., Some(aim)) => (Some(aim), None, Some("点名")),
        _ => (None, None, None),
    };
    Some(stage::Turn { key: format!("ww-{at}").into(), speaker: *seat, to, retort: Retort::Answer, gist: gist.into(), shifts: false, cry, tag })
}

/// Whom a speech counter-claims: the first other seat that claimed the role before, when this seat claims it for the
/// first time. Only a role there is one of: villagers are many, and a wolf owning up is no claim.
fn rival(game: &Game, at: usize, seat: usize, claim: Option<Role>) -> Option<usize> {
    let role = claim.filter(|role| !matches!(role, Role::Villager | Role::Wolf))?;
    let claimed = |event: &Event| match &event.what { What::Said { seat, stand, .. } if stand.claim == Some(role) => Some(*seat), _ => None };
    let earlier = &game.log[..at];
    if earlier.iter().filter_map(claimed).any(|by| by == seat) { return None }
    earlier.iter().filter_map(claimed).find(|by| *by != seat)
}

/// What the table was told of each seat by the speeches: the role it claimed last, and the checks reported on it, by
/// whom and whether as a wolf. Read off the log where it is drawn: a game is a few hundred events.
fn claims(game: &Game) -> Vec<(Option<Role>, Vec<(usize, bool)>)> {
    let mut seats = vec![(None, Vec::new()); game.seats.len()];
    for event in &game.log {
        let What::Said { seat, stand, .. } = &event.what else { continue };
        if let Some(role) = stand.claim && let Some(own) = seats.get_mut(seat - 1) { own.0 = Some(role) }
        if let Some(check) = stand.check && let Some(other) = seats.get_mut(check.seat - 1) && !other.1.iter().any(|(by, _)| by == seat) { other.1.push((*seat, check.wolf)) }
    }
    seats
}

/// What a speech marked, for its card: 跳预言家 · 查杀 5 号 · 点名 2 号.
fn marks(stand: &wisp_core::werewolf::Stand) -> Vec<(String, Hsla)> {
    let mut marks = vec![];
    if let Some(role) = stand.claim { marks.push((tf!("跳{}", "Claims {}", role_name(role)), Theme::accent())) }
    if let Some(check) = stand.check { marks.push(if check.wolf { (tf!("查杀 {} 号", "Calls {} a wolf", check.seat), Theme::danger()) } else { (tf!("金水 {} 号", "Clears {}", check.seat), Theme::success()) }) }
    // The seat a check named is named once.
    if let Some(aim) = stand.aim.filter(|aim| stand.check.is_none_or(|check| check.seat != *aim)) { marks.push((tf!("点名 {} 号", "Names {}", aim), Theme::text_secondary())) }
    marks
}

/// Whether an event belongs to a player's history: what it said, thought and voted, what it did at night, how it left.
fn concerns(event: &Event, seat: usize) -> bool {
    match &event.what {
        What::Said { seat: by, .. } | What::Thought { seat: by, .. } | What::Bite { seat: by, .. } | What::Died { seat: by, .. } => *by == seat,
        What::Votes { votes, .. } => votes.iter().any(|(voter, _)| *voter == seat),
        What::Exiled { seat: out } => *out == Some(seat),
        What::Shot { by, target } => *by == seat || *target == Some(seat),
        What::Guarded { .. } | What::Checked { .. } | What::Brewed { .. } => event.seen == Seen::Seats(vec![seat]),
        What::Over { .. } => true,
        _ => false,
    }
}

/// A role's name as the window shows it.
fn role_name(role: Role) -> &'static str {
    t(role.label())
}

/// A time limit in words: whole minutes as minutes, anything else as seconds.
fn limit_words(seconds: u64) -> String {
    if seconds >= 60 && seconds.is_multiple_of(60) { tf!("{} 分钟", "{} min", seconds / 60) } else { tf!("{} 秒", "{} s", seconds) }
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
    /// The open game's stage says its speeches from event `from` on (`wwload`'s `from=`).
    #[cfg(debug_assertions)]
    pub(crate) fn werewolf_replay(&mut self, from: usize) {
        if let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) { table.replay_from(from) }
    }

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
        if let Some(guandan) = lib.guandan.as_mut() { guandan.away = true }
        match lib.werewolf.as_mut() {
            Some(table) => table.away = false,
            None => {
                let table = Table::new(None, cx);
                if let Some(lib) = self.lib.as_mut() { lib.werewolf = Some(table) }
            }
        }
        cx.notify();
    }

    /// The models the seats go round: the conversation's first, under the empty id, then the first model of each
    /// other service.
    fn werewolf_round(&self) -> Vec<(String, ai::Profile)> {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        let mut services = vec![chat.provider.clone()];
        let mut picked = vec![(String::new(), chat)];
        for profile in self.settings.profiles().into_iter().filter(|profile| profile.missing().is_none()) {
            if services.contains(&profile.provider) { continue }
            services.push(profile.provider.clone());
            picked.push((profile.id.clone(), profile));
        }
        picked
    }

    /// The seats spread over the person's model services, over and over: each seat's model and what it is called.
    fn werewolf_models(&self, players: usize) -> (Vec<String>, Vec<String>) {
        let picked = self.werewolf_round();
        (0..players).map(|seat| { let (id, profile) = &picked[seat % picked.len()]; (id.clone(), profile.title()) }).unzip()
    }

    fn werewolf_deal(&mut self, cx: &mut Context<Self>) {
        if let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("狼人杀需要一个模型服务（{}）。在设置 › AI 里配置后再开始。", "A game needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        let Some(setup) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()).map(|table| table.setup) else { return };
        let (models, titles) = self.werewolf_models(setup.players);
        // Neither the seed nor anything made of it goes to a guest at a table open to the network: the id is drawn apart.
        let seed = wisp_core::lan::seed();
        let game = Game::new(Rules { win: setup.win, ..Rules::standard(setup.players) }, seed);
        let guests = self.werewolf_guests();
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) else { return };
        if table.guest.is_some() { return }
        // At a table open to the network the person sits at 1 and the guests where they sat down.
        let person = if table.host.is_some() { Some(1) } else { setup.sit.then(|| (seed.rotate_left(17) % game.seats.len() as u64) as usize + 1) };
        let (mut models, mut titles) = (models, titles);
        for (seat, name) in guests.into_iter().filter(|(seat, _)| *seat <= game.seats.len()) {
            models[seat - 1] = LAN.into();
            titles[seat - 1] = name;
        }
        table.played = Some(Played { id: wisp_core::lan::game_id("W"), created_at: wisp_core::time::now_iso(), game, models, titles, person });
        table.out.clear();
        table.error.clear();
        table.deadlines.clear();
        table.stopped = false;
        table.spot = None;
        (table.said, table.heard, table.turns, table.floor) = (0, 0, VecDeque::new(), None);
        self.werewolf_pump(cx);
    }

    /// Ask every seat a model plays whose decision the game waits for and is not being asked already, and keep the game.
    fn werewolf_pump(&mut self, cx: &mut Context<Self>) {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        let profiles = self.settings.profiles();
        let round = self.werewolf_round();
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        let Some(table) = lib.werewolf.as_mut() else { return };
        // At another computer's table the game is run there.
        if table.guest.is_some() { return cx.notify() }
        // A game not going on has no guest's time running: it begins again when the game does.
        let Some(played) = table.played.as_ref().filter(|played| !table.stopped && table.error.is_empty() && !played.game.over()) else {
            table.deadlines.clear();
            return self.werewolf_keep(cx);
        };
        // A seat a guest has waits for the guest while it is there; the conversation's model has it while it is away.
        // Its decision has the setup's time: once that is up the model decides for it, as for one away.
        let now = Instant::now();
        let pending = played.game.pending();
        let there = |seat: usize| played.models.get(seat - 1).is_some_and(|model| model == LAN) && table.host.as_ref().is_some_and(|host| host.present(seat, now));
        table.deadlines.retain(|(ask, _)| pending.contains(ask));
        if let Some(limit) = table.setup.limit.filter(|_| table.host.is_some()) {
            for ask in pending.iter().filter(|ask| there(ask.seat)) {
                if !table.deadlines.iter().any(|(had, _)| had == ask) { table.deadlines.push((ask.clone(), now + Duration::from_secs(limit))) }
            }
        }
        let late = |seat: usize| table.deadlines.iter().any(|(ask, at)| ask.seat == seat && *at <= now);
        let asks: Vec<Ask> = pending.into_iter().filter(|ask| Some(ask.seat) != played.person && (!there(ask.seat) || late(ask.seat)) && !table.out.contains(&ask.seat)).collect();
        let counting = !table.deadlines.is_empty() && !table.clock;
        for ask in asks {
            table.out.insert(ask.seat);
            let model = played.models.get(ask.seat - 1).cloned().unwrap_or_default();
            let profile = profiles.iter().find(|profile| !model.is_empty() && profile.id == model && profile.missing().is_none()).cloned().unwrap_or_else(|| chat.clone());
            // Another service's model to take the seat if this one's service is down.
            let spare = round.iter().find(|(_, other)| other.provider != profile.provider).cloned();
            let (game, id) = (played.game.clone(), played.id.clone());
            let held = ask.clone();
            let work = cx.background_executor().spawn(async move {
                let ask_of = |profile: &ai::Profile| play::decide(&game, &held, &|system: &str, turns: &[&str]| ai::talk_request(profile, system, turns).and_then(|request| wisp_net::complete(request, profile.protocol)));
                if let Ok(decided) = ask_of(&profile) { return Ok((decided, None)) }
                std::thread::sleep(AGAIN);
                let err = match ask_of(&profile) {
                    Ok(decided) => return Ok((decided, None)),
                    Err(err) => err,
                };
                let Some((spare_id, spare)) = spare else { return Err(err) };
                ask_of(&spare).map(|decided| (decided, Some((spare_id, spare.title())))).map_err(|again| tf!("{}；换成 {} 也没有回答：{}", "{}; {} did not answer either: {}", err, spare.title(), again))
            });
            let at = library.clone();
            cx.spawn(async move |this, cx| {
                let decided = work.await;
                let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.werewolf_back(&id, ask, decided, cx)));
            }).detach();
        }
        if counting { self.werewolf_clock(cx) }
        self.werewolf_keep(cx);
    }

    /// A seat's decision came: it goes into the game if the game still waits for it, and the next are asked.
    fn werewolf_back(&mut self, id: &str, ask: Ask, decided: Result<(play::Decided, Option<(String, String)>), String>, cx: &mut Context<Self>) {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) else { return };
        let Some(played) = table.played.as_mut().filter(|played| played.id == id) else { return };
        table.out.remove(&ask.seat);
        let mut swapped = None;
        match decided {
            Ok((decided, swap)) => {
                // The seat's own model failed twice: the one that answered keeps the seat.
                if let Some((model, title)) = swap.filter(|_| played.models.get(ask.seat - 1).is_none_or(|model| model != LAN)) {
                    let was = played.titles.get(ask.seat - 1).cloned().unwrap_or_default();
                    if let Some(had) = played.models.get_mut(ask.seat - 1) { *had = model }
                    if let Some(had) = played.titles.get_mut(ask.seat - 1) { *had = title.clone() }
                    swapped = Some(tf!("{} 号的模型（{}）两次没有回答，换成 {} 接着玩。", "Seat {}'s model ({}) did not answer twice: {} plays on in its place.", ask.seat, was, title));
                }
                if played.game.pending().contains(&ask) && let Err(err) = played.game.answer(ask.seat, decided.answer) { table.error = err }
            }
            // A model that did not answer stops the game: 继续 asks it again.
            Err(err) => {
                table.error = tf!("{} 号的模型没有回答：{}", "Seat {}'s model did not answer: {}", ask.seat, err);
                table.stopped = true;
            }
        }
        if let Some(words) = swapped { self.say(words, cx) }
        self.werewolf_pump(cx);
    }

    /// Keep the game in the library as it stands.
    fn werewolf_keep(&mut self, cx: &mut Context<Self>) {
        self.werewolf_show_guests();
        let Some(lib) = self.lib.as_mut() else { return };
        // A game of another computer's is kept there.
        let Some(played) = lib.werewolf.as_ref().filter(|table| table.guest.is_none()).and_then(|table| table.played.as_ref()) else { return cx.notify() };
        if let Err(err) = lib.store.save_werewolf(played) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    /// The person's seat decides.
    fn werewolf_answer(&mut self, mut answer: Answer, cx: &mut Context<Self>) {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) else { return };
        let Some(ask) = table.yours() else { return };
        if table.guest.is_some() { return self.werewolf_send(answer, cx) }
        let Some(played) = table.played.as_mut() else { return };
        // A speech: what the person's words claim, report and go after, read out of them as a model marks its own.
        if matches!(ask.act, Act::Talk { .. } | Act::Words) { answer.stand = play::stand_in(&played.game, ask.seat, &answer.words) }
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
        let guest = table.guest.is_some();
        match what {
            Do::Players(_) | Do::Win(_) | Do::Sit(_) | Do::Limit(_) | Do::Deal | Do::Again | Do::Stop | Do::Go if guest => return,
            Do::Limit(limit) => table.setup.limit = limit,
            Do::Players(players) => return self.werewolf_players(players, cx),
            Do::Win(win) => table.setup.win = win,
            Do::Sit(sit) => table.setup.sit = sit,
            Do::Deal => return self.werewolf_deal(cx),
            Do::Again => {
                table.played = None;
                table.out.clear();
                table.error.clear();
                table.deadlines.clear();
                return self.werewolf_keep(cx);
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
            Do::Stop => {
                table.stopped = true;
                return self.werewolf_keep(cx);
            }
            Do::Go => {
                table.stopped = false;
                table.error.clear();
                // A guest's time begins again: it did not run while the game stood.
                table.deadlines.clear();
                return self.werewolf_pump(cx);
            }
            Do::Thoughts(on) => table.thoughts = on,
            Do::Spot(seat) => {
                table.spot = if table.spot == seat { None } else { seat };
                table.scroll.set_offset(point(px(0.), px(0.)));
            }
            Do::Beside(on) => table.away = !on,
            Do::Skip => (table.turns, table.floor) = (VecDeque::new(), None),
            Do::Host(on) => return self.werewolf_host(on, cx),
            Do::Join => return self.werewolf_join(cx),
            Do::Leave => return self.werewolf_leave(cx),
            Do::CopyRoom => {
                if let Some(words) = table.host.as_ref().map(|host| host.invitation(t("狼人杀"))) { cx.write_to_clipboard(ClipboardItem::new_string(words)) }
                return self.say(t("已复制地址和房间码").to_string(), cx);
            }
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
        let turn = table.turns.front().filter(|_| table.floor.is_some()).and_then(|(at, _)| turn_of(game, *at));
        let queued: Vec<usize> = table.turns.iter().skip(1).filter_map(|(at, _)| match &game.log[*at].what { What::Said { seat, .. } => Some(*seat), _ => None }).collect();
        // Only those the viewer may know the game waits for: at night, not who guards, checks or brews.
        let pending = table.waiting();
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
        Some(Scene { id: played.id.clone(), width, seats: game.seats.len(), host, host_line: Some(host_line.into()), entering: game.seats.len(), figures, said: None, done: game.over(), turn, spot: table.spot })
    }

    fn render_werewolf(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let scene = self.werewolf_scene(width);
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.werewolf.as_mut()) else { return div() };
        let count = table.played.as_ref().map_or(0, |played| played.game.log.len());
        if count > table.heard { table.scroll.scroll_to_bottom() }
        table.heard = count;
        let Some(table) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()) else { return div() };
        let act = |id: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, Theme::text_secondary(), tip).on_click(this.on(Cmd::Werewolf(cmd), cx));
        let state = match (table.played.as_ref(), table.guest.as_ref()) {
            (_, Some(seated)) if seated.closed => t("房主关掉了牌桌").to_string(),
            (_, Some(seated)) if !seated.trouble.is_empty() => t("连不上房主").to_string(),
            (None, Some(seated)) => tf!("{} 的牌桌 · 你坐 {} 号 · 等房主发牌", "{}’s table · you sit at {} · waiting for the deal", seated.host, seated.seat),
            (Some(played), Some(_)) if table.told.paused && !played.game.over() => t("房主停下了").into(),
            (played, _) => match played {
            None => t("还没发牌").to_string(),
            Some(played) if played.game.over() => played.game.winner().map_or_else(|| t("没有胜者").to_string(), |winner| tf!("{}获胜 · {} 天", "Won by {} · {} days", t(winner.label()), played.game.day)),
            Some(_) if !table.error.is_empty() => t("停下了").into(),
            Some(_) if table.yours().is_some() => t("等你决定").into(),
            Some(played) => tf!("{} 人 · 第 {} 天 · 活着 {} 人", "{} players · day {} · {} alive", played.game.seats.len(), played.game.day, played.game.living().len()),
            },
        };
        let yours = table.yours().is_some();
        let over = table.played.as_ref().is_some_and(|played| played.game.over());
        let watching = table.viewer().is_none() && table.played.is_some();
        let busy = table.busy();
        let guest = table.guest.is_some();
        let head = ui::column_head()
            .child(ui::icon("users", 15., Theme::text_secondary()))
            .child(div().flex_1().min_w_0().flex().flex_col().pl(px(4.))
                .child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("狼人杀")))
                .child(div().truncate().text_size(text_px(11.)).text_color(if yours { Theme::warning() } else { Theme::text_tertiary() }).child(state)))
            .when(table.host.is_some(), |d| d.child(div().id("ww-hosting").flex_none().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(Theme::accent_soft()).text_size(text_px(11.)).text_color(Theme::accent()).child(t("局域网")).tooltip(ui::tip(t("其他电脑上的 Wisp Study 可以加入这局").to_string()))))
            .when(!guest && table.played.is_some() && !over && busy && !table.stopped, |d| d.child(act("ww-stop", "pause", t("停下：正在问的问完，不再问下一个").into(), Do::Stop, self, cx)))
            .when(!guest && table.played.is_some() && !over && (table.stopped || !table.error.is_empty()), |d| d.child(act("ww-go", "play", t("继续").into(), Do::Go, self, cx)))
            .when(watching, |d| d.child(act("ww-thoughts", if table.thoughts { "eye" } else { "eye-off" }, if table.thoughts { t("藏起每个人的心声").into() } else { t("显示每个人的心声").into() }, Do::Thoughts(!table.thoughts), self, cx)))
            .when(over && !guest, |d| d.child(act("ww-again", "refresh-cw", t("再来一局").into(), Do::Again, self, cx)))
            .when(guest, |d| d.child(act("ww-leave", "arrow-left", t("离开这张牌桌").into(), Do::Leave, self, cx)))
            .child(act("ww-close", "x", t("收起牌桌，只留对话").into(), Do::Beside(false), self, cx));
        let skip = (table.turns.len() > 1).then(|| t("跳过发言"));
        let stage = scene.map(|scene| {
            let seats: Vec<AnyElement> = scene.figures.iter().zip(stage::seats(&scene)).map(|(figure, (id, x, w))| {
                div().id(("ww-figure", id)).absolute().left(px(x - w / 2.)).top(px(48.)).w(px(w)).h(px(100.)).cursor_pointer()
                    .tooltip(ui::tip(tf!("看{}的发言和投票", "Read what {} said and voted", figure.name)))
                    .on_click(self.on(Cmd::Werewolf(Do::Spot(Some(id))), cx))
                    .into_any_element()
            }).collect();
            div().id("ww-stage").relative().flex_none().w(px(width)).h(px(stage::STAGE_H)).border_b_1().border_color(Theme::line()).bg(Theme::bg_body())
            .child(stage::stage(scene))
            .children(seats)
            .children(skip.map(|words| div().absolute().top(px(8.)).right(px(10.)).child(ui::ghost_button("ww-skip", Some("chevron-right"), Some(words.into())).h(text_px(22.)).text_size(text_px(11.)).on_click(self.on(Cmd::Werewolf(Do::Skip), cx)))))
        });
        let read = (width - 40.).clamp(120., READ_W);
        let column = |inner: Div| div().flex().justify_center().child(inner.flex_none().w(px(read)));
        let rows = match (table.played.as_ref(), table.guest.as_ref()) {
            (None, Some(seated)) => vec![self.werewolf_lobby(seated, table, read)],
            (None, None) => vec![self.werewolf_setup(read, window, cx)],
            (Some(played), _) => self.werewolf_rows(played, table),
        };
        let record = div().id("ww-record").size_full().overflow_y_scroll().track_scroll(&table.scroll).px(px(20.)).py(px(14.)).flex().flex_col().gap(px(8.))
            .children(rows.into_iter().map(|row| column(div().flex().flex_col().child(row))));
        let foot = self.werewolf_foot(read, window, cx);
        // Whose history the record keeps to, and the way back to everyone.
        let spotted = table.spot.zip(table.played.as_ref()).map(|(seat, played)| {
            let role = (table.viewer().is_none() || table.viewer() == Some(seat)).then(|| role_name(played.game.role(seat)));
            let name = if played.person == Some(seat) { tf!("{} 号（你）", "Seat {} (you)", seat) } else { seat_name(seat) };
            div().flex_none().px(px(20.)).py(px(6.)).border_b_1().border_color(Theme::line()).bg(Theme::bg_sunken()).child(column(div().flex().items_center().gap(px(6.))
                .child(crate::roundtable::face(seat, !played.game.alive(seat)))
                .child(div().flex_1().min_w_0().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(match role {
                    Some(role) => tf!("只看 {}（{}）：发言、心声、投票和夜里的动作", "Only {} ({}): speeches, thoughts, votes and night moves", name, role),
                    None => tf!("只看 {}：发言和投票", "Only {}: speeches and votes", name),
                }))
                .child(ui::ghost_button("ww-unspot", Some("x"), Some(t("看全部").into())).h(text_px(22.)).text_size(text_px(11.)).on_click(self.on(Cmd::Werewolf(Do::Spot(None)), cx)))))
        });
        div().flex().flex_col().size_full().bg(Theme::bg_body())
            .child(head)
            .children(stage)
            .children(table.played.as_ref().map(|played| div().flex_none().px(px(20.)).py(px(8.)).border_b_1().border_color(Theme::line()).child(column(self.werewolf_seats(played, table, cx)))))
            .children(spotted)
            .child(div().flex_1().min_h_0().child(record))
            .children(foot)
    }

    /// Sitting at another computer's game before it is dealt: where, and who else sits there.
    fn werewolf_lobby(&self, seated: &lan::Seated, table: &Table, read: f32) -> AnyElement {
        let seats = seated.seats.iter().enumerate().map(|(at, name)| if at + 1 == seated.seat { tf!("{} 你", "{} you", seat_name(at + 1)) } else { format!("{} {}", seat_name(at + 1), t(name)) }).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
        let said = if seated.closed {
            t("房主关掉了这张牌桌。点左上的箭头离开。").to_string()
        } else {
            tf!("已经坐在 {} 的牌桌（{}），你是 {} 号。等房主发牌，发牌后你会拿到一个身份。", "Seated at {}’s table ({}) as seat {}. Waiting for the host to deal; you are dealt a role then.", seated.host, seated.address(), seated.seat)
        };
        div().flex().flex_col().gap(px(8.)).p(px(14.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken())
            .child(div().text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("局域网牌桌")))
            .child(div().w(px(read - 30.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(said))
            .child(div().w(px(read - 30.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(seats))
            .when(!seated.trouble.is_empty(), |d| d.child(ui::error_line(&seated.trouble)))
            .when(!table.error.is_empty(), |d| d.child(ui::error_line(&table.error)))
            .into_any_element()
    }

    /// Before the deal: how many play, how the wolves win, whether the person sits, which models play, and the game
    /// opened to the network or another's joined.
    fn werewolf_setup(&self, read: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(table) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()) else { return div().into_any_element() };
        let setup = table.setup;
        let choice = |id: SharedString, words: String, on: bool, cmd: Do, this: &Self, cx: &mut Context<Self>| {
            let button = if on { ui::primary_button(id, words) } else { ui::secondary_button(id, words) };
            button.h(text_px(26.)).text_size(text_px(12.)).on_click(this.on(Cmd::Werewolf(cmd), cx)).into_any_element()
        };
        // What wraps is given its width in pixels, or it is measured narrower than it is drawn.
        let row = |label: &'static str, items: Vec<AnyElement>| div().w(px(read - 30.)).flex().flex_wrap().items_center().gap(px(6.)).child(div().w(px(64.)).flex_none().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t(label))).children(items);
        let players = (werewolf::LEAST_PLAYERS..=werewolf::MOST_PLAYERS).map(|n| choice(format!("ww-players-{n}").into(), n.to_string(), setup.players == n, Do::Players(n), self, cx)).collect();
        let wins = vec![
            choice("ww-edge".into(), t("屠边").into(), setup.win == Win::Edge, Do::Win(Win::Edge), self, cx),
            choice("ww-city".into(), t("屠城").into(), setup.win == Win::City, Do::Win(Win::City), self, cx),
        ];
        let mut sits = vec![choice("ww-sit".into(), t("入座").into(), setup.sit, Do::Sit(true), self, cx)];
        // While the game is open to the network the person sits: the guests take the other seats.
        if table.host.is_none() { sits.insert(0, choice("ww-watch".into(), t("旁观").into(), !setup.sit, Do::Sit(false), self, cx)) }
        let roles = Rules::standard(setup.players).roles;
        let makeup = [Role::Wolf, Role::Seer, Role::Witch, Role::Hunter, Role::Guard, Role::Villager].iter().filter_map(|&role| {
            let count = roles.iter().filter(|had| **had == role).count();
            (count > 0).then(|| tf!("{} {}", "{1} ×{0}", count, role_name(role)))
        }).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
        let (_, mut titles) = self.werewolf_models(setup.players);
        let guests = self.werewolf_guests();
        // The seats guests took, and the person's at a table open to the network, are no model's.
        if table.host.is_some() { titles.truncate(setup.players.saturating_sub(guests.len() + 1)) }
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
        let sit_words = if table.host.is_some() { t("入座：你坐 1 号，身份随机；其他座位给加入的人，没人坐的由模型来玩。") } else if setup.sit { t("入座：你随机拿到一个座位和身份，只看得见这个座位知道的事；轮到你时，在底部选人或发言。") } else { t("旁观：每个座位都由模型来玩，你看得见所有人的身份、夜里的动作和每个人的心声。") };
        let joined = |items: Vec<String>| items.join(if crate::i18n::is_english() { ", " } else { "、" });
        let small = |button: Stateful<Div>| button.h(text_px(26.)).text_size(text_px(12.)).into_any_element();
        let note = |words: String| div().w(px(read - 30.)).pl(px(70.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(words);
        let (network, network_words): (Vec<AnyElement>, Vec<String>) = match table.host.as_ref() {
            Some(host) => {
                let sat = if guests.is_empty() { t("还没有人加入。").to_string() } else { tf!("已加入：{}", "Joined: {}", joined(guests.iter().map(|(seat, name)| format!("{} {name}", seat_name(*seat))).collect())) };
                (vec![
                    div().id("ww-room").flex_none().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("房间码 {}", "Room code {}", host.code)).into_any_element(),
                    small(ui::ghost_button("ww-copy-room", Some("copy"), Some(t("复制").into())).on_click(self.on(Cmd::Werewolf(Do::CopyRoom), cx))),
                    small(ui::secondary_button("ww-unhost", t("关闭牌桌")).on_click(self.on(Cmd::Werewolf(Do::Host(false)), cx))),
                ], vec![
                    tf!("其他电脑在狼人杀里填地址 {} 和这个房间码就能加入，按来的先后坐 2 号、3 号……", "Another computer joins from its Werewolf with the address {} and this code, sitting at 2, 3, … in the order they come.", joined(host.addresses.clone())),
                    sat,
                ])
            }
            None => (vec![small(ui::secondary_button("ww-host", t("开放给局域网")).on_click(self.on(Cmd::Werewolf(Do::Host(true)), cx)))], vec![t("让同一个网络里其他电脑上的 Wisp Study 来坐其他座位。系统可能会问是否允许 Wisp Study 接受传入的网络连接。").to_string()]),
        };
        let join = vec![
            div().w(px(170.)).flex_none().child(ui::field(&table.address, window, cx)).into_any_element(),
            div().w(px(80.)).flex_none().child(ui::field(&table.code, window, cx)).into_any_element(),
            small(ui::secondary_button("ww-join", t("加入")).on_click(self.on(Cmd::Werewolf(Do::Join), cx))),
        ];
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
            .child(row("局域网", network))
            .children(network_words.into_iter().map(note))
            .when(table.host.is_some(), |d| {
                let mut limits = vec![choice("ww-limit-none".into(), t("不限").into(), setup.limit.is_none(), Do::Limit(None), self, cx)];
                limits.extend(LIMITS.iter().map(|&limit| choice(format!("ww-limit-{limit}").into(), limit_words(limit), setup.limit == Some(limit), Do::Limit(Some(limit)), self, cx)));
                let words = match setup.limit {
                    Some(limit) => tf!("加入的人每次决定（发言、投票、夜里的行动）有 {}；时间到了由模型替这个座位决定。", "Those who joined have {} for each decision (a speech, a vote, a move at night); when it is up, a model decides for the seat.", limit_words(limit)),
                    None => t("加入的人想多久都行；有人走开了，牌局就停在那里，直到你关闭牌桌。").to_string(),
                };
                d.child(row("限时", limits)).child(note(words))
            })
            .when(table.host.is_none(), |d| d.child(row("加入", join)).child(note(t("加入同一个网络里另一台电脑开放的牌局：填那边显示的地址和房间码。").into())))
            .when(!table.error.is_empty(), |d| d.child(ui::error_line(&table.error)))
            .child(div().flex().justify_end().child(ui::primary_button("ww-deal", t("发牌开始")).on_click(self.on(Cmd::Werewolf(Do::Deal), cx))))
            .into_any_element()
    }

    /// Who sits where: each seat's number, whether it is alive, its model, and its role where the viewer knows it.
    fn werewolf_seats(&self, played: &Played, table: &Table, cx: &mut Context<Self>) -> Div {
        let game = &played.game;
        let viewer = table.viewer();
        let pack = game.pack();
        let known = |seat: usize| match viewer {
            None => true,
            Some(own) => own == seat || (game.role(own) == Role::Wolf && pack.contains(&seat)),
        };
        let claims = claims(game);
        div().flex().flex_wrap().gap(px(6.)).children((1..=game.seats.len()).map(|seat| {
            let alive = game.alive(seat);
            let (claimed, checked) = claims[seat - 1].clone();
            // A claim is shown where it is news: a role the seat is not known to have.
            let claimed = claimed.filter(|role| *role != Role::Villager && (!known(seat) || *role != game.role(seat)));
            let told = claimed.map(|role| (tf!("跳{}", "claims {}", role_name(role)), Theme::warning())).into_iter()
                .chain(checked.iter().map(|(by, wolf)| if *wolf { (tf!("{} 号查杀", "wolf per {}", by), Theme::danger()) } else { (tf!("{} 号金水", "cleared by {}", by), Theme::success()) }));
            let title = if played.person == Some(seat) { t("你").to_string() } else { played.titles.get(seat - 1).map_or_else(String::new, |title| title.rsplit('/').next().unwrap_or(title).to_string()) };
            let role = known(seat).then(|| role_name(game.role(seat)));
            let colour = if alive { Theme::text_secondary() } else { Theme::text_tertiary() };
            let chosen = table.spot == Some(seat);
            // A guest away from this window's room: the model plays for it until it is back.
            let away = table.guest.is_none() && played.person != Some(seat) && played.models.get(seat - 1).is_some_and(|model| model == LAN) && table.host.as_ref().is_none_or(|host| host.away.contains(&seat));
            let tip = match played.titles.get(seat - 1).filter(|title| !title.is_empty() && played.person != Some(seat)) {
                Some(title) => tf!("{}\n看这个人的发言和投票", "{}\nRead this player's speeches and votes", title),
                None => t("看这个人的发言和投票").to_string(),
            };
            div().id(("ww-seat", seat)).flex().items_center().gap(px(4.)).px(px(6.)).py(px(2.)).rounded(px(6.)).border_1().border_color(if chosen { Theme::accent() } else { Theme::line() })
                .when(chosen, |d| d.bg(Theme::accent_soft()))
                .when(!alive, |d| d.opacity(0.55))
                .cursor_pointer()
                .tooltip(ui::tip(tip))
                .on_click(self.on(Cmd::Werewolf(Do::Spot(Some(seat))), cx))
                .child(crate::roundtable::face(seat, !alive))
                .child(div().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(colour).child(seat_name(seat)))
                .children(role.map(|role| div().text_size(text_px(11.)).text_color(if game.role(seat) == Role::Wolf { Theme::danger() } else { Theme::accent() }).child(role)))
                .children(told.map(|(said, colour)| div().flex_none().px(px(4.)).rounded(px(4.)).border_1().border_color(colour.opacity(0.5)).text_size(text_px(10.5)).text_color(colour).child(said)))
                .child(div().max_w(px(110.)).truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(title))
                .when(away, |d| d.child(div().flex_none().text_size(text_px(11.)).text_color(Theme::warning()).child(t("掉线"))))
        }))
    }

    /// The game's record as the viewer may see it: a heading at each night and day, speeches as cards, the rest a line.
    fn werewolf_rows(&self, played: &Played, table: &Table) -> Vec<AnyElement> {
        let game = &played.game;
        let viewer = table.viewer();
        let mut rows = vec![];
        let mut round = 0;
        for (at, event) in game.log.iter().enumerate() {
            if let Some(seat) = viewer && !event.seen_by(seat) { continue }
            let private = matches!(event.seen, Seen::Seats(_) | Seen::Nobody);
            if let Some(spot) = table.spot {
                if !concerns(event, spot) || (matches!(event.what, What::Thought { .. }) && !table.thoughts) { continue }
                if event.day != round && !matches!(event.what, What::Over { .. }) {
                    round = event.day;
                    rows.push(div().id(("ww-round", at)).flex().items_center().gap(px(8.)).pt(px(10.))
                        .child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("第 {0} 夜与第 {0} 天", "Night and day {0}", event.day)))
                        .child(div().flex_1().h(px(1.)).bg(Theme::line()))
                        .into_any_element());
                }
                if let What::Votes { votes, pk } = &event.what {
                    let target = votes.iter().find(|(voter, _)| *voter == spot).and_then(|(_, target)| *target);
                    let who = if viewer == Some(spot) { t("你").to_string() } else { seat_name(spot) };
                    let words = match (target, pk) {
                        (Some(target), false) => tf!("{}投给了 {} 号。", "{} voted for seat {}.", who, target),
                        (Some(target), true) => tf!("{}在 PK 中投给了 {} 号。", "{} voted for seat {} in the tie vote.", who, target),
                        (None, _) => tf!("{}弃票。", "{} abstained.", who),
                    };
                    rows.push(div().id(("ww-row", at)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(words).into_any_element());
                    continue;
                }
            }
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
                What::Said { seat, words, how, stand } => {
                    let marks = marks(stand);
                    let label = match how { How::Talk => t("发言"), How::Pk => t("PK 发言"), How::Words => t("遗言") };
                    let name = if viewer == Some(*seat) || played.person == Some(*seat) { tf!("{} 号（你）", "Seat {} (you)", seat) } else { seat_name(*seat) };
                    let role = viewer.is_none().then(|| role_name(game.role(*seat)));
                    rows.push(div().id(("ww-row", at)).flex().gap(px(8.)).p(px(10.)).rounded(px(8.)).bg(Theme::bg_sunken())
                        .child(crate::roundtable::face(*seat, false))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                            .child(div().flex().items_center().gap(px(6.))
                                .child(div().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(crate::roundtable::guest_colour(*seat)).child(name))
                                .children(role.map(|role| div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(role)))
                                .child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(label))
                                .children(marks.into_iter().map(|(said, colour)| div().flex_none().text_size(text_px(11.)).text_color(colour).child(said))))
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
        if let Some(seated) = table.guest.as_ref() {
            if seated.closed { rows.push(ui::error_line(t("房主关掉了这张牌桌。")).into_any_element()) } else if !seated.trouble.is_empty() { rows.push(ui::error_line(&seated.trouble).into_any_element()) }
            else if table.told.paused && !played.game.over() { rows.push(div().pt(px(4.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("房主停下了游戏，等房主点继续。")).into_any_element()) }
        }
        rows
    }

    /// Who is being waited for, in words, while the game goes on: only those the viewer may know of.
    fn werewolf_waiting(&self, played: &Played, table: &Table) -> Option<String> {
        if played.game.over() || table.yours().is_some() || table.stopped || !table.error.is_empty() || table.told.paused { return None }
        if table.guest.as_ref().is_some_and(|seated| seated.sending) { return Some(t("送出了，等房主那边接下…").into()) }
        let viewer = table.viewer();
        if matches!(played.game.stage, Stage::Night) && viewer.is_some() { return Some(t("夜里，其他人在行动…").into()) }
        let mut seats: Vec<usize> = table.waiting().into_iter().filter(|seat| Some(*seat) != viewer).collect();
        if seats.is_empty() { return None }
        seats.sort();
        // A guest's time, at this window's table: the first to run out.
        let now = Instant::now();
        let clock = table.deadlines.iter().filter(|(ask, _)| seats.contains(&ask.seat) && !table.out.contains(&ask.seat)).map(|(ask, at)| (at.saturating_duration_since(now).as_secs(), ask.seat)).min();
        Some(match clock {
            Some((left, seat)) => tf!("在等 {}，{} 号还剩 {} 秒，到时由模型替它决定。", "Waiting for {}; seat {} has {} s left, then a model decides for it.", seats_words(&seats), seat, left),
            None => tf!("在等 {} …", "Waiting for {}…", seats_words(&seats)),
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
        // At another computer's table with a time limit: how long is left, or that a model decides now.
        let clock = table.told.until.map(|until| match until.checked_duration_since(Instant::now()) {
            Some(left) => (tf!("还剩 {} 秒", "{} s left", left.as_secs()), Theme::text_tertiary()),
            None => (t("时间到了，模型正在替你决定；在它之前决定还算你的。").to_string(), Theme::danger()),
        });
        Some(div().flex_none().px(px(20.)).py(px(10.)).border_t_1().border_color(Theme::line()).bg(Theme::bg_sunken()).flex().justify_center()
            .child(div().flex_none().w(px(read)).flex().flex_col().gap(px(8.))
                .child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::warning()).child(asked(&ask, &played.game)))
                // On a line of its own, so it wraps in a narrow column rather than pushing the question out.
                .children(clock.map(|(words, colour)| div().text_size(text_px(12.)).text_color(colour).child(words)))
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
