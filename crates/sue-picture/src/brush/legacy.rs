//! The brush engine.
//!
//! A stroke goes through a few stages so lines come out clean without the
//! brush feeling slow:
//!
//! 1. **Stabilization** ([`Stabilizer`]): the brush follows the pointer
//!    through a time-based smoothing filter. With *adjust by speed* the
//!    filter loosens as the pen moves faster, so slow careful lines lose
//!    their tremor while quick flicks stay snappy.
//! 2. **Painting while drawing**: pen-like tips (no build-up) are painted as
//!    a continuous tapered capsule between consecutive samples, not as
//!    stamps, so there are no gaps, ridges or beads however fast the pen
//!    moves; every pixel's coverage comes from its exact distance to the
//!    path, so edges are sub-pixel smooth. Airbrushes and mixing brushes
//!    stamp dabs at a tight spacing instead, because their dabs add up.
//! 3. **Starting and ending**: the line grows from a point over its first
//!    pixels and, once the pen lifts, thins to a point over its last ones.
//! 4. **Finishing on lift** ([`Stroke::end`]): the hooks a pen leaves when it
//!    touches down or lifts are trimmed; *post correction* resamples the
//!    path and smooths it into a clean curve while keeping deliberate sharp
//!    corners; a quick *flick* carries the line on along the pen's momentum
//!    into a fine point. The stroke is then painted again from its
//!    corrected path.
//!
//! A stroke never stacks on itself: each touched 64-pixel tile keeps its
//! pixels from before the stroke and a coverage mask, and every pixel is
//! recomputed from those two. A pen at 50% opacity stays at 50% where the
//! stroke crosses itself, and painting the stroke again from its corrected
//! path starts from the untouched pixels. When the stroke ends, the kept
//! tiles and their new pixels become one [`RasterEdit`] for the undo
//! history (backbone rule 2).

use std::collections::BTreeMap;

use sue_core::txn::{RasterEdit, RasterPatch};
use sue_core::{EntityId, RasterTile2D};
use sue_model::Response;

use crate::select::Selection;

/// Side of an undo tile, in pixels.
pub const TILE: u32 = 64;

/// How soft the edge of a hard brush is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AntiAlias {
    /// Hard pixels.
    None,
    /// A thin soft edge.
    #[default]
    Weak,
    /// A medium soft edge.
    Medium,
    /// A wide soft edge.
    Strong,
}

impl AntiAlias {
    /// Every level, weakest first.
    pub const ALL: [Self; 4] = [Self::None, Self::Weak, Self::Medium, Self::Strong];

    /// Width of the soft edge, in pixels.
    #[must_use]
    pub const fn edge(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Weak => 0.9,
            Self::Medium => 1.5,
            Self::Strong => 2.5,
        }
    }

    /// What people read.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::None => tr!("none"),
            Self::Weak => tr!("weak"),
            Self::Medium => tr!("medium"),
            Self::Strong => tr!("strong"),
        }
    }
}

/// How the pen changes one setting along a stroke, as Clip Studio Paint's
/// dynamics do: each input that is on scales the setting between its
/// minimum and full through its curve, and the inputs multiply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dynamics {
    /// Pen pressure changes it.
    pub pressure: bool,
    /// The share left at the lightest pressure, 0 to 1.
    pub pressure_min: f32,
    /// How pressure becomes the amount.
    pub pressure_curve: Response,
    /// The pen's speed changes it.
    pub velocity: bool,
    /// The share left when the pen is still, 0 to 1.
    pub velocity_min: f32,
    /// How speed (still to fast) becomes the amount.
    pub velocity_curve: Response,
    /// How far the pen leans changes it (Clip Studio Paint's Tilt).
    pub tilt: bool,
    /// The share left with the pen upright (or a mouse, which has no
    /// tilt), 0 to 1.
    pub tilt_min: f32,
    /// How the lean (upright to flat) becomes the amount.
    pub tilt_curve: Response,
    /// Chance changes it along the stroke.
    pub random: bool,
    /// The least share chance leaves, 0 to 1.
    pub random_min: f32,
}

impl Default for Dynamics {
    fn default() -> Self {
        Self::NONE
    }
}

impl Dynamics {
    /// Nothing changes the setting.
    pub const NONE: Self = Self {
        pressure: false,
        pressure_min: 0.0,
        pressure_curve: Response::LINEAR,
        velocity: false,
        velocity_min: 0.0,
        velocity_curve: Response::LINEAR,
        tilt: false,
        tilt_min: 0.0,
        tilt_curve: Response::LINEAR,
        random: false,
        random_min: 0.0,
    };

    /// Pen pressure changes the setting, down to `min` of it.
    #[must_use]
    pub const fn pressure(min: f32) -> Self {
        Self {
            pressure: true,
            pressure_min: min,
            ..Self::NONE
        }
    }

    /// `true` if any input is on.
    #[must_use]
    pub const fn any(&self) -> bool {
        self.pressure || self.velocity || self.tilt || self.random
    }

    /// The share of the setting at `pressure`, `speed`, `tilt` (the pen's
    /// lean, 0 upright to 1 flat) and `chance` (each 0 to 1).
    #[must_use]
    pub fn factor(&self, pressure: f32, speed: f32, tilt: f32, chance: f32) -> f32 {
        let scale = |on: bool, min: f32, amount: f32| {
            if on {
                let min = min.clamp(0.0, 1.0);
                min + (1.0 - min) * amount.clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        scale(
            self.pressure,
            self.pressure_min,
            self.pressure_curve.eval(pressure),
        ) * scale(
            self.velocity,
            self.velocity_min,
            self.velocity_curve.eval(speed),
        ) * scale(self.tilt, self.tilt_min, self.tilt_curve.eval(tilt))
            * scale(self.random, self.random_min, chance)
    }
}

/// How a stroke's starting and ending are measured (Clip Studio Paint's
/// How to specify).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaperMode {
    /// Starting and ending in pixels.
    #[default]
    Length,
    /// Starting and ending as percentages of the whole stroke.
    Percent,
    /// The stroke fades out by the ending length from where it began.
    Fade,
}

impl TaperMode {
    /// Every mode, as the menu lists them.
    pub const ALL: [Self; 3] = [Self::Length, Self::Percent, Self::Fade];

    /// What people read.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Length => tr!("specify-length"),
            Self::Percent => tr!("by-percentage"),
            Self::Fade => tr!("fade"),
        }
    }
}

/// Color jitter: how far the paint's color wanders (Clip Studio Paint's
/// Color Jitter). Amounts are 0 to 1: hue as a share of half the color
/// wheel, saturation and luminosity as shares of their range, and how far
/// toward the sub color.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Jitter {
    /// Change brush tip color: every dab differs (brushes that stamp).
    pub tip: bool,
    /// Hue for each dab.
    pub hue: f32,
    /// Saturation for each dab.
    pub saturation: f32,
    /// Luminosity for each dab.
    pub value: f32,
    /// Blend with sub color for each dab.
    pub sub: f32,
    /// Randomize per stroke: the whole stroke differs.
    pub stroke: bool,
    /// Hue for each stroke.
    pub stroke_hue: f32,
    /// Saturation for each stroke.
    pub stroke_saturation: f32,
    /// Luminosity for each stroke.
    pub stroke_value: f32,
}

/// `color` moved by up to `amounts` (hue, saturation, luminosity, toward
/// `sub`) with the four chances in `chance` (0 to 1).
fn jittered(color: [f32; 3], sub: [f32; 3], amounts: [f32; 4], chance: [f32; 4]) -> [f32; 3] {
    let spread = |amount: f32, chance: f32| (chance * 2.0 - 1.0) * amount.clamp(0.0, 1.0);
    let mut hsv = crate::color::Hsv::from_rgb(color);
    hsv.h = (hsv.h + spread(amounts[0], chance[0]) * 180.0).rem_euclid(360.0);
    hsv.s = (hsv.s + spread(amounts[1], chance[1])).clamp(0.0, 1.0);
    hsv.v = (hsv.v + spread(amounts[2], chance[2])).clamp(0.0, 1.0);
    let rgb = hsv.to_rgb();
    let toward = chance[3] * amounts[3].clamp(0.0, 1.0);
    [0, 1, 2].map(|i| rgb[i] + (sub[i] - rgb[i]) * toward)
}

/// An affine map of layer pixels, `[a, b, c, d, tx, ty]`: a point goes to
/// `(a x + b y + tx, c x + d y + ty)`. A stroke paints once through each of
/// its copies (symmetry rulers).
pub type Copy2D = [f32; 6];

/// Leaves points where they are.
pub const SAME: Copy2D = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `point` through `copy`.
#[must_use]
pub fn copied(copy: &Copy2D, [x, y]: [f32; 2]) -> [f32; 2] {
    [
        copy[0] * x + copy[1] * y + copy[4],
        copy[2] * x + copy[3] * y + copy[5],
    ]
}

/// The copies of a symmetry ruler through `center` along `angle`
/// (radians): `lines` turns around the center and, with `mirror`, each
/// one's reflection across the ruler too (`lines` 1 with `mirror` is a
/// left and right mirror).
#[must_use]
pub fn symmetry(center: [f32; 2], angle: f32, lines: u32, mirror: bool) -> Vec<Copy2D> {
    let lines = lines.clamp(1, 32);
    let mut out = Vec::new();
    for turn in 0..lines {
        let theta = turn as f32 * std::f32::consts::TAU / lines as f32;
        let (sin, cos) = theta.sin_cos();
        let rotation = [cos, -sin, sin, cos];
        let mut kinds = vec![rotation];
        if mirror {
            // A reflection across the ruler's line, then the turn.
            let (s2, c2) = (2.0 * angle).sin_cos();
            let reflect = [c2, s2, s2, -c2];
            kinds.push([
                rotation[0] * reflect[0] + rotation[1] * reflect[2],
                rotation[0] * reflect[1] + rotation[1] * reflect[3],
                rotation[2] * reflect[0] + rotation[3] * reflect[2],
                rotation[2] * reflect[1] + rotation[3] * reflect[3],
            ]);
        }
        for [a, b, c, d] in kinds {
            // About the center: p' = M (p - center) + center.
            out.push([
                a,
                b,
                c,
                d,
                center[0] - (a * center[0] + b * center[1]),
                center[1] - (c * center[0] + d * center[1]),
            ]);
        }
    }
    out
}

/// A steady chance from 0 to 1 for `seed` and `salt`.
fn noise(seed: u32, salt: u32) -> f32 {
    let mut h = seed ^ salt.wrapping_mul(0x9E37_79B1);
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65_535.0
}

/// The shape and behavior of a brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
    /// Diameter in pixels.
    pub size: f32,
    /// 0 to 1.
    pub opacity: f32,
    /// 1 is a hard disc; lower values fade toward the rim.
    pub hardness: f32,
    /// Edge softness of hard tips.
    pub aa: AntiAlias,
    /// Distance between dabs of dabbed brushes, as a fraction of the size.
    pub spacing: f32,
    /// Dabs add up (airbrush) instead of reaching the opacity at most (pen).
    pub build_up: bool,
    /// Strength of one dab when building up, 0 to 1.
    pub flow: f32,
    /// Paper grain that breaks up the stroke (pencils), 0 to 1.
    pub grain: f32,
    /// What changes the size along a stroke (Brush Size Dynamics).
    pub size_by: Dynamics,
    /// What changes the opacity along a stroke (Opacity Dynamics).
    pub opacity_by: Dynamics,
    /// The size is measured on the screen, so the brush looks the same at
    /// any zoom (Specify by size on screen).
    pub screen_size: bool,
    /// The line never gets thinner than a pixel, even at the lightest
    /// pressure (At least 1 pixel).
    pub at_least_one: bool,
    /// Removes pixels instead of painting them.
    pub eraser: bool,
    /// Length over which a stroke grows from a point to full size, in
    /// pixels.
    pub taper_start: f32,
    /// Length over which a stroke thins to a point at its end, in pixels
    /// (a percentage of the stroke `By percentage`, and the length it fades
    /// out by with `Fade`).
    pub taper_end: f32,
    /// How the starting and ending are measured.
    pub taper_mode: TaperMode,
    /// The starting and ending thin the brush.
    pub taper_size: bool,
    /// The starting and ending fade the paint.
    pub taper_opacity: bool,
    /// Quicker strokes get longer starts and ends (Starting and ending by
    /// speed).
    pub taper_by_speed: bool,
    /// How far the color wanders.
    pub jitter: Jitter,
    /// How much of the color under the brush it picks up and drags along,
    /// 0 to 1 (painting brushes).
    pub mix: f32,
    /// A picture's shape for each dab (see [`register_shape`]), or 0 for
    /// the round tip.
    pub shape: u32,
    /// Each dab turns with the line (Clip Studio Paint's direction of the
    /// line), so a chain or a lace runs along the stroke.
    pub follow: bool,
    /// Point every dab toward the side the pen is tilted to, the way Clip
    /// Studio Paint's tilt direction works, so a chisel or flat nib keeps
    /// the angle of the hand. When there is no usable tilt (the pen is held
    /// close to vertical, or the tablet sends none) the dab falls back to
    /// the line's direction if [`Tip::follow`] is on, and to no turn if not.
    pub follow_tilt: bool,
    /// A fixed extra turn for every dab, in degrees, on top of whatever
    /// direction the dab already takes from the line or the pen.
    pub angle: f32,
    /// How far dabs fall from the line, in brush sizes, at random (spray
    /// and decorations).
    pub scatter: f32,
    /// How much smaller a dab may be, at random, 0 to 1.
    pub size_jitter: f32,
    /// How far a dab may turn, at random, 0 (none) to 1 (all the way).
    pub turn_jitter: f32,
    /// The shape is laid along the stroke as a ribbon (Clip Studio Paint's
    /// ribbon decorations): stretched round every bend, one shape every
    /// `spacing` of the brush's size, instead of stamped in dabs.
    pub ribbon: bool,
    /// A picture tip with colors paints them instead of the brush's color
    /// (Clip Studio Paint's colored brush tips).
    pub keep_colors: bool,
    /// How many pictures the tip has: the shapes numbered from `shape` on,
    /// one picked at random for each dab (more than 1 for a brush tip of
    /// several pictures).
    pub shape_count: u32,
}

/// A brush tip's shape made from a picture: how much each spot of a
/// square covers, 0 to 1 (Edit, Create Brush Tip from Image).
#[derive(Debug, PartialEq)]
pub struct TipShape {
    /// What people read.
    pub name: String,
    /// The square's side in samples.
    pub side: u32,
    /// How many squares it is long: 1 for a stamp, more for a band whose
    /// repeat is longer than it is high.
    pub long: u32,
    /// `side * long * side` coverages, row by row.
    pub cover: Vec<f32>,
    /// Its own colors on a transparent background, straight sRGB 0 to 1,
    /// one for each coverage. The legacy renderer uses this field.
    pub colors: Option<Vec<[f32; 3]>>,
    /// Straight RGBA8 for a chromatic image on an opaque background.
    /// Only a new brush set to keep its colors reads this. Old strokes,
    /// plain stamp presets and papers keep the darkness mask in `cover`.
    /// Alpha includes the empty margins when a tip is not square.
    pub opaque_rgba: Option<Vec<[u8; 4]>>,
}

impl TipShape {
    /// How many samples a row has.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.side * self.long
    }

    /// The shape from straight RGBA8 `pixels`: dark paint on an opaque
    /// picture, or the alpha of one with transparency, centered in a
    /// square at most 128 samples a side.
    #[must_use]
    pub fn from_rgba(name: &str, pixels: &[u8], width: u32, height: u32) -> Option<Self> {
        Self::sampled(name, pixels, width, height, 128)
    }

    /// Keep the detail in a downloaded tip, including every sample of a
    /// 300 px material preview. Large tips are bounded because all loaded
    /// shapes remain resident while Sue runs. Existing registered papers
    /// keep their 128 sample conversion and hence their original hashes.
    #[must_use]
    pub fn from_imported_rgba(name: &str, pixels: &[u8], width: u32, height: u32) -> Option<Self> {
        Self::sampled(name, pixels, width, height, 320)
    }

    fn sampled(name: &str, pixels: &[u8], width: u32, height: u32, limit: u32) -> Option<Self> {
        if width == 0
            || height == 0
            || pixels.len() != width.checked_mul(height)?.checked_mul(4)? as usize
        {
            return None;
        }
        let clear = pixels.chunks(4).any(|pixel| pixel[3] < 250);
        let value = |pixel: &[u8]| {
            let alpha = f32::from(pixel[3]) / 255.0;
            if clear {
                alpha
            } else {
                let luma = (0.299 * f32::from(pixel[0])
                    + 0.587 * f32::from(pixel[1])
                    + 0.114 * f32::from(pixel[2]))
                    / 255.0;
                1.0 - luma
            }
        };
        let longest = width.max(height);
        let side = longest.min(limit);
        let scale = longest as f32 / side as f32;
        let (left, top) = (
            (longest - width) as f32 / 2.0,
            (longest - height) as f32 / 2.0,
        );
        let mut cover = vec![0.0; (side * side) as usize];
        // Keep grayscale masks as masks even if an RGBA file advertises
        // itself as a color brush. Opaque pictures need their own alpha,
        // since their usual coverage is darkness, including zero for white.
        let colored = pixels.as_chunks::<4>().0.iter().any(|pixel| {
            pixel[3] > 32
                && pixel[..3].iter().max().unwrap_or(&0) - pixel[..3].iter().min().unwrap_or(&0)
                    > 24
        });
        let mut colors = (colored && clear).then(|| vec![[0.0_f32; 3]; cover.len()]);
        let mut opaque_rgba = (colored && !clear).then(|| vec![[0_u8; 4]; cover.len()]);
        for y in 0..side {
            for x in 0..side {
                // The average over the square each sample stands for.
                let (x0, y0) = (x as f32 * scale - left, y as f32 * scale - top);
                let mut tint = [0.0_f32; 4];
                let (mut sum, mut count) = (0.0, 0.0);
                let steps = scale.ceil().max(1.0) as u32;
                for sy in 0..steps {
                    for sx in 0..steps {
                        let px = (x0 + (sx as f32 + 0.5) * scale / steps as f32).floor();
                        let py = (y0 + (sy as f32 + 0.5) * scale / steps as f32).floor();
                        count += 1.0;
                        if px >= 0.0 && py >= 0.0 && (px as u32) < width && (py as u32) < height {
                            let at = ((py as u32 * width + px as u32) * 4) as usize;
                            let pixel = &pixels[at..at + 4];
                            sum += value(pixel);
                            let alpha = f32::from(pixel[3]) / 255.0;
                            for channel in 0..3 {
                                tint[channel] += f32::from(pixel[channel]) / 255.0 * alpha;
                            }
                            tint[3] += alpha;
                        }
                    }
                }
                let at = (y * side + x) as usize;
                cover[at] = sum / count;
                if let Some(colors) = colors.as_mut() {
                    let weight = tint[3].max(1e-6);
                    colors[at] = [tint[0] / weight, tint[1] / weight, tint[2] / weight];
                } else if let Some(rgba) = opaque_rgba.as_mut() {
                    let weight = tint[3].max(1e-6);
                    rgba[at] = [
                        tint[0] / weight,
                        tint[1] / weight,
                        tint[2] / weight,
                        tint[3] / count,
                    ]
                    .map(|c| (c * 255.0).round() as u8);
                }
            }
        }
        Some(Self {
            name: name.to_owned(),
            side,
            long: 1,
            cover,
            colors,
            opaque_rgba,
        })
    }

    /// Its own color at `(u, v)`, each -1 to 1 across the tip (the nearest
    /// sample), or `None` for a shape without colors.
    #[must_use]
    pub fn color_at(&self, u: f32, v: f32) -> Option<[f32; 3]> {
        let colors = self.colors.as_ref()?;
        let (width, side) = (self.width() as f32, self.side as f32);
        let x = ((u + 1.0) * 0.5 * width).clamp(0.0, width - 1.0) as usize;
        let y = ((v + 1.0) * 0.5 * side).clamp(0.0, side - 1.0) as usize;
        colors.get(y * self.width() as usize + x).copied()
    }

    /// Its coverage at `(u, v)`, each -1 to 1 across the tip, bilinear.
    #[must_use]
    pub fn at(&self, u: f32, v: f32) -> f32 {
        if u.abs() > 1.0 || v.abs() > 1.0 {
            return 0.0;
        }
        let (width, side) = (self.width() as f32, self.side as f32);
        let x = ((u + 1.0) * 0.5 * width - 0.5).clamp(0.0, width - 1.0);
        let y = ((v + 1.0) * 0.5 * side - 0.5).clamp(0.0, side - 1.0);
        let (x0, y0) = (x.floor() as u32, y.floor() as u32);
        let (x1, y1) = ((x0 + 1).min(self.width() - 1), (y0 + 1).min(self.side - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let get = |x: u32, y: u32| self.cover[(y * self.width() + x) as usize];
        let top = get(x0, y0) + (get(x1, y0) - get(x0, y0)) * fx;
        let bottom = get(x0, y1) + (get(x1, y1) - get(x0, y1)) * fx;
        top + (bottom - top) * fy
    }
}

/// A shape in the registry, drawn when it is first asked for.
struct Known {
    name: String,
    shape: std::sync::LazyLock<std::sync::Arc<TipShape>, DrawShape>,
}

type DrawShape = Box<dyn FnOnce() -> std::sync::Arc<TipShape> + Send>;

impl Known {
    fn new(name: &str, draw: DrawShape) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            name: name.to_owned(),
            shape: std::sync::LazyLock::new(draw),
        })
    }

    fn drawn(shape: std::sync::Arc<TipShape>) -> std::sync::Arc<Self> {
        let name = shape.name.clone();
        Self::new(&name, Box::new(move || shape))
    }
}

type Shapes = std::sync::RwLock<Vec<std::sync::Arc<Known>>>;

fn shapes_lock() -> &'static Shapes {
    static SHAPES: std::sync::OnceLock<Shapes> = std::sync::OnceLock::new();
    SHAPES.get_or_init(|| std::sync::RwLock::new(Vec::new()))
}

/// Makes `shape` a brush tip shape (a same-named one is replaced) and
/// returns its number for [`Tip::shape`].
pub fn register_shape(shape: TipShape) -> u32 {
    register_known(vec![Known::drawn(std::sync::Arc::new(shape))])[0]
}

