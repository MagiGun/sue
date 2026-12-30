//! What a strip of the Audio Mixer does to its sound before its fader:
//! Low Cut, a three band Equalizer, a Compressor and Reverb, in that
//! order. The values are properties beside the strip's switches; one at
//! rest is not kept, so a strip without effects is as it always was.
//!
//! The sound is worked on in blocks of [`BLOCK`] frames that start at
//! whole multiples of it on the timeline. What a block becomes depends on
//! the blocks before it only, never on how the caller asks for them.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::RangeInclusive;

use sue_core::Value;
use sue_model::Sequence;

use super::mix::Strip;
use compressor::{Compressor, Curve, LOOK};
use reverb::{Air, Room};
use tone::{Filter, Memory};

mod compressor;
mod reverb;
mod tone;

#[cfg(test)]
mod tests;

/// Everything below this many hertz is cut. 0 is off.
pub const LOW_CUT: &str = "low_cut";
/// The Equalizer's low shelf, in decibels.
pub const LOW: &str = "eq.low";
/// The Equalizer's middle, in decibels.
pub const MID: &str = "eq.mid";
/// The Equalizer's high shelf, in decibels.
pub const HIGH: &str = "eq.high";
/// How much the Compressor evens out, in percent.
pub const COMPRESSOR: &str = "compressor";
/// How loud the Reverb is beside the sound, in percent.
pub const REVERB: &str = "reverb";
/// From a small room to a hall, in percent.
pub const SIZE: &str = "reverb.size";

/// Every value, in the order the sound passes them.
pub const ALL: [&str; 7] = [LOW_CUT, LOW, MID, HIGH, COMPRESSOR, REVERB, SIZE];

/// The lowest frequency Low Cut can be set to.
pub const LOWEST_CUT: f64 = 40.0;

/// What `name` can be. Low Cut also skips from 0 to [`LOWEST_CUT`].
#[must_use]
pub fn range(name: &str) -> RangeInclusive<f64> {
    match name {
        LOW_CUT => 0.0..=200.0,
        LOW | MID | HIGH => -12.0..=12.0,
        _ => 0.0..=100.0,
    }
}

/// The value of `name` that is not kept.
#[must_use]
pub fn rest(name: &str) -> f64 {
    if name == SIZE { 50.0 } else { 0.0 }
}

/// `value` as `name` can have it.
#[must_use]
pub fn clean(name: &str, value: f64) -> f64 {
    if !value.is_finite() {
        return rest(name);
    }
    let range = range(name);
    let value = value.clamp(*range.start(), *range.end());
    if name != LOW_CUT {
        value
    } else if value < LOWEST_CUT / 2.0 {
        0.0
    } else {
        value.max(LOWEST_CUT)
    }
}

/// The effects of one strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects([f64; ALL.len()]);

impl Default for Effects {
    fn default() -> Self {
        Self(ALL.map(rest))
    }
}

impl Effects {
    fn place(name: &str) -> Option<usize> {
        ALL.iter().position(|known| *known == name)
    }

    /// The value of `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> f64 {
        Self::place(name).map_or(0.0, |place| self.0[place])
    }

    /// Changes the value of `name`. `false` for a name that is no effect.
    pub fn set(&mut self, name: &str, value: f64) -> bool {
        let Some(place) = Self::place(name) else {
            return false;
        };
        self.0[place] = clean(name, value);
        true
    }

    /// Something is changed by them.
    #[must_use]
    pub fn on(&self) -> bool {
        ALL.iter()
            .any(|name| *name != SIZE && self.get(name) != 0.0)
    }

    /// To tell one set that is heard from another. 0 without effects.
    pub(super) fn revision(&self) -> u64 {
        if !self.on() {
            return 0;
        }
        let mut hash = DefaultHasher::new();
        self.0.map(f64::to_bits).hash(&mut hash);
        hash.finish()
    }
}

impl Strip {
    /// The effects of the strip.
    #[must_use]
    pub fn effects(self, sequence: &Sequence) -> Effects {
        let mut effects = Effects::default();
        if let Some(kept) = self.properties(sequence) {
            for name in ALL {
                if let Some(value) = kept.get(&self.key(name)).and_then(Value::as_f64) {
                    effects.set(name, value);
                }
            }
        }
        effects
    }

    /// Changes one value of its effects.
    pub fn set_effect(self, sequence: &mut Sequence, name: &str, value: f64) {
        let mut effects = Effects::default();
        if !effects.set(name, value) {
            return;
        }
        let key = self.key(name);
        if let Some(kept) = self.properties_mut(sequence) {
            if effects.get(name) == rest(name) {
                kept.remove(&key);
            } else {
                kept.set(key, effects.get(name));
            }
        }
    }
}

/// How many frames are worked on at once.
pub(super) const BLOCK: usize = 512;
/// A block of stereo sound inside the effects.
type Frames = [[f64; 2]; BLOCK];

/// Filters have nothing left to say after this long (0.15 s).
const RING: u64 = 7_200;

/// The effects of a strip, ready to be heard.
pub(super) struct Plan {
    pub effects: Effects,
    filters: Vec<Filter>,
    curve: Option<Curve>,
    room: Option<Room>,
}

