//! Where the paint of a layer is.

use sue_core::txn::RasterPatch;
use sue_core::{PixelFormat, RasterTile2D};

use crate::composite::each_index;
use crate::depth;
use crate::transform::blocks;

/// The smallest area that holds both.
fn join(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// The smallest `[x0, y0, x1, y1]` that holds every pixel of `raster`
/// that is not clear, `None` when all are. Only the outermost tiles with
/// paint are gone through, the rest up to their first painted pixel.
#[must_use]
pub fn inked(raster: &RasterTile2D) -> Option<[u32; 4]> {
    if raster.format() != PixelFormat::Rgba8 {
        return None;
    }
    let pixels = raster.bytes()?.as_chunks::<4>().0;
    let size = [raster.width(), raster.height()];
    let row = |y: u32, [x0, x1]: [u32; 2]| {
        let line = y as usize * size[0] as usize;
        &pixels[line + x0 as usize..line + x1 as usize]
    };
    let marked = |pixel: &[u8; 4]| pixel[3] > 0;
    let tiles: Vec<_> = blocks([0, 0, size[0], size[1]], size).collect();
    let painted = each_index(tiles.len(), |index| {
        let tile @ [x0, y0, x1, y1] = tiles[index];
        !raster.is_blank_over(tile) && (y0..y1).any(|y| row(y, [x0, x1]).iter().any(marked))
    });
    let tiles = || tiles.iter().zip(&painted).filter(|(_, on)| **on);
    let [left, top, right, bottom] = tiles().map(|(tile, _)| *tile).reduce(join)?;
    tiles()
        .filter(|(tile, _)| {
            tile[0] == left || tile[1] == top || tile[2] == right || tile[3] == bottom
        })
        .filter_map(|([x0, y0, x1, y1], _)| {
            (*y0..*y1)
                .filter_map(|y| {
                    let row = row(y, [*x0, *x1]);
                    let first = row.iter().position(marked)? as u32;
                    let last = row.iter().rposition(marked)? as u32;
                    Some([x0 + first, y, x0 + last + 1, y + 1])
                })
                .reduce(join)
        })
        .reduce(join)
}

/// The smallest patch that turns the paint of `before` into that of
/// `after`, two states of one layer, looked for only where either has
/// some. `None` when they show the same.
#[must_use]
pub fn repainted(before: &RasterTile2D, after: &RasterTile2D) -> Option<RasterPatch> {
    let inked = [before, after].into_iter().filter_map(inked);
    let [x0, y0, x1, y1] = inked.reduce(join)?;
    let cut = |raster: &RasterTile2D| raster.cut([x0, y0, x1 - x0, y1 - y0]);
    let patch = depth::patch(&cut(before)?, &cut(after)?)?;
    Some(RasterPatch {
        x: x0 + patch.x,
        y: y0 + patch.y,
        ..patch
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_is_held_to_the_pixel_on_every_side() {
        let size = [900, 700];
        let mut raster = RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8).unwrap();
        assert_eq!(inked(&raster), None);
        let mut paint = |x: u32, y: u32, pixel: [u8; 4]| {
            let bytes = raster.bytes_mut_in([x, y, 1, 1]).unwrap();
            let at = (y * size[0] + x) as usize * 4;
            bytes[at..at + 4].copy_from_slice(&pixel);
            inked(&raster)
        };
        // A clear pixel counts for nothing, whatever color it has.
        assert_eq!(paint(3, 2, [9, 9, 9, 0]), None);
        assert_eq!(paint(300, 400, [0, 0, 0, 1]), Some([300, 400, 301, 401]));
        assert_eq!(paint(899, 410, [0, 0, 0, 255]), Some([300, 400, 900, 411]));
        assert_eq!(paint(290, 699, [5, 5, 5, 255]), Some([290, 400, 900, 700]));
        assert_eq!(paint(600, 255, [5, 5, 5, 255]), Some([290, 255, 900, 700]));
    }

    #[test]
    fn a_patch_reaches_from_the_old_paint_to_the_new() {
        let page = |at: Option<[u32; 2]>| {
            let mut raster = RasterTile2D::blank(900, 700, PixelFormat::Rgba8).unwrap();
            if let Some([x, y]) = at {
                let bytes = raster.bytes_mut_in([x, y, 2, 1]).unwrap();
                let at = (y * 900 + x) as usize * 4;
                bytes[at..at + 8].fill(200);
            }
            raster
        };
        let (was, now) = (page(Some([40, 50])), page(Some([600, 300])));
        let patch = repainted(&was, &now).unwrap();
        let area = [patch.x, patch.y, patch.width, patch.height];
        assert_eq!(area, [40, 50, 562, 251]);
        assert_eq!(patch.before[..8], [200; 8]);
        assert_eq!(patch.after[patch.after.len() - 8..], [200; 8]);
        assert!(repainted(&was, &was.clone()).is_none());
        assert!(repainted(&page(None), &page(None)).is_none());
        assert_eq!(repainted(&page(None), &now).unwrap().width, 2);
    }
}
