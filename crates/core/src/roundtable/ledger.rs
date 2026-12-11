//! The table's focuses as they stand after the rounds summed up so far: each round's summing up names the focuses it
//! raised or changed (`CruxPatch`), by an id the host keeps, and the ledger is those patches laid one over another in
//! the order of the rounds. It is worked out from the rounds, not kept: a round summed up again (`Roundtable::retry`)
//! leaves no trace of the summing up it replaced.

use super::{Checked, CruxPatch, Position, Raiser, Round, Roundtable, Status, Took};
use crate::model::title_key;

/// A focus: a question the guests split on, with where each stood on it round by round.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crux {
    pub id: String,
    /// `A`, `B` …: its place among the focuses, by when it was raised.
    pub letter: String,
    pub question: String,
    pub status: Status,
    pub raised_by: Raiser,
    pub raised_in: usize,
    /// The last round that changed it.
    pub moved_in: usize,
    pub axis: Option<super::Axis>,
    pub settle_by: String,
    pub resolution: String,
    /// Every position taken on it, in the order of the rounds.
    pub positions: Vec<Position>,
    /// Its status after each round that changed it.
    pub history: Vec<(usize, Status)>,
}

impl Crux {
    /// Where each guest stands on it now: its last position, the guests in the order they first took one.
    pub fn standing(&self) -> Vec<&Position> {
        let mut guests: Vec<usize> = vec![];
        for position in &self.positions { if !guests.contains(&position.guest) { guests.push(position.guest) } }
        guests.into_iter().filter_map(|guest| self.positions.iter().rev().find(|position| position.guest == guest)).collect()
    }

    /// A guest's positions on it, first to last.
    pub fn of(&self, guest: usize) -> Vec<&Position> {
        self.positions.iter().filter(|position| position.guest == guest).collect()
    }

    /// The person took a position on it, or raised it.
    pub fn yours(&self) -> bool {
        self.raised_by == Raiser::You || self.positions.iter().any(|position| position.guest == super::YOU)
    }
}

/// `A` for the first, `B` for the second … `Z`, then `AA`.
pub fn letter(n: usize) -> String {
    let mut n = n + 1;
    let mut out = String::new();
    while n > 0 {
        n -= 1;
        out.insert(0, (b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    out
}

/// The focus of `ledger` a patch is about: by its id, else by its question.
fn find(ledger: &[Crux], patch: &CruxPatch) -> Option<usize> {
    let id = patch.id.trim();
    ledger.iter().position(|crux| !id.is_empty() && crux.id == id).or_else(|| {
        let key = title_key(&patch.question);
        (!key.is_empty()).then(|| ledger.iter().position(|crux| title_key(&crux.question) == key)).flatten()
    })
}

/// The focuses after `rounds`.
pub fn fold(rounds: &[Round]) -> Vec<Crux> {
    let mut ledger: Vec<Crux> = vec![];
    for round in rounds {
        let Some(digest) = &round.digest else { continue };
        for patch in &digest.cruxes {
            let positions = patch.positions.iter().map(|position| Position { round: round.n, ..position.clone() });
            match find(&ledger, patch) {
                Some(at) => {
                    let crux = &mut ledger[at];
                    if !patch.question.is_empty() { crux.question = patch.question.clone() }
                    if patch.axis.is_some() { crux.axis = patch.axis.clone() }
                    if !patch.settle_by.is_empty() { crux.settle_by = patch.settle_by.clone() }
                    if !patch.resolution.is_empty() { crux.resolution = patch.resolution.clone() }
                    if patch.status != crux.status { crux.history.push((round.n, patch.status)) }
                    crux.status = patch.status;
                    crux.positions.extend(positions);
                    crux.moved_in = round.n;
                }
                None => {
                    if patch.question.is_empty() { continue }
                    let id = if patch.id.trim().is_empty() { title_key(&patch.question) } else { patch.id.trim().to_string() };
                    ledger.push(Crux { id, letter: letter(ledger.len()), question: patch.question.clone(), status: patch.status, raised_by: patch.raised_by, raised_in: round.n, moved_in: round.n, axis: patch.axis.clone(), settle_by: patch.settle_by.clone(), resolution: patch.resolution.clone(), positions: positions.collect(), history: vec![(round.n, patch.status)] });
                }
            }
        }
    }
    ledger
}

impl Roundtable {
    /// The table's focuses as they stand.
    pub fn ledger(&self) -> Vec<Crux> {
        fold(&self.rounds)
    }
}

/// What changed in a round, for the card that says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// A focus came to an agreement.
    Settled,
    Converging,
    /// A guest moved on a focus, or gave it up.
    Moved,
    /// A focus was raised.
    Raised,
    /// Citations of the round were found.
    Verified,
}

impl ChangeKind {
    pub fn label(self) -> &'static str {
        match self {
            ChangeKind::Settled => "达成共识",
            ChangeKind::Converging => "渐趋一致",
            ChangeKind::Moved => "观点调整",
            ChangeKind::Raised => "新焦点",
            ChangeKind::Verified => "新增核实",
        }
    }
}

/// One thing a round changed: of a focus (its id) and a guest when it is about one, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub kind: ChangeKind,
    pub crux: Option<String>,
    pub guest: Option<usize>,
    pub text: String,
}

