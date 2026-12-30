//! Working together: the Review palette with notes on a picture.

use egui::{Event, Modifiers, PointerButton, Pos2, pos2};

use super::super::Tour;
use super::paint_dialogs::click;

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// A stroke of the pen through `points`.
fn stroke(tour: &mut Tour<'_>, points: &[Pos2]) {
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(points[0])]);
    input.push(vec![button(points[0], true)]);
    for pair in points.windows(2) {
        for step in 1..=6 {
            let at = pair[0].lerp(pair[1], step as f32 / 6.0);
            input.push(vec![Event::PointerMoved(at)]);
        }
    }
    let last = points[points.len() - 1];
    input.push(vec![button(last, false)]);
    tour.settle();
}

fn note(tour: &mut Tour<'_>, text: &str) -> Result<(), String> {
    click(tour, "New Note")?;
    tour.camera.input.push(vec![Event::Text(text.to_owned())]);
    tour.settle();
    click(tour, "Review")
}

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1600, 1200)
        });
    tour.camera.size = [1440, 900];
    super::open_paint(tour);
    super::paint_at_rest(tour);
    tour.paint_command("tool.pick.pen");
    tour.paint_command("window.review");
    tour.settle();
    tour.shoot("review-empty")?;
    note(tour, "Warmer light on the left side")?;
    note(tour, "This edge is too hard. Can it be softer?")?;
    click(tour, "Draw")?;
    let round: Vec<Pos2> = (0..=16)
        .map(|step| {
            let turn = step as f32 / 16.0 * std::f32::consts::TAU;
            pos2(820.0 + 70.0 * turn.cos(), 470.0 + 50.0 * turn.sin())
        })
        .collect();
    stroke(tour, &round);
    tour.shoot("review-drawing")?;
    click(tour, "Done Drawing")?;
    click(tour, "Answer")?;
    tour.camera
        .input
        .push(vec![Event::Text("Yes, I will do it tomorrow".to_owned())]);
    let enter = |pressed| Event::Key {
        key: egui::Key::Enter,
        physical_key: Some(egui::Key::Enter),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    tour.camera.input.push(vec![enter(true)]);
    tour.camera.input.push(vec![enter(false)]);
    tour.settle();
    tour.shoot("review-notes")
}
