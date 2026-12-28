//! An unpaired line belongs to one drawing. Keep that key's stroke order
//! and replay the original line while it is on screen. A rigid translation
//! can carry the whole line with a nearby detail on the same drawing.
use super::{Arena, Line, Pair, Plan, matching::Path, strokes, vector};
use crate::brush::Sample;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Nearby {
    bounds: [f32; 4],
    /// Candidate stroke and fraction of its native arc, closest first.
    candidates: Vec<(usize, f32)>,
}

/// A temporary hierarchy of contiguous path sections. Its leaves borrow
/// the original samples and their fractions along the entire stroke.
struct Section<'a> {
    samples: &'a [Sample],
    arcs: &'a [f32],
    bounds: [f32; 4],
    children: Option<Box<[Self; 2]>>,
}

impl<'a> Section<'a> {
    fn new(samples: &'a [Sample], arcs: &'a [f32]) -> Self {
        let (bounds, children) = if samples.len() > 17 {
            // Both sections include the splitting vertex. Every native
            // segment occurs once, including the sides of a sharp cusp.
            let k = samples.len() / 2;
            let a = Self::new(&samples[..=k], &arcs[..=k]);
            let b = Self::new(&samples[k..], &arcs[k..]);
            let (p, q) = (a.bounds, b.bounds);
            let bounds = [
                p[0].min(q[0]),
                p[1].min(q[1]),
                p[2].max(q[2]),
                p[3].max(q[3]),
            ];
            (bounds, Some(Box::new([a, b])))
        } else {
            let [x, y] = samples[0].at;
            let mut bounds = [x, y, x, y];
            for sample in &samples[1..] {
                let [x, y] = sample.at;
                bounds[0] = bounds[0].min(x);
                bounds[1] = bounds[1].min(y);
                bounds[2] = bounds[2].max(x);
                bounds[3] = bounds[3].max(y);
            }
            (bounds, None)
        };
        Self {
            samples,
            arcs,
            bounds,
            children,
        }
    }

    fn distance_squared(&self, [x, y]: [f32; 2]) -> f32 {
        let [l, t, r, b] = self.bounds;
        (x - x.clamp(l, r)).powi(2) + (y - y.clamp(t, b)).powi(2)
    }

    fn nearest(&self, probe: [f32; 2], best: &mut (f32, f32)) {
        if let Some(children) = self.children.as_deref() {
            let mut order = children.each_ref().map(|c| (c.distance_squared(probe), c));
            if order[1].0 < order[0].0 {
                order.swap(0, 1);
            }
            for (lower, child) in order {
                if lower < best.0 * best.0 {
                    child.nearest(probe, best);
                }
            }
        } else if let Some(u) = vector::touch(self.samples, self.arcs, probe, best.0) {
            let [x, y] = vector::at_arc(self.samples, self.arcs, u).at;
            let d = (x - probe[0]).hypot(y - probe[1]);
            if d < best.0 {
                *best = (d, u);
            }
        }
    }
}

impl Nearby {
    /// Rank the actual paths once. A rematch only changes which candidates
    /// have a partner. Only the indices and native arc fractions survive.
    pub fn rank(lines: &[Line], paths: &[Path], bounds: [f32; 4]) -> Vec<Self> {
        let sections: Vec<_> = lines
            .iter()
            .zip(paths)
            .map(|(line, path)| Section::new(&line.samples, &path.arcs))
            .collect();
        sections
            .iter()
            .enumerate()
            .map(|(i, path)| {
                // Either tip may meet the contour. The middle also covers
                // loops and folds with both ends away from the main outline.
                let probes = [
                    path.samples[0].at,
                    vector::at_arc(path.samples, path.arcs, 0.5).at,
                    path.samples[path.samples.len() - 1].at,
                ];
                let mut ranked = Vec::with_capacity(lines.len() - 1);
                for (j, other) in sections.iter().enumerate() {
                    if i == j {
                        continue;
                    }
                    let mut best = (f32::INFINITY, 0.);
                    for probe in probes {
                        if other.distance_squared(probe) < best.0 * best.0 {
                            other.nearest(probe, &mut best);
                        }
                    }
                    ranked.push((best.0, j, best.1));
                }
                // Stable ties favor the first line in drawing order.
                ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
                Self {
                    bounds: vector::transform::ink_bounds(lines, &[i]).unwrap_or(bounds),
                    candidates: ranked.into_iter().map(|(_, j, u)| (j, u)).collect(),
                }
            })
            .collect()
    }
}

struct Motion {
    travel: [f32; 2],
    bend: [f32; 2],
}

