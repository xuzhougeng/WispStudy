//! 手机: what the computer (the desk) does for a paired phone, without a socket (`docs/dev/mobile.md`). A pairing is
//! 32 random bytes shown once as a link (`Link`); everything else comes from them by HKDF-SHA256 (`Keys`): the room on
//! the relay, the token both sides show it, and a key for each way. A frame is a head of JSON and a body of bytes
//! (`Frame`), sealed with ChaCha20-Poly1305 as CryptoKit seals it, so the relay (`relay`) carries what it cannot read.
//!
//! What a phone may ask is answered here (`answer`): `hello`, the tools of `ALLOWED` (which read, never write), a
//! file of a paper in parts, and a paper added to a library by its DOI, PMID or address (`add`, the one thing a phone
//! writes by itself: the person's own tap). A podcast made of a paper (`podcast`) is the window's, as a question is. A question to the assistant (`ask`) is the window's: the link in `wisp_net::remote` hands
//! it over. An answer of the assistant cites by labels the phone is not taught; `shown` rewrites them as links.

use crate::ai::{self, Source};
use crate::lookup::{self, Identifier};
use crate::webpage;
use crate::relay::Side;
use crate::sources::{Download, Fetch};
use crate::store::Store;
use crate::tools::{self, Reach};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The relay a new pairing goes through unless the person set another (设置 › 手机 › 中转服务器). The owner sets the
/// real address once a relay runs there; `.invalid` is a name that is never anyone's.
pub const RELAY: &str = "https://relay.example.invalid";
/// Where the iPhone app is had (its TestFlight link now, the App Store's later), shown in 设置 › 手机 and 配对新手机.
/// An empty one is not shown.
pub const IOS_APP: &str = "https://testflight.apple.com/join/7JJQQ4c9";
/// Where the Android app is had, shown as `IOS_APP` is: the project's releases searched for the title every Android
/// release has, 「Wisp Study for Android <version>」 (`.github/workflows/android-release.yml`), newest first with
/// their files. The app has releases of its own (`android-v<version>`), never the latest (that is the desktop's), and
/// the APK's name changes with every version, so neither `releases/latest` nor a file's address would stay right; this
/// does. GitHub's search reads the release notes too, and matches the phrase whole: no desktop release's notes may say it.
pub const ANDROID_APP: &str = "https://github.com/xuzhougeng/WispStudy/releases?q=%22Wisp+Study+for+Android%22&expanded=true";

/// The full instructions for running `wisp relay` on a server of one's own: `docs/CLI.md`'s section, as it is in the
/// release of `version`.
pub fn relay_guide(version: &str) -> String {
    format!("{}/blob/v{version}/docs/CLI.md#{}", crate::update::PROJECT_URL, component("手机的中转服务器"))
}

/// A note on a far relay's address beyond whether it can be used: a `workers.dev` one (a Worker's address of
/// Cloudflare's own) is often out of reach in mainland China, where a domain of one's own on it is steadier.
pub fn relay_note(relay: &str) -> Option<&'static str> {
    let host = host_of(relay.trim()).to_ascii_lowercase();
    (host == "workers.dev" || host.ends_with(".workers.dev")).then_some("workers.dev 的地址在中国大陆常常连不上；给 Worker 绑一个你自己的域名会稳得多。")
}
/// The salt of every derivation (HKDF-SHA256), in ASCII.
pub const SALT: &[u8] = b"wisp-study-remote-v1";
/// The version of a frame's head (`"v"`); one above it is answered `too_new`. Within it the protocol only grows.
pub const V: u64 = 1;
/// The most bytes of a file one part carries; an answer whose frame is longer comes in parts of this size too.
pub const PART_MOST: usize = 256 << 10;
/// How many ids of a pairing's requests are kept to pass a repeated one over.
pub const IDS_KEPT: usize = 256;
/// How long a pairing waits for its phone's first `hello`, in seconds.
pub const PAIRING_SECS: i64 = 600;
/// The longest id a request may have, in bytes; the phone's are 32 hex digits.
const ID_MOST: usize = 64;
/// The link a phone pairs by.
pub const PAIR_LINK: &str = "wisp-study://pair";
/// The port the computer's own relay listens on, on all its interfaces (`docs/dev/mobile.md`, step 5), unless set otherwise.
pub const NEAR_PORT: u16 = 4880;

/// Whether `host` (a name or an address, without a port) is this computer or on the local network: a loopback, private
/// or link-local address, or a `.local` name. Only such a relay is taken over plain `http`.
pub fn nearby(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host == "localhost" || host.ends_with(".local") || host.ends_with(".localhost") { return true }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => false,
    }
}

/// The host of a relay's URL, without its scheme, port or path.
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    if let Some(v6) = authority.strip_prefix('[') { return v6.split(']').next().unwrap_or_default() }
    authority.split(':').next().unwrap_or_default()
}

/// Whether `url` may be a relay: `https` anywhere, `http` only on the local network (`nearby`). The frames are sealed
/// either way; the rule keeps a plain address on the open internet out.
pub fn relay_allowed(url: &str) -> bool {
    let url = url.trim();
    let host = host_of(url);
    if host.is_empty() { return false }
    url.starts_with("https://") || (url.starts_with("http://") && nearby(host))
}

/// The codes of an error answer, beside its sentence.
pub const REFUSED: &str = "refused";
pub const NOT_FOUND: &str = "not_found";
pub const BUSY: &str = "busy";
pub const TOO_NEW: &str = "too_new";
pub const FAILED: &str = "failed";

/// The tools a phone may call: they read and show, none writes and none waits for a yes (`ToolDef::writes`,
/// `ToolDef::confirm`; held against both by a test).
pub const ALLOWED: [&str; 21] = ["list_libraries", "library_status", "list_papers", "screening_queue", "get_paper", "search_fulltext", "read_fulltext", "list_pdf_annotations", "list_notes", "list_podcasts", "read_podcast", "list_figures", "view_figure", "view_page", "list_references", "list_note_sources", "read_conversation", "search_conversations", "read_pdf_translation", "read_layout", "read_book"];

/// What may go with a question (`ask`) besides its words: passages quoted from a PDF and pieces of its pages cut out as
/// pictures. `hello` says the bounds (`takes`), so a phone knows before it sends; a computer of an earlier build says
/// nothing and would pass the fields over, so a phone sends neither to it.
/// The passages of one question, as the window's box takes them (`MAX_QUOTES`).
pub const QUOTES_MOST: usize = 6;
/// The characters of one passage.
pub const QUOTE_CHARS_MOST: usize = 4000;
/// The pictures of one question.
pub const PICTURES_MOST: usize = 4;
/// The bytes of a question's pictures together: sealed with its head, the frame stays under the relay's `FRAME_MOST`
/// (512 KB).
pub const PICTURE_BYTES_MOST: usize = 384 << 10;
/// What a picture may be.
pub const PICTURE_TYPES: [&str; 2] = ["image/jpeg", "image/png"];
// The bounds, said with `hello`, keep the largest ask, sealed, under the relay's frame.
/// The most decisions of 筛选 one `screen` carries (`decisions`), as its answer says (`most`): a phone that made several
/// while the last were on their way sends them together, one request for all.
pub const SCREEN_MOST: usize = 50;
const _: () = assert!(PICTURE_BYTES_MOST + QUOTES_MOST * QUOTE_CHARS_MOST * 4 + 4096 < crate::relay::FRAME_MOST);

// ---- keys and sealing

/// What a pairing's secret gives (HKDF-SHA256, salt `SALT`, an `info` each).
#[derive(Clone, PartialEq)]
pub struct Keys {
    /// `room`: 16 bytes as 32 lowercase hex digits, the room's id on the relay.
    pub room: String,
    /// `relay-token`: 32 bytes as base64url without padding, what both sides show the relay.
    pub token: String,
    /// `to-desk`: the key of frames the phone sends.
    to_desk: [u8; 32],
    /// `to-phone`: the key of frames the computer sends.
    to_phone: [u8; 32],
}

impl std::fmt::Debug for Keys {
    /// The room only: a key or a token in a log would be the pairing given away.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys").field("room", &self.room).finish_non_exhaustive()
    }
}

impl Keys {
    pub fn of(secret: &[u8; 32]) -> Keys {
        let derived = hkdf::Hkdf::<Sha256>::new(Some(SALT), secret);
        let take = |info: &str, out: &mut [u8]| derived.expand(info.as_bytes(), out).expect("HKDF gives up to 8160 bytes");
        let (mut room, mut token, mut to_desk, mut to_phone) = ([0u8; 16], [0u8; 32], [0u8; 32], [0u8; 32]);
        take("room", &mut room);
        take("relay-token", &mut token);
        take("to-desk", &mut to_desk);
        take("to-phone", &mut to_phone);
        Keys { room: crate::serve::hex(&room), token: crate::oauth::base64url(&token), to_desk, to_phone }
    }

    fn key(&self, to: Side) -> &[u8; 32] {
        match to {
            Side::Desk => &self.to_desk,
            Side::Phone => &self.to_phone,
        }
    }

    /// The associated data of a frame for `to`: `<room>:<to>`, so a frame is not opened in another room or the other way.
    fn bound(&self, to: Side) -> Vec<u8> {
        format!("{}:{}", self.room, to.name()).into_bytes()
    }

    /// `plain` sealed for `to` with a nonce of the operating system's randomness: the nonce, the ciphertext, the tag.
    pub fn seal(&self, to: Side, plain: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; 12];
        // Without randomness nothing can be sealed safely; a nonce used twice would give the key away.
        getrandom::fill(&mut nonce).expect("the operating system gives random bytes");
        self.seal_with(to, &nonce, plain)
    }

    /// `seal` with a nonce given: for the test vectors. A nonce is never given twice under one key.
    pub fn seal_with(&self, to: Side, nonce: &[u8; 12], plain: &[u8]) -> Vec<u8> {
        let cipher = ChaCha20Poly1305::new(self.key(to).into());
        let sealed = cipher.encrypt(Nonce::from_slice(nonce), Payload { msg: plain, aad: &self.bound(to) }).expect("ChaCha20-Poly1305 seals any length a frame has");
        [nonce.as_slice(), &sealed].concat()
    }

    /// What was sealed for `to`; `None` for bytes that are not a frame sealed with this key for that side.
    pub fn open(&self, to: Side, sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < 12 + 16 { return None }
        let (nonce, rest) = sealed.split_at(12);
        ChaCha20Poly1305::new(self.key(to).into()).decrypt(Nonce::from_slice(nonce), Payload { msg: rest, aad: &self.bound(to) }).ok()
    }

    pub fn seal_frame(&self, to: Side, frame: &Frame) -> Vec<u8> {
        self.seal(to, &frame.to_bytes())
    }

    pub fn open_frame(&self, to: Side, sealed: &[u8]) -> Option<Frame> {
        Frame::from_bytes(&self.open(to, sealed)?)
    }
}

/// 32 random bytes, a new pairing's secret.
pub fn new_secret() -> Result<[u8; 32], String> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|e| format!("无法生成随机数：{e}"))?;
    Ok(secret)
}

/// A request's id: 32 random hex digits.
pub fn new_id() -> String {
    let mut random = [0u8; 16];
    let _ = getrandom::fill(&mut random);
    crate::serve::hex(&random)
}

// ---- frames

/// A frame opened: its head and its body (empty but for a part of a file or a picture).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub head: Value,
    pub body: Vec<u8>,
}

impl Frame {
    pub fn new(head: Value) -> Frame {
        Frame { head, body: vec![] }
    }

    /// A `u32` (big-endian) length of the head, the head as UTF-8 JSON, the body.
    pub fn to_bytes(&self) -> Vec<u8> {
        let head = self.head.to_string().into_bytes();
        let mut out = Vec::with_capacity(4 + head.len() + self.body.len());
        out.extend_from_slice(&(head.len() as u32).to_be_bytes());
        out.extend_from_slice(&head);
        out.extend_from_slice(&self.body);
        out
    }

    /// `None` for bytes that are not a frame: too short for the length they give, or a head that is not a JSON object.
    pub fn from_bytes(bytes: &[u8]) -> Option<Frame> {
        let (length, rest) = bytes.split_first_chunk::<4>()?;
        let length = u32::from_be_bytes(*length) as usize;
        if rest.len() < length { return None }
        let head: Value = serde_json::from_slice(&rest[..length]).ok()?;
        head.is_object().then(|| Frame { head, body: rest[length..].to_vec() })
    }
}

/// An error answer to the request `re`: a sentence for the person and its code.
pub fn error(re: &str, code: &str, sentence: &str) -> Frame {
    Frame::new(json!({"v": V, "re": re, "error": sentence, "code": code}))
}

/// The answer `ok` to the request `re`.
pub fn ok(re: &str, value: Value) -> Frame {
    Frame::new(json!({"v": V, "re": re, "ok": value}))
}

/// An event of the `ask` `re` (`docs/dev/mobile.md`, "Events of an `ask`").
pub fn event(re: &str, event: Value) -> Frame {
    Frame::new(json!({"v": V, "re": re, "event": event}))
}

/// What the computer says by itself before it deletes the room: the pairing is over.
pub fn unpaired() -> Frame {
    Frame::new(json!({"v": V, "note": {"kind": "unpaired"}}))
}

/// What a notice is about: what the phone opens when it is tapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noticed {
    /// The assistant answered: the conversation, which the phone shows and goes on with (接着问).
    Answer,
    /// A run through a library ended (筛选, 查找全文, …): the library.
    Run,
    /// A conversation waits for the person's yes, which is given at the computer: the conversation.
    Waits,
}

impl Noticed {
    pub fn key(self) -> &'static str {
        match self {
            Noticed::Answer => "answer",
            Noticed::Run => "run",
            Noticed::Waits => "waits",
        }
    }
}

/// Something that ended on the computer while nobody was at it, told to every paired phone by itself (设置 › 手机 ›
/// 做完时提醒手机; `docs/dev/mobile.md`, "The computer says by itself"). `said` is the line of the window's bell, in the
/// window's language: the phone shows it as it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub library: String,
    pub library_name: String,
    pub what: Noticed,
    /// The conversation, for an answer or a wait; empty for a run, and for a conversation the phone cannot show.
    pub conversation: String,
    /// The paper the conversation or the run is about; empty for none.
    pub paper: String,
    pub said: String,
    /// It stopped on an error.
    pub error: bool,
}

/// The note of `notice`, with an id of its own: it is posted on every relay of a pairing, so a phone that changed
/// relays may read it twice, and shows it once.
pub fn notice(notice: &Notice) -> Frame {
    Frame::new(json!({"v": V, "note": {
        "kind": "notice",
        "id": new_id(),
        "at": crate::time::now_iso(),
        "library": notice.library,
        "libraryName": notice.library_name,
        "what": notice.what.key(),
        "conversation": notice.conversation,
        "paper": notice.paper,
        "said": notice.said,
        "error": notice.error,
    }}))
}

// ---- the link a phone pairs by

/// A pairing as its QR code holds it.
#[derive(Clone, PartialEq)]
pub struct Link {
    /// The relay, an `https` address (`http` only on the local network, `relay_allowed`). A computer that runs no far
    /// relay puts its own here.
    pub relay: String,
    /// The relay the computer itself runs on the local network (step 5), beside a far one in `relay`; empty when there
    /// is none, or when its own is the only one (then it is `relay`).
    pub near: String,
    pub secret: [u8; 32],
    /// The computer's name, as the phone will call it.
    pub name: String,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link").field("relay", &self.relay).field("near", &self.near).field("name", &self.name).finish_non_exhaustive()
    }
}

impl Link {
    /// A new pairing through `relay` of the computer `name`.
    pub fn new(relay: &str, name: &str) -> Result<Link, String> {
        Ok(Link { relay: relay.trim().trim_end_matches('/').to_string(), near: String::new(), secret: new_secret()?, name: name.trim().to_string() })
    }

