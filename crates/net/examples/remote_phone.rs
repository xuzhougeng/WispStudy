//! A phone in a terminal (`docs/dev/mobile.md`): it pairs by a link (`remote_desk` prints one), then reads one command a
//! line from standard input and prints what came back:
//!
//!     cargo run -p wisp_net --example remote_phone -- '<pairing link>'
//!     hello
//!     call list_papers {"library": "大语言模型", "limit": 2}
//!     file <library> <paper> <file id> [from] [where to write it]
//!     ask <library> [paper=<id>] [conversation=<id>] [stop=<n>] <question>
//!     add <library> <DOI, PMID, arXiv number or the address of a paper's page, or an article's>
//!     put <library> <file>         a PDF or a file of references sent in parts, as 待发箱 sends one
//!     podcast <library> <paper>
//!     seen
//!     unpair
//!     next [seconds]     (the next frame of any kind, a note of the computer's among them)
//!     choose             (choose the relay again, as a phone does when its network changes)
//!     relay              (the relay used now, and the computer's own as the phone knows it)
//!
//! Of the link's relay and the computer's own (`near=`, or what `hello` says) it uses one at a time as a phone does
//! (`PhoneSide`, `docs/dev/mobile.md` "Another client"): the near one when it answers within 1.5 s. Each change of
//! relay is printed as `now through <url>`.
//!
//! `ask` prints each event as it comes; `paper=` asks about one paper, `conversation=` goes on with one, and `stop=<n>`
//! sends `stop` after the n-th piece of text, as 停止 on the phone would.
//!
//! The phone's id is `remote_phone` unless `--device <id>` gives another; `--platform <word>` is what its hello says it
//! is (`ios`, `android`, anything else to see it passed over), nothing unless given.

