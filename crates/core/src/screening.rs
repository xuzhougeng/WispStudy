//! The person's side of 筛选: the keys that decide a paper, a round of
//! papers looked at one by one, and the suggestions confirmed together.
//! Nothing here asks a model or writes a library: the window
//! (`src/screen.rs`, `screen_single.rs`, `screen_confirm.rs`) draws these and
//! writes what the person decided.

use crate::journals;
use crate::model::{Paper, SCREENINGS};
use crate::store::{ScreeningRound, Suggestion};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The three decisions in the order their buttons stand: the status, its letter, its digit.
pub const DECISIONS: [(&str, &str, &str); 3] = [("included", "y", "1"), ("uncertain", "u", "2"), ("irrelevant", "n", "3")];

/// The status a key stands for: a letter or digit of `DECISIONS`, and `p` or `0` for taking a decision back.
pub fn status_of(key: &str) -> Option<&'static str> {
    if matches!(key, "p" | "0") { return Some("pending") }
    DECISIONS.iter().find(|(_, letter, digit)| *letter == key || *digit == key).map(|(status, _, _)| *status)
}

/// The letter on a decision's button, as it is shown.
pub fn key_of(status: &str) -> &'static str {
    match status {
        "included" => "Y",
        "uncertain" => "U",
        "irrelevant" => "N",
        _ => "P",
    }
}

/// The reason kept with a decision: the assistant's when the person agrees
/// with it, the person's own when the decision stays what it was, and none
/// when the person decides otherwise (that reason is theirs to give).
pub fn reason_for(paper: &Paper, suggestion: Option<&Suggestion>, status: &str) -> String {
    if let Some(s) = suggestion.filter(|s| s.verdict == status) { return s.reason.clone() }
    if paper.screening == status { return paper.screening_reason.clone() }
    String::new()
}

/// How many papers have each status, in the order of `SCREENINGS` (待判断 first).
pub fn tally<'a>(statuses: impl Iterator<Item = &'a str>) -> [usize; 4] {
    let mut counts = [0; 4];
    for status in statuses {
        if let Some(at) = SCREENINGS.iter().position(|(key, _)| *key == status) { counts[at] += 1 }
    }
    counts
}

/// The orders 筛选's queue can be in (`LibraryInfo::screen_order`): the key kept and its label. The first is the
/// queue as it is made, the suggested papers first; then by the year of publication, which is all a library keeps
/// of a paper's date, and by the impact factor of the paper's journal (`journals`), the highest first: with some
/// hundreds waiting, where to begin (#866).
pub const ORDERS: [(&str, &str); 4] = [("", "按助手的建议"), ("year-desc", "发表年份 ↓"), ("year-asc", "发表年份 ↑"), ("impact-desc", "影响因子 ↓")];

/// The queue in the order asked for. By year or by impact factor, the papers that are alike in it stay as the queue
/// had them (the suggested ones first), and a paper without a year, or of a journal the table does not know, comes
/// last: it is not the newest, nor the oldest, nor the least. A key no build knows leaves the queue as it is.
fn in_order<'a, T>(mut queue: Vec<T>, order: &str, paper: impl Fn(&T) -> &'a Paper) -> Vec<T> {
    let year = |p: &T| paper(p).year;
    match order {
        "year-desc" => queue.sort_by_key(|p| (year(p).is_none(), std::cmp::Reverse(year(p)))),
        "year-asc" => queue.sort_by_key(|p| (year(p).is_none(), year(p))),
        // The journal is looked up once for each paper, not with every comparison; in thousandths, since an `f64` has no order of its own.
        "impact-desc" => queue.sort_by_cached_key(|p| {
            let impact = journals::find(&paper(p).journal).and_then(|j| j.impact).map(|impact| (impact * 1000.).round() as i64);
            (impact.is_none(), std::cmp::Reverse(impact))
        }),
        _ => {}
    }
    queue
}

