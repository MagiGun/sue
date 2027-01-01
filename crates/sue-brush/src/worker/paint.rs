//! The worker's painter for every paint behaviour: dabs that build up,
//! picture tips, paper, spray, color jitter, mixing and the blend tools
//! ([`PaintStroke`]), driven the way replay drives them
//! ([`crate::replay`]), so a stroke drawn live and the same stroke
//! painted again give the same bytes.
//!
//! Such a stroke cannot be shown as coverage and one ink: its dabs
//! differ in color, it mixes with the picture, it is shaped as a whole
//! (a watercolor edge, a dual brush, a paper laid once). So after each
//! update the painter lays the tiles that changed onto a snapshot of
//! the layer (D21), exactly as the merge on lift will, and the live view
//! shows those pixels. Symmetry's copies are one stroke here, as in
//! replay: where they overlap they lay paint once, as the strongest of
//! them; a mixing stroke's copies mix one after another.

use std::sync::Arc;

use sue_core::txn::RasterEdit;
use sue_core::{EntityId, JobPool, PixelFormat, RasterTile2D};

use crate::buffer::{MergeError, TILE, TileKey};
use crate::input::{Kind, Pipeline, Sample, Settings};
use crate::paint::finish::Field;
use crate::paint::lay::{Lay, lay_field};
use crate::paint::wet::{Backdrop, RasterBackdrop};
use crate::paint::{Behaviours, Colors, PaintStroke, Resources};
use crate::pixel::shades::Shades;
use crate::raster::PixelRect;
use crate::raster::kernel::Channel;
use crate::replay::{strongest, through};

/// What a stroke with paint behaviours reads of its layer and how it
/// lays on it, beyond the brush.
#[derive(Clone, Debug, Default)]
pub struct Canvas {
    /// A snapshot of the raster the stroke is drawn on (a clone, which
    /// shares the pixels, D21): what a mixing stroke picks up, and what
    /// the live view lays the stroke on. Its pixel `(0, 0)` is the
    /// stroke's pixel `(0, 0)`. Without one the layer reads as clear.
    pub snapshot: Option<RasterTile2D>,
    /// The layer's transparent pixels stay transparent (lock
    /// transparent pixels).
    pub keep_alpha: bool,
    /// Symmetry's copies, each `[a, b, c, d, e, f]` mapping `(x, y)` to
    /// `(a x + b y + e, c x + d y + f)`; empty for a stroke drawn once.
    pub copies: Vec<[f32; 6]>,
    /// Paint even a plain round tip as replay paints it, so the stroke
    /// kept (a vector layer's line) paints again to the same bytes.
    pub replay: bool,
    /// The stroke lays no paint: it takes each pixel it covers one step
    /// on through these.
    pub shades: Option<Arc<Shades>>,
}

/// A snapshot raster as the backdrop a wet stroke reads.
#[derive(Debug)]
struct Snapshot(Option<RasterTile2D>);

impl Backdrop for Snapshot {
    fn pixel(&self, x: i32, y: i32) -> [f32; 4] {
        self.0.as_ref().map_or([0.0; 4], |raster| {
            RasterBackdrop {
                raster,
                origin: [0, 0],
            }
            .pixel(x, y)
        })
    }
}

/// One copy of the stroke: its own pipeline and paint.
#[derive(Clone, Debug)]
struct Copy {
    transform: Option<[f32; 6]>,
    pipeline: Pipeline,
    paint: PaintStroke,
}

/// The area estimate used for both committed and provisional points.
fn point_work(points: &[crate::input::StrokePoint]) -> u64 {
    points
        .iter()
        .map(|p| {
            let d = f64::from(p.size.max(1.0));
            (d * d) as u64
        })
        .fold(0, u64::saturating_add)
}

/// A stroke with paint behaviours, painted on the worker.
#[derive(Debug)]
pub(crate) struct Painter {
    /// The stroke itself. Shared only while the tiles it changed are
    /// laid for the live view, with the jobs that lay them.
    core: Arc<Core>,
    /// The threads big work is shared with, when there are some.
    pool: Option<Arc<JobPool>>,
}

