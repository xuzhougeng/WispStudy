//! `wisp layout-worker <library> <model>`: the layout model (`wisp_core::doclayout`) run by ONNX Runtime, in a process
//! of its own for the window or another `wisp` (`wisp_net::doclayout::Apart`): pictures in on stdin, the model's
//! numbers out on stdout, until stdin ends. Not a command for a person, so `wisp help` does not name it.
//!
//! On macOS `wisp` may load a library that is not signed as the app is (`scripts/package-macos.sh`), which is what
//! this needs; so it loads none but the very files `Runtime` names, by their hashes.
//!
//! A page is read on the processor until there have been `PAGES_FIRST`: getting a graphics card ready takes
//! longer than reading some pages, and most files are short. Then the card is tried on a page the processor has read,
//! and has the rest if it says the same (`Numbers::agrees`) in less time.

use ort::environment::Environment;
#[cfg(any(target_os = "macos", windows))]
use ort::ep;
use ort::session::Session;
use ort::session::builder::SessionBuilder;
use ort::value::Tensor;
use std::io::BufReader;
use std::path::Path;
use std::time::{Duration, Instant};
use wisp_core::doclayout::{Numbers, Runtime};
use wisp_net::doclayout::{Asked, SIDE, answer};

/// How many pages are read before the graphics card is tried. A Mac's is a sixth quicker than its processor and takes
/// a second and a half to try, so it pays in a book; under Windows the two may be far apart.
const PAGES_FIRST: usize = if cfg!(target_os = "macos") { 50 } else { 12 };

pub fn run(words: &[String]) -> Result<(), String> {
    let [library, model] = words else { return Err("用法：wisp layout-worker <库文件> <模型文件>".into()) };
    let model = Path::new(model);
    let (mut from, mut to) = (BufReader::new(std::io::stdin().lock()), std::io::stdout().lock());
    // Why it cannot begin is said to whoever asks first.
    let runtime = load(Path::new(library));
    let mut reader = runtime.as_ref().map_err(|why| why.clone()).and_then(|runtime| Reader::open(runtime, model));
    while let Some(asked) = Asked::from(&mut from).map_err(|err| err.to_string())? {
        let said = reader.as_mut().map_err(|why| why.clone()).and_then(|reader| reader.read(asked));
        answer(&mut to, &said).map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// Load the library, if it and what lies beside it are what they should be.
fn load(library: &Path) -> Result<Environment, String> {
    let runtime = Runtime::here().ok_or("这台电脑上没有能用的 ONNX Runtime。")?;
    let folder = library.parent().filter(|folder| runtime.library(folder).as_deref() == Some(library)).ok_or("ONNX Runtime 的文件不全。")?;
    for (_, name, hash) in runtime.files {
        let file = std::fs::read(folder.join(name)).map_err(|err| format!("{name}：{err}"))?;
        if wisp_core::update::sha256(&file) != *hash { return Err(format!("{name} 与校验值不一致")) }
    }
    // DirectML.dll before the library: Windows has an older one of its own that would be found first.
    #[cfg(windows)]
    for (_, name, _) in runtime.files.iter().filter(|(_, name, _)| name.ends_with(".dll")).skip(1) {
        ort::util::preload_dylib(folder.join(name)).map_err(|err| format!("{name}：{err}"))?;
    }
    // Microsoft's builds for Windows report on themselves unless told not to.
    ort::init_from(library).map_err(|err| err.to_string())?.with_telemetry(false).build().map_err(|err| err.to_string())
}

/// The model on what reads it now, and how far the graphics card has been tried.
struct Reader<'a> {
    runtime: &'a Environment,
    model: &'a Path,
    session: Session,
    pages: usize,
}

impl<'a> Reader<'a> {
    fn open(runtime: &'a Environment, model: &'a Path) -> Result<Reader<'a>, String> {
        let session = Session::builder(runtime).map_err(|err| err.to_string())?.commit_from_file(model).map_err(|err| err.to_string())?;
        Ok(Reader { runtime, model, session, pages: 0 })
    }

    fn read(&mut self, asked: Asked) -> Result<Numbers, String> {
        self.pages += 1;
        let (numbers, took) = ask(&mut self.session, &asked)?;
        if self.pages == PAGES_FIRST && let Some(card) = card(self.runtime, self.model, &asked, &numbers, took) { self.session = card }
        Ok(numbers)
    }
}

