//! The Compressor: loud parts down, quiet parts up, by one amount.
//!
//! It hears a little ahead, so the gain is already down when a loud word
//! starts. The delay this takes is made good by whoever runs the effects.

use super::super::MIX_RATE;
use super::BLOCK;

/// How far it hears ahead (5 ms).
pub(super) const LOOK: usize = 256;
/// The gain is worked out once for this many frames and moves in straight
/// lines between.
const STEP: usize = 16;
const STEPS: usize = BLOCK / STEP;
/// Down within the time it hears ahead, back up in about a syllable.
const ATTACK: f64 = 0.0015;
const RELEASE: f64 = 0.18;
/// How long it takes to forget (1.2 s).
pub(super) const SETTLE: u64 = 57_600;
/// Peaks at this level stay as loud as they are.
const STAYS: f64 = -12.0;
/// The bend from untouched to turned down is this wide, in decibels.
const KNEE: f64 = 12.0;

/// How an amount turns levels down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Curve {
    from: f64,
    // Decibels taken from each decibel over `from`.
    slope: f64,
    // Added to all, so that `STAYS` stays.
    makeup: f64,
}

fn factor(level: f64) -> f64 {
    10_f64.powf(level / 20.0)
}

impl Curve {
    /// `amount` from 0, which is none, to 1: 4 to 1 from -30 dB on.
    pub(super) fn new(amount: f64) -> Option<Self> {
        if amount <= 0.0 {
            return None;
        }
        let mut curve = Self {
            from: -10.0 - 20.0 * amount,
            slope: 3.0 * amount / (1.0 + 3.0 * amount),
            makeup: 0.0,
        };
        curve.makeup = curve.down(STAYS);
        Some(curve)
    }

    /// How many decibels a peak at `level` is turned down.
    fn down(&self, level: f64) -> f64 {
        let over = level - self.from;
        if over <= -KNEE / 2.0 {
            0.0
        } else if over < KNEE / 2.0 {
            self.slope * (over + KNEE / 2.0).powi(2) / (2.0 * KNEE)
        } else {
            self.slope * over
        }
    }

    /// The level a steady sound at `level` comes out at.
    #[cfg(test)]
    pub(super) fn out(&self, level: f64) -> f64 {
        level - self.down(level) + self.makeup
    }
}

/// What the Compressor holds.
pub(super) struct Compressor {
    ahead: [[f64; 2]; LOOK],
    /// How far it is down now, in decibels.
    down: f64,
    /// The gain at the end of each step, after that at the start.
    gains: [f64; STEPS + 1],
}

impl Compressor {
    pub(super) fn new(curve: Option<&Curve>) -> Self {
        let mut new = Self {
            ahead: [[0.0; 2]; LOOK],
            down: 0.0,
            gains: [1.0; STEPS + 1],
        };
        new.clear_gain(curve);
        new
    }

    pub(super) fn clear_sound(&mut self) {
        self.ahead = [[0.0; 2]; LOOK];
    }

    pub(super) fn clear_gain(&mut self, curve: Option<&Curve>) {
        self.down = 0.0;
        self.gains = [curve.map_or(1.0, |curve| factor(curve.makeup)); STEPS + 1];
    }

    /// Works out the gains of a block from both sides of `key`, so the
    /// picture of the sound stays where it is.
    pub(super) fn listen(&mut self, curve: &Curve, key: &[[f64; 2]; BLOCK]) {
        let share = |seconds: f64| (-(STEP as f64) / (seconds * f64::from(MIX_RATE))).exp();
        let (attack, release) = (share(ATTACK), share(RELEASE));
        self.gains[0] = self.gains[STEPS];
        for (step, part) in key.as_chunks::<STEP>().0.iter().enumerate() {
            let peak = part
                .iter()
                .fold(0.0_f64, |top, [a, b]| top.max(a.abs()).max(b.abs()));
            let wanted = curve.down(20.0 * peak.max(1e-10).log10());
            let held = if wanted > self.down { attack } else { release };
            self.down = wanted + (self.down - wanted) * held;
            self.gains[step + 1] = factor(curve.makeup - self.down);
        }
    }

    /// Delays the block by [`LOOK`] and turns it by the gains.
    pub(super) fn turn(&mut self, frames: &mut [[f64; 2]; BLOCK]) {
        let mut next = [[0.0; 2]; LOOK];
        next.copy_from_slice(&frames[BLOCK - LOOK..]);
        frames.copy_within(..BLOCK - LOOK, LOOK);
        frames[..LOOK].copy_from_slice(&self.ahead);
        self.ahead = next;
        for (step, part) in frames.as_chunks_mut::<STEP>().0.iter_mut().enumerate() {
            let (from, to) = (self.gains[step], self.gains[step + 1]);
            for (index, frame) in part.iter_mut().enumerate() {
                let gain = from + (to - from) * (index + 1) as f64 / STEP as f64;
                frame[0] *= gain;
                frame[1] *= gain;
            }
        }
    }
}
