//! # The stroke worker
//!
//! While the pen is down the interface only queues the pen's samples
//! ([`StrokeWorker::push`]). The stroke itself, the input pipeline and
//! the stroke buffer together ([`Stroke`]), is an owned value that moves
//! into a job of the shared [`JobPool`] ([`shared_pool`]), lays what the
//! samples so far add up to, and comes back ([`StrokeWorker::poll`]).
//! What it laid is shown by the compositor through a [`LiveView`] before
//! it is in the layer; on lift the whole stroke is merged into the layer
//! once, as one [`RasterEdit`] ([`Stroke::commit`]), and a stroke given
//! up leaves nothing behind.
//!
//! The pool is the compositor's too (`sue_picture::composite::share_pool`),
//! so painting and showing take one set of cores between them. A big
//! update is laid on several of its threads at once, the buffer cut into
//! bands of tile rows that each job owns ([`bands`]); the pixels do not
//! depend on how many there are.
//!
//! Where there are no threads (a [`JobPool::inline`], as in the browser)
//! the same work runs on the interface thread in slices: each
//! [`StrokeWorker::poll`] lays samples until about [`SLICE_PIXELS`]
//! pixels of work are done and leaves the rest for the next frame.
//!
//! A plain round tip (the pens and the pencils) is laid as coverage of
//! one ink ([`round`]), split over the pool's threads. Every other brush
//! (dabs that build up, mixing, picture tips, paper, spray, color
//! jitter, blend modes, the blend tools) is laid through its paint
//! behaviours ([`crate::paint::PaintStroke`]), driven as replay drives
//! them, and shown as the layer's pixels with the stroke laid on them
//! ([`Canvas`]).

pub mod bands;
mod live;
mod paint;
pub mod round;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use sue_core::txn::{RasterEdit, RasterPatch};
use sue_core::{EntityId, JobHandle, JobPool, PixelFormat, RasterTile2D};
use sue_model::BrushPreset;
use sue_model::brush::{BrushRegistry, EngineKind, TipSource};

use crate::buffer::{AREA, Combine, Counters, MergeError, TILE, TileKey};
use crate::input::{Pipeline, Sample, Settings};
use crate::paint::{Colors, Resources};
use crate::pixel::{PixelDab, PixelLine};
use crate::raster::PixelRect;
use crate::raster::kernel::{Ink, paint_row};

use self::bands::{Bands, MOST_BANDS, Work};
pub use self::live::{LiveView, Still};
pub use self::paint::Canvas;
use self::paint::Painter;
use self::round::Round;

/// About how many pixels of work one slice lays on a pool without
/// threads, so a frame keeps its time: a quarter of a megapixel is about
/// 4 ms on this machine's dev build (a megapixel took 16 ms, a whole
/// frame at 60 Hz).
pub const SLICE_PIXELS: u64 = 1 << 18;

/// About how long a job on the pool lays samples before it shows what
/// it laid and goes on with the rest: most of a frame, so a stroke the
/// worker is behind on still grows on the screen frame by frame.
const SLICE: std::time::Duration = std::time::Duration::from_millis(12);

/// How many tiles a stroke has to cover for its merge to be shared by
/// the pool's threads.
const SHARED_TILES: usize = 256;

/// The pool painting shares with compositing: made on first use, as large
/// as the computer has use for beside the interface (at most eight
/// threads), and kept for the life of the program. Where no thread can start it has none, and work
/// runs on the caller's thread.
#[must_use]
pub fn shared_pool() -> Arc<JobPool> {
    static POOL: OnceLock<Arc<JobPool>> = OnceLock::new();
    Arc::clone(POOL.get_or_init(|| Arc::new(JobPool::for_this_machine())))
}

/// What a stroke paints with.
#[derive(Clone, Debug)]
pub struct Brush {
    /// The brush.
    pub preset: BrushPreset,
    /// The keys of its parameters and inputs.
    pub registry: BrushRegistry,
    /// The paint's color, straight sRGB from 0 to 1 (an eraser ignores
    /// it).
    pub color: [f32; 3],
    /// The sub color, which color jitter pulls toward.
    pub sub_color: [f32; 3],
    /// The pictures its tips and paper come from.
    pub resources: Resources,
}

impl Brush {
    /// `preset` in `color`, with the standard parameters.
    #[must_use]
    pub fn new(preset: BrushPreset, color: [f32; 3]) -> Self {
        Self {
            preset,
            registry: BrushRegistry::standard(),
            color,
            sub_color: color,
            resources: Resources::default(),
        }
    }

    /// The same brush reading `resources`, its sub color `sub`.
    #[must_use]
    pub fn with(mut self, resources: Resources, sub: [f32; 3]) -> Self {
        self.resources = resources;
        self.sub_color = sub;
        self
    }

    /// `true` when the brush is a plain swept round tip (the pens and
    /// pencils), which the worker lays as coverage of one ink; `false`
    /// for a brush with paint behaviours (dabs that build up, mixing,
    /// pictures, paper, spray, color jitter, blend modes, the blend
    /// tools), which it lays through [`crate::paint::PaintStroke`]. A
    /// brush kept inside a region (anti-overflow) is laid through it too,
    /// since the region is the painter's.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        let preset = &self.preset;
        self.resources.overflow.is_none()
            && preset.engine == EngineKind::Stroke
            && matches!(preset.tip, TipSource::Round)
            // A swept round tip is round: a flat one (thinner than it
            // is wide) is laid by dabs, which turn it.
            && preset
                .value(sue_model::brush::param::ASPECT)
                .is_none_or(|aspect| aspect >= 1.0)
            && !preset
                .dynamics
                .iter()
                .any(|b| b.on && b.param == sue_model::brush::param::ASPECT)
            && preset.mix.is_none()
            && preset.texture.is_none()
            && !preset.build_up
            && preset.blend == sue_model::BlendMode::Normal
            && crate::pixel::PixelTip::lays_ink(preset)
            && crate::paint::Behaviours::from_preset(preset) == crate::paint::Behaviours::default()
            && !crate::paint::color::Jitter::new(preset.color, 0, self.color, self.sub_color)
                .varies()
    }

    /// What its strokes lay on the layer.
    #[must_use]
    pub fn ink(&self) -> Ink {
        let opacity = Round::new(&self.preset, &self.registry).opacity();
        if self.preset.erase {
            Ink::Erase { opacity }
        } else {
            Ink::Paint {
                color: self.color,
                opacity,
            }
        }
    }
}

/// A round tip's stroke: its pipeline, its swept shapes and its bands.
#[derive(Debug)]
struct RoundStroke {
    pipeline: Pipeline,
    round: Round,
    /// A pixel tip lays its own dabs instead of the swept shapes.
    pixel: Option<PixelLine>,
    bands: Bands,
}

/// How a stroke lays its paint.
#[derive(Debug)]
enum Painting {
    /// A swept round tip, as coverage of one ink, on the pool's threads.
    Round(Box<RoundStroke>),
    /// Every paint behaviour (see [`paint`]).
    Paint(Box<Painter>),
}

