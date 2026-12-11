//! Can models play 掼蛋? Hands are played through with models in the seats (`wisp_core::guandan::play`), the code
//! player (`guandan::bot`) in those named by `--bots`: the rules are the engine's, a seat is handed only what it saw and
//! what it holds. Every play is printed as it happens, what each model thought beside it, and each game is written out
//! as the record (`guandan-<seed>.json`) and the replay (`guandan-<seed>.md`).
//!
//!     cargo run -p wisp_net --example guandan_probe -- --base http://127.0.0.1:3425/v1 --key … --models a,b
//!         [--bots 2,4] [--games 1] [--seed 1] [--to 3..14] [--effort low] [--protocol openai|anthropic|responses]
//!         [--out dir] [--quiet]
//!
//! The models take the seats that are not the code player's in turn. A game is one hand unless `--to` names the
//! level it is played to. At the end, by player: decisions asked, how many held the first time, were asked again, or
//! were decided for the seat by the code player: because what it answered did not hold (`fell`) or because its
//! service did not answer (`down`); the tokens the service counted, how many it read from its cache; the hands its
//! team won. `--quiet` prints only the end of each hand and the table.
//!
//! `--review <guandan-<seed>.json> [--seat 1] [--hand 1]` instead has the first model review how that seat played that
//! hand, as 复盘 asks (`guandan::review`): it prints the record and the answer, the record in the message itself.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use wisp_core::ai::{self, ChatEvent, Profile, Protocol};
use wisp_core::guandan::{Event, Game, Goal, Rules, Seen, What, bot, play, team};
use wisp_core::usage::Usage;

/// What one player did over the games.
#[derive(Default)]
struct Tally {
    asked: usize,
    first: usize,
    again: usize,
    fell: usize,
    down: usize,
    requests: usize,
    usage: Usage,
    seconds: f32,
    hands: usize,
    won: usize,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let number = |name: &str, or: usize| value(name).and_then(|text| text.parse().ok()).unwrap_or(or);
    let (Some(base), Some(models)) = (value("--base"), value("--models")) else {
        eprintln!("usage: guandan_probe --base <url> --models a,b [--key …] [--bots 2,4] [--games 1] [--seed 1] [--to 14] [--effort low] [--protocol openai|anthropic|responses] [--out dir] [--quiet]");
        std::process::exit(2);
    };
    let protocol = match value("--protocol").as_deref() {
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        _ => Protocol::OpenAI,
    };
    let models: Vec<String> = models.split(',').map(|model| model.trim().to_string()).filter(|model| !model.is_empty()).collect();
    let profiles: Vec<Profile> = models.iter().map(|model| Profile { protocol, base_url: base.clone(), api_key: value("--key").unwrap_or_default(), model: model.clone(), effort: value("--effort").unwrap_or_default(), ..Default::default() }).collect();
    let bots: Vec<usize> = value("--bots").map(|bots| bots.split(',').filter_map(|seat| seat.trim().parse().ok()).collect()).unwrap_or_default();
    let (games, seed, quiet) = (number("--games", 1), number("--seed", 1) as u64, flag("--quiet"));
    let goal = value("--to").and_then(|level| level.parse().ok()).map_or(Goal::One, |level: u8| Goal::To { level: level.clamp(3, 14) });
    let out = value("--out").unwrap_or_else(|| ".".into());
    let _ = std::fs::create_dir_all(&out);
    // Who plays a seat: a model by its place in `models`, or the code player (`None`).
    let modelled: Vec<usize> = (1..=4).filter(|seat| !bots.contains(seat)).collect();
    let player_of = |seat: usize| modelled.iter().position(|had| *had == seat).map(|at| at % models.len());
    let name_of = |player: Option<usize>| player.map_or("代码".to_string(), |at| models[at].clone());
    if let Some(file) = value("--review") {
        let game: Game = serde_json::from_str(&std::fs::read_to_string(&file).expect("the game's file")).expect("a game");
        let (seat, hand) = (number("--seat", 1), number("--hand", 1));
        let record = wisp_core::guandan::review::record(&game, seat, hand);
        println!("{record}\n--- {} 字", record.chars().count());
        let message = format!("{}\n\n{record}", wisp_core::guandan::review::REQUEST);
        let began = Instant::now();
        let counted = Counted::default();
        match counted.ask(&profiles[0], "你是掼蛋的高手，帮人复盘他打的牌。", &[&message]) {
            Ok(answer) => println!("\n=== {}（{:.0} 秒，输入 {}、输出 {}）\n{answer}", models[0], began.elapsed().as_secs_f32(), counted.usage.borrow().input, counted.usage.borrow().output),
            Err(error) => println!("!!! {error}"),
        }
        return;
    }
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut endings = Vec::new();
    for round in 0..games {
        let seed = seed + round as u64;
        let mut game = Game::new(Rules { goal }, seed);
        println!("\n=== 第 {} 局（种子 {seed}）", round + 1);
        for seat in 1..=4 { println!("    {seat} 号 · {}", name_of(player_of(seat))) }
        let began = Instant::now();
        let mut shown = 0;
        while let Some(ask) = game.pending().first().cloned() {
            let player = player_of(ask.seat);
            let answer = match player {
                None => {
                    let tally = tallies.entry(name_of(player)).or_default();
                    tally.asked += 1;
                    tally.first += 1;
                    bot::choose(&game, &ask)
                }
                Some(at) => {
                    let counted = Counted::default();
                    let decided = play::decide(&game, &ask, &|system, turns| counted.ask(&profiles[at], system, turns)).unwrap_or_else(|error| play::Decided { answer: bot::choose(&game, &ask), tries: 0, fell_back: Some(error) });
                    let tally = tallies.entry(name_of(player)).or_default();
                    tally.asked += 1;
                    counted.add_to(tally);
                    match (&decided.fell_back, decided.tries) {
                        (Some(why), 0) => { tally.down += 1; println!("    !!! {} 号（{}）的模型没有回答，代码替它出：{why}", ask.seat, name_of(player)) }
                        (Some(why), _) => { tally.fell += 1; println!("    !!! {} 号（{}）没有给出能用的回答，代码替它出：{why}", ask.seat, name_of(player)) }
                        (None, 1) => tally.first += 1,
                        (None, _) => tally.again += 1,
                    }
                    decided.answer
                }
            };
            if let Err(error) = game.answer(ask.seat, answer) { println!("    !!! {} 号的回答没有被规则接受：{error}", ask.seat); break }
            if !quiet { for line in game.log[shown..].iter().map(host_line).filter(|line| !line.is_empty()) { println!("{line}") } }
            shown = game.log.len();
        }
        for event in &game.log {
            if let What::Ended { team: won, .. } = event.what {
                for seat in 1..=4 {
                    let tally = tallies.entry(name_of(player_of(seat))).or_default();
                    tally.hands += 1;
                    if team(seat) == won { tally.won += 1 }
                }
            }
        }
        let ending = format!("第 {} 局：{}，{} 把，{:.0} 秒", round + 1, game.winner().map_or("没有胜者".to_string(), |team| format!("{}队获胜", wisp_core::guandan::team_name(team))), game.hand, began.elapsed().as_secs_f32());
        println!("··· {ending}");
        endings.push(ending);
        let replay = game.log.iter().map(host_line).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n");
        let seats = (1..=4).map(|seat| format!("- {seat} 号 · {}", name_of(player_of(seat)))).collect::<Vec<_>>().join("\n");
        for (name, body) in [(format!("guandan-{seed}.json"), serde_json::to_string_pretty(&game).unwrap_or_default()), (format!("guandan-{seed}.md"), format!("# {}\n\n{seats}\n\n```\n{replay}\n```\n", endings.last().unwrap()))] {
            let path = std::path::Path::new(&out).join(name);
            if let Err(error) = std::fs::write(&path, body) { eprintln!("!!! {}: {error}", path.display()) }
        }
    }
    println!("\n{}", endings.join("\n"));
    println!("\n{:<28} {:>5} {:>5} {:>5} {:>5} {:>5} {:>6} {:>9} {:>9} {:>7} {:>8} {:>6} {:>7}", "player", "asked", "first", "again", "fell", "down", "reqs", "input", "cached", "cache%", "output", "s/req", "hands");
    for (name, tally) in &tallies {
        let cached = tally.usage.cached.unwrap_or(0);
        println!(
            "{:<28} {:>5} {:>5} {:>5} {:>5} {:>5} {:>6} {:>9} {:>9} {:>6.0}% {:>8} {:>6.1} {:>3}/{}",
            name, tally.asked, tally.first, tally.again, tally.fell, tally.down, tally.requests, tally.usage.input, cached, 100. * cached as f32 / tally.usage.input.max(1) as f32, tally.usage.output, tally.seconds / tally.requests.max(1) as f32, tally.won, tally.hands
        );
    }
}

