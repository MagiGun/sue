use super::*;
use crate::three;
use sue_core::{ReversibleTransaction, SueFile, UndoStack};

fn picture(arena: &mut Arena) -> (EntityId, EntityId) {
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width: 96,
        height: 64,
        ..doc::NewPicture::default()
    })
    .unwrap();
    edit.apply(arena).unwrap();
    (picture, *picture::layers(arena, picture).last().unwrap())
}

fn scene() -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (picture, source) = picture(&mut arena);
    let (mut edit, world) = create(&arena, picture, Some(source)).unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, picture, world, source)
}

fn reopen(arena: &Arena) -> Arena {
    let mut file = SueFile::new();
    file.set_arena(arena);
    SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap()
}

#[test]
fn home_camera_has_no_model_and_matches_drawing_pixel_centers() {
    let mut arena = Arena::new();
    let (picture, _) = picture(&mut arena);
    let count = arena.len();
    let (edit, world) = create(&arena, picture, None).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let handle = arena.handle_of(world).unwrap();
    assert_eq!(arena.len(), count + 1);
    assert!(three::is_3d(&arena, world) && is_world(&arena, world));
    assert!(three::model_of(&arena, world).is_none());
    assert!(!facing(&arena, world));
    assert!(members(&arena, picture, world).is_empty());
    let tile = doc::raster(&arena, world).unwrap();
    assert_eq!([tile.width(), tile.height()], [96, 64]);
    assert!(tile.bytes().unwrap().iter().all(|&b| b == 0));
    let view = View3D::of(arena.get_by_id(world).unwrap());
    assert_eq!(view, home());
    let lens = Camera::new(&view, [96, 64], ([0.; 3], 2.));
    for [x, y] in [[0.5, 0.5], [95.5, 63.5], [42.5, 31.5]] {
        let point = [(x - 48.) * 3. / 64., (32. - y) * 3. / 64., 0.];
        let [u, v] = lens.project(point).unwrap();
        assert!((u - x).abs() < 0.0001 && (v - y).abs() < 0.0001);
    }
    history.undo(&mut arena).unwrap();
    assert_eq!(arena.len(), count);
    assert!(!is_world(&arena, world));
    history.redo(&mut arena).unwrap();
    assert_eq!(arena.handle_of(world), Some(handle));
}

#[test]
fn layers_stay_in_stack_order_and_survive_paint_placement_facing_and_reopen() {
    let (mut arena, picture, world, source) = scene();
    let (mut add, plane) = add_plane(&arena, picture, world).unwrap();
    add.apply(&mut arena).unwrap();
    let (mut second, other) = add_plane(&arena, picture, world).unwrap();
    second.apply(&mut arena).unwrap();
    attach(&arena, picture, world, source)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(members(&arena, picture, world), [source, plane, other]);
    let tile = doc::raster(&arena, plane).unwrap();
    assert_eq!((tile.width(), tile.height()), (96, 64));
    assert!(Placement::of(arena.get_by_id(plane).unwrap()).is_identity());
    let rgba = [33, 67, 153, 190];
    doc::rewrite(&arena, plane, "Ink", |bytes, _, _| {
        bytes[..4].copy_from_slice(&rgba)
    })
    .unwrap()
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    let at = Placement {
        position: [1., -0.1, -2.],
        turn: [35., -24., 8.],
        scale: 1.25,
    };
    let mut move_layer = place(&arena, world, plane, &at).unwrap();
    move_layer.apply(&mut arena).unwrap();
    set_facing(&arena, world, true)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut saved = reopen(&arena);
    assert!(facing(&saved, world));
    assert_eq!(members(&saved, picture, world), [source, plane, other]);
    set_facing(&saved, world, false)
        .unwrap()
        .apply(&mut saved)
        .unwrap();
    assert!(!facing(&saved, world));
    assert_eq!(Placement::of(saved.get_by_id(plane).unwrap()), at);
    assert_eq!(
        &doc::raster(&saved, plane).unwrap().bytes().unwrap()[..4],
        &rgba
    );
    move_layer.revert(&mut arena).unwrap();
    assert!(
        arena
            .get_by_id(plane)
            .unwrap()
            .property(three::OBJECT_X)
            .is_none()
    );
    let mut release = detach(&arena, world, plane).unwrap();
    release.apply(&mut arena).unwrap();
    assert_eq!(owner(&arena, plane), None);
    assert_eq!(members(&arena, picture, world), [source, other]);
    release.revert(&mut arena).unwrap();
    assert_eq!(owner(&arena, plane), Some(world));
    let mut delete = doc::delete(world);
    delete.apply(&mut arena).unwrap();
    assert_eq!(owner(&arena, plane), None);
    delete.revert(&mut arena).unwrap();
    assert_eq!(members(&arena, picture, world), [source, plane, other]);
}