/// As [`register_shape`] for shapes that take a while to draw: each is
/// known by its name at once and drawn when a brush first asks for it.
/// New ones get numbers that follow each other.
pub(crate) fn register_shapes_later<Draw: FnOnce() -> TipShape + Send + 'static>(
    shapes: impl IntoIterator<Item = (&'static str, Draw)>,
) -> Vec<u32> {
    register_known(
        shapes
            .into_iter()
            .map(|(name, draw)| Known::new(name, Box::new(move || std::sync::Arc::new(draw()))))
            .collect(),
    )
}

fn register_known(incoming: Vec<std::sync::Arc<Known>>) -> Vec<u32> {
    let mut shapes = shapes_lock()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    incoming
        .into_iter()
        .map(|shape| {
            if let Some(index) = shapes.iter().position(|known| known.name == shape.name) {
                shapes[index] = shape;
                return index as u32 + 1;
            }
            shapes.push(shape);
            shapes.len() as u32
        })
        .collect()
}

/// The brush tip shape numbered `id`.
#[must_use]
pub fn shape(id: u32) -> Option<std::sync::Arc<TipShape>> {
    let index = id.checked_sub(1)? as usize;
    let known = shapes_lock()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(index)
        .cloned()?;
    // Drawn, if it still has to be, with the registry free for others.
    Some(std::sync::Arc::clone(&known.shape))
}

/// Check the entire batch, commit its backing store, then publish new
/// tips together. The callbacks must not access the shape registry.
///
/// # Errors
/// Returns a name conflict or a failed commit without registering tips.
pub fn install_shapes_after<E>(
    incoming: &[std::sync::Arc<TipShape>],
    conflict: impl Fn(&str) -> E,
    commit: impl FnOnce() -> Result<(), E>,
) -> Result<Vec<u32>, E> {
    if incoming.is_empty() {
        commit()?;
        return Ok(Vec::new());
    }
    let mut shapes = shapes_lock()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut pending = Vec::new();
    let mut ids = Vec::with_capacity(incoming.len());
    for shape in incoming {
        if let Some((index, known)) = shapes
            .iter()
            .chain(&pending)
            .enumerate()
            .find(|(_, known)| known.name == shape.name)
        {
            let known: &std::sync::Arc<TipShape> = &known.shape;
            if !std::sync::Arc::ptr_eq(known, shape) && known != shape {
                return Err(conflict(&shape.name));
            }
            ids.push(index as u32 + 1);
        } else {
            pending.push(Known::drawn(shape.clone()));
            ids.push((shapes.len() + pending.len()) as u32);
        }
    }
    commit()?;
    shapes.extend(pending);
    Ok(ids)
}

/// Every brush tip shape: its number and name.
#[must_use]
pub fn shapes() -> Vec<(u32, String)> {
    shapes_lock()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .enumerate()
        .map(|(index, shape)| (index as u32 + 1, shape.name.clone()))
        .collect()
}

fn shape_named(name: &str) -> Option<u32> {
    shapes()
        .into_iter()
        .find(|(_, known)| known == name)
        .map(|(id, _)| id)
}

impl Tip {
    /// The tip as text, `key=value` pairs joined by semicolons, for a
    /// vector line to keep its brush. [`Self::from_text`] skips keys it
    /// does not know and leaves out ones it misses at their defaults.
    #[must_use]
    pub fn to_text(&self) -> String {
        let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
        let mut out = vec![
            ("size".to_owned(), self.size.to_string()),
            ("opacity".to_owned(), self.opacity.to_string()),
            ("hardness".to_owned(), self.hardness.to_string()),
            ("aa".to_owned(), (self.aa as u8).to_string()),
            ("spacing".to_owned(), self.spacing.to_string()),
            ("build_up".to_owned(), flag(self.build_up)),
            ("flow".to_owned(), self.flow.to_string()),
            ("grain".to_owned(), self.grain.to_string()),
            ("screen_size".to_owned(), flag(self.screen_size)),
            ("at_least_one".to_owned(), flag(self.at_least_one)),
            ("eraser".to_owned(), flag(self.eraser)),
            ("taper_start".to_owned(), self.taper_start.to_string()),
            ("taper_end".to_owned(), self.taper_end.to_string()),
            ("taper_mode".to_owned(), (self.taper_mode as u8).to_string()),
            ("taper_size".to_owned(), flag(self.taper_size)),
            ("taper_opacity".to_owned(), flag(self.taper_opacity)),
            ("taper_by_speed".to_owned(), flag(self.taper_by_speed)),
            ("mix".to_owned(), self.mix.to_string()),
            ("follow".to_owned(), flag(self.follow)),
            ("follow_tilt".to_owned(), flag(self.follow_tilt)),
            ("angle".to_owned(), self.angle.to_string()),
            ("scatter".to_owned(), self.scatter.to_string()),
            ("size_jitter".to_owned(), self.size_jitter.to_string()),
            ("turn_jitter".to_owned(), self.turn_jitter.to_string()),
            ("ribbon".to_owned(), flag(self.ribbon)),
            ("keep_colors".to_owned(), flag(self.keep_colors)),
            ("shape_count".to_owned(), self.shape_count.to_string()),
            ("jitter.tip".to_owned(), flag(self.jitter.tip)),
            ("jitter.hue".to_owned(), self.jitter.hue.to_string()),
            (
                "jitter.saturation".to_owned(),
                self.jitter.saturation.to_string(),
            ),
            ("jitter.value".to_owned(), self.jitter.value.to_string()),
            ("jitter.sub".to_owned(), self.jitter.sub.to_string()),
            ("jitter.stroke".to_owned(), flag(self.jitter.stroke)),
            (
                "jitter.stroke_hue".to_owned(),
                self.jitter.stroke_hue.to_string(),
            ),
            (
                "jitter.stroke_saturation".to_owned(),
                self.jitter.stroke_saturation.to_string(),
            ),
            (
                "jitter.stroke_value".to_owned(),
                self.jitter.stroke_value.to_string(),
            ),
        ];
        for (name, by) in [("size_by", &self.size_by), ("opacity_by", &self.opacity_by)] {
            out.extend([
                (format!("{name}.pressure"), flag(by.pressure)),
                (format!("{name}.pressure_min"), by.pressure_min.to_string()),
                (
                    format!("{name}.pressure_curve"),
                    by.pressure_curve.to_string(),
                ),
                (format!("{name}.velocity"), flag(by.velocity)),
                (format!("{name}.velocity_min"), by.velocity_min.to_string()),
                (
                    format!("{name}.velocity_curve"),
                    by.velocity_curve.to_string(),
                ),
                (format!("{name}.tilt"), flag(by.tilt)),
                (format!("{name}.tilt_min"), by.tilt_min.to_string()),
                (format!("{name}.tilt_curve"), by.tilt_curve.to_string()),
                (format!("{name}.random"), flag(by.random)),
                (format!("{name}.random_min"), by.random_min.to_string()),
            ]);
        }
        if let Some(shape) = shape(self.shape) {
            out.push(("shape".to_owned(), shape.name.replace([';', '='], " ")));
        }
        out.iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// A tip read back from [`Self::to_text`].
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let values: std::collections::HashMap<&str, &str> = text
            .split(';')
            .filter_map(|pair| pair.split_once('='))
            .collect();
        let number = |key: &str, into: &mut f32| {
            if let Some(value) = values.get(key).and_then(|value| value.parse().ok()) {
                *into = value;
            }
        };
        let flag = |key: &str, into: &mut bool| {
            if let Some(value) = values.get(key) {
                *into = *value == "1";
            }
        };
        let curve = |key: &str, into: &mut Response| {
            if let Some(value) = values.get(key).and_then(|value| value.parse().ok()) {
                *into = value;
            }
        };
        let index = |key: &str| values.get(key).and_then(|value| value.parse::<u8>().ok());
        let mut tip = Self::default();
        number("size", &mut tip.size);
        number("opacity", &mut tip.opacity);
        number("hardness", &mut tip.hardness);
        if let Some(id) = values.get("shape").and_then(|name| shape_named(name)) {
            tip.shape = id;
        }
        if let Some(aa) = index("aa") {
            tip.aa = match aa {
                0 => AntiAlias::None,
                1 => AntiAlias::Weak,
                2 => AntiAlias::Medium,
                _ => AntiAlias::Strong,
            };
        }
        number("spacing", &mut tip.spacing);
        flag("build_up", &mut tip.build_up);
        number("flow", &mut tip.flow);
        number("grain", &mut tip.grain);
        flag("screen_size", &mut tip.screen_size);
        flag("at_least_one", &mut tip.at_least_one);
        flag("eraser", &mut tip.eraser);
        number("taper_start", &mut tip.taper_start);
        number("taper_end", &mut tip.taper_end);
        if let Some(mode) = index("taper_mode") {
            tip.taper_mode = match mode {
                0 => TaperMode::Length,
                1 => TaperMode::Percent,
                _ => TaperMode::Fade,
            };
        }
        flag("taper_size", &mut tip.taper_size);
        flag("taper_opacity", &mut tip.taper_opacity);
        flag("taper_by_speed", &mut tip.taper_by_speed);
        number("mix", &mut tip.mix);
        flag("follow", &mut tip.follow);
        // Missing from older tip text, which then leaves the default (off).
        flag("follow_tilt", &mut tip.follow_tilt);
        number("angle", &mut tip.angle);
        number("scatter", &mut tip.scatter);
        number("size_jitter", &mut tip.size_jitter);
        number("turn_jitter", &mut tip.turn_jitter);
        flag("ribbon", &mut tip.ribbon);
        flag("keep_colors", &mut tip.keep_colors);
        if let Some(count) = values
            .get("shape_count")
            .and_then(|value| value.parse().ok())
        {
            tip.shape_count = count;
        }
        flag("jitter.tip", &mut tip.jitter.tip);
        number("jitter.hue", &mut tip.jitter.hue);
        number("jitter.saturation", &mut tip.jitter.saturation);
        number("jitter.value", &mut tip.jitter.value);
        number("jitter.sub", &mut tip.jitter.sub);
        flag("jitter.stroke", &mut tip.jitter.stroke);
        number("jitter.stroke_hue", &mut tip.jitter.stroke_hue);
        number(
            "jitter.stroke_saturation",
            &mut tip.jitter.stroke_saturation,
        );
        number("jitter.stroke_value", &mut tip.jitter.stroke_value);
        for (name, by) in [
            ("size_by", &mut tip.size_by),
            ("opacity_by", &mut tip.opacity_by),
        ] {
            flag(&format!("{name}.pressure"), &mut by.pressure);
            number(&format!("{name}.pressure_min"), &mut by.pressure_min);
            curve(&format!("{name}.pressure_curve"), &mut by.pressure_curve);
            flag(&format!("{name}.velocity"), &mut by.velocity);
            number(&format!("{name}.velocity_min"), &mut by.velocity_min);
            curve(&format!("{name}.velocity_curve"), &mut by.velocity_curve);
            // Tips saved before tilt have none of these: tilt stays off.
            flag(&format!("{name}.tilt"), &mut by.tilt);
            number(&format!("{name}.tilt_min"), &mut by.tilt_min);
            curve(&format!("{name}.tilt_curve"), &mut by.tilt_curve);
            flag(&format!("{name}.random"), &mut by.random);
            number(&format!("{name}.random_min"), &mut by.random_min);
        }
        tip
    }
}

impl Default for Tip {
    fn default() -> Self {
        Self {
            size: 8.0,
            opacity: 1.0,
            hardness: 1.0,
            aa: AntiAlias::Weak,
            spacing: 0.06,
            build_up: false,
            flow: 1.0,
            grain: 0.0,
            size_by: Dynamics::pressure(0.15),
            opacity_by: Dynamics::NONE,
            screen_size: false,
            at_least_one: false,
            eraser: false,
            taper_start: 0.0,
            taper_end: 0.0,
            taper_mode: TaperMode::Length,
            taper_size: true,
            taper_opacity: false,
            taper_by_speed: false,
            jitter: Jitter::default(),
            mix: 0.0,
            shape: 0,
            follow: false,
            follow_tilt: false,
            angle: 0.0,
            scatter: 0.0,
            size_jitter: 0.0,
            turn_jitter: 0.0,
            ribbon: false,
            keep_colors: false,
            shape_count: 1,
        }
    }
}

impl Tip {
    /// Radius and strength of the brush at `pressure` (0 to 1), the pen
    /// still and chance at its fullest.
    #[must_use]
    pub fn dab(&self, pressure: f32) -> (f32, f32) {
        self.dab_at(pressure, 0.0, 0.0, 1.0)
    }

    /// Radius and strength of the brush at `pressure`, `speed`, `tilt`
    /// and `chance` (each 0 to 1), through its dynamics.
    #[must_use]
    pub fn dab_at(&self, pressure: f32, speed: f32, tilt: f32, chance: f32) -> (f32, f32) {
        let scale = self.size_by.factor(pressure, speed, tilt, chance);
        let strength = self.opacity * self.opacity_by.factor(pressure, speed, tilt, chance);
        ((self.size * 0.5 * scale).max(0.0), strength.clamp(0.0, 1.0))
    }

    /// How much of a disc of `radius` covers a pixel whose center is
    /// `distance` from its center, 0 to 1.
    #[must_use]
    pub fn coverage(&self, distance: f32, radius: f32) -> f32 {
        if self.hardness >= 0.99 {
            let edge = self.aa.edge();
            if edge <= 0.0 {
                if distance <= radius { 1.0 } else { 0.0 }
            } else {
                ((radius - distance) / edge + 0.5).clamp(0.0, 1.0)
            }
        } else {
            let t = distance / radius.max(1e-3);
            if t >= 1.0 {
                return 0.0;
            }
            let inner = self.hardness.clamp(0.0, 0.98);
            if t <= inner {
                1.0
            } else {
                let u = (t - inner) / (1.0 - inner);
                1.0 - u * u * (3.0 - 2.0 * u)
            }
        }
    }

    /// How far from the center a disc of `radius` covers pixels fully
    /// (where [`Self::coverage`] is 1 without working it out), or 0.
    #[must_use]
    pub fn inner(&self, radius: f32) -> f32 {
        if self.hardness >= 0.99 {
            (radius - self.aa.edge() * 0.5).max(0.0)
        } else {
            radius * self.hardness.clamp(0.0, 0.98)
        }
    }

    /// `true` if the brush stamps dabs that add up (airbrushes, mixing
    /// brushes) rather than painting one continuous line.
    #[must_use]
    pub fn dabbed(&self) -> bool {
        self.build_up || self.mix > 0.0 || self.shape != 0
    }
}

/// A soft tip's coverage looked up by squared distance over squared
/// radius, so a pixel costs no square root and no smoothstep.
#[derive(Clone, Debug)]
struct Falloff(Vec<f32>);

impl Falloff {
    const STEPS: usize = 4096;

    /// The table for `tip`, or `None` for a hard tip (worked out exactly).
    fn of(tip: &Tip) -> Option<Self> {
        (tip.hardness < 0.99).then(|| {
            Self(
                (0..=Self::STEPS)
                    .map(|i| tip.coverage((i as f32 / Self::STEPS as f32).sqrt(), 1.0))
                    .collect(),
            )
        })
    }

    /// Coverage at squared distance over squared radius `u`.
    fn at(&self, u: f32) -> f32 {
        if u >= 1.0 {
            return 0.0;
        }
        let f = u.max(0.0) * Self::STEPS as f32;
        let i = (f as usize).min(Self::STEPS - 1);
        let w = f - i as f32;
        self.0[i] + (self.0[i + 1] - self.0[i]) * w
    }
}

/// Deterministic paper grain at a pixel, 0 to 1.
fn grain_at(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65_535.0
}

/// One point of a stroke: where (layer pixels) and how hard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Position in the layer's pixels.
    pub at: [f32; 2],
    /// Pen pressure, 0 to 1.
    pub pressure: f32,
    /// How fast the pen moved there, 0 (still) to 1 (fast).
    pub speed: f32,
    /// How far the pen leaned there, 0 (upright, or no tilt known) to 1
    /// (flat).
    pub tilt: f32,
    /// The tilt as a vector in layer space, components in -1 ..= 1: it
    /// points the way the pen's barrel tips over and grows with the
    /// amount of tilt, so `[0, 0]` means vertical or unknown. Dabs use its
    /// direction when [`Tip::follow_tilt`] is on.
    pub lean: [f32; 2],
    /// How much of the brush's width it has there (a vector line's width
    /// as corrected), 1 as drawn.
    pub width: f32,
    /// How much of the brush's opacity it has there, 0 to 1.
    pub alpha: f32,
}

impl Sample {
    /// The sample as a symmetry copy sees it: the position goes through
    /// the whole map, and the tilt vector, being a direction, through its
    /// linear part alone, so mirrors flip it and turns rotate it.
    #[must_use]
    pub fn through(self, copy: &Copy2D) -> Self {
        let mut moved = self;
        moved.at = copied(copy, self.at);
        let [a, b, c, d, ..] = *copy;
        moved.lean = copied(&[a, b, c, d, 0.0, 0.0], self.lean);
        moved
    }
}

/// The point `t` (0 to 1) of the way from `a` to `b`.
fn between(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// The shortest tilt vector ([`Sample::lean`]) whose direction dabs will
/// follow, roughly three degrees off vertical. Below that the reported
/// direction is mainly sensor jitter and a flat nib would whirl about.
pub const TILT_TURN_LEAST: f32 = 3.0 / 90.0;

/// Converts a tilt vector ([`Sample::lean`]) into a dab angle in radians,
/// measured from the layer's +x axis toward +y (downward). Gives `None`
/// when the vector is too short to trust ([`TILT_TURN_LEAST`]) or is not
/// a finite number.
#[must_use]
pub fn tilt_turn(lean: [f32; 2]) -> Option<f32> {
    let squared = lean[0] * lean[0] + lean[1] * lean[1];
    let trusted = squared.is_finite() && squared >= TILT_TURN_LEAST * TILT_TURN_LEAST;
    if trusted {
        Some(f32::atan2(lean[1], lean[0]))
    } else {
        None
    }
}

/// The shortest touch that is a tap, in seconds; anything shorter is the
/// pen bouncing on the tablet.
pub const TAP_SECONDS: f32 = 0.04;

/// How a stroke is finished when the pen lifts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Finish {
    /// Post correction, 0 (none) to 10: the path is smoothed into a clean
    /// curve, keeping sharp corners.
    pub correction: u32,
    /// The pen's velocity as it lifted (layer pixels per second), to carry
    /// a quick flick on into a fine point. `None` ends where the pen lifted.
    pub flick: Option<[f32; 2]>,
}

/// A band of tile rows being painted: its first pixel row, its rows of
/// pixels and its tiles.
type Band<'a> = (u32, &'a mut [u8], Vec<&'a mut TileState>);

/// A tile's pixels before the stroke and how much the stroke covers them.
#[derive(Clone, Debug)]
struct TileState {
    rect: [u32; 4],
    before: Vec<u8>,
    mask: Vec<f32>,
    /// Where its pixels changed since the screen last looked,
    /// `[x0, y0, x1, y1]` in layer pixels.
    fresh: Option<[u32; 4]>,
    /// The least coverage any of its pixels has from a pen's stroke: a
    /// tile already covered this much gets nothing more from a dab or line
    /// no stronger, and is passed over whole.
    least: f32,
}

/// How painted coverage turns into pixels.
#[derive(Clone, Copy, Debug)]
enum Mode {
    /// The highest coverage wins (pens): the stroke never stacks on itself.
    Max,
    /// Coverage adds up (airbrushes).
    Accumulate,
    /// Each dab is laid straight over the pixels in its own color (mixing
    /// brushes, whose color changes along the stroke).
    Direct([f32; 3]),
    /// Each pixel takes the color of the picture tip under it
    /// ([`Stroke::picture`]), laid straight over.
    Picture,
}

/// A colored picture being laid, and where on it each pixel falls.
#[derive(Clone, Debug)]
struct PictureDab {
    shape: std::sync::Arc<TipShape>,
    place: Place,
}

/// How a picture lies on the canvas.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// A dab: its middle, radius and turn (cosine and sine).
    Dab {
        center: [f32; 2],
        radius: f32,
        turn: [f32; 2],
    },
    /// A ribbon's piece from `from` along `run` (its length `length`),
    /// `start` along the stroke, one picture every `tile`.
    Ribbon {
        from: [f32; 2],
        run: [f32; 2],
        length: f32,
        start: f32,
        tile: f32,
        radius: f32,
    },
}

impl PictureDab {
    /// The picture's color at pixel center `(px, py)`.
    fn color(&self, px: f32, py: f32) -> Option<[f32; 3]> {
        match self.place {
            Place::Dab {
                center,
                radius,
                turn: [cos, sin],
            } => {
                let (dx, dy) = (px - center[0], py - center[1]);
                let (u, v) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                self.shape.color_at(u / radius, v / radius)
            }
            Place::Ribbon {
                from,
                run,
                length,
                start,
                tile,
                radius,
            } => {
                let squared = (run[0] * run[0] + run[1] * run[1]).max(1e-6);
                let (dx, dy) = (px - from[0], py - from[1]);
                let t = ((dx * run[0] + dy * run[1]) / squared).clamp(0.0, 1.0);
                let across = (dx * -run[1] + dy * run[0]) / squared.sqrt();
                let u = ((start + t * length) / tile).rem_euclid(1.0) * 2.0 - 1.0;
                self.shape.color_at(u, across / radius)
            }
        }
    }
}

/// A part of a layer a stroke is painted on alone.
#[derive(Clone, Debug)]
struct Part {
    /// The layer pixel of the raster's first one.
    origin: [u32; 2],
    /// The size of the layer.
    layer: [u32; 2],
    /// The tiles (row, column) that are painted.
    tiles: std::collections::BTreeSet<(u32, u32)>,
}

