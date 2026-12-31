//! World Space uses a 3D camera layer and the picture's own editable layers.
//! Each source points to its camera. Moving it in the world edits its layer
//! placement, leaving the underlying drawing, model and pose alone.

use sue_core::txn::{Relate, SetProperty, SpawnEntity, Unrelate};
use sue_core::{Arena, CHILD, Entity, EntityId, PixelFormat, REF, RasterTile2D, Relation, Value};
use sue_model::picture::{self, LayerStyle};
use sue_model::{Geometry, PrimKind, class};

use super::{CLASS, Camera, Placement, Quick, SHAPES, View3D};
use crate::doc::{self, Edit};

pub mod cels;
mod exposure;
mod geometry;
pub mod import;
pub mod lighting;
mod live;
pub use live::is_live_plane;
pub(crate) use live::live_layers;
mod parent;
pub mod render;
pub mod shots;
mod still;
pub use geometry::{
    face_viewer, fit_at_frame, fit_plane, move_at_depth, move_in_view, plane_in_view,
};
pub(crate) use parent::parent_stamp;
pub use parent::{
    Parent, PlacementFrame, bind, children, has_parent, parent, parent_valid, placement_frame,
    release, resolved, snap, socket, to_local,
};
pub use render::render;
pub use still::{Still, still};
#[cfg(test)]
mod tests;

const WORLD: &str = "view3d.world";
const FACING: &str = "view3d.face_planes";
const PLANE_FACING: &str = "view3d.face_camera";
const CAMERA: &str = "sue.paint.world";

/// Whether this is a World Space camera layer.
#[must_use]
pub fn is_world(arena: &Arena, id: EntityId) -> bool {
    arena.get_by_id(id).is_ok_and(is_camera)
}

/// Identifies the World Space camera among other 3D layers.
#[must_use]
pub fn is_camera(layer: &Entity) -> bool {
    layer.class() == CLASS && layer.property(WORLD).and_then(Value::as_bool) == Some(true)
}

/// The camera this layer belongs to. A stale link must never hide a layer
/// in another picture.
#[must_use]
pub fn owner(arena: &Arena, id: EntityId) -> Option<EntityId> {
    live::link(arena, id).map(|(_, world)| world)
}

/// Placement curves and facing belong to the linked source. A child of a
/// layered plane or a cel of an exposure track shares its folder's placement.
#[must_use]
pub fn member(arena: &Arena, id: EntityId) -> EntityId {
    live::link(arena, id).map_or(id, |(root, _)| root)
}

// Face-on editing shows a whole artwork stack, but a cel track still
// selects its one exposed drawing.
pub(crate) fn edit_source(arena: &Arena, id: EntityId) -> EntityId {
    if is_live_plane(arena, id) {
        member(arena, id)
    } else {
        id
    }
}

pub(crate) fn direct_owner(arena: &Arena, member: EntityId) -> Option<EntityId> {
    let world = arena
        .relations()
        .targets(member, CAMERA)
        .into_iter()
        .next()?;
    let picture = picture::picture_of(arena, member)?;
    (is_world(arena, world)
        && !is_world(arena, member)
        && picture::picture_of(arena, world) == Some(picture))
    .then_some(world)
}

/// All sources, including hidden ones, in picture order from bottom to top.
#[must_use]
pub fn members(arena: &Arena, picture: EntityId, world: EntityId) -> Vec<EntityId> {
    if !is_world(arena, world) || picture::picture_of(arena, world) != Some(picture) {
        return Vec::new();
    }
    picture::layers(arena, picture)
        .into_iter()
        .filter(|&layer| direct_owner(arena, layer) == Some(world))
        .collect()
}

/// Only the drawing exposed by the native timeline participates in
/// depth sorting, picking and retained rasters. A still shows frame one.
pub(crate) fn sources(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    frame: Option<&crate::composite::FrameView>,
) -> Vec<EntityId> {
    members(arena, picture, world)
        .into_iter()
        .filter_map(|id| exposed(arena, picture, id, frame))
        .collect()
}

