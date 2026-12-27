//! Interruptions, off-canvas gestures and precision editing by touch.
use super::*;
use egui::TouchPhase::{Cancel, End, Start};

#[test]
fn cancel_discards_pending_ink_and_never_undoes_the_last_good_stroke() {
    let mut paint = PaintDriver::new("cancel-abandoned-stroke");
    let mid = paint_middle(&paint.runtime);
    let earlier = paint.runtime.engine.history.depth();
    stroke(
        &mut paint,
        32,
        Some(0.8),
        mid - vec2(75., 80.),
        mid + vec2(41., -60.),
    );
    let depth = paint.runtime.engine.history.depth();
    assert!(depth > earlier);
    let ink = layer_bytes(&paint.runtime).0;
    let towards = mid + vec2(90., 50.);
    paint.step(touch_down(35, mid, Some(0.8)));
    paint.step(touch_move(35, towards, Some(0.8)));
    paint.step(vec![
        touch(35, Cancel, towards, None),
        egui::Event::PointerGone,
    ]);
    paint.settle(3);
    // A late mouse release after the native cancellation must not commit.
    paint.step(vec![button(towards, false)]);
    paint.settle(6);
    assert_eq!(
        paint.runtime.engine.history.depth(),
        depth,
        "cancel committed ink"
    );
    assert!(layer_bytes(&paint.runtime).0 == ink);

    // A cancelled two-finger tap is neither Undo nor Redo.
    paint.step(vec![
        touch(38, Start, mid, None),
        touch(39, Start, towards, None),
    ]);
    paint.step(vec![
        touch(39, Cancel, towards, None),
        touch(38, End, mid, None),
    ]);
    paint.settle(5);
    assert_eq!(
        paint.runtime.engine.history.depth(),
        depth,
        "cancel undid a previous stroke"
    );
    assert!(layer_bytes(&paint.runtime).0 == ink);
    stroke(&mut paint, 40, Some(0.9), mid, towards);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
}

#[test]
fn a_pinch_in_a_palette_cannot_zoom_the_page() {
    let mut paint = PaintDriver::new("off-page-pinch");
    let was = zoom_in_title(&paint);
    pinch(&mut paint, egui::pos2(180., 190.));
    assert_eq!(zoom_in_title(&paint), was);
    let at = paint_middle(&paint.runtime);
    pinch(&mut paint, at);
    assert_ne!(zoom_in_title(&paint), was);
}

#[test]
fn a_canceled_contact_outside_the_canvas_cannot_discard_a_real_stroke() {
    let mut paint = PaintDriver::new("ink-window-cancel");
    let mid = paint_middle(&paint.runtime);
    let from = mid - vec2(70., 0.);
    let panel = egui::pos2(75., 145.);
    let before = paint.runtime.engine.history.depth();
    paint.step(touch_down(55, from, Some(0.75)));
    paint.step(touch_move(55, mid, Some(0.8)));
    paint.step(vec![
        touch(56, Start, panel, None),
        touch(56, Cancel, panel, None),
    ]);
    paint.step(touch_up(55, mid));
    paint.settle(5);
    assert_eq!(paint.runtime.engine.history.depth(), before + 1);
}

