//! 简报: what came to a library over a day, a week, a month, a quarter or a year, set beside what it already held.
//!
//! The saved searches bring papers in (`tools::sync_searches`); this says what they come to. Not what happened in a
//! field, which anyone could write, but what the new papers have to do with this library: one bears out what the
//! person has (印证, `agree`), one is at odds with it (松动, `shake`), some go where the library holds nothing yet
//! (新路, `fresh`), and one is the paper to read first (`first`).
//!
//! The parts, their order and every number are the program's; a model fills in words and nothing else, and what it
//! writes is held against the papers before it is kept (`read::reply`): a paper it names has to be one it was given,
//! a quotation has to stand in that paper, a figure has to be found in the papers named beside it. What does not hold
//! is left out, never mended, so a part may say that there was nothing.
//!
//! A level is made out of the one under it (`material`): a week out of its days, a month out of its weeks, a quarter
//! out of its months, a year out of its quarters. Where the level under was off or left a gap, the one under that
//! fills it, and at the bottom the papers themselves. The papers named by a lower issue are named by their id and are
//! read again from the library, so what a higher issue quotes is held against the paper and not against what was said of it.
//!
//! An issue is due the first time the library is looked at in a new day, week, … (`due`), and covers what came since the
//! last one: missed issues are one issue. One with nothing to say is kept `quiet`: it is not listed, and says how far was looked.
//! Nothing here asks a model or the network: `make` is given both.

mod material;
mod page;
mod read;

use crate::libraries::LibraryInfo;
use crate::store::Store;
use crate::time;
use crate::xposts;
use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Local, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};

pub use material::{Material, gather};
#[cfg(test)]
use material::cover;
pub use page::{Piece, curve, pieces};
pub use read::{prompt, reply};

/// The table, made with the library's own (`store::SCHEMA`): an older build does not know it and reads the rest as before.
pub(crate) const SCHEMA: &str = r#"
-- 简报: one issue (`bulletin::Bulletin` as JSON), quiet ones too.
CREATE TABLE IF NOT EXISTS bulletins (
    id TEXT PRIMARY KEY NOT NULL,
    level TEXT NOT NULL,
    -- The moments it covers, from the first up to but not including the second.
    covers_from TEXT NOT NULL,
    covers_to TEXT NOT NULL,
    body TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_bulletins_level ON bulletins(level, covers_to);
"#;

const DAY_MS: i64 = 86_400_000;

/// How long an issue looks back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Daily,
    #[default]
    Weekly,
    Monthly,
    Quarterly,
    Yearly,
}

impl Level {
    /// Shortest first: the order they are made in, so that a longer one finds the shorter ones of the same morning.
    pub const ALL: [Level; 5] = [Level::Daily, Level::Weekly, Level::Monthly, Level::Quarterly, Level::Yearly];

    pub fn key(self) -> &'static str {
        match self {
            Level::Daily => "daily",
            Level::Weekly => "weekly",
            Level::Monthly => "monthly",
            Level::Quarterly => "quarterly",
            Level::Yearly => "yearly",
        }
    }

    pub fn from_key(key: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|level| level.key() == key)
    }

    /// A key of `locales/en.json`.
    pub fn label(self) -> &'static str {
        match self {
            Level::Daily => "日报",
            Level::Weekly => "周报",
            Level::Monthly => "月报",
            Level::Quarterly => "季报",
            Level::Yearly => "年报",
        }
    }

    /// The level it is made out of.
    pub fn under(self) -> Option<Level> {
        match self {
            Level::Daily => None,
            Level::Weekly => Some(Level::Daily),
            Level::Monthly => Some(Level::Weekly),
            Level::Quarterly => Some(Level::Monthly),
            Level::Yearly => Some(Level::Quarterly),
        }
    }

    /// How far back the first issue looks, in days.
    pub fn days(self) -> i64 {
        match self {
            Level::Daily => 1,
            Level::Weekly => 7,
            Level::Monthly => 30,
            Level::Quarterly => 91,
            Level::Yearly => 365,
        }
    }

    /// A quarter and a year look at what the person kept and read, and where that went; the shorter ones at what is new.
    pub fn long(self) -> bool {
        matches!(self, Level::Quarterly | Level::Yearly)
    }

    /// Whether an issue says where things are going (走向).
    pub fn has_trends(self) -> bool {
        self >= Level::Monthly
    }

    /// Whether what the papers have to do with the library is shown. A day's issue works it out for the week's and
    /// shows only what came and what to read first.
    pub fn shows_points(self) -> bool {
        self != Level::Daily
    }

    /// The day, week, … of this machine's calendar a moment falls in: two moments with the same one share an issue.
    fn unit(self, at: &DateTime<Local>) -> (i32, u32) {
        match self {
            Level::Daily => (at.year(), at.ordinal()),
            Level::Weekly => (at.iso_week().year(), at.iso_week().week()),
            Level::Monthly => (at.year(), at.month()),
            Level::Quarterly => (at.year(), at.month0() / 3),
            Level::Yearly => (at.year(), 0),
        }
    }
}

