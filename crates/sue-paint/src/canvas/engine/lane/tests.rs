use super::*;
use crate::canvas::fill::tests::{SIZE, picture, with_layers};
use egui::{Modifiers, Rect, pos2, vec2};
use sue_core::EntityId;
use sue_platform::stylus::{self, PenKind, PenSample, PenSource};

fn viewport() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(SIZE[0] as f32, SIZE[1] as f32))
}

fn pixels(cx: &AppletContext<'_>, layer: EntityId) -> Vec<u8> {
    doc::raster(&cx.world.arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec()
}

fn setup(paint: &mut SuePaint) {
    paint.extras.strokes.pool = Some(Arc::new(JobPool::inline()));
    paint.toolbox.pick(Tool::Brush);
    let oil = paint
        .toolbox
        .subs(Tool::Brush)
        .iter()
        .position(|sub| sub.name == "Oil paint")
        .unwrap();
    paint.toolbox.pick_sub(Tool::Brush, oil);
    let sub = paint.toolbox.current_mut();
    sub.tip.size = 14.0;
    sub.correction = 0;
    paint.on_screen = ([0, 0, SIZE[0], SIZE[1]], 1);
}

fn current(paint: &SuePaint) -> &EngineStroke {
    let Some(Gesture::Engine(stroke)) = &paint.gesture else {
        panic!("missing stroke")
    };
    stroke
}

fn down(paint: &mut SuePaint, cx: &mut AppletContext<'_>, start: Pos2) {
    if paint.engine_ending() {
        assert!(paint.engine_can_follow(&cx.world.arena));
    }
    let sub = paint.toolbox.current().clone();
    assert!(paint.engine_press(start, &sub, Modifiers::NONE, viewport(), SIZE, cx));
}

fn mark(paint: &mut SuePaint, cx: &mut AppletContext<'_>, index: usize) {
    paint.clock.0 = 1.0 + index as f64;
    paint.set_drawing_color([[217, 35, 60], [20, 64, 203], [61, 194, 92]][index]);
    paint.toolbox.current_mut().correction = if index == 1 { 4 } else { 0 };
    let y = 12.0 + index as f32 * 6.0;
    down(paint, cx, pos2(10.0, y));
    for i in 1..=12 {
        paint.clock.0 += 0.008;
        paint.engine_drag(
            pos2(10.0 + i as f32 * 5.0, y + (i % 2) as f32 * 2.0),
            viewport(),
            SIZE,
        );
    }
    paint.engine_release(pos2(70.0, y), viewport(), SIZE, cx);
}

fn finish(paint: &mut SuePaint, cx: &mut AppletContext<'_>) {
    for _ in 0..64 {
        if !paint.engine_pending() {
            return;
        }
        let depth = cx.history.depth();
        paint.engine_frame(viewport(), SIZE, cx);
        assert!(cx.history.depth() <= depth + 1, "one inline turn per frame");
    }
    panic!("the queued marks never landed");
}

#[test]
fn overlapping_wet_strokes_read_the_last_commit_and_undo_individually() {
    let mut expected = Vec::new();
    for queued in [false, true] {
        with_layers(vec![(picture(|_, _| false), false)], |paint, cx, layers| {
            setup(paint);
            let layer = layers[0];
            let clear = pixels(cx, layer);
            let depth = cx.history.depth();
            for i in 0..3 {
                mark(paint, cx, i);
                if queued {
                    assert_eq!(cx.history.depth(), depth);
                    assert_eq!(pixels(cx, layer), clear);
                    assert_eq!(paint.extras.strokes.earlier.len(), i);
                    if i > 0 {
                        let waiting = current(paint);
                        assert!(waiting.copies.is_empty());
                        assert!(waiting.canvas.as_ref().unwrap().snapshot.is_none());
                    }
                } else {
                    finish(paint, cx);
                    expected.push(pixels(cx, layer));
                }
            }
            finish(paint, cx);
            assert_eq!(cx.history.depth(), depth + 3);
            for after in expected.iter().rev() {
                assert_eq!(&pixels(cx, layer), after);
                assert!(cx.undo(false).unwrap());
            }
            assert_eq!(pixels(cx, layer), clear);
            for after in &expected {
                assert!(cx.undo(true).unwrap());
                assert_eq!(&pixels(cx, layer), after);
            }
        });
    }
}

#[test]
fn a_full_queue_keeps_every_mark_and_only_waits_for_the_oldest() {
    with_layers(vec![(picture(|_, _| false), false)], |paint, cx, _| {
        setup(paint);
        let depth = cx.history.depth();
        for i in 0..CONTACTS + 3 {
            mark(paint, cx, i % 3);
            assert!(paint.extras.strokes.earlier.len() <= CONTACTS);
        }
        assert_eq!(cx.history.depth(), depth + 2);
        finish(paint, cx);
        assert_eq!(cx.history.depth(), depth + CONTACTS + 3);
    });
}

#[test]
fn cancel_drops_only_the_unlifted_contact_and_undo_waits_for_both_lifts() {
    with_layers(vec![(picture(|_, _| false), false)], |paint, cx, layers| {
        setup(paint);
        let depth = cx.history.depth();
        let clear = pixels(cx, layers[0]);
        mark(paint, cx, 0);
        mark(paint, cx, 1);
        down(paint, cx, pos2(41.0, 19.0));
        paint.abandon_touch(cx);
        assert!(paint.engine_ending());
        assert_eq!(paint.extras.strokes.earlier.len(), 1);
        assert_eq!(cx.history.depth(), depth);
        paint.run("edit.undo", cx);
        assert!(!paint.engine_pending());
        assert_eq!(cx.history.depth(), depth + 1);
        let first = pixels(cx, layers[0]);
        assert_ne!(first, clear);
        assert!(cx.undo(true).unwrap());
        assert_ne!(first, pixels(cx, layers[0]));
        assert!(!cx.undo(true).unwrap(), "cancel must leave no third mark");
    });
}

#[test]
fn a_waiting_pen_can_keep_drawing_after_the_first_mark_lands() {
    with_layers(vec![(picture(|_, _| false), false)], |paint, cx, layers| {
        setup(paint);
        let depth = cx.history.depth();
        mark(paint, cx, 0);
        down(paint, cx, pos2(10.0, 16.0));
        paint.engine_drag(pos2(22.0, 19.0), viewport(), SIZE);
        assert!(current(paint).copies.is_empty());
        finish(paint, cx);
        assert_eq!(cx.history.depth(), depth + 1);
        let first = pixels(cx, layers[0]);
        let active = current(paint);
        assert!(!active.copies.is_empty());
        assert_eq!(
            active
                .canvas
                .as_ref()
                .unwrap()
                .snapshot
                .as_ref()
                .unwrap()
                .bytes(),
            Some(first.as_slice())
        );
        paint.clock.0 += 0.02;
        paint.engine_drag(pos2(64.0, 31.0), viewport(), SIZE);
        paint.engine_release(pos2(64.0, 31.0), viewport(), SIZE, cx);
        finish(paint, cx);
        assert_eq!(cx.history.depth(), depth + 2);
        assert_ne!(pixels(cx, layers[0]), first);
        assert!(cx.undo(false).unwrap());
        assert_eq!(pixels(cx, layers[0]), first);
    });
}

#[test]
fn same_frame_nearby_downs_keep_their_own_stylus_packets() {
    with_layers(vec![(picture(|_, _| false), false)], |paint, cx, _| {
        setup(paint);
        stylus::forget_for_test();
        for (time, pressure) in [(1.0, 0.15), (2.0, 0.88)] {
            for (n, kind) in [PenKind::Down, PenKind::Move, PenKind::Up]
                .into_iter()
                .enumerate()
            {
                let mut sample = PenSample::at(
                    PenSource::WinTab,
                    [20.0 + n as f32 * 2.0, 16.0],
                    time + n as f64 * 0.01,
                );
                sample.kind = kind;
                sample.pressure = Some(pressure);
                sample.tilt = Some([pressure, 0.0]);
                sample.twist = Some(pressure * 100.0);
                stylus::push_for_test(sample).unwrap();
            }
        }
        let presses = paint.engine_take_samples();
        stylus::forget_for_test();
        assert_eq!(presses.len(), 2);
        for (time, pressure) in [(1.0, 0.15), (2.0, 0.88)] {
            down(paint, cx, pos2(20.0, 16.0));
            paint.engine_release(pos2(24.0, 16.0), viewport(), SIZE, cx);
            let stroke = current(paint);
            let first = stroke.raw[0];
            assert_eq!(first.time, time);
            assert_eq!(first.pressure, Some(pressure));
            assert!(first.tilt.unwrap()[0] > 0.0);
            assert!((first.twist.unwrap() - pressure * 100.0).abs() < 0.001);
            assert_eq!(stroke.raw[1].time, time + 0.01);
            assert_eq!(stroke.raw.last().unwrap().time, time + 0.02);
        }
        assert!(paint.pen_stream.is_empty());
        finish(paint, cx);
    });
}

#[test]
fn an_up_streamed_into_a_live_stroke_preserves_the_next_down() {
    with_layers(vec![(picture(|_, _| false), false)], |paint, cx, _| {
        setup(paint);
        let point = pos2(25.0, 20.0);
        let packet = |kind, time, pressure| {
            let mut sample = PenSample::at(PenSource::WinTab, [point.x, point.y], time);
            sample.kind = kind;
            sample.pressure = pressure;
            sample
        };
        paint
            .pen_stream
            .push(packet(PenKind::Down, 1.0, Some(0.25)));
        down(paint, cx, point);
        paint.pen_stream.extend([
            packet(PenKind::Up, 1.02, None),
            packet(PenKind::Down, 1.03, Some(0.80)),
        ]);
        paint.engine_release(point, viewport(), SIZE, cx);
        assert_eq!(paint.pen_stream.len(), 1);
        down(paint, cx, point);
        assert_eq!(current(paint).raw[0].pressure, Some(0.80));
        paint.engine_release(point, viewport(), SIZE, cx);
        finish(paint, cx);
    });
}

#[test]
fn changes_of_layer_selection_and_tool_do_not_join_the_queue() {
    with_layers(
        vec![(picture(|_, _| false), false); 2],
        |paint, cx, layers| {
            setup(paint);
            mark(paint, cx, 0);
            assert!(paint.engine_can_follow(&cx.world.arena));
            paint.doc_mut().unwrap().layer = Some(layers[0]);
            assert!(!paint.engine_can_follow(&cx.world.arena));
            paint.doc_mut().unwrap().layer = Some(layers[1]);
            paint.doc_mut().unwrap().selection =
                Some(crate::select::Selection::all(SIZE[0], SIZE[1]));
            assert!(!paint.engine_can_follow(&cx.world.arena));
            paint.doc_mut().unwrap().selection = None;
            paint.toolbox.pick(Tool::Eyedropper);
            assert!(!paint.engine_can_follow(&cx.world.arena));
            finish(paint, cx);
            assert!(pixels(cx, layers[0]).iter().all(|&v| v == 0));
        },
    );
}
