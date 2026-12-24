//! Whether the mic hears a voice, from the echo-cancelled 16 kHz audio, 20 ms at a time. Only
//! whether there's speech, never what it means: `floor` decides that.

use std::{collections::VecDeque, time::Duration};

pub const RATE: usize = 16_000;
const FRAME: usize = RATE / 50;
// Frames of speech before it counts, and of quiet before it has stopped.
const ON_AFTER: u32 = 3;
const OFF_AFTER: u32 = 12;
// The room is the quietest moment of the last 1.5 s, so one silent instant can't stick.
const ROOM_FRAMES: usize = 75;

#[derive(Debug, PartialEq)]
pub enum Edge {
    // Voice began at this point in the stream.
    On(Duration),
    // Voice stopped at this point: the end of the last loud frame, not when it was noticed.
    Off(Duration),
}

// Fast edges for turn timing. The second pass checks for speech with Silero.
#[derive(Default)]
pub struct Vad {
    recent: VecDeque<f32>,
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
    // Offset of the end of the last callback, including a partial frame. This lets
    // the app anchor edges to the audio thread even if a chunk was dropped.
    pub fn elapsed(&self) -> Duration {
        at(self.frames) + Duration::from_secs_f64(self.left.len() as f64 / RATE as f64)
    }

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
            // Leaves headroom for speech just a few 16-bit levels above digital silence.
            if self.recent.len() == ROOM_FRAMES {
                self.recent.pop_front();
            }
            self.recent.push_back(db.max(-94.));
            let noise = self.recent.iter().copied().fold(f32::INFINITY, f32::min);
            let loud = db > noise + 8. && db > -84.;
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
    fn quiet_speech_over_a_quiet_room_is_not_lost() {
        let mut audio = tone(0.5, 0.00015);
        audio.extend(tone(0.7, 0.0013));
        audio.extend(tone(0.5, 0.00015));
        assert_eq!(Vad::default().push(&audio), [Edge::On(at(25)), Edge::Off(at(60))]);
    }

    #[test]
    fn very_soft_onsets_are_detected_and_a_new_hum_cannot_hold_the_floor() {
        let mut vad = Vad::default();
        let mut audio = vec![0.; RATE];
        audio.extend(tone(0.4, 0.00014));
        audio.extend(vec![0.; RATE]);
        assert_eq!(vad.push(&audio), [Edge::On(at(50)), Edge::Off(at(70))]);
        vad.push(&tone(2., 0.001));
        assert!(!vad.speaking());
        assert!(vad.push(&tone(1., 0.001)).is_empty());
    }

    #[test]
    fn a_silent_start_cannot_turn_a_real_room_into_a_voice() {
        // The mic opens on digital silence, then hears a room whose level jumps about 2.5 dB.
        let mut vad = Vad::default();
        let mut audio = vec![0.; RATE / 5];
        let mut seed = 1u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        for _ in 0..200 {
            let gain = 0.75 + 0.58 * next();
            audio.extend((0..FRAME).map(|_| 0.0006 * gain * (next() - 0.5)));
        }
        vad.push(&audio);
        assert!(!vad.speaking(), "the room still counts as a voice");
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
