//! The tools that change vector lines, on the lines as the layer keeps
//! them: each finds the lines near the pointer by where they lie, reads
//! those alone, and gives back the layer's lines with just the ones it
//! changed replaced. They do what the functions of the same names in
//! [`super`] and [`crate::correct`] do on a list of all the lines.

use std::ops::Range;

use sue_model::Geometry;

use super::index::{Box4, around, near};
use super::store::reread;
use super::{
    Erase, Line, Restyle, arcs, changed, crossings, distance, left_of, line_near, some, touch,
};
use crate::correct::{self, Widen};

/// The box of one point.
const fn point([x, y]: [f32; 2]) -> Box4 {
    [x, y, x, y]
}

/// The lines at `places` made what `make` gives for each: other lines in
/// its place, or none, or `None` to leave it. `None` when all are left.
fn each(
    geometry: &Geometry,
    places: &[usize],
    mut make: impl FnMut(usize, Line) -> Option<Vec<Line>>,
) -> Option<Geometry> {
    let changes: Vec<(Range<usize>, Vec<Line>)> = some(geometry, places)
        .into_iter()
        .filter_map(|(at, line)| Some((at..at + 1, make(at, line)?)))
        .collect();
    (!changes.is_empty()).then(|| changed(geometry, &changes))
}

/// The lines after the eraser, `radius` wide, touched `at`; `None` when
/// it touched none.
#[must_use]
pub fn erase(geometry: &Geometry, at: [f32; 2], radius: f32, mode: Erase) -> Option<Geometry> {
    let places = near(geometry, point(at), radius, 0.25);
    each(geometry, &places, |index, line| {
        if line.samples.is_empty() {
            return None;
        }
        let arcs = arcs(&line.samples);
        let reach = radius + line.tip.size * 0.25;
        let hit = touch(&line.samples, &arcs, at, reach)?;
        let crossed = || {
            let path = around(line.samples.iter().map(|sample| sample.at));
            let mut over = near(geometry, path, 0.0, 0.0);
            over.retain(|other| *other != index);
            some(geometry, &over)
                .iter()
                .flat_map(|(_, other)| crossings(&line.samples, &arcs, &other.samples))
                .collect()
        };
        Some(left_of(&line, &arcs, hit, at, reach, mode, crossed))
    })
}

/// The line `line` with an end that lands within `reach` of an end of a
/// line kept, or of its own other end, put there ([`super::snap_ends`]).
pub fn snap_ends(line: &mut Line, geometry: &Geometry, reach: f32) -> bool {
    let (Some(first), Some(last)) = (line.samples.first(), line.samples.last()) else {
        return false;
    };
    let mut places = near(geometry, point(first.at), reach, 0.0);
    places.extend(near(geometry, point(last.at), reach, 0.0));
    places.sort_unstable();
    places.dedup();
    let others: Vec<Line> = some(geometry, &places)
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    super::snap_ends(line, &others, reach)
}

/// The lines at `picked` changed by `make`, which gives as many lines as
/// it is given, in order.
#[must_use]
pub fn remade(
    geometry: &Geometry,
    picked: &[usize],
    make: impl FnOnce(&[Line]) -> Vec<Line>,
) -> Geometry {
    let (places, lines) = read(geometry, picked);
    let changes: Vec<_> = places
        .into_iter()
        .zip(make(&lines).into_iter().zip(&lines))
        .filter(|(_, (after, before))| after != *before)
        .map(|(at, (after, _))| (at..at + 1, vec![after]))
        .collect();
    if changes.is_empty() {
        return geometry.clone();
    }
    changed(geometry, &changes)
}

/// The lines without the ones at `picked`.
#[must_use]
pub fn without(geometry: &Geometry, picked: &[usize]) -> Geometry {
    let end = super::count(geometry);
    let mut places: Vec<usize> = picked.iter().copied().filter(|at| *at < end).collect();
    places.sort_unstable();
    places.dedup();
    let changes: Vec<(Range<usize>, Vec<Line>)> = places
        .chunk_by(|a, b| a + 1 == *b)
        .map(|run| (run[0]..run[0] + run.len(), Vec::new()))
        .collect();
    if changes.is_empty() {
        return geometry.clone();
    }
    changed(geometry, &changes)
}

/// The lines at `picked`, in the layer's order, and their places.
fn read(geometry: &Geometry, picked: &[usize]) -> (Vec<usize>, Vec<Line>) {
    let mut places = picked.to_vec();
    places.sort_unstable();
    places.dedup();
    some(geometry, &places).into_iter().unzip()
}

