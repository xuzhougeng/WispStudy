//! What an issue is written from: the issues of the levels under it, the papers no such issue covers, and the papers
//! the library already held that these may bear on.

use super::{Bulletin, DAY_MS, Entry, Level, iso};
use crate::cite;
use crate::libraries::LibraryInfo;
use crate::model::{Paper, new_id};
use crate::store::Store;
use crate::structure;
use crate::time;
use crate::xposts::Heard;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

/// The most abstracts handed over, the most titles after them, and the most papers of the library set beside them.
const ABSTRACTS: usize = 60;
const TITLES: usize = 120;
const HELD: usize = 30;
/// How many full texts are looked into for a quarter or a year, and how much of each is handed over.
const PASSAGES: usize = 20;
const PASSAGE_CHARS: usize = 5000;
/// How many spans the curve goes back, and how few make none.
const SPANS: i64 = 12;
const FEWEST: usize = 3;

/// A new paper as the model is given it.
#[derive(Clone, Debug)]
pub struct News {
    pub paper: Paper,
    /// Its abstract is handed over; else its title alone (a lower issue read it already, or there are too many).
    pub whole: bool,
    /// The discussion of its full text, for a quarter and a year; empty when there is none.
    pub passage: String,
    /// What it was read by, as `Entry::basis`: this time, or for the lower issue that named it.
    pub basis: String,
    pub by: Vec<String>,
}

/// A paper the library held before.
#[derive(Clone, Debug)]
pub struct Held {
    pub paper: Paper,
    pub cited: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Material {
    pub level: Level,
    pub language: String,
    pub from: String,
    pub to: String,
    pub topic: String,
    pub criteria: String,
    /// `N1`, `N2`, … in the prompt.
    pub news: Vec<News>,
    /// `LIB1`, `LIB2`, …: a label no paper's own words have in them (L1 is a layer of cells, and a mobile element).
    pub held: Vec<Held>,
    /// The lower issues it is made out of, oldest first.
    pub issues: Vec<Bulletin>,
    pub came: usize,
    pub older: usize,
    pub counts: Vec<usize>,
    pub searches: Vec<String>,
    pub heard: Heard,
}

impl Material {
    /// Nothing came: the issue is a quiet one. Talk alone disturbs nobody; the next longer issue has it.
    pub fn is_empty(&self) -> bool {
        self.news.is_empty() && self.issues.is_empty()
    }

