//! 手机, the computer's side of the wire (`docs/dev/mobile.md`): each paired phone kept in step with its room on the
//! relay, and the phone's side of the same wire, which the tests and the `remote_phone` example speak.
//!
//! The window holds one `Desk` and hands it the phones of `Settings::phones` (`Desk::pair`). Each pairing has a thread
//! that waits at the relay for what the phone sends (`GET … wait=25`), opens it, and hands `hello`, `call` and `file`
//! to the engine (`wisp_core::remote::answer`) on a worker of their own; and a thread that seals what goes back and
//! posts it, in order. Both wait a while when the relay is not there (`Backoff`), and open the room anew when the relay
//! forgot it. What is the window's comes over the channel `Desk::start` gives (`Heard`): a phone that said hello, a
//! question for the assistant with the `Reply` its events go back through, a `stop`, a pairing ended.
//!
//! Dropped, a `Desk` stops every pairing: nothing more is answered or sent. A thread waiting at the relay ends when
//! its wait does, within `relay::WAIT_MOST` seconds, without doing anything more.

use crate::mcp_serve::Around;
use crate::relay::{Backoff, Client, Trouble};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};
use wisp_core::relay::{self, Side};
use wisp_core::remote::{self, Ask, Device, Frame, Keys, Link, Phone, Request, Seen};
use wisp_core::store::Store;

/// How long one fetch waits at the relay for what the phone sends, in seconds.
pub const WAIT: u64 = relay::WAIT_MOST;
/// How many of a phone's requests are answered at once; one more is answered `busy`.
pub const WORKERS_MOST: usize = 4;
/// How many bytes wait to be posted before a worker making more waits: a file is read no faster than it goes out.
const OUTBOX_MOST: usize = 2 << 20;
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
}

/// Every pairing of this computer, while it runs.
pub struct Desk {
    shared: Arc<Shared>,
    pairings: Mutex<HashMap<String, Arc<Pairing>>>,
}

impl Desk {
    /// A desk with no pairing yet, and where it tells the window what is the window's.
    pub fn start(config: Config) -> (Desk, async_channel::Receiver<Heard>) {
        let (heard, hear) = async_channel::unbounded();
        let shared = Arc::new(Shared { root: RwLock::new(config.root), name: config.name, app: config.app, around: config.around, heard });
        (Desk { shared, pairings: Mutex::default() }, hear)
    }

    fn pairings(&self) -> MutexGuard<'_, HashMap<String, Arc<Pairing>>> {
        self.pairings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Answer the phone `phone` from now on, one already paired or a new pairing waiting for its first hello. One
    /// running already goes on as it was.
    pub fn pair(&self, phone: &Phone) -> Result<(), String> {
        let mut pairings = self.pairings();
        pairings.retain(|_, pairing| !pairing.stopped.load(Ordering::SeqCst));
        if pairings.contains_key(&phone.secret) { return Ok(()) }
        let keys = phone.keys().ok_or("这次配对的密钥读不出来。")?;
        let relay = if phone.relay.is_empty() { remote::RELAY } else { &phone.relay };
        let client = Client::new(relay, &keys.room, &keys.token)?;
        let pairing = Arc::new(Pairing { secret: phone.secret.clone(), keys, client, phone: phone.clone(), device: Mutex::new(phone.device.clone()), outbox: Outbox::default(), stopped: AtomicBool::new(false), stopped_fetching: AtomicBool::new(false), working: AtomicUsize::new(0), seen: Mutex::new(None), shared: self.shared.clone() });
        let (poller, poster) = (pairing.clone(), pairing.clone());
        std::thread::Builder::new().name("wisp-remote-fetch".into()).spawn(move || poller.fetching()).map_err(|e| e.to_string())?;
        std::thread::Builder::new().name("wisp-remote-post".into()).spawn(move || poster.posting()).map_err(|e| e.to_string())?;
        pairings.insert(phone.secret.clone(), pairing);
        Ok(())
    }