/// The stroke a [`Painter`] paints: what laying a tile reads.
#[derive(Clone, Debug)]
pub(crate) struct Core {
    copies: Vec<Copy>,
    lay: Lay,
    wet: bool,
    snapshot: Arc<Snapshot>,
    keep_alpha: bool,
    shades: Option<Arc<Shades>>,
    closed: bool,
}

/// Tiles laid for the live view: each with its pixels (straight RGBA8),
/// or `None` where it shows the layer as it was.
type LaidTiles = Vec<(TileKey, Option<Box<[u8]>>)>;

/// Fewer changed tiles than this are laid on one thread.
const WORTH_SHARING: usize = 12;

impl std::ops::Deref for Painter {
    type Target = Core;

    fn deref(&self) -> &Core {
        &self.core
    }
}

impl std::ops::DerefMut for Painter {
    /// The stroke, to change it. No job holds it between two calls of
    /// [`Painter::laid`], so nothing is copied.
    fn deref_mut(&mut self) -> &mut Core {
        Arc::make_mut(&mut self.core)
    }
}

impl Painter {
    /// A stroke of `preset` in `colors`, reading `resources`, drawn as
    /// `settings` say, on `canvas`.
    pub(crate) fn new(
        preset: &sue_model::BrushPreset,
        resources: &Resources,
        colors: Colors,
        settings: Settings,
        canvas: Canvas,
    ) -> Self {
        let registry = crate::paint::registry();
        let behaviours = Behaviours::from_preset(preset);
        let transforms: Vec<Option<[f32; 6]>> = if canvas.copies.is_empty() {
            vec![None]
        } else {
            canvas.copies.iter().copied().map(Some).collect()
        };
        let copies: Vec<Copy> = transforms
            .into_iter()
            .map(|transform| {
                let pipeline = Pipeline::new(preset, &registry, settings);
                let mut paint = PaintStroke::new_scaled(
                    preset,
                    &behaviours,
                    resources.clone(),
                    colors,
                    settings.seed,
                    pipeline.extra_keys(),
                    settings.scale,
                );
                // A line that is kept is painted again from its samples
                // alone, and has to come out the same.
                if let Some(transform) = transform.as_ref().filter(|_| !canvas.replay) {
                    paint.turn_pixels(transform);
                }
                Copy {
                    transform,
                    pipeline,
                    paint,
                }
            })
            .collect();
        let lay = copies[0].paint.lay();
        let wet = copies[0].paint.is_wet();
        Self {
            core: Arc::new(Core {
                copies,
                lay,
                wet,
                snapshot: Arc::new(Snapshot(canvas.snapshot)),
                keep_alpha: canvas.keep_alpha,
                shades: canvas.shades,
                closed: false,
            }),
            pool: None,
        }
    }

    /// Lets the stroke share its big work (a big dab, many changed
    /// tiles to lay) with `pool`'s threads. The bytes stay the same.
    pub(crate) fn share(&mut self, pool: Arc<JobPool>) {
        let bands = pool.threads().clamp(1, super::MOST_BANDS);
        for copy in &mut self.copies {
            copy.paint.share(Arc::clone(&pool), bands);
        }
        self.pool = Some(pool);
    }

    /// What went wrong on the pool's threads, if anything did.
    pub(crate) fn failure(&self) -> Option<String> {
        self.copies
            .iter()
            .find_map(|copy| copy.paint.failure().map(str::to_owned))
    }

    /// Lets go of the snapshot of the layer (see
    /// [`super::Stroke::let_go_of_layer`]).
    pub(crate) fn let_go_of_layer(&mut self) {
        self.snapshot = Arc::new(Snapshot(None));
    }

