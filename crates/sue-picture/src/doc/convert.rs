//! Changing a whole picture's size, resolution and orientation, and
//! turning a layer from one kind into another (Rasterize, Convert Layer).

use sue_core::txn::{Relate, SetProperty, SpawnEntity};
use sue_core::{Arena, CHILD, Depth, Entity, EntityId, PixelFormat, RasterTile2D, Relation, Value};
use sue_model::picture::{self, LayerStyle};

use super::{
    Edit, MAX_SIDE, MEMBER, delete, folder_of, key_above, layers, mask_of, raster, size_of,
};

use crate::review::{Canvas, follow_canvas};
use crate::rulers::canvas::{Map, follow};

/// RGBA pixels resized to `to`: averaged over each new pixel's area when
/// smaller, bilinear when larger, premultiplied so edges stay clean.
#[must_use]
pub fn resize_rgba<S: Depth>(pixels: &[S], from: [u32; 2], to: [u32; 2]) -> Vec<S> {
    let to = to.map(|side| side.max(1));
    let mut out = vec![S::ZERO; to[0] as usize * to[1] as usize * 4];
    resize_into(pixels, from, to, 0, 0, &mut out);
    out
}

/// Fills consecutive rows of a resized image, starting at output row
/// `top`. The caller composites just the requested full-width source
/// rows, including the pixels across either edge needed by the filter.
/// Every band uses the whole image's scale and pixel centers.
///
/// Returns false for an invalid range or buffer length.
#[must_use]
pub fn resize_rgba_rows<S: Depth>(
    from: [u32; 2],
    to: [u32; 2],
    top: u32,
    out: &mut [S],
    read: impl FnOnce(std::ops::Range<u32>) -> Vec<S>,
) -> bool {
    let Some(stride) = (to[0] as usize).checked_mul(4) else {
        return false;
    };
    if from.contains(&0) || to.contains(&0) || out.is_empty() || !out.len().is_multiple_of(stride) {
        return false;
    }
    let Ok(rows) = u32::try_from(out.len() / stride) else {
        return false;
    };
    let Some(end) = top.checked_add(rows).filter(|end| *end <= to[1]) else {
        return false;
    };
    if from == to {
        let pixels = read(top..end);
        if pixels.len() != out.len() {
            return false;
        }
        out.copy_from_slice(&pixels);
        return true;
    }
    let sy = from[1] as f32 / to[1] as f32;
    let start = ((top as f32 * sy) as u32).saturating_sub(1);
    let stop = ((end as f32 * sy).ceil() as u32)
        .saturating_add(1)
        .min(from[1]);
    let Some(length) = (from[0] as usize)
        .checked_mul(4)
        .and_then(|stride| stride.checked_mul(stop.saturating_sub(start) as usize))
    else {
        return false;
    };
    if length == 0 || length > u32::MAX as usize {
        return false;
    }
    let source = read(start..stop);
    if source.len() != length {
        return false;
    }
    resize_into(&source, from, to, start, top, out);
    true
}

fn resize_into<S: Depth>(
    pixels: &[S],
    from: [u32; 2],
    to: [u32; 2],
    first: u32,
    top: u32,
    out: &mut [S],
) {
    let (w, h) = (from[0].max(1), from[1].max(1));
    let (nw, nh) = (to[0].max(1), to[1].max(1));
    let (sx, sy) = (w as f32 / nw as f32, h as f32 / nh as f32);
    let available = (pixels.len() / (w as usize * 4)) as u32;
    for (index, row) in out.chunks_exact_mut(nw as usize * 4).enumerate() {
        let y = top + index as u32;
        for x in 0..nw {
            let pixel = if sx <= 1.0 && sy <= 1.0 {
                crate::warp::sample(
                    pixels,
                    w,
                    available,
                    (x as f32 + 0.5) * sx,
                    (y as f32 + 0.5) * sy - first as f32,
                )
            } else {
                // The average of the source pixels this one covers.
                let (x0, x1) = (
                    ((x as f32 * sx) as u32).min(w - 1),
                    (((x + 1) as f32 * sx).ceil() as u32).min(w),
                );
                let (y0, y1) = (
                    ((y as f32 * sy) as u32).min(h - 1),
                    (((y + 1) as f32 * sy).ceil() as u32).min(h),
                );
                let (mut sum, mut alpha, mut count) = ([0.0_f32; 3], 0.0_f32, 0.0_f32);
                for py in y0..y1.max(y0 + 1) {
                    for px in x0..x1.max(x0 + 1) {
                        let at = ((py - first) as usize * w as usize + px as usize) * 4;
                        let a = pixels[at + 3].unit();
                        for (channel, value) in sum.iter_mut().zip(&pixels[at..at + 3]) {
                            *channel += value.level() * a;
                        }
                        alpha += a;
                        count += 1.0;
                    }
                }
                if alpha <= 0.0 {
                    [S::ZERO; 4]
                } else {
                    [
                        S::round(sum[0] / alpha),
                        S::round(sum[1] / alpha),
                        S::round(sum[2] / alpha),
                        S::round(alpha / count * 255.0),
                    ]
                }
            };
            row[x as usize * 4..][..4].copy_from_slice(&pixel);
        }
    }
}

