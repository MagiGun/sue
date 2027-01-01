//! Lines taken up: which ones, and how they go somewhere else.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sue_core::{Arena, EntityId};
use sue_model::picture::{self, LayerStyle};

use super::brush::{Brushed, Turned};
use super::cell::{Cell, Whole};
use super::index::{Layer, World};
use super::line::{Knot, Line};
use super::{CELL, Extent, hit, store};
use crate::doc::Edit;

/// A line and the cell its numbers are in.
pub type Placed = (Arc<Cell>, Arc<Line>);

/// How many bits of a [`Motion`]'s numbers are less than one.
const PART: u32 = 40;

/// With more lines than this picked, eraser lines are not looked at one
/// by one any more.
const FEW: usize = 2048;

/// How lines go to another place: moved, turned, made larger or smaller,
/// or mirrored, each by as much.
///
/// It is kept in whole numbers of any length, so that what is a thousand
/// levels further in stays where it was in what is around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Motion {
    /// From places at one level to places at another.
    levels: [i64; 2],
    /// Units of the first for units of the second, by 2 to the [`PART`].
    turn: [[i64; 2]; 2],
    /// Where the first cell of all goes, in cells of the second level, by
    /// as much.
    by: [Whole; 2],
}

impl Motion {
    /// What is at the point `from` goes to the point `to` (each in units
    /// of its cell), and a step from there by a unit to the right or down
    /// goes `right` or `down`. `None` when that leaves nothing of a line.
    #[must_use]
    pub fn new(
        from: (&Cell, [f64; 2]),
        to: (&Cell, [f64; 2]),
        [right, down]: [[f64; 2]; 2],
    ) -> Option<Self> {
        let whole = (1_i64 << PART) as f64;
        let turn = [[right[0], down[0]], [right[1], down[1]]];
        let large = |v: &f64| !v.is_finite() || v.abs() > f64::from(1 << 20);
        if turn.iter().flatten().any(large)
            || from
                .1
                .iter()
                .chain(&to.1)
                .any(|v| !v.is_finite() || v.abs() >= 1e7)
            || (turn[0][0] * turn[1][1] - turn[0][1] * turn[1][0]).abs() < 1e-12
        {
            return None;
        }
        let turn = turn.map(|row| row.map(|v| (v * whole).round() as i64));
        let by = [0, 1].map(|axis| {
            let [x, y] = turn[axis];
            let gone = (x as f64 * from.1[0] + y as f64 * from.1[1]) / whole;
            let rest = ((to.1[axis] - gone) * (whole / CELL)).round() as i64;
            let cell = [&to.0.x, &to.0.y][axis].doubled(PART);
            cell.plus(rest)
                .less_all(&from.0.x.times(x))
                .less_all(&from.0.y.times(y))
        });
        Some(Self {
            levels: [from.0.level, to.0.level],
            turn,
            by,
        })
    }

    /// Whether everything stays where it is.
    #[must_use]
    pub fn is_still(&self) -> bool {
        let one = 1 << PART;
        self.levels[0] == self.levels[1]
            && self.turn == [[one, 0], [0, one]]
            && self.by == [Whole::ZERO; 2]
    }

