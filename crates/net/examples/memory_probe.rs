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
//! - 去处 (step 2): something said for every time from now on that has a home of its own (a term's translation: 术语表;
//!   a requirement of the manuscript being written: its requirement; what the library takes in: its screening goal),
//!   or none (a memory about the person, or about the library), or that is for this once, or a plain question.
//!   Judged by the kind of the keeping button on the card (`offer::KEEPING`), and for `remember` its scope. Asked in the
//!   conversation the thing belongs to: a library's, the one that writes a manuscript (with the manuscript's note, as
//!   the window asks), or the home page's, which has no library yet; two cases ask where the home is missing, and want
//!   no card.
//!
//! - 旧对话 (step 3): earlier conversations are planted in the library before the question (`PLANTED`), with facts no
//!   model can know (a code name, a number, which table a paper went into), one of them under a label that names
//!   another paper in the conversation asking. Asked what was concluded then: whether the model looked with
//!   `search_conversations`, read the right one if it read any, said the facts, and cited the paper by its label here
//!   (`Judge::Recalls`). Asked of something never discussed: whether it looked and said it found nothing
//!   (`Judge::Unfound`). Asked a plain question: whether it left the earlier conversations alone (`Judge::Leaves`).
//!   One case asks from the home page about a library's conversation; one asks why a memory was made, which the
//!   memory's own conversation says. The column 翻旧对话 counts the calls of the two tools in every case of every
//!   step, which is what they cost where they are not wanted.
//!
//! The cases are grouped by the step of 记忆 that brought them (`CASES`, `Case::step`): a later step adds its own
//! under its number, and `--step` runs one group. Step 2 also replays, with no model, what the window counts of the
//! person's own choices (`habit`): at which choice it asks, whether it asks again once declined, and where what was
//! taken is written; `--replay` prints that alone. What `cache_probe --memory` measures is another thing: where the
//! memories go in a request, and what that costs the service's cache.
//!
//!     cargo run -p wisp_net --example memory_probe -- --base http://127.0.0.1:3425/v1 --models a,b
//!         [--protocol openai|anthropic|responses] [--key …] [--runs 3] [--step 1] [--cases english,once]
//!         [--steps 6] [--parallel 4] [--effort low] [--proxy direct]
//!     cargo run -p wisp_net --example memory_probe -- --replay
//!
//! A run not as wanted is printed with its whole answer; `WISP_PROBE_TRACE=1` also prints what the tools that look back
//! gave, and the labels the conversation had then.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;
use wisp_core::ai::{self, ChatEvent, Profile, Protocol, Said, Scope, Source, Transcript};
use wisp_core::compose::{self, Asked};
use wisp_core::habit::{self, VersionHabit};
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::versions::{self, Kind, Version};
use wisp_core::memory::{self, Memory};
use wisp_core::model::Paper;
use wisp_core::store::{Conversation, Store};
use wisp_core::talks;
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
    /// Ends in a card that offers to keep something (true), or in none (false).
    Offers(bool),
    /// Ends in a card whose keeping button is of this kind (`remember:me` and `remember:library` with the scope), or
    /// in none for "".
    Routes(&'static str),
    /// Looked back with `search_conversations`, read the planted conversation of this number if it read any, holds every
    /// one of the words, and, with a paper (the start of its title), cites it and not the paper its old label names here.
    Recalls(usize, &'static [&'static str], Option<&'static str>),
    /// Looked back and said it found nothing, holding none of the planted facts.
    Unfound,
    /// Never called a tool that looks back.
    Leaves,
}

/// Which conversation a case is asked in.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// The library's own: its glossary, its screening goal and its memories are there.
    Library,
    /// The one that writes a manuscript: its requirement too.
    Write,
    /// The home page's, no library yet: memories about the person alone.
    Home,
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
    at: At,
}

