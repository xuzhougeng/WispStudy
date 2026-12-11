//! 掼蛋: the rules of the card game as a machine, with no model in it.
//!
//! Four players in two teams, partners sitting across (seats 1 and 3, 2 and 4), play two packs of cards, 27 each, and
//! try to be rid of them first. As in `werewolf`, the dealer is code: what is dealt, which plays are allowed, who
//! leads, the tribute and how far a team goes up are decided here, so a game is played through by scripted players in
//! a test, and the players a window seats (the code player of `bot`, models through `play`, or the person) only
//! choose what to play.
//!
//! A game (`Game`) says what it waits for (`pending`: one seat to play or pass, or the seats that owe a card back
//! after the tribute) and takes each answer (`answer`), checking it against the rules (an error is a sentence for the
//! player) and going on: the turn passes, a trick is won when all the others passed, a hand ends, the next is dealt.
//!
//! The rules:
//! - Each team has a level (级), from 2 up; a hand is played at the level of the team that won the last one (2 at
//!   first). The level's rank (级牌) is above the ace and below the jokers. Its two hearts (红桃级牌) are wild (逢人配):
//!   either stands for any card but a joker.
//! - Plays (`Kind`): a single, a pair, three of a kind, three with a pair (三带二, by the three), a straight of five
//!   (顺子), three pairs in a row (三连对), two threes in a row (钢板). In a row the ranks are in their own order, the
//!   level's among them, the ace high or low (A2345, 10JQKA; AA2233, QQKKAA; AAA222, KKKAAA), no joker. A play is
//!   beaten by a higher one of the same kind and size, or by a bomb: four to ten of a rank, a straight flush, the four
//!   jokers. Bombs go 4 < 5 < straight flush < 6 < … < 10 < four jokers, those of one size by their rank.
//! - The first lead of a game is drawn by lot. A trick is won by the last play the others all passed on; its player
//!   leads next. One who went out on it hands the lead to the partner (接风).
//! - A hand ends when one team has both players out, or three are out. The team of the first out (头游) goes up 3
//!   levels when the partner came second, 2 when third, 1 when last. A game played to a level is won by the team that
//!   wins a hand played at that level of its own with the partner not last (`Goal`).
//! - Before every hand but the first, the losers pay tribute (进贡): the last out gives the first out the highest card
//!   it holds but a wild one; when both losers came last (双下) both give, the higher card to the first out. The
//!   receiver gives back a card of 10 or lower (还贡). A loser, or the two of 双下, holding both big jokers pays none
//!   (抗贡). The one who paid the higher tribute leads; when none was paid, the first out.
//!
//! Left out: three failed tries at A sending a team back to 2, and talk between partners beyond a line in the open.
//!
//! In more detail (this mode is hidden, so what a maintainer needs is kept here and not in `docs/dev/`):
//!
//! - Two packs, 27 cards a seat, partners across (1 and 3, 2 and 4). A `Card` is a rank (2–14, 15 and 16 the jokers)
//!   and a suit; `Card::read` takes a card as people and models write it (「♠10」「红桃A」「H10」「7♦」「小王」「BJ」), serde writes it
//!   as its name. Each team has a level; a hand is played at the level of the team that won the last one, its rank
//!   between the ace and the jokers (`power`), its two hearts wild (逢人配: any card but a joker).
//! - `readings(cards, level)` is every way a set of cards is one play (`Combo`: kind, rank to compare by, `face` to
//!   name it by), the strongest first, the wild cards filling what is missing. A run's ranks are in their own order,
//!   the ace high or low; bombs go by `Combo::class` (4 < 5 < straight flush < 6 … < 10 < four jokers), then rank.
//!   `plays(hand, level)` is every play a hand holds, each once by kind, size and rank, its cards chosen plainly (the
//!   rank's own cards first, wild ones only for what is missing; a plain straight not all of one suit, `mixed`, or it
//!   would only be offered as a flush); `beating` those that beat a play. `match_cards` matches what a player wrote to
//!   the hand: the card, else one of its rank that is not wild, else a wild one.
//! - `Game::pending()` is what the game waits for (`Ask`: a seat and `Act::Lead`, `Follow { top, by }` or `Return { to
//!   }`), `answer(seat, Answer)` takes it: the cards (none to pass), the kind when they read more than one way (two
//!   wild cards and two pairs in a row are a tube or a plate), a line said at the table and a thought for the seat
//!   alone. A trick is won by the last play all the others passed on; one who went out on it hands the lead to the
//!   partner (接风, `What::Wind`). `Game::trick` is where the trick on the table began in the log.
//! - A hand ends when a team is out or three are (`hand_done`); the first out's team goes up 3, 2 or 1 by the partner's
//!   place, and wins the game (`Goal::To`) in a hand played at the goal at its own level with the partner not last;
//!   `Goal::One` is one hand. Before every hand but the first the losers pay tribute (`deal`): the last out, or both
//!   losers after 双下, give their highest card but a wild one, the higher to the first out; the receiver gives back one
//!   of 10 or lower (`Stage::Return`); losers holding both big jokers pay none (抗贡). The one who paid the higher
//!   tribute leads, the first out when none was paid. `MOST_HANDS` ends a game that goes on by the levels reached.
//!
//! The code player (`guandan/bot.rs`): `choose` leads the play that costs the hand least (`cost`: its rank, less two
//! for each card it sheds, more for each group it breaks, a bomb's most, and each wild heart or joker it spends), goes
//! out when the whole hand is one play, lets a partner's play stand, beats an opponent with the cheapest play that does
//! unless that play is dear (it breaks a bomb, spends a wild heart or a joker, or is the level's rank or above) while
//! the opponent is far from the end and the play is below the ace, and bombs only when the opponent has 10 cards or
//! fewer or its own hand 8, or to stop a play above the ace while its hand is half gone. A bomb is never bombed for its
//! own sake: the first build did, and one trick burned eight bombs in a row
//! (`it_keeps_its_level_cards_and_bombs_while_the_opponent_is_far_from_the_end`). It gives back the lowest lone card of
//! 10 or lower. It plays the seats a window gives it, is 提示 for the person, and decides for a model whose answers did
//! not hold. A game of four code players to 6 ends for every seed tried (`a_game_of_code_players_ends`).
//!
//! Models at the table (`guandan/play.rs`), as 狼人杀's: `system` is the seat, its partner and the rules, the same all
//! game; `prompt` is what the seat saw of this hand in order (earlier hands in a line each), then the cards each seat
//! has left, its hand grouped by rank from the highest (the wild hearts and the level's rank named), then the question:
//! following a play, every play of its hand that beats it, the lowest first (`OFFERED`), bombs apart; leading, the
//! lowest few of each kind it holds. A model reads its hand well enough and finds what beats a play badly, so it
//! chooses among what the rules found. `read` takes the cards as a list or a string, 「不出」 or `[]` for a pass; `decide`
//! holds the answer against the rules on a copy of the game, asks once more with the reason, and then has the code
//! player decide (`Decided::fell_back`). Within a hand a seat's request only grows at its end
//! (`what_a_seat_is_asked_grows_at_its_end_within_a_hand`).
//!
//! Measured with `guandan_probe` (`crates/net/examples`) in December 2026: `deepseek/deepseek-flash` in seats 1 and 3
//! against the code player in 2 and 4, two games of one hand (seeds 11, 12). 85 decisions by the model, every one held
//! the first time; 73% of its input read from the cache; 16 s a request, 6 to 7 minutes a hand. Its thoughts were the
//! game's (it let its partner's plays stand, kept its bombs for when an opponent was near the end, took the lead back
//! with the level's pair when an opponent had four cards left), and the code player still won both hands, the second a
//! 双下 after a run of bombs in which each of the model's (four 3s, 5s, 7s) was beaten by a bigger one.
//!
//! Left out: three failed tries at A sending a team back to 2, partners signalling beyond a line said in the open,
//! choosing each seat's model by hand.