    /// Where `line`, with its numbers in `home`, goes. It goes on to the
    /// level at which its numbers stay about as large as they are.
    #[must_use]
    pub fn line(&self, home: &Cell, line: &Line) -> (Cell, Line) {
        let whole = (1_i64 << PART) as f64;
        let turn = self.turn.map(|row| row.map(|v| v as f64 / whole));
        let larger = (turn[0][0] * turn[1][1] - turn[0][1] * turn[1][0])
            .abs()
            .sqrt();
        let up = larger.log2().round();
        let scale = 2.0_f64.powf(-up);
        let up = up as i64;
        let turn = turn.map(|row| row.map(|v| v * scale));
        let apart = home.level - self.levels[0] - up;
        let part = i64::from(PART);
        let mut cells = [Whole::ZERO, Whole::ZERO];
        let mut rest = [0.0; 2];
        for axis in 0..2 {
            let [x, y] = self.turn[axis];
            let there = home.x.times(x).plus_all(&home.y.times(y));
            let (one, a) = self.by[axis].doubled_apart(apart - part);
            let (two, b) = there.doubled_apart(-up - part);
            cells[axis] = one.plus_all(&two);
            rest[axis] = (a + b) * CELL;
        }
        let [x, y] = cells;
        let knots: Vec<Knot> = line
            .knots
            .iter()
            .map(|knot| {
                let at = turn.map(|[x, y]| x * knot.at[0] + y * knot.at[1]);
                Knot {
                    at: [at[0] + rest[0], at[1] + rest[1]],
                    radius: knot.radius * larger * scale,
                    strength: knot.strength,
                }
                .kept()
            })
            .collect();
        let cell = Cell {
            level: self.levels[1] + apart,
            x,
            y,
        };
        let brushed = line.brushed.as_ref().map(|brushed| {
            let gone = Turned::of(turn);
            Arc::new(brushed.moved(&line.knots, &knots, larger * scale, &gone))
        });
        store::settled(
            &cell,
            Line {
                knots,
                brushed,
                ..line.clone()
            },
        )
    }
}

/// `line`, which was made larger, `by` times as thin again: it goes where
/// it goes and is as thick, and its brush as fine, as before.
#[must_use]
pub fn thinner(line: &Line, by: f64) -> Line {
    if line.kind.is_filled() || !by.is_finite() || by <= 0.0 {
        return line.clone();
    }
    let less = 1.0 / by;
    let knots = (line.knots.iter())
        .map(|knot| Knot {
            at: knot.at,
            ..Knot {
                radius: knot.radius * less,
                ..*knot
            }
            .kept()
        })
        .collect();
    let brushed = line.brushed.as_ref().map(|brushed| {
        // The same sheet of paper under the start of it.
        let paper = line.knots.first().map_or(brushed.paper, |first| {
            [0, 1].map(|axis| {
                let at = first.at[axis] / brushed.unit;
                (f64::from(brushed.paper[axis]) + at - at * by) as f32
            })
        });
        Arc::new(Brushed {
            unit: brushed.unit * less,
            reach: brushed.reach * less,
            paper,
            ..(**brushed).clone()
        })
    });
    Line {
        knots,
        brushed,
        ..line.clone()
    }
}

/// The inside of a way drawn round something, asked for many places.
struct Loop {
    rect: [f64; 4],
    /// Where the way crosses each of as many rows, from the left.
    rows: Vec<Vec<f64>>,
}

impl Loop {
    const ROWS: usize = 1024;

    fn new(path: &[[f64; 2]]) -> Option<Self> {
        let mut rect = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for at in path {
            for axis in 0..2 {
                rect[axis] = rect[axis].min(at[axis]);
                rect[axis + 2] = rect[axis + 2].max(at[axis]);
            }
        }
        let high = (rect[3] - rect[1]) / Self::ROWS as f64;
        if path.len() < 3 || !(high > 0.0 && high.is_finite()) {
            return None;
        }
        let mut rows = vec![Vec::new(); Self::ROWS];
        for (at, a) in path.iter().enumerate() {
            let b = &path[(at + 1) % path.len()];
            let (a, b) = if a[1] <= b[1] { (a, b) } else { (b, a) };
            // The rows whose middles are between the two.
            let row = |y: f64| ((y - rect[1]) / high - 0.5).ceil().max(0.0) as usize;
            for (at, row) in rows.iter_mut().enumerate().take(row(b[1])).skip(row(a[1])) {
                let y = rect[1] + (at as f64 + 0.5) * high;
                row.push(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
            }
        }
        for row in &mut rows {
            row.sort_by(f64::total_cmp);
        }
        Some(Self { rect, rows })
    }

    fn holds(&self, [x, y]: [f64; 2]) -> bool {
        let [left, top, right, bottom] = self.rect;
        if !(x >= left && x <= right && y >= top && y <= bottom) {
            return false;
        }
        let row = (y - top) / (bottom - top) * Self::ROWS as f64;
        let row = &self.rows[(row as usize).min(Self::ROWS - 1)];
        row.partition_point(|at| *at <= x) % 2 == 1
    }
}

/// The lines of a layer that are taken up for now, by their numbers.
pub type Numbers = Arc<HashSet<i64>>;

impl World {
    /// The number of the topmost line of `layer` a round tip of `radius`
    /// touches at `at` of `cell`.
    #[must_use]
    pub fn line_at(&self, layer: EntityId, cell: &Cell, at: [f64; 2], radius: f64) -> Option<i64> {
        self.touched(layer, cell, [at; 2], radius)
            .into_iter()
            .map(|(_, line)| line.order)
            .max()
    }

