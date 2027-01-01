//! `SUE_SNAPSHOT_ONLY=pixel`: the pixel art tools on small pictures:
//! their Tool Property, what they show under the pointer and what they
//! leave.

use egui::{Event, Modifiers, PointerButton, Pos2};

use super::super::Tour;

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    picture(tour, 48, 32);
    pens(tour)?;
    figures(tour)?;
    dither(tour)?;
    palette(tour)?;
    tiled(tour)?;
    edits(tour)?;
    start(tour)
}

/// Opens a small picture with a figure on it, fitted to the canvas.
fn picture(tour: &mut Tour<'_>, width: u32, height: u32) {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, width, height)
        });
    super::open_paint(tour);
    tour.settle();
    tour.paint_command("view.fit");
    tour.paint_command("layer.new.raster_top");
    tour.settle();
}

/// The middle of the canvas on a desktop of this size.
fn middle(tour: &Tour<'_>) -> Pos2 {
    tour.camera.layout_rect().center() + egui::vec2(-20.0, -20.0)
}

/// Drags through `path` (points from the canvas's middle), one frame a
/// move, and lets go unless `held`.
fn drag(tour: &mut Tour<'_>, path: &[[f32; 2]], held: bool) {
    let middle = middle(tour);
    let at = |p: [f32; 2]| middle + egui::vec2(p[0], p[1]);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(at(path[0]))]);
    input.push(vec![button(at(path[0]), true)]);
    for leg in path.windows(2) {
        for step in 1..=8 {
            let t = step as f32 / 8.0;
            let point = [0, 1].map(|i| leg[0][i] + (leg[1][i] - leg[0][i]) * t);
            input.push(vec![Event::PointerMoved(at(point))]);
        }
    }
    if !held {
        input.push(vec![button(at(path[path.len() - 1]), false)]);
    }
    tour.settle();
}

fn lift(tour: &mut Tour<'_>, at: [f32; 2]) {
    let pos = middle(tour) + egui::vec2(at[0], at[1]);
    tour.camera.input.push(vec![Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    tour.settle();
}

/// The Pixel ellipse as it is dragged out and as it lies, filled, with a
/// selection of whole pixels over it.
fn figures(tour: &mut Tour<'_>) -> Result<(), String> {
    picture(tour, 48, 32);
    tour.paint_command("subtool.figure.Pixel_ellipse");
    drag(tour, &[[-230.0, -130.0], [90.0, 120.0]], true);
    tour.shoot("pixel-ellipse-live")?;
    lift(tour, [90.0, 120.0]);
    tour.paint_command("subtool.fill.Pixel_fill");
    drag(tour, &[[-70.0, 0.0]], false);
    tour.paint_command("subtool.selection.Ellipse");
    drag(tour, &[[-40.0, -60.0], [180.0, 100.0]], true);
    tour.shoot("pixel-selection-live")?;
    lift(tour, [180.0, 100.0]);
    tour.shoot("pixel-selection")?;
    tour.paint_command("select.none");
    tour.settle();
    Ok(())
}

/// A small picture tiled both ways with a stroke over its corner, held.
fn tiled(tour: &mut Tour<'_>) -> Result<(), String> {
    picture(tour, 24, 24);
    tour.paint_command("view.zoom_out");
    tour.paint_command("view.zoom_out");
    tour.paint_command("view.zoom_out");
    tour.paint_command("view.tiled_both");
    tour.paint_command("subtool.figure.Pixel_ellipse");
    drag(tour, &[[-60.0, -60.0], [60.0, 60.0]], false);
    tour.paint_command("subtool.pen.Pixel_pen");
    drag(tour, &[[90.0, 30.0], [170.0, 110.0], [230.0, 150.0]], true);
    tour.shoot("pixel-tiled-live")?;
    lift(tour, [230.0, 150.0]);
    Ok(())
}

/// `x` and `y` of the picture written, in points.
fn at(tour: &Tour<'_>, x: f32, y: f32) -> Pos2 {
    (Pos2::new(x, y).to_vec2() / tour.camera.ctx.pixels_per_point()).to_pos2()
}

/// A press and a lift at `x` and `y` of the picture written.
fn click(tour: &mut Tour<'_>, x: f32, y: f32) {
    let pos = at(tour, x, y);
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(pos)]);
    input.push(vec![button(true)]);
    input.push(vec![button(false)]);
    tour.settle();
}

