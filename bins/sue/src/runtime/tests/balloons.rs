//! Follow the speech balloon workflow through real canvas pointer events.
//! The editable words can be put on the page before or after the outline.

use super::*;
use sue_core::EntityId;
use sue_paint::{doc, manga};

fn page(driver: &PaintDriver) -> EntityId {
    driver
        .runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|app| app.focus())
        .unwrap()
}

fn choose(driver: &mut PaintDriver, tool: &str) {
    driver.command(tool);
    driver.settle(4);
}

fn click(driver: &mut PaintDriver, point: Pos2) {
    let mut events = click_at(point);
    for frame in 0..3 {
        driver.step(events(frame));
    }
    driver.settle(4);
}

fn mark(driver: &PaintDriver, name: &str) -> Pos2 {
    let buttons = sue_paint::shown_buttons(&driver.ctx);
    buttons
        .iter()
        .find(|(id, _)| id == name)
        .unwrap_or_else(|| panic!("Missing {name} in {buttons:?}"))
        .1
        .center()
}

fn words(driver: &mut PaintDriver, at: Pos2, content: &str) {
    choose(driver, "tool.pick.text");
    click(driver, at);
    driver.step(vec![
        key(egui::Key::End, egui::Modifiers::NONE),
        egui::Event::Text(content.into()),
    ]);
    driver.settle(4);
    let ok = mark(driver, "launcher.text.ok");
    click(driver, ok);
}

fn balloon(driver: &mut PaintDriver, middle: Pos2) {
    choose(driver, "tool.pick.balloon");
    let radius = vec2(100., 65.);
    driver.drag(
        middle - radius,
        middle + radius,
        egui::PointerButton::Primary,
    );
}

fn pair(driver: &PaintDriver, page: EntityId, content: &str) -> (EntityId, EntityId) {
    let arena = &driver.runtime.engine.world.arena;
    let layers = doc::layers(arena, page);
    let only = |class: &str| {
        let mut found = layers
            .iter()
            .enumerate()
            .filter(|(_, layer)| arena.get_by_id(layer.id).unwrap().class() == class);
        let (index, layer) = found.next().unwrap_or_else(|| panic!("missing {class}"));
        assert!(found.next().is_none(), "duplicate {class}");
        (index, layer.id)
    };
    let (i, balloon) = only(manga::BALLOON);
    let (j, text) = only(doc::TEXT);
    assert!(i < j);
    let relation = arena
        .relations()
        .get(balloon, "sue.paint.balloon_text", text)
        .unwrap();
    assert_eq!(
        relation.properties.get("balloon.shape").unwrap().as_i64(),
        Some(0)
    );
    assert!(
        arena
            .relations()
            .get(text, "sue.paint.text_balloon", balloon)
            .is_some()
    );
    assert_eq!(
        arena
            .get_by_id(text)
            .unwrap()
            .property("text.content")
            .unwrap()
            .as_str(),
        Some(content)
    );
    // A solid letter pixel remains visible over the opaque balloon.
    let ink = doc::raster(arena, text).unwrap();
    let sample = ink
        .bytes()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .position(|pixel| pixel[3] > 220)
        .unwrap() as u32;
    let (x, y) = (sample % ink.width(), sample / ink.width());
    let pixel = sue_paint::composite::render(arena, page, [x, y, x + 1, y + 1], Default::default());
    assert!(pixel[0] < 90, "letter covered: {pixel:?}");
    (balloon, text)
}

fn shapes(driver: &PaintDriver, balloon: EntityId) -> Vec<manga::Shape> {
    let entity = driver
        .runtime
        .engine
        .world
        .arena
        .get_by_id(balloon)
        .unwrap();
    manga::decode_shapes(entity.property(manga::SHAPES).unwrap().as_str().unwrap())
}

fn location(driver: &PaintDriver, text: EntityId) -> [f32; 2] {
    let entity = driver.runtime.engine.world.arena.get_by_id(text).unwrap();
    ["text.x", "text.y"].map(|key| entity.property(key).unwrap().as_f64().unwrap() as f32)
}

