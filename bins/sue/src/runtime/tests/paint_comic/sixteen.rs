//! Frames and balloons of a picture of 16 bits a channel: what they draw
//! keeps them, and every edit undoes and redoes exactly.

use super::super::paint_3d::arena_bytes;
use super::boundaries::nearest;
use super::*;
use egui::{Event, Key, Modifiers, PointerButton};
use sue_paint::{depth, doc, manga};

#[test]
fn frames_and_balloons_of_16_bits_keep_them_and_undo_exactly() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = PaintDriver::new("comic-sixteen");
    driver.command("edit.canvas_properties");
    driver.settle(6);
    driver.click_text("16 bit");
    driver.click_text("OK");
    test_gutters(&mut driver, 12, 37);
    driver.command("layer.new.frame");
    driver.settle(4);
    driver.click_text("OK");
    let middle = paint_middle(&driver.runtime);
    let page = shown_page(&driver).unwrap();
    // Each drag is one step that comes back bit for bit.
    let edit = |driver: &mut PaintDriver, a: Pos2, b: Pos2| {
        let steps = driver.runtime.engine.history.depth();
        let before = arena_bytes(driver);
        driver.drag(a, b, PointerButton::Primary);
        driver.settle(3);
        assert_eq!(driver.runtime.engine.history.depth(), steps + 1);
        let after = arena_bytes(driver);
        assert!(after != before);
        for (command, expected) in [("edit.undo", &before), ("edit.redo", &after)] {
            driver.command(command);
            driver.settle(3);
            assert!(arena_bytes(driver) == *expected, "{command}");
        }
    };
    driver.command("subtool.frame_border.Divide_Frame_Folder");
    driver.settle(4);
    let slant = vec2(25.0, 60.0);
    edit(&mut driver, middle - slant, middle + slant);
    driver.step(vec![key(Key::O, Modifiers::NONE)]);
    press_at(
        &mut driver,
        middle - vec2(100.0, 0.0),
        PointerButton::Primary,
    );
    let border = nearest(&driver, "mark.frame-edge-", middle);
    edit(&mut driver, border, border + vec2(40.0, 11.0));
    driver.command("tool.pick.balloon");
    driver.settle(4);
    let radius = vec2(100.0, 65.0);
    edit(&mut driver, middle - radius, middle + radius);
    driver.command("tool.pick.text");
    driver.settle(4);
    press_at(&mut driver, middle, PointerButton::Primary);
    driver.step(vec![Event::Text("Hi".to_owned())]);
    driver.step(vec![key(Key::Enter, Modifiers::COMMAND)]);
    driver.command("tool.operation");
    driver.settle(4);
    let body = middle - vec2(70.0, 0.0);
    edit(&mut driver, body, body + vec2(32.0, 14.0));
    let arena = &driver.runtime.engine.world.arena;
    assert!(depth::is_deep(arena, page));
    let mut drawn = 0;
    for info in doc::layers(arena, page) {
        let class = arena.get_by_id(info.id).unwrap().class();
        if matches!(class, manga::FRAME | manga::BALLOON) {
            let fine = doc::raster(arena, info.id).unwrap().fine();
            let between = fine.expect("16 bits").iter().filter(|part| **part != 0);
            assert!(between.count() > 100, "{class} has finer edges");
            drawn += 1;
        }
    }
    assert_eq!(drawn, 3, "two frames and a balloon");
}