/// One stroke: its pipeline, its coverage and what is shown of it.
#[derive(Debug)]
pub struct Stroke {
    painting: Painting,
    live: Arc<LiveView>,
    /// Tiles laid since the interface last asked.
    dirty: Vec<TileKey>,
    /// The open run has been closed after the lift.
    closed: bool,
    /// The stroke's edit worked out apart from its layer
    /// ([`Self::prepare`]), until it is taken.
    ready: Option<Result<RasterEdit, MergeError>>,
}

/// A layer as a finished stroke finds it, for working the stroke's edit
/// out away from the interface ([`StrokeWorker::settle`]).
#[derive(Clone, Debug)]
pub struct Landing {
    /// The raster the stroke goes into (a clone, which shares the
    /// pixels): its pixel `(0, 0)` is the stroke's pixel `(0, 0)`.
    pub raster: RasterTile2D,
    /// The entity the edit is of.
    pub layer: EntityId,
    /// The edit's label.
    pub label: String,
}

/// The immutable part each tile reads during a layer commit.
#[derive(Clone, Copy)]
enum TileSource<'a> {
    Round(&'a Bands, Ink),
    Paint(&'a paint::Core),
}

impl Stroke {
    /// A stroke of `brush` drawn as `settings` say, its coverage in
    /// `bands` bands (one per thread that may lay it; 1 to 8).
    #[must_use]
    pub fn new(brush: &Brush, settings: Settings, bands: usize) -> Self {
        Self::on(brush, settings, bands, Canvas::default())
    }

    /// A stroke of `brush` drawn as `settings` say on `canvas`: a plain
    /// round tip (with no copies, no locked pixels and no replay) as
    /// coverage in `bands` bands, any other through its paint
    /// behaviours.
    #[must_use]
    pub fn on(brush: &Brush, settings: Settings, bands: usize, canvas: Canvas) -> Self {
        let plain = brush.is_plain()
            && !canvas.replay
            && canvas.copies.is_empty()
            && !canvas.keep_alpha
            && canvas.shades.is_none();
        let painting = if plain {
            let combine = if brush.preset.build_up {
                Combine::BuildUp
            } else {
                Combine::Max
            };
            let [[a, b, e], [c, d, f]] = settings.to_layer;
            Painting::Round(Box::new(RoundStroke {
                pipeline: Pipeline::new(&brush.preset, &brush.registry, settings),
                round: Round::new(&brush.preset, &brush.registry),
                pixel: PixelLine::new(&brush.preset, &brush.registry, Some([a, b, c, d, e, f])),
                bands: Bands::new(combine, bands),
            }))
        } else {
            Painting::Paint(Box::new(Painter::new(
                &brush.preset,
                &brush.resources,
                Colors {
                    main: brush.color,
                    sub: brush.sub_color,
                },
                settings,
                canvas,
            )))
        };
        Self {
            painting,
            live: Arc::new(LiveView::new(brush.ink())),
            dirty: Vec::new(),
            closed: false,
            ready: None,
        }
    }

    /// Works out what merging the finished stroke into `raster` (layer
    /// `layer`, the stroke's pixel `(0, 0)` its pixel `(0, 0)`) changes,
    /// without writing to it: the edit [`Self::commit`] would answer,
    /// patch for patch, kept until [`Self::take_edit`]. It is made on
    /// copies of the affected tiles of the raster, so it can be
    /// done on a worker thread while the interface goes on, and the
    /// interface then only writes the patches (`RasterEdit::apply`).
    /// Lets go of the stroke's snapshot of the layer, as
    /// [`Self::let_go_of_layer`] does.
    pub fn prepare(&mut self, raster: &RasterTile2D, layer: EntityId, label: &str) {
        self.prepare_on(None, raster, layer, label);
    }

    /// [`Self::prepare`], with a long stroke's tiles merged by `pool`'s
    /// threads: the same patches in the same order.
    fn prepare_on(
        &mut self,
        pool: Option<&JobPool>,
        raster: &RasterTile2D,
        layer: EntityId,
        label: &str,
    ) {
        let edit = match pool.and_then(|pool| self.merge_shared(pool, raster)) {
            Some(patches) => Ok(RasterEdit::new(layer, label, patches)),
            None => self.edit_apart(raster, layer, label),
        };
        // The interface writes the patches: not to memory it still has
        // to wait for.
        if pool.is_some()
            && let Ok(edit) = &edit
        {
            let side = sue_core::pixels::TILE_SIZE;
            let mut parts: Vec<_> = edit
                .patches()
                .iter()
                .map(|patch| (patch.y / side, patch.x / side))
                .collect();
            parts.sort_unstable();
            parts.dedup();
            for (y, x) in parts {
                raster.warm([x * side, y * side, (x + 1) * side, (y + 1) * side]);
            }
        }
        self.let_go_of_layer();
        self.ready = Some(edit);
    }

    /// The patches of a round tip's stroke, merged by `pool`'s threads
    /// and this one. `None` when it is too short to share, or when a job
    /// failed: it has touched only copies, so one thread can try again.
    fn merge_shared(&mut self, pool: &JobPool, raster: &RasterTile2D) -> Option<Vec<RasterPatch>> {
        let Painting::Round(round) = &mut self.painting else {
            // The paint behaviours share theirs in `edit_apart`.
            return None;
        };
        let keys = round.bands.keys();
        if pool.threads() < 2 || keys.len() < SHARED_TILES {
            return None;
        }
        let ink = self.live.ink();
        let hold = Bands::new(Combine::default(), 1);
        let bands = Arc::new(std::mem::replace(&mut round.bands, hold));
        let keys = Arc::new(keys);
        let next = Arc::new(AtomicUsize::new(0));
        // One thread's share: pieces of the stroke, with their places.
        let share = {
            let (bands, raster) = (Arc::clone(&bands), raster.clone());
            move || -> Result<Vec<(usize, Vec<RasterPatch>)>, MergeError> {
                let mut done = Vec::new();
                loop {
                    let piece = next.fetch_add(1, Ordering::Relaxed);
                    let Some(keys) = keys.chunks(SHARED_TILES / 4).nth(piece) else {
                        return Ok(done);
                    };
                    let mut part = Vec::with_capacity(keys.len());
                    let source = TileSource::Round(&bands, ink);
                    Self::merge_tiles(source, &raster, keys.iter().copied(), &mut part)?;
                    done.push((piece, part));
                }
            }
        };
        let jobs: Vec<_> = (1..pool.threads())
            .map(|_| {
                let share = share.clone();
                pool.spawn("brush merge", move |_| {
                    share().map_err(|error| error.to_string())
                })
            })
            .collect();
        let mut pieces = share();
        for job in jobs {
            match (&mut pieces, job.wait()) {
                (Ok(pieces), Ok(more)) => pieces.extend(more),
                (_, Ok(_)) => {}
                (_, Err(_)) => pieces = Err(MergeError::Format(raster.format())),
            }
        }
        // Every job let go of the coverage before it answered.
        drop(share);
        round.bands = Arc::unwrap_or_clone(bands);
        let mut pieces = pieces.ok()?;
        pieces.sort_unstable_by_key(|(piece, _)| *piece);
        Some(pieces.into_iter().flat_map(|(_, part)| part).collect())
    }

    /// The edit [`Self::prepare`] worked out, once: `None` when none
    /// was (then [`Self::commit`] merges the stroke).
    pub fn take_edit(&mut self) -> Option<Result<RasterEdit, MergeError>> {
        self.ready.take()
    }

    /// `true` while an edit worked out by [`Self::prepare`] waits to be
    /// taken.
    #[must_use]
    pub fn is_prepared(&self) -> bool {
        self.ready.is_some()
    }

    /// Tiles to merge in order. A watercolor edge still needs the
    /// complete field so its blur keeps the same summation order.
    fn edit_keys(&self) -> Option<Vec<TileKey>> {
        match &self.painting {
            Painting::Round(round) => Some(round.bands.keys()),
            Painting::Paint(painter) => painter.edit_keys(),
        }
    }

    /// Copy and merge just the tiles touched by the stroke. A narrow
    /// diagonal across a large canvas can leave most of its bounds blank.
    fn append_tiles(
        &self,
        raster: &RasterTile2D,
        keys: impl IntoIterator<Item = TileKey>,
        patches: &mut Vec<RasterPatch>,
    ) -> Result<(), MergeError> {
        let source = match &self.painting {
            Painting::Round(round) => TileSource::Round(&round.bands, self.live.ink()),
            Painting::Paint(painter) => TileSource::Paint(painter),
        };
        Self::merge_tiles(source, raster, keys, patches)
    }

    /// Copy and merge just the tiles touched by the stroke. A narrow
    /// diagonal across a large canvas can leave most of its bounds blank.
    fn merge_tiles(
        source: TileSource<'_>,
        raster: &RasterTile2D,
        keys: impl IntoIterator<Item = TileKey>,
        patches: &mut Vec<RasterPatch>,
    ) -> Result<(), MergeError> {
        let format = raster.format();
        let mut coverage = match source {
            TileSource::Round(..) => vec![0_u16; AREA],
            TileSource::Paint(_) => Vec::new(),
        };
        for key in keys {
            let [ox, oy] = key.origin();
            let (x, y) = (ox as u32, oy as u32);
            if ox < 0 || oy < 0 || x >= raster.width() || y >= raster.height() {
                continue;
            }
            let width = (raster.width() - x).min(TILE as u32);
            let height = (raster.height() - y).min(TILE as u32);
            if format != PixelFormat::Rgba8 {
                return Err(MergeError::Format(format));
            }
            if raster.is_deep() {
                let tile = [x, y, width, height];
                patches.extend(Self::merge_deep(source, raster, key, tile, &mut coverage)?);
                continue;
            }
            let before =
                RasterPatch::read(raster, x, y, width, height).ok_or(MergeError::Format(format))?;
            let after = match source {
                TileSource::Round(bands, ink) => {
                    if !bands.tile_coverage(key, &mut coverage) {
                        continue;
                    }
                    let mut after = before.clone();
                    let width = width as usize;
                    for (row, covers) in after
                        .chunks_exact_mut(width * 4)
                        .zip(coverage.as_chunks::<{ TILE as usize }>().0)
                    {
                        paint_row(row, &covers[..width], ink);
                    }
                    after
                }
                TileSource::Paint(painter) => {
                    let mut part = RasterTile2D::from_bytes(width, height, format, before.clone())
                        .map_err(|_| MergeError::Format(format))?;
                    painter.merge_tile(&mut part, key)?;
                    part.bytes().ok_or(MergeError::Format(format))?.to_vec()
                }
            };
            if before != after {
                patches.push(RasterPatch {
                    x,
                    y,
                    width,
                    height,
                    before,
                    after,
                    fine: None,
                });
            }
        }
        Ok(())
    }

    /// One tile of [`Self::merge_tiles`] on a layer of 16 bits a channel:
    /// the same kernels on 16-bit samples. `None` when nothing changed.
    fn merge_deep(
        source: TileSource<'_>,
        raster: &RasterTile2D,
        key: TileKey,
        [x, y, width, height]: [u32; 4],
        coverage: &mut [u16],
    ) -> Result<Option<RasterPatch>, MergeError> {
        let wrong = || MergeError::Format(raster.format());
        let before = raster.cut([x, y, width, height]).ok_or_else(wrong)?;
        let mut after = before.clone();
        let whole = [0, 0, width, height];
        match source {
            TileSource::Round(bands, ink) => {
                if !bands.tile_coverage(key, coverage) {
                    return Ok(None);
                }
                let mut samples = Vec::new();
                after.read16(whole, &mut samples);
                let width = width as usize;
                for (row, covers) in samples
                    .chunks_exact_mut(width * 4)
                    .zip(coverage.as_chunks::<{ TILE as usize }>().0)
                {
                    paint_row(row, &covers[..width], ink);
                }
                after.write16(whole, &samples);
            }
            TileSource::Paint(painter) => painter.merge_tile(&mut after, key)?,
        }
        Ok(RasterPatch::between(&before, &after, whole)
            .filter(|patch| !patch.is_same())
            .map(|patch| RasterPatch { x, y, ..patch }))
    }

    /// An inline pool prepares ordinary strokes in the same tile order
    /// as a job, across polls. The edit stays private until it is whole.
    fn prepare_slice(&mut self, landing: &Landing, pending: &mut Option<Merge>) {
        let mut merge = if let Some(merge) = pending.take() {
            merge
        } else if let Some(keys) = self.edit_keys() {
            Merge {
                keys: keys.into(),
                patches: Vec::new(),
            }
        } else {
            // A watercolor edge depends on the entire field.
            self.prepare(&landing.raster, landing.layer, &landing.label);
            return;
        };
        let count = merge.keys.len().min((SLICE_PIXELS as usize / AREA).max(1));
        let result = self.append_tiles(
            &landing.raster,
            merge.keys.drain(..count),
            &mut merge.patches,
        );
        if result.is_ok() && !merge.keys.is_empty() {
            *pending = Some(merge);
            return;
        }
        self.let_go_of_layer();
        self.ready =
            Some(result.map(|()| RasterEdit::new(landing.layer, &landing.label, merge.patches)));
    }

    /// [`Self::commit`] on private copies, its patches placed where
    /// they lie in `raster`.
    fn edit_apart(
        &self,
        raster: &RasterTile2D,
        layer: EntityId,
        label: &str,
    ) -> Result<RasterEdit, MergeError> {
        if let Some(keys) = self.edit_keys() {
            // Mixed color and pooling are expensive per tile. Keep the
            // painter fixed and merge independent tiles in patch order.
            if let Painting::Paint(painter) = &self.painting
                && painter.shares(&keys)
            {
                let base = raster.clone();
                let batches = painter.runs(&keys, move |core, chunk| {
                    let mut part = Vec::with_capacity(chunk.len());
                    Self::merge_tiles(
                        TileSource::Paint(core),
                        &base,
                        chunk.iter().copied(),
                        &mut part,
                    )
                    .map_err(|error| error.to_string())?;
                    Ok(part)
                });
                // A failed job has touched only private copies. Retry
                // on this worker to keep the usual merge error.
                if let Ok(patches) = batches {
                    return Ok(RasterEdit::new(layer, label, patches));
                }
            }
            let mut patches = Vec::new();
            self.append_tiles(raster, keys, &mut patches)?;
            return Ok(RasterEdit::new(layer, label, patches));
        }
        let empty = || Ok(RasterEdit::new(layer, label, Vec::new()));
        let Some(bounds) = self.bounds() else {
            return empty();
        };
        let (width, height) = (raster.width() as i32, raster.height() as i32);
        // Whole tiles of the layer, so the patches are cut as a merge
        // into the layer itself cuts them.
        let x0 = (bounds.x0.div_euclid(TILE) * TILE).max(0);
        let y0 = (bounds.y0.div_euclid(TILE) * TILE).max(0);
        let x1 = ((bounds.x1 + TILE - 1).div_euclid(TILE) * TILE).min(width);
        let y1 = ((bounds.y1 + TILE - 1).div_euclid(TILE) * TILE).min(height);
        if x0 >= x1 || y0 >= y1 {
            return empty();
        }
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let format = raster.format();
        let Some(mut part) = raster.cut([x0 as u32, y0 as u32, w, h]) else {
            return Err(MergeError::Format(format));
        };
        let edit = self.commit(&mut part, [x0, y0], layer, label)?;
        let patches = edit
            .patches()
            .iter()
            .map(|patch| RasterPatch {
                x: patch.x + x0 as u32,
                y: patch.y + y0 as u32,
                ..patch.clone()
            })
            .collect();
        Ok(RasterEdit::new(layer, label, patches))
    }

    /// Lets a stroke with paint behaviours share its big work with
    /// `pool`'s threads: a big dab of a mixing brush is worked out and
    /// written on several, and the tiles an update changed are laid for
    /// the live view on several. Every pixel is still the same
    /// arithmetic in the same order, so the stroke lays the same bytes
    /// as on one thread. (A round tip's coverage is shared by its bands
    /// already.)
    pub fn share(&mut self, pool: Arc<JobPool>) {
        if let Painting::Paint(painter) = &mut self.painting {
            painter.share(pool);
        }
    }

    /// `true` when the stroke lays its paint through its paint
    /// behaviours ([`crate::paint::PaintStroke`]), not as a round tip's
    /// coverage.
    #[must_use]
    pub const fn paints_behaviours(&self) -> bool {
        matches!(self.painting, Painting::Paint(_))
    }

    /// What the compositor shows of it.
    #[must_use]
    pub fn live(&self) -> Arc<LiveView> {
        Arc::clone(&self.live)
    }

    /// `true` once the pen has lifted and everything is laid.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.closed
    }

    /// The work laid so far (a round tip's; none is counted for paint
    /// behaviours).
    #[must_use]
    pub fn counters(&self) -> Counters {
        match &self.painting {
            Painting::Round(stroke) => stroke.bands.counters(),
            Painting::Paint(_) => Counters::default(),
        }
    }

    /// The coverage of layer pixel `(x, y)`, as the merge lays it (a
    /// round tip's; 0 for paint behaviours, which show laid pixels).
    #[must_use]
    pub fn coverage(&self, x: i32, y: i32) -> u16 {
        match &self.painting {
            Painting::Round(stroke) => stroke.bands.coverage(x, y),
            Painting::Paint(_) => 0,
        }
    }

    /// How many stroke points the stroke holds on to: the ones that
    /// may still change. It stays small however long the stroke is,
    /// since the points that are final are laid and let go.
    #[must_use]
    pub fn held_points(&self) -> usize {
        match &self.painting {
            Painting::Round(stroke) => stroke.pipeline.held(),
            Painting::Paint(painter) => painter.held(),
        }
    }

    /// The tiles laid since the last call, in order.
    pub fn take_dirty(&mut self) -> Vec<TileKey> {
        std::mem::take(&mut self.dirty)
    }

    /// Lays the samples at the front of `queue`, taking them out: all of
    /// them, or with `budget` until about that many pixels of work are
    /// done (at least one sample). Big work goes to `pool`'s threads.
    ///
    /// # Errors
    /// When a job of the pool failed: the stroke cannot be trusted.
    pub fn update(
        &mut self,
        queue: &mut VecDeque<Sample>,
        budget: Option<u64>,
        pool: Option<&JobPool>,
    ) -> Result<(), String> {
        self.update_until(queue, budget, pool, &|| false)
    }

    /// [`Self::update`] that also stops, leaving the rest in `queue`,
    /// once `stop` says so (asked after every sample; at least one is
    /// laid). How the samples are cut into updates does not change what
    /// is painted.
    ///
    /// # Errors
    /// When a job of the pool failed: the stroke cannot be trusted.
    pub fn update_until(
        &mut self,
        queue: &mut VecDeque<Sample>,
        budget: Option<u64>,
        pool: Option<&JobPool>,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        self.advance(queue, budget, pool, stop, false)
    }

    // Publishing a finished watercolor stroke to the live view can run
    // the entire finishing pass twice. For a direct layer commit keep
    // the previous preview until the edit, including its edge, is ready.
    fn advance(
        &mut self,
        queue: &mut VecDeque<Sample>,
        budget: Option<u64>,
        pool: Option<&JobPool>,
        stop: &dyn Fn() -> bool,
        direct: bool,
    ) -> Result<(), String> {
        if queue.is_empty() || self.closed {
            queue.clear();
            return Ok(());
        }
        match &mut self.painting {
            Painting::Round(stroke) => {
                let RoundStroke {
                    pipeline,
                    round,
                    pixel,
                    bands,
                } = &mut **stroke;
                let mut work = Work::default();
                let mut reach = 0;
                let mut taken = 0;
                while let Some(sample) = queue.pop_front() {
                    taken += 1;
                    pipeline.push(sample);
                    if let Some(pixel) = pixel {
                        let before = work.pixels.len();
                        pixel.fresh(&pipeline.take_committed(), &mut work.pixels);
                        reach += work.pixels[before..]
                            .iter()
                            .map(PixelDab::cost)
                            .sum::<u64>();
                    } else {
                        let before = work.committed.len();
                        round.fresh(&pipeline.take_committed(), &mut work.committed);
                        reach += work.committed[before..]
                            .iter()
                            .map(bands::reach)
                            .sum::<u64>();
                    }
                    if pipeline.is_done() {
                        match pixel {
                            Some(pixel) => pixel.close(&mut work.pixels),
                            None => round.close(&mut work.committed),
                        }
                        self.closed = true;
                        queue.clear();
                        break;
                    }
                    if budget.is_some_and(|budget| reach >= budget) || stop() {
                        break;
                    }
                }
                work.tail = if self.closed {
                    Some(Vec::new())
                } else if queue.is_empty() {
                    let tail = pipeline.preview_tail();
                    Some(match pixel {
                        Some(pixel) => {
                            work.pixel_tail = pixel.tail(&tail);
                            Vec::new()
                        }
                        None => round.tail(&tail),
                    })
                } else {
                    // A slice that leaves samples for the next one: the
                    // tail is drawn once they are laid, not again for
                    // every slice of a stall (it is the same size as a
                    // slice for a big brush).
                    None
                };
                let provisional = work.tail.as_ref().map(|tail| {
                    let pixels = work.pixel_tail.iter().map(PixelDab::cost);
                    tail.iter()
                        .map(bands::reach)
                        .chain(pixels)
                        .fold(0, u64::saturating_add)
                });
                bands.lay(&Arc::new(work), pool)?;
                if self.closed {
                    bands.settle();
                }
                let dirty = bands.take_dirty();
                if !self.closed || !direct {
                    self.live.show(bands, &dirty);
                }
                self.live.went_on(taken, reach, provisional);
                self.dirty.extend(dirty);
            }
            Painting::Paint(painter) => {
                let mut reach = 0;
                let mut taken = 0;
                while let Some(sample) = queue.pop_front() {
                    taken += 1;
                    reach += painter.push(sample);
                    if painter.is_closed() {
                        self.closed = true;
                        queue.clear();
                        break;
                    }
                    if budget.is_some_and(|budget| reach >= budget) || stop() {
                        break;
                    }
                }
                let provisional = if self.closed {
                    Some(0)
                } else if queue.is_empty() {
                    Some(painter.tail())
                } else {
                    None
                };
                if let Some(error) = painter.failure() {
                    return Err(error);
                }
                let dirty = painter.take_dirty();
                if !self.closed || !direct {
                    self.live
                        .show_pixels(painter.laid(&dirty)?, painter.bounds());
                }
                self.live.went_on(taken, reach, provisional);
                self.dirty.extend(dirty);
            }
        }
        self.dirty.sort_unstable();
        self.dirty.dedup();
        Ok(())
    }

    /// The pen never said it lifted: the stroke ends as drawn.
    fn close(&mut self, pool: Option<&JobPool>) -> Result<(), String> {
        if self.closed {
            return Ok(());
        }
        match &mut self.painting {
            Painting::Round(stroke) => {
                let RoundStroke {
                    pipeline,
                    round,
                    pixel,
                    bands,
                } = &mut **stroke;
                let mut work = Work {
                    tail: Some(Vec::new()),
                    ..Work::default()
                };
                match pixel {
                    Some(pixel) => work.pixels = pixel.tail(&pipeline.tail()),
                    None => work.committed = round.tail(&pipeline.tail()),
                }
                bands.lay(&Arc::new(work), pool)?;
                bands.settle();
                let dirty = bands.take_dirty();
                self.live.show(bands, &dirty);
                self.dirty.extend(dirty);
            }
            Painting::Paint(painter) => {
                painter.close();
                if let Some(error) = painter.failure() {
                    return Err(error);
                }
                let dirty = painter.take_dirty();
                self.live
                    .show_pixels(painter.laid(&dirty)?, painter.bounds());
                self.dirty.extend(dirty);
            }
        }
        self.closed = true;
        self.live.went_on(0, 0, Some(0));
        Ok(())
    }

    /// Lets go of the snapshot of the layer a stroke with paint
    /// behaviours read (call it once the stroke is finished, before its
    /// layer is written, so the layer's pixels are not copied for a
    /// snapshot nobody reads any more). The live view keeps what it shows.
    pub fn let_go_of_layer(&mut self) {
        if let Painting::Paint(painter) = &mut self.painting {
            painter.let_go_of_layer();
        }
    }

    /// The layer pixels the stroke covers, tile by tile.
    #[must_use]
    pub fn bounds(&self) -> Option<PixelRect> {
        match &self.painting {
            Painting::Round(stroke) => stroke.bands.bounds(),
            Painting::Paint(painter) => painter.bounds(),
        }
    }

    /// Merges the stroke into `raster` (layer `layer`, whose pixel
    /// `(0, 0)` is layer pixel `origin`) and answers the edit that did
    /// it, already applied: the bytes of each changed tile before and
    /// after, under `label`. A stroke that changed nothing answers an
    /// empty edit.
    ///
    /// # Errors
    /// For a raster without 8-bit color.
    pub fn commit(
        &self,
        raster: &mut RasterTile2D,
        origin: [i32; 2],
        layer: EntityId,
        label: &str,
    ) -> Result<RasterEdit, MergeError> {
        let bands = match &self.painting {
            Painting::Round(stroke) => &stroke.bands,
            Painting::Paint(painter) => return painter.commit(raster, origin, layer, label),
        };
        let (width, height) = (raster.width() as i32, raster.height() as i32);
        let mut rects = Vec::new();
        for key in bands.keys() {
            let [tx, ty] = key.origin();
            let x0 = (tx - origin[0]).max(0);
            let x1 = (tx + TILE - origin[0]).min(width);
            let y0 = (ty - origin[1]).max(0);
            let y1 = (ty + TILE - origin[1]).min(height);
            if x0 < x1 && y0 < y1 {
                let rect = [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32];
                let Some(before) = raster.cut(rect) else {
                    return Err(MergeError::Format(raster.format()));
                };
                rects.push((rect, before));
            }
        }
        bands.merge(raster, origin, self.live.ink())?;
        Ok(RasterEdit::new(layer, label, changed(raster, &rects)))
    }
}

