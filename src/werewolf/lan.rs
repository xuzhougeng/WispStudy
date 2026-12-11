//! 狼人杀 at a 局域网牌桌 (`crate::lan_table`) in the window: this column opening its game to Wisp Study on the other
//! computers of the network (`Hosting`), or sitting at the game another computer opened (`Seated`).
//!
//! The host's game is the one the column runs: the person sits at 1, the guests at 2, 3, … as they come, and a seat a
//! guest took is played by `Played::models` `LAN`, which `werewolf_pump` leaves to the guest while it is at the table
//! and to the conversation's model while it is away (never changed for another service's, so the seat is the guest's
//! again when it is back). After every change each guest's seat is shown what it may see (`werewolf_show_guests`,
//! `werewolf::lan::sight`: no other role but its pack's, nothing of the night but its own, no vote before the count);
//! a guest's decision comes through the room's channel and is written in as the person's is, what its speech marks
//! read out of its words here, or refused with the rules' reason (`werewolf_heard`).
//!
//! A guest's column holds the game as its seat is sent it, never runs it (`werewolf_pump` returns at once) and keeps
//! nothing in the library; what it is asked and whom the game waits for come with it (`Told`), as the game it is sent
//! cannot say them. Its decision goes to the host as it is, and the host's rules take it or say why not.

use super::Table;
pub(super) use crate::lan_table::{Hosting, Seated};
use crate::app::Workspace;
use crate::i18n::t;
use crate::lan_table::Saw;
use gpui::*;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use wisp_core::lan::Heard;
use wisp_core::werewolf::lan::{sight, Sight, GAME, LAN};
use wisp_core::werewolf::{play, Act, Answer, Ask};

/// What a guest is told beside the game it is sent, which that game cannot say.
#[derive(Default)]
pub(super) struct Told {
    pub ask: Option<Ask>,
    pub waiting: Vec<usize>,
    /// The host stopped the game.
    pub paused: bool,
    /// When the seat's time for its decision is up, at a table with a time limit.
    pub until: Option<Instant>,
}

/// The seats a guest takes, in order: every seat but the person's, for a table of `players`.
pub(super) fn open_seats(players: usize) -> Vec<usize> {
    (2..=players).collect()
}

impl Workspace {
    fn ww_table(&mut self) -> Option<&mut Table> {
        self.lib.as_mut()?.werewolf.as_mut()
    }

