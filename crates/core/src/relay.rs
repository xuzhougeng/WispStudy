//! `wisp relay`: a mailbox between a phone and a computer that cannot reach each other (`docs/dev/mobile.md`). Both
//! sides make requests outward to it; it carries frames sealed with a key it never sees (`remote`), keeps them in memory
//! until they are fetched, and nothing on disk. This is its engine: a request in, a response out, no socket, as
//! `serve::Server` is. The listener is `wisp_net::relay`.
//!
//! - `PUT /v1/rooms/<room>`: the room is opened if there is none, keeping the SHA-256 of the bearer token; with one, the
//!   token is checked.
//! - `POST /v1/rooms/<room>/<side>`: one sealed frame for `<side>` (`desk` or `phone`), at most `FRAME_MOST`.
//! - `GET /v1/rooms/<room>/<side>?after=<n>&wait=<secs>`: the frames for `<side>` up to `n` are forgotten (received),
//!   `<side>` is marked as seen, and the frames after `n` are answered, waiting up to `wait` (at most `WAIT_MOST`) for one.
//! - `GET /v1/rooms/<room>/<side>/socket?after=<n>`: a WebSocket for the side that waits, instead of `GET`s: the frames
//!   after `n` pushed down it as they come, acknowledged by the client's `{"after": n}` (`Relay::socket`).
//! - `GET /v1/rooms/<room>`: how long ago each side was seen. `DELETE /v1/rooms/<room>`: the room is gone.
//!
//! A room unknown here is a 404 to all but `PUT`: the relay was restarted, or the pairing ended. A side that still holds
//! the secret opens it again and goes on from `after=0`. A side's sequence numbers start above any a run of the relay
//! before this one gave (`first_seq`), so an `after` held from before a restart never acknowledges a frame of the room
//! opened anew.

use crate::serve::Response;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The version of the relay's wire, in a `Wisp-Relay` header on every request; another is refused (426).
pub const VERSION: u32 = 1;
pub const VERSION_HEADER: &str = "Wisp-Relay";
/// The key of a relay set up with one (`Relay::keyed`), in this header of the `PUT` that opens a room. Only the
/// computer holds it; a phone never does.
pub const KEY_HEADER: &str = "Wisp-Relay-Key";
/// The `code` of the 401 a room not opened for want of the key is answered with: a phone that gets it waits for the
/// computer to open the room, and does not take its pairing as ended.
pub const KEY_CODE: &str = "key";
/// The variable `wisp relay` reads its key from, so the key is not in the list of processes.
pub const KEY_VARIABLE: &str = "WISP_RELAY_KEY";
/// The most one frame carries: a part of a file (`remote::PART_MOST`) with its head, sealed.
pub const FRAME_MOST: usize = 512 << 10;
/// The most that may wait for one side of a room; a frame past it is answered 429 with when to try again.
pub const QUEUE_MOST: usize = 32 << 20;
/// The most one `GET` answers, but always at least one frame.
pub const ANSWER_MOST: usize = 1 << 20;
/// The longest a `GET` waits for a frame, in seconds: under the minute a proxy in front waits for an answer.
pub const WAIT_MOST: u64 = 25;
/// A room nobody asked about for this long is dropped.
pub const IDLE: Duration = Duration::from_secs(30 * 24 * 3600);
/// A frame not fetched for this long is dropped: whoever sent it gave up on its answer long ago.
pub const FRAME_KEPT: Duration = Duration::from_secs(24 * 3600);
/// The most rooms at once; a new one past it is answered 503.
pub const ROOMS_MOST: usize = 20_000;
/// The most rooms one address opens in an hour; one more is answered 429. A pairing opens one, and opens it again
/// only after the relay was restarted.
pub const OPENED_AN_HOUR: usize = 10;
/// The most `GET`s waiting at once, over all rooms; one more is answered 503 with when to try again.
pub const WAITING_MOST: usize = 2_000;
/// The most bytes one room carries in a day; past it, 429 until the day is over.
pub const DAY_MOST: u64 = 2 << 30;
/// The most bytes waiting in all rooms together; past it, 503 with when to try again.
pub const HELD_MOST: usize = 2 << 30;
/// What a refusal for lack of room says to wait, in seconds.
pub const RETRY_SECS: u64 = 5;
/// The most connections the listener holds at once: those waiting, and a few more being answered.
pub const CONNECTIONS_MOST: usize = WAITING_MOST + 256;
/// How many bits of a sequence number count the frames of one room's side; the bits above are the second its room
/// was opened (`first_seq`).
const SEQ_BITS: u32 = 20;
/// How often rooms and frames are looked over for what has outlived its time.
const SWEEP: Duration = Duration::from_secs(60);

/// A request as the listener hands it over, its body read only once `Relay::admit` let it.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    /// The bearer token; never written anywhere.
    pub token: String,
    /// What `Wisp-Relay` said, if it was given.
    pub version: Option<String>,
    /// What `Wisp-Relay-Key` said, if it was given; never written anywhere.
    pub key: Option<String>,
    /// Who asked: the address a room opened is counted against (`OPENED_AN_HOUR`).
    pub address: String,
    /// Whether it asks for a WebSocket (`Upgrade: websocket`), and its `Sec-WebSocket-Key`.
    pub upgrade: bool,
    pub socket_key: String,
    pub body: Vec<u8>,
}

/// One of the two ends of a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Desk,
    Phone,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::Desk => "desk",
            Side::Phone => "phone",
        }
    }

    pub fn other(self) -> Side {
        match self {
            Side::Desk => Side::Phone,
            Side::Phone => Side::Desk,
        }
    }

    fn of(name: &str) -> Option<Side> {
        match name {
            "desk" => Some(Side::Desk),
            "phone" => Some(Side::Phone),
            _ => None,
        }
    }

    fn at(self) -> usize {
        self as usize
    }
}

/// What a request's path names.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    /// `/`: the relay says what it is.
    Root,
    Room(String),
    Side(String, Side),
    /// `/v1/rooms/<room>/<side>/socket`.
    Socket(String, Side),
}

fn asked(path: &str) -> Option<Asked> {
    if path == "/" || path.is_empty() { return Some(Asked::Root) }
    let rest = path.strip_prefix("/v1/rooms/")?;
    let (room, side) = rest.split_once('/').map_or((rest, None), |(room, side)| (room, Some(side)));
    if room.len() != 32 || !room.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return None }
    match side.map(|side| side.split_once('/').map_or((side, None), |(side, rest)| (side, Some(rest)))) {
        None => Some(Asked::Room(room.to_string())),
        Some((side, None)) => Side::of(side).map(|side| Asked::Side(room.to_string(), side)),
        Some((side, Some("socket"))) => Side::of(side).map(|side| Asked::Socket(room.to_string(), side)),
        Some(_) => None,
    }
}

