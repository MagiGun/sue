//! Sue Paint 0.0.9: a drawing figure dragged on a big picture is shown
//! by a quick preview drawn smaller, and only the fine render ever stays
//! in the layer. Let go, the layer holds exactly what drawing it without
//! any preview gives; taken back (Esc, a second finger) the arena is
//! exactly as before; ended any other way (a command, Sue quitting) the
//! drag is kept, drawn finely. Nothing is kept by itself meanwhile.

use super::p81_figures::{on_screen, screen_of, sight};
use super::paint_3d::{arena_bytes, control, new_3d, pixels};
use super::*;

/// Sue Paint with a new 2400 by 1800 picture, big enough that a drag's
/// preview is drawn smaller, and a drawing figure on it.
fn big_figure(tag: &str) -> (PaintDriver, sue_core::EntityId) {
    let (runtime, root) = runtime(tag);
    last_canvas(&root, 2400, 1800);
    let mut paint = PaintDriver::with(runtime, root);
    let layer = new_3d(&mut paint, "layer.new.figure");
    let raster = sue_paint::doc::raster(&paint.runtime.engine.world.arena, layer).unwrap();
    assert!(
        sue_paint::three::Quick::shrink_for([raster.width(), raster.height()]) > 1,
        "the preview is drawn smaller"
    );
    (paint, layer)
}

/// The layer as the fine render draws it from what the arena holds now,
/// without any preview before it.
fn fine(paint: &PaintDriver, layer: sue_core::EntityId) -> Vec<u8> {
    let arena = &paint.runtime.engine.world.arena;
    let raster = sue_paint::doc::raster(arena, layer).unwrap();
    let size = [raster.width(), raster.height()];
    let view = sue_paint::three::View3D::of(arena.get_by_id(layer).unwrap());
    let buffers = sue_paint::three::buffers_of(arena, layer, &view, size).unwrap();
    sue_paint::three::draw(&buffers, &view)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec()
}

fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Presses at `from` and drags by `by` in six frames, still holding;
/// where the pointer is.
fn hold(paint: &mut PaintDriver, from: Pos2, by: egui::Vec2) -> Pos2 {
    paint.step(vec![egui::Event::PointerMoved(from)]);
    paint.step(vec![button(from, true)]);
    let mut at = from;
    for step in 1..=6 {
        at = from + by * (step as f32 / 6.0);
        paint.step(vec![egui::Event::PointerMoved(at)]);
    }
    at
}

/// Presses away from the figure (the camera turns) and drags, holding.
fn hold_orbit(paint: &mut PaintDriver) -> Pos2 {
    let from = screen_of(paint, [300.0, 300.0]);
    hold(paint, from, vec2(80.0, 20.0))
}

/// Presses on the figure's left wrist (the arm follows) and drags,
/// holding.
fn hold_pose(paint: &mut PaintDriver, layer: sue_core::EntityId) -> Pos2 {
    let (base, body, _) = sight(paint, layer);
    let wrist = sue_paint::figure::solve(&base, &body)[7].0;
    let from = on_screen(paint, layer, wrist);
    hold(paint, from, vec2(-36.0, -70.0))
}

/// The pixels mid drag are a preview, not what the fine render draws,
/// and Sue keeps nothing by itself while it shows.
fn previewing(paint: &PaintDriver, layer: sue_core::EntityId) {
    assert!(paint.runtime.applets.holds_preview(), "a preview is held");
    assert_ne!(pixels(paint, layer), fine(paint, layer), "a quick preview");
}

#[test]
fn figure_drag_let_go_draws_the_layer_as_without_a_preview() {
    let (mut paint, layer) = big_figure("p9-figure-drag-release");
    for (what, pose) in [("camera", false), ("pose", true)] {
        let before = arena_bytes(&paint);
        let depth = paint.runtime.engine.history.depth();
        let at = if pose {
            hold_pose(&mut paint, layer)
        } else {
            hold_orbit(&mut paint)
        };
        previewing(&paint, layer);
        paint.step(vec![button(at, false)]);
        paint.settle(4);
        assert!(!paint.runtime.applets.holds_preview(), "{what}: let go");
        assert_eq!(
            paint.runtime.engine.history.depth(),
            depth + 1,
            "{what}: one step"
        );
        let kept = pixels(&paint, layer);
        assert!(kept == fine(&paint, layer), "{what}: drawn finely");
        // The same change made with no preview before it: the very same
        // bytes.
        let arena = &paint.runtime.engine.world.arena;
        let model = sue_paint::three::model_of(arena, layer).unwrap();
        let view = sue_paint::three::View3D::of(arena.get_by_id(layer).unwrap());
        let posed = sue_paint::figure::Pose::of(arena.get_by_id(model).unwrap());
        paint.command("edit.undo");
        paint.settle(3);
        assert!(arena_bytes(&paint) == before, "{what}: undone exactly");
        let arena = &mut paint.runtime.engine.world.arena;
        let mut edit = if pose {
            sue_paint::figure::set_pose(arena, layer, &posed, "pose").unwrap()
        } else {
            sue_paint::three::set_view(arena, layer, &view, "camera").unwrap()
        };
        sue_core::ReversibleTransaction::apply(&mut edit, arena).unwrap();
        assert!(
            pixels(&paint, layer) == kept,
            "{what}: as without a preview"
        );
        let arena = &mut paint.runtime.engine.world.arena;
        sue_core::ReversibleTransaction::revert(&mut edit, arena).unwrap();
        assert!(arena_bytes(&paint) == before, "{what}: back");
    }
}

