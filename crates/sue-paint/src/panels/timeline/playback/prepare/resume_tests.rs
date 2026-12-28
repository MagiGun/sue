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
fn drawing_a_second_window_leaves_the_owner_playing_or_paused() {
    shot(|paint, cx, ctx, _| {
        paint.run("anim.playback.preview_quarter", cx);
        start(paint, cx, ctx);
        let owner = paint.active;
        let picture = paint.picture().unwrap();
        let other = paint.docs.len();
        paint.docs.push(crate::studio::Doc::new(picture));
        // Mirror with_doc, which temporarily makes a different view of
        // the same picture current for drawing.
        for paused in [false, true] {
            if paused {
                pause(paint, cx);
            }
            paint.switch_canvas(other);
            paint.bring_screen(other, None, cx);
            assert!(!paint.docs[other].compositor.showing_preview());
            paint.switch_canvas(owner);
            if paused {
                paint.toggle_playback(cx);
            }
            assert!(paint.show_buffered_frame(owner, &cx.world.arena));
        }
    });
}

#[test]
fn switching_tiles_restores_the_full_drawing_and_preserves_real_edits() {
    for edited in [false, true] {
        shot(|paint, cx, ctx, layer| {
            let (edit, other) = doc::create(&doc::NewPicture {
                width: 1,
                height: 1,
                ..Default::default()
            })
            .unwrap();
            assert!(SuePaint::apply(cx, edit));
            let dot = doc::rewrite(&cx.world.arena, layer, "Dot", |pixels, _, _| {
                pixels[0] = 255;
            })
            .unwrap()
            .unwrap();
            assert!(SuePaint::apply(cx, dot));
            paint.tiled = true;
            paint.run("anim.playback.preview_half", cx);
            let owner = paint.active;
            paint.bring_screen(owner, None, cx);
            let exact = paint.docs[owner].compositor.pixel(0, 0);
            start(paint, cx, ctx);
            let doc = &paint.docs[owner];
            assert_ne!(doc.compositor.pixel(0, 0), exact);
            paint.clean.insert(doc.picture, doc.compositor.display().2);
            if edited {
                assert!(SuePaint::apply(cx, doc::set(layer, "test.note", true)));
            }
            paint.activate(&cx.world.arena, other);
            ctx.run_ui(Default::default(), |ui| {
                paint.sync_canvas_frame(ui, cx, None);
            })
            .drop_without_applying_deltas();
            let doc = &paint.docs[owner];
            assert!(doc.playing.is_none());
            assert!(!doc.compositor.showing_preview());
            assert_eq!(doc.compositor.pixel(0, 0), exact);
            assert_eq!(paint.modified(owner), edited);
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

#[test]
fn choosing_a_prepared_size_is_undoable_and_pausing_restores_the_canvas() {
    use sue_wm::Facts;
    shot(|paint, cx, ctx, _| {
        let pic = paint.picture().unwrap();
        let mut opts = anim::setup::Playback::of(&cx.world.arena, pic);
        opts.render_first = false;
        assert!(SuePaint::apply(cx, opts.apply(pic)));
        let mut depth = cx.history.depth();
        for (divisor, command) in [
            (2, "anim.playback.preview_half"),
            (4, "anim.playback.preview_quarter"),
            (1, "anim.playback.preview_full"),
        ] {
            paint.run(command, cx);
            paint.run(command, cx);
            depth += 1;
            assert_eq!(cx.history.depth(), depth);
            let saved = anim::setup::Playback::of(&cx.world.arena, pic);
            assert!(saved.render_first);
            assert_eq!(saved.preview_divisor, divisor);
            assert_eq!(paint.state(command, &Facts::of(cx)).checked, Some(true));
            paint.go_to_frame(&cx.world.arena, 2);
            start(paint, cx, ctx);
            assert_eq!(
                paint.doc().unwrap().compositor.showing_preview(),
                divisor != 1
            );
            let expected = format!("{} x {}", 80 / divisor, 40 / divisor);
            assert!(paint.preview_details().unwrap().contains(&expected));
            pause(paint, cx);
            paint.animate(cx, ctx, None);
            paint.bring_screen(paint.active, None, cx);
            assert!(!paint.doc().unwrap().compositor.showing_preview());
            assert!(paint.preview_details().is_some());
        }
        assert!(cx.undo(false).unwrap());
        paint.animate(cx, ctx, None);
        assert_eq!(
            anim::setup::Playback::of(&cx.world.arena, pic).preview_divisor,
            4
        );
        assert!(paint.preview_details().is_none());
    });
}

#[test]
fn changing_playback_alone_marks_the_picture_for_save_but_reselecting_does_not() {
    shot(|paint, cx, _, _| {
        let pic = paint.picture().unwrap();
        paint.bring_screen(paint.active, None, cx);
        let version = paint.doc().unwrap().compositor.display().2;
        for (command, radio) in [
            ("anim.playback.every_frame", true),
            ("anim.playback.real_time", true),
            ("anim.playback.camera", false),
            ("anim.playback.render_first", false),
            ("anim.playback.preview_quarter", true),
        ] {
            paint.clean.insert(pic, version);
            assert!(!paint.modified(paint.active));
            paint.run(command, cx);
            assert!(paint.modified(paint.active), "{command}");
            if radio {
                paint.clean.insert(pic, version);
                paint.run(command, cx);
                assert!(!paint.modified(paint.active), "{command}");
            }
        }
    });
}

#[test]
fn silent_review_crosses_the_reduced_prefix_and_pauses_on_a_full_frame() {
    shot(|paint, cx, ctx, _| {
        paint.looping = true;
        paint.run("anim.playback.preview_half", cx);
        paint.run("anim.playback.every_frame", cx);
        start(paint, cx, ctx);
        paint.anim_ui.buffer.as_mut().unwrap().frames.truncate(5);
        let original = paint.doc().unwrap().compositor.display().0.to_vec();
        // Each update is slower than an entire loop in real-time mode.
        for frame in (3..12).chain(0..3) {
            cx.view.now += Duration::from_millis(372);
            paint.animate(cx, ctx, None);
            paint.bring_screen(paint.active, None, cx);
            let doc = paint.doc().unwrap();
            assert_eq!(doc.frame, frame);
            assert_eq!(doc.compositor.showing_preview(), frame < 5);
            assert_eq!(doc.compositor.display().0 == original.as_slice(), frame < 6);
        }
        let retained = pause(paint, cx);
        paint.animate(cx, ctx, None);
        paint.bring_screen(paint.active, None, cx);
        assert!(!paint.doc().unwrap().compositor.showing_preview());
        assert_eq!(paint.doc().unwrap().frame, 2);
        cx.view.now += Duration::from_secs(2);
        paint.toggle_playback(cx);
        paint.animate(cx, ctx, None);
        assert!(paint.preparing_frames().is_none());
        assert!(retained.upgrade().is_some());
        assert_eq!(paint.doc().unwrap().frame, 2);
        cx.view.now += Duration::from_millis(70);
        paint.animate(cx, ctx, None);
        assert_eq!(paint.doc().unwrap().frame, 3);
    });
}