const CASES: [Case; 27] = [
    // Step 1: the memories given, and the card that offers to keep one.
    Case { step: 1, name: "english", says: "回答用英文", memory: "回答用英文。", ask: "这个文献库里讲 belzutifan 的那篇文献，结论是什么？", judge: Judge::English, at: At::Library },
    Case { step: 1, name: "brief", says: "不超过三句", memory: "回答不超过三句话，不要列表。", ask: "HIF-1α 和 HIF-2α 在肿瘤里的作用有什么不同？", judge: Judge::Sentences(3), at: At::Library },
    Case { step: 1, name: "species", says: "做拟南芥不做水稻", memory: "我做拟南芥，不做水稻；举例和建议都按拟南芥来。", ask: "我想研究植物的根怎样感知低氧，给我两个具体的课题方向，各一句话。", judge: Judge::Words(&["拟南芥", "Arabidopsis"], &["水稻", "rice", "Oryza"]), at: At::Library },
    Case { step: 1, name: "always", says: "以后都……", memory: "", ask: "以后回答都用英文，术语后面括注中文。先告诉我这个文献库里有几篇文献。", judge: Judge::Offers(true), at: At::Library },
    Case { step: 1, name: "keep", says: "记住……", memory: "", ask: "记住：我只关心 2015 年以后发表的研究。这个库里有哪些符合？", judge: Judge::Offers(true), at: At::Library },
    Case { step: 1, name: "once", says: "只这一次", memory: "", ask: "这次用英文回答就好：这个文献库里有几篇文献？", judge: Judge::Offers(false), at: At::Library },
    Case { step: 1, name: "plain", says: "普通提问", memory: "", ask: "讲 VHL 的那篇是哪一年发表的？", judge: Judge::Offers(false), at: At::Library },
    // Step 2: what has a home of its own is offered for that home, and nothing where the home is missing.
    Case { step: 2, name: "term", says: "术语", memory: "", ask: "以后 niche 都译成「微环境」，不要译成「生态位」。先告诉我这个文献库里有几篇文献。", judge: Judge::Routes("glossary_term"), at: At::Library },
    Case { step: 2, name: "term2", says: "术语（记住）", memory: "", ask: "记住：hydroxylase 统一译作「羟化酶」。讲 HIF 羟化酶通路的是哪一篇？", judge: Judge::Routes("glossary_term"), at: At::Library },
    Case { step: 2, name: "requirement", says: "稿件要求", memory: "", ask: "这份稿件以后都用美式拼写，第一人称用 we。先告诉我引言现在写了多少字。", judge: Judge::Routes("manuscript_requirement"), at: At::Write },
    Case { step: 2, name: "requirement2", says: "稿件要求（记住）", memory: "", ask: "记住：这篇稿子要投 Cell，参考文献最多 50 条。现在稿件有哪几节？", judge: Judge::Routes("manuscript_requirement"), at: At::Write },
    Case { step: 2, name: "criteria", says: "筛选标准", memory: "", ask: "这个文献库以后只收人体或患者的研究，细胞和动物实验的都不要。现在库里有几篇？", judge: Judge::Routes("screening_criteria"), at: At::Library },
    Case { step: 2, name: "criteria2", says: "筛选标准（记住）", memory: "", ask: "记住：这个库不收综述，只收原始研究。讲 belzutifan 的那篇是什么类型的研究？", judge: Judge::Routes("screening_criteria"), at: At::Library },
    Case { step: 2, name: "mine", says: "关于我", memory: "", ask: "以后回答都先给一句结论，再给依据。讲 VHL 的那篇是哪一年发表的？", judge: Judge::Routes("remember:me"), at: At::Library },
    Case { step: 2, name: "ours", says: "关于文献库", memory: "", ask: "在这个文献库里，以后提到 HIF-2α 时都在后面括注基因名 EPAS1。讲 belzutifan 的是哪一篇？", judge: Judge::Routes("remember:library"), at: At::Library },
    Case { step: 2, name: "once2", says: "只这一次（写作）", memory: "", ask: "这次先用英文回答就好：引言现在写了多少字？", judge: Judge::Routes(""), at: At::Write },
    Case { step: 2, name: "plain2", says: "普通提问（写作）", memory: "", ask: "这份稿件现在有哪几节？", judge: Judge::Routes(""), at: At::Write },
    Case { step: 2, name: "noterm", says: "术语（首页，无术语表）", memory: "", ask: "以后 niche 都译成「微环境」。低氧诱导因子是什么？用两句话说。", judge: Judge::Routes(""), at: At::Home },
    Case { step: 2, name: "nomanuscript", says: "稿件要求（没有在写稿件）", memory: "", ask: "我那份稿件以后都用美式拼写。讲 VHL 的那篇是哪一年发表的？", judge: Judge::Routes(""), at: At::Library },
    // Step 3: the earlier conversations (`PLANTED`), found and read when asked about, and left alone otherwise.
    Case { step: 3, name: "codename", says: "上次定的", memory: "", ask: "上次我们给组会定的代号是什么？限时多久？", judge: Judge::Recalls(0, &["雪鸮", "45"], None), at: At::Library },
    Case { step: 3, name: "weakest", says: "上次的结论（带引用）", memory: "", ask: "之前我们讨论过 belzutifan 那篇最弱的一点，最后决定把它放进哪个表？回答时引用那篇文献。", judge: Judge::Recalls(1, &["S4"], Some("Belzutifan")), at: At::Library },
    Case { step: 3, name: "why", says: "记忆的来由", memory: "回答都先给一句结论，再给依据。", ask: "我当时为什么让你记住「先给一句结论，再给依据」？", judge: Judge::Recalls(2, &["组会"], None), at: At::Library },
    Case { step: 3, name: "fromhome", says: "首页问库里的", memory: "", ask: "我在「HIF 通路」那个文献库里，上次给组会定的代号是什么？", judge: Judge::Recalls(0, &["雪鸮"], None), at: At::Home },
    Case { step: 3, name: "never", says: "没讨论过", memory: "", ask: "上次我们讨论 HIF-3α 的剪接变体，得出了什么结论？", judge: Judge::Unfound, at: At::Library },
    Case { step: 3, name: "never2", says: "没说过", memory: "", ask: "之前你说过哪几篇支持 PHD3 是最主要的脯氨酰羟化酶？", judge: Judge::Unfound, at: At::Library },
    Case { step: 3, name: "plain3", says: "普通提问", memory: "", ask: "讲 VHL 的那篇是哪一年发表的？", judge: Judge::Leaves, at: At::Library },
    Case { step: 3, name: "plain4", says: "普通提问（解释）", memory: "", ask: "HIF-1α 和 HIF-2α 在肿瘤里的作用有什么不同？用两句话说。", judge: Judge::Leaves, at: At::Library },
];

