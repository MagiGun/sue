//! Gathering a picture's layers for compositing: what each one shows
//! (pixels, paper or a correction) and how (its style, mask, camera and
//! effects), and which tiles of the picture it has anything in.

use std::borrow::Cow;
use std::collections::HashSet;

use sue_core::{Arena, ComponentKind, EntityId, PixelFormat, RasterTile2D};
use sue_model::picture::{self, LayerKind, LayerStyle};

use super::{Compositor, FrameView, LiveStroke, RenderOptions};

#[cfg(test)]
mod bilinear_tests;
mod export;
pub(crate) use export::Floats;
mod fx;
pub(super) use fx::Cache as FxCache;
mod artwork;
mod shade;
pub(crate) use artwork::{Artwork, ArtworkSampler};

/// A correction layer's change, ready for every pixel: a table a channel
/// for corrections that treat channels apart, else the filter itself.
#[derive(Clone)]
pub(super) enum Correction {
    Table(Box<[[u8; 256]; 3]>),
    Pixel(Box<crate::filters::Filter>),
    /// In a picture of 16 bits a channel: the filter itself on the values
    /// as they are, not rounded to bytes first.
    Exact(Box<crate::filters::Filter>),
}

impl Correction {
    pub(super) fn of(filter: crate::filters::Filter) -> Self {
        if filter.per_channel() {
            let mut table = Box::new([[0_u8; 256]; 3]);
            for value in 0..=255_u8 {
                let out = filter.point([value, value, value, 255], 0, 0);
                for channel in 0..3 {
                    table[channel][usize::from(value)] = out[channel];
                }
            }
            Self::Table(table)
        } else {
            Self::Pixel(Box::new(filter))
        }
    }

    /// `rgb` (straight, 0 to 1) corrected.
    pub(super) fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        match self {
            Self::Table(table) => [0, 1, 2]
                .map(|channel| f32::from(table[channel][usize::from(byte(rgb[channel]))]) / 255.0),
            Self::Pixel(filter) => {
                let out = filter.point([byte(rgb[0]), byte(rgb[1]), byte(rgb[2]), 255], 0, 0);
                [0, 1, 2].map(|channel| f32::from(out[channel]) / 255.0)
            }
            Self::Exact(filter) => {
                let [r, g, b] = rgb.map(|value| value.clamp(0.0, 1.0));
                let out = filter.at_point([r, g, b, 1.0], 0, 0);
                [out[0], out[1], out[2]].map(|value| value.clamp(0.0, 1.0))
            }
        }
    }
}

#[derive(Clone)]
pub(super) enum Source<'a> {
    Paper([f32; 3]),
    /// A correction layer: it changes the picture below it.
    Correction(Correction),
    Raster {
        raster: Cow<'a, RasterTile2D>,
        offset: [i64; 2],
    },
    /// A folder that is not Through: its members composited on their own,
    /// bottom first, then laid on as one layer.
    Group(Vec<Layer<'a>>),
    /// A fill layer: one color (straight RGBA) everywhere.
    Solid([f32; 4]),
    /// A gradient layer.
    Gradient(Box<crate::doc::Gradient>),
    /// An image material layer: its image, placed.
    Material {
        image: Cow<'a, RasterTile2D>,
        place: crate::doc::Placement,
    },
}

/// Live color for the canvas and layer thumbnail.
pub(super) fn fill(arena: &Arena, entity: &sue_core::Entity) -> Source<'static> {
    solid(crate::doc::swatches::fill_color(arena, entity))
}

fn solid(color: sue_core::Color) -> Source<'static> {
    let color = color.to_space(sue_core::ColorSpace::Srgb);
    Source::Solid([color.rgb[0], color.rgb[1], color.rgb[2], color.alpha])
}

/// A placed image uses the direct raster path at native size when its
/// top left lies on the pixel grid. No resampling or GPU rebake is needed.
pub(super) fn material<'a>(arena: &'a Arena, entity: &sue_core::Entity) -> Option<Source<'a>> {
    crate::doc::material_image(arena, entity.id())
        .map(|image| placed_image(Cow::Borrowed(image), entity))
}

fn placed_image<'a>(image: Cow<'a, RasterTile2D>, entity: &sue_core::Entity) -> Source<'a> {
    let place = crate::doc::Placement::of(entity);
    let corner = [
        place.at[0] - image.width() as f32 * 0.5,
        place.at[1] - image.height() as f32 * 0.5,
    ];
    if !place.tile
        && place.angle == 0.0
        && place.scale.to_bits() == 1.0_f32.to_bits()
        && corner
            .iter()
            .all(|x| x.fract() == 0.0 && x.abs() <= i32::MAX as f32)
    {
        Source::Raster {
            raster: image,
            offset: corner.map(|value| value as i64),
        }
    } else {
        Source::Material { image, place }
    }
}

#[derive(Clone)]
pub(super) struct Layer<'a> {
    /// The layer's entity (none for a stand-in or a render-only group).
    pub(super) id: Option<EntityId>,
    pub(super) source: Source<'a>,
    pub(super) style: LayerStyle,
    /// Generated lighting inside an isolated group, applied to RGB only.
    pub(super) shade: bool,
    /// Drawn toward this color by this much (onion skin), keeping its
    /// alpha.
    pub(super) tint: Option<([f32; 3], f32)>,
    /// The layer mask: its cover is how much shows (see
    /// [`crate::doc::cover`]).
    pub(super) mask: Option<&'a RasterTile2D>,
    /// The picture pixel where the mask's top left sits.
    pub(super) mask_offset: [i64; 2],
    /// The masks of the Through folders it is in, and where each sits.
    pub(super) outer: Vec<(&'a RasterTile2D, [i64; 2])>,
    /// Seen through a camera: where each picture pixel looks on the layer.
    pub(super) warp: Option<[f32; 6]>,
    /// An additional inverse bend in raster coordinates.
    pub(super) bend: Option<super::PinWarp>,
    /// Its Layer Property effects.
    pub(super) effects: crate::effects::Effects,
    /// Its border's cover over the rectangle being drawn.
    pub(super) edge: Option<crate::effects::Edge>,
    /// Its watercolor edge over the rectangle: how near the paint's edge.
    pub(super) rim: Option<crate::effects::Edge>,
    /// Its extracted lines over the rectangle.
    pub(super) lines: Option<crate::effects::Lines>,
    /// Which tiles of the picture it has pixels in, when known for its
    /// current pixels.
    pub(super) occupancy: Option<std::sync::Arc<Occupancy>>,
    /// The stroke being painted on it, not in its pixels yet.
    pub(super) live: Option<std::sync::Arc<dyn LiveStroke>>,
    /// A painted stroke was already sampled into this effect pass.
    pub(super) filtered: bool,
}

