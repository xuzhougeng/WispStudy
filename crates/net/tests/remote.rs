//! A relay, a desk on a library and a phone, in one process and over HTTP on this computer: what passes between a
//! phone and the computer, through a restart of the relay (`docs/dev/mobile.md`).
//!
//! The relay is one this test runs, unless `WISP_TEST_RELAY` names another (the Cloudflare Worker of `relay-worker/`
//! under `wrangler dev`), with `WISP_TEST_RELAY_RESTART` a command that stops it and starts it again; run so with
//! `--test-threads=1`, since a restart is felt by both tests (`relay-worker/scripts/dev.sh across`).

use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wisp_core::ai::{Said, Source, Transcript};
use wisp_core::model::Paper;
use wisp_core::remote::{Device, Link, Phone};
use wisp_core::store::{Conversation, Store};
use wisp_net::relay::Trouble;
use wisp_net::remote::{Config, Desk, Heard, PhoneSide};

/// A data folder with one library: a paper with a PDF of `size` bytes and a conversation that cites it. The folder,
/// the library's id, the paper's id and the PDF's bytes.
fn library(size: usize) -> (PathBuf, String, String, Vec<u8>) {
    let root = std::env::temp_dir().join(format!("wisp-remote-{}", wisp_core::model::new_id("T")));
    let info = wisp_core::libraries::create(&root, "根", "", "green").unwrap();
    let mut store = Store::open(&info.dir).unwrap();
    let paper = store.add_paper(Paper { title: "Roots sense water".into(), authors: "Xu, Zhou-Geng".into(), year: Some(2024), ..Default::default() }).unwrap();
    // Bytes no two parts share, so a part out of place shows.
    let mut pdf = b"%PDF-1.4 ".to_vec();
    pdf.extend((0..size - pdf.len()).map(|n| (n * 7 % 251) as u8 ^ (n >> 10) as u8));
    let source = root.join("roots.pdf");
    std::fs::write(&source, &pdf).unwrap();
    let file = store.import_file(&paper.id, &source, "fulltext").unwrap();
    store.save_fulltext_pages(&file.id, &Ok(vec!["Roots sense water and bend toward it in moist soil.".into(), "The second page.".into()])).unwrap();
    let said = vec![Said::User { text: "[P1 p.1–2 \"Roots sense water\"]\nWhat do roots do?".into(), images: vec![], files: vec![], prompt: String::new() }, Said::Answer { text: "They bend toward water [P1 p.1 \"Roots sense water\"].".into() }];
    let mut conversation = Conversation { paper_id: String::new(), transcript: Transcript { items: said, sources: vec![Source { label: "P1".into(), paper_id: paper.id.clone(), title: paper.title.clone(), ..Default::default() }], ..Default::default() }, ..Default::default() };
    store.save_conversation(&mut conversation).unwrap();
    // A figure larger than one part of an answer: noise, which a PNG cannot make small.
    let mut seed = 1u32;
    let noise = image::RgbImage::from_fn(400, 400, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        image::Rgb([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8])
    });
    let mut png = vec![];
    noise.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    assert!(png.len() > wisp_core::remote::PART_MOST);
    let mut figure = wisp_core::figure::Figure { paper_id: paper.id.clone(), page: 1, label: "Fig. 1".into(), ..Default::default() };
    store.add_figure(&mut figure, &png).unwrap();
    (root, info.id, paper.id, pdf)
}

/// What the window was told, kept for the test to look at; a question is played as `--mock-ask` plays it.
fn window(hear: async_channel::Receiver<Heard>, root: PathBuf) -> Arc<Mutex<Vec<String>>> {
    let told: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = told.clone();
    std::thread::spawn(move || {
        let stops: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> = Arc::default();
        while let Ok(heard) = hear.recv_blocking() {
            match heard {
                Heard::Hello { device, first, .. } => kept.lock().unwrap().push(format!("hello {} {first}", device.id)),
                Heard::Seen { .. } => {}
                Heard::Ask { ask, reply, .. } => {
                    let stop = Arc::new(AtomicBool::new(false));
                    stops.lock().unwrap().insert(ask.id.clone(), stop.clone());
                    let root = root.clone();
                    std::thread::spawn(move || wisp_net::remote::play_mock(&root, &ask, &reply, &stop));
                }
                Heard::Stop { ask, .. } => {
                    if let Some(stop) = stops.lock().unwrap().get(&ask) { stop.store(true, Ordering::SeqCst) }
                }
                Heard::Podcast { library, paper, reply, .. } => {
                    let root = root.clone();
                    std::thread::spawn(move || wisp_net::remote::play_mock_podcast(&root, &library, &paper, &reply, Duration::ZERO));
                }
                Heard::Changed { library } => kept.lock().unwrap().push(format!("changed {library}")),
                Heard::Received { .. } => kept.lock().unwrap().push("received".into()),
                Heard::Signature { .. } => kept.lock().unwrap().push("signature".into()),
                Heard::Moved { relay, .. } => kept.lock().unwrap().push(format!("moved {relay}")),
                Heard::Unpaired { .. } => kept.lock().unwrap().push("unpaired".into()),
                Heard::Expired { .. } => kept.lock().unwrap().push("expired".into()),
            }
        }
    });
    told
}