/// A path as the log has it: the room cut to its first 6 digits, enough to tell rooms apart in a day's log and too
/// few to ask about one.
pub fn logged_path(path: &str) -> String {
    match path.strip_prefix("/v1/rooms/") {
        Some(rest) => {
            let (room, side) = rest.split_once('/').map_or((rest, ""), |(room, side)| (room, side));
            let room: String = room.chars().take(6).collect();
            if side.is_empty() { format!("/v1/rooms/{room}…") } else { format!("/v1/rooms/{room}…/{side}") }
        }
        None => path.chars().take(64).collect(),
    }
}

fn hashed(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// Whether two hashes are the same, taking as long whichever byte differs.
fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |differ, (x, y)| differ | (x ^ y)) == 0
}

/// The first sequence number of a side of a room opened now: the second since 1970 in the high bits, so that numbers
/// given before a restart of the relay are all below those given after it (`SEQ_BITS` frames a second would have to
/// pass for one to reach the next second's). At most 2^51 for a long while yet, which a double holds exactly.
fn first_seq() -> u64 {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    (seconds << SEQ_BITS) + 1
}

fn json_response(status: u16, value: Value) -> Response {
    Response { status, content_type: "application/json; charset=utf-8", body: value.to_string().into_bytes() }
}

fn said(status: u16, sentence: &str) -> Response {
    json_response(status, json!({ "error": sentence }))
}

/// Refused for now, and when to try again.
fn later(status: u16, sentence: &str, seconds: u64) -> Response {
    json_response(status, json!({ "error": sentence, "retryAfter": seconds.max(1) }))
}

fn nothing(status: u16) -> Response {
    Response { status, content_type: "application/octet-stream", body: vec![] }
}

struct Held {
    seq: u64,
    bytes: Vec<u8>,
    at: Instant,
}

/// The frames waiting for one side of a room.
struct Queue {
    next: u64,
    frames: VecDeque<Held>,
    bytes: usize,
}

impl Queue {
    fn new() -> Queue {
        Queue { next: first_seq(), frames: VecDeque::new(), bytes: 0 }
    }

    /// Forget the frames up to `after`, and those older than `FRAME_KEPT`; how many bytes were let go.
    fn forget(&mut self, after: u64, now: Instant) -> usize {
        let mut freed = 0;
        while let Some(first) = self.frames.front() {
            if first.seq > after && now.saturating_duration_since(first.at) < FRAME_KEPT { break }
            let first = self.frames.pop_front().map_or(0, |held| held.bytes.len());
            freed += first;
        }
        self.bytes -= freed;
        freed
    }
}

struct Room {
    token: [u8; 32],
    queues: [Queue; 2],
    /// When anybody last asked about it.
    asked: Instant,
    seen: [Option<Instant>; 2],
    /// The `GET`s waiting and the sockets open, on each side.
    waiting: [usize; 2],
    /// The number of the socket open on each side (`Relay::socket`), 0 for none: a socket whose number is no longer
    /// this one was replaced by another.
    sockets: [u64; 2],
    /// When its day began, and the bytes it was sent since.
    day: Instant,
    carried: u64,
    /// Told whenever a frame comes and when the room is gone: the `GET`s waiting in it wake.
    woken: Arc<Condvar>,
}

#[derive(Default)]
struct Rooms {
    rooms: HashMap<String, Room>,
    /// When each address opened rooms in the last hour.
    opened: HashMap<String, VecDeque<Instant>>,
    /// The bytes waiting in all rooms.
    held: usize,
    /// The `GET`s waiting and the sockets open in all rooms (`WAITING_MOST`).
    waiting: usize,
    /// The sockets opened so far, each given the next number.
    sockets: u64,
    swept: Option<Instant>,
}

/// Which rooms a relay opens, asked by the room's id (`Relay::only`).
pub type Opens = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// The relay: every room in memory.
#[derive(Default)]
pub struct Relay {
    rooms: Mutex<Rooms>,
    /// How far the relay's clock was moved on, in tests.
    skew: Mutex<Duration>,
    /// The rooms it opens, for the computer's own relay (step 5): those of its own pairings. `None`: any.
    only: Option<Opens>,
    /// The hash of the key a room is opened with (`Relay::keyed`). `None`: anyone opens one.
    key: Option<[u8; 32]>,
    /// Whether it offers no socket, long polls only (`Relay::long_polls_only`).
    no_socket: bool,
}

/// A socket open on a side of a room (`Relay::socket`), as the listener holds it: which it is, and the last frame sent
/// down it.
pub struct Socket {
    room: String,
    side: Side,
    number: u64,
    sent: u64,
    /// Set when the socket's connection ended (`Relay::closed`): the one waiting for frames to push stops.
    ended: Arc<AtomicBool>,
}

/// What a socket is to send next (`Relay::push`).
#[derive(Debug, PartialEq)]
pub enum Pushed {
    /// Frames, each a binary message: its `u64` seq, its `u32` length (both big-endian) and its bytes, as in a `GET`'s
    /// answer.
    Frames(Vec<Vec<u8>>),
    /// Nothing came within the wait.
    Quiet,
    /// The socket is to close with this code: `socket::GONE` (the room gone), `socket::REPLACED` (another socket took
    /// its place), `socket::NORMAL` (its connection ended).
    Close(u16),
}

impl Relay {
    pub fn new() -> Relay {
        Relay::default()
    }

    /// The computer's own relay on the local network: it opens only the rooms `only` says are of its pairings, and a
    /// `PUT` of any other is a 403. Anyone on the network could otherwise keep rooms in it.
    pub fn only(only: Opens) -> Relay {
        Relay { only: Some(only), ..Relay::default() }
    }

    /// A relay set up with a key: a `PUT` that would open a room must carry it in `Wisp-Relay-Key`, else it is a 401
    /// with `code` `key` and no room is opened. A room that is there is asked for its token alone, as on any relay.
    /// The key is kept as its hash and compared in constant time; an empty key is none.
    pub fn keyed(key: &str) -> Relay {
        Relay { key: (!key.is_empty()).then(|| hashed(key)), ..Relay::default() }
    }

    /// Whether a room is opened only with the key.
    pub fn wants_key(&self) -> bool {
        self.key.is_some()
    }

    /// The relay without the socket: `GET /` does not say `"socket": true`, and an upgrade is answered 404 as by a relay
    /// of a build before it. What the tests of a long-polling side run.
    pub fn long_polls_only(mut self) -> Relay {
        self.no_socket = true;
        self
    }

    /// Whether it offers a socket for the side that waits.
    pub fn offers_socket(&self) -> bool {
        !self.no_socket
    }

