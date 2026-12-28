use super::tests::{dot, picture};
use super::*;
use crate::composite::{LiveStroke, RenderOptions, gpu::GpuCompositor, gpu_tests, render};
use crate::doc;
use std::time::Duration;
use sue_platform::CanvasGpu;

fn drawing(width: u32, height: u32) -> (Arena, EntityId, Compositor) {
    let mut arena = Arena::new();
    let (id, layer) = picture(&mut arena, width, height);
    let bytes = doc::raster_mut(&mut arena, layer)
        .unwrap()
        .bytes_mut()
        .unwrap();
    let mut seed = 171_u32;
    for pixel in bytes.as_chunks_mut::<4>().0 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *pixel = seed.to_le_bytes();
    }
    let mut source = Compositor::new(id);
    source.sync(&arena);
    (arena, layer, source)
}

// Independent reference from finished, opaque screen pixels. Visit every
// output pixel, including the duplicates along a short edge.
fn check_boxes(source: &Compositor, screen: &Compositor, step: u32) {
    let [width, height] = source.size;
    assert_eq!(screen.display().1, source.size);
    for y in (0..height).step_by(step as usize) {
        for x in (0..width).step_by(step as usize) {
            let right = width.min(x + step);
            let bottom = height.min(y + step);
            let n = (right - x) * (bottom - y);
            let mut sum = [0; 4];
            for v in y..bottom {
                for u in x..right {
                    for (channel, value) in sum.iter_mut().zip(source.pixel(u, v).unwrap()) {
                        *channel += u32::from(value);
                    }
                }
            }
            let expected = sum.map(|total| ((total + n / 2) / n) as u8);
            for v in y..bottom {
                for u in x..right {
                    assert_eq!(screen.pixel(u, v), Some(expected), "{u}, {v} at 1/{step}");
                }
            }
        }
    }
}

#[test]
fn odd_edges_and_strip_boundaries_only_store_reduced_samples() {
    for [w, h] in [[1, 1], [1, 7], [7, 1], [3, 2], [2049, 9], [4103, 11]] {
        let (arena, _, source) = drawing(w, h);
        let mut screen = Compositor::new(source.picture);
        for step in [2, 4] {
            let (frame, cost) = source.prepare_preview(None, usize::MAX, step).unwrap();
            let row = w.div_ceil(step) as usize * 4;
            let rows = h.div_ceil(step) as usize;
            assert_eq!(frame.strips.len(), row.div_ceil(STRIP) * rows);
            assert!(frame.state.hashes().is_empty());
            let bytes: usize = frame.strips.iter().map(|s| s.bytes.len()).sum();
            assert!(bytes <= row * rows);
            assert!(source.prepare_preview(None, cost - 1, step).is_none());
            assert_eq!(source.prepare_preview(None, cost, step).unwrap().1, cost);
            assert!(screen.show_prepared(&arena, &frame));
            check_boxes(&source, &screen, step);
        }
    }
}

#[test]
fn partial_alpha_weights_color_and_ignores_clear_rgb() {
    let input = [255, 0, 0, 255, 0, 255, 0, 0, 0, 0, 255, 128, 0, 255, 0, 0];
    let mut out = [0; STRIP];
    for reduced in [
        proxy::reduce::<2>(&input, 8, 0, &mut out).to_vec(),
        proxy::reduce::<4>(&input, 8, 0, &mut out).to_vec(),
    ] {
        assert_eq!(reduced, [170, 0, 85, 96]);
    }
    assert_eq!(proxy::reduce::<4>(&input[4..8], 4, 0, &mut out), &[0; 4]);
}

#[test]
fn exact_and_proxy_holds_share_only_their_own_resolution() {
    let (arena, _, source) = drawing(131, 73);
    let mut screen = Compositor::new(source.picture);
    for invalid in [0, 3, 8, u32::MAX] {
        assert!(source.prepare_preview(None, usize::MAX, invalid).is_none());
    }
    let (full, full_cost) = source.prepare_frame(None, usize::MAX).unwrap();
    let (same, charge) = source.prepare_preview(Some(&full), usize::MAX, 1).unwrap();
    assert_eq!(charge, size_of::<PreparedFrame>());
    assert!(Arc::ptr_eq(&full.strips, &same.strips));
    assert!(screen.show_prepared(&arena, &full));
    let exact_content = screen.content_version();
    let mut previous = full;
    for scale in [2, 4, 2, 1] {
        let (frame, cost) = source
            .prepare_preview(Some(&previous), usize::MAX, scale)
            .unwrap();
        assert!(!Arc::ptr_eq(&previous.strips, &frame.strips));
        let (held, charge) = source
            .prepare_preview(Some(&frame), size_of::<PreparedFrame>(), scale)
            .unwrap();
        assert_eq!(charge, size_of::<PreparedFrame>());
        assert!(Arc::ptr_eq(&held.strips, &frame.strips));
        assert!(Arc::ptr_eq(&held.state, &frame.state));
        assert!(screen.show_prepared(&arena, &frame));
        let version = screen.display().2;
        assert!(screen.show_prepared(&arena, &held));
        assert_eq!(screen.display().2, version);
        assert_eq!(screen.showing_preview(), scale != 1);
        assert_eq!(screen.content_version(), exact_content);
        if scale == 1 {
            assert_eq!(cost, full_cost);
            assert_eq!(source.display().0, screen.display().0);
            assert!(!screen.sync(&arena));
        } else {
            assert!(cost < full_cost / 2);
            assert!(screen.prepare_frame(None, usize::MAX).is_none());
            assert!(screen.prepare_preview(None, usize::MAX, scale).is_none());
            check_boxes(&source, &screen, scale);
        }
        previous = held;
    }
}

