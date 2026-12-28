//! Store a local Auto Paint Frames correction as reversible Gray8 patches.
//! A size change or an expensive delta keeps the component-swap path.

use sue_core::{
    EntityId, PixelFormat, RasterTile2D,
    txn::{RasterEdit, RasterPatch},
};

// Limit both the scan and retained history for a single drawing. A
// component swap retains one full buffer. A patch retains both sides,
// two allocations and a rectangle descriptor.
const MAX_SCAN: usize = 16 << 20;
const MAX_HISTORY: usize = 1 << 20;
const MAX_RECTS: usize = 512;
const RECT_COST: usize = size_of::<RasterPatch>() + 64;

pub(super) fn patch(id: EntityId, old: &RasterTile2D, new: &RasterTile2D) -> Option<RasterEdit> {
    if old.format() != PixelFormat::Gray8
        || new.format() != PixelFormat::Gray8
        || old.width() != new.width()
        || old.height() != new.height()
    {
        return None;
    }
    let (before, after) = (old.bytes()?, new.bytes()?);
    let (width, height) = (old.width() as usize, old.height() as usize);
    let len = before.len();
    if !(3 * RECT_COST..=MAX_SCAN).contains(&len) || std::ptr::eq(before, after) {
        return None;
    }
    let label = tr!("color-pins-paint");
    let mut remaining = (len / 3)
        .min(MAX_HISTORY)
        .checked_sub(size_of::<RasterEdit>() + label.capacity() + 32)?;
    let edge = match len {
        ..=4096 => 8,
        4097..=1_048_576 => 16,
        _ => 32,
    };
    // First plan disjoint rectangles. Distant edits must not retain the
    // unchanged interior between them. Copy no pixels until the entire
    // plan fits the budget, including the very last partial band.
    let mut rects = Vec::<[u32; 4]>::new();
    for y in (0..height).step_by(edge) {
        let bottom = (y + edge).min(height);
        let band = y * width..bottom * width;
        if before[band.clone()] == after[band] {
            continue;
        }
        for x in (0..width).step_by(edge) {
            let cell = [x, y, (x + edge).min(width), bottom];
            let Some([left, top, w, h]) = changed(before, after, width, cell) else {
                continue;
            };
            remaining = remaining.checked_sub(2 * w as usize * h as usize)?;
            // Coalesce touching strips without introducing padding.
            if let Some([px, py, pw, ph]) = rects.last_mut() {
                if *py == top && *ph == h && *px + *pw == left {
                    *pw += w;
                    continue;
                }
                if *px == left && *pw == w && *py + *ph == top {
                    *ph += h;
                    continue;
                }
            }
            if rects.len() == MAX_RECTS {
                return None;
            }
            remaining = remaining.checked_sub(RECT_COST)?;
            rects.push([left, top, w, h]);
        }
    }
    if rects.is_empty() {
        return None;
    }
    let mut patches = Vec::with_capacity(rects.len());
    for rect @ [x, y, w, h] in rects {
        let prior = RasterPatch::read(old, x, y, w, h)?;
        patches.push(RasterPatch::capture(new, rect, prior)?);
    }
    Some(RasterEdit::new(id, label, patches))
}

