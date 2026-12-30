//! Compare a retained filtered raster with a new one, including what the
//! regular compositor does to it *after* the filter pass.

use super::*;
use crate::anim::{
    self,
    motion::{
        self,
        fx::{Draft, Kind},
    },
    setup,
};
use crate::composite::{self, Compositor, gpu::GpuCompositor, gpu_tests};
use crate::{doc, effects};
use sue_core::{Color, Rate, ReversibleTransaction, Time};
use sue_model::{BlendMode, picture};
use sue_platform::CanvasGpu;

const SMALL: [u32; 2] = [96, 64];
const RECT: [u32; 4] = [0, 0, SMALL[0], SMALL[1]];

fn shot([w, h]: [u32; 2]) -> (Arena, EntityId, EntityId, EntityId) {
    let (mut arena, page, mut history) = gpu_tests::picture(w, h, Some(Color::srgb8(20, 36, 64)));
    gpu_tests::noise(&mut arena, &mut history, page, 1, |x, _| x < w / 2);
    let ink = gpu_tests::noise(&mut arena, &mut history, page, 2, |x, y| {
        (w / 4..3 * w / 4).contains(&x) && (h / 4..3 * h / 4).contains(&y)
    });
    let (edit, folder) = doc::new_folder(&arena, page, Some(ink), true);
    history.apply(&mut arena, edit).unwrap();
    (arena, page, ink, folder)
}

fn effect(kind: Kind) -> Draft {
    let mut draft = Draft::default();
    draft.add(kind, Time::ZERO);
    draft
}

fn glow(id: EntityId) -> FrameView {
    let mut view = FrameView::default();
    view.preview_fx(id, effect(Kind::Glow).sample(Time::ZERO));
    view
}

fn retained(
    cache: &mut CameraRasters,
    arena: &Arena,
    page: EntityId,
    id: EntityId,
    view: &FrameView,
) -> (RasterTile2D, Vec<u8>) {
    let layers = cache.gather(arena, page, RenderOptions::default(), Some(view), None);
    let tile = layers
        .iter()
        .find_map(|layer| match &layer.source {
            Source::Raster { raster, .. } if layer.id == Some(id) && layer.filtered => {
                Some(raster.as_ref().clone())
            }
            _ => None,
        })
        .expect("filtered raster in the output stack");
    let [w, h] = picture::size(arena.get_by_id(page).unwrap()).unwrap();
    (tile, composite::view::render_layers(layers, [0, 0, w, h]))
}

// Holding the previous buffer rules out an allocator reusing its address.
fn shared(a: &RasterTile2D, b: &RasterTile2D) -> bool {
    std::ptr::eq(a.bytes().unwrap(), b.bytes().unwrap())
}

fn check_changes(id: EntityId, page: EntityId) -> impl FnMut(&Arena, &FrameView, bool) {
    let mut cache = CameraRasters::default();
    let mut previous = None;
    let mut screen = Compositor::new(page);
    move |arena, view, reused| {
        let (tile, pixels) = retained(&mut cache, arena, page, id, view);
        let fresh = composite::render_view(arena, page, RECT, RenderOptions::default(), Some(view));
        assert!(
            pixels == fresh,
            "retained output differs from a fresh render"
        );
        screen.set_view(Some(view.clone()));
        assert!(screen.sync(arena));
        assert!(screen.display().0 == fresh, "stale CPU display tile");
        if let Some((last, before)) = previous.take() {
            assert_eq!(shared(&last, &tile), reused);
            assert!(pixels != before, "the change must affect visible pixels");
        }
        previous = Some((tile, pixels));
    }
}

