//! 局域网牌桌 on the socket (`wisp_core::lan`): the host's room listening on every interface of this computer, and
//! a guest's way to one on another.
//!
//! One thread a connection and a request a connection, read as `mcp_serve` reads them. What a request does is the
//! room's (`Room::handle`); this file holds a request for the sight until the room changes (a `Condvar` the host's
//! window wakes whenever it shows the seats something new, `Running::with`) and hands a guest's decision to the
//! window, waiting for what it said. The window hears the room through a channel (`Heard`): who sat down or got up,
//! and the decisions.

use crate::serve::{allowance, header, line, linger, read_body, Bounds, Timed, LINE_MOST};
use serde_json::{json, Value};
use std::io::{BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use wisp_core::lan::{self, Asked, Heard, Join, Joined, Reply, Room, Seen};

/// The most connections at once; one more is closed unread. Four seats hold one each, and a few come and go.
const MOST: usize = 32;

struct Shared {
    room: Mutex<Room>,
    changed: Condvar,
    heard: async_channel::Sender<Heard>,
    stopped: AtomicBool,
    alive: AtomicUsize,
}

impl Shared {
    fn room(&self) -> MutexGuard<'_, Room> {
        self.room.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Who sat down or got up, told to the window.
    fn tell(&self, room: &mut Room) {
        for news in room.news() { let _ = self.heard.try_send(news); }
    }
}

/// The room while it listens; dropped, it is closed (a guest waiting is told), and its port is free again.
pub struct Running {
    at: SocketAddr,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Listen for `room` on every interface at `port` (0: any free one). What the room hears comes on the receiver.
pub fn start(port: u16, room: Room) -> std::io::Result<(Running, async_channel::Receiver<Heard>)> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
    let at = listener.local_addr()?;
    let (heard, hear) = async_channel::unbounded();
    let shared = Arc::new(Shared { room: Mutex::new(room), changed: Condvar::new(), heard, stopped: AtomicBool::new(false), alive: AtomicUsize::new(0) });
    let thread = std::thread::Builder::new().name("wisp-lan".into()).spawn({
        let shared = shared.clone();
        move || listen(listener, shared)
    })?;
    Ok((Running { at, shared, thread: Some(thread) }, hear))
}

/// `start` at `lan::PORT`, or at any free port when another program has it.
pub fn start_here(room: Room) -> std::io::Result<(Running, async_channel::Receiver<Heard>)> {
    match TcpListener::bind((Ipv4Addr::UNSPECIFIED, lan::PORT)) {
        Ok(free) => {
            drop(free);
            start(lan::PORT, room)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => start(0, room),
        Err(err) => Err(err),
    }
}

impl Running {
    pub fn port(&self) -> u16 {
        self.at.port()
    }

    /// The room, changed or read; a request held for the sight looks again afterwards.
    pub fn with<R>(&self, f: impl FnOnce(&mut Room) -> R) -> R {
        let mut room = self.shared.room();
        let result = f(&mut room);
        self.shared.tell(&mut room);
        drop(room);
        self.shared.changed.notify_all();
        result
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.with(Room::close);
        self.shared.stopped.store(true, Ordering::SeqCst);
        // The thread waits for a connection: it is given one, and then closes the port.
        let woken = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.at.port())), Duration::from_secs(1)).is_ok();
        if woken && let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

fn listen(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stopped.load(Ordering::SeqCst) { return }
        let Ok(stream) = stream else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let place = Place(shared.clone());
        if shared.alive.fetch_add(1, Ordering::SeqCst) >= MOST { continue }
        let _ = std::thread::Builder::new().name("wisp-lan-call".into()).spawn(move || one(stream, &place.0));
    }
}

/// A connection's place among `MOST`, given back when its thread ends, however it does.
struct Place(Arc<Shared>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.alive.fetch_sub(1, Ordering::SeqCst);
    }
}

