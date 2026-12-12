//! A computer without a window, for a phone to pair with (`docs/dev/mobile.md`): it answers `hello`, `call` and `file`
//! out of the data folder of `WISP_STUDY_HOME` as the app will, and with `--mock-ask` plays a question as a fixed answer
//! with a tool and two citations (`wisp_net::remote::play_mock`), and a podcast asked for (生成播客) as four turns of
//! a tone, a turn every 1.5 s, kept with the paper (`play_mock_podcast`). A paper added (添加文献) is the engine's, as
//! the window's is: it looks the paper up on the network. Without `--relay` it runs a relay of its own on
//! `127.0.0.1:4879`, which the iOS Simulator reaches as the Mac's.
//!
//!     WISP_STUDY_HOME=/tmp/wisp-demo cargo run -p wisp_core --example seed -- /tmp/wisp-demo
//!     WISP_STUDY_HOME=/tmp/wisp-demo cargo run -p wisp_net --example remote_desk -- --mock-ask
//!
//! The pairing link is printed alone on the first line of standard output; what happens goes to standard error. The
//! pairing is kept in that folder's settings (`Settings::phones`), so the phone stays paired from one run to the next;
//! `--new` makes another link. Options: `--relay <url>`, `--port <n>` (of its own relay), `--name <the computer's>`.
//!
//! `--near [address]` runs the computer's own relay on the local network as the window's 本机网络 does (step 5): on
//! `0.0.0.0:4880` unless an address is given, opening only this pairing's room, reached at `http://<local host
//! name>.local:<port>` (`--near-host <host>` for another, such as `127.0.0.1` on one computer). With `--relay` the link
//! carries both (`near=`); without, its own is the link's only relay and no other is started.
//!
//! `--relay-key <key>` is the key of a relay set up with one (`wisp relay --key`, `docs/dev/mobile.md` "A key on the
//! relay"): sent with every `PUT` that opens the room there, never in the link. Without `--relay`, its own relay is then
//! set up with that key.
//!
//! `--far <url>` is the far relay the computer uses now, as 设置 › 手机's 中转服务器 is: every pairing is answered
//! there as well, and `hello` tells the phone of it (`relay`), so a phone paired through `--near` alone (or another
//! relay) moves to it. Run first with `--near` alone, pair, then again with `--near --far <url>`: the phone learns of
//! the far one and goes on through it off the local network.
//!
//! `--notice <seconds>` tells the phone, every that many seconds, that the assistant answered in the first library
//! (its latest conversation), as the window does when something ends while it is not in front: for trying a phone's
//! reminders with the app in the background.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use wisp_core::remote::{Link, Phone};
use wisp_core::settings::{Settings, default_root, settings_file};
use wisp_net::remote::{Config, Desk, Heard};

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|at| args.get(at + 1).cloned())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mock = args.iter().any(|a| a == "--mock-ask");
    let name = flag(&args, "--name").unwrap_or_else(|| "remote_desk".into());
    let file = settings_file();
    let mut settings = Settings::load(&file).map_err(|e| format!("{e:#}"))?;
    wisp_net::set_proxy(&settings.global_proxy());
    let root = settings.data_root(&default_root());

    let (desk, hear) = Desk::start(Config { root: root.clone(), name: name.clone(), app: env!("CARGO_PKG_VERSION").into(), around: Arc::new(|work| work()) });
    let log = || -> wisp_net::relay::Heard { Arc::new(|method: &str, path: &str, status: u16| eprintln!("relay: {method} {path} {status}")) };

    // The computer's own relay on the local network, when asked for, opening only the rooms of this desk's pairings.
    let near_at = args.iter().position(|a| a == "--near").map(|at| args.get(at + 1).filter(|value| !value.starts_with("--")).cloned().unwrap_or_else(|| format!("0.0.0.0:{}", wisp_core::remote::NEAR_PORT)));
    let near = match &near_at {
        Some(at) => {
            let own = wisp_net::relay::start_own(at, desk.opens(), log())?;
            let host = flag(&args, "--near-host").unwrap_or_else(wisp_net::relay::near_host);
            Some((format!("http://{host}:{}", own.address().port()), own))
        }
        None => None,
    };
    let near_url = near.as_ref().map(|(url, _)| url.clone());

    // The relay: the one named, else with `--near` its own alone, else one of its own on this computer, kept for as
    // long as this runs.
    let (relay, _own) = match (flag(&args, "--relay"), &near_url) {
        (Some(url), _) => (url, None),
        (None, Some(near)) => (near.clone(), None),
        (None, None) => {
            let port = flag(&args, "--port").unwrap_or_else(|| "4879".into());
            let own = match flag(&args, "--relay-key") {
                Some(key) => wisp_net::relay::start_keyed(&format!("127.0.0.1:{port}"), &key, log())?,
                None => wisp_net::relay::start(&format!("127.0.0.1:{port}"), log())?,
            };
            (format!("http://127.0.0.1:{port}"), Some(own))
        }
    };

    // The pairing kept from an earlier run through this relay, else a new one.
    settings.phones.retain(|phone| !phone.expired());
    // A pairing that moved to `--far` is kept there.
    let far = flag(&args, "--far").map(|far| far.trim_end_matches('/').to_string());
    let kept = settings.phones.iter().rev().find(|phone| phone.relay == relay || Some(&phone.relay) == far.as_ref()).cloned();
    let phone = match kept.filter(|_| !args.iter().any(|a| a == "--new")) {
        Some(phone) => phone,
        None => {
            let phone = Phone::waiting(&Link::new(&relay, &name)?.with_near(near_url.as_deref().unwrap_or_default()));
            settings.phones.push(phone.clone());
            settings.save(&file).map_err(|e| format!("{e:#}"))?;
            phone
        }
    };
    let secret: [u8; 32] = wisp_core::imagegen::unbase64(&phone.secret).and_then(|bytes| bytes.try_into().ok()).ok_or("the pairing's secret cannot be read")?;
    println!("{}", Link { relay: relay.clone(), near: String::new(), secret, name: name.clone() }.with_near(near_url.as_deref().unwrap_or_default()).url());
    eprintln!("data folder {}, relay {relay}{}{}", root.display(), near_url.as_ref().filter(|near| **near != relay).map(|near| format!(", its own {near}")).unwrap_or_default(), if phone.device.is_empty() { ", waiting for a phone's hello".to_string() } else { format!(", paired with {}", phone.name) });

    desk.set_near(near_url.as_deref());
    desk.set_far(far.as_deref().map(|far| (far, "")));
    // The key goes with the pairing to the desk, never into the link or the settings file of this example.
    desk.pair(&Phone { relay_key: flag(&args, "--relay-key").unwrap_or_default(), ..phone.clone() })?;
    let stops: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> = Arc::default();
    let every = flag(&args, "--notice").and_then(|secs| secs.parse::<u64>().ok()).filter(|secs| *secs > 0);
    let ended = AtomicBool::new(false);
    std::thread::scope(|scope| {
        if let Some(every) = every {
            let (desk, root, ended) = (&desk, &root, &ended);
            scope.spawn(move || {
                let mut slept = 0;
                while !ended.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    slept += 1;
                    if slept < every { continue }
                    slept = 0;
                    let Some(info) = wisp_core::libraries::list(root).into_iter().find(|info| !info.draft) else { continue };
                    let latest = wisp_core::store::Store::open(&info.dir).ok().and_then(|store| store.list_all_conversations().ok()).and_then(|all| all.into_iter().next());
                    let (conversation, paper, title) = latest.map(|c| (c.id, c.paper_id, c.title)).unwrap_or_default();
                    let notice = wisp_core::remote::Notice { library: info.id.clone(), library_name: info.name.clone(), what: wisp_core::remote::Noticed::Answer, conversation, paper, said: format!("助手答完了：「{title}」"), error: false };
                    eprintln!("notice to {} phone(s): {}", desk.notify(&wisp_core::remote::notice(&notice)), notice.said);
                }
            });
        }
        listen(&hear, &root, &mut settings, &file, mock, &stops);
        ended.store(true, Ordering::SeqCst);
    });
    Ok(())
}

