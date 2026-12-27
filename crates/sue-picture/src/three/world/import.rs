//! Put a dropped drawing or model into the shot under the pointer.

use super::{
    Arena, Camera, Edit, Entity, EntityId, LayerStyle, PixelFormat, Placement, Quick, View3D,
    canvas, check_world, class, geometry, layer_name, move_in_view, picture, pixels, plane_in_view,
    spawn,
};
use crate::composite::FrameView;
use crate::three::{self, Shape};
use sue_core::txn::SpawnEntity;
use sue_core::{ComponentKind, REF, Relation};

// Reverse the outer layer's 2D animation and offset before moving
// parallel to the lens. Keep a pasteboard drop within reach.
fn on_camera(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    frame: Option<&FrameView>,
    point: [f32; 2],
) -> Result<([u32; 2], [f32; 2]), String> {
    check_world(arena, picture, world)?;
    let size = canvas(arena, picture)?;
    let camera = arena
        .get_by_id(world)
        .map_err(|_| tr!("world-model-pick"))?;
    let offset = LayerStyle::of(camera).offset;
    let local = frame
        .and_then(|frame| frame.sample_map(arena, world))
        .map_or(point, |map| map.at(point));
    if size.contains(&0) || !local.into_iter().all(f32::is_finite) {
        return Err(tr!("world-model-transform"));
    }
    let local = [0, 1].map(|i| (local[i] - offset[i] as f32).clamp(0.5, size[i] as f32 - 0.5));
    Ok((size, local))
}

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
    let (size, local) = on_camera(arena, picture, world, frame, point)?;
    let tile = layer
        .component(ComponentKind::RasterTile2D)
        .and_then(|c| c.as_raster())
        .filter(|tile| layer.class() == class::LAYER && tile.format() == PixelFormat::Rgba8)
        .ok_or_else(|| tr!("world-model-source"))?;
    let image = [tile.width(), tile.height()];

    let mut delta = [0.; 2];
    for (axis, key) in [picture::X, picture::Y].into_iter().enumerate() {
        let origin = (i64::from(size[axis]) - i64::from(image[axis])) / 2;
        if origin != 0 {
            layer = layer.with_property(key, origin);
        }
        // Align texels to the shot's pixel grid even for odd-sized sources.
        delta[axis] = (local[axis] - image[axis] as f32 * 0.5).round() - origin as f32;
    }
    let at = move_in_view(view, size, plane_in_view(view), delta)
        .ok_or_else(|| tr!("world-model-transform"))?;
    for (key, value) in at.values() {
        layer = layer.with_property(key, value);
    }
    let edit = Edit::new(tr!("new", name = layer.name()));
    Ok(edit.then(spawn(arena, picture, world, layer)))
}

/// Add a newly imported 3D model as an editable member. Its rendered bounds
/// are centered under the pointer on the sampled camera's focus plane.
/// The member and its model, including any rig, form one undo step.
///
/// # Errors
/// Missing or protected camera, empty geometry, invalid projection or
/// a model too large or small to display with the available scales.
pub fn model(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    view: &View3D,
    frame: Option<&FrameView>,
    mut model: Entity,
    point: [f32; 2],
) -> Result<(Edit, EntityId), String> {
    let (size, point) = on_camera(arena, picture, world, frame, point)?;
    let local = Placement::of(&model);
    let shape = three::shape_of(&model, &local).ok_or_else(|| tr!("file-has-no-model"))?;
    let mut source = if crate::figure::is_figure(&model) {
        three::figure_view(crate::figure::Body::of(&model).kind)
    } else {
        View3D::default()
    };
    let (points, indices, anchor) = match &shape {
        Shape::Flat(mesh, frame) => (mesh.positions(), mesh.indices(), frame.0),
        Shape::Surface(surface, frame) => {
            if !surface.colors.is_empty() || !surface.textures.is_empty() {
                source.style = 0;
            }
            (
                surface.positions.as_slice(),
                surface.indices.as_slice(),
                frame.0,
            )
        }
    };
    if indices.len() < 3 || points.is_empty() || !points.iter().flatten().all(|x| x.is_finite()) {
        return Err(tr!("file-has-no-model"));
    }
    let bounds = three::frame_of_points(points);
    let (at, fitted) = fit(view, size, point, bounds, anchor, local)?;
    // Reuse the placed shape for the independent layer's thumbnail. Keep the
    // full model in the project so the shot can orbit, pose and relight it.
    let quick = Quick::view(&source, size);
    let buffers = match shape {
        Shape::Surface(surface, frame) => three::render_surface(&surface, &quick, size, frame),
        Shape::Flat(mesh, frame) => three::render_framed(&mesh, &quick, size, Some(frame)),
    };
    let raster = pixels(buffers, &quick, size).ok_or_else(|| tr!("cannot-draw-the-model"))?;
    if fitted != local {
        // For unusual units, fit() also scales the intrinsic placement about
        // the source frame center. Scale its independent eye distance by the
        // same factor, keeping this thumbnail and the detached view identical.
        let distance = source.distance * (fitted.scale / local.scale);
        source.distance = distance.max(0.5);
        source.travel = source.distance - distance;
        for (key, value) in fitted.values() {
            model = model.with_property(key, value);
        }
    }
    let name = layer_name(arena, picture, model.name().to_owned());
    let mut layer = Entity::new(&name, raster).with_class(three::CLASS);
    for (key, value) in source.values() {
        layer = layer.with_property(key, value);
    }
    for (key, value) in at.values() {
        layer = layer.with_property(key, value);
    }
    let id = layer.id();
    let reference = Relation::new(id, REF, model.id());
    let edit = Edit::new(tr!("new-3d-layer-2", name = name))
        .then(SpawnEntity::new(model))
        .then(spawn(arena, picture, world, layer).with_relation(reference));
    Ok((edit, id))
}