/// The patches of the tiles of `raster` that differ from what they held
/// before.
fn changed(raster: &RasterTile2D, before: &[([u32; 4], RasterTile2D)]) -> Vec<RasterPatch> {
    before
        .iter()
        .filter_map(|(rect, before)| RasterPatch::capture_cut(raster, *rect, before))
        .filter(|patch| !patch.is_same())
        .collect()
}

/// Where the worker's stroke is.
#[derive(Debug)]
enum State {
    /// Here, waiting for samples.
    Idle(Box<Stroke>),
    /// In a job of the pool.
    Busy(JobHandle<Box<Stroke>>),
    /// A job failed; the stroke is lost.
    Failed,
}

/// An unfinished inline merge. Nothing has been written to the layer
/// yet, so a forced finish can still use the ordinary synchronous commit.
#[derive(Debug)]
struct Merge {
    keys: VecDeque<TileKey>,
    patches: Vec<RasterPatch>,
}

/// A stroke being drawn: the interface queues samples and polls; the
/// stroke is laid on the shared pool (see the module).
#[derive(Debug)]
pub struct StrokeWorker {
    pool: Arc<JobPool>,
    queue: VecDeque<Sample>,
    state: State,
    live: Arc<LiveView>,
    dirty: Vec<TileKey>,
    /// Samples pushed so far.
    pushed: u64,
    /// Applied as soon as the job preceding the lift returns.
    suppress_flick: bool,
    /// Where the finished stroke goes, once the pen has lifted and the
    /// stroke is to settle without the interface waiting for it.
    landing: Option<Landing>,
    merge: Option<Merge>,
    direct: bool,
}

