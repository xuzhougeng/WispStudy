//! 狼人杀: the rules of the game as a machine, with no model in it.
//!
//! The host of a game is not a model: who is dealt what, what happens in the night, how a vote is counted and who has
//! won are all decided here, so a game can be played through by scripted players in a test, and the players a window
//! seats (models, or the person) only ever choose among what the rules allow (`Ask::options`).
//!
//! A game (`Game`) is a record that says what it waits for (`pending`: every decision that can be made now, by whom,
//! among what) and takes each one (`answer`), checking it against the rules and going on as far as it can without
//! another. The night's decisions are asked together where they do not wait on each other: the guard, the seer and
//! the wolves at once, the wolves one after another (each sees what the earlier ones said), the witch once the wolves
//! are done. A day is the living speaking in turn from a seat drawn by lot, then all of them voting at once; a tie is
//! spoken over again by those tied (PK) and voted on by the rest, and a second tie exiles nobody.
//!
//! Everything that happens is an `Event` with who may see it (`Seen`): the whole table, some seats, or no seat (the
//! record's own, for the replay). `view` is what one seat knows, and a player is handed nothing else. What a player
//! thinks and does not say (`Answer::thought`) is kept as an event only that seat sees.
//!
//! The rules (`Rules::standard`): 6 to 12 players; a third of them wolves; the seer and the witch, the hunter from 7,
//! the guard from 10, the rest villagers. The wolves bite whom most of them named, a tie going to the one named last;
//! passing is a name too (空刀). The witch has one antidote and one poison, uses at most one a night, is told who was
//! bitten only while the antidote is unused, and cannot save herself. The guard does not guard the same seat two
//! nights running; a seat both guarded and saved dies (同守同救). The hunter shoots when he dies, unless poisoned.
//! Last words are for the dead of the first night, of every day, and for whoever the hunter shot. The village wins
//! when no wolf is left, which is asked first; the wolves when no villager or no god is left (屠边, `Win::Edge`) or no
//! good player at all (屠城, `Win::City`). A game still going after `Rules::days` nights ends with no winner.
//!
//! What a model at the table is told and asked, and how its answer is read and held to the rules, is `play`.
//!
//! Left out: the sheriff, a wolf giving himself up, the idiot and other roles.
//!
//! In more detail (this mode is hidden, so what a maintainer needs is kept here and not in `docs/dev/`):
//!
//! - `Rules::standard(n)`: 6 to 12 players, `n / 3` wolves, the seer and the witch, the hunter from 7, the guard from
//!   10, the rest villagers; `Win::Edge` (屠边: no villager or no god left) or `Win::City` (屠城: no good player left);
//!   `days` nights before a game ends with no winner. `Game::new` deals by lot from a seed (`roll`, splitmix64 kept in
//!   the record, so a game is the same from the same seed), `Game::seated` in the order written.
//! - `pending()` is every decision that can be made now (`Ask`: the seat, the `Act`, the seats it may pick, whether it
//!   may pass) and `answer(seat, Answer)` takes one: checked against the rules (an error is a sentence for the player,
//!   to ask again with), then `go_on` moves through every stage that waits for nobody. `Answer` is one shape for every
//!   act (`pick`, `words`, `save`, `thought`), each reading what it needs, so a model is given one JSON object to fill.
//! - A night asks the guard, the seer and the first wolf at once; the wolves one after another, each seeing what the
//!   earlier ones said and named; the witch once they are done (`Act::Brew` says whom she was told was bitten, only
//!   while the antidote is unused). The pack bites whom most named, passing counted as a name, a tie to the one named
//!   last. A seat guarded and saved dies (同守同救); the guard does not guard one seat two nights running; the witch cannot
//!   save herself and uses one potion a night.
//! - At daybreak the dead are said without how (`Dawn`; how is `Died`, seen by nobody). Then `Stage::Due`: last words
//!   (the first night's dead, every day's, whoever the hunter shot) and the hunter's shot (unless poisoned), one after
//!   another. A day is every living seat speaking in turn from a seat drawn by lot, then all voting at once, the votes
//!   told together; a tie is spoken over by those tied and voted on by the rest, and a second tie exiles nobody. The
//!   village's win is asked before the wolves'.
//! - Everything is an `Event` with who sees it (`Seen::All`, `Seats`, `Nobody`); `view(seat)` is what a seat knows and
//!   the only thing a player is to be handed; `Event::line` says it in a sentence. A wolf's word to the pack is seen by
//!   the pack, a check by the seer, what a player thinks (`Answer::thought`) by that seat alone, not even its pack.
//!
//! Models at the table (`werewolf/play.rs`): a seat is one model, asked one decision at a time. `system` is who it is
//! (its seat and role, what its side wants, a line of what its role may keep to itself) and the rules of the roles
//! dealt; it is the same for the seat all game. `prompt` is the seat's `view` as lines, in the order things happened,
//! then who is alive, then the decision with the seats it may pick and the JSON to fill (`thought` first, then `words`
//! and `pick` or `save` as the act needs). `read` takes a seat as a number, as words with a number in them (「3号」) or
//! `null`. `decide` holds each answer against the rules on a copy of the game; one that does not pass is asked again in
//! the same talk (the reply, then the reason), and after `TRIES` the seat gets `least` (passing, or the first seat
//! offered), said in `Decided::fell_back`. A model's own failure is the caller's.
//!
//! What a seat is handed only grows at its end: a seat's next request starts with the whole of its last one but for the
//! line of who is alive and the question, so a service that caches by prefix reads most of it from there. That was
//! measured, the other way (the table's events first, the seat's own after) was not: it rewrites the middle of the
//! request whenever something only the seat saw comes. Measured with `werewolf_probe` (`crates/net/examples`) in
//! December 2026, nine players, 屠边, five games: one with `deepseek/deepseek-flash` in every seat (45 decisions, all
//! first time, 59% of the input read from the cache, 379 s), four with `deepseek/deepseek-flash`,
//! `kimi/k3.1-pro-highspeed`, `closeai/gemini-4-neon` and `grok/grok-4.7` taking the seats in turn (209 decisions: one
//! asked again, by DeepSeek, one not answered by the service; cached 63–68% DeepSeek, 57–72% Kimi, 37–47% Grok, 0%
//! Gemini through its proxy; 9 to 26 minutes a game, Kimi about 45 s a request). The village won three, the wolves two.
//! The play was the game's: a seer checked a wolf on the first night and claimed it the first day, a wolf voted out its
//! own pack mate to look good, wolves claimed the seer with a false check and had the true one exiled on day 1, a witch
//! read the pack from a dead wolf's last words and poisoned the last of them. Claude and Codex were not reachable
//! through the gateway that day.
//!
//! A speech and last words are asked with what they stand on beside the words (`Stand`: `claim`, the role the words
//! claim; `check`, a check they report, `{seat, wolf}`; `aim`, the one seat they go after), read in the forms models
//! write them (`play::stand`: a role in either language, a verdict as a flag or as 查杀 / 金水) and held only against the
//! table (other seats of the game, `Game::answer`), never against the truth: a wolf claims the seer as the words do.
//! They are kept on `What::Said` for the window's stage (查杀！, 对跳！, 点名) and are not in what another seat is told
//! (`Event::line`), so the seats play on the words as before. Measured with `werewolf_probe` in December 2026, six
//! players, three games on each side with the same seeds, `deepseek/deepseek-flash`, `codex/gpt-6-luna` and
//! `kimi/kimi-for-coding-highspeed` in turn: every decision held the first time on both sides (67 before, 71 after);
//! the cache read 54 → 50% for DeepSeek, 71 → 70% GPT, 58 → 58% Kimi; of 26 speeches 19 marked a claim, 6 a check and
//! 23 an aim, and each mark said what its words said (a true seer's 查杀 and the wolf's counter-claim with a 查杀 back, a
//! 金水, a witch owning up).
//!
//! A speech the person typed is read for the same by rules (`play::stand_in`): a claim in so many words (我是预言家, 我跳女巫,
//! 我是5号村民, I'm the seer; not 我不是), a check only from a seat that claims the seer in it or before (anyone else naming a
//! 金水 repeats someone's; 4号给我查杀 is a check on the speaker), the seat it goes after by what it votes for (its last word
//! on it), then one it calls a wolf, then one it suspects in its own name; seats in figures or 三号. Held against what
//! the models marked of their own 26 speeches in the measurement above, the rules read the same claim in 25, the same
//! check in all 26, and the same seat in 21, and the five others they left unmarked: a mark missed, none made up.
//!
//! Left out: the sheriff, a wolf giving himself up, the idiot and other roles, and wolves talking more than once a
//! night.

