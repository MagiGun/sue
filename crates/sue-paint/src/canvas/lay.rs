//! A stroke of the brush engine laid straight into its rasters while the
//! pen is down, for the strokes the compositor's live view cannot show:
//! on a layer mask (its own `Gray8` pixels), inside a selection, on a
//! layer whose transparent pixels are locked, and with symmetry's
//! copies.
//!
//! The worker still lays the stroke's coverage on the pool ([`LiveView`]);
//! each frame the tiles it laid are painted here from the pixels they had
//! before the stroke, through the same row kernel the merge on lift uses
//! (`sue_brush::raster::kernel::paint_row`), with the selection's cover
//! and the copies' coverage taken in. So what a person sees is what stays,
//! and the lift records exactly what changed, as one undo step.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use sue_brush::buffer::{AREA, TILE, TileKey};
use sue_brush::raster::kernel::{Channel, Ink, paint_row};
use sue_brush::worker::LiveView;
use sue_core::txn::{RasterEdit, RasterPatch};
use sue_core::{Arena, Depth, EntityId, PixelFormat, RasterTile2D};

use crate::select::Selection;

/// One raster a stroke lays into.
#[derive(Debug)]
pub(crate) struct Target {
    /// The raster's entity (a layer, or a layer's mask).
    pub(crate) id: EntityId,
    /// Where the raster sits from the stroke's pixels: raster pixel `p`
    /// is stroke pixel `p + delta`.
    pub(crate) delta: [i64; 2],
    /// Its transparent pixels stay transparent, and its alpha as it is.
    pub(crate) lock: bool,
    /// Each tile's rectangle (raster pixels) and what it held before the
    /// stroke, by the stroke tile it lies under.
    before: HashMap<TileKey, ([u32; 4], RasterTile2D)>,
}

impl Target {
    /// `id`, at `delta` from the stroke's pixels.
    pub(crate) fn new(id: EntityId, delta: [i64; 2], lock: bool) -> Self {
        Self {
            id,
            delta,
            lock,
            before: HashMap::new(),
        }
    }
}

/// How a stroke is laid straight into its rasters (see the module).
#[derive(Debug)]
pub(crate) struct Lay {
    /// What the stroke lays.
    ink: Ink,
    /// The selection the stroke stays inside, in picture pixels, and
    /// where the stroke's pixel `(0, 0)` is in the picture.
    clip: Option<(Selection, [i64; 2])>,
    /// The rasters, the first the one the stroke is drawn on.
    pub(crate) targets: Vec<Target>,
}

impl Lay {
    /// A stroke laying `ink` into `targets`, inside `clip` when there is
    /// one (picture pixels, and the stroke's place in the picture).
    pub(crate) fn new(ink: Ink, clip: Option<(Selection, [i64; 2])>, targets: Vec<Target>) -> Self {
        Self { ink, clip, targets }
    }

    /// The coverage of stroke tile `key`, the most of every copy's, with
    /// the selection's cover taken in; `None` where nothing covers it.
    fn coverage(&self, key: TileKey, lives: &[Arc<LiveView>]) -> Option<Vec<u16>> {
        let mut out = vec![0_u16; AREA];
        let mut one = vec![0_u16; AREA];
        let mut any = false;
        for live in lives {
            if live.tile_coverage(key, &mut one) {
                any = true;
                for (most, &c) in out.iter_mut().zip(&one) {
                    *most = (*most).max(c);
                }
            }
        }
        if let Some((selection, place)) = &self.clip
            && any
        {
            let [ox, oy] = key.origin();
            let (x, y) = (i64::from(ox) + place[0], i64::from(oy) + place[1]);
            let tile = [x, y, x + i64::from(TILE), y + i64::from(TILE)];
            match selection.even_over(tile) {
                Some(u8::MAX) => {}
                Some(0) => out.fill(0),
                _ => {
                    for (value, cover) in out.iter_mut().zip(selection.part(tile)) {
                        *value = (f32::from(*value) * f32::from(cover) / 255.0).round() as u16;
                    }
                }
            }
        }
        any.then_some(out)
    }

    /// Paints stroke tiles `keys` into the targets' rasters in `arena`
    /// from what they held before the stroke, with the coverage `lives`
    /// show now. Answers the picture rectangles that changed, `[x0, y0,
    /// x1, y1]`, where the stroke's pixel `(0, 0)` is picture pixel
    /// `place`.
    pub(crate) fn lay(
        &mut self,
        arena: &mut Arena,
        keys: &[TileKey],
        lives: &[Arc<LiveView>],
        place: [i64; 2],
    ) -> Vec<[u32; 4]> {
        let covers = each(keys, |&key| (key, self.coverage(key, lives)));
        self.paint(arena, |_| Cow::Borrowed(&covers[..]), place)
    }

