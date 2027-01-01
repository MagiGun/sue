//! One stroke with every paint behaviour, from stroke points to the
//! layer: what a studio's brush adapter (and the worker, P3-6) drives.
//!
//! A [`PaintStroke`] picks where the stroke collects its paint: as
//! coverage ([`StrokeBuffer`]) for a brush of one color, with a color
//! per pixel ([`ColorBuffer`]) when its dabs differ in color, or on a
//! [`WetCanvas`] when it mixes with the picture. It plans the dabs
//! ([`Planner`]), stamps them, keeps the dual brush's mask beside them,
//! and on lift shapes the whole stroke ([`Finish`]) and lays it
//! ([`lay_field`]) in the brush's blend mode, behind the layer, or as
//! an eraser on one layer or on many.

use std::borrow::Cow;
use std::sync::Arc;

use sue_core::{JobPool, RasterTile2D};
use sue_model::BrushPreset;
use sue_model::brush::{EngineKind, Spacing, TipSource, param};

use super::chance::Chance;
use super::color::Jitter;
use super::color_buffer::ColorBuffer;
use super::corners::{WINDOW, rounded};
use super::finish::{Field, Finish};
use super::lay::{EraseTarget, Lay, lay_field};
use super::math::unit;
use super::overflow::Region;
use super::plan::{PlanSettings, Planned, Planner, edge_of};
use super::settings::{Behaviours, DualBrush, TipOrder, Tone};
use super::stamp::{Tips, join_flat, stamp_coverage, stamp_coverage_shared};
use super::wet::{Backdrop, MixingSpace, SharedTips, SplitLoad, Wet, WetCanvas, blender};
use crate::buffer::{Combine, MergeError, StrokeBuffer, TILE, TileKey, TileSet};
use crate::input::{Pipeline, StrokePoint};
use crate::pixel::{PixelDab, PixelLine, PixelTip};
use crate::raster::{PixelRect, TipImage};
use crate::texture::{Paper, StrokeTexture, Texture};

/// The colors a stroke paints with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    /// The main color, straight sRGB 0 to 1.
    pub main: [f32; 3],
    /// The sub color (color jitter pulls toward it).
    pub sub: [f32; 3],
}

/// What the stroke reads besides its points: the pictures its tips and
/// its paper come from (decoded by whoever holds the files the preset
/// names by hash) and the region the paint is kept in (anti-overflow,
/// a selection). Shared, so a stroke can own them and move to a worker
/// thread without copying a picture (Rule 5).
#[derive(Clone, Debug, Default)]
pub struct Resources {
    /// The tip's pictures, in the preset's order.
    pub pictures: Arc<[TipImage]>,
    /// The dual brush's pictures, in its order.
    pub dual_pictures: Arc<[TipImage]>,
    /// The paper, when the brush is textured.
    pub paper: Option<Arc<Paper>>,
    /// Where the paint may land: anti-overflow's region, a selection, or
    /// both multiplied.
    pub overflow: Option<Arc<Region>>,
}

/// Where a stroke collects its paint.
#[derive(Clone, Debug)]
enum Target {
    Coverage(StrokeBuffer),
    Color(ColorBuffer),
    Wet(Box<WetCanvas>),
}

mod ribbon;
use ribbon::RibbonPath;

/// The dual brush's mask and its own plan.
#[derive(Clone, Debug)]
struct Dual {
    settings: DualBrush,
    buffer: StrokeBuffer,
    planner: Planner,
}

/// One stroke with every paint behaviour.
#[derive(Clone, Debug)]
pub struct PaintStroke {
    behaviours: Behaviours,
    /// Refresh all covered tiles once on lift for deferred pooling.
    reveal_pooling: bool,
    lay: Lay,
    target: Target,
    planner: Planner,
    dual: Option<Dual>,
    pictures: Arc<[TipImage]>,
    dual_pictures: Arc<[TipImage]>,
    /// The width of a hard round rim's antialiasing.
    edge: f32,
    texture: Option<StrokeTexture>,
    overflow: Option<Arc<Region>>,
    /// Committed points not yet planned, kept while corners are rounded
    /// (sharp angles off), with the points before them they read.
    waiting: Vec<StrokePoint>,
    /// How many of `waiting` at its start are context only.
    context: usize,
    scratch: Vec<Planned>,
    /// A continuous flat pen joins the rims of adjacent dabs, including
    /// the last committed one when replacing a provisional tail.
    flat_pen: bool,
    last_nib: Option<Planned>,
    /// A ribbon brush (its tip bent along the stroke), when the stroke
    /// is one.
    ribbon: Option<RibbonPath>,
    /// A pixel tip's line, when the brush has one: it lays its own dabs.
    pixel: Option<PixelLine>,
    /// The color of a dithered one's pixels, and of those between.
    dots: [[f32; 3]; 2],
    /// The threads big dabs are laid on, when the stroke has some
    /// ([`Self::share`]).
    pool: Option<Arc<JobPool>>,
    /// What went wrong on those threads, if anything did: the stroke
    /// cannot be trusted any more.
    failed: Option<String>,
    /// How many runs a big dab's rows are worked out in.
    runs: usize,
    /// A buffer big dabs' coverage is worked out in, kept from dab to
    /// dab.
    cover: Vec<f32>,
    /// How many times as large as it was drawn it is painted
    /// ([`Self::enlarge`]).
    by: f32,
    /// Its dabs lie apart, so each has to lay as much as it does even when
    /// it is less than a pixel wide.
    apart: bool,
    /// Where on its paper its pixel `[0, 0]` lies, in its pixels.
    place: [i32; 2],
}

