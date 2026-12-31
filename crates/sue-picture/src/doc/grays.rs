//! Color Grays: a layer painted in grays takes the colors of a shading
//! ramp through a gradient map clipped to it. Nothing in the layer
//! changes, so it can be painted on in gray and the colors follow.

use sue_core::txn::SetProperty;
use sue_core::{Arena, Entity, EntityId, PixelFormat, Value};
use sue_model::picture::{self, LayerStyle};
use sue_model::{BlendMode, class};

use super::{
    CORRECTION, CORRECTION_FILTER, Edit, folder_of, folders_around, is_folder, layers, mask_of,
    mask_on, masks, raster, size_of,
};
use crate::anim;
use crate::filters::Filter;
use crate::ramp::ShadingRamp;
use crate::select::Selection;
use crate::three::world;

/// The ramp a coloring was made with ([`ShadingRamp::to_text`]).
const RAMP: &str = "ramp.recipe";

fn filter(ramp: &ShadingRamp) -> String {
    let map = ramp.gradient_map();
    Filter::Gradient { map }.to_text().unwrap_or_default()
}

/// The ramp that colors the grays below `layer`, while its gradient is
/// still the one that ramp gave.
#[must_use]
pub fn coloring(layer: &Entity) -> Option<ShadingRamp> {
    let text = |key| layer.property(key).and_then(Value::as_str);
    let ramp = ShadingRamp::from_text(text(RAMP)?)?;
    (text(CORRECTION_FILTER)? == filter(&ramp)).then_some(ramp)
}

/// Does the coloring `layer` show just where `selection` is, or
/// everywhere when there is none?
fn shows(arena: &Arena, layer: EntityId, selection: Option<&Selection>) -> bool {
    let mask = mask_of(arena, layer).filter(|_| mask_on(arena, layer));
    let (Some(mask), Some(selection)) = (mask, selection) else {
        return mask.is_none() && selection.is_none();
    };
    let [width, height] = selection.size();
    let Some(tile) = raster(arena, mask) else {
        return false;
    };
    if [tile.width(), tile.height()] != [width, height] || tile.format() != PixelFormat::Gray8 {
        return false;
    }
    // Some rows at a time: a huge canvas is through in a moment.
    const ROWS: usize = 128;
    let (wide, tall) = (width as usize, height as usize);
    (0..tall).step_by(ROWS).all(|top| {
        let end = (top + ROWS).min(tall);
        let part = selection.part([0, top as i64, i64::from(width), end as i64]);
        // Of 16 bits a channel nothing is between the selection's steps.
        let same = tile
            .bytes()
            .and_then(|bytes| bytes.get(top * wide..end * wide));
        let fine = tile
            .fine()
            .and_then(|fine| fine.get(top * wide..end * wide));
        same == Some(part.as_slice()) && fine.is_none_or(|fine| fine.iter().all(|by| *by == 0))
    })
}

/// The edit that colors the grays of `layer` with `ramp`, all of them or
/// those in `selection`, and the gradient map that does it. A coloring
/// already there for the same place takes the new ramp.
///
/// # Errors
/// In words for the person drawing, when nothing can be clipped to
/// `layer` or its folder is locked.
pub fn color_grays(
    arena: &Arena,
    page: EntityId,
    layer: EntityId,
    ramp: &ShadingRamp,
    selection: Option<&Selection>,
) -> Result<(Edit, EntityId), String> {
    let bad = || tr!("grays-layer");
    let size = size_of(arena, page)?;
    if selection.is_some_and(|selection| selection.size() != size) {
        return Err(tr!("shade-layer-selection"));
    }
    let stack = layers(arena, page);
    let mut at = stack
        .iter()
        .position(|row| row.id == layer)
        .ok_or_else(bad)?;
    let own = |id| {
        arena
            .get_by_id(id)
            .ok()
            .filter(|item| coloring(item).is_some())
    };
    let parent = folder_of(arena, layer);
    // From a coloring, down to the drawing it colors.
    if own(layer).is_some() {
        at = stack[..at]
            .iter()
            .rposition(|row| !row.style.clip && folder_of(arena, row.id) == parent)
            .ok_or_else(bad)?;
    }
    let base = &stack[at];
    let entity = arena.get_by_id(base.id).map_err(|_| bad())?;
    let through = is_folder(arena, base.id) && base.style.blend == BlendMode::Through;
    if base.style.clip || through || matches!(entity.class(), class::PAPER | CORRECTION) {
        return Err(bad());
    }
    let around = folders_around(arena, base.id);
    if std::iter::once(&base.id)
        .chain(&around)
        .any(|id| world::owner(arena, *id).is_some())
    {
        return Err(tr!("grays-world"));
    }
    if let Some(folder) = around
        .iter()
        .filter_map(|id| arena.get_by_id(*id).ok())
        .find(|folder| picture::is_locked(folder))
    {
        return Err(tr!("is-locked", name = folder.name()));
    }
    // Colorings and shadows already clipped to it. A new coloring goes
    // over them, so shadows are colored too.
    let clipped: Vec<EntityId> = stack[at + 1..]
        .iter()
        .filter(|row| folder_of(arena, row.id) == parent)
        .take_while(|row| {
            row.style.clip
                && arena.get_by_id(row.id).is_ok_and(|item| {
                    item.property(RAMP).is_some() || item.property("shade.version").is_some()
                })
        })
        .map(|row| row.id)
        .collect();
    let same = clipped.iter().copied().find(|id| {
        own(*id).is_some_and(|item| !picture::is_locked(item) && LayerStyle::of(item).visible)
            && (shows(arena, *id, selection) || selection.is_none() && *id == layer)
    });
    let name = tr!("grays-name");
    let edit = Edit::new(&name);
    if let Some(id) = same {
        let edit = edit
            .then(SetProperty::new(id, CORRECTION_FILTER, filter(ramp)))
            .then(SetProperty::new(id, RAMP, ramp.to_text()));
        return Ok((edit, id));
    }
    let item = Entity::empty(&name, CORRECTION)
        .with_property(CORRECTION_FILTER, filter(ramp))
        .with_property(RAMP, ramp.to_text())
        .with_property(picture::CLIP, true)
        .with_property(picture::DRAFT, base.style.draft);
    let id = item.id();
    let below = clipped.last().copied().unwrap_or(base.id);
    let mut edit = crate::shading::layer::above(arena, page, below, base.id, item, edit)
        .ok_or_else(|| {
            if anim::cel_folder(arena, base.id).is_some() {
                tr!("grays-cel")
            } else {
                bad()
            }
        })?;
    if let Some(selection) = selection {
        let show = |x: i64, y: i64| selection.at(x as u32, y as u32);
        edit = edit.then(masks::layer_mask(id, size, [0, 0], show)?.0);
    }
    Ok((edit, id))
}

#[cfg(test)]
mod tests;