#[test]
fn repeated_pauses_restore_detail_without_recording_another_timelapse_frame() {
    let (arena, _, source) = drawing(133, 71);
    let mut screen = Compositor::new(source.picture);
    screen.set_tile_memory(0);
    screen.small_change = 0;
    screen.sync(&arena);
    let recorded = screen.content_version();
    for scale in [2, 4, 2] {
        let (frame, _) = source.prepare_preview(None, usize::MAX, scale).unwrap();
        assert!(screen.show_prepared(&arena, &frame));
        let shown = screen.display().2;
        assert!(screen.show_prepared(&arena, &frame));
        assert_eq!(screen.display().2, shown);
        drop(frame);
        if scale == 2 {
            assert!(screen.sync(&arena));
        } else {
            assert!(screen.sync_within(&arena, [0, 0, 9, 7], 4, Duration::ZERO));
        }
        assert!(!screen.showing_preview());
        assert_eq!(screen.display().0, source.display().0);
        assert_ne!(screen.display().2, shown);
        assert_eq!(screen.content_version(), recorded);
        assert!(!screen.sync(&arena));
    }
}

#[test]
fn the_restored_drawing_is_compared_to_the_last_full_screen() {
    let (arena, layer, source) = drawing(131, 67);
    let mut hidden = Compositor::new(source.picture);
    hidden.set_view(Some(FrameView::default().hiding([layer])));
    hidden.sync(&arena);
    let (blank, _) = hidden.prepare_preview(None, usize::MAX, 4).unwrap();
    let mut screen = Compositor::new(source.picture);
    screen.sync(&arena);
    let original = screen.content_version();

    // The view can change both on entry and exit, as with an onion skin.
    screen.set_view(hidden.view().cloned());
    assert!(screen.show_prepared(&arena, &blank));
    screen.set_view(None);
    assert!(screen.sync(&arena));
    assert_eq!(screen.display().0, source.display().0);
    assert_eq!(screen.content_version(), original);

    // A different cel on pause must count, even if the proxy is already
    // pixel-identical to the new full checkerboard.
    screen.set_view(hidden.view().cloned());
    assert!(screen.show_prepared(&arena, &blank));
    assert!(screen.sync(&arena));
    assert_eq!(screen.display().0, hidden.display().0);
    assert_ne!(screen.content_version(), original);
    let paused = screen.content_version();
    let (proxy, _) = source.prepare_preview(None, usize::MAX, 2).unwrap();
    let (exact, _) = source.prepare_frame(None, usize::MAX).unwrap();
    screen.set_view(None);
    assert!(screen.show_prepared(&arena, &proxy));
    assert!(screen.show_prepared(&arena, &exact));
    assert_ne!(screen.content_version(), paused);
}

#[test]
fn cold_and_edited_screens_cannot_suppress_a_content_change() {
    use sue_core::ReversibleTransaction;
    let (mut arena, layer, source) = drawing(133, 69);
    let (frame, _) = source.prepare_preview(None, usize::MAX, 4).unwrap();
    let mut screen = Compositor::new(source.picture);
    let cold = screen.content_version();
    assert!(screen.show_prepared(&arena, &frame));
    assert!(screen.sync(&arena));
    assert_ne!(screen.content_version(), cold);
    let recorded = screen.content_version();
    assert!(screen.show_prepared(&arena, &frame));
    // This edit changes the document revision while leaving all visible
    // tile hashes alone.
    doc::set(layer, "test.note", true)
        .apply(&mut arena)
        .unwrap();
    assert!(screen.sync(&arena));
    assert_eq!(screen.display().0, source.display().0);
    assert_ne!(screen.content_version(), recorded);
}

