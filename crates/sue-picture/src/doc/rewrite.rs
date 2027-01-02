//! Edits that change a part of a layer: they read, copy and keep for undo
//! only that part, so what they cost follows it and not the size of the
//! canvas.

use std::sync::atomic::{AtomicBool, Ordering};

use sue_core::pixels::{TILE_SIZE, in_bands};
use sue_core::txn::{RasterEdit, RasterPatch, ReplaceComponent};
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};

use super::{Edit, raster_to_edit, rewrite_deep};
use crate::composite::each_index;
use crate::depth::{Pixels, Region};
use crate::select::Selection;
use crate::transform::blocks;

/// The side of the blocks a large change is kept in: what lies in a block
/// that did not change is not kept.
const BLOCK: u32 = 512;

/// [`rewrite_deep`] of the layer pixels `area` (`[x0, y0, x1, y1]`) alone:
/// `change` is given those, as wide and as tall as `area` reaches inside
/// the layer, and so not the pixels round them.
///
/// # Errors
/// As [`rewrite_deep`].
fn rewrite_in(
    arena: &Arena,
    layer: EntityId,
    label: &str,
    area: [i64; 4],
    change: impl FnOnce(Pixels<'_>, [u32; 4]),
) -> Result<Option<RasterEdit>, String> {
    let source = raster_to_edit(arena, layer).ok_or(tr!("only-raster-layers-can-change"))?;
    let held = |v: i64, most: u32| v.clamp(0, i64::from(most)) as u32;
    let [x0, y0, x1, y1] = [
        held(area[0], source.width()),
        held(area[1], source.height()),
        held(area[2], source.width()),
        held(area[3], source.height()),
    ];
    if x0 >= x1 || y0 >= y1 {
        return Ok(None);
    }
    let gray = source.format() == PixelFormat::Gray8;
    if source.is_deep() || !(gray || source.format() == PixelFormat::Rgba8) {
        return whole(arena, layer, label, [x0, y0, x1, y1], change);
    }
    let size = [x1 - x0, y1 - y0];
    let before = RasterPatch::read(&source, x0, y0, size[0], size[1])
        .ok_or_else(|| tr!("layer-not-8-bit"))?;
    let after = if gray {
        // A mask: `change` works on it as white whose alpha is how much
        // shows, as in `rewrite`.
        let white = |value: &u8| [u8::MAX, u8::MAX, u8::MAX, *value];
        let mut work: Vec<u8> = before.iter().flat_map(white).collect();
        change(Pixels::Bytes(&mut work), [x0, y0, x1, y1]);
        let pixels = work.as_chunks::<4>().0;
        pixels.iter().map(|pixel| pixel[3]).collect()
    } else {
        let mut work = before.clone();
        change(Pixels::Bytes(&mut work), [x0, y0, x1, y1]);
        work
    };
    let patches = patches(&source, [x0, y0], size, &before, &after);
    Ok((!patches.is_empty()).then(|| RasterEdit::new(layer, label, patches)))
}

/// The pixels [`rewrite_where`] hands out and the shape over them.
#[derive(Clone, Copy, Debug)]
pub struct Covered<'a> {
    /// The picture pixel the first of them is.
    pub at: [i64; 2],
    /// How wide and how tall they are.
    pub size: [u32; 2],
    /// How much of each the shape covers, row by row; empty when there is
    /// no shape.
    pub mask: &'a [u8],
}

/// The edit of what `shape`, in the picture, covers of the layer, which
/// starts at `offset` in the picture. `change` is given the pixels a tile
/// at a time, from several threads, and so must do with each what it does
/// whatever lies round it.
///
/// # Errors
/// As [`rewrite_deep`].
pub fn rewrite_where(
    arena: &Arena,
    layer: EntityId,
    label: &str,
    offset: [i64; 2],
    shape: &Selection,
    change: impl Fn(Pixels<'_>, Covered<'_>) + Sync,
) -> Result<Option<Edit>, String> {
    rewrite_over(arena, layer, label, offset, Some(shape), change)
}

