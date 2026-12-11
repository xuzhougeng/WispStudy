//! 局域网牌桌: a game one window runs, played from Wisp Study on other computers of the same network.
//!
//! The window that opens the room (the host) holds the game and decides everything: it alone has the rules, the
//! deal and every hand. A guest joins with the room's code (`Room::join`) and is given a seat and a token; from then
//! on it asks for what its seat may see (`Room::sight_for`, long-polled: `wisp_net::lan` holds the request until the
//! room changes) and sends its decisions, which the host's window checks against the rules as it checks its own. What
//! a seat sees is made by the game's own code (掼蛋: `guandan::lan`), never the game itself: a guest is never sent
//! another seat's cards or what the deal is drawn from, so reading the traffic tells it nothing more.
//!
//! This module is the room without the socket: who sits where, the tokens, who is still there, what each seat is shown
//! and the requests answered, all with the time given (`now`), so a test runs it without a clock or a port. A seat
//! whose guest is away (`present`) is played for by the host's window (the code player) until the guest is back.
//!
//! The routes, all JSON, a guest's token as `Authorization: Bearer`:
//! - `POST /table/join` `{game, code, name}` → `{token, seat, host, game}`; 403 a wrong code, 409 no seat free.
//! - `GET /table/sight?since=<version>` → `{version, sight, closed}`, held until the version is past `since`.
//! - `POST /table/answer` (the game's answer) → `{version}` once the host took it, 409 with the reason it did not.
//! - `POST /table/leave` → `{}`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// The port a room listens on, beside 本机网络's 4880 (`remote::NEAR_PORT`); another when it is taken.
pub const PORT: u16 = 4881;
/// How long a request for the sight is held when nothing changes.
pub const WAIT: Duration = Duration::from_secs(20);
/// A guest not heard from for this long, and not waiting for the sight, is away.
pub const GONE: Duration = Duration::from_secs(12);
/// Wrong codes a room takes before it lets nobody else in by code.
pub const TRIES: usize = 20;
/// The most a request's body may be.
pub const BODY_MOST: usize = 64 << 10;
/// How long a guest's answer waits for the host's window to take it.
pub const ANSWERED_WITHIN: Duration = Duration::from_secs(15);

/// What a guest sends to sit down.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Join {
    pub game: String,
    pub code: String,
    pub name: String,
}

/// What a guest is told when it sat down.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Joined {
    pub token: String,
    pub seat: usize,
    pub host: String,
    pub game: String,
}

/// What the sight request answers: the room's version, what the seat sees, and whether the host closed the room.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub version: u64,
    pub sight: Value,
    pub closed: bool,
}

/// A guest at the table.
#[derive(Clone, Debug)]
pub struct Guest {
    pub seat: usize,
    pub name: String,
    token: String,
    /// When it was last heard from, and how many of its requests for the sight are being held now.
    seen: Instant,
    waiting: usize,
}

/// What the host's window is told of the room.
#[derive(Debug)]
pub enum Heard {
    Joined { seat: usize, name: String },
    Left { seat: usize },
    /// A guest's decision, and where to say whether it was taken: the room's version after it, or the reason.
    Answer { seat: usize, answer: Value, reply: std::sync::mpsc::Sender<Result<u64, String>> },
}

/// A request as the room reads it: the socket has read the head and the body.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    pub method: String,
    pub path: String,
    pub query: String,
    pub token: String,
    pub body: Vec<u8>,
}

/// What the room does with a request.
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// Answer it now.
    Now { status: u16, body: Value },
    /// Hold it until the room's version is past `since` or `WAIT` is over, then answer with the seat's sight.
    Hold { seat: usize, since: u64 },
    /// Hand the seat's answer to the host's window and say what it said.
    Answer { seat: usize, answer: Value },
}

impl Reply {
    pub fn refused(status: u16, sentence: &str) -> Reply {
        Reply::Now { status, body: json!({ "error": sentence }) }
    }
}

pub struct Room {
    /// The game played (`guandan`), and the host's name as the guests are told it.
    pub game: String,
    pub host: String,
    code: String,
    /// The seats guests take, in the order they are given.
    open: Vec<usize>,
    guests: Vec<Guest>,
    version: u64,
    /// What each guest's seat is shown, by seat.
    sights: Vec<(usize, Value)>,
    /// Once the game is dealt, a guest joins only to take back a seat a guest was away from.
    dealt: bool,
    closed: bool,
    wrong: usize,
    /// Who sat down or got up since the host's window was last told (`news`).
    told: Vec<Heard>,
}