#[test]
fn an_identified_pen_outlasts_a_resting_hand_in_either_contact_order() {
    let mut d = PaintDriver::new("pen-hand-contacts");
    let mid = paint_middle(&d.runtime);
    let depth = d.runtime.engine.history.depth();
    let pixels = layer_bytes(&d.runtime).0;
    let zoom = zoom_in_title(&d);
    let force = Some(0.67);
    let (pen, hand) = (6001, 6002);
    sue_platform::stylus::mark_touch_for_test(pen, true);
    sue_platform::stylus::mark_touch_for_test(hand, false);

    // Even an emulated pointer from the second contact cannot pull
    // the brush towards the palm or lift it early.
    let rest = mid - vec2(140., 100.);
    let end = mid + vec2(80., 0.);
    d.step(touch_down(pen, mid, force));
    d.step(touch_down(hand, rest, force));
    d.step(touch_move(hand, rest - vec2(40., 0.), force));
    d.step(touch_up(hand, rest));
    d.step(touch_move(pen, end, force));
    d.step(touch_up(pen, end));
    d.settle(10);
    let (first, width) = layer_bytes(&d.runtime);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    let left = leftmost_change(&pixels, &first, width).unwrap();
    assert!(left > width / 2 - 42, "the stroke followed the hand");
    assert_eq!(zoom_in_title(&d), zoom);

    // A platform that already assigned the primary pointer to a
    // finger can send the later pen as touch packets alone.
    let second = mid + vec2(0., 65.);
    let to = second + vec2(80., 0.);
    d.step(touch_down(hand, rest, force));
    d.step(touch_move(hand, rest + vec2(40., 0.), force));
    d.step(vec![touch(pen, Start, second, force)]);
    d.step(vec![touch(pen, egui::TouchPhase::Move, to, force)]);
    d.step(vec![
        touch(hand, Cancel, rest, None),
        egui::Event::PointerGone,
    ]);
    d.step(vec![touch(pen, End, to, None)]);
    d.step(vec![button(rest, false)]);
    d.settle(10);
    sue_platform::stylus::forget_for_test();
    let after = layer_bytes(&d.runtime).0;
    assert_eq!(d.runtime.engine.history.depth(), depth + 2);
    assert!(leftmost_change(&first, &after, width).unwrap() > width / 2 - 42);
    assert_eq!(zoom_in_title(&d), zoom);
    d.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    d.settle(4);
    assert_eq!(layer_bytes(&d.runtime).0, first);
}

#[test]
fn a_pinch_delivered_in_one_batch_uses_only_the_canvas_pair() {
    use egui::TouchPhase::Move;
    let mut d = PaintDriver::new("batched-pinch");
    let mid = paint_middle(&d.runtime);
    let was = zoom_in_title(&d);
    let before = d.runtime.engine.history.depth();
    let panel = egui::pos2(74., 148.);
    let a = vec2(28., 0.);
    let b = a * 2.;
    d.step(vec![
        touch(80, Start, panel, None),
        touch(81, Start, mid - a, None),
        touch(82, Start, mid + a, None),
        touch(81, Move, mid - b, None),
        touch(82, Move, mid + b, None),
        touch(82, End, mid + b, None),
        touch(81, End, mid - b, None),
        touch(80, End, panel, None),
    ]);
    d.settle(4);
    assert_ne!(zoom_in_title(&d), was);
    assert_eq!(d.runtime.engine.history.depth(), before);
}

#[test]
fn lift_only_pinch_uses_both_final_positions_and_respects_cancel() {
    let mut d = PaintDriver::new("pinch-lift-only");
    let mid = paint_middle(&d.runtime);
    let depth = d.runtime.engine.history.depth();
    let was = zoom_in_title(&d);
    let near = vec2(28., 0.);
    let far = near * 2.;
    let pinch = |d: &mut PaintDriver, from, to, last| {
        d.step(vec![
            touch(91, Start, mid - from, None),
            touch(92, Start, mid + from, None),
            touch(92, End, mid + to, None),
            egui::Event::PointerGone,
            touch(91, last, mid - to, None),
        ]);
        d.settle(4);
    };
    pinch(&mut d, near, far, Cancel);
    assert_eq!(zoom_in_title(&d), was);
    pinch(&mut d, near, far, End);
    assert_ne!(zoom_in_title(&d), was);
    // A partial update to just one finger would not be reversible here.
    pinch(&mut d, far, near, End);
    assert_eq!(zoom_in_title(&d), was);
    assert_eq!(d.runtime.engine.history.depth(), depth);
}

