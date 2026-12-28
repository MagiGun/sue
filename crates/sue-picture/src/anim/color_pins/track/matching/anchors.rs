//! Recognize large shared movement in a small group of repeated shapes.
//! Two distinct and individually identifiable contours must travel
//! together. An empty prediction with good landmarks is an occlusion,
//! never a reason to borrow a matching contour on the other side.

use super::{Frame, History, Match, Point, Problem, Region};

fn distinctive(old: Region, r: Region) -> bool {
    (0.29..=3.45).contains(&(r.area / old.area))
        && ((r.major * old.minor) / (r.minor * old.major)).ln().abs() < 0.43
        && (r.fullness / old.fullness).ln().abs() < 0.045
}

#[derive(Clone, Copy)]
struct Anchor {
    old: Region,
    new: Region,
}

impl History {
    fn landmark_motion(&self, frame: &Frame) -> Option<(Point, f32)> {
        if self.region.area < 12.0
            || self.neighbors.len() < 3
            || frame.landmarks.len() < 2
            || frame.landmarks.len() > 6
        {
            return None;
        }
        // The old shape must have a lookalike. A lone unique shape has
        // no reason to follow a group moving in the background.
        let lookalike = |r: Region| {
            distinctive(self.region, r) && (r.center - self.region.center).length() > r.area.sqrt()
        };
        if !self.neighbors.iter().copied().any(lookalike) {
            return None;
        }
        let mut anchors = Vec::new();
        for &old in &self.neighbors {
            if distinctive(self.region, old) || old.area < 12.0 {
                continue;
            }
            let mut options = frame
                .landmarks
                .iter()
                .map(|&i| frame.regions[i])
                .filter(|&r| distinctive(old, r));
            let Some(new) = options.next() else { continue };
            if options.next().is_some()
                || distinctive(new, self.region)
                || self
                    .neighbors
                    .iter()
                    .filter(|&&r| distinctive(new, r))
                    .count()
                    != 1
            {
                continue;
            }
            anchors.push(Anchor { old, new });
        }
        let mut estimate = None;
        for (i, a) in anchors.iter().enumerate() {
            for b in &anchors[i + 1..] {
                if (a.old.area / b.old.area).ln().abs() < 0.65
                    || (a.new.area / b.new.area).ln().abs() < 0.65
                {
                    continue;
                }
                let prior = b.old.center - a.old.center;
                let next = b.new.center - a.new.center;
                let span = prior.length().min(next.length());
                let first = a.new.center - a.old.center;
                let second = b.new.center - b.old.center;
                let movement = (first + second) * 0.5;
                let size = self.region.area.sqrt();
                if span < size * 1.3
                    || (prior - next).length() > 0.5 * span
                    || movement.length() < size * 1.25
                    || movement.length() > 3.0 * span
                    || (first - second).length() > 0.51 * movement.length()
                {
                    continue;
                }
                let da = (self.region.center - a.old.center).length();
                let db = (self.region.center - b.old.center).length();
                if da.min(db) > span * 2.0 || da.max(db) > span * 3.0 {
                    continue;
                }
                let expected = self.region.center + (first * db + second * da) * (1.0 / (da + db));
                if let Some((old, _)) = estimate
                    && (expected - old).length() > size * 0.6
                {
                    return None;
                }
                estimate = Some((expected, (0.56 * span).min(1.72 * size)));
            }
        }
        estimate
    }

    pub(super) fn landmark_match(
        &self,
        frame: &Frame,
        point: Point,
    ) -> Option<Result<Match, Problem>> {
        let (expected, radius) = self.landmark_motion(frame)?;
        let mut best: Option<(f32, usize)> = None;
        let mut runner = f32::MAX;
        for (label, &r) in frame.regions.iter().enumerate().skip(1) {
            let distance = (r.center - expected).length();
            if distance > 1.35 * radius || !distinctive(self.region, r) {
                continue;
            }
            let ratio = r.area / self.region.area;
            if !(0.45..=2.22).contains(&ratio) {
                continue;
            }
            match best {
                Some((first, _)) if first <= distance => runner = runner.min(distance),
                _ => {
                    if let Some((first, _)) = best {
                        runner = first
                    }
                    best = Some((distance, label))
                }
            }
        }
        let Some((distance, label)) = best.filter(|&(d, _)| d <= radius) else {
            return Some(Err(Problem::Lost));
        };
        if runner - distance < radius * 0.45 {
            return Some(Err(Problem::Ambiguous));
        }
        let r = frame.regions[label];
        let (support, turn) = self.agreement(frame, label, (r.area / self.region.area).sqrt());
        Some(Ok(Match {
            label,
            point: self.carry(point, r, turn),
            score: 0.56 + 0.22 * support,
        }))
    }
}
