//! Estimate motion from nearby shapes before deciding a region has a match.
//! A moving object can have a different trajectory from the rest of the shot.

use super::{Frame, History, Match, NEARBY, Point, Problem, Region};

// Retain at most this many plausible matches per neighbor. A dense
// pattern must not turn a single mark into an unbounded search.
const OPTIONS: usize = 6;

#[derive(Clone, Copy)]
struct Candidate {
    source: usize,
    label: usize,
    offset: Point,
    next: Point,
    growth: f32,
    appearance: f32,
    range: f32,
}

fn ratios(old: Region, new: Region) -> (f32, f32, f32) {
    let density = (new.fullness / old.fullness).ln().abs();
    let aspect = (new.major * old.minor / (old.major * new.minor)).ln().abs();
    ((new.area / old.area).ln(), aspect, density)
}

#[derive(Clone, Copy)]
struct Transform {
    origin: Point,
    c: f32,
    s: f32,
    area: f32,
}

impl Transform {
    fn delta(self, p: Point) -> Point {
        Point(self.c * p.0 - self.s * p.1, self.s * p.0 + self.c * p.1)
    }

    // Each pair suggests a rotation, a uniform scale and a translation.
    // The offsets are relative to the prior mark's region, so the origin
    // predicts its new center even if it is temporarily covered.
    fn estimate(a: Candidate, b: Candidate, size: f32) -> Option<Self> {
        if a.source == b.source || a.label == b.label {
            return None;
        }
        let v = b.offset - a.offset;
        let w = b.next - a.next;
        let d = v.length();
        if d < size * 1.15 || d < 0.40 * a.range.max(b.range) {
            return None;
        }
        let c = (v.0 * w.0 + v.1 * w.1) / (d * d);
        let s = (v.0 * w.1 - v.1 * w.0) / (d * d);
        let scale = c * c + s * s;
        if !(0.50..=1.96).contains(&scale) || c <= 0. || s.abs() > 0.58 * c {
            return None;
        }
        let area = scale.ln();
        if (area - a.growth).abs() > 0.34 || (area - b.growth).abs() > 0.34 {
            return None;
        }
        let mut t = Self {
            origin: a.next,
            c,
            s,
            area,
        };
        t.origin = a.next - t.delta(a.offset);
        Some(t)
    }

    fn support(self, links: &[Candidate], size: f32) -> Option<f32> {
        // The pair that proposed this transform cannot endorse it alone.
        // Each old and new contour earns at most one vote.
        let mut votes = [(0., 0usize); NEARBY];
        for m in links {
            let residual = (self.origin + self.delta(m.offset) - m.next).length();
            let range = size * 0.36 + m.range * 0.14;
            if residual > range {
                continue;
            }
            let score =
                1. - 0.42 * residual / range - 0.52 * (m.growth - self.area).abs() - m.appearance;
            if score > votes[m.source].0 {
                votes[m.source] = (score, m.label);
            }
        }
        let mut n = 0;
        let mut total = 0.;
        for (i, &(score, label)) in votes.iter().enumerate() {
            if score > 0.32 && !votes[..i].iter().any(|&(_, l)| l == label) {
                n += 1;
                total += score
            }
        }
        (n >= 3).then_some(total)
    }
}

