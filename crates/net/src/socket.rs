//! The computer's socket to a relay (`docs/dev/mobile.md`, "A socket for the side that waits"): the WebSocket it waits
//! on instead of long polls, where the relay offers one. ureq makes no upgrades, so the connection is made here: to the
//! relay, or through the proxy of the settings where that proxy can carry it (HTTP CONNECT, SOCKS5 and SOCKS5h, with a
//! user and a password or without), then TLS as ureq does it (rustls on ring, the roots of `webpki-roots`), then the
//! handshake and the frames of `wisp_core::socket`. Where the proxy is of another kind (an HTTPS proxy, SOCKS4) or does
//! not let the connection through, the upgrade is `Refused::Fallback` and the computer long-polls as before.

use crate::relay::Trouble;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use wisp_core::relay::{self, VERSION, VERSION_HEADER};
use wisp_core::socket::{self as ws, Decoder, Message};

/// How long making the connection, the proxy's part and the handshake may each take.
const CONNECTING: Duration = Duration::from_secs(15);
/// A read waits this long before the caller is given the turn (to see whether it is to stop, to ping).
const TICK: Duration = Duration::from_secs(1);
/// A `ping` this often, at most the 30 s the wire asks for.
pub const PING_EVERY: Duration = Duration::from_secs(25);
/// No message within this long of a `ping`: the connection is dead.
pub const PONG_WITHIN: Duration = Duration::from_secs(10);
/// The longest head a relay or a proxy answers with, and the longest body of a refusal read.
const HEAD_MOST: usize = 16 << 10;

/// Why no socket was opened.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// Refused as a `GET` of frames would be (401, 404, 426, 429, 503), or not reached: the same trouble, met the same way.
    Trouble(Trouble),
    /// No 101 for another reason (a proxy that does not pass WebSockets or is of a kind not spoken here, a relay that
    /// does not know the path): long polls instead. The reason, for the log.
    Fallback(String),
}

/// How a socket ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    /// The relay closed it, with its code if it gave one (`socket::GONE`, `socket::REPLACED`, …).
    Closed(Option<u16>),
    /// The connection broke, or went quiet past `PONG_WITHIN`: the reason.
    Dead(String),
}

/// A connection to the relay, in plain text or in TLS.
enum Conn {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Conn {
    fn tcp(&self) -> &TcpStream {
        match self {
            Conn::Plain(tcp) => tcp,
            Conn::Tls(tls) => tls.get_ref(),
        }
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(tcp) => tcp.read(buf),
            Conn::Tls(tls) => tls.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(tcp) => tcp.write(buf),
            Conn::Tls(tls) => tls.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Conn::Plain(tcp) => tcp.flush(),
            Conn::Tls(tls) => tls.flush(),
        }
    }
}

/// A socket open on a side of a room.
pub struct Socket {
    conn: Conn,
    decoder: Decoder,
    /// When the last `ping` went, and whether it is still unanswered (no message since).
    pinged: Instant,
    unanswered: bool,
}

/// Where a relay's address leads: TLS or not, the host, the port, the path before `/v1`.
struct Place {
    tls: bool,
    host: String,
    port: u16,
    base_path: String,
}

fn place(base: &str) -> Result<Place, String> {
    let (tls, rest) = if let Some(rest) = base.strip_prefix("https://") { (true, rest) } else if let Some(rest) = base.strip_prefix("http://") { (false, rest) } else { return Err(format!("中转服务器的地址读不出来：{base}")) };
    let (authority, path) = rest.split_once('/').map_or((rest, String::new()), |(authority, path)| (authority, format!("/{}", path.trim_end_matches('/'))));
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (host, after) = v6.split_once(']').ok_or_else(|| format!("中转服务器的地址读不出来：{base}"))?;
            (host.to_string(), after.strip_prefix(':').map(str::parse).transpose().map_err(|_| format!("端口读不出来：{base}"))?)
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port.parse().map_err(|_| format!("端口读不出来：{base}"))?)),
            None => (authority.to_string(), None),
        },
    };
    if host.is_empty() { return Err(format!("中转服务器的地址读不出来：{base}")) }
    Ok(Place { tls, port: port.unwrap_or(if tls { 443 } else { 80 }), host, base_path: path })
}