/// Which part of 筛选's queue a paper belongs to: its suggested verdict, `differs` for a decided paper the assistant
/// now sees otherwise, `stale` for a suggestion made against an earlier goal, or `none`.
pub fn group<'a>(paper: &Paper, suggestion: Option<&'a Suggestion>, goal: &str) -> &'a str {
    let Some(s) = suggestion else { return "none" };
    if !s.made_for(goal) { return "stale" }
    if paper.screening != "pending" { return "differs" }
    s.verdict.as_str()
}

/// Whether a decided paper is back for another look: asked again against the goal as it is now, the assistant
/// suggested otherwise, and the person has not looked at it since.
pub fn rechecking(paper: &Paper, suggestion: Option<&Suggestion>, goal: &str) -> bool {
    paper.screening != "pending" && suggestion.is_some_and(|s| s.made_for(goal) && s.verdict != paper.screening && s.created_at > paper.reviewed_at)
}

/// The papers waiting for a decision, and the decided ones back for another look: the suggested ones first, by
/// verdict and then by how sure the assistant was, then those it disagreed with the person on, those suggested for an
/// earlier goal, and the ones without a suggestion. That is the queue as it is made; the person may have it by year
/// or by the journal's impact factor instead (`order`, `LibraryInfo::screen_order`). Every face of 筛选 follows it, and so does a phone's
/// (`tools::screening_queue`). `papers` is what 筛选 decides on: the library's and those waiting in the inbox.
pub fn queue<'a>(papers: impl Iterator<Item = &'a Paper>, suggestions: &HashMap<String, Suggestion>, goal: &str, order: &str) -> Vec<&'a Paper> {
    let papers: Vec<&Paper> = papers.collect();
    places(&papers, suggestions, goal, order).into_iter().map(|at| papers[at]).collect()
}

/// `queue` as places in `papers`, which a window keeps from one frame to the next (`Standing`). What a paper ranks by is
/// looked up once for each, not with every comparison: a queue can hold thousands.
fn places(papers: &[&Paper], suggestions: &HashMap<String, Suggestion>, goal: &str, order: &str) -> Vec<usize> {
    let rank = |p: &Paper| {
        let suggestion = suggestions.get(&p.id);
        let sure = -suggestion.and_then(|s| s.confidence).unwrap_or(0.);
        match group(p, suggestion, goal) {
            "differs" => (20, sure),
            "stale" => (50, 0.),
            "none" => (99, 0.),
            verdict => (SCREENINGS.iter().position(|(key, _)| *key == verdict).unwrap_or(9), sure),
        }
    };
    let mut queue: Vec<((usize, f64), usize)> = papers.iter().enumerate().filter(|(_, p)| p.screening == "pending" || rechecking(p, suggestions.get(&p.id), goal)).map(|(at, p)| (rank(p), at)).collect();
    // Stable: within a group the library's own order holds.
    queue.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    in_order(queue.into_iter().map(|(_, at)| at).collect(), order, |at| papers[*at])
}

/// 筛选's queue and what its page counts, worked out together in one pass: the window keeps it until the papers, the
/// suggestions, the goal or the order change (`Library::standing`), and a frame only reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Standing {
    /// The queue (`queue`), as places in the papers it was made of.
    pub queue: Vec<usize>,
    /// How many of the queue are in each part of it (`group`), the empty parts left out: a suggested verdict each, in
    /// the order of `SCREENINGS`, then `differs`, `stale` and `none`.
    pub parts: Vec<(&'static str, usize)>,
    /// The papers waiting for a decision, and those of them with a suggestion for the goal as it is now.
    pub pending: usize,
    pub suggested: usize,
    /// The decided papers without a suggestion for the goal as it is now, and the included ones among them.
    pub unchecked: usize,
    pub narrowing: usize,
    /// The included papers, whatever was said of them.
    pub included: usize,
    /// The suggestions of the queue that can be confirmed, by verdict in the order of `SCREENINGS`.
    pub confirmable: [usize; 4],
}

