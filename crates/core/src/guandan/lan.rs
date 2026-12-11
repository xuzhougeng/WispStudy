//! 掼蛋 at a 局域网牌桌 (`crate::lan`): what a guest's seat is shown of the game the host's window holds.
//!
//! A guest is sent a `Played` as a game of its own seat's eyes (`seen_by`): the events its seat saw, in order; its
//! own hand; for each other seat as many cards as it holds and none of what they are; the lot the deals are drawn
//! from left out, or the next hand could be worked out. So the guest's window draws it as it draws the person's seat
//! of a game it runs itself, and checks a decision against the rules on it before it sends it (`Game::answer` reads
//! only the seat's own hand and what is on the table).

use super::{Card, Game, Played, Suit, BOT};
use serde::{Deserialize, Serialize};

/// The game, as `crate::lan::Room::game` and `Join::game` name it.
pub const GAME: &str = "guandan";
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
}

impl Game {
    /// The game as `seat` sees it: its events, its own hand, the other hands as so many cards, no lot.
    pub fn seen_by(&self, seat: usize) -> Game {
        let mut log = Vec::new();
        let mut trick = 0;
        for (at, event) in self.log.iter().enumerate() {
            if at == self.trick { trick = log.len() }
            if event.seen_by(seat) { log.push(event.clone()) }
        }
        if self.trick >= self.log.len() { trick = log.len() }
        let hands = self.hands.iter().enumerate().map(|(at, cards)| if at + 1 == seat { cards.clone() } else { vec![Card::new(2, Suit::Spades); cards.len()] }).collect();
        Game { rules: self.rules.clone(), levels: self.levels, hand: self.hand, level: self.level, hands, out: self.out.clone(), stage: self.stage.clone(), log, trick, lot: 0 }
    }
}

/// What the guest of `seat` is shown of `played` (none before the deal): the game by its eyes, who plays each seat
/// by kind only (the code player, a person, a model) and by the names in `seats`, the seat as its own.
pub fn sight(played: Option<&Played>, seat: usize, seats: Vec<String>) -> Sight {
    let played = played.map(|played| Played {
        id: played.id.clone(),
        created_at: played.created_at.clone(),
        game: played.game.seen_by(seat),
        // The host's own seat is a person at another computer, as a guest's is, whatever it was kept as.
        models: played.models.iter().enumerate().map(|(at, model)| if played.person == Some(at + 1) || model == LAN { LAN.into() } else if model == BOT { model.clone() } else { "model".into() }).collect(),
        titles: seats.clone(),
        person: Some(seat),
    });
    Sight { seat, seats, played }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guandan::{bot, Answer, Rules, What};

    #[test]
    fn a_guest_sees_its_own_hand_and_only_how_many_the_others_hold() {
        let mut game = Game::new(Rules::default(), 7);
        // A few plays in, so a trick is on the table.
        for _ in 0..3 {
            let ask = game.pending().remove(0);
            let answer = bot::choose(&game, &ask);
            game.answer(ask.seat, answer).unwrap();
        }
        let seen = game.seen_by(3);
        assert_eq!(seen.holds(3), game.holds(3));
        for other in [1, 2, 4] {
            assert_eq!(seen.holds(other).len(), game.holds(other).len());
            assert!(seen.holds(other).iter().all(|card| *card == Card::new(2, Suit::Spades)));
        }
        assert_eq!(seen.lot, 0);
        // Its own deal is there, nobody else's.
        let dealt: Vec<&What> = seen.log.iter().map(|event| &event.what).filter(|what| matches!(what, What::Dealt { .. })).collect();
        assert_eq!(dealt.len(), 1);
        assert!(seen.log.iter().all(|event| event.seen_by(3)));
        let json = serde_json::to_string(&seen).unwrap();
        for other in [1, 2, 4] {
            let Some(What::Dealt { cards }) = game.log.iter().find(|event| event.seen_by(other) && !event.seen_by(3)).map(|event| &event.what) else { panic!() };
            assert!(!json.contains(&format!("\"cards\":{}", serde_json::to_string(cards).unwrap())));
        }
        // The trick on the table begins at the same event.
        assert_eq!(seen.log[seen.trick..].len(), game.log[game.trick..].iter().filter(|event| event.seen_by(3)).count());
        assert_eq!(seen.pending(), game.pending());
    }

    #[test]
    fn a_decision_checked_on_the_seats_game_is_taken_by_the_real_one() {
        let mut game = Game::new(Rules::default(), 11);
        for _ in 0..20 {
            let ask = game.pending().remove(0);
            let answer = bot::choose(&game, &ask);
            // The guest's window checks the answer on what it was shown, and the host's takes it.
            let mut seen = game.seen_by(ask.seat);
            seen.answer(ask.seat, answer.clone()).unwrap();
            game.answer(ask.seat, answer).unwrap();
            assert_eq!(seen.holds(ask.seat), game.holds(ask.seat));
        }
        // What does not hold on the real game does not on the seat's either.
        let ask = game.pending().remove(0);
        let wrong = Answer::cards(vec![Card::new(16, Suit::Spades); 3]);
        assert_eq!(game.seen_by(ask.seat).answer(ask.seat, wrong.clone()).is_err(), game.clone().answer(ask.seat, wrong).is_err());
    }

    #[test]
    fn a_guest_is_told_who_plays_each_seat_by_kind_only() {
        let played = Played { id: "G-1".into(), game: Game::new(Rules::default(), 3), models: vec![BOT.into(), "P-secret".into(), LAN.into(), String::new()], titles: vec!["你".into(), "m".into(), "甲".into(), "m".into()], person: Some(1), ..Played::default() };
        let sight = sight(Some(&played), 3, vec!["主机".into(), "m".into(), "甲".into(), "m".into()]);
        let shown = sight.played.unwrap();
        // Seat 1 is the host's own, kept as the code player's.
        assert_eq!(shown.models, vec!["lan", "model", "lan", "model"]);
        assert_eq!(shown.person, Some(3));
        assert_eq!(shown.titles[0], "主机");
        assert_eq!(shown.game.holds(3), played.game.holds(3));
    }
}
