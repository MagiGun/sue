//! The Navigator's and the status strip's zoom and rotation dials, driven
//! through real frames: a drag turns the canvas, the middle buttons reset
//! it or fit it, the wheel and the keys step it, Ctrl snaps it, and the
//! buttons at the dials' corners still run their View commands.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton};

/// The window's title: it carries the zoom ("... 65.3%) - Sue").
fn zoom(driver: &PaintDriver) -> f32 {
    let title = driver
        .runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|applet| applet.window_title(&driver.runtime.engine.world.arena))
        .expect("Sue Paint names its window");
    title
        .split_whitespace()
        .find_map(|word| {
            word.trim_end_matches(')')
                .strip_suffix('%')?
                .parse::<f32>()
                .ok()
        })
        .unwrap_or_else(|| panic!("a zoom in {title:?}"))
}

/// The view's turn, as the Navigator's number under its angle dial
/// shows it: the number before the degree sign right of the palette's
/// tab.
fn rotation(driver: &PaintDriver) -> f32 {
    let texts = &driver.texts;
    let navigator = driver.rect_of("Navigator").expect("the Navigator shows");
    let degree = texts
        .iter()
        .filter(|(text, rect)| {
            text == "\u{b0}" && rect.top() > navigator.bottom() && rect.left() > navigator.left()
        })
        .map(|(_, rect)| *rect)
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap_or_else(|| panic!("the Navigator's degree sign: {texts:?}"));
    texts
        .iter()
        .filter(|(_, rect)| (rect.center().y - degree.center().y).abs() < 2.0)
        .filter(|(_, rect)| rect.right() <= degree.left() + 1.0)
        .max_by(|a, b| a.1.right().total_cmp(&b.1.right()))
        .and_then(|(text, _)| text.trim().parse::<f32>().ok())
        .unwrap_or_else(|| panic!("the Navigator's rotation: {texts:?}"))
}

/// Where the last frame drew the dial whose id is `Id::unique(salt)`.
fn dial(driver: &PaintDriver, salt: impl std::hash::Hash + std::fmt::Debug) -> egui::Rect {
    driver
        .ctx
        .read_response(egui::Id::unique(salt))
        .expect("the dial was drawn")
        .rect
}

/// One frame with `events` while `held` are held.
fn step_held(driver: &mut PaintDriver, mut events: Vec<Event>, held: Modifiers) {
    events.insert(0, Event::ModifiersChanged(held));
    driver.step(events);
}

/// Presses at the first of `path`, moves along it and lets go at its
/// last, holding `held`; then lets the view settle.
fn drag_along(driver: &mut PaintDriver, path: &[Pos2], held: Modifiers) {
    let edge = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: held,
    };
    step_held(driver, vec![Event::PointerMoved(path[0])], held);
    step_held(driver, vec![edge(path[0], true)], held);
    for at in &path[1..] {
        step_held(driver, vec![Event::PointerMoved(*at)], held);
    }
    let end = *path.last().unwrap();
    step_held(driver, vec![edge(end, false)], held);
    step_held(
        driver,
        vec![Event::ModifiersChanged(Modifiers::NONE)],
        Modifiers::NONE,
    );
    driver.settle(30);
}

/// A path a `turn` of degrees clockwise round `rect`'s middle, from its
/// top, at `reach` of its radius.
fn around(rect: egui::Rect, turn: f32, reach: f32) -> Vec<Pos2> {
    let radius = rect.width() / 2.0 * reach;
    (0..=24)
        .map(|step| {
            let angle = (turn * step as f32 / 24.0).to_radians();
            rect.center() + vec2(angle.sin(), -angle.cos()) * radius
        })
        .collect()
}

/// A click at `at`, then frames for the view to settle.
fn click(driver: &mut PaintDriver, at: Pos2) {
    let press = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    driver.step(vec![Event::PointerMoved(at)]);
    driver.step(vec![press(true)]);
    driver.step(vec![press(false)]);
    driver.settle(30);
}

/// The wheel turned `notches` away (up) over `at`, once the pointer has
/// rested there.
fn wheel(driver: &mut PaintDriver, at: Pos2, notches: f32) {
    driver.step(vec![Event::PointerMoved(at)]);
    // Rest: the dial takes the wheel only after a fifth of a second.
    driver.settle(20);
    driver.step(vec![Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, notches),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }]);
    driver.settle(10);
}