pub(crate) fn exposed(
    arena: &Arena,
    picture: EntityId,
    id: EntityId,
    frame: Option<&crate::composite::FrameView>,
) -> Option<EntityId> {
    if !crate::anim::is_animation_folder(arena, id) {
        return Some(id);
    }
    if let Some(frame) = frame {
        let mut shown = crate::anim::cels(arena, picture, id)
            .into_iter()
            .filter(|cel| !frame.hidden.contains(cel));
        let first = shown.next()?;
        if shown.next().is_none() {
            return cels::drawing(arena, picture, id, first).then_some(first);
        }
    }
    cels::held(arena, picture, id, 0)
}

/// Whether drawings face the camera by default. The stored turns stay intact.
#[must_use]
pub fn facing(arena: &Arena, world: EntityId) -> bool {
    is_world(arena, world)
        && arena
            .get_by_id(world)
            .is_ok_and(|layer| layer.property(FACING).and_then(Value::as_bool) == Some(true))
}

fn is_plane(arena: &Arena, layer: &Entity) -> bool {
    matches!(layer.class(), class::LAYER | class::IMAGE)
        || live::native(arena, layer)
        || crate::anim::is_animation_folder(arena, layer.id())
}

/// The drawing's own facing choice, or `None` to follow its camera's setting.
#[must_use]
pub fn plane_facing(arena: &Arena, id: EntityId) -> Option<bool> {
    let layer = arena
        .get_by_id(id)
        .ok()
        .filter(|layer| is_plane(arena, layer))?;
    layer.property(PLANE_FACING)?.as_bool()
}

/// Whether this member should be drawn parallel to the camera's image plane.
/// Model layers always keep their own rotations.
#[must_use]
pub fn faces_camera(arena: &Arena, world: EntityId, id: EntityId) -> bool {
    let id = member(arena, id);
    arena.get_by_id(id).is_ok_and(|layer| {
        is_plane(arena, layer)
            && owner(arena, id) == Some(world)
            && layer
                .property(PLANE_FACING)
                .and_then(Value::as_bool)
                .unwrap_or_else(|| facing(arena, world))
    })
}

/// Front view. At depth zero, the canvas covers exactly three world units
/// vertically, so a new drawing plane lines up with its original pixels.
#[must_use]
pub fn home() -> View3D {
    let distance = 4.0_f32;
    View3D {
        yaw: 0.,
        pitch: 0.,
        distance,
        fov: 2. * (1.5 / distance).atan().to_degrees(),
        ..View3D::default()
    }
}

fn editable(arena: &Arena, layer: EntityId, require_visible: bool) -> bool {
    let available = |id| {
        arena.get_by_id(id).is_ok_and(|entity| {
            let style = LayerStyle::of(entity);
            !picture::is_locked(entity)
                && (!require_visible || (style.visible && style.opacity > 0.))
        })
    };
    available(layer) && doc::folders_around(arena, layer).into_iter().all(available)
}

fn check_world(arena: &Arena, picture: EntityId, world: EntityId) -> Result<(), String> {
    if !is_world(arena, world) || picture::picture_of(arena, world) != Some(picture) {
        return Err(tr!("world-model-pick"));
    }
    if !editable(arena, world, true) {
        return Err(tr!("world-model-protected"));
    }
    Ok(())
}

fn canvas(arena: &Arena, picture: EntityId) -> Result<[u32; 2], String> {
    arena
        .get_by_id(picture)
        .ok()
        .filter(|e| picture::is_picture(e))
        .and_then(picture::size)
        .filter(|size| size.iter().all(|&side| side <= doc::MAX_SIDE))
        .ok_or_else(|| tr!("the-picture-has-no-size"))
}

// Distinguish repeated additions in both the Layer palette and the inspector.
fn layer_name(arena: &Arena, picture: EntityId, base: String) -> String {
    let mut next = 1;
    for id in picture::layers(arena, picture) {
        if let Ok(layer) = arena.get_by_id(id) {
            if layer.name() == base {
                next = next.max(2);
            } else if let Some(n) = layer
                .name()
                .strip_prefix(&base)
                .and_then(|s| s.strip_prefix(' '))
                .and_then(|s| s.parse::<u32>().ok())
            {
                next = next.max(n.saturating_add(1));
            }
        }
    }
    if next == 1 {
        base
    } else {
        format!("{base} {next}")
    }
}