/// `tile` (straight RGBA) made to fit inside `size` keeping its shape,
/// never larger than it is, in the middle of a clear picture of `size`.
#[must_use]
pub fn fitted(tile: &RasterTile2D, size: [u32; 2]) -> Option<RasterTile2D> {
    let from = [tile.width(), tile.height()];
    let scale = (f64::from(size[0]) / f64::from(from[0]))
        .min(f64::from(size[1]) / f64::from(from[1]))
        .min(1.0);
    let to = [
        ((f64::from(from[0]) * scale).round() as u32).max(1),
        ((f64::from(from[1]) * scale).round() as u32).max(1),
    ];
    if tile.format() != PixelFormat::Rgba8 {
        return None;
    }
    if tile.is_deep() {
        centered::<u16>(tile, to, size)
    } else {
        centered::<u8>(tile, to, size)
    }
}

/// `tile` made `to` large, in the middle of a clear picture of `size`.
fn centered<S: Depth>(tile: &RasterTile2D, to: [u32; 2], size: [u32; 2]) -> Option<RasterTile2D> {
    let from = [tile.width(), tile.height()];
    let rgba = S::read(tile)?;
    let fitted = if to == from {
        rgba.into_owned()
    } else {
        resize_rgba(&rgba, from, to)
    };
    let mut out = vec![S::ZERO; (size[0] * size[1] * 4) as usize];
    let (left, top) = ((size[0] - to[0]) / 2, (size[1] - to[1]) / 2);
    for y in 0..to[1] {
        let row = (y * to[0] * 4) as usize;
        let at = (((top + y) * size[0] + left) * 4) as usize;
        out[at..at + (to[0] * 4) as usize]
            .copy_from_slice(&fitted[row..row + (to[0] * 4) as usize]);
    }
    S::raster(size[0], size[1], PixelFormat::Rgba8, out).ok()
}

/// Text shapes (frame panels, balloons) with every number pair moved by
/// `shift` and then scaled by `scale`.
pub(super) fn move_shapes(text: &str, shift: [f32; 2], scale: [f32; 2]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut axis = 0;
    let mut number = String::new();
    let flush = |number: &mut String, out: &mut String, axis: &mut usize| {
        if number.is_empty() {
            return;
        }
        let value: f32 = number.parse().unwrap_or(0.0);
        let moved = (value + shift[*axis % 2]) * scale[*axis % 2];
        out.push_str(&moved.round().to_string());
        *axis += 1;
        number.clear();
    };
    for ch in text.chars() {
        if ch.is_ascii_digit() || ch == '.' || (ch == '-' && number.is_empty()) {
            number.push(ch);
        } else {
            flush(&mut number, &mut out, &mut axis);
            if ch == ';' || ch == ':' {
                axis = 0;
            }
            out.push(ch);
        }
    }
    flush(&mut number, &mut out, &mut axis);
    out
}

/// The edit that changes `picture`'s canvas to `size`, every layer's
/// pixels moved by `shift` (where the old top left corner lands) and cut
/// or widened to the new canvas: Change Canvas Size and Crop.
///
/// # Errors
/// If the size is out of range.
pub fn resize_canvas(
    arena: &Arena,
    picture: EntityId,
    size: [u32; 2],
    shift: [i64; 2],
) -> Result<Edit, String> {
    let [width, height] = size;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(tr!("canvas-must-1-pixels-side", MAX_SIDE = MAX_SIDE));
    }
    let mut edit = Edit::new(tr!("change-canvas-size"))
        .then(SetProperty::new(picture, picture::WIDTH, i64::from(width)))
        .then(SetProperty::new(
            picture,
            picture::HEIGHT,
            i64::from(height),
        ));
    for info in layers(arena, picture) {
        edit = live_moved(
            arena,
            info.id,
            edit,
            [shift[0] as f32, shift[1] as f32],
            [1.0, 1.0],
        );
        // Every 8-bit raster layer ends at the canvas's corner.
        let placed =
            if raster(arena, info.id).is_some_and(|tile| tile.format() == PixelFormat::Rgba8) {
                [0, 0]
            } else {
                info.style.offset
            };
        edit = mask_resized(arena, info.id, edit, [0, 0], placed, |mask, at| {
            let at = [at[0] + shift[0], at[1] + shift[1]];
            covered(mask.is_deep(), mask, at, size)
        })?;
        let Some(raster) = raster(arena, info.id) else {
            continue;
        };
        if raster.bytes().is_none() || raster.format() != PixelFormat::Rgba8 {
            continue;
        }
        let at = [
            info.style.offset[0] + shift[0],
            info.style.offset[1] + shift[1],
        ];
        let tile = shifted(raster, size, at).ok_or(tr!("layer-not-8-bit"))?;
        edit = edit.then(sue_core::txn::ReplaceComponent::new(
            info.id,
            tile,
            tr!("change-canvas-size"),
        ));
        if info.style.offset != [0, 0] {
            edit = edit
                .then(SetProperty::new(info.id, picture::X, 0_i64))
                .then(SetProperty::new(info.id, picture::Y, 0_i64));
        }
        edit = source_moved(arena, info.id, edit, at);
    }
    let map = Map::moved(shift.map(|value| value as f32));
    edit = follow(arena, picture, edit, &map, true);
    Ok(follow_canvas(
        arena,
        picture,
        edit,
        Canvas::Resized { size, shift },
    ))
}

