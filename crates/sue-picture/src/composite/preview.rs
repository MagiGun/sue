//! Small pictures: the whole picture, or one layer, over the
//! checkerboard, and the signature that says when they are out of date.

use sue_core::{Arena, ComponentKind, EntityId};
use sue_model::picture::{self, LayerKind, LayerStyle};

use super::gather::{Layer, Source, gather, gather_view};
use super::rows::{checker, pixel, rows};
use super::{FrameView, RenderOptions};

mod reduce;
mod underlay;
pub use reduce::reduced_view;
pub use underlay::{preview_auto_paint, preview_auto_paint_at};

/// The picture's and its layers' revisions, in stacking order: when this
/// changes, the picture looks different.
#[must_use]
pub fn signature(arena: &Arena, picture: EntityId) -> Vec<(EntityId, u64)> {
    with_sources(arena, picture, |_, _| {})
}

pub(super) fn source_revision(arena: &Arena, id: EntityId) -> u64 {
    let Ok(entity) = arena.get_by_id(id) else {
        return u64::MAX;
    };
    if entity.class() == crate::doc::swatches::SWATCH
        && let Some(sue_core::Value::Color(color)) = entity.property(crate::doc::swatches::COLOR)
    {
        return crate::doc::swatches::color_stamp(*color);
    }
    entity.revision()
}

pub(super) fn with_sources(
    arena: &Arena,
    picture: EntityId,
    mut track: impl FnMut(EntityId, u64),
) -> Vec<(EntityId, u64)> {
    let revision = |id| {
        arena
            .get_by_id(id)
            .map_or(u64::MAX, sue_core::Entity::revision)
    };
    let mut seen = vec![(picture, revision(picture))];
    for id in picture::layers(arena, picture) {
        let entity = arena.get_by_id(id).ok();
        seen.push((id, entity.map_or(u64::MAX, sue_core::Entity::revision)));
        // A move can change only the membership relation. Include each
        // edge once, including folders around a camera or a projected
        // drawing. A shared folder applies its mask after projection.
        if let Some(folder) = crate::doc::folder_of(arena, id) {
            seen.push((folder, revision(folder)));
        }
        if let Some(world) = crate::three::world::owner(arena, id) {
            // Relating a drawing changes the stack even without pixel edits.
            seen.push((world, revision(world)));
            if let Some(link) = crate::three::world::parent_stamp(arena, id) {
                seen.push(link);
            }
            super::scene::sources(arena, id, |source, rev| {
                track(source, rev);
                seen.push((source, rev));
            });
        }
        // A mask's edits change how its layer looks.
        if let Some(mask) = crate::doc::mask_of(arena, id) {
            seen.push((mask, revision(mask)));
        }
        // A material may sample another picture's pixels. The resolved
        // id changes when the source disappears or comes back on undo.
        if let Some(layer) = entity.filter(|entity| entity.class() == crate::doc::MATERIAL_LAYER) {
            if let Some(from) = layer
                .property(crate::doc::linked::SOURCE)
                .and_then(sue_core::Value::as_entity)
            {
                track(from, source_revision(arena, from));
            }
            if let Some(image) = crate::doc::linked::image_id(arena, id) {
                seen.push((image, revision(image)));
            }
        } else if let Some(swatch) = entity.and_then(crate::doc::swatches::link) {
            let stamp = source_revision(arena, swatch);
            track(swatch, stamp);
            seen.push((swatch, stamp));
        }
    }
    seen
}

/// The whole picture at most `max` pixels a side (sampled, not filtered),
/// over the checkerboard: opaque RGBA8 pixels and their size.
#[must_use]
pub fn preview(arena: &Arena, picture: EntityId, max: [u32; 2]) -> Option<(Vec<u8>, [u32; 2])> {
    frame_sample(arena, picture, max, None, None)
}

/// A complete animation frame, sampled directly at preview size. The
/// optional output frame uses canvas coordinates and may extend past the
/// drawing. Transparency is shown on white as on a printed contact sheet.
/// Each side of the preview is limited to 4096 pixels.
#[must_use]
pub fn preview_frame(
    arena: &Arena,
    picture: EntityId,
    max: [u32; 2],
    view: &FrameView,
    output: Option<[i64; 4]>,
) -> Option<(Vec<u8>, [u32; 2])> {
    if max.contains(&0) {
        return None;
    }
    frame_sample(arena, picture, max.map(|n| n.min(4096)), Some(view), output)
}