    /// The same pairing offering the computer's own relay `near` too (none when empty, or when it is `relay` already).
    pub fn with_near(mut self, near: &str) -> Link {
        let near = near.trim().trim_end_matches('/');
        self.near = if near == self.relay { String::new() } else { near.to_string() };
        self
    }

    /// `wisp-study://pair?relay=…&secret=…&name=…`, and `&near=…` when the computer runs a relay of its own beside.
    pub fn url(&self) -> String {
        let near = if self.near.is_empty() { String::new() } else { format!("&near={}", component(&self.near)) };
        format!("{PAIR_LINK}?relay={}&secret={}&name={}{near}", component(&self.relay), crate::oauth::base64url(&self.secret), component(&self.name))
    }

    /// A link read back; the error is a sentence for the person who pasted it.
    pub fn parse(text: &str) -> Result<Link, String> {
        let text = text.trim();
        let query = text.strip_prefix(PAIR_LINK).and_then(|rest| rest.strip_prefix('?')).ok_or("这不是 Wisp Study 的配对链接。")?;
        let (mut relay, mut secret, mut name, mut near) = (None, None, String::new(), String::new());
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = crate::openlink::decode(value).ok_or("配对链接读不出来。")?;
            match key {
                "relay" => relay = Some(value),
                "secret" => secret = crate::imagegen::unbase64(&value),
                "name" => name = value,
                "near" => near = value,
                _ => {}
            }
        }
        let relay = relay.ok_or("配对链接里没有中转服务器的地址。")?;
        if !relay_allowed(&relay) { return Err("配对链接里的中转服务器地址不能用：要么是 https，要么是局域网里的 http。".into()) }
        let secret: [u8; 32] = secret.and_then(|bytes| bytes.try_into().ok()).ok_or("配对链接里的密钥不完整。")?;
        // A `near` that may not be a relay is passed over, as an unknown parameter is: the far one still pairs.
        let near = if relay_allowed(&near) { near } else { String::new() };
        Ok(Link { relay: relay.trim_end_matches('/').to_string(), near: String::new(), secret, name }.with_near(&near))
    }

    pub fn keys(&self) -> Keys {
        Keys::of(&self.secret)
    }
}

/// Percent-encoded as a link's query value: everything but letters, digits and `-._~`.
fn component(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

// ---- a paired phone, as the settings keep it

/// A phone paired with this computer (`Settings::phones`): the secret beside the model keys, in plain text as they are.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Phone {
    /// The phone's own id, from its first `hello`; empty while the pairing waits for it. No other is answered after.
    pub device: String,
    /// The phone's name, from its `hello`.
    pub name: String,
    /// What the phone is, from its `hello` (`PLATFORMS`); empty when it did not say. Settings files of earlier builds have none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub platform: String,
    /// It takes PDFs into its 待读, from its `hello` (`Device::reading`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reading: bool,
    /// The secret, base64url without padding.
    pub secret: String,
    /// The relay it was paired through: a pairing goes on through it whatever the setting says later.
    pub relay: String,
    /// The computer's own relay the link offered beside (`Link::near`); empty when none. Settings files of earlier
    /// builds have none. The desk answers on the one it runs now as well (`Desk::set_near`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub near: String,
    /// The key of `relay`, when it was set up with one (`relay::KEY_HEADER`): sent with every `PUT` there. Never in a
    /// link, never told to the phone. Empty: none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub relay_key: String,
    pub paired_at: String,
    /// When it last asked anything.
    pub seen_at: String,
}

impl std::fmt::Debug for Phone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Phone").field("device", &self.device).field("name", &self.name).field("platform", &self.platform).field("relay", &self.relay).field("near", &self.near).field("paired_at", &self.paired_at).field("seen_at", &self.seen_at).finish_non_exhaustive()
    }
}

impl Phone {
    /// The pairing a link offers, waiting for its phone.
    pub fn waiting(link: &Link) -> Phone {
        Phone { secret: crate::oauth::base64url(&link.secret), relay: link.relay.clone(), near: link.near.clone(), paired_at: crate::time::now_iso(), ..Default::default() }
    }

    /// Every relay of this pairing: the one it was paired through first (`RELAY` when it named none), then `far`, the
    /// relay a pairing made now would go through, when there is one (a phone paired another way learns of it from
    /// `hello` and moves to it), and `near`, the computer's own relay now, when there is one: each said once.
    pub fn relays(&self, far: Option<&str>, near: Option<&str>) -> Vec<String> {
        let mut relays = vec![if self.relay.is_empty() { RELAY.to_string() } else { self.relay.trim_end_matches('/').to_string() }];
        // The near one the link offered is the computer's own: it is answered on while the computer runs it, which
        // `near` says. One that is gone is not asked again and again.
        for other in [far, near] {
            if let Some(other) = other.map(|other| other.trim().trim_end_matches('/')).filter(|other| !other.is_empty()) && !relays.iter().any(|relay| relay == other) { relays.push(other.to_string()) }
        }
        relays
    }

    pub fn keys(&self) -> Option<Keys> {
        let secret: [u8; 32] = crate::imagegen::unbase64(&self.secret)?.try_into().ok()?;
        Some(Keys::of(&secret))
    }

    /// Whether the pairing waited longer than `PAIRING_SECS` for a phone that never said hello: it is let go.
    pub fn expired(&self) -> bool {
        if !self.device.is_empty() { return false }
        chrono::DateTime::parse_from_rfc3339(&self.paired_at).is_ok_and(|at| (chrono::Utc::now() - at.with_timezone(&chrono::Utc)).num_seconds() > PAIRING_SECS)
    }
}

// ---- what a phone asks

/// The phone that says hello.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// The app's version on the phone.
    pub app: String,
    /// What the phone is: one of `PLATFORMS`. Any other word, or none, is passed over: the phone is then only a phone.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub platform: String,
    /// The app keeps a 待读 and fetches what waits for it (`delivery`). One of an earlier build does not say so: a PDF
    /// left for it would wait for ever.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reading: bool,
}

/// The platforms a phone may say it is in its `hello` (`Device::platform`).
pub const PLATFORMS: [&str; 2] = ["ios", "android"];

impl Device {
    /// The platform said, when it is one of `PLATFORMS`.
    pub fn platform(&self) -> Option<&'static str> {
        PLATFORMS.into_iter().find(|known| self.platform.trim().eq_ignore_ascii_case(known))
    }
}

/// A question to the window's assistant, which the window answers in events (`event`).
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: String,
    pub library: String,
    /// The paper asked about; `None` for the library's assistant.
    pub paper: Option<String>,
    /// The conversation gone on with; `None` for a new one.
    pub conversation: Option<String>,
    pub text: String,
    /// Passages the person quoted from a PDF for this question (引用给助手), in order.
    pub quotes: Vec<Quote>,
    /// Pieces of pages the person cut out (框一块问), in order: the frame's body, one after another.
    pub pictures: Vec<Picture>,
}

/// A passage quoted from a PDF on the phone: written into the question as the window writes one selected at the desk
/// (`ai::quoted_passage`), with the paper's label and the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    /// The paper it is from; `None`: the paper asked about.
    pub paper: Option<String>,
    /// The file it was selected in (a file's id, as `get_paper` gives it); empty: the paper's PDF.
    pub file: String,
    /// The 1-based page it begins on, and the one it ends on (the same but over a page break).
    pub page: usize,
    pub last: usize,
    pub text: String,
}

/// A piece of a page cut out as a picture on the phone.
#[derive(Clone, PartialEq)]
pub struct Picture {
    /// One of `PICTURE_TYPES`.
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}, {} bytes)", self.mime_type, self.bytes.len())
    }
}

/// Do not print the signature in a request's debug output.
#[derive(Clone, Default, PartialEq)]
pub struct InkMask(Vec<u8>);

impl std::fmt::Debug for InkMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "InkMask({} bytes)", self.0.len())
    }
}

/// A request read from its head.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Hello { id: String, device: Device },
    Reading { id: String },
    ReadingFile { id: String, file: String, from: u64 },
    Received { id: String, file: String },
    Signature { id: String, width: u64, height: u64, mask: InkMask },
    /// The signature kept on the computer, for the phone to keep too (`takeSignature`).
    TakeSignature { id: String },
    Call { id: String, tool: String, args: Value },
    File { id: String, library: String, paper: String, file: String, from: u64 },
    Ask(Ask),
    Stop { id: String, ask: String },
    /// 添加文献: a paper added to `library` by what the person typed or shared (`adding` reads it). `article` is the
    /// page as the phone's own web view read it, for a page the computer cannot (微信 answers no client but a browser).
    /// `whole`: an article is kept itself even when it names papers, beside them; `tag` is put on what the add brought
    /// in (docs/dev/mobile.md, "整篇收进来 and a tag").
    Add { id: String, library: String, text: String, article: Option<webpage::Article>, whole: bool, tag: String },
    /// 生成播客: the podcast of `paper` made on the computer (the window's, as an `ask` is).
    Podcast { id: String, library: String, paper: String },
    /// A part of a file the phone sends to `library` (待发箱: a PDF or a file of references shared to the phone), the
    /// upload named by `upload`, the bytes in `body` (`request_of`).
    Put(Put),
    /// The person's decisions on papers of 筛选, tapped on the phone (`screen`), onto the phone's write while it
    /// stands: each a paper and its status, in the order made. One (`paper`, `status`), or several (`decisions`).
    Screen { id: String, library: String, decisions: Vec<(String, String)>, write: Option<i64> },
    /// The last decision of that write taken back (`unscreen`).
    Unscreen { id: String, library: String, write: i64 },
}

/// One part of a file a phone sends (`Request::Put`), as a `file` part is described.
#[derive(Clone, Debug, PartialEq)]
pub struct Put {
    pub id: String,
    /// The outbox item's own id: the same for every part and every attempt.
    pub upload: String,
    pub library: String,
    /// The file's name as it came.
    pub name: String,
    pub from: u64,
    pub size: u64,
    pub total: u64,
    /// Of the whole file, in every part.
    pub sha256: String,
    pub body: Vec<u8>,
    /// The file is a web page as the phone showed it (收这一页): its address. Empty for any other file.
    pub page: String,
    /// Put on what a page brought in, as an `add`'s.
    pub tag: String,
}

impl Request {
    pub fn id(&self) -> &str {
        match self {
            Request::Reading { id } | Request::ReadingFile { id, .. } | Request::Received { id, .. } | Request::Signature { id, .. } | Request::TakeSignature { id } | Request::Hello { id, .. } | Request::Call { id, .. } | Request::File { id, .. } | Request::Stop { id, .. } | Request::Add { id, .. } | Request::Podcast { id, .. } | Request::Screen { id, .. } | Request::Unscreen { id, .. } => id,
            Request::Ask(ask) => &ask.id,
            Request::Put(put) => &put.id,
        }
    }
}

/// A call's arguments under the names phones of earlier versions sent: `get_paper` named the paper `id` until 0.40.0
/// (PR 810 made it `paperId` in every tool), and a phone not yet updated still sends that. Kept so an update of the
/// computer does not stop such a phone from opening papers.
fn earlier_names(tool: &str, mut args: Value) -> Value {
    if tool == "get_paper" && args.get("paperId").is_none() && let Some(map) = args.as_object_mut() && let Some(paper) = map.remove("id") { map.insert("paperId".into(), paper); }
    args
}

/// The request a frame's head holds. `Err(Some(answer))` for one that names itself and cannot be answered (a newer
/// version, an unknown `do`), `Err(None)` for one without an id, which nothing can answer.
pub fn request(head: &Value) -> Result<Request, Option<Frame>> {
    let id = head["id"].as_str().filter(|id| !id.is_empty() && id.len() <= ID_MOST).ok_or(None)?.to_string();
    let words = |key: &str| head[key].as_str().unwrap_or_default().to_string();
    let named = |key: &str| head[key].as_str().filter(|value| !value.is_empty()).map(String::from);
    let tag = || crate::model::clean_tag(&words("tag")).chars().take(TAG_CHARS_MOST).collect();
    match head["v"].as_u64() {
        Some(V) => {}
        Some(_) => return Err(Some(error(&id, TOO_NEW, "手机上的应用比这台电脑上的 Wisp Study 新：请把电脑上的 Wisp Study 升级到最新版本。"))),
        None => return Err(Some(error(&id, REFUSED, "请求读不出来。"))),
    }
    Ok(match head["do"].as_str().unwrap_or_default() {
        "hello" => Request::Hello { id, device: serde_json::from_value(head["device"].clone()).unwrap_or_default() },
        "call" => { let tool = words("tool"); let args = earlier_names(&tool, if head["args"].is_object() { head["args"].clone() } else { json!({}) }); Request::Call { id, tool, args } }
        "reading" => Request::Reading { id },
        "readingFile" => Request::ReadingFile { id, file: words("file"), from: head["from"].as_u64().unwrap_or(0) },
        "received" => Request::Received { id, file: words("file") },
        "signature" => Request::Signature { id, width: head["width"].as_u64().unwrap_or(0), height: head["height"].as_u64().unwrap_or(0), mask: InkMask::default() },
        "takeSignature" => Request::TakeSignature { id },
        "file" => Request::File { library: words("library"), paper: words("paper"), file: words("file"), from: head["from"].as_u64().unwrap_or(0), id },
        "ask" => {
            let quotes = quotes(head).map_err(|sentence| Some(error(&id, REFUSED, &sentence)))?;
            Request::Ask(Ask { library: words("library"), paper: named("paper"), conversation: named("conversation"), text: words("text"), quotes, pictures: vec![], id })
        }
        "stop" => Request::Stop { ask: words("ask"), id },
        "add" => Request::Add { library: words("library"), text: words("text"), article: article_of(&head["article"]), whole: head["whole"].as_bool().unwrap_or(false), tag: tag(), id },
        "podcast" => Request::Podcast { library: words("library"), paper: words("paper"), id },
        "screen" => {
            let decisions: Vec<(String, String)> = match head["decisions"].as_array() {
                Some(listed) => listed.iter().map(|made| (made["paper"].as_str().unwrap_or_default().to_string(), made["status"].as_str().unwrap_or_default().to_string())).collect(),
                None => vec![(words("paper"), words("status"))],
            };
            if decisions.is_empty() { return Err(Some(error(&id, REFUSED, "没有要送的判断。"))) }
            if decisions.len() > SCREEN_MOST { return Err(Some(error(&id, REFUSED, &format!("一次最多送 {SCREEN_MOST} 个判断。")))) }
            Request::Screen { library: words("library"), decisions, write: head["write"].as_i64(), id }
        }
        "unscreen" => Request::Unscreen { library: words("library"), write: head["write"].as_i64().unwrap_or(0), id },
        "put" => {
            let part = &head["part"];
            Request::Put(Put { upload: words("upload"), library: words("library"), name: words("name"), from: part["from"].as_u64().unwrap_or(0), size: part["size"].as_u64().unwrap_or(0), total: part["total"].as_u64().unwrap_or(0), sha256: part["sha256"].as_str().unwrap_or_default().to_ascii_lowercase(), body: vec![], page: head["page"]["url"].as_str().map(str::trim).filter(|url| webpage::is_address(url)).unwrap_or_default().to_string(), tag: tag(), id })
        }
        other => return Err(Some(error(&id, REFUSED, &format!("这台电脑上的 Wisp Study 不认识请求「{other}」：请把它升级到最新版本。")))),
    })
}

/// The article a phone read in its web view (`add`'s `article`: `title`, `site`, `date`, `text`, `links`), when it
/// holds words.
fn article_of(said: &Value) -> Option<webpage::Article> {
    let words = |key: &str| said[key].as_str().unwrap_or_default().trim().to_string();
    let text = words("text");
    if text.is_empty() { return None }
    let date: String = words("date").chars().take(10).collect();
    let links = said["links"].as_array().map(|links| links.iter().filter_map(Value::as_str).filter(|link| webpage::is_address(link)).take(500).map(String::from).collect()).unwrap_or_default();
    Some(webpage::Article { title: words("title"), site: words("site"), year: date.get(..4).and_then(|year| year.parse().ok()), date, text, links, blocked: false })
}

