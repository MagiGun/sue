use super::super::paint_anim::{fill, open_picture};
use super::*;

#[test]
fn comic_border_follows_new_view_and_canvas_properties_in_one_edit_at_a_time() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("paint-comic-border");
    paint.step(vec![key(egui::Key::N, egui::Modifiers::COMMAND)]);
    paint.settle(10);
    paint.click_text("Full comic");
    paint.settle(6);
    // Use a tenth of the tutorial canvas for a small headless fixture.
    for (label, value) in [
        ("Pages", "1"),
        ("Width", "300"),
        ("Height", "200"),
        ("Bleed width", "0"),
        ("Inner border width", "280"),
        ("Inner border height", "180"),
    ] {
        fill(&mut paint, label, value);
    }
    paint.click_text("OK");
    paint.settle(10);
    let page = open_picture(&paint);
    let inner = |paint: &PaintDriver| {
        sue_paint::story::borders(&paint.runtime.engine.world.arena, page)
            .unwrap()
            .inner
    };
    let initial = [10.0, 10.0, 290.0, 190.0];
    assert_eq!(inner(&paint), initial);
    let depth = paint.runtime.engine.history.depth();
    for button in ["Cancel", "OK"] {
        paint.command("view.crop_frame_settings");
        paint.settle(6);
        assert!(paint.rect_of("Crop Marks/Inner Border Settings").is_some());
        fill(&mut paint, "Inner border height", "170");
        fill(&mut paint, "Offset Y", "-5");
        assert_eq!(inner(&paint), initial, "only the preview moves");
        paint.click_text(button);
        paint.settle(6);
        if button == "Cancel" {
            assert_eq!(paint.runtime.engine.history.depth(), depth);
            assert_eq!(inner(&paint), initial);
        }
    }
    let shifted = [10.0, 10.0, 290.0, 180.0];
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    assert_eq!(inner(&paint), shifted);
    paint.command("edit.undo");
    paint.settle(4);
    assert_eq!(inner(&paint), initial);
    paint.command("edit.redo");
    paint.settle(4);
    assert_eq!(inner(&paint), shifted);

    paint.command("edit.canvas_properties");
    paint.settle(6);
    fill(&mut paint, "Offset X", "4");
    paint.click_text("OK");
    paint.settle(6);
    assert_eq!(inner(&paint), [14.0, 10.0, 294.0, 180.0]);
}
