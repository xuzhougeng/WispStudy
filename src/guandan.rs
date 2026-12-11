//! 掼蛋 in the window: a game of `wisp_core::guandan` as a column beside a conversation, opened as 狼人杀's is by a
//! hidden command (`ai::GUANDAN`, `/guandan` or `/掼蛋` typed in full, never offered or listed), on the home page in a
//! conversation made for it (`guandan_begin`), in a conversation already open beside it (`guandan_open`). The column
//! first asks how the game is played (`Setup`: whether the person takes a seat, who plays the others, how far).
//!
//! The game runs as the engine says what it waits for (`Game::pending`). A seat the code player has is answered by
//! `bot::choose` after a pause, so the person sees each play; a seat a model has is asked in the background
//! (`play::decide`); either is written into the game only if it still waits for it (`guandan_back`). The person's
//! seat waits at the column's foot (`guandan_foot`): the hand in columns by rank, the cards picked by a click, 出牌,
//! 不出, 提示 (the code player's choice, then the other plays that would do). The game is kept after every decision
//! (`Store::save_guandan`), so it is there again when the conversation is opened, waiting for 继续.
//!
//! Over the record is the table (`guandan_table`): four seats round a felt, the viewer's at the foot (seat 1 when
//! watching), the next to play on its right and the partner across, as the play goes round. In front of each seat
//! lies what it did on the trick (`on_table`), its cards sliding in from its side as they are played (`SLIDE`), a
//! line it said in a bubble beside it; the trick won stays until the next is begun, so the play that took it is seen.
//! The middle of the felt says the hand and its level, the tribute, or how the hand ended. A seat says its cards left
//! (in the warning colour at 6 or fewer) or its place, its player, and turns while a model decides for it; the seat
//! to play is edged in the accent.
//!
//! What the viewer sees: the person's seat's `view` and hand while the person plays and the game is on, every hand
//! and what each model thought otherwise (上帝视角).
//!
//! 复盘这一把, in the box that ends a hand the person played: the hand written out by `guandan::review::record` (the
//! four hands, every play, and at each of the person's decisions what was held, allowed and what the code player
//! would have done) goes to the conversation on the left as a pasted file, with `review::REQUEST` as the question.
//! Measured in December 2026 on a hand of seed 12 seen from seat 1 (`guandan_probe --review`): the record is about
//! 9,800 characters; `codex/gpt-6.1-sol` answered in 82 s from 12.9k tokens read, `deepseek/deepseek-flash` in 106 s,
//! each naming decisions by their number and keeping what could be seen then apart from what only the others' cards
//! told; a count one of them cited was checked against the game and held.
//!
//! In more detail (this mode is hidden, so what a maintainer needs is kept here and not in `docs/dev/`):
//!
//! - `Table` is the game as the window holds it (`Library::guandan`). `guandan_pump` has every seat the game waits for
//!   decide that is not the person's and not deciding already: the code player after a pause (`BOT_PAUSE`, longer at
//!   the start of a hand so its end is read), a model in the background through `play::decide`; `guandan_back` writes a
//!   decision in only while the game still waits for it. Every decision is kept; a conversation opened again has its
//!   last game (`guandan_take_up`) waiting for 继续.
//! - 入座 shows the person's seat's `view` until the game is over; its decision waits at the foot (`guandan_foot`): the
//!   hand in columns by rank from the highest (a wild heart in a column of its own, edged in the warning colour), a
//!   card picked by a click rising out of its column. The buttons say what the cards picked make: 「出 对子 9」, or one
//!   button for each kind when they read more ways (「作钢板出」「作三连对出」), grey when they make nothing allowed; 不出 when
//!   following; 提示 picks the code player's choice, then every other play that would do in turn; 清空; a field for a line
//!   said at the table. After the tribute the foot asks for a card to give back. 旁观 shows every hand and, with models,
//!   what each thought.
//! - The record has a heading for each hand, a row for each play with its cards drawn small in their colours (a bomb's
//!   kind in the danger colour), the trick on the table on a sunken ground, passes and lines said under them, the end
//!   of a hand in a box saying whether the person's team won.
//! - Scripted: `guandan`,
//!   `gddo:sit|watch|bots|models|one|to=N|deal|stop|go|again|thoughts|nothoughts|close|show|hint|pass|play|clear|review=N`,
//!   `gdpick:<n>[,<n>…]`, `gdload:<game.json>[;seat=N]` (a `guandan_probe` record or a kept game; `src/dev.rs`);
//!   局域网: `gddo:host|unhost|leave`, `gdjoin:<address>;<code>`; a debug build's room takes the code of
//!   `WISP_STUDY_LAN_CODE`, so a second window (its own `WISP_STUDY_HOME`) joins at `127.0.0.1` with it.
//!
//! 局域网 (`guandan/lan.rs`, over `crate::lan_table`, `wisp_core::lan` and `wisp_net::lan`): 开放给局域网 in the setup opens the game to
//! Wisp Study on the other computers of the network, which join from their own setup with the address and the room
//! code it shows and take seat 3, then 2 and 4; the person sits at 1 while the room is open. The game stays this
//! window's: a guest's seat (`Played::models` `LAN`) waits for the guest while it is there and is played by the code
//! while it is away (`lan::GONE` without a word from it), and a guest is sent only what its seat may see
//! (`guandan::lan::sight`: no other hand, no lot). A guest's column holds that, never runs the game, keeps nothing in
//! its library, and sends the seat's decisions once they held against the rules on what it was sent. A guest whose
//! app started again takes its seat back with the same code. Tried on one Mac with two windows of their own data
//! folders (`docs/dev/debugging.md`); not tried between two computers, nor through a firewall's prompt on Windows.
//!
//! Left out: dragging to pick a run of cards, sorting the hand another way, the tribute's cards shown moving between
//! seats, and a review of a hand only watched or played as a guest (the guest holds no other hand); on the network,
//! finding a room without typing its address, a guest choosing its seat, and watching as a guest.

mod lan;

use crate::app::{Cmd, Talk, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use wisp_core::ai;
use wisp_core::guandan::{self, bot, play, Act, Answer, Ask, Card, Combo, Event, Game, Goal, Kind, Played, Seen, What, ACE, BOT};
use wisp_core::guandan::lan::LAN;
use wisp_core::settings::Task;

/// How wide the record is read at most.
const READ_W: f32 = 720.;
/// How tall the table over the record is, and how far the felt is from its sides; a card on the felt.
const TABLE_H: f32 = 310.;
const FELT_X: f32 = 118.;
const FELT_TOP: f32 = 60.;
const FELT_BOTTOM: f32 = 64.;
const MINI_W: f32 = 28.;
const MINI_H: f32 = 34.;
const MINI_STEP: f32 = 21.;
/// How far a play slides from its seat onto the felt, and how long it takes.
const SLIDE: f32 = 36.;
const SLIDE_TIME: Duration = Duration::from_millis(380);
/// How long the code player takes over a play, so it is seen; and at the start of a hand.
const BOT_PAUSE: Duration = Duration::from_millis(900);
const HAND_PAUSE: Duration = Duration::from_millis(2600);
/// A card in the hand: its size, and how much of the one under it shows in a column of one rank.
const CARD_W: f32 = 34.;
const CARD_H: f32 = 46.;
const CARD_STEP: f32 = 18.;

/// How a game is to be played, before it is dealt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    /// The person takes seat 1 rather than watching.
    pub sit: bool,
    /// The other seats are models rather than the code player.
    pub models: bool,
    pub goal: Goal,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { sit: true, models: false, goal: Goal::To { level: ACE } }
    }
}

/// What the person can do with a game.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Sit(bool),
    Models(bool),
    Goal(Goal),
    /// Deal the game set up, or set up a new one.
    Deal,
    Again,
    /// A card of the person's hand picked or put back, by its place in the hand.
    Toggle(usize),
    Clear,
    /// The cards picked are played, read as the kind named when they can be read more ways; given back after the
    /// tribute when that is asked.
    Play(Option<Kind>),
    Pass,
    /// The next play that would do, picked.
    Hint,
    Stop,
    Go,
    /// The models' thoughts in the record, or not.
    Thoughts(bool),
    /// The game open to Wisp Study on other computers of the network, or closed to them.
    Host(bool),
    /// Sit at the game another computer opened, at the address and with the code typed.
    Join,
    /// Get up from it.
    Leave,
    /// The room's address and code onto the clipboard.
    CopyRoom,
    /// The column beside the conversation, or closed so the conversation has the page.
    Beside(bool),
    /// The hand of that number reviewed in the conversation (复盘): its record handed over with the request.
    Review(usize),
}

