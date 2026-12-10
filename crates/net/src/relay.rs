//! `wisp relay`'s listener (`wisp_core::relay`), and the way to a relay that a computer and a phone both take
//! (`Client`, and `Socket` for the computer's waiting). One thread a connection and a request a connection, read as
//! `serve` reads one: the head first, bounded, and a body only once the engine let it in. A `GET` that waits for a frame
//! keeps its thread while it waits, so the connections are bounded by `relay::CONNECTIONS_MOST`, above the `GET`s that
//! may wait. A socket (an upgrade of `GET /v1/rooms/<room>/<side>/socket`) keeps its connection and its thread, which
//! reads what the client says, and one thread more that pushes the frames as they come (`held`).
//!
//! Behind nginx or Caddy for TLS, the address a room is counted against is the one in `X-Real-IP`, read only from a
//! proxy on this computer.

use crate::serve::{Bounds, LINE_MOST, Timed, allowance, header, line, linger, read_body};
use std::io::{BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use wisp_core::relay::{self, KEY_HEADER, Pushed, Relay, Request, Side, VERSION, VERSION_HEADER};
use wisp_core::socket::{self, Decoder, Message};
use wisp_core::serve::Response;

/// Told of each request: its method, its path with the room cut short (`relay::logged_path`), its status.
pub type Heard = Arc<dyn Fn(&str, &str, u16) + Send + Sync>;

/// Bind `address` (`127.0.0.1:4879`, `0.0.0.0:4879`) and say where it listens.
pub fn bind(address: &str) -> Result<(TcpListener, SocketAddr), String> {
    crate::serve::bind(address)
}

/// Answer requests on `listener` until the process ends.
pub fn listen(listener: TcpListener, relay: Arc<Relay>, heard: Heard) {
    let stopped = Arc::new(AtomicBool::new(false));
    serve_until(listener, relay, heard, &stopped)
}

fn serve_until(listener: TcpListener, relay: Arc<Relay>, heard: Heard, stopped: &AtomicBool) {
    let alive = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        if stopped.load(Ordering::SeqCst) { return }
        let Ok(stream) = stream else {
            // Out of files, most likely: not asked again at once, over and over.
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let place = Place(alive.clone());
        // Past the bound a connection is closed unread.
        if alive.fetch_add(1, Ordering::SeqCst) >= relay::CONNECTIONS_MOST { continue }
        let (relay, heard) = (relay.clone(), heard.clone());
        let _ = std::thread::Builder::new().name("wisp-relay".into()).spawn(move || {
            let _place = place;
            one(stream, &relay, &*heard);
        });
    }
}

/// A connection's place among `CONNECTIONS_MOST`, given back when its thread ends, however it does.
struct Place(Arc<AtomicUsize>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A relay on this computer that stops when dropped: what the tests and the examples run.
pub struct Running {
    at: SocketAddr,
    relay: Arc<Relay>,
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// A relay listening on `address` (`127.0.0.1:0` for any free port), its requests told to `heard`.
pub fn start(address: &str, heard: Heard) -> Result<Running, String> {
    start_relay(address, Relay::new(), heard)
}

/// A relay that opens a room only with `key` (`Relay::keyed`), for the tests and the examples.
pub fn start_keyed(address: &str, key: &str, heard: Heard) -> Result<Running, String> {
    start_relay(address, Relay::keyed(key), heard)
}

/// A relay of long polls only, as one of a build before the socket (`Relay::long_polls_only`): for the tests of the
/// computer falling back to its long poll.
pub fn start_long_polls(address: &str, heard: Heard) -> Result<Running, String> {
    start_relay(address, Relay::new().long_polls_only(), heard)
}

/// The computer's own relay (step 5): on `address` (all interfaces, `0.0.0.0:4880`), opening only the rooms `only`
/// says are of its pairings (`Relay::only`).
pub fn start_own(address: &str, only: relay::Opens, heard: Heard) -> Result<Running, String> {
    start_relay(address, Relay::only(only), heard)
}

fn start_relay(address: &str, relay: Relay, heard: Heard) -> Result<Running, String> {
    let (listener, at) = bind(address)?;
    let (relay, stopped) = (Arc::new(relay), Arc::new(AtomicBool::new(false)));
    let thread = std::thread::Builder::new().name("wisp-relay-listen".into()).spawn({
        let (relay, stopped) = (relay.clone(), stopped.clone());
        move || serve_until(listener, relay, heard, &stopped)
    }).map_err(|e| e.to_string())?;
    Ok(Running { at, relay, stopped, thread: Some(thread) })
}

impl Running {
    /// Its address as this computer reaches it: one bound to all interfaces is reached on the loopback.
    pub fn url(&self) -> String {
        format!("http://{}", reached(self.at))
    }

    pub fn address(&self) -> SocketAddr {
        self.at
    }
}

impl Drop for Running {
    /// Nothing more is taken, and every room is gone, as when the process ends: a `GET` waiting is answered 404.
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.relay.close();
        let woken = TcpStream::connect_timeout(&reached(self.at), Duration::from_secs(1)).is_ok();
        if woken && let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

/// One connection: its head, its body if it is let in, the answer (perhaps after a wait), and the connection closed.
fn one(stream: TcpStream, relay: &Relay, heard: &dyn Fn(&str, &str, u16)) {
    let bounds = Bounds::default();
    let peer = stream.peer_addr().ok();
    let mut reader = BufReader::new(Timed { stream, idle: bounds.head, until: Instant::now() + bounds.head, gone: Arc::default() });
    let mut whole = false;
    let (method, path, response) = match read_head(&mut reader, peer) {
        Err(refused) => (String::new(), String::new(), refused),
        Ok((request, _, _)) if request.path.ends_with("/socket") && request.method == "GET" && request.upgrade => {
            if request.socket_key.trim().is_empty() {
                (request.method, request.path, said(400, "WebSocket 连接缺少 Sec-WebSocket-Key。"))
            } else {
                match relay.socket(&request) {
                    Ok(open) => return held(reader, open, &request, relay, heard),
                    Err(refused) => (request.method, request.path, refused),
                }
            }
        }
        Ok((mut request, length, asks)) => {
            let response = match relay.admit(&request, length) {
                Err(refused) => refused,
                Ok(()) => {
                    let timed = reader.get_mut();
                    (timed.idle, timed.until) = (bounds.idle, Instant::now() + allowance(bounds, length));
                    match read_body(&mut reader, length, asks) {
                        Ok(body) => {
                            (whole, request.body) = (true, body);
                            relay.handle(&request)
                        }
                        Err(refused) => refused,
                    }
                }
            };
            (request.method, request.path, response)
        }
    };
    if !method.is_empty() { heard(&method, &relay::logged_path(&path), response.status) }
    let mut timed = reader.into_inner();
    (timed.idle, timed.until) = (bounds.idle, Instant::now() + allowance(bounds, response.body.len()));
    let _ = write_response(&mut timed, &response);
    if !whole { linger(&mut timed) }
}

/// The request without its body, how long its body says it is, and whether its client waits to hear it may send it.
fn read_head(reader: &mut BufReader<Timed>, peer: Option<SocketAddr>) -> Result<(Request, usize, bool), Response> {
    let first = line(reader, LINE_MOST).ok().flatten().ok_or_else(|| said(400, "请求读不出来。"))?;
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string());
    if method.is_empty() || !target.starts_with('/') { return Err(said(400, "请求读不出来。")) }
    let (path, query) = target.split_once('?').map_or((target.clone(), String::new()), |(p, q)| (p.to_string(), q.to_string()));
    let mut request = Request { method, path, query, address: peer.map(|peer| peer.ip().to_string()).unwrap_or_default(), ..Default::default() };
    let behind_proxy = peer.is_some_and(|peer| peer.ip().is_loopback());
    let version_header = VERSION_HEADER.to_ascii_lowercase();
    let key_header = KEY_HEADER.to_ascii_lowercase();
    let (mut length, mut asks, mut seen) = (0usize, false, 0);
    let mut given: Vec<String> = vec![];
    while let Some((name, value)) = header(reader, &mut seen)? {
        if ["content-length", "authorization", "transfer-encoding", version_header.as_str(), key_header.as_str()].contains(&name.as_str()) {
            if given.contains(&name) { return Err(said(400, &format!("请求里的 {name} 给了两次。"))) }
            given.push(name.clone());
        }
        match name.as_str() {
            "content-length" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => length = value.parse().map_err(|_| said(413, "请求太大。"))?,
            "content-length" => return Err(said(400, "请求的长度读不出来。")),
            "transfer-encoding" => return Err(said(501, "中转服务器不收分块传送（Transfer-Encoding）的请求：请给出 Content-Length。")),
            "authorization" => request.token = value.split_once(' ').filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")).map_or("", |(_, token)| token).trim().to_string(),
            "expect" => asks = value.eq_ignore_ascii_case("100-continue"),
            "x-real-ip" if behind_proxy && !value.is_empty() => request.address = value,
            "upgrade" => request.upgrade = value.split(',').any(|word| word.trim().eq_ignore_ascii_case("websocket")),
            "sec-websocket-key" => request.socket_key = value,
            name if name == version_header => request.version = Some(value),
            name if name == key_header => request.key = Some(value),
            _ => {}
        }
    }
    Ok((request, length, asks))
}

/// How long a socket may say nothing before it is taken for gone: a client sends `ping` at least every 30 s.
const SOCKET_QUIET: Duration = Duration::from_secs(60);
/// The longest message a client sends on a socket: an acknowledgement or a ping.
const SAID_MOST: usize = 4096;

/// A socket, from its 101 to its end: this thread reads what the client says (acknowledgements, `ping`, a close) and
/// another pushes the frames as `Relay::push` gives them. Either ending ends both, and the relay is told once
/// (`Relay::closed`).
fn held(reader: BufReader<Timed>, open: relay::Socket, request: &Request, relay: &Relay, heard: &dyn Fn(&str, &str, u16)) {
    let early = reader.buffer().to_vec();
    let stream = reader.into_inner().stream;
    let twin = open.twin();
    let answer = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n{VERSION_HEADER}: {VERSION}\r\n\r\n", socket::accept_key(&request.socket_key));
    let ready = stream.set_read_timeout(Some(SOCKET_QUIET)).and_then(|_| stream.set_write_timeout(Some(Duration::from_secs(30)))).and_then(|_| stream.set_nodelay(true));
    let writer = match (ready, stream.try_clone()) {
        (Ok(()), Ok(writer)) => Arc::new(Mutex::new(writer)),
        _ => return relay.closed(&twin),
    };
    if send(&writer, answer.as_bytes()).is_err() { return relay.closed(&twin) }
    heard(&request.method, &relay::logged_path(&request.path), 101);
    std::thread::scope(|scope| {
        scope.spawn(|| pushing(open, relay, &writer));
        reading(&stream, early, &twin, relay, &writer);
        relay.closed(&twin);
        let _ = stream.shutdown(std::net::Shutdown::Both);
    });
}

/// The frames for the socket's side as they come, until it is to close (and says why) or a write fails.
fn pushing(mut open: relay::Socket, relay: &Relay, writer: &Mutex<TcpStream>) {
    loop {
        match relay.push(&mut open, Duration::from_secs(30)) {
            Pushed::Frames(frames) => {
                for frame in frames {
                    if send(writer, &socket::encode(&Message::Binary(frame), None)).is_err() { return relay.closed(&open) }
                }
            }
            Pushed::Quiet => {}
            // Its connection ended: the reader has said what it had to.
            Pushed::Close(socket::NORMAL) => return,
            Pushed::Close(code) => {
                let _ = send(writer, &socket::encode(&Message::Close(Some(code)), None));
                // The client answers the close, or the read ends at `SOCKET_QUIET`; either ends the reader.
                relay.closed(&open);
                return;
            }
        }
    }
}

/// What the client says, until it closes, breaks the protocol, says nothing for `SOCKET_QUIET`, or the connection ends.
fn reading(stream: &TcpStream, early: Vec<u8>, open: &relay::Socket, relay: &Relay, writer: &Mutex<TcpStream>) {
    let mut decoder = Decoder::new(SAID_MOST, true);
    decoder.push(&early);
    let mut buffer = [0u8; 4096];
    let mut stream = stream;
    loop {
        loop {
            match decoder.message() {
                Ok(None) => break,
                Ok(Some(Message::Text(text))) if text.trim() == "ping" => { let _ = send(writer, &socket::encode(&Message::Text("pong".into()), None)); }
                Ok(Some(Message::Text(text))) => if let Some(after) = relay::acknowledged(&text) { relay.acknowledge(open, after) },
                Ok(Some(Message::Ping(bytes))) => { let _ = send(writer, &socket::encode(&Message::Pong(bytes), None)); }
                Ok(Some(Message::Pong(_) | Message::Binary(_))) => {}
                Ok(Some(Message::Close(code))) => {
                    let _ = send(writer, &socket::encode(&Message::Close(Some(code.unwrap_or(socket::NORMAL))), None));
                    return;
                }
                Err(broken) => {
                    let _ = send(writer, &socket::encode(&Message::Close(Some(broken.code)), None));
                    return;
                }
            }
        }
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => decoder.push(&buffer[..read]),
        }
    }
}

/// Bytes written whole on a socket, one writer at a time.
fn send(writer: &Mutex<TcpStream>, bytes: &[u8]) -> std::io::Result<()> {
    let mut writer = writer.lock().unwrap_or_else(PoisonError::into_inner);
    writer.write_all(bytes)?;
    writer.flush()
}

fn said(status: u16, sentence: &str) -> Response {
    Response { status, content_type: "application/json; charset=utf-8", body: serde_json::json!({ "error": sentence }).to_string().into_bytes() }
}

fn write_response(stream: &mut impl Write, response: &Response) -> std::io::Result<()> {
    let reason = match response.status { 101 => "Switching Protocols", 200 => "OK", 204 => "No Content", 400 => "Bad Request", 401 => "Unauthorized", 404 => "Not Found", 405 => "Method Not Allowed", 408 => "Request Timeout", 413 => "Content Too Large", 426 => "Upgrade Required", 429 => "Too Many Requests", 431 => "Request Header Fields Too Large", 501 => "Not Implemented", 503 => "Service Unavailable", _ => "Error" };
    let mut head = format!("HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\n{VERSION_HEADER}: {VERSION}\r\nConnection: close\r\n", response.status, response.body.len());
    if !response.body.is_empty() { head += &format!("Content-Type: {}\r\n", response.content_type) }
    if let Some(wait) = retry_after(response.status, &response.body) { head += &format!("Retry-After: {wait}\r\n") }
    stream.write_all(format!("{head}\r\n").as_bytes())?;
    stream.write_all(&response.body)?;
    stream.flush()
}

/// The seconds a refusal for lack of room says to wait.
fn retry_after(status: u16, body: &[u8]) -> Option<u64> {
    if status != 429 && status != 503 { return None }
    serde_json::from_slice::<serde_json::Value>(body).ok()?["retryAfter"].as_u64()
}

// ---- the way to a relay

/// Why a request to the relay was not answered as asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// The room is not there (404): the relay was restarted, or the pairing ended. Opened again, it goes on.
    Gone,
    /// Refused for lack of room (429, 503): asked again after this long.
    Later(Duration),
    /// Refused for good (a token not the room's, another version, a frame too long): the relay's sentence.
    Refused(String),
    /// Not reached, or no answer: asked again after a while (`Backoff`).
    Away(String),
    /// A room not opened for want of the relay's key (401, `code` `key`): the relay's sentence. A phone waits for the
    /// computer to open it; the computer's key is not the relay's.
    Unopened(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Gone => write!(f, "中转服务器上没有这个房间。"),
            Trouble::Later(wait) => write!(f, "中转服务器正忙，{} 秒后再试。", wait.as_secs()),
            Trouble::Refused(said) => write!(f, "{said}"),
            Trouble::Away(why) => write!(f, "连不上中转服务器：{why}"),
            Trouble::Unopened(said) => write!(f, "{said}"),
        }
    }
}