impl Standing {
    pub fn of(papers: &[&Paper], suggestions: &HashMap<String, Suggestion>, goal: &str, order: &str) -> Standing {
        let mut standing = Standing { queue: places(papers, suggestions, goal, order), included: papers.iter().filter(|p| p.screening == "included").count(), ..Default::default() };
        for paper in papers.iter().filter(|p| p.screening != "pending" && !suggestions.get(&p.id).is_some_and(|s| s.made_for(goal))) {
            standing.unchecked += 1;
            if paper.screening == "included" { standing.narrowing += 1 }
        }
        let keys = || SCREENINGS.iter().map(|(key, _)| *key).filter(|key| *key != "pending").chain(["differs", "stale", "none"]);
        let mut counts: Vec<(&'static str, usize)> = keys().map(|key| (key, 0)).collect();
        for paper in standing.queue.iter().map(|&at| papers[at]) {
            let suggestion = suggestions.get(&paper.id);
            let group = group(paper, suggestion, goal);
            if let Some(part) = counts.iter_mut().find(|(key, _)| *key == group) { part.1 += 1 }
            let current = suggestion.filter(|s| s.made_for(goal));
            if paper.screening == "pending" {
                standing.pending += 1;
                if current.is_some() { standing.suggested += 1 }
            }
            if let Some(at) = current.and_then(|s| SCREENINGS.iter().position(|(key, _)| *key == s.verdict)) { standing.confirmable[at] += 1 }
        }
        counts.retain(|(_, count)| *count > 0);
        standing.parts = counts;
        standing
    }

    /// How many of the queue are in this part of it.
    pub fn part(&self, key: &str) -> usize {
        self.parts.iter().find(|(part, _)| *part == key).map_or(0, |(_, count)| *count)
    }
}

/// What a paper was before a decision, so the decision can be taken back (`screening_record`).
#[derive(Clone, Debug, PartialEq)]
pub struct Before {
    pub paper_id: String,
    pub screening: String,
    pub reason: String,
    pub reviewed_at: String,
}

impl Before {
    pub fn of(paper: &Paper) -> Before {
        Before { paper_id: paper.id.clone(), screening: paper.screening.clone(), reason: paper.screening_reason.clone(), reviewed_at: paper.reviewed_at.clone() }
    }
}

/// 逐篇: papers looked at one at a time. The list is fixed when the round
/// starts, so a decision neither reorders it nor takes the paper away: the
/// person can go back and decide otherwise. What was decided is kept in
/// 筛选记录 (`screening_record`), which is also how a decision is taken back.
#[derive(Clone, Debug, Default)]
pub struct Round {
    pub ids: Vec<String>,
    /// The paper on show; `ids.len()` is the end, where the round is summed up.
    pub at: usize,
}

impl Round {
    /// A round over `ids`, opening on `start` when it is among them.
    pub fn new(ids: Vec<String>, start: Option<&str>) -> Round {
        let at = start.and_then(|id| ids.iter().position(|other| other == id)).unwrap_or(0);
        Round { ids, at }
    }

    pub fn current(&self) -> Option<&str> {
        self.ids.get(self.at).map(String::as_str)
    }

    /// Past the last paper.
    pub fn ended(&self) -> bool {
        self.at >= self.ids.len()
    }

    pub fn go(&mut self, at: usize) {
        self.at = at.min(self.ids.len());
    }

    /// One paper on or back; on from the last one is the end.
    pub fn step(&mut self, forward: bool) {
        self.go(if forward { self.at + 1 } else { self.at.saturating_sub(1) });
    }

    /// A decision was made on a paper of the round. Made on the one on show, the next comes up.
    pub fn decided(&mut self, paper_id: &str) {
        if self.current() == Some(paper_id) { self.go(self.at + 1) }
    }

    /// Show this paper, when it is one of the round's: a decision on it was taken back.
    pub fn show(&mut self, paper_id: &str) {
        if let Some(at) = self.ids.iter().position(|id| id == paper_id) { self.at = at }
    }

    /// Papers that left the library leave the round; the paper on show stays on show.
    pub fn keep(&mut self, held: impl Fn(&str) -> bool) {
        if self.ids.iter().all(|id| held(id)) { return }
        let before = self.ids[..self.at.min(self.ids.len())].iter().filter(|id| held(id)).count();
        self.ids.retain(|id| held(id));
        self.at = before;
    }