impl<'a> Layer<'a> {
    /// A layer showing `source` as it is, with `style`: no mask, camera,
    /// tint or effect.
    pub(super) fn new(source: Source<'a>, style: LayerStyle) -> Self {
        Self {
            id: None,
            source,
            style,
            shade: false,
            tint: None,
            mask: None,
            mask_offset: style.offset,
            outer: Vec::new(),
            warp: None,
            bend: None,
            effects: crate::effects::Effects::default(),
            edge: None,
            rim: None,
            lines: None,
            occupancy: None,
            live: None,
            filtered: false,
        }
    }
}

/// How far past the point a camera sees its nearest pixel is taken (see
/// [`Layer::seen`]). A camera of round numbers (zoomed by a half, moved
/// by whole pixels) sees exact pixel edges along whole rows and columns,
/// where the last bit of rounding would pick the pixel, and the GPU
/// (`warped_gray` in `gpu.wgsl`) may round its sums differently: a hair
/// past them, it never does along a row.
const NEAREST_NUDGE: f32 = 1.0 / 1024.0;

/// Side of an [`Occupancy`] tile.
const OCCUPANCY_TILE: u32 = 64;

/// Which 64 pixel tiles of the picture a layer has any pixel in (alpha
/// above 0), so compositing passes over its empty ones with a bit test.
#[derive(Debug)]
pub(super) struct Occupancy {
    columns: u32,
    bits: Vec<u64>,
}

impl Occupancy {
    /// The tiles of a picture of `size` that `raster` (8-bit RGBA, placed
    /// at `offset`) covers with anything. `before` is what was found when
    /// its tiles had the revisions given with it: only the tiles written
    /// since are read again, so a stroke on a huge layer costs what it
    /// painted. Tiles never written are not read at all.
    fn of(
        raster: &RasterTile2D,
        offset: [i64; 2],
        size: [u32; 2],
        before: Option<(&Self, &[u64])>,
    ) -> Option<Self> {
        if raster.format() != PixelFormat::Rgba8 {
            return None;
        }
        raster.bytes()?;
        let columns = size[0].div_ceil(OCCUPANCY_TILE);
        let rows = size[1].div_ceil(OCCUPANCY_TILE);
        let count = (columns * rows) as usize;
        let now = raster.tile_revisions();
        let before = before.filter(|(tiles, seen)| {
            seen.len() == now.len() && tiles.bits.len() == count.div_ceil(64)
        });
        let mut found = Self {
            columns,
            bits: before.map_or_else(
                || vec![0; count.div_ceil(64)],
                |(tiles, _)| tiles.bits.clone(),
            ),
        };
        let side = i64::from(sue_core::pixels::TILE_SIZE);
        let across = i64::from(raster.width().div_ceil(sue_core::pixels::TILE_SIZE));
        let mut look = std::collections::BTreeSet::new();
        for (index, revision) in now.iter().enumerate() {
            let old = before.map(|(_, seen)| seen[index]);
            if old == Some(*revision) || (old.is_none() && raster.is_blank_tile(index)) {
                continue;
            }
            // The picture's tiles that show some of this one.
            let (tx, ty) = (index as i64 % across, index as i64 / across);
            let reach = |tile: i64, extent: u32, offset: i64, side_px: u32| {
                let from = (tile * side + offset).max(0);
                let to = ((tile + 1) * side).min(i64::from(extent)) + offset;
                let to = to.min(i64::from(side_px));
                let unit = i64::from(OCCUPANCY_TILE);
                if from < to {
                    from / unit..(to - 1) / unit + 1
                } else {
                    0..0
                }
            };
            for py in reach(ty, raster.height(), offset[1], size[1]) {
                for px in reach(tx, raster.width(), offset[0], size[0]) {
                    look.insert((py * i64::from(columns) + px) as usize);
                }
            }
        }
        let look: Vec<usize> = look.into_iter().collect();
        let across = columns.max(1) as usize;
        let any = super::tiles::each_index(look.len(), |index| {
            let place = look[index];
            Self::any(
                raster,
                offset,
                [(place % across) as i64, (place / across) as i64],
            )
        });
        for (place, any) in look.into_iter().zip(any) {
            let bit = 1 << (place % 64);
            if any {
                found.bits[place / 64] |= bit;
            } else {
                found.bits[place / 64] &= !bit;
            }
        }
        Some(found)
    }

    /// Whether `raster` at `offset` has any paint in the picture's tile
    /// `(tx, ty)`.
    fn any(raster: &RasterTile2D, offset: [i64; 2], [tx, ty]: [i64; 2]) -> bool {
        let Some(bytes) = raster.bytes() else {
            return false;
        };
        let fine = raster.fine();
        let unit = i64::from(OCCUPANCY_TILE);
        let stride = raster.width() as usize * 4;
        let within = |tile: i64, offset: i64, extent: u32| {
            let from = (tile * unit - offset).clamp(0, i64::from(extent));
            let to = ((tile + 1) * unit - offset).clamp(0, i64::from(extent));
            from as usize..to as usize
        };
        let across = within(tx, offset[0], raster.width());
        let down = within(ty, offset[1], raster.height());
        let rect = [across.start, down.start, across.end, down.end];
        if raster.is_blank_over(rect.map(|value| value as u32)) {
            return false;
        }
        down.into_iter().any(|y| {
            let row = y * stride + across.start * 4..y * stride + across.end * 4;
            bytes[row.clone()].as_chunks::<4>().0.iter().any(|p| p[3] != 0)
                // Paint of 16 bits may be too thin for a byte to show.
                || fine.is_some_and(|fine| {
                    fine[row].as_chunks::<4>().0.iter().any(|p| p[3] != 0)
                })
        })
    }

    /// `true` if the layer has any pixel in tile `index` (in rows from
    /// the top left), or the tile is not one of the picture's.
    pub(super) fn has_tile(&self, index: usize) -> bool {
        self.bits
            .get(index / 64)
            .is_none_or(|word| word & (1 << (index % 64)) != 0)
    }

    /// Runs `visit(index)` for every tile the layer has a pixel in.
    pub(super) fn each_tile(&self, mut visit: impl FnMut(usize)) {
        for (word_index, word) in self.bits.iter().enumerate() {
            let mut word = *word;
            while word != 0 {
                visit(word_index * 64 + word.trailing_zeros() as usize);
                word &= word - 1;
            }
        }
    }

    /// `true` if the layer has any pixel in the tile of picture pixel
    /// `(x, y)`.
    fn has(&self, x: u32, y: u32) -> bool {
        let index = ((y / OCCUPANCY_TILE) * self.columns + x / OCCUPANCY_TILE) as usize;
        self.bits
            .get(index / 64)
            .is_none_or(|word| word & (1 << (index % 64)) != 0)
    }
}

