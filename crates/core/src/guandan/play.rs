//! What a model at the table is told and asked, and how its answer is read.
//!
//! A seat is one model, asked one decision at a time, as in `werewolf::play`. `system` is who it is and the rules, the
//! same for the seat all game; `prompt` is what it has seen of this hand so far, in the order it happened (so a seat's
//! every request in a hand begins with the words of the one before and a service can read them from its cache), then
//! what it holds and what it is asked. Following a play, it is handed every play of its hand that beats it, as the
//! rules count them: a model reads a hand of 27 well enough, and finds what beats a play badly. `decide` asks, reads,
//! and holds the answer against the rules on a copy of the game; what does not pass is asked once more with the
//! reason, and what still does not pass is the code player's choice (`bot::choose`), said so in `Decided::fell_back`.

use super::{Act, Answer, Ask, Card, Combo, Event, Game, Kind, What, beating, bot, cards_in_words, match_cards, partner, plays, rank_name, sort_hand, team};
use crate::explore::{object, text};
use serde_json::Value;

/// How many times a seat is asked one decision before it is decided for it.
pub const TRIES: usize = 2;
/// How many plays that beat the one on the table a seat is shown, the lowest first.
const OFFERED: usize = 14;

/// Who the seat is, and the rules of the table.
pub fn system(seat: usize) -> String {
    let mate = partner(seat);
    let foes: Vec<String> = (1..=4).filter(|other| team(*other) != team(seat)).map(|other| format!("{other} 号")).collect();
    format!(
        "你在打掼蛋（两副牌 108 张，四人两队，每人 27 张），你是 {seat} 号，对家（队友）是 {mate} 号，对手是 {}。出牌顺序 1→2→3→4→1。\n\
规则：\n\
- 每队有自己的级数，从 2 开始；每一把打上一把赢的那队的级（第一把打 2）。当前级的牌（级牌）比 A 大、比小王小；两张红桃级牌是逢人配，可以当除大小王以外的任何牌。\n\
- 单张、对子、三张、三带二（比三张）、顺子（正好 5 张连续）、三连对（3 个连续的对子）、钢板（2 个连续的三张）。连着的牌按本来的顺序排，级牌在本来的位置；A 可以在最前（A2345、AA2233、AAA222）或最后（10JQKA、QQKKAA、KKKAAA）；王不能进顺子。\n\
- 跟牌要出同样的牌型、同样张数、更大的牌；炸弹压任何非炸弹。炸弹从小到大：4 张 < 5 张 < 同花顺 < 6 张 < 7 张 < 8 张 …… < 四大天王（两张小王两张大王）；张数一样比点数。\n\
- 其他三家都不出，最后出牌的人收这一轮，接着先出；他刚好出完，由他的对家接风先出。\n\
- 一队两人都出完，或三人出完，这一把结束。头游的队升级：对家二游升 3 级，三游升 2 级，末游升 1 级。\n\
- 下一把开始前输家进贡：末游把手里除红桃级牌外最大的一张给头游；双下时两人都进贡，大的给头游。收到进贡的人还一张 10 或更小的牌。进贡的人手里有两张大王就抗贡，不进贡。\n\
你要和对家配合：对家出的牌一般不必去压，让他走；对手快出完时要拦住他；大牌和炸弹留到关键时候。\n\
每次只回答一个 JSON 对象，不要任何其他文字：cards 是你要出的牌，按手牌里的写法（如 \"♠3\"、\"♥10\"、\"小王\"），不出写 []；kind 是牌型（一组牌能读成两种牌型时写，比如钢板还是三连对），可以省略；thought 用一两句话写你的打算，只有你自己看得见；words 是你在牌桌上说的一句话，可以写空字符串，不能透露你的手牌。",
        foes.join("和")
    )
}

/// A hand as a seat is shown it: by rank from the highest, the wild hearts named.
pub fn hand_in_words(cards: &[Card], level: u8) -> String {
    let mut cards = cards.to_vec();
    sort_hand(&mut cards, level);
    let mut groups: Vec<(u8, Vec<Card>)> = Vec::new();
    for card in cards {
        let key = if card.wild(level) { 0 } else { card.rank };
        match groups.iter_mut().find(|(rank, _)| *rank == key) {
            Some((_, group)) => group.push(card),
            None => groups.push((key, vec![card])),
        }
    }
    groups.iter().map(|(rank, group)| {
        let named = if *rank == 0 { format!("逢人配（红桃{}）", rank_name(level)) } else if *rank == level { format!("{}（级牌）", rank_name(*rank)) } else { rank_name(*rank) };
        format!("{named}：{}", cards_in_words(group))
    }).collect::<Vec<_>>().join("；")
}

