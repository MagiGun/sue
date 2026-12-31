//! The paper's heights under a stroke, kept once worked out.
//!
//! A height is several readings of the paper mixed, and a pixel of a
//! stroke asks for it often: under every dab, and each time its tile is
//! shown while the pen moves on. The paper lies still under one stroke,
//! so the first answer is the answer.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use super::Texture;
use crate::buffer::{TILE, TileKey};

const SIDE: usize = TILE as usize;

/// How many tiles are kept, 64 MB of them. A longer stroke starts over:
/// it does not come back to its beginning often.
const MOST: usize = 4096;

/// The heights under the pixels of one tile, worked out row by row as
/// they are asked for.
#[derive(Debug)]
pub(crate) struct Sheet {
    corner: [i32; 2],
    rows: [OnceLock<Box<[f32; SIDE]>>; SIDE],
}

impl Sheet {
    fn new(key: TileKey) -> Self {
        Self {
            corner: key.origin(),
            rows: [const { OnceLock::new() }; SIDE],
        }
    }

    /// The heights of row `y` of the layer, a row of this tile.
    fn row(&self, texture: &Texture<'_>, y: i32) -> &[f32; SIDE] {
        let [left, top] = self.corner;
        self.rows[(y - top) as usize].get_or_init(|| {
            let mut row = Box::new([0.0; SIDE]);
            for (x, height) in (left..).zip(row.iter_mut()) {
                *height = texture.under([x as f32 + 0.5, y as f32 + 0.5]);
            }
            row
        })
    }
}

/// The sheets of one stroke. Every thread that works on it reads and
/// fills the same ones.
#[derive(Debug, Default)]
pub(super) struct Sheets {
    tiles: RwLock<HashMap<TileKey, Arc<Sheet>>>,
}

impl Sheets {
    fn sheet(&self, key: TileKey) -> Arc<Sheet> {
        let tiles = self.tiles.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(sheet) = tiles.get(&key) {
            return Arc::clone(sheet);
        }
        drop(tiles);
        let mut tiles = self.tiles.write().unwrap_or_else(PoisonError::into_inner);
        if tiles.len() >= MOST {
            tiles.clear();
        }
        Arc::clone(
            tiles
                .entry(key)
                .or_insert_with(|| Arc::new(Sheet::new(key))),
        )
    }
}

impl Texture<'_> {
    /// The paper under tile `key`, for [`Self::apply_on`].
    pub(crate) fn sheet(&self, key: TileKey) -> Arc<Sheet> {
        match self.sheets {
            Some(sheets) => sheets.sheet(key),
            None => Arc::new(Sheet::new(key)),
        }
    }

    /// [`Self::apply`] at the center of layer pixel `(x, y)`, which lies
    /// on `sheet`.
    pub(crate) fn apply_on(&self, sheet: &Sheet, coverage: f32, x: i32, y: i32) -> f32 {
        let strength = self.strength_at([x as f32 + 0.5, y as f32 + 0.5]);
        let height = || sheet.row(self, y)[(x - sheet.corner[0]) as usize];
        self.lay(coverage, strength, height)
    }

    /// The coverage of the pixels of row `y` from column `x0` on broken
    /// up by the paper: [`Self::apply_with`] for each that has any, with
    /// the strength `strength` gives for its center.
    pub(crate) fn apply_row(
        &self,
        y: i32,
        x0: i32,
        cover: &mut [f32],
        strength: impl Fn([f32; 2]) -> f32,
    ) {
        let mut x = x0;
        let mut rest = cover;
        while !rest.is_empty() {
            let key = TileKey::of_pixel(x, y);
            let from = (x - key.origin()[0]) as usize;
            let (part, after) = rest.split_at_mut(rest.len().min(SIDE - from));
            if part.iter().any(|&c| c > 0.0) {
                let sheet = self.sheet(key);
                let heights = &sheet.row(self, y)[from..];
                for ((px, c), &height) in (x..).zip(part.iter_mut()).zip(heights) {
                    if *c > 0.0 {
                        let strength = strength([px as f32 + 0.5, y as f32 + 0.5]);
                        *c = self.lay(*c, strength, || height);
                    }
                }
            }
            x += part.len() as i32;
            rest = after;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::paint::{PaperChoice, TextureChoice};
    use crate::texture::{Paper, StrokeTexture, TextureSettings};

    /// A row of pixels gets what each would by itself, also in a stroke
    /// painted larger than it was drawn, and after it was made larger
    /// nothing of the smaller one is left.
    #[test]
    fn a_row_is_the_pixels_one_by_one_at_every_size() {
        let paper = Paper::builtin("grain").expect("the paper");
        let choice = TextureChoice {
            paper: PaperChoice::Builtin("grain".into()),
            settings: TextureSettings::default(),
        };
        let mut stroke = StrokeTexture::new(paper.into(), &choice, 30.0, 5);
        let mut rows = Vec::new();
        for by in [1.0, 4.0] {
            stroke.enlarge(by);
            let texture = stroke.texture();
            let mut row = [0.7_f32; 100];
            texture.apply_all(-3, -40, &mut row);
            for (x, &had) in (-40..).zip(&row) {
                let alone = texture.apply(0.7, [x as f32 + 0.5, -2.5]);
                assert_eq!(had.to_bits(), alone.to_bits(), "{x} at {by}");
            }
            rows.push(row);
        }
        assert_ne!(rows[0], rows[1]);
    }
}