#[test]
fn the_navigators_angle_dial_turns_the_canvas_and_its_middle_resets_it() {
    let mut driver = PaintDriver::new("dials-turn");
    driver.settle(2);
    assert_eq!(rotation(&driver), 0.0);
    let turn = dial(&driver, "sue-paint-nav-turn-dial");
    // A quarter turn round the dial, from its top: no jump on the press.
    drag_along(&mut driver, &around(turn, 90.0, 0.8), Modifiers::NONE);
    let turned = rotation(&driver);
    assert!((turned - 90.0).abs() < 2.0, "a quarter turn: {turned}");
    // Ctrl snaps to 15 degree steps.
    drag_along(&mut driver, &around(turn, 37.0, 0.8), Modifiers::CTRL);
    let snapped = rotation(&driver);
    assert!(
        (snapped / 15.0 - (snapped / 15.0).round()).abs() < 0.01,
        "a step of 15: {snapped}"
    );
    // The middle button: Reset Rotation.
    click(&mut driver, turn.center());
    assert_eq!(rotation(&driver), 0.0);
    // The wheel steps it a degree a notch.
    wheel(
        &mut driver,
        turn.center() + vec2(turn.width() * 0.4, 0.0),
        2.0,
    );
    assert_eq!(rotation(&driver), 2.0);
    // The keys, while it holds focus.
    driver
        .ctx
        .memory_mut(|memory| memory.request_focus(egui::Id::unique("sue-paint-nav-turn-dial")));
    driver.settle(2);
    driver.step(vec![key(Key::ArrowRight, Modifiers::NONE)]);
    driver.settle(4);
    assert_eq!(rotation(&driver), 3.0);
}

#[test]
fn the_navigators_knob_zooms_and_its_middle_fits_or_shows_100_percent() {
    let mut driver = PaintDriver::new("dials-zoom");
    driver.settle(2);
    let knob = dial(&driver, "sue-paint-nav-zoom-dial");
    // Fit to the window first, so the middle goes to 100%.
    driver.command("view.fit");
    driver.settle(30);
    let fitted = zoom(&driver);
    click(&mut driver, knob.center());
    assert_eq!(zoom(&driver), 100.0, "from Fit, the middle shows 100%");
    click(&mut driver, knob.center());
    assert!(
        (zoom(&driver) - fitted).abs() < 0.2,
        "and from 100% it fits again: {} {fitted}",
        zoom(&driver)
    );
    // Up zooms in, with no jump on the press.
    let before = zoom(&driver);
    let from = knob.center() + vec2(knob.width() * 0.4, 0.0);
    let path: Vec<Pos2> = (0..=10)
        .map(|step| from - vec2(0.0, 5.0 * step as f32))
        .collect();
    drag_along(&mut driver, &path, Modifiers::NONE);
    let up = zoom(&driver);
    assert!(up > before * 1.2, "{before} then {up}");
    // Ctrl snaps to the stops.
    drag_along(&mut driver, &path, Modifiers::CTRL);
    let snapped = zoom(&driver);
    assert!(
        sue_paint_stops().contains(&f64::from(snapped)),
        "a stop: {snapped}"
    );
    // The wheel steps it as Zoom In does.
    let before = zoom(&driver);
    wheel(&mut driver, from, 1.0);
    assert!(
        zoom(&driver) > before * 1.2,
        "{before} then {}",
        zoom(&driver)
    );
}

/// The stops of the zoom knob, in percent.
fn sue_paint_stops() -> Vec<f64> {
    vec![12.5, 25.0, 50.0, 100.0, 200.0, 400.0, 800.0, 1600.0, 3200.0]
}

