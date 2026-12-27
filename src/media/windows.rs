//! Windows: the system's own player (`Windows.Media.Playback`), for sound. Its pictures would have to be drawn by
//! GPUI's `surface`, which draws nothing there yet, so a video is not asked for (`wisp_core::media::plays`).

use super::{Opened, Opening};
use gpui::{AnyElement, Empty, IntoElement};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::core::HSTRING;

/// There is none yet.
pub enum Picture {}

/// What is held in memory at most: an hour of uncompressed stereo sound is 600 MB.
const MOST: u64 = 700 * 1024 * 1024;

/// The file's bytes. Read whole, the file is not held while it plays: a paper can be moved and its attachment removed,
/// which Windows refuses for a file in use, and a path of any length or on a share is as good as another.
pub struct Source {
    stream: InMemoryRandomAccessStream,
    kind: HSTRING,
}

fn said(err: windows::core::Error) -> String {
    err.message()
}

impl Source {
    pub fn read(path: &Path) -> Result<Source, String> {
        let size = std::fs::metadata(path).map_err(|err| err.to_string())?.len();
        if size > MOST { return Err(format!("{size} bytes")) }
        let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
        let stream = InMemoryRandomAccessStream::new().map_err(said)?;
        let writer = DataWriter::CreateDataWriter(&stream).map_err(said)?;
        for piece in bytes.chunks(16 * 1024 * 1024) {
            writer.WriteBytes(piece).map_err(said)?;
            writer.StoreAsync().map_err(said)?.get().map_err(said)?;
        }
        writer.DetachStream().map_err(said)?;
        stream.Seek(0).map_err(said)?;
        let ending = path.extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default();
        let kind = match ending.as_str() {
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "aac" => "audio/aac",
            "flac" => "audio/flac",
            "wma" => "audio/x-ms-wma",
            _ => "audio/wav",
        };
        Ok(Source { stream, kind: kind.into() })
    }
}

pub struct Player {
    player: MediaPlayer,
    failed: Arc<AtomicBool>,
}

fn span(seconds: f64) -> TimeSpan {
    TimeSpan { Duration: (seconds.max(0.) * 1e7).round() as i64 }
}

impl Player {
    /// An edition of Windows without its media features (N) has no player: the file goes to the application there is.
    pub fn open(source: Source, _video: bool) -> Result<Player, String> {
        let player = MediaPlayer::new().map_err(said)?;
        // Not in the system's media keys and its card of what plays: this is an attachment looked at, not a music player.
        if let Ok(keys) = player.CommandManager() { keys.SetIsEnabled(false).ok(); }
        player.SetAutoPlay(false).map_err(said)?;
        let failed = Arc::new(AtomicBool::new(false));
        let heard = failed.clone();
        player
            .MediaFailed(&TypedEventHandler::new(move |_, _| {
                heard.store(true, Ordering::SeqCst);
                Ok(())
            }))
            .map_err(said)?;
        let media = MediaSource::CreateFromStream(&source.stream, &source.kind).map_err(said)?;
        player.SetSource(&media).map_err(said)?;
        Ok(Player { player, failed })
    }

    pub fn opening(&self) -> Opening {
        if self.failed.load(Ordering::SeqCst) { return Opening::Failed }
        let length = self.player.PlaybackSession().and_then(|session| session.NaturalDuration()).map_or(0., |length| length.Duration as f64 / 1e7);
        if length > 0. { Opening::Ready(Opened { length, shape: None }) } else { Opening::Waiting }
    }

    pub fn play(&self) {
        self.player.Play().ok();
    }

    pub fn pause(&self) {
        self.player.Pause().ok();
    }

    pub fn playing(&self) -> bool {
        let state = self.player.PlaybackSession().and_then(|session| session.PlaybackState());
        state.is_ok_and(|state| [MediaPlaybackState::Playing, MediaPlaybackState::Buffering, MediaPlaybackState::Opening].contains(&state))
    }

    pub fn at(&self) -> f64 {
        self.player.PlaybackSession().and_then(|session| session.Position()).map_or(0., |at| at.Duration as f64 / 1e7)
    }

    pub fn seek(&self, to: f64) {
        if let Ok(session) = self.player.PlaybackSession() { session.SetPosition(span(to)).ok(); }
    }

    pub fn set_speed(&mut self, speed: f32) {
        if let Ok(session) = self.player.PlaybackSession() { session.SetPlaybackRate(f64::from(speed)).ok(); }
    }

    pub fn set_volume(&self, volume: f32) {
        self.player.SetVolume(f64::from(volume)).ok();
    }

    pub fn picture(&self) -> Option<Picture> {
        None
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.player.Close().ok();
    }
}

pub fn drawn(_: &Picture) -> AnyElement {
    Empty.into_any_element()
}