// World Space uses real model coordinates, while a stand-alone 3D layer
// frames the geometry automatically. Fit the actual posed surface, retaining
// the file's axes, proportions and pivot.
fn fit(
    view: &View3D,
    size: [u32; 2],
    point: [f32; 2],
    (center, extent): ([f32; 3], f32),
    anchor: [f32; 3],
    mut local: Placement,
) -> Result<(Placement, Placement), String> {
    if !geometry::valid_view(view) || !extent.is_finite() || extent <= 0. {
        return Err(tr!("world-model-transform"));
    }
    let view = View3D {
        shrink: 1,
        pitch: view.pitch.clamp(-89., 89.),
        ..*view
    };
    let lens = Camera::new(&view, size, ([0.; 3], 2.));
    let depth = view.lens().1.max(0.1);
    let focus = [0, 1, 2].map(|i| lens.eye[i] + depth * lens.forward[i]);
    let target = lens.unproject(point, focus);
    // Aim for half the shorter edge. At a very wide angle keep even the
    // nearest bounding-box corner in front of the near clip.
    let pixel = depth / lens.focal;
    let span = pixel * size[0].min(size[1]) as f32;
    let wanted = (span * 0.5).min((depth - 0.05) * 0.9);
    let ratio = wanted / extent;
    let range = Placement::SCALES;
    let clamp = |value: f32| value.clamp(*range.start(), *range.end());
    // Only use the model's own transform when the layer alone cannot fit
    // it. Sharing the scale adjustment leaves room to resize in the shot.
    let factor = if range.contains(&ratio) {
        1.
    } else {
        let scale = clamp(local.scale * ratio.sqrt());
        let factor = scale / local.scale;
        local.scale = scale;
        local.position = [0, 1, 2].map(|i| anchor[i] + (local.position[i] - anchor[i]) * factor);
        factor
    };
    let scale = clamp(ratio / factor);
    let extent = extent * factor * scale;
    if extent > span || extent > depth - 0.05 || extent < pixel.min(wanted) {
        return Err(tr!("world-model-size"));
    }
    let position = [0, 1, 2].map(|i| {
        let middle = anchor[i] + (center[i] - anchor[i]) * factor;
        target[i] - middle * scale
    });
    if !position
        .into_iter()
        .chain(local.position)
        .all(f32::is_finite)
    {
        return Err(tr!("world-model-transform"));
    }
    Ok((
        Placement {
            position,
            scale,
            ..Placement::default()
        },
        local,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_model_fit_shares_extreme_scales_without_changing_authored_angles() {
        let view = View3D {
            yaw: 113.,
            pitch: -37.,
            pan: [1., -0.6],
            manga: 0.4,
            travel: 2.,
            ..View3D::default()
        };
        let size = [460, 640];
        let point = [107.5, 425.25];
        let lens = Camera::new(&view, size, ([0.; 3], 2.));
        let local = Placement {
            turn: [45., 15., 0.],
            position: [0.1, 0.2, 0.3],
            scale: 0.8,
        };
        let middle = [0.5, 0.3, -0.2];
        let anchor = [0.22, 0.05, 0.19];
        let preview = View3D { shrink: 3, ..view };
        for extent in [0.02, 2., 180.] {
            let bounds = (local.apply(middle), extent);
            let (member, intrinsic) = fit(&preview, size, point, bounds, anchor, local).unwrap();
            assert_eq!(intrinsic.turn, local.turn);
            assert!(Placement::SCALES.contains(&intrinsic.scale));
            assert!(Placement::SCALES.contains(&member.scale));
            assert_eq!(intrinsic == local, extent == 2.);
            let placed = member.apply(intrinsic.apply(middle));
            let pixel = lens.project(placed).unwrap();
            assert!((pixel[0] - point[0]).abs() < 0.01 && (pixel[1] - point[1]).abs() < 0.01);
            assert!((lens.see(placed).1[2] - view.lens().1).abs() < 0.001);
        }
        for extent in [0., f32::INFINITY, 1e-12, 1e12] {
            assert!(fit(&view, size, point, (middle, extent), anchor, local).is_err());
        }
    }
}