impl PaintStroke {
    /// A stroke of `preset` with `behaviours`, in `colors`, with chance
    /// from `seed`, whose points carry their extra parameters in the
    /// order of `extra_keys` ([`crate::input::Pipeline::extra_keys`]).
    #[must_use]
    pub fn new(
        preset: &BrushPreset,
        behaviours: &Behaviours,
        resources: Resources,
        colors: Colors,
        seed: u64,
        extra_keys: &[String],
    ) -> Self {
        Self::new_scaled(preset, behaviours, resources, colors, seed, extra_keys, 1.0)
    }

    pub(crate) fn new_scaled(
        preset: &BrushPreset,
        behaviours: &Behaviours,
        resources: Resources,
        colors: Colors,
        seed: u64,
        extra_keys: &[String],
        scale: f32,
    ) -> Self {
        let jitter = Jitter::new(preset.color, seed, colors.main, colors.sub);
        // Old recordings only carry a mask, even on presets whose color
        // switch was on. Keep them on their original coverage path.
        let colored = if preset.engine == EngineKind::Ribbon {
            resources.pictures.first().is_some_and(TipImage::has_color)
        } else {
            resources.pictures.iter().any(TipImage::has_color)
        };
        let keep = !preset.erase
            && matches!(
                &preset.tip,
                TipSource::Images {
                    keep_colors: true,
                    ..
                }
            );
        let pictures = if colored && !keep {
            resources.pictures.iter().map(TipImage::mask).collect()
        } else {
            resources.pictures
        };
        let combine = if preset.build_up {
            Combine::BuildUp
        } else {
            Combine::Max
        };
        let wet = match &preset.engine {
            EngineKind::Blend(name) => blender(name),
            _ => None,
        }
        .or_else(|| preset.mix.map(|mixing| Wet::new(mixing, 1.0)));
        // An eraser, a blender and a picture keeping its own colors each
        // supply their own ink rules. Old brushes have no split setting.
        let load = if wet.is_some()
            && !preset.erase
            && !(colored && keep)
            && !matches!(preset.engine, EngineKind::Blend(_))
        {
            SplitLoad::of_preset(preset)
        } else {
            None
        };
        let registry = super::settings::registry();
        let size = registry
            .value(preset, sue_model::brush::param::SIZE)
            .filter(|size| size.is_finite() && *size > 0.0)
            .unwrap_or(10.0);
        let diameter = if preset.size_on_screen && scale.is_finite() && scale > 0.0 {
            size / scale
        } else {
            size
        };
        // Resolve once, before the wet and dry paths diverge. Basing the
        // filter on the most recent dab would reshape earlier tiles as
        // pressure changes. The mask itself protects narrow passages.
        let mut behaviours = behaviours.clone();
        if behaviours.edge_follows_size {
            let aspect = registry
                .value(preset, sue_model::brush::param::ASPECT)
                .filter(|v| v.is_finite())
                .unwrap_or(1.0)
                .clamp(0.01, 1.0);
            behaviours.watercolor = behaviours.effective_watercolor(diameter * aspect);
        }
        let bristles = behaviours.texture.as_ref().filter(|choice| {
            !preset.erase && !matches!(preset.engine, EngineKind::Blend(_)) && behaviours.dry_medium.is_none()
                && matches!(&choice.paper, super::settings::PaperChoice::Builtin(name) if name == "canvas" && choice.settings.wet_paper(name))
        }).map_or(0., |choice| choice.settings.strength);
        // A pixel tip lays one color; a mixing brush has no such tip.
        let pixel = match wet {
            Some(_) => None,
            None => PixelLine::new(preset, &registry, None),
        };
        let target = match wet {
            Some(wet) => Target::Wet(Box::new(
                // A brush with paint of its own lays it once a stroke,
                // unless it builds up; a blend tool's dabs stack.
                WetCanvas::with_space(wet, jitter.main(), MixingSpace::of_preset(preset))
                    .loaded(load, colors.sub)
                    .bristles(seed, diameter, bristles)
                    .pooling(
                        behaviours.watercolor.filter(|_| {
                            !preset.erase && !matches!(preset.engine, EngineKind::Blend(_))
                        }),
                        behaviours.pooling,
                        behaviours.vivid,
                        behaviours.edge_follows_size,
                    )
                    .capped(
                        !preset.build_up
                            && wet.amount > 0.0
                            && !matches!(preset.engine, EngineKind::Blend(_)),
                    ),
            )),
            None if pixel.is_some() && PixelTip::lays_both(preset) => {
                Target::Color(ColorBuffer::new(combine, behaviours.tip_blend))
            }
            None if pixel.is_none() && (jitter.varies() || (colored && keep)) => {
                Target::Color(ColorBuffer::new(combine, behaviours.tip_blend))
            }
            None => Target::Coverage(StrokeBuffer::new(combine)),
        };
        // The stroke's own opacity, before the pen drives it.
        let opacity = registry
            .value(preset, sue_model::brush::param::OPACITY)
            .map_or(1.0, |o| {
                if o.is_finite() {
                    o.clamp(0.0, 1.0)
                } else {
                    1.0
                }
            });
        let lay = if preset.erase {
            Lay::Erase { opacity }
        } else if behaviours.behind {
            Lay::Behind {
                color: jitter.main(),
                opacity,
            }
        } else {
            Lay::Paint {
                color: jitter.main(),
                opacity,
                mode: preset.blend,
            }
        };
        let settings = PlanSettings {
            spacing: preset.spacing,
            build_up: preset.build_up,
            tips: pictures.len(),
            order: behaviours.tip_order,
            flip: behaviours.flip,
            gap_density: behaviours.gap_density,
            spray: behaviours.spray,
            continuous: behaviours.continuous,
            paint_density: behaviours.paint_density,
            // A wet stroke lays its dabs on the picture one by one, so
            // each carries the opacity itself.
            opacity: if wet.is_some() { 1.0 } else { opacity },
        };
        let mut planner = Planner::new(settings, seed, jitter, extra_keys);
        if !preset.erase
            && !pictures.is_empty()
            && !(colored && keep)
            && preset.engine != EngineKind::Ribbon
            && !matches!(preset.engine, EngineKind::Blend(_))
            && let Some(split) = preset.value(super::key::BRISTLES)
        {
            planner.separate(split, diameter);
        }
        let dual = behaviours.dual.clone().map(|settings| Dual {
            planner: Planner::new(
                PlanSettings {
                    spacing: Spacing::Ratio,
                    tips: resources.dual_pictures.len(),
                    order: TipOrder::Random,
                    ..PlanSettings::default()
                },
                seed ^ 0xD0A1,
                jitter,
                &[],
            ),
            settings,
            buffer: StrokeBuffer::new(Combine::Max),
        });
        let edge = edge_of(preset.antialias);
        let mut texture = match (&behaviours.texture, resources.paper) {
            (Some(choice), Some(paper)) => Some(StrokeTexture::for_medium(
                paper,
                choice,
                diameter,
                seed,
                behaviours.dry_medium,
            )),
            _ => None,
        };
        if let Some(texture) = &mut texture
            && preset
                .bindings(sue_model::brush::param::TEXTURE_STRENGTH)
                .any(|b| b.on)
        {
            texture.enable_driver(diameter);
        }
        // Respect individual stamps, spray, scatter and explicit gaps.
        // The shipped flat pens use the normal ratio.
        let flat_pen = preset.engine == EngineKind::Stroke
            && matches!(preset.tip, TipSource::Round)
            && preset.value(param::ASPECT).is_some_and(|v| v < 1.0)
            && !preset.build_up
            && pictures.is_empty()
            && texture.is_none()
            && behaviours.dual.is_none()
            && behaviours.spray.is_none()
            && behaviours.continuous.is_none()
            && preset.value(param::SCATTER).unwrap_or(0.0) == 0.0
            && !preset.bindings(param::SCATTER).any(|b| b.on)
            && !preset.bindings(param::SPACING).any(|b| b.on)
            && match preset.spacing {
                Spacing::Auto => true,
                Spacing::Fixed => false,
                Spacing::Ratio => registry.param(param::SPACING).is_some_and(|def| {
                    preset
                        .value(param::SPACING)
                        .is_none_or(|gap| gap <= def.default)
                }),
            };
        Self {
            behaviours,
            reveal_pooling: false,
            lay,
            target,
            planner,
            dual,
            waiting: Vec::new(),
            context: 0,
            scratch: Vec::new(),
            flat_pen,
            last_nib: None,
            ribbon: (preset.engine == EngineKind::Ribbon && !pictures.is_empty())
                .then(|| RibbonPath::new(diameter)),
            pixel,
            dots: [colors.main, colors.sub],
            pictures,
            dual_pictures: resources.dual_pictures,
            edge,
            texture,
            overflow: resources.overflow,
            pool: None,
            failed: None,
            runs: 1,
            cover: Vec::new(),
            by: 1.0,
            apart: false,
            place: [0; 2],
        }
    }