/// A stroke in progress on one layer.
#[derive(Clone, Debug)]
pub struct Stroke {
    layer: EntityId,
    /// How long the pen was down, in seconds, when the canvas knows it.
    held: Option<f32>,
    tip: Tip,
    color: [f32; 3],
    alpha_lock: bool,
    /// The tiles touched, by (row, column) so a row of them is together.
    tiles: BTreeMap<(u32, u32), TileState>,
    samples: Vec<Sample>,
    travelled: f32,
    since_dab: f32,
    /// Which way the line runs at the latest dab, in radians.
    heading: f32,
    carried: [f32; 3],
    /// The colored picture dab being laid, while it is.
    picture: Option<PictureDab>,
    last_dab: Option<[f32; 2]>,
    total: Option<f32>,
    flicked: f32,
    dirty: Option<[u32; 4]>,
    speed: f32,
    /// How far the pen leans now, 0 to 1 (tilt dynamics).
    tilt: f32,
    /// Which way it leans now (see [`Sample::lean`]).
    lean: [f32; 2],
    seed: u32,
    /// The share of the width and opacity of the next points.
    width: f32,
    alpha: f32,
    /// The color it began with, before jitter.
    base: [f32; 3],
    sub: [f32; 3],
    end_speeds: Option<(f32, f32)>,
    copies: Vec<Copy2D>,
    /// A point too close to the last one painted to be worth painting yet
    /// (a big brush moving a little); painted when the pen moves on or
    /// lifts.
    pending: Option<Sample>,
    /// Painting the waiting point now, however close.
    flushing: bool,
    /// The radius and strength the line last ended with, at the point it
    /// goes on from, when it was even (see [`Self::capsule`]): what is
    /// behind that point is painted already.
    ended: Option<(f32, f32)>,
    /// The tip's soft edge, looked up.
    falloff: Option<std::sync::Arc<Falloff>>,
    /// While only part of the stroke is drawn again (its tapered ends
    /// when the pen lifts): the tiles that may change; the rest stay.
    clip: Option<std::collections::BTreeSet<(u32, u32)>>,
    /// Where the raster lies when it holds only a part of the layer.
    part: Option<std::sync::Arc<Part>>,
    /// Draw the whole stroke again when the pen lifts (to check the quick
    /// way against).
    #[cfg(test)]
    whole: bool,
}

impl Stroke {
    /// A stroke with `tip` in `color` (sRGB, 0 to 1) on `layer`.
    /// `alpha_lock` keeps the layer's alpha (painting only over pixels).
    #[must_use]
    pub fn new(layer: EntityId, tip: Tip, color: [f32; 3], alpha_lock: bool) -> Self {
        Self {
            layer,
            held: None,
            tip,
            color,
            alpha_lock,
            tiles: BTreeMap::new(),
            samples: Vec::new(),
            travelled: 0.0,
            since_dab: 0.0,
            heading: 0.0,
            carried: color,
            picture: None,
            last_dab: None,
            total: None,
            flicked: 0.0,
            dirty: None,
            speed: 0.0,
            tilt: 0.0,
            lean: [0.0, 0.0],
            seed: 0,
            width: 1.0,
            alpha: 1.0,
            base: color,
            sub: [1.0; 3],
            end_speeds: None,
            copies: vec![SAME],
            pending: None,
            flushing: false,
            ended: None,
            falloff: Falloff::of(&tip).map(std::sync::Arc::new),
            clip: None,
            part: None,
            #[cfg(test)]
            whole: false,
        }
    }

    /// Paints on a part of the layer only: the raster holds the pixels
    /// from `origin` (whole tiles of [`TILE`]) of a layer of `layer`
    /// pixels, and of those the `tiles` (row, column) are painted, as
    /// they would be on the whole layer. A brush that picks up color
    /// ([`Tip::mix`]) sees only what the raster holds.
    pub(crate) fn on_part(
        &mut self,
        origin: [u32; 2],
        layer: [u32; 2],
        tiles: std::collections::BTreeSet<(u32, u32)>,
    ) {
        self.part = Some(std::sync::Arc::new(Part {
            origin,
            layer,
            tiles,
        }));
    }

    /// The layer pixel of the raster's first one.
    fn origin(&self) -> [u32; 2] {
        self.part.as_ref().map_or([0, 0], |part| part.origin)
    }

    /// Paints every sample once through each of `copies` (symmetry rulers;
    /// the first should be [`SAME`]). The copies share the stroke's
    /// coverage, so where they overlap they do not stack.
    pub fn set_copies(&mut self, copies: Vec<Copy2D>) {
        self.copies = if copies.is_empty() {
            vec![SAME]
        } else {
            copies
        };
    }

    /// Puts every pixel the stroke touched back as it was, so it leaves
    /// nothing (and no undo step).
    fn put_back(&mut self, raster: &mut RasterTile2D) {
        let stride = raster.width() as usize * 4;
        let [ox, oy] = self.origin();
        let Some(bytes) = raster.bytes_mut() else {
            return;
        };
        for tile in self.tiles.values_mut() {
            let [x, y, w, h] = tile.rect;
            let row = w as usize * 4;
            for line in 0..h as usize {
                let at = ((y - oy) as usize + line) * stride + (x - ox) as usize * 4;
                bytes[at..at + row].copy_from_slice(&tile.before[line * row..(line + 1) * row]);
            }
            tile.fresh = Some([x, y, x + w, y + h]);
        }
    }

    /// How long the pen was down, in seconds: a touch shorter than
    /// [`TAP_SECONDS`] is the pen bouncing on the tablet, not a tap, and
    /// leaves no dot.
    pub fn set_held(&mut self, seconds: f32) {
        self.held = Some(seconds);
    }

    /// The sub color, for color jitter that blends toward it.
    pub fn set_sub_color(&mut self, sub: [f32; 3]) {
        self.sub = sub;
    }

    /// The color the stroke was started with and its sub color, before
    /// any jitter: what paints it again the same.
    #[must_use]
    pub const fn colors(&self) -> ([f32; 3], [f32; 3]) {
        (self.base, self.sub)
    }

    /// The copies the stroke paints through.
    #[must_use]
    pub fn copies(&self) -> &[Copy2D] {
        &self.copies
    }

    /// How fast the pen moved as the stroke began and as it ended (the
    /// ending is known once the pen lifts).
    fn speeds(&self) -> (f32, f32) {
        if let Some(speeds) = self.end_speeds {
            return speeds;
        }
        let mean = |samples: &[Sample]| {
            if samples.is_empty() {
                0.0
            } else {
                samples.iter().map(|sample| sample.speed).sum::<f32>() / samples.len() as f32
            }
        };
        let head = &self.samples[..self.samples.len().min(6)];
        let start = mean(head);
        (start, start)
    }