impl Place {
    /// `host:port` as a `Host` header and a `CONNECT` name it.
    fn authority(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        format!("{host}:{}", self.port)
    }
}

fn first_address(host: &str, port: u16) -> Result<Vec<SocketAddr>, Trouble> {
    let addresses: Vec<SocketAddr> = (host, port).to_socket_addrs().map_err(|e| Trouble::Away(format!("{}：{e}", crate::NO_SUCH_HOST)))?.collect();
    if addresses.is_empty() { return Err(Trouble::Away(crate::NO_SUCH_HOST.to_string())) }
    Ok(addresses)
}

fn connect(host: &str, port: u16) -> Result<TcpStream, Trouble> {
    let mut last = String::new();
    for address in first_address(host, port)? {
        match TcpStream::connect_timeout(&address, CONNECTING) {
            Ok(tcp) => return Ok(tcp),
            Err(e) => last = e.to_string(),
        }
    }
    Err(Trouble::Away(last))
}

/// The bytes of a head read up to its end, with what came after it.
fn read_head(stream: &mut impl Read) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    let mut bytes = vec![];
    let mut buffer = [0u8; 1024];
    loop {
        if let Some((status, headers, used)) = ws::response_head(&bytes) { return Ok((status, headers, bytes[used..].to_vec())) }
        if bytes.len() > HEAD_MOST { return Err("回答的头太长。".into()) }
        match stream.read(&mut buffer) {
            Ok(0) => return Err("连接在回答之前断了。".into()),
            Ok(read) => bytes.extend_from_slice(&buffer[..read]),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Through an HTTP proxy: `CONNECT`, and a 200.
fn through_http(proxy: &ureq::Proxy, to: &Place) -> Result<TcpStream, Refused> {
    let mut tcp = connect(proxy.host(), proxy.port()).map_err(Refused::Trouble)?;
    tcp.set_read_timeout(Some(CONNECTING)).and_then(|_| tcp.set_write_timeout(Some(CONNECTING))).map_err(|e| Refused::Trouble(Trouble::Away(e.to_string())))?;
    let mut ask = format!("CONNECT {0} HTTP/1.1\r\nHost: {0}\r\n", to.authority());
    if let Some(user) = proxy.username() {
        ask += &format!("Proxy-Authorization: Basic {}\r\n", wisp_core::ai::base64(format!("{user}:{}", proxy.password().unwrap_or_default()).as_bytes()));
    }
    tcp.write_all(format!("{ask}\r\n").as_bytes()).map_err(|e| Refused::Trouble(Trouble::Away(e.to_string())))?;
    let (status, _, after) = read_head(&mut tcp).map_err(|why| Refused::Trouble(Trouble::Away(why)))?;
    if status != 200 { return Err(Refused::Fallback(format!("代理不让 WebSocket 过去（CONNECT 答 HTTP {status}）"))) }
    if !after.is_empty() { return Err(Refused::Fallback("代理在 CONNECT 之后多答了东西".into())) }
    Ok(tcp)
}

/// Through a SOCKS5 proxy (RFC 1928, a user and a password by RFC 1929): the name to the proxy for SOCKS5h, an address
/// found here for SOCKS5.
fn through_socks5(proxy: &ureq::Proxy, to: &Place, by_name: bool) -> Result<TcpStream, Refused> {
    let away = |why: String| Refused::Trouble(Trouble::Away(why));
    let mut tcp = connect(proxy.host(), proxy.port()).map_err(Refused::Trouble)?;
    tcp.set_read_timeout(Some(CONNECTING)).and_then(|_| tcp.set_write_timeout(Some(CONNECTING))).map_err(|e| away(e.to_string()))?;
    let user = proxy.username().map(|user| (user.to_string(), proxy.password().unwrap_or_default().to_string()));
    tcp.write_all(if user.is_some() { &[5, 1, 2] } else { &[5, 1, 0] }).map_err(|e| away(e.to_string()))?;
    let mut chose = [0u8; 2];
    tcp.read_exact(&mut chose).map_err(|e| away(e.to_string()))?;
    match (chose, &user) {
        ([5, 0], None) => {}
        ([5, 2], Some((user, password))) if user.len() < 256 && password.len() < 256 => {
            let mut ask = vec![1, user.len() as u8];
            ask.extend_from_slice(user.as_bytes());
            ask.push(password.len() as u8);
            ask.extend_from_slice(password.as_bytes());
            tcp.write_all(&ask).map_err(|e| away(e.to_string()))?;
            let mut said = [0u8; 2];
            tcp.read_exact(&mut said).map_err(|e| away(e.to_string()))?;
            if said[1] != 0 { return Err(away("SOCKS 代理没有接受用户名和密码。".into())) }
        }
        _ => return Err(Refused::Fallback("SOCKS 代理要的登录方式这里不会".into())),
    }
    let mut ask = vec![5, 1, 0];
    if by_name {
        ask.push(3);
        ask.push(to.host.len().min(255) as u8);
        ask.extend_from_slice(&to.host.as_bytes()[..to.host.len().min(255)]);
    } else {
        match first_address(&to.host, to.port).map_err(Refused::Trouble)?[0] {
            SocketAddr::V4(v4) => {
                ask.push(1);
                ask.extend_from_slice(&v4.ip().octets());
            }
            SocketAddr::V6(v6) => {
                ask.push(4);
                ask.extend_from_slice(&v6.ip().octets());
            }
        }
    }
    ask.extend_from_slice(&to.port.to_be_bytes());
    tcp.write_all(&ask).map_err(|e| away(e.to_string()))?;
    let mut said = [0u8; 4];
    tcp.read_exact(&mut said).map_err(|e| away(e.to_string()))?;
    if said[1] != 0 { return Err(away(format!("SOCKS 代理没有连上中转服务器（答 {}）。", said[1]))) }
    let rest = match said[3] {
        1 => 4 + 2,
        4 => 16 + 2,
        3 => {
            let mut length = [0u8; 1];
            tcp.read_exact(&mut length).map_err(|e| away(e.to_string()))?;
            length[0] as usize + 2
        }
        _ => return Err(away("SOCKS 代理的回答读不出来。".into())),
    };
    let mut bound = vec![0u8; rest];
    tcp.read_exact(&mut bound).map_err(|e| away(e.to_string()))?;
    Ok(tcp)
}

/// TLS as ureq makes it: rustls on ring, the roots of `webpki-roots`.
fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map(|builder| builder.with_root_certificates(roots.clone()).with_no_client_auth())
            .unwrap_or_else(|_| rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth());
        Arc::new(config)
    }).clone()
}

