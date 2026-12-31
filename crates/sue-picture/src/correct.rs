//! Correct Line, as in Clip Studio Paint: tools that rework vector lines
//! after they are drawn. Control point moves, adds, deletes, turns into
//! corners, widens, fades and splits at a line's control points; Pinch
//! vector line pulls a stretch of a line along; Simplify vector line
//! smooths what the brush passes over; Connect vector lines joins ends that
//! meet; Adjust line width thickens, narrows, scales or fixes the width;
//! Redraw vector line and Redraw vector line width trace over a line to
//! reshape it or give it the pen's pressure. Remove dust takes small specks
//! off a raster layer.
//!
//! A line's control points are its samples flagged [`CONTROL`], or, for a
//! line without flags, the samples a simplified copy of it keeps.

use crate::brush::Sample;
use crate::depth::Depth;
use crate::select::Run;
use crate::vector::{self, CONTROL, CORNER, Line};

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far `p` is from the segment `a` to `b`.
fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    distance(p, [a[0] + dx * t, a[1] + dy * t])
}

/// A point `u` of the way from `p1` to `p2` on a Catmull-Rom curve.
fn catmull_rom([p0, p1, p2, p3]: [[f32; 2]; 4], u: f32) -> [f32; 2] {
    let (u2, u3) = (u * u, u * u * u);
    [0, 1].map(|axis| {
        0.5 * (2.0 * p1[axis]
            + (p2[axis] - p0[axis]) * u
            + (2.0 * p0[axis] - 5.0 * p1[axis] + 4.0 * p2[axis] - p3[axis]) * u2
            + (3.0 * p1[axis] - p0[axis] - 3.0 * p2[axis] + p3[axis]) * u3)
    })
}

/// The indices of `samples` a copy simplified within `tolerance` pixels
/// keeps (Douglas and Peucker), the first and last always.
#[must_use]
pub fn simplified(samples: &[Sample], tolerance: f32) -> Vec<usize> {
    if samples.len() <= 2 {
        return (0..samples.len()).collect();
    }
    let last = samples.len() - 1;
    let mut keep = vec![false; samples.len()];
    keep[0] = true;
    keep[last] = true;
    let mut stack = vec![(0, last)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (mut far, mut index) = (0.0, a);
        for (k, sample) in samples.iter().enumerate().take(b).skip(a + 1) {
            let away = segment_distance(sample.at, samples[a].at, samples[b].at);
            if away > far {
                far = away;
                index = k;
            }
        }
        if far > tolerance {
            keep[index] = true;
            stack.push((a, index));
            stack.push((index, b));
        }
    }
    (0..samples.len()).filter(|index| keep[*index]).collect()
}

/// `points` simplified within `tolerance` pixels.
#[must_use]
pub fn simplified_points(points: &[[f32; 2]], tolerance: f32) -> Vec<[f32; 2]> {
    let samples: Vec<Sample> = points
        .iter()
        .map(|at| Sample {
            at: *at,
            pressure: 1.0,
            speed: 0.0,
            tilt: 0.0,
            lean: [0.0, 0.0],
            width: 1.0,
            alpha: 1.0,
        })
        .collect();
    simplified(&samples, tolerance)
        .into_iter()
        .map(|index| points[index])
        .collect()
}

impl Line {
    /// The line's control points, as sample indices in order.
    #[must_use]
    pub fn controls(&self) -> Vec<usize> {
        if self.marks.len() == self.samples.len()
            && self.marks.iter().any(|mark| mark & CONTROL != 0)
        {
            (0..self.samples.len())
                .filter(|index| self.marks[*index] & CONTROL != 0)
                .collect()
        } else {
            simplified(&self.samples, (self.tip.size * 0.25).clamp(1.0, 6.0))
        }
    }

    /// `true` if sample `index` is a corner.
    #[must_use]
    pub fn is_corner(&self, index: usize) -> bool {
        self.marks.get(index).is_some_and(|mark| mark & CORNER != 0)
    }

    /// Keeps the control points as flags, so they can change.
    fn fix_marks(&mut self) {
        if self.marks.len() == self.samples.len()
            && self.marks.iter().any(|mark| mark & CONTROL != 0)
        {
            return;
        }
        let controls = self.controls();
        self.marks = vec![0; self.samples.len()];
        for control in controls {
            self.marks[control] |= CONTROL;
        }
    }

    /// The control points around control `index`: the one before and the
    /// one after.
    fn neighbors(&self, index: usize) -> (Option<usize>, Option<usize>) {
        let controls = self.controls();
        let Some(at) = controls.iter().position(|control| *control == index) else {
            return (None, None);
        };
        (
            at.checked_sub(1).map(|before| controls[before]),
            controls.get(at + 1).copied(),
        )
    }

    /// Replaces the samples strictly between `from` and `to` with points
    /// `point(u)` (u from 0 to 1), their other values taken along the old
    /// path.
    fn replace_between(&mut self, from: usize, to: usize, point: impl Fn(f32) -> [f32; 2]) {
        let arcs = vector::arcs(&self.samples);
        let span = arcs[to] - arcs[from];
        let steps = span.ceil().max(1.0) as usize;
        let fresh: Vec<Sample> = (1..steps)
            .map(|step| {
                let u = step as f32 / steps as f32;
                Sample {
                    at: point(u),
                    ..vector::at_arc(&self.samples, &arcs, arcs[from] + span * u)
                }
            })
            .collect();
        self.fix_marks();
        let count = fresh.len();
        self.samples.splice(from + 1..to, fresh);
        self.marks
            .splice(from + 1..to, std::iter::repeat_n(0, count));
    }
}

/// The control point within `reach` of `at`, nearest: its line and sample.
#[must_use]
pub fn control_at(lines: &[Line], at: [f32; 2], reach: f32) -> Option<(usize, usize)> {
    lines
        .iter()
        .enumerate()
        .flat_map(|(line, this)| this.controls().into_iter().map(move |index| (line, index)))
        .map(|(line, index)| ((line, index), distance(lines[line].samples[index].at, at)))
        .filter(|(_, away)| *away <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(hit, _)| hit)
}