#[test]
fn edge_strokes_use_pen_and_mouse_while_a_finger_reveals_shortcuts() {
    use egui::{Event::PointerMoved, TouchPhase::Move};
    use sue_platform::stylus;
    for (form, size) in [("phone", vec2(844., 390.)), ("tablet", vec2(1180., 820.))] {
        let mut d = TouchDriver::new(&format!("edge-strokes-{form}"), form, "studio", size);
        if form == "tablet" {
            d.tap(&sue_lang::text("paint", "studio-fullscreen"));
        }
        let view = d
            .ctx
            .read_response(egui::Id::unique("sue-paint-canvas"))
            .unwrap()
            .rect;
        let mid = view.center();
        // Enlarge the artwork until ink reaches both edges of the view.
        let a = vec2(20., 0.);
        let b = a * 4.;
        d.step(vec![
            touch(103, Start, mid - a, None),
            touch(104, Start, mid + a, None),
            touch(103, Move, mid - b, None),
            touch(104, Move, mid + b, None),
            touch(103, End, mid - b, None),
            touch(104, End, mid + b, None),
        ]);
        d.settle(4);
        let depth = d.runtime.engine.history.depth();
        let from = view.right_center() - vec2(6., 12.);
        let to = from - vec2(85., 0.);
        stylus::mark_touch_for_test(105, true);
        d.step(touch_down(105, from, Some(0.8)));
        d.step(touch_move(105, to, Some(0.8)));
        d.step(touch_up(105, to));
        d.settle(10);
        stylus::forget_for_test();
        assert_eq!(d.runtime.engine.history.depth(), depth + 1, "{form} pen");
        assert!(d.find("Esc").is_none());

        let left = view.left_center() + vec2(6., 12.);
        let end = left + vec2(85., 0.);
        d.step(vec![PointerMoved(left)]);
        d.step(vec![button(left, true)]);
        d.step(vec![PointerMoved(end)]);
        d.step(vec![button(end, false)]);
        d.settle(10);
        assert_eq!(d.runtime.engine.history.depth(), depth + 2, "{form} mouse");
        assert!(d.find("Esc").is_none());

        let before = layer_bytes(&d.runtime).0;
        d.finger(106, from, to);
        assert!(d.find("Esc").is_some(), "{form} swipe");
        assert_eq!(d.runtime.engine.history.depth(), depth + 2);
        assert_eq!(layer_bytes(&d.runtime).0, before);
    }
}

#[test]
fn a_settings_change_to_simple_releases_hidden_studio_keys() {
    for (form, size, key) in [
        ("phone", vec2(390., 844.), "studio-key-alt"),
        ("tablet", vec2(1180., 820.), "studio-key-space"),
    ] {
        let mut d = TouchDriver::new(&format!("simple-release-{form}"), form, "studio", size);
        let label = sue_lang::text("paint", key);
        let bar = sue_lang::text("paint", "edge-key-bar");
        d.tap(&bar);
        d.tap(&label);
        assert_eq!(d.on(&label), Some(true));
        // Change the same setting as the Settings window, bypassing the
        // menu action that already closes the keyboard.
        let switch = |d: &mut TouchDriver, mode: &str| {
            d.runtime
                .engine
                .world
                .rice
                .set(
                    sue_paint::simple::MODE_KEY,
                    sue_rice::RiceValue::Text(mode.to_owned()),
                )
                .unwrap();
            d.settle(10);
        };
        switch(&mut d, "simple");
        let depth = d.runtime.engine.history.depth();
        let mid = paint_middle(&d.runtime);
        d.finger(107, mid, mid + vec2(48., 6.));
        assert_eq!(d.runtime.engine.history.depth(), depth + 1, "{form}");
        switch(&mut d, "studio");
        assert!(d.find("Esc").is_none());
        d.tap(&bar);
        assert_eq!(d.on(&label), Some(false));
    }
}

