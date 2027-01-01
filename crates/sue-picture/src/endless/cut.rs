//! Cutting lines: what is left of one when the eraser takes away what lies
//! between two crossings of it.
//!
//! A line is cut exactly where it is crossed and the rest of it stays as it
//! was, curve by curve. What a brush did along the piece that goes is
//! counted, so its dabs and its grain stay in their places on the piece
//! after it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sue_core::{Arena, EntityId};

use super::brush::{Brushed, Pen, Pens, ended};
use super::cell::{Cell, Map};
use super::hit::is_touched;
use super::index::{Layer, World};
use super::line::{Knot, Line, Piece, along, halves, wider};
use super::pick::{Placed, replace_in};
use super::store;
use crate::doc::Edit;

/// How many times a curve is halved at most: from as large as they come
/// down to a pixel far further in.
const HALVES: u32 = 18;

/// A place on a stroke: on which of its parts, and how many curves from
/// that one's start.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub part: usize,
    pub along: f64,
}

/// What the eraser does to some lines.
#[derive(Debug, Default)]
pub struct Cut {
    /// The ones that do not stay as they are.
    pub gone: Vec<Placed>,
    /// What is left of them.
    pub left: Vec<(Cell, Line)>,
    /// It touched a filled shape, which has no line.
    pub filled: bool,
    /// It touched a line drawn so far out that its numbers are too coarse
    /// for it.
    pub far: bool,
}

/// How things are looked at: in units of `cell`, of which a pixel of the
/// screen has `pixel`.
#[derive(Clone, Copy)]
pub(super) struct Sight<'a> {
    pub cell: &'a Cell,
    pub pixel: f64,
}

/// An eraser at one place, and how far its work there is. Each line it
/// touches is looked at with all others as they were when it came there:
/// nothing may change before the work is done.
#[derive(Debug)]
pub struct Cutting {
    layer: EntityId,
    cell: Cell,
    at: [f64; 2],
    radius: f64,
    pixel: f64,
    /// The lines that may be under it, the ones still to be looked at, the
    /// first of them last.
    left: Vec<Placed>,
    /// The strokes of several parts that were looked at.
    done: HashSet<i64>,
    /// The last numbers given to what was cut from one line.
    given: HashMap<i64, i64>,
    cut: Cut,
}

impl Cutting {
    /// A round eraser of `radius` at `at` of `cell`, of whose units a
    /// pixel of the screen has `pixel`, over the lines of `layer`.
    #[must_use]
    pub fn new(
        world: &World,
        layer: EntityId,
        cell: &Cell,
        at: [f64; 2],
        [radius, pixel]: [f64; 2],
    ) -> Self {
        let mut left = world.near_tip(layer, cell, &[Knot::new(at, radius); 2]);
        left.reverse();
        Self {
            layer,
            cell: cell.clone(),
            at,
            radius,
            pixel,
            left,
            done: HashSet::new(),
            given: HashMap::new(),
            cut: Cut::default(),
        }
    }

    /// Looks at the next lines, one at least, until `late` says so; `true`
    /// when there is none left. `world` has to be as it was before.
    pub fn go_on(&mut self, world: &World, late: &dyn Fn() -> bool) -> bool {
        while let Some((home, line)) = self.left.pop() {
            self.look(world, home, line);
            if late() {
                break;
            }
        }
        self.left.is_empty()
    }

    /// What is to be done once there is no line left to look at.
    #[must_use]
    pub fn done(self) -> Cut {
        self.cut
    }

    fn look(&mut self, world: &World, home: Arc<Cell>, line: Arc<Line>) {
        if line.stroke().is_some_and(|all| self.done.contains(&all)) {
            return;
        }
        let tip = [Knot::new(self.at, self.radius); 2];
        if !is_touched(&home, &line, &self.cell, &tip) {
            return;
        }
        if line.kind.is_filled() {
            self.cut.filled = true;
            return;
        }
        self.done.extend(line.stroke());
        let parts = world.whole(self.layer, &home, &line);
        let sight = Sight {
            cell: &self.cell,
            pixel: self.pixel,
        };
        let Some(hit) = nearest(&parts, sight, self.at) else {
            return;
        };
        let Some(layer) = world.layer(self.layer) else {
            return;
        };
        let ends = [false, true].map(|ahead| crossing(layer, &parts, hit, ahead, sight));
        let beside = |order: i64, given: &HashMap<i64, i64>| {
            let room = order.div_euclid(Line::ROOM);
            let last = given.get(&room).copied().unwrap_or(order);
            layer.last_beside(order).max(last)
        };
        let first = beside(parts[0].1.order, &self.given);
        if let Some(last) = take_between(&parts, ends, sight, first, &mut self.cut) {
            self.given.insert(last.div_euclid(Line::ROOM), last);
        }
    }
}

