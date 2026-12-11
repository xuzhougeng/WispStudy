//! 狼人杀 at a 局域网牌桌 (`crate::lan`): what a guest's seat is shown of the game the host's window holds.
//!
//! A guest is sent a `Played` as a game of its own seat's eyes (`seen_by`): the events its seat saw, in order; its own
//! role, and its pack's when it is a wolf, every other seat a villager to it; nothing of the night but what its seat
//! did (the antidote and the poison for the witch, whom the guard guarded last for the guard); of a vote under way
//! only its own; the hunter's shot only once it is fired; the lot the deal and the order of speaking are drawn from
//! left out. A game over is sent whole, as the host's window shows it then. So the guest's window draws it as it
//! draws the person's seat of a game it runs itself.
//!
//! What a guest cannot work out from that, it is told beside it: the decision its seat is asked (`Sight::ask`, from
//! the real game's `pending`), and whom the game waits for that the seat may know it waits for (`Game::waits_for`):
//! the speaker, the voters, the pack biting when the seat is a wolf, never the guard, the seer or the witch at night;
//! and at a table with a time limit, how long it has left to decide (`Sight::left`).

use super::{Act, Ask, Due, Game, Night, Played, Role, Seat, Stage};
use serde::{Deserialize, Serialize};

/// The game, as `crate::lan::Room::game` and `Join::game` name it.
pub const GAME: &str = "werewolf";
/// `Played::models` for a seat a guest has.
pub const LAN: &str = "lan";

/// What a guest's seat is shown.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sight {
    pub seat: usize,
    /// Who sits where, seat 1 first, as the host's window calls them.
    pub seats: Vec<String>,
    /// The game as the seat sees it, none before the deal.
    pub played: Option<Played>,
    /// What the seat is asked now.
    pub ask: Option<Ask>,
    /// Whom the game waits for, of what the seat may know.
    pub waiting: Vec<usize>,
    /// The host stopped the game, or it stopped on an error: nothing goes on until the host says 继续.
    pub paused: bool,
    /// How many seconds the seat had left for its decision when this was sent, at a table with a time limit; once it
    /// is up the host's model decides for the seat, and the guest's decision is still taken if it comes first.
    pub left: Option<u64>,
}

impl Game {
    /// The game as `seat` sees it: its events, its own role and its pack's, its own night, no lot; all of it once over.
    pub fn seen_by(&self, seat: usize) -> Game {
        if self.over() { return Game { lot: 0, ..self.clone() } }
        let own = self.role(seat);
        let wolf = own == Role::Wolf;
        let seats = self.seats.iter().enumerate().map(|(at, held)| {
            if at + 1 == seat { return held.clone() }
            Seat { role: if wolf && held.role == Role::Wolf { Role::Wolf } else { Role::Villager }, alive: held.alive, death: None }
        }).collect();
        let stage = match &self.stage {
            // Votes are told together once counted.
            Stage::Vote { among, voters, votes, pk } => Stage::Vote { among: among.clone(), voters: voters.clone(), votes: votes.iter().filter(|(voter, _)| *voter == seat).copied().collect(), pk: *pk },
            // A shot waiting says who the hunter is.
            Stage::Due { queue, then } => Stage::Due { queue: queue.iter().filter(|due| !matches!(due, Due::Shot(by) if *by != seat)).copied().collect(), then: *then },
            other => other.clone(),
        };
        Game {
            rules: self.rules.clone(),
            seats,
            day: self.day,
            stage,
            log: self.view(seat).cloned().collect(),
            night: Night::default(),
            antidote: own == Role::Witch && self.antidote,
            poison: own == Role::Witch && self.poison,
            guarded: self.guarded.filter(|_| own == Role::Guard),
            lot: 0,
        }
    }

    /// The seats the game waits for that `viewer` may know it waits for, every one for none (or once over): by day
    /// whoever speaks or votes, at night only the viewer itself, and the pack biting when it is a wolf.
    pub fn waits_for(&self, viewer: Option<usize>) -> Vec<usize> {
        let asks = self.pending();
        let Some(viewer) = viewer else { return asks.iter().map(|ask| ask.seat).collect() };
        let wolf = self.role(viewer) == Role::Wolf;
        asks.into_iter().filter(|ask| ask.seat == viewer || match ask.act {
            Act::Talk { .. } | Act::Words | Act::Vote { .. } => true,
            Act::Bite => wolf,
            _ => false,
        }).map(|ask| ask.seat).collect()
    }
}