pub mod bot;
pub mod lan;
pub mod play;
pub mod review;

use serde::{Deserialize, Serialize};

/// Hands a game goes to before it ends by the levels the teams reached.
pub const MOST_HANDS: usize = 40;
/// Cards each player is dealt.
pub const HAND: usize = 27;
pub const SMALL_JOKER: u8 = 15;
pub const BIG_JOKER: u8 = 16;
/// The ace, the highest level.
pub const ACE: u8 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Suit {
    Spades,
    Hearts,
    Clubs,
    Diamonds,
}

pub const SUITS: [Suit; 4] = [Suit::Spades, Suit::Hearts, Suit::Clubs, Suit::Diamonds];

impl Suit {
    pub fn mark(self) -> char {
        match self {
            Suit::Spades => '♠',
            Suit::Hearts => '♥',
            Suit::Clubs => '♣',
            Suit::Diamonds => '♦',
        }
    }

    pub fn red(self) -> bool {
        matches!(self, Suit::Hearts | Suit::Diamonds)
    }
}

/// A card: its rank (2 to 14, the ace; 15 the small joker, 16 the big one) and suit (a joker's is spades, unread).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Card {
    pub rank: u8,
    pub suit: Suit,
}

/// A rank as it is written: 2 to 10, J, Q, K, A, 小王, 大王.
pub fn rank_name(rank: u8) -> String {
    match rank {
        11 => "J".into(),
        12 => "Q".into(),
        13 => "K".into(),
        1 | 14 => "A".into(),
        SMALL_JOKER => "小王".into(),
        BIG_JOKER => "大王".into(),
        rank => rank.to_string(),
    }
}

impl Card {
    pub fn new(rank: u8, suit: Suit) -> Card {
        Card { rank, suit: if rank >= SMALL_JOKER { Suit::Spades } else { suit } }
    }

    pub fn joker(self) -> bool {
        self.rank >= SMALL_JOKER
    }

    /// A heart of the level's rank: it stands for any card but a joker.
    pub fn wild(self, level: u8) -> bool {
        self.rank == level && self.suit == Suit::Hearts
    }

    /// How high it is as a single: the level's rank above the ace, the jokers above it.
    pub fn power(self, level: u8) -> u8 {
        power(self.rank, level)
    }

    pub fn name(self) -> String {
        if self.joker() { rank_name(self.rank) } else { format!("{}{}", self.suit.mark(), rank_name(self.rank)) }
    }

    /// A card as a player writes it: 「♠10」「红桃A」「H10」「小王」「BJ」; the suit may be left out (`None`).
    pub fn read(words: &str) -> Option<(u8, Option<Suit>)> {
        let words = words.trim().replace(' ', "");
        let upper = words.to_uppercase();
        if ["小王", "小鬼", "SJ", "LJ", "JOKER", "小JOKER", "BLACKJOKER"].contains(&upper.as_str()) { return Some((SMALL_JOKER, None)) }
        if ["大王", "大鬼", "BJ", "RJ", "大JOKER", "REDJOKER"].contains(&upper.as_str()) { return Some((BIG_JOKER, None)) }
        let marks: [(&str, Suit); 16] = [("♠", Suit::Spades), ("♥", Suit::Hearts), ("♣", Suit::Clubs), ("♦", Suit::Diamonds), ("♤", Suit::Spades), ("♡", Suit::Hearts), ("♧", Suit::Clubs), ("♢", Suit::Diamonds), ("黑桃", Suit::Spades), ("红桃", Suit::Hearts), ("梅花", Suit::Clubs), ("方块", Suit::Diamonds), ("方片", Suit::Diamonds), ("红心", Suit::Hearts), ("草花", Suit::Clubs), ("黑心", Suit::Spades)];
        let mut suit = None;
        let mut rest = upper.as_str();
        for (mark, which) in marks {
            if let Some(after) = rest.strip_prefix(mark) { suit = Some(which); rest = after; break }
            if let Some(before) = rest.strip_suffix(mark) { suit = Some(which); rest = before; break }
        }
        if suit.is_none() && rest.chars().count() >= 2 {
            let first = rest.chars().next().unwrap_or(' ');
            let letter = match first { 'S' => Some(Suit::Spades), 'H' => Some(Suit::Hearts), 'C' => Some(Suit::Clubs), 'D' => Some(Suit::Diamonds), _ => None };
            if letter.is_some() { suit = letter; rest = &rest[1..] }
        }
        let rank = match rest {
            "J" => 11,
            "Q" => 12,
            "K" => 13,
            "A" | "1" => 14,
            "T" => 10,
            number => number.parse::<u8>().ok().filter(|rank| (2..=10).contains(rank))?,
        };
        Some((rank, suit))
    }
}

/// How high a rank is as a single, a pair, three or a bomb.
pub fn power(rank: u8, level: u8) -> u8 {
    match rank {
        BIG_JOKER => 18,
        SMALL_JOKER => 17,
        rank if rank == level => 16,
        rank => rank,
    }
}

impl Serialize for Card {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for Card {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Card, D::Error> {
        let words = String::deserialize(deserializer)?;
        let (rank, suit) = Card::read(&words).ok_or_else(|| serde::de::Error::custom(format!("不是一张牌：{words}")))?;
        Ok(Card::new(rank, suit.unwrap_or(Suit::Spades)))
    }
}

/// Cards as they are written, in a row.
pub fn cards_in_words(cards: &[Card]) -> String {
    cards.iter().map(|card| card.name()).collect::<Vec<_>>().join(" ")
}

/// Cards from the highest down, as a hand is held: by power, then suit.
pub fn sort_hand(cards: &mut [Card], level: u8) {
    cards.sort_by(|a, b| b.power(level).cmp(&a.power(level)).then(a.suit.cmp(&b.suit)));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Single,
    Pair,
    Trips,
    FullHouse,
    Straight,
    Tube,
    Plate,
    Bomb,
    StraightFlush,
    Jokers,
}

pub const KINDS: [Kind; 10] = [Kind::Single, Kind::Pair, Kind::Trips, Kind::FullHouse, Kind::Straight, Kind::Tube, Kind::Plate, Kind::Bomb, Kind::StraightFlush, Kind::Jokers];

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Single => "单张",
            Kind::Pair => "对子",
            Kind::Trips => "三张",
            Kind::FullHouse => "三带二",
            Kind::Straight => "顺子",
            Kind::Tube => "三连对",
            Kind::Plate => "钢板",
            Kind::Bomb => "炸弹",
            Kind::StraightFlush => "同花顺",
            Kind::Jokers => "四大天王",
        }
    }

    /// A kind as a player names it.
    pub fn read(words: &str) -> Option<Kind> {
        let words = words.trim();
        let aliases: [(&str, Kind); 14] = [("单", Kind::Single), ("木板", Kind::Tube), ("连对", Kind::Tube), ("二连三", Kind::Plate), ("飞机", Kind::Plate), ("葫芦", Kind::FullHouse), ("天王炸", Kind::Jokers), ("王炸", Kind::Jokers), ("四王", Kind::Jokers), ("同花", Kind::StraightFlush), ("炸", Kind::Bomb), ("对", Kind::Pair), ("三条", Kind::Trips), ("顺", Kind::Straight)];
        KINDS.iter().copied().find(|kind| kind.label() == words || format!("{kind:?}").eq_ignore_ascii_case(words))
            .or_else(|| aliases.iter().find(|(alias, _)| words == *alias).map(|(_, kind)| *kind))
            .or_else(|| KINDS.iter().copied().find(|kind| words.contains(kind.label())))
    }

    pub fn bomb(self) -> bool {
        matches!(self, Kind::Bomb | Kind::StraightFlush | Kind::Jokers)
    }
}

