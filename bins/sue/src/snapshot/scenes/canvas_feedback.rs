//! Scenes of the canvas feedback (`SUE_SNAPSHOT_ONLY=canvas-feedback`),
//! shot in the middle of their gestures: the brush size beside the
//! outline where a Ctrl and Alt drag began, the opacity readout after
//! Reduce Opacity, the eyedropper's loupe while a color is picked, and a
//! transform box's corner lit under the pointer. Each is shot on the
//! sample illustration at 1366 by 768 and put back as it was.

use egui::{Event, Modifiers, PointerButton, Pos2, vec2};

use super::super::Tour;

/// One frame of input with `held` held, as a window reports the keys
/// beside its events.
fn held(events: Vec<Event>, held: Modifiers) -> Vec<Event> {
    let mut events = events;
    events.insert(0, Event::ModifiersChanged(held));
    events
}

/// A press or release of the main button at `pos` with `keys` held.
fn button(pos: Pos2, pressed: bool, keys: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: keys,
    }
}

/// Runs the frames queued so far and writes the picture `name` from the
/// next one, without waiting for the shell to rest: a moment in the
/// middle of a gesture.
fn shoot_now(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let path = tour.dir.join(format!("{name}.png"));
    let frames = tour.camera.input.len();
    tour.camera.shoot_after(&mut tour.runtime, &path, frames)?;
    tour.taken(path);
    Ok(())
}

/// Where the last frame drew the canvas mark `id`.
fn mark(tour: &Tour<'_>, id: &str) -> Option<Pos2> {
    sue_paint::shown_buttons(&tour.camera.ctx)
        .into_iter()
        .find(|(found, _)| found == id)
        .map(|(_, rect)| rect.center())
}

/// The canvas's middle, where the sample illustration lies.
fn middle(tour: &Tour<'_>) -> Pos2 {
    tour.runtime.shell.page_rect().center()
}

/// The four scenes.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1366, 768];
    super::paint_at_rest(tour);
    tour.paint_command("tool.pick.pen");
    tour.settle();

    // C1. Ctrl+Alt pressed and dragged 90 points right: the outline and
    // its size stay where the drag began.
    let sizing = Modifiers::CTRL | Modifiers::ALT;
    let anchor = middle(tour) + vec2(-140.0, 60.0);
    tour.camera
        .input
        .push(held(vec![Event::PointerMoved(anchor)], sizing));
    tour.camera
        .input
        .push(held(vec![button(anchor, true, sizing)], sizing));
    for step in 1..=9 {
        let at = anchor + vec2(10.0 * step as f32, 0.0);
        tour.camera
            .input
            .push(held(vec![Event::PointerMoved(at)], sizing));
    }
    shoot_now(tour, "c1-brush-size-readout")?;
    let end = anchor + vec2(90.0, 0.0);
    tour.camera
        .input
        .push(held(vec![button(end, false, sizing)], sizing));
    // The keys come up.
    tour.camera.input.push(held(Vec::new(), Modifiers::NONE));
    tour.settle();

    // C4. Reduce Opacity twice with the pointer on the picture: 90 %
    // beside the outline, for a moment.
    let at = middle(tour) + vec2(80.0, -40.0);
    tour.camera.input.push(vec![Event::PointerMoved(at)]);
    tour.settle();
    tour.paint_command("tool.opacity_down");
    tour.paint_command("tool.opacity_down");
    tour.camera.input.push(Vec::new());
    shoot_now(tour, "c4-opacity-readout")?;
    tour.paint_command("tool.opacity_up");
    tour.paint_command("tool.opacity_up");
    tour.settle();

    // C2. The Eyedropper pressed and dragged across the illustration:
    // the color under the pointer above, the black from before below.
    tour.paint_command("tool.eyedropper");
    tour.settle();
    // From the orange circle to the green one.
    let from = middle(tour) + vec2(-100.0, -25.0);
    let to = middle(tour) + vec2(10.0, 80.0);
    tour.camera.input.push(vec![Event::PointerMoved(from)]);
    tour.camera
        .input
        .push(vec![button(from, true, Modifiers::NONE)]);
    for step in 1..=6 {
        let at = from + (to - from) * (step as f32 / 6.0);
        tour.camera.input.push(vec![Event::PointerMoved(at)]);
    }
    shoot_now(tour, "c2-eyedropper-loupe")?;
    // Esc puts the black back.
    tour.camera.input.push(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    tour.camera
        .input
        .push(vec![button(to, false, Modifiers::NONE)]);
    tour.settle();

    // C3. Scale/Rotate on the layer, the pointer near the lower right
    // corner: lit, with the diagonal resize cursor.
    tour.paint_command("tool.pick.pen");
    tour.paint_command("select.all");
    tour.paint_command("edit.transform.scale");
    tour.settle();
    if let Some(corner) = mark(tour, "mark.transform.corner.2") {
        tour.camera
            .input
            .push(vec![Event::PointerMoved(corner + vec2(-6.0, -6.0))]);
    }
    tour.camera.input.push(Vec::new());
    shoot_now(tour, "c3-hovered-handle")?;
    tour.paint_command("edit.transform.cancel");
    tour.paint_command("select.none");
    tour.settle();
    Ok(())
}