    /// The numbers of the lines of `layer` with at least half of them
    /// inside the way `path` (in units of `cell`), however much further in
    /// they are.
    #[must_use]
    pub fn lines_around(&self, layer: EntityId, cell: &Cell, path: &[[f64; 2]]) -> HashSet<i64> {
        let mut out = HashSet::new();
        let (Some(within), Some(layer)) = (Loop::new(path), self.layer(layer)) else {
            return out;
        };
        // Of all parts of a stroke together, how many points are inside.
        let mut strokes: HashMap<i64, (usize, usize)> = HashMap::new();
        for held in layer.cells.values() {
            let by = (cell.level - held.home.level).clamp(-1000, 1000) as i32;
            let scale = 2.0_f64.powi(by);
            let [left, top, ..] = Extent {
                cell: (*held.home).clone(),
                rect: [0.0; 4],
            }
            .within(cell);
            for line in &held.lines {
                let on = line.knots.iter().step_by(2);
                let (mut inside, mut all) = (0_usize, 0_usize);
                for knot in on {
                    all += 1;
                    let at = [knot.at[0] * scale + left, knot.at[1] * scale + top];
                    inside += usize::from(within.holds(at));
                }
                if let Some(stroke) = line.stroke() {
                    let of = strokes.entry(stroke).or_default();
                    (of.0, of.1) = (of.0 + inside, of.1 + all);
                } else if inside * 2 >= all && inside > 0 {
                    out.insert(line.order);
                }
            }
        }
        for (stroke, (inside, all)) in strokes {
            if inside * 2 >= all && inside > 0 {
                let parts = layer.strokes.get(&stroke).into_iter().flatten();
                out.extend(parts.map(|(_, line)| line.order));
            }
        }
        out
    }

    /// The numbers of all lines of `layer`.
    #[must_use]
    pub fn all_lines(&self, layer: EntityId) -> HashSet<i64> {
        self.layer(layer)
            .into_iter()
            .flat_map(|layer| layer.cells.values())
            .flat_map(|held| held.lines.iter().map(|line| line.order))
            .collect()
    }

    /// The lines `numbers` of `layer`, in the order they were drawn.
    #[must_use]
    pub fn numbered(&self, layer: EntityId, numbers: &HashSet<i64>) -> Vec<Placed> {
        let mut out: Vec<Placed> = self
            .layer(layer)
            .into_iter()
            .flat_map(|layer| layer.cells.values())
            .flat_map(|held| held.lines.iter().map(|line| (&held.home, line)))
            .filter(|(_, line)| numbers.contains(&line.order))
            .map(|(home, line)| (Arc::clone(home), Arc::clone(line)))
            .collect();
        out.sort_by_key(|(_, line)| line.order);
        out
    }