#[test]
fn cannot_adopt_cameras_foreign_layers_hidden_layers_or_locked_folders() {
    let (mut arena, pic, world, source) = scene();
    let (mut edit, other) = create(&arena, pic, None).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut two_d, folder) = crate::camera::new_camera(&arena, pic, None);
    two_d.apply(&mut arena).unwrap();
    let (foreign, outside) = picture(&mut arena);
    for id in [
        world,
        other,
        folder,
        outside,
        picture::layers(&arena, pic)[0],
    ] {
        assert!(!can_attach(&arena, pic, world, id));
        assert!(attach(&arena, pic, world, id).is_err());
    }
    assert!(create(&arena, foreign, Some(source)).is_err());
    assert!(add_plane(&arena, foreign, world).is_err());
    assert!(add_object(&arena, foreign, world, 1).is_err());
    assert!(attach(&arena, foreign, world, outside).is_err());
    assert!(add_object(&arena, pic, world, DRAWING_FIGURE + 1).is_err());
    let (mut nest, parent) = doc::new_folder(&arena, pic, Some(source), true);
    nest.apply(&mut arena).unwrap();
    for layer in [parent, source, world] {
        for (key, value) in [
            (picture::LOCKED, Value::Bool(true)),
            (picture::VISIBLE, Value::Bool(false)),
            (picture::OPACITY, Value::Float(0.)),
        ] {
            let mut protect = doc::set(layer, key, value);
            protect.apply(&mut arena).unwrap();
            assert!(!can_attach(&arena, pic, world, source));
            protect.revert(&mut arena).unwrap();
        }
    }
    assert!(can_attach(&arena, pic, world, source));
    attach(&arena, pic, world, source)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(attach(&arena, pic, world, source).is_err());
    assert!(attach(&arena, pic, other, source).is_err());
    assert!(detach(&arena, other, source).is_err());
    let at = Placement::default();
    assert!(place(&arena, other, source, &at).is_err());
    assert!(
        place(
            &arena,
            world,
            source,
            &Placement {
                scale: f32::NAN,
                ..at
            }
        )
        .is_err()
    );
    for layer in [parent, source, world] {
        let mut lock = doc::set(layer, picture::LOCKED, true);
        lock.apply(&mut arena).unwrap();
        assert!(detach(&arena, world, source).is_err());
        assert!(place(&arena, world, source, &at).is_err());
        if layer == world {
            assert!(set_facing(&arena, world, true).is_err());
            assert!(add_object(&arena, pic, world, 0).is_err());
            assert!(add_plane(&arena, pic, world).is_err());
        }
        lock.revert(&mut arena).unwrap();
    }
    doc::set(source, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(members(&arena, pic, world), [source]);
    detach(&arena, world, source)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(!LayerStyle::of(arena.get_by_id(source).unwrap()).visible);
}

#[test]
fn attaching_and_moving_a_model_leaves_its_local_transform_and_view_alone() {
    let (mut arena, picture, world, _) = scene();
    let local = Placement {
        scale: 0.65,
        turn: [12., -7., 15.],
        position: [-0.3, 0.2, 0.],
    };
    let mut model = Entity::empty("Ball", class::MODEL).with_ext(three::shape(1));
    for (key, value) in local.values() {
        model = model.with_property(key, value);
    }
    let original = model.id();
    let (mut add, layer) = three::new_layer(&arena, picture, None, "Ball", model).unwrap();
    add.apply(&mut arena).unwrap();
    let view = View3D::of(arena.get_by_id(layer).unwrap());
    let tile = doc::raster(&arena, layer).unwrap().clone();
    attach(&arena, picture, world, layer)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let transform = Placement {
        turn: [125., 0., 0.],
        position: [0., 1., -2.],
        scale: 0.75,
    };
    place(&arena, world, layer, &transform)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(Placement::of(arena.get_by_id(layer).unwrap()), transform);
    assert_eq!(three::model_of(&arena, layer), Some(original));
    assert_eq!(Placement::of(arena.get_by_id(original).unwrap()), local);
    detach(&arena, world, layer)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(View3D::of(arena.get_by_id(layer).unwrap()), view);
    assert_eq!(doc::raster(&arena, layer).unwrap().bytes(), tile.bytes());
}

