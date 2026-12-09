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
    let said = vec![Said::User { text: "What do roots do?".into(), images: vec![], files: vec![], prompt: String::new() }, Said::Answer { text: "They bend toward water [P1 p.1 \"Roots sense water\"].".into() }];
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

/// The far relay: one this test runs, or the one `WISP_TEST_RELAY` names.
enum Far {
    Here(wisp_net::relay::Running),
    There(String),
}

impl Far {
    fn start() -> Far {
        match std::env::var("WISP_TEST_RELAY") {
            Ok(url) if !url.trim().is_empty() => Far::There(url.trim().trim_end_matches('/').to_string()),
            _ => Far::Here(wisp_net::relay::start("127.0.0.1:0", quiet()).unwrap()),
        }
    }

    fn url(&self) -> String {
        match self {
            Far::Here(relay) => relay.url(),
            Far::There(url) => url.clone(),
        }
    }

    /// Stopped and started again, every room it held gone: one of this test's on the same port, another by
    /// `WISP_TEST_RELAY_RESTART` (nothing when that is not given).
    fn restart(self) -> Far {
        match self {
            Far::Here(relay) => {
                let address = relay.address();
                drop(relay);
                Far::Here(wisp_net::relay::start(&address.to_string(), quiet()).unwrap())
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

#[test]
fn a_phone_reads_a_library_through_the_relay() {
    let (root, library, paper, pdf) = library(700 << 10);
    let relay = Far::start();
    let link = Link::new(&relay.url(), "书房的电脑").unwrap();
    // What the window does with a new pairing: keep it, and answer it.
    let (desk, hear) = Desk::start(Config { root: root.clone(), name: "书房的电脑".into(), app: "0.32.0".into(), around: Arc::new(|work| work()) });
    desk.pair(&Phone::waiting(&link)).unwrap();
    let told = window(hear, root.clone());

    // The phone pairs from the link alone.
    let link = Link::parse(&link.url()).unwrap();
    let mut phone = PhoneSide::new(&link).unwrap();
    phone.open().unwrap();
    let device = Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "ios".into() };
    let hello = phone.hello(&device).unwrap();
    assert_eq!(hello["name"], "书房的电脑");
    assert_eq!(hello["contract"], wisp_core::extension::CONTRACT);
    assert_eq!(hello["libraries"][0]["name"], "根");
    assert!(waited_for(&told, "hello D-phone true"));
    // Another phone with the same link is not answered.
    let mut other = PhoneSide::new(&link).unwrap();
    let refused = other.hello(&Device { id: "D-other".into(), ..device.clone() }).unwrap_err();
    assert!(refused.contains("refused"), "{refused}");

    // The tools that read.
    let (listed, _) = phone.call("list_papers", json!({"library": library})).unwrap();
    assert_eq!(listed["papers"][0]["title"], "Roots sense water");
    let (record, _) = phone.call("get_paper", json!({"library": library, "id": paper})).unwrap();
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

    // The phone ends the pairing; the desk lets it go.
    phone.unpair().unwrap();
    assert!(waited_for(&told, "unpaired"));
    assert!(desk.paired().is_empty());
    assert_eq!(phone.dropped, 0);
    drop(relay);
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn a_relay_with_a_key_is_opened_by_the_computer_alone_and_again_after_a_restart() {
    let (root, library, _, _) = library(10 << 10);
    let key = "a key of the owner's";
    let relay = wisp_net::relay::start_keyed("127.0.0.1:0", key, quiet()).unwrap();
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
    let device = Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "ios".into() };
    assert_eq!(phone.hello(&device).unwrap()["name"], "书房的电脑");
    assert!(waited_for(&told, "hello D-phone true"));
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
    let heard: wisp_net::relay::Heard = { let puts = puts.clone(); Arc::new(move |method: &str, _: &str, status: u16| if method == "PUT" { puts.lock().unwrap().push(status) }) };
    let relay = wisp_net::relay::start_keyed(&address.to_string(), key, heard).unwrap();
    let keys = Link::parse(&link.url()).unwrap().keys();
    // What the phone's PUT gets until the computer is back: refused for want of the key, or let in once it is.
    let phone_put = wisp_net::relay::Client::new(&relay.url(), &keys.room, &keys.token).unwrap().open();
    assert!(matches!(phone_put, Err(Trouble::Unopened(_)) | Ok(())), "{phone_put:?}");
    let (listed, _) = phone.call("list_libraries", json!({})).unwrap();
    assert_eq!(listed["libraries"][0]["id"], library);
    // The room the phone was answered in was opened by a PUT that carried the key: the computer's.
    assert!(puts.lock().unwrap().contains(&200), "{:?}", puts.lock().unwrap());

    phone.unpair().unwrap();
    assert!(waited_for(&told, "unpaired"));
    drop(relay);
    std::fs::remove_dir_all(root).ok();
}

fn quiet() -> wisp_net::relay::Heard {
    Arc::new(|_: &str, _: &str, _: u16| {})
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
    let device = Device { id: "D-phone".into(), name: "手机".into(), app: "1.0".into(), platform: "android".into() };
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
    let (record, _) = phone.call("get_paper", json!({"library": library, "id": paper})).unwrap();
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