impl StrokeWorker {
    /// Starts a stroke of `brush`, drawn as `settings` say, laid on
    /// `pool`.
    #[must_use]
    pub fn start(pool: Arc<JobPool>, brush: &Brush, settings: Settings) -> Self {
        Self::start_on(pool, brush, settings, Canvas::default())
    }

    /// Starts a stroke of `brush`, drawn as `settings` say on `canvas`,
    /// laid on `pool`.
    #[must_use]
    pub fn start_on(pool: Arc<JobPool>, brush: &Brush, settings: Settings, canvas: Canvas) -> Self {
        let bands = pool.threads().clamp(1, MOST_BANDS);
        let mut stroke = Stroke::on(brush, settings, bands, canvas);
        if pool.threads() > 1 {
            stroke.share(Arc::clone(&pool));
        }
        Self {
            live: stroke.live(),
            pool,
            queue: VecDeque::new(),
            state: State::Idle(Box::new(stroke)),
            dirty: Vec::new(),
            pushed: 0,
            suppress_flick: false,
            landing: None,
            merge: None,
            direct: false,
        }
    }

    /// The pen has lifted (push the lift first): once every sample is
    /// laid, the stroke's edit of `landing` is worked out on the pool
    /// too, away from the interface ([`Stroke::prepare`]). Keep calling
    /// [`Self::poll`]; when [`Self::is_settled`], [`Self::finish`]
    /// answers at once with the stroke and its edit
    /// ([`Stroke::take_edit`]). The layer must stay as `landing` holds it
    /// until then.
    pub fn settle(&mut self, landing: Landing) {
        self.merge = None;
        self.landing = Some(landing);
    }

