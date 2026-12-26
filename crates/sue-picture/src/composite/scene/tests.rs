use super::*;
use crate::anim::{self, motion, setup};
use crate::composite::{self, Compositor, gpu::GpuCompositor, gpu_tests};
use crate::doc;
use sue_core::{Entity, Rate, ReversibleTransaction, Time};
use sue_platform::CanvasGpu;

const SIZE: [u32; 2] = [160, 96];
const RECT: [u32; 4] = [0, 0, SIZE[0], SIZE[1]];

fn scene() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let model = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
    let (mut insert, layer) = three::new_layer(&arena, picture, None, "Cube", model).unwrap();
    insert.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, picture, 12, 24, &setup::Settings::named("Camera"))
        .apply(&mut arena)
        .unwrap();
    let start = View3D::of(arena.get_by_id(layer).unwrap());
    let end = View3D {
        yaw: 85.0,
        pitch: -15.0,
        pan: [1.0, 0.25],
        distance: 4.0,
        fov: 50.0,
        ..start
    };
    for (frame, camera) in [(0, start), (12, end)] {
        let time = Time::from_frames(frame, Rate::new(12, 1));
        motion::key_camera(&arena, layer, time, &camera, motion::Ease::Linear)
            .apply(&mut arena)
            .unwrap();
    }
    (arena, picture, layer)
}

fn frame(arena: &Arena, picture: EntityId, frame: u32) -> FrameView {
    // The 2D camera switch must not turn off an animated 3D model.
    anim::frame_view(arena, picture, frame, None, Some(false)).unwrap()
}

#[test]
fn a_camera_move_changes_a_held_cel_on_canvas_in_previews_and_in_exports() {
    let (arena, picture, layer) = scene();
    let view = |number| frame(&arena, picture, number);
    let still = view(0);
    let middle = view(6);
    let end = view(12);
    assert_ne!(still, middle);
    assert_ne!(middle, end);
    assert_eq!(end, view(17));
    assert_eq!(middle.view_3d(layer).unwrap().yaw, 60.0);
    let before = arena.revision();
    let options = RenderOptions::default();
    let mut screen = Compositor::new(picture);
    for current in [&still, &middle, &end, &middle, &still] {
        let camera = current.view_3d(layer).unwrap();
        let mut reference = arena.clone();
        three::set_view(&reference, layer, &camera, "Reference")
            .unwrap()
            .apply(&mut reference)
            .unwrap();
        let expected = composite::flatten(&reference, picture, options).unwrap();
        let pixels = expected.bytes().unwrap();
        let export = composite::flatten_view(&arena, picture, options, Some(current)).unwrap();
        let (preview, _) = composite::preview_frame(&arena, picture, SIZE, current, None).unwrap();
        assert!(export.bytes().unwrap() == pixels);
        assert!(preview == pixels);
        screen.set_view(Some(current.clone()));
        assert!(screen.sync(&arena));
        assert!(screen.display().0 == pixels);
        assert!(!screen.sync(&arena));
        assert_eq!(screen.camera_rasters.0.is_empty(), *current == still);
    }
    assert_eq!(arena.revision(), before);
}

#[test]
fn camera_rasters_follow_model_edits_reuse_holds_and_drop_hidden_layers() {
    let (mut arena, picture, layer) = scene();
    let mut current = frame(&arena, picture, 6);
    let mut screen = Compositor::new(picture);
    screen.set_view(Some(current.clone()));
    assert!(screen.sync(&arena));
    let stamp = |screen: &Compositor| screen.camera_rasters.0[&layer].pixels.tile_revisions()[0];
    let first = stamp(&screen);
    current.opacities.push((layer, 0.5));
    screen.set_view(Some(current.clone()));
    assert!(screen.sync(&arena));
    assert_eq!(stamp(&screen), first);
    let model = three::model_of(&arena, layer).unwrap();
    sue_core::txn::SetProperty::new(model, three::OBJECT_X, 0.75)
        .apply(&mut arena)
        .unwrap();
    assert!(screen.artwork_changed(&arena));
    assert!(screen.sync(&arena));
    assert_ne!(stamp(&screen), first);
    let rendered = composite::render_view(
        &arena,
        picture,
        RECT,
        RenderOptions::default(),
        Some(&current),
    );
    assert!(screen.display().0 == rendered);
    screen.set_view(Some(current.hiding([layer])));
    assert!(screen.sync(&arena));
    assert!(screen.camera_rasters.0.is_empty());
}