/// The lines at `picked` moved by `by`.
#[must_use]
pub fn moved(geometry: &Geometry, picked: &[usize], by: [f32; 2]) -> Geometry {
    remade(geometry, picked, |lines| {
        super::moved(lines, &all(lines), by)
    })
}

fn all(lines: &[Line]) -> Vec<usize> {
    (0..lines.len()).collect()
}

/// The lines at `picked` taken from the box `from` to the corners `to`
/// ([`super::transformed`]).
#[must_use]
pub fn transformed(
    geometry: &Geometry,
    picked: &[usize],
    from: [f32; 4],
    to: &[[f32; 2]; 4],
    thicken: bool,
) -> Geometry {
    remade(geometry, picked, |lines| {
        super::transformed(lines, &all(lines), from, to, thicken)
    })
}

/// The lines at `picked` as `restyle` asks ([`super::restyled`]).
#[must_use]
pub fn restyled(geometry: &Geometry, picked: &[usize], restyle: &Restyle) -> Geometry {
    if !restyle.input_only() {
        return remade(geometry, picked, |lines| {
            super::restyled(lines, &all(lines), restyle)
        });
    }
    // How recorded input is read, and nothing else of the lines.
    let (places, lines) = read(geometry, picked);
    let after = super::restyled(&lines, &all(&lines), restyle);
    let changes: Vec<_> = places
        .into_iter()
        .zip(after.into_iter().zip(&lines))
        .filter(|(_, (after, before))| after.engine != before.engine)
        .map(|(at, (after, _))| (at, after))
        .collect();
    if changes.is_empty() {
        return geometry.clone();
    }
    reread(geometry, &changes)
}

/// The lines mostly inside the loop `path` ([`super::in_loop`]).
#[must_use]
pub fn in_loop(geometry: &Geometry, path: &[[f32; 2]]) -> Vec<usize> {
    let rect = around(path.iter().copied());
    let places = near(geometry, rect, 0.0, 0.0);
    let lines: Vec<Line> = some(geometry, &places)
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    super::in_loop(&lines, path)
        .into_iter()
        .map(|at| places[at])
        .collect()
}

/// The control point within `reach` of `at`, nearest: its line and
/// sample ([`correct::control_at`]).
#[must_use]
pub fn control_at(geometry: &Geometry, at: [f32; 2], reach: f32) -> Option<(usize, usize)> {
    let places = near(geometry, point(at), reach, 0.0);
    let lines: Vec<Line> = some(geometry, &places)
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    correct::control_at(&lines, at, reach).map(|(line, index)| (places[line], index))
}

/// Split line: line `at` becomes two at `along` ([`correct::split`]).
#[must_use]
pub fn split(geometry: &Geometry, at: usize, along: f32) -> Option<Geometry> {
    each(geometry, &[at], |_, line| {
        let mut lines = vec![line];
        correct::split(&mut lines, 0, along).then_some(lines)
    })
}

/// The box around the points of a pointer's way, and none for no way.
fn along(points: &[[f32; 2]]) -> Option<Box4> {
    (!points.is_empty()).then(|| around(points.iter().copied()))
}

/// Simplify vector line at each of `points` in turn
/// ([`correct::simplify`]).
#[must_use]
pub fn simplify(
    geometry: &Geometry,
    points: &[[f32; 2]],
    radius: f32,
    level: u32,
    short: bool,
) -> Option<Geometry> {
    let places = near(geometry, along(points)?, radius, 0.25);
    each(geometry, &places, |_, line| {
        let mut lines = vec![line];
        let mut did = false;
        for at in points {
            did |= correct::simplify(&mut lines, *at, radius, level, short);
        }
        did.then_some(lines)
    })
}

/// Connect vector lines at each of `points` in turn
/// ([`correct::connect`]).
#[must_use]
pub fn connect(geometry: &Geometry, points: &[[f32; 2]], radius: f32) -> Option<Geometry> {
    let mut out: Option<Geometry> = None;
    for at in points {
        let now = out.as_ref().unwrap_or(geometry);
        let mut places = near(now, point(*at), radius, 0.25);
        let mut lines: Vec<Line> = some(now, &places)
            .into_iter()
            .map(|(_, line)| line)
            .collect();
        let Some((first, second)) = correct::connected(&mut lines, *at, radius) else {
            continue;
        };
        let gone = places.remove(second);
        let kept = places[first];
        let mut changes = vec![
            (kept..kept + 1, vec![lines.swap_remove(first)]),
            (gone..gone + 1, Vec::new()),
        ];
        changes.sort_by_key(|(range, _)| range.start);
        out = Some(changed(now, &changes));
    }
    out
}

