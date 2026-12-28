//! Auto Paint Frames in context. Use the regular exposed stack and
//! borrow its pictures. Only the pending masks and the output are new.

use std::collections::HashMap;

use sue_core::{Arena, ColorSpace, EntityId, PixelFormat, RasterTile2D};
use sue_model::picture::{self, LayerStyle};

use super::super::gather::passed_through;
use super::{FrameView, Layer, RenderOptions, Source, gather_view, sample_layers};
use crate::anim::{
    self,
    color_pins::{self, Drawing, Pins},
};
use crate::doc;

#[cfg(test)]
mod tests;

// A second, interactive budget for one drawing. The review already
// holds the scanlines for the whole selection.
const MASK_BYTES: usize = 32 << 20;
const MAX_SPANS: usize = 1 << 20;

/// Preview the resolved pins on the drawing's exposure, with the camera
/// and onion skins off. Returns opaque RGBA8 over white as in
/// [`super::preview_frame`], at most 1024 pixels on either side.
/// The caller should discard a stale review before requesting a preview.
/// An ambiguous replacement or unsupported frame returns `None`.
#[must_use]
pub fn preview_auto_paint(
    arena: &Arena,
    picture: EntityId,
    drawing: &Drawing,
    pins: &Pins,
    max: [u32; 2],
) -> Option<(Vec<u8>, [u32; 2])> {
    preview_auto_paint_at(arena, picture, drawing, pins, drawing.frame, max)
}

/// Preview this drawing where it is held or reused. Other layers can be
/// different there, even while the current ink and proposed paint hold.
#[must_use]
pub fn preview_auto_paint_at(
    arena: &Arena,
    picture: EntityId,
    drawing: &Drawing,
    pins: &Pins,
    frame: u32,
    max: [u32; 2],
) -> Option<(Vec<u8>, [u32; 2])> {
    if max.contains(&0)
        || frame >= anim::length(arena, picture)
        || pins.pins.len() > color_pins::MAX_PINS
        || drawing.hits.len() > color_pins::MAX_PINS
    {
        return None;
    }
    let canvas = picture::size(arena.get_by_id(picture).ok()?)?;
    let ink = drawing.ink;
    let parent = doc::folder_of(arena, ink)?;
    let sequence = anim::timeline(arena, picture)?;
    let track = &sequence.tracks[anim::track_for_layer(arena, sequence, ink)?];
    let cel = anim::cel_at(track, sequence.rate, frame)?;
    if picture::picture_of(arena, ink) != Some(picture)
        || anim::cel_folder(arena, cel) != anim::track_folder(track)
        || color_pins::ink_for_cel(arena, cel) != Some(ink)
        || !anim::motion::key_times(arena, ink).is_empty()
    {
        return None;
    }
    let view = anim::frame_view(arena, picture, frame, None, Some(false))?;
    if view.hidden.contains(&ink) {
        return None;
    }
    let time = sue_core::Time::from_frames(i64::from(frame), sequence.rate);
    let flats = masks(arena, drawing, pins, time)?;
    check_stack(arena, picture, &view, parent, ink, &flats)?;
    let options = RenderOptions {
        paper: true,
        drafts: false,
    };
    let mut layers = gather_view(arena, picture, options, Some(&view));
    let (stack, at) = ink_stack(&mut layers, ink)?;
    let mut additions = Vec::new();
    for flat in &flats {
        let source = Source::Solid(flat.rgba);
        let layer = if let Some(id) = flat.replaces {
            // Apply refreshes in place. Preserve the artist's stacking,
            // opacity, blending and any animation on this particular fill.
            let layer = stack.iter_mut().find(|layer| layer.id == Some(id))?;
            layer.source = source;
            layer
        } else {
            // A bare raster cel gains a neutral Through folder on Apply.
            // A new fill is a sibling, so the ink's own mask and opacity
            // stay on the lines. Inherit only their common ancestors.
            let mut layer = Layer::new(source, LayerStyle::default());
            passed_through(arena, ink, Some(&view), &mut layer.style, &mut layer.outer);
            layer.warp = view.warp(arena, parent);
            additions.push(layer);
            additions.last_mut()?
        };
        layer.mask = Some(&flat.tile);
        layer.mask_offset = flat.at;
    }
    stack.splice(at..at, additions);
    sample_layers(canvas, max.map(|n| n.min(1024)), &layers, None, true)
}

// Only descend into isolated groups. Through folders have already passed
// their style and masks to the members of the enclosing stack.
fn ink_stack<'s, 'a>(
    layers: &'s mut Vec<Layer<'a>>,
    ink: EntityId,
) -> Option<(&'s mut Vec<Layer<'a>>, usize)> {
    if let Some(index) = layers.iter().position(|layer| layer.id == Some(ink)) {
        return Some((layers, index));
    }
    for layer in layers {
        if let Source::Group(members) = &mut layer.source
            && let Some(found) = ink_stack(members, ink)
        {
            return Some(found);
        }
    }
    None
}

