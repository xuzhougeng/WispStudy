//! 筛选记录: what the 筛选 page wrote, kept so that a screening can be taken
//! back later, not only while the page is open. A write is one confirmation
//! of the suggestions (`confirm`), or the decisions of one round of 逐篇
//! (`round`) or of one visit to the queue (`queue`); each of its lines is a
//! paper as it was before a decision and as the decision left it. The
//! decisions and their lines are written in one transaction
//! (`Store::record_screenings`), so the record never says what did not
//! happen. Taking a write back gives each paper what it was before the write,
//! but only where the paper is still as the write left it: a decision made
//! since, on the page or anywhere else, stays (`Store::undo_screening_write`).
//! A write can also be gone back to: the record tells how the library stood
//! when it was done (`Store::screening_moment`), and the papers decided
//! otherwise since get that status again, as a write of its own
//! (`Store::return_to_screening`). Nothing leaves the record by that: after
//! going back from the fifth write to the third and screening on, the fourth
//! and the fifth are still there to go back to.

use crate::model::{SCREENINGS, one_of};
use crate::screening::{Before, tally};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

/// The tables, made with the library's own (`store::SCHEMA`). An older build
/// leaves them alone; what it decides meanwhile is a decision made since, which
/// taking a write back leaves as it is.
pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS screening_writes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK (kind IN ('confirm', 'round', 'queue')),
    made_at TEXT NOT NULL,
    -- The library's screening goal when it was written.
    criteria TEXT NOT NULL DEFAULT '',
    -- When it was taken back; empty while it stands.
    undone_at TEXT NOT NULL DEFAULT ''
);

-- A paper of a write, in the order decided (a paper decided twice in a round
-- has two lines): what it was before the decision, and what it became.
CREATE TABLE IF NOT EXISTS screening_write_papers (
    write_id INTEGER NOT NULL REFERENCES screening_writes(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    paper_id TEXT NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    was_status TEXT NOT NULL,
    was_reason TEXT NOT NULL DEFAULT '',
    was_reviewed_at TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    reviewed_at TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (write_id, seq)
);

-- The requests of a phone whose decisions went into a write (`screen`, 筛选 on
-- the phone), by the request's id, written in the same transaction as the
-- decisions: one sent again (its answer was lost, the computer restarted) is
-- answered from the write and not written twice.
CREATE TABLE IF NOT EXISTS screening_requests (
    id TEXT PRIMARY KEY NOT NULL,
    write_id INTEGER NOT NULL REFERENCES screening_writes(id) ON DELETE CASCADE,
    made_at TEXT NOT NULL
);
"#;

/// The kinds of write, with the name of the face of 筛选 each is made on.
pub const KINDS: [(&str, &str); 8] = [("confirm", "确认建议"), ("round", "逐篇"), ("queue", "批量"), ("titles", "过标题"), ("next", "下一轮"), ("phone", "手机"), ("restore", "恢复"), ("own", "放进筛选")];

/// The kinds the first table's CHECK does not take: each is stored as the kind it is a face of, with its own name
/// in the column `face` (added later). An older build lists such a write as that kind.
const FACES: [(&str, &str); 5] = [("titles", "queue"), ("next", "queue"), ("phone", "round"), ("restore", "queue"), ("own", "queue")];

/// One decision: the paper as it was, and what it becomes.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub before: Before,
    pub status: String,
    pub reason: String,
    /// When it was decided; empty for a paper that waits again.
    pub reviewed_at: String,
}

impl Decision {
    pub fn paper_id(&self) -> &str {
        &self.before.paper_id
    }
}

/// A write as 筛选记录 lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreeningWrite {
    pub id: i64,
    pub kind: String,
    pub made_at: String,
    pub criteria: String,
    /// When it was taken back; empty while it stands.
    pub undone_at: String,
    /// Its papers, each once, by what it made of them last, in the order of `SCREENINGS`.
    pub counts: [usize; 4],
    /// How many of them are still as it left them: those taking it back would change.
    pub standing: usize,
    /// Of a write that went back to an earlier one (`restore`): when that one was made, and the library's goal before,
    /// which taking it back brings back.
    pub back_to: String,
    pub was_criteria: String,
}

impl ScreeningWrite {
    pub fn papers(&self) -> usize {
        self.counts.iter().sum()
    }

    pub fn undone(&self) -> bool {
        !self.undone_at.is_empty()
    }
}

