//! A 局域网牌桌 as a window holds it, whatever the game (掼蛋 in `guandan/lan.rs`, 狼人杀 in `werewolf/lan.rs`): the
//! room this window opened (`Hosting`) or the seat it took at another computer's (`Seated`), and the loops that keep
//! them: what the room hears and who is away, looked at every `TICK` (`lan_hear`), a guest's join (`lan_join`) and its
//! asking for the seat's sight over and over, each request held by the host until something changed (`lan_listen`).
//! What a game does with them (whom it plays for, what a seat is shown, what a decision is) is the game's own.

use crate::app::Workspace;
use gpui::*;
use std::time::{Duration, Instant};
use wisp_core::lan::{Heard, Join, Joined, Room, Seen};

/// How often the host looks who is away.
const TICK: Duration = Duration::from_secs(2);
/// How long a guest waits before asking again after the host could not be reached.
const AGAIN: Duration = Duration::from_secs(3);

/// The room this window opened.
pub(crate) struct Hosting {
    running: wisp_net::lan::Running,
    pub code: String,
    /// Where the guests reach it: the `.local` name, then the address.
    pub addresses: Vec<String>,
    /// The seats a guest had and is away from, as last looked.
    pub away: Vec<usize>,
}

impl Hosting {
    /// A room for `game` open on the network, its guests taking the seats of `open` in that order.
    pub fn open(game: &str, open: Vec<usize>) -> Result<(Hosting, async_channel::Receiver<Heard>), String> {
        // A scripted window's guest has to know the code before the host draws it (`WISP_STUDY_LAN_CODE`).
        let fixed: Option<String> = if cfg!(debug_assertions) { wisp_core::settings::env("LAN_CODE") } else { None };
        let room = match fixed {
            Some(code) => Room::with_code(game, &crate::remote::computer_name(), open, &code),
            None => Room::new(game, &crate::remote::computer_name(), open),
        };
        let code = room.code().to_string();
        let (running, heard) = wisp_net::lan::start_here(room).map_err(|err| tf!("牌桌开不起来：{}", "The table could not be opened: {}", err))?;
        let port = running.port();
        let mut addresses = vec![format!("{}:{port}", wisp_net::relay::near_host())];
        if let Some(ip) = wisp_net::relay::near_address() {
            let ip = format!("{ip}:{port}");
            if !addresses.contains(&ip) { addresses.push(ip) }
        }
        Ok((Hosting { running, code, addresses, away: Vec::new() }, heard))
    }

    pub fn present(&self, seat: usize, now: Instant) -> bool {
        self.running.with(|room| room.present(seat, now))
    }

    /// Who sits where, by seat.
    pub fn guests(&self) -> Vec<(usize, String)> {
        self.running.with(|room| room.guests().iter().map(|guest| (guest.seat, guest.name.clone())).collect())
    }

    /// What a person tells the others to type to join the game called `game`.
    pub fn invitation(&self, game: &str) -> String {
        tf!("Wisp Study {} · 地址 {} · 房间码 {}", "Wisp Study {} · address {} · room code {}", game, self.addresses.first().cloned().unwrap_or_default(), self.code)
    }

    /// The room's version now, which a guest's decision taken is answered with.
    pub fn version(&self) -> u64 {
        self.running.with(|room| room.version())
    }

    /// The seats a guest may take from now on, in that order.
    pub fn set_open(&self, open: Vec<usize>) {
        self.running.with(|room| room.set_open(open));
    }

    /// What each guest's seat is shown now, and whether the game is dealt (a guest then joins only to take back a seat).
    pub fn show(&self, dealt: bool, sights: Vec<(usize, serde_json::Value)>) {
        self.running.with(|room| {
            room.set_dealt(dealt);
            room.show(sights);
        });
    }

    /// Who is away looked at again: whether that changed.
    pub fn look(&mut self) -> bool {
        let now = Instant::now();
        let away: Vec<usize> = self.guests().into_iter().map(|(seat, _)| seat).filter(|seat| !self.present(*seat, now)).collect();
        if away == self.away { return false }
        self.away = away;
        true
    }
}

/// The game of another computer this window sits at.
pub(crate) struct Seated {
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

/// What a request for the seat's sight came to.
pub(crate) enum Saw {
    /// Nothing new: ask again.
    Same,
    /// Ask no more: the table is closed, or this window was let go of.
    Stop,
    /// A sight newer than the last shown.
    New(serde_json::Value),
}

impl Seated {
    fn new(guest: wisp_net::lan::Guest, joined: Joined) -> Seated {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64);
        Seated { guest, seat: joined.seat, host: joined.host, seats: Vec::new(), version: 0, at_least: 0, id, trouble: String::new(), closed: false, sending: false }
    }