/// The request a whole frame holds: `request` of its head, and for an `ask` the pictures its body carries
/// (`pictures`), for a `put` its bytes. What the computer reads every frame from the phone with.
pub fn request_of(frame: &Frame) -> Result<Request, Option<Frame>> {
    let mut request = request(&frame.head)?;
    match &mut request {
        Request::Ask(ask) => ask.pictures = pictures(&frame.head, &frame.body).map_err(|sentence| Some(error(&ask.id, REFUSED, &sentence)))?,
        Request::Signature { mask, .. } => mask.0.clone_from(&frame.body),
        Request::Put(put) => put.body = frame.body.clone(),
        _ => {}
    }
    Ok(request)
}

/// The passages an `ask`'s head quotes (`quotes`: each `{text, page, last?, file?, paper?}`), within `QUOTES_MOST` and
/// `QUOTE_CHARS_MOST`; a passage with no words is passed over. A sentence for the person when they are past the bounds.
fn quotes(head: &Value) -> Result<Vec<Quote>, String> {
    let Some(listed) = head["quotes"].as_array() else { return Ok(vec![]) };
    let quotes: Vec<Quote> = listed.iter().filter_map(|quote| {
        let text = quote["text"].as_str()?.trim().to_string();
        if text.is_empty() { return None }
        let page = quote["page"].as_u64().unwrap_or(0).max(1) as usize;
        let last = (quote["last"].as_u64().unwrap_or(0) as usize).max(page);
        let named = |key: &str| quote[key].as_str().map(str::trim).filter(|value| !value.is_empty()).map(String::from);
        Some(Quote { paper: named("paper"), file: named("file").unwrap_or_default(), page, last, text })
    }).collect();
    if quotes.len() > QUOTES_MOST { return Err(format!("一个问题最多带 {QUOTES_MOST} 段原文。")) }
    if quotes.iter().any(|quote| quote.text.chars().count() > QUOTE_CHARS_MOST) { return Err(format!("引用的一段原文太长了：一段最多 {QUOTE_CHARS_MOST} 个字。")) }
    Ok(quotes)
}

/// The pictures an `ask` carries: its head lists them (`pictures`: each `{mimeType, size}`), its body holds their bytes
/// one after another, and the sizes add up to the body. Within `PICTURES_MOST` and `PICTURE_BYTES_MOST`, each of
/// `PICTURE_TYPES`; a sentence for the person otherwise. Whether the bytes are a picture is for the window to find.
pub fn pictures(head: &Value, body: &[u8]) -> Result<Vec<Picture>, String> {
    let listed = head["pictures"].as_array().cloned().unwrap_or_default();
    if listed.is_empty() && body.is_empty() { return Ok(vec![]) }
    if listed.len() > PICTURES_MOST { return Err(format!("一个问题最多带 {PICTURES_MOST} 张图。")) }
    if body.len() > PICTURE_BYTES_MOST { return Err(format!("图太大了：一个问题的图加起来最多 {} KB。", PICTURE_BYTES_MOST >> 10)) }
    let mut at = 0;
    let mut out = vec![];
    for picture in &listed {
        let mime_type = picture["mimeType"].as_str().unwrap_or_default();
        if !PICTURE_TYPES.contains(&mime_type) { return Err("图要是 JPEG 或 PNG。".into()) }
        let size = picture["size"].as_u64().unwrap_or(0) as usize;
        if size == 0 || at + size > body.len() { return Err("图没有完整传过来，请再发一次。".into()) }
        out.push(Picture { mime_type: mime_type.to_string(), bytes: body[at..at + size].to_vec() });
        at += size;
    }
    if at != body.len() { return Err("图没有完整传过来，请再发一次。".into()) }
    Ok(out)
}

/// What a question may carry besides its words, as `hello` says it (`takes`): a phone sends quotations and pictures
/// only to a computer that says so, within these bounds.
pub fn takes() -> Value {
    json!({"quotes": QUOTES_MOST, "quoteChars": QUOTE_CHARS_MOST, "pictures": PICTURES_MOST, "pictureBytes": PICTURE_BYTES_MOST, "pictureTypes": PICTURE_TYPES})
}

/// The ids of a pairing's latest requests (`IDS_KEPT`): the relay hands a frame over again when the answer to a fetch
/// was lost, and a request is answered once.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    order: VecDeque<String>,
    /// Each id, and the relay it last came by (an index into the pairing's relays).
    ids: HashMap<String, usize>,
}

/// How a request's id was met before (`Seen::arrived`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrived {
    /// Not seen: answered.
    New,
    /// Seen by the same relay: handed over again by it, passed over.
    Again,
    /// Seen by another relay: the phone changed relays and sent it again. A request that reads is answered again on
    /// this one; an `ask` is not asked twice, its events going where the phone is now.
    Moved,
}

impl Seen {
    /// Whether `id` is new; it is kept from now on.
    pub fn first(&mut self, id: &str) -> bool {
        self.arrived(id, 0) == Arrived::New
    }

    /// How `id` came by the relay `via` was met before; it is kept from now on, by `via`.
    pub fn arrived(&mut self, id: &str, via: usize) -> Arrived {
        if let Some(by) = self.ids.get_mut(id) {
            if *by == via { return Arrived::Again }
            *by = via;
            return Arrived::Moved;
        }
        if self.order.len() >= IDS_KEPT && let Some(oldest) = self.order.pop_front() { self.ids.remove(&oldest); }
        self.order.push_back(id.to_string());
        self.ids.insert(id.to_string(), via);
        Arrived::New
    }
}

/// What a request is answered with on this computer.
pub struct Desk<'a> {
    /// Derived from the pairing keys, never from the request.
    pub room: &'a str,
    /// The data folder.
    pub root: &'a Path,
    /// The computer's name, as `hello` gives it.
    pub name: &'a str,
    /// The app's version.
    pub app: &'a str,
    /// The phone's id from its first `hello`; empty until then.
    pub device: &'a str,
    /// The relay the computer runs itself now (step 5), which `hello` tells the phone; `None` when it runs none.
    pub near: Option<&'a str>,
    /// The same relay by the computer's address on the network, when `near` is by a `.local` name: what `hello` tells
    /// an Android phone, which cannot look such a name up (`wisp_net::relay::near_by_address`).
    pub near_address: Option<&'a str>,
    /// The far relay a pairing made now would go through (`Settings::phone_relay`), which `hello` tells the phone so a
    /// pairing made another way (through the computer's own relay alone, or an earlier relay) moves to it; `None`
    /// when the computer uses none.
    pub far: Option<&'a str>,
    pub fetch: Fetch<'a>,
    pub download: Download<'a>,
    pub reach: Reach<'a>,
}

impl Desk<'_> {
    /// The computer's own relay as `hello` names it to `device`: by its address to an Android phone, which reaches no
    /// `.local` name, by `near` (the name, which stays when the address changes) to any other.
    pub fn near_for(&self, device: &Device) -> Option<&str> {
        if device.platform() == Some("android") { self.near_address.or(self.near) } else { self.near }
    }
}

/// Answer a phone's `hello`, `call` or `file`: each frame is handed to `send` as it is made, and a `false` from it (the
/// relay could not be reached) ends the answer. An `ask` and a `stop` are the window's and answered here only as
/// refused. The phone that said hello is given back, its `device` to be kept when it was the first.
pub fn answer(request: &Request, desk: &Desk, send: &mut dyn FnMut(Frame) -> bool) -> Option<Device> {
    match request {
        Request::Hello { id, device } => {
            if device.id.is_empty() {
                send(error(id, REFUSED, "手机没有说它是哪一台。"));
                return None;
            }
            if !desk.device.is_empty() && desk.device != device.id {
                send(error(id, REFUSED, "这次配对属于另一台手机：请在电脑上的「设置 › 手机」里重新配对。"));
                return None;
            }
            let libraries = tools::call(desk.root, "list_libraries", &json!({}), desk.fetch, desk.download).map(|listed| listed["libraries"].clone()).unwrap_or_else(|_| json!([]));
            send(ok(id, json!({"name": desk.name, "app": desk.app, "contract": crate::extension::CONTRACT, "libraries": libraries, "near": desk.near_for(device), "relay": desk.far, "takes": takes(), "reading": true, "signature": true})));
            Some(device.clone())
        }
        Request::Reading { .. } | Request::ReadingFile { .. } | Request::Received { .. } | Request::Signature { .. } | Request::TakeSignature { .. } if desk.device.is_empty() => {
            send(error(request.id(), REFUSED, "请先完成配对。"));
            None
        }
        Request::Reading { id } => {
            match crate::delivery::waiting(desk.root, desk.room) {
                Ok(items) => whole_or_parts(id, ok(id, json!({"items": items})), send),
                Err(e) => { send(error(id, FAILED, &e.to_string())); }
            }
            None
        }
        Request::ReadingFile { id, file, from } => {
            match crate::delivery::path(desk.root, desk.room, file) {
                Ok(path) => if let Err((code, sentence)) = send_file(&path, "PDF", id, *from, send) { send(error(id, code, &sentence)); },
                Err(e) => { send(error(id, NOT_FOUND, &e.to_string())); }
            }
            None
        }
        Request::Received { id, file } => {
            send(written(id, crate::delivery::received(desk.root, desk.room, file)));
            None
        }
        Request::Signature { id, width, height, mask } => {
            send(written(id, crate::annotpdf::Signature::new(*width, *height, &mask.0).and_then(|ink| ink.save(desk.root))));
            None
        }
        Request::TakeSignature { id } => {
            match crate::annotpdf::Signature::load(desk.root) {
                Ok(ink) => {
                    let (width, height) = ink.size();
                    whole_or_parts(id, Frame { body: ink.mask().to_vec(), ..ok(id, json!({"width": width, "height": height})) }, send);
                }
                Err(_) => { send(error(id, NOT_FOUND, "电脑上还没有签名。在电脑的「设置 › 手机」里选一张签名图片，再来取。")); }
            }
            None
        }
        Request::Call { id, tool, args } => {
            if !ALLOWED.contains(&tool.as_str()) {
                send(error(id, REFUSED, &format!("手机上不能用「{tool}」：手机只能查看文献库，不能改动它。")));
                return None;
            }
            let frame = match tools::call_with(desk.root, tool, args, desk.fetch, desk.download, desk.reach) {
                Ok(value) => answered(id, tool, value, desk.root),
                Err(sentence) => error(id, if sentence.contains("没有") || sentence.contains("不存在") { NOT_FOUND } else { FAILED }, &sentence),
            };
            whole_or_parts(id, frame, send);
            None
        }
        Request::File { id, library, paper, file, from } => {
            if let Err((code, sentence)) = file_parts(desk.root, id, library, paper, file, *from, send) { send(error(id, code, &sentence)); }
            None
        }
        Request::Ask(ask) => {
            send(error(&ask.id, REFUSED, "这台电脑上的 Wisp Study 还不能回答从手机提的问题。"));
            None
        }
        Request::Stop { id, .. } => {
            send(ok(id, json!({})));
            None
        }
        Request::Add { id, library, text, article, whole, tag } => {
            send(match add(desk, library, text, article.as_ref(), *whole, tag) {
                Ok(row) => ok(id, row),
                Err((code, sentence)) => error(id, code, &sentence),
            });
            None
        }
        Request::Podcast { id, .. } => {
            send(error(id, REFUSED, "这台电脑上的 Wisp Study 还不能从手机生成播客。"));
            None
        }
        Request::Put(part) => {
            send(match put(desk, part) {
                Ok(row) => ok(&part.id, row),
                Err((code, sentence)) => error(&part.id, code, &sentence),
            });
            None
        }
        Request::Screen { id, library, decisions, write } => {
            send(match screen(desk.root, id, library, decisions, *write) {
                Ok(row) => ok(id, row),
                Err((code, sentence)) => error(id, code, &sentence),
            });
            None
        }
        Request::Unscreen { id, library, write } => {
            send(match unscreen(desk.root, library, *write) {
                Ok(row) => ok(id, row),
                Err((code, sentence)) => error(id, code, &sentence),
            });
            None
        }
    }
}

// ---- 筛选 on the phone

/// A library a phone screens in: not a draft, its store open.
fn screening_in(root: &Path, library: &str) -> Result<(crate::libraries::LibraryInfo, Store), (&'static str, String)> {
    let info = tools::find_library(root, library).map_err(|sentence| (NOT_FOUND, sentence))?;
    if info.draft { return Err((NOT_FOUND, "电脑上没有这个文献库：它可能已经被移除了。".into())) }
    let store = Store::open(&info.dir).map_err(|e| (FAILED, format!("{e:#}")))?;
    Ok((info, store))
}

/// How many papers wait in 筛选's queue now.
fn left_in_queue(store: &Store, info: &crate::libraries::LibraryInfo) -> usize {
    let (Ok(papers), Ok(inbox), Ok(suggestions)) = (store.list_papers(), store.inbox(), store.list_suggestions()) else { return 0 };
    let suggestions: HashMap<String, crate::store::Suggestion> = suggestions.into_iter().map(|s| (s.paper_id.clone(), s)).collect();
    crate::screening::queue(papers.iter().chain(&inbox), &suggestions, &info.criteria, "").len()
}

/// The person's decisions on papers, tapped on a phone (each a paper and its status, in the order made): written as
/// the window writes those made on 筛选, with their record (`screening_record`, a write of the face 手机), so 筛选记录
/// lists them and they can be taken back there or from the phone. The reason kept is the assistant's when the person
/// took its suggestion (`screening::reason_for`). They go onto `write` while that write stands, else into a new one;
/// the answer names the write they went into, and of the last decision its paper, what it became and what it was.
/// A paper no longer in the library is passed over and named in `missing`, unless none is left to write. `most` is
/// how many one `screen` may carry (`SCREEN_MOST`): a computer of an earlier build does not say it, and takes one.
/// `request` is the request's id, kept with the write (`Store::record_screenings_for`): the phone sends a request
/// again under it when no answer came, for minutes, and the same id is answered from what was written, after a
/// restart too, and never written twice.
pub fn screen(root: &Path, request: &str, library: &str, decisions: &[(String, String)], write: Option<i64>) -> Result<Value, (&'static str, String)> {
    if let Some((_, status)) = decisions.iter().find(|(_, status)| !crate::screening::DECISIONS.iter().any(|(key, _, _)| key == status)) { return Err((REFUSED, format!("不支持的判断：{status}"))) }
    let (info, mut store) = screening_in(root, library)?;
    let (mut made, mut missing, mut last) = (vec![], vec![], None);
    for (paper, status) in decisions {
        let Ok(found) = store.get_paper(paper) else { missing.push(paper.clone()); continue };
        let suggestion = store.suggestion(&found.id).map_err(|e| (FAILED, format!("{e:#}")))?.filter(|s| s.made_for(&info.criteria));
        let reason = crate::screening::reason_for(&found, suggestion.as_ref(), status);
        made.push(crate::screening_record::Decision { before: crate::screening::Before::of(&found), status: status.clone(), reason, reviewed_at: crate::time::now_iso() });
        last = Some((found.id, status, found.screening));
    }
    let Some((paper, status, mut was)) = last else { return Err((NOT_FOUND, "电脑上的文献库里没有这篇文献：它可能已经被删掉了。".to_string())) };
    let written = match store.screening_request(request, &paper).map_err(|e| (FAILED, format!("{e:#}")))? {
        Some((written, before)) => {
            was = before;
            written
        }
        None => store.record_screenings_for(Some(request), write, "phone", &info.criteria, &made).map_err(|e| (FAILED, format!("{e:#}")))?,
    };
    let papers: Vec<&str> = made.iter().map(|d| d.paper_id()).collect();
    Ok(json!({"write": written, "paper": paper, "screening": status, "was": was, "papers": papers, "missing": missing, "most": SCREEN_MOST, "left": left_in_queue(&store, &info)}))
}