/// [`rewrite_where`], or, without a shape, the edit of all of the layer.
///
/// # Errors
/// As [`rewrite_deep`].
pub fn rewrite_over(
    arena: &Arena,
    layer: EntityId,
    label: &str,
    offset: [i64; 2],
    shape: Option<&Selection>,
    change: impl Fn(Pixels<'_>, Covered<'_>) + Sync,
) -> Result<Option<Edit>, String> {
    let source = raster_to_edit(arena, layer).ok_or(tr!("only-raster-layers-can-change"))?;
    let in_picture = |rect: [u32; 4]| [0, 1, 2, 3].map(|i| i64::from(rect[i]) + offset[i % 2]);
    let work = |pixels: Pixels<'_>, rect: [u32; 4]| {
        let place = in_picture(rect);
        let mask = shape.map(|shape| shape.part(place)).unwrap_or_default();
        let over = Covered {
            at: [place[0], place[1]],
            size: [rect[2] - rect[0], rect[3] - rect[1]],
            mask: &mask,
        };
        change(pixels, over);
    };
    let size = [source.width(), source.height()];
    let on_layer = match shape {
        Some(shape) => {
            let area = shape.bounds().unwrap_or_default();
            [0, 1, 2, 3].map(|i| i64::from(area[i]) - offset[i % 2])
        }
        None => [0, 0, i64::from(size[0]), i64::from(size[1])],
    };
    if source.format() != PixelFormat::Rgba8 {
        let edit = rewrite_in(arena, layer, label, on_layer, work)?;
        return Ok(edit.map(|edit| Edit::new(label).then(edit)));
    }
    let on_layer = [0, 1, 2, 3].map(|i| on_layer[i].clamp(0, i64::from(size[i % 2])) as u32);
    let covered =
        |tile: &[u32; 4]| shape.is_none_or(|shape| shape.even_over(in_picture(*tile)) != Some(0));
    let tiles = blocks(on_layer, size).filter(covered).collect();
    Ok(change_tiles(&source, layer, label, tiles, work))
}

