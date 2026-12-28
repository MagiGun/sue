//! `SUE_SNAPSHOT_ONLY=dials`: the zoom and rotation dials. Their review
//! sheets, then Sue Paint with a turned and zoomed view at several window
//! sizes (the Navigator's dials and the status strip's small ones), the
//! Navigator's turn dial under the pointer and dragged, the dials with no
//! canvas (disabled), the compass while the Hand tool's Rotate turns the
//! canvas and for a moment after a button turns it, and the small angle
//! dials of a brush's texture, the Sub View, Motion Blur, Scale/Rotate
//! (its bar and Tool Property) and the animation camera. The touch
//! layouts show neither zoom nor rotation controls; the Touch column of
//! the densities sheet shows the dials at touch size.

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
            .push(vec![egui::Event::PointerMoved(egui::pos2(
                tour.camera.size[0] as f32 - 2.0,
                tour.camera.size[1] as f32 - 2.0,
            ))]);
        tour.settle();
    }
    // The Hand tool's Rotate turning the canvas: the compass and the
    // angle in the canvas's middle while the drag is held.
    tour.paint_command("tool.pick.hand");
    tour.paint_command("subtool.hand.Rotate");
    tour.settle();
    let middle = egui::pos2(
        tour.camera.size[0] as f32 * 0.5,
        tour.camera.size[1] as f32 * 0.5,
    );
    let button = |at, pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let start = middle + egui::vec2(160.0, 0.0);
    tour.camera
        .input
        .push(vec![egui::Event::PointerMoved(start)]);
    tour.camera.input.push(vec![button(start, true)]);
    for step in 1..=6 {
        let turn = 0.6 * step as f32 / 6.0;
        let at = middle + egui::vec2(turn.cos(), turn.sin()) * 160.0;
        tour.camera.input.push(vec![egui::Event::PointerMoved(at)]);
    }
    tour.settle();
    tour.shoot("dials-canvas-compass")?;
    let end = middle + egui::vec2(0.6f32.cos(), 0.6f32.sin()) * 160.0;
    tour.camera.input.push(vec![button(end, false)]);
    tour.settle();
    tour.paint_command("tool.pick.pen");
    tour.settle();
    // A turn by a button: the compass for a moment.
    tour.paint_command("view.rotate_right");
    let path = tour.dir.join("dials-canvas-compass-button.png");
    // A few frames in, before the moment is over.
    tour.camera.shoot_after(&mut tour.runtime, &path, 3)?;
    tour.taken(path);
    tour.settle();
    // The small angle dials of other rows: a brush texture's turn, the
    // Sub View's turn, and Motion Blur's direction.
    tour.paint_command("tool.pick.brush");
    tour.paint_command("subtool.brush.Oil_paint");
    tour.paint_command("sub_tool.detail");
    tour.paint_go(&["detail/7"]);
    tour.shoot("dials-row-texture")?;
    tour.paint_command("window.sub_tool_detail");
    tour.paint_go(&["tab/navigator/1"]);
    tour.settle();
    tour.shoot("dials-row-sub-view")?;
    tour.paint_go(&["tab/navigator/0"]);
    tour.paint_command("filter.motion_blur");
    tour.camera.input.push(vec![egui::Event::PointerGone]);
    tour.settle();
    tour.shoot("dials-row-motion-blur")?;
    tour.paint_go(&["dialog/close"]);
    // Scale/Rotate: the angle on the bar over the canvas and in Tool
    // Property.
    tour.paint_command("edit.transform.rotate");
    tour.paint_go(&["tab/tool/1"]);
    tour.settle();
    tool_property_scroll(tour, -400.0);
    tour.shoot("dials-row-transform")?;
    tour.paint_command("edit.transform.cancel");
    tour.settle();
    // The animation camera's turn, in Tool Property with the Object
    // tool. Enter accepts the timeline and camera defaults.
    for command in ["anim.timeline.new", "anim.layer.camera"] {
        tour.paint_command(command);
        tour.settle();
        tour.camera.input.push(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        tour.settle();
    }
    tour.paint_command("tool.operation");
    tour.paint_go(&["tab/tool/1"]);
    tour.settle();
    tool_property_scroll(tour, -360.0);
    tour.shoot("dials-row-camera")?;
    tour.camera.size = size;
    Ok(())
}

/// The wheel over Tool Property (by points, down when negative), then
/// the pointer away.
fn tool_property_scroll(tour: &mut Tour<'_>, by: f32) {
    // Tool Property in the default layout's left column.
    tour.camera
        .input
        .push(vec![egui::Event::PointerMoved(egui::pos2(200.0, 450.0))]);
    tour.camera.input.push(vec![egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, by),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    }]);
    tour.camera.input.push(vec![egui::Event::PointerGone]);
    tour.settle();
}
