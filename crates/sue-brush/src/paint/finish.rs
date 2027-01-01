//! What a stroke's coverage becomes before it meets the layer: the
//! behaviours that work on the stroke as a whole rather than dab by dab.
//!
//! A [`Field`] is a rectangle of the stroke as it stands (coverage, and a
//! color per pixel for a colored stroke). [`Finish`] shapes it, in this
//! order: the dual brush's mask, the paper texture laid once on the whole
//! stroke, the anti-overflow region, the watercolor edge (the inside
//! lighter, the rim darker, then softened) and the halftone of tone
//! scraping. The compositor shows a field of the tiles that changed, the
//! merge lays one of the whole stroke; both come from the same code, so
//! what shows while drawing is what is laid. The watercolor edge reads
//! past the rectangle it is asked for ([`Finish::apron`]), so a field cut
//! at a tile border matches the whole stroke's field there exactly.

use super::color_buffer::ColorBuffer;
use super::math::{cos_sin, pow_unit, smoothstep, unit};
use super::overflow::Region;
use super::settings::{DualMode, Tone, ToneShape, VividEdge, WatercolorEdge};
use crate::buffer::{AREA, StrokeBuffer, TILE, TileKey};
use crate::raster::PixelRect;
use crate::raster::kernel::FULL;
use crate::texture::Texture;

/// A rectangle of a stroke: coverage (0 to 1), how much darker the paint
/// gets (0 to 1, the watercolor rim), and for a colored stroke its
/// straight color, pixel by pixel, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The layer pixels the field covers.
    pub rect: PixelRect,
    /// The coverage of each pixel.
    pub alpha: Vec<f32>,
    /// How much darker each pixel's paint gets.
    pub dark: Vec<f32>,
    /// Strength of the hue-preserving rim. Zero uses the classic shading.
    pub pooling: f32,
    /// Color of a Vivid rim. The per-pixel amount is in `dark`.
    pub vividness: Option<f32>,
    /// Each pixel's color, for a stroke whose dabs differ in color.
    pub color: Option<Vec<[f32; 3]>>,
}

impl Field {
    /// An empty field over `rect`.
    #[must_use]
    pub fn empty(rect: PixelRect) -> Self {
        let n = area(rect);
        Self {
            rect,
            alpha: vec![0.0; n],
            dark: vec![0.0; n],
            pooling: 0.0,
            vividness: None,
            color: None,
        }
    }

    /// The coverage of `buffer` over `rect`.
    #[must_use]
    pub fn from_coverage(buffer: &StrokeBuffer, rect: PixelRect) -> Self {
        let mut field = Self::empty(rect);
        if rect.is_empty() {
            return field;
        }
        let width = (rect.x1 - rect.x0) as usize;
        let mut tile = vec![0_u16; AREA];
        let (k0, k1) = (
            TileKey::of_pixel(rect.x0, rect.y0),
            TileKey::of_pixel(rect.x1 - 1, rect.y1 - 1),
        );
        for ty in k0.y..=k1.y {
            for tx in k0.x..=k1.x {
                let key = TileKey { x: tx, y: ty };
                if !buffer.tile_coverage(key, &mut tile) {
                    continue;
                }
                let [ox, oy] = key.origin();
                for y in rect.y0.max(oy)..rect.y1.min(oy + TILE) {
                    for x in rect.x0.max(ox)..rect.x1.min(ox + TILE) {
                        let c = tile[((y - oy) * TILE + (x - ox)) as usize];
                        field.alpha[(y - rect.y0) as usize * width + (x - rect.x0) as usize] =
                            f32::from(c) / f32::from(FULL);
                    }
                }
            }
        }
        field
    }