/// Open a socket on `path_query` (`/v1/rooms/<room>/<side>/socket?after=<n>`) of the relay at `base`, with the room's
/// token, through `proxy` (the one a request to the relay takes; `None` for none).
pub fn open(base: &str, path_query: &str, token: &str, proxy: Option<ureq::Proxy>) -> Result<Socket, Refused> {
    let to = place(base.trim().trim_end_matches('/')).map_err(Refused::Fallback)?;
    let proxy = proxy.filter(|proxy| {
        let uri: Result<ureq::http::Uri, _> = base.trim().parse();
        !uri.is_ok_and(|uri| proxy.is_no_proxy(&uri))
    });
    let tcp = match &proxy {
        None => connect(&to.host, to.port).map_err(Refused::Trouble)?,
        Some(proxy) => match proxy.protocol() {
            ureq::ProxyProtocol::Http => through_http(proxy, &to)?,
            ureq::ProxyProtocol::Socks5 => through_socks5(proxy, &to, false)?,
            ureq::ProxyProtocol::Socks5h => through_socks5(proxy, &to, true)?,
            other => return Err(Refused::Fallback(format!("这种代理（{other:?}）这里不能转 WebSocket"))),
        },
    };
    let away = |e: std::io::Error| Refused::Trouble(Trouble::Away(e.to_string()));
    tcp.set_read_timeout(Some(CONNECTING)).and_then(|_| tcp.set_write_timeout(Some(CONNECTING))).and_then(|_| tcp.set_nodelay(true)).map_err(away)?;
    let mut conn = if to.tls {
        let name = rustls::pki_types::ServerName::try_from(to.host.clone()).map_err(|e| Refused::Trouble(Trouble::Away(e.to_string())))?;
        let client = rustls::ClientConnection::new(tls_config(), name).map_err(|e| Refused::Trouble(Trouble::Away(e.to_string())))?;
        Conn::Tls(Box::new(rustls::StreamOwned::new(client, tcp)))
    } else {
        Conn::Plain(tcp)
    };
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|e| Refused::Trouble(Trouble::Away(e.to_string())))?;
    let key = wisp_core::ai::base64(&nonce);
    let ask = format!(
        "GET {}{path_query} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n{VERSION_HEADER}: {VERSION}\r\nAuthorization: Bearer {token}\r\nUser-Agent: {}\r\n\r\n",
        to.base_path, if to.port == if to.tls { 443 } else { 80 } { to.host.clone() } else { to.authority() }, crate::USER_AGENT,
    );
    conn.write_all(ask.as_bytes()).and_then(|_| conn.flush()).map_err(away)?;
    let (status, headers, after) = read_head(&mut conn).map_err(|why| Refused::Trouble(Trouble::Away(why)))?;
    let header = |name: &str| headers.iter().find(|(given, _)| given == name).map(|(_, value)| value.as_str());
    if status != 101 { return Err(refusal(status, header("content-length"), after, &mut conn)) }
    if header("sec-websocket-accept") != Some(ws::accept_key(&key).as_str()) { return Err(Refused::Fallback("101 的 Sec-WebSocket-Accept 不对：中间有东西改了连接".into())) }
    conn.tcp().set_read_timeout(Some(TICK)).and_then(|_| conn.tcp().set_write_timeout(Some(Duration::from_secs(30)))).map_err(away)?;
    let mut decoder = Decoder::new(relay::FRAME_MOST + relay::ANSWER_MOST + 64, false);
    decoder.push(&after);
    Ok(Socket { conn, decoder, pinged: Instant::now(), unanswered: false })
}