pub mod lan;
pub mod play;

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const LEAST_PLAYERS: usize = 6;
pub const MOST_PLAYERS: usize = 12;
/// Nights a game goes to before it ends with no winner.
pub const DAYS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Wolf,
    Villager,
    Seer,
    Witch,
    Hunter,
    Guard,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Wolf => "狼人",
            Role::Villager => "村民",
            Role::Seer => "预言家",
            Role::Witch => "女巫",
            Role::Hunter => "猎人",
            Role::Guard => "守卫",
        }
    }

    pub fn side(self) -> Side {
        if self == Role::Wolf { Side::Wolves } else { Side::Village }
    }

    /// 神: a good role with a power.
    pub fn god(self) -> bool {
        !matches!(self, Role::Wolf | Role::Villager)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Wolves,
    Village,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Side::Wolves => "狼人阵营",
            Side::Village => "好人阵营",
        }
    }
}

/// When the wolves have won.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Win {
    /// 屠边: no villager left, or no god.
    #[default]
    Edge,
    /// 屠城: no good player left.
    City,
}

/// What a game is played with, set before it is dealt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// The roles dealt, one a player.
    pub roles: Vec<Role>,
    pub win: Win,
    pub days: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Rules::standard(9)
    }
}

impl Rules {
    /// The usual table of `players` (held to 6 to 12).
    pub fn standard(players: usize) -> Rules {
        let players = players.clamp(LEAST_PLAYERS, MOST_PLAYERS);
        let mut roles = vec![Role::Wolf; players / 3];
        roles.extend([Role::Seer, Role::Witch]);
        if players >= 7 { roles.push(Role::Hunter) }
        if players >= 10 { roles.push(Role::Guard) }
        roles.resize(players, Role::Villager);
        Rules { roles, win: Win::Edge, days: DAYS }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cause {
    Bitten,
    Poisoned,
    Exiled,
    Shot,
}

impl Cause {
    pub fn label(self) -> &'static str {
        match self {
            Cause::Bitten => "被狼人杀害",
            Cause::Poisoned => "被毒死",
            Cause::Exiled => "被放逐",
            Cause::Shot => "被猎人带走",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    pub role: Role,
    pub alive: bool,
    /// The night or day it died on, and how.
    pub death: Option<(usize, Cause)>,
}

/// Who may see an event: seats are numbered from 1, as the players call them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Seen {
    All,
    Seats(Vec<usize>),
    /// The record's own: no player is told.
    Nobody,
}

/// What a player says by day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Talk,
    Pk,
    Words,
}

impl How {
    pub fn label(self) -> &'static str {
        match self {
            How::Talk => "发言",
            How::Pk => "PK 发言",
            How::Words => "遗言",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum What {
    Dealt { role: Role },
    Pack { wolves: Vec<usize> },
    Night,
    Guarded { target: Option<usize> },
    /// A wolf's word to the pack and whom it would bite.
    Bite { seat: usize, target: Option<usize>, words: String },
    /// Whom the pack bit.
    Bitten { target: Option<usize> },
    /// What the witch is told of it.
    Victim { target: Option<usize> },
    Brewed { saved: Option<usize>, poisoned: Option<usize> },
    Checked { target: usize, wolf: bool },
    /// The dead of the night, said at daybreak without how.
    Dawn { dead: Vec<usize> },
    Died { seat: usize, role: Role, cause: Cause },
    /// A speech, and what it says it stands on (`Stand`), as the speaker marked it.
    Said {
        seat: usize,
        words: String,
        how: How,
        #[serde(default, skip_serializing_if = "Stand::is_empty")]
        stand: Stand,
    },
    /// Every vote at once, voter and whom (none: abstained), by the voter's seat.
    Votes { votes: Vec<(usize, Option<usize>)>, pk: bool },
    Tied { seats: Vec<usize> },
    Exiled { seat: Option<usize> },
    Shot { by: usize, target: Option<usize> },
    Thought { seat: usize, words: String },
    Over { winner: Option<Side>, roles: Vec<Role> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// The night it happened in, or the day after it.
    pub day: usize,
    pub seen: Seen,
    pub what: What,
}

impl Event {
    pub fn seen_by(&self, seat: usize) -> bool {
        match &self.seen {
            Seen::All => true,
            Seen::Seats(seats) => seats.contains(&seat),
            Seen::Nobody => false,
        }
    }

    /// The event in a sentence, as the seats that see it are told it.
    pub fn line(&self) -> String {
        match &self.what {
            What::Dealt { role } => format!("你的身份是{}。", role.label()),
            What::Pack { wolves } => format!("狼人是：{}。", seats_in_words(wolves)),
            What::Night => format!("第 {} 夜，天黑请闭眼。", self.day),
            What::Guarded { target } => target.map_or("你今晚没有守护任何人。".into(), |target| format!("你守护了 {target} 号。")),
            What::Bite { seat, target, words } => {
                let aim = target.map_or("空刀".to_string(), |target| format!("想刀 {target} 号"));
                if words.trim().is_empty() { format!("{seat} 号狼人{aim}。") } else { format!("{seat} 号狼人：{}（{aim}）", words.trim()) }
            }
            What::Bitten { target } => target.map_or("狼队今晚空刀。".into(), |target| format!("狼队今晚刀了 {target} 号。")),
            What::Victim { target } => target.map_or("今晚没有人被刀。".into(), |target| format!("今晚 {target} 号被刀了。")),
            What::Brewed { saved, poisoned } => match (saved, poisoned) {
                (Some(saved), _) => format!("你用解药救了 {saved} 号。"),
                (_, Some(poisoned)) => format!("你用毒药毒了 {poisoned} 号。"),
                _ => "你今晚没有用药。".into(),
            },
            What::Checked { target, wolf } => format!("你查验了 {target} 号：{}。", if *wolf { "狼人" } else { "好人" }),
            What::Dawn { dead } => if dead.is_empty() { "天亮了，昨晚是平安夜。".into() } else { format!("天亮了，昨晚 {} 死亡。", seats_in_words(dead)) },
            What::Died { seat, role, cause } => format!("{seat} 号（{}）{}。", role.label(), cause.label()),
            What::Said { seat, words, how, .. } => format!("{seat} 号{}：{}", how.label(), words.trim()),
            What::Votes { votes, pk } => {
                let votes = votes.iter().map(|(voter, target)| target.map_or(format!("{voter} 号弃票"), |target| format!("{voter} 号→{target} 号"))).collect::<Vec<_>>();
                format!("{}：{}。", if *pk { "PK 投票" } else { "投票" }, votes.join("，"))
            }
            What::Tied { seats } => format!("{} 平票，进入 PK。", seats_in_words(seats)),
            What::Exiled { seat } => seat.map_or("没有人被放逐。".into(), |seat| format!("{seat} 号被放逐。")),
            What::Shot { by, target } => target.map_or(format!("{by} 号猎人没有开枪。"), |target| format!("{by} 号是猎人，开枪带走了 {target} 号。")),
            What::Thought { words, .. } => format!("（你心里想：{}）", words.trim()),
            What::Over { winner, roles } => {
                let roles = roles.iter().enumerate().map(|(n, role)| format!("{} 号{}", n + 1, role.label())).collect::<Vec<_>>();
                format!("游戏结束，{}。身份：{}。", winner.map_or("没有胜者".to_string(), |winner| format!("{}获胜", winner.label())), roles.join("，"))
            }
        }
    }
}

/// Seats as they are said: 「3 号、7 号」.
pub fn seats_in_words(seats: &[usize]) -> String {
    if seats.is_empty() { return "无".into() }
    seats.iter().map(|seat| format!("{seat} 号")).collect::<Vec<_>>().join("、")
}

/// A decision the game waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "camelCase")]
pub enum Act {
    Guard,
    Bite,
    Check,
    /// The witch: whom she was told was bitten (only while the antidote is unused), whether she may save them, and
    /// whether she has the poison (`Ask::options` are whom she may poison).
    Brew { victim: Option<usize>, antidote: bool, poison: bool },
    Shoot,
    Talk { pk: bool },
    Words,
    Vote { pk: bool },
}

impl Act {
    /// Whether the act is choosing a seat (`Answer::pick`) rather than saying something.
    fn picks(&self) -> bool {
        !matches!(self, Act::Talk { .. } | Act::Words)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub seat: usize,
    pub act: Act,
    /// The seats that may be picked.
    pub options: Vec<usize>,
    /// Whether picking nobody is allowed (to abstain, pass, hold the gun).
    pub may_pass: bool,
}

/// What a player decides, one shape for every act: each reads what it needs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    /// The seat chosen: guarded, bitten, checked, poisoned, shot, voted for.
    pub pick: Option<usize>,
    /// What is said: a speech, last words, a wolf's word to the pack.
    pub words: String,
    /// The witch uses the antidote.
    pub save: bool,
    /// What the player thinks and does not say: only that seat sees it.
    pub thought: String,
    /// What a speech or last words say they stand on; read only for those.
    #[serde(flatten)]
    pub stand: Stand,
}

/// What a speech says it stands on, as the speaker marks it beside its words: the role it claims, a check it reports,
/// the one seat it goes after. Nothing of it is held against the truth (a wolf claims the seer and reports a false
/// check as the words do), only against the table: the seats named are other seats in the game. It is the shape of the
/// speech for whoever shows the game (查杀, 对跳, 点名), never something a player is told: the others read the words.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stand {
    pub claim: Option<Role>,
    pub check: Option<Check>,
    pub aim: Option<usize>,
}

/// A check a speech reports: whom, and whether as a wolf (查杀) or good (金水).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub seat: usize,
    pub wolf: bool,
}

impl Stand {
    pub fn is_empty(&self) -> bool {
        *self == Stand::default()
    }
}

impl Answer {
    pub fn pick(seat: usize) -> Answer {
        Answer { pick: Some(seat), ..Answer::default() }
    }

