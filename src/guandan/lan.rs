//! 掼蛋 at a 局域网牌桌 (`wisp_core::lan`, `wisp_net::lan`) in the window: this column opening its game to Wisp Study
//! on the other computers of the network (`Hosting`), or sitting at the game another computer opened (`Seated`).
//!
//! The host's game is the one the column runs: a seat a guest took is played by `Played::models` `LAN`, which
//! `guandan_pump` leaves to the guest while it is at the table and to the code player while it is away. After every
//! change the guests' seats are shown what they may see (`guandan_show_guests`, `guandan::lan::sight`); a guest's
//! decision comes through the room's channel and is written in as the person's is, or refused with the rules' reason
//! (`guandan_heard`). A tick every `TICK` looks who is away, so a seat whose guest left is played for.
//!
//! A guest's column holds the game as its seat is sent it, never runs it (`guandan_pump` returns at once) and keeps
//! nothing in the library: it asks for the sight over and over (`guest_listen`), each request held by the host until
//! something changed, and sends the seat's decision once it held against the rules on what it was sent
//! (`guandan_send`).

use super::Table;
use crate::app::Workspace;
use crate::i18n::t;
use gpui::*;
use std::time::{Duration, Instant};
use wisp_core::guandan::lan::{sight, Sight, GAME, LAN};
use wisp_core::guandan::{Answer, Ask, BOT};
use wisp_core::lan::{Heard, Join, Room};

/// How often the host looks who is away.
const TICK: Duration = Duration::from_secs(2);
/// How long a guest waits before asking again after the host could not be reached.
const AGAIN: Duration = Duration::from_secs(3);

/// The room this window opened.
pub(super) struct Hosting {
    running: wisp_net::lan::Running,
    pub code: String,
    /// Where the guests reach it: the `.local` name, then the address.
    pub addresses: Vec<String>,
    /// The seats a guest had and is away from, as last looked.
    pub away: Vec<usize>,
}

impl Hosting {
    pub fn present(&self, seat: usize, now: Instant) -> bool {
        self.running.with(|room| room.present(seat, now))
    }

    /// Who sits where, by seat.
    pub fn guests(&self) -> Vec<(usize, String)> {
        self.running.with(|room| room.guests().iter().map(|guest| (guest.seat, guest.name.clone())).collect())
    }

    /// What a person tells the others to type.
    pub fn invitation(&self) -> String {
        tf!("Wisp Study 掼蛋 · 地址 {} · 房间码 {}", "Wisp Study Guandan · address {} · room code {}", self.addresses.first().cloned().unwrap_or_default(), self.code)
    }
}

/// The game of another computer this window sits at.
pub(super) struct Seated {
    guest: wisp_net::lan::Guest,
    pub seat: usize,
    pub host: String,
    pub seats: Vec<String>,
    /// The room's version last shown, and the least a sight must be of after a decision was taken.
    version: u64,
    at_least: u64,
    /// Which joining this is, so the requests of an earlier one stop.
    pub id: u64,
    /// Why the host could not be reached, while it cannot.
    pub trouble: String,
    pub closed: bool,
    /// A decision is on its way.
    pub sending: bool,
}

impl Seated {
    pub fn address(&self) -> &str {
        self.guest.address()
    }
}

/// The seats a guest takes: the partner's first, then the others; every seat when the person watches.
fn open_seats(sit: bool) -> Vec<usize> {
    if sit { vec![3, 2, 4] } else { vec![1, 3, 2, 4] }
}

impl Workspace {
    fn guandan_table(&mut self) -> Option<&mut Table> {
        self.lib.as_mut()?.guandan.as_mut()
    }

    /// The guests sitting at the room this window opened, by seat.
    pub(super) fn guandan_guests(&self) -> Vec<(usize, String)> {
        self.lib.as_ref().and_then(|lib| lib.guandan.as_ref()).and_then(|table| table.host.as_ref()).map(Hosting::guests).unwrap_or_default()
    }

