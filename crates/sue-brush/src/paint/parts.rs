//! The parts of a finished stroke to work out to lay it on a raster.
//!
//! A stroke can reach far past its layer, and with a symmetry ruler or in
//! a tiled picture its copies lie far apart. The box around them all is
//! then mostly empty and can hold many times the pixels of the picture,
//! so only what the stroke touches on the raster is worked out.

use sue_core::RasterTile2D;

use super::PaintStroke;
use super::finish::Field;
use crate::buffer::{TILE, TileKey};
use crate::raster::PixelRect;
use crate::replay::strongest;

/// What to work out of a stroke and its copies for one raster.
pub(crate) struct Parts<'a> {
    /// The copies and the pixels each spans.
    copies: Vec<(&'a PaintStroke, PixelRect)>,
    rects: Vec<PixelRect>,
}

impl<'a> Parts<'a> {
    /// The parts of `copies` that lie on `raster`, whose pixel `(0, 0)`
    /// is layer pixel `origin`.
    pub(crate) fn of(
        copies: impl IntoIterator<Item = &'a PaintStroke>,
        raster: &RasterTile2D,
        origin: [i32; 2],
    ) -> Self {
        let all = PixelRect {
            x0: origin[0],
            y0: origin[1],
            x1: origin[0].saturating_add_unsigned(raster.width()),
            y1: origin[1].saturating_add_unsigned(raster.height()),
        };
        let copies: Vec<_> = copies
            .into_iter()
            .filter_map(|copy| Some((copy, copy.bounds()?)))
            .collect();
        let mut keys = Vec::new();
        let by_tile = (copies.iter()).all(|(copy, _)| copy.extend_edit_keys(&mut keys));
        let rects = if by_tile {
            runs(keys, all)
        } else {
            // A watercolor edge's blur sums the whole field in one order.
            (copies.iter().map(|(_, rect)| *rect))
                .reduce(PixelRect::join)
                .map(|rect| rect.meet(all))
                .filter(|rect| !rect.is_empty())
                .into_iter()
                .collect()
        };
        Self { copies, rects }
    }

    /// The parts, apart from each other, in the order of a walk over the
    /// raster.
    pub(crate) fn rects(&self) -> &[PixelRect] {
        &self.rects
    }

    /// The finished stroke part by part, its copies as one. Nothing for a
    /// wet stroke, which lays its canvas instead.
    pub(crate) fn fields(&self) -> impl Iterator<Item = Field> + '_ {
        self.rects.iter().filter_map(|part| {
            let mut fields: Vec<Field> = (self.copies.iter())
                .filter_map(|(copy, spans)| {
                    let rect = spans.meet(*part);
                    (!rect.is_empty()).then(|| copy.field(rect, false))?
                })
                .collect();
            if fields.len() > 1 {
                strongest(&fields)
            } else {
                fields.pop()
            }
        })
    }
}

/// The pixels of tiles `keys` inside `all`, those side by side in a row
/// as one rectangle.
fn runs(mut keys: Vec<TileKey>, all: PixelRect) -> Vec<PixelRect> {
    keys.sort_unstable();
    keys.dedup();
    let mut out: Vec<PixelRect> = Vec::new();
    for key in keys {
        let [x, y] = key.origin();
        let tile = PixelRect {
            x0: x,
            y0: y,
            x1: x + TILE,
            y1: y + TILE,
        };
        let tile = tile.meet(all);
        if tile.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.y0 == tile.y0 && last.x1 == tile.x0 => last.x1 = tile.x1,
            _ => out.push(tile),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_beside_each_other_are_one_part_and_none_lies_outside() {
        let all = PixelRect {
            x0: 0,
            y0: 0,
            x1: 150,
            y1: 100,
        };
        let keys = [
            [0, 0],
            [1, 0],
            [2, 0],
            [0, 1],
            [2, 1],
            [-1, 0],
            [3, 1],
            [0, 2],
        ]
        .map(|[x, y]| TileKey { x, y })
        .to_vec();
        let rect = |x0, y0, x1, y1| PixelRect { x0, y0, x1, y1 };
        assert_eq!(
            runs(keys, all),
            [
                rect(0, 0, 150, 64),
                rect(0, 64, 64, 100),
                rect(128, 64, 150, 100),
            ]
        );
    }
}