    /// The colored coverage of `buffer` over `rect`.
    #[must_use]
    pub fn from_color(buffer: &ColorBuffer, rect: PixelRect) -> Self {
        let mut field = Self::empty(rect);
        let mut colors = vec![[0.0; 3]; field.alpha.len()];
        let width = (rect.x1 - rect.x0).max(0) as usize;
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                let (color, a) = buffer.pixel(x, y);
                let i = (y - rect.y0) as usize * width + (x - rect.x0) as usize;
                field.alpha[i] = a;
                colors[i] = color;
            }
        }
        field.color = Some(colors);
        field
    }

    /// The width in pixels.
    #[must_use]
    pub fn width(&self) -> usize {
        (self.rect.x1 - self.rect.x0).max(0) as usize
    }

    /// The coverage of layer pixel `(x, y)`; 0 outside the field.
    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> f32 {
        let r = self.rect;
        if x < r.x0 || x >= r.x1 || y < r.y0 || y >= r.y1 {
            return 0.0;
        }
        self.alpha[(y - r.y0) as usize * self.width() + (x - r.x0) as usize]
    }

    /// The color it lays at pixel `at`, counted row by row, `ink` where it
    /// has none of its own.
    #[must_use]
    pub fn ink_at(&self, at: usize, ink: [f32; 3]) -> [f32; 3] {
        let color = self.color.as_ref().map_or(ink, |colors| colors[at]);
        let dark = self.dark[at];
        if dark.is_nan() || dark <= 0.0 {
            color
        } else if let Some(vividness) = self.vividness {
            vivid_color(color, dark, vividness)
        } else if self.pooling > 0.0 {
            // The opt-in finish concentrates the pigment before
            // compositing. Use the same shade at any pen pressure.
            concentrate(color, dark * self.pooling)
        } else {
            // A darker rim is denser pigment, as a watercolor's edge
            // dries: each channel raised to a power above 1, so a blue rim
            // is a deeper blue rather than a gray one; at full darkness
            // the power is 4.
            color.map(|c| pow_unit(c, 1.0 + 3.0 * unit(dark)))
        }
    }

    /// Whether some of it is laid in another color than the ink's.
    #[must_use]
    pub fn is_tinted(&self) -> bool {
        self.color.is_some() || self.dark.iter().any(|dark| *dark > 0.0)
    }

    /// Leaves of it what is where `own` is, in place of all of the paint
    /// `all` that it was shaped from: both the coverage of its rectangle
    /// grown by `by` pixels, as far as its edge spread the paint.
    pub(crate) fn cut_to(&mut self, mut own: Vec<f32>, mut all: Vec<f32>, by: usize) {
        /// Less than this is no paint.
        const LEAST: f32 = 1e-4;
        let (width, wide) = (self.width(), self.width() + 2 * by);
        if width == 0 {
            return;
        }
        box_blur(&mut own, wide, by);
        box_blur(&mut all, wide, by);
        for (y, row) in self.alpha.chunks_mut(width).enumerate() {
            let at = (y + by) * wide + by;
            let share = own[at..].iter().zip(&all[at..]);
            for (alpha, (own, all)) in row.iter_mut().zip(share) {
                *alpha *= ((own + LEAST) / (all + LEAST)).min(1.0);
            }
        }
    }

    /// The part of the field over `rect`, which lies inside it.
    pub(crate) fn cropped(&self, rect: PixelRect) -> Self {
        let mut out = Self::empty(rect);
        let (w, ow) = (self.width(), out.width());
        let mut colors = self.color.as_ref().map(|_| vec![[0.0; 3]; out.alpha.len()]);
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                let from = (y - self.rect.y0) as usize * w + (x - self.rect.x0) as usize;
                let to = (y - rect.y0) as usize * ow + (x - rect.x0) as usize;
                out.alpha[to] = self.alpha[from];
                out.dark[to] = self.dark[from];
                if let (Some(c), Some(src)) = (&mut colors, &self.color) {
                    c[to] = src[from];
                }
            }
        }
        out.color = colors;
        out.pooling = self.pooling;
        out.vividness = self.vividness;
        out
    }
}

/// The pixels of `rect`.
fn area(rect: PixelRect) -> usize {
    if rect.is_empty() {
        0
    } else {
        (rect.x1 - rect.x0) as usize * (rect.y1 - rect.y0) as usize
    }
}

/// `rect` widened by `by` pixels each way.
fn grown(rect: PixelRect, by: i32) -> PixelRect {
    PixelRect {
        x0: rect.x0 - by,
        y0: rect.y0 - by,
        x1: rect.x1 + by,
        y1: rect.y1 + by,
    }
}

/// Box blurs `values` (`width` wide) by `radius` pixels each way, along
/// rows and then columns; what lies outside counts as 0.
fn box_blur(values: &mut [f32], width: usize, radius: usize) {
    if radius == 0 || width == 0 {
        return;
    }
    let height = values.len() / width;
    let span = (2 * radius + 1) as f32;
    let mut line = Vec::new();
    // Rows.
    for row in values.chunks_mut(width) {
        line.clear();
        line.extend_from_slice(row);
        let mut sum: f32 = line.iter().take(radius + 1).sum();
        for x in 0..width {
            row[x] = sum / span;
            if x + radius + 1 < width {
                sum += line[x + radius + 1];
            }
            if x >= radius {
                sum -= line[x - radius];
            }
        }
    }
    // Columns.
    let mut column = vec![0.0; height];
    for x in 0..width {
        for y in 0..height {
            column[y] = values[y * width + x];
        }
        let mut sum: f32 = column.iter().take(radius + 1).sum();
        for y in 0..height {
            values[y * width + x] = sum / span;
            if y + radius + 1 < height {
                sum += column[y + radius + 1];
            }
            if y >= radius {
                sum -= column[y - radius];
            }
        }
    }
}

