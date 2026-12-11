//! Can models play 狼人杀? Games are played through with a model in every seat (`wisp_core::werewolf::play`): the
//! rules are the engine's, a seat is asked only what it may decide and handed only what it saw. Everything that
//! happens is printed as it happens, what each seat thought beside what it said, and each game is written out as the
//! record (`werewolf-<seed>.json`) and the replay (`werewolf-<seed>.md`).
//!
//!     cargo run -p wisp_net --example werewolf_probe -- --base http://127.0.0.1:3425/v1 --key … --models a,b,c
//!         [--players 9] [--games 1] [--seed 1] [--city] [--effort low] [--protocol openai|anthropic|responses]
//!         [--out dir] [--quiet]
//!
//! The models take the seats in turn, and the next game moves each one seat on, so over a few games each plays other
//! roles. Decisions that do not wait on each other are asked at once (a night's guard, seer and wolf, a day's votes).
//! At the end, by model: decisions asked, how many held the first time, were asked again, or were decided for the
//! seat: because what it answered did not hold (`fell`) or because its service did not answer (`down`); the tokens the service counted, how many of them it read from its cache; and the games its side won.
//! And of its speeches and last words, how many marked a claimed role, a reported check, a seat they go after (`Stand`,
//! what the window's stage acts out); the replay writes the marks beside the words, 〔跳预言家·查杀 5·→5〕.
//! `--quiet` prints only the end of each game and the table.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use wisp_core::ai::{self, ChatEvent, Profile, Protocol};
use wisp_core::usage::Usage;
use wisp_core::werewolf::{Act, Event, Game, Rules, Seen, Stand, What, Win, play};

/// What one model did over the games.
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
    played: usize,
    won: usize,
    speeches: usize,
    claims: usize,
    checks: usize,
    aims: usize,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let number = |name: &str, or: usize| value(name).and_then(|text| text.parse().ok()).unwrap_or(or);
    let (Some(base), Some(models)) = (value("--base"), value("--models")) else {
        eprintln!("usage: werewolf_probe --base <url> --models a,b,c [--key …] [--players 9] [--games 1] [--seed 1] [--city] [--effort low] [--protocol openai|anthropic|responses] [--out dir] [--quiet]");
        std::process::exit(2);
    };
    let protocol = match value("--protocol").as_deref() {
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        _ => Protocol::OpenAI,
    };
    let models: Vec<String> = models.split(',').map(|model| model.trim().to_string()).filter(|model| !model.is_empty()).collect();
    let profiles: Vec<Profile> = models.iter().map(|model| Profile { protocol, base_url: base.clone(), api_key: value("--key").unwrap_or_default(), model: model.clone(), effort: value("--effort").unwrap_or_default(), ..Default::default() }).collect();
    let (players, games, seed, quiet) = (number("--players", 9), number("--games", 1), number("--seed", 1) as u64, flag("--quiet"));
    let out = value("--out").unwrap_or_else(|| ".".into());
    let _ = std::fs::create_dir_all(&out);
    let tallies: Mutex<BTreeMap<usize, Tally>> = Mutex::new(BTreeMap::new());
    let mut endings = Vec::new();
    for round in 0..games {
        let seed = seed + round as u64;
        let mut game = Game::new(Rules { win: if flag("--city") { Win::City } else { Win::Edge }, ..Rules::standard(players) }, seed);
        let model_of = |seat: usize| (seat - 1 + round) % models.len();
        println!("\n=== 第 {} 局（种子 {seed}，{} 人，{}）", round + 1, game.seats.len(), if game.rules.win == Win::City { "屠城" } else { "屠边" });
        for seat in 1..=game.seats.len() { println!("    {seat} 号 {} · {}", game.role(seat).label(), models[model_of(seat)]) }
        let began = Instant::now();
        let mut shown = 0;
        while !game.over() {
            let asks = game.pending();
            let decided: Vec<play::Decided> = std::thread::scope(|scope| {
                let handles: Vec<_> = asks.iter().map(|ask| {
                    let (game, tallies, profile, at) = (&game, &tallies, &profiles[model_of(ask.seat)], model_of(ask.seat));
                    scope.spawn(move || {
                        let model = |system: &str, turns: &[&str]| asked(profile, system, turns, at, tallies);
                        play::decide(game, ask, &model).unwrap_or_else(|error| play::Decided { answer: play::least(ask), tries: 0, fell_back: Some(error) })
                    })
                }).collect();
                handles.into_iter().map(|handle| handle.join().expect("a seat's thread")).collect()
            });
            for (ask, decided) in asks.iter().zip(decided) {
                {
                    let mut tallies = tallies.lock().unwrap();
                    let tally = tallies.entry(model_of(ask.seat)).or_default();
                    tally.asked += 1;
                    match (&decided.fell_back, decided.tries) {
                        (Some(why), 0) => { tally.down += 1; println!("    !!! {} 号（{}）{:?} 的模型没有回答，按弃权或最少的选择算：{why}", ask.seat, models[model_of(ask.seat)], ask.act) }
                        (Some(why), _) => { tally.fell += 1; println!("    !!! {} 号（{}）{:?} 没有给出能用的回答：{why}", ask.seat, models[model_of(ask.seat)], ask.act) }
                        (None, 1) => tally.first += 1,
                        (None, _) => tally.again += 1,
                    }
                }
                if matches!(ask.act, Act::Talk { .. } | Act::Words) {
                    let stand = &decided.answer.stand;
                    let mut tallies = tallies.lock().unwrap();
                    let tally = tallies.entry(model_of(ask.seat)).or_default();
                    tally.speeches += 1;
                    tally.claims += stand.claim.is_some() as usize;
                    tally.checks += stand.check.is_some() as usize;
                    tally.aims += stand.aim.is_some() as usize;
                }
                if let Err(error) = game.answer(ask.seat, decided.answer) { println!("    !!! {} 号的回答没有被规则接受：{error}", ask.seat) }
            }
            if !quiet { for line in game.log[shown..].iter().map(|event| host_line(&game, event)).filter(|line| !line.is_empty()) { println!("{line}") } }
            shown = game.log.len();
        }
        let winner = game.winner();
        let ending = format!("第 {} 局：{}，{} 天，{:.0} 秒", round + 1, winner.map_or("没有胜者".to_string(), |side| format!("{}获胜", side.label())), game.day, began.elapsed().as_secs_f32());
        println!("··· {ending}");
        endings.push(ending);
        {
            let mut tallies = tallies.lock().unwrap();
            for seat in 1..=game.seats.len() {
                let tally = tallies.entry(model_of(seat)).or_default();
                tally.played += 1;
                if winner == Some(game.role(seat).side()) { tally.won += 1 }
            }
        }
        let replay = game.log.iter().map(|event| host_line(&game, event)).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n");
        let seats = (1..=game.seats.len()).map(|seat| format!("- {seat} 号 {} · {}", game.role(seat).label(), models[model_of(seat)])).collect::<Vec<_>>().join("\n");
        for (name, body) in [(format!("werewolf-{seed}.json"), serde_json::to_string_pretty(&game).unwrap_or_default()), (format!("werewolf-{seed}.md"), format!("# {}\n\n{seats}\n\n```\n{replay}\n```\n", endings.last().unwrap()))] {
            let path = std::path::Path::new(&out).join(name);
            if let Err(error) = std::fs::write(&path, body) { eprintln!("!!! {}: {error}", path.display()) }
        }
    }
    println!("\n{}", endings.join("\n"));
    println!("\n{:<28} {:>5} {:>5} {:>5} {:>5} {:>5} {:>6} {:>9} {:>9} {:>7} {:>8} {:>6} {:>5} {:>6} {:>5} {:>5} {:>5}", "model", "asked", "first", "again", "fell", "down", "reqs", "input", "cached", "cache%", "output", "s/req", "won", "speech", "claim", "check", "aim");
    for (at, tally) in tallies.lock().unwrap().iter() {
        let cached = tally.usage.cached.unwrap_or(0);
        println!(
            "{:<28} {:>5} {:>5} {:>5} {:>5} {:>5} {:>6} {:>9} {:>9} {:>6.0}% {:>8} {:>6.1} {:>2}/{} {:>6} {:>5} {:>5} {:>5}",
            models[*at], tally.asked, tally.first, tally.again, tally.fell, tally.down, tally.requests, tally.usage.input, cached, 100. * cached as f32 / tally.usage.input.max(1) as f32, tally.usage.output, tally.seconds / tally.requests.max(1) as f32, tally.won, tally.played, tally.speeches, tally.claims, tally.checks, tally.aims
        );
    }
}