    /// Skip the last live preview. Use only when the caller will commit
    /// directly to the target and also refresh the tiles returned by
    /// [`Stroke::take_dirty`] after [`Self::finish`]. An edit with no
    /// changed pixels can still need to clear a provisional tail.
    pub fn commit_without_last_preview(&mut self) {
        self.direct = true;
    }

    /// `true` when nothing is left to wait for: every sample pushed is
    /// laid and, after [`Self::settle`], the edit is worked out (or a
    /// job failed and the stroke is lost).
    #[must_use]
    pub fn is_settled(&self) -> bool {
        match &self.state {
            State::Idle(stroke) => {
                self.queue.is_empty()
                    && stroke.is_done()
                    && (self.landing.is_none() || stroke.is_prepared())
            }
            State::Busy(_) => false,
            State::Failed => true,
        }
    }

    /// About how many pixels of work are left before the stroke has
    /// laid every sample pushed so far: the samples not laid yet, each
    /// taken to cost what the laid ones did on average (`guess` pixels
    /// each while none is laid), plus any provisional work that must be
    /// repainted to finish a stroke. What an interface asks before it
    /// decides to wait for the stroke or to let it settle on its own.
    #[must_use]
    pub fn work_left(&self, guess: u64) -> u64 {
        let (laid, work) = self.live.progress();
        let each = work.checked_div(laid).unwrap_or(guess);
        self.pushed
            .saturating_sub(laid)
            .saturating_mul(each.max(1))
            .saturating_add(self.live.provisional())
    }