/// A tiny picture in the Navigator, the menu, the New dialog and the
/// canvas it makes.
fn start(tour: &mut Tour<'_>) -> Result<(), String> {
    picture(tour, 16, 16);
    tour.shoot("pixel-tiny")?;
    click(tour, 76.0, 12.0);
    click(tour, 93.0, 518.0);
    tour.shoot("pixel-menu")?;
    click(tour, 1000.0, 884.0);
    tour.paint_command("file.new");
    tour.settle();
    click(tour, 730.0, 353.0);
    let list = at(tour, 700.0, 430.0);
    tour.camera.input.push(vec![
        Event::PointerMoved(list),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -2000.0),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);
    tour.settle();
    tour.shoot("pixel-new")?;
    // Pixel Art 32 x 32, then OK.
    click(tour, 663.0, 561.0);
    click(tour, 881.0, 651.0);
    tour.shoot("pixel-start")?;
    Ok(())
}

/// The outline's dialog over a figure, and Change Image Resolution.
fn edits(tour: &mut Tour<'_>) -> Result<(), String> {
    picture(tour, 32, 24);
    tour.paint_command("subtool.figure.Pixel_ellipse");
    drag(tour, &[[-120.0, -120.0], [120.0, 120.0]], false);
    tour.paint_command("pixel.outline");
    tour.settle();
    tour.shoot("pixel-outline")?;
    tour.camera.input.push(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    tour.settle();
    tour.paint_command("edit.resolution");
    tour.settle();
    tour.shoot("pixel-resolution")?;
    tour.camera.input.push(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    tour.settle();
    Ok(())
}

/// Reduce Colors over a picture with many, and the Shade pen's settings.
fn palette(tour: &mut Tour<'_>) -> Result<(), String> {
    picture(tour, 96, 64);
    tour.paint_command("subtool.gradient.Spectrum");
    drag(tour, &[[-260.0, -140.0], [220.0, 140.0]], false);
    tour.paint_command("pixel.reduce");
    tour.settle();
    tour.shoot("pixel-reduce")?;
    tour.camera.input.push(vec![Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    tour.settle();
    tour.paint_command("subtool.pen.Shade_pen");
    drag(tour, &[[-200.0, -100.0], [160.0, 100.0]], true);
    tour.shoot("pixel-shade-live")?;
    lift(tour, [160.0, 100.0]);
    Ok(())
}

/// A gradient of two colors in a pattern, and the Dither pen over it.
fn dither(tour: &mut Tour<'_>) -> Result<(), String> {
    picture(tour, 48, 32);
    tour.paint_command("subtool.gradient.Dither_Gradient");
    drag(tour, &[[-260.0, 0.0], [220.0, 0.0]], false);
    tour.shoot("pixel-dither-gradient")?;
    tour.paint_command("subtool.fill.Dither_fill");
    tour.paint_command("layer.new.raster_top");
    drag(tour, &[[0.0, 0.0]], false);
    tour.shoot("pixel-dither-fill")?;
    tour.paint_command("edit.clear");
    tour.paint_command("subtool.pen.Dither_pen");
    drag(tour, &[[-200.0, -100.0], [160.0, 100.0]], true);
    tour.shoot("pixel-dither-pen-live")?;
    lift(tour, [160.0, 100.0]);
    Ok(())
}

/// The Pixel pen at one pixel, a round one of five under the pointer, and
/// the Pixel eraser.
fn pens(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.paint_command("subtool.pen.Pixel_pen");
    drag(
        tour,
        &[
            [-260.0, -120.0],
            [-180.0, 60.0],
            [-60.0, 100.0],
            [40.0, -30.0],
        ],
        false,
    );
    tour.shoot("pixel-pen")?;
    tour.paint_command("subtool.eraser.Pixel_eraser");
    drag(tour, &[[-200.0, -60.0], [-120.0, 140.0]], true);
    tour.shoot("pixel-eraser-live")?;
    lift(tour, [-120.0, 140.0]);
    tour.shoot("pixel-eraser")
}
