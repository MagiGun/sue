//! New canvases for pixel art.

use egui::{Event, Key, Modifiers, PointerButton, vec2};

use super::super::paint_color::{click, control, look};
use super::*;

#[test]
fn a_pixel_art_canvas_opens_clear_with_the_pixel_pen_in_hand() {
    let mut art = Art::new("pixel-new", 200, 150);
    art.command("file.new");
    art.paint.settle(4);
    look(&mut art.paint);
    let list = control(&mut art.paint, "Preset");
    click(&mut art.paint, list.center(), PointerButton::Primary);
    // The list is longer than what shows of it.
    art.paint.step(vec![
        Event::PointerMoved(list.center() + vec2(0.0, 60.0)),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -2000.0),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);
    art.paint.settle(20);
    look(&mut art.paint);
    art.paint.click_text("Pixel Art 32 x 32");
    art.paint.click_text("OK");
    art.paint.settle(8);
    let entity = art.arena().get_by_id(art.picture()).unwrap();
    assert_eq!(sue_model::picture::size(entity), Some([32, 32]));
    let raster = sue_model::picture::LayerKind::Raster;
    let layers = art.layers();
    assert!(layers.iter().all(|info| info.kind == raster), "no paper");
    // The view fits the picture and the first stroke is one of pixels.
    art.size = [32, 32];
    art.fit();
    art.stroke(&[[4.5, 4.5], [20.5, 11.5]]);
    let pixels = art.pixels(art.top());
    assert!(pixels.iter().any(|pixel| pixel[3] == 255));
    assert!(pixels.iter().all(|pixel| [0, 255].contains(&pixel[3])));
    // Ctrl+N then Enter makes another one.
    let first = art.picture();
    art.command("file.new");
    art.paint.settle(4);
    art.paint.step(vec![key(Key::Enter, Modifiers::NONE)]);
    art.paint.settle(8);
    assert_ne!(art.picture(), first);
    let entity = art.arena().get_by_id(art.picture()).unwrap();
    assert_eq!(sue_model::picture::size(entity), Some([32, 32]));
}
