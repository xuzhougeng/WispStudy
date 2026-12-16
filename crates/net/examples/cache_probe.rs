//! How much of a conversation's request does a service read from its cache? A model is asked three things of a
//! made-up library the way the window's assistant asks them: the request is `ai::chat_request_with` with a tool
//! table, the model's calls run on a library in a temporary folder (`tools::call_in_with`, without the network),
//! and every request's tokens are printed as the service counted them (`usage::Usage`): what it read, how much
//! of that from its cache, what it had to read anew.
//!
//!     cargo run -p wisp_net --example cache_probe -- --base http://127.0.0.1:3425/v1 --model deepseek/deepseek-flash
//!         [--protocol openai|anthropic|responses] [--key …] [--tools window|full|reading|none|shift|drop] [--pause 0]
//!         [--drop web_search] [--effort off] [--steps 4] [--warm] [--group] [--memory instructions|after] [--screening]
//!
//! `--tools`: `window` (the default) is the table a conversation inside a library is given: the tools of no group,
//! `more_tools`, and those of a group once the conversation names them (`tools::table`), added at the end as the window
//! adds them (`ai::Table`); `full` is every tool of a library's conversation, as the window sent them before there were groups, `reading` only the tools that read papers
//! (`tools::ACROSS`), `none` no tool at all (what the rest of the request weighs), `shift` the full table
//! with one more tool after it from the fourth request on, as when a connector comes up in the middle of a
//! conversation, and `drop` the full table without one tool (`--drop`, `web_search` unless told) from the fourth request on, as
//! when its engine is switched off in the middle of one. Every run starts with words of its own at the head of the instructions and of the first tool,
//! so nothing an earlier run left in the service's cache is counted; `--warm` leaves them out. `--group` asks three
//! things more, each of which needs a tool of a group without naming it (`GROUP_ASKS`): in the window's table the model
//! is to ask `more_tools` for the group, and the last lines say whether it called the tool. `--pause` waits
//! that many seconds between requests: a service may need a moment before what it just read can be read from
//! its cache. Nothing of a real library is read or sent.
//!
//! The columns: `input`, `cached`, `missed` and `output` are the service's counts; `est.all` is this project's
//! own estimate of the whole request (`compact::tokens`) and `est.tools` of its `tools`.
//!
//! `--memory instructions|after` asks something else: where the person's memories (`memory::snapshot`) go in a
//! request. Three conversations of one question each are begun about one paper read in full (its ten pages are the
//! documents), each with its context built anew as the window builds it, with the window's tool table: the first with
//! one memory, the second with a second memory made since, the third with the same two (what a conversation after
//! another reads when nothing changed). `instructions` puts the memories at the end of the instructions, before the
//! documents; `after` where the window puts them, after the documents (`ai::Context::memory`). What matters is how much
//! of the second conversation's request the service read from its cache.
//!
//! `--screening` asks what 筛选 and 提取 ask, one paper a request (`ai::screen_prompt`, `extract::prompt`): the four
//! papers with their abstracts, then with a full text of ten pages each, screened, screened again under another goal,
//! asked for two fields and for a third one added. What matters is how much of every step after the first the service
//! read from its cache: the paper does not change, what is asked of it does (`ai::about_paper`).

use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use wisp_core::ai::{self, ChatEvent, Profile, Protocol, Scope};
use wisp_core::compact;
use wisp_core::connector;
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::model::Paper;
use wisp_core::store::Store;
use wisp_core::tools;
use wisp_core::usage::Usage;

/// What is asked, one question after the other in one conversation. Each names the tool to use, so that the
/// requests of two runs are as alike as a model allows.
const ASKS: [&str; 3] = [
    "这个文献库里有几篇文献？用 list_papers 查一下，只回答篇数。",
    "用 get_paper 读讲 belzutifan 的那一篇，用一句话说它的结论。",
    "用 search_fulltext 检索 hypoxia，用一句话告诉我有没有命中。",
];
/// What `--group` asks after them, and the tool that answers it.
const GROUP_ASKS: [(&str, &str); 3] = [
    ("这个文献库保存了哪些检索式？只回答有几条。", "list_searches"),
    ("有哪些引用格式可以用？只回答有几种。", "list_cite_styles"),
    ("讲 belzutifan 的那一篇，我想把它的笔记和问答导出成 Markdown：先给我预览一下草稿，不要保存。只回答草稿有多少字。", "prepare_note"),
];

