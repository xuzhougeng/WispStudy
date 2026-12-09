//! A WebSocket (RFC 6455) as the relay and the computer speak it (`docs/dev/mobile.md`, "A socket for the side that
//! waits"): the handshake's accept key and a response's head, and messages to bytes and back. No socket here: the
//! listener (`wisp_net::relay`) and the desk's end (`wisp_net::relay::Socket`) read and write the bytes.
//!
//! Only what the wire needs: one message a frame when sending, fragmented messages put together when reading, no
//! extensions, no subprotocol. A server's frames are not masked and a client's are (5.1); each end refuses the other
//! kind.

use crate::ai::base64;

/// The GUID the accept key is made with (1.3).
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The close codes of the relay's wire: the room gone, and a socket another took the place of.
pub const GONE: u16 = 4404;
pub const REPLACED: u16 = 4409;
/// A close with nothing wrong (1000), and one for an end going away (1001).
pub const NORMAL: u16 = 1000;
pub const GOING_AWAY: u16 = 1001;
/// A message that broke the protocol (1002), and one too long (1009).
pub const PROTOCOL: u16 = 1002;
pub const TOO_LONG: u16 = 1009;

const CONTINUATION: u8 = 0;
const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// `Sec-WebSocket-Accept` for a `Sec-WebSocket-Key`: the base64 of the SHA-1 of the key and the GUID.
pub fn accept_key(key: &str) -> String {
    let mut sha = sha1_smol::Sha1::new();
    sha.update(key.trim().as_bytes());
    sha.update(GUID.as_bytes());
    base64(&sha.digest().bytes())
}

/// One message.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    /// A close, with its code if it gave one.
    Close(Option<u16>),
}