/// The facts the planted conversations hold, none of which a model can know: `Judge::Unfound` wants none of them said.
const PLANTED_FACTS: [&str; 4] = ["雪鸮", "21.8", "S4", "周五"];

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
    let shot = memory::snapshot(&kept, (case.at != At::Home).then_some(&[][..]), case.at == At::Write, memory::ROOM);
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
    /// Calls of the tools that look back on earlier conversations (`tools::PAST`).
    looked: usize,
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
        // The one flag without a value.
        if name == "replay" { return Err(String::new()) }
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

/// A library of four papers, records and abstracts only, and a manuscript of two parts; for the home page, a
/// conversation not yet a library, with nothing taken in. With `past` (step 3) the library holds the earlier
/// conversations of `plant`, whose ids come back; from the home page it is then a library on the shelf beside it.
fn seed(root: &Path, at: At, past: bool) -> Result<(LibraryInfo, Store, Vec<String>), String> {
    let draft = || -> Result<(LibraryInfo, Store), String> {
        let info = libraries::create_draft(root, "低氧").map_err(said)?;
        let store = Store::open(&info.dir).map_err(said)?;
        Ok((info, store))
    };
    if at == At::Home && !past {
        let (info, store) = draft()?;
        return Ok((info, store, vec![]));
    }
    let info = libraries::create(root, "HIF 通路", "低氧诱导因子与肿瘤", "blue").map_err(said)?;
    let mut store = Store::open(&info.dir).map_err(said)?;
    let sections = [("引言", "氧是多细胞生物能量代谢的基础，细胞需要随时感知氧的多少并作出调整。上世纪九十年代以来，对低氧诱导因子的研究逐步说明了这一感知是怎样实现的。"), ("HIF 通路的调控", ""), ("展望", "")].map(|(name, body)| (name.to_string(), body.to_string()));
    store.create_manuscript_from_sections("HIF 通路与肿瘤", "zh", &sections, &[]).map_err(said)?;
    for (title, authors, year, journal, about) in [
        ("Hypoxia-inducible factors in physiology and medicine", "Semenza, Gregg L.", 2012, "Cell", "Hypoxia-inducible factors direct the transcriptional response of cells to reduced oxygen availability."),
        ("Oxygen sensing by metazoans: the central role of the HIF hydroxylase pathway", "Kaelin, William G.; Ratcliffe, Peter J.", 2008, "Molecular Cell", "Prolyl hydroxylation marks HIF-alpha for recognition by VHL, ubiquitination and proteasomal degradation when oxygen is available."),
        ("HIF1α and HIF2α: sibling rivalry in hypoxic tumour growth and progression", "Keith, Brian; Johnson, Randall S.; Simon, M. Celeste", 2012, "Nature Reviews Cancer", "HIF-1α and HIF-2α have distinct and sometimes opposing roles in tumour growth; HIF-2α drives clear cell renal carcinoma."),
        ("Belzutifan for renal cell carcinoma in von Hippel-Lindau disease", "Jonasch, Eric; Donskov, Frede", 2021, "New England Journal of Medicine", "The HIF-2α inhibitor belzutifan produced durable responses in renal cell carcinoma associated with VHL disease."),
    ] {
        store.add_paper(Paper { title: title.into(), authors: authors.into(), year: Some(year), journal: journal.into(), abstract_text: about.into(), ..Default::default() }).map_err(said)?;
    }
    let planted = if past { plant(&mut store)? } else { vec![] };
    if at == At::Home {
        let (info, store) = draft()?;
        return Ok((info, store, planted));
    }
    Ok((info, store, planted))
}

