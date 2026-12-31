//! Issue 13: transforming a selection was laggy. A box over most of a
//! big picture is dragged with Scale/Rotate in the running Sue Paint and
//! its frames are timed: a drag frame must not resample the layer or
//! recomposite the picture.

use super::*;

/// The frames of a transform dragged over a `width` by `height` picture
/// filled all over: the mean and worst drag frame, the release and the
/// keep (Enter), in ms, and the kept layer's bounds.
fn transform_frames(width: u32, height: u32) -> (f64, f64, f64, f64, Option<[u32; 4]>) {
    let (runtime, root) = runtime("paint-transform-speed");
    last_canvas(&root, width, height);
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
    let corner = |paint: &PaintDriver| {
        sue_paint::shown_buttons(&paint.ctx)
            .into_iter()
            .find_map(|(name, rect)| (name == "mark.transform.corner.0").then(|| rect.center()))
    };
    let first = corner(&paint).expect("the transform box is up");
    // Off the rotation centre in the middle, inside the box: it moves.
    let from = paint_middle(&paint.runtime) + vec2(60.0, 40.0);
    timed(&mut paint, vec![egui::Event::PointerMoved(from)]);
    timed(&mut paint, vec![primary(from, true)]);
    // Thirty frames of motion, three across and two down each.
    let path: Vec<Pos2> = (1..=30).map(|n| from + vec2(3.0, 2.0) * n as f32).collect();
    let times: Vec<f64> = path
        .iter()
        .map(|at| timed(&mut paint, vec![egui::Event::PointerMoved(*at)]))
        .collect();
    let end = *path.last().unwrap();
    let release = timed(&mut paint, vec![primary(end, false)]);
    paint.settle(2);
    let moved = corner(&paint).expect("the box is still up") - first;
    assert!(moved.length() > 40.0, "the box was dragged: {moved:?}");
    // The box goes once a worker has laid the piece in.
    let enter = key(egui::Key::Enter, egui::Modifiers::NONE);
    let begun = Instant::now();
    paint.step(vec![enter]);
    while corner(&paint).is_some() && begun.elapsed().as_secs() < 60 {
        std::thread::sleep(std::time::Duration::from_millis(1));
        paint.settle(1);
    }
    let keep = begun.elapsed().as_secs_f64() * 1000.0;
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
/// and only committing the off-edge piece grows its layer. Releasing
/// the handle keeps a live mesh until Enter so overscan is never lost.
#[test]
fn dragging_a_transform_does_no_pixel_work_each_frame() {
    let (mean, _, release, keep, bounds) = transform_frames(3000, 2000);
    assert!(
        mean * 4.0 < keep,
        "drag {mean:.2} ms, release {release:.2} ms, off-edge pixel commit {keep:.2} ms"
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