    /// Paints the stroke `by` times as large as it is drawn: the same
    /// dabs in the same places with the same chance, laid on a canvas
    /// `by` times as wide and as high, so its rims are as crisp there as
    /// a stroke drawn at that size. Everything it lays is in that
    /// canvas's pixels from then on. Before its first point, and not for
    /// a mixing stroke.
    ///
    /// With `close`, its dabs lie so close that each pixel keeps the
    /// strongest of many. The finer a picture is stamped then, the
    /// stronger that is, so its pictures show only a little more than
    /// they do as drawn and the stroke stays as dark as it is.
    ///
    /// Less than 1 is smaller, for a view from further away.
    pub(crate) fn enlarge(&mut self, by: f32, close: bool) {
        /// How much finer.
        const FINER: f32 = 2.0;
        self.by = if by.is_finite() && by > 0.0 { by } else { 1.0 };
        // Pixels are only so many times as large; between, the tip is the
        // round one it is without them.
        if let Some(mut pixel) = self.pixel.take()
            && self.by.fract() == 0.0
        {
            pixel.enlarge(self.by);
            self.pixel = Some(pixel);
        }
        self.apart = !close || self.behaviours.spray.is_some();
        if close {
            let pixels = self.by / FINER;
            self.pictures = self
                .pictures
                .iter()
                .map(|picture| picture.blunted(pixels))
                .collect();
        }
        if let Some(texture) = &mut self.texture {
            texture.enlarge(self.by);
        }
    }

    /// Puts a pixel tip's line where `copy`, a symmetry ruler's, has it,
    /// pixel for pixel: before its first point.
    pub(crate) fn turn_pixels(&mut self, copy: &[f32; 6]) {
        if let Some(pixel) = &mut self.pixel {
            pixel.turn(copy);
        }
    }

    /// Lays a pixel tip's dabs into the committed part, or as the tail.
    fn lay_pixels(&mut self, tail: bool, dabs: &[PixelDab]) {
        match &mut self.target {
            Target::Coverage(buffer) => {
                let mut painter = if tail {
                    buffer.tail()
                } else {
                    buffer.committed()
                };
                for dab in dabs {
                    painter.fill(dab);
                }
            }
            Target::Color(buffer) => {
                if tail {
                    buffer.clear_tail();
                }
                let [ink, between] = self.dots;
                for dab in dabs {
                    buffer.fill(tail, dab, ink);
                    buffer.fill(tail, &dab.between(), between);
                }
            }
            Target::Wet(_) => {}
        }
    }