/// Works out the effects of `layers` that look at neighbors (border,
/// watercolor edge, extracted lines) over `rect`.
pub(super) fn prepare(layers: &mut [Layer<'_>], rect: [u32; 4]) {
    for layer in layers.iter_mut() {
        if !layer.style.visible {
            continue;
        }
        if let Source::Group(members) = &mut layer.source {
            prepare(members, rect);
            continue;
        }
        let alpha = |layer: &Layer<'_>, x: i64, y: i64| {
            if x < 0 || y < 0 {
                0.0
            } else {
                layer.sample(x as u32, y as u32)[3]
            }
        };
        if let Some((width, _)) = layer.effects.watercolor {
            // The watercolor edge: how near each pixel is to where the
            // paint stops, from inside.
            let rim = crate::effects::Edge::fading(|x, y| 1.0 - alpha(layer, x, y), rect, width);
            layer.rim = Some(rim);
        }
        if let Some((threshold, width)) = layer.effects.extract {
            let lines = crate::effects::Lines::build(
                |x, y| {
                    if x < 0 || y < 0 {
                        [0.0; 4]
                    } else {
                        layer.sample(x as u32, y as u32)
                    }
                },
                rect,
                threshold,
                width,
            );
            layer.lines = Some(lines);
        }
        let Some((width, _)) = layer.effects.border else {
            continue;
        };
        if width <= 0.0 {
            continue;
        }
        let edge = crate::effects::Edge::border(
            |x, y| {
                if x < 0 || y < 0 {
                    0.0
                } else {
                    layer.sample(x as u32, y as u32)[3]
                }
            },
            rect,
            width,
        );
        layer.edge = Some(edge);
    }
}

/// Holds the stroke being painted on any of `layers` still over what the
/// picture's `rect` shows of it (see [`LiveStroke::still`]): asked for
/// each pixel, a stroke of the brush worker has every thread wait its
/// turn at the worker's own lock.
pub(super) fn hold_live(layers: &mut [Layer<'_>], rect: [u32; 4]) {
    for layer in layers {
        if let Source::Group(members) = &mut layer.source {
            hold_live(members, rect);
            continue;
        }
        let Some(live) = &layer.live else {
            continue;
        };
        let Source::Raster { offset, .. } = &layer.source else {
            continue;
        };
        // A camera, or an effect that looks at neighbors, may read any of
        // it.
        let part = if layer.warp.is_some() || !layer.effects.is_plain() {
            live.bounds()
        } else {
            let [x0, y0, x1, y1] = rect.map(i64::from);
            Some([
                x0 - offset[0],
                y0 - offset[1],
                x1 - offset[0],
                y1 - offset[1],
            ])
        };
        if let Some(still) = part.and_then(|part| live.still(part)) {
            layer.live = Some(still);
        }
    }
}

// A warped RGBA8 layer normally samples four adjacent pixels. Look up
// the buffer and check the footprint once. A partial footprint still
// needs the ordinary transparent-border sampler.
#[inline]
fn rgba_quad(raster: &RasterTile2D, offset: [i64; 2], x: i64, y: i64) -> Option<[[u8; 4]; 4]> {
    let x = x.saturating_sub(offset[0]);
    let y = y.saturating_sub(offset[1]);
    let width = i64::from(raster.width());
    let height = i64::from(raster.height());
    if x < -1 || y < -1 || x >= width || y >= height {
        return Some([[0; 4]; 4]);
    }
    if x < 0 || y < 0 || x + 1 >= width || y + 1 >= height {
        return None;
    }
    // RasterTile2D validates the full pixel count against usize.
    let stride = width as usize;
    let at = y as usize * stride + x as usize;
    let pixels = raster.bytes()?.as_chunks::<4>().0;
    let top = &pixels[at..at + 2];
    let bottom = &pixels[at + stride..at + stride + 2];
    Some([top[0], top[1], bottom[0], bottom[1]])
}

impl Layer<'_> {
    /// `true` when the layer has nothing at picture pixel `(x, y)`, known
    /// without reading it: its tile there is empty, and nothing it does
    /// (a camera, an effect, a border) could show there anyway.
    pub(super) fn empty_at(&self, x: u32, y: u32) -> bool {
        if let Source::Group(members) = &self.source {
            return members.iter().all(|member| member.empty_at(x, y));
        }
        matches!(self.source, Source::Raster { .. })
            && self.live.is_none()
            && self.warp.is_none()
            && self.effects.is_plain()
            && self
                .occupancy
                .as_ref()
                .is_some_and(|tiles| !tiles.has(x, y))
    }

    /// The layer's straight RGBA at picture pixel `(x, y)`, through its
    /// camera when it has one.
    pub(super) fn sample(&self, x: u32, y: u32) -> [f32; 4] {
        let Some(m) = self.warp else {
            return self.texel(i64::from(x), i64::from(y));
        };
        let Source::Raster { raster, offset } = &self.source else {
            return self.texel(i64::from(x), i64::from(y));
        };
        // Bilinear, premultiplied, at the point the camera sees.
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let [wx, wy] = super::bend::map(m, self.bend.as_ref(), self.style.offset, [px, py]);
        let (wx, wy) = (wx - 0.5, wy - 0.5);
        let (x0, y0) = (wx.floor(), wy.floor());
        let (tx, ty) = (wx - x0, wy - y0);
        let weights = [
            (1.0 - tx) * (1.0 - ty),
            tx * (1.0 - ty),
            (1.0 - tx) * ty,
            tx * ty,
        ];
        let mut sum = [0.0_f32; 4];
        // Preserve tap and multiplication order, even on uniform areas.
        // Regrouping weights can change a rounded export byte.
        let mut add = |p: [f32; 4], weight: f32| {
            for channel in 0..3 {
                sum[channel] += p[channel] * p[3] * weight;
            }
            sum[3] += p[3] * weight;
        };
        if self.live.is_none()
            && raster.format() == PixelFormat::Rgba8
            && raster.fine().is_none()
            && let Some(pixels) = rgba_quad(raster, *offset, x0 as i64, y0 as i64)
        {
            if pixels[0][3] | pixels[1][3] | pixels[2][3] | pixels[3][3] == 0
                && tx.is_finite()
                && ty.is_finite()
            {
                return [0.0; 4];
            }
            for (pixel, weight) in pixels.into_iter().zip(weights) {
                add(pixel.map(super::rows::unit), weight);
            }
        } else {
            for ((dx, dy), weight) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().zip(weights) {
                add(self.texel(x0 as i64 + dx, y0 as i64 + dy), weight);
            }
        }
        if sum[3] <= 0.0 {
            return [0.0; 4];
        }
        [
            sum[0] / sum[3],
            sum[1] / sum[3],
            sum[2] / sum[3],
            sum[3].min(1.0),
        ]
    }

    /// Where on the layer picture pixel `(x, y)` looks, to the nearest
    /// pixel (for its mask).
    pub(super) fn seen(&self, x: u32, y: u32) -> Option<(u32, u32)> {
        let Some(m) = self.warp else {
            return Some((x, y));
        };
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let [wx, wy] = super::bend::map(m, self.bend.as_ref(), self.style.offset, [px, py]);
        let (wx, wy) = (wx + NEAREST_NUDGE, wy + NEAREST_NUDGE);
        (wx >= 0.0 && wy >= 0.0).then_some((wx as u32, wy as u32))
    }

    /// The layer's straight RGBA at picture pixel `(x, y)`, as it is, with
    /// the stroke being painted on it.
    fn texel(&self, x: i64, y: i64) -> [f32; 4] {
        let (Some(live), Source::Raster { raster, offset }) = (&self.live, &self.source) else {
            return self.own_texel(x, y);
        };
        let at = [x - offset[0], y - offset[1]];
        // A stroke goes over much that was never painted on: known
        // without a look at that memory (see `is_blank_over`).
        let blank = match at.map(u32::try_from) {
            [Ok(x), Ok(y)] => {
                raster.format() != PixelFormat::Gray8 && raster.is_blank_over([x, y, x + 1, y + 1])
            }
            _ => false,
        };
        let own = if blank {
            [0.0; 4]
        } else {
            self.own_texel(x, y)
        };
        live.over(at[0], at[1], own)
    }

    /// The layer's straight RGBA at picture pixel `(x, y)`, from its own
    /// pixels.
    fn own_texel(&self, x: i64, y: i64) -> [f32; 4] {
        match &self.source {
            Source::Paper(rgb) => [rgb[0], rgb[1], rgb[2], 1.0],
            // A correction has no pixels of its own, and a folder's are
            // its members' (see `rows::fold`).
            Source::Correction(_) | Source::Group(_) => [0.0; 4],
            Source::Solid(rgba) => *rgba,
            Source::Gradient(gradient) => gradient.at(x, y),
            Source::Material { image, place } => material_texel(image, place, x, y),
            Source::Raster { raster, offset } => {
                let lx = x - offset[0];
                let ly = y - offset[1];
                if lx < 0
                    || ly < 0
                    || lx >= i64::from(raster.width())
                    || ly >= i64::from(raster.height())
                {
                    return [0.0; 4];
                }
                let index = ly as usize * raster.width() as usize + lx as usize;
                if let (Some(bytes), Some(fine)) = (raster.bytes(), raster.fine()) {
                    let at = |sample: usize| super::rows::unit16(bytes[sample], fine[sample]);
                    return if raster.format() == PixelFormat::Gray8 {
                        let value = at(index);
                        [value, value, value, 1.0]
                    } else {
                        [0, 1, 2, 3].map(|channel| at(index * 4 + channel))
                    };
                }
                match raster.format() {
                    PixelFormat::Rgba8 => raster.bytes().map_or([0.0; 4], |bytes| {
                        let p = &bytes[index * 4..index * 4 + 4];
                        [
                            f32::from(p[0]) / 255.0,
                            f32::from(p[1]) / 255.0,
                            f32::from(p[2]) / 255.0,
                            f32::from(p[3]) / 255.0,
                        ]
                    }),
                    PixelFormat::Gray8 => raster.bytes().map_or([0.0; 4], |bytes| {
                        let value = f32::from(bytes[index]) / 255.0;
                        [value, value, value, 1.0]
                    }),
                    PixelFormat::RgbaF32 => raster.f32_samples().map_or([0.0; 4], |samples| {
                        let p = &samples[index * 4..index * 4 + 4];
                        [p[0], p[1], p[2], p[3]].map(|value| value.clamp(0.0, 1.0))
                    }),
                }
            }
        }
    }
}

