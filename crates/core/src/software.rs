//! 常用软件: the papers to cite for the bioinformatics software people write about, by the software's name
//! (`data/software.tsv`, checked and filled by `data/software.py`). It is looked in and no more: nothing of it is in a
//! library until a person cites it from the list an `@` in a manuscript is offered, and then only that paper is.
//!
//! The table knows a paper by its DOI, with a title, a first author, a year and a journal to tell it by. The record a
//! library keeps is fetched when it is cited, as for any DOI.

use std::sync::OnceLock;

/// One paper of the table: a software cited by several papers (one a version) has a row for each, the one to cite
/// today first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Software {
    pub name: &'static str,
    /// Other names it is written by.
    pub others: Vec<&'static str>,
    /// Which version the paper is of, or what it is cited for; mostly empty, as there is one paper.
    pub which: &'static str,
    pub doi: &'static str,
    pub title: &'static str,
    /// The first author's family name.
    pub author: &'static str,
    pub year: &'static str,
    pub journal: &'static str,
    pub group: &'static str,
}

/// A row a query found, with the name it was found by: `@MACS2` writes MACS2, not MACS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub software: &'static Software,
    pub name: &'static str,
}

pub fn table() -> &'static [Software] {
    static TABLE: OnceLock<Vec<Software>> = OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("../data/software.tsv").lines().filter_map(|line| {
            let [name, others, which, doi, title, author, year, journal, group] = line.split('\t').collect::<Vec<_>>().try_into().ok()?;
            Some(Software { name, others: others.split('|').filter(|one| !one.is_empty()).collect(), which, doi, title, author, year, journal, group })
        }).collect()
    })
}

/// A name as it is compared: `Bowtie 2`, `bowtie2` and `Bowtie-2` are one. A plus is part of it (`SCENIC+`).
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric() || *c == '+').flat_map(char::to_lowercase).collect()
}

/// How well a name answers: the name itself, its beginning, the beginning of a word in it, three letters within it.
fn rank(name: &str, query: &str, asked: &str) -> Option<u8> {
    // A blank just typed is the next word's beginning only when the name goes on there (`cell ` for Cell Ranger).
    if query.ends_with(char::is_whitespace) && !name.to_lowercase().starts_with(&query.to_lowercase()) { return None }
    let held = plain(name);
    if held == asked { return Some(0) }
    if held.starts_with(asked) { return Some(1) }
    if name.split(|c: char| !c.is_alphanumeric()).skip(1).any(|word| plain(word).starts_with(asked)) { return Some(2) }
    (asked.chars().count() >= 3 && held.contains(asked)).then_some(3)
}

/// The software a query names, best first and otherwise as the table has them, the papers of one software together
/// where they answer alike.
pub fn matching(query: &str, limit: usize) -> Vec<Found> {
    let asked = plain(query);
    if asked.is_empty() { return vec![] }
    let mut found: Vec<(u8, Found)> = table().iter().filter_map(|software| {
        let names = std::iter::once(software.name).chain(software.others.iter().copied());
        let (rank, name) = names.filter_map(|name| Some((rank(name, query, &asked)?, name))).min_by_key(|(rank, _)| *rank)?;
        Some((rank, Found { software, name }))
    }).collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().take(limit).map(|(_, found)| found).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(query: &str) -> Vec<(&'static str, &'static str)> {
        matching(query, 8).into_iter().map(|found| (found.name, found.software.year)).collect()
    }

    #[test]
    fn every_row_of_the_table_can_be_cited() {
        let lines = include_str!("../data/software.tsv").lines().count();
        assert_eq!(table().len(), lines, "a row has not its nine columns");
        let mut seen = std::collections::HashSet::new();
        for one in table() {
            assert_eq!(crate::model::normalize_doi(one.doi), one.doi.to_lowercase(), "{}", one.name);
            assert!(!one.name.is_empty() && !one.title.is_empty() && !one.author.is_empty() && one.year.parse::<i32>().is_ok(), "{}", one.name);
            assert!(seen.insert((one.name, one.doi)), "{} has {} twice", one.name, one.doi);
        }
    }

    #[test]
    fn a_software_is_found_by_its_name_however_it_is_written() {
        assert_eq!(found("fastp")[0], ("fastp", "2025"));
        for query in ["bowtie2", "Bowtie 2", "bowtie-2"] { assert_eq!(found(query)[0].0, "Bowtie 2", "{query}") }
        assert_eq!(found("clusterp")[0].0, "clusterProfiler");
        assert_eq!(found("ranger")[0].0, "Cell Ranger");
        // By another of its names, which is then the one written.
        assert_eq!(found("macs2"), [("MACS2", "2008")]);
        assert_eq!(found("macs"), [("MACS", "2026"), ("MACS", "2008")]);
        assert_eq!(found("scenic+")[0].0, "SCENIC+");
    }

    #[test]
    fn the_paper_to_cite_today_is_first_and_the_earlier_ones_follow() {
        let seurat = matching("seurat", 8);
        assert!(seurat.len() > 2 && seurat.iter().all(|one| one.software.name == "Seurat"));
        assert!(seurat[0].software.which.contains("v6"));
    }

    #[test]
    fn words_typed_on_after_a_name_find_nothing() {
        for query in ["", " ", "fastp ", "fastp 过滤", "李", "zhang 2024"] { assert_eq!(found(query), [], "{query}") }
        assert_eq!(found("cell ")[0].0, "Cell Ranger");
    }
}
