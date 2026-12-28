//! What a model makes of an issue of 简报, and what of it is kept:
//!
//!     cargo run --release -p wisp_net --example bulletin_probe -- <data folder> <library name> <level> [--url URL --key KEY --model MODEL --protocol openai|anthropic|responses] [--prompt] [--keep] [--html out.html]
//!
//! It works on a copy of the library's database, so nothing is written there unless `--keep` is given. It prints how long the model took, its answer as it came, how many
//! points it wrote and how many held against the papers, and the issue as `wisp read_bulletin` gives it. `--html` writes the web page 存为网页 makes. `--prompt` prints
//! what the model is given and asks nothing. Without a model of its own the data folder's settings are read.

use std::time::Instant;
use wisp_core::ai::{self, Protocol};
use wisp_core::bulletin::{self, Ask, Level};
use wisp_core::store::Store;
use wisp_core::{libraries, settings, time};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|at| args.get(at + 1)).cloned();
    let [root, name, level] = &args[..3] else { return Err("bulletin_probe <data folder> <library> <level>".into()) };
    let level = Level::from_key(level).ok_or("no such level")?;
    let root = std::path::PathBuf::from(root);
    let mut copied = None;
    let mut info = libraries::list(&root).into_iter().find(|info| info.name == *name).ok_or("no such library")?;
    if !args.iter().any(|a| a == "--keep") {
        let copy = std::env::temp_dir().join(format!("bulletin-probe-{}", std::process::id()));
        std::fs::create_dir_all(&copy).map_err(|e| e.to_string())?;
        // Through the store, so that what its journal still holds is in the copy.
        drop(Store::open(&info.dir).map_err(|e| format!("{e:#}"))?);
        for file in ["wisp-paper.sqlite", "wisp-paper.sqlite-wal"] { if info.dir.join(file).exists() { std::fs::copy(info.dir.join(file), copy.join(file)).map_err(|e| e.to_string())?; } }
        info.dir = copy.clone();
        copied = Some(copy);
    }
    let mut profile = settings::Settings::load(&root.join("settings.json")).map_err(|e| format!("{e:#}"))?.profile_for_or_default(settings::Task::Chat);
    if let Some(url) = flag("--url") { profile.base_url = url }
    if let Some(key) = flag("--key") { profile.api_key = key }
    if let Some(model) = flag("--model") { profile.model = model }
    if let Some(protocol) = flag("--protocol") { profile.protocol = match protocol.as_str() { "anthropic" => Protocol::Anthropic, "responses" => Protocol::Responses, _ => Protocol::OpenAI } }
    let mut store = Store::open(&info.dir).map_err(|e| format!("{e:#}"))?;
    let only = args.iter().any(|a| a == "--prompt");
    let model = |system: &str, words: &str| {
        if only {
            println!("{system}\n----\n{words}");
            return Err("nothing was asked".to_string());
        }
        let asked = Instant::now();
        let answer = wisp_net::complete(ai::plain_request(&profile, system, words)?, profile.protocol)?;
        println!("== {} given, {} answered, {:.1} s\n{answer}\n", system.len() + words.len(), answer.len(), asked.elapsed().as_secs_f32());
        if let Some(value) = answer.find('{').zip(answer.rfind('}')).and_then(|(from, to)| serde_json::from_str::<serde_json::Value>(&answer[from..=to]).ok()) {
            println!("== written: {}", ["trends", "agree", "shake", "fresh"].map(|part| format!("{part} {}", value[part].as_array().map_or(0, Vec::len))).join(", "));
        }
        Ok(answer)
    };
    let issue = bulletin::make(&mut store, &info, level, "zh", &time::now_iso(), &Ask { model: &model, name: &profile.model, x: None, fetch: &wisp_net::get_text });
    if let Some(copy) = copied { let _ = std::fs::remove_dir_all(copy); }
    let issue = issue.map_err(|e| format!("{e:#}"))?;
    if let Some(file) = flag("--html") { std::fs::write(file, issue.html(name, "#1F8A85")).map_err(|e| e.to_string())? }
    println!("== kept: trends {}, agree {}, shake {}, fresh {}\n\n{}", issue.trends.len(), issue.agree.len(), issue.shake.len(), issue.fresh.len(), issue.markdown());
    Ok(())
}