#[test]
fn reverse_and_loop_then_restore_all_tiles_even_with_a_zero_budget() {
    let (arena, layer, mut source) = drawing(139, 71);
    let mut frames = Vec::new();
    for dx in [0., 3., 9., -2.] {
        let mut view = FrameView::default();
        view.moves.push((layer, [1., 0., 0., 1., dx, 0.]));
        source.set_view(Some(view));
        source.sync(&arena);
        frames.push(
            source
                .prepare_preview(frames.last(), usize::MAX, 4)
                .unwrap()
                .0,
        );
    }
    let mut screen = Compositor::new(source.picture);
    screen.small_change = 0;
    screen.sync(&arena);
    for i in [3, 1, 2, 1, 0, 3, 0] {
        let frame = &frames[i];
        screen.set_view(frame.state.view.clone());
        assert!(screen.show_prepared(&arena, frame));
        source.set_view(frame.state.view.clone());
        source.sync(&arena);
        check_boxes(&source, &screen, 4);
    }
    let preview = screen.display().2;
    assert!(screen.sync_within(&arena, [0, 0, 32, 33], 4, Duration::ZERO));
    assert!(!screen.showing_preview());
    assert!(!screen.settling());
    assert_eq!(screen.display().0, source.display().0);
    assert_ne!(screen.display().2, preview);
    assert!(screen.prepare_frame(None, usize::MAX).is_some());
    assert!(!screen.sync(&arena));
}

#[test]
fn pause_pick_export_and_partial_edit_never_adopt_playback_pixels() {
    let (mut arena, layer, mut source) = drawing(133, 69);
    let mut screen = Compositor::new(source.picture);
    screen.sync(&arena);
    let (frame, _) = source.prepare_preview(None, usize::MAX, 2).unwrap();
    let export = || {
        render(
            &arena,
            source.picture,
            [0, 0, 133, 69],
            RenderOptions::default(),
        )
    };
    let saved = export();
    assert!(screen.show_prepared(&arena, &frame));
    assert_ne!(screen.display().0, source.display().0);
    assert_eq!(screen.screen_pixel(&arena, 0, 0), source.pixel(0, 0));
    assert_eq!(export(), saved);
    assert!(screen.sync(&arena));
    assert_eq!(screen.display().0, source.display().0);
    assert!(!screen.showing_preview());

    let recorded = screen.content_version();
    assert!(screen.show_prepared(&arena, &frame));
    dot(&mut arena, layer, 132, 68);
    assert!(!screen.show_prepared(&arena, &frame));
    screen.refresh(&arena, [132, 68, 133, 69]);
    source.sync(&arena);
    assert!(!screen.showing_preview());
    assert_ne!(screen.content_version(), recorded);
    assert_eq!(screen.display().0, source.display().0);
    let (next, _) = source.prepare_preview(Some(&frame), usize::MAX, 2).unwrap();
    assert!(Arc::ptr_eq(&frame.strips[0].bytes, &next.strips[0].bytes));
    assert!(screen.show_prepared(&arena, &next));
    check_boxes(&source, &screen, 2);
}

#[derive(Debug)]
struct Dab(EntityId);

impl LiveStroke for Dab {
    fn layer(&self) -> EntityId {
        self.0
    }
    fn bounds(&self) -> Option<[i64; 4]> {
        Some([0, 0, 1, 1])
    }
    fn over(&self, x: i64, y: i64, under: [f32; 4]) -> [f32; 4] {
        if (x, y) == (0, 0) {
            [1., 0., 0., 1.]
        } else {
            under
        }
    }
}

#[test]
fn a_stroke_before_the_pause_redraw_restores_the_other_tiles() {
    let (arena, layer, source) = drawing(130, 73);
    let (frame, _) = source.prepare_preview(None, usize::MAX, 4).unwrap();
    let mut screen = Compositor::new(source.picture);
    screen.sync(&arena);
    let recorded = screen.content_version();
    assert!(screen.show_prepared(&arena, &frame));
    screen.set_live(&arena, Some(Arc::new(Dab(layer))));
    assert!(!screen.showing_preview());
    assert_ne!(screen.content_version(), recorded);
    assert!(!screen.show_prepared(&arena, &frame));
    assert_eq!(screen.pixel(0, 0), Some([255, 0, 0, 255]));
    assert_eq!(&screen.display().0[4..], &source.display().0[4..]);
}

#[test]
fn gpu_handoff_and_return_rebuild_from_the_view_with_or_without_an_overlay() {
    let (arena, layer, mut source) = drawing(73, 69);
    let mut screen = Compositor::new(source.picture);
    let mut overlay = FrameView::default();
    overlay.opacities.push((layer, 0.5));
    gpu_tests::with_own_canvas(|gpu| {
        let mut device = GpuCompositor::shown(1);
        for view in [None, Some(overlay), None] {
            source.set_view(view.clone());
            source.sync(&arena);
            let (frame, _) = source.prepare_preview(None, usize::MAX, 4).unwrap();
            screen.set_view(view);
            assert!(screen.show_prepared(&arena, &frame));
            device.render_screen(gpu, &arena, &mut screen).unwrap();
            assert!(screen.is_parked());
            let pixels = gpu.read(1, [0, 0, 73, 69]).unwrap();
            assert_eq!(gpu_tests::differences(&pixels, source.display().0).1, 0);
            assert!(screen.show_prepared(&arena, &frame));
            assert!(!screen.is_parked());
            check_boxes(&source, &screen, 4);
            device.render_screen(gpu, &arena, &mut screen).unwrap();
            screen.unpark();
            assert!(screen.sync(&arena));
            assert!(!screen.showing_preview());
            assert_eq!(screen.display().0, source.display().0);
        }
        device.release(gpu);
    });
}