/// Create a camera above the selection, or inside an ordinary folder.
/// Selection inside an exposure track places it above that track.
/// Its transparent raster backs the live view supplied by the compositor.
///
/// # Errors
/// Missing picture, invalid selection or unavailable destination folder.
pub fn create(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
) -> Result<(Edit, EntityId), String> {
    let [width, height] = canvas(arena, picture)?;
    if let Some(id) = below {
        if picture::picture_of(arena, id) != Some(picture) {
            return Err(tr!("layer-not-picture"));
        }
        let folder = if doc::is_folder(arena, id) {
            Some(id)
        } else {
            doc::folder_of(arena, id)
        };
        if folder.is_some_and(|folder| !editable(arena, folder, true)) {
            return Err(tr!("world-model-protected"));
        }
    }
    let raster = RasterTile2D::blank(width, height, PixelFormat::Rgba8)
        .map_err(|error| error.to_string())?;
    let name = layer_name(arena, picture, tr!("world-model-name"));
    let mut camera = Entity::new(&name, raster)
        .with_class(CLASS)
        .with_property(WORLD, true);
    for (key, value) in home().values() {
        camera = camera.with_property(key, value);
    }
    let world = camera.id();
    let edit = Edit::new(tr!("new", name = name))
        .then(exposure::land_camera(arena, picture, below, camera));
    Ok((edit, world))
}

/// Whether a drawing, artwork stack, raster exposure track or model can join this camera.
#[must_use]
pub fn can_attach(arena: &Arena, picture: EntityId, world: EntityId, member: EntityId) -> bool {
    if !is_world(arena, world)
        || picture::picture_of(arena, world) != Some(picture)
        || picture::picture_of(arena, member) != Some(picture)
        || crate::anim::outside_animation(arena, Some(member)) != Some(member)
        || !arena.relations().targets(member, CAMERA).is_empty()
        || owner(arena, member).is_some()
        || !editable(arena, world, true)
        || !editable(arena, member, true)
    {
        return false;
    }
    if crate::anim::is_animation_folder(arena, member) {
        return exposure::candidate(arena, picture, member);
    }
    arena
        .get_by_id(member)
        .is_ok_and(|layer| match layer.class() {
            class::LAYER | class::IMAGE => doc::raster(arena, member)
                .is_some_and(|raster| raster.format() == PixelFormat::Rgba8),
            CLASS => !is_world(arena, member) && super::model_of(arena, member).is_some(),
            _ => live::candidate(arena, picture, layer),
        })
}

/// Link an existing source in place. Its original layer and any model
/// reference, view and placement are preserved.
///
/// # Errors
/// The source must pass [`can_attach`].
pub fn attach(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    member: EntityId,
) -> Result<Edit, String> {
    check_world(arena, picture, world)?;
    if !can_attach(arena, picture, world, member) {
        if crate::anim::is_animation_folder(arena, member)
            || crate::anim::outside_animation(arena, Some(member)) != Some(member)
        {
            return Err(tr!("world-track-source"));
        }
        return Err(tr!("world-link-source"));
    }
    let mut edit = Edit::new(tr!("world-model-attach"));
    if crate::anim::is_animation_folder(arena, member) {
        edit = edit.then(exposure::Check {
            picture,
            world,
            folder: member,
        });
    }
    Ok(edit.then(Relate::new(Relation::new(member, CAMERA, world))))
}

fn check_member(
    arena: &Arena,
    world: EntityId,
    member: EntityId,
    require_visible: bool,
) -> Result<(), String> {
    if direct_owner(arena, member) != Some(world) {
        return Err(tr!("world-model-member"));
    }
    if !editable(arena, world, require_visible) || !editable(arena, member, require_visible) {
        return Err(tr!("world-model-protected"));
    }
    if crate::anim::is_animation_folder(arena, member)
        && !crate::anim::editing::range::layer_editable(arena, member)
    {
        return Err(tr!("timeline-locked-rows"));
    }
    Ok(())
}