/// A paper as an issue names it: what is needed to show it once it has left the library.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub authors: String,
    pub year: Option<i32>,
    pub journal: String,
    pub doi: String,
    /// How far the person had read it (`model::READINGS`), of a paper the library held.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reading: String,
    /// A manuscript of the library cites it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cited: bool,
    /// What of it was read for the issue: `full` (the abstract and the discussion of its full text), `abstract`, or empty for its title alone.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub basis: String,
    /// Who mentioned it on X, by handle.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<String>,
}

/// One thing said of the new papers. In its words `[3]` is the third of `Bulletin::papers`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Point {
    pub text: String,
    /// The papers it is about, as places in `Bulletin::papers` counted from 1.
    pub papers: Vec<usize>,
    /// What the library held that it is set beside: places in `Bulletin::held` counted from 1.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<usize>,
    /// Word for word out of the first of `papers`; empty when there is none that stands in it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quote: String,
    /// Word for word out of the first of `held`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub held_quote: String,
}

/// One line of where things are going.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trend {
    pub head: String,
    pub text: String,
}

/// The paper to read first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct First {
    /// Its place in `Bulletin::papers`, counted from 1.
    pub paper: usize,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bulletin {
    pub id: String,
    pub level: Level,
    pub from: String,
    pub to: String,
    /// Which one of its level it is, counted from 1.
    pub number: usize,
    /// The language it is written in: `zh` or `en`.
    pub language: String,
    pub model: String,
    pub title: String,
    pub summary: String,
    pub trends: Vec<Trend>,
    pub agree: Vec<Point>,
    pub shake: Vec<Point>,
    pub fresh: Vec<Point>,
    pub first: Option<First>,
    /// The papers it names, in the order they are first named; those not named follow.
    pub papers: Vec<Entry>,
    pub held: Vec<Entry>,
    /// How many papers came, those not listed too.
    pub came: usize,
    /// How many the searches brought beside them that were published in earlier years, which are no news.
    #[serde(skip_serializing_if = "is_none")]
    pub older: usize,
    /// Of how many the abstract was read for this issue.
    pub read: usize,
    /// How many came in each span as long as this one, the oldest first and this one last; empty while there are too few to draw.
    pub counts: Vec<usize>,
    pub searches: Vec<String>,
    /// The issues it was made out of: how many of each level.
    pub made_from: Vec<(Level, usize)>,
    /// What was said on X that is about no paper.
    pub talk: Vec<xposts::Post>,
    /// How many posts X was asked for, which is what it bills.
    pub posts: usize,
    /// Why X had nothing to say, when it was asked and failed.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub x_error: String,
    pub seen: bool,
    pub quiet: bool,
}

impl Bulletin {
    /// The papers its words name, by place: those listed before 「还有 N 篇」.
    pub fn named(&self) -> usize {
        self.points().flat_map(|(_, point)| point.papers.iter().copied()).chain(self.first.iter().map(|first| first.paper)).chain(self.trends.iter().flat_map(|trend| page::numbers(&trend.text))).chain(page::numbers(&self.summary)).max().unwrap_or(0).min(self.papers.len())
    }

    /// Everything it says of the papers, each with the name of its part (a key of `locales/en.json`).
    pub fn points(&self) -> impl Iterator<Item = (&'static str, &Point)> {
        self.agree.iter().map(|p| ("印证", p)).chain(self.shake.iter().map(|p| ("松动", p))).chain(self.fresh.iter().map(|p| ("新路", p)))
    }