    /// Adds to the lines `numbers` of `layer` the eraser lines that took
    /// something away from them and from no other line: without those the
    /// lines would not look the same elsewhere.
    pub fn add_erasers(&self, layer: EntityId, numbers: &mut HashSet<i64>) {
        if numbers.len() > FEW || !self.erases(layer) {
            return;
        }
        // Where the picked lines are, each cell once.
        let mut tiles: HashSet<Cell> = HashSet::new();
        for (home, line) in self.numbered(layer, numbers) {
            tiles.extend(
                super::index::reached(&line)
                    .into_iter()
                    .map(|by| home.beside(by)),
            );
        }
        let mut erasers: HashMap<i64, Placed> = HashMap::new();
        for tile in tiles {
            for (home, line) in self.lines_in(layer, &tile) {
                if line.kind.erases() && !numbers.contains(&line.order) {
                    erasers.insert(line.order, (home, line));
                }
            }
        }
        if erasers.len() > FEW {
            return;
        }
        let mut known = HashSet::new();
        for (home, eraser) in erasers.into_values() {
            // All parts of one eraser line go along, or none does.
            let parts = match eraser.stroke() {
                Some(stroke) if !known.insert(stroke) => continue,
                Some(stroke) => self
                    .layer(layer)
                    .and_then(|layer| layer.strokes.get(&stroke).cloned())
                    .unwrap_or_default(),
                None => vec![(home, eraser)],
            };
            let (mut some, mut others) = (false, false);
            for (home, eraser) in &parts {
                let mut near: HashMap<i64, Placed> = HashMap::new();
                for by in super::index::reached(eraser) {
                    for (at, line) in self.lines_in(layer, &home.beside(by)) {
                        if line.order < eraser.order && !line.kind.erases() {
                            near.insert(line.order, (at, line));
                        }
                    }
                }
                let on = |of: bool| {
                    near.iter()
                        .filter(|(order, _)| numbers.contains(order) == of)
                        .any(|(_, (at, line))| hit::crosses(eraser, home, line, at))
                };
                some |= on(true);
                others |= on(false);
            }
            if some && !others {
                numbers.extend(parts.iter().map(|(_, line)| line.order));
            }
        }
    }

    /// Adds to the lines `numbers` of `layer` the other parts of the
    /// strokes they are parts of.
    pub fn whole_strokes(&self, layer: EntityId, numbers: &mut HashSet<i64>) {
        let strokes = self
            .layer(layer)
            .into_iter()
            .flat_map(|l| l.strokes.values());
        for parts in strokes {
            if parts.iter().any(|(_, line)| numbers.contains(&line.order)) {
                numbers.extend(parts.iter().map(|(_, line)| line.order));
            }
        }
    }

    /// Whether `layer` has a line that erases.
    fn erases(&self, layer: EntityId) -> bool {
        self.layer(layer)
            .into_iter()
            .flat_map(|layer| layer.cells.values())
            .any(|held| held.lines.iter().any(|line| line.kind.erases()))
    }

    /// A world of `lines` alone, in one layer that is like `style`.
    #[must_use]
    pub fn alone(lines: &[Placed], style: LayerStyle) -> Self {
        let style = LayerStyle {
            visible: true,
            clip: false,
            ..style
        };
        let mut layer = Layer::new(EntityId::NIL, style);
        for (home, line) in lines {
            layer.hold(home, line);
        }
        Self::of_layer(layer)
    }