/// The requests of one decision, counted until they are added to the player's tally.
#[derive(Default)]
struct Counted {
    requests: Cell<usize>,
    usage: RefCell<Usage>,
    seconds: Cell<f32>,
}

impl Counted {
    /// One request of a seat; one that failed is tried twice more.
    fn ask(&self, profile: &Profile, system: &str, turns: &[&str]) -> Result<String, String> {
        let mut last = String::new();
        for wait in [0, 5, 15] {
            std::thread::sleep(Duration::from_secs(wait));
            let began = Instant::now();
            let request = ai::talk_request(profile, system, turns)?;
            let (events, heard) = async_channel::unbounded();
            wisp_net::stream_chat(request, profile.protocol, events);
            let (mut text, mut used, mut error) = (String::new(), None, None);
            while let Ok(event) = heard.try_recv() {
                match event {
                    ChatEvent::Text(more) => text.push_str(&more),
                    ChatEvent::Used(counted) => used = Some(counted),
                    ChatEvent::Error(said) => error = Some(said),
                    _ => {}
                }
            }
            self.requests.set(self.requests.get() + 1);
            self.seconds.set(self.seconds.get() + began.elapsed().as_secs_f32());
            if let Some(used) = used { self.usage.borrow_mut().add(&used) }
            match error {
                Some(said) => last = said,
                None if text.trim().is_empty() => last = "模型没有返回内容。".into(),
                None => return Ok(text),
            }
        }
        Err(last)
    }

    fn add_to(self, tally: &mut Tally) {
        tally.requests += self.requests.get();
        tally.seconds += self.seconds.get();
        tally.usage.add(&self.usage.borrow());
    }
}

/// An event as the record has it: what each seat thought beside what it played.
fn host_line(event: &Event) -> String {
    match (&event.what, &event.seen) {
        (What::Thought { seat, words }, _) => format!("      💭 {seat} 号：{words}"),
        (What::Dealt { cards }, _) => format!("  🂠 {}", wisp_core::guandan::cards_in_words(cards)),
        (What::Returned { .. }, _) => format!("  🔒 {}", event.line()),
        (What::Hand { .. } | What::Ended { .. } | What::Over { .. }, Seen::All) => format!("— {}", event.line()),
        (_, _) => event.line(),
    }
}