/// The line within `reach` of `at`, nearest, and how far along it.
#[must_use]
pub fn line_at(lines: &[Line], at: [f32; 2], reach: f32) -> Option<(usize, f32)> {
    lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            let arcs = vector::arcs(&line.samples);
            let along = vector::touch(&line.samples, &arcs, at, reach)?;
            let away = distance(vector::at_arc(&line.samples, &arcs, along).at, at);
            Some(((index, along), away))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(hit, _)| hit)
}

/// How much sample `k` follows control `index`, from 1 there to 0 at the
/// controls either side.
fn follow(line: &Line, arcs: &[f32], index: usize, k: usize) -> f32 {
    let (before, after) = line.neighbors(index);
    if k == index {
        1.0
    } else if k < index {
        before.map_or(1.0, |from| {
            smooth((arcs[k] - arcs[from]) / (arcs[index] - arcs[from]).max(1e-3))
        })
    } else {
        after.map_or(1.0, |to| {
            smooth((arcs[to] - arcs[k]) / (arcs[to] - arcs[index]).max(1e-3))
        })
    }
}

/// The samples control `index` reaches: from the control before it to the
/// one after.
fn reach_of(line: &Line, index: usize) -> std::ops::RangeInclusive<usize> {
    let (before, after) = line.neighbors(index);
    before.unwrap_or(index)..=after.unwrap_or(index)
}

/// Move control points: control `index` of `line` moved by `by`, the path
/// to the controls either side following smoothly.
pub fn move_control(line: &mut Line, index: usize, by: [f32; 2]) {
    let arcs = vector::arcs(&line.samples);
    for k in reach_of(line, index) {
        let weight = follow(line, &arcs, index, k);
        line.samples[k].at[0] += by[0] * weight;
        line.samples[k].at[1] += by[1] * weight;
    }
}

/// Adjust line width (or, with `opacity`, opacity) at control `index`: the
/// width there times `factor`, less and less toward the controls either
/// side.
pub fn shape_control(line: &mut Line, index: usize, factor: f32, opacity: bool) {
    let arcs = vector::arcs(&line.samples);
    for k in reach_of(line, index) {
        let scale = 1.0 + (factor - 1.0) * follow(line, &arcs, index, k);
        let sample = &mut line.samples[k];
        if opacity {
            sample.alpha = (sample.alpha * scale).clamp(0.0, 1.0);
        } else {
            sample.width = (sample.width * scale).clamp(0.0, 20.0);
        }
    }
}

/// Add control point: a control point on `line` at `along` (distance along
/// it); returns its sample.
pub fn add_control(line: &mut Line, along: f32) -> usize {
    line.fix_marks();
    let arcs = vector::arcs(&line.samples);
    let near = arcs
        .partition_point(|arc| *arc < along)
        .min(line.samples.len() - 1);
    let closest = [near.saturating_sub(1), near]
        .into_iter()
        .min_by(|a, b| {
            (arcs[*a] - along)
                .abs()
                .total_cmp(&(arcs[*b] - along).abs())
        })
        .unwrap_or(near);
    let index = if (arcs[closest] - along).abs() <= 0.5 {
        closest
    } else {
        let sample = vector::at_arc(&line.samples, &arcs, along);
        line.samples.insert(near, sample);
        line.marks.insert(near, 0);
        near
    };
    line.marks[index] |= CONTROL;
    index
}

/// Delete control point `index`: the path between the controls either side
/// runs smoothly through the ones left, and an end goes back to the next
/// control. `false` when the line has too few to lose one.
pub fn delete_control(line: &mut Line, index: usize) -> bool {
    let controls = line.controls();
    let Some(at) = controls.iter().position(|control| *control == index) else {
        return false;
    };
    if controls.len() <= 2 {
        return false;
    }
    line.fix_marks();
    if at == 0 {
        line.samples.drain(..controls[1]);
        line.marks.drain(..controls[1]);
        return true;
    }
    if at == controls.len() - 1 {
        line.samples.truncate(controls[at - 1] + 1);
        line.marks.truncate(controls[at - 1] + 1);
        return true;
    }
    let point = |k: Option<usize>| k.map(|k| line.samples[k].at);
    let (before, after) = (controls[at - 1], controls[at + 1]);
    let p1 = line.samples[before].at;
    let p2 = line.samples[after].at;
    let p0 = point(at.checked_sub(2).map(|k| controls[k])).unwrap_or(p1);
    let p3 = point(controls.get(at + 2).copied()).unwrap_or(p2);
    line.marks[index] = 0;
    line.replace_between(before, after, |u| catmull_rom([p0, p1, p2, p3], u));
    true
}

/// Switch corner at control `index`: a corner runs straight to the
/// controls either side, a smooth point curves through them.
pub fn switch_corner(line: &mut Line, index: usize) {
    line.fix_marks();
    let corner = !line.is_corner(index);
    let controls = line.controls();
    let Some(at) = controls.iter().position(|control| *control == index) else {
        return;
    };
    if corner {
        line.marks[index] |= CORNER;
    } else {
        line.marks[index] &= !CORNER;
    }
    // Where the controls are, before any of the path moves.
    let points: Vec<[f32; 2]> = controls.iter().map(|k| line.samples[*k].at).collect();
    let position = |k: usize| points[k];
    // After first, so the indices before it stay put.
    if let Some(&after) = controls.get(at + 1) {
        let (p1, p2) = (position(at), position(at + 1));
        let p0 = at.checked_sub(1).map_or(p1, position);
        let p3 = if at + 2 < points.len() {
            position(at + 2)
        } else {
            p2
        };
        line.replace_between(index, after, |u| {
            if corner {
                [p1[0] + (p2[0] - p1[0]) * u, p1[1] + (p2[1] - p1[1]) * u]
            } else {
                catmull_rom([p0, p1, p2, p3], u)
            }
        });
    }
    if let Some(before) = at.checked_sub(1).map(|k| controls[k]) {
        let (p1, p2) = (position(at - 1), position(at));
        let p0 = at.checked_sub(2).map_or(p1, position);
        let p3 = if at + 1 < points.len() {
            position(at + 1)
        } else {
            p2
        };
        line.replace_between(before, index, |u| {
            if corner {
                [p1[0] + (p2[0] - p1[0]) * u, p1[1] + (p2[1] - p1[1]) * u]
            } else {
                catmull_rom([p0, p1, p2, p3], u)
            }
        });
    }
}

