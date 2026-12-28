//! Global stroke assignment from relative placement and normalized path
//! samples. The assignment is one-to-one even when several lines converge.
use super::{MAX_OFFSET, Pair, strokes};
use crate::anim::motion;
use crate::brush::{self, SAME};
use crate::doc;
use crate::vector::{self, Line};
use sue_core::{Arena, EntityId};
use sue_model::brush::param;
use sue_model::{AttributeData, Domain, Geometry, PrimKind, picture};

const MAX_STROKES: usize = 256;
const MAX_POINTS: usize = 131_072;
const STEPS: usize = 16;
const INCOMPATIBLE: f64 = 1_000_000.;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lookup {
    pub ids: [EntityId; 2],
    revision: [u64; 2],
    offset: [[f32; 2]; 2],
    pub paths: [Vec<Path>; 2],
    choices: Vec<Vec<Choice>>,
    pub bounds: [f32; 4],
    pub geometry_bytes: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Path {
    /// Arc length fractions refer to the original samples, not a private drawing.
    pub arcs: Vec<f32>,
    pub dot: bool,
    pub closed: bool,
}

impl Path {
    fn new(line: &Line) -> Self {
        let mut arcs = vector::arcs(&line.samples);
        let length = arcs.last().copied().unwrap_or(0.);
        let dot = length < 0.0001;
        let closed = !dot && line.samples[0].at == line.samples[line.samples.len() - 1].at;
        if !dot {
            for arc in &mut arcs {
                *arc /= length;
            }
            // Several recorded pen packets can occupy the same point at
            // landing or lift. Give a dwell a small parameter interval so
            // merging the two lists of knots preserves its pressure changes.
            let mut i = 0;
            while i + 1 < arcs.len() {
                let mut j = i + 1;
                while j < arcs.len() && arcs[j] == arcs[i] {
                    j += 1;
                }
                if j > i + 1 {
                    let u = arcs[i];
                    let n = (j - i - 1) as f32;
                    let room = if j == arcs.len() {
                        u - arcs[i - 1]
                    } else {
                        arcs[j] - u
                    };
                    let step = (room * 0.5 / n).min(4. * f32::EPSILON);
                    let end = j == arcs.len();
                    for (k, arc) in arcs[i..j].iter_mut().enumerate() {
                        *arc = u + (k as f32 - if end { n } else { 0. }) * step;
                    }
                }
                i = j;
            }
        }
        Self { arcs, dot, closed }
    }

    /// Adjacent sample indices and interpolation fraction.
    pub fn segment(&self, u: f32) -> (usize, usize, f32) {
        let last = self.arcs.len() - 1;
        if u <= 0. || last == 0 {
            return (0, 0, 0.);
        }
        if u >= 1. {
            return (last, last, 0.);
        }
        if self.dot {
            return (0, last, u);
        }
        let b = self.arcs.partition_point(|&v| v < u);
        let a = b - 1;
        (a, b, (u - self.arcs[a]) / (self.arcs[b] - self.arcs[a]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Choice {
    reverse: bool,
    shifts: [u8; 2],
    allowed: bool,
}

/// Where the last path starts and which way it runs. A closed contour
/// may start at any seam. An open stroke has two distinct ends.
#[derive(Clone, Copy)]
pub(super) struct Direction {
    pub reverse: bool,
    pub seam: f32,
}

impl Direction {
    pub fn original(self, u: f32) -> f32 {
        if self.seam == 0. {
            if self.reverse { 1. - u } else { u }
        } else {
            (self.seam + if self.reverse { -u } else { u }).rem_euclid(1.)
        }
    }

    pub fn oriented(self, u: f32) -> f32 {
        if self.seam == 0. || self.reverse {
            self.original(u)
        } else {
            (u - self.seam).rem_euclid(1.)
        }
    }
}

fn eligible(arena: &Arena, id: EntityId) -> Result<(&Geometry, [f32; 2], u64), String> {
    let unsupported = || tr!("between-vector-unsupported");
    let entity = arena.get_by_id(id).map_err(|_| unsupported())?;
    let geometry = entity.ext::<Geometry>().ok_or_else(unsupported)?;
    let mut style = picture::LayerStyle::of(entity);
    let offset = std::mem::take(&mut style.offset).map(|n| n as f32);
    if !vector::is_vector(arena, id)
        || style != picture::LayerStyle::default()
        || !offset.iter().all(|v| v.abs() <= MAX_OFFSET)
        || doc::raster(arena, id).is_none()
        || doc::mask_of(arena, id).is_some()
        || !crate::effects::Effects::of(entity, 72.).is_plain()
        || motion::keyframes_on(entity)
        || crate::three::world::owner(arena, id).is_some()
        || geometry
            .prims()
            .iter()
            .any(|p| p.kind != PrimKind::Polyline)
    {
        return Err(unsupported());
    }
    if geometry.prims().is_empty() {
        return Err(tr!("between-vector-count"));
    }
    let points = geometry.count(Domain::Vertex);
    if geometry.prims().len() > MAX_STROKES
        || geometry.points().len() > MAX_POINTS
        || points > MAX_POINTS
    {
        return Err(tr!("between-vector-budget"));
    }
    let mut text_bytes = 0_u64;
    for (_, name, data) in geometry.attributes() {
        if let AttributeData::Text(values) = data {
            if name == "copies" && values.iter().any(|v| v.len() > 256) {
                return Err(unsupported());
            }
            text_bytes += values.iter().map(|s| s.len() as u64).sum::<u64>();
        }
    }
    if text_bytes > 8 * 1024 * 1024 {
        return Err(tr!("between-vector-budget"));
    }
    Ok((
        geometry,
        offset,
        text_bytes + 96 * points as u64 + 4096 * geometry.prims().len() as u64,
    ))
}

fn valid(line: &Line) -> bool {
    let tip = line.tip;
    let unit = |v: f32| (0.0..=1.0).contains(&v);
    let diameter = |v: f32| (0.01..=1024.).contains(&v);
    if line.samples.is_empty()
        || line.copies.iter().any(|&copy| copy != SAME)
        || !diameter(tip.size)
        || !unit(tip.opacity)
        || !unit(tip.hardness)
        || !unit(tip.flow)
        || !(0.0..=256.).contains(&tip.scatter)
        || !tip.spacing.is_finite()
        || tip.eraser
        || ![tip.taper_start, tip.taper_end]
            .iter()
            .all(|v| (0.0..=MAX_OFFSET).contains(v))
        || !line.colors.iter().flatten().copied().all(unit)
        || line.finish.correction > 10
        || line
            .finish
            .flick
            .is_some_and(|f| !f.iter().all(|v| v.is_finite()))
        || !line.samples.iter().all(|s| {
            s.at.iter().all(|v| v.abs() <= 2. * MAX_OFFSET)
                && unit(s.pressure)
                && unit(s.speed)
                && unit(s.tilt)
                && unit(s.alpha)
                && s.lean.iter().all(|v| v.abs() <= 1.)
                && (0.0..=64.).contains(&s.width)
        })
    {
        return false;
    }
    let Some(engine) = &line.engine else {
        return tip.shape == 0 || brush::shape(tip.shape).is_some();
    };
    engine.brush.as_ref().is_some_and(|brush| {
        !brush.preset.erase
            && diameter(brush.preset.value(param::SIZE).unwrap_or(tip.size))
            && [brush.preset.taper.start, brush.preset.taper.end]
                .iter()
                .all(|v| (0.0..=MAX_OFFSET).contains(v))
            && brush.preset.params.values().all(|v| v.is_finite())
    }) && (0.0001..=1024.).contains(&engine.scale)
        && engine.pen.len() == line.samples.len()
        && engine.pen.iter().all(|p| {
            (0.0..=600.).contains(&p.time)
                && p.pressure.is_none_or(unit)
                && p.tilt.is_none_or(|v| v.iter().all(|n| n.abs() <= 1.))
                && p.twist.is_none_or(|n| n.abs() <= 360.)
        })
        && engine.pen.windows(2).all(|ab| ab[0].time <= ab[1].time)
}

fn read(arena: &Arena, id: EntityId) -> Result<(Vec<Line>, [f32; 2], u64), String> {
    let (geometry, offset, bytes) = eligible(arena, id)?;
    let mut lines = vector::lines(geometry);
    if !vector::can_replay(&lines) || !lines.iter().all(valid) {
        return Err(tr!("between-vector-unsupported"));
    }
    if offset != [0.; 2] {
        vector::transform::rebase(&mut lines, offset.map(|v| -(v as i64)));
    }
    strokes::check_extent(&lines)?;
    Ok((lines, offset, bytes))
}

impl Lookup {
    pub fn new(arena: &Arena, ids: [EntityId; 2]) -> Result<(Self, Vec<Pair>), String> {
        let (a, ao, ab) = read(arena, ids[0])?;
        let (b, bo, bb) = read(arena, ids[1])?;
        if a.len() != b.len() {
            return Err(tr!("between-vector-count"));
        }
        let picked: Vec<_> = (0..a.len()).collect();
        let area = |lines: &[Line]| {
            vector::transform::ink_bounds(lines, &picked)
                .ok_or_else(|| tr!("between-vector-unsupported"))
        };
        let (left, right) = (area(&a)?, area(&b)?);
        let bounds = [
            left[0].min(right[0]),
            left[1].min(right[1]),
            left[2].max(right[2]),
            left[3].max(right[3]),
        ];
        let paths = [&a, &b].map(|drawing| drawing.iter().map(Path::new).collect::<Vec<_>>());
        let first = descriptors(&a, &paths[0], left);
        let last = descriptors(&b, &paths[1], right);
        let mut choices = Vec::with_capacity(a.len());
        let mut costs = Vec::with_capacity(a.len());
        for line in &first {
            let (row, score): (Vec<_>, Vec<f64>) =
                last.iter().map(|other| line.compare(other)).unzip();
            if !score.iter().all(|v| v.is_finite()) {
                return Err(tr!("between-vector-unsupported"));
            }
            choices.push(row);
            costs.push(score);
        }
        let lookup = Self {
            ids,
            revision: ids.map(|id| arena.get_by_id(id).map_or(0, |e| e.revision())),
            offset: [ao, bo],
            paths,
            choices,
            bounds,
            geometry_bytes: ab + bb,
        };
        let mut pairs = assignment(&costs)
            .into_iter()
            .enumerate()
            .map(|(i, j)| lookup.pair(i, j).ok_or_else(|| tr!("between-vector-count")))
            .collect::<Result<Vec<_>, _>>()?;
        for pair in &mut pairs {
            let (from, to) = (pair.from, pair.to);
            strokes::corners(&lookup, pair, &a[from], &b[to]);
        }
        Ok((lookup, pairs))
    }

    pub fn current(&self, arena: &Arena) -> bool {
        self.ids
            .iter()
            .zip(self.revision)
            .all(|(&id, r)| arena.get_by_id(id).is_ok_and(|e| e.revision() == r))
    }

    pub fn lines(&self, arena: &Arena) -> Result<[Vec<Line>; 2], String> {
        Ok([read(arena, self.ids[0])?.0, read(arena, self.ids[1])?.0])
    }

    pub fn pair(&self, from: usize, to: usize) -> Option<Pair> {
        let choice = self.choices.get(from)?.get(to)?;
        choice.allowed.then_some(Pair {
            from,
            to,
            reverse: choice.reverse,
            anchors: Vec::new(),
        })
    }

    pub fn check_pairs(&self, pairs: &[Pair]) -> Result<(), String> {
        let mut used = vec![false; self.choices.len()];
        if pairs.len() != used.len() {
            return Err(tr!("between-vector-pairs"));
        }
        for (i, pair) in pairs.iter().enumerate() {
            if pair.from != i || self.pair(i, pair.to).is_none() || used[pair.to] {
                return Err(tr!("between-vector-pairs"));
            }
            used[pair.to] = true;
            strokes::validate(pair, &self.paths[0][i], &self.paths[1][pair.to])?;
        }
        Ok(())
    }

    pub fn direction(&self, pair: &Pair) -> Direction {
        let shift = self.choices[pair.from][pair.to].shifts[usize::from(pair.reverse)];
        Direction {
            reverse: pair.reverse,
            seam: f32::from(shift) / STEPS as f32,
        }
    }

    pub fn point(&self, arena: &Arena, pair: &Pair, last: bool, u: f32) -> Option<[f32; 2]> {
        if !(0.0..=1.0).contains(&u) || !self.choices.get(pair.from)?.get(pair.to)?.allowed {
            return None;
        }
        let side = usize::from(last);
        let entity = arena.get_by_id(self.ids[side]).ok()?;
        if entity.revision() != self.revision[side] {
            return None;
        }
        let geometry = entity.ext::<Geometry>()?;
        let (i, u) = if last {
            (pair.to, self.direction(pair).original(u))
        } else {
            (pair.from, u)
        };
        let ids = geometry.prim_points(geometry.prims().get(i)?);
        let (a, b, t) = self.paths[side][i].segment(u);
        let pos = |n: usize| geometry.points()[ids[n] as usize];
        let (l, r) = (pos(a), pos(b));
        Some([0, 1].map(|axis| {
            self.offset[side][axis] + l[axis] as f32 + (r[axis] as f32 - l[axis] as f32) * t
        }))
    }
}

struct Descriptor {
    position: [f32; 2],
    shape: [[f32; 2]; STEPS + 1],
    length: f32,
    color: [f32; 3],
    recorded: bool,
    dot: bool,
    closed: bool,
}

fn descriptors(lines: &[Line], paths: &[Path], [l, t, r, b]: [f32; 4]) -> Vec<Descriptor> {
    let center = [(l + r) * 0.5, (t + b) * 0.5];
    let scale = (r - l).hypot(b - t).max(1.);
    lines
        .iter()
        .zip(paths)
        .map(|(line, path)| {
            let points: [[f32; 2]; STEPS + 1] = std::array::from_fn(|i| {
                let (a, b, f) = path.segment(i as f32 / STEPS as f32);
                let (p, q) = (line.samples[a].at, line.samples[b].at);
                [0, 1].map(|axis| p[axis] + (q[axis] - p[axis]) * f)
            });
            let count = if path.closed { STEPS } else { STEPS + 1 };
            let mean =
                [0, 1].map(|i| points[..count].iter().map(|p| p[i]).sum::<f32>() / count as f32);
            let length = points
                .windows(2)
                .map(|p| (p[0][0] - p[1][0]).hypot(p[0][1] - p[1][1]))
                .sum::<f32>();
            Descriptor {
                position: [0, 1].map(|i| (mean[i] - center[i]) / scale),
                shape: points.map(|p| [0, 1].map(|i| (p[i] - mean[i]) / length.max(1.))),
                length: length / scale,
                color: line.colors[0],
                recorded: line.engine.is_some(),
                dot: path.dot,
                closed: path.closed,
            }
        })
        .collect()
}

impl Descriptor {
    fn compare(&self, other: &Self) -> (Choice, f64) {
        let mut choice = Choice {
            reverse: false,
            shifts: [0; 2],
            allowed: self.dot == other.dot && self.recorded == other.recorded,
        };
        if !choice.allowed {
            return (choice, INCOMPATIBLE);
        }
        let squared = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
        let closed = self.closed && other.closed;
        let count = if closed { STEPS } else { STEPS + 1 };
        let mut best = [f32::INFINITY; 2];
        for (direction, score) in best.iter_mut().enumerate() {
            for start in 0..if closed { STEPS } else { 1 } {
                let mut error = 0.;
                for i in 0..count {
                    let j = if direction == 1 { STEPS - i } else { i };
                    error += squared(self.shape[i], other.shape[(j + start) % count]);
                }
                if error < *score {
                    *score = error;
                    choice.shifts[direction] = start as u8;
                }
            }
        }
        choice.reverse = best[1] < best[0];
        let shape = best[0].min(best[1]) / count as f32;
        let placement = squared(self.position, other.position);
        let length = (self.length - other.length) / (self.length + other.length).max(0.01);
        let color = self
            .color
            .iter()
            .zip(other.color)
            .map(|(&a, b)| (a - b).powi(2))
            .sum::<f32>();
        let open_close = if self.closed == other.closed { 0. } else { 0.1 };
        (
            choice,
            f64::from(placement + 3. * shape + 0.4 * length * length + 0.15 * color + open_close),
        )
    }
}

#[test]
fn assignment_chooses_a_global_minimum_and_breaks_ties_in_drawing_order() {
    assert_eq!(assignment(&[vec![1., 2.], vec![1.1, 9.]]), vec![1, 0]);
    assert_eq!(assignment(&[vec![0., 0.], vec![0., 0.]]), vec![0, 1]);
}

/// Minimum-cost assignment by shortest augmenting paths (Hungarian method).
/// Potentials and the temporary unmatched column use an extra zero slot.
/// Equal-cost candidates are visited in drawing order.
fn assignment(cost: &[Vec<f64>]) -> Vec<usize> {
    let n = cost.len();
    let mut rows = vec![0usize; n + 1];
    let mut previous = vec![0usize; n + 1];
    let mut row_price = vec![0.; n + 1];
    let mut col_price = vec![0.; n + 1];
    for row in 1..=n {
        rows[0] = row;
        let mut seen = vec![false; n + 1];
        let mut distance = vec![f64::INFINITY; n + 1];
        let mut col = 0;
        loop {
            seen[col] = true;
            let i = rows[col];
            let mut next = 0;
            let mut delta = f64::INFINITY;
            for j in 1..=n {
                if seen[j] {
                    continue;
                }
                let d = cost[i - 1][j - 1] - row_price[i] - col_price[j];
                if d < distance[j] {
                    distance[j] = d;
                    previous[j] = col;
                }
                if distance[j] < delta {
                    delta = distance[j];
                    next = j;
                }
            }
            for j in 0..=n {
                if seen[j] {
                    row_price[rows[j]] += delta;
                    col_price[j] -= delta;
                } else {
                    distance[j] -= delta;
                }
            }
            col = next;
            if rows[col] == 0 {
                break;
            }
        }
        while col != 0 {
            let prev = previous[col];
            rows[col] = rows[prev];
            col = prev;
        }
    }
    let mut result = vec![0; n];
    for j in 1..=n {
        result[rows[j] - 1] = j - 1;
    }
    result
}
