use super::*;
use crate::three::{self, Placement, View3D};
use crate::{doc, figure, model3d};
use sue_core::codec::Writer;
use sue_core::{Entity, ReversibleTransaction, Shared};
use sue_model::{Encoded, Geometry};

fn scene(model: Entity) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width: 128,
        height: 128,
        ..doc::NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let view = View3D {
        yaw: 0.,
        pitch: 0.,
        style: 0,
        ..View3D::default()
    };
    let (mut add, layer) =
        three::new_layer_viewed(&arena, picture, None, "Model", model, Some(view)).unwrap();
    add.apply(&mut arena).unwrap();
    (arena, picture, layer)
}

fn snapshot(arena: &Arena) -> Vec<u8> {
    let mut out = Writer::new();
    arena.encode(&mut out);
    out.into_bytes()
}

fn copy(arena: &mut Arena, picture: EntityId, layer: EntityId) -> EntityId {
    let (mut edit, id) = doc::duplicate(arena, picture, layer).unwrap();
    edit.apply(arena).unwrap();
    id
}

#[test]
fn match_light_uses_the_shown_source_without_baking_either_lens() {
    let cube = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
    let (mut arena, picture, source) = scene(cube);
    let animated = copy(&mut arena, picture, source);
    let fixed = copy(&mut arena, picture, source);
    let (mut add, camera) = three::world::create(&arena, picture, None).unwrap();
    add.apply(&mut arena).unwrap();
    let camera_view = View3D::of(arena.get_by_id(camera).unwrap());
    crate::anim::new_timeline(&arena, picture, 60, 24)
        .apply(&mut arena)
        .unwrap();
    let still = View3D::of(arena.get_by_id(source).unwrap());
    let time = Time::from_frames(4, sue_core::Rate::FPS_60);
    let end = Time::from_frames(8, sue_core::Rate::FPS_60);
    let sun = View3D {
        light: 95.,
        fog: 0.5,
        ..still
    };
    let lens = View3D { yaw: 73., ..still };
    motion::light::key(&arena, source, end, &sun, motion::Ease::Linear)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    motion::light::key(&arena, animated, Time::ZERO, &still, motion::Ease::Hold)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    for layer in [animated, fixed] {
        motion::key_camera(&arena, layer, time, &lens, motion::Ease::Linear)
            .apply(&mut arena)
            .unwrap();
    }
    let before = snapshot(&arena);
    let mut edit = match_view_at(
        &arena,
        source,
        &[animated, camera, fixed],
        Match::Lighting,
        Some(time),
    )
    .unwrap()
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let mid = motion::light::view_at(&arena, source, time).unwrap();
    assert_eq!(mid.fog, 0.25);
    assert_eq!(View3D::of(arena.get_by_id(camera).unwrap()), camera_view);
    assert_eq!(View3D::of(arena.get_by_id(animated).unwrap()), still);
    assert_eq!(View3D::of(arena.get_by_id(fixed).unwrap()), mid);
    assert!(!motion::light::active(arena.get_by_id(fixed).unwrap()));
    for layer in [animated, fixed] {
        assert_eq!(
            motion::light::view_at(&arena, layer, time),
            Some(motion::light::apply(mid, lens))
        );
    }
    edit.revert(&mut arena).unwrap();
    assert!(before == snapshot(&arena));
}

#[test]
fn camera_matching_and_grabs_follow_the_playhead_without_moving_the_still_camera() {
    let model = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
    let (mut arena, picture, source) = scene(model);
    let target = copy(&mut arena, picture, source);
    let still = View3D::of(arena.get_by_id(target).unwrap());
    let side = View3D { yaw: 90., ..still };
    let time = Time::from_frames(8, sue_core::Rate::new(12, 1));
    motion::key_camera(&arena, source, time, &side, motion::Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    motion::enable_keyframes(target, true)
        .apply(&mut arena)
        .unwrap();
    let before = snapshot(&arena);
    let tile = doc::raster(&arena, target).unwrap().clone();
    let mut edit = match_view_at(&arena, source, &[target], Match::Camera, Some(time))
        .unwrap()
        .unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(motion::camera_at(&arena, target, time), Some(side));
    assert_eq!(View3D::of(arena.get_by_id(target).unwrap()), still);
    assert!(doc::raster(&arena, target).unwrap().bytes() == tile.bytes());
    assert!(
        match_view_at(&arena, source, &[target], Match::Camera, Some(time))
            .unwrap()
            .is_none()
    );
    let grab = Grab::at_time(&arena, &[target], [64., 64.], Some(time)).unwrap();
    let moved = grab.moved([80., 64.]);
    assert!(moved.position[0].abs() < 0.001);
    assert!(moved.position[2].abs() > 0.01);
    edit.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == before);
}

