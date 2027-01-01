//! Frames that each show as long as their file says, on a timeline that
//! has one rate.
//!
//! The rate is the lowest whole number of frames a second at which every
//! time comes back to the very millisecond it was, up to 60. Without one
//! it is the rate all the times are a multiple of, up to 120, which may
//! be a fraction. Without that it is the rate that is off by the least,
//! and the times of the file are kept beside the timeline: while it stays
//! as it is they go back into the file as they were.

use std::collections::{BTreeMap, BTreeSet};

use sue_core::{Rate, Value};

use crate::anim::MAX_TIMELINE_FRAMES;

/// The highest whole rate that is tried.
const WHOLE: u32 = 60;
/// The highest rate at all.
const HIGHEST: u32 = 120;

/// How a file's frames lie on a timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Times {
    /// The timeline's rate.
    pub rate: Rate,
    /// How many frames of the timeline each frame of the file shows for.
    pub spans: Vec<u32>,
    /// Every time comes back to the millisecond.
    pub exact: bool,
}

/// How many frames at `rate` come closest to `ms`, one at least.
pub(super) fn span(ms: u16, rate: Rate) -> u32 {
    let (n, d) = (u64::from(rate.numerator()), u64::from(rate.denominator()));
    let frames = (u64::from(ms) * n + 500 * d) / (1000 * d);
    u32::try_from(frames.max(1)).unwrap_or(u32::MAX)
}

/// How long `span` frames at `rate` show, in 1/1000 s, as far as an
/// Aseprite file can say it.
#[must_use]
pub fn millis(span: u32, rate: Rate) -> u16 {
    let (n, d) = (u64::from(rate.numerator()), u64::from(rate.denominator()));
    let ms = (u64::from(span) * 1000 * d + n / 2) / n;
    u16::try_from(ms.max(1)).unwrap_or(u16::MAX)
}

fn common(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common(b, a % b) }
}

/// The timeline for frames that show for `ms`.
#[must_use]
pub fn choose(ms: &[u16]) -> Times {
    let kinds: BTreeSet<u16> = ms.iter().copied().collect();
    let all = kinds.iter().fold(0, |all, ms| common(all, u32::from(*ms)));
    let off = |rate: Rate| {
        let off = kinds
            .iter()
            .map(|ms| millis(span(*ms, rate), rate).abs_diff(*ms));
        off.max().unwrap_or_default()
    };
    let fits = |rate: Rate| {
        let frames: u64 = ms.iter().map(|ms| u64::from(span(*ms, rate))).sum();
        frames <= u64::from(MAX_TIMELINE_FRAMES)
    };
    let shared = (all > 0 && 1000 <= all * HIGHEST).then(|| Rate::new(1000, all.max(1)));
    let rates = (1..=WHOLE)
        .map(|rate| Rate::new(rate, 1))
        .chain(shared)
        .chain([Rate::new(100, 1), Rate::new(HIGHEST, 1)])
        // Files that show for hours.
        .chain([2, 5, 10, 30, 66].map(|seconds| Rate::new(1, seconds)))
        .filter(|rate| fits(*rate));
    // The first of the best: a lower rate goes before a higher one.
    let mut best: Option<(u16, Rate)> = None;
    for rate in rates {
        let off = off(rate);
        if best.is_none_or(|(least, _)| off < least) {
            best = Some((off, rate));
        }
        if off == 0 {
            break;
        }
    }
    let (off, rate) = best.unwrap_or((1, Rate::new(1, 1)));
    Times {
        rate,
        spans: ms.iter().map(|ms| span(*ms, rate)).collect(),
        exact: off == 0,
    }
}

impl Times {
    /// The times of the file, to keep with the picture.
    pub(super) fn kept(&self, ms: impl Iterator<Item = u16>) -> Value {
        let spans = self.spans.iter().flat_map(|span| span.to_le_bytes());
        let mut map = BTreeMap::new();
        map.insert("rate".to_owned(), i64::from(self.rate.numerator()).into());
        map.insert("per".to_owned(), i64::from(self.rate.denominator()).into());
        map.insert("spans".to_owned(), Value::Bytes(spans.collect()));
        let ms = ms.flat_map(u16::to_le_bytes);
        map.insert("ms".to_owned(), Value::Bytes(ms.collect()));
        Value::Map(map)
    }

    /// The times kept with a picture, if `spans` at `rate` are still what
    /// they were made into.
    pub(super) fn kept_for(kept: &Value, spans: &[u32], rate: Rate) -> Option<Vec<u16>> {
        let Value::Map(map) = kept else {
            return None;
        };
        let bytes = |key: &str| match map.get(key) {
            Some(Value::Bytes(bytes)) => Some(bytes.as_slice()),
            _ => None,
        };
        let same = map.get("rate")?.as_i64()? == i64::from(rate.numerator())
            && map.get("per")?.as_i64()? == i64::from(rate.denominator());
        let before = bytes("spans")?.as_chunks::<4>().0.iter();
        let ms = bytes("ms")?.as_chunks::<2>().0;
        (same
            && ms.len() == spans.len()
            && before
                .map(|span| u32::from_le_bytes(*span))
                .eq(spans.iter().copied()))
        .then(|| ms.iter().map(|ms| u16::from_le_bytes(*ms)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_gives_every_time_back() {
        for (ms, rate, spans) in [
            (
                &[100, 100, 50, 250][..],
                Rate::new(20, 1),
                &[2, 2, 1, 5][..],
            ),
            (&[100, 100], Rate::new(10, 1), &[1, 1]),
            (&[83, 83, 167], Rate::new(12, 1), &[1, 1, 2]),
            (&[33, 100], Rate::new(30, 1), &[1, 3]),
            (&[16, 32], Rate::new(125, 2), &[1, 2]),
            (&[1000], Rate::new(1, 1), &[1]),
        ] {
            let times = choose(ms);
            assert_eq!(
                (times.rate, times.spans.as_slice()),
                (rate, spans),
                "{ms:?}"
            );
            assert!(times.exact, "{ms:?}");
            let back: Vec<u16> = times.spans.iter().map(|span| millis(*span, rate)).collect();
            assert_eq!(back, ms);
        }
    }

    #[test]
    fn times_no_rate_has_are_kept() {
        let ms = [33, 34, 101, 7];
        let times = choose(&ms);
        assert!(!times.exact);
        for (ms, span) in ms.iter().zip(&times.spans) {
            assert!(millis(*span, times.rate).abs_diff(*ms) <= 4);
        }
        let kept = times.kept(ms.into_iter());
        assert_eq!(
            Times::kept_for(&kept, &times.spans, times.rate).as_deref(),
            Some(&ms[..])
        );
        let mut changed = times.spans.clone();
        changed[0] += 1;
        assert_eq!(Times::kept_for(&kept, &changed, times.rate), None);
        assert_eq!(Times::kept_for(&kept, &times.spans, Rate::new(1, 1)), None);
    }

    #[test]
    fn a_long_file_fits_the_timeline() {
        let times = choose(&vec![u16::MAX; 65_535]);
        let frames: u64 = times.spans.iter().map(|span| u64::from(*span)).sum();
        assert!(frames <= u64::from(MAX_TIMELINE_FRAMES), "{frames}");
        let times = choose(&[1, u16::MAX].repeat(32_000));
        let frames: u64 = times.spans.iter().map(|span| u64::from(*span)).sum();
        assert!(frames <= u64::from(MAX_TIMELINE_FRAMES), "{frames}");
        assert_eq!(choose(&[]).spans, Vec::<u32>::new());
    }
}