    /// `true` once the pen has lifted and everything is laid.
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// Takes one sample. Answers about how many pixels of work it was.
    pub(crate) fn push(&mut self, sample: Sample) -> u64 {
        let snapshot = Arc::clone(&self.snapshot);
        let backdrop: Option<&dyn Backdrop> =
            self.wet.then_some(snapshot.as_ref() as &dyn Backdrop);
        let mut work = 0_u64;
        let core: &mut Core = self;
        for copy in &mut core.copies {
            let sample = copy
                .transform
                .as_ref()
                .map_or(sample, |m| through(&sample, m));
            copy.pipeline.push(sample);
            // The points are the paint's from here: the pipeline keeps
            // none of them, however long the stroke gets.
            let fresh = copy.pipeline.take_committed();
            if !fresh.is_empty() {
                work = work.saturating_add(point_work(&fresh));
                copy.paint.commit(&fresh, backdrop);
            }
            if sample.kind != Kind::Up {
                copy.paint.hold_from(sample.time, &copy.pipeline, backdrop);
            }
        }
        if core.copies.iter().all(|copy| copy.pipeline.is_done()) {
            for copy in &mut core.copies {
                copy.paint.finish(backdrop);
            }
            core.closed = true;
        }
        work
    }

    pub(crate) fn suppress_flick(&mut self) {
        for copy in &mut self.copies {
            copy.pipeline.suppress_flick();
        }
    }

    /// How many stroke points the stroke holds on to (its pipelines'):
    /// bounded, however long the stroke is.
    pub(crate) fn held(&self) -> usize {
        self.copies.iter().map(|copy| copy.pipeline.held()).sum()
    }

    /// Draws the provisional tail of every copy.
    pub(crate) fn tail(&mut self) -> u64 {
        if self.closed {
            return 0;
        }
        let mut work = 0_u64;
        let snapshot = Arc::clone(&self.snapshot);
        for copy in &mut self.copies {
            let tail = copy.pipeline.preview_tail();
            work = work.saturating_add(point_work(&tail));
            copy.paint.preview(&tail, snapshot.as_ref());
        }
        work
    }

    /// The pen never said it lifted: the stroke ends as drawn.
    pub(crate) fn close(&mut self) {
        if self.closed {
            return;
        }
        let snapshot = Arc::clone(&self.snapshot);
        let backdrop: Option<&dyn Backdrop> =
            self.wet.then_some(snapshot.as_ref() as &dyn Backdrop);
        for copy in &mut self.copies {
            // What the pipeline still holds becomes final.
            let tail = copy.pipeline.tail();
            copy.paint.commit(&tail, backdrop);
            copy.paint.finish(backdrop);
        }
        self.closed = true;
    }

    /// The tiles whose laid pixels changed since the last call.
    pub(crate) fn take_dirty(&mut self) -> Vec<TileKey> {
        let mut keys: Vec<TileKey> = self
            .copies
            .iter_mut()
            .flat_map(|copy| copy.paint.take_dirty())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// The laid pixels of tiles `keys`, for the live view: many of them
    /// on the pool's threads at once, each tile on its own.
    ///
    /// # Errors
    /// When a job of the pool failed.
    pub(crate) fn laid(&self, keys: &[TileKey]) -> Result<LaidTiles, String> {
        self.runs(keys, |core, part| {
            Ok(part.iter().map(|&key| (key, core.laid_tile(key))).collect())
        })
    }

    pub(super) fn shares(&self, keys: &[TileKey]) -> bool {
        self.pool
            .as_ref()
            .is_some_and(|pool| pool.threads() > 1 && keys.len() >= WORTH_SHARING)
    }

    /// Keep one run here. Read the same snapshot on the remaining
    /// workers and gather results in key order, including on a lift.
    pub(super) fn runs<T: Send + 'static>(
        &self,
        keys: &[TileKey],
        lay: impl Fn(&Core, &[TileKey]) -> Result<Vec<T>, String> + Send + Clone + 'static,
    ) -> Result<Vec<T>, String> {
        let Some(pool) = self.pool.as_ref().filter(|_| self.shares(keys)) else {
            return lay(&self.core, keys);
        };
        let runs = pool.threads().clamp(1, super::MOST_BANDS);
        let per = keys.len().div_ceil(runs);
        let mut chunks = keys.chunks(per);
        let first = chunks.next().unwrap_or(&[]);
        let jobs: Vec<_> = chunks
            .map(|chunk| {
                let (core, chunk) = (Arc::clone(&self.core), chunk.to_vec());
                let batch = lay.clone();
                pool.spawn("brush tiles", move |_| {
                    let laid = batch(&core, &chunk);
                    drop(batch);
                    // Let go before the answer goes back, so the stroke
                    // is the painter's alone again.
                    drop(core);
                    laid
                })
            })
            .collect();
        let mut laid = lay(&self.core, first);
        for job in jobs {
            match job.wait() {
                Ok(part) => {
                    if let Ok(tiles) = &mut laid {
                        tiles.extend(part);
                    }
                }
                Err(error) => laid = Err(error.to_string()),
            }
        }
        laid
    }
}

