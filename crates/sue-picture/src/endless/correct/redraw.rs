//! Redraw vector line: a stretch of a line goes where the pen went over
//! it, as wide and strong along the way as it was.

use std::sync::Arc;

use super::bend::{Loose, Open, smoothed};
use super::{apart, knot_at, line_near, smooth};
use crate::endless::brush::{Before, Brushed, Pen, Spot};
use crate::endless::cut::{Cut, Place, Sight, fine, nearest, stretch};
use crate::endless::fit::fitted_pens;
use crate::endless::index::World;
use crate::endless::line::{Knot, Line};
use crate::endless::store;
use sue_core::EntityId;

/// The line of `layer` nearest to where `path` begins, if it is within
/// `within` units of it, goes along `path` from there to where that ends.
/// Beyond the line's own end, `path` leads it on. With `free` the line ends
/// where `path` does, whatever there was of it. `path` is calmed by
/// `calm` pixels before.
pub(super) fn redrawn(
    world: &World,
    layer: EntityId,
    sight: Sight<'_>,
    path: &[[f64; 2]],
    within: f64,
    (free, calm): (bool, f64),
) -> Cut {
    let (Some(&start), Some(&end)) = (path.first(), path.last()) else {
        return Cut::default();
    };
    let long: f64 = path.windows(2).map(|pair| apart(pair[0], pair[1])).sum();
    if long < sight.pixel * 2.0 {
        return Cut::default();
    }
    let mut cut = Cut::default();
    let Some((parts, from)) = line_near(world, layer, sight, start, within, &mut cut) else {
        return cut;
    };
    let Some(open) = Open::new(&parts, sight) else {
        return Cut::default();
    };
    let last = Place {
        part: parts.len() - 1,
        along: (parts[parts.len() - 1].1.knots.len() / 2) as f64,
    };
    let first = Place {
        part: 0,
        along: 0.0,
    };
    let at = |place: Place| knot_at(&parts, place, sight.cell).map(|knot| knot.at);
    let met = nearest(&parts, sight, end)
        .filter(|place| at(*place).is_some_and(|at| apart(at, end) <= within));
    // Past the line: to the end it heads for.
    let to = met.unwrap_or_else(|| {
        let away = |place| at(place).map_or(f64::INFINITY, |at| apart(at, end));
        if away(last) < away(first) {
            last
        } else {
            first
        }
    });
    let forward = open.arc_of(from) <= open.arc_of(to);
    // Where the old line is left and where it goes on.
    let (lo, hi) = match (free, forward) {
        (false, true) => (Some(from), Some(to)),
        (false, false) => (Some(to), Some(from)),
        (true, true) => (Some(from), None),
        (true, false) => (None, Some(from)),
    };
    let mut spots = laid(path, sight.pixel, forward);
    if calm > 0.0 {
        smoothed(&mut spots, calm * 2.0, &|_| 1.0);
    }
    // It begins on the line, and ends on it where it came back to it.
    for (place, start) in [(lo, true), (hi, false)] {
        if let Some(on) = place.and_then(at) {
            drawn_to(&mut spots, on, start, within);
        }
    }
    let arcs = [
        lo.map_or(0.0, |place| open.arc_of(place)),
        hi.map_or_else(|| open.length(), |place| open.arc_of(place)),
    ];
    let whole = spots[spots.len() - 1].arc.max(1e-9);
    let on = lo.or(hi).map_or(0, |place| place.part);
    let (home, line) = &parts[on];
    let Some(map) = sight.cell.map(home) else {
        return Cut::default();
    };
    let like = open.values(
        spots
            .iter()
            .map(|s| arcs[0] + (arcs[1] - arcs[0]) * s.arc / whole),
    );
    let size = (sight.pixel * map.scale).min(1.0);
    let way: Vec<Spot> = (spots.iter().zip(like))
        .map(|(spot, (knot, pen))| {
            let mut knot = Knot {
                at: spot.knot.at,
                ..knot
            }
            .mapped(&map);
            knot.at = knot.at.map(|v| v / size);
            knot.radius /= size;
            (knot, pen)
        })
        .collect();
    let (knots, pens) = fitted_pens(&way);
    let knots = (knots.into_iter()).map(|knot| {
        fine(Knot {
            at: knot.at.map(|v| v * size),
            radius: knot.radius * size,
            ..knot
        })
    });
    let end = (line.knots.len() / 2) as f64;
    let head = lo.and_then(|place| stretch(line, 0.0, place.along));
    let tail = (hi.filter(|place| place.part == on)).and_then(|at| stretch(line, at.along, end));
    let goes_on = hi.is_some_and(|place| place.part > on)
        || hi.is_some() && line.brushed.as_ref().is_some_and(|brushed| brushed.goes_on);
    let new = along(
        line,
        head.as_ref(),
        (knots.collect(), pens),
        tail.as_ref(),
        goes_on,
    );
    cut.left.push(store::settled(home, new));
    // What is left of the part it comes back to.
    if let Some(place) = hi.filter(|place| place.part > on) {
        let (home, line) = &parts[place.part];
        let end = (line.knots.len() / 2) as f64;
        if let Some(rest) = stretch(line, place.along, end) {
            cut.left.push(store::settled(home, rest));
        }
    }
    if !cut.left.iter().all(|(_, line)| line.is_whole()) {
        return Cut::default();
    }
    let from = lo.map_or(0, |place| place.part);
    let to = hi.map_or(parts.len() - 1, |place| place.part);
    cut.gone.extend(parts[from..=to].iter().cloned());
    cut
}

