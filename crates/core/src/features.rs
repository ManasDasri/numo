//! The end-of-turn model's input: the last 8 seconds of the turn as an 80 by 800 log-mel
//! spectrogram, exactly as Whisper's feature extractor makes it. scripts/turn-features.py is the
//! numpy reference the test is pinned to.

use std::f64::consts::PI;
use std::sync::OnceLock;

pub const SAMPLES: usize = 8 * 16_000;
pub const MELS: usize = 80;
pub const FRAMES: usize = 800;
const N_FFT: usize = 400;
const HOP: usize = 160;
const BINS: usize = N_FFT / 2 + 1;

fn hz_to_mel(hz: f64) -> f64 {
    if hz >= 1000. { 15. + (hz / 1000.).ln() * 27. / 6.4f64.ln() } else { 3. * hz / 200. }
}

fn mel_to_hz(mel: f64) -> f64 {
    if mel >= 15. { 1000. * (6.4f64.ln() / 27. * (mel - 15.)).exp() } else { 200. * mel / 3. }
}

// Slaney-scale triangles over 0 to 8 kHz, area-normalized, as [mel][bin].
fn filters() -> &'static Vec<[f64; BINS]> {
    static FILTERS: OnceLock<Vec<[f64; BINS]>> = OnceLock::new();
    FILTERS.get_or_init(|| {
        let top = hz_to_mel(8000.);
        let freqs: Vec<f64> =
            (0..MELS + 2).map(|i| mel_to_hz(top * i as f64 / (MELS + 1) as f64)).collect();
        (0..MELS)
            .map(|m| {
                let mut row = [0.; BINS];
                for (bin, weight) in row.iter_mut().enumerate() {
                    let hz = 8000. * bin as f64 / (BINS - 1) as f64;
                    let down = (hz - freqs[m]) / (freqs[m + 1] - freqs[m]);
                    let up = (freqs[m + 2] - hz) / (freqs[m + 2] - freqs[m + 1]);
                    *weight = down.min(up).max(0.) * 2. / (freqs[m + 2] - freqs[m]);
                }
                row
            })
            .collect()
    })
}

// The spectrogram, mel-major: value [mel * FRAMES + frame].
// ponytail: a plain DFT, ~130M multiply-adds a call, tens of ms off the main thread; an FFT if it shows.
pub fn features(audio: &[f32]) -> Vec<f32> {
    let audio = &audio[audio.len().saturating_sub(SAMPLES)..];
    // Short turns are padded with silence at the start, as the model was trained.
    let mut x = vec![0f64; SAMPLES - audio.len()];
    x.extend(audio.iter().map(|&s| f64::from(s)));
    let mean = x.iter().sum::<f64>() / SAMPLES as f64;
    let var = x.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / SAMPLES as f64;
    let scale = (var + 1e-7).sqrt();
    let x: Vec<f64> = x.iter().map(|s| (s - mean) / scale).collect();
    // Centered frames, mirrored at both ends.
    let half = N_FFT / 2;
    let at = |i: isize| {
        let n = SAMPLES as isize;
        let i = if i < 0 {
            -i
        } else if i >= n {
            2 * (n - 1) - i
        } else {
            i
        };
        x[i as usize]
    };
    let window: Vec<f64> =
        (0..N_FFT).map(|n| 0.5 - 0.5 * (2. * PI * n as f64 / N_FFT as f64).cos()).collect();
    let (cos, sin): (Vec<f64>, Vec<f64>) =
        (0..N_FFT).map(|k| 2. * PI * k as f64 / N_FFT as f64).map(|a| (a.cos(), a.sin())).unzip();
    let filters = filters();
    let mut out = vec![0f64; MELS * FRAMES];
    let mut frame = [0f64; N_FFT];
    let mut power = [0f64; BINS];
    for t in 0..FRAMES {
        for (n, sample) in frame.iter_mut().enumerate() {
            *sample = at((t * HOP + n) as isize - half as isize) * window[n];
        }
        for (k, bin) in power.iter_mut().enumerate() {
            let (mut re, mut im) = (0., 0.);
            for (n, sample) in frame.iter().enumerate() {
                let turn = k * n % N_FFT;
                re += sample * cos[turn];
                im -= sample * sin[turn];
            }
            *bin = re * re + im * im;
        }
        for (m, row) in filters.iter().enumerate() {
            let mel: f64 = row.iter().zip(&power).map(|(w, p)| w * p).sum();
            out[m * FRAMES + t] = mel.max(1e-10).log10();
        }
    }
    let top = out.iter().copied().fold(f64::MIN, f64::max);
    out.iter().map(|v| ((v.max(top - 8.) + 4.) / 4.) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_features_match_whispers_own() {
        let audio: Vec<f32> = (0..32_000)
            .map(|n| {
                let t = n as f64 / 16_000.;
                (0.3 * (2. * PI * 220. * t).sin() + 0.1 * (2. * PI * 1830. * t).sin()) as f32
            })
            .collect();
        let out = features(&audio);
        assert_eq!(out.len(), MELS * FRAMES);
        // From python3 scripts/turn-features.py.
        for (mel, frame, want) in [
            (5, 100, -0.22237),
            (10, 700, 0.58438),
            (40, 790, 0.83648),
            (79, 799, -0.11642),
            (60, 650, -0.22237),
        ] {
            let got = out[mel * FRAMES + frame];
            assert!((got - want).abs() < 2e-4, "mel {mel} frame {frame}: {got} not {want}");
        }
    }
}
