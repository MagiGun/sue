//! What a vector layer costs as it fills up, through the whole runtime:
//! landing one more stroke, undoing and redoing it, erasing, hovering,
//! picking and moving a line, with 100, 5,000 and 50,000 lines of about
//! 60 samples already there. Ignored: it prints times. Run it with
//! `cargo test -p sue --lib -- --ignored --nocapture vector_layer_costs`;
//! `SUE_VECTOR_BENCH=4000x4000:100,5000` narrows it to one canvas.

use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, vec2};
use std::time::Duration;
use sue_core::EntityId;
use sue_core::clock::Instant;
use sue_paint::vector;

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn top(driver: &PaintDriver) -> EntityId {
    let arena = &driver.runtime.engine.world.arena;
    let picture = arena
        .iter()
        .find(|(_, entity)| sue_model::picture::is_picture(entity))
        .map(|(_, entity)| entity.id())
        .expect("a picture");
    sue_paint::doc::layers(arena, picture)
        .into_iter()
        .last()
        .expect("a layer")
        .id
}

fn count(driver: &PaintDriver, layer: EntityId) -> usize {
    vector::geometry(&driver.runtime.engine.world.arena, layer).count(sue_model::Domain::Primitive)
}

/// One frame with `events`, timed.
fn timed(driver: &mut PaintDriver, events: Vec<Event>) -> Duration {
    let start = Instant::now();
    driver.step(events);
    start.elapsed()
}

/// A command, and the frame that shows what it did, timed.
fn command(driver: &mut PaintDriver, name: &str) -> [Duration; 2] {
    let start = Instant::now();
    driver.command(name);
    let done = start.elapsed();
    driver.step(Vec::new());
    [done, start.elapsed() - done]
}

/// The shortest times of doing `what` a few times, so that other work of
/// the machine counts little.
fn best<const N: usize>(mut what: impl FnMut() -> [Duration; N]) -> [Duration; N] {
    let mut out = [Duration::MAX; N];
    for _ in 0..5 {
        for (best, time) in out.iter_mut().zip(what()) {
            *best = time.min(*best);
        }
    }
    out
}

fn ms<const N: usize>(times: [Duration; N]) -> String {
    let shown = times.map(|time| format!("{:.1}", time.as_secs_f64() * 1000.0));
    format!("{} ms", shown.join(" + "))
}

/// A wave of 60 moves to the right of `from`.
fn wave(from: Pos2) -> Vec<Pos2> {
    (0..=60)
        .map(|i| {
            let t = i as f32;
            from + vec2(t * 3.0, (t * 0.2).sin() * 14.0)
        })
        .collect()
}