/// The last decision of a phone's write taken back (`Store::take_back_screening`): its paper gets what it was before,
/// if it is still as the decision left it (`back`). `paper` is null when the write has nothing left to take back.
pub fn unscreen(root: &Path, library: &str, write: i64) -> Result<Value, (&'static str, String)> {
    let (info, mut store) = screening_in(root, library)?;
    let taken = store.take_back_screening(write).map_err(|e| (FAILED, format!("{e:#}")))?;
    let Some((decision, back)) = taken else { return Ok(json!({"paper": null, "left": left_in_queue(&store, &info)})) };
    let now = store.get_paper(decision.paper_id()).map(|p| p.screening).unwrap_or_default();
    Ok(json!({"paper": decision.paper_id(), "back": back, "screening": now, "was": decision.status, "left": left_in_queue(&store, &info)}))
}

/// What a phone's 添加文献 names: a paper by its number, or the address of its page (or of its PDF).
#[derive(Clone, Debug, PartialEq)]
pub enum Adding {
    Id(Identifier),
    Address(String),
}

/// The sentence for a text `adding` finds nothing in.
pub const ADD_UNREAD: &str = "没有认出要添加的文献：请输入 DOI、PMID、arXiv 编号，或者文献网页（或 PDF）的链接。";

/// What a text typed or shared on a phone names, in this order: a DOI or PMID as the whole of it (bare, labelled or as
/// a doi.org / PubMed link), the first address in it (a page shared from a browser often comes with its title before
/// it), an arXiv number (its page), and a DOI printed anywhere in it. `None` when it names none of these: a title alone
/// is not looked for, since a search may find another paper than the one meant.
pub fn adding(text: &str) -> Option<Adding> {
    let text = text.trim();
    if text.is_empty() { return None }
    if let Some(id) = lookup::parse_identifier(text) { return Some(Adding::Id(id)) }
    let words = || text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '「' | '」' | '“' | '”'));
    if let Some(address) = words().find(|word| webpage::is_address(word)) {
        let address = address.trim_end_matches(['.', ',', ';', ')', '。', '，', '；', '）']);
        if let Some(id) = lookup::parse_identifier(address) { return Some(Adding::Id(id)) }
        return Some(Adding::Address(address.to_string()));
    }
    if let Some(arxiv) = words().find_map(arxiv_number) { return Some(Adding::Address(format!("https://arxiv.org/abs/{arxiv}"))) }
    lookup::find_doi(text).map(|doi| Adding::Id(Identifier::Doi(doi)))
}

/// A new-style arXiv number (`2401.12345`, `arXiv:2401.12345v2`), without its label. A bare one has five digits after
/// the point (every number since 2015): with four, a decimal would pass for one; with the label, four do.
fn arxiv_number(word: &str) -> Option<&str> {
    let labelled = word.get(..6).is_some_and(|label| label.eq_ignore_ascii_case("arxiv:"));
    let number = if labelled { &word[6..] } else { word }.trim_end_matches(['.', ',', ';', ')', '。', '，', '；', '）']);
    let (head, rest) = number.split_once('.')?;
    let tail = match rest.split_once(['v', 'V']) {
        Some((digits, version)) if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()) => digits,
        Some(_) => return None,
        None => rest,
    };
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (head.len() == 4 && digits(head) && digits(tail) && (tail.len() == 5 || labelled && tail.len() == 4)).then_some(number)
}

/// The most an `add` takes, articles with several papers included: the phone waits 180 s for an answer, and its
/// 待发箱 asks again past that.
const TIME_FOR_ADD: std::time::Duration = std::time::Duration::from_secs(150);
/// The most papers an article's text names that are added from it, in the order it names them.
pub const ARTICLE_PAPERS_MOST: usize = 5;
/// The characters of the tag an `add` puts on what it brought in.
pub const TAG_CHARS_MOST: usize = 40;

/// 添加文献: the paper `text` names added to `library` (not a draft), and its PDF looked for; the row of `import_url`.
/// A page that names no paper by its tags is read as an article (`article`), kept itself as well when `whole` (知识库:
/// the article as a record of its own, its words its full text, beside the papers it names). `tag`, when not empty,
/// is put on every record the add brought in or found held, and said back as the row's `tag`.
fn add(desk: &Desk, library: &str, text: &str, read: Option<&webpage::Article>, whole: bool, tag: &str) -> Result<Value, (&'static str, String)> {
    let info = tools::find_library(desk.root, library).map_err(|sentence| (NOT_FOUND, sentence))?;
    if info.draft { return Err((NOT_FOUND, "电脑上没有这个文献库：它可能已经被移除了。".into())) }
    let adding = adding(text).ok_or((REFUSED, ADD_UNREAD.to_string()))?;
    let mut row = crate::sources::within(TIME_FOR_ADD, || {
        // A 公众号 article is not asked for: 微信 answers no client but a browser. The phone's reading of it is taken,
        // and without one it is said what to do.
        if let Adding::Address(url) = &adding && wechat(url) {
            return match read {
                Some(read) => from_article(desk, &info.id, url, read.clone(), whole),
                None => Ok(json!({"url": url, "outcome": "failed", "reason": WECHAT_UNREAD})),
            };
        }
        let row = added(desk, &info.id, &adding)?;
        match &adding {
            Adding::Address(url) if row["outcome"] == "not_recognised" => match read {
                Some(read) => from_article(desk, &info.id, url, read.clone(), whole),
                None => article(desk, &info.id, url, row, whole),
            },
            _ => Ok(row),
        }
    }).map_err(|sentence| (FAILED, sentence))?;
    put_tag(desk, &info.id, &mut row, tag);
    row["library"] = json!(info.id);
    Ok(row)
}

/// `tag` put on every record an `add` or a page brought in or found held, and said back in its row.
fn put_tag(desk: &Desk, library: &str, row: &mut Value, tag: &str) {
    if !tag.is_empty() {
        let brought = |row: &Value| (row["outcome"] == "added" || row["outcome"] == "held").then(|| row["paperId"].as_str().map(String::from)).flatten();
        let mut papers: Vec<String> = std::iter::once(&*row).chain(row["papers"].as_array().into_iter().flatten()).filter_map(brought).collect();
        papers.dedup();
        if !papers.is_empty() && let Ok(put) = tools::tag_papers(desk.root, library, &papers, tag) && !put.is_empty() { row["tag"] = json!(put) }
    }
}

/// A number or an address added to `library`: the row of `add_identified` or `import_url`.
fn added(desk: &Desk, library: &str, adding: &Adding) -> Result<Value, String> {
    match adding {
        Adding::Id(id) => tools::add_identified(desk.root, library, id, desk.fetch, desk.download),
        Adding::Address(url) => tools::call_with(desk.root, "import_url", &json!({"library": library, "url": url}), desk.fetch, desk.download, desk.reach),
    }
}

/// The papers an article names, at most `ARTICLE_PAPERS_MOST`, in the order it names them: DOIs in its words, its
/// links to doi.org, PubMed or arXiv, `PMID: …` and arXiv numbers in its words. A number named twice is one paper.
pub fn papers_named(article: &webpage::Article) -> Vec<Adding> {
    let mut named = all_named(article);
    named.truncate(ARTICLE_PAPERS_MOST);
    named
}

/// Every paper an article names (`papers_named`).
fn all_named(article: &webpage::Article) -> Vec<Adding> {
    let mut named: Vec<(usize, Adding)> = vec![];
    let text = &article.text;
    let put = |at: usize, adding: Adding, named: &mut Vec<(usize, Adding)>| if !named.iter().any(|(_, had)| *had == adding) { named.push((at, adding)) };
    for doi in lookup::find_dois(text) {
        let at = text.to_lowercase().find(&doi).unwrap_or(usize::MAX);
        put(at, Adding::Id(Identifier::Doi(doi)), &mut named);
    }
    let lower = text.to_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("pmid") {
        let start = from + at + 4;
        let digits: String = text[start..].trim_start_matches([':', '：', ' ']).chars().take_while(char::is_ascii_digit).collect();
        if (1..=9).contains(&digits.len()) { put(start, Adding::Id(Identifier::Pmid(digits)), &mut named) }
        from = start;
    }
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '（' | '）' | '(' | ')' | '，' | '。' | '：')) {
        if let Some(number) = arxiv_number(word) { put(text.find(word).unwrap_or(usize::MAX), Adding::Address(format!("https://arxiv.org/abs/{number}")), &mut named) }
    }
    // Links come after the words: what the text names is what its writer meant to point at first.
    for (n, link) in article.links.iter().enumerate() {
        let place = usize::MAX / 2 + n;
        if let Some(id) = lookup::parse_identifier(link) { put(place, Adding::Id(id), &mut named) }
        else if webpage::host(link).ends_with("arxiv.org") && let Some(number) = link.rsplit('/').next().and_then(arxiv_number) { put(place, Adding::Address(format!("https://arxiv.org/abs/{number}")), &mut named) }
    }
    named.sort_by_key(|(at, _)| *at);
    named.into_iter().map(|(_, adding)| adding).collect()
}

/// An address whose page names no paper by its tags, read as an article (`webpage::article`): the papers its words
/// and links name added, each noting where it was met; or, when it names none, the article itself kept. `failed`
/// for a check in its place (微信's 「环境异常」), worth trying again; `row` is `import_url`'s answer, kept when the
/// page could not be read at all.
fn article(desk: &Desk, library: &str, url: &str, row: Value, whole: bool) -> Result<Value, String> {
    // The page not reached at all is a network's trouble, worth trying again: not a page that names nothing.
    let bytes = match (desk.download)(url) {
        Ok(bytes) => bytes,
        Err(trouble) => return Ok(json!({"url": url, "outcome": "failed", "reason": format!("打开网页：{trouble}")})),
    };
    if crate::openaccess::is_pdf(&bytes) { return Ok(row) }
    let read = webpage::article(&String::from_utf8_lossy(&bytes), url);
    if read.blocked {
        return Ok(json!({"url": url, "outcome": "failed", "reason": "打开的是验证页，不是文章：过一会儿会再试。"}));
    }
    from_article(desk, library, url, read, whole)
}

/// Said of a 公众号 article sent without the phone's reading of it.
pub const WECHAT_UNREAD: &str = "公众号文章只能在手机上打开：请在手机上的 Wisp Study 里打开这个链接再添加。";

/// Whether `url` is a 公众号 article of 微信.
fn wechat(url: &str) -> bool {
    webpage::host(url).eq_ignore_ascii_case("mp.weixin.qq.com")
}

/// An article read (by the computer, or by the phone's web view): the papers it names added, or the article kept.
/// With `whole` the article is kept as well, and the row is its own (`kind` `article`) with the papers' rows in
/// `papers`.
fn from_article(desk: &Desk, library: &str, url: &str, read: webpage::Article, whole: bool) -> Result<Value, String> {
    let named = papers_named(&read);
    if named.is_empty() { return tools::keep_article(desk.root, library, url, &read) }
    let kept = if whole { Some(tools::keep_article(desk.root, library, url, &read)?) } else { None };
    beside(desk, library, url, read, named, kept)
}

/// A web page as the phone showed it (`Put::page`), read as a file of one is (`flowing`) and kept as an article, with
/// the papers it names beside it as an article's are. A page that names more than `ARTICLE_PAPERS_MOST` is a list of
/// papers, and the first few of it are not what the person asked for: it is kept alone.
fn from_page(desk: &Desk, library: &str, url: &str, html: &[u8]) -> Result<Value, String> {
    let book = crate::flowing::read(html, "html").ok();
    let text = book.as_ref().map(|book| book.texts().join("\n\n")).unwrap_or_default();
    let Some(record) = book.map(|book| book.record).filter(|_| !text.trim().is_empty()) else { return Ok(json!({"url": url, "outcome": "not_recognised", "reason": "发来的网页里没有读到文字。"})) };
    let html_text = String::from_utf8_lossy(html);
    let said = webpage::article(&html_text, url);
    let read = webpage::Article { title: record.title, site: said.site, date: said.date, year: record.year.or(said.year), text, links: webpage::links(&html_text, url), blocked: false };
    let kept = tools::keep_page(desk.root, library, &read, url, html)?;
    let named = all_named(&read);
    beside(desk, library, url, read, if named.len() > ARTICLE_PAPERS_MOST { vec![] } else { named }, Some(kept))
}

/// The papers `named` by an article added, each noting where it was met, and the row of it all: the article's own when
/// it was `kept`, else the first paper's.
fn beside(desk: &Desk, library: &str, url: &str, read: webpage::Article, named: Vec<Adding>, kept: Option<Value>) -> Result<Value, String> {
    let met = format!("来自：《{}》 {url}", if read.title.is_empty() { webpage::host(url) } else { &read.title });
    let mut rows = vec![];
    for adding in &named {
        if crate::sources::time_up() { break }
        let mut row = added(desk, library, adding).unwrap_or_else(|sentence| json!({"outcome": "failed", "reason": sentence}));
        if row["outcome"] == "added" && let Some(paper) = row["paperId"].as_str() { let _ = tools::note_met(desk.root, library, paper, &met); }
        if row["outcome"] == "not_recognised" { row["outcome"] = json!("not_found") }
        rows.push(row);
    }
    let first = rows.iter().find(|row| row["outcome"] == "added" || row["outcome"] == "held").or(rows.first()).cloned().unwrap_or_default();
    let whole = kept.is_some();
    let mut answer = kept.unwrap_or(first);
    if whole { answer["whole"] = json!(true) }
    answer["papers"] = json!(rows);
    answer["article"] = json!({"title": read.title, "site": read.site, "url": url});
    Ok(answer)
}

/// The most a phone may send of one file.
pub const UPLOAD_MOST: u64 = 200 << 20;
/// The sentence for a file `put` cannot take in.
pub const PUT_UNREAD: &str = "这种文件还不能加进文献库：手机能发 PDF，和 RIS、EndNote、BibTeX、NBIB 这些参考文献文件。";

/// Where the files phones send are put together until they are taken in.
fn incoming() -> std::path::PathBuf { std::env::temp_dir().join("wisp-incoming") }

/// A part of a file a phone sends (`Request::Put`): written at `have`, answered `{have}`; the last checked against its
/// `sha256` and taken into the library (`tools::take_sent_file`), answered with its row.
fn put(desk: &Desk, part: &Put) -> Result<Value, (&'static str, String)> {
    let named = !part.upload.is_empty() && part.upload.len() <= ID_MOST && part.upload.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !named { return Err((REFUSED, "请求读不出来。".into())) }
    if part.total == 0 { return Err((REFUSED, "发来的文件是空的。".into())) }
    if part.total > UPLOAD_MOST { return Err((REFUSED, format!("文件太大：最多 {} MB。", UPLOAD_MOST >> 20))) }
    let info = tools::find_library(desk.root, &part.library).map_err(|sentence| (NOT_FOUND, sentence))?;
    if info.draft { return Err((NOT_FOUND, "电脑上没有这个文献库：它可能已经被移除了。".into())) }
    let folder = incoming();
    std::fs::create_dir_all(&folder).map_err(|e| (FAILED, format!("电脑上存不下发来的文件：{e}")))?;
    let path = folder.join(&part.upload);
    if !path.exists() { clear_incoming(&folder) }
    let mut have = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if have < part.total {
        if part.size == 0 || part.from != have { return Ok(json!({"have": have})) }
        if part.body.len() as u64 != part.size || have + part.size > part.total { return Err((FAILED, "这一段没有传完整，请再发一次。".into())) }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| (FAILED, format!("电脑上存不下发来的文件：{e}")))?;
        std::io::Write::write_all(&mut file, &part.body).map_err(|e| (FAILED, format!("电脑上存不下发来的文件：{e}")))?;
        have += part.size;
        if have < part.total { return Ok(json!({"have": have})) }
    }
    // The whole file: checked, taken in, and gone from here whatever came of it.
    let taken = (|| {
        let mut hasher = Sha256::new();
        let mut file = std::fs::File::open(&path).map_err(|e| (FAILED, format!("读不到发来的文件：{e}")))?;
        std::io::copy(&mut file, &mut hasher).map_err(|e| (FAILED, format!("读不到发来的文件：{e}")))?;
        let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if digest != part.sha256 { return Err((FAILED, "文件在路上传坏了，请再发一次。".to_string())) }
        let name: String = part.name.chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { ' ' } else { c }).collect();
        let name = if name.trim().is_empty() { "手机发来的文件".to_string() } else { name.trim().to_string() };
        let room = folder.join(format!("{}.d", part.upload));
        let _ = std::fs::create_dir_all(&room);
        let named = room.join(&name);
        std::fs::rename(&path, &named).map_err(|e| (FAILED, format!("电脑上存不下发来的文件：{e}")))?;
        let row = crate::sources::within(TIME_FOR_ADD, || {
            if part.page.is_empty() { return tools::take_sent_file(desk.root, &info.id, &name, &named, desk.fetch) }
            let html = std::fs::read(&named).map_err(|e| format!("读不到发来的文件：{e}"))?;
            let mut row = from_page(desk, &info.id, &part.page, &html)?;
            put_tag(desk, &info.id, &mut row, &part.tag);
            Ok(Some(row))
        });
        let _ = std::fs::remove_dir_all(&room);
        match row {
            Ok(Some(mut row)) => {
                row["library"] = json!(info.id);
                Ok(row)
            }
            Ok(None) => Err((REFUSED, PUT_UNREAD.to_string())),
            Err(sentence) => Err((FAILED, sentence)),
        }
    })();
    let _ = std::fs::remove_file(&path);
    taken
}

