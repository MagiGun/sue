//! How far a drawing reaches, over all its levels.

use std::collections::BTreeMap;

use sue_core::EntityId;

use super::CELL;
use super::cell::Cell;
use super::index::{Held, World};

/// A box anywhere on the plane: in units of a cell near it, however large
/// or small the box is.
#[derive(Clone, Debug, PartialEq)]
pub struct Extent {
    /// The cell its numbers are in.
    pub cell: Cell,
    /// Left, top, right, bottom.
    pub rect: [f64; 4],
}

impl Extent {
    /// The same box in units of `cell`, rounded.
    #[must_use]
    pub fn within(&self, cell: &Cell) -> [f64; 4] {
        // Where the two are from each other is told by the cells of the
        // level further out, so no number is larger than it has to be.
        let by = cell.level - self.cell.level;
        let scale = 2.0_f64.powi(by.clamp(-1000, 1000) as i32);
        let up = u32::try_from(by.unsigned_abs()).unwrap_or(u32::MAX);
        let shift = if by >= 0 {
            let first = self.cell.below(up);
            [first.x.about_less(&cell.x), first.y.about_less(&cell.y)].map(|v| v * CELL)
        } else {
            let first = cell.below(up);
            [
                self.cell.x.about_less(&first.x),
                self.cell.y.about_less(&first.y),
            ]
            .map(|v| v * CELL * scale)
        };
        let [left, top, right, bottom] = self.rect;
        [
            left * scale + shift[0],
            top * scale + shift[1],
            right * scale + shift[0],
            bottom * scale + shift[1],
        ]
    }

    /// The box around both.
    #[must_use]
    pub fn with(&self, other: &Self) -> Self {
        // In the units of the one further out.
        let (out, inner) = if self.cell.level <= other.cell.level {
            (self, other)
        } else {
            (other, self)
        };
        let more = inner.within(&out.cell);
        Self {
            cell: out.cell.clone(),
            rect: [
                out.rect[0].min(more[0]),
                out.rect[1].min(more[1]),
                out.rect[2].max(more[2]),
                out.rect[3].max(more[3]),
            ],
        }
    }

    /// The box with its numbers in the cell its middle is in, at the
    /// level where the larger side is between `long / 2` and `long`
    /// units. `None` for a box without a size.
    #[must_use]
    pub fn settled(&self, long: f64) -> Option<Self> {
        let [left, top, right, bottom] = self.rect;
        let side = (right - left).max(bottom - top);
        if !(side.is_finite() && side > 0.0) {
            return None;
        }
        // One level at a time further in or out, moving on to the cell
        // that holds the middle, so its numbers stay small.
        let mut at = Self::middled(self.cell.clone(), self.rect)?;
        let side = |rect: &[f64; 4]| (rect[2] - rect[0]).max(rect[3] - rect[1]);
        for _ in 0..4096 {
            if side(&at.rect) > long {
                let [right, down] = at.cell.quarter();
                let by = [right, down].map(|v| v as f64 * CELL);
                let [left, top, right, bottom] = at.rect;
                let cell = at.cell.above(1);
                at = Self::middled(
                    cell,
                    [left + by[0], top + by[1], right + by[0], bottom + by[1]].map(|v| v * 0.5),
                )?;
            } else if side(&at.rect) <= long * 0.5 {
                at = Self::middled(at.cell.below(1), at.rect.map(|v| v * 2.0))?;
            } else {
                return Some(at);
            }
        }
        None
    }

    fn middled(cell: Cell, [left, top, right, bottom]: [f64; 4]) -> Option<Self> {
        let by = [(left + right) * 0.5, (top + bottom) * 0.5].map(|v| (v / CELL).floor());
        if !by.iter().all(|v| v.is_finite() && v.abs() < 9e18) {
            return None;
        }
        let [x, y] = by.map(|v| v * CELL);
        Some(Self {
            cell: cell.beside(by.map(|v| v as i64)),
            rect: [left - x, top - y, right - x, bottom - y],
        })
    }
}

impl World {
    /// The box around all that shows, eraser lines left out; `None` when
    /// there is nothing.
    #[must_use]
    pub fn extent(&self) -> Option<Extent> {
        around(self.held(None))
    }

    /// The box around all of `layer`, shown or not.
    #[must_use]
    pub fn extent_of(&self, layer: EntityId) -> Option<Extent> {
        around(self.held(Some(layer)))
    }
}

/// The box around what cells hold. First those of each level, whose
/// numbers need no more than moving over, then the few levels there are.
fn around<'a>(cells: impl Iterator<Item = &'a Held>) -> Option<Extent> {
    let mut levels: BTreeMap<i64, Extent> = BTreeMap::new();
    for held in cells {
        let Some(rect) = held.rect else {
            continue;
        };
        let Some(all) = levels.get_mut(&held.home.level) else {
            let cell = (*held.home).clone();
            levels.insert(cell.level, Extent { cell, rect });
            continue;
        };
        let by = [
            held.home.x.about_less(&all.cell.x),
            held.home.y.about_less(&all.cell.y),
        ];
        for axis in 0..2 {
            let shift = by[axis] * CELL;
            all.rect[axis] = all.rect[axis].min(rect[axis] + shift);
            all.rect[axis + 2] = all.rect[axis + 2].max(rect[axis + 2] + shift);
        }
    }
    levels.into_values().reduce(|all, one| all.with(&one))
}