/// Release a source back to ordinary compositing, retaining its position
/// for reattachment. Hidden sources can be released without showing them.
///
/// # Errors
/// The layer must belong to the camera and both must be unlocked.
pub fn detach(arena: &Arena, world: EntityId, member: EntityId) -> Result<Edit, String> {
    check_member(arena, world, member, false)?;
    if parent::linked(arena, member) {
        return Err(tr!("world-parent-linked"));
    }
    Ok(Edit::new(tr!("world-model-detach")).then(Unrelate::new(member, CAMERA, world)))
}

/// Change one source's placement without altering a shared model.
/// A linked member's placement is local to its parent or joint.
///
/// # Errors
/// Missing or protected member, non-finite transform or invalid scale.
pub fn place(
    arena: &Arena,
    world: EntityId,
    member: EntityId,
    at: &Placement,
) -> Result<Edit, String> {
    check_member(arena, world, member, true)?;
    if !Placement::SCALES.contains(&at.scale) || !at.values().iter().all(|(_, v)| v.is_finite()) {
        return Err(tr!("world-model-transform"));
    }
    let mut edit = Edit::new(tr!("world-model-place"));
    for set in at.edits(member) {
        edit = edit.then(set);
    }
    Ok(edit)
}

/// Set the default for drawing planes without their own facing choice.
///
/// # Errors
/// The camera must be available, visible and unlocked.
pub fn set_facing(arena: &Arena, world: EntityId, enabled: bool) -> Result<Edit, String> {
    let picture = picture::picture_of(arena, world).ok_or_else(|| tr!("world-model-pick"))?;
    check_world(arena, picture, world)?;
    let label = if enabled {
        tr!("world-model-face")
    } else {
        tr!("world-model-fix")
    };
    Ok(Edit::new(label).then(SetProperty::new(world, FACING, enabled)))
}

fn check_plane(arena: &Arena, world: EntityId, id: EntityId) -> Result<(), String> {
    check_member(arena, world, id, true)?;
    if !arena
        .get_by_id(id)
        .is_ok_and(|layer| is_plane(arena, layer))
    {
        return Err(tr!("world-model-pick-plane"));
    }
    Ok(())
}

/// Choose camera-facing (`Some(true)`), authored rotation (`Some(false)`)
/// or the world default (`None`) without writing any placement or pose key.
///
/// # Errors
/// The source must be a visible, editable drawing in this world.
pub fn set_plane_facing(
    arena: &Arena,
    world: EntityId,
    id: EntityId,
    enabled: Option<bool>,
) -> Result<Edit, String> {
    check_plane(arena, world, id)?;
    let change = match enabled {
        Some(value) => SetProperty::new(id, PLANE_FACING, value),
        None => SetProperty::remove(id, PLANE_FACING),
    };
    Ok(Edit::new(tr!("world-model-plane-facing")).then(change))
}

// Add each new source directly below its camera in the same folder. Later
// sources win depth ties without disturbing the order of existing layers.
fn spawn(arena: &Arena, picture: EntityId, world: EntityId, layer: Entity) -> SpawnEntity {
    let id = layer.id();
    let order = doc::key_below(arena, picture, world);
    let mut spawn = SpawnEntity::new(layer)
        .with_relation(Relation::new(picture, CHILD, id).ordered(order))
        .with_relation(Relation::new(id, CAMERA, world));
    if let Some(folder) = doc::folder_of(arena, world) {
        spawn = spawn.with_relation(Relation::new(folder, doc::MEMBER, id));
    }
    spawn
}

/// Add a blank, canvas-sized raster in front of the stored camera.
///
/// # Errors
/// A missing picture, protected camera or unavailable raster.
pub fn add_plane(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
) -> Result<(Edit, EntityId), String> {
    let view = arena
        .get_by_id(world)
        .map(View3D::of)
        .map_err(|_| tr!("world-model-pick"))?;
    add_plane_in_view(arena, picture, world, &view)
}