    /// Goes on from a stroke that had `dabs` dabs and `left` to go to the
    /// next one, its chance with it: before its first point.
    pub(crate) fn start_at(&mut self, dabs: u64, left: f32) {
        self.planner.start_at(dabs, left);
        if let Some(dual) = &mut self.dual {
            dual.planner.start_at(dabs, -1.0);
        }
    }

    /// Was `turned` after it was drawn ([`Planner::turn`]): before its
    /// first point.
    pub(crate) fn turn(&mut self, turned: [[f32; 2]; 2]) {
        self.planner.turn(turned);
        if let Some(dual) = &mut self.dual {
            dual.planner.turn(turned);
        }
    }

    /// Has every dab roll what `preset` leaves to chance, which its points
    /// were made without.
    pub(crate) fn roll(&mut self, preset: &BrushPreset) {
        if let Some(chance) = Chance::of(preset) {
            self.planner.roll(chance);
        }
    }

    /// How many dabs there are so far, those before it too.
    pub(crate) const fn dabs(&self) -> u64 {
        self.planner.dabs()
    }

    /// How far it is to the next dab, in pixels as it was drawn.
    pub(crate) fn left(&self) -> f32 {
        self.planner.left()
    }

    /// Whether it goes on laying paint while the pen holds still.
    pub(crate) const fn sprays_on(&self) -> bool {
        self.behaviours.continuous.is_some()
    }

    /// Lays its paper as if its pixel `[0, 0]` were `at` of the sheet, in
    /// pixels as it was drawn: before its first point.
    pub(crate) fn lay_paper_at(&mut self, at: [f32; 2]) {
        self.place = at.map(|v| (v * self.by).round() as i32);
        if let Some(texture) = &mut self.texture {
            texture.lay_at(at);
        }
    }

    /// The opacity the whole stroke is laid with, which its points say
    /// theirs by.
    pub(crate) const fn opacity(&self) -> f32 {
        self.planner.settings().opacity
    }

    /// `dabs` as large as the stroke is painted.
    fn at_size(&self, dabs: &mut [Planned]) {
        /// The share of what a round dab `wide` pixels across covers that
        /// it should: a small one cannot be less than a pixel, and its rim
        /// is soft. Measured.
        fn fair(wide: f32, hardness: f32) -> f32 {
            let rim = 1.1 - 0.46 * unit(hardness);
            let wide = wide.max(1e-3);
            wide.min(1.0) / (1.0 + rim / (wide * wide).max(1.0))
        }
        if self.by == 1.0 {
            return;
        }
        for dab in dabs {
            let was = dab.disc.radius * 2.0;
            dab.larger(self.by);
            if self.apart && self.by < 1.0 {
                let wide = dab.disc.radius * 2.0;
                dab.disc.strength *= if dab.tip.is_none() {
                    fair(wide, dab.hardness) / fair(was, dab.hardness)
                } else {
                    wide.min(1.0)
                };
            }
        }
    }

    /// Lets the stroke lay its big dabs on `pool`'s threads, `bands` of
    /// them at most (1 to 8). The dabs still go down one after another
    /// and every pixel is worked out the same way, so the stroke lays
    /// the same bytes as on one thread.
    pub fn share(&mut self, pool: Arc<JobPool>, bands: usize) {
        if let Target::Wet(canvas) = &mut self.target {
            canvas.sharing(bands);
        }
        self.runs = bands.clamp(1, 8);
        self.pool = Some(pool);
    }

    /// What went wrong on the pool's threads, if anything did: the
    /// stroke cannot be trusted any more.
    #[must_use]
    pub fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Works out only what the finished stroke lays in the tiles `only`,
    /// for a stroke painted again to mend a part of its layer: there it
    /// is the same as without. A mixing stroke needs all of its way, and
    /// a watercolor edge that blurs the whole stroke all of the stroke:
    /// those are worked out whole.
    pub(crate) fn keep_to(&mut self, only: &TileSet) {
        let finish = self.finishing(false);
        let apron = finish.apron();
        // Larger, it is not to match other pixels to the last bit.
        if apron != 0 && !finish.masks_rim() && self.by == 1.0 {
            return;
        }
        let only = Some(Arc::new(only.grown(apron)));
        match &mut self.target {
            Target::Coverage(buffer) => buffer.keep_to(only.clone()),
            Target::Color(buffer) => buffer.keep_to(only.clone()),
            Target::Wet(_) => return,
        }
        if let Some(dual) = &mut self.dual {
            dual.buffer.keep_to(only);
        }
    }

    /// `true` when the stroke mixes with the picture (a wet canvas).
    #[must_use]
    pub fn is_wet(&self) -> bool {
        matches!(self.target, Target::Wet(_))
    }

    /// How the stroke meets the layer.
    #[must_use]
    pub const fn lay(&self) -> Lay {
        self.lay
    }

    /// The wet canvas, for a mixing stroke, as the dabs left it (before
    /// anti-overflow and lock transparent pixels; the live view reads
    /// [`Self::wet_pixel`]).
    #[must_use]
    pub fn wet(&self) -> Option<&WetCanvas> {
        match &self.target {
            Target::Wet(canvas) => Some(canvas),
            _ => None,
        }
    }

    /// The point the dual brush's plan reads for `p`.
    fn dual_point(dual: &DualBrush, p: &StrokePoint) -> StrokePoint {
        let size = if dual.linked {
            p.size * dual.size
        } else if p.size > 0.0 {
            dual.size
        } else {
            0.0
        };
        StrokePoint {
            size,
            spacing: dual.spacing,
            scatter: dual.scatter,
            hardness: dual.hardness,
            opacity: 1.0,
            density: 1.0,
            flow: 1.0,
            aspect: 1.0,
            angle: 0.0,
            extra: Vec::new(),
            ..p.clone()
        }
    }

