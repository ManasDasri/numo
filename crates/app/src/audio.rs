//! A call's audio on one engine: the mic with the Mac's echo cancellation, and the bot's voice
//! played through that same engine, so the canceller knows what to take out of the mic.

use std::{
    cell::RefCell,
    collections::VecDeque,
    ptr::NonNull,
    rc::Rc,
    time::{Duration, Instant},
};

use numo_core::{
    features,
    vad::{Edge, Vad},
};

use block2::RcBlock;
use gpui_kit::component::speech::{AudioFormat, AudioInput, AudioSink, SpeechError};
use gpui_kit::*;
use objc2::{AllocAnyThread, rc::Retained, runtime::NSObjectProtocol, sel};
use objc2_avf_audio::{
    AVAudioEngine, AVAudioFormat, AVAudioMixing, AVAudioPCMBuffer, AVAudioPlayerNode,
    AVAudioPlayerNodeCompletionCallbackType, AVAudioTime,
    AVAudioVoiceProcessingOtherAudioDuckingConfiguration,
    AVAudioVoiceProcessingOtherAudioDuckingLevel,
};

// With NUMO_VOICE_TRACE set, timings and levels go to stderr. Never words or sound.
pub fn trace(what: std::fmt::Arguments) {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("NUMO_VOICE_TRACE").is_some());
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    if *ON {
        eprintln!("{:>8.3} {what}", START.elapsed().as_secs_f64());
    }
}

// The bot's voice comes as 24 kHz mono, from ElevenLabs and from the Mac alike.
pub const RATE: u32 = 24_000;
// The mic heard just before listening starts, so a first word isn't clipped: 400 ms at 16 kHz.
const PRE_ROLL: usize = 6_400;
// Chunks of mic sound waiting for the app, a few seconds' worth at most.
const BACKLOG: usize = 64;

// Cheap to clone: the call, its listening and its voice share one.
#[derive(Clone, Default)]
pub struct Audio(Rc<Shared>);

#[derive(Default)]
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
    // Ignore queued callbacks from before mute, unmute or a microphone check.
    accept_from: Option<Instant>,
    edges: Vec<(bool, Instant)>,
    // Two seconds while idle, up to one minute while speaking. Never send a clipped
    // recording for review, since its missing prefix might contain a restriction.
    capturing: bool,
    clipped: bool,
    level: f32,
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
        let audio = Audio::default();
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
        if on {
            mic.accept_from = Some(Instant::now());
        } else {
            *mic = Mic::default();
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

    // Make room while we decide whether speech over the bot is an interruption.
    pub fn soften(&self, on: bool) {
        if let Some(engine) = &*self.0.engine.borrow() {
            // SAFETY: a setter on the live engine's player, used on the main thread.
            unsafe { engine.player.setVolume(if on { 0.32 } else { 1. }) };
        }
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
        *mic = Mic { on: mic.on, ..Mic::default() };
    }

    // Voice starting (true) and stopping since last asked, with when each really happened.
    pub fn voice(&self) -> Vec<(bool, Instant)> {
        std::mem::take(&mut self.0.mic.borrow_mut().edges)
    }

    // The turn's sound so far, for the end-of-turn model.
    pub fn turn_audio(&self) -> Vec<f32> {
        let mic = self.0.mic.borrow();
        mic.turn.range(mic.turn.len().saturating_sub(features::SAMPLES)..).copied().collect()
    }

    pub fn level(&self) -> f32 {
        self.0.mic.borrow().level
    }

    pub fn overlap(&self, start: Instant) -> Vec<f32> {
        let mic = self.0.mic.borrow();
        let samples = ((start.elapsed().as_secs_f32() + 0.25) * 16_000.) as usize;
        mic.turn.range(mic.turn.len().saturating_sub(samples)..).copied().collect()
    }

    pub fn recording(&self) -> Option<Vec<f32>> {
        let mic = self.0.mic.borrow();
        (mic.capturing && !mic.clipped).then(|| mic.turn.iter().copied().collect())
    }

    // The turn's sound is dropped once the turn ends.
    pub fn clear_turn(&self) {
        let mut mic = self.0.mic.borrow_mut();
        mic.turn.clear();
        (mic.capturing, mic.clipped) = (false, false);
    }

    // A turn starts with voice at this moment: keep its sound from just before then on.
    pub fn start_turn(&self, at: Option<Instant>) {
        let mut mic = self.0.mic.borrow_mut();
        if mic.capturing {
            return;
        }
        mic.capturing = true;
        // A caption can arrive before a voice edge, especially for a very soft onset.
        let Some(at) = at else { return };
        let back = at.elapsed().as_secs_f32() + 0.75;
        let over = mic.turn.len().saturating_sub((back * 16_000.) as usize);
        mic.turn.drain(..over);
    }

    pub fn voice_now(&self) -> bool {
        self.0.mic.borrow().vad.speaking()
    }
}