/// One request of a seat, its tokens counted to its model; a request that failed is tried twice more.
fn asked(profile: &Profile, system: &str, turns: &[&str], at: usize, tallies: &Mutex<BTreeMap<usize, Tally>>) -> Result<String, String> {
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
        {
            let mut tallies = tallies.lock().unwrap();
            let tally = tallies.entry(at).or_default();
            tally.requests += 1;
            tally.seconds += began.elapsed().as_secs_f32();
            if let Some(used) = used { tally.usage.add(&used) }
        }
        match error {
            // A gateway says a service is down in words of its own (「Service Unavailable」), which `not_now` does not
            // know: every failure is tried again.
            Some(said) => last = said,
            None if text.trim().is_empty() => last = "模型没有返回内容。".into(),
            None => return Ok(text),
        }
    }
    Err(last)
}

/// An event as the record has it: who saw it, and the seat's thoughts beside what it said.
fn host_line(game: &Game, event: &Event) -> String {
    let who = |seat: usize| format!("{seat} 号{}", game.role(seat).label());
    match (&event.what, &event.seen) {
        (What::Thought { seat, words }, _) => format!("      💭 {}：{words}", who(*seat)),
        (What::Dealt { .. } | What::Pack { .. }, _) => String::new(),
        (What::Bite { seat, .. }, _) => format!("  🐺 {}", event.line().replacen(&format!("{seat} 号狼人"), &who(*seat), 1)),
        (_, Seen::Seats(seats)) if seats.len() == 1 => format!("  🔒 {}：{}", who(seats[0]), event.line()),
        (_, Seen::Seats(_)) => format!("  🐺 {}", event.line()),
        (_, Seen::Nobody) => format!("  · {}", event.line()),
        (What::Said { seat, words, how, stand }, Seen::All) => format!("{}{}{}：{words}", who(*seat), how.label(), marks(stand)),
        (What::Votes { .. } | What::Exiled { .. } | What::Tied { .. }, Seen::All) => format!("🗳  {}", event.line()),
        (_, Seen::All) => event.line(),
    }
    .lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// What a speech marked beside its words, as the replay shows it: 〔跳预言家·查杀 5·→5〕, nothing when it marked nothing.
fn marks(stand: &Stand) -> String {
    let mut marks = Vec::new();
    if let Some(role) = stand.claim { marks.push(format!("跳{}", role.label())) }
    if let Some(check) = stand.check { marks.push(format!("{} {}", if check.wolf { "查杀" } else { "金水" }, check.seat)) }
    if let Some(aim) = stand.aim { marks.push(format!("→{aim}")) }
    if marks.is_empty() { String::new() } else { format!("〔{}〕", marks.join("·")) }
}