fn waited_for(told: &Mutex<Vec<String>>, what: &str) -> bool {
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until {
        if told.lock().unwrap().iter().any(|line| line == what) { return true }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// The requests a relay of this test heard, each `METHOD path status`.
type Log = Arc<Mutex<Vec<String>>>;

fn logged(log: &Log) -> wisp_net::relay::Heard {
    let log = log.clone();
    Arc::new(move |method: &str, path: &str, status: u16| log.lock().unwrap().push(format!("{method} {path} {status}")))
}

/// How the computer waited at a relay of this test, read off its log: on a socket, by long polls, or both.
fn waited_by(log: &Log) -> (bool, bool) {
    let log = log.lock().unwrap();
    (log.iter().any(|line| line.starts_with("GET ") && line.contains("/desk/socket 101")), log.iter().any(|line| line.starts_with("GET ") && line.contains("/desk 2")))
}

/// The far relay: one this test runs (with the socket or long polls only), or the one `WISP_TEST_RELAY` names.
enum Far {
    Here(wisp_net::relay::Running, Log, bool),
    There(String),
}

impl Far {
    fn start() -> Far {
        Far::started(true)
    }

    fn started(socket: bool) -> Far {
        match std::env::var("WISP_TEST_RELAY") {
            Ok(url) if !url.trim().is_empty() => Far::There(url.trim().trim_end_matches('/').to_string()),
            _ => Far::here("127.0.0.1:0", Log::default(), socket),
        }
    }

    fn here(address: &str, log: Log, socket: bool) -> Far {
        let relay = if socket { wisp_net::relay::start(address, logged(&log)) } else { wisp_net::relay::start_long_polls(address, logged(&log)) };
        Far::Here(relay.unwrap(), log, socket)
    }

    fn url(&self) -> String {
        match self {
            Far::Here(relay, ..) => relay.url(),
            Far::There(url) => url.clone(),
        }
    }

    /// How the computer waited here, `None` for a relay not of this test.
    fn waited_by(&self) -> Option<(bool, bool)> {
        match self {
            Far::Here(_, log, _) => Some(waited_by(log)),
            Far::There(_) => None,
        }
    }

    /// Stopped and started again, every room it held gone: one of this test's on the same port, another by
    /// `WISP_TEST_RELAY_RESTART` (nothing when that is not given).
    fn restart(self) -> Far {
        match self {
            Far::Here(relay, log, socket) => {
                let address = relay.address();
                drop(relay);
                Far::here(&address.to_string(), log, socket)
            }
            Far::There(url) => {
                if let Ok(command) = std::env::var("WISP_TEST_RELAY_RESTART") && !command.trim().is_empty() {
                    let status = std::process::Command::new("sh").args(["-c", &command]).status().unwrap();
                    assert!(status.success(), "{command}: {status}");
                }
                Far::There(url)
            }
        }
    }
}

/// The computer waits on the relay's socket; the phone long-polls.
/// What ended on the computer is told to a paired phone by itself, and waits on the relay for a phone that is not
/// looking: the phone reads it when it next does.
#[test]
fn a_phone_is_told_what_ended_while_it_was_not_looking() {
    let relay = Far::started(true);
    let (root, library, paper, _) = library(2 << 10);
    let link = Link::new(&relay.url(), "书房的电脑").unwrap();
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "书房的电脑".into(), app: "0.32.0".into(), around: Arc::new(|work| work()) });
    desk.pair(&Phone::waiting(&link)).unwrap();
    let told = window(hear, root.clone());
    let mut phone = PhoneSide::new(&Link::parse(&link.url()).unwrap()).unwrap();
    phone.open().unwrap();
    phone.hello(&Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "android".into(), ..Default::default() }).unwrap();
    assert!(waited_for(&told, "hello D-phone true"));

    // Sent while the phone fetches nothing; read when it looks.
    let notice = wisp_core::remote::Notice { library: library.clone(), library_name: "根".into(), what: wisp_core::remote::Noticed::Answer, conversation: "C1".into(), paper: paper.clone(), said: "助手答完了：「根」".into(), error: false };
    assert_eq!(desk.notify(&wisp_core::remote::notice(&notice)), 1);
    std::thread::sleep(Duration::from_millis(600));
    let note = phone.note("notice", Duration::from_secs(10)).unwrap();
    assert_eq!(note.head["note"]["what"], "answer");
    assert_eq!(note.head["note"]["conversation"], "C1");
    assert_eq!(note.head["note"]["library"], library.as_str());
    assert_eq!(note.head["note"]["said"], "助手答完了：「根」");
    // The phone goes on asking as before.
    let (listed, _) = phone.call("list_papers", json!({"library": library})).unwrap();
    assert_eq!(listed["papers"][0]["title"], "Roots sense water");
    // Once unpaired, nobody is told.
    desk.leave(&desk.paired()[0]);
    assert_eq!(desk.notify(&wisp_core::remote::notice(&notice)), 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_phone_reads_a_library_through_the_relay() {
    let relay = reads_a_library(Far::started(true));
    if let Some(waited) = relay.waited_by() { assert_eq!(waited, (true, false), "the computer waited on the socket alone") }
}

/// The same with a relay of long polls only, as one of a build before the socket: the computer long-polls too.
#[test]
fn a_phone_reads_a_library_through_a_relay_of_long_polls() {
    if std::env::var("WISP_TEST_RELAY").is_ok_and(|url| !url.trim().is_empty()) { return }
    let relay = reads_a_library(Far::started(false));
    assert_eq!(relay.waited_by(), Some((false, true)), "the computer long-polled");
}

fn reads_a_library(relay: Far) -> Far {
    let (root, library, paper, pdf) = library(700 << 10);
    let link = Link::new(&relay.url(), "书房的电脑").unwrap();
    // What the window does with a new pairing: keep it, and answer it.
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "书房的电脑".into(), app: "0.32.0".into(), around: Arc::new(|work| work()) });
    desk.pair(&Phone::waiting(&link)).unwrap();
    let told = window(hear, root.clone());

    // The phone pairs from the link alone.
    let link = Link::parse(&link.url()).unwrap();
    let mut phone = PhoneSide::new(&link).unwrap();
    phone.open().unwrap();
    let device = Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "ios".into(), ..Default::default() };
    let hello = phone.hello(&device).unwrap();
    assert_eq!(hello["name"], "书房的电脑");
    assert_eq!(hello["contract"], wisp_core::extension::CONTRACT);
    // What a question may carry besides its words, said before the phone sends any.
    assert_eq!((&hello["takes"]["quotes"], &hello["takes"]["pictureBytes"]), (&json!(wisp_core::remote::QUOTES_MOST), &json!(wisp_core::remote::PICTURE_BYTES_MOST)));
    assert_eq!(hello["libraries"][0]["name"], "根");
    assert!(waited_for(&told, "hello D-phone true"));
    // Another phone with the same link is not answered.
    let mut other = PhoneSide::new(&link).unwrap();
    let refused = other.hello(&Device { id: "D-other".into(), ..device.clone() }).unwrap_err();
    assert!(refused.contains("refused"), "{refused}");

    // The tools that read.
    let (listed, _) = phone.call("list_papers", json!({"library": library})).unwrap();
    assert_eq!(listed["papers"][0]["title"], "Roots sense water");
    let (record, _) = phone.call("get_paper", json!({"library": library, "paperId": paper})).unwrap();
    let file = record["files"][0]["id"].as_str().unwrap().to_string();
    // A tool that writes is refused, by its code.
    let refused = phone.call("import_pdf", json!({"library": library, "path": "/tmp/a.pdf"})).unwrap_err();
    assert!(refused.contains("refused"), "{refused}");
    // A conversation read as the phone draws it.
    let (talks, _) = phone.call("list_note_sources", json!({"library": library})).unwrap();
    let conversation = talks["conversations"][0]["id"].as_str().or_else(|| talks["sources"][0]["id"].as_str()).map(String::from);
    let conversation = conversation.unwrap_or_else(|| panic!("a conversation is listed: {talks}"));
    let (read, _) = phone.call("read_conversation", json!({"library": library, "id": conversation})).unwrap();
    let answer = read["messages"].as_array().unwrap().iter().find(|m| m["role"] == "assistant").unwrap();
    assert!(answer["shown"].as_str().unwrap().contains(&format!("](wisp-study://open?library={library}&paper={paper}&page=1&quote=Roots%20sense%20water)")), "{answer}");
    // The question's passage quoted from the PDF apart from its words, as the phone drew it when it was asked.
    let question = &read["messages"][0];
    assert_eq!((&question["quotes"], &question["words"]), (&json!([{"text": "Roots sense water", "page": 1, "last": 2}]), &json!("What do roots do?")), "{question}");
    assert_eq!(talks["conversations"][0]["title"].as_str().or_else(|| talks["sources"][0]["title"].as_str()), Some("What do roots do?"), "{talks}");

    // A picture comes as the body of the answer, and an answer too long for one frame in parts.
    let (figures, _) = phone.call("list_figures", json!({"library": library})).unwrap();
    let figure = figures["figures"][0]["id"].as_str().unwrap_or_else(|| panic!("a figure is listed: {figures}")).to_string();
    let (seen, picture) = phone.call("view_figure", json!({"library": library, "figure": figure})).unwrap();
    assert_eq!(seen["label"], "Fig. 1");
    assert!(seen.get("image").is_none());
    assert!(picture.starts_with(b"\x89PNG") && picture.len() > wisp_core::remote::PART_MOST);

    // The PDF in parts, whole and checked; then again from the middle, as after a break.
    let fetched = phone.file(&library, &paper, &file, 0).unwrap();
    assert_eq!(fetched.bytes, pdf);
    assert_eq!(fetched.total, pdf.len() as u64);
    assert_eq!(fetched.sha256, wisp_core::update::sha256(&pdf));
    let rest = phone.file(&library, &paper, &file, 300_000).unwrap();
    assert_eq!(rest.bytes, pdf[300_000..]);
    assert_eq!(rest.sha256, fetched.sha256);
    let missing = phone.file(&library, &paper, "R-none", 0).unwrap_err();
    assert!(missing.contains("没有这个文件"), "{missing}");

    // A request the relay hands over twice is answered once.
    let (id, sealed) = phone.seal(json!({"do": "call", "tool": "library_status", "args": {"library": library}}));
    phone.post(&sealed).unwrap();
    phone.post(&sealed).unwrap();
    assert!(phone.answer(&id, Duration::from_secs(30)).unwrap().head["ok"].is_object());
    assert!(phone.next(&id, Duration::from_secs(3)).is_err());

    // The relay restarts: both sides open the room anew and go on.
    let relay = relay.restart();
    let (listed, _) = phone.call("list_libraries", json!({})).unwrap();
    assert_eq!(listed["libraries"][0]["id"], library);

    // A question, answered in events: a tool, the text as it is written, two citations, then `done`.
    let mut events: Vec<Value> = vec![];
    let done = phone.ask(&library, None, "What do roots do?", &mut |event| events.push(event.clone())).unwrap();
    assert_eq!(done["kind"], "done");
    assert_eq!(done["stopped"], false);
    let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds.first(), Some(&"started"));
    assert!(events.iter().any(|e| e["kind"] == "tool" && e["state"] == "running") && events.iter().any(|e| e["kind"] == "tool" && e["state"] == "done"));
    let written: String = events.iter().filter(|e| e["kind"] == "text").map(|e| e["add"].as_str().unwrap()).collect();
    let shown = done["shown"].as_str().unwrap();
    assert!(shown.starts_with(&written) && !written.is_empty(), "{written:?} against {shown:?}");
    assert_eq!(shown.matches("](wisp-study://open?").count(), 2, "{shown}");
    // 引用给助手 and 框一块问: a passage with its page and a picture in the frame's body reach the window, which the mock
    // says back.
    let png: Vec<u8> = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0, 0, 0, 13], b"IHDR", &640u32.to_be_bytes(), &480u32.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    let done = phone.ask_with(&library, None, "这里说的是什么？", json!([{"text": "quiescent centre", "page": 3}]), &[("image/png", png)], &mut |_| {}).unwrap();
    let shown = done["shown"].as_str().unwrap();
    assert!(shown.contains("引用的原文（第 3 页）：quiescent centre") && shown.contains("收到第 1 张图：image/png，1 KB，640×480"), "{shown}");
    // Past the bounds it is refused, with the sentence.
    let refused = phone.ask_with(&library, None, "?", json!([]), &[("image/gif", vec![1, 2])], &mut |_| {}).unwrap_err();
    assert!(refused.contains("JPEG 或 PNG"), "{refused}");
    // Stopped, it ends at once and says so.
    let (id, sealed) = phone.seal(json!({"do": "ask", "library": library, "paper": null, "conversation": null, "text": "Stop me"}));
    phone.post(&sealed).unwrap();
    phone.next(&id, Duration::from_secs(30)).unwrap();
    let stop = phone.send(json!({"do": "stop", "ask": id})).unwrap();
    assert!(phone.answer(&stop, Duration::from_secs(30)).unwrap().head["ok"].is_object());
    let ended = loop {
        let frame = phone.next(&id, Duration::from_secs(30)).unwrap();
        if frame.head["event"]["kind"] == "done" { break frame }
    };
    assert_eq!(ended.head["event"]["stopped"], true);

    // 生成播客: started, a progress a turn, then `done` with the two attachments, which the paper then lists as its podcast.
    let mut events: Vec<Value> = vec![];
    let done = phone.podcast(&library, &paper, &mut |event| events.push(event.clone())).unwrap();
    assert_eq!(done["kind"], "done", "{done}");
    let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["started", "progress", "progress", "progress", "progress", "done"]);
    let (listed, _) = phone.call("list_podcasts", json!({"library": library})).unwrap();
    assert_eq!(listed["podcasts"][0]["sound"]["file"], done["sound"], "{listed}");

    // 添加文献: a text that names no paper is refused with the sentence that says what to type, and the window is not
    // told of a change. (One that names a paper looks it up on the network: not in this test.)
    let refused = phone.add(&library, "roots in wet soil").unwrap_err();
    assert!(refused.contains("DOI"), "{refused}");
    assert!(!told.lock().unwrap().iter().any(|line| line.starts_with("changed")));

    // 待发箱: a file of references sent in parts (600 records with their abstracts, over 256 KB), taken in once; sent again under the same
    // upload, as an outbox does after a lost answer, the answer it had and nothing twice; the window told of the change.
    let ris: String = (0..600).map(|n| format!("TY  - JOUR\nTI  - Root hair study number {n} in wet soil\nAU  - Zhang, Wei\nPY  - 2021\nAB  - {}\nER  - \n\n", "Root hairs grow toward water. ".repeat(14))).collect();
    assert!(ris.len() > wisp_core::remote::PART_MOST, "{}", ris.len());
    let upload = wisp_core::remote::new_id();
    let sent = phone.put(&library, &upload, "导出.ris", ris.as_bytes()).unwrap();
    assert_eq!((sent["kind"].as_str(), sent["outcome"].as_str(), sent["count"].as_u64()), (Some("references"), Some("added"), Some(600)), "{sent}");
    assert!(waited_for(&told, &format!("changed {library}")));
    let again = phone.put(&library, &upload, "导出.ris", ris.as_bytes()).unwrap();
    assert_eq!((again["outcome"].as_str(), again["count"].as_u64()), (Some("added"), Some(600)), "{again}");
    let (listed, _) = phone.call("list_papers", json!({"library": library, "query": "Root hair study number", "limit": 1})).unwrap();
    assert_eq!(listed["total"], 600, "{listed}");

    // The phone ends the pairing; the desk lets it go.
    phone.unpair().unwrap();
    assert!(waited_for(&told, "unpaired"));
    assert!(desk.paired().is_empty());
    assert_eq!(phone.dropped, 0);
    std::fs::remove_dir_all(root).ok();
    relay
}

