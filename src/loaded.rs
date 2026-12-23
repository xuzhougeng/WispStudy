//! Pictures made off the main thread the first time they are drawn and kept while they are drawn: a formula, a diagram,
//! a picture in a conversation, a file's picture (`docs/dev/app.md`, "Pictures kept while drawn").
//!
//! GPUI's own way (`window.use_asset`, and `img` of a path or an `Image`) keeps every picture it ever loaded, its pixels
//! and its texture in the window's atlas, for as long as the app runs: each formula, diagram and picture looked at once
//! stayed. Here what they weigh together is kept under `BUDGET`: past it, the pictures drawn longest ago go, out of the
//! atlas too (`ui::let_go`), and one asked for again is made again. One drawn within `RECENT` stays, being on screen.

use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the pictures kept may weigh together, in bytes of their pixels.
const BUDGET: usize = 256 << 20;
/// A picture drawn this lately is not let go of, however much is kept: it is on screen.
const RECENT: Duration = Duration::from_secs(2);
/// How many pictures that could not be made are remembered, so as not to be tried in every frame.
const FAILED_MOST: usize = 256;

/// The making of a picture, off the main thread: its pixels, BGRA as the window draws them, or why there are none.
type Job = Box<dyn FnOnce() -> Result<Arc<RenderImage>, String> + Send>;
/// What gives the `Job` of a picture, on the main thread (GPUI lends what draws an SVG there, under a type it does not
/// name, so it is taken into the job and never named here).
type Make = Arc<dyn Fn(&App) -> Job>;

enum Entry {
    /// Being made; the views that asked are drawn again when it is there.
    Making(Vec<EntityId>),
    Ready { image: Arc<RenderImage>, bytes: usize, drawn: Instant },
    Failed(Arc<str>),
}

#[derive(Default)]
struct Kept {
    entries: HashMap<u64, Entry>,
    /// What the `Ready` entries weigh together.
    bytes: usize,
    failed: usize,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

/// The picture `key` stands for (what it is made of, hashed), made by `make` the first time it is drawn.
pub fn source(key: impl Hash, make: impl Fn() -> Result<Arc<RenderImage>, String> + Send + Sync + 'static) -> ImageSource {
    let make = Arc::new(make);
    made_by(key, Arc::new(move |_| {
        let make = make.clone();
        Box::new(move || make())
    }))
}

/// A picture in its file's format (a picture in a conversation, pasted or cut out), as `img` of the `Image` decodes it.
pub fn encoded(image: &Arc<Image>) -> ImageSource {
    let image = image.clone();
    made_by(("encoded", image.id()), Arc::new(move |cx| {
        let (image, svg) = (image.clone(), cx.svg_renderer());
        Box::new(move || image.to_image_data(svg).map_err(|err| err.to_string()))
    }))
}

/// The picture in the file at `path`, as `img` of the path decodes it.
pub fn file(path: PathBuf) -> ImageSource {
    made_by(("file", path.clone()), Arc::new(move |cx| {
        let (path, svg) = (path.clone(), cx.svg_renderer());
        Box::new(move || {
            let bytes = std::fs::read(&path).map_err(|err| err.to_string())?;
            Image::from_bytes(format_of(&bytes)?, bytes).to_image_data(svg).map_err(|err| err.to_string())
        })
    }))
}

/// A picture inside another file (an EPUB's), known by `key`: its bytes are had by `read`, off the main thread.
pub fn within(key: impl Hash, read: impl Fn() -> Option<Vec<u8>> + Send + Sync + 'static) -> ImageSource {
    let read = Arc::new(read);
    made_by(("within", key), Arc::new(move |cx| {
        let (read, svg) = (read.clone(), cx.svg_renderer());
        Box::new(move || {
            let bytes = read().ok_or("文件里没有这张图片")?;
            Image::from_bytes(format_of(&bytes)?, bytes).to_image_data(svg).map_err(|err| err.to_string())
        })
    }))
}

pub(crate) fn format_of(bytes: &[u8]) -> Result<ImageFormat, String> {
    let svg = || { let start = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes).trim_ascii_start(); start.starts_with(b"<").then_some(ImageFormat::Svg) };
    image::guess_format(bytes).ok().and_then(|format| ImageFormat::from_mime_type(format.to_mime_type())).or_else(svg).ok_or_else(|| "不认识的图片格式".to_string())
}

fn made_by(key: impl Hash, make: Make) -> ImageSource {
    let key = crate::memo::key(key);
    ImageSource::Custom(Arc::new(move |window, cx| load(key, &make, window, cx)))
}