/// What was left of uploads untouched for a day, removed.
fn clear_incoming(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age.as_secs() > 24 * 3600);
        if !old { continue }
        let path = entry.path();
        let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
    }
}

/// A tool's result as the phone is answered: a picture (`tools::IMAGE`) taken out of the JSON and sent as the body, and
/// of `read_conversation` every answer of the assistant as the phone draws it (`shown`) and every question's passages
/// quoted from a PDF apart from its words (`quotes`, `words`).
fn answered(id: &str, tool: &str, mut value: Value, root: &Path) -> Frame {
    let picture = value.as_object_mut().and_then(|object| object.remove(tools::IMAGE));
    if tool == "read_conversation" { add_shown(&mut value, root) }
    let mut frame = ok(id, value);
    if let Some(picture) = picture && let Some(bytes) = picture["data"].as_str().and_then(crate::imagegen::unbase64) {
        frame.head["image"] = json!({"mimeType": picture["mimeType"]});
        frame.body = bytes;
    }
    frame
}

/// `shown` beside the text of every answer of a conversation read (`talks::read`), and beside a question that begins
/// with passages quoted from a PDF (引用给助手, `ai::quoted_passages`) those passages (`quotes`: `text`, `page`, `last`)
/// and the words after them (`words`): the phone draws them as it drew them when the question was asked, not as the
/// lines the model was given.
fn add_shown(value: &mut Value, root: &Path) {
    let library = value["library"]["id"].as_str().unwrap_or_default().to_string();
    let sources: Vec<Source> = serde_json::from_value(value["sources"].clone()).unwrap_or_default();
    let attachments = Attachments::new(root);
    let Some(messages) = value["messages"].as_array_mut() else { return };
    for message in messages.iter_mut() {
        let text = message["text"].as_str().unwrap_or_default().to_string();
        if message["role"] == "assistant" {
            message["shown"] = json!(shown(&text, &sources, &library, &|library, paper, n| attachments.nth(library, paper, n)));
        } else if message["role"] == "user" && let (passages, rest) = ai::quoted_passages(&text) && !passages.is_empty() {
            message["quotes"] = json!(passages.iter().map(|passage| json!({"text": passage.text, "page": passage.page, "last": passage.last})).collect::<Vec<_>>());
            message["words"] = json!(text[rest..].trim());
        }
    }
}

/// A frame sent whole when it fits in a part, else in parts of its own bytes, as a file is (`file_parts`): the phone
/// puts them together and reads the frame they make.
fn whole_or_parts(id: &str, frame: Frame, send: &mut dyn FnMut(Frame) -> bool) {
    let bytes = frame.to_bytes();
    if bytes.len() <= PART_MOST {
        send(frame);
        return;
    }
    let (total, sha256) = (bytes.len() as u64, crate::update::sha256(&bytes));
    for (n, chunk) in bytes.chunks(PART_MOST).enumerate() {
        let from = (n * PART_MOST) as u64;
        let last = from + chunk.len() as u64 == total;
        if !send(part(id, from, chunk.to_vec(), total, &sha256, last)) { return }
    }
}

fn part(id: &str, from: u64, bytes: Vec<u8>, total: u64, sha256: &str, last: bool) -> Frame {
    Frame { head: json!({"v": V, "re": id, "part": {"from": from, "size": bytes.len(), "total": total, "sha256": sha256, "last": last}}), body: bytes }
}

/// A file of a paper sent in parts from `from`, each with the hash of the whole file.
fn file_parts(root: &Path, id: &str, library: &str, paper: &str, file: &str, from: u64, send: &mut dyn FnMut(Frame) -> bool) -> Result<(), (&'static str, String)> {
    let info = tools::find_library(root, library).map_err(|sentence| (NOT_FOUND, sentence))?;
    let store = Store::open(&info.dir).map_err(|e| (FAILED, format!("{e:#}")))?;
    let found = store.paper_files(paper).map_err(|e| (FAILED, format!("{e:#}")))?.into_iter().find(|f| f.id == file).ok_or((NOT_FOUND, "这篇文献没有这个文件：它可能已经被移除了。".to_string()))?;
    let path = store.file_path(&found);
    send_file(&path, &found.title, id, from, send)
}

fn written(id: &str, result: anyhow::Result<()>) -> Frame {
    match result {
        Ok(()) => ok(id, json!({})),
        Err(e) => error(id, FAILED, &e.to_string()),
    }
}

fn send_file(path: &Path, title: &str, id: &str, from: u64, send: &mut dyn FnMut(Frame) -> bool) -> Result<(), (&'static str, String)> {
    let unreadable = |e: std::io::Error| (NOT_FOUND, format!("文件「{title}」读不出来：{e}"));
    let mut reading = std::fs::File::open(path).map_err(unreadable)?;
    let mut hasher = Sha256::new();
    let total = std::io::copy(&mut reading, &mut hasher).map_err(unreadable)?;
    let sha256 = crate::serve::hex(&hasher.finalize());
    if from > total { return Err((FAILED, format!("文件只有 {total} 字节，没有从第 {from} 字节起的部分。"))) }
    reading.seek(SeekFrom::Start(from)).map_err(unreadable)?;
    let mut at = from;
    loop {
        let mut bytes = vec![0; PART_MOST.min((total - at) as usize)];
        reading.read_exact(&mut bytes).map_err(unreadable)?;
        let last = at + bytes.len() as u64 >= total;
        let size = bytes.len() as u64;
        if !send(part(id, at, bytes, total, &sha256, last)) || last { return Ok(()) }
        at += size;
    }
}

/// The attachments of papers, by the number an answer gives them (`S2`), read from their libraries as asked.
struct Attachments<'a> {
    root: &'a Path,
    stores: RefCell<HashMap<String, Option<Store>>>,
}