    /// How fast the pen moves now, 0 (still) to 1 (fast), for the samples
    /// that follow (velocity dynamics).
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed.clamp(0.0, 1.0);
    }

    /// How far the pen leans now, 0 (upright, or no tilt known) to 1
    /// (flat), for the samples that follow (tilt dynamics).
    pub fn set_tilt(&mut self, tilt: f32) {
        self.tilt = tilt.clamp(0.0, 1.0);
    }

    /// Which way the pen leans now, in the layer's space (see
    /// [`Sample::lean`]), for the samples that follow (Turn with pen
    /// tilt).
    pub fn set_lean(&mut self, lean: [f32; 2]) {
        self.lean = lean.map(|value| {
            if value.is_finite() {
                value.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        });
    }

    /// The share of the brush's width and opacity the next points have
    /// (a corrected vector line); 1 and 1 as drawn.
    pub fn set_shape(&mut self, width: f32, alpha: f32) {
        self.width = width.max(0.0);
        self.alpha = alpha.clamp(0.0, 1.0);
    }

    /// A steady chance from 0 to 1 for the point `s` along the stroke: the
    /// same each time the stroke is painted again (random dynamics).
    fn chance(&self, s: f32) -> f32 {
        let step = (s * 0.5).floor() as i32 as u32;
        let mut h = step.wrapping_mul(0x9E37_79B1) ^ self.seed;
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        (h & 0xFFFF) as f32 / 65_535.0
    }

    /// The layer it paints on.
    #[must_use]
    pub fn layer(&self) -> EntityId {
        self.layer
    }

    /// The tip it paints with.
    #[must_use]
    pub fn tip(&self) -> &Tip {
        &self.tip
    }

    /// The path painted so far.
    #[must_use]
    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// Continues the stroke to `at` (layer pixels) at `pressure`.
    pub fn to(
        &mut self,
        raster: &mut RasterTile2D,
        at: [f32; 2],
        pressure: f32,
        selection: Option<&Selection>,
    ) {
        let sample = Sample {
            at,
            pressure,
            speed: self.speed,
            tilt: self.tilt,
            lean: self.lean,
            width: self.width,
            alpha: self.alpha,
        };
        if self.seed == 0 {
            self.seed = (at[0].to_bits() ^ at[1].to_bits().rotate_left(16)) | 1;
            let jitter = self.tip.jitter;
            if jitter.stroke && !self.tip.eraser {
                // Randomize per stroke: one color for the whole stroke.
                let chance = [1, 2, 3, 4].map(|salt| noise(self.seed, salt));
                self.color = jittered(
                    self.color,
                    self.sub,
                    [
                        jitter.stroke_hue,
                        jitter.stroke_saturation,
                        jitter.stroke_value,
                        0.0,
                    ],
                    chance,
                );
                self.carried = self.color;
            }
        }
        let copies = self.copies.clone();
        let through = |copy: &Copy2D, sample: Sample| sample.through(copy);
        match self.samples.last().copied() {
            None => {
                let mut ended = None;
                for copy in &copies {
                    let sample = through(copy, sample);
                    if self.tip.dabbed() {
                        self.dab(raster, sample, 0.0, selection);
                    } else {
                        ended = self.capsule(raster, sample, sample, 0.0, 0.0, None, selection);
                    }
                }
                self.ended = ended;
            }
            Some(last) => {
                let length = distance(last.at, at);
                if length < 1e-3 {
                    return;
                }
                // A continuous line redraws the brush's whole width for
                // each point, so a big brush waits until it has moved a
                // twenty-fifth of its width: a 1500 pixel brush paints
                // every 30 pixels, not every 3, and looks the same.
                let radius = self.tip.size * 0.5 * self.width;
                if !self.tip.dabbed() && !self.flushing && length < radius * 0.04 {
                    self.pending = Some(sample);
                    return;
                }
                self.pending = None;
                let start = self.travelled;
                // Every copy starts from the same dab spacing.
                let since = self.since_dab;
                let mut after = since;
                let (before, mut ended) = (self.ended, None);
                for (index, copy) in copies.iter().enumerate() {
                    let (a, b) = (through(copy, last), through(copy, sample));
                    if self.tip.dabbed() {
                        self.since_dab = since;
                        if self.tip.ribbon && self.tip.shape != 0 {
                            self.ribbon(raster, a, b, start, length, selection);
                        } else {
                            self.dabs(raster, a, b, start, length, selection);
                        }
                        if index == 0 {
                            after = self.since_dab;
                        }
                    } else {
                        ended =
                            self.capsule(raster, a, b, start, start + length, before, selection);
                    }
                }
                self.ended = ended;
                self.since_dab = after;
                self.travelled += length;
            }
        }
        self.samples.push(sample);
    }

    /// Finishes the stroke as the pen lifts: trims the hooks of touching
    /// down and lifting, applies post correction and a flick, and paints the
    /// stroke again from that path with its end tapered.
    pub fn end(
        &mut self,
        raster: &mut RasterTile2D,
        finish: Finish,
        selection: Option<&Selection>,
    ) {
        self.flush(raster, selection);
        // A tap (the pen down and up in one place) leaves one dot as large
        // as the brush, as Clip Studio Paint does, whatever the tapers say.
        // A pen bouncing as it lands or lifts touches for a few thousandths
        // of a second: that is no tap, and leaves nothing.
        if (self.samples.len() < 2 || self.travelled < 1.0)
            && self.held.is_some_and(|held| held < TAP_SECONDS)
        {
            self.put_back(raster);
            return;
        }
        if let Some(first) = self.samples.first().copied()
            && (self.samples.len() < 2 || self.travelled < 1.0)
        {
            self.total = Some(0.0);
            for copy in self.copies.clone() {
                let dot = first.through(&copy);
                if self.tip.dabbed() {
                    self.dab(raster, dot, 0.0, selection);
                } else {
                    self.capsule(raster, dot, dot, 0.0, 0.0, None, selection);
                }
            }
            return;
        }
        let finishing = finish.correction > 0
            || finish.flick.is_some()
            || self.tip.taper_end > 0.0
            || (self.tip.taper_start > 0.0
                && (self.tip.taper_mode == TaperMode::Percent || self.tip.taper_by_speed));
        if self.samples.len() < 2 || !finishing {
            return;
        }
        // A smooth curve through the samples, so even a fast mouse that
        // reported only a few points ends as a curve, not a polygon.
        let step = (self.tip.size * 0.05).clamp(0.75, 8.0);
        let trimmed = trim_hooks(&self.samples, self.tip.size);
        // How much of the line as drawn the trimming took off its ends.
        let cut = (length(&self.samples) - length(&trimmed)).max(0.0);
        let mut path = spline(&trimmed, step);
        if finish.correction > 0 {
            path = correct(&path, finish.correction, self.tip.size);
        }
        let before = length(&path);
        if let Some(velocity) = finish.flick {
            flick(&mut path, velocity, self.tip.size);
        }
        if path.is_empty() {
            return;
        }
        // The pen's speed at both ends, from the samples as drawn.
        let mean = |samples: &[Sample]| {
            samples.iter().map(|sample| sample.speed).sum::<f32>() / samples.len().max(1) as f32
        };
        let count = self.samples.len();
        self.end_speeds = Some((
            mean(&self.samples[..count.min(6)]),
            mean(&self.samples[count.saturating_sub(6)..]),
        ));
        // Only the tapered ends change when the pen lifts: the tiles near
        // them are drawn again and the rest of the stroke stays, so a long
        // stroke finishes as quickly as a short one.
        let only = self.ends_only(&path, finish, cut);
        // What the screen shows now, to tell it afterwards only what the
        // finished stroke changed (its ends, mostly), not the whole stroke.
        let shown = self.shown_in(raster, only.as_ref());
        self.restart_in(raster, only.as_ref());
        self.clip = only;
        self.total = Some(length(&path));
        self.flicked = self.total.unwrap_or(0.0) - before;
        for sample in path {
            self.speed = sample.speed;
            self.tilt = sample.tilt;
            self.lean = sample.lean;
            self.to(raster, sample.at, sample.pressure, selection);
        }
        // The path's last point, however close it came.
        self.flush(raster, selection);
        self.clip = None;
        self.total = None;
        self.flicked = 0.0;
        self.end_speeds = None;
        self.changed_since(raster, shown);
    }

    /// The tiles near the stroke's two ends, which the finished path may
    /// change, when only they need drawing again; `None` when all of it
    /// does (post correction moves every point, a mixing brush picks up
    /// what is under it, a ribbon spans the whole stroke, or the ends
    /// reach most of the way along). `cut` is how much of the line as
    /// drawn was trimmed off its ends as hooks.
    fn ends_only(
        &self,
        path: &[Sample],
        finish: Finish,
        cut: f32,
    ) -> Option<std::collections::BTreeSet<(u32, u32)>> {
        let tip = &self.tip;
        if finish.correction > 0 || tip.mix > 0.0 || tip.ribbon || self.picture.is_some() {
            return None;
        }
        #[cfg(test)]
        if self.whole {
            return None;
        }
        let total = length(path);
        // Generous: the most the tapers can reach, at any speed.
        let speed = if tip.taper_by_speed { 1.7 } else { 1.0 };
        let (head, tail) = match tip.taper_mode {
            TaperMode::Percent => (
                tip.taper_start / 100.0 * total.max(200.0),
                tip.taper_end / 100.0 * total,
            ),
            _ => (tip.taper_start * speed, tip.taper_end * speed),
        };
        let margin = tip.size * 2.0 + 8.0;
        let (head, tail) = (head + margin, tail + self.flicked * 1.2 + margin);
        if head + tail >= total * 0.9 {
            return None;
        }
        let reach = tip.size + tip.aa.edge() + 3.0;
        let mut keys = std::collections::BTreeSet::new();
        // The finished path's ends, and the ends of the line as it was
        // drawn: a hook trimmed off the path was painted too, and may
        // reach a tile the finished path comes nowhere near. All of what
        // was trimmed counts as an end, and every step is walked, since a
        // fast pointer's hook can be one step that crosses whole tiles.
        let drawn = (&self.samples[..], length(&self.samples), cut);
        for (points, total, cut) in [(path, total, 0.0), drawn] {
            let (head, tail) = (head + cut, tail + cut);
            let mut s = 0.0;
            let mut last: Option<[f32; 2]> = None;
            for point in points {
                let from = last.unwrap_or(point.at);
                let far = distance(from, point.at);
                last = Some(point.at);
                let steps = (far / (reach * 0.5)).ceil().max(1.0) as usize;
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    let along = s + far * t;
                    if along > head && along < total - tail {
                        continue;
                    }
                    let (x, y) = (
                        from[0] + (point.at[0] - from[0]) * t,
                        from[1] + (point.at[1] - from[1]) * t,
                    );
                    let (x0, y0) = (
                        ((x - reach).max(0.0) as u32) / TILE,
                        ((y - reach).max(0.0) as u32) / TILE,
                    );
                    let (x1, y1) = (
                        ((x + reach).max(0.0) as u32) / TILE,
                        ((y + reach).max(0.0) as u32) / TILE,
                    );
                    for ty in y0..=y1 {
                        for tx in x0..=x1 {
                            keys.insert((ty, tx));
                        }
                    }
                }
                s += far;
            }
        }
        Some(keys)
    }

    /// [`Self::shown`], of the tiles in `only` when given.
    #[allow(clippy::type_complexity)]
    fn shown_in(
        &self,
        raster: &RasterTile2D,
        only: Option<&std::collections::BTreeSet<(u32, u32)>>,
    ) -> Vec<((u32, u32), Vec<u8>, Option<[u32; 4]>)> {
        let mut all = self.shown(raster);
        if let Some(only) = only {
            all.retain(|(key, ..)| only.contains(key));
        }
        all
    }

    /// Each tile's pixels as they are, with what the screen has yet to be
    /// told about it.
    #[allow(clippy::type_complexity)]
    fn shown(&self, raster: &RasterTile2D) -> Vec<((u32, u32), Vec<u8>, Option<[u32; 4]>)> {
        let Some(bytes) = raster.bytes() else {
            return Vec::new();
        };
        let stride = raster.width() as usize * 4;
        let [ox, oy] = self.origin();
        self.tiles
            .iter()
            .map(|(key, tile)| {
                let [x, y, w, h] = tile.rect;
                let row = w as usize * 4;
                let mut pixels = Vec::with_capacity(row * h as usize);
                for line in 0..h as usize {
                    let at = ((y - oy) as usize + line) * stride + (x - ox) as usize * 4;
                    pixels.extend_from_slice(&bytes[at..at + row]);
                }
                (*key, pixels, tile.fresh)
            })
            .collect()
    }

    /// Marks in each tile of `shown` (see [`Self::shown`]) just where its
    /// pixels now differ from then, with what was not yet told before.
    #[allow(clippy::type_complexity)]
    fn changed_since(
        &mut self,
        raster: &RasterTile2D,
        shown: Vec<((u32, u32), Vec<u8>, Option<[u32; 4]>)>,
    ) {
        let Some(bytes) = raster.bytes() else {
            return;
        };
        let stride = raster.width() as usize * 4;
        let [ox, oy] = self.origin();
        for (key, pixels, untold) in shown {
            let Some(tile) = self.tiles.get_mut(&key) else {
                continue;
            };
            let [x, y, w, h] = tile.rect;
            let row = w as usize * 4;
            let mut differs: Option<[u32; 4]> = untold;
            for line in 0..h as usize {
                let at = ((y - oy) as usize + line) * stride + (x - ox) as usize * 4;
                let now = &bytes[at..at + row];
                let then = &pixels[line * row..(line + 1) * row];
                if now == then {
                    continue;
                }
                let first = now
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(then.as_chunks::<4>().0)
                    .position(|(a, b)| a != b)
                    .unwrap_or(0) as u32;
                let last = now
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(then.as_chunks::<4>().0)
                    .rposition(|(a, b)| a != b)
                    .unwrap_or(0) as u32;
                let yy = y + line as u32;
                differs = Some(union(differs, [x + first, yy, x + last + 1, yy + 1]));
            }
            tile.fresh = differs;
        }
    }

    /// Paints the point that was waiting for the pen to move further, so
    /// the line reaches where the pen is.
    pub fn flush(&mut self, raster: &mut RasterTile2D, selection: Option<&Selection>) {
        if let Some(sample) = self.pending.take() {
            let keep = (self.width, self.alpha, self.speed, self.tilt, self.lean);
            (self.width, self.alpha, self.speed, self.tilt, self.lean) = (
                sample.width,
                sample.alpha,
                sample.speed,
                sample.tilt,
                sample.lean,
            );
            self.flushing = true;
            self.to(raster, sample.at, sample.pressure, selection);
            self.flushing = false;
            (self.width, self.alpha, self.speed, self.tilt, self.lean) = keep;
        }
    }

    /// Draws the stroke again along `path` instead of where the pen went
    /// (Smart Shape), at the stroke's mean pressure; still one stroke to
    /// undo.
    pub fn reshape(
        &mut self,
        raster: &mut RasterTile2D,
        path: &[[f32; 2]],
        selection: Option<&Selection>,
    ) {
        let pressure = self
            .samples
            .iter()
            .map(|sample| sample.pressure)
            .sum::<f32>()
            / self.samples.len().max(1) as f32;
        let pressure = if self.samples.is_empty() {
            1.0
        } else {
            pressure
        };
        self.pending = None;
        self.restart(raster);
        for point in path {
            self.to(raster, *point, pressure, selection);
        }
        self.flush(raster, selection);
    }

    /// Takes the stroke back as if it was never drawn (a second finger came
    /// down: it was a pinch, not a line): the pixels from before it go back
    /// and nothing is left to undo. Answers the rectangles that changed.
    pub fn abandon(mut self, raster: &mut RasterTile2D) -> Vec<[u32; 4]> {
        self.pending = None;
        self.restart(raster);
        self.take_dirty_tiles()
    }

    /// Puts back the pixels from before the stroke, to paint it again.
    fn restart(&mut self, raster: &mut RasterTile2D) {
        self.restart_in(raster, None);
    }

    /// [`Self::restart`], putting back only the tiles in `only` when given.
    fn restart_in(
        &mut self,
        raster: &mut RasterTile2D,
        only: Option<&std::collections::BTreeSet<(u32, u32)>>,
    ) {
        let stride = raster.width() as usize * 4;
        let [ox, oy] = self.origin();
        if let Some(bytes) = raster.bytes_mut() {
            for (key, tile) in &mut self.tiles {
                if only.is_some_and(|only| !only.contains(key)) {
                    continue;
                }
                let [x, y, w, h] = tile.rect;
                let row = w as usize * 4;
                for line in 0..h as usize {
                    let at = ((y - oy) as usize + line) * stride + (x - ox) as usize * 4;
                    bytes[at..at + row].copy_from_slice(&tile.before[line * row..(line + 1) * row]);
                }
                tile.mask.fill(0.0);
                tile.least = 0.0;
                tile.fresh = Some([x, y, x + w, y + h]);
                self.dirty = Some(union(self.dirty, [x, y, x + w, y + h]));
            }
        }
        self.samples.clear();
        self.travelled = 0.0;
        self.since_dab = 0.0;
        self.carried = self.color;
        self.last_dab = None;
        self.ended = None;
    }

    /// How much of its size the stroke has at arc length `s`: it grows over
    /// the start taper and, once the length is known, thins over the end
    /// taper. Short strokes scale both tapers to fit.
    fn taper(&self, s: f32) -> f32 {
        let ease = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            1.0 - (1.0 - x) * (1.0 - x)
        };
        let tip = &self.tip;
        let (mut start, mut end) = match (tip.taper_mode, self.total) {
            (TaperMode::Percent, Some(total)) => (
                tip.taper_start / 100.0 * total,
                tip.taper_end / 100.0 * total,
            ),
            // While drawing the length is not known yet: start as if the
            // stroke were 200 pixels long, and end once it is known.
            (TaperMode::Percent, None) => (tip.taper_start / 100.0 * 200.0, 0.0),
            _ => (tip.taper_start, tip.taper_end),
        };
        start = start.max(0.0);
        end = end.max(0.0);
        if tip.taper_by_speed {
            // A slow stroke keeps its size from the first point; only a
            // quick one thins at its ends, more the quicker it is.
            let (first, last) = self.speeds();
            start *= 1.7 * first;
            end *= 1.7 * last;
        }
        if tip.taper_mode == TaperMode::Fade {
            // Fade: gone by the ending length, however long the stroke.
            let up = if start > 0.0 { ease(s / start) } else { 1.0 };
            let down = if end > 0.0 { ease(1.0 - s / end) } else { 1.0 };
            return up.min(down);
        }
        // A flick thins all the way along the stretch it added.
        end = end.max(self.flicked * 1.2);
        match self.total {
            Some(total) => {
                if total < 1.0 {
                    return 1.0;
                }
                let fit = (start + end) / (0.8 * total);
                if fit > 1.0 {
                    start /= fit;
                    end /= fit;
                }
            }
            None => end = 0.0,
        }
        let up = if start > 0.0 { ease(s / start) } else { 1.0 };
        let down = match self.total {
            Some(total) if end > 0.0 => ease((total - s) / end),
            _ => 1.0,
        };
        up.min(down)
    }

    /// Paints the tapered capsule from `a` (arc length `s0`) to `b` (`s1`).
    /// When its radius and strength are the same all along, it answers
    /// them: everything within that radius of `b` is then covered at least
    /// as much as a disc there would cover it. `ended` is that answer from
    /// the line before, ending at `a`: when `a` starts the same, what lies
    /// behind `a` is covered already, and is passed over.
    #[allow(clippy::too_many_arguments)]
    fn capsule(
        &mut self,
        raster: &mut RasterTile2D,
        a: Sample,
        b: Sample,
        s0: f32,
        s1: f32,
        ended: Option<(f32, f32)>,
        selection: Option<&Selection>,
    ) -> Option<(f32, f32)> {
        let (ra, sa) = self
            .tip
            .dab_at(a.pressure, a.speed, a.tilt, self.chance(s0));
        let (rb, sb) = self
            .tip
            .dab_at(b.pressure, b.speed, b.tilt, self.chance(s1));
        let (ra, sa) = (ra * a.width, sa * a.alpha);
        let (rb, sb) = (rb * b.width, sb * b.alpha);
        let (ta, tb) = (self.taper(s0), self.taper(s1));
        let (ra, rb) = if self.tip.taper_size {
            (ra * ta, rb * tb)
        } else {
            (ra, rb)
        };
        let (sa, sb) = if self.tip.taper_opacity {
            (sa * ta, sb * tb)
        } else {
            (sa, sb)
        };
        let reach = ra.max(rb).max(0.7) + self.tip.aa.edge() + 1.0;
        let rect = [
            a.at[0].min(b.at[0]) - reach,
            a.at[1].min(b.at[1]) - reach,
            a.at[0].max(b.at[0]) + reach,
            a.at[1].max(b.at[1]) + reach,
        ];
        let tip = self.tip;
        let (ax, ay) = (a.at[0], a.at[1]);
        let (dx, dy) = (b.at[0] - ax, b.at[1] - ay);
        let length_sq = dx * dx + dy * dy;
        // The most any pixel gets: thin lines keep their weight as lighter
        // ink, so their strength never passes the larger end's.
        let peak = sa.max(sb).min(1.0);
        // Behind `a` the nearest point of the segment is `a` itself, so
        // there the capsule is the disc the line before ended with.
        let ahead = length_sq > 0.0 && ended == Some((ra, sa));
        let span = |py: f32| {
            let (mut from, mut to) = capsule_span(a.at, b.at, reach, py)?;
            if ahead {
                // (px - ax) * dx + (py - ay) * dy > 0.
                let along = (py - ay) * dy;
                if dx > 1e-6 {
                    from = from.max(ax - along / dx);
                } else if dx < -1e-6 {
                    to = to.min(ax - along / dx);
                } else if along <= 0.0 {
                    return None;
                }
            }
            (from <= to).then_some((from, to))
        };
        let falloff = self.falloff.clone();
        self.apply(raster, rect, selection, Mode::Max, peak, span, |px, py| {
            let t = if length_sq > 0.0 {
                (((px - ax) * dx + (py - ay) * dy) / length_sq).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (cx, cy) = (ax + dx * t, ay + dy * t);
            let d2 = (px - cx) * (px - cx) + (py - cy) * (py - cy);
            let mut radius = ra + (rb - ra) * t;
            let mut strength = sa + (sb - sa) * t;
            let inner = tip.inner(radius);
            if radius >= 0.7 && d2 < inner * inner {
                return strength;
            }
            // A line thinner than a pixel keeps its weight as lighter ink,
            // unless it is never to get thinner than a pixel.
            if tip.at_least_one {
                radius = radius.max(0.5);
            } else if radius < 0.7 {
                strength *= radius / 0.7;
                radius = 0.7;
            }
            match &falloff {
                Some(falloff) => falloff.at(d2 / (radius * radius)) * strength,
                None => tip.coverage(d2.sqrt(), radius) * strength,
            }
        });
        // A capsule that widens or strengthens along its length does not
        // hold the disc at its end, so only an even one vouches for it.
        (ra == rb && sa == sb).then_some((rb, sb))
    }

    /// Lays the tip's shape along the segment from `a` (arc length `start`)
    /// to `b` as a ribbon: across the line the shape's height, along it
    /// one shape every `spacing` of the brush's size, so it bends with the
    /// stroke instead of being stamped.
    fn ribbon(
        &mut self,
        raster: &mut RasterTile2D,
        a: Sample,
        b: Sample,
        start: f32,
        length: f32,
        selection: Option<&Selection>,
    ) {
        let Some(shaped) = shape(self.tip.shape) else {
            return;
        };
        let (radius, strength) = self.tip.dab_at(
            a.pressure.max(b.pressure),
            a.speed.max(b.speed),
            a.tilt.max(b.tilt),
            1.0,
        );
        let radius = (radius * a.width.max(b.width)).max(0.5);
        let strength = (strength * a.alpha.max(b.alpha)).min(1.0);
        let tile = (radius * 2.0 * self.tip.spacing * shaped.long as f32).max(1.0);
        let ([ax, ay], [bx, by]) = (a.at, b.at);
        let (dx, dy) = (bx - ax, by - ay);
        let squared = dx * dx + dy * dy;
        let run = squared.sqrt().max(1e-6);
        let reach = radius + self.tip.aa.edge() + 1.0;
        let rect = [
            ax.min(bx) - reach,
            ay.min(by) - reach,
            ax.max(bx) + reach,
            ay.max(by) + reach,
        ];
        let span = move |py: f32| capsule_span(a.at, b.at, reach, py);
        // A colored picture keeps its colors along the ribbon too.
        let mode = if self.tip.keep_colors && shaped.colors.is_some() && !self.tip.eraser {
            self.picture = Some(PictureDab {
                shape: std::sync::Arc::clone(&shaped),
                place: Place::Ribbon {
                    from: a.at,
                    run: [dx, dy],
                    length,
                    start,
                    tile,
                    radius,
                },
            });
            Mode::Picture
        } else {
            Mode::Max
        };
        self.apply(
            raster,
            rect,
            selection,
            mode,
            strength,
            span,
            move |px, py| {
                // Only beside this piece of the stroke, not round its ends:
                // the pieces before and after lay their own part, and caps
                // laid over them would smear the pattern.
                if squared <= 0.0 {
                    return 0.0;
                }
                let t = ((px - ax) * dx + (py - ay) * dy) / squared;
                if !(0.0..=1.0).contains(&t) {
                    return 0.0;
                }
                // Across the line (its left is up the shape) and along it.
                let across = ((px - ax) * -dy + (py - ay) * dx) / run;
                let along = start + t * length;
                let u = (along / tile).rem_euclid(1.0) * 2.0 - 1.0;
                shaped.at(u, across / radius) * strength
            },
        );
        self.picture = None;
    }

    /// Stamps dabs every `spacing` from `a` (arc length `start`) to `b`.
    fn dabs(
        &mut self,
        raster: &mut RasterTile2D,
        a: Sample,
        b: Sample,
        start: f32,
        length: f32,
        selection: Option<&Selection>,
    ) {
        let (radius, _) = self.tip.dab_at(
            a.pressure.max(b.pressure),
            a.speed.max(b.speed),
            a.tilt.max(b.tilt),
            1.0,
        );
        let radius = radius * a.width.max(b.width);
        let step = (radius * 2.0 * self.tip.spacing).max(0.25);
        if length > 1e-3 {
            self.heading = (b.at[1] - a.at[1]).atan2(b.at[0] - a.at[0]);
        }
        let mut along = step - self.since_dab;
        while along <= length {
            let t = along / length;
            let sample = Sample {
                at: [
                    a.at[0] + (b.at[0] - a.at[0]) * t,
                    a.at[1] + (b.at[1] - a.at[1]) * t,
                ],
                pressure: a.pressure + (b.pressure - a.pressure) * t,
                speed: a.speed + (b.speed - a.speed) * t,
                tilt: a.tilt + (b.tilt - a.tilt) * t,
                lean: between(a.lean, b.lean, t),
                width: a.width + (b.width - a.width) * t,
                alpha: a.alpha + (b.alpha - a.alpha) * t,
            };
            self.dab(raster, sample, start + along, selection);
            along += step;
        }
        self.since_dab = length - (along - step);
    }

    /// Stamps one dab at `sample`, `s` along the stroke.
    fn dab(
        &mut self,
        raster: &mut RasterTile2D,
        sample: Sample,
        s: f32,
        selection: Option<&Selection>,
    ) {
        let (mut radius, mut strength) =
            self.tip
                .dab_at(sample.pressure, sample.speed, sample.tilt, self.chance(s));
        radius *= sample.width;
        strength *= sample.alpha;
        let taper = self.taper(s);
        if self.tip.taper_size {
            radius *= taper;
        }
        if self.tip.taper_opacity {
            strength *= taper;
        }
        // Tiny dabs keep their area instead of vanishing between pixels.
        if self.tip.at_least_one {
            radius = radius.max(0.5);
        } else if radius < 0.7 {
            strength *= (radius / 0.7).powi(2);
            radius = 0.7;
        }
        strength *= self.tip.flow;
        let mut at = sample.at;
        // Decorations: each dab smaller, off the line and turned, at
        // random but the same each time the stroke is drawn.
        let roll = |salt: u32| {
            noise(
                self.seed ^ ((s * 16.0) as i32 as u32).wrapping_mul(0x85EB_CA6B),
                salt,
            )
        };
        if self.tip.size_jitter > 0.0 {
            radius *= 1.0 - self.tip.size_jitter.clamp(0.0, 1.0) * roll(21);
        }
        if self.tip.scatter > 0.0 {
            let (turn, far) = (roll(22) * std::f32::consts::TAU, roll(23).sqrt());
            let reach = self.tip.scatter * radius * 2.0 * far;
            at = [at[0] + turn.cos() * reach, at[1] + turn.sin() * reach];
        }
        let mut turn = self.tip.angle.to_radians();
        let pen_way = if self.tip.follow_tilt {
            tilt_turn(sample.lean)
        } else {
            None
        };
        match (pen_way, self.tip.follow) {
            (Some(way), _) => turn += way,
            (None, true) => turn += self.heading,
            (None, false) => {}
        }
        if self.tip.turn_jitter > 0.0 {
            turn += (roll(24) - 0.5) * self.tip.turn_jitter.clamp(0.0, 1.0) * std::f32::consts::TAU;
        }
        let (sin, cos) = turn.sin_cos();
        let [x, y] = at;
        let mode = if self.tip.mix > 0.0 && !self.tip.eraser {
            // The brush picks up the color under it and is reloaded with its
            // own paint, both per distance travelled (not per dab), so the
            // stroke settles at `mix` of the canvas color.
            let moved = self
                .last_dab
                .map_or(radius, |last| distance(last, sample.at));
            self.last_dab = Some(sample.at);
            if let Some((under, alpha)) = average(raster, self.origin(), sample.at, radius) {
                let pick = self.tip.mix * alpha;
                let rate = 1.0 - (-2.0 * moved / (radius * 2.0).max(1.0)).exp();
                for ((carried, under), own) in self.carried.iter_mut().zip(under).zip(self.color) {
                    let target = own + (under - own) * pick;
                    *carried += (target - *carried) * rate;
                }
            }
            Mode::Direct(self.tip_color(self.carried, s))
        } else if self.tip.jitter.tip && !self.tip.eraser {
            Mode::Direct(self.tip_color(self.color, s))
        } else if self.tip.build_up {
            Mode::Accumulate
        } else {
            Mode::Max
        };
        let tip = self.tip;
        // A tip of several pictures takes one of them at random.
        let count = tip.shape_count.max(1);
        let picked = if tip.shape != 0 && count > 1 {
            tip.shape + ((roll(25) * count as f32) as u32).min(count - 1)
        } else {
            tip.shape
        };
        let shaped = shape(picked);
        // A colored picture paints its own colors, each pixel.
        let mode = match &shaped {
            Some(picture) if tip.keep_colors && picture.colors.is_some() && !tip.eraser => {
                self.picture = Some(PictureDab {
                    shape: std::sync::Arc::clone(picture),
                    place: Place::Dab {
                        center: [x, y],
                        radius: radius.max(0.5),
                        turn: [cos, sin],
                    },
                });
                Mode::Picture
            }
            _ => mode,
        };
        // A turned picture reaches to its square's corners.
        let corner = if shaped.is_some() && turn != 0.0 {
            std::f32::consts::SQRT_2
        } else {
            1.0
        };
        let reach = radius * corner + self.tip.aa.edge() + 1.0;
        // Within this distance a round tip covers fully.
        let inner = tip.inner(radius);
        // A picture tip fills its square; a round one, its disc.
        let round = shaped.is_none();
        let falloff = self.falloff.clone();
        let radius_sq = radius * radius;
        let span = move |py: f32| {
            if !round {
                return Some((x - reach, x + reach));
            }
            let dy = py - y;
            let half = (reach * reach - dy * dy).max(0.0).sqrt();
            (half > 0.0).then_some((x - half, x + half))
        };
        self.apply(
            raster,
            [x - reach, y - reach, x + reach, y + reach],
            selection,
            mode,
            strength.min(1.0),
            span,
            |px, py| {
                if let Some(shaped) = &shaped {
                    // Into the picture's own axes, turned back.
                    let (dx, dy) = (px - x, py - y);
                    let (u, v) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                    return shaped.at(u / radius.max(0.5), v / radius.max(0.5)) * strength;
                }
                let d2 = (px - x) * (px - x) + (py - y) * (py - y);
                if d2 < inner * inner {
                    return strength;
                }
                match &falloff {
                    Some(falloff) => falloff.at(d2 / radius_sq) * strength,
                    None => tip.coverage(d2.sqrt(), radius) * strength,
                }
            },
        );
        self.picture = None;
    }

    /// `color` with the tip's color jitter at `s` along the stroke.
    fn tip_color(&self, color: [f32; 3], s: f32) -> [f32; 3] {
        let jitter = self.tip.jitter;
        if !jitter.tip {
            return color;
        }
        let step = (s * 4.0) as u32;
        let chance =
            [11, 12, 13, 14].map(|salt| noise(self.seed ^ step.wrapping_mul(0x27D4_EB2F), salt));
        jittered(
            color,
            self.sub,
            [jitter.hue, jitter.saturation, jitter.value, jitter.sub],
            chance,
        )
    }

    /// Lays coverage from `amount` (per pixel center, already including
    /// strength) over the pixels of `rect`, keeping every touched tile's
    /// old pixels first.
    ///
    /// `span` narrows each row (by its center's y) to the x range the shape
    /// can reach, so the corners of a round dab's square cost nothing.
    /// `peak` is the most any pixel can get: in [`Mode::Max`] a pixel the
    /// stroke already covers that much is left alone without working out
    /// its coverage, so a big hard brush moving a little repaints only its
    /// edge. Big areas are painted on every core, one band of tile rows
    /// each.
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        raster: &mut RasterTile2D,
        rect: [f32; 4],
        selection: Option<&Selection>,
        mode: Mode,
        peak: f32,
        span: impl Fn(f32) -> Option<(f32, f32)> + Sync,
        amount: impl Fn(f32, f32) -> f32 + Sync,
    ) {
        // The layer's size, and the part of it the raster holds.
        let [ox, oy] = self.origin();
        let [width, height] = self
            .part
            .as_ref()
            .map_or([raster.width(), raster.height()], |part| part.layer);
        let x0 = (rect[0].floor().max(0.0) as u32).max(ox);
        let y0 = (rect[1].floor().max(0.0) as u32).max(oy);
        let x1 = (rect[2].ceil().max(0.0) as u32).min(ox + raster.width());
        let y1 = (rect[3].ceil().max(0.0) as u32).min(oy + raster.height());
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let stride = raster.width() as usize * 4;
        let (tip, color, alpha_lock) = (self.tip, self.color, self.alpha_lock);
        // A pixel the stroke covers fully is the paint itself (or nothing,
        // for an eraser): written straight, without blending.
        let solid = (!alpha_lock).then(|| {
            if tip.eraser {
                None
            } else {
                Some(color.map(to_byte))
            }
        });
        let (tx0, tx1) = (x0 / TILE, (x1 - 1) / TILE);
        let (ty0, ty1) = (y0 / TILE, (y1 - 1) / TILE);
        // Drawing part of the stroke again: only the tiles being redrawn.
        let (clip, part) = (self.clip.take(), self.part.clone());
        let kept = part.as_ref().map(|part| &part.tiles);
        let inside = |key: &(u32, u32)| {
            clip.as_ref().is_none_or(|clip| clip.contains(key))
                && kept.is_none_or(|kept| kept.contains(key))
        };
        let missed = |tiles: &std::collections::BTreeSet<(u32, u32)>| {
            !tiles
                .range((ty0, 0)..=(ty1, u32::MAX))
                .any(|(_, tx)| (tx0..=tx1).contains(tx))
        };
        if clip.as_ref().is_some_and(missed) || kept.is_some_and(missed) {
            self.clip = clip;
            return;
        }
        let Some(bytes) = raster.bytes_mut() else {
            self.clip = clip;
            return;
        };
        // Every tile keeps its pixels from before the stroke first.
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                if !inside(&(ty, tx)) {
                    continue;
                }
                self.tiles.entry((ty, tx)).or_insert_with(|| {
                    let rect = [
                        tx * TILE,
                        ty * TILE,
                        TILE.min(width - tx * TILE),
                        TILE.min(height - ty * TILE),
                    ];
                    let mut before = Vec::with_capacity(rect[2] as usize * rect[3] as usize * 4);
                    for line in 0..rect[3] as usize {
                        let at =
                            ((rect[1] - oy) as usize + line) * stride + (rect[0] - ox) as usize * 4;
                        before.extend_from_slice(&bytes[at..at + rect[2] as usize * 4]);
                    }
                    TileState {
                        rect,
                        before,
                        mask: vec![0.0; rect[2] as usize * rect[3] as usize],
                        fresh: None,
                        least: 0.0,
                    }
                });
            }
        }
        // One band per row of tiles: its rows of pixels and its tiles.
        let mut bands: Vec<Band<'_>> = Vec::new();
        let band_start = (ty0 * TILE - oy) as usize * stride;
        let band_end = (((ty1 + 1) * TILE).min(height) - oy) as usize * stride;
        let mut rest = &mut bytes[band_start..band_end];
        for ty in ty0..=ty1 {
            let rows = (TILE.min(height - ty * TILE)) as usize;
            let (band, after) = std::mem::take(&mut rest).split_at_mut(rows * stride);
            rest = after;
            bands.push((ty * TILE, band, Vec::new()));
        }
        for ((ty, tx), state) in self.tiles.range_mut((ty0, tx0)..=(ty1, tx1)) {
            if (tx0..=tx1).contains(tx) && inside(&(*ty, *tx)) {
                bands[(ty - ty0) as usize].2.push(state);
            }
        }
        self.clip.clone_from(&clip);
        let max = matches!(mode, Mode::Max);
        let picture = self.picture.clone();
        let work = |band_y: u32, band: &mut [u8], tiles: &mut [&mut TileState]| {
            // For each tile: how many of its pixels this pass went over, and
            // the least coverage among them.
            let mut seen: Vec<(u32, f32)> = vec![(0, f32::INFINITY); tiles.len()];
            for y in y0.max(band_y)..y1.min(band_y + TILE) {
                let fy = y as f32 + 0.5;
                let Some((from, to)) = span(fy) else {
                    continue;
                };
                // Pixel centers inside [from, to].
                let row_x0 = x0.max((from - 0.5).ceil().max(0.0) as u32);
                let row_x1 = x1.min(((to - 0.5).floor() + 1.0).max(0.0) as u32);
                if row_x0 >= row_x1 {
                    continue;
                }
                let line = (y - band_y) as usize * stride;
                for (index, state) in tiles.iter_mut().enumerate() {
                    let [rx, ry, rw, _] = state.rect;
                    let (sx0, sx1) = (row_x0.max(rx), row_x1.min(rx + rw));
                    if sx0 >= sx1 {
                        continue;
                    }
                    // A tile the stroke covers this much already gets
                    // nothing more from a pen.
                    if max && peak <= state.least {
                        continue;
                    }
                    let local_row = ((y - ry) * rw) as usize;
                    let (mut low, mut high) = (u32::MAX, 0);
                    let mut least = f32::INFINITY;
                    for x in sx0..sx1 {
                        let local = local_row + (x - rx) as usize;
                        let old = state.mask[local];
                        if max && old >= peak {
                            least = least.min(old);
                            continue;
                        }
                        let mut cover = amount(x as f32 + 0.5, fy);
                        if cover <= 0.0 {
                            least = least.min(old);
                            continue;
                        }
                        // Paper grain and the selection are the same for a
                        // pixel all stroke long: a pen's coverage keeps
                        // without them (so it reaches the full strength and
                        // is passed over after), and they shade the pixel.
                        let mut shade = 1.0;
                        if tip.grain > 0.0 {
                            shade = 1.0 - tip.grain * grain_at(x, y);
                        }
                        if let Some(selection) = selection {
                            shade *= selection.at(x, y);
                        }
                        if !max {
                            cover *= shade;
                        }
                        let at = line + (x - ox) as usize * 4;
                        let pixel = match mode {
                            Mode::Max | Mode::Accumulate => {
                                let mask = &mut state.mask[local];
                                *mask = if max {
                                    old.max(cover)
                                } else {
                                    old + (1.0 - old) * cover
                                };
                                least = least.min(*mask);
                                if (*mask - old).abs() < 1e-6 {
                                    continue;
                                }
                                let amount = if max { *mask * shade } else { *mask };
                                let before = &state.before[local * 4..local * 4 + 4];
                                match solid {
                                    Some(paint) if amount >= 1.0 => match paint {
                                        Some([r, g, b]) => [r, g, b, 255],
                                        None => [before[0], before[1], before[2], 0],
                                    },
                                    _ => paint_pixel(before, amount, color, tip.eraser, alpha_lock),
                                }
                            }
                            Mode::Direct(rgb) => {
                                let now = [band[at], band[at + 1], band[at + 2], band[at + 3]];
                                paint_pixel(&now, cover, rgb, tip.eraser, alpha_lock)
                            }
                            Mode::Picture => {
                                let rgb = picture
                                    .as_ref()
                                    .and_then(|dab| dab.color(x as f32 + 0.5, fy))
                                    .unwrap_or(color);
                                let now = [band[at], band[at + 1], band[at + 2], band[at + 3]];
                                paint_pixel(&now, cover, rgb, tip.eraser, alpha_lock)
                            }
                        };
                        // A pixel that comes out the same is not new to the
                        // screen.
                        if band[at..at + 4] == pixel {
                            continue;
                        }
                        band[at..at + 4].copy_from_slice(&pixel);
                        low = low.min(x);
                        high = x + 1;
                    }
                    let tile = &mut seen[index];
                    tile.0 += sx1 - sx0;
                    tile.1 = tile.1.min(least);
                    if high > 0 {
                        state.fresh = Some(union(state.fresh, [low, y, high, y + 1]));
                    }
                }
            }
            // A pen's pass that went over a whole tile knows the least
            // coverage in it.
            if max {
                for (state, (count, least)) in tiles.iter_mut().zip(seen) {
                    if count == state.rect[2] * state.rect[3] && least.is_finite() {
                        state.least = state.least.max(least);
                    }
                }
            }
        };
        // The pixels there is work for: the tiles a pen has not covered
        // this much already. Starting threads costs more than a few tiles'
        // work, so only that much work goes to every core.
        let work_area: usize = bands
            .iter()
            .flat_map(|(_, _, tiles)| tiles.iter())
            .filter(|state| !(max && peak <= state.least))
            .map(|state| {
                let [rx, ry, rw, rh] = state.rect;
                let w = (x1.min(rx + rw)).saturating_sub(x0.max(rx));
                let h = (y1.min(ry + rh)).saturating_sub(y0.max(ry));
                w as usize * h as usize
            })
            .sum();
        let threads = if work_area < 1 << 16 || bands.len() < 2 {
            1
        } else {
            crate::composite::workers()
                .min(bands.len())
                .min(work_area >> 15)
        };
        if threads <= 1 {
            for (band_y, band, mut tiles) in bands {
                work(band_y, band, &mut tiles);
            }
        } else {
            // Bands dealt round, so each core gets some of every part.
            let mut shares: Vec<Vec<Band<'_>>> = (0..threads).map(|_| Vec::new()).collect();
            for (index, band) in bands.into_iter().enumerate() {
                shares[index % threads].push(band);
            }
            let work = &work;
            std::thread::scope(|scope| {
                for share in shares {
                    scope.spawn(move || {
                        for (band_y, band, mut tiles) in share {
                            work(band_y, band, &mut tiles);
                        }
                    });
                }
            });
        }
        self.dirty = Some(union(self.dirty, [x0, y0, x1, y1]));
    }

    /// The rectangle `[x0, y0, x1, y1]` (layer pixels) painted since the
    /// last call.
    pub fn take_dirty(&mut self) -> Option<[u32; 4]> {
        for tile in self.tiles.values_mut() {
            tile.fresh = None;
        }
        self.dirty.take()
    }

    /// The rectangles `[x0, y0, x1, y1]` (layer pixels) whose pixels
    /// changed since the last call: in each tile, just where it changed,
    /// side by side whole ones joined. A big brush moving a little changes
    /// its rim, so this is far less than the square around it that
    /// [`Self::take_dirty`] gives.
    pub fn take_dirty_tiles(&mut self) -> Vec<[u32; 4]> {
        self.dirty = None;
        let mut out: Vec<[u32; 4]> = Vec::new();
        for tile in self.tiles.values_mut() {
            let Some(rect) = tile.fresh.take() else {
                continue;
            };
            // Tiles come row by row, left to right: join a neighbor of the
            // same height.
            match out.last_mut() {
                Some(last) if last[1] == rect[1] && last[3] == rect[3] && last[2] == rect[0] => {
                    last[2] = rect[2];
                }
                _ => out.push(rect),
            }
        }
        out
    }

    /// Ends the stroke: the undo step holding the tiles it changed.
    #[must_use]
    pub fn finish(self, raster: &RasterTile2D, label: &str) -> RasterEdit {
        let patches = self
            .tiles
            .into_values()
            .filter_map(|tile| RasterPatch::capture(raster, tile.rect, tile.before))
            .filter(|patch| patch.before != patch.after)
            .collect();
        RasterEdit::new(self.layer, label, patches)
    }
}