/// A library's game as the window holds it.
pub(crate) struct Table {
    pub played: Option<Played>,
    pub setup: Setup,
    /// The seats whose decision is being made, by a model or after the code player's pause.
    out: HashSet<usize>,
    pub stopped: bool,
    pub error: String,
    pub away: bool,
    thoughts: bool,
    /// The person's cards picked, by their place in the hand, and the hint last shown.
    picked: Vec<usize>,
    hint: usize,
    say: Entity<TextInput>,
    scroll: ScrollHandle,
    /// How long the log was when the record was last scrolled to its end.
    heard: usize,
    _heard: Vec<Subscription>,
    /// The room this window opened to the network, while it is open.
    host: Option<lan::Hosting>,
    /// The game of another computer this window sits at.
    guest: Option<lan::Seated>,
    /// Where that game is and its code, as typed.
    pub(crate) address: Entity<TextInput>,
    pub(crate) code: Entity<TextInput>,
}

impl Table {
    fn new(played: Option<Played>, cx: &mut Context<Workspace>) -> Table {
        let say = cx.new(|cx| TextInput::new(t("说一句（可以不说）"), cx));
        let address = cx.new(|cx| TextInput::new(t("房主的地址，例如 192.168.1.5"), cx));
        let code = cx.new(|cx| TextInput::new(t("房间码"), cx));
        let listening = vec![
            cx.subscribe(&say, |this, _, event: &InputEvent, cx| if let InputEvent::Submit = event { this.run_guandan(Do::Play(None), cx) }),
            cx.subscribe(&code, |this, _, event: &InputEvent, cx| if let InputEvent::Submit = event { this.run_guandan(Do::Join, cx) }),
        ];
        let stopped = played.as_ref().is_some_and(|played| !played.game.over());
        let heard = played.as_ref().map_or(0, |played| played.game.log.len());
        let setup = played.as_ref().map_or_else(Setup::default, |played| Setup { sit: played.person.is_some(), models: played.models.iter().any(|model| model != BOT), goal: played.game.rules.goal });
        Table { played, setup, out: HashSet::new(), stopped, error: String::new(), away: false, thoughts: true, picked: Vec::new(), hint: 0, say, scroll: ScrollHandle::new(), heard, _heard: listening, host: None, guest: None, address, code }
    }

    /// The seat whose eyes the game is seen through: the person's while the game is on; none is everything.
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

    /// The person's cards picked, in the hand's order.
    fn chosen(&self) -> Vec<Card> {
        let Some(played) = self.played.as_ref() else { return Vec::new() };
        let Some(person) = played.person else { return Vec::new() };
        let hand = played.game.holds(person);
        let mut picked = self.picked.clone();
        picked.sort();
        picked.into_iter().filter_map(|at| hand.get(at).copied()).collect()
    }

}

fn seat_name(seat: usize) -> String {
    tf!("{} 号", "Seat {}", seat)
}

fn joined(parts: Vec<String>) -> String {
    parts.join(if crate::i18n::is_english() { ", " } else { "、" })
}

fn rank_words(rank: u8) -> String {
    match rank {
        guandan::SMALL_JOKER => t("小王").into(),
        guandan::BIG_JOKER => t("大王").into(),
        rank => guandan::rank_name(rank),
    }
}

fn card_words(card: Card) -> String {
    if card.joker() { rank_words(card.rank) } else { card.name() }
}

fn cards_words(cards: &[Card]) -> String {
    cards.iter().map(|card| card_words(*card)).collect::<Vec<_>>().join(" ")
}

/// A play in words: its kind and its rank, 「三带二 7」「顺子 10–A」.
fn combo_words(combo: &Combo) -> String {
    let face = |from: u8| format!("{}–{}", rank_words(combo.face - from), rank_words(combo.face));
    let high = match combo.kind {
        Kind::Single | Kind::Pair | Kind::Trips | Kind::FullHouse => rank_words(combo.face),
        Kind::Bomb => tf!("{} 张 {}", "×{} {}", combo.cards.len(), rank_words(combo.face)),
        Kind::Straight | Kind::StraightFlush => face(4),
        Kind::Tube => face(2),
        Kind::Plate => face(1),
        Kind::Jokers => String::new(),
    };
    format!("{} {high}", t(combo.kind.label())).trim().to_string()
}

fn place_words(place: usize) -> &'static str {
    t(guandan::place_name(place))
}

fn team_words(team: usize) -> String {
    if team == 0 { t("1、3 号").into() } else { t("2、4 号").into() }
}

/// An event in words, as the viewer is told it: `you` when it is the viewer's own.
fn line(event: &Event, viewer: Option<usize>) -> String {
    let who = |seat: usize| if viewer == Some(seat) { t("你").to_string() } else { seat_name(seat) };
    match &event.what {
        What::Hand { number, level, levels } => tf!("第 {} 把，打 {}：1、3 号打到 {}，2、4 号打到 {}。", "Hand {}, at {}: seats 1 and 3 are at {}, 2 and 4 at {}.", number, rank_words(*level), rank_words(levels[0]), rank_words(levels[1])),
        What::Dealt { cards } => tf!("拿到 {} 张牌。", "Dealt {} cards.", cards.len()),
        What::Tribute { from, to, card } => tf!("{}向{}进贡 {}。", "{} pays {} a tribute of {}.", who(*from), who(*to), card_words(*card)),
        What::Resisted { seats } => tf!("{}有两张大王，抗贡。", "{} hold both big jokers: no tribute.", joined(seats.iter().map(|seat| who(*seat)).collect())),
        What::Returned { from, to, card } => tf!("{}还给{} {}。", "{} gives {} back {}.", who(*from), who(*to), card_words(*card)),
        What::Leads { seat } => tf!("{}先出。", "{} leads.", who(*seat)),
        What::Played { seat, combo } => tf!("{}：{}　{}", "{}: {}  {}", who(*seat), combo_words(combo), cards_words(&combo.cards)),
        What::Passed { seat } => tf!("{}：不出", "{}: pass", who(*seat)),
        What::Out { seat, place } => tf!("{}出完了，{}。", "{} is out: {}.", who(*seat), place_words(*place)),
        What::Wind { seat } => tf!("没人接，{}接风。", "Nobody followed: {} leads for the partner.", who(*seat)),
        What::Said { seat, words } => tf!("{}：「{}」", "{}: “{}”", who(*seat), words.trim()),
        What::Thought { words, .. } => words.trim().to_string(),
        What::Ended { order, team, up, levels } => tf!("这把结束：{}。{}升 {} 级，1、3 号打到 {}，2、4 号打到 {}。", "Hand over: {}. {} go up {}; seats 1 and 3 are at {}, 2 and 4 at {}.", joined(order.iter().enumerate().map(|(at, seat)| format!("{} {}", place_words(at + 1), who(*seat))).collect()), team_words(*team), up, rank_words(levels[0]), rank_words(levels[1])),
        What::Over { winner, .. } => winner.map_or_else(|| t("比赛结束，没有胜者。").to_string(), |team| tf!("比赛结束，{}获胜。", "Game over: {} won.", team_words(team))),
    }
}