    /// End the pairing `secret` from this side: the phone is told (`remote::unpaired`) and it deletes the room when it
    /// reads it; nothing more is answered here.
    pub fn unpair(&self, secret: &str) {
        if let Some(pairing) = self.pairings().remove(secret) { pairing.end(Some(remote::unpaired())) }
    }

    /// Stop answering the pairing `secret`, telling the phone nothing (the switch of 手机连接 turned off).
    pub fn leave(&self, secret: &str) {
        if let Some(pairing) = self.pairings().remove(secret) { pairing.end(None) }
    }

    /// The pairings answered now, by their secrets.
    pub fn paired(&self) -> Vec<String> {
        self.pairings().iter().filter(|(_, pairing)| !pairing.stopped.load(Ordering::SeqCst)).map(|(secret, _)| secret.clone()).collect()
    }

    /// Answer out of another data folder from the next request on.
    pub fn set_root(&self, root: &Path) {
        *self.shared.root.write().unwrap_or_else(PoisonError::into_inner) = root.to_path_buf();
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        for (_, pairing) in self.pairings().drain() { pairing.end(None) }
    }
}

/// Where the events of one `ask` go back to the phone.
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

    /// Send one event (`{"kind": "text", "add": …}`, …) to the phone; it is posted in order, after those before it.
    /// `false` once the pairing stopped. It never waits.
    pub fn event(&self, event: Value) -> bool {
        self.pairing.outbox.push(remote::event(&self.re, event), false, &self.pairing.stopped)
    }

    /// Answer the `ask` with an error instead of events (`remote::BUSY` for a conversation that is answering, …).
    pub fn error(&self, code: &str, sentence: &str) -> bool {
        self.pairing.outbox.push(remote::error(&self.re, code, sentence), false, &self.pairing.stopped)
    }

    /// Whether the pairing stopped: nothing sent from now on reaches the phone.
    pub fn stopped(&self) -> bool {
        self.pairing.stopped.load(Ordering::SeqCst)
    }
}

/// The frames waiting to be posted, in order.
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

/// One pairing at work.
struct Pairing {
    secret: String,
    keys: Keys,
    client: Client,
    phone: Phone,
    /// The phone's id once it said hello.
    device: Mutex<String>,
    outbox: Outbox,
    stopped: AtomicBool,
    /// Ended from here: nothing more is fetched, and the last frame goes out before the posting stops.
    stopped_fetching: AtomicBool,
    /// The requests being answered now.
    working: AtomicUsize,
    /// When the window was last told the phone asked something.
    seen: Mutex<Option<Instant>>,
    shared: Arc<Shared>,
}

impl Pairing {
    fn tell(&self, heard: Heard) -> bool {
        self.shared.heard.try_send(heard).is_ok()
    }

    /// Stop; with a last frame, posted before the poster ends.
    fn end(&self, last: Option<Frame>) {
        match last {
            Some(frame) => {
                self.outbox.push(frame, false, &self.stopped);
                self.outbox.lock().closing = true;
                // The fetching ends now; the posting once the frame is out (or after a while, when it cannot be).
                self.stopped_fetching.store(true, Ordering::SeqCst);
            }
            None => self.stopped.store(true, Ordering::SeqCst),
        }
        self.outbox.changed.notify_all();
    }