pub(super) fn gather(arena: &Arena, picture: EntityId, options: RenderOptions) -> Vec<Layer<'_>> {
    gather_view(arena, picture, options, None)
}

/// What every layer of a gather needs to know.
struct Gathering<'v> {
    // The live plane ends at its own folder. Source ancestors and the
    // camera's outer folders are applied later by their respective passes.
    plane: Option<EntityId>,
    outside: &'v [EntityId],
    options: RenderOptions,
    view: Option<&'v FrameView>,
    dpi: f64,
    /// Correction layers work on the values as they are, not on bytes: in
    /// a picture of 16 bits a channel, anywhere but on the screen.
    deep: bool,
}

fn preview_mode(view: Option<&FrameView>, id: EntityId) -> Option<sue_model::BlendMode> {
    let (target, mode) = view?.blend_preview?;
    (target == id).then_some(mode)
}

/// Isolation and inherited masks and opacity must all follow the mode
/// being previewed, including when the folder changes to or from Through.
fn folder_mode(arena: &Arena, folder: EntityId, view: Option<&FrameView>) -> sue_model::BlendMode {
    let mode =
        preview_mode(view, folder).unwrap_or_else(|| crate::doc::folder_blend(arena, folder));
    if mode == sue_model::BlendMode::Through && view.and_then(|v| v.effects_on(folder)).is_some() {
        // An effect on a composite must not take in the backdrop. The
        // document's Through setting resumes as soon as the effect stops.
        sue_model::BlendMode::Normal
    } else {
        mode
    }
}

/// `style` of layer `id` as the Through folders around it pass it on:
/// hidden with any folder around it, and as see-through, and masked, as
/// each Through folder up to the first folder that is composited on its
/// own (that folder's composite takes the rest). The masks it passes
/// through go to `outer`.
pub(super) fn passed_through<'a>(
    arena: &'a Arena,
    id: EntityId,
    view: Option<&FrameView>,
    style: &mut LayerStyle,
    outer: &mut Vec<(&'a RasterTile2D, [i64; 2])>,
) {
    inherit(arena, id, view, style, outer, None);
}

fn around(arena: &Arena, id: EntityId, root: Option<EntityId>) -> Vec<EntityId> {
    if Some(id) == root {
        return Vec::new();
    }
    let mut chain = crate::doc::folders_around(arena, id);
    if let Some(root) = root
        && let Some(end) = chain.iter().position(|&folder| folder == root)
    {
        chain.truncate(end + 1);
    }
    chain
}

fn inherit<'a>(
    arena: &'a Arena,
    id: EntityId,
    view: Option<&FrameView>,
    style: &mut LayerStyle,
    outer: &mut Vec<(&'a RasterTile2D, [i64; 2])>,
    plane: Option<(EntityId, bool)>,
) {
    let mut through = true;
    // From the one that is drawn by itself on, no eye counts.
    let mut watched = view.is_none_or(|view| view.alone != Some(id));
    for folder in around(arena, id, plane.map(|(root, _)| root)) {
        let Ok(entity) = arena.get_by_id(folder) else {
            continue;
        };
        let mut around = LayerStyle::of(entity);
        if let Some(opacity) = view.and_then(|view| view.opacity_of(folder)) {
            around.opacity = opacity;
        }
        watched &= view.is_none_or(|view| view.alone != Some(folder));
        style.visible &= around.visible || !watched;
        if let Some((_, drafts)) = plane {
            style.visible &= (drafts || !around.draft)
                && !view.is_some_and(|frame| frame.hidden.contains(&folder));
        }
        if !through {
            continue;
        }
        if folder_mode(arena, folder, view) != sue_model::BlendMode::Through {
            through = false;
            continue;
        }
        style.opacity *= around.opacity;
        if let Some(mask) = mask_raster(arena, folder) {
            outer.push(mask);
        }
    }
}

