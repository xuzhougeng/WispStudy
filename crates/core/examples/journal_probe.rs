//! How well `journals::find` knows the names PubMed writes, held against PubMed's own list of journals.
//!
//!     cargo run -p wisp_core --example journal_probe -- J_Medline.txt [answers.tsv]
//!
//! `J_Medline.txt` is the NLM's list (https://ftp.ncbi.nlm.nih.gov/pubmed/J_Medline.txt, some 9 MB). A journal of it
//! is a row of the table when they share an ISSN; each of its names is then right (that row), missed, or wrong
//! (another row). A journal of the list that shares no ISSN with the table should not be found: an answer there is
//! counted as `outside`, right only when the two are one journal under an ISSN the table has not.
//! `answers.tsv` gets every answer, to be compared with those of another build.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use wisp_core::journals::{self, Journal};

fn main() {
    let mut args = std::env::args().skip(1);
    let list = args.next().expect("the path of J_Medline.txt");
    let list = std::fs::read_to_string(list).expect("J_Medline.txt as text");
    let started = std::time::Instant::now();
    let table = journals::table();
    println!("the table read in {:.0} ms", started.elapsed().as_secs_f32() * 1000.);
    let mut rows: HashMap<String, Vec<&Journal>> = HashMap::new();
    for journal in &table.journals {
        for issn in [&journal.issn, &journal.eissn] {
            if !issn.is_empty() { rows.entry(journals::issn_key(issn)).or_default().push(journal) }
        }
    }
    let mut counts: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
    let mut answers = String::from("group\tkind\tresult\tasked\tright\tfound\tright IF\tfound IF\n");
    let show = |journal: Option<&Journal>| journal.map_or(String::new(), |j| j.names.join("|"));
    let started = std::time::Instant::now();
    let mut asked = 0;
    for record in list.split("--------------------------------------------------------") {
        let field = |label: &str| record.lines().find_map(|line| line.strip_prefix(label)).map_or("", str::trim);
        let mut right: Vec<&Journal> = vec![];
        for issn in [field("ISSN (Print):"), field("ISSN (Online):")] {
            for journal in rows.get(&journals::issn_key(issn)).into_iter().flatten() {
                if !right.iter().any(|known| std::ptr::eq(*known, *journal)) { right.push(journal) }
            }
        }
        let high = right.iter().any(|journal| journal.impact.is_some_and(|impact| impact >= 10.));
        let top = high && right.iter().any(|journal| journal.cas == Some(1));
        for (kind, label) in [("title", "JournalTitle:"), ("medabbr", "MedAbbr:"), ("isoabbr", "IsoAbbr:")] {
            let name = field(label);
            if name.is_empty() { continue }
            let found = journals::find(name);
            asked += 1;
            let result = match found {
                _ if right.is_empty() => if found.is_some() { "answered" } else { "none" },
                None => "missed",
                Some(found) if right.iter().any(|journal| std::ptr::eq(*journal, found)) => "right",
                Some(_) => "wrong",
            };
            let group = if right.is_empty() { "outside" } else if top { "IF>=10, 1区" } else if high { "IF>=10" } else { "other" };
            if !right.is_empty() { *counts.entry(("all", kind, result)).or_default() += 1 }
            if high { *counts.entry(("IF>=10, all", kind, result)).or_default() += 1 }
            if group != "IF>=10" { *counts.entry((group, kind, result)).or_default() += 1 }
            let impact = |journal: Option<&Journal>| journal.and_then(Journal::impact_text).unwrap_or_default();
            writeln!(answers, "{group}\t{kind}\t{result}\t{name}\t{}\t{}\t{}\t{}", show(right.first().copied()), show(found), impact(right.first().copied()), impact(found)).unwrap();
        }
    }
    // The table's own names, and those the app can cut short by itself, which reach the journals PubMed does not list.
    for journal in &table.journals {
        for (kind, name) in [("name", journal.name().to_string()), ("short", journals::short(journal.name()))] {
            if kind == "short" && name == journal.name() { continue }
            let found = journals::find(&name);
            let result = found.map_or("missed", |found| if std::ptr::eq(found, journal) { "right" } else { "wrong" });
            *counts.entry(("table", kind, result)).or_default() += 1;
            writeln!(answers, "table\t{kind}\t{result}\t{name}\t{}\t{}\t\t", show(Some(journal)), show(found)).unwrap();
        }
    }
    for ((group, kind, result), count) in &counts { println!("{group:12} {kind:8} {result:9} {count}") }
    println!("{asked} names in {:.2} s", started.elapsed().as_secs_f32());
    if let Some(path) = args.next() { std::fs::write(path, answers).expect("the answers written") }
}
