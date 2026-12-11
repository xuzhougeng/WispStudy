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
//! nothing in the library: it asks for the sight over and over (`crate::lan_table`), each request held by the host until
//! something changed, and sends the seat's decision once it held against the rules on what it was sent
//! (`guandan_send`).

use super::Table;
pub(super) use crate::lan_table::{Hosting, Seated};
use crate::app::Workspace;
use crate::i18n::t;
use crate::lan_table::Saw;
use gpui::*;
use wisp_core::guandan::lan::{sight, Sight, GAME, LAN};
use wisp_core::guandan::{Answer, Ask, BOT};
use wisp_core::lan::Heard;

/// The seats a guest takes: the partner's first, then the others; every seat when the person watches.
fn open_seats(sit: bool) -> Vec<usize> {
    if sit { vec![3, 2, 4] } else { vec![1, 3, 2, 4] }
}

impl Workspace {
    fn gd_table(&mut self) -> Option<&mut Table> {
        self.lib.as_mut()?.guandan.as_mut()
    }

    /// The guests sitting at the room this window opened, by seat.
    pub(super) fn guandan_guests(&self) -> Vec<(usize, String)> {
        self.lib.as_ref().and_then(|lib| lib.guandan.as_ref()).and_then(|table| table.host.as_ref()).map(Hosting::guests).unwrap_or_default()
    }

    /// The game opened to the network (`on`), or closed: the guests are told, and their seats played for.
    pub(super) fn guandan_host(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(table) = self.gd_table() else { return };
        if !on {
            table.host = None;
            return self.guandan_pump(cx);
        }
        if table.host.is_some() || table.guest.is_some() { return }
        // A guest takes a seat the person does not: the person sits while the room is open.
        table.setup.sit = true;
        let (hosting, heard) = match Hosting::open(GAME, open_seats(true)) {
            Ok(opened) => opened,
            Err(err) => {
                table.error = err;
                return cx.notify();
            }
        };
        let code = hosting.code.clone();
        table.error.clear();
        table.host = Some(hosting);
        self.lan_hear(code, heard, Self::guandan_heard, Self::guandan_tick, cx);
        self.guandan_keep(cx);
    }

    /// Whether the room of `code` is still open, after looking who is away; the game goes on for a seat just left.
    fn guandan_tick(&mut self, code: &str, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.gd_table() else { return false };
        let Some(host) = table.host.as_mut().filter(|host| host.code == code) else { return false };
        if host.look() { self.guandan_pump(cx) }
        true
    }

    /// What the room heard: a guest sat down or got up, or decided.
    fn guandan_heard(&mut self, news: Heard, cx: &mut Context<Self>) {
        match news {
            Heard::Joined { .. } | Heard::Left { .. } => {
                // Before the deal, who sits where is the setup's; after it, a seat taken back is the guest's again.
                if let Some(table) = self.gd_table() && let Some(played) = table.played.as_mut() && let Heard::Joined { seat, name } = &news && played.models.get(seat - 1).is_some_and(|model| model == LAN) {
                    played.titles[seat - 1] = name.clone();
                }
                self.guandan_tick_now(cx);
            }
            Heard::Answer { seat, answer, reply } => {
                let said = self.guandan_guest_answer(seat, answer);
                let said = said.map(|()| {
                    self.guandan_pump(cx);
                    self.gd_table().and_then(|table| table.host.as_ref()).map_or(0, Hosting::version)
                });
                let _ = reply.send(said);
            }
        }
    }

    /// The away seats looked at now, and the game shown again.
    fn guandan_tick_now(&mut self, cx: &mut Context<Self>) {
        let code = self.gd_table().and_then(|table| table.host.as_ref()).map(|host| host.code.clone());
        if let Some(code) = code { self.guandan_tick(&code, cx); }
        self.guandan_pump(cx);
    }

    /// A guest's decision written into the game, as the person's is; the reason when the rules do not take it.
    fn guandan_guest_answer(&mut self, seat: usize, answer: serde_json::Value) -> Result<(), String> {
        let answer: Answer = serde_json::from_value(answer).map_err(|_| "这一手读不出来。".to_string())?;
        let table = self.gd_table().ok_or("房主那边没有这局牌了。")?;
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
        host.show(played.is_some(), sights);
    }