    /// What a paper is named for, the first of the parts that name it.
    pub fn part_of(&self, place: usize) -> Option<&'static str> {
        self.points().find(|(_, point)| point.papers.contains(&place)).map(|(name, _)| name)
    }

    /// `12.21 – 12.27`, or one day: the last day is the one before the moment it was made when that was the first look of a new unit.
    pub fn span(&self) -> String {
        let (Some(from), Some(to)) = (local(&self.from), local(&self.to)) else { return String::new() };
        let last = if self.level == Level::Daily { to } else { to - chrono::Duration::days(1) };
        let first = if last < from { last } else { from };
        if self.level == Level::Daily { return to.format("%Y.%m.%d").to_string() }
        if first.date_naive() == last.date_naive() { return first.format("%Y.%m.%d").to_string() }
        if first.year() == last.year() { format!("{} – {}", first.format("%Y.%m.%d"), last.format("%m.%d")) } else { format!("{} – {}", first.format("%Y.%m.%d"), last.format("%Y.%m.%d")) }
    }
}

fn is_none(n: &usize) -> bool {
    *n == 0
}

fn local(at: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(at).ok().map(|at| at.with_timezone(&Local))
}

fn iso(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Whether an issue of the level is due at `now`, the last one (a quiet one too) having covered up to `last`: none was
/// made in this day, week, … of the calendar yet.
pub fn due(level: Level, last: Option<&str>, now: &str) -> bool {
    match (last.and_then(local), local(now)) {
        (None, Some(_)) => true,
        // A clock set back is no new day.
        (Some(last), Some(now)) => last < now && level.unit(&last) != level.unit(&now),
        _ => false,
    }
}

/// How long an issue waits, from the first look of a new day on, for a search whose last run failed: it is tried again
/// within the hour, and an issue made without it would say that nothing came.
const WAIT_MS: i64 = 6 * 3_600_000;

/// The levels a library has an issue due of, shortest first. Nothing is due while one of its searches waits to be tried again.
pub fn due_levels(store: &Store, info: &LibraryInfo, now: &str) -> Result<Vec<Level>> {
    let mut levels = vec![];
    for level in Level::ALL.into_iter().filter(|level| info.bulletins.contains(level)) {
        if due(level, store.last_bulletin(level)?.as_deref(), now) { levels.push(level) }
    }
    if levels.is_empty() { return Ok(levels) }
    let failing = store.list_searches()?.iter().any(|s| s.enabled && s.last_run.as_ref().is_some_and(|run| !run.error.is_empty() && time::millis(now) - time::millis(&run.started_at) < 2 * 3_600_000));
    let midnight = local(now).and_then(|now| now.date_naive().and_hms_opt(0, 0, 0)).and_then(|at| at.and_local_timezone(Local).earliest()).map_or(0, |at| at.timestamp_millis());
    if failing && time::millis(now) - midnight < WAIT_MS { levels.clear() }
    Ok(levels)
}

/// Whoever is asked: a model (its instructions, then what it is given) and, when it is set up, X.
pub struct Ask<'a> {
    pub model: &'a dyn Fn(&str, &str) -> Result<String, String>,
    /// The model's name, for the record.
    pub name: &'a str,
    pub x: Option<AskX<'a>>,
    pub fetch: crate::sources::Fetch<'a>,
}

pub struct AskX<'a> {
    /// xAI's key (`xposts::key`).
    pub key: String,
    /// Sends a request and hands back the JSON document that answers it.
    pub post: &'a dyn Fn(&crate::ai::HttpRequest) -> Result<serde_json::Value, String>,
}

