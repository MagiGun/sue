//! Local timing on a timeline row, in zero-based project frames.
//! The two lanes have independent, versioned properties. Playback reads
//! the active interval directly without allocating a decoded map.

use std::ops::Range;

use sue_core::{Rate, Value};
use sue_model::Track;

const LIMIT: u32 = 100_000;
const VERSION: i64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    Drawings,
    Motion,
}

impl Lane {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Drawings => "anim.track.cadence.drawings",
            Self::Motion => "anim.track.cadence.motion",
        }
    }
}

/// A local sampling grid over [start, end). The anchor may precede the
/// start after a split, or even frame zero after a deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub fps: u32,
    pub anchor: i64,
}

impl Span {
    #[must_use]
    pub fn new(start: u32, end: u32, fps: u32) -> Option<Self> {
        let span = Self {
            start,
            end,
            fps,
            anchor: i64::from(start),
        };
        span.valid().then_some(span)
    }

    fn valid(self) -> bool {
        self.start < self.end
            && self.end <= LIMIT
            && (1..=240).contains(&self.fps)
            && self.anchor <= i64::from(self.start)
    }

    // At elapsed frame f the last tick is floor(f * local / project).
    // Its first display frame is ceil(tick * project / local). Evaluate
    // from the original anchor each time so fractional rates never drift.
    fn bounds(self, rate: Rate, frame: u32) -> (u32, u32) {
        let project = u128::from(rate.numerator());
        let local = u128::from(self.fps) * u128::from(rate.denominator());
        if !self.valid() || !(self.start..self.end).contains(&frame) || local >= project {
            return (frame, frame.saturating_add(1));
        }
        let elapsed = u128::from(i64::from(frame).abs_diff(self.anchor));
        let tick = elapsed * local / project;
        let boundary = |i: u128| {
            let at = i128::from(self.anchor) + (i * project).div_ceil(local) as i128;
            at.clamp(i128::from(self.start), i128::from(self.end)) as u32
        };
        (boundary(tick), boundary(tick + 1))
    }

    /// A partial first hold after a cut cannot reach into the removed region.
    #[must_use]
    pub fn sample(self, rate: Rate, frame: u32) -> u32 {
        self.bounds(rate, frame).0
    }

    /// The following tick or the exclusive end, whichever comes first.
    #[must_use]
    pub fn next(self, rate: Rate, frame: u32) -> u32 {
        self.bounds(rate, frame).1
    }

    /// Project frames to display as ticks for this span, including a
    /// partial first hold. Suitable for a preview before changing the row.
    pub fn ticks(self, rate: Rate) -> impl Iterator<Item = u32> {
        std::iter::successors(self.valid().then_some(self.start), move |&frame| {
            let next = self.next(rate, frame);
            (next < self.end).then_some(next)
        })
    }
}

// A flat integer list: version followed by sorted, non-overlapping
// (start, end, fps, anchor) records. Do not coerce booleans or floats.
fn records(track: &Track, lane: Lane) -> Option<&[[Value; 4]]> {
    let Some(value) = track.properties.get(lane.key()) else {
        return Some(&[]);
    };
    let Value::List(values) = value else {
        return None;
    };
    let [Value::Int(VERSION), body @ ..] = values.as_slice() else {
        return None;
    };
    let (rows, tail) = body.as_chunks::<4>();
    (tail.is_empty() && rows.len() <= LIMIT as usize).then_some(rows)
}

fn read(row: &[Value; 4]) -> Option<Span> {
    let [
        Value::Int(start),
        Value::Int(end),
        Value::Int(fps),
        Value::Int(anchor),
    ] = row
    else {
        return None;
    };
    let span = Span {
        start: u32::try_from(*start).ok()?,
        end: u32::try_from(*end).ok()?,
        fps: u32::try_from(*fps).ok()?,
        anchor: *anchor,
    };
    span.valid().then_some(span)
}

/// An absent lane is empty. Malformed or newer records must survive edits.
#[must_use]
pub fn spans(track: &Track, lane: Lane) -> Option<Vec<Span>> {
    let rows = records(track, lane)?;
    let mut out = Vec::with_capacity(rows.len());
    let mut end = 0;
    for row in rows {
        let span = read(row)?;
        if span.start < end {
            return None;
        }
        end = span.end;
        out.push(span);
    }
    Some(out)
}