/// What the phone says, answered until the pairing ends.
fn listen(hear: &async_channel::Receiver<Heard>, root: &std::path::Path, settings: &mut Settings, file: &std::path::Path, mock: bool, stops: &Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>) {
    while let Ok(heard) = hear.recv_blocking() {
        match heard {
            Heard::Hello { secret, device, first } => {
                eprintln!("hello from {} ({}, app {}){}", device.name, device.id, device.app, if first { ", paired" } else { "" });
                if let Some(kept) = settings.phones.iter_mut().find(|p| p.secret == secret) {
                    (kept.device, kept.name, kept.seen_at) = (device.id, device.name, wisp_core::time::now_iso());
                    let _ = settings.save(file);
                }
            }
            Heard::Seen { .. } => {}
            Heard::Ask { ask, reply, .. } => {
                eprintln!("ask {}: {}", ask.id, ask.text);
                if !mock {
                    reply.error(wisp_core::remote::REFUSED, "remote_desk 不回答问题：用 --mock-ask 让它演示一个回答。");
                    continue;
                }
                let stop = Arc::new(AtomicBool::new(false));
                stops.lock().unwrap_or_else(|p| p.into_inner()).insert(ask.id.clone(), stop.clone());
                let root = root.to_path_buf();
                std::thread::spawn(move || wisp_net::remote::play_mock(&root, &ask, &reply, &stop));
            }
            Heard::Podcast { library, paper, reply, .. } => {
                eprintln!("podcast of {paper} in {library}");
                if !mock {
                    reply.error(wisp_core::remote::REFUSED, "remote_desk 不生成播客：用 --mock-ask 让它演示一个。");
                    continue;
                }
                let root = root.to_path_buf();
                std::thread::spawn(move || wisp_net::remote::play_mock_podcast(&root, &library, &paper, &reply, std::time::Duration::from_millis(1500)));
            }
            Heard::Changed { library } => eprintln!("a paper was added to {library}"),
            Heard::Received { .. } => eprintln!("the phone took a PDF of 待读"),
            Heard::Signature { .. } => eprintln!("the phone sent a signature"),
            Heard::Moved { secret, relay } => {
                eprintln!("the phone moved to {relay}");
                if let Some(phone) = settings.phones.iter_mut().find(|p| p.secret == secret) { phone.relay = relay }
                let _ = settings.save(file);
            }
            Heard::Stop { ask, .. } => {
                eprintln!("stop {ask}");
                if let Some(stop) = stops.lock().unwrap_or_else(|p| p.into_inner()).get(&ask) { stop.store(true, Ordering::SeqCst) }
            }
            Heard::Unpaired { secret } | Heard::Expired { secret } => {
                eprintln!("the pairing ended");
                settings.phones.retain(|p| p.secret != secret);
                let _ = settings.save(file);
                break;
            }
        }
    }
}