#[test]
fn the_buttons_at_the_dials_corners_run_their_commands() {
    let mut driver = PaintDriver::new("dials-buttons");
    driver.settle(2);
    let turn = dial(&driver, "sue-paint-nav-turn-dial");
    let density = sue_wm::ui::Density::Compact;
    let (side, gap) = (density.icon_button(), density.gap());
    // Lower right: Rotate Right, a step of 15 degrees.
    let right = egui::pos2(turn.right() + gap + side / 2.0, turn.bottom() - side / 2.0);
    click(&mut driver, right);
    assert_eq!(rotation(&driver), 15.0);
    // Lower left: Rotate Left, back.
    let left = egui::pos2(turn.left() - gap - side / 2.0, turn.bottom() - side / 2.0);
    click(&mut driver, left);
    assert_eq!(rotation(&driver), 0.0);
    // The zoom knob's lower right: Zoom In.
    let knob = dial(&driver, "sue-paint-nav-zoom-dial");
    let before = zoom(&driver);
    click(
        &mut driver,
        egui::pos2(knob.right() + gap + side / 2.0, knob.bottom() - side / 2.0),
    );
    assert!(zoom(&driver) > before, "Zoom In ran");
}

#[test]
fn the_status_strips_dials_turn_and_zoom_the_canvas() {
    let mut driver = PaintDriver::new("dials-status");
    driver.settle(2);
    let turn = dial(&driver, ("sue-paint-status-turn-dial", false));
    // A small dial: pressed on it, the drag goes out and round it well
    // outside it.
    let mut path: Vec<Pos2> = (0..5)
        .map(|step| turn.center() - vec2(0.0, turn.width() * 0.4 * step as f32))
        .collect();
    path.extend(around(turn, 90.0, 4.0));
    drag_along(&mut driver, &path, Modifiers::NONE);
    let turned = rotation(&driver);
    assert!((turned - 90.0).abs() < 3.0, "a quarter turn: {turned}");
    let knob = dial(&driver, ("sue-paint-status-zoom-dial", false));
    let before = zoom(&driver);
    let path: Vec<Pos2> = (0..=10)
        .map(|step| knob.center() + vec2(5.0 * step as f32, 0.0))
        .collect();
    drag_along(&mut driver, &path, Modifiers::NONE);
    assert!(zoom(&driver) > before * 1.2, "right zooms in");
}

/// Whether the canvas shows the compass's angle plate reading `degrees`.
fn compass_reads(driver: &PaintDriver, degrees: &str) -> bool {
    let wanted = format!("{degrees}\u{b0}");
    driver.texts.iter().any(|(text, _)| *text == wanted)
}

#[test]
fn a_turn_by_a_button_shows_the_compass_for_a_moment() {
    let mut driver = PaintDriver::new("dials-compass");
    driver.settle(2);
    assert!(!compass_reads(&driver, "15.0"));
    let turn = dial(&driver, "sue-paint-nav-turn-dial");
    let density = sue_wm::ui::Density::Compact;
    let (side, gap) = (density.icon_button(), density.gap());
    let right = egui::pos2(turn.right() + gap + side / 2.0, turn.bottom() - side / 2.0);
    click(&mut driver, right);
    assert!(compass_reads(&driver, "15.0"), "{:?}", driver.texts);
    // It goes after a moment: 45 frames of 16 ms each.
    for _ in 0..45 {
        driver.step(Vec::new());
    }
    assert!(!compass_reads(&driver, "15.0"));
}

#[test]
fn the_transform_bars_angle_has_a_dial_and_the_bar_stays_on_the_canvas() {
    let mut driver = PaintDriver::new("dials-transform");
    driver.command("layer.new");
    driver.command("select.all");
    driver.command("edit.fill");
    driver.command("edit.transform.rotate");
    driver.settle(4);
    if sue_paint::shown_buttons(&driver.ctx)
        .iter()
        .any(|(id, _)| id == "mark.transform.settings")
    {
        super::paint_handles::transform_settings(&mut driver);
    }
    let tab = driver
        .rect_of("Untitled")
        .or_else(|| driver.rect_of("Sample"));
    let centre = driver
        .rect_of("Center of rotation")
        .unwrap_or_else(|| panic!("the transform bar: {:?}", driver.texts));
    if let Some(tab) = tab {
        assert!(
            centre.left() >= tab.left() - 8.0,
            "the bar runs off the canvas: {centre:?} left of {tab:?}"
        );
    }
    let dial = dial(&driver, "sue-paint-transform-bar-dial");
    let angle = driver.rect_of("Angle").expect("the angle's caption");
    assert!(
        (dial.center().y - angle.center().y).abs() < dial.height(),
        "the dial stands on its caption's row: {dial:?} {angle:?}"
    );
    driver.command("edit.transform.cancel");
}
