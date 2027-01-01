//! Wet paint: brushes that mix with the paint already on the picture,
//! and the blend tools, which only move it.
//!
//! A mixing stroke cannot be collected as coverage and laid once: each
//! dab picks up what is under it, including what the stroke itself laid
//! a moment before. So it paints on a [`WetCanvas`], a copy of the
//! layer's tiles made as the stroke first touches them (from a snapshot
//! of the layer, D21), and replaces those tiles on lift.
//!
//! Each dab:
//!
//! 1. picks up the mean color under it, weighted by its coverage: a
//!    brush with paint of its own only where its stroke has laid none
//!    yet (the paint its leading edge meets, not its own of a dab ago);
//! 2. carries it in its reservoir, which takes up the new color by the
//!    brush's pickup (`mix.amount`), less the more color stretch
//!    (`mix.pull`) it has, while its own paint flows back in by the
//!    amount of paint (`mix.load`) for each width it travels, slower the
//!    longer the stretch: so white dragged out of black carries the
//!    black on and lightens as it goes, as on a real canvas;
//! 3. lays what it carries, with some fresh paint from the tip (all of
//!    it at full amount of paint, the eighth power of the amount
//!    below): at 0 it only moves what is there;
//! 4. softens what is under it by the blur (`mix.blur`), toward a local
//!    mean around each pixel;
//! 5. lays the result by its coverage and the density of paint.
//!
//! The arithmetic is in premultiplied color, so a dab over clear pixels
//! drags their clearness along as a finger does.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sue_core::{JobPool, PixelFormat, RasterTile2D, join16};
use sue_model::brush::Mixing;

use super::math::{pow_unit, unit};
use super::overflow::Region;
use super::plan::Planned;
use super::settings::{VividEdge, WatercolorEdge};
pub use super::stamp::SharedTips;
use super::stamp::{self, Pigment, Stamp, Tips, WORTH_SHARING, cover_shared};
use crate::buffer::{AREA, MergeError, TILE, TileKey};
use crate::raster::{PixelRect, Shape};
use crate::texture::{StrokeTexture, Texture};

mod artist;
mod bristles;
mod load;
mod ribbon;
pub use artist::MixingSpace;
pub use load::SplitLoad;
use load::{Pickup, Reservoir, Seam, Secondary};

#[derive(Debug)]
enum DabPigment {
    Image(Pigment),
    Strip(Vec<[f32; 3]>),
    Split(Seam),
}

/// Where a wet stroke reads the picture under it: straight RGBA, 0 to
/// 1, of a layer pixel. Outside the picture it is clear.
pub trait Backdrop {
    /// The pixel at layer pixel `(x, y)`.
    fn pixel(&self, x: i32, y: i32) -> [f32; 4];
}

/// A raster as a backdrop: its pixel `(0, 0)` is layer pixel `origin`.
#[derive(Clone, Copy, Debug)]
pub struct RasterBackdrop<'a> {
    /// The raster.
    pub raster: &'a RasterTile2D,
    /// The layer pixel of its `(0, 0)`.
    pub origin: [i32; 2],
}

impl Backdrop for RasterBackdrop<'_> {
    fn pixel(&self, x: i32, y: i32) -> [f32; 4] {
        let (rx, ry) = (x - self.origin[0], y - self.origin[1]);
        let (w, h) = (self.raster.width() as i32, self.raster.height() as i32);
        if rx < 0 || ry < 0 || rx >= w || ry >= h {
            return [0.0; 4];
        }
        let i = ((ry * w + rx) * 4) as usize;
        match self.raster.format() {
            PixelFormat::Rgba8 => {
                self.raster
                    .bytes()
                    .map_or([0.0; 4], |b| match self.raster.fine() {
                        None => [b[i], b[i + 1], b[i + 2], b[i + 3]].map(|v| f32::from(v) / 255.0),
                        Some(fine) => std::array::from_fn(|c| {
                            f32::from(join16(b[i + c], fine[i + c])) / 65_535.0
                        }),
                    })
            }
            PixelFormat::RgbaF32 => self
                .raster
                .f32_samples()
                .map_or([0.0; 4], |s| [s[i], s[i + 1], s[i + 2], s[i + 3]]),
            _ => [0.0; 4],
        }
    }
}

/// How a wet brush mixes, all 0 to 1. Built from the brush model's
/// [`Mixing`] and the density of paint, and driven per dab by the
/// multipliers a pen may drive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wet {
    /// How much of the color under it the reservoir takes up a dab.
    pub pickup: f32,
    /// Clip Studio's amount of paint: how fast the brush's own color
    /// flows back into what it carries, and how much fresh paint it lays
    /// with it.
    pub amount: f32,
    /// Clip Studio's color stretch: how long it keeps what it picked up.
    pub stretch: f32,
    /// How much it softens what is under it.
    pub blur: f32,
    /// Clip Studio's density of paint: how fully what it lays covers.
    pub density: f32,
    /// How much it pushes the picture along with it (a finger in wet
    /// paint: edges and detail move), against laying the mean color it
    /// carries, 0 to 1. The color stretch says how nearly the pushed
    /// paint keeps up with the brush, so how far it is dragged.
    pub smear: f32,
}

impl Wet {
    /// The wet settings of `mixing` with `density` of paint.
    #[must_use]
    pub fn new(mixing: Mixing, density: f32) -> Self {
        Self {
            pickup: unit(mixing.amount),
            amount: unit(mixing.load),
            stretch: unit(mixing.pull),
            blur: unit(mixing.blur),
            density: unit(density),
            smear: 0.0,
        }
    }
}

/// A dab of a brush with paint meets new paint only at its leading
/// edge (a few tenths of it): its take up is counted that many times
/// over, so what it meets fills its hairs as a whole dab would.
const PICKUP_BOOST: f32 = 1.5;

/// How strongly a brush with paint mixes with the wet paint right under
/// it, at full pickup and no fresh paint of its own.
const LOCAL_MIX: f32 = 0.5;

/// How much of a brush's own paint flows back into what it carries for
/// each of its widths it travels, at full amount of paint and no color
/// stretch.
const REFILL: f32 = 0.7;

/// The blend tools and painterly blenders Sue offers, by stored name,
/// as wet settings with no paint of their own. A name is never taken
/// back. Clip Studio's tools of the same names were watched for what
/// they do; the numbers are Sue's own.
pub const BLENDERS: &[(&str, Wet)] = &[
    // Smooths colors into each other where it passes.
    (
        "blend",
        Wet {
            pickup: 0.6,
            amount: 0.0,
            stretch: 0.35,
            blur: 0.45,
            density: 0.9,
            smear: 0.0,
        },
    ),
    // Blurs and moves nothing.
    (
        "blur",
        Wet {
            pickup: 1.0,
            amount: 0.0,
            stretch: 0.0,
            blur: 1.0,
            density: 1.0,
            smear: 0.0,
        },
    ),
    // Drags the picture it lands on along the stroke, as a finger does:
    // edges and detail move with it and fade over a few brush widths.
    (
        "finger-tip",
        Wet {
            pickup: 0.35,
            amount: 0.0,
            stretch: 0.75,
            blur: 0.0,
            density: 1.0,
            smear: 1.0,
        },
    ),
    // Wet paint that bleeds: picks up a lot, softens, lays thinly.
    (
        "wet-bleed",
        Wet {
            pickup: 0.8,
            amount: 0.0,
            stretch: 0.55,
            blur: 0.7,
            density: 0.55,
            smear: 0.0,
        },
    ),
    // A gentle wash over watercolor: softens and lays very thinly.
    (
        "soothing-watercolor",
        Wet {
            pickup: 0.9,
            amount: 0.0,
            stretch: 0.2,
            blur: 0.85,
            density: 0.3,
            smear: 0.0,
        },
    ),
    // Moves paint in strokes that keep their marks.
    (
        "painterly",
        Wet {
            pickup: 0.5,
            amount: 0.0,
            stretch: 0.8,
            blur: 0.0,
            density: 0.8,
            smear: 0.35,
        },
    ),
    // Like blend, broken up by the paper (give it a texture laid by dab).
    (
        "textured",
        Wet {
            pickup: 0.6,
            amount: 0.0,
            stretch: 0.5,
            blur: 0.25,
            density: 0.7,
            smear: 0.0,
        },
    ),
];

/// The blender stored as `name`.
#[must_use]
pub fn blender(name: &str) -> Option<Wet> {
    BLENDERS.iter().find(|(n, _)| *n == name).map(|b| b.1)
}

/// A tile of the canvas: premultiplied RGBA floats, and which pixels the
/// stroke changed. A stroke over a large canvas loads tens of thousands
/// of them, so a tile keeps nothing the rest of it says already.
#[derive(Clone, Debug)]
struct WetTile {
    /// The picture; empty on a capped canvas that does not smear, whose
    /// picture is always [`laid_on`] of the other three.
    pixels: Box<[f32]>,
    touched: Box<[bool]>,
    /// Coverage for edge pooling on a build-up stroke. On a capped
    /// brush, the strongest share a dab has laid on each pixel (see
    /// [`WetCanvas::capped`]).
    held: Box<[f32]>,
    /// For a capped canvas, each pixel as the stroke found it (empty
    /// where it found nothing at all) and the paint the stroke's dabs
    /// have left on it (premultiplied); empty otherwise.
    base: Box<[f32]>,
    paint: Box<[f32]>,
}

/// `paint` over `base`, as strongly as `held`.
fn laid_on(base: [f32; 4], paint: [f32; 4], held: f32) -> [f32; 4] {
    std::array::from_fn(|k| base[k] + (paint[k] - base[k]) * held)
}

impl WetTile {
    /// Pixel `i` of the tile, premultiplied.
    fn pixel(&self, i: usize) -> [f32; 4] {
        let mut pixel = [[0.0; 4]];
        self.row(i, &mut pixel);
        pixel[0]
    }

    /// The pixels from `from` on, premultiplied, as many as `out` takes.
    fn row(&self, from: usize, out: &mut [[f32; 4]]) {
        let span = from..from + out.len();
        if !self.pixels.is_empty() {
            out.copy_from_slice(&self.pixels.as_chunks::<4>().0[span]);
            return;
        }
        let paint = &self.paint.as_chunks::<4>().0[span.clone()];
        let laid = out.iter_mut().zip(paint).zip(&self.held[span.clone()]);
        if self.base.is_empty() {
            for ((out, paint), held) in laid {
                *out = laid_on([0.0; 4], *paint, *held);
            }
        } else {
            let base = &self.base.as_chunks::<4>().0[span];
            for (((out, paint), held), base) in laid.zip(base) {
                *out = laid_on(*base, *paint, *held);
            }
        }
    }

    /// What the stroke found at pixel `i` of a capped canvas.
    fn found(&self, i: usize) -> [f32; 4] {
        let base = self.base.as_chunks::<4>().0;
        base.get(i).copied().unwrap_or_default()
    }
}

/// The tile rows `y` with `y mod n == k`, for band `k` of `n`: the tiles
/// one thread writes while a dab is laid on several (see
/// [`WetCanvas::sharing`]). A tile is found by its key in `index` and
/// kept in `tiles`, so a dab looks each tile up once, not each pixel.
#[derive(Clone, Debug, Default)]
struct Band {
    index: BTreeMap<TileKey, u32>,
    tiles: Vec<WetTile>,
}

impl Band {
    fn get(&self, key: TileKey) -> Option<&WetTile> {
        self.index.get(&key).map(|&at| &self.tiles[at as usize])
    }
}

/// The most threads one dab is laid on.
const MOST_BANDS: usize = 8;

/// Marks a tile of a dab's [`Grid`] nobody has asked for yet.
const UNKNOWN: u32 = u32::MAX;

/// The tiles under one dab, each found once: where tile `key` is kept
/// in its band, for the tiles of a rectangle.
#[derive(Debug)]
struct Grid {
    x0: i32,
    y0: i32,
    width: i32,
    height: i32,
    slots: Vec<u32>,
}