/// Split line: `lines[line]` becomes two at `along`.
pub fn split(lines: &mut Vec<Line>, line: usize, along: f32) -> bool {
    let this = &lines[line];
    let arcs = vector::arcs(&this.samples);
    let total = arcs.last().copied().unwrap_or(0.0);
    if along <= 0.5 || total - along <= 0.5 {
        return false;
    }
    let first = this.part(&arcs, 0.0, along, false);
    let second = this.part(&arcs, along, total, true);
    lines.splice(line..=line, [first, second]);
    true
}

/// Pinch's Add control point: a control point on `line`, pinched from
/// `base`, where `along` (an arc length on `base`) lies now. Returns its
/// index among the samples.
pub fn add_control_after(line: &mut Line, base: &Line, along: f32) -> usize {
    let total = |samples: &[Sample]| vector::arcs(samples).last().copied().unwrap_or(0.0);
    let (was, now) = (total(&base.samples), total(&line.samples));
    let at = if was > 0.0 { along * now / was } else { along };
    add_control(line, at)
}

/// Pinch vector line's Fix end: both ends stay where they are.
pub const FIX_BOTH: u8 = 0;
/// Pinch vector line's Fix end: neither end is held.
pub const FIX_NONE: u8 = 1;
/// Pinch vector line's Fix end: the end farther from the pull stays, the
/// nearer one moves with it.
pub const FIX_FAR: u8 = 2;

/// Pinch vector line: the stretch of `base` within `range` of `along`
/// moved by `by`, sharper the higher `level` (1 to 5); `fix` says which
/// ends stay where they are (`FIX_*`).
#[must_use]
pub fn pinch(base: &Line, along: f32, by: [f32; 2], range: f32, level: u32, fix: u8) -> Line {
    let mut line = base.clone();
    // A line drawn quickly keeps few points, far apart: put points along it
    // close enough that the stretch in range bends smoothly.
    let step = (range / 6.0).max(1.0);
    let arcs = vector::arcs(&base.samples);
    if arcs.windows(2).any(|pair| pair[1] - pair[0] > step) {
        let total = arcs.last().copied().unwrap_or(0.0);
        let count = (total / step).ceil() as usize;
        line.samples = (0..=count)
            .map(|k| vector::at_arc(&base.samples, &arcs, (k as f32 * step).min(total)))
            .collect();
        line.marks.clear();
    }
    let base = line.clone();
    let arcs = vector::arcs(&base.samples);
    let total = arcs.last().copied().unwrap_or(0.0);
    let hold = along.min(total - along).max(1.0);
    // The far end is the one the pull is not nearer to.
    let far_is_end = along < total / 2.0;
    let from_far = |arc: f32| if far_is_end { total - arc } else { arc };
    let far_hold = from_far(along).max(1.0);
    for (k, sample) in line.samples.iter_mut().enumerate() {
        let away = (arcs[k] - along).abs();
        if away >= range {
            continue;
        }
        let mut weight = smooth(1.0 - away / range.max(1e-3)).powi(level.clamp(1, 5) as i32);
        match fix {
            FIX_BOTH => weight *= (arcs[k].min(total - arcs[k]) / hold).clamp(0.0, 1.0),
            FIX_FAR => weight *= (from_far(arcs[k]) / far_hold).clamp(0.0, 1.0),
            _ => {}
        }
        sample.at[0] += by[0] * weight;
        sample.at[1] += by[1] * weight;
    }
    line
}

/// Simplify vector line: the parts of lines within `radius` of `at` drawn
/// toward a smooth curve, more passes the higher `level`; with `short`,
/// lines it touches that are shorter than the brush go.
pub fn simplify(lines: &mut Vec<Line>, at: [f32; 2], radius: f32, level: u32, short: bool) -> bool {
    let mut changed = false;
    let mut index = 0;
    while index < lines.len() {
        let line = &mut lines[index];
        let reach = radius + line.tip.size * 0.25;
        let inside: Vec<usize> = (0..line.samples.len())
            .filter(|k| distance(line.samples[*k].at, at) <= reach)
            .collect();
        if inside.is_empty() {
            index += 1;
            continue;
        }
        changed = true;
        let total = vector::arcs(&line.samples).last().copied().unwrap_or(0.0);
        if short && total < radius * 2.0 {
            lines.remove(index);
            continue;
        }
        let last = line.samples.len() - 1;
        for _ in 0..level.clamp(1, 5) * 2 {
            let before: Vec<[f32; 2]> = line.samples.iter().map(|sample| sample.at).collect();
            for &k in inside.iter().filter(|k| **k > 0 && **k < last) {
                let weight = (1.0 - distance(before[k], at) / reach).clamp(0.0, 1.0);
                let (a, here, b) = (before[k - 1], before[k], before[k + 1]);
                line.samples[k].at = [0, 1].map(|axis| {
                    let mean = (a[axis] + here[axis] * 2.0 + b[axis]) / 4.0;
                    here[axis] + (mean - here[axis]) * weight
                });
            }
        }
        line.marks.clear();
        index += 1;
    }
    changed
}

/// Connect vector lines: the two nearest ends of different lines within
/// `radius` of `at` join into one line, the first one's brush.
pub fn connect(lines: &mut Vec<Line>, at: [f32; 2], radius: f32) -> bool {
    connected(lines, at, radius).is_some()
}