/// One room of a relay, as either side reaches it: the relay's address, the room and its token. Through the proxy the
/// app's settings name (`set_proxy`), as every request of the app goes.
#[derive(Clone)]
pub struct Client {
    base: String,
    room: String,
    token: String,
    /// The relay's key, sent with a `PUT` (the computer's side only).
    key: Option<String>,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(relay: &str, room: &str, token: &str) -> Result<Client, String> {
        // A fetch waits up to `WAIT_MOST` for its answer; the most a frame or an answer carries goes across in far less.
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(relay::WAIT_MOST + 60)))
            .user_agent(crate::USER_AGENT)
            .proxy(proxy_of(relay)?)
            .build()
            .into();
        Ok(Client { base: relay.trim().trim_end_matches('/').to_string(), room: room.to_string(), token: token.to_string(), key: None, agent })
    }

    /// The computer's end of a room on a relay set up with a key: the key goes with every `PUT`. An empty key is none.
    pub fn with_key(mut self, key: &str) -> Client {
        self.key = (!key.trim().is_empty()).then(|| key.trim().to_string());
        self
    }

    fn url(&self, side: Option<Side>) -> String {
        match side {
            Some(side) => format!("{}/v1/rooms/{}/{}", self.base, self.room, side.name()),
            None => format!("{}/v1/rooms/{}", self.base, self.room),
        }
    }

    /// The status and body of an answer, a status that is not a success read as trouble.
    fn read(&self, answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(u16, Vec<u8>), Trouble> {
        let mut response = answer.map_err(|e| Trouble::Away(e.to_string()))?;
        let status = response.status().as_u16();
        let header_wait = response.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        let body = response.body_mut().with_config().limit((relay::ANSWER_MOST + relay::FRAME_MOST) as u64).read_to_vec().map_err(|e| Trouble::Away(e.to_string()))?;
        match status {
            200..=299 => Ok((status, body)),
            404 => Err(Trouble::Gone),
            429 | 503 => Err(Trouble::Later(Duration::from_secs(retry_after(status, &body).or(header_wait).unwrap_or(relay::RETRY_SECS)))),
            // What a proxy in front says when the relay behind it is down.
            502 | 504 => Err(Trouble::Away(format!("HTTP {status}"))),
            _ => {
                let said: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
                let sentence = said["error"].as_str().map_or_else(|| format!("中转服务器答 HTTP {status}。"), String::from);
                Err(if status == 401 && said["code"] == relay::KEY_CODE { Trouble::Unopened(sentence) } else { Trouble::Refused(sentence) })
            }
        }
    }

    /// Open the room, or check that the token is its.
    pub fn open(&self) -> Result<(), Trouble> {
        let mut put = self.agent.put(self.url(None)).header("Authorization", format!("Bearer {}", self.token)).header(VERSION_HEADER, VERSION.to_string());
        if let Some(key) = &self.key { put = put.header(KEY_HEADER, key) }
        self.read(put.send_empty()).map(|_| ())
    }

    /// One sealed frame for `to`; its sequence number.
    pub fn post(&self, to: Side, sealed: &[u8]) -> Result<u64, Trouble> {
        let answer = self.agent.post(self.url(Some(to))).header("Authorization", format!("Bearer {}", self.token)).header(VERSION_HEADER, VERSION.to_string()).header("Content-Type", "application/octet-stream").send(sealed);
        let (_, body) = self.read(answer)?;
        Ok(serde_json::from_slice::<serde_json::Value>(&body).ok().and_then(|v| v["seq"].as_u64()).unwrap_or(0))
    }

    /// The frames for `side` after `after`, waiting up to `wait` seconds for one; none when none came.
    pub fn fetch(&self, side: Side, after: u64, wait: u64) -> Result<Vec<(u64, Vec<u8>)>, Trouble> {
        let answer = self.agent.get(format!("{}?after={after}&wait={wait}", self.url(Some(side)))).header("Authorization", format!("Bearer {}", self.token)).header(VERSION_HEADER, VERSION.to_string()).call();
        let (status, body) = self.read(answer)?;
        if status == 204 { return Ok(vec![]) }
        relay::frames(&body).ok_or_else(|| Trouble::Away("中转服务器的回答读不出来。".into()))
    }

    /// Whether the relay offers a socket for the side that waits (`GET /` says `"socket": true`). Not reached or not
    /// read: no.
    pub fn offers_socket(&self) -> bool {
        let answer = self.agent.get(format!("{}/", self.base)).config().timeout_global(Some(Duration::from_secs(15))).build().call();
        self.read(answer).ok().and_then(|(_, body)| serde_json::from_slice::<serde_json::Value>(&body).ok()).is_some_and(|said| relay::offers_socket(&said))
    }

    /// A socket on the room for `side`, pushed the frames after `after` (`docs/dev/mobile.md`, "A socket for the side
    /// that waits"), through the proxy a request to the relay takes where that proxy can carry it.
    pub fn socket(&self, side: Side, after: u64) -> Result<crate::socket::Socket, crate::socket::Refused> {
        let proxy = proxy_of(&self.base).map_err(crate::socket::Refused::Fallback)?;
        crate::socket::open(&self.base, &format!("/v1/rooms/{}/{}/socket?after={after}", self.room, side.name()), &self.token, proxy)
    }

    /// How many seconds ago each side was seen: the desk's, the phone's.
    pub fn seen(&self) -> Result<(Option<u64>, Option<u64>), Trouble> {
        let answer = self.agent.get(self.url(None)).header("Authorization", format!("Bearer {}", self.token)).header(VERSION_HEADER, VERSION.to_string()).call();
        let (_, body) = self.read(answer)?;
        let seen: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        Ok((seen["desk"].as_u64(), seen["phone"].as_u64()))
    }

    /// The room and what waits in it, gone.
    pub fn delete(&self) -> Result<(), Trouble> {
        let answer = self.agent.delete(self.url(None)).header("Authorization", format!("Bearer {}", self.token)).header(VERSION_HEADER, VERSION.to_string()).call();
        match self.read(answer) {
            Ok(_) | Err(Trouble::Gone) => Ok(()),
            Err(trouble) => Err(trouble),
        }
    }
}

