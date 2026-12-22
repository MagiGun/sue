//! Real-frame pose picks and deliberate camera edits, isolated from
//! similarly named buttons in Tool Property.

use super::super::p81_figures::{click_at, on_screen, sight, undo_pair};
use super::*;
use sue_paint::{figure, three};

fn button(paint: &mut PaintDriver, key: &str) -> Pos2 {
    let name = sue_lang::text("paint", key);
    let controls = step_named(paint, Vec::new());
    let viewport = paint
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .unwrap()
        .rect;
    controls
        .iter()
        .find(|(label, rect)| *label == name && viewport.contains(rect.center()))
        .unwrap_or_else(|| panic!("missing {name} in {viewport:?}: {controls:?}"))
        .1
        .center()
}

fn tap(paint: &mut PaintDriver, key: &str) {
    let at = button(paint, key);
    click_at(paint, at);
}

fn wrist(paint: &PaintDriver, layer: sue_core::EntityId) -> Pos2 {
    let (pose, body, _) = sight(paint, layer);
    on_screen(paint, layer, figure::solve(&pose, &body)[7].0)
}

#[test]
fn touching_the_wrist_selects_without_modifying_the_layer_and_the_pin_is_reversible() {
    let mut paint = PaintDriver::new("pose-canvas-pin");
    let layer = new_3d(&mut paint, "layer.new.figure");
    let start = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let hand = wrist(&paint, layer);
    click_at(&mut paint, hand);
    assert!(arena_bytes(&paint) == start);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    // The hand and forearm meet on the wrist. Both can be selected here.
    tap(&mut paint, "pose-pick-next");
    assert!(arena_bytes(&paint) == start);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    undo_pair(
        &mut paint,
        "pin the overlapping limb",
        |paint| tap(paint, "pin-joint"),
        |paint| figure::pins_of(model(paint, layer)) == [7],
    );
    tap(&mut paint, "unpin-joint");
    assert!(figure::pins_of(model(&paint, layer)).is_empty());
}

#[test]
fn an_explicit_camera_drag_over_the_hand_cannot_repose_it() {
    let mut paint = PaintDriver::new("pose-camera");
    let layer = new_3d(&mut paint, "layer.new.figure");
    let hand = wrist(&paint, layer);
    let (pose, _, _) = sight(&paint, layer);
    let view = |paint: &PaintDriver| {
        three::View3D::of(paint.runtime.engine.world.arena.get_by_id(layer).unwrap())
    };
    let old = view(&paint);
    tap(&mut paint, "camera-view");
    one_step(
        &mut paint,
        layer,
        "camera over hand",
        |paint| {
            paint.drag(hand, hand + vec2(45.0, -16.0), egui::PointerButton::Primary);
            paint.settle(4);
        },
        |paint| {
            assert_ne!(view(paint).yaw, old.yaw);
            assert_eq!(sight(paint, layer).0, pose);
        },
    );
    tap(&mut paint, "pose");
    let moved = wrist(&paint, layer);
    click_at(&mut paint, moved);
    let _ = button(&mut paint, "pin-joint");
}

#[test]
fn stepping_an_elbow_swivel_keeps_the_hand_in_place_in_one_undo_step() {
    let mut paint = PaintDriver::new("pose-swivel-step");
    let layer = new_3d(&mut paint, "layer.new.figure");
    let hand = wrist(&paint, layer);
    paint.drag(
        hand,
        hand + vec2(-36.0, -70.0),
        egui::PointerButton::Primary,
    );
    paint.settle(4);
    let (base, body, _) = sight(&paint, layer);
    let before = figure::solve(&base, &body);
    undo_pair(
        &mut paint,
        "swivel one step",
        |paint| tap(paint, "pose-swivel-plus"),
        |paint| {
            let now = sight(paint, layer).0;
            now != base
        },
    );
    let after = figure::solve(&sight(&paint, layer).0, &body);
    let displacement = |joint: usize| {
        (0..3)
            .map(|axis| (after[joint].0[axis] - before[joint].0[axis]).powi(2))
            .sum::<f32>()
            .sqrt()
    };
    assert!(displacement(6) > 1e-4, "the elbow moves around the arm");
    assert!(displacement(7) < 0.01, "the wrist stays in place");
}
