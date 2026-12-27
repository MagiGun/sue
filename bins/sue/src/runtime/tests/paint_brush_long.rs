//! A long stroke of a heavy brush, through the whole runtime: its lift
//! does not wait for the stroke to be merged (the worker does that, and
//! the stroke lands a few frames later as one undo step), and whatever
//! is pressed meanwhile follows those pixels in history.
//!
//! The benchmark at the end is ignored: it times the frames of the
//! interface while such a stroke is drawn on a big canvas.

use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, vec2};
use std::time::Duration;
use sue_core::clock::Instant;

/// The top layer's bytes.
fn top(driver: &PaintDriver) -> Vec<u8> {
    let arena = &driver.runtime.engine.world.arena;
    let picture = arena
        .iter()
        .find(|(_, entity)| sue_model::picture::is_picture(entity))
        .map(|(_, entity)| entity.id())
        .expect("a picture");
    let layer = sue_paint::doc::layers(arena, picture)
        .into_iter()
        .last()
        .expect("a layer");
    sue_paint::doc::raster(arena, layer.id)
        .expect("pixels")
        .bytes()
        .expect("bytes")
        .to_vec()
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// A scribble of `count` moves about `middle`, `reach` points each way.
fn scribble(middle: Pos2, reach: egui::Vec2, count: usize) -> Vec<Pos2> {
    (0..=count)
        .map(|i| {
            let t = i as f32 / 12.0;
            middle + vec2(reach.x * (t * 1.9).sin(), reach.y * (t * 1.3 + 0.5).sin())
        })
        .collect()
}

/// Presses at the first of `points` and moves through the rest, a
/// frame each; each frame's time. No release.
fn press_and_draw(driver: &mut PaintDriver, points: &[Pos2]) -> Vec<Duration> {
    driver.step(vec![Event::PointerMoved(points[0])]);
    driver.step(vec![button(points[0], true)]);
    points[1..]
        .iter()
        .map(|&at| {
            let start = Instant::now();
            driver.step(vec![Event::PointerMoved(at)]);
            start.elapsed()
        })
        .collect()
}

/// Frames until the top layer is no longer `was`, at most a minute.
fn until_landed(driver: &mut PaintDriver, was: &[u8]) -> Vec<u8> {
    let began = Instant::now();
    loop {
        driver.step(Vec::new());
        let now = top(driver);
        if now != was {
            return now;
        }
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "the stroke never landed"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A big mixing brush and a view that shows the whole picture.
fn heavy_brush(driver: &mut PaintDriver) {
    driver.command("view.fit");
    driver.command("subtool.brush.Oil_paint");
    for _ in 0..6 {
        driver.command("brush.bigger");
    }
    driver.settle(3);
}

#[test]
fn a_long_heavy_stroke_lands_after_its_lift_as_one_undo_step() {
    let mut driver = PaintDriver::new("paint-brush-long");
    heavy_brush(&mut driver);
    let clear = top(&driver);
    let middle = paint_middle(&driver.runtime);
    let points = scribble(middle, vec2(300.0, 220.0), 160);
    press_and_draw(&mut driver, &points);
    let last = *points.last().unwrap();
    driver.step(vec![button(last, false)]);
    // The lift's frame does not merge a stroke this big: the layer is
    // as it was, and the stroke still shows from its worker.
    assert!(
        top(&driver) == clear,
        "the lift waited for the stroke to be merged"
    );
    let landed = until_landed(&mut driver, &clear);
    // One undo step, there and back.
    driver.command("edit.undo");
    driver.settle(2);
    assert!(top(&driver) == clear, "the stroke is one undo step");
    driver.command("edit.redo");
    driver.settle(2);
    assert!(top(&driver) == landed, "and comes back whole");
}

/// Run a close pair without allowing a compositor readback to finish
/// the first mark between contacts. The history entries, in order, must
/// be equal to the two incremental brush edits.
fn pair(driver: &mut PaintDriver, same_frame: bool, undo_before_landing: bool) {
    let clear = top(driver);
    let steps = driver.runtime.engine.history.depth();
    let middle = paint_middle(&driver.runtime);
    let points = scribble(middle, vec2(300.0, 220.0), 122);
    press_and_draw(driver, &points);
    let up = button(*points.last().unwrap(), false);
    let second = [middle - vec2(73., 0.), middle + vec2(61., 33.)];
    let down = button(second[0], true);
    if same_frame {
        driver.step(vec![up, Event::PointerMoved(second[0]), down]);
    } else {
        driver.step(vec![up]);
        driver.step(vec![Event::PointerMoved(second[0]), down]);
    }
    for index in 1..=8 {
        let at = second[0] + (second[1] - second[0]) * (index as f32 / 8.0);
        driver.step(vec![Event::PointerMoved(at)]);
    }
    driver.step(vec![button(second[1], false)]);
    let mut frames = Vec::new();
    if undo_before_landing {
        driver.command("edit.undo");
        driver.settle(3);
        assert_eq!(
            driver.runtime.engine.history.depth(),
            steps + 1,
            "undo must leave just the first mark"
        );
    } else {
        until_steps(driver, steps + 2, &mut frames);
        let both = top(driver);
        driver.command("edit.undo");
        driver.settle(2);
        let first = top(driver);
        assert!(both != first, "second mark missing");
        driver.command("edit.redo");
        driver.settle(2);
        assert!(top(driver) == both, "redo changed the mixed pixels");
        driver.command("edit.undo");
        driver.settle(2);
    }
    let first = top(driver);
    assert!(first != clear, "first mark missing");
    driver.command("edit.undo");
    driver.settle(2);
    assert!(
        top(driver) == clear,
        "two undos should restore the starting layer"
    );
    assert_eq!(driver.runtime.engine.history.depth(), steps);
    driver.command("edit.redo");
    driver.settle(2);
    assert!(top(driver) == first, "the first mark changed");
    driver.command("edit.redo");
    driver.settle(2);
    assert!(top(driver) != first, "redo lost the second mark");
    assert_eq!(driver.runtime.engine.history.depth(), steps + 2);
}

#[test]
fn a_second_press_during_a_heavy_stroke_preserves_the_contact_order_and_pixels() {
    let mut driver = PaintDriver::new("paint-brush-long-press");
    heavy_brush(&mut driver);
    pair(&mut driver, false, false);
}

#[test]
fn a_same_frame_lift_and_press_can_be_undone_immediately() {
    let mut driver = PaintDriver::new("paint-brush-quick-replace");
    heavy_brush(&mut driver);
    pair(&mut driver, true, true);
}

/// The frames of the interface while a long stroke of a heavy brush is
/// drawn, and its lift: `cargo test --release -p sue --lib --
/// --ignored --nocapture heavy_stroke_frames`.
#[test]
#[ignore = "a benchmark: prints the interface's frame times"]
fn heavy_stroke_frames_benchmark() {
    let mut driver = PaintDriver::new("paint-brush-long-bench");
    driver.command("view.fit");
    for name in ["Oil_paint", "Round_watercolor_brush", "Gouache"] {
        driver.command(&format!("subtool.brush.{name}"));
        for _ in 0..6 {
            driver.command("brush.bigger");
        }
        driver.settle(3);
        let clear = top(&driver);
        let middle = paint_middle(&driver.runtime);
        let points = scribble(middle, vec2(300.0, 220.0), 1200);
        let mut frames = press_and_draw(&mut driver, &points);
        let start = Instant::now();
        driver.step(vec![button(*points.last().unwrap(), false)]);
        let lift = start.elapsed();
        let start = Instant::now();
        until_landed(&mut driver, &clear);
        let landed = start.elapsed();
        frames.sort();
        println!(
            "{name}: {} frames, median {:?}, 99th {:?}, worst {:?}; lift {lift:?}, landed after {landed:?}",
            frames.len(),
            frames[frames.len() / 2],
            frames[frames.len() * 99 / 100],
            frames[frames.len() - 1],
        );
        driver.command("edit.undo");
        driver.settle(2);
    }
}

/// Wait for history without reading a full layer on each frame. Besides
/// timing the press, record any pause shifted to the following frames.
fn until_steps(driver: &mut PaintDriver, steps: usize, frames: &mut Vec<Duration>) {
    let started = Instant::now();
    while driver.runtime.engine.history.depth() < steps {
        let start = Instant::now();
        driver.step(Vec::new());
        frames.push(start.elapsed());
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "a brush contact never landed"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(driver.runtime.engine.history.depth(), steps);
}

/// A fast second press must not wait for a large first mark. Run in a
/// foreground process for absolute numbers. The ordinary test checks ink
/// and history without tying a CI result to the speed of one machine.
#[test]
#[ignore = "benchmark of a quick new pen press while the last line settles"]
fn rapid_brush_frames() {
    // By default send frames as fast as the UI can take them. A fixed
    // input interval also measures how far a brush lags a paced hand.
    let cadence = std::env::var("SUE_BRUSH_BENCH_HZ")
        .ok()
        .and_then(|hz| hz.parse::<u32>().ok())
        .filter(|hz| *hz > 0)
        .map(|hz| Duration::from_secs_f64(1. / f64::from(hz)));
    for name in ["Oil_paint", "Round_watercolor_brush", "Gouache"] {
        let mut driver = PaintDriver::new(&format!("paint-brush-overlap-{name}"));
        driver.command("view.fit");
        driver.command(&format!("subtool.brush.{name}"));
        for _ in 0..6 {
            driver.command("brush.bigger");
        }
        driver.settle(4);
        let middle = paint_middle(&driver.runtime);
        let points = scribble(middle, vec2(255., 174.), 70);
        let steps = driver.runtime.engine.history.depth();
        let mut presses = Vec::new();
        let mut lifts = Vec::new();
        let mut following = Vec::new();
        let mut completed = Vec::new();
        let mut outstanding = 0;
        let mut moves = Vec::new();
        let mut pairs = Vec::new();
        for run in 0..20 {
            let began = Instant::now();
            if let Some(cadence) = cadence {
                driver.step(vec![Event::PointerMoved(points[0])]);
                driver.step(vec![button(points[0], true)]);
                for &pos in points.iter().skip(1) {
                    let tick = Instant::now();
                    driver.step(vec![Event::PointerMoved(pos)]);
                    moves.push(tick.elapsed());
                    std::thread::sleep(cadence.saturating_sub(tick.elapsed()));
                }
            } else {
                moves.extend(press_and_draw(&mut driver, &points));
            }
            let start = Instant::now();
            driver.step(vec![button(*points.last().unwrap(), false)]);
            lifts.push(start.elapsed());
            let p = middle - vec2(77., (run - 10) as f32 * 6.);
            let start = Instant::now();
            driver.step(vec![button(p, true)]);
            presses.push(start.elapsed());
            outstanding += usize::from(driver.runtime.engine.history.depth() == steps);
            let q = p + vec2(139., 22.);
            for events in [vec![Event::PointerMoved(q)], vec![button(q, false)]] {
                let t = Instant::now();
                driver.step(events);
                following.push(t.elapsed());
            }
            until_steps(&mut driver, steps + 2, &mut following);
            completed.push(start.elapsed());
            pairs.push(began.elapsed());
            driver.command("edit.undo");
            driver.command("edit.undo");
            driver.settle(2);
            assert_eq!(driver.runtime.engine.history.depth(), steps);
        }
        let stats = |mut v: Vec<Duration>| {
            v.sort();
            [
                v[v.len() / 2],
                v[(v.len() * 95).div_ceil(100) - 1],
                *v.last().unwrap(),
            ]
        };
        println!(
            "Pace {cadence:?}, move frames {:?}, from first press to both committed {:?}",
            stats(moves),
            stats(pairs)
        );
        println!(
            "{name} [median,p95,max] first lift {:?} second press {:?} following frames {:?} both landed {:?} asynchronous {outstanding}/20",
            stats(lifts),
            stats(presses),
            stats(following),
            stats(completed),
        );
    }
}