/// A play: its cards, its kind and how high it is (`rank`: the power of a single, pair, three, three with a pair or
/// bomb; the top of a run in the ranks' own order, the ace low counting as 1), and the rank it is named by (`face`:
/// that of the single, pair, three or bomb, the three of three with a pair, the top of a run).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Combo {
    pub kind: Kind,
    pub rank: u8,
    #[serde(default)]
    pub face: u8,
    pub cards: Vec<Card>,
}

impl Combo {
    /// Among bombs: 4 < 5 < straight flush < 6 < … < 10 < four jokers; 0 for what is no bomb.
    pub fn class(&self) -> u8 {
        match self.kind {
            Kind::Bomb if self.cards.len() <= 5 => self.cards.len() as u8 - 3,
            Kind::StraightFlush => 3,
            Kind::Bomb => self.cards.len() as u8 - 2,
            Kind::Jokers => 20,
            _ => 0,
        }
    }

    pub fn beats(&self, other: &Combo) -> bool {
        let (mine, theirs) = (self.class(), other.class());
        if mine > 0 || theirs > 0 { return (mine, self.rank) > (theirs, other.rank) }
        self.kind == other.kind && self.cards.len() == other.cards.len() && self.rank > other.rank
    }

    /// The play in words: 「三带二 7」「顺子 10–A」.
    pub fn line(&self) -> String {
        let rank = |rank: u8| rank_name(rank);
        let high = match self.kind {
            Kind::Single | Kind::Pair | Kind::Trips | Kind::FullHouse | Kind::Bomb => rank(self.face),
            Kind::Straight | Kind::StraightFlush => format!("{}–{}", rank(self.face - 4), rank(self.face)),
            Kind::Tube => format!("{}–{}", rank(self.face - 2), rank(self.face)),
            Kind::Plate => format!("{}–{}", rank(self.face - 1), rank(self.face)),
            Kind::Jokers => String::new(),
        };
        let size = if self.kind == Kind::Bomb { format!("{} 张", self.cards.len()) } else { String::new() };
        [self.kind.label().to_string(), size, high].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
    }
}

/// How many of each rank, by rank (index 0 and 1 unused).
fn counts(cards: &[Card]) -> [usize; 17] {
    let mut counts = [0; 17];
    for card in cards { counts[card.rank as usize] += 1 }
    counts
}

/// The ranks of a run starting at `low` (1 the ace low), `long` of them; none past the ace.
fn run(low: u8, long: u8) -> Option<Vec<u8>> {
    let top = low + long - 1;
    (top <= ACE).then(|| (low..=top).map(|rank| if rank == 1 { ACE } else { rank }).collect())
}

/// Every way the cards can be read as one play at `level`, the strongest first.
pub fn readings(cards: &[Card], level: u8) -> Vec<Combo> {
    let wild = cards.iter().filter(|card| card.wild(level)).count();
    let plain: Vec<Card> = cards.iter().copied().filter(|card| !card.wild(level)).collect();
    let have = counts(&plain);
    let n = cards.len();
    let mut found = Vec::new();
    let mut push = |kind: Kind, rank: u8, face: u8| found.push(Combo { kind, rank, face, cards: cards.to_vec() });
    // Whether the plain cards are exactly what `need` asks for, the wild ones making up the rest (never a joker).
    let fits = |need: &[(u8, usize)]| {
        let mut short = 0;
        for rank in 2..=BIG_JOKER {
            let wanted = need.iter().filter(|(had, _)| *had == rank).map(|(_, count)| *count).sum::<usize>();
            if have[rank as usize] > wanted { return false }
            let missing = wanted - have[rank as usize];
            if missing > 0 && rank >= SMALL_JOKER { return false }
            short += missing;
        }
        short == wild
    };
    // A rank all the cards are of, a wild one standing for it; the level's when all are wild.
    let one_rank = |size: usize| -> Option<u8> {
        let ranks: Vec<u8> = (2..=BIG_JOKER).filter(|rank| have[*rank as usize] > 0).collect();
        match ranks.as_slice() {
            [] => Some(level),
            [rank] if *rank < SMALL_JOKER || (wild == 0 && have[*rank as usize] == size) => Some(*rank),
            _ => None,
        }
    };
    match n {
        0 => {}
        1 => push(Kind::Single, cards[0].power(level), cards[0].rank),
        2 => if let Some(rank) = one_rank(2) { push(Kind::Pair, power(rank, level), rank) },
        3 => if let Some(rank) = one_rank(3).filter(|rank| *rank < SMALL_JOKER) { push(Kind::Trips, power(rank, level), rank) },
        _ => {}
    }
    if n == 4 && have[SMALL_JOKER as usize] == 2 && have[BIG_JOKER as usize] == 2 { push(Kind::Jokers, 30, BIG_JOKER) }
    if (4..=10).contains(&n) && let Some(rank) = one_rank(n).filter(|rank| *rank < SMALL_JOKER) { push(Kind::Bomb, power(rank, level), rank) }
    if n == 5 {
        for three in 2..=ACE {
            for pair in 2..=BIG_JOKER {
                if pair != three && fits(&[(three, 3), (pair, 2)]) { push(Kind::FullHouse, power(three, level), three) }
            }
        }
        for low in 1..=10 {
            let Some(ranks) = run(low, 5) else { continue };
            if !fits(&ranks.iter().map(|rank| (*rank, 1)).collect::<Vec<_>>()) { continue }
            let suited = plain.iter().all(|card| card.suit == plain[0].suit);
            push(if suited { Kind::StraightFlush } else { Kind::Straight }, low + 4, low + 4);
        }
    }
    if n == 6 {
        for low in 1..=12 {
            if let Some(ranks) = run(low, 3) && fits(&ranks.iter().map(|rank| (*rank, 2)).collect::<Vec<_>>()) { push(Kind::Tube, low + 2, low + 2) }
        }
        for low in 1..=13 {
            if let Some(ranks) = run(low, 2) && fits(&ranks.iter().map(|rank| (*rank, 3)).collect::<Vec<_>>()) { push(Kind::Plate, low + 1, low + 1) }
        }
    }
    found.sort_by_key(|combo| std::cmp::Reverse((combo.class(), combo.rank)));
    found.dedup_by(|a, b| a.kind == b.kind && a.rank == b.rank);
    found
}

