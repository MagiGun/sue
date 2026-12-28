//! Preserve the order of repeated features during a large change of
//! viewpoint. One pair alone is insufficient. A separate pair of
//! nearby features must support both ends of the same movement.

use super::super::Pin;
use super::{Frame, History, Match, Point, Region};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Prior<'a> {
    index: usize,
    history: &'a History,
    point: Point,
    labels: [usize; 2],
}

fn compatible(old: Region, r: Region) -> bool {
    let ratio = r.area / old.area;
    (0.47..=2.1).contains(&ratio)
        && ((r.major * old.minor) / (r.minor * old.major)).ln().abs() < 0.49
        && (r.fullness / old.fullness).ln().abs() < 0.20
}

fn unique_two(history: &History, frame: &Frame) -> Option<[usize; 2]> {
    let old = history.region;
    if history.missed != 0 || old.area < 16.0 {
        return None;
    }
    let mut choices = frame
        .regions
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, r)| compatible(old, **r))
        .map(|(i, _)| i);
    let pair = [choices.next()?, choices.next()?];
    choices.next().is_none().then_some(pair)
}

#[derive(Clone, Copy)]
struct Pair<'a> {
    old: [Prior<'a>; 2],
    labels: [usize; 2],
    new: [Region; 2],
    span: f32,
}

impl<'a> Pair<'a> {
    fn try_new(a: Prior<'a>, b: Prior<'a>, frame: &Frame) -> Option<Self> {
        let mut labels = a.labels;
        let [x, y] = [a.history.region, b.history.region];
        let before = y.center - x.center;
        let len = before.length();
        if len < 1.5 * x.area.max(y.area).sqrt() || !compatible(x, y) || !compatible(y, x) {
            return None;
        }
        let delta = frame.regions[labels[1]].center - frame.regions[labels[0]].center;
        let dist = delta.length();
        let dot = delta.0 * before.0 + delta.1 * before.1;
        // No rotations close to exchanging the two sides or large jumps.
        if !(0.66..=1.52).contains(&(dist / len)) || dot.abs() < 0.89 * dist * len {
            return None;
        }
        if dot < 0. {
            labels.swap(0, 1);
        }
        let new = labels.map(|n| frame.regions[n]);
        let span = len.min(dist);
        let area_ratio = (new[0].area + new[1].area) / (x.area + y.area);
        if !(0.67..=1.5).contains(&area_ratio) || dist < 1.5 * new[0].area.max(new[1].area).sqrt() {
            return None;
        }
        let old = [a, b];
        for (pin, region) in old.iter().zip(new) {
            let flight = region.center - pin.history.region.center;
            if flight.length() > 1.17 * span {
                return None;
            }
        }
        Some(Self {
            old,
            labels,
            new,
            span,
        })
    }

    fn supports(&self, other: &Self) -> bool {
        // The second observation must have a separate shape and distinct
        // targets, preventing two marks in the same region from voting twice.
        if self.labels.iter().any(|label| other.labels.contains(label)) {
            return false;
        }
        let different = |a: Region, b: Region| (a.area / b.area).ln().abs() > 0.42;
        let near = self.span.min(other.span) * 0.25;
        [false, true].into_iter().any(|flip| {
            (0..2).all(|i| {
                let j = if flip { 1 - i } else { i };
                let a = self.old[i].history.region;
                let b = other.old[j].history.region;
                let from = a.center - b.center;
                let to = self.new[i].center - other.new[j].center;
                different(a, b)
                    && different(self.new[i], other.new[j])
                    && from.length() < near
                    && to.length() < near
                    && (from - to).length() < near * 0.84
            })
        })
    }
}

pub(in super::super) fn supported(pins: &BTreeMap<u32, Pin>, frame: &Frame) -> Vec<Option<Match>> {
    if pins.len() < 4 || pins.len() > 64 || frame.regions.len() > 1024 {
        return Vec::new();
    }
    let marks: Vec<_> = pins
        .values()
        .enumerate()
        .filter_map(|(index, pin)| {
            let history = pin.history.as_ref()?;
            let labels = unique_two(history, frame)?;
            Some(Prior {
                index,
                history,
                point: pin.point,
                labels,
            })
        })
        .collect();
    if marks.len() < 4 {
        return Vec::new();
    }
    let mut pairs = Vec::new();
    for &a in &marks {
        let mut peers = marks.iter().filter(|p| p.labels == a.labels);
        if peers.next().is_none_or(|p| p.index != a.index) {
            continue;
        }
        let Some(&b) = peers.next() else { continue };
        if peers.next().is_none()
            && let Some(pair) = Pair::try_new(a, b, frame)
        {
            pairs.push(pair);
        }
    }
    let mut votes: Vec<_> = (0..pins.len()).map(|_| None).collect();
    for pair in &pairs {
        let count = pairs.iter().filter(|other| pair.supports(other)).count();
        if count == 0 {
            continue;
        }
        for (i, p) in pair.old.iter().enumerate() {
            let r = pair.new[i];
            let label = pair.labels[i];
            let (local, turn) =
                p.history
                    .agreement(frame, label, (r.area / p.history.region.area).sqrt());
            if local >= 0.26 || (count >= 2 && local >= 0.12) {
                votes[p.index] = Some(Match {
                    label,
                    point: p.history.carry(p.point, r, turn),
                    score: 0.56 + local * 0.19,
                });
            }
        }
    }
    votes
}