/// How far down the drawing on `picture` reaches, in pixels: the lowest
/// row of any layer, shown or hidden, that is not flat. Rows of a single
/// color from side to side at the bottom of a layer are its background.
#[must_use]
pub fn drawn_height(arena: &Arena, picture: EntityId) -> u32 {
    let Ok([_, height]) = size_of(arena, picture) else {
        return 0;
    };
    layers(arena, picture)
        .iter()
        .filter_map(|info| {
            let tile = raster(arena, info.id).filter(|tile| tile.format() == PixelFormat::Rgba8)?;
            let last = if tile.is_deep() {
                last_drawn::<u16>(tile)
            } else {
                last_drawn::<u8>(tile)
            }?;
            let row = (last / tile.width() as usize) as i64 + 1 + info.style.offset[1];
            Some(row.clamp(0, i64::from(height)) as u32)
        })
        .max()
        .unwrap_or(0)
}

/// The last pixel of `tile` that differs from its last one, the ground.
fn last_drawn<S: Depth>(tile: &RasterTile2D) -> Option<usize> {
    let samples = S::read(tile)?;
    let (pixels, _) = samples.as_chunks::<4>();
    // Clear pixels are all alike, whatever color they keep.
    let color = |pixel: &[S; 4]| {
        if pixel[3] == S::ZERO {
            [S::ZERO; 4]
        } else {
            *pixel
        }
    };
    let ground = color(pixels.last()?);
    pixels.iter().rposition(|pixel| color(pixel) != ground)
}

/// `edit` followed by moving what `layer`'s pixels are drawn from by `by`
/// with them: the lines of a vector layer, the place of words, effect
/// lines, frames and balloons. All of these are kept in the layer's own
/// pixels, so an edit draws them again where they were.
fn source_moved(arena: &Arena, layer: EntityId, mut edit: Edit, by: [i64; 2]) -> Edit {
    let Ok(entity) = arena.get_by_id(layer) else {
        return edit;
    };
    if by == [0, 0] {
        return edit;
    }
    let shift = by.map(|value| value as f32);
    if crate::vector::is_vector(arena, layer) {
        let lines = crate::vector::lines(&crate::vector::geometry(arena, layer));
        let all: Vec<usize> = (0..lines.len()).collect();
        let lines = crate::vector::moved(&lines, &all, shift);
        edit = edit.then(sue_core::txn::SetExtension::set(
            layer,
            crate::vector::to_geometry(&lines),
        ));
    }
    if entity.class() == super::TEXT {
        for (key, axis) in [("text.x", 0), ("text.y", 1)] {
            if let Some(at) = entity.property(key).and_then(Value::as_f64) {
                edit = edit.then(SetProperty::new(layer, key, at + by[axis] as f64));
            }
        }
        for key in ["text.path", "text.box"] {
            if let Some(points) = entity.property(key).and_then(Value::as_str) {
                edit = edit.then(SetProperty::new(layer, key, points_moved(points, shift)));
            }
        }
    }
    if let Some(mut lines) = entity
        .property(crate::manga::EFFECT_SPEC)
        .and_then(Value::as_str)
        .and_then(crate::manga::EffectLines::decode)
    {
        for point in [&mut lines.a, &mut lines.b] {
            *point = [point[0] + shift[0], point[1] + shift[1]];
        }
        edit = edit.then(SetProperty::new(
            layer,
            crate::manga::EFFECT_SPEC,
            lines.encode(),
        ));
    }
    shapes_moved(arena, layer, edit, shift, [1.0, 1.0])
}

