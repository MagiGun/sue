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
fn camera_handles_drag_directly_keep_pose_and_reset_in_one_step_each() {
    let mut paint = PaintDriver::new("pose-camera-handles");
    let layer = new_3d(&mut paint, "layer.new.figure");
    let view = |paint: &PaintDriver| {
        three::View3D::of(paint.runtime.engine.world.arena.get_by_id(layer).unwrap())
    };
    let start = view(&paint);
    let pose = sight(&paint, layer).0;
    for (key, by) in [
        ("drag-orbit", vec2(35., 20.)),
        ("drag-pan", vec2(24., 30.)),
        ("drag-zoom", vec2(0., 40.)),
    ] {
        let before = view(&paint);
        one_step(
            &mut paint,
            layer,
            key,
            |p| {
                let from = button(p, key);
                p.drag(from, from + by, egui::PointerButton::Primary);
            },
            |p| {
                let after = view(p);
                assert_eq!(after.yaw != before.yaw, key == "drag-orbit");
                assert_eq!(after.pitch != before.pitch, key == "drag-orbit");
                assert_eq!(after.pan != before.pan, key == "drag-pan");
                assert_eq!(after.distance != before.distance, key == "drag-zoom");
                assert_eq!(sight(p, layer).0, pose);
            },
        );
    }
    // Drags leave the rig in Pose mode. The next click still selects a joint.
    let hand = wrist(&paint, layer);
    click_at(&mut paint, hand);
    let _ = button(&mut paint, "pin-joint");
    one_step(
        &mut paint,
        layer,
        "reset camera",
        |p| tap(p, "reset"),
        |p| {
            assert_eq!(view(p), start);
            assert_eq!(sight(p, layer).0, pose);
        },
    );
    let depth = paint.runtime.engine.history.depth();
    tap(&mut paint, "reset");
    assert_eq!(paint.runtime.engine.history.depth(), depth);
}

#[test]
fn camera_toolbar_can_be_hidden_and_restored_without_changing_the_layer() {
    let mut paint = PaintDriver::new("pose-camera-visibility");
    new_3d(&mut paint, "layer.new.figure");
    click_property_header(&mut paint, "Collapse all 3D sections");
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    tap(&mut paint, "camera-view");
    // Let the newly expanded camera section settle before a second gesture.
    paint.settle(24);
    let checkbox = sue_lang::text("paint", "pose-camera-bar");
    click_control(&mut paint, &checkbox);
    assert!(
        !sue_paint::shown_buttons(&paint.ctx)
            .iter()
            .any(|(id, _)| id == "mark.figure.orbit")
    );
    click_control(&mut paint, &checkbox);
    let _ = button(&mut paint, "drag-orbit");
    assert!(arena_bytes(&paint) == before);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
}

#[test]
fn tablet_3d_camera_drag_keeps_surface_paint_and_the_next_stroke() {
    let (mut paint, layer) = imported_square("tablet-camera-paint");
    let model = model(&paint, layer).id();
    click_control(&mut paint, "Paint on model");
    let stroke = |paint: &mut PaintDriver, y| {
        let from = on_screen(paint, layer, [-0.15, y, 0.]);
        let to = on_screen(paint, layer, [0.15, y, 0.]);
        paint.drag(from, to, egui::PointerButton::Primary);
    };
    stroke(&mut paint, 0.5);
    let texture = three::paint::texture_of(&paint.runtime.engine.world.arena, model, 0).unwrap();
    let ink = pixels(&paint, texture);
    let camera =
        |p: &PaintDriver| three::View3D::of(p.runtime.engine.world.arena.get_by_id(layer).unwrap());
    let home = camera(&paint);
    paint
        .runtime
        .engine
        .world
        .rice
        .set(
            sue_wm::INTERFACE_KEY,
            sue_rice::RiceValue::Text("tablet".to_owned()),
        )
        .unwrap();
    paint.settle(12);
    let handle = sue_paint::shown_buttons(&paint.ctx)
        .into_iter()
        .find(|(id, _)| id == "launcher.figure.orbit")
        .expect("camera available during a surface stroke session")
        .1
        .center();
    let before = arena_bytes(&paint);
    click_at(&mut paint, handle);
    assert!(arena_bytes(&paint) == before, "a tap never writes ink");
    one_step(
        &mut paint,
        layer,
        "orbit a painted model",
        |p| {
            p.drag(
                handle,
                handle + vec2(41., -38.),
                egui::PointerButton::Primary,
            );
        },
        |p| {
            assert_ne!(camera(p).yaw, home.yaw);
            assert!(pixels(p, texture) == ink);
        },
    );
    let turned = camera(&paint);
    one_step(
        &mut paint,
        layer,
        "continue painting after orbit",
        |p| stroke(p, 0.7),
        |p| {
            assert_eq!(camera(p), turned);
            assert!(pixels(p, texture) != ink);
        },
    );
}