#[test]
fn a_grab_follows_the_pressed_surface_point_on_an_offset_layer_with_manga_perspective() {
    let model = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
    let (mut arena, picture, back) = scene(model);
    let front = copy(&mut arena, picture, back);
    let view = View3D {
        yaw: 27.,
        pitch: -12.,
        manga: 0.23,
        pan: [0.1, -0.2],
        style: 0,
        ..View3D::default()
    };
    three::set_view(&arena, front, &view, "Camera")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let place = Placement {
        position: [0.1, 0., -0.1],
        turn: [13., -4., 12.],
        scale: 0.91,
    };
    three::set_placement(&arena, front, &place, "Place")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let props = arena.get_by_id_mut(front).unwrap().properties_mut();
    props.set(picture::X, 6_i64);
    props.set(picture::Y, -3_i64);
    let initial = [70.5, 61.5];
    let all = layers(&arena, picture);
    assert_eq!(all, [front, back]);
    let grab = Grab::at(&arena, &all, initial).unwrap();
    assert_eq!(grab.layer(), front);
    assert_eq!(grab.model(), model_of(&arena, front).unwrap());
    assert_eq!(grab.original(), place);
    assert_eq!(grab.moved(initial), place);
    for target in [[100., 70.75], [22.75, 90.], initial] {
        let moved = grab.moved(target);
        assert_eq!(moved.turn, place.turn);
        assert_eq!(moved.scale, place.scale);
        let point = [0, 1, 2].map(|i| grab.point[i] + moved.position[i] - place.position[i]);
        let pixel = grab.camera.project(point).unwrap();
        for axis in 0..2 {
            assert!((pixel[axis] + grab.offset[axis] - target[axis]).abs() < 0.001);
        }
    }
    // A transparent mask hole and locks must expose the object behind.
    let (mut mask, _) = doc::new_mask(&arena, front, |x, _| if x >= 80 { 1. } else { 0. }).unwrap();
    mask.apply(&mut arena).unwrap();
    assert_eq!(Grab::at(&arena, &all, initial).unwrap().layer(), back);
    mask.revert(&mut arena).unwrap();
    let (mut nest, folder) = doc::new_folder(&arena, picture, Some(front), true);
    nest.apply(&mut arena).unwrap();
    arena
        .get_by_id_mut(folder)
        .unwrap()
        .properties_mut()
        .set(picture::LOCKED, true);
    assert_eq!(Grab::at(&arena, &all, initial).unwrap().layer(), back);
    arena
        .get_by_id_mut(back)
        .unwrap()
        .properties_mut()
        .set(picture::VISIBLE, false);
    assert!(Grab::at(&arena, &all, initial).is_none());
}

#[test]
fn ray_hits_the_nearest_triangle_in_either_order_and_rejects_empty_space() {
    let view = View3D {
        yaw: 0.,
        pitch: 0.,
        ..View3D::default()
    };
    let camera = Camera::new(&view, [128, 128], ([0.; 3], 2.));
    let p = [
        [-1., -1., 0.],
        [1., -1., 0.],
        [0., 1., 0.],
        [-1., -1., 1.],
        [1., -1., 1.],
        [0., 1., 1.],
    ];
    for indices in [[0, 1, 2, 5, 4, 3], [3, 4, 5, 0, 1, 2]] {
        let hit = contact(&camera, &p, &indices, [64., 64.]).unwrap();
        assert!((hit[2] - 1.).abs() < 1e-5);
        assert!(contact(&camera, &p, &indices, [2., 2.]).is_none());
    }
}

