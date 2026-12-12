//! 手机, the computer's side of the wire (`docs/dev/mobile.md`): each paired phone kept in step with its room on the
//! relay, and the phone's side of the same wire, which the tests and the `remote_phone` example speak.
//!
//! The window holds one `Desk` and hands it the phones of `Settings::phones` (`Desk::pair`). Each pairing has a thread
//! that waits at the relay for what the phone sends (on the relay's socket where it offers one, `GET … wait=25`
//! otherwise: `Pairing::fetching`), opens it, and hands `hello`, `call` and `file`
//! to the engine (`wisp_core::remote::answer`) on a worker of their own; and a thread that seals what goes back and
//! posts it, in order. Both wait a while when the relay is not there (`Backoff`), and open the room anew when the relay
//! forgot it. What is the window's comes over the channel `Desk::start` gives (`Heard`): a phone that said hello, a
//! question for the assistant with the `Reply` its events go back through, a `stop`, a pairing ended.
//!
//! Dropped, a `Desk` stops every pairing: nothing more is answered or sent. A thread waiting at the relay ends when
//! its wait does, within `relay::WAIT_MOST` seconds (a second on a socket), without doing anything more.

use crate::mcp_serve::Around;
use crate::relay::{Backoff, Client, Trouble};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};
use wisp_core::relay::{self, Side};
use wisp_core::remote::{self, Arrived, Ask, Device, Frame, Keys, Link, Phone, Request, Seen};
use wisp_core::store::Store;

/// How long one fetch waits at the relay for what the phone sends, in seconds.
pub const WAIT: u64 = relay::WAIT_MOST;
/// How many of a phone's requests are answered at once; one more is answered `busy`.
pub const WORKERS_MOST: usize = 4;
/// How many bytes wait to be posted before a worker making more waits: a file is read no faster than it goes out.
const OUTBOX_MOST: usize = 2 << 20;
/// After the socket was refused for a reason a long poll is not (point 9: a proxy that does not pass it), how long the
/// computer long-polls before it tries the socket again.
const SOCKET_AGAIN: Duration = Duration::from_secs(3600);
/// A socket that stayed open this long was the relay reached: the backoff starts again from its first wait.
const SOCKET_HELD: Duration = Duration::from_secs(60);

/// How often a phone asking is told the window (`Heard::Seen`), at the most.
const SEEN_EVERY: Duration = Duration::from_secs(60);

/// What the window is told by the pairings, each named by its phone's secret (`Phone::secret`).
#[derive(Debug)]
pub enum Heard {
    /// A phone said hello; `first` when the pairing was waiting for it: the window keeps `device` in `Settings::phones`
    /// and closes the dialog of the pairing.
    Hello { secret: String, device: Device, first: bool },
    /// The phone asked something (at most once a minute): the window keeps when it was last seen.
    Seen { secret: String },
    /// A question for the window's assistant. Its events go back through `reply`, `done` or `failed` last.
    Ask { secret: String, ask: Ask, reply: Reply },
    /// The phone stopped the question whose id is `ask`: it ends with `done` and `stopped: true`.
    Stop { secret: String, ask: String },
    /// 生成播客: the podcast of `paper` in `library`, made by the window. What comes of it goes back through `reply`
    /// (`started`, `progress`, then `done` or `failed`), and to a phone that asks again while it is made.
    Podcast { secret: String, library: String, paper: String, reply: Reply },
    /// A phone added a paper to `library` (`add`): the window reads the library again where it holds it.
    Changed { library: String },
    /// The phone took a PDF that waited for it (`delivery`): one fewer waits.
    Received { secret: String },
    /// The phone sent a handwritten signature (`ink`), which took the place of the one kept here.
    Signature { secret: String },
    /// The phone was heard by the far relay the computer uses now (`Desk::set_far`), which is not the one it was
    /// paired through: it learnt of it from `hello` and moved. The window keeps `relay` as the pairing's, with that
    /// relay's key, so the pairing stays there when the computer later uses another. Told once a pairing.
    Moved { secret: String, relay: String },
    /// The phone ended the pairing; it was let go here, and the window forgets it.
    Unpaired { secret: String },
    /// The pairing waited `remote::PAIRING_SECS` for a phone that never said hello; it was let go here.
    Expired { secret: String },
}

/// What the desk answers with.
pub struct Config {
    /// The data folder.
    pub root: PathBuf,
    /// The computer's name, as the phone shows it.
    pub name: String,
    /// The app's version.
    pub app: String,
    /// Run around the answering of each request, on its thread: the window keeps the system from putting the app to
    /// rest (`nap::awake`), as for the MCP server.
    pub around: Around,
}

struct Shared {
    root: RwLock<PathBuf>,
    name: String,
    app: String,
    around: Around,
    heard: async_channel::Sender<Heard>,
    /// The relay the computer runs itself now (`Desk::set_near`), which `hello` tells a phone of.
    near: RwLock<Option<String>>,
    /// The far relay a pairing made now goes through, and its key (`Desk::set_far`), which `hello` tells a phone of.
    far: RwLock<Option<(String, String)>>,
}

/// Every pairing of this computer, while it runs.
pub struct Desk {
    shared: Arc<Shared>,
    pairings: Arc<Mutex<HashMap<String, Arc<Pairing>>>>,
}

impl Desk {
    /// A desk with no pairing yet, and where it tells the window what is the window's.
    pub fn start(config: Config) -> (Desk, async_channel::Receiver<Heard>) {
        let (heard, hear) = async_channel::unbounded();
        let shared = Arc::new(Shared { root: RwLock::new(config.root), name: config.name, app: config.app, around: config.around, heard, near: RwLock::new(None), far: RwLock::new(None) });
        (Desk { shared, pairings: Arc::default() }, hear)
    }

    fn pairings(&self) -> MutexGuard<'_, HashMap<String, Arc<Pairing>>> {
        self.pairings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Answer the phone `phone` from now on, one already paired or a new pairing waiting for its first hello, on every
    /// relay of it (`Phone::relays`: the one it was paired through, the far one the computer uses now and the
    /// computer's own while it runs one). One running already goes on as it was.
    pub fn pair(&self, phone: &Phone) -> Result<(), String> {
        let mut pairings = self.pairings();
        pairings.retain(|_, pairing| !pairing.stopped.load(Ordering::SeqCst));
        if pairings.contains_key(&phone.secret) { return Ok(()) }
        let keys = phone.keys().ok_or("这次配对的密钥读不出来。")?;
        let near = self.near();
        let (far, far_key) = self.far().unzip();
        // The key goes to the relay it is of: the pairing's to the one paired through, the setting's to the far one
        // used now; the computer's own takes none.
        let paired_through = phone.relays(None, None).remove(0);
        let key = |url: &str| if url == paired_through { phone.relay_key.clone() } else if far.as_deref() == Some(url) { far_key.clone().unwrap_or_default() } else { String::new() };
        let vias = phone.relays(far.as_deref(), near.as_deref()).into_iter().map(|url| Ok(Via { client: Client::new(&url, &keys.room, &keys.token)?.with_key(&key(&url)), url, outbox: Outbox::default() })).collect::<Result<Vec<Via>, String>>()?;
        let pairing = Arc::new(Pairing { secret: phone.secret.clone(), keys, phone: phone.clone(), device: Mutex::new(phone.device.clone()), posting: AtomicUsize::new(vias.len()), vias, last: AtomicUsize::new(0), seen: Mutex::default(), finished: Mutex::default(), adding: Mutex::default(), stopped: AtomicBool::new(false), stopped_fetching: AtomicBool::new(false), working: AtomicUsize::new(0), told_seen: Mutex::new(None), told_moved: AtomicBool::new(false), shared: self.shared.clone() });
        for via in 0..pairing.vias.len() {
            let (poller, poster) = (pairing.clone(), pairing.clone());
            let fetching = std::thread::Builder::new().name("wisp-remote-fetch".into()).spawn(move || poller.fetching(via));
            let posting = fetching.and_then(|_| std::thread::Builder::new().name("wisp-remote-post".into()).spawn(move || poster.posting(via)));
            if let Err(err) = posting {
                pairing.end(None);
                return Err(err.to_string());
            }
        }
        pairings.insert(phone.secret.clone(), pairing);
        Ok(())
    }

