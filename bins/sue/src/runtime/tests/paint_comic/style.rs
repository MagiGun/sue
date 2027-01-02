use super::super::paint_anim::{fill, right_of};
use super::*;
use sue_core::{Arena, EntityId, SueFile};
use sue_paint::{
    doc,
    manga::{
        self,
        style::{self, Style},
    },
};

fn lines(arena: &Arena, layer: EntityId) -> Vec<Style> {
    let entity = arena.get_by_id(layer).unwrap();
    let panels = manga::decode_panels(entity.property(manga::PANELS).unwrap().as_str().unwrap());
    style::read(entity, panels.len())
}

fn split(driver: &mut PaintDriver) -> (EntityId, Pos2) {
    test_gutters(driver, 12, 37);
    driver.command("layer.new.frame");
    driver.settle(4);
    driver.click_text("OK");
    driver.command("subtool.frame_border.Frame_Border_Division");
    driver.settle(4);
    let mid = paint_middle(&driver.runtime);
    driver.drag(
        mid - vec2(0.0, 60.0),
        mid + vec2(0.0, 60.0),
        egui::PointerButton::Primary,
    );
    let (line, panels) = frame_panels(driver).unwrap();
    assert_eq!(panels.len(), 2);
    driver.step(vec![key(egui::Key::O, egui::Modifiers::NONE)]);
    press_at(driver, mid - vec2(90.0, 0.0), egui::PointerButton::Primary);
    driver.click_text("Tool Property");
    (line, mid)
}

/// Comic Frames, 7:16 and 8:37. Change one border in a shared folder.
#[test]
fn object_edits_one_panels_width_color_and_anti_aliasing() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = PaintDriver::new("frame-object-style");
    let (line, _) = split(&mut driver);
    let original = lines(&driver.runtime.engine.world.arena, line);
    let depth = driver.runtime.engine.history.depth();
    assert!(driver.rect_of("Keep gutters aligned").is_some());
    fill(&mut driver, "Brush size", "12");
    fill(&mut driver, "Line color", "#ca2810");
    let aa = right_of(&driver, "Anti-aliasing").center();
    press_at(&mut driver, aa, egui::PointerButton::Primary);
    driver.click_text("Medium");
    driver.settle(4);
    let edited = Style {
        width: 12.0,
        edge: 1.5,
        color: [202, 40, 16],
    };
    let expected = [edited, original[1]];
    let arena = &driver.runtime.engine.world.arena;
    assert_eq!(lines(arena, line), expected);
    assert_eq!(driver.runtime.engine.history.depth(), depth + 3);
    let mut saved = SueFile::new();
    saved.set_arena(arena);
    let loaded = SueFile::from_bytes(&saved.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(lines(&loaded, line), expected);
    let raster = doc::raster(&loaded, line).unwrap();
    let pixels = raster.bytes().unwrap();
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| *p == [202, 40, 16, 255])
    );
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| *p == [0, 0, 0, 255])
    );
    for _ in 0..3 {
        driver.command("edit.undo");
    }
    driver.settle(4);
    let arena = &driver.runtime.engine.world.arena;
    assert_eq!(lines(arena, line), original);
    assert!(
        arena
            .get_by_id(line)
            .unwrap()
            .property(style::STYLES)
            .is_none()
    );
    for _ in 0..3 {
        driver.command("edit.redo");
    }
    driver.settle(4);
    let arena = &driver.runtime.engine.world.arena;
    assert_eq!(lines(arena, line), expected);
    assert_eq!(doc::raster(arena, line).unwrap().bytes(), Some(pixels));
}

#[test]
fn moving_a_corner_keeps_the_panels_own_line() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = PaintDriver::new("frame-styled-corner");
    let mid = paint_middle(&driver.runtime);
    let start = mid - vec2(140.0, 95.0);
    frame_from(&mut driver, start, mid + vec2(140.0, 95.0));
    let (line, original) = frame_panels(&driver).unwrap();
    driver.step(vec![key(egui::Key::O, egui::Modifiers::NONE)]);
    press_at(&mut driver, mid, egui::PointerButton::Primary);
    driver.click_text("Tool Property");
    fill(&mut driver, "Brush size", "9");
    let saved = lines(&driver.runtime.engine.world.arena, line);
    assert_eq!(saved[0].width, 9.0);
    driver.drag(
        start,
        start + vec2(28.0, 21.0),
        egui::PointerButton::Primary,
    );
    let (_, moved) = frame_panels(&driver).unwrap();
    assert_ne!(moved, original);
    assert_eq!(lines(&driver.runtime.engine.world.arena, line), saved);
    driver.command("edit.undo");
    driver.settle(4);
    assert_eq!(frame_panels(&driver).unwrap().1, original);
    assert_eq!(lines(&driver.runtime.engine.world.arena, line), saved);
}

#[test]
fn panel_ink_follows_equal_and_independent_divisions() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = PaintDriver::new("frame-style-cuts");
    let (line, mid) = split(&mut driver);
    fill(&mut driver, "Line color", "#1046d2");
    let before = lines(&driver.runtime.engine.world.arena, line);
    assert_eq!(before[0].color, [16, 70, 210]);
    driver.command("layer.frame.divide_equally");
    driver.settle(6);
    driver.click_text("OK");
    driver.settle(4);
    assert_eq!(
        lines(&driver.runtime.engine.world.arena, line),
        [before[0], before[0], before[1]]
    );
    driver.command("layer.frame.combine");
    driver.settle(4);
    assert_eq!(lines(&driver.runtime.engine.world.arena, line), before);
    driver.command("subtool.frame_border.Divide_Frame_Folder");
    driver.settle(4);
    driver.drag(
        mid - vec2(130.0, 0.0),
        mid - vec2(50.0, 0.0),
        egui::PointerButton::Primary,
    );
    let (copy, _) = frame_panels(&driver).unwrap();
    assert_ne!(copy, line);
    let arena = &driver.runtime.engine.world.arena;
    assert_eq!(lines(arena, copy), [before[0]]);
    assert_eq!(lines(arena, line), before);
    driver.command("edit.undo");
    driver.settle(4);
    let arena = &driver.runtime.engine.world.arena;
    assert!(arena.get_by_id(copy).is_err());
    assert_eq!(lines(arena, line), before);
}