    /// What the compositor shows of the stroke.
    #[must_use]
    pub fn live(&self) -> Arc<LiveView> {
        Arc::clone(&self.live)
    }

    /// Queues the device's next sample. Nothing is laid here.
    pub fn push(&mut self, sample: Sample) {
        self.queue.push_back(sample);
        self.pushed += 1;
    }

    /// Queues samples, as a frame hands them over.
    pub fn push_all(&mut self, samples: &[Sample]) {
        self.queue.extend(samples.iter().copied());
        self.pushed += samples.len() as u64;
    }

    /// `true` while a job lays the stroke.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(self.state, State::Busy(_))
    }

    /// `true` when a job failed and the stroke is lost.
    #[must_use]
    pub fn has_failed(&self) -> bool {
        matches!(self.state, State::Failed)
    }

    /// The work laid so far, while no job holds the stroke (on a pool
    /// without threads, always).
    #[must_use]
    pub fn counters(&self) -> Option<Counters> {
        match &self.state {
            State::Idle(stroke) => Some(stroke.counters()),
            State::Busy(_) | State::Failed => None,
        }
    }

    /// Samples queued and not laid yet.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// Takes back a finished job, and hands the queued samples to a new
    /// one (or, on a pool without threads, lays one slice of them here).
    /// Answers the tiles laid since the last poll, in order: what the
    /// compositor shows again.
    pub fn poll(&mut self) -> Vec<TileKey> {
        self.harvest(false);
        if let State::Idle(stroke) = &self.state
            && (!self.queue.is_empty()
                || (self.landing.is_some() && stroke.is_done() && !stroke.is_prepared()))
        {
            self.kick();
        }
        // An inline pool finished its job as it was spawned.
        self.harvest(false);
        let mut dirty = std::mem::take(&mut self.dirty);
        // What a job under way has laid already shows too.
        dirty.extend(self.live.take_fresh());
        dirty.sort_unstable();
        dirty.dedup();
        dirty
    }

    /// Takes a finished job's stroke back (`wait`: waits for it).
    fn harvest(&mut self, wait: bool) {
        let State::Busy(job) = &mut self.state else {
            return;
        };
        let result = if wait {
            let State::Busy(job) = std::mem::replace(&mut self.state, State::Failed) else {
                return;
            };
            job.wait()
        } else {
            match job.try_take() {
                Some(result) => result,
                None => return,
            }
        };
        self.state = match result {
            Ok(mut stroke) => {
                if !self.direct || !stroke.is_done() {
                    self.dirty.extend(stroke.take_dirty());
                }
                State::Idle(stroke)
            }
            Err(_) => State::Failed,
        };
    }

    /// Prevent this stroke from extending on lift. Call before pushing
    /// the up sample. A job still laying earlier contacts can continue.
    pub fn suppress_flick(&mut self) {
        self.suppress_flick = true;
    }

    /// Every route that can lay the pending lift goes through here,
    /// including inline strokes and a synchronous finish without a poll.
    fn take_idle(&mut self) -> Option<Box<Stroke>> {
        let State::Idle(mut stroke) = std::mem::replace(&mut self.state, State::Failed) else {
            return None;
        };
        if std::mem::take(&mut self.suppress_flick) {
            match &mut stroke.painting {
                Painting::Round(round) => round.pipeline.suppress_flick(),
                Painting::Paint(painter) => painter.suppress_flick(),
            }
        }
        Some(stroke)
    }

    /// Sends the queued samples to be laid.
    fn kick(&mut self) {
        let Some(mut stroke) = self.take_idle() else {
            return;
        };
        let direct = self.direct;
        if self.pool.threads() == 0 {
            // No threads: one slice here, the rest on the next frames.
            self.state = match stroke.advance(
                &mut self.queue,
                Some(SLICE_PIXELS),
                None,
                &|| false,
                direct,
            ) {
                Ok(()) => {
                    if let (true, Some(landing)) = (stroke.is_done(), &self.landing) {
                        stroke.prepare_slice(landing, &mut self.merge);
                    }
                    if !direct || !stroke.is_done() {
                        self.dirty.extend(stroke.take_dirty());
                    }
                    State::Idle(stroke)
                }
                Err(_) => State::Failed,
            };
            return;
        }
        let mut queue = std::mem::take(&mut self.queue);
        let pool = Arc::clone(&self.pool);
        let landing = self.landing.clone();
        self.state = State::Busy(self.pool.spawn("brush stroke", move |job| {
            // A slice at a time: after each the live view shows what was
            // laid, so a worker that is behind the pen still shows the
            // stroke growing, and a stroke given up stops at once.
            while !queue.is_empty() {
                let began = sue_core::clock::Instant::now();
                let stop = || job.is_cancelled() || began.elapsed() >= SLICE;
                stroke.advance(&mut queue, None, Some(&pool), &stop, direct)?;
                if job.is_cancelled() {
                    return Err("the stroke was given up".to_owned());
                }
            }
            if let (true, Some(landing)) = (stroke.is_done(), landing) {
                let (raster, label) = (&landing.raster, &landing.label);
                stroke.prepare_on(Some(&pool), raster, landing.layer, label);
                // The job's hold on the layer's pixels goes before the
                // stroke comes back, so writing the layer copies nothing.
                drop(landing);
            }
            Ok(stroke)
        }));
    }

    /// Ends the stroke: waits for the job under way and lays every sample
    /// still queued (push the lift first). Answers the finished stroke to
    /// [commit](Stroke::commit), or `None` when a job failed. What is
    /// shown keeps showing until the caller [ends](LiveView::end) it,
    /// once the stroke is in its layer. This waits for the worker: an
    /// interface that must not asks [`Self::work_left`] first, and lets a
    /// stroke with much left [settle](Self::settle) instead.
    #[must_use]
    pub fn finish(mut self) -> Option<Stroke> {
        self.harvest(true);
        let mut stroke = self.take_idle()?;
        let pool = (self.pool.threads() > 0).then_some(self.pool.as_ref());
        stroke
            .advance(&mut self.queue, None, pool, &|| false, self.direct)
            .ok()?;
        stroke.close(pool).ok()?;
        // The worker's own hold on the layer's pixels goes with it.
        self.landing = None;
        Some(*stroke)
    }

    /// Gives the stroke up: nothing of it is shown, and nothing reaches a
    /// layer. A job under way is waited for and dropped (see the `Drop`
    /// of [`StrokeWorker`]).
    pub fn abandon(self) {
        self.live.end();
    }
}