    /// The first paper from the top for which `wanted` holds.
    pub fn first(&self, wanted: impl Fn(&str) -> bool) -> Option<usize> {
        self.ids.iter().position(|id| wanted(id))
    }
}

/// One paper of what a confirmation writes.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub paper_id: String,
    pub status: String,
    pub reason: String,
}

/// 确认: the assistant's suggestions for the waiting papers, looked over as
/// a list and written together. Nothing is written before the person says
/// so; until then a paper can be given another status or left out.
#[derive(Clone, Debug, Default)]
pub struct Confirming {
    /// The status the person chose for a paper, where it is not the suggested one.
    choice: BTreeMap<String, String>,
    /// Papers left out: they stay waiting.
    skipped: BTreeSet<String>,
    /// Papers counted in by the person though nothing of them was read.
    counted: BTreeSet<String>,
    /// The suggested verdict on show; empty for all of them.
    pub part: String,
    /// The suggestions the assistant was least sure of come first.
    pub doubtful_first: bool,
    /// The paper the keys act on.
    pub cursor: Option<String>,
    /// The paper the keys act on is not shown in full under the list: the person put it away, and the keys leave it away.
    pub put_away: bool,
}

impl Confirming {
    /// What the paper becomes when confirmed: the person's choice, else the suggestion.
    pub fn status<'a>(&'a self, suggestion: &'a Suggestion) -> &'a str {
        self.choice.get(&suggestion.paper_id).map_or(suggestion.verdict.as_str(), String::as_str)
    }

    /// Whether the person chose otherwise than the assistant suggested.
    pub fn changed(&self, paper_id: &str) -> bool {
        self.choice.contains_key(paper_id)
    }

    /// Whether the paper is written when the person confirms. A suggestion
    /// made with nothing to read (no abstract, no full text: `basis` is
    /// `none`) says only that the assistant could not tell, which is no
    /// ground for a decision: such a paper stays waiting unless the person
    /// counts it in.
    pub fn ticked(&self, suggestion: &Suggestion) -> bool {
        let id = &suggestion.paper_id;
        !self.skipped.contains(id) && (!unread(suggestion) || self.counted.contains(id))
    }

    /// Give a paper a status; choosing one counts it in again.
    pub fn choose(&mut self, suggestion: &Suggestion, status: &str) {
        if status == suggestion.verdict { self.choice.remove(&suggestion.paper_id); } else { self.choice.insert(suggestion.paper_id.clone(), status.to_string()); }
        self.count(suggestion, true);
    }

    pub fn toggle(&mut self, suggestion: &Suggestion) {
        self.count(suggestion, !self.ticked(suggestion));
    }

    /// Count these papers in, or leave them all out.
    pub fn tick_all<'a>(&mut self, suggestions: impl Iterator<Item = &'a Suggestion>, on: bool) {
        for suggestion in suggestions { self.count(suggestion, on) }
    }

    fn count(&mut self, suggestion: &Suggestion, on: bool) {
        let id = &suggestion.paper_id;
        if on {
            self.skipped.remove(id);
            self.counted.insert(id.clone());
        } else {
            self.skipped.insert(id.clone());
            self.counted.remove(id);
        }
    }

    /// The rows in the order they are shown: as the queue has them (by
    /// verdict, the surest first), or the least sure first.
    pub fn order<'a>(&self, mut rows: Vec<(&'a Paper, &'a Suggestion)>) -> Vec<(&'a Paper, &'a Suggestion)> {
        if !self.part.is_empty() && rows.iter().any(|(_, s)| s.verdict == self.part) { rows.retain(|(_, s)| s.verdict == self.part) }
        // Stable, so equally sure suggestions keep the queue's order. One without a figure counts as not sure at all.
        if self.doubtful_first { rows.sort_by(|a, b| a.1.confidence.unwrap_or(0.).partial_cmp(&b.1.confidence.unwrap_or(0.)).unwrap_or(std::cmp::Ordering::Equal)) }
        rows
    }

    /// What confirming writes: every ticked paper with its status and the reason kept with it.
    pub fn plan(&self, rows: &[(&Paper, &Suggestion)]) -> Vec<Line> {
        rows.iter().filter(|(_, suggestion)| self.ticked(suggestion)).map(|(paper, suggestion)| {
            let status = self.status(suggestion);
            Line { paper_id: paper.id.clone(), status: status.to_string(), reason: reason_for(paper, Some(suggestion), status) }
        }).collect()
    }
}

