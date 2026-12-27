//! Where the windows stand on the screens: the library's window and the windows papers are read in (`reader.rs`)
//! open where they stood, on the screen they stood on, and where they are moved to is kept in `session.json`. What is read of the
//! system is here; on which screen a window opens and where on it is `wisp_core::screens`.

use crate::app::Workspace;
use gpui::*;
use std::rc::Rc;
use std::time::Duration;
use wisp_core::screens::{self, Frame, Screen};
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
    /// The window of a tab moved out (移到单独窗口) that was moved last, as a window among others: the next one opens there.
    pub reader: Frame,
    /// The reading window (`reading.rs`): it opens where it last stood.
    pub reading: Frame,
    /// The window a video plays in (`media.rs`): the next one opens there.
    pub player: Frame,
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

/// Whether the library's window filled its screen when it was last seen: opened off the screen (`background::start_away`),
/// it is made to when it first comes to the front.
pub fn filled() -> bool {
    !scripted() && Session::load(&wisp_core::settings::session_file()).window.state == "fullscreen"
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
        (self.frames.window, self.frames.reader, self.frames.reading, self.frames.player) = (kept.window, kept.reader, kept.tabs, kept.player);
        cx.observe_window_bounds(window, |this, window, cx| {
            let frame = frame_of(window, cx);
            this.frame_moved(frame, cx);
        })
        .detach();
    }

    /// The library's window was moved, sized, or made to fill its screen.
    pub(crate) fn frame_moved(&mut self, frame: Frame, cx: &mut Context<Self>) {
        self.frames.window = self.frames.window.moved(frame);
        self.frame_due(cx);
    }

    /// A window of papers was moved or sized: the reading window, which opens there again, or one a tab was moved
    /// out to, where the next such window opens (as a window among others, whatever this one fills now).
    pub(crate) fn reader_moved(&mut self, moved: AnyWindowHandle, frame: Frame, cx: &mut Context<Self>) {
        if self.reading.map(AnyWindowHandle::from) == Some(moved) {
            self.frames.reading = self.frames.reading.moved(frame);
        } else if frame.kept() {
            self.frames.reader = Frame { state: String::new(), ..frame };
        }
        self.frame_due(cx);
    }

    /// A video's window was moved or sized: the next one opens there, as a window among others.
    pub(crate) fn player_moved(&mut self, frame: Frame, cx: &mut Context<Self>) {
        if frame.kept() { self.frames.player = Frame { state: String::new(), ..frame } }
        self.frame_due(cx);
    }

    /// Where a window something plays in opens (`media.rs`): a video where one last stood, as large as the person had
    /// it; with no place kept, and for a sound, as large as `size` in the middle of another screen while there is one.
    pub(crate) fn player_opening(&self, sound: bool, size: (i32, i32), least: (i32, i32), away_from: Option<DisplayId>, taken: &[Frame], cx: &App) -> (WindowBounds, Option<DisplayId>) {
        let (kept, away_from) = if scripted() { (Frame::default(), None) } else if sound { (Frame::default(), away_from) } else { (self.frames.player.clone(), away_from) };
        let (bounds, display, _) = opening(&kept, size, least, away_from, taken, cx);
        (bounds, display)
    }

    fn frame_due(&mut self, cx: &mut Context<Self>) {
        self.frames.due = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AT_REST).await;
            // `keep_session` hears it and writes.
            this.update(cx, |_, cx| cx.notify()).ok();
        }));
    }

    /// Where the window of a tab moved out opens (`Workspace::tab_apart`): where such a window was last moved to, a
    /// step aside from the windows that stand there (`taken`: the one it was moved out of), and with no place kept
    /// in the middle of another screen than `away_from` (that window's) while there is one, so the two are read
    /// side by side.
    pub(crate) fn apart_opening(&self, away_from: Option<DisplayId>, taken: &[Frame], cx: &App) -> (WindowBounds, Option<DisplayId>) {
        let (bounds, display, _) = if scripted() { opening(&Frame::default(), READER_SIZE, READER_LEAST, None, taken, cx) } else { opening(&self.frames.reader, READER_SIZE, READER_LEAST, away_from, taken, cx) };
        (bounds, display)
    }

    /// Where a window of papers opens that is not one paper's: where `kept` says it stood, and never kept, in the
    /// middle of another screen than this window's while there is one.
    pub(crate) fn paper_opening_at(&self, kept: &Frame, window: &Window, cx: &App) -> (WindowBounds, Option<DisplayId>, Frame) {
        if scripted() { return opening(&Frame::default(), READER_SIZE, READER_LEAST, None, &[], cx) }
        opening(kept, READER_SIZE, READER_LEAST, window.display(cx).map(|display| display.id()), &[], cx)
    }

    /// The windows as `session.json` keeps them. Where the library's window and the windows of papers stand is kept
    /// whatever the settings say; the tabs of the reading window belong to where the window was (`restore`).
    pub(crate) fn frames_into(&self, session: &mut Session, restore: bool, cx: &App) {
        (session.window, session.reader, session.tabs, session.player) = (self.frames.window.clone(), self.frames.reader.clone(), self.frames.reading.clone(), self.frames.player.clone());
        if restore { (session.tab_papers, session.tab_on) = self.tabs_kept(cx) }
    }
}
