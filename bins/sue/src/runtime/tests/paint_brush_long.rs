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
        // As often as a window draws: without a pause the frames would
        // take a core of their own from the stroke.
        std::thread::sleep(Duration::from_millis(16).saturating_sub(start.elapsed()));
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

/// A host that takes textures as a graphics card without Vulkan does: a
/// copy of what changed.
#[derive(Default)]
struct Card {
    held: std::collections::HashMap<u64, (u64, Vec<u8>)>,
    sent: Arc<std::sync::atomic::AtomicUsize>,
}

impl sue_platform::TextureUpload for Card {
    fn texture(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        nearest: bool,
    ) -> Option<egui::TextureId> {
        self.texture_changed(key, version, size, channels, pixels, nearest, &|_| None)
    }

    fn texture_changed(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        _nearest: bool,
        changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Option<egui::TextureId> {
        let id = Some(egui::TextureId::User(key));
        let had = self.held.get(&key).map(|(version, _)| *version);
        if had == Some(version) {
            return id;
        }
        let rects = had.and_then(changed);
        let held = self.held.entry(key).or_default();
        held.0 = version;
        let mut sent = 0;
        match rects.filter(|_| held.1.len() == pixels.len()) {
            Some(rects) => {
                for [x0, y0, x1, y1] in rects {
                    for y in y0..y1 {
                        let row = |x: u32| {
                            (y as usize * size[0] as usize + x as usize) * usize::from(channels)
                        };
                        held.1[row(x0)..row(x1)].copy_from_slice(&pixels[row(x0)..row(x1)]);
                        sent += row(x1) - row(x0);
                    }
                }
            }
            None => {
                held.1 = pixels.to_vec();
                sent = pixels.len();
            }
        }
        self.sent
            .fetch_add(sent, std::sync::atomic::Ordering::Relaxed);
        id
    }
}

/// A 900 px G-pen on a canvas of 15,095 by 16,517 pixels seen whole, as a
/// tester drew on a small computer: what the window waits for. Run it with
/// few cores (`start /affinity 3`) and look at the longest frames.
#[test]
#[ignore = "a benchmark: prints the interface's frame times"]
fn huge_canvas_frames_benchmark() {
    let side = |key: &str, or: u32| {
        std::env::var(key)
            .ok()
            .and_then(|side| side.parse().ok())
            .unwrap_or(or)
    };
    let (width, height) = (side("SUE_WIDE", 15_095), side("SUE_HIGH", 16_517));
    let brush = std::env::var("SUE_BRUSH").unwrap_or_else(|_| "pen.G-pen".to_owned());
    let size = side("SUE_SIZE", 900);
    // As the window's own loop does.
    sue_platform::serve_interface_first();
    let (runtime, root) = runtime("huge-canvas");
    last_canvas(&root, width, height);
    let began = Instant::now();
    let mut driver = PaintDriver::with(runtime, root);
    let card = Card::default();
    let sent = Arc::clone(&card.sent);
    driver.textures = Some(Box::new(card));
    driver.command("view.fit");
    driver.command(&format!("subtool.{brush}"));
    driver.settle(3);
    // As large as the command bar says.
    let shown = |driver: &PaintDriver| -> f32 {
        let texts = driver.texts.iter();
        let mut sizes = texts.filter_map(|(text, _)| text.strip_suffix("\npx")?.parse().ok());
        sizes.next().expect("the brush size")
    };
    while shown(&driver) < size as f32 {
        driver.command("brush.bigger");
        driver.settle(1);
    }
    let size = shown(&driver);
    driver.settle(3);
    println!(
        "{width}x{height}, {brush} {size} px; open after {:?}",
        began.elapsed()
    );
    let taken = || sent.swap(0, std::sync::atomic::Ordering::Relaxed) >> 20;
    taken();
    let middle = paint_middle(&driver.runtime);
    let ms = |time: Duration| format!("{:.0}", time.as_secs_f64() * 1000.0);
    for run in 0..3 {
        let points = scribble(middle, vec2(240.0, 260.0), 120);
        let depth = driver.runtime.engine.history.depth();
        driver.step(vec![Event::PointerMoved(points[0])]);
        let start = Instant::now();
        driver.step(vec![button(points[0], true)]);
        let press = start.elapsed();
        let mut frames = Vec::new();
        let drawing = Instant::now();
        for (index, &at) in points[1..].iter().enumerate() {
            let start = Instant::now();
            driver.step(vec![Event::PointerMoved(at)]);
            frames.push(start.elapsed());
            // A hand's pace.
            let due = Duration::from_millis(16 * (index as u64 + 1));
            std::thread::sleep(due.saturating_sub(drawing.elapsed()));
        }
        let drawn = drawing.elapsed();
        let start = Instant::now();
        driver.step(vec![button(*points.last().unwrap(), false)]);
        let lift = start.elapsed();
        let mut after = Vec::new();
        let start = Instant::now();
        until_steps(&mut driver, depth + 1, &mut after);
        let landed = start.elapsed();
        for _ in 0..4 {
            let start = Instant::now();
            driver.step(Vec::new());
            after.push(start.elapsed());
        }
        let list: Vec<String> = frames.iter().map(|time| ms(*time)).collect();
        println!(
            "stroke {run}: press {} ms, 120 moves in {} ms (hand: 1920), lift {} ms, landed after {} ms, worst after {} ms, sent {} MB\n  {}",
            ms(press),
            ms(drawn),
            ms(lift),
            ms(landed),
            ms(after.iter().copied().max().unwrap_or_default()),
            taken(),
            list.join(" ")
        );
    }
}

/// What people do all day on a canvas of 15,095 by 16,517 pixels, step by
/// step, and the longest frame of each: the window waits for that. Run it
/// as the benchmark above; `SUE_STEPS` picks groups of steps (`lines`,
/// `select`, `transform`, `whole`, `merge`, `fill`, `view`, `mask`,
/// `save`), all of them without it.
#[test]
#[ignore = "a benchmark: prints the interface's longest frames"]
fn huge_canvas_everyday_benchmark() {
    let side = |key: &str, or: u32| {
        let given = std::env::var(key).ok();
        given.and_then(|side| side.parse().ok()).unwrap_or(or)
    };
    let (width, height) = (side("SUE_WIDE", 15_095), side("SUE_HIGH", 16_517));
    let picked = std::env::var("SUE_STEPS").ok();
    let wanted = |group: &str| {
        let picked = picked.as_deref();
        picked.is_none_or(|picked| picked.split_whitespace().any(|name| name == group))
    };
    sue_platform::serve_interface_first();
    let (runtime, root) = runtime("huge-everyday");
    last_canvas(&root, width, height);
    let mut driver = PaintDriver::with(runtime, root);
    // As people have it: what takes long is worked out beside the window.
    sue_paint::wait_for_edits(sue_paint::Patience::Moment);
    driver.textures = Some(Box::new(Card::default()));
    driver.command("view.fit");
    driver.command("subtool.pen.G-pen");
    driver.settle(6);
    let middle = paint_middle(&driver.runtime);
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    // Steps, a frame each, then what follows by itself until a second of
    // quiet frames: the longest frame, and what the quiet ones cost.
    let timed = |driver: &mut PaintDriver, name: &str, steps: Vec<Vec<Event>>| {
        let mut frames = Vec::new();
        for events in steps.into_iter().chain((0..60).map(|_| Vec::new())) {
            let start = Instant::now();
            driver.step(events);
            let took = start.elapsed();
            frames.push(took);
            std::thread::sleep(Duration::from_millis(16).saturating_sub(took));
        }
        let longest = |frames: &[Duration]| ms(frames.iter().copied().max().unwrap_or_default());
        let mut rest = frames[frames.len() - 20..].to_vec();
        rest.sort_unstable();
        println!(
            "{name:<40} longest {:>6.0} ms, {:>2} over 34 ms, at rest {:>4.0} ms",
            longest(&frames),
            frames.iter().filter(|time| ms(**time) > 34.0).count(),
            ms(rest[10]),
        );
    };
    let dragged = |points: Vec<Pos2>| {
        let (first, last) = (points[0], *points.last().unwrap());
        let mut steps = vec![vec![Event::PointerMoved(first)], vec![button(first, true)]];
        steps.extend(points[1..].iter().map(|&at| vec![Event::PointerMoved(at)]));
        steps.push(vec![button(last, false)]);
        steps
    };
    let command = |driver: &mut PaintDriver, name: &str| {
        let start = Instant::now();
        driver.command(name);
        let first = ms(start.elapsed());
        timed(
            driver,
            &format!("{name} ({first:.0} ms at once)"),
            Vec::new(),
        );
    };
    let aside = || -> Vec<Pos2> {
        let by = |k: u8| vec2(24.0, 14.0) + vec2(3.0, 2.0) * f32::from(k);
        (0..=20).map(|k| middle + by(k)).collect()
    };
    let enter = || vec![vec![key(egui::Key::Enter, Modifiers::NONE)]];
    let mark = dragged(scribble(middle, vec2(200.0, 220.0), 40));
    let select = |driver: &mut PaintDriver| {
        driver.command("tool.selection");
        let along = |k: u8| middle + vec2(60.0, 60.0) * (f32::from(k) / 10.0 - 1.0);
        let across = dragged((0..=20).map(along).collect());
        timed(driver, "a rectangle selected", across);
    };
    println!("{width}x{height}");
    timed(&mut driver, "a line", mark.clone());
    if wanted("lines") {
        command(&mut driver, "edit.undo");
        command(&mut driver, "edit.redo");
        command(&mut driver, "layer.new");
        timed(&mut driver, "a line on the new layer", mark.clone());
        command(&mut driver, "layer.toggle.visible");
        command(&mut driver, "layer.toggle.visible");
    }
    if wanted("select") {
        select(&mut driver);
        command(&mut driver, "subtool.pen.G-pen");
        timed(&mut driver, "a line held to the selection", mark.clone());
        for name in ["edit.undo", "select.invert", "select.all", "edit.clear"] {
            command(&mut driver, name);
        }
        command(&mut driver, "edit.undo");
        command(&mut driver, "select.none");
    }
    if wanted("transform") {
        select(&mut driver);
        command(&mut driver, "edit.transform.scale");
        timed(&mut driver, "the box moved", dragged(aside()));
        timed(&mut driver, "the transform kept", enter());
        command(&mut driver, "edit.undo");
        command(&mut driver, "select.none");
    }
    if wanted("whole") {
        command(&mut driver, "edit.transform.scale");
        timed(&mut driver, "the whole layer's box moved", dragged(aside()));
        timed(&mut driver, "the whole layer's kept", enter());
        command(&mut driver, "edit.undo");
        command(&mut driver, "select.none");
    }
    if wanted("merge") {
        command(&mut driver, "layer.duplicate");
        command(&mut driver, "layer.merge_down");
    }
    if wanted("fill") {
        command(&mut driver, "tool.fill");
        let outside = vec![middle + vec2(-230.0, 0.0); 2];
        timed(&mut driver, "a fill outside the lines", dragged(outside));
        command(&mut driver, "edit.undo");
    }
    if wanted("view") {
        for name in ["view.zoom_in", "view.zoom_in", "view.actual", "view.fit"] {
            command(&mut driver, name);
        }
    }
    if wanted("mask") {
        select(&mut driver);
        command(&mut driver, "layer.mask.outside");
        command(&mut driver, "select.none");
    }
    if wanted("save") {
        command(&mut driver, "file.save");
    }
}
