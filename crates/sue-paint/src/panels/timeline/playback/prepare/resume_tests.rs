//! Playback through the real staging and clock paths without a window.

use super::*;
use crate::{canvas::with_test_layers, doc};
use sue_core::{Rate, Time};

fn shot(work: impl FnOnce(&mut SuePaint, &mut AppletContext<'_>, &egui::Context, EntityId)) {
    with_test_layers(
        vec![([41, 71, 218, 255].repeat(80 * 40), false)],
        |paint, cx, ids| {
            let pic = paint.picture().unwrap();
            let make = anim::setup::create_timeline(
                &cx.world.arena,
                pic,
                60,
                12,
                &anim::setup::Settings::named("Run"),
            );
            assert!(SuePaint::apply(cx, make));
            for (at, opacity) in [(0, 1.), (6, 0.25)] {
                let edit = anim::motion::key(
                    &cx.world.arena,
                    ids[0],
                    Time::from_frames(at, Rate::FPS_60),
                    &[(anim::motion::OPACITY, opacity)],
                    anim::motion::Ease::Hold,
                );
                assert!(SuePaint::apply(cx, edit));
            }
            let playback = anim::setup::Playback {
                render_first: true,
                ..Default::default()
            };
            assert!(SuePaint::apply(cx, playback.apply(pic)));
            paint.timeline_on = true;
            paint.anim_ui.preview_3d = world::Preview::Full;
            paint.go_to_frame(&cx.world.arena, 2);
            let ctx = egui::Context::default();
            paint.animate(cx, &ctx, None);
            work(paint, cx, &ctx, ids[0]);
        },
    );
}

// Finish the last render slice, leaving the requested repaint pending.
fn rendered(paint: &mut SuePaint, cx: &mut AppletContext<'_>, ctx: &egui::Context) {
    paint.toggle_playback(cx);
    for _ in 0..64 {
        cx.view.now += Duration::from_millis(35);
        paint.animate(cx, ctx, None);
        assert_eq!(paint.doc().unwrap().frame, 2);
        if matches!(
            paint.anim_ui.buffer.as_ref().unwrap().stage,
            Stage::Starting
        ) {
            assert_eq!(paint.preparing_frames(), Some((12, 12)));
            assert!(paint.anim_ui.clock.is_none());
            return;
        }
    }
    panic!("did not finish the shot");
}

fn start(paint: &mut SuePaint, cx: &mut AppletContext<'_>, ctx: &egui::Context) {
    rendered(paint, cx, ctx);
    // More than a lap between the final expensive slice and presentation.
    cx.view.now += Duration::from_millis(295);
    paint.animate(cx, ctx, None);
    assert_eq!(paint.preparing_frames(), None);
    assert_eq!(paint.doc().unwrap().playing, Some((cx.view.now, 2)));
    assert_eq!(paint.anim_ui.clock, Some((cx.view.now, 2)));
    assert_eq!(paint.doc().unwrap().frame, 2);
    assert!(paint.show_buffered_frame(paint.active, &cx.world.arena));
}

fn pause(paint: &mut SuePaint, cx: &AppletContext<'_>) -> std::sync::Weak<PreparedFrame> {
    let frame = Arc::downgrade(&paint.anim_ui.buffer.as_ref().unwrap().frames[0]);
    paint.toggle_playback(cx);
    assert!(paint.doc().unwrap().playing.is_none());
    assert!(paint.buffered_step().is_none());
    assert!(!paint.show_buffered_frame(paint.active, &cx.world.arena));
    assert!(frame.upgrade().is_some());
    frame
}

#[test]
fn a_late_callback_can_cross_the_cached_prefix_and_wrap_without_drift() {
    shot(|paint, cx, ctx, layer| {
        paint.looping = true;
        start(paint, cx, ctx);
        let first = paint.doc().unwrap().compositor.display().0.to_vec();
        let buf = paint.anim_ui.buffer.as_mut().unwrap();
        assert_eq!(buf.range, (0, 11));
        buf.frames.truncate(5);
        let started = cx.view.now;
        for (ms, expected, cached) in [
            (103, 8, false),
            (201, 2, true),
            (502, 8, false),
            (803, 2, true),
        ] {
            cx.view.now = started + Duration::from_millis(ms);
            paint.animate(cx, ctx, None);
            assert_eq!(paint.doc().unwrap().frame, expected);
            assert_eq!(paint.buffered_step().is_some(), cached);
            paint.bring_screen(paint.active, None, cx);
            let pixels = paint.doc().unwrap().compositor.display().0;
            assert_eq!(pixels == first.as_slice(), cached);
            assert!(paint.anim_ui.buffer.is_some());
        }
        assert!(SuePaint::apply(cx, doc::set(layer, "test.note", true)));
        assert!(!paint.show_buffered_frame(paint.active, &cx.world.arena));
        assert!(paint.anim_ui.buffer.is_none());
    });
}

#[test]
fn pause_resumes_at_the_playhead_without_rebuilding_or_advancing_the_clock() {
    shot(|paint, cx, ctx, _| {
        start(paint, cx, ctx);
        let before = paint.doc().unwrap().compositor.display().0.to_vec();
        cx.view.now += Duration::from_millis(17);
        paint.animate(cx, ctx, None);
        assert_eq!(paint.doc().unwrap().frame, 3);
        cx.view.now += Duration::from_millis(50);
        paint.animate(cx, ctx, None);
        assert_eq!(paint.doc().unwrap().frame, 6);
        assert!(paint.show_buffered_frame(paint.active, &cx.world.arena));
        assert_ne!(paint.doc().unwrap().compositor.display().0, before);
        let first = pause(paint, cx);
        cx.view.now += Duration::from_secs(2);
        paint.animate(cx, ctx, None);
        paint.toggle_playback(cx);
        assert!(paint.preparing_frames().is_none());
        assert_eq!(paint.doc().unwrap().playing, Some((cx.view.now, 6)));
        paint.animate(cx, ctx, None);
        assert_eq!(paint.doc().unwrap().frame, 6);
        assert!(paint.show_buffered_frame(paint.active, &cx.world.arena));
        assert!(Arc::ptr_eq(
            &first.upgrade().unwrap(),
            &paint.anim_ui.buffer.as_ref().unwrap().frames[0]
        ));
        cx.view.now += Duration::from_millis(100);
        paint.animate(cx, ctx, None);
        assert_eq!(paint.doc().unwrap().frame, 0);
        assert!(paint.show_buffered_frame(paint.active, &cx.world.arena));
        assert_eq!(paint.doc().unwrap().compositor.display().0, before);
    });
}

#[test]
fn edit_and_undo_before_the_next_repaint_cannot_resume_an_old_session() {
    shot(|paint, cx, ctx, layer| {
        start(paint, cx, ctx);
        let old = pause(paint, cx);
        assert!(SuePaint::apply(
            cx,
            doc::set(layer, sue_model::picture::X, 8_i64)
        ));
        assert!(cx.undo(false).unwrap());
        paint.toggle_playback(cx);
        assert_eq!(paint.preparing_frames(), Some((0, 12)));
        assert!(old.upgrade().is_none());
        paint.toggle_playback(cx);
        assert!(paint.anim_ui.buffer.is_none());
        start(paint, cx, ctx);
        // Edits can also arrive between animate and bring_screen.
        assert!(cx.undo(true).unwrap());
        assert!(!paint.show_buffered_frame(paint.active, &cx.world.arena));
        assert!(paint.anim_ui.buffer.is_none());
    });
}

fn invalidates(change: impl FnOnce(&mut SuePaint, &mut AppletContext<'_>, EntityId)) {
    shot(|paint, cx, ctx, layer| {
        start(paint, cx, ctx);
        let old = pause(paint, cx);
        change(paint, cx, layer);
        paint.animate(cx, ctx, None);
        assert!(paint.anim_ui.buffer.is_none());
        assert!(old.upgrade().is_none());
    });
}

#[test]
fn paused_pixels_are_released_on_edits_scrubbing_or_playback_changes() {
    invalidates(|_, cx, layer| {
        assert!(SuePaint::apply(
            cx,
            doc::set(layer, sue_model::picture::Y, 4_i64)
        ))
    });
    invalidates(|paint, cx, _| paint.go_to_frame(&cx.world.arena, 4));
    invalidates(|paint, cx, _| {
        let pic = paint.picture().unwrap();
        let mut settings = anim::setup::Settings::of(&cx.world.arena, pic);
        settings.end = Some(8);
        assert!(SuePaint::apply(cx, settings.apply(pic)));
    });
    invalidates(|paint, cx, _| {
        assert!(SuePaint::apply(
            cx,
            anim::setup::Playback::default().apply(paint.picture().unwrap())
        ));
    });
    invalidates(|paint, _, _| paint.anim_ui.preview_3d = world::Preview::Half);
    invalidates(|_, cx, _| {
        let key = crate::commands::PALETTE_ON_CANVAS;
        let on = cx.rice().get_bool(key).unwrap_or(false);
        cx.world
            .rice
            .register_all(&SuePaint::asset_declarations())
            .unwrap();
        cx.world
            .rice
            .set(key, sue_rice::RiceValue::Bool(!on))
            .unwrap();
    });
    if !cfg!(target_arch = "wasm32") {
        invalidates(|_, cx, _| cx.view.form_factor = FormFactor::Mobile);
    }
}

#[test]
fn switching_documents_or_reopening_the_same_picture_drops_paused_frames() {
    for same in [false, true] {
        invalidates(|paint, _, _| {
            let id = if same {
                paint.picture().unwrap()
            } else {
                EntityId::new()
            };
            let mut other = crate::studio::Doc::new(id);
            other.frame = paint.doc().unwrap().frame;
            paint.docs.push(other);
            paint.switch_canvas(paint.docs.len() - 1);
        });
    }
}

#[test]
fn cancelling_after_the_last_slice_does_not_leave_a_resumable_prefix() {
    shot(|paint, cx, ctx, _| {
        rendered(paint, cx, ctx);
        paint.toggle_playback(cx);
        assert!(paint.anim_ui.buffer.is_none());
        assert!(paint.doc().unwrap().playing.is_none());
        paint.toggle_playback(cx);
        assert_eq!(paint.preparing_frames(), Some((0, 12)));
    });
}

#[test]
fn resumed_pixels_still_require_the_exact_compositor_view() {
    shot(|paint, cx, ctx, layer| {
        start(paint, cx, ctx);
        let old = pause(paint, cx);
        paint.toggle_playback(cx);
        paint.animate(cx, ctx, Some((layer, sue_model::BlendMode::Screen)));
        assert!(!paint.show_buffered_frame(paint.active, &cx.world.arena));
        assert!(old.upgrade().is_none());
    });
}

#[test]
fn a_replaced_transport_or_an_edit_during_rendering_discards_the_buffer() {
    shot(|paint, cx, ctx, layer| {
        paint.toggle_playback(cx);
        paint.animate(cx, ctx, None);
        assert!(paint.preparing_frames().is_some());
        assert!(SuePaint::apply(
            cx,
            doc::set(layer, sue_model::picture::X, 3_i64)
        ));
        cx.view.now += Duration::from_millis(135);
        paint.animate(cx, ctx, None);
        assert!(paint.anim_ui.buffer.is_none());
        assert_eq!(paint.doc().unwrap().playing, Some((cx.view.now, 2)));
        paint.toggle_playback(cx);
        start(paint, cx, ctx);
        cx.view.now += Duration::from_millis(52);
        paint.doc_mut().unwrap().playing = Some((cx.view.now, 7));
        paint.animate(cx, ctx, None);
        assert!(paint.anim_ui.buffer.is_none());
        assert_eq!(paint.doc().unwrap().frame, 7);
    });
}