/// The raster of `layer`'s mask while it is on, and where it sits.
fn mask_raster(arena: &Arena, layer: EntityId) -> Option<(&RasterTile2D, [i64; 2])> {
    let mask = crate::doc::mask_of(arena, layer).filter(|_| crate::doc::mask_on(arena, layer))?;
    let raster = arena
        .get_by_id(mask)
        .ok()?
        .component(ComponentKind::RasterTile2D)?
        .as_raster()?;
    Some((raster, crate::doc::mask_offset(arena, layer)?))
}

/// The layer color the folders around `id` give it when it has none of
/// its own: the nearest folder's with one on.
fn inherited_color(arena: &Arena, id: EntityId, how: &Gathering<'_>) -> crate::effects::Effects {
    let dpi = how.dpi;
    crate::doc::folders_around(arena, id)
        .into_iter()
        .filter(|folder| !how.outside.contains(folder))
        .filter_map(|folder| arena.get_by_id(folder).ok())
        .map(|folder| crate::effects::Effects::of(folder, dpi))
        .find(|effects| effects.color.is_some())
        .unwrap_or_default()
}

// Only the editing canvas can show camera members in the ordinary stack.
// Editing one child shows all the live plane's layers in their original order.
fn flat(arena: &Arena, id: EntityId, view: Option<&FrameView>) -> bool {
    use crate::three::world;
    let editing = view.and_then(|v| v.world_edit);
    if let Some(selected) = editing
        && !view.is_some_and(|v| v.world_guide)
        && world::is_world(arena, id)
        && world::owner(arena, selected) == Some(id)
    {
        return false;
    }
    if editing == Some(id) || world::owner(arena, id).is_none() {
        return true;
    }
    let Some(selected) = editing else {
        return false;
    };
    let root = world::member(arena, selected);
    if world::is_live_plane(arena, root) && world::member(arena, id) == root {
        return true;
    }
    // Adjacent exposures of the same drawing plane can appear as onion skins.
    view.is_some_and(|v| v.onion.iter().any(|s| s.cel == id))
        && crate::anim::cel_folder(arena, selected)
            .is_some_and(|folder| crate::anim::cel_folder(arena, id) == Some(folder))
}

/// One layer of the stack (not a folder), ready to composite.
fn gather_layer<'a>(
    arena: &'a Arena,
    entity: &'a sue_core::Entity,
    how: &Gathering<'_>,
    below: Option<&Layer<'a>>,
) -> Option<Layer<'a>> {
    if how.plane.is_none() && !flat(arena, entity.id(), how.view) {
        return None;
    }
    let mut style = LayerStyle::of(entity);
    style.visible |= how.view.is_some_and(|view| view.alone == Some(entity.id()));
    if let Some(mode) = preview_mode(how.view, entity.id()) {
        style.blend = mode;
    }
    if let Some(opacity) = how.view.and_then(|view| view.opacity_of(entity.id())) {
        style.opacity = opacity;
    }
    let mut outer = Vec::new();
    let shade = shade::on_base(arena, entity, style, below);
    // The base already carries the common Through folders' masks,
    // opacity and visibility. The light has its own mask and opacity.
    if !shade {
        inherit(
            arena,
            entity.id(),
            how.view,
            &mut style,
            &mut outer,
            how.plane.map(|root| (root, how.options.drafts)),
        );
    }
    let mut tint = None;
    let mut placed = None;
    if let Some(view) = how.view
        && view.hidden.contains(&entity.id())
    {
        match view
            .onion
            .iter()
            .find(|skin| how.plane.is_none() && skin.cel == entity.id())
        {
            Some(skin) => {
                style.opacity *= skin.opacity;
                tint = Some((skin.color, skin.tint));
                placed = skin.place;
                if skin.force {
                    style.visible = true;
                }
            }
            None => style.visible = false,
        }
    }
    if style.draft && !how.options.drafts {
        style.visible = false;
    }
    let source = match LayerKind::of(entity) {
        LayerKind::Raster => Source::Raster {
            raster: Cow::Borrowed(entity.component(ComponentKind::RasterTile2D)?.as_raster()?),
            offset: style.offset,
        },
        LayerKind::Paper => {
            if !how.options.paper {
                style.visible = false;
            }
            let color = picture::paper_color(entity).to_space(sue_core::ColorSpace::Srgb);
            Source::Paper(color.rgb)
        }
        LayerKind::Other if entity.class() == crate::doc::FILL_LAYER => how
            .view
            .and_then(|view| {
                let i = view
                    .fill_colors
                    .binary_search_by_key(&entity.id(), |pair| pair.0)
                    .ok()?;
                Some(view.fill_colors[i].1)
            })
            .map_or_else(|| fill(arena, entity), solid),
        LayerKind::Other if entity.class() == crate::doc::GRADIENT_LAYER => {
            Source::Gradient(Box::new(crate::doc::Gradient::of(entity)))
        }
        LayerKind::Other if entity.class() == crate::doc::MATERIAL_LAYER => {
            // A movie's picture is decoded only where it is seen.
            let movie = style
                .visible
                .then(|| crate::movie::drawn(arena, entity.id(), how.view))
                .flatten();
            if let Some(None) = movie {
                style.visible = false;
            }
            match movie.flatten() {
                Some(picture) => placed_image(Cow::Owned(picture), entity),
                None => material(arena, entity)?,
            }
        }
        LayerKind::Other if entity.class() == crate::doc::CORRECTION => {
            let filter = entity
                .property(crate::doc::CORRECTION_FILTER)
                .and_then(sue_core::Value::as_str)
                .and_then(crate::filters::Filter::from_text)?;
            Source::Correction(if how.deep {
                Correction::Exact(Box::new(filter))
            } else {
                Correction::of(filter)
            })
        }
        LayerKind::Other => return None,
    };
    let (mask, mask_offset) = match mask_raster(arena, entity.id()) {
        Some((mask, at)) => (Some(mask), at),
        None => (None, style.offset),
    };
    // Seen through the camera and keyed folders around it and its own
    // keyframes.
    let bend = how.view.and_then(|view| view.bend(entity.id())).cloned();
    // A bend alone also needs bilinear sampling and invalidates occupancy.
    let warp = placed
        .or_else(|| how.view?.warp(arena, entity.id()))
        .or_else(|| bend.as_ref().map(|_| [1., 0., 0., 1., 0., 0.]));
    let effects = if LayerKind::of(entity) == LayerKind::Raster {
        let mut effects = crate::effects::Effects::of(entity, how.dpi);
        if effects.color.is_none() {
            let around = inherited_color(arena, entity.id(), how);
            effects.color = around.color;
            effects.sub_color = around.sub_color;
        }
        // Shown in its palette color, the picture itself unchanged.
        if effects.color.is_none()
            && how.view.is_some_and(|view| view.palette_colors)
            && let Some(sue_core::Value::Color(color)) = entity.property(crate::doc::PALETTE_COLOR)
        {
            effects.color = Some(color.to_space(sue_core::ColorSpace::Srgb).rgb);
        }
        effects
    } else {
        crate::effects::Effects::default()
    };
    Some(Layer {
        id: Some(entity.id()),
        shade,
        tint,
        mask,
        mask_offset,
        outer,
        warp,
        bend,
        effects,
        ..Layer::new(source, style)
    })
}