    /// The guests sitting at the room this window opened, by seat.
    pub(super) fn werewolf_guests(&self) -> Vec<(usize, String)> {
        self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()).and_then(|table| table.host.as_ref()).map(Hosting::guests).unwrap_or_default()
    }

    /// The game opened to the network (`on`), or closed: the guests are told, and their seats played for.
    pub(super) fn werewolf_host(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(table) = self.ww_table() else { return };
        if !on {
            table.host = None;
            return self.werewolf_pump(cx);
        }
        if table.host.is_some() || table.guest.is_some() || table.played.is_some() { return }
        // A guest takes a seat the person does not: the person sits while the room is open.
        table.setup.sit = true;
        let (hosting, heard) = match Hosting::open(GAME, open_seats(table.setup.players)) {
            Ok(opened) => opened,
            Err(err) => {
                table.error = err;
                return cx.notify();
            }
        };
        let code = hosting.code.clone();
        table.error.clear();
        table.host = Some(hosting);
        self.lan_hear(code, heard, Self::werewolf_heard, Self::werewolf_tick, cx);
        self.werewolf_keep(cx);
    }

    /// Whether the room of `code` is still open, after looking who is away; the game goes on for a seat just left.
    fn werewolf_tick(&mut self, code: &str, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.ww_table() else { return false };
        let Some(host) = table.host.as_mut().filter(|host| host.code == code) else { return false };
        if host.look() { self.werewolf_pump(cx) }
        true
    }

    /// What the room heard: a guest sat down or got up, or decided.
    fn werewolf_heard(&mut self, news: Heard, cx: &mut Context<Self>) {
        match news {
            Heard::Joined { .. } | Heard::Left { .. } => {
                // After the deal, a seat taken back is called by the guest's name again.
                if let Some(table) = self.ww_table() && let Some(played) = table.played.as_mut() && let Heard::Joined { seat, name } = &news && played.models.get(seat - 1).is_some_and(|model| model == LAN) {
                    played.titles[seat - 1] = name.clone();
                }
                let code = self.ww_table().and_then(|table| table.host.as_ref()).map(|host| host.code.clone());
                if let Some(code) = code { self.werewolf_tick(&code, cx); }
                self.werewolf_pump(cx);
            }
            Heard::Answer { seat, answer, reply } => {
                let said = self.werewolf_guest_answer(seat, answer).map(|()| {
                    self.werewolf_pump(cx);
                    self.ww_table().and_then(|table| table.host.as_ref()).map_or(0, Hosting::version)
                });
                let _ = reply.send(said);
            }
        }
    }

    /// A guest's decision written into the game, as the person's is; the reason when the rules do not take it.
    fn werewolf_guest_answer(&mut self, seat: usize, answer: serde_json::Value) -> Result<(), String> {
        let mut answer: Answer = serde_json::from_value(answer).map_err(|_| "这个决定读不出来。".to_string())?;
        let table = self.ww_table().ok_or("房主那边没有这局了。")?;
        let played = table.played.as_mut().ok_or("还没发牌。")?;
        if played.models.get(seat - 1).is_none_or(|model| model != LAN) { return Err("这个座位现在不是你的。".into()) }
        let ask = played.game.pending().into_iter().find(|ask| ask.seat == seat).ok_or_else(|| format!("现在不是 {seat} 号行动的时候。"))?;
        // What a speech marks is read here, as the person's is, whatever was sent.
        answer.stand = if matches!(ask.act, Act::Talk { .. } | Act::Words) { play::stand_in(&played.game, seat, &answer.words) } else { Default::default() };
        played.game.answer(seat, answer)?;
        table.scroll.scroll_to_bottom();
        Ok(())
    }

    /// What each guest's seat is shown now: the game by its eyes, or who sits where before the deal.
    pub(super) fn werewolf_show_guests(&mut self) {
        let host_name = crate::remote::computer_name();
        let Some(table) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()) else { return };
        let Some(host) = table.host.as_ref() else { return };
        let guests = host.guests();
        let played = table.played.as_ref();
        let players = played.map_or(table.setup.players, |played| played.game.seats.len());
        let seats: Vec<String> = (1..=players).map(|seat| {
            if let Some((_, name)) = guests.iter().find(|(at, _)| *at == seat) { return name.clone() }
            match played {
                Some(played) if played.person == Some(seat) => host_name.clone(),
                Some(played) => played.titles.get(seat - 1).map_or_else(String::new, |title| title.rsplit('/').next().unwrap_or(title).to_string()),
                None if seat == 1 => host_name.clone(),
                None => t("模型").to_string(),
            }
        }).collect();
        let paused = table.stopped || !table.error.is_empty();
        let now = Instant::now();
        // Rounded up, so a guest is never told its time is up before it is here.
        let left = |seat: usize| table.deadlines.iter().find(|(ask, _)| ask.seat == seat).map(|(_, at)| (at.saturating_duration_since(now).as_millis().div_ceil(1000)) as u64);
        let sights: Vec<(usize, serde_json::Value)> = guests.iter().map(|(seat, _)| (*seat, serde_json::to_value(sight(played, *seat, seats.clone(), paused, left(*seat))).unwrap_or_default())).collect();
        host.show(played.is_some(), sights);
    }

    /// The table set for `players`: a guest sitting past it keeps its seat, and the seats past it are not taken.
    pub(super) fn werewolf_players(&mut self, players: usize, cx: &mut Context<Self>) {
        let most = self.werewolf_guests().iter().map(|(seat, _)| *seat).max().unwrap_or(0);
        let Some(table) = self.ww_table() else { return };
        table.setup.players = players.clamp(wisp_core::werewolf::LEAST_PLAYERS, wisp_core::werewolf::MOST_PLAYERS).max(most);
        if let Some(host) = table.host.as_ref() { host.set_open(open_seats(table.setup.players)) }
        self.werewolf_keep(cx);
    }

    /// Sit at the game at the address typed, with its code.
    pub(super) fn werewolf_join(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.ww_table() else { return };
        if table.host.is_some() || table.guest.is_some() || table.played.is_some() { return }
        let address = table.address.read(cx).text().trim().to_string();
        let code = table.code.read(cx).text().trim().to_string();
        if code.is_empty() {
            table.error = t("请填房主那边显示的房间码。").into();
            return cx.notify();
        }
        table.error = t("正在加入…").into();
        cx.notify();
        self.lan_join(GAME, address, code, |this, joined, cx| {
            let Some(table) = this.ww_table() else { return };
            match joined {
                Ok(seated) => {
                    let id = seated.id;
                    table.error.clear();
                    table.guest = Some(seated);
                    this.lan_listen(id, |this| this.ww_table()?.guest.as_mut(), Self::werewolf_saw, cx);
                }
                Err(err) => table.error = err,
            }
            cx.notify();
        }, cx);
    }

    /// Get up from the game of another computer: it is told, and the column is a setup again.
    pub(super) fn werewolf_leave(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.ww_table() else { return };
        let Some(seated) = table.guest.take() else { return };
        seated.leave(cx);
        table.played = None;
        table.told = Told::default();
        table.error.clear();
        table.spot = None;
        (table.said, table.heard, table.turns, table.floor) = (0, 0, VecDeque::new(), None);
        cx.notify();
    }

    /// What the seat was sent, shown; whether to go on asking.
    fn werewolf_saw(&mut self, id: u64, seen: Result<wisp_core::lan::Seen, String>, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.ww_table() else { return false };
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
        let until = sight.left.map(|left| Instant::now() + Duration::from_secs(left));
        let ticking = table.clock;
        table.told = Told { ask: sight.ask, waiting: sight.waiting, paused: sight.paused, until };
        let before = table.played.as_ref().map(|played| (played.id.clone(), played.game.over()));
        match (sight.played, before) {
            // The same game: the stage says what is new. Once over it comes whole, so what was said is not said again.
            (Some(played), Some((id, over))) if played.id == id => {
                if played.game.over() && !over {
                    let count = played.game.log.len();
                    (table.said, table.heard, table.turns, table.floor) = (count, count, VecDeque::new(), None);
                }
                table.played = Some(played);
            }
            (Some(played), _) => {
                (table.said, table.heard, table.turns, table.floor) = (0, 0, VecDeque::new(), None);
                table.spot = None;
                table.error.clear();
                table.played = Some(played);
            }
            (None, _) => table.played = None,
        }
        if until.is_some() && !ticking { self.werewolf_clock(cx) }
        true
    }

    /// A guest's time counting down, drawn anew every second while it runs, on either side: at the host's table, a
    /// time just up has the model decide for the seat then; at a guest's, the clock goes on a little past the end for
    /// the words that it is up. One clock at a time (`Table::clock`), however often a table is joined or left.
    pub(super) fn werewolf_clock(&mut self, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let Some(table) = self.ww_table() else { return };
        if table.clock { return }
        table.clock = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let going = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(table) = this.ww_table() else { return false };
                let now = Instant::now();
                let late = table.deadlines.iter().any(|(ask, at)| *at <= now && !table.out.contains(&ask.seat));
                let running = !table.deadlines.is_empty() || (table.guest.is_some() && table.told.ask.is_some() && table.told.until.is_some_and(|until| until + Duration::from_secs(2) > now));
                if !running { table.clock = false }
                if late { this.werewolf_pump(cx) } else { cx.notify() }
                running
            }).unwrap_or(false)).unwrap_or(false);
            if !going { break }
        }).detach();
    }

    /// The seat's decision sent to the host, which holds it against the rules.
    pub(super) fn werewolf_send(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let Some(table) = self.ww_table() else { return };
        let Some(seated) = table.guest.as_mut() else { return };
        if !seated.send(serde_json::to_value(&answer).unwrap_or_default(), library, Self::werewolf_sent, cx) { return }
        cx.notify();
    }

    /// What came of the decision sent: taken, the question is gone until the next sight asks another.
    fn werewolf_sent(&mut self, id: u64, taken: Result<u64, String>, cx: &mut Context<Self>) {
        let Some(table) = self.ww_table() else { return };
        let Some(seated) = table.guest.as_mut().filter(|seated| seated.id == id) else { return };
        seated.sent(&taken);
        match taken {
            Ok(_) => {
                table.told.ask = None;
                table.error.clear();
                table.say.update(cx, |input, cx| input.set_text("", cx));
            }
            Err(err) => table.error = err,
        }
        table.scroll.scroll_to_bottom();
        cx.notify();
    }
}
