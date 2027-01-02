//! `SUE_SNAPSHOT_ONLY=frames`: a comic page made with the frame border
//! and balloon tools, from its borders to the words in a balloon.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};

use super::super::Tour;
use super::paint_dialogs::click;
use super::paint_handles::drag;

fn press(tour: &mut Tour<'_>, at: Pos2, button: PointerButton) {
    let event = |pressed| Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(at)]);
    input.push(vec![event(true)]);
    input.push(vec![event(false)]);
    tour.settle();
}

fn key(tour: &mut Tour<'_>, key: Key, modifiers: Modifiers) {
    tour.camera.input.push(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }]);
    tour.settle();
}

fn hover(tour: &mut Tour<'_>, at: Pos2) {
    tour.camera.input.push(vec![Event::PointerMoved(at)]);
    tour.settle();
}

/// The button or mark called `id` nearest `near`.
fn mark(tour: &Tour<'_>, id: &str, near: Pos2) -> Result<Pos2, String> {
    let marks = sue_paint::shown_buttons(&tour.camera.ctx);
    let all = marks.iter().filter(|(name, _)| name.starts_with(id));
    all.map(|(_, rect)| rect.center())
        .min_by(|a, b| a.distance_sq(near).total_cmp(&b.distance_sq(near)))
        .ok_or_else(|| format!("no {id} is shown"))
}

fn pick(tour: &mut Tour<'_>, command: &str) {
    tour.paint_command(command);
    tour.settle();
}

/// Chooses `wanted` in the row of Tool Property that stands at `now`: a
/// narrow palette shows a row of options as a list.
fn choose(tour: &mut Tour<'_>, now: &str, wanted: &str) -> Result<(), String> {
    if click(tour, wanted).is_err() {
        click(tour, now)?;
        click(tour, wanted)?;
    }
    Ok(())
}

/// Every scene, on a comic page of its own.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1500, 1100)
        });
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    pick(tour, "story.add");
    // The page's borders.
    pick(tour, "view.crop_frame_settings");
    tour.shoot("frames-borders")?;
    key(tour, Key::Enter, Modifiers::NONE);
    // One frame on them, then a cut along a curve while it is laid.
    pick(tour, "layer.new.frame");
    tour.shoot("frames-new")?;
    key(tour, Key::Enter, Modifiers::NONE);
    let middle = tour.runtime.shell.page_rect().center() + vec2(8.0, -63.0);
    drag(
        tour,
        middle - vec2(40.0, 150.0),
        middle + vec2(-70.0, 150.0),
    );
    tour.settle();
    choose(tour, "Straight line", "Curve")?;
    for by in [vec2(-20.0, 12.0), vec2(50.0, -22.0), vec2(110.0, 26.0)] {
        press(tour, middle + by, PointerButton::Primary);
    }
    hover(tour, middle + vec2(200.0, -6.0));
    tour.shoot("frames-cut")?;
    press(tour, middle + vec2(200.0, -6.0), PointerButton::Primary);
    key(tour, Key::Enter, Modifiers::NONE);
    // A panel picked, and a border moved together with its neighbor.
    pick(tour, "tool.operation");
    press(tour, middle - vec2(120.0, 0.0), PointerButton::Primary);
    tour.shoot("frames-picked")?;
    let edge = mark(tour, "mark.frame-edge-", middle - vec2(50.0, 0.0))?;
    drag(tour, edge, edge - vec2(50.0, 0.0));
    tour.settle();
    tour.shoot("frames-moved")?;
    press(tour, middle + vec2(150.0, 200.0), PointerButton::Primary);
    tour.shoot("frames-curved")?;
    press(tour, middle - vec2(220.0, 0.0), PointerButton::Primary);
    // A balloon with words and a tail.
    let at = middle - vec2(220.0, 70.0);
    pick(tour, "tool.pick.balloon");
    drag(tour, at - vec2(55.0, 40.0), at + vec2(55.0, 40.0));
    tour.settle();
    pick(tour, "tool.pick.text");
    press(tour, at, PointerButton::Primary);
    let typed = Event::Text("Look at\nthis!".to_owned());
    tour.camera.input.push(vec![typed]);
    tour.settle();
    tour.shoot("frames-typing")?;
    key(tour, Key::Enter, Modifiers::COMMAND);
    pick(tour, "subtool.balloon.Balloon_Tail");
    drag(tour, at + vec2(0.0, 20.0), at + vec2(50.0, 95.0));
    tour.settle();
    pick(tour, "tool.operation");
    drag(tour, at - vec2(40.0, 0.0), at + vec2(-25.0, 12.0));
    tour.settle();
    tour.shoot("frames-balloon")?;
    // The selection turns with what it holds.
    pick(tour, "tool.selection");
    drag(tour, at - vec2(70.0, 50.0), at + vec2(90.0, 125.0));
    tour.settle();
    pick(tour, "edit.transform.free");
    let corner = mark(tour, "mark.transform.corner.2", at + vec2(90.0, 125.0))?;
    drag(tour, corner, corner + vec2(30.0, 40.0));
    tour.settle();
    key(tour, Key::Enter, Modifiers::NONE);
    tour.shoot("frames-selection")?;
    // Frames of other shapes, one still turning.
    let at = middle + vec2(-230.0, 180.0);
    pick(tour, "select.none");
    pick(tour, "subtool.frame_border.Rectangle_Frame");
    choose(tour, "Rectangle", "Ellipse")?;
    drag(tour, at - vec2(110.0, 30.0), at + vec2(-10.0, 60.0));
    tour.settle();
    choose(tour, "Ellipse", "Polygon")?;
    click(tour, "Adjust angle after fixed")?;
    drag(tour, at + vec2(10.0, -30.0), at + vec2(100.0, 60.0));
    hover(tour, at + vec2(110.0, 40.0));
    tour.shoot("frames-turning")?;
    press(tour, at + vec2(110.0, 40.0), PointerButton::Primary);
    tour.shoot("frames-shapes")?;
    Ok(())
}