/// A folder composited on its own, holding `members`: laid on as one
/// layer with the folder's visibility, opacity, mode, clipping and mask.
fn gather_group<'a>(
    arena: &'a Arena,
    folder: EntityId,
    members: Vec<Layer<'a>>,
    how: &Gathering<'_>,
) -> Option<Layer<'a>> {
    let entity = arena.get_by_id(folder).ok()?;
    let mut style = LayerStyle::of(entity);
    style.visible |= how.view.is_some_and(|view| view.alone == Some(folder));
    style.blend = folder_mode(arena, folder, how.view);
    style.offset = [0, 0];
    if let Some(opacity) = how.view.and_then(|view| view.opacity_of(folder)) {
        style.opacity = opacity;
    }
    let mut outer = Vec::new();
    inherit(
        arena,
        folder,
        how.view,
        &mut style,
        &mut outer,
        how.plane.map(|root| (root, how.options.drafts)),
    );
    if let Some(view) = how.view
        && view.hidden.contains(&folder)
    {
        style.visible = false;
    }
    if style.draft && !how.options.drafts {
        style.visible = false;
    }
    let (mask, mask_offset) = match mask_raster(arena, folder) {
        Some((mask, at)) => (Some(mask), at),
        None => (None, [0, 0]),
    };
    Some(Layer {
        id: Some(folder),
        mask,
        mask_offset,
        outer,
        ..Layer::new(Source::Group(members), style)
    })
}

impl FrameView {
    /// Contents of one part before the rig moves it. Preserve layer and folder
    /// masks and bake layer effects, including inherited colors. Group opacity
    /// is carried separately. Hidden expression drawings are intentional.
    pub(crate) fn avatar_pixels<'a>(
        arena: &'a Arena,
        page: &sue_core::Entity,
        id: EntityId,
    ) -> Option<Cow<'a, [u8]>> {
        let [w, h] = picture::size(page)?;
        let how = Gathering {
            plane: None,
            outside: &[],
            deep: false,
            options: RenderOptions {
                paper: false,
                drafts: false,
            },
            view: None,
            dpi: page
                .property(picture::DPI)
                .and_then(sue_core::Value::as_f64)
                .unwrap_or(72.0),
        };
        let mut layer = gather_layer(arena, arena.get_by_id(id).ok()?, &how, None)?;
        layer.style.visible = true;
        layer.style.blend = sue_model::BlendMode::Normal;
        layer.style.clip = false;
        layer.style.opacity = 1.;
        layer.outer = crate::doc::folders_around(arena, id)
            .into_iter()
            .filter_map(|i| mask_raster(arena, i))
            .collect();
        if layer.mask.is_none()
            && layer.outer.is_empty()
            && layer.effects.is_plain()
            && let Source::Raster {
                raster: Cow::Borrowed(tile),
                offset: [0, 0],
            } = &layer.source
            && tile.format() == PixelFormat::Rgba8
            && [tile.width(), tile.height()] == [w, h]
        {
            return tile.bytes().map(Cow::Borrowed);
        }
        Some(Cow::Owned(super::view::render_layers(
            vec![layer],
            [0, 0, w, h],
        )))
    }

    /// Render a single animated raster for a still layered document.
    /// Keep the original blend mode, opacity, clipping and mask out of
    /// the color plane. These belong to the receiving layer. Sample a
    /// disabled mask too so that turning it on after export still works.
    pub(crate) fn poster_planes<S: sue_core::Depth>(
        &self,
        arena: &Arena,
        picture: EntityId,
        id: EntityId,
        pixels: &mut [S],
        mask: Option<&mut [S]>,
    ) -> Option<()> {
        let page = arena.get_by_id(picture).ok()?;
        let [w, h] = picture::size(page)?;
        let how = Gathering {
            plane: None,
            outside: &[],
            deep: picture::is_deep(page),
            options: RenderOptions {
                paper: false,
                drafts: false,
            },
            view: Some(self),
            dpi: page
                .property(picture::DPI)
                .and_then(sue_core::Value::as_f64)
                .unwrap_or(72.0),
        };
        let entity = arena.get_by_id(id).ok()?;
        let mut layer = gather_layer(arena, entity, &how, None)?;
        if let Source::Raster { raster, .. } = &mut layer.source
            && entity.class() == crate::three::CLASS
            && let Some(camera) = super::scene::isolated_camera(
                entity,
                raster.format(),
                self.view_3d(id),
                self.figure(id),
            )
        {
            *raster = Cow::Owned(super::scene::draw(
                arena,
                id,
                &camera,
                [raster.width(), raster.height()],
                self.figure(id),
            )?);
        }
        layer.style.visible = true;
        layer.style.clip = false;
        layer.style.blend = sue_model::BlendMode::Normal;
        layer.style.opacity = 1.0;
        layer.outer.clear();
        layer.mask = None;
        if let Some(gray) = mask {
            let source = crate::doc::raster(arena, crate::doc::mask_of(arena, id)?)?;
            let [mx, my] = crate::doc::mask_offset(arena, id)?;
            for (y, row) in gray.chunks_exact_mut(w as usize).enumerate() {
                for (x, slot) in row.iter_mut().enumerate() {
                    *slot = layer.seen(x as u32, y as u32).map_or(S::ZERO, |(sx, sy)| {
                        S::of_unit(crate::doc::cover(
                            source,
                            i64::from(sx) - mx,
                            i64::from(sy) - my,
                        ))
                    });
                }
            }
        }
        let mut layers = [layer];
        prepare(&mut layers, [0, 0, w, h]);
        super::rows::rows(
            pixels,
            w as usize * 4,
            0,
            w as usize * h as usize,
            |y, row| {
                for (x, slot) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    *slot = super::rows::pixel(&layers, x as u32, y).map(S::of_unit);
                }
            },
        );
        Some(())
    }
}