impl Grid {
    /// A grid over the tiles of `rect`; with none for a rectangle so
    /// large that its tiles are better looked up one by one.
    fn over(rect: PixelRect, mut slots: Vec<u32>) -> Self {
        let (k0, k1) = (
            TileKey::of_pixel(rect.x0, rect.y0),
            TileKey::of_pixel(rect.x1 - 1, rect.y1 - 1),
        );
        let (width, height) = (
            i64::from(k1.x) - i64::from(k0.x) + 1,
            i64::from(k1.y) - i64::from(k0.y) + 1,
        );
        slots.clear();
        if width <= 0 || height <= 0 || width * height > 1 << 16 {
            return Self {
                x0: 0,
                y0: 0,
                width: 0,
                height: 0,
                slots,
            };
        }
        slots.resize((width * height) as usize, UNKNOWN);
        Self {
            x0: k0.x,
            y0: k0.y,
            width: width as i32,
            height: height as i32,
            slots,
        }
    }

    /// Where the grid keeps tile `key`, if it covers it.
    fn cell(&self, key: TileKey) -> Option<usize> {
        let (x, y) = (key.x.wrapping_sub(self.x0), key.y.wrapping_sub(self.y0));
        (x >= 0 && x < self.width && y >= 0 && y < self.height)
            .then(|| (y * self.width + x) as usize)
    }
}

/// One dab, worked out as far as every pixel shares it: what the write
/// of each pixel reads. Shared by the threads that write the dab.
#[derive(Debug)]
struct DabWork {
    /// The dab's own rectangle, and its width.
    rect: PixelRect,
    w: usize,
    /// The blur's reach around it, and the width of `under`.
    reach: usize,
    ow: usize,
    /// The picture under the dab and the reach around it, before the dab.
    under: Vec<[f32; 4]>,
    /// `under` blurred, for a brush that blurs.
    blurred: Vec<[f32; 4]>,
    blurs: bool,
    /// What a smearing brush carries to each pixel of the dab.
    carried: Vec<[f32; 4]>,
    smears: bool,
    /// The dab's coverage of each of its pixels.
    cover: Vec<f32>,
    paint: [f32; 4],
    /// Replace the brush's own share of `paint` with the tip's color,
    /// leaving the color picked up from the canvas in the mixture.
    pigment: Option<(DabPigment, [f32; 3], f32)>,
    space: MixingSpace,
    split: Option<(Seam, [f32; 4])>,
    local: f32,
    wet: Wet,
    share: f32,
    capped: bool,
    pooling: bool,
}

impl Default for DabWork {
    fn default() -> Self {
        Self {
            rect: PixelRect {
                x0: 0,
                y0: 0,
                x1: 0,
                y1: 0,
            },
            w: 0,
            reach: 0,
            ow: 0,
            under: Vec::new(),
            blurred: Vec::new(),
            blurs: false,
            carried: Vec::new(),
            smears: false,
            cover: Vec::new(),
            paint: [0.0; 4],
            pigment: None,
            space: MixingSpace::Classic,
            split: None,
            local: 0.0,
            wet: Wet {
                pickup: 0.0,
                amount: 0.0,
                stretch: 0.0,
                blur: 0.0,
                density: 0.0,
                smear: 0.0,
            },
            share: 0.0,
            capped: false,
            pooling: false,
        }
    }
}

impl DabWork {
    /// Writes the dab into the tiles of `band` (band `k` of `n`), and
    /// adds the tiles it changed to `dirty`.
    fn write(&self, band: &mut Band, k: i32, n: i32, dirty: &mut Vec<TileKey>) {
        let rect = self.rect;
        let (k0, k1) = (
            TileKey::of_pixel(rect.x0, rect.y0),
            TileKey::of_pixel(rect.x1 - 1, rect.y1 - 1),
        );
        let wet = self.wet;
        let pigment = self
            .pigment
            .as_ref()
            .and_then(|(source, color, share)| match source {
                DabPigment::Image(tip) => Some((Some(tip.stamp()), None, *color, *share)),
                DabPigment::Strip(colors) => Some((None, Some(colors.as_slice()), *color, *share)),
                DabPigment::Split(_) => None,
            });
        for ty in k0.y..=k1.y {
            if ty.rem_euclid(n) != k {
                continue;
            }
            for tx in k0.x..=k1.x {
                let key = TileKey { x: tx, y: ty };
                let Some(&at) = band.index.get(&key) else {
                    continue;
                };
                let tile = &mut band.tiles[at as usize];
                let [ox, oy] = key.origin();
                let mut any = false;
                for py in rect.y0.max(oy)..rect.y1.min(oy + TILE) {
                    let y = (py - rect.y0) as usize;
                    for px in rect.x0.max(ox)..rect.x1.min(ox + TILE) {
                        let x = (px - rect.x0) as usize;
                        let c = self.cover[y * self.w + x];
                        if c <= 0.0 {
                            continue;
                        }
                        let ui = (y + self.reach) * self.ow + x + self.reach;
                        let u = self.under[ui];
                        let mut paint = self.paint;
                        if let Some((seam, second)) = self.split {
                            let t = seam.share(px, py);
                            paint = std::array::from_fn(|k| paint[k] + (second[k] - paint[k]) * t);
                        } else if let Some((stamp, strip, base, share)) = pigment
                            && let Some(color) =
                                strip.map(|colors| colors[y * self.w + x]).or_else(|| {
                                    stamp?.sample_color([px as f32 + 0.5, py as f32 + 0.5]).1
                                })
                        {
                            let color = self.space.to_paint(color);
                            for index in 0..3 {
                                paint[index] =
                                    unit(paint[index] + (color[index] - base[index]) * share);
                            }
                        }
                        let mut target: [f32; 4] = if self.blurs {
                            let b = self.blurred[ui];
                            std::array::from_fn(|k| paint[k] + (b[k] - paint[k]) * wet.blur)
                        } else {
                            paint
                        };
                        // Where it lands on wet paint, the paint it lays
                        // mixes with that paint on the spot (its color,
                        // never its clearness), as a loaded brush does the
                        // moment it touches: white laid into black goes
                        // down gray at once.
                        if self.local > 0.0 && u[3] > 0.0 && target[3] > 0.0 {
                            let w = self.local * u[3].min(1.0);
                            for k in 0..3 {
                                let there = u[k] / u[3] * target[3];
                                target[k] += (there - target[k]) * w;
                            }
                        }
                        let i = ((py - oy) * TILE + (px - ox)) as usize;
                        let t = c * wet.density * self.share;
                        let mut out: [f32; 4] = if self.capped {
                            // The pixel is the paint over what the stroke
                            // found there, as strongly as its strongest
                            // dab laid it. This dab's paint takes over the
                            // paint there as strongly as it lays beside
                            // that strongest one: a dab as strong replaces
                            // it, the rim of a later dab only tints it. So
                            // paint does not stack, and the first dabs'
                            // paint (unmixed yet) does not stay as a spot
                            // where they were strongest.
                            let held = tile.held[i];
                            let now = held.max(t);
                            if now <= 0.0 {
                                continue;
                            }
                            let w = t / now;
                            let paint = &mut tile.paint.as_chunks_mut::<4>().0[i];
                            *paint = laid_on(*paint, target, w);
                            let paint = *paint;
                            tile.held[i] = now;
                            if tile.pixels.is_empty() {
                                tile.touched[i] = true;
                                any = true;
                                continue;
                            }
                            laid_on(tile.found(i), paint, now)
                        } else {
                            if self.pooling {
                                let held = tile.held[i];
                                tile.held[i] = held + (1.0 - held) * t;
                            }
                            std::array::from_fn(|k| u[k] + (target[k] - u[k]) * t)
                        };
                        if self.smears {
                            let d = self.carried[y * self.w + x];
                            out = std::array::from_fn(|k| out[k] + (d[k] - out[k]) * wet.smear);
                        }
                        tile.pixels[i * 4..i * 4 + 4].copy_from_slice(&out);
                        tile.touched[i] = true;
                        any = true;
                    }
                }
                if any {
                    dirty.push(key);
                }
            }
        }
    }
}

/// The coverage of rows `rows` of `rect` by `shape`, row by row.
fn cover_rows(shape: &impl Shape, rect: PixelRect, rows: std::ops::Range<i32>, out: &mut [f32]) {
    stamp::cover_rows(shape, rect, rows, out);
    for c in out {
        *c = unit(*c);
    }
}

#[derive(Clone, Copy, Debug)]
struct Pooling {
    edge: WatercolorEdge,
    strength: f32,
    vivid: Option<VividEdge>,
    follow: bool,
}

/// The picture under a wet stroke, as the stroke has left it so far.
#[derive(Clone, Debug)]
pub struct WetCanvas {
    wet: Wet,
    /// All internal colors, including the reservoir and loaded tiles,
    /// are kept in the same coordinates for the entire stroke.
    space: MixingSpace,
    color: [f32; 3],
    /// The tiles, by the band of their row.
    bands: Vec<Band>,
    reservoir: Reservoir,
    /// Only brushes deliberately loaded with a second color carry this.
    secondary: Option<Secondary>,
    bristles: Option<bristles::Bristles>,
    /// Where the last dab fell: a smearing brush pushes by the step from
    /// there.
    last_at: Option<[f32; 2]>,
    /// The tiles a dab changed since [`Self::take_dirty`] was last asked.
    dirty: BTreeSet<TileKey>,
    /// The extent of the tiles the stroke has touched. Committed dabs
    /// only add to it, so a frame need not scan every tile of a long line.
    touched_bounds: Option<PixelRect>,
    /// A disposable end of the line. It may read the stroke's tiles,
    /// reservoir and previous dab. The stroke never reads from it.
    preview: Option<Box<WetCanvas>>,
    /// Paint of its own does not stack within the stroke (see
    /// [`Self::capped`]).
    capped: bool,
    /// An optional finish. Pickup always reads the original wet paint.
    pooling: Option<Pooling>,
    /// The last dab's buffers, kept for the next one.
    scratch: Scratch,
}

/// Where a wet dab finds a tile it has not loaded yet. A provisional
/// dab needs the committed paint on that tile, including the cap and
/// what was there before the stroke, to mix exactly as a final dab does.
#[derive(Clone, Copy)]
pub(super) struct Ground<'a> {
    layer: &'a dyn Backdrop,
    stroke: Option<&'a WetCanvas>,
}

impl<'a> Ground<'a> {
    pub(super) fn layer(layer: &'a dyn Backdrop) -> Self {
        Self {
            layer,
            stroke: None,
        }
    }
}

fn include(bounds: &mut Option<PixelRect>, rect: PixelRect) {
    let b = bounds.get_or_insert(rect);
    b.x0 = b.x0.min(rect.x0);
    b.y0 = b.y0.min(rect.y0);
    b.x1 = b.x1.max(rect.x1);
    b.y1 = b.y1.max(rect.y1);
}

/// Buffers a dab works in, kept from dab to dab so a stroke does not
/// ask for memory at every dab.
#[derive(Debug, Default)]
struct Scratch {
    work: DabWork,
    slots: Vec<u32>,
    line: Vec<[f32; 4]>,
}

