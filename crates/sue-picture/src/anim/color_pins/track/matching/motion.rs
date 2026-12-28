//! Follow nested contours together when a separate landmark identifies
//! their side of the drawing. Shape-only matches between the two irises,
//! for example, are unsafe while one eye is covered and the other opens.

use super::{Frame, History, Match, Point, Problem, Region};

fn nested(a: Region, b: Region) -> bool {
    let (ring, inner) = if a.area > b.area { (a, b) } else { (b, a) };
    inner.area >= 12.
        && (1.7..=12.).contains(&(ring.area / inner.area))
        && inner.fullness > ring.fullness * 1.14
        && (a.center - b.center).length() <= 0.35 * ring.area.sqrt()
}

// Compare symmetric shape ratios. A lone reference must match much
// more closely than either of the two contours supporting each other.
fn resembles(a: Region, b: Region, strict: bool) -> bool {
    let aspect = ((a.major * b.minor) / (b.major * a.minor)).ln().abs();
    let area = (a.area / b.area).ln().abs();
    let density = (a.fullness / b.fullness).ln().abs();
    if strict {
        area < 0.80 && aspect < 0.42 && density < 0.055
    } else {
        area < 1.03 && aspect < 0.67 && density < 0.24
    }
}

impl History {
    // Reject ambiguous references in both directions. Testing only the
    // five nearest old neighbors and the bounded landmark list keeps
    // the extra work independent of the drawing's pixel dimensions.
    fn anchor_for(&self, frame: &Frame, companion: Region) -> Option<(Point, Point)> {
        let radius = self.region.area.max(companion.area).sqrt();
        for &old in &self.neighbors {
            let offset = self.region.center - old.center;
            let distance = offset.length();
            if old.area < 16.
                || distance < radius
                || distance > radius * 5.0
                || resembles(old, self.region, true)
                || resembles(old, companion, true)
            {
                continue;
            }
            let mut potential = frame
                .landmarks
                .iter()
                .map(|&k| frame.regions[k])
                .filter(|&r| resembles(old, r, true));
            let Some(next) = potential.next() else {
                continue;
            };
            if potential.next().is_some()
                || resembles(next, self.region, true)
                || self
                    .neighbors
                    .iter()
                    .filter(|&&r| resembles(next, r, true))
                    .count()
                    != 1
            {
                continue;
            }
            if (next.center - old.center).length() > 2.0 * distance {
                continue;
            }
            return Some((offset, next.center));
        }
        None
    }

    // None delegates to the standard motion tracker. Once a reference is
    // established, reject a missing side instead of trying the other one.
    pub(super) fn nested_match(
        &self,
        frame: &Frame,
        point: Point,
    ) -> Option<Result<Match, Problem>> {
        let old = self.region;
        let companion = *self.neighbors.iter().find(|&&r| nested(old, r))?;
        let (before, at) = self.anchor_for(frame, companion)?;
        let len = before.length();
        let mut best = None;
        for &label in &frame.landmarks {
            let r = frame.regions[label];
            if !resembles(old, r, false) {
                continue;
            }
            let after = r.center - at;
            let distance = after.length();
            if !(0.51..=1.7).contains(&(distance / len))
                || (before.0 * after.0 + before.1 * after.1) < 0.76 * distance * len
            {
                continue;
            }
            let scale = r.area / old.area;
            let together = frame.landmarks.iter().any(|&i| {
                let n = frame.regions[i];
                i != label
                    && nested(n, r)
                    && resembles(companion, n, false)
                    && (n.area / companion.area / scale).ln().abs() < 0.38
            });
            // Opening a surrounding contour need not expose the inside
            // of a still-closed detail. Only retain that detail when its
            // own profile and position are particularly stable.
            let inside = companion.area > old.area
                && self.similar(r)
                && (after - before).length() < 0.30 * len;
            if !together && !inside {
                continue;
            }
            if best.is_some() {
                return Some(Err(Problem::Ambiguous));
            }
            let (support, turn) = self.agreement(frame, label, scale.sqrt());
            best = Some(Match {
                label,
                point: self.carry(point, r, turn),
                score: 0.62 + 0.23 * support,
            });
        }
        Some(best.ok_or(Problem::Lost))
    }
}
