//! Stroke-space projection and picking. The selected stroke follows the
//! same oriented arc correspondence as the renderer. No geometry from
//! the document is moved or stored for the overlay.
use super::{Arena, Plan, Review, marks::halfway};
use egui::{Pos2, Rect, pos2};
use std::sync::Arc;
use sue_picture::anim::between::Anchor;

#[derive(Clone, Copy, Debug)]
pub(super) struct Map {
    pub rect: Rect,
    pub bounds: [f32; 4],
}

impl Map {
    pub fn screen(&self, p: [f32; 2]) -> Pos2 {
        let [x, y, r, b] = self.bounds;
        pos2(
            self.rect.left() + self.rect.width() * (p[0] - x) / (r - x),
            self.rect.top() + self.rect.height() * (p[1] - y) / (b - y),
        )
    }
    pub fn picture(&self, pos: Pos2) -> [f32; 2] {
        let [x, y, r, b] = self.bounds;
        [
            x + (r - x) * (pos.x - self.rect.left()) / self.rect.width(),
            y + (b - y) * (pos.y - self.rect.top()) / self.rect.height(),
        ]
    }
    pub fn area(&self, [x, y, r, b]: [f32; 4]) -> Rect {
        Rect::from_min_max(self.screen([x, y]), self.screen([r, b]))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub u: f32,
    pub point: [f32; 2],
}

fn segment(a: Pos2, b: Pos2, at: Pos2) -> (f32, f32) {
    let d = b - a;
    let t = ((at - a).dot(d) / d.length_sq().max(f32::EPSILON)).clamp(0., 1.);
    ((a + t * d).distance_sq(at), t)
}

/// Closest visible point, with the sub-segment projection folded back
/// into a fraction of the first stroke. Also handles single-dot marks.
pub(super) fn pick(points: &[Sample], map: Map, at: Pos2, tolerance: f32) -> Option<(f32, f32)> {
    let mut best = tolerance * tolerance;
    let mut found = None;
    for [a, b] in points.array_windows() {
        let (distance, t) = segment(map.screen(a.point), map.screen(b.point), at);
        if distance <= best {
            best = distance;
            found = Some((distance, a.u + (b.u - a.u) * t));
        }
    }
    found
}

pub(super) fn endpoint(
    plan: &Plan,
    arena: &Arena,
    index: usize,
    last: bool,
) -> Option<Vec<Sample>> {
    (0..=96)
        .map(|i| {
            let u = i as f32 / 96.;
            Some(Sample {
                u,
                point: plan.point(arena, index, last, u)?,
            })
        })
        .collect()
}

fn native(plan: &Plan, arena: &Arena, index: usize, last: bool) -> Option<Vec<Sample>> {
    (0..=96)
        .map(|i| {
            let u = i as f32 / 96.;
            Some(Sample {
                u,
                point: plan.stroke_point(arena, index, last, u)?,
            })
        })
        .collect()
}

pub(super) fn pick_line(
    plan: &Plan,
    arena: &Arena,
    last: bool,
    map: Map,
    at: Pos2,
    radius: f32,
) -> Option<usize> {
    let mut best = radius * radius;
    let mut choice = None;
    for index in 0..plan.stroke_counts()[usize::from(last)] {
        let Some(points) = native(plan, arena, index, last) else {
            continue;
        };
        if let Some((distance, _)) = pick(&points, map, at, radius)
            && distance <= best
        {
            best = distance;
            choice = Some(index);
        }
    }
    choice
}

#[derive(Clone)]
pub(super) struct Traces {
    pub index: usize,
    pub start: Vec<Sample>,
    pub end: Vec<Sample>,
    pub middle: Vec<Sample>,
    pub handles: Vec<[f32; 2]>,
}

impl Review {
    pub(super) fn base_at(&self, arena: &Arena, anchor: &Anchor) -> Option<[f32; 2]> {
        let a = self
            .plan
            .point(arena, self.pair().from, false, anchor.from)?;
        let b = self.plan.point(arena, self.pair().from, true, anchor.to)?;
        Some(halfway(a, b, anchor))
    }

    pub(super) fn traces(&mut self, arena: &Arena) -> Option<Arc<Traces>> {
        let index = self.source();
        if let Some(lines) = &self.card.guides
            && lines.index == index
        {
            return Some(Arc::clone(lines));
        }
        if self.pending.is_some() {
            let lines = Arc::new(Traces {
                index,
                start: native(&self.plan, arena, index, false)?,
                end: Vec::new(),
                middle: Vec::new(),
                handles: Vec::new(),
            });
            self.card.guides = Some(Arc::clone(&lines));
            return Some(lines);
        }
        let start = endpoint(&self.plan, arena, index, false)?;
        let end = endpoint(&self.plan, arena, index, true)?;
        let mut samples: Vec<_> = (0..=128).map(|i| i as f32 / 128.).collect();
        samples.extend(self.pair().anchors.iter().map(|a| a.from));
        samples.sort_by(f32::total_cmp);
        samples.dedup();
        let middle = samples
            .into_iter()
            .map(|u| {
                let mapped = if self.plan.dot_pair(index) { 0.5 } else { u };
                let (to, offset) = self.pair().mapped(mapped);
                let point = self.base_at(
                    arena,
                    &Anchor {
                        from: u,
                        to,
                        offset,
                    },
                )?;
                Some(Sample { u, point })
            })
            .collect::<Option<_>>()?;
        let handles = self
            .pair()
            .anchors
            .iter()
            .map(|a| self.base_at(arena, a))
            .collect::<Option<_>>()?;
        let lines = Arc::new(Traces {
            index,
            start,
            end,
            middle,
            handles,
        });
        self.card.guides = Some(Arc::clone(&lines));
        Some(lines)
    }
}