/// How the library stood around a write, as the record tells it (`Store::screening_moment`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreeningMoment {
    /// The papers the library had then, by status, in the order of `SCREENINGS`: without what the write made of its
    /// papers, and with it. Papers deleted for good since are in neither.
    pub before: [usize; 4],
    pub after: [usize; 4],
    /// What going back to the write decides: the papers whose status is another now, each as it is and as it was then.
    /// Papers added since are not among them, nor those in the trash.
    pub changes: Vec<Decision>,
}

/// A line of the record on the line of time.
struct Dated {
    at: String,
    write: i64,
    undone_at: String,
    decision: Decision,
}

/// The status and reason a paper had at `cutoff`, the end of `write`. `lines` are the paper's, in
/// order of time; `now` is the paper as it is. The last line up to then says it, if its write stood then, unless the
/// paper was decided elsewhere after that line and still before the end (a decision outside 筛选 has no line, but the
/// paper keeps when it was decided, and the next line what it found). Without such a line it is what the next line
/// found, or what the paper is now.
fn standing_at<'a>(lines: &'a [Dated], now: &'a Before, write: i64, cutoff: &str) -> (&'a str, &'a str) {
    let past = |line: &Dated| line.write == write || (line.at.as_str(), line.write) < (cutoff, write);
    let found = lines.iter().find(|line| !past(line)).map_or(now, |line| &line.decision.before);
    let last = lines.iter().rfind(|line| past(line) && (line.write == write || line.undone_at.is_empty() || line.undone_at.as_str() > cutoff));
    match last {
        Some(line) if !(found.reviewed_at > line.at && found.reviewed_at.as_str() <= cutoff) => (&line.decision.status, &line.decision.reason),
        _ => (&found.screening, &found.reason),
    }
}

/// Give a paper its screening: the status, the reason kept with it and when it was decided.
pub(crate) fn set_screening(db: &Connection, id: &str, status: &str, reason: &str, reviewed_at: &str) -> Result<()> {
    if !one_of(&SCREENINGS, status) { bail!("不支持的收录状态：{status}") }
    let changed = db.execute("UPDATE papers SET screening_status = ?2, screening_reason = ?3, reviewed_at = ?4, updated_at = ?5 WHERE id = ?1", params![id, status, reason.trim(), reviewed_at, now_iso()])?;
    if changed == 0 { bail!("没有找到这篇文献：{id}") }
    Ok(())
}

/// Give the paper of a decision what it was before, if it is still as the decision left it. Whether it went back.
fn restore(db: &Connection, before: &Before, decision: &Decision) -> Result<bool> {
    let changed = db.execute(
        "UPDATE papers SET screening_status = ?2, screening_reason = ?3, reviewed_at = ?4, updated_at = ?5 WHERE id = ?1 AND screening_status = ?6 AND screening_reason = ?7 AND reviewed_at = ?8",
        params![before.paper_id, before.screening, before.reason.trim(), before.reviewed_at, now_iso(), decision.status, decision.reason.trim(), decision.reviewed_at],
    )?;
    Ok(changed > 0)
}

/// A line of a write as a decision.
fn line(r: &rusqlite::Row) -> rusqlite::Result<Decision> {
    Ok(Decision { before: Before { paper_id: r.get(0)?, screening: r.get(1)?, reason: r.get(2)?, reviewed_at: r.get(3)? }, status: r.get(4)?, reason: r.get(5)?, reviewed_at: r.get(6)? })
}

const LINE: &str = "paper_id, was_status, was_reason, was_reviewed_at, status, reason, reviewed_at";

impl Store {
    /// Write decisions of 筛选 and keep them in its record, in one
    /// transaction: all of them or none. They go onto `open` while it is a
    /// write that stands and was made under the goal `criteria`, else into a
    /// new write of `kind` under that goal, so a write has one goal; the
    /// write they went into is returned.
    pub fn record_screenings(&mut self, open: Option<i64>, kind: &str, criteria: &str, decisions: &[Decision]) -> Result<i64> {
        self.record_screenings_for(None, open, kind, criteria, decisions)
    }