impl Plan {
    /// Paired lines normally follow first-key order. When one-sided ink
    /// changes over, take the stacking order of the key now on screen.
    #[must_use]
    pub fn last_order(&self, t: f32) -> bool {
        t == 1. || (t > 0. && t >= self.switch_at && self.has_extras())
    }

    /// Some ink is only present on one of the two key drawings.
    #[must_use]
    pub fn has_extras(&self) -> bool {
        self.stroke_counts() != [self.pairs.len(); 2]
    }

    fn ordered(&self, last: bool) -> Vec<Option<&Pair>> {
        let mut order = vec![None; self.stroke_counts()[usize::from(last)]];
        for pair in &self.pairs {
            if let Some(slot) = order.get_mut(if last { pair.to } else { pair.from }) {
                *slot = Some(pair);
            }
        }
        order
    }

    /// Original stroke indices present on this key only, in drawing order.
    #[must_use]
    pub fn unpaired(&self, last: bool) -> Vec<usize> {
        self.ordered(last)
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.is_none().then_some(i))
            .collect()
    }

    fn motion(
        &self,
        arena: &Arena,
        order: &[Option<&Pair>],
        last: bool,
        nearby: &Nearby,
    ) -> Option<Motion> {
        let (pair, u) = nearby
            .candidates
            .iter()
            .find_map(|&(i, u)| order[i].map(|p| (p, u)))?;
        let (from, to, mut bend) = if last {
            let v = self.lookup.direction(pair).oriented(u);
            let (from, offset) = pair.map_arc(v, true);
            (from, v, offset)
        } else {
            let (to, offset) = pair.mapped(u);
            (u, to, offset)
        };
        if self.dot_pair(pair.from)
            && let Some(anchor) = pair.anchors.first()
        {
            bend = anchor.offset;
        }
        let a = self.lookup.point(arena, pair, false, from)?;
        let b = self.lookup.point(arena, pair, true, to)?;
        Some(Motion {
            travel: [b[0] - a[0], b[1] - a[1]],
            bend,
        })
    }

    // Include the translated line's opposite extreme in the guide bounds.
    // Plan::bounds already allows for the full range of anchor offsets.
    pub(super) fn follow_bounds(&self, arena: &Arena) -> Option<[f32; 4]> {
        let mut bounds = self.lookup.bounds;
        if self.follow && self.has_extras() {
            self.check_pairs().ok()?;
            for last in [false, true] {
                let order = self.ordered(last);
                if order.len() == self.pairs.len() {
                    continue;
                }
                let nearby = self.lookup.ranked_for_bounds(arena, usize::from(last))?;
                for (i, p) in order.iter().enumerate() {
                    if p.is_some() {
                        continue;
                    }
                    let motion = self.motion(arena, &order, last, &nearby[i])?;
                    let rect = nearby[i].bounds;
                    for axis in 0..2 {
                        let shift = if last {
                            -motion.travel[axis]
                        } else {
                            motion.travel[axis]
                        };
                        bounds[axis] = bounds[axis].min(rect[axis] + shift);
                        bounds[axis + 2] = bounds[axis + 2].max(rect[axis + 2] + shift);
                    }
                }
            }
        }
        Some(bounds)
    }

    pub(super) fn interpolate(
        &self,
        arena: &Arena,
        first: &[Line],
        last: &[Line],
        t: f32,
    ) -> Result<Vec<Line>, String> {
        let end = self.last_order(t);
        let source = if end { last } else { first };
        let order = self.ordered(end);
        let mut lines = Vec::with_capacity(source.len());
        for (i, slot) in order.iter().enumerate() {
            if let Some(pair) = slot {
                lines.push(strokes::line(
                    &self.lookup,
                    pair,
                    &first[pair.from],
                    &last[pair.to],
                    t,
                ));
            } else {
                let mut line = source[i].clone();
                if self.follow {
                    let nearby = self.lookup.ranked(usize::from(end), source);
                    let motion = self
                        .motion(arena, &order, end, &nearby[i])
                        .ok_or_else(|| tr!("between-invalid-pairs"))?;
                    let weight = if end { t - 1. } else { t };
                    let shift = [0, 1].map(|axis| {
                        weight * motion.travel[axis] + 4. * t * (1. - t) * motion.bend[axis]
                    });
                    for sample in &mut line.samples {
                        sample.at[0] += shift[0];
                        sample.at[1] += shift[1];
                    }
                }
                lines.push(line);
            }
        }
        strokes::check_extent(&lines)?;
        Ok(lines)
    }
}