/// `count` random bytes as hex, from the system's source.
/// A seed for a game's deal that nothing sent to a guest gives away: drawn from the system's randomness, not the
/// clock a guest could guess within a second. A game's id is drawn apart from it (`game_id`), never made of it.
pub fn seed() -> u64 {
    u64::from_str_radix(&random_hex(8), 16).unwrap_or(0)
}

/// A game's id, `prefix` and random hex: a guest is sent it, so it says nothing of the deal.
pub fn game_id(prefix: &str) -> String {
    format!("{prefix}-{}", random_hex(8))
}

fn random_hex(count: usize) -> String {
    let mut bytes = vec![0u8; count];
    if getrandom::fill(&mut bytes).is_err() {
        // A room is no secret worth refusing a game over: the clock stands in.
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
        for (at, byte) in bytes.iter_mut().enumerate() { *byte = (nanos >> ((at % 16) * 8)) as u8 ^ at as u8 }
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Room {
    /// A room for `game`, its code drawn: four figures, which a person reads out across a table.
    pub fn new(game: &str, host: &str, open: Vec<usize>) -> Room {
        let drawn = u32::from_str_radix(&random_hex(4), 16).unwrap_or(0);
        Room::with_code(game, host, open, &format!("{:04}", drawn % 10_000))
    }

    pub fn with_code(game: &str, host: &str, open: Vec<usize>, code: &str) -> Room {
        Room { game: game.into(), host: host.into(), code: code.into(), open, guests: Vec::new(), version: 1, sights: Vec::new(), dealt: false, closed: false, wrong: 0, told: Vec::new() }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    pub fn guests(&self) -> &[Guest] {
        &self.guests
    }

    pub fn guest(&self, seat: usize) -> Option<&Guest> {
        self.guests.iter().find(|guest| guest.seat == seat)
    }

    /// The seats guests take now, in the order they are given.
    pub fn set_open(&mut self, open: Vec<usize>) {
        self.open = open;
    }

    /// From now on a guest joins only to take back a seat it was away from; `false` when the game is set up again.
    pub fn set_dealt(&mut self, dealt: bool) {
        self.dealt = dealt;
    }

    /// A guest heard from: its seat, and it counts as there.
    pub fn seat_of(&mut self, token: &str, now: Instant) -> Option<usize> {
        if token.is_empty() { return None }
        let guest = self.guests.iter_mut().find(|guest| guest.token == token)?;
        guest.seen = now;
        Some(guest.seat)
    }

    /// Whether the guest of `seat` is at the table: waiting for the sight now, or heard from within `GONE`.
    pub fn present(&self, seat: usize, now: Instant) -> bool {
        self.guest(seat).is_some_and(|guest| guest.waiting > 0 || now.saturating_duration_since(guest.seen) < GONE)
    }

    /// A request for the sight of `seat` begins (`true`) or ends being held.
    pub fn holding(&mut self, seat: usize, on: bool, now: Instant) {
        if let Some(guest) = self.guests.iter_mut().find(|guest| guest.seat == seat) {
            guest.waiting = if on { guest.waiting + 1 } else { guest.waiting.saturating_sub(1) };
            guest.seen = now;
        }
    }

    /// A guest sits down: the code checked, the first open seat with no guest given, or once dealt the first a guest
    /// was away from (an app started again has lost its token, and takes its seat back by the code).
    pub fn join(&mut self, asked: &Join, now: Instant) -> Result<Joined, (u16, String)> {
        if self.closed { return Err((410, "房主已经关掉了这张牌桌。".into())) }
        if asked.game != self.game { return Err((400, format!("这张牌桌打的是{}，不是{}。", game_name(&self.game), game_name(&asked.game)))) }
        if self.wrong >= TRIES { return Err((403, "房间码试错太多次，这张牌桌不再让人用房间码加入。请房主重新开放。".into())) }
        if asked.code.trim() != self.code {
            self.wrong += 1;
            return Err((403, "房间码不对。".into()));
        }
        let seat = if self.dealt {
            self.open.iter().copied().find(|seat| self.guest(*seat).is_some() && !self.present(*seat, now))
                .ok_or((409, "牌局已经开始，没有空出来的座位。".to_string()))?
        } else {
            self.open.iter().copied().find(|seat| self.guest(*seat).is_none()).ok_or((409, "座位已经坐满了。".to_string()))?
        };
        let name: String = asked.name.trim().chars().take(24).collect();
        let name = if name.is_empty() { format!("{seat} 号") } else { name };
        let token = format!("lan_{}", random_hex(16));
        self.guests.retain(|guest| guest.seat != seat);
        self.guests.push(Guest { seat, name, token: token.clone(), seen: now, waiting: 0 });
        self.guests.sort_by_key(|guest| guest.seat);
        self.version += 1;
        self.told.push(Heard::Joined { seat, name: self.guest(seat).map(|guest| guest.name.clone()).unwrap_or_default() });
        Ok(Joined { token, seat, host: self.host.clone(), game: self.game.clone() })
    }

    /// The guest of `token` gets up; its seat is free again before the deal.
    pub fn leave(&mut self, token: &str) -> Option<usize> {
        let at = self.guests.iter().position(|guest| guest.token == token)?;
        let seat = self.guests.remove(at).seat;
        self.version += 1;
        self.told.push(Heard::Left { seat });
        Some(seat)
    }

    /// Who sat down or got up since the last call.
    pub fn news(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.told)
    }

    /// What each guest's seat is shown now; the version goes up when any of it changed, so held requests are answered.
    pub fn show(&mut self, sights: Vec<(usize, Value)>) {
        if sights != self.sights {
            self.sights = sights;
            self.version += 1;
        }
    }

    /// The room is closed: a held request is answered with `closed`, and nobody else joins.
    pub fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            self.version += 1;
        }
    }

    /// What `seat` is shown, with the version it is of.
    pub fn sight_for(&self, seat: usize) -> Seen {
        let sight = self.sights.iter().find(|(at, _)| *at == seat).map_or(Value::Null, |(_, sight)| sight.clone());
        Seen { version: self.version, sight, closed: self.closed }
    }

    /// What is done with a request: answered now, held for the sight, or handed to the host's window.
    pub fn handle(&mut self, asked: &Asked, now: Instant) -> Reply {
        let route = (asked.method.as_str(), asked.path.trim_end_matches('/'));
        if route == ("POST", "/table/join") {
            let Ok(join) = serde_json::from_slice::<Join>(&asked.body) else { return Reply::refused(400, "请求读不出来。") };
            return match self.join(&join, now) {
                Ok(joined) => Reply::Now { status: 200, body: serde_json::to_value(joined).unwrap_or_default() },
                Err((status, sentence)) => Reply::refused(status, &sentence),
            };
        }
        if !["/table/sight", "/table/answer", "/table/leave"].contains(&route.1) { return Reply::refused(404, "没有这个地址。") }
        let Some(seat) = self.seat_of(&asked.token, now) else { return Reply::refused(401, "不在这张牌桌上：请重新加入。") };
        match route {
            ("GET", "/table/sight") => {
                let since = asked.query.split('&').find_map(|pair| pair.strip_prefix("since=")).and_then(|since| since.parse().ok()).unwrap_or(0);
                if self.version > since || self.closed { Reply::Now { status: 200, body: serde_json::to_value(self.sight_for(seat)).unwrap_or_default() } } else { Reply::Hold { seat, since } }
            }
            ("POST", "/table/answer") => match serde_json::from_slice::<Value>(&asked.body) {
                Ok(answer) if !self.closed => Reply::Answer { seat, answer },
                Ok(_) => Reply::refused(410, "房主已经关掉了这张牌桌。"),
                Err(_) => Reply::refused(400, "请求读不出来。"),
            },
            ("POST", "/table/leave") => {
                self.leave(&asked.token);
                Reply::Now { status: 200, body: json!({}) }
            }
            _ => Reply::refused(405, "这个地址不收这种请求。"),
        }
    }
}