#[test]
fn figure_drag_esc_takes_it_back_exactly() {
    let (mut paint, layer) = big_figure("p9-figure-drag-esc");
    for (what, pose) in [("camera", false), ("pose", true)] {
        let before = arena_bytes(&paint);
        let depth = paint.runtime.engine.history.depth();
        let at = if pose {
            hold_pose(&mut paint, layer)
        } else {
            hold_orbit(&mut paint)
        };
        previewing(&paint, layer);
        paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        assert!(!paint.runtime.applets.holds_preview(), "{what}: taken back");
        // The pen still moves and lifts: nothing more happens.
        paint.step(vec![egui::Event::PointerMoved(at + vec2(30.0, 0.0))]);
        paint.step(vec![button(at + vec2(30.0, 0.0), false)]);
        paint.settle(4);
        assert!(arena_bytes(&paint) == before, "{what}: exactly as before");
        assert_eq!(
            paint.runtime.engine.history.depth(),
            depth,
            "{what}: nothing kept"
        );
    }
}

#[test]
fn figure_drag_a_second_finger_takes_it_back_exactly() {
    let (mut paint, _) = big_figure("p9-figure-drag-finger");
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let at = hold_orbit(&mut paint);
    let finger = |id: u64, pos: Pos2| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase: egui::TouchPhase::Start,
        pos,
        force: None,
    };
    paint.step(vec![finger(1, at), finger(2, at + vec2(120.0, 40.0))]);
    assert!(!paint.runtime.applets.holds_preview(), "taken back");
    paint.step(vec![button(at, false)]);
    paint.settle(4);
    assert!(arena_bytes(&paint) == before, "exactly as before");
    assert_eq!(paint.runtime.engine.history.depth(), depth, "nothing kept");
}

#[test]
fn figure_drag_ended_by_a_command_is_kept_drawn_finely() {
    let (mut paint, layer) = big_figure("p9-figure-drag-command");
    let depth = paint.runtime.engine.history.depth();
    let at = hold_orbit(&mut paint);
    previewing(&paint, layer);
    // Undo's key is not taken from under the drag.
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    previewing(&paint, layer);
    // A command (here picking another tool, as its key does) ends it.
    paint.command("tool.pen");
    paint.settle(2);
    assert!(!paint.runtime.applets.holds_preview(), "ended");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1, "one step");
    assert!(pixels(&paint, layer) == fine(&paint, layer), "drawn finely");
    paint.step(vec![button(at, false)]);
    paint.settle(4);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1, "still one");
    assert!(pixels(&paint, layer) == fine(&paint, layer), "still fine");
}

#[test]
fn figure_drag_still_held_when_sue_quits_is_kept_drawn_finely() {
    let (mut paint, layer) = big_figure("p9-figure-drag-quit");
    let depth = paint.runtime.engine.history.depth();
    hold_pose(&mut paint, layer);
    previewing(&paint, layer);
    let _ = paint.runtime.close_requested();
    assert!(!paint.runtime.applets.holds_preview(), "ended");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1, "one step");
    assert!(pixels(&paint, layer) == fine(&paint, layer), "drawn finely");
}

#[test]
fn figure_drag_in_tool_property_esc_takes_it_back_exactly() {
    let (mut paint, layer) = big_figure("p9-figure-drag-panel");
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let from = control(&mut paint, "Orbit").center();
    let at = hold(&mut paint, from, vec2(50.0, 0.0));
    previewing(&paint, layer);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert!(!paint.runtime.applets.holds_preview(), "taken back");
    paint.step(vec![button(at, false)]);
    paint.settle(4);
    assert!(arena_bytes(&paint) == before, "exactly as before");
    assert_eq!(paint.runtime.engine.history.depth(), depth, "nothing kept");
}