    /// Sit at the game at the address typed, with its code.
    pub(super) fn guandan_join(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.gd_table() else { return };
        if table.host.is_some() || table.played.is_some() { return }
        let address = table.address.read(cx).text().trim().to_string();
        let code = table.code.read(cx).text().trim().to_string();
        if code.is_empty() {
            table.error = t("请填房主那边显示的房间码。").into();
            return cx.notify();
        }
        table.error = t("正在加入…").into();
        cx.notify();
        self.lan_join(GAME, address, code, |this, joined, cx| {
            let Some(table) = this.gd_table() else { return };
            match joined {
                Ok(seated) => {
                    let id = seated.id;
                    table.error.clear();
                    table.guest = Some(seated);
                    this.lan_listen(id, |this| this.gd_table()?.guest.as_mut(), Self::guest_saw, cx);
                }
                Err(err) => table.error = err,
            }
            cx.notify();
        }, cx);
    }

    /// Get up from the game of another computer: it is told, and the column is a setup again.
    pub(super) fn guandan_leave(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.gd_table() else { return };
        let Some(seated) = table.guest.take() else { return };
        seated.leave(cx);
        table.played = None;
        table.error.clear();
        table.picked.clear();
        table.heard = 0;
        cx.notify();
    }

    /// What the seat was sent, shown; whether to go on asking.
    fn guest_saw(&mut self, id: u64, seen: Result<wisp_core::lan::Seen, String>, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.gd_table() else { return false };
        let Some(seated) = table.guest.as_mut().filter(|seated| seated.id == id) else { return false };
        let saw = seated.saw(seen);
        cx.notify();
        let sight = match saw {
            Saw::Same => return true,
            Saw::Stop => return false,
            Saw::New(sight) => sight,
        };
        let Ok(sight) = serde_json::from_value::<Sight>(sight) else { return true };
        seated.seats = sight.seats;
        let before = table.played.as_ref().map(|played| (played.id.clone(), played.person.map(|seat| played.game.holds(seat).to_vec()).unwrap_or_default()));
        match (sight.played, before) {
            (Some(played), Some((id, hand))) if played.id == id => {
                if played.person.map(|seat| played.game.holds(seat)) != Some(hand.as_slice()) { table.picked.clear() }
                table.played = Some(played);
            }
            (Some(played), _) => {
                (table.heard, table.hint) = (0, 0);
                table.picked.clear();
                table.error.clear();
                table.played = Some(played);
            }
            (None, _) => table.played = None,
        }
        true
    }

    /// The seat's decision sent to the host, once it held against the rules on what the seat was sent.
    pub(super) fn guandan_send(&mut self, ask: Ask, answer: Answer, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let Some(table) = self.gd_table() else { return };
        let Some(played) = table.played.as_ref() else { return };
        let Some(seated) = table.guest.as_mut() else { return };
        if seated.sending || seated.closed { return }
        if let Err(err) = played.game.clone().answer(ask.seat, answer.clone()) {
            table.error = err;
            table.scroll.scroll_to_bottom();
            return cx.notify();
        }
        if !seated.send(serde_json::to_value(&answer).unwrap_or_default(), library, Self::guandan_sent, cx) { return }
        cx.notify();
    }

    /// What came of the decision sent.
    fn guandan_sent(&mut self, id: u64, taken: Result<u64, String>, cx: &mut Context<Self>) {
        let Some(table) = self.gd_table() else { return };
        let Some(seated) = table.guest.as_mut().filter(|seated| seated.id == id) else { return };
        seated.sent(&taken);
        match taken {
            Ok(_) => {
                table.error.clear();
                table.picked.clear();
                table.hint = 0;
                table.say.update(cx, |input, cx| input.set_text("", cx));
            }
            Err(err) => table.error = err,
        }
        table.scroll.scroll_to_bottom();
        cx.notify();
    }
}

/// What a seat is called in the column: a guest's own name, the host's, or the code player.
pub(super) fn seat_title(models: &[String], titles: &[String], seat: usize) -> String {
    match models.get(seat - 1).map(String::as_str) {
        Some(model) if model == BOT => t("代码").to_string(),
        _ => titles.get(seat - 1).map_or_else(String::new, |title| title.rsplit('/').next().unwrap_or(title).to_string()),
    }
}