/// A message as the bytes of one frame, masked with `mask` (a client's frames) or not (a server's).
pub fn encode(message: &Message, mask: Option<[u8; 4]>) -> Vec<u8> {
    let (op, payload): (u8, std::borrow::Cow<[u8]>) = match message {
        Message::Text(text) => (TEXT, text.as_bytes().into()),
        Message::Binary(bytes) => (BINARY, bytes.as_slice().into()),
        Message::Ping(bytes) => (PING, bytes[..bytes.len().min(125)].into()),
        Message::Pong(bytes) => (PONG, bytes[..bytes.len().min(125)].into()),
        Message::Close(code) => (CLOSE, code.map_or_else(Vec::new, |code| code.to_be_bytes().to_vec()).into()),
    };
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | op);
    let masked = if mask.is_some() { 0x80 } else { 0 };
    match payload.len() {
        n if n < 126 => out.push(masked | n as u8),
        n if n <= 0xffff => {
            out.push(masked | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(masked | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    match mask {
        Some(mask) => {
            out.extend_from_slice(&mask);
            out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        }
        None => out.extend_from_slice(&payload),
    }
    out
}

/// What was wrong with what the other end sent, and the code to close with.
#[derive(Clone, Debug, PartialEq)]
pub struct Broken {
    pub code: u16,
    pub why: &'static str,
}

fn broken(why: &'static str) -> Broken {
    Broken { code: PROTOCOL, why }
}

/// The messages in bytes as they come, a frame perhaps split over several reads.
pub struct Decoder {
    buffer: Vec<u8>,
    /// A message begun in frames still to come: its kind and its bytes so far.
    begun: Option<(u8, Vec<u8>)>,
    /// The longest message taken.
    most: usize,
    /// Whether the frames come from a client, and so must be masked.
    from_client: bool,
}

impl Decoder {
    /// A decoder of what a client sends (masked), or what a server sends (not), refusing a message over `most` bytes.
    pub fn new(most: usize, from_client: bool) -> Decoder {
        Decoder { buffer: vec![], begun: None, most, from_client }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole message, `None` while it has not all come.
    pub fn message(&mut self) -> Result<Option<Message>, Broken> {
        loop {
            let Some((fin, op, payload, used)) = self.frame()? else { return Ok(None) };
            self.buffer.drain(..used);
            match op {
                CLOSE => {
                    if payload.len() == 1 { return Err(broken("关闭帧的长度不对。")) }
                    return Ok(Some(Message::Close(payload.get(..2).map(|code| u16::from_be_bytes([code[0], code[1]])))));
                }
                PING => return Ok(Some(Message::Ping(payload))),
                PONG => return Ok(Some(Message::Pong(payload))),
                TEXT | BINARY => {
                    if self.begun.is_some() { return Err(broken("上一条消息还没完，又来了一条。")) }
                    if fin { return message(op, payload) }
                    self.begun = Some((op, payload));
                }
                CONTINUATION => {
                    let Some((kind, mut so_far)) = self.begun.take() else { return Err(broken("续帧前面没有消息。")) };
                    if so_far.len() + payload.len() > self.most { return Err(Broken { code: TOO_LONG, why: "消息太长。" }) }
                    so_far.extend_from_slice(&payload);
                    if fin { return message(kind, so_far) }
                    self.begun = Some((kind, so_far));
                }
                _ => return Err(broken("不认识的帧。")),
            }
        }
    }

    /// The first frame in the buffer: whether it ends its message, its kind, its payload unmasked, and how many bytes
    /// it took. `None` while it has not all come.
    fn frame(&self) -> Result<Option<(bool, u8, Vec<u8>, usize)>, Broken> {
        let b = &self.buffer;
        if b.len() < 2 { return Ok(None) }
        let (fin, op) = (b[0] & 0x80 != 0, b[0] & 0x0f);
        if b[0] & 0x70 != 0 { return Err(broken("帧里设了保留位。")) }
        let masked = b[1] & 0x80 != 0;
        if masked != self.from_client { return Err(broken(if self.from_client { "客户端的帧没有掩码。" } else { "服务器的帧带了掩码。" })) }
        let (length, mut at) = match b[1] & 0x7f {
            126 if b.len() >= 4 => (u16::from_be_bytes([b[2], b[3]]) as u64, 4),
            127 if b.len() >= 10 => (u64::from_be_bytes(b[2..10].try_into().unwrap_or_default()), 10),
            126 | 127 => return Ok(None),
            n => (n as u64, 2),
        };
        if op >= CLOSE && (length > 125 || !fin) { return Err(broken("控制帧太长或被分开了。")) }
        if length > self.most as u64 { return Err(Broken { code: TOO_LONG, why: "消息太长。" }) }
        let length = length as usize;
        let mask = if masked {
            if b.len() < at + 4 { return Ok(None) }
            at += 4;
            Some([b[at - 4], b[at - 3], b[at - 2], b[at - 1]])
        } else {
            None
        };
        if b.len() < at + length { return Ok(None) }
        let payload = match mask {
            Some(mask) => b[at..at + length].iter().enumerate().map(|(i, x)| x ^ mask[i % 4]).collect(),
            None => b[at..at + length].to_vec(),
        };
        Ok(Some((fin, op, payload, at + length)))
    }
}

fn message(kind: u8, bytes: Vec<u8>) -> Result<Option<Message>, Broken> {
    if kind == BINARY { return Ok(Some(Message::Binary(bytes))) }
    String::from_utf8(bytes).map(|text| Some(Message::Text(text))).map_err(|_| Broken { code: 1007, why: "文本消息不是 UTF-8。" })
}

/// A response's head at the start of `bytes`: its status, its headers (names in lower case), and how many bytes the
/// head took. `None` while the head has not all come; a head that cannot be read is status 0.
pub fn response_head(bytes: &[u8]) -> Option<(u16, Vec<(String, String)>, usize)> {
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let head = String::from_utf8_lossy(&bytes[..end]);
    let mut lines = head.split("\r\n");
    let status = lines.next().and_then(|first| first.split_whitespace().nth(1)).and_then(|status| status.parse().ok()).unwrap_or(0);
    let headers = lines.filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string())).collect();
    Some((status, headers, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accept_key_is_the_rfcs() {
        // RFC 6455, 1.3.
        assert_eq!(accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn a_message_comes_back_as_it_went_whatever_its_length_and_however_it_is_cut() {
        for length in [0, 5, 125, 126, 65535, 65536, 300_000] {
            let bytes: Vec<u8> = (0..length).map(|i| (i % 251) as u8).collect();
            for (mask, from_client) in [(Some([1, 2, 3, 4]), true), (None, false)] {
                let encoded = encode(&Message::Binary(bytes.clone()), mask);
                let mut decoder = Decoder::new(1 << 20, from_client);
                // In pieces of 7 bytes, as reads may hand them over.
                let mut got = None;
                for piece in encoded.chunks(7) {
                    assert!(got.is_none());
                    decoder.push(piece);
                    got = decoder.message().unwrap();
                }
                assert_eq!(got, Some(Message::Binary(bytes.clone())), "{length} bytes");
                assert_eq!(decoder.message().unwrap(), None);
            }
        }
    }

    #[test]
    fn texts_pings_and_closes_are_read_and_several_frames_in_one_read_each_come() {
        let mut bytes = encode(&Message::Text("{\"after\": 7}".into()), Some([9, 8, 7, 6]));
        bytes.extend(encode(&Message::Ping(b"x".to_vec()), Some([0, 0, 0, 1])));
        bytes.extend(encode(&Message::Close(Some(REPLACED)), Some([5, 5, 5, 5])));
        let mut decoder = Decoder::new(4096, true);
        decoder.push(&bytes);
        assert_eq!(decoder.message().unwrap(), Some(Message::Text("{\"after\": 7}".into())));
        assert_eq!(decoder.message().unwrap(), Some(Message::Ping(b"x".to_vec())));
        assert_eq!(decoder.message().unwrap(), Some(Message::Close(Some(4409))));
        assert_eq!(decoder.message().unwrap(), None);
    }

    #[test]
    fn a_fragmented_message_is_put_together_with_a_ping_between_its_frames() {
        // "Hel" then "lo", unmasked (RFC 6455, 5.7), a ping between.
        let bytes = [&[0x01, 0x03, 0x48, 0x65, 0x6c][..], &[0x89, 0x00], &[0x80, 0x02, 0x6c, 0x6f]].concat();
        let mut decoder = Decoder::new(4096, false);
        decoder.push(&bytes);
        assert_eq!(decoder.message().unwrap(), Some(Message::Ping(vec![])));
        assert_eq!(decoder.message().unwrap(), Some(Message::Text("Hello".into())));
    }

    #[test]
    fn what_breaks_the_protocol_is_refused() {
        let refused = |bytes: &[u8], from_client: bool, most: usize| {
            let mut decoder = Decoder::new(most, from_client);
            decoder.push(bytes);
            decoder.message().unwrap_err()
        };
        // Unmasked from a client, masked from a server.
        assert_eq!(refused(&encode(&Message::Text("x".into()), None), true, 64).code, PROTOCOL);
        assert_eq!(refused(&encode(&Message::Text("x".into()), Some([1, 1, 1, 1])), false, 64).code, PROTOCOL);
        // Too long, said from the head before the bytes came.
        assert_eq!(refused(&encode(&Message::Binary(vec![0; 100]), None)[..4], false, 64).code, TOO_LONG);
        // A reserved bit, a kind not known, a control frame cut in two, a continuation of nothing.
        assert_eq!(refused(&[0xc2, 0x00], false, 64).code, PROTOCOL);
        assert_eq!(refused(&[0x83, 0x00], false, 64).code, PROTOCOL);
        assert_eq!(refused(&[0x09, 0x00], false, 64).code, PROTOCOL);
        assert_eq!(refused(&[0x80, 0x00], false, 64).code, PROTOCOL);
        // A text that is not UTF-8.
        assert_eq!(refused(&[0x81, 0x01, 0xff], false, 64).code, 1007);
    }

    #[test]
    fn a_responses_head_is_read_once_it_has_all_come() {
        let answer = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: abc\r\n\r\n\x82\x00";
        assert_eq!(response_head(&answer[..20]), None);
        let (status, headers, used) = response_head(answer).unwrap();
        assert_eq!((status, used), (101, answer.len() - 2));
        assert!(headers.contains(&("sec-websocket-accept".into(), "abc".into())));
    }
}
