//! One offline second pass per pause. Apple can keep updating the captions while this runs.
//! The worker owns both models. A dropped reply channel discards a superseded pause.
use std::{
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender, TryRecvError, bounded};
use sha2::{Digest, Sha256};
use transcribe_cpp::{
    Backend, Model, ModelOptions, RunOptions, Session, TimestampKind, VadOptions, VadSession,
};

const MODEL: &str = "cohere-transcribe-2.0-nano-Q5_K_M.gguf";
const MODEL_SHA: &str = "b4777c482d026ef4f9b9df26692e41abf0a214cf4324ebbee86756e97c16286f";
const VAD: &str = "ggml-silero-v6.2.0.bin";
const VAD_SHA: &str = "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987";

struct Request {
    audio: Vec<f32>,
    reply: Sender<Option<String>>,
}

struct Pending {
    reply: Receiver<Option<String>>,
    deadline: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Clip {
    Turn(u64),
    // A short check during playback, plus one when the speaker goes quiet.
    Overlap(Instant, bool),
}

pub struct Review {
    requests: Sender<Request>,
    generation: Option<Clip>,
    pending: Option<Pending>,
    worker: Option<Child>,
    ready: Arc<AtomicBool>,
}

impl Review {
    pub fn start(dir: PathBuf) -> Option<Self> {
        if !dir.join(MODEL).is_file() {
            return None;
        }
        // A native decoder or Metal failure should only close a pipe, never take down
        // the call. No mic samples or words are put in arguments or temp files.
        let mut child = Command::new(std::env::current_exe().ok()?)
            .arg("--numo-transcribe")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut input = child.stdin.take()?;
        let mut output = io::BufReader::new(child.stdout.take()?);
        let (requests, work) = bounded::<Request>(1);
        let ready = Arc::new(AtomicBool::new(false));
        let review = Self {
            requests,
            generation: None,
            pending: None,
            worker: Some(child),
            ready: ready.clone(),
        };
        std::thread::Builder::new()
            .name("numo-transcribe".into())
            .spawn(move || -> io::Result<()> {
                let mut line = String::new();
                if output.read_line(&mut line)? == 0 || line.trim() != "ready" {
                    return Ok(());
                }
                ready.store(true, Ordering::Relaxed);
                while let Ok(request) = work.recv_blocking() {
                    if request.reply.is_closed() {
                        continue;
                    }
                    let bytes: Vec<_> =
                        request.audio.iter().flat_map(|s| s.to_le_bytes()).collect();
                    input.write_all(&(bytes.len() as u32).to_le_bytes())?;
                    input.write_all(&bytes)?;
                    line.clear();
                    if output.read_line(&mut line)? == 0 {
                        break;
                    }
                    _ = request.reply.try_send(serde_json::from_str(&line)?);
                }
                Ok(())
            })
            .ok()?;
        Some(review)
    }

    pub fn available(&self) -> bool {
        !self.requests.is_closed()
    }