/// Where a listener bound to `at` is reached from this computer: the loopback for one bound to all interfaces.
fn reached(at: SocketAddr) -> SocketAddr {
    match at.ip() {
        std::net::IpAddr::V4(ip) if ip.is_unspecified() => SocketAddr::from(([127, 0, 0, 1], at.port())),
        std::net::IpAddr::V6(ip) if ip.is_unspecified() => SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, at.port())),
        _ => at,
    }
}

/// The proxy a request to `relay` takes: the settings' one, but none for a relay on the local network
/// (`remote::nearby`), which a proxy out to the internet cannot reach.
fn proxy_of(relay: &str) -> Result<Option<ureq::Proxy>, String> {
    crate::proxy_for(if wisp_core::remote::nearby(wisp_core::remote::host_of(relay.trim())) { "direct" } else { "" })
}

/// The host a phone on the local network reaches this computer by: its local host name with `.local` (macOS's
/// 本地主机名, which Bonjour answers), else its address on the network it goes out by, else the loopback.
pub fn near_host() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(output) = std::process::Command::new("scutil").args(["--get", "LocalHostName"]).output() {
        let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if output.status.success() && !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return format!("{name}.local") }
    }
    near_address().map_or_else(|| "127.0.0.1".to_string(), |ip| ip.to_string())
}