    pub fn pass() -> Answer {
        Answer::default()
    }

    pub fn say(words: &str) -> Answer {
        Answer { words: words.into(), ..Answer::default() }
    }

    pub fn rescue() -> Answer {
        Answer { save: true, ..Answer::default() }
    }
}

/// What follows a death before the game goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Due {
    Words(usize),
    Shot(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Then {
    Day,
    Night,
}

/// Where the game is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum Stage {
    Night,
    /// Last words and the hunter's shot, one after another, then the day or the night.
    Due { queue: VecDeque<Due>, then: Then },
    /// Speeches in `order`, `at` the next; `pk` when only those tied speak.
    Talk { order: Vec<usize>, at: usize, pk: bool },
    Vote { among: Vec<usize>, voters: Vec<usize>, votes: Vec<(usize, Option<usize>)>, pk: bool },
    Over { winner: Option<Side> },
}

/// What has been decided in the night so far.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Night {
    /// The guard has guarded (`guarded`, nobody when none).
    guarding: bool,
    guarded: Option<usize>,
    checked: bool,
    bites: Vec<(usize, Option<usize>)>,
    /// Every wolf has named one, and whom the pack bit (`victim`).
    bitten: bool,
    victim: Option<usize>,
    brewed: bool,
    saved: bool,
    poisoned: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub rules: Rules,
    /// Seat 1 first.
    pub seats: Vec<Seat>,
    /// The night now, or the day after it, counted from 1.
    pub day: usize,
    pub stage: Stage,
    pub log: Vec<Event>,
    night: Night,
    antidote: bool,
    poison: bool,
    /// Whom the guard guarded the night before.
    guarded: Option<usize>,
    /// The lot drawn from (`roll`), so a game is the same from the same seed.
    lot: u64,
}

/// A game as a library keeps it: the game, and who plays each seat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Played {
    pub id: String,
    pub created_at: String,
    pub game: Game,
    /// The model of each seat, seat 1 first: a profile's id, empty for the conversation's.
    pub models: Vec<String>,
    /// What each seat's model was called when the game was dealt.
    pub titles: Vec<String>,
    /// The person's seat, when the person plays.
    pub person: Option<usize>,
}

