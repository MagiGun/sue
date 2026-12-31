//! Finding and lifting what a transform moves: only what is drawn on is
//! read, and only what is lifted is copied.

use std::sync::{Mutex, PoisonError};

use sue_core::RasterTile2D;
use sue_core::pixels::in_bands;

use super::carry::{Rect, blocks};
use crate::depth::Region;
use crate::select::Selection;

/// Which part of a layer is meant: a selection of the picture, and where
/// the layer starts in the picture.
pub type Shape<'a> = (&'a Selection, [i64; 2]);

/// Layer pixels as pixels of the picture.
fn in_picture(rect: Rect, offset: [i64; 2]) -> [i64; 4] {
    [0, 1, 2, 3].map(|i| i64::from(rect[i]) + offset[i % 2])
}

/// Where a layer (straight RGBA) is drawn on, as `[x0, y0, x1, y1]`, under
/// `shape` alone if there is one. `None` when nowhere.
#[must_use]
pub fn ink(raster: &RasterTile2D, shape: Option<Shape<'_>>) -> Option<Rect> {
    let size = [raster.width(), raster.height()];
    let area = match shape {
        None => [0, 0, size[0], size[1]],
        Some((selection, offset)) => {
            let bounds = selection.bounds()?;
            [0, 1, 2, 3].map(|i| {
                (i64::from(bounds[i]) - offset[i % 2]).clamp(0, i64::from(size[i % 2])) as u32
            })
        }
    };
    if area[0] >= area[2] || area[1] >= area[3] {
        return None;
    }
    let bytes = raster.bytes()?;
    let fine = raster.fine();
    let stride = size[0] as usize * 4;
    let mut tiles: Vec<Rect> = blocks(area, size)
        .filter(|tile| !raster.is_blank_over(*tile))
        .map(|tile| crossing(tile, area))
        .collect();
    // From the outside in: what lies between places already found drawn
    // on need not be read.
    tiles.sort_by_key(|tile| {
        let near = [
            tile[0] - area[0],
            tile[1] - area[1],
            area[2] - tile[2],
            area[3] - tile[3],
        ];
        near.into_iter().min()
    });
    let found: Mutex<Option<Rect>> = Mutex::new(None);
    let known = || *found.lock().unwrap_or_else(PoisonError::into_inner);
    in_bands(&mut tiles, 4, |_, tiles| {
        for tile in tiles {
            if known().is_some_and(|known| crossing(known, *tile) == *tile) {
                continue;
            }
            let mask = match shape {
                None => None,
                Some((selection, offset)) => {
                    let there = in_picture(*tile, offset);
                    match selection.even_over(there) {
                        Some(0) => continue,
                        Some(_) => None,
                        None => Some(selection.part(there)),
                    }
                }
            };
            let across = (tile[2] - tile[0]) as usize;
            let mut here: Option<Rect> = None;
            for y in tile[1]..tile[3] {
                let at = y as usize * stride + tile[0] as usize * 4;
                let line = (y - tile[1]) as usize * across;
                let drawn = |x: &usize| {
                    let at = at + x * 4 + 3;
                    (bytes[at] != 0 || fine.is_some_and(|fine| fine[at] != 0))
                        && mask.as_ref().is_none_or(|mask| mask[line + x] != 0)
                };
                let Some(first) = (0..across).find(drawn) else {
                    continue;
                };
                let last = (first..across).rfind(drawn).unwrap_or(first);
                let row = [tile[0] + first as u32, y, tile[0] + last as u32 + 1, y + 1];
                here = Some(here.map_or(row, |here| around(here, row)));
            }
            if let Some(here) = here {
                let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
                *found = Some(found.map_or(here, |found| around(found, here)));
            }
        }
    });
    known()
}

/// What two rectangles share; one with no pixels when they do not meet.
pub(super) fn crossing(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a[0].max(b[0]), a[1].max(b[1]));
    [x0, y0, a[2].min(b[2]).max(x0), a[3].min(b[3]).max(y0)]
}

