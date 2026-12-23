//! A call's audio on one engine: the mic with the Mac's echo cancellation, and the bot's voice
//! played through that same engine, so the canceller knows what to take out of the mic.

use std::{cell::RefCell, collections::VecDeque, ptr::NonNull, rc::Rc, time::Instant};

use numo_core::{
    features,
    vad::{Edge, Vad},
};

use block2::RcBlock;
use gpui_kit::component::speech::{AudioFormat, AudioInput, AudioSink, SpeechError};
use gpui_kit::*;
use objc2::{AllocAnyThread, rc::Retained, runtime::NSObjectProtocol, sel};
use objc2_avf_audio::{
    AVAudioEngine, AVAudioFormat, AVAudioPCMBuffer, AVAudioPlayerNode,
    AVAudioPlayerNodeCompletionCallbackType, AVAudioTime,
    AVAudioVoiceProcessingOtherAudioDuckingConfiguration,
    AVAudioVoiceProcessingOtherAudioDuckingLevel,
};

// The bot's voice comes as 24 kHz mono, from ElevenLabs and from the Mac alike.
pub const RATE: u32 = 24_000;
// The mic heard just before listening starts, so a first word isn't clipped: 400 ms at 16 kHz.
const PRE_ROLL: usize = 6_400;
// Chunks of mic sound waiting for the app, a few seconds' worth at most.
const BACKLOG: usize = 64;

// Cheap to clone: the call, its listening and its voice share one.
#[derive(Clone)]
pub struct Audio(Rc<Shared>);

struct Shared {
    engine: RefCell<Option<Engine>>,
    mic: RefCell<Mic>,
}

#[derive(Default)]
struct Mic {
    on: bool,
    // Sound from while nothing was listening, kept only in memory and only this long.
    ring: VecDeque<i16>,
    sink: Option<AudioSink>,
    // Whether there's a voice, from the echo-cancelled sound, and its edges not yet read.
    vad: Vad,
    since: Option<Instant>,
    edges: Vec<(bool, Instant)>,
    // The current turn's last 8 seconds, for the end-of-turn model. Memory only, never saved.
    turn: VecDeque<f32>,
}

struct Engine {
    engine: Retained<AVAudioEngine>,
    player: Retained<AVAudioPlayerNode>,
    format: Retained<AVAudioFormat>,
    echo_cancelled: bool,
    _heard: Task<()>,
}

impl Audio {
    pub fn new(cx: &mut App) -> (Self, Option<String>) {
        let audio = Audio(Rc::new(Shared { engine: RefCell::default(), mic: RefCell::default() }));
        audio.0.mic.borrow_mut().on = true;
        let trouble = audio.restart(cx).err();
        (audio, trouble)
    }

    // Builds the engine afresh, as after a device was plugged in or the Mac woke.
    pub fn restart(&self, cx: &mut App) -> Result<(), String> {
        self.close();
        let engine = Engine::start(Rc::downgrade(&self.0), cx)?;
        let on = self.0.mic.borrow().on;
        *self.0.engine.borrow_mut() = Some(engine);
        self.listen(on);
        Ok(())
    }

    pub fn running(&self) -> bool {
        // SAFETY: a property read on a live engine.
        self.0.engine.borrow().as_ref().is_some_and(|engine| unsafe { engine.engine.isRunning() })
    }

    pub fn echo_cancelled(&self) -> bool {
        self.0.engine.borrow().as_ref().is_none_or(|engine| engine.echo_cancelled)
    }

    // Muted, nothing is read from the mic and what was kept is thrown away.
    pub fn listen(&self, on: bool) {
        let mut mic = self.0.mic.borrow_mut();
        mic.on = on;
        if !on {
            (mic.ring, mic.sink, mic.turn) = (VecDeque::new(), None, VecDeque::new());
            // Unmuting starts afresh, so voice already going then is found as new.
            (mic.vad, mic.since) = (Vad::default(), None);
            mic.edges.clear();
        }
        if let Some(engine) = &*self.0.engine.borrow() {
            // SAFETY: a setter on the engine's own input node.
            unsafe { engine.engine.inputNode().setVoiceProcessingInputMuted(!on) };
        }
    }

    // Plays the samples and resolves once they've been heard, or the voice was stopped.
    pub fn play(&self, samples: &[f32]) -> Option<async_channel::Receiver<()>> {
        let engine = self.0.engine.borrow();
        let engine = engine.as_ref()?;
        let frames = u32::try_from(samples.len()).ok().filter(|&frames| frames > 0)?;
        let (done, heard) = async_channel::bounded(1);
        // SAFETY: a buffer in the player's own format, filled within its capacity.
        unsafe {
            let buffer = AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(
                AVAudioPCMBuffer::alloc(),
                &engine.format,
                frames,
            )?;
            buffer.setFrameLength(frames);
            let channel = (*buffer.floatChannelData()).as_ptr();
            std::ptr::copy_nonoverlapping(samples.as_ptr(), channel, samples.len());
            let block: RcBlock<dyn Fn(AVAudioPlayerNodeCompletionCallbackType)> =
                RcBlock::new(move |_| _ = done.try_send(()));
            engine.player.scheduleBuffer_completionCallbackType_completionHandler(
                &buffer,
                AVAudioPlayerNodeCompletionCallbackType::DataPlayedBack,
                RcBlock::as_ptr(&block),
            );
            engine.player.play();
        }
        Some(heard)
    }

