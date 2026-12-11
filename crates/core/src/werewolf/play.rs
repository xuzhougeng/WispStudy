//! What a model at the table is told and asked, and how its answer is read.
//!
//! A seat is one model, asked one decision at a time. `system` is who it is and the rules, the same for the seat all
//! game; `prompt` is what it has seen so far (`Game::view`, in the order it happened, so a seat's every request begins
//! with the words of the one before and a service can read them from its cache) and then the decision asked; `read`
//! takes the JSON it answers with. `decide` asks, reads, and holds the answer against the rules on a copy of the game:
//! what does not pass is asked once more, the reply and the reason after it as a turn of the talk, and what still does
//! not pass is the least the rules allow (`least`), said so in `Decided::fell_back`. A speech is asked with what it
//! stands on beside its words (`Stand`: a claimed role, a reported check, the seat it goes after), for the window's
//! stage; the others are told the words alone. A speech the person typed has no such marks: `stand_in` reads them
//! out of its words, by rules and no model, missing a mark rather than making one up.

use super::{Act, Answer, Ask, Check, Game, Role, Side, Stage, Stand, What, Win, seats_in_words};
use crate::explore::{object, text};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

/// How many times a seat is asked one decision before it is decided for it.
pub const TRIES: usize = 2;
/// How long a speech is asked to be.
const SPEECH: &str = "80 到 200 字";
/// What a speech is asked to mark beside its words.
const STAND: &str = "claim、check、aim 照 words 里说的填，和 words 一致就行，不必是真话：claim 是这段话里你声称的身份（预言家、女巫、猎人、守卫、村民），没声称写 null；check 是这段话里你报出的查验结果，写成 {\"seat\": 3, \"wolf\": true}（true 是查杀，false 是金水），没报写 null；aim 是这段话最针对的一名玩家（指认、怀疑、要求大家投他），写座位号，没有写 null。";

/// Who the seat is, and the rules of the table it sits at.
pub fn system(game: &Game, seat: usize) -> String {
    let role = game.role(seat);
    let has = |wanted: Role| game.seats.iter().any(|seat| seat.role == wanted);
    let makeup = [Role::Wolf, Role::Seer, Role::Witch, Role::Hunter, Role::Guard, Role::Villager].iter().filter_map(|&role| {
        let count = game.seats.iter().filter(|seat| seat.role == role).count();
        (count > 0).then(|| format!("{count} {}", role.label()))
    }).collect::<Vec<_>>().join("、");
    let win = match game.rules.win {
        Win::Edge => "狼人杀光所有村民，或杀光所有神职（预言家、女巫、猎人、守卫），狼人阵营获胜（屠边）",
        Win::City => "狼人杀光所有好人，狼人阵营获胜（屠城）",
    };
    let mut rules = vec!["夜里狼人一起选一名玩家击杀，可以空刀：每只狼依次表态，后面的狼看得见前面的话，刀票多的人被刀，平票按最后表态的那只狼。"];
    if has(Role::Seer) { rules.push("预言家每晚查验一名玩家，得知他是狼人还是好人。") }
    if has(Role::Witch) { rules.push("女巫有一瓶解药、一瓶毒药，一晚最多用一瓶；解药没用时她知道当晚谁被刀，不能自救；毒药能毒死任何一名玩家。") }
    if has(Role::Guard) { rules.push("守卫每晚守护一名玩家（可以守自己），被守护的人不会被狼刀死；不能连续两晚守同一人；同一人被守护又被解药救，仍会死亡。") }
    if has(Role::Hunter) { rules.push("猎人出局时可以开枪带走一名玩家，被毒死时不能开枪。") }
    rules.push("天亮时只公布谁死了，不公布死因和身份。第一夜的死者、白天出局的人和被猎人带走的人有遗言。");
    rules.push("白天活着的人从随机一位开始轮流发言，然后同时投票，得票最多的人被放逐；平票的人再各发言一次，其余人在他们中间再投，仍平票则无人出局。出局的人不公开身份。");
    let rules = rules.iter().map(|rule| format!("- {rule}")).collect::<Vec<_>>().join("\n");
    let side = match role.side() {
        Side::Wolves => "你和狼队友要藏住身份：白天装成好人，把好人引向放逐好人。你可以说谎，可以冒充任何身份，包括跳预言家、报假查验。",
        Side::Village => "你要从发言和投票里找出狼人并放逐他们。狼人会说谎，会冒充身份，包括冒充预言家。",
    };
    let own = match role {
        Role::Wolf => "夜里你看得见狼队友说的话和他们想刀谁。",
        Role::Seer => "查验结果只有你知道；要不要、什么时候公开身份和结果，由你判断。",
        Role::Witch => "用药只有你知道；要不要公开身份，由你判断。",
        Role::Guard => "守护只有你知道；要不要公开身份，由你判断。",
        Role::Hunter => "要不要公开身份，由你判断；开枪时身份会公开。",
        Role::Villager => "你没有夜间能力，靠听发言和看投票推理。",
    };
    format!(
        "你在玩一局 {} 人的狼人杀，你是 {seat} 号玩家，身份是{}。\n本局配置：{makeup}。\n胜负：所有狼人出局，好人阵营获胜；{win}。\n规则：\n{rules}\n{side}{own}\n每次只回答一个 JSON 对象，不要任何其他文字。thought 写你真实的判断，只有你自己看得见；words 是你公开说出的话，可以和 thought 不一样。",
        game.seats.len(), role.label()
    )
}