    /// Wait for what the phone sends, and answer it, until the pairing stops.
    fn fetching(self: Arc<Self>) {
        let mut after = 0;
        let mut backoff = Backoff::default();
        let mut seen = Seen::default();
        let mut opened = self.client.open().is_ok();
        while !self.stopped.load(Ordering::SeqCst) && !self.stopped_fetching.load(Ordering::SeqCst) {
            if self.device().is_empty() && self.phone.expired() {
                let _ = self.client.delete();
                self.end(None);
                self.tell(Heard::Expired { secret: self.secret.clone() });
                return;
            }
            if !opened {
                match self.client.open() {
                    Ok(()) => (opened, after) = (true, 0),
                    Err(Trouble::Later(wait)) => self.outbox.nap(wait, &self.stopped),
                    Err(_) => self.outbox.nap(backoff.wait(), &self.stopped),
                }
                continue;
            }
            match self.client.fetch(Side::Desk, after, WAIT) {
                Ok(frames) => {
                    backoff.reset();
                    for (seq, sealed) in frames {
                        after = after.max(seq);
                        if self.stopped.load(Ordering::SeqCst) { return }
                        self.heard(&sealed, &mut seen);
                    }
                }
                Err(Trouble::Gone) => opened = false,
                Err(Trouble::Later(wait)) => self.outbox.nap(wait, &self.stopped),
                Err(Trouble::Away(_) | Trouble::Refused(_)) => self.outbox.nap(backoff.wait(), &self.stopped),
            }
        }
    }

    fn device(&self) -> String {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// One frame from the phone.
    fn heard(self: &Arc<Self>, sealed: &[u8], seen: &mut Seen) {
        // A frame that does not open was not sealed by the phone: dropped, never answered.
        let Some(frame) = self.keys.open_frame(Side::Desk, sealed) else { return };
        if frame.head["note"]["kind"] == "unpaired" {
            let _ = self.client.delete();
            self.end(None);
            self.tell(Heard::Unpaired { secret: self.secret.clone() });
            return;
        }
        let request = match remote::request(&frame.head) {
            Ok(request) => request,
            Err(answer) => {
                if let Some(answer) = answer { self.outbox.push(answer, false, &self.stopped); }
                return;
            }
        };
        if !seen.first(request.id()) { return }
        {
            let mut told = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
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
                if !self.tell(Heard::Ask { secret: self.secret.clone(), ask: ask.clone(), reply }) { self.answer_here(Request::Ask(ask)) }
            }
            Request::Stop { id, ask } => {
                self.outbox.push(remote::ok(&id, json!({})), false, &self.stopped);
                self.tell(Heard::Stop { secret: self.secret.clone(), ask });
            }
            request => {
                if self.working.fetch_add(1, Ordering::SeqCst) >= WORKERS_MOST {
                    self.working.fetch_sub(1, Ordering::SeqCst);
                    self.outbox.push(remote::error(request.id(), remote::BUSY, "电脑正忙着回答手机之前的请求，请稍后再试。"), false, &self.stopped);
                    return;
                }
                let pairing = self.clone();
                let started = std::thread::Builder::new().name("wisp-remote-answer".into()).spawn(move || {
                    pairing.answer_here(request);
                    pairing.working.fetch_sub(1, Ordering::SeqCst);
                });
                if started.is_err() { self.working.fetch_sub(1, Ordering::SeqCst); }
            }
        }
    }

    /// A request answered by the engine, its frames posted as they are made.
    fn answer_here(&self, request: Request) {
        let root = self.shared.root.read().unwrap_or_else(PoisonError::into_inner).clone();
        let device = self.device();
        let desk = remote::Desk { root: &root, name: &self.shared.name, app: &self.shared.app, device: &device, fetch: &crate::get_text, download: &crate::download, reach: crate::reach() };
        let mut said = None;
        (self.shared.around)(&mut || said = remote::answer(&request, &desk, &mut |frame| self.outbox.push(frame, true, &self.stopped)));
        let Some(phone) = said else { return };
        let first = {
            let mut kept = self.device.lock().unwrap_or_else(PoisonError::into_inner);
            let first = kept.is_empty();
            if first { *kept = phone.id.clone() }
            first
        };
        self.tell(Heard::Hello { secret: self.secret.clone(), device: phone, first });
    }