    fn rooms(&self) -> MutexGuard<'_, Rooms> {
        self.rooms.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> Instant {
        Instant::now() + *self.skew.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every room gone at once, as when the relay stops: the `GET`s waiting in them are answered 404 now.
    pub fn close(&self) {
        let mut rooms = self.rooms();
        for (_, room) in rooms.rooms.drain() { room.woken.notify_all() }
        rooms.held = 0;
    }

    /// The relay's clock moved on by `by`, for a test of what outlives its time.
    #[cfg(test)]
    fn pass(&self, by: Duration) {
        *self.skew.lock().unwrap_or_else(PoisonError::into_inner) += by;
    }

    /// Whether a request is answered, said from its head (`body` still empty) and how long its body says it is:
    /// nothing of a body is read for a request of another version, without a token, with a token that is not the
    /// room's, or longer than a frame may be.
    pub fn admit(&self, head: &Request, length: usize) -> Result<(), Response> {
        let Some(asked) = asked(&head.path).filter(|asked| !(self.no_socket && matches!(asked, Asked::Socket(..)))) else { return Err(said(404, "中转服务器上没有这个地址。")) };
        if asked == Asked::Root { return if length == 0 { Ok(()) } else { Err(said(413, "请求太大。")) } }
        if head.version.as_deref().map(str::trim) != Some(&VERSION.to_string()) {
            return Err(said(426, &format!("这个中转服务器用的是 Wisp Study 手机连接协议第 {VERSION} 版，请求说的是「{}」：请把手机上的应用和电脑上的 Wisp Study 升级到最新版本。", head.version.as_deref().unwrap_or("没有说"))));
        }
        if head.token.is_empty() { return Err(said(401, "请求没有带令牌。")) }
        if matches!(asked, Asked::Socket(..)) {
            if head.method != "GET" { return Err(said(405, &format!("这个地址不收 {} 请求。", head.method))) }
            if !head.upgrade { return Err(said(400, "这个地址要用 WebSocket 连接（Upgrade: websocket）。")) }
        }
        let most = if matches!(asked, Asked::Side(..)) && head.method == "POST" { FRAME_MOST } else { 0 };
        if length > most { return Err(said(413, &format!("请求太大：一帧最多 {} KB。", FRAME_MOST >> 10))) }
        let room = match &asked {
            Asked::Root => return Ok(()),
            Asked::Room(room) | Asked::Side(room, _) | Asked::Socket(room, _) => room,
        };
        let rooms = self.rooms();
        match rooms.rooms.get(room) {
            Some(open) if !same(&open.token, &hashed(&head.token)) => Err(said(401, "令牌不对：这个房间属于另一次配对。")),
            None if head.method != "PUT" => Err(said(404, "中转服务器上没有这个房间：服务器重启过，或者配对已经取消。")),
            None if self.only.as_ref().is_some_and(|only| !only(room)) => Err(said(403, "这是一台电脑自己的中转服务器，只给和它配对的手机用。")),
            None if self.key.as_ref().is_some_and(|key| !head.key.as_deref().is_some_and(|given| same(key, &hashed(given)))) => Err(json_response(401, json!({
                "error": if head.key.is_some() { "密钥不对：这个中转服务器只让带着它的密钥的电脑开新房间。" } else { "这个中转服务器要密钥才能开新房间：只有电脑带着它，手机等电脑先开好房间。" },
                "code": KEY_CODE,
            }))),
            _ => Ok(()),
        }
    }

    /// The answer to an admitted request whose body was read. A `GET` of frames may wait for one (`WAIT_MOST`).
    pub fn handle(&self, request: &Request) -> Response {
        if let Err(refused) = self.admit(request, request.body.len()) { return refused }
        let mut rooms = self.rooms();
        let now = self.now();
        if rooms.swept.is_none_or(|swept| now.saturating_duration_since(swept) >= SWEEP) { sweep(&mut rooms, now) }
        let Some(asked) = asked(&request.path) else { return said(404, "中转服务器上没有这个地址。") };
        match (request.method.as_str(), asked) {
            ("GET", Asked::Root) => {
                let mut said = json!({"relay": "wisp-study", "version": VERSION});
                if self.wants_key() { said["key"] = json!(true) }
                if self.offers_socket() { said["socket"] = json!(true) }
                json_response(200, said)
            }
            ("PUT", Asked::Room(room)) => open(&mut rooms, &room, request, now),
            ("GET", Asked::Room(room)) => {
                let Some(room) = rooms.rooms.get_mut(&room) else { return gone() };
                room.asked = now;
                let since = |side: Side| if room.waiting[side.at()] > 0 { Some(0) } else { room.seen[side.at()].map(|seen| now.saturating_duration_since(seen).as_secs()) };
                json_response(200, json!({"desk": since(Side::Desk), "phone": since(Side::Phone)}))
            }
            ("DELETE", Asked::Room(room)) => {
                if let Some(room) = rooms.rooms.remove(&room) {
                    rooms.held -= room.queues.iter().map(|queue| queue.bytes).sum::<usize>();
                    room.woken.notify_all();
                }
                nothing(204)
            }
            ("POST", Asked::Side(room, side)) => post(&mut rooms, &room, side, &request.body, now),
            // A socket is opened by the listener through `Relay::socket`, never answered as a request.
            (_, Asked::Socket(..)) => said(400, "这个地址要用 WebSocket 连接（Upgrade: websocket）。"),
            ("GET", Asked::Side(room, side)) => {
                let (after, wait) = query(&request.query);
                drop(rooms);
                self.fetch(&room, side, after, Duration::from_secs(wait.min(WAIT_MOST)))
            }
            (method, _) => said(405, &format!("这个地址不收 {method} 请求。")),
        }
    }

    /// The frames for `side` after `after`, waiting up to `wait` for one.
    fn fetch(&self, room: &str, side: Side, after: u64, wait: Duration) -> Response {
        let mut rooms = self.rooms();
        let until = self.now() + wait;
        let mut waited = false;
        loop {
            let now = self.now();
            let Rooms { rooms: all, held, waiting, .. } = &mut *rooms;
            let Some(open) = all.get_mut(room) else { return gone() };
            if waited {
                open.waiting[side.at()] -= 1;
                *waiting -= 1;
            }
            open.asked = now;
            open.seen[side.at()] = Some(now);
            let queue = &mut open.queues[side.at()];
            *held -= queue.forget(after, now);
            if !queue.frames.is_empty() {
                let mut body = vec![];
                for frame in &queue.frames {
                    if !body.is_empty() && body.len() + 12 + frame.bytes.len() > ANSWER_MOST { break }
                    body.extend_from_slice(&frame.seq.to_be_bytes());
                    body.extend_from_slice(&(frame.bytes.len() as u32).to_be_bytes());
                    body.extend_from_slice(&frame.bytes);
                }
                return Response { status: 200, content_type: "application/octet-stream", body };
            }
            if now >= until { return nothing(204) }
            if *waiting >= WAITING_MOST { return later(503, "中转服务器正忙：等待的连接太多。", RETRY_SECS) }
            open.waiting[side.at()] += 1;
            *waiting += 1;
            waited = true;
            let woken = open.woken.clone();
            rooms = woken.wait_timeout(rooms, until - now).map_or_else(|poisoned| poisoned.into_inner().0, |(rooms, _)| rooms);
            // A room gone while it was waited in: what was counted of it goes with it.
            if !rooms.rooms.contains_key(room) {
                rooms.waiting -= 1;
                return gone();
            }
        }
    }
}

impl Relay {
    /// A socket opened on a side of a room, for an admitted upgrade (`admit` said yes from its head): the frames up to
    /// its `after` are forgotten as a `GET`'s are, it counts among `WAITING_MOST`, and it takes the place of the socket
    /// open on that side before it, which `push` then closes with `socket::REPLACED`. The listener answers 101, then
    /// sends what `push` gives and tells `acknowledge` and `closed` what the client says and when it is gone.
    pub fn socket(&self, request: &Request) -> Result<Socket, Response> {
        self.admit(request, 0)?;
        let Some(Asked::Socket(room, side)) = asked(&request.path) else { return Err(said(404, "中转服务器上没有这个地址。")) };
        let (after, _) = query(&request.query);
        let mut rooms = self.rooms();
        let now = self.now();
        if rooms.swept.is_none_or(|swept| now.saturating_duration_since(swept) >= SWEEP) { sweep(&mut rooms, now) }
        if rooms.waiting >= WAITING_MOST { return Err(later(503, "中转服务器正忙：等待的连接太多。", RETRY_SECS)) }
        rooms.sockets += 1;
        let number = rooms.sockets;
        let Rooms { rooms: all, held, waiting, .. } = &mut *rooms;
        let Some(open) = all.get_mut(&room) else { return Err(gone()) };
        *held -= open.queues[side.at()].forget(after, now);
        (open.asked, open.seen[side.at()]) = (now, Some(now));
        open.sockets[side.at()] = number;
        open.waiting[side.at()] += 1;
        *waiting += 1;
        // The socket it replaces hears of it now, not at its next frame.
        open.woken.notify_all();
        Ok(Socket { room, side, number, sent: after, ended: Arc::default() })
    }

