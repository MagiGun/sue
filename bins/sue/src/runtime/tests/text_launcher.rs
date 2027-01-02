//! The Text tool's launcher is available from the first click, before
//! there is a text layer, and while revising the same layer later.

use super::*;
use sue_core::EntityId;

fn click(driver: &mut PaintDriver, point: Pos2) {
    let mut events = click_at(point);
    for frame in 0..3 {
        driver.step(events(frame));
    }
    driver.settle(5);
}

fn button(driver: &PaintDriver, id: &str) -> egui::Rect {
    let buttons = sue_paint::shown_buttons(&driver.ctx);
    buttons
        .iter()
        .find(|(what, _)| what == id)
        .unwrap_or_else(|| panic!("{id} missing from {buttons:?}"))
        .1
}

fn tap(driver: &mut PaintDriver, id: &str) {
    let at = button(driver, id).center();
    click(driver, at);
}

fn texts(driver: &PaintDriver) -> Vec<(EntityId, String)> {
    let arena = &driver.runtime.engine.world.arena;
    let picture = driver
        .runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|app| app.focus())
        .unwrap();
    sue_paint::doc::layers(arena, picture)
        .iter()
        .filter_map(|layer| {
            let entity = arena.get_by_id(layer.id).ok()?;
            let content = entity.property("text.content")?.as_str()?;
            Some((layer.id, content.to_owned()))
        })
        .collect()
}

fn pixels(driver: &PaintDriver, layer: EntityId) -> &[u8] {
    sue_paint::doc::raster(&driver.runtime.engine.world.arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
}

#[test]
fn text_launcher_wrench_and_cancel_do_not_create_a_layer() {
    let mut driver = PaintDriver::new("text-launcher-new");
    let start = driver.runtime.engine.history.depth();
    driver.step(vec![key(egui::Key::T, egui::Modifiers::NONE)]);
    let middle = paint_middle(&driver.runtime);
    click(&mut driver, middle);
    let detail = button(&driver, "launcher.text.detail");
    let ok = button(&driver, "launcher.text.ok");
    let cancel = button(&driver, "launcher.text.cancel");
    assert!(detail.right() <= ok.left() && ok.right() <= cancel.left());
    assert!(ok.top() > middle.y);
    driver.step(vec![egui::Event::Text("Not yet".into())]);
    driver.settle(3);
    tap(&mut driver, "launcher.text.detail");
    let palette = sue_paint::palette_place(&driver.ctx, "sub_tool_detail").unwrap();
    assert!(!palette.intersects(button(&driver, "launcher.text.detail")));
    assert!(texts(&driver).is_empty());
    tap(&mut driver, "launcher.text.detail");
    assert!(sue_paint::palette_place(&driver.ctx, "sub_tool_detail").is_none());
    tap(&mut driver, "launcher.text.cancel");
    assert_eq!(driver.runtime.engine.history.depth(), start);
    assert!(texts(&driver).is_empty());
    assert!(!driver.ctx.text_edit_focused());
    assert!(
        !sue_paint::shown_buttons(&driver.ctx)
            .iter()
            .any(|(id, _)| id.starts_with("launcher.text."))
    );
}

#[test]
fn text_launcher_restores_the_exact_pixels_on_cancel_and_records_ok_once() {
    let mut driver = PaintDriver::new("text-launcher-edit");
    driver.command("tool.pick.text");
    driver.settle(4);
    let start = driver.runtime.engine.history.depth();
    let middle = paint_middle(&driver.runtime);
    click(&mut driver, middle);
    driver.step(vec![egui::Event::Text("Light".into())]);
    driver.settle(3);
    tap(&mut driver, "launcher.text.ok");
    let words = texts(&driver);
    assert_eq!(words.len(), 1);
    let layer = words[0].0;
    assert_eq!(words[0].1, "Light");
    let before = pixels(&driver, layer).to_vec();
    assert!(before.iter().any(|&b| b != 0));
    assert_eq!(driver.runtime.engine.history.depth(), start + 1);
    button(&driver, "launcher.text.edit");

    let edit = |d: &mut PaintDriver, suffix: &str| {
        click(d, middle + vec2(10.0, 8.0));
        d.step(vec![
            key(egui::Key::End, egui::Modifiers::NONE),
            egui::Event::Text(suffix.to_owned()),
        ]);
        d.settle(4);
        assert_eq!(texts(d), words);
        assert!(pixels(d, layer).iter().all(|&b| b == 0));
    };
    edit(&mut driver, " discarded");
    tap(&mut driver, "launcher.text.cancel");
    assert_eq!(driver.runtime.engine.history.depth(), start + 1);
    assert_eq!(texts(&driver), words);
    assert!(pixels(&driver, layer) == before);
    edit(&mut driver, " house");
    tap(&mut driver, "launcher.text.ok");
    assert_eq!(texts(&driver), vec![(layer, "Light house".to_owned())]);
    assert_eq!(driver.runtime.engine.history.depth(), start + 2);
    driver.command("edit.undo");
    driver.settle(4);
    assert_eq!(texts(&driver), words);
    assert!(pixels(&driver, layer) == before);
}

#[test]
fn text_launcher_respects_view_switch_and_keeps_escape_commit() {
    let mut driver = PaintDriver::new("text-launcher-switch");
    driver.command("view.text_launcher");
    driver.command("tool.pick.text");
    driver.settle(4);
    let middle = paint_middle(&driver.runtime);
    click(&mut driver, middle);
    driver.step(vec![egui::Event::Text("Hello".into())]);
    assert!(
        !sue_paint::shown_buttons(&driver.ctx)
            .iter()
            .any(|(id, _)| id.starts_with("launcher.text."))
    );
    driver.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    driver.settle(3);
    assert_eq!(texts(&driver)[0].1, "Hello");
}
