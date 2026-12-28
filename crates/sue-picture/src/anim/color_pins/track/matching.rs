//! Match the shape of a region, the movement of its center and the
//! arrangement of nearby regions. All distances are in drawing pixels.

mod anchors;
mod group;
mod motion;
pub(super) mod paired;

use std::f32::consts::PI;

use super::regions::{Frame, Region};
use super::{Point, Problem};

const NEARBY: usize = 5;

pub(super) struct Match {
    pub label: usize,
    pub point: Point,
    pub score: f32,
}

#[derive(Clone)]
pub(super) struct History {
    region: Region,
    velocity: Point,
    neighbors: Vec<Region>,
    pub missed: u8,
}

impl History {
    pub fn observe(frame: &Frame, label: usize, prior: Option<&Self>) -> Self {
        let region = frame.regions[label];
        let mut velocity = Point::default();
        if let Some(last) = prior {
            let delta = region.center - last.region.center;
            // A hold should not erase a useful direction of travel.
            velocity = if delta.length() < 0.5 {
                last.velocity * 0.8
            } else {
                delta * (1.0 / (1.0 + f32::from(last.missed)))
            };
        }
        let mut neighbors: Vec<_> = frame
            .landmarks
            .iter()
            .filter(|&&index| index != label)
            .map(|&index| frame.regions[index])
            .collect();
        let distance = |r: &Region| (r.center - region.center).length();
        neighbors.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        neighbors.truncate(NEARBY);
        Self {
            region,
            velocity,
            neighbors,
            missed: 0,
        }
    }

    // Each neighbor can support a proposed match once for each possible
    // turn of the drawing. Translation drops out of the relative vectors.
    // Soft votes allow foreshortening and imperfect redrawing. The best
    // common turn helps distinguish repeated, similarly sized regions.
    fn agreement(&self, frame: &Frame, label: usize, scale: f32) -> (f32, f32) {
        if self.neighbors.is_empty() {
            return (0.0, 0.0);
        }
        const STEP: f32 = PI / 9.0;
        let mut votes = [0.0; 9];
        let mut weight_sum = 0.0;
        let center = frame.regions[label].center;
        for old in &self.neighbors {
            let before = (old.center - self.region.center) * scale;
            let extent = before.length();
            // A distant, stationary background need not turn or travel
            // with small features on a moving foreground drawing.
            let weight = 1.0 / (1.0 + extent * extent / (16.0 * frame.regions[label].area));
            weight_sum += weight;
            let mut best = [0.0_f32; 9];
            for &other in &frame.landmarks {
                if other == label {
                    continue;
                }
                let new = frame.regions[other];
                let after = new.center - center;
                let drift = (after.length() - extent).abs() / (extent + 3.0);
                if drift > 0.52 {
                    continue;
                }
                let size = (new.area / (old.area * scale * scale)).ln().abs();
                let fit = 1.0 - 1.15 * drift - 0.50 * size - (new.fullness - old.fullness).abs();
                if fit <= 0.0 {
                    continue;
                }
                let angle = (before.0 * after.1 - before.1 * after.0)
                    .atan2(before.0 * after.0 + before.1 * after.1);
                for (i, value) in best.iter_mut().enumerate() {
                    let difference = angle - (i as f32 - 4.0) * STEP;
                    // Concentric outlines supply scale but no direction.
                    let penalty = if extent < 2.0 {
                        0.0
                    } else {
                        2.0 * difference * difference
                    };
                    *value = value.max(fit - penalty);
                }
            }
            for (vote, value) in votes.iter_mut().zip(best) {
                *vote += value * weight;
            }
        }
        let (mut support, mut turn) = (0.0, 0.0);
        for (i, votes) in votes.into_iter().enumerate() {
            let angle = (i as f32 - 4.0) * STEP;
            let weight = votes / weight_sum - 0.03 * angle.abs();
            if weight > support {
                support = weight;
                turn = angle;
            }
        }
        (support, turn)
    }

    // The position of a pin need not be at its region's center. Carry
    // its offset along the two principal axes independently. Near-round
    // shapes have an unstable axis so they use the neighbors' turn.
    fn carry(&self, point: Point, new: Region, turn: f32) -> Point {
        let old = self.region;
        let delta = point - old.center;
        if old.major < old.minor * 1.12 || new.major < new.minor * 1.12 {
            return new.center + delta.turn(turn) * (new.area / old.area).sqrt();
        }
        let local = delta.turn(-old.angle);
        let stretched = Point(
            local.0 * new.major / old.major,
            local.1 * new.minor / old.minor,
        );
        let flips = ((old.angle + turn - new.angle) / PI).round();
        new.center + stretched.turn(new.angle + flips * PI)
    }

    // A position alone cannot justify a new color. Be stricter than a
    // normal motion match on scale, proportions and lost dividers.
    fn similar(&self, candidate: Region) -> bool {
        let old = self.region;
        let growth = candidate.area / old.area;
        let aspect = (candidate.major * old.minor) / (candidate.minor * old.major);
        (0.70..=1.42).contains(&growth)
            && aspect.ln().abs() <= 0.32
            && (candidate.fullness / old.fullness).ln().abs() <= 0.16
    }

    pub(super) fn center(&self) -> Point {
        self.region.center
    }

    // Test for a stationary lookalike from both ends, even during a turn.
    pub(super) fn supports(&self, candidate: Region) -> bool {
        self.similar(candidate)
            && !self.neighbors.iter().any(|other| {
                (candidate.center - other.center).length() < candidate.area.sqrt().max(6.) * 0.35
                    && (candidate.area / other.area).ln().abs() < 0.35
            })
    }