/// Add a blank drawing aligned with the current shot, including a keyed view.
///
/// # Errors
/// A missing picture, protected camera, invalid view or unavailable raster.
pub fn add_plane_in_view(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    view: &View3D,
) -> Result<(Edit, EntityId), String> {
    check_world(arena, picture, world)?;
    let at = plane_in_view(view);
    if !geometry::valid_view(view) || !at.values().iter().all(|(_, value)| value.is_finite()) {
        return Err(tr!("world-model-transform"));
    }
    let [width, height] = canvas(arena, picture)?;
    let raster = RasterTile2D::blank(width, height, PixelFormat::Rgba8)
        .map_err(|error| error.to_string())?;
    let name = layer_name(arena, picture, tr!("world-model-plane"));
    let mut layer = Entity::new(&name, raster).with_class(class::LAYER);
    if !at.is_identity() {
        for (key, value) in at.values() {
            layer = layer.with_property(key, value);
        }
    }
    let id = layer.id();
    Ok((
        Edit::new(tr!("new", name = name)).then(spawn(arena, picture, world, layer)),
        id,
    ))
}

// The ordinary 3D layer also needs stand-alone pixels for its thumbnail
// and for detaching. Limit temporary depth and outline buffers on large
// canvases. The live world always renders directly from the geometry.
fn preview(shape: &Geometry, size: [u32; 2]) -> Option<RasterTile2D> {
    let view = Quick::view(&View3D::default(), size);
    let buffers = super::render_buffers(&shape.to_mesh(), &view, size);
    pixels(buffers, &view, size)
}

fn pixels(buffers: super::Buffers, view: &View3D, size: [u32; 2]) -> Option<RasterTile2D> {
    if view.shrink == 1 {
        return super::draw(&buffers, view);
    }
    let preview = Quick::draw(&buffers, view, size)?;
    drop(buffers);
    let mut raster = RasterTile2D::new(size[0], size[1], PixelFormat::Rgba8).ok()?;
    preview.put(raster.bytes_mut()?, Some([0; 4]))?;
    Some(raster)
}

// Start at the camera target. Spread successive models across the view,
// then into the distance, without moving any previous object or camera.
fn initial(view: &View3D, size: [u32; 2], index: usize, kind: usize) -> Placement {
    let lens = Camera::new(view, size, ([0.; 3], 2.));
    let center = [0, 1, 2].map(|i| {
        -lens.right[i] * view.pan[0] + lens.up[i] * view.pan[1] + lens.forward[i] * view.travel
    });
    let width = lens.size[0] * view.lens().1 / lens.focal;
    let across = [0., 1., -1.][index % 3] * (width * 0.31).min(1.35);
    let away = (index / 3) as f32 * 1.4;
    Placement {
        position: [0, 1, 2].map(|i| center[i] + across * lens.right[i] + away * lens.forward[i]),
        // Tilt the horizontal mesh so it is visible from the front.
        turn: [-16., if kind == 4 { 28. } else { 0. }, 0.],
        scale: if kind < SHAPES.len() { 0.46 } else { 1. },
    }
}

/// The drawing figure after the built-in shapes and two buildings.
pub const DRAWING_FIGURE: usize = SHAPES.len() + 2;

/// Add a 3D layer and its own editable model in one step. Kinds 0 through
/// 6 are [`SHAPES`], 7 is a house, 8 a tower and 9 a drawing figure.
///
/// # Errors
/// Unknown kind, missing picture, protected camera or failed preview.
pub fn add_object(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    kind: usize,
) -> Result<(Edit, EntityId), String> {
    let camera = arena
        .get_by_id(world)
        .map_err(|_| tr!("world-model-pick"))?;
    add_object_in_view(arena, picture, world, kind, &View3D::of(camera))
}