#[test]
fn a_relay_with_a_key_is_opened_by_the_computer_alone_and_again_after_a_restart() {
    let (root, library, _, _) = library(10 << 10);
    let key = "a key of the owner's";
    let log = Log::default();
    let relay = wisp_net::relay::start_keyed("127.0.0.1:0", key, logged(&log)).unwrap();
    let address = relay.address();
    // The link names the relay and never the key; the computer keeps the key with its pairing.
    let link = Link::new(&relay.url(), "书房的电脑").unwrap();
    assert!(!link.url().contains("key"), "{}", link.url());
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "书房的电脑".into(), app: "0.32.0".into(), around: Arc::new(|work| work()) });
    desk.pair(&Phone { relay_key: key.into(), ..Phone::waiting(&link) }).unwrap();
    let told = window(hear, root.clone());

    // The computer opened the room with the key: the phone, which has none, gets in by the room's token.
    let mut phone = PhoneSide::new(&Link::parse(&link.url()).unwrap()).unwrap();
    phone.open().unwrap();
    let device = Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "ios".into(), ..Default::default() };
    assert_eq!(phone.hello(&device).unwrap()["name"], "书房的电脑");
    assert!(waited_for(&told, "hello D-phone true"));
    // The computer waits on the socket: the room opened with the key, the socket by the token alone.
    assert_eq!(waited_by(&log), (true, false));
    // Without the key no room is opened, by a phone or by a computer with another key.
    let stranger = "00000000000000000000000000000001";
    let refused = wisp_net::relay::Client::new(&relay.url(), stranger, "t").unwrap().open();
    assert!(matches!(refused, Err(Trouble::Unopened(_))), "{refused:?}");
    let wrong = wisp_net::relay::Client::new(&relay.url(), stranger, "t").unwrap().with_key("another").open();
    assert!(matches!(wrong, Err(Trouble::Unopened(_))), "{wrong:?}");
    assert_eq!(wisp_net::relay::greet(&relay.url()), Ok(true));
    assert!(matches!(wisp_net::relay::greet_with_key(&relay.url(), "another"), Err(wisp_net::relay::Greet::KeyRefused(_))));
    assert_eq!(wisp_net::relay::greet_with_key(&relay.url(), ""), Err(wisp_net::relay::Greet::KeyWanted));
    assert_eq!(wisp_net::relay::greet_with_key(&relay.url(), key), Ok(true));
    // A relay with no key is not given one meant for another.
    let open = wisp_net::relay::start("127.0.0.1:0", quiet()).unwrap();
    assert_eq!(wisp_net::relay::greet_with_key(&open.url(), key), Ok(false));

    // The relay restarts and forgets the room. The phone's PUT is refused for want of the key, and it waits; the
    // computer opens the room again, and the phone's request goes through.
    // A room opened anew numbers its frames from the second it was opened (`relay::SEQ_BITS`): a restart within the
    // second the room was first opened would number them as before, which no real restart does.
    std::thread::sleep(Duration::from_millis(1100));
    drop(relay);
    let puts = Arc::new(Mutex::new(Vec::<u16>::new()));
    let log = Log::default();
    let heard: wisp_net::relay::Heard = {
        let (puts, log) = (puts.clone(), log.clone());
        Arc::new(move |method: &str, path: &str, status: u16| {
            if method == "PUT" { puts.lock().unwrap().push(status) }
            log.lock().unwrap().push(format!("{method} {path} {status}"));
        })
    };
    let relay = wisp_net::relay::start_keyed(&address.to_string(), key, heard).unwrap();
    let keys = Link::parse(&link.url()).unwrap().keys();
    // What the phone's PUT gets until the computer is back: refused for want of the key, or let in once it is.
    let phone_put = wisp_net::relay::Client::new(&relay.url(), &keys.room, &keys.token).unwrap().open();
    assert!(matches!(phone_put, Err(Trouble::Unopened(_)) | Ok(())), "{phone_put:?}");
    let (listed, _) = phone.call("list_libraries", json!({})).unwrap();
    assert_eq!(listed["libraries"][0]["id"], library);
    // The room the phone was answered in was opened by a PUT that carried the key: the computer's, which waits on a
    // socket again.
    assert!(puts.lock().unwrap().contains(&200), "{:?}", puts.lock().unwrap());
    assert_eq!(waited_by(&log), (true, false));

    phone.unpair().unwrap();
    assert!(waited_for(&told, "unpaired"));
    drop(relay);
    std::fs::remove_dir_all(root).ok();
}