/// The earlier hands in a line each, then what the seat saw of this one.
fn seen(game: &Game, seat: usize) -> String {
    let mut lines: Vec<String> = game.view(seat).filter(|event| event.hand < game.hand && matches!(event.what, What::Ended { .. })).map(|event| format!("第 {} 把：{}", event.hand, event.line())).collect();
    lines.extend(game.view(seat).filter(|event| event.hand == game.hand && !matches!(event.what, What::Dealt { .. })).map(Event::line));
    lines.join("\n")
}

/// What the seat has seen, holds and is asked.
pub fn prompt(game: &Game, ask: &Ask) -> String {
    let seat = ask.seat;
    let left = (1..=4).map(|other| {
        let who = if other == seat { "你" } else if other == partner(seat) { "对家" } else { "对手" };
        let count = game.holds(other).len();
        if count == 0 { format!("{other} 号（{who}）已出完") } else { format!("{other} 号（{who}）{count} 张") }
    }).collect::<Vec<_>>().join("，");
    let hand = game.holds(seat);
    format!(
        "这一把到现在为止，按发生的顺序：\n{}\n\n现在打 {}，红桃 {} 是逢人配。各家剩的牌：{left}。\n你的手牌（{} 张）：{}\n\n{}",
        seen(game, seat), rank_name(game.level), rank_name(game.level), hand.len(), hand_in_words(hand, game.level), question(game, ask)
    )
}

fn listed(combos: &[&Combo]) -> String {
    combos.iter().map(|combo| format!("[{}]（{}）", cards_in_words(&combo.cards), combo.line())).collect::<Vec<_>>().join("、")
}

fn question(game: &Game, ask: &Ask) -> String {
    let hand = game.holds(ask.seat);
    let answer = "{\"thought\": \"…\", \"cards\": [\"♠3\", \"♣3\"], \"kind\": \"对子\", \"words\": \"\"}";
    match &ask.act {
        Act::Return { to } => format!("你收到 {to} 号的进贡，现在要还给他一张 10 或更小的牌（cards 写一张）。\n输出：{{\"thought\": \"…\", \"cards\": [\"♠3\"], \"words\": \"\"}}"),
        Act::Lead => {
            // A few of each kind the hand holds, the lowest first, so a lead is chosen among what is there.
            let all = plays(hand, game.level);
            let mut kinds: Vec<String> = Vec::new();
            for kind in [Kind::Pair, Kind::Trips, Kind::FullHouse, Kind::Straight, Kind::Tube, Kind::Plate, Kind::Bomb, Kind::StraightFlush, Kind::Jokers] {
                let mut of: Vec<&Combo> = all.iter().filter(|combo| combo.kind == kind).collect();
                if of.is_empty() { continue }
                of.sort_by_key(|combo| (combo.class(), combo.rank));
                of.truncate(3);
                kinds.push(format!("{}：{}", kind.label(), listed(&of)));
            }
            let held = if kinds.is_empty() { String::new() } else { format!("你手里有的牌型举例（每种最小的几手）：\n{}\n", kinds.join("\n")) };
            format!("轮到你先出，新的一轮，出任何一种牌型都行（不能不出）。\n{held}输出：{answer}")
        }
        Act::Follow { top, by } => {
            let whose = if *by == partner(ask.seat) { "对家" } else { "对手" };
            let mut options = beating(hand, game.level, top);
            options.sort_by_key(|combo| (combo.class(), combo.rank));
            let (bombs, plain): (Vec<&Combo>, Vec<&Combo>) = options.iter().partition(|combo| combo.kind.bomb());
            let mut offered = String::new();
            if !plain.is_empty() { offered += &format!("能压过的出法（从小到大）：{}\n", listed(&plain[..plain.len().min(OFFERED)])) }
            if !bombs.is_empty() { offered += &format!("能压过的炸弹：{}\n", listed(&bombs[..bombs.len().min(OFFERED / 2)])) }
            if offered.is_empty() { offered = "你没有能压过的牌，只能不出：cards 写 []。\n".into() }
            format!("{by} 号（{whose}）出了 {}：{}。轮到你：压过它，或者不出。\n{offered}输出：{answer}", top.line(), cards_in_words(&top.cards))
        }
    }
}