/// Presses at the first of `points`, moves through the rest and lifts;
/// what the frames from the lift until the stroke is in history took:
/// the slowest and all of them.
fn land(driver: &mut PaintDriver, points: &[Pos2]) -> (Duration, Duration) {
    let steps = driver.runtime.engine.history.depth();
    driver.step(vec![Event::PointerMoved(points[0])]);
    driver.step(vec![button(points[0], true)]);
    for &at in &points[1..] {
        driver.step(vec![Event::PointerMoved(at)]);
    }
    let mut worst = timed(driver, vec![button(*points.last().unwrap(), false)]);
    let mut all = worst;
    let began = Instant::now();
    while driver.runtime.engine.history.depth() == steps {
        let frame = timed(driver, Vec::new());
        worst = worst.max(frame);
        all += frame;
        assert!(
            began.elapsed() < Duration::from_secs(120),
            "never landed, slowest frame {worst:?}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    (worst, all)
}

/// Drags from `points[0]` through the rest: the press's frame, the
/// slowest move's and the lift's.
fn drag(driver: &mut PaintDriver, points: &[Pos2]) -> [Duration; 3] {
    driver.step(vec![Event::PointerMoved(points[0])]);
    let press = timed(driver, vec![button(points[0], true)]);
    let moved = points[1..]
        .iter()
        .map(|&at| timed(driver, vec![Event::PointerMoved(at)]))
        .max()
        .unwrap_or_default();
    let lift = timed(driver, vec![button(*points.last().unwrap(), false)]);
    [press, moved, lift]
}

/// `line` laid over the canvas `total` times, the middle left to it.
fn spread(line: &vector::Line, total: usize, size: [u32; 2]) -> Vec<vector::Line> {
    let from = line.samples[0].at;
    (0..total)
        .map(|index| {
            let chance = |stream| sue_brush::math::chance(9, index as u64, stream);
            let to = [
                chance(1) * (size[0] as f32 - 220.0) + 10.0,
                chance(2) * (size[1] as f32 - 60.0) + 30.0,
            ];
            let mut copy = line.clone();
            // Each its own color: a stroke that changes no pixel lays none.
            copy.colors[0] = [chance(3), chance(4), chance(5)];
            for sample in &mut copy.samples {
                sample.at[0] += to[0] - from[0];
                sample.at[1] += to[1] - from[1];
            }
            if let Some(engine) = &mut copy.engine {
                engine.seed = index as u64 + 1;
            }
            copy
        })
        .collect()
}

/// Lays the first line of the top layer over it until it has `total`;
/// how many samples they have.
pub(super) fn fill(driver: &mut PaintDriver, total: usize, size: [u32; 2]) -> usize {
    let layer = top(driver);
    let arena = &mut driver.runtime.engine.world.arena;
    let first = vector::layer_lines(arena, layer).remove(0);
    let mut lines = spread(&first, total - 1, size);
    lines.insert(0, first);
    let geometry = vector::to_geometry(&lines);
    let samples = geometry.count(sue_model::Domain::Point);
    let mut mend = vector::Mend::begin(arena, layer).expect("a vector layer");
    mend.show(arena, geometry);
    drop((mend, lines));
    driver.settle(6);
    samples
}

fn costs(size: [u32; 2], total: usize) {
    let (runtime, root) = runtime(&format!("paint-vector-bench-{}-{total}", size[0]));
    last_canvas(&root, size[0], size[1]);
    let mut driver = PaintDriver::with(runtime, root);
    driver.command("layer.new.vector");
    driver.command("view.actual");
    driver.command("subtool.pen.G-pen");
    driver.settle(6);
    let layer = top(&driver);
    let middle = paint_middle(&driver.runtime);
    land(&mut driver, &wave(middle));
    let samples = fill(&mut driver, total, size);
    println!(
        "== {} by {}, {total} lines, {samples} samples",
        size[0], size[1]
    );
    let below = middle + vec2(-40.0, 90.0);
    // Undo takes each away again, so every one lands on the same layer.
    let [worst, undo, shown, redo, again] = best(|| {
        let (worst, _) = land(&mut driver, &wave(below));
        let [undo, shown] = command(&mut driver, "edit.undo");
        let [redo, again] = command(&mut driver, "edit.redo");
        driver.command("edit.undo");
        driver.settle(2);
        [worst, undo, shown, redo, again]
    });
    println!("a stroke lands {}", ms([worst]));
    println!("undo {}, redo {}", ms([undo, shown]), ms([redo, again]));
    assert_eq!(count(&driver, layer), total);
    sharp_costs(&driver, layer, size);
    driver.command("tool.operation");
    driver.settle(3);
    let hover = |driver: &mut PaintDriver| {
        let mut at = 0.0;
        best(|| {
            at += 9.0;
            [timed(
                driver,
                vec![Event::PointerMoved(middle + vec2(at, 4.0))],
            )]
        })
    };
    println!("Object, hover {}", ms(hover(&mut driver)));
    let on = middle + vec2(6.0, 5.0);
    let by = [
        on,
        on + vec2(4.0, -3.0),
        on + vec2(9.0, -8.0),
        on + vec2(14.0, -9.0),
    ];
    let edit = |driver: &mut PaintDriver, name: &str, points: &[Pos2]| {
        let [press, moved, lift, undo, shown] = best(|| {
            let steps = driver.runtime.engine.history.depth();
            let [press, moved, lift] = drag(driver, points);
            assert_eq!(driver.runtime.engine.history.depth(), steps + 1, "{name}");
            let [undo, shown] = command(driver, "edit.undo");
            driver.settle(2);
            [press, moved, lift, undo, shown]
        });
        println!(
            "{name}: press {}, slowest move {}, let go {}, undo {}",
            ms([press]),
            ms([moved]),
            ms([lift]),
            ms([undo, shown])
        );
    };
    edit(&mut driver, "Object", &by);
    println!(
        "Object, hover with a line picked {}",
        ms(hover(&mut driver))
    );
    driver.command("tool.correct_line");
    driver.settle(3);
    println!("Correct line, hover {}", ms(hover(&mut driver)));
    edit(&mut driver, "Correct line", &by);
    driver.command("subtool.eraser.Vector");
    driver.command("window.tool_property");
    driver.settle(4);
    if driver.rect_of("Erase up to intersection").is_none() {
        driver.command("window.tool_property");
        driver.settle(4);
    }
    let mut chosen = "Erase up to intersection";
    for mode in [
        "Erase up to intersection",
        "Erase touched area",
        "Whole line",
    ] {
        if mode != chosen {
            driver.click_text(chosen);
            driver.settle(3);
            driver.click_text(mode);
            driver.settle(3);
            chosen = mode;
        }
        let across = middle + vec2(60.0, -34.0);
        let points: Vec<Pos2> = (0..8)
            .map(|i| across + vec2(i as f32, i as f32 * 9.0))
            .collect();
        edit(&mut driver, mode, &points);
    }
}

/// What the lines in the middle of `layer` cost painted larger, for a
/// part of 128 by 128 pixels.
fn sharp_costs(driver: &PaintDriver, layer: EntityId, size: [u32; 2]) {
    let arena = &driver.runtime.engine.world.arena;
    let [x, y] = size.map(|v| i64::from(v / 2));
    for scale in [2, 4, 8, 16] {
        let mut sharp = false;
        let [asked, painted] = best(|| {
            let start = Instant::now();
            let part = vector::Sharp::of(arena, layer, [x, y, x + 128, y + 128], scale);
            let asked = start.elapsed();
            sharp = part.and_then(|part| part.render()).is_some();
            [asked, start.elapsed() - asked]
        });
        println!(
            "128 by 128 {scale} times as large: asked {}, painted {} ({})",
            ms([asked]),
            ms([painted]),
            if sharp { "sharp" } else { "none" }
        );
    }
}

#[test]
fn strokes_as_the_pen_drew_them_can_be_painted_larger() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let (runtime, root) = runtime("paint-vector-sharp");
    last_canvas(&root, 900, 700);
    let mut driver = PaintDriver::with(runtime, root);
    driver.command("layer.new.vector");
    driver.command("view.actual");
    driver.settle(6);
    let layer = top(&driver);
    let middle = paint_middle(&driver.runtime);
    for (at, brush) in ["pen.G-pen", "pencil.Pencil", "brush.Dry_ink"]
        .iter()
        .enumerate()
    {
        driver.command(&format!("subtool.{brush}"));
        driver.settle(4);
        land(&mut driver, &wave(middle + vec2(-90.0, at as f32 * 9.0)));
        assert_eq!(count(&driver, layer), at + 1, "{brush}");
        let arena = &driver.runtime.engine.world.arena;
        // All of the layer, so wherever the stroke lies.
        let part = vector::Sharp::of(arena, layer, [0, 0, 900, 700], 2).expect("dry lines");
        let large = part.render().expect("the lines are what the layer shows");
        assert_eq!([large.width(), large.height()], [1800, 1400]);
        assert!(large.bytes().unwrap().iter().any(|value| *value > 0));
    }
}

#[test]
#[ignore = "a benchmark: prints what a vector layer costs"]
fn vector_layer_costs() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    if let Ok(only) = std::env::var("SUE_VECTOR_BENCH") {
        let (size, counts) = only.split_once(':').expect("WxH:N,N");
        let (w, h) = size.split_once('x').expect("WxH");
        for count in counts.split(',') {
            costs(
                [w.parse().unwrap(), h.parse().unwrap()],
                count.parse().unwrap(),
            );
        }
        return;
    }
    for total in [100, 5_000, 50_000] {
        costs([4_000, 4_000], total);
    }
    for total in [100, 50_000] {
        costs([15_000, 16_000], total);
    }
}
