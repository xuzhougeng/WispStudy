//! A file translated where it stands, as 工具 › 翻译 does it, without the window: the file with its words exchanged is
//! written into a folder, and what it came to is printed.
//!
//!     cargo run -p wisp_net --example inplace_probe -- --to zh|auto --out <folder> [--both] <file>…
//!         [--base <address> --model <model>] [--protocol openai|anthropic|responses]
//!         [--key …] [--effort off] [--workers 6] [--usual <what 设置 › 任务 asks of translations>] [--pages] [--show] [--terms] [--facing]
//!
//! Without `--model` nothing is sent: every paragraph is "translated" into a text of about the length a translation
//! has, which is enough to look at the layout. `--show` prints the paragraphs with their signs, and what came back of
//! each and where a term is not as the table has it; `--terms` stops once the files' terms are settled;
//! `--facing` writes a PDF as 对照译文's 保存译文 does, of the reader's own paragraphs, with such a text for each and no model:
//! which of them have their place on the page, and how it looks. `--pages` writes the first pages of a PDF made as PNGs beside it. A translation is kept in `<out>/said.json`, so the same file can be written again after a change to the layout without asking again.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use wisp_core::ai::{Profile, Protocol};
use wisp_core::inplace::{Document, Kind};
use wisp_net::inplace::{Grounds, Job, Outcome, Terms};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (mut files, mut to, mut out, mut both, mut show, mut pages, mut workers) = (vec![], "zh".to_string(), PathBuf::from("."), false, false, false, 6);
    // No address and no model until they are named: a default profile has both, and a file that was only to be laid out
    // would be sent.
    let mut profile = Profile { base_url: String::new(), protocol: Protocol::OpenAI, api_key: String::new(), model: String::new(), ..Profile::default() };
    let (mut usual, mut only_terms, mut facing) = (String::new(), false, false);
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let mut value = || words.next().unwrap_or_default();
        match word.as_str() {
            "--to" => to = value(),
            "--out" => out = value().into(),
            "--both" => both = true,
            "--show" => show = true,
            "--pages" => pages = true,
            "--terms" => only_terms = true,
            "--facing" => facing = true,
            "--workers" => workers = value().parse()?,
            "--base" => profile.base_url = value(),
            "--model" => profile.model = value(),
            "--key" => profile.api_key = value(),
            "--effort" => profile.effort = value(),
            "--usual" => usual = value(),
            "--protocol" => profile.protocol = match value().as_str() { "anthropic" => Protocol::Anthropic, "responses" => Protocol::Responses, _ => Protocol::OpenAI },
            file => files.push(PathBuf::from(file)),
        }
    }
    let auto = to == "auto";
    if !profile.model.is_empty() && profile.base_url.is_empty() { return Err("--model needs --base: nothing is sent to an address that was not named".into()) }
    std::fs::create_dir_all(&out)?;
    let kept = out.join("said.json");
    let mut known: HashMap<String, HashMap<String, String>> = std::fs::read(&kept).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    // The files' terms first, as the window settles them for all it is given at once.
    let (mut terms, mut answered) = (vec![], true);
    if !profile.model.is_empty() {
        let started = Instant::now();
        let read: Vec<Document> = files.iter().filter_map(|path| {
            let kind = Kind::of(path)?;
            Document::read(kind, if kind == Kind::Epub { wisp_core::epub::bytes(path).ok()? } else { std::fs::read(path).ok()? }).ok()
        }).collect();
        // `--to auto`: Chinese into English and the rest into Chinese.
        let other = if auto { "en".to_string() } else { read.iter().find_map(|file| wisp_core::inplace::terms_language(file.language(), &to)).unwrap_or_default().to_string() };
        if !other.is_empty() {
            let asked = Terms::new(&read.iter().collect::<Vec<_>>(), &other, |file| into(file, &to, auto), profile.clone(), &usual);
            answered = asked.settle(&mut terms, &AtomicBool::new(false));
            println!("{} terms from {} texts in {:.1?}", terms.len(), asked.texts.len(), started.elapsed());
            if show { for (zh, other) in &terms { println!("  {zh} | {other}") } }
        }
    }
    if only_terms { return Ok(()) }
    for path in files {
        let started = Instant::now();
        let kind = Kind::of(&path).ok_or("not a file of a kind that is read")?;
        let data = if kind == Kind::Epub { wisp_core::epub::bytes(&path)? } else { std::fs::read(&path)? };
        if facing {
            let marks = wisp_core::pdftext::file_marks(data.clone()).ok_or("the pages could not be read")?;
            let passages = wisp_core::translation::passages(&marks);
            let said: Vec<String> = passages.iter().map(|passage| stand_in(&passage.text, if auto { "zh" } else { &to })).collect();
            if show { for (at, passage) in passages.iter().enumerate() { println!("  [{at} p{}] {}", passage.page, passage.text) } }
            let grounds = Grounds::new(data.clone());
            let made = match wisp_core::inplace::kept_pdf(data, &passages, &|at| Some(said[at].as_str()), both, &|page, rect| grounds.at(page, rect)) { Ok(made) => made, Err(error) => { println!("{}: {error:#}", path.display()); continue } };
            let name = format!("{}.facing{}", path.file_stem().unwrap_or_default().to_string_lossy(), if both { ".both" } else { "" });
            println!("{}: {} paragraphs, {} without a place, {} pages covered, {} set small, in {:.1?}", path.display(), passages.len(), made.unplaced.len(), made.written.covered, made.written.small, started.elapsed());
            for at in &made.unplaced { println!("  no place, page {}: {}", passages[*at].page, passages[*at].text.chars().take(120).collect::<String>()) }
            std::fs::write(out.join(format!("{name}.pdf")), &made.written.bytes)?;
            if pages { wisp_net::pages::draw(made.written.bytes, |_| true, 12, |_, _| 1.6, &mut |at, drawn| std::fs::write(out.join(format!("{name}-{}.png", at + 1)), wisp_net::pages::png(drawn)?).map_err(|error| error.to_string()))?; }
            continue;
        }
        let file = match Document::read(kind, data.clone()) { Ok(file) => file, Err(error) => { println!("{}: {error:#}", path.display()); continue } };
        let to = into(&file, &to, auto);
        let mut job = Job::new(&file, &to, profile.clone(), &usual, workers);
        println!("{}: {} paragraphs, {} to translate, written in {}, read in {:.1?}{}", path.display(), file.units.len(), job.wanted.len(), job.from, started.elapsed(), if file.revised() { ", with revisions" } else { "" });
        (job.terms, job.refused) = (terms.clone(), !answered);
        let started = Instant::now();
        let own = known.entry(format!("{to} {}", profile.model)).or_default();
        let outcome = if profile.model.is_empty() {
            Outcome { said: job.wanted.iter().map(|at| (file.units[*at].text.clone(), stand_in(&file.units[*at].text, &to))).collect(), error: None }
        } else {
            job.run(own.clone(), &AtomicBool::new(false), &|_| ())
        };
        if !profile.model.is_empty() { own.extend(outcome.said.clone()) }
        println!("  {} of {} translated in {:.1?}{}", job.wanted.iter().filter(|at| outcome.said.contains_key(&file.units[**at].text)).count(), job.wanted.len(), started.elapsed(), outcome.error.as_ref().map(|error| format!(", {error}")).unwrap_or_default());
        let table = wisp_core::inplace::directed(&terms, job.from, &to);
        let lacking: Vec<(&str, String, &String)> = job.wanted.iter().filter_map(|at| {
            let (source, said) = (&file.units[*at].text, outcome.said.get(&file.units[*at].text)?);
            let lacks: Vec<String> = table.iter().filter(|term| wisp_core::glossary::lacks_term(source, said, std::slice::from_ref(term))).map(|(a, b)| format!("{a} → {b}")).collect();
            (!lacks.is_empty()).then(|| (source.as_str(), lacks.join(", "), said))
        }).collect();
        if !table.is_empty() { println!("  {} paragraphs do not have a term as the table has it", lacking.len()) }
        for (source, lacks, said) in lacking.iter().filter(|_| show) { println!("  LACKS {lacks}\n      {source}\n      → {said}") }
        if show {
            for (at, unit) in file.units.iter().enumerate() {
                println!("  [{at}{}{}] {}", if unit.heading { " heading" } else { "" }, if unit.skip { " left" } else { "" }, unit.text);
                if let Some(said) = outcome.said.get(&unit.text).filter(|_| job.wanted.contains(&at) && !profile.model.is_empty()) { println!("      → {said}") }
            }
        }
        let started = Instant::now();
        let grounds = Grounds::new(data);
        let wanted: std::collections::HashSet<usize> = job.wanted.iter().copied().collect();
        let written = match file.write(&|at| outcome.said.get(&file.units[at].text).filter(|_| wanted.contains(&at)).cloned(), both, &to, &|page, rect| grounds.at(page, rect)) { Ok(written) => written, Err(error) => { println!("  {error:#}"); continue } };
        let name = format!("{}.{to}{}", path.file_stem().unwrap_or_default().to_string_lossy(), if both { ".both" } else { "" });
        let target = out.join(format!("{name}.{}", path.extension().unwrap_or_default().to_string_lossy()));
        println!("  {} KB written in {:.1?}, {} pages covered, {} paragraphs set small: {}", written.bytes.len() / 1024, started.elapsed(), written.covered, written.small, target.display());
        std::fs::write(&target, &written.bytes)?;
        if pages && kind == Kind::Pdf {
            wisp_net::pages::draw(written.bytes, |_| true, 12, |_, _| 1.6, &mut |at, drawn| std::fs::write(out.join(format!("{name}-{}.png", at + 1)), wisp_net::pages::png(drawn)?).map_err(|error| error.to_string()))?;
        }
        std::fs::write(&kept, serde_json::to_vec_pretty(&known)?)?;
    }
    Ok(())
}

/// The language a file goes into.
fn into(file: &Document, to: &str, auto: bool) -> String {
    if auto { if file.language() == "zh" { "en" } else { "zh" }.into() } else { to.into() }
}

/// A text of the language and about the length a translation would have, with the signs of what it stands for.
fn stand_in(text: &str, to: &str) -> String {
    const ZH: &str = "这是一段用来看版面的文字，长短和真正的译文差不多，里面有标点、数字和 Latin 单词。";
    const EN: &str = "this is some text to look at the layout with, about as long as a translation would be. ";
    let (mut out, mut rest) = (String::new(), text);
    let far = text.chars().any(wisp_core::structure::is_cjk);
    while !rest.is_empty() {
        let sign = rest.find('<').unwrap_or(rest.len());
        let count = rest[..sign].chars().count();
        let (source, length) = if to == "zh" { (ZH, count / if far { 1 } else { 3 }) } else { (EN, count * if far { 3 } else { 1 }) };
        out.extend(source.chars().cycle().take(length));
        let end = rest[sign..].find('>').map_or(rest.len(), |at| sign + at + 1);
        out.push_str(&rest[sign..end]);
        rest = &rest[end..];
    }
    out
}