impl World {
    /// What a round eraser of `radius` at `at` does to the lines of
    /// `layer` it touches: of each, what lies between the crossings with
    /// other lines on either side goes. All in units of `cell`, of which a
    /// pixel of the screen has `pixel`; what is smaller than one is not
    /// seen and crosses nothing. Filled shapes stay.
    #[must_use]
    pub fn cut_at(
        &self,
        layer: EntityId,
        cell: &Cell,
        at: [f64; 2],
        radius: f64,
        pixel: f64,
    ) -> Cut {
        let mut cutting = Cutting::new(self, layer, cell, at, [radius, pixel]);
        cutting.go_on(self, &|| false);
        cutting.done()
    }

    /// All parts of the line `line` of `layer` is one of, in their order,
    /// or that one alone.
    pub(super) fn whole(&self, layer: EntityId, home: &Arc<Cell>, line: &Arc<Line>) -> Vec<Placed> {
        match line.stroke() {
            Some(stroke) => self.parts(layer, stroke),
            None => vec![(Arc::clone(home), Arc::clone(line))],
        }
    }

    /// The parts of `stroke`, in their order.
    fn parts(&self, layer: EntityId, stroke: i64) -> Vec<Placed> {
        let mut parts = self
            .layer(layer)
            .and_then(|layer| layer.strokes.get(&stroke))
            .cloned()
            .unwrap_or_default();
        parts.sort_by_key(|(_, line)| line.order);
        parts
    }

    /// Takes the lines `gone` out of `layer` and lays `lines` down in it,
    /// with a look at nothing but the cells they are in. Hands back the
    /// entities that are different after it.
    #[must_use]
    pub fn exchange(
        &self,
        arena: &Arena,
        edit: Edit,
        layer: EntityId,
        gone: &[Placed],
        lines: &[(Cell, Line)],
    ) -> (Edit, Vec<EntityId>) {
        let homes: HashMap<Cell, EntityId> = gone
            .iter()
            .map(|(home, _)| &**home)
            .chain(lines.iter().map(|(home, _)| home))
            .filter_map(|home| Some((home.clone(), self.entity(layer, home)?)))
            .collect();
        exchange_in(arena, edit, layer, homes, gone, lines)
    }
}

/// [`World::exchange`] where `homes` are the entities of all cells that
/// hold any of the lines, as far as they have one.
#[must_use]
pub fn exchange_in(
    arena: &Arena,
    edit: Edit,
    layer: EntityId,
    homes: HashMap<Cell, EntityId>,
    gone: &[Placed],
    lines: &[(Cell, Line)],
) -> (Edit, Vec<EntityId>) {
    let homes = homes
        .into_iter()
        .map(|(home, id)| (home, vec![id]))
        .collect();
    let numbers = gone.iter().map(|(_, line)| line.order).collect();
    replace_in(arena, edit, layer, homes, &numbers, lines)
}

/// Something on the way along a line that may cross it.
struct Beside<'a> {
    line: &'a Line,
    map: Map,
    /// The box around it, in units of the line's own cell.
    room: [f64; 4],
    /// Its curves there, once they were asked for.
    ways: Option<Vec<(Piece, [f64; 4])>>,
    /// The curve of the line it was last held against.
    on: Option<usize>,
}

impl Beside<'_> {
    /// Its curves and its ends led on a little, where a pixel of the
    /// screen is `pixel` units; nothing when it is smaller than one.
    fn ways(&mut self, pixel: f64) -> &[(Piece, [f64; 4])] {
        let (line, map) = (self.line, self.map);
        self.ways.get_or_insert_with(|| {
            let knots: Vec<Knot> = line.knots.iter().map(|knot| knot.mapped(&map)).collect();
            let around = room(&knots);
            if (around[2] - around[0]).max(around[3] - around[1]) < pixel {
                return Vec::new();
            }
            (knots.windows(3).step_by(2))
                .map(|knots| [knots[0], knots[1], knots[2]])
                .chain(ends(&knots, pixel * 0.5))
                .map(|way| (way, room(&way)))
                .collect()
        })
    }
}

