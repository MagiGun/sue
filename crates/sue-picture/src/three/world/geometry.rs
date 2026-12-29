//! World units, full-resolution canvas pixels and the camera used for a shot.

use super::{Camera, Placement, View3D, canvas, check_plane, faces_camera, plane_facing};
use crate::doc;
use crate::three::dot;
use sue_core::{Arena, EntityId};
use sue_model::picture::{self, LayerStyle};

#[cfg(test)]
mod tests;

pub(super) fn valid_view(view: &View3D) -> bool {
    (5.0..=150.0).contains(&view.fov)
        && view.distance >= 0.5
        && [
            view.distance,
            view.yaw,
            view.pitch,
            view.manga,
            view.travel,
            view.pan[0],
            view.pan[1],
        ]
        .into_iter()
        .all(f32::is_finite)
}

// A world is already in camera units. A preview's smaller buffer never
// changes the meaning of a pointer movement or an original raster pixel.
fn camera(view: &View3D, size: [u32; 2]) -> Camera {
    Camera::new(
        &View3D {
            pitch: view.pitch.clamp(-89., 89.),
            shrink: 1,
            ..*view
        },
        size,
        ([0.; 3], 2.),
    )
}

// Automatic alignment should take the short path. Explicit turns on the
// timeline can still span as many revolutions as the artist chooses.
fn nearest(angle: f32, from: f32) -> f32 {
    angle + ((from - angle) / 360.).round() * 360.
}

/// Turn a drawing to face this shot once, with its top along screen up.
/// Its world position and scale stay where they were.
#[must_use]
pub fn face_viewer(view: &View3D, at: Placement) -> Placement {
    Placement {
        turn: [
            nearest(view.yaw, at.turn[0]),
            nearest(-view.pitch.clamp(-89., 89.), at.turn[1]),
            nearest(0., at.turn[2]),
        ],
        ..at
    }
}

/// Place a canvas-sized blank plane at the camera's current focus, matching
/// its pixels to the shot. At extreme zooms, change the depth just enough
/// to keep the scale in range and the plane in front of the near clip.
#[must_use]
pub fn plane_in_view(view: &View3D) -> Placement {
    let lens = camera(view, [2, 2]);
    let distance = view.lens().1;
    // At height two the camera focal length is the cotangent of half
    // the field of view. One drawing spans three world units vertically.
    let depth_per_scale = 1.5 * lens.focal;
    let mut depth = distance.max(0.1);
    let mut scale = depth / depth_per_scale;
    if !Placement::SCALES.contains(&scale) {
        scale = scale.clamp(*Placement::SCALES.start(), *Placement::SCALES.end());
        depth = scale * depth_per_scale;
    }
    let along = view.travel + (depth - distance);
    let position = [0, 1, 2]
        .map(|i| -lens.right[i] * view.pan[0] + lens.up[i] * view.pan[1] + lens.forward[i] * along);
    // Keep the home placement exactly the identity through lens round-off.
    let scale = if (scale - 1.).abs() < 1e-6 { 1. } else { scale };
    face_viewer(
        view,
        Placement {
            position,
            scale,
            ..Placement::default()
        },
    )
}

/// Move a drawing or model in the image plane by a canvas-pixel delta.
/// Perspective gives a farther object a larger world displacement. The
/// placement's origin keeps its camera depth, orientation and size.
/// Returns `None` for an invalid projection or an origin behind the near clip.
#[must_use]
pub fn move_in_view(
    view: &View3D,
    size: [u32; 2],
    at: Placement,
    delta: [f32; 2],
) -> Option<Placement> {
    if size.contains(&0) || !valid_view(view) {
        return None;
    }
    let lens = camera(view, size);
    let depth = lens.see(at.position).1[2];
    move_parallel(&lens, at, delta, depth)
}

/// Move in the image plane at the picked point's camera-space Z. A point
/// on a tilted drawing or the near side of a model follows the pointer
/// even when the layer origin is far from that point.
#[must_use]
pub fn move_at_depth(
    view: &View3D,
    size: [u32; 2],
    at: Placement,
    delta: [f32; 2],
    depth: f32,
) -> Option<Placement> {
    if size.contains(&0) || !valid_view(view) {
        return None;
    }
    move_parallel(&camera(view, size), at, delta, depth)
}

fn move_parallel(
    lens: &Camera,
    at: Placement,
    [dx, dy]: [f32; 2],
    depth: f32,
) -> Option<Placement> {
    if depth <= 0.05 || !depth.is_finite() || !lens.focal.is_finite() || lens.focal <= 0. {
        return None;
    }
    let step = depth / lens.focal;
    let position =
        [0, 1, 2].map(|i| at.position[i] + step * (dx * lens.right[i] - dy * lens.up[i]));
    position
        .iter()
        .all(|v| v.is_finite())
        .then_some(Placement { position, ..at })
}

