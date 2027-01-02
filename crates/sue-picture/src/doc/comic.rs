//! The layers of a comic page that are drawn from shapes: frame borders
//! with the masks of their folders, and balloons. An edit of the shapes
//! draws again only the tiles that come to look different, so that what it
//! costs follows what changes and not the size of the page.

use std::collections::HashMap;

use sue_core::txn::{ReplaceComponent, SetProperty};
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D, Value};
use sue_model::picture::{self, LayerKind};

use super::rewrite::{change_tiles, with_tiles};
use super::{Edit, folder_of, layers, mask_of, raster, size_of};
use crate::at_depth;
use crate::composite::each_index;
use crate::depth::{Pixels, Region, is_deep};
use crate::manga::draw::{Balloons, Cover, Drawing, Frames};
use crate::manga::style::{self, Style};
use crate::manga::{self, BalloonStyle, Panel, Shape};
use crate::transform::blocks;

/// The color of `picture`'s paper, white when it has none.
#[must_use]
pub fn paper(arena: &Arena, picture: EntityId) -> [u8; 3] {
    layers(arena, picture)
        .into_iter()
        .find(|info| info.kind == LayerKind::Paper)
        .and_then(|info| arena.get_by_id(info.id).ok())
        .map_or([255; 3], |paper| {
            crate::color::bytes(picture::paper_color(paper).rgb)
        })
}

// ----- Drawing -------------------------------------------------------------------

/// Puts the pixels `rect` of `drawing` into `pixels`, which are those.
fn put(drawing: &impl Drawing, pixels: Pixels<'_>, rect: [u32; 4]) {
    fn fill<S: Region>(drawing: &impl Drawing, pixels: &mut [S], rect: [u32; 4]) {
        match drawing.even::<S>(rect) {
            Some(one) => {
                for pixel in pixels.chunks_exact_mut(one.len()) {
                    pixel.copy_from_slice(&one);
                }
            }
            None => pixels.copy_from_slice(&drawing.each(rect)),
        }
    }
    at_depth!(pixels, pixels => fill(drawing, pixels, rect));
}

/// `drawing` as a layer of its own on a page of `size`.
pub(super) fn drawn(
    drawing: &impl Drawing,
    size @ [width, height]: [u32; 2],
    format: PixelFormat,
    deep: bool,
) -> Result<RasterTile2D, String> {
    let mut clear =
        RasterTile2D::blank(width, height, format).map_err(|error| error.to_string())?;
    clear.set_deep(deep);
    let some =
        |tile: &[u32; 4]| (drawing.even::<u8>(*tile)).is_none_or(|one| one.iter().any(|v| *v > 0));
    let tiles: Vec<_> = blocks([0, 0, width, height], size).filter(some).collect();
    let made = with_tiles(&clear, &tiles, |pixels, rect| put(drawing, pixels, rect));
    Ok(made.unwrap_or(clear))
}

/// Whether the pixels `rect` of `raster` are all `one` already.
fn is_even<S: Region>(raster: &RasterTile2D, rect: [u32; 4], one: &[S]) -> bool {
    if one.iter().all(|value| *value == S::ZERO) && raster.is_blank_over(rect) {
        return true;
    }
    (rect[1]..rect[3]).all(|y| {
        S::read_in(raster, [rect[0], y, rect[2], y + 1])
            .is_some_and(|row| row.chunks_exact(one.len()).all(|pixel| pixel == one))
    })
}

/// The edit that makes the pixels of `target`, now `source`, show
/// `drawing`. `None` when they do already.
fn redrawn(
    source: &RasterTile2D,
    target: EntityId,
    label: &str,
    drawing: &impl Drawing,
) -> Option<Edit> {
    let size = [source.width(), source.height()];
    let all: Vec<_> = blocks([0, 0, size[0], size[1]], size).collect();
    let same = each_index(all.len(), |index| {
        let tile = all[index];
        if source.is_deep() {
            (drawing.even::<u16>(tile)).is_some_and(|one| is_even(source, tile, &one))
        } else {
            (drawing.even::<u8>(tile)).is_some_and(|one| is_even(source, tile, &one))
        }
    });
    let tiles = (all.into_iter().zip(same))
        .filter_map(|(tile, same)| (!same).then_some(tile))
        .collect();
    change_tiles(source, target, label, tiles, |pixels, rect| {
        put(drawing, pixels, rect);
    })
}

