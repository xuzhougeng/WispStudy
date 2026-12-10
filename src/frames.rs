//! Where the windows stand on the screens: the library's window and the papers' own (`reader.rs`) open where they
//! stood, on the screen they stood on, and where they are moved to is kept in `session.json`. What is read of the
//! system is here; on which screen a window opens and where on it is `wisp_core::screens`.

use crate::app::Workspace;
use gpui::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use wisp_core::screens::{self, Frame, PaperFrame, Screen};
use wisp_core::settings::Session;

/// The library's window when its place was never kept, and the least it can be.
pub const MAIN_SIZE: (i32, i32) = (1360, 860);
pub const MAIN_LEAST: (i32, i32) = (900, 560);
/// A paper's window.
pub const READER_SIZE: (i32, i32) = (900, 1000);
pub const READER_LEAST: (i32, i32) = (480, 360);

/// How long a window has to stand still before its place is written: dragged, it says where it is with every step.
const AT_REST: Duration = Duration::from_millis(400);

/// Where the windows stand, as the system last said: what `Workspace::keep_session` writes.
#[derive(Default)]
pub struct Frames {
    /// The library's window.
    pub window: Frame,
    /// The paper's window moved last, as a window among others: the next one opens there.
    pub reader: Frame,
    /// The papers' windows, by paper. One that closed may still be here; the windows that are open say which count.
    pub readers: HashMap<String, Frame>,
    /// The reading window (`reading.rs`): it opens where it last stood.
    pub reading: Frame,
    /// The write that waits for a moved window to come to rest.
    due: Option<Task<()>>,
}

fn whole(pixels: Pixels) -> i32 {
    f32::from(pixels).round() as i32
}

fn screen_of(display: &Rc<dyn PlatformDisplay>) -> Screen {
    let bounds = display.bounds();
    Screen { id: display.uuid().map(|id| id.to_string()).unwrap_or_default(), x: whole(bounds.origin.x), y: whole(bounds.origin.y), w: whole(bounds.size.width), h: whole(bounds.size.height) }
}

/// Where a window stands now.
pub fn frame_of(window: &Window, cx: &App) -> Frame {
    let (bounds, state) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, ""),
        WindowBounds::Maximized(bounds) => (bounds, "maximized"),
        WindowBounds::Fullscreen(bounds) => (bounds, "fullscreen"),
    };
    let screen = window.display(cx).and_then(|display| display.uuid().ok()).map(|id| id.to_string()).unwrap_or_default();
    Frame { screen, x: whole(bounds.origin.x), y: whole(bounds.origin.y), w: whole(bounds.size.width), h: whole(bounds.size.height), state: state.into() }
}

/// What a window is opened with to stand where `screens::opens` puts it: its bounds, its screen, and the same as
/// a frame. With no place kept it opens in the middle of the first screen, or, `away_from` being the screen of the
/// window it is opened from, of another one while there is one; `taken` are the windows it must not cover whole.
pub fn opening(kept: &Frame, size: (i32, i32), least: (i32, i32), away_from: Option<DisplayId>, taken: &[Frame], cx: &App) -> (WindowBounds, Option<DisplayId>, Frame) {
    let displays = cx.displays();
    let screens: Vec<Screen> = displays.iter().map(screen_of).collect();
    let at = |id: DisplayId| displays.iter().position(|display| display.id() == id);
    let first = cx.primary_display().and_then(|display| at(display.id())).unwrap_or(0);
    let fallback = away_from.and_then(at).map_or(first, |main| screens::beside(main, &screens));
    let (on, frame) = screens::opens(kept, size, least, &screens, fallback);
    let frame = screens.get(on).map_or(frame.clone(), |screen| screens::clear_of(frame, taken, screen));
    let bounds = Bounds::new(point(px(frame.x as f32), px(frame.y as f32)), gpui::size(px(frame.w as f32), px(frame.h as f32)));
    let bounds = match frame.state.as_str() {
        "maximized" => WindowBounds::Maximized(bounds),
        "fullscreen" => WindowBounds::Fullscreen(bounds),
        _ => WindowBounds::Windowed(bounds),
    };
    (bounds, displays.get(on).map(|display| display.id()), frame)
}

/// A scripted debug start opens its windows as they always were, whatever was kept: its shots are of one size.
/// Unless `stand` is among its steps, which is how what is kept here is looked at without the keyboard taken.
fn scripted() -> bool {
    wisp_core::settings::env("DEV").is_some_and(|steps| !steps.split(',').any(|step| step.trim() == "stand"))
}

/// Where the library's window opens, before there is a workspace: where `session.json` says it stood.
pub fn main_opening(cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let kept = if scripted() { Frame::default() } else { Session::load(&wisp_core::settings::session_file()).window };
    let (bounds, display, _) = opening(&kept, MAIN_SIZE, MAIN_LEAST, None, &[], cx);
    (bounds, display)
}