/// The request from which `shift` has one more tool and `drop` one less.
const SHIFT_AT: usize = 4;

#[derive(Clone, Copy, PartialEq)]
enum Table {
    Window,
    Full,
    Reading,
    None,
    Shift,
    Drop,
}

/// Where `--memory` puts the memories.
#[derive(Clone, Copy, PartialEq)]
enum Memory {
    Instructions,
    After,
}

struct Options {
    profile: Profile,
    memory: Option<Memory>,
    screening: bool,
    table: Table,
    pause: u64,
    /// The tool `drop` takes out.
    dropped: String,
    steps: usize,
    warm: bool,
    group: bool,
}

fn options() -> Result<Options, String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let take = |name: &str| words.iter().position(|word| word == &format!("--{name}")).and_then(|at| words.get(at + 1)).cloned();
    let number = |name: &str, default: u64| take(name).map_or(Ok(default), |value| value.parse::<u64>().map_err(|_| format!("--{name} is a number: {value}")));
    let protocol = match take("protocol").as_deref() {
        None | Some("openai") => Protocol::OpenAI,
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        Some(other) => return Err(format!("--protocol is openai, anthropic or responses: {other}")),
    };
    let table = match take("tools").as_deref() {
        None | Some("window") => Table::Window,
        Some("full") => Table::Full,
        Some("reading") => Table::Reading,
        Some("none") => Table::None,
        Some("shift") => Table::Shift,
        Some("drop") => Table::Drop,
        Some(other) => return Err(format!("--tools is window, full, reading, none, shift or drop: {other}")),
    };
    let memory = match take("memory").as_deref() {
        None => None,
        Some("instructions") => Some(Memory::Instructions),
        Some("after") => Some(Memory::After),
        Some(other) => return Err(format!("--memory is instructions or after: {other}")),
    };
    let base_url = take("base").ok_or("--base is the service's address, e.g. http://127.0.0.1:3425/v1")?;
    let model = take("model").ok_or("--model is the model's name")?;
    // A service on this machine is not reached through the proxy the environment names for the others, and asks for no key.
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| base_url.contains(&format!("//{host}")));
    let api_key = take("key").or_else(|| std::env::var("WISP_PROBE_KEY").ok()).unwrap_or_else(|| if local { "local".into() } else { String::new() });
    let profile = Profile { protocol, base_url, model, api_key, effort: take("effort").unwrap_or_default(), proxy: take("proxy").unwrap_or_else(|| if local { "direct".into() } else { String::new() }), ..Default::default() };
    Ok(Options { profile, memory, screening: words.iter().any(|word| word == "--screening"), table, dropped: take("drop").unwrap_or_else(|| "web_search".into()), pause: number("pause", 0)?, steps: number("steps", 4)? as usize, warm: words.iter().any(|word| word == "--warm"), group: words.iter().any(|word| word == "--group") })
}

/// An error of the engine as a sentence, its causes with it.
fn said(error: impl std::fmt::Display) -> String {
    format!("{error:#}")
}

