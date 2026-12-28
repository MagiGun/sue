//! Use the timing of explicit marks to disambiguate a closed contour.
//! Keep a proposed fill out of the preview until the other marked
//! drawing has actually been seen. No second raster pass is needed.

use std::collections::HashMap;
use std::sync::Arc;

use super::super::{Drawing, Pins};
use super::matching::{History, Match};
use super::regions::{Frame, Region};
use super::{Hit, Pin, Point, Seed, Tracker};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
struct Prediction {
    start: usize,
    end: usize,
    weights: [u32; 2],
    target: Point,
}

fn between(a: Point, b: Point, weights: [u32; 2]) -> Point {
    let [first, last] = weights.map(f64::from);
    let mix =
        |x: f32, y: f32| ((f64::from(x) * first + f64::from(y) * last) / (first + last)) as f32;
    Point(mix(a.0, b.0), mix(a.1, b.1))
}

struct Pending {
    index: usize,
    region: Region,
    hit: Hit,
}

#[derive(Default)]
struct Path {
    predictions: HashMap<usize, Prediction>,
    observed: HashMap<usize, History>,
    pending: Vec<Pending>,
    missed: u8,
}

pub struct Guidance {
    // (exposure frame, unique drawing index), in review order. A reused
    // cel can close another interval without a second scan or duplicate fill.
    exposures: Arc<[(u32, usize)]>,
    paths: HashMap<u32, Path>,
    index: usize,
}

impl Guidance {
    pub fn new(exposures: Arc<[(u32, usize)]>, drawings: &[Drawing], pins: &Pins) -> Self {
        let mut plan = Self {
            exposures,
            paths: HashMap::new(),
            index: 0,
        };
        plan.restart(drawings, pins);
        plan
    }

    pub fn fresh(&self, drawings: &[Drawing], pins: &Pins) -> Self {
        Self::new(self.exposures.clone(), drawings, pins)
    }

    pub fn restart(&mut self, drawings: &[Drawing], pins: &Pins) {
        self.paths.clear();
        self.index = 0;
        if pins.pins.iter().all(|pin| pin.marks.len() < 2) {
            return;
        }
        let indices: HashMap<_, _> = drawings
            .iter()
            .enumerate()
            .map(|(i, d)| (d.ink, i))
            .collect();
        for pin in &pins.pins {
            if pin.marks.len() < 2 {
                continue;
            }
            let marks: HashMap<_, _> = pin
                .marks
                .iter()
                .filter_map(|m| Some((*indices.get(&m.ink)?, Point(m.at[0], m.at[1]))))
                .collect();
            if marks.len() < 2 {
                continue;
            }
            let mut path = Path::default();
            let mut previous = None;
            for (key, &(to, end)) in self.exposures.iter().enumerate() {
                let Some(&b) = marks.get(&end) else { continue };
                let last = previous.replace((key, to, end, b));
                let Some((first, from, start, a)) = last else {
                    continue;
                };
                if start == end || from == to {
                    continue;
                }
                for &(frame, i) in &self.exposures[first + 1..key] {
                    if drawings[i].frame != frame {
                        continue;
                    }
                    // Weight the actual exposure times, including holds
                    // and blank gaps. This is symmetric in reverse.
                    let weights = [frame.abs_diff(to), frame.abs_diff(from)];
                    path.predictions.insert(
                        i,
                        Prediction {
                            start,
                            end,
                            weights,
                            target: between(a, b, weights),
                        },
                    );
                }
            }
            if !path.predictions.is_empty() {
                self.paths.insert(pin.id, path);
            }
        }
    }

    pub(super) fn guess(&self, id: u32, pin: &Pin, frame: &Frame) -> Option<Match> {
        let path = self.paths.get(&id)?;
        let prediction = path.predictions.get(&self.index)?;
        if path.missed > 2 {
            return None;
        }
        let start = path.observed.get(&prediction.start)?;
        let m = pin
            .history
            .as_ref()?
            .guided(frame, pin.point, prediction.target)?;
        start.supports(frame.regions[m.label]).then_some(m)
    }

    pub(super) fn stage(&mut self, id: u32, frame: &Frame, m: Match) {
        let p = frame.inside(m.label, m.point);
        if let Some(path) = self.paths.get_mut(&id) {
            path.pending.push(Pending {
                index: self.index,
                region: frame.regions[m.label],
                hit: Hit {
                    id,
                    x: p.0,
                    y: p.1,
                    score: m.score,
                    spans: Vec::new(),
                    problem: None,
                    open_outline_id: None,
                },
            });
        }
    }

    pub fn advance(&mut self, tracker: &Tracker, drawings: &mut [Drawing], seeds: &[Seed]) {
        for hit in &mut drawings[self.index].hits {
            let Some(path) = self.paths.get_mut(&hit.id) else {
                continue;
            };
            if let Some(proposal) = path.pending.last_mut().filter(|p| p.index == self.index) {
                proposal.hit.spans = std::mem::take(&mut hit.spans);
                path.missed = 0;
            } else if hit.problem.is_some() {
                path.missed = path.missed.saturating_add(1);
            } else {
                path.missed = 0;
                if seeds.iter().any(|s| s.id == hit.id)
                    && let Some(history) = &tracker.pins[&hit.id].history
                {
                    path.observed.insert(self.index, history.clone());
                }
            }
        }
        self.index += 1;
        if self.index == drawings.len() {
            self.resolve(drawings);
        }
    }

    fn resolve(&mut self, drawings: &mut [Drawing]) {
        for path in self.paths.values_mut() {
            for proposal in path.pending.drain(..) {
                let prediction = path.predictions[&proposal.index];
                let Some(end) = path.observed.get(&prediction.end) else {
                    continue;
                };
                let start = &path.observed[&prediction.start];
                // Earlier guesses can fail their check against the far
                // mark. Count those as misses too, in processing order.
                if proposal.index >= 3
                    && drawings[proposal.index - 3..proposal.index]
                        .iter()
                        .all(|d| {
                            d.hits
                                .iter()
                                .any(|h| h.id == proposal.hit.id && h.problem.is_some())
                        })
                {
                    continue;
                }
                // Clicks can be anywhere inside the two shapes. Confirm
                // that the actual centroids also agree before painting.
                let expected = between(start.center(), end.center(), prediction.weights);
                if end.supports(proposal.region)
                    && (expected - proposal.region.center).length()
                        <= proposal.region.area.sqrt() * 0.4
                    && let Some(hit) = drawings[proposal.index]
                        .hits
                        .iter_mut()
                        .find(|h| h.id == proposal.hit.id)
                {
                    *hit = proposal.hit;
                }
            }
        }
        self.paths.clear();
    }
}