fn quiet() -> wisp_net::relay::Heard {
    Arc::new(|_: &str, _: &str, _: u16| {})
}

/// What stands between the computer and a relay in these tests.
#[derive(Clone, Copy, PartialEq)]
enum Between {
    /// Passes every connection on as it is.
    Passes,
    /// Passes requests on and answers an upgrade 502, as a proxy that does not pass WebSockets.
    RefusesUpgrades,
    /// An HTTP proxy: `CONNECT`, then the bytes either way.
    Connect,
    /// A SOCKS5 proxy, without a login.
    Socks5,
}

/// A man in the middle of this test: it passes connections on to `to`, keeps what it was asked, and can cut every
/// connection it holds (`cut`).
struct Middle {
    at: std::net::SocketAddr,
    held: Arc<Mutex<Vec<std::net::TcpStream>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Middle {
    fn start(to: &str, between: Between) -> Middle {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let to = to.trim_start_matches("http://").to_string();
        let (held, asked): (Arc<Mutex<Vec<std::net::TcpStream>>>, Arc<Mutex<Vec<String>>>) = Default::default();
        let middle = Middle { at, held: held.clone(), asked: asked.clone() };
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (to, held, asked) = (to.clone(), held.clone(), asked.clone());
                std::thread::spawn(move || { let _ = Middle::one(stream, &to, between, &held, &asked); });
            }
        });
        middle
    }

    fn url(&self) -> String {
        format!("http://{}", self.at)
    }

    fn one(mut client: std::net::TcpStream, to: &str, between: Between, held: &Mutex<Vec<std::net::TcpStream>>, asked: &Mutex<Vec<String>>) -> std::io::Result<()> {
        use std::io::{Read, Write};
        let head = |stream: &mut std::net::TcpStream| -> std::io::Result<Vec<u8>> {
            let mut bytes = vec![];
            let mut byte = [0u8];
            while !bytes.ends_with(b"\r\n\r\n") {
                if stream.read(&mut byte)? == 0 { return Err(std::io::ErrorKind::UnexpectedEof.into()) }
                bytes.push(byte[0]);
            }
            Ok(bytes)
        };
        let (target, first) = match between {
            Between::Passes | Between::RefusesUpgrades => {
                let first = head(&mut client)?;
                let text = String::from_utf8_lossy(&first).to_ascii_lowercase();
                asked.lock().unwrap().push(text.lines().next().unwrap_or_default().to_string());
                if between == Between::RefusesUpgrades && text.contains("upgrade: websocket") {
                    client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
                    return Ok(());
                }
                (to.to_string(), first)
            }
            Between::Connect => {
                let first = head(&mut client)?;
                let text = String::from_utf8_lossy(&first).to_string();
                asked.lock().unwrap().push(text.lines().filter(|line| line.starts_with("CONNECT") || line.starts_with("Proxy-Authorization")).collect::<Vec<_>>().join(" | "));
                let target = text.split_whitespace().nth(1).unwrap_or_default().to_string();
                client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
                (target, vec![])
            }
            Between::Socks5 => {
                let mut greeting = [0u8; 2];
                client.read_exact(&mut greeting)?;
                let mut methods = vec![0u8; greeting[1] as usize];
                client.read_exact(&mut methods)?;
                client.write_all(&[5, 0])?;
                let mut ask = [0u8; 4];
                client.read_exact(&mut ask)?;
                let host = match ask[3] {
                    1 => { let mut ip = [0u8; 4]; client.read_exact(&mut ip)?; std::net::Ipv4Addr::from(ip).to_string() }
                    3 => { let mut length = [0u8]; client.read_exact(&mut length)?; let mut name = vec![0u8; length[0] as usize]; client.read_exact(&mut name)?; String::from_utf8_lossy(&name).to_string() }
                    _ => return Ok(()),
                };
                let mut port = [0u8; 2];
                client.read_exact(&mut port)?;
                let target = format!("{host}:{}", u16::from_be_bytes(port));
                asked.lock().unwrap().push(format!("SOCKS5 {target}"));
                client.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])?;
                (target, vec![])
            }
        };
        let mut server = std::net::TcpStream::connect(&target)?;
        server.write_all(&first)?;
        held.lock().unwrap().extend([client.try_clone()?, server.try_clone()?]);
        let (mut client_in, mut server_out) = (client.try_clone()?, server.try_clone()?);
        let up = std::thread::spawn(move || { let _ = std::io::copy(&mut client_in, &mut server_out); let _ = server_out.shutdown(std::net::Shutdown::Write); });
        let _ = std::io::copy(&mut server, &mut client);
        let _ = client.shutdown(std::net::Shutdown::Both);
        let _ = up.join();
        Ok(())
    }

    /// Every connection it holds, cut at once.
    fn cut(&self) {
        for stream in self.held.lock().unwrap().drain(..) { let _ = stream.shutdown(std::net::Shutdown::Both); }
    }
}