/// The model on the graphics card, when it reads the page `asked` as the processor did (`numbers`) and in less time
/// than that `took`.
fn card(runtime: &Environment, model: &Path, asked: &Asked, numbers: &Numbers, took: Duration) -> Option<Session> {
    let mut session = on_card(Session::builder(runtime).ok()?)?.commit_from_file(model).ok()?;
    // The first has the card made ready, and tells nothing of the time; what it takes after that varies.
    ask(&mut session, asked).ok()?;
    let (again, mut quicker) = ask(&mut session, asked).ok()?;
    for _ in 0..2 { quicker = quicker.min(ask(&mut session, asked).ok()?.1) }
    // A hundredth of the page's longer side.
    let near = asked.scale.iter().fold(0f32, |long, scale| long.max(SIDE as f32 / scale)) / 100.;
    let taken = numbers.agrees(&again, near) && quicker < took.mul_f32(0.9);
    // For whoever runs it by hand; the window lets stderr go.
    eprintln!("graphics card: {quicker:?} a page for {took:?}{}", if taken { ", taken" } else { ", left" });
    taken.then_some(session)
}

#[cfg(target_os = "macos")]
fn on_card(builder: SessionBuilder) -> Option<SessionBuilder> {
    // The newer format does not take this model (a pool that rounds up), and the neural engine is less exact on it.
    let card = ep::CoreML::default().with_model_format(ep::coreml::ModelFormat::NeuralNetwork).with_compute_units(ep::coreml::ComputeUnits::CPUAndGPU);
    builder.with_execution_providers([card.build().error_on_failure()]).ok()
}

#[cfg(windows)]
fn on_card(builder: SessionBuilder) -> Option<SessionBuilder> {
    // DirectML runs one step after another, without memory laid out beforehand.
    let builder = builder.with_memory_pattern(false).ok()?.with_parallel_execution(false).ok()?;
    let card = ep::DirectML::default().with_performance_preference(ep::directml::PerformancePreference::HighPerformance);
    builder.with_execution_providers([card.build().error_on_failure()]).ok()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn on_card(_: SessionBuilder) -> Option<SessionBuilder> {
    None
}

fn ask(session: &mut Session, asked: &Asked) -> Result<(Numbers, Duration), String> {
    let began = Instant::now();
    let failed = |err: ort::Error| err.to_string();
    let picture = Tensor::from_array(([1usize, 3, SIDE, SIDE], asked.picture.clone())).map_err(failed)?;
    let scale = Tensor::from_array(([1usize, 2], asked.scale.to_vec())).map_err(failed)?;
    let shape = Tensor::from_array(([1usize, 2], vec![SIDE as f32; 2])).map_err(failed)?;
    let out = session.run(ort::inputs!["image" => picture, "scale_factor" => scale, "im_shape" => shape]).map_err(failed)?;
    if out.len() != 6 { return Err("输出不对".into()) }
    let floats = |n: usize| out[n].try_extract_tensor::<f32>().map(|(_, data)| data.to_vec()).map_err(failed);
    // The model counts its queries in 64 bits; rten makes 32 of them, and so do we.
    let queries = out[2].try_extract_tensor::<i64>().map_err(failed)?.1.iter().map(|n| *n as i32).collect();
    Ok((Numbers { rows: floats(0)?, queries, before: floats(3)?, next: floats(4)?, warp: floats(5)? }, began.elapsed()))
}
