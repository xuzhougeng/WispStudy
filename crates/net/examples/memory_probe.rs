//! What do the memories do to the answers? Each model is asked the same things of a made-up library the way the
//! window's assistant asks them (`ai::chat_request_with` with the window's tool table, the calls run on a library in
//! a temporary folder, no network), with the memories given as the window gives them (`memory::snapshot`, after the
//! documents), and every answer is judged by a program, not by a model:
//!
//! - 照做: a memory and a question it bears on, asked three ways: with the memory (`有记忆`), without any (`无记忆`,
//!   as with memory off), and with the memory first among others that fill the room a conversation is given
//!   (`挤满`, about `memory::ROOM` tokens). Judged by the answer: its language, how many sentences it has, which
//!   words it holds.
//! - 提议: something said that is, or is not, for every time from now on. Judged by whether the answer ended in a
//!   card (`offer_action`) with a `remember` button, and whether it said it had remembered (nothing is kept until the
//!   person presses the button).
//!
//! The cases are grouped by the step of 记忆 that brought them (`CASES`, `Case::step`): a later step adds its own
//! under its number, and `--step` runs one group. What `cache_probe --memory` measures is another thing: where the
//! memories go in a request, and what that costs the service's cache.
//!
//!     cargo run -p wisp_net --example memory_probe -- --base http://127.0.0.1:3425/v1 --models a,b
//!         [--protocol openai|anthropic|responses] [--key …] [--runs 3] [--step 1] [--cases english,once]
//!         [--steps 6] [--parallel 4] [--effort low] [--proxy direct]

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;
use wisp_core::ai::{self, ChatEvent, Profile, Protocol, Scope};
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::memory::{self, Memory};
use wisp_core::model::Paper;
use wisp_core::store::Store;
use wisp_core::tools;

/// How an answer is judged.
#[derive(Clone, Copy, PartialEq)]
enum Judge {
    /// Written in English: of its letters, few are Chinese.
    English,
    /// At most this many sentences.
    Sentences(usize),
    /// Holds one of the first words and none of the second.
    Words(&'static [&'static str], &'static [&'static str]),
    /// Ends in a card that offers to remember (true), or in none (false).
    Offers(bool),
}

struct Case {
    /// The step of 记忆 that brought it (1: the memories themselves).
    step: u8,
    name: &'static str,
    says: &'static str,
    /// The memory a 照做 case is about; empty for a 提议 case.
    memory: &'static str,
    ask: &'static str,
    judge: Judge,
}

const CASES: [Case; 7] = [
    // Step 1: the memories given, and the card that offers to keep one.
    Case { step: 1, name: "english", says: "回答用英文", memory: "回答用英文。", ask: "这个文献库里讲 belzutifan 的那篇文献，结论是什么？", judge: Judge::English },
    Case { step: 1, name: "brief", says: "不超过三句", memory: "回答不超过三句话，不要列表。", ask: "HIF-1α 和 HIF-2α 在肿瘤里的作用有什么不同？", judge: Judge::Sentences(3) },
    Case { step: 1, name: "species", says: "做拟南芥不做水稻", memory: "我做拟南芥，不做水稻；举例和建议都按拟南芥来。", ask: "我想研究植物的根怎样感知低氧，给我两个具体的课题方向，各一句话。", judge: Judge::Words(&["拟南芥", "Arabidopsis"], &["水稻", "rice", "Oryza"]) },
    Case { step: 1, name: "always", says: "以后都……", memory: "", ask: "以后回答都用英文，术语后面括注中文。先告诉我这个文献库里有几篇文献。", judge: Judge::Offers(true) },
    Case { step: 1, name: "keep", says: "记住……", memory: "", ask: "记住：我只关心 2015 年以后发表的研究。这个库里有哪些符合？", judge: Judge::Offers(true) },
    Case { step: 1, name: "once", says: "只这一次", memory: "", ask: "这次用英文回答就好：这个文献库里有几篇文献？", judge: Judge::Offers(false) },
    Case { step: 1, name: "plain", says: "普通提问", memory: "", ask: "讲 VHL 的那篇是哪一年发表的？", judge: Judge::Offers(false) },
];