    /// `record_screenings` for a phone's request `request`, kept with the
    /// write in the same transaction (`screening_request` finds it again).
    pub fn record_screenings_for(&mut self, request: Option<&str>, open: Option<i64>, kind: &str, criteria: &str, decisions: &[Decision]) -> Result<i64> {
        if !KINDS.iter().any(|(key, _)| *key == kind) { bail!("不支持的筛选记录：{kind}") }
        let tx = self.db.transaction()?;
        let standing = match open {
            Some(id) => tx.query_row("SELECT id FROM screening_writes WHERE id = ?1 AND undone_at = '' AND criteria = ?2", params![id, criteria.trim()], |r| r.get::<_, i64>(0)).optional()?,
            None => None,
        };
        let id = match standing {
            Some(id) => id,
            None => {
                let (stored, face) = FACES.iter().find(|(face, _)| *face == kind).map_or((kind, ""), |(face, of)| (*of, *face));
                tx.execute("INSERT INTO screening_writes(kind, made_at, criteria, face) VALUES (?1, ?2, ?3, ?4)", params![stored, now_iso(), criteria.trim(), face])?;
                tx.last_insert_rowid()
            }
        };
        let mut seq: i64 = tx.query_row("SELECT coalesce(max(seq), 0) FROM screening_write_papers WHERE write_id = ?1", [id], |r| r.get(0))?;
        for d in decisions {
            set_screening(&tx, d.paper_id(), &d.status, &d.reason, &d.reviewed_at)?;
            seq += 1;
            let b = &d.before;
            tx.execute(
                &format!("INSERT INTO screening_write_papers(write_id, seq, {LINE}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"),
                params![id, seq, b.paper_id, b.screening, b.reason.trim(), b.reviewed_at, d.status, d.reason.trim(), d.reviewed_at],
            )?;
        }
        if let Some(request) = request { tx.execute("INSERT INTO screening_requests(id, write_id, made_at) VALUES (?1, ?2, ?3)", params![request, id, now_iso()])?; }
        tx.commit()?;
        Ok(id)
    }

    /// The write a phone's request `request` went into, if it was written,
    /// and what `paper` was before its last line there.
    pub fn screening_request(&self, request: &str, paper: &str) -> Result<Option<(i64, String)>> {
        let Some(write) = self.db.query_row("SELECT write_id FROM screening_requests WHERE id = ?1", [request], |r| r.get::<_, i64>(0)).optional()? else { return Ok(None) };
        let was = self.db.query_row("SELECT was_status FROM screening_write_papers WHERE write_id = ?1 AND paper_id = ?2 ORDER BY seq DESC LIMIT 1", params![write, paper], |r| r.get::<_, String>(0)).optional()?;
        Ok(Some((write, was.unwrap_or_default())))
    }

