//! 复盘: a hand of 掼蛋 written out for a model to judge how one seat played it.
//!
//! A model reads a hand well enough and finds what beats a play badly (`play`), so what it is given is worked out
//! here, not left to it: the four hands as they were dealt (and after the tribute), every play in order, and at each
//! decision of the seat reviewed what it held, what was on the table, the plays the rules allowed, what the code
//! player would have done, and what the seat did. The model only judges among those. The hand is replayed from the
//! log alone (`decisions`), so a game kept from before this module is reviewed the same.

use super::{Act, Ask, Card, Combo, Event, Game, Kind, Rules, Seen, Stage, What, beating, bot, cards_in_words, partner, plays, rank_name, take, team};
use super::play::hand_in_words;

/// How many plays that would do are listed at a decision, the lowest first, and of them bombs.
const LISTED: usize = 8;
const BOMBS: usize = 4;

/// What the person is asked to send with the record: short, since it is what the conversation shows.
pub const REQUEST: &str = "复盘这一把掼蛋：材料在附件里，写好了四家的起手牌、出牌顺序，和我每一次决定时的手牌、能出的牌、代码玩家会怎么出。挑出影响结果最大的三到五次决定，说当时更好的出法（只用材料里列出的出法）和理由，分清哪些是当时就看得出来的、哪些是看了别家的牌才知道的；最后用两三句话说这一把我该记住什么。";

/// One decision of the seat reviewed, as the hand stood when it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    /// Where in the game's log it was made.
    pub at: usize,
    pub held: Vec<Card>,
    pub act: Act,
    /// The cards played or given back; none for a pass.
    pub did: Vec<Card>,
    /// The code player's choice at the same point.
    pub code: Vec<Card>,
    /// The plays that would have done, the lowest first: those that beat the play on the table, or every play when
    /// leading, or the cards that could be given back.
    pub options: Vec<Combo>,
}

/// The hand `hand` replayed from the log: what each seat held when it was dealt (after the tribute), and every
/// decision `seat` made in it.
pub fn decisions(game: &Game, seat: usize, hand: usize) -> (Vec<Vec<Card>>, Vec<Decision>) {
    let events: Vec<(usize, &Event)> = game.log.iter().enumerate().filter(|(_, event)| event.hand == hand).collect();
    let level = events.iter().find_map(|(_, event)| match event.what { What::Hand { level, .. } => Some(level), _ => None }).unwrap_or(2);
    let mut hands = vec![Vec::new(); 4];
    let mut dealt = 0;
    for (_, event) in &events {
        if let What::Dealt { cards } = &event.what && let Seen::Seats(seats) = &event.seen && let Some(&owner) = seats.first() {
            hands[owner - 1] = cards.clone();
            dealt += 1;
        }
    }
    let mut start = hands.clone();
    let mut found = Vec::new();
    if dealt < 4 { return (start, found) }
    let (mut top, mut passed, mut out): (Option<(usize, Combo)>, Vec<usize>, Vec<usize>) = (None, Vec::new(), Vec::new());
    let mut started = false;
    for &(at, event) in &events {
        let decide = |hands: &Vec<Vec<Card>>, act: Act, did: Vec<Card>, passed: &Vec<usize>, top: &Option<(usize, Combo)>| {
            let mut table = Game::with_hands(Rules::default(), hands.clone(), level, seat);
            table.stage = match &act { Act::Return { to } => Stage::Return { owed: vec![(seat, *to)], lead: *to }, _ => Stage::Play { turn: seat, top: top.clone(), passed: passed.clone() } };
            let ask = Ask { seat, act: act.clone() };
            let code = bot::choose(&table, &ask).cards;
            let held = hands[seat - 1].clone();
            let mut options: Vec<Combo> = match &act {
                Act::Follow { top, .. } => beating(&held, level, top),
                Act::Lead => plays(&held, level),
                Act::Return { .. } => held.iter().filter(|card| card.rank <= 10).map(|card| Combo { kind: Kind::Single, rank: card.power(level), face: card.rank, cards: vec![*card] }).collect(),
            };
            options.sort_by_key(|combo| (combo.class(), combo.rank, combo.cards.len()));
            options.dedup_by(|a, b| a.cards == b.cards);
            Decision { at, held, act, did, code, options }
        };
        match &event.what {
            What::Tribute { from, to, card } => {
                take(&mut hands[from - 1], &[*card]);
                hands[to - 1].push(*card);
                super::sort_hand(&mut hands[to - 1], level);
            }
            What::Returned { from, to, card } => {
                if *from == seat { found.push(decide(&hands, Act::Return { to: *to }, vec![*card], &passed, &top)) }
                take(&mut hands[from - 1], &[*card]);
                hands[to - 1].push(*card);
                super::sort_hand(&mut hands[to - 1], level);
            }
            What::Leads { .. } => {
                // The hands as the play began: after the tribute and the cards given back.
                if !started { (start, started) = (hands.clone(), true) }
                (top, passed) = (None, Vec::new());
            }
            What::Wind { .. } => (top, passed) = (None, Vec::new()),
            What::Played { seat: by, combo } => {
                if *by == seat {
                    let act = match &top { Some((on, played)) => Act::Follow { top: played.clone(), by: *on }, None => Act::Lead };
                    found.push(decide(&hands, act, combo.cards.clone(), &passed, &top));
                }
                take(&mut hands[by - 1], &combo.cards);
                (top, passed) = (Some((*by, combo.clone())), Vec::new());
            }
            What::Out { seat: gone, .. } => out.push(*gone),
            What::Passed { seat: by } => {
                if *by == seat && let Some((on, played)) = &top { found.push(decide(&hands, Act::Follow { top: played.clone(), by: *on }, Vec::new(), &passed, &top)) }
                passed.push(*by);
                // As `Game::passed` has it: the trick is won when all still in but the one who played passed on it.
                if let Some((on, _)) = &top && (1..=4).filter(|other| other != on && !out.contains(other) && !passed.contains(other)).count() == 0 { (top, passed) = (None, Vec::new()) }
            }
            _ => {}
        }
    }
    for held in &mut start { super::sort_hand(held, level) }
    (start, found)
}