/// Whether a suggestion was made without anything of the paper to read.
pub fn unread(suggestion: &Suggestion) -> bool {
    suggestion.basis == "none"
}

/// One round of the funnel: how many papers it screened, and how many of them stayed included.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub criteria: String,
    pub started_at: String,
    pub scope: String,
    /// The papers it was over when it began: the pending ones, the included ones, or all decided ones.
    pub entered: usize,
    /// The included papers when the next round began; for the last round, now.
    pub included: usize,
}

/// The rounds of screening as a funnel, `now` being the tally of the library
/// as it is (`tally`). The numbers are those kept with the rounds, so trashing
/// or deleting papers later changes no finished round.
// ponytail: papers imported after a round began are not in its `entered`, and
// a round screened wholly by hand (no run of the assistant) is not recorded;
// count imports into the open round, or record a goal change itself, if that matters.
pub fn funnel(rounds: &[ScreeningRound], now: [usize; 4]) -> Vec<Stage> {
    rounds.iter().enumerate().map(|(n, round)| {
        let c = round.counts;
        let entered = match round.scope.as_str() {
            "included" => c[1],
            "decided" => c[1..].iter().sum(),
            _ => c[0],
        };
        let included = rounds.get(n + 1).map_or(now[1], |next| next.counts[1]);
        Stage { criteria: round.criteria.clone(), started_at: round.started_at.clone(), scope: round.scope.clone(), entered, included }
    }).collect()
}