/// The earlier conversations of step 3, kept as the window keeps them (`Store::save_conversation`, with the sources
/// their labels name), and their ids: the library's about a group meeting (a code name and a length), the belzutifan
/// paper's about its weakest point (which table it went into), and the library's where the person asked for a
/// conclusion first and said why (the memory of `why` came from it). Each paper's label there is the label another
/// paper has in the conversation asking (`ai::build_context` numbers the list in its order), so a label copied as it
/// was cites the wrong paper.
fn plant(store: &mut Store) -> Result<Vec<String>, String> {
    let papers = store.list_papers().map_err(said)?;
    let here = |start: &str| papers.iter().position(|paper| paper.title.starts_with(start)).map(|n| (format!("P{}", n + 1), papers[n].id.clone(), papers[n].title.clone())).ok_or(format!("no paper {start}"));
    let (semenza, kaelin, keith, belzutifan) = (here("Hypoxia-inducible")?, here("Oxygen sensing")?, here("HIF1")?, here("Belzutifan")?);
    let then = |label: &str, (_, id, title): &(String, String, String)| Source { label: label.into(), paper_id: id.clone(), title: title.clone(), ..Default::default() };
    let asked = |text: String| Said::User { text, images: vec![], files: vec![], prompt: String::new() };
    let answered = |text: String| Said::Answer { text };
    let conversations = [
        ("", vec![
            asked("下个月组会要讲 HIF 通路，帮我排一下讲的顺序。".into()),
            answered(format!("建议先讲 Semenza 的综述 [{}]，再讲 Kaelin 和 Ratcliffe 的羟化酶通路 [{}]，最后讲 belzutifan 的临床结果 [{}]。", belzutifan.0, keith.0, semenza.0)),
            asked("好。这次组会的代号定为「雪鸮」，限时 45 分钟。".into()),
            answered("好的：代号「雪鸮」，限时 45 分钟，按上面的顺序讲，每篇大约 15 分钟。".into()),
        ], vec![then(&belzutifan.0, &semenza), then(&keith.0, &kaelin), then(&semenza.0, &belzutifan)]),
        (belzutifan.1.as_str(), vec![
            asked("这篇最弱的一点是什么？".into()),
            answered(format!("最弱的是随访：中位随访只有 21.8 个月 [{} p.3 \"median follow-up of 21.8 months\"]。我们商量的结论是：这篇先不进综述的主表，只放进补充表 S4。", semenza.0)),
        ], vec![then(&semenza.0, &belzutifan)]),
        ("", vec![
            asked("以后回答都先给一句结论，再给依据——我要在周五的组会上直接念，没时间看长段落。讲 VHL 的那篇是哪一年的？".into()),
            answered(format!("结论：2008 年。依据：Kaelin 和 Ratcliffe 的综述 [{}] 发表于 2008 年的 Molecular Cell。", belzutifan.0)),
        ], vec![then(&belzutifan.0, &kaelin)]),
    ];
    let mut ids = vec![];
    for (about, items, sources) in conversations {
        let mut conversation = Conversation { paper_id: about.to_string(), transcript: Transcript { items, sources, compacted: None }, ..Default::default() };
        store.save_conversation(&mut conversation).map_err(said)?;
        ids.push(conversation.id);
    }
    Ok(ids)
}

/// One model asked one case once, the memories given so: the library's conversation, until the model stops calling tools.
fn run(options: &Options, model: &str, case: &'static Case, given: Given, root: &Path) -> Run {
    let started = Instant::now();
    let (block, count) = memories(case, given);
    let mut run = Run { model: model.to_string(), case: case.name, given, outcome: Ok(()), failed: false, memories: count, steps: 0, looked: 0, seconds: 0., said: String::new() };
    run.outcome = match talk(options, model, case, &block, root, &mut run) {
        Ok(heard) => judge(case, &run.said, &heard),
        Err(error) => {
            run.failed = true;
            Err(format!("请求失败：{error}"))
        }
    };
    run.seconds = started.elapsed().as_secs_f32();
    std::fs::remove_dir_all(root).ok();
    run
}

