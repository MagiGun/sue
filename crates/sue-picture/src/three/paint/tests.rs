use super::*;
use crate::model3d::{file_of, import, sample};
use crate::three;
use sue_core::codec::{Reader, Writer};
use sue_core::{ComponentRegistry, ReversibleTransaction};

fn scene(model: Entity) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width: 128,
        height: 128,
        ..doc::NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let model_id = model.id();
    let view = View3D {
        yaw: 0.,
        pitch: 0.,
        style: 0,
        ..View3D::default()
    };
    let (mut edit, layer) =
        three::new_layer_viewed(&arena, picture, None, "Model", model, Some(view)).unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, layer, model_id)
}

fn square(skinned: bool) -> (Arena, EntityId, EntityId) {
    scene(import(sample::painted_gltf(skinned), "Square", "gltf", &|_| None).unwrap())
}

fn snapshot(arena: &Arena) -> Vec<u8> {
    let mut out = Writer::new();
    arena.encode(&mut out);
    out.into_bytes()
}

fn point(x: f32, y: f32) -> Point {
    Point {
        pos: [x, y],
        pressure: 1.,
    }
}

fn green() -> Brush {
    Brush {
        size: 15.,
        color: [0, 255, 0],
        hardness: 1.,
        ..Brush::default()
    }
}

fn center(tile: &RasterTile2D) -> [u8; 4] {
    let at = ((tile.height() / 2 * tile.width() + tile.width() / 2) * 4) as usize;
    tile.bytes().unwrap()[at..at + 4].try_into().unwrap()
}

fn paint(arena: &mut Arena, layer: EntityId, brush: Brush) -> Edit {
    let mut stroke = Stroke::start(arena, layer, 0, brush, point(45., 64.)).unwrap();
    stroke.push(point(82., 64.));
    let mut edit = stroke.finish(arena).unwrap().unwrap();
    edit.apply(arena).unwrap();
    edit
}

#[test]
fn timed_surface_strokes_project_through_the_key_and_redraw_the_static_view() {
    use crate::anim::motion;
    let (mut arena, layer, model) = square(false);
    let still = View3D::of(arena.get_by_id(layer).unwrap());
    let shown = View3D {
        pan: [0.6, 0.],
        ..still
    };
    let time = sue_core::Time::from_frames(3, sue_core::Rate::new(12, 1));
    motion::key_camera(&arena, layer, time, &shown, motion::Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    let before = snapshot(&arena);
    let camera = three::Camera::new(&shown, [128, 128], ([0.; 3], 2.));
    let [x, y] = camera.project([0.; 3]).unwrap();
    let mut edit = Stroke::start_at(&arena, layer, 0, green(), point(x, y), Some(time))
        .unwrap()
        .finish(&arena)
        .unwrap()
        .unwrap();
    edit.apply(&mut arena).unwrap();
    let texture = texture_of(&arena, model, 0).unwrap();
    assert_eq!(
        center(doc::raster(&arena, texture).unwrap()),
        [0, 255, 0, 255]
    );
    let buffers = three::buffers_of(&arena, layer, &still, [128, 128]).unwrap();
    let drawn = three::draw(&buffers, &still).unwrap();
    assert!(doc::raster(&arena, layer).unwrap().bytes() == drawn.bytes());
    edit.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == before);
}

#[test]
fn painting_and_erasing_undo_exactly_without_writing_the_original_model() {
    let (mut arena, layer, model) = square(false);
    let source = file_of(arena.get_by_id(model).unwrap()).unwrap().0.to_vec();
    let before = snapshot(&arena);
    let mut first = paint(&mut arena, layer, green());
    let painted = snapshot(&arena);
    let texture = texture_of(&arena, model, 0).unwrap();
    let tile = doc::raster(&arena, texture).unwrap();
    assert!(valid(tile));
    assert_eq!(center(tile), [0, 255, 0, 255]);
    let [r, g, b, a] = center(doc::raster(&arena, layer).unwrap());
    assert!(g > 80 && r == 0 && b == 0 && a == 255);
    assert_eq!(
        file_of(arena.get_by_id(model).unwrap()).unwrap().0,
        source.as_slice()
    );
    let mut erase = paint(
        &mut arena,
        layer,
        Brush {
            erase: true,
            ..green()
        },
    );
    assert_eq!(center(doc::raster(&arena, texture).unwrap())[3], 0);
    let erased = snapshot(&arena);
    erase.revert(&mut arena).unwrap();
    assert!(snapshot(&arena) == painted);
    first.revert(&mut arena).unwrap();
    assert!(!has_paint(&arena, model));
    assert!(snapshot(&arena) == before);
    first.apply(&mut arena).unwrap();
    assert!(snapshot(&arena) == painted);
    erase.apply(&mut arena).unwrap();
    assert!(snapshot(&arena) == erased);
}