/// The computer's own relay `near` by its address on the network rather than its `.local` name, for a phone that
/// cannot look such a name up (Android asks no Bonjour, so `xxx.local` is no host to it); `None` when `near` is not
/// by a `.local` name or the computer has no address on a network. Asked anew each time: the address may change
/// while the name stays.
pub fn near_by_address(near: &str) -> Option<String> {
    let rest = near.trim().strip_prefix("http://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = authority.rsplit_once(':').map_or((authority, None), |(host, port)| (host, Some(port)));
    if !host.to_ascii_lowercase().ends_with(".local") { return None }
    let ip = match near_address()? { std::net::IpAddr::V4(ip) => ip.to_string(), std::net::IpAddr::V6(ip) => format!("[{ip}]") };
    Some(port.map_or_else(|| format!("http://{ip}"), |port| format!("http://{ip}:{port}")))
}

/// This computer's address on the network it goes out by: the one a socket is given toward a far address, with
/// nothing sent (UDP only connects in name).
pub fn near_address() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// Why `greet` found no relay of ours to use at an address.
#[derive(Clone, Debug, PartialEq)]
pub enum Greet {
    /// Not reached: the network's sentence (`network_error`).
    Unreached(String),
    /// Something answered that is not a relay of Wisp Study: its HTTP status.
    NotRelay(u16),
    /// A relay of Wisp Study speaking another version of the protocol (0: it did not say which).
    Version(u64),
    /// A relay set up with a key, and none given.
    KeyWanted,
    /// A relay set up with a key that refused the one given: its sentence.
    KeyRefused(String),
}

impl std::fmt::Display for Greet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Greet::Unreached(why) => f.write_str(why),
            Greet::NotRelay(status) => write!(f, "那里答话的不是 Wisp Study 的中转服务器，答的是 HTTP {status}。"),
            Greet::Version(version) => write!(f, "那里是协议第 {version} 版的中转服务器，这个版本的 Wisp Study 说的是第 {VERSION} 版。"),
            Greet::KeyWanted => f.write_str("这个中转服务器要密钥才能用。"),
            Greet::KeyRefused(said) => f.write_str(said),
        }
    }
}