fn game_name(game: &str) -> &str {
    match game {
        "guandan" => "掼蛋",
        "werewolf" => "狼人杀",
        other => other,
    }
}

/// The room's address as a person typed it (`192.168.1.5`, `mac-mini.local:4881`, `http://10.0.0.2:4881/`) as a URL
/// with no path; the port `PORT` when none is given.
pub fn address(typed: &str) -> Result<String, String> {
    let typed = typed.trim().trim_end_matches('/');
    let rest = typed.strip_prefix("http://").unwrap_or(typed);
    if rest.is_empty() { return Err("请填房主那边显示的地址。".into()) }
    if rest.starts_with("https://") || rest.contains(['/', '?', '#', ' ', '@']) { return Err(format!("「{typed}」不像一个地址：填房主那边显示的，例如 192.168.1.5:4881。")) }
    // An IPv6 address is in brackets, its port after them.
    let (host, port) = match rest.strip_prefix('[') {
        Some(inner) => {
            let (host, after) = inner.split_once(']').ok_or_else(|| format!("「{typed}」读不出来。"))?;
            (format!("[{host}]"), after.strip_prefix(':').map(str::to_string))
        }
        None => match rest.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') => (host.to_string(), Some(port.to_string())),
            // Colons and no brackets: an IPv6 address alone.
            Some(_) => (format!("[{rest}]"), None),
            None => (rest.to_string(), None),
        },
    };
    if host.is_empty() || host == "[]" { return Err("请填房主那边显示的地址。".into()) }
    let port: u16 = match port {
        Some(port) => port.parse().ok().filter(|port| *port > 0).ok_or_else(|| format!("端口「{port}」不对。"))?,
        None => PORT,
    };
    Ok(format!("http://{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Room {
        Room::with_code("guandan", "主机", vec![3, 2, 4], "4821")
    }

    #[test]
    fn a_games_id_and_its_seed_are_drawn_apart() {
        let (one, two) = (seed(), seed());
        assert_ne!(one, two);
        let id = game_id("W");
        assert!(id.starts_with("W-") && id.len() == 18);
        assert!(!id.contains(&format!("{one:x}")) && !id.contains(&format!("{two:x}")));
        assert_ne!(game_id("W"), id);
    }

    fn join(code: &str, name: &str) -> Join {
        Join { game: "guandan".into(), code: code.into(), name: name.into() }
    }

    fn asked(method: &str, path: &str, token: &str, body: &str) -> Asked {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        Asked { method: method.into(), path: path.into(), query: query.into(), token: token.into(), body: body.as_bytes().to_vec() }
    }

    #[test]
    fn guests_take_the_open_seats_in_order_by_the_code() {
        let now = Instant::now();
        let mut room = room();
        assert_eq!(room.join(&join("1111", "甲"), now).unwrap_err().0, 403);
        let first = room.join(&join("4821", "甲"), now).unwrap();
        assert_eq!((first.seat, first.host.as_str()), (3, "主机"));
        assert_eq!(room.join(&join(" 4821 ", ""), now).unwrap().seat, 2);
        assert_eq!(room.guest(2).unwrap().name, "2 号");
        assert_eq!(room.join(&join("4821", "丙"), now).unwrap().seat, 4);
        assert_eq!(room.join(&join("4821", "丁"), now).unwrap_err().0, 409);
        // One gets up before the deal: the seat is free again.
        assert_eq!(room.leave(&first.token), Some(3));
        assert_eq!(room.join(&join("4821", "戊"), now).unwrap().seat, 3);
        assert_eq!(room.join(&Join { game: "werewolf".into(), ..join("4821", "己") }, now).unwrap_err().0, 400);
        let news: Vec<String> = room.news().iter().map(|heard| format!("{heard:?}")).collect();
        assert_eq!(news.len(), 5);
        assert!(news[3].starts_with("Left { seat: 3") && news[4].contains("戊"), "{news:?}");
        assert!(room.news().is_empty());
    }

    #[test]
    fn once_dealt_a_guest_joins_only_to_take_back_a_seat_it_was_away_from() {
        let now = Instant::now();
        let mut room = room();
        let first = room.join(&join("4821", "甲"), now).unwrap();
        room.join(&join("4821", "乙"), now).unwrap();
        room.set_dealt(true);
        // Both there: nothing to take.
        assert_eq!(room.join(&join("4821", "丙"), now + Duration::from_secs(1)).unwrap_err().0, 409);
        // Seat 3 is waiting for the sight, so it stays there however long ago it was heard from; seat 2 is away.
        room.holding(3, true, now);
        let later = now + GONE + Duration::from_secs(1);
        assert!(room.present(3, later) && !room.present(2, later));
        let back = room.join(&join("4821", "乙"), later).unwrap();
        assert_eq!(back.seat, 2);
        // The old token no longer sits anywhere; the first guest's still does.
        assert_eq!(room.seat_of(&first.token, later), Some(3));
        assert_eq!(room.guests().len(), 2);
    }

    #[test]
    fn too_many_wrong_codes_close_the_door() {
        let now = Instant::now();
        let mut room = room();
        for _ in 0..TRIES { assert_eq!(room.join(&join("0000", "x"), now).unwrap_err().0, 403) }
        let (status, sentence) = room.join(&join("4821", "x"), now).unwrap_err();
        assert_eq!(status, 403);
        assert!(sentence.contains("试错太多"), "{sentence}");
    }

    #[test]
    fn a_request_for_the_sight_is_held_until_the_room_changes() {
        let now = Instant::now();
        let mut room = room();
        let Reply::Now { status: 200, body } = room.handle(&asked("POST", "/table/join", "", r#"{"game":"guandan","code":"4821","name":"甲"}"#), now) else { panic!() };
        let token = body["token"].as_str().unwrap().to_string();
        room.show(vec![(3, json!({"hand": 27}))]);
        let version = room.version();
        let Reply::Now { body, .. } = room.handle(&asked("GET", "/table/sight?since=0", &token, ""), now) else { panic!() };
        assert_eq!((body["version"].as_u64(), body["sight"]["hand"].as_u64()), (Some(version), Some(27)));
        assert_eq!(room.handle(&asked("GET", &format!("/table/sight?since={version}"), &token, ""), now), Reply::Hold { seat: 3, since: version });
        // The same sight again changes nothing; another one does.
        room.show(vec![(3, json!({"hand": 27}))]);
        assert_eq!(room.version(), version);
        room.show(vec![(3, json!({"hand": 26}))]);
        assert!(matches!(room.handle(&asked("GET", &format!("/table/sight?since={version}"), &token, ""), now), Reply::Now { status: 200, .. }));
        // Without the token nothing is said; an answer is handed on with its seat.
        assert!(matches!(room.handle(&asked("GET", "/table/sight", "lan_other", ""), now), Reply::Now { status: 401, .. }));
        assert_eq!(room.handle(&asked("POST", "/table/answer", &token, r#"{"cards":[]}"#), now), Reply::Answer { seat: 3, answer: json!({"cards": []}) });
        // Closed, a held request is answered with `closed` and no answer is taken.
        room.close();
        let Reply::Now { body, .. } = room.handle(&asked("GET", &format!("/table/sight?since={}", room.version()), &token, ""), now) else { panic!() };
        assert_eq!(body["closed"], json!(true));
        assert!(matches!(room.handle(&asked("POST", "/table/answer", &token, "{}"), now), Reply::Now { status: 410, .. }));
        assert!(matches!(room.handle(&asked("POST", "/table/leave", &token, ""), now), Reply::Now { status: 200, .. }));
        assert!(room.guests().is_empty());
    }

    #[test]
    fn an_address_is_read_as_a_person_types_it() {
        assert_eq!(address("192.168.1.5").unwrap(), "http://192.168.1.5:4881");
        assert_eq!(address(" mac-mini.local:4890/ ").unwrap(), "http://mac-mini.local:4890");
        assert_eq!(address("http://10.0.0.2:4881").unwrap(), "http://10.0.0.2:4881");
        assert_eq!(address("[fe80::1]:4881").unwrap(), "http://[fe80::1]:4881");
        assert_eq!(address("fe80::1").unwrap(), "http://[fe80::1]:4881");
        assert!(address("").is_err());
        assert!(address("https://x.example").is_err());
        assert!(address("10.0.0.2:0").is_err());
        assert!(address("10.0.0.2:port").is_err());
    }

    #[test]
    fn a_new_room_has_a_code_of_four_figures() {
        let room = Room::new("guandan", "主机", vec![2]);
        assert!(room.code().len() == 4 && room.code().chars().all(|c| c.is_ascii_digit()), "{}", room.code());
    }
}