/// The first crossing of the stroke `parts` with another line of `layer`
/// that there is from `hit` on, `ahead` or back.
fn crossing(
    layer: &Layer,
    parts: &[Placed],
    hit: Place,
    ahead: bool,
    sight: Sight<'_>,
) -> Option<Place> {
    let on = |part: usize| {
        let (home, line) = &parts[part];
        let along = if part == hit.part {
            hit.along
        } else if ahead {
            0.0
        } else {
            (line.knots.len() / 2) as f64
        };
        let along = crossing_from(layer, parts, (&**home, &**line), along, ahead, sight)?;
        Some(Place { part, along })
    };
    if ahead {
        (hit.part..parts.len()).find_map(on)
    } else {
        (0..=hit.part).rev().find_map(on)
    }
}

/// How far along `line`, whose numbers are in `home`, the first crossing
/// from `from` on is, `ahead` or back, in curves from its start.
///
/// It is looked for from there outwards, a stretch at a time, and no
/// further than it is: how many lines there are elsewhere is no matter.
fn crossing_from(
    layer: &Layer,
    parts: &[Placed],
    (home, line): (&Cell, &Line),
    from: f64,
    ahead: bool,
    sight: Sight<'_>,
) -> Option<f64> {
    /// How long the first stretch is, in pixels, and how much longer each
    /// one after it: far away, only what is large there matters.
    const FIRST: f64 = 64.0;
    const MORE: f64 = 1.1;
    // A pixel of the screen in units of this part.
    let pixel = sight.pixel * sight.cell.map(home)?.scale;
    let count = line.knots.len() / 2;
    let whole = wider(room(&line.knots), pixel);
    let mut cells: HashSet<Cell> = HashSet::new();
    let mut known: HashSet<*const Line> = HashSet::new();
    let mut found: Vec<Beside<'_>> = Vec::new();
    // Where the curve it is at is crossed.
    let mut hits: (usize, Vec<f64>) = (usize::MAX, Vec::new());
    let (mut at, mut long) = (from, FIRST * pixel);
    while if ahead { at < count as f64 } else { at > 0.0 } {
        let on = if ahead {
            (at.floor() as usize).min(count - 1)
        } else {
            (at.ceil() as usize).saturating_sub(1)
        };
        if hits.0 != on {
            hits = (on, Vec::new());
        }
        let piece = [0, 1, 2].map(|knot| line.knots[on * 2 + knot]);
        let t = at - on as f64;
        let step = (long / stretched(&piece).max(f64::MIN_POSITIVE)).max(1e-9);
        let to = if ahead { t + step } else { t - step }.clamp(0.0, 1.0);
        long *= MORE;
        // The grid curves are cut on is no finer than that.
        let way = between(&piece, [t.min(to), t.max(to)]);
        let area = wider(room(&way), pixel + 1e-6);
        layer.reaching(
            home,
            area,
            pixel / 60.0,
            |cell| cells.insert(cell.clone()),
            |near| {
                let [left, top, right, bottom] = near.room;
                if (right - left).max(bottom - top) < pixel
                    || near.line.kind.erases()
                    || !meet(&whole, &near.room)
                    || parts.iter().any(|(_, part)| Arc::ptr_eq(part, near.line))
                    || !known.insert(Arc::as_ptr(near.line))
                {
                    return;
                }
                found.push(Beside {
                    line: near.line,
                    map: near.map,
                    room: near.room,
                    ways: None,
                    on: None,
                });
            },
        );
        let around = room(&piece);
        for beside in &mut found {
            if beside.on == Some(on) || !meet(&area, &beside.room) {
                continue;
            }
            beside.on = Some(on);
            for (way, room) in beside.ways(pixel) {
                if meet(&around, room) {
                    let on = [on as f64, on as f64 + 1.0];
                    cross(&piece, on, way, pixel * 0.05, HALVES * 2, &mut hits.1);
                }
            }
        }
        at = on as f64 + to;
        // Those further on may have others before them.
        let here = hits.1.iter().copied();
        let hit = if ahead {
            first(here.filter(|hit| *hit > from && *hit <= at))
        } else {
            last(here.filter(|hit| *hit < from && *hit >= at))
        };
        if hit.is_some() {
            return hit;
        }
    }
    None
}

