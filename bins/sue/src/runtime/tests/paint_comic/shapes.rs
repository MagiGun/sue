//! Setting up Comic Frame Panels, 9:46 to 10:12.

use super::*;
use egui::PointerButton::Primary;
use sue_paint::doc;

fn properties(tool: &str, tag: &str) -> PaintDriver {
    let mut driver = PaintDriver::new(tag);
    driver.command(tool);
    driver.settle(4);
    driver.click_text("Tool Property");
    driver
}

/// Narrow palettes collapse a row of options into a list.
fn choose(driver: &mut PaintDriver, current: &str, wanted: &str) {
    // Other palettes may show the same word.
    let listed = |driver: &PaintDriver| {
        let mut texts = driver.texts.iter();
        texts
            .find(|(text, rect)| text == wanted && rect.left() < 290.0)
            .map(|(_, rect)| rect.center())
    };
    if listed(driver).is_none() {
        driver.click_text(current);
    }
    let at = listed(driver).unwrap_or_else(|| panic!("{wanted}: {:?}", driver.texts));
    press_at(driver, at, Primary);
    driver.settle(4);
}

fn assert_contents(driver: &PaintDriver, raster: bool, fill: bool) {
    let (frame, _) = frame_panels(driver).unwrap();
    let arena = &driver.runtime.engine.world.arena;
    let folder = doc::folder_of(arena, frame).unwrap();
    let members = doc::members(arena, shown_page(driver).unwrap(), folder);
    assert_eq!(members.len(), 1 + usize::from(raster) + usize::from(fill));
    assert!(members.contains(&frame));
    assert_eq!(
        members
            .iter()
            .any(|&id| id != frame && doc::raster(arena, id).is_some()),
        raster
    );
    assert_eq!(
        members
            .iter()
            .any(|&id| arena.get_by_id(id).unwrap().class() == doc::FILL_LAYER),
        fill
    );
}

#[test]
fn ellipse_frame_masks_and_optional_layers_follow_tool_property() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = properties(
        "subtool.frame_border.Rectangle_Frame",
        "frame-ellipse-layers",
    );
    choose(&mut driver, "Rectangle", "Ellipse");
    let center = paint_middle(&driver.runtime);
    let delta = vec2(95.0, 55.0);
    let depth = driver.runtime.engine.history.depth();
    for (i, (toggle, raster, fill)) in [
        ("Fill inside frame", true, false),
        ("Create raster layer", false, false),
        ("Fill inside frame", false, true),
        ("Create raster layer", true, true),
    ]
    .into_iter()
    .enumerate()
    {
        driver.click_text(toggle);
        driver.drag(center - delta, center + delta, Primary);
        assert_eq!(driver.runtime.engine.history.depth(), depth + i + 1);
        assert_contents(&driver, raster, fill);
    }
    let (layer, panels) = frame_panels(&driver).unwrap();
    assert_eq!(panels.len(), 4);
    let panel = panels.last().unwrap();
    assert!(panel.len() > 32);
    let [x0, y0, x1, y1] = panel_box(panel);
    let arena = &driver.runtime.engine.world.arena;
    let folder = doc::folder_of(arena, layer).unwrap();
    let mask = doc::mask_of(arena, folder).unwrap();
    let raster = doc::raster(arena, mask).unwrap();
    let sample = |u, v| {
        doc::cover(
            raster,
            (x0 + (x1 - x0) * u) as i64,
            (y0 + (y1 - y0) * v) as i64,
        )
    };
    assert_eq!(sample(0.5_f32, 0.5_f32), 1.0);
    assert_eq!(sample(0.05, 0.05), 0.0);
    assert!(raster.bytes().unwrap().iter().any(|a| (1..255).contains(a)));
    driver.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    assert_eq!(frame_panels(&driver).unwrap().1.len(), 3);
    assert_contents(&driver, false, true);
}

#[test]
fn polygon_frame_turns_only_after_the_drag_and_cancels_without_an_edit() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = properties("subtool.frame_border.Rectangle_Frame", "frame-polygon-turn");
    choose(&mut driver, "Rectangle", "Polygon");
    assert!(driver.rect_of("Number of sides").is_some());
    driver.click_text("Adjust angle after fixed");
    let center = paint_middle(&driver.runtime);
    let delta = vec2(84.0, 44.0);
    let depth = driver.runtime.engine.history.depth();
    driver.drag(center - delta, center + delta, Primary);
    assert!(frame_panels(&driver).is_none());
    driver.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    driver.drag(center - delta, center + delta, Primary);
    assert_eq!(driver.runtime.engine.history.depth(), depth);
    // A quarter turn clockwise takes the top vertex to the right.
    press_at(&mut driver, center + vec2(-delta.y, delta.x), Primary);
    let (_, panels) = frame_panels(&driver).unwrap();
    let panel = &panels[0];
    assert_eq!(panel.len(), 5);
    assert_eq!(panel[0][0], panel_box(panel)[2]);
    assert_eq!(driver.runtime.engine.history.depth(), depth + 1);
}

#[test]
fn smooth_polyline_frame_keeps_editable_anchors_and_mask() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = properties(
        "subtool.frame_border.Polyline_frame",
        "frame-polyline-curve",
    );
    choose(&mut driver, "Straight line", "Smooth");
    let center = paint_middle(&driver.runtime);
    let start = center - vec2(90.0, 60.0);
    for p in [
        start,
        center + vec2(75.0, -50.0),
        center + vec2(90.0, 60.0),
        center + vec2(-70.0, 50.0),
        start,
    ] {
        press_at(&mut driver, p, Primary);
    }
    let (layer, panels) = frame_panels(&driver).unwrap();
    let panel = &panels[0];
    assert!(panel.len() > 4);
    let mask = |driver: &PaintDriver| {
        let arena = &driver.runtime.engine.world.arena;
        let folder = doc::folder_of(arena, layer).unwrap();
        let id = doc::mask_of(arena, folder).unwrap();
        doc::raster(arena, id).unwrap().bytes().unwrap().to_vec()
    };
    let before = mask(&driver);
    driver.step(vec![key(egui::Key::O, egui::Modifiers::NONE)]);
    driver.drag(start, start + vec2(28.0, 22.0), Primary);
    let (_, after) = frame_panels(&driver).unwrap();
    let edited = &after[0];
    assert_ne!(edited[0], panel[0]);
    assert_ne!(edited[1], panel[1]);
    assert_eq!(edited[panel.len() / 2], panel[panel.len() / 2]);
    assert!(mask(&driver) != before);
    driver.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    assert!(mask(&driver) == before);
    assert_eq!(frame_panels(&driver).unwrap().1, panels);
}