/// Whether a relay of Wisp Study this build can use answers at `relay` (`GET /`, which needs no room and no token),
/// the way every request of the app goes (through the proxy of the settings), and if not, why. `Ok(true)`: it opens a
/// room only with its key (`"key": true`).
pub fn greet(relay: &str) -> Result<bool, Greet> {
    greet_within(relay, Duration::from_secs(20))
}

/// Whether the computer can use `relay` with `key` (empty: none): greeted, and on a relay set up with a key, the key
/// tried by opening a room of its own and deleting it at once. That opening counts against what an address may open
/// in an hour (`relay::OPENED_AN_HOUR`), so it is asked when the person takes the relay, not every while. `Ok(false)`:
/// the relay wants no key, and none is to be kept for it (a key of another relay is not sent to this one).
pub fn greet_with_key(relay: &str, key: &str) -> Result<bool, Greet> {
    if !greet(relay)? { return Ok(false) }
    if key.trim().is_empty() { return Err(Greet::KeyWanted) }
    let mut drawn = [0u8; 32];
    getrandom::fill(&mut drawn).map_err(|err| Greet::Unreached(err.to_string()))?;
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let (room, token) = (hex(&drawn[..16]), hex(&drawn[16..]));
    let client = Client::new(relay, &room, &token).map_err(Greet::Unreached)?.with_key(key);
    match client.open() {
        Ok(()) => {
            let _ = client.delete();
            Ok(true)
        }
        Err(Trouble::Unopened(said)) => Err(Greet::KeyRefused(said)),
        Err(Trouble::Away(why)) => Err(Greet::Unreached(why)),
        // Busy or refused for something else: the key was not what was wrong.
        Err(_) => Ok(true),
    }
}