fn frame_sample(
    arena: &Arena,
    picture: EntityId,
    max: [u32; 2],
    view: Option<&FrameView>,
    output: Option<[i64; 4]>,
) -> Option<(Vec<u8>, [u32; 2])> {
    let canvas = picture::size(arena.get_by_id(picture).ok()?)?;
    let options = RenderOptions {
        paper: true,
        drafts: view.is_none(),
    };
    let layers = match view {
        Some(view) => gather_view(arena, picture, options, Some(view)),
        None => gather(arena, picture, options),
    };
    sample_layers(canvas, max, &layers, output, view.is_some())
}

fn sample_layers(
    canvas: [u32; 2],
    max: [u32; 2],
    layers: &[Layer<'_>],
    output: Option<[i64; 4]>,
    white: bool,
) -> Option<(Vec<u8>, [u32; 2])> {
    let [left, top, width, height] =
        output.unwrap_or([0, 0, i64::from(canvas[0]), i64::from(canvas[1])]);
    let size = [u32::try_from(width).ok()?, u32::try_from(height).ok()?];
    if size.contains(&0) {
        return None;
    }
    let scale = (max[0] as f32 / size[0] as f32)
        .min(max[1] as f32 / size[1] as f32)
        .min(1.0);
    let out = [
        ((size[0] as f32 * scale).round() as u32).max(1),
        ((size[1] as f32 * scale).round() as u32).max(1),
    ];
    let mut pixels = vec![0_u8; out[0] as usize * out[1] as usize * 4];
    rows(
        &mut pixels,
        out[0] as usize * 4,
        0,
        (out[0] * out[1]) as usize,
        |ty, row| {
            for (tx, slot) in (0..out[0]).zip(row.as_chunks_mut::<4>().0) {
                let x = (((tx as f32 + 0.5) / scale) as u32).min(size[0] - 1);
                let y = (((ty as f32 + 0.5) / scale) as u32).min(size[1] - 1);
                let x = left.saturating_add(i64::from(x));
                let y = top.saturating_add(i64::from(y));
                if x < 0 || y < 0 || x >= i64::from(canvas[0]) || y >= i64::from(canvas[1]) {
                    *slot = [255; 4];
                    continue;
                }
                let color = pixel(layers, x as u32, y as u32);
                let under = if white { 1.0 } else { checker(tx, ty) };
                for (channel, value) in slot.iter_mut().zip(color) {
                    let shown = value * color[3] + under * (1.0 - color[3]);
                    *channel = (shown.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
                slot[3] = 255;
            }
        },
    );
    Some((pixels, out))
}

/// Sample the composite into a small straight RGBA8 image. Like the
/// navigator preview this avoids full-page effect buffers, but keeps
/// alpha and honors the caller's paper and draft settings. Use a single
/// background worker and allow cancellation between rows.
pub fn sampled(
    arena: &Arena,
    picture: EntityId,
    side: u32,
    options: RenderOptions,
    cancelled: impl Fn() -> bool,
) -> Option<sue_core::RasterTile2D> {
    sampled_view(arena, picture, side, options, None, cancelled)
}

/// The same straight RGBA sample at a particular animation time. Camera
/// and cel visibility match the full-size output for this view.
pub fn sampled_view(
    arena: &Arena,
    picture: EntityId,
    side: u32,
    options: RenderOptions,
    view: Option<&FrameView>,
    cancelled: impl Fn() -> bool,
) -> Option<sue_core::RasterTile2D> {
    let [w, h] = picture::size(arena.get_by_id(picture).ok()?)?;
    if cancelled() || side == 0 {
        return None;
    }
    let scale = (f64::from(side) / f64::from(w.max(h))).min(1.0);
    let scaled = |n| ((f64::from(n) * scale).round() as u32).max(1);
    let [width, height] = [scaled(w), scaled(h)];
    if crate::endless::is_endless(arena, picture) {
        let size = [width, height];
        return crate::endless::view::whole(arena, picture, size, options.paper, &|_| false);
    }
    let layers = gather_view(arena, picture, options, view);
    let mut tile = sue_core::RasterTile2D::new(width, height, sue_core::PixelFormat::Rgba8).ok()?;
    let rows = tile.bytes_mut()?.chunks_exact_mut(width as usize * 4);
    let source = |i: usize, size: u32, out: u32| {
        (((i as f64 + 0.5) * f64::from(size) / f64::from(out)) as u32).min(size - 1)
    };
    for (ty, row) in rows.enumerate() {
        if cancelled() {
            return None;
        }
        let y = source(ty, h, height);
        for (tx, slot) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *slot = pixel(&layers, source(tx, w, width), y).map(super::rows::to_byte);
        }
    }
    Some(tile)
}

/// A small preview of one layer, `max` pixels at most a side, over the
/// checkerboard: RGBA8 pixels and their size.
#[must_use]
pub fn thumbnail(arena: &Arena, layer: EntityId, max: [u32; 2]) -> Option<(Vec<u8>, [u32; 2])> {
    let entity = arena.get_by_id(layer).ok()?;
    let picture_size = picture::picture_of(arena, layer)
        .and_then(|picture| arena.get_by_id(picture).ok())
        .and_then(picture::size);
    let (source, size) = match LayerKind::of(entity) {
        LayerKind::Raster => {
            let raster = entity.component(ComponentKind::RasterTile2D)?.as_raster()?;
            let size = picture_size.unwrap_or([raster.width(), raster.height()]);
            (
                Source::Raster {
                    raster: std::borrow::Cow::Borrowed(raster),
                    offset: LayerStyle::of(entity).offset,
                },
                size,
            )
        }
        LayerKind::Paper => (
            Source::Paper(
                picture::paper_color(entity)
                    .to_space(sue_core::ColorSpace::Srgb)
                    .rgb,
            ),
            picture_size.unwrap_or([4, 3]),
        ),
        LayerKind::Other if entity.class() == crate::doc::FILL_LAYER => {
            (super::gather::fill(arena, entity), picture_size?)
        }
        LayerKind::Other if entity.class() == crate::doc::MATERIAL_LAYER => {
            (super::gather::material(arena, entity)?, picture_size?)
        }
        LayerKind::Other => return None,
    };
    let layer = Layer::new(source, LayerStyle::default());
    let scale = (max[0] as f32 / size[0].max(1) as f32).min(max[1] as f32 / size[1].max(1) as f32);
    let out = [
        ((size[0] as f32 * scale).round() as u32).max(1),
        ((size[1] as f32 * scale).round() as u32).max(1),
    ];
    let mut pixels = Vec::with_capacity(out[0] as usize * out[1] as usize * 4);
    for ty in 0..out[1] {
        for tx in 0..out[0] {
            let x = ((tx as f32 + 0.5) / scale) as u32;
            let y = ((ty as f32 + 0.5) / scale) as u32;
            let color = layer.sample(x.min(size[0] - 1), y.min(size[1] - 1));
            pixels.extend(over_checks(tx, ty, color));
        }
    }
    Some((pixels, out))
}

/// `color` over the checkerboard of see-through pixels of a thumbnail, at
/// `x`, `y`.
pub(crate) fn over_checks(x: u32, y: u32, [r, g, b, alpha]: [f32; 4]) -> [u8; 4] {
    let under = if ((x / 4) + (y / 4)).is_multiple_of(2) {
        1.0
    } else {
        0.8
    };
    let shown = |value: f32| {
        let shown = value * alpha + under * (1.0 - alpha);
        (shown.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [shown(r), shown(g), shown(b), 255]
}

/// Samples a full-width slice of a picture over the checkerboard at
/// `out` pixels. A reader can scroll a very tall page without first
/// compositing the entire canvas, and omit drafts as exports do.
#[must_use]
pub fn preview_rows(
    arena: &Arena,
    picture: EntityId,
    source: std::ops::Range<u32>,
    out: [u32; 2],
    options: RenderOptions,
) -> Option<Vec<u8>> {
    let [width, height] = picture::size(arena.get_by_id(picture).ok()?)?;
    if width == 0 || out.contains(&0) || source.is_empty() || source.end > height {
        return None;
    }
    let count = (out[0] as usize).checked_mul(out[1] as usize)?;
    let len = count.checked_mul(4)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    pixels.resize(len, 0);
    let layers = gather(arena, picture, options);
    let sample = |i: u32, extent: u32, side: u32| {
        (((f64::from(i) + 0.5) * f64::from(extent) / f64::from(side)) as u32).min(extent - 1)
    };
    rows(&mut pixels, out[0] as usize * 4, 0, count, |ty, row| {
        let y = source.start + sample(ty, source.end - source.start, out[1]);
        for (tx, slot) in (0..out[0]).zip(row.as_chunks_mut::<4>().0) {
            let x = sample(tx, width, out[0]);
            let color = pixel(&layers, x, y);
            let under = checker(tx, ty);
            for (channel, value) in slot.iter_mut().zip(color) {
                let shown = value * color[3] + under * (1.0 - color[3]);
                *channel = (shown.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            slot[3] = 255;
        }
    });
    Some(pixels)
}