impl Default for Game {
    fn default() -> Self {
        Game::empty(Rules::default(), 0)
    }
}

impl Game {
    /// The roles of `rules` dealt by lot.
    pub fn new(rules: Rules, seed: u64) -> Game {
        let mut game = Game::empty(rules, seed);
        let mut roles = game.rules.roles.clone();
        for top in (1..roles.len()).rev() {
            let other = game.below(top + 1);
            roles.swap(top, other);
        }
        game.sit(roles);
        game
    }

    /// The roles of `rules` in seat order, as they are written.
    pub fn seated(rules: Rules, seed: u64) -> Game {
        let mut game = Game::empty(rules, seed);
        let roles = game.rules.roles.clone();
        game.sit(roles);
        game
    }

    fn empty(rules: Rules, seed: u64) -> Game {
        Game { rules, seats: Vec::new(), day: 0, stage: Stage::Night, log: Vec::new(), night: Night::default(), antidote: true, poison: true, guarded: None, lot: seed }
    }

    fn sit(&mut self, roles: Vec<Role>) {
        self.seats = roles.into_iter().map(|role| Seat { role, alive: true, death: None }).collect();
        for seat in 1..=self.seats.len() {
            let role = self.role(seat);
            self.tell(Seen::Seats(vec![seat]), What::Dealt { role });
        }
        let pack = self.pack();
        self.tell(Seen::Seats(pack.clone()), What::Pack { wolves: pack });
        if !self.settle() { self.nightfall() }
    }

    pub fn role(&self, seat: usize) -> Role {
        self.seats[seat - 1].role
    }

    pub fn alive(&self, seat: usize) -> bool {
        self.seats.get(seat.wrapping_sub(1)).is_some_and(|seat| seat.alive)
    }

    pub fn living(&self) -> Vec<usize> {
        (1..=self.seats.len()).filter(|&seat| self.alive(seat)).collect()
    }

    pub fn over(&self) -> bool {
        matches!(self.stage, Stage::Over { .. })
    }

    pub fn winner(&self) -> Option<Side> {
        match self.stage {
            Stage::Over { winner } => winner,
            _ => None,
        }
    }

    /// What `seat` knows: the events it was there to see, in order.
    pub fn view(&self, seat: usize) -> impl Iterator<Item = &Event> {
        self.log.iter().filter(move |event| event.seen_by(seat))
    }

    /// Every wolf's seat, living or dead.
    pub fn pack(&self) -> Vec<usize> {
        (1..=self.seats.len()).filter(|&seat| self.role(seat) == Role::Wolf).collect()
    }

    /// The living seat of a role, the first when there are more.
    fn holder(&self, role: Role) -> Option<usize> {
        self.living().into_iter().find(|&seat| self.role(seat) == role)
    }

    fn witch(&self) -> Option<usize> {
        self.holder(Role::Witch).filter(|_| self.antidote || self.poison)
    }

    fn next_wolf(&self) -> Option<usize> {
        self.living().into_iter().find(|&seat| self.role(seat) == Role::Wolf && !self.night.bites.iter().any(|(wolf, _)| *wolf == seat))
    }

    fn tell(&mut self, seen: Seen, what: What) {
        self.log.push(Event { day: self.day, seen, what });
    }

    /// splitmix64: a lot that needs no crate and is kept with the game.
    fn roll(&mut self) -> u64 {
        self.lot = self.lot.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.lot;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, most: usize) -> usize {
        (self.roll() % most.max(1) as u64) as usize
    }

    /// Every decision that can be made now.
    pub fn pending(&self) -> Vec<Ask> {
        let living = self.living();
        let others = |seat: usize| living.iter().copied().filter(|&other| other != seat).collect::<Vec<_>>();
        match &self.stage {
            Stage::Night => {
                let mut asks = Vec::new();
                if let Some(guard) = self.holder(Role::Guard) && !self.night.guarding {
                    asks.push(Ask { seat: guard, act: Act::Guard, options: living.iter().copied().filter(|&seat| Some(seat) != self.guarded).collect(), may_pass: true });
                }
                if let Some(seer) = self.holder(Role::Seer) && !self.night.checked {
                    asks.push(Ask { seat: seer, act: Act::Check, options: others(seer), may_pass: false });
                }
                if !self.night.bitten {
                    if let Some(wolf) = self.next_wolf() { asks.push(Ask { seat: wolf, act: Act::Bite, options: living.clone(), may_pass: true }) }
                } else if let Some(witch) = self.witch() && !self.night.brewed {
                    let victim = self.night.victim;
                    let act = Act::Brew { victim: victim.filter(|_| self.antidote), antidote: self.antidote && victim.is_some_and(|victim| victim != witch), poison: self.poison };
                    asks.push(Ask { seat: witch, act, options: if self.poison { others(witch) } else { Vec::new() }, may_pass: true });
                }
                asks
            }
            Stage::Due { queue, .. } => match queue.front() {
                Some(Due::Words(seat)) => vec![Ask { seat: *seat, act: Act::Words, options: Vec::new(), may_pass: true }],
                Some(Due::Shot(seat)) => vec![Ask { seat: *seat, act: Act::Shoot, options: others(*seat), may_pass: true }],
                None => Vec::new(),
            },
            Stage::Talk { order, at, pk } => order.get(*at).map(|&seat| Ask { seat, act: Act::Talk { pk: *pk }, options: Vec::new(), may_pass: true }).into_iter().collect(),
            Stage::Vote { among, voters, votes, pk } => voters.iter().filter(|voter| !votes.iter().any(|(was, _)| was == *voter)).map(|&seat| Ask { seat, act: Act::Vote { pk: *pk }, options: among.clone(), may_pass: true }).collect(),
            Stage::Over { .. } => Vec::new(),
        }
    }

