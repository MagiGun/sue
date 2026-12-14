//! `SUE_SNAPSHOT_ONLY=dials`: the zoom and rotation dials. Their review
//! sheets, then Sue Paint with a turned and zoomed view at several window
//! sizes (the Navigator's dials and the status strip's small ones), the
//! Navigator's turn dial under the pointer and holding focus, the dials
//! with no canvas (disabled). The touch layouts show neither zoom nor
//! rotation controls; the Touch column of the densities sheet shows the
//! dials at touch size.

use sue_wm::ui::dial;

use super::super::Tour;

/// The size of a review sheet, in points.
const SHEET: [u32; 2] = [1440, 900];

/// The window sizes in pixels and their scales.
const SIZES: [([u32; 2], f32); 4] = [
    ([1920, 1080], 1.0),
    ([1366, 768], 1.0),
    ([1280, 720], 1.0),
    ([2560, 1440], 1.5),
];

/// Scenes 28s and 28t: the dials in every state, and live in the three
/// densities.
pub(super) fn sheets(tour: &mut Tour<'_>) -> Result<(), String> {
    let before = tour.camera.size;
    tour.camera.size = SHEET;
    for (name, page) in [
        ("28s-ui-dials-states", dial::Sheet::States),
        ("28t-ui-dials-densities", dial::Sheet::Densities),
    ] {
        tour.shoot_drawing(name, |painter, rect, theme| {
            dial::sheet(painter, rect, theme, page);
        })?;
    }
    tour.camera.size = before;
    Ok(())
}

/// Where the last frame drew the dial `salt` (its id is `Id::unique`).
fn dial_rect(tour: &Tour<'_>, salt: &str) -> Option<egui::Rect> {
    tour.camera
        .ctx
        .read_response(egui::Id::unique(salt))
        .map(|response| response.rect)
}

/// Every dials scene, on the sample canvas the caller opened.
pub(super) fn only(tour: &mut Tour<'_>) -> Result<(), String> {
    sheets(tour)?;
    let (size, scale) = (tour.camera.size, tour.camera.scale);
    // No canvas: the dials stand disabled.
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.shoot("dials-no-canvas")?;
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1600, 1200)
        });
    super::open_paint(tour);
    tour.settle();
    for (pixels, at) in SIZES {
        tour.camera.scale = at;
        tour.camera.size = pixels.map(|side| (side as f32 / at).round() as u32);
        super::paint_at_rest(tour);
        tour.paint_command("view.fit");
        tour.paint_command("view.zoom_in");
        tour.paint_command("view.rotate_right");
        tour.paint_command("view.rotate_right");
        tour.settle();
        let name = format!("{}x{}@{}", pixels[0], pixels[1], (at * 100.0).round());
        tour.shoot(&format!("dials-{name}"))?;
    }
    tour.camera.size = size;
    tour.camera.scale = scale;
    super::paint_at_rest(tour);
    tour.settle();
    // The turn dial under the pointer, then over its middle button.
    tour.settle();
    if let Some(rect) = dial_rect(tour, "sue-paint-nav-turn-dial") {
        let ring = rect.center() + egui::vec2(rect.width() * 0.4, 0.0);
        tour.camera
            .input
            .push(vec![egui::Event::PointerMoved(ring)]);
        tour.settle();
        tour.shoot("dials-hover-ring")?;
        tour.camera
            .input
            .push(vec![egui::Event::PointerMoved(rect.center())]);
        tour.settle();
        tour.shoot("dials-hover-middle")?;
        // Pressed and dragged a quarter turn round, held.
        let from = rect.center() + egui::vec2(0.0, -rect.height() * 0.4);
        let to = rect.center() + egui::vec2(rect.width() * 0.4, 0.0);
        let press = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        tour.camera
            .input
            .push(vec![egui::Event::PointerMoved(from)]);
        tour.camera.input.push(vec![press(from, true)]);
        for step in 1..=6 {
            let turn = std::f32::consts::FRAC_PI_2 * step as f32 / 6.0;
            let at = rect.center() + egui::vec2(turn.sin(), -turn.cos()) * rect.width() * 0.4;
            tour.camera.input.push(vec![egui::Event::PointerMoved(at)]);
        }
        tour.settle();
        tour.shoot("dials-dragging")?;
        tour.camera.input.push(vec![press(to, false)]);
        tour.camera
            .input
            .push(vec![egui::Event::PointerMoved(egui::pos2(4.0, 400.0))]);
        tour.settle();
    }
    tour.camera.size = size;
    Ok(())
}