impl Workspace {
    pub(crate) fn guandan_on_show(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.guandan.as_ref().is_some_and(|table| !table.away))
    }

    /// The game a conversation just opened was last left with.
    pub(crate) fn guandan_take_up(&mut self, cx: &mut Context<Self>) {
        let Some(played) = self.lib.as_ref().filter(|lib| lib.guandan.is_none()).and_then(|lib| lib.store.guandans().ok()).and_then(|games| games.into_iter().next()) else { return };
        let table = Table::new(Some(played), cx);
        if let Some(lib) = self.lib.as_mut() { lib.guandan = Some(table) }
    }

    /// From the home page's box: a conversation is made for the game, and its column asks how it is played.
    pub(crate) fn guandan_begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let info = match wisp_core::libraries::create_draft(&self.root, t("掼蛋")) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = wisp_core::libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        self.guandan_open(cx);
    }

    /// The column beside the conversation on show: the game it has, or a new one to set up. 狼人杀's goes aside.
    pub(crate) fn guandan_open(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if let Some(werewolf) = lib.werewolf.as_mut() { werewolf.away = true }
        match lib.guandan.as_mut() {
            Some(table) => table.away = false,
            None => {
                let table = Table::new(None, cx);
                if let Some(lib) = self.lib.as_mut() { lib.guandan = Some(table) }
            }
        }
        cx.notify();
    }

    /// Who plays each seat: the person, the code player, or the person's model services in turn, the conversation's
    /// first, then the first of each other service.
    fn guandan_players(&self, setup: Setup) -> (Vec<String>, Vec<String>) {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        let mut picked = vec![(String::new(), chat.title())];
        let mut services = vec![chat.provider.clone()];
        for profile in self.settings.profiles().into_iter().filter(|profile| profile.missing().is_none()) {
            if services.contains(&profile.provider) { continue }
            services.push(profile.provider.clone());
            picked.push((profile.id.clone(), profile.title()));
        }
        let mut next = 0;
        let guests = self.guandan_guests();
        (1..=4).map(|seat| {
            if setup.sit && seat == 1 { return (BOT.to_string(), t("你").to_string()) }
            if let Some((_, name)) = guests.iter().find(|(at, _)| *at == seat) { return (LAN.to_string(), name.clone()) }
            if !setup.models { return (BOT.to_string(), t("代码").to_string()) }
            next += 1;
            picked[(next - 1) % picked.len()].clone()
        }).unzip()
    }

    fn guandan_deal(&mut self, cx: &mut Context<Self>) {
        let Some(setup) = self.lib.as_ref().and_then(|lib| lib.guandan.as_ref()).map(|table| table.setup) else { return };
        if setup.models && let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("让模型来打需要一个模型服务（{}）。在设置 › AI 里配置，或者让代码来打。", "Models at the table need a model service ({}). Set one up in Settings › AI, or let the code play.", t(missing)), cx);
        }
        let (models, titles) = self.guandan_players(setup);
        // Neither the seed nor anything made of it goes to a guest at a table open to the network: the id is drawn apart.
        let seed = wisp_core::lan::seed();
        let game = Game::new(guandan::Rules { goal: setup.goal }, seed);
        let played = Played { id: wisp_core::lan::game_id("G"), created_at: wisp_core::time::now_iso(), game, models, titles, person: setup.sit.then_some(1) };
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.guandan.as_mut()) else { return };
        // The table stays, with the room it may have open: only the game is new.
        table.played = Some(played);
        (table.stopped, table.heard, table.hint) = (false, 0, 0);
        table.out.clear();
        table.error.clear();
        table.picked.clear();
        self.guandan_pump(cx);
    }

    /// Have the seat the game waits for decide, unless the person has it or it is deciding already; and keep the game.
    fn guandan_pump(&mut self, cx: &mut Context<Self>) {
        let chat = self.settings.profile_for_or_default(Task::Chat);
        let profiles = self.settings.profiles();
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        let Some(table) = lib.guandan.as_mut() else { return };
        // A guest's game is played on the computer that opened it.
        if table.guest.is_some() { return cx.notify() }
        let Some(played) = table.played.as_ref() else { return self.guandan_keep(cx) };
        if table.stopped || !table.error.is_empty() || played.game.over() { return self.guandan_keep(cx) }
        // A seat a guest has waits for the guest while it is there; the code player has it while it is away.
        let now = Instant::now();
        let there = |seat: usize| played.models.get(seat - 1).is_some_and(|model| model == LAN) && table.host.as_ref().is_some_and(|host| host.present(seat, now));
        let asks: Vec<Ask> = played.game.pending().into_iter().filter(|ask| Some(ask.seat) != played.person && !table.out.contains(&ask.seat) && !there(ask.seat)).collect();
        // A new hand begins after a pause, so its end is seen.
        let fresh = played.game.log.iter().rev().take_while(|event| !matches!(event.what, What::Played { .. } | What::Passed { .. })).any(|event| matches!(event.what, What::Ended { .. }));
        for ask in asks {
            table.out.insert(ask.seat);
            let model = played.models.get(ask.seat - 1).cloned().unwrap_or_default();
            let (game, id, at) = (played.game.clone(), played.id.clone(), library.clone());
            if model == BOT || model == LAN {
                let pause = if fresh { HAND_PAUSE } else { BOT_PAUSE };
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(pause).await;
                    let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| {
                        let decided = play::Decided { answer: bot::choose(&game, &ask), tries: 1, fell_back: None };
                        this.guandan_back(&id, ask, Ok(decided), cx)
                    }));
                }).detach();
                continue;
            }
            let profile = profiles.iter().find(|profile| !model.is_empty() && profile.id == model && profile.missing().is_none()).cloned().unwrap_or_else(|| chat.clone());
            let held = ask.clone();
            let work = cx.background_executor().spawn(async move {
                let model = |system: &str, turns: &[&str]| ai::talk_request(&profile, system, turns).and_then(|request| wisp_net::complete(request, profile.protocol));
                play::decide(&game, &held, &model)
            });
            cx.spawn(async move |this, cx| {
                let decided = work.await;
                let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.guandan_back(&id, ask, decided, cx)));
            }).detach();
        }
        self.guandan_keep(cx);
    }

    /// A seat's decision came: it goes into the game if the game still waits for it, and the next is asked.
    fn guandan_back(&mut self, id: &str, ask: Ask, decided: Result<play::Decided, String>, cx: &mut Context<Self>) {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.guandan.as_mut()) else { return };
        let Some(played) = table.played.as_mut().filter(|played| played.id == id) else { return };
        table.out.remove(&ask.seat);
        match decided {
            Ok(decided) if played.game.pending().contains(&ask) => if let Err(err) = played.game.answer(ask.seat, decided.answer) { table.error = err },
            Ok(_) => {}
            Err(err) => {
                table.error = tf!("{} 号的模型没有回答：{}", "Seat {}'s model did not answer: {}", ask.seat, err);
                table.stopped = true;
            }
        }
        self.guandan_pump(cx);
    }

    /// The game kept in the library, and shown to the guests.
    fn guandan_keep(&mut self, cx: &mut Context<Self>) {
        self.guandan_show_guests();
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(played) = lib.guandan.as_ref().filter(|table| table.guest.is_none()).and_then(|table| table.played.as_ref()) else { return cx.notify() };
        if let Err(err) = lib.store.save_guandan(played) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    /// The person's seat decides.
    fn guandan_answer(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.guandan.as_mut()) else { return };
        let Some(ask) = table.yours() else { return };
        if table.guest.is_some() { return self.guandan_send(ask, answer, cx) }
        let Some(played) = table.played.as_mut() else { return };
        match played.game.answer(ask.seat, answer) {
            Ok(()) => {
                table.error.clear();
                table.picked.clear();
                table.hint = 0;
                table.say.update(cx, |input, cx| input.set_text("", cx));
                table.scroll.scroll_to_bottom();
            }
            Err(err) => {
                table.error = err;
                table.scroll.scroll_to_bottom();
            }
        }
        self.guandan_pump(cx);
    }

    /// The plays the person is offered by 提示: the code player's first, then every other that would do, the lowest first.
    fn guandan_hints(table: &Table) -> Vec<Vec<Card>> {
        let (Some(played), Some(ask)) = (table.played.as_ref(), table.yours()) else { return Vec::new() };
        let game = &played.game;
        let hand = game.holds(ask.seat);
        let first = bot::choose(game, &ask).cards;
        let mut others: Vec<Combo> = match &ask.act {
            Act::Follow { top, .. } => guandan::beating(hand, game.level, top),
            Act::Lead => guandan::plays(hand, game.level).into_iter().filter(|combo| !combo.kind.bomb()).collect(),
            Act::Return { .. } => hand.iter().filter(|card| card.rank <= 10).map(|card| Combo { kind: Kind::Single, rank: card.rank, face: card.rank, cards: vec![*card] }).collect(),
        };
        others.sort_by_key(|combo| (combo.class(), combo.rank, combo.cards.len()));
        let mut hints: Vec<Vec<Card>> = if first.is_empty() { Vec::new() } else { vec![first] };
        for combo in others { if !hints.contains(&combo.cards) { hints.push(combo.cards) } }
        hints
    }

    pub(crate) fn run_guandan(&mut self, what: Do, cx: &mut Context<Self>) {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.guandan.as_mut()) else { return };
        match what {
            Do::Sit(sit) => table.setup.sit = sit,
            Do::Models(models) => table.setup.models = models,
            Do::Goal(goal) => table.setup.goal = goal,
            Do::Deal => return self.guandan_deal(cx),
            Do::Again => {
                if table.guest.is_some() { return }
                table.played = None;
                table.out.clear();
                table.error.clear();
                table.picked.clear();
            }
            Do::Toggle(at) => {
                match table.picked.iter().position(|had| *had == at) {
                    Some(place) => { table.picked.remove(place); }
                    None => table.picked.push(at),
                }
                table.error.clear();
            }
            Do::Clear => table.picked.clear(),
            Do::Play(kind) => {
                if table.yours().is_none() || table.guest.as_ref().is_some_and(|guest| guest.sending) { return }
                let cards = table.chosen();
                if cards.is_empty() { return }
                let words = table.say.read(cx).text().trim().to_string();
                return self.guandan_answer(Answer { cards, kind, words, ..Answer::default() }, cx);
            }
            Do::Pass => {
                if table.guest.as_ref().is_some_and(|guest| guest.sending) { return }
                let words = table.say.read(cx).text().trim().to_string();
                return self.guandan_answer(Answer { words, ..Answer::default() }, cx);
            }
            Do::Hint => {
                if table.yours().is_none() { return }
                let hints = Self::guandan_hints(table);
                if hints.is_empty() {
                    table.error = t("没有压得过的牌，只能不出。").into();
                } else {
                    let cards = hints[table.hint % hints.len()].clone();
                    table.hint += 1;
                    let hand = table.played.as_ref().and_then(|played| played.person.map(|seat| played.game.holds(seat).to_vec())).unwrap_or_default();
                    let mut used = Vec::new();
                    for card in cards {
                        if let Some(at) = (0..hand.len()).find(|at| hand[*at] == card && !used.contains(at)) { used.push(at) }
                    }
                    table.picked = used;
                    table.error.clear();
                }
                // The foot changes height; what was played last stays in view.
                table.scroll.scroll_to_bottom();
            }
            Do::Stop | Do::Go if table.guest.is_some() => return,
            Do::Stop => table.stopped = true,
            Do::Go => {
                table.stopped = false;
                table.error.clear();
                return self.guandan_pump(cx);
            }
            Do::Thoughts(on) => table.thoughts = on,
            Do::Host(on) => return self.guandan_host(on, cx),
            Do::Join => return self.guandan_join(cx),
            Do::Leave => return self.guandan_leave(cx),
            Do::CopyRoom => {
                if let Some(words) = table.host.as_ref().map(|host| host.invitation(t("掼蛋"))) { cx.write_to_clipboard(ClipboardItem::new_string(words)) }
                return self.say(t("已复制地址和房间码").to_string(), cx);
            }
            Do::Beside(on) => table.away = !on,
            Do::Review(hand) => {
                if table.guest.is_some() { return }
                let Some((played, seat)) = table.played.as_ref().and_then(|played| Some((played, played.person?))) else { return };
                let record = guandan::review::record(&played.game, seat, hand);
                if record.is_empty() { return }
                let Some(lib) = self.lib.as_mut() else { return };
                lib.library_chat.input.update(cx, |input, cx| input.set_text(t(guandan::review::REQUEST), cx));
                self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![record], cx);
                return self.ask_library(cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn render_with_guandan(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let column = self.render_guandan(self.beside_width(width), window, cx);
        self.render_beside_conversation(width, column, window, cx)
    }

    fn render_guandan(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(table) = self.lib.as_mut().and_then(|lib| lib.guandan.as_mut()) else { return div() };
        let count = table.played.as_ref().map_or(0, |played| played.game.log.len());
        if count > table.heard { table.scroll.scroll_to_bottom() }
        table.heard = count;
        let Some(table) = self.lib.as_ref().and_then(|lib| lib.guandan.as_ref()) else { return div() };
        let act = |id: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, Theme::text_secondary(), tip).on_click(this.on(Cmd::Guandan(cmd), cx));
        let state = match (table.played.as_ref(), table.guest.as_ref()) {
            (_, Some(seated)) if seated.closed => t("房主关掉了牌桌").to_string(),
            (_, Some(seated)) if !seated.trouble.is_empty() => t("连不上房主").to_string(),
            (None, Some(seated)) => tf!("{} 的牌桌 · 你坐 {} 号 · 等房主发牌", "{}’s table · you sit at {} · waiting for the deal", seated.host, seated.seat),
            (played, _) => match played {
            None => t("还没发牌").to_string(),
            Some(played) if played.game.over() => played.game.winner().map_or_else(|| t("没有胜者").to_string(), |team| tf!("{}获胜 · {} 把", "Won by {} · {} hands", team_words(team), played.game.hand)),
            Some(_) if !table.error.is_empty() && table.yours().is_none() => t("停下了").into(),
            Some(_) if table.yours().is_some() => t("等你出牌").into(),
            Some(played) => {
                let game = &played.game;
                tf!("第 {} 把 · 打 {} · 1、3 号 {} / 2、4 号 {}", "Hand {} · at {} · seats 1–3 {} / 2–4 {}", game.hand, rank_words(game.level), rank_words(game.levels[0]), rank_words(game.levels[1]))
            }
            },
        };
        let yours = table.yours().is_some();
        let over = table.played.as_ref().is_some_and(|played| played.game.over());
        let watching = table.viewer().is_none() && table.played.as_ref().is_some_and(|played| played.models.iter().any(|model| model != BOT));
        let busy = table.busy();
        let guest = table.guest.is_some();
        let head = ui::column_head()
            .child(ui::icon("users", 15., Theme::text_secondary()))
            .child(div().flex_1().min_w_0().flex().flex_col().pl(px(4.))
                .child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("掼蛋")))
                .child(div().truncate().text_size(text_px(11.)).text_color(if yours { Theme::warning() } else { Theme::text_tertiary() }).child(state)))
            .when(table.host.is_some(), |d| d.child(div().id("gd-hosting").flex_none().px(px(6.)).py(px(1.)).rounded(px(4.)).bg(Theme::accent_soft()).text_size(text_px(11.)).text_color(Theme::accent()).child(t("局域网")).tooltip(ui::tip(t("其他电脑上的 Wisp Study 可以加入这局").to_string()))))
            .when(!guest && table.played.is_some() && !over && busy && !table.stopped, |d| d.child(act("gd-stop", "pause", t("停下：这一手出完，不再往下打").into(), Do::Stop, self, cx)))
            .when(!guest && table.played.is_some() && !over && (table.stopped || (!table.error.is_empty() && !yours)), |d| d.child(act("gd-go", "play", t("继续").into(), Do::Go, self, cx)))
            .when(watching, |d| d.child(act("gd-thoughts", if table.thoughts { "eye" } else { "eye-off" }, if table.thoughts { t("藏起模型的心思").into() } else { t("显示模型的心思").into() }, Do::Thoughts(!table.thoughts), self, cx)))
            .when(over && !guest, |d| d.child(act("gd-again", "refresh-cw", t("再来一局").into(), Do::Again, self, cx)))
            .when(guest, |d| d.child(act("gd-leave", "arrow-left", t("离开这张牌桌").into(), Do::Leave, self, cx)))
            .child(act("gd-close", "x", t("收起牌桌，只留对话").into(), Do::Beside(false), self, cx));
        let read = (width - 40.).clamp(120., READ_W);
        let column = |inner: Div| div().flex().justify_center().child(inner.flex_none().w(px(read)));
        let rows = match (table.played.as_ref(), table.guest.as_ref()) {
            (None, Some(seated)) => vec![self.guandan_lobby(seated, table, read)],
            (None, None) => vec![self.guandan_setup(read, window, cx)],
            (Some(played), _) => self.guandan_rows(played, table, cx),
        };
        let record = div().id("gd-record").size_full().overflow_y_scroll().track_scroll(&table.scroll).px(px(20.)).py(px(14.)).flex().flex_col().gap(px(6.))
            .children(rows.into_iter().map(|row| column(div().flex().flex_col().child(row))));
        let foot = self.guandan_foot(read, window, cx);
        div().flex().flex_col().size_full().bg(Theme::bg_body())
            .child(head)
            .children(table.played.as_ref().map(|played| self.guandan_table(played, table, width)))
            .child(div().flex_1().min_h_0().child(record))
            .children(foot)
    }

    /// Sitting at another computer's game before it is dealt: where, and who else sits there.
    fn guandan_lobby(&self, seated: &lan::Seated, table: &Table, read: f32) -> AnyElement {
        let seats = joined((1..=4).map(|seat| {
            let name = seated.seats.get(seat - 1).cloned().unwrap_or_default();
            if seat == seated.seat { tf!("{} 你", "{} you", seat_name(seat)) } else { format!("{} {}", seat_name(seat), t(&name)) }
        }).collect());
        let said = if seated.closed {
            t("房主关掉了这张牌桌。点左上的箭头离开。").to_string()
        } else {
            tf!("已经坐在 {} 的牌桌（{}），你是 {} 号。等房主发牌。", "Seated at {}’s table ({}) as seat {}. Waiting for the host to deal.", seated.host, seated.address(), seated.seat)
        };
        div().flex().flex_col().gap(px(8.)).p(px(14.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken())
            .child(div().text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("局域网牌桌")))
            .child(div().w(px(read - 30.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(said))
            .child(div().w(px(read - 30.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(seats))
            .when(!seated.trouble.is_empty(), |d| d.child(ui::error_line(&seated.trouble)))
            .when(!table.error.is_empty(), |d| d.child(ui::error_line(&table.error)))
            .into_any_element()
    }

    /// Before the deal: whether the person plays, who has the other seats, how far the game goes, and the game opened
    /// to the network or another's joined.
    fn guandan_setup(&self, read: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(table) = self.lib.as_ref().and_then(|lib| lib.guandan.as_ref()) else { return div().into_any_element() };
        let setup = table.setup;
        let choice = |id: SharedString, words: String, on: bool, cmd: Do, this: &Self, cx: &mut Context<Self>| {
            let button = if on { ui::primary_button(id, words) } else { ui::secondary_button(id, words) };
            button.h(text_px(26.)).text_size(text_px(12.)).on_click(this.on(Cmd::Guandan(cmd), cx)).into_any_element()
        };
        let row = |label: &'static str, items: Vec<AnyElement>| div().w(px(read - 30.)).flex().flex_wrap().items_center().gap(px(6.)).child(div().w(px(64.)).flex_none().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t(label))).children(items);
        // What wraps (a note, a row of buttons) is given its width in pixels, or it is measured narrower than it
        // is drawn and the card is as tall as the narrow measure.
        let note = |words: String| div().w(px(read - 30.)).pl(px(70.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(words);
        let mut sits = vec![choice("gd-sit".into(), t("入座").into(), setup.sit, Do::Sit(true), self, cx)];
        // While the game is open to the network the person sits: the guests take the other seats.
        if table.host.is_none() { sits.push(choice("gd-watch".into(), t("旁观").into(), !setup.sit, Do::Sit(false), self, cx)) }
        let players = vec![
            choice("gd-bots".into(), t("代码").into(), !setup.models, Do::Models(false), self, cx),
            choice("gd-models".into(), t("模型").into(), setup.models, Do::Models(true), self, cx),
        ];
        let goals = [(Goal::One, t("一把").to_string()), (Goal::To { level: 6 }, tf!("打到 {}", "To {}", 6)), (Goal::To { level: 10 }, tf!("打到 {}", "To {}", 10)), (Goal::To { level: ACE }, tf!("打到 {}", "To {}", "A"))];
        let goals = goals.into_iter().enumerate().map(|(at, (goal, words))| choice(format!("gd-goal-{at}").into(), words, setup.goal == goal, Do::Goal(goal), self, cx)).collect();
        let sit_words = if setup.sit { t("入座：你坐 1 号，对家是 3 号；轮到你时，在底部点牌、出牌。") } else { t("旁观：四家都不用你出牌，你看得见每一家的手牌。") };
        let (_, titles) = self.guandan_players(setup);
        let seats = joined((1..=4).map(|seat| format!("{} {}", seat_name(seat), titles[seat - 1])).collect());
        let mut player_words = if setup.models { tf!("其他座位按你配置的模型服务轮流分配，每个服务用它的第一个模型；模型每出一手都要等它回答，一把可能要十几分钟。{}", "The other seats go round your model services, each with its first model; every play waits for a model to answer, so a hand may take a quarter of an hour. {}", seats) } else { tf!("代码按规则和常见打法出牌，不用模型、不花钱，一把几分钟。{}", "The code plays by the rules and common sense: no model, no cost, a few minutes a hand. {}", seats) };
        // The room: open with who sat down, or the button that opens it; and the fields to join another's.
        let small = |button: Stateful<Div>| button.h(text_px(26.)).text_size(text_px(12.)).into_any_element();
        let (network, network_words): (Vec<AnyElement>, Vec<String>) = match table.host.as_ref() {
            Some(host) => {
                let guests = host.guests();
                if !guests.is_empty() { player_words = tf!("没人坐的座位由{}来打。", "Seats nobody took are played by {}.", if setup.models { t("模型") } else { t("代码") }) }
                let sat = if guests.is_empty() { t("还没有人加入。").to_string() } else { tf!("已加入：{}", "Joined: {}", joined(guests.iter().map(|(seat, name)| format!("{} {name}", seat_name(*seat))).collect())) };
                (vec![
                    div().id("gd-room").flex_none().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("房间码 {}", "Room code {}", host.code)).into_any_element(),
                    small(ui::ghost_button("gd-copy-room", Some("copy"), Some(t("复制").into())).on_click(self.on(Cmd::Guandan(Do::CopyRoom), cx))),
                    small(ui::secondary_button("gd-unhost", t("关闭牌桌")).on_click(self.on(Cmd::Guandan(Do::Host(false)), cx))),
                ], vec![
                    tf!("其他电脑在掼蛋里填地址 {} 和这个房间码就能加入：第一个来的坐 3 号（你的对家），再来的坐 2、4 号。", "Another computer joins from its Guandan with the address {} and this code: the first to come sits at 3 (your partner), the next at 2 and 4.", joined(host.addresses.clone())),
                    sat,
                ])
            }
            None => (vec![small(ui::secondary_button("gd-host", t("开放给局域网")).on_click(self.on(Cmd::Guandan(Do::Host(true)), cx)))], vec![t("让同一个网络里其他电脑上的 Wisp Study 来坐其他座位。系统可能会问是否允许 Wisp Study 接受传入的网络连接。").to_string()]),
        };
        let join = vec![
            div().w(px(170.)).flex_none().child(ui::field(&table.address, window, cx)).into_any_element(),
            div().w(px(80.)).flex_none().child(ui::field(&table.code, window, cx)).into_any_element(),
            small(ui::secondary_button("gd-join", t("加入")).on_click(self.on(Cmd::Guandan(Do::Join), cx))),
        ];
        let goal_words = match setup.goal {
            Goal::One => t("只打一把，从 2 打起，不进贡。").to_string(),
            Goal::To { level } => tf!("两队从 2 打起，赢的一队按名次升级；在自己打 {} 的一把里拿头游、对家不是末游，就赢下比赛。从第二把起进贡、还贡。", "Both teams start at 2 and the winners go up by their places; a team wins the game by taking first place in a hand played at its own {}, its partner not last. Tribute is paid from the second hand.", rank_words(level)),
        };
        div().flex().flex_col().gap(px(12.)).p(px(14.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken())
            .child(div().text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("开一局掼蛋")))
            .child(row("你", sits))
            .child(note(sit_words.into()))
            .child(row("其他座位", players))
            .child(note(player_words))
            .child(row("打多久", goals))
            .child(note(goal_words))
            .child(row("局域网", network))
            .children(network_words.into_iter().map(note))
            .when(table.host.is_none(), |d| d.child(row("加入", join)).child(note(t("加入同一个网络里另一台电脑开放的牌局：填那边显示的地址和房间码。").into())))
            .when(!table.error.is_empty(), |d| d.child(ui::error_line(&table.error)))
            .child(div().flex().justify_end().child(ui::primary_button("gd-deal", t("发牌开始")).on_click(self.on(Cmd::Guandan(Do::Deal), cx))))
            .into_any_element()
    }

    /// The table over the record: four seats round the felt, the viewer's at the foot (seat 1 when watching), the
    /// next to play on its right and the partner across, as the play goes round. What each seat did on the trick lies
    /// in front of it, its cards sliding in from its side as they are played; the trick won stays until the next lead.
    fn guandan_table(&self, played: &Played, table: &Table, width: f32) -> Div {
        let game = &played.game;
        let foot = played.person.unwrap_or(1);
        // 0 the foot, 1 the right, 2 across, 3 the left.
        let side = |seat: usize| (seat + 4 - foot) % 4;
        let (spots, said) = on_table(game);
        let pending: Vec<usize> = game.pending().iter().map(|ask| ask.seat).collect();
        let viewer = table.viewer();
        let felt_h = TABLE_H - FELT_TOP - FELT_BOTTOM;
        let middle = FELT_TOP + felt_h / 2.;
        let felt = div().absolute().left(px(FELT_X)).right(px(FELT_X)).top(px(FELT_TOP)).h(px(felt_h)).rounded(px(18.)).border_2().border_color(Theme::felt_edge()).bg(Theme::felt());
        // In the middle of the felt: the level, or what the hand or the game came to.
        let ended = game.log.iter().rev().take_while(|event| !matches!(event.what, What::Played { .. } | What::Passed { .. })).find(|event| matches!(event.what, What::Ended { .. } | What::Over { .. }));
        let centre = match ended {
            Some(event) => line(event, viewer),
            None if matches!(game.stage, guandan::Stage::Return { .. }) => joined(game.log.iter().filter(|event| event.hand == game.hand && matches!(event.what, What::Tribute { .. } | What::Resisted { .. })).map(|event| line(event, viewer)).collect()),
            None => tf!("第 {} 把 · 打 {}", "Hand {} · at {}", game.hand, rank_words(game.level)),
        };
        let centre = div().absolute().left(px(FELT_X + 20.)).right(px(FELT_X + 20.)).top(px(middle - 10.)).flex().justify_center()
            .child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).text_center().child(centre));
        // What lies in front of each seat, sliding in from it.
        let spot = |seat: usize| -> Option<AnyElement> {
            let (at, inner) = match spots[seat - 1].as_ref()? {
                Spot::Played(at, combo) => (*at, div().flex().flex_col().items_center().gap(px(2.))
                    .child(div().flex().children(combo.cards.iter().enumerate().map(|(n, card)| mini_card(*card, game.level).when(n > 0, |d| d.ml(px(MINI_STEP - MINI_W))))))
                    .child(div().text_size(text_px(10.)).text_color(if combo.kind.bomb() { Theme::danger() } else { Theme::text_tertiary() }).child(combo_words(combo)))),
                Spot::Passed(at) => (*at, div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("不出"))),
            };
            let place = side(seat);
            let (top, left) = match place {
                0 => (FELT_TOP + felt_h - MINI_H - 24., None),
                2 => (FELT_TOP + 8., None),
                3 => (middle - MINI_H / 2. - 8., Some(FELT_X + 14.)),
                _ => (middle - MINI_H / 2. - 8., Some(-(FELT_X + 14.))),
            };
            let base = match left {
                None => div().absolute().left_0().right_0().top(px(top)).flex().justify_center().child(inner),
                Some(x) if x >= 0. => div().absolute().left(px(x)).top(px(top)).child(inner),
                Some(x) => div().absolute().right(px(-x)).top(px(top)).child(inner),
            };
            let slid = base.with_animation(("gd-spot", at), Animation::new(SLIDE_TIME).with_easing(ease_out_quint()), move |el, shown| {
                let away = SLIDE * (1. - shown);
                let el = el.opacity(shown);
                match (place, left) {
                    (0, _) => el.top(px(top + away)),
                    (2, _) => el.top(px(top - away)),
                    (_, Some(x)) if x >= 0. => el.left(px(x - away)),
                    (_, Some(x)) => el.right(px(-x - away)),
                    _ => el,
                }
            });
            Some(slid.into_any_element())
        };
        // A seat: its face and number, how many cards it holds or its place, its player, what it said on the trick.
        let seat_box = |seat: usize| -> AnyElement {
            let left = game.holds(seat).len();
            let place = game.out.iter().position(|out| *out == seat);
            let name = if played.person == Some(seat) { tf!("{} 号（你）", "Seat {} (you)", seat) } else { seat_name(seat) };
            let count = place.map_or_else(|| tf!("{} 张", "{} cards", left), |place| place_words(place + 1).to_string());
            let player = if played.person == Some(seat) { None } else { Some(lan::seat_title(&played.models, &played.titles, seat)) };
            // A guest away from this window's room: the code plays for it until it is back, said before the name,
            // which may be cut short.
            let away = self.guandan_away(played, table, seat);
            let turn = pending.contains(&seat);
            let thinking = turn && played.person != Some(seat) && table.busy() && !table.stopped;
            let words = said[seat - 1].clone();
            let card = div().id(("gd-seat", seat)).flex().items_center().gap(px(6.)).px(px(8.)).py(px(4.)).rounded(px(8.)).border_1()
                .border_color(if turn { Theme::accent() } else { Theme::line() }).bg(Theme::bg_body())
                .child(crate::roundtable::face(seat, false))
                .child(div().flex().flex_col()
                    .child(div().flex().items_center().gap(px(4.))
                        .child(div().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(crate::roundtable::guest_colour(seat)).child(name))
                        .when(thinking, |d| d.child(ui::spinner(("gd-thinking", seat), 11., Theme::text_tertiary()))))
                    .child(div().flex().gap(px(4.)).text_size(text_px(11.))
                        .child(div().text_color(if left <= 6 && place.is_none() { Theme::warning() } else { Theme::text_secondary() }).child(count))
                        .when(away, |d| d.child(div().id(("gd-away", seat)).flex_none().text_color(Theme::warning()).child(t("掉线")).tooltip(ui::tip(t("这位玩家连不上了，代码替他出牌，回来后再交还")))))
                        .children(player.map(|player| div().max_w(px(90.)).truncate().text_color(Theme::text_tertiary()).child(player)))));
            let bubble = words.map(|(at, words)| ui::fade_in(("gd-said", at), div().max_w(px(160.)).px(px(8.)).py(px(3.)).rounded(px(8.)).bg(Theme::bg_sunken()).border_1().border_color(Theme::line()).text_size(text_px(11.)).text_color(Theme::text()).child(format!("「{}」", words))).into_any_element());
            let at = match side(seat) {
                0 => div().absolute().left_0().right_0().bottom(px(6.)).flex().justify_center().items_center().gap(px(8.)).child(card).children(bubble),
                2 => div().absolute().left_0().right_0().top(px(4.)).flex().justify_center().items_center().gap(px(8.)).child(card).children(bubble),
                3 => div().absolute().left(px(8.)).top(px(middle - 26.)).w(px(FELT_X + 40.)).flex().flex_col().items_start().gap(px(4.)).child(card).children(bubble),
                _ => div().absolute().right(px(8.)).top(px(middle - 26.)).w(px(FELT_X + 40.)).flex().flex_col().items_end().gap(px(4.)).child(card).children(bubble),
            };
            at.into_any_element()
        };
        div().relative().flex_none().w(px(width)).h(px(TABLE_H)).border_b_1().border_color(Theme::line()).bg(Theme::bg_body())
            .child(felt)
            .child(centre)
            .children((1..=4).filter_map(spot))
            .children((1..=4).map(seat_box))
    }

    /// The game's record as the viewer may see it: a heading at each hand, the trick on the table set apart.
    fn guandan_rows(&self, played: &Played, table: &Table, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let game = &played.game;
        let viewer = table.viewer();
        let mut rows = vec![];
        for (at, event) in game.log.iter().enumerate() {
            if let Some(seat) = viewer && !event.seen_by(seat) { continue }
            let private = matches!(event.seen, Seen::Seats(_));
            match &event.what {
                What::Dealt { .. } => continue,
                What::Thought { .. } if !table.thoughts || viewer.is_some() => continue,
                What::Hand { .. } => {
                    rows.push(div().id(("gd-row", at)).flex().items_center().gap(px(8.)).pt(px(10.))
                        .child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("第 {} 把", "Hand {}", event.hand)))
                        .child(div().flex_1().h(px(1.)).bg(Theme::line()))
                        .into_any_element());
                    let What::Hand { level, levels, .. } = &event.what else { continue };
                    let said = tf!("打 {}：1、3 号打到 {}，2、4 号打到 {}。", "At {}: seats 1 and 3 are at {}, 2 and 4 at {}.", rank_words(*level), rank_words(levels[0]), rank_words(levels[1]));
                    rows.push(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(said).into_any_element());
                }
                What::Played { seat, combo } => {
                    let name = if viewer == Some(*seat) || played.person == Some(*seat) { tf!("{} 号（你）", "Seat {} (you)", seat) } else { seat_name(*seat) };
                    let current = at >= game.trick;
                    rows.push(div().id(("gd-row", at)).flex().items_center().gap(px(8.)).px(px(6.)).py(px(3.)).rounded(px(6.))
                        .when(current, |d| d.bg(Theme::bg_sunken()))
                        .child(crate::roundtable::face(*seat, false))
                        .child(div().w(px(84.)).flex_none().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(crate::roundtable::guest_colour(*seat)).child(name))
                        .child(div().w(px(96.)).flex_none().text_size(text_px(12.)).text_color(if combo.kind.bomb() { Theme::danger() } else { Theme::text_secondary() }).child(combo_words(combo)))
                        .child(div().flex_1().min_w_0().flex().flex_wrap().gap(px(3.)).children(combo.cards.iter().map(|card| inline_card(*card, game.level))))
                        .into_any_element());
                }
                What::Passed { seat } => rows.push(div().id(("gd-row", at)).pl(px(34.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(line(event, viewer.filter(|own| own == seat))).into_any_element()),
                What::Said { seat, words } => {
                    rows.push(div().id(("gd-row", at)).flex().gap(px(6.)).pl(px(34.)).text_size(text_px(12.))
                        .child(div().flex_none().text_color(crate::roundtable::guest_colour(*seat)).child(seat_name(*seat)))
                        .child(div().flex_1().min_w_0().text_color(Theme::text()).child(format!("「{}」", words.trim())))
                        .into_any_element());
                }
                What::Thought { seat, .. } => {
                    rows.push(div().id(("gd-row", at)).flex().gap(px(6.)).pl(px(34.)).text_size(text_px(11.)).text_color(Theme::text_tertiary())
                        .child(div().flex_none().child(tf!("{} 号心想", "Seat {} thinks", seat)))
                        .child(div().flex_1().min_w_0().italic().child(line(event, viewer)))
                        .into_any_element());
                }
                What::Ended { team, .. } | What::Over { winner: Some(team), .. } => {
                    let won = played.person.map(|seat| guandan::team(seat) == *team);
                    let verdict = match (won, &event.what) { (Some(true), What::Over { .. }) => t("你们赢了！"), (Some(false), What::Over { .. }) => t("你们输了。"), (Some(true), _) => t("这把你们赢了。"), (Some(false), _) => t("这把输了。"), _ => "" };
                    // A hand the person played in is reviewed by the conversation beside the table (复盘).
                    let review = (played.person.is_some() && table.guest.is_none() && matches!(event.what, What::Ended { .. })).then(|| ui::ghost_button(("gd-review", event.hand), Some("sparkle"), Some(t("复盘这一把").into())).h(text_px(24.)).text_size(text_px(12.)).tooltip(ui::tip(t("把这一把的出牌和你每一次的手牌交给左边的对话，请助手分析哪几手可以出得更好"))).on_click(self.on(Cmd::Guandan(Do::Review(event.hand)), cx)));
                    rows.push(div().id(("gd-row", at)).flex().flex_col().gap(px(4.)).mt(px(6.)).p(px(10.)).rounded(px(8.)).border_1().border_color(Theme::accent())
                        .child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(format!("{} {verdict}", line(event, viewer)).trim().to_string()))
                        .children(review.map(|button| div().flex().child(button)))
                        .into_any_element());
                }
                _ => {
                    let important = matches!(event.what, What::Out { .. } | What::Wind { .. } | What::Tribute { .. } | What::Resisted { .. });
                    rows.push(div().id(("gd-row", at)).flex().items_start().gap(px(6.)).text_size(text_px(12.))
                        .text_color(if important { Theme::text() } else if private { Theme::text_tertiary() } else { Theme::text_secondary() })
                        .when(private, |d| d.child(div().pt(px(2.)).child(ui::icon("lock", 11., Theme::text_tertiary()))))
                        .child(div().flex_1().min_w_0().child(line(event, viewer)))
                        .into_any_element());
                }
            }
        }
        // Watching, every hand is open.
        if viewer.is_none() && !game.over() {
            rows.push(div().mt(px(8.)).pt(px(8.)).border_t_1().border_color(Theme::line()).flex().flex_col().gap(px(4.))
                .children((1..=4).filter(|seat| !game.holds(*seat).is_empty()).map(|seat| div().flex().items_start().gap(px(6.))
                    .child(div().w(px(46.)).flex_none().text_size(text_px(11.)).text_color(crate::roundtable::guest_colour(seat)).child(seat_name(seat)))
                    .child(div().flex_1().min_w_0().flex().flex_wrap().gap(px(3.)).children(game.holds(seat).iter().map(|card| inline_card(*card, game.level))))))
                .into_any_element());
        }
        if let Some(waiting) = self.guandan_waiting(played, table) { rows.push(div().pt(px(4.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(waiting).into_any_element()) }
        if !table.error.is_empty() && table.yours().is_none() { rows.push(ui::error_line(&table.error).into_any_element()) }
        if let Some(seated) = table.guest.as_ref() {
            if seated.closed { rows.push(ui::error_line(t("房主关掉了这张牌桌。")).into_any_element()) } else if !seated.trouble.is_empty() { rows.push(ui::error_line(&seated.trouble).into_any_element()) }
        }
        rows
    }

    /// Whether a guest's seat of this window's game is played by the code because the guest is away (or the room is
    /// closed).
    fn guandan_away(&self, played: &Played, table: &Table, seat: usize) -> bool {
        let lan_seat = played.models.get(seat - 1).is_some_and(|model| model == LAN) && table.guest.is_none() && played.person != Some(seat);
        lan_seat && table.host.as_ref().is_none_or(|host| host.away.contains(&seat))
    }

    fn guandan_waiting(&self, played: &Played, table: &Table) -> Option<String> {
        if played.game.over() || table.yours().is_some() || table.stopped || !table.error.is_empty() { return None }
        // A model deciding, or a guest (at another computer, or this one's seat seen from there).
        let mut seats: Vec<usize> = played.game.pending().iter().map(|ask| ask.seat).filter(|seat| Some(*seat) != played.person && played.models.get(seat - 1).is_some_and(|model| model != BOT) && !self.guandan_away(played, table, *seat)).collect();
        if seats.is_empty() { return None }
        seats.sort();
        seats.dedup();
        Some(tf!("在等 {} 出牌…", "Waiting for {}…", joined(seats.into_iter().map(seat_name).collect())))
    }

    /// The person's hand and what to do with it, when the game waits for the person.
    fn guandan_foot(&self, read: f32, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let table = self.lib.as_ref()?.guandan.as_ref()?;
        let played = table.played.as_ref()?;
        let person = played.person?;
        if played.game.over() { return None }
        let game = &played.game;
        let hand = game.holds(person);
        let ask = table.yours();
        let chosen = table.chosen();
        // Columns by rank, the highest first; a wild heart in a column of its own.
        let mut columns: Vec<(u8, Vec<usize>)> = Vec::new();
        for (at, card) in hand.iter().enumerate() {
            let key = if card.wild(game.level) { 0 } else { card.rank };
            match columns.iter_mut().find(|(rank, _)| *rank == key) {
                Some((_, cards)) => cards.push(at),
                None => columns.push((key, vec![at])),
            }
        }
        let cards = div().flex().flex_wrap().gap(px(4.)).children(columns.into_iter().map(|(_, places)| {
            let tall = CARD_H + CARD_STEP * (places.len() - 1) as f32;
            div().relative().w(px(CARD_W)).h(px(tall + 6.)).children(places.into_iter().enumerate().map(|(row, at)| {
                let card = hand[at];
                let picked = table.picked.contains(&at);
                let top = CARD_STEP * row as f32 + if picked { 0. } else { 6. };
                div().id(("gd-card", at)).absolute().top(px(top)).left_0().w(px(CARD_W)).h(px(CARD_H)).rounded(px(4.)).border_1()
                    .border_color(if picked { Theme::accent() } else if card.wild(game.level) { Theme::warning() } else { Theme::line_strong() })
                    .bg(if picked { Theme::accent_soft() } else { Theme::bg_body() })
                    .cursor_pointer()
                    .px(px(3.)).flex().flex_col().items_start()
                    .text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(card_colour(card))
                    // The line a card above leaves showing says the whole card: its rank and its suit.
                    .child(div().line_height(px(16.)).child(if card.joker() { if card.rank == guandan::BIG_JOKER { t("大") } else { t("小") }.to_string() } else { format!("{}{}", guandan::rank_name(card.rank), card.suit.mark()) }))
                    .when(card.joker(), |d| d.child(div().line_height(px(13.)).text_size(text_px(11.)).child(t("王"))))
                    .on_click(self.on(Cmd::Guandan(Do::Toggle(at)), cx))
            }))
        }));
        let Some(ask) = ask else {
            return Some(div().flex_none().px(px(20.)).py(px(10.)).border_t_1().border_color(Theme::line()).bg(Theme::bg_sunken()).flex().justify_center()
                .child(div().flex_none().w(px(read)).flex().flex_col().gap(px(8.))
                    .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("你的牌（{} 张）", "Your cards ({})", hand.len())))
                    .child(cards)));
        };
        let sending = table.guest.as_ref().is_some_and(|seated| seated.sending);
        let asked = match &ask.act {
            _ if sending => t("送出了，等房主那边接下…").to_string(),
            Act::Lead => t("轮到你先出：点选牌，再点出牌。").to_string(),
            Act::Follow { top, by } => tf!("{}出了 {}：压过它，或者不出。", "{} played {}: beat it, or pass.", if guandan::team(*by) == guandan::team(person) { t("对家") } else { t("对手") }, combo_words(top)),
            Act::Return { to } => tf!("{} 向你进贡了。选一张 10 或更小的牌还给他。", "{} paid you a tribute. Pick a card of 10 or lower to give back.", seat_name(*to)),
        };
        let mut buttons: Vec<AnyElement> = vec![];
        let small = |button: Stateful<Div>| button.h(text_px(26.)).text_size(text_px(12.));
        match &ask.act {
            Act::Return { .. } => {
                let ready = chosen.len() == 1;
                buttons.push(small(if ready { ui::primary_button("gd-play", t("还给他")) } else { ui::secondary_button("gd-play", t("还给他")) }).on_click(self.on(Cmd::Guandan(Do::Play(None)), cx)).into_any_element());
            }
            _ => {
                // One button for each kind the cards picked make that is allowed now.
                let mut kinds: Vec<Combo> = Vec::new();
                if !chosen.is_empty() {
                    for combo in guandan::readings(&chosen, game.level) {
                        if !kinds.iter().any(|had| had.kind == combo.kind) && game.reading(&chosen, Some(combo.kind)).is_ok() { kinds.push(combo) }
                    }
                }
                match kinds.as_slice() {
                    [] => buttons.push(small(ui::secondary_button("gd-play", t("出牌"))).opacity(0.6).into_any_element()),
                    [one] => buttons.push(small(ui::primary_button("gd-play", tf!("出 {}", "Play {}", combo_words(&game.reading(&chosen, Some(one.kind)).unwrap_or_else(|_| one.clone()))))).on_click(self.on(Cmd::Guandan(Do::Play(Some(one.kind))), cx)).into_any_element()),
                    many => for combo in many {
                        buttons.push(small(ui::primary_button(("gd-as", combo.kind as usize), tf!("作{}出", "Play as {}", t(combo.kind.label())))).on_click(self.on(Cmd::Guandan(Do::Play(Some(combo.kind))), cx)).into_any_element());
                    },
                }
                if matches!(ask.act, Act::Follow { .. }) { buttons.push(small(ui::secondary_button("gd-pass", t("不出"))).on_click(self.on(Cmd::Guandan(Do::Pass), cx)).into_any_element()) }
            }
        }
        buttons.push(small(ui::ghost_button("gd-hint", Some("sparkle"), Some(t("提示").into()))).on_click(self.on(Cmd::Guandan(Do::Hint), cx)).into_any_element());
        if !table.picked.is_empty() { buttons.push(small(ui::ghost_button("gd-clear", None, Some(t("清空").into()))).on_click(self.on(Cmd::Guandan(Do::Clear), cx)).into_any_element()) }
        let field = (!matches!(ask.act, Act::Return { .. })).then(|| div().w(px(220.)).flex_none().child(ui::field_up_to("gd-say", 40., &table.say, window, cx)));
        Some(div().flex_none().px(px(20.)).py(px(10.)).border_t_1().border_color(Theme::line()).bg(Theme::bg_sunken()).flex().justify_center()
            .child(div().flex_none().w(px(read)).flex().flex_col().gap(px(8.))
                .child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::warning()).child(asked))
                .child(cards)
                .child(div().flex().flex_wrap().items_center().gap(px(6.)).children(buttons).children(field))
                .when(!table.error.is_empty(), |d| d.child(ui::error_line(&table.error)))))
    }

    /// Whether a library's conversation can take `/掼蛋`: where it can take `/狼人杀`.
    pub(crate) fn guandan_here(&self, talk: Talk) -> bool {
        self.werewolf_here(talk)
    }
}