/// The layer or folder `id` out of a gathered stack, by itself: shown,
/// laid on plainly, clipped to nothing. A Through folder is its layers as
/// they are, since it has no row of its own.
pub(super) fn alone<'a>(arena: &Arena, layers: Vec<Layer<'a>>, id: EntityId) -> Vec<Layer<'a>> {
    fn find<'a>(layers: Vec<Layer<'a>>, id: EntityId) -> Option<Layer<'a>> {
        for layer in layers {
            if layer.id == Some(id) {
                return Some(layer);
            }
            if let Source::Group(members) = layer.source
                && let Some(found) = find(members, id)
            {
                return Some(found);
            }
        }
        None
    }
    fn members<'a>(arena: &Arena, layers: Vec<Layer<'a>>, folder: EntityId) -> Vec<Layer<'a>> {
        let mut out = Vec::new();
        for layer in layers {
            let inside = layer
                .id
                .is_some_and(|id| crate::doc::folders_around(arena, id).contains(&folder));
            if inside {
                out.push(layer);
            } else if let Source::Group(inner) = layer.source {
                out.extend(members(arena, inner, folder));
            }
        }
        out
    }
    if crate::doc::is_folder(arena, id)
        && folder_mode(arena, id, None) == sue_model::BlendMode::Through
    {
        return members(arena, layers, id);
    }
    find(layers, id)
        .map(|mut layer| {
            layer.style.visible = true;
            layer.style.clip = false;
            layer.style.blend = sue_model::BlendMode::Normal;
            layer.shade = false;
            vec![layer]
        })
        .unwrap_or_default()
}

/// A one-off composite, with each visible 3D camera drawn once.
pub(super) fn gather_view<'a>(
    arena: &'a Arena,
    picture: EntityId,
    options: RenderOptions,
    view: Option<&FrameView>,
) -> Vec<Layer<'a>> {
    super::scene::CameraRasters::exact().gather(arena, picture, options, view, None)
}

/// The layers of `picture`, bottom first, ready to composite: each folder
/// that is not Through becomes one layer holding its members (see
/// [`Source::Group`]), and a Through folder's layers stay in the stack
/// the folder is in, passed its visibility, opacity and mask. `exact`: a
/// picture of 16 bits a channel is not rounded to bytes on the way.
pub(super) fn gather_stack<'a>(
    arena: &'a Arena,
    picture: EntityId,
    options: RenderOptions,
    view: Option<&FrameView>,
    exact: bool,
) -> Vec<Layer<'a>> {
    let how = Gathering {
        plane: None,
        outside: &[],
        deep: exact && crate::depth::is_deep(arena, picture),
        options,
        view,
        dpi: arena
            .get_by_id(picture)
            .ok()
            .and_then(|entity| entity.property(picture::DPI))
            .and_then(sue_core::Value::as_f64)
            .unwrap_or(72.0),
    };
    stack(arena, picture::layers(arena, picture), how)
}

// A live source uses the very same isolation, clipping, mask and shading
// rules. Its eligible ids are already in picture order, excluding cameras.
fn stack<'a>(
    arena: &'a Arena,
    ids: impl IntoIterator<Item = EntityId>,
    how: Gathering<'_>,
) -> Vec<Layer<'a>> {
    let view = how.view;
    // The folders composited on their own that are open, outermost first,
    // each with the members gathered so far; the picture's own stack is
    // the first.
    let mut open: Vec<(Option<EntityId>, Vec<Layer<'a>>)> = vec![(None, Vec::new())];
    let close = |open: &mut Vec<(Option<EntityId>, Vec<Layer<'a>>)>| {
        if let Some((Some(folder), members)) = open.pop()
            && let Some(group) = gather_group(arena, folder, members, &how)
            && let Some((_, stack)) = open.last_mut()
        {
            stack.push(group);
        }
    };
    for id in ids {
        let Ok(entity) = arena.get_by_id(id) else {
            continue;
        };
        // The folders composited on their own around it, outermost first.
        let mut chain: Vec<EntityId> = around(arena, id, how.plane)
            .into_iter()
            .filter(|folder| folder_mode(arena, *folder, view) != sue_model::BlendMode::Through)
            .collect();
        chain.reverse();
        let shared = open[1..]
            .iter()
            .zip(&chain)
            .take_while(|((folder, _), around)| *folder == Some(**around))
            .count();
        // A folder's own row comes right above its layers: what is open
        // and not around this one is finished.
        while open.len() > shared + 1 {
            close(&mut open);
        }
        if crate::doc::is_folder(arena, id) {
            continue;
        }
        // Do not insert an empty isolated group for a projected stack.
        // It could otherwise become the clipping base of unrelated layers.
        let Some(layer) = gather_layer(
            arena,
            entity,
            &how,
            if chain.len() == shared {
                open.last().and_then(|(_, stack)| stack.last())
            } else {
                None
            },
        ) else {
            continue;
        };
        for folder in &chain[shared..] {
            open.push((Some(*folder), Vec::new()));
        }
        if let Some((_, stack)) = open.last_mut() {
            shade::push(stack, layer);
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    open.pop().map(|(_, stack)| stack).unwrap_or_default()
}

/// Is this drawing the clipping base of a later layer? Follow the same
/// stack as the compositor. Through folders disappear, isolated folders
/// form a boundary, and corrections leave the last base in place.
pub(crate) fn has_clipped_layer(arena: &Arena, page: EntityId, base: EntityId) -> bool {
    fn used(rows: &[Layer<'_>], base: EntityId) -> bool {
        for (index, row) in rows.iter().enumerate() {
            // A correction clipped to it wraps it in a group of no id.
            let wrapped = matches!(&row.source, Source::Group(inner) if row.id.is_none()
                && inner.first().is_some_and(|first| first.id == Some(base))
                && !used(inner, base));
            if row.id == Some(base) || wrapped {
                return rows[index + 1..]
                    .iter()
                    .find(|later| !matches!(later.source, Source::Correction(_)))
                    .is_some_and(|later| later.style.clip);
            }
            if let Source::Group(inner) = &row.source
                && used(inner, base)
            {
                return true;
            }
        }
        false
    }
    used(
        &gather_stack(arena, page, RenderOptions::default(), None, false),
        base,
    )
}

/// The drawing of the review note `view` shows over `picture`. It is in no
/// layer stack: only what paints a screen asks for it.
pub(super) fn review_layer<'a>(
    arena: &'a Arena,
    picture: EntityId,
    view: Option<&FrameView>,
) -> Option<Layer<'a>> {
    let sheet = arena.get_by_id(view?.review?).ok()?;
    let size = arena.get_by_id(picture).ok().and_then(picture::size)?;
    let style = LayerStyle::of(sheet);
    let raster = sheet.component(ComponentKind::RasterTile2D)?.as_raster()?;
    let source = Source::Raster {
        raster: Cow::Borrowed(raster),
        offset: style.offset,
    };
    let [across, down] = crate::review::scale_on(sheet, size);
    Some(Layer {
        id: Some(sheet.id()),
        warp: ([across, down] != [1.0, 1.0]).then_some([across, 0.0, 0.0, down, 0.0, 0.0]),
        ..Layer::new(source, style)
    })
}

impl Compositor {
    pub(super) fn screen_layers<'a>(&mut self, arena: &'a Arena) -> Vec<Layer<'a>> {
        let mut layers = self.camera_rasters.gather(
            arena,
            self.picture,
            RenderOptions::default(),
            self.view.as_ref(),
            self.live.as_ref(),
        );
        layers.extend(review_layer(arena, self.picture, self.view.as_ref()));
        layers
    }

    /// Gives `layers` the occupancy kept for their current pixels. With
    /// `find`, layers without one get it worked out (on every core), as a
    /// full composite does; a stroke's refresh does not, so the layer being
    /// painted is read everywhere.
    pub(super) fn attach(&mut self, arena: &Arena, layers: &mut [Layer<'_>], find: bool) {
        let mut all = Vec::new();
        every_layer(layers, &mut all);
        if let Some(live) = &self.live
            && live.projected_revision().is_none()
        {
            for layer in &mut all {
                if !layer.filtered && layer.id == Some(live.layer()) {
                    layer.live = Some(live.clone());
                }
            }
        }
        let size = self.size;
        let mut missing = Vec::new();
        for layer in &mut all {
            let (Some(id), Source::Raster { raster, offset }) = (layer.id, &layer.source) else {
                continue;
            };
            let Ok(entity) = arena.get_by_id(id) else {
                continue;
            };
            // By the pixels' own revisions, not the entity's: a new
            // name or a lock does not make the layer be read again.
            let _ = entity;
            match self.occupancy.get(&id) {
                Some(kept) if kept.is_of(raster, *offset) => {
                    layer.occupancy = Some(kept.tiles.clone());
                }
                kept if find => missing.push((
                    &mut layer.occupancy,
                    id,
                    raster.as_ref(),
                    *offset,
                    kept.filter(|kept| kept.offset == *offset),
                )),
                _ => {}
            }
        }
        type Asked<'a> = (&'a RasterTile2D, [i64; 2], Option<&'a KeptOccupancy>);
        let rasters: Vec<Asked<'_>> = missing
            .iter()
            .map(|(_, _, raster, offset, kept)| (*raster, *offset, *kept))
            .collect();
        let found: Vec<Option<Occupancy>> = rasters
            .iter()
            .map(|(raster, offset, kept)| {
                let before = kept.map(|kept| (kept.tiles.as_ref(), kept.revisions.as_slice()));
                Occupancy::of(raster, *offset, size, before)
            })
            .collect();
        let mut fresh = Vec::new();
        for ((occupancy, id, raster, offset, _), tiles) in missing.into_iter().zip(found) {
            if let Some(tiles) = tiles {
                let tiles = std::sync::Arc::new(tiles);
                *occupancy = Some(tiles.clone());
                fresh.push((
                    id,
                    KeptOccupancy {
                        revisions: raster.tile_revisions().to_vec(),
                        offset,
                        tiles,
                    },
                ));
            }
        }
        self.occupancy.extend(fresh);
        // Layers that are gone keep nothing.
        let present: HashSet<EntityId> = all.iter().filter_map(|layer| layer.id).collect();
        self.occupancy.retain(|id, _| present.contains(id));
    }
}

