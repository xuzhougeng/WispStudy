//! The code player: a seat played by rules of thumb, with no model, fast and free. It also gives the person a hint
//! (提示) and stands in for a model whose answers did not hold.
//!
//! It leads low and sheds many cards at once, keeping groups whole (a bomb most of all) and the wild hearts and the
//! jokers for later; it lets a partner's play stand; it beats an opponent's play with the least that will, and bombs
//! only when the opponent is near the end, the play is high, or its own hand is.

use super::{Act, Answer, Ask, Card, Combo, Game, Kind, beating, partner, plays, readings};

/// What a play costs the hand: how high it is, less the cards it sheds, more for each group it breaks (a bomb's most)
/// and each wild heart or joker it spends.
fn cost(combo: &Combo, hand: &[Card], level: u8) -> i32 {
    let mut cost = combo.rank as i32 - 2 * combo.cards.len() as i32;
    let mut ranks: Vec<u8> = combo.cards.iter().filter(|card| !card.wild(level)).map(|card| card.rank).collect();
    ranks.dedup();
    for rank in ranks {
        let held = hand.iter().filter(|card| card.rank == rank && !card.wild(level)).count();
        let used = combo.cards.iter().filter(|card| card.rank == rank && !card.wild(level)).count();
        if used < held { cost += if held >= 4 { 9 } else { 3 } }
    }
    cost += 7 * combo.cards.iter().filter(|card| card.wild(level)).count() as i32;
    if combo.kind != Kind::Pair { cost += 6 * combo.cards.iter().filter(|card| card.joker()).count() as i32 }
    cost
}

/// The whole hand, when it is one play that is allowed now.
fn all_out(game: &Game, hand: &[Card], top: Option<&Combo>) -> Option<Combo> {
    readings(hand, game.level).into_iter().find(|combo| top.is_none_or(|top| combo.beats(top)))
}

fn playing(combo: &Combo) -> Answer {
    Answer { cards: combo.cards.clone(), kind: Some(combo.kind), ..Answer::default() }
}

/// What the code player does when asked `ask`.
pub fn choose(game: &Game, ask: &Ask) -> Answer {
    let hand = game.holds(ask.seat);
    let level = game.level;
    match &ask.act {
        Act::Return { .. } => {
            let lone = |card: &Card| hand.iter().filter(|other| other.rank == card.rank).count() == 1;
            let small: Vec<Card> = hand.iter().copied().filter(|card| card.rank <= 10 && !card.wild(level)).collect();
            let card = small.iter().copied().filter(lone).min_by_key(|card| card.power(level))
                .or_else(|| small.iter().copied().min_by_key(|card| card.power(level)))
                .or_else(|| hand.iter().copied().min_by_key(|card| card.power(level)));
            Answer::cards(card.into_iter().collect())
        }
        Act::Lead => {
            if let Some(combo) = all_out(game, hand, None) { return playing(&combo) }
            let all = plays(hand, level);
            let pick = all.iter().filter(|combo| !combo.kind.bomb()).min_by_key(|combo| cost(combo, hand, level))
                .or_else(|| all.iter().min_by_key(|combo| (combo.class(), combo.rank)));
            pick.map_or_else(|| Answer::cards(hand[..1].to_vec()), playing)
        }
        Act::Follow { top, by } => {
            if let Some(combo) = all_out(game, hand, Some(top)) { return playing(&combo) }
            if *by == partner(ask.seat) { return Answer::pass() }
            let options = beating(hand, level, top);
            let plain = options.iter().filter(|combo| !combo.kind.bomb()).min_by_key(|combo| (cost(combo, hand, level), combo.rank));
            if let Some(combo) = plain {
                // What the hand would rather keep (a broken bomb, a wild heart, a joker) is spent only when it matters.
                let dear = cost(combo, hand, level) - combo.rank as i32 + 2 * combo.cards.len() as i32 >= 9;
                let pressing = game.holds(*by).len() <= 10 || top.rank >= 14;
                if !dear || pressing { return playing(combo) }
                return Answer::pass();
            }
            let bomb = options.iter().filter(|combo| combo.kind.bomb()).min_by_key(|combo| (combo.class(), combo.rank));
            let worth = game.holds(*by).len() <= 10 || top.rank >= 15 || top.kind.bomb() || hand.len() <= 8;
            match bomb {
                Some(combo) if worth => playing(combo),
                _ => Answer::pass(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guandan::{Goal, Rules, Suit, What};

    fn cards(words: &str) -> Vec<Card> {
        words.split_whitespace().map(|word| { let (rank, suit) = Card::read(word).unwrap(); Card::new(rank, suit.unwrap_or(Suit::Spades)) }).collect()
    }

    #[test]
    fn it_leads_low_keeps_a_bomb_whole_and_lets_a_partner_s_play_stand() {
        let mut game = Game::with_hands(Rules { goal: Goal::One }, vec![cards("♠3 ♣3 ♠9 ♣9 ♦9 ♥9 ♠K"), cards("♠4"), cards("♠5"), cards("♠6")], 2, 1);
        let lead = choose(&game, &game.pending()[0]);
        assert_eq!(lead.cards, cards("♠3 ♣3"), "the low pair, not a nine out of the bomb");
        game.answer(1, lead).unwrap();
        assert_eq!(game.pending()[0].seat, 2);
        game.answer(2, Answer::pass()).unwrap();
        assert_eq!(choose(&game, &game.pending()[0]), Answer::pass(), "a partner's pair stands");
    }

    #[test]
    fn it_goes_out_when_the_whole_hand_is_one_play() {
        let game = Game::with_hands(Rules { goal: Goal::One }, vec![cards("♠3 ♣3 ♦3 ♠5 ♣5"), cards("♠4"), cards("♠5"), cards("♠6")], 2, 1);
        assert_eq!(choose(&game, &game.pending()[0]).cards.len(), 5);
    }

    #[test]
    fn a_game_of_code_players_ends() {
        for seed in 0..6 {
            let mut game = Game::new(Rules { goal: Goal::To { level: 6 } }, seed);
            let mut steps = 0;
            while let Some(ask) = game.pending().first().cloned() {
                let answer = choose(&game, &ask);
                game.answer(ask.seat, answer.clone()).unwrap_or_else(|err| panic!("seed {seed}, {ask:?}, {answer:?}: {err}"));
                steps += 1;
                assert!(steps < 20_000, "seed {seed} does not end");
            }
            assert!(game.over() && game.log.iter().any(|event| matches!(event.what, What::Ended { .. })), "seed {seed}");
            assert!(game.winner().is_some() || game.hand >= crate::guandan::MOST_HANDS);
        }
    }
}