    pub(super) fn guided(&self, frame: &Frame, point: Point, target: Point) -> Option<Match> {
        // Never snap a prediction on ink or outside a contour to the
        // nearest interior. Even inside, the carried pin must agree.
        let label = frame.locate(target).ok()?;
        let region = frame.regions[label];
        if label == 0 || !self.supports(region) {
            return None;
        }
        // Two adjacent matching features can swap places during a turn.
        // Keep such a local tie for review even if one covers the mark.
        if frame.regions.iter().enumerate().skip(1).any(|(i, &other)| {
            let delta = other.center - region.center;
            i != label
                && delta.0 * delta.0 + delta.1 * delta.1 < region.area * 4.
                && self.similar(other)
        }) {
            return None;
        }
        let (_, turn) = self.agreement(frame, label, (region.area / self.region.area).sqrt());
        let carried = self.carry(point, region, turn);
        let drift = (carried - target).length() / region.area.sqrt();
        if drift > 0.40 {
            return None;
        }
        Some(Match {
            label,
            point: carried,
            score: 0.65 - 0.25 * drift,
        })
    }

    pub fn find(&self, frame: &Frame, point: Point) -> Result<Match, Problem> {
        // After a short occlusion allow a strong match to resume a track.
        // A prolonged absence requires a new human observation.
        if self.missed > 2 {
            return Err(Problem::Lost);
        }
        let old = self.region;
        // Preserve an exact hold, including its subpixel pin location.
        // An identical neighbor moving into this location alone does
        // not qualify when the surrounding contours have moved.
        if let Ok(label) = frame.locate(point)
            && label != 0
            && frame.regions[label] == old
            && self
                .neighbors
                .iter()
                .all(|n| frame.landmarks.iter().any(|&i| frame.regions[i] == *n))
        {
            return Ok(Match {
                label,
                point,
                score: 1.0,
            });
        }
        if let Some(result) = self.nested_match(frame, point) {
            return result;
        }
        if let Some(result) = self.local_match(frame, point) {
            return result;
        }
        if let Some(result) = self.landmark_match(frame, point) {
            return result;
        }
        let size = old.area.sqrt().max(6.0);
        let flight = self.velocity * (1.0 + f32::from(self.missed));
        let mut candidates = Vec::new();
        for (label, &r) in frame.regions.iter().enumerate().skip(1) {
            let growth = r.area / old.area;
            if !(0.28..=3.24).contains(&growth) {
                continue;
            }
            let aspect = ((r.major * old.minor) / (r.minor * old.major)).ln().abs();
            let fill = (r.fullness / old.fullness).ln().abs();
            if aspect > 0.94 || fill > 0.56 {
                continue;
            }
            let movement = r.center - old.center;
            let distance = (movement - flight)
                .length()
                .min(movement.length() + (0.28 * flight.length()).min(0.55 * size))
                / size;
            // A whole group may have left the frame. Without evidence of
            // shared movement, a distant duplicate is a poor substitute.
            if self.neighbors.len() >= 4
                && distance > 6.15
                && self
                    .neighbors
                    .iter()
                    .filter(|n| (old.center - n.center).length() < size * 5.)
                    .count()
                    >= 2
            {
                continue;
            }
            let shape = 0.18 * growth.ln().abs() + 0.19 * aspect + 0.72 * fill;
            let motion = 0.40 * distance / (1.25 + distance);
            candidates.push((shape + motion, label, shape, motion, distance, aspect));
        }
        // Compare surroundings only on the strongest individual matches.
        if candidates.len() > 16 {
            candidates.select_nth_unstable_by(16, |a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            candidates.truncate(16);
        }
        let mut best: Option<Match> = None;
        let mut runner_up = 0.0_f32;
        for (_, label, shape, motion, distance, aspect) in candidates {
            let r = frame.regions[label];
            let growth = r.area / old.area;
            let (support, turn) = self.agreement(frame, label, growth.sqrt());
            if support < 0.45 {
                // After an occlusion a distant lookalike needs corroboration.
                // Do not penalize isolated marks without usable surroundings.
                if self.missed > 0 && distance > 1.15 && self.neighbors.len() >= 2 {
                    continue;
                }
                // A larger, stretched area is often a missing divider.
                // Reject jumps to a stationary lookalike during a blink.
                let sibling = self.neighbors.iter().any(|other| {
                    (r.center - other.center).length() < size * 0.2
                        && (r.area / other.area).ln().abs() < 0.22
                });
                if distance > 8.0 || (growth > 1.5 && aspect > 0.34) || (distance > 0.65 && sibling)
                {
                    continue;
                }
            }
            let context = if self.neighbors.is_empty() {
                0.0
            } else {
                0.24 * (1.0 - support)
            };
            let score = 1.0
                - shape * (1.0 - 0.25 * support)
                - motion * (1.0 - 0.57 * support)
                - context
                - 0.035 * f32::from(self.missed);
            if let Some(winner) = &best {
                if score <= winner.score {
                    runner_up = runner_up.max(score);
                    continue;
                }
                runner_up = winner.score;
            }
            best = Some(Match {
                label,
                point: self.carry(point, r, turn),
                score,
            });
        }
        let mut winner = best.filter(|hit| hit.score >= 0.51).ok_or(Problem::Lost)?;
        let margin = winner.score - runner_up;
        if margin < 0.085 {
            return Err(Problem::Ambiguous);
        }
        winner.score = winner.score.min(0.52 + margin);
        Ok(winner)
    }
}