/// The halftone coverage of a stroke of coverage `a` at pixel center
/// `p`, for `tone` whose screen turn is `(cos, sin)`. The share of a cell
/// the dots fill follows `a`, so a soft airbrush becomes dots that grow
/// from nothing into each other; the dots' rims are antialiased over a
/// pixel.
#[must_use]
pub fn halftone(tone: &Tone, turn: (f32, f32), a: f32, p: [f32; 2]) -> f32 {
    let a = unit(a);
    if a <= 0.0 {
        return 0.0;
    }
    if a >= 1.0 {
        return 1.0;
    }
    let cell = if tone.cell.is_finite() {
        tone.cell.max(2.0)
    } else {
        6.0
    };
    let (c, s) = turn;
    let threshold = |p: [f32; 2]| {
        let u = (c * p[0] + s * p[1]) / cell;
        let v = (-s * p[0] + c * p[1]) / cell;
        let (fu, fv) = (u - u.floor() - 0.5, v - v.floor() - 0.5);
        match tone.shape {
            ToneShape::Line => 2.0 * fv.abs(),
            ToneShape::Dot => dot_threshold(fu, fv),
        }
    };
    // The pixel is painted where `a` passes its threshold; the slope of
    // the threshold over one pixel sets the width of the antialiased
    // rim.
    let here = threshold(p);
    let across = threshold([p[0] + 1.0, p[1]]) - here;
    let down = threshold([p[0], p[1] + 1.0]) - here;
    // A step across a cell border is no slope.
    let clip = |d: f32| if d.abs() > 0.5 { 0.0 } else { d };
    let (across, down) = (clip(across), clip(down));
    let slope = (across * across + down * down).sqrt();
    unit((a - here) / slope.max(1.0e-3) + 0.5)
}

/// Steps of the table [`dot_table`] holds.
const DOT_STEPS: usize = 4096;

/// The share of a cell at or below each step of the dot shape's raw
/// threshold: so the threshold, read through it, fills exactly `a` of
/// every cell.
fn dot_table() -> &'static [f32] {
    static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        const GRID: usize = 512;
        let mut counts = vec![0_u32; DOT_STEPS + 1];
        for j in 0..GRID {
            for i in 0..GRID {
                let fu = (i as f32 + 0.5) / GRID as f32 - 0.5;
                let fv = (j as f32 + 0.5) / GRID as f32 - 0.5;
                let g = dot_raw(fu, fv);
                counts[(g * DOT_STEPS as f32) as usize] += 1;
            }
        }
        let total = (GRID * GRID) as f32;
        let mut sum = 0_u32;
        counts
            .iter()
            .map(|&n| {
                sum += n;
                sum as f32 / total
            })
            .collect()
    })
}

/// The dot shape before it is evened out: 0 at a cell's middle, 1 at its
/// corners, rising smoothly between, so the dots grow round from the
/// middle, meet, and leave round holes that close at the corners.
fn dot_raw(fu: f32, fv: f32) -> f32 {
    let middle = fu * fu + fv * fv;
    let (cu, cv) = (0.5 - fu.abs(), 0.5 - fv.abs());
    let corner = cu * cu + cv * cv;
    (middle / (middle + corner).max(1.0e-12)).clamp(0.0, 1.0)
}

/// The dot shape's threshold at `(fu, fv)` (each -0.5 to 0.5 across the
/// cell): the share of the cell that is painted before this point is.
fn dot_threshold(fu: f32, fv: f32) -> f32 {
    let table = dot_table();
    let g = dot_raw(fu, fv) * DOT_STEPS as f32;
    let i = (g as usize).min(DOT_STEPS - 1);
    let t = g - i as f32;
    let below = if i == 0 { 0.0 } else { table[i - 1] };
    // Within a step the share rises from the step below to this one.
    below + (table[i] - below) * t
}

/// The behaviours that shape a whole stroke.
#[derive(Clone, Copy, Debug, Default)]
pub struct Finish<'a> {
    /// The dual brush's coverage and how it meets the stroke's.
    pub dual: Option<(&'a StrokeBuffer, DualMode)>,
    /// A paper laid once on the whole stroke.
    pub texture: Option<Texture<'a>>,
    /// The region anti-overflow keeps the paint in.
    pub overflow: Option<&'a Region>,
    /// The watercolor edge.
    pub watercolor: Option<WatercolorEdge>,
    /// The edge widths have been scaled and should adapt to narrow marks.
    pub edge_follows_size: bool,
    /// When present, color the rim in the Vivid style.
    pub vivid: Option<VividEdge>,
    /// Amount of pigment pooling at the edge.
    pub pooling: f32,
    /// The halftone.
    pub tone: Option<Tone>,
    /// How many times as large as it was drawn the stroke is painted, 0
    /// and 1 for as it was: how far the edge reaches and is softened.
    pub by: f32,
    /// Which pixel of the sheet the pigment pools on and of the screen of
    /// dots the layer's pixel `[0, 0]` lies on.
    pub place: [i32; 2],
}

/// The size [`Finish::by`] stands for.
fn size_of(by: f32) -> f32 {
    if by > 0.0 { by } else { 1.0 }
}

