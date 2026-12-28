//! Match by distance along each stroke, with optional feature pairs.
//! Keep the knots from both paths so a sharp turn, pressure peak or
//! corrected width on a less densely sampled stroke is not lost.
use super::matching::{Direction, Lookup, Path};
use super::{Anchor, MAX_ANCHORS, MAX_OFFSET, Pair};
use crate::brush::Sample;
use crate::vector::{CONTROL, CORNER, EngineLine, Line, PenPart};
use std::sync::Arc;
use sue_brush::input::Device;
use sue_model::brush::param;

const MIN_GAP: f32 = 0.0001;

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}

impl Pair {
    /// Corresponding oriented arc fraction on the last stroke, and the
    /// displacement at halfway. At motion fraction t, multiply by 4t(1-t).
    #[must_use]
    pub fn mapped(&self, u: f32) -> (f32, [f32; 2]) {
        self.map_arc(u, false)
    }

    fn map_arc(&self, u: f32, inverse: bool) -> (f32, [f32; 2]) {
        if self.anchors.is_empty() {
            return (u, [0.; 2]);
        }
        let mut left = Anchor::default();
        let mut right = Anchor {
            from: 1.,
            to: 1.,
            offset: [0.; 2],
        };
        for &anchor in &self.anchors {
            let a = if inverse {
                Anchor {
                    from: anchor.to,
                    to: anchor.from,
                    ..anchor
                }
            } else {
                anchor
            };
            if a.from == u {
                return (a.to, a.offset);
            }
            if a.from < u && a.from >= left.from {
                left = a
            }
            if a.from > u && a.from <= right.from {
                right = a
            }
        }
        let t = ((u - left.from) / (right.from - left.from)).clamp(0., 1.);
        (
            mix(left.to, right.to, t),
            lerp(left.offset, right.offset, t * t * (3. - 2. * t)),
        )
    }
}

pub(super) fn validate(pair: &Pair, a: &Path, b: &Path) -> Result<(), String> {
    if pair.anchors.len() > MAX_ANCHORS || (a.dot && pair.anchors.len() > 1) {
        return Err(tr!("between-vector-anchors"));
    }
    let mut ordered = pair.anchors.clone();
    ordered.sort_by(|x, y| x.from.total_cmp(&y.from));
    let mut prev = (-1., -1.);
    for p in ordered {
        let allowed = |u: f32| u == 0. || u == 1. || (MIN_GAP..=1. - MIN_GAP).contains(&u);
        if !allowed(p.from)
            || !allowed(p.to)
            || (p.from == 0.) != (p.to == 0.)
            || (p.from == 1.) != (p.to == 1.)
            || p.from - prev.0 < MIN_GAP
            || p.to - prev.1 < MIN_GAP
            || !p.offset.iter().all(|v| v.abs() <= MAX_OFFSET)
        {
            return Err(tr!("between-vector-anchors"));
        }
        prev = (p.from, p.to);
    }
    if a.closed && b.closed && pair.mapped(0.).1 != pair.mapped(1.).1 {
        return Err(tr!("between-vector-closed"));
    }
    Ok(())
}

/// Explicit corner flags from Correct Line make useful initial features.
/// An asymmetric set of flags is not evidence of correspondence.
pub(super) fn corners(lookup: &Lookup, pair: &mut Pair, first: &Line, last: &Line) {
    let (a, b) = (&lookup.paths[0][pair.from], &lookup.paths[1][pair.to]);
    let direction = lookup.direction(pair);
    let marks = |path: &Path, line: &Line, oriented: bool| {
        let mut marked: Vec<_> = path
            .arcs
            .iter()
            .zip(&line.marks)
            .filter(|(_, mark)| **mark & CORNER != 0)
            .map(|(&u, _)| if oriented { direction.oriented(u) } else { u })
            .filter(|u| (MIN_GAP..=1. - MIN_GAP).contains(u))
            .collect();
        marked.sort_by(f32::total_cmp);
        marked.dedup_by(|a, b| (*a - *b).abs() < MIN_GAP);
        marked
    };
    let from = marks(a, first, false);
    let to = marks(b, last, true);
    if !a.dot && from.len() == to.len() && from.len() <= MAX_ANCHORS {
        pair.anchors = from
            .into_iter()
            .zip(to)
            .map(|(from, to)| Anchor {
                from,
                to,
                offset: [0.; 2],
            })
            .collect();
    }
}

