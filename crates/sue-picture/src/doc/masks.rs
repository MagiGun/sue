//! Layer masks: a raster beside its layer (or folder, paper, correction
//! or any other layer) that says how much of it shows.
//!
//! A mask is an entity of class [`MASK_CLASS`] related to its layer by
//! [`MASK`]. Its raster is `Gray8`, whose value is the cover: what Sue
//! makes and paints. Every reader goes through [`cover`].
//!
//! Where a mask sits: while it is linked to its layer ([`MASK_LINKED`],
//! the default) its own `layer.x` and `layer.y` are relative to the
//! layer's, so it moves with the layer; unlinked they are picture pixels,
//! so the layer moves under it. A mask without them sits where its layer
//! does.

use sue_core::txn::{DespawnEntity, SetProperty, SpawnEntity};
use sue_core::{Arena, Depth, Entity, EntityId, PixelFormat, RasterTile2D, Relation, Value};
use sue_model::picture::{self, LayerStyle};

use super::{Edit, raster, size_of};
use crate::select::Selection;
use crate::transform::blocks;

/// The relation from a layer to its mask.
pub const MASK: &str = "sue.paint.mask";

/// A layer's mask is in use (`Bool`, on the layer).
pub const MASK_ON: &str = "layer.mask_on";

/// A layer's mask moves with it (`Bool`, on the layer; on when missing).
pub const MASK_LINKED: &str = "layer.mask_linked";

/// The class of a layer mask: a raster whose cover (the alpha of `Rgba8`,
/// the value of `Gray8`) is how much of its layer shows.
pub const MASK_CLASS: &str = "sue.paint.layer_mask";

/// The mask of `layer`, if it has one.
#[must_use]
pub fn mask_of(arena: &Arena, layer: EntityId) -> Option<EntityId> {
    arena.relations().targets(layer, MASK).into_iter().next()
}