#[test]
fn match_targets_only_the_selected_editable_layers_and_undo_restores_the_entire_scene() {
    let model = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
    let (mut arena, picture, source) = scene(model);
    let target = copy(&mut arena, picture, source);
    let second = copy(&mut arena, picture, source);
    let locked = copy(&mut arena, picture, source);
    let unselected = copy(&mut arena, picture, source);
    arena
        .get_by_id_mut(locked)
        .unwrap()
        .properties_mut()
        .set(picture::LOCKED, true);
    let place = Placement {
        position: [-0.17, 0.12, 0.1],
        ..Placement::default()
    };
    three::set_placement(&arena, target, &place, "Place")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let source_view = View3D {
        yaw: 20.,
        pitch: 18.,
        distance: 5.7,
        fov: 37.,
        pan: [-0.13, 0.08],
        manga: 0.25,
        light: -60.,
        intensity: 0.7,
        ambient: 0.54,
        light_height: 44.,
        follow_light: true,
        shadows: true,
        floor: true,
        fog: 0.32,
        fog_height: 0.6,
        style: 2,
        line_color: [255, 0, 0],
        line_width: 3.,
        ..View3D::default()
    };
    three::set_view(&arena, source, &source_view, "Camera")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let view = |a: &Arena, id| View3D::of(a.get_by_id(id).unwrap());
    let previous = view(&arena, target);
    let targets = [source, target, locked, second, target, picture];
    for group in [Match::Camera, Match::Lighting] {
        let before = snapshot(&arena);
        let mut edit = match_view(&arena, source, &targets, group)
            .unwrap()
            .unwrap();
        edit.apply(&mut arena).unwrap();
        assert!(
            match_view(&arena, source, &targets, group)
                .unwrap()
                .is_none()
        );
        assert_eq!(view(&arena, source), source_view);
        assert_eq!(view(&arena, locked), previous);
        assert_eq!(view(&arena, unselected), previous);
        for id in [target, second] {
            let new = view(&arena, id);
            assert_eq!(new.yaw, source_view.yaw);
            assert_eq!(new.pitch, source_view.pitch);
            assert_eq!(new.manga, source_view.manga);
            assert_eq!(new.pan, source_view.pan);
            assert_eq!(new.style, previous.style);
            assert_eq!(new.line_color, previous.line_color);
            let light = if group == Match::Camera {
                previous
            } else {
                source_view
            };
            assert_eq!(new.light, light.light);
            assert_eq!(new.floor, light.floor);
            assert_eq!(new.fog, light.fog);
            let buffers = three::buffers_of(&arena, id, &new, [128, 128]).unwrap();
            assert!(
                doc::raster(&arena, id).unwrap().bytes()
                    == three::draw(&buffers, &new).unwrap().bytes()
            );
        }
        assert_eq!(
            Placement::of(arena.get_by_id(model_of(&arena, target).unwrap()).unwrap()),
            place
        );
        let after = snapshot(&arena);
        edit.revert(&mut arena).unwrap();
        assert!(snapshot(&arena) == before);
        edit.apply(&mut arena).unwrap();
        assert!(snapshot(&arena) == after);
    }
}

fn mark(arena: &mut Arena, layer: EntityId, color: [u8; 3]) {
    let brush = paint::Brush {
        color,
        ..paint::Brush::default()
    };
    let point = paint::Point {
        pos: [64., 64.],
        pressure: 1.,
    };
    paint::Stroke::start(arena, layer, 0, brush, point)
        .unwrap()
        .finish(arena)
        .unwrap()
        .unwrap()
        .apply(arena)
        .unwrap();
}

#[test]
fn duplicates_move_independently_and_share_their_mesh_source_mask_and_texture_until_edit() {
    let model = model3d::import(
        model3d::sample::painted_gltf(false),
        "Model",
        "gltf",
        &|_| None,
    )
    .unwrap();
    let (mut arena, picture, layer) = scene(model);
    mark(&mut arena, layer, [255, 0, 0]);
    let (mut add_mask, mask) =
        doc::new_mask(&arena, layer, |x, _| if x > 20 { 1. } else { 0. }).unwrap();
    add_mask.apply(&mut arena).unwrap();
    let original = model_of(&arena, layer).unwrap();
    let original_texture = paint::texture_of(&arena, original, 0).unwrap();
    let before = snapshot(&arena);
    let start = sue_core::shared_copies();
    let (mut duplicate, layer2) = doc::duplicate(&arena, picture, layer).unwrap();
    duplicate.apply(&mut arena).unwrap();
    assert_eq!(
        sue_core::shared_copies(),
        start,
        "the copy starts entirely shared"
    );
    let second = model_of(&arena, layer2).unwrap();
    assert_ne!(original, second);
    let a = arena.get_by_id(original).unwrap();
    let b = arena.get_by_id(second).unwrap();
    assert!(Shared::ptr_eq(
        &a.ext::<Encoded>().unwrap().bytes,
        &b.ext::<Encoded>().unwrap().bytes
    ));
    assert_eq!(
        a.ext::<Geometry>().unwrap().points().as_ptr(),
        b.ext::<Geometry>().unwrap().points().as_ptr()
    );
    let texture2 = paint::texture_of(&arena, second, 0).unwrap();
    let mask2 = doc::mask_of(&arena, layer2).unwrap();
    for (a, b) in [(original_texture, texture2), (layer, layer2), (mask, mask2)] {
        assert_ne!(a, b);
        assert_eq!(
            doc::raster(&arena, a).unwrap().bytes().unwrap().as_ptr(),
            doc::raster(&arena, b).unwrap().bytes().unwrap().as_ptr()
        );
    }
    let after = snapshot(&arena);
    duplicate.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == before);
    duplicate.apply(&mut arena).unwrap();
    assert!(snapshot(&arena) == after);
    mark(&mut arena, layer2, [0, 255, 0]);
    assert_ne!(
        doc::raster(&arena, original_texture).unwrap().bytes(),
        doc::raster(&arena, texture2).unwrap().bytes()
    );
    let place = Placement {
        position: [0.125, 0., 0.],
        ..Placement::default()
    };
    three::set_placement(&arena, layer2, &place, "Move")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(
        Placement::of(arena.get_by_id(original).unwrap()),
        Placement::default()
    );
    assert_eq!(Placement::of(arena.get_by_id(second).unwrap()), place);
    let moved = snapshot(&arena);
    let mut delete = doc::delete_layers(&arena, picture, &[layer2]).unwrap();
    delete.apply(&mut arena).unwrap();
    for removed in [layer2, second, texture2, mask2] {
        assert!(arena.get_by_id(removed).is_err());
    }
    assert!(snapshot(&arena) == before);
    delete.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == moved);
}