/// Takes what lies between `before` and `after` out of the stroke
/// `parts`; where there is none, up to its end. What is two lines after it
/// has the numbers from after `order` on for the second one: the last of
/// them, if so.
pub(super) fn take_between(
    parts: &[Placed],
    [before, after]: [Option<Place>; 2],
    sight: Sight<'_>,
    mut order: i64,
    cut: &mut Cut,
) -> Option<i64> {
    // Less than half a pixel is not worth a line.
    let long = |home: &Cell, line: &Line| {
        let pixel = sight.cell.map(home).map_or(0.0, |map| map.scale) * sight.pixel;
        length(line) > pixel * 0.5
    };
    let mut left: Vec<(usize, Line)> = Vec::new();
    if let Some(place) = before {
        let (home, line) = &parts[place.part];
        left.extend((0..place.part).map(|at| (at, (*parts[at].1).clone())));
        left.extend(
            stretch(line, 0.0, place.along)
                .filter(|line| long(home, line))
                .map(|line| (place.part, line)),
        );
        if let Some((_, line)) = left.last_mut()
            && let Some(brushed) = &mut line.brushed
            && brushed.goes_on
        {
            *brushed = Arc::new(Brushed {
                goes_on: false,
                ..(**brushed).clone()
            });
        }
    }
    let mut right: Vec<(usize, Line)> = Vec::new();
    if let Some(place) = after {
        let (home, line) = &parts[place.part];
        let end = (line.knots.len() / 2) as f64;
        right.extend(
            stretch(line, place.along, end)
                .filter(|line| long(home, line))
                .map(|line| (place.part, line)),
        );
        right.extend((place.part + 1..parts.len()).map(|at| (at, (*parts[at].1).clone())));
    }
    let two = !left.is_empty() && !right.is_empty();
    if two {
        // What was one line is two now. The second one lies where the
        // first does, between the same lines.
        let count = right.len();
        for (at, (_, line)) in right.iter_mut().enumerate() {
            order += 1;
            line.order = order;
            line.part = if count > 1 { at as u32 + 1 } else { 0 };
        }
    }
    let mut stays = HashSet::new();
    for (part, line) in left.into_iter().chain(right) {
        let (home, was) = &parts[part];
        if line == **was {
            stays.insert(part);
        } else {
            cut.left.push(store::settled(home, line));
        }
    }
    let gone = (0..parts.len()).filter(|part| !stays.contains(part));
    cut.gone.extend(gone.map(|part| parts[part].clone()));
    two.then_some(order)
}

fn first(places: impl Iterator<Item = f64>) -> Option<f64> {
    places.reduce(f64::min)
}

fn last(places: impl Iterator<Item = f64>) -> Option<f64> {
    places.reduce(f64::max)
}

/// The box around the way through `knots`, whatever its width.
pub(super) fn room(knots: &[Knot]) -> [f64; 4] {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for knot in knots {
        for axis in 0..2 {
            out[axis] = out[axis].min(knot.at[axis]);
            out[axis + 2] = out[axis + 2].max(knot.at[axis]);
        }
    }
    out
}