impl Clone for Scratch {
    /// A copy starts with buffers of its own, empty.
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl WetCanvas {
    /// A canvas for a wet stroke of `wet` whose own paint is `color`.
    #[must_use]
    pub fn new(wet: Wet, color: [f32; 3]) -> Self {
        Self::with_space(wet, color, MixingSpace::Classic)
    }

    /// A wet stroke with a chosen mixing space. The color, backdrop and
    /// all public pixel results use straight RGB as usual.
    #[must_use]
    pub fn with_space(wet: Wet, color: [f32; 3], space: MixingSpace) -> Self {
        Self::from_paint(wet, space.to_paint(color.map(unit)), space)
    }

    fn from_paint(wet: Wet, color: [f32; 3], space: MixingSpace) -> Self {
        Self {
            wet,
            space,
            color,
            bands: vec![Band::default()],
            reservoir: Reservoir::default(),
            secondary: None,
            bristles: None,
            last_at: None,
            dirty: BTreeSet::new(),
            touched_bounds: None,
            preview: None,
            capped: false,
            pooling: None,
            scratch: Scratch::default(),
        }
    }

    pub(super) fn bristles(mut self, seed: u64, diameter: f32, strength: f32) -> Self {
        if strength > 0. && diameter > 4. {
            self.bristles = Some(bristles::Bristles::new(seed, diameter, strength));
        }
        self
    }

    pub(super) fn loaded(mut self, load: Option<SplitLoad>, sub: [f32; 3]) -> Self {
        self.secondary = load
            .filter(|_| self.wet.amount > 0.0)
            .map(|load| Secondary::new(load, self.space.to_paint(sub)));
        self
    }

    fn pigment(&self, stamp: &Stamp<'_>, dab: &Planned) -> Option<DabPigment> {
        stamp.pigment().map(DabPigment::Image).or_else(|| {
            self.secondary
                .as_ref()
                .map(|load| DabPigment::Split(load.seam(dab)))
        })
    }

    /// The canvas with paint that does not stack within its stroke: a
    /// pixel takes the brush's paint as strongly as the strongest dab
    /// over it lays it, not once for every dab (as a stroke that does
    /// not mix lays its coverage, the strongest of its dabs). So the
    /// density of paint is how fully one stroke covers, and a light
    /// touch stays light however close its dabs fall; what each dab
    /// picks up and drags along still mixes. A brush that builds up, or
    /// a blend tool, has its dabs stack instead.
    #[must_use]
    pub fn capped(mut self, capped: bool) -> Self {
        self.capped = capped;
        self
    }

    /// Keeps the tiles in `bands` bands of tile rows (1 to 8), so a big
    /// dab can be written on that many threads at once
    /// ([`Self::stamp_shared`]). Every pixel of a dab is worked out from
    /// what lay there before the dab alone, so the pixels do not depend
    /// on how many bands there are.
    pub fn sharing(&mut self, bands: usize) {
        let bands = bands.clamp(1, MOST_BANDS);
        if bands == self.bands.len() {
            return;
        }
        let old = std::mem::replace(&mut self.bands, vec![Band::default(); bands]);
        for band in old {
            let mut tiles: Vec<Option<WetTile>> = band.tiles.into_iter().map(Some).collect();
            for (key, at) in band.index {
                if let Some(tile) = tiles[at as usize].take() {
                    let into = &mut self.bands[key.y.rem_euclid(bands as i32) as usize];
                    into.index.insert(key, into.tiles.len() as u32);
                    into.tiles.push(tile);
                }
            }
        }
    }

    /// The band tile `key` is kept in.
    fn band_of(&self, key: TileKey) -> usize {
        key.y.rem_euclid(self.bands.len() as i32) as usize
    }

    /// Tile `key`, if the stroke has loaded it.
    fn tile(&self, key: TileKey) -> Option<&WetTile> {
        self.bands[self.band_of(key)].get(key)
    }

    /// Every tile with its key, in the keys' order.
    fn sorted(&self) -> Vec<(TileKey, &WetTile)> {
        let mut all: Vec<(TileKey, &WetTile)> = self
            .bands
            .iter()
            .flat_map(|band| {
                band.index
                    .iter()
                    .map(|(key, &at)| (*key, &band.tiles[at as usize]))
            })
            .collect();
        all.sort_unstable_by_key(|(key, _)| *key);
        all
    }

    /// Where tile `key` is kept in its band, loading it from `backdrop`
    /// first.
    fn load(&mut self, backdrop: Ground<'_>, key: TileKey) -> u32 {
        let capped = self.capped;
        let at = self.band_of(key);
        let band = &mut self.bands[at];
        if let Some(&at) = band.index.get(&key) {
            return at;
        }
        if let Some(tile) = backdrop.stroke.and_then(|stroke| stroke.tile(key)) {
            let at = band.tiles.len() as u32;
            band.tiles.push(tile.clone());
            band.index.insert(key, at);
            return at;
        }
        let [ox, oy] = key.origin();
        let mut pixels = vec![0.0; AREA * 4].into_boxed_slice();
        for y in 0..TILE {
            for x in 0..TILE {
                let [r, g, b, mut a] = backdrop.layer.pixel(ox + x, oy + y);
                if self.space == MixingSpace::Pigment {
                    a = unit(a);
                    if a == 0.0 {
                        continue;
                    }
                }
                let [r, g, b] = self.space.to_paint([r, g, b]);
                let i = ((y * TILE + x) * 4) as usize;
                pixels[i..i + 4].copy_from_slice(&[r * a, g * a, b * a, a]);
            }
        }
        let at = band.tiles.len() as u32;
        let blank = pixels.iter().all(|sample| sample.to_bits() == 0);
        let (pixels, base) = match (capped, self.wet.smear > 0.0) {
            (false, _) => (pixels, Box::default()),
            (true, true) if blank => (pixels, Box::default()),
            (true, true) => (pixels.clone(), pixels),
            (true, false) if blank => (Box::default(), Box::default()),
            (true, false) => (Box::default(), pixels),
        };
        band.tiles.push(WetTile {
            touched: vec![false; AREA].into_boxed_slice(),
            held: vec![0.0; AREA].into_boxed_slice(),
            base,
            paint: vec![0.0; if capped { AREA * 4 } else { 0 }].into_boxed_slice(),
            pixels,
        });
        band.index.insert(key, at);
        at
    }

    /// Where tile `key` is kept in its band, loading it first; found
    /// through `grid` when the grid covers it.
    fn slot(&mut self, backdrop: Ground<'_>, key: TileKey, grid: &mut Grid) -> u32 {
        match grid.cell(key) {
            Some(cell) if grid.slots[cell] != UNKNOWN => grid.slots[cell],
            Some(cell) => {
                let at = self.load(backdrop, key);
                grid.slots[cell] = at;
                at
            }
            None => self.load(backdrop, key),
        }
    }

    /// The premultiplied pixel `(x, y)`, its tile loaded first.
    fn read(&mut self, backdrop: Ground<'_>, x: i32, y: i32, grid: &mut Grid) -> [f32; 4] {
        let key = TileKey::of_pixel(x, y);
        let [ox, oy] = key.origin();
        let at = self.slot(backdrop, key, grid);
        self.bands[self.band_of(key)].tiles[at as usize]
            .pixel(((y - oy) * TILE + (x - ox)) as usize)
    }

    /// The premultiplied picture at `(x, y)` in pixel numbers (pixel
    /// `(1, 2)` is at `(1.0, 2.0)`), read between the four nearest
    /// pixels.
    fn read_between(&mut self, backdrop: Ground<'_>, x: f32, y: f32, grid: &mut Grid) -> [f32; 4] {
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = (x - fx, y - fy);
        let (ix, iy) = (fx as i32, fy as i32);
        let a = self.read(backdrop, ix, iy, grid);
        let b = self.read(backdrop, ix + 1, iy, grid);
        let c = self.read(backdrop, ix, iy + 1, grid);
        let d = self.read(backdrop, ix + 1, iy + 1, grid);
        std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * tx;
            let bottom = c[k] + (d[k] - c[k]) * tx;
            top + (bottom - top) * ty
        })
    }

    /// The live tile includes any provisional dabs, even on a tile
    /// whose committed paint lies beneath them.
    fn shown(&self, key: TileKey) -> Option<&WetTile> {
        self.preview
            .as_ref()
            .and_then(|tail| tail.tile(key))
            .or_else(|| self.tile(key))
    }

    /// The straight color of layer pixel `(x, y)` as the stroke has left
    /// it (what the live view shows).
    #[must_use]
    pub fn pixel(&self, backdrop: &dyn Backdrop, x: i32, y: i32) -> [f32; 4] {
        let key = TileKey::of_pixel(x, y);
        let [ox, oy] = key.origin();
        let Some(tile) = self.shown(key) else {
            return backdrop.pixel(x, y);
        };
        self.space
            .to_display(straight(tile.pixel(((y - oy) * TILE + (x - ox)) as usize)))
    }

    pub(super) fn pooling(
        mut self,
        edge: Option<WatercolorEdge>,
        strength: f32,
        vivid: Option<VividEdge>,
        follow: bool,
    ) -> Self {
        // A scaled standard edge is a finish in its own right. Older
        // mixing strokes without scaling or pooling had no such finish.
        if self.wet.amount > 0.0 && (follow || strength > 0.0 || vivid.is_some()) {
            self.pooling = edge.map(|edge| Pooling {
                edge,
                strength: unit(strength),
                vivid,
                follow,
            });
        }
        self
    }

    pub(super) fn finish(&mut self) {
        self.clear_preview();
        if let Some(Pooling { edge, .. }) = &mut self.pooling
            && edge.after_stroke
        {
            edge.after_stroke = false;
            let keys: Vec<_> = self.keys().collect();
            self.dirty.extend(keys);
        }
    }

    /// Gather a tile plus the filter support from the stroke, never
    /// from a layer that might already contain earlier merged tiles.
    fn pooled_tile(&self, key: TileKey, live: bool) -> Option<PoolTile> {
        let Pooling {
            edge,
            strength,
            vivid,
            follow,
        } = self.pooling?;
        if live && edge.after_stroke {
            return None;
        }
        let pad = edge.pooling_apron(follow, 1.0);
        let side = (TILE + 2 * pad) as usize;
        let mut coverage = vec![0.0; side * side];
        let [ox, oy] = key.origin();
        let (x0, y0, x1, y1) = (ox - pad, oy - pad, ox + TILE + pad, oy + TILE + pad);
        let first = TileKey::of_pixel(x0, y0);
        let last = TileKey::of_pixel(x1 - 1, y1 - 1);
        for y in first.y..=last.y {
            for x in first.x..=last.x {
                let k = TileKey { x, y };
                let tile = if live { self.shown(k) } else { self.tile(k) };
                let Some(tile) = tile else { continue };
                let [left, top] = k.origin();
                let start = x0.max(left);
                let count = (x1.min(left + TILE) - start) as usize;
                for row in y0.max(top)..y1.min(top + TILE) {
                    let src = ((row - top) * TILE + start - left) as usize;
                    let dst = (row - y0) as usize * side + (start - x0) as usize;
                    coverage[dst..dst + count].copy_from_slice(&tile.held[src..src + count]);
                }
            }
        }
        let style = if vivid.is_some() {
            super::finish::Rim::Vivid
        } else if strength > 0.0 {
            super::finish::Rim::Pooling
        } else {
            super::finish::Rim::Standard
        };
        Some(PoolTile {
            mask: super::finish::rim(
                &coverage,
                [side, pad as usize],
                edge,
                [x0, y0],
                style,
                follow,
                1.0,
            ),
            vivid,
            side,
            pad: pad as usize,
            edge,
            strength,
        })
    }

    /// The straight color layer pixel `(x, y)` will have once the stroke
    /// is laid: the canvas, held to the anti-overflow `region` and, with
    /// `keep_alpha` (lock transparent pixels), at the layer's own alpha.
    /// The live view and the merge both read it, so what shows while
    /// drawing is what is laid.
    #[must_use]
    pub fn laid(
        &self,
        backdrop: &dyn Backdrop,
        x: i32,
        y: i32,
        region: Option<&Region>,
        paper: Option<&Texture<'_>>,
        keep_alpha: bool,
    ) -> [f32; 4] {
        let before = backdrop.pixel(x, y);
        let key = TileKey::of_pixel(x, y);
        let [ox, oy] = key.origin();
        let i = ((y - oy) * TILE + x - ox) as usize;
        let mut wet = self.pixel(backdrop, x, y);
        if self.pooling.is_some()
            && let Some(tile) = self.shown(key)
            && tile.touched[i]
            && let Some(pool) = self.pooled_tile(key, true)
        {
            wet = pool.apply(i, tile.held[i], before, wet);
        }
        let through = paper.map(|t| t.apply(1.0, [x as f32 + 0.5, y as f32 + 0.5]));
        settle(before, wet, share(region, through, x, y), keep_alpha)
    }

    /// [`Self::laid`] for every pixel of tile `key` the stroke changed,
    /// row by row: `each` is given the pixel's place in the tile (row
    /// times [`TILE`] plus column) and its straight color. Answers
    /// `false`, having called nothing, for a tile the stroke never
    /// loaded.
    pub fn laid_tile(
        &self,
        backdrop: &dyn Backdrop,
        key: TileKey,
        region: Option<&Region>,
        paper: Option<&Texture<'_>>,
        keep_alpha: bool,
        mut each: impl FnMut(usize, [f32; 4]),
    ) -> bool {
        let Some(tile) = self.shown(key) else {
            return false;
        };
        let [ox, oy] = key.origin();
        let pool = self.pooled_tile(key, true);
        let paper = paper.map(|t| (t, t.sheet(key)));
        for (i, _) in tile.touched.iter().enumerate().filter(|(_, t)| **t) {
            let (x, y) = (ox + (i as i32 % TILE), oy + (i as i32 / TILE));
            let before = backdrop.pixel(x, y);
            let mut wet = self.space.to_display(straight(tile.pixel(i)));
            if let Some(pool) = &pool {
                wet = pool.apply(i, tile.held[i], before, wet);
            }
            let through = paper.as_ref().map(|(t, on)| t.apply_on(on, 1.0, x, y));
            each(
                i,
                settle(before, wet, share(region, through, x, y), keep_alpha),
            );
        }
        true
    }

    /// The bounds shown for the committed paint and any preview.
    pub(super) fn bounds(&self) -> Option<PixelRect> {
        let mut bounds = self.touched_bounds;
        if let Some(extra) = self.preview.as_ref().and_then(|p| p.touched_bounds) {
            include(&mut bounds, extra);
        }
        bounds
    }

    /// Ask the compositor to redraw every tile that used to show the
    /// provisional stroke, including ones the new path no longer covers.
    pub(super) fn clear_preview(&mut self) {
        if let Some(mut tail) = self.preview.take() {
            self.dirty.append(&mut tail.dirty);
        }
    }

    /// Draw the provisional end into its own tiles, with the same mixing
    /// as the final dabs. Reuse the reservoir but copy a tile only on
    /// first contact with this tail. The stroke itself stays untouched.
    pub(super) fn preview(
        &mut self,
        backdrop: &dyn Backdrop,
        dabs: &[Planned],
        tips: &Tips<'_>,
        texture: Option<&Texture<'_>>,
    ) {
        if dabs.is_empty() {
            self.clear_preview();
            return;
        }
        self.with_preview(backdrop, |tail, ground| {
            // A very large brush or a long percentage taper can leave most
            // of the stroke pending. Limit previews to one worker slice.
            let mut left = crate::worker::SLICE_PIXELS;
            for dab in dabs {
                let stamp = Stamp::new(dab, tips, texture);
                let rect = stamp.bounds();
                if rect.is_empty() {
                    continue;
                }
                let area = (i64::from(rect.x1) - i64::from(rect.x0)) as u64
                    * (i64::from(rect.y1) - i64::from(rect.y0)) as u64;
                if area > left || tail.bands[0].tiles.len() >= 64 {
                    break;
                }
                left -= area;
                let cover = |out: &mut [f32]| cover_rows(&stamp, rect, rect.y0..rect.y1, out);
                let _ = tail.dab_with(
                    ground,
                    rect,
                    cover,
                    dab.disc.at,
                    dab.disc.radius,
                    dab.wet,
                    tail.pigment(&stamp, dab),
                    None,
                );
            }
        });
    }

    /// Preview using the committed stroke as a read-only backing store.
    pub(super) fn with_preview(
        &mut self,
        backdrop: &dyn Backdrop,
        paint: impl FnOnce(&mut Self, Ground<'_>),
    ) {
        self.clear_preview();
        let mut tail =
            Box::new(Self::from_paint(self.wet, self.color, self.space).capped(self.capped));
        tail.pooling = self.pooling;
        tail.scratch = std::mem::take(&mut self.scratch);
        tail.reservoir = self.reservoir;
        tail.secondary = self.secondary;
        tail.bristles.clone_from(&self.bristles);
        tail.last_at = self.last_at;
        paint(
            &mut tail,
            Ground {
                layer: backdrop,
                stroke: Some(self),
            },
        );
        self.scratch = std::mem::take(&mut tail.scratch);
        if !tail.dirty.is_empty() {
            self.dirty.extend(tail.dirty.iter().copied());
            self.preview = Some(tail);
        }
    }

    /// Lays `dabs` one by one, each reading what the ones before left.
    pub fn stamp(
        &mut self,
        backdrop: &dyn Backdrop,
        dabs: &[Planned],
        tips: &Tips<'_>,
        texture: Option<&Texture<'_>>,
    ) {
        for planned in dabs {
            let stamp = Stamp::new(planned, tips, texture);
            self.dab_from(
                backdrop,
                &stamp,
                planned.disc.at,
                planned.disc.radius,
                planned.wet,
                self.pigment(&stamp, planned),
            );
        }
    }

    /// [`Self::stamp`] with a big dab's pixels worked out and written on
    /// the threads of `pool` (as many as the canvas has bands, see
    /// [`Self::sharing`]). The dabs still go down one by one, each
    /// reading what the ones before left, and every pixel is the same
    /// arithmetic in the same order: the bytes are those of
    /// [`Self::stamp`].
    ///
    /// # Errors
    /// When a job of the pool failed: the canvas cannot be trusted.
    pub fn stamp_shared(
        &mut self,
        backdrop: &dyn Backdrop,
        dabs: &[Planned],
        tips: &SharedTips,
        pool: &JobPool,
    ) -> Result<(), String> {
        let texture = tips.texture.as_ref().map(StrokeTexture::texture);
        let borrowed = Tips {
            pictures: &tips.pictures,
            edge: tips.edge,
        };
        let bands = self.bands.len();
        for planned in dabs {
            let stamp = Stamp::new(planned, &borrowed, texture.as_ref());
            let rect = stamp.bounds();
            if rect.is_empty() {
                continue;
            }
            let area = (rect.x1 - rect.x0) as usize * (rect.y1 - rect.y0) as usize;
            let share = (bands > 1 && pool.threads() > 1 && area >= WORTH_SHARING).then_some(pool);
            let mut failed = None;
            let cover = |out: &mut [f32]| match share {
                None => cover_rows(&stamp, rect, rect.y0..rect.y1, out),
                Some(pool) => {
                    // The dab's rows in as many runs as bands: the first
                    // here, the others on the pool.
                    if let Err(error) = cover_shared(planned, tips, rect, bands, pool, out) {
                        failed = Some(error);
                    }
                    for c in out.iter_mut() {
                        *c = unit(*c);
                    }
                }
            };
            let written = self.dab_with(
                Ground::layer(backdrop),
                rect,
                cover,
                planned.disc.at,
                planned.disc.radius,
                planned.wet,
                self.pigment(&stamp, planned),
                share,
            );
            if let Some(error) = failed.or(written.err()) {
                return Err(error);
            }
        }
        Ok(())
    }

    /// One dab of `shape`, whose radius is `radius`; `driven` holds what
    /// a pen made of the amount of paint and the color stretch (as
    /// multipliers of the brush's own) and the density of paint here
    /// ([`Planned::wet`]).
    pub fn dab(
        &mut self,
        backdrop: &dyn Backdrop,
        shape: &impl Shape,
        at: [f32; 2],
        radius: f32,
        driven: [f32; 3],
    ) {
        self.dab_from(backdrop, shape, at, radius, driven, None);
    }

    fn dab_from(
        &mut self,
        backdrop: &dyn Backdrop,
        shape: &impl Shape,
        at: [f32; 2],
        radius: f32,
        driven: [f32; 3],
        pigment: Option<DabPigment>,
    ) {
        let rect = shape.bounds();
        if rect.is_empty() {
            return;
        }
        let cover = |out: &mut [f32]| cover_rows(shape, rect, rect.y0..rect.y1, out);
        // On one thread nothing can fail.
        let _ = self.dab_with(
            Ground::layer(backdrop),
            rect,
            cover,
            at,
            radius,
            driven,
            pigment,
            None,
        );
    }

    /// One dab over `rect`, whose coverage of each pixel `cover` writes
    /// (row by row); written on `pool`'s threads when there is one.
    #[allow(clippy::too_many_arguments)]
    fn dab_with(
        &mut self,
        backdrop: Ground<'_>,
        rect: PixelRect,
        cover: impl FnOnce(&mut [f32]),
        at: [f32; 2],
        radius: f32,
        driven: [f32; 3],
        pigment: Option<DabPigment>,
        pool: Option<&JobPool>,
    ) -> Result<(), String> {
        let (w, h) = ((rect.x1 - rect.x0) as usize, (rect.y1 - rect.y0) as usize);
        // The blur reaches a third of the radius around each pixel.
        let reach = if self.wet.blur > 0.0 {
            (radius * 0.33).round().clamp(1.0, 64.0) as i32
        } else {
            0
        };
        // What is under the dab (and the blur's reach around it).
        let outer = PixelRect {
            x0: rect.x0 - reach,
            y0: rect.y0 - reach,
            x1: rect.x1 + reach,
            y1: rect.y1 + reach,
        };
        let ow = (outer.x1 - outer.x0) as usize;
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut work = std::mem::take(&mut scratch.work);
        let mut grid = Grid::over(outer, std::mem::take(&mut scratch.slots));
        work.under.clear();
        work.under
            .resize(ow * (outer.y1 - outer.y0) as usize, [0.0; 4]);
        let (k0, k1) = (
            TileKey::of_pixel(outer.x0, outer.y0),
            TileKey::of_pixel(outer.x1 - 1, outer.y1 - 1),
        );
        for ty in k0.y..=k1.y {
            for tx in k0.x..=k1.x {
                let key = TileKey { x: tx, y: ty };
                let [ox, oy] = key.origin();
                let slot = self.slot(backdrop, key, &mut grid);
                let tile = &self.bands[self.band_of(key)].tiles[slot as usize];
                let (x0, x1) = (outer.x0.max(ox), outer.x1.min(ox + TILE));
                for y in outer.y0.max(oy)..outer.y1.min(oy + TILE) {
                    let from = ((y - oy) * TILE + (x0 - ox)) as usize;
                    let to = (y - outer.y0) as usize * ow + (x0 - outer.x0) as usize;
                    let n = (x1 - x0) as usize;
                    tile.row(from, &mut work.under[to..to + n]);
                }
            }
        }
        work.cover.clear();
        work.cover.resize(w * h, 0.0);
        cover(&mut work.cover);
        if let (Some(bristles), Some(from)) = (&mut self.bristles, self.last_at) {
            bristles.comb(from, at, radius, rect, &mut work.cover);
        }
        // A brush with paint of its own takes up the paint it meets: the
        // pixels its stroke has not laid paint on yet (its leading edge,
        // as the hairs meet the wet paint ahead), not what it laid a dab
        // ago, which is its own color again. A blend tool takes up all.
        let fresh_only = self.capped && self.wet.amount > 0.0;
        let (pigment, seam) = match pigment {
            Some(DabPigment::Split(seam)) => (None, Some(seam)),
            other => (other, None),
        };
        let mut primary = Pickup::default();
        let mut secondary = Pickup::default();
        for y in 0..h {
            let py = rect.y0 + y as i32;
            let mut px = rect.x0;
            while px < rect.x1 {
                // A run of the row inside one tile.
                let key = TileKey::of_pixel(px, py);
                let [ox, oy] = key.origin();
                let end = rect.x1.min(ox + TILE);
                let held = if fresh_only {
                    self.tile(key).map(|tile| &tile.held[..])
                } else {
                    None
                };
                for qx in px..end {
                    let x = (qx - rect.x0) as usize;
                    let c = work.cover[y * w + x];
                    if c > 0.0 {
                        let u = work.under[(y + reach as usize) * ow + x + reach as usize];
                        let m = if fresh_only {
                            let held = held
                                .map_or(0.0, |held| held[((py - oy) * TILE + (qx - ox)) as usize]);
                            c * (1.0 - held)
                        } else {
                            c
                        };
                        if let Some(seam) = seam {
                            let t = seam.share(qx, py);
                            primary.add(u, c * (1.0 - t), m * (1.0 - t));
                            secondary.add(u, c * t, m * t);
                        } else {
                            primary.add(u, c, m);
                        }
                    }
                }
                px = end;
            }
        }
        if primary.weight <= 0.0 && secondary.weight <= 0.0 {
            scratch.work = work;
            scratch.slots = grid.slots;
            self.scratch = scratch;
            return Ok(());
        }
        let wet = Wet {
            amount: unit(self.wet.amount * driven[0]),
            stretch: unit(self.wet.stretch * driven[1]),
            density: unit(self.wet.density * driven[2]),
            ..self.wet
        };
        // Refill by distance measured in widths so closer dabs do not
        // feed the brush any faster. Both sides travel the same distance.
        let travelled = self.last_at.map_or(0.0, |from| {
            let (dx, dy) = (at[0] - from[0], at[1] - from[1]);
            (dx * dx + dy * dy).sqrt() / (2.0 * radius).max(1.0)
        });
        let refill = (wet.amount * (1.0 - wet.stretch) * REFILL * travelled).min(1.0);
        // At full load the tip lays fresh paint, otherwise the share of
        // fresh paint falls as the eighth power of the amount.
        let squared = wet.amount * wet.amount;
        let fourth = squared * squared;
        let direct = fourth * fourth;
        let (paint, pigment_share) = self.reservoir.mix(
            primary,
            wet,
            self.wet.amount > 0.0,
            self.color,
            refill,
            direct,
        );
        work.split = self.secondary.as_mut().zip(seam).map(|(load, seam)| {
            let (second, _) = load
                .reservoir
                .mix(secondary, wet, true, load.color, refill, direct);
            (seam, second)
        });
        // How much a brush with paint mixes with the wet paint right
        // under each pixel: by its pickup, less the fuller it is.
        let local = if self.wet.amount > 0.0 {
            wet.pickup * (1.0 - direct) * LOCAL_MIX
        } else {
            0.0
        };
        work.blurs = reach > 0;
        if work.blurs {
            work.blurred.clear();
            work.blurred.extend_from_slice(&work.under);
            for _ in 0..2 {
                blur_box(&mut work.blurred, ow, reach as usize, &mut scratch.line);
            }
        }
        // A smearing brush moves the picture along with it, as a finger
        // pushes wet paint: each pixel takes what lay behind it by the
        // dab's step, scaled by how hard the dab presses there and by the
        // color stretch. Paint ahead of the middle moves slower than the
        // brush and is overtaken; paint under the middle rides along and,
        // moving a little slower than the brush (a stretch below 1), slips
        // out behind it, so a longer stretch drags it further. Read between
        // pixels, all before any is written, so nothing is lost or doubled.
        let last_at = self.last_at.replace(at);
        // A blend tool's dabs stack, so each works by the share of the
        // brush it moved on since the last (twice that, as a dab covers
        // a pixel about half as strongly on average): the stroke as a
        // whole works the paint by its density, however close its dabs
        // fall, and does not wash every mark into one mean color.
        let share = if self.wet.amount > 0.0 {
            1.0
        } else {
            last_at.map_or(0.15, |from| {
                let (dx, dy) = (at[0] - from[0], at[1] - from[1]);
                ((dx * dx + dy * dy).sqrt() / radius.max(0.5)).clamp(0.02, 1.0)
            })
        };
        work.smears = false;
        if let Some(from) = last_at.filter(|_| wet.smear > 0.0) {
            let step = [at[0] - from[0], at[1] - from[1]];
            // The tiles a pixel may be carried from: as far as the step.
            let far = |v: f32| {
                if v.is_finite() {
                    v.abs().min(4096.0).ceil() as i32 + 2
                } else {
                    2
                }
            };
            let around = PixelRect {
                x0: rect.x0 - far(step[0]),
                y0: rect.y0 - far(step[1]),
                x1: rect.x1 + far(step[0]),
                y1: rect.y1 + far(step[1]),
            };
            let mut near = Grid::over(around, std::mem::take(&mut grid.slots));
            work.carried.clear();
            for y in 0..h {
                for x in 0..w {
                    let pull = work.cover[y * w + x] * wet.density * wet.stretch;
                    let px = (rect.x0 + x as i32) as f32 - step[0] * pull;
                    let py = (rect.y0 + y as i32) as f32 - step[1] * pull;
                    let carried = self.read_between(backdrop, px, py, &mut near);
                    work.carried.push(carried);
                }
            }
            work.smears = true;
            grid.slots = near.slots;
        }
        work.rect = rect;
        work.w = w;
        work.reach = reach as usize;
        work.ow = ow;
        work.paint = paint;
        work.pigment = pigment
            .filter(|_| pigment_share > 0.0)
            .map(|tip| (tip, self.color, pigment_share));
        work.local = local;
        work.wet = wet;
        work.space = self.space;
        work.share = share;
        work.capped = self.capped;
        work.pooling = self.pooling.is_some();
        let n = self.bands.len();
        let mut dirty = Vec::new();
        let mut failed = None;
        match pool.filter(|_| n > 1) {
            None => {
                for (k, band) in self.bands.iter_mut().enumerate() {
                    work.write(band, k as i32, n as i32, &mut dirty);
                }
            }
            Some(pool) => {
                // Bands 1.. are written by jobs that own them; band 0
                // here meanwhile.
                let shared = Arc::new(work);
                let jobs: Vec<_> = self.bands[1..]
                    .iter_mut()
                    .enumerate()
                    .map(|(index, band)| {
                        let mut owned = std::mem::take(band);
                        let work = Arc::clone(&shared);
                        pool.spawn("brush dab", move |_| {
                            let mut dirty = Vec::new();
                            work.write(&mut owned, index as i32 + 1, n as i32, &mut dirty);
                            drop(work);
                            Ok((owned, dirty))
                        })
                    })
                    .collect();
                shared.write(&mut self.bands[0], 0, n as i32, &mut dirty);
                for (slot, job) in self.bands[1..].iter_mut().zip(jobs) {
                    match job.wait() {
                        Ok((band, keys)) => {
                            *slot = band;
                            dirty.extend(keys);
                        }
                        Err(error) => failed = Some(error.to_string()),
                    }
                }
                // Every job has let go of it: the buffers come back.
                work = Arc::try_unwrap(shared).unwrap_or_default();
            }
        }
        for key in &dirty {
            let [x, y] = key.origin();
            include(
                &mut self.touched_bounds,
                PixelRect {
                    x0: x,
                    y0: y,
                    x1: x + TILE,
                    y1: y + TILE,
                },
            );
        }
        self.dirty.extend(dirty);
        scratch.work = work;
        scratch.slots = grid.slots;
        self.scratch = scratch;
        failed.map_or(Ok(()), Err)
    }

    /// The tiles dabs changed since the last call, in order: what is
    /// shown again.
    pub fn take_dirty(&mut self) -> Vec<TileKey> {
        std::mem::take(&mut self.dirty).into_iter().collect()
    }

    /// `true` where a dab of the stroke changed layer pixel `(x, y)`.
    #[must_use]
    pub fn touched(&self, x: i32, y: i32) -> bool {
        let key = TileKey::of_pixel(x, y);
        let [ox, oy] = key.origin();
        self.tile(key)
            .is_some_and(|tile| tile.touched[((y - oy) * TILE + (x - ox)) as usize])
    }

    /// The tiles the stroke changed a pixel of, in order.
    pub fn keys(&self) -> impl Iterator<Item = TileKey> + '_ {
        self.sorted()
            .into_iter()
            .filter(|(_, tile)| tile.touched.iter().any(|&t| t))
            .map(|(key, _)| key)
    }

    /// Replaces the pixels the stroke changed in `raster` (whose pixel
    /// `(0, 0)` is layer pixel `origin`) as [`Self::laid`] says, and
    /// returns the rectangle of each tile it changed, in order.
    ///
    /// # Errors
    /// [`MergeError::Format`] for a raster with no color.
    pub fn merge(
        &self,
        raster: &mut RasterTile2D,
        origin: [i32; 2],
        region: Option<&Region>,
        paper: Option<&Texture<'_>>,
        keep_alpha: bool,
    ) -> Result<Vec<PixelRect>, MergeError> {
        let (w, h) = (raster.width() as i32, raster.height() as i32);
        let format = raster.format();
        match format {
            PixelFormat::Rgba8 if raster.is_deep() => {
                Ok(self.merge_deep(raster, origin, region, paper, keep_alpha))
            }
            PixelFormat::Rgba8 => {
                let bytes = raster.bytes_mut().ok_or(MergeError::Format(format))?;
                Ok(self.merge_into(bytes, [w, h], origin, region, paper, keep_alpha))
            }
            PixelFormat::RgbaF32 => {
                let samples = raster.f32_samples_mut().ok_or(MergeError::Format(format))?;
                Ok(self.merge_into(samples, [w, h], origin, region, paper, keep_alpha))
            }
            other => Err(MergeError::Format(other)),
        }
    }

    /// [`Self::merge`] into a raster of 16 bits a channel, a tile at a
    /// time.
    fn merge_deep(
        &self,
        raster: &mut RasterTile2D,
        origin: [i32; 2],
        region: Option<&Region>,
        paper: Option<&Texture<'_>>,
        keep_alpha: bool,
    ) -> Vec<PixelRect> {
        let (w, h) = (raster.width() as i32, raster.height() as i32);
        let mut samples = Vec::new();
        let mut changed = Vec::new();
        let mut merge = |[x0, y0, x1, y1]: [i32; 4]| {
            let rect = [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32];
            raster.read16(rect, &mut samples);
            let rects = self.merge_into(
                &mut samples,
                [x1 - x0, y1 - y0],
                [origin[0] + x0, origin[1] + y0],
                region,
                paper,
                keep_alpha,
            );
            if !rects.is_empty() {
                raster.write16(rect, &samples);
                changed.extend(rects);
            }
        };
        if w <= TILE && h <= TILE {
            merge([0, 0, w, h]);
            return changed;
        }
        for key in self.keys() {
            let [ox, oy] = key.origin();
            let (x0, y0) = ((ox - origin[0]).max(0), (oy - origin[1]).max(0));
            let x1 = (ox + TILE - origin[0]).min(w);
            let y1 = (oy + TILE - origin[1]).min(h);
            if x0 < x1 && y0 < y1 {
                merge([x0, y0, x1, y1]);
            }
        }
        changed
    }

    /// [`Self::merge`] into the samples of a raster of `size`.
    fn merge_into<C: Stored>(
        &self,
        samples: &mut [C],
        [w, h]: [i32; 2],
        origin: [i32; 2],
        region: Option<&Region>,
        paper: Option<&Texture<'_>>,
        keep_alpha: bool,
    ) -> Vec<PixelRect> {
        let mut changed = Vec::new();
        // A prepared edit merges into one aligned tile at a time.
        // Avoid sorting every loaded tile again for each of them.
        let key = TileKey::of_pixel(origin[0], origin[1]);
        let tiles = if origin == key.origin() && w <= TILE && h <= TILE {
            self.tile(key).map(|tile| (key, tile)).into_iter().collect()
        } else {
            self.sorted()
        };
        for (key, tile) in tiles {
            let [ox, oy] = key.origin();
            let mut rect: Option<PixelRect> = None;
            let pool = self.pooled_tile(key, false);
            let paper = paper.map(|t| (t, t.sheet(key)));
            for y in 0..TILE {
                for x in 0..TILE {
                    let i = (y * TILE + x) as usize;
                    if !tile.touched[i] {
                        continue;
                    }
                    let (rx, ry) = (ox + x - origin[0], oy + y - origin[1]);
                    if rx < 0 || ry < 0 || rx >= w || ry >= h {
                        continue;
                    }
                    let p = tile.pixel(i);
                    let a = p[3].clamp(0.0, 1.0);
                    let wet = if a > 0.0 {
                        [p[0] / a, p[1] / a, p[2] / a, a]
                    } else {
                        [0.0; 4]
                    };
                    let j = ((ry * w + rx) * 4) as usize;
                    let (lx, ly) = (ox + x, oy + y);
                    let before = C::straight(&samples[j..j + 4]);
                    let mut wet = self.space.to_display(wet);
                    if let Some(pool) = &pool {
                        wet = pool.apply(i, tile.held[i], before, wet);
                    }
                    let through = paper.as_ref().map(|(t, on)| t.apply_on(on, 1.0, lx, ly));
                    let straight = settle(before, wet, share(region, through, lx, ly), keep_alpha);
                    if straight == before {
                        continue;
                    }
                    C::store(&mut samples[j..j + 4], straight);
                    rect = Some(match rect {
                        None => PixelRect {
                            x0: lx,
                            y0: ly,
                            x1: lx + 1,
                            y1: ly + 1,
                        },
                        Some(r) => PixelRect {
                            x0: r.x0.min(lx),
                            y0: r.y0.min(ly),
                            x1: r.x1.max(lx + 1),
                            y1: r.y1.max(ly + 1),
                        },
                    });
                }
            }
            changed.extend(rect);
        }
        changed
    }
}