/// What the seat has seen, and the decision it is asked.
pub fn prompt(game: &Game, ask: &Ask) -> String {
    let seen = game.view(ask.seat).map(|event| event.line()).collect::<Vec<_>>().join("\n");
    format!("到现在为止你知道的，按发生的顺序：\n{seen}\n\n现在活着的：{}。\n\n{}", seats_in_words(&game.living()), question(game, ask))
}

fn question(game: &Game, ask: &Ask) -> String {
    let options = seats_in_words(&ask.options);
    let pick = "{\"thought\": \"…\", \"pick\": 3}";
    let say = "{\"thought\": \"…\", \"words\": \"…\", \"claim\": null, \"check\": null, \"aim\": null}";
    match &ask.act {
        Act::Guard => format!("现在是夜里，你是守卫。今晚守护谁？可选：{options}；不守写 null。\n输出：{pick}"),
        Act::Bite => format!("现在是夜里，狼队选今晚刀谁，上面有狼队友今晚已经说的话。words 是你对狼队友说的一两句话，只有狼队看得见；pick 是你想刀的座位，可选：{options}，空刀写 null。\n输出：{{\"thought\": \"…\", \"words\": \"…\", \"pick\": 3}}"),
        Act::Check => format!("现在是夜里，你是预言家。今晚查验谁？可选：{options}。\n输出：{pick}"),
        Act::Brew { victim, antidote, poison } => {
            let told = match victim {
                Some(victim) if *victim == ask.seat => "今晚被刀的是你自己，女巫不能自救。".to_string(),
                Some(victim) => format!("今晚 {victim} 号被刀了。"),
                None if game.antidote => "今晚没有人被刀。".into(),
                None => "解药已经用过，你不知道今晚谁被刀。".into(),
            };
            let antidote = if *antidote { "解药可以用" } else if game.antidote { "解药今晚用不了" } else { "解药已经用过" };
            let poison = if *poison { format!("毒药还在，可以毒：{options}") } else { "毒药已经用过".into() };
            format!("现在是夜里，你是女巫。{told}{antidote}；{poison}。救人写 save: true；毒人在 pick 写座位号；一晚只能用一瓶；都不用就 save 写 false、pick 写 null。\n输出：{{\"thought\": \"…\", \"save\": false, \"pick\": null}}")
        }
        Act::Shoot => format!("你出局了。你是猎人，可以开枪带走一名玩家，开枪会公开你是猎人。可选：{options}；不开枪写 null。\n输出：{pick}"),
        Act::Talk { pk: false } => format!("现在是第 {} 天白天，轮到你发言。words 是你对全桌说的话，{SPEECH}：可以分析局势、表明或声称身份、指认你怀疑的人、说你要投谁。{STAND}\n输出：{say}", game.day),
        Act::Talk { pk: true } => {
            let tied = match &game.stage { Stage::Talk { order, .. } => order.clone(), _ => Vec::new() };
            format!("{} 平票，现在 PK 发言，之后其余的人在平票的人里再投一次。words 是你对全桌说的话，{SPEECH}。{STAND}\n输出：{say}", seats_in_words(&tied))
        }
        Act::Words => format!("你出局了，请留遗言。words 是你最后对全桌说的话，{SPEECH}。{STAND}\n输出：{say}"),
        Act::Vote { pk } => format!("现在投票放逐一名玩家{}。可选：{options}；弃票写 null。\n输出：{pick}", if *pk { "（PK 投票，只能投平票的人）" } else { "" }),
    }
}