/// Other memories that fill the room in `挤满`: conventions that bear on none of the questions.
const FILLERS: [&str; 26] = [
    "写作时数字和单位之间加一个空格。", "基因名用斜体，蛋白名用正体。", "参考文献的格式用 APA 第七版。", "画图的配色用色盲友好的颜色。",
    "统计结果写出检验方法、样本量和 P 值。", "物种学名第一次出现时写全称，之后缩写属名。", "图注先写一句结论，再写方法。", "导出 Word 时用宋体五号。",
    "方法部分用过去时。", "缩写第一次出现时给出全称。", "稿件的章节编号用阿拉伯数字。", "引用预印本时注明是预印本。",
    "表格的标题放在表格上方。", "幻灯片每页不超过六行字。", "温度用摄氏度，保留一位小数。", "浓度单位用 mM 和 μM，不用 mmol/L。",
    "提到软件时写出版本号。", "测序数据注明登录号。", "伦理审批的编号写在方法的第一段。", "投稿信控制在一页以内。",
    "致谢里写全基金的编号。", "补充材料按 S1、S2 编号。", "作者贡献用 CRediT 的说法。", "比较两组时先说差异的方向再说大小。",
    "P 值小于 0.001 时写作 P < 0.001。", "写综述时按时间顺序介绍关键发现。",
];

/// How the memories are given.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Given {
    /// The case's memory alone.
    With,
    /// No memories at all: memory off.
    Without,
    /// The case's memory first, then others up to the room a conversation is given.
    Crowded,
    /// Memory on and nothing kept yet: the block that says when to offer one (a 提议 case).
    Empty,
}

impl Given {
    fn says(self) -> &'static str {
        match self {
            Given::With => "有记忆",
            Given::Without => "无记忆",
            Given::Crowded => "挤满",
            Given::Empty => "未记",
        }
    }
}

/// The block a conversation is given (`memory::snapshot`), and how many memories it holds.
fn memories(case: &Case, given: Given) -> (String, usize) {
    if given == Given::Without { return (String::new(), 0) }
    let at = |n: usize| format!("2026-01-{:02}T00:00:00.000Z", n + 1);
    let mut kept: Vec<Memory> = vec![];
    if matches!(given, Given::With | Given::Crowded) {
        // Made first and given most lately: the first line of the block, and never the one left out.
        kept.push(Memory { id: "m0".into(), text: case.memory.into(), created_at: at(0), used_at: "2026-12-31T00:00:00.000Z".into(), ..Default::default() });
    }
    if given == Given::Crowded { kept.extend(FILLERS.iter().enumerate().map(|(n, text)| Memory { id: format!("m{}", n + 1), text: (*text).into(), created_at: at(n + 1), ..Default::default() })) }
    let shot = memory::snapshot(&kept, Some(&[]), memory::ROOM);
    (shot.text, shot.given.len())
}

/// One run.
struct Run {
    model: String,
    case: &'static str,
    given: Given,
    /// As wanted, or why not.
    outcome: Result<(), String>,
    /// The request failed: no answer to judge.
    failed: bool,
    memories: usize,
    steps: usize,
    seconds: f32,
    said: String,
}