    /// The game opened to the network (`on`), or closed: the guests are told, and their seats played for.
    pub(super) fn guandan_host(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let Some(table) = self.guandan_table() else { return };
        if !on {
            table.host = None;
            return self.guandan_pump(cx);
        }
        if table.host.is_some() || table.guest.is_some() { return }
        // A guest takes a seat the person does not: the person sits while the room is open.
        table.setup.sit = true;
        let room = Room::new(GAME, &crate::remote::computer_name(), open_seats(true));
        let code = room.code().to_string();
        let (running, heard) = match wisp_net::lan::start_here(room) {
            Ok(started) => started,
            Err(err) => {
                table.error = tf!("牌桌开不起来：{}", "The table could not be opened: {}", err);
                return cx.notify();
            }
        };
        let port = running.port();
        let mut addresses = vec![format!("{}:{port}", wisp_net::relay::near_host())];
        if let Some(ip) = wisp_net::relay::near_address() {
            let ip = format!("{ip}:{port}");
            if !addresses.contains(&ip) { addresses.push(ip) }
        }
        table.error.clear();
        table.host = Some(Hosting { running, code: code.clone(), addresses, away: Vec::new() });
        // What the room hears, for as long as it is open.
        let at = library.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(news) = heard.recv().await {
                if this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.guandan_heard(news, cx))).is_err() { break }
            }
        }).detach();
        // Who is away, looked at while the room is open.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            let open = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| this.guandan_tick(&code, cx)).unwrap_or(false)).unwrap_or(false);
            if !open { break }
        }).detach();
        self.guandan_keep(cx);
    }

    /// Whether the room of `code` is still open, after looking who is away; the game goes on for a seat just left.
    fn guandan_tick(&mut self, code: &str, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.guandan_table() else { return false };
        let Some(host) = table.host.as_mut().filter(|host| host.code == code) else { return false };
        let now = Instant::now();
        let away: Vec<usize> = host.guests().into_iter().map(|(seat, _)| seat).filter(|seat| !host.present(*seat, now)).collect();
        if away != host.away {
            host.away = away;
            self.guandan_pump(cx);
        }
        true
    }

    /// What the room heard: a guest sat down or got up, or decided.
    fn guandan_heard(&mut self, news: Heard, cx: &mut Context<Self>) {
        match news {
            Heard::Joined { .. } | Heard::Left { .. } => {
                // Before the deal, who sits where is the setup's; after it, a seat taken back is the guest's again.
                if let Some(table) = self.guandan_table() && let Some(played) = table.played.as_mut() && let Heard::Joined { seat, name } = &news && played.models.get(seat - 1).is_some_and(|model| model == LAN) {
                    played.titles[seat - 1] = name.clone();
                }
                self.guandan_tick_now(cx);
            }
            Heard::Answer { seat, answer, reply } => {
                let said = self.guandan_guest_answer(seat, answer);
                let said = said.map(|()| {
                    self.guandan_pump(cx);
                    self.guandan_table().and_then(|table| table.host.as_ref()).map_or(0, |host| host.running.with(|room| room.version()))
                });
                let _ = reply.send(said);
            }
        }
    }

    /// The away seats looked at now, and the game shown again.
    fn guandan_tick_now(&mut self, cx: &mut Context<Self>) {
        let code = self.guandan_table().and_then(|table| table.host.as_ref()).map(|host| host.code.clone());
        if let Some(code) = code { self.guandan_tick(&code, cx); }
        self.guandan_pump(cx);
    }

    /// A guest's decision written into the game, as the person's is; the reason when the rules do not take it.
    fn guandan_guest_answer(&mut self, seat: usize, answer: serde_json::Value) -> Result<(), String> {
        let answer: Answer = serde_json::from_value(answer).map_err(|_| "这一手读不出来。".to_string())?;
        let table = self.guandan_table().ok_or("房主那边没有这局牌了。")?;
        let played = table.played.as_mut().ok_or("还没发牌。")?;
        if played.models.get(seat - 1).is_none_or(|model| model != LAN) { return Err("这个座位现在不是你的。".into()) }
        if !played.game.pending().iter().any(|ask| ask.seat == seat) { return Err(format!("现在不是 {seat} 号出牌的时候。")) }
        played.game.answer(seat, answer)?;
        table.scroll.scroll_to_bottom();
        Ok(())
    }

    /// What each guest's seat is shown now: the game by its eyes, or who sits where before the deal.
    pub(super) fn guandan_show_guests(&mut self) {
        let host_name = crate::remote::computer_name();
        let Some(table) = self.lib.as_ref().and_then(|lib| lib.guandan.as_ref()) else { return };
        let Some(host) = table.host.as_ref() else { return };
        let guests = host.guests();
        let played = table.played.as_ref();
        let seats: Vec<String> = (1..=4).map(|seat| {
            if let Some((_, name)) = guests.iter().find(|(at, _)| *at == seat) { return name.clone() }
            match played {
                Some(played) if played.person == Some(seat) => host_name.clone(),
                Some(played) => played.titles.get(seat - 1).cloned().unwrap_or_default(),
                None if table.setup.sit && seat == 1 => host_name.clone(),
                None => if table.setup.models { t("模型").to_string() } else { t("代码").to_string() },
            }
        }).collect();
        let sights: Vec<(usize, serde_json::Value)> = guests.iter().map(|(seat, _)| (*seat, serde_json::to_value(sight(played, *seat, seats.clone())).unwrap_or_default())).collect();
        let dealt = played.is_some();
        host.running.with(|room| {
            room.set_dealt(dealt);
            room.show(sights);
        });
    }

    /// Sit at the game at the address typed, with its code.
    pub(super) fn guandan_join(&mut self, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let Some(table) = self.guandan_table() else { return };
        if table.host.is_some() || table.played.is_some() { return }
        let address = table.address.read(cx).text().trim().to_string();
        let code = table.code.read(cx).text().trim().to_string();
        if code.is_empty() {
            table.error = t("请填房主那边显示的房间码。").into();
            return cx.notify();
        }
        table.error = t("正在加入…").into();
        cx.notify();
        let join = Join { game: GAME.into(), code, name: crate::remote::computer_name() };
        let work = cx.background_executor().spawn(async move { wisp_net::lan::Guest::join(&address, &join) });
        cx.spawn(async move |this, cx| {
            let joined = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(table) = this.guandan_table() else { return };
                match joined {
                    Ok((guest, joined)) => {
                        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64);
                        table.error.clear();
                        table.guest = Some(Seated { guest, seat: joined.seat, host: joined.host, seats: Vec::new(), version: 0, at_least: 0, id, trouble: String::new(), closed: false, sending: false });
                        this.guest_listen(library.clone(), id, cx);
                    }
                    Err(err) => table.error = err,
                }
                cx.notify();
            }));
        }).detach();
    }

    /// Get up from the game of another computer: it is told, and the column is a setup again.
    pub(super) fn guandan_leave(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.guandan_table() else { return };
        let Some(seated) = table.guest.take() else { return };
        if !seated.closed {
            let guest = seated.guest.clone();
            cx.background_executor().spawn(async move { guest.leave() }).detach();
        }
        table.played = None;
        table.error.clear();
        table.picked.clear();
        (table.said, table.heard) = (0, 0);
        cx.notify();
    }

    /// Ask for the seat's sight over and over while this joining stands, each request held until something changed.
    fn guest_listen(&mut self, library: String, id: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            let asked = this.update(cx, |this, cx| this.in_library(&library, cx, |this, _| {
                this.guandan_table().and_then(|table| table.guest.as_ref()).filter(|seated| seated.id == id && !seated.closed).map(|seated| (seated.guest.clone(), seated.version))
            }).flatten()).ok().flatten();
            let Some((guest, since)) = asked else { break };
            let seen = cx.background_executor().spawn(async move { guest.sight(since) }).await;
            let failed = seen.is_err();
            let going = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| this.guest_saw(id, seen, cx)).unwrap_or(false)).unwrap_or(false);
            if !going { break }
            if failed { cx.background_executor().timer(AGAIN).await }
        }).detach();
    }

    /// What the seat was sent, shown; whether to go on asking.
    fn guest_saw(&mut self, id: u64, seen: Result<wisp_core::lan::Seen, String>, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.guandan_table() else { return false };
        let Some(seated) = table.guest.as_mut().filter(|seated| seated.id == id) else { return false };
        let seen = match seen {
            Ok(seen) => seen,
            Err(err) => {
                // A token the room no longer knows will not be let in again by asking.
                let gone = err.contains("重新加入");
                seated.trouble = err;
                seated.closed = gone;
                cx.notify();
                return !gone;
            }
        };
        seated.trouble.clear();
        if seen.closed {
            seated.closed = true;
            cx.notify();
            return false;
        }
        if seen.version <= seated.version || seen.version < seated.at_least { return true }
        let first = seated.version == 0;
        seated.version = seen.version;
        let Ok(sight) = serde_json::from_value::<Sight>(seen.sight) else { return true };
        seated.seats = sight.seats;
        let before = table.played.as_ref().map(|played| (played.id.clone(), played.person.map(|seat| played.game.holds(seat).to_vec()).unwrap_or_default()));
        match (sight.played, before) {
            (Some(played), Some((id, hand))) if played.id == id => {
                if played.person.map(|seat| played.game.holds(seat)) != Some(hand.as_slice()) { table.picked.clear() }
                table.played = Some(played);
            }
            (Some(played), _) => {
                // A game joined while it is on is not said again on the stage from its start.
                let said = if first { played.game.log.len() } else { 0 };
                (table.said, table.heard, table.hint) = (said, said, 0);
                (table.turns, table.floor) = (Default::default(), None);
                table.picked.clear();
                table.error.clear();
                table.played = Some(played);
            }
            (None, _) => table.played = None,
        }
        cx.notify();
        true
    }

    /// The seat's decision sent to the host, once it held against the rules on what the seat was sent.
    pub(super) fn guandan_send(&mut self, ask: Ask, answer: Answer, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let Some(table) = self.guandan_table() else { return };
        let Some(played) = table.played.as_ref() else { return };
        let Some(seated) = table.guest.as_mut() else { return };
        if seated.sending || seated.closed { return }
        if let Err(err) = played.game.clone().answer(ask.seat, answer.clone()) {
            table.error = err;
            table.scroll.scroll_to_bottom();
            return cx.notify();
        }
        seated.sending = true;
        let (guest, id) = (seated.guest.clone(), seated.id);
        let body = serde_json::to_value(&answer).unwrap_or_default();
        let work = cx.background_executor().spawn(async move { guest.answer(&body) });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let taken = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(table) = this.guandan_table() else { return };
                let Some(seated) = table.guest.as_mut().filter(|seated| seated.id == id) else { return };
                seated.sending = false;
                match taken {
                    Ok(version) => {
                        seated.at_least = version;
                        table.error.clear();
                        table.picked.clear();
                        table.hint = 0;
                        table.say.update(cx, |input, cx| input.set_text("", cx));
                    }
                    Err(err) => table.error = err,
                }
                table.scroll.scroll_to_bottom();
                cx.notify();
            }));
        }).detach();
    }
}

/// What a seat is called in the column: a guest's own name, the host's, or the code player.
pub(super) fn seat_title(models: &[String], titles: &[String], seat: usize) -> String {
    match models.get(seat - 1).map(String::as_str) {
        Some(model) if model == BOT => t("代码").to_string(),
        _ => titles.get(seat - 1).map_or_else(String::new, |title| title.rsplit('/').next().unwrap_or(title).to_string()),
    }
}