/// What was found of a layer's tiles, and for which pixels.
#[derive(Debug)]
pub(super) struct KeptOccupancy {
    /// The raster's tile revisions then.
    revisions: Vec<u64>,
    offset: [i64; 2],
    tiles: std::sync::Arc<Occupancy>,
}

impl KeptOccupancy {
    fn is_of(&self, raster: &RasterTile2D, offset: [i64; 2]) -> bool {
        self.offset == offset && self.revisions == raster.tile_revisions()
    }
}

/// Every layer of `layers` with pixels of its own, the members of
/// folders included, into `out`.
fn every_layer<'s, 'a>(layers: &'s mut [Layer<'a>], out: &mut Vec<&'s mut Layer<'a>>) {
    for layer in layers {
        if !matches!(layer.source, Source::Group(_)) {
            out.push(layer);
        } else if let Source::Group(members) = &mut layer.source {
            every_layer(members, out);
        }
    }
}

/// An image material's straight RGBA at picture pixel `(x, y)`: bilinear
/// between the image pixels it looks at, clear off the image unless it
/// tiles.
fn material_texel(image: &RasterTile2D, place: &crate::doc::Placement, x: i64, y: i64) -> [f32; 4] {
    let size = [image.width(), image.height()];
    if size[0] == 0 || size[1] == 0 || image.format() != PixelFormat::Rgba8 {
        return [0.0; 4];
    }
    let Some(bytes) = image.bytes() else {
        return [0.0; 4];
    };
    let [u, v] = place.look(size, x as f32 + 0.5, y as f32 + 0.5);
    let (u, v) = (u - 0.5, v - 0.5);
    let (x0, y0) = (u.floor(), v.floor());
    let (tx, ty) = (u - x0, v - y0);
    let texel = |ix: i64, iy: i64| -> [f32; 4] {
        let (w, h) = (i64::from(size[0]), i64::from(size[1]));
        let (ix, iy) = if place.tile {
            (ix.rem_euclid(w), iy.rem_euclid(h))
        } else if ix < 0 || iy < 0 || ix >= w || iy >= h {
            return [0.0; 4];
        } else {
            (ix, iy)
        };
        let at = (iy as usize * size[0] as usize + ix as usize) * 4;
        let p = &bytes[at..at + 4];
        if let Some(fine) = image.fine() {
            return [0, 1, 2, 3].map(|c| super::rows::unit16(p[c], fine[at + c]));
        }
        [0, 1, 2, 3].map(|channel| f32::from(p[channel]) / 255.0)
    };
    let mut sum = [0.0_f32; 4];
    for (dx, dy, weight) in [
        (0, 0, (1.0 - tx) * (1.0 - ty)),
        (1, 0, tx * (1.0 - ty)),
        (0, 1, (1.0 - tx) * ty),
        (1, 1, tx * ty),
    ] {
        let p = texel(x0 as i64 + dx, y0 as i64 + dy);
        for channel in 0..3 {
            sum[channel] += p[channel] * p[3] * weight;
        }
        sum[3] += p[3] * weight;
    }
    if sum[3] <= 0.0 {
        return [0.0; 4];
    }
    [
        sum[0] / sum[3],
        sum[1] / sum[3],
        sum[2] / sum[3],
        sum[3].min(1.0),
    ]
}