    /// End the pairing `secret` from this side: the phone is told (`remote::unpaired`) on every relay of it, and it
    /// deletes the room when it reads it; nothing more is answered here.
    pub fn unpair(&self, secret: &str) {
        if let Some(pairing) = self.pairings().remove(secret) { pairing.end(Some(remote::unpaired())) }
    }

    /// Stop answering the pairing `secret`, telling the phone nothing (the switch of 手机连接 turned off).
    pub fn leave(&self, secret: &str) {
        if let Some(pairing) = self.pairings().remove(secret) { pairing.end(None) }
    }

    /// Tell every phone answered now `frame` by itself (`remote::notice`): posted on each of its relays, after what
    /// waits there, since the phone reads whichever it is on when it next looks, and the relay keeps it until then.
    /// How many phones it went to.
    pub fn notify(&self, frame: &Frame) -> usize {
        let pairings: Vec<Arc<Pairing>> = self.pairings().values().filter(|pairing| !pairing.stopped.load(Ordering::SeqCst)).cloned().collect();
        let mut told = 0;
        for pairing in pairings {
            // Every relay, not only until one took it.
            let taken: Vec<bool> = (0..pairing.vias.len()).map(|via| pairing.push(via, frame.clone(), false)).collect();
            if taken.contains(&true) { told += 1 }
        }
        told
    }

    /// A hint only. A missed note is made up for by the next connection.
    pub fn reading(&self, secret: &str) {
        if let Some(pairing) = self.pairings().get(secret).cloned() {
            for via in 0..pairing.vias.len() {
                pairing.push(via, Frame::new(json!({"v":remote::V, "note":{"kind":"reading"}})), false);
            }
        }
    }

    /// The pairings answered now, by their secrets.
    pub fn paired(&self) -> Vec<String> {
        self.pairings().iter().filter(|(_, pairing)| !pairing.stopped.load(Ordering::SeqCst)).map(|(secret, _)| secret.clone()).collect()
    }

    /// The relays the pairing `secret` is answered on now.
    pub fn relays(&self, secret: &str) -> Vec<String> {
        self.pairings().get(secret).map(|pairing| pairing.vias.iter().map(|via| via.url.clone()).collect()).unwrap_or_default()
    }

    /// Answer out of another data folder from the next request on.
    pub fn set_root(&self, root: &Path) {
        *self.shared.root.write().unwrap_or_else(PoisonError::into_inner) = root.to_path_buf();
    }

