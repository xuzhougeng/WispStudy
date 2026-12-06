//! 数出来的习惯: what the person keeps doing by hand, counted with no model, and offered once as a standing choice
//! where that choice already has a home. Two are counted, both plain arithmetic:
//!
//! - which of the three versions of 换个说法 and 译成… (`versions::Kind`) the person takes: once one kind is taken
//!   `RUN` times running, or `MAJORITY` of the last `WINDOW` times, the window asks once whether to list it first
//!   (`VersionHabit`, kept in the settings: a habit of the person's, the same in every library);
//! - the requirement for this once typed under a card of versions: the same one (`ask_key`) typed for one
//!   manuscript `TIMES` times has the window ask once whether to make it a line of the manuscript's requirement
//!   (`repeated_asks`, a table beside the library's own, since a requirement is the manuscript's).
//!
//! A question is put once: taken, declined or let be, it is not put again, and what might be the same is not
//! counted as the same (宁可漏问，不要错问). What is taken is written by the window on the person's press: the order
//! into the settings, the line into the manuscript's requirement (`with_line`). Nothing here asks a model.

use crate::store::Store;
use crate::time::now_iso;
use crate::versions::Kind;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// The same kind taken this many times running is a habit.
pub const RUN: usize = 4;
/// Or this many of the last `WINDOW` times.
pub const MAJORITY: usize = 6;
/// The picks counted: the latest this many.
pub const WINDOW: usize = 8;

/// The kind that comes first while none is chosen: the first the request asks for (`versions::KINDS`).
fn first_by_default() -> Kind {
    crate::versions::KINDS[0].0
}

/// Which versions the person takes, and what came of asking about it. In the settings (`Settings::version_habit`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VersionHabit {
    /// The kinds taken lately, the latest last, at most `WINDOW` (`Kind::key`).
    pub picks: Vec<String>,
    /// The kind listed first, by the person's yes (`Kind::key`); empty for the order the answer has them in.
    pub first: String,
    /// The question was put: it is not put again.
    pub asked: bool,
}

impl VersionHabit {
    /// The kind listed first by the person's choice, if any.
    pub fn first(&self) -> Option<Kind> {
        Kind::from_key(&self.first)
    }

    /// A version of `kind` taken from a card of three; one of an answer that named no kinds is not counted.
    pub fn pick(&mut self, kind: Kind) {
        if kind == Kind::Other { return }
        self.picks.push(kind.key().to_string());
        let over = self.picks.len().saturating_sub(WINDOW);
        self.picks.drain(..over);
    }

    /// The kind there is reason to ask about: taken `RUN` times running or `MAJORITY` of the last `WINDOW`, and not
    /// first already (chosen, or first by default); none once the question was put.
    pub fn due(&self) -> Option<Kind> {
        if self.asked { return None }
        let kinds: Vec<Kind> = self.picks.iter().filter_map(|key| Kind::from_key(key)).collect();
        let last = *kinds.last()?;
        let ran = kinds.len() >= RUN && kinds[kinds.len() - RUN..].iter().all(|kind| *kind == last);
        let found = if ran { Some(last) } else { [Kind::Close, Kind::Idiomatic, Kind::Concise].into_iter().find(|kind| kinds.iter().filter(|taken| *taken == kind).count() >= MAJORITY) };
        found.filter(|kind| Some(*kind) != self.first() && (self.first().is_some() || *kind != first_by_default()))
    }

    /// Put the question, if there is one to put: it is marked put, and not put again whatever comes of it.
    pub fn ask(&mut self) -> Option<Kind> {
        let due = self.due()?;
        self.asked = true;
        Some(due)
    }

    /// The person's answer to the question about `kind`.
    pub fn answer(&mut self, kind: Kind, yes: bool) {
        self.asked = true;
        if yes { self.first = kind.key().to_string() }
    }
}

/// The same requirement for this once, typed this many times for one manuscript, is asked about.
pub const TIMES: i64 = 3;

/// The table, made with the library's own. An older build leaves it alone.
pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS repeated_asks (
    -- The manuscript it was typed for.
    manuscript_id TEXT NOT NULL,
    -- The requirement as `ask_key` reads it: what tells two typings for the same.
    key TEXT NOT NULL,
    -- As it was typed last.
    said TEXT NOT NULL,
    times INTEGER NOT NULL DEFAULT 0,
    -- The question was put (1): it is not put again.
    asked INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (manuscript_id, key)
);
"#;