impl Core {
    /// The pixels the stroke spans so far.
    pub(crate) fn bounds(&self) -> Option<PixelRect> {
        self.copies
            .iter()
            .filter_map(|copy| copy.paint.bounds())
            .reduce(|a, b| PixelRect {
                x0: a.x0.min(b.x0),
                y0: a.y0.min(b.y0),
                x1: a.x1.max(b.x1),
                y1: a.y1.max(b.y1),
            })
    }

    /// Tiles to merge, in patch order, or None if the finishing pass
    /// must process the whole field together.
    pub(super) fn edit_keys(&self) -> Option<Vec<TileKey>> {
        let mut keys = Vec::new();
        for copy in &self.copies {
            if !copy.paint.extend_edit_keys(&mut keys) {
                return None;
            }
        }
        keys.sort_unstable();
        keys.dedup();
        Some(keys)
    }

    /// The stroke's field over `rect`, its copies laid once.
    fn field(&self, rect: PixelRect, live: bool) -> Option<Field> {
        let fields: Vec<Field> = self
            .copies
            .iter()
            .filter_map(|copy| copy.paint.field(rect, live))
            .collect();
        if fields.len() == 1 {
            return fields.into_iter().next();
        }
        strongest(&fields)
    }

    /// Tile `key` of the layer with the stroke laid on it, straight
    /// RGBA8, as the merge lays it; `None` where it is the layer as it
    /// was (or lies outside it).
    fn laid_tile(&self, key: TileKey) -> Option<Box<[u8]>> {
        let [ox, oy] = key.origin();
        let snapshot = self.snapshot.0.as_ref();
        let (w, h) = snapshot.map_or((i32::MAX, i32::MAX), |r| {
            (r.width() as i32, r.height() as i32)
        });
        if ox >= w || oy >= h || ox + TILE <= 0 || oy + TILE <= 0 {
            return None;
        }
        // The layer's pixels of the tile, as they were.
        let mut tile = RasterTile2D::new(TILE as u32, TILE as u32, PixelFormat::Rgba8).ok()?;
        if let Some(raster) = snapshot
            && let (Some(from), Some(into)) = (raster.bytes(), tile.bytes_mut())
            && raster.format() == PixelFormat::Rgba8
        {
            for y in oy.max(0)..(oy + TILE).min(h) {
                let x0 = ox.max(0);
                let x1 = (ox + TILE).min(w);
                let src = ((y * w + x0) * 4) as usize;
                let dst = (((y - oy) * TILE + (x0 - ox)) * 4) as usize;
                let len = ((x1 - x0) * 4) as usize;
                into[dst..dst + len].copy_from_slice(&from[src..src + len]);
            }
            if raster.is_deep() {
                // On 16 bits a channel, so what shows is what is laid.
                let (x0, y0) = (ox.max(0), oy.max(0));
                let size = [
                    ((ox + TILE).min(w) - x0) as u32,
                    ((oy + TILE).min(h) - y0) as u32,
                ];
                let mut samples = Vec::new();
                raster.read16([x0 as u32, y0 as u32, size[0], size[1]], &mut samples);
                tile.set_deep(true);
                let at = [(x0 - ox) as u32, (y0 - oy) as u32];
                tile.write16([at[0], at[1], size[0], size[1]], &samples);
            }
        }
        let before = tile.bytes()?.to_vec();
        if self.wet {
            let backdrop = self.snapshot.as_ref();
            let bytes = tile.bytes_mut()?;
            // Each copy over the ones before it, where it mixed.
            for copy in &self.copies {
                copy.paint
                    .wet_tile(backdrop, key, self.keep_alpha, |at, pixel| {
                        for (b, v) in bytes[at * 4..at * 4 + 4].iter_mut().zip(pixel) {
                            *b = u8::from_unit(v);
                        }
                    });
            }
        } else {
            let rect = PixelRect {
                x0: ox,
                y0: oy,
                x1: ox + TILE,
                y1: oy + TILE,
            };
            let field = self.field(rect, !self.closed)?;
            self.lay_on(&field, &mut tile, [ox, oy]).ok()?;
        }
        let bytes = tile.bytes()?;
        (bytes != before.as_slice()).then(|| bytes.to_vec().into_boxed_slice())
    }