/// Where the row at `y` crosses the capsule of radius `reach` around the
/// segment from `a` to `b`: the x range, or `None` when it misses. The
/// capsule is convex, so this is the span of its two end discs and the band
/// between them.
fn capsule_span(a: [f32; 2], b: [f32; 2], reach: f32, y: f32) -> Option<(f32, f32)> {
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for [cx, cy] in [a, b] {
        let dy = y - cy;
        let half_sq = reach * reach - dy * dy;
        if half_sq >= 0.0 {
            let half = half_sq.sqrt();
            low = low.min(cx - half);
            high = high.max(cx + half);
        }
    }
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx.hypot(dy);
    if length > 1e-6 && dy.abs() > 1e-6 {
        // The band: |cross(p - a, d)| <= reach * length and
        // 0 <= dot(p - a, d) <= length^2, each linear in x on this row.
        let ry = y - a[1];
        let mut from = f32::NEG_INFINITY;
        let mut to = f32::INFINITY;
        // cross = (px - ax) * dy - ry * dx, within +-reach * length.
        let c = [
            (-reach * length + ry * dx) / dy,
            (reach * length + ry * dx) / dy,
        ];
        from = from.max(c[0].min(c[1]));
        to = to.min(c[0].max(c[1]));
        if dx.abs() > 1e-6 {
            // dot = (px - ax) * dx + ry * dy, within 0..length^2.
            let d = [(-ry * dy) / dx, (length * length - ry * dy) / dx];
            from = from.max(d[0].min(d[1]));
            to = to.min(d[0].max(d[1]));
        } else if !(0.0..=length * length).contains(&(ry * dy)) {
            to = f32::NEG_INFINITY;
        }
        if from <= to {
            low = low.min(from + a[0]);
            high = high.max(to + a[0]);
        }
    } else if length > 1e-6 && (y - a[1]).abs() <= reach {
        // A level segment: the whole stretch between the ends.
        low = low.min(a[0].min(b[0]));
        high = high.max(a[0].max(b[0]));
    }
    (low <= high).then_some((low, high))
}

fn union(rect: Option<[u32; 4]>, [x0, y0, x1, y1]: [u32; 4]) -> [u32; 4] {
    match rect {
        Some([a, b, c, d]) => [a.min(x0), b.min(y0), c.max(x1), d.max(y1)],
        None => [x0, y0, x1, y1],
    }
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn length(path: &[Sample]) -> f32 {
    path.windows(2)
        .map(|pair| distance(pair[0].at, pair[1].at))
        .sum()
}

/// The average color (straight sRGB) and alpha of the pixels under a disc.
/// `raster` holds the layer from pixel `origin`.
fn average(
    raster: &RasterTile2D,
    origin: [u32; 2],
    center: [f32; 2],
    radius: f32,
) -> Option<([f32; 3], f32)> {
    let bytes = raster.bytes()?;
    let (width, height) = (raster.width() as i64, raster.height() as i64);
    let step = ((radius / 4.0).floor() as i64).max(1);
    let reach = radius.ceil() as i64;
    let (cx, cy) = (
        center[0] as i64 - i64::from(origin[0]),
        center[1] as i64 - i64::from(origin[1]),
    );
    let mut sum = [0.0_f32; 4];
    let mut count = 0.0;
    let mut y = cy - reach;
    while y <= cy + reach {
        let mut x = cx - reach;
        while x <= cx + reach {
            if x >= 0 && y >= 0 && x < width && y < height {
                let at = ((y * width + x) * 4) as usize;
                let alpha = f32::from(bytes[at + 3]) / 255.0;
                for channel in 0..3 {
                    sum[channel] += f32::from(bytes[at + channel]) / 255.0 * alpha;
                }
                sum[3] += alpha;
                count += 1.0;
            }
            x += step;
        }
        y += step;
    }
    if count <= 0.0 || sum[3] <= 1e-4 {
        return Some(([0.0; 3], 0.0));
    }
    Some((
        [sum[0] / sum[3], sum[1] / sum[3], sum[2] / sum[3]],
        sum[3] / count,
    ))
}

/// Bytes to 0 to 1, as `f32::from(byte) / 255.0` gives them.
fn unit(byte: u8) -> f32 {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| i as f32 / 255.0))[usize::from(byte)]
}

/// 0 to 1 to a byte, rounded to the nearest (without the slow library
/// rounding a pixel loop cannot afford).
fn to_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// The pixel `before` becomes under a stroke covering it by `amount`: the
/// paint laid over it (`BlendMode::Normal`), taken out of it (an eraser),
/// or mixed into its color (locked alpha).
fn paint_pixel(
    before: &[u8],
    amount: f32,
    color: [f32; 3],
    eraser: bool,
    alpha_lock: bool,
) -> [u8; 4] {
    if amount <= 0.0 {
        return [before[0], before[1], before[2], before[3]];
    }
    let below = unit(before[3]);
    if eraser {
        return [
            before[0],
            before[1],
            before[2],
            to_byte(below * (1.0 - amount)),
        ];
    }
    if alpha_lock {
        let mix = |channel: usize| {
            let old = unit(before[channel]);
            old + (color[channel] - old) * amount
        };
        return [to_byte(mix(0)), to_byte(mix(1)), to_byte(mix(2)), before[3]];
    }
    // Straight color over straight color.
    let keep = below * (1.0 - amount);
    let alpha = amount + keep;
    let scale = 1.0 / alpha;
    let channel = |index: usize| (amount * color[index] + keep * unit(before[index])) * scale;
    [
        to_byte(channel(0)),
        to_byte(channel(1)),
        to_byte(channel(2)),
        to_byte(alpha),
    ]
}

// ----- Finishing a path ---------------------------------------------------------

/// The path without the little hooks a pen leaves when it touches down or
/// lifts: a last (or first) stretch shorter than the brush that turns back
/// on the line.
fn trim_hooks(samples: &[Sample], size: f32) -> Vec<Sample> {
    let mut path: Vec<Sample> = Vec::with_capacity(samples.len());
    for sample in samples {
        match path.last_mut() {
            Some(last) if distance(last.at, sample.at) < 0.35 => {
                last.pressure = sample.pressure;
                last.speed = sample.speed;
                last.width = sample.width;
                last.alpha = sample.alpha;
            }
            _ => path.push(*sample),
        }
    }
    if path.len() < 5 {
        return path;
    }
    let hook = (size * 0.75).max(3.0);
    path = cut_hook(path, hook);
    path.reverse();
    path = cut_hook(path, hook);
    path.reverse();
    path
}

/// Cuts a hook off the end of `path`.
fn cut_hook(mut path: Vec<Sample>, hook: f32) -> Vec<Sample> {
    let last = path.len() - 1;
    let mut tail = 0.0;
    let mut i = last;
    while i > 0 && tail < hook {
        tail += distance(path[i].at, path[i - 1].at);
        i -= 1;
    }
    let mut j = i;
    let mut before = 0.0;
    while j > 0 && before < hook * 2.0 {
        before += distance(path[j].at, path[j - 1].at);
        j -= 1;
    }
    if i == 0 || j == i || before < hook {
        return path;
    }
    let way = [path[i].at[0] - path[j].at[0], path[i].at[1] - path[j].at[1]];
    let end = [
        path[last].at[0] - path[i].at[0],
        path[last].at[1] - path[i].at[1],
    ];
    let (a, b) = (way[0].hypot(way[1]), end[0].hypot(end[1]));
    if a > 0.5 && b > 0.5 && (way[0] * end[0] + way[1] * end[1]) / (a * b) < -0.2 {
        path.truncate(i + 1);
    }
    path
}

/// The path resampled every `step` pixels along its length.
fn resample(path: &[Sample], step: f32) -> Vec<Sample> {
    let Some(first) = path.first() else {
        return Vec::new();
    };
    let mut out = vec![*first];
    let mut since = 0.0;
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = distance(a.at, b.at);
        if length <= 0.0 {
            continue;
        }
        let mut along = step - since;
        while along <= length {
            let t = along / length;
            out.push(Sample {
                at: [
                    a.at[0] + (b.at[0] - a.at[0]) * t,
                    a.at[1] + (b.at[1] - a.at[1]) * t,
                ],
                pressure: a.pressure + (b.pressure - a.pressure) * t,
                speed: a.speed + (b.speed - a.speed) * t,
                tilt: a.tilt + (b.tilt - a.tilt) * t,
                lean: between(a.lean, b.lean, t),
                width: a.width + (b.width - a.width) * t,
                alpha: a.alpha + (b.alpha - a.alpha) * t,
            });
            along += step;
        }
        since = length - (along - step);
    }
    if let Some(last) = path.last()
        && out
            .last()
            .is_some_and(|end| distance(end.at, last.at) > 1e-3)
    {
        out.push(*last);
    }
    out
}

/// Post correction: the path resampled evenly, its sharp corners found,
/// and everything between them smoothed along its length by `level` (1 to
/// 10): a gaussian a few pixels wide that grows with the level and the
/// brush. Ends and corners stay where they were.
fn correct(path: &[Sample], level: u32, size: f32) -> Vec<Sample> {
    let step = (size * 0.05).clamp(0.75, 8.0);
    let points = resample(path, step);
    let count = points.len();
    if count < 5 {
        return points;
    }
    // Corners: a turn of more than about 65 degrees between arms at least
    // a brush wide, the sharpest turn around it, found on a lightly smoothed
    // copy so that tremor does not count as corners.
    let calm = gaussian(&points, &vec![false; count], (size * 0.2).max(1.5) / step);
    // At least three points, but never more than a third of a short
    // stroke (`clamp` would panic when that third is under three).
    let reach = ((size.max(6.0) / step).ceil() as usize)
        .max(3)
        .min(count / 3 + 1);
    let turn = |i: usize| {
        let (a, b, c) = (calm[i - reach].at, calm[i].at, calm[i + reach].at);
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        let (lu, lv) = (u[0].hypot(u[1]), v[0].hypot(v[1]));
        if lu < 1e-3 || lv < 1e-3 {
            0.0
        } else {
            ((u[0] * v[0] + u[1] * v[1]) / (lu * lv))
                .clamp(-1.0, 1.0)
                .acos()
        }
    };
    let mut fixed = vec![false; count];
    if count > reach * 2 {
        let turns: Vec<f32> = (0..count)
            .map(|i| {
                if i >= reach && i + reach < count {
                    turn(i)
                } else {
                    0.0
                }
            })
            .collect();
        for i in reach..count - reach {
            let local = turns[i - reach..=i + reach]
                .iter()
                .copied()
                .fold(0.0, f32::max);
            if turns[i] > 1.13 && turns[i] >= local {
                fixed[i] = true;
            }
        }
    }
    let sigma = level.min(10) as f32 * 0.5 * (size * 0.12).max(1.0);
    gaussian(&points, &fixed, sigma / step)
}