    /// Leaves out the lines `numbers` of a layer until it is told
    /// otherwise: they are held in the hand.
    pub fn lift(&mut self, up: Option<(EntityId, Numbers)>) {
        for layer in &mut self.layers {
            let now = up
                .as_ref()
                .filter(|(of, _)| *of == layer.id)
                .map(|(_, numbers)| Arc::clone(numbers));
            if layer.up.is_some() && now.is_none() {
                // What was looked at meanwhile lacks them.
                layer.stir();
            }
            if layer.up.is_some() || now.is_some() {
                layer.up = now;
                layer.forget(i64::MIN);
            }
        }
        self.stirred();
    }
}

/// Which entities hold the lines of each cell of `layer`.
fn homes(arena: &Arena, layer: EntityId) -> HashMap<Cell, Vec<EntityId>> {
    let mut out: HashMap<Cell, Vec<EntityId>> = HashMap::new();
    for id in store::cells(arena, layer) {
        if let Some(home) = arena.get_by_id(id).ok().and_then(store::home) {
            out.entry(home).or_default().push(id);
        }
    }
    out
}

/// The lines `numbers` of `layer` as the document has them, in the order
/// they were drawn.
#[must_use]
pub fn read(arena: &Arena, layer: EntityId, numbers: &HashSet<i64>) -> Vec<Placed> {
    let mut out: Vec<Placed> = Vec::with_capacity(numbers.len());
    for id in store::cells(arena, layer) {
        let Ok(entity) = arena.get_by_id(id) else {
            continue;
        };
        let Some(home) = store::home(entity).map(Arc::new) else {
            continue;
        };
        let lines = store::lines(entity).into_iter();
        out.extend(
            lines
                .filter(|line| numbers.contains(&line.order))
                .map(|line| (Arc::clone(&home), line)),
        );
    }
    out.sort_by_key(|(_, line)| line.order);
    out
}

/// Takes the lines `numbers` out of `layer` and lays `lines` down in it.
#[must_use]
pub fn replace(
    arena: &Arena,
    edit: Edit,
    layer: EntityId,
    numbers: &HashSet<i64>,
    lines: &[(Cell, Line)],
) -> Edit {
    replace_in(arena, edit, layer, homes(arena, layer), numbers, lines).0
}

/// [`replace`] where `homes` are the entities of all cells that hold any
/// of the lines or will. Hands back those that are different after it.
pub(super) fn replace_in(
    arena: &Arena,
    mut edit: Edit,
    layer: EntityId,
    mut homes: HashMap<Cell, Vec<EntityId>>,
    numbers: &HashSet<i64>,
    lines: &[(Cell, Line)],
) -> (Edit, Vec<EntityId>) {
    let mut changed: Vec<EntityId> = homes.values().flatten().copied().collect();
    if !numbers.is_empty() {
        for held in homes.values_mut() {
            held.retain(|id| {
                let (with, there) = store::take(
                    arena,
                    std::mem::replace(&mut edit, Edit::new("")),
                    *id,
                    numbers,
                );
                edit = with;
                there
            });
        }
    }
    if let Some(picture) = picture::picture_of(arena, layer) {
        edit = store::with_brushes(arena, edit, picture, lines.iter().map(|(_, line)| line));
    }
    let mut cells: HashMap<&Cell, Vec<Line>> = HashMap::new();
    for (cell, line) in lines {
        cells.entry(cell).or_default().push(line.clone());
    }
    // In an order that is the same each time.
    let mut cells: Vec<(&Cell, Vec<Line>)> = cells.into_iter().collect();
    cells.sort_by_key(|(_, lines)| lines.first().map(|line| line.order));
    for (cell, lines) in cells {
        let known = homes.get(cell).and_then(|held| held.first()).copied();
        let (with, id) = store::add(edit, layer, known, cell, &lines);
        edit = with;
        if known.is_none() {
            changed.push(id);
        }
    }
    (edit, changed)
}

/// Numbers `lines`, which are in the order they were drawn, from `first`
/// on. The parts of a stroke stay one.
pub fn number(lines: &mut [(Cell, Line)], first: i64) {
    let mut last: Option<(i64, Option<i64>)> = None;
    for (_, line) in lines {
        let stroke = line.stroke();
        line.order = match last {
            Some((order, of)) if stroke.is_some() && stroke == of => order + 1,
            Some((order, _)) => Line::after(order),
            None => first,
        };
        last = Some((line.order, stroke));
    }
}

#[cfg(test)]
mod tests;