/// An upgrade answered without 101: as a `GET` of frames would have been, or a reason to long-poll (point 9).
fn refusal(status: u16, length: Option<&str>, mut body: Vec<u8>, conn: &mut Conn) -> Refused {
    let length = length.and_then(|length| length.trim().parse::<usize>().ok()).unwrap_or(0).min(HEAD_MOST);
    let mut buffer = [0u8; 1024];
    while body.len() < length {
        match conn.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => body.extend_from_slice(&buffer[..read]),
        }
    }
    let said: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let sentence = said["error"].as_str().map_or_else(|| format!("中转服务器答 HTTP {status}。"), String::from);
    match status {
        // A 404 of our relay is the room gone; one of something else (a relay of a build before the socket, a proxy) is
        // no socket here.
        404 if said["error"].is_string() && !sentence.contains("没有这个地址") => Refused::Trouble(Trouble::Gone),
        401 => Refused::Trouble(if said["code"] == relay::KEY_CODE { Trouble::Unopened(sentence) } else { Trouble::Refused(sentence) }),
        426 => Refused::Trouble(Trouble::Refused(sentence)),
        429 | 503 if said["retryAfter"].is_u64() => Refused::Trouble(Trouble::Later(Duration::from_secs(said["retryAfter"].as_u64().unwrap_or(relay::RETRY_SECS)))),
        _ => Refused::Fallback(format!("升级成 WebSocket 时答的是 HTTP {status}")),
    }
}