#[test]
fn words_first_stay_visible_and_editable_inside_a_balloon_and_save_as_a_pair() {
    let mut d = PaintDriver::new("speech-words-first");
    let page = page(&d);
    let middle = paint_middle(&d.runtime);
    let original = doc::layers(&d.runtime.engine.world.arena, page)
        .into_iter()
        .map(|layer| layer.id)
        .collect::<Vec<_>>();
    words(&mut d, middle, "Hi");
    let depth = d.runtime.engine.history.depth();
    balloon(&mut d, middle);
    let (body, text) = pair(&d, page, "Hi");
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    // The outline is the active layer. T still finds the same caption.
    words(&mut d, middle + vec2(10., 8.), "!");
    assert_eq!(pair(&d, page, "Hi!"), (body, text));
    choose(&mut d, "edit.undo");
    assert_eq!(pair(&d, page, "Hi"), (body, text));
    choose(&mut d, "edit.undo");
    let arena = &d.runtime.engine.world.arena;
    assert!(arena.get_by_id(body).is_err());
    assert!(arena.get_by_id(text).is_ok());
    assert!(
        arena
            .relations()
            .targets(text, "sue.paint.text_balloon")
            .is_empty()
    );
    choose(&mut d, "edit.redo");
    assert_eq!(pair(&d, page, "Hi"), (body, text));
    std::fs::create_dir_all(&d.root).unwrap();
    let path = d.root.join("speech.sue");
    d.runtime.save_project_to(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    d.runtime.open_project(&path, &bytes).unwrap();
    assert_eq!(pair(&d, page, "Hi"), (body, text));
    let remaining = doc::layers(&d.runtime.engine.world.arena, page)
        .into_iter()
        .map(|layer| layer.id)
        .filter(|id| *id != body && *id != text)
        .collect::<Vec<_>>();
    assert_eq!(remaining, original);
}

#[test]
fn balloon_first_moves_its_caption_and_edits_a_tail_in_independent_steps() {
    let mut d = PaintDriver::new("speech-balloon-first");
    let page = page(&d);
    let middle = paint_middle(&d.runtime);
    balloon(&mut d, middle);
    words(&mut d, middle, "Hi");
    let (body, text) = pair(&d, page, "Hi");
    let before = shapes(&d, body);
    let start = location(&d, text);
    assert_eq!(before.len(), 1);
    choose(&mut d, "tool.operation");
    let depth = d.runtime.engine.history.depth();
    let from = middle - vec2(60., 0.);
    d.drag(from, from + vec2(32., 14.), egui::PointerButton::Primary);
    let moved = shapes(&d, body);
    let [x, y] = location(&d, text);
    let [x0, y0, _, _] = before[0].bounds();
    let [x1, y1, _, _] = moved[0].bounds();
    assert!(x1 > x0 && y1 > y0);
    assert!((x - start[0] - (x1 - x0)).abs() < 0.1);
    assert!((y - start[1] - (y1 - y0)).abs() < 0.1);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    choose(&mut d, "edit.undo");
    assert_eq!(location(&d, text), start);
    assert_eq!(shapes(&d, body), before);
    choose(&mut d, "tool.pick.balloon");
    for _ in 0..7 {
        choose(&mut d, "tool.next_sub");
    }
    d.drag(
        middle,
        middle + vec2(130., 85.),
        egui::PointerButton::Primary,
    );
    let with_tail = shapes(&d, body);
    assert!(matches!(
        with_tail.as_slice(),
        [manga::Shape::Ellipse(_), manga::Shape::Tail(_)]
    ));
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    choose(&mut d, "tool.operation");
    let tip = mark(&d, "mark.balloon.tip.1");
    d.drag(tip, tip - vec2(35., 4.), egui::PointerButton::Primary);
    let changed = shapes(&d, body);
    assert_eq!(changed[0], with_tail[0]);
    assert_ne!(changed[1], with_tail[1]);
    assert_eq!(location(&d, text), start);
    assert_eq!(d.runtime.engine.history.depth(), depth + 2);
    choose(&mut d, "edit.undo");
    assert_eq!(shapes(&d, body), with_tail);
    choose(&mut d, "edit.undo");
    assert_eq!(shapes(&d, body), before);
    assert_eq!(pair(&d, page, "Hi"), (body, text));
}
