//! 视频和音频: which attachments the window plays itself, and the small sums of its player. What decodes them is the
//! system (AVFoundation on macOS, Windows.Media on Windows), so nothing is carried for it and what plays differs from
//! one system to the other: a file the system has no decoder for goes to the application the person has for it, as
//! before.

use crate::playback;
use crate::speech::SAMPLE_RATE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
}

/// The system the window runs on, as far as playing goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Mac,
    Windows,
    Other,
}

impl System {
    pub fn here() -> System {
        if cfg!(target_os = "macos") { System::Mac } else if cfg!(target_os = "windows") { System::Windows } else { System::Other }
    }
}

/// Whether a file of this format (`PaperFile::format`) is worth asking the system to play in the window, and as what.
/// The ending says only what is worth asking: an `.avi` may hold what macOS has no decoder for, which the player finds
/// out as it opens the file. Pictures on Windows wait for GPUI to draw them there: a video goes to the system's player.
pub fn plays(format: &str, system: System) -> Option<Kind> {
    let (video, audio): (&[&str], &[&str]) = match system {
        System::Mac => (&["mp4", "m4v", "mov", "qt", "mpg", "mpeg", "avi", "3gp"], &["mp3", "m4a", "aac", "wav", "aif", "aiff", "flac", "caf"]),
        System::Windows => (&[], &["mp3", "m4a", "aac", "wav", "flac", "wma"]),
        System::Other => (&[], &[]),
    };
    let is = |known: &[&str]| known.iter().any(|known| known.eq_ignore_ascii_case(format));
    if is(video) { Some(Kind::Video) } else if is(audio) { Some(Kind::Audio) } else { None }
}

/// A place in a file as a clock: `0:42`, `1:02:09`.
pub fn clock(seconds: f64) -> String {
    playback::clock(seconds.max(0.) as usize * SAMPLE_RATE as usize)
}

/// How far an arrow key goes: a supplementary movie is often a few seconds long, where five are most of it.
pub fn step(length: f64) -> f64 {
    if length < 60. { 1. } else { 5. }
}

/// The place a point `x` stands for on a bar from `left`, `width` wide, of something `length` long.
pub fn place(x: f32, left: f32, width: f32, length: f64) -> f64 {
    if width <= 0. { return 0. }
    f64::from(((x - left) / width).clamp(0., 1.)) * length
}

/// Heard or seen to its end: the next play starts over. The system stops a hair before the length it gave.
pub fn over(at: f64, length: f64) -> bool {
    at + 0.05 >= length
}

/// `shape` as large as it goes into `room`, its proportions kept.
pub fn fit(shape: (f32, f32), room: (f32, f32)) -> (f32, f32) {
    if shape.0 <= 0. || shape.1 <= 0. { return (0., 0.) }
    let scale = (room.0 / shape.0).min(room.1 / shape.1).max(0.);
    (shape.0 * scale, shape.1 * scale)
}

/// How large a video's picture is when its window first opens: as many points as it has pixels, a large one brought
/// down to `most` and a tiny one (a microscope's 256 × 256) up to at least `least` on one side.
pub fn opening_size(shape: (f32, f32), least: (f32, f32), most: (f32, f32)) -> (f32, f32) {
    let largest = fit(shape, most);
    if shape.0 > largest.0 { return largest }
    if shape.0 >= least.0 || shape.1 >= least.1 { return shape }
    fit(shape, least)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_plays_is_the_systems() {
        assert_eq!((plays("mp4", System::Mac), plays("MOV", System::Mac), plays("mp3", System::Mac)), (Some(Kind::Video), Some(Kind::Video), Some(Kind::Audio)));
        // Checked on macOS 27: AVFoundation opens none of these.
        for format in ["wmv", "webm", "mkv", "wma", "pdf", ""] { assert_eq!(plays(format, System::Mac), None, "{format}") }
        // No picture is drawn on Windows yet, and nothing plays elsewhere.
        assert_eq!((plays("mp4", System::Windows), plays("wma", System::Windows), plays("mp3", System::Other)), (None, Some(Kind::Audio), None));
    }

    #[test]
    fn places_and_clocks() {
        assert_eq!((clock(42.9), clock(-1.), clock(3729.)), ("0:42".into(), "0:00".into(), "1:02:09".into()));
        assert_eq!((place(150., 100., 200., 8.), place(0., 100., 200., 8.), place(900., 100., 200., 8.), place(5., 0., 0., 8.)), (2., 0., 8., 0.));
        assert_eq!((step(12.), step(600.)), (1., 5.));
        assert!(over(2.98, 3.) && over(3.1, 3.) && !over(2.5, 3.));
    }

    #[test]
    fn a_picture_keeps_its_proportions() {
        assert_eq!(fit((1920., 1080.), (960., 960.)), (960., 540.));
        assert_eq!(fit((0., 0.), (960., 960.)), (0., 0.));
        let opens = |shape| opening_size(shape, (480., 360.), (960., 720.));
        assert_eq!((opens((1920., 1080.)), opens((640., 480.)), opens((256., 256.)), opens((1080., 1920.))), ((960., 540.), (640., 480.), (360., 360.), (405., 720.)));
    }
}