    /// Paints the tiles `covers` gives for each target with the coverage
    /// that comes with them, several at once, and answers as [`Self::lay`].
    fn paint<'a>(
        &mut self,
        arena: &mut Arena,
        covers: impl Fn(&Target) -> Cow<'a, [Covered]>,
        place: [i64; 2],
    ) -> Vec<[u32; 4]> {
        let ink = self.ink;
        let mut rects = Vec::new();
        for target in &mut self.targets {
            let Some(raster) = crate::doc::raster(arena, target.id) else {
                continue;
            };
            let covers = covers(target);
            let painted = each(&covers, |(key, cover)| {
                Painted::of(target, raster, *key, cover.as_deref(), ink)
            });
            let Some(raster) = crate::doc::raster_mut(arena, target.id) else {
                continue;
            };
            for ((key, _), painted) in covers.iter().zip(painted) {
                let Some(painted) = painted else { continue };
                painted.put(raster);
                rects.push(picture_rect(painted.rect, target.delta, place));
                if let Some(before) = painted.before {
                    target.before.insert(*key, (painted.rect, before));
                }
            }
        }
        rects
    }

    /// Puts every pixel the stroke changed back as it was (a stroke given
    /// up, or one drawn again from its samples). Answers the picture
    /// rectangles, as [`Self::lay`].
    pub(crate) fn restore(&mut self, arena: &mut Arena, place: [i64; 2]) -> Vec<[u32; 4]> {
        let touched = |target: &Target| target.before.keys().map(|key| (*key, None)).collect();
        self.paint(arena, touched, place)
    }

    /// What the stroke changed in each target, already applied: the pixels
    /// of every tile it painted before and after, under `label`. Empty
    /// edits are left out.
    pub(crate) fn edits(&self, arena: &Arena, label: &str) -> Vec<RasterEdit> {
        let mut edits = Vec::new();
        for target in &self.targets {
            let Some(raster) = crate::doc::raster(arena, target.id) else {
                continue;
            };
            let mut keys: Vec<&TileKey> = target.before.keys().collect();
            keys.sort_unstable();
            let patches = each(&keys, |key| {
                let (rect, before) = target.before.get(key)?;
                RasterPatch::capture_cut(raster, *rect, before).filter(|patch| !patch.is_same())
            });
            let patches: Vec<RasterPatch> = patches.into_iter().flatten().collect();
            if !patches.is_empty() {
                edits.push(RasterEdit::new(target.id, label, patches));
            }
        }
        edits
    }
}

/// Raster rectangle `[x, y, width, height]` of a target at `delta` from a
/// stroke at `place`, as picture pixels `[x0, y0, x1, y1]` (cut to the
/// picture's positive side).
fn picture_rect([x, y, width, height]: [u32; 4], delta: [i64; 2], place: [i64; 2]) -> [u32; 4] {
    let clamp = |v: i64| v.clamp(0, i64::from(u32::MAX)) as u32;
    let x0 = i64::from(x) + delta[0] + place[0];
    let y0 = i64::from(y) + delta[1] + place[1];
    [
        clamp(x0),
        clamp(y0),
        clamp(x0 + i64::from(width)),
        clamp(y0 + i64::from(height)),
    ]
}