#[test]
fn objects_are_separate_models_with_atomic_creation_and_saved_geometry() {
    let (mut arena, picture, world, _) = scene();
    let mut history = UndoStack::new();
    let mut layers = Vec::new();
    for index in [7, 8, 0, 1, 2, 3, 4, 5, 6] {
        let before = arena.len();
        let (edit, layer) = add_object(&arena, picture, world, index).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let model = three::model_of(&arena, layer).unwrap();
        assert_eq!(arena.len(), before + 2);
        assert_eq!(owner(&arena, layer), Some(world));
        assert!(
            doc::raster(&arena, layer)
                .unwrap()
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0)
        );
        history.undo(&mut arena).unwrap();
        assert_eq!(arena.len(), before);
        assert!(arena.get_by_id(model).is_err());
        assert_eq!(owner(&arena, layer), None);
        history.redo(&mut arena).unwrap();
        assert_eq!(three::model_of(&arena, layer), Some(model));
        layers.push(layer);
    }
    let saved = reopen(&arena);
    assert_eq!(members(&saved, picture, world), layers);
    let x = |i: usize| Placement::of(saved.get_by_id(layers[i]).unwrap()).position[0];
    assert!(x(2) < x(0) && x(0) < x(1));
    for layer in layers {
        let model = three::model_of(&saved, layer).unwrap();
        let shape = saved.get_by_id(model).unwrap().ext::<Geometry>().unwrap();
        assert_eq!(
            arena.get_by_id(model).unwrap().ext::<Geometry>(),
            Some(shape)
        );
        assert!(!shape.to_mesh().indices().is_empty());
    }
}

#[test]
fn new_members_share_the_camera_folder_and_keep_a_full_size_preview() {
    let mut arena = Arena::new();
    let (mut make, pic) = doc::create(&doc::NewPicture {
        width: 2011,
        height: 72,
        ..doc::NewPicture::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let (mut nest, folder) = doc::new_folder(&arena, pic, None, false);
    nest.apply(&mut arena).unwrap();
    let (mut make, world) = create(&arena, pic, Some(folder)).unwrap();
    make.apply(&mut arena).unwrap();
    let (mut add, drawing) = add_plane(&arena, pic, world).unwrap();
    add.apply(&mut arena).unwrap();
    let (mut add, house) = add_object(&arena, pic, world, 7).unwrap();
    add.apply(&mut arena).unwrap();
    assert_eq!(doc::members(&arena, pic, folder), [drawing, house, world]);
    let preview = doc::raster(&arena, house).unwrap();
    assert_eq!([preview.width(), preview.height()], [2011, 72]);
    assert!(
        preview
            .bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0)
    );
    doc::set(folder, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(create(&arena, pic, Some(folder)).is_err());
    assert!(add_plane(&arena, pic, world).is_err());
}

#[test]
fn building_faces_have_area_and_draw_from_each_side() {
    for building in [house(), tower()] {
        let mesh = building.to_mesh();
        for tri in mesh.indices().as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| mesh.positions()[i as usize]);
            let normal = three::cross(three::sub(b, a), three::sub(c, a));
            assert!(three::dot(normal, normal) > 1e-10);
        }
        for yaw in [0., 90., 180., 270.] {
            let view = View3D { yaw, ..home() };
            let buffers = three::render_framed(&mesh, &view, [128, 128], Some(([0.; 3], 2.)));
            assert!(buffers.depth.iter().filter(|v| v.is_finite()).count() > 1200);
        }
    }
}

#[test]
fn world_space_camera_can_look_around_from_an_unchanged_eye() {
    let v = View3D {
        yaw: -21.,
        pitch: 14.,
        pan: [1.2, -0.65],
        travel: 5.,
        ..home()
    };
    let p = |view: &View3D| Camera::new(view, [320, 200], ([0.; 3], 2.)).eye;
    let start = p(&v);
    let after = p(&looking(v, 125., -42.));
    for i in 0..3 {
        assert!((start[i] - after[i]).abs() < 1e-5);
    }
}

#[test]
fn world_space_canvas_follows_detach_and_undo_and_excludes_draft_planes_on_export() {
    use crate::composite::{self, Compositor, RenderOptions};
    let (mut arena, picture, world, source) = scene();
    let blank = composite::flatten(&arena, picture, RenderOptions::default()).unwrap();
    let art = doc::raster_mut(&mut arena, source)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for y in 26..37 {
        for x in 43..54 {
            art[(y * 96 + x) * 4..(y * 96 + x + 1) * 4].copy_from_slice(&[23, 156, 127, 255]);
        }
    }
    let mut camera = home();
    camera.pan[0] = 0.7;
    three::set_view(&arena, world, &camera, "Pan")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    attach(&arena, picture, world, source)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut screen = Compositor::new(picture);
    assert!(screen.sync(&arena));
    let shown = screen.display().0.to_vec();
    let mut remove = detach(&arena, world, source).unwrap();
    remove.apply(&mut arena).unwrap();
    assert!(screen.sync(&arena));
    assert_ne!(shown.as_slice(), screen.display().0);
    remove.revert(&mut arena).unwrap();
    assert!(screen.sync(&arena));
    assert!(shown == screen.display().0);
    let mut draft = SetProperty::new(source, picture::DRAFT, true);
    draft.apply(&mut arena).unwrap();
    let ordinary = composite::flatten(&arena, picture, RenderOptions::default()).unwrap();
    assert!(ordinary.bytes() != blank.bytes());
    let clean = composite::flatten(
        &arena,
        picture,
        RenderOptions {
            drafts: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(clean.bytes() == blank.bytes());
}