    /// The issue with everything the program says of it, and no words yet.
    pub(super) fn issue(&self) -> Bulletin {
        let mut made_from: Vec<(Level, usize)> = vec![];
        for issue in &self.issues {
            match made_from.iter_mut().find(|(level, _)| *level == issue.level) { Some((_, n)) => *n += 1, None => made_from.push((issue.level, 1)) }
        }
        Bulletin {
            id: new_id("BU"),
            level: self.level,
            from: self.from.clone(),
            to: self.to.clone(),
            language: self.language.clone(),
            came: self.came,
            older: self.older,
            read: self.news.iter().filter(|news| news.whole && !news.paper.abstract_text.trim().is_empty()).count(),
            counts: self.counts.clone(),
            searches: self.searches.clone(),
            made_from,
            talk: self.heard.talk.clone(),
            posts: self.heard.posts,
            x_error: self.heard.error.clone(),
            quiet: self.is_empty(),
            ..Default::default()
        }
    }
}

pub(super) fn entry(paper: &Paper) -> Entry {
    Entry { id: paper.id.clone(), title: paper.title.clone(), authors: paper.authors.clone(), year: paper.year, journal: paper.journal.clone(), doi: paper.doi.clone(), ..Default::default() }
}

/// The issues that tell of the time from `from` up to `to`, and the stretches none of them tells of: those of the
/// level under `level` first, and where these leave a gap those of the level under that. An issue belongs to the
/// span it ends in. A quiet one tells that nothing came.
pub(super) fn cover(all: &[Bulletin], level: Level, from: &str, to: &str) -> (Vec<Bulletin>, Vec<(String, String)>) {
    let Some(under) = level.under() else { return (vec![], vec![(from.into(), to.into())]) };
    let mut told: Vec<&Bulletin> = all.iter().filter(|b| b.level == under && b.to.as_str() > from && b.to.as_str() <= to).collect();
    told.sort_by(|a, b| a.to.cmp(&b.to));
    let (mut issues, mut gaps, mut at) = (vec![], vec![], from.to_string());
    for issue in told {
        if issue.from > at { gaps.push((at.clone(), issue.from.clone())) }
        at = at.max(issue.to.clone());
        issues.push(issue.clone());
    }
    if at.as_str() < to { gaps.push((at, to.to_string())) }
    let mut left = vec![];
    for (from, to) in gaps {
        let (more, gaps) = cover(all, under, &from, &to);
        issues.extend(more);
        left.extend(gaps);
    }
    issues.sort_by(|a, b| a.to.cmp(&b.to));
    (issues, left)
}

fn said(paper: &Paper) -> HashSet<String> {
    structure::words(&format!("{} {}", paper.title, paper.abstract_text)).into_iter().collect()
}

pub fn gather(store: &Store, info: &LibraryInfo, level: Level, language: &str, from: &str, to: &str, mut heard: Heard) -> Result<Material> {
    let (issues, gaps) = cover(&store.every_bulletin(None)?, level, from, to);
    if heard.talk.is_empty() { heard.talk = issues.iter().rev().flat_map(|issue| issue.talk.iter().cloned()).take(5).collect() }
    let issues: Vec<Bulletin> = issues.into_iter().filter(|issue| !issue.quiet).collect();
    let arrived = store.arrivals(from, to)?;
    let all = store.papers_with_inbox()?;
    let by_id: HashMap<&str, &Paper> = all.iter().map(|p| (p.id.as_str(), p)).collect();
    let list = store.list_papers()?;

    // The papers to read anew: what came while no lower issue was made. A quarter and a year read what the person kept instead.
    let mut anew: Vec<&Paper> = vec![];
    if level.long() {
        let since = |p: &&Paper| p.screening == "included" && [&p.reviewed_at, &p.added_at].into_iter().any(|at| at.as_str() >= from && at.as_str() < to);
        anew = list.iter().filter(since).collect();
        anew.sort_by_key(|p| (p.reading != "read", p.notes.trim().is_empty(), !p.starred, p.fulltext != "stored"));
    }
    if !level.long() || anew.is_empty() && issues.is_empty() {
        let mut ids: Vec<String> = vec![];
        for (from, to) in &gaps { ids.extend(store.arrivals(from, to)?) }
        let mut taken = HashSet::new();
        anew = ids.iter().filter(|id| taken.insert(id.as_str())).filter_map(|id| by_id.get(id.as_str()).copied()).collect();
        // The nearest to what the library is about are read, when there are more than can be.
        if anew.len() > ABSTRACTS {
            let mut wanted: HashMap<String, usize> = HashMap::new();
            for word in structure::words(&format!("{} {}", info.topic, info.criteria)) { *wanted.entry(word).or_default() += 3 }
            for paper in &list { for word in structure::words(&paper.title) { let n = wanted.entry(word).or_default(); if *n < 6 { *n += 1 } } }
            let near = |p: &Paper| said(p).iter().filter_map(|word| wanted.get(word)).sum::<usize>();
            anew.sort_by_cached_key(|p| std::cmp::Reverse(near(p)));
        }
    }

    // Then those the lower issues named, by their titles, and what else came.
    let named = issues.iter().flat_map(|issue| issue.papers.iter().take(issue.named()));
    let rest = issues.iter().flat_map(|issue| issue.papers.iter().skip(issue.named()));
    let mut order: Vec<(&str, bool)> = anew.iter().enumerate().map(|(n, p)| (p.id.as_str(), n < ABSTRACTS)).collect();
    order.extend(named.chain(rest).map(|entry| (entry.id.as_str(), false)));
    let mut taken = HashSet::new();
    let mut news: Vec<News> = order
        .into_iter()
        .filter(|(id, _)| taken.insert(id.to_string()))
        .filter_map(|(id, whole)| by_id.get(id).map(|p| (*p, whole)))
        .filter(|(p, _)| p.screening != "irrelevant")
        .take(ABSTRACTS + TITLES)
        .map(|(p, whole)| {
            let before = issues.iter().flat_map(|issue| &issue.papers).filter(|entry| entry.id == p.id).max_by_key(|entry| entry.basis.len());
            let basis = if whole && !p.abstract_text.trim().is_empty() { "abstract".into() } else { before.map(|entry| entry.basis.clone()).unwrap_or_default() };
            let by = heard.mentions.get(&p.id).cloned().or_else(|| before.map(|entry| entry.by.clone())).unwrap_or_default();
            News { paper: p.clone(), whole, passage: String::new(), basis, by }
        })
        .collect();
    if level.long() {
        for one in news.iter_mut().filter(|one| one.whole && one.paper.fulltext == "stored").take(PASSAGES) {
            let Some(pages) = store.paper_pages(&one.paper.id)? else { continue };
            one.passage = passage(&pages, &one.paper.abstract_text);
            if !one.passage.is_empty() { one.basis = "full".into() }
        }
    }

    // What the library held: what the lower issues set them beside, then the nearest by words, what the person read or cites first.
    let cited = cited(store, &all)?;
    let new_ids: HashSet<&str> = arrived.iter().map(String::as_str).chain(news.iter().map(|n| n.paper.id.as_str())).collect();
    let pool: Vec<(&Paper, HashSet<String>)> = list.iter().filter(|p| !new_ids.contains(p.id.as_str()) && p.screening != "irrelevant").map(|p| (p, said(p))).collect();
    let mut spread: HashMap<&str, usize> = HashMap::new();
    for (_, bag) in &pool { for word in bag { *spread.entry(word).or_default() += 1 } }
    let asked: HashSet<String> = news.iter().flat_map(|n| said(&n.paper)).collect();
    let weigh = |p: &Paper, bag: &HashSet<String>| {
        let near: f64 = bag.iter().filter(|word| asked.contains(*word)).map(|word| (1. + pool.len() as f64 / spread[word.as_str()] as f64).ln()).sum::<f64>() / (bag.len().max(20) as f64).sqrt();
        near * (1. + if cited.contains(&p.id) { 0.5 } else { 0. } + match p.reading.as_str() { "read" => 0.3, "skimmed" => 0.1, _ => 0. } + if p.starred { 0.1 } else { 0. })
    };
    let mut near: Vec<(f64, &Paper)> = pool.iter().map(|(p, bag)| (weigh(p, bag), *p)).filter(|(weight, _)| *weight > 0.).collect();
    near.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    let beside = issues.iter().flat_map(|issue| &issue.held).filter_map(|entry| by_id.get(entry.id.as_str()).copied()).filter(|p| !new_ids.contains(p.id.as_str()));
    let mut taken = HashSet::new();
    let held = beside.chain(near.into_iter().map(|(_, p)| p)).filter(|p| taken.insert(p.id.as_str())).take(HELD).map(|p| Held { paper: p.clone(), cited: cited.contains(&p.id) }).collect();

    let searches = store.list_searches()?.into_iter().filter(|s| s.enabled).map(|s| crate::model::label(&crate::sources::KINDS, &s.kind).to_string()).collect();
    Ok(Material {
        level,
        language: language.into(),
        from: from.into(),
        to: to.into(),
        topic: info.topic.clone(),
        criteria: info.criteria.clone(),
        counts: counts(store, level, to, arrived.len())?,
        came: arrived.len(),
        older: store.brought(from, to)?.len().saturating_sub(arrived.len()),
        news,
        held,
        issues,
        searches,
        heard,
    })
}

/// How many came in each of the last spans of the level's length, this one last. The first run of a search brings
/// years of papers at once, so the curve begins after the span the library's first run fell in.
fn counts(store: &Store, level: Level, to: &str, came: usize) -> Result<Vec<usize>> {
    let Some(first) = store.first_arrival()? else { return Ok(vec![]) };
    let (end, span) = (time::millis(to), level.days() * DAY_MS);
    let begun = time::millis(&first);
    let mut counts = vec![came];
    for back in 1..SPANS {
        let (from, until) = (end - (back + 1) * span, end - back * span);
        if from < begun { break }
        counts.insert(0, store.arrivals(&iso(from), &iso(until))?.len());
    }
    Ok(if counts.len() < FEWEST { vec![] } else { counts })
}

/// What a paper says its findings come to: its discussion and conclusion.
fn passage(pages: &[String], abstract_text: &str) -> String {
    let sentences = structure::by_rule(pages, abstract_text).sentences;
    let said: Vec<&str> = sentences.iter().filter(|s| matches!(s.section.as_str(), "discussion" | "conclusion")).map(|s| s.text.as_str()).collect();
    said.join(" ").chars().take(PASSAGE_CHARS).collect()
}

/// The papers the library's manuscripts cite.
fn cited(store: &Store, papers: &[Paper]) -> Result<HashSet<String>> {
    let (trash, kept) = (store.list_trash()?, store.cite_keys()?);
    let index = cite::Index::new(papers, trash.iter().map(|entry| &entry.paper), &kept);
    Ok(store.manuscripts()?.iter().flat_map(|m| &m.sections).flat_map(|section| cite::find(&section.body, &index)).filter_map(|one| one.found.paper().map(str::to_string)).collect())
}