/// The places along `path`, a pixel apart, in the order of the line.
fn laid(path: &[[f64; 2]], pixel: f64, forward: bool) -> Vec<Loose> {
    let mut out: Vec<Loose> = Vec::new();
    let mut arc = 0.0;
    let count = path.len();
    for at in 0..count {
        let to = path[if forward { at } else { count - 1 - at }];
        let Some(last) = out.last().map(|spot| spot.knot.at) else {
            out.push(Loose::new(to, 0.0));
            continue;
        };
        let long = apart(last, to) / pixel;
        let steps = long.ceil().clamp(0.0, 8192.0) as u32;
        for step in 1..=steps {
            let t = f64::from(step) / f64::from(steps);
            let place = [0, 1].map(|axis| last[axis] + (to[axis] - last[axis]) * t);
            out.push(Loose::new(place, arc + long * t));
        }
        arc += long;
    }
    out
}

/// Leads the start of `spots`, or their end, to `on`, if that is within
/// `within` units.
fn drawn_to(spots: &mut [Loose], on: [f64; 2], start: bool, within: f64) {
    /// So many times as far along as it is off, it is where it was drawn.
    const SLOPE: f64 = 4.0;
    let (first, last) = (spots[0], spots[spots.len() - 1]);
    let end = if start { first } else { last };
    let by = [on[0] - end.knot.at[0], on[1] - end.knot.at[1]];
    let off = by[0].hypot(by[1]);
    let whole = last.arc - first.arc;
    if off > within || whole <= 0.0 {
        return;
    }
    let pixels = off * whole / length(spots).max(1e-9);
    let long = (pixels * SLOPE).clamp(1.0, (whole * 0.5).max(1.0));
    for spot in spots {
        let weight = smooth(1.0 - (spot.arc - end.arc).abs() / long);
        spot.go(by, weight);
    }
}

fn length(spots: &[Loose]) -> f64 {
    (spots.windows(2))
        .map(|pair| apart(pair[0].knot.at, pair[1].knot.at))
        .sum()
}

/// `line` along `head`, the way of `way` and `tail`.
fn along(
    line: &Line,
    head: Option<&Line>,
    (way, pens): (Vec<Knot>, Vec<Pen>),
    tail: Option<&Line>,
    goes_on: bool,
) -> Line {
    let mut knots: Vec<Knot> = Vec::new();
    let mut all: Vec<Pen> = Vec::new();
    let mut add = |more: &[Knot], pens: &dyn Fn(usize) -> Pen| {
        let skip = usize::from(!knots.is_empty());
        knots.extend(&more[skip..]);
        all.extend((skip..more.len() / 2 + 1).map(pens));
    };
    let of = |line: &Line, at: usize| {
        (line.brushed.as_ref()).map_or_else(Pen::default, |brushed| brushed.pens.at(at))
    };
    if let Some(head) = head {
        add(&head.knots, &|at| of(head, at));
    }
    add(&way, &|at| pens.get(at).copied().unwrap_or_default());
    if let Some(tail) = tail {
        add(&tail.knots, &|at| of(tail, at));
    }
    let brushed = line.brushed.as_ref().map(|brushed| {
        let before = if head.is_some() {
            brushed.before
        } else {
            Before::default()
        };
        Arc::new(Brushed {
            before,
            goes_on,
            ..brushed.along(&knots, &all)
        })
    });
    Line {
        knots,
        brushed,
        ..line.clone()
    }
}