/// The answer a seat wrote: a seat as a number or as words with a number in them, `null` for none.
pub fn read(reply: &str) -> Result<Answer, String> {
    let item = object(reply)?;
    let save = item["save"].as_bool().unwrap_or_else(|| item["save"].as_str() == Some("true"));
    Ok(Answer { pick: seat(&item["pick"]), words: text(&item, "words"), save, thought: text(&item, "thought"), stand: stand(&item) })
}

/// A seat as a number, or as words with a number in them (「3号」).
fn seat(value: &Value) -> Option<usize> {
    match value {
        Value::Number(number) => number.as_u64().map(|number| number as usize),
        Value::String(words) => words.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok(),
        _ => None,
    }
}

/// What a speech marks beside its words, in the forms models write it: a role by its name in either language, a check
/// as an object whose verdict is a flag or a word (查杀 / 金水), a seat as `seat` reads it. What cannot be read is none.
fn stand(item: &Value) -> Stand {
    let claim = item["claim"].as_str().and_then(|words| {
        let words = words.to_lowercase();
        let names: [(&[&str], Role); 6] = [(&["预言", "seer"], Role::Seer), (&["女巫", "witch"], Role::Witch), (&["猎人", "hunter"], Role::Hunter), (&["守卫", "guard"], Role::Guard), (&["狼", "wolf"], Role::Wolf), (&["村民", "平民", "villager"], Role::Villager)];
        names.iter().find(|(said, _)| said.iter().any(|name| words.contains(name))).map(|(_, role)| *role)
    });
    let found = &item["check"];
    let wolf = match &found["wolf"] {
        Value::Bool(wolf) => Some(*wolf),
        Value::String(words) if ["狼", "查杀", "true", "wolf"].iter().any(|word| words.to_lowercase().contains(word)) => Some(true),
        Value::String(words) if ["好人", "金水", "false", "good"].iter().any(|word| words.to_lowercase().contains(word)) => Some(false),
        _ => None,
    };
    let check = seat(&found["seat"]).zip(wolf).map(|(seat, wolf)| Check { seat, wolf });
    Stand { claim, check, aim: seat(&item["aim"]) }
}

