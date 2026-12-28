//! Editing 3D objects in a layered picture. Each 3D layer has an
//! independently editable model. Raster, source file and geometry data
//! are shared until the corresponding buffer changes.

use std::collections::BTreeSet;

use sue_core::txn::{DespawnEntity, Relate, ReplaceComponent, SetProperty, SpawnEntity};
use sue_core::{Arena, EntityId, REF, Relation, Time};
use sue_model::picture::{self, LayerStyle};

use super::{Camera, Placement, Shape, View3D, cross, dot, is_3d, model_of, paint, sub};
use crate::anim::motion;
use crate::doc::{self, Edit};

#[cfg(test)]
mod tests;

pub(super) mod depth;
pub use depth::{ScenePlan, SceneSnapshot};

/// The picture's 3D layers in stacking order, top first.
#[must_use]
pub fn layers(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    picture::layers(arena, picture)
        .into_iter()
        .rev()
        .filter(|&id| is_3d(arena, id) && model_of(arena, id).is_some())
        .collect()
}

/// Whether this object can be edited in the scene. A lock or hidden
/// parent folder applies to everything inside it.
#[must_use]
pub fn editable(arena: &Arena, layer: EntityId) -> bool {
    let ok = |id| {
        arena.get_by_id(id).is_ok_and(|entity| {
            let style = LayerStyle::of(entity);
            style.visible && style.opacity > 0. && !picture::is_locked(entity)
        })
    };
    is_3d(arena, layer) && ok(layer) && doc::folders_around(arena, layer).into_iter().all(ok)
}

/// The picked surface point on an object. A drag stays on the plane
/// through this exact point parallel to the image, including with a
/// telephoto lens, off-center camera or an offset layer.
#[derive(Clone, Copy, Debug)]
pub struct Grab {
    layer: EntityId,
    model: EntityId,
    camera: Camera,
    point: [f32; 3],
    offset: [f32; 2],
    start: [f32; 2],
    original: Placement,
}

impl Grab {
    /// Find the nearest actual triangle at a picture point. The caller
    /// supplies layers showing paint there, top first, as reported by
    /// the compositor for the current animation frame. Layer masks and
    /// offsets are checked again before touching the mesh.
    #[must_use]
    pub fn at(arena: &Arena, candidates: &[EntityId], pixel: [f32; 2]) -> Option<Self> {
        Self::at_time(arena, candidates, pixel, None)
    }

    /// Pick with the same camera that rendered each candidate at the playhead.
    #[must_use]
    pub fn at_time(
        arena: &Arena,
        candidates: &[EntityId],
        pixel: [f32; 2],
        time: Option<Time>,
    ) -> Option<Self> {
        if pixel.iter().any(|v| !v.is_finite() || v.abs() > 1.0e7) {
            return None;
        }
        candidates.iter().find_map(|&layer| {
            if !editable(arena, layer) {
                return None;
            }
            let [x, y] = pixel.map(|v| v.floor() as i64);
            let target = arena.get_by_id(layer).ok()?;
            let offset = LayerStyle::of(target).offset;
            let tile = doc::raster(arena, layer)?;
            let camera = time.and_then(|time| motion::camera_at(arena, layer, time));
            let figure = time.and_then(|time| motion::figure::displayed(arena, layer, time));
            // A camera move or a raised arm can expose triangles outside
            // the stored silhouette. The layer and folder masks still apply.
            if (camera.is_none()
                && figure.is_none()
                && doc::cover(tile, x.checked_sub(offset[0])?, y.checked_sub(offset[1])?) <= 0.)
                || doc::shown_at(arena, layer, x, y) <= 0.
                || doc::folders_around(arena, layer)
                    .iter()
                    .any(|&parent| doc::shown_at(arena, parent, x, y) <= 0.)
            {
                return None;
            }
            let model = arena.get_by_id(model_of(arena, layer)?).ok()?;
            let original = figure
                .as_ref()
                .map_or_else(|| Placement::of(model), |at| at.place);
            let shape = super::shape_at(model, &original, figure.as_ref())?;
            let (positions, indices, frame) = match &shape {
                Shape::Surface(surface, frame) => (
                    surface.positions.as_slice(),
                    surface.indices.as_slice(),
                    *frame,
                ),
                Shape::Flat(mesh, frame) => (mesh.positions(), mesh.indices(), *frame),
            };
            let view = camera.unwrap_or_else(|| View3D::of(target));
            let camera = Camera::new(&view, [tile.width(), tile.height()], frame);
            let offset = offset.map(|v| v as f32);
            let start = [0, 1].map(|k| pixel[k] - offset[k]);
            let point = contact(&camera, positions, indices, start)?;
            Some(Self {
                layer,
                model: model.id(),
                camera,
                point,
                offset,
                start,
                original,
            })
        })
    }

    /// The picked 3D layer.
    #[must_use]
    pub fn layer(self) -> EntityId {
        self.layer
    }