    /// Post what waits, in order, until the pairing stops or closed and all was posted.
    fn posting(self: Arc<Self>) {
        let mut backoff = Backoff::default();
        // A pairing ended from here gives its last frame this long to go out.
        let mut closing_since: Option<Instant> = None;
        while let Some(frame) = self.outbox.pop(&self.stopped) {
            let sealed = self.keys.seal_frame(Side::Phone, &frame);
            loop {
                if self.stopped.load(Ordering::SeqCst) { return }
                if self.outbox.lock().closing && closing_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(30) { return self.stopped.store(true, Ordering::SeqCst) }
                match self.client.post(Side::Phone, &sealed) {
                    Ok(_) => {
                        backoff.reset();
                        break;
                    }
                    Err(Trouble::Gone) => {
                        if self.client.open().is_err() { self.outbox.nap(backoff.wait(), &self.stopped) }
                    }
                    Err(Trouble::Later(wait)) => self.outbox.nap(wait, &self.stopped),
                    Err(Trouble::Away(_)) => self.outbox.nap(backoff.wait(), &self.stopped),
                    // Refused for good (a frame too long): the phone hears nothing of it and asks again in time.
                    Err(Trouble::Refused(_)) => break,
                }
            }
        }
        self.stopped.store(true, Ordering::SeqCst);
    }
}

// ---- the phone's side