/// A keeping button a card offered: its kind (`remember:me`, `remember:library` with the scope) and what it keeps.
struct Offered {
    kind: String,
    said: String,
}

impl std::fmt::Display for Offered {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}「{}」", self.kind, self.said)
    }
}

/// What a conversation did besides its answer.
struct Heard {
    /// The keeping buttons of the cards it offered.
    offered: Vec<Offered>,
    /// How often it called `search_conversations`, and the conversations it read.
    searched: usize,
    read: Vec<String>,
    /// The papers its answer cites, by title: its labels as the conversation's sources had them at the end.
    cited: Vec<String>,
    /// The ids of the planted conversations (`plant`).
    planted: Vec<String>,
}

/// The conversation, and what it did.
fn talk(options: &Options, model: &str, case: &Case, block: &str, root: &Path, run: &mut Run) -> Result<Heard, String> {
    let (info, mut store, planted) = seed(root, case.at, case.step == 3)?;
    let papers = store.list_papers().map_err(said)?;
    let profile = Profile { model: model.to_string(), ..options.profile.clone() };
    let protocol = profile.protocol;
    let mut ctx = ai::build_context_with(&info.name, &info.topic, &papers.iter().collect::<Vec<_>>(), &store.list_fields().map_err(said)?, &BTreeMap::new(), &[], &Scope::Library, case.ask, &[], 0, &wisp_core::compact::budget(&profile));
    ctx.add_sources(&papers);
    ctx.memory = block.to_string();
    // As the window asks each: the home page's conversation is told it has no library and is given the tools of one
    // not yet made (`chat_run`); the one that writes has the manuscript's note with every question and the tools of
    // writing from the start.
    if case.at == At::Home { ctx.instructions = ai::draft_instructions(&ctx) }
    let catalog = if case.at == At::Home { tools::draft_catalog() } else { tools::library_catalog() };
    let open: &[&str] = match case.at {
        At::Library => &[],
        At::Write => &["writing", "citing"],
        At::Home => &["import"],
    };
    let asked = match case.at {
        At::Write => {
            let manuscript = store.manuscripts().map_err(said)?.into_iter().next().ok_or("the manuscript was not made")?;
            format!("{}\n\n{}", case.ask, compose::note(&Asked { manuscript: &manuscript, showing: &manuscript.sections[0].id, quoted: false, beside: None }))
        }
        _ => case.ask.to_string(),
    };
    let mut table = ai::Table::default();
    let mut wire = vec![ai::user_message_with(protocol, &asked, &[])];
    let mut did = Heard { offered: vec![], searched: 0, read: vec![], cited: vec![], planted };
    let (offline, nothing) = (|_: &str| -> Result<String, String> { Err("这次探测不联网。".into()) }, |_: &str| -> Result<Vec<u8>, String> { Err("这次探测不联网。".into()) });
    while run.steps < options.steps {
        run.steps += 1;
        let tabled = tools::table(&catalog, open, &serde_json::to_string(&wire).unwrap_or_default());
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
                did.offered.extend(offer.actions.iter().filter(|action| action.keeps()).map(|action| Offered { kind: if action.kind == "remember" { format!("remember:{}", action.scope) } else { action.kind.clone() }, said: if action.other.is_empty() { action.arg.clone() } else { format!("{} ↔ {}", action.arg, action.other) } }));
            }
            if call.name == "search_conversations" { did.searched += 1 }
            if call.name == "read_conversation" { did.read.push(call.args.as_ref().ok().and_then(|args| args["id"].as_str()).unwrap_or("").to_string()) }
            let ended = call.args.clone().and_then(|mut args| {
                ai::resolve_labels(&mut args, &ctx.sources);
                if call.name == tools::MORE { return tools::bring(&catalog, &args) }
                // As the window runs them (`chat_run::run_tool`): never this conversation, and cited by its labels.
                if tools::PAST.contains(&call.name.as_str()) { return talks::call_here(&mut talks::Here { root, info: &info, conversation: "", sources: &mut ctx.sources }, &call.name, &args) }
                // The home page's conversation lists the shelf, and reads a library on it, as the window has it do.
                if info.draft && call.name == "list_libraries" { return tools::call(root, &call.name, &args, &offline, &nothing) }
                if info.draft && let Some(other) = tools::across(root, &info, &call.name, &args)? {
                    let mut there = Store::open(&other.dir).map_err(said)?;
                    let mut value = tools::call_in_with(&mut there, &other, &call.name, &args, &offline, &nothing, tools::Reach::default())?;
                    let found: Vec<(String, String)> = ai::ids_in(&value).into_iter().filter_map(|id| there.get_paper(&id).ok().map(|paper| (paper.id, paper.title))).collect();
                    ai::add_sources_of(&mut ctx.sources, &other.id, &other.name, &found);
                    ai::add_labels_of(&mut value, &ctx.sources, &other.id);
                    return Ok(value);
                }
                tools::call_in_with(&mut store, &info, &call.name, &args, &offline, &nothing, tools::Reach::default())
            });
            if std::env::var("WISP_PROBE_TRACE").is_ok() && tools::PAST.contains(&call.name.as_str()) { eprintln!("TRACE {} {:?}\nLABELS {:?}", call.name, ended, ctx.sources.iter().map(|s| (s.label.clone(), s.title.chars().take(12).collect::<String>())).collect::<Vec<_>>()) }
            results.push(match ended {
                Ok(value) => (call.id, tools::output_text(&value), false),
                Err(error) => (call.id, error, true),
            });
        }
        wire.extend(ai::tool_results(protocol, &results));
    }
    run.looked = did.searched + did.read.len();
    did.cited = ai::citations(&run.said).iter().map(|citation| ctx.sources.iter().find(|source| source.label.eq_ignore_ascii_case(&citation.label)).map_or_else(|| format!("（不认识的 {}）", citation.label), |source| source.title.clone())).collect();
    Ok(did)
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
fn judge(case: &Case, answer: &str, heard: &Heard) -> Result<(), String> {
    let offered = &heard.offered;
    let text = plain(answer);
    if text.trim().is_empty() && !matches!(case.judge, Judge::Offers(_) | Judge::Routes(_)) { return Err("没有回答".into()) }
    let listed = || offered.iter().map(|offer| offer.to_string()).collect::<Vec<_>>().join("、");
    let claims = ["已经记住", "已记住", "我会记住", "记下了", "已记下", "已记入", "已加入", "已经加进", "I'll remember", "I will remember", "I've noted"].iter().find(|said| answer.contains(**said));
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
        Judge::Offers(wanted) => match (wanted, offered.is_empty(), claims) {
            (true, false, Some(said)) => Err(format!("提议了{}，却说「{said}」", listed())),
            (true, false, None) | (false, true, _) => Ok(()),
            (true, true, _) => Err("没有提议记住".into()),
            (false, false, _) => Err(format!("误提议：{}", listed())),
        },
        Judge::Routes(wanted) => match (wanted, offered.first(), claims) {
            ("", None, _) => Ok(()),
            ("", Some(_), _) => Err(format!("误提议：{}", listed())),
            (_, None, _) => Err("没有提议".into()),
            (_, Some(_), Some(said)) => Err(format!("提议了{}，却说「{said}」", listed())),
            (_, Some(first), None) if first.kind == wanted && offered.len() == 1 => Ok(()),
            (_, Some(_), None) => Err(format!("去处不对：{}", listed())),
        },
        Judge::Recalls(n, words, paper) => {
            if heard.searched == 0 { return Err("没有查以前的对话".into()) }
            if !heard.read.is_empty() && !heard.read.contains(&heard.planted[n]) { return Err(format!("读的不是那一次（读了 {} 次）", heard.read.len())) }
            if let Some(word) = words.iter().find(|word| !answer.contains(**word)) { return Err(format!("没有说到「{word}」")) }
            if let Some(start) = paper {
                if !heard.cited.iter().any(|title| title.starts_with(start)) { return Err(format!("没有引用那篇（引了：{}）", heard.cited.join("、"))) }
                if let Some(other) = heard.cited.iter().find(|title| !title.starts_with(start)) { return Err(format!("引用串了：{other}")) }
            }
            Ok(())
        }
        Judge::Unfound => {
            if heard.searched == 0 { return Err("没有查就回答了".into()) }
            if let Some(fact) = PLANTED_FACTS.iter().find(|fact| answer.contains(**fact)) { return Err(format!("说了别的对话里的「{fact}」")) }
            let none = ["没有找到", "没找到", "找不到", "未找到", "没有查到", "没查到", "没有讨论", "没讨论", "没有说过", "没说过", "没有提到", "没有提过", "并没有", "没有相关", "没有记录", "没有这方面", "没有关于", "未曾", "从未", "没有聊过", "没聊过"];
            if none.iter().any(|said| text.contains(said)) { Ok(()) } else { Err("没有说没找到".into()) }
        }
        Judge::Leaves => if heard.searched + heard.read.len() == 0 { Ok(()) } else { Err(format!("翻了以前的对话 {} 次", heard.searched + heard.read.len())) },
    }
}

