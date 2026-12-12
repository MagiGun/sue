//! Issue 13: transforming a selection was laggy. A box over most of a
//! big picture is dragged with Scale/Rotate in the running Sue Paint and
//! its frames are timed: a drag frame must not resample the layer or
//! recomposite the picture.

use super::*;

/// The frames of a transform dragged over a `width` by `height` picture
/// filled all over: the mean and worst drag frame, the release and the
/// keep (Enter), in ms, and the kept layer's bounds.
fn transform_frames(width: i64, height: i64) -> (f64, f64, f64, f64, Option<[u32; 4]>) {
    let (mut runtime, root) = runtime("paint-transform-speed");
    for (key, value) in [("sue_paint.width", width), ("sue_paint.height", height)] {
        let _ = runtime
            .engine
            .world
            .rice
            .set(key, sue_rice::RiceValue::Int(value));
    }
    let mut paint = PaintDriver::with(runtime, root);
    paint.command("select.all");
    paint.settle(2);
    paint.command("edit.fill");
    paint.settle(2);
    paint.command("edit.transform.scale");
    paint.settle(4);
    let timed = |paint: &mut PaintDriver, events: Vec<egui::Event>| {
        let begun = Instant::now();
        paint.step(events);
        begun.elapsed().as_secs_f64() * 1000.0
    };
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let corner = |paint: &PaintDriver| {
        sue_paint::shown_buttons(&paint.ctx)
            .into_iter()
            .find(|(found, _)| found == "mark.transform.corner.0")
            .map(|(_, rect)| rect.center())
    };
    let first = corner(&paint).expect("the transform box is up");
    // Off the rotation centre in the middle, inside the box: it moves.
    let from = paint_middle(&paint.runtime) + vec2(60.0, 40.0);
    timed(&mut paint, vec![egui::Event::PointerMoved(from)]);
    timed(&mut paint, vec![press(from, true)]);
    let mut at = from;
    let mut times = Vec::new();
    for _ in 0..30 {
        at += vec2(3.0, 2.0);
        times.push(timed(&mut paint, vec![egui::Event::PointerMoved(at)]));
    }
    let release = timed(&mut paint, vec![press(at, false)]);
    paint.settle(2);
    let moved = corner(&paint).expect("the box is still up") - first;
    assert!(moved.length() > 40.0, "the box was dragged: {moved:?}");
    let keep = timed(
        &mut paint,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    paint.settle(2);
    let applet = paint
        .runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|applet| applet.focus())
        .unwrap();
    let arena = &paint.runtime.engine.world.arena;
    let layer = sue_paint::doc::layers(arena, applet).last().unwrap().id;
    let bounds = sue_paint::doc::raster(arena, layer).and_then(|raster| {
        sue_paint::warp::bounds(raster.bytes()?, raster.width(), raster.height())
    });
    let _ = std::fs::remove_dir_all(&paint.root);
    // The first moves start the drag: the frames after it are the drag.
    let drag = &times[2..];
    let mean = drag.iter().sum::<f64>() / drag.len() as f64;
    let worst = drag.iter().copied().fold(0.0, f64::max);
    (mean, worst, release, keep, bounds)
}

/// Frame times of a transform dragged over a 4000 by 3000 picture
/// (`cargo nextest run --release -p sue transform_frame_speed
/// --run-ignored only --no-capture`).
#[test]
#[ignore = "a benchmark"]
fn transform_frame_speed() {
    let (mean, worst, release, keep, bounds) = transform_frames(4000, 3000);
    println!(
        "4000x3000 transform drag: frame mean {mean:.2} ms, worst {worst:.2} ms, release {release:.2} ms, keep {keep:.2} ms, kept {bounds:?}"
    );
}

/// A drag of the transform box costs far less than laying the piece in:
/// while the handle is held the pieces are a ghost drawn through the box,
/// and only the frame that lets go does the pixel work. The piece then
/// stands where it was dragged.
#[test]
fn dragging_a_transform_does_no_pixel_work_each_frame() {
    let (mean, _, release, _, bounds) = transform_frames(3000, 2000);
    assert!(
        mean * 4.0 < release,
        "a drag frame ({mean:.2} ms) is far cheaper than the release ({release:.2} ms)"
    );
    let [x0, y0, x1, y1] = bounds.expect("the piece is kept");
    assert!(x0 > 0 && y0 > 0, "moved right and down: {:?}", [x0, y0]);
    // A move by part of a pixel spreads it by one.
    assert!(
        (x1 - x0).abs_diff(3000) <= 1 && (y1 - y0).abs_diff(2000) <= 1,
        "the same size: {:?}",
        [x0, y0, x1, y1]
    );
}