/// [`redrawn`] for a layer of a page of `size`: pixels of another size
/// are drawn anew as a whole.
fn shown(
    arena: &Arena,
    source: EntityId,
    target: EntityId,
    label: &str,
    drawing: &impl Drawing,
    size: [u32; 2],
    format: PixelFormat,
) -> Result<Option<Edit>, String> {
    match raster(arena, source) {
        Some(raster) if [raster.width(), raster.height()] == size && raster.format() == format => {
            Ok(redrawn(raster, target, label, drawing))
        }
        _ => {
            let made = drawn(drawing, size, format, is_deep(arena, source))?;
            Ok(Some(
                Edit::new(label).then(ReplaceComponent::new(target, made, label)),
            ))
        }
    }
}

// ----- Frame borders -------------------------------------------------------------

/// The panels of frame border layer `layer`.
#[must_use]
pub fn panels(arena: &Arena, layer: EntityId) -> Option<Vec<Panel>> {
    let entity = arena.get_by_id(layer).ok()?;
    let text = entity.property(manga::PANELS).and_then(Value::as_str)?;
    Some(manga::decode_panels(text))
}

/// The mask that shows the panels of frame border layer `layer`, when it
/// is in a frame folder ([`manga::FRAME_FOLDER`]).
pub(super) fn cover_of(arena: &Arena, layer: EntityId) -> Option<EntityId> {
    folder_of(arena, layer)
        .filter(|folder| manga::is_frame_folder(arena, *folder))
        .and_then(|folder| mask_of(arena, folder))
}

/// The pixels of a new frame border layer of `picture` with its panels and
/// the line round them, the paper's color outside of them.
///
/// # Errors
/// If `picture` has no size.
pub fn frame_raster(
    arena: &Arena,
    picture: EntityId,
    panels: &[Panel],
    line: Style,
) -> Result<RasterTile2D, String> {
    let size = size_of(arena, picture)?;
    let frames = Frames {
        panels,
        styles: &vec![line; panels.len()],
        paper: Some(paper(arena, picture)),
    };
    let deep = is_deep(arena, picture);
    drawn(&frames, size, PixelFormat::Rgba8, deep)
}

/// The pixels of the line of a new frame folder of `picture`, and of the
/// mask that hides what lies outside `panels`.
///
/// # Errors
/// If `picture` has no size.
pub fn frame_folder_rasters(
    arena: &Arena,
    picture: EntityId,
    panels: &[Panel],
    line: Style,
) -> Result<[RasterTile2D; 2], String> {
    let size = size_of(arena, picture)?;
    let frames = Frames {
        panels,
        styles: &vec![line; panels.len()],
        paper: None,
    };
    let deep = is_deep(arena, picture);
    Ok([
        drawn(&frames, size, PixelFormat::Rgba8, deep)?,
        drawn(&Cover(frames), size, PixelFormat::Gray8, deep)?,
    ])
}

/// The edit that gives frame border layer `layer` these panels, each with
/// its line, and the mask of its frame folder their shape. With `copy`,
/// the ids of a line layer and a mask [`copy_frame_folder`] makes of it
/// earlier in the same step, the edit is of those.
///
/// # Errors
/// If `layer` is no frame border layer of a picture, or a line is missing.
pub fn set_frames(
    arena: &Arena,
    layer: EntityId,
    panels: &[Panel],
    styles: &[Style],
    label: &str,
    copy: Option<[EntityId; 2]>,
) -> Result<Edit, String> {
    let missing = || tr!("layer-not-picture");
    let entity = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    let page = picture::picture_of(arena, layer).ok_or_else(missing)?;
    if entity.class() != manga::FRAME || panels.len() != styles.len() {
        return Err(missing());
    }
    let size = size_of(arena, page)?;
    let own = cover_of(arena, layer);
    let (target, mask) = match copy {
        Some([line, mask]) => (line, own.map(|own| (own, mask))),
        None => (layer, own.map(|own| (own, own))),
    };
    let mut edit = Edit::new(label);
    // A change of the lines alone leaves the panels' text as it is.
    if self::panels(arena, layer).as_deref() != Some(panels) {
        edit = edit.then(SetProperty::new(
            target,
            manga::PANELS,
            manga::encode_panels(panels),
        ));
    }
    let saved = entity.property(style::STYLES);
    let base = Style::base(entity);
    if styles.iter().all(|style| *style == base) {
        if saved.is_some() {
            edit = edit.then(SetProperty::remove(target, style::STYLES));
        }
    } else {
        let encoded = style::encode(styles);
        if saved != Some(&encoded) {
            edit = edit.then(SetProperty::new(target, style::STYLES, encoded));
        }
    }
    let frames = Frames {
        panels,
        styles,
        paper: mask.is_none().then(|| paper(arena, page)),
    };
    let rgba = PixelFormat::Rgba8;
    if let Some(ink) = shown(arena, layer, target, label, &frames, size, rgba)? {
        edit = edit.then(ink);
    }
    if let Some((from, to)) = mask {
        let gray = PixelFormat::Gray8;
        if let Some(cover) = shown(arena, from, to, label, &Cover(frames), size, gray)? {
            edit = edit.then(cover);
        }
    }
    Ok(edit)
}

