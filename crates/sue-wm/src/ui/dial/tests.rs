//! Tests of the dials, driven through real egui frames as the sliders'
//! tests are.

use super::*;
use crate::ui::input::tests::{Harness, press, wheel, widget_events};

/// Where the dials of these tests stand: 64 across, at (100, 100).
fn place() -> Rect {
    Rect::from_min_size(pos2(100.0, 100.0), Vec2::splat(64.0))
}

/// The point `radius` from the dial's middle toward `degrees` clockwise
/// from the right on screen.
fn on_dial(radius: f32, degrees: f32) -> Pos2 {
    toward(place().center(), radius, degrees)
}

fn turn(ui: &mut Ui, theme: &Theme, value: &mut f64) -> DialResponse {
    angle_dial("turn", value)
        .label("Rotation")
        .middle("Reset Rotation", "Ctrl+Shift+2", Icon::Reset)
        .show_at(ui, place(), theme)
}

fn zoom(ui: &mut Ui, theme: &Theme, value: &mut f64) -> DialResponse {
    knob("zoom", value, 1.0..=6400.0)
        .logarithmic()
        .stops(&[25.0, 50.0, 100.0, 200.0, 400.0])
        .decimals(1)
        .label("Zoom")
        .show_at(ui, place(), theme)
}

/// Drags from `from` to `to` around an arc of the dial in small steps,
/// so the turn is read as the pointer goes.
fn drag_around(
    harness: &mut Harness,
    from: f32,
    to: f32,
    modifiers: Modifiers,
    mut draw: impl FnMut(&mut Ui, &Theme) -> DialResponse,
) -> DialResponse {
    use crate::ui::input::tests::{button_with, moved};
    let held = |event: egui::Event| vec![egui::Event::ModifiersChanged(modifiers), event];
    let start = on_dial(28.0, from);
    harness.frame(held(moved(start)), &mut draw);
    harness.frame(held(button_with(start, true, modifiers)), &mut draw);
    let steps = 12;
    for step in 1..=steps {
        let at = on_dial(28.0, from + (to - from) * step as f32 / steps as f32);
        harness.frame(held(moved(at)), &mut draw);
    }
    harness.frame(
        held(button_with(on_dial(28.0, to), false, modifiers)),
        &mut draw,
    )
}

// ----- The arithmetic ---------------------------------------------------------------

#[test]
fn a_turn_around_the_middle_is_read_the_short_way_round() {
    let center = pos2(0.0, 0.0);
    let turned = turned_around(center, pos2(10.0, 0.0), pos2(0.0, 10.0), 4.0);
    assert!((turned.unwrap() - 90.0).abs() < 1e-4, "screen y grows down");
    let back = turned_around(center, pos2(-10.0, 1.0), pos2(-10.0, -1.0), 4.0);
    assert!(back.unwrap().abs() < 20.0, "across 180 it is a small turn");
    assert_eq!(
        turned_around(center, pos2(1.0, 0.0), pos2(10.0, 0.0), 4.0),
        None,
        "too near the middle to read"
    );
}

#[test]
fn an_angle_goes_round_its_range_and_a_narrow_range_stops() {
    let mut value = 0.0;
    let dial = angle_dial("a", &mut value);
    assert_eq!(dial.settled(190.0), -170.0);
    assert_eq!(dial.settled(-190.0), 170.0);
    assert_eq!(dial.settled(540.0), -180.0);
    let mut value = 0.0;
    let full = angle_dial("b", &mut value).range(0.0..=360.0);
    assert_eq!(full.settled(-10.0), 350.0);
    assert_eq!(full.settled(360.0), 0.0);
    let mut value = 0.0;
    let narrow = angle_dial("c", &mut value).range(0.0..=180.0);
    assert_eq!(narrow.settled(200.0), 180.0);
    assert_eq!(narrow.settled(-5.0), 0.0);
}