/// A raster's sample, read as [`RasterBackdrop`] reads a pixel and
/// written as the merge writes one.
trait Stored: Copy {
    fn straight(pixel: &[Self]) -> [f32; 4];
    fn store(pixel: &mut [Self], straight: [f32; 4]);
}

impl Stored for u8 {
    fn straight(b: &[Self]) -> [f32; 4] {
        [b[0], b[1], b[2], b[3]].map(|v| f32::from(v) / 255.0)
    }

    fn store(pixel: &mut [Self], straight: [f32; 4]) {
        for (b, v) in pixel.iter_mut().zip(straight) {
            *b = <u8 as crate::raster::kernel::Channel>::from_unit(v);
        }
    }
}

impl Stored for u16 {
    fn straight(s: &[Self]) -> [f32; 4] {
        [s[0], s[1], s[2], s[3]].map(|v| f32::from(v) / 65_535.0)
    }

    fn store(pixel: &mut [Self], straight: [f32; 4]) {
        for (s, v) in pixel.iter_mut().zip(straight) {
            *s = <u16 as crate::raster::kernel::Channel>::from_unit(v);
        }
    }
}

impl Stored for f32 {
    fn straight(s: &[Self]) -> [f32; 4] {
        [s[0], s[1], s[2], s[3]]
    }