    /// The model on that layer when the drag began.
    #[must_use]
    pub fn model(self) -> EntityId {
        self.model
    }

    /// The original placement.
    #[must_use]
    pub fn original(self) -> Placement {
        self.original
    }

    /// Place the object so the grabbed point projects to `pixel`. Always
    /// measure from the original press, avoiding accumulated rounding.
    #[must_use]
    pub fn moved(self, pixel: [f32; 2]) -> Placement {
        let local = [0, 1].map(|k| pixel[k] - self.offset[k]);
        if local.iter().any(|v| !v.is_finite() || v.abs() > 1.0e7) {
            return self.original;
        }
        let from = self.camera.unproject(self.start, self.point);
        let to = self.camera.unproject(local, self.point);
        let position = [0, 1, 2].map(|k| self.original.position[k] + (to[k] - from[k]));
        Placement {
            position,
            ..self.original
        }
    }
}

/// The ray parameter is the camera-space depth. Test both windings,
/// excluding exactly the faces that cross the renderer's near plane.
fn contact(
    camera: &Camera,
    positions: &[[f32; 3]],
    indices: &[u32],
    pixel: [f32; 2],
) -> Option<[f32; 3]> {
    let x = (pixel[0] - camera.size[0] / 2.) / camera.focal;
    let y = (camera.size[1] / 2. - pixel[1]) / camera.focal;
    let origin = [0, 1, 2].map(|k| camera.eye[k] / camera.scale + camera.middle[k]);
    let ray = [0, 1, 2]
        .map(|k| (camera.forward[k] + x * camera.right[k] + y * camera.up[k]) / camera.scale);
    let mut best = f32::INFINITY;
    for tri in indices.as_chunks::<3>().0 {
        let [Some(&a), Some(&b), Some(&c)] = tri.map(|i| positions.get(i as usize)) else {
            continue;
        };
        let ab = sub(b, a);
        let ac = sub(c, a);
        let perpendicular = cross(ray, ac);
        let det = dot(ab, perpendicular);
        if !det.is_finite() || det == 0. {
            continue;
        }
        let ao = sub(origin, a);
        let u = dot(ao, perpendicular) / det;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = cross(ao, ab);
        let v = dot(ray, q) / det;
        if v < 0. || u + v > 1. {
            continue;
        }
        let depth = dot(ac, q) / det;
        if depth > 0.05 && depth < best && [a, b, c].iter().all(|p| camera.see(*p).1[2] > 0.05) {
            best = depth;
        }
    }
    best.is_finite()
        .then(|| [0, 1, 2].map(|k| origin[k] + best * ray[k]))
}

/// The settings to copy between selected model layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// Camera pose, pan, lens and Manga Perspective only.
    Camera,
    /// Light, shadows, ground shadow and fog only.
    Lighting,
}

impl Match {
    /// Copy only the selected settings, preserving the rest of the target.
    #[must_use]
    pub fn apply(self, source: View3D, target: View3D) -> View3D {
        match self {
            Self::Camera => View3D {
                yaw: source.yaw,
                pitch: source.pitch,
                distance: source.distance,
                fov: source.fov,
                pan: source.pan,
                manga: source.manga,
                travel: source.travel,
                ..target
            },
            Self::Lighting => View3D {
                light: source.light,
                light_height: source.light_height,
                intensity: source.intensity,
                ambient: source.ambient,
                follow_light: source.follow_light,
                shadows: source.shadows,
                floor: source.floor,
                fog: source.fog,
                fog_height: source.fog_height,
                ..target
            },
        }
    }
}

/// Copy one group of controls to the selected editable 3D layers in
/// the same picture. Each keeps its own placement, pose, material and
/// outline. Render one target at a time, skipping unchanged targets.
///
/// # Errors
/// A missing source or failed render cancels the entire operation.
pub fn match_view(
    arena: &Arena,
    source: EntityId,
    targets: &[EntityId],
    group: Match,
) -> Result<Option<Edit>, String> {
    match_view_at(arena, source, targets, group, None)
}