#[test]
fn ctrl_snaps_an_angle_and_a_knob_to_their_stops() {
    let mut value = 0.0;
    let dial = angle_dial("a", &mut value);
    assert_eq!(dial.value_of(37.0, true), 30.0);
    assert_eq!(dial.value_of(37.0, false), 37.0);
    let mut value = 0.0;
    let stops = [25.0, 50.0, 100.0, 200.0];
    let zoom = knob("z", &mut value, 1.0..=6400.0)
        .logarithmic()
        .stops(&stops)
        .decimals(1);
    let near_hundred = zoom.scale().to_unit(117.0);
    assert_eq!(zoom.value_of(near_hundred, true), 100.0);
    assert!((zoom.value_of(near_hundred, false) - 117.0).abs() < 0.1);
}

#[test]
fn a_knob_key_steps_a_fortieth_of_its_arc() {
    let mut value = 0.0;
    let zoom = knob("z", &mut value, 1.0..=6400.0)
        .logarithmic()
        .decimals(1);
    let up = zoom.stepped(100.0, 1);
    assert!(
        (up / 100.0 - 6400_f64.powf(1.0 / 40.0)).abs() < 0.01,
        "{up}"
    );
    assert_eq!(zoom.stepped(6400.0, 3), 6400.0, "held at the end");
    let mut value = 0.0;
    let angle = angle_dial("a", &mut value);
    assert_eq!(angle.stepped(179.5, 1), -179.5, "an angle steps round");
}

// ----- Live -------------------------------------------------------------------------

#[test]
fn a_drag_around_an_angle_dial_turns_it_by_the_angle_travelled() {
    let mut harness = Harness::new();
    let mut value = 10.0;
    let response = drag_around(&mut harness, 0.0, 60.0, Modifiers::NONE, |ui, theme| {
        turn(ui, theme, &mut value)
    });
    // A press does not jump: from 10, a 60 degree turn clockwise.
    assert!((value - 70.0).abs() < 1.0, "{value}");
    assert!(response.response.drag_stopped());
    assert!(!response.middle, "a drag is no press of the middle");
}

#[test]
fn shift_turns_an_angle_dial_finely_and_ctrl_snaps_it() {
    let mut harness = Harness::new();
    let mut value = 0.0;
    drag_around(&mut harness, -90.0, 0.0, Modifiers::SHIFT, |ui, theme| {
        turn(ui, theme, &mut value)
    });
    assert!((value - 9.0).abs() < 1.0, "a tenth of 90: {value}");
    let mut value = 0.0;
    drag_around(&mut harness, -90.0, -50.0, Modifiers::CTRL, |ui, theme| {
        turn(ui, theme, &mut value)
    });
    assert_eq!(value, 45.0, "40 degrees snaps to 45");
}

#[test]
fn a_knob_turns_up_with_a_drag_up_or_right_and_never_jumps() {
    let mut harness = Harness::new();
    let mut value = 100.0;
    let middle = place().center() + vec2(0.0, 20.0);
    harness.drag(
        middle,
        middle - vec2(0.0, (KNOB_TRAVEL / 4.0) as f32),
        Modifiers::NONE,
        |ui, theme| zoom(ui, theme, &mut value),
    );
    let expected = 100.0 * 6400_f64.powf(0.25);
    assert!((value / expected - 1.0).abs() < 0.03, "{value}");
    let before = value;
    harness.drag(
        middle,
        middle - vec2((KNOB_TRAVEL / 4.0) as f32, 0.0),
        Modifiers::NONE,
        |ui, theme| zoom(ui, theme, &mut value),
    );
    assert!(
        (value / 100.0 - 1.0).abs() < 0.03,
        "left takes it back: {value}"
    );
    assert!(before > value);
}

#[test]
fn a_click_in_the_middle_presses_its_button_and_moves_nothing() {
    let mut harness = Harness::new();
    let mut value = 33.0;
    let response = harness.click(place().center(), |ui, theme| turn(ui, theme, &mut value));
    assert!(response.middle);
    assert_eq!(value, 33.0, "the caller runs what the middle stands for");
    // A click on the ring does nothing at all.
    let response = harness.click(on_dial(28.0, 45.0), |ui, theme| turn(ui, theme, &mut value));
    assert!(!response.middle);
    assert_eq!(value, 33.0);
}