    pub fn address(&self) -> &str {
        self.guest.address()
    }

    /// What a request for the sight brought.
    pub fn saw(&mut self, seen: Result<Seen, String>) -> Saw {
        let seen = match seen {
            Ok(seen) => seen,
            Err(err) => {
                // A token the room no longer knows will not be let in again by asking.
                let gone = err.contains("重新加入");
                self.trouble = err;
                self.closed = gone;
                return if gone { Saw::Stop } else { Saw::Same };
            }
        };
        self.trouble.clear();
        if seen.closed {
            self.closed = true;
            return Saw::Stop;
        }
        if seen.version <= self.version || seen.version < self.at_least { return Saw::Same }
        self.version = seen.version;
        Saw::New(seen.sight)
    }

    /// The host told, once it is let go of; nothing when it closed the table itself.
    pub fn leave(self, cx: &mut Context<Workspace>) {
        if self.closed { return }
        let guest = self.guest.clone();
        cx.background_executor().spawn(async move { guest.leave() }).detach();
    }

    /// A decision is sent (`body`) once nothing else is on its way: what came of it goes to `back`, with the seat's
    /// joining, after the sights before it are no longer shown.
    pub fn send(&mut self, body: serde_json::Value, library: String, back: fn(&mut Workspace, u64, Result<u64, String>, &mut Context<Workspace>), cx: &mut Context<Workspace>) -> bool {
        if self.sending || self.closed { return false }
        self.sending = true;
        let (guest, id) = (self.guest.clone(), self.id);
        let work = cx.background_executor().spawn(async move { guest.answer(&body) });
        cx.spawn(async move |this, cx| {
            let taken = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| back(this, id, taken, cx)));
        }).detach();
        true
    }

    /// What came of the decision sent: the sights before it taken are not shown any more.
    pub fn sent(&mut self, taken: &Result<u64, String>) {
        self.sending = false;
        if let Ok(version) = taken { self.at_least = *version }
    }
}

impl Workspace {
    /// What the room opened in this library hears goes to `heard`, and who is away is looked at every `TICK` by `tick`
    /// (with the room's code) for as long as it says the room is open.
    pub(crate) fn lan_hear(&mut self, code: String, heard: async_channel::Receiver<Heard>, on_heard: fn(&mut Workspace, Heard, &mut Context<Workspace>), tick: fn(&mut Workspace, &str, &mut Context<Workspace>) -> bool, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let at = library.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(news) = heard.recv().await {
                if this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| on_heard(this, news, cx))).is_err() { break }
            }
        }).detach();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            let open = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| tick(this, &code, cx)).unwrap_or(false)).unwrap_or(false);
            if !open { break }
        }).detach();
    }

    /// Sit at the game of `game` at `address` with `code`: the seat goes to `joined`, or why not; once seated, its
    /// sight is asked for (`lan_listen`) through `seated` and goes to `saw`.
    pub(crate) fn lan_join(&mut self, game: &str, address: String, code: String, joined: fn(&mut Workspace, Result<Seated, String>, &mut Context<Workspace>), cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let join = Join { game: game.into(), code, name: crate::remote::computer_name() };
        let work = cx.background_executor().spawn(async move { wisp_net::lan::Guest::join(&address, &join) });
        cx.spawn(async move |this, cx| {
            let seated = work.await.map(|(guest, answer)| Seated::new(guest, answer));
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| joined(this, seated, cx)));
        }).detach();
    }

    /// Ask for the seat's sight over and over while the joining `id` stands (`seated` finds it), each request held until
    /// something changed; what came goes to `saw`, which says whether to go on.
    pub(crate) fn lan_listen(&mut self, id: u64, seated: fn(&mut Workspace) -> Option<&mut Seated>, saw: fn(&mut Workspace, u64, Result<Seen, String>, &mut Context<Workspace>) -> bool, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        cx.spawn(async move |this, cx| loop {
            let asked = this.update(cx, |this, cx| this.in_library(&library, cx, |this, _| {
                seated(this).filter(|seated| seated.id == id && !seated.closed).map(|seated| (seated.guest.clone(), seated.version))
            }).flatten()).ok().flatten();
            let Some((guest, since)) = asked else { break };
            let seen = cx.background_executor().spawn(async move { guest.sight(since) }).await;
            let failed = seen.is_err();
            let going = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| saw(this, id, seen, cx)).unwrap_or(false)).unwrap_or(false);
            if !going { break }
            if failed { cx.background_executor().timer(AGAIN).await }
        }).detach();
    }
}
