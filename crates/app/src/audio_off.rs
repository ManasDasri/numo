//! Calls need the Mac's echo-cancelling audio engine. Until Windows has one, this stands in for
//! `audio.rs` with a mic that never starts, and the call button stays hidden there.

use std::time::Instant;

use gpui_kit::component::speech::{AudioFormat, AudioInput, AudioSink, SpeechError};
use gpui_kit::*;

pub const RATE: u32 = 24_000;
const NONE: &str = "Calls only work on a Mac for now.";

#[derive(Clone)]
pub struct Audio;

impl Audio {
    pub fn new(_: &mut App) -> (Self, Option<String>) {
        (Self, Some(NONE.into()))
    }

    pub fn restart(&self, _: &mut App) -> Result<(), String> {
        Err(NONE.into())
    }

    pub fn running(&self) -> bool {
        false
    }

    pub fn echo_cancelled(&self) -> bool {
        false
    }

    pub fn listen(&self, _: bool) {}

    pub fn play(&self, _: &[f32]) -> Option<async_channel::Receiver<()>> {
        None
    }

    pub fn pause(&self, _: bool) {}

    pub fn hush(&self) {}

    pub fn close(&self) {}

    pub fn voice(&self) -> Vec<(bool, Instant)> {
        Vec::new()
    }

    pub fn turn_audio(&self) -> Vec<f32> {
        Vec::new()
    }

    pub fn clear_turn(&self) {}

    pub fn start_turn(&self, _: Instant) {}

    pub fn voice_now(&self) -> bool {
        false
    }
}

impl AudioInput for Audio {
    fn start(
        &self,
        _: AudioFormat,
        _: AudioSink,
        _: &mut App,
    ) -> Result<Subscription, SpeechError> {
        Err(SpeechError::NoInputDevice)
    }
}