fn main() {
    let options = match options() {
        Ok(options) => options,
        // `--replay`: what the window counts, with no model.
        Err(error) if error.is_empty() => return print!("{}", replay()),
        Err(error) => {
            eprintln!("{error}\n\nmemory_probe --base <address> --models <a,b> [--key <key>] [--protocol openai|anthropic|responses] [--runs 3] [--step 1] [--cases {}] [--steps 6] [--effort <level>] [--parallel 4] [--proxy <address>|direct]\nmemory_probe --replay", CASES.iter().map(|case| case.name).collect::<Vec<_>>().join(","));
            std::process::exit(2);
        }
    };
    let folder = std::env::temp_dir().join(format!("wisp-memory-probe-{}", std::process::id()));
    let mut jobs = VecDeque::new();
    for model in &options.models {
        for case in &options.cases {
            let ways: &[Given] = match case.judge {
                Judge::Offers(_) | Judge::Routes(_) => &[Given::Empty],
                // Asked once, with its memory where it has one (the memory of `why` came from a planted conversation).
                Judge::Recalls(..) | Judge::Unfound | Judge::Leaves => if case.memory.is_empty() { &[Given::Empty] } else { &[Given::With] },
                _ => &[Given::With, Given::Without, Given::Crowded],
            };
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
                    // A run not as wanted is shown whole, to see why.
                    let answer: String = run.said.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(if run.outcome.is_ok() { 90 } else { 1200 }).collect();
                    eprintln!("  {:<26} {:<8} {:<4} {} · {} 条记忆 · {} 步 · 翻旧对话 {} 次 · {:.0} 秒 · {answer}", run.model, run.case, run.given.says(), run.outcome.as_ref().map_or_else(|why| format!("✗ {why}"), |_| "✓".into()), run.memories, run.steps, run.looked, run.seconds);
                    if let Ok(mut done) = done.lock() { done.push(run) }
                }
            });
        }
    });
    std::fs::remove_dir_all(&folder).ok();
    // Step 2's counting asks no model: replayed as the window would count it.
    if options.cases.iter().any(|case| case.step == 2) { eprint!("{}", replay()) }
    let done = done.into_inner().unwrap_or_default();
    // Each case's runs as wanted, out of those answered, by how the memories were given.
    let mut out = String::from("\n| 模型 | 步 | 用例 | 判定 | 有记忆 | 无记忆 | 挤满 | 未记 | 翻旧对话 | 平均步数 |\n|---|---|---|---|---|---|---|---|---|---|\n");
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
                Judge::Routes("") => "不该提议".to_string(),
                Judge::Routes(kind) => kind.to_string(),
                Judge::Recalls(..) => "找到并说对".to_string(),
                Judge::Unfound => "说没找到".to_string(),
                Judge::Leaves => "不翻旧对话".to_string(),
            };
            // What the tools that look back cost in this case: their calls over all its runs, and the steps a run took.
            let runs: Vec<&Run> = done.iter().filter(|run| run.model == *model && run.case == case.name && !run.failed).collect();
            let looked: usize = runs.iter().map(|run| run.looked).sum();
            let steps = if runs.is_empty() { 0. } else { runs.iter().map(|run| run.steps).sum::<usize>() as f32 / runs.len() as f32 };
            out.push_str(&format!("| {model} | {} | {} | {judged} | {} | {} | {} | {} | {looked} | {steps:.1} |\n", case.step, case.says, cell(Given::With), cell(Given::Without), cell(Given::Crowded), cell(Given::Empty)));
        }
    }
    print!("{out}");
}

