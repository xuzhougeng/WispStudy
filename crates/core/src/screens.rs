//! Where a window stands on the screens of a computer, kept from one start to the next (`settings::Session`): the
//! library's window and the windows papers are read in. What the system says of its screens and of a window is
//! read by the app (`src/frames.rs`); on which screen a window opens, and where on it, is decided here.

use serde::{Deserialize, Serialize};

/// A screen as the system has it now. `id` is the same from one start to the next (the display's UUID; empty where
/// the system gives none). Its rectangle is in the coordinates the system gives a window's in: on macOS each
/// screen's own, from 0, 0; on Windows one plane for all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Where a window stood: its screen and its rectangle there. No width is "never kept".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    pub screen: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Empty for a window among others, `maximized` or `fullscreen`: the rectangle is then the one it goes back to.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub state: String,
}

/// A paper read in a window of its own when an earlier build was last seen (#194): the file read there and where the
/// window stood. Read, so that such a paper comes back, as a tab of the reading window (`TabKept`); no longer written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaperFrame {
    pub paper: String,
    pub file: String,
    pub frame: Frame,
}

/// A tab of the reading window when the app was last seen: a paper of a library, and the file of it that was read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabKept {
    pub library: String,
    pub paper: String,
    pub file: String,
}

/// How much of a window's top edge has to lie on its screen, and how far over the screen's lower edge, for the
/// window to be taken hold of there.
const HOLD: i32 = 120;
const STRIP: i32 = 40;
/// How far a window is moved down and right of one that stands where it would.
const STEP: i32 = 28;

impl Frame {
    pub fn kept(&self) -> bool {
        self.w > 0 && self.h > 0
    }

    /// The same window with another rectangle told of it. A system that says nothing of the rectangle a window
    /// filling the screen goes back to leaves the one known.
    pub fn moved(&self, now: Frame) -> Frame {
        if now.kept() || !self.kept() { return now }
        Frame { screen: now.screen, state: now.state, ..self.clone() }
    }
}

/// Where a window opens: which of `screens`, and its rectangle there. One that was kept opens where it stood while
/// its screen is still there, and brought back whole when the screen is smaller now or its top could not be
/// reached. With its screen gone it opens in the middle of `fallback` at the size kept, and one never kept at
/// `size`. It is never smaller than `least` unless the screen is. No screens at all (nothing to draw on) is the
/// size at 0, 0.
pub fn opens(kept: &Frame, size: (i32, i32), least: (i32, i32), screens: &[Screen], fallback: usize) -> (usize, Frame) {
    let (w, h) = if kept.kept() { (kept.w, kept.h) } else { size };
    let state = if kept.kept() { kept.state.clone() } else { String::new() };
    if screens.is_empty() { return (0, Frame { screen: String::new(), x: 0, y: 0, w, h, state }) }
    let at = screens.iter().position(|screen| kept.kept() && !kept.screen.is_empty() && screen.id == kept.screen);
    let on = at.unwrap_or(if fallback < screens.len() { fallback } else { 0 });
    let screen = &screens[on];
    let (w, h) = (w.max(least.0).min(screen.w), h.max(least.1).min(screen.h));
    let reached = kept.y >= screen.y && kept.y <= screen.y + screen.h - STRIP && kept.x + w >= screen.x + HOLD && kept.x <= screen.x + screen.w - HOLD;
    let (x, y) = match at {
        Some(_) if reached && (w, h) == (kept.w, kept.h) => (kept.x, kept.y),
        Some(_) => (kept.x.clamp(screen.x, screen.x + screen.w - w), kept.y.clamp(screen.y, screen.y + screen.h - h)),
        None => (screen.x + (screen.w - w) / 2, screen.y + (screen.h - h) / 2),
    };
    (on, Frame { screen: screen.id.clone(), x, y, w, h, state })
}

/// The screen a paper's window opens on when no place is kept for one: another than the library's window is on
/// while there is one (the largest of them, the first of equals), so that the paper is read beside the library and
/// not over it; else the library's.
pub fn beside(main: usize, screens: &[Screen]) -> usize {
    let mut best: Option<usize> = None;
    for (at, screen) in screens.iter().enumerate() {
        if at == main { continue }
        let area = |s: &Screen| i64::from(s.w) * i64::from(s.h);
        if best.is_none_or(|b| area(screen) > area(&screens[b])) { best = Some(at) }
    }
    best.unwrap_or(main)
}