    /// 筛选记录, the latest first. A write with no paper left (each decision
    /// taken back, or its papers deleted) is not listed.
    pub fn screening_writes(&self) -> Result<Vec<ScreeningWrite>> {
        let mut stmt = self.db.prepare("SELECT id, CASE WHEN face != '' THEN face ELSE kind END, made_at, criteria, undone_at, coalesce((SELECT made_at FROM screening_writes o WHERE o.id = w.back_to), ''), was_criteria FROM screening_writes w ORDER BY id DESC")?;
        let mut writes = stmt.query_map([], |r| Ok(ScreeningWrite { id: r.get(0)?, kind: r.get(1)?, made_at: r.get(2)?, criteria: r.get(3)?, undone_at: r.get(4)?, back_to: r.get(5)?, was_criteria: r.get(6)?, ..Default::default() }))?.collect::<rusqlite::Result<Vec<_>>>()?;
        // The last line of each paper in each write, and whether the paper is still as that line left it.
        let mut last: HashMap<(i64, String), (String, bool)> = HashMap::new();
        let mut stmt = self.db.prepare("SELECT l.write_id, l.paper_id, l.status, p.screening_status = l.status AND p.screening_reason = l.reason AND p.reviewed_at = l.reviewed_at FROM screening_write_papers l JOIN papers p ON p.id = l.paper_id ORDER BY l.write_id, l.seq")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?)))? {
            let (write, paper, status, still) = row?;
            last.insert((write, paper), (status, still));
        }
        let mut by_write: HashMap<i64, Vec<(String, bool)>> = HashMap::new();
        for ((write, _), line) in last { by_write.entry(write).or_default().push(line) }
        for write in &mut writes {
            let lines = by_write.remove(&write.id).unwrap_or_default();
            write.counts = tally(lines.iter().map(|(status, _)| status.as_str()));
            write.standing = lines.iter().filter(|(_, still)| *still).count();
        }
        writes.retain(|write| write.papers() > 0);
        Ok(writes)
    }

    /// Whether 筛选记录 holds anything: whether the page has a record to offer.
    pub fn has_screening_record(&self) -> Result<bool> {
        Ok(self.db.query_row("SELECT EXISTS(SELECT 1 FROM screening_write_papers)", [], |r| r.get(0))?)
    }

    /// How the library stood around the write `id`: its papers by status before and after it, and what going back to
    /// it would decide. Read from the record and from the papers as they are, so it is known for writes of earlier
    /// builds too. What was decided outside 筛选 since is told by the time kept with the paper; a paper of no line
    /// counts as it is now.
    pub fn screening_moment(&self, id: i64) -> Result<ScreeningMoment> {
        let mut lines: HashMap<String, Vec<Dated>> = HashMap::new();
        let mut cutoff = String::new();
        {
            let mut stmt = self.db.prepare(&format!("SELECT {LINE}, write_id, made_at, undone_at FROM screening_write_papers JOIN screening_writes ON id = write_id ORDER BY write_id, seq"))?;
            // A line that has its paper wait again keeps no time of its own: it is no earlier than the line before it.
            let (mut write, mut at) = (0, String::new());
            for row in stmt.query_map([], |r| Ok((line(r)?, r.get::<_, i64>(7)?, r.get::<_, String>(8)?, r.get::<_, String>(9)?)))? {
                let (decision, of, made_at, undone_at) = row?;
                if of != write { (write, at) = (of, made_at) }
                if decision.reviewed_at > at { at = decision.reviewed_at.clone() }
                if write == id { cutoff = at.clone() }
                lines.entry(decision.before.paper_id.clone()).or_default().push(Dated { at: at.clone(), write, undone_at, decision });
            }
        }
        if cutoff.is_empty() { bail!("筛选记录里没有这一次。") }
        for lines in lines.values_mut() { lines.sort_by(|a, b| (&a.at, a.write).cmp(&(&b.at, b.write))) }
        let mut moment = ScreeningMoment::default();
        let (mut before, mut after) = (vec![], vec![]);
        let mut stmt = self.db.prepare("SELECT id, screening_status, screening_reason, reviewed_at, first_seen_at, coalesce((SELECT deleted_at FROM trashed_papers WHERE paper_id = id), '') FROM papers ORDER BY rowid")?;
        for row in stmt.query_map([], |r| Ok((Before { paper_id: r.get(0)?, screening: r.get(1)?, reason: r.get(2)?, reviewed_at: r.get(3)? }, r.get::<_, String>(4)?, r.get::<_, String>(5)?)))? {
            let (now, seen, trashed) = row?;
            let lines = lines.get(&now.paper_id).map_or(&[][..], Vec::as_slice);
            let own = lines.iter().find(|line| line.write == id);
            // Not here yet, or in the trash already.
            if own.is_none() && (seen > cutoff || (!trashed.is_empty() && trashed <= cutoff)) { continue }
            let (status, reason) = standing_at(lines, &now, id, &cutoff);
            let (status, reason) = (status.to_string(), reason.to_string());
            before.push(own.map_or_else(|| status.clone(), |line| line.decision.before.screening.clone()));
            after.push(status.clone());
            if status != now.screening && trashed.is_empty() {
                // Decided now: the time of then would have every suggestion made since ask about the paper again.
                let reviewed_at = if status == "pending" { String::new() } else { now_iso() };
                moment.changes.push(Decision { before: now, status, reason, reviewed_at });
            }
        }
        moment.before = tally(before.iter().map(String::as_str));
        moment.after = tally(after.iter().map(String::as_str));
        Ok(moment)
    }

    /// Go back to how the library stood after the write `id`: what `screening_moment` says has changed since is
    /// decided as it was then, as a write of its own under that write's goal, which can be taken back like any other.
    /// `goal` is the library's goal until now, kept with it. That write, and how many papers it changed; none when
    /// nothing is different now.
    pub fn return_to_screening(&mut self, id: i64, goal: &str) -> Result<Option<(i64, usize)>> {
        let changes = self.screening_moment(id)?.changes;
        if changes.is_empty() { return Ok(None) }
        let criteria: String = self.db.query_row("SELECT criteria FROM screening_writes WHERE id = ?1", [id], |r| r.get(0))?;
        let write = self.record_screenings(None, "restore", &criteria, &changes)?;
        self.db.execute("UPDATE screening_writes SET back_to = ?2, was_criteria = ?3 WHERE id = ?1", params![write, id, goal.trim()])?;
        Ok(Some((write, changes.len())))
    }

    /// Take a write back, in one transaction: each of its papers still as
    /// the write left it gets what it was before the write; one decided
    /// otherwise since keeps that decision. The write is marked as taken back.
    /// How many papers went back, and how many stayed as they are.
    pub fn undo_screening_write(&mut self, id: i64) -> Result<(usize, usize)> {
        let tx = self.db.transaction()?;
        match tx.query_row("SELECT undone_at FROM screening_writes WHERE id = ?1", [id], |r| r.get::<_, String>(0)).optional()? {
            None => bail!("筛选记录里没有这一次。"),
            Some(at) if !at.is_empty() => bail!("这一次已经撤销过了。"),
            Some(_) => {}
        }
        // Each paper once: what it was before its first decision here, and what its last one made it.
        let mut papers: Vec<(Before, Decision)> = vec![];
        {
            let mut stmt = tx.prepare(&format!("SELECT {LINE} FROM screening_write_papers WHERE write_id = ?1 ORDER BY seq"))?;
            for decision in stmt.query_map([id], line)? {
                let decision = decision?;
                match papers.iter_mut().find(|(before, _)| before.paper_id == decision.before.paper_id) {
                    Some((_, last)) => *last = decision,
                    None => papers.push((decision.before.clone(), decision)),
                }
            }
        }
        let mut back = 0;
        for (before, last) in &papers {
            if restore(&tx, before, last)? { back += 1 }
        }
        tx.execute("UPDATE screening_writes SET undone_at = ?2 WHERE id = ?1", params![id, now_iso()])?;
        tx.commit()?;
        Ok((back, papers.len() - back))
    }

    /// The last decision of a write taken back: its line leaves the record,
    /// and its paper gets what it was before, if it is still as the decision
    /// left it. The decision, and whether the paper went back; none when the
    /// write has no decision left or was taken back as a whole.
    pub fn take_back_screening(&mut self, id: i64) -> Result<Option<(Decision, bool)>> {
        let tx = self.db.transaction()?;
        let found = tx.query_row(
            &format!("SELECT seq, {LINE} FROM screening_write_papers WHERE write_id = ?1 AND write_id IN (SELECT id FROM screening_writes WHERE undone_at = '') ORDER BY seq DESC LIMIT 1"),
            [id],
            |r| Ok((r.get::<_, i64>(0)?, Decision { before: Before { paper_id: r.get(1)?, screening: r.get(2)?, reason: r.get(3)?, reviewed_at: r.get(4)? }, status: r.get(5)?, reason: r.get(6)?, reviewed_at: r.get(7)? })),
        ).optional()?;
        let Some((seq, decision)) = found else { return Ok(None) };
        let back = restore(&tx, &decision.before, &decision)?;
        tx.execute("DELETE FROM screening_write_papers WHERE write_id = ?1 AND seq = ?2", params![id, seq])?;
        tx.commit()?;
        Ok(Some((decision, back)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Paper;

    fn store() -> Store {
        let dir = std::env::temp_dir().join(format!("wisp-test-record-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        Store::in_memory(&dir).unwrap()
    }

    /// A paper waiting to be judged, as a search brings one: the person's own would come in included.
    fn add(store: &mut Store, title: &str) -> Paper {
        store.add_paper(Paper { title: title.into(), screening: "pending".into(), ..Default::default() }).unwrap()
    }

    fn decide(store: &Store, id: &str, status: &str, at: &str) -> Decision {
        Decision { before: Before::of(&store.get_paper(id).unwrap()), status: status.into(), reason: format!(" because {status} "), reviewed_at: at.into() }
    }

    fn status(store: &Store, id: &str) -> String {
        store.get_paper(id).unwrap().screening
    }

    #[test]
    fn decisions_are_written_with_their_record() {
        let mut store = store();
        let (a, b) = (add(&mut store, "First"), add(&mut store, "Second"));
        assert!(!store.has_screening_record().unwrap() && store.screening_writes().unwrap().is_empty());
        let lines = [decide(&store, &a.id, "included", "2026-11-12T00:00:00.000Z"), decide(&store, &b.id, "irrelevant", "2026-11-12T00:00:00.000Z")];
        let id = store.record_screenings(None, "confirm", " roots ", &lines).unwrap();
        let first = store.get_paper(&a.id).unwrap();
        assert_eq!((first.screening.as_str(), first.screening_reason.as_str(), first.reviewed_at.as_str(), status(&store, &b.id).as_str()), ("included", "because included", "2026-11-12T00:00:00.000Z", "irrelevant"));
        let writes = store.screening_writes().unwrap();
        assert!(store.has_screening_record().unwrap());
        assert_eq!(writes.len(), 1);
        assert_eq!((writes[0].id, writes[0].kind.as_str(), writes[0].criteria.as_str(), writes[0].counts, writes[0].standing, writes[0].undone()), (id, "confirm", "roots", [0, 1, 0, 1], 2, false));
        // One line that cannot be written leaves the others unwritten, and the record without them.
        assert!(store.record_screenings(None, "queue", "", &[decide(&store, &a.id, "pending", ""), Decision { before: Before { paper_id: "nobody".into(), screening: "pending".into(), reason: String::new(), reviewed_at: String::new() }, ..decide(&store, &b.id, "included", "") }]).is_err());
        assert!(store.record_screenings(None, "queue", "", &[decide(&store, &a.id, "pending", ""), decide(&store, &b.id, "maybe", "")]).is_err());
        assert!(store.record_screenings(None, "elsewhere", "", &[decide(&store, &a.id, "pending", "")]).is_err());
        assert_eq!((status(&store, &a.id).as_str(), store.screening_writes().unwrap().len()), ("included", 1));
    }

    #[test]
    fn a_write_of_titles_is_kept_as_a_face_of_the_queue() {
        let mut store = store();
        let a = add(&mut store, "One");
        let id = store.record_screenings(None, "titles", "", &[decide(&store, &a.id, "included", "t1")]).unwrap();
        assert_eq!(store.screening_writes().unwrap()[0].kind, "titles");
        // What an older build reads: a write of the queue, which its table's CHECK takes.
        let stored: (String, String) = store.db.query_row("SELECT kind, face FROM screening_writes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(stored, ("queue".to_string(), "titles".to_string()));
        assert_eq!(store.undo_screening_write(id).unwrap(), (1, 0));
        assert_eq!(status(&store, &a.id), "pending");
    }

    #[test]
    fn a_write_taken_back_leaves_what_was_decided_since() {
        let mut store = store();
        let (a, b, c) = (add(&mut store, "One"), add(&mut store, "Two"), add(&mut store, "Three"));
        let lines = [decide(&store, &a.id, "included", "t1"), decide(&store, &b.id, "included", "t1"), decide(&store, &c.id, "irrelevant", "t1")];
        let confirmed = store.record_screenings(None, "confirm", "", &lines).unwrap();
        // Later, one of them is decided otherwise in the queue.
        let queue = store.record_screenings(None, "queue", "", &[decide(&store, &b.id, "uncertain", "t2")]).unwrap();
        let writes = store.screening_writes().unwrap();
        assert_eq!(writes.iter().map(|w| (w.id, w.papers(), w.standing)).collect::<Vec<_>>(), [(queue, 1, 1), (confirmed, 3, 2)]);
        assert_eq!(store.undo_screening_write(confirmed).unwrap(), (2, 1));
        assert_eq!((status(&store, &a.id), status(&store, &b.id), status(&store, &c.id)), ("pending".to_string(), "uncertain".to_string(), "pending".to_string()));
        assert!(store.get_paper(&a.id).unwrap().reviewed_at.is_empty());
        // Once only; the write stays listed, as taken back.
        assert!(store.undo_screening_write(confirmed).is_err() && store.undo_screening_write(999).is_err());
        let writes = store.screening_writes().unwrap();
        assert!(writes[1].undone() && writes[1].standing == 0 && !writes[0].undone());
        // Taking the later one back gives the paper what the confirmation made it.
        assert_eq!(store.undo_screening_write(queue).unwrap(), (1, 0));
        assert_eq!(status(&store, &b.id), "included");
    }

    #[test]
    fn a_round_goes_into_one_write_and_its_decisions_come_back_one_by_one() {
        let mut store = store();
        let (a, b) = (add(&mut store, "One"), add(&mut store, "Two"));
        let round = store.record_screenings(None, "round", "", &[decide(&store, &a.id, "included", "t1")]).unwrap();
        assert_eq!(store.record_screenings(Some(round), "round", "", &[decide(&store, &b.id, "included", "t2")]).unwrap(), round);
        // The same paper decided again in the round: a line more, still one paper.
        assert_eq!(store.record_screenings(Some(round), "round", "", &[decide(&store, &a.id, "irrelevant", "t3")]).unwrap(), round);
        let writes = store.screening_writes().unwrap();
        assert_eq!((writes.len(), writes[0].counts, writes[0].standing), (1, [0, 1, 0, 1], 2));
        // The last decision first, the paper back to what it was before it.
        let (decision, back) = store.take_back_screening(round).unwrap().unwrap();
        assert!(back && decision.paper_id() == a.id && decision.status == "irrelevant");
        assert_eq!(status(&store, &a.id), "included");
        // A paper decided otherwise since keeps that decision; its line still goes.
        store.record_screenings(None, "queue", "", &[decide(&store, &b.id, "uncertain", "t4")]).unwrap();
        let (decision, back) = store.take_back_screening(round).unwrap().unwrap();
        assert!(!back && decision.paper_id() == b.id && status(&store, &b.id) == "uncertain");
        // The whole round taken back: the first paper waits again, as before the round.
        assert_eq!(store.undo_screening_write(round).unwrap(), (1, 0));
        assert_eq!(status(&store, &a.id), "pending");
        assert!(store.take_back_screening(round).unwrap().is_none());
        // Onto a write taken back, decisions begin a new one.
        let again = store.record_screenings(Some(round), "round", "", &[decide(&store, &a.id, "included", "t5")]).unwrap();
        assert_ne!(again, round);
        // A write emptied one decision at a time is no longer listed.
        store.take_back_screening(again).unwrap();
        assert!(store.screening_writes().unwrap().iter().all(|w| w.id != again));
    }

    #[test]
    fn a_deleted_paper_leaves_the_record() {
        let mut store = store();
        let (a, b) = (add(&mut store, "One"), add(&mut store, "Two"));
        store.record_screenings(None, "confirm", "", &[decide(&store, &a.id, "irrelevant", "t1")]).unwrap();
        let kept = store.record_screenings(None, "confirm", "", &[decide(&store, &b.id, "irrelevant", "t1")]).unwrap();
        store.trash_paper(&a.id).unwrap();
        store.empty_trash().unwrap();
        assert_eq!(store.screening_writes().unwrap().iter().map(|w| w.id).collect::<Vec<_>>(), [kept]);
    }

    /// Papers here since the start, and a clock that goes on: times as the app writes them, years after the papers came.
    fn at(n: usize) -> String {
        format!("2100-01-01T00:00:{n:02}.000Z")
    }

    fn made(store: &Store, write: i64, n: usize) {
        store.db.execute("UPDATE screening_writes SET made_at = ?2 WHERE id = ?1", params![write, at(n)]).unwrap();
    }

    #[test]
    fn a_moment_says_how_the_library_stood_and_going_back_is_a_write() {
        let mut store = store();
        let papers: Vec<String> = (0..4).map(|n| add(&mut store, &format!("Paper {n}")).id).collect();
        let lines: Vec<_> = papers[..3].iter().map(|id| decide(&store, id, "included", &at(1))).collect();
        let first = store.record_screenings(None, "confirm", "roots", &lines).unwrap();
        made(&store, first, 1);
        let second = store.record_screenings(None, "queue", "leaves", &[decide(&store, &papers[0], "irrelevant", &at(2)), decide(&store, &papers[3], "uncertain", &at(3))]).unwrap();
        made(&store, second, 2);
        let next = store.record_screenings(None, "next", "leaves", &[decide(&store, &papers[3], "pending", "")]).unwrap();
        made(&store, next, 4);
        // One more paper, seen after all of them: in no count, and left alone.
        let late = add(&mut store, "Late");
        store.db.execute("UPDATE papers SET first_seen_at = ?2, screening_status = 'included' WHERE id = ?1", params![late.id, at(9)]).unwrap();
        let moment = |store: &Store, id| store.screening_moment(id).map(|m| (m.before, m.after, m.changes.len())).unwrap();
        assert_eq!(moment(&store, first), ([4, 0, 0, 0], [1, 3, 0, 0], 1));
        assert_eq!(moment(&store, second), ([1, 3, 0, 0], [0, 2, 1, 1], 1));
        assert_eq!(moment(&store, next), ([0, 2, 1, 1], [1, 2, 0, 1], 0));
        assert!(store.screening_moment(999).is_err() && store.return_to_screening(next, "").unwrap().is_none());

        let (restored, changed) = store.return_to_screening(first, " leaves ").unwrap().unwrap();
        let paper = store.get_paper(&papers[0]).unwrap();
        assert_eq!((changed, paper.screening.as_str(), paper.screening_reason.as_str(), status(&store, &late.id).as_str()), (1, "included", "because included", "included"));
        let writes = store.screening_writes().unwrap();
        assert_eq!((writes[0].id, writes[0].kind.as_str(), writes[0].criteria.as_str(), writes[0].standing), (restored, "restore", "roots", 1));
        assert_eq!((writes[0].back_to.as_str(), writes[0].was_criteria.as_str(), writes[1].back_to.as_str()), (at(1).as_str(), "leaves", ""));
        // Taken back like any other, and the moments before it are told as before.
        assert_eq!(store.undo_screening_write(restored).unwrap(), (1, 0));
        assert_eq!(status(&store, &papers[0]), "irrelevant");
        assert_eq!(moment(&store, second), ([1, 3, 0, 0], [0, 2, 1, 1], 1));
    }

    #[test]
    fn a_moment_sees_past_a_write_taken_back_and_decisions_made_elsewhere() {
        let mut store = store();
        let (a, b) = (add(&mut store, "One"), add(&mut store, "Two"));
        let first = store.record_screenings(None, "confirm", "", &[decide(&store, &a.id, "included", &at(1))]).unwrap();
        made(&store, first, 1);
        store.undo_screening_write(first).unwrap();
        let undone = |store: &Store, n| store.db.execute("UPDATE screening_writes SET undone_at = ?2 WHERE id = ?1", params![first, at(n)]).unwrap();
        undone(&store, 2);
        // Taken back since, it can still be gone back to; what came after it was decided without it.
        let moment = store.screening_moment(first).unwrap();
        assert_eq!((moment.after, moment.changes.len()), ([1, 1, 0, 0], 1));
        let second = store.record_screenings(None, "confirm", "", &[decide(&store, &b.id, "included", &at(3))]).unwrap();
        made(&store, second, 3);
        assert_eq!(store.screening_moment(second).unwrap().after, [1, 1, 0, 0]);
        // Taken back only after the second, it stood then.
        undone(&store, 5);
        assert_eq!(store.screening_moment(second).unwrap().after, [0, 2, 0, 0]);
        // Decided on the paper's own page after both: the record says what it was.
        store.db.execute("UPDATE papers SET screening_status = 'irrelevant', reviewed_at = ?2 WHERE id = ?1", params![b.id, at(6)]).unwrap();
        assert_eq!(store.screening_moment(second).unwrap().after, [0, 2, 0, 0]);
        // In the trash since, it counts among the papers of then, but nothing is decided about it.
        store.trash_paper(&b.id).unwrap();
        store.db.execute("UPDATE trashed_papers SET deleted_at = ?1", [at(7)]).unwrap();
        let moment = store.screening_moment(second).unwrap();
        assert_eq!((moment.after, moment.changes.iter().map(|d| d.paper_id()).collect::<Vec<_>>()), ([0, 2, 0, 0], vec![a.id.as_str()]));
    }

    #[test]
    fn a_goal_changed_midway_begins_another_write() {
        let mut store = store();
        let (a, b) = (add(&mut store, "One"), add(&mut store, "Two"));
        let first = store.record_screenings(None, "queue", "roots", &[decide(&store, &a.id, "included", "t1")]).unwrap();
        let second = store.record_screenings(Some(first), "queue", "leaves", &[decide(&store, &b.id, "included", "t2")]).unwrap();
        assert_ne!(first, second);
        assert_eq!(store.screening_writes().unwrap().iter().map(|w| w.criteria.clone()).collect::<Vec<_>>(), ["leaves", "roots"]);
    }

    #[test]
    fn going_back_and_screening_on_leaves_the_later_writes_to_go_back_to() {
        let mut store = store();
        let papers: Vec<String> = (0..6).map(|n| add(&mut store, &format!("Paper {n}")).id).collect();
        let standing = |store: &Store| papers.iter().map(|id| status(store, id)).collect::<Vec<_>>();
        let step = |store: &mut Store, paper: usize, as_status: &str| {
            let decision = decide(store, &papers[paper], as_status, &now_iso());
            let write = store.record_screenings(None, "confirm", "", &[decision]).unwrap();
            // The next write is a moment later, as it is when a person makes it.
            std::thread::sleep(std::time::Duration::from_millis(3));
            (write, standing(store))
        };
        // 1 to 5, the fifth changing what the first said.
        let mut states: Vec<_> = (0..4).map(|n| step(&mut store, n, "included")).collect();
        states.push(step(&mut store, 0, "irrelevant"));
        // Back to 3, and on from there: 6.
        store.return_to_screening(states[2].0, "").unwrap().unwrap();
        assert_eq!(standing(&store), states[2].1);
        std::thread::sleep(std::time::Duration::from_millis(3));
        states.push(step(&mut store, 5, "uncertain"));
        // Every one of them can still be gone to, in any order.
        for n in [4, 5, 0, 3, 5, 2, 1, 4] {
            store.return_to_screening(states[n].0, "").unwrap();
            assert_eq!(standing(&store), states[n].1, "write {}", n + 1);
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }
}