#[test]
fn ctrl_click_and_a_double_click_on_the_ring_put_a_dial_back_to_its_default() {
    use crate::ui::input::tests::click_with;
    let mut harness = Harness::new();
    let mut turned = 33.0;
    let rotation = |ui: &mut Ui, theme: &Theme, value: &mut f64| {
        angle_dial("turn", value)
            .label("Rotation")
            .middle("Reset Rotation", "", Icon::Reset)
            .default_value(0.0)
            .show_at(ui, place(), theme)
    };
    let response = click_with(
        &mut harness,
        on_dial(28.0, 45.0),
        Modifiers::COMMAND,
        |ui, theme| rotation(ui, theme, &mut turned),
    );
    assert_eq!(turned, 0.0, "Ctrl+click on the ring");
    assert!(response.response.changed());
    turned = 33.0;
    let response = click_with(
        &mut harness,
        place().center(),
        Modifiers::COMMAND,
        |ui, theme| rotation(ui, theme, &mut turned),
    );
    assert_eq!(turned, 0.0, "Ctrl+click on the middle too");
    assert!(!response.middle, "and the middle button keeps still");
    // Long enough after those clicks that the next two are a double
    // click of their own, not the end of a triple.
    harness.wait(1.0);
    let mut percent = 400.0;
    let zoom = |ui: &mut Ui, theme: &Theme, value: &mut f64| {
        knob("zoom", value, 1.0..=6400.0)
            .logarithmic()
            .label("Zoom")
            .default_value(100.0)
            .show_at(ui, place(), theme)
    };
    harness.click(on_dial(28.0, 45.0), |ui, theme| {
        zoom(ui, theme, &mut percent)
    });
    assert_eq!(percent, 400.0, "one click does nothing");
    harness.click(on_dial(28.0, 45.0), |ui, theme| {
        zoom(ui, theme, &mut percent)
    });
    assert_eq!(percent, 100.0, "the second click of a double click");
}

#[test]
fn the_wheel_steps_a_dial_once_the_pointer_has_rested_on_it() {
    let mut harness = Harness::new();
    let mut value = 0.0;
    let over = on_dial(28.0, 0.0);
    harness.frame(vec![crate::ui::input::tests::moved(over)], |ui, theme| {
        turn(ui, theme, &mut value)
    });
    // At once, the wheel is still the page's.
    harness.frame(vec![wheel(-1.0)], |ui, theme| turn(ui, theme, &mut value));
    assert_eq!(value, 0.0);
    harness.wait(crate::ui::input::WHEEL_SETTLE);
    // Turned away (up), it turns up a degree a notch.
    harness.frame(vec![wheel(-3.0)], |ui, theme| turn(ui, theme, &mut value));
    assert_eq!(value, 3.0);
    harness.frame(vec![wheel(1.0)], |ui, theme| turn(ui, theme, &mut value));
    assert_eq!(value, 2.0);
}

#[test]
fn a_dial_without_the_wheel_leaves_it_to_the_page() {
    let mut harness = Harness::new();
    let mut value = 0.0;
    let over = on_dial(28.0, 0.0);
    let draw = |ui: &mut Ui, theme: &Theme, value: &mut f64| {
        angle_dial("still", value)
            .wheel(false)
            .show_at(ui, place(), theme)
    };
    harness.frame(vec![crate::ui::input::tests::moved(over)], |ui, theme| {
        draw(ui, theme, &mut value)
    });
    harness.wait(crate::ui::input::WHEEL_SETTLE);
    harness.frame(vec![wheel(-3.0)], |ui, theme| draw(ui, theme, &mut value));
    assert_eq!(value, 0.0);
}

