//! Sue Paint's canvas feedback, driven through real frames: the brush
//! size shown where a Ctrl and Alt drag began, the size and the opacity
//! shown at the pointer for a moment after a key changed them, the
//! eyedropper's color from before the press that Esc puts back, and the
//! cursor over a transform box's corner.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton};

/// One frame with `events` while `held` are held (the keyboard's state,
/// as a window reports it beside its events): what it draws, and the
/// cursor it asks for.
fn frame(
    driver: &mut PaintDriver,
    events: Vec<Event>,
    held: Modifiers,
) -> (Vec<(String, egui::Rect)>, egui::CursorIcon) {
    let mut events = events;
    events.insert(0, Event::ModifiersChanged(held));
    let raw = next_frame_input(&driver.ctx, events);
    driver.now += Duration::from_millis(16);
    let runtime = &mut driver.runtime;
    let now = driver.now;
    let output = driver
        .ctx
        .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
    let found = text_rects(&output);
    let cursor = output.platform_output.cursor_icon;
    output.drop_without_applying_deltas();
    driver.texts.clone_from(&found);
    (found, cursor)
}

/// A press or release of the main button at `pos` with `held`.
fn button(pos: Pos2, pressed: bool, held: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: held,
    }
}

/// A key coming down or up.
fn key_event(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

/// The middle of the canvas, where the picture lies.
fn canvas_middle(driver: &PaintDriver) -> Pos2 {
    driver.runtime.shell.page_rect().center()
}

/// A readout drawn within `near` points of `at` (its plate's middle),
/// ending in `unit`: its text and rect.
fn readout_near(
    texts: &[(String, egui::Rect)],
    at: Pos2,
    near: f32,
    unit: &str,
) -> Option<(String, egui::Rect)> {
    texts
        .iter()
        .filter(|(text, rect)| {
            text.ends_with(unit)
                && (rect.center().y - at.y).abs() < 24.0
                && (rect.center().x - at.x).abs() < near
        })
        .min_by(|a, b| {
            (a.1.center().x - at.x)
                .abs()
                .total_cmp(&(b.1.center().x - at.x).abs())
        })
        .cloned()
}

/// The number at the start of a readout's text.
fn value_of(text: &str) -> f32 {
    text.split_whitespace()
        .next()
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("a number in {text:?}"))
}

#[test]
fn the_brush_size_shows_where_the_ctrl_alt_drag_began() {
    let mut driver = PaintDriver::new("paint-feedback-size");
    driver.command("tool.pick.pen");
    driver.settle(4);
    let anchor = canvas_middle(&driver) + vec2(-120.0, 40.0);
    let sizing = Modifiers::CTRL | Modifiers::ALT;
    frame(&mut driver, vec![Event::PointerMoved(anchor)], sizing);
    let (texts, cursor) = frame(&mut driver, vec![button(anchor, true, sizing)], sizing);
    let (text, _) = readout_near(&texts, anchor, 160.0, " px")
        .unwrap_or_else(|| panic!("the size shows beside the press: {texts:?}"));
    let before = value_of(&text);
    assert_eq!(cursor, egui::CursorIcon::ResizeHorizontal);
    // 120 points right: e times as large, and the number stays beside
    // where the drag began, not beside the pointer.
    let mut last = Vec::new();
    for step in 1..=10 {
        let at = anchor + vec2(12.0 * step as f32, 0.0);
        last = frame(&mut driver, vec![Event::PointerMoved(at)], sizing).0;
    }
    let pointer = anchor + vec2(120.0, 0.0);
    let (text, rect) = readout_near(&last, anchor, 400.0, " px")
        .unwrap_or_else(|| panic!("the size still shows: {last:?}"));
    let grown = value_of(&text);
    let e = std::f32::consts::E;
    assert!(
        (grown / before - e).abs() < 0.05 * e,
        "{before} grew by e: {grown}"
    );
    let radius = grown * 0.5;
    assert!(
        rect.left() < anchor.x + radius * 4.0 + 40.0 && rect.left() > anchor.x,
        "the number is beside the outline at the press ({anchor:?}), not the pointer ({pointer:?}): {rect:?}"
    );
    // Shift held: ten times finer.
    let fine = sizing | Modifiers::SHIFT;
    for step in 1..=10 {
        let at = pointer + vec2(12.0 * step as f32, 0.0);
        last = frame(&mut driver, vec![Event::PointerMoved(at)], fine).0;
    }
    let (text, _) = readout_near(&last, anchor, 400.0, " px").expect("the size shows");
    let finer = value_of(&text);
    assert!(
        (finer / grown - 0.1_f32.exp()).abs() < 0.02,
        "{grown} grew by a tenth of e's power with Shift: {finer}"
    );
    // Let go: the number goes.
    let end = pointer + vec2(120.0, 0.0);
    frame(&mut driver, vec![button(end, false, fine)], fine);
    let (texts, _) = frame(&mut driver, Vec::new(), Modifiers::NONE);
    assert!(
        readout_near(&texts, anchor, 400.0, " px").is_none(),
        "no readout once let go: {texts:?}"
    );
}