/// `greet`, given up after `within`: how a phone tells whether the computer's own relay is near (1.5 s).
pub fn greet_within(relay: &str, within: Duration) -> Result<bool, Greet> {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).timeout_connect(Some(within.min(Duration::from_secs(10)))).timeout_global(Some(within)).user_agent(crate::USER_AGENT).proxy(proxy_of(relay).map_err(Greet::Unreached)?).build().into();
    let base = relay.trim().trim_end_matches('/');
    let mut response = agent.get(format!("{base}/")).call().map_err(|err| Greet::Unreached(crate::network_error(err)))?;
    let status = response.status().as_u16();
    let said: serde_json::Value = response.body_mut().with_config().limit(64 << 10).read_json().unwrap_or_default();
    match relay::greeting(status, &said) {
        relay::Greeting::Relay => Ok(false),
        relay::Greeting::Keyed => Ok(true),
        relay::Greeting::Version(version) => Err(Greet::Version(version)),
        relay::Greeting::Other(status) => Err(Greet::NotRelay(status)),
    }
}

/// How long to wait before asking a relay that was not there again: 1 s, doubling to a minute.
#[derive(Clone, Debug)]
pub struct Backoff(Duration);

impl Default for Backoff {
    fn default() -> Backoff {
        Backoff(Duration::from_secs(1))
    }
}