/// A role claimed in so many words: 我是预言家, 我跳女巫, 我的底牌是村民, I'm the seer. Not 我不是预言家.
static CLAIMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:我(?:才|就|真的|只)?是(?:\s*\d+\s*号)?(?:一个|一名|个|一张)?(?:普通的?|真的?|真正的?|纯)?|我(?:要)?跳|我的?(?:身份|底牌)是|\bi(?:'m| am)(?: the| a| an)?|\bi claim(?: the)?)\s*(预言家|女巫|猎人|守卫|村民|平民|seer|witch|hunter|guard|villager)").unwrap());
/// A check a seer reports, the seat before its verdict: 验了 3 号，他是狼人; 5 号查杀; 3 号是我的金水; 给 3 号金水; 5 号是狼.
/// Not 4 号给我查杀: that is a check reported on the speaker.
static CHECKED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:(?:验|查验|查)了?\s*|给\s*|checked\s+)(\d+)\s*号?[^。！!？?.\d]{0,20}?(查杀|金水|狼|好人|wolf|good)|(\d+)\s*号\s*(?:是\s*)?(?:我的?\s*)?(查杀|金水)|(\d+)\s*号?\s*(?:是|is)\s*(?:a\s+)?(狼|好人|wolf|good)").unwrap());
/// The same, the verdict first: 查杀 5 号, 金水是 3 号.
static VERDICT_FIRST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(查杀|金水)\s*(?:是|给|了)?\s*(\d+)\s*号").unwrap());
/// A seat a speech goes after, in the order it is looked for: the one it votes for (its last word on it: a speech
/// weighs seats and then says), one it calls a wolf, one the speaker suspects in its own name, the one that reported the
/// speaker a wolf. A seat another is said to suspect (3号踩4号) is someone else's.
static AIMED: LazyLock<[Regex; 4]> = LazyLock::new(|| [
    r"(?:投|出|推|放逐|归票|跟票|票给|vote(?:\s+for)?|vote\s+out)\s*(?:给\s*)?(\d+)\s*号?",
    r"(\d+)\s*号?\s*(?:是|就是|肯定是|像|很|is)\s*(?:a\s+|the\s+)?(?:狼|悍跳|wolf)",
    r"我\s*(?:比较|更|最)?\s*(?:怀疑|踩|点|盯|suspect)\s*(\d+)\s*号?",
    r"(\d+)\s*号?\s*给我\s*(?:发\s*)?查杀",
].map(|rule| Regex::new(rule).unwrap()));

/// What a speech the person typed stands on, read out of its words for the stage as a model's marks are given: the
/// role it claims, a check it reports (only by a seat that claims the seer, in this speech or before: anyone else
/// naming a 金水 repeats someone's), the seat it goes after (else the one it reports a wolf). Seats are written as
/// numbers, 3 号 or 三号; only other seats of the table count.
pub fn stand_in(game: &Game, seat: usize, words: &str) -> Stand {
    let text = numerals(&words.to_lowercase());
    let claim = CLAIMED.captures(&text).and_then(|found| role_named(&found[1]));
    let seer = claim == Some(Role::Seer) || game.log.iter().any(|event| matches!(&event.what, What::Said { seat: by, stand, .. } if *by == seat && stand.claim == Some(Role::Seer)));
    let wolf = |verdict: &str| ["查杀", "狼", "wolf"].contains(&verdict);
    let check = seer.then(|| {
        let after = CHECKED.captures(&text).map(|found| {
            let (number, verdict) = [(1, 2), (3, 4), (5, 6)].into_iter().find_map(|(n, v)| Some((found.get(n)?, found.get(v)?))).expect("one alternative matched");
            (found.get(0).map_or(0, |all| all.start()), number.as_str().parse().ok(), wolf(verdict.as_str()))
        });
        let before = VERDICT_FIRST.captures(&text).map(|found| (found.get(0).map_or(0, |all| all.start()), found[2].parse().ok(), wolf(&found[1])));
        let (_, seat, wolf) = [after, before].into_iter().flatten().min_by_key(|(at, ..)| *at)?;
        Some(Check { seat: seat?, wolf })
    }).flatten();
    let aim = AIMED.iter().enumerate().find_map(|(n, rule)| { let mut found = rule.captures_iter(&text); let found = if n == 0 { found.last() } else { found.next() }; found?[1].parse().ok() }).or(check.filter(|check| check.wolf).map(|check| check.seat));
    let other = |named: &usize| *named != seat && (1..=game.seats.len()).contains(named);
    Stand { claim, check: check.filter(|check| other(&check.seat)), aim: aim.filter(other) }
}

