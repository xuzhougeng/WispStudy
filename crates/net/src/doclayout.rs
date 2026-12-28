//! 版面模型 run on this computer (`wisp_core::doclayout`): PP-DocLayoutV4 through rten, an ONNX runtime written in
//! Rust, on the processor alone; or, where the person fetched it, through ONNX Runtime in a process apart
//! (`Apart`), which is several times quicker and may use the graphics card. Both give the same numbers. Also here: a
//! page's picture drawn upright as the model says it lies, and the files of both fetched and checked. Nothing here is
//! asked for unless the person has the model.

use crate::pages::Drawn;
use rten::{Model, NodeId, Value, ValueOrView};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use wisp_core::doclayout::{self, Found, Lie, Matrix, Numbers, Runtime, Upright};

/// The side of the square the model sees a page pressed into.
pub const SIDE: usize = 800;

/// The model, read and ready to be asked. Some hundred megabytes while it is held: one is opened for a file and let
/// go of after it.
pub struct Layout {
    file: PathBuf,
    engine: Engine,
}

enum Engine {
    Here(Box<Here>),
    Apart(Apart),
}

impl Layout {
    /// The model in a file, by what the app brings. One that is something else, or was cut short, is said to be.
    pub fn open(file: &Path) -> Result<Layout, String> {
        Ok(Layout { file: file.to_path_buf(), engine: Engine::Here(Here::open(file)?) })
    }

    /// The same by the quickest there is: ONNX Runtime where it was fetched.
    pub fn quickest(file: &Path) -> Result<Layout, String> {
        match Apart::start(file) {
            Some(apart) => Ok(Layout { file: file.to_path_buf(), engine: Engine::Apart(apart) }),
            None => Layout::open(file),
        }
    }

    /// What stands on a page's picture, in the order it is read, and how the page lies in it.
    pub fn look(&mut self, drawn: &Drawn) -> Result<(Vec<Found>, Lie), String> {
        let asked = Asked { scale: [SIDE as f32 / drawn.height as f32, SIDE as f32 / drawn.width as f32], picture: pressed(drawn)? };
        let failed = |err: String| format!("版面模型没有读成这一页：{err}");
        let numbers = match &self.engine {
            Engine::Here(here) => here.ask(asked).map_err(failed)?,
            Engine::Apart(apart) => match apart.ask(asked) {
                Ok(numbers) => numbers,
                // It broke off, or never began: this page and the rest are read by what the app brings.
                Err((asked, _)) => {
                    let here = Here::open(&self.file)?;
                    let numbers = here.ask(asked).map_err(failed)?;
                    self.engine = Engine::Here(here);
                    numbers
                }
            },
        };
        numbers.read().map_err(failed)
    }
}

/// What the model is asked: a page's picture pressed into the square, its colours one after another, and by how much
/// it was pressed (down, across).
pub struct Asked {
    pub scale: [f32; 2],
    pub picture: Vec<f32>,
}

impl Asked {
    /// How many numbers one is, written for another process: the scale, then the picture.
    const LONG: usize = 2 + 3 * SIDE * SIDE;

    fn write(&self, to: &mut impl Write) -> std::io::Result<()> {
        for n in self.scale.iter().chain(&self.picture) { to.write_all(&n.to_le_bytes())? }
        to.flush()
    }

    /// The next one asked; none when there are no more.
    pub fn from(from: &mut impl Read) -> std::io::Result<Option<Asked>> {
        let mut bytes = vec![0u8; Asked::LONG * 4];
        match from.read_exact(&mut bytes) {
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            read => read?,
        }
        let mut numbers = bytes.as_chunks::<4>().0.iter().map(|four| f32::from_le_bytes(*four));
        let scale = [numbers.next().unwrap_or(1.), numbers.next().unwrap_or(1.)];
        Ok(Some(Asked { scale, picture: numbers.collect() }))
    }
}

/// The model in this process, through rten.
struct Here {
    model: Model,
    /// The picture, its scale, its size.
    inputs: [NodeId; 3],
    outputs: [NodeId; 6],
}

