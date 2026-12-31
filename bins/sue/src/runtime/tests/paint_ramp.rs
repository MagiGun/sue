//! Sue Paint's Shading Ramp palette: picking its colors, keeping them in
//! the color set and coloring grays, driven as a person would.

use super::paint_color::{click, control, drawing_hex, look, sets_file, type_over};
use super::*;
use egui::{Modifiers, PointerButton};
use sue_model::picture;
use sue_paint::doc;
use sue_paint::ramp::{BASE_AT, Look, ShadingRamp};

const SKIN: [u8; 3] = [245, 203, 167];

fn hex(rgb: [u8; 3]) -> String {
    sue_paint::color::hex(rgb)
}

fn press(paint: &mut PaintDriver, name: &str) {
    let at = control(paint, name).center();
    click(paint, at, PointerButton::Primary);
}

/// The picture and the layer drawn on.
fn drawing(paint: &PaintDriver) -> (sue_core::EntityId, sue_core::EntityId) {
    let arena = &paint.runtime.engine.world.arena;
    arena
        .iter()
        .filter(|(_, entity)| picture::size(entity).is_some())
        .find_map(|(_, page)| {
            let layers = picture::layers(arena, page.id());
            Some((page.id(), *layers.last()?))
        })
        .expect("a picture with a layer")
}

/// The palette floating over the canvas, its base skin.
fn opened(tag: &str) -> PaintDriver {
    let mut paint = PaintDriver::fresh(tag);
    let code = control(&mut paint, "Drawing color code");
    click(&mut paint, code.center(), PointerButton::Primary);
    type_over(&mut paint, "#f5cba7");
    paint.step(vec![key(egui::Key::Enter, Modifiers::NONE)]);
    paint.settle(3);
    let applet = AppletId::new(sue_paint::ID).unwrap();
    let applet = paint.runtime.applets.get_mut(&applet).unwrap();
    assert!(applet.navigate("dock/float/shading_ramp"));
    paint.settle(6);
    paint
}

#[test]
fn a_ramp_is_drawn_with_and_keeps_its_base_until_another_is_taken() {
    let mut paint = opened("paint-ramp-pick");
    let ramp = ShadingRamp::new(SKIN, Look::default());
    for tone in ramp.tones() {
        press(&mut paint, &tone.name);
        assert_eq!(drawing_hex(&mut paint), hex(tone.rgb), "{}", tone.name);
    }
    // The dark side of the ball, near its lower right edge.
    let ball = control(&mut paint, "Lit ball");
    let dark = ball.center() + ball.size() * vec2(0.3, 0.32);
    click(&mut paint, dark, PointerButton::Primary);
    let picked = sue_paint::color::parse_hex(&drawing_hex(&mut paint)).unwrap();
    assert!(picked[0] < ramp.at(0.3)[0], "{picked:?} is a shadow");
    // Beside the ball nothing is picked.
    press(&mut paint, "Base");
    click(
        &mut paint,
        ball.right_bottom() - vec2(2.0, 2.0),
        PointerButton::Primary,
    );
    assert_eq!(drawing_hex(&mut paint), hex(SKIN));

    press(&mut paint, "Shadow");
    press(&mut paint, "Take the drawing color as the base");
    press(&mut paint, "Deep shadow");
    let next = ShadingRamp::new(ramp.at(0.2), Look::default());
    assert_eq!(drawing_hex(&mut paint), hex(next.at(0.0)));

    // Every tone goes to the color set, which is kept.
    press(&mut paint, "Add to Color Set");
    paint.settle(4);
    let kept = sets_file(&paint).to_lowercase();
    for tone in next.tones() {
        assert!(kept.contains(&hex(tone.rgb)[1..]), "{}: {kept}", tone.name);
    }
}

#[test]
fn grays_are_colored_in_one_undo_and_the_layer_stays_gray() {
    let mut paint = opened("paint-ramp-grays");
    let (page, layer) = drawing(&paint);
    let arena = &mut paint.runtime.engine.world.arena;
    let pixels = doc::raster_mut(arena, layer).unwrap().bytes_mut().unwrap();
    pixels.as_chunks_mut::<4>().0.fill([153, 153, 153, 255]);
    let gray = doc::raster(arena, layer).unwrap().clone();
    let count = picture::layers(arena, page).len();
    let shown = |paint: &PaintDriver| {
        let arena = &paint.runtime.engine.world.arena;
        let options = sue_paint::composite::RenderOptions::default();
        let view = sue_paint::composite::render(arena, page, [20, 20, 21, 21], options);
        [view[0], view[1], view[2]]
    };
    let depth = paint.runtime.engine.history.depth();
    press(&mut paint, "Color Grays");
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
    assert!(near(
        shown(&paint),
        ShadingRamp::new(SKIN, Look::default()).at(BASE_AT)
    ));
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    // Another base, and the same coloring takes it.
    press(&mut paint, "Shadow");
    press(&mut paint, "Take the drawing color as the base");
    press(&mut paint, "Color Grays");
    let shadow = ShadingRamp::new(SKIN, Look::default()).at(0.2);
    assert!(near(shown(&paint), shadow));
    let arena = &paint.runtime.engine.world.arena;
    assert_eq!(picture::layers(arena, page).len(), count + 1);
    assert_eq!(doc::raster(arena, layer), Some(&gray));
    paint.command("edit.undo");
    paint.command("edit.undo");
    paint.settle(4);
    assert_eq!(shown(&paint), [153; 3]);
    let arena = &paint.runtime.engine.world.arena;
    assert_eq!(picture::layers(arena, page).len(), count);
}

#[test]
fn a_vector_or_locked_layer_takes_colors_and_no_canvas_leaves_the_palette_working() {
    let mut paint = opened("paint-ramp-edges");
    let (page, _) = drawing(&paint);
    let count =
        |paint: &PaintDriver| picture::layers(&paint.runtime.engine.world.arena, page).len();
    paint.command("layer.new.vector");
    paint.command("layer.lock");
    paint.settle(4);
    let before = count(&paint);
    press(&mut paint, "Color Grays");
    assert_eq!(count(&paint), before + 1);
    paint.command("file.close");
    paint.settle(4);
    if paint.rect_of("Don't Save").is_some() {
        paint.click_text("Don't Save");
    }
    paint.settle(6);
    // Nothing to color, but the ramp still gives colors.
    let names: Vec<String> = look(&mut paint).into_iter().map(|(name, _)| name).collect();
    assert!(names.iter().any(|name| name == "Lit ball"), "{names:?}");
    press(&mut paint, "Color Grays");
    press(&mut paint, "Highlight");
}

#[test]
fn the_window_menu_adds_the_ramp_to_the_color_tabs() {
    let mut paint = PaintDriver::fresh("paint-ramp-window");
    let tab = |paint: &PaintDriver, key: &str| sue_wm::dock::tab_place(&paint.ctx, key);
    // The six tabs of Clip Studio Paint all fit until it is asked for.
    assert!(tab(&paint, "shading_ramp").is_none());
    assert!(tab(&paint, "color_history").is_some());
    paint.command("window.shading_ramp");
    paint.settle(6);
    let ramp = tab(&paint, "shading_ramp").expect("its tab");
    let near = tab(&paint, "color_history").expect("the tab before it");
    assert_eq!(near.right_center(), ramp.left_center());
    assert!(look(&mut paint).iter().any(|(name, _)| name == "Lit ball"));
    paint.command("window.shading_ramp");
    paint.settle(6);
    assert!(tab(&paint, "shading_ramp").is_none());
    assert!(tab(&paint, "color_history").is_some());
}