    /// The relay the computer runs itself now (step 5), as a phone reaches it; `None` when it stopped running one.
    pub fn near(&self) -> Option<String> {
        self.shared.near.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The computer runs its own relay at `near` from now on, or none: every pairing is answered on it as well (a
    /// phone paired before learns of it from the next `hello`), each taken up anew on the relays it has now. A question
    /// answering meanwhile goes on, but what it sends no longer reaches the phone, which has `done` to ask again by.
    pub fn set_near(&self, near: Option<&str>) {
        let near = near.map(|near| near.trim().trim_end_matches('/').to_string()).filter(|near| !near.is_empty());
        {
            let mut kept = self.shared.near.write().unwrap_or_else(PoisonError::into_inner);
            if *kept == near { return }
            *kept = near;
        }
        self.again();
    }

    /// The far relay a pairing made now goes through, and its key; `None` when the computer uses none.
    pub fn far(&self) -> Option<(String, String)> {
        self.shared.far.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The computer goes through the far relay `far` (with its key) from now on, or none: every pairing is answered on
    /// it as well, beside the relay it was paired through, and `hello` tells the phone of it, so a phone paired through
    /// the computer's own relay alone, or through another relay, moves to it the next time it reaches the computer
    /// (`Heard::Moved`). Each pairing is taken up anew, as `set_near` does.
    pub fn set_far(&self, far: Option<(&str, &str)>) {
        let far = far.map(|(url, key)| (url.trim().trim_end_matches('/').to_string(), key.to_string())).filter(|(url, _)| !url.is_empty());
        {
            let mut kept = self.shared.far.write().unwrap_or_else(PoisonError::into_inner);
            if *kept == far { return }
            *kept = far;
        }
        self.again();
    }

    /// Every pairing taken up anew on the relays it has now.
    fn again(&self) {
        let running: Vec<Arc<Pairing>> = self.pairings().drain().map(|(_, pairing)| pairing).collect();
        for pairing in running {
            // One that ended by itself (unpaired, lapsed) stays ended.
            let live = !pairing.stopped.load(Ordering::SeqCst) && !pairing.stopped_fetching.load(Ordering::SeqCst);
            pairing.end(None);
            if !live { continue }
            let phone = Phone { device: pairing.device(), ..pairing.phone.clone() };
            let _ = self.pair(&phone);
        }
    }

    /// Which rooms the computer's own relay opens (`relay::start_own`): those of the pairings this desk answers, asked
    /// at each `PUT`, so a pairing made later is let in too.
    pub fn opens(&self) -> relay::Opens {
        let pairings = Arc::downgrade(&self.pairings);
        Arc::new(move |room: &str| {
            let Some(pairings) = pairings.upgrade() else { return false };
            let pairings = pairings.lock().unwrap_or_else(PoisonError::into_inner);
            pairings.values().any(|pairing| pairing.keys.room == room && !pairing.stopped.load(Ordering::SeqCst))
        })
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        for (_, pairing) in self.pairings().drain() { pairing.end(None) }
    }
}

/// Where the events of one `ask` go back to the phone: by the relay a frame of the phone last came by.
#[derive(Clone)]
pub struct Reply {
    re: String,
    pairing: Arc<Pairing>,
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reply").field("re", &self.re).finish_non_exhaustive()
    }
}

impl Reply {
    /// The id of the `ask` this answers.
    pub fn id(&self) -> &str {
        &self.re
    }

    /// Send one event (`{"kind": "text", "add": …}`, …) to the phone; it is posted in order, after those before it, on
    /// the relay the phone was last heard on. `false` once the pairing stopped. It never waits.
    pub fn event(&self, event: Value) -> bool {
        let last = event["kind"] == "done" || event["kind"] == "failed";
        self.send(remote::event(&self.re, event), last)
    }

    /// Answer the `ask` with an error instead of events (`remote::BUSY` for a conversation that is answering, …).
    pub fn error(&self, code: &str, sentence: &str) -> bool {
        self.send(remote::error(&self.re, code, sentence), true)
    }

    fn send(&self, frame: Frame, last: bool) -> bool {
        // The last frame is kept: a phone that changed relays before it came asks again, and is sent it there.
        if last { self.pairing.finish(&self.re, frame.clone()) }
        self.pairing.push(self.pairing.last.load(Ordering::SeqCst), frame, false)
    }

    /// Whether the pairing stopped: nothing sent from now on reaches the phone.
    pub fn stopped(&self) -> bool {
        self.pairing.stopped.load(Ordering::SeqCst)
    }
}

/// The frames waiting to be posted to one relay, in order.
#[derive(Default)]
struct Outbox {
    queue: Mutex<Queued>,
    changed: Condvar,
}

#[derive(Default)]
struct Queued {
    frames: VecDeque<Frame>,
    bytes: usize,
    /// Nothing more is taken; what is there is posted, and then the poster ends.
    closing: bool,
}

impl Outbox {
    fn lock(&self) -> MutexGuard<'_, Queued> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Put `frame` after those waiting; with `patient`, first wait until fewer than `OUTBOX_MOST` bytes wait.
    fn push(&self, frame: Frame, patient: bool, stopped: &AtomicBool) -> bool {
        let mut queued = self.lock();
        while patient && queued.bytes > OUTBOX_MOST && !stopped.load(Ordering::SeqCst) && !queued.closing {
            queued = self.changed.wait_timeout(queued, Duration::from_millis(500)).map_or_else(|poisoned| poisoned.into_inner().0, |(queued, _)| queued);
        }
        if stopped.load(Ordering::SeqCst) || queued.closing { return false }
        queued.bytes += frame.body.len() + 256;
        queued.frames.push_back(frame);
        self.changed.notify_all();
        true
    }

    /// The next frame to post; `None` once the pairing stopped, or closed and all was posted.
    fn pop(&self, stopped: &AtomicBool) -> Option<Frame> {
        let mut queued = self.lock();
        loop {
            if stopped.load(Ordering::SeqCst) { return None }
            if let Some(frame) = queued.frames.pop_front() {
                queued.bytes -= frame.body.len() + 256;
                self.changed.notify_all();
                return Some(frame);
            }
            if queued.closing { return None }
            queued = self.changed.wait(queued).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Wait `wait`, or less when the pairing stops.
    fn nap(&self, wait: Duration, stopped: &AtomicBool) {
        let until = Instant::now() + wait;
        let mut queued = self.lock();
        while !stopped.load(Ordering::SeqCst) {
            let now = Instant::now();
            if now >= until { return }
            queued = self.changed.wait_timeout(queued, until - now).map_or_else(|poisoned| poisoned.into_inner().0, |(queued, _)| queued);
        }
    }
}

/// One relay of a pairing: its room there, and what waits to be posted to it.
struct Via {
    url: String,
    client: Client,
    outbox: Outbox,
}

/// How many `ask`s of a pairing keep their last frame, to send again to a phone that changed relays before it came.
const FINISHED_KEPT: usize = 16;

/// One pairing at work.
struct Pairing {
    secret: String,
    keys: Keys,
    phone: Phone,
    /// The phone's id once it said hello.
    device: Mutex<String>,
    /// Its relays, each polled by a thread of its own; the first the one it was paired through.
    vias: Vec<Via>,
    /// The relay a frame of the phone last came by: where what the computer sends by itself (an `ask`'s events) goes.
    last: AtomicUsize,
    /// The ids of its latest requests, and the relay each came by.
    seen: Mutex<Seen>,
    /// The last frame of the latest `ask`s, by their ids.
    finished: Mutex<VecDeque<(String, Frame)>>,
    /// The `add`s and uploads being worked on now, by what the phone names them: one sent again meanwhile waits for
    /// the answer on its way, and one sent again after it ended without an answer kept (`failed`) is answered anew.
    adding: Mutex<std::collections::HashSet<String>>,
    /// The posters still at work: the last to end marks the pairing stopped.
    posting: AtomicUsize,
    stopped: AtomicBool,
    /// Ended from here: nothing more is fetched, and the last frame goes out before the posting stops.
    stopped_fetching: AtomicBool,
    /// The requests being answered now.
    working: AtomicUsize,
    /// When the window was last told the phone asked something.
    told_seen: Mutex<Option<Instant>>,
    /// The window was told the phone moved to the far relay used now (`Heard::Moved`).
    told_moved: AtomicBool,
    shared: Arc<Shared>,
}

impl Pairing {
    fn tell(&self, heard: Heard) -> bool {
        self.shared.heard.try_send(heard).is_ok()
    }

    /// `frame` posted to the relay `via`, after what waits there.
    fn push(&self, via: usize, frame: Frame, patient: bool) -> bool {
        let Some(via) = self.vias.get(via).or(self.vias.first()) else { return false };
        via.outbox.push(frame, patient, &self.stopped)
    }

    fn finish(&self, ask: &str, frame: Frame) {
        let mut finished = self.finished.lock().unwrap_or_else(PoisonError::into_inner);
        finished.retain(|(id, _)| id != ask);
        if finished.len() >= FINISHED_KEPT { finished.pop_front(); }
        finished.push_back((ask.to_string(), frame));
    }

    fn finished(&self, ask: &str) -> Option<Frame> {
        self.finished.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(id, _)| id == ask).map(|(_, frame)| frame.clone())
    }

    /// Stop; with a last frame, posted on every relay before its poster ends.
    fn end(&self, last: Option<Frame>) {
        match last {
            Some(frame) => {
                for via in &self.vias {
                    via.outbox.push(frame.clone(), false, &self.stopped);
                    via.outbox.lock().closing = true;
                }
                // The fetching ends now; the posting once the frame is out (or after a while, when it cannot be).
                self.stopped_fetching.store(true, Ordering::SeqCst);
            }
            None => self.stopped.store(true, Ordering::SeqCst),
        }
        for via in &self.vias { via.outbox.changed.notify_all() }
    }

    /// The room deleted on every relay: the phone ended the pairing, or never came.
    fn delete_rooms(&self) {
        for via in &self.vias { let _ = via.client.delete(); }
    }

    /// Wait for what the phone sends by the relay `via`, and answer it, until the pairing stops: on the relay's socket
    /// where it offers one (`GET /` says `"socket": true`), by long polls where it does not or where the socket cannot
    /// be had (`docs/dev/mobile.md`, "A socket for the side that waits", 8 and 9). `after` is the last frame handled
    /// either way, so a change between them loses nothing.
    fn fetching(self: Arc<Self>, via: usize) {
        let (client, outbox) = (&self.vias[via].client, &self.vias[via].outbox);
        let mut after = 0;
        let mut backoff = Backoff::default();
        let mut opened = client.open().is_ok();
        // When the socket is to be tried: now, or after a while of long polls.
        let mut socket_at = Instant::now();
        while !self.stopping() {
            if self.expired(via) { return }
            if !opened {
                match client.open() {
                    Ok(()) => (opened, after) = (true, 0),
                    Err(Trouble::Later(wait)) => outbox.nap(wait, &self.stopped),
                    Err(_) => outbox.nap(backoff.wait(), &self.stopped),
                }
                continue;
            }
            if Instant::now() >= socket_at {
                if !client.offers_socket() {
                    socket_at = Instant::now() + SOCKET_AGAIN;
                    continue;
                }
                match client.socket(Side::Desk, after) {
                    Ok(socket) => {
                        let since = Instant::now();
                        let ended = self.socket_held(via, socket, &mut after);
                        if since.elapsed() >= SOCKET_HELD { backoff.reset() }
                        match ended {
                            None => return,
                            // The room gone: opened anew, from `after=0`.
                            Some(crate::socket::Ended::Closed(Some(wisp_core::socket::GONE))) => opened = false,
                            // Another took its place (4409) or it broke: again after the backoff.
                            Some(_) => outbox.nap(backoff.wait(), &self.stopped),
                        }
                    }
                    Err(crate::socket::Refused::Trouble(Trouble::Gone)) => opened = false,
                    Err(crate::socket::Refused::Trouble(Trouble::Later(wait))) => outbox.nap(wait, &self.stopped),
                    Err(crate::socket::Refused::Trouble(_)) => outbox.nap(backoff.wait(), &self.stopped),
                    Err(crate::socket::Refused::Fallback(_)) => socket_at = Instant::now() + SOCKET_AGAIN,
                }
                continue;
            }
            match client.fetch(Side::Desk, after, WAIT) {
                Ok(frames) => {
                    backoff.reset();
                    for (seq, sealed) in frames {
                        after = after.max(seq);
                        if self.stopped.load(Ordering::SeqCst) { return }
                        self.heard(via, &sealed);
                    }
                }
                Err(Trouble::Gone) => opened = false,
                Err(Trouble::Later(wait)) => outbox.nap(wait, &self.stopped),
                Err(Trouble::Away(_) | Trouble::Refused(_) | Trouble::Unopened(_)) => outbox.nap(backoff.wait(), &self.stopped),
            }
        }
    }

    /// What comes on a socket, handled and acknowledged, until it ends (how, `None` when the pairing stopped or ran out).
    fn socket_held(self: &Arc<Self>, via: usize, mut socket: crate::socket::Socket, after: &mut u64) -> Option<crate::socket::Ended> {
        loop {
            if self.stopping() || self.expired(via) {
                socket.close();
                return None;
            }
            match socket.frames() {
                Ok(frames) if frames.is_empty() => {}
                Ok(frames) => {
                    for (seq, sealed) in frames {
                        if self.stopped.load(Ordering::SeqCst) { return None }
                        self.heard(via, &sealed);
                        *after = (*after).max(seq);
                    }
                    if let Err(ended) = socket.acknowledge(*after) { return Some(ended) }
                }
                Err(ended) => return Some(ended),
            }
        }
    }

    fn stopping(&self) -> bool {
        self.stopped.load(Ordering::SeqCst) || self.stopped_fetching.load(Ordering::SeqCst)
    }

    /// The pairing's link ran out before a phone used it: its rooms are deleted and the window told.
    fn expired(&self, via: usize) -> bool {
        if via == 0 && self.device().is_empty() && self.phone.expired() {
            self.delete_rooms();
            self.end(None);
            self.tell(Heard::Expired { secret: self.secret.clone() });
            return true;
        }
        false
    }

    fn device(&self) -> String {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// One frame from the phone, by the relay `via`.
    fn heard(self: &Arc<Self>, via: usize, sealed: &[u8]) {
        // A frame that does not open was not sealed by the phone: dropped, never answered.
        let Some(frame) = self.keys.open_frame(Side::Desk, sealed) else { return };
        // The phone is there now: what the computer sends by itself goes there.
        self.last.store(via, Ordering::SeqCst);
        // By the far relay used now, not the one it was paired through: it learnt of it from `hello`, and the pairing
        // is kept there from now on.
        let paired_through = self.phone.relays(None, None).remove(0);
        if let Some(url) = self.vias.get(via).map(|via| &via.url) && *url != paired_through && self.shared.far.read().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|(far, _)| far == url) && !self.told_moved.swap(true, Ordering::SeqCst) {
            self.tell(Heard::Moved { secret: self.secret.clone(), relay: url.clone() });
        }
        if frame.head["note"]["kind"] == "unpaired" {
            self.delete_rooms();
            self.end(None);
            self.tell(Heard::Unpaired { secret: self.secret.clone() });
            return;
        }
        let request = match remote::request_of(&frame) {
            Ok(request) => request,
            Err(answer) => {
                if let Some(answer) = answer { self.push(via, answer, false); }
                return;
            }
        };
        // A part of a file already taken in (the phone asks again how far it came, or sends the last part again):
        // the answer it had, under this request's id.
        if let Request::Put(part) = &request && let Some(mut last) = self.finished(&part.upload) {
            last.head["re"] = json!(part.id);
            self.push(via, last, false);
            return;
        }
        let arrived = self.seen.lock().unwrap_or_else(PoisonError::into_inner).arrived(request.id(), via);
        match (arrived, &request) {
            // An outbox sends a paper again under its own id when it missed the answer: the answer it had, or, while it
            // is being added, the answer on its way. One that ended `failed` kept nothing, and is added anew.
            (Arrived::Again | Arrived::Moved, Request::Add { .. } | Request::Screen { .. } | Request::Unscreen { .. }) => {
                if let Some(last) = self.finished(request.id()) {
                    self.push(via, last, false);
                    return;
                }
                if self.adding.lock().unwrap_or_else(PoisonError::into_inner).contains(request.id()) { return }
            }
            (Arrived::Again, _) => return,
            // A question is not asked twice: its events go where the phone is now, and when it ended already, its last
            // frame is sent again there. Nor is a podcast made twice: its frames go where the phone is now as well.
            (Arrived::Moved, Request::Ask(_) | Request::Podcast { .. }) => {
                if let Some(last) = self.finished(request.id()) { self.push(via, last, false); }
                return;
            }
            // Asked again by another relay, a request that reads is answered again on it.
            _ => {}
        }
        {
            let mut told = self.told_seen.lock().unwrap_or_else(PoisonError::into_inner);
            if told.is_none_or(|at| at.elapsed() >= SEEN_EVERY) {
                *told = Some(Instant::now());
                self.tell(Heard::Seen { secret: self.secret.clone() });
            }
        }
        match request {
            Request::Ask(ask) => {
                let id = ask.id.clone();
                let reply = Reply { re: id.clone(), pairing: self.clone() };
                // No window takes questions: the engine says so.
                if !self.tell(Heard::Ask { secret: self.secret.clone(), ask: ask.clone(), reply }) { self.answer_here(via, Request::Ask(ask)) }
            }
            Request::Stop { id, ask } => {
                self.push(via, remote::ok(&id, json!({})), false);
                if arrived == Arrived::New { self.tell(Heard::Stop { secret: self.secret.clone(), ask }); }
            }
            Request::Podcast { id, library, paper } => {
                let reply = Reply { re: id.clone(), pairing: self.clone() };
                // No window makes podcasts: the engine says so.
                if !self.tell(Heard::Podcast { secret: self.secret.clone(), library: library.clone(), paper: paper.clone(), reply }) { self.answer_here(via, Request::Podcast { id, library, paper }) }
            }
            request => {
                if self.working.fetch_add(1, Ordering::SeqCst) >= WORKERS_MOST {
                    self.working.fetch_sub(1, Ordering::SeqCst);
                    self.push(via, remote::error(request.id(), remote::BUSY, "电脑正忙着回答手机之前的请求，请稍后再试。"), false);
                    return;
                }
                let pairing = self.clone();
                let started = std::thread::Builder::new().name("wisp-remote-answer".into()).spawn(move || {
                    pairing.answer_here(via, request);
                    pairing.working.fetch_sub(1, Ordering::SeqCst);
                });
                if started.is_err() { self.working.fetch_sub(1, Ordering::SeqCst); }
            }
        }
    }

    /// A request answered by the engine, its frames posted to the relay `via` as they are made. A paper added (`add`)
    /// takes a while, in which the phone may change relays: its answer goes where the phone is when it is made, and is
    /// kept to be sent again there, as an `ask`'s last frame is.
    fn answer_here(&self, via: usize, request: Request) {
        let root = self.shared.root.read().unwrap_or_else(PoisonError::into_inner).clone();
        let near = self.shared.near.read().unwrap_or_else(PoisonError::into_inner).clone();
        let far = self.shared.far.read().unwrap_or_else(PoisonError::into_inner).as_ref().map(|(url, _)| url.clone());
        let device = self.device();
        let near_address = near.as_deref().and_then(crate::relay::near_by_address);
        let desk = remote::Desk { room: &self.keys.room, root: &root, name: &self.shared.name, app: &self.shared.app, device: &device, near: near.as_deref(), near_address: near_address.as_deref(), far: far.as_deref(), fetch: &crate::get_text, download: &crate::download, reach: crate::reach() };
        // What is kept to be sent again, by what the phone names it: an `add` by its id, a file by its upload; and the
        // library a paper may come into.
        let added = match &request {
            Request::Add { id, library, .. } => Some((id.clone(), library.clone())),
            Request::Put(part) => Some((part.upload.clone(), part.library.clone())),
            // A decision of 筛选 is written once: the same id come again gets the answer it had.
            Request::Screen { id, library, .. } | Request::Unscreen { id, library, .. } => Some((id.clone(), library.clone())),
            _ => None,
        };
        let screening = matches!(request, Request::Screen { .. } | Request::Unscreen { .. });
        let mut changed = false;
        let mut done = false;
        if let Some((id, _)) = &added { self.adding.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone()); }
        let mut send = |frame: Frame| match &added {
            // A part of a file that is not the last is answered where it came from, and not kept.
            Some(_) if frame.head["ok"].get("have").is_some() => self.push(via, frame, true),
            Some((id, _)) => {
                changed |= frame.head["ok"]["outcome"] == "added" || screening && frame.head.get("ok").is_some();
                // What may pass is not kept: the same id or upload sent again is tried anew (an upload from its start,
                // its bytes gone).
                let passing = frame.head["code"] == remote::FAILED || frame.head["code"] == remote::BUSY || frame.head["ok"]["outcome"] == "failed";
                if !passing { self.finish(id, frame.clone()) }
                self.push(self.last.load(Ordering::SeqCst), frame, true)
            }
            None => {
                done |= frame.head.get("ok").is_some();
                self.push(via, frame, true)
            }
        };
        let mut said = None;
        (self.shared.around)(&mut || said = remote::answer(&request, &desk, &mut send));
        if let Some((id, _)) = &added { self.adding.lock().unwrap_or_else(PoisonError::into_inner).remove(id); }
        if let Some((_, library)) = added.filter(|_| changed) { self.tell(Heard::Changed { library }); }
        match &request {
            Request::Received { .. } if done => { self.tell(Heard::Received { secret: self.secret.clone() }); }
            Request::Signature { .. } if done => { self.tell(Heard::Signature { secret: self.secret.clone() }); }
            _ => {}
        }
        let Some(phone) = said else { return };
        let first = {
            let mut kept = self.device.lock().unwrap_or_else(PoisonError::into_inner);
            let first = kept.is_empty();
            if first { *kept = phone.id.clone() }
            first
        };
        self.tell(Heard::Hello { secret: self.secret.clone(), device: phone, first });
    }

    /// Post what waits for the relay `via`, in order, until the pairing stops or closed and all was posted. The last
    /// poster to end marks the pairing stopped.
    fn posting(self: Arc<Self>, via: usize) {
        self.post_all(via);
        if self.posting.fetch_sub(1, Ordering::SeqCst) == 1 { self.stopped.store(true, Ordering::SeqCst) }
        for via in &self.vias { via.outbox.changed.notify_all() }
    }

    fn post_all(&self, via: usize) {
        let Via { client, outbox, .. } = &self.vias[via];
        let mut backoff = Backoff::default();
        // A pairing ended from here gives its last frame this long to go out.
        let mut closing_since: Option<Instant> = None;
        while let Some(frame) = outbox.pop(&self.stopped) {
            let sealed = self.keys.seal_frame(Side::Phone, &frame);
            loop {
                if self.stopped.load(Ordering::SeqCst) { return }
                if outbox.lock().closing && closing_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(30) { return }
                match client.post(Side::Phone, &sealed) {
                    Ok(_) => {
                        backoff.reset();
                        break;
                    }
                    Err(Trouble::Gone) => {
                        if client.open().is_err() { outbox.nap(backoff.wait(), &self.stopped) }
                    }
                    Err(Trouble::Later(wait)) => outbox.nap(wait, &self.stopped),
                    Err(Trouble::Away(_) | Trouble::Unopened(_)) => outbox.nap(backoff.wait(), &self.stopped),
                    // Refused for good (a frame too long): the phone hears nothing of it and asks again in time.
                    Err(Trouble::Refused(_)) => break,
                }
            }
        }
    }
}

// ---- the phone's side

/// How soon the computer's own relay must answer `GET /` for a phone to take it (step 5).
pub const NEAR_WITHIN: Duration = Duration::from_millis(1500);
/// How many failures in a row make a phone choose its relay again.
const FAILURES_MOST: u32 = 2;
/// How long a phone waits for the computer to open a room on a relay set up with a key (`Trouble::Unopened`) before
/// a post gives up: the computer asks a relay that was away again within a minute (`Backoff::MOST`).
const UNOPENED_WAIT: Duration = Duration::from_secs(90);

/// One relay as the phone reaches it: the room there, and the last frame it read from it.
struct Way {
    url: String,
    client: Client,
    after: u64,
}

impl Way {
    fn new(url: &str, keys: &Keys) -> Result<Way, String> {
        Ok(Way { url: url.trim_end_matches('/').to_string(), client: Client::new(url, &keys.room, &keys.token)?, after: 0 })
    }
}

/// The phone's end of a pairing, as the tests and `remote_phone` speak it, and the reference of what a client does
/// (`docs/dev/mobile.md`, "Another client"): a request sealed and posted, what comes back fetched and opened, a part
/// of a file or of an answer put together. Of the link's relay and the computer's own (`near`) it uses one at a time:
/// the near one when it answers within `NEAR_WITHIN`, else the far one, chosen again (`choose`) after two failures in
/// a row; on a change it opens the room there, says `hello` again and sends again what was not answered.
pub struct PhoneSide {
    keys: Keys,
    far: Way,
    near: Option<Way>,
    on_near: bool,
    failures: u32,
    /// The requests sent and not answered yet, sealed, by their ids.
    pending: Vec<(String, Vec<u8>)>,
    /// The phone as its last `hello` said it.
    device: Option<Device>,
    /// What came for requests not asked about yet.
    waiting: VecDeque<Frame>,
    /// Frames that did not open.
    pub dropped: usize,
    /// Each change of relay, a line for the person.
    pub moved: Vec<String>,
}

/// A file as it came: its bytes from where it was asked from, how long it is, and its hash.
#[derive(Debug)]
pub struct Fetched {
    pub bytes: Vec<u8>,
    pub total: u64,
    pub sha256: String,
}

impl PhoneSide {
    pub fn new(link: &Link) -> Result<PhoneSide, String> {
        let keys = link.keys();
        let far = Way::new(&link.relay, &keys)?;
        let near = if link.near.is_empty() { None } else { Some(Way::new(&link.near, &keys)?) };
        Ok(PhoneSide { keys, far, near, on_near: false, failures: 0, pending: vec![], device: None, waiting: VecDeque::new(), dropped: 0, moved: vec![] })
    }

    /// The relay used now.
    pub fn relay(&self) -> &str {
        &self.way_ref().url
    }

    /// The computer's own relay as the phone knows it (from the link, then from each `hello`).
    pub fn near(&self) -> Option<&str> {
        self.near.as_ref().map(|way| way.url.as_str())
    }

    fn way_ref(&self) -> &Way {
        match &self.near {
            Some(near) if self.on_near => near,
            _ => &self.far,
        }
    }

    fn way(&mut self) -> &mut Way {
        match &mut self.near {
            Some(near) if self.on_near => near,
            _ => &mut self.far,
        }
    }

    /// Choose the relay again: the computer's own when it answers `GET /` within `NEAR_WITHIN`, else the far one. On a
    /// change the room is opened there, `hello` said again and what was not answered sent again, with its ids (the
    /// computer passes over what it read already by that relay). Whether it changed.
    pub fn choose(&mut self) -> bool {
        self.failures = 0;
        let near = self.near.as_ref().is_some_and(|near| crate::relay::greet_within(&near.url, NEAR_WITHIN).is_ok());
        if near == self.on_near { return false }
        self.on_near = near;
        self.moved.push(format!("now through {}", self.relay()));
        let _ = self.way().client.open();
        if let Some(device) = self.device.clone() {
            let (_, sealed) = self.seal(json!({"do": "hello", "device": device}));
            let _ = self.way().client.post(Side::Desk, &sealed);
        }
        for (_, sealed) in self.pending.clone() { let _ = self.way().client.post(Side::Desk, &sealed); }
        true
    }

    /// One more failure; the second in a row chooses the relay again.
    fn failed(&mut self) {
        self.failures += 1;
        if self.failures >= FAILURES_MOST { self.choose(); }
    }

    /// Choose the relay, then open the room there (or check the token is its). On a relay set up with a key the phone
    /// cannot open it: it waits for the computer to, up to `UNOPENED_WAIT`.
    pub fn open(&mut self) -> Result<(), Trouble> {
        self.choose();
        let until = Instant::now() + UNOPENED_WAIT;
        loop {
            match self.way().client.open() {
                Err(Trouble::Unopened(_)) if Instant::now() < until => std::thread::sleep(Duration::from_millis(500)),
                opened => return opened,
            }
        }
    }

    /// How many seconds ago the computer was last seen at the relay used now (0 while it waits there); `None` never.
    pub fn desk_seen(&self) -> Result<Option<u64>, Trouble> {
        self.way_ref().client.seen().map(|(desk, _)| desk)
    }

    /// `head` sealed as a request, with `v` and a new `id`: the id and the sealed bytes, to post (`post`).
    pub fn seal(&self, head: Value) -> (String, Vec<u8>) {
        self.seal_with(head, vec![])
    }

    /// A request with a body (the pictures of an `ask`), sealed with a new id.
    pub fn seal_with(&self, mut head: Value, body: Vec<u8>) -> (String, Vec<u8>) {
        let id = remote::new_id();
        head["v"] = json!(remote::V);
        head["id"] = json!(id);
        (id, self.keys.seal_frame(Side::Desk, &Frame { head, body }))
    }

    /// Post a sealed frame to the desk; a room the relay forgot is opened again first. On a relay set up with a key the
    /// phone cannot open it (it has no key): it waits for the computer to, up to `UNOPENED_WAIT`.
    pub fn post(&mut self, sealed: &[u8]) -> Result<(), String> {
        let (mut tries, until) = (0, Instant::now() + UNOPENED_WAIT);
        while tries < 6 {
            tries += 1;
            match self.way().client.post(Side::Desk, sealed) {
                Ok(_) => {
                    self.failures = 0;
                    return Ok(());
                }
                Err(Trouble::Gone) => {
                    let way = self.way();
                    way.after = 0;
                    if let Err(Trouble::Unopened(said)) = way.client.open() {
                        if Instant::now() >= until { return Err(said) }
                        std::thread::sleep(Duration::from_secs(1));
                        tries -= 1;
                    }
                }
                Err(Trouble::Later(wait)) => std::thread::sleep(wait),
                Err(Trouble::Away(_)) => {
                    std::thread::sleep(Duration::from_millis(500));
                    self.failed();
                }
                Err(trouble) => return Err(trouble.to_string()),
            }
        }
        Err("发不出去：中转服务器一直不接。".into())
    }

    /// Send `head` as a request; its id. It is sent again where the phone goes until it is answered (`answered`).
    pub fn send(&mut self, head: Value) -> Result<String, String> {
        self.send_with(head, vec![])
    }

    /// `send` with a body.
    pub fn send_with(&mut self, head: Value, body: Vec<u8>) -> Result<String, String> {
        let (id, sealed) = self.seal_with(head, body);
        self.pending.push((id.clone(), sealed.clone()));
        self.post(&sealed)?;
        Ok(id)
    }

    /// The request `id` was answered: not sent again.
    fn answered(&mut self, id: &str) {
        self.pending.retain(|(pending, _)| pending != id);
    }

    /// Fetch once, waiting up to `wait` seconds; what came is kept for `next`.
    fn fetch(&mut self, wait: u64) -> Result<(), String> {
        let way = self.way();
        match way.client.fetch(Side::Phone, way.after, wait) {
            Ok(frames) => {
                self.failures = 0;
                for (seq, sealed) in frames {
                    let way = self.way();
                    if seq <= way.after { continue }
                    way.after = seq;
                    match self.keys.open_frame(Side::Phone, &sealed) {
                        Some(frame) => self.waiting.push_back(frame),
                        None => self.dropped += 1,
                    }
                }
                Ok(())
            }
            Err(Trouble::Gone) => {
                let way = self.way();
                way.after = 0;
                match way.client.open() {
                    // A relay set up with a key: the computer opens the room, the phone waits for it to.
                    Err(Trouble::Unopened(_)) => {
                        std::thread::sleep(Duration::from_secs(1));
                        Ok(())
                    }
                    opened => opened.map_err(|trouble| trouble.to_string()),
                }
            }
            Err(Trouble::Later(wait)) => {
                std::thread::sleep(wait);
                Ok(())
            }
            Err(Trouble::Away(_)) => {
                std::thread::sleep(Duration::from_millis(500));
                self.failed();
                Ok(())
            }
            Err(trouble) => Err(trouble.to_string()),
        }
    }

    /// The next frame answering `id` (or, with `id` empty, the next frame at all), waiting until `within` passed.
    pub fn next(&mut self, id: &str, within: Duration) -> Result<Frame, String> {
        self.next_where(|frame| id.is_empty() || frame.head["re"] == id, within)
    }

    /// The next note of `kind` the computer sent by itself (`notice`, `unpaired`), waiting until `within` passed.
    pub fn note(&mut self, kind: &str, within: Duration) -> Result<Frame, String> {
        self.next_where(|frame| frame.head["note"]["kind"] == kind, within)
    }

    fn next_where(&mut self, wanted: impl Fn(&Frame) -> bool, within: Duration) -> Result<Frame, String> {
        let until = Instant::now() + within;
        loop {
            if let Some(at) = self.waiting.iter().position(&wanted) {
                return Ok(self.waiting.remove(at).unwrap_or_else(|| Frame::new(json!({}))));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() { return Err("电脑没有回答。".into()) }
            self.fetch(left.as_secs().clamp(1, WAIT))?;
        }
    }

    /// The answer to `id` whole: its frame, or the frame its parts make.
    pub fn answer(&mut self, id: &str, within: Duration) -> Result<Frame, String> {
        let answer = self.answer_whole(id, within);
        self.answered(id);
        answer
    }

    fn answer_whole(&mut self, id: &str, within: Duration) -> Result<Frame, String> {
        let first = self.next(id, within)?;
        if first.head.get("part").is_none() { return Ok(first) }
        let fetched = self.parts(id, first, within)?;
        Frame::from_bytes(&fetched.bytes).ok_or_else(|| "电脑的回答读不出来。".into())
    }

    /// The parts of `id` from `first` on, put together and checked against their hash. A part sent again (the request
    /// was sent again by another relay) starts the file anew.
    fn parts(&mut self, id: &str, first: Frame, within: Duration) -> Result<Fetched, String> {
        let mut part = first;
        let mut bytes = vec![];
        let start = part.head["part"]["from"].as_u64().unwrap_or(0);
        loop {
            if let Some(error) = part.head["error"].as_str() { return Err(error.to_string()) }
            let about = &part.head["part"];
            let from = about["from"].as_u64().unwrap_or(0);
            // A part from before what is held: the answer came again from its beginning, by another relay.
            if from < start + bytes.len() as u64 { bytes.truncate(from.saturating_sub(start) as usize) }
            bytes.extend_from_slice(&part.body);
            if about["last"] == true {
                let (total, sha256) = (about["total"].as_u64().unwrap_or(0), about["sha256"].as_str().unwrap_or_default().to_string());
                return Ok(Fetched { bytes, total, sha256 });
            }
            part = self.next(id, within)?;
        }
    }

    /// The far relay as the phone knows it (from the link, then from each `hello`).
    pub fn far(&self) -> &str {
        &self.far.url
    }

    /// `hello`: what the computer says of itself. Its `relay` is the far relay the computer goes through now: one the
    /// phone does not use yet takes the place of its far one (a pairing made through the computer's own relay alone,
    /// or through an earlier relay), `null` and none leaving it. Its `near` is the computer's own relay as it is now:
    /// kept, `null` forgetting it; an answer without it (an older computer) leaves what the link said.
    pub fn hello(&mut self, device: &Device) -> Result<Value, String> {
        self.device = Some(device.clone());
        let id = self.send(json!({"do": "hello", "device": device}))?;
        let (ok, _) = ok_of(self.answer(&id, Duration::from_secs(60))?)?;
        if let Some(relay) = ok["relay"].as_str().map(|relay| relay.trim_end_matches('/')).filter(|relay| remote::relay_allowed(relay) && *relay != self.far.url) {
            self.far = Way::new(relay, &self.keys)?;
            if !self.on_near {
                self.moved.push(format!("now through {}", self.relay()));
                let _ = self.far.client.open();
            }
        }
        match ok.get("near") {
            Some(Value::String(near)) if self.near().is_none_or(|known| known != near.trim_end_matches('/')) => self.near = Some(Way::new(near, &self.keys)?),
            Some(Value::Null) if self.near.is_some() => {
                self.near = None;
                if self.on_near {
                    self.on_near = false;
                    self.moved.push(format!("now through {}", self.relay()));
                }
            }
            _ => {}
        }
        Ok(ok)
    }

    /// A tool's result, and the picture it carried.
    pub fn call(&mut self, tool: &str, args: Value) -> Result<(Value, Vec<u8>), String> {
        let id = self.send(json!({"do": "call", "tool": tool, "args": args}))?;
        ok_of(self.answer(&id, Duration::from_secs(120))?)
    }

    /// A file of a paper from byte `from`, its hash that of the whole file.
    pub fn file(&mut self, library: &str, paper: &str, file: &str, from: u64) -> Result<Fetched, String> {
        let id = self.send(json!({"do": "file", "library": library, "paper": paper, "file": file, "from": from}))?;
        let fetched = self.next(&id, Duration::from_secs(120)).and_then(|first| self.parts(&id, first, Duration::from_secs(120)));
        self.answered(&id);
        fetched
    }

    /// Ask the assistant; each event is handed to `heard` as it comes, until `done` or `failed`, which is given back.
    pub fn ask(&mut self, library: &str, paper: Option<&str>, text: &str, heard: &mut dyn FnMut(&Value)) -> Result<Value, String> {
        let id = self.send(json!({"do": "ask", "library": library, "paper": paper, "conversation": null, "text": text}))?;
        let ended = self.events(&id, heard);
        self.answered(&id);
        ended
    }

    /// A question with passages quoted from a PDF (`quotes`, each `{text, page, …}`) and pictures (`(mimeType, bytes)`),
    /// as 引用给助手 and 框一块问 send it: the pictures one after another in the frame's body.
    pub fn ask_with(&mut self, library: &str, paper: Option<&str>, text: &str, quotes: Value, pictures: &[(&str, Vec<u8>)], heard: &mut dyn FnMut(&Value)) -> Result<Value, String> {
        let listed: Vec<Value> = pictures.iter().map(|(mime_type, bytes)| json!({"mimeType": mime_type, "size": bytes.len()})).collect();
        let body: Vec<u8> = pictures.iter().flat_map(|(_, bytes)| bytes.iter().copied()).collect();
        let id = self.send_with(json!({"do": "ask", "library": library, "paper": paper, "conversation": null, "text": text, "quotes": quotes, "pictures": listed}), body)?;
        let ended = self.events(&id, heard);
        self.answered(&id);
        ended
    }

    /// The events of the `ask` `id` handed to `heard`, until `done` or `failed`, which is given back.
    pub fn events(&mut self, id: &str, heard: &mut dyn FnMut(&Value)) -> Result<Value, String> {
        loop {
            let frame = self.next(id, Duration::from_secs(300))?;
            if let Some(error) = frame.head["error"].as_str() { return Err(error.to_string()) }
            let event = &frame.head["event"];
            heard(event);
            if event["kind"] == "done" || event["kind"] == "failed" { return Ok(event.clone()) }
        }
    }

    /// 添加文献: the paper `text` names added to `library`; the row the computer answers (`outcome`, `paperId`, `pdf`, …).
    pub fn add(&mut self, library: &str, text: &str) -> Result<Value, String> {
        let id = self.send(json!({"do": "add", "library": library, "text": text}))?;
        let answer = self.answer(&id, Duration::from_secs(300))?;
        ok_of(answer).map(|(value, _)| value)
    }

    /// 待发箱's file: `bytes` sent to `library` as `name`, in parts (`put`), each after the last was answered, from where
    /// the computer says it has come (a part of size 0 asks first). `upload` names it, the same on every attempt. The
    /// row of the last part, as `add` answers.
    pub fn put(&mut self, library: &str, upload: &str, name: &str, bytes: &[u8]) -> Result<Value, String> {
        let sha256 = wisp_core::update::sha256(bytes);
        let total = bytes.len() as u64;
        let part = |from: u64, size: u64, this: &mut Self| -> Result<Value, String> {
            let head = json!({"do": "put", "upload": upload, "library": library, "name": name, "part": {"from": from, "size": size, "total": total, "sha256": sha256, "last": from + size == total}});
            let (id, _) = this.seal(head.clone());
            let mut frame = Frame::new(head);
            frame.head["v"] = json!(remote::V);
            frame.head["id"] = json!(id);
            frame.body = bytes[from as usize..(from + size) as usize].to_vec();
            let sealed = this.keys.seal_frame(Side::Desk, &frame);
            this.pending.push((id.clone(), sealed.clone()));
            this.post(&sealed)?;
            ok_of(this.answer(&id, Duration::from_secs(300))?).map(|(value, _)| value)
        };
        let mut said = part(0, 0, self)?;
        while let Some(have) = said["have"].as_u64() {
            let size = (total - have).min(remote::PART_MOST as u64);
            said = part(have, size, self)?;
        }
        Ok(said)
    }

    /// 生成播客: the podcast of `paper` made on the computer; each event handed to `heard`, until `done` or `failed`.
    pub fn podcast(&mut self, library: &str, paper: &str, heard: &mut dyn FnMut(&Value)) -> Result<Value, String> {
        let id = self.send(json!({"do": "podcast", "library": library, "paper": paper}))?;
        let ended = self.events(&id, heard);
        self.answered(&id);
        ended
    }

    /// End the pairing from the phone: the computer is told, and deletes the room once it read it.
    pub fn unpair(&mut self) -> Result<(), String> {
        let sealed = self.keys.seal_frame(Side::Desk, &Frame::new(json!({"v": remote::V, "note": {"kind": "unpaired"}})));
        self.post(&sealed)
    }
}

/// An answer's `ok` and body, or its error as a sentence with its code.
fn ok_of(frame: Frame) -> Result<(Value, Vec<u8>), String> {
    if let Some(error) = frame.head["error"].as_str() { return Err(format!("{error}（{}）", frame.head["code"].as_str().unwrap_or_default())) }
    Ok((frame.head["ok"].clone(), frame.body))
}

// ---- an `ask` played without a model

/// Answer `ask` as `remote_desk --mock-ask` does, without a model: a fixed answer in several `text` events, one tool
/// running and then done, two citations into a paper of the library asked about, then `done`. `stop` ends it early,
/// as a `stop` from the phone does. For the iOS app's tests and the end-to-end test here.
pub fn play_mock(root: &Path, ask: &Ask, reply: &Reply, stop: &AtomicBool) {
    let pause = Duration::from_millis(150);
    let (library, sources, quote) = mock_sources(root, &ask.library);
    let cited = match sources.first() {
        Some(source) => {
            let quote = if quote.is_empty() { String::new() } else { format!(" \"{quote}\"") };
            format!("第一处出处在这一页 [{0} p.1{quote}]，第二处在下一页 [{0} p.2]。", source.label)
        }
        None => "这个文献库里还没有文献，所以没有出处可以引用。".to_string(),
    };
    // What came with the question besides its words, said back, so a phone's 引用给助手 and 框一块问 can be seen to arrive.
    let mut given = String::new();
    for quote in &ask.quotes {
        let pages = if quote.last > quote.page { format!("{}–{}", quote.page, quote.last) } else { quote.page.to_string() };
        given.push_str(&format!("\n\n> 引用的原文（第 {pages} 页）：{}", quote.text.replace('\n', " ")));
    }
    for (at, picture) in ask.pictures.iter().enumerate() {
        let size = picture_size(&picture.bytes).map(|(w, h)| format!("，{w}×{h}")).unwrap_or_default();
        given.push_str(&format!("\n\n收到第 {} 张图：{}，{} KB{size}。", at + 1, picture.mime_type, picture.bytes.len().div_ceil(1024)));
    }
    let text = format!("这是 remote_desk --mock-ask 的演示回答，不是模型写的。问的是：「{}」{given}\n\n{cited}\n\n| 项目 | 内容 |\n|---|---|\n| 工具 | search_fulltext |\n| 公式 | $E = mc^2$ |\n\n回答到这里结束。", ask.text);
    reply.event(json!({"kind": "started", "conversation": "", "model": "mock"}));
    reply.event(json!({"kind": "tool", "call": "mock-1", "name": "search_fulltext", "title": "检索全文", "state": "running"}));
    std::thread::sleep(pause * 2);
    reply.event(json!({"kind": "tool", "call": "mock-1", "name": "search_fulltext", "title": "检索全文", "state": "done"}));
    let no_attachment = |_: &str, _: &str, _: usize| None;
    let mut showing = remote::Showing::default();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut stopped = false;
    for chunk in chars.chunks(chars.len().div_ceil(8).max(1)) {
        if stop.load(Ordering::SeqCst) || reply.stopped() {
            stopped = true;
            break;
        }
        let end = chunk.last().map_or(0, |(at, c)| at + c.len_utf8());
        let add = showing.more(&text[..end], &sources, &library, &no_attachment);
        if !add.is_empty() { reply.event(json!({"kind": "text", "add": add})); }
        std::thread::sleep(pause);
    }
    let shown = remote::shown(&text, &sources, &library, &no_attachment);
    reply.event(json!({"kind": "done", "conversation": "", "stopped": stopped, "shown": shown}));
}

/// Make a podcast as `remote_desk --mock-ask` does, without a model or a speech service: four turns of a fixed script, a
/// progress event a turn, each turn a second of a tone in its host's pitch, kept with the paper as the window keeps one
/// (`podcast::file_name`, a WAV and its script), then `done`. For the phone apps' tries and the end-to-end test here.
pub fn play_mock_podcast(root: &Path, library: &str, paper: &str, reply: &Reply, pause: Duration) {
    use wisp_core::podcast;
    let made = (|| -> Result<(String, String, f32), String> {
        let info = wisp_core::tools::find_library(root, library)?;
        let mut store = Store::open(&info.dir).map_err(|e| format!("{e:#}"))?;
        let found = store.get_paper(paper).map_err(|_| "这个文献库里没有这篇文献：它可能已经被移除了。".to_string())?;
        reply.event(json!({"kind": "started"}));
        let lines = ["这是 remote_desk 的演示播客，不是模型写的。", "每一段只是一秒钟的声音。", "做好后它和真的播客一样存为附件。", "手机上可以听，也能看稿子。"];
        let mut events = lines.iter().enumerate().map(|(at, line)| wisp_core::ai::ChatEvent::Text(format!("{}：{line}\n", if at % 2 == 0 { "女" } else { "男" }))).collect::<Vec<_>>().into_iter();
        let tone = |voice: &str, _: &str, take: &mut dyn FnMut(&[u8])| {
            let pitch = if voice == "stella" { 440.0 } else { 220.0 };
            let samples = wisp_core::speech::SAMPLE_RATE as usize;
            let pcm: Vec<u8> = (0..samples).flat_map(|n| (((n as f32 * pitch * std::f32::consts::TAU / samples as f32).sin() * 6000.0) as i16).to_le_bytes()).collect();
            take(&pcm);
            Ok(())
        };
        let made = podcast::make(|| events.next(), tone, |progress| {
            std::thread::sleep(pause);
            reply.event(json!({"kind": "progress", "turns": progress.turns, "seconds": progress.seconds}));
        })?;
        let name = podcast::file_name(&found.title, false);
        let temp = std::env::temp_dir().join(format!("wisp-mock-podcast-{}", remote::new_id()));
        let (audio, text) = (temp.join(format!("{name}.wav")), temp.join(format!("{name}.md")));
        std::fs::create_dir_all(&temp).and_then(|_| std::fs::write(&audio, podcast::wav(&made.pcm))).and_then(|_| std::fs::write(&text, podcast::transcript(&found.title, &made.turns, false))).map_err(|e| e.to_string())?;
        let sound = store.import_file(paper, &audio, "other").map_err(|e| format!("{e:#}"));
        let script = store.import_file(paper, &text, "other").map_err(|e| format!("{e:#}"));
        let _ = std::fs::remove_dir_all(&temp);
        Ok((sound?.id, script?.id, wisp_core::speech::seconds(made.pcm.len() / 2)))
    })();
    match made {
        Ok((sound, script, seconds)) => reply.event(json!({"kind": "done", "sound": sound, "script": script, "seconds": seconds})),
        Err(why) => reply.event(json!({"kind": "failed", "message": why})),
    };
}

/// A PNG's or a JPEG's width and height, read from its header.
fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 24 {
        return Some((u32::from_be_bytes(bytes[16..20].try_into().ok()?), u32::from_be_bytes(bytes[20..24].try_into().ok()?)));
    }
    if !bytes.starts_with(&[0xFF, 0xD8]) { return None }
    let mut at = 2;
    while at + 9 < bytes.len() {
        if bytes[at] != 0xFF { return None }
        let marker = bytes[at + 1];
        let length = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
        // A start of frame: its height, then its width.
        if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            return Some((u16::from_be_bytes([bytes[at + 7], bytes[at + 8]]) as u32, u16::from_be_bytes([bytes[at + 5], bytes[at + 6]]) as u32));
        }
        at += 2 + length;
    }
    None
}

/// The library asked about (its id), the first paper of it as `P1`, and a few words of its first page to quote.
fn mock_sources(root: &Path, library: &str) -> (String, Vec<wisp_core::ai::Source>, String) {
    let Ok(info) = wisp_core::tools::find_library(root, library) else { return (library.to_string(), vec![], String::new()) };
    let Some(store) = Store::open(&info.dir).ok() else { return (info.id, vec![], String::new()) };
    let papers = store.list_papers().unwrap_or_default();
    // A paper with a text to quote from, else the first.
    let with_text = papers.iter().find_map(|paper| {
        let files = store.paper_files(&paper.id).ok()?;
        let pages = files.iter().filter(|f| f.kind == "fulltext").find_map(|f| store.fulltext_pages(&f.id).ok().flatten().and_then(Result::ok))?;
        let words: Vec<&str> = pages.first()?.split_whitespace().take(8).collect();
        (words.len() >= 4).then(|| (paper.clone(), words.join(" ").replace(['"', '“', '”', '[', ']'], "")))
    });
    let (paper, quote) = match with_text {
        Some(found) => found,
        None => match papers.into_iter().next() {
            Some(paper) => (paper, String::new()),
            None => return (info.id, vec![], String::new()),
        },
    };
    (info.id, vec![wisp_core::ai::Source { label: "P1".into(), paper_id: paper.id, title: paper.title, ..Default::default() }], quote)
}