    fn store(pixel: &mut [Self], straight: [f32; 4]) {
        pixel.copy_from_slice(&straight);
    }
}

/// A temporary mask shared by all pixels of one preview or merge tile.
struct PoolTile {
    mask: Vec<f32>,
    side: usize,
    pad: usize,
    edge: WatercolorEdge,
    strength: f32,
    vivid: Option<VividEdge>,
}

impl PoolTile {
    fn apply(&self, i: usize, held: f32, before: [f32; 4], mut wet: [f32; 4]) -> [f32; 4] {
        let x = i % TILE as usize + self.pad;
        let y = i / TILE as usize + self.pad;
        let rim = self.mask[y * self.side + x];
        // At low pressure on clear paper the pigment is still pure.
        // Where paper already has color, shade only the added share.
        if wet[3] > 0.0 && rim > 0.0 {
            let pigment = unit(1.0 - before[3] * (1.0 - held) / wet[3]);
            let color = [wet[0], wet[1], wet[2]];
            let rgb = if let Some(vivid) = self.vivid {
                super::finish::vivid_color(color, vivid.strength * rim * pigment, vivid.vividness)
            } else if self.strength > 0.0 {
                let shade = self.strength * unit(self.edge.darkness) * rim * pigment;
                super::finish::concentrate(color, shade)
            } else {
                // The same standard darkening curve as Lay::pixel.
                let dark = unit(self.edge.darkness) * rim * pigment;
                color.map(|c| pow_unit(c, 1.0 + 3.0 * dark))
            };
            wet[..3].copy_from_slice(&rgb);
        }
        if self.vivid.is_some() {
            return wet;
        }
        let opacity = unit(self.edge.opacity);
        let share = if self.strength > 0.0 {
            1.0 - self.strength * (1.0 - opacity) * (1.0 - rim)
        } else {
            opacity + (1.0 - opacity) * rim
        };
        settle(before, wet, Some(share), false)
    }
}