impl Here {
    fn open(file: &Path) -> Result<Box<Here>, String> {
        let wrong = |why: String| format!("版面模型用不了（{why}）。请在「设置 › AI › 任务 › 文字识别」重新下载，或者关掉它。");
        let model = std::panic::catch_unwind(|| Model::load_file(file)).map_err(|_| wrong("文件读不懂".into()))?.map_err(|err| wrong(err.to_string()))?;
        let named = |name: &str| model.node_id(name).map_err(|_| wrong(format!("不是 {}", doclayout::NAME)));
        let inputs = [named("image")?, named("scale_factor")?, named("im_shape")?];
        let outputs = <[NodeId; 6]>::try_from(model.output_ids()).map_err(|_| wrong(format!("不是 {}", doclayout::NAME)))?;
        Ok(Box::new(Here { model, inputs, outputs }))
    }

    fn ask(&self, asked: Asked) -> Result<Numbers, String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run(asked))).unwrap_or_else(|_| Err("它中途出错了".into()))
    }

    fn run(&self, asked: Asked) -> Result<Numbers, String> {
        let picture = NdTensor::from_data([1, 3, SIDE, SIDE], asked.picture);
        let scale = NdTensor::from_data([1, 2], asked.scale.to_vec());
        let shape = NdTensor::from_data([1, 2], vec![SIDE as f32; 2]);
        let inputs: Vec<(NodeId, ValueOrView)> = vec![(self.inputs[0], Value::from(picture).into()), (self.inputs[1], Value::from(scale).into()), (self.inputs[2], Value::from(shape).into())];
        let answer = <[Value; 6]>::try_from(self.model.run(inputs, &self.outputs, None).map_err(|err| err.to_string())?).map_err(|_| "输出不对".to_string())?;
        let [rows, _, queries, before, next, warp] = answer;
        let floats = |value: Value| Tensor::<f32>::try_from(value).map(|tensor| tensor.to_vec()).map_err(|err| err.to_string());
        Ok(Numbers { rows: floats(rows)?, queries: Tensor::<i32>::try_from(queries).map_err(|err| err.to_string())?.to_vec(), before: floats(before)?, next: floats(next)?, warp: floats(warp)? })
    }
}

/// The word that has `wisp` be the process apart (`crates/cli/src/layout_worker.rs`), followed by the library and
/// the model.
pub const WORKER: &str = "layout-worker";

/// How long a page may take there. The first has the library checked and the model read, a later one has the graphics
/// card tried; what takes longer hangs.
const PATIENCE: Duration = Duration::from_secs(90);

/// The model in a process apart, through ONNX Runtime. Apart, because a library that is no part of the app, and a
/// graphics card's driver under it, may bring down whatever they run in; and because macOS lets only `wisp`, and not
/// the window, load a library that is not signed as the app is (`scripts/package-macos.sh`).
struct Apart {
    child: Child,
    asks: Sender<Asked>,
    answers: Receiver<Result<Numbers, String>>,
}

impl Apart {
    /// Started, not yet asked. None where the library was not fetched, or there is no `wisp` to run it.
    fn start(model: &Path) -> Option<Apart> {
        let library = doclayout::runtime()?;
        let exe = std::env::current_exe().ok()?;
        let wisp = if exe.file_stem().is_some_and(|name| name == "wisp") { exe } else { wisp_core::extension::wisp_beside(&exe)? };
        let mut command = Command::new(wisp);
        command.arg(WORKER).arg(library).arg(model).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // A console program: CREATE_NO_WINDOW keeps its window away.
            command.creation_flags(0x0800_0000);
        }
        Apart::of(command)
    }

    fn of(mut command: Command) -> Option<Apart> {
        let mut child = command.spawn().ok()?;
        let (Some(to), Some(mut from)) = (child.stdin.take(), child.stdout.take()) else { return None };
        let (asks, asked) = channel::<Asked>();
        let (answer, answers) = channel();
        // Writing waits as reading does when the process hangs: both are done here, and end when it is killed.
        std::thread::spawn(move || {
            let mut to = BufWriter::with_capacity(1 << 16, to);
            for ask in asked {
                let said = ask.write(&mut to).and_then(|()| answered(&mut from));
                let broke = said.is_err();
                if answer.send(said.unwrap_or_else(|err| Err(err.to_string()))).is_err() || broke { return }
            }
        });
        Some(Apart { child, asks, answers })
    }

    /// Ask about one picture. What went wrong comes with the picture, to be asked of another.
    fn ask(&self, asked: Asked) -> Result<Numbers, (Asked, String)> {
        let again = Asked { scale: asked.scale, picture: asked.picture.clone() };
        let said = self.asks.send(asked).map_err(|_| "它已经停了".to_string()).and_then(|()| self.answers.recv_timeout(PATIENCE).map_err(|_| "它没有回答".to_string())?);
        said.map_err(|why| (again, why))
    }
}

