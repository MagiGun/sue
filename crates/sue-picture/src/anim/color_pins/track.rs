//! Follow color pins through successive alpha line drawings. Pixels stay
//! with the caller. Between drawings a pin keeps only its observed shape,
//! motion and a handful of nearby regions for resolving lookalikes.

pub(super) mod guidance;
mod matching;
mod protection;
mod regions;
pub mod sweep;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use matching::{History, Match};
use protection::Protection;
use regions::Frame;

/// A new pin or an explicit replacement for one on this drawing.
#[derive(Clone, Copy, Debug)]
pub struct Seed {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub exclude: bool,
}

/// Why a pin could not safely paint this drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The seed is off the canvas or its region reaches an outer edge.
    Outside,
    /// The seed falls on a line or on a repaired break.
    Ink,
    /// No region reliably continues the track.
    Lost,
    /// Two regions are similarly plausible.
    Ambiguous,
    /// More than one pin claims a region that would be painted.
    Conflict,
}

/// A pin's position and confidence on one drawing. Spans are ordered
/// `[row, first column, past-last column]`, empty on any problem or exclusion.
#[derive(Clone, Debug)]
pub struct Hit {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub score: f32,
    pub spans: Vec<[u32; 3]>,
    pub problem: Option<Problem>,
    /// Keep Clear mark whose outline appears open on this drawing.
    /// Set on both sides of the collision so a review can locate the risk.
    pub open_outline_id: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Point(f32, f32);

impl Point {
    fn length(self) -> f32 {
        self.0.hypot(self.1)
    }

    fn turn(self, angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        Self(c * self.0 - s * self.1, s * self.0 + c * self.1)
    }
}

impl std::ops::Add for Point {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0, self.1 + rhs.1)
    }
}

impl std::ops::Sub for Point {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0, self.1 - rhs.1)
    }
}

impl std::ops::Mul<f32> for Point {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self(self.0 * rhs, self.1 * rhs)
    }
}

struct Pin {
    point: Point,
    exclude: bool,
    history: Option<History>,
    protection: Option<Protection>,
    blocked: Option<Problem>,
}

enum Proposal {
    Tracked(Match),
    Missing(Problem, Option<Match>),
    Merged(usize, Point),
}

impl Proposal {
    fn label(&self) -> Option<usize> {
        match self {
            Self::Tracked(m) | Self::Missing(_, Some(m)) => Some(m.label),
            Self::Missing(_, None) => None,
            Self::Merged(label, _) => Some(*label),
        }
    }
}

impl Pin {
    fn candidate(&self, frame: &Frame) -> Result<Match, Problem> {
        if let Some(error) = self.blocked {
            return Err(error);
        }
        if let Some(history) = &self.history {
            return history.find(frame, self.point);
        }
        let label = frame.locate(self.point)?;
        if label == 0 && !self.exclude {
            return Err(Problem::Outside);
        }
        Ok(Match {
            label,
            point: self.point,
            score: 1.0,
        })
    }

    fn propose(
        &self,
        frame: &Frame,
        id: u32,
        vote: Option<Match>,
        guidance: Option<&guidance::Guidance>,
    ) -> Proposal {
        if let Some(guard) = &self.protection
            && self.history.as_ref().is_some_and(|h| h.missed <= 2)
            && let Some(proposal) = guard.proposal(frame, self.point)
        {
            return proposal;
        }
        match (vote, self.candidate(frame)) {
            (Some(vote), Ok(hit)) if hit.label == vote.label && hit.score > vote.score => {
                Proposal::Tracked(hit)
            }
            (Some(vote), _) => Proposal::Tracked(vote),
            (None, Ok(hit)) => Proposal::Tracked(hit),
            (None, Err(problem)) => {
                let guess = match (problem, guidance) {
                    (Problem::Lost | Problem::Ambiguous, Some(g)) => g.guess(id, self, frame),
                    _ => None,
                };
                Proposal::Missing(problem, guess)
            }
        }
    }

    fn record(
        &mut self,
        frame: &Frame,
        proposal: Proposal,
        id: u32,
        conflict: bool,
        guidance: Option<&mut guidance::Guidance>,
    ) -> Hit {
        let (mut score, mut problem) = (0.0, None);
        let mut at = self.point;
        match proposal {
            Proposal::Tracked(m) => {
                // Retain a manual observation even in a conflict. Otherwise
                // a new exclusion could disappear on the next drawing.
                if m.label != 0 && (!conflict || self.history.is_none()) {
                    self.point = frame.inside(m.label, m.point);
                    at = self.point;
                    self.history = Some(History::observe(frame, m.label, self.history.as_ref()));
                    if self.exclude {
                        self.protection = Protection::observe(frame, m.label, self.point);
                    }
                }
                if conflict {
                    problem = Some(Problem::Conflict);
                } else {
                    score = m.score;
                }
            }
            Proposal::Merged(_, point) => {
                // Show the estimated location without teaching the tracker
                // the merged shape or a nearby lookalike.
                at = point;
                if let Some(guard) = &mut self.protection {
                    guard.interrupted = true;
                }
                problem = Some(if conflict {
                    Problem::Conflict
                } else {
                    Problem::Lost
                });
            }
            Proposal::Missing(error, guess) => {
                if let Some(guard) = &mut self.protection {
                    guard.interrupted = true;
                }
                if let Some(history) = &mut self.history {
                    history.missed = history.missed.saturating_add(1);
                } else {
                    // A bad starting point needs a correction. Never start
                    // filling a later drawing that happens to cover it.
                    self.blocked = Some(error);
                }
                problem = Some(error);
                // A prediction never trains the ordinary motion tracker.
                // Its spans still count against the review budget.
                if let (Some(m), Some(g)) = (guess, guidance) {
                    if conflict {
                        problem = Some(Problem::Conflict);
                    } else {
                        g.stage(id, frame, m);
                    }
                }
            }
        }
        Hit {
            id,
            x: at.0,
            y: at.1,
            score,
            spans: Vec::new(),
            problem,
            open_outline_id: None,
        }
    }
}