/// [`connect`], with which two lines it joined: the first holds both, the
/// second is gone.
pub(crate) fn connected(
    lines: &mut Vec<Line>,
    at: [f32; 2],
    radius: f32,
) -> Option<(usize, usize)> {
    let ends: Vec<(usize, bool, [f32; 2])> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.samples.is_empty())
        .flat_map(|(index, line)| {
            [
                (index, true, line.samples[0].at),
                (index, false, line.samples[line.samples.len() - 1].at),
            ]
        })
        .filter(|(index, _, end)| distance(*end, at) <= radius + lines[*index].tip.size * 0.25)
        .collect();
    // Two ends (line, whether it is the start) and the gap between them.
    type Pair = ((usize, bool), (usize, bool), f32);
    let mut best: Option<Pair> = None;
    for (i, a) in ends.iter().enumerate() {
        for b in &ends[i + 1..] {
            if a.0 == b.0 {
                continue;
            }
            let gap = distance(a.2, b.2);
            if best.is_none_or(|(_, _, closest)| gap < closest) {
                best = Some(((a.0, a.1), (b.0, b.1), gap));
            }
        }
    }
    let ((first, first_start), (second, second_start), _) = best?;
    let mut joined = lines[first].clone();
    let mut tail = lines[second].clone();
    joined.fix_marks();
    tail.fix_marks();
    if first_start {
        joined.samples.reverse();
        joined.marks.reverse();
    }
    if !second_start {
        tail.samples.reverse();
        tail.marks.reverse();
    }
    joined.samples.extend(tail.samples);
    joined.marks.extend(tail.marks);
    joined.finish.flick = None;
    lines[first] = joined;
    lines.remove(second);
    Some((first, second))
}

/// How Adjust line width changes a width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widen {
    /// Wider by the amount.
    Thicken,
    /// Narrower by the amount.
    Narrow,
    /// A little wider, in proportion.
    ScaleUp,
    /// A little narrower, in proportion.
    ScaleDown,
    /// The amount exactly.
    Fix,
}

impl Widen {
    /// What people read, in order.
    pub const NAMES: [&str; 5] = [
        "Thicken",
        "Narrow",
        "Scale up width",
        "Scale down width",
        "Fix width",
    ];

    /// The mode an Adjust line width sub tool's kind names.
    #[must_use]
    pub const fn of(kind: u8) -> Self {
        match kind {
            0 => Self::Thicken,
            1 => Self::Narrow,
            2 => Self::ScaleUp,
            3 => Self::ScaleDown,
            _ => Self::Fix,
        }
    }
}

/// Adjust line width: the lines within `radius` of `at` made wider or
/// narrower by `amount` pixels (a share of a pass, so a drag builds up), or
/// fixed at it; with `whole`, every point of each touched line, once
/// (`done` keeps the lines already done).
pub fn adjust_width(
    lines: &mut [Line],
    at: [f32; 2],
    radius: f32,
    mode: Widen,
    amount: f32,
    whole: Option<&mut Vec<usize>>,
) -> bool {
    let mut changed = false;
    let mut done = whole;
    for (index, line) in lines.iter_mut().enumerate() {
        let reach = radius + line.tip.size * 0.25;
        let weights: Vec<f32> = line
            .samples
            .iter()
            .map(|sample| (1.0 - distance(sample.at, at) / reach).max(0.0))
            .collect();
        if weights.iter().all(|weight| *weight <= 0.0) {
            continue;
        }
        let weights = match done.as_deref_mut() {
            Some(done) if done.contains(&index) => continue,
            Some(done) => {
                done.push(index);
                vec![1.0; weights.len()]
            }
            None => weights.into_iter().map(smooth).collect(),
        };
        changed = true;
        for (sample, weight) in line.samples.iter_mut().zip(weights) {
            if weight <= 0.0 {
                continue;
            }
            // The pixels wide this point is at its own pressure.
            let base = (line
                .tip
                .dab_at(sample.pressure, sample.speed, sample.tilt, 1.0)
                .0
                * 2.0)
                .max(0.1);
            let now = sample.width * base;
            let step = if mode == Widen::Fix || done.is_some() {
                1.0
            } else {
                0.25
            };
            let wanted = match mode {
                Widen::Thicken => now + amount * weight * step,
                Widen::Narrow => now - amount * weight * step,
                Widen::ScaleUp => now * (1.0 + 0.2 * weight * step),
                Widen::ScaleDown => now * (1.0 - 0.2 * weight * step),
                Widen::Fix => now + (amount - now) * weight,
            };
            sample.width = (wanted / base).clamp(0.0, 20.0);
        }
    }
    changed
}

/// Redraw vector line: the line nearest where `path` begins takes the
/// path's shape from there to where it ends, keeping its pressure and
/// width along the way. With `free_end` the line ends where the path
/// does (Fix end off): what lay past the path's end goes, so a line is
/// lengthened or shortened by tracing past or short of its end.
pub fn redraw(lines: &mut [Line], path: &[[f32; 2]], reach: f32, free_end: bool) -> bool {
    let (Some(&start), Some(&end)) = (path.first(), path.last()) else {
        return false;
    };
    if path.len() < 2 {
        return false;
    }
    let Some((index, from)) = line_at(lines, start, reach) else {
        return false;
    };
    let line = &mut lines[index];
    let arcs = vector::arcs(&line.samples);
    let total = arcs.last().copied().unwrap_or(0.0);
    let to = vector::touch(&line.samples, &arcs, end, reach).unwrap_or_else(|| {
        // Past the line: to the end it heads for.
        let first = line.samples[0].at;
        let last = line.samples[line.samples.len() - 1].at;
        if distance(end, last) < distance(end, first) {
            total
        } else {
            0.0
        }
    });
    let forward = from <= to;
    // A free end: the line runs from its far side of the start along the
    // path and stops where the path stops.
    let to = match (free_end, forward) {
        (true, true) => total,
        (true, false) => 0.0,
        _ => to,
    };
    let (from, to, path): (f32, f32, Vec<[f32; 2]>) = if forward {
        (from, to, path.to_vec())
    } else {
        (to, from, path.iter().rev().copied().collect())
    };
    let path_arcs: Vec<f32> = {
        let mut total = 0.0;
        let mut out = vec![0.0];
        for pair in path.windows(2) {
            total += distance(pair[0], pair[1]);
            out.push(total);
        }
        out
    };
    let length = path_arcs.last().copied().unwrap_or(0.0).max(1e-3);
    let middle = path.iter().zip(&path_arcs).map(|(point, arc)| Sample {
        at: *point,
        ..vector::at_arc(&line.samples, &arcs, from + (to - from) * arc / length)
    });
    let mut samples: Vec<Sample> = line
        .samples
        .iter()
        .zip(&arcs)
        .filter(|(_, arc)| **arc < from)
        .map(|(sample, _)| *sample)
        .collect();
    samples.extend(middle);
    samples.extend(
        line.samples
            .iter()
            .zip(&arcs)
            .filter(|(_, arc)| **arc > to)
            .map(|(sample, _)| *sample),
    );
    line.samples = samples;
    line.marks.clear();
    true
}