/// Add an object using the displayed lens, including camera animation.
///
/// # Errors
/// Unknown kind, missing picture, protected camera or failed preview.
pub fn add_object_in_view(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    kind: usize,
    view: &View3D,
) -> Result<(Edit, EntityId), String> {
    check_world(arena, picture, world)?;
    let size = canvas(arena, picture)?;
    let index = members(arena, picture, world)
        .into_iter()
        .filter(|&id| super::is_3d(arena, id))
        .count();
    let mut at = initial(view, size, index, kind);
    let mut source_view = None;
    let (model, raster) = if kind == DRAWING_FIGURE {
        let name = layer_name(arena, picture, tr!("drawing-figure"));
        let model = crate::figure::new_model(&name);
        let source = super::figure_view(crate::figure::Kind::Body);
        let quick = Quick::view(&source, size);
        let raster = super::render_model(&model, &quick, size, &Placement::of(&model))
            .and_then(|b| pixels(b, &quick, size));
        source_view = Some(source);
        // Start upright facing the shot, with normal anatomy and scale.
        at.turn = [view.yaw, 0., 0.];
        // A drawing figure's origin is at its feet. Center the body,
        // keeping the actual foot origin as the pivot for its keys.
        at.position[1] -= crate::figure::Body::of(&model).frame().0[1] * at.scale;
        (model, raster)
    } else {
        let (base, shape) = match kind {
            7 => (tr!("world-model-house"), house()),
            8 => (tr!("world-model-tower"), tower()),
            _ => {
                let name = SHAPES.get(kind).ok_or_else(|| tr!("world-model-shape"))?;
                (crate::localize(name), super::shape(kind))
            }
        };
        let name = layer_name(arena, picture, base);
        let raster = preview(&shape, size);
        (Entity::empty(&name, class::MODEL).with_ext(shape), raster)
    };
    let raster = raster.ok_or_else(|| tr!("cannot-draw-the-model"))?;
    let name = model.name().to_owned();
    let model_id = model.id();
    let mut layer = Entity::new(&name, raster).with_class(CLASS);
    for (key, value) in at.values() {
        layer = layer.with_property(key, value);
    }
    let id = layer.id();
    let mut edit = Edit::new(tr!("new-3d-layer-2", name = name))
        .then(SpawnEntity::new(model))
        .then(spawn(arena, picture, world, layer).with_relation(Relation::new(id, REF, model_id)));
    if let Some(source) = source_view {
        for property in source.edits(id) {
            edit = edit.then(property);
        }
    }
    Ok((edit, id))
}

// Closed solids with shared corners. Both rings follow the same winding
// as seen from outside the first cap. Keep profiles convex for fan meshing.
fn prism<const N: usize>(g: &mut Geometry, front: [[f64; 3]; N], back: [[f64; 3]; N]) {
    let a = front.map(|p| g.add_point(p));
    let mut b = back.map(|p| g.add_point(p));
    for i in 0..N {
        let j = (i + 1) % N;
        let _ = g.add_prim(PrimKind::Polygon, &[a[i], b[i], b[j], a[j]]);
    }
    b.reverse();
    let _ = g.add_prim(PrimKind::Polygon, &a);
    let _ = g.add_prim(PrimKind::Polygon, &b);
}

fn extrude<const N: usize>(g: &mut Geometry, profile: [[f64; 2]; N], [back, front]: [f64; 2]) {
    let cap = |z| profile.map(|[x, y]| [x, y, z]);
    prism(g, cap(front), cap(back));
}

fn block(g: &mut Geometry, [l, r]: [f64; 2], [b, t]: [f64; 2], z: [f64; 2]) {
    extrude(g, [[l, b], [r, b], [r, t], [l, t]], z);
}

// A slightly tilted window with a projecting lintel. The glass catches
// less sky light than the wall. Repeat around the four sides of a building.
fn window(g: &mut Geometry, side: usize, wall: f64, center: f64, bottom: f64, [w, h]: [f64; 2]) {
    let jamb = |x| {
        let top = bottom + h;
        let inner = wall - 0.004;
        [
            [x, bottom, inner],
            [x, top, wall + h * 0.52],
            [x, top, inner],
        ]
        .map(|[x, y, z]| match side {
            0 => [x, y, z],
            1 => [z, y, -x],
            2 => [-x, y, -z],
            _ => [-z, y, x],
        })
    };
    prism(g, jamb(center - w / 2.), jamb(center + w / 2.));
}

