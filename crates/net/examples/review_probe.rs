//! Does 让助手审阅 come to an end? A model reviews a section the way the window asks it (`comment::review_prompt`,
//! `ai::plain_request`, `comment::parse_review`), a person who is no person does the same thing with every remark
//! (takes each proposal and marks the other remarks as dealt with, or puts every remark away with the words as
//! they were), and the section is reviewed again, round after round, each review told what the ones before came
//! to as the window tells it (`comment::earlier`). Printed per round: how many remarks came, how many propose
//! words, how many are about words an earlier round's proposal wrote (the assistant correcting itself), how many
//! say again what an earlier round said of the same words, how many were held back as optional, and whether the
//! assistant held the section to be ready. `--forget` tells no review of the ones before it, which is what every
//! review was before they were told: the two sides to compare. `--slip` has the person write a sentence that
//! contradicts the section into it after the first round: a review after others must still see that, and the
//! table says whether it did.
//!
//!     cargo run -p wisp_net --example review_probe -- --base http://127.0.0.1:3425/v1 --key … --models a,b
//!         [--rounds 5] [--person take|decline] [--forget] [--slip] [--file section.md] [--language zh] [--protocol openai|anthropic|responses] [--effort low]
//!
//! Nothing of a real library is read or sent: the section is the made-up one below, or the file named.

use std::ops::Range;
use wisp_core::ai::{self, Profile, Protocol};
use wisp_core::comment::{self, Earlier, Fate};

/// What a person in a hurry writes into the draft after its first review: it says the opposite of what the draft says of low phosphate.
const SLIP: &str = "综上，低磷条件下根毛变短变稀，是植物适应缺磷的主要方式。";

/// An introduction as a first draft has it: empty phrases, a sentence said twice, a claim without its ground,
/// a conclusion that does not follow.
const DRAFT: &str = "根毛是植物根表皮细胞向外伸出的管状突起，它对于植物来说非常重要。根毛可以大大增加根的表面积，从而帮助植物吸收水分和养分，研究表明根毛能使根的吸收面积增加很多倍 [@Grierson2014]。近年来，随着技术的发展，人们对根毛发育的认识越来越深入。

在拟南芥中，根表皮细胞的命运由位置信息决定：位于两个皮层细胞交界处的表皮细胞发育成生毛细胞，而只与一个皮层细胞接触的则成为非生毛细胞 [@Dolan1994]。这一过程受到 WER、GL2、CPC 等转录因子的调控，这些转录因子之间形成了一个复杂的调控网络，这个网络非常复杂。GL2 抑制根毛的形成，因此 gl2 突变体根毛增多。