impl Mic {
    fn push(&mut self, samples: &[i16], end: Instant) {
        let sound: Vec<f32> = samples.iter().map(|&s| f32::from(s) / 32_768.).collect();
        for edge in self.vad.push(&sound) {
            let start = end - self.vad.elapsed();
            trace(format_args!("vad {edge:?}"));
            self.edges.push(match edge {
                Edge::On(at) => (true, start + at),
                Edge::Off(at) => (false, start + at),
            });
        }
        let power = sound.iter().map(|s| s * s).sum::<f32>() / sound.len().max(1) as f32;
        let level = ((10. * power.max(1e-12).log10() + 84.) / 67.).clamp(0., 1.);
        self.level = level.max(self.level * 0.72);
        let db = 10. * power.max(1e-12).log10();
        trace(format_args!("mic {db:.1} dB, voice {}", self.vad.speaking()));
        self.turn.extend(&sound);
        let limit = if self.capturing { 60 } else { 2 } * 16_000;
        let over = self.turn.len().saturating_sub(limit);
        self.clipped |= self.capturing && over > 0;
        self.turn.drain(..over);
        if self.sink.is_none() {
            self.ring.extend(samples);
            let over = self.ring.len().saturating_sub(PRE_ROLL);
            self.ring.drain(..over);
        }
    }
}

impl Engine {
    fn start(shared: std::rc::Weak<Shared>, cx: &mut App) -> Result<Self, String> {
        let (sound, heard) = async_channel::bounded::<(Instant, Vec<f32>)>(BACKLOG);
        // SAFETY: building and starting an engine on the main thread, with nodes it owns.
        let (engine, player, format, echo_cancelled, rate) = unsafe {
            let engine = AVAudioEngine::new();
            let input = engine.inputNode();
            // Without this the mic hears the bot. Some devices can't, and then headphones help.
            // Headphones don't need it, and it lowers every other app's sound, so it's left off.
            let headphones = headphones();
            let echo_cancelled = headphones || input.setVoiceProcessingEnabled_error(true).is_ok();
            // Other apps' sound is lowered as little as the Mac allows while on a call.
            if echo_cancelled
                && !headphones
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
            if !rate.is_finite() || rate <= 0. {
                return Err("No microphone is connected.".into());
            }
            // Runs on the audio thread, so it only copies the first channel and hands it over.
            let tap: RcBlock<dyn Fn(NonNull<AVAudioPCMBuffer>, NonNull<AVAudioTime>)> =
                RcBlock::new(move |buffer: NonNull<AVAudioPCMBuffer>, _| {
                    let buffer = buffer.as_ref();
                    let (frames, channels) =
                        (buffer.frameLength() as usize, buffer.floatChannelData());
                    if frames > 0 && !channels.is_null() {
                        let first = std::slice::from_raw_parts((*channels).as_ptr(), frames);
                        _ = sound.try_send((Instant::now(), first.to_vec()));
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
            let mut session = None;
            while let Ok((end, chunk)) = heard.recv().await {
                let Some(shared) = shared.upgrade() else { break };
                let from = end - Duration::from_secs_f64(chunk.len() as f64 / rate);
                let (samples, sink) = {
                    let mut mic = shared.mic.borrow_mut();
                    if !mic.on || mic.accept_from.is_some_and(|start| from < start) {
                        continue;
                    }
                    if session != mic.accept_from {
                        resample = Resample::new(rate, target);
                        session = mic.accept_from;
                    }
                    let samples = resample.push(&chunk);
                    mic.push(&samples, end);
                    (samples, mic.sink.clone())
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

// Whether the Mac's sound goes to headphones, wired or Bluetooth, where the mic can't hear it.
fn headphones() -> bool {
    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }
    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const std::ffi::c_void,
            size: *mut u32,
            data: *mut std::ffi::c_void,
        ) -> i32;
    }
    let code = |name: &[u8; 4]| u32::from_be_bytes(*name);
    let read = |object: u32, selector: &[u8; 4], scope: &[u8; 4]| {
        let address = Address { selector: code(selector), scope: code(scope), element: 0 };
        let (mut value, mut size) = (0u32, 4u32);
        // SAFETY: a four-byte property read into a four-byte value.
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                &address,
                0,
                std::ptr::null(),
                &mut size,
                (&raw mut value).cast(),
            )
        };
        (status == 0).then_some(value)
    };
    let Some(device) = read(1, b"dOut", b"glob") else { return false };
    match read(device, b"tran", b"glob").map(|kind| kind.to_be_bytes()) {
        Some(kind) if &kind == b"blue" || &kind == b"blea" => true,
        Some(kind) if &kind == b"bltn" => read(device, b"ssrc", b"outp") == Some(code(b"hdpn")),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Audio, Duration, Instant, Resample, features};

    #[test]
    fn a_test_phrase_cannot_cross_back_into_a_call() {
        let audio = Audio::default();
        audio.listen(true);
        audio.start_turn(None);
        audio.0.mic.borrow_mut().push(&[1024; 16_000], Instant::now());
        assert_eq!(audio.recording().unwrap().len(), 16_000);
        audio.listen(false);
        audio.listen(true);
        assert!(audio.recording().is_none());
        assert!(audio.turn_audio().is_empty() && audio.voice().is_empty());
        assert!(audio.0.mic.borrow().ring.is_empty());
    }

    #[test]
    fn a_long_request_is_never_replaced_with_just_its_last_minute() {
        let audio = Audio::default();
        audio.listen(true);
        audio.start_turn(None);
        let start = Instant::now();
        for second in 1..=61 {
            audio.0.mic.borrow_mut().push(&[500; 16_000], start + Duration::from_secs(second));
        }
        assert!(audio.recording().is_none());
        assert_eq!(audio.turn_audio().len(), features::SAMPLES);
        assert_eq!(audio.0.mic.borrow().turn.len(), 60 * 16_000);
    }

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
