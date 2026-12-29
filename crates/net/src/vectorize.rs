//! 转成 SVG as it runs (`wisp_core::vectorize`, the tool `picture_to_svg`): the model asked over the network, each
//! round's question of its own, and its SVG made pixels by resvg, which the window draws its diagrams with.

use resvg::{tiny_skia, usvg};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use wisp_core::ai::{self, ChatEvent, Profile};
use wisp_core::vectorize::{self, Job, Round, SYSTEM, Traced};

/// The longest edge an SVG is shown at under the call that made it (`shown`).
const SHOWN_EDGE: f32 = 1600.;
/// How often a run that waits for a model looks whether it was stopped.
const LOOK: Duration = Duration::from_millis(50);

/// The fonts the words of an SVG are set in. Read once, when the first is drawn.
static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut fonts = usvg::fontdb::Database::new();
    fonts.load_system_fonts();
    // What `sans-serif` and its like are where the SVG names no font that is here.
    if cfg!(target_os = "macos") { fonts.set_sans_serif_family("Helvetica") }
    Arc::new(fonts)
});

fn tree(svg: &str) -> Result<usvg::Tree, String> {
    // Nothing is read for an SVG from the disk: `vectorize::check` refuses `<image>`, and here none would come.
    let nothing = usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _| None), resolve_string: Box::new(|_, _| None) };
    let options = usvg::Options { fontdb: FONTS.clone(), font_family: "Helvetica, Arial".into(), image_href_resolver: nothing, ..Default::default() };
    usvg::Tree::from_str(svg, &options).map_err(|why| why.to_string())
}

/// An SVG on white, `width` by `height` pixels whatever size it gives itself.
pub fn draw(svg: &str, width: u32, height: u32) -> Result<image::RgbImage, String> {
    let tree = tree(svg)?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("图太大了。")?;
    pixmap.fill(tiny_skia::Color::WHITE);
    let scale = tiny_skia::Transform::from_scale(width as f32 / tree.size().width(), height as f32 / tree.size().height());
    resvg::render(&tree, scale, &mut pixmap.as_mut());
    // On white nothing shows through, so the colours stand as they are.
    let bytes = pixmap.data().as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
    image::RgbImage::from_raw(width, height, bytes).ok_or_else(|| "图太大了。".into())
}

/// An SVG file as a PNG on white, to be shown where only pixels can be.
pub fn shown(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let svg = std::fs::read_to_string(path).map_err(|why| why.to_string())?;
    let size = tree(&svg)?.size();
    let scale = SHOWN_EDGE / size.width().max(size.height());
    let drawn = draw(&svg, ((size.width() * scale) as u32).max(1), ((size.height() * scale) as u32).max(1))?;
    let mut bytes = std::io::Cursor::new(vec![]);
    drawn.write_to(&mut bytes, image::ImageFormat::Png).map_err(|why| why.to_string())?;
    Ok(bytes.into_inner())
}

/// Draw a picture anew with the model for questions, as settings have it now: what `wisp` and MCP are lent.
pub fn trace(job: &Job) -> Result<Traced, String> {
    trace_heard(job, &mut |_| {})
}

/// The same, told of every round as it ends.
pub fn trace_heard(job: &Job, heard: &mut dyn FnMut(&Round)) -> Result<Traced, String> {
    let settings = wisp_core::settings::Settings::load(&wisp_core::settings::settings_file()).map_err(|e| format!("{e:#}"))?;
    trace_with(&settings.chat_profile(None), job, &|| false, heard)
}

/// Draw a picture anew with the model of `profile`. `stop` is looked at while a model is answering too, not only
/// between rounds: one round may take minutes.
pub fn trace_with(profile: &Profile, job: &Job, stop: &dyn Fn() -> bool, heard: &mut dyn FnMut(&Round)) -> Result<Traced, String> {
    let mut ask = |wire: &[serde_json::Value]| {
        let ctx = ai::Context { instructions: SYSTEM.into(), ..Default::default() };
        let mut request = ai::chat_request_with(profile, &ctx, wire, &[], &[])?;
        // No documents here, and an empty text block is refused.
        if profile.protocol == ai::Protocol::Anthropic { request.body["system"] = serde_json::json!(SYSTEM) }
        answer(request, profile.protocol, stop).map_err(|why| if ai::image_unsupported(&why) { format!("「{}」不能看图，画不了。请在「设置 › AI」里把助手的模型换成能看图的，越强的模型画得越像。", profile.model.trim()) } else { why })
    };
    let mut traced = vectorize::run(job, profile.protocol, &mut ask, &mut draw, stop, heard)?;
    traced.model = profile.model.trim().to_string();
    Ok(traced)
}

