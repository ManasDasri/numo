//! Whether the mic hears a voice, from the echo-cancelled 16 kHz audio, 20 ms at a time. Only
//! whether there's speech, never what it means: `floor` decides that.

use std::time::Duration;

pub const RATE: usize = 16_000;
const FRAME: usize = RATE / 50;
// Frames of speech before it counts, and of quiet before it has stopped.
const ON_AFTER: u32 = 3;
const OFF_AFTER: u32 = 12;

#[derive(Debug, PartialEq)]
pub enum Edge {
    // Voice began at this point in the stream.
    On(Duration),
    // Voice stopped at this point: the end of the last loud frame, not when it was noticed.
    Off(Duration),
}

// ponytail: loudness over a tracked noise floor, not a trained model; Silero VAD if noisy rooms need it.
#[derive(Default)]
pub struct Vad {
    noise: Option<f32>,
    loud: u32,
    quiet: u32,
    on: bool,
    left: Vec<f32>,
    frames: u64,
    last_loud: u64,
}

fn at(frames: u64) -> Duration {
    Duration::from_millis(frames * 20)
}

impl Vad {
    pub fn speaking(&self) -> bool {
        self.on
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<Edge> {
        let mut edges = Vec::new();
        self.left.extend_from_slice(samples);
        let whole = self.left.len() / FRAME * FRAME;
        for frame in self.left[..whole].as_chunks::<FRAME>().0 {
            let power = frame.iter().map(|x| x * x).sum::<f32>() / FRAME as f32;
            let db = 10. * (power + 1e-12).log10();
            // The room is learned from the first frame, then drops at once to anything quieter and
            // rises about a decibel a second, so a steady hum stops counting but speech, with its
            // gaps, doesn't.
            let noise = self.noise.map_or(db, |noise| if db < noise { db } else { noise + 0.02 });
            let loud = db > noise + 9. && db > -55.;
            self.noise = Some(noise);
            if loud {
                (self.loud, self.quiet, self.last_loud) = (self.loud + 1, 0, self.frames + 1);
            } else {
                (self.loud, self.quiet) = (0, self.quiet + 1);
            }
            self.frames += 1;
            if !self.on && self.loud >= ON_AFTER {
                self.on = true;
                edges.push(Edge::On(at(self.frames - u64::from(ON_AFTER))));
            } else if self.on && self.quiet >= OFF_AFTER {
                self.on = false;
                edges.push(Edge::Off(at(self.last_loud)));
            }
        }
        self.left.drain(..whole);
        edges
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32, level: f32) -> Vec<f32> {
        let count = (seconds * RATE as f32) as usize;
        (0..count)
            .map(|n| level * (n as f32 * 0.09).sin() + level * 0.3 * (n as f32 * 0.71).sin())
            .collect()
    }

    #[test]
    fn a_voice_is_found_with_when_it_started_and_stopped() {
        let mut vad = Vad::default();
        let mut audio = tone(0.5, 0.0003);
        audio.extend(tone(1.0, 0.2));
        audio.extend(tone(1.0, 0.0003));
        // In uneven pieces, as the mic delivers them.
        let edges: Vec<_> = audio.chunks(437).flat_map(|piece| vad.push(piece)).collect();
        assert_eq!(
            edges,
            [Edge::On(Duration::from_millis(500)), Edge::Off(Duration::from_millis(1500))]
        );
    }

    #[test]
    fn steady_room_noise_and_a_click_are_not_a_voice() {
        let mut vad = Vad::default();
        let mut audio = tone(2.0, 0.01);
        audio.extend(tone(0.02, 0.3));
        audio.extend(tone(1.0, 0.01));
        let edges: Vec<_> = audio.chunks(320).flat_map(|piece| vad.push(piece)).collect();
        // The room's hum is learned, the 20 ms click is too short to count.
        assert!(edges.is_empty(), "{edges:?}");
    }
}