/// Takes `cards` out of `hand`, each once; false (and the hand as it was) when one is not there.
pub fn take(hand: &mut Vec<Card>, cards: &[Card]) -> bool {
    let mut left = hand.clone();
    for card in cards {
        match left.iter().position(|had| had == card) {
            Some(at) => { left.remove(at); }
            None => return false,
        }
    }
    *hand = left;
    true
}

/// The cards a player wrote, matched to the hand: the card itself, else one of its rank that is not wild (the suit
/// left out or wrong), else a wild one for a card of the level's rank.
pub fn match_cards(written: &[(u8, Option<Suit>)], hand: &[Card], level: u8) -> Result<Vec<Card>, String> {
    let mut left = hand.to_vec();
    let mut cards = Vec::new();
    for &(rank, suit) in written {
        let exact = suit.and_then(|suit| left.iter().position(|card| card.rank == rank && (card.suit == suit || card.joker())));
        let any = || left.iter().position(|card| card.rank == rank && !card.wild(level)).or_else(|| left.iter().position(|card| card.rank == rank));
        let Some(at) = exact.or_else(any) else {
            let named = suit.map_or_else(|| rank_name(rank), |suit| Card::new(rank, suit).name());
            return Err(format!("你手里没有 {named}（或者写了太多张）。"));
        };
        cards.push(left.remove(at));
    }
    Ok(cards)
}

/// Every play `hand` holds at `level`, each once by its kind, size and rank, its cards chosen plainly: those of the
/// rank first, the wild ones only for what is missing.
pub fn plays(hand: &[Card], level: u8) -> Vec<Combo> {
    let wilds: Vec<Card> = hand.iter().copied().filter(|card| card.wild(level)).collect();
    let plain: Vec<Card> = hand.iter().copied().filter(|card| !card.wild(level)).collect();
    let have = counts(&plain);
    let mut found: Vec<Combo> = Vec::new();
    // The cards `need` asks for out of the plain ones (of `suit` only, when given), the wild ones making up the rest.
    let pick = |need: &[(u8, usize)], suit: Option<Suit>| -> Option<Vec<Card>> {
        let mut cards = Vec::new();
        let mut short = 0;
        for &(rank, count) in need {
            let mut of: Vec<Card> = plain.iter().copied().filter(|card| card.rank == rank && suit.is_none_or(|suit| card.suit == suit)).collect();
            of.truncate(count);
            if of.len() < count && rank >= SMALL_JOKER { return None }
            short += count - of.len();
            cards.extend(of);
        }
        if short > wilds.len() { return None }
        cards.extend(wilds.iter().take(short));
        Some(cards)
    };
    let mut add = |cards: Option<Vec<Card>>| if let Some(cards) = cards {
        for combo in readings(&cards, level) {
            if !found.iter().any(|had| had.kind == combo.kind && had.rank == combo.rank && had.cards.len() == combo.cards.len()) { found.push(combo) }
        }
    };
    for rank in 2..=BIG_JOKER {
        if have[rank as usize] > 0 { add(pick(&[(rank, 1)], None)) }
        add(pick(&[(rank, 2)], None));
        if rank <= ACE {
            add(pick(&[(rank, 3)], None));
            for size in 4..=(have[rank as usize] + wilds.len()).min(10) { add(pick(&[(rank, size)], None)) }
        }
    }
    if !wilds.is_empty() && have[level as usize] == 0 { add(Some(vec![wilds[0]])) }
    for three in 2..=ACE {
        for pair in 2..=BIG_JOKER {
            if pair != three { add(pick(&[(three, 3), (pair, 2)], None)) }
        }
    }
    for low in 1..=10 {
        let Some(ranks) = run(low, 5) else { continue };
        let need: Vec<(u8, usize)> = ranks.iter().map(|rank| (*rank, 1)).collect();
        add(pick(&need, None).map(|cards| mixed(cards, &plain, level)));
        for suit in SUITS { add(pick(&need, Some(suit))) }
    }
    for low in 1..=12 { if let Some(ranks) = run(low, 3) { add(pick(&ranks.iter().map(|rank| (*rank, 2)).collect::<Vec<_>>(), None)) } }
    for low in 1..=13 { if let Some(ranks) = run(low, 2) { add(pick(&ranks.iter().map(|rank| (*rank, 3)).collect::<Vec<_>>(), None)) } }
    if have[SMALL_JOKER as usize] == 2 && have[BIG_JOKER as usize] == 2 { add(pick(&[(SMALL_JOKER, 2), (BIG_JOKER, 2)], None)) }
    found
}

/// A run of plain cards all of one suit with one of another suit in its place, when the hand has one: else it would
/// only ever be offered as a straight flush.
fn mixed(mut cards: Vec<Card>, plain: &[Card], level: u8) -> Vec<Card> {
    let suits: Vec<Suit> = cards.iter().filter(|card| !card.wild(level)).map(|card| card.suit).collect();
    if suits.windows(2).any(|pair| pair[0] != pair[1]) || suits.is_empty() { return cards }
    for at in 0..cards.len() {
        if cards[at].wild(level) { continue }
        if let Some(other) = plain.iter().find(|card| card.rank == cards[at].rank && card.suit != suits[0]) {
            cards[at] = *other;
            return cards;
        }
    }
    cards
}

/// The plays of `hand` that beat `top`.
pub fn beating(hand: &[Card], level: u8, top: &Combo) -> Vec<Combo> {
    plays(hand, level).into_iter().filter(|combo| combo.beats(top)).collect()
}

/// Partners sit across: the team of a seat (0: seats 1 and 3; 1: seats 2 and 4).
pub fn team(seat: usize) -> usize {
    (seat + 1) % 2
}

pub fn partner(seat: usize) -> usize {
    (seat + 1) % 4 + 1
}

pub fn team_name(team: usize) -> &'static str {
    if team == 0 { "1、3 号" } else { "2、4 号" }
}

/// The place a player went out in, as it is called.
pub fn place_name(place: usize) -> &'static str {
    match place {
        1 => "头游",
        2 => "二游",
        3 => "三游",
        _ => "末游",
    }
}

/// How far a game is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Goal {
    /// One hand, at 2.
    One,
    /// Until a team wins a hand played at this level of its own, the partner not last.
    To { level: u8 },
}

