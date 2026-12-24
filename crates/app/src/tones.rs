use std::f32::consts::{PI, TAU};

use crate::audio::RATE;

// (frequency ratio, level, decay seconds) for a soft mallet-on-glass bell.
const PARTIALS: [(f32, f32, f32); 4] =
    [(1.0, 1.0, 1.0), (2.0, 0.32, 0.45), (3.01, 0.12, 0.22), (4.2, 0.05, 0.12)];

const D5: f32 = 587.33;
const A5: f32 = 880.0;
const B5: f32 = 987.77;

/// Outgoing call chime: D5, A5, then B5, rising by a fifth and a sixth.
pub fn ring() -> Vec<f32> {
    render(&[(0.0, D5, 1.0), (0.17, A5, 0.85), (0.34, B5, 0.9)], 1.6, 1.0)
}

/// Call-ended chime: A5 falling to D5, same bell, shorter ring.
pub fn hang_up() -> Vec<f32> {
    render(&[(0.0, A5, 0.9), (0.13, D5, 1.0)], 0.55, 0.32)
}

// Mixes (start seconds, frequency, gain) notes into one buffer and shapes it.
fn render(notes: &[(f32, f32, f32)], seconds: f32, decay: f32) -> Vec<f32> {
    let rate = RATE as f32;
    let len = (seconds * rate) as usize;
    let mut out = vec![0.0f32; len];
    for &(start, freq, gain) in notes {
        let first = (start * rate) as usize;
        for (i, sample) in out[first..].iter_mut().enumerate() {
            let t = i as f32 / rate;
            let attack = if t < 0.01 { 0.5 - 0.5 * (PI * t / 0.01).cos() } else { 1.0 };
            let mut s = 0.0;
            for &(ratio, level, tau) in &PARTIALS {
                let env = (-t / (tau * decay)).exp();
                s += level * env * (TAU * freq * ratio * t).sin();
            }
            // A quiet copy 1.2 Hz sharp gives the bell a slow shimmer.
            s += 0.18 * (-t / decay).exp() * (TAU * (freq + 1.2) * t).sin();
            *sample += gain * attack * s;
        }
    }
    let fade = len / 5;
    for i in 0..fade {
        out[len - 1 - i] *= 0.5 - 0.5 * (PI * i as f32 / fade as f32).cos();
    }
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    out.iter_mut().for_each(|s| *s *= 0.45 / peak);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(samples: &[f32], min_s: f32, max_s: f32) {
        let secs = samples.len() as f32 / RATE as f32;
        assert!((min_s..=max_s).contains(&secs), "length {secs}");
        assert!(samples.iter().all(|s| s.is_finite()));
        assert!(samples.iter().all(|s| s.abs() <= 0.5));
        assert!(samples[0].abs() < 1e-3 && samples[samples.len() - 1].abs() < 1e-3);
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        assert!(mean.abs() < 1e-3, "dc {mean}");
    }

    #[test]
    fn tones_are_clean() {
        check(&ring(), 1.2, 1.8);
        check(&hang_up(), 0.4, 0.7);
    }

    // NUMO_TONES_WAV=<dir> cargo test -p numo tones writes both for listening.
    #[test]
    fn tones_write_wav() {
        let Ok(dir) = std::env::var("NUMO_TONES_WAV") else {
            return;
        };
        for (name, samples) in [("ring", ring()), ("hang_up", hang_up())] {
            let data: Vec<u8> =
                samples.iter().flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()).collect();
            let mut wav = Vec::with_capacity(44 + data.len());
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&RATE.to_le_bytes());
            wav.extend_from_slice(&(RATE * 2).to_le_bytes());
            wav.extend_from_slice(&2u16.to_le_bytes());
            wav.extend_from_slice(&16u16.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
            wav.extend_from_slice(&data);
            std::fs::write(format!("{dir}/{name}.wav"), wav).unwrap();
        }
    }
}