/// What the guest of `seat` is shown of `played` (none before the deal): the game by its eyes, who plays each seat by
/// kind only (a person, a model) and by the names in `seats`, the seat as its own, what it is asked and whom the game
/// waits for.
pub fn sight(played: Option<&Played>, seat: usize, seats: Vec<String>, paused: bool, left: Option<u64>) -> Sight {
    let Some(played) = played else { return Sight { seat, seats, paused, ..Sight::default() } };
    let game = &played.game;
    let over = game.over();
    let ask = (!over).then(|| game.pending().into_iter().find(|ask| ask.seat == seat)).flatten();
    let waiting = if over { Vec::new() } else { game.waits_for(Some(seat)) };
    let shown = Played {
        id: played.id.clone(),
        created_at: played.created_at.clone(),
        game: game.seen_by(seat),
        // The host's own seat is a person at another computer, as a guest's is.
        models: played.models.iter().enumerate().map(|(at, model)| if played.person == Some(at + 1) || model == LAN { LAN.into() } else { "model".into() }).collect(),
        titles: seats.clone(),
        person: Some(seat),
    };
    let left = left.filter(|_| ask.is_some() && !paused);
    Sight { seat, seats, played: Some(shown), ask, waiting, paused, left }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::werewolf::{Answer, Rules, Seen, What, Win, DAYS};

    /// Seats 1–3 wolves, 4 seer, 5 witch, 6 hunter, 7 guard, 8–10 villagers.
    fn ten() -> Game {
        let roles = "WWWSXHGVVV".chars().map(|letter| match letter {
            'W' => Role::Wolf,
            'S' => Role::Seer,
            'X' => Role::Witch,
            'H' => Role::Hunter,
            'G' => Role::Guard,
            _ => Role::Villager,
        }).collect();
        Game::seated(Rules { roles, win: Win::Edge, days: DAYS }, 1)
    }

    /// Answers whatever is asked first, the first seat offered, until `done` holds.
    fn play_until(game: &mut Game, done: impl Fn(&Game) -> bool) {
        while !done(game) && !game.over() {
            let ask = game.pending().remove(0);
            let answer = match ask.act {
                Act::Talk { .. } | Act::Words => Answer::say("我是好人。"),
                Act::Brew { .. } => Answer::pass(),
                _ => ask.options.first().map_or_else(Answer::pass, |&seat| Answer::pick(seat)),
            };
            game.answer(ask.seat, answer).unwrap();
        }
    }

    #[test]
    fn a_villager_knows_its_own_role_and_nothing_of_the_night() {
        let mut game = ten();
        play_until(&mut game, |game| game.day == 1 && matches!(game.stage, Stage::Talk { .. }));
        let seen = game.seen_by(8);
        assert_eq!(seen.role(8), Role::Villager);
        assert!((1..=10).filter(|&seat| seat != 8).all(|seat| seen.role(seat) == Role::Villager));
        assert_eq!(seen.lot, 0);
        assert!(seen.log.iter().all(|event| event.seen_by(8)));
        assert!(!seen.log.iter().any(|event| matches!(event.what, What::Checked { .. } | What::Bite { .. } | What::Guarded { .. } | What::Brewed { .. } | What::Died { .. })));
        // Who lives and who died is the table's.
        assert_eq!(seen.living(), game.living());
        let json = serde_json::to_string(&seen).unwrap();
        // The roles dealt are the rules' and public; whose they are is not.
        assert!(!json.contains("\"role\":\"wolf\"") && !json.contains("\"role\":\"seer\""), "{json}");
    }

    #[test]
    fn a_wolf_knows_its_pack_and_the_bites_and_not_the_seer() {
        let mut game = ten();
        // The wolves have bitten; the witch is still to choose.
        play_until(&mut game, |game| game.pending().iter().any(|ask| matches!(ask.act, Act::Brew { .. })));
        let seen = game.seen_by(2);
        assert_eq!(seen.pack(), vec![1, 2, 3]);
        assert_eq!(seen.role(4), Role::Villager);
        assert!(seen.log.iter().any(|event| matches!(event.what, What::Bite { .. })));
        assert!(!seen.log.iter().any(|event| matches!(event.what, What::Checked { .. } | What::Victim { .. })));
        // The witch's ask is no wolf's business, the bites are.
        assert_eq!(game.waits_for(Some(2)), Vec::<usize>::new());
        assert_eq!(game.waits_for(Some(5)), vec![5]);
        assert_eq!(game.waits_for(None), vec![5]);
    }

    #[test]
    fn a_vote_under_way_shows_only_the_seats_own() {
        let mut game = ten();
        play_until(&mut game, |game| matches!(&game.stage, Stage::Vote { votes, .. } if votes.len() >= 3));
        let Stage::Vote { votes, .. } = &game.stage else { panic!() };
        let voted: Vec<usize> = votes.iter().map(|(voter, _)| *voter).collect();
        let Stage::Vote { votes: seen, .. } = game.seen_by(voted[1]).stage else { panic!() };
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0, voted[1]);
        // Who is still to vote is the table's.
        assert_eq!(game.waits_for(Some(voted[1])), game.waits_for(None));
    }

    #[test]
    fn a_guest_is_told_what_it_is_asked_and_everything_once_over() {
        let mut game = ten();
        play_until(&mut game, |game| game.pending().iter().any(|ask| ask.seat == 4));
        let played = Played { id: "W-1".into(), game: game.clone(), models: vec!["P-secret".into(), LAN.into(), String::new(), LAN.into(), String::new(), String::new(), String::new(), String::new(), String::new(), String::new()], titles: vec!["m".into(); 10], person: Some(1), ..Played::default() };
        let names: Vec<String> = (1..=10).map(|seat| format!("{seat}")).collect();
        let shown = sight(Some(&played), 4, names.clone(), false, Some(30));
        assert_eq!(shown.ask.as_ref().map(|ask| &ask.act), Some(&Act::Check));
        assert_eq!(shown.waiting, vec![4]);
        assert_eq!(shown.left, Some(30));
        assert_eq!(sight(Some(&played), 4, names.clone(), true, Some(30)).left, None);
        let mine = shown.played.unwrap();
        assert_eq!(mine.person, Some(4));
        assert_eq!(mine.models[..4], ["lan", "lan", "model", "lan"]);
        // Sent and read back, the decision is the same.
        let back: Sight = serde_json::from_str(&serde_json::to_string(&sight(Some(&played), 4, names.clone(), false, Some(30))).unwrap()).unwrap();
        assert_eq!(back.ask, shown.ask);
        play_until(&mut game, |_| false);
        let over = Played { game: game.clone(), ..played };
        let end = sight(Some(&over), 4, names, false, Some(30));
        // Nothing asked, no time left to tell.
        assert!(end.ask.is_none() && end.left.is_none());
        assert_eq!(end.played.unwrap().game.log.len(), game.log.len());
        assert!(game.log.iter().any(|event| event.seen == Seen::Nobody));
    }
}