    /// Plans and stamps `points` (final ones) into the committed part.
    fn lay_down(&mut self, points: &[StrokePoint], backdrop: Option<&dyn Backdrop>) {
        let mut out = std::mem::take(&mut self.scratch);
        out.clear();
        self.planner.push_all(points, &mut out);
        self.at_size(&mut out);
        self.stamp(false, &out, backdrop);
        self.scratch = out;
        self.dual_commit(points);
    }

    fn dual_commit(&mut self, points: &[StrokePoint]) {
        if let Some(dual) = &mut self.dual {
            let mut marks = Vec::new();
            for p in points {
                dual.planner
                    .push(&Self::dual_point(&dual.settings, p), &mut marks);
            }
            if self.by != 1.0 {
                for mark in &mut marks {
                    mark.larger(self.by);
                }
            }
            stamp_coverage(
                &mut dual.buffer.committed(),
                &marks,
                &Tips {
                    pictures: &self.dual_pictures,
                    edge: self.edge,
                },
                None,
            );
        }
    }

    /// Stamps planned dabs into the committed part or the tail.
    fn stamp(&mut self, tail: bool, dabs: &[Planned], backdrop: Option<&dyn Backdrop>) {
        // A wet stroke's paper, unless laid by dab, holds its paint
        // back where it meets the layer ([`Self::paper`]), as a whole
        // stroke's does.
        let texture = self
            .texture
            .as_ref()
            .filter(|t| t.per_dab())
            .map(StrokeTexture::texture);
        let texture = texture.as_ref();
        let tips = Tips {
            pictures: &self.pictures,
            edge: self.edge,
        };
        match &mut self.target {
            Target::Coverage(buffer) => {
                let mut painter = if tail {
                    buffer.tail()
                } else {
                    buffer.committed()
                };
                match self.pool.as_ref().filter(|pool| pool.threads() > 1) {
                    Some(pool) => {
                        let shared = SharedTips {
                            pictures: Arc::clone(&self.pictures),
                            edge: self.edge,
                            texture: self.texture.as_ref().filter(|t| t.per_dab()).cloned(),
                        };
                        if let Err(error) = stamp_coverage_shared(
                            &mut painter,
                            dabs,
                            &shared,
                            self.runs,
                            pool,
                            &mut self.cover,
                        ) {
                            self.failed = Some(error);
                        }
                    }
                    None => stamp_coverage(&mut painter, dabs, &tips, texture),
                }
                if self.flat_pen {
                    let mut previous = self.last_nib.as_ref();
                    for dab in dabs {
                        if let Some(last) = previous {
                            join_flat(&mut painter, last, dab, self.edge);
                        }
                        previous = Some(dab);
                    }
                    if !tail && let Some(last) = dabs.last() {
                        self.last_nib = Some(*last);
                    }
                }
            }
            Target::Color(buffer) => {
                if tail {
                    buffer.clear_tail();
                }
                buffer.stamp(tail, dabs, &tips, texture);
            }
            Target::Wet(canvas) => {
                // A wet stroke reads what it laid a moment before, so
                // only final points paint it.
                if let (false, Some(backdrop)) = (tail, backdrop) {
                    match &self.pool {
                        Some(pool) => {
                            let shared = SharedTips {
                                pictures: Arc::clone(&self.pictures),
                                edge: self.edge,
                                texture: self.texture.as_ref().filter(|t| t.per_dab()).cloned(),
                            };
                            if let Err(error) = canvas.stamp_shared(backdrop, dabs, &shared, pool) {
                                self.failed = Some(error);
                            }
                        }
                        None => canvas.stamp(backdrop, dabs, &tips, texture),
                    }
                }
            }
        }
    }

    /// The window of arc length corners are rounded over, at most.
    fn window(points: &[StrokePoint]) -> f32 {
        points
            .iter()
            .map(|p| p.size * WINDOW)
            .fold(1.0_f32, f32::max)
    }

    /// Lays the stroke's newly committed points (those the input
    /// pipeline committed since the last call, in order). A wet stroke
    /// reads the picture from `backdrop`, a snapshot of the layer.
    pub fn commit(&mut self, points: &[StrokePoint], backdrop: Option<&dyn Backdrop>) {
        if let Some(texture) = &mut self.texture {
            texture.record_driver(points, false);
        }
        if let Target::Wet(canvas) = &mut self.target {
            canvas.clear_preview();
        }
        if let Some(pixel) = &mut self.pixel {
            let mut dabs = Vec::new();
            pixel.fresh(points, &mut dabs);
            self.lay_pixels(false, &dabs);
            self.dual_commit(points);
            return;
        }
        if self.ribbon.is_some() {
            self.ribbon_pass(points, false, false, backdrop);
            self.dual_commit(points);
            return;
        }
        if self.behaviours.sharp_angles {
            self.lay_down(points, backdrop);
            return;
        }
        // Sharp angles off: a point is final once the line has gone a
        // window past it, so its corner can be rounded.
        self.waiting.extend_from_slice(points);
        let Some(last) = self.waiting.last().map(|p| p.arc) else {
            return;
        };
        let window = Self::window(&self.waiting);
        let ready = self.waiting[self.context..]
            .iter()
            .take_while(|p| p.arc + window <= last)
            .count();
        self.flush(self.context + ready, backdrop);
    }