/// A model's whole answer. Stopped, it is let go of where it is: nobody hears the stream any more, and it ends.
fn answer(request: ai::HttpRequest, protocol: ai::Protocol, stop: &dyn Fn() -> bool) -> Result<String, String> {
    let (sender, events) = async_channel::unbounded();
    std::thread::spawn(move || crate::stream_chat(request, protocol, sender));
    let mut text = String::new();
    loop {
        if stop() { return Err("已经停止。".into()) }
        match events.try_recv() {
            Ok(ChatEvent::Text(more)) => text.push_str(&more),
            Ok(ChatEvent::Retrying(..) | ChatEvent::Used(_)) => {}
            Ok(ChatEvent::Error(why)) => return Err(why),
            Ok(ChatEvent::Done(turn)) => return ai::stop_note(&turn.stop).map_or(Ok(text), |note| Err(note.to_string())),
            Err(async_channel::TryRecvError::Empty) => std::thread::sleep(LOOK),
            Err(async_channel::TryRecvError::Closed) => return Err("模型的回答没有结束就断了。".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};

    const HEAD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 80 40\">";

    /// A service that answers these texts one after another, in chat completions, and gives back what it was asked.
    fn service(replies: Vec<String>) -> (Profile, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let profile = Profile { protocol: ai::Protocol::OpenAI, base_url: format!("http://{}", listener.local_addr().unwrap()), api_key: "k".into(), model: "painter".into(), proxy: "direct".into(), ..Default::default() };
        let served = std::thread::spawn(move || {
            replies.into_iter().map(|reply| {
                let (mut stream, _) = listener.accept().unwrap();
                let (mut asked, mut buffer) = (vec![], [0u8; 65536]);
                loop {
                    let read = stream.read(&mut buffer).unwrap();
                    asked.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&asked);
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let length: usize = head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse().unwrap())).unwrap_or(0);
                    if read == 0 || body.len() >= length { break }
                }
                let event = serde_json::json!({"choices": [{"delta": {"content": reply}, "finish_reason": "stop"}]});
                let body = format!("data: {event}\n\ndata: [DONE]\n\n");
                write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
                String::from_utf8_lossy(&asked).into_owned()
            }).collect()
        });
        (profile, served)
    }

    fn picture() -> Vec<u8> {
        let drawn = draw(&format!("{HEAD}<rect x=\"10\" y=\"10\" width=\"50\" height=\"20\" fill=\"#c00\"/></svg>"), 80, 40).unwrap();
        assert_eq!((drawn.get_pixel(30, 20).0, drawn.get_pixel(2, 2).0), ([204, 0, 0], [255, 255, 255]));
        let mut bytes = std::io::Cursor::new(vec![]);
        drawn.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn a_model_draws_looks_and_corrects() {
        let (profile, served) = service(vec![format!("{HEAD}<rect x=\"10\" y=\"10\" width=\"20\" height=\"20\" fill=\"#c00\"/></svg>"), "<<<<\nwidth=\"20\"\n====\nwidth=\"50\"\n>>>>".into(), "DONE".into()]);
        let mut rounds = vec![];
        let traced = trace_with(&profile, &Job { picture: &picture(), rounds: 6, wish: "字体用 Arial" }, &|| false, &mut |round| rounds.push(round.clone())).unwrap();
        assert_eq!((traced.ended, traced.model.as_str(), rounds.len()), (vectorize::Ended::Done, "painter", 2));
        assert!(traced.likeness > 99.9 && traced.svg.contains("width=\"50\""), "{}", traced.likeness);
        let asked = served.join().unwrap();
        assert!(asked[0].contains("字体用 Arial") && asked[0].contains("data:image/png;base64,") && asked[0].contains("0 0 80 40"));
        // The file as the window shows it.
        let path = std::env::temp_dir().join(format!("wisp-svg-{}.svg", wisp_core::model::new_id("T")));
        std::fs::write(&path, &traced.svg).unwrap();
        let png = image::load_from_memory(&shown(&path).unwrap()).unwrap();
        assert_eq!((png.width(), png.height()), (1600, 800));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn a_run_is_stopped_while_the_model_answers() {
        // A service that takes the question and never says anything.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let profile = Profile { protocol: ai::Protocol::OpenAI, base_url: format!("http://{}", listener.local_addr().unwrap()), api_key: "k".into(), model: "m".into(), proxy: "direct".into(), ..Default::default() };
        let taken = Arc::new(AtomicBool::new(false));
        let seen = taken.clone();
        std::thread::spawn(move || { let held = listener.accept(); seen.store(true, Ordering::SeqCst); std::thread::sleep(Duration::from_secs(5)); drop(held) });
        let started = std::time::Instant::now();
        let stopped = trace_with(&profile, &Job { picture: &picture(), rounds: 6, wish: "" }, &|| taken.load(Ordering::SeqCst), &mut |_| {});
        assert!(stopped.unwrap_err().contains("停止") && started.elapsed() < Duration::from_secs(4));
    }
}