/// The smallest rectangle round both.
pub(super) fn around(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// The pixels of `rect` that `shape` takes off a layer, and what it leaves
/// there: `None` when that is nothing.
pub(super) fn split<S: Region>(
    raster: &RasterTile2D,
    rect: Rect,
    shape: Option<Shape<'_>>,
) -> Option<(Vec<S>, Option<Vec<S>>)> {
    let mut piece = S::read_in(raster, rect)?;
    let Some((selection, offset)) = shape else {
        return Some((piece, None));
    };
    let there = in_picture(rect, offset);
    if selection.even_over(there) == Some(u8::MAX) {
        return Some((piece, None));
    }
    let mask = selection.part(there);
    let mut rest = vec![S::ZERO; piece.len()];
    let across = (rect[2] - rect[0]) as usize;
    let band = across * 64;
    let mut bands: Vec<(&mut [S], &mut [S])> = piece
        .chunks_mut(band * 4)
        .zip(rest.chunks_mut(band * 4))
        .collect();
    in_bands(&mut bands, 1, |at, bands| {
        for (piece, rest) in bands {
            let pixels = piece.as_chunks_mut::<4>().0.iter_mut();
            let left = rest.as_chunks_mut::<4>().0.iter_mut();
            for ((pixel, left), share) in pixels.zip(left).zip(&mask[at * band..]) {
                match *share {
                    0 => std::mem::swap(pixel, left),
                    u8::MAX => {}
                    share => {
                        let share = f32::from(share) / 255.0;
                        let [r, g, b, alpha] = *pixel;
                        *pixel = [r, g, b, S::round(alpha.level() * share)];
                        *left = [r, g, b, S::round(alpha.level() * (1.0 - share))];
                    }
                }
            }
        }
    });
    Some((piece, Some(rest)))
}

#[cfg(test)]
mod tests {
    use sue_core::PixelFormat;

    use super::*;
    use crate::select::Op;

    #[test]
    fn the_ink_is_found_pixel_by_pixel() {
        let size = [700_u32, 540];
        let mut raster = RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8).unwrap();
        assert_eq!(ink(&raster, None), None);
        for [x, y] in [[37, 300], [612, 301], [255, 77], [256, 471]] {
            let at = (y * size[0] + x) as usize * 4;
            let bytes = raster.bytes_mut_in([x, y, 1, 1]).unwrap();
            bytes[at..at + 4].copy_from_slice(&[9, 8, 7, 1]);
        }
        assert_eq!(ink(&raster, None), Some([37, 77, 613, 472]));
        // Under a selection, on a layer that starts elsewhere.
        let mut shape = Selection::new(400, 400);
        shape.rect([0, 0, 300, 400], Op::Replace);
        assert_eq!(
            ink(&raster, Some((&shape, [-30, 5]))),
            Some([37, 77, 256, 301])
        );
        assert_eq!(ink(&raster, Some((&shape, [500, 0]))), None);
        assert_eq!(
            ink(&raster, Some((&Selection::new(400, 400), [0, 0]))),
            None
        );
    }

    #[test]
    fn a_feathered_piece_and_its_rest_make_the_layer() {
        let bytes: Vec<u8> = (0..40 * 30).flat_map(|i| [i as u8, 40, 90, 255]).collect();
        let raster = RasterTile2D::from_bytes(40, 30, PixelFormat::Rgba8, bytes).unwrap();
        let mut shape = Selection::new(40, 30);
        shape.ellipse([5.0, 5.0, 33.0, 25.0], Op::Replace);
        let shape = (&shape, [0, 0]);
        let rect = ink(&raster, Some(shape)).unwrap();
        assert_eq!(Some(rect), shape.0.bounds());
        let (piece, rest) = split::<u8>(&raster, rect, Some(shape)).unwrap();
        let rest = rest.unwrap();
        let [x0, y0, x1, y1] = rect;
        let mut at = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                assert_eq!(piece[at + 3], shape.0.value(x, y));
                assert_eq!(piece[at + 3] + rest[at + 3], 255);
                at += 4;
            }
        }
        // All of it under a selection of everything: nothing stays.
        let all = Selection::all(40, 30);
        let (piece, rest) = split::<u8>(&raster, [0, 0, 40, 30], Some((&all, [0, 0]))).unwrap();
        assert!(Some(piece.as_slice()) == raster.bytes() && rest.is_none());
    }
}