impl Backoff {
    pub const FIRST: Duration = Duration::from_secs(1);
    pub const MOST: Duration = Duration::from_secs(60);

    /// The wait now, the next one twice as long.
    pub fn wait(&mut self) -> Duration {
        let now = self.0;
        self.0 = (self.0 * 2).min(Backoff::MOST);
        now
    }

    /// Reached again: the next wait is the first.
    pub fn reset(&mut self) {
        self.0 = Backoff::FIRST;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::sync::Mutex;

    const ROOM: &str = "c0f8f4254a33d9dc063213430bb29ff7";

    fn running() -> (Running, Arc<Mutex<Vec<String>>>) {
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = heard.clone();
        let relay = start("127.0.0.1:0", Arc::new(move |method: &str, path: &str, status: u16| log.lock().unwrap().push(format!("{method} {path} {status}")))).unwrap();
        (relay, heard)
    }

    #[test]
    fn two_sides_pass_frames_over_http() {
        let (relay, heard) = running();
        let (desk, phone) = (Client::new(&relay.url(), ROOM, "secret-token").unwrap(), Client::new(&relay.url(), ROOM, "secret-token").unwrap());
        assert_eq!(phone.fetch(Side::Phone, 0, 0), Err(Trouble::Gone));
        desk.open().unwrap();
        phone.open().unwrap();
        // The desk waits; the phone's frame ends the wait.
        let waiting = std::thread::spawn(move || desk.fetch(Side::Desk, 0, 10));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(phone.seen().unwrap().0, Some(0));
        let seq = phone.post(Side::Desk, b"sealed").unwrap();
        let got = waiting.join().unwrap().unwrap();
        assert_eq!(got, vec![(seq, b"sealed".to_vec())]);
        // Another token is refused with the relay's sentence; a frame too long before it is sent whole.
        let stranger = Client::new(&relay.url(), ROOM, "another").unwrap();
        assert!(matches!(stranger.open(), Err(Trouble::Refused(said)) if said.contains("令牌")));
        assert!(matches!(phone.post(Side::Desk, &vec![0; relay::FRAME_MOST + 1]), Err(Trouble::Refused(_)) | Err(Trouble::Away(_))));
        phone.delete().unwrap();
        assert_eq!(phone.fetch(Side::Phone, 0, 0), Err(Trouble::Gone));
        // The log has no token and no whole room.
        let heard = heard.lock().unwrap().join("\n");
        assert!(heard.contains("POST /v1/rooms/c0f8f4…/desk 200"), "{heard}");
        assert!(!heard.contains("secret-token") && !heard.contains(ROOM));
    }

    #[test]
    fn a_local_name_is_given_by_address_too() {
        // Only a `.local` name has an address beside it; an address is one already.
        for already in ["http://192.168.1.20:4880", "http://[fe80::1]:4880", "https://relay.example.org", "http://desk.lan:4880"] { assert_eq!(near_by_address(already), None, "{already}") }
        // On a machine with no network there is no address to give; otherwise the port is kept.
        if let Some(ip) = near_address() {
            let by = near_by_address("http://Desk-Mac.local:4880/").unwrap();
            assert!(by.starts_with("http://") && by.ends_with(":4880") && !by.contains(".local") && by.contains(&ip.to_string()), "{by}");
        }
    }

    #[test]
    fn a_request_of_another_version_is_told_so() {
        let (relay, _) = running();
        let mut stream = TcpStream::connect(relay.address()).unwrap();
        stream.write_all(format!("PUT /v1/rooms/{ROOM} HTTP/1.1\r\nAuthorization: Bearer t\r\nWisp-Relay: 2\r\n\r\n").as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 426") && answer.contains("Wisp-Relay: 1"), "{answer}");
    }

    #[test]
    fn a_wait_ends_when_the_relay_stops() {
        let (relay, _) = running();
        let desk = Client::new(&relay.url(), ROOM, "t").unwrap();
        desk.open().unwrap();
        let started = Instant::now();
        let waiting = std::thread::spawn(move || desk.fetch(Side::Desk, 0, 20));
        std::thread::sleep(Duration::from_millis(300));
        drop(relay);
        assert_eq!(waiting.join().unwrap(), Err(Trouble::Gone));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_relay_is_greeted_and_a_gone_one_said_to_be() {
        let (relay, _) = running();
        let url = relay.url();
        assert_eq!(greet(&format!("{url}/")), Ok(false));
        drop(relay);
        assert!(matches!(greet(&url), Err(Greet::Unreached(why)) if why.starts_with("网络请求失败")));
    }

    /// A server on a free port that answers every request with `status` and `body`, as a web server or another
    /// version's relay would.
    fn answering(status: u16, body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut head = [0u8; 1024];
                let _ = stream.read(&mut head);
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        format!("http://{at}")
    }

    #[test]
    fn an_address_that_answers_is_told_apart_from_a_relay_of_ours() {
        assert_eq!(greet(&answering(200, "<html>hello</html>")), Err(Greet::NotRelay(200)));
        assert_eq!(greet(&answering(404, "")), Err(Greet::NotRelay(404)));
        assert_eq!(greet(&answering(200, r#"{"relay":"wisp-study","version":99}"#)), Err(Greet::Version(99)));
    }

    #[test]
    fn backoff_doubles_to_a_minute() {
        let mut backoff = Backoff::default();
        let waits: Vec<u64> = (0..8).map(|_| backoff.wait().as_secs()).collect();
        assert_eq!(waits, vec![1, 2, 4, 8, 16, 32, 60, 60]);
        backoff.reset();
        assert_eq!(backoff.wait(), Backoff::FIRST);
    }
}