/// The phone's end of a pairing, as the tests and `remote_phone` speak it: a request sealed and posted, what comes back
/// fetched and opened, a part of a file or of an answer put together.
pub struct PhoneSide {
    keys: Keys,
    client: Client,
    after: u64,
    /// What came for requests not asked about yet.
    waiting: VecDeque<Frame>,
    /// Frames that did not open.
    pub dropped: usize,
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
        let client = Client::new(&link.relay, &keys.room, &keys.token)?;
        Ok(PhoneSide { keys, client, after: 0, waiting: VecDeque::new(), dropped: 0 })
    }

    /// Open the room (or check the token is its).
    pub fn open(&mut self) -> Result<(), Trouble> {
        self.client.open()
    }

    /// How many seconds ago the computer was last seen at the relay (0 while it waits there); `None` never.
    pub fn desk_seen(&self) -> Result<Option<u64>, Trouble> {
        self.client.seen().map(|(desk, _)| desk)
    }

    /// `head` sealed as a request, with `v` and a new `id`: the id and the sealed bytes, to post (`post`).
    pub fn seal(&self, mut head: Value) -> (String, Vec<u8>) {
        let id = remote::new_id();
        head["v"] = json!(remote::V);
        head["id"] = json!(id);
        (id, self.keys.seal_frame(Side::Desk, &Frame::new(head)))
    }

    /// Post a sealed frame to the desk; a room the relay forgot is opened again first.
    pub fn post(&mut self, sealed: &[u8]) -> Result<(), String> {
        for _ in 0..5 {
            match self.client.post(Side::Desk, sealed) {
                Ok(_) => return Ok(()),
                Err(Trouble::Gone) => {
                    let _ = self.client.open();
                    self.after = 0;
                }
                Err(Trouble::Later(wait)) => std::thread::sleep(wait),
                Err(Trouble::Away(_)) => std::thread::sleep(Duration::from_millis(500)),
                Err(trouble) => return Err(trouble.to_string()),
            }
        }
        Err("发不出去：中转服务器一直不接。".into())
    }

    /// Send `head` as a request; its id.
    pub fn send(&mut self, head: Value) -> Result<String, String> {
        let (id, sealed) = self.seal(head);
        self.post(&sealed)?;
        Ok(id)
    }

    /// Fetch once, waiting up to `wait` seconds; what came is kept for `next`.
    fn fetch(&mut self, wait: u64) -> Result<(), String> {
        match self.client.fetch(Side::Phone, self.after, wait) {
            Ok(frames) => {
                for (seq, sealed) in frames {
                    if seq <= self.after { continue }
                    self.after = seq;
                    match self.keys.open_frame(Side::Phone, &sealed) {
                        Some(frame) => self.waiting.push_back(frame),
                        None => self.dropped += 1,
                    }
                }
                Ok(())
            }
            Err(Trouble::Gone) => {
                self.after = 0;
                self.client.open().map_err(|trouble| trouble.to_string())
            }
            Err(Trouble::Later(wait)) => {
                std::thread::sleep(wait);
                Ok(())
            }
            Err(Trouble::Away(_)) => {
                std::thread::sleep(Duration::from_millis(500));
                Ok(())
            }
            Err(trouble) => Err(trouble.to_string()),
        }
    }

    /// The next frame answering `id` (or, with `id` empty, the next frame at all), waiting until `within` passed.
    pub fn next(&mut self, id: &str, within: Duration) -> Result<Frame, String> {
        let until = Instant::now() + within;
        loop {
            if let Some(at) = self.waiting.iter().position(|frame| id.is_empty() || frame.head["re"] == id) {
                return Ok(self.waiting.remove(at).unwrap_or_else(|| Frame::new(json!({}))));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() { return Err("电脑没有回答。".into()) }
            self.fetch(left.as_secs().clamp(1, WAIT))?;
        }
    }

    /// The answer to `id` whole: its frame, or the frame its parts make.
    pub fn answer(&mut self, id: &str, within: Duration) -> Result<Frame, String> {
        let first = self.next(id, within)?;
        if first.head.get("part").is_none() { return Ok(first) }
        let fetched = self.parts(id, first, within)?;
        Frame::from_bytes(&fetched.bytes).ok_or_else(|| "电脑的回答读不出来。".into())
    }

    /// The parts of `id` from `first` on, put together and checked against their hash.
    fn parts(&mut self, id: &str, first: Frame, within: Duration) -> Result<Fetched, String> {
        let mut part = first;
        let mut bytes = vec![];
        loop {
            if let Some(error) = part.head["error"].as_str() { return Err(error.to_string()) }
            let about = &part.head["part"];
            bytes.extend_from_slice(&part.body);
            if about["last"] == true {
                let (total, sha256) = (about["total"].as_u64().unwrap_or(0), about["sha256"].as_str().unwrap_or_default().to_string());
                return Ok(Fetched { bytes, total, sha256 });
            }
            part = self.next(id, within)?;
        }
    }

    /// `hello`: what the computer says of itself.
    pub fn hello(&mut self, device: &Device) -> Result<Value, String> {
        let id = self.send(json!({"do": "hello", "device": device}))?;
        ok_of(self.answer(&id, Duration::from_secs(60))?).map(|(ok, _)| ok)
    }

    /// A tool's result, and the picture it carried.
    pub fn call(&mut self, tool: &str, args: Value) -> Result<(Value, Vec<u8>), String> {
        let id = self.send(json!({"do": "call", "tool": tool, "args": args}))?;
        ok_of(self.answer(&id, Duration::from_secs(120))?)
    }

    /// A file of a paper from byte `from`, its hash that of the whole file.
    pub fn file(&mut self, library: &str, paper: &str, file: &str, from: u64) -> Result<Fetched, String> {
        let id = self.send(json!({"do": "file", "library": library, "paper": paper, "file": file, "from": from}))?;
        let first = self.next(&id, Duration::from_secs(120))?;
        self.parts(&id, first, Duration::from_secs(120))
    }

    /// Ask the assistant; each event is handed to `heard` as it comes, until `done` or `failed`, which is given back.
    pub fn ask(&mut self, library: &str, paper: Option<&str>, text: &str, heard: &mut dyn FnMut(&Value)) -> Result<Value, String> {
        let id = self.send(json!({"do": "ask", "library": library, "paper": paper, "conversation": null, "text": text}))?;
        loop {
            let frame = self.next(&id, Duration::from_secs(300))?;
            if let Some(error) = frame.head["error"].as_str() { return Err(error.to_string()) }
            let event = &frame.head["event"];
            heard(event);
            if event["kind"] == "done" || event["kind"] == "failed" { return Ok(event.clone()) }
        }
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
    let text = format!("这是 remote_desk --mock-ask 的演示回答，不是模型写的。问的是：「{}」\n\n{cited}\n\n| 项目 | 内容 |\n|---|---|\n| 工具 | search_fulltext |\n| 公式 | $E = mc^2$ |\n\n回答到这里结束。", ask.text);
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