impl<'a> Attachments<'a> {
    fn new(root: &'a Path) -> Attachments<'a> {
        Attachments { root, stores: RefCell::default() }
    }

    /// The id of the `n`-th (from 1) PDF attachment of `paper` in `library`, counted as the window counts them.
    fn nth(&self, library: &str, paper: &str, n: usize) -> Option<String> {
        let mut stores = self.stores.borrow_mut();
        let store = stores.entry(library.to_string()).or_insert_with(|| tools::find_library(self.root, library).ok().and_then(|info| Store::open(&info.dir).ok())).as_ref()?;
        store.paper_files(paper).ok()?.into_iter().filter(|f| f.kind != "fulltext" && f.format == "pdf").nth(n.checked_sub(1)?).map(|f| f.id)
    }
}

// ---- an answer as the phone draws it

/// The id of a paper's `n`-th attachment (from 1), given the library's id and the paper's: what `S2` of a citation is.
pub type Attachment<'a> = &'a dyn Fn(&str, &str, usize) -> Option<String>;

/// `text`, an answer of the assistant, with each citation's label (`[P3 p.5 "…"]`, `ai::citation_spans`) written as a
/// Markdown link that opens the paper at the page: `[P3 p.5 “…”](wisp-study://open?library=…&paper=…&page=5&quote=…)`,
/// its words what the window writes on the citation's row under an answer (the label, the library of a paper read in
/// another, the attachment, the page, the quoted sentence). `library` is the conversation's; a label `sources` does not
/// name is left as it was written.
pub fn shown(text: &str, sources: &[Source], library: &str, attachment: Attachment) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut at = 0;
    for (range, cited) in ai::citation_spans(text) {
        let links: Option<Vec<String>> = cited.iter().map(|citation| sources.iter().find(|s| s.label == citation.label).map(|source| link(citation, source, library, attachment))).collect();
        let Some(links) = links else { continue };
        out.push_str(&text[at..range.start]);
        out.push_str(&links.join(", "));
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// One citation as a Markdown link.
fn link(citation: &ai::Citation, source: &Source, library: &str, attachment: Attachment) -> String {
    let library = if source.library.is_empty() { library } else { &source.library };
    let mut words = source.label.clone();
    if !source.library_name.is_empty() { words.push_str(&format!("（{}）", source.library_name)) }
    if let Some(n) = citation.file { words.push_str(&format!(" S{n}")) }
    if let Some(page) = citation.page { words.push_str(&format!(" p.{page}")) }
    if !citation.quote.is_empty() { words.push_str(&format!(" “{}”", citation.quote)) }
    let mut address = crate::openlink::paper(library, &source.paper_id, citation.page);
    if let Some(file) = citation.file.and_then(|n| attachment(library, &source.paper_id, n)) { address.push_str(&format!("&file={}", component(&file))) }
    if !citation.quote.is_empty() { address.push_str(&format!("&quote={}", component(&citation.quote))) }
    format!("[{}]({address})", escaped(&words))
}

/// Text that stays text in a Markdown link's words: what would end them or set them as something else is escaped.
fn escaped(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    for c in words.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`' | '<' | '>' | '$' | '~') { out.push('\\') }
        out.push(c);
    }
    out
}

/// How much of a text still being written will not change as it goes on: up to the first `[` that does not open
/// brackets read for good. A pair of brackets is read for good once it is closed, unless what it holds before the
/// closing bracket has a quotation mark (`[P3 "a" b]` may yet be `[P3 "a" b] c"]`, one citation that quotes).
pub fn settled(text: &str) -> usize {
    let mut at = 0;
    for (range, head, _) in ai::bracketed(text) {
        if let Some(open) = text[at..range.start].find('[') { return at + open }
        if head.contains(['"', '“', '「']) { return range.start }
        at = range.end;
    }
    text[at..].find('[').map_or(text.len(), |open| at + open)
}

/// The part of an answer still being written that `shown` gives for good: what was sent of it is always the beginning
/// of what is sent next, and of what `shown` gives of the whole.
pub fn shown_so_far(text: &str, sources: &[Source], library: &str, attachment: Attachment) -> String {
    shown(&text[..settled(text)], sources, library, attachment)
}

/// An answer sent as it is written: what was sent so far, and what to send next.
#[derive(Clone, Debug, Default)]
pub struct Showing {
    sent: usize,
}

impl Showing {
    /// What of `text` (the answer so far) is to be sent now, as `text` events' `add`: empty when nothing new is settled.
    pub fn more(&mut self, text: &str, sources: &[Source], library: &str, attachment: Attachment) -> String {
        let now = shown_so_far(text, sources, library, attachment);
        let added = now.get(self.sent..).unwrap_or_default().to_string();
        self.sent = self.sent.max(now.len());
        added
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
    }

    #[test]
    fn a_notice_is_a_note_with_an_id_of_its_own_and_what_the_phone_opens() {
        let notice = Notice { library: "lib1".into(), library_name: "根尖".into(), what: Noticed::Answer, conversation: "c1".into(), paper: "p1".into(), said: "助手答完了：「根尖」".into(), error: false };
        let (one, two) = (super::notice(&notice), super::notice(&notice));
        let note = &one.head["note"];
        assert_eq!(note["kind"], "notice");
        assert_eq!(note["what"], "answer");
        assert_eq!((note["library"].as_str(), note["libraryName"].as_str(), note["conversation"].as_str(), note["paper"].as_str()), (Some("lib1"), Some("根尖"), Some("c1"), Some("p1")));
        assert_eq!(note["said"], "助手答完了：「根尖」");
        assert_eq!(note["error"], false);
        assert!(!note["at"].as_str().unwrap_or_default().is_empty());
        // Not an answer to anything, and told apart from a second one.
        assert!(one.head.get("re").is_none());
        assert_eq!(note["id"].as_str().map(str::len), Some(32));
        assert_ne!(note["id"], two.head["note"]["id"]);
        assert_eq!(super::notice(&Notice { what: Noticed::Run, ..notice.clone() }).head["note"]["what"], "run");
        assert_eq!(super::notice(&Notice { what: Noticed::Waits, ..notice }).head["note"]["what"], "waits");
    }

    #[test]
    fn a_workers_dev_address_is_noted_and_the_guide_is_of_the_release() {
        assert!(relay_note("https://wisp-relay.someone.workers.dev").is_some());
        assert!(relay_note("https://WISP.Someone.Workers.Dev/").is_some());
        assert_eq!(relay_note("https://relay.example.org"), None);
        assert_eq!(relay_note("https://workers.dev.example.org"), None);
        assert_eq!(relay_guide("0.33.0"), "https://github.com/xuzhougeng/WispStudy/blob/v0.33.0/docs/CLI.md#%E6%89%8B%E6%9C%BA%E7%9A%84%E4%B8%AD%E8%BD%AC%E6%9C%8D%E5%8A%A1%E5%99%A8");
    }

    #[test]
    fn the_vectors_hold() {
        let vectors: Value = serde_json::from_str(include_str!("../data/remote_vectors.json")).unwrap();
        assert_eq!(vectors["salt"].as_str().unwrap().as_bytes(), SALT);
        let cases = vectors["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 2);
        for case in cases {
            let secret: [u8; 32] = hex(case["secretHex"].as_str().unwrap()).try_into().unwrap();
            assert_eq!(crate::imagegen::unbase64(case["secret"].as_str().unwrap()).unwrap(), secret);
            let keys = Keys::of(&secret);
            assert_eq!(keys.room, case["room"].as_str().unwrap());
            assert_eq!(keys.token, case["relayToken"].as_str().unwrap());
            assert_eq!(keys.to_desk.to_vec(), hex(case["keyToDesk"].as_str().unwrap()));
            assert_eq!(keys.to_phone.to_vec(), hex(case["keyToPhone"].as_str().unwrap()));
            for frame in case["frames"].as_array().unwrap() {
                let to = if frame["to"] == "desk" { Side::Desk } else { Side::Phone };
                let (plain, sealed) = (hex(frame["plain"].as_str().unwrap()), hex(frame["sealed"].as_str().unwrap()));
                let nonce: [u8; 12] = hex(frame["nonce"].as_str().unwrap()).try_into().unwrap();
                assert_eq!(keys.seal_with(to, &nonce, &plain), sealed);
                assert_eq!(keys.open(to, &sealed).unwrap(), plain);
                // Not for the other side, nor once a byte changed.
                assert!(keys.open(to.other(), &sealed).is_none());
                let mut bent = sealed.clone();
                bent[20] ^= 1;
                assert!(keys.open(to, &bent).is_none());
                let opened = keys.open_frame(to, &sealed).unwrap();
                assert_eq!(opened.head, serde_json::from_str::<Value>(frame["head"].as_str().unwrap()).unwrap());
                assert_eq!(opened.body, hex(frame["body"].as_str().unwrap()));
                // What this side writes of the frame is the frame again.
                assert_eq!(Frame::from_bytes(&opened.to_bytes()).unwrap(), opened);
            }
        }
        // Sealed with a nonce of its own each time.
        let keys = Keys::of(&[7; 32]);
        let (one, two) = (keys.seal(Side::Desk, b"x"), keys.seal(Side::Desk, b"x"));
        assert_ne!(one, two);
        assert_eq!(keys.open(Side::Desk, &two).unwrap(), b"x");
        assert!(!format!("{keys:?}").contains(&keys.token));
    }

    #[test]
    fn a_frame_that_is_not_one_is_none() {
        assert!(Frame::from_bytes(&[0, 0]).is_none());
        assert!(Frame::from_bytes(&[0, 0, 0, 9, b'{', b'}']).is_none());
        assert!(Frame::from_bytes(&[0, 0, 0, 2, b'[', b']']).is_none());
        assert_eq!(Frame::from_bytes(&[0, 0, 0, 2, b'{', b'}', 1, 2]).unwrap(), Frame { head: json!({}), body: vec![1, 2] });
    }

    #[test]
    fn a_link_is_read_back() {
        let link = Link::new("https://relay.example.invalid/", "Zhou 的 MacBook & 办公室").unwrap();
        let url = link.url();
        assert!(url.starts_with("wisp-study://pair?relay=https%3A%2F%2Frelay.example.invalid&secret="));
        assert!(!url.contains(' ') && !url.contains('+'));
        let read = Link::parse(&url).unwrap();
        assert_eq!(read, link);
        assert_eq!(read.keys(), link.keys());
        // The vectors' secret as a link carries it.
        let given = Link::parse("wisp-study://pair?relay=https%3A%2F%2Fr.example&secret=AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8&name=Desk").unwrap();
        assert_eq!(given.keys().room, "2352596c5409e811f36b67fe5b41b6c7");
        for bad in ["https://example.com", "wisp-study://pair?relay=https%3A%2F%2Fr&secret=AAEC", "wisp-study://pair?secret=AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8", "wisp-study://pair?relay=ftp%3A%2F%2Fr&secret=AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"] {
            assert!(Link::parse(bad).is_err(), "{bad}");
        }
        assert!(!format!("{link:?}").contains(&crate::oauth::base64url(&link.secret)));
    }

    #[test]
    fn a_link_may_offer_the_computers_own_relay() {
        let link = Link::new("https://relay.example.org", "Desk").unwrap().with_near("http://desk.local:4880/");
        let url = link.url();
        assert!(url.ends_with("&near=http%3A%2F%2Fdesk.local%3A4880"), "{url}");
        let read = Link::parse(&url).unwrap();
        assert_eq!((read.relay.as_str(), read.near.as_str()), ("https://relay.example.org", "http://desk.local:4880"));
        assert_eq!(read, link);
        // Its own relay alone is `relay`, with no `near`; the same twice is said once.
        let alone = Link::new("http://192.168.1.20:4880", "Desk").unwrap();
        assert!(!alone.url().contains("near="));
        assert_eq!(alone.clone().with_near("http://192.168.1.20:4880").near, "");
        assert_eq!(Link::parse(&alone.url()).unwrap().relay, "http://192.168.1.20:4880");
        // A `near` that may not be a relay is passed over; the link still pairs through `relay`.
        let odd = format!("{}&near=http%3A%2F%2Fexample.com", Link::new("https://r.example", "Desk").unwrap().url());
        assert_eq!(Link::parse(&odd).unwrap().near, "");
        // Plain http is a relay only on the local network.
        let secret = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
        assert!(Link::parse(&format!("wisp-study://pair?relay=http%3A%2F%2Fexample.com&secret={secret}")).is_err());
        for (url, allowed) in [("https://relay.example.org", true), ("http://127.0.0.1:4879", true), ("http://10.0.0.8:4880", true), ("http://169.254.3.1", true), ("http://desk.local:4880", true), ("http://[fe80::1]:4880", true), ("http://[::1]:4880", true), ("http://8.8.8.8", false), ("http://example.com", false), ("http://", false), ("ftp://desk.local", false)] {
            assert_eq!(relay_allowed(url), allowed, "{url}");
        }
        assert_eq!((host_of("http://user@desk.local:4880/x"), host_of("http://[fe80::1]:4880"), host_of("https://r.example")), ("desk.local", "fe80::1", "r.example"));
        // A pairing answers on the relay it was paired through and on the computer's own while it runs one.
        let phone = Phone::waiting(&link);
        assert_eq!(phone.near, "http://desk.local:4880");
        assert_eq!(phone.relays(None, None), vec!["https://relay.example.org"]);
        assert_eq!(phone.relays(None, Some("http://desk.local:4880/")), vec!["https://relay.example.org", "http://desk.local:4880"]);
        let own = Phone::waiting(&alone);
        assert_eq!(own.relays(None, Some("http://192.168.1.20:4880")), vec!["http://192.168.1.20:4880"]);
        assert_eq!(Phone::default().relays(None, None), vec![RELAY]);
        // And on the far relay the computer uses now, when it is another: a phone paired through the computer's own
        // relay alone, or through an earlier relay, is answered where `hello` tells it to go.
        assert_eq!(own.relays(Some("https://relay.example.org/"), Some("http://192.168.1.20:4880")), vec!["http://192.168.1.20:4880", "https://relay.example.org"]);
        assert_eq!(phone.relays(Some("https://relay.example.org"), None), vec!["https://relay.example.org"]);
        // A settings file of an earlier build has no `near`, and one without writes none.
        let earlier: Phone = serde_json::from_value(json!({"secret": "s", "relay": "https://r"})).unwrap();
        assert!(earlier.near.is_empty() && serde_json::to_value(&earlier).unwrap().get("near").is_none());
    }

    #[test]
    fn a_repeated_id_by_another_relay_is_moved() {
        let mut seen = Seen::default();
        assert_eq!(seen.arrived("a", 0), Arrived::New);
        assert_eq!(seen.arrived("a", 0), Arrived::Again);
        assert_eq!(seen.arrived("a", 1), Arrived::Moved);
        assert_eq!(seen.arrived("a", 1), Arrived::Again);
        assert_eq!(seen.arrived("a", 0), Arrived::Moved);
    }

    #[test]
    fn a_phone_is_kept_and_let_go() {
        let link = Link::new("https://r.example", "Desk").unwrap();
        let mut phone = Phone::waiting(&link);
        assert_eq!(phone.keys().unwrap(), link.keys());
        assert!(!phone.expired());
        phone.paired_at = "2020-01-01T00:00:00.000Z".into();
        assert!(phone.expired());
        phone.device = "D".into();
        assert!(!phone.expired());
        // Settings written before phones were paired read as none.
        let settings: crate::settings::Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.phones.is_empty());
        let kept = serde_json::to_value(&phone).unwrap();
        assert_eq!(serde_json::from_value::<Phone>(kept).unwrap(), phone);
    }

    #[test]
    fn the_phone_may_only_read() {
        let catalog = tools::catalog();
        for name in ALLOWED {
            let tool = catalog.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("{name} is a tool"));
            assert!(!tool.writes && !tool.confirm, "{name}");
        }
    }

    #[test]
    fn a_repeated_id_is_seen() {
        let mut seen = Seen::default();
        assert!(seen.first("a"));
        assert!(!seen.first("a"));
        for n in 0..IDS_KEPT { seen.first(&n.to_string()); }
        // Kept no longer than `IDS_KEPT` requests.
        assert!(seen.first("a"));
        assert!(!seen.first(&(IDS_KEPT - 1).to_string()));
    }

    #[test]
    fn a_phone_of_an_earlier_settings_file_has_no_platform() {
        let phone: Phone = serde_json::from_value(json!({"device": "D", "name": "P", "secret": "s", "relay": "https://r", "pairedAt": "2026-12-01T00:00:00Z"})).unwrap();
        assert_eq!((phone.device.as_str(), phone.platform.as_str()), ("D", ""));
        // And one that did not say writes none.
        assert!(serde_json::to_value(&phone).unwrap().get("platform").is_none());
        let said = Phone { platform: "ios".into(), ..phone };
        assert_eq!(serde_json::to_value(&said).unwrap()["platform"], "ios");
    }

    #[test]
    fn an_android_phone_is_told_the_near_relay_by_address() {
        let no_fetch = |_: &str| -> Result<String, String> { Err("offline".into()) };
        let no_download = |_: &str| -> Result<Vec<u8>, String> { Err("offline".into()) };
        let root = std::path::PathBuf::from("unused");
        let desk = Desk { room: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", root: &root, name: "desk", app: "0", device: "", near: Some("http://desk.local:4880"), near_address: Some("http://192.168.1.20:4880"), far: None, fetch: &no_fetch, download: &no_download, reach: tools::Reach::default() };
        let device = |platform: &str| Device { id: "D".into(), platform: platform.into(), ..Default::default() };
        assert_eq!(desk.near_for(&device("android")), Some("http://192.168.1.20:4880"));
        // An iPhone looks the name up, which stays when the address changes; a phone that did not say is taken as one.
        for other in ["ios", ""] { assert_eq!(desk.near_for(&device(other)), Some("http://desk.local:4880"), "{other}") }
        // A computer whose relay is by its address already has none beside it.
        let by_address = Desk { near: Some("http://192.168.1.20:4880"), near_address: None, ..desk };
        assert_eq!(by_address.near_for(&device("android")), Some("http://192.168.1.20:4880"));
        assert_eq!(Desk { near: None, ..by_address }.near_for(&device("android")), None);
    }

    #[test]
    fn a_request_is_read() {
        let hello = request(&json!({"v": 1, "id": "a1", "do": "hello", "device": {"id": "D", "name": "Pixel", "app": "1.0", "platform": "android"}})).unwrap();
        assert_eq!(hello, Request::Hello { id: "a1".into(), device: Device { id: "D".into(), name: "Pixel".into(), app: "1.0".into(), platform: "android".into(), ..Default::default() } });
        let Request::Hello { device, .. } = hello else { unreachable!() };
        assert_eq!(device.platform(), Some("android"));
        // A platform not known, or none, is passed over; the hello is read all the same.
        for device in [json!({"id": "D", "name": "P", "app": "1.0", "platform": "harmony"}), json!({"id": "D", "name": "P", "app": "1.0"})] {
            let Ok(Request::Hello { device, .. }) = request(&json!({"v": 1, "id": "a2", "do": "hello", "device": device})) else { panic!("hello not read") };
            assert_eq!(device.platform(), None);
        }
        let ask = request(&json!({"v": 1, "id": "a2", "do": "ask", "library": "L", "paper": null, "conversation": "", "text": "Why?", "more": 1})).unwrap();
        assert_eq!(ask, Request::Ask(Ask { id: "a2".into(), library: "L".into(), paper: None, conversation: None, text: "Why?".into(), quotes: vec![], pictures: vec![] }));
        // 引用给助手 and 框一块问: passages quoted with their pages, pictures in the body one after another.
        let head = json!({"v": 1, "id": "a3", "do": "ask", "library": "L", "paper": "P", "text": "这里说的是什么？",
            "quotes": [{"text": "  WOX5 keeps the cells around it  ", "page": 3}, {"text": "", "page": 4}, {"text": "over a break", "page": 5, "last": 6, "file": "R-2", "paper": "P-2"}],
            "pictures": [{"mimeType": "image/png", "size": 3}, {"mimeType": "image/jpeg", "size": 2}]});
        let Ok(Request::Ask(ask)) = request_of(&Frame { head: head.clone(), body: b"pngjp".to_vec() }) else { panic!("ask not read") };
        assert_eq!(ask.quotes, [Quote { paper: None, file: String::new(), page: 3, last: 3, text: "WOX5 keeps the cells around it".into() }, Quote { paper: Some("P-2".into()), file: "R-2".into(), page: 5, last: 6, text: "over a break".into() }]);
        assert_eq!(ask.pictures, [Picture { mime_type: "image/png".into(), bytes: b"png".to_vec() }, Picture { mime_type: "image/jpeg".into(), bytes: b"jp".to_vec() }]);
        // The head alone has the quotes and no pictures; a frame without pictures has none.
        let Ok(Request::Ask(alone)) = request(&head) else { panic!() };
        assert!(alone.pictures.is_empty() && alone.quotes.len() == 2);
        let Ok(Request::Ask(plain)) = request_of(&Frame::new(json!({"v": 1, "id": "a4", "do": "ask", "library": "L", "text": "Why?"}))) else { panic!() };
        assert!(plain.quotes.is_empty() && plain.pictures.is_empty());
        // Past the bounds, or not what the head says, it is refused with a sentence for the person.
        let refused = |head: Value, body: &[u8]| -> String {
            let Err(Some(answer)) = request_of(&Frame { head, body: body.to_vec() }) else { panic!("not refused") };
            assert_eq!(answer.head["code"], REFUSED);
            answer.head["error"].as_str().unwrap().to_string()
        };
        let ask = |quotes: Value, pictures: Value| json!({"v": 1, "id": "a5", "do": "ask", "library": "L", "text": "?", "quotes": quotes, "pictures": pictures});
        let many: Vec<Value> = (0..=QUOTES_MOST).map(|n| json!({"text": format!("q{n}"), "page": 1})).collect();
        assert!(refused(ask(json!(many), json!([])), b"").contains("最多带 6 段"));
        assert!(refused(ask(json!([{"text": "长".repeat(QUOTE_CHARS_MOST + 1), "page": 1}]), json!([])), b"").contains("太长"));
        let five: Vec<Value> = (0..=PICTURES_MOST).map(|_| json!({"mimeType": "image/png", "size": 1})).collect();
        assert!(refused(ask(json!([]), json!(five)), b"12345").contains("最多带 4 张"));
        assert!(refused(ask(json!([]), json!([{"mimeType": "image/gif", "size": 2}])), b"gi").contains("JPEG 或 PNG"));
        assert!(refused(ask(json!([]), json!([{"mimeType": "image/png", "size": 4}])), b"png").contains("没有完整"));
        assert!(refused(ask(json!([]), json!([{"mimeType": "image/png", "size": 2}])), b"png").contains("没有完整"));
        assert!(refused(ask(json!([]), json!([])), b"stray").contains("没有完整"));
        let big = vec![0u8; PICTURE_BYTES_MOST + 1];
        assert!(refused(ask(json!([]), json!([{"mimeType": "image/jpeg", "size": big.len()}])), &big).contains("384 KB"));
        assert_eq!(takes()["pictureBytes"], json!(PICTURE_BYTES_MOST));
        assert_eq!(request(&json!({"v": 1, "do": "hello"})).unwrap_err(), None);
        let newer = request(&json!({"v": 2, "id": "a3", "do": "hello"})).unwrap_err().unwrap();
        assert_eq!(newer.head["code"], TOO_NEW);
        let unknown = request(&json!({"v": 1, "id": "a4", "do": "star"})).unwrap_err().unwrap();
        assert_eq!((unknown.head["re"].as_str(), unknown.head["code"].as_str()), (Some("a4"), Some(REFUSED)));
    }

    fn sources() -> Vec<Source> {
        vec![
            Source { label: "P1".into(), paper_id: "P-a".into(), title: "A".into(), ..Default::default() },
            Source { label: "P2".into(), paper_id: "P-b".into(), title: "B".into(), library: "L-other".into(), library_name: "根".into() },
        ]
    }

    fn no_attachment(_: &str, _: &str, _: usize) -> Option<String> {
        None
    }

    #[test]
    fn a_label_becomes_a_link() {
        let text = "Roots sense water [P1 p.5 \"the root *bends*\"], as [P2, P1] and [P1 S2 p.3] say; [P9] is unknown and [1] is no label.";
        let shown = shown(text, &sources(), "L-1", &|_, paper, n| (paper == "P-a" && n == 2).then(|| "R-2".to_string()));
        assert_eq!(shown, "Roots sense water [P1 p.5 “the root \\*bends\\*”](wisp-study://open?library=L-1&paper=P-a&page=5&quote=the%20root%20%2Abends%2A), as [P2（根）](wisp-study://open?library=L-other&paper=P-b), [P1](wisp-study://open?library=L-1&paper=P-a) and [P1 S2 p.3](wisp-study://open?library=L-1&paper=P-a&page=3&file=R-2) say; [P9] is unknown and [1] is no label.");
        // Every link is one the window opens.
        for address in shown.split("](").skip(1).map(|rest| &rest[..rest.find(')').unwrap()]) {
            let target = crate::openlink::parse(address).unwrap();
            assert!(target.paper.starts_with("P-"));
        }
    }

    #[test]
    fn what_was_sent_is_the_beginning_of_what_comes() {
        let texts = [
            "Roots sense water [P1 p.5 \"the root bends\"], and [P2] agrees.",
            "One [P1 \"a\" b] then more \"c\"] and [P2 p.2].",
            "Nested [a [P1] b] and [P2 \"x [y] z\"] end [P1",
            "中文的回答 [P1 p.3 “根向水生长”]。还有 [P2、P1]。",
            "A [link](https://example.com) and [ ] boxes [P1].",
        ];
        for text in texts {
            let whole = shown(text, &sources(), "L", &no_attachment);
            let ends: Vec<usize> = (0..=text.len()).filter(|at| text.is_char_boundary(*at)).collect();
            let mut showing = Showing::default();
            let mut sent = String::new();
            let mut before = String::new();
            for &end in &ends {
                let so_far = shown_so_far(&text[..end], &sources(), "L", &no_attachment);
                assert!(so_far.starts_with(&before), "{text:?} at {end}: {before:?} then {so_far:?}");
                assert!(whole.starts_with(&so_far), "{text:?} at {end}: {so_far:?} against {whole:?}");
                sent.push_str(&showing.more(&text[..end], &sources(), "L", &no_attachment));
                assert_eq!(sent, so_far);
                before = so_far;
            }
        }
        // A label cut short is held back, not sent as another.
        assert_eq!(shown_so_far("see [P1", &sources(), "L", &no_attachment), "see ");
        assert_eq!(settled("plain text"), 10);
    }

    #[test]
    fn a_phone_adds_a_paper_by_its_number_or_its_page() {
        let doi = |d: &str| Some(Adding::Id(Identifier::Doi(d.into())));
        let page = |u: &str| Some(Adding::Address(u.into()));
        assert_eq!(adding(" 10.1038/s41586-020-2649-2 "), doi("10.1038/s41586-020-2649-2"));
        assert_eq!(adding("https://doi.org/10.1038/S41586-020-2649-2"), doi("10.1038/s41586-020-2649-2"));
        assert_eq!(adding("PMID: 32939066"), Some(Adding::Id(Identifier::Pmid("32939066".into()))));
        assert_eq!(adding("https://pubmed.ncbi.nlm.nih.gov/32939066/"), Some(Adding::Id(Identifier::Pmid("32939066".into()))));
        assert_eq!(adding("A title https://pubmed.ncbi.nlm.nih.gov/32939066/?utm_source=x#abstract"), Some(Adding::Id(Identifier::Pmid("32939066".into()))));
        // A page shared from a browser comes with its title; the address is taken, its full stop left.
        assert_eq!(adding("Array programming with NumPy | Nature https://www.nature.com/articles/s41586-020-2649-2."), page("https://www.nature.com/articles/s41586-020-2649-2"));
        assert_eq!(adding("arXiv:2401.01234v2"), page("https://arxiv.org/abs/2401.01234v2"));
        assert_eq!(adding("看看 2312.12345 这篇"), page("https://arxiv.org/abs/2312.12345"));
        assert_eq!(adding("arxiv:1501.0001"), page("https://arxiv.org/abs/1501.0001"));
        // A DOI printed inside a longer text.
        assert_eq!(adding("Harris CR et al. Nature 2020. doi:10.1038/s41586-020-2649-2"), doi("10.1038/s41586-020-2649-2"));
        // A title alone, a decimal, nothing: not looked for.
        assert_eq!(adding("Array programming with NumPy"), None);
        assert_eq!(adding("price 2023.1234"), None);
        assert_eq!(adding("  "), None);
    }

    /// The PDF reader's layout: a two-column paper's pieces in reading order, its figure, citations and references, as a
    /// phone's `call` is answered; a paper without a PDF is `not_found`, and a phone of an older computer is refused.
    #[test]
    fn a_phone_reads_a_papers_layout() {
        let base = std::env::temp_dir().join(format!("wisp-remote-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("WispStudy");
        std::fs::create_dir_all(&root).unwrap();
        let info = crate::libraries::create(&root, "根尖", "", "teal").unwrap();
        let mut store = crate::store::Store::open(&info.dir).unwrap();
        // The second entry of the paper's list is a paper of the library; the third paper has no PDF.
        let titles = ["Roots in two columns of soil", "The hairs of roots in dry sand", "No file"];
        let added = store.import_papers(titles.iter().map(|title| crate::model::Paper { title: title.to_string(), ..Default::default() }).collect()).unwrap().added;
        let (paper, cited, bare) = (&added[0], &added[1], &added[2]);
        let source = base.join("paper.pdf");
        std::fs::write(&source, crate::pagemap::tests::two_column_paper()).unwrap();
        let file = store.import_file(&paper.id, &source, "fulltext").unwrap();
        drop(store);
        let no_fetch = |_: &str| -> Result<String, String> { Err("offline".into()) };
        let no_download = |_: &str| -> Result<Vec<u8>, String> { Err("offline".into()) };
        let desk = Desk { room: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", root: &root, name: "desk", app: "0", device: "", near: None, near_address: None, far: None, fetch: &no_fetch, download: &no_download, reach: tools::Reach::default() };
        let ask = |paper: &str| {
            let mut frames = vec![];
            answer(&Request::Call { id: "r1".into(), tool: "read_layout".into(), args: json!({"library": info.id, "paperId": paper}) }, &desk, &mut |frame| { frames.push(frame); true });
            frames.remove(0).head
        };
        let head = ask(&paper.id);
        let layout = &head["ok"];
        assert_eq!((layout["columns"].clone(), layout["resourceId"].clone()), (json!(2), json!(file.id)), "{head}");
        let kinds = |page: usize| layout["pages"][page]["pieces"].as_array().unwrap().iter().map(|piece| piece["kind"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(kinds(0), ["across", "column", "column"]);
        assert_eq!(kinds(1), ["column", "column", "figure", "column", "column"]);
        assert_eq!(layout["figures"][0]["label"], "Fig. 1");
        assert_eq!(layout["cites"][1]["numbers"], json!([2, 3]));
        assert_eq!(layout["references"][1]["paperId"], json!(cited.id));
        assert_eq!(ask(&bare.id)["code"], NOT_FOUND);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn adding_and_a_podcast_are_requests_of_their_own() {
        let head = json!({"v": 1, "id": "a1", "do": "add", "library": "L", "text": "10.1/abc"});
        assert_eq!(request(&head), Ok(Request::Add { id: "a1".into(), library: "L".into(), text: "10.1/abc".into(), article: None, whole: false, tag: String::new() }));
        let head = json!({"v": 1, "id": "a1", "do": "add", "library": "L", "text": "https://example.org/a", "whole": true, "tag": " #知识库 "});
        let Ok(Request::Add { whole: true, tag, .. }) = request(&head) else { panic!() };
        assert_eq!(tag, "知识库");
        let head = json!({"v": 1, "id": "p1", "do": "podcast", "library": "L", "paper": "P"});
        assert_eq!(request(&head), Ok(Request::Podcast { id: "p1".into(), library: "L".into(), paper: "P".into() }));
    }

    #[test]
    fn a_phone_of_an_earlier_version_still_opens_a_paper() {
        // Before 0.40.0 a phone named the paper of get_paper `id`.
        let head = json!({"v": 1, "id": "c1", "do": "call", "tool": "get_paper", "args": {"library": "L", "id": "P-1"}});
        assert_eq!(request(&head), Ok(Request::Call { id: "c1".into(), tool: "get_paper".into(), args: json!({"library": "L", "paperId": "P-1"}) }));
        // The name of now is left as it is, and other tools are not read anew.
        let head = json!({"v": 1, "id": "c2", "do": "call", "tool": "get_paper", "args": {"library": "L", "paperId": "P-2", "id": "x"}});
        assert_eq!(request(&head), Ok(Request::Call { id: "c2".into(), tool: "get_paper".into(), args: json!({"library": "L", "paperId": "P-2", "id": "x"}) }));
        let head = json!({"v": 1, "id": "c3", "do": "call", "tool": "list_figures", "args": {"library": "L", "id": "P-3"}});
        assert_eq!(request(&head), Ok(Request::Call { id: "c3".into(), tool: "list_figures".into(), args: json!({"library": "L", "id": "P-3"}) }));
    }

    #[test]
    fn an_article_names_its_papers_in_the_order_it_names_them() {
        let read = webpage::Article {
            text: "解读 arXiv:2401.01234 的方法，原文 https://doi.org/10.1038/s41586-020-2649-2 ，另一篇 PMID: 32939066，再提 10.1038/S41586-020-2649-2。".into(),
            links: vec!["https://pubmed.ncbi.nlm.nih.gov/32939066/".into(), "https://arxiv.org/abs/2312.12345".into(), "https://mp.weixin.qq.com/s/x".into()],
            ..Default::default()
        };
        assert_eq!(papers_named(&read), vec![
            Adding::Address("https://arxiv.org/abs/2401.01234".into()),
            Adding::Id(Identifier::Doi("10.1038/s41586-020-2649-2".into())),
            Adding::Id(Identifier::Pmid("32939066".into())),
            Adding::Address("https://arxiv.org/abs/2312.12345".into()),
        ]);
        assert!(papers_named(&webpage::Article { text: "一篇没有编号的随笔，2024.5 万字".into(), ..Default::default() }).is_empty());
    }

    /// A data folder with one library, its id, and a desk on it whose network gives `pages` by address.
    fn desk_with(pages: Vec<(&'static str, &'static str)>) -> (std::path::PathBuf, String, impl Fn(&str) -> Result<Vec<u8>, String>) {
        let root = std::env::temp_dir().join(format!("wisp-remote-{}", crate::model::new_id("T")));
        let info = crate::libraries::create(&root, "收集", "", "blue").unwrap();
        let download = move |url: &str| pages.iter().find(|(address, _)| *address == url).map(|(_, page)| page.as_bytes().to_vec()).ok_or_else(|| "连不上".to_string());
        (root, info.id, download)
    }

    #[test]
    fn a_phone_screens_the_queue_and_takes_a_decision_back() {
        let (root, library, download) = desk_with(vec![]);
        let fetch = |_: &str| -> Result<String, String> { Err("连不上".into()) };
        let desk = Desk { room: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", root: &root, name: "Mac", app: "1", device: "", near: None, near_address: None, far: None, fetch: &fetch, download: &download, reach: Reach::default() };
        let info = tools::find_library(&root, &library).unwrap();
        let ids: Vec<String> = {
            let mut store = Store::open(&info.dir).unwrap();
            let ids: Vec<String> = ["Unsure", "Roots", "Leaves"].iter().map(|title| store.add_paper(crate::model::Paper { title: title.to_string(), screening: "pending".into(), ..Default::default() }).unwrap().id).collect();
            for (id, verdict, sure) in [(&ids[1], "included", 0.9), (&ids[2], "irrelevant", 0.8)] {
                store.save_suggestion(&mut crate::store::Suggestion { paper_id: id.clone(), verdict: verdict.into(), reason: format!("{verdict} by the goal"), confidence: Some(sure), ..Default::default() }).unwrap();
            }
            ids
        };
        // The queue as 筛选 has it: the suggested ones first, those without a suggestion last.
        let queue = tools::call(&root, "screening_queue", &json!({"library": library}), &fetch, &download).unwrap();
        let titles: Vec<&str> = queue["papers"].as_array().unwrap().iter().map(|p| p["title"].as_str().unwrap()).collect();
        assert_eq!((titles, queue["total"].as_u64(), queue["counts"].clone()), (vec!["Roots", "Leaves", "Unsure"], Some(3), json!({"included": 1, "irrelevant": 1, "none": 1})));
        assert_eq!(queue["papers"][0]["suggestion"]["verdict"], "included");
        let only = tools::call(&root, "screening_queue", &json!({"library": library, "group": "none", "limit": 1}), &fetch, &download).unwrap();
        assert_eq!((only["papers"][0]["title"].as_str(), only["matching"].as_u64()), (Some("Unsure"), Some(1)));
        // What the phone holds is left out before the page: the next page begins after it, whatever has arrived.
        let after = tools::call(&root, "screening_queue", &json!({"library": library, "skip": [ids[1], "P-none"], "limit": 1}), &fetch, &download).unwrap();
        assert_eq!((after["papers"][0]["title"].as_str(), after["skipped"].as_u64(), after["matching"].as_u64()), (Some("Leaves"), Some(1), Some(3)));
        assert_eq!(queue["skipped"].as_u64(), Some(0));
        let answer = |request: Request| { let mut said = None; answer(&request, &desk, &mut |frame: Frame| { said = Some(frame.head); true }); said.unwrap() };
        let head = |head: Value| request(&head).unwrap();
        // Taken as suggested: the reason is the assistant's. A second decision goes onto the same write.
        let first = answer(head(json!({"v": 1, "id": "s1", "do": "screen", "library": library, "paper": ids[1], "status": "included"})));
        let write = first["ok"]["write"].as_i64().unwrap();
        assert_eq!((first["ok"]["screening"].as_str(), first["ok"]["was"].as_str(), first["ok"]["left"].as_u64()), (Some("included"), Some("pending"), Some(2)));
        let second = answer(head(json!({"v": 1, "id": "s2", "do": "screen", "library": library, "paper": ids[0], "status": "uncertain", "write": write})));
        assert_eq!((second["ok"]["write"].as_i64(), second["ok"]["left"].as_u64()), (Some(write), Some(1)));
        let store = Store::open(&info.dir).unwrap();
        assert_eq!(store.get_paper(&ids[1]).unwrap().screening_reason, "included by the goal");
        let writes = store.screening_writes().unwrap();
        assert_eq!((writes.len(), writes[0].kind.as_str(), writes[0].papers()), (1, "phone", 2));
        // Taken back, the last first; then the one before; then nothing is left.
        let back = answer(head(json!({"v": 1, "id": "u1", "do": "unscreen", "library": library, "write": write})));
        assert_eq!((back["ok"]["paper"].as_str(), back["ok"]["back"].as_bool(), back["ok"]["screening"].as_str(), back["ok"]["left"].as_u64()), (Some(ids[0].as_str()), Some(true), Some("pending"), Some(2)));
        answer(head(json!({"v": 1, "id": "u2", "do": "unscreen", "library": library, "write": write})));
        assert_eq!(answer(head(json!({"v": 1, "id": "u3", "do": "unscreen", "library": library, "write": write})))["ok"]["paper"], Value::Null);
        assert_eq!(Store::open(&info.dir).unwrap().get_paper(&ids[1]).unwrap().screening, "pending");
        // Not a decision, a paper not there, a library not there.
        assert_eq!(answer(head(json!({"v": 1, "id": "x1", "do": "screen", "library": library, "paper": ids[1], "status": "pending"})))["code"], REFUSED);
        assert_eq!(answer(head(json!({"v": 1, "id": "x2", "do": "screen", "library": library, "paper": "P-none", "status": "included"})))["code"], NOT_FOUND);
        assert_eq!(answer(head(json!({"v": 1, "id": "x3", "do": "screen", "library": "none", "paper": ids[1], "status": "included"})))["code"], NOT_FOUND);
        // Several decisions in one request, onto one write, in order; a paper gone is passed over and named.
        let many = answer(head(json!({"v": 1, "id": "m1", "do": "screen", "library": library, "decisions": [{"paper": ids[2], "status": "irrelevant"}, {"paper": "P-none", "status": "included"}, {"paper": ids[1], "status": "uncertain"}]})));
        assert_eq!((many["ok"]["paper"].as_str(), many["ok"]["screening"].as_str(), many["ok"]["papers"].clone(), many["ok"]["missing"].clone(), many["ok"]["most"].as_u64()), (Some(ids[1].as_str()), Some("uncertain"), json!([ids[2], ids[1]]), json!(["P-none"]), Some(SCREEN_MOST as u64)));
        let store = Store::open(&info.dir).unwrap();
        assert_eq!((store.get_paper(&ids[2]).unwrap().screening.as_str(), store.screening_writes().unwrap()[0].papers()), ("irrelevant", 2));
        // The same request again, as a phone sends it when its answer was lost (the desk restarted meanwhile, so nothing
        // of it is kept in memory): the same answer, nothing written twice.
        let again = answer(head(json!({"v": 1, "id": "m1", "do": "screen", "library": library, "decisions": [{"paper": ids[2], "status": "irrelevant"}, {"paper": "P-none", "status": "included"}, {"paper": ids[1], "status": "uncertain"}]})));
        assert_eq!((again["ok"]["write"].clone(), again["ok"]["was"].as_str(), again["ok"]["papers"].clone()), (many["ok"]["write"].clone(), many["ok"]["was"].as_str(), many["ok"]["papers"].clone()));
        let lines = |store: &Store| store.screening_writes().unwrap().iter().map(|w| w.papers()).sum::<usize>();
        assert_eq!(lines(&Store::open(&info.dir).unwrap()), lines(&store));
        let first_again = answer(head(json!({"v": 1, "id": "s1", "do": "screen", "library": library, "paper": ids[1], "status": "included"})));
        assert_eq!(first_again["ok"]["write"].as_i64(), Some(write));
        // One undone takes the last of them back.
        let back = answer(head(json!({"v": 1, "id": "m2", "do": "unscreen", "library": library, "write": many["ok"]["write"]})));
        assert_eq!(back["ok"]["paper"].as_str(), Some(ids[1].as_str()));
        // A status not a decision refuses the whole; past the bound, too.
        assert_eq!(answer(head(json!({"v": 1, "id": "m3", "do": "screen", "library": library, "decisions": [{"paper": ids[0], "status": "included"}, {"paper": ids[1], "status": "pending"}]})))["code"], REFUSED);
        assert_eq!(Store::open(&info.dir).unwrap().get_paper(&ids[0]).unwrap().screening, "pending");
        let too_many: Vec<Value> = (0..=SCREEN_MOST).map(|_| json!({"paper": ids[0], "status": "included"})).collect();
        assert_eq!(request(&json!({"v": 1, "id": "m4", "do": "screen", "library": library, "decisions": too_many})).unwrap_err().unwrap().head["error"], format!("一次最多送 {SCREEN_MOST} 个判断。"));
        assert_eq!(request(&json!({"v": 1, "id": "m5", "do": "screen", "library": library, "decisions": []})).unwrap_err().unwrap().head["error"], "没有要送的判断。");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_phone_sends_a_file_in_parts_and_it_is_taken_in_once() {
        let (root, library, download) = desk_with(vec![]);
        let fetch = |_: &str| -> Result<String, String> { Err("连不上".into()) };
        let desk = Desk { room: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", root: &root, name: "Mac", app: "1", device: "", near: None, near_address: None, far: None, fetch: &fetch, download: &download, reach: Reach::default() };
        let ris = "TY  - JOUR\nTI  - Roots bend toward water\nAU  - Zhang, Wei\nPY  - 2021\nDO  - 10.1000/roots\nER  - \n\nTY  - JOUR\nTI  - Leaves in shade\nAU  - Li, Na\nPY  - 2020\nER  - \n";
        let bytes = ris.as_bytes();
        let sha: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        let upload = crate::model::new_id("U").replace('-', "");
        let part = |id: &str, from: usize, size: usize| Put { id: id.into(), upload: upload.clone(), library: library.clone(), name: "导出.ris".into(), from: from as u64, size: size as u64, total: bytes.len() as u64, sha256: sha.clone(), body: bytes[from..from + size].to_vec(), page: String::new(), tag: String::new() };
        let answer = |part: Put| { let mut said = None; answer(&Request::Put(part), &desk, &mut |frame: Frame| { said = Some(frame.head); true }); said.unwrap() };
        // Asked how far it came: nothing yet. A part out of place is not written.
        assert_eq!(answer(part("p0", 0, 0))["ok"], json!({"have": 0}));
        assert_eq!(answer(part("p1", 40, 10))["ok"], json!({"have": 0}));
        assert_eq!(answer(part("p2", 0, 40))["ok"], json!({"have": 40}));
        let last = answer(part("p3", 40, bytes.len() - 40));
        assert_eq!((last["ok"]["kind"].as_str(), last["ok"]["outcome"].as_str(), last["ok"]["count"].as_u64(), last["ok"]["held"].as_u64()), (Some("references"), Some("added"), Some(2), Some(0)));
        // The same file sent again, as an outbox does after a lost answer: nothing comes in twice.
        let upload = crate::model::new_id("U").replace('-', "");
        let again = answer(Put { upload, ..part("p4", 0, bytes.len()) });
        assert_eq!((again["ok"]["outcome"].as_str(), again["ok"]["count"].as_u64(), again["ok"]["held"].as_u64()), (Some("held"), Some(0), Some(2)));
        // A file that is neither a PDF nor references, and one broken on the way.
        let other = Put { upload: "u2".into(), name: "photo.jpg".into(), total: 4, size: 4, from: 0, sha256: Sha256::digest(b"\xff\xd8\xff\xe0").iter().map(|b| format!("{b:02x}")).collect(), body: b"\xff\xd8\xff\xe0".to_vec(), ..part("p5", 0, 0) };
        assert_eq!(answer(other)["code"], REFUSED);
        let broken = Put { upload: "u3".into(), total: 4, size: 4, from: 0, sha256: "00".into(), body: b"TY  ".to_vec(), ..part("p6", 0, 0) };
        assert_eq!(answer(broken)["code"], FAILED);
        assert_eq!(answer(Put { upload: "u4".into(), total: UPLOAD_MOST + 1, ..part("p7", 0, 0) })["code"], REFUSED);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_page_the_phone_showed_is_kept_as_it_was() {
        let (root, library, download) = desk_with(vec![("https://lab.example.org/2026", "<html><head><title>一年综述</title></head><body><main><p>正在加载</p></main></body></html>")]);
        let fetch = |_: &str| -> Result<String, String> { Err("连不上".into()) };
        let desk = Desk { room: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", root: &root, name: "Mac", app: "1", device: "", near: None, near_address: None, far: None, fetch: &fetch, download: &download, reach: Reach::default() };
        // Asked by its address first: the computer has only the few words that stand in the page's source.
        let url = "https://lab.example.org/2026";
        let first = add(&desk, &library, url, None, true, "").unwrap();
        assert_eq!((first["outcome"].as_str(), first["title"].as_str()), (Some("added"), Some("一年综述")));
        let send = |upload: &str, title: &str, body: &str, tag: &str| {
            let html = format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{title}</title><meta property=\"og:title\" content=\"{title}\"><meta property=\"og:site_name\" content=\"实验室\"><meta property=\"article:published_time\" content=\"2026-12-17\"></head><body><main>{body}</main></body></html>").into_bytes();
            let sha: String = Sha256::digest(&html).iter().map(|b| format!("{b:02x}")).collect();
            let head = json!({"v": 1, "id": upload, "do": "put", "upload": upload, "library": library, "name": format!("{title}.html"), "part": {"from": 0, "size": html.len(), "total": html.len(), "sha256": sha, "last": true}, "page": {"url": url}, "tag": tag});
            let Ok(Request::Put(mut part)) = request(&head) else { panic!() };
            part.body = html;
            let mut said = None;
            answer(&Request::Put(part), &desk, &mut |frame: Frame| { said = Some(frame.head); true });
            said.unwrap()["ok"].clone()
        };
        // The page as it was shown takes the place of those words, in the same record.
        let page = send("p1", "一年综述", "<h1>一年综述</h1><h2>先说结论</h2><p>湿实验绕不开。</p><table><tr><th>模型</th></tr><tr><td>A</td></tr></table>", "知识库");
        assert_eq!((page["outcome"].as_str(), page["kind"].as_str(), page["paperId"].clone(), page["tag"].as_str()), (Some("added"), Some("article"), first["paperId"].clone(), Some("知识库")));
        let store = Store::open(&tools::find_library(&root, &library).unwrap().dir).unwrap();
        let files = |id: &Value| store.paper_files(id.as_str().unwrap()).unwrap().into_iter().map(|file| file.format).collect::<Vec<_>>();
        assert_eq!(files(&page["paperId"]), ["html"]);
        let text = tools::call(&root, "read_fulltext", &json!({"library": library, "paperId": page["paperId"]}), &fetch, &download).unwrap().to_string();
        assert!(text.contains("湿实验绕不开") && !text.contains("正在加载"), "{text}");
        // Again: held, and nothing beside it. A dialog of the same page is a text of its own.
        assert_eq!((send("p2", "一年综述", "<h1>一年综述</h1><p>湿实验绕不开。</p>", "")["outcome"].as_str(), files(&page["paperId"]).len()), (Some("held"), 1));
        let dialog = send("p3", "一篇精读", "<h2>一篇精读</h2><p>只读这一篇。</p>", "");
        let paper = store.get_paper(dialog["paperId"].as_str().unwrap()).unwrap();
        assert_eq!((dialog["outcome"].as_str(), paper.title.as_str(), paper.journal.as_str(), paper.year, paper.url.as_str()), (Some("added"), "一篇精读", "实验室", Some(2026), url));
        // A page of many papers is kept alone: the first few of them are not what was asked for.
        let many: String = (0..8).map(|n| format!("<p>第 {n} 篇 <a href=\"https://doi.org/10.1000/many.{n}\">原文</a></p>")).collect();
        let list = send("p4", "一百篇", &many, "");
        assert_eq!((list["outcome"].as_str(), list["papers"].as_array().map(Vec::len)), (Some("added"), Some(0)));
        // One that names a paper has it looked up beside the page, as an article's are.
        let one = send("p5", "说一篇", "<p>说的是 <a href=\"https://doi.org/10.1000/one\">它</a>。</p>", "");
        assert_eq!((one["kind"].as_str(), one["papers"].as_array().map(Vec::len)), (Some("article"), Some(1)));
        assert_eq!(send("p6", "空的", "<script>1</script>", "")["outcome"], "not_recognised");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_article_that_names_no_paper_is_kept_with_its_words() {
        let page = r#"<html><head><meta property="og:title" content="读博第三年的一点体会"></head><body>
            <script>var nickname = htmlDecode("实验室日常"); var ct = "1733788800";</script>
            <div id="js_content"><p>写给刚开始做实验的人。</p><p>第二段。</p></div><script></script></body></html>"#;
        let (root, library, download) = desk_with(vec![("https://mp.weixin.qq.com/s/abc", page), ("https://blog.example.org/check", "<html><body>环境异常 完成验证后即可继续访问</body></html>")]);
        let fetch = |_: &str| -> Result<String, String> { Err("连不上".into()) };
        let desk = Desk { room: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", root: &root, name: "Mac", app: "1", device: "", near: None, near_address: None, far: None, fetch: &fetch, download: &download, reach: Reach::default() };
        let read = webpage::article(page, "https://mp.weixin.qq.com/s/abc");
        let row = add(&desk, &library, "https://mp.weixin.qq.com/s/abc", Some(&read), false, "").unwrap();
        assert_eq!((row["outcome"].as_str(), row["kind"].as_str(), row["title"].as_str()), (Some("added"), Some("article"), Some("读博第三年的一点体会")));
        let paper = tools::call(&root, "get_paper", &json!({"library": library, "paperId": row["paperId"]}), &fetch, &download).unwrap();
        assert_eq!((paper["journal"].as_str(), paper["year"].as_i64()), (Some("实验室日常"), Some(2024)));
        let text = tools::call(&root, "read_fulltext", &json!({"library": library, "paperId": row["paperId"]}), &fetch, &download).unwrap();
        assert!(text.to_string().contains("写给刚开始做实验的人"), "{text}");
        assert_eq!(add(&desk, &library, "https://mp.weixin.qq.com/s/abc", Some(&read), false, "").unwrap()["outcome"], "held");
        // A 公众号 article the phone did not read is not asked for (微信 answers no client but a browser): it says so.
        let unread = add(&desk, &library, "看看这篇 https://mp.weixin.qq.com/s/check", None, false, "").unwrap();
        assert_eq!((unread["outcome"].as_str(), unread["reason"].as_str()), (Some("failed"), Some(WECHAT_UNREAD)));
        // A page not reached at all is worth trying again too, not "not recognised".
        assert_eq!(add(&desk, &library, "https://blog.example.org/unreachable", None, false, "").unwrap()["outcome"], "failed");
        // Another site's page is read by the computer, a check in its place worth trying again.
        assert_eq!(add(&desk, &library, "https://blog.example.org/check", None, false, "").unwrap()["outcome"], "failed");
        // The phone's reading as it comes in the request.
        let head = json!({"v": 1, "id": "a2", "do": "add", "library": "L", "text": "https://mp.weixin.qq.com/s/abc", "article": {"title": "T", "site": "号", "date": "2024-12-10", "text": "正文", "links": ["https://doi.org/10.1/x", "javascript:;"]}});
        let Ok(Request::Add { article: Some(said), .. }) = request(&head) else { panic!() };
        assert_eq!((said.year, said.links.len()), (Some(2024), 1));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_article_kept_whole_beside_the_papers_it_names_and_tagged() {
        let (root, library, download) = desk_with(vec![]);
        let fetch = |_: &str| -> Result<String, String> { Err("连不上".into()) };
        let desk = Desk { room: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", root: &root, name: "Mac", app: "1", device: "", near: None, near_address: None, far: None, fetch: &fetch, download: &download, reach: Reach::default() };
        let read = webpage::Article { title: "一篇讲根系的综述解读".into(), site: "植物学报".into(), date: "2024-12-10".into(), year: Some(2024), text: "原文 https://doi.org/10.1000/roots ，值得一读。".into(), ..Default::default() };
        let url = "https://mp.weixin.qq.com/s/roots";
        // Without `whole`, the papers it names are what is added; the article is not kept.
        let row = add(&desk, &library, url, Some(&read), false, "").unwrap();
        assert_ne!(row["kind"], "article");
        assert_eq!(row["papers"].as_array().map(Vec::len), Some(1));
        // With it, the article is a record of its own beside them, and the tag is put on what came in.
        let row = add(&desk, &library, url, Some(&read), true, "知识库").unwrap();
        assert_eq!((row["outcome"].as_str(), row["kind"].as_str(), row["whole"].as_bool(), row["tag"].as_str()), (Some("added"), Some("article"), Some(true), Some("知识库")));
        assert_eq!(row["papers"].as_array().map(Vec::len), Some(1));
        let paper = tools::call(&root, "get_paper", &json!({"library": library, "paperId": row["paperId"]}), &fetch, &download).unwrap();
        assert_eq!((paper["source"].as_str(), paper["tags"].clone()), (Some("网页文章"), json!(["知识库"])));
        let text = tools::call(&root, "read_fulltext", &json!({"library": library, "paperId": row["paperId"]}), &fetch, &download).unwrap();
        assert!(text.to_string().contains("值得一读"), "{text}");
        // Again, the tag written another way: held, and the tag the library has is not put twice.
        let again = add(&desk, &library, url, Some(&read), true, " ＃知识库").unwrap();
        assert_eq!((again["outcome"].as_str(), again["paperId"].clone()), (Some("held"), row["paperId"].clone()));
        let paper = tools::call(&root, "get_paper", &json!({"library": library, "paperId": row["paperId"]}), &fetch, &download).unwrap();
        assert_eq!(paper["tags"], json!(["知识库"]));
        let _ = std::fs::remove_dir_all(&root);
    }
}