impl Drop for Apart {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// What the process apart says of a picture: 0 and the numbers, or 1 and why there are none.
pub fn answer(to: &mut impl Write, said: &Result<Numbers, String>) -> std::io::Result<()> {
    match said {
        Ok(numbers) => to.write_all(&[0]).and_then(|()| numbers.write(to))?,
        Err(why) => to.write_all(&[1]).and_then(|()| to.write_all(&(why.len() as u32).to_le_bytes())).and_then(|()| to.write_all(why.as_bytes()))?,
    }
    to.flush()
}

fn answered(from: &mut impl Read) -> std::io::Result<Result<Numbers, String>> {
    let mut kind = [0u8];
    from.read_exact(&mut kind)?;
    if kind[0] == 0 { return Numbers::from(from).map(Ok) }
    let mut len = [0u8; 4];
    from.read_exact(&mut len)?;
    let mut why = vec![];
    from.take(u32::from_le_bytes(len).min(4096) as u64).read_to_end(&mut why)?;
    Ok(Err(String::from_utf8_lossy(&why).into_owned()))
}

/// A page's picture as the model takes it: pressed into a square whatever its shape, its colours one after another.
fn pressed(drawn: &Drawn) -> Result<Vec<f32>, String> {
    let picture = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(drawn.width, drawn.height, &drawn.rgba).ok_or("这个 PDF 的页面画不出来。")?;
    let small = image::imageops::resize(&picture, SIDE as u32, SIDE as u32, image::imageops::FilterType::CatmullRom);
    let mut out = vec![0f32; 3 * SIDE * SIDE];
    for (at, pixel) in small.pixels().enumerate() {
        for colour in 0..3 { out[colour * SIDE * SIDE + at] = pixel.0[colour] as f32 / 255. }
    }
    Ok(out)
}

/// A page's picture drawn anew as `up` sets it: each pixel read from between the four it falls among, white where the
/// old picture has none. A quarter turn falls on whole pixels and changes none of them.
pub fn set_upright(drawn: &Drawn, up: &Upright) -> Option<Drawn> {
    let back = up.matrix.undone()?;
    let (width, height) = up.size;
    let (from_w, from_h) = (drawn.width as i64, drawn.height as i64);
    let pixel = |x: i64, y: i64| -> [f32; 3] {
        if x < 0 || y < 0 || x >= from_w || y >= from_h { return [255.; 3] }
        let at = ((y * from_w + x) * 4) as usize;
        [drawn.rgba[at] as f32, drawn.rgba[at + 1] as f32, drawn.rgba[at + 2] as f32]
    };
    let mut rgba = vec![255u8; width as usize * height as usize * 4];
    let line = width as usize * 4;
    let share = (height as usize).div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get())).max(1);
    std::thread::scope(|scope| {
        for (part, rows) in rgba.chunks_mut(line * share).enumerate() {
            scope.spawn(move || {
                for (y, row) in rows.chunks_mut(line).enumerate() {
                    for (x, to) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        // From the middle of a pixel to the middle of a pixel.
                        let Some([fx, fy]) = back.take([x as f64 + 0.5, (part * share + y) as f64 + 0.5]) else { continue };
                        let (fx, fy) = (fx - 0.5, fy - 0.5);
                        // A hair under a whole pixel is that pixel.
                        let (left, top) = ((fx + 1e-6).floor(), (fy + 1e-6).floor());
                        let (across, down) = ((fx - left).max(0.) as f32, (fy - top).max(0.) as f32);
                        let (left, top) = (left as i64, top as i64);
                        let [a, b, c, d] = [pixel(left, top), pixel(left + 1, top), pixel(left, top + 1), pixel(left + 1, top + 1)];
                        for n in 0..3 { to[n] = ((a[n] * (1. - across) + b[n] * across) * (1. - down) + (c[n] * (1. - across) + d[n] * across) * down).round() as u8 }
                    }
                }
            });
        }
    });
    // As many points to the pixel as before.
    let points = drawn.size.0 / drawn.width as f32;
    Some(Drawn { width, height, rgba, size: (width as f32 * points, height as f32 * points) })
}