impl Drop for StrokeWorker {
    /// Waits for the job under way, if any. A stroke's job waits for its
    /// bands' jobs on the same pool; were a worker dropped with its job
    /// still running and the next stroke's job started beside it, two
    /// waiting jobs could hold every thread of a small pool while their
    /// bands queue behind them, and nothing would ever finish. Waiting
    /// here keeps one stroke job at a time on the pool. It costs at most
    /// one update's work, once, when a stroke is given up.
    fn drop(&mut self) {
        if let State::Busy(job) = &self.state {
            // Nobody wants the rest: the job stops after the sample it
            // is laying.
            job.cancel();
            self.harvest(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Device, Kind};
    use sue_model::brush::param;

    #[test]
    fn sharing_a_pen_stroke_keeps_each_patch_and_its_coverage() {
        let mut base = RasterTile2D::blank(1500, 1300, PixelFormat::Rgba8).unwrap();
        let part = base.bytes_mut_in([300, 200, 700, 500]).unwrap();
        for (i, pixel) in part.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (i % 1500, i / 1500);
            if (300..1000).contains(&x) && (200..700).contains(&y) {
                *pixel = [i as u8, (i >> 3) as u8, 120, (i >> 8) as u8];
            }
        }
        let mut preset = crate::presets::find("sue.pen.g_pen").unwrap();
        preset.set(param::SIZE, 420.0);
        let brush = Brush::new(preset, [0.1, 0.4, 0.8]);
        let mut path = VecDeque::new();
        for i in 0..40 {
            let x = i as f32;
            path.push_back(Sample::new(
                if i == 0 { Kind::Down } else { Kind::Move },
                [-40.0 + x * 40.0, 650.0 + 500.0 * (x * 0.4).sin()],
                f64::from(x) * 0.009,
            ));
        }
        path.push_back(Sample::new(Kind::Up, [1540.0, 640.0], 0.4));
        let mut stroke = Stroke::new(&brush, Settings::new(Device::MOUSE), 3);
        stroke.update(&mut path, None, None).unwrap();
        let alone = stroke.edit_apart(&base, EntityId::NIL, "pen").unwrap();
        assert!(alone.patches().len() >= SHARED_TILES);
        let keys = stroke.edit_keys();
        let pool = JobPool::new(3);
        let shared = stroke.merge_shared(&pool, &base).expect("long enough");
        assert_eq!(alone.patches(), shared);
        assert_eq!(keys, stroke.edit_keys(), "the coverage came back");
        // A layer without color: said as one thread says it.
        let gray = RasterTile2D::blank(1500, 1300, PixelFormat::Gray8).unwrap();
        assert_eq!(stroke.merge_shared(&pool, &gray), None);
        assert_eq!(keys, stroke.edit_keys());
        let refused = stroke.edit_apart(&gray, EntityId::NIL, "pen").err();
        assert_eq!(refused, Some(MergeError::Format(PixelFormat::Gray8)));
    }

    /// A wide pen mirrored by a symmetry ruler: a stroke for each copy,
    /// as many as the pool has workers or more, and each hands out bands
    /// to the same pool.
    #[test]
    fn mirrored_strokes_of_a_wide_pen_all_finish_on_a_small_computer() {
        let mut preset = crate::presets::find("sue.pen.g_pen").unwrap();
        preset.set(param::SIZE, 700.0);
        let brush = Brush::new(preset, [0.0; 3]);
        let (say, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let pool = Arc::new(JobPool::new(3));
            let mut copies: Vec<_> = (0..6)
                .map(|_| {
                    StrokeWorker::start(Arc::clone(&pool), &brush, Settings::new(Device::MOUSE))
                })
                .collect();
            for i in 0..40 {
                let kind = if i == 0 { Kind::Down } else { Kind::Move };
                let at = [i as f32 * 60.0, 900.0 + (i % 5) as f32 * 90.0];
                for copy in &mut copies {
                    copy.push(Sample::new(kind, at, f64::from(i) * 0.008));
                    copy.poll();
                }
            }
            let lift = Sample::new(Kind::Up, [2340.0, 1260.0], 0.33);
            let bounds: Vec<_> = copies
                .into_iter()
                .map(|mut copy| {
                    copy.push(lift);
                    copy.finish().and_then(|stroke| stroke.live().bounds())
                })
                .collect();
            say.send(bounds).unwrap();
        });
        let bounds = heard
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the copies wait for each other");
        assert!(bounds[0].is_some());
        assert!(bounds.iter().all(|other| *other == bounds[0]));
    }