impl History {
    fn local_motion(&self, frame: &Frame, size: f32) -> Option<Transform> {
        let old = self.region;
        if old.area < 14.
            || self.neighbors.len() < 3
            || frame.landmarks.len() < 3
            || (frame.landmarks.len() < frame.regions.len().saturating_sub(1)
                && frame
                    .landmarks
                    .last()
                    .is_some_and(|&i| frame.regions[i].area > old.area * 0.45))
            || self
                .neighbors
                .iter()
                .any(|n| (old.center - n.center).length() < size.max(n.area.sqrt()) * 0.55)
        {
            return None;
        }
        let nearest = (old.center - self.neighbors.first()?.center).length();
        let max_jump = (nearest.max(size) * 2.65 + size) * (1. + f32::from(self.missed) * 0.65);
        let flight = self.velocity * (1. + f32::from(self.missed));
        let mut links = Vec::new();
        for (i, &r) in self.neighbors.iter().enumerate() {
            let offset = r.center - old.center;
            let range = offset.length();
            if r.area < 12. || range > size.max(nearest) * 4.0 {
                continue;
            }
            let base = links.len();
            for &label in &frame.landmarks {
                let new = frame.regions[label];
                if (new.center - r.center).length() > max_jump + range * 0.3 {
                    continue;
                }
                let (growth, aspect, density) = ratios(r, new);
                if growth.abs() > 0.72 || aspect > 0.46 || density > 0.092 {
                    continue;
                }
                let appearance = 0.45 * aspect + 2.25 * density;
                links.push(Candidate {
                    source: i,
                    label,
                    offset,
                    next: new.center,
                    growth,
                    appearance,
                    range,
                });
            }
            if links.len() - base > OPTIONS {
                let cost = |m: &Candidate| {
                    m.appearance
                        + 0.05 * m.growth.abs()
                        + 0.30 * (m.next - r.center - flight).length() / max_jump
                };
                links[base..].select_nth_unstable_by(OPTIONS, |a, b| cost(a).total_cmp(&cost(b)));
                links.truncate(base + OPTIONS);
            }
        }
        let mut best = None;
        let mut strength = 1.96;
        let mut other = 0.0_f32;
        for (i, &a) in links.iter().enumerate() {
            for &b in &links[i + 1..] {
                let Some(t) = Transform::estimate(a, b, size) else {
                    continue;
                };
                let motion = t.origin - old.center;
                if motion.length() > max_jump
                    || motion.length() > size * 7.4 * (1. + 0.4 * f32::from(self.missed))
                {
                    continue;
                }
                let Some(support) = t.support(&links, size) else {
                    continue;
                };
                let reward = frame
                    .landmarks
                    .iter()
                    .map(|&i| frame.regions[i])
                    .filter_map(|r| {
                        let d = (r.center - t.origin).length() / size;
                        if d > 1.55 {
                            return None;
                        }
                        let (g, asp, density) = ratios(old, r);
                        Some(
                            (0.9 - 0.41 * d
                                - 0.42 * (g - t.area).abs()
                                - 0.2 * asp
                                - 2.2 * density)
                                .max(0.),
                        )
                    })
                    .fold(0.0_f32, f32::max);
                let cost = (motion - flight)
                    .length()
                    .min(motion.length() + 0.35 * flight.length());
                let prior = support - 0.87 * cost / max_jump;
                if prior < 1.85 || (support < 2.8 && cost > max_jump * 0.83) {
                    continue;
                }
                let value = prior + reward;
                if let Some(prev) = best {
                    let prev: Transform = prev;
                    if (prev.origin - t.origin).length() > 1.25 * size {
                        other = other.max(value.min(strength));
                    }
                }
                if value > strength {
                    strength = value;
                    best = Some(t)
                }
            }
        }
        best.filter(|_| strength - other >= 0.10)
    }

    pub(super) fn local_match(
        &self,
        frame: &Frame,
        point: Point,
    ) -> Option<Result<Match, Problem>> {
        let size = self.region.area.sqrt().max(7.);
        let t = self.local_motion(frame, size)?;
        let span = size * (t.c * t.c + t.s * t.s).sqrt();
        // Stationary background objects give little information about
        // the movement of an isolated foreground detail.
        if (t.origin - self.region.center).length() < size * 0.32 {
            return None;
        }
        let mut hits = frame.landmarks.iter().filter_map(|&label| {
            let next = frame.regions[label];
            let d = (next.center - t.origin).length() / span;
            if d > 1.15 {
                return None;
            }
            let (growth, aspect, density) = ratios(self.region, next);
            if (growth - t.area).abs() > 0.85
                || aspect > 0.72
                || density > 0.11
                || (density > 0.05 && (growth - t.area).abs() > 0.52)
            {
                return None;
            }
            // A nearby stripe can resemble the missing target. See if its
            // position and shape fit its own previous location better
            // after the same motion, before assigning a new color.
            if self.neighbors.iter().any(|&n| {
                let distance = (t.origin + t.delta(n.center - self.region.center) - next.center)
                    .length()
                    / span;
                let (g, a, q) = ratios(n, next);
                distance < d * 0.73
                    && distance < 0.42
                    && (g - t.area).abs() <= 0.52
                    && a < 0.32
                    && q < 0.062
            }) {
                return None;
            }
            let score =
                0.88 - 0.24 * d - 0.08 * aspect - 0.07 * (growth - t.area).abs() - 0.45 * density;
            Some((score, d, label))
        });
        let Some(mut best) = hits.next() else {
            return Some(Err(Problem::Lost));
        };
        // Separate a leading match only if its center also lands within
        // half a width. Leave close calls for the artist to review.
        let mut runner = 0.0_f32;
        for mut option in hits {
            if option.0 > best.0 {
                std::mem::swap(&mut best, &mut option);
            }
            runner = runner.max(option.0);
        }
        let (score, d, label) = best;
        if runner > 0. && (d > 0.48 || score - runner < 0.15) {
            return Some(Err(Problem::Ambiguous));
        }
        Some(Ok(Match {
            label,
            point: self.carry(point, frame.regions[label], t.s.atan2(t.c)),
            score: score.max(0.51),
        }))
    }
}