/// Gaussian smoothing of evenly spaced points, `sigma` measured in points.
/// The ends and `fixed` points stay put; each run between them is mirrored
/// through its ends, so the line is not pulled toward them.
fn gaussian(points: &[Sample], fixed: &[bool], sigma: f32) -> Vec<Sample> {
    let count = points.len();
    if sigma <= 0.0 || count < 3 {
        return points.to_vec();
    }
    let reach = (sigma * 3.0).ceil() as isize;
    let weights: Vec<f32> = (-reach..=reach)
        .map(|k| (-((k * k) as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let anchors: Vec<usize> = (0..count)
        .filter(|i| *i == 0 || *i == count - 1 || fixed[*i])
        .collect();
    let mut out = points.to_vec();
    for run in anchors.windows(2) {
        let (a, b) = (run[0] as isize, run[1] as isize);
        let mirrored = |anchor: isize, other: isize| {
            let (p, q) = (
                points[anchor as usize].at,
                points[other.clamp(a, b) as usize].at,
            );
            [2.0 * p[0] - q[0], 2.0 * p[1] - q[1]]
        };
        for i in a + 1..b {
            let mut sum = [0.0_f32; 2];
            let mut total = 0.0;
            for (offset, weight) in (-reach..=reach).zip(&weights) {
                let j = i + offset;
                let at = if j < a {
                    mirrored(a, 2 * a - j)
                } else if j > b {
                    mirrored(b, 2 * b - j)
                } else {
                    points[j as usize].at
                };
                sum[0] += at[0] * weight;
                sum[1] += at[1] * weight;
                total += weight;
            }
            out[i as usize].at = [sum[0] / total, sum[1] / total];
        }
    }
    out
}

/// Carries a quick stroke on along `velocity` (layer pixels per second),
/// so a flick runs out into a fine point (the end taper thins it).
fn flick(path: &mut Vec<Sample>, velocity: [f32; 2], size: f32) {
    let Some(last) = path.last().copied() else {
        return;
    };
    let speed = velocity[0].hypot(velocity[1]);
    if speed < 1.0 {
        return;
    }
    let reach = (speed * 0.02).min(size * 4.0 + 16.0).min(120.0);
    let direction = [velocity[0] / speed, velocity[1] / speed];
    let steps = reach.ceil().max(1.0) as usize;
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        path.push(Sample {
            at: [
                last.at[0] + direction[0] * reach * t,
                last.at[1] + direction[1] * reach * t,
            ],
            pressure: last.pressure * (1.0 - 0.5 * t),
            speed: last.speed,
            tilt: last.tilt,
            lean: last.lean,
            width: last.width,
            alpha: last.alpha,
        });
    }
}

/// A smooth curve through the samples (a centripetal Catmull-Rom spline,
/// which never loops or overshoots), sampled about every `step` pixels.
/// Sharp turns between longer stretches stay sharp.
fn spline(path: &[Sample], step: f32) -> Vec<Sample> {
    let count = path.len();
    if count < 3 {
        return path.to_vec();
    }
    let corner = |i: usize| {
        if i == 0 || i + 1 >= count {
            return true;
        }
        let (a, b, c) = (path[i - 1].at, path[i].at, path[i + 1].at);
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        let (lu, lv) = (u[0].hypot(u[1]), v[0].hypot(v[1]));
        lu >= 3.0 && lv >= 3.0 && (u[0] * v[0] + u[1] * v[1]) / (lu * lv) < -0.17
    };
    let mirror = |p: [f32; 2], q: [f32; 2]| [2.0 * p[0] - q[0], 2.0 * p[1] - q[1]];
    let mut out = vec![path[0]];
    for i in 0..count - 1 {
        let (p1, p2) = (path[i].at, path[i + 1].at);
        let p0 = if corner(i) {
            mirror(p1, p2)
        } else {
            path[i - 1].at
        };
        let p3 = if corner(i + 1) {
            mirror(p2, p1)
        } else {
            path[i + 2].at
        };
        let steps = (distance(p1, p2) / step.max(0.25)).ceil().max(1.0) as usize;
        for step in 1..=steps {
            let u = step as f32 / steps as f32;
            out.push(Sample {
                at: catmull_rom([p0, p1, p2, p3], u),
                pressure: path[i].pressure + (path[i + 1].pressure - path[i].pressure) * u,
                speed: path[i].speed + (path[i + 1].speed - path[i].speed) * u,
                tilt: path[i].tilt + (path[i + 1].tilt - path[i].tilt) * u,
                lean: between(path[i].lean, path[i + 1].lean, u),
                width: path[i].width + (path[i + 1].width - path[i].width) * u,
                alpha: path[i].alpha + (path[i + 1].alpha - path[i].alpha) * u,
            });
        }
    }
    out
}

/// A point `u` (0 to 1) of the way from `p1` to `p2` on a centripetal
/// Catmull-Rom spline.
fn catmull_rom([p0, p1, p2, p3]: [[f32; 2]; 4], u: f32) -> [f32; 2] {
    let knot = |a: [f32; 2], b: [f32; 2]| distance(a, b).sqrt().max(1e-4);
    let t1 = knot(p0, p1);
    let t2 = t1 + knot(p1, p2);
    let t3 = t2 + knot(p2, p3);
    let t = t1 + (t2 - t1) * u;
    let lerp = |a: [f32; 2], b: [f32; 2], ta: f32, tb: f32| {
        let w = (t - ta) / (tb - ta);
        [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w]
    };
    let a1 = lerp(p0, p1, 0.0, t1);
    let a2 = lerp(p1, p2, t1, t2);
    let a3 = lerp(p2, p3, t2, t3);
    let b1 = lerp(a1, a2, 0.0, t2);
    let b2 = lerp(a2, a3, t1, t3);
    lerp(b1, b2, t1, t2)
}

// ----- Stabilization ------------------------------------------------------------------

/// Smooths the pointer: the brush follows it through a time-based filter
/// (`level` 0 follows exactly, 100 trails far behind). With adjust by speed,
/// the filter loosens as the pen speeds up, so quick lines stay snappy while
/// slow ones lose their tremor. However fast the pen moves, the brush never
/// trails it by more than [`Stabilizer::most_behind`], and when the pen
/// lifts the line finishes along the pen's own last stretch of path.
#[derive(Clone, Debug, PartialEq)]
pub struct Stabilizer {
    level: u32,
    by_speed: bool,
    at: Option<[f32; 2]>,
    raw: Option<[f32; 2]>,
    speed: f32,
    /// Screen points per layer pixel, as last told.
    scale: f32,
    /// The pen's recent raw points, newest last, for finishing along them.
    trail: std::collections::VecDeque<[f32; 2]>,
}

impl Stabilizer {
    /// A stabilizer of `level` 0 to 100.
    #[must_use]
    pub fn new(level: u32, by_speed: bool) -> Self {
        Self {
            level: level.min(100),
            by_speed,
            at: None,
            raw: None,
            speed: 0.0,
            scale: 1.0,
            trail: std::collections::VecDeque::new(),
        }
    }

    /// The farthest the brush trails the pen, in screen points: a little
    /// more with each level.
    fn most_behind(&self) -> f32 {
        10.0 + self.level as f32 * 1.5
    }

    /// The pointer's recent speed, in screen points per second.
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// The smoothed position for a raw sample (layer pixels). `scale` is
    /// screen points per layer pixel (the zoom) and `dt` the seconds since
    /// the previous sample.
    pub fn sample(&mut self, raw: [f32; 2], scale: f32, dt: f32) -> [f32; 2] {
        let dt = dt.clamp(1e-4, 0.1);
        if let Some(previous) = self.raw {
            let now = distance(previous, raw) * scale.max(1e-3) / dt;
            self.speed = self.speed * 0.6 + now * 0.4;
        }
        self.raw = Some(raw);
        self.scale = scale.max(1e-3);
        self.trail.push_back(raw);
        if self.trail.len() > 256 {
            self.trail.pop_front();
        }
        let mut level = self.level as f32;
        if self.by_speed {
            let fast = ((self.speed - 150.0) / 1350.0).clamp(0.0, 1.0);
            level *= 1.0 - 0.9 * fast;
        }
        let lag = level * 0.004;
        let follow = if lag <= 0.0 {
            1.0
        } else {
            1.0 - (-dt / lag).exp()
        };
        let mut next = match self.at {
            Some(at) => [
                at[0] + (raw[0] - at[0]) * follow,
                at[1] + (raw[1] - at[1]) * follow,
            ],
            None => raw,
        };
        // Never too far behind: pulled toward the pen to at most that.
        let most = self.most_behind() / self.scale;
        let behind = distance(next, raw);
        if behind > most {
            let keep = most / behind;
            next = [
                raw[0] + (next[0] - raw[0]) * keep,
                raw[1] + (next[1] - raw[1]) * keep,
            ];
        }
        self.at = Some(next);
        next
    }

    /// Points that close the gap to `raw` when the pen lifts: along the
    /// pen's own last points from the one nearest the brush, so the line
    /// follows where the pen went instead of cutting straight across.
    pub fn catch_up(&mut self, raw: [f32; 2]) -> Vec<[f32; 2]> {
        let Some(at) = self.at else {
            return vec![raw];
        };
        self.trail.push_back(raw);
        // The raw point nearest the brush, among the newest ones.
        let nearest = self
            .trail
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| distance(**a, at).total_cmp(&distance(**b, at)))
            .map_or(self.trail.len() - 1, |(index, _)| index);
        let mut route = vec![at];
        route.extend(self.trail.iter().skip(nearest + 1).copied());
        let mut points = Vec::new();
        for pair in route.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let steps = ((distance(from, to) / 2.0).ceil() as usize).clamp(1, 48);
            points.extend((1..=steps).map(|step| {
                let t = step as f32 / steps as f32;
                [
                    from[0] + (to[0] - from[0]) * t,
                    from[1] + (to[1] - from[1]) * t,
                ]
            }));
        }
        if points.last() != Some(&raw) {
            points.push(raw);
        }
        self.at = Some(raw);
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{Arena, ComponentData, ComponentKind, Entity, PixelFormat, UndoStack};

    fn layer(width: u32, height: u32) -> RasterTile2D {
        RasterTile2D::new(width, height, PixelFormat::Rgba8).unwrap()
    }

    fn alpha(raster: &RasterTile2D, x: u32, y: u32) -> u8 {
        raster.bytes().unwrap()[((y * raster.width() + x) * 4 + 3) as usize]
    }

    fn pixel(raster: &RasterTile2D, x: u32, y: u32) -> [u8; 4] {
        let at = (y * raster.width() + x) as usize * 4;
        raster.bytes().unwrap()[at..at + 4].try_into().unwrap()
    }

    fn flat_pen(size: f32) -> Tip {
        Tip {
            size,
            size_by: Dynamics::NONE,
            ..Tip::default()
        }
    }

    /// Ink painted across row `y` from `x0` to `x1`, as total alpha per
    /// column: a line's width profile.
    fn widths(raster: &RasterTile2D, columns: std::ops::Range<u32>) -> Vec<u32> {
        columns
            .map(|x| {
                (0..raster.height())
                    .map(|y| u32::from(alpha(raster, x, y)))
                    .sum()
            })
            .collect()
    }

    #[test]
    fn a_picture_shaped_tip_stamps_its_shape() {
        // A plus sign, dark on white.
        let mut pixels = [255_u8, 255, 255, 255].repeat(9 * 9);
        for i in 0..9 {
            for (x, y) in [(4, i), (i, 4)] {
                pixels[((y * 9 + x) * 4) as usize..][..3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let shape = TipShape::from_rgba("Plus test", &pixels, 9, 9).unwrap();
        assert!(
            shape.at(0.0, 0.0) > 0.9 && shape.at(0.8, 0.8) < 0.1,
            "the middle covers, the corners do not"
        );
        let id = register_shape(shape);
        assert_eq!(
            super::shape(id).map(|shape| shape.name.clone()).as_deref(),
            Some("Plus test")
        );
        let tip = Tip {
            size: 18.0,
            shape: id,
            spacing: 2.0,
            size_by: Dynamics::NONE,
            ..Tip::default()
        };
        assert!(tip.dabbed());
        assert_eq!(
            Tip::from_text(&tip.to_text()).shape,
            id,
            "the shape is kept by name"
        );
        let mut raster = RasterTile2D::new(40, 40, PixelFormat::Rgba8).unwrap();
        let mut stroke = Stroke::new(EntityId::NIL, tip, [0.0, 0.0, 0.0], false);
        stroke.to(&mut raster, [20.0, 20.0], 1.0, None);
        stroke.end(&mut raster, Finish::default(), None);
        let alpha = |x: u32, y: u32| raster.bytes().unwrap()[((y * 40 + x) * 4 + 3) as usize];
        assert!(alpha(20, 14) > 100, "the plus reaches up");
        assert!(alpha(14, 14) < 30, "but not into the corner");
    }

    impl Tip {
        /// This tip with Turn with pen tilt switched on.
        fn with_tilt_turning(mut self) -> Self {
            self.follow_tilt = true;
            self
        }
    }

    /// Tilt vectors give the angle they point in, short or broken ones give
    /// nothing, and symmetry copies carry the tilt along with the position.
    #[test]
    fn tilt_vectors_become_dab_angles() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let angle_is = |lean: [f32; 2], want: f32| {
            let got = tilt_turn(lean).expect("a usable tilt");
            assert!((got - want).abs() < 1e-5, "{lean:?} gave {got}, not {want}");
        };
        for unusable in [
            [0.0, 0.0],
            [0.02, 0.01],
            [f32::NAN, 0.5],
            [0.4, f32::INFINITY],
        ] {
            assert_eq!(tilt_turn(unusable), None, "{unusable:?}");
        }
        angle_is([0.7, 0.0], 0.0);
        angle_is([0.2, 0.2], FRAC_PI_4);
        angle_is([0.0, 0.25], FRAC_PI_2);
        angle_is([-0.05, 0.0], PI);

        let original = Sample {
            at: [30.0, 5.0],
            pressure: 0.8,
            speed: 0.2,
            tilt: 0.4,
            lean: [0.3, -0.2],
            width: 1.0,
            alpha: 1.0,
        };
        // A vertical mirror at x = 50 flips x of both place and tilt.
        let mirrored = original.through(&[-1.0, 0.0, 0.0, 1.0, 100.0, 0.0]);
        assert_eq!(mirrored.at, [70.0, 5.0]);
        assert_eq!(mirrored.lean, [-0.3, -0.2]);
        assert_eq!(mirrored.pressure, original.pressure);
        // A quarter turn with an offset: the offset moves the place only.
        let turned = original.through(&[0.0, -1.0, 1.0, 0.0, 7.0, 0.0]);
        assert_eq!(turned.at, [2.0, 30.0]);
        assert_eq!(turned.lean, [0.2, 0.3]);

        // The setting is saved, and older text without it reads as off.
        let on = Tip {
            size: 33.0,
            ..Default::default()
        }
        .with_tilt_turning();
        let text = on.to_text();
        assert!(Tip::from_text(&text).follow_tilt);
        let pairs: Vec<&str> = text.split(';').collect();
        let older: Vec<&str> = pairs
            .iter()
            .copied()
            .filter(|pair| !pair.starts_with("follow_tilt="))
            .collect();
        assert_eq!(older.len() + 1, pairs.len(), "the key was written once");
        let reread = Tip::from_text(&older.join(";"));
        assert!(!reread.follow_tilt);
        assert_eq!(reread.size, 33.0, "the rest still reads");
    }

    #[test]
    fn a_flat_tip_turns_with_the_pens_tilt() {
        // A one pixel black bar across the middle of a white 9 by 9 tip.
        let mut rgba = Vec::with_capacity(9 * 9 * 4);
        for row in 0..9 {
            for _ in 0..9 {
                let shade = if row == 4 { 0 } else { 255 };
                rgba.extend_from_slice(&[shade, shade, shade, 255]);
            }
        }
        let bar = register_shape(TipShape::from_rgba("Tilt bar", &rgba, 9, 9).unwrap());
        // One dab at the middle of a 40 by 40 layer; answers its alpha.
        let dab = |follow_tilt: bool, lean: [f32; 2]| -> Vec<u8> {
            let tip = Tip {
                size: 18.0,
                shape: bar,
                spacing: 2.0,
                size_by: Dynamics::NONE,
                follow_tilt,
                ..Default::default()
            };
            let mut layer = RasterTile2D::new(40, 40, PixelFormat::Rgba8).unwrap();
            let mut stroke = Stroke::new(EntityId::NIL, tip, [0.0; 3], false);
            stroke.set_lean(lean);
            stroke.to(&mut layer, [20.0, 20.0], 1.0, None);
            stroke.end(&mut layer, Finish::default(), None);
            layer
                .bytes()
                .unwrap()
                .iter()
                .skip(3)
                .step_by(4)
                .copied()
                .collect()
        };
        let at = |alpha: &[u8], x: usize, y: usize| alpha[y * 40 + x];
        // Tilted toward +y, the horizontal bar stands upright.
        let upright = dab(true, [0.0, 0.6]);
        assert!(at(&upright, 20, 14) > 100, "reaches up");
        assert!(at(&upright, 14, 20) < 30, "no longer reaches left");
        // With the option off, or a vertical pen, it stays horizontal.
        for lying in [dab(false, [0.0, 0.6]), dab(true, [0.0, 0.0])] {
            assert!(at(&lying, 14, 20) > 100, "reaches left");
            assert!(at(&lying, 20, 14) < 30, "does not reach up");
        }
    }

    #[test]
    fn lifting_the_pen_redraws_only_the_ends_and_looks_the_same() {
        // A long wavy stroke with tapers by speed, as Sue Paint's pens.
        let draw = |whole: bool| {
            let mut raster = layer(1200, 300);
            let tip = Tip {
                taper_start: 20.0,
                taper_end: 20.0,
                taper_by_speed: true,
                ..flat_pen(8.0)
            };
            let mut stroke = Stroke::new(EntityId::new(), tip, [0.1, 0.2, 0.3], false);
            stroke.whole = whole;
            for step in 0..=400 {
                let x = 20.0 + step as f32 * 2.9;
                stroke.set_speed(0.8);
                stroke.to(&mut raster, [x, 150.0 + (x / 60.0).sin() * 80.0], 1.0, None);
            }
            let finish = Finish::default();
            stroke.end(&mut raster, finish, None);
            let restored = stroke.tiles.len();
            (raster, restored)
        };
        let (quick, _) = draw(false);
        let (full, _) = draw(true);
        let (a, b) = (quick.bytes().unwrap(), full.bytes().unwrap());
        // The tapered ends come out as a whole redraw makes them (within
        // a few levels of 255).
        let worst_in = |columns: std::ops::Range<usize>| {
            a.as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0)
                .enumerate()
                .filter(|(index, _)| columns.contains(&(index % 1200)))
                .map(|(_, (x, y))| {
                    x.iter()
                        .zip(y)
                        .map(|(p, q)| p.abs_diff(*q))
                        .max()
                        .unwrap_or(0)
                })
                .max()
                .unwrap_or(0)
        };
        assert!(worst_in(0..60) <= 8, "the start: {}", worst_in(0..60));
        assert!(
            worst_in(1150..1200) <= 8,
            "the end: {}",
            worst_in(1150..1200)
        );
        // The middle stays as it was drawn: a whole redraw only smooths a
        // few edge pixels of it differently.
        let moved = a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .filter(|(x, y)| x[3].abs_diff(y[3]) > 20)
            .count();
        let inked = a.as_chunks::<4>().0.iter().filter(|x| x[3] > 0).count();
        assert!(moved * 100 < inked, "{moved} of {inked} pixels");
        // And the ends did taper: the first pixels are thinner than the
        // middle.
        let ink = |x: u32| (0..300).filter(|y| alpha(&quick, x, *y) > 128).count();
        assert!(ink(24) < ink(600), "{} then {}", ink(24), ink(600));
    }

    #[test]
    fn a_reshaped_stroke_lies_along_its_new_path_only() {
        let mut raster = layer(120, 120);
        let mut stroke = Stroke::new(EntityId::new(), flat_pen(6.0), [0.0, 0.0, 0.0], false);
        // A wavy line, drawn.
        for step in 0..=50 {
            let x = 10.0 + step as f32 * 2.0;
            stroke.to(&mut raster, [x, 60.0 + (x / 8.0).sin() * 20.0], 1.0, None);
        }
        assert!(alpha(&raster, 63, 79) > 100, "the wave dips");
        // Straightened: only the straight line is left.
        let path: Vec<[f32; 2]> = (0..=100).map(|step| [10.0 + step as f32, 60.0]).collect();
        stroke.reshape(&mut raster, &path, None);
        stroke.end(&mut raster, Finish::default(), None);
        assert_eq!(alpha(&raster, 63, 79), 0, "the wave is gone");
        assert!(alpha(&raster, 60, 60) > 200, "the line is drawn");
        assert!(stroke.samples().len() > 50, "the stroke is the new path");
    }

    #[test]
    fn a_tap_leaves_a_dot_as_large_as_the_brush() {
        let mut raster = layer(64, 64);
        let tip = Tip {
            taper_start: 20.0,
            taper_end: 20.0,
            ..flat_pen(16.0)
        };
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0, 0.0, 0.0], false);
        stroke.to(&mut raster, [32.0, 32.0], 1.0, None);
        stroke.end(&mut raster, Finish::default(), None);
        assert!(alpha(&raster, 32, 32) > 200, "the middle is inked");
        assert!(alpha(&raster, 32, 26) > 100, "out to the brush's size");
        assert_eq!(alpha(&raster, 32, 12), 0, "and no further");
    }

    #[test]
    fn a_ribbon_lies_along_the_stroke_round_its_bend() {
        let mut raster = layer(120, 120);
        let tip = Tip {
            size: 20.0,
            spacing: 1.0,
            shape: crate::decoration::shape("Rope"),
            ribbon: true,
            ..Tip::default()
        };
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0, 0.0, 0.0], false);
        // Across, then down: an L.
        for point in [[10.0, 20.0], [100.0, 20.0], [100.0, 110.0]] {
            stroke.to(&mut raster, point, 1.0, None);
        }
        stroke.end(&mut raster, Finish::default(), None);
        let band = |x0: u32, x1: u32, y0: u32, y1: u32| {
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|(x, y)| alpha(&raster, *x, *y) > 0)
                .count()
        };
        assert!(band(20, 90, 10, 31) > 300, "along the first leg");
        assert!(band(90, 111, 30, 100) > 300, "along the second, turned");
        assert_eq!(band(20, 80, 40, 110), 0, "nothing off the line");
    }

    #[test]
    fn a_pen_bouncing_on_the_tablet_leaves_no_dot() {
        let tip = flat_pen(16.0);
        // Down and up in a few thousandths of a second: a bounce.
        let mut raster = layer(64, 64);
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0, 0.0, 0.0], false);
        stroke.to(&mut raster, [32.0, 32.0], 0.6, None);
        stroke.set_held(0.008);
        stroke.end(&mut raster, Finish::default(), None);
        assert_eq!(alpha(&raster, 32, 32), 0, "nothing left");
        // A real tap, held a tenth of a second, still leaves its dot.
        let mut raster = layer(64, 64);
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0, 0.0, 0.0], false);
        stroke.to(&mut raster, [32.0, 32.0], 0.6, None);
        stroke.set_held(0.1);
        stroke.end(&mut raster, Finish::default(), None);
        assert!(alpha(&raster, 32, 32) > 200);
    }

    #[test]
    fn a_pen_reaches_its_opacity_once_however_often_it_crosses() {
        let mut raster = layer(64, 64);
        let tip = Tip {
            opacity: 0.5,
            ..flat_pen(10.0)
        };
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0, 0.0, 0.0], false);
        for point in [[10.0, 32.0], [54.0, 32.0], [10.0, 32.0], [54.0, 32.0]] {
            stroke.to(&mut raster, point, 1.0, None);
        }
        assert_eq!(alpha(&raster, 32, 32), 128, "half opacity, not built up");
        assert_eq!(alpha(&raster, 32, 2), 0, "outside the tip");
        assert!(stroke.take_dirty().is_some());
        assert!(stroke.take_dirty().is_none());
        assert!(
            stroke.take_dirty_tiles().is_empty(),
            "taken with the square"
        );
        stroke.to(&mut raster, [30.0, 10.0], 1.0, None);
        let tiles = stroke.take_dirty_tiles();
        assert!(!tiles.is_empty());
        assert!(stroke.take_dirty_tiles().is_empty());
    }

    #[test]
    fn lines_are_gapless_and_even_however_far_apart_the_samples() {
        // Two samples 80 pixels apart: a fast flick of the mouse.
        let mut raster = layer(100, 40);
        let mut stroke = Stroke::new(EntityId::new(), flat_pen(6.0), [0.0; 3], false);
        stroke.to(&mut raster, [10.0, 20.3], 1.0, None);
        stroke.to(&mut raster, [90.0, 20.3], 1.0, None);
        let profile = widths(&raster, 20..80);
        let (low, high) = (
            *profile.iter().min().unwrap(),
            *profile.iter().max().unwrap(),
        );
        assert!(
            high - low <= 2,
            "the line's weight never ripples: {low} to {high}"
        );
        assert!(low > 255 * 5, "about six pixels of ink in every column");
        // A hairline thinner than a pixel stays one unbroken light line.
        let mut thin = layer(100, 10);
        let mut hair = Stroke::new(EntityId::new(), flat_pen(0.6), [0.0; 3], false);
        hair.to(&mut thin, [5.0, 5.2], 1.0, None);
        hair.to(&mut thin, [95.0, 6.1], 1.0, None);
        assert!(widths(&thin, 10..90).iter().all(|ink| *ink > 60));
    }

    #[test]
    fn tapers_grow_from_a_point_and_thin_to_one() {
        let mut raster = layer(140, 40);
        let tip = Tip {
            taper_start: 30.0,
            taper_end: 30.0,
            ..flat_pen(10.0)
        };
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
        for x in (10..=130).step_by(4) {
            stroke.to(&mut raster, [x as f32, 20.0], 1.0, None);
        }
        let live = widths(&raster, 0..140);
        assert!(live[14] < live[70] / 2, "the start grows while drawing");
        assert!(
            live[126] > live[70] * 9 / 10,
            "the end is not tapered before lifting"
        );
        stroke.end(&mut raster, Finish::default(), None);
        let done = widths(&raster, 0..140);
        assert!(done[126] < done[70] / 2, "the end thins once the pen lifts");
        assert!(done[70] >= live[70] - 2, "the middle keeps its full weight");
        assert!(done[14] < done[70] / 2);
        // A tap stays a dot instead of tapering away.
        let mut dot = layer(20, 20);
        let mut tap = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
        tap.to(&mut dot, [10.0, 10.0], 1.0, None);
        tap.to(&mut dot, [10.3, 10.0], 1.0, None);
        tap.end(&mut dot, Finish::default(), None);
        assert!(alpha(&dot, 10, 10) > 0);
    }

    #[test]
    fn the_shortcuts_paint_what_the_full_arithmetic_does() {
        // Inside the inner radius coverage is exactly full.
        for hardness in [0.0, 0.3, 0.9, 1.0] {
            for aa in AntiAlias::ALL {
                let tip = Tip {
                    hardness,
                    aa,
                    ..Tip::default()
                };
                for radius in [0.7, 3.0, 40.0, 900.0] {
                    let inner = tip.inner(radius);
                    for step in 0..20 {
                        let d = inner * step as f32 / 20.0;
                        if d >= inner {
                            continue;
                        }
                        assert!(
                            (tip.coverage(d, radius) - 1.0).abs() < 1e-6,
                            "{hardness} {aa:?} r {radius} d {d}"
                        );
                    }
                }
            }
        }
        // A full pixel written straight is what blending gives.
        for color in [[0.0, 0.0, 0.0], [1.0, 0.5, 0.25], [0.2, 0.9, 1.0]] {
            for before in [[0, 0, 0, 0], [200, 10, 90, 128], [255, 255, 255, 255]] {
                let blended = paint_pixel(&before, 1.0, color, false, false);
                let straight = color.map(|v| (v * 255.0_f32).round() as u8);
                assert_eq!(blended, [straight[0], straight[1], straight[2], 255]);
                let erased = paint_pixel(&before, 1.0, color, true, false);
                assert_eq!(erased, [before[0], before[1], before[2], 0]);
            }
        }
    }

    #[test]
    fn an_abandoned_stroke_leaves_the_layer_as_it_was() {
        let mut raster = layer(200, 100);
        raster.bytes_mut().unwrap()[(50 * 200 + 20) * 4 + 3] = 77;
        let before = raster.bytes().unwrap().to_vec();
        let mut stroke = Stroke::new(EntityId::new(), flat_pen(30.0), [0.0; 3], false);
        stroke.to(&mut raster, [20.0, 50.0], 1.0, None);
        stroke.to(&mut raster, [120.0, 50.0], 1.0, None);
        assert_ne!(raster.bytes().unwrap(), before.as_slice());
        let rects = stroke.abandon(&mut raster);
        assert_eq!(raster.bytes().unwrap(), before.as_slice());
        assert!(!rects.is_empty(), "the screen redraws what it painted");
    }

    #[test]
    fn capsule_rows_reach_every_pixel_the_capsule_does() {
        let mut seed = 7_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 8) as f32 / 16_777_216.0
        };
        for _ in 0..400 {
            let a = [next() * 200.0, next() * 200.0];
            let b = if next() < 0.2 {
                [a[0] + next() * 0.01, a[1]]
            } else {
                [next() * 200.0, next() * 200.0]
            };
            let reach = 0.5 + next() * 60.0;
            for row in 0..220 {
                let y = row as f32 + 0.5;
                for column in 0..220 {
                    let x = column as f32 + 0.5;
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let len = dx * dx + dy * dy;
                    let t = if len > 0.0 {
                        (((x - a[0]) * dx + (y - a[1]) * dy) / len).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let d = (x - a[0] - dx * t).hypot(y - a[1] - dy * t);
                    if d <= reach - 0.01 {
                        let (from, to) = capsule_span(a, b, reach, y)
                            .unwrap_or_else(|| panic!("row {y} missed {a:?} {b:?} {reach}"));
                        assert!(
                            from <= x + 0.01 && x - 0.01 <= to,
                            "{x},{y} outside {from}..{to} for {a:?} {b:?} {reach}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_big_brush_moving_a_little_still_ends_where_the_pen_lifts() {
        let mut raster = layer(400, 300);
        // A 200 pixel brush waits for 4 pixels of movement; these steps
        // are one pixel.
        let mut stroke = Stroke::new(EntityId::new(), flat_pen(200.0), [0.0; 3], false);
        for x in 40..=60 {
            stroke.to(&mut raster, [x as f32, 150.0], 1.0, None);
        }
        stroke.to(&mut raster, [61.5, 150.0], 1.0, None);
        assert_eq!(
            alpha(&raster, 160, 150),
            0,
            "the last point is still waiting"
        );
        stroke.end(&mut raster, Finish::default(), None);
        assert_eq!(alpha(&raster, 160, 150), 255, "the pen lifted at 61.5");
        assert_eq!(alpha(&raster, 163, 150), 0);
    }

    #[test]
    fn post_correction_takes_strokes_of_any_length() {
        // Short strokes once panicked: the reach's floor (3) passed a
        // third of the points.
        for points in 0..40 {
            let path: Vec<Sample> = (0..points)
                .map(|i| Sample {
                    at: [i as f32 * 0.9, (i % 3) as f32],
                    pressure: 1.0,
                    speed: 0.0,
                    tilt: 0.0,
                    lean: [0.0, 0.0],
                    width: 1.0,
                    alpha: 1.0,
                })
                .collect();
            for size in [1.0, 6.0, 80.0, 900.0] {
                let out = correct(&path, 10, size);
                assert!(
                    path.is_empty() || !out.is_empty(),
                    "{points} points, size {size}"
                );
            }
        }
    }

    #[test]
    fn post_correction_smooths_tremor_and_keeps_corners() {
        // A shaky horizontal line.
        let shaky: Vec<Sample> = (0..=120)
            .map(|x| Sample {
                at: [x as f32, 50.0 + if x % 2 == 0 { 1.5 } else { -1.5 }],
                pressure: 1.0,
                speed: 0.0,
                tilt: 0.0,
                lean: [0.0, 0.0],
                width: 1.0,
                alpha: 1.0,
            })
            .collect();
        let calm = correct(&shaky, 5, 6.0);
        let deviation = |path: &[Sample]| {
            path[10..path.len() - 10]
                .iter()
                .map(|sample| (sample.at[1] - 50.0).abs())
                .fold(0.0, f32::max)
        };
        assert!(deviation(&calm) < 0.4, "{}", deviation(&calm));
        // An L: down, then right. The corner stays where it was.
        let mut l: Vec<Sample> = (0..=60)
            .map(|y| Sample {
                at: [20.0, y as f32],
                pressure: 1.0,
                speed: 0.0,
                tilt: 0.0,
                lean: [0.0, 0.0],
                width: 1.0,
                alpha: 1.0,
            })
            .collect();
        l.extend((1..=60).map(|x| Sample {
            at: [20.0 + x as f32, 60.0],
            pressure: 1.0,
            speed: 0.0,
            tilt: 0.0,
            lean: [0.0, 0.0],
            width: 1.0,
            alpha: 1.0,
        }));
        let kept = correct(&l, 8, 6.0);
        let nearest = kept
            .iter()
            .map(|sample| distance(sample.at, [20.0, 60.0]))
            .fold(f32::INFINITY, f32::min);
        assert!(nearest < 1.0, "the corner moved {nearest} px");
        assert_eq!(kept.first().unwrap().at, [20.0, 0.0], "ends stay put");
    }

    #[test]
    fn splines_pass_through_sparse_samples_smoothly_and_keep_corners() {
        // Four samples of a fast mouse stroke over a hill.
        let sparse: Vec<Sample> = [[0.0, 50.0], [40.0, 10.0], [80.0, 10.0], [120.0, 50.0]]
            .map(|at| Sample {
                at,
                pressure: 1.0,
                speed: 0.0,
                tilt: 0.0,
                lean: [0.0, 0.0],
                width: 1.0,
                alpha: 1.0,
            })
            .to_vec();
        let curve = spline(&sparse, 0.75);
        assert!(curve.len() > 150, "densely sampled: {}", curve.len());
        for sample in &sparse {
            assert!(
                curve
                    .iter()
                    .any(|point| distance(point.at, sample.at) < 1e-3)
            );
        }
        // Between the two top samples the curve bulges above the straight line.
        let top = curve
            .iter()
            .filter(|point| (point.at[0] - 60.0).abs() < 1.0)
            .map(|point| point.at[1])
            .fold(f32::INFINITY, f32::min);
        assert!(top < 10.0, "{top}");
        // A V stays a V.
        let v: Vec<Sample> = [[0.0, 0.0], [20.0, 40.0], [40.0, 0.0]]
            .map(|at| Sample {
                at,
                pressure: 1.0,
                speed: 0.0,
                tilt: 0.0,
                lean: [0.0, 0.0],
                width: 1.0,
                alpha: 1.0,
            })
            .to_vec();
        let sharp = spline(&v, 0.75);
        let lowest = sharp.iter().map(|point| point.at[1]).fold(0.0, f32::max);
        assert!((lowest - 40.0).abs() < 1e-3);
        assert!(
            sharp.iter().all(|point| point.at[1] <= 40.0 + 1e-3),
            "no overshoot"
        );
    }

    #[test]
    fn hooks_are_trimmed_and_flicks_end_in_a_point() {
        let mut path: Vec<Sample> = (0..=50)
            .map(|x| Sample {
                at: [x as f32, 10.0],
                pressure: 1.0,
                speed: 0.0,
                tilt: 0.0,
                lean: [0.0, 0.0],
                width: 1.0,
                alpha: 1.0,
            })
            .collect();
        // The pen slips back as it lifts.
        path.push(Sample {
            at: [48.0, 11.5],
            pressure: 0.4,
            speed: 0.0,
            tilt: 0.0,
            lean: [0.0, 0.0],
            width: 1.0,
            alpha: 1.0,
        });
        path.push(Sample {
            at: [47.0, 12.0],
            pressure: 0.2,
            speed: 0.0,
            tilt: 0.0,
            lean: [0.0, 0.0],
            width: 1.0,
            alpha: 1.0,
        });
        let trimmed = trim_hooks(&path, 4.0);
        assert!(
            trimmed.last().unwrap().at[0] >= 49.0,
            "{:?}",
            trimmed.last()
        );
        let mut flicked = trimmed.clone();
        flick(&mut flicked, [1200.0, 0.0], 4.0);
        let end = flicked.last().unwrap();
        assert!(end.at[0] > 60.0, "carried on to {:?}", end.at);
        // Painted, the flick thins to a point.
        let mut raster = layer(120, 30);
        let tip = Tip {
            taper_end: 10.0,
            ..flat_pen(6.0)
        };
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
        for x in 10..=60 {
            stroke.to(&mut raster, [x as f32, 15.0], 1.0, None);
        }
        stroke.end(
            &mut raster,
            Finish {
                correction: 0,
                flick: Some([1500.0, 0.0]),
            },
            None,
        );
        let ink = widths(&raster, 0..120);
        let tail = ink.iter().rposition(|ink| *ink > 0).unwrap();
        assert!(tail > 75, "the flick ran on to x = {tail}");
        assert!(ink[tail - 3] < ink[40] / 3, "and thinned to a point");
        let mut slow = trimmed.clone();
        flick(&mut slow, [0.5, 0.0], 4.0);
        assert_eq!(slow.len(), trimmed.len(), "a resting pen does not flick");
    }

    #[test]
    fn painting_again_from_the_corrected_path_starts_from_the_old_pixels() {
        let mut arena = Arena::new();
        let mut base = layer(120, 60);
        base.bytes_mut().unwrap()[..4].copy_from_slice(&[9, 9, 9, 255]);
        let handle = arena.insert(Entity::new("Ink", base));
        let id = arena.get(handle).unwrap().id();
        let tip = Tip {
            taper_end: 20.0,
            ..flat_pen(6.0)
        };
        let mut stroke = Stroke::new(id, tip, [1.0, 0.0, 0.0], false);
        let edit = {
            let Some(ComponentData::RasterTile2D(raster)) = arena
                .get_mut(handle)
                .unwrap()
                .component_mut(ComponentKind::RasterTile2D)
            else {
                panic!("no raster");
            };
            for x in 10..=110 {
                let wobble = if x % 3 == 0 { 1.0 } else { 0.0 };
                stroke.to(raster, [x as f32, 30.0 + wobble], 1.0, None);
            }
            stroke.end(
                raster,
                Finish {
                    correction: 4,
                    flick: None,
                },
                None,
            );
            stroke.finish(raster, "Pen")
        };
        let raster = |arena: &Arena| {
            arena
                .get(handle)
                .unwrap()
                .component(ComponentKind::RasterTile2D)
                .unwrap()
                .as_raster()
                .unwrap()
                .clone()
        };
        assert_eq!(alpha(&raster(&arena), 60, 30), 255);
        assert_eq!(pixel(&raster(&arena), 0, 0), [9, 9, 9, 255], "untouched");
        let mut history = UndoStack::new();
        history.record(edit);
        history.undo(&mut arena).unwrap();
        let undone = raster(&arena);
        assert!((0..120).all(|x| (0..60).all(|y| alpha(&undone, x, y) == 0 || (x, y) == (0, 0))));
        history.redo(&mut arena).unwrap();
        assert_eq!(alpha(&raster(&arena), 60, 30), 255);
    }

    #[test]
    fn airbrushes_build_up_mixing_brushes_pick_up_color_and_erasers_remove() {
        let mut raster = layer(32, 32);
        let tip = Tip {
            size: 12.0,
            hardness: 0.0,
            build_up: true,
            flow: 0.2,
            size_by: Dynamics::NONE,
            ..Tip::default()
        };
        let mut once = Stroke::new(EntityId::new(), tip, [1.0, 0.0, 0.0], false);
        once.to(&mut raster, [16.0, 16.0], 1.0, None);
        let light = alpha(&raster, 16, 16);
        for step in 0..10 {
            once.to(&mut raster, [16.0 + (step % 2) as f32, 16.0], 1.0, None);
        }
        let heavy = alpha(&raster, 16, 16);
        assert!(light > 0 && heavy > light, "{light} then {heavy}");

        // Red dragged through blue comes out between the two.
        let mut canvas = layer(60, 20);
        for pixel in canvas.bytes_mut().unwrap().as_chunks_mut::<4>().0 {
            *pixel = [0, 0, 255, 255];
        }
        let mixing = Tip {
            size: 8.0,
            mix: 0.6,
            size_by: Dynamics::NONE,
            ..Tip::default()
        };
        let mut drag = Stroke::new(EntityId::new(), mixing, [1.0, 0.0, 0.0], false);
        for x in 5..55 {
            drag.to(&mut canvas, [x as f32, 10.0], 1.0, None);
        }
        let [r, _, b, _] = pixel(&canvas, 40, 10);
        assert!(r > 40 && b > 40, "a blend of red and blue: {r}, {b}");

        let eraser = Tip {
            size: 40.0,
            eraser: true,
            size_by: Dynamics::NONE,
            ..Tip::default()
        };
        let mut rub = Stroke::new(EntityId::new(), eraser, [0.0; 3], false);
        rub.to(&mut raster, [16.0, 16.0], 1.0, None);
        assert_eq!(alpha(&raster, 16, 16), 0);
    }

    #[test]
    fn locked_alpha_paints_only_over_pixels() {
        let mut raster = layer(16, 16);
        raster.bytes_mut().unwrap()[..4].copy_from_slice(&[0, 0, 255, 200]);
        let mut stroke = Stroke::new(EntityId::new(), flat_pen(64.0), [1.0, 1.0, 1.0], true);
        stroke.to(&mut raster, [8.0, 8.0], 1.0, None);
        assert_eq!(pixel(&raster, 0, 0), [255, 255, 255, 200]);
        assert_eq!(alpha(&raster, 5, 5), 0, "clear pixels stay clear");
    }

    #[test]
    fn dynamics_follow_their_curves_speed_and_chance() {
        // A soft pressure curve keeps light presses thin.
        let soft = Response::new(&[[0.0, 0.0], [0.8, 0.3], [1.0, 1.0]]);
        let tip = Tip {
            size: 20.0,
            size_by: Dynamics {
                pressure_curve: soft,
                ..Dynamics::pressure(0.0)
            },
            ..Tip::default()
        };
        let linear = Tip {
            size_by: Dynamics::pressure(0.0),
            ..tip
        };
        assert!(tip.dab(0.5).0 < linear.dab(0.5).0);
        assert!((tip.dab(1.0).0 - 10.0).abs() < 1e-3);
        // Velocity: a still pen keeps its minimum, a fast one the full size.
        let by_speed = Tip {
            size_by: Dynamics {
                velocity: true,
                velocity_min: 0.4,
                ..Dynamics::NONE
            },
            ..tip
        };
        assert!((by_speed.dab_at(1.0, 0.0, 0.0, 1.0).0 - 4.0).abs() < 1e-3);
        assert!((by_speed.dab_at(1.0, 1.0, 0.0, 1.0).0 - 10.0).abs() < 1e-3);
        // Tilt: an upright pen (or a mouse, with no tilt) keeps the
        // minimum, a pen lying flat the full size.
        let by_tilt = Tip {
            size_by: Dynamics {
                tilt: true,
                tilt_min: 0.3,
                ..Dynamics::NONE
            },
            ..tip
        };
        assert!((by_tilt.dab_at(1.0, 0.0, 0.0, 1.0).0 - 3.0).abs() < 1e-3);
        assert!((by_tilt.dab_at(1.0, 0.0, 0.5, 1.0).0 - 6.5).abs() < 1e-3);
        assert!((by_tilt.dab_at(1.0, 0.0, 1.0, 1.0).0 - 10.0).abs() < 1e-3);
        assert!(by_tilt.size_by.any());
        // Opacity dynamics and inputs that multiply.
        let both = Tip {
            opacity_by: Dynamics::pressure(0.5),
            ..by_speed
        };
        assert!((both.dab_at(0.0, 0.0, 0.0, 1.0).1 - 0.5).abs() < 1e-3);
        // Chance is steady along a stroke, so painting it again from its
        // corrected path gives the same sizes.
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
        stroke.seed = 7;
        assert_eq!(stroke.chance(12.0), stroke.chance(12.4));
        let spread: Vec<f32> = (0..32)
            .map(|step| stroke.chance(step as f32 * 2.0))
            .collect();
        assert!(spread.iter().any(|value| *value < 0.3) && spread.iter().any(|value| *value > 0.7));
    }

    /// Paints a straight stroke from x 10 to 190 at y 50 and lifts.
    fn straight(tip: Tip) -> RasterTile2D {
        let mut raster = layer(200, 100);
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
        for step in 0..=90 {
            stroke.to(&mut raster, [10.0 + step as f32 * 2.0, 50.0], 1.0, None);
        }
        stroke.end(&mut raster, Finish::default(), None);
        raster
    }

    /// How many pixels of column `x` the stroke covers.
    fn width_at(raster: &RasterTile2D, x: u32) -> usize {
        (0..raster.height())
            .filter(|&y| alpha(raster, x, y) > 60)
            .count()
    }

    #[test]
    fn starting_and_ending_by_percentage_fade_and_opacity() {
        let pen = Tip {
            size: 12.0,
            size_by: Dynamics::NONE,
            ..Tip::default()
        };
        // By percentage: the first and last fifth of the stroke thin out.
        let percent = straight(Tip {
            taper_mode: TaperMode::Percent,
            taper_start: 20.0,
            taper_end: 20.0,
            ..pen
        });
        assert!(width_at(&percent, 16) < width_at(&percent, 100));
        assert!(width_at(&percent, 186) < width_at(&percent, 100));
        assert!(width_at(&percent, 100) >= 11);
        // Fade: gone 80 pixels in, however long the stroke.
        let fade = straight(Tip {
            taper_mode: TaperMode::Fade,
            taper_end: 80.0,
            ..pen
        });
        assert!(width_at(&fade, 20) > 0);
        assert_eq!(width_at(&fade, 120), 0, "faded out");
        // Opacity only: the line keeps its width and gets lighter.
        let light = straight(Tip {
            taper_end: 60.0,
            taper_size: false,
            taper_opacity: true,
            ..pen
        });
        let column = |x| (0..100).map(|y| alpha(&light, x, y)).max().unwrap();
        assert!(column(186) < column(100));
        assert_eq!(
            (0..100).filter(|&y| alpha(&light, 186, y) > 0).count(),
            (0..100).filter(|&y| alpha(&light, 100, y) > 0).count()
        );
    }

    #[test]
    fn color_jitter_varies_strokes_and_dabs_steadily() {
        let jitter = Jitter {
            stroke: true,
            stroke_hue: 0.5,
            stroke_value: 0.3,
            ..Jitter::default()
        };
        let tip = Tip {
            jitter,
            ..Tip::default()
        };
        let color_of = |start: f32| {
            let mut raster = layer(60, 60);
            let mut stroke = Stroke::new(EntityId::new(), tip, [0.9, 0.2, 0.2], false);
            stroke.to(&mut raster, [start, 30.0], 1.0, None);
            stroke.color
        };
        assert_ne!(color_of(10.0), [0.9, 0.2, 0.2], "the stroke wandered");
        assert_eq!(
            color_of(10.0),
            color_of(10.0),
            "the same stroke, the same color"
        );
        assert_ne!(color_of(10.0), color_of(30.0));
        // A stamping brush changes color dab by dab.
        let airbrush = Tip {
            size: 6.0,
            build_up: true,
            flow: 1.0,
            hardness: 1.0,
            size_by: Dynamics::NONE,
            jitter: Jitter {
                tip: true,
                hue: 1.0,
                ..Jitter::default()
            },
            ..Tip::default()
        };
        let mut raster = layer(200, 20);
        let mut stroke = Stroke::new(EntityId::new(), airbrush, [0.9, 0.2, 0.2], false);
        stroke.to(&mut raster, [5.0, 10.0], 1.0, None);
        stroke.to(&mut raster, [195.0, 10.0], 1.0, None);
        let bytes = raster.bytes().unwrap();
        let reds: std::collections::HashSet<u8> = (10..190)
            .map(|x| bytes[((10 * 200 + x) * 4) as usize])
            .collect();
        assert!(reds.len() > 4, "dabs in several colors");
    }

    #[test]
    fn a_symmetry_ruler_paints_every_copy_without_stacking() {
        // A mirror down x = 50: a stroke on the left shows on the right.
        let copies = symmetry([50.0, 50.0], std::f32::consts::FRAC_PI_2, 1, true);
        assert_eq!(copies.len(), 2);
        assert!(
            copied(&copies[1], [20.0, 30.0])
                .iter()
                .zip([80.0, 30.0])
                .all(|(a, b)| (a - b).abs() < 1e-3)
        );
        let tip = Tip {
            size: 6.0,
            size_by: Dynamics::NONE,
            opacity: 0.5,
            ..Tip::default()
        };
        let mut raster = layer(100, 100);
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
        stroke.set_copies(copies);
        // From the left of the axis across it: the copies overlap there.
        stroke.to(&mut raster, [20.0, 50.0], 1.0, None);
        stroke.to(&mut raster, [60.0, 50.0], 1.0, None);
        assert!(alpha(&raster, 25, 50) > 100);
        assert!(alpha(&raster, 75, 50) > 100, "the mirrored copy");
        assert_eq!(
            alpha(&raster, 50, 50),
            alpha(&raster, 30, 50),
            "no stacking where they overlap"
        );
        // Four turns around the middle.
        let four = symmetry([50.0, 50.0], 0.0, 4, false);
        assert_eq!(four.len(), 4);
        let turned = copied(&four[1], [70.0, 50.0]);
        assert!((turned[0] - 50.0).abs() < 1e-3 && (turned[1] - 70.0).abs() < 1e-3);
    }

    #[test]
    fn a_line_set_to_at_least_one_pixel_keeps_full_ink() {
        let thin = Tip {
            size: 0.4,
            size_by: Dynamics::NONE,
            ..Tip::default()
        };
        let solid = Tip {
            at_least_one: true,
            ..thin
        };
        let ink = |tip: Tip| {
            let mut raster = layer(20, 20);
            let mut stroke = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
            stroke.to(&mut raster, [2.5, 10.5], 1.0, None);
            stroke.to(&mut raster, [17.5, 10.5], 1.0, None);
            alpha(&raster, 10, 10)
        };
        assert!(ink(solid) > ink(thin), "{} > {}", ink(solid), ink(thin));
        assert!(ink(solid) > 200);
    }

    #[test]
    fn pressure_scales_size_and_selections_clip() {
        let tip = Tip {
            size: 20.0,
            size_by: Dynamics::pressure(0.5),
            ..Tip::default()
        };
        assert_eq!(tip.dab(1.0).0, 10.0);
        assert_eq!(tip.dab(0.0).0, 5.0);
        let mut raster = layer(40, 40);
        let mut selection = Selection::new(40, 40);
        selection.rect([0, 0, 20, 40], crate::select::Op::Replace);
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
        stroke.to(&mut raster, [20.0, 20.0], 1.0, Some(&selection));
        assert_eq!(alpha(&raster, 15, 20), 255);
        assert_eq!(alpha(&raster, 25, 20), 0, "outside the selection");
    }

    #[test]
    fn a_finished_stroke_undoes_through_its_tiles() {
        let mut arena = Arena::new();
        let handle = arena.insert(Entity::new("Ink", layer(200, 100)));
        let id = arena.get(handle).unwrap().id();
        let mut stroke = Stroke::new(id, Tip::default(), [0.0; 3], false);
        let edit = {
            let Some(ComponentData::RasterTile2D(raster)) = arena
                .get_mut(handle)
                .unwrap()
                .component_mut(ComponentKind::RasterTile2D)
            else {
                panic!("no raster");
            };
            stroke.to(raster, [10.0, 10.0], 1.0, None);
            stroke.to(raster, [150.0, 20.0], 1.0, None);
            stroke.finish(raster, "Pen")
        };
        assert_eq!(edit.patches().len(), 3, "one row of three tiles");
        let ink = |arena: &Arena| {
            alpha(
                arena
                    .get(handle)
                    .unwrap()
                    .component(ComponentKind::RasterTile2D)
                    .unwrap()
                    .as_raster()
                    .unwrap(),
                80,
                15,
            )
        };
        assert_eq!(ink(&arena), 255);
        let mut history = UndoStack::new();
        history.record(edit);
        history.undo(&mut arena).unwrap();
        assert_eq!(ink(&arena), 0);
        history.redo(&mut arena).unwrap();
        assert_eq!(ink(&arena), 255);
    }

    #[test]
    fn the_stabilizer_lags_when_slow_and_keeps_up_when_fast() {
        let mut free = Stabilizer::new(0, false);
        assert_eq!(free.sample([10.0, 0.0], 1.0, 0.008), [10.0, 0.0]);
        assert_eq!(free.sample([20.0, 0.0], 1.0, 0.008), [20.0, 0.0]);
        // The same level, moving slowly and moving fast.
        let lag = |by_speed: bool, step: f32| {
            let mut steady = Stabilizer::new(30, by_speed);
            let mut at = [0.0, 0.0];
            let mut x = 0.0;
            for _ in 0..40 {
                x += step;
                at = steady.sample([x, 0.0], 1.0, 0.005);
            }
            x - at[0]
        };
        let slow = lag(true, 0.5) / 0.5;
        let fast = lag(true, 20.0) / 20.0;
        assert!(
            fast < slow / 3.0,
            "fast strokes trail fewer samples: {fast} vs {slow}"
        );
        assert!(
            lag(false, 20.0) / 20.0 > fast,
            "without adjust by speed it lags more (up to its most behind)"
        );
        let mut steady = Stabilizer::new(30, true);
        steady.sample([0.0, 0.0], 1.0, 0.005);
        steady.sample([100.0, 0.0], 1.0, 0.005);
        let rest = steady.catch_up([100.0, 0.0]);
        assert_eq!(rest.last(), Some(&[100.0, 0.0]));

        // However fast, never more than its most behind.
        let mut steady = Stabilizer::new(30, false);
        let mut at = [0.0, 0.0];
        for step in 1..=60 {
            at = steady.sample([step as f32 * 40.0, 0.0], 1.0, 0.005);
        }
        assert!(2400.0 - at[0] <= steady.most_behind() + 0.01);

        // Lifting after a turn: the line goes round the turn the pen took,
        // not straight across it.
        let mut steady = Stabilizer::new(60, false);
        for step in 0..=40 {
            steady.sample([step as f32 * 2.0, 0.0], 1.0, 0.008);
        }
        for step in 1..=20 {
            steady.sample([80.0, step as f32 * 2.0], 1.0, 0.008);
        }
        let rest = steady.catch_up([80.0, 40.0]);
        assert_eq!(rest.last(), Some(&[80.0, 40.0]));
        assert!(
            rest.iter().any(|point| point[0] > 79.0 && point[1] < 10.0),
            "it goes by the corner: {rest:?}"
        );
    }

    /// A light pen line, drawn as the canvas draws one: 30 points 8 pixels
    /// apart through the stabilizer at pressure 0.3, then, as the pen
    /// lifts 3 pixels on, the stabilizer's catch-up points at pressure
    /// `lift`. Answers the body's median width and the widest column of
    /// the last two brush sizes (both as [`widths`] has them).
    fn body_and_end(lift: f32) -> (u32, u32) {
        let size = 16.0_f32;
        let mut raster = layer(480, 96);
        let tip = Tip {
            size,
            ..Tip::default()
        };
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.0; 3], false);
        let mut stabilizer = Stabilizer::new(40, false);
        let mut raw = [0.0, 0.0];
        for step in 0..30 {
            raw = [40.0 + step as f32 * 8.0, 48.0];
            let at = stabilizer.sample(raw, 1.0, 0.016);
            stroke.to(&mut raster, at, 0.3, None);
        }
        raw[0] += 3.0;
        let rest = stabilizer.catch_up(raw);
        assert!(rest.len() > 4, "the brush trails the pen: {rest:?}");
        for at in rest {
            stroke.to(&mut raster, at, lift, None);
        }
        stroke.end(&mut raster, Finish::default(), None);
        let mut body = widths(&raster, 80..200);
        body.sort_unstable();
        let median = body[body.len() / 2];
        assert!(median > 0, "the body was painted");
        let last = (raw[0] + size * 0.5) as u32 + 2;
        let end = widths(&raster, last - 2 * size as u32..last)
            .into_iter()
            .max()
            .unwrap_or(0);
        (median, end)
    }

    /// The rasterizer paints an end as wide as the pressure it is handed
    /// and no wider: a stroke's end is bigger than its body only when the
    /// input side hands the catch-up points more pressure than the pen had.
    #[test]
    fn a_strokes_end_is_never_wider_than_its_body_at_the_pens_own_pressure() {
        let (body, end) = body_and_end(0.3);
        assert!(
            end <= body + 255,
            "caught up at the pen's pressure: the end {end} over the body {body}"
        );
        // The full-pressure fallback, as a lifted pen without pressure got
        // it: the same engine paints the blob, so the blame is the input's.
        let (body, blob) = body_and_end(1.0);
        assert!(
            blob > body * 3 / 2,
            "caught up at full pressure: the end {blob} over the body {body}"
        );
    }

    /// A 40 pixel brush whose line ends in a 28 pixel hook, leaving the
    /// line at a little more than a right angle and reaching into the next
    /// row of tiles. The hook is trimmed when the pen lifts, so every pixel
    /// of it has to go, also those in a tile the finished line comes
    /// nowhere near.
    fn hooked(whole: bool) -> RasterTile2D {
        let mut raster = layer(512, 320);
        let tip = Tip {
            taper_start: 20.0,
            taper_end: 20.0,
            taper_by_speed: true,
            ..flat_pen(40.0)
        };
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.1, 0.2, 0.3], false);
        stroke.whole = whole;
        stroke.set_speed(0.1);
        // The line, level at y 146, 2 pixels a point.
        for step in 0..=180 {
            stroke.to(&mut raster, [40.0 + step as f32 * 2.0, 146.0], 1.0, None);
        }
        // The hook: 28 pixels down and a little back, to y 172.8. The
        // brush's edge there is past y 192, where the next tiles begin.
        let (dx, dy) = (-0.287_f32, 0.958_f32);
        for step in 1..=14 {
            let far = step as f32 * 2.0;
            stroke.to(&mut raster, [400.0 + dx * far, 146.0 + dy * far], 1.0, None);
        }
        stroke.end(&mut raster, Finish::default(), None);
        raster
    }

    #[test]
    fn a_hooked_end_across_a_tile_border_redraws_as_the_whole_stroke_does() {
        let (quick, full) = (hooked(false), hooked(true));
        // The hook was trimmed: nothing of it is left under the line.
        let below = |raster: &RasterTile2D| {
            (170..320)
                .flat_map(|y| (0..512).map(move |x| (x, y)))
                .filter(|(x, y)| alpha(raster, *x, *y) > 0)
                .count()
        };
        assert_eq!(below(&full), 0, "a whole redraw leaves no hook");
        assert_eq!(below(&quick), 0, "redrawing the ends leaves no hook");
        let differing = quick
            .bytes()
            .unwrap()
            .iter()
            .zip(full.bytes().unwrap())
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differing, 0, "bytes that differ from a whole redraw");
    }

    /// The same line ending in one long jump back, as a fast mouse reports
    /// a jerk at the lift: a single 200 pixel step, trimmed as a hook. It
    /// crosses rows of tiles that neither the finished line's end nor the
    /// jump's own end comes near.
    fn jerked(whole: bool) -> RasterTile2D {
        let mut raster = layer(512, 448);
        let tip = Tip {
            taper_start: 20.0,
            taper_end: 20.0,
            taper_by_speed: true,
            ..flat_pen(40.0)
        };
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.1, 0.2, 0.3], false);
        stroke.whole = whole;
        stroke.set_speed(0.1);
        for step in 0..=180 {
            stroke.to(&mut raster, [40.0 + step as f32 * 2.0, 146.0], 1.0, None);
        }
        stroke.to(&mut raster, [400.0 - 57.4, 146.0 + 191.6], 1.0, None);
        stroke.end(&mut raster, Finish::default(), None);
        raster
    }

    #[test]
    fn a_long_jump_trimmed_at_the_lift_leaves_nothing_in_the_tiles_it_crossed() {
        let (quick, full) = (jerked(false), jerked(true));
        let below = |raster: &RasterTile2D| {
            (170..448)
                .flat_map(|y| (0..512).map(move |x| (x, y)))
                .filter(|(x, y)| alpha(raster, *x, *y) > 0)
                .count()
        };
        assert_eq!(below(&full), 0, "a whole redraw trims the jump");
        assert_eq!(below(&quick), 0, "redrawing the ends leaves no jump");
        assert!(
            quick.bytes().unwrap() == full.bytes().unwrap(),
            "the same bytes as a whole redraw"
        );
    }
}