#[test]
fn a_bracket_shows_the_size_at_the_pointer_for_a_moment() {
    let mut driver = PaintDriver::new("paint-feedback-bracket");
    driver.command("tool.pick.pen");
    driver.settle(4);
    let pointer = canvas_middle(&driver) + vec2(60.0, -30.0);
    frame(
        &mut driver,
        vec![Event::PointerMoved(pointer)],
        Modifiers::NONE,
    );
    frame(
        &mut driver,
        vec![key_event(Key::CloseBracket, true)],
        Modifiers::NONE,
    );
    let (texts, _) = frame(
        &mut driver,
        vec![key_event(Key::CloseBracket, false)],
        Modifiers::NONE,
    );
    assert!(
        readout_near(&texts, pointer, 300.0, " px").is_some(),
        "] shows the size at the pointer: {texts:?}"
    );
    // 600 ms on, it has gone, with no fading in between.
    let mut texts = Vec::new();
    for _ in 0..45 {
        texts = frame(&mut driver, Vec::new(), Modifiers::NONE).0;
    }
    assert!(
        readout_near(&texts, pointer, 300.0, " px").is_none(),
        "the readout has gone: {texts:?}"
    );
}

#[test]
fn the_opacity_commands_step_by_five_and_show_it() {
    let mut driver = PaintDriver::new("paint-feedback-opacity");
    driver.command("tool.pick.pen");
    driver.settle(4);
    let pointer = canvas_middle(&driver);
    frame(
        &mut driver,
        vec![Event::PointerMoved(pointer)],
        Modifiers::NONE,
    );
    driver.command("tool.opacity_down");
    driver.command("tool.opacity_down");
    let (texts, _) = frame(&mut driver, Vec::new(), Modifiers::NONE);
    assert!(
        texts.iter().any(|(text, _)| text == "90 %"),
        "twice from 100 is 90, shown on the canvas: {texts:?}"
    );
    driver.command("tool.opacity_up");
    let (texts, _) = frame(&mut driver, Vec::new(), Modifiers::NONE);
    assert!(texts.iter().any(|(text, _)| text == "95 %"), "{texts:?}");
    // No default key: Ctrl+[ stays the layer's Move Down.
    let registry = sue_paint::registry();
    for name in ["tool.opacity_down", "tool.opacity_up"] {
        let (entry, _) = registry.find(name).expect("registered");
        assert!(entry.chords.is_empty(), "{name}: no default key");
    }
}

/// The drawing color's hex code, as Color Settings shows it.
fn drawing_hex(driver: &mut PaintDriver) -> String {
    driver.command("color.settings");
    driver.settle(4);
    let hex = driver
        .texts
        .iter()
        .find(|(text, _)| text.starts_with('#') && text.len() == 7)
        .map(|(text, _)| text.clone())
        .unwrap_or_else(|| panic!("a hex code shows: {:?}", driver.texts));
    driver.click_text("Cancel");
    driver.settle(2);
    hex
}

