//! How does `/linkcites` do on a manuscript of a hundred and more typed citations? Each model is given a
//! manuscript made of a Word file (`import_manuscript`, as the window makes one) whose citations were typed by
//! hand, and asked `/linkcites` the way 助手写 asks it: the request is `ai::chat_request` with the library's tool
//! table and the note of the writing conversation, the model's calls run on a library of its own (`compose::call_with`,
//! every call agreed to), and it goes on until it stops calling tools or reaches the steps a question may take in
//! the window (24, `MAX_CHAT_STEPS`). `--models none` runs no model: the two tools the window's note runs by itself,
//! `import_docx_references` and then `link_citations` (where the build has it).
//!
//!     cargo run -p wisp_net --example linkcites_probe -- --base http://127.0.0.1:3425/v1 --key … --models a,b
//!         --files a.docx,b.docx --truth truth.json [--cache folder] [--steps 24] [--protocol openai] [--out runs.jsonl] [--seed half]
//!
//! What is judged is the manuscript afterwards, section by section, against the typed citations it had before:
//! a citation of the manuscript (`[@Key; …]`) standing where a typed one stood is linked right when its papers are
//! the entries that one named, wrong otherwise; a typed citation still there is left. Which paper an entry is comes
//! from `--truth`, a JSON list of `{n, doi, title}` (the DOIs of the review's own record), not from the engine. The
//! words around the citations are compared too (`words changed`). `--cache` keeps what Crossref answered, so every
//! run reads the same records. `--seed half` has the library hold the works of the list's odd entries before the
//! manuscript comes, so that taking the list in adds some and skips the others, as in a library a person works in.

use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use wisp_core::ai::{self, ChatEvent, Profile, Protocol, Scope};
use wisp_core::cite::{self, Found, Index};
use wisp_core::compose::{self, Asked};
use wisp_core::libraries;
use wisp_core::manuscript::Manuscript;
use wisp_core::model::{Paper, normalize_doi, title_key};
use wisp_core::store::Store;
use wisp_core::tools;

struct Options {
    profile: Profile,
    models: Vec<String>,
    files: Vec<PathBuf>,
    truth: Vec<(usize, String, String)>,
    cache: Option<PathBuf>,
    steps: usize,
    out: Option<PathBuf>,
    /// The library holds the works of the list's odd entries before the manuscript comes: some of what the list cites is
    /// there already, the rest is not, as in a library a person has worked in.
    seed: bool,
}

fn options() -> Result<Options, String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let mut given: BTreeMap<String, String> = BTreeMap::new();
    let mut at = 0;
    while at < words.len() {
        let Some(name) = words[at].strip_prefix("--") else { return Err(format!("unexpected word: {}", words[at])) };
        let value = words.get(at + 1).ok_or(format!("--{name} needs a value"))?;
        given.insert(name.to_string(), value.clone());
        at += 2;
    }
    let take = |name: &str| given.get(name).map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
    let protocol = match take("protocol").as_deref() {
        None | Some("openai") => Protocol::OpenAI,
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        Some(other) => return Err(format!("--protocol is openai, anthropic or responses: {other}")),
    };
    let base_url = take("base").unwrap_or_default();
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| base_url.contains(&format!("//{host}")));
    let profile = Profile { protocol, base_url, api_key: take("key").or_else(|| std::env::var("WISP_PROBE_KEY").ok()).unwrap_or_default(), effort: take("effort").unwrap_or_default(), proxy: take("proxy").unwrap_or_else(|| if local { "direct".into() } else { String::new() }), ..Default::default() };
    let list = |name: &str| take(name).map(|value| value.split(',').map(|one| one.trim().to_string()).filter(|one| !one.is_empty()).collect::<Vec<_>>()).unwrap_or_default();
    let truth: Value = serde_json::from_str(&std::fs::read_to_string(take("truth").ok_or("--truth is a JSON list of {n, doi, title}")?).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let truth = truth.as_array().into_iter().flatten().map(|one| (one["n"].as_u64().unwrap_or(0) as usize, normalize_doi(one["doi"].as_str().unwrap_or("")), title_key(one["title"].as_str().unwrap_or("")))).collect();
    Ok(Options {
        profile,
        models: list("models"),
        files: list("files").into_iter().map(PathBuf::from).collect(),
        truth,
        cache: take("cache").map(PathBuf::from),
        steps: take("steps").and_then(|steps| steps.parse().ok()).unwrap_or(24),
        out: take("out").map(PathBuf::from),
        seed: take("seed").as_deref() == Some("half"),
    })
}