/// Whether asking about the included papers is what comes next: the goal is another one than the latest round's, or
/// that round was over the included papers and stopped before its end. Included papers nobody was asked about (brought
/// in by the person, decided by hand) under the goal of the latest round, or before any round, are no next level.
pub fn next_level(rounds: &[ScreeningRound], goal: &str) -> bool {
    rounds.last().is_some_and(|round| round.criteria.trim() != goal.trim() || round.scope == "included")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, screening: &str) -> Paper {
        Paper { id: id.into(), screening: screening.into(), ..Default::default() }
    }

    fn suggestion(id: &str, verdict: &str, confidence: f64) -> Suggestion {
        Suggestion { paper_id: id.into(), verdict: verdict.into(), reason: format!("because {id}"), confidence: Some(confidence), ..Default::default() }
    }

    #[test]
    fn the_queue_by_year_keeps_its_own_order_within_one() {
        let year = |id: &str, year: Option<i32>| Paper { year, ..paper(id, "pending") };
        let papers = [year("a", Some(2021)), year("b", None), year("c", Some(2024)), year("d", Some(2021)), year("e", Some(2019))];
        let ids = |order: &str| in_order(papers.iter().collect(), order, |p: &&Paper| *p).iter().map(|p| p.id.as_str()).collect::<String>();
        assert_eq!((ids(""), ids("year-desc"), ids("year-asc"), ids("title-asc")), ("abcde".into(), "cadeb".into(), "eadcb".into(), "abcde".into()));
        // Every order has a key of its own, and the first is the queue as it is made.
        assert_eq!(ORDERS[0].0, "");
        assert_eq!(ORDERS.iter().map(|(key, _)| *key).collect::<BTreeSet<_>>().len(), ORDERS.len());
    }

    /// By impact factor the journals the table knows come first, the highest first; the papers of one journal, and
    /// those of journals it does not know (or of none), stay as the queue had them.
    #[test]
    fn the_queue_by_impact_factor_keeps_its_own_order_within_one() {
        let of = |id: &str, journal: &str, year: i32| Paper { journal: journal.into(), year: Some(year), ..paper(id, "pending") };
        let papers = [of("a", "PLoS One", 2021), of("b", "No Such Journal Anywhere", 2020), of("c", "Nature", 2022), of("d", "", 2023), of("e", "PLOS ONE", 2019), of("f", "Nature", 2018)];
        let ids = |order: &str| in_order(papers.iter().collect(), order, |p: &&Paper| *p).iter().map(|p| p.id.as_str()).collect::<String>();
        assert_eq!(ids("impact-desc"), "cfaebd");
        // The queue itself follows it, and every order the page offers is one `in_order` knows.
        assert_eq!(queue(papers.iter(), &HashMap::new(), "", "impact-desc").iter().map(|p| p.id.as_str()).collect::<String>(), "cfaebd");
        assert!(ORDERS.iter().skip(1).all(|(key, _)| ids(key) != "abcdef"));
    }

    /// What the page counts is what going through the queue says, whatever the papers and the suggestions are.
    #[test]
    fn the_standing_counts_what_the_queue_holds() {
        let goal = "plants";
        let mut papers = vec![];
        let mut suggestions = HashMap::new();
        for n in 0..60 {
            let id = format!("p{n:02}");
            papers.push(Paper { year: (n % 7 > 0).then_some(2020 + n % 5), reviewed_at: "2026-01-02".into(), ..paper(&id, SCREENINGS[(n % 4) as usize].0) });
            if n % 3 == 0 { continue }
            let criteria = Some(if n % 5 == 0 { "animals" } else { goal }.to_string());
            let made = if n % 11 == 0 { "2026-01-01" } else { "2026-01-03" };
            suggestions.insert(id.clone(), Suggestion { criteria, created_at: made.into(), ..suggestion(&id, SCREENINGS[(n % 3) as usize + 1].0, f64::from(n % 10) / 10.) });
        }
        let all: Vec<&Paper> = papers.iter().collect();
        let now = |p: &Paper| suggestions.get(&p.id).filter(|s| s.made_for(goal));
        for order in ORDERS.map(|(key, _)| key) {
            let standing = Standing::of(&all, &suggestions, goal, order);
            let queue = queue(papers.iter(), &suggestions, goal, order);
            assert_eq!(standing.queue.iter().map(|&at| &papers[at].id).collect::<Vec<_>>(), queue.iter().map(|p| &p.id).collect::<Vec<_>>());
            assert_eq!(standing.pending, queue.iter().filter(|p| p.screening == "pending").count());
            assert_eq!(standing.suggested, queue.iter().filter(|p| p.screening == "pending" && now(p).is_some()).count());
            assert_eq!(standing.unchecked, papers.iter().filter(|p| p.screening != "pending" && now(p).is_none()).count());
            assert_eq!(standing.narrowing, papers.iter().filter(|p| p.screening == "included" && now(p).is_none()).count());
            assert_eq!(standing.included, papers.iter().filter(|p| p.screening == "included").count());
            assert_eq!(standing.parts.iter().map(|(_, count)| count).sum::<usize>(), queue.len());
            for (key, count) in &standing.parts { assert_eq!(*count, queue.iter().filter(|p| group(p, suggestions.get(&p.id), goal) == *key).count(), "{key}") }
            assert!(["differs", "stale", "none"].iter().all(|key| standing.part(key) > 0) && standing.part("pending") == 0);
            for (n, (verdict, _)) in SCREENINGS.iter().enumerate() { assert_eq!(standing.confirmable[n], queue.iter().filter(|p| now(p).is_some_and(|s| s.verdict == *verdict)).count(), "{verdict}") }
        }
        assert_eq!(Standing::of(&[], &suggestions, goal, ""), Standing::default());
    }

    #[test]
    fn keys() {
        assert_eq!((status_of("y"), status_of("2"), status_of("u"), status_of("3"), status_of("p"), status_of("0"), status_of("x"), status_of("r"), status_of("4")), (Some("included"), Some("uncertain"), Some("uncertain"), Some("irrelevant"), Some("pending"), Some("pending"), None, None, None));
        // Every decision has a key that leads back to it, and is a status the library knows.
        for (status, letter, digit) in DECISIONS {
            assert_eq!((status_of(letter), status_of(digit), status_of(&key_of(status).to_lowercase())), (Some(status), Some(status), Some(status)));
            assert!(SCREENINGS.iter().any(|(key, _)| *key == status));
        }
        assert_eq!(tally(["pending", "included", "included", "irrelevant", "unknown"].into_iter()), [1, 2, 0, 1]);
    }

    #[test]
    fn reasons() {
        let mut mine = paper("a", "irrelevant");
        mine.screening_reason = "my own".into();
        let s = suggestion("a", "included", 0.9);
        // Agreeing takes the assistant's reason, keeping one's decision keeps one's own, anything else leaves it open.
        assert_eq!((reason_for(&mine, Some(&s), "included"), reason_for(&mine, Some(&s), "irrelevant"), reason_for(&mine, Some(&s), "uncertain"), reason_for(&mine, None, "included")), ("because a".to_string(), "my own".to_string(), String::new(), String::new()));
    }

    #[test]
    fn round() {
        let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let mut round = Round::new(ids(&["a", "b", "c"]), Some("b"));
        assert_eq!(round.current(), Some("b"));
        // A decision on the paper on show brings the next one up; on another paper the place holds.
        round.decided("b");
        assert_eq!(round.current(), Some("c"));
        round.decided("a");
        assert_eq!(round.current(), Some("c"));
        // On from the last paper is the end, and no further; back from the first stays there.
        round.step(true);
        round.step(true);
        assert!(round.ended() && round.current().is_none() && round.at == 3);
        round.go(0);
        round.step(false);
        assert_eq!(round.at, 0);
        // A decision taken back shows its paper again; one of another round moves nothing.
        round.show("a");
        assert_eq!(round.at, 0);
        round.show("z");
        assert_eq!(round.at, 0);
        round.show("b");
        assert_eq!(round.at, 1);
        // A paper that left the library leaves the round; the one on show stays on show.
        round.go(2);
        round.keep(|id| id != "a");
        assert_eq!((round.ids.clone(), round.current()), (ids(&["b", "c"]), Some("c")));
        round.keep(|id| id != "c");
        assert!(round.ended() && round.ids == ids(&["b"]));
        assert_eq!((round.first(|id| id == "b"), round.first(|id| id == "c"), Round::new(ids(&["a"]), Some("z")).at), (Some(0), None, 0));
    }

    #[test]
    fn confirming() {
        let papers = [paper("a", "pending"), paper("b", "pending"), paper("c", "pending")];
        let suggestions = [suggestion("a", "included", 0.9), suggestion("b", "irrelevant", 0.4), suggestion("c", "irrelevant", 0.8)];
        let rows: Vec<(&Paper, &Suggestion)> = papers.iter().zip(&suggestions).collect();
        let mut confirm = Confirming::default();
        // As suggested, until the person says otherwise.
        assert_eq!(confirm.plan(&rows).iter().map(|line| (line.paper_id.as_str(), line.status.as_str(), line.reason.as_str())).collect::<Vec<_>>(), [("a", "included", "because a"), ("b", "irrelevant", "because b"), ("c", "irrelevant", "because c")]);
        // Another status leaves the reason to the person; a paper left out is not written.
        confirm.choose(&suggestions[1], "uncertain");
        confirm.toggle(&suggestions[2]);
        assert!(confirm.changed("b") && !confirm.changed("a") && !confirm.ticked(&suggestions[2]) && confirm.status(&suggestions[1]) == "uncertain");
        assert_eq!(confirm.plan(&rows), [Line { paper_id: "a".into(), status: "included".into(), reason: "because a".into() }, Line { paper_id: "b".into(), status: "uncertain".into(), reason: String::new() }]);
        // Choosing a status for a paper left out counts it in; the suggested one is no change.
        confirm.choose(&suggestions[2], "irrelevant");
        confirm.choose(&suggestions[1], "irrelevant");
        assert!(confirm.ticked(&suggestions[2]) && !confirm.changed("c") && !confirm.changed("b"));
        confirm.tick_all(suggestions[..2].iter(), false);
        assert_eq!(confirm.plan(&rows).len(), 1);
        confirm.tick_all(suggestions[..2].iter(), true);
        assert_eq!(confirm.plan(&rows).len(), 3);
        // One verdict on show; a part nobody suggested shows everything. The least sure first, when asked.
        confirm.part = "irrelevant".into();
        assert_eq!(confirm.order(rows.clone()).iter().map(|(p, _)| p.id.as_str()).collect::<Vec<_>>(), ["b", "c"]);
        confirm.part = "uncertain".into();
        confirm.doubtful_first = true;
        assert_eq!(confirm.order(rows.clone()).iter().map(|(p, _)| p.id.as_str()).collect::<Vec<_>>(), ["b", "c", "a"]);
    }

    #[test]
    fn funnel_of_three_rounds() {
        let round = |scope: &str, counts: [usize; 4]| ScreeningRound { criteria: scope.into(), scope: scope.into(), counts, ..Default::default() };
        let rounds = [round("pending", [540, 0, 0, 0]), round("included", [0, 100, 40, 400]), round("included", [0, 23, 50, 467])];
        let stages = funnel(&rounds, [0, 2, 60, 478]);
        assert_eq!(stages.iter().map(|s| (s.entered, s.included)).collect::<Vec<_>>(), [(540, 100), (100, 23), (23, 2)]);
        // A recheck of everything decided enters all of them.
        assert_eq!(funnel(&[round("decided", [5, 1, 2, 7])], [0; 4])[0].entered, 10);
        assert!(funnel(&[], [1; 4]).is_empty());
    }

    #[test]
    fn another_goal_or_a_level_half_read_is_the_next_level() {
        let round = |criteria: &str, scope: &str| ScreeningRound { criteria: criteria.into(), scope: scope.into(), ..Default::default() };
        assert!(!next_level(&[], "roots"));
        assert!(!next_level(&[round("roots", "pending")], "roots") && next_level(&[round("roots", "pending")], "roots, single-cell"));
        assert!(next_level(&[round("roots", "pending"), round("roots, single-cell", "included")], "roots, single-cell"));
    }

    #[test]
    fn a_paper_with_nothing_to_read_is_not_ticked_until_the_person_ticks_it() {
        let papers = [paper("a", "pending"), paper("b", "pending")];
        // The assistant read an abstract of the one and nothing of the other: 不确定 for both.
        let suggestions = [Suggestion { basis: "abstract".into(), ..suggestion("a", "uncertain", 0.5) }, Suggestion { basis: "none".into(), ..suggestion("b", "uncertain", 0.2) }];
        let rows: Vec<(&Paper, &Suggestion)> = papers.iter().zip(&suggestions).collect();
        let mut confirm = Confirming::default();
        assert!(unread(&suggestions[1]) && !unread(&suggestions[0]));
        assert!(confirm.ticked(&suggestions[0]) && !confirm.ticked(&suggestions[1]));
        assert_eq!(confirm.plan(&rows).iter().map(|line| line.paper_id.as_str()).collect::<Vec<_>>(), ["a"]);
        // Ticked by hand, by 全选 or by choosing a status it is written like the rest; and can be left out again.
        confirm.toggle(&suggestions[1]);
        assert_eq!(confirm.plan(&rows).len(), 2);
        confirm.toggle(&suggestions[1]);
        assert!(!confirm.ticked(&suggestions[1]));
        confirm.tick_all(suggestions.iter(), true);
        assert_eq!(confirm.plan(&rows).len(), 2);
        confirm.tick_all(suggestions.iter(), false);
        assert!(confirm.plan(&rows).is_empty());
        confirm.choose(&suggestions[1], "irrelevant");
        assert_eq!(confirm.plan(&rows), [Line { paper_id: "b".into(), status: "irrelevant".into(), reason: String::new() }]);
    }
}