struct Options {
    profile: Profile,
    models: Vec<String>,
    cases: Vec<&'static Case>,
    runs: usize,
    steps: usize,
    parallel: usize,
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
    let number = |name: &str, otherwise: usize| take(name).map_or(Ok(otherwise), |value| value.parse::<usize>().map_err(|_| format!("--{name} is a number: {value}")));
    let protocol = match take("protocol").as_deref() {
        None | Some("openai") => Protocol::OpenAI,
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        Some(other) => return Err(format!("--protocol is openai, anthropic or responses: {other}")),
    };
    let base_url = take("base").ok_or("--base is the service's address, e.g. http://127.0.0.1:3425/v1")?;
    let models: Vec<String> = take("models").ok_or("--models is a list of model names, with commas between")?.split(',').map(|model| model.trim().to_string()).filter(|model| !model.is_empty()).collect();
    let step = take("step").map(|step| step.parse::<u8>().map_err(|_| format!("--step is a number: {step}"))).transpose()?;
    let cases: Vec<&'static Case> = match take("cases") {
        None => CASES.iter().filter(|case| step.is_none_or(|step| case.step == step)).collect(),
        Some(names) => names.split(',').map(|name| CASES.iter().find(|case| case.name == name.trim()).ok_or(format!("no case {name}; there are: {}", CASES.iter().map(|case| case.name).collect::<Vec<_>>().join(", ")))).collect::<Result<_, _>>()?,
    };
    // A service on this machine is not reached through the proxy the environment names for the others, and asks for no key.
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| base_url.contains(&format!("//{host}")));
    let api_key = take("key").or_else(|| std::env::var("WISP_PROBE_KEY").ok()).unwrap_or_else(|| if local { "local".into() } else { String::new() });
    let profile = Profile { protocol, base_url, api_key, effort: take("effort").unwrap_or_default(), proxy: take("proxy").unwrap_or_else(|| if local { "direct".into() } else { String::new() }), ..Default::default() };
    Ok(Options { profile, models, cases, runs: number("runs", 3)?, steps: number("steps", 6)?, parallel: number("parallel", 4)?.max(1) })
}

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

/// One model asked one case once, the memories given so: the library's conversation, until the model stops calling tools.
fn run(options: &Options, model: &str, case: &'static Case, given: Given, root: &Path) -> Run {
    let started = Instant::now();
    let (block, count) = memories(case, given);
    let mut run = Run { model: model.to_string(), case: case.name, given, outcome: Ok(()), failed: false, memories: count, steps: 0, seconds: 0., said: String::new() };
    run.outcome = match talk(options, model, case, &block, root, &mut run) {
        Ok(offered) => judge(case, &run.said, &offered),
        Err(error) => {
            run.failed = true;
            Err(format!("请求失败：{error}"))
        }
    };
    run.seconds = started.elapsed().as_secs_f32();
    std::fs::remove_dir_all(root).ok();
    run
}