fn one(stream: TcpStream, shared: &Shared) {
    let bounds = Bounds::default();
    let mut reader = BufReader::new(Timed { stream, idle: bounds.head, until: Instant::now() + bounds.head, gone: Arc::default() });
    let mut whole = false;
    let (status, body) = match read_head(&mut reader) {
        Err(refused) => refused,
        Ok((mut asked, length, asks)) if length <= lan::BODY_MOST => {
            let timed = reader.get_mut();
            (timed.idle, timed.until) = (bounds.idle, Instant::now() + allowance(bounds, length));
            match read_body(&mut reader, length, asks) {
                Ok(body) => {
                    whole = true;
                    asked.body = body;
                    let peer = reader.get_ref().stream.try_clone().ok();
                    answer(&asked, shared, &|| peer.as_ref().is_none_or(closed))
                }
                Err(_) => (400, json!({ "error": "请求读不出来。" })),
            }
        }
        Ok(_) => (413, json!({ "error": "请求太大。" })),
    };
    let body = body.to_string();
    let mut timed = reader.into_inner();
    (timed.idle, timed.until) = (bounds.idle, Instant::now() + allowance(bounds, body.len()));
    let _ = write(&mut timed, status, &body);
    if !whole { linger(&mut timed) }
}

/// Whether the other end of a connection has closed it: a guest whose app quit stops counting as at the table now,
/// not when its request would have been answered.
fn closed(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() { return true }
    let mut byte = [0u8; 1];
    let gone = match stream.peek(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(err) => err.kind() != std::io::ErrorKind::WouldBlock,
    };
    let _ = stream.set_nonblocking(false);
    gone
}

/// How often a held request looks whether its guest is still there.
const LOOK: Duration = Duration::from_secs(1);

/// What the room does with a request, the held and the handed-on ones seen through; `gone` says whether the guest
/// closed the connection.
fn answer(asked: &Asked, shared: &Shared, gone: &dyn Fn() -> bool) -> (u16, Value) {
    let reply = {
        let mut room = shared.room();
        let reply = room.handle(asked, Instant::now());
        shared.tell(&mut room);
        reply
    };
    match reply {
        Reply::Now { status, body } => (status, body),
        Reply::Hold { seat, since } => {
            let until = Instant::now() + lan::WAIT;
            let mut room = shared.room();
            room.holding(seat, true, Instant::now());
            while room.version() <= since && !room.closed() && !shared.stopped.load(Ordering::SeqCst) {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() { break }
                room = shared.changed.wait_timeout(room, left.min(LOOK)).map_or_else(|poisoned| poisoned.into_inner().0, |(room, _)| room);
                if gone() { break }
            }
            room.holding(seat, false, Instant::now());
            (200, serde_json::to_value(room.sight_for(seat)).unwrap_or_default())
        }
        Reply::Answer { seat, answer } => {
            let (reply, said) = std::sync::mpsc::channel();
            if shared.heard.try_send(Heard::Answer { seat, answer, reply }).is_err() { return (410, json!({ "error": "房主已经关掉了这张牌桌。" })) }
            match said.recv_timeout(lan::ANSWERED_WITHIN) {
                Ok(Ok(version)) => (200, json!({ "version": version })),
                Ok(Err(sentence)) => (409, json!({ "error": sentence })),
                Err(_) => (503, json!({ "error": "房主那边没有回应。" })),
            }
        }
    }
}

/// The request's head: method, path and query, token; how long its body is and whether its client waits to hear it
/// may send it.
fn read_head(reader: &mut BufReader<Timed>) -> Result<(Asked, usize, bool), (u16, Value)> {
    let unread = || (400, json!({ "error": "请求读不出来。" }));
    let first = line(reader, LINE_MOST).ok().flatten().ok_or_else(unread)?;
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut asked = Asked { method: method.into(), path: path.into(), query: query.into(), ..Asked::default() };
    let (mut seen, mut length, mut asks) = (0, 0, false);
    while let Some((name, value)) = header(reader, &mut seen).map_err(|_| unread())? {
        match name.as_str() {
            "content-length" => length = value.parse().map_err(|_| unread())?,
            "transfer-encoding" => return Err((411, json!({ "error": "请给出 Content-Length。" }))),
            "authorization" => asked.token = value.split_once(' ').filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")).map_or("", |(_, token)| token).trim().into(),
            "expect" => asks = value.eq_ignore_ascii_case("100-continue"),
            _ => {}
        }
    }
    Ok((asked, length, asks))
}