    pub fn ready(&self) -> bool {
        self.available() && self.ready.load(Ordering::Relaxed)
    }

    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    // Called after draining mic events. The generation changes on resumed speech and mute.
    pub fn poll(
        &mut self,
        generation: Clip,
        audio: impl FnOnce() -> Option<Vec<f32>>,
    ) -> Option<String> {
        if self.generation != Some(generation) {
            self.cancel();
            self.generation = Some(generation);
            let (reply, result) = bounded(1);
            let audio = audio()?;
            let seconds = audio.len() as u64 / 16_000;
            // Long requests need more time to decode, but never block the Mac fallback indefinitely.
            let budget = Duration::from_millis(1400 + seconds * 40);
            // A newer pause replaces a queued one even if the decoder is still busy.
            self.requests.force_send(Request { audio, reply }).ok()?;
            self.pending = Some(Pending { reply: result, deadline: Instant::now() + budget });
        }
        let pending = self.pending.as_ref()?;
        let answer = match pending.reply.try_recv() {
            Ok(text) => text,
            Err(TryRecvError::Empty) if Instant::now() < pending.deadline => {
                return None;
            }
            Err(_) => None,
        };
        self.cancel();
        answer
    }
}

impl Drop for Review {
    fn drop(&mut self) {
        if let Some(mut child) = self.worker.take() {
            _ = child.kill();
            _ = child.wait();
        }
    }
}

// The Mac builds the model's GPU code on first use, which took 12 s, then caches it. Doing that
// as Numo opens means a call doesn't wait. With nothing to read, the worker loads and ends.
pub fn warm_up() {
    std::thread::spawn(|| {
        let installed =
            crate::chat::home().is_ok_and(|home| home.join("models").join(MODEL).is_file());
        if let (true, Ok(numo)) = (installed, std::env::current_exe()) {
            let mut worker = Command::new(numo);
            worker.arg("--numo-transcribe").stdin(Stdio::null());
            _ = worker.stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    });
}

// Private pipe protocol for one call. Bound the frame before allocating it.
pub fn worker() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let dir = crate::chat::home()?.join("models");
    let mut engine = Engine::load(&dir).ok_or_else(|| io::Error::other("models unavailable"))?;
    writeln!(output, "ready")?;
    loop {
        let mut size = [0; 4];
        if input.read_exact(&mut size).is_err() {
            return Ok(());
        }
        let size = u32::from_le_bytes(size) as usize;
        if !size.is_multiple_of(4) || size > 60 * 16_000 * 4 {
            return Err(io::Error::other("invalid audio length"));
        }
        let mut bytes = vec![0; size];
        input.read_exact(&mut bytes)?;
        let audio = bytes.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect();
        writeln!(output, "{}", serde_json::to_string(&engine.transcribe(audio))?)?;
    }
}

struct Engine {
    session: Session,
    vad: VadSession,
    options: RunOptions,
}

fn verified(path: &Path, size: u64, expected: &str) -> Option<Vec<u8>> {
    if fs::metadata(path).ok()?.len() != size {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    (sha == expected).then_some(bytes)
}

impl Engine {
    fn load(dir: &Path) -> Option<Self> {
        transcribe_cpp::disable_logging();
        let path = dir.join(VAD);
        verified(&path, 885_098, VAD_SHA)?;
        let cpu = ModelOptions { backend: Backend::Cpu, ..Default::default() };
        let vad = Model::load_with(path, &cpu).ok()?.vad_session().ok()?;
        let path = dir.join(MODEL);
        verified(&path, 385_788_960, MODEL_SHA)?;
        let session = Model::load(path).ok()?.session().ok()?;
        let options = RunOptions {
            language: Some("en".into()),
            timestamps: TimestampKind::None,
            ..Default::default()
        };
        let mut engine = Self { session, vad, options };
        // The first run sets up the GPU, so it's done before the first real turn.
        _ = engine.session.run(&[0.; 16_000], &engine.options);
        Some(engine)
    }

    fn transcribe(&mut self, mut audio: Vec<f32>) -> Option<String> {
        if audio.len() < 4000 {
            return None;
        }
        // Lift faint speech without clipping. Silero must still find actual speech after gain.
        let peak = audio.iter().fold(0_f32, |p, s| p.max(s.abs()));
        if peak < 0.0003 {
            return None;
        }
        let gain = (0.75 / peak).clamp(1., 1024.);
        for sample in &mut audio {
            *sample *= gain;
        }
        let probs = self.vad.run(&audio, &VadOptions::default()).ok()?.probs;
        if !probs.windows(3).any(|frames| frames.iter().all(|&p| p >= 0.45)) {
            return None;
        }
        // A short answer gets a second of room.
        audio.resize(audio.len().max(16_000), 0.);
        let heard = self.session.run(&audio, &self.options).ok()?;
        let text = heard.text.trim();
        plausible(text, audio.len()).then(|| text.to_owned())
    }
}

fn plausible(text: &str, samples: usize) -> bool {
    let words: Vec<_> = text.split_whitespace().collect();
    if !text.chars().any(char::is_alphanumeric) || words.len() > 4 + samples * 6 / 16_000 {
        return false;
    }
    // Repeated loops and subtitle boilerplate are common when a decoder has no clear signal.
    if (1..=6).any(|n| words.windows(4 * n).any(|w| w.chunks(n).all(|part| part == &w[..n]))) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    !["thanks for watching", "thank you for watching", "subtitles by", "please subscribe"]
        .iter()
        .any(|phrase| lower.contains(phrase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_noise_and_repetition() {
        assert!(!plausible("...", 16000));
        assert!(!plausible("Thank you for watching!", 16000));
        assert!(!plausible("so now so now so now so now", 16000));
        assert!(plausible("No, no, I meant Friday.", 32000));
    }

    #[test]
    fn superseded_audio_cannot_answer_a_new_turn() {
        let (requests, work) = bounded(1);
        let mut review = Review {
            requests,
            generation: None,
            pending: None,
            worker: None,
            ready: Arc::default(),
        };
        assert_eq!(review.poll(Clip::Turn(1), || Some(vec![])), None);
        let stale = work.try_recv().unwrap();
        assert_eq!(review.poll(Clip::Turn(2), || Some(vec![])), None);
        assert!(stale.reply.try_send(Some("old".into())).is_err());
        work.try_recv().unwrap().reply.try_send(Some("new".into())).unwrap();
        assert_eq!(review.poll(Clip::Turn(2), || panic!()).as_deref(), Some("new"));
        assert_eq!(review.poll(Clip::Turn(2), || panic!()), None);
        assert!(!review.waiting());

        review.poll(Clip::Turn(3), || Some(vec![3.]));
        review.cancel();
        review.poll(Clip::Turn(4), || Some(vec![4.]));
        assert_eq!(work.try_recv().unwrap().audio, vec![4.]);
        assert_eq!(review.poll(Clip::Turn(4), || panic!()), None);
        assert!(!review.waiting());
        review.poll(Clip::Turn(5), || Some(vec![5.]));
        review.pending.as_mut().unwrap().deadline = Instant::now();
        assert_eq!(review.poll(Clip::Turn(5), || panic!()), None);
        assert!(!review.waiting());
    }

    #[test]
    #[ignore = "requires installed models and NUMO_TEST_PCM, a folder of raw mono 16 kHz signed little-endian files"]
    fn replay() {
        let dir = crate::chat::home().unwrap().join("models");
        let start = Instant::now();
        let mut engine = Engine::load(&dir).unwrap();
        eprintln!("Loaded in {:?}", start.elapsed());
        let folder = std::env::var_os("NUMO_TEST_PCM").unwrap();
        let mut files: Vec<_> =
            fs::read_dir(folder).unwrap().map(|file| file.unwrap().path()).collect();
        files.sort();
        for file in files {
            let audio = crate::call::samples(&fs::read(&file).unwrap());
            for gain in [1., 0.005] {
                let start = Instant::now();
                let result = engine.transcribe(audio.iter().map(|s| s * gain).collect());
                let name = file.file_name().unwrap().display();
                eprintln!("{name} {gain}x in {:?}: {result:?}", start.elapsed());
            }
        }
        assert!(engine.transcribe(vec![0.; 32000]).is_none());
        let hum = (0..32000).map(|i| (i as f32 * 0.024).sin() * 0.01).collect();
        assert!(engine.transcribe(hum).is_none());
    }
}