    /// Merges the finished stroke into `raster` (its pixel `(0, 0)` is
    /// the stroke's pixel `origin`) and answers the edit that did it,
    /// already applied, under `label`.
    pub(crate) fn commit(
        &self,
        raster: &mut RasterTile2D,
        origin: [i32; 2],
        layer: EntityId,
        label: &str,
    ) -> Result<RasterEdit, MergeError> {
        if !matches!(raster.format(), PixelFormat::Rgba8 | PixelFormat::RgbaF32) {
            return Err(MergeError::Format(raster.format()));
        }
        let (width, height) = (raster.width() as i32, raster.height() as i32);
        let Some(bounds) = self.bounds() else {
            return Ok(RasterEdit::new(layer, label, Vec::new()));
        };
        // Tile by tile, so an undo keeps only what the stroke touched.
        let mut rects = Vec::new();
        let (k0, k1) = (
            TileKey::of_pixel(bounds.x0 - origin[0], bounds.y0 - origin[1]),
            TileKey::of_pixel(bounds.x1 - 1 - origin[0], bounds.y1 - 1 - origin[1]),
        );
        for ty in k0.y..=k1.y {
            for tx in k0.x..=k1.x {
                let x0 = (tx * TILE).max(0);
                let y0 = (ty * TILE).max(0);
                let x1 = ((tx + 1) * TILE).min(width);
                let y1 = ((ty + 1) * TILE).min(height);
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                let rect = [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32];
                let Some(before) = raster.cut(rect) else {
                    return Err(MergeError::Format(raster.format()));
                };
                rects.push((rect, before));
            }
        }
        self.merge(raster, origin)?;
        Ok(RasterEdit::new(
            layer,
            label,
            super::changed(raster, &rects),
        ))
    }

    /// Merges one of the tiles returned by `edit_keys`. Clip the
    /// finishing field at the right and bottom edges of the layer.
    pub(super) fn merge_tile(
        &self,
        raster: &mut RasterTile2D,
        key: TileKey,
    ) -> Result<(), MergeError> {
        let [x0, y0] = key.origin();
        if self.wet {
            return self.merge(raster, [x0, y0]);
        }
        let rect = PixelRect {
            x0,
            y0,
            x1: x0 + raster.width() as i32,
            y1: y0 + raster.height() as i32,
        };
        if let Some(field) = self.field(rect, false) {
            self.lay_on(&field, raster, [x0, y0])?;
        }
        Ok(())
    }

    /// Lays `field` on `raster`, or shades what it covers.
    fn lay_on(
        &self,
        field: &Field,
        raster: &mut RasterTile2D,
        origin: [i32; 2],
    ) -> Result<(), MergeError> {
        match &self.shades {
            Some(shades) => shades.lay(field, raster, origin),
            None => lay_field(field, raster, origin, self.lay, self.keep_alpha).map(|_| ()),
        }
    }

    /// Lays the finished stroke on `raster`.
    fn merge(&self, raster: &mut RasterTile2D, origin: [i32; 2]) -> Result<(), MergeError> {
        if self.wet {
            for copy in &self.copies {
                copy.paint.merge(raster, origin, self.keep_alpha)?;
            }
            return Ok(());
        }
        if let ([only], None) = (self.copies.as_slice(), &self.shades) {
            only.paint.merge(raster, origin, self.keep_alpha)?;
            return Ok(());
        }
        let Some(rect) = self.bounds() else {
            return Ok(());
        };
        if let Some(field) = self.field(rect, false) {
            self.lay_on(&field, raster, origin)?;
        }
        Ok(())
    }
}