#[cfg(test)]
mod sheet {
    use super::*;
    use sue_core::PixelFormat;

    /// Simulated pen input: points along `curve(t)` with tremor, `count`
    /// samples, pressure rising then falling.
    fn draw(
        raster: &mut RasterTile2D,
        tip: Tip,
        level: u32,
        finish: Finish,
        tremor: f32,
        count: usize,
        curve: impl Fn(f32) -> [f32; 2],
    ) {
        let mut stroke = Stroke::new(EntityId::NIL, tip, [0.05, 0.05, 0.08], false);
        let mut stabilizer = Stabilizer::new(level, true);
        let mut seed = 7_u32;
        let mut raw = [0.0, 0.0];
        for i in 0..=count {
            let t = i as f32 / count as f32;
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let jx = ((seed >> 8) % 1000) as f32 / 1000.0 - 0.5;
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let jy = ((seed >> 8) % 1000) as f32 / 1000.0 - 0.5;
            let p = curve(t);
            raw = [p[0] + jx * tremor, p[1] + jy * tremor];
            let pressure = (t * std::f32::consts::PI).sin().powf(0.6).max(0.05);
            let at = stabilizer.sample(raw, 1.0, 0.006);
            stroke.to(raster, at, pressure, None);
        }
        for at in stabilizer.catch_up(raw) {
            stroke.to(raster, at, 0.1, None);
        }
        stroke.end(raster, finish, None);
    }