/// The computer's socket cut mid-answer and opened again from the last frame it handled; another socket taking its
/// place; and an upgrade refused, after which the computer long-polls.
#[test]
fn the_computers_socket_is_opened_again_replaced_and_given_up_for_long_polls() {
    let (root, library, _, _) = library(10 << 10);
    let log = Log::default();
    let relay = wisp_net::relay::start("127.0.0.1:0", logged(&log)).unwrap();
    // The computer and the phone both reach the relay through the middle, which this test can cut.
    let middle = Middle::start(&relay.url(), Between::Passes);
    let link = Link::new(&middle.url(), "书房的电脑").unwrap();
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "书房的电脑".into(), app: "0.32.0".into(), around: Arc::new(|work| work()) });
    desk.pair(&Phone::waiting(&link)).unwrap();
    let told = window(hear, root.clone());
    let mut phone = PhoneSide::new(&Link::parse(&link.url()).unwrap()).unwrap();
    phone.open().unwrap();
    let device = Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "ios".into(), ..Default::default() };
    phone.hello(&device).unwrap();
    assert!(waited_for(&told, "hello D-phone true"));
    let sockets = || log.lock().unwrap().iter().filter(|line| line.contains("/desk/socket 101")).count();
    assert_eq!((sockets(), waited_by(&log).1), (1, false));

    // Mid-answer the connection is cut: what the phone says next (its `stop`) waits on the relay, unacknowledged, and
    // comes down the socket opened again from the last frame handled. The answer ends stopped, as it would have.
    let (id, sealed) = phone.seal(json!({"do": "ask", "library": library, "paper": null, "conversation": null, "text": "Stop me"}));
    phone.post(&sealed).unwrap();
    phone.next(&id, Duration::from_secs(30)).unwrap();
    middle.cut();
    let stop = phone.send(json!({"do": "stop", "ask": id})).unwrap();
    assert!(phone.answer(&stop, Duration::from_secs(30)).unwrap().head["ok"].is_object());
    let ended = loop {
        let frame = phone.next(&id, Duration::from_secs(30)).unwrap();
        if frame.head["event"]["kind"] == "done" { break frame }
    };
    assert_eq!(ended.head["event"]["stopped"], true);
    assert_eq!(sockets(), 2, "opened again once");
    // Asked again by the phone (a repeat the relay hands over), answered once.
    let (listed, _) = phone.call("list_libraries", json!({})).unwrap();
    assert_eq!(listed["libraries"][0]["id"], library);

    // Another socket on the computer's side takes the place of the computer's (4409), which waits its backoff and then
    // takes it back: the other one is closed 4409 in turn, and the phone is answered throughout.
    let keys = Link::parse(&link.url()).unwrap().keys();
    let client = wisp_net::relay::Client::new(&relay.url(), &keys.room, &keys.token).unwrap();
    assert!(client.offers_socket());
    let mut other = client.socket(wisp_core::relay::Side::Desk, 0).unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    let replaced = loop {
        assert!(Instant::now() < until, "the computer took its place back");
        match other.frames() {
            Ok(_) => {}
            Err(ended) => break ended,
        }
    };
    assert_eq!(replaced, wisp_net::socket::Ended::Closed(Some(wisp_core::socket::REPLACED)));
    let (listed, _) = phone.call("list_libraries", json!({})).unwrap();
    assert_eq!(listed["libraries"][0]["id"], library);
    assert!(sockets() >= 3);

    // Through a middle that answers an upgrade 502 (a proxy that does not pass WebSockets): no socket, long polls.
    let refusing = Middle::start(&relay.url(), Between::RefusesUpgrades);
    let refused = wisp_net::relay::Client::new(&refusing.url(), &keys.room, &keys.token).unwrap().socket(wisp_core::relay::Side::Desk, 0).err().unwrap();
    assert!(matches!(refused, wisp_net::socket::Refused::Fallback(_)), "{refused:?}");
    let elsewhere = Link::new(&refusing.url(), "书房的电脑").unwrap();
    desk.pair(&Phone::waiting(&elsewhere)).unwrap();
    let mut second = PhoneSide::new(&Link::parse(&elsewhere.url()).unwrap()).unwrap();
    second.open().unwrap();
    second.hello(&Device { id: "D-second".into(), ..device.clone() }).unwrap();
    assert!(waited_for(&told, "hello D-second true"));
    let asked = refusing.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|line| line.ends_with("/socket?after=0 http/1.1")), "{asked:?}");
    assert!(asked.iter().any(|line| line.starts_with("get ") && line.contains("/desk?after=")), "the computer long-polled: {asked:?}");

    phone.unpair().unwrap();
    second.unpair().unwrap();
    drop(relay);
    std::fs::remove_dir_all(root).ok();
}

