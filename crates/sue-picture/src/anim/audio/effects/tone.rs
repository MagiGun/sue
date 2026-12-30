//! Low Cut and the Equalizer: second order filters with the formulas of
//! the public Audio EQ Cookbook, worked in f64.

use super::super::MIX_RATE;
use super::BLOCK;

/// The most filters one strip runs: two for Low Cut, three bands.
pub(super) const MOST: usize = 5;

/// Where the Equalizer's bands lie, in hertz: under the voice, in it and
/// over it.
pub(super) const BANDS: [f64; 3] = [150.0, 1_500.0, 6_000.0];
/// The middle band is about two octaves wide.
const WIDE: f64 = 0.7;
/// Two filters in a row that together stay flat above the cut and fall by
/// 24 dB an octave under it (a Butterworth of the fourth order).
const STEEP: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_377];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Filter {
    b: [f64; 3],
    a: [f64; 2],
}

/// What a filter holds of each side.
pub(super) type Memory = [[f64; 2]; 2];

/// The filters that change something.
pub(super) fn filters(cut: f64, [low, mid, high]: [f64; 3]) -> Vec<Filter> {
    let mut out = Vec::new();
    if cut > 0.0 {
        out.extend(STEEP.map(|q| Filter::low_cut(cut, q)));
    }
    if low != 0.0 {
        out.push(Filter::shelf(BANDS[0], low, false));
    }
    if mid != 0.0 {
        out.push(Filter::bell(BANDS[1], WIDE, mid));
    }
    if high != 0.0 {
        out.push(Filter::shelf(BANDS[2], high, true));
    }
    out
}

fn turn(hertz: f64) -> f64 {
    std::f64::consts::TAU * hertz / f64::from(MIX_RATE)
}

impl Filter {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|b| b / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
        }
    }

    fn low_cut(hertz: f64, q: f64) -> Self {
        let (sin, cos) = turn(hertz).sin_cos();
        let alpha = sin / (2.0 * q);
        let edge = (1.0 + cos) / 2.0;
        Self::new(
            [edge, -(1.0 + cos), edge],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    fn bell(hertz: f64, q: f64, level: f64) -> Self {
        let (sin, cos) = turn(hertz).sin_cos();
        let alpha = sin / (2.0 * q);
        let gain = 10_f64.powf(level / 40.0);
        Self::new(
            [1.0 + alpha * gain, -2.0 * cos, 1.0 - alpha * gain],
            [1.0 + alpha / gain, -2.0 * cos, 1.0 - alpha / gain],
        )
    }

    /// Everything under or over `hertz`, half of the level at it.
    fn shelf(hertz: f64, level: f64, over: bool) -> Self {
        let (sin, cos) = turn(hertz).sin_cos();
        // A high shelf is a low one seen from the other end.
        let cos = if over { -cos } else { cos };
        let gain = 10_f64.powf(level / 40.0);
        let round = sin * std::f64::consts::SQRT_2 * gain.sqrt();
        let (more, less) = (gain + 1.0, gain - 1.0);
        let mut b = [
            gain * (more - less * cos + round),
            2.0 * gain * (less - more * cos),
            gain * (more - less * cos - round),
        ];
        let mut a = [
            more + less * cos + round,
            -2.0 * (less + more * cos),
            more + less * cos - round,
        ];
        if over {
            b[1] = -b[1];
            a[1] = -a[1];
        }
        Self::new(b, a)
    }
}

/// Runs `frames` through every filter in turn.
pub(super) fn run(filters: &[Filter], held: &mut [Memory; MOST], frames: &mut [[f64; 2]; BLOCK]) {
    for (filter, held) in filters.iter().zip(held) {
        let Filter { b, a } = *filter;
        let [mut one, mut two] = *held;
        for frame in frames.iter_mut() {
            for side in 0..2 {
                let from = frame[side];
                let to = b[0] * from + one[side];
                one[side] = b[1] * from - a[0] * to + two[side];
                two[side] = b[2] * from - a[1] * to;
                frame[side] = to;
            }
        }
        *held = [one, two];
    }
}