fn said(error: impl std::fmt::Display) -> String {
    format!("{error:#}")
}

/// The network, through a folder that keeps what it answered.
fn fetched(cache: Option<&Path>, url: &str) -> Result<String, String> {
    let Some(cache) = cache else { return wisp_net::get_text(url) };
    let name = format!("{:016x}.txt", url.bytes().fold(0xcbf29ce484222325u64, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x100000001b3)));
    let path = cache.join(name);
    if let Ok(kept) = std::fs::read_to_string(&path) { return Ok(kept) }
    let body = wisp_net::get_text(url)?;
    std::fs::create_dir_all(cache).ok();
    std::fs::write(&path, &body).ok();
    Ok(body)
}

/// The numbers a typed citation names, its range written out: `1, 4–6` is 1, 4, 5, 6.
fn numbers(text: &str) -> Option<Vec<usize>> {
    let mut out = vec![];
    for part in text.split([',', ';']) {
        let part = part.trim();
        if part.is_empty() { return None }
        match part.split_once(['–', '-', '—']) {
            Some((from, to)) => {
                let (from, to): (usize, usize) = (from.trim().parse().ok()?, to.trim().parse().ok()?);
                if to < from || to - from > 200 { return None }
                out.extend(from..=to);
            }
            None => out.push(part.parse().ok()?),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A citation in a section's text, in the order they stand: typed (the numbers it names), or the manuscript's (the
/// entries its papers are, `None` for a paper that is no entry of the list).
#[derive(Clone, Debug, PartialEq)]
enum Item {
    Typed(Vec<usize>),
    Linked(Vec<Option<usize>>),
}

/// The typed citations of a text with where they stand: `[3]`, `\[3]`, `[2, 4–6]`, `^7^`, `^1,3–5^`.
fn typed(text: &str) -> Vec<(std::ops::Range<usize>, Vec<usize>)> {
    let mut out = vec![];
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < text.len() {
        let open = bytes[at];
        if open == b'[' || open == b'^' {
            let close = if open == b'[' { ']' } else { '^' };
            if let Some(end) = text[at + 1..].find(close) {
                let inner = &text[at + 1..at + 1 + end];
                if inner.len() <= 60 && let Some(found) = numbers(inner) {
                    out.push((at..at + 2 + end, found));
                    at += 2 + end;
                    continue;
                }
            }
        }
        at += text[at..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// The entry of the list a paper is, by the review's own record.
fn entry_of(paper: &Paper, truth: &[(usize, String, String)]) -> Option<usize> {
    let doi = normalize_doi(&paper.doi);
    if !doi.is_empty() && let Some((n, ..)) = truth.iter().find(|(_, known, _)| *known == doi) { return Some(*n) }
    let title = title_key(&paper.title);
    // A short title (`Making RISC`) is only its own.
    if title.chars().count() < 12 { return truth.iter().find(|(_, _, known)| *known == title).map(|(n, ..)| *n) }
    truth.iter().find(|(_, _, known)| known.chars().count() >= 12 && (*known == title || known.contains(&title) || title.contains(known.as_str()))).map(|(n, ..)| *n)
}

/// A section's citations in order, and its words without them.
fn items(text: &str, index: &Index, papers: &[Paper], truth: &[(usize, String, String)]) -> (Vec<Item>, String) {
    let mut found: Vec<(std::ops::Range<usize>, Item)> = typed(text).into_iter().map(|(range, numbers)| (range, Item::Typed(numbers))).collect();
    let mut groups: Vec<(std::ops::Range<usize>, Vec<Option<usize>>)> = vec![];
    for cited in cite::find(text, index).into_iter().filter(|cited| !cited.old) {
        let entry = match &cited.found {
            Found::Paper(id) => papers.iter().find(|paper| paper.id == *id).and_then(|paper| {
                let entry = entry_of(paper, truth);
                if entry.is_none() && std::env::var_os("WISP_PROBE_TRACE").is_some() { eprintln!("no entry of the truth is {:?} ({}, {:?}, {})", paper.title, paper.authors, paper.year, paper.doi) }
                entry
            }),
            _ => None,
        };
        match groups.iter_mut().find(|(group, _)| *group == cited.group) {
            Some((_, entries)) => entries.push(entry),
            None => groups.push((cited.group.clone(), vec![entry])),
        }
    }
    found.extend(groups.into_iter().map(|(range, entries)| (range, Item::Linked(entries))));
    found.sort_by_key(|(range, _)| range.start);
    let mut words = String::new();
    let mut at = 0;
    for (range, _) in &found {
        if range.start < at { continue }
        words.push_str(&text[at..range.start]);
        words.push(' ');
        at = range.end;
    }
    words.push_str(&text[at..]);
    let words: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
    // A citation that stood glued to a word stands after a space now: the same words.
    (found.into_iter().map(|(_, item)| item).collect(), words.replace(" .", ".").replace(" ,", ",").replace(" ;", ";").replace(" )", ")"))
}

#[derive(Default, Debug)]
struct Judged {
    before: usize,
    right: usize,
    wrong: usize,
    left: usize,
    /// Sections whose citations no longer stand one for one where they stood: judged as a bag.
    unaligned: usize,
    /// Sections whose words other than citations are not what they were.
    words: usize,
}

fn judge(before: &Manuscript, after: &Manuscript, store: &Store, truth: &[(usize, String, String)]) -> Judged {
    let papers = store.papers_with_inbox().unwrap_or_default();
    let (trash, kept) = (store.list_trash().unwrap_or_default(), store.cite_keys().unwrap_or_default());
    let index = Index::new(&papers, trash.iter().map(|entry| &entry.paper), &kept);
    let mut out = Judged::default();
    for section in &before.sections {
        if section.name.trim().eq_ignore_ascii_case("references") || section.name.trim() == "参考文献" { continue }
        let Some(now) = after.sections.iter().find(|one| one.id == section.id) else { continue };
        let (was, words_was) = items(&section.body, &index, &papers, truth);
        let (is, words_is) = items(&now.body, &index, &papers, truth);
        // Citations the manuscript had of its own before (a file of fields: the import linked them) are no part of it.
        let mut had: Vec<Vec<Option<usize>>> = was.iter().filter_map(|item| if let Item::Linked(entries) = item { Some(entries.clone()) } else { None }).collect();
        let is: Vec<Item> = is.into_iter().filter(|item| match item {
            Item::Linked(entries) => match had.iter().position(|one| one == entries) {
                Some(at) => { had.remove(at); false }
                None => true,
            },
            Item::Typed(_) => true,
        }).collect();
        let was: Vec<Vec<usize>> = was.into_iter().filter_map(|item| if let Item::Typed(numbers) = item { Some(numbers) } else { None }).collect();
        out.before += was.len();
        if words_was != words_is { out.words += 1 }
        let linked = |entries: &[Option<usize>], numbers: &[usize]| {
            let mut entries: Vec<Option<usize>> = entries.to_vec();
            entries.sort();
            // An entry of the list that is another's paper once more (the same DOI) is that one.
            let same = |n: usize| truth.iter().find(|(m, doi, _)| *m == n && !doi.is_empty()).and_then(|(_, doi, _)| truth.iter().find(|(_, other, _)| other == doi)).map_or(n, |(first, ..)| *first);
            let mut numbers: Vec<Option<usize>> = numbers.iter().copied().map(|n| Some(same(n))).collect();
            numbers.sort();
            numbers.dedup();
            entries == numbers
        };
        if was.len() == is.len() {
            for (numbers, item) in was.iter().zip(&is) {
                match item {
                    Item::Typed(_) => {
                        if std::env::var_os("WISP_PROBE_TRACE").is_some() { eprintln!("left in {}: typed {numbers:?}", section.name) }
                        out.left += 1
                    }
                    Item::Linked(entries) if linked(entries, numbers) => out.right += 1,
                    Item::Linked(entries) => {
                        if std::env::var_os("WISP_PROBE_TRACE").is_some() { eprintln!("wrong in {}: typed {numbers:?}, linked to entries {entries:?}", section.name) }
                        out.wrong += 1
                    }
                }
            }
        } else {
            out.unaligned += 1;
            let mut open = was.clone();
            for item in &is {
                match item {
                    Item::Typed(numbers) => {
                        out.left += 1;
                        if let Some(at) = open.iter().position(|one| one == numbers) { open.remove(at); }
                    }
                    Item::Linked(entries) => match open.iter().position(|numbers| linked(entries, numbers)) {
                        Some(at) => {
                            open.remove(at);
                            out.right += 1;
                        }
                        None => {
                            if std::env::var_os("WISP_PROBE_TRACE").is_some() { eprintln!("wrong in {}: linked to entries {entries:?}", section.name) }
                            out.wrong += 1
                        }
                    },
                }
            }
        }
    }
    out
}

struct Run {
    model: String,
    file: String,
    steps: usize,
    finished: bool,
    seconds: f32,
    used: (usize, usize),
    called: BTreeMap<String, usize>,
    judged: Judged,
    answer: String,
    error: String,
    /// The byte size of every tool result, by tool.
    results: BTreeMap<String, usize>,
}

fn run(options: &Options, model: &str, file: &Path, root: &Path) -> Run {
    let started = Instant::now();
    let mut run = Run { model: model.to_string(), file: file.file_name().unwrap_or_default().to_string_lossy().to_string(), steps: 0, finished: false, seconds: 0., used: (0, 0), called: BTreeMap::new(), judged: Judged::default(), answer: String::new(), error: String::new(), results: BTreeMap::new() };
    if let Err(error) = talk(options, model, file, root, &mut run) { run.error = error }
    run.seconds = started.elapsed().as_secs_f32();
    std::fs::remove_dir_all(root).ok();
    run
}

fn talk(options: &Options, model: &str, file: &Path, root: &Path, run: &mut Run) -> Result<(), String> {
    let info = libraries::create(root, "AGO", "植物 AGO 蛋白", "blue").map_err(said)?;
    let mut store = Store::open(&info.dir).map_err(said)?;
    let cache = options.cache.clone();
    let fetch = move |url: &str| fetched(cache.as_deref(), url);
    let download = |_: &str| -> Result<Vec<u8>, String> { Err("这次探测不下载文件。".into()) };
    let made = compose::call_with(&mut store, &info, "import_manuscript", &json!({"path": file}), &[], &fetch, &download, tools::Reach::default())?;
    let manuscript_id = made["manuscript"]["id"].as_str().ok_or("no manuscript")?.to_string();
    let before = store.manuscript(&manuscript_id).map_err(said)?.ok_or("the manuscript was not made")?;
    if options.seed {
        let bytes = std::fs::read(file).map_err(said)?;
        let inspected = wisp_core::restyle::inspect(&bytes, &[], &[], Some(&fetch)).map_err(said)?;
        let papers: Vec<Paper> = wisp_core::restyle::works(&inspected, Some(&fetch), &[]).into_iter().filter(|work| work.n % 2 == 1).filter_map(|work| work.paper).collect();
        store.import_papers(papers).map_err(said)?;
    }
    let count = |run: &mut Run, name: &str, result: &Result<Value, String>| {
        *run.called.entry(name.to_string()).or_default() += 1;
        *run.results.entry(name.to_string()).or_default() += result.as_ref().map_or_else(String::len, |value| tools::output_text(value).len());
    };
    if model == "none" {
        // What the window's note runs by itself.
        let kept = store.manuscript_source(&manuscript_id).map_err(said)?.map(|source| store.source_file(&source)).ok_or("no kept file")?;
        let imported = compose::call_with(&mut store, &info, "import_docx_references", &json!({"path": kept}), &[], &fetch, &download, tools::Reach::default());
        count(run, "import_docx_references", &imported);
        imported?;
        if tools::catalog().iter().any(|tool| tool.name == "link_citations") {
            let linked = compose::call_with(&mut store, &info, "link_citations", &json!({"manuscript": manuscript_id}), &[], &fetch, &download, tools::Reach::default());
            count(run, "link_citations", &linked);
            run.answer = linked.map(|value| tools::output_text(&value))?;
        }
        run.finished = true;
    } else {
        let papers = store.list_papers().map_err(said)?;
        let profile = Profile { model: model.to_string(), ..options.profile.clone() };
        let protocol = profile.protocol;
        let ask = ai::expand_slash(&format!("/{}", ai::LINK_CITES));
        let mut ctx = ai::build_context_with(&info.name, &info.topic, &papers.iter().collect::<Vec<_>>(), &store.list_fields().map_err(said)?, &BTreeMap::new(), &[], &Scope::Library, &ask, &[], 0, &wisp_core::compact::budget(&profile));
        ctx.add_sources(&papers);
        let showing = before.sections.iter().find(|section| !section.body.is_empty()).map_or(String::new(), |section| section.id.clone());
        let asked = format!("{ask}\n\n{}", compose::note(&Asked { manuscript: &before, showing: &showing, quoted: false, beside: None }));
        let mut wire = vec![ai::user_message_with(protocol, &asked, &[])];
        let catalog = tools::library_catalog();
        let mut table = ai::Table::default();
        while run.steps < options.steps {
            run.steps += 1;
            let (events, heard) = async_channel::unbounded();
            let offered = tools::table(&catalog, &["writing", "citing"], &serde_json::to_string(&wire).unwrap_or_default());
            if run.steps == 1 { table.offer(&offered, &[]) } else { table.add(&offered) }
            wisp_net::stream_chat(ai::chat_request_with(&profile, &ctx, &wire, &[], table.tools())?, protocol, events);
            let mut turn = None;
            while let Ok(event) = heard.try_recv() {
                match event {
                    ChatEvent::Done(done) => turn = Some(done),
                    ChatEvent::Used(used) => run.used = (run.used.0 + used.input, run.used.1 + used.output),
                    ChatEvent::Error(error) => return Err(error),
                    ChatEvent::Text(text) => run.answer.push_str(&text),
                    ChatEvent::Retrying(..) => {}
                }
            }
            let turn = turn.ok_or("the stream ended without a turn")?;
            wire.extend(turn.wire());
            if turn.calls.is_empty() {
                run.finished = true;
                break;
            }
            if !turn.runnable() { return Err(format!("the answer was cut off: {}", turn.stop)) }
            let mut results = vec![];
            for call in turn.calls {
                let ended = call.args.clone().and_then(|mut args| {
                    ai::resolve_labels(&mut args, &ctx.sources);
                    if call.name == tools::MORE { return tools::bring(&catalog, &args) }
                    let composes = tools::MANUSCRIPT.contains(&call.name.as_str()) || ["read_manuscript", "comment_manuscript", "link_citations"].contains(&call.name.as_str());
                    if composes && args.is_object() && args["manuscript"].as_str().is_none_or(|named| named.trim().is_empty()) { args["manuscript"] = json!(manuscript_id) }
                    compose::call_with(&mut store, &info, &call.name, &args, &ctx.sources, &fetch, &download, tools::Reach::default())
                });
                count(run, &call.name, &ended);
                results.push(match ended {
                    Ok(value) => (call.id, tools::output_text(&value), false),
                    Err(error) => (call.id, error, true),
                });
            }
            wire.extend(ai::tool_results(protocol, &results));
        }
    }
    let after = store.manuscript(&manuscript_id).map_err(said)?.ok_or("the manuscript is gone")?;
    run.judged = judge(&before, &after, &store, &options.truth);
    Ok(())
}

/// Tool and field names an answer to the person should not have in it.
fn named_tools(answer: &str) -> Vec<&'static str> {
    ["import_docx_references", "read_docx_citations", "edit_section", "link_citations", "list_papers", "paperId", "existingId", "checkAgainst", "unresolved"].into_iter().filter(|name| answer.contains(name)).collect()
}

fn main() {
    let options = match options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n\nlinkcites_probe --base <address> --models <a,b|none> --files <a.docx,b.docx> --truth <truth.json> [--key <key>] [--cache <folder>] [--steps 24] [--out <runs.jsonl>]");
            std::process::exit(2);
        }
    };
    let folder = std::env::temp_dir().join(format!("wisp-linkcites-probe-{}", std::process::id()));
    let mut jobs = VecDeque::new();
    for model in &options.models {
        for file in &options.files { jobs.push_back((model.clone(), file.clone(), folder.join(jobs.len().to_string()))) }
    }
    let total = jobs.len();
    let (jobs, done) = (Mutex::new(jobs), Mutex::new(Vec::<Run>::new()));
    std::thread::scope(|scope| {
        for _ in 0..total.min(4) {
            scope.spawn(|| {
                while let Some((model, file, root)) = jobs.lock().ok().and_then(|mut jobs| jobs.pop_front()) {
                    let run = run(&options, &model, &file, &root);
                    eprintln!("  {:<28} {:<22} {} 步 {:.0} 秒 {}", run.model, run.file, run.steps, run.seconds, run.error);
                    if let Ok(mut done) = done.lock() { done.push(run) }
                }
            });
        }
    });
    std::fs::remove_dir_all(&folder).ok();
    let mut done = done.into_inner().unwrap_or_default();
    done.sort_by(|a, b| (&a.model, &a.file).cmp(&(&b.model, &b.file)));
    if let Some(path) = &options.out {
        let lines: Vec<String> = done.iter().map(|run| json!({"model": run.model, "file": run.file, "steps": run.steps, "finished": run.finished, "seconds": run.seconds, "tokens": [run.used.0, run.used.1], "called": run.called, "resultBytes": run.results, "judged": format!("{:?}", run.judged), "answer": run.answer, "error": run.error}).to_string()).collect();
        std::fs::write(path, lines.join("\n") + "\n").ok();
    }
    println!("| 模型 | 文件 | 步数 | 在 24 步内答完 | 工具调用 | 引用 | 链对 | 链错 | 未动 | 词句被改的节 | 回答里的工具名 | 输入/输出 tokens | 秒 |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for run in &done {
        let calls: Vec<String> = run.called.iter().map(|(name, n)| format!("{name}×{n}")).collect();
        let judged = &run.judged;
        let named = named_tools(&run.answer);
        println!("| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}/{} | {:.0} |", run.model, run.file, run.steps, if !run.error.is_empty() { format!("出错：{}", run.error.chars().take(60).collect::<String>()) } else if run.finished { "是".into() } else { "否".into() }, calls.join(" "), judged.before, judged.right, judged.wrong, judged.left, judged.words, if named.is_empty() { "—".into() } else { named.join(" ") }, run.used.0, run.used.1, run.seconds);
    }
}