/// The socket through the proxies that can carry it: HTTP `CONNECT` (with a login, sent as `Proxy-Authorization`) and
/// SOCKS5h; and refused for long polls through one that cannot (an HTTPS proxy).
#[test]
fn the_socket_goes_through_an_http_or_a_socks5_proxy() {
    let log = Log::default();
    let relay = wisp_net::relay::start("127.0.0.1:0", logged(&log)).unwrap();
    let room = "00000000000000000000000000000002";
    let client = wisp_net::relay::Client::new(&relay.url(), room, "t").unwrap();
    client.open().unwrap();
    client.post(wisp_core::relay::Side::Desk, b"through").unwrap();
    let path = format!("/v1/rooms/{room}/desk/socket?after=0");
    for (between, proxy) in [(Between::Connect, "http://who:secret@{at}"), (Between::Socks5, "socks5h://{at}"), (Between::Socks5, "socks5://{at}")] {
        let middle = Middle::start("", between);
        let proxy = ureq::Proxy::new(&proxy.replace("{at}", &middle.at.to_string())).unwrap();
        let mut socket = wisp_net::socket::open(&relay.url(), &path, "t", Some(proxy)).unwrap_or_else(|refused| panic!("{refused:?}"));
        let frames = loop {
            let frames = socket.frames().unwrap();
            if !frames.is_empty() { break frames }
        };
        assert_eq!(frames[0].1, b"through");
        socket.close();
        let asked = middle.asked.lock().unwrap().join(" ");
        let at = relay.address().to_string();
        assert!(asked.contains(&at), "{asked}");
        if between == Between::Connect { assert!(asked.contains("Proxy-Authorization: Basic d2hvOnNlY3JldA=="), "{asked}") }
    }
    let https = ureq::Proxy::new("https://127.0.0.1:9").unwrap();
    assert!(matches!(wisp_net::socket::open(&relay.url(), &path, "t", Some(https)), Err(wisp_net::socket::Refused::Fallback(_))));
}

