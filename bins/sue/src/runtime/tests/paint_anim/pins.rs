//! Drive the actual pin editor through its registered command, pointer
//! gestures and footer. Locate the current canvas from its texture.

use super::*;
use egui::{Modifiers, PointerButton, Rect};
use sue_paint::anim::motion::pins::Rig;

fn image(paint: &mut PaintDriver) -> Rect {
    paint.settle(3);
    let top = paint.rect_of("Next Key").unwrap().bottom();
    let bottom = paint.rect_of("OK").unwrap().top();
    let raw = next_frame_input(&paint.ctx, Vec::new());
    paint.now += Duration::from_millis(16);
    let (runtime, now) = (&mut paint.runtime, paint.now);
    let output = paint
        .ctx
        .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
    let mut image = None;
    for clipped in &output.shapes {
        let mut probe = |shape: &egui::Shape| {
            if let egui::Shape::Mesh(mesh) = shape
                && mesh.texture_id != egui::TextureId::default()
            {
                let bounds = mesh.calc_bounds().intersect(clipped.clip_rect);
                if bounds.width() > 100.
                    && bounds.height() > 100.
                    && bounds.top() > top
                    && bounds.bottom() < bottom
                {
                    image = Some(bounds);
                }
            }
        };
        if let egui::Shape::Vec(items) = &clipped.shape {
            for item in items {
                probe(item);
            }
        } else {
            probe(&clipped.shape);
        }
    }
    output.drop_without_applying_deltas();
    image.expect("the dialog draws a preview between the frame controls and footer")
}

#[test]
fn sue_paint_pins_drag_cancel_apply_one_undo_and_reopen() {
    let mut paint = PaintDriver::new("paint-pins");
    let picture = open_picture(&paint);
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    paint.command("anim.pins");
    let first = image(&mut paint);
    click_with(&mut paint, first.center(), Modifiers::NONE);
    paint.settle(3);
    assert!(paint.rect_of("Remove Pin").is_some());
    press(&mut paint, egui::Key::Escape);
    assert!(arena_bytes(&paint) == before);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    paint.command("anim.pins");
    let first = image(&mut paint);
    click_with(
        &mut paint,
        first.center() - vec2(first.width() * 0.2, 0.),
        Modifiers::NONE,
    );
    let second = image(&mut paint);
    click_with(
        &mut paint,
        second.center() + vec2(second.width() * 0.2, 0.),
        Modifiers::NONE,
    );
    paint.settle(3);
    paint.click_text("Pose Pins");
    press(&mut paint, egui::Key::End);
    let area = image(&mut paint);
    let start = area.center() + vec2(area.width() * 0.2, 0.);
    paint.drag(start, start - vec2(18., 36.), PointerButton::Primary);
    assert!(arena_bytes(&paint) == before, "drag edits only the draft");
    paint.click_text("OK");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let arena = &paint.runtime.engine.world.arena;
    let layer = sue_paint::doc::layers(arena, picture).last().unwrap().id;
    let rig = Rig::open(arena, picture, layer).unwrap();
    assert_eq!(rig.len(), 2);
    let times = rig.times(1);
    assert_eq!(times.len(), 2);
    assert_eq!(times[0], sue_core::Time::ZERO);
    let tip = rig.pin(1, times[1]).unwrap();
    assert!(tip.to[1] < tip.from[1]);
    let after = arena_bytes(&paint);
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before);
    paint.command("edit.redo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == after);
    paint.command("anim.pins");
    paint.settle(4);
    assert!(paint.rect_of("Key All").is_some());
    paint.click_text("Remove Pin");
    paint.click_text("Cancel");
    assert!(arena_bytes(&paint) == after);
}