/// The cards a seat wrote, as a list or in one string; `[]`, 「不出」 or `pass` for none.
fn written(item: &Value) -> Result<Vec<(u8, Option<super::Suit>)>, String> {
    let words: Vec<String> = match &item["cards"] {
        Value::Array(cards) => cards.iter().map(|card| card.as_str().map_or_else(|| card.to_string(), str::to_string)).collect(),
        Value::String(cards) => cards.split([' ', ',', '，', '、']).filter(|card| !card.trim().is_empty()).map(str::to_string).collect(),
        Value::Null => Vec::new(),
        other => return Err(format!("cards 要写成一组牌，比如 [\"♠3\", \"♣3\"]，不是 {other}。")),
    };
    if words.len() == 1 && ["不出", "过", "pass", "PASS", "Pass", "要不起"].contains(&words[0].trim()) { return Ok(Vec::new()) }
    words.iter().map(|word| Card::read(word).ok_or_else(|| format!("「{word}」不是一张牌：牌写成 ♠3、♥10、♣J、小王、大王 这样。"))).collect()
}

/// The answer a seat wrote, its cards matched to what it holds.
pub fn read(reply: &str, game: &Game, seat: usize) -> Result<Answer, String> {
    let item = object(reply)?;
    let cards = match_cards(&written(&item)?, game.holds(seat), game.level)?;
    let kind = item["kind"].as_str().and_then(Kind::read);
    Ok(Answer { cards, kind, words: text(&item, "words"), thought: text(&item, "thought") })
}

/// What came of asking a seat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decided {
    pub answer: Answer,
    /// How many times it was asked.
    pub tries: usize,
    /// Why the answer is not the seat's own, when it is not.
    pub fell_back: Option<String>,
}

