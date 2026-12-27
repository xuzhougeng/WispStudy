//! macOS: AVFoundation. The player gives the sound out by itself; the pictures are asked for one at a time
//! (`AVPlayerItemVideoOutput`) in the one layout GPUI's `surface` takes, and drawn by the window as any element is, so
//! menus and tips stand over them.

use super::{Opened, Opening};
use core_foundation::base::TCFType;
use core_video::pixel_buffer::{CVPixelBuffer, CVPixelBufferRef, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange};
use gpui::{AnyElement, IntoElement, ObjectFit, Styled, surface};
use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSString, NSURL};
use std::path::{Path, PathBuf};

pub type Picture = CVPixelBuffer;

/// `CMTime`: `value / timescale` seconds.
#[repr(C)]
#[derive(Clone, Copy)]
struct Time {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

unsafe impl Encode for Time {
    const ENCODING: Encoding = Encoding::Struct("?", &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING]);
}

unsafe impl RefEncode for Time {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

impl Time {
    /// Exact: a frame of a video is gone to by it.
    const ZERO: Time = Time { value: 0, timescale: 1, flags: 1, epoch: 0 };

    fn of(seconds: f64) -> Time {
        Time { value: (seconds.max(0.) * 60_000.).round() as i64, timescale: 60_000, flags: 1, epoch: 0 }
    }

    /// Nothing for a time that is none (the length of a file that does not say it).
    fn seconds(self) -> Option<f64> {
        // Valid, and neither an infinity nor indefinite.
        (self.flags & 0b11101 == 1 && self.timescale > 0).then(|| self.value as f64 / f64::from(self.timescale))
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    width: f64,
    height: f64,
}

unsafe impl Encode for Size {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

/// `CGAffineTransform`: how a camera held on its side says its pictures are to be turned.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Turn([f64; 6]);

unsafe impl Encode for Turn {
    const ENCODING: Encoding = Encoding::Struct("CGAffineTransform", &[f64::ENCODING; 6]);
}

#[repr(C)]
struct Buffer([u8; 0]);

unsafe impl RefEncode for Buffer {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CVBuffer", &[]));
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeVideo: &'static NSString;
    static AVAudioTimePitchAlgorithmTimeDomain: &'static NSString;
    static AVVideoColorPropertiesKey: &'static NSString;
    static AVVideoColorPrimariesKey: &'static NSString;
    static AVVideoColorPrimaries_ITU_R_709_2: &'static NSString;
    static AVVideoTransferFunctionKey: &'static NSString;
    static AVVideoTransferFunction_ITU_R_709_2: &'static NSString;
    static AVVideoYCbCrMatrixKey: &'static NSString;
    static AVVideoYCbCrMatrix_ITU_R_601_4: &'static NSString;
}

/// The file, as it is taken off the window's thread: AVFoundation reads it by itself.
pub struct Source(PathBuf);

impl Source {
    pub fn read(path: &Path) -> Result<Source, String> {
        Ok(Source(path.to_path_buf()))
    }
}

pub struct Player {
    item: Retained<AnyObject>,
    player: Retained<AnyObject>,
    /// Where the pictures come from, for a video.
    pictures: Option<Retained<AnyObject>>,
    speed: f32,
}

fn table() -> Retained<AnyObject> {
    unsafe { msg_send![class!(NSMutableDictionary), dictionary] }
}

fn put(table: &AnyObject, key: &NSString, value: &AnyObject) {
    let () = unsafe { msg_send![table, setObject: value, forKey: key] };
}

/// The pictures as GPUI's `surface` takes them: two planes, full range, in memory the graphics card reads. Its shader
/// turns them into colours by the matrix of BT.601 whatever they are, so they are asked for by that one: a video in high
/// definition, which is BT.709, would come out with its reds and greens off.
fn output() -> Retained<AnyObject> {
    let (settings, colours) = (table(), table());
    unsafe {
        put(&colours, AVVideoColorPrimariesKey, AVVideoColorPrimaries_ITU_R_709_2);
        put(&colours, AVVideoTransferFunctionKey, AVVideoTransferFunction_ITU_R_709_2);
        put(&colours, AVVideoYCbCrMatrixKey, AVVideoYCbCrMatrix_ITU_R_601_4);
        put(&settings, AVVideoColorPropertiesKey, &colours);
        let layout: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithUnsignedInt: kCVPixelFormatType_420YpCbCr8BiPlanarFullRange];
        put(&settings, &NSString::from_str("PixelFormatType"), &layout);
        let yes: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: true];
        put(&settings, &NSString::from_str("MetalCompatibility"), &yes);
        put(&settings, &NSString::from_str("IOSurfaceProperties"), &table());
        let made: Allocated<AnyObject> = msg_send![class!(AVPlayerItemVideoOutput), alloc];
        msg_send![made, initWithOutputSettings: &*settings]
    }
}

impl Player {
    pub fn open(source: Source, video: bool) -> Result<Player, String> {
        let url = NSURL::from_file_path(&source.0).ok_or("not a path")?;
        unsafe {
            let item: Retained<AnyObject> = msg_send![class!(AVPlayerItem), playerItemWithURL: &*url];
            let () = msg_send![&item, setAudioTimePitchAlgorithm: AVAudioTimePitchAlgorithmTimeDomain];
            let pictures = video.then(output);
            if let Some(pictures) = &pictures { let () = msg_send![&item, addOutput: &**pictures]; }
            let player: Retained<AnyObject> = msg_send![class!(AVPlayer), playerWithPlayerItem: &*item];
            // The file is here: there is nothing to wait for before it plays.
            let () = msg_send![&player, setAutomaticallyWaitsToMinimizeStalling: false];
            Ok(Player { item, player, pictures, speed: 1. })
        }
    }