struct Flat {
    pin: u32,
    replaces: Option<EntityId>,
    tile: RasterTile2D,
    at: [i64; 2],
    rgba: [f32; 4],
}

fn check_stack(
    arena: &Arena,
    picture: EntityId,
    view: &FrameView,
    parent: EntityId,
    ink: EntityId,
    flats: &[Flat],
) -> Option<()> {
    // Sample positions and raster dimensions use a u32 grid. Keep room
    // for adding a linked mask offset and subtracting it from the sample.
    let on_grid = |entity: &sue_core::Entity| {
        LayerStyle::of(entity)
            .offset
            .into_iter()
            .all(|n| n.unsigned_abs() <= u64::from(u32::MAX))
    };
    for id in picture::layers(arena, picture) {
        let entity = arena.get_by_id(id).ok()?;
        if !on_grid(entity)
            || doc::mask_of(arena, id).is_some_and(|mask| !arena.get_by_id(mask).is_ok_and(on_grid))
        {
            return None;
        }
        // A live 3D camera would allocate a full-size scene raster while
        // gathering. Static, already rendered backgrounds cost no copy.
        if entity.class() == crate::three::CLASS
            && !view.hidden.contains(&id)
            && (crate::three::world::is_camera(entity)
                || view.figure(id).is_some()
                || view.view_3d(id).is_some())
        {
            return None;
        }
        // result_for searches beside the ink. Check the rest of the
        // picture too, as Apply does, for moved or duplicate tags.
        if let Some((owner, pin)) = color_pins::owner(entity)
            && owner == ink
            && let Some(flat) = flats.iter().find(|flat| flat.pin == pin)
            && (flat.replaces != Some(id)
                || !color_pins::original_result(arena, parent, id, ink, pin))
        {
            return None;
        }
    }
    Some(())
}

fn masks(arena: &Arena, drawing: &Drawing, pins: &Pins, time: sue_core::Time) -> Option<Vec<Flat>> {
    let ink = drawing.ink;
    let source = doc::raster(arena, ink)?;
    let offset = LayerStyle::of(arena.get_by_id(ink).ok()?).offset;
    let mut bytes = MASK_BYTES;
    let mut spans = MAX_SPANS;
    let mut available = HashMap::new();
    for pin in &pins.pins {
        if pin.id == 0 || available.insert(pin.id, pin).is_some() {
            return None;
        }
    }
    let mut flats = Vec::new();
    for hit in &drawing.hits {
        if hit.problem.is_some() || hit.spans.is_empty() {
            continue;
        }
        let pin = available.remove(&hit.id)?;
        if pin.exclude {
            continue;
        }
        spans = spans.checked_sub(hit.spans.len())?;
        let (tile, at) = crop(&hit.spans, source, offset, &mut bytes)?;
        // Do not round a project color to bytes before blending.
        let rgba = if let Some(color) = pin
            .swatch
            .and_then(|id| doc::swatches::animation::sample(arena, id, time))
        {
            let color = color.to_space(ColorSpace::Srgb);
            let [r, g, b] = color.rgb;
            [r, g, b, color.alpha]
        } else {
            pin.color.map(|v| f32::from(v) / 255.0)
        };
        flats.push(Flat {
            pin: hit.id,
            replaces: color_pins::result_for(arena, ink, hit.id),
            tile,
            at,
            rgba,
        });
    }
    Some(flats)
}

// Keep each pin separate even when runs of different colors overlap.
// The same cropped Gray8 masks as Apply use native mask sampling under
// folder motion, including at fractional positions.
fn crop(
    spans: &[[u32; 3]],
    source: &RasterTile2D,
    offset: [i64; 2],
    remaining: &mut usize,
) -> Option<(RasterTile2D, [i64; 2])> {
    let [mut top, mut left, mut right] = *spans.first()?;
    let mut bottom = top;
    for &[y, x0, x1] in spans {
        if x0 >= x1 || x1 > source.width() || y >= source.height() {
            return None;
        }
        top = top.min(y);
        bottom = bottom.max(y);
        left = left.min(x0);
        right = right.max(x1);
    }
    let (w, h) = (right - left, bottom - top + 1);
    *remaining = remaining.checked_sub((w as usize).checked_mul(h as usize)?)?;
    let at = [
        offset[0].checked_add(i64::from(left))?,
        offset[1].checked_add(i64::from(top))?,
    ];
    let mut tile = RasterTile2D::new(w, h, PixelFormat::Gray8).ok()?;
    let pixels = tile.bytes_mut()?;
    for &[y, x0, x1] in spans {
        let start = (y - top) as usize * w as usize + (x0 - left) as usize;
        let run = pixels.get_mut(start..start + (x1 - x0) as usize)?;
        if run.contains(&255) {
            return None;
        }
        run.fill(255);
    }
    Some((tile, at))
}