impl Finish<'_> {
    /// A mask softens only the pigment, keeping the original footprint.
    /// Legacy unpooled brushes blur the coverage itself instead.
    pub(super) fn masks_rim(&self) -> bool {
        self.edge_follows_size || self.pooling > 0.0 || self.vivid.is_some()
    }

    /// How far past a rectangle the shaping reads, in pixels.
    #[must_use]
    pub fn apron(&self) -> i32 {
        self.watercolor.map_or(0, |edge| {
            if self.masks_rim() {
                return edge.pooling_apron(self.edge_follows_size, self.by);
            }
            let by = size_of(self.by);
            let reach = |v: f32| {
                if v.is_finite() {
                    v.clamp(0.0, 200.0) * by
                } else {
                    0.0
                }
            };
            // Two passes of each blur.
            (2.0 * (reach(edge.range).ceil() + reach(edge.blur).ceil())) as i32 + 1
        })
    }

    /// The stroke in `buffer` over `rect`, shaped.
    #[must_use]
    pub fn coverage(&self, buffer: &StrokeBuffer, rect: PixelRect) -> Field {
        let apron = self.apron();
        let mut field = Field::from_coverage(buffer, grown(rect, apron));
        self.shape(&mut field);
        if apron == 0 {
            field
        } else {
            field.cropped(rect)
        }
    }

    /// The colored stroke in `buffer` over `rect`, shaped.
    #[must_use]
    pub fn color(&self, buffer: &ColorBuffer, rect: PixelRect) -> Field {
        let apron = self.apron();
        let mut field = Field::from_color(buffer, grown(rect, apron));
        self.shape(&mut field);
        if apron == 0 {
            field
        } else {
            field.cropped(rect)
        }
    }

    /// Shapes `field` in place.
    pub fn shape(&self, field: &mut Field) {
        let rect = field.rect;
        let width = field.width();
        let center = |i: usize| {
            [
                (rect.x0 + (i % width) as i32) as f32 + 0.5,
                (rect.y0 + (i / width) as i32) as f32 + 0.5,
            ]
        };
        if let Some((dual, mode)) = self.dual {
            let mask = Field::from_coverage(dual, rect);
            for (a, &d) in field.alpha.iter_mut().zip(&mask.alpha) {
                *a = dual_mix(mode, *a, d);
            }
        }
        if let Some(texture) = &self.texture {
            for (y, row) in (rect.y0..).zip(field.alpha.chunks_mut(width.max(1))) {
                texture.apply_all(y, rect.x0, row);
            }
        }
        if let Some(region) = self.overflow {
            for (i, a) in field.alpha.iter_mut().enumerate() {
                if *a > 0.0 {
                    let x = rect.x0 + (i % width) as i32;
                    let y = rect.y0 + (i / width) as i32;
                    *a *= region.at(x, y);
                }
            }
        }
        if let Some(edge) = self.watercolor {
            if self.masks_rim() {
                let style = if self.vivid.is_some() {
                    Rim::Vivid
                } else if self.pooling > 0.0 {
                    Rim::Pooling
                } else {
                    Rim::Standard
                };
                field.dark = rim(
                    &field.alpha,
                    [width, 0],
                    edge,
                    [rect.x0 + self.place[0], rect.y0 + self.place[1]],
                    style,
                    self.edge_follows_size,
                    self.by,
                );
            }
            if let Some(vivid) = self.vivid {
                field.vividness = Some(unit(vivid.vividness));
                let strength = unit(vivid.strength);
                for (amount, &alpha) in field.dark.iter_mut().zip(&field.alpha) {
                    // An empty pixel must not shade a symmetry copy.
                    *amount = if alpha > 0.0 { *amount * strength } else { 0.0 };
                }
            } else if self.masks_rim() {
                field.pooling = unit(self.pooling);
                let opacity = unit(edge.opacity);
                let darkness = unit(edge.darkness);
                for (a, dark) in field.alpha.iter_mut().zip(&mut field.dark) {
                    *a *= opacity + (1.0 - opacity) * *dark;
                    *dark *= darkness;
                }
            } else {
                watercolor(field, &edge, self.by);
            }
        }
        if let Some(tone) = self.tone {
            let turn = cos_sin(tone.angle);
            let place = self.place.map(|v| v as f32);
            for (i, a) in field.alpha.iter_mut().enumerate() {
                let [x, y] = center(i);
                *a = halftone(&tone, turn, *a, [x + place[0], y + place[1]]);
            }
        }
    }
}

/// The stroke's coverage `a` through the dual brush's `d`.
#[must_use]
pub fn dual_mix(mode: DualMode, a: f32, d: f32) -> f32 {
    let (a, d) = (unit(a), unit(d));
    match mode {
        DualMode::Multiply => a * d,
        DualMode::Darken => a.min(d),
        DualMode::Subtract => a * (1.0 - d),
        DualMode::Overlay => {
            if a < 0.5 {
                2.0 * a * d
            } else {
                1.0 - 2.0 * (1.0 - a) * (1.0 - d)
            }
        }
        DualMode::Height => a * smoothstep(-0.08, 0.08, d - (1.0 - a)),
    }
}