/// Spans that intersect a visible range, retaining the original phase
/// and bounds. No decoding or allocation for the rest of a long take.
pub fn visible(track: &Track, lane: Lane, range: Range<u32>) -> impl Iterator<Item = Span> + '_ {
    let rows = records(track, lane).unwrap_or_default();
    let first = rows.partition_point(
        |row| matches!(&row[1], Value::Int(end) if *end <= i64::from(range.start)),
    );
    rows[first..]
        .iter()
        .map_while(read)
        .take_while(move |span| !range.is_empty() && span.start < range.end)
}

fn active(track: &Track, lane: Lane, frame: u32) -> Option<Span> {
    let rows = records(track, lane)?;
    let index = rows
        .partition_point(|row| matches!(&row[0], Value::Int(start) if *start <= i64::from(frame)))
        .checked_sub(1)?;
    let span = read(&rows[index])?;
    // Avoid an ambiguous sample without scanning the whole row on each
    // paint. Edits validate the complete table through spans().
    if index > 0 && read(&rows[index - 1])?.end > span.start
        || index + 1 < rows.len() && read(&rows[index + 1])?.start < span.end
    {
        return None;
    }
    (span.start..span.end).contains(&frame).then_some(span)
}

#[must_use]
pub fn fps(track: &Track, lane: Lane, frame: u32) -> Option<u32> {
    active(track, lane, frame).map(|span| span.fps)
}

#[must_use]
pub fn sample(track: &Track, lane: Lane, rate: Rate, frame: u32) -> u32 {
    active(track, lane, frame).map_or(frame, |span| span.sample(rate, frame))
}

#[must_use]
pub fn next(track: &Track, lane: Lane, rate: Rate, frame: u32) -> u32 {
    active(track, lane, frame)
        .map_or_else(|| frame.saturating_add(1), |span| span.next(rate, frame))
}

fn write(track: &mut Track, lane: Lane, spans: &[Span]) {
    if spans.is_empty() {
        track.properties.remove(lane.key());
        return;
    }
    let mut data = Vec::with_capacity(1 + 4 * spans.len());
    data.push(Value::Int(VERSION));
    for s in spans {
        data.extend(
            [
                i64::from(s.start),
                i64::from(s.end),
                i64::from(s.fps),
                s.anchor,
            ]
            .map(Value::Int),
        );
    }
    track.properties.set(lane.key(), Value::List(data));
}

/// Replace just the selected frames. A new rate starts its own grid,
/// even next to an identical rate. None restores the project clock.
#[must_use]
pub fn set(track: &mut Track, lane: Lane, frames: Range<u32>, fps: Option<u32>) -> bool {
    if frames.is_empty() || frames.end > LIMIT || fps.is_some_and(|n| !(1..=240).contains(&n)) {
        return false;
    }
    let Some(old) = spans(track, lane) else {
        return false;
    };
    let mut out = Vec::with_capacity(old.len() + 2);
    for &span in &old {
        if span.start < frames.start {
            out.push(Span {
                end: span.end.min(frames.start),
                ..span
            });
        }
    }
    if let Some(fps) = fps {
        out.push(Span {
            start: frames.start,
            end: frames.end,
            fps,
            anchor: i64::from(frames.start),
        });
    }
    for &span in &old {
        if span.end > frames.end {
            out.push(Span {
                start: span.start.max(frames.end),
                ..span
            });
        }
    }
    if out != old {
        write(track, lane, &out);
    }
    true
}