#[test]
fn rotation_and_focus_loss_discard_live_ink_even_without_a_native_cancel() {
    let mut d = TouchDriver::new("touch-interrupt", "phone", "studio", vec2(390., 844.));
    let before = layer_bytes(&d.runtime).0;
    let depth = d.runtime.engine.history.depth();
    for id in [61, 62] {
        let mid = paint_middle(&d.runtime);
        let to = mid + vec2(52., 12.);
        d.step(touch_down(id, mid, Some(0.7)));
        d.step(touch_move(id, to, Some(0.7)));
        if id == 61 {
            d.size = vec2(844., 390.);
            d.settle(3);
        } else {
            d.step(vec![egui::Event::WindowFocused(false)]);
            d.step(vec![egui::Event::WindowFocused(true)]);
        }
        d.step(touch_up(id, to));
        d.settle(8);
        assert_eq!(d.runtime.engine.history.depth(), depth);
        assert_eq!(layer_bytes(&d.runtime).0, before);
    }
    let mid = paint_middle(&d.runtime);
    d.finger(63, mid, mid + vec2(52., 12.));
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    assert_ne!(layer_bytes(&d.runtime).0, before);
}

#[test]
fn the_latched_alt_key_borrows_the_eyedropper_on_the_actual_canvas_press() {
    let mut d = TouchDriver::new("touch-latched-alt", "phone", "studio", vec2(390., 844.));
    let alt = sue_lang::text("paint", "studio-key-alt");
    d.tap(&sue_lang::text("paint", "edge-key-bar"));
    d.tap(&alt);
    assert_eq!(d.on(&alt), Some(true));
    let before = layer_bytes(&d.runtime).0;
    let depth = d.runtime.engine.history.depth();
    let center = paint_middle(&d.runtime);
    d.finger(65, center, center + vec2(36., 8.));
    assert_eq!(d.runtime.engine.history.depth(), depth);
    assert_eq!(layer_bytes(&d.runtime).0, before);
    d.tap(&alt);
    assert_eq!(d.on(&alt), Some(false));
    d.finger(66, center, center + vec2(36., 8.));
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
}

#[test]
fn an_eraser_press_that_replaces_a_palm_erases_then_a_finger_draws() {
    use sue_platform::stylus::{self, PenKind, PenSample, PenSource};
    let mut paint = PaintDriver::new("palm-to-eraser");
    let mid = paint_middle(&paint.runtime);
    let from = mid - vec2(70., 0.);
    let to = mid + vec2(70., 0.);
    let alpha = |d: &PaintDriver| {
        layer_bytes(&d.runtime)
            .0
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u64::from(p[3]))
            .sum::<u64>()
    };
    let force = Some(0.9);
    stroke(&mut paint, 71, force, from, to);
    let ink = alpha(&paint);
    assert!(ink > 0);
    let rest = mid + vec2(95., 72.);
    stylus::mark_touch_for_test(72, false);
    stylus::mark_touch_for_test(73, true);
    paint.step(touch_down(72, rest, force));
    paint.step(touch_move(72, rest + vec2(12., 0.), force));
    let sample = |kind: PenKind, pos: Pos2, time: f64| {
        let mut p = PenSample::at(PenSource::Touch, [pos.x, pos.y], time);
        p.eraser = true;
        p.kind = kind;
        p.pressure = force;
        stylus::push_for_test(p).unwrap();
    };
    sample(PenKind::Down, from, 0.1);
    paint.step(vec![
        touch(72, Cancel, rest, None),
        egui::Event::PointerGone,
        touch(73, Start, from, force),
    ]);
    for i in 1..=10 {
        let at = from + (to - from) * (i as f32 / 10.);
        sample(PenKind::Move, at, 0.1 + f64::from(i) * 0.01);
        paint.step(vec![touch(73, egui::TouchPhase::Move, at, force)]);
    }
    sample(PenKind::Up, to, 0.21);
    paint.step(vec![touch(73, End, to, None)]);
    paint.settle(10);
    let erased = alpha(&paint);
    assert!(erased < ink, "the first inverted stroke must remove ink");
    let offset = vec2(0., 45.);
    stylus::mark_touch_for_test(74, false);
    stroke(&mut paint, 74, force, from + offset, to + offset);
    stylus::forget_for_test();
    assert!(alpha(&paint) > erased, "the finger inherited an eraser");
}