然而，目前对于环境信号如何影响根毛发育还不清楚。磷是植物必需的营养元素。低磷条件下根毛变长变密，这说明根毛发育受磷的调控，所以本研究的结果对于农业生产具有重大意义。本文利用单细胞转录组技术，研究了低磷条件下拟南芥根表皮细胞的基因表达变化，发现了一些新的基因。";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let (Some(base), Some(models)) = (value("--base"), value("--models")) else {
        eprintln!("usage: review_probe --base <url> --models <a,b> [--key …] [--rounds 5] [--person take|decline] [--forget] [--slip] [--file section.md] [--language zh] [--protocol openai|anthropic|responses] [--effort low]");
        std::process::exit(2);
    };
    let protocol = match value("--protocol").as_deref() {
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        _ => Protocol::OpenAI,
    };
    let rounds: usize = value("--rounds").and_then(|rounds| rounds.parse().ok()).unwrap_or(5);
    let takes = value("--person").as_deref() != Some("decline");
    let forgets = args.iter().any(|arg| arg == "--forget");
    let slips = args.iter().any(|arg| arg == "--slip");
    let language = value("--language").unwrap_or_else(|| "zh".into());
    let draft = match value("--file") {
        Some(file) => std::fs::read_to_string(&file).unwrap_or_else(|error| {
            eprintln!("{file}: {error}");
            std::process::exit(2);
        }),
        None => DRAFT.to_string(),
    };
    for model in models.split(',').map(str::trim).filter(|model| !model.is_empty()) {
        let profile = Profile { protocol, base_url: base.clone(), api_key: value("--key").unwrap_or_default(), model: model.into(), effort: value("--effort").unwrap_or_default(), ..Default::default() };
        println!("\n=== {model} · the person {} every remark{}", if takes { "takes" } else { "declines" }, if forgets { " · each review told nothing of the ones before" } else { "" });
        let mut text = draft.trim().to_string();
        // What earlier rounds' proposals wrote into the text, and the words earlier rounds remarked on with nothing changed.
        let (mut written, mut said): (Vec<String>, Vec<String>) = (vec![], vec![]);
        // What became of every remark so far, as the library would keep it.
        let mut past: Vec<Earlier> = vec![];
        let mut table: Vec<([usize; 6], bool, &str)> = vec![];
        for round in 1..=rounds {
            let started = std::time::Instant::now();
            let earlier = if forgets { vec![] } else { comment::earlier(&text, &[], &past) };
            let asked = comment::review_prompt(&language, "导言", &text, "", &[], &earlier, "中文").and_then(|(system, message)| ai::plain_request(&profile, &system, &message));
            let read = asked.and_then(|request| wisp_net::complete(request, protocol)).and_then(|reply| comment::parse_review(&reply, &text, &earlier, false));
            let (remarks, lost, held, ready) = match read {
                Ok(read) => (read.remarks, read.lost, read.held, read.ready),
                Err(error) => {
                    println!("!!! round {round}: {error}");
                    break;
                }
            };
            let own: Vec<Range<usize>> = written.iter().filter_map(|words| text.find(words.as_str()).map(|at| at..at + words.len())).collect();
            let (mut proposals, mut on_own, mut again) = (0, 0, 0);
            let slip = text.find(SLIP).map(|at| at..at + SLIP.len());
            let mut caught = slip.as_ref().map(|_| "missed").unwrap_or("");
            println!("--- round {round}: {} remarks, {held} held back, {lost} lost, {}, told of {} earlier, {:.1}s", remarks.len(), if ready { "ready" } else { "not ready" }, earlier.len(), started.elapsed().as_secs_f32());
            for remark in &remarks {
                let Some(at) = comment::locate(&text, &remark.quote, None) else { continue };
                let corrects = own.iter().any(|range| range.start < at.end && at.start < range.end);
                let repeats = said.iter().any(|words| words == &remark.quote);
                if slip.as_ref().is_some_and(|slip| slip.start < at.end && at.start < slip.end) { caught = "caught" }
                proposals += usize::from(!remark.suggestion.is_empty());
                on_own += usize::from(corrects);
                again += usize::from(repeats);
                println!("  {}{}{} 「{}」 {}{}", if corrects { "↺" } else { " " }, if repeats { "=" } else { " " }, if remark.optional { "?" } else { "!" }, short(&remark.quote, 28), short(&remark.body, 60), if remark.suggestion.is_empty() { String::new() } else { format!(" → 「{}」", short(&remark.suggestion, 40)) });
            }
            table.push(([remarks.len(), proposals, on_own, again, held, lost], ready, caught));
            // What taking every proposal does to the length: by weight, how many proposals, how many of them write more than they found, the characters found and written.
            for (optional, name) in [(false, "must"), (true, "optional")] {
                let of: Vec<_> = remarks.iter().filter(|remark| remark.optional == optional && !remark.suggestion.is_empty()).collect();
                let (found, wrote): (usize, usize) = of.iter().fold((0, 0), |(found, wrote), remark| (found + remark.quote.chars().count(), wrote + remark.suggestion.chars().count()));
                let longer = of.iter().filter(|remark| remark.suggestion.chars().count() > remark.quote.chars().count()).count();
                println!("      {name}: {} proposals, {longer} longer than what they replace, {found} characters → {wrote}", of.len());
            }
            for remark in &remarks {
                let one = |fate: Fate| Earlier { fate, quote: remark.quote.clone(), was: String::new(), body: remark.body.clone(), suggestion: remark.suggestion.clone() };
                if takes && !remark.suggestion.is_empty() {
                    let Some(at) = comment::locate(&text, &remark.quote, None) else { continue };
                    text.replace_range(at, &remark.suggestion);
                    written.push(remark.suggestion.clone());
                    past.push(Earlier { fate: Fate::Taken, quote: remark.suggestion.clone(), was: remark.quote.clone(), body: remark.body.clone(), suggestion: String::new() });
                } else {
                    said.push(remark.quote.clone());
                    past.push(one(if takes { Fate::Dealt } else { Fate::Declined }));
                }
            }
            if round == 1 && slips {
                text.push_str(SLIP);
            } else if remarks.is_empty() && !forgets {
                break;
            }
        }
        println!("\n{model}: round · remarks · proposals · on its own words · said again · held back · lost · ready{}", if slips { " · the slip" } else { "" });
        for (round, ([remarks, proposals, on_own, again, held, lost], ready, caught)) in table.iter().enumerate() {
            println!("  {} · {remarks} · {proposals} · {on_own} · {again} · {held} · {lost} · {}{}", round + 1, if *ready { "yes" } else { "no" }, if caught.is_empty() { String::new() } else { format!(" · {caught}") });
        }
        println!("  the section went from {} to {} characters, {} of the draft's still in it", draft.trim().chars().count(), text.chars().count(), kept(draft.trim(), &text));
    }
}

/// How many characters of `before` `after` still has, in their order (the longest common subsequence).
fn kept(before: &str, after: &str) -> usize {
    let (before, after): (Vec<char>, Vec<char>) = (before.chars().collect(), after.chars().collect());
    let mut row = vec![0usize; after.len() + 1];
    for a in &before {
        let mut diagonal = 0;
        for (j, b) in after.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if a == b { diagonal + 1 } else { above.max(row[j]) };
            diagonal = above;
        }
    }
    row[after.len()]
}

/// The first characters of a text on one line.
fn short(text: &str, most: usize) -> String {
    let line = text.replace('\n', " ");
    if line.chars().count() <= most { line } else { format!("{}…", line.chars().take(most).collect::<String>()) }
}