/// A premultiplied pixel of the canvas as a straight color.
fn straight(p: [f32; 4]) -> [f32; 4] {
    let a = p[3];
    if a <= 0.0 {
        return [0.0; 4];
    }
    [p[0] / a, p[1] / a, p[2] / a, a]
}

/// How much of the wet paint layer pixel `(x, y)` takes: `region`'s
/// share where anti-overflow holds the stroke, times what the paper lets
/// through there. A paper laid once on the whole stroke (not by dab)
/// holds the paint back from its valleys however many dabs pass, as it
/// does for a stroke that does not mix; laid by dab, dabs that mix fill
/// the valleys one after another. `None`: all of it.
fn share(region: Option<&Region>, let_through: Option<f32>, x: i32, y: i32) -> Option<f32> {
    let held = region.map(|r| r.at(x, y));
    match (held, let_through) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(1.0) * b.unwrap_or(1.0)),
    }
}

/// A layer pixel `before` (straight) with the wet canvas's `wet`
/// (straight) laid on it: by `region`'s share of the pixel where
/// anti-overflow holds the stroke, and at `before`'s alpha with
/// `keep_alpha`, so a locked clear pixel stays clear and keeps its
/// color samples.
fn settle(before: [f32; 4], wet: [f32; 4], region: Option<f32>, keep_alpha: bool) -> [f32; 4] {
    let share = region.map_or(1.0, unit);
    let mut out = if share >= 1.0 {
        wet
    } else if share <= 0.0 {
        before
    } else {
        // Mixed in premultiplied color, so a clear pixel's color does
        // not bleed in.
        let pre = |p: [f32; 4]| [p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]];
        let (b, w) = (pre(before), pre(wet));
        let m: [f32; 4] = std::array::from_fn(|k| b[k] + (w[k] - b[k]) * share);
        if m[3] > 0.0 {
            [m[0] / m[3], m[1] / m[3], m[2] / m[3], m[3]]
        } else {
            before
        }
    };
    if keep_alpha {
        if before[3] <= 0.0 || out[3] <= 0.0 {
            return before;
        }
        out[3] = before[3];
    }
    out
}

/// Box blurs premultiplied pixels (`width` wide) by `radius` each way,
/// rows then columns, holding the edge pixels beyond the border. `line`
/// is a buffer to work in.
fn blur_box(pixels: &mut [[f32; 4]], width: usize, radius: usize, line: &mut Vec<[f32; 4]>) {
    if width == 0 || radius == 0 {
        return;
    }
    let height = pixels.len() / width;
    let span = (2 * radius + 1) as f32;
    for y in 0..height {
        line.clear();
        line.extend_from_slice(&pixels[y * width..(y + 1) * width]);
        blur_run(line, radius, span, |x, v| pixels[y * width + x] = v);
    }
    for x in 0..width {
        line.clear();
        line.extend((0..height).map(|y| pixels[y * width + x]));
        blur_run(line, radius, span, |y, v| pixels[y * width + x] = v);
    }
}

