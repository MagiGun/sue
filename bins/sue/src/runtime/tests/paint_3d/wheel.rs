//! Scroll a 3D preset after pausing over it in Tool Property.

use super::*;
use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase};

#[test]
fn scrolling_over_the_angle_preset_moves_the_panel_without_an_edit() {
    let mut paint = PaintDriver::new("paint-3d-wheel");
    let layer = new_3d(&mut paint, "layer.new.figure");
    let name = sue_lang::text("paint", "object-angle");
    // Finish any scrolling needed to reveal the preset, then hover past
    // the delay that normally lets a dropdown start taking the wheel.
    control(&mut paint, &name);
    paint.settle(24);
    let over = control(&mut paint, &name).center();
    paint.step(vec![Event::PointerMoved(over)]);
    paint.settle(24);
    let angle = |paint: &mut PaintDriver| {
        step_named(paint, Vec::new())
            .into_iter()
            .find(|(label, rect)| *label == name && rect.x_range().contains(over.x))
            .expect("the angle preset in Tool Property")
            .1
    };
    let before = angle(&mut paint);
    assert!(before.contains(over));
    let scene = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    // Two notches would choose Facing back, visibly changing a new figure.
    let wheel = |modifiers| Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, -2.0),
        modifiers,
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
    };
    paint.step(vec![wheel(Modifiers::NONE)]);
    paint.settle(6);
    assert!(angle(&mut paint).top() < before.top(), "the panel scrolled");
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    assert!(arena_bytes(&paint) == scene);

    // Deliberately applying the same preset is still one reversible edit.
    paint.settle(24);
    let over = control(&mut paint, &name).center();
    paint.step(vec![Event::PointerMoved(over)]);
    paint.step(vec![wheel(Modifiers::CTRL | Modifiers::COMMAND)]);
    paint.settle(4);
    assert_eq!(
        sue_paint::three::Placement::of(model(&paint, layer)).turn,
        sue_paint::three::ANGLES[1].1
    );
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == scene);
}