#[test]
fn two_models_in_an_isolated_folder_use_independent_cameras() {
    let (mut arena, picture, first) = scene();
    let (mut group, folder) = doc::new_folder(&arena, picture, Some(first), true);
    group.apply(&mut arena).unwrap();
    doc::set(folder, sue_model::picture::BLEND, "normal")
        .apply(&mut arena)
        .unwrap();
    let model = Entity::empty("Ball", sue_model::class::MODEL).with_ext(three::shape(1));
    let (mut insert, second) =
        three::new_layer(&arena, picture, Some(folder), "Ball", model).unwrap();
    insert.apply(&mut arena).unwrap();
    let camera = View3D {
        pan: [-1., 0.],
        ..View3D::default()
    };
    motion::key_camera(&arena, second, Time::ZERO, &camera, motion::Ease::Hold)
        .apply(&mut arena)
        .unwrap();
    let current = frame(&arena, picture, 6);
    assert_eq!(current.views_3d.len(), 2);
    assert_eq!(current.view_3d(second), Some(camera));
    let mut screen = Compositor::new(picture);
    screen.set_view(Some(current.clone()));
    assert!(screen.sync(&arena));
    assert_eq!(screen.camera_rasters.0.len(), 2);
    for (layer, camera) in current.views_3d {
        three::set_view(&arena, layer, &camera, "Reference")
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    let expected = composite::render(&arena, picture, RECT, RenderOptions::default());
    assert!(screen.display().0 == expected);
}

#[test]
fn a_quick_camera_override_is_expanded_before_layer_motion() {
    let (arena, picture, layer) = scene();
    let mut preview = frame(&arena, picture, 12);
    let camera = View3D {
        fast: true,
        shrink: 2,
        ..View3D::default()
    };
    preview.views_3d.push((layer, camera));
    preview.moves.push((layer, [1., 0., 0., 1., -12., 0.]));
    let buffers = three::buffers_of(&arena, layer, &camera, SIZE).unwrap();
    let quick = three::Quick::draw(&buffers, &camera, SIZE).unwrap();
    let mut pixels = vec![0; (SIZE[0] * SIZE[1] * 4) as usize];
    quick.put(&mut pixels, Some([0; 4])).unwrap();
    let options = RenderOptions {
        paper: false,
        drafts: true,
    };
    let drawn = composite::render_view(&arena, picture, RECT, options, Some(&preview));
    let stride = SIZE[0] as usize * 4;
    for (row, before) in drawn.chunks_exact(stride).zip(pixels.chunks_exact(stride)) {
        assert!(row[48..] == before[..stride - 48]);
    }
}

#[test]
fn gpu_camera_pages_change_only_when_the_camera_moves() {
    let (arena, picture, _) = scene();
    gpu_tests::with_own_canvas(|gpu| {
        let mut screen = GpuCompositor::new(1);
        let options = RenderOptions::default();
        for number in [0, 6, 12, 17, 0] {
            let current = frame(&arena, picture, number);
            let sent = screen.pages_sent();
            let changes = screen
                .render(gpu, &arena, picture, options, Some(&current))
                .unwrap();
            assert_eq!(changes.is_empty(), number == 17);
            assert_eq!(screen.pages_sent() == sent, number == 17);
            let expected = composite::render_view(&arena, picture, RECT, options, Some(&current));
            let pixels = gpu.read(1, RECT).unwrap();
            assert_eq!(gpu_tests::differences(&pixels, &expected).1, 0);
        }
        screen.release(gpu);
    });
}