/// Step 5: the computer runs a relay of its own beside the far one. The phone takes the near one, and when it goes away
/// mid-answer goes by the far one, where the answer ends as it would have; the near one opens no room but its pairings'.
#[test]
fn a_phone_takes_the_computers_own_relay_and_falls_back_to_the_far_one() {
    let (root, library, paper, _) = library(64 << 10);
    let far = Far::start();
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "书房的电脑".into(), app: "0.32.0".into(), around: Arc::new(|work| work()) });
    let near = wisp_net::relay::start_own("127.0.0.1:0", desk.opens(), quiet()).unwrap();
    desk.set_near(Some(&near.url()));
    let link = Link::new(&far.url(), "书房的电脑").unwrap().with_near(&near.url());
    let pairing = Phone::waiting(&link);
    desk.pair(&pairing).unwrap();
    assert_eq!(desk.relays(&pairing.secret), vec![far.url(), near.url()]);
    let told = window(hear, root.clone());

    // The near one answers within the time a phone gives it: taken.
    let mut phone = PhoneSide::new(&Link::parse(&link.url()).unwrap()).unwrap();
    assert_eq!(phone.near(), Some(near.url().as_str()));
    phone.open().unwrap();
    assert_eq!(phone.relay(), near.url());
    let device = Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "android".into(), ..Default::default() };
    let hello = phone.hello(&device).unwrap();
    assert_eq!(hello["near"], near.url());
    assert!(waited_for(&told, "hello D-phone true"));
    let (listed, _) = phone.call("list_papers", json!({"library": library})).unwrap();
    assert_eq!(listed["papers"][0]["title"], "Roots sense water");

    // The computer's own relay opens no room but its pairings'; the far one opens any.
    let stranger = "0123456789abcdef0123456789abcdef";
    let refused = wisp_net::relay::Client::new(&near.url(), stranger, "t").unwrap().open();
    assert!(matches!(&refused, Err(wisp_net::relay::Trouble::Refused(said)) if said.contains("配对")), "{refused:?}");
    assert!(wisp_net::relay::Client::new(&far.url(), stranger, "t").unwrap().open().is_ok());

    // A question; the near relay goes away once it began. The phone goes by the far one, sends the question again
    // there, and its answer ends there whole: `done` carries all of it, whatever was lost on the way.
    let id = phone.send(json!({"do": "ask", "library": library, "paper": null, "conversation": null, "text": "What do roots do?"})).unwrap();
    assert_eq!(phone.next(&id, Duration::from_secs(30)).unwrap().head["event"]["kind"], "started");
    drop(near);
    let done = phone.events(&id, &mut |_| {}).unwrap();
    assert_eq!(done["kind"], "done");
    assert_eq!(done["stopped"], false);
    assert_eq!(done["shown"].as_str().unwrap().matches("](wisp-study://open?").count(), 2, "{done}");
    assert_eq!(phone.relay(), far.url());
    assert_eq!(phone.moved.last().map(String::as_str), Some(format!("now through {}", far.url()).as_str()));
    // Reads are answered by the far one from now on.
    let (record, _) = phone.call("get_paper", json!({"library": library, "paperId": paper})).unwrap();
    assert_eq!(record["files"].as_array().map(Vec::len), Some(1), "{record}");
    // A computer that runs no relay of its own says so, and the phone forgets the near one.
    desk.set_near(None);
    assert_eq!(desk.relays(&pairing.secret), vec![far.url()]);
    let hello = phone.hello(&device).unwrap();
    assert!(hello["near"].is_null());
    assert_eq!(phone.near(), None);

    phone.unpair().unwrap();
    assert!(waited_for(&told, "unpaired"));
    assert_eq!(phone.dropped, 0);
    drop(far);
    std::fs::remove_dir_all(root).ok();
}

