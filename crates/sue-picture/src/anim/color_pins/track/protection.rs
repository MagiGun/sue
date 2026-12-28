//! A broken inner outline can connect a protected detail to the color
//! around it. Keep a small record of the separating ink so a lookalike
//! beside the break cannot silently take over the exclusion.

use super::regions::{Frame, Region};
use super::{Match, Point, Problem, Proposal};

const DIRECTIONS: [Point; 4] = [Point(-1., 0.), Point(1., 0.), Point(0., -1.), Point(0., 1.)];

// Distance to the first line and the region just across it. Include the
// artist's gap repairs, and bound the search even inside a large open area.
fn wall(frame: &Frame, at: Point, direction: Point) -> Option<(f32, usize)> {
    let mut distance = None;
    for step in 1..=128 {
        match frame.locate(at + direction * step as f32) {
            Err(Problem::Ink) => {
                distance.get_or_insert(step as f32);
            }
            Ok(label) => {
                if let Some(d) = distance {
                    return Some((d, label));
                }
            }
            Err(_) => return None,
        }
    }
    None
}

pub(super) struct Protection {
    surround: Region,
    neighbor: Option<Region>,
    twin: Option<Point>,
    at: Point,
    area: f32,
    walls: [f32; 4],
    pub interrupted: bool,
}

impl Protection {
    pub fn observe(frame: &Frame, label: usize, mark: Point) -> Option<Self> {
        let detail = frame.regions[label];
        let at = if frame.locate(detail.center) == Ok(label) {
            detail.center
        } else {
            mark
        };
        let walls = DIRECTIONS.map(|d| wall(frame, at, d));
        let (_, outer) = walls.iter().flatten().copied().find(|&(_, other)| {
            other != 0
                && other != label
                && frame.regions[other].area > detail.area * 2.
                && walls.iter().flatten().filter(|w| w.1 == other).count() >= 3
        })?;
        let neighbor = walls.iter().flatten().find_map(|&(_, i)| {
            let r = frame.regions[i];
            (i != 0
                && i != label
                && i != outer
                && r.area <= detail.area
                && (r.center - at).length() < 1.5 * detail.area.sqrt()
                && frame.locate(r.center) == Ok(i))
            .then_some(r)
        });
        // A second, similar reflection can survive a blink. Remember
        // where it was relative to the iris, so it cannot silently become
        // the protected reflection while the original is entirely hidden.
        let twin = frame
            .landmarks
            .iter()
            .copied()
            .filter(|&i| i != label && i != outer)
            .filter_map(|i| {
                let r = frame.regions[i];
                let delta = r.center - at;
                let distance = delta.length() / detail.area.sqrt();
                if !(1.1..=3.5).contains(&distance)
                    || !(0.72..=1.40).contains(&(r.area / detail.area))
                    || frame.locate(r.center) != Ok(i)
                {
                    return None;
                }
                let shared = DIRECTIONS
                    .into_iter()
                    .filter(|&d| wall(frame, r.center, d).is_some_and(|(_, l)| l == outer))
                    .take(3)
                    .count();
                (shared == 3).then_some((distance, delta))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, delta)| delta);
        Some(Self {
            twin,
            surround: frame.regions[outer],
            neighbor,
            at,
            area: detail.area,
            walls: walls.map(|w| w.map_or(0., |w| w.0)),
            interrupted: false,
        })
    }

    fn surrounding_label(&self, frame: &Frame) -> Option<usize> {
        // Choose the surrounding shape independently of the detail. Never
        // go looking for a break in a second, more distant copy.
        let old = self.surround;
        let mut candidates = frame.landmarks.iter().filter_map(|&label| {
            let r = frame.regions[label];
            let distance = (r.center - old.center).length() / old.area.sqrt();
            let growth = (r.area / old.area).ln().abs();
            let aspect = (r.major * old.minor / (old.major * r.minor)).ln().abs();
            let density = (r.fullness / old.fullness).ln().abs();
            (distance < 1.5 && growth < 0.48 && aspect < 0.38 && density < 0.23)
                .then_some((distance + growth + aspect + density, label))
        });
        let mut best = candidates.next()?;
        let mut runner = f32::MAX;
        for mut choice in candidates {
            if choice.0 < best.0 {
                std::mem::swap(&mut best, &mut choice);
            }
            runner = runner.min(choice.0);
        }
        (runner - best.0 >= 0.15).then_some(best.1)
    }