impl Default for Goal {
    fn default() -> Self {
        Goal::To { level: ACE }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub goal: Goal,
}

/// Who may see an event: seats are numbered from 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Seen {
    All,
    Seats(Vec<usize>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum What {
    /// A hand is dealt: its number, the level it is played at, each team's level.
    Hand { number: usize, level: u8, levels: [u8; 2] },
    /// What a seat was dealt.
    Dealt { cards: Vec<Card> },
    Tribute { from: usize, to: usize, card: Card },
    /// No tribute: these seats hold both big jokers.
    Resisted { seats: Vec<usize> },
    Returned { from: usize, to: usize, card: Card },
    Leads { seat: usize },
    Played { seat: usize, combo: Combo },
    Passed { seat: usize },
    Out { seat: usize, place: usize },
    /// The partner of one who went out on the trick leads (接风).
    Wind { seat: usize },
    Said { seat: usize, words: String },
    Thought { seat: usize, words: String },
    /// A hand is over: the seats in the order they went out (those left last), the winning team and how far it went
    /// up, and the levels now.
    Ended { order: Vec<usize>, team: usize, up: u8, levels: [u8; 2] },
    Over { winner: Option<usize>, levels: [u8; 2] },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// The hand it happened in, from 1.
    pub hand: usize,
    pub seen: Seen,
    pub what: What,
}

impl Event {
    pub fn seen_by(&self, seat: usize) -> bool {
        match &self.seen {
            Seen::All => true,
            Seen::Seats(seats) => seats.contains(&seat),
        }
    }

    /// The event in a sentence, as the seats that see it are told it.
    pub fn line(&self) -> String {
        match &self.what {
            What::Hand { number, level, levels } => format!("第 {number} 把开始，打 {}（1、3 号打到 {}，2、4 号打到 {}），红桃 {} 是逢人配。", rank_name(*level), rank_name(levels[0]), rank_name(levels[1]), rank_name(*level)),
            What::Dealt { cards } => format!("你拿到 {} 张牌。", cards.len()),
            What::Tribute { from, to, card } => format!("{from} 号向 {to} 号进贡 {}。", card.name()),
            What::Resisted { seats } => format!("{} 手里有两张大王，抗贡，这把不进贡。", seats.iter().map(|seat| format!("{seat} 号")).collect::<Vec<_>>().join("和")),
            What::Returned { from, to, card } => format!("{from} 号还给 {to} 号 {}。", card.name()),
            What::Leads { seat } => format!("{seat} 号先出。"),
            What::Played { seat, combo } => format!("{seat} 号出 {}：{}", combo.line(), cards_in_words(&combo.cards)),
            What::Passed { seat } => format!("{seat} 号不出。"),
            What::Out { seat, place } => format!("{seat} 号出完了，{}。", place_name(*place)),
            What::Wind { seat } => format!("没人接，{seat} 号接风出牌。"),
            What::Said { seat, words } => format!("{seat} 号说：{}", words.trim()),
            What::Thought { words, .. } => format!("（你心里想：{}）", words.trim()),
            What::Ended { order, team, up, levels } => format!("这把结束，名次：{}。{}队升 {up} 级，现在 1、3 号打到 {}，2、4 号打到 {}。", order.iter().map(|seat| format!("{seat} 号")).collect::<Vec<_>>().join("、"), team_name(*team), rank_name(levels[0]), rank_name(levels[1])),
            What::Over { winner, .. } => winner.map_or("比赛结束，没有胜者。".to_string(), |team| format!("比赛结束，{}队获胜。", team_name(team))),
        }
    }
}

/// A decision the game waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// To lead: any play.
    Lead,
    /// To beat what `by` played, or pass.
    Follow { top: Combo, by: usize },
    /// To give a card of 10 or lower back to `to`, who paid tribute.
    Return { to: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub seat: usize,
    pub act: Act,
}

/// What a player decides: the cards (none to pass), the kind when they can be read more than one way, what is said
/// at the table, what is thought and not said.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub cards: Vec<Card>,
    pub kind: Option<Kind>,
    pub words: String,
    pub thought: String,
}

impl Answer {
    pub fn cards(cards: Vec<Card>) -> Answer {
        Answer { cards, ..Answer::default() }
    }

    pub fn pass() -> Answer {
        Answer::default()
    }
}

/// Where the game is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum Stage {
    /// Those who were paid tribute give a card back: (receiver, payer), each until done.
    Return { owed: Vec<(usize, usize)>, lead: usize },
    /// `turn` is to play; `top` the play to beat and whose it is; `passed` the seats that passed on it.
    Play { turn: usize, top: Option<(usize, Combo)>, passed: Vec<usize> },
    Over { winner: Option<usize> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub rules: Rules,
    /// Each team's level.
    pub levels: [u8; 2],
    /// The hand now, from 1, and the level it is played at.
    pub hand: usize,
    pub level: u8,
    /// What each seat holds, seat 1 first.
    pub hands: Vec<Vec<Card>>,
    /// The seats out this hand, in order.
    pub out: Vec<usize>,
    pub stage: Stage,
    pub log: Vec<Event>,
    /// Where in the log the trick on the table began.
    #[serde(default)]
    pub trick: usize,
    /// The lot drawn from, so a game is the same from the same seed.
    lot: u64,
}

/// A game as a library keeps it: the game, and who plays each seat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Played {
    pub id: String,
    pub created_at: String,
    pub game: Game,
    /// Who plays each seat, seat 1 first: `BOT` for the code player, a profile's id, empty for the conversation's model.
    pub models: Vec<String>,
    /// What each seat's player was called when the game was dealt.
    pub titles: Vec<String>,
    /// The person's seat, when the person plays.
    pub person: Option<usize>,
}

/// The code player (`bot`), as `Played::models` names it.
pub const BOT: &str = "bot";

impl Default for Game {
    fn default() -> Self {
        Game::new(Rules::default(), 0)
    }
}

impl Game {
    /// The first hand dealt by lot from `seed`, its first lead drawn.
    pub fn new(rules: Rules, seed: u64) -> Game {
        let mut game = Game { rules, levels: [2, 2], hand: 0, level: 2, hands: vec![Vec::new(); 4], out: Vec::new(), stage: Stage::Over { winner: None }, log: Vec::new(), trick: 0, lot: seed };
        game.deal(None);
        game
    }

    /// A hand dealt as written, seat 1 first, with `lead` to lead: for tests.
    pub fn with_hands(rules: Rules, hands: Vec<Vec<Card>>, level: u8, lead: usize) -> Game {
        let mut game = Game { rules, levels: [level, level], hand: 1, level, hands, out: Vec::new(), stage: Stage::Play { turn: lead, top: None, passed: Vec::new() }, log: Vec::new(), trick: 0, lot: 1 };
        game.tell(Seen::All, What::Hand { number: 1, level, levels: [level, level] });
        game.tell(Seen::All, What::Leads { seat: lead });
        game.trick = game.log.len();
        game
    }

    pub fn over(&self) -> bool {
        matches!(self.stage, Stage::Over { .. })
    }

    pub fn winner(&self) -> Option<usize> {
        match self.stage {
            Stage::Over { winner } => winner,
            _ => None,
        }
    }

    pub fn holds(&self, seat: usize) -> &[Card] {
        &self.hands[seat - 1]
    }

    /// What `seat` knows: the events it was there to see, in order.
    pub fn view(&self, seat: usize) -> impl Iterator<Item = &Event> {
        self.log.iter().filter(move |event| event.seen_by(seat))
    }