/// The edit that has `change` work on `tiles` of a layer whose pixels are
/// `source` (some of its 256 pixel tiles), each on its own and several at
/// once. A change of much of the layer keeps the layer as it was for undo,
/// whose tiles that did not change take no memory; one of less keeps the
/// pixels it changed. `None` when no pixel changed.
pub(super) fn change_tiles(
    source: &RasterTile2D,
    layer: EntityId,
    label: &str,
    tiles: Vec<[u32; 4]>,
    change: impl Fn(Pixels<'_>, [u32; 4]) + Sync,
) -> Option<Edit> {
    if tiles.is_empty() {
        return None;
    }
    let size = [source.width(), source.height()];
    let much = tiles.len() * 4 >= blocks([0, 0, size[0], size[1]], size).count().max(8);
    if much {
        let after = with_tiles(source, &tiles, change)?;
        return Some(Edit::new(label).then(ReplaceComponent::new(layer, after, label)));
    }
    let made = each_index(tiles.len(), |index| {
        let [x0, y0, x1, y1] = tiles[index];
        let size = [x1 - x0, y1 - y0];
        if source.is_deep() {
            // Apart, so that a large layer is not copied for a few tiles.
            let before = source.cut([x0, y0, size[0], size[1]])?;
            let own = [0, 0, size[0], size[1]];
            let (mut work, mut after) = (u16::read_in(&before, own)?, before.clone());
            change(Pixels::Deep(&mut work), tiles[index]);
            u16::write_in(&mut after, own, &work);
            let patch = crate::depth::patch(&before, &after)?;
            return Some(vec![RasterPatch {
                x: x0 + patch.x,
                y: y0 + patch.y,
                ..patch
            }]);
        }
        let before = RasterPatch::read(source, x0, y0, size[0], size[1])?;
        let mut after = before.clone();
        change(Pixels::Bytes(&mut after), tiles[index]);
        Some(patches(source, [x0, y0], size, &before, &after))
    });
    let patches: Vec<RasterPatch> = made.into_iter().flatten().flatten().collect();
    (!patches.is_empty()).then(|| Edit::new(label).then(RasterEdit::new(layer, label, patches)))
}

/// `source` with `change` worked on `tiles` of it (some of its 256 pixel
/// tiles, in the order of [`blocks`]), each on its own and several at
/// once. `None` when no pixel changed.
pub(super) fn with_tiles(
    source: &RasterTile2D,
    tiles: &[[u32; 4]],
    change: impl Fn(Pixels<'_>, [u32; 4]) + Sync,
) -> Option<RasterTile2D> {
    let mut after = source.clone();
    let changed = AtomicBool::new(false);
    if source.is_deep() {
        // Its samples lie in two buffers: worked out by many threads, put
        // in place by this one.
        for some in tiles.chunks(sue_core::threads_to_share() * 4) {
            let made = each_index(some.len(), |index| {
                let mut work = u16::read_in(source, some[index])?;
                let before = work.clone();
                change(Pixels::Deep(&mut work), some[index]);
                (work != before).then_some(work)
            });
            for (tile, made) in some.iter().zip(made) {
                if let Some(made) = made {
                    u16::write_in(&mut after, *tile, &made);
                    changed.store(true, Ordering::Relaxed);
                }
            }
        }
        return changed.into_inner().then_some(after);
    }
    let sides = |[x0, y0, x1, y1]: [u32; 4]| [x0, y0, x1 - x0, y1 - y0];
    let pixel = source.format().bytes_per_pixel();
    let bytes = after.bytes_mut_over(tiles.iter().copied().map(sides))?;
    let stride = source.width() as usize * pixel;
    in_bands(bytes, stride * TILE_SIZE as usize, |band, rows| {
        let top = band as u32 * TILE_SIZE;
        // Rows of tiles one after the other, as `blocks` gives them.
        let from = tiles.partition_point(|tile| tile[1] < top);
        for tile in tiles[from..].iter().take_while(|tile| tile[1] == top) {
            let [x0, y0, x1, y1] = *tile;
            let across = (x1 - x0) as usize * pixel;
            let line = |y: u32| {
                let at = (y - top) as usize * stride + x0 as usize * pixel;
                at..at + across
            };
            let mut work = Vec::with_capacity(across * (y1 - y0) as usize);
            for y in y0..y1 {
                work.extend_from_slice(&rows[line(y)]);
            }
            change(Pixels::Bytes(&mut work), *tile);
            for (y, made) in (y0..y1).zip(work.chunks(across)) {
                if rows[line(y)] != *made {
                    rows[line(y)].copy_from_slice(made);
                    changed.store(true, Ordering::Relaxed);
                }
            }
        }
    });
    changed.into_inner().then_some(after)
}

/// `rewrite_in` by way of the whole layer, for a layer of 16 bits a
/// channel, whose samples lie in two buffers.
fn whole(
    arena: &Arena,
    layer: EntityId,
    label: &str,
    [x0, y0, x1, y1]: [u32; 4],
    change: impl FnOnce(Pixels<'_>, [u32; 4]),
) -> Result<Option<RasterEdit>, String> {
    fn part<S: Copy>(
        pixels: &mut [S],
        width: usize,
        [x0, y0, x1, y1]: [u32; 4],
        change: impl FnOnce(&mut [S]),
    ) {
        let row = |y: u32| (y as usize * width + x0 as usize) * 4;
        let across = (x1 - x0) as usize * 4;
        let mut work: Vec<S> = Vec::with_capacity(across * (y1 - y0) as usize);
        for y in y0..y1 {
            work.extend_from_slice(&pixels[row(y)..row(y) + across]);
        }
        change(&mut work);
        for (y, line) in (y0..y1).zip(work.chunks(across)) {
            pixels[row(y)..row(y) + across].copy_from_slice(line);
        }
    }
    let area = [x0, y0, x1, y1];
    rewrite_deep(arena, layer, label, |pixels, width, _| match pixels {
        Pixels::Bytes(pixels) => part(pixels, width as usize, area, |work| {
            change(Pixels::Bytes(work), area);
        }),
        Pixels::Deep(pixels) => part(pixels, width as usize, area, |work| {
            change(Pixels::Deep(work), area);
        }),
    })
}

/// What turns `before` into `after`, the pixels of `raster` from `at` on,
/// `size` of them: in blocks, each as small as what changed in it.
fn patches(
    raster: &RasterTile2D,
    at: [u32; 2],
    size: [u32; 2],
    before: &[u8],
    after: &[u8],
) -> Vec<RasterPatch> {
    let pixel = raster.format().bytes_per_pixel();
    let stride = size[0] as usize * pixel;
    let mut out = Vec::new();
    for top in (0..size[1]).step_by(BLOCK as usize) {
        let bottom = (top + BLOCK).min(size[1]);
        for left in (0..size[0]).step_by(BLOCK as usize) {
            let right = (left + BLOCK).min(size[0]);
            let row = |y: u32, from: u32, to: u32| {
                let line = y as usize * stride;
                line + from as usize * pixel..line + to as usize * pixel
            };
            let differs = |y: u32| before[row(y, left, right)] != after[row(y, left, right)];
            let Some(first) = (top..bottom).find(|&y| differs(y)) else {
                continue;
            };
            let last = (first..bottom).rfind(|&y| differs(y)).unwrap_or(first);
            let (mut from, mut to) = (right, left);
            for y in first..=last {
                let line = row(y, left, right);
                let (a, b) = (&before[line.clone()], &after[line]);
                let (a, b) = (a.chunks(pixel), b.chunks(pixel));
                let mut changed = (left..right).zip(a.zip(b)).filter(|(_, (a, b))| a != b);
                if let Some((x, _)) = changed.next() {
                    from = from.min(x);
                    to = to.max(changed.next_back().map_or(x, |(x, _)| x) + 1);
                }
            }
            let cut = |pixels: &[u8]| {
                let rows = (first..=last).map(|y| &pixels[row(y, from, to)]);
                rows.flatten().copied().collect()
            };
            out.push(RasterPatch {
                x: at[0] + from,
                y: at[1] + first,
                width: to - from,
                height: last + 1 - first,
                before: cut(before),
                after: cut(after),
                fine: None,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use sue_core::{ReversibleTransaction, UndoStack};

    use super::super::{NewPicture, add_layer_pixels, create, raster};
    use super::*;

    /// A layer of `size` whose pixels are all different.
    fn layer(size: [u32; 2], deep: bool) -> (Arena, EntityId) {
        let mut arena = Arena::new();
        let (mut edit, picture) = create(&NewPicture {
            name: "Part".to_owned(),
            width: size[0],
            height: size[1],
            deep,
            ..NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        let pixels: Vec<u8> = (0..size[0] * size[1] * 4)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        let raster = RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels);
        let (mut spawn, id) =
            add_layer_pixels(&arena, picture, None, "Dots".to_owned(), raster.unwrap()).unwrap();
        spawn.apply(&mut arena).unwrap();
        (arena, id)
    }

    /// Turns the colors round where the picture's pixel `(x, y)` is on a
    /// coarse pattern.
    fn turn<S: sue_core::Depth>(pixels: &mut [S], [x0, y0, x1, _]: [u32; 4]) {
        let across = (x1 - x0) as usize;
        for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (x0 + (index % across) as u32, y0 + (index / across) as u32);
            if (x / 90 + y / 70).is_multiple_of(3) {
                pixel.reverse();
            }
        }
    }

    #[test]
    fn a_part_rewritten_is_the_layer_rewritten_there() {
        for (deep, area) in [
            (false, [40, 30, 700, 640]),
            (false, [-20, -9, 1300, 800]),
            (true, [40, 30, 200, 240]),
        ] {
            let size = if deep { [260, 250] } else { [1200, 700] };
            let (mut arena, id) = layer(size, deep);
            let was = raster(&arena, id).unwrap().clone();
            let mut undo = UndoStack::new();
            let edit = rewrite_in(&arena, id, "Turn", area, |pixels, part| {
                crate::at_depth!(pixels, pixels => turn(pixels, part));
            });
            undo.apply(&mut arena, edit.unwrap().unwrap()).unwrap();
            let now = raster(&arena, id).unwrap().clone();
            undo.undo(&mut arena).unwrap();
            assert_eq!(raster(&arena, id).unwrap().bytes(), was.bytes(), "undone");
            let whole = rewrite_deep(&arena, id, "Turn", |pixels, w, h| {
                crate::at_depth!(pixels, pixels => {
                    let mut all = pixels.to_vec();
                    turn(&mut all, [0, 0, w, h]);
                    for (index, (to, from)) in pixels.chunks_mut(4).zip(all.chunks(4)).enumerate() {
                        let x = (index % w as usize) as i64;
                        let y = (index / w as usize) as i64;
                        if x >= area[0] && x < area[2] && y >= area[1] && y < area[3] {
                            to.copy_from_slice(from);
                        }
                    }
                });
            });
            undo.apply(&mut arena, whole.unwrap().unwrap()).unwrap();
            assert_eq!(raster(&arena, id).unwrap().bytes(), now.bytes());
        }
    }

    #[test]
    fn a_change_keeps_only_the_blocks_it_is_in() {
        let (arena, id) = layer([1500, 1100], false);
        let edit = rewrite_in(&arena, id, "Dots", [0, 0, 1500, 1100], |pixels, _| {
            crate::at_depth!(pixels, pixels => {
                for at in [0, 1_099 * 1_500 + 1_499] {
                    let pixel = &mut pixels.as_chunks_mut::<4>().0[at];
                    pixel.rotate_left(1);
                }
            });
        });
        let edit = edit.unwrap().unwrap();
        let sizes: Vec<[u32; 4]> = edit
            .patches()
            .iter()
            .map(|patch| [patch.x, patch.y, patch.width, patch.height])
            .collect();
        assert_eq!(sizes, [[0, 0, 1, 1], [1_499, 1_099, 1, 1]]);
        let nothing = rewrite_in(&arena, id, "Nothing", [5, 5, 60, 60], |_, _| {});
        assert!(nothing.unwrap().is_none());
        let outside = rewrite_in(&arena, id, "Out", [1_500, 0, 1_600, 9], |_, _| panic!());
        assert!(outside.unwrap().is_none());
    }
}