/// The way back from the points of a page set upright to those of the page as the file shows it.
pub fn way_back(drawn: &Drawn, up: &Upright) -> Option<Matrix> {
    let points = drawn.size.0 as f64 / drawn.width as f64;
    Some(Matrix::scale(points, points).after(up.matrix.undone()?).after(Matrix::scale(1. / points, 1. / points)))
}

/// Fetch the model to where it is kept (`doclayout::place`): from the first of its sources that gives it whole. `told`
/// hears how many bytes came and says whether to go on. Only a file with the right hash is put in place.
pub fn fetch(told: &dyn Fn(u64) -> bool) -> Result<(), String> {
    let place = doclayout::place();
    let file = fetch_from(&doclayout::SOURCES, (doclayout::BYTES, doclayout::SHA256), told)?;
    keep(&place, &file).map_err(|err| format!("模型写不进 {}：{err}", place.display()))
}

/// Fetch ONNX Runtime for this computer to where it is kept (`Runtime::place`), and have it read a blank page by the
/// model in `model`: one that does not run here is taken away again, and why is said.
pub fn fetch_runtime(model: &Path, told: &dyn Fn(u64) -> bool) -> Result<(), String> {
    let runtime = Runtime::here().ok_or("这台电脑上没有能用的 ONNX Runtime。")?;
    let package = fetch_from(&runtime.sources, (runtime.bytes, runtime.sha256), told)?;
    let place = runtime.place();
    unpack(runtime, &package, &place)?;
    let blank = Asked { scale: [1., 1.], picture: vec![1.; 3 * SIDE * SIDE] };
    let ran = Apart::start(model).ok_or_else(|| "找不到 wisp 命令".to_string()).and_then(|apart| apart.ask(blank).map_err(|(_, why)| why)).and_then(|numbers| numbers.read());
    if let Err(why) = ran {
        std::fs::remove_dir_all(&place).ok();
        return Err(format!("ONNX Runtime 在这台电脑上运行不了：{why}"));
    }
    // Those of earlier versions of the app.
    let earlier = |name: &str| name.starts_with("onnxruntime-") && Some(name) != place.file_name().and_then(|name| name.to_str());
    for entry in place.parent().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten() {
        if entry.file_name().to_str().is_some_and(earlier) { std::fs::remove_dir_all(entry.path()).ok(); }
    }
    Ok(())
}

/// Take a runtime's files out of its package into `place`: all of them, each what it should be, or none.
fn unpack(runtime: &Runtime, package: &[u8], place: &Path) -> Result<(), String> {
    let package = wisp_core::docx::Zip::read(package).map_err(|_| "ONNX Runtime 的安装包解不开。".to_string())?;
    let half = place.with_extension(format!("{}.part", std::process::id()));
    let write = || -> Result<(), String> {
        let failed = |err: std::io::Error| format!("ONNX Runtime 写不进 {}：{err}", place.display());
        std::fs::create_dir_all(&half).map_err(failed)?;
        for (from, name, hash) in runtime.files {
            let file = package.get(from).ok().flatten().filter(|file| wisp_core::update::sha256(file) == *hash).ok_or_else(|| format!("ONNX Runtime 的安装包里没有 {name}。"))?;
            std::fs::write(half.join(name), file).map_err(failed)?;
        }
        // What is there already is not whole, or it would not be fetched.
        if place.exists() { std::fs::remove_dir_all(place).map_err(failed)? }
        std::fs::rename(&half, place).map_err(failed)
    };
    write().inspect_err(|_| { std::fs::remove_dir_all(&half).ok(); })
}

/// Said of a download the person stopped.
pub const STOPPED: &str = "已停止下载。";

/// Put a file in its place whole or not at all: another window, or `wisp`, may look for it meanwhile.
fn keep(place: &Path, file: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = place.parent() { std::fs::create_dir_all(folder)? }
    let half = place.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&half, file).and_then(|()| std::fs::rename(&half, place)).inspect_err(|_| { std::fs::remove_file(&half).ok(); })
}

