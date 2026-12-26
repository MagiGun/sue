//! Put a dropped drawing in the same shot as a new drawing plane.

use super::{
    Arena, Edit, Entity, EntityId, LayerStyle, PixelFormat, View3D, canvas, check_world, class,
    move_in_view, picture, plane_in_view, spawn,
};
use crate::composite::FrameView;
use sue_core::ComponentKind;

/// Add a decoded image at a full-resolution picture point. Keep the original
/// raster and its metadata. The drawing's pivot stays at its center when the
/// artist subsequently turns or scales it.
///
/// # Errors
/// Missing or protected camera, unsupported raster or invalid projection.
pub fn drawing(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    view: &View3D,
    frame: Option<&FrameView>,
    mut layer: Entity,
    point: [f32; 2],
) -> Result<Edit, String> {
    check_world(arena, picture, world)?;
    let size = canvas(arena, picture)?;
    let tile = layer
        .component(ComponentKind::RasterTile2D)
        .and_then(|c| c.as_raster())
        .filter(|tile| layer.class() == class::LAYER && tile.format() == PixelFormat::Rgba8)
        .ok_or_else(|| tr!("world-model-source"))?;
    let image = [tile.width(), tile.height()];

    // Reverse the outer layer's 2D animation and offset before moving
    // parallel to the lens, just as a pointer drag on the sheet would.
    let camera = arena
        .get_by_id(world)
        .map_err(|_| tr!("world-model-pick"))?;
    let offset = LayerStyle::of(camera).offset;
    let local = frame
        .and_then(|frame| frame.sample_map(arena, world))
        .map_or(point, |map| map.at(point));
    if !local.into_iter().all(f32::is_finite) {
        return Err(tr!("world-model-transform"));
    }
    let mut delta = [0.; 2];
    for (axis, key) in [picture::X, picture::Y].into_iter().enumerate() {
        let origin = (i64::from(size[axis]) - i64::from(image[axis])) / 2;
        if origin != 0 {
            layer = layer.with_property(key, origin);
        }
        // Align the texels to the shot's pixel grid even for an odd-sized
        // source. A drop on the surrounding pasteboard stays in reach.
        let target = (local[axis] - offset[axis] as f32).clamp(0.5, size[axis] as f32 - 0.5);
        delta[axis] = (target - image[axis] as f32 * 0.5).round() - origin as f32;
    }
    let at = move_in_view(view, size, plane_in_view(view), delta)
        .ok_or_else(|| tr!("world-model-transform"))?;
    for (key, value) in at.values() {
        layer = layer.with_property(key, value);
    }
    let edit = Edit::new(tr!("new", name = layer.name()));
    Ok(edit.then(spawn(arena, picture, world, layer)))
}