use serde_json::{Value, json};
use std::io::BufRead;
use wisp_core::remote::{Device, Link};
use wisp_net::remote::PhoneSide;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let link = args.iter().find(|a| a.starts_with(wisp_core::remote::PAIR_LINK)).ok_or("usage: remote_phone '<pairing link>' [--device <id>] [--platform <word>]")?;
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|at| args.get(at + 1).cloned());
    let device_id = flag("--device").unwrap_or_else(|| "remote_phone".into());
    let link = Link::parse(link)?;
    eprintln!("pairing with {} through {}{}", link.name, link.relay, if link.near.is_empty() { String::new() } else { format!(", its own {}", link.near) });
    let mut phone = PhoneSide::new(&link)?;
    phone.open().map_err(|trouble| trouble.to_string())?;
    for moved in phone.moved.drain(..) { eprintln!("{moved}") }
    let device = Device { id: device_id, name: "remote_phone".into(), app: env!("CARGO_PKG_VERSION").into(), platform: flag("--platform").unwrap_or_default(), reading: !args.iter().any(|a| a == "--no-reading") };
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue }
        println!("> {line}");
        let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
        let said = match command {
            "hello" => phone.hello(&device).map(|ok| pretty(&ok)),
            "call" => {
                let (tool, args) = rest.split_once(' ').unwrap_or((rest, "{}"));
                match serde_json::from_str::<Value>(args) {
                    Ok(args) => phone.call(tool, args).map(|(ok, picture)| if picture.is_empty() { pretty(&ok) } else { format!("{}\n(a picture of {} bytes)", pretty(&ok), picture.len()) }),
                    Err(e) => Err(format!("the arguments are not JSON: {e}")),
                }
            }
            "file" => {
                let words: Vec<&str> = rest.split_whitespace().collect();
                let from = words.get(3).and_then(|w| w.parse().ok()).unwrap_or(0);
                match words[..] {
                    [library, paper, file, ..] => phone.file(library, paper, file, from).and_then(|fetched| {
                        let whole = if from == 0 { (wisp_core::update::sha256(&fetched.bytes) == fetched.sha256).to_string() } else { "not checked: asked from the middle".into() };
                        if let Some(path) = words.get(4) { std::fs::write(path, &fetched.bytes).map_err(|e| e.to_string())? }
                        Ok(format!("{} of {} bytes from {from}, sha256 {}, whole file's hash matches: {whole}", fetched.bytes.len(), fetched.total, fetched.sha256))
                    }),
                    _ => Err("file <library> <paper> <file id> [from] [path]".into()),
                }
            }
            "ask" => {
                let (library, mut text) = rest.split_once(' ').unwrap_or((rest, ""));
                let (mut paper, mut conversation, mut stop) = (None, None, None);
                while let Some((word, more)) = text.split_once(' ') {
                    match word.split_once('=') {
                        Some(("paper", id)) => paper = Some(id.to_string()),
                        Some(("conversation", id)) => conversation = Some(id.to_string()),
                        Some(("stop", n)) => stop = n.parse::<usize>().ok(),
                        _ => break,
                    }
                    text = more;
                }
                ask(&mut phone, json!({"do": "ask", "library": library, "paper": paper, "conversation": conversation, "text": text}), stop).map(|done| format!("ended: {}", done["kind"]))
            }
            "add" => match rest.split_once(' ') {
                Some((library, text)) => phone.add(library, text).map(|row| pretty(&row)),
                None => Err("add <library> <DOI, PMID, arXiv number or address>".into()),
            },
            "put" => match rest.split_whitespace().collect::<Vec<_>>()[..] {
                [library, path] => std::fs::read(path).map_err(|e| e.to_string()).and_then(|bytes| {
                    let name = std::path::Path::new(path).file_name().unwrap_or_default().to_string_lossy().to_string();
                    phone.put(library, &wisp_core::remote::new_id(), &name, &bytes).map(|row| pretty(&row))
                }),
                _ => Err("put <library> <file>".into()),
            },
            "podcast" => match rest.split_whitespace().collect::<Vec<_>>()[..] {
                [library, paper] => phone.podcast(library, paper, &mut |event| println!("{event}")).map(|ended| format!("ended: {}", ended["kind"])),
                _ => Err("podcast <library> <paper>".into()),
            },
            // 待读: what waits, and one of it taken as a phone that kept it says.
            "reading" => phone.send(json!({"do": "reading"})).and_then(|id| phone.answer(&id, std::time::Duration::from_secs(30))).map(|frame| pretty(&frame.head)),
            "received" => phone.send(json!({"do": "received", "file": rest})).and_then(|id| phone.answer(&id, std::time::Duration::from_secs(30))).map(|frame| pretty(&frame.head)),
            // A signature for the computer: one wave of a pen.
            "signature" => {
                let (width, height) = (300usize, 90usize);
                let mut mask = vec![0u8; width * height];
                for x in 0..width {
                    let y = 45. + 34. * (x as f32 / 22.).sin() * (1. - x as f32 / 400.);
                    for (at, ink) in mask.iter_mut().skip(x).step_by(width).enumerate() { *ink = (255. * (3.5 - (at as f32 - y).abs())).clamp(0., 255.) as u8 }
                }
                phone.send_with(json!({"do": "signature", "width": width, "height": height}), mask).and_then(|id| phone.answer(&id, std::time::Duration::from_secs(30))).map(|frame| pretty(&frame.head))
            }
            "seen" => phone.desk_seen().map(|seen| seen.map_or("the computer was never seen".into(), |secs| format!("the computer was seen {secs} s ago"))).map_err(|trouble| trouble.to_string()),
            "unpair" => phone.unpair().map(|()| "unpaired".into()),
            // Whatever comes next, answer or not: the note the computer posts when it ends the pairing.
            "next" => phone.next("", std::time::Duration::from_secs(rest.trim().parse().unwrap_or(30))).map(|frame| pretty(&frame.head)),
            "choose" => Ok(if phone.choose() { "changed".into() } else { "kept".into() }),
            "relay" => Ok(format!("{} (its own: {})", phone.relay(), phone.near().unwrap_or("none"))),
            other => Err(format!("unknown command {other}")),
        };
        for moved in phone.moved.drain(..) { println!("{moved}") }
        match said {
            Ok(text) => println!("{text}"),
            Err(error) => println!("error: {error}"),
        }
    }
    Ok(())
}

/// An `ask` sent, its events printed as they come, and `stop` sent after the `stop`-th piece of text.
fn ask(phone: &mut PhoneSide, head: Value, stop: Option<usize>) -> Result<Value, String> {
    let id = phone.send(head)?;
    let mut texts = 0;
    loop {
        let frame = phone.next(&id, std::time::Duration::from_secs(300))?;
        if let Some(error) = frame.head["error"].as_str() { return Err(format!("{error} ({})", frame.head["code"].as_str().unwrap_or_default())) }
        let event = &frame.head["event"];
        println!("  event {event}");
        if event["kind"] == "text" {
            texts += 1;
            if stop == Some(texts) {
                phone.send(json!({"do": "stop", "ask": id}))?;
                println!("  (stop sent)");
            }
        }
        if event["kind"] == "done" || event["kind"] == "failed" { return Ok(event.clone()) }
    }
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}
