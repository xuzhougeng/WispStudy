//! Elsewhere nothing plays in the window (`wisp_core::media::plays` says so before it comes to this).

use super::Opening;
use gpui::{AnyElement, Empty, IntoElement};
use std::path::Path;

pub enum Picture {}

pub struct Source;

impl Source {
    pub fn read(_: &Path) -> Result<Source, String> {
        Err("nothing plays here".into())
    }
}

pub struct Player;

impl Player {
    pub fn open(_: Source, _video: bool) -> Result<Player, String> {
        Err("nothing plays here".into())
    }

    pub fn opening(&self) -> Opening {
        Opening::Failed
    }

    pub fn play(&self) {}

    pub fn pause(&self) {}

    pub fn playing(&self) -> bool {
        false
    }

    pub fn at(&self) -> f64 {
        0.
    }

    pub fn seek(&self, _: f64) {}

    pub fn set_speed(&mut self, _: f32) {}

    pub fn set_volume(&self, _: f32) {}

    pub fn picture(&self) -> Option<Picture> {
        None
    }
}

pub fn drawn(_: &Picture) -> AnyElement {
    Empty.into_any_element()
}