/// What round `n` changed, the weightiest first: agreements, focuses coming together, guests that moved, focuses
/// raised (after the first round: in the first every focus is new), and how many of its citations were found.
pub fn changes(ledger: &[Crux], round: &Round) -> Vec<Change> {
    let n = round.n;
    let mut out = vec![];
    let became = |crux: &Crux| crux.history.iter().find(|(at, _)| *at == n).map(|(_, status)| *status);
    for crux in ledger.iter().filter(|crux| became(crux) == Some(Status::Settled)) {
        out.push(Change { kind: ChangeKind::Settled, crux: Some(crux.id.clone()), guest: None, text: if crux.resolution.is_empty() { crux.question.clone() } else { crux.resolution.clone() } });
    }
    for crux in ledger.iter().filter(|crux| became(crux) == Some(Status::Converging) && crux.raised_in < n) {
        out.push(Change { kind: ChangeKind::Converging, crux: Some(crux.id.clone()), guest: None, text: crux.question.clone() });
    }
    for crux in ledger {
        for position in crux.positions.iter().filter(|position| position.round == n && matches!(position.took, Took::Shifted | Took::Conceded)) {
            out.push(Change { kind: ChangeKind::Moved, crux: Some(crux.id.clone()), guest: Some(position.guest), text: position.text.clone() });
        }
    }
    for crux in ledger.iter().filter(|crux| crux.raised_in == n && n > 1) {
        out.push(Change { kind: ChangeKind::Raised, crux: Some(crux.id.clone()), guest: None, text: crux.question.clone() });
    }
    let verified = round.speeches.iter().flat_map(|speech| speech.cites.iter()).filter(|cite| cite.checked == Checked::Verified).count();
    if verified > 0 { out.push(Change { kind: ChangeKind::Verified, crux: None, guest: None, text: verified.to_string() }) }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roundtable::{Axis, Cite, Digest, Speech};

    fn patch(id: &str, question: &str, status: Status, positions: Vec<(usize, Option<u8>, Took)>) -> CruxPatch {
        CruxPatch { id: id.into(), question: question.into(), status, positions: positions.into_iter().map(|(guest, at, took)| Position { guest, at, text: format!("{guest} 的看法"), took, ..Default::default() }).collect(), ..Default::default() }
    }

    fn round(n: usize, cruxes: Vec<CruxPatch>) -> Round {
        Round { n, digest: Some(Digest { cruxes, ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn focuses_keep_their_ids_and_letters_from_round_to_round() {
        let mut first = patch("peak", "主峰读的是染色质吗？", Status::Open, vec![(1, Some(10), Took::New), (2, Some(80), Took::New)]);
        first.axis = Some(Axis { left: "看峰位".into(), right: "看酶".into() });
        let rounds = vec![
            round(1, vec![first, patch("motif", "末端基序是酶的指纹吗？", Status::Open, vec![])]),
            // The second round moves one guest on the first focus, settles the second, raises a third; the host
            // wrote the first one's question again in other words, under its id.
            round(2, vec![patch("peak", "主峰位置能读出染色质状态吗？", Status::Converging, vec![(2, Some(45), Took::Shifted)]), patch("", "末端基序是酶的指纹吗？", Status::Settled, vec![]), patch("cost", "成本谁来出？", Status::Open, vec![])]),
        ];
        let ledger = fold(&rounds);
        assert_eq!(ledger.iter().map(|crux| (crux.letter.as_str(), crux.id.as_str(), crux.status)).collect::<Vec<_>>(), vec![("A", "peak", Status::Converging), ("B", "motif", Status::Settled), ("C", "cost", Status::Open)]);
        let peak = &ledger[0];
        assert_eq!((peak.question.as_str(), peak.raised_in, peak.moved_in), ("主峰位置能读出染色质状态吗？", 1, 2));
        assert!(peak.axis.is_some(), "an axis said once stays");
        // Guest 2 went from 80 to 45; where each stands now is its last word.
        assert_eq!(peak.of(2).iter().map(|position| (position.round, position.at)).collect::<Vec<_>>(), vec![(1, Some(80)), (2, Some(45))]);
        assert_eq!(peak.standing().iter().map(|position| (position.guest, position.at)).collect::<Vec<_>>(), vec![(1, Some(10)), (2, Some(45))]);
        // What round 2 changed: the agreement first, then the one coming together, the guest that moved, the new focus.
        let second = Round { n: 2, speeches: vec![Speech { cites: vec![Cite { checked: Checked::Verified, ..Default::default() }, Cite::default()], ..Default::default() }], ..Default::default() };
        let kinds: Vec<ChangeKind> = changes(&ledger, &second).iter().map(|change| change.kind).collect();
        assert_eq!(kinds, vec![ChangeKind::Settled, ChangeKind::Converging, ChangeKind::Moved, ChangeKind::Raised, ChangeKind::Verified]);
        // In the first round every focus is new, which is no news.
        assert!(changes(&ledger, &Round { n: 1, ..Default::default() }).is_empty());
    }

    #[test]
    fn letters_go_on_past_z() {
        assert_eq!((letter(0), letter(25), letter(26), letter(27)), ("A".to_string(), "Z".to_string(), "AA".to_string(), "AB".to_string()));
    }
}