/// The rectangle of stroke tile `key` in a raster `size` at `delta` from
/// the stroke, cut to the raster: `[x, y, width, height]`.
fn tile_rect(key: TileKey, delta: [i64; 2], size: [u32; 2]) -> Option<[u32; 4]> {
    let [ox, oy] = key.origin();
    let x0 = (i64::from(ox) - delta[0]).max(0);
    let y0 = (i64::from(oy) - delta[1]).max(0);
    let x1 = (i64::from(ox) + i64::from(TILE) - delta[0]).min(i64::from(size[0]));
    let y1 = (i64::from(oy) + i64::from(TILE) - delta[1]).min(i64::from(size[1]));
    (x0 < x1 && y0 < y1).then(|| [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

/// Samples a pixel takes in `raster`.
fn pixel_samples(raster: &RasterTile2D) -> Option<usize> {
    match raster.format() {
        PixelFormat::Rgba8 => Some(4),
        PixelFormat::Gray8 => Some(1),
        PixelFormat::RgbaF32 => None,
    }
}

/// `work` on each of `items`, in their order, on as many threads as may be
/// had while a stroke is laid.
fn each<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    // So many at a time that starting a thread for them is worth it.
    const SOME: usize = 16;
    let mut made: Vec<Option<R>> = items.iter().map(|_| None).collect();
    sue_core::pixels::in_bands(&mut made, SOME, |band, slots| {
        for (slot, item) in slots.iter_mut().zip(&items[band * SOME..]) {
            *slot = Some(work(item));
        }
    });
    made.into_iter().flatten().collect()
}

/// A stroke tile and how much of the stroke covers each of its pixels;
/// nothing where it covers none.
type Covered = (TileKey, Option<Vec<u16>>);

/// One stroke tile as it is to be in one raster.
struct Painted {
    /// The rectangle of the raster it fills, `[x, y, width, height]`.
    rect: [u32; 4],
    samples: Samples,
    /// What the raster held there, when this is the first time the stroke
    /// covers it.
    before: Option<RasterTile2D>,
}

/// Samples of a raster's depth.
enum Samples {
    Bytes(Vec<u8>),
    Deep(Vec<u16>),
}

impl Painted {
    /// Paints stroke tile `key` with `coverage` over what `raster` held
    /// there before the stroke. `None` where there is nothing to paint.
    fn of(
        target: &Target,
        raster: &RasterTile2D,
        key: TileKey,
        coverage: Option<&[u16]>,
        ink: Ink,
    ) -> Option<Self> {
        let rect = tile_rect(key, target.delta, [raster.width(), raster.height()])?;
        let per = pixel_samples(raster)?;
        let kept = target.before.get(&key).map(|(_, before)| before);
        let fresh = match kept {
            Some(_) => None,
            None => {
                // Never covered, never changed: nothing to keep or paint.
                coverage?;
                Some(raster.cut(rect)?)
            }
        };
        let before = kept.or(fresh.as_ref())?;
        let [x, y, width, _] = rect;
        let across = width as usize * per;
        let [ox, oy] = key.origin();
        // Where the rectangle starts inside the stroke tile.
        let tx = (i64::from(x) + target.delta[0] - i64::from(ox)) as usize;
        let ty = (i64::from(y) + target.delta[1] - i64::from(oy)) as usize;
        // The coverage over row `r` of the rectangle; none where nothing
        // covers it any more, and it goes back as it was.
        let cover = |r: usize| {
            let from = (ty + r) * TILE as usize + tx;
            coverage.map(|coverage| &coverage[from..from + width as usize])
        };
        let samples = if raster.is_deep() {
            let old = before.samples16()?;
            Samples::Deep(lay_rows(&old, across, cover, ink, target.lock))
        } else {
            Samples::Bytes(lay_rows(before.bytes()?, across, cover, ink, target.lock))
        };
        Some(Self {
            rect,
            samples,
            before: fresh,
        })
    }

    /// Writes it into `raster`, whose other tiles stay as they are.
    fn put(&self, raster: &mut RasterTile2D) {
        let [x, y, width, _] = self.rect;
        let new = match &self.samples {
            Samples::Bytes(new) => new,
            Samples::Deep(new) => {
                raster.write16(self.rect, new);
                return;
            }
        };
        let Some(per) = pixel_samples(raster) else {
            return;
        };
        let (stride, across) = (raster.width() as usize * per, width as usize * per);
        let Some(bytes) = raster.bytes_mut_in(self.rect) else {
            return;
        };
        for (r, new) in new.chunks_exact(across).enumerate() {
            let start = (y as usize + r) * stride + x as usize * per;
            bytes[start..start + across].copy_from_slice(new);
        }
    }
}

/// `old`, rows of `across` samples, painted with the coverage of each row.
fn lay_rows<'a, S: Channel + Depth>(
    old: &[S],
    across: usize,
    cover: impl Fn(usize) -> Option<&'a [u16]>,
    ink: Ink,
    lock: bool,
) -> Vec<S> {
    let mut new = old.to_vec();
    let mut row = Vec::new();
    for (r, (out, old)) in new
        .chunks_exact_mut(across)
        .zip(old.chunks_exact(across))
        .enumerate()
    {
        let cover = cover(r);
        row.resize(cover.map_or(0, <[u16]>::len) * 4, S::ZERO);
        lay_row(out, old, cover, ink, lock, &mut row);
    }
    new
}

/// Paints one row of a layer (four samples a pixel) or a mask (one) from
/// `old` into `out`; `row` is room for its colors.
fn lay_row<S: Channel + Depth>(
    out: &mut [S],
    old: &[S],
    cover: Option<&[u16]>,
    ink: Ink,
    lock: bool,
    row: &mut [S],
) {
    let Some(cover) = cover else {
        out.copy_from_slice(old);
        return;
    };
    if old.len() != row.len() {
        for (pixel, &value) in row.as_chunks_mut::<4>().0.iter_mut().zip(old) {
            *pixel = [S::FULL, S::FULL, S::FULL, value];
        }
        paint_row(row, cover, ink);
        for (value, pixel) in out.iter_mut().zip(row.as_chunks::<4>().0) {
            *value = pixel[3];
        }
        return;
    }
    row.copy_from_slice(old);
    paint_row(row, cover, ink);
    if lock {
        for (pixel, was) in row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(old.as_chunks::<4>().0)
        {
            if was[3] == S::ZERO {
                *pixel = *was;
            } else {
                pixel[3] = was[3];
            }
        }
    }
    out.copy_from_slice(row);
}