/// Match at the playhead. An animated group changes only at the playhead.
/// A static edit redraws the stored view with the original lens and light
/// of any untouched animated group.
///
/// # Errors
/// A missing source or failed render cancels the entire operation.
pub fn match_view_at(
    arena: &Arena,
    source: EntityId,
    targets: &[EntityId],
    group: Match,
    time: Option<Time>,
) -> Result<Option<Edit>, String> {
    let missing = || tr!("pick-a-3d-layer");
    let picture = picture::picture_of(arena, source).ok_or_else(missing)?;
    if !is_3d(arena, source) || model_of(arena, source).is_none() {
        return Err(missing());
    }
    let view_at = |id| {
        time.and_then(|time| motion::light::view_at(arena, id, time))
            .or_else(|| arena.get_by_id(id).ok().map(View3D::of))
            .ok_or_else(missing)
    };
    let view = view_at(source)?;
    let label = match group {
        Match::Camera => tr!("scene-copy-camera"),
        Match::Lighting => tr!("scene-copy-light"),
    };
    let mut edit = Edit::new(&label);
    let mut changed = false;
    let mut seen = BTreeSet::new();
    for &id in targets {
        if id == source
            || !seen.insert(id)
            || !editable(arena, id)
            || (group == Match::Lighting && !motion::light::editable(arena, id))
            || picture::picture_of(arena, id) != Some(picture)
        {
            continue;
        }
        let old = view_at(id)?;
        let new = group.apply(view, old);
        if old == new {
            continue;
        }
        if group == Match::Camera
            && let Some(time) = time
            && arena.get_by_id(id).is_ok_and(motion::keyframes_on)
        {
            edit = edit.then(motion::key_camera(
                arena,
                id,
                time,
                &new,
                motion::Ease::Smooth,
            ));
            changed = true;
            continue;
        }
        let target = arena.get_by_id(id).map_err(|_| missing())?;
        let still = View3D::of(target);
        let mut new = group.apply(view, still);
        if group == Match::Lighting
            && let Some(time) = time
            && motion::light::active(target)
        {
            if motion::light::apply(view, old) != old {
                edit = edit.then(motion::light::key(
                    arena,
                    id,
                    time,
                    &view,
                    motion::Ease::Smooth,
                )?);
                changed = true;
            }
            // Follow Camera and shadow switches still belong to the model.
            new = motion::light::apply(still, new);
        }
        if new == still {
            continue;
        }
        let tile = doc::raster(arena, id).ok_or_else(missing)?;
        let size = [tile.width(), tile.height()];
        let drawn = super::buffers_of(arena, id, &new, size)
            .and_then(|buffers| super::draw(&buffers, &new))
            .ok_or_else(|| tr!("cannot-draw-the-model"))?;
        for ((_, old), (key, next)) in still.values().into_iter().zip(new.values()) {
            if old != next {
                edit = edit.then(SetProperty::new(id, key, next));
            }
        }
        edit = edit.then(ReplaceComponent::new(id, drawn, &label));
        changed = true;
    }
    Ok(changed.then_some(edit))
}

fn texture(arena: &Arena, id: EntityId) -> bool {
    arena.get_by_id(id).is_ok_and(|e| e.class() == paint::CLASS)
}

/// Give a new layer its own model entity. Source, geometry, layer pixels
/// and material textures can all be shared by the two copies at first.
/// The identifiers of unrelated referenced assets stay the same.
pub(crate) fn duplicate_model(
    arena: &Arena,
    mut edit: Edit,
    mut link: Relation,
    prepare: &dyn Fn(&mut sue_core::Entity) -> Result<(), String>,
) -> Result<Edit, String> {
    let original = arena
        .get_by_id(link.to)
        .map_err(|error| error.to_string())?;
    let new = EntityId::new();
    link.to = new;
    let mut copy = original.clone();
    prepare(&mut copy)?;
    edit = edit.then(SpawnEntity::new(copy.with_id(new)).with_relation(link));
    for mut tie in arena.relations().involving(original.id()) {
        if tie.from != original.id() || tie.kind != REF {
            continue;
        }
        tie.from = new;
        if texture(arena, tie.to) {
            let old = arena.get_by_id(tie.to).map_err(|error| error.to_string())?;
            tie.to = EntityId::new();
            edit = edit.then(SpawnEntity::new(old.clone().with_id(tie.to)).with_relation(tie));
        } else {
            edit = edit.then(Relate::new(tie));
        }
    }
    Ok(edit)
}

/// Drop only models whose last 3D layers are going away. A reference
/// from another studio, another layer or an unknown kind of relationship
/// keeps the asset alive. Remove texture children before their model, so
/// undo always restores both endpoints before restoring a relationship.
pub(crate) fn remove_owned_models(arena: &Arena, gone: &[EntityId], mut edit: Edit) -> Edit {
    let layers: BTreeSet<_> = gone
        .iter()
        .copied()
        .filter(|&id| is_3d(arena, id))
        .collect();
    let models: BTreeSet<_> = layers
        .iter()
        .filter_map(|&id| model_of(arena, id))
        .filter(|&model| {
            arena.relations().involving(model).iter().all(|tie| {
                tie.kind == REF
                    && if tie.from == model {
                        texture(arena, tie.to)
                    } else {
                        layers.contains(&tie.from)
                    }
            })
        })
        .collect();
    let textures: BTreeSet<_> = models
        .iter()
        .flat_map(|&id| arena.relations().targets(id, REF))
        .filter(|&id| {
            texture(arena, id)
                && arena
                    .relations()
                    .involving(id)
                    .iter()
                    .all(|tie| tie.kind == REF && tie.to == id && models.contains(&tie.from))
        })
        .collect();
    for id in textures.into_iter().chain(models) {
        edit = edit.then(DespawnEntity::new(id));
    }
    edit
}