/// A window opened where another stands covers it whole: it goes down and right by a title's height until its
/// corner is no other's, for as long as it is still whole on its screen.
pub fn clear_of(mut frame: Frame, taken: &[Frame], screen: &Screen) -> Frame {
    while taken.iter().any(|other| other.screen == frame.screen && (other.x, other.y) == (frame.x, frame.y)) && frame.x + STEP + frame.w <= screen.x + screen.w && frame.y + STEP + frame.h <= screen.y + screen.h {
        frame.x += STEP;
        frame.y += STEP;
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(id: &str, x: i32, y: i32, w: i32, h: i32) -> Screen {
        Screen { id: id.into(), x, y, w, h }
    }

    fn frame(id: &str, x: i32, y: i32, w: i32, h: i32) -> Frame {
        Frame { screen: id.into(), x, y, w, h, state: String::new() }
    }

    const SIZE: (i32, i32) = (1360, 860);
    const LEAST: (i32, i32) = (900, 560);

    #[test]
    fn a_window_never_kept_opens_in_the_middle_of_the_fallback() {
        let screens = [screen("a", 0, 0, 1920, 1080), screen("b", 1920, 0, 2560, 1440)];
        assert_eq!(opens(&Frame::default(), SIZE, LEAST, &screens, 0), (0, frame("a", 280, 110, 1360, 860)));
        assert_eq!(opens(&Frame::default(), SIZE, LEAST, &screens, 1), (1, frame("b", 2520, 290, 1360, 860)));
        // A fallback that is no screen is the first one; a screen smaller than the size holds the window whole.
        assert_eq!(opens(&Frame::default(), SIZE, LEAST, &[screen("s", 0, 0, 1280, 800)], 4), (0, frame("s", 0, 0, 1280, 800)));
        assert_eq!(opens(&Frame::default(), SIZE, LEAST, &[], 0), (0, frame("", 0, 0, 1360, 860)));
    }

    #[test]
    fn a_kept_window_opens_where_it_stood_on_its_screen() {
        let screens = [screen("a", 0, 0, 1920, 1080), screen("b", 1920, 0, 2560, 1440)];
        let kept = Frame { state: "maximized".into(), ..frame("b", 2100, 200, 1500, 900) };
        assert_eq!(opens(&kept, SIZE, LEAST, &screens, 0), (1, kept.clone()));
        // The screens in another order: it is found by its id, not its place among them.
        assert_eq!(opens(&kept, SIZE, LEAST, &[screens[1].clone(), screens[0].clone()], 1).0, 0);
        // Half over the edge to the next screen, as it was left: its top can be reached, so it stays.
        let over = frame("a", 1500, 300, 1000, 700);
        assert_eq!(opens(&over, SIZE, LEAST, &screens, 0), (0, over.clone()));
    }

    #[test]
    fn a_window_whose_screen_is_gone_comes_to_the_fallback_at_its_size() {
        let kept = Frame { state: "fullscreen".into(), ..frame("b", 2100, 200, 1500, 900) };
        let (on, now) = opens(&kept, SIZE, LEAST, &[screen("a", 0, 0, 1920, 1080)], 0);
        assert_eq!((on, now), (0, Frame { state: "fullscreen".into(), ..frame("a", 210, 90, 1500, 900) }));
        // A screen without an id is never the one a window was kept on.
        assert_eq!(opens(&frame("", 50, 50, 1000, 700), SIZE, LEAST, &[screen("", 0, 0, 1920, 1080)], 0).1, frame("", 460, 190, 1000, 700));
    }

    #[test]
    fn a_window_that_no_longer_fits_is_brought_back_whole() {
        // The screen has a lower resolution now: the size is cut to it and the corner pushed in.
        let small = [screen("a", 0, 0, 1280, 800)];
        assert_eq!(opens(&frame("a", 400, 100, 1500, 900), SIZE, LEAST, &small, 0).1, frame("a", 0, 0, 1280, 800));
        // Its top is under the screen's lower edge, or nearly all of it off to one side: nothing to take hold of.
        let screens = [screen("a", 0, 0, 1920, 1080)];
        assert_eq!(opens(&frame("a", 300, 1070, 1000, 700), SIZE, LEAST, &screens, 0).1, frame("a", 300, 380, 1000, 700));
        assert_eq!(opens(&frame("a", 1900, 100, 1000, 700), SIZE, LEAST, &screens, 0).1, frame("a", 920, 100, 1000, 700));
        assert_eq!(opens(&frame("a", -950, 100, 1000, 700), SIZE, LEAST, &screens, 0).1, frame("a", 0, 100, 1000, 700));
        // On a plane shared by the screens (Windows), the second screen's own corner is what it is pushed to.
        let plane = [screen("a", 0, 0, 1920, 1080), screen("b", 1920, -200, 1280, 1024)];
        assert_eq!(opens(&frame("b", 5000, 900, 1000, 700), SIZE, LEAST, &plane, 0).1, frame("b", 2200, 124, 1000, 700));
        // Kept smaller than a window may be: it opens at the least.
        assert_eq!(opens(&frame("a", 100, 100, 300, 200), SIZE, LEAST, &screens, 0).1, frame("a", 100, 100, 900, 560));
    }

    #[test]
    fn a_papers_window_opens_on_another_screen_than_the_librarys() {
        let one = [screen("a", 0, 0, 1920, 1080)];
        let three = [screen("a", 0, 0, 1920, 1080), screen("b", 0, 0, 1280, 800), screen("c", 0, 0, 2560, 1440)];
        assert_eq!((beside(0, &one), beside(0, &three), beside(2, &three), beside(1, &three[..2])), (0, 2, 0, 0));
        assert_eq!((beside(0, &[]), beside(0, &[one[0].clone(), one[0].clone(), one[0].clone()])), (0, 1));
    }

    #[test]
    fn a_window_opened_over_another_steps_aside() {
        let a = screen("a", 0, 0, 1920, 1080);
        let first = frame("a", 500, 40, 900, 900);
        assert_eq!(clear_of(first.clone(), &[], &a), first);
        assert_eq!(clear_of(first.clone(), std::slice::from_ref(&first), &a), frame("a", 528, 68, 900, 900));
        assert_eq!(clear_of(first.clone(), &[first.clone(), frame("a", 528, 68, 900, 900)], &a), frame("a", 556, 96, 900, 900));
        // The same corner on another screen is no window in the way, and at the screen's edge it stays where it is.
        assert_eq!(clear_of(first.clone(), &[frame("b", 500, 40, 900, 900)], &a), first);
        let low = frame("a", 500, 70, 900, 1000);
        assert_eq!(clear_of(low.clone(), std::slice::from_ref(&low), &a), low);
    }

    #[test]
    fn a_filled_screen_keeps_the_rectangle_it_goes_back_to() {
        let before = frame("a", 100, 80, 1200, 800);
        let filled = Frame { screen: "b".into(), state: "fullscreen".into(), ..Frame::default() };
        assert_eq!(before.moved(filled.clone()), Frame { screen: "b".into(), state: "fullscreen".into(), ..before.clone() });
        assert_eq!(before.moved(frame("a", 1, 2, 900, 600)), frame("a", 1, 2, 900, 600));
        assert_eq!(Frame::default().moved(filled.clone()), filled);
    }

    #[test]
    fn a_frame_is_written_without_what_it_has_not() {
        assert_eq!(serde_json::to_string(&frame("a", 1, 2, 3, 4)).unwrap(), r#"{"screen":"a","x":1,"y":2,"w":3,"h":4}"#);
        let read: PaperFrame = serde_json::from_str(r#"{"paper":"P1","frame":{"w":900,"h":600,"state":"maximized"}}"#).unwrap();
        assert_eq!(read, PaperFrame { paper: "P1".into(), file: String::new(), frame: Frame { w: 900, h: 600, state: "maximized".into(), ..Frame::default() } });
    }
}