    #[test]
    fn sharing_the_final_wash_keeps_each_patch_byte_and_tile_in_order() {
        let mut base = RasterTile2D::new(509, 315, PixelFormat::Rgba8).unwrap();
        for (i, pixel) in base
            .bytes_mut()
            .unwrap()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            *pixel = [i as u8, (i >> 3) as u8, 120, (i >> 8) as u8];
        }
        let settings = Settings::new(Device::MOUSE);
        let pool = Arc::new(JobPool::new(3));
        for id in ["sue.brush.round_watercolor", "sue.brush.oil_paint"] {
            let mut preset = crate::presets::find(id).unwrap();
            preset.set(param::SIZE, 83.);
            let brush = Brush::new(preset, [0.14, 0.38, 0.86]);
            let mut path = VecDeque::new();
            for i in 0..49 {
                let x = i as f32;
                path.push_back(Sample::new(
                    if i == 0 { Kind::Down } else { Kind::Move },
                    [-16. + x * 11.5, 156. + 144. * (x * 0.27).sin()],
                    f64::from(x) * 0.009,
                ));
            }
            path.push_back(Sample::new(Kind::Up, [536., 196.], 0.44));
            let mut stroke = Stroke::on(
                &brush,
                settings,
                1,
                Canvas {
                    snapshot: Some(base.clone()),
                    ..Canvas::default()
                },
            );
            stroke.update(&mut path, None, None).unwrap();
            let reference = stroke.edit_apart(&base, EntityId::NIL, "layer").unwrap();
            assert!(reference.patches().len() >= 12);
            stroke.share(Arc::clone(&pool));
            let Painting::Paint(painter) = &stroke.painting else {
                panic!("mixing brush")
            };
            assert!(painter.shares(&stroke.edit_keys().unwrap()));
            let concurrent = stroke.edit_apart(&base, EntityId::NIL, "layer").unwrap();
            assert_eq!(reference.patches(), concurrent.patches());
        }
    }

    #[test]
    fn direct_watercolor_commit_keeps_final_tiles_for_the_layer_refresh() {
        let base = RasterTile2D::new(191, 117, PixelFormat::Rgba8).unwrap();
        let mut preset = crate::presets::find("sue.brush.round_watercolor").unwrap();
        preset.set(param::SIZE, 26.);
        let brush = Brush::new(preset, [0.6, 0.2, 0.7]);
        let settings = Settings::new(Device::MOUSE);
        let samples = [
            Sample::new(Kind::Down, [36., 22.], 0.0),
            Sample::new(Kind::Move, [85., 46.], 0.04),
            Sample::new(Kind::Move, [156., 64.], 0.08),
            Sample::new(Kind::Up, [156., 64.], 0.10),
        ];
        let canvas = Canvas {
            snapshot: Some(base.clone()),
            ..Canvas::default()
        };
        let mut reference = Stroke::on(&brush, settings, 1, canvas.clone());
        reference.update(&mut samples.into(), None, None).unwrap();
        let expected = reference.edit_apart(&base, EntityId::NIL, "Wash").unwrap();
        let tiles = reference.take_dirty();
        assert!(!tiles.is_empty() && !expected.patches().is_empty());
        for immediately in [false, true] {
            let mut worker = StrokeWorker::start_on(
                Arc::new(JobPool::inline()),
                &brush,
                settings,
                canvas.clone(),
            );
            worker.push_all(&samples);
            worker.commit_without_last_preview();
            worker.settle(Landing {
                raster: base.clone(),
                layer: EntityId::NIL,
                label: "Wash".into(),
            });
            if !immediately {
                assert!(worker.poll().is_empty());
                assert!(worker.is_settled());
            }
            assert!(worker.live().bounds().is_none());
            let mut done = worker.finish().unwrap();
            assert_eq!(tiles, done.take_dirty());
            let edit = done
                .take_edit()
                .unwrap_or_else(|| done.edit_apart(&base, EntityId::NIL, "Wash"))
                .unwrap();
            assert_eq!(edit.patches(), expected.patches());
        }
    }

    #[test]
    fn inline_merge_yields_between_tiles_and_publishes_one_complete_edit() {
        let width = (SLICE_PIXELS as usize / AREA + 4) * TILE as usize;
        let height = TILE as usize;
        let base = RasterTile2D::from_bytes(
            width as u32,
            height as u32,
            PixelFormat::Rgba8,
            vec![0; width * height * 4],
        )
        .unwrap();
        let mut preset = BrushPreset::new("Pen");
        preset.set(param::SIZE, 10.0);
        let brush = Brush::new(preset, [0.0; 3]);
        let settings = Settings::new(Device::MOUSE);
        let start = [4., 24.];
        let end = [width as f32 - 4., 24.];
        let samples = [
            Sample::new(Kind::Down, start, 0.0),
            Sample::new(Kind::Move, end, 0.32),
            Sample::new(Kind::Up, end, 0.33),
        ];
        let mut reference = Stroke::new(&brush, settings, 1);
        reference.update(&mut samples.into(), None, None).unwrap();
        let expected = reference.edit_apart(&base, EntityId::NIL, "Pen").unwrap();
        assert!(expected.patches().len() > SLICE_PIXELS as usize / AREA);

        for interrupt in [false, true] {
            let mut worker = StrokeWorker::start(Arc::new(JobPool::inline()), &brush, settings);
            worker.push_all(&samples);
            worker.settle(Landing {
                raster: base.clone(),
                layer: EntityId::NIL,
                label: "Pen".into(),
            });
            for _ in 0..samples.len() {
                let _ = worker.poll();
                if worker.merge.is_some() {
                    break;
                }
            }
            assert!(worker.merge.is_some());
            assert!(!worker.is_settled());
            if !interrupt {
                let _ = worker.poll();
                assert!(worker.is_settled());
            }
            let mut stroke = worker.finish().unwrap();
            let actual = if interrupt {
                assert!(!stroke.is_prepared());
                let mut layer = base.clone();
                stroke
                    .commit(&mut layer, [0, 0], EntityId::NIL, "Pen")
                    .unwrap()
            } else {
                stroke.take_edit().unwrap().unwrap()
            };
            assert_eq!(actual.patches(), expected.patches());
        }
    }

    #[test]
    fn preparation_visits_the_diagonal_not_the_whole_square() {
        for build_up in [false, true] {
            let mut preset = BrushPreset::new("Pen");
            preset.set(param::SIZE, 8.0);
            preset.build_up = build_up;
            let brush = Brush::new(preset, [0.0; 3]);
            let mut stroke = Stroke::new(&brush, Settings::new(Device::MOUSE), 1);
            let mut queue = [
                Sample::new(Kind::Down, [8.0, 8.0], 0.0),
                Sample::new(Kind::Move, [1016.0, 1016.0], 0.15),
                Sample::new(Kind::Up, [1016.0, 1016.0], 0.16),
            ]
            .into();
            stroke.update(&mut queue, None, None).unwrap();
            let keys = stroke.edit_keys().expect("no watercolor edge");
            // A 16 by 16 square. Only the diagonal and its immediate
            // neighbours can contain paint.
            assert!((16..=46).contains(&keys.len()), "{keys:?}");
            assert!(keys.iter().all(|key| (key.x - key.y).abs() <= 1));
            assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }
}