    #[test]
    #[ignore = "writes a picture of sample strokes for a person to look at"]
    fn stroke_sheet() {
        let (width, height) = (900_u32, 620_u32);
        let mut raster = RasterTile2D::from_bytes(
            width,
            height,
            PixelFormat::Rgba8,
            [255, 255, 255, 255].repeat((width * height) as usize),
        )
        .unwrap();
        let g_pen = Tip {
            size: 7.0,
            taper_start: 14.0,
            taper_end: 26.0,
            ..Tip::default()
        };
        let raw_pen = Tip {
            size: 7.0,
            ..Tip::default()
        };
        let wave = |y: f32| {
            move |t: f32| {
                [
                    40.0 + t * 380.0,
                    y + 30.0 * (t * std::f32::consts::TAU * 1.5).sin(),
                ]
            }
        };
        // Left column: no help; right column: stabilizer, tapers, correction.
        draw(
            &mut raster,
            raw_pen,
            0,
            Finish::default(),
            2.5,
            60,
            wave(60.0),
        );
        draw(
            &mut raster,
            g_pen,
            6,
            Finish {
                correction: 3,
                flick: None,
            },
            2.5,
            60,
            wave(140.0),
        );
        // Fast mouse: few samples far apart.
        draw(
            &mut raster,
            raw_pen,
            0,
            Finish::default(),
            0.0,
            8,
            wave(220.0),
        );
        draw(
            &mut raster,
            g_pen,
            6,
            Finish {
                correction: 2,
                flick: Some([2500.0, 0.0]),
            },
            0.0,
            8,
            wave(300.0),
        );
        // Hatching flicks.
        for k in 0..12 {
            let x = 470.0 + k as f32 * 34.0;
            draw(
                &mut raster,
                Tip {
                    size: 5.0,
                    taper_start: 10.0,
                    taper_end: 30.0,
                    ..Tip::default()
                },
                4,
                Finish {
                    correction: 2,
                    flick: Some([600.0, 1800.0]),
                },
                1.0,
                12,
                move |t| [x + t * 12.0, 30.0 + t * 90.0],
            );
        }
        // A corner kept sharp by post correction.
        draw(
            &mut raster,
            g_pen,
            6,
            Finish {
                correction: 8,
                flick: None,
            },
            2.0,
            80,
            |t| {
                if t < 0.5 {
                    [480.0, 160.0 + t * 2.0 * 140.0]
                } else {
                    [480.0 + (t - 0.5) * 2.0 * 160.0, 300.0]
                }
            },
        );
        // Ink brush, hairline, mixing watercolor over a color.
        draw(
            &mut raster,
            Tip {
                size: 22.0,
                size_by: Dynamics::pressure(0.02),
                taper_start: 20.0,
                taper_end: 40.0,
                aa: AntiAlias::Medium,
                ..Tip::default()
            },
            6,
            Finish {
                correction: 2,
                flick: None,
            },
            1.5,
            80,
            |t| [680.0 + 160.0 * t, 170.0 + 120.0 * (t * 3.1).sin()],
        );
        draw(
            &mut raster,
            Tip {
                size: 1.2,
                ..Tip::default()
            },
            4,
            Finish {
                correction: 2,
                flick: None,
            },
            0.6,
            120,
            |t| [40.0 + t * 380.0, 400.0 + 40.0 * (t * 9.0).sin()],
        );
        let mut red = Stroke::new(
            EntityId::NIL,
            Tip {
                size: 40.0,
                size_by: Dynamics::NONE,
                ..Tip::default()
            },
            [0.9, 0.2, 0.2],
            false,
        );
        red.to(&mut raster, [480.0, 420.0], 1.0, None);
        red.to(&mut raster, [860.0, 420.0], 1.0, None);
        let mut blue = Stroke::new(
            EntityId::NIL,
            Tip {
                size: 40.0,
                size_by: Dynamics::NONE,
                ..Tip::default()
            },
            [0.2, 0.3, 0.9],
            false,
        );
        blue.to(&mut raster, [480.0, 470.0], 1.0, None);
        blue.to(&mut raster, [860.0, 470.0], 1.0, None);
        let water = Tip {
            size: 36.0,
            hardness: 0.3,
            build_up: true,
            flow: 0.4,
            mix: 0.5,
            size_by: Dynamics::NONE,
            ..Tip::default()
        };
        let mut drag = Stroke::new(EntityId::NIL, water, [1.0, 0.95, 0.3], false);
        for i in 0..=200 {
            let t = i as f32 / 200.0;
            drag.to(
                &mut raster,
                [500.0 + t * 340.0, 445.0 + 60.0 * (t * 6.0).sin()],
                1.0,
                None,
            );
        }
        let png = sue_io::encode_png(&raster).unwrap();
        let path = std::env::var("SUE_SHEET").map_or_else(
            |_| std::env::temp_dir().join("sue-stroke-sheet.png"),
            std::path::PathBuf::from,
        );
        std::fs::write(path, png).unwrap();
    }
}

/// Timings of big strokes, for tuning (`cargo test --release -p sue-picture
/// brush_speed -- --ignored --nocapture`).
#[cfg(test)]
mod speed {
    use super::*;
    use sue_core::clock::Instant;

    fn run(name: &str, tip: Tip, samples: usize, step: f32) {
        run_with(name, tip, samples, step, |_| {}, None);
    }

    fn run_with(
        name: &str,
        tip: Tip,
        samples: usize,
        step: f32,
        setup: impl FnOnce(&mut Stroke),
        selection: Option<&Selection>,
    ) {
        let mut raster = RasterTile2D::new(4000, 3000, sue_core::PixelFormat::Rgba8).unwrap();
        if let Some(bytes) = raster.bytes_mut() {
            for pixel in bytes.as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(&[200, 120, 40, 255]);
            }
        }
        let mut stroke = Stroke::new(EntityId::new(), tip, [0.1, 0.2, 0.9], false);
        setup(&mut stroke);
        let start = Instant::now();
        let mut worst = 0.0_f64;
        for i in 0..samples {
            let at = [
                800.0 + i as f32 * step,
                1500.0 + (i as f32 * 0.05).sin() * 200.0,
            ];
            let one = Instant::now();
            stroke.to(&mut raster, at, 0.8, selection);
            worst = worst.max(one.elapsed().as_secs_f64());
        }
        let painting = start.elapsed().as_secs_f64();
        let ending = Instant::now();
        stroke.end(&mut raster, Finish::default(), selection);
        let ended = ending.elapsed().as_secs_f64() * 1000.0;
        let dirty = stroke.take_dirty_tiles();
        let area: u64 = dirty
            .iter()
            .map(|r| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1]))
            .sum();
        println!("    end {ended:.2} ms, then {area} px to show");
        let edit = stroke.finish(&raster, "Stroke");
        println!(
            "{name:<28} {:>7.2} ms per sample, worst {:>7.2} ms, finish {:>7.2} ms, {} patches",
            painting * 1000.0 / samples as f64,
            worst * 1000.0,
            ending.elapsed().as_secs_f64() * 1000.0,
            edit.patches().len(),
        );
    }

    #[test]
    #[ignore = "a benchmark"]
    fn brush_speed() {
        for size in [50.0, 300.0, 1000.0, 1500.0] {
            let pen = Tip {
                size,
                size_by: Dynamics::NONE,
                ..Tip::default()
            };
            run(&format!("hard pen {size}"), pen, 200, 3.0);
            let eraser = Tip {
                size,
                hardness: 0.3,
                eraser: true,
                size_by: Dynamics::NONE,
                ..Tip::default()
            };
            run(&format!("soft eraser {size}"), eraser, 200, 3.0);
            let air = Tip {
                size,
                hardness: 0.0,
                build_up: true,
                flow: 0.2,
                spacing: 0.1,
                size_by: Dynamics::NONE,
                ..Tip::default()
            };
            run(&format!("airbrush {size}"), air, 200, 3.0);
        }
    }

    /// Every setting and effect of the brush engine on its own, at a size
    /// people paint big areas with (`SUE_BRUSH_SIZE`, 400 by default).
    #[test]
    #[ignore = "a benchmark"]
    fn brush_effects_speed() {
        let size = std::env::var("SUE_BRUSH_SIZE")
            .ok()
            .and_then(|size| size.parse().ok())
            .unwrap_or(400.0);
        let base = Tip {
            size,
            size_by: Dynamics::NONE,
            ..Tip::default()
        };
        let cases: Vec<(&str, Tip)> = vec![
            ("plain", base),
            (
                "opacity 50",
                Tip {
                    opacity: 0.5,
                    ..base
                },
            ),
            (
                "opacity by pressure",
                Tip {
                    opacity_by: Dynamics::pressure(0.2),
                    ..base
                },
            ),
            (
                "hardness 50",
                Tip {
                    hardness: 0.5,
                    ..base
                },
            ),
            (
                "hardness 0",
                Tip {
                    hardness: 0.0,
                    ..base
                },
            ),
            ("color mixing 20", Tip { mix: 0.2, ..base }),
            ("color mixing 90", Tip { mix: 0.9, ..base }),
            ("paper grain 20", Tip { grain: 0.2, ..base }),
            ("paper grain 90", Tip { grain: 0.9, ..base }),
            (
                "tip color jitter",
                Tip {
                    jitter: Jitter {
                        tip: true,
                        hue: 0.2,
                        ..Jitter::default()
                    },
                    ..base
                },
            ),
            (
                "airbrush",
                Tip {
                    build_up: true,
                    flow: 0.3,
                    hardness: 0.0,
                    ..base
                },
            ),
            (
                "eraser soft",
                Tip {
                    eraser: true,
                    hardness: 0.3,
                    ..base
                },
            ),
            (
                "taper 200",
                Tip {
                    taper_start: 200.0,
                    taper_end: 200.0,
                    ..base
                },
            ),
            (
                "size by pressure",
                Tip {
                    size_by: Dynamics::pressure(0.2),
                    ..base
                },
            ),
            (
                "everything at once",
                Tip {
                    opacity: 0.6,
                    hardness: 0.4,
                    mix: 0.5,
                    grain: 0.5,
                    ..base
                },
            ),
        ];
        for (name, tip) in cases {
            run(name, tip, 300, 3.0);
        }
        let mut selection = Selection::all(4000, 3000);
        selection.disc([2000.0, 1500.0], 900.0, false);
        run_with("selection", base, 300, 3.0, |_| {}, Some(&selection));
        run_with(
            "symmetry 4",
            base,
            300,
            3.0,
            |stroke| stroke.set_copies(symmetry([2000.0, 1500.0], 0.0, 4, false)),
            None,
        );
    }
}