#[test]
fn posing_a_duplicate_keeps_the_original_figure_at_rest() {
    let model = model3d::import(
        model3d::sample::painted_gltf(true),
        "Model",
        "gltf",
        &|_| None,
    )
    .unwrap();
    let (mut arena, picture, layer) = scene(model);
    let (mut duplicate, copy) = doc::duplicate(&arena, picture, layer).unwrap();
    duplicate.apply(&mut arena).unwrap();
    let read = |arena: &Arena, id| {
        figure::Pose::of(arena.get_by_id(model_of(arena, id).unwrap()).unwrap())
    };
    let rest = read(&arena, layer);
    let mut bent = rest.clone();
    bent.0[0][2] = 26.;
    let before = snapshot(&arena);
    let mut pose = figure::set_pose(&arena, copy, &bent, "Pose").unwrap();
    pose.apply(&mut arena).unwrap();
    assert_eq!(read(&arena, copy), bent);
    assert_eq!(read(&arena, layer), rest);
    pose.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == before);
}

#[test]
fn rasterizing_keeps_the_layer_mask_and_folder_delete_removes_owned_models_reversibly() {
    let model = model3d::import(
        model3d::sample::painted_gltf(false),
        "Scene",
        "gltf",
        &|_| None,
    )
    .unwrap();
    let (mut arena, picture, layer) = scene(model);
    mark(&mut arena, layer, [0, 255, 0]);
    let model = model_of(&arena, layer).unwrap();
    let texture = paint::texture_of(&arena, model, 0).unwrap();
    let (mut add_mask, mask) =
        doc::new_mask(&arena, layer, |_, y| if y > 32 { 1. } else { 0. }).unwrap();
    add_mask.apply(&mut arena).unwrap();
    let before = snapshot(&arena);
    let (mut bake, fresh) = doc::rasterize_any(&arena, picture, layer).unwrap();
    bake.apply(&mut arena).unwrap();
    assert_eq!(doc::mask_of(&arena, fresh), Some(mask));
    assert!(arena.get_by_id(texture).is_err() && arena.get_by_id(model).is_err());
    bake.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == before);
    let (mut nest, folder) = doc::new_folder(&arena, picture, Some(layer), true);
    nest.apply(&mut arena).unwrap();
    let nested = snapshot(&arena);
    let mut delete = doc::delete_folder(&arena, picture, folder);
    delete.apply(&mut arena).unwrap();
    for id in [folder, layer, model, mask, texture] {
        assert!(arena.get_by_id(id).is_err());
    }
    delete.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == nested);
}

#[test]
fn removing_a_layer_keeps_a_referenced_model_and_its_paint_alive() {
    let model = model3d::import(
        model3d::sample::painted_gltf(false),
        "Model",
        "gltf",
        &|_| None,
    )
    .unwrap();
    let (mut arena, picture, layer) = scene(model);
    mark(&mut arena, layer, [255, 0, 0]);
    let model = model_of(&arena, layer).unwrap();
    let texture = paint::texture_of(&arena, model, 0).unwrap();
    arena.relate(Relation::new(picture, REF, model)).unwrap();
    let before = snapshot(&arena);
    let mut delete = doc::delete_layers(&arena, picture, &[layer]).unwrap();
    delete.apply(&mut arena).unwrap();
    assert!(arena.get_by_id(model).is_ok());
    assert!(arena.get_by_id(texture).is_ok());
    delete.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == before);
}