fn listed(combos: &[&Combo]) -> String {
    combos.iter().map(|combo| format!("[{}]（{}）", cards_in_words(&combo.cards), combo.line())).collect::<Vec<_>>().join("、")
}

fn who(seat: usize, me: usize) -> String {
    if seat == me { format!("{seat} 号（我）") } else if seat == partner(me) { format!("{seat} 号（对家）") } else { format!("{seat} 号（对手）") }
}

/// The record a model is given to review how `seat` played hand `hand`: empty when the hand is not over.
pub fn record(game: &Game, seat: usize, hand: usize) -> String {
    let events: Vec<(usize, &Event)> = game.log.iter().enumerate().filter(|(_, event)| event.hand == hand).collect();
    let Some(ended) = events.iter().find_map(|(_, event)| match &event.what { What::Ended { .. } => Some(event.line()), _ => None }) else { return String::new() };
    let level = events.iter().find_map(|(_, event)| match event.what { What::Hand { level, .. } => Some(level), _ => None }).unwrap_or(2);
    let (start, mine) = decisions(game, seat, hand);
    let foes: Vec<String> = (1..=4).filter(|other| team(*other) != team(seat)).map(|other| format!("{other} 号")).collect();
    let mut text = format!(
        "掼蛋第 {hand} 把的复盘材料。我是 {seat} 号，对家是 {} 号，对手是 {}；出牌顺序 1→2→3→4→1。这一把打 {}，{} 比 A 大、比小王小，红桃 {} 是逢人配（能当王以外的任何牌）。\n结果：{ended}\n",
        partner(seat), foes.join("和"), rank_name(level), rank_name(level), rank_name(level)
    );
    text += "\n【起手牌】（进贡、还贡之后；别家的牌是复盘时才看得到的）\n";
    for other in 1..=4 { text += &format!("{}：{}\n", who(other, seat), hand_in_words(&start[other - 1], level)) }
    // Every play in order, numbered, a line between tricks.
    text += "\n【出牌顺序】\n";
    let mut step = 0;
    let mut numbers = std::collections::HashMap::new();
    for (at, event) in &events {
        let line = match &event.what {
            What::Played { .. } | What::Passed { .. } => {
                step += 1;
                numbers.insert(*at, step);
                format!("{step}. {}", event.line())
            }
            What::Tribute { .. } | What::Resisted { .. } | What::Returned { .. } | What::Leads { .. } | What::Wind { .. } | What::Out { .. } | What::Said { .. } => format!("   {}", event.line()),
            _ => continue,
        };
        text += &line;
        text.push('\n');
    }
    text += &format!("\n【我的每一次决定】（共 {} 次）\n", mine.len());
    for (number, decision) in mine.iter().enumerate() {
        let step = numbers.get(&decision.at).map_or(String::new(), |step| format!("，出牌顺序第 {step} 步"));
        text += &format!("\n第 {} 次{step}：\n", number + 1);
        text += &format!("  我手里（{} 张）：{}\n", decision.held.len(), hand_in_words(&decision.held, level));
        let left: Vec<String> = (1..=4).filter(|other| *other != seat).map(|other| {
            let before = start[other - 1].len() as isize - events.iter().filter(|(at, event)| *at < decision.at && matches!(&event.what, What::Played { seat: by, .. } if *by == other)).map(|(_, event)| match &event.what { What::Played { combo, .. } => combo.cards.len() as isize, _ => 0 }).sum::<isize>();
            format!("{} {before} 张", who(other, seat))
        }).collect();
        text += &format!("  别家剩：{}\n", left.join("，"));
        let (bombs, plain): (Vec<&Combo>, Vec<&Combo>) = decision.options.iter().partition(|combo| combo.kind.bomb());
        match &decision.act {
            Act::Return { to } => text += &format!("  {to} 号向我进贡，我要还一张 10 或更小的牌。能还的：{}\n", decision.options.iter().map(|combo| cards_in_words(&combo.cards)).collect::<Vec<_>>().join(" ")),
            Act::Lead => {
                text += "  桌上：新的一轮，我先出。\n";
                let mut kinds = Vec::new();
                for kind in super::KINDS {
                    let of: Vec<&Combo> = decision.options.iter().filter(|combo| combo.kind == kind).take(3).collect();
                    if !of.is_empty() { kinds.push(format!("{}：{}", kind.label(), listed(&of))) }
                }
                text += &format!("  能出的（每种最小的几手）：{}\n", kinds.join("；"));
            }
            Act::Follow { top, by } => {
                text += &format!("  桌上：{}出的 {}（{}），压过它或者不出。\n", who(*by, seat), top.line(), cards_in_words(&top.cards));
                if decision.options.is_empty() { text += "  能压过的：没有。\n" } else {
                    if !plain.is_empty() { text += &format!("  能压过的（从小到大）：{}\n", listed(&plain[..plain.len().min(LISTED)])) }
                    if !bombs.is_empty() { text += &format!("  能压过的炸弹：{}\n", listed(&bombs[..bombs.len().min(BOMBS)])) }
                }
            }
        }
        let words = |cards: &[Card]| if cards.is_empty() { "不出".to_string() } else { cards_in_words(cards) };
        text += &format!("  代码玩家会：{}\n  我：{}\n", words(&decision.code), words(&decision.did));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guandan::{Answer, Goal};

    /// A hand played through by the code player, seat 1 reviewed.
    fn played(seed: u64) -> Game {
        let mut game = Game::new(Rules { goal: Goal::To { level: 6 } }, seed);
        while let Some(ask) = game.pending().first().cloned() {
            if game.log.iter().filter(|event| matches!(event.what, What::Ended { .. })).count() >= 2 { break }
            let answer = bot::choose(&game, &ask);
            game.answer(ask.seat, answer).unwrap();
        }
        game
    }

    #[test]
    fn a_hand_is_replayed_from_the_log_as_it_was_played() {
        for seed in 0..8 {
            let game = played(seed);
            for hand in [1, 2] {
                let (start, mine) = decisions(&game, 1, hand);
                assert!(start.iter().all(|held| held.len() == crate::guandan::HAND), "seed {seed}, hand {hand}");
                assert!(!mine.is_empty());
                for decision in &mine {
                    // What it held is what it played from, and the code player's choice is among what would do.
                    let mut held = decision.held.clone();
                    assert!(take(&mut held, &decision.did), "seed {seed}");
                    assert!(decision.code.is_empty() || decision.options.iter().any(|combo| combo.cards == decision.code) || matches!(decision.act, Act::Lead), "seed {seed}: {decision:?}");
                    // The seat was the code player, so it did what the code player would.
                    assert_eq!(decision.did, decision.code, "seed {seed}, hand {hand}, at {}", decision.at);
                }
            }
        }
    }

    #[test]
    fn the_record_says_what_was_held_and_allowed_at_each_decision() {
        let game = played(3);
        let text = record(&game, 1, 1);
        assert!(text.contains("我是 1 号，对家是 3 号，对手是 2 号和4 号") && text.contains("【起手牌】") && text.contains("1 号（我）：") && text.contains("2 号（对手）："), "{text}");
        assert!(text.contains("【出牌顺序】\n") && text.contains("1. ") && text.contains("第 1 次") && text.contains("代码玩家会：") && text.contains("  我："));
        assert!(record(&game, 1, 9).is_empty(), "a hand not played is not reviewed");
        // A decision against a play lists what beats it, or says nothing does.
        assert!(text.contains("能压过的") || !text.contains("压过它或者不出"));
        let _ = Answer::pass();
    }
}