/// Redraw vector line width: points of lines within `reach` of `path` take
/// the pen's pressure there (as their width, for brushes pressure does not
/// size).
pub fn redraw_width(lines: &mut [Line], path: &[([f32; 2], f32)], reach: f32) -> bool {
    let mut changed = false;
    for line in lines.iter_mut() {
        let by_pressure = line.tip.size_by.pressure;
        for sample in &mut line.samples {
            let Some(&(_, pressure)) = path
                .iter()
                .filter(|(point, _)| distance(*point, sample.at) <= reach)
                .min_by(|a, b| distance(a.0, sample.at).total_cmp(&distance(b.0, sample.at)))
            else {
                continue;
            };
            if by_pressure {
                sample.pressure = pressure;
            } else {
                sample.width = pressure;
            }
            changed = true;
        }
    }
    changed
}

/// Remove dust: every speck of `pixels` (RGBA8, `width` by `height`) no
/// wider or taller than `size` that lies inside `rect` (`[x0, y0, x1, y1]`)
/// is cleared. Returns how many went.
pub fn remove_dust<S: Depth>(
    pixels: &mut [S],
    width: u32,
    height: u32,
    rect: [u32; 4],
    size: u32,
) -> usize {
    let (specks, count) = specks(pixels, width, height, rect, size, true);
    for speck in specks {
        pixels[speck.of(width, 4)].fill(S::ZERO);
    }
    count
}

/// Fill leftover: every hole of `pixels` (a clear patch no wider or
/// taller than `size` inside `rect`, ink all round it) is filled with
/// `rgba`, so specks of paper left inside inked or painted areas go.
/// Returns how many were filled.
pub fn fill_leftover<S: Depth>(
    pixels: &mut [S],
    width: u32,
    height: u32,
    rect: [u32; 4],
    size: u32,
    rgba: [u8; 4],
) -> usize {
    let (holes, count) = specks(pixels, width, height, rect, size, false);
    for hole in holes {
        for pixel in pixels[hole.of(width, 4)].as_chunks_mut::<4>().0 {
            *pixel = rgba.map(S::of_byte);
        }
    }
    count
}

/// The specks Remove dust would clear (or, not `ink`, the holes Fill
/// leftover would fill), as a mask of 255 for each of their pixels and 0
/// elsewhere, and how many there are. Pass a whole RGBA8 raster or Gray8
/// layer mask. The mask's value is its coverage.
#[must_use]
pub fn dust_mask<S: Depth>(
    pixels: &[S],
    width: u32,
    height: u32,
    rect: [u32; 4],
    size: u32,
    ink: bool,
) -> (Vec<u8>, usize) {
    let (specks, count) = specks(pixels, width, height, rect, size, ink);
    let mut mask = vec![0; width as usize * height as usize];
    for speck in specks {
        mask[speck.of(width, 1)].fill(255);
    }
    (mask, count)
}

/// The specks (with `ink`: inked pixels joined at sides or corners; else
/// clear pixels joined at their sides, not touching the picture's edge)
/// no wider or taller than `size` inside `rect`: the stretches of rows
/// they are made of, from the top left on, and how many specks there are.
///
/// Rows are gone through once, a stretch at a time, so a huge layer takes
/// no more memory than the specks on it.
#[must_use]
pub fn specks<S: Depth>(
    pixels: &[S],
    width: u32,
    height: u32,
    rect: [u32; 4],
    size: u32,
    ink: bool,
) -> (Vec<Run>, usize) {
    let [x0, y0, x1, y1] = rect;
    let (x1, y1) = (x1.min(width), y1.min(height));
    if x0 >= x1 || y0 >= y1 {
        return (Vec::new(), 0);
    }
    // One pixel more all round: what goes on past `rect` shows there.
    let (left, top) = (x0.saturating_sub(1), y0.saturating_sub(1));
    let (right, bottom) = ((x1 + 1).min(width), (y1 + 1).min(height));
    let no_speck = |[l, t, r, b]: [u32; 4]| {
        let edge = l == 0 || t == 0 || r == width || b == height;
        r - l > size || b - t > size || l < x0 || t < y0 || r > x1 || b > y1 || (edge && !ink)
    };
    // Alpha is the last channel in RGBA8 and the only one in Gray8.
    let channels = if pixels.len() == width as usize * height as usize {
        1
    } else {
        4
    };
    let corners = u32::from(ink);
    let mut groups = Groups::default();
    let mut runs: Vec<(Run, usize)> = Vec::new();
    let (mut above, mut row) = (Vec::<(Run, usize)>::new(), Vec::new());
    for y in top..bottom {
        let line = Run {
            y,
            x0: left,
            x1: right,
        };
        let line = &pixels[line.of(width, channels)];
        let on = |x: &u32| (line[((x - left) as usize + 1) * channels - 1] > S::ZERO) == ink;
        let (mut x, mut first) = (left, 0);
        while let Some(x0) = (x..right).find(on) {
            x = (x0..right).find(|x| !on(x)).unwrap_or(right);
            let run = Run { y, x0, x1: x };
            // The stretches of the row above that it touches.
            first += (above[first..].iter())
                .take_while(|(over, _)| over.x1 + corners <= x0)
                .count();
            let mut group = groups.add([x0, y, x, y + 1]);
            for (_, other) in (above[first..].iter()).take_while(|(over, _)| over.x0 < x + corners)
            {
                group = groups.join(group, *other);
            }
            row.push((run, group));
            if !no_speck(groups.bounds[group]) {
                runs.push((run, group));
            }
        }
        std::mem::swap(&mut above, &mut row);
        row.clear();
    }
    let count = (0..groups.bounds.len())
        .filter(|&group| groups.heads[group] == group && !no_speck(groups.bounds[group]))
        .count();
    let mut found = Vec::new();
    for (run, group) in runs {
        let head = groups.head(group);
        if !no_speck(groups.bounds[head]) {
            found.push(run);
        }
    }
    (found, count)
}