    /// What `socket` is to send next: the frames after the last sent, at most `ANSWER_MOST` (or one frame) at a time,
    /// waiting up to `wait` for one; or that it is to close.
    pub fn push(&self, socket: &mut Socket, wait: Duration) -> Pushed {
        let mut rooms = self.rooms();
        let until = self.now() + wait;
        loop {
            if socket.ended.load(Ordering::SeqCst) { return Pushed::Close(crate::socket::NORMAL) }
            let Some(open) = rooms.rooms.get(&socket.room) else { return Pushed::Close(crate::socket::GONE) };
            if open.sockets[socket.side.at()] != socket.number { return Pushed::Close(crate::socket::REPLACED) }
            let (mut frames, mut size, after) = (vec![], 0, socket.sent);
            for frame in open.queues[socket.side.at()].frames.iter().filter(|frame| frame.seq > after) {
                if !frames.is_empty() && size + 12 + frame.bytes.len() > ANSWER_MOST { break }
                let mut message = Vec::with_capacity(12 + frame.bytes.len());
                message.extend_from_slice(&frame.seq.to_be_bytes());
                message.extend_from_slice(&(frame.bytes.len() as u32).to_be_bytes());
                message.extend_from_slice(&frame.bytes);
                size += message.len();
                frames.push(message);
                socket.sent = frame.seq;
            }
            if !frames.is_empty() { return Pushed::Frames(frames) }
            let now = self.now();
            if now >= until { return Pushed::Quiet }
            let woken = open.woken.clone();
            rooms = woken.wait_timeout(rooms, until - now).map_or_else(|poisoned| poisoned.into_inner().0, |(rooms, _)| rooms);
        }
    }

    /// The client said it handled the frames up to `after`: they are forgotten, and its side was seen now.
    pub fn acknowledge(&self, socket: &Socket, after: u64) {
        let mut rooms = self.rooms();
        let now = self.now();
        let Rooms { rooms: all, held, .. } = &mut *rooms;
        let Some(open) = all.get_mut(&socket.room) else { return };
        if open.sockets[socket.side.at()] != socket.number { return }
        *held -= open.queues[socket.side.at()].forget(after, now);
        (open.asked, open.seen[socket.side.at()]) = (now, Some(now));
    }

    /// The socket's connection ended, however it did: it no longer counts among those waiting, its side was last seen
    /// now, and `push` stops. Told once a socket.
    pub fn closed(&self, socket: &Socket) {
        if socket.ended.swap(true, Ordering::SeqCst) { return }
        let mut rooms = self.rooms();
        let now = self.now();
        rooms.waiting -= 1;
        let Some(open) = rooms.rooms.get_mut(&socket.room) else { return };
        open.waiting[socket.side.at()] -= 1;
        open.seen[socket.side.at()] = Some(now);
        if open.sockets[socket.side.at()] == socket.number { open.sockets[socket.side.at()] = 0 }
        open.woken.notify_all();
    }
}

impl Socket {
    /// A handle that ends the socket (`Relay::closed`) from the thread reading the client while another waits in `push`.
    pub fn twin(&self) -> Socket {
        Socket { room: self.room.clone(), side: self.side, number: self.number, sent: self.sent, ended: self.ended.clone() }
    }