    pub fn proposal(&self, frame: &Frame, point: Point) -> Option<Proposal> {
        let label = self.surrounding_label(frame)?;
        let old = self.surround;
        let new = frame.regions[label];
        let scale = (new.area / old.area).sqrt();
        let at = new.center + (self.at - old.center) * scale;
        let inside = frame.locate(at).ok()?;
        if inside != label {
            let r = frame.regions[inside];
            if inside == 0 || (r.center - at).length() >= 0.55 * r.area.sqrt() {
                return None;
            }
            // A side can open into an adjacent sliver instead of the
            // surrounding fill. Check both old interiors relative to
            // their combined centroid before reserving only their union.
            if let Some(n) = self.neighbor {
                let area = self.area + n.area;
                let shift = r.center - (self.at * self.area + n.center * n.area) * (1. / area);
                if (area..=area + 1.5 * self.area.sqrt()).contains(&r.area)
                    && frame.locate(n.center + shift) == Ok(inside)
                    && frame.locate(self.at + shift) == Ok(inside)
                    && self.aligned(frame, label, self.at + shift, scale)
                {
                    return Some(Proposal::Merged(inside, self.at + shift));
                }
            }
            // The divider is back. Two similar closed details can be
            // ambiguous after a turn, but only one covers the prediction.
            let ratio = r.area / self.area;
            if self.interrupted
                && (0.7..=1.42).contains(&ratio)
                && self.aligned(frame, label, r.center, ratio.sqrt())
            {
                return Some(Proposal::Tracked(Match {
                    label: inside,
                    point: r.center + (point - self.at) * ratio.sqrt(),
                    score: 0.75,
                }));
            }
            return None;
        }
        // Allow for a little foreshortening. Only test points within a
        // quarter of the old width, all in the same connected region.
        let shift = 0.25 * scale * self.area.sqrt();
        std::iter::once(at)
            .chain(DIRECTIONS.map(|d| at + d * shift))
            .find(|&p| frame.locate(p) == Ok(label) && self.aligned(frame, label, p, scale))
            .map(|p| Proposal::Merged(label, p))
            .or_else(|| {
                // With a vanished contour reserve no surrounding color. If
                // the known twin is still in its own spot, wait for the
                // original detail instead of updating to the wrong one.
                let expected = at + self.twin? * scale;
                let other = frame.locate(expected).ok()?;
                if other == 0 || other == label {
                    return None;
                }
                let r = frame.regions[other];
                let ratio = r.area / self.area;
                ((0.70..=1.42).contains(&ratio)
                    && (expected - r.center).length() <= 0.38 * r.area.sqrt()
                    && self.aligned(frame, label, r.center, ratio.sqrt()))
                .then_some(Proposal::Missing(Problem::Lost, None))
            })
    }

    fn aligned(&self, frame: &Frame, label: usize, at: Point, scale: f32) -> bool {
        // A missing detail alone could be a blink or an independent move.
        // Require three walls in place, with the surrounding label beyond
        // at least two. The outside of a silhouette cannot vouch for one.
        let (mut support, mut shared) = (0, 0);
        for (direction, previous) in DIRECTIONS.into_iter().zip(self.walls) {
            let expected = previous * scale;
            if previous > 0.
                && let Some((distance, other)) = wall(frame, at, direction)
                && other != 0
                && (distance - expected).abs() <= 1.0 + 0.38 * expected
            {
                support += 1;
                shared += u32::from(other == label);
            }
        }
        support >= 3 && shared >= 2
    }
}
