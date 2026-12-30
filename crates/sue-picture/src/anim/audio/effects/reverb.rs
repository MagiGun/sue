//! The Reverb: eight delay lines that feed each other, as long as the
//! room is large, each a little duller every time around.

use super::super::MIX_RATE;

const LINES: usize = 8;
/// Room for the longest line, a power of two.
const LENGTH: usize = 8_192;
/// The lines in the largest room, in samples. No two share a rhythm.
const LONGEST: [f64; LINES] = [
    2_153.0, 2_467.0, 2_791.0, 3_121.0, 3_467.0, 3_803.0, 4_153.0, 4_561.0,
];
/// The smallest room's share of them.
const SMALLEST: f64 = 0.2;
/// Seconds until the smallest and the largest room are 60 dB down.
const LASTS: [f64; 2] = [0.25, 2.4];
/// What a line keeps of the sample before, which dulls the highs.
const DULL: f32 = 0.3;
/// How the lines reach each side: nearly nothing in common.
const LEFT: [f32; LINES] = [1.0, 1.0, 1.0, -1.0, 1.0, -1.0, 1.0, 1.0];
const RIGHT: [f32; LINES] = [1.0, -1.0, 1.0, 1.0, 1.0, 1.0, -1.0, 1.0];
/// Short echoes that smear a click before it enters, for each side.
const SMEAR: [[usize; 2]; 2] = [[229, 607], [173, 449]];
const SMEARED: f32 = 0.6;

/// A room, made from an amount and a size.
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    delays: [usize; LINES],
    keeps: [f32; LINES],
    /// How loud it is beside the sound.
    wet: f32,
    seconds: f64,
}

impl Room {
    /// `amount` and `size` from 0 to 1. No amount is no room.
    pub(super) fn new(amount: f64, size: f64) -> Option<Self> {
        if amount <= 0.0 {
            return None;
        }
        let seconds = LASTS[0] * (LASTS[1] / LASTS[0]).powf(size);
        let share = SMALLEST + (1.0 - SMALLEST) * size;
        let delays = LONGEST.map(|length| (length * share).round() as usize | 1);
        let keeps =
            delays.map(|delay| 10_f64.powf(-3.0 * delay as f64 / (seconds * f64::from(MIX_RATE))));
        // As loud as the sound itself at the full amount.
        let around = keeps.iter().map(|keep| keep * keep).sum::<f64>() / LINES as f64;
        let level = ((1.0 - around) / (around * LINES as f64)).sqrt();
        Some(Self {
            delays,
            keeps: keeps.map(|keep| keep as f32),
            wet: (amount * level) as f32,
            seconds,
        })
    }

    /// Frames until it is 90 dB down.
    pub(super) fn tail(&self) -> u64 {
        (self.seconds * 1.5 * f64::from(MIX_RATE)) as u64
    }
}

/// An echo that is as loud at every frequency.
struct Smear {
    held: Vec<f32>,
    at: usize,
}

impl Smear {
    fn new(length: usize) -> Self {
        Self {
            held: vec![0.0; length],
            at: 0,
        }
    }

    fn run(&mut self, from: f32) -> f32 {
        let slot = &mut self.held[self.at];
        let to = *slot - SMEARED * from;
        *slot = from + SMEARED * to;
        self.at += 1;
        if self.at == self.held.len() {
            self.at = 0;
        }
        to
    }
}

/// What is in the air of a room.
pub(super) struct Air {
    lines: Box<[[f32; LINES]; LENGTH]>,
    at: usize,
    dull: [f32; LINES],
    smears: [[Smear; 2]; 2],
}

/// Every line into every other, none louder in all.
fn cross(mut lines: [f32; LINES]) -> [f32; LINES] {
    for width in [1, 2, 4] {
        let mut out = [0.0; LINES];
        for index in 0..LINES {
            out[index] = if index & width == 0 {
                lines[index] + lines[index + width]
            } else {
                lines[index - width] - lines[index]
            };
        }
        lines = out;
    }
    lines.map(|line| line * (0.5 * std::f32::consts::FRAC_1_SQRT_2))
}

impl Air {
    pub(super) fn new() -> Self {
        let lines = vec![[0.0; LINES]; LENGTH].into_boxed_slice();
        Self {
            lines: lines.try_into().expect("the length it was made with"),
            at: 0,
            dull: [0.0; LINES],
            smears: SMEAR.map(|pair| pair.map(Smear::new)),
        }
    }

    pub(super) fn clear(&mut self) {
        self.lines.fill([0.0; LINES]);
        self.dull = [0.0; LINES];
        self.at = 0;
        for smear in self.smears.iter_mut().flatten() {
            smear.held.fill(0.0);
            smear.at = 0;
        }
    }

    /// Adds the room to stereo sound.
    pub(super) fn run(&mut self, room: &Room, sound: &mut [f32]) {
        for frame in sound.as_chunks_mut::<2>().0 {
            let mut into = *frame;
            for (sample, [first, second]) in into.iter_mut().zip(&mut self.smears) {
                *sample = second.run(first.run(*sample));
            }
            let mut heard = [0.0; LINES];
            for (line, heard) in heard.iter_mut().enumerate() {
                let from = self.at.wrapping_sub(room.delays[line]) % LENGTH;
                let sample = self.lines[from][line];
                self.dull[line] = sample + (self.dull[line] - sample) * DULL;
                *heard = self.dull[line] * room.keeps[line];
            }
            let mut out = [0.0; 2];
            for line in 0..LINES {
                out[0] += heard[line] * LEFT[line];
                out[1] += heard[line] * RIGHT[line];
            }
            let mut next = cross(heard);
            for line in 0..LINES {
                next[line] += into[line % 2];
            }
            self.lines[self.at % LENGTH] = next;
            self.at = (self.at + 1) % LENGTH;
            frame[0] += out[0] * room.wet;
            frame[1] += out[1] * room.wet;
        }
    }
}