/// A library of four papers, records and abstracts only.
fn seed(root: &Path) -> Result<(LibraryInfo, Store), String> {
    let info = libraries::create(root, "HIF 通路", "低氧诱导因子与肿瘤", "blue").map_err(said)?;
    let mut store = Store::open(&info.dir).map_err(said)?;
    for (title, authors, year, journal, about) in [
        ("Hypoxia-inducible factors in physiology and medicine", "Semenza, Gregg L.", 2012, "Cell", "Hypoxia-inducible factors direct the transcriptional response of cells to reduced oxygen availability."),
        ("Oxygen sensing by metazoans: the central role of the HIF hydroxylase pathway", "Kaelin, William G.; Ratcliffe, Peter J.", 2008, "Molecular Cell", "Prolyl hydroxylation marks HIF-alpha for recognition by VHL, ubiquitination and proteasomal degradation when oxygen is available."),
        ("HIF1α and HIF2α: sibling rivalry in hypoxic tumour growth and progression", "Keith, Brian; Johnson, Randall S.; Simon, M. Celeste", 2012, "Nature Reviews Cancer", "HIF-1α and HIF-2α have distinct and sometimes opposing roles in tumour growth; HIF-2α drives clear cell renal carcinoma."),
        ("Belzutifan for renal cell carcinoma in von Hippel-Lindau disease", "Jonasch, Eric; Donskov, Frede", 2021, "New England Journal of Medicine", "The HIF-2α inhibitor belzutifan produced durable responses in renal cell carcinoma associated with VHL disease."),
    ] {
        store.add_paper(Paper { title: title.into(), authors: authors.into(), year: Some(year), journal: journal.into(), abstract_text: about.into(), ..Default::default() }).map_err(said)?;
    }
    Ok((info, store))
}