    pub fn pause(&self, on: bool) {
        if let Some(engine) = &*self.0.engine.borrow() {
            // SAFETY: plain calls on the engine's own player.
            unsafe { if on { engine.player.pause() } else { engine.player.play() } }
        }
    }

    // Stops the voice and drops everything queued to play.
    pub fn hush(&self) {
        if let Some(engine) = &*self.0.engine.borrow() {
            // SAFETY: a plain call on the engine's own player.
            unsafe { engine.player.stop() };
        }
    }

    // Ends the call's audio at once: the mic is let go and nothing more plays.
    pub fn close(&self) {
        if let Some(engine) = self.0.engine.borrow_mut().take() {
            // SAFETY: plain calls on a live engine and its nodes.
            unsafe {
                engine.engine.inputNode().removeTapOnBus(0);
                engine.player.stop();
                engine.engine.stop();
            }
        }
        let mut mic = self.0.mic.borrow_mut();
        (mic.ring, mic.sink, mic.turn) = (VecDeque::new(), None, VecDeque::new());
        (mic.vad, mic.since) = (Vad::default(), None);
        mic.edges.clear();
    }

    // Voice starting (true) and stopping since last asked, with when each really happened.
    pub fn voice(&self) -> Vec<(bool, Instant)> {
        std::mem::take(&mut self.0.mic.borrow_mut().edges)
    }

    // The turn's sound so far, for the end-of-turn model.
    pub fn turn_audio(&self) -> Vec<f32> {
        self.0.mic.borrow().turn.iter().copied().collect()
    }

    // The turn's sound is dropped once the turn ends.
    pub fn clear_turn(&self) {
        self.0.mic.borrow_mut().turn.clear();
    }

    // A turn starts with voice at this moment: keep its sound from just before then on.
    pub fn start_turn(&self, at: Instant) {
        let mut mic = self.0.mic.borrow_mut();
        let back = at.elapsed().as_secs_f32() + 0.2;
        let over = mic.turn.len().saturating_sub((back * 16_000.) as usize);
        mic.turn.drain(..over);
    }

    pub fn voice_now(&self) -> bool {
        self.0.mic.borrow().vad.speaking()
    }
}