    /// The side it waits for.
    pub fn side(&self) -> Side {
        self.side
    }
}

fn gone() -> Response {
    said(404, "中转服务器上没有这个房间：服务器重启过，或者配对已经取消。")
}

/// `after` and `wait` of a query; what cannot be read counts as 0.
fn query(query: &str) -> (u64, u64) {
    let (mut after, mut wait) = (0, 0);
    for pair in query.split('&') {
        match pair.split_once('=') {
            Some(("after", value)) => after = value.parse().unwrap_or(0),
            Some(("wait", value)) => wait = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    (after, wait)
}

fn open(rooms: &mut Rooms, room: &str, request: &Request, now: Instant) -> Response {
    let token = hashed(&request.token);
    if let Some(open) = rooms.rooms.get_mut(room) {
        if !same(&open.token, &token) { return said(401, "令牌不对：这个房间属于另一次配对。") }
        open.asked = now;
        return json_response(200, json!({"room": room}));
    }
    if rooms.rooms.len() >= ROOMS_MOST { return later(503, "中转服务器上的房间满了，请稍后再试。", 60) }
    let opened = rooms.opened.entry(request.address.clone()).or_default();
    while opened.front().is_some_and(|at| now.saturating_duration_since(*at) >= Duration::from_secs(3600)) { opened.pop_front(); }
    if opened.len() >= OPENED_AN_HOUR {
        let wait = opened.front().map_or(3600, |first| 3600 - now.saturating_duration_since(*first).as_secs());
        return later(429, "这个地址一小时里开的房间太多了，请稍后再试。", wait);
    }
    opened.push_back(now);
    rooms.rooms.insert(room.to_string(), Room { token, queues: [Queue::new(), Queue::new()], asked: now, seen: [None, None], waiting: [0, 0], sockets: [0, 0], day: now, carried: 0, woken: Arc::new(Condvar::new()) });
    json_response(200, json!({"room": room}))
}

fn post(rooms: &mut Rooms, room: &str, side: Side, body: &[u8], now: Instant) -> Response {
    if body.is_empty() { return said(400, "请求里没有帧。") }
    let Rooms { rooms: all, held, .. } = rooms;
    let Some(open) = all.get_mut(room) else { return gone() };
    open.asked = now;
    if now.saturating_duration_since(open.day) >= Duration::from_secs(24 * 3600) { (open.day, open.carried) = (now, 0) }
    if open.carried + body.len() as u64 > DAY_MOST {
        let wait = (24 * 3600 - now.saturating_duration_since(open.day).as_secs()).max(1);
        return later(429, &format!("这次配对今天经中转服务器传送的数据已经超过 {} GB，明天再试。", DAY_MOST >> 30), wait);
    }
    let queue = &mut open.queues[side.at()];
    *held -= queue.forget(0, now);
    if queue.bytes + body.len() > QUEUE_MOST { return later(429, "对方还没有取走之前的内容，请稍后再发。", RETRY_SECS) }
    if *held + body.len() > HELD_MOST { return later(503, "中转服务器正忙：暂存的内容太多。", RETRY_SECS) }
    let seq = queue.next;
    queue.next += 1;
    queue.bytes += body.len();
    queue.frames.push_back(Held { seq, bytes: body.to_vec(), at: now });
    *held += body.len();
    open.carried += body.len() as u64;
    open.woken.notify_all();
    json_response(200, json!({"seq": seq}))
}

/// Drop the rooms nobody asked about for `IDLE`, the frames older than `FRAME_KEPT`, and what is counted of opening
/// rooms longer than an hour ago.
fn sweep(rooms: &mut Rooms, now: Instant) {
    rooms.swept = Some(now);
    let Rooms { rooms: all, opened, held, .. } = rooms;
    all.retain(|_, room| {
        // A room with a socket open on it is asked about as long as it is open.
        let keep = room.waiting.iter().sum::<usize>() > 0 || now.saturating_duration_since(room.asked) < IDLE;
        if !keep { *held -= room.queues.iter().map(|queue| queue.bytes).sum::<usize>() }
        keep
    });
    for room in all.values_mut() {
        for queue in &mut room.queues { *held -= queue.forget(0, now) }
    }
    opened.retain(|_, at| {
        while at.front().is_some_and(|first| now.saturating_duration_since(*first) >= Duration::from_secs(3600)) { at.pop_front(); }
        !at.is_empty()
    });
}

/// What an address said to `GET /`, the one request that needs no room, read: a relay of this protocol, a relay of
/// Wisp Study speaking another version (its number, 0 when it gave none), or something else, by its HTTP status.
#[derive(Clone, Debug, PartialEq)]
pub enum Greeting {
    /// A relay of this version that opens a room only with its key (`"key": true`).
    Keyed,
    Relay,
    Version(u64),
    Other(u16),
}

pub fn greeting(status: u16, said: &Value) -> Greeting {
    if status != 200 || said["relay"] != "wisp-study" { return Greeting::Other(status) }
    match said["version"].as_u64() {
        Some(version) if version == u64::from(VERSION) => if said["key"] == true { Greeting::Keyed } else { Greeting::Relay },
        version => Greeting::Version(version.unwrap_or(0)),
    }
}

/// Whether a relay's `GET /` said it offers a socket for the side that waits (`"socket": true`).
pub fn offers_socket(said: &Value) -> bool {
    said["socket"] == true
}

/// What a client said on a socket: the last frame it handled (`{"after": n}`), `None` for anything else (`ping` among
/// them).
pub fn acknowledged(text: &str) -> Option<u64> {
    serde_json::from_str::<Value>(text).ok()?["after"].as_u64()
}

/// The frames of a `GET`'s answer: each as its sequence number and its bytes. `None` for a body that is not one.
pub fn frames(body: &[u8]) -> Option<Vec<(u64, Vec<u8>)>> {
    let mut out = vec![];
    let mut rest = body;
    while !rest.is_empty() {
        let (seq, after) = rest.split_first_chunk::<8>()?;
        let (length, after) = after.split_first_chunk::<4>()?;
        let length = u32::from_be_bytes(*length) as usize;
        if after.len() < length { return None }
        out.push((u64::from_be_bytes(*seq), after[..length].to_vec()));
        rest = &after[length..];
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = "2352596c5409e811f36b67fe5b41b6c7";

    fn ask(method: &str, path: &str, query: &str, token: &str, body: &[u8]) -> Request {
        Request { method: method.into(), path: path.into(), query: query.into(), token: token.into(), version: Some("1".into()), address: "10.0.0.1".into(), body: body.to_vec(), ..Default::default() }
    }

    fn body(response: &Response) -> Value {
        serde_json::from_slice(&response.body).unwrap_or_default()
    }

    fn opened(relay: &Relay, room: &str, token: &str) {
        assert_eq!(relay.handle(&ask("PUT", &format!("/v1/rooms/{room}"), "", token, b"")).status, 200);
    }

    fn post(relay: &Relay, side: &str, token: &str, frame: &[u8]) -> Response {
        relay.handle(&ask("POST", &format!("/v1/rooms/{ROOM}/{side}"), "", token, frame))
    }

    #[test]
    fn a_keyed_relay_opens_a_room_only_with_its_key_and_checks_a_room_there_by_its_token_alone() {
        let relay = Relay::keyed("s3cret key");
        let root = relay.handle(&ask("GET", "/", "", "", b""));
        assert_eq!(body(&root)["key"], true);
        assert_eq!(greeting(root.status, &body(&root)), Greeting::Keyed);
        let put = |token: &str, key: Option<&str>| relay.handle(&Request { key: key.map(str::to_string), ..ask("PUT", &format!("/v1/rooms/{ROOM}"), "", token, b"") });
        // A phone, which has no key, and a wrong key: refused with the code a phone waits on, and no room opened.
        for refused in [put("t", None), put("t", Some("s3cret")), put("t", Some(""))] {
            assert_eq!(refused.status, 401);
            assert_eq!(body(&refused)["code"], KEY_CODE);
        }
        assert_eq!(relay.handle(&ask("GET", &format!("/v1/rooms/{ROOM}"), "", "t", b"")).status, 404);
        // The computer opens it; then the phone's PUT is asked for the room's token only, as on any relay.
        assert_eq!(put("t", Some("s3cret key")).status, 200);
        assert_eq!(put("t", None).status, 200);
        assert_eq!(put("u", None).status, 401);
        assert_ne!(body(&put("u", None))["code"], KEY_CODE);
        assert_eq!(post(&relay, "desk", "t", b"frame").status, 200);
        // Without a key nothing is asked for, and `GET /` says nothing of one.
        let open = Relay::keyed("");
        assert!(!open.wants_key());
        assert_eq!(body(&open.handle(&ask("GET", "/", "", "", b""))).get("key"), None);
        opened(&open, ROOM, "t");
    }

    #[test]
    fn a_greeting_tells_a_relay_from_another_version_and_from_something_else() {
        let relay = Relay::new();
        let root = relay.handle(&ask("GET", "/", "", "", b""));
        assert_eq!(greeting(root.status, &body(&root)), Greeting::Relay);
        assert_eq!(greeting(200, &json!({"relay": "wisp-study", "version": VERSION + 1})), Greeting::Version(u64::from(VERSION) + 1));
        assert_eq!(greeting(200, &json!({"relay": "wisp-study"})), Greeting::Version(0));
        // A web server, a login page, a relay of something else.
        assert_eq!(greeting(200, &Value::Null), Greeting::Other(200));
        assert_eq!(greeting(200, &json!({"relay": "other"})), Greeting::Other(200));
        assert_eq!(greeting(404, &json!({"relay": "wisp-study", "version": VERSION})), Greeting::Other(404));
    }

    #[test]
    fn the_computers_own_relay_opens_only_its_rooms() {
        let relay = Relay::only(Arc::new(|room: &str| room == ROOM));
        opened(&relay, ROOM, "t");
        let other = "0123456789abcdef0123456789abcdef";
        let refused = relay.handle(&ask("PUT", &format!("/v1/rooms/{other}"), "", "t", b""));
        assert_eq!(refused.status, 403);
        assert!(body(&refused)["error"].as_str().unwrap().contains("配对"));
        // Its own room goes on as on any relay; one of another is not there at all.
        assert_eq!(post(&relay, "desk", "t", b"x").status, 200);
        assert_eq!(relay.handle(&ask("POST", &format!("/v1/rooms/{other}/desk"), "", "t", b"x")).status, 404);
        // `GET /` answers as on any relay, so a phone can tell it is one.
        assert_eq!(body(&relay.handle(&ask("GET", "/", "", "", b"")))["relay"], "wisp-study");
        // A relay for everyone opens any room.
        opened(&Relay::new(), other, "t");
    }

    fn get(relay: &Relay, side: &str, after: u64, wait: u64) -> Response {
        relay.handle(&ask("GET", &format!("/v1/rooms/{ROOM}/{side}"), &format!("after={after}&wait={wait}"), "t", b""))
    }

    #[test]
    fn frames_wait_for_their_side_until_acknowledged() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        let first = body(&post(&relay, "desk", "t", b"one"))["seq"].as_u64().unwrap();
        let second = body(&post(&relay, "desk", "t", b"two"))["seq"].as_u64().unwrap();
        assert_eq!(second, first + 1);
        // Above any number a run of the relay before this one gave.
        assert!(first > 1 << SEQ_BITS);
        // The phone's side holds nothing; the desk's both, in order.
        assert_eq!(get(&relay, "phone", 0, 0).status, 204);
        let got = frames(&get(&relay, "desk", 0, 0).body).unwrap();
        assert_eq!(got, vec![(first, b"one".to_vec()), (second, b"two".to_vec())]);
        // Asked again without acknowledging, the same again: an answer lost on its way is not lost.
        assert_eq!(frames(&get(&relay, "desk", 0, 0).body).unwrap().len(), 2);
        // `after` forgets what it names and answers what follows.
        assert_eq!(frames(&get(&relay, "desk", first, 0).body).unwrap(), vec![(second, b"two".to_vec())]);
        assert_eq!(get(&relay, "desk", second, 0).status, 204);
        assert_eq!(relay.rooms().held, 0);
    }

    #[test]
    fn the_token_is_the_rooms() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        // Opened again with the same token: fine. With another: refused, everywhere.
        opened(&relay, ROOM, "t");
        let room = format!("/v1/rooms/{ROOM}");
        assert_eq!(relay.handle(&ask("PUT", &room, "", "u", b"")).status, 401);
        assert_eq!(post(&relay, "desk", "u", b"x").status, 401);
        assert_eq!(relay.handle(&ask("DELETE", &room, "", "u", b"")).status, 401);
        assert_eq!(relay.handle(&ask("GET", &room, "", "", b"")).status, 401);
        // Kept as its hash only.
        let rooms = relay.rooms();
        assert_eq!(rooms.rooms[ROOM].token, hashed("t"));
        assert!(same(&hashed("t"), &hashed("t")) && !same(&hashed("t"), &hashed("u")));
    }

    #[test]
    fn a_room_unknown_is_404_but_to_put() {
        let relay = Relay::new();
        for (method, path) in [("POST", format!("/v1/rooms/{ROOM}/desk")), ("GET", format!("/v1/rooms/{ROOM}/phone")), ("GET", format!("/v1/rooms/{ROOM}")), ("DELETE", format!("/v1/rooms/{ROOM}"))] {
            let body: &[u8] = if method == "POST" { b"x" } else { b"" };
            assert_eq!(relay.handle(&ask(method, &path, "", "t", body)).status, 404, "{method} {path}");
        }
        // A restart: the room opened anew numbers its frames above an `after` held from before.
        let before = Relay::new();
        opened(&before, ROOM, "t");
        let old = body(&post(&before, "phone", "t", b"old"))["seq"].as_u64().unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        let after = Relay::new();
        opened(&after, ROOM, "t");
        let new = body(&post(&after, "phone", "t", b"new"))["seq"].as_u64().unwrap();
        assert!(new > old);
        assert_eq!(frames(&get(&after, "phone", old, 0).body).unwrap(), vec![(new, b"new".to_vec())]);
        // Deleted, the room is gone for both.
        assert_eq!(after.handle(&ask("DELETE", &format!("/v1/rooms/{ROOM}"), "", "t", b"")).status, 204);
        assert_eq!(get(&after, "phone", 0, 0).status, 404);
    }

    #[test]
    fn a_request_is_refused_from_its_head() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        let side = format!("/v1/rooms/{ROOM}/desk");
        let mut other = ask("POST", &side, "", "t", b"");
        for version in [None, Some("2"), Some("one")] {
            other.version = version.map(String::from);
            let refused = relay.admit(&other, 3).unwrap_err();
            assert_eq!(refused.status, 426);
            assert!(String::from_utf8_lossy(&refused.body).contains("升级"));
        }
        // A frame too long is refused before a byte of it is read; nothing else has a body.
        assert_eq!(relay.admit(&ask("POST", &side, "", "t", b""), FRAME_MOST + 1).unwrap_err().status, 413);
        assert!(relay.admit(&ask("POST", &side, "", "t", b""), FRAME_MOST).is_ok());
        assert_eq!(relay.admit(&ask("PUT", &format!("/v1/rooms/{ROOM}"), "", "t", b""), 10).unwrap_err().status, 413);
        // Rooms are 32 lowercase hex digits, sides are two.
        for path in ["/v1/rooms/ABC", &format!("/v1/rooms/{}", ROOM.to_uppercase()), &format!("/v1/rooms/{ROOM}/car"), "/v2/rooms"] {
            assert_eq!(relay.admit(&ask("GET", path, "", "t", b""), 0).unwrap_err().status, 404, "{path}");
        }
        // The root says what it is, to anyone.
        let root = relay.handle(&Request { method: "GET".into(), path: "/".into(), ..Default::default() });
        assert_eq!((root.status, body(&root)["relay"].as_str()), (200, Some("wisp-study")));
        assert_eq!(post(&relay, "desk", "t", b"").status, 400);
    }

    #[test]
    fn a_get_waits_for_a_frame() {
        let relay = Arc::new(Relay::new());
        opened(&relay, ROOM, "t");
        let started = Instant::now();
        let waiting = std::thread::spawn({
            let relay = relay.clone();
            move || get(&relay, "phone", 0, 10)
        });
        std::thread::sleep(Duration::from_millis(200));
        // Seen while it waits.
        let status = relay.handle(&ask("GET", &format!("/v1/rooms/{ROOM}"), "", "t", b""));
        assert_eq!(body(&status), json!({"desk": null, "phone": 0}));
        post(&relay, "phone", "t", b"hello");
        let answer = waiting.join().unwrap();
        assert_eq!(frames(&answer.body).unwrap()[0].1, b"hello");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(relay.rooms().waiting, 0);
        // With nothing coming: 204 once the wait is over.
        let started = Instant::now();
        assert_eq!(get(&relay, "desk", 0, 1).status, 204);
        assert!(started.elapsed() >= Duration::from_millis(900));
        // A wait asked longer than `WAIT_MOST` is `WAIT_MOST`; a room deleted ends a wait at once.
        let waiting = std::thread::spawn({
            let relay = relay.clone();
            move || get(&relay, "desk", 0, 3600)
        });
        std::thread::sleep(Duration::from_millis(200));
        relay.handle(&ask("DELETE", &format!("/v1/rooms/{ROOM}"), "", "t", b""));
        assert_eq!(waiting.join().unwrap().status, 404);
        assert_eq!(relay.rooms().waiting, 0);
    }

    fn upgrade(side: &str, after: u64, token: &str) -> Request {
        Request { upgrade: true, socket_key: "dGhlIHNhbXBsZSBub25jZQ==".into(), ..ask("GET", &format!("/v1/rooms/{ROOM}/{side}/socket"), &format!("after={after}"), token, b"") }
    }

    /// The seq of each frame a push gave.
    fn pushed(pushed: Pushed) -> Vec<(u64, Vec<u8>)> {
        let Pushed::Frames(messages) = pushed else { panic!("{pushed:?}") };
        messages.iter().flat_map(|message| frames(message).unwrap()).collect()
    }

    #[test]
    fn a_socket_is_sent_the_frames_after_its_after_and_each_as_it_comes_once() {
        let relay = Arc::new(Relay::new());
        assert_eq!(body(&relay.handle(&ask("GET", "/", "", "", b"")))["socket"], true);
        opened(&relay, ROOM, "t");
        let first = body(&post(&relay, "desk", "t", b"one"))["seq"].as_u64().unwrap();
        post(&relay, "desk", "t", b"two");
        // Opened from `first`: only what came after it, and `first` forgotten as a `GET` forgets it.
        let mut socket = relay.socket(&upgrade("desk", first, "t")).unwrap();
        assert_eq!(pushed(relay.push(&mut socket, Duration::ZERO)).iter().map(|(_, bytes)| bytes.as_slice()).collect::<Vec<_>>(), [b"two"]);
        assert_eq!(relay.rooms().rooms[ROOM].queues[0].frames.len(), 1);
        // Sent once: nothing again until a frame comes, and the frame wakes the push at once.
        assert_eq!(relay.push(&mut socket, Duration::from_millis(50)), Pushed::Quiet);
        let started = Instant::now();
        let waiting = std::thread::spawn({
            let relay = relay.clone();
            move || {
                let got = pushed(relay.push(&mut socket, Duration::from_secs(10)));
                relay.closed(&socket);
                got
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        // Seen while it is open, as a `GET` waiting is.
        assert_eq!(body(&relay.handle(&ask("GET", &format!("/v1/rooms/{ROOM}"), "", "t", b""))), json!({"desk": 0, "phone": null}));
        post(&relay, "desk", "t", b"three");
        let got = waiting.join().unwrap();
        assert_eq!(got[0].1, b"three");
        assert!(started.elapsed() < Duration::from_secs(5));
        // Acknowledged: forgotten. A frame for the other side is not its.
        let socket = relay.socket(&upgrade("desk", got[0].0, "t")).unwrap();
        relay.acknowledge(&socket, got[0].0);
        assert_eq!(relay.rooms().rooms[ROOM].queues[0].frames.len(), 0);
        post(&relay, "phone", "t", b"for the phone");
        let mut socket = socket;
        assert_eq!(relay.push(&mut socket, Duration::ZERO), Pushed::Quiet);
        relay.closed(&socket);
        relay.closed(&socket);
        assert_eq!(relay.rooms().waiting, 0);
        assert_eq!(body(&relay.handle(&ask("GET", &format!("/v1/rooms/{ROOM}"), "", "t", b"")))["desk"], 0, "seen when it closed, a moment ago");
    }

    #[test]
    fn a_second_socket_takes_the_first_ones_place_and_a_room_gone_closes_it() {
        let relay = Arc::new(Relay::new());
        opened(&relay, ROOM, "t");
        let mut first = relay.socket(&upgrade("desk", 0, "t")).unwrap();
        let waiting = std::thread::spawn({
            let relay = relay.clone();
            move || {
                let pushed = relay.push(&mut first, Duration::from_secs(10));
                relay.closed(&first);
                pushed
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        let mut second = relay.socket(&upgrade("desk", 0, "t")).unwrap();
        assert_eq!(waiting.join().unwrap(), Pushed::Close(crate::socket::REPLACED));
        assert!(started.elapsed() < Duration::from_secs(5));
        // The first one's end does not take the second's place away.
        post(&relay, "desk", "t", b"for the second");
        assert_eq!(pushed(relay.push(&mut second, Duration::ZERO))[0].1, b"for the second");
        assert_eq!(relay.rooms().waiting, 1);
        relay.handle(&ask("DELETE", &format!("/v1/rooms/{ROOM}"), "", "t", b""));
        assert_eq!(relay.push(&mut second, Duration::from_secs(10)), Pushed::Close(crate::socket::GONE));
        relay.closed(&second);
        assert_eq!(relay.rooms().waiting, 0);
        // A socket ended by the thread reading its client stops the one pushing to it.
        opened(&relay, ROOM, "t");
        let mut third = relay.socket(&upgrade("desk", 0, "t")).unwrap();
        relay.closed(&third.twin());
        assert_eq!(relay.push(&mut third, Duration::from_secs(10)), Pushed::Close(crate::socket::NORMAL));
        assert_eq!(relay.rooms().waiting, 0);
    }

    #[test]
    fn an_upgrade_is_refused_as_a_get_is_and_sockets_count_among_those_waiting() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        let status = |request: Request| relay.socket(&request).err().map_or(101, |refused| refused.status);
        assert_eq!(status(upgrade("desk", 0, "t")), 101);
        assert_eq!(status(Request { version: Some("2".into()), ..upgrade("desk", 0, "t") }), 426);
        assert_eq!(status(upgrade("desk", 0, "")), 401);
        assert_eq!(status(upgrade("desk", 0, "another")), 401);
        assert_eq!(status(Request { upgrade: false, ..upgrade("desk", 0, "t") }), 400);
        assert_eq!(status(Request { method: "POST".into(), ..upgrade("desk", 0, "t") }), 405);
        assert_eq!(status(Request { path: format!("/v1/rooms/{}/desk/socket", "a".repeat(32)), ..upgrade("desk", 0, "t") }), 404);
        assert_eq!(status(Request { path: format!("/v1/rooms/{ROOM}/desk/other"), ..upgrade("desk", 0, "t") }), 404);
        // Not answered as a request.
        assert_eq!(relay.handle(&upgrade("desk", 0, "t")).status, 400);
        relay.rooms().waiting = WAITING_MOST;
        let refused = relay.socket(&upgrade("phone", 0, "t")).err().unwrap();
        assert_eq!((refused.status, body(&refused)["retryAfter"].as_u64()), (503, Some(RETRY_SECS)));
        // A relay of long polls only says nothing of a socket and has no such address.
        let older = Relay::new().long_polls_only();
        assert!(body(&older.handle(&ask("GET", "/", "", "", b"")))["socket"].is_null());
        opened(&older, ROOM, "t");
        assert_eq!(older.socket(&upgrade("desk", 0, "t")).err().unwrap().status, 404);
        assert_eq!((acknowledged("{\"after\": 42}"), acknowledged("ping"), acknowledged("{}")), (Some(42), None, None));
    }

    #[test]
    fn an_answer_holds_a_megabyte_or_one_frame() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        for _ in 0..5 { post(&relay, "phone", "t", &vec![7; FRAME_MOST]); }
        let got = frames(&get(&relay, "phone", 0, 0).body).unwrap();
        assert_eq!(got.len(), 1);
        assert!(got.iter().map(|(_, f)| f.len() + 12).sum::<usize>() <= ANSWER_MOST);
        let small = Relay::new();
        opened(&small, ROOM, "t");
        for _ in 0..3 { post(&small, "phone", "t", &[1; 100]); }
        assert_eq!(frames(&get(&small, "phone", 0, 0).body).unwrap().len(), 3);
    }

    #[test]
    fn a_side_holds_at_most_its_queue() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        let frame = vec![1; FRAME_MOST];
        for _ in 0..QUEUE_MOST / FRAME_MOST { assert_eq!(post(&relay, "phone", "t", &frame).status, 200) }
        let refused = post(&relay, "phone", "t", &frame);
        assert_eq!(refused.status, 429);
        assert_eq!(body(&refused)["retryAfter"], RETRY_SECS);
        // The other side is not held up, and a fetch makes room.
        assert_eq!(post(&relay, "desk", "t", &frame).status, 200);
        let got = frames(&get(&relay, "phone", 0, 0).body).unwrap();
        get(&relay, "phone", got[0].0, 0);
        assert_eq!(post(&relay, "phone", "t", &frame).status, 200);
    }

    #[test]
    fn a_room_carries_at_most_its_day() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        relay.rooms().rooms.get_mut(ROOM).unwrap().carried = DAY_MOST - 10;
        assert_eq!(post(&relay, "desk", "t", &[1; 10]).status, 200);
        let refused = post(&relay, "desk", "t", &[1]);
        assert_eq!(refused.status, 429);
        assert!(body(&refused)["retryAfter"].as_u64().unwrap() > 3600);
        // A day later it carries again.
        relay.pass(Duration::from_secs(24 * 3600));
        assert_eq!(post(&relay, "desk", "t", &[1]).status, 200);
    }

    #[test]
    fn rooms_are_bounded_in_all_and_by_address() {
        let relay = Relay::new();
        let room = |n: usize| format!("{n:032x}");
        for n in 0..OPENED_AN_HOUR { opened(&relay, &room(n), "t") }
        let refused = relay.handle(&ask("PUT", &format!("/v1/rooms/{}", room(99)), "", "t", b""));
        assert_eq!(refused.status, 429);
        // Another address may; this one again after an hour. Opening one that is there is no opening.
        let mut elsewhere = ask("PUT", &format!("/v1/rooms/{}", room(99)), "", "t", b"");
        elsewhere.address = "10.0.0.2".into();
        assert_eq!(relay.handle(&elsewhere).status, 200);
        opened(&relay, &room(0), "t");
        relay.pass(Duration::from_secs(3601));
        opened(&relay, &room(100), "t");
        // In all.
        {
            let mut rooms = relay.rooms();
            for n in 0..ROOMS_MOST { rooms.rooms.insert(room(1000 + n), Room { token: hashed("t"), queues: [Queue::new(), Queue::new()], asked: Instant::now(), seen: [None, None], waiting: [0, 0], sockets: [0, 0], day: Instant::now(), carried: 0, woken: Arc::default() }); }
        }
        let mut full = ask("PUT", &format!("/v1/rooms/{}", room(101)), "", "t", b"");
        full.address = "10.0.0.3".into();
        assert_eq!(relay.handle(&full).status, 503);
    }

    #[test]
    fn what_outlives_its_time_is_dropped() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        post(&relay, "phone", "t", b"stale");
        // A frame nobody fetched for a day.
        relay.pass(FRAME_KEPT + SWEEP);
        assert_eq!(get(&relay, "phone", 0, 0).status, 204);
        assert_eq!(relay.rooms().held, 0);
        // A room nobody asked about for thirty days.
        relay.pass(IDLE + SWEEP);
        assert_eq!(get(&relay, "phone", 0, 0).status, 404);
    }

    #[test]
    fn waiting_is_bounded() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        relay.rooms().waiting = WAITING_MOST;
        let refused = get(&relay, "desk", 0, 5);
        assert_eq!(refused.status, 503);
        assert_eq!(body(&refused)["retryAfter"], RETRY_SECS);
        // One that need not wait is answered.
        post(&relay, "desk", "t", b"x");
        assert_eq!(get(&relay, "desk", 0, 5).status, 200);
        const _: () = assert!(CONNECTIONS_MOST > WAITING_MOST);
    }

    #[test]
    fn all_that_waits_is_bounded() {
        let relay = Relay::new();
        opened(&relay, ROOM, "t");
        relay.rooms().held = HELD_MOST;
        assert_eq!(post(&relay, "desk", "t", b"x").status, 503);
    }

    #[test]
    fn the_log_does_not_name_a_room() {
        assert_eq!(logged_path(&format!("/v1/rooms/{ROOM}/desk")), "/v1/rooms/235259…/desk");
        assert_eq!(logged_path(&format!("/v1/rooms/{ROOM}")), "/v1/rooms/235259…");
        assert_eq!(logged_path("/"), "/");
    }

    #[test]
    fn a_get_body_is_read_back() {
        let body = [[0, 0, 0, 0, 0, 0, 0, 9].as_slice(), &[0, 0, 0, 2], b"ab"].concat();
        assert_eq!(frames(&body).unwrap(), vec![(9, b"ab".to_vec())]);
        assert!(frames(&body[..body.len() - 1]).is_none());
        assert_eq!(frames(&[]).unwrap(), vec![]);
    }
}