/// Asks the seat of `ask` until an answer holds or `TRIES` are spent. `model(system, turns)` is the seat's model:
/// the turns alternate, the seat's first. An error of the model itself (the network, the service) is the caller's.
pub fn decide(game: &Game, ask: &Ask, model: &dyn Fn(&str, &[&str]) -> Result<String, String>) -> Result<Decided, String> {
    let system = system(ask.seat);
    let mut turns = vec![prompt(game, ask)];
    let mut why = String::new();
    for tries in 1..=TRIES {
        let reply = model(&system, &turns.iter().map(String::as_str).collect::<Vec<_>>())?;
        match read(&reply, game, ask.seat).and_then(|answer| game.clone().answer(ask.seat, answer.clone()).map(|()| answer)) {
            Ok(answer) => return Ok(Decided { answer, tries, fell_back: None }),
            Err(error) => {
                turns.push(reply);
                turns.push(format!("这个回答没有被接受：{error}\n请按要求重新回答，只输出一个 JSON 对象。"));
                why = error;
            }
        }
    }
    Ok(Decided { answer: bot::choose(game, ask), tries: TRIES, fell_back: Some(why) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guandan::{Goal, Rules, Suit};
    use std::cell::RefCell;

    fn cards(words: &str) -> Vec<Card> {
        words.split_whitespace().map(|word| { let (rank, suit) = Card::read(word).unwrap(); Card::new(rank, suit.unwrap_or(Suit::Spades)) }).collect()
    }

    fn table() -> Game {
        Game::with_hands(Rules { goal: Goal::One }, vec![cards("♠3 ♣3 ♠9 ♥2 大王"), cards("♠4 ♣4 ♠K"), cards("♠5 ♠Q"), cards("♠6 ♠J")], 2, 1)
    }

    #[test]
    fn a_seat_is_shown_its_hand_and_what_beats_the_play() {
        let mut game = table();
        let lead = prompt(&game, &game.pending()[0]);
        assert!(lead.contains("大王：大王；逢人配（红桃2）：♥2；9：♠9；3：♠3 ♣3") && lead.contains("对子：[♠3 ♣3]（对子 3）"), "{lead}");
        assert!(system(1).contains("对家（队友）是 3 号") && system(1).contains("2 号和4 号"));
        game.answer(1, Answer { cards: cards("♠3 ♣3"), thought: "先走小对".into(), words: "来吧".into(), ..Answer::default() }).unwrap();
        let follow = prompt(&game, &game.pending()[0]);
        assert!(follow.contains("1 号说：来吧") && !follow.contains("先走小对") && follow.contains("1 号（对手）出了 对子 3：♠3 ♣3"), "{follow}");
        assert!(follow.contains("能压过的出法（从小到大）：[♠4 ♣4]（对子 4）"), "{follow}");
    }

    #[test]
    fn what_a_seat_is_asked_grows_at_its_end_within_a_hand() {
        let mut game = table();
        let before = prompt(&game, &game.pending()[0]);
        game.answer(1, Answer::cards(cards("♠9"))).unwrap();
        for seat in [2, 3, 4] { game.answer(seat, Answer::pass()).unwrap() }
        let after = prompt(&game, &game.pending()[0]);
        let seen = before.split("\n\n现在打").next().unwrap();
        assert!(after.starts_with(seen), "{before}\n---\n{after}");
    }

    #[test]
    fn answers_are_read_as_models_write_them() {
        let game = table();
        let read = |reply: &str| read(reply, &game, 1);
        assert_eq!(read("```json\n{\"cards\": [\"♠3\", \"梅花3\"], \"kind\": \"对子\"}\n```").unwrap().cards, cards("♠3 ♣3"));
        assert_eq!(read("{\"cards\": \"3 3\"}").unwrap().cards, cards("♠3 ♣3"));
        assert_eq!(read("{\"cards\": [\"不出\"]}").unwrap().cards, vec![]);
        assert_eq!(read("{\"cards\": [\"♥2\"], \"kind\": \"单张\"}").unwrap(), Answer { cards: cards("♥2"), kind: Some(Kind::Single), ..Answer::default() });
        assert!(read("{\"cards\": [\"♠K\"]}").unwrap_err().contains("没有 ♠K"));
        assert!(read("{\"cards\": [\"王\"]}").unwrap_err().contains("不是一张牌"));
    }

    #[test]
    fn an_answer_against_the_rules_is_asked_again_then_decided() {
        let game = table();
        let ask = game.pending()[0].clone();
        let heard = RefCell::new(Vec::new());
        let replies = RefCell::new(vec!["{\"cards\": [\"♠3\", \"♠9\"]}", "{\"cards\": []}"].into_iter());
        let decided = decide(&game, &ask, &|_, turns| { heard.borrow_mut().push(turns.len()); Ok(replies.borrow_mut().next().unwrap().into()) }).unwrap();
        assert_eq!(*heard.borrow(), vec![1, 3]);
        assert!(decided.fell_back.unwrap().contains("不能不出") && !decided.answer.cards.is_empty());
        assert!(decide(&game, &ask, &|_, _| Err("连不上".into())).is_err());
    }

    #[test]
    fn a_hand_of_scripted_models_ends() {
        let mut game = Game::new(Rules { goal: Goal::One }, 7);
        // A model that plays the first play it is offered, or passes, or leads the lowest group offered, or its first card.
        let model = |_: &str, turns: &[&str]| -> Result<String, String> {
            let last = turns[turns.len() - 1];
            let first = last.split("出法（从小到大）：[").nth(1).or_else(|| last.split("：[").nth(1)).and_then(|rest| rest.split(']').next());
            let single = || last.contains("先出").then(|| last.split("张）：").nth(1).and_then(|rest| rest.split('：').nth(1)).and_then(|rest| rest.split(['；', ' ', '\n']).next())).flatten();
            let cards = first.or_else(single).map_or(String::new(), |cards| cards.split(' ').map(|card| format!("\"{card}\"")).collect::<Vec<_>>().join(", "));
            Ok(format!("{{\"thought\": \"…\", \"cards\": [{cards}], \"words\": \"\"}}"))
        };
        let mut fell = 0;
        while let Some(ask) = game.pending().first().cloned() {
            let decided = decide(&game, &ask, &model).unwrap();
            fell += decided.fell_back.is_some() as usize;
            game.answer(ask.seat, decided.answer).unwrap();
        }
        assert!(game.over() && fell == 0, "{fell} decided for the seat");
    }
}
