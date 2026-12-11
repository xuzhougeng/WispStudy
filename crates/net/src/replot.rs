//! 对图's loop (`wisp_core::audit::replot`): a model is given a figure, its legend and its data, and runs Python or R
//! on this computer through the plugin that comes with the app (`execute_code`, `install_packages`) until it answers.
//! The person agreed to that once, when the check began, so no call is asked about here. The runs work in the
//! figure's own folder of the check (`WISP_WORK_DIR`), where the table files are copied first; what every run was
//! given and printed is kept (`Ran`), and the pictures it drew are shown to the model with the results, so that it
//! looks at what it drew again beside the figure.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use wisp_core::ai::{self, ChatEvent, ImageData, Protocol};
use wisp_core::audit::replot::{self, AGAIN, Answer, Ran, SYSTEM};
use wisp_core::plugin;

/// The most turns a figure is given, and the turn from which it is told to answer.
pub const STEPS: usize = 24;
/// A picture larger than this is not shown to the model.
const PICTURE_BYTES: u64 = 4 << 20;
/// The most of a run's output a model is given back.
const OUTPUT_CHARS: usize = 12_000;

/// One figure to check.
pub struct Job<'a> {
    pub profile: &'a ai::Profile,
    /// The folder the plugins are kept in: the one that comes with the app is written there if it is not.
    pub plugins: &'a Path,
    pub runtime: &'a plugin::Runtime,
    /// The figure's work folder.
    pub work: &'a Path,
    /// The figure's picture.
    pub picture: &'a Path,
    /// The table files, copied into the work folder under their names.
    pub files: Vec<(PathBuf, String)>,
    pub prompt: String,
}

/// What came of one figure.
#[derive(Clone, Debug, Default)]
pub struct Done {
    pub answer: Answer,
    pub ran: Vec<Ran>,
    /// Tokens in and out.
    pub used: (usize, usize),
    pub turns: usize,
}

/// The tools a model is given, with what runs each: the plugin that comes with the app, whether or not the person
/// switched it on for conversations.
fn tools(job: &Job) -> Result<Vec<(wisp_core::connector::Tool, plugin::Run)>, String> {
    plugin::install_builtin(job.plugins)?;
    let plugins = plugin::list(job.plugins);
    let tools = plugin::tools(&plugins, &[plugin::BUILTIN.to_string()], job.runtime);
    if tools.is_empty() { return Err("找不到运行代码的插件。".into()) }
    Ok(tools)
}

/// A picture as a model is given it; none when it is too large or no picture.
pub fn image(path: &Path) -> Option<ImageData> {
    if std::fs::metadata(path).ok()?.len() > PICTURE_BYTES { return None }
    let bytes = std::fs::read(path).ok()?;
    let media_type = match wisp_core::figure::picture_kind(&bytes)? { "jpg" => "image/jpeg", "webp" => "image/webp", _ => "image/png" };
    Some(ImageData { media_type: media_type.to_string(), data: ai::base64(&bytes) })
}

/// The messages that answer a turn's calls, with the pictures the runs drew after them: for Claude in the same
/// message, for the other two a message of their own.
fn results_with(protocol: Protocol, results: &[(String, String, bool)], drawn: &[(String, ImageData)]) -> Vec<Value> {
    let mut messages = ai::tool_results(protocol, results);
    if drawn.is_empty() { return messages }
    let note = format!("这几次运行画出的图：{}。", drawn.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join("、"));
    let images: Vec<ImageData> = drawn.iter().map(|(_, image)| image.clone()).collect();
    match messages.last_mut().and_then(|last| last.get_mut("content")).and_then(Value::as_array_mut).filter(|_| protocol == Protocol::Anthropic) {
        Some(blocks) => {
            blocks.push(json!({"type": "text", "text": note}));
            blocks.extend(images.iter().map(|image| json!({"type": "image", "source": {"type": "base64", "media_type": image.media_type, "data": image.data}})));
        }
        None => messages.push(ai::user_message_with(protocol, &note, &images)),
    }
    messages
}

/// One turn asked and read to its end: what it said and the turn.
fn ask(request: ai::HttpRequest, protocol: Protocol, used: &mut (usize, usize)) -> Result<(String, ai::Turn), String> {
    let (events, heard) = async_channel::unbounded();
    crate::stream_chat(request, protocol, events);
    let (mut said, mut turn) = (String::new(), None);
    while let Ok(event) = heard.try_recv() {
        match event {
            ChatEvent::Text(text) => said.push_str(&text),
            ChatEvent::Done(done) => turn = Some(done),
            ChatEvent::Used(more) => *used = (used.0 + more.input, used.1 + more.output),
            ChatEvent::Error(error) => return Err(error),
            ChatEvent::Retrying(..) => {}
        }
    }
    let turn = turn.ok_or("模型的回答没有结束就断了。")?;
    Ok((said, turn))
}