/// Where a window opened beside another (新建窗口, `windows.rs`) stands: in the middle of another screen than `from`
/// is on while there is one, else of that one, a step aside from the windows (`taken`) that stand where it would.
pub fn another_opening(from: &Window, taken: &[Frame], cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let away_from = if scripted() { None } else { from.display(cx).map(|display| display.id()) };
    let (bounds, display, _) = opening(&Frame::default(), MAIN_SIZE, MAIN_LEAST, away_from, taken, cx);
    (bounds, display)
}

impl Workspace {
    /// Once the window is there: what was kept of the windows is known again, so that nothing of it is written
    /// over, and from now on the window says where it is moved to.
    pub(crate) fn watch_frames(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = Session::load(&wisp_core::settings::session_file());
        (self.frames.window, self.frames.reader, self.frames.reading) = (kept.window, kept.reader, kept.tabs);
        cx.observe_window_bounds(window, |this, window, cx| {
            let frame = frame_of(window, cx);
            this.frame_moved(None, frame, cx);
        })
        .detach();
    }

    /// A window was moved, sized, or made to fill its screen: the library's, or a paper's.
    pub(crate) fn frame_moved(&mut self, paper: Option<&str>, frame: Frame, cx: &mut Context<Self>) {
        match paper {
            None => self.frames.window = self.frames.window.moved(frame),
            Some(paper) => {
                let frame = self.frames.readers.get(paper).map_or(frame.clone(), |before| before.moved(frame));
                if frame.kept() { self.frames.reader = Frame { state: String::new(), ..frame.clone() } }
                self.frames.readers.insert(paper.to_string(), frame);
            }
        }
        self.frame_due(cx);
    }

    /// The reading window was moved or sized.
    pub(crate) fn reading_moved(&mut self, frame: Frame, cx: &mut Context<Self>) {
        self.frames.reading = self.frames.reading.moved(frame);
        self.frame_due(cx);
    }

    fn frame_due(&mut self, cx: &mut Context<Self>) {
        self.frames.due = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AT_REST).await;
            // `keep_session` hears it and writes.
            this.update(cx, |_, cx| cx.notify()).ok();
        }));
    }

    /// Where a paper's window opens. One of the last session's: where it stood. A new one: where such a window was
    /// last moved to, a step aside from one that stands there still, and with no place kept in the middle of
    /// another screen than this window's while there is one, so the paper is read beside the library.
    pub(crate) fn paper_opening(&self, kept: Option<&Frame>, window: &Window, cx: &App) -> (WindowBounds, Option<DisplayId>, Frame) {
        match kept {
            Some(kept) => opening(kept, READER_SIZE, READER_LEAST, None, &[], cx),
            None if scripted() => opening(&Frame::default(), READER_SIZE, READER_LEAST, None, &[], cx),
            None => {
                let open = self.lib.iter().flat_map(|lib| &lib.windows).filter(|open| !open.tab);
                let taken: Vec<Frame> = open.filter_map(|open| self.frames.readers.get(&open.paper).cloned()).collect();
                opening(&self.frames.reader, READER_SIZE, READER_LEAST, window.display(cx).map(|display| display.id()), &taken, cx)
            }
        }
    }

    /// Where a window of papers opens that is not one paper's: where `kept` says it stood, and never kept, in the
    /// middle of another screen than this window's while there is one.
    pub(crate) fn paper_opening_at(&self, kept: &Frame, window: &Window, cx: &App) -> (WindowBounds, Option<DisplayId>, Frame) {
        if scripted() { return opening(&Frame::default(), READER_SIZE, READER_LEAST, None, &[], cx) }
        opening(kept, READER_SIZE, READER_LEAST, window.display(cx).map(|display| display.id()), &[], cx)
    }

    /// The windows as `session.json` keeps them. The library's window and where a paper's opens are kept whatever
    /// the settings say; the papers read in windows of their own belong to where the window was (`restore`).
    pub(crate) fn frames_into(&self, session: &mut Session, restore: bool, cx: &App) {
        (session.window, session.reader, session.tabs) = (self.frames.window.clone(), self.frames.reader.clone(), self.frames.reading.clone());
        let Some(lib) = self.lib.as_ref().filter(|_| restore) else { return };
        // A tab of the reading window is a file handed over, not a window of this library's: it does not come back.
        session.readers = lib.windows.iter().filter(|open| !open.tab).map(|open| PaperFrame { paper: open.paper.clone(), file: open.view.read(cx).resource_id().to_string(), frame: self.frames.readers.get(&open.paper).cloned().unwrap_or_default() }).collect();
    }
}