#[derive(Clone, Copy)]
enum Claim {
    None,
    Excluded,
    Paint(usize),
    Conflict,
}

/// One independent pass through the drawings in playback order.
#[derive(Default)]
pub struct Tracker {
    pins: BTreeMap<u32, Pin>,
}

impl Tracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Track all pins once in a straight RGBA8 drawing. Only alpha defines
    /// the line. Corrections replace the same id before matching. A gap
    /// connects at most three missing pixels. Results are in pin id order.
    ///
    /// Bad image sizes, non-finite or duplicate seeds and excessive image
    /// fragmentation return None without advancing any pin.
    pub fn step(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        seeds: &[Seed],
        gap: u32,
    ) -> Option<Vec<Hit>> {
        self.step_guided(rgba, width, height, seeds, gap, None)
    }

    pub(super) fn step_guided(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        seeds: &[Seed],
        gap: u32,
        mut guidance: Option<&mut guidance::Guidance>,
    ) -> Option<Vec<Hit>> {
        let mut updates = BTreeMap::new();
        for &s in seeds {
            if !s.x.is_finite() || !s.y.is_finite() || updates.insert(s.id, s).is_some() {
                return None;
            }
        }
        let frame = Frame::read(rgba, width, height, gap)?;
        for (id, s) in updates {
            self.pins.insert(
                id,
                Pin {
                    point: Point(s.x, s.y),
                    exclude: s.exclude,
                    history: None,
                    protection: None,
                    blocked: None,
                },
            );
        }

        // Resolve collisions before advancing any history. Choosing a
        // second-best region for a losing pin would swap nearby colors.
        let mut claims = vec![Claim::None; frame.regions.len()];
        let mut openings = BTreeMap::new();
        let mut proposals = Vec::with_capacity(self.pins.len());
        let mut supported = matching::paired::supported(&self.pins, &frame).into_iter();
        for (&id, pin) in &self.pins {
            let proposal = pin.propose(&frame, id, supported.next().flatten(), guidance.as_deref());
            if let Some(label) = proposal.label()
                && label != 0
            {
                if matches!(proposal, Proposal::Merged(..)) {
                    openings.entry(label).or_insert(id);
                }
                claims[label] = match (claims[label], pin.exclude) {
                    (Claim::None, false) => Claim::Paint(proposals.len()),
                    (Claim::None | Claim::Excluded, true) => Claim::Excluded,
                    _ => Claim::Conflict,
                };
            }
            proposals.push(proposal);
        }

        let mut hits = Vec::with_capacity(self.pins.len());
        for ((&id, pin), proposal) in self.pins.iter_mut().zip(proposals) {
            let conflict = proposal
                .label()
                .is_some_and(|label| matches!(claims[label], Claim::Conflict));
            let opening = proposal
                .label()
                .and_then(|label| openings.get(&label).copied());
            let mut hit = pin.record(&frame, proposal, id, conflict, guidance.as_deref_mut());
            if hit.problem.is_some() {
                hit.open_outline_id = opening;
            }
            hits.push(hit);
        }
        frame.paint_spans(rgba, &claims, &mut hits)?;
        Some(hits)
    }
}

/// One pass over the scanlines. Approximate the most useful interior
/// point by balancing horizontal clearance and distance to the center.
pub(super) fn candidates(rgba: &[u8], w: u32, h: u32, gap: u32) -> Option<Vec<super::Candidate>> {
    let frame = Frame::read(rgba, w, h, gap)?;
    let mut parts = vec![
        (
            super::Candidate {
                at: [0.; 2],
                bounds: [w, h, 0, 0],
                area: 0
            },
            f32::NEG_INFINITY
        );
        frame.regions.len()
    ];
    for run in &frame.runs {
        if run.label == 0 {
            continue;
        }
        let (region, quality) = &mut parts[run.label];
        let area = run.end - run.start;
        region.area += area;
        let [x0, y0, x1, y1] = region.bounds;
        region.bounds = [
            x0.min(run.start),
            y0.min(run.y),
            x1.max(run.end),
            y1.max(run.y + 1),
        ];
        let mid = frame.regions[run.label].center;
        let at = [(run.start + area / 2) as f32 + 0.5, run.y as f32 + 0.5];
        let score = area as f32 - 0.31 * (mid.0 - at[0]).abs() - 0.51 * (mid.1 - at[1]).abs();
        if score > *quality {
            *quality = score;
            region.at = at;
        }
    }
    let mut result: Vec<_> = parts
        .into_iter()
        .map(|p| p.0)
        .filter(|p| p.area > 0)
        .collect();
    result.sort_by_key(|p| std::cmp::Reverse(p.area));
    result.truncate(256);
    Some(result)
}