#[test]
fn a_saved_texture_survives_open_pose_camera_and_placement_changes() {
    let (mut arena, layer, model) = square(true);
    let _ = paint(&mut arena, layer, green());
    let bytes = snapshot(&arena);
    let mut registry = ComponentRegistry::new();
    sue_model::register(&mut registry);
    let mut arena = Arena::decode(&mut Reader::new(&bytes), &registry).unwrap();
    assert!(snapshot(&arena) == bytes);
    let texture = texture_of(&arena, model, 0).unwrap();
    let check = |arena: &Arena| {
        let view = View3D::of(arena.get_by_id(layer).unwrap());
        let buffers = three::buffers_of(arena, layer, &view, [128, 128]).unwrap();
        let fresh = three::draw(&buffers, &view).unwrap();
        assert!(fresh.bytes() == doc::raster(arena, layer).unwrap().bytes());
        assert!(
            fresh
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] == 0 && p[2] == 0 && p[1] > 80)
                .count()
                > 30
        );
        assert_eq!(
            center(doc::raster(arena, texture).unwrap()),
            [0, 255, 0, 255]
        );
    };
    check(&arena);
    let mut pose = Pose::of(arena.get_by_id(model).unwrap());
    pose.0[0][2] = 12.;
    figure::set_pose(&arena, layer, &pose, "Pose")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    check(&arena);
    let camera = View3D {
        yaw: 23.,
        ..View3D::of(arena.get_by_id(layer).unwrap())
    };
    three::set_view(&arena, layer, &camera, "Turn")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    check(&arena);
    let place = Placement {
        position: [0.04, 0., 0.],
        ..Placement::default()
    };
    three::set_placement(&arena, layer, &place, "Move")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    check(&arena);
}

#[test]
fn pressure_changes_the_size_and_opacity_is_laid_only_once() {
    let (arena, layer, _) = square(false);
    let covered = |pressure| {
        let mut copy = arena.clone();
        let stroke = Stroke::start(
            &copy,
            layer,
            0,
            Brush {
                opacity: 0.5,
                ..green()
            },
            Point {
                pos: [64., 64.],
                pressure,
            },
        )
        .unwrap();
        stroke
            .finish(&copy)
            .unwrap()
            .unwrap()
            .apply(&mut copy)
            .unwrap();
        let texture = texture_of(&copy, three::model_of(&copy, layer).unwrap(), 0).unwrap();
        let tile = doc::raster(&copy, texture).unwrap();
        let samples = tile.bytes().unwrap().as_chunks::<4>().0;
        assert!(samples.iter().all(|p| p[3] <= 128));
        samples.iter().filter(|p| p[3] > 64).count()
    };
    let thin = covered(0.1);
    let thick = covered(1.);
    assert!(
        thin > 0 && thick > thin * 3,
        "pressure areas {thin}, {thick}"
    );
}

#[test]
fn a_nearer_triangle_occludes_the_target_even_with_a_different_material() {
    let obj = b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nv -1 -1 0.5\nv 1 -1 0.5\nv 0 1 0.5\n\
vt 0 0\nvt 1 0\nvt 0.5 1\nusemtl Back\nf 1/1 2/2 3/3\nusemtl Front\nf 4/1 5/2 6/3\n";
    let (mut arena, layer, model) = scene(import(obj.to_vec(), "Depth", "obj", &|_| None).unwrap());
    let before = snapshot(&arena);
    let back = Stroke::start(&arena, layer, 0, green(), point(64., 64.)).unwrap();
    assert!(back.finish(&arena).unwrap().is_none());
    assert!(snapshot(&arena) == before);
    let front = Stroke::start(&arena, layer, 1, green(), point(64., 64.)).unwrap();
    front
        .finish(&arena)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(texture_of(&arena, model, 0).is_none());
    assert!(texture_of(&arena, model, 1).is_some());
}

#[test]
fn a_stroke_over_two_uv_islands_never_connects_them_in_texture_space() {
    let obj = b"v -1 -1 0\nv 0 -1 0\nv 1 -1 0\nv -1 1 0\nv 0 1 0\nv 1 1 0\n\
vt 0 0\nvt 0.25 0\nvt 0.25 1\nvt 0 1\nvt 0.75 0\nvt 1 0\nvt 1 1\nvt 0.75 1\n\
f 1/1 2/2 5/3 4/4\nf 2/5 3/6 6/7 5/8\n";
    let (mut arena, layer, model) =
        scene(import(obj.to_vec(), "Islands", "obj", &|_| None).unwrap());
    let _ = paint(&mut arena, layer, green());
    let texture = texture_of(&arena, model, 0).unwrap();
    let tile = doc::raster(&arena, texture).unwrap();
    let mut sides = [false; 2];
    for (i, pixel) in tile.bytes().unwrap().as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] == 0 {
            continue;
        }
        let x = i % SIDE as usize;
        assert!(!(128..384).contains(&x), "paint in gap at {x}");
        sides[usize::from(x >= 384)] = true;
    }
    assert_eq!(sides, [true; 2]);
}

#[test]
fn missed_cancelled_stale_and_over_budget_strokes_never_change_the_arena() {
    let (mut arena, layer, model) = square(false);
    let before = snapshot(&arena);
    let miss = Stroke::start(&arena, layer, 0, green(), point(-40., -40.)).unwrap();
    assert!(miss.finish(&arena).unwrap().is_none());
    let mut huge = Stroke::start(&arena, layer, 0, green(), point(64., 64.)).unwrap();
    huge.push(point(800_000., 64.));
    assert!(huge.finish(&arena).is_err());
    drop(Stroke::start(&arena, layer, 0, green(), point(64., 64.)).unwrap());
    assert!(snapshot(&arena) == before);
    let stale = Stroke::start(&arena, layer, 0, green(), point(64., 64.)).unwrap();
    arena
        .get_by_id_mut(model)
        .unwrap()
        .properties_mut()
        .set(COLORS, false);
    assert!(stale.finish(&arena).is_err());
    assert!(!has_paint(&arena, model));
    assert!(Stroke::start(&arena, layer, 0, green(), point(64., 64.)).is_none());
}