fn write(stream: &mut impl Write, status: u16, body: &str) -> std::io::Result<()> {
    let reason = match status { 200 => "OK", 400 => "Bad Request", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", 409 => "Conflict", 410 => "Gone", 411 => "Length Required", 413 => "Content Too Large", 503 => "Service Unavailable", _ => "Error" };
    stream.write_all(format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())?;
    stream.flush()
}

/// A guest's way to a room on another computer.
#[derive(Clone)]
pub struct Guest {
    base: String,
    token: String,
    agent: ureq::Agent,
}

/// The agent a guest asks with: the network's own, no proxy (one could not reach the next computer), a request for the
/// sight let wait for as long as the room holds it.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).proxy(None).timeout_connect(Some(Duration::from_secs(5))).timeout_global(Some(lan::WAIT + Duration::from_secs(10))).build().into()
}

/// The JSON of an answer, or the sentence of its error.
fn reply(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>, base: &str) -> Result<Value, String> {
    let mut response = result.map_err(|err| format!("连不上 {base}：{err}。房主那边开着牌桌吗？两台电脑在同一个网络里吗？"))?;
    let status = response.status().as_u16();
    let body: Value = response.body_mut().read_json().unwrap_or_default();
    if status == 200 { return Ok(body) }
    Err(body["error"].as_str().map_or_else(|| format!("房主那边回答了 HTTP {status}。"), str::to_string))
}

impl Guest {
    /// Sit down at the room at `address` (as a person typed it, `lan::address`).
    pub fn join(address: &str, join: &Join) -> Result<(Guest, Joined), String> {
        let base = lan::address(address)?;
        let agent = agent();
        let body = reply(agent.post(format!("{base}/table/join")).send_json(join), &base)?;
        let joined: Joined = serde_json::from_value(body).map_err(|_| "那边不是 Wisp Study 的牌桌。".to_string())?;
        Ok((Guest { base, token: joined.token.clone(), agent }, joined))
    }

    pub fn address(&self) -> &str {
        &self.base
    }

    /// What the seat sees once the room's version is past `since`, or as it is after `lan::WAIT`.
    pub fn sight(&self, since: u64) -> Result<Seen, String> {
        let body = reply(self.agent.get(format!("{}/table/sight?since={since}", self.base)).header("Authorization", format!("Bearer {}", self.token)).call(), &self.base)?;
        serde_json::from_value(body).map_err(|_| "房主那边的回答读不出来。".to_string())
    }

    /// The seat's decision, taken by the host's window: the room's version after it, or why it was not.
    pub fn answer(&self, answer: &Value) -> Result<u64, String> {
        let body = reply(self.agent.post(format!("{}/table/answer", self.base)).header("Authorization", format!("Bearer {}", self.token)).send_json(answer), &self.base)?;
        Ok(body["version"].as_u64().unwrap_or_default())
    }