impl Plan {
    /// `None` when they change nothing.
    pub(super) fn new(effects: Effects) -> Option<Self> {
        if !effects.on() {
            return None;
        }
        let percent = |name| effects.get(name) / 100.0;
        Some(Self {
            effects,
            filters: tone::filters(
                effects.get(LOW_CUT),
                [LOW, MID, HIGH].map(|n| effects.get(n)),
            ),
            curve: Curve::new(percent(COMPRESSOR)),
            room: Room::new(percent(REVERB), percent(SIZE)),
        })
    }

    /// The Compressor's gain is made from the sound beside this one.
    pub(super) fn listens(&self) -> bool {
        self.curve.is_some()
    }

    /// How many frames later than it came in the sound comes out.
    pub(super) fn late(&self) -> u64 {
        if self.curve.is_some() { LOOK as u64 } else { 0 }
    }

    /// How long something is heard after the sound itself ended.
    pub(super) fn tail(&self) -> u64 {
        RING + self.room.as_ref().map_or(0, Room::tail)
    }

    /// After this long, in whole blocks, what came before makes no
    /// difference: the run-in before a start in the middle.
    pub(super) fn settle(&self) -> u64 {
        let held = if self.curve.is_some() {
            compressor::SETTLE
        } else {
            0
        };
        (self.tail() + held).next_multiple_of(BLOCK as u64)
    }
}

/// Silence so far, counted in blocks. After [`Plan::settle`] of it what
/// was held is let go, so a strip rests between its sounds.
struct Quiet(u64);

impl Quiet {
    const RESTING: Self = Self(u64::MAX);

    /// Counts a block. `Some(true)` when the memory is to be emptied now,
    /// `None` when there is nothing to do at all.
    fn next(&mut self, silent: bool, settle: u64) -> Option<bool> {
        if !silent {
            self.0 = 0;
            return Some(false);
        }
        if self.0 == Self::RESTING.0 {
            return None;
        }
        self.0 += 1;
        let over = self.0 * BLOCK as u64 >= settle;
        if over {
            *self = Self::RESTING;
        }
        Some(over)
    }
}

/// The running effects of one strip.
pub(super) struct Chain {
    filters: [Memory; tone::MOST],
    compressor: Compressor,
    air: Option<Air>,
    quiet: Quiet,
    // The same for the sound the Compressor listens to, when that is not
    // the one it turns down.
    key_filters: [Memory; tone::MOST],
    key_quiet: Quiet,
}

fn silent(block: &[f32]) -> bool {
    block.iter().all(|sample| *sample == 0.0)
}

fn widen(block: &[f32]) -> Frames {
    let mut out = [[0.0; 2]; BLOCK];
    for (out, frame) in out.iter_mut().zip(block.as_chunks::<2>().0) {
        *out = frame.map(f64::from);
    }
    out
}

impl Chain {
    pub(super) fn new(plan: &Plan) -> Self {
        Self {
            filters: Default::default(),
            compressor: Compressor::new(plan.curve.as_ref()),
            air: plan.room.as_ref().map(|_| Air::new()),
            quiet: Quiet::RESTING,
            key_filters: Default::default(),
            key_quiet: Quiet::RESTING,
        }
    }

    /// Forgets all it heard.
    pub(super) fn clear(&mut self, plan: &Plan) {
        self.clear_sound();
        self.clear_key(plan);
        self.quiet = Quiet::RESTING;
        self.key_quiet = Quiet::RESTING;
    }

    fn clear_sound(&mut self) {
        self.filters = Default::default();
        self.compressor.clear_sound();
        if let Some(air) = &mut self.air {
            air.clear();
        }
    }

    fn clear_key(&mut self, plan: &Plan) {
        self.key_filters = Default::default();
        self.compressor.clear_gain(plan.curve.as_ref());
    }

    /// Works on one whole block, in place. With `key`, the Compressor
    /// turns the sound down as it would turn that one down.
    pub(super) fn run(&mut self, plan: &Plan, sound: &mut [f32], key: Option<&[f32]>) {
        let settle = plan.settle();
        let work = self.quiet.next(silent(sound), settle);
        let key_work = match key {
            Some(key) => self.key_quiet.next(silent(key), settle),
            None => work,
        };
        if work.is_none() && key_work.is_none() {
            return;
        }
        let mut frames = widen(sound);
        if work.is_some() {
            tone::run(&plan.filters, &mut self.filters, &mut frames);
        }
        if let Some(curve) = &plan.curve {
            if key_work.is_some() {
                match key {
                    Some(key) => {
                        let mut key = widen(key);
                        tone::run(&plan.filters, &mut self.key_filters, &mut key);
                        self.compressor.listen(curve, &key);
                    }
                    None => self.compressor.listen(curve, &frames),
                }
            }
            if work.is_some() {
                self.compressor.turn(&mut frames);
            }
        }
        if work.is_some() {
            for (out, frame) in sound.as_chunks_mut::<2>().0.iter_mut().zip(&frames) {
                *out = frame.map(|sample| sample as f32);
            }
            if let (Some(room), Some(air)) = (&plan.room, &mut self.air) {
                air.run(room, sound);
            }
        }
        if work == Some(true) {
            self.clear_sound();
        }
        if key_work == Some(true) {
            self.clear_key(plan);
        }
    }
}