    /// Rounds and lays `waiting` up to `end`, keeping a window of them
    /// as context for what comes next.
    fn flush(&mut self, end: usize, backdrop: Option<&dyn Backdrop>) {
        if end <= self.context {
            return;
        }
        let points: Vec<StrokePoint> = (self.context..end)
            .map(|i| StrokePoint {
                pos: rounded(&self.waiting, i),
                ..self.waiting[i].clone()
            })
            .collect();
        self.lay_down(&points, backdrop);
        // Keep what the next points' windows read.
        let window = Self::window(&self.waiting);
        let keep_from = self.waiting[..end]
            .iter()
            .position(|p| p.arc + 2.0 * window > self.waiting[end - 1].arc)
            .unwrap_or(end);
        self.waiting.drain(..keep_from);
        self.context = end - keep_from;
    }

    /// The provisional points, including any committed points whose
    /// corners are waiting for the rest of the line.
    fn tail_points<'a>(&self, tail: &'a [StrokePoint]) -> Cow<'a, [StrokePoint]> {
        if self.behaviours.sharp_angles {
            return Cow::Borrowed(tail);
        }
        let mut all = self.waiting.clone();
        all.extend_from_slice(tail);
        Cow::Owned(
            (self.context..all.len())
                .map(|i| StrokePoint {
                    pos: rounded(&all, i),
                    ..all[i].clone()
                })
                .collect(),
        )
    }

    /// The live tail. Wet paint needs the snapshot too, and its preview
    /// must never be picked up by the next dab of the stroke.
    pub(crate) fn preview(&mut self, tail: &[StrokePoint], backdrop: &dyn Backdrop) {
        if !self.is_wet() {
            self.tail(tail);
            return;
        }
        if let Some(texture) = &mut self.texture {
            texture.record_driver(tail, true);
        }
        if self.ribbon.is_some() {
            self.ribbon_pass(tail, true, true, Some(backdrop));
            return;
        }
        let mut dabs = Vec::new();
        self.planner
            .clone()
            .push_all(&self.tail_points(tail), &mut dabs);
        let tips = Tips {
            pictures: &self.pictures,
            edge: self.edge,
        };
        let texture = self
            .texture
            .as_ref()
            .filter(|t| t.per_dab())
            .map(StrokeTexture::texture);
        if let Target::Wet(canvas) = &mut self.target {
            canvas.preview(backdrop, &dabs, &tips, texture.as_ref());
        }
    }

    /// Draws the provisional tail of a dry stroke, replacing the one before.
    pub fn tail(&mut self, tail: &[StrokePoint]) {
        if self.is_wet() {
            return;
        }
        if let Some(texture) = &mut self.texture {
            texture.record_driver(tail, true);
        }
        if let Some(pixel) = &self.pixel {
            let dabs = pixel.tail(tail);
            self.lay_pixels(true, &dabs);
            self.dual_tail(tail);
            return;
        }
        if self.ribbon.is_some() {
            self.ribbon_pass(tail, true, true, None);
            self.dual_tail(tail);
            return;
        }
        let mut planner = self.planner.clone();
        let points = self.tail_points(tail);
        let mut out = Vec::new();
        planner.push_all(&points, &mut out);
        self.at_size(&mut out);
        self.stamp(true, &out, None);
        self.dual_tail(&points);
    }

    fn dual_tail(&mut self, points: &[StrokePoint]) {
        if let Some(dual) = &mut self.dual {
            let mut planner = dual.planner.clone();
            let mut marks = Vec::new();
            for p in points.iter() {
                planner.push(&Self::dual_point(&dual.settings, p), &mut marks);
            }
            if self.by != 1.0 {
                for mark in &mut marks {
                    mark.larger(self.by);
                }
            }
            stamp_coverage(
                &mut dual.buffer.tail(),
                &marks,
                &Tips {
                    pictures: &self.dual_pictures,
                    edge: self.edge,
                },
                None,
            );
        }
    }

    /// Only a continuous spray waiting for its first committed point
    /// needs a provisional point on every packet. Other brushes need
    /// the tail just once per displayed frame and never on replay.
    pub(crate) fn hold_from(
        &mut self,
        now: f64,
        pipeline: &Pipeline,
        backdrop: Option<&dyn Backdrop>,
    ) {
        if self.behaviours.continuous.is_none() {
            return;
        }
        let pending = (!self.planner.started()).then(|| pipeline.tail());
        self.hold(
            now,
            pending.as_ref().and_then(|points| points.last()),
            backdrop,
        );
    }

    /// Continuous spraying: the pen held still up to device time `now`,
    /// `pending` the newest point the input pipeline has not committed
    /// yet. A pen that has held still since it landed has no committed
    /// point to spray at (the pipeline commits as the pen moves on): its
    /// pending point is laid down first, so the spray starts where it
    /// stands.
    pub fn hold(
        &mut self,
        now: f64,
        pending: Option<&StrokePoint>,
        backdrop: Option<&dyn Backdrop>,
    ) {
        if self.behaviours.continuous.is_some()
            && !self.planner.started()
            && let Some(point) = pending
        {
            self.lay_down(std::slice::from_ref(point), backdrop);
        }
        let mut out = Vec::new();
        self.planner.hold(now, &mut out);
        if !out.is_empty() {
            self.at_size(&mut out);
            self.stamp(false, &out, backdrop);
        }
    }

    /// The pen has lifted and every point is committed: lays what still
    /// waits and drops the tail. After the lift every point is
    /// committed, so a tail drawn before it is out of date: kept, it
    /// would leave the provisional end (and, building up, paint twice)
    /// where the final one lies.
    pub fn finish(&mut self, backdrop: Option<&dyn Backdrop>) {
        if let Some(texture) = &mut self.texture {
            texture.record_driver(&[], true);
        }
        if self.ribbon.is_some() {
            self.ribbon_pass(&[], true, false, backdrop);
        }
        if let Some(pixel) = &mut self.pixel {
            let mut dabs = Vec::new();
            pixel.close(&mut dabs);
            self.lay_pixels(false, &dabs);
        }
        let end = self.waiting.len();
        self.flush(end, backdrop);
        self.waiting.clear();
        self.context = 0;
        self.reveal_pooling = !self.is_wet()
            && self.finishing(false).masks_rim()
            && self
                .behaviours
                .watercolor
                .is_some_and(|edge| edge.after_stroke);
        match &mut self.target {
            Target::Coverage(buffer) => buffer.clear_tail(),
            Target::Color(buffer) => buffer.clear_tail(),
            Target::Wet(canvas) => canvas.finish(),
        }
        if let Some(dual) = &mut self.dual {
            dual.buffer.clear_tail();
        }
    }

    /// The shaping of the whole stroke; `live` while the pen is down.
    fn finishing(&self, live: bool) -> Finish<'_> {
        Finish {
            dual: self.dual.as_ref().map(|d| (&d.buffer, d.settings.mode)),
            texture: self
                .texture
                .as_ref()
                .filter(|t| !t.per_dab())
                .map(StrokeTexture::texture),
            overflow: self.overflow.as_deref(),
            watercolor: self
                .behaviours
                .watercolor
                .filter(|edge| !(live && edge.after_stroke)),
            edge_follows_size: self.behaviours.edge_follows_size,
            vivid: self
                .behaviours
                .vivid
                .filter(|_| !matches!(self.lay, Lay::Erase { .. })),
            pooling: if matches!(self.lay, Lay::Erase { .. }) {
                0.0
            } else {
                self.behaviours.pooling
            },
            tone: self.behaviours.tone.map(|tone| Tone {
                cell: tone.cell * self.by,
                ..tone
            }),
            by: self.by,
            place: self.place,
        }
    }

    /// The paper laid once on the whole stroke (not by dab), if any.
    fn paper(&self) -> Option<Texture<'_>> {
        self.texture
            .as_ref()
            .filter(|t| !t.per_dab())
            .map(StrokeTexture::texture)
    }

    /// For a mixing stroke, layer pixel `(x, y)` as the live view shows
    /// it: what the merge will lay there, anti-overflow and lock
    /// transparent pixels (`keep_alpha`) included. `None` for a stroke
    /// that is not wet, which shows [`Self::field`] instead.
    #[must_use]
    pub fn wet_pixel(
        &self,
        backdrop: &dyn Backdrop,
        x: i32,
        y: i32,
        keep_alpha: bool,
    ) -> Option<[f32; 4]> {
        match &self.target {
            Target::Wet(canvas) => {
                let paper = self.paper();
                Some(canvas.laid(
                    backdrop,
                    x,
                    y,
                    self.overflow.as_deref(),
                    paper.as_ref(),
                    keep_alpha,
                ))
            }
            _ => None,
        }
    }

    /// For a mixing stroke, [`Self::wet_pixel`] for every pixel of tile
    /// `key` the stroke changed: `each` is given the pixel's place in
    /// the tile (row times the tile's side plus column) and its color.
    /// Answers `false`, having called nothing, for a stroke that is not
    /// wet or a tile it never met.
    pub fn wet_tile(
        &self,
        backdrop: &dyn Backdrop,
        key: TileKey,
        keep_alpha: bool,
        each: impl FnMut(usize, [f32; 4]),
    ) -> bool {
        match &self.target {
            Target::Wet(canvas) => {
                let paper = self.paper();
                canvas.laid_tile(
                    backdrop,
                    key,
                    self.overflow.as_deref(),
                    paper.as_ref(),
                    keep_alpha,
                    each,
                )
            }
            _ => false,
        }
    }

    /// The tiles whose laid pixels may have changed since the last call,
    /// in order: those the stroke's dabs (and its dual brush's) touched,
    /// and around them as far as the shaping of the whole stroke reads
    /// (a watercolor edge).
    pub fn take_dirty(&mut self) -> Vec<TileKey> {
        let apron = self.finishing(false).apron();
        // A whole tile, for what says only which tile changed.
        let whole = |key: TileKey| {
            let [x, y] = key.origin();
            let rect = PixelRect {
                x0: x,
                y0: y,
                x1: x + TILE,
                y1: y + TILE,
            };
            (key, rect)
        };
        let mut changed: Vec<(TileKey, PixelRect)> = match &mut self.target {
            // Coverage knows which pixels of a tile changed: the shaping
            // reads an apron around each, no further.
            Target::Coverage(buffer) if apron > 0 => buffer.take_dirty_rects(),
            Target::Coverage(buffer) => buffer.take_dirty().into_iter().map(whole).collect(),
            Target::Color(buffer) => buffer.take_dirty().into_iter().map(whole).collect(),
            Target::Wet(canvas) => canvas.take_dirty().into_iter().map(whole).collect(),
        };
        if let Some(dual) = &mut self.dual {
            changed.extend(dual.buffer.take_dirty().into_iter().map(whole));
        }
        let mut keys: Vec<TileKey> = Vec::with_capacity(changed.len());
        if std::mem::take(&mut self.reveal_pooling) {
            self.extend_edit_keys(&mut keys);
        }
        for (key, rect) in changed {
            if apron == 0 {
                keys.push(key);
                continue;
            }
            let (k0, k1) = (
                TileKey::of_pixel(rect.x0 - apron, rect.y0 - apron),
                TileKey::of_pixel(rect.x1 - 1 + apron, rect.y1 - 1 + apron),
            );
            for y in k0.y..=k1.y {
                for x in k0.x..=k1.x {
                    keys.push(TileKey { x, y });
                }
            }
        }
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// `true` where a mixing stroke changed layer pixel `(x, y)`; for a
    /// stroke that is not wet, `false`.
    #[must_use]
    pub fn wet_touched(&self, x: i32, y: i32) -> bool {
        match &self.target {
            Target::Wet(canvas) => canvas.touched(x, y),
            _ => false,
        }
    }

    /// The original dry watercolor blur needs the whole field. Pooling
    /// stays inside coverage and reads its apron from the stroke.
    pub(crate) fn extend_edit_keys(&self, keys: &mut Vec<TileKey>) -> bool {
        let finish = self.finishing(false);
        match &self.target {
            Target::Wet(canvas) => keys.extend(canvas.keys()),
            _ if !finish.masks_rim() && finish.apron() != 0 => {
                return false;
            }
            Target::Coverage(buffer) => keys.extend(buffer.keys()),
            Target::Color(buffer) => keys.extend(buffer.keys()),
        }
        true
    }

    /// Whether what it lays in a pixel depends on the paint around it (a
    /// watercolor edge).
    pub(crate) fn reads_around(&self) -> bool {
        self.finishing(false).apron() != 0
    }

    /// How far around it its edge reads, and how far that spreads the
    /// paint, in pixels.
    pub(crate) fn edge_reach(&self) -> [i32; 2] {
        let finish = self.finishing(false);
        let blur = finish.watercolor.map_or(0.0, |edge| edge.blur);
        let blur = if finish.masks_rim() || !blur.is_finite() {
            0.0
        } else {
            blur.clamp(0.0, 50.0) * self.by
        };
        [finish.apron(), blur.round() as i32]
    }

    /// The coverage of its dabs alone in the pixels of `rect` grown by
    /// `by`, row by row.
    pub(crate) fn coverage(&self, rect: PixelRect, by: i32) -> Vec<f32> {
        let rect = PixelRect {
            x0: rect.x0 - by,
            y0: rect.y0 - by,
            x1: rect.x1 + by,
            y1: rect.y1 + by,
        };
        match &self.target {
            Target::Coverage(buffer) => Field::from_coverage(buffer, rect).alpha,
            Target::Color(buffer) => Field::from_color(buffer, rect).alpha,
            Target::Wet(_) => Field::empty(rect).alpha,
        }
    }

    /// Every tile the finished stroke may lay a pixel in, those its
    /// edge is blurred into with them.
    pub(crate) fn extend_all_keys(&self, keys: &mut Vec<TileKey>) {
        let finish = self.finishing(false);
        let own: Vec<TileKey> = match &self.target {
            Target::Wet(canvas) => return keys.extend(canvas.keys()),
            Target::Coverage(buffer) => buffer.keys().collect(),
            Target::Color(buffer) => buffer.keys().collect(),
        };
        if finish.masks_rim() || finish.apron() == 0 {
            keys.extend(own);
        } else {
            keys.extend(TileSet::new(own).grown(finish.apron()).keys());
        }
    }

    /// The pixels the stroke spans so far, or `None` when it is empty (a
    /// mixing stroke: the tiles it changed).
    #[must_use]
    pub fn bounds(&self) -> Option<PixelRect> {
        let apron = self.finishing(false).apron();
        let rect = match &self.target {
            Target::Coverage(buffer) => buffer.bounds(),
            Target::Color(buffer) => buffer.bounds(),
            Target::Wet(canvas) => canvas.bounds(),
        }?;
        Some(PixelRect {
            x0: rect.x0 - apron,
            y0: rect.y0 - apron,
            x1: rect.x1 + apron,
            y1: rect.y1 + apron,
        })
    }

    /// The stroke over `rect` as it will be laid; `live` while the pen
    /// is down (an edge made "after the stroke" is left out). `None` for
    /// a wet stroke, which shows its canvas instead.
    #[must_use]
    pub fn field(&self, rect: PixelRect, live: bool) -> Option<Field> {
        let finish = self.finishing(live);
        match &self.target {
            Target::Coverage(buffer) => Some(finish.coverage(buffer, rect)),
            Target::Color(buffer) => Some(finish.color(buffer, rect)),
            Target::Wet(_) => None,
        }
    }

    /// Lays the finished stroke on `raster` (whose pixel `(0, 0)` is
    /// layer pixel `origin`); with `keep_alpha` the layer's transparent
    /// pixels stay so. Returns the rectangles it may have changed.
    ///
    /// # Errors
    /// [`MergeError::Format`] for a raster with no color.
    pub fn merge(
        &self,
        raster: &mut RasterTile2D,
        origin: [i32; 2],
        keep_alpha: bool,
    ) -> Result<Vec<PixelRect>, MergeError> {
        if let Target::Wet(canvas) = &self.target {
            let paper = self.paper();
            return canvas.merge(
                raster,
                origin,
                self.overflow.as_deref(),
                paper.as_ref(),
                keep_alpha,
            );
        }
        let Some(rect) = self.bounds() else {
            return Ok(Vec::new());
        };
        let field = self
            .field(rect, false)
            .unwrap_or_else(|| Field::empty(rect));
        Ok(lay_field(&field, raster, origin, self.lay, keep_alpha)?
            .into_iter()
            .collect())
    }

    /// The finished stroke as an eraser on every layer of `targets` (the
    /// "Multiple layers" eraser), all or none.
    ///
    /// # Errors
    /// [`MergeError::Format`] when a layer holds no color.
    pub fn erase_layers(
        &self,
        targets: &mut [EraseTarget<'_>],
    ) -> Result<Vec<Option<PixelRect>>, MergeError> {
        let Some(rect) = self.bounds() else {
            return Ok(targets.iter().map(|_| None).collect());
        };
        let field = self
            .field(rect, false)
            .unwrap_or_else(|| Field::empty(rect));
        let opacity = match self.lay {
            Lay::Erase { opacity } | Lay::Paint { opacity, .. } | Lay::Behind { opacity, .. } => {
                opacity
            }
        };
        super::lay::erase_layers(&field, targets, opacity)
    }
}