/// Aim the shot at the front of a drawing and fit its entire raster,
/// including layer offsets. Pass [`super::resolved`] for keyed or linked planes.
/// Camera-facing overrides keep the current angle. Inherited planes use
/// their authored front even when the world turns drawings toward the lens.
///
/// # Errors
/// A missing, hidden or protected plane, or an invalid transform.
pub fn fit_plane(
    arena: &Arena,
    world: EntityId,
    id: EntityId,
    view: &View3D,
    at: Placement,
) -> Result<View3D, String> {
    fit_at_frame(arena, world, id, view, at, None)
}

/// Frame the evaluated corners after 2D motion of a source and its folders.
///
/// # Errors
/// Same validation as [`fit_plane`].
pub fn fit_at_frame(
    arena: &Arena,
    world: EntityId,
    id: EntityId,
    view: &View3D,
    at: Placement,
    frame: Option<&crate::composite::FrameView>,
) -> Result<View3D, String> {
    check_plane(arena, world, id)?;
    let picture = picture::picture_of(arena, world).ok_or_else(|| tr!("world-model-pick"))?;
    let size = canvas(arena, picture)?;
    let layer = arena
        .get_by_id(id)
        .map_err(|_| tr!("world-model-pick-plane"))?;
    let live = super::is_live_plane(arena, id);
    let extent = if live || crate::anim::is_animation_folder(arena, id) {
        size
    } else {
        let raster = doc::raster(arena, id).ok_or_else(|| tr!("world-model-pick-plane"))?;
        [raster.width(), raster.height()]
    };
    if size.contains(&0)
        || !valid_view(view)
        || at.scale <= 0.
        || (!Placement::SCALES.contains(&at.scale) && !super::parent_valid(arena, id))
        || !at.values().iter().all(|(_, value)| value.is_finite())
    {
        return Err(tr!("world-model-transform"));
    }
    let mut next = *view;
    if plane_facing(arena, id) != Some(true) {
        // Orient along the actual normal, including turns beyond vertical.
        // At the pole the normal alone cannot distinguish the authored yaw.
        let [x, y, z] = at.matrix().map(|row| row[2]);
        let horizontal = x.hypot(z);
        next.yaw = if horizontal < 1e-6 {
            at.turn[0]
        } else {
            x.atan2(z).to_degrees()
        };
        next.yaw = nearest(next.yaw, view.yaw);
        next.pitch = y.atan2(horizontal).to_degrees();
    }
    next.pitch = next.pitch.clamp(-89., 89.);
    let lens = camera(&next, size);
    let at = if faces_camera(arena, world, id) {
        face_viewer(&next, at)
    } else {
        at
    };

    // The renderer maps the picture center to the placement origin, even
    // if the source image is smaller than the picture or has been moved.
    let [w, h] = size.map(|side| side as f32);
    let [x, y] = if live {
        [0.; 2]
    } else {
        LayerStyle::of(layer).offset.map(|n| n as f32)
    };
    let [a, b] = extent.map(|side| side as f32);
    let source = if crate::anim::is_animation_folder(arena, id) {
        super::sources(arena, picture, world, frame)
            .into_iter()
            .find(|&cel| super::member(arena, cel) == id)
            .unwrap_or(id)
    } else {
        id
    };
    let corners = frame
        .and_then(|v| super::render::drawing(arena, world, source, view, Some(v)))
        .and_then(|d| d.sheet())
        .unwrap_or([[x, y], [x + a, y], [x + a, y + b], [x, y + b]]);
    let [cx, cy] = corners
        .into_iter()
        .fold([0., 0.], |[sx, sy], [u, v]| [sx + u * 0.25, sy + v * 0.25]);
    let unit = 3. / h;
    let center = at.apply([(cx - w * 0.5) * unit, (h * 0.5 - cy) * unit, 0.]);
    let matrix = at.matrix();
    // Solve the perspective inequality for every corner. Even a one-degree
    // residual tilt at the pitch limit can bring a corner through the lens.
    let mut depth = 0_f32;
    for [x, y] in corners {
        let (u, v) = (x - cx, cy - y);
        let corner = matrix.map(|row| (row[0] * u + row[1] * v) * unit * at.scale);
        let across = 2. * lens.focal * dot(corner, lens.right).abs() / w;
        let up = 2. * lens.focal * dot(corner, lens.up).abs() / h;
        depth = depth.max(across.max(up).max(0.051) - dot(corner, lens.forward));
    }
    next.pan = [-dot(center, lens.right), dot(center, lens.up)];
    // The lens shortens its physical distance for Manga Perspective.
    // Keep that effect, the field of view and all lighting settings.
    let along = dot(center, lens.forward);
    let ratio = View3D {
        distance: 1.,
        ..next
    }
    .lens()
    .1;
    next.distance = ((depth + (along.clamp(-500., 500.) - along)) / ratio).max(0.5);
    next.travel = (along + (next.lens().1 - depth)).clamp(-500., 500.);
    if ![
        next.yaw,
        next.pitch,
        next.distance,
        next.travel,
        next.pan[0],
        next.pan[1],
        lens.focal,
        depth,
    ]
    .into_iter()
    .all(f32::is_finite)
        || lens.focal <= 0.
    {
        return Err(tr!("world-model-transform"));
    }
    Ok(next)
}