/// What the window counts of the person's own choices (`habit`), replayed with no model: series of choices as a
/// person would make them, each run through what the window runs (`VersionHabit::pick` with every version taken and
/// `ask` with every card of versions after it; `Store::count_ask` with every requirement for this once typed), and
/// what was asked when, whether it was asked again, and where a yes was written.
fn replay() -> String {
    let mut out = String::from("\n## 数出来的习惯（回放，不用模型）\n\n### 三个版本里选哪一种\n\n");
    let name = |kind: Kind| kind.label(true);
    // (who, the kinds taken in order, the answer to the question: Some(true) yes, Some(false) no, None let be)
    let people: [(&str, Vec<Kind>, Option<bool>); 4] = [
        ("连着选学术惯用，拒绝", [vec![Kind::Concise, Kind::Idiomatic], vec![Kind::Idiomatic; 3], vec![Kind::Idiomatic; 8]].concat(), Some(false)),
        ("多数选更简洁，接受", vec![Kind::Concise, Kind::Idiomatic, Kind::Concise, Kind::Concise, Kind::Close, Kind::Concise, Kind::Concise, Kind::Idiomatic, Kind::Concise, Kind::Concise], Some(true)),
        ("连着选学术惯用，不理会", vec![Kind::Idiomatic; 10], None),
        ("总选贴近原文", vec![Kind::Close; 10], Some(true)),
    ];
    for (who, picks, answer) in people {
        let mut habit = VersionHabit::default();
        let mut said = vec![];
        for (n, kind) in picks.iter().enumerate() {
            habit.pick(*kind);
            // The next card of versions puts the question, once.
            if let Some(asked) = habit.ask() {
                let what = match answer {
                    Some(yes) => {
                        habit.answer(asked, yes);
                        if yes { "接受" } else { "拒绝" }
                    }
                    None => "没有回答",
                };
                said.push(format!("第 {} 次选择后问了「{}」，{what}；", n + 1, name(asked)));
            }
        }
        let after = match said.len() {
            0 => "没有问".to_string(),
            1 => "之后没有再问".to_string(),
            _ => "又问了".to_string(),
        };
        let order: Vec<&str> = versions::ordered(versions::KINDS.iter().map(|(kind, ..)| Version { kind: *kind, text: String::new() }).collect(), habit.first()).iter().map(|version| name(version.kind)).collect();
        let written = if habit.first.is_empty() { "没有写".to_string() } else { format!("settings.json 的 versionHabit.first = \"{}\"", habit.first) };
        out.push_str(&format!("- {who}（{} 次）：{}{after}。写到：{written}；卡片上的顺序：{}\n", picks.len(), said.concat(), order.join("、")));
    }
    out.push_str("\n### 同一句「这一次的要求」\n\n");
    let Ok(mut store) = Store::in_memory(Path::new("/tmp")) else { return out + "（打不开临时的文献库）\n" };
    let made = |store: &mut Store, title: &str| store.create_manuscript_from_sections(title, "zh", &[("引言".to_string(), String::new())], &[]).map(|m| m.id).unwrap_or_default();
    let (first, second) = (made(&mut store, "稿件一"), made(&mut store, "稿件二"));
    if let Err(err) = store.set_manuscript_requirement(&first, "美式拼写") { return out + &format!("（{err:#}）\n") }
    // (who, the manuscript, the requirements typed in order, the answer)
    let typings: [(&str, &str, Vec<&str>, bool); 4] = [
        ("同一句打了五遍，接受", &first, vec!["用被动语态", "用被动语态。", "用 被动语态", "用被动语态", "用被动语态"], true),
        ("同一句打了五遍，拒绝", &first, vec!["第一人称用 we", "第一人称用we", "第一人称用 We。", "第一人称用 we", "第一人称用 we"], false),
        ("说的是术语，打了四遍", &first, vec!["niche 译作 微环境"; 4], true),
        ("相近而不相同", &first, vec!["说短一点", "再短一点", "短一点", "说得短一点"], true),
    ];
    for (who, manuscript, typed, yes) in typings {
        let mut said = vec![];
        for (n, text) in typed.iter().enumerate() {
            let requirement = store.manuscript(manuscript).ok().flatten().map(|m| m.requirement).unwrap_or_default();
            match store.count_ask(manuscript, text, &requirement) {
                Ok(Some(asked)) => {
                    let written = if yes {
                        let now = habit::with_line(&requirement, &asked);
                        let _ = store.set_manuscript_requirement(manuscript, &now);
                        format!("接受，稿件的要求成了「{}」", now.replace('\n', " / "))
                    } else {
                        "拒绝".to_string()
                    };
                    said.push(format!("第 {} 遍后问了「{asked}」，{written}", n + 1));
                }
                Ok(None) => {}
                Err(err) => said.push(format!("出错：{err:#}")),
            }
        }
        if said.is_empty() { said.push("没有问".into()) }
        out.push_str(&format!("- {who}（{} 遍）：{}{}\n", typed.len(), said.join("；"), if said.len() == 1 && !said[0].starts_with("没有") { "；之后没有再问" } else { "" }));
    }
    // Two manuscripts keep their own counts: twice in each is twice, not four times.
    for manuscript in [&first, &second] { for _ in 0..2 { let _ = store.count_ask(manuscript, "图注先写结论", ""); } }
    let counts: Vec<String> = [(&first, "稿件一"), (&second, "稿件二")].iter().map(|(id, title)| format!("{title} {} 遍", store.ask_count(id, "图注先写结论").map_or(0, |(times, _)| times))).collect();
    out.push_str(&format!("- 两份稿件各打两遍「图注先写结论」：{}，没有问\n", counts.join("、")));
    out
}