fn house() -> Geometry {
    let mut g = Geometry::new();
    // Plinth, gables and separate roof slabs with overhanging eaves.
    block(&mut g, [-0.67, 0.67], [-0.8, -0.69], [-0.52, 0.52]);
    extrude(
        &mut g,
        [
            [-0.64, -0.7],
            [0.64, -0.7],
            [0.64, 0.04],
            [0., 0.48],
            [-0.64, 0.04],
        ],
        [-0.49, 0.49],
    );
    for [x, y, end] in [[-0.75, -0.04, 0.46], [0., 0.46, -0.04]] {
        extrude(
            &mut g,
            [
                [x, y],
                [x + 0.75, end],
                [x + 0.75, end + 0.09],
                [x, y + 0.09],
            ],
            [-0.59, 0.59],
        );
    }
    // Chimney and cap, a sheltered entry with a step and a door knob.
    block(&mut g, [0.27, 0.43], [0.15, 0.59], [-0.34, -0.16]);
    block(&mut g, [0.245, 0.455], [0.58, 0.64], [-0.365, -0.135]);
    block(&mut g, [-0.12, 0.12], [-0.7, -0.15], [0.48, 0.545]);
    block(&mut g, [-0.18, 0.18], [-0.15, -0.11], [0.48, 0.65]);
    block(&mut g, [-0.18, 0.18], [-0.8, -0.71], [0.51, 0.65]);
    block(&mut g, [0.06, 0.09], [-0.48, -0.45], [0.54, 0.58]);
    for side in 0..4 {
        let gable = matches!(side, 0 | 2);
        let (wall, offset) = if gable { (0.49, 0.385) } else { (0.64, 0.235) };
        for x in [-offset, offset] {
            window(&mut g, side, wall, x, -0.45, [0.225, 0.23]);
        }
        if gable {
            window(&mut g, side, wall, 0., 0.11, [0.145, 0.135]);
        }
    }
    g
}

fn tower() -> Geometry {
    let mut g = Geometry::new();
    // Three setbacks with narrow projecting cornices and a lantern above.
    let mut tier = |r: f64, bottom, top| block(&mut g, [-r, r], [bottom, top], [-r, r]);
    tier(0.45, -0.8, -0.55);
    tier(0.47, -0.56, -0.51);
    tier(0.39, -0.52, 0.42);
    tier(0.41, 0.41, 0.46);
    tier(0.285, 0.45, 0.93);
    tier(0.305, 0.92, 0.97);
    tier(0.16, 0.96, 1.14);
    tier(0.105, 1.14, 1.21);
    tier(0.022, 1.21, 1.36);
    block(&mut g, [-0.105, 0.105], [-0.8, -0.59], [0.44, 0.475]);
    block(&mut g, [-0.18, 0.18], [-0.61, -0.575], [0.44, 0.55]);
    for side in 0..4 {
        for y in [-0.435, -0.215, 0.005, 0.225] {
            for x in [-0.225, 0., 0.225] {
                window(&mut g, side, 0.39, x, y, [0.13, 0.125]);
            }
        }
        for y in [0.53, 0.75] {
            for x in [-0.105, 0.105] {
                window(&mut g, side, 0.285, x, y, [0.12, 0.125]);
            }
        }
        window(&mut g, side, 0.16, 0., 1., [0.17, 0.1]);
    }
    g
}

/// Turn the camera on the spot. Resolve the unchanged eye in the new
/// basis so that the lens, pan and flight controls remain independent.
#[must_use]
pub fn looking(view: View3D, yaw: f32, pitch: f32) -> View3D {
    let camera = |v: &View3D| Camera::new(v, [2, 2], ([0.; 3], 2.));
    let from = camera(&view);
    let mut next = View3D {
        yaw,
        pitch: pitch.clamp(-89., 89.),
        travel: 0.,
        pan: [0.; 2],
        ..view
    };
    let to = camera(&next);
    let diff = super::sub(from.eye, to.eye);
    next.pan = [-super::dot(diff, to.right), super::dot(diff, to.up)];
    next.travel = super::dot(diff, to.forward).clamp(-500., 500.);
    next
}