fn probe(options: &Options, root: &Path) -> Result<(), String> {
    let (info, mut store) = seed(root)?;
    let papers = store.list_papers().map_err(said)?;
    let (profile, protocol) = (&options.profile, options.profile.protocol);
    // Built once, with the first question, as the window does: the follow-ups send the same instructions and documents.
    let mut ctx = ai::build_context(&info.name, &info.topic, &papers.iter().collect::<Vec<_>>(), &store.list_fields().map_err(said)?, &BTreeMap::new(), &[], &Scope::Library, ASKS[0], &[]);
    ctx.add_sources(&papers);
    let mut catalog = match options.table {
        Table::Window | Table::Full | Table::Shift | Table::Drop => tools::library_catalog(),
        Table::Reading => tools::library_catalog().into_iter().filter(|tool| tools::ACROSS.contains(&tool.name)).collect(),
        Table::None => vec![],
    };
    if !options.warm {
        let mark = format!("（探测 {}-{}）", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
        ctx.instructions = format!("{mark}\n{}", ctx.instructions);
        // The first tool sent: in the window's table, the first of no group.
        let first = if options.table == Table::Window { catalog.iter_mut().find(|tool| tools::group_of(tool.name).is_none()) } else { catalog.first_mut() };
        if let Some(first) = first { first.description = Box::leak(format!("{mark}{}", first.description).into_boxed_str()) }
    }
    let late = [connector::Tool { name: "notes__search".into(), tool: "search".into(), description: "在用户的笔记应用里按关键词查找笔记，返回标题和摘要。".into(), input_schema: json!({"type": "object", "properties": {"query": {"type": "string", "description": "关键词"}}, "required": ["query"]}), read_only: true, pictures: None }];
    let (offline, nothing) = (|_: &str| -> Result<String, String> { Err("这次探测不联网。".into()) }, |_: &str| -> Result<Vec<u8>, String> { Err("这次探测不联网。".into()) });
    println!("{:>3} {:>3} {:>5} {:>8} {:>8} {:>8} {:>6} {:>7}  {:>9} {:>9}  calls", "#", "ask", "tools", "input", "cached", "missed", "hit", "output", "est.all", "est.tools");
    let (mut wire, mut sent, mut all, mut later) = (vec![], 0, Usage::default(), Usage::default());
    // The window's table: what the conversation has named comes in at the end (`tools::table`, `ai::Table`).
    let mut window = ai::Table::default();
    let asks: Vec<&str> = ASKS.iter().copied().chain(GROUP_ASKS.iter().map(|(ask, _)| *ask).filter(|_| options.group)).collect();
    let mut called: Vec<String> = vec![];
    for (at, ask) in asks.iter().enumerate() {
        wire.push(ai::user_message_with(protocol, ask, &[]));
        for step in 0..options.steps {
            if sent > 0 && options.pause > 0 { std::thread::sleep(std::time::Duration::from_secs(options.pause)) }
            sent += 1;
            if options.table == Table::Drop && sent == SHIFT_AT { catalog.retain(|tool| tool.name != options.dropped) }
            let more: &[connector::Tool] = if options.table == Table::Shift && sent >= SHIFT_AT { &late } else { &[] };
            let request = if options.table == Table::Window {
                let offered = tools::table(&catalog, &[], &serde_json::to_string(&wire).unwrap_or_default());
                if step == 0 { window.offer(&offered, &[]) } else { window.add(&offered) }
                ai::chat_request_with(profile, &ctx, &wire, &[], window.tools())?
            } else {
                ai::chat_request_with(profile, &ctx, &wire, &catalog, more)?
            };
            let listed = request.body.get("tools").and_then(|tools| tools.as_array()).map_or(0, Vec::len);
            let (whole, table) = (compact::tokens(&request.body), request.body.get("tools").map_or(0, compact::tokens));
            let (events, heard) = async_channel::unbounded();
            wisp_net::stream_chat(request, protocol, events);
            let (mut turn, mut used) = (None, None);
            while let Ok(event) = heard.try_recv() {
                match event {
                    ChatEvent::Done(done) => turn = Some(done),
                    // A step asked for again reads all of itself from the cache: the first count is the step's.
                    ChatEvent::Used(counted) => used = used.or(Some(counted)),
                    ChatEvent::Error(error) => return Err(error),
                    ChatEvent::Retrying(_, why) => println!("    (asked again: {why})"),
                    ChatEvent::Text(_) => {}
                }
            }
            let turn = turn.ok_or("the stream ended without a turn")?;
            let used = used.ok_or("the service did not say what the request used")?;
            let names: Vec<&str> = turn.calls.iter().map(|call| call.name.as_str()).collect();
            if at >= ASKS.len() { called.extend(names.iter().map(|name| format!("{}:{name}", at - ASKS.len()))) }
            let hit = match used.cached { Some(cached) if used.input > 0 => format!("{:.0}%", cached as f64 * 100. / used.input as f64), _ => "?".into() };
            println!("{sent:>3} {:>3} {:>5} {:>8} {:>8} {:>8} {hit:>6} {:>7}  {whole:>9} {table:>9}  {}", at + 1, listed, used.input, used.cached.map_or("?".into(), |cached| cached.to_string()), used.missed(), used.output, names.join(","));
            all.add(&used);
            if sent > 1 { later.add(&used) }
            wire.extend(turn.wire());
            if turn.calls.is_empty() { break }
            if !turn.runnable() { return Err(format!("the answer was cut off: {}", turn.stop)) }
            let mut results = vec![];
            for call in turn.calls {
                let ended = call.args.clone().and_then(|mut args| {
                    // As the window does: a paper may be named by its label.
                    ai::resolve_labels(&mut args, &ctx.sources);
                    if call.name.contains("__") { return Err("这个连接器在探测里不可用。".into()) }
                    if call.name == tools::MORE { return tools::bring(&catalog, &args) }
                    tools::call_in_with(&mut store, &info, &call.name, &args, &offline, &nothing, tools::Reach::default())
                });
                results.push(match ended {
                    Ok(value) => (call.id, tools::output_text(&value), false),
                    Err(error) => (call.id, error, true),
                });
            }
            wire.extend(ai::tool_results(protocol, &results));
        }
    }
    let share = |used: &Usage| if used.input == 0 { 0. } else { used.cached.unwrap_or(0) as f64 * 100. / used.input as f64 };
    println!("\nall {sent} requests: read {}, from the cache {} ({:.0}%), anew {}", all.input, all.cached.unwrap_or(0), share(&all), all.missed());
    println!("after the first:  read {}, from the cache {} ({:.0}%), anew {}", later.input, later.cached.unwrap_or(0), share(&later), later.missed());
    for (at, (ask, tool)) in GROUP_ASKS.iter().enumerate().filter(|_| options.group) {
        println!("{tool}: {} ({ask})", if called.contains(&format!("{at}:{tool}")) { "called" } else { "NOT called" });
    }
    Ok(())
}

/// One request sent, and what the service said it read.
fn send(request: wisp_core::ai::HttpRequest, protocol: Protocol) -> Result<Usage, String> {
    let (events, heard) = async_channel::unbounded();
    wisp_net::stream_chat(request, protocol, events);
    let mut used = None;
    while let Ok(event) = heard.try_recv() {
        match event {
            ChatEvent::Used(counted) => used = Some(counted),
            ChatEvent::Error(error) => return Err(error),
            ChatEvent::Done(_) | ChatEvent::Text(_) | ChatEvent::Retrying(..) => {}
        }
    }
    used.ok_or_else(|| "the service did not say what the request used".to_string())
}

/// Ten pages of a made-up full text, each its own words, so that what is read is about as long as a paper is.
fn ten_pages(title: &str) -> Vec<String> {
    (1..=10).map(|n| (1..=14).map(|k| format!("Page {n}, paragraph {k} of {title}: in the cohort of patients with von Hippel-Lindau disease, belzutifan at 120 mg daily was associated with responses in renal cell carcinoma ({n}.{k}), with anaemia and fatigue as the most frequent adverse events and a median follow-up of {} months.", 20 + n + k)).collect::<Vec<_>>().join("\n")).collect()
}

/// `--screening`: the papers of the made-up library screened, screened under another goal, and asked for fields
/// (see the head of the file).
fn screening_probe(options: &Options, root: &Path) -> Result<(), String> {
    let (info, store) = seed(root)?;
    let profile = &options.profile;
    let mut papers = store.list_papers().map_err(said)?;
    let field = |name: &str, hint: &str| wisp_core::model::FieldDef { id: name.into(), name: name.into(), hint: hint.into(), ..Default::default() };
    let fields = [field("疾病", "研究的是哪种病"), field("药物", "用的是哪种药"), field("随访时间", "中位随访多少个月")];
    let goals = ["收 HIF 通路与肿瘤的研究，综述也收。", "只收在病人身上做的临床研究；综述和只在细胞、动物上做的不收。"];
    println!("{:<34} {:>8} {:>8} {:>8} {:>6}", "four papers, one request each", "input", "cached", "missed", "hit");
    for (n, whole) in [false, true].into_iter().enumerate() {
        // A mark at the head of every paper, so that nothing an earlier run or the other half left is counted.
        let mark = format!("{n}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
        for paper in &mut papers { paper.title = format!("（探测 {mark}）{}", paper.title.rsplit('）').next().unwrap_or("")) }
        for (at, step) in ["screened", "another goal", "two fields", "a third field added"].into_iter().enumerate() {
            if at > 0 && options.pause > 0 { std::thread::sleep(std::time::Duration::from_secs(options.pause)) }
            let mut all = Usage::default();
            for paper in &papers {
                let pages = whole.then(|| ten_pages(&paper.title));
                let (system, prompt, _) = if at < 2 { ai::screen_prompt(&info.topic, goals[at], paper, pages.as_deref()) } else { wisp_core::extract::prompt(paper, pages.as_deref(), &fields[..at], "中文") };
                all.add(&send(ai::plain_request(profile, &system, &prompt)?, profile.protocol)?);
            }
            let hit = match all.cached { Some(cached) if all.input > 0 => format!("{:.0}%", cached as f64 * 100. / all.input as f64), _ => "?".into() };
            println!("{:<34} {:>8} {:>8} {:>8} {hit:>6}", format!("{}: {step}", if whole { "full text" } else { "abstract" }), all.input, all.cached.map_or("?".into(), |cached| cached.to_string()), all.missed());
        }
    }
    Ok(())
}

/// `--memory`: three conversations about one paper, the memories changed before the second (see the head of the file).
fn memory_probe(options: &Options, place: Memory, root: &Path) -> Result<(), String> {
    let (info, mut store) = seed(root)?;
    let papers = store.list_papers().map_err(said)?;
    let paper = papers.iter().find(|paper| paper.title.contains("Belzutifan")).ok_or("no paper")?.clone();
    let pages = ten_pages(&paper.title);
    let fulltext = BTreeMap::from([(paper.id.clone(), (wisp_core::model::PaperFile { id: "file-1".into(), paper_id: paper.id.clone(), format: "pdf".into(), ..Default::default() }, pages))]);
    let mark = format!("（探测 {}-{}）", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
    let profile = &options.profile;
    let catalog = tools::library_catalog();
    let one = wisp_core::memory::Memory { id: "m1".into(), text: "回答用中文，术语后括注英文原文".into(), created_at: "2026-12-01T00:00:00.000Z".into(), ..Default::default() };
    let two = wisp_core::memory::Memory { id: "m2".into(), text: "称呼我为王老师".into(), created_at: "2026-12-02T00:00:00.000Z".into(), ..Default::default() };
    let rounds = [vec![one.clone()], vec![one.clone(), two.clone()], vec![one, two]];
    let ask = "用一句话说这篇文献的结论，不要调用工具。";
    println!("memories {} the documents", if place == Memory::After { "after" } else { "in the instructions, before" });
    println!("{:>3} {:>8} {:>8} {:>8} {:>6}  {:>9} {:>9}  what changed", "#", "input", "cached", "missed", "hit", "est.all", "est.docs");
    for (n, memories) in rounds.iter().enumerate() {
        if n > 0 && options.pause > 0 { std::thread::sleep(std::time::Duration::from_secs(options.pause)) }
        let mut ctx = ai::build_context(&info.name, &info.topic, &papers.iter().collect::<Vec<_>>(), &store.list_fields().map_err(said)?, &fulltext, &[], &Scope::Paper(paper.id.clone()), ask, &[]);
        ctx.add_sources(&papers);
        ctx.instructions = format!("{mark}\n{}", ctx.instructions);
        let block = wisp_core::memory::snapshot(memories, Some(&[]), false, wisp_core::memory::ROOM).text;
        match place {
            Memory::Instructions => ctx.instructions = format!("{}\n\n{block}", ctx.instructions),
            Memory::After => ctx.memory = block,
        }
        let offered = tools::table(&catalog, &[], ask);
        let mut window = ai::Table::default();
        window.offer(&offered, &[]);
        let request = ai::chat_request_with(profile, &ctx, &[ai::user_message_with(profile.protocol, ask, &[])], &[], window.tools())?;
        let (whole, docs) = (compact::tokens(&request.body), compact::text_tokens(&ctx.documents));
        let used = send(request, profile.protocol)?;
        let hit = match used.cached { Some(cached) if used.input > 0 => format!("{:.0}%", cached as f64 * 100. / used.input as f64), _ => "?".into() };
        let changed = ["first, one memory", "a second memory made since", "nothing"][n];
        println!("{:>3} {:>8} {:>8} {:>8} {hit:>6}  {whole:>9} {docs:>9}  {changed}", n + 1, used.input, used.cached.map_or("?".into(), |cached| cached.to_string()), used.missed());
    }
    let _ = &mut store;
    Ok(())
}

fn main() {
    let options = match options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n\ncache_probe --base <address> --model <name> [--key <key>] [--protocol openai|anthropic|responses] [--tools window|full|reading|none|shift|drop] [--pause <seconds>] [--drop <tool>] [--effort <level>] [--steps 4] [--warm] [--group] [--memory instructions|after] [--screening]");
            std::process::exit(2);
        }
    };
    let root = std::env::temp_dir().join(format!("wisp-cache-probe-{}", std::process::id()));
    let ended = match options.memory {
        Some(place) => memory_probe(&options, place, &root),
        None if options.screening => screening_probe(&options, &root),
        None => probe(&options, &root),
    };
    std::fs::remove_dir_all(&root).ok();
    if let Err(error) = ended {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
