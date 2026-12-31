//! The safety limiter at the end of the mix. It turns an overload down for
//! a moment instead of cutting the tops off the wave, and leaves a mix
//! that fits untouched to the last bit.
//!
//! It keeps no history: the gain of a sample depends on its neighbours
//! only, so any part of the timeline renders as it does in the whole. A
//! long hold keeps the gain still between the peaks of a low note.

/// The gain moves over this many samples to either side (5 ms).
const RAMP: usize = 240;
/// How long a peak still counts after it passed (40 ms).
const HOLD: usize = 1920;
const LEAD: usize = HOLD + RAMP;
const TAIL: usize = RAMP * 2;
/// Whole gains, so a running sum is the same from every start.
const ONE: u32 = 1 << 30;
const CHUNK: usize = 1 << 16;

fn over(samples: &[f32]) -> bool {
    samples
        .iter()
        .any(|sample| sample.is_nan() || sample.abs() > 1.0)
}

fn needed(frame: [f32; 2]) -> u32 {
    let peak = frame[0].abs().max(frame[1].abs());
    if peak <= 1.0 {
        ONE
    } else {
        // Round down: the result may not reach over full scale.
        (f64::from(ONE) / f64::from(peak)) as u32
    }
}

/// `raw` writes any stretch of the mix. Fill `out` with it from `first`
/// on, limited to full scale.
pub(in crate::anim) fn limited(first: u64, out: &mut [f32], raw: impl Fn(u64, &mut [f32])) {
    for (index, chunk) in out.chunks_mut(CHUNK * 2).enumerate() {
        chunk_from(first.saturating_add((index * CHUNK) as u64), chunk, &raw);
    }
}

fn chunk_from(first: u64, out: &mut [f32], raw: &impl Fn(u64, &mut [f32])) {
    raw(first, out);
    let frames = out.len() / 2;
    let mut around = [0.0_f32; (LEAD + TAIL) * 2];
    let (lead, tail) = around.split_at_mut(LEAD * 2);
    let before = first.min(LEAD as u64) as usize;
    raw(first - before as u64, &mut lead[(LEAD - before) * 2..]);
    raw(first.saturating_add(frames as u64), tail);
    if !over(out) && !over(lead) && !over(tail) {
        return;
    }
    let gains: Vec<u32> = [&*lead, &*out, &*tail]
        .into_iter()
        .flat_map(|part| part.as_chunks::<2>().0)
        .map(|frame| needed(*frame))
        .collect();
    // The least gain from HOLD before to RAMP after each sample, then the
    // average over RAMP to either side. Every average that covers a peak
    // is made of gains that already allow for it.
    let least = lowest(&gains, HOLD + RAMP + 1);
    let width = RAMP * 2 + 1;
    let mut sum: u64 = least[..width - 1].iter().copied().map(u64::from).sum();
    let full = width as u64 * u64::from(ONE);
    for (index, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        sum += u64::from(least[index + width - 1]);
        if sum != full || over(frame) {
            let gain = (sum as f64 / full as f64) as f32;
            for value in frame {
                let turned = *value * gain;
                *value = if turned.is_finite() {
                    turned.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
            }
        }
        sum -= u64::from(least[index]);
    }
}

/// The least value of every window of `width` values.
fn lowest(values: &[u32], width: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(values.len() + 1 - width);
    let mut waiting = std::collections::VecDeque::new();
    for (index, value) in values.iter().enumerate() {
        while waiting.back().is_some_and(|last| values[*last] >= *value) {
            waiting.pop_back();
        }
        waiting.push_back(index);
        if waiting.front().is_some_and(|front| front + width <= index) {
            waiting.pop_front();
        }
        if index + 1 >= width {
            out.push(values[waiting[0]]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f64, level: f64) -> impl Fn(u64, &mut [f32]) {
        move |first, out| {
            for (index, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let t = (first + index as u64) as f64 / 48_000.0;
                let value = (level * (std::f64::consts::TAU * hertz * t).sin()) as f32;
                *frame = [value, value * 0.5];
            }
        }
    }

    #[test]
    fn a_mix_that_fits_stays_as_it_is_and_an_overload_keeps_its_wave() {
        let raw = tone(441.0, 1.0);
        let mut plain = vec![0.0; 40_000];
        raw(7, &mut plain);
        let mut out = plain.clone();
        limited(7, &mut out, &raw);
        assert_eq!(out, plain, "full scale is not an overload");

        for hertz in [30.0, 441.0, 5_000.0] {
            let raw = tone(hertz, 2.0);
            let mut out = vec![0.0; 96_000];
            limited(0, &mut out, &raw);
            assert!(out.iter().all(|sample| sample.abs() <= 1.0));
            // Away from the edges the gain stands still: the wave is the
            // same, only half as loud, with no flat tops.
            let mut wave = vec![0.0; 96_000];
            raw(0, &mut wave);
            let far = (24_000..72_000).map(|i| (out[i] - wave[i] * 0.5).abs());
            let worst = far.fold(0.0_f32, f32::max);
            assert!(worst < 0.001, "{hertz} Hz is {worst} off");
        }
    }

    #[test]
    fn every_part_of_a_limited_mix_equals_the_whole() {
        // Two loud bursts between quiet stretches. Made in one place: a
        // compiler may round a sine another way where it is inlined.
        #[inline(never)]
        fn raw(first: u64, out: &mut [f32]) {
            for (index, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let at = first + index as u64;
                let loud = (3_000..3_050).contains(&at) || (150_000..150_900).contains(&at);
                let t = at as f32 * 0.07;
                *frame = [t.sin() * if loud { 3.7 } else { 0.9 }, t.cos() * 0.9];
            }
        }
        let mut whole = vec![0.0; 320_000];
        limited(0, &mut whole, raw);
        for (first, frames) in [
            (0, 1),
            (0, 900),
            (2_999, 17),
            (3_049, 4_000),
            (131_000, 28_000),
        ] {
            let mut part = vec![0.0; frames * 2];
            limited(first as u64, &mut part, raw);
            assert_eq!(part, whole[first * 2..(first + frames) * 2], "from {first}");
        }
        let mut quiet = vec![0.0; 2_000];
        raw(60_000, &mut quiet);
        assert_eq!(whole[120_000..122_000], quiet, "untouched between them");
    }

    #[test]
    fn a_broken_sample_never_reaches_the_speakers() {
        let raw = |first: u64, out: &mut [f32]| {
            for (index, value) in out.iter_mut().enumerate() {
                *value = match first as usize * 2 + index {
                    10 => f32::INFINITY,
                    900 => f32::NAN,
                    _ => 0.5,
                };
            }
        };
        let mut out = vec![0.0; 4_000];
        limited(0, &mut out, raw);
        assert!(
            out.iter()
                .all(|sample| sample.is_finite() && sample.abs() <= 1.0)
        );
    }
}