/// The second folder of a cut, beside the first. Returns the edit and
/// the new frame line and mask ids, so resizing both halves can be part
/// of the same undo step. Copying a block remaps nested layers and masks.
///
/// # Errors
/// The frame is missing its folder or mask, or copying would separate
/// linked artwork from its animation or camera.
pub fn copy_frame_folder(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    name: String,
    contents: bool,
) -> Result<(Edit, [EntityId; 2]), String> {
    let missing = || tr!("layer-not-picture");
    let folder = folder_of(arena, layer).ok_or_else(missing)?;
    let mask = mask_of(arena, folder).ok_or_else(missing)?;
    let block = if contents {
        let block = super::with_members(arena, picture, &[folder]);
        super::check_world_selection(arena, picture, &block)?;
        if let Some(sequence) = crate::anim::timeline(arena, picture)
            && block
                .iter()
                .any(|id| crate::anim::track_of(sequence, *id).is_some())
        {
            return Err(tr!("frame-cut-animated"));
        }
        block
    } else {
        vec![layer, folder]
    };
    let keys = super::keys_above(arena, picture, Some(folder), block.len());
    let roots = HashMap::from([(folder, (folder_of(arena, folder), name))]);
    let (edit, copies) = super::duplicate_block(arena, picture, &block, keys, &roots)?;
    let copy = |id| copies.get(id).copied().ok_or_else(missing);
    Ok((edit, [copy(&layer)?, copy(&mask)?]))
}

// ----- Balloons ------------------------------------------------------------------

/// The balloons and tails of balloon layer `layer`, in its own pixels.
#[must_use]
pub fn balloons(arena: &Arena, layer: EntityId) -> Vec<Shape> {
    let entity = arena.get_by_id(layer).ok();
    entity
        .and_then(|entity| entity.property(manga::SHAPES).and_then(Value::as_str))
        .map(manga::decode_shapes)
        .unwrap_or_default()
}

/// How wide balloon layer `layer` draws the line round its balloons, in
/// pixels.
#[must_use]
pub fn balloon_line(arena: &Arena, layer: EntityId) -> f32 {
    let entity = arena.get_by_id(layer).ok();
    entity
        .and_then(|entity| entity.property(manga::LINE).and_then(Value::as_f64))
        .map_or(3.0, |line| line as f32)
}

/// The pixels of a new balloon layer of `picture`.
///
/// # Errors
/// If `picture` has no size.
pub fn balloon_raster(
    arena: &Arena,
    picture: EntityId,
    shapes: &[Shape],
    line: f32,
    style: BalloonStyle,
) -> Result<RasterTile2D, String> {
    let size = size_of(arena, picture)?;
    let balloons = Balloons {
        shapes,
        line,
        style,
    };
    let deep = is_deep(arena, picture);
    drawn(&balloons, size, PixelFormat::Rgba8, deep)
}

/// The edit that gives balloon layer `layer` these shapes, in its own
/// pixels.
///
/// # Errors
/// If `layer` is no balloon layer with pixels.
pub fn set_balloons(
    arena: &Arena,
    layer: EntityId,
    shapes: &[Shape],
    label: &str,
) -> Result<Edit, String> {
    let entity = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    let pixels = raster(arena, layer)
        .filter(|pixels| pixels.format() == PixelFormat::Rgba8)
        .filter(|_| entity.class() == manga::BALLOON)
        .ok_or_else(|| tr!("layer-not-8-bit"))?;
    // Saved shapes are rounded: what is drawn is what a file brings back.
    let encoded = manga::encode_shapes(shapes);
    let balloons = Balloons {
        shapes: &manga::decode_shapes(&encoded),
        line: balloon_line(arena, layer),
        style: BalloonStyle::of(entity),
    };
    let edit = Edit::new(label).then(SetProperty::new(layer, manga::SHAPES, encoded));
    Ok(match redrawn(pixels, layer, label, &balloons) {
        Some(drawn) => edit.then(drawn),
        None => edit,
    })
}

#[cfg(test)]
mod tests;