/// `true` if `layer`'s mask is in use.
#[must_use]
pub fn mask_on(arena: &Arena, layer: EntityId) -> bool {
    arena
        .get_by_id(layer)
        .ok()
        .and_then(|entity| entity.property(MASK_ON))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// `true` if `layer`'s mask moves with it (Link Mask to Layer).
#[must_use]
pub fn mask_linked(arena: &Arena, layer: EntityId) -> bool {
    arena
        .get_by_id(layer)
        .ok()
        .and_then(|entity| entity.property(MASK_LINKED))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// How much a mask raster shows at its pixel `(x, y)`, 0 to 1: 0 outside
/// it.
#[must_use]
pub fn cover(mask: &RasterTile2D, x: i64, y: i64) -> f32 {
    if x < 0 || y < 0 || x >= i64::from(mask.width()) || y >= i64::from(mask.height()) {
        return 0.0;
    }
    let index = y as usize * mask.width() as usize + x as usize;
    if let (Some(bytes), Some(fine)) = (mask.bytes(), mask.fine()) {
        let channels = mask.format().channels();
        let at = (index + 1) * channels - 1;
        return f32::from(sue_core::join16(bytes[at], fine[at])) / 65535.0;
    }
    match mask.format() {
        PixelFormat::Gray8 => mask
            .bytes()
            .map_or(1.0, |bytes| f32::from(bytes[index]) / 255.0),
        PixelFormat::Rgba8 => mask
            .bytes()
            .map_or(1.0, |bytes| f32::from(bytes[index * 4 + 3]) / 255.0),
        PixelFormat::RgbaF32 => mask
            .f32_samples()
            .map_or(1.0, |samples| samples[index * 4 + 3].clamp(0.0, 1.0)),
    }
}

/// The picture pixel where the top left of `layer`'s mask sits, if it
/// has one.
#[must_use]
pub fn mask_offset(arena: &Arena, layer: EntityId) -> Option<[i64; 2]> {
    let mask = arena.get_by_id(mask_of(arena, layer)?).ok()?;
    let own = LayerStyle::of(mask).offset;
    if mask_linked(arena, layer) {
        let at = arena
            .get_by_id(layer)
            .map(|entity| LayerStyle::of(entity).offset)
            .unwrap_or_default();
        Some([at[0] + own[0], at[1] + own[1]])
    } else {
        Some(own)
    }
}

/// How much of `layer` its mask shows at picture pixel `(x, y)`: 1 with
/// no mask or with the mask off.
#[must_use]
pub fn shown_at(arena: &Arena, layer: EntityId, x: i64, y: i64) -> f32 {
    let Some(mask) = mask_of(arena, layer).filter(|_| mask_on(arena, layer)) else {
        return 1.0;
    };
    let (Some(tile), Some(at)) = (raster(arena, mask), mask_offset(arena, layer)) else {
        return 1.0;
    };
    cover(tile, x - at[0], y - at[1])
}

/// The edit that gives `layer` (any kind: a raster, a folder, paper, a
/// correction) a mask showing it where `show` (picture pixels, 0 to 1)
/// says, and the mask's id: Mask Outside Selection is the selection, Mask
/// Selection its opposite. A raster layer's mask is its size and sits
/// where it does; any other layer's is the picture's.
///
/// # Errors
/// If the layer already has a mask, or neither it nor its picture has a
/// size.
pub fn new_mask(
    arena: &Arena,
    layer: EntityId,
    show: impl Fn(i64, i64) -> f32,
) -> Result<(Edit, EntityId), String> {
    let (size, offset) = mask_place(arena, layer)?;
    layer_mask(layer, size, offset, show)
}

/// The size a mask of `layer` has, and where in the picture it lies.
fn mask_place(arena: &Arena, layer: EntityId) -> Result<([u32; 2], [i64; 2]), String> {
    if mask_of(arena, layer).is_some() {
        return Err(tr!("layer-has-mask-already"));
    }
    let entity = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    let (width, height) = match raster(arena, layer) {
        Some(tile) => (tile.width(), tile.height()),
        None => {
            let picture =
                picture::picture_of(arena, layer).ok_or(tr!("only-raster-layer-takes-mask"))?;
            let [width, height] = size_of(arena, picture)?;
            (width, height)
        }
    };
    Ok(([width, height], LayerStyle::of(entity).offset))
}

/// [`new_mask`] that shows what `selection` of the picture holds
/// (everything where there is none), or, `inside`, hides it.
///
/// # Errors
/// As [`new_mask`].
pub fn new_mask_of(
    arena: &Arena,
    layer: EntityId,
    selection: Option<&Selection>,
    inside: bool,
) -> Result<(Edit, EntityId), String> {
    let (size, offset) = mask_place(arena, layer)?;
    let mut shown = selection.map_or_else(
        || Selection::all(size[0], size[1]),
        |selection| selection.placed(offset.map(|v| -v), size),
    );
    if inside {
        shown.invert();
    }
    spawn_mask(layer, shown.gray().map_err(|error| error.to_string())?)
}

/// Also used while a new layer is still pending in the same transaction.
pub(super) fn layer_mask(
    layer: EntityId,
    [width, height]: [u32; 2],
    offset: [i64; 2],
    show: impl Fn(i64, i64) -> f32,
) -> Result<(Edit, EntityId), String> {
    let mut pixels = vec![255; (width * height) as usize];
    for y in 0..height {
        for x in 0..width {
            let cover = show(i64::from(x) + offset[0], i64::from(y) + offset[1]).clamp(0.0, 1.0);
            pixels[(y * width + x) as usize] = (cover * 255.0).round() as u8;
        }
    }
    let raster = RasterTile2D::from_bytes(width, height, PixelFormat::Gray8, pixels)
        .map_err(|error| error.to_string())?;
    spawn_mask(layer, raster)
}

/// The edit that gives `layer` a mask of these pixels.
fn spawn_mask(layer: EntityId, raster: RasterTile2D) -> Result<(Edit, EntityId), String> {
    let mask = Entity::new(tr!("mask"), raster).with_class(MASK_CLASS);
    let id = mask.id();
    let edit = Edit::new(tr!("new-layer-mask"))
        .then(SpawnEntity::new(mask).with_relation(Relation::new(layer, MASK, id)))
        .then(SetProperty::new(layer, MASK_ON, true));
    Ok((edit, id))
}

/// The edit that links `layer`'s mask to it (`linked`: it moves with the
/// layer from now on) or unlinks it (the layer moves under it), with the
/// mask staying where it is on the canvas. `None` when there is no mask or
/// nothing changes.
#[must_use]
pub fn set_mask_linked(arena: &Arena, layer: EntityId, linked: bool) -> Option<Edit> {
    let mask = mask_of(arena, layer)?;
    if mask_linked(arena, layer) == linked {
        return None;
    }
    let at = mask_offset(arena, layer)?;
    let base = arena
        .get_by_id(layer)
        .map(|entity| LayerStyle::of(entity).offset)
        .unwrap_or_default();
    let own = if linked {
        [at[0] - base[0], at[1] - base[1]]
    } else {
        at
    };
    Some(
        Edit::new(if linked {
            tr!("link-mask-to-layer")
        } else {
            tr!("unlink-mask-from-layer")
        })
        .then(SetProperty::new(mask, picture::X, own[0]))
        .then(SetProperty::new(mask, picture::Y, own[1]))
        .then(SetProperty::new(layer, MASK_LINKED, linked)),
    )
}

/// The edit that takes `layer`'s mask away (undo brings it back).
#[must_use]
pub fn delete_mask(arena: &Arena, layer: EntityId) -> Option<Edit> {
    let mask = mask_of(arena, layer)?;
    Some(Edit::new(tr!("delete-mask")).then(DespawnEntity::new(mask)))
}

/// Cuts the alpha of `pixels`, `width` wide and starting at `at` of the
/// mask `shape`, down by it.
fn cut_down<S: Depth>(pixels: &mut [S], width: u32, shape: &RasterTile2D, at: [i64; 2]) {
    let full = u64::from(S::FULL.raw());
    for (row, y) in pixels.chunks_mut(width as usize * 4).zip(at[1]..) {
        for (pixel, x) in row.as_chunks_mut::<4>().0.iter_mut().zip(at[0]..) {
            if pixel[3].raw() == 0 {
                continue;
            }
            let shown = S::of_unit(cover(shape, x, y));
            let alpha = u64::from(pixel[3].raw()) * u64::from(shown.raw());
            pixel[3] = S::of_raw(((alpha + full / 2) / full) as u32);
        }
    }
}

/// The edit that applies `layer`'s mask to its pixels, then deletes it.
///
/// # Errors
/// If the layer has no 8-bit pixels or no mask.
pub fn apply_mask(arena: &Arena, layer: EntityId) -> Result<Edit, String> {
    let mask = mask_of(arena, layer).ok_or(tr!("this-layer-has-no-mask"))?;
    // A world renders models from geometry. Applying their masks to a
    // preview would discard the mask while leaving the model uncovered.
    if crate::three::is_3d(arena, layer) {
        super::picked::standalone_pixels(arena, layer)?;
    }
    let tile = raster(arena, layer).ok_or(tr!("the-layer-has-no-pixels"))?;
    let shape = raster(arena, mask).ok_or(tr!("the-mask-has-no-pixels"))?;
    if tile.format() != PixelFormat::Rgba8 {
        return Err(tr!("the-layer-has-no-pixels"));
    }
    let base = arena
        .get_by_id(layer)
        .map(|entity| LayerStyle::of(entity).offset)
        .unwrap_or_default();
    let at = mask_offset(arena, layer).unwrap_or(base);
    let shift = [base[0] - at[0], base[1] - at[1]];
    let label = tr!("apply-mask-to-layer");
    let size = [tile.width(), tile.height()];
    let tiles = blocks([0, 0, size[0], size[1]], size).collect();
    let cut = super::rewrite::change_tiles(tile, layer, &label, tiles, |pixels, rect| {
        let at = [0, 1].map(|i| i64::from(rect[i]) + shift[i]);
        crate::at_depth!(pixels, pixels => cut_down(pixels, rect[2] - rect[0], shape, at));
    });
    // Nothing to cut where the mask shows all there is.
    let cut = cut.unwrap_or_else(|| Edit::new(&label));
    Ok(cut.then(DespawnEntity::new(mask)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composite::{RenderOptions, render};
    use crate::doc::{NewPicture, create, layers, raster_mut};

    /// A picture 4 by 1 with a white layer, and that layer.
    fn white_picture() -> (Arena, sue_core::UndoStack<Arena>, EntityId, EntityId) {
        let mut arena = Arena::new();
        let mut history: sue_core::UndoStack<Arena> = sue_core::UndoStack::new();
        let (edit, picture) = create(&NewPicture {
            width: 4,
            height: 1,
            paper: None,
            ..NewPicture::default()
        })
        .unwrap();
        history.apply(&mut arena, edit).unwrap();
        let layer = layers(&arena, picture)[0].id;
        if let Some(bytes) = raster_mut(&mut arena, layer).and_then(RasterTile2D::bytes_mut) {
            bytes.fill(255);
        }
        (arena, history, picture, layer)
    }

    fn shown(arena: &Arena, picture: EntityId) -> Vec<u8> {
        render(arena, picture, [0, 0, 4, 1], RenderOptions::default())
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[3])
            .collect()
    }

    #[test]
    fn a_new_mask_is_gray() {
        let (mut arena, mut history, picture, layer) = white_picture();
        let (edit, mask) =
            new_mask(&arena, layer, |x, _| [1.0, 0.5, 0.0, 1.0][x as usize]).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let tile = raster(&arena, mask).unwrap();
        assert_eq!(tile.format(), PixelFormat::Gray8);
        assert_eq!(tile.bytes().unwrap(), &[255, 128, 0, 255]);
        assert_eq!(shown(&arena, picture), vec![255, 128, 0, 255]);
        history.undo(&mut arena).unwrap();
        assert_eq!(mask_of(&arena, layer), None, "undo takes it away");
    }

    /// Over more than one tile, of both depths, with a mask that is not
    /// where its layer is: each pixel is cut by what the mask shows there,
    /// and undo brings all of it back.
    #[test]
    fn an_applied_mask_cuts_every_tile_as_it_showed() {
        for deep in [false, true] {
            let mut arena = Arena::new();
            let mut history: sue_core::UndoStack<Arena> = sue_core::UndoStack::new();
            let (edit, picture) = create(&NewPicture {
                width: 700,
                height: 600,
                paper: None,
                deep,
                ..NewPicture::default()
            })
            .unwrap();
            history.apply(&mut arena, edit).unwrap();
            let layer = layers(&arena, picture)[0].id;
            let edit = crate::doc::rewrite_deep(&arena, layer, "paint", |pixels, width, _| {
                crate::at_depth!(pixels, pixels => {
                    let full = pixels.len();
                    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let share = (index % width as usize) as f32 / 700.0;
                        *pixel = crate::doc::samples_of([share, 0.5, 1.0 - share, share]);
                    }
                    assert_eq!(full, 700 * 600 * 4);
                });
            });
            history
                .apply(&mut arena, Edit::new("paint").then(edit.unwrap().unwrap()))
                .unwrap();
            let show = |x: i64, y: i64| ((x / 7 + y / 5) % 11) as f32 / 10.0;
            let (edit, mask) = new_mask(&arena, layer, show).unwrap();
            history.apply(&mut arena, edit).unwrap();
            let place = Edit::new("move")
                .then(SetProperty::new(mask, "layer.x", 37_i64))
                .then(SetProperty::new(mask, "layer.y", -21_i64));
            history.apply(&mut arena, place).unwrap();
            let before = raster(&arena, layer).unwrap().clone();
            let shape = raster(&arena, mask).unwrap().clone();
            assert_eq!(before.is_deep(), deep);
            let edit = apply_mask(&arena, layer).unwrap();
            history.apply(&mut arena, edit).unwrap();
            assert_eq!(mask_of(&arena, layer), None);
            let after = raster(&arena, layer).unwrap();
            // Two roundings: of what the mask shows and of the product.
            let step = if deep { 2.0 / 65535.0 } else { 1.01 / 255.0 };
            for y in 0..600_i64 {
                for x in 0..700_i64 {
                    let want = cover(&before, x, y) * cover(&shape, x - 37, y + 21);
                    let is = cover(after, x, y);
                    assert!((is - want).abs() <= step, "{x} {y}: {is}, not {want}");
                }
            }
            history.undo(&mut arena).unwrap();
            assert_eq!(raster(&arena, layer), Some(&before));
            assert_eq!(mask_of(&arena, layer), Some(mask));
        }
    }
}