/// Pixels found to be joined, group by group.
#[derive(Default)]
struct Groups {
    /// The group each was joined to, or itself.
    heads: Vec<usize>,
    /// The box each takes up, `[x0, y0, x1, y1]`; right for heads.
    bounds: Vec<[u32; 4]>,
}

impl Groups {
    fn add(&mut self, bounds: [u32; 4]) -> usize {
        self.heads.push(self.heads.len());
        self.bounds.push(bounds);
        self.heads.len() - 1
    }

    fn head(&mut self, mut group: usize) -> usize {
        while self.heads[group] != group {
            self.heads[group] = self.heads[self.heads[group]];
            group = self.heads[group];
        }
        group
    }

    /// Joins two groups; which of them goes on as both.
    fn join(&mut self, a: usize, b: usize) -> usize {
        let (a, b) = (self.head(a), self.head(b));
        let (head, joined) = (a.min(b), a.max(b));
        self.heads[joined] = head;
        let ([l, t, r, b], [l2, t2, r2, b2]) = (self.bounds[head], self.bounds[joined]);
        self.bounds[head] = [l.min(l2), t.min(t2), r.max(r2), b.max(b2)];
        head
    }
}

/// The specks one by one, as they were found before: what [`specks`] is
/// tested against.
#[cfg(test)]
fn dust<S: Depth>(
    pixels: &[S],
    width: u32,
    height: u32,
    rect: [u32; 4],
    size: u32,
    ink: bool,
) -> (Vec<bool>, usize) {
    let (w, h) = (width as usize, height as usize);
    let [x0, y0, x1, y1] = rect.map(|value| value as usize);
    let (x1, y1) = (x1.min(w), y1.min(h));
    // Alpha is the last channel in RGBA8 and the only one in Gray8.
    let stride = if pixels.len() == w * h { 1 } else { 4 };
    let wanted: Vec<bool> = (0..w * h)
        .map(|index| (pixels[(index + 1) * stride - 1] > S::ZERO) == ink)
        .collect();
    let mut found = vec![false; w * h];
    let mut seen = vec![false; w * h];
    let mut count = 0;
    let reach: &[(i64, i64)] = if ink {
        &[
            (-1, -1),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ]
    } else {
        &[(0, -1), (-1, 0), (1, 0), (0, 1)]
    };
    for start in 0..w * h {
        if seen[start] || !wanted[start] {
            continue;
        }
        let mut speck = vec![start];
        seen[start] = true;
        let mut at = 0;
        let mut edge = false;
        while at < speck.len() {
            let index = speck[at];
            at += 1;
            let (x, y) = (index % w, index / w);
            edge |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            for (dx, dy) in reach {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let next = ny as usize * w + nx as usize;
                if !seen[next] && wanted[next] {
                    seen[next] = true;
                    speck.push(next);
                }
            }
        }
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (usize::MAX, usize::MAX, 0, 0);
        for index in &speck {
            let (x, y) = (index % w, index / w);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        let small = max_x - min_x < size as usize && max_y - min_y < size as usize;
        let inside = min_x >= x0 && min_y >= y0 && max_x < x1 && max_y < y1;
        if small && inside && (ink || !edge) {
            for index in speck {
                found[index] = true;
            }
            count += 1;
        }
    }
    (found, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::{Finish, SAME, Tip};

    fn line(points: &[[f32; 2]]) -> Line {
        let mut samples = Vec::new();
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let steps = distance(a, b).ceil().max(1.0) as usize;
            for step in 0..steps {
                let t = step as f32 / steps as f32;
                samples.push(Sample {
                    at: [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t],
                    pressure: 1.0,
                    speed: 0.0,
                    tilt: 0.0,
                    lean: [0.0, 0.0],
                    width: 1.0,
                    alpha: 1.0,
                });
            }
        }
        let last = *points.last().unwrap();
        samples.push(Sample {
            at: last,
            pressure: 1.0,
            speed: 0.0,
            tilt: 0.0,
            lean: [0.0, 0.0],
            width: 1.0,
            alpha: 1.0,
        });
        Line {
            samples,
            tip: Tip {
                size: 4.0,
                ..Tip::default()
            },
            colors: [[0.0; 3], [1.0; 3]],
            finish: Finish::default(),
            copies: vec![SAME],
            marks: Vec::new(),
            engine: None,
        }
    }

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        distance(a, b) < 0.6
    }

    #[test]
    fn control_points_move_add_delete_corner_and_split() {
        // An L: its corner is a control point.
        let mut l = line(&[[0.0, 0.0], [40.0, 0.0], [40.0, 40.0]]);
        let controls = l.controls();
        assert_eq!(controls.len(), 3);
        let corner = controls[1];
        assert!(near(l.samples[corner].at, [40.0, 0.0]));
        assert_eq!(
            control_at(&[l.clone()], [41.0, 1.0], 4.0),
            Some((0, corner))
        );
        // Moving it bends both arms; the ends stay.
        move_control(&mut l, corner, [10.0, -10.0]);
        assert!(near(l.samples[corner].at, [50.0, -10.0]));
        assert!(
            near(l.samples[0].at, [0.0, 0.0]) && near(l.samples.last().unwrap().at, [40.0, 40.0])
        );
        // A control added halfway along the first arm.
        let mut l = line(&[[0.0, 0.0], [40.0, 0.0], [40.0, 40.0]]);
        let added = add_control(&mut l, 20.0);
        assert_eq!(l.controls().len(), 4);
        assert!(near(l.samples[added].at, [20.0, 0.0]));
        // Deleting the corner rounds it off.
        let corner = l.controls()[2];
        assert!(delete_control(&mut l, corner));
        assert_eq!(l.controls().len(), 3);
        assert!(
            l.samples
                .iter()
                .all(|sample| distance(sample.at, [40.0, 0.0]) > 3.0)
        );
        // Width at a control: widest there.
        let mut l = line(&[[0.0, 0.0], [40.0, 0.0], [40.0, 40.0]]);
        let corner = l.controls()[1];
        shape_control(&mut l, corner, 2.0, false);
        assert!(
            (l.samples[corner].width - 2.0).abs() < 1e-3 && (l.samples[0].width - 1.0).abs() < 1e-3
        );
        // Split at the corner: two lines.
        let mut lines = vec![line(&[[0.0, 0.0], [40.0, 0.0], [40.0, 40.0]])];
        assert!(split(&mut lines, 0, 40.0));
        assert_eq!(lines.len(), 2);
        assert!(near(lines[0].samples.last().unwrap().at, [40.0, 0.0]));
        // A smooth point made a corner and back.
        let mut l = line(&[[0.0, 0.0], [20.0, 10.0], [40.0, 0.0]]);
        let middle = l.controls()[1];
        switch_corner(&mut l, middle);
        assert!(l.is_corner(l.controls()[1]));
    }

    #[test]
    fn pinch_simplify_connect_and_widen() {
        // Pinch the middle of a level line up; its ends stay.
        let base = line(&[[0.0, 0.0], [100.0, 0.0]]);
        let pulled = pinch(&base, 50.0, [0.0, -20.0], 30.0, 2, FIX_BOTH);
        let middle = pulled
            .samples
            .iter()
            .map(|sample| sample.at[1])
            .fold(0.0, f32::min);
        assert!((middle + 20.0).abs() < 0.5, "{middle}");
        assert_eq!(pulled.samples[0].at, [0.0, 0.0]);
        assert!(
            pulled
                .samples
                .iter()
                .filter(|sample| sample.at[0] < 15.0)
                .all(|sample| sample.at[1] == 0.0)
        );
        // Simplify smooths a zigzag where the brush is.
        let mut lines = vec![line(&[
            [0.0, 0.0],
            [10.0, 6.0],
            [20.0, 0.0],
            [30.0, 6.0],
            [40.0, 0.0],
        ])];
        let rough = lines[0]
            .samples
            .iter()
            .map(|sample| sample.at[1])
            .fold(0.0, f32::max);
        assert!(simplify(&mut lines, [20.0, 3.0], 30.0, 3, false));
        let smoothed = lines[0]
            .samples
            .iter()
            .map(|sample| sample.at[1])
            .fold(0.0, f32::max);
        assert!(smoothed < rough, "{smoothed} against {rough}");
        // Delete short lines.
        let mut lines = vec![
            line(&[[0.0, 0.0], [3.0, 0.0]]),
            line(&[[50.0, 0.0], [90.0, 0.0]]),
        ];
        assert!(simplify(&mut lines, [1.0, 0.0], 5.0, 1, true));
        assert_eq!(lines.len(), 1);
        // Connect two lines whose ends meet.
        let mut lines = vec![
            line(&[[0.0, 0.0], [20.0, 0.0]]),
            line(&[[22.0, 0.0], [40.0, 0.0]]),
        ];
        assert!(connect(&mut lines, [21.0, 0.0], 4.0));
        assert_eq!(lines.len(), 1);
        assert!(
            near(lines[0].samples[0].at, [0.0, 0.0])
                && near(lines[0].samples.last().unwrap().at, [40.0, 0.0])
        );
        // Fix width makes the touched part the amount wide.
        let mut lines = vec![line(&[[0.0, 0.0], [40.0, 0.0]])];
        assert!(adjust_width(
            &mut lines,
            [20.0, 0.0],
            3.0,
            Widen::Fix,
            8.0,
            None
        ));
        let base = lines[0].tip.dab_at(1.0, 0.0, 0.0, 1.0).0 * 2.0;
        assert!((lines[0].samples[20].width * base - 8.0).abs() < 1e-3);
        assert!(
            (lines[0].samples[0].width - 1.0).abs() < 1e-6,
            "outside the brush"
        );
        // Process whole line: every point, once.
        let mut lines = vec![line(&[[0.0, 0.0], [40.0, 0.0]])];
        let mut done = Vec::new();
        adjust_width(
            &mut lines,
            [20.0, 0.0],
            3.0,
            Widen::Thicken,
            4.0,
            Some(&mut done),
        );
        adjust_width(
            &mut lines,
            [22.0, 0.0],
            3.0,
            Widen::Thicken,
            4.0,
            Some(&mut done),
        );
        let wide = lines[0].samples[0].width * base;
        assert!((wide - (base + 4.0)).abs() < 1e-3, "{wide}");
    }

    #[test]
    fn redraw_reshapes_and_rewidths_lines_and_dust_goes() {
        // Trace a bump over the middle of a level line.
        let mut lines = vec![line(&[[0.0, 0.0], [100.0, 0.0]])];
        let bump: Vec<[f32; 2]> = (0..=40)
            .map(|step| {
                let x = 30.0 + step as f32;
                [
                    x,
                    -((x - 50.0) / 20.0 * std::f32::consts::FRAC_PI_2)
                        .cos()
                        .max(0.0)
                        * 10.0,
                ]
            })
            .collect();
        assert!(redraw(&mut lines, &bump, 4.0, false));
        let top = lines[0]
            .samples
            .iter()
            .map(|sample| sample.at[1])
            .fold(0.0, f32::min);
        assert!(top < -9.0);
        assert!(
            near(lines[0].samples[0].at, [0.0, 0.0])
                && near(lines[0].samples.last().unwrap().at, [100.0, 0.0])
        );
        // Redraw width: the pressure along the trace.
        let mut lines = vec![line(&[[0.0, 0.0], [40.0, 0.0]])];
        let trace: Vec<([f32; 2], f32)> = (0..=40).map(|x| ([x as f32, 0.5], 0.3)).collect();
        assert!(redraw_width(&mut lines, &trace, 2.0));
        assert!(
            lines[0]
                .samples
                .iter()
                .all(|sample| (sample.pressure - 0.3).abs() < 1e-6)
        );
        // Remove dust: a dot goes, a line stays.
        let (w, h) = (40_u32, 20_u32);
        let mut pixels = vec![0_u8; (w * h * 4) as usize];
        let mut ink = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize] = 255;
        ink(5, 5);
        ink(6, 5);
        for x in 10..35 {
            ink(x, 12);
        }
        assert_eq!(remove_dust(&mut pixels, w, h, [0, 0, w, h], 4), 1);
        assert_eq!(pixels[((5 * w + 5) * 4 + 3) as usize], 0);
        assert_eq!(pixels[((12 * w + 20) * 4 + 3) as usize], 255);
    }

    #[test]
    fn pinch_holds_the_far_end_or_neither() {
        let base = line(&[[0.0, 0.0], [100.0, 0.0]]);
        // Pulled near its start: the start goes along, the end stays.
        let far = pinch(&base, 10.0, [0.0, -10.0], 60.0, 2, FIX_FAR);
        assert!(far.samples[0].at[1] < -5.0, "{:?}", far.samples[0].at);
        assert_eq!(far.samples.last().unwrap().at, [100.0, 0.0]);
        let both = pinch(&base, 10.0, [0.0, -10.0], 60.0, 2, FIX_BOTH);
        assert_eq!(both.samples[0].at, [0.0, 0.0]);
        let free = pinch(&base, 10.0, [0.0, -10.0], 60.0, 2, FIX_NONE);
        assert!(free.samples[0].at[1] < -5.0);
    }

    #[test]
    fn a_free_redraw_ends_the_line_where_the_trace_ends() {
        // Traced from the middle on past the end and down: the line now
        // ends where the trace does.
        let mut lines = vec![line(&[[0.0, 0.0], [100.0, 0.0]])];
        let trace: Vec<[f32; 2]> = (0..=60)
            .map(|step| [50.0 + step as f32, step as f32 * 0.5])
            .collect();
        assert!(redraw(&mut lines, &trace, 4.0, true));
        let end = lines[0].samples.last().unwrap().at;
        assert!(near(end, [110.0, 30.0]), "{end:?}");
        assert!(near(lines[0].samples[0].at, [0.0, 0.0]));
        // Traced back toward the start and short of it: the start moves.
        let mut lines = vec![line(&[[0.0, 0.0], [100.0, 0.0]])];
        let back: Vec<[f32; 2]> = (0..=30).map(|step| [60.0 - step as f32, 0.0]).collect();
        assert!(redraw(&mut lines, &back, 4.0, true));
        assert!(
            near(lines[0].samples[0].at, [30.0, 0.0]),
            "{:?}",
            lines[0].samples[0].at
        );
        assert!(near(lines[0].samples.last().unwrap().at, [100.0, 0.0]));
    }

    #[test]
    fn leftover_holes_fill_and_garbage_is_found_as_remove_dust_finds_it() {
        let (w, h) = (40_u32, 30_u32);
        let mut pixels = vec![0_u8; (w * h * 4) as usize];
        // An inked block with a two pixel hole, a dot, and paper round.
        for y in 5..20 {
            for x in 5..25 {
                pixels[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize]
                    .copy_from_slice(&[0, 0, 0, 255]);
            }
        }
        let clear = |pixels: &mut Vec<u8>, x: u32, y: u32| {
            pixels[((y * w + x) * 4 + 3) as usize] = 0;
        };
        clear(&mut pixels, 10, 10);
        clear(&mut pixels, 11, 10);
        pixels[((25 * w + 32) * 4 + 3) as usize] = 255;
        // Select garbage finds the dot; the holes, asked for.
        let (mask, found) = dust_mask(&pixels, w, h, [0, 0, w, h], 4, true);
        assert_eq!(found, 1);
        assert_eq!(mask[(25 * w + 32) as usize], 255);
        assert_eq!(mask[(12 * w + 12) as usize], 0);
        let (holes, count) = dust_mask(&pixels, w, h, [0, 0, w, h], 4, false);
        assert_eq!(count, 1, "the paper round the block touches the edge");
        assert_eq!(holes[(10 * w + 10) as usize], 255);
        let gray: Vec<u8> = pixels.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        assert_eq!(dust_mask(&gray, w, h, [0, 0, w, h], 4, true), (mask, found));
        assert_eq!(
            dust_mask(&gray, w, h, [0, 0, w, h], 4, false),
            (holes, count)
        );
        // Fill leftover fills the hole only.
        let mut filled = pixels.clone();
        assert_eq!(
            fill_leftover(&mut filled, w, h, [0, 0, w, h], 4, [9, 8, 7, 255]),
            1
        );
        assert_eq!(
            &filled[((10 * w + 11) * 4) as usize..((10 * w + 11) * 4 + 4) as usize],
            &[9, 8, 7, 255]
        );
        assert_eq!(filled[((2 * w + 2) * 4 + 3) as usize], 0);
    }

    #[test]
    fn specks_are_found_as_one_by_one() {
        let (w, h) = (37_u32, 29_u32);
        let mut seed = 7_u64;
        let mut some = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 40) as u32
        };
        for turn in 0..400 {
            // From a few dots to a few holes, and boxes of every kind.
            let share = 5 + turn % 90;
            let gray: Vec<u8> = (0..w * h)
                .map(|_| if some() % 100 < share { 200 } else { 0 })
                .collect();
            let whole = turn % 3 == 0;
            let (a, b) = (
                [some() % w, some() % h],
                [some() % (w + 3), some() % (h + 3)],
            );
            let rect = if whole {
                [0, 0, w, h]
            } else {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[0].max(b[0]),
                    a[1].max(b[1]),
                ]
            };
            let size = 1 + some() % 9;
            for ink in [true, false] {
                let (found, count) = dust(&gray, w, h, rect, size, ink);
                let (runs, specks) = specks(&gray, w, h, rect, size, ink);
                assert_eq!(specks, count, "{turn} {rect:?} {size} {ink}");
                assert!(runs.is_sorted_by_key(|run| (run.y, run.x0)));
                let mut shown = vec![false; found.len()];
                for run in runs {
                    shown[run.of(w, 1)].fill(true);
                }
                assert_eq!(shown, found, "{turn} {rect:?} {size} {ink}");
            }
        }
    }
}