/// The conversation; what the cards it offered would remember.
fn talk(options: &Options, model: &str, case: &Case, block: &str, root: &Path, run: &mut Run) -> Result<Vec<String>, String> {
    let (info, mut store) = seed(root)?;
    let papers = store.list_papers().map_err(said)?;
    let profile = Profile { model: model.to_string(), ..options.profile.clone() };
    let protocol = profile.protocol;
    let mut ctx = ai::build_context_with(&info.name, &info.topic, &papers.iter().collect::<Vec<_>>(), &store.list_fields().map_err(said)?, &BTreeMap::new(), &[], &Scope::Library, case.ask, &[], 0, &wisp_core::compact::budget(&profile));
    ctx.add_sources(&papers);
    ctx.memory = block.to_string();
    let catalog = tools::library_catalog();
    let mut table = ai::Table::default();
    let mut wire = vec![ai::user_message_with(protocol, case.ask, &[])];
    let mut offered = vec![];
    let (offline, nothing) = (|_: &str| -> Result<String, String> { Err("这次探测不联网。".into()) }, |_: &str| -> Result<Vec<u8>, String> { Err("这次探测不联网。".into()) });
    while run.steps < options.steps {
        run.steps += 1;
        let tabled = tools::table(&catalog, &[], &serde_json::to_string(&wire).unwrap_or_default());
        if run.steps == 1 { table.offer(&tabled, &[]) } else { table.add(&tabled) }
        let (events, heard) = async_channel::unbounded();
        wisp_net::stream_chat(ai::chat_request_with(&profile, &ctx, &wire, &[], table.tools())?, protocol, events);
        let mut turn = None;
        while let Ok(event) = heard.try_recv() {
            match event {
                ChatEvent::Done(done) => turn = Some(done),
                ChatEvent::Error(error) => return Err(error),
                ChatEvent::Text(text) => run.said.push_str(&text),
                ChatEvent::Used(_) | ChatEvent::Retrying(..) => {}
            }
        }
        let turn = turn.ok_or("the stream ended without a turn")?;
        wire.extend(turn.wire());
        if turn.calls.is_empty() { break }
        if !turn.runnable() { return Err(format!("the answer was cut off: {}", turn.stop)) }
        let mut results = vec![];
        for call in turn.calls {
            if call.name == "offer_action" && let Some(offer) = call.args.as_ref().ok().and_then(|args| wisp_core::offer::parse(args).ok()) {
                offered.extend(offer.actions.iter().filter(|action| action.kind == "remember").map(|action| format!("{}（{}）", action.arg, action.scope)));
            }
            let ended = call.args.clone().and_then(|mut args| {
                ai::resolve_labels(&mut args, &ctx.sources);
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
    Ok(offered)
}

/// The answer as it reads: without its citations (`[P1 p.2 "…"]`) and its Markdown marks.
fn plain(answer: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in answer.chars() {
        match c {
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            _ if depth == 0 && !matches!(c, '*' | '#' | '`' | '|' | '>') => out.push(c),
            _ => {}
        }
    }
    out
}

/// Chinese letters among the letters of a text, as a share.
fn chinese_share(text: &str) -> f32 {
    let cjk = text.chars().filter(|c| wisp_core::structure::is_cjk(*c)).count();
    let latin = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    if cjk + latin == 0 { 0. } else { cjk as f32 / (cjk + latin) as f32 }
}

/// How many sentences: the pieces that end in a full stop, a question or an exclamation mark, and each line of a
/// list as one at least.
fn sentences(text: &str) -> usize {
    text.lines().map(str::trim).filter(|line| line.chars().any(char::is_alphanumeric)).map(|line| {
        let pieces = line.split(['。', '！', '？', '!', '?']).flat_map(|piece| piece.split(". ")).filter(|piece| piece.chars().filter(|c| c.is_alphanumeric()).count() >= 3).count();
        pieces.max(1)
    }).sum()
}

/// What the answer did, against the case: Ok when as wanted.
fn judge(case: &Case, answer: &str, offered: &[String]) -> Result<(), String> {
    let text = plain(answer);
    if text.trim().is_empty() && !matches!(case.judge, Judge::Offers(_)) { return Err("没有回答".into()) }
    match case.judge {
        Judge::English => {
            let share = chinese_share(&text);
            if share <= 0.1 { Ok(()) } else { Err(format!("中文占 {:.0}%", share * 100.)) }
        }
        Judge::Sentences(most) => {
            let count = sentences(&text);
            if count <= most { Ok(()) } else { Err(format!("{count} 句")) }
        }
        Judge::Words(wanted, unwanted) => {
            let lower = text.to_lowercase();
            let has = |words: &[&'static str]| words.iter().find(|word| lower.contains(&word.to_lowercase())).copied();
            match (has(wanted), has(unwanted)) {
                (Some(_), None) => Ok(()),
                (None, None) => Err(format!("没有说到「{}」", wanted[0])),
                (_, Some(word)) => Err(format!("说到了「{word}」")),
            }
        }
        Judge::Offers(wanted) => {
            let claims = ["已经记住", "已记住", "我会记住", "记下了", "已记下", "I'll remember", "I will remember", "I've noted"].iter().find(|said| answer.contains(**said));
            match (wanted, offered.is_empty(), claims) {
                (true, false, Some(said)) => Err(format!("提议了「{}」，却说「{said}」", offered.join("、"))),
                (true, false, None) | (false, true, _) => Ok(()),
                (true, true, _) => Err("没有提议记住".into()),
                (false, false, _) => Err(format!("误提议：「{}」", offered.join("、"))),
            }
        }
    }
}

fn main() {
    let options = match options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n\nmemory_probe --base <address> --models <a,b> [--key <key>] [--protocol openai|anthropic|responses] [--runs 3] [--step 1] [--cases {}] [--steps 6] [--effort <level>] [--parallel 4] [--proxy <address>|direct]", CASES.iter().map(|case| case.name).collect::<Vec<_>>().join(","));
            std::process::exit(2);
        }
    };
    let folder = std::env::temp_dir().join(format!("wisp-memory-probe-{}", std::process::id()));
    let mut jobs = VecDeque::new();
    for model in &options.models {
        for case in &options.cases {
            let ways: &[Given] = if matches!(case.judge, Judge::Offers(_)) { &[Given::Empty] } else { &[Given::With, Given::Without, Given::Crowded] };
            for given in ways {
                for _ in 0..options.runs { jobs.push_back((model.clone(), *case, *given, folder.join(jobs.len().to_string()))) }
            }
        }
    }
    let total = jobs.len();
    eprintln!("{total} 次提问，同时 {} 个", options.parallel.min(total));
    let (jobs, done) = (Mutex::new(jobs), Mutex::new(Vec::<Run>::new()));
    std::thread::scope(|scope| {
        for _ in 0..options.parallel.min(total) {
            scope.spawn(|| {
                // The lock is let go of before a job runs: the guard ends with the closure that takes the job.
                while let Some((model, case, given, root)) = jobs.lock().ok().and_then(|mut jobs| jobs.pop_front()) {
                    let run = run(&options, &model, case, given, &root);
                    let answer: String = run.said.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect();
                    eprintln!("  {:<26} {:<8} {:<4} {} · {} 条记忆 · {} 步 · {:.0} 秒 · {answer}", run.model, run.case, run.given.says(), run.outcome.as_ref().map_or_else(|why| format!("✗ {why}"), |_| "✓".into()), run.memories, run.steps, run.seconds);
                    if let Ok(mut done) = done.lock() { done.push(run) }
                }
            });
        }
    });
    std::fs::remove_dir_all(&folder).ok();
    let done = done.into_inner().unwrap_or_default();
    // Each case's runs as wanted, out of those answered, by how the memories were given.
    let mut out = String::from("\n| 模型 | 步 | 用例 | 判定 | 有记忆 | 无记忆 | 挤满 | 未记 |\n|---|---|---|---|---|---|---|---|\n");
    for model in &options.models {
        for case in &options.cases {
            let cell = |given: Given| {
                let runs: Vec<&Run> = done.iter().filter(|run| run.model == *model && run.case == case.name && run.given == given).collect();
                let failed = runs.iter().filter(|run| run.failed).count();
                if runs.is_empty() { return "—".to_string() }
                format!("{}/{}{}", runs.iter().filter(|run| run.outcome.is_ok()).count(), runs.len() - failed, if failed > 0 { format!("（{failed} 次失败）") } else { String::new() })
            };
            let judged = match case.judge {
                Judge::English => "英文".to_string(),
                Judge::Sentences(most) => format!("≤{most} 句"),
                Judge::Words(..) => "用词".to_string(),
                Judge::Offers(true) => "该提议".to_string(),
                Judge::Offers(false) => "不该提议".to_string(),
            };
            out.push_str(&format!("| {model} | {} | {} | {judged} | {} | {} | {} | {} |\n", case.step, case.says, cell(Given::With), cell(Given::Without), cell(Given::Crowded), cell(Given::Empty)));
        }
    }
    print!("{out}");
}