#[test]
fn camera_buttons_work_with_a_paint_tool_and_cancel_an_interrupted_drag() {
    let mut paint = PaintDriver::new("pose-camera-cancel");
    let layer = new_3d(&mut paint, "layer.new.hand");
    paint.command("tool.pen");
    paint.settle(4);
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let from = button(&mut paint, "drag-orbit");
    let edge = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let to = from + vec2(56., 30.);
    paint.step(vec![egui::Event::PointerMoved(from)]);
    paint.step(vec![edge(from, true)]);
    paint.step(vec![egui::Event::PointerMoved(to)]);
    paint.settle(2);
    assert!(paint.runtime.applets.holds_preview());
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.step(vec![edge(to, false)]);
    paint.settle(3);
    assert!(!paint.runtime.applets.holds_preview());
    assert!(arena_bytes(&paint) == before);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    let view =
        |p: &PaintDriver| three::View3D::of(p.runtime.engine.world.arena.get_by_id(layer).unwrap());
    let home = view(&paint);
    tap(&mut paint, "drag-pan");
    paint.step(vec![key(egui::Key::ArrowRight, egui::Modifiers::NONE)]);
    assert_ne!(view(&paint).pan, home.pan);
    paint.step(vec![key(egui::Key::Home, egui::Modifiers::NONE)]);
    assert_eq!(view(&paint), home);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 2);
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

#[test]
fn sideways_zoom_does_not_record_an_unchanged_camera() {
    let mut paint = PaintDriver::new("pose-camera-noop");
    new_3d(&mut paint, "layer.new.figure");
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let at = button(&mut paint, "drag-zoom");
    paint.drag(at, at + vec2(42., 0.), egui::PointerButton::Primary);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn locked_figure_rejects_joints_and_camera_changes_in_properties() {
    let mut paint = PaintDriver::new("pose-property-locked");
    let layer = new_3d(&mut paint, "layer.new.figure");
    let point = wrist(&paint, layer);
    click_at(&mut paint, point);
    paint.command("layer.toggle.lock");
    paint.settle(5);
    assert!(!three::scene::editable(
        &paint.runtime.engine.world.arena,
        layer
    ));
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    click_control(
        &mut paint,
        &sue_lang::text("paint", "property-3d-reset-joint"),
    );
    drag_control(&mut paint, "Orbit", vec2(45., 28.));
    assert!(arena_bytes(&paint) == before);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
}

/// What Clip Studio keeps under a model: mirror the pose, let it go and
/// put the figure on the ground, each one step of Undo.
#[test]
fn the_strip_mirrors_a_pose_grounds_the_figure_and_lets_the_pose_go() {
    let mut paint = PaintDriver::new("pose-strip-launcher");
    let layer = new_3d(&mut paint, "layer.new.figure");
    let hand = wrist(&paint, layer);
    paint.drag(
        hand,
        hand + vec2(-36.0, -70.0),
        egui::PointerButton::Primary,
    );
    paint.settle(4);
    let posed = sight(&paint, layer).0;
    undo_pair(
        &mut paint,
        "mirrored",
        |paint| tap(paint, "flip-pose"),
        |paint| sight(paint, layer).0 != posed,
    );
    tap(&mut paint, "flip-pose");
    assert_eq!(sight(&paint, layer).0, posed, "mirrored twice");
    let depth = paint.runtime.engine.history.depth();
    tap(&mut paint, "put-on-ground");
    assert!(paint.runtime.engine.history.depth() <= depth + 1);
    undo_pair(
        &mut paint,
        "let go",
        |paint| tap(paint, "reset-pose"),
        |paint| {
            let (pose, body, _) = sight(paint, layer);
            pose == body.standing()
        },
    );
    // Turning the camera, only the camera's buttons show.
    tap(&mut paint, "camera-view");
    let viewport = paint
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .unwrap()
        .rect;
    let flip = sue_lang::text("paint", "flip-pose");
    assert!(
        !step_named(&mut paint, Vec::new())
            .iter()
            .any(|(name, rect)| *name == flip && viewport.contains(rect.center()))
    );
}