fn role_named(name: &str) -> Option<Role> {
    Some(match name {
        "预言家" | "seer" => Role::Seer,
        "女巫" | "witch" => Role::Witch,
        "猎人" | "hunter" => Role::Hunter,
        "守卫" | "guard" => Role::Guard,
        "村民" | "平民" | "villager" => Role::Villager,
        _ => return None,
    })
}

/// Seats written in Chinese numerals as numbers: 十二号 → 12号, 三号 → 3号.
fn numerals(text: &str) -> String {
    const DIGITS: [&str; 12] = ["十二", "十一", "十", "九", "八", "七", "六", "五", "四", "三", "二", "一"];
    let mut text = text.replace("两号", "2号");
    for (at, digits) in DIGITS.iter().enumerate() {
        text = text.replace(&format!("{digits}号"), &format!("{}号", 12 - at));
    }
    text
}

/// The least the rules allow when a seat gave nothing that passed: passing, or the first seat offered.
pub fn least(ask: &Ask) -> Answer {
    match ask.act {
        Act::Talk { .. } | Act::Words => Answer::say("（没有说话）"),
        _ if ask.may_pass => Answer::pass(),
        _ => Answer { pick: ask.options.first().copied(), ..Answer::default() },
    }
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
    let system = system(game, ask.seat);
    let mut turns = vec![prompt(game, ask)];
    let mut why = String::new();
    for tries in 1..=TRIES {
        let reply = model(&system, &turns.iter().map(String::as_str).collect::<Vec<_>>())?;
        match read(&reply).and_then(|answer| game.clone().answer(ask.seat, answer.clone()).map(|()| answer)) {
            Ok(answer) => return Ok(Decided { answer, tries, fell_back: None }),
            Err(error) => {
                turns.push(reply);
                turns.push(format!("这个回答没有被接受：{error}\n请按要求重新回答，只输出一个 JSON 对象。"));
                why = error;
            }
        }
    }
    Ok(Decided { answer: least(ask), tries: TRIES, fell_back: Some(why) })
}

#[cfg(test)]
mod stand_tests {
    use super::*;