fn knots(
    pair: &Pair,
    direction: Direction,
    first: &Line,
    last: &Line,
    a: &Path,
    b: &Path,
) -> Vec<(f32, u8)> {
    if a.dot {
        return if first.engine.is_some() {
            vec![(0., CONTROL), (1., CONTROL)]
        } else {
            vec![(0., CONTROL)]
        };
    }
    let mut all = Vec::with_capacity(a.arcs.len() + b.arcs.len() + pair.anchors.len());
    for (index, &u) in a.arcs.iter().enumerate() {
        all.push((u, first.marks.get(index).copied().unwrap_or(0)));
    }
    for (index, &v) in b.arcs.iter().enumerate() {
        let u = pair.map_arc(direction.oriented(v), true).0;
        all.push((u, last.marks.get(index).copied().unwrap_or(0)));
    }
    let mut anchors = pair.anchors.clone();
    anchors.sort_by(|p, q| p.from.total_cmp(&q.from));
    for p in &anchors {
        all.push((p.from, CONTROL));
    }
    // A two-sample line still needs a smooth bend when an anchor moves.
    let mut prev = Anchor::default();
    for p in anchors.into_iter().chain([Anchor {
        from: 1.,
        to: 1.,
        offset: [0.; 2],
    }]) {
        if prev.offset != p.offset && p.from > prev.from {
            let amount = (p.offset[0] - prev.offset[0]).hypot(p.offset[1] - prev.offset[1]);
            let steps = (amount.sqrt().ceil() as usize).clamp(4, 32);
            for i in 1..steps {
                all.push((mix(prev.from, p.from, i as f32 / steps as f32), 0));
            }
        }
        prev = p;
    }
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    all.dedup_by(|next, prev| {
        if (next.0 - prev.0).abs() <= f32::EPSILON {
            prev.1 |= next.1;
            if next.0 == 1. {
                prev.0 = 1.
            }
            true
        } else {
            false
        }
    });
    all
}

fn blend_sample(a: Sample, b: Sample, t: f32) -> Sample {
    Sample {
        at: lerp(a.at, b.at, t),
        pressure: mix(a.pressure, b.pressure, t),
        speed: mix(a.speed, b.speed, t),
        tilt: mix(a.tilt, b.tilt, t),
        lean: lerp(a.lean, b.lean, t),
        width: mix(a.width, b.width, t),
        alpha: mix(a.alpha, b.alpha, t),
    }
}

fn blend_pen(a: PenPart, b: PenPart, t: f32) -> PenPart {
    PenPart {
        time: mix(a.time, b.time, t),
        pressure: match (a.pressure, b.pressure) {
            (Some(x), Some(y)) => Some(mix(x, y, t)),
            (x, y) => x.or(y),
        },
        tilt: match (a.tilt, b.tilt) {
            (Some(x), Some(y)) => Some(lerp(x, y, t)),
            (x, y) => x.or(y),
        },
        twist: match (a.twist, b.twist) {
            (Some(x), Some(y)) => {
                Some((x + ((y - x + 180.).rem_euclid(360.) - 180.) * t).rem_euclid(360.))
            }
            (x, y) => x.or(y),
        },
    }
}

/// Reorient the pen's clock together with the geometry. Times must still
/// advance from landing to lift, including across a closed stroke's seam.
fn pen_at(engine: &EngineLine, path: &Path, u: f32, direction: Direction) -> PenPart {
    let sample = |arc| {
        let (i, j, t) = path.segment(arc);
        blend_pen(engine.pen[i], engine.pen[j], t)
    };
    let mut part = sample(direction.original(u));
    let origin = sample(direction.original(0.)).time;
    let duration = engine.pen[engine.pen.len() - 1].time - engine.pen[0].time;
    let elapsed = if direction.reverse {
        origin - part.time
    } else {
        part.time - origin
    };
    part.time = if u >= 1. {
        duration
    } else if elapsed < 0. {
        duration + elapsed
    } else {
        elapsed
    };
    part
}

/// Keep discrete brush choices, input response and the random seed from
/// the first drawing. Continuous ink settings move with the new line.
/// Changes to a recorded brush also need its matching stored identity.
fn engine(a: &EngineLine, b: &EngineLine, reverse: bool, t: f32, count: usize) -> EngineLine {
    let mut result = EngineLine {
        engine: a.engine,
        seed: a.seed,
        brush_hash: a.brush_hash,
        brush: a.brush.clone(),
        device: match (a.device, b.device) {
            (Device::Constant(x), Device::Constant(y)) => Device::Constant(mix(x, y, t)),
            _ => Device::Pen,
        },
        scale: mix(a.scale, b.scale, t),
        curve: a.curve,
        pen: Vec::with_capacity(count),
    };
    if let (Some(first), Some(last)) = (&a.brush, &b.brush) {
        let mut taper = first.preset.taper;
        let mut other = last.preset.taper;
        if reverse {
            std::mem::swap(&mut other.start, &mut other.end);
        }
        if taper.mode == other.mode {
            taper.start = mix(taper.start, other.start, t);
            taper.end = mix(taper.end, other.end, t);
        }
        if first.preset.taper != taper || a.brush_hash != b.brush_hash {
            let mut brush = (**first).clone();
            brush.preset.taper = taper;
            for key in [param::SIZE, param::OPACITY, param::HARDNESS, param::FLOW] {
                if let (Some(x), Some(y)) = (first.preset.value(key), last.preset.value(key)) {
                    brush.preset.set(key, mix(x, y, t));
                }
            }
            result.brush_hash = brush.hash();
            result.brush = Some(Arc::new(brush));
        }
    }
    result
}

