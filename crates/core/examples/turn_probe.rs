// Scores phrases spoken by the Mac's voice with the end-of-turn model, and times it.
// cargo run --release -p numo-core --example turn_probe
use std::{process::Command, time::Instant};

use numo_core::{features, smart_turn};

fn speak(text: &str) -> Vec<f32> {
    let path = std::env::temp_dir().join(format!("numo-probe-{}.wav", std::process::id()));
    let ok = Command::new("say")
        .args(["--file-format=WAVE", "--data-format=LEI16@16000", "-o"])
        .arg(&path)
        .arg(text)
        .status()
        .is_ok_and(|status| status.success());
    let bytes = if ok { std::fs::read(&path).unwrap_or_default() } else { Vec::new() };
    _ = std::fs::remove_file(&path);
    let data = bytes.windows(4).position(|w| w == b"data").map_or(bytes.len(), |at| at + 8);
    bytes[data.min(bytes.len())..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32_768.)
        .collect()
}

fn main() {
    let cold = Instant::now();
    let model = smart_turn::Model::load().unwrap();
    println!("load (checksum, parse, optimize): {:?}", cold.elapsed());
    // --quiet: only the model, for measuring this process's memory without `say`.
    if std::env::args().any(|arg| arg == "--quiet") {
        let audio: Vec<f32> =
            (0..features::SAMPLES).map(|n| (n as f32 * 0.05).sin() * 0.1).collect();
        for _ in 0..400 {
            model.complete(&audio).unwrap();
        }
        return;
    }
    let phrases = [
        (true, "Can you tell me what you think about this code?"),
        (true, "What changed?"),
        (true, "Make a report."),
        (true, "Rename the receipts by month, please."),
        (true, "Yeah, do both."),
        (false, "I want you to review the code, and"),
        (false, "So, the thing I was talking about"),
        (false, "I was thinking, uh"),
        (false, "Can you check the"),
        (false, "Rename the receipts by"),
    ];
    let mut times = Vec::new();
    for (done, phrase) in phrases {
        let mut audio = speak(phrase);
        // A short pause after the words, as when a candidate pause is scored.
        audio.extend(std::iter::repeat_n(0., 3_200));
        let started = Instant::now();
        let feats = features::features(&audio);
        let feature_time = started.elapsed();
        let score = model.complete(&audio).unwrap();
        let total = started.elapsed();
        times.push((feature_time, total - feature_time));
        println!("{:>5} {score:.3}  {phrase}", if done { "done" } else { "open" });
        assert_eq!(feats.len(), features::MELS * features::FRAMES);
    }
    times.sort();
    let (f, m) = times[times.len() / 2];
    println!("median per score: features {f:?}, features and model together {m:?}");
}