    /// `seat` decides what it was asked: checked against the rules (an error is a sentence for the player, to ask
    /// again with), then the game goes on as far as it can.
    pub fn answer(&mut self, seat: usize, answer: Answer) -> Result<(), String> {
        let Some(ask) = self.pending().into_iter().find(|ask| ask.seat == seat) else { return Err(format!("现在不是 {seat} 号行动的时候。")) };
        if let Act::Brew { antidote, poison, .. } = ask.act {
            if answer.save && !antidote { return Err("今晚不能用解药：解药已用过，或今晚没有人被刀，或被刀的是你自己。".into()) }
            if answer.save && answer.pick.is_some() { return Err("一晚只能用一瓶药。".into()) }
            if answer.pick.is_some() && !poison { return Err("毒药已经用过了。".into()) }
        }
        if ask.act.picks() {
            match answer.pick {
                Some(target) if !ask.options.contains(&target) => return Err(format!("不能选 {target} 号：可选的是 {}。", seats_in_words(&ask.options))),
                None if !ask.may_pass => return Err(format!("这一步必须选一名玩家：可选的是 {}。", seats_in_words(&ask.options))),
                _ => {}
            }
        }
        // A speech names other seats of the table, or none.
        let stand = if matches!(ask.act, Act::Talk { .. } | Act::Words) { answer.stand.clone() } else { Stand::default() };
        for named in stand.check.map(|check| check.seat).into_iter().chain(stand.aim) {
            if named == seat || !(1..=self.seats.len()).contains(&named) { return Err(format!("check 和 aim 只能写别人的座位号（1 到 {}，不含你自己的 {seat} 号），没有就写 null。", self.seats.len())) }
        }
        if !answer.thought.trim().is_empty() { self.tell(Seen::Seats(vec![seat]), What::Thought { seat, words: answer.thought.trim().into() }) }
        let words = answer.words.trim().to_string();
        match ask.act {
            Act::Guard => {
                self.night.guarding = true;
                self.night.guarded = answer.pick;
                self.tell(Seen::Seats(vec![seat]), What::Guarded { target: answer.pick });
            }
            Act::Check => if let Some(target) = answer.pick {
                self.night.checked = true;
                let wolf = self.role(target) == Role::Wolf;
                self.tell(Seen::Seats(vec![seat]), What::Checked { target, wolf });
            },
            Act::Bite => {
                self.night.bites.push((seat, answer.pick));
                let pack = self.pack();
                self.tell(Seen::Seats(pack), What::Bite { seat, target: answer.pick, words });
                if self.next_wolf().is_none() { self.bitten() }
            }
            Act::Brew { .. } => {
                self.night.brewed = true;
                if answer.save { self.antidote = false; self.night.saved = true }
                if let Some(target) = answer.pick { self.poison = false; self.night.poisoned = Some(target) }
                let saved = self.night.victim.filter(|_| answer.save);
                self.tell(Seen::Seats(vec![seat]), What::Brewed { saved, poisoned: answer.pick });
            }
            Act::Shoot => self.shoot(seat, answer.pick),
            Act::Words => {
                self.tell(Seen::All, What::Said { seat, words, how: How::Words, stand });
                if let Stage::Due { queue, .. } = &mut self.stage { queue.pop_front(); }
            }
            Act::Talk { pk } => {
                self.tell(Seen::All, What::Said { seat, words, how: if pk { How::Pk } else { How::Talk }, stand });
                if let Stage::Talk { at, .. } = &mut self.stage { *at += 1 }
            }
            Act::Vote { .. } => if let Stage::Vote { votes, .. } = &mut self.stage { votes.push((seat, answer.pick)) },
        }
        self.go_on();
        Ok(())
    }

    /// Moves on from every stage that waits for nobody.
    fn go_on(&mut self) {
        while self.pending().is_empty() {
            match self.stage.clone() {
                Stage::Night => self.dawn(),
                Stage::Due { then: Then::Day, .. } => self.daybreak(),
                Stage::Due { then: Then::Night, .. } => self.nightfall(),
                Stage::Talk { order, pk, .. } => self.polls(order, pk),
                Stage::Vote { among, votes, pk, .. } => self.count(among, votes, pk),
                Stage::Over { .. } => return,
            }
        }
    }

    /// Every wolf has named one: the pack bites whom most named, a tie to the one named last.
    fn bitten(&mut self) {
        let mut named: Vec<(Option<usize>, usize, usize)> = Vec::new();
        for (at, (_, target)) in self.night.bites.iter().enumerate() {
            match named.iter_mut().find(|(was, ..)| was == target) {
                Some(entry) => { entry.1 += 1; entry.2 = at }
                None => named.push((*target, 1, at)),
            }
        }
        let victim = named.iter().max_by_key(|(_, times, last)| (*times, *last)).and_then(|(target, ..)| *target);
        self.night.bitten = true;
        self.night.victim = victim;
        let pack = self.pack();
        self.tell(Seen::Seats(pack), What::Bitten { target: victim });
        if let Some(witch) = self.witch() && self.antidote { self.tell(Seen::Seats(vec![witch]), What::Victim { target: victim }) }
    }

    fn dawn(&mut self) {
        let night = std::mem::take(&mut self.night);
        let guarded = night.guarded;
        self.guarded = guarded;
        let mut dead = Vec::new();
        if let Some(target) = night.poisoned { dead.push((target, Cause::Poisoned)) }
        if let Some(target) = night.victim && (guarded == Some(target)) == night.saved && !dead.iter().any(|(seat, _)| *seat == target) { dead.push((target, Cause::Bitten)) }
        dead.sort_by_key(|(seat, _)| *seat);
        self.tell(Seen::All, What::Dawn { dead: dead.iter().map(|(seat, _)| *seat).collect() });
        for &(seat, cause) in &dead { self.kill(seat, cause) }
        if self.settle() { return }
        let mut queue = VecDeque::new();
        for (seat, cause) in dead {
            if self.day == 1 { queue.push_back(Due::Words(seat)) }
            if self.role(seat) == Role::Hunter && cause != Cause::Poisoned { queue.push_back(Due::Shot(seat)) }
        }
        self.stage = Stage::Due { queue, then: Then::Day };
    }

    fn kill(&mut self, seat: usize, cause: Cause) {
        let day = self.day;
        let held = &mut self.seats[seat - 1];
        held.alive = false;
        held.death = Some((day, cause));
        let role = held.role;
        self.tell(Seen::Nobody, What::Died { seat, role, cause });
    }