fn line(lookup: &Lookup, pair: &Pair, first: &Line, last: &Line, t: f32) -> Line {
    if !pair.reverse && pair.anchors.is_empty() && first == last {
        return first.clone();
    }
    let direction = lookup.direction(pair);
    let (a, b) = (&lookup.paths[0][pair.from], &lookup.paths[1][pair.to]);
    let nodes = knots(pair, direction, first, last, a, b);
    let mut tip = first.tip;
    let mut other = last.tip;
    if pair.reverse {
        std::mem::swap(&mut other.taper_start, &mut other.taper_end);
    }
    if tip.taper_mode == other.taper_mode {
        tip.taper_start = mix(tip.taper_start, other.taper_start, t);
        tip.taper_end = mix(tip.taper_end, other.taper_end, t);
    }
    tip.size = mix(tip.size, other.size, t);
    tip.opacity = mix(tip.opacity, other.opacity, t);
    tip.hardness = mix(tip.hardness, other.hardness, t);
    tip.flow = mix(tip.flow, other.flow, t);
    let engines = first.engine.as_ref().zip(last.engine.as_ref());
    let mut out = Line {
        samples: Vec::with_capacity(nodes.len()),
        tip,
        colors: [0, 1].map(|i| lerp(first.colors[i], last.colors[i], t)),
        finish: first.finish,
        copies: first.copies.clone(),
        marks: Vec::with_capacity(nodes.len()),
        engine: engines.map(|(x, y)| engine(x, y, pair.reverse, t, nodes.len())),
    };
    let at = |line: &Line, path: &Path, u: f32| {
        let (i, j, f) = path.segment(u);
        blend_sample(line.samples[i], line.samples[j], f)
    };
    let bend = 4. * t * (1. - t);
    let forward = Direction {
        reverse: false,
        seam: 0.,
    };
    for (u, mark) in nodes {
        let (v, mut offset) = pair.mapped(u);
        if a.dot
            && let Some(pin) = pair.anchors.first()
        {
            offset = pin.offset;
        }
        let mut sample = blend_sample(at(first, a, u), at(last, b, direction.original(v)), t);
        sample.at[0] += bend * offset[0];
        sample.at[1] += bend * offset[1];
        out.samples.push(sample);
        out.marks.push(mark);
        if let (Some(engine), Some((x, y))) = (&mut out.engine, engines) {
            let mut part = blend_pen(pen_at(x, a, u, forward), pen_at(y, b, v, direction), t);
            if let Some(prev) = engine.pen.last() {
                part.time = part.time.max(prev.time);
            }
            engine.pen.push(part);
        }
    }
    if let Some(engine) = &out.engine {
        engine.show(&mut out.samples);
    }
    if out.marks.iter().any(|mark| mark & CONTROL != 0) {
        out.marks[0] |= CONTROL;
        let end = out.marks.len() - 1;
        out.marks[end] |= CONTROL;
    } else {
        out.marks.clear();
    }
    out
}

/// Mapping::project scales a brush's diameter. Pixel-measured starts and
/// ends need the same factor for a thumbnail, unlike percentage tapers.
pub(super) fn preview_tapers(lines: &mut [Line], scale: f32) {
    for line in lines {
        if line.tip.taper_mode != crate::brush::TaperMode::Percent {
            line.tip.taper_start *= scale;
            line.tip.taper_end *= scale;
        }
        if let Some(engine) = &mut line.engine
            && let Some(brush) = &mut engine.brush
            && brush.preset.taper.mode != sue_model::brush::TaperMode::Percent
            && (brush.preset.taper.start > 0. || brush.preset.taper.end > 0.)
        {
            let edit = Arc::make_mut(brush);
            edit.preset.taper.start *= scale;
            edit.preset.taper.end *= scale;
            engine.brush_hash = edit.hash();
        }
    }
}

pub(super) fn interpolate(
    lookup: &Lookup,
    pairs: &[Pair],
    first: &[Line],
    last: &[Line],
    t: f32,
) -> Result<Vec<Line>, String> {
    let lines: Vec<_> = pairs
        .iter()
        .map(|pair| line(lookup, pair, &first[pair.from], &last[pair.to], t))
        .collect();
    check_extent(&lines)?;
    Ok(lines)
}

/// Even a short list of points can describe huge amounts of brush travel.
pub(super) fn check_extent(lines: &[Line]) -> Result<(), String> {
    let mut length = 0.;
    let mut area = 0.;
    for line in lines {
        let travel: f32 = line
            .samples
            .windows(2)
            .map(|pair| {
                let (a, b) = (pair[0].at, pair[1].at);
                (a[0] - b[0]).hypot(a[1] - b[1])
            })
            .sum();
        let width = line.samples.iter().map(|s| s.width).fold(1., f32::max) * line.tip.size;
        length += travel;
        area += (travel + width) * width;
        if !length.is_finite() || length > 524_288. || width > 1024. || area > 134_217_728. {
            return Err(tr!("between-vector-budget"));
        }
    }
    Ok(())
}