/// A phone paired while the computer ran its own relay alone (no far relay typed yet) knows no other way to it. Once
/// the computer goes through a far relay as well, it answers the pairing there too and its `hello` says so (`relay`):
/// the phone takes it as its far relay, and when it leaves the local network goes on through it. The window is told
/// the phone moved, to keep the pairing there.
#[test]
fn a_phone_paired_on_the_local_network_alone_learns_the_far_relay_from_hello() {
    let (root, library, _, _) = library(16 << 10);
    let far = Far::start();
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "书房的电脑".into(), app: "0.32.0".into(), around: Arc::new(|work| work()) });
    let near = wisp_net::relay::start_own("127.0.0.1:0", desk.opens(), quiet()).unwrap();
    desk.set_near(Some(&near.url()));
    // No far relay: the computer's own is the link's only one.
    let link = Link::new(&near.url(), "书房的电脑").unwrap();
    let pairing = Phone::waiting(&link);
    desk.pair(&pairing).unwrap();
    assert_eq!(desk.relays(&pairing.secret), vec![near.url()]);
    let told = window(hear, root.clone());

    let mut phone = PhoneSide::new(&Link::parse(&link.url()).unwrap()).unwrap();
    phone.open().unwrap();
    let device = Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "ios".into(), ..Default::default() };
    let hello = phone.hello(&device).unwrap();
    assert!(hello["relay"].is_null(), "{hello}");
    assert_eq!(phone.far(), near.url());

    // The computer takes a far relay: every pairing is answered there as well, and `hello` names it.
    desk.set_far(Some((&far.url(), "")));
    assert_eq!(desk.relays(&pairing.secret), vec![near.url(), far.url()]);
    let hello = phone.hello(&device).unwrap();
    assert_eq!(hello["relay"], far.url());
    assert_eq!((phone.far(), phone.near()), (far.url().as_str(), Some(near.url().as_str())));
    // On the local network the computer's own relay is still the one used.
    phone.open().unwrap();
    assert_eq!(phone.relay(), near.url());

    // Away from it: the own relay is out of reach, and the phone goes by the far one.
    drop(near);
    let (listed, _) = phone.call("list_papers", json!({"library": library})).unwrap();
    assert_eq!(listed["papers"][0]["title"], "Roots sense water");
    assert_eq!(phone.relay(), far.url());
    assert!(waited_for(&told, &format!("moved {}", far.url())));

    // The window keeps the pairing on the far relay: taken up again with it, the phone is answered there, whatever the
    // computer uses later.
    desk.leave(&pairing.secret);
    desk.set_near(None);
    desk.set_far(None);
    let moved = Phone { relay: far.url(), device: device.id.clone(), ..pairing.clone() };
    desk.pair(&moved).unwrap();
    assert_eq!(desk.relays(&pairing.secret), vec![far.url()]);
    let hello = phone.hello(&device).unwrap();
    assert!(hello["relay"].is_null() && hello["near"].is_null(), "{hello}");
    assert_eq!(phone.far(), far.url());

    phone.unpair().unwrap();
    assert!(waited_for(&told, "unpaired"));
    assert_eq!(phone.dropped, 0);
    drop(far);
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn reading_and_ink_use_the_paired_link() {
    let relay = Far::started(true);
    let (root, _, _, pdf) = library(600_000);
    let link = Link::new(&relay.url(), "Desk").unwrap();
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "Desk".into(), app: "1".into(), around: Arc::new(|work| work()) });
    let paired = Phone::waiting(&link);
    desk.pair(&paired).unwrap();
    let told = window(hear, root.clone());
    let mut phone = PhoneSide::new(&link).unwrap();
    phone.open().unwrap();
    let hello = phone.hello(&Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "ios".into(), ..Default::default() }).unwrap();
    assert_eq!((&hello["reading"], &hello["signature"]), (&json!(true), &json!(true)));
    assert!(waited_for(&told, "hello D-phone true"));
    let wait = Duration::from_secs(10);
    wisp_core::delivery::stage(&root, &link.keys().room, &root.join("roots.pdf"), "roots.pdf").unwrap();
    desk.reading(&paired.secret);
    phone.note("reading", wait).unwrap();
    let id = phone.send(json!({"do":"reading"})).unwrap();
    let items = phone.answer(&id, wait).unwrap().head["ok"]["items"].clone();
    assert_eq!(items[0]["title"], "roots.pdf");
    let file = &items[0]["id"];
    let id = phone.send(json!({"do":"readingFile","file":file,"from":1300})).unwrap();
    let mut data = pdf[..1300].to_vec();
    loop {
        let frame = phone.next(&id, wait).unwrap();
        assert_eq!(frame.head["part"]["from"], data.len());
        assert_eq!(frame.head["part"]["sha256"].as_str().unwrap().len(), 64);
        data.extend(frame.body);
        if frame.head["part"]["last"] == true { break }
    }
    assert_eq!(data, pdf);
    for _ in 0..2 {
        let id = phone.send(json!({"do":"received","file":file})).unwrap();
        assert_eq!(phone.answer(&id, wait).unwrap().head["ok"], json!({}));
    }
    let id = phone.send(json!({"do":"reading"})).unwrap();
    assert_eq!(phone.answer(&id, wait).unwrap().head["ok"]["items"], json!([]));

    // None there to take; then the one sent comes back as it went.
    let id = phone.send(json!({"do":"takeSignature"})).unwrap();
    assert!(phone.answer(&id, wait).unwrap().head.get("error").is_some());
    let id = phone.send_with(json!({"do":"signature","width":2,"height":1}), vec![255, 0]).unwrap();
    assert_eq!(phone.answer(&id, wait).unwrap().head["ok"], json!({}));
    let id = phone.send_with(json!({"do":"signature","width":50000,"height":1}), vec![255]).unwrap();
    assert!(phone.answer(&id, wait).unwrap().head.get("error").is_some());
    assert_eq!(wisp_core::annotpdf::Signature::load(&root).unwrap().pixels(), [0,0,0,255,0,0,0,0]);
    let id = phone.send(json!({"do":"takeSignature"})).unwrap();
    let taken = phone.answer(&id, wait).unwrap();
    assert_eq!((&taken.head["ok"], taken.body.as_slice()), (&json!({"width": 2, "height": 1}), [255, 0].as_slice()));
    // The window hears of both, and of the refused signature nothing.
    assert!(waited_for(&told, "signature"));
    assert_eq!(told.lock().unwrap().iter().filter(|said| *said == "signature").count(), 1);
    assert!(waited_for(&told, "received"));
    desk.leave(&paired.secret);
    let _ = std::fs::remove_dir_all(root);
}

/// A desk on a library with a PDF of `size` bytes, each request taking `each` at the least, and a phone that said hello.
fn paired(size: usize, each: Duration) -> (Far, Desk, PhoneSide, PathBuf, String, String) {
    let relay = Far::start();
    let (root, library, paper, _) = library(size);
    let link = Link::new(&relay.url(), "Desk").unwrap();
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "Desk".into(), app: "1".into(), around: Arc::new(move |work| { std::thread::sleep(each); work() }) });
    desk.pair(&Phone::waiting(&link)).unwrap();
    window(hear, root.clone());
    let mut phone = PhoneSide::new(&link).unwrap();
    phone.open().unwrap();
    phone.hello(&Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "android".into(), ..Default::default() }).unwrap();
    (relay, desk, phone, root, library, paper)
}

#[test]
fn what_a_screen_asks_at_once_waits_its_turn() {
    let (_relay, _desk, mut phone, root, library, paper) = paired(1_000, Duration::from_millis(300));
    // A paper's screen asks four things and the PDF beside it a fifth, before the first is answered; and twice that.
    let asked: Vec<String> = (0..10).map(|_| phone.send(json!({"do": "call", "tool": "get_paper", "args": {"library": library, "paperId": paper}})).unwrap()).collect();
    for id in &asked {
        let answer = phone.answer(id, Duration::from_secs(20)).unwrap();
        assert_eq!(answer.head["ok"]["title"], "Roots sense water", "{}", answer.head);
    }
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn a_file_the_phone_wants_no_more_of_is_not_sent_to_its_end() {
    // More than the relay keeps for a phone that fetches nothing: the desk is in the middle of it when the phone stops it.
    let size = wisp_core::relay::QUEUE_MOST + (8 << 20);
    let (_relay, _desk, mut phone, root, library, paper) = paired(size, Duration::ZERO);
    let (record, _) = phone.call("get_paper", json!({"library": library, "paperId": paper})).unwrap();
    let file = record["files"][0]["id"].clone();
    let wait = Duration::from_secs(30);
    // As many as are sent at once, and one that waits its turn: calls are answered beside them all the same.
    let files: Vec<String> = (0..5).map(|_| phone.send(json!({"do": "file", "library": library, "paper": paper, "file": file, "from": 0})).unwrap()).collect();
    std::thread::sleep(Duration::from_secs(1));
    for id in &files {
        let stop = phone.send(json!({"do": "stop", "ask": id})).unwrap();
        assert_eq!(phone.answer(&stop, wait).unwrap().head["ok"], json!({}));
    }
    phone.call("get_paper", json!({"library": library, "paperId": paper})).unwrap();
    for id in &files {
        while let Ok(frame) = phone.next(id, Duration::from_millis(500)) {
            assert!(frame.head.get("error").is_none(), "{}", frame.head);
            assert_ne!(frame.head["part"]["last"], true, "the file was sent to its end");
        }
    }
    std::fs::remove_dir_all(root).ok();
}