    /// Ends the game when a side has won.
    fn settle(&mut self) -> bool {
        let count = |living: bool, wanted: &dyn Fn(Role) -> bool| self.seats.iter().filter(|seat| (!living || seat.alive) && wanted(seat.role)).count();
        let villager = |role: Role| role == Role::Villager;
        let wolves = count(true, &|role| role == Role::Wolf);
        let fallen = |wanted: &dyn Fn(Role) -> bool| count(false, wanted) > 0 && count(true, wanted) == 0;
        let winner = if wolves == 0 {
            Some(Side::Village)
        } else {
            let won = match self.rules.win {
                Win::Edge => fallen(&villager) || fallen(&Role::god),
                Win::City => count(true, &|role| role.side() == Side::Village) == 0,
            };
            won.then_some(Side::Wolves)
        };
        if winner.is_some() { self.end(winner) }
        winner.is_some()
    }

    fn end(&mut self, winner: Option<Side>) {
        self.stage = Stage::Over { winner };
        let roles = self.seats.iter().map(|seat| seat.role).collect();
        self.tell(Seen::All, What::Over { winner, roles });
    }

    fn nightfall(&mut self) {
        if self.day >= self.rules.days { return self.end(None) }
        self.day += 1;
        self.night = Night::default();
        self.stage = Stage::Night;
        self.tell(Seen::All, What::Night);
    }

    /// The living speak in turn, from a seat drawn by lot.
    fn daybreak(&mut self) {
        let living = self.living();
        let first = self.below(living.len());
        let order = living[first..].iter().chain(&living[..first]).copied().collect();
        self.stage = Stage::Talk { order, at: 0, pk: false };
    }

    fn polls(&mut self, spoke: Vec<usize>, pk: bool) {
        let living = self.living();
        let (among, voters) = if pk { (spoke.clone(), living.into_iter().filter(|seat| !spoke.contains(seat)).collect()) } else { (living.clone(), living) };
        self.stage = Stage::Vote { among, voters, votes: Vec::new(), pk };
    }

    fn count(&mut self, among: Vec<usize>, mut votes: Vec<(usize, Option<usize>)>, pk: bool) {
        votes.sort();
        let tally = among.iter().map(|&seat| (seat, votes.iter().filter(|(_, target)| *target == Some(seat)).count())).collect::<Vec<_>>();
        self.tell(Seen::All, What::Votes { votes, pk });
        let most = tally.iter().map(|(_, times)| *times).max().unwrap_or(0);
        let tied = tally.iter().filter(|(_, times)| most > 0 && *times == most).map(|(seat, _)| *seat).collect::<Vec<_>>();
        match tied.as_slice() {
            [seat] => self.exile(Some(*seat)),
            [_, _, ..] if !pk => {
                self.tell(Seen::All, What::Tied { seats: tied.clone() });
                self.stage = Stage::Talk { order: tied, at: 0, pk: true };
            }
            _ => self.exile(None),
        }
    }

    fn exile(&mut self, seat: Option<usize>) {
        self.tell(Seen::All, What::Exiled { seat });
        let Some(seat) = seat else { return self.nightfall() };
        self.kill(seat, Cause::Exiled);
        if self.settle() { return }
        let mut queue = VecDeque::from([Due::Words(seat)]);
        if self.role(seat) == Role::Hunter { queue.push_back(Due::Shot(seat)) }
        self.stage = Stage::Due { queue, then: Then::Night };
    }