impl Engine {
    fn start(shared: std::rc::Weak<Shared>, cx: &mut App) -> Result<Self, String> {
        let (sound, heard) = async_channel::bounded::<Vec<f32>>(BACKLOG);
        // SAFETY: building and starting an engine on the main thread, with nodes it owns.
        let (engine, player, format, echo_cancelled, rate) = unsafe {
            let engine = AVAudioEngine::new();
            let input = engine.inputNode();
            // Without this the mic hears the bot. Some devices can't, and then headphones help.
            let echo_cancelled = input.setVoiceProcessingEnabled_error(true).is_ok();
            // Other apps' sound is lowered as little as the Mac allows while on a call.
            if echo_cancelled
                && input.respondsToSelector(sel!(setVoiceProcessingOtherAudioDuckingConfiguration:))
            {
                input.setVoiceProcessingOtherAudioDuckingConfiguration(
                    AVAudioVoiceProcessingOtherAudioDuckingConfiguration {
                        enableAdvancedDucking: false.into(),
                        duckingLevel: AVAudioVoiceProcessingOtherAudioDuckingLevel::Min,
                    },
                );
            }
            let player = AVAudioPlayerNode::new();
            engine.attachNode(&player);
            let format = AVAudioFormat::initStandardFormatWithSampleRate_channels(
                AVAudioFormat::alloc(),
                RATE.into(),
                1,
            )
            .ok_or("the Mac can't play the bot's voice")?;
            engine.connect_to_format(&player, &engine.mainMixerNode(), Some(&format));
            let rate = input.outputFormatForBus(0).sampleRate();
            // Runs on the audio thread, so it only copies the first channel and hands it over.
            let tap: RcBlock<dyn Fn(NonNull<AVAudioPCMBuffer>, NonNull<AVAudioTime>)> =
                RcBlock::new(move |buffer: NonNull<AVAudioPCMBuffer>, _| {
                    let buffer = buffer.as_ref();
                    let (frames, channels) =
                        (buffer.frameLength() as usize, buffer.floatChannelData());
                    if frames > 0 && !channels.is_null() {
                        let first = std::slice::from_raw_parts((*channels).as_ptr(), frames);
                        _ = sound.try_send(first.to_vec());
                    }
                });
            input.installTapOnBus_bufferSize_format_block(0, 1024, None, RcBlock::as_ptr(&tap));
            engine.prepare();
            if let Err(error) = engine.startAndReturnError() {
                input.removeTapOnBus(0);
                return Err(format!(
                    "the Mac's audio didn't start ({})",
                    error.localizedDescription()
                ));
            }
            (engine, player, format, echo_cancelled, rate)
        };
        let target = AudioFormat::default().sample_rate();
        let heard = cx.spawn(async move |cx| {
            let mut resample = Resample::new(rate, target);
            while let Ok(chunk) = heard.recv().await {
                let samples = resample.push(&chunk);
                let Some(shared) = shared.upgrade() else { break };
                let sink = {
                    let mut mic = shared.mic.borrow_mut();
                    if !mic.on {
                        continue;
                    }
                    let start = *mic.since.get_or_insert_with(Instant::now);
                    let sound: Vec<f32> = samples.iter().map(|&s| f32::from(s) / 32_768.).collect();
                    for edge in mic.vad.push(&sound) {
                        mic.edges.push(match edge {
                            Edge::On(at) => (true, start + at),
                            Edge::Off(at) => (false, start + at),
                        });
                    }
                    mic.turn.extend(&sound);
                    let over = mic.turn.len().saturating_sub(features::SAMPLES);
                    mic.turn.drain(..over);
                    if mic.sink.is_none() {
                        mic.ring.extend(&samples);
                        let over = mic.ring.len().saturating_sub(PRE_ROLL);
                        mic.ring.drain(..over);
                    }
                    mic.sink.clone()
                };
                if let Some(sink) = sink {
                    cx.update(|cx| sink.push(samples, cx));
                }
            }
        });
        Ok(Engine { engine, player, format, echo_cancelled, _heard: heard })
    }
}

impl AudioInput for Audio {
    fn start(
        &self,
        format: AudioFormat,
        sink: AudioSink,
        cx: &mut App,
    ) -> Result<Subscription, SpeechError> {
        if format != AudioFormat::default() {
            return Err(SpeechError::Unsupported);
        }
        if self.0.engine.borrow().is_none() {
            return Err(SpeechError::NoInputDevice);
        }
        let early: Vec<i16> = {
            let mut mic = self.0.mic.borrow_mut();
            mic.sink = Some(sink.clone());
            mic.ring.drain(..).collect()
        };
        if !early.is_empty() {
            sink.push(early, cx);
        }
        let shared = Rc::downgrade(&self.0);
        Ok(Subscription::new(move || {
            if let Some(shared) = shared.upgrade() {
                shared.mic.borrow_mut().sink = None;
            }
        }))
    }
}

// Turns the mic's rate into the recognizer's, averaging over each step so nothing above the new
// rate folds back into the speech.
struct Resample {
    step: f64,
    at: f64,
    carry: Vec<f32>,
}

impl Resample {
    fn new(from: f64, to: u32) -> Self {
        Resample { step: (from / f64::from(to)).max(0.01), at: 0., carry: Vec::new() }
    }

    fn push(&mut self, input: &[f32]) -> Vec<i16> {
        self.carry.extend_from_slice(input);
        let mut out = Vec::with_capacity((input.len() as f64 / self.step) as usize + 1);
        while self.at + self.step <= self.carry.len() as f64 {
            let from = self.at as usize;
            let to = ((self.at + self.step) as usize).max(from + 1);
            let mean = self.carry[from..to].iter().sum::<f32>() / (to - from) as f32;
            out.push((mean.clamp(-1., 1.) * f32::from(i16::MAX)) as i16);
            self.at += self.step;
        }
        let used = (self.at as usize).min(self.carry.len());
        self.carry.drain(..used);
        self.at -= used as f64;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Resample;

    #[test]
    fn the_mic_is_brought_to_the_recognizers_rate_without_losing_time() {
        for (from, chunk) in [(48_000., 480), (44_100., 441), (8_000., 80), (16_000., 160)] {
            let mut resample = Resample::new(from, 16_000);
            let tone: Vec<f32> = (0..chunk).map(|at| (at as f32 / 10.).sin() * 0.5).collect();
            let total: usize = (0..100).map(|_| resample.push(&tone).len()).sum();
            // A second of sound in, a second out, give or take a sample.
            assert!(total.abs_diff(16_000) <= 1, "{from}: {total}");
        }
        let mut resample = Resample::new(48_000., 16_000);
        assert!(resample.push(&[2.; 30]).iter().all(|&sample| sample == i16::MAX));
    }
}