fn fetch_from(sources: &[&str], (bytes, hash): (u64, &str), told: &dyn Fn(u64) -> bool) -> Result<Vec<u8>, String> {
    let mut why = vec![];
    for source in sources {
        let host = source.split('/').nth(2).unwrap_or(source);
        match fetch_one(source, bytes, told) {
            Ok(file) if wisp_core::update::sha256(&file) == hash => return Ok(file),
            Ok(_) => why.push(format!("{host} 给的文件与校验值不一致，已丢弃")),
            Err(stopped) if stopped == STOPPED => return Err(stopped),
            Err(err) => why.push(format!("{host}：{}", err.trim_end_matches('。'))),
        }
    }
    Err(format!("{}。", why.join("；")))
}

fn fetch_one(source: &str, bytes: u64, told: &dyn Fn(u64) -> bool) -> Result<Vec<u8>, String> {
    if !told(0) { return Err(STOPPED.into()) }
    let mut response = crate::patient_agent(Some(Duration::from_secs(3600)), "", Duration::from_secs(30))?.get(source).call().map_err(crate::network_error)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) { return Err(format!("HTTP {status}")) }
    let mut file = Vec::with_capacity(bytes as usize);
    // One byte more than it has: a longer file is not the model, and is not read to its end.
    let mut body = response.body_mut().with_config().limit(bytes + 1).reader();
    let mut piece = vec![0u8; 1 << 16];
    loop {
        let read = body.read(&mut piece).map_err(|err| format!("没有下载完：{err}"))?;
        if read == 0 { return Ok(file) }
        file.extend_from_slice(&piece[..read]);
        if !told(file.len() as u64) { return Err(STOPPED.into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A picture of its own numbers: no two pixels alike.
    fn drawn(width: u32, height: u32) -> Drawn {
        let rgba = (0..width * height).flat_map(|n| [(n % 251) as u8, (n / 251) as u8, 7, 255]).collect();
        Drawn { width, height, rgba, size: (width as f32 / 2., height as f32 / 2.) }
    }

    #[test]
    fn a_quarter_turn_moves_pixels_and_changes_none() {
        let page = drawn(40, 30);
        let up = Lie::of([90., 1., 0., 0., 0.]).upright((40, 30), &[], 2600).unwrap();
        let turned = set_upright(&page, &up).unwrap();
        assert_eq!((turned.width, turned.height, turned.size), (30, 40, (15., 20.)));
        let at = |page: &Drawn, x: u32, y: u32| page.rgba[((y * page.width + x) * 4) as usize..][..3].to_vec();
        // The bottom left comes to the top left, the top left to the top right.
        assert_eq!((at(&turned, 0, 0), at(&turned, 29, 0), at(&turned, 12, 5)), (at(&page, 0, 29), at(&page, 0, 0), at(&page, 5, 17)));
        // Four of them are the page again.
        let mut round = page.rgba.clone();
        let mut size = (40, 30);
        for _ in 0..4 {
            let now = Drawn { width: size.0, height: size.1, rgba: round, size: (1., 1.) };
            let up = Lie::of([90., 1., 0., 0., 0.]).upright(size, &[], 2600).unwrap();
            (round, size) = (set_upright(&now, &up).unwrap().rgba, up.size);
        }
        assert_eq!(round, page.rgba);
        // A place on the page upright, and where that is on the page as the file shows it, in points.
        let [x, y] = way_back(&page, &up).unwrap().take([0., 0.]).unwrap();
        assert!(x.abs() < 1e-6 && (y - 15.).abs() < 1e-6);
    }

    #[test]
    fn a_file_that_is_no_model_is_said_to_be_none() {
        let file = std::env::temp_dir().join(format!("wisp-no-model-{}.onnx", std::process::id()));
        std::fs::write(&file, "<html>Sign in</html>").unwrap();
        let why = Layout::open(&file).err().unwrap();
        std::fs::remove_file(&file).ok();
        assert!(why.contains("版面模型用不了") && why.contains("重新下载"), "{why}");
        assert!(Layout::open(&file).is_err());
    }

    #[test]
    fn a_model_is_fetched_whole_or_not_at_all() {
        let folder = std::env::temp_dir().join(format!("wisp-fetch-{}", std::process::id()));
        let place = folder.join("PP").join("inference.onnx");
        let fetch = |sources: &[&str], hash: &str, told: &dyn Fn(u64) -> bool| fetch_from(sources, (9, hash), told).map(|file| keep(&place, &file).unwrap());
        let whole = |body: &str| format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        let hash = wisp_core::update::sha256(b"the model");
        let answers = |text: String| crate::tests::serve(Box::leak(text.into_boxed_str()));
        // The first source has another file, the second the right one.
        let ((first, a), (second, b)) = (answers(whole("not model")), answers(whole("the model")));
        let most = Cell::new(0);
        fetch(&[&first, &second], &hash, &|bytes| { most.set(most.get().max(bytes)); true }).unwrap();
        a.join().unwrap();
        b.join().unwrap();
        assert_eq!((std::fs::read(&place).unwrap(), most.get()), (b"the model".to_vec(), 9));
        std::fs::remove_file(&place).unwrap();
        // None has it: why, by source, and nothing is left behind.
        let ((first, a), (second, b)) = (answers("HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()), answers(whole("the mod")));
        let why = fetch(&[&first, &second], &hash, &|_| true).unwrap_err();
        a.join().unwrap();
        b.join().unwrap();
        assert!(why.contains("HTTP 404") && why.contains("校验值"), "{why}");
        // Stopped before it began: no source is asked.
        assert_eq!(fetch(&["http://127.0.0.1:1/a"], &hash, &|_| false).unwrap_err(), STOPPED);
        assert_eq!(std::fs::read_dir(place.parent().unwrap()).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_runtime_is_taken_out_of_its_package_whole_or_not_at_all() {
        let mut zip = wisp_core::docx::Zip::read(&[&b"PK\x05\x06"[..], &[0; 18]].concat()).unwrap();
        zip.set("a/lib.so", b"library");
        zip.set("a/LICENSE", b"as you like");
        let package = zip.write();
        let hash = |bytes: &[u8]| -> &'static str { Box::leak(wisp_core::update::sha256(bytes).into_boxed_str()) };
        let of = |last: &'static str| Runtime { version: "1", bytes: 1, sha256: "", sources: ["", ""], files: Box::leak(Box::new([("a/lib.so", "lib.so", hash(b"library")), ("a/LICENSE", "LICENSE", last)])) };
        let place = std::env::temp_dir().join(format!("wisp-unpack-{}", std::process::id())).join("onnxruntime-1.2");
        // One file is another than it should be: nothing is there, nor half of it.
        assert!(unpack(&of(hash(b"else")), &package, &place).unwrap_err().contains("LICENSE"));
        assert_eq!(std::fs::read_dir(place.parent().unwrap()).unwrap().count(), 0);
        let runtime = of(hash(b"as you like"));
        // One broken off earlier gives way.
        std::fs::create_dir_all(&place).unwrap();
        assert!(runtime.library(&place).is_none());
        unpack(&runtime, &package, &place).unwrap();
        assert_eq!(std::fs::read(runtime.library(&place).unwrap()).unwrap(), b"library");
        std::fs::remove_dir_all(place.parent().unwrap()).unwrap();
    }

    #[test]
    fn what_is_said_between_the_processes_comes_across() {
        let asked = Asked { scale: [0.5, 0.25], picture: (0..3 * SIDE * SIDE).map(|n| n as f32).collect() };
        let mut wire = vec![];
        asked.write(&mut wire).unwrap();
        let mut from = &wire[..];
        let read = Asked::from(&mut from).unwrap().unwrap();
        assert!(read.scale == asked.scale && read.picture == asked.picture);
        assert!(Asked::from(&mut from).unwrap().is_none());
        let numbers = Numbers { rows: vec![1., 0.5], queries: vec![-3], before: vec![], next: vec![2.], warp: vec![0.; 5] };
        for said in [Ok(numbers), Err("没有显卡".to_string())] {
            let mut wire = vec![];
            answer(&mut wire, &said).unwrap();
            assert_eq!(answered(&mut &wire[..]).unwrap(), said);
            // Broken off: an error, and no numbers made up.
            assert!(answered(&mut &wire[..wire.len() - 1]).map_or(true, |said| said.is_err()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_ends_is_told_and_gives_the_picture_back() {
        let mut command = Command::new("true");
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let apart = Apart::of(command).unwrap();
        let (asked, why) = apart.ask(Asked { scale: [1., 2.], picture: vec![0.; 3 * SIDE * SIDE] }).unwrap_err();
        assert!(asked.scale == [1., 2.] && asked.picture.len() == 3 * SIDE * SIDE && !why.is_empty());
    }
}