impl WatercolorEdge {
    fn pooling_radii(self, follow: bool, by: f32) -> (usize, usize) {
        let by = size_of(by);
        let radius = |value: f32, max: f32| {
            if value.is_finite() {
                (value.clamp(0.0, max) * by).round() as usize
            } else {
                0
            }
        };
        let range = radius(self.range, 200.0);
        // Below a pixel, sample one neighbour and fade the rim's strength.
        let range = if follow && self.range > 0.0 {
            range.max(1)
        } else {
            range
        };
        (range, radius(self.blur, 50.0))
    }

    pub(super) fn pooling_apron(self, follow: bool, by: f32) -> i32 {
        let (range, blur) = self.pooling_radii(follow, by);
        // The pressure limit reads a neighbour of the smoothed coverage.
        (range + blur.max(usize::from(follow))) as i32
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rim {
    Standard,
    Pooling,
    Vivid,
}

/// Relative variation of coverage around the pixel. On a flat wash
/// this is zero. Where the wash covers only half a window it reaches
/// one, regardless of pen pressure. The two moments also find soft
/// edges, where coverage may equal the local mean. Only soften this
/// mask, so pigment never spills onto empty pixels. A row is `width`
/// long. The outer `pad` pixels are only looked at: what the mask holds
/// there is not finished. The stroke is painted `by` times as large as
/// it was drawn.
pub(super) fn rim(
    alpha: &[f32],
    [width, pad]: [usize; 2],
    edge: WatercolorEdge,
    origin: [i32; 2],
    style: Rim,
    follow: bool,
    by: f32,
) -> Vec<f32> {
    let (range, blur) = edge.pooling_radii(follow, by);
    let mut mask = vec![0.0; alpha.len()];
    if range == 0 || width == 0 {
        return mask;
    }
    let mut mean = alpha.to_vec();
    let mut scratch = vec![0.0; alpha.len()];
    let mut average = |values: &mut [f32]| {
        for r in [range.div_ceil(2), range / 2] {
            smooth(values, width, r, &mut scratch);
        }
    };
    average(&mut mean);
    if style == Rim::Standard {
        // The classic shading at the centre of a pixel, without letting
        // the final blur spread paint beyond a narrow line.
        for ((value, &a), &m) in mask.iter_mut().zip(alpha).zip(&mean) {
            if a > 0.0 {
                *value = unit(2.0 * (a - m) / a);
            }
        }
    } else {
        for (v, &a) in mask.iter_mut().zip(alpha) {
            *v = a * a;
        }
        average(&mut mask);
        for (square, &m) in mask.iter_mut().zip(&mean) {
            if *square > 0.0 {
                let rim = unit(2.0 * (1.0 - m * m / *square));
                // Tighten the transition before blurring. A gradient at a
                // feathered tip still forms a rim, even on a pale wash.
                *square = if style == Rim::Vivid {
                    smoothstep(0.10, 0.68, rim)
                } else {
                    rim
                };
            } else {
                *square = 0.0;
            }
        }
    }
    smooth(&mut mask, width, blur, &mut scratch);
    if follow {
        protect_body(&mut mask, alpha, &mean, width, range, unit(edge.range));
    }
    if style != Rim::Pooling {
        return mask;
    }
    // Pooling follows the tooth of the paper. Sample in canvas space:
    // wet and dry strokes, tile edges, preview and replay must agree.
    let height = mask.len() / width;
    let wide = |pixels: f32| (pixels * size_of(by)).round().max(1.0) as i32;
    let (broad, fine) = (wide(16.0), wide(4.0));
    for y in pad..height.saturating_sub(pad) {
        for x in pad..width.saturating_sub(pad) {
            let i = y * width + x;
            let value = &mut mask[i];
            if *value > 0.0 && alpha[i] > 0.0 {
                let (x, y) = (origin[0] + x as i32, origin[1] + y as i32);
                let tide = tooth(x, y, broad) * 0.75 + tooth(x, y, fine) * 0.34;
                let spread = *value * (1.0 - *value);
                *value = unit(*value * (0.94 + 0.18 * tide) + spread * tide * 0.82);
            }
        }
    }
    mask
}

/// On a thin taper the filter may see both sides at once and shade the
/// entire stroke. The slope of the same smoothed coverage is steep on
/// the outside and falls to zero in the middle. Its size relative to the
/// local mean is independent of the amount of paint. No extra blur or
/// per-dab pressure buffer is needed.
fn protect_body(
    mask: &mut [f32],
    alpha: &[f32],
    mean: &[f32],
    width: usize,
    range: usize,
    strength: f32,
) {
    let scale = 0.5 * range.max(2) as f32;
    let height = mean.len() / width;
    for y in 1..height.saturating_sub(1) {
        for x in 1..width - 1 {
            let i = y * width + x;
            if alpha[i] <= 0.0 {
                // A softened rim must not shade a symmetry copy outside the mark.
                mask[i] = 0.0;
            } else if mask[i] > 0.0 {
                let dx = mean[i + 1] - mean[i - 1];
                let dy = mean[i + width] - mean[i - width];
                let slope = (dx * dx + dy * dy).sqrt();
                mask[i] = strength * mask[i].min(scale * slope / mean[i].max(1.0e-8));
            }
        }
    }
}

/// Smoothly sample adjacent cells of the same paper at different scales.
fn tooth(x: i32, y: i32, pitch: i32) -> f32 {
    let weight = |p: i32| {
        let t = p.rem_euclid(pitch) as f32 / pitch as f32;
        t * t * (3.0 - 2.0 * t)
    };
    let (u, v) = (weight(x), weight(y));
    let (x, y) = (x.div_euclid(pitch), y.div_euclid(pitch));
    let grain = |x: i32, y: i32| {
        let k = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
        let k = (k ^ (k >> 16)).wrapping_mul(0x7feb_352d);
        (k >> 16) as f32 / 32768.0 - 1.0
    };
    let across = |y| grain(x, y) * (1.0 - u) + grain(x + 1, y) * u;
    across(y) * (1.0 - v) + across(y + 1) * v
}

/// The mean over `radius` pixels each way, across and then down. The sums
/// are in double precision, so that sliding in from another tile does not
/// leave a tint on a light wash. Each pass keeps several sums side by
/// side: of rows next to each other, then of a whole row of columns.
fn smooth(values: &mut [f32], width: usize, radius: usize, scratch: &mut [f32]) {
    if radius == 0 || values.is_empty() {
        return;
    }
    let span = (radius * 2 + 1) as f64;
    let mut above = values.chunks_exact(width);
    let mut below = scratch.chunks_exact_mut(width);
    loop {
        let from: [_; 4] = std::array::from_fn(|_| above.next());
        let to: [_; 4] = std::array::from_fn(|_| below.next());
        if let [Some(a), Some(b), Some(c), Some(d)] = from
            && let [Some(e), Some(f), Some(g), Some(h)] = to
        {
            slide([a, b, c, d], [e, f, g, h], radius);
            continue;
        }
        for (from, to) in from.into_iter().zip(to) {
            if let (Some(from), Some(to)) = (from, to) {
                slide([from], [to], radius);
            }
        }
        break;
    }
    let height = values.len() / width;
    let row = |y: usize| &scratch[y * width..(y + 1) * width];
    let mut sums = vec![0.0_f64; width];
    let add = |sums: &mut [f64], row: &[f32]| {
        for (sum, &value) in sums.iter_mut().zip(row) {
            *sum += f64::from(value);
        }
    };
    for y in 0..radius.min(height) {
        add(&mut sums, row(y));
    }
    for (y, out) in values.chunks_exact_mut(width).enumerate() {
        if y + radius < height {
            add(&mut sums, row(y + radius));
        }
        for (out, sum) in out.iter_mut().zip(&sums) {
            *out = (sum / span) as f32;
        }
        if y >= radius {
            for (sum, &value) in sums.iter_mut().zip(row(y - radius)) {
                *sum -= f64::from(value);
            }
        }
    }
}

/// The mean over `radius` pixels each way along `N` rows at once.
fn slide<const N: usize>(from: [&[f32]; N], to: [&mut [f32]; N], radius: usize) {
    let width = from[0].len();
    let span = (radius * 2 + 1) as f64;
    let mut sums = [0.0_f64; N];
    let add = |sums: &mut [f64; N], x: usize| {
        for (sum, row) in sums.iter_mut().zip(from) {
            *sum += f64::from(row[x]);
        }
    };
    for x in 0..radius.min(width) {
        add(&mut sums, x);
    }
    for x in 0..width {
        if x + radius < width {
            add(&mut sums, x + radius);
        }
        for k in 0..N {
            to[k][x] = (sums[k] / span) as f32;
        }
        if x >= radius {
            for (sum, row) in sums.iter_mut().zip(from) {
                *sum -= f64::from(row[x - radius]);
            }
        }
    }
}

/// Mix toward a concentrated stain, using the brightest channel as
/// the pigment's value. Vividness trades shade for more chroma and
/// light. Roll the middle channel gently toward the dominant hue as
/// the pigment concentrates. Near-neutral colors stay near neutral.
pub(super) fn vivid_color(rgb: [f32; 3], amount: f32, vividness: f32) -> [f32; 3] {
    let [r, g, b] = rgb.map(unit);
    let floor = r.min(g).min(b);
    let peak = r.max(g).max(b);
    let chroma = peak - floor;
    let light = unit(vividness);
    let tint = smoothstep(0.0, 0.18, chroma);
    let top = peak * (0.46 + 0.54 * light) + (1.0 - peak) * tint * light * 0.8;
    let bottom = top * (1.0 - tint) * (floor / peak.max(1e-6));
    [r, g, b].map(|v| {
        let t = (v - floor) / chroma.max(1e-6);
        let t = t - 0.32 * tint * t * (1.0 - t);
        let target = bottom + (top - bottom) * t;
        v + (target - v) * unit(amount)
    })
}

/// Take out some neutral light, then deepen all channels equally. The
/// ratios of the channel differences (hue) survive even at a dark edge.
pub(super) fn concentrate(rgb: [f32; 3], amount: f32) -> [f32; 3] {
    let [r, g, b] = rgb.map(unit);
    let neutral = r.min(g).min(b);
    let chroma = r.max(g).max(b) - neutral;
    let shade = unit(amount);
    let remove = neutral * shade * 0.95 * unit(5.0 * chroma);
    [r, g, b].map(|v| (v - remove) * (1.0 - 0.3 * shade))
}

/// The watercolor edge on `field`: the rim keeps its paint and darkens,
/// the inside lightens to the edge's opacity, and the result is
/// softened by the edge's blur.
fn watercolor(field: &mut Field, edge: &WatercolorEdge, by: f32) {
    let by = size_of(by);
    let width = field.width();
    if width == 0 {
        return;
    }
    let range = if edge.range.is_finite() {
        edge.range.clamp(0.0, 200.0) * by
    } else {
        0.0
    };
    // Two box passes of half the range make a soft bell about as wide as
    // the range.
    let r = ((range * 0.5).round() as usize).max(1);
    let mut inside = field.alpha.clone();
    box_blur(&mut inside, width, r);
    box_blur(&mut inside, width, r);
    let opacity = unit(edge.opacity);
    let darkness = unit(edge.darkness);
    for ((a, dark), b) in field.alpha.iter_mut().zip(&mut field.dark).zip(&inside) {
        if *a <= 0.0 {
            continue;
        }
        // How much of a rim the pixel is: 1 where the stroke is twice as
        // strong as its surroundings' mean, 0 well inside.
        let rim = unit(2.0 * (*a - b) / *a);
        *a *= opacity + (1.0 - opacity) * rim;
        *dark = darkness * rim;
    }
    let blur = if edge.blur.is_finite() {
        (edge.blur.clamp(0.0, 50.0) * by).round() as usize
    } else {
        0
    };
    if blur > 0 {
        box_blur(&mut field.alpha, width, blur);
        box_blur(&mut field.dark, width, blur);
    }
}

#[cfg(test)]
mod proportional;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Combine;
    use crate::raster::{Disc, RoundTip};
    use crate::texture::{Paper, TextureSettings};

    fn blob() -> StrokeBuffer {
        let mut buffer = StrokeBuffer::new(Combine::Max);
        buffer.committed().capsule(
            Disc::new([30.0, 60.0], 20.0, 1.0),
            Disc::new([130.0, 60.0], 20.0, 1.0),
            RoundTip::hard(1.0),
        );
        buffer
    }

    const WHOLE: PixelRect = PixelRect {
        x0: 0,
        y0: 0,
        x1: 192,
        y1: 128,
    };

    #[test]
    fn the_watercolor_edge_darkens_the_rim_and_lightens_the_inside() {
        let finish = Finish {
            watercolor: Some(WatercolorEdge {
                range: 8.0,
                opacity: 0.4,
                darkness: 0.5,
                blur: 0.0,
                after_stroke: false,
            }),
            ..Finish::default()
        };
        let field = finish.coverage(&blob(), WHOLE);
        let at = |x: i32, y: i32| field.at(x, y);
        let dark = |x: i32, y: i32| field.dark[(y * 192 + x) as usize];
        // The middle is at the edge's opacity, the rim near full.
        assert!((at(80, 60) - 0.4).abs() < 0.02, "{}", at(80, 60));
        assert!(at(80, 41) > 0.8, "{}", at(80, 41));
        assert!(dark(80, 41) > 0.3 && dark(80, 60) < 0.02);
    }

    #[test]
    fn a_field_cut_at_tile_borders_matches_the_whole_stroke() {
        let finish = Finish {
            watercolor: Some(WatercolorEdge::default()),
            ..Finish::default()
        };
        let buffer = blob();
        let whole = finish.coverage(&buffer, WHOLE);
        for key in buffer.keys() {
            let [ox, oy] = key.origin();
            let rect = PixelRect {
                x0: ox,
                y0: oy,
                x1: ox + TILE,
                y1: oy + TILE,
            };
            let part = finish.coverage(&buffer, rect);
            for y in rect.y0..rect.y1 {
                for x in rect.x0..rect.x1 {
                    assert!(
                        (part.at(x, y) - whole.at(x, y)).abs() < 1.0e-5,
                        "({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn pooling_uses_only_covered_pixels_and_is_independent_of_tile_boundaries() {
        let brush = Finish {
            watercolor: Some(WatercolorEdge {
                range: 9.0,
                blur: 2.0,
                ..WatercolorEdge::default()
            }),
            pooling: 1.0,
            ..Finish::default()
        };
        let buffer = blob();
        let full = brush.coverage(&buffer, WHOLE);
        let left = brush.coverage(&buffer, PixelRect { x1: 64, ..WHOLE });
        for y in 0..128 {
            assert_eq!(left.at(63, y), full.at(63, y));
            assert_eq!(
                left.dark[y as usize * 64 + 63],
                full.dark[y as usize * 192 + 63]
            );
        }
        assert_eq!(full.at(63, 38), 0.0);
        assert!(full.at(63, 41) > full.at(63, 60) + 0.2);
        assert_eq!(concentrate([0.4; 3], 1.0), [0.4 * 0.7; 3]);
    }

    #[test]
    fn vivid_edges_keep_the_wash_coverage_and_match_across_tiles() {
        let brush = Finish {
            watercolor: Some(WatercolorEdge {
                range: 12.0,
                blur: 2.0,
                ..WatercolorEdge::default()
            }),
            vivid: Some(VividEdge {
                strength: 1.0,
                vividness: 0.75,
            }),
            ..Finish::default()
        };
        let buffer = blob();
        let whole = brush.coverage(&buffer, WHOLE);
        let plain = Field::from_coverage(&buffer, WHOLE);
        assert_eq!(whole.alpha, plain.alpha);
        assert_eq!(whole.vividness, Some(0.75));
        assert_eq!(whole.dark[60 * 192 + 80], 0.0);
        assert!(whole.dark[41 * 192 + 80] > 0.65);
        let right = brush.coverage(&buffer, PixelRect { x0: 64, ..WHOLE });
        for row in 0..128 {
            assert_eq!(right.dark[row * 128], whole.dark[row * 192 + 64]);
        }
    }

    #[test]
    fn every_dual_mode_lays_paint_by_the_second_tip() {
        for &mode in DualMode::ALL {
            let strong = dual_mix(mode, 0.8, 1.0);
            let weak = dual_mix(mode, 0.8, 0.1);
            if mode == DualMode::Subtract {
                // Its second tip is what takes the paint away.
                assert!(weak > strong, "{mode:?}: {weak} against {strong}");
            } else {
                assert!(weak < strong, "{mode:?}: {weak} against {strong}");
            }
            assert_eq!(dual_mix(mode, 0.0, 0.7), 0.0, "{mode:?}");
        }
    }

    #[test]
    fn the_dual_brush_lays_the_stroke_through_its_dabs() {
        let mut dual = StrokeBuffer::new(Combine::Max);
        dual.committed().capsule(
            Disc::new([30.0, 50.0], 4.0, 1.0),
            Disc::new([130.0, 50.0], 4.0, 1.0),
            RoundTip::hard(1.0),
        );
        let finish = Finish {
            dual: Some((&dual, DualMode::Multiply)),
            ..Finish::default()
        };
        let field = finish.coverage(&blob(), WHOLE);
        assert_eq!(field.at(80, 50), 1.0);
        assert_eq!(field.at(80, 70), 0.0);
    }

    #[test]
    fn a_halftone_fills_its_cells_as_the_coverage_says() {
        for &shape in ToneShape::ALL {
            let tone = Tone {
                cell: 8.0,
                angle: 30.0,
                shape,
            };
            let turn = cos_sin(tone.angle);
            for &a in &[0.1_f32, 0.3, 0.5, 0.7, 0.9] {
                let mut sum = 0.0;
                let mut binary = 0;
                for y in 0..96 {
                    for x in 0..96 {
                        let c = halftone(&tone, turn, a, [x as f32 + 0.5, y as f32 + 0.5]);
                        sum += c;
                        binary += usize::from(c == 0.0 || c == 1.0);
                    }
                }
                let mean = sum / (96.0 * 96.0);
                assert!((mean - a).abs() < 0.08, "{shape:?} at {a}: {mean}");
                assert!(
                    binary > 96 * 96 / 2,
                    "{shape:?} at {a}: mostly dots, not gray"
                );
            }
        }
    }

    #[test]
    fn a_stroke_texture_breaks_the_whole_stroke_up() {
        let paper = Paper::builtin("grain").expect("grain");
        let texture = Texture::new(&paper, TextureSettings::default());
        let finish = Finish {
            texture: Some(texture),
            ..Finish::default()
        };
        let field = finish.coverage(&blob(), WHOLE);
        let inside: Vec<f32> = (40..120).map(|x| field.at(x, 60)).collect();
        let lo = inside.iter().copied().fold(1.0, f32::min);
        assert!(lo < 0.8, "{lo}");
        assert_eq!(field.at(5, 5), 0.0);
    }
}