/// Make the issue of a level that covers what came up to `now`, and keep it. A quiet one is kept and handed back too.
pub fn make(store: &mut Store, info: &LibraryInfo, level: Level, language: &str, now: &str, ask: &Ask) -> Result<Bulletin> {
    let from = store.last_bulletin(level)?.unwrap_or_else(|| iso(time::millis(now) - level.days() * DAY_MS));
    // X first: the papers it names come in as a search's do, and are among what came.
    let heard = xposts::hear(store, info, level, language, &from, now, ask)?;
    // The papers X brought are kept a moment after `now`, maybe in this very millisecond.
    let to = if heard.brought > 0 { iso(time::now_millis() + 1).max(now.to_string()) } else { now.to_string() };
    let material = gather(store, info, level, language, &from, &to, heard)?;
    let mut issue = match material.is_empty() {
        true => material.issue(),
        false => {
            let (system, words) = prompt(&material);
            let answer = (ask.model)(&system, &words).map_err(anyhow::Error::msg)?;
            // A reply that is not in the form asked for is asked for once more: a day's issue is not lost to a stray comma.
            match reply(&answer, &material) {
                Ok(issue) => issue,
                Err(_) => reply(&(ask.model)(&system, &words).map_err(anyhow::Error::msg)?, &material).map_err(anyhow::Error::msg)?,
            }
        }
    };
    issue.model = ask.name.into();
    issue.number = store.bulletins(Some(level))?.iter().map(|b| b.number).max().unwrap_or(0) + usize::from(!issue.quiet);
    store.save_bulletin(&issue)?;
    Ok(issue)
}

impl Store {
    pub fn save_bulletin(&mut self, issue: &Bulletin) -> Result<()> {
        self.db.execute("INSERT INTO bulletins(id, level, covers_from, covers_to, body) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(id) DO UPDATE SET body = excluded.body", params![issue.id, issue.level.key(), issue.from, issue.to, serde_json::to_string(issue)?])?;
        Ok(())
    }

    /// The issues there is something in, newest first; of one level or of all.
    pub fn bulletins(&self, level: Option<Level>) -> Result<Vec<Bulletin>> {
        Ok(self.every_bulletin(level)?.into_iter().filter(|issue| !issue.quiet).collect())
    }

    /// The quiet ones too.
    pub(crate) fn every_bulletin(&self, level: Option<Level>) -> Result<Vec<Bulletin>> {
        let mut rows = self.db.prepare("SELECT body FROM bulletins WHERE ?1 = '' OR level = ?1 ORDER BY covers_to DESC, rowid DESC")?;
        let bodies: Vec<String> = rows.query_map([level.map_or("", Level::key)], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        bodies.iter().map(|body| serde_json::from_str(body).context("一期简报的记录读不出来")).collect()
    }

    /// Up to when the last issue of a level looked, quiet or not.
    pub fn last_bulletin(&self, level: Level) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT max(covers_to) FROM bulletins WHERE level = ?1", [level.key()], |r| r.get(0))?)
    }

    pub fn see_bulletin(&mut self, id: &str) -> Result<()> {
        let Some(mut issue) = self.every_bulletin(None)?.into_iter().find(|issue| issue.id == id && !issue.seen) else { return Ok(()) };
        issue.seen = true;
        self.save_bulletin(&issue)
    }

    /// Take an issue away. How far it looked goes with it, so the next one covers its days again.
    pub fn remove_bulletin(&mut self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM bulletins WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The papers the searches (and X) brought in from one moment up to another, newest first, as they are now: not
    /// those since put in the trash or judged off the topic.
    pub(crate) fn brought(&self, from: &str, to: &str) -> Result<Vec<String>> {
        self.brought_since(from, to, 0)
    }

    /// Of those the ones that are news: out in the year of `to` or the one before, or of a year not known. A search's first
    /// run, and one whose words were changed, bring what was published over decades, which is no news of a week. What
    /// somebody spoke of on X counts whatever its year.
    pub(crate) fn arrivals(&self, from: &str, to: &str) -> Result<Vec<String>> {
        self.brought_since(from, to, local(to).map_or(0, |at| at.year() - 1))
    }

    fn brought_since(&self, from: &str, to: &str, year: i32) -> Result<Vec<String>> {
        let mut rows = self.db.prepare(
            "SELECT DISTINCT p.id FROM batch_papers bp JOIN import_batches b ON b.id = bp.batch_id JOIN papers p ON p.id = bp.paper_id
             WHERE b.search_id != '' AND b.undone_at = '' AND b.started_at >= ?1 AND b.started_at < ?2 AND p.screening_status != 'irrelevant'
               AND (p.year IS NULL OR p.year >= ?3 OR b.search_id = 'x')
               AND p.id NOT IN (SELECT paper_id FROM trashed_papers) ORDER BY b.started_at DESC, p.id",
        )?;
        Ok(rows.query_map(params![from, to, year], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// When a search first ran here.
    pub(crate) fn first_arrival(&self) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT min(started_at) FROM import_batches WHERE search_id != '' AND added > 0", [], |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests;