#[test]
fn the_keys_step_a_dial_that_holds_focus_and_reach_its_middle() {
    let mut harness = Harness::new();
    let mut value = 100.0;
    let response = harness.key(Key::Tab, |ui, theme| zoom(ui, theme, &mut value));
    let response = if response.response.has_focus() {
        response
    } else {
        harness.frame(vec![], |ui, theme| zoom(ui, theme, &mut value))
    };
    assert!(response.response.has_focus(), "Tab reaches the knob");
    harness.key(Key::ArrowUp, |ui, theme| zoom(ui, theme, &mut value));
    assert!(value > 120.0 && value < 130.0, "{value}");
    harness.key(Key::End, |ui, theme| zoom(ui, theme, &mut value));
    assert_eq!(value, 6400.0);
    harness.key(Key::Home, |ui, theme| zoom(ui, theme, &mut value));
    assert_eq!(value, 1.0);
    // The angle dial's middle is the next stop of Tab, and Enter presses
    // it.
    let mut harness = Harness::new();
    let mut angle = 20.0;
    harness.key(Key::Tab, |ui, theme| turn(ui, theme, &mut angle));
    harness.frame(vec![], |ui, theme| turn(ui, theme, &mut angle));
    harness.key(Key::ArrowRight, |ui, theme| turn(ui, theme, &mut angle));
    assert_eq!(angle, 21.0);
    harness.key(Key::Tab, |ui, theme| turn(ui, theme, &mut angle));
    harness.frame(vec![], |ui, theme| turn(ui, theme, &mut angle));
    let response = harness.frame(vec![press(Key::Enter, Modifiers::NONE)], |ui, theme| {
        turn(ui, theme, &mut angle)
    });
    assert!(response.middle, "Enter on the middle presses it");
}

#[test]
fn a_disabled_dial_takes_neither_the_pointer_nor_the_keys() {
    let mut harness = Harness::new();
    let mut value = 30.0;
    let draw = |ui: &mut Ui, theme: &Theme, value: &mut f64| {
        angle_dial("off", value)
            .middle("Reset", "", Icon::Reset)
            .enabled(false)
            .show_at(ui, place(), theme)
    };
    drag_around(&mut harness, 0.0, 90.0, Modifiers::NONE, |ui, theme| {
        draw(ui, theme, &mut value)
    });
    let response = harness.click(place().center(), |ui, theme| draw(ui, theme, &mut value));
    harness.key(Key::Tab, |ui, theme| draw(ui, theme, &mut value));
    harness.key(Key::ArrowRight, |ui, theme| draw(ui, theme, &mut value));
    assert_eq!(value, 30.0);
    assert!(!response.middle);
}

#[test]
fn a_dial_tells_assistive_technology_its_name_and_value() {
    let mut harness = Harness::new();
    let mut value = 30.0;
    let (_, output) = harness.frame_output(vec![press(Key::Tab, Modifiers::NONE)], |ui, theme| {
        turn(ui, theme, &mut value)
    });
    let (_, later) = harness.frame_output(vec![], |ui, theme| turn(ui, theme, &mut value));
    let infos: Vec<&WidgetInfo> = widget_events(&output)
        .into_iter()
        .chain(widget_events(&later))
        .collect();
    let info = infos
        .iter()
        .find(|info| info.role == Role::Slider)
        .expect("focus reached the dial");
    assert_eq!(info.label.as_deref(), Some("Rotation"));
    assert_eq!(info.value, Some(30.0));
}

#[test]
fn a_row_high_dial_has_no_middle_and_the_review_sheets_draw() {
    let mut harness = Harness::new();
    let mut value = 0.0;
    let small = Rect::from_min_size(pos2(100.0, 100.0), Vec2::splat(20.0));
    let response = harness.click(small.center(), |ui, theme| {
        angle_dial("small", &mut value)
            .middle("Reset", "", Icon::Reset)
            .show_at(ui, small, theme)
    });
    assert!(!response.middle, "no room for a middle button");
    assert_eq!(dial_side(Density::Compact), 50.0);
    assert_eq!(dial_side(Density::Touch), 96.0);
    for page in Sheet::ALL {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
        harness.frame(vec![], |ui, theme| sheet(ui.painter(), rect, theme, page));
        assert!(!page.name().is_empty());
    }
}