fn meet(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

/// How far a curve is from the straight way between its ends.
fn sag([p, q, r]: &Piece) -> f64 {
    let part = |axis: usize| p.at[axis] - 2.0 * q.at[axis] + r.at[axis];
    part(0).hypot(part(1)) * 0.25
}

fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How long a line is, near enough.
fn length(line: &Line) -> f64 {
    line.pieces().map(|piece| stretched(&piece)).sum()
}

/// And one of its curves.
pub(super) fn stretched([p, q, r]: &Piece) -> f64 {
    let around = apart(p.at, q.at) + apart(q.at, r.at);
    (2.0 * apart(p.at, r.at) + around) / 3.0
}

/// The ends of a line led on a little, as far as the ink there reaches: a
/// line that ends on another one crosses it.
fn ends(knots: &[Knot], least: f64) -> impl Iterator<Item = Piece> {
    let on = |end: &Knot, back: &[Knot]| {
        let from = back.iter().find(|knot| knot.at != end.at)?;
        let long = apart(from.at, end.at);
        let by = end.radius.max(least) / long;
        let to = Knot {
            at: [0, 1].map(|axis| end.at[axis] + (end.at[axis] - from.at[axis]) * by),
            ..*end
        };
        Some([*end, end.mix(&to, 0.5), to])
    };
    let count = knots.len();
    let back: Vec<Knot> = knots.iter().rev().take(3).copied().collect();
    [
        on(&knots[0], &knots[1..3.min(count)]),
        on(&knots[count - 1], &back[1..]),
    ]
    .into_iter()
    .flatten()
}

/// The place of the stroke `parts` nearest to `at`.
pub(super) fn nearest(parts: &[Placed], sight: Sight<'_>, at: [f64; 2]) -> Option<Place> {
    /// `best` is how far it is and where.
    fn near(
        piece: &Piece,
        [from, to]: [f64; 2],
        at: [f64; 2],
        fine: f64,
        more: u32,
        best: &mut (f64, f64),
    ) {
        let [left, top, right, bottom] = room(piece);
        let off = [
            (left - at[0]).max(at[0] - right).max(0.0),
            (top - at[1]).max(at[1] - bottom).max(0.0),
        ];
        if off[0].hypot(off[1]) >= best.0 {
            return;
        }
        if more > 0 && sag(piece) > fine {
            let middle = (from + to) * 0.5;
            let [a, b] = halves(piece);
            near(&a, [from, middle], at, fine, more - 1, best);
            near(&b, [middle, to], at, fine, more - 1, best);
            return;
        }
        let (a, b) = (piece[0].at, piece[2].at);
        let way = [b[0] - a[0], b[1] - a[1]];
        let long = way[0] * way[0] + way[1] * way[1];
        let t = if long > 0.0 {
            (((at[0] - a[0]) * way[0] + (at[1] - a[1]) * way[1]) / long).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let away = apart([a[0] + way[0] * t, a[1] + way[1] * t], at);
        if away < best.0 {
            *best = (away, from + (to - from) * t);
        }
    }
    let mut out: Option<(f64, Place)> = None;
    for (part, (home, line)) in parts.iter().enumerate() {
        let Some(map) = sight.cell.map(home) else {
            continue;
        };
        let at = map.at(at);
        // How far away the best one is, in units of this part.
        let known = out.map_or(f64::INFINITY, |(away, _)| away * map.scale);
        let mut best = (known, f64::NAN);
        for (on, piece) in line.pieces().enumerate() {
            let on = [on as f64, on as f64 + 1.0];
            near(
                &piece,
                on,
                at,
                sight.pixel * map.scale * 0.05,
                HALVES,
                &mut best,
            );
        }
        if best.1.is_finite() {
            let place = Place {
                part,
                along: best.1,
            };
            out = Some((best.0 / map.scale, place));
        }
    }
    out.map(|(_, place)| place)
}

/// Adds the places between `from` and `to` of `a` where `b` crosses it.
fn cross(a: &Piece, [from, to]: [f64; 2], b: &Piece, fine: f64, more: u32, out: &mut Vec<f64>) {
    if !meet(&room(a), &room(b)) {
        return;
    }
    let bent = [sag(a), sag(b)];
    if more > 0 && bent[0].max(bent[1]) > fine {
        if bent[0] >= bent[1] {
            let middle = (from + to) * 0.5;
            let [first, second] = halves(a);
            cross(&first, [from, middle], b, fine, more - 1, out);
            cross(&second, [middle, to], b, fine, more - 1, out);
        } else {
            for half in halves(b) {
                cross(a, [from, to], &half, fine, more - 1, out);
            }
        }
        return;
    }
    let way = |piece: &Piece| [0, 1].map(|axis| piece[2].at[axis] - piece[0].at[axis]);
    let (r, s) = (way(a), way(b));
    let across = r[0] * s[1] - r[1] * s[0];
    // Side by side: they do not cross.
    if across.abs() <= 1e-9 * r[0].hypot(r[1]) * s[0].hypot(s[1]) {
        return;
    }
    let off = [0, 1].map(|axis| b[0].at[axis] - a[0].at[axis]);
    let t = (off[0] * s[1] - off[1] * s[0]) / across;
    let u = (off[0] * r[1] - off[1] * r[0]) / across;
    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        // One line laid on another meets it at every place they share, and
        // does not cross it.
        let meets = |v: f64| !(1e-6..=1.0 - 1e-6).contains(&v);
        let slant = across.abs() / (r[0].hypot(r[1]) * s[0].hypot(s[1]));
        if slant > 0.2 || !meets(t) || !meets(u) {
            out.push(from + (to - from) * met(a, b, [t, u]));
        }
    }
}

/// Where on `a` it meets `b` to the last bit, from nearly there: `on` how
/// far along each.
fn met(a: &Piece, b: &Piece, on: [f64; 2]) -> f64 {
    let speed = |[p, q, r]: &Piece, t: f64| {
        [0, 1].map(|axis| {
            let (first, last) = (q.at[axis] - p.at[axis], r.at[axis] - q.at[axis]);
            2.0 * (first + (last - first) * t)
        })
    };
    let [mut t, mut u] = on;
    for _ in 0..4 {
        let (p, q) = (along(a, t).at, along(b, u).at);
        let (r, s) = (speed(a, t), speed(b, u));
        let across = r[0] * s[1] - r[1] * s[0];
        if across == 0.0 {
            return on[0];
        }
        let off = [q[0] - p[0], q[1] - p[1]];
        t += (off[0] * s[1] - off[1] * s[0]) / across;
        u += (off[0] * r[1] - off[1] * r[0]) / across;
    }
    // It was there already, but for the bend of a flat piece.
    if (t - on[0]).abs() < 0.2 {
        t.clamp(0.0, 1.0)
    } else {
        on[0]
    }
}

/// The stretch of a curve from `from` to `to`, each 0 to 1.
fn between(piece: &Piece, [from, to]: [f64; 2]) -> Piece {
    if from <= 0.0 && to >= 1.0 {
        return *piece;
    }
    let [p, q, r] = piece;
    let control = p.mix(q, from).mix(&q.mix(r, from), to);
    [along(piece, from), control, along(piece, to)].map(fine)
}

/// A knot on a grid that is finer than the one a line is drawn on: what
/// becomes of it is not to go elsewhere for someone who looks far further
/// in, and it still reads exactly there.
pub(super) fn fine(knot: Knot) -> Knot {
    const GRID: f64 = (1 << 24) as f64;
    let snap = |v: f64| (v * GRID).round() / GRID;
    Knot {
        at: knot.at.map(snap),
        radius: snap(knot.radius.max(0.0)),
        ..knot
    }
}

/// The stretch of `line` between two places on it, in curves from its
/// start, as it looks there; `None` when that is nothing.
pub(super) fn stretch(line: &Line, from: f64, to: f64) -> Option<Line> {
    let count = line.knots.len() / 2;
    let (from, to) = (from.max(0.0), to.min(count as f64));
    if from >= to {
        return None;
    }
    let mut knots: Vec<Knot> = Vec::new();
    let mut pens: Vec<Pen> = Vec::new();
    for (at, piece) in line.pieces().enumerate() {
        let on = [from, to].map(|place| (place - at as f64).clamp(0.0, 1.0));
        if on[0] >= on[1] {
            continue;
        }
        let pen = |t: f64| {
            let pens = &line.brushed.as_ref()?.pens;
            Some(pens.at(at).mix(&pens.at(at + 1), t as f32))
        };
        let [first, control, last] = between(&piece, on);
        if knots.is_empty() {
            knots.push(first);
            pens.extend(pen(on[0]));
        }
        knots.extend([control, last]);
        pens.extend(pen(on[1]));
    }
    let brushed = line.brushed.as_ref().map(|brushed| {
        let before = if from > 0.0 {
            stretch(line, 0.0, from).and_then(|gone| ended(&gone))
        } else {
            None
        };
        Arc::new(Brushed {
            pens: Pens::of(&pens),
            before: before.unwrap_or(brushed.before),
            goes_on: brushed.goes_on && to >= count as f64,
            ..(**brushed).clone()
        })
    });
    Some(Line {
        knots,
        brushed,
        ..line.clone()
    })
}

#[cfg(test)]
mod tests;