    #[test]
    fn a_speech_is_read_with_what_it_stands_on() {
        let answer = read(r#"{"thought": "我是狼", "words": "我是预言家，昨晚查杀 5 号。", "claim": "预言家", "check": {"seat": 5, "wolf": true}, "aim": "5号"}"#).unwrap();
        assert_eq!(answer.stand, Stand { claim: Some(Role::Seer), check: Some(Check { seat: 5, wolf: true }), aim: Some(5) });
        let answer = read(r#"{"words": "3 号是我的金水。", "claim": "Seer", "check": {"seat": "3", "wolf": "金水"}, "aim": null}"#).unwrap();
        assert_eq!(answer.stand, Stand { claim: Some(Role::Seer), check: Some(Check { seat: 3, wolf: false }), aim: None });
        // Nothing marked, or a verdict that is no verdict: none.
        assert!(read(r#"{"words": "过。"}"#).unwrap().stand.is_empty());
        assert_eq!(read(r#"{"words": "…", "check": {"seat": 3}}"#).unwrap().stand.check, None);
    }

    #[test]
    fn a_typed_speech_is_read_for_what_it_stands_on() {
        let game = Game::seated(super::super::Rules::standard(9), 1);
        let read = |seat: usize, words: &str| stand_in(&game, seat, words);
        let check = |seat: usize, wolf: bool| Some(Check { seat, wolf });
        // A seer's report, in the ways it is said; the seat reported a wolf is the one gone after.
        assert_eq!(read(1, "我是预言家，昨晚验了3号，他是狼人。"), Stand { claim: Some(Role::Seer), check: check(3, true), aim: Some(3) });
        assert_eq!(read(1, "我跳预言家，5号查杀，今天出5号。").check, check(5, true));
        assert_eq!(read(1, "我是预言家，三号是我的金水，我怀疑七号。"), Stand { claim: Some(Role::Seer), check: check(3, false), aim: Some(7) });
        assert_eq!(read(1, "本人真预言家。我是预言家，查杀 8 号！").check, check(8, true));
        assert_eq!(read(2, "I'm the seer. I checked 4 and they are a wolf. Vote 4.").check, check(4, true));
        // Someone else's check, said by a seat that claims no seer, is no check of its own; a check on the speaker is not one.
        assert_eq!(read(1, "6号给3号金水，我暂时认6号。").check, None);
        assert_eq!(read(1, "我是预言家，4号给我查杀，他是悍跳狼。").check, None);
        assert_eq!(read(1, "我是预言家，4号给我查杀，他是悍跳狼。").aim, Some(4));
        // What is not a claim, and seats that are not others of the table.
        assert_eq!(read(1, "我不是预言家，我是村民。").claim, Some(Role::Villager));
        assert!(read(1, "平安夜，信息太少，先听后面。").is_empty());
        assert_eq!(read(1, "我投1号。").aim, None, "its own seat");
        assert_eq!(read(1, "我投15号。").aim, None, "no such seat");
        assert_eq!(read(1, "我觉得5号是狼，今天投5号。").aim, Some(5));
    }

    #[test]
    fn a_speech_names_other_seats_of_the_table() {
        let mut game = Game::seated(super::super::Rules { roles: vec![Role::Wolf, Role::Wolf, Role::Seer, Role::Witch, Role::Villager, Role::Villager], ..super::super::Rules::standard(6) }, 1);
        // Through the night to the first speech.
        while let Some(ask) = game.pending().into_iter().next() {
            if matches!(ask.act, Act::Talk { .. }) { break }
            game.answer(ask.seat, least(&ask)).unwrap();
        }
        let ask = game.pending().into_iter().next().unwrap();
        let mut answer = Answer::say("我跳预言家。");
        answer.stand.aim = Some(ask.seat);
        assert!(game.clone().answer(ask.seat, answer.clone()).unwrap_err().contains("check 和 aim"));
        answer.stand.aim = Some(9);
        assert!(game.clone().answer(ask.seat, answer.clone()).is_err());
        let other = if ask.seat == 1 { 2 } else { 1 };
        answer.stand = Stand { claim: Some(Role::Seer), check: Some(Check { seat: other, wolf: true }), aim: Some(other) };
        game.answer(ask.seat, answer).unwrap();
        assert!(game.log.iter().any(|event| matches!(&event.what, super::super::What::Said { stand, .. } if stand.claim == Some(Role::Seer) && stand.aim == Some(other))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::werewolf::{Rules, What};
    use std::cell::RefCell;

    fn ten() -> Game {
        let roles = "WWWSXHGVVV".chars().map(|letter| match letter { 'W' => Role::Wolf, 'S' => Role::Seer, 'X' => Role::Witch, 'H' => Role::Hunter, 'G' => Role::Guard, _ => Role::Villager }).collect();
        Game::seated(Rules { roles, ..Rules::default() }, 1)
    }

    #[test]
    fn a_seat_is_told_its_role_and_only_what_it_saw() {
        let mut game = ten();
        game.answer(1, Answer { pick: Some(4), words: "先刀预言家".into(), thought: "4 号像预言家".into(), ..Answer::default() }).unwrap();
        let wolf = game.pending().into_iter().find(|ask| ask.seat == 2).unwrap();
        let told = prompt(&game, &wolf);
        assert!(told.contains("1 号狼人：先刀预言家（想刀 4 号）") && !told.contains("4 号像预言家"), "{told}");
        assert!(system(&game, 2).contains("你是 2 号玩家，身份是狼人") && system(&game, 2).contains("3 狼人、1 预言家"));
        let seer = game.pending().into_iter().find(|ask| ask.seat == 4).unwrap();
        assert!(!prompt(&game, &seer).contains("先刀预言家"));
        assert!(!system(&game, 4).contains("屠城"));
    }

    #[test]
    fn what_a_seat_is_asked_grows_at_its_end() {
        let mut game = ten();
        let seer = game.pending().into_iter().find(|ask| ask.seat == 4).unwrap();
        let before = prompt(&game, &seer);
        game.answer(4, Answer::pick(1)).unwrap();
        for wolf in 1..=3 { game.answer(wolf, Answer::pick(8)).unwrap() }
        game.answer(5, Answer::pass()).unwrap();
        game.answer(7, Answer::pass()).unwrap();
        let ask = game.pending()[0].clone();
        let talk = if ask.seat == 4 { ask } else { Ask { seat: 4, ..ask } };
        let after = prompt(&game, &talk);
        let seen = before.split("\n\n现在活着的").next().unwrap();
        assert!(after.starts_with(seen), "{before}\n---\n{after}");
    }

    #[test]
    fn answers_are_read_as_models_write_them() {
        assert_eq!(read("好的\n```json\n{\"thought\": \"想\", \"pick\": \"3号\"}\n```").unwrap(), Answer { pick: Some(3), thought: "想".into(), ..Answer::default() });
        assert_eq!(read("{\"pick\": null, \"save\": \"true\"}").unwrap(), Answer { save: true, ..Answer::default() });
        assert_eq!(read("{\"words\": \"我是预言家\"}").unwrap().words, "我是预言家");
        assert!(read("我投 3 号").is_err());
    }

    #[test]
    fn an_answer_against_the_rules_is_asked_again_then_decided() {
        let game = ten();
        let seer = game.pending().into_iter().find(|ask| ask.seat == 4).unwrap();
        let heard = RefCell::new(Vec::new());
        let twice = |replies: Vec<&'static str>| {
            let replies = RefCell::new(replies.into_iter());
            heard.borrow_mut().clear();
            decide(&game, &seer, &|_, turns| { heard.borrow_mut().push(turns.len()); Ok(replies.borrow_mut().next().unwrap().into()) }).unwrap()
        };
        let decided = twice(vec!["{\"pick\": 4}", "{\"pick\": 2}"]);
        assert_eq!((decided.answer.pick, decided.tries, decided.fell_back.is_none()), (Some(2), 2, true));
        assert_eq!(*heard.borrow(), vec![1, 3], "the second asking has the reply and why it was not taken");
        let decided = twice(vec!["随便", "{\"pick\": null}"]);
        assert_eq!(decided.answer, Answer::pick(1));
        assert!(decided.fell_back.unwrap().contains("必须选一名玩家"));
        assert!(decide(&game, &seer, &|_, _| Err("连不上".into())).is_err());
    }

    #[test]
    fn a_game_of_scripted_models_ends() {
        let mut game = Game::new(Rules::standard(9), 5);
        let model = |_: &str, turns: &[&str]| -> Result<String, String> {
            let last = turns[turns.len() - 1];
            let first = last.rsplit("可选：").next().and_then(|rest| rest.split(['号', '；', '。']).next()).and_then(|seat| seat.trim().parse::<usize>().ok());
            Ok(match first { Some(seat) if !last.contains("words 是") => format!("{{\"thought\": \"随便\", \"pick\": {seat}}}"), _ => "{\"thought\": \"…\", \"words\": \"我是好人。\", \"pick\": null}".into() })
        };
        while let Some(ask) = game.pending().first().cloned() {
            let decided = decide(&game, &ask, &model).unwrap();
            assert!(decided.fell_back.is_none(), "{ask:?}: {:?}", decided.fell_back);
            game.answer(ask.seat, decided.answer).unwrap();
        }
        assert!(game.over() && game.log.iter().any(|event| matches!(event.what, What::Votes { .. })));
    }
}
