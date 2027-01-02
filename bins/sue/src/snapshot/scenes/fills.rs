//! `SUE_SNAPSHOT_ONLY=fills`: an outline with a small break and pointed
//! corners, filled with each setting of the Fill tool; the pen for what is
//! unpainted over flats with gaps; the Selection launcher moved by its
//! grip.

use egui::{Event, Modifiers, PointerButton, Pos2, vec2};

use super::super::Tour;
use super::crisp::{rest, stroke};
use super::paint_dialogs::{click, texts};

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    super::open_paint(tour);
    tour.settle();
    tour.paint_command("view.fit");
    tour.settle();
    let middle = tour.camera.layout_rect().center() + vec2(-40.0, -30.0);

    // An empty sheet.
    for command in ["edit.clear", "layer.select_below", "edit.clear"] {
        tour.paint_command(command);
    }
    tour.settle();

    // The lines, and a layer for the color under them.
    tour.paint_command("layer.new");
    tour.paint_command("subtool.pen.G-pen");
    tour.settle();
    star(tour, middle);
    tour.paint_command("layer.new");
    tour.paint_command("layer.order.down");
    tour.paint_command("subtool.fill.Refer_Other_Layers");
    row(tour, "V", 130.0)?;
    row(tour, "S", 130.0)?;
    row(tour, "V", 60.0)?;
    tour.shoot("fills-0-lines")?;
    pick(tour, "Close gap", "Medium")?;
    bucket(tour, middle);
    tour.shoot("fills-1-close-gap")?;
    tour.paint_command("edit.undo");
    click(tour, "Fill narrow areas")?;
    bucket(tour, middle);
    tour.shoot("fills-2-narrow-areas")?;
    tour.paint_command("edit.undo");
    row(tour, "Area scaling", 45.0)?;
    bucket(tour, middle);
    tour.shoot("fills-3-wide-rectangle")?;
    tour.paint_command("edit.undo");
    for (index, mode) in ["Round", "To darkest pixel"].into_iter().enumerate() {
        pick(tour, "Scaling mode", mode)?;
        bucket(tour, middle);
        tour.shoot(&format!(
            "fills-{}-wide-{}",
            index + 4,
            mode.replace(' ', "-")
        ))?;
        tour.paint_command("edit.undo");
    }
    // On the layer of the lines.
    tour.paint_command("layer.select_above");
    bucket(tour, middle);
    tour.shoot("fills-6-on-the-lines")?;
    tour.paint_command("edit.undo");

    // Gaps left in a flat of color, and the pen over them.
    tour.paint_command("layer.new");
    tour.paint_command("subtool.brush.Gouache");
    tour.settle();
    for index in 0..9 {
        let y = -110.0 + 26.0 * index as f32;
        let wave = |x: f32| y + 7.0 * (x * 0.045 + index as f32).sin();
        let points = (0..=60)
            .map(|step| -170.0 + 340.0 * step as f32 / 60.0)
            .map(|x| middle + vec2(x, wave(x)))
            .collect();
        stroke(tour, points);
    }
    tour.shoot("fills-7-flats-with-gaps")?;
    tour.paint_command("subtool.fill.Paint_unpainted_area");
    for _ in 0..14 {
        tour.paint_command("brush.bigger");
    }
    tour.settle();
    let (from, to) = (middle + vec2(-150.0, -60.0), middle + vec2(150.0, 70.0));
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(from)]);
    input.push(vec![button(from, true)]);
    input.push(vec![Event::PointerMoved(middle + vec2(20.0, -50.0))]);
    input.push(vec![Event::PointerMoved(to)]);
    tour.shoot("fills-8-pen-held")?;
    tour.camera.input.push(vec![button(to, false)]);
    rest(tour);
    tour.shoot("fills-9-pen-lifted")?;

    // The Selection launcher, moved out of the way.
    tour.paint_command("tool.selection");
    tour.settle();
    stroke(
        tour,
        vec![middle + vec2(-120.0, -90.0), middle + vec2(140.0, 90.0)],
    );
    tour.shoot("fills-10-launcher")?;
    Ok(())
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// A click of the Fill tool.
fn bucket(tour: &mut Tour<'_>, at: Pos2) {
    tour.camera.click(at);
    rest(tour);
}

/// The row `name` in Tool Property: its label, and the first text past it.
fn found(tour: &mut Tour<'_>, name: &str) -> Result<[egui::Rect; 2], String> {
    let found = texts(tour);
    let label = (found.iter().rev())
        .find(|(text, _)| text == name)
        .map(|(_, rect)| *rect)
        .ok_or_else(|| format!("no row {name:?}"))?;
    let value = (found.iter())
        .filter(|(_, rect)| rect.left() > label.right())
        .filter(|(_, rect)| (rect.center().y - label.center().y).abs() < 4.0)
        .min_by(|(_, a), (_, b)| a.left().total_cmp(&b.left()))
        .map(|(_, rect)| *rect)
        .ok_or_else(|| format!("no value of {name:?}"))?;
    Ok([label, value])
}

/// Picks `choice` in the list of the row `name`.
fn pick(tour: &mut Tour<'_>, name: &str, choice: &str) -> Result<(), String> {
    let [_, value] = found(tour, name)?;
    tour.camera.click(value.center());
    tour.settle();
    click(tour, choice)
}

/// Drags the value bar of the row `name` by so many points.
fn row(tour: &mut Tour<'_>, name: &str, by: f32) -> Result<(), String> {
    let [label, value] = found(tour, name)?;
    let from = label.right_center().lerp(value.left_center(), 0.4);
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(from)]);
    input.push(vec![button(from, true)]);
    input.push(vec![Event::PointerMoved(from + vec2(by, 0.0))]);
    input.push(vec![button(from + vec2(by, 0.0), false)]);
    tour.settle();
    Ok(())
}

/// A star of five long points, its outline broken near one of them.
fn star(tour: &mut Tour<'_>, middle: Pos2) {
    let corner = |index: usize| {
        let angle = std::f32::consts::PI * (index as f32 / 5.0 - 0.5);
        let far = if index.is_multiple_of(2) { 220.0 } else { 62.0 };
        middle + far * vec2(angle.cos(), angle.sin())
    };
    for index in 0..10 {
        let (from, to) = (corner(index), corner(index + 1));
        let points: Vec<Pos2> = (0..=24)
            .map(|step| from.lerp(to, step as f32 / 24.0))
            .collect();
        if index == 3 {
            let hole = |t: f32| from.lerp(to, t);
            stroke(
                tour,
                points[..12].iter().copied().chain([hole(0.494)]).collect(),
            );
            stroke(
                tour,
                [hole(0.506)]
                    .into_iter()
                    .chain(points[13..].to_vec())
                    .collect(),
            );
        } else {
            stroke(tour, points);
        }
    }
}