#[test]
fn esc_while_picking_puts_the_color_from_before_back() {
    let mut driver = PaintDriver::new("paint-feedback-pick");
    // A black layer over the whole picture, then white to draw with.
    driver.command("layer.new");
    driver.command("select.all");
    driver.command("edit.fill");
    driver.command("select.none");
    driver.command("color.swap");
    driver.command("tool.eyedropper");
    driver.settle(4);
    let before = drawing_hex(&mut driver);
    assert_ne!(before, "#000000", "the sub color is not black");
    let at = canvas_middle(&driver);
    // Pressed and dragged: the black is picked as it goes, then Esc.
    frame(&mut driver, vec![Event::PointerMoved(at)], Modifiers::NONE);
    let (_, cursor) = frame(
        &mut driver,
        vec![button(at, true, Modifiers::NONE)],
        Modifiers::NONE,
    );
    for step in 1..=5 {
        let to = at + vec2(10.0 * step as f32, 0.0);
        frame(&mut driver, vec![Event::PointerMoved(to)], Modifiers::NONE);
    }
    assert_eq!(cursor, egui::CursorIcon::Crosshair);
    frame(
        &mut driver,
        vec![key_event(Key::Escape, true)],
        Modifiers::NONE,
    );
    let to = at + vec2(50.0, 0.0);
    frame(
        &mut driver,
        vec![button(to, false, Modifiers::NONE)],
        Modifiers::NONE,
    );
    driver.settle(2);
    assert_eq!(drawing_hex(&mut driver), before, "Esc put the color back");
    // Pressed, dragged and let go: the black stays.
    frame(&mut driver, vec![Event::PointerMoved(at)], Modifiers::NONE);
    frame(
        &mut driver,
        vec![button(at, true, Modifiers::NONE)],
        Modifiers::NONE,
    );
    frame(&mut driver, vec![Event::PointerMoved(to)], Modifiers::NONE);
    frame(
        &mut driver,
        vec![button(to, false, Modifiers::NONE)],
        Modifiers::NONE,
    );
    driver.settle(2);
    assert_eq!(drawing_hex(&mut driver), "#000000", "the release keeps it");
}

/// Where the last frame drew the canvas mark `id`.
fn mark(driver: &PaintDriver, id: &str) -> Option<Pos2> {
    sue_paint::shown_buttons(&driver.ctx)
        .into_iter()
        .find(|(found, _)| found == id)
        .map(|(_, rect)| rect.center())
}

#[test]
fn a_transform_corner_under_the_pointer_shows_a_diagonal_resize() {
    let mut driver = PaintDriver::new("paint-feedback-handle");
    driver.command("layer.new");
    driver.command("select.all");
    driver.command("edit.fill");
    driver.command("edit.transform.scale");
    driver.settle(4);
    // The bar of the transform's settings lies over its top left, so
    // the lower corners are hovered, 10 points inward (the picture may
    // fill the view): still within a mouse's reach.
    let corner = mark(&driver, "mark.transform.corner.2").expect("the lower right corner");
    let near = corner + vec2(-7.0, -7.0);
    frame(
        &mut driver,
        vec![Event::PointerMoved(near)],
        Modifiers::NONE,
    );
    let (_, cursor) = frame(&mut driver, Vec::new(), Modifiers::NONE);
    assert_eq!(cursor, egui::CursorIcon::ResizeNwSe);
    let corner = mark(&driver, "mark.transform.corner.3").expect("the lower left corner");
    let near = corner + vec2(7.0, -7.0);
    frame(
        &mut driver,
        vec![Event::PointerMoved(near)],
        Modifiers::NONE,
    );
    let (_, cursor) = frame(&mut driver, Vec::new(), Modifiers::NONE);
    assert_eq!(cursor, egui::CursorIcon::ResizeNeSw);
    // Inside the box moves it.
    let inside = canvas_middle(&driver);
    frame(
        &mut driver,
        vec![Event::PointerMoved(inside)],
        Modifiers::NONE,
    );
    let (_, cursor) = frame(&mut driver, Vec::new(), Modifiers::NONE);
    assert_eq!(cursor, egui::CursorIcon::Move);
    driver.command("edit.transform.cancel");
}