    fn shoot(&mut self, by: usize, target: Option<usize>) {
        if let Stage::Due { queue, .. } = &mut self.stage { queue.pop_front(); }
        let Some(target) = target else { return self.tell(Seen::Nobody, What::Shot { by, target: None }) };
        self.tell(Seen::All, What::Shot { by, target: Some(target) });
        self.kill(target, Cause::Shot);
        if self.settle() { return }
        let hunter = self.role(target) == Role::Hunter;
        if let Stage::Due { queue, .. } = &mut self.stage {
            if hunter { queue.push_front(Due::Shot(target)) }
            queue.push_front(Due::Words(target));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table in seat order: W wolf, V villager, S seer, X witch, H hunter, G guard.
    fn table(roles: &str, win: Win) -> Game {
        let roles = roles.chars().map(|letter| match letter {
            'W' => Role::Wolf,
            'S' => Role::Seer,
            'X' => Role::Witch,
            'H' => Role::Hunter,
            'G' => Role::Guard,
            _ => Role::Villager,
        }).collect();
        Game::seated(Rules { roles, win, days: DAYS }, 1)
    }

    /// Seats 1–3 wolves, 4 seer, 5 witch, 6 hunter, 7 guard, 8–10 villagers.
    fn ten() -> Game {
        table("WWWSXHGVVV", Win::Edge)
    }

    fn ask(game: &Game, seat: usize) -> Ask {
        game.pending().into_iter().find(|ask| ask.seat == seat).unwrap_or_else(|| panic!("{seat} 号没有被问到：{:?}", game.pending()))
    }

    /// Plays a night through: the guard guards `guard`, the seer checks `check`, every wolf names `bite`, the witch does `brew`.
    fn night(game: &mut Game, guard: Option<usize>, check: usize, bite: Option<usize>, brew: Answer) {
        while matches!(game.stage, Stage::Night) {
            let ask = game.pending()[0].clone();
            let answer = match ask.act {
                Act::Guard => Answer { pick: guard, ..Answer::default() },
                Act::Check => Answer::pick(check),
                Act::Bite => Answer { pick: bite, words: "就他了".into(), ..Answer::default() },
                Act::Brew { .. } => brew.clone(),
                _ => unreachable!(),
            };
            game.answer(ask.seat, answer).unwrap();
        }
    }

    /// Plays on to the next night or the end: everyone speaks, votes as `vote` says, the hunter holds his gun.
    fn day(game: &mut Game, vote: impl Fn(usize) -> Option<usize>) {
        while !matches!(game.stage, Stage::Night | Stage::Over { .. }) {
            let ask = game.pending()[0].clone();
            let answer = match ask.act {
                Act::Vote { .. } => Answer { pick: vote(ask.seat), ..Answer::default() },
                Act::Shoot => Answer::pass(),
                _ => Answer::say("我是好人。"),
            };
            game.answer(ask.seat, answer).unwrap();
        }
    }

    fn last(game: &Game, wanted: impl Fn(&What) -> bool) -> Option<&What> {
        game.log.iter().rev().map(|event| &event.what).find(|what| wanted(what))
    }

    #[test]
    fn the_usual_tables() {
        for players in LEAST_PLAYERS..=MOST_PLAYERS {
            let roles = Rules::standard(players).roles;
            let of = |role| roles.iter().filter(|&&had| had == role).count();
            assert_eq!(roles.len(), players);
            assert_eq!(of(Role::Wolf), players / 3);
            assert_eq!((of(Role::Seer), of(Role::Witch)), (1, 1));
            assert_eq!(of(Role::Hunter), usize::from(players >= 7));
            assert_eq!(of(Role::Guard), usize::from(players >= 10));
        }
        assert_eq!(Rules::standard(3).roles.len(), LEAST_PLAYERS);
    }

    #[test]
    fn the_deal_is_the_seeds() {
        let deal = |seed| Game::new(Rules::standard(9), seed).seats.iter().map(|seat| seat.role).collect::<Vec<_>>();
        assert_eq!(deal(7), deal(7));
        assert!((1..20).any(|seed| deal(seed) != deal(0)));
        let mut dealt = deal(3);
        let mut rules = Rules::standard(9).roles;
        dealt.sort_by_key(|role| role.label());
        rules.sort_by_key(|role| role.label());
        assert_eq!(dealt, rules);
    }

    #[test]
    fn the_night_asks_the_guard_the_seer_and_the_wolves_in_turn() {
        let mut game = ten();
        let asked = game.pending().iter().map(|ask| (ask.seat, ask.act.clone())).collect::<Vec<_>>();
        assert_eq!(asked, vec![(7, Act::Guard), (4, Act::Check), (1, Act::Bite)]);
        game.answer(1, Answer { pick: Some(8), words: "刀 8 号".into(), ..Answer::default() }).unwrap();
        assert_eq!(ask(&game, 2).act, Act::Bite);
        assert!(game.view(2).any(|event| matches!(&event.what, What::Bite { seat: 1, words, .. } if words == "刀 8 号")));
        assert!(!game.view(8).any(|event| matches!(event.what, What::Bite { .. })));
        game.answer(2, Answer::pick(9)).unwrap();
        game.answer(3, Answer::pick(9)).unwrap();
        assert!(game.view(5).any(|event| event.what == What::Victim { target: Some(9) }));
        assert_eq!(ask(&game, 5).act, Act::Brew { victim: Some(9), antidote: true, poison: true });
        assert!(game.answer(8, Answer::pass()).is_err());
    }

    #[test]
    fn the_wolves_bite_whom_most_named_a_tie_to_the_last() {
        let mut game = ten();
        game.answer(1, Answer::pick(8)).unwrap();
        game.answer(2, Answer::pick(9)).unwrap();
        game.answer(3, Answer::pass()).unwrap();
        assert_eq!(last(&game, |what| matches!(what, What::Bitten { .. })), Some(&What::Bitten { target: None }));
        let mut game = ten();
        for wolf in 1..=3 { game.answer(wolf, Answer::pick(if wolf == 1 { 10 } else { 8 })).unwrap() }
        assert_eq!(last(&game, |what| matches!(what, What::Bitten { .. })), Some(&What::Bitten { target: Some(8) }));
    }

    #[test]
    fn a_guarded_seat_lives_and_one_guarded_and_saved_dies() {
        let mut game = ten();
        night(&mut game, Some(8), 1, Some(8), Answer::pass());
        assert!(game.alive(8));
        assert_eq!(last(&game, |what| matches!(what, What::Dawn { .. })), Some(&What::Dawn { dead: vec![] }));
        assert!(matches!(game.stage, Stage::Talk { pk: false, .. }));
        let mut game = ten();
        night(&mut game, Some(8), 1, Some(8), Answer::rescue());
        assert!(!game.alive(8));
        assert_eq!(game.seats[7].death, Some((1, Cause::Bitten)));
        assert_eq!(game.pending()[0].act, Act::Words);
    }

    #[test]
    fn the_witch_saves_another_once_and_one_potion_a_night() {
        let mut game = ten();
        night(&mut game, None, 1, Some(5), Answer::pass());
        assert!(!game.alive(5), "she cannot save herself");
        let mut game = ten();
        let mut tried = game.clone();
        tried.answer(1, Answer::pick(5)).unwrap();
        tried.answer(2, Answer::pick(5)).unwrap();
        tried.answer(3, Answer::pick(5)).unwrap();
        assert!(tried.answer(5, Answer::rescue()).is_err());
        game.answer(1, Answer::pick(8)).unwrap();
        game.answer(2, Answer::pick(8)).unwrap();
        game.answer(3, Answer::pick(8)).unwrap();
        assert!(game.answer(5, Answer { pick: Some(1), save: true, ..Answer::default() }).is_err());
        night(&mut game, None, 1, None, Answer::rescue());
        assert!(game.alive(8));
        day(&mut game, |_| None);
        assert_eq!(game.day, 2);
        night(&mut game, None, 2, Some(9), Answer::pass());
        assert!(!game.alive(9));
        assert!(!game.log.iter().any(|event| event.day == 2 && matches!(event.what, What::Victim { .. })), "the antidote used, she is not told");
    }

    #[test]
    fn the_hunter_shoots_unless_poisoned() {
        let mut game = ten();
        night(&mut game, None, 1, None, Answer::pick(6));
        assert_eq!(game.seats[5].death, Some((1, Cause::Poisoned)));
        assert_eq!(game.pending()[0].act, Act::Words);
        game.answer(6, Answer::say("我是猎人，被毒了。")).unwrap();
        assert!(matches!(game.stage, Stage::Talk { .. }));
        let mut game = ten();
        night(&mut game, None, 1, Some(6), Answer::pass());
        game.answer(6, Answer::say("我开枪了。")).unwrap();
        assert_eq!(ask(&game, 6).act, Act::Shoot);
        game.answer(6, Answer::pick(1)).unwrap();
        assert!(!game.alive(1));
        assert!(game.view(10).any(|event| event.what == What::Shot { by: 6, target: Some(1) }));
        assert_eq!(ask(&game, 1).act, Act::Words, "whoever he shot has last words");
    }

    #[test]
    fn the_guard_does_not_guard_one_seat_two_nights_running() {
        let mut game = ten();
        night(&mut game, Some(8), 1, None, Answer::pass());
        day(&mut game, |_| None);
        let guard = ask(&game, 7);
        assert!(!guard.options.contains(&8) && guard.options.contains(&9));
        assert!(game.answer(7, Answer::pick(8)).is_err());
    }

    #[test]
    fn a_tie_is_spoken_over_and_a_second_one_exiles_nobody() {
        let mut game = ten();
        night(&mut game, Some(8), 1, Some(8), Answer::pass());
        let split = |seat: usize| Some(if seat <= 4 || seat == 10 { 9 } else { 10 });
        while !matches!(game.stage, Stage::Vote { .. }) { let seat = game.pending()[0].seat; game.answer(seat, Answer::say("……")).unwrap() }
        for seat in game.living() { game.answer(seat, Answer { pick: split(seat), ..Answer::default() }).unwrap() }
        assert_eq!(last(&game, |what| matches!(what, What::Tied { .. })), Some(&What::Tied { seats: vec![9, 10] }));
        assert_eq!(game.pending()[0].act, Act::Talk { pk: true });
        game.answer(9, Answer::say("不是我")).unwrap();
        game.answer(10, Answer::say("也不是我")).unwrap();
        let voters = game.pending().iter().map(|ask| ask.seat).collect::<Vec<_>>();
        assert_eq!(voters, (1..=8).collect::<Vec<_>>());
        assert!(game.answer(1, Answer::pick(3)).is_err(), "only those tied");
        for seat in 1..=8 { game.answer(seat, Answer { pick: split(seat), ..Answer::default() }).unwrap() }
        assert_eq!(last(&game, |what| matches!(what, What::Exiled { .. })), Some(&What::Exiled { seat: None }));
        assert_eq!((game.day, game.stage.clone()), (2, Stage::Night));
    }

    #[test]
    fn one_exiled_has_last_words_then_night() {
        let mut game = ten();
        night(&mut game, Some(8), 1, Some(8), Answer::pass());
        while !matches!(game.stage, Stage::Vote { .. }) { let seat = game.pending()[0].seat; game.answer(seat, Answer::say("……")).unwrap() }
        for seat in game.living() { game.answer(seat, Answer::pick(if seat == 2 { 3 } else { 2 })).unwrap() }
        assert_eq!(game.seats[1].death, Some((1, Cause::Exiled)));
        assert_eq!(ask(&game, 2).act, Act::Words);
        game.answer(2, Answer::say("好吧")).unwrap();
        assert_eq!((game.day, game.stage.clone()), (2, Stage::Night));
    }

    #[test]
    fn a_seat_sees_only_what_it_was_there_for() {
        let mut game = ten();
        game.answer(1, Answer { pick: Some(4), thought: "先刀预言家".into(), ..Answer::default() }).unwrap();
        game.answer(4, Answer::pick(1)).unwrap();
        let villager = game.view(8).map(|event| event.what.clone()).collect::<Vec<_>>();
        assert!(villager.iter().all(|what| matches!(what, What::Dealt { role: Role::Villager } | What::Night)), "{villager:?}");
        assert!(game.view(1).any(|event| matches!(event.what, What::Thought { .. })));
        assert!(!game.view(2).any(|event| matches!(event.what, What::Thought { .. })), "not even the pack");
        assert!(game.view(2).any(|event| event.what == What::Pack { wolves: vec![1, 2, 3] }));
        assert!(game.view(4).any(|event| event.what == What::Checked { target: 1, wolf: true }));
        assert_eq!(game.view(4).last().unwrap().line(), "你查验了 1 号：狼人。");
    }

    #[test]
    fn the_answers_are_held_to_the_rules() {
        let mut game = ten();
        assert!(game.answer(4, Answer::pass()).is_err(), "the seer must check");
        assert!(game.answer(4, Answer::pick(4)).is_err(), "not himself");
        assert!(game.answer(2, Answer::pick(8)).is_err(), "not the second wolf's turn");
        assert!(game.answer(1, Answer::pick(11)).is_err());
        assert!(game.answer(1, Answer::pick(4)).is_ok());
    }

    #[test]
    fn who_wins() {
        let mut edge = table("WSVV", Win::Edge);
        night(&mut edge, None, 1, Some(2), Answer::pass());
        assert_eq!(edge.winner(), Some(Side::Wolves), "no god left");
        let mut city = table("WSVV", Win::City);
        night(&mut city, None, 1, Some(2), Answer::pass());
        assert!(!city.over());
        day(&mut city, |seat| Some(if seat == 3 { 4 } else { 3 }));
        night(&mut city, None, 1, Some(4), Answer::pass());
        assert_eq!(city.winner(), Some(Side::Wolves), "no good player left");
        let mut village = table("WSVV", Win::Edge);
        night(&mut village, None, 1, None, Answer::pass());
        day(&mut village, |_| Some(1));
        assert_eq!(village.winner(), Some(Side::Village));
        assert!(village.view(3).last().unwrap().line().starts_with("游戏结束，好人阵营获胜。身份：1 号狼人"));
        let mut long = Game::seated(Rules { days: 1, ..Rules::standard(9) }, 1);
        night(&mut long, None, 1, None, Answer::pass());
        day(&mut long, |_| None);
        assert!(long.over() && long.winner().is_none());
    }

    #[test]
    fn games_of_any_choices_end() {
        for seed in 0..300u64 {
            let mut game = Game::new(Rules { win: if seed % 2 == 0 { Win::Edge } else { Win::City }, ..Rules::standard(6 + seed as usize % 7) }, seed);
            let mut lot = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
            let mut draw = |most: usize| { lot ^= lot << 13; lot ^= lot >> 7; lot ^= lot << 17; (lot % most as u64) as usize };
            let mut steps = 0;
            while let Some(ask) = game.pending().first().cloned() {
                assert!(matches!(ask.act, Act::Words | Act::Shoot) || game.alive(ask.seat), "seed {seed}: {ask:?}");
                assert!(ask.act != Act::Shoot || game.role(ask.seat) == Role::Hunter);
                assert!(ask.options.iter().all(|&seat| game.alive(seat)));
                let pick = if ask.options.is_empty() || (ask.may_pass && draw(5) == 0) { None } else { Some(ask.options[draw(ask.options.len())]) };
                let save = matches!(ask.act, Act::Brew { antidote: true, .. }) && pick.is_none() && draw(2) == 0;
                game.answer(ask.seat, Answer { pick, save, words: "……".into(), ..Answer::default() }).unwrap_or_else(|error| panic!("seed {seed}: {error} {ask:?}"));
                if steps == 25 { assert_eq!(serde_json::from_str::<Game>(&serde_json::to_string(&game).unwrap()).unwrap(), game) }
                steps += 1;
                assert!(steps < 5_000, "seed {seed} does not end");
            }
            assert!(game.over(), "seed {seed} waits for nobody and is not over");
            assert!(game.day <= DAYS);
        }
    }
}
