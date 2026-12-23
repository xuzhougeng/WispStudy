//! 对照译文 of a PDF without the window: its paragraphs translated as the reader translates them, and what came of
//! the terms and of the checks. It is how the two ways of asking are held against each other on a real model: with
//! the paper's terms settled first and each paragraph told the ones it holds, and without.
//!
//!     cargo run -p wisp_net --example facing_probe -- --base <address> --model <model> [--key …] [--effort off]
//!         [--protocol openai|anthropic|responses] [--paragraphs 40] [--workers 6] [--runs 1] [--no-terms | --compare] [--show] <file.pdf>
//!
//! It prints the terms settled, then for each run: of every term, in how many of the paragraphs that hold it the
//! translation says it as settled and how else it was said there (the words standing where the settled one would);
//! and how many paragraphs each check marks (`translation::faults`). `--no-terms` asks each paragraph under the usual
//! instructions alone, as before there were terms, and counts the same terms (settled, not told); `--compare` does both
//! by the one table, which is the measure. `--show` prints the
//! paragraphs marked, with what they were marked for. Nothing is kept: every run asks again.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use wisp_core::ai::{self, Profile, Protocol};
use wisp_core::translation::{self, Fault, Passage};
use wisp_core::{glossary, inplace, pdftext};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // No address and no model until they are named: a default profile has both.
    let mut profile = Profile { base_url: String::new(), protocol: Protocol::OpenAI, api_key: String::new(), model: String::new(), ..Profile::default() };
    let (mut file, mut most, mut workers, mut runs, mut told, mut show, mut compare) = (None, 40usize, 6usize, 1usize, true, false, false);
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let mut value = || words.next().unwrap_or_default();
        match word.as_str() {
            "--base" => profile.base_url = value(),
            "--model" => profile.model = value(),
            "--key" => profile.api_key = value(),
            "--effort" => profile.effort = value(),
            "--protocol" => profile.protocol = match value().as_str() { "anthropic" => Protocol::Anthropic, "responses" => Protocol::Responses, _ => Protocol::OpenAI },
            "--paragraphs" => most = value().parse()?,
            "--workers" => workers = value().parse()?,
            "--runs" => runs = value().parse()?,
            "--no-terms" => told = false,
            "--compare" => compare = true,
            "--show" => show = true,
            path => file = Some(PathBuf::from(path)),
        }
    }
    let Some(file) = file else { return Err("which PDF?".into()) };
    if profile.model.is_empty() || profile.base_url.is_empty() { return Err("--base and --model: nothing is sent to an address that was not named".into()) }
    let pages = pdftext::file_marks(std::fs::read(&file)?).ok_or("the PDF gave no text")?;
    let all = translation::passages(&pages);
    let base = ai::translation_prompt("").to_string();
    let to = translation::target(&base);
    let from = glossary::text_language(&translation::terms_text(&all), "en");
    println!("{} paragraphs, {from} → {to}", all.len());
    // The paper's terms, settled once from the whole of it, as a run in the window settles them.
    let language = inplace::terms_language(from, to).ok_or("no table between these two languages")?.to_string();
    let started = Instant::now();
    let (system, message) = translation::terms_prompt(&all, &language, &[], "");
    let said = wisp_net::complete(ai::plain_request(&profile, &system, &message)?, profile.protocol)?;
    let table = translation::own_terms(&[], glossary::parse_proposals(&said));
    let own: Vec<glossary::Term> = table.iter().map(|(zh, other)| glossary::Term { id: 0, zh: zh.clone(), other: other.clone(), language: language.clone() }).collect();
    let pairs = translation::terms(&[], &own, from, to);
    println!("{} terms settled in {:.0} s", pairs.len(), started.elapsed().as_secs_f32());
    for (word, wanted) in &pairs { println!("  {word} → {wanted}") }
    let passages: Vec<&Passage> = all.iter().take(most).collect();
    // `--compare`: both ways by the same table, the one after the other.
    let ways: Vec<bool> = if compare { vec![false, true] } else { vec![told] };
    for (run, told) in (0..runs).flat_map(|run| ways.iter().map(move |told| (run, *told))) {
        let started = Instant::now();
        let (next, answers) = (AtomicUsize::new(0), Mutex::new(vec![None; passages.len()]));
        std::thread::scope(|scope| {
            for _ in 0..workers.max(1) {
                scope.spawn(|| loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(passage) = passages.get(at) else { break };
                    let prompt = if told { translation::instructions(&base, &passage.text, &pairs) } else { base.clone() };
                    let answer = ai::translate_request(&profile, &prompt, &passage.text).and_then(|request| wisp_net::complete(request, profile.protocol));
                    answers.lock().unwrap()[at] = Some(answer);
                });
            }
        });
        let answers = answers.into_inner().unwrap();
        let failed = answers.iter().filter(|answer| !matches!(answer, Some(Ok(_)))).count();
        // Of each term: the paragraphs that hold it, and those whose translation says it as settled.
        let mut by_term: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        let mut marked: BTreeMap<&str, usize> = BTreeMap::new();
        let mut lines = vec![];
        for (passage, answer) in passages.iter().zip(&answers) {
            let Some(Ok(answer)) = answer else { continue };
            for (word, wanted) in glossary::occurring(&passage.text, &pairs) {
                let Some((word, _)) = pairs.iter().find(|(known, _)| *known == word) else { continue };
                let count = by_term.entry(word.as_str()).or_default();
                count.0 += 1;
                if glossary::occurs(answer, &wanted) { count.1 += 1 }
            }
            let faults = translation::faults(passage, answer, &pairs, to);
            for fault in &faults {
                *marked.entry(match fault { Fault::Term { .. } => "term", Fault::Number(_) => "number", Fault::Same => "same", Fault::Short => "short", Fault::Cut => "cut" }).or_default() += 1;
            }
            if show && !faults.is_empty() { lines.push(format!("  p.{} {faults:?}\n    {}\n    {}", passage.page, passage.text.replace('\n', " "), answer.replace('\n', " "))) }
        }
        let (held, kept): (usize, usize) = by_term.values().fold((0, 0), |sum, count| (sum.0 + count.0, sum.1 + count.1));
        println!("run {} {}: {} paragraphs in {:.0} s, {failed} failed; terms said as settled in {kept} of {held} places; marked {marked:?}", run + 1, if told { "told the terms" } else { "not told" }, passages.len(), started.elapsed().as_secs_f32());
        for (word, (held, kept)) in &by_term { if kept < held { println!("  {word}: {kept} of {held}") } }
        for line in lines { println!("{line}") }
    }
    Ok(())
}