/// The running mean of `line` over `radius` each way (`span` values),
/// each handed to `out` with its place.
fn blur_run(line: &[[f32; 4]], radius: usize, span: f32, mut out: impl FnMut(usize, [f32; 4])) {
    let n = line.len() as isize;
    let at = |i: isize| line[i.clamp(0, n - 1) as usize];
    let r = radius as isize;
    let mut sum = [0.0_f32; 4];
    for i in -r..=r {
        let p = at(i);
        for k in 0..4 {
            sum[k] += p[k];
        }
    }
    for i in 0..n {
        out(i as usize, sum.map(|s| s / span));
        let (add, sub) = (at(i + r + 1), at(i - r));
        for k in 0..4 {
            sum[k] += add[k] - sub[k];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::{Disc, RoundTip, Turn};

    /// A raster whose left half is red and right half blue, opaque.
    fn halves() -> RasterTile2D {
        let mut r = RasterTile2D::new(64, 32, PixelFormat::Rgba8).expect("a raster");
        let bytes = r.bytes_mut().expect("bytes");
        for (i, px) in bytes.chunks_mut(4).enumerate() {
            let x = i % 64;
            px.copy_from_slice(if x < 32 {
                &[255, 0, 0, 255]
            } else {
                &[0, 0, 255, 255]
            });
        }
        r
    }

    fn dabs(from: f32, to: f32, radius: f32) -> Vec<Planned> {
        let mut out = Vec::new();
        let mut x = from;
        while x <= to {
            out.push(Planned {
                disc: Disc::new([x, 16.0], radius, 1.0),
                aspect: 1.0,
                turn: Turn::NONE,
                tip: None,
                flip: [false; 2],
                hardness: 0.6,
                color: [0.0; 3],
                texture_strength: 1.0,
                wet: [1.0; 3],
                bristles: None,
                index: 0,
            });
            x += 1.0;
        }
        out
    }

    fn red_at(canvas: &WetCanvas, backdrop: &dyn Backdrop, x: i32) -> f32 {
        canvas.pixel(backdrop, x, 16)[0]
    }

    /// A tile keeps only what cannot be worked out from the rest of it.
    /// Painted beside one that keeps all of its picture, over a picture,
    /// over half of one and over nothing, it is the same to the bit.
    #[test]
    fn a_tile_that_keeps_less_shows_the_same_picture() {
        let picture = halves();
        let clear = RasterTile2D::new(256, 32, PixelFormat::Rgba8).expect("a raster");
        let mut half = clear.clone();
        let half_bytes = half.bytes_mut().expect("bytes");
        for pixel in half_bytes.as_chunks_mut::<4>().0.iter_mut().step_by(3) {
            *pixel = [40, 120, 200, 90];
        }
        let tips = Tips::round(1.0);
        for (raster, blank) in [(&picture, false), (&half, false), (&clear, true)] {
            let backdrop = RasterBackdrop {
                raster,
                origin: [0, 0],
            };
            let ground = Ground::layer(&backdrop);
            let keys: Vec<TileKey> = (-1..=1).map(|x| TileKey { x, y: 0 }).collect();
            for (capped, smear, blur) in [
                (true, 0.0, 0.0),
                (true, 0.0, 0.4),
                (true, 0.6, 0.2),
                (false, 0.0, 0.2),
                (false, 0.6, 0.0),
            ] {
                let wet = Wet {
                    pickup: 0.8,
                    amount: 0.4,
                    stretch: 0.5,
                    blur,
                    density: 0.7,
                    smear,
                };
                let new = || WetCanvas::new(wet, [0.9, 0.2, 0.1]).capped(capped);
                let (mut less, mut all) = (new(), new());
                for key in &keys {
                    let at = all.load(ground, *key) as usize;
                    let tile = &mut all.bands[0].tiles[at];
                    let mut kept = vec![[0.0; 4]; AREA];
                    tile.row(0, &mut kept);
                    tile.pixels = kept.as_flattened().into();
                }
                for (from, to) in [(4.0, 60.0), (30.0, 90.0), (12.0, 40.0)] {
                    let run = dabs(from, to, 9.0);
                    less.stamp(&backdrop, &run, &tips, None);
                    all.stamp(&backdrop, &run, &tips, None);
                }
                assert_eq!(less.take_dirty(), all.take_dirty());
                for key in &keys {
                    let Some(tile) = less.tile(*key) else {
                        continue;
                    };
                    let whole = all.tile(*key).expect("loaded");
                    let bits = |i: usize, tile: &WetTile| tile.pixel(i).map(f32::to_bits);
                    for i in 0..AREA {
                        assert_eq!(bits(i, tile), bits(i, whole), "{key:?} {i}");
                    }
                    assert_eq!(tile.touched, whole.touched);
                    // And it does keep less.
                    assert_eq!(tile.pixels.is_empty(), capped && smear == 0.0);
                    if key.x == 0 {
                        assert_eq!(tile.base.is_empty(), blank || !capped);
                    }
                }
                let mut merged = [raster.clone(), raster.clone()];
                let [one, two] = &mut merged;
                let rects = less.merge(one, [0, 0], None, None, false);
                assert_eq!(rects, all.merge(two, [0, 0], None, None, false));
                assert_eq!(one.bytes(), two.bytes());
                assert_ne!(one.bytes(), raster.bytes(), "it painted");
            }
        }
    }

    #[test]
    fn scaled_standard_wet_edge_does_not_feed_back_into_pickup() {
        let layer = halves();
        let ground = RasterBackdrop {
            raster: &layer,
            origin: [0, 0],
        };
        let tips = Tips::round(1.0);
        let mut mixing = Mixing::new(0.8);
        mixing.load = 0.25;
        mixing.pull = 0.7;
        let mut plain = WetCanvas::new(Wet::new(mixing, 0.8), [0., 1., 0.]);
        let edge = WatercolorEdge {
            range: 2.0,
            opacity: 0.5,
            after_stroke: false,
            ..WatercolorEdge::default()
        };
        let mut edged = plain.clone().pooling(Some(edge), 0., None, true);
        for segment in [dabs(16., 30., 6.), dabs(31., 46., 6.)] {
            plain.stamp(&ground, &segment, &tips, None);
            edged.stamp(&ground, &segment, &tips, None);
            assert_ne!(
                edged.laid(&ground, 24, 16, None, None, false),
                plain.pixel(&ground, 24, 16)
            );
        }
        // The brush carried red into blue. The finish only changes what
        // the artist sees, leaving each following dab the same wet paint.
        assert!(red_at(&edged, &ground, 34) > 0.);
        for x in 8..54 {
            assert_eq!(edged.pixel(&ground, x, 16), plain.pixel(&ground, x, 16));
        }
    }

    #[test]
    fn pooling_keeps_hue_and_transparency_on_a_light_wash_across_tiles() {
        let paper = RasterTile2D::new(136, 48, PixelFormat::Rgba8).unwrap();
        let ground = RasterBackdrop {
            raster: &paper,
            origin: [0, 0],
        };
        let edge = WatercolorEdge {
            range: 8.0,
            opacity: 0.35,
            darkness: 0.9,
            blur: 1.0,
            after_stroke: true,
        };
        let ink = [0.25, 0.45, 0.85];
        let hue = |p: [f32; 4]| (p[1] - p[0]) / (p[2] - p[0]);
        let dab = crate::raster::Capsule::new(
            Disc::new([24.0, 24.0], 16.0, 1.0),
            Disc::new([112.0, 24.0], 16.0, 1.0),
            RoundTip::hard(1.0),
        );
        for capped in [true, false] {
            for strength in [0.0, 0.5, 1.0] {
                let mut paint = WetCanvas::new(Wet::new(Mixing::new(0.5), 0.08), ink)
                    .capped(capped)
                    .pooling(Some(edge), strength, None, false);
                paint.dab(&ground, &dab, [64.0, 24.0], 16.0, [1.0; 3]);
                let _ = paint.take_dirty();
                let sample = |paint: &WetCanvas, x, y| paint.laid(&ground, x, y, None, None, false);
                let original = paint.pixel(&ground, 64, 24);
                assert_eq!(sample(&paint, 64, 24), original);
                paint.finish();
                let center = sample(&paint, 64, 24);
                assert!((center[3] - 0.08 * (1.0 - 0.65 * strength)).abs() < 0.00001);
                if strength == 0.0 {
                    assert_eq!(center, original);
                    continue;
                }
                assert!(paint.take_dirty().contains(&TileKey::of_pixel(63, 24)));
                let rim = sample(&paint, 63, 8);
                // The tooth of the paper varies between neighbors. Compare
                // the same coordinates against one field across the join.
                let coverage: Vec<_> = (0..48)
                    .flat_map(|y| (0..136).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        paint
                            .tile(TileKey::of_pixel(x, y))
                            .map_or(0., |tile| tile.held[(y * TILE + x % TILE) as usize])
                    })
                    .collect();
                let mask = super::super::finish::rim(
                    &coverage,
                    [136, 0],
                    edge,
                    [0, 0],
                    super::super::finish::Rim::Pooling,
                    false,
                    1.0,
                );
                for x in 62..=65 {
                    let pool = paint.pooled_tile(TileKey::of_pixel(x, 8), false).unwrap();
                    let at = (8 + pool.pad) * pool.side + pool.pad + (x % TILE) as usize;
                    assert!((pool.mask[at] - mask[8 * 136 + x as usize]).abs() < 0.00001);
                }
                assert!(rim[3] > center[3] && rim[3] <= 0.081, "{rim:?}, {center:?}");
                assert!((hue(rim) - hue(original)).abs() < 0.0001);
                assert!(rim[0] / rim[2] < original[0] / original[2]);
                assert_eq!(sample(&paint, 63, 6), [0.0; 4]);
                assert_eq!(paint.laid(&ground, 63, 8, None, None, true), [0.0; 4]);
                assert_eq!(paint.pixel(&ground, 64, 24), original);
            }
        }
    }

    fn two_colors(amount: f32, load: SplitLoad) -> WetCanvas {
        let mut mixing = Mixing::new(0.95);
        mixing.load = amount;
        WetCanvas::new(Wet::new(mixing, 1.0), [1.0, 0.0, 0.0])
            .loaded(Some(load), [0.0, 0.0, 1.0])
            .capped(true)
    }

    #[test]
    fn split_load_follows_the_nib_and_can_feather_its_boundary() {
        let picture = RasterTile2D::new(48, 32, PixelFormat::Rgba8).unwrap();
        let ground = RasterBackdrop {
            raster: &picture,
            origin: [0, 0],
        };
        let dab = dabs(24.0, 24.0, 11.0)[0];
        let stamp = |dab, softness, angle| {
            let mut paint = two_colors(1.0, SplitLoad { softness, angle });
            paint.stamp(&ground, &[dab], &Tips::round(1.0), None);
            paint
        };
        let hard = stamp(dab, 0.0, 0.0);
        assert_eq!(hard.pixel(&ground, 24, 15), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(hard.pixel(&ground, 24, 16), [0.0, 0.0, 1.0, 1.0]);
        let soft = stamp(dab, 1.0, 0.0);
        let mid = soft.pixel(&ground, 24, 15);
        assert!((mid[0] - mid[2]).abs() < 0.1 && mid[3] > 0.99);
        let turn = stamp(
            Planned {
                turn: Turn::new(0.0, 1.0),
                ..dab
            },
            0.0,
            0.0,
        );
        let angle = stamp(dab, 0.0, 90.0);
        assert!(turn.pixel(&ground, 20, 16)[2] > 0.9);
        assert_eq!(turn.pixel(&ground, 28, 16), angle.pixel(&ground, 28, 16));
        let flipped = stamp(
            Planned {
                flip: [true, false],
                ..dab
            },
            0.0,
            90.0,
        );
        assert!(flipped.pixel(&ground, 20, 16)[0] > 0.9);
        let flat = stamp(Planned { aspect: 0.5, ..dab }, 0.5, 0.0);
        assert!(flat.pixel(&ground, 24, 13)[0] > 0.9);
        assert!(two_colors(0.0, SplitLoad::default()).secondary.is_none());
    }

    #[test]
    fn split_load_picks_up_wet_green_only_on_the_side_that_touches_it() {
        let mut picture = RasterTile2D::new(72, 32, PixelFormat::Rgba8).unwrap();
        for (i, pixel) in picture
            .bytes_mut()
            .unwrap()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            if i / 72 < 16 && (20..48).contains(&(i % 72)) {
                pixel.copy_from_slice(&[0, 255, 0, 255]);
            }
        }
        let ground = RasterBackdrop {
            raster: &picture,
            origin: [0, 0],
        };
        let mut paint = two_colors(
            0.18,
            SplitLoad {
                softness: 0.0,
                angle: 0.0,
            },
        );
        paint.stamp(&ground, &dabs(6.0, 62.0, 6.0), &Tips::round(1.0), None);
        let before = paint.pixel(&ground, 8, 13);
        let above = paint.pixel(&ground, 51, 13);
        let below = paint.pixel(&ground, 51, 18);
        assert!(before[0] > 0.95, "{before:?}");
        assert!(above[1] > 0.35 && above[2] < 0.01, "{above:?}");
        assert!(below[2] > 0.99 && below[1] < 0.01, "{below:?}");
    }

    #[test]
    fn split_load_previews_and_shared_dabs_match_the_committed_reservoirs() {
        let picture = halves();
        let ground = RasterBackdrop {
            raster: &picture,
            origin: [0, 0],
        };
        let tips = Tips::round(1.0);
        let shared = SharedTips {
            pictures: Arc::from([]),
            edge: 1.0,
            texture: None,
        };
        let pool = JobPool::new(2);
        let mut painted = two_colors(
            0.4,
            SplitLoad {
                softness: 0.4,
                angle: 17.0,
            },
        );
        painted.sharing(2);
        let dabs = [dabs(2.0, 2.0, 55.0)[0], dabs(39.0, 39.0, 55.0)[0]];
        painted.stamp(&ground, &dabs[..1], &tips, None);
        let before = painted.secondary.unwrap().reservoir;
        let mut expected = painted.clone();
        expected.stamp(&ground, &dabs[1..], &tips, None);
        painted.preview(&ground, &dabs[1..], &tips, None);
        let compare = |painted: &WetCanvas| {
            for y in -32..64 {
                for x in -4..80 {
                    assert_eq!(painted.pixel(&ground, x, y), expected.pixel(&ground, x, y));
                }
            }
        };
        compare(&painted);
        painted.clear_preview();
        assert_eq!(painted.secondary.unwrap().reservoir, before);
        painted
            .stamp_shared(&ground, &dabs[1..], &shared, &pool)
            .unwrap();
        compare(&painted);
        assert_eq!(
            painted.secondary.unwrap().reservoir,
            expected.secondary.unwrap().reservoir
        );
    }

    #[test]
    fn a_finger_tip_drags_the_color_it_lands_on_far_along_the_stroke() {
        let picture = halves();
        let backdrop = RasterBackdrop {
            raster: &picture,
            origin: [0, 0],
        };
        let tips = Tips::round(1.0);
        let mut finger = WetCanvas::new(blender("finger-tip").expect("a blender"), [0.0; 3]);
        finger.stamp(&backdrop, &dabs(16.0, 50.0, 5.0), &tips, None);
        let mut blend = WetCanvas::new(blender("blend").expect("a blender"), [0.0; 3]);
        blend.stamp(&backdrop, &dabs(16.0, 50.0, 5.0), &tips, None);
        // Well into the blue, the finger still carries red; the blend
        // tool has let go of it sooner.
        let (f, b) = (
            red_at(&finger, &backdrop, 44),
            red_at(&blend, &backdrop, 44),
        );
        assert!(f > 0.3, "{f}");
        assert!(f > b + 0.1, "{f} against {b}");
        // Nothing outside the stroke changed.
        assert_eq!(finger.pixel(&backdrop, 5, 2), [1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_finger_tip_drags_a_thin_line_along_and_lets_it_fade() {
        // A dark line one pixel wide, upright at x = 20, on white.
        let mut picture = RasterTile2D::new(96, 32, PixelFormat::Rgba8).expect("a raster");
        for (i, px) in picture
            .bytes_mut()
            .expect("bytes")
            .chunks_mut(4)
            .enumerate()
        {
            px.copy_from_slice(if i % 96 == 20 {
                &[0, 0, 0, 255]
            } else {
                &[255, 255, 255, 255]
            });
        }
        let backdrop = RasterBackdrop {
            raster: &picture,
            origin: [0, 0],
        };
        let mut finger = WetCanvas::new(blender("finger-tip").expect("a blender"), [1.0; 3]);
        finger.stamp(&backdrop, &dabs(14.0, 80.0, 5.0), &Tips::round(1.0), None);
        let gray = |x: i32| finger.pixel(&backdrop, x, 16)[0];
        // The line is pushed right and spread out behind the finger: the
        // place it was is lighter, and the dark it lost lies further on,
        // the darkness kept (within what the softening between pixels
        // loses), fading out well before the stroke ends.
        assert!(gray(20) > 0.9, "{}", gray(20));
        let lost: f32 = (10..90).map(|x| 1.0 - gray(x)).sum();
        assert!(lost > 0.8 && lost < 1.2, "{lost}");
        let ahead: f32 = (24..90).map(|x| 1.0 - gray(x)).sum();
        assert!(ahead > 0.6, "{ahead}");
        assert!(gray(88) > 0.999, "{}", gray(88));
        // Off the stroke's path the line is untouched.
        assert_eq!(finger.pixel(&backdrop, 20, 2), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_wet_preview_continues_the_reservoir_then_releases_its_tiles() {
        let picture = halves();
        let backdrop = RasterBackdrop {
            raster: &picture,
            origin: [0, 0],
        };
        let tips = Tips::round(1.0);
        for capped in [false, true] {
            let wet = Wet {
                pickup: 0.9,
                amount: 0.5,
                stretch: 0.4,
                blur: 0.15,
                density: 0.7,
                smear: 0.2,
            };
            let mut stroke = WetCanvas::new(wet, [0.0, 1.0, 0.0]).capped(capped);
            stroke.sharing(3);
            stroke.stamp(&backdrop, &dabs(14.0, 32.0, 5.0), &tips, None);
            let old_bounds = stroke.bounds();
            let _ = stroke.take_dirty();
            let before = stroke.clone();
            let mut expected = stroke.clone();
            let tail = dabs(33.0, 76.0, 5.0);
            expected.stamp(&backdrop, &tail, &tips, None);
            stroke.preview(&backdrop, &tail, &tips, None);
            let dirty = stroke.take_dirty();
            assert_eq!(dirty, expected.take_dirty());
            assert_eq!(stroke.bounds(), expected.bounds());
            assert_ne!(old_bounds, stroke.bounds());
            for x in 0..90 {
                assert_eq!(
                    stroke.pixel(&backdrop, x, 16),
                    expected.pixel(&backdrop, x, 16)
                );
            }
            stroke.clear_preview();
            assert_eq!(stroke.take_dirty(), dirty);
            assert_eq!(stroke.bounds(), old_bounds);
            assert_eq!(stroke.reservoir, before.reservoir);
            assert_eq!(stroke.last_at, before.last_at);
            for x in 0..90 {
                assert_eq!(
                    stroke.pixel(&backdrop, x, 16),
                    before.pixel(&backdrop, x, 16)
                );
            }
        }
    }

    #[test]
    fn amount_of_paint_lays_the_brush_color_and_density_how_fully() {
        let picture = halves();
        let backdrop = RasterBackdrop {
            raster: &picture,
            origin: [0, 0],
        };
        let tips = Tips::round(1.0);
        let paint = |amount: f32, density: f32, from: f32, to: f32| {
            let wet = Wet {
                pickup: 1.0,
                amount,
                stretch: 0.0,
                blur: 0.0,
                density,
                smear: 0.0,
            };
            let mut canvas = WetCanvas::new(wet, [0.0, 1.0, 0.0]);
            canvas.stamp(&backdrop, &dabs(from, to, 6.0), &tips, None);
            canvas.pixel(&backdrop, to as i32, 16)
        };
        let full = paint(1.0, 1.0, 8.0, 20.0);
        assert!(full[1] > 0.95 && full[0] < 0.05, "{full:?}");
        // A brush lands full of its own paint (0.0.8: it no longer lands
        // holding what is under it), mixed on the spot with the wet paint
        // it touches as a loaded brush is: by its pickup (all of it
        // here), at most half and half.
        let landing = paint(0.5, 1.0, 8.0, 8.0);
        assert!(
            landing[1] >= 0.45 && landing[0] > 0.05 && landing[0] <= 0.55,
            "{landing:?}"
        );
        // From the next dab on, half paint lays the brush's color and
        // what it picked up and met together: a second dab in the same
        // place picks up the red under the first dab's rim, and lays a
        // mix of red and green.
        let half = paint(0.5, 1.0, 8.0, 9.0);
        assert!(
            half[0] > 0.05 && half[1] > 0.3 && half[1] < 0.95,
            "{half:?}"
        );
        let thin = paint(1.0, 0.3, 8.0, 8.0);
        assert!(thin[0] > full[0] + 0.2, "{thin:?}");
    }

    #[test]
    fn a_loaded_brush_carries_paint_it_only_touched_on_landing() {
        struct Edge;
        impl Backdrop for Edge {
            fn pixel(&self, x: i32, _: i32) -> [f32; 4] {
                if x < 16 {
                    [0.0, 0.0, 0.0, 1.0]
                } else {
                    [0.0; 4]
                }
            }
        }
        let mut oil = Mixing::new(0.6);
        oil.load = 0.8;
        oil.pull = 0.5;
        let mut canvas = WetCanvas::new(Wet::new(oil, 1.0), [1.0; 3]).capped(true);
        let tips = Tips::round(1.0);
        // The first dab alone touches black. It lays the fresh white
        // mixed on contact. The second lands entirely on clear pixels.
        canvas.stamp(&Edge, &dabs(9.0, 9.0, 6.0), &tips, None);
        let landing = red_at(&canvas, &Edge, 9);
        assert!((0.72..0.78).contains(&landing), "{landing}");
        canvas.stamp(&Edge, &dabs(23.0, 23.0, 6.0), &tips, None);
        let carried = canvas.pixel(&Edge, 23, 16);
        assert!(carried[3] > 0.99, "{carried:?}");
        assert!((landing..0.95).contains(&carried[0]), "{carried:?}");
    }

    /// A brush whose own paint is capped lays it as strongly as its
    /// strongest dab, however close its dabs fall: thin paint stays
    /// thin along the stroke. Uncapped, the same dabs stack to cover.
    #[test]
    fn a_capped_stroke_lays_thin_paint_once_however_close_its_dabs() {
        let clear = RasterTile2D::new(64, 32, PixelFormat::Rgba8).expect("a raster");
        let backdrop = RasterBackdrop {
            raster: &clear,
            origin: [0, 0],
        };
        let tips = Tips::round(1.0);
        let alpha = |capped: bool| {
            let wet = Wet {
                pickup: 0.6,
                amount: 1.0,
                stretch: 0.0,
                blur: 0.0,
                density: 0.3,
                smear: 0.0,
            };
            let mut canvas = WetCanvas::new(wet, [0.0; 3]).capped(capped);
            canvas.stamp(&backdrop, &dabs(8.0, 40.0, 6.0), &tips, None);
            canvas.pixel(&backdrop, 24, 16)[3]
        };
        let once = alpha(true);
        assert!((once - 0.3).abs() < 0.02, "{once}");
        assert!(alpha(false) > 0.9, "stacked: {}", alpha(false));
    }

    /// A brush with paint of its own finds nothing to take up on a clear
    /// layer: it does not thin as it goes. A blend tool does drag the
    /// clearness along.
    #[test]
    fn a_loaded_brush_does_not_pick_up_clearness() {
        let clear = RasterTile2D::new(64, 32, PixelFormat::Rgba8).expect("a raster");
        let backdrop = RasterBackdrop {
            raster: &clear,
            origin: [0, 0],
        };
        let tips = Tips::round(1.0);
        let wet = Wet {
            pickup: 0.8,
            amount: 0.6,
            stretch: 0.0,
            blur: 0.0,
            density: 1.0,
            smear: 0.0,
        };
        let mut canvas = WetCanvas::new(wet, [0.0, 0.0, 1.0]).capped(true);
        canvas.stamp(&backdrop, &dabs(8.0, 40.0, 6.0), &tips, None);
        for x in [8, 24, 40] {
            let p = canvas.pixel(&backdrop, x, 16);
            assert!(p[3] > 0.99 && p[2] > 0.99, "at {x}: {p:?}");
        }
    }

    /// A paper laid on a mixing stroke as a whole holds the paint back
    /// from its valleys however many dabs pass over them.
    #[test]
    fn a_wet_strokes_paper_holds_paint_back_from_its_valleys() {
        let clear = RasterTile2D::new(64, 32, PixelFormat::Rgba8).expect("a raster");
        let backdrop = RasterBackdrop {
            raster: &clear,
            origin: [0, 0],
        };
        // Columns alternate between a high spot and a valley.
        let texels: Vec<f32> = (0..16 * 16)
            .map(|i| if (i % 16) % 2 == 0 { 1.0 } else { 0.0 })
            .collect();
        let paper = crate::texture::Paper::from_texels(16, 16, &texels).expect("a paper");
        let texture = Texture::new(
            &paper,
            crate::texture::TextureSettings {
                mode: crate::texture::TextureMode::Subtract,
                ..crate::texture::TextureSettings::default()
            },
        );
        let wet = Wet {
            pickup: 0.5,
            amount: 1.0,
            stretch: 0.0,
            blur: 0.0,
            density: 1.0,
            smear: 0.0,
        };
        let mut canvas = WetCanvas::new(wet, [0.0; 3]);
        canvas.stamp(&backdrop, &dabs(8.0, 40.0, 6.0), &Tips::round(1.0), None);
        let high = canvas.laid(&backdrop, 24, 16, None, Some(&texture), false);
        let valley = canvas.laid(&backdrop, 25, 16, None, Some(&texture), false);
        assert!(high[3] > 0.95, "{high:?}");
        assert!(valley[3] < 0.05, "{valley:?}");
        let mut picture = clear.clone();
        canvas
            .merge(&mut picture, [0, 0], None, Some(&texture), false)
            .expect("laid");
        let bytes = picture.bytes().expect("bytes");
        let alpha = |x: usize| bytes[(16 * 64 + x) * 4 + 3];
        assert!(alpha(24) > 240 && alpha(25) < 13);
    }

    #[test]
    fn blur_softens_a_hard_edge_and_moves_nothing_else() {
        let picture = halves();
        let backdrop = RasterBackdrop {
            raster: &picture,
            origin: [0, 0],
        };
        let mut canvas = WetCanvas::new(blender("blur").expect("a blender"), [0.0; 3]);
        canvas.stamp(&backdrop, &dabs(26.0, 38.0, 8.0), &Tips::round(1.0), None);
        let left = canvas.pixel(&backdrop, 31, 16);
        let right = canvas.pixel(&backdrop, 32, 16);
        assert!(left[2] > 0.15 && right[0] > 0.15, "{left:?} {right:?}");
        let far = canvas.pixel(&backdrop, 20, 16);
        assert!(far[0] > 0.95, "{far:?}");
    }

    #[test]
    fn a_merge_replaces_only_the_pixels_the_stroke_touched() {
        let mut picture = halves();
        let snapshot = picture.clone();
        let backdrop = RasterBackdrop {
            raster: &snapshot,
            origin: [0, 0],
        };
        let mut canvas = WetCanvas::new(blender("blend").expect("a blender"), [0.0; 3]);
        canvas.stamp(&backdrop, &dabs(28.0, 36.0, 4.0), &Tips::round(1.0), None);
        let changed = canvas
            .merge(&mut picture, [0, 0], None, None, false)
            .expect("merged");
        assert_eq!(changed.len(), 1);
        let r = changed[0];
        assert!(r.x0 >= 23 && r.x1 <= 42, "{r:?}");
        let bytes = picture.bytes().expect("bytes");
        assert_eq!(bytes[..4], [255, 0, 0, 255]);
        let live = canvas.pixel(&backdrop, 32, 16);
        let i = (16 * 64 + 32) * 4;
        assert!((f32::from(bytes[i]) / 255.0 - live[0]).abs() < 0.01);
        let _ = RoundTip::default();
    }

    #[test]
    fn every_blender_has_a_name_and_lays_none_of_its_own_paint() {
        for (name, wet) in BLENDERS {
            assert_eq!(blender(name), Some(*wet));
            assert_eq!(wet.amount, 0.0, "{name}");
        }
        assert_eq!(blender("copy-stamp"), None);
    }
}