#[test]
fn glow_reuses_post_filter_changes_but_reads_the_source_mask_and_tone_density() {
    let (mut arena, page, ink, folder) = shot(SMALL);
    let mut view = glow(ink);
    let mut check = check_changes(ink, page);
    check(&arena, &view, false);
    view.opacities.push((ink, 0.42));
    check(&arena, &view, true);
    view.opacities.push((folder, 0.7));
    check(&arena, &view, true);
    view.blend_preview = Some((ink, BlendMode::Screen));
    check(&arena, &view, true);
    doc::set(ink, picture::CLIP, true)
        .apply(&mut arena)
        .unwrap();
    check(&arena, &view, true);
    doc::new_mask(&arena, folder, |_, y| if y < 32 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    check(&arena, &view, true);
    doc::new_mask(&arena, ink, |x, _| if x < 34 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    check(&arena, &view, false);
    // Reflect layer opacity feeds the stored opacity into the dot pattern.
    view.opacities.clear();
    view.blend_preview = None;
    doc::set(ink, effects::TONE, true)
        .apply(&mut arena)
        .unwrap();
    doc::set(ink, effects::TONE_REFLECT_OPACITY, true)
        .apply(&mut arena)
        .unwrap();
    check(&arena, &view, false);
    doc::set(ink, picture::OPACITY, 0.25)
        .apply(&mut arena)
        .unwrap();
    check(&arena, &view, false);
}

#[test]
fn folder_glow_reads_child_opacity_motion_and_effect_parameters() {
    let (mut arena, page, ink, folder) = shot(SMALL);
    let mut view = glow(folder);
    // A faded child keeps its own filtered pixels. Its parent still has
    // to read the new opacity when compositing the isolated group.
    view.preview_fx(ink, effect(Kind::Shadow).sample(Time::ZERO));
    let mut check = check_changes(folder, page);
    check(&arena, &view, false);
    view.opacities.push((folder, 0.55));
    check(&arena, &view, true);
    view.opacities.push((ink, 0.35));
    check(&arena, &view, false);
    view.moves.push((ink, [1., 0., 0., 1., 5., 1.]));
    check(&arena, &view, false);
    view.preview_fx(folder, effect(Kind::Blur).sample(Time::ZERO));
    check(&arena, &view, false);
    doc::raster_mut(&mut arena, ink)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .fill(0);
    check(&arena, &view, false);
}

#[test]
fn gpu_fade_recomposites_and_only_a_source_mask_edit_resends_the_glow() {
    let (mut arena, page, ink, _) = shot(SMALL);
    gpu_tests::with_own_canvas(|gpu| {
        let mut screen = GpuCompositor::new(1);
        let mut preview = Compositor::new(page);
        let options = RenderOptions::default();
        let mut sent = None;
        for opacity in [1., 0.35, 0.7, 1.] {
            let mut view = glow(ink);
            view.opacities.push((ink, opacity));
            preview.set_view(Some(view.clone()));
            let changes = screen.render_screen(gpu, &arena, &mut preview).unwrap();
            assert!(!changes.is_empty());
            if let Some(count) = sent {
                assert_eq!(screen.pages_sent(), count);
            }
            sent = Some(screen.pages_sent());
            let expected = composite::render_view(&arena, page, RECT, options, Some(&view));
            assert_eq!(
                gpu_tests::differences(&gpu.read(1, RECT).unwrap(), &expected).1,
                0
            );
        }
        doc::new_mask(&arena, ink, |x, _| if x < 34 { 1. } else { 0. })
            .unwrap()
            .0
            .apply(&mut arena)
            .unwrap();
        let changes = screen.render_screen(gpu, &arena, &mut preview).unwrap();
        assert!(!changes.is_empty());
        assert!(screen.pages_sent() > sent.unwrap());
        let expected = composite::render_view(&arena, page, RECT, options, preview.view());
        assert_eq!(
            gpu_tests::differences(&gpu.read(1, RECT).unwrap(), &expected).1,
            0
        );
        screen.release(gpu);
    });
}

#[test]
fn world_blend_preview_and_folder_masks_refresh_only_the_affected_camera() {
    let (mut arena, page, _) = gpu_tests::picture(SMALL[0], SMALL[1], None);
    let (mut create, camera) = three::world::create(&arena, page, None).unwrap();
    create.apply(&mut arena).unwrap();
    let plane = |arena: &mut Arena, camera, color| {
        let (mut add, id) = three::world::add_plane(arena, page, camera).unwrap();
        add.apply(arena).unwrap();
        doc::raster_mut(arena, id)
            .unwrap()
            .bytes_mut()
            .unwrap()
            .as_chunks_mut::<4>()
            .0
            .fill(color);
        id
    };
    plane(&mut arena, camera, [93, 86, 181, 255]);
    let art = plane(&mut arena, camera, [132, 76, 31, 162]);
    let (mut insert, folder) = doc::new_folder(&arena, page, Some(art), true);
    insert.apply(&mut arena).unwrap();
    let (mut attach, mask) = doc::new_mask(&arena, folder, |_, _| 0.75).unwrap();
    attach.apply(&mut arena).unwrap();
    let (mut create, other) = three::world::create(&arena, page, None).unwrap();
    create.apply(&mut arena).unwrap();
    plane(&mut arena, other, [12, 38, 7, 64]);

    let mut cache = CameraRasters::default();
    let mut frame = FrameView::default();
    let gather = |cache: &mut CameraRasters, arena: &Arena, frame: &FrameView| {
        let options = RenderOptions::default();
        let layers = cache.gather(arena, page, options, Some(frame), None);
        let pixels: Vec<u8> = composite::view::render_layers(layers, RECT);
        let fresh = composite::render_view(arena, page, RECT, options, Some(frame));
        assert!(pixels == fresh, "a retained shot has stale pixels");
        pixels
    };
    let original = gather(&mut cache, &arena, &frame);
    let retained = cache.0[&other].clone();
    let revision = arena.revision();
    frame.blend_preview = Some((art, BlendMode::Multiply));
    let preview = gather(&mut cache, &arena, &frame);
    assert!(original != preview);
    assert!(Arc::ptr_eq(&retained, &cache.0[&other]));
    frame.blend_preview = None;
    assert!(original == gather(&mut cache, &arena, &frame));
    assert_eq!(arena.revision(), revision);

    let mut commit = doc::set(art, picture::BLEND, BlendMode::Multiply.name());
    commit.apply(&mut arena).unwrap();
    assert!(preview == gather(&mut cache, &arena, &frame));
    commit.revert(&mut arena).unwrap();
    assert!(original == gather(&mut cache, &arena, &frame));
    doc::raster_mut(&mut arena, mask)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .fill(0);
    assert!(original != gather(&mut cache, &arena, &frame));
    assert!(Arc::ptr_eq(&retained, &cache.0[&other]));
}

#[test]
fn a_world_tone_follows_picture_dpi_and_undo_but_ignores_unrelated_metadata() {
    let (mut arena, page, _) =
        gpu_tests::picture(SMALL[0], SMALL[1], Some(Color::srgb8(255, 255, 255)));
    let (mut make, camera) = three::world::create(&arena, page, None).unwrap();
    make.apply(&mut arena).unwrap();
    let (mut add, plane) = three::world::add_plane(&arena, page, camera).unwrap();
    add.apply(&mut arena).unwrap();
    doc::raster_mut(&mut arena, plane)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .fill([120, 120, 120, 255]);
    doc::set(plane, effects::TONE, true)
        .apply(&mut arena)
        .unwrap();
    let mut screen = Compositor::new(page);
    assert!(screen.sync(&arena));
    let original = screen.camera_rasters.0[&camera].clone();
    let before = screen.display().0.to_vec();
    doc::set(page, "test.note", true).apply(&mut arena).unwrap();
    screen.sync(&arena);
    assert!(Arc::ptr_eq(&original, &screen.camera_rasters.0[&camera]));
    let mut dpi = doc::set(page, picture::DPI, 720.);
    dpi.apply(&mut arena).unwrap();
    assert!(screen.sync(&arena));
    assert!(screen.display().0 != before);
    let fresh = composite::render(&arena, page, RECT, RenderOptions::default());
    assert!(screen.display().0 == fresh);
    dpi.revert(&mut arena).unwrap();
    assert!(screen.sync(&arena));
    assert!(screen.display().0 == before);
}

#[test]
#[ignore = "manual timing of a held glow with 60 distinct keyed opacities"]
fn held_glow_speed() {
    use sue_core::clock::Instant;

    let (mut arena, page, ink, _) = shot([384, 216]);
    setup::create_timeline(&arena, page, 60, 60, &setup::Settings::named("Fade"))
        .apply(&mut arena)
        .unwrap();
    effect(Kind::Glow)
        .edit(&arena, page, ink, "Glow".into())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    for (frame, opacity) in [(0, 0.2), (59, 1.)] {
        let time = Time::from_frames(frame, Rate::new(60, 1));
        motion::key(
            &arena,
            ink,
            time,
            &[(motion::OPACITY, opacity)],
            motion::Ease::Linear,
        )
        .apply(&mut arena)
        .unwrap();
    }
    let mut cache = CameraRasters::default();
    let mut previous = None;
    let mut hits = 0;
    let (mut held_ms, mut fresh_ms) = (0., 0.);
    let mut previous_opacity = None;
    for frame in 0..60 {
        let view = anim::frame_view(&arena, page, frame, None, Some(false)).unwrap();
        let opacity = view.opacity_of(ink).unwrap();
        assert_ne!(previous_opacity.replace(opacity), Some(opacity));
        let start = Instant::now();
        let (tile, pixels) = retained(&mut cache, &arena, page, ink, &view);
        held_ms += start.elapsed().as_secs_f64() * 1000.;
        let start = Instant::now();
        let fresh = composite::render_view(
            &arena,
            page,
            [0, 0, 384, 216],
            RenderOptions::default(),
            Some(&view),
        );
        fresh_ms += start.elapsed().as_secs_f64() * 1000.;
        assert!(pixels == fresh, "frame {frame}");
        if previous.as_ref().is_some_and(|last| shared(last, &tile)) {
            hits += 1;
        }
        previous = Some(tile);
    }
    eprintln!(
        "Glow 384x216, {hits}/60 hits, retained {:.3} ms/frame, fresh {:.3} ms/frame",
        held_ms / 60.,
        fresh_ms / 60.
    );
    assert_eq!(hits, 59);
}