    pub fn leave(&self) {
        let _ = self.agent.post(format!("{}/table/leave", self.base)).header("Authorization", format!("Bearer {}", self.token)).send_empty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(code: &str, name: &str) -> Join {
        Join { game: "guandan".into(), code: code.into(), name: name.into() }
    }

    #[test]
    fn a_guest_joins_waits_for_the_sight_and_is_answered_by_the_host() {
        let (running, heard) = start(0, Room::with_code("guandan", "主机", vec![3, 2], "4821")).unwrap();
        let address = format!("127.0.0.1:{}", running.port());
        assert_eq!(Guest::join(&address, &join("0000", "甲")).err().unwrap(), "房间码不对。");
        let (guest, joined) = Guest::join(&address, &join("4821", "甲")).unwrap();
        assert_eq!(joined.seat, 3);
        assert!(matches!(heard.recv_blocking().unwrap(), Heard::Joined { seat: 3, ref name } if name == "甲"));

        // A request for the sight is held until the host shows the seat something.
        let version = guest.sight(0).unwrap().version;
        let waiting = std::thread::spawn({
            let guest = guest.clone();
            move || guest.sight(version).unwrap()
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(running.with(|room| room.present(3, Instant::now())));
        running.with(|room| room.show(vec![(3, json!({"hand": 27}))]));
        let seen = waiting.join().unwrap();
        assert_eq!((seen.sight["hand"].as_u64(), seen.version > version), (Some(27), true));

        // A decision goes to the host's window, and what it said comes back.
        let host = std::thread::spawn(move || {
            for said in [Err("压不过。".to_string()), Ok(9)] {
                let Heard::Answer { seat, answer, reply } = heard.recv_blocking().unwrap() else { panic!() };
                assert_eq!((seat, &answer), (3, &json!({"cards": ["♠3"]})));
                reply.send(said).unwrap();
            }
            heard
        });
        assert_eq!(guest.answer(&json!({"cards": ["♠3"]})).unwrap_err(), "压不过。");
        assert_eq!(guest.answer(&json!({"cards": ["♠3"]})).unwrap(), 9);
        let heard = host.join().unwrap();

        // Closed, a guest waiting is told; and nobody else joins.
        let waiting = std::thread::spawn({
            let guest = guest.clone();
            let version = running.with(|room| room.version());
            move || guest.sight(version)
        });
        std::thread::sleep(Duration::from_millis(200));
        drop(running);
        assert!(waiting.join().unwrap().unwrap().closed);
        assert!(Guest::join(&address, &join("4821", "乙")).is_err());
        drop(heard);
    }

    #[test]
    fn a_guest_who_leaves_frees_the_seat_and_the_host_hears_it() {
        let (running, heard) = start(0, Room::with_code("guandan", "主机", vec![3], "1234")).unwrap();
        let address = format!("127.0.0.1:{}", running.port());
        let (guest, _) = Guest::join(&address, &join("1234", "甲")).unwrap();
        assert_eq!(Guest::join(&address, &join("1234", "乙")).err().unwrap(), "座位已经坐满了。");
        guest.leave();
        let told: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok()).map(|heard| format!("{heard:?}")).collect();
        assert!(told.len() == 2 && told[1].starts_with("Left { seat: 3"), "{told:?}");
        assert_eq!(Guest::join(&address, &join("1234", "乙")).unwrap().1.seat, 3);
        // A token no longer at the table is told so.
        assert!(guest.sight(0).unwrap_err().contains("重新加入"));
    }

    #[test]
    fn a_guest_whose_app_quit_while_waiting_counts_as_there_no_longer_than_gone() {
        use std::io::Write as _;
        let (running, _heard) = start(0, Room::with_code("guandan", "主机", vec![3], "1234")).unwrap();
        let address = format!("127.0.0.1:{}", running.port());
        let (guest, joined) = Guest::join(&address, &join("1234", "甲")).unwrap();
        let version = guest.sight(0).unwrap().version;
        // A request for the sight held, its connection then dropped as a quitting app drops it.
        let mut raw = TcpStream::connect(("127.0.0.1", running.port())).unwrap();
        write!(raw, "GET /table/sight?since={version} HTTP/1.1\r\nAuthorization: Bearer {}\r\n\r\n", joined.token).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(running.with(|room| room.present(3, Instant::now() + lan::GONE * 2)));
        drop(raw);
        std::thread::sleep(LOOK + Duration::from_millis(500));
        assert!(!running.with(|room| room.present(3, Instant::now() + lan::GONE)));
    }

    #[test]
    fn nobody_answers_at_an_address_with_no_room() {
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let err = Guest::join(&format!("127.0.0.1:{free}"), &join("1234", "甲")).err().unwrap();
        assert!(err.starts_with("连不上 http://127.0.0.1:"), "{err}");
    }
}