/// What tells two requirements typed for the same: their letters and digits alone, in small letters, full-width
/// ones read as the ASCII they stand for. Spaces, punctuation and symbols are left out, nothing else: 「用被动语态。」
/// and 「用 被动语态」 are the same, 「用被动语态」 and 「多用被动语态」 are not.
pub fn ask_key(text: &str) -> String {
    text.chars()
        .map(|c| if ('\u{ff01}'..='\u{ff5e}').contains(&c) { char::from_u32(c as u32 - 0xfee0).unwrap_or(c) } else { c })
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `text` (a requirement, a screening goal) says `line` already: its letters hold the line's (`ask_key`).
pub fn says(text: &str, line: &str) -> bool {
    let line = ask_key(line);
    !line.is_empty() && ask_key(text).contains(&line)
}

/// `text` with `line` added as its last line: what a requirement or a screening goal is once a sentence is put in.
pub fn with_line(text: &str, line: &str) -> String {
    let (text, line) = (text.trim_end(), line.trim());
    if text.trim().is_empty() { line.to_string() } else { format!("{text}\n{line}") }
}

impl Store {
    /// A requirement for this once typed under a card of versions for `manuscript`: counted. The requirement to ask
    /// about, as typed this time, when this typing brought it to `TIMES` and it was never asked about (it is marked
    /// asked then). Not counted: one that names a term (`glossary::named_term`: the card offers 记入术语表 for it),
    /// one `requirement` (the manuscript's) says already, one of fewer than two letters.
    pub fn count_ask(&mut self, manuscript: &str, said: &str, requirement: &str) -> Result<Option<String>> {
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        let key = ask_key(&said);
        if manuscript.is_empty() || key.chars().count() < 2 || crate::glossary::named_term(&said).is_some() || says(requirement, &said) { return Ok(None) }
        self.db.execute(
            "INSERT INTO repeated_asks (manuscript_id, key, said, times, updated_at) VALUES (?1, ?2, ?3, 1, ?4)
             ON CONFLICT (manuscript_id, key) DO UPDATE SET said = excluded.said, times = times + 1, updated_at = excluded.updated_at",
            params![manuscript, key, said, now_iso()],
        )?;
        let (times, asked): (i64, bool) = self.db.query_row("SELECT times, asked FROM repeated_asks WHERE manuscript_id = ?1 AND key = ?2", params![manuscript, key], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if asked || times < TIMES { return Ok(None) }
        self.db.execute("UPDATE repeated_asks SET asked = 1 WHERE manuscript_id = ?1 AND key = ?2", params![manuscript, key])?;
        Ok(Some(said))
    }

    /// How many times a requirement was typed for a manuscript, and whether it was asked about: what a replay shows.
    pub fn ask_count(&self, manuscript: &str, said: &str) -> Result<(i64, bool)> {
        let found = self.db.query_row("SELECT times, asked FROM repeated_asks WHERE manuscript_id = ?1 AND key = ?2", params![manuscript, ask_key(said)], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        Ok(found.unwrap_or((0, false)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picked(kinds: &[Kind]) -> VersionHabit {
        let mut habit = VersionHabit::default();
        for kind in kinds { habit.pick(*kind) }
        habit
    }

    #[test]
    fn a_kind_taken_four_times_running_is_asked_about_once() {
        use Kind::*;
        assert_eq!(picked(&[Idiomatic, Idiomatic, Idiomatic]).due(), None);
        let mut habit = picked(&[Concise, Idiomatic, Idiomatic, Idiomatic, Idiomatic]);
        assert_eq!(habit.due(), Some(Idiomatic));
        assert_eq!(habit.ask(), Some(Idiomatic));
        // Put once: whatever comes of it, more of the same asks nothing.
        for _ in 0..8 { habit.pick(Idiomatic) }
        assert_eq!(habit.ask(), None);
        // Declined, nothing is listed first.
        habit.answer(Idiomatic, false);
        assert_eq!(habit.first(), None);
    }

    #[test]
    fn a_kind_taken_most_of_the_last_times_is_a_habit_too() {
        use Kind::*;
        // Six of eight, never four running.
        let habit = picked(&[Concise, Concise, Concise, Idiomatic, Concise, Concise, Concise, Idiomatic]);
        assert_eq!(habit.due(), Some(Concise));
        // Five of eight is not enough.
        assert_eq!(picked(&[Concise, Concise, Idiomatic, Concise, Close, Concise, Concise, Idiomatic]).due(), None);
        // Only the last eight count.
        let old = picked(&[Concise, Concise, Concise, Concise, Concise, Concise, Close, Idiomatic, Close, Idiomatic, Close, Idiomatic, Close, Idiomatic]);
        assert_eq!((old.picks.len(), old.due()), (WINDOW, None));
    }

    #[test]
    fn what_is_first_already_is_not_asked_about() {
        use Kind::*;
        // 贴近原文 comes first while nothing is chosen.
        assert_eq!(picked(&[Close, Close, Close, Close]).due(), None);
        let mut habit = picked(&[Concise, Concise, Concise, Concise]);
        habit.answer(Concise, true);
        assert_eq!(habit.first(), Some(Concise));
        let mut again = VersionHabit { first: "concise".into(), ..Default::default() };
        for _ in 0..4 { again.pick(Concise) }
        assert_eq!(again.due(), None);
        // With another chosen first, 贴近原文 is no longer first by default.
        for _ in 0..4 { again.pick(Close) }
        assert_eq!(again.due(), Some(Close));
        // An answer without kinds counts for nothing.
        assert_eq!(picked(&[Other, Other, Other, Other]).picks.len(), 0);
    }

    #[test]
    fn the_same_requirement_is_the_same_letters() {
        assert_eq!(ask_key("用被动语态。"), ask_key(" 用 被动语态 "));
        assert_eq!(ask_key("Use the passive voice."), ask_key("use the PASSIVE voice"));
        assert_eq!(ask_key("ｕｓｅ　ｗｅ"), "usewe");
        assert_ne!(ask_key("用被动语态"), ask_key("多用被动语态"));
        assert!(says("美式拼写\n第一人称用 we。", "第一人称用we"));
        assert!(!says("", "用被动语态"));
        assert_eq!(with_line("", " 用被动语态 "), "用被动语态");
        assert_eq!(with_line("美式拼写\n", "用被动语态"), "美式拼写\n用被动语态");
    }

    #[test]
    fn a_requirement_typed_three_times_for_one_manuscript_is_asked_about_once() {
        let mut store = Store::in_memory(std::path::Path::new("/tmp")).unwrap();
        assert_eq!(store.count_ask("m1", "用被动语态", "").unwrap(), None);
        assert_eq!(store.count_ask("m1", "用被动语态。", "").unwrap(), None);
        // Another manuscript keeps its own count.
        assert_eq!(store.count_ask("m2", "用被动语态", "").unwrap(), None);
        assert_eq!(store.count_ask("m1", "用 被动语态", "").unwrap().as_deref(), Some("用 被动语态"));
        assert_eq!(store.ask_count("m1", "用被动语态").unwrap(), (3, true));
        // Asked once: the fourth and fifth time ask nothing.
        assert_eq!(store.count_ask("m1", "用被动语态", "").unwrap(), None);
        assert_eq!(store.count_ask("m1", "用被动语态", "").unwrap(), None);
        assert_eq!(store.ask_count("m2", "用被动语态").unwrap(), (1, false));
    }

    #[test]
    fn what_has_a_home_already_is_not_counted() {
        let mut store = Store::in_memory(std::path::Path::new("/tmp")).unwrap();
        for _ in 0..4 {
            // A term has 记入术语表; what the requirement says already is said.
            assert_eq!(store.count_ask("m1", "niche 译作 微环境", "").unwrap(), None);
            assert_eq!(store.count_ask("m1", "用被动语态", "方法部分用被动语态").unwrap(), None);
            assert_eq!(store.count_ask("m1", "。", "").unwrap(), None);
        }
        assert_eq!(store.ask_count("m1", "niche 译作 微环境").unwrap(), (0, false));
        assert_eq!(store.ask_count("m1", "用被动语态").unwrap(), (0, false));
    }
}