/// The pixels of an `image` crate picture, straight RGBA or BGRA as given, as the window draws them.
pub fn render(picture: image::RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![image::Frame::new(picture)]))
}

fn load(key: u64, make: &Make, window: &mut Window, cx: &mut App) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
    let view = window.current_view();
    let found = KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        match kept.entries.get_mut(&key) {
            Some(Entry::Ready { image, drawn, .. }) => {
                *drawn = Instant::now();
                Some(Some(Ok(image.clone())))
            }
            Some(Entry::Failed(why)) => Some(Some(Err(ImageCacheError::Other(Arc::new(anyhow::anyhow!(why.to_string())))))),
            Some(Entry::Making(waiting)) => {
                if !waiting.contains(&view) { waiting.push(view) }
                Some(None)
            }
            None => {
                kept.entries.insert(key, Entry::Making(vec![view]));
                None
            }
        }
    });
    if let Some(found) = found { return found }
    let job = make(cx);
    let made = cx.background_executor().spawn(async move { job() });
    cx.spawn(async move |cx| {
        let made = made.await;
        let _ = cx.update(|cx| ready(key, made, cx));
    })
    .detach();
    None
}

/// A picture made: kept, those who asked drawn again, and the oldest let go of while the pictures weigh past `BUDGET`.
fn ready(key: u64, made: Result<Arc<RenderImage>, String>, cx: &mut App) {
    let (waiting, gone) = KEPT.with(|kept| {
        let kept = &mut *kept.borrow_mut();
        let entry = match made {
            Ok(image) => {
                let bytes = (0..image.frame_count()).filter_map(|frame| image.as_bytes(frame)).map(<[u8]>::len).sum::<usize>();
                kept.bytes += bytes;
                Entry::Ready { image, bytes, drawn: Instant::now() }
            }
            Err(why) => {
                if kept.failed >= FAILED_MOST {
                    kept.entries.retain(|_, entry| !matches!(entry, Entry::Failed(_)));
                    kept.failed = 0;
                }
                kept.failed += 1;
                Entry::Failed(why.into())
            }
        };
        let waiting = match kept.entries.insert(key, entry) {
            Some(Entry::Making(waiting)) => waiting,
            _ => vec![],
        };
        (waiting, trim(kept, BUDGET, Instant::now()))
    });
    crate::ui::let_go(gone, cx);
    for view in waiting { cx.notify(view) }
}

/// The pictures let go of so that what is kept weighs no more than `budget`, the one drawn longest ago first, none
/// drawn within `RECENT` of `now`.
fn trim(kept: &mut Kept, budget: usize, now: Instant) -> Vec<Arc<RenderImage>> {
    let mut gone = vec![];
    while kept.bytes > budget {
        let oldest = kept.entries.iter().filter_map(|(key, entry)| match entry {
            Entry::Ready { drawn, .. } if now.saturating_duration_since(*drawn) >= RECENT => Some((*key, *drawn)),
            _ => None,
        }).min_by_key(|(_, drawn)| *drawn);
        let Some((key, _)) = oldest else { break };
        if let Some(Entry::Ready { image, bytes, .. }) = kept.entries.remove(&key) {
            kept.bytes -= bytes;
            gone.push(image);
        }
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::{Entry, Kept, RECENT, render, trim};
    use std::time::Instant;

    fn picture(side: u32) -> std::sync::Arc<gpui::RenderImage> {
        render(image::RgbaImage::new(side, side))
    }

    #[test]
    fn the_oldest_go_and_those_on_screen_stay() {
        let now = Instant::now();
        let long_ago = now - RECENT * 10;
        let mut kept = Kept::default();
        // Four pictures of 400 bytes: two drawn long ago (the first the older), two just now.
        for (key, drawn) in [(1, long_ago), (2, long_ago + RECENT), (3, now), (4, now)] {
            kept.entries.insert(key, Entry::Ready { image: picture(10), bytes: 400, drawn });
            kept.bytes += 400;
        }
        kept.entries.insert(5, Entry::Making(vec![]));
        assert_eq!(trim(&mut kept, 1600, now).len(), 0);
        // One must go: the one drawn longest ago.
        assert_eq!(trim(&mut kept, 1200, now).len(), 1);
        assert!(!kept.entries.contains_key(&1) && kept.entries.contains_key(&2));
        // Past what is on screen, the rest of the old ones go and those on screen stay, over the budget.
        assert_eq!(trim(&mut kept, 0, now).len(), 1);
        assert_eq!(kept.bytes, 800);
        assert!(kept.entries.contains_key(&3) && kept.entries.contains_key(&4) && kept.entries.contains_key(&5));
    }
}