/// Adjust line width at each of `points` in turn
/// ([`correct::adjust_width`]).
#[must_use]
pub fn adjust_width(
    geometry: &Geometry,
    points: &[[f32; 2]],
    radius: f32,
    mode: Widen,
    amount: f32,
    mut whole: Option<&mut Vec<usize>>,
) -> Option<Geometry> {
    let places = near(geometry, along(points)?, radius, 0.25);
    each(geometry, &places, |index, line| {
        let mut lines = [line];
        let mut did = false;
        for at in points {
            // The line alone is the first of its list.
            let mut done = whole
                .as_deref()
                .map(|done| done.iter().filter(|at| **at == index).map(|_| 0).collect());
            did |= correct::adjust_width(&mut lines, *at, radius, mode, amount, done.as_mut());
            if let (Some(done), Some(whole)) = (done, whole.as_deref_mut())
                && done.len() == 1
                && !whole.contains(&index)
            {
                whole.push(index);
            }
        }
        did.then(|| lines.into())
    })
}

/// Redraw vector line along `path` ([`correct::redraw`]).
#[must_use]
pub fn redraw(
    geometry: &Geometry,
    path: &[[f32; 2]],
    reach: f32,
    free_end: bool,
) -> Option<Geometry> {
    let (at, _) = line_near(geometry, *path.first()?, reach)?;
    each(geometry, &[at], |_, line| {
        let mut lines = [line];
        correct::redraw(&mut lines, path, reach, free_end).then(|| lines.into())
    })
}

/// Redraw vector line width along `path` ([`correct::redraw_width`]).
#[must_use]
pub fn redraw_width(geometry: &Geometry, path: &[([f32; 2], f32)], reach: f32) -> Option<Geometry> {
    let points: Vec<[f32; 2]> = path.iter().map(|(at, _)| *at).collect();
    let places = near(geometry, along(&points)?, reach, 0.0);
    each(geometry, &places, |_, line| {
        let mut lines = [line];
        correct::redraw_width(&mut lines, path, reach).then(|| lines.into())
    })
}

/// Line `at` changed by `change`; `None` when that says nothing changed.
#[must_use]
pub fn with(
    geometry: &Geometry,
    at: usize,
    change: impl FnOnce(&mut Line) -> bool,
) -> Option<Geometry> {
    let mut change = Some(change);
    each(geometry, &[at], |_, mut line| {
        change.take()?(&mut line).then(|| vec![line])
    })
}

/// End `index` of line `at` let go within `reach` of the line's other
/// end or of another line's: it goes onto it ([`super::snap_end`]).
#[must_use]
pub fn join_end(geometry: &Geometry, at: usize, index: usize, reach: f32) -> Option<Geometry> {
    let line = super::line(geometry, at)?;
    if index != 0 && index + 1 != line.samples.len() {
        return None;
    }
    let end = line.samples.get(index)?.at;
    let mut places = near(geometry, point(end), reach, 0.0);
    places.retain(|other| *other != at);
    let others: Vec<Line> = some(geometry, &places)
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    with(geometry, at, |line| {
        super::snap_end(line, index != 0, &others, reach, true)
    })
}

/// Connect lines: each end of line `at` within `reach` of another line's
/// end goes onto it and the two become one line. `None` when none did.
#[must_use]
pub fn connect_ends(geometry: &Geometry, at: usize, reach: f32) -> Option<Geometry> {
    let mut out: Option<Geometry> = None;
    let mut ends = Vec::new();
    for at_start in [true, false] {
        let now = out.as_ref().unwrap_or(geometry);
        let count = super::line(now, at).map_or(0, |line| line.samples.len());
        if count == 0 {
            break;
        }
        let index = if at_start { 0 } else { count - 1 };
        let Some(next) = join_end(now, at, index, reach) else {
            continue;
        };
        if let Some(line) = super::line(&next, at) {
            let end = line.samples[index].at;
            // Onto its own other end closes the line: nothing to join.
            if distance(end, line.samples[count - 1 - index].at) > 0.5 {
                ends.push(end);
            }
        }
        out = Some(next);
    }
    let joined = connect(out.as_ref().unwrap_or(geometry), &ends, 0.5);
    joined.or(out)
}