/// What a seat did on the trick, as it lies on the table: the play, or the pass, by where it is in the log.
#[derive(Clone, Debug)]
enum Spot {
    Played(usize, Combo),
    Passed(usize),
}

/// The table as it stands in the hand being played: in front of each seat what it did on the trick, and what it said
/// on it. A trick won stays on the table until the next is begun, so the play that took it is seen.
fn on_table(game: &Game) -> ([Option<Spot>; 4], [Option<(usize, String)>; 4]) {
    let mut spots: [Option<Spot>; 4] = Default::default();
    let mut said: [Option<(usize, String)>; 4] = Default::default();
    let (mut top, mut passed, mut out): (Option<usize>, Vec<usize>, Vec<usize>) = (None, Vec::new(), Vec::new());
    let mut won = false;
    for (at, event) in game.log.iter().enumerate().filter(|(_, event)| event.hand == game.hand) {
        // A trick begun anew clears the table: with what the leader says, or its play.
        let begin = |won: &mut bool, spots: &mut [Option<Spot>; 4], said: &mut [Option<(usize, String)>; 4]| if std::mem::take(won) { *spots = Default::default(); *said = Default::default() };
        match &event.what {
            What::Said { seat, words } => {
                begin(&mut won, &mut spots, &mut said);
                said[seat - 1] = Some((at, words.trim().to_string()));
            }
            What::Played { seat, combo } => {
                begin(&mut won, &mut spots, &mut said);
                spots[seat - 1] = Some(Spot::Played(at, combo.clone()));
                (top, passed) = (Some(*seat), Vec::new());
            }
            What::Passed { seat } => {
                spots[seat - 1] = Some(Spot::Passed(at));
                passed.push(*seat);
                // As `Game::passed` has it: all still in but the one who played passed on it.
                if let Some(by) = top && (1..=4).filter(|other| *other != by && !out.contains(other) && !passed.contains(other)).count() == 0 { (top, passed, won) = (None, Vec::new(), true) }
            }
            What::Out { seat, .. } => out.push(*seat),
            _ => {}
        }
    }
    (spots, said)
}

/// A card lying on the table.
fn mini_card(card: Card, level: u8) -> Div {
    div().flex_none().w(px(MINI_W)).h(px(MINI_H)).rounded(px(3.)).border_1().border_color(if card.wild(level) { Theme::warning() } else { Theme::line_strong() }).bg(Theme::bg_body())
        .px(px(2.)).text_size(text_px(10.)).font_weight(FontWeight::MEDIUM).text_color(card_colour(card))
        .child(if card.joker() { if card.rank == guandan::BIG_JOKER { t("大王") } else { t("小王") }.to_string() } else { format!("{}{}", guandan::rank_name(card.rank), card.suit.mark()) })
}

fn card_colour(card: Card) -> Hsla {
    if card.rank == guandan::BIG_JOKER || (!card.joker() && card.suit.red()) { Theme::danger() } else { Theme::text() }
}

/// A card in a line of the record: its suit and rank in its colour, the wild hearts marked.
fn inline_card(card: Card, level: u8) -> Div {
    div().px(px(3.)).rounded(px(3.)).border_1().border_color(if card.wild(level) { Theme::warning() } else { Theme::line() })
        .text_size(text_px(12.)).text_color(card_colour(card)).child(card_words(card))
}