/// A run of the plugin for one call, ended when `stop` says so: what it printed or why it failed, and the pictures it drew.
fn run_one(run: &plugin::Run, args: &Value, env: &[(String, String)], call: &str, stop: &(dyn Fn() -> bool + Sync)) -> (Result<String, String>, Vec<PathBuf>) {
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !over.load(Ordering::Relaxed) {
                if stop() {
                    crate::plugin::stop(&[call.to_string()]);
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let done = crate::plugin::drawing(run, args, env, call);
        over.store(true, Ordering::Relaxed);
        done
    })
}

/// Check one figure: the model asks and runs until it answers, at most `STEPS` turns. `heard` is told of every run
/// as it ends. An answer that cannot be read is asked for once more.
pub fn check(job: &Job, stop: &(dyn Fn() -> bool + Sync), heard: &mut dyn FnMut(&Ran)) -> Result<Done, String> {
    let tools = tools(job)?;
    std::fs::create_dir_all(job.work).map_err(|err| format!("无法建立工作文件夹：{err}"))?;
    for (from, name) in &job.files {
        let to = job.work.join(name);
        if !to.exists() { std::fs::copy(from, &to).map_err(|err| format!("无法把 {name} 放进工作文件夹：{err}"))?; }
    }
    let figure = image(job.picture).ok_or("图片读不出来，或者太大。")?;
    let protocol = job.profile.protocol;
    let ctx = ai::Context { instructions: SYSTEM.to_string(), ..Default::default() };
    let offered: Vec<wisp_core::connector::Tool> = tools.iter().map(|(tool, _)| tool.clone()).collect();
    let mut wire = vec![ai::user_message_with(protocol, &job.prompt, &[figure])];
    let mut done = Done::default();
    let mut asked_again = false;
    let tag = job.work.display().to_string();
    while done.turns < STEPS + 1 {
        if stop() { return Err("已停止。".into()) }
        done.turns += 1;
        let request = ai::chat_request_with(job.profile, &ctx, &wire, &[], &offered)?;
        let (said, turn) = ask(request, protocol, &mut done.used)?;
        wire.extend(turn.wire());
        if turn.calls.is_empty() {
            let exists = |name: &str| !name.contains("..") && job.work.join(name).is_file();
            match replot::read_answer(&said, &exists) {
                Ok(answer) => {
                    done.answer = answer;
                    return Ok(done);
                }
                Err(error) if asked_again => return Err(error),
                Err(_) => {
                    asked_again = true;
                    wire.push(ai::user_message(AGAIN));
                    continue;
                }
            }
        }
        if !turn.runnable() { return Err(format!("模型的回答被截断了（{}）。", turn.stop)) }
        let (mut results, mut drawn) = (vec![], vec![]);
        for call in turn.calls {
            let Some((_, run)) = tools.iter().find(|(tool, _)| tool.name == call.name) else {
                results.push((call.id, format!("没有叫 {} 的工具。", call.name), true));
                continue;
            };
            let args = match call.args {
                Ok(args) => args,
                Err(error) => {
                    results.push((call.id, error, true));
                    continue;
                }
            };
            let mut env = run.env(None, None);
            env.push(("WISP_WORK_DIR".into(), job.work.display().to_string()));
            let (said, pictures) = run_one(run, &args, &env, &format!("replot:{tag}:{}", call.id), stop);
            let names: Vec<String> = pictures.iter().filter_map(|path| path.strip_prefix(job.work).ok().map(|name| name.display().to_string())).collect();
            for (path, name) in pictures.iter().zip(&names) {
                if let Some(picture) = image(path) { drawn.push((name.clone(), picture)) }
            }
            let (output, failed) = match said {
                Ok(output) => (output, false),
                Err(error) => (error, true),
            };
            let code = if run.installs { args["packages"].as_array().map(|packages| packages.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default() } else { args["code"].as_str().unwrap_or("").to_string() };
            let ran = Ran { tool: call.name.clone(), language: args["language"].as_str().unwrap_or("").to_string(), code, output: output.clone(), failed, pictures: names };
            heard(&ran);
            done.ran.push(ran);
            let output: String = if output.chars().count() > OUTPUT_CHARS { format!("{}……（输出太长，后面省略了）", output.chars().take(OUTPUT_CHARS).collect::<String>()) } else { output };
            results.push((call.id, output, failed));
        }
        let mut back = results_with(protocol, &results, &drawn);
        if done.turns + 2 >= STEPS { back = ai::with_note(protocol, back, "（系统提示）步数快用完了：不要再运行代码，下一步直接按要求输出那个 JSON 对象。") }
        wire.extend(back);
    }
    Err("步数用完了，模型还没有交出核对结果。".into())
}