    /// How the opening stands. A file that opens while the system has no decoder for its pictures is one it cannot play.
    pub fn opening(&self) -> Opening {
        let status: isize = unsafe { msg_send![&self.item, status] };
        match status {
            0 => Opening::Waiting,
            1 => self.opened().map_or(Opening::Failed, Opening::Ready),
            _ => Opening::Failed,
        }
    }

    fn opened(&self) -> Option<Opened> {
        let length = unsafe { let time: Time = msg_send![&self.item, duration]; time }.seconds().filter(|length| *length > 0.)?;
        if self.pictures.is_none() { return Some(Opened { length, shape: None }) }
        unsafe {
            let asset: Retained<AnyObject> = msg_send![&self.item, asset];
            let tracks: Retained<AnyObject> = msg_send![&asset, tracksWithMediaType: AVMediaTypeVideo];
            let track: Option<Retained<AnyObject>> = msg_send![&tracks, firstObject];
            // A file of a video's kind with sound alone.
            let Some(track) = track else { return Some(Opened { length, shape: None }) };
            let decodable: bool = msg_send![&track, isDecodable];
            if !decodable { return None }
            // Filmed with the phone upright: the pictures come lying unless the system is asked to turn them.
            let turn: Turn = msg_send![&track, preferredTransform];
            if turn.0[..4] != [1., 0., 0., 1.] {
                let turned: Option<Retained<AnyObject>> = msg_send![class!(AVVideoComposition), videoCompositionWithPropertiesOfAsset: &*asset];
                if let Some(turned) = turned { let () = msg_send![&self.item, setVideoComposition: &*turned]; }
            }
            let shape: Size = msg_send![&self.item, presentationSize];
            Some(Opened { length, shape: Some((shape.width as f32, shape.height as f32)).filter(|(w, h)| *w > 0. && *h > 0.) })
        }
    }

    pub fn play(&self) {
        let () = unsafe { msg_send![&self.player, setRate: self.speed] };
    }

    pub fn pause(&self) {
        let () = unsafe { msg_send![&self.player, pause] };
    }

    pub fn playing(&self) -> bool {
        let rate: f32 = unsafe { msg_send![&self.player, rate] };
        rate != 0.
    }

    /// The second being heard.
    pub fn at(&self) -> f64 {
        let at: Time = unsafe { msg_send![&self.item, currentTime] };
        at.seconds().unwrap_or(0.)
    }

    /// To the very picture of that second, not the nearest one stored whole.
    pub fn seek(&self, to: f64) {
        let () = unsafe { msg_send![&self.player, seekToTime: Time::of(to), toleranceBefore: Time::ZERO, toleranceAfter: Time::ZERO] };
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed;
        if self.playing() { self.play() }
    }

    pub fn set_volume(&self, volume: f32) {
        let () = unsafe { msg_send![&self.player, setVolume: volume] };
    }

    /// The picture of now, when it is another than the one given last.
    pub fn picture(&self) -> Option<Picture> {
        let pictures = self.pictures.as_ref()?;
        let made = unsafe {
            let now: Time = msg_send![&self.item, currentTime];
            let new: bool = msg_send![pictures, hasNewPixelBufferForItemTime: now];
            if !new { return None }
            let made: *const Buffer = msg_send![pictures, copyPixelBufferForItemTime: now, itemTimeForDisplay: std::ptr::null_mut::<Time>()];
            if made.is_null() { return None }
            CVPixelBuffer::wrap_under_create_rule(made as CVPixelBufferRef)
        };
        // `surface` ends the app over any other layout.
        (made.get_pixel_format() == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange).then_some(made)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.pause();
    }
}

/// A picture over the whole of the element it is put in, whose proportions are the video's.
pub fn drawn(picture: &Picture) -> AnyElement {
    surface(picture.clone()).object_fit(ObjectFit::Fill).size_full().into_any_element()
}