// Smallest changed rectangle within a cell, in mask-local pixels.
fn changed(
    before: &[u8],
    after: &[u8],
    stride: usize,
    [x, y, right, bottom]: [usize; 4],
) -> Option<[u32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (right, bottom, x, y);
    for row in y..bottom {
        let range = row * stride + x..row * stride + right;
        let (a, b) = (&before[range.clone()], &after[range]);
        if a == b {
            continue;
        }
        if x0 > x {
            x0 = x0.min(x + a.iter().zip(b).position(|(l, r)| l != r)?);
        }
        if x1 < right {
            x1 = x1.max(x + a.iter().zip(b).rposition(|(l, r)| l != r)? + 1);
        }
        y0 = y0.min(row);
        y1 = row + 1;
    }
    (x0 < x1).then(|| [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

#[cfg(test)]
mod tests {
    use super::super::{Fill, TAG, apply, result_for};
    use super::*;
    use crate::{anim, doc};
    use sha2::{Digest, Sha256};
    use sue_core::{Arena, ReversibleTransaction, UndoStack, Value};

    fn gray(w: u32, h: u32) -> RasterTile2D {
        RasterTile2D::new(w, h, PixelFormat::Gray8).unwrap()
    }

    #[test]
    fn distant_corrections_and_partial_edges_round_trip_without_the_interior() {
        let mut old = gray(513, 259);
        for (index, byte) in old.bytes_mut().unwrap().iter_mut().enumerate() {
            *byte = index as u8;
        }
        let mut new = old.clone();
        for (x, y) in [
            (0, 0),
            (512, 258),
            (15, 15),
            (16, 16),
            (44, 17),
            (33, 24),
            (256, 112),
        ] {
            new.bytes_mut().unwrap()[y * 513 + x] ^= 0xa5;
        }
        let mut arena = Arena::new();
        let handle = arena.spawn("Mask", old.clone());
        let id = arena.get(handle).unwrap().id();
        let edit = patch(id, &old, &new).unwrap();
        assert_eq!(edit.id(), id);
        let retained = edit
            .patches()
            .iter()
            .map(|p| {
                assert_eq!(p.before.len(), p.width as usize * p.height as usize);
                assert_eq!(p.before.len(), p.after.len());
                RECT_COST + p.before.capacity() + p.after.capacity()
            })
            .sum::<usize>();
        assert!(retained < old.bytes().unwrap().len() / 32);
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(doc::raster(&arena, id), Some(&new));
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(doc::raster(&arena, id), Some(&old));
        assert!(history.redo(&mut arena).unwrap());
        assert_eq!(doc::raster(&arena, id), Some(&new));
    }

    #[test]
    fn long_straight_corrections_are_one_rectangle() {
        let old = gray(257, 129);
        for [x, y, w, h] in [[3_u32, 24, 254, 1], [17, 3, 1, 126]] {
            let mut new = old.clone();
            for row in y..y + h {
                let start = (row * 257 + x) as usize;
                new.bytes_mut().unwrap()[start..start + w as usize].fill(127);
            }
            let edit = patch(EntityId::new(), &old, &new).unwrap();
            let [p] = edit.patches() else {
                panic!("split strip")
            };
            assert_eq!([p.x, p.y, p.width, p.height], [x, y, w, h]);
        }
    }

    #[test]
    fn skip_identical_tiny_different_formats_resizes_and_costly_deltas() {
        let id = EntityId::new();
        let old = gray(128, 64);
        assert!(patch(id, &old, &old).is_none());
        assert!(patch(id, &old, &gray(128, 64)).is_none());
        let mut resized = gray(64, 128);
        resized.bytes_mut().unwrap()[0] = 255;
        assert!(patch(id, &old, &resized).is_none());
        let mut rgba = RasterTile2D::new(128, 64, PixelFormat::Rgba8).unwrap();
        rgba.bytes_mut().unwrap()[0] = 1;
        assert!(patch(id, &old, &rgba).is_none());
        assert!(patch(id, &rgba, &old).is_none());
        let mut tiny = gray(8, 8);
        tiny.bytes_mut().unwrap()[1] = 1;
        assert!(patch(id, &gray(8, 8), &tiny).is_none());
        let mut dense = old.clone();
        dense.bytes_mut().unwrap().fill(255);
        assert!(patch(id, &old, &dense).is_none());
        let mut scattered = gray(1024, 1024);
        for row in scattered.bytes_mut().unwrap().chunks_mut(1024).step_by(32) {
            for pixel in row.iter_mut().step_by(32) {
                *pixel = 255;
            }
        }
        assert!(patch(id, &gray(1024, 1024), &scattered).is_none());
    }

    fn checked_tag(arena: &Arena, layer: EntityId, mask: EntityId) -> Value {
        let tile = doc::raster(arena, mask).unwrap();
        let tag = arena.get_by_id(layer).unwrap().property(TAG).unwrap();
        let Value::List(fields) = tag else {
            panic!("expected generated fill")
        };
        let digest = Sha256::digest(tile.bytes().unwrap()).to_vec();
        assert_eq!(fields.last(), Some(&Value::Bytes(digest)));
        tag.clone()
    }

    #[test]
    fn refreshing_a_fill_reverses_the_mask_and_tag_and_keeps_untouched_save_tiles() {
        let mut arena = Arena::new();
        let (mut create, page) = doc::create(&doc::NewPicture {
            width: 520,
            height: 32,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        anim::new_timeline(&arena, page, 12, 4)
            .apply(&mut arena)
            .unwrap();
        let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
        let (mut add, ink) = anim::new_cel(&arena, page, folder, 0).unwrap();
        add.apply(&mut arena).unwrap();
        let mut fill = Fill {
            ink,
            id: 9,
            color: [30, 10, 80, 255],
            swatch: None,
            spans: (0..32).map(|y| [y, 0, 520]).collect(),
        };
        apply(&arena, page, std::slice::from_ref(&fill))
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let layer = result_for(&arena, ink, 9).unwrap();
        let mask = doc::mask_of(&arena, layer).unwrap();
        let before = checked_tag(&arena, layer, mask);
        let original = doc::raster(&arena, mask).unwrap().clone();
        fill.spans[12] = [12, 0, 7];
        fill.spans.push([12, 8, 520]);
        let mut history = UndoStack::new();
        let edit = apply(&arena, page, &[fill]).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let after = checked_tag(&arena, layer, mask);
        assert_ne!(before, after);
        let changed = doc::raster(&arena, mask).unwrap();
        assert_eq!(changed.bytes().unwrap()[12 * 520 + 7], 0);
        assert_ne!(changed.tile_revisions()[0], original.tile_revisions()[0]);
        assert_eq!(
            &changed.tile_revisions()[1..],
            &original.tile_revisions()[1..]
        );
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(doc::raster(&arena, mask), Some(&original));
        assert_eq!(checked_tag(&arena, layer, mask), before);
        assert!(history.redo(&mut arena).unwrap());
        assert_eq!(checked_tag(&arena, layer, mask), after);
    }
}