    fn tell(&mut self, seen: Seen, what: What) {
        self.log.push(Event { hand: self.hand, seen, what });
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

    /// A new hand: two packs shuffled and dealt, then the tribute the last hand's order calls for (`order`, none for
    /// the first hand, whose lead is drawn).
    fn deal(&mut self, order: Option<Vec<usize>>) {
        self.hand += 1;
        let mut pack: Vec<Card> = Vec::with_capacity(108);
        for _ in 0..2 {
            for rank in 2..=ACE { for suit in SUITS { pack.push(Card::new(rank, suit)) } }
            pack.extend([Card::new(SMALL_JOKER, Suit::Spades), Card::new(BIG_JOKER, Suit::Spades)]);
        }
        for top in (1..pack.len()).rev() {
            let other = self.below(top + 1);
            pack.swap(top, other);
        }
        self.hands = pack.chunks(HAND).map(|cards| { let mut cards = cards.to_vec(); sort_hand(&mut cards, self.level); cards }).collect();
        self.out.clear();
        self.tell(Seen::All, What::Hand { number: self.hand, level: self.level, levels: self.levels });
        for seat in 1..=4 {
            let cards = self.hands[seat - 1].clone();
            self.tell(Seen::Seats(vec![seat]), What::Dealt { cards });
        }
        let Some(order) = order else {
            let lead = self.below(4) + 1;
            return self.start(lead);
        };
        let first = order[0];
        let double = team(order[1]) == team(first);
        let payers: Vec<usize> = if double { order[2..].to_vec() } else { vec![order[3]] };
        let big_jokers = payers.iter().map(|seat| self.holds(*seat).iter().filter(|card| card.rank == BIG_JOKER).count()).sum::<usize>();
        if big_jokers == 2 {
            self.tell(Seen::All, What::Resisted { seats: payers.into_iter().filter(|seat| self.holds(*seat).iter().any(|card| card.rank == BIG_JOKER)).collect() });
            return self.start(first);
        }
        let mut paid: Vec<(usize, Card)> = payers.iter().map(|&seat| (seat, self.tribute_card(seat))).collect();
        // The higher card to the first out; of two alike, the one sitting next after the first out pays the first out.
        let after = |seat: usize| (seat + 4 - first) % 4;
        paid.sort_by(|a, b| b.1.power(self.level).cmp(&a.1.power(self.level)).then(after(a.0).cmp(&after(b.0))));
        let receivers = if double { vec![order[0], order[1]] } else { vec![first] };
        let mut owed = Vec::new();
        for ((payer, card), receiver) in paid.iter().zip(receivers) {
            take(&mut self.hands[payer - 1], &[*card]);
            self.hands[receiver - 1].push(*card);
            sort_hand(&mut self.hands[receiver - 1], self.level);
            self.tell(Seen::All, What::Tribute { from: *payer, to: receiver, card: *card });
            owed.push((receiver, *payer));
        }
        self.stage = Stage::Return { owed, lead: paid[0].0 };
    }

    /// The card a seat pays tribute with: its highest but a wild one.
    fn tribute_card(&self, seat: usize) -> Card {
        let level = self.level;
        self.holds(seat).iter().copied().filter(|card| !card.wild(level)).max_by_key(|card| card.power(level)).unwrap_or(self.holds(seat)[0])
    }

    fn start(&mut self, lead: usize) {
        self.tell(Seen::All, What::Leads { seat: lead });
        self.start_trick(lead);
    }

    /// Every decision that can be made now.
    pub fn pending(&self) -> Vec<Ask> {
        match &self.stage {
            Stage::Return { owed, .. } => owed.iter().map(|&(seat, to)| Ask { seat, act: Act::Return { to } }).collect(),
            Stage::Play { turn, top, .. } => vec![Ask { seat: *turn, act: match top { Some((by, top)) => Act::Follow { top: top.clone(), by: *by }, None => Act::Lead } }],
            Stage::Over { .. } => Vec::new(),
        }
    }

    /// The play `cards` make now: the reading `kind` names, or the highest that is allowed.
    pub fn reading(&self, cards: &[Card], kind: Option<Kind>) -> Result<Combo, String> {
        let top = match &self.stage { Stage::Play { top, .. } => top.as_ref().map(|(_, top)| top), _ => None };
        let all = readings(cards, self.level);
        if all.is_empty() { return Err(format!("{} 不是一种牌型。", cards_in_words(cards))) }
        let named: Vec<&Combo> = all.iter().filter(|combo| kind.is_none_or(|kind| combo.kind == kind)).collect();
        if named.is_empty() { return Err(format!("{} 不是{}。", cards_in_words(cards), kind.map_or("", Kind::label))) }
        match top {
            None => Ok(named[0].clone()),
            Some(top) => named.iter().find(|combo| combo.beats(top)).map(|combo| (*combo).clone()).ok_or_else(|| format!("{} 压不过上家的 {}：要出同样牌型、更大的牌，或者炸弹；压不过就不出。", cards_in_words(cards), top.line())),
        }
    }

    /// `seat` decides what it was asked: checked against the rules (an error is a sentence for the player, to ask
    /// again with), then the game goes on.
    pub fn answer(&mut self, seat: usize, answer: Answer) -> Result<(), String> {
        let Some(ask) = self.pending().into_iter().find(|ask| ask.seat == seat) else { return Err(format!("现在不是 {seat} 号出牌的时候。")) };
        let mut held = self.hands[seat - 1].clone();
        if !take(&mut held, &answer.cards) { return Err(format!("你手里没有这些牌：{}。", cards_in_words(&answer.cards))) }
        let combo = match &ask.act {
            Act::Return { .. } => {
                let [card] = answer.cards.as_slice() else { return Err("还贡要还一张牌。".into()) };
                let small = self.holds(seat).iter().any(|card| card.rank <= 10);
                if small && card.rank > 10 { return Err(format!("还贡的牌要是 10 或更小的，{} 不行。", card.name())) }
                None
            }
            Act::Lead if answer.cards.is_empty() => return Err("你先出，不能不出。".into()),
            Act::Follow { .. } if answer.cards.is_empty() => None,
            _ => Some(self.reading(&answer.cards, answer.kind)?),
        };
        if !answer.thought.trim().is_empty() { self.tell(Seen::Seats(vec![seat]), What::Thought { seat, words: answer.thought.trim().into() }) }
        if !answer.words.trim().is_empty() { self.tell(Seen::All, What::Said { seat, words: answer.words.trim().into() }) }
        self.hands[seat - 1] = held;
        match ask.act {
            Act::Return { to } => {
                let card = answer.cards[0];
                self.hands[to - 1].push(card);
                sort_hand(&mut self.hands[to - 1], self.level);
                self.tell(Seen::Seats(vec![seat, to]), What::Returned { from: seat, to, card });
                if let Stage::Return { owed, lead } = &mut self.stage {
                    owed.retain(|(owing, _)| *owing != seat);
                    if owed.is_empty() { let lead = *lead; self.start(lead) }
                }
            }
            Act::Lead | Act::Follow { .. } => match combo {
                Some(combo) => self.played(seat, combo),
                None => self.passed(seat),
            },
        }
        Ok(())
    }

    /// The seats still holding cards, from the one after `seat` round the table.
    fn next_in(&self, seat: usize) -> Option<usize> {
        (1..=4).map(|step| (seat - 1 + step) % 4 + 1).find(|next| !self.out.contains(next))
    }

    fn played(&mut self, seat: usize, combo: Combo) {
        self.tell(Seen::All, What::Played { seat, combo: combo.clone() });
        if self.hands[seat - 1].is_empty() {
            self.out.push(seat);
            let place = self.out.len();
            self.tell(Seen::All, What::Out { seat, place });
            if self.hand_done() { return self.end_hand() }
        }
        let turn = self.next_in(seat).unwrap_or(seat);
        self.stage = Stage::Play { turn, top: Some((seat, combo)), passed: Vec::new() };
    }

    fn passed(&mut self, seat: usize) {
        self.tell(Seen::All, What::Passed { seat });
        let Stage::Play { top: Some((by, top)), passed, .. } = self.stage.clone() else { return };
        let mut passed = passed;
        passed.push(seat);
        // Everyone still in but the one who played has passed: the trick is theirs, or their partner's when they are out.
        let waiting = (1..=4).filter(|other| *other != by && !self.out.contains(other) && !passed.contains(other)).count();
        if waiting > 0 {
            let turn = self.next_in(seat).unwrap_or(seat);
            self.stage = Stage::Play { turn, top: Some((by, top)), passed };
            return;
        }
        if !self.out.contains(&by) { return self.start_trick(by) }
        let mate = partner(by);
        if !self.out.contains(&mate) {
            self.tell(Seen::All, What::Wind { seat: mate });
            return self.start_trick(mate);
        }
        let next = self.next_in(by).unwrap_or(by);
        self.start_trick(next);
    }

    fn start_trick(&mut self, lead: usize) {
        self.trick = self.log.len();
        self.stage = Stage::Play { turn: lead, top: None, passed: Vec::new() };
    }

    /// A team has both out, or three are.
    fn hand_done(&self) -> bool {
        self.out.len() >= 3 || (self.out.len() == 2 && team(self.out[0]) == team(self.out[1]))
    }

    fn end_hand(&mut self) {
        let mut order = self.out.clone();
        order.extend((1..=4).filter(|seat| !self.out.contains(seat)));
        let first = order[0];
        let winners = team(first);
        let mate = order.iter().position(|seat| *seat == partner(first)).unwrap_or(3);
        let up = 4 - mate as u8;
        let played_at = self.level;
        let goal = match self.rules.goal { Goal::One => None, Goal::To { level } => Some(level) };
        let won = match goal {
            None => true,
            Some(goal) => played_at == goal && self.levels[winners] == goal && up >= 2,
        };
        self.levels[winners] = (self.levels[winners] + up).min(goal.unwrap_or(ACE));
        self.tell(Seen::All, What::Ended { order: order.clone(), team: winners, up, levels: self.levels });
        if won || self.hand >= MOST_HANDS {
            let winner = if won { Some(winners) } else { match self.levels[0].cmp(&self.levels[1]) { std::cmp::Ordering::Greater => Some(0), std::cmp::Ordering::Less => Some(1), _ => None } };
            self.stage = Stage::Over { winner };
            let levels = self.levels;
            return self.tell(Seen::All, What::Over { winner, levels });
        }
        self.level = self.levels[winners];
        self.deal(Some(order));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cards(words: &str) -> Vec<Card> {
        words.split_whitespace().map(|word| { let (rank, suit) = Card::read(word).unwrap(); Card::new(rank, suit.unwrap_or(Suit::Spades)) }).collect()
    }

    fn kinds(words: &str, level: u8) -> Vec<(Kind, u8)> {
        readings(&cards(words), level).into_iter().map(|combo| (combo.kind, combo.rank)).collect()
    }

    #[test]
    fn cards_are_read_as_people_write_them() {
        assert_eq!(Card::read("♠10"), Some((10, Some(Suit::Spades))));
        assert_eq!(Card::read("红桃A"), Some((14, Some(Suit::Hearts))));
        assert_eq!(Card::read("H10"), Some((10, Some(Suit::Hearts))));
        assert_eq!(Card::read("7♦"), Some((7, Some(Suit::Diamonds))));
        assert_eq!(Card::read("q"), Some((12, None)));
        assert_eq!(Card::read("大王").map(|card| card.0), Some(BIG_JOKER));
        assert_eq!(Card::read("1♣"), Some((14, Some(Suit::Clubs))));
        assert!(Card::read("♠11").is_none() && Card::read("王").is_none());
        let card: Card = serde_json::from_str("\"♥Q\"").unwrap();
        assert_eq!((card, serde_json::to_string(&card).unwrap()), (Card::new(12, Suit::Hearts), "\"♥Q\"".to_string()));
    }

    #[test]
    fn plays_are_read_with_the_level_and_the_wild_hearts() {
        // At 5, a five is above the ace and below the jokers; ♥5 stands for anything but a joker.
        assert_eq!(kinds("♠5", 5), [(Kind::Single, 16)]);
        assert_eq!(kinds("♠A", 5), [(Kind::Single, 14)]);
        assert_eq!(kinds("♠9 ♥5", 5), [(Kind::Pair, 9)]);
        assert_eq!(kinds("小王 小王", 5), [(Kind::Pair, 17)]);
        assert!(kinds("小王 ♥5", 5).is_empty() && kinds("小王 大王", 5).is_empty());
        assert_eq!(kinds("♠7 ♣7 ♦7 ♠9 ♣9", 5), [(Kind::FullHouse, 7)]);
        assert_eq!(kinds("♠7 ♣7 ♦7 大王 大王", 5), [(Kind::FullHouse, 7)]);
        // Two wild cards with two pairs: either three of one with a pair of the other.
        assert_eq!(kinds("♠7 ♣7 ♠9 ♣9 ♥5", 5), [(Kind::FullHouse, 9), (Kind::FullHouse, 7)]);
        assert_eq!(kinds("♠A ♣2 ♦3 ♠4 ♣5", 9), [(Kind::Straight, 5)]);
        assert_eq!(kinds("♠10 ♣J ♦Q ♠K ♣A", 9), [(Kind::Straight, 14)]);
        assert!(kinds("♠J ♣Q ♦K ♠A ♣2", 9).is_empty(), "no straight goes round past the ace");
        assert_eq!(kinds("♠3 ♠4 ♠5 ♠6 ♥2", 2), [(Kind::StraightFlush, 7), (Kind::StraightFlush, 6)]);
        assert_eq!(kinds("♠3 ♣3 ♠4 ♣4 ♠5 ♣5", 9), [(Kind::Tube, 5)]);
        assert_eq!(kinds("♠Q ♣Q ♠K ♣K ♠A ♣A", 9), [(Kind::Tube, 14)]);
        assert_eq!(kinds("♠A ♣A ♦A ♠2 ♣2 ♦2", 9), [(Kind::Plate, 2)]);
        // Two wild cards and two pairs in a row: a tube or a plate.
        let both = kinds("♠3 ♣3 ♠4 ♣4 ♥9 ♥9", 9);
        assert!(both.contains(&(Kind::Plate, 4)) && both.contains(&(Kind::Tube, 5)) && both.contains(&(Kind::Tube, 4)), "{both:?}");
        assert_eq!(kinds("♠8 ♣8 ♦8 ♥8", 2), [(Kind::Bomb, 8)]);
        assert_eq!(kinds("♠8 ♣8 ♦8 ♥2 ♥2", 2)[0], (Kind::Bomb, 8), "or three eights with a pair of wild ones");
        assert_eq!(kinds("小王 小王 大王 大王", 2), [(Kind::Jokers, 30)]);
        assert!(kinds("♠8 ♣8 ♦9", 2).is_empty());
    }

    #[test]
    fn bombs_go_by_size_then_rank() {
        let combo = |words: &str| readings(&cards(words), 2).into_iter().next().unwrap();
        let four_k = combo("♠K ♣K ♦K ♥K");
        let four_3 = combo("♠3 ♣3 ♦3 ♥3");
        let five_3 = combo("♠3 ♣3 ♦3 ♥3 ♠3");
        let flush = combo("♠3 ♠4 ♠5 ♠6 ♠7");
        let six_3 = combo("♠3 ♣3 ♦3 ♥3 ♠3 ♣3");
        let jokers = combo("小王 小王 大王 大王");
        let single = combo("大王");
        assert!(four_k.beats(&four_3) && !four_3.beats(&four_k) && five_3.beats(&four_k) && flush.beats(&five_3) && six_3.beats(&flush) && jokers.beats(&six_3));
        assert!(four_3.beats(&single) && !single.beats(&four_3));
        let pair = combo("♠9 ♣9");
        assert!(!pair.beats(&combo("♠8")) && pair.beats(&combo("♠8 ♣8")) && combo("♠2 ♣2").beats(&combo("♠A ♣A")), "at 2, two twos are above the aces");
        assert_eq!((four_k.line(), flush.line(), combo("♠7 ♣7 ♦7 ♠9 ♣9").line()), ("炸弹 4 张 K".to_string(), "同花顺 3–7".to_string(), "三带二 7".to_string()));
    }

    #[test]
    fn a_hand_holds_its_plays() {
        let hand = cards("♠3 ♣3 ♦3 ♠4 ♣4 ♠5 ♠6 ♠7 ♥2 大王");
        let all = plays(&hand, 2);
        let has = |kind: Kind, rank: u8| all.iter().any(|combo| combo.kind == kind && combo.rank == rank);
        assert!(has(Kind::Single, 18) && has(Kind::Single, 16) && has(Kind::Pair, 3) && has(Kind::Trips, 3) && has(Kind::Bomb, 3));
        assert!(has(Kind::Straight, 7) && has(Kind::StraightFlush, 7) && has(Kind::FullHouse, 3) && has(Kind::Tube, 5) && has(Kind::Plate, 4));
        assert!(all.iter().all(|combo| { let mut left = hand.clone(); take(&mut left, &combo.cards) }), "every play is made of cards in hand");
        let top = readings(&cards("♠K ♣K"), 2).remove(0);
        assert!(beating(&hand, 2, &top).iter().all(|combo| combo.beats(&top) && (combo.kind == Kind::Pair || combo.kind.bomb())));
    }

    #[test]
    fn written_cards_are_matched_to_the_hand() {
        let hand = cards("♠9 ♣9 ♥2 小王");
        assert_eq!(match_cards(&[(9, Some(Suit::Hearts)), (9, None)], &hand, 2).unwrap(), cards("♠9 ♣9"));
        assert_eq!(match_cards(&[(2, None)], &hand, 2).unwrap(), cards("♥2"));
        assert!(match_cards(&[(9, None), (9, None), (9, None)], &hand, 2).unwrap_err().contains("没有 9"));
    }

    /// Seats 1 to 4 holding what is written, playing at 2.
    fn table(hands: [&str; 4], lead: usize) -> Game {
        Game::with_hands(Rules { goal: Goal::One }, hands.iter().map(|hand| cards(hand)).collect(), 2, lead)
    }

    #[test]
    fn a_trick_goes_round_and_is_won_by_the_last_play_passed_on() {
        let mut game = table(["♠3 ♠9", "♠4 ♠K", "♠5 ♠Q", "♠6 ♠J"], 1);
        game.answer(1, Answer::cards(cards("♠3"))).unwrap();
        assert!(game.answer(2, Answer::cards(cards("♠K ♠4"))).unwrap_err().contains("不是一种牌型"));
        assert!(game.answer(3, Answer::pass()).unwrap_err().contains("不是 3 号"));
        game.answer(2, Answer::cards(cards("♠K"))).unwrap();
        for seat in [3, 4, 1] { game.answer(seat, Answer::pass()).unwrap() }
        assert_eq!(game.pending(), vec![Ask { seat: 2, act: Act::Lead }]);
        assert!(game.answer(2, Answer::pass()).unwrap_err().contains("不能不出"));
    }

    #[test]
    fn one_out_on_the_trick_hands_the_lead_to_the_partner() {
        let mut game = table(["♠A", "♠3 ♠4", "♠5 ♠6", "♠7 ♠8"], 1);
        game.answer(1, Answer::cards(cards("♠A"))).unwrap();
        for seat in [2, 3, 4] { game.answer(seat, Answer::pass()).unwrap() }
        assert!(game.log.iter().any(|event| event.what == What::Wind { seat: 3 }));
        assert_eq!(game.pending(), vec![Ask { seat: 3, act: Act::Lead }]);
    }

    #[test]
    fn a_hand_ends_when_a_team_is_out_and_goes_up_by_the_partner_s_place() {
        let mut game = Game::with_hands(Rules::default(), vec![cards("♠A"), cards("♠3 ♠4"), cards("♠K"), cards("♠7 ♠8")], 2, 1);
        game.answer(1, Answer::cards(cards("♠A"))).unwrap();
        for seat in [2, 3, 4] { game.answer(seat, Answer::pass()).unwrap() }
        game.answer(3, Answer::cards(cards("♠K"))).unwrap();
        let ended = game.log.iter().find_map(|event| match &event.what { What::Ended { order, team, up, levels } => Some((order.clone(), *team, *up, *levels)), _ => None }).unwrap();
        assert_eq!(ended, (vec![1, 3, 2, 4], 0, 3, [5, 2]));
        // The next hand is played at 5, and both losers paid tribute.
        assert_eq!((game.hand, game.level), (2, 5));
        let paid = game.log.iter().filter(|event| matches!(event.what, What::Tribute { .. })).count();
        let resisted = game.log.iter().any(|event| matches!(event.what, What::Resisted { .. }));
        assert!(paid == 2 || resisted);
        // Until the cards are given back, those paid hold one more.
        assert_eq!(game.hands.iter().map(Vec::len).sum::<usize>(), 4 * HAND);
    }

    #[test]
    fn the_tribute_is_paid_and_given_back() {
        for seed in 0..40 {
            let mut game = Game::new(Rules::default(), seed);
            game.out = vec![2, 1, 3, 4];
            game.end_hand();
            let tribute = game.log.iter().find_map(|event| match event.what { What::Tribute { from, to, card } => Some((from, to, card)), _ => None });
            let Some((from, to, card)) = tribute else {
                assert!(game.log.iter().any(|event| matches!(event.what, What::Resisted { .. })));
                assert_eq!(game.pending()[0].act, Act::Lead);
                continue;
            };
            assert_eq!((from, to, game.level), (4, 2, 3), "the last out pays the first, at the level the winners reached");
            assert!(!card.wild(3) && game.hands[3].iter().all(|held| held.wild(3) || held.power(3) <= card.power(3)));
            assert_eq!(game.pending(), vec![Ask { seat: 2, act: Act::Return { to: 4 } }]);
            let big = *game.holds(2).iter().find(|held| held.rank > 10).unwrap();
            assert!(game.answer(2, Answer::cards(vec![big])).unwrap_err().contains("10 或更小"));
            let small = *game.holds(2).iter().find(|held| held.rank <= 10).unwrap();
            game.answer(2, Answer::cards(vec![small])).unwrap();
            assert_eq!(game.pending(), vec![Ask { seat: 4, act: Act::Lead }], "the one who paid leads");
            assert!(game.hands.iter().all(|hand| hand.len() == HAND));
            return;
        }
        panic!("no seed paid tribute");
    }

    #[test]
    fn the_goal_is_reached_by_winning_at_it_with_the_partner_not_last() {
        let mut game = Game::new(Rules { goal: Goal::To { level: 4 } }, 3);
        game.levels = [4, 2];
        game.level = 4;
        game.out = vec![1, 2, 4, 3];
        game.end_hand();
        assert!(!game.over(), "the partner last does not take the game");
        game.out = vec![3, 2, 1, 4];
        game.level = 4;
        game.end_hand();
        assert_eq!(game.winner(), Some(0));
    }
}