/// `points`, numbers apart by `,` and `;`, x and y in turn, moved by `by`.
fn points_moved(points: &str, by: [f32; 2]) -> String {
    points
        .split(';')
        .map(|group| {
            group
                .split(',')
                .enumerate()
                .map(|(index, number)| match number.trim().parse::<f32>() {
                    Ok(value) => (value + by[index % 2]).to_string(),
                    Err(_) => number.to_owned(),
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// `edit` followed by moving a frame's or balloon layer's shapes too.
fn shapes_moved(
    arena: &Arena,
    layer: EntityId,
    mut edit: Edit,
    shift: [f32; 2],
    scale: [f32; 2],
) -> Edit {
    let Ok(entity) = arena.get_by_id(layer) else {
        return edit;
    };
    for key in [crate::manga::PANELS, crate::manga::SHAPES] {
        if let Some(text) = entity.property(key).and_then(Value::as_str) {
            edit = edit.then(SetProperty::new(
                layer,
                key,
                move_shapes(text, shift, scale),
            ));
        }
    }
    edit
}

/// A raster whose samples lie elsewhere than in the one it comes from.
trait Remake {
    /// The samples of a raster of `size`, `step` of them a pixel.
    fn remake<T: Copy + Default>(&self, old: &[T], size: [u32; 2], step: usize) -> Vec<T>;
}

/// The pixels of `raster` in new places, in a raster of `size`: its bytes
/// and its fine part alike, so nothing is rounded.
fn remade(
    raster: &RasterTile2D,
    size: [u32; 2],
    how: &impl Remake,
) -> Result<RasterTile2D, String> {
    let step = raster.format().channels();
    let bytes = how.remake(raster.bytes().unwrap_or_default(), size, step);
    match raster.fine() {
        Some(fine) => {
            let fine = how.remake(fine, size, step);
            RasterTile2D::from_parts(size[0], size[1], raster.format(), bytes, Some(fine))
        }
        None => RasterTile2D::from_bytes(size[0], size[1], raster.format(), bytes),
    }
    .map_err(|error| error.to_string())
}

/// Moved so the old top left corner lands at `at`, cut or widened with
/// clear pixels. The old raster is `width` wide.
struct Moved {
    width: u32,
    at: [i64; 2],
}

impl Remake for Moved {
    fn remake<T: Copy + Default>(&self, old: &[T], size: [u32; 2], step: usize) -> Vec<T> {
        let [width, height] = size.map(i64::from);
        let mut out = vec![T::default(); (width * height) as usize * step];
        let stride = self.width as usize * step;
        if stride == 0 {
            return out;
        }
        // The columns of the old raster that lie in the new one.
        let from = (-self.at[0]).max(0);
        let to = (width - self.at[0]).min(i64::from(self.width));
        if from >= to {
            return out;
        }
        for (y, row) in old.chunks_exact(stride).enumerate() {
            let ty = y as i64 + self.at[1];
            if ty < 0 || ty >= height {
                continue;
            }
            let at = (ty * width + from + self.at[0]) as usize * step;
            let part = &row[from as usize * step..to as usize * step];
            out[at..at + part.len()].copy_from_slice(part);
        }
        out
    }
}

/// `raster` on a clear canvas of `size`, its top left corner at `at`, cut
/// where it reaches past. `None` for float pixels.
#[must_use]
pub fn shifted(raster: &RasterTile2D, size: [u32; 2], at: [i64; 2]) -> Option<RasterTile2D> {
    raster.bytes()?;
    let width = raster.width();
    remade(raster, size, &Moved { width, at }).ok()
}

/// Turned a quarter to the right (`true`) or to the left.
struct Turned(bool);

impl Remake for Turned {
    fn remake<T: Copy + Default>(&self, old: &[T], [h, w]: [u32; 2], step: usize) -> Vec<T> {
        let mut out = vec![T::default(); old.len()];
        for ny in 0..w {
            for nx in 0..h {
                let (ox, oy) = if self.0 {
                    (ny, h - 1 - nx)
                } else {
                    (w - 1 - ny, nx)
                };
                let from = (oy * w + ox) as usize * step;
                let to = (ny * h + nx) as usize * step;
                out[to..to + step].copy_from_slice(&old[from..from + step]);
            }
        }
        out
    }
}

/// `raster` turned a quarter, to the right (`true`) or to the left.
pub(crate) fn turned(raster: &RasterTile2D, right: bool) -> Result<RasterTile2D, String> {
    let size = [raster.height(), raster.width()];
    remade(raster, size, &Turned(right))
}

/// `raster` mirrored across, up and down, or both.
pub(crate) fn mirrored(
    raster: &RasterTile2D,
    across: bool,
    down: bool,
) -> Result<RasterTile2D, String> {
    let size = [raster.width(), raster.height()];
    remade(raster, size, &Mirrored { across, down })
}

/// Mirrored across, up and down, or both.
struct Mirrored {
    across: bool,
    down: bool,
}

impl Remake for Mirrored {
    fn remake<T: Copy + Default>(&self, old: &[T], [w, h]: [u32; 2], step: usize) -> Vec<T> {
        let mut out = vec![T::default(); old.len()];
        for y in 0..h {
            let from_y = if self.down { h - 1 - y } else { y };
            for x in 0..w {
                let from_x = if self.across { w - 1 - x } else { x };
                let from = (from_y * w + from_x) as usize * step;
                let to = (y * w + x) as usize * step;
                out[to..to + step].copy_from_slice(&old[from..from + step]);
            }
        }
        out
    }
}

/// RGBA pixels resampled to `to` for Change Image Resolution, through
/// the shared resampler that exports use: bicubic, in premultiplied
/// alpha, wide enough when shrinking that every source pixel counts.
fn resampled<S: Depth>(pixels: &[S], from: [u32; 2], to: [u32; 2]) -> Vec<S> {
    let from = (from[0].max(1), from[1].max(1));
    let to = (to[0].max(1), to[1].max(1));
    sue_io::picture_ops::resize(pixels, from, to, sue_io::picture_ops::Filter::Bicubic)
}

/// `raster` resampled to `to`.
fn raster_resampled<S: Depth>(raster: &RasterTile2D, to: [u32; 2]) -> Result<RasterTile2D, String> {
    let from = [raster.width(), raster.height()];
    let pixels = S::read(raster).unwrap_or_default();
    S::raster(to[0], to[1], raster.format(), resampled(&pixels, from, to))
        .map_err(|error| error.to_string())
}

/// The cover of `mask` (placed at `at`) over a picture of `from`,
/// resampled to `to`.
fn cover_resampled<S: Depth>(
    mask: &RasterTile2D,
    at: [i64; 2],
    from: [u32; 2],
    to: [u32; 2],
) -> Option<RasterTile2D> {
    let rgba: Vec<S> = placed_cover::<S>(mask, at, from)
        .into_iter()
        .flat_map(|cover| [S::FULL, S::FULL, S::FULL, cover])
        .collect();
    let cover = resampled(&rgba, from, to)
        .iter()
        .skip(3)
        .step_by(4)
        .copied()
        .collect();
    S::raster(to[0], to[1], PixelFormat::Gray8, cover).ok()
}

/// The edit that resamples `picture` and every layer to `size`, at
/// `dpi`: Change Image Resolution.
///
/// # Errors
/// If the size is out of range.
pub fn resample(
    arena: &Arena,
    picture: EntityId,
    size: [u32; 2],
    dpi: f64,
) -> Result<Edit, String> {
    let [width, height] = size;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(tr!("picture-must-1-pixels-side", MAX_SIDE = MAX_SIDE));
    }
    let [old_w, old_h] = size_of(arena, picture)?;
    let deep = crate::depth::is_deep(arena, picture);
    let scale = [width as f32 / old_w as f32, height as f32 / old_h as f32];
    let mut edit = Edit::new(tr!("change-image-resolution"))
        .then(SetProperty::new(picture, picture::WIDTH, i64::from(width)))
        .then(SetProperty::new(
            picture,
            picture::HEIGHT,
            i64::from(height),
        ))
        .then(SetProperty::new(picture, picture::DPI, dpi));
    for info in layers(arena, picture) {
        edit = live_moved(arena, info.id, edit, [0.0, 0.0], scale);
        // A raster layer's mask is remade over the layer's pixels, scaled
        // with them, so it sits where the layer does and has its size, as
        // painting a mask expects; any other layer's over the canvas.
        let (from, into, placed) = match raster(arena, info.id) {
            Some(tile) if tile.format() == PixelFormat::Rgba8 => {
                let placed = [
                    (info.style.offset[0] as f32 * scale[0]).round() as i64,
                    (info.style.offset[1] as f32 * scale[1]).round() as i64,
                ];
                (
                    (info.style.offset, [tile.width(), tile.height()]),
                    (
                        placed,
                        [
                            ((tile.width() as f32 * scale[0]).round() as u32).max(1),
                            ((tile.height() as f32 * scale[1]).round() as u32).max(1),
                        ],
                    ),
                    placed,
                )
            }
            _ => (([0, 0], [old_w, old_h]), ([0, 0], size), info.style.offset),
        };
        edit = mask_resized(arena, info.id, edit, into.0, placed, |mask, at| {
            let at = [at[0] - from.0[0], at[1] - from.0[1]];
            if deep {
                cover_resampled::<u16>(mask, at, from.1, into.1)
            } else {
                cover_resampled::<u8>(mask, at, from.1, into.1)
            }
        })?;
        let Some(raster) = raster(arena, info.id) else {
            continue;
        };
        if raster.bytes().is_none() || raster.format() != PixelFormat::Rgba8 {
            continue;
        }
        let to = [
            ((raster.width() as f32 * scale[0]).round() as u32).max(1),
            ((raster.height() as f32 * scale[1]).round() as u32).max(1),
        ];
        let tile = if deep {
            raster_resampled::<u16>(raster, to)
        } else {
            raster_resampled::<u8>(raster, to)
        }?;
        edit = edit.then(sue_core::txn::ReplaceComponent::new(
            info.id,
            tile,
            tr!("change-image-resolution"),
        ));
        if info.style.offset != [0, 0] {
            edit = edit
                .then(SetProperty::new(
                    info.id,
                    picture::X,
                    (info.style.offset[0] as f32 * scale[0]).round() as i64,
                ))
                .then(SetProperty::new(
                    info.id,
                    picture::Y,
                    (info.style.offset[1] as f32 * scale[1]).round() as i64,
                ));
        }
        edit = shapes_moved(arena, info.id, edit, [0.0, 0.0], scale);
    }
    Ok(follow(arena, picture, edit, &Map::scaled(scale), false))
}

/// The edit that turns `layer` into a raster layer in its place
/// (Rasterize): a vector, text, frame, 3D or paper layer, a folder, or a
/// raster layer with effects, its effects baked (see
/// [`super::rasterize_any`]). Returns the new layer.
///
/// # Errors
/// If `layer` is a plain raster layer already, a correction, or locked.
pub fn rasterize(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Result<(Edit, EntityId), String> {
    super::rasterize_any(arena, picture, layer)
}

/// The edit that turns `picture` a quarter turn (Rotate 90 Degrees Right
/// when `clockwise`, else Left): the canvas's sides swap, and every
/// layer's pixels, mask and vector lines turn with it.
///
/// # Errors
/// If the picture has no size or a layer will not turn.
pub fn rotate_canvas(arena: &Arena, picture: EntityId, clockwise: bool) -> Result<Edit, String> {
    let [width, height] = size_of(arena, picture)?;
    let label = &if clockwise {
        tr!("rotate-90-degrees-right")
    } else {
        tr!("rotate-90-degrees-left")
    };
    let mut edit = Edit::new(label)
        .then(SetProperty::new(picture, picture::WIDTH, i64::from(height)))
        .then(SetProperty::new(picture, picture::HEIGHT, i64::from(width)));
    // Turns `id`'s pixels (8-bit color, or a `Gray8` mask) sitting at
    // picture pixel `offset`, and answers where they sit after.
    let turn = |id: EntityId, offset: [i64; 2], edit: Edit| -> Result<(Edit, [i64; 2]), String> {
        let Some(raster) = raster(arena, id) else {
            return Ok((edit, offset));
        };
        if raster.bytes().is_none() {
            return Ok((edit, offset));
        }
        let (w, h) = (raster.width(), raster.height());
        let tile = turned(raster, clockwise)?;
        let [x, y] = offset;
        let moved = if clockwise {
            [i64::from(height) - (y + i64::from(h)), x]
        } else {
            [y, i64::from(width) - (x + i64::from(w))]
        };
        Ok((
            edit.then(sue_core::txn::ReplaceComponent::new(id, tile, label)),
            moved,
        ))
    };
    // Sets `id`'s place to `at` (left out while it is and stays 0, 0).
    let place = |id: EntityId, at: [i64; 2], edit: Edit| -> Edit {
        let stored = arena.get_by_id(id).is_ok_and(|entity| {
            entity.property(picture::X).is_some() || entity.property(picture::Y).is_some()
        });
        if at == [0, 0] && !stored {
            return edit;
        }
        edit.then(SetProperty::new(id, picture::X, at[0]))
            .then(SetProperty::new(id, picture::Y, at[1]))
    };
    for info in layers(arena, picture) {
        edit = live_turned(
            arena,
            info.id,
            edit,
            [width as f32, height as f32],
            clockwise,
        );
        let (turned, moved) = turn(info.id, info.style.offset, edit)?;
        edit = if moved == info.style.offset {
            turned
        } else {
            place(info.id, moved, turned)
        };
        if let (Some(mask), Some(at)) =
            (mask_of(arena, info.id), super::mask_offset(arena, info.id))
        {
            // Turned where it sits on the canvas; a linked mask's place
            // is then taken relative to its layer's new one.
            let (turned, mask_moved) = turn(mask, at, edit)?;
            let own = if super::mask_linked(arena, info.id) {
                [mask_moved[0] - moved[0], mask_moved[1] - moved[1]]
            } else {
                mask_moved
            };
            edit = place(mask, own, turned);
        }
        if crate::vector::is_vector(arena, info.id) {
            // Lines are kept in the layer's own pixels.
            let [lw, lh] = raster(arena, info.id)
                .map_or([width, height], |pixels| [pixels.width(), pixels.height()]);
            let mut lines = crate::vector::lines(&crate::vector::geometry(arena, info.id));
            for line in &mut lines {
                for sample in &mut line.samples {
                    let [x, y] = sample.at;
                    sample.at = if clockwise {
                        [lh as f32 - y, x]
                    } else {
                        [y, lw as f32 - x]
                    };
                }
            }
            edit = edit.then(sue_core::txn::SetExtension::set(
                info.id,
                crate::vector::to_geometry(&lines),
            ));
        }
    }
    let map = Map::turned([width, height], clockwise);
    edit = follow(arena, picture, edit, &map, false);
    let turned = Canvas::Turned { right: clockwise };
    Ok(follow_canvas(arena, picture, edit, turned))
}

/// The edit that mirrors `picture` across (`flip_h`), up and down
/// (`flip_v`), or both, which is a half turn: Edit, Rotate/Flip Canvas,
/// Flip Horizontal, Flip Vertical and Rotate 180 Degrees. Every layer's
/// pixels, its mask, its vector lines and a gradient's line or an image
/// material's place go with the picture, as [`rotate_canvas`] turns
/// them. An image material keeps its own picture unmirrored (it has no
/// mirror of its own); a half turn turns it.
///
/// # Errors
/// If `picture` is not a picture.
pub fn flip_canvas(
    arena: &Arena,
    picture: EntityId,
    flip_h: bool,
    flip_v: bool,
    label: &str,
) -> Result<Edit, String> {
    let [width, height] = size_of(arena, picture)?;
    let mut edit = Edit::new(label);
    if !flip_h && !flip_v {
        return Ok(edit);
    }
    // Mirrors `id`'s pixels (8-bit color, or a `Gray8` mask) sitting at
    // picture pixel `offset`, and answers where they sit after.
    let mirror = |id: EntityId, offset: [i64; 2], edit: Edit| -> Result<(Edit, [i64; 2]), String> {
        let Some(raster) = raster(arena, id) else {
            return Ok((edit, offset));
        };
        if raster.bytes().is_none() {
            return Ok((edit, offset));
        }
        let (w, h) = (raster.width(), raster.height());
        let tile = mirrored(raster, flip_h, flip_v)?;
        let [x, y] = offset;
        let moved = [
            if flip_h {
                i64::from(width) - x - i64::from(w)
            } else {
                x
            },
            if flip_v {
                i64::from(height) - y - i64::from(h)
            } else {
                y
            },
        ];
        Ok((
            edit.then(sue_core::txn::ReplaceComponent::new(id, tile, label)),
            moved,
        ))
    };
    // Sets `id`'s place to `at` (left out while it is and stays 0, 0).
    let place = |id: EntityId, at: [i64; 2], edit: Edit| -> Edit {
        let stored = arena.get_by_id(id).is_ok_and(|entity| {
            entity.property(picture::X).is_some() || entity.property(picture::Y).is_some()
        });
        if at == [0, 0] && !stored {
            return edit;
        }
        edit.then(SetProperty::new(id, picture::X, at[0]))
            .then(SetProperty::new(id, picture::Y, at[1]))
    };
    let point = |[x, y]: [f32; 2]| -> [f32; 2] {
        [
            if flip_h { width as f32 - x } else { x },
            if flip_v { height as f32 - y } else { y },
        ]
    };
    for info in layers(arena, picture) {
        edit = live_flipped(arena, info.id, edit, &point, flip_h && flip_v);
        let (mirrored, moved) = mirror(info.id, info.style.offset, edit)?;
        edit = if moved == info.style.offset {
            mirrored
        } else {
            place(info.id, moved, mirrored)
        };
        if let (Some(mask), Some(at)) =
            (mask_of(arena, info.id), super::mask_offset(arena, info.id))
        {
            // Mirrored where it sits on the canvas; a linked mask's place
            // is then taken relative to its layer's new one.
            let (mirrored, mask_moved) = mirror(mask, at, edit)?;
            let own = if super::mask_linked(arena, info.id) {
                [mask_moved[0] - moved[0], mask_moved[1] - moved[1]]
            } else {
                mask_moved
            };
            edit = place(mask, own, mirrored);
        }
        if crate::vector::is_vector(arena, info.id) {
            // Lines are kept in the layer's own pixels: mirrored within
            // the layer, whose place moved above.
            let [lw, lh] = raster(arena, info.id)
                .map_or([width, height], |pixels| [pixels.width(), pixels.height()]);
            let mut lines = crate::vector::lines(&crate::vector::geometry(arena, info.id));
            for line in &mut lines {
                for sample in &mut line.samples {
                    let [x, y] = sample.at;
                    sample.at = [
                        if flip_h { lw as f32 - x } else { x },
                        if flip_v { lh as f32 - y } else { y },
                    ];
                }
            }
            edit = edit.then(sue_core::txn::SetExtension::set(
                info.id,
                crate::vector::to_geometry(&lines),
            ));
        }
    }
    let map = Map::flipped([width, height], flip_h, flip_v);
    edit = follow(arena, picture, edit, &map, false);
    let flipped = Canvas::Flipped {
        across: flip_h,
        down: flip_v,
    };
    Ok(follow_canvas(arena, picture, edit, flipped))
}

/// `edit` followed by mirroring a gradient's line or an image material's
/// place through `point`; a half turn (`half`) also turns the material.
fn live_flipped(
    arena: &Arena,
    layer: EntityId,
    mut edit: Edit,
    point: &dyn Fn([f32; 2]) -> [f32; 2],
    half: bool,
) -> Edit {
    let Ok(entity) = arena.get_by_id(layer) else {
        return edit;
    };
    let pairs: &[(&str, &str)] = match entity.class() {
        super::GRADIENT_LAYER => &[
            (super::GRADIENT_FROM_X, super::GRADIENT_FROM_Y),
            (super::GRADIENT_TO_X, super::GRADIENT_TO_Y),
        ],
        super::MATERIAL_LAYER => &[(super::MATERIAL_X, super::MATERIAL_Y)],
        _ => return edit,
    };
    let number = |key: &str| entity.property(key).and_then(Value::as_f64).unwrap_or(0.0);
    for (x_key, y_key) in pairs {
        let [nx, ny] = point([number(x_key) as f32, number(y_key) as f32]);
        edit = edit
            .then(SetProperty::new(layer, *x_key, f64::from(nx)))
            .then(SetProperty::new(layer, *y_key, f64::from(ny)));
    }
    if half && entity.class() == super::MATERIAL_LAYER {
        edit = edit.then(SetProperty::new(
            layer,
            super::MATERIAL_ANGLE,
            number(super::MATERIAL_ANGLE) + 180.0,
        ));
    }
    edit
}

/// The edit that turns raster `layer` into a vector layer in its place
/// (Convert Layer): its pixels traced to center lines, its name,
/// properties and folder kept. Returns the new layer.
///
/// # Errors
/// If `layer` is not a raster layer with something on it.
pub fn vectorize(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Result<(Edit, EntityId), String> {
    if crate::vector::is_vector(arena, layer) {
        return Err(tr!("layer-vector-layer-already"));
    }
    super::picked::standalone_pixels(arena, layer)?;
    let entity = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    let source = raster(arena, layer).ok_or(tr!("only-raster-layers-convert-vector"))?;
    let bytes = source
        .bytes()
        .ok_or(tr!("only-rgba-layers-convert-vector"))?;
    let [ox, oy] = LayerStyle::of(entity).offset;
    let mut lines = crate::vector::trace(bytes, source.width(), source.height());
    if lines.is_empty() {
        return Err(tr!("there-nothing-layer-trace"));
    }
    for line in &mut lines {
        for sample in &mut line.samples {
            sample.at[0] += ox as f32;
            sample.at[1] += oy as f32;
        }
    }
    let [width, height] = size_of(arena, picture)?;
    let drawn =
        crate::vector::render(&lines, width, height).ok_or(tr!("the-lines-cannot-be-drawn"))?;
    let mut fresh = Entity::new(entity.name(), drawn)
        .with_class(crate::vector::CLASS)
        .with_ext(crate::vector::to_geometry(&lines));
    for (key, value) in entity.properties().iter() {
        if key != picture::X && key != picture::Y {
            fresh = fresh.with_property(key, value.clone());
        }
    }
    let id = fresh.id();
    let order = key_above(arena, picture, Some(layer));
    let mut edit = Edit::new(tr!("convert-layer")).then(
        SpawnEntity::new(fresh).with_relation(Relation::new(picture, CHILD, id).ordered(order)),
    );
    if let Some(folder) = folder_of(arena, layer) {
        edit = edit.then(Relate::new(Relation::new(folder, MEMBER, id)));
    }
    Ok((edit.then(delete(layer)), id))
}

/// The cover of `mask` (placed with its top left at picture pixel `at`)
/// over a picture of `size`, one sample a pixel: 0 where it does not
/// reach.
fn placed_cover<S: Depth>(mask: &RasterTile2D, at: [i64; 2], size: [u32; 2]) -> Vec<S> {
    let mut out = vec![S::ZERO; (size[0] * size[1]) as usize];
    for y in 0..size[1] {
        for x in 0..size[0] {
            let shown = super::cover(mask, i64::from(x) - at[0], i64::from(y) - at[1]);
            out[(y * size[0] + x) as usize] = S::round(shown * 255.0);
        }
    }
    out
}

/// White whose alpha is the `Gray8` raster `cover`.
fn white_with<S: Depth>(cover: &RasterTile2D) -> Result<RasterTile2D, String> {
    let pixels = S::read(cover)
        .unwrap_or_default()
        .iter()
        .flat_map(|value| [S::FULL, S::FULL, S::FULL, *value])
        .collect();
    S::raster(cover.width(), cover.height(), PixelFormat::Rgba8, pixels)
        .map_err(|error| error.to_string())
}

/// [`placed_cover`] as a `Gray8` raster, which keeps 16-bit samples when
/// it is to be `deep`.
pub(super) fn covered(
    deep: bool,
    mask: &RasterTile2D,
    at: [i64; 2],
    size: [u32; 2],
) -> Option<RasterTile2D> {
    let gray = PixelFormat::Gray8;
    if deep {
        u16::raster(size[0], size[1], gray, placed_cover(mask, at, size)).ok()
    } else {
        u8::raster(size[0], size[1], gray, placed_cover(mask, at, size)).ok()
    }
}

/// `edit` followed by giving `layer`'s mask, if it has one, the cover
/// `remake` makes of it (a `Gray8` raster, from its own and where it
/// sits), its top left at picture pixel `corner`, in the mask's own
/// format. `placed` is where the layer sits once the edit is done: a
/// linked mask's place is relative to it.
pub(super) fn mask_resized(
    arena: &Arena,
    layer: EntityId,
    mut edit: Edit,
    corner: [i64; 2],
    placed: [i64; 2],
    remake: impl Fn(&RasterTile2D, [i64; 2]) -> Option<RasterTile2D>,
) -> Result<Edit, String> {
    let (Some(mask), Some(at)) = (mask_of(arena, layer), super::mask_offset(arena, layer)) else {
        return Ok(edit);
    };
    let Some(tile) = raster(arena, mask) else {
        return Ok(edit);
    };
    let Some(cover) = remake(tile, at) else {
        return Ok(edit);
    };
    let fresh = if tile.format() == PixelFormat::Gray8 {
        cover
    } else if cover.is_deep() {
        white_with::<u16>(&cover)?
    } else {
        white_with::<u8>(&cover)?
    };
    edit = edit.then(sue_core::txn::ReplaceComponent::new(
        mask,
        fresh,
        tr!("change-canvas-size"),
    ));
    // At `corner`: a linked mask's place is relative to its layer's.
    let own = if super::mask_linked(arena, layer) {
        [corner[0] - placed[0], corner[1] - placed[1]]
    } else {
        corner
    };
    for (key, value) in [(picture::X, own[0]), (picture::Y, own[1])] {
        if value != 0
            || arena
                .get_by_id(mask)
                .is_ok_and(|entity| entity.property(key).is_some())
        {
            edit = edit.then(SetProperty::new(mask, key, value));
        }
    }
    Ok(edit)
}

/// `edit` followed by moving a gradient's line or an image material's
/// place by `shift`, then scaling them by `scale`.
fn live_moved(
    arena: &Arena,
    layer: EntityId,
    mut edit: Edit,
    shift: [f32; 2],
    scale: [f32; 2],
) -> Edit {
    let Ok(entity) = arena.get_by_id(layer) else {
        return edit;
    };
    let points: &[(&str, usize)] = match entity.class() {
        super::GRADIENT_LAYER => &[
            (super::GRADIENT_FROM_X, 0),
            (super::GRADIENT_FROM_Y, 1),
            (super::GRADIENT_TO_X, 0),
            (super::GRADIENT_TO_Y, 1),
        ],
        super::MATERIAL_LAYER => &[(super::MATERIAL_X, 0), (super::MATERIAL_Y, 1)],
        _ => return edit,
    };
    for (key, axis) in points {
        let value = entity.property(key).and_then(Value::as_f64).unwrap_or(0.0) as f32;
        edit = edit.then(SetProperty::new(
            layer,
            *key,
            f64::from((value + shift[*axis]) * scale[*axis]),
        ));
    }
    if entity.class() == super::MATERIAL_LAYER && scale != [1.0, 1.0] {
        let size = super::Placement::of(entity).scale * (scale[0] + scale[1]) / 2.0;
        edit = edit.then(SetProperty::new(
            layer,
            super::MATERIAL_SCALE,
            f64::from(size),
        ));
    }
    edit
}

/// `edit` followed by turning a gradient's line or an image material's
/// place a quarter turn with a canvas of `size` (before the turn).
fn live_turned(
    arena: &Arena,
    layer: EntityId,
    mut edit: Edit,
    size: [f32; 2],
    clockwise: bool,
) -> Edit {
    let Ok(entity) = arena.get_by_id(layer) else {
        return edit;
    };
    let pairs: &[(&str, &str)] = match entity.class() {
        super::GRADIENT_LAYER => &[
            (super::GRADIENT_FROM_X, super::GRADIENT_FROM_Y),
            (super::GRADIENT_TO_X, super::GRADIENT_TO_Y),
        ],
        super::MATERIAL_LAYER => &[(super::MATERIAL_X, super::MATERIAL_Y)],
        _ => return edit,
    };
    let number = |key: &str| entity.property(key).and_then(Value::as_f64).unwrap_or(0.0);
    for (x_key, y_key) in pairs {
        let (x, y) = (number(x_key), number(y_key));
        let (nx, ny) = if clockwise {
            (f64::from(size[1]) - y, x)
        } else {
            (y, f64::from(size[0]) - x)
        };
        edit = edit
            .then(SetProperty::new(layer, *x_key, nx))
            .then(SetProperty::new(layer, *y_key, ny));
    }
    if entity.class() == super::MATERIAL_LAYER {
        let turn = if clockwise { 90.0 } else { -90.0 };
        edit = edit.then(SetProperty::new(
            layer,
            super::MATERIAL_ANGLE,
            number(super::MATERIAL_ANGLE) + turn,
        ));
    }
    edit
}
