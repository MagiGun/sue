//! A World Space in a file that has no such cameras (Photoshop, `.clip`):
//! what its camera sees becomes a raster layer in the camera's place, and
//! its drawings and models stay beside it as ordinary layers, hidden.

use std::collections::HashSet;

use sue_core::txn::{Rename, SetProperty, Unrelate};
use sue_core::{Arena, EntityId, RasterTile2D, ReversibleTransaction, Value};
use sue_model::BlendMode;
use sue_model::picture;

use super::{CAMERA, is_world, members, owner};
use crate::composite::{RenderOptions, flatten_view};
use crate::doc;

/// A scene without its cameras.
pub struct Still {
    /// The document as the file gets it. The scene it was made from is
    /// not touched.
    pub arena: Arena,
    /// The layers that show what the cameras saw.
    pub pictures: Vec<EntityId>,
}

/// The copy of `arena` a file without World Space cameras can hold, each
/// camera of `picture` as it sees the frame at `playhead`. `None` for a
/// picture without one.
///
/// # Errors
/// If the picture has no size or its timeline is locked.
pub fn still(
    arena: &Arena,
    picture: EntityId,
    playhead: Option<u32>,
) -> Result<Option<Still>, String> {
    let layers = picture::layers(arena, picture);
    let cameras: Vec<EntityId> = layers
        .iter()
        .copied()
        .filter(|id| is_world(arena, *id))
        .collect();
    if cameras.is_empty() {
        return Ok(None);
    }
    let mut out = Still {
        arena: arena.clone(),
        pictures: Vec::new(),
    };
    for camera in cameras {
        let (seen, opacity) = through(arena, picture, &layers, camera, playhead)
            .ok_or_else(|| tr!("the-picture-has-no-size"))?;
        let scene = &mut out.arena;
        for member in members(arena, picture, camera) {
            apply(scene, Unrelate::new(member, CAMERA, camera))?;
            apply(scene, SetProperty::new(member, picture::VISIBLE, false))?;
        }
        let name = tr!(
            "world-camera-picture",
            name = arena.get_by_id(camera).map_or("", |layer| layer.name())
        );
        let (edit, id) = doc::stand_in(scene, picture, camera, &[camera], seen, &tr!("rasterize"))?;
        apply(scene, edit)?;
        apply(scene, Rename::new(id, &name))?;
        if let Some(opacity) = opacity {
            apply(
                scene,
                SetProperty::new(id, picture::OPACITY, f64::from(opacity)),
            )?;
        }
        out.pictures.push(id);
    }
    Ok(Some(out))
}

fn apply(arena: &mut Arena, mut step: impl ReversibleTransaction<Arena>) -> Result<(), String> {
    step.apply(arena).map_err(|error| error.to_string())
}

/// What `camera` sees by itself, and its opacity where keyframes set it.
/// The camera's mask, mode, opacity and folder stay with the layer.
fn through(
    arena: &Arena,
    picture: EntityId,
    layers: &[EntityId],
    camera: EntityId,
    playhead: Option<u32>,
) -> Option<(RasterTile2D, Option<f32>)> {
    // A copy costs no pixels: they are shared.
    let mut alone = arena.clone();
    let scene: HashSet<EntityId> = layers
        .iter()
        .copied()
        .filter(|id| *id == camera || owner(arena, *id) == Some(camera))
        .collect();
    for &id in layers {
        if !scene.contains(&id) && !doc::is_folder(arena, id) {
            apply(&mut alone, SetProperty::new(id, picture::VISIBLE, false)).ok()?;
        }
    }
    for (key, value) in [
        (picture::OPACITY, Value::from(1.0)),
        (picture::BLEND, Value::from(BlendMode::Normal.name())),
        (picture::VISIBLE, Value::from(true)),
        (picture::CLIP, Value::from(false)),
        (doc::MASK_ON, Value::from(false)),
    ] {
        apply(&mut alone, SetProperty::new(camera, key, value)).ok()?;
    }
    if let Some(folder) = doc::folder_of(arena, camera) {
        alone.unrelate(folder, doc::MEMBER, camera);
    }
    let mut view = crate::anim::setup::poster_frame(arena, picture, playhead)
        // The 2D camera moves the layer the picture becomes.
        .and_then(|frame| crate::anim::setup::frame_view(arena, picture, frame, None, Some(false)));
    let mut opacity = None;
    if let Some(view) = &mut view {
        opacity = view.opacity_of(camera);
        view.opacities.retain(|(id, _)| *id != camera);
        view.hidden.remove(&camera);
    }
    let options = RenderOptions {
        paper: false,
        drafts: false,
    };
    Some((
        flatten_view(&alone, picture, options, view.as_ref())?,
        opacity,
    ))
}