/// Insert or delete immediately after the playhead, then trim. Inserted
/// frames continue the playhead's rate. The surviving suffix moves with
/// its grid, so existing beats beyond the edit stay on the same drawings.
pub fn shift(track: &mut Track, frame: u32, by: i64, new_length: u32) {
    if new_length > LIMIT {
        return;
    }
    let cut = frame.saturating_add(1);
    let by = by.clamp(-i64::from(LIMIT), i64::from(LIMIT)) as i32;
    let resume = cut.saturating_add((-by).max(0) as u32);
    for lane in [Lane::Drawings, Lane::Motion] {
        let Some(old) = spans(track, lane) else {
            continue;
        };
        if old.is_empty() {
            continue;
        }
        let mut out = Vec::with_capacity(old.len() + 1);
        for &span in &old {
            if by == 0 || span.start < cut {
                let end = if by == 0 || span.end < cut {
                    span.end
                } else {
                    cut.saturating_add(by.max(0) as u32)
                }
                .min(new_length);
                if span.start < end {
                    out.push(Span { end, ..span });
                }
            }
            if by != 0 && span.end > resume {
                let start = span.start.max(resume).saturating_add_signed(by);
                let end = span.end.saturating_add_signed(by).min(new_length);
                if start < end {
                    let anchor = span.anchor.saturating_add(i64::from(by));
                    if let Some(prev) = out.last_mut()
                        && prev.end == start
                        && prev.anchor == anchor
                        && prev.fps == span.fps
                    {
                        prev.end = end;
                    } else {
                        out.push(Span {
                            start,
                            end,
                            anchor,
                            ..span
                        });
                    }
                }
            }
        }
        if out != old {
            write(track, lane, &out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Lane::{Drawings, Motion};

    fn span(start: u32, end: u32, fps: u32) -> Span {
        Span::new(start, end, fps).unwrap()
    }

    #[test]
    fn preview_matches_lookup_at_both_edges_and_on_every_hold() {
        let mut track = Track::default();
        let rate = Rate::FPS_60;
        let preview = span(7, 20, 24);
        assert_eq!(preview.ticks(rate).collect::<Vec<_>>(), [7, 10, 12, 15, 17]);
        assert!(set(&mut track, Drawings, 7..20, Some(24)));
        assert!(set(&mut track, Motion, 7..20, Some(12)));
        assert_eq!(fps(&track, Drawings, 6), None);
        assert_eq!(fps(&track, Drawings, 7), Some(24));
        assert_eq!(fps(&track, Drawings, 20), None);
        for frame in 0..24 {
            assert_eq!(
                preview.sample(rate, frame),
                sample(&track, Drawings, rate, frame)
            );
            assert_eq!(
                preview.next(rate, frame),
                next(&track, Drawings, rate, frame)
            );
        }
        assert_eq!(sample(&track, Motion, rate, 11), 7);
        assert_eq!(next(&track, Motion, rate, 11), 12);
        assert_eq!(sample(&track, Motion, rate, 12), 12);
        assert_eq!(next(&track, Drawings, rate, 19), 20);
        assert_eq!(next(&track, Drawings, rate, 20), 21);
    }

    #[test]
    fn no_drift_against_a_frame_by_frame_rational_clock() {
        for (rate, local) in [
            (Rate::FPS_59_94, 24),
            (Rate::FPS_29_97, 12),
            (Rate::FPS_23_976, 24),
            (Rate::FPS_25, 12),
            (Rate::FPS_30, 1),
            (Rate::FPS_60, 60),
            (Rate::FPS_60, 240),
            (Rate::new(u32::MAX, 1), 240),
            (Rate::new(1, u32::MAX), 1),
        ] {
            let grid = span(17, LIMIT, local);
            let mut expected = vec![grid.start];
            let mut remainder = 0_u64;
            let project = u64::from(rate.numerator());
            for i in grid.start + 1..grid.end {
                remainder += u64::from(local) * u64::from(rate.denominator());
                if remainder >= project {
                    expected.push(i);
                    remainder %= project;
                }
            }
            assert!(grid.ticks(rate).eq(expected.iter().copied()));
            expected.push(grid.end);
            for block in expected.windows(2) {
                for frame in block[0]..block[1] {
                    assert_eq!(grid.sample(rate, frame), block[0]);
                    assert_eq!(grid.next(rate, frame), block[1]);
                }
            }
        }
    }

    #[test]
    fn a_new_interval_restarts_the_grid_and_protects_the_suffix() {
        let mut track = Track::default();
        assert!(set(&mut track, Drawings, 2..26, Some(12)));
        assert!(set(&mut track, Drawings, 6..14, Some(12)));
        let right = Span {
            start: 14,
            ..span(2, 26, 12)
        };
        assert_eq!(
            spans(&track, Drawings).unwrap(),
            [span(2, 6, 12), span(6, 14, 12), right]
        );
        assert_eq!(right.ticks(Rate::FPS_60).collect::<Vec<_>>(), [14, 17, 22]);
        assert_eq!(sample(&track, Drawings, Rate::FPS_60, 8), 6);
        assert_eq!(sample(&track, Drawings, Rate::FPS_60, 16), 14);
        assert!(set(&mut track, Drawings, 4..14, None));
        assert_eq!(spans(&track, Drawings).unwrap(), [span(2, 4, 12), right]);
        assert_eq!(sample(&track, Drawings, Rate::FPS_60, 9), 9);
        assert!(set(&mut track, Drawings, 0..LIMIT, None));
        assert_eq!(track, Track::default());
        assert!(set(&mut track, Drawings, 0..LIMIT, None));
    }

    #[test]
    fn inserting_after_a_frame_moves_future_beats_and_is_reversible() {
        let mut track = Track::default();
        assert!(set(&mut track, Drawings, 0..24, Some(12)));
        assert!(set(&mut track, Motion, 7..15, Some(24)));
        let saved = track.clone();
        shift(&mut track, 6, 3, 27);
        let after = Span {
            start: 10,
            end: 27,
            fps: 12,
            anchor: 3,
        };
        assert_eq!(spans(&track, Drawings).unwrap(), [span(0, 10, 12), after]);
        assert_eq!(
            after.ticks(Rate::FPS_60).collect::<Vec<_>>(),
            [10, 13, 18, 23]
        );
        assert_eq!(spans(&track, Motion).unwrap(), [span(10, 18, 24)]);
        shift(&mut track, 6, -3, 24);
        assert_eq!(track, saved);
        shift(&mut track, 14, 2, 24);
        assert_eq!(spans(&track, Motion).unwrap(), [span(7, 17, 24)]);
        assert_eq!(fps(&track, Drawings, 24), None);
    }

    #[test]
    fn delete_can_move_the_grid_origin_before_frame_zero() {
        let mut track = Track::default();
        assert!(set(&mut track, Drawings, 0..24, Some(12)));
        assert!(set(&mut track, Motion, 4..11, Some(15)));
        shift(&mut track, 3, -7, 17);
        let tail = Span {
            start: 4,
            end: 17,
            fps: 12,
            anchor: -7,
        };
        assert_eq!(spans(&track, Drawings).unwrap(), [span(0, 4, 12), tail]);
        assert_eq!(tail.ticks(Rate::FPS_60).collect::<Vec<_>>(), [4, 8, 13]);
        assert_eq!(spans(&track, Motion), Some(Vec::new()));
        shift(&mut track, 0, 0, 8);
        assert_eq!(
            spans(&track, Drawings).unwrap(),
            [span(0, 4, 12), Span { end: 8, ..tail }]
        );
        shift(&mut track, 0, i64::MAX, LIMIT);
        assert_eq!(spans(&track, Drawings).unwrap(), [span(0, LIMIT, 12)]);
        shift(&mut track, 0, i64::MIN, 1);
        assert_eq!(spans(&track, Drawings).unwrap(), [span(0, 1, 12)]);
    }

    #[test]
    fn invalid_edits_and_unreadable_values_are_preserved() {
        let mut track = Track::default();
        track.properties.set("anim.track.notes", "Keep me");
        let empty = track.clone();
        for (range, value) in [
            (3..3, None),
            (0..LIMIT + 1, Some(12)),
            (0..1, Some(0)),
            (0..1, Some(241)),
        ] {
            assert!(!set(&mut track, Motion, range, value));
            assert_eq!(track, empty);
        }
        let wire = |values: &[i64]| Value::List(values.iter().copied().map(Value::Int).collect());
        for invalid in [
            Value::Text("unknown".to_owned()),
            wire(&[]),
            wire(&[2, 0, 5, 12, 0]),
            wire(&[1, 0, 5, 12]),
            wire(&[1, -1, 5, 12, 0]),
            wire(&[1, 5, 5, 12, 5]),
            wire(&[1, 0, 100_001, 12, 0]),
            wire(&[1, 0, 5, 0, 0]),
            wire(&[1, 0, 5, 241, 0]),
            wire(&[1, 0, 5, 12, 1]),
            wire(&[1, 0, 5, 12, 0, 4, 8, 12, 4]),
            Value::List(vec![
                Value::Int(1),
                Value::Int(0),
                Value::Int(10),
                Value::Float(12.),
                Value::Int(0),
            ]),
        ] {
            track.properties.set(Motion.key(), invalid);
            let saved = track.clone();
            assert_eq!(spans(&track, Motion), None);
            assert_eq!(sample(&track, Motion, Rate::FPS_60, 3), 3);
            assert!(!set(&mut track, Motion, 0..5, None));
            shift(&mut track, 1, 2, 10);
            assert_eq!(track, saved);
        }
        track.properties.set(Motion.key(), wire(&[2, 0, 5, 12, 0]));
        assert_eq!(fps(&track, Motion, 3), None);
        assert_eq!(sample(&track, Motion, Rate::FPS_60, 3), 3);
        assert_eq!(next(&track, Motion, Rate::FPS_60, 3), 4);
    }
}