impl Socket {
    /// The frames pushed since the last call, waiting at most about a second for some: none when none came. A `ping`
    /// goes every `PING_EVERY`, a protocol ping is answered, and no message within `PONG_WITHIN` of a `ping` is the
    /// connection dead.
    pub fn frames(&mut self) -> Result<Vec<(u64, Vec<u8>)>, Ended> {
        let mut buffer = [0u8; 16 << 10];
        let mut read_once = false;
        loop {
            loop {
                let message = self.decoder.message().map_err(|broken| {
                    let _ = self.send(&Message::Close(Some(broken.code)));
                    Ended::Dead(broken.why.into())
                })?;
                let Some(message) = message else { break };
                self.unanswered = false;
                match message {
                    Message::Binary(bytes) => return relay::frames(&bytes).ok_or_else(|| Ended::Dead("中转服务器推来的帧读不出来。".into())),
                    Message::Ping(bytes) => self.send(&Message::Pong(bytes))?,
                    Message::Text(_) | Message::Pong(_) => {}
                    Message::Close(code) => {
                        let _ = self.send(&Message::Close(code.or(Some(ws::NORMAL))));
                        return Err(Ended::Closed(code));
                    }
                }
            }
            if self.unanswered && self.pinged.elapsed() >= PONG_WITHIN { return Err(Ended::Dead(format!("中转服务器 {} 秒没有回答 ping。", PONG_WITHIN.as_secs()))) }
            if !self.unanswered && self.pinged.elapsed() >= PING_EVERY {
                self.send(&Message::Text("ping".into()))?;
                (self.pinged, self.unanswered) = (Instant::now(), true);
            }
            if read_once { return Ok(vec![]) }
            read_once = true;
            match self.conn.read(&mut buffer) {
                Ok(0) => return Err(Ended::Dead("连接断了。".into())),
                Ok(read) => self.decoder.push(&buffer[..read]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(e) => return Err(Ended::Dead(e.to_string())),
            }
        }
    }

    /// The frames up to `after` were handled: the relay forgets them.
    pub fn acknowledge(&mut self, after: u64) -> Result<(), Ended> {
        self.send(&Message::Text(format!("{{\"after\":{after}}}")))
    }

    /// Closed from this side (the pairing ended, the desk stopped).
    pub fn close(mut self) {
        let _ = self.send(&Message::Close(Some(ws::GOING_AWAY)));
        let _ = self.conn.tcp().shutdown(std::net::Shutdown::Both);
    }

    fn send(&mut self, message: &Message) -> Result<(), Ended> {
        let mut mask = [0u8; 4];
        let _ = getrandom::fill(&mut mask);
        self.conn.write_all(&ws::encode(message, Some(mask))).and_then(|_| self.conn.flush()).map_err(|e| Ended::Dead(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relays_address_is_taken_apart() {
        let at = place("https://relay.example.com/wisp").unwrap();
        assert_eq!((at.tls, at.host.as_str(), at.port, at.base_path.as_str(), at.authority()), (true, "relay.example.com", 443, "/wisp", "relay.example.com:443".to_string()));
        let at = place("http://127.0.0.1:4879").unwrap();
        assert_eq!((at.tls, at.host.as_str(), at.port, at.base_path.as_str()), (false, "127.0.0.1", 4879, ""));
        let at = place("http://[::1]:8080/").unwrap();
        assert_eq!((at.host.as_str(), at.port, at.authority()), ("::1", 8080, "[::1]:8080".to_string()));
        assert!(place("ftp://x").is_err());
    }
}
