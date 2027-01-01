//! The stroke worker from the outside: a stroke laid on the shared pool,
//! shown live, merged as one edit that undoes exactly, given up without a
//! trace, the same pixels on every thread count, and the time it takes.
//!
//! Set `SUE_BRUSH_SHOTS` to a folder to have the live and the committed
//! strokes drawn there as PNG pictures, for looking at by eye.

use std::sync::Arc;
use std::time::Duration;
use sue_core::clock::Instant;

use sue_brush::buffer::TILE;
use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::raster::PixelRect;
use sue_brush::worker::{Brush, LiveView, SLICE_PIXELS, Stroke, StrokeWorker, shared_pool};
use sue_core::txn::RasterEdit;
use sue_core::{
    Arena, ComponentData, ComponentKind, EntityId, JobPool, PixelFormat, RasterTile2D, UndoStack,
};
use sue_model::BrushPreset;
use sue_model::brush::{Binding, Taper, TaperMode, input, param};

// ---------------------------------------------------------------------
// Brushes and strokes to test with
// ---------------------------------------------------------------------

/// The device's packets a second.
const RATE: f64 = 200.0;

/// A round pen of `size` whose size follows pressure from 15 %, with
/// `hardness` and a taper at both ends (10 and 30 px of the line).
fn pen(size: f32, hardness: f32) -> BrushPreset {
    let mut preset = BrushPreset::new("Test pen");
    preset.set(param::SIZE, size);
    preset.set(param::HARDNESS, hardness);
    preset
        .dynamics
        .push(Binding::new(param::SIZE, input::PRESSURE).range(0.15, 1.0));
    preset.input.stabilization = 10;
    preset.taper = Taper {
        start: 10.0,
        end: 30.0,
        mode: TaperMode::Length,
        ..Taper::default()
    };
    preset
}

/// A pencil: lighter, its opacity following pressure too.
fn pencil(size: f32) -> BrushPreset {
    let mut preset = pen(size, 0.8);
    preset.set(param::OPACITY, 0.9);
    preset.set(param::FLOW, 0.85);
    preset
        .dynamics
        .push(Binding::new(param::OPACITY, input::PRESSURE).range(0.3, 1.0));
    preset
}

/// A wavy stroke from `from` to `to`, `seconds` long, pressing in and out,
/// lifted at its end.
fn wave(from: [f32; 2], to: [f32; 2], seconds: f64, swing: f32) -> Vec<Sample> {
    let count = (seconds * RATE).round() as usize;
    let mut samples = Vec::new();
    for i in 0..=count {
        let s = i as f64 / count as f64;
        let x = from[0] + (to[0] - from[0]) * s as f32;
        let y = from[1] + (to[1] - from[1]) * s as f32 + swing * (s * 9.0).sin() as f32;
        let pressure = (0.25 + 0.7 * (s * std::f64::consts::PI).sin()) as f32;
        let kind = if i == 0 { Kind::Down } else { Kind::Move };
        samples.push(Sample::new(kind, [x, y], 1.0 + i as f64 / RATE).pressing(pressure));
    }
    let last = *samples.last().unwrap();
    samples.push(Sample::new(Kind::Up, last.pos, last.time + 1.0 / RATE));
    samples
}

/// A layer of `width` by `height` with a pattern in every byte.
fn patterned(width: u32, height: u32) -> RasterTile2D {
    let bytes = (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            [
                (x * 3) as u8,
                (y * 5) as u8,
                ((x ^ y) * 7) as u8,
                if (x / 16 + y / 16) % 3 == 0 { 0 } else { 255 },
            ]
        })
        .collect();
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, bytes).unwrap()
}

fn white(width: u32, height: u32) -> RasterTile2D {
    let bytes = vec![255; (width * height * 4) as usize];
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, bytes).unwrap()
}

/// Draws `samples` with `brush` on `pool`, `per_frame` samples a poll,
/// and answers the finished stroke.
fn draw(pool: Arc<JobPool>, brush: &Brush, samples: &[Sample], per_frame: usize) -> Stroke {
    let mut worker = StrokeWorker::start(pool, brush, Settings::new(Device::Pen));
    for frame in samples.chunks(per_frame) {
        worker.push_all(frame);
        let _ = worker.poll();
    }
    worker.finish().expect("the stroke finished")
}

fn black(preset: BrushPreset) -> Brush {
    Brush::new(preset, [0.0, 0.0, 0.0])
}

// ---------------------------------------------------------------------
// Undo, and a stroke given up
// ---------------------------------------------------------------------

fn layer_bytes(arena: &Arena, layer: sue_core::AssetHandle) -> Vec<u8> {
    arena
        .get(layer)
        .unwrap()
        .component(ComponentKind::RasterTile2D)
        .unwrap()
        .as_raster()
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec()
}

/// Merges `stroke` into the layer's raster, at `origin`, as the canvas
/// does: in place, answering the edit.
fn commit(
    arena: &mut Arena,
    layer: sue_core::AssetHandle,
    stroke: &Stroke,
    origin: [i32; 2],
) -> RasterEdit {
    let id: EntityId = arena.get(layer).unwrap().id();
    let entity = arena.get_mut(layer).unwrap();
    let Some(ComponentData::RasterTile2D(raster)) =
        entity.component_mut(ComponentKind::RasterTile2D)
    else {
        panic!("no raster");
    };
    stroke.commit(raster, origin, id, "Stroke").unwrap()
}

#[test]
fn a_finished_stroke_reverts_exactly() {
    let mut arena = Arena::new();
    let layer = arena.spawn("layer", patterned(300, 200));
    let before = layer_bytes(&arena, layer);
    let samples = wave([20.0, 60.0], [330.0, 150.0], 0.5, 25.0);
    for (preset, threads) in [(pen(18.0, 1.0), 2), (pencil(40.0), 4)] {
        let stroke = draw(Arc::new(JobPool::new(threads)), &black(preset), &samples, 3);
        // The layer sits 10 pixels right of the picture's corner and 5 up:
        // the stroke is in layer pixels and reaches past its right edge.
        let edit = commit(&mut arena, layer, &stroke, [-10, 5]);
        assert!(!edit.is_empty());
        assert!(
            edit.patches()
                .iter()
                .all(|p| p.width <= TILE as u32 && p.height <= TILE as u32),
            "one patch per tile"
        );
        let painted = layer_bytes(&arena, layer);
        assert_ne!(painted, before);
        let mut history = UndoStack::new();
        history.record(edit);
        history.undo(&mut arena).unwrap();
        assert_eq!(
            layer_bytes(&arena, layer),
            before,
            "undo restores every byte"
        );
        history.redo(&mut arena).unwrap();
        assert_eq!(layer_bytes(&arena, layer), painted, "redo lays it again");
        history.undo(&mut arena).unwrap();
    }
}

#[test]
fn an_abandoned_stroke_leaves_nothing() {
    let pool = Arc::new(JobPool::new(2));
    let mut worker = StrokeWorker::start(pool, &black(pen(30.0, 1.0)), Settings::new(Device::Pen));
    let samples = wave([20.0, 60.0], [250.0, 100.0], 0.4, 10.0);
    let live = worker.live();
    let mut shown = false;
    for frame in samples[..samples.len() / 2].chunks(4) {
        worker.push_all(frame);
        let _ = worker.poll();
        while worker.is_busy() {
            std::thread::yield_now();
            let _ = worker.poll();
        }
        shown |= live.bounds().is_some();
    }
    assert!(shown, "the stroke was shown while it was drawn");
    assert!(live.coverage(20, 60) > 0);
    worker.abandon();
    assert!(live.is_ended());
    assert_eq!(live.bounds(), None, "nothing is shown any more");
    assert_eq!(live.coverage(20, 60), 0);
    assert_eq!(
        live.over(20, 60, [0.5, 0.25, 1.0, 1.0]),
        [0.5, 0.25, 1.0, 1.0]
    );
}

/// Strokes given up while their job runs, each followed at once by the
/// next stroke, on a pool of two threads: a stroke job waits for its
/// bands on the same pool, so two such jobs at once could take both
/// threads and wait for ever. Every stroke here still finishes.
#[test]
fn strokes_given_up_mid_job_never_stall_the_pool() {
    let pool = Arc::new(JobPool::new(2));
    let brush = black(pen(400.0, 0.0));
    let samples = wave([0.0, 300.0], [900.0, 340.0], 0.3, 60.0);
    for round in 0..40 {
        let mut worker = StrokeWorker::start(Arc::clone(&pool), &brush, Settings::new(Device::Pen));
        worker.push_all(&samples[..samples.len() / 2]);
        let _ = worker.poll();
        if round % 2 == 0 {
            worker.abandon();
        } else {
            drop(worker);
        }
    }
    let stroke = draw(pool, &brush, &samples, 4);
    assert!(stroke.is_done());
}

// ---------------------------------------------------------------------
// The same pixels, however it is laid
// ---------------------------------------------------------------------

#[test]
fn pixels_are_the_same_for_one_two_and_eight_threads() {
    let samples = wave([30.0, 200.0], [600.0, 260.0], 0.6, 60.0);
    for (name, preset) in [
        ("hard pen", pen(12.0, 1.0)),
        ("soft brush", pen(300.0, 0.0)),
        ("pencil", pencil(60.0)),
    ] {
        let brush = black(preset);
        let lay = |pool: Arc<JobPool>, per_frame: usize| {
            let stroke = draw(pool, &brush, &samples, per_frame);
            let mut raster = white(700, 500);
            let edit = stroke
                .commit(&mut raster, [0, 0], EntityId::new(), "Stroke")
                .unwrap();
            assert!(!edit.is_empty(), "{name}");
            raster.bytes().unwrap().to_vec()
        };
        let one = lay(Arc::new(JobPool::new(1)), 1);
        for (threads, per_frame) in [(2, 1), (8, 1), (8, 5), (2, 13)] {
            assert!(
                one == lay(Arc::new(JobPool::new(threads)), per_frame),
                "{name}: {threads} threads, {per_frame} samples a frame"
            );
        }
        assert!(one == lay(Arc::new(JobPool::inline()), 3), "{name}: inline");
    }
}

/// Asserts that `live` held still over parts of the layer `under` reads as
/// it does itself, and lays on whole rows exactly what the merge gave.
fn held_still(live: &LiveView, under: &RasterTile2D, merged: &RasterTile2D) {
    let (width, height) = (merged.width() as i32, merged.height() as i32);
    let (under, merged) = (under.bytes().unwrap(), merged.bytes().unwrap());
    let mut touched = 0;
    // The whole layer with more round it, and parts that cut tiles.
    for [x0, y0, x1, y1] in [
        [-70, -9, width + 90, height + 70],
        [0, 0, width / 2 + 5, height],
        [width / 3, 50, width, height - 41],
    ] {
        let still = live.still(PixelRect { x0, y0, x1, y1 });
        for y in y0.max(0)..y1.min(height) {
            let (from, to) = (x0.max(0), x1.min(width));
            let at = |x: i32| ((y * width + x) * 4) as usize;
            let mut row = under[at(from)..at(to)].to_vec();
            still.lay_row(from, y, &mut row);
            assert_eq!(row, merged[at(from)..at(to)], "row {y} from {from}");
            for x in (from..to).step_by(7) {
                let before = [0, 1, 2, 3].map(|c| f32::from(under[at(x) + c]) / 255.0);
                assert_eq!(
                    still.over(i64::from(x), i64::from(y), before),
                    live.over(i64::from(x), i64::from(y), before),
                    "({x}, {y})"
                );
            }
        }
        for y in (y0..y1).step_by(64) {
            for x in (x0..x1).step_by(64) {
                let tile = PixelRect {
                    x0: x,
                    y0: y,
                    x1: (x + 64).min(x1),
                    y1: (y + 64).min(y1),
                };
                let inked = (tile.y0..tile.y1).any(|y| {
                    (tile.x0..tile.x1).any(|x| live.coverage(i64::from(x), i64::from(y)) > 0)
                });
                assert!(still.touches(tile) || !inked, "{tile:?}");
                touched += usize::from(still.touches(tile));
            }
        }
    }
    assert!(touched > 3, "{touched}");
}

#[test]
fn the_live_stroke_shows_what_the_merge_lays() {
    let samples = wave([20.0, 80.0], [400.0, 120.0], 0.4, 30.0);
    let mut brush = black(pencil(36.0));
    brush.color = [0.1, 0.3, 0.8];
    let stroke = draw(Arc::new(JobPool::new(4)), &brush, &samples, 2);
    let live = stroke.live();
    let mut raster = white(440, 200);
    stroke
        .commit(&mut raster, [0, 0], EntityId::new(), "Stroke")
        .unwrap();
    let bytes = raster.bytes().unwrap();
    let mut covered = 0;
    for y in 0..200 {
        for x in 0..440 {
            let shown = live.over(i64::from(x), i64::from(y), [1.0; 4]);
            let i = ((y * 440 + x) * 4) as usize;
            for c in 0..4 {
                let merged = f32::from(bytes[i + c]) / 255.0;
                assert!(
                    (shown[c] - merged).abs() <= 0.6 / 255.0,
                    "({x}, {y}) channel {c}: {} shown, {merged} merged",
                    shown[c]
                );
            }
            covered += usize::from(live.coverage(i64::from(x), i64::from(y)) > 0);
        }
    }
    assert!(covered > 5000, "{covered}");
    held_still(&live, &white(440, 200), &raster);
    shoot("live-and-merged", &raster, &live_picture(&stroke, 440, 200));
}

/// A pencil whose opacity follows a pressure that falls evenly lays an
/// even gradient along its middle: no step where one capsule of the
/// stroke meets the next.
#[test]
fn an_opacity_that_follows_pressure_fades_without_steps() {
    let mut preset = pencil(40.0);
    preset.taper = Taper::default();
    let count = 200;
    let mut samples: Vec<Sample> = (0..=count)
        .map(|i| {
            let s = i as f32 / count as f32;
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            Sample::new(kind, [40.0 + 600.0 * s, 60.0], 1.0 + f64::from(i) / RATE)
                .pressing(1.0 - 0.8 * s)
        })
        .collect();
    let last = *samples.last().unwrap();
    samples.push(Sample::new(Kind::Up, last.pos, last.time + 1.0 / RATE));
    let stroke = draw(Arc::new(JobPool::new(2)), &black(preset), &samples, 4);
    let mut raster = white(700, 120);
    stroke
        .commit(&mut raster, [0, 0], EntityId::new(), "Stroke")
        .unwrap();
    let bytes = raster.bytes().unwrap();
    let row: Vec<i32> = (100..600)
        .map(|x| i32::from(bytes[(60 * 700 + x) * 4]))
        .collect();
    for pair in row.windows(2) {
        assert!(
            (pair[1] - pair[0]).abs() <= 1,
            "a step along the middle: {:?}",
            row
        );
    }
    assert!(row[row.len() - 1] - row[0] > 40, "it fades: {row:?}");
}

/// How the pen leaves the tablet at the end of a straight line.
#[derive(Clone, Copy, Debug)]
enum Lift {
    /// A mouse, pressing fully all along.
    Mouse,
    /// The pressure falls from 0.5 to 0.05 over the last 40 ms.
    Ramp,
    /// Lifted while still pressing 0.5.
    Abrupt,
    /// The driver stops sending pressure for the last packets.
    Silent,
}

/// The owner's first complaint: a line that ends in a blob. A straight
/// line through the worker, for every way of lifting, stabilized or not,
/// with and without an end taper: no column near the end, live before
/// the lift or merged after it, is wider than the line's body.
#[test]
fn no_stroke_ends_wider_than_its_body() {
    let (width, height) = (560_u32, 120_u32);
    for lift in [Lift::Mouse, Lift::Ramp, Lift::Abrupt, Lift::Silent] {
        for stabilization in [0, 20, 60] {
            for end_taper in [0.0, 40.0] {
                let mut preset = pen(16.0, 1.0);
                preset.input.stabilization = stabilization;
                preset.taper = Taper {
                    end: end_taper,
                    mode: TaperMode::Length,
                    ..Taper::default()
                };
                let count = 120;
                let mut samples: Vec<Sample> = (0..=count)
                    .map(|i| {
                        let s = f64::from(i) / f64::from(count);
                        let kind = if i == 0 { Kind::Down } else { Kind::Move };
                        let sample = Sample::new(
                            kind,
                            [40.0 + 460.0 * s as f32, 60.0],
                            1.0 + f64::from(i) / RATE,
                        );
                        let last = s > 1.0 - 8.0 / f64::from(count);
                        match lift {
                            Lift::Mouse => sample.pressing(1.0),
                            Lift::Ramp if last => {
                                let t =
                                    (s - (1.0 - 8.0 / f64::from(count))) * f64::from(count) / 8.0;
                                sample.pressing((0.5 - 0.45 * t) as f32)
                            }
                            Lift::Silent if last => sample,
                            _ => sample.pressing(if s < 0.05 { 0.1 + 8.0 * s as f32 } else { 0.5 }),
                        }
                    })
                    .collect();
                let last = *samples.last().unwrap();
                samples.push(Sample::new(Kind::Up, last.pos, last.time + 1.0 / RATE));
                let device = if matches!(lift, Lift::Mouse) {
                    Device::MOUSE
                } else {
                    Device::Pen
                };
                let brush = black(preset);
                let mut worker =
                    StrokeWorker::start(Arc::new(JobPool::new(2)), &brush, Settings::new(device));
                let (body, up) = samples.split_at(samples.len() - 1);
                for frame in body.chunks(3) {
                    worker.push_all(frame);
                    let _ = worker.poll();
                }
                while worker.is_busy() || worker.waiting() > 0 {
                    std::thread::yield_now();
                    let _ = worker.poll();
                }
                let live = worker.live();
                let columns = |at: &dyn Fn(i32, i32) -> u16| -> Vec<u32> {
                    (0..width as i32)
                        .map(|x| (0..height as i32).filter(|&y| at(x, y) >= 32_768).count() as u32)
                        .collect()
                };
                let shown = columns(&|x, y| live.coverage(i64::from(x), i64::from(y)));
                worker.push_all(up);
                let stroke = worker.finish().unwrap();
                let merged = columns(&|x, y| stroke.coverage(x, y));
                let what =
                    format!("{lift:?}, stabilization {stabilization}, end taper {end_taper}");
                for (name, widths) in [("live", &shown), ("merged", &merged)] {
                    let mut body: Vec<u32> = widths[150..350].to_vec();
                    body.sort_unstable();
                    let body = body[body.len() / 2];
                    assert!(body >= 6, "{what}, {name}: a body {body} wide");
                    let end = widths[350..].iter().copied().max().unwrap_or(0);
                    assert!(
                        end <= body + 1,
                        "{what}, {name}: the end is {end} px wide, the body {body}"
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------

/// The lay time of one frame's samples, for each frame of `samples` cut
/// `per_frame` at a time, waited for at once.
fn frame_times(
    pool: &Arc<JobPool>,
    brush: &Brush,
    samples: &[Sample],
    per_frame: usize,
) -> Vec<Duration> {
    let mut worker = StrokeWorker::start(Arc::clone(pool), brush, Settings::new(Device::Pen));
    let mut times = Vec::new();
    for frame in samples.chunks(per_frame) {
        let start = Instant::now();
        worker.push_all(frame);
        let _ = worker.poll();
        while worker.is_busy() || worker.waiting() > 0 {
            std::thread::yield_now();
            let _ = worker.poll();
        }
        times.push(start.elapsed());
    }
    if let Some(stroke) = worker.finish() {
        let frames = times.len().max(1) as u64;
        PIXELS.store(
            stroke.counters().pixels / frames,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    times
}

/// The pixels the last [`frame_times`] laid a frame.
static PIXELS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();
    times[times.len() / 2]
}

/// A 1,000 px soft brush drawn at a steady 1,500 px a second, a frame of
/// 60 a second at a time (about 3 packets): the stroke must keep up with
/// the screen. The hard bound is loose (other work shares the machine
/// while the tests run) and looser on fewer threads than eight, which
/// share the same work; `brush_latency_table` prints the numbers.
#[test]
fn a_1000_px_soft_brush_keeps_up_with_the_frames() {
    let pool = shared_pool();
    let brush = black(pen(1_000.0, 0.0));
    let samples = wave([0.0, 600.0], [1_500.0, 700.0], 1.0, 80.0);
    let times = frame_times(&pool, &brush, &samples, 3);
    let typical = median(times[10..].to_vec());
    let bound = Duration::from_millis(40) * 8 / pool.threads().clamp(1, 8) as u32;
    assert!(
        typical < bound,
        "a 1,000 px soft brush takes {typical:?} a frame on {} threads",
        pool.threads()
    );
}

/// On a pool without threads (the browser) each poll lays one slice:
/// about [`SLICE_PIXELS`] of work, then the frame goes on. The budget is
/// held as work (the pixels a slice works out), which does not depend on
/// how busy the machine is; the time is printed, and held only loosely
/// on the typical slice.
#[test]
fn one_slice_on_the_interface_thread_stays_in_its_budget() {
    let pool = Arc::new(JobPool::inline());
    let brush = black(pen(400.0, 0.5));
    let samples = wave([0.0, 300.0], [1_200.0, 340.0], 0.8, 150.0);
    let mut worker = StrokeWorker::start(pool, &brush, Settings::new(Device::Pen));
    // A whole stroke's samples arrive at once, as after a stall.
    worker.push_all(&samples);
    let mut times = Vec::new();
    let mut most = 0;
    let mut laid = 0;
    while worker.waiting() > 0 {
        let start = Instant::now();
        let _ = worker.poll();
        times.push(start.elapsed());
        let now = worker
            .counters()
            .expect("an inline pool keeps the stroke")
            .pixels;
        most = most.max(now - laid);
        laid = now;
        assert!(times.len() < 1_000, "the slices make progress");
    }
    let slices = times.len();
    assert!(
        slices > 1,
        "the work was cut into slices of about {SLICE_PIXELS} pixels"
    );
    // A slice stops once its shapes reach the budget: it may finish the
    // sample under way, never much more (the provisional tail is drawn
    // only by the slice that empties the queue).
    assert!(
        most <= SLICE_PIXELS + SLICE_PIXELS / 2,
        "a slice worked out {most} pixels, the budget is {SLICE_PIXELS}"
    );
    let slowest = times.iter().max().copied().unwrap_or_default();
    let typical = median(times);
    println!("{slices} slices, at most {most} pixels; typical {typical:?}, slowest {slowest:?}");
    // A quarter of a megapixel is a few milliseconds optimized: held
    // loosely, as other builds share the machine while tests run.
    assert!(typical < Duration::from_millis(30), "{typical:?}");
    let stroke = worker.finish().unwrap();
    assert!(stroke.is_done());
}

/// The table of how long a frame of a stroke takes, by brush size and
/// threads. `cargo test -p sue-brush --release --test worker -- --ignored
/// --nocapture brush_latency_table`.
#[test]
#[ignore = "a benchmark: prints a table"]
fn brush_latency_table() {
    let samples = wave([0.0, 600.0], [1_500.0, 700.0], 1.0, 80.0);
    println!("size  hardness  threads  median ms  slowest ms  pixels a frame");
    for size in [10.0, 100.0, 300.0, 1_000.0] {
        for hardness in [1.0, 0.0] {
            for pool in [Arc::new(JobPool::new(1)), shared_pool()] {
                let times = frame_times(&pool, &black(pen(size, hardness)), &samples, 3);
                let slowest = times.iter().max().copied().unwrap_or_default();
                println!(
                    "{size:>5} {hardness:>9} {:>8} {:>10.2} {:>11.2} {:>15}",
                    pool.threads(),
                    median(times).as_secs_f64() * 1000.0,
                    slowest.as_secs_f64() * 1000.0,
                    PIXELS.load(std::sync::atomic::Ordering::Relaxed)
                );
            }
        }
    }
}

// ---------------------------------------------------------------------
// Pictures for looking at
// ---------------------------------------------------------------------

/// The stroke as the compositor shows it before the lift: its live view
/// over white.
fn live_picture(stroke: &Stroke, width: u32, height: u32) -> RasterTile2D {
    let live = stroke.live();
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let p = live.over(i64::from(x), i64::from(y), [1.0; 4]);
            bytes.extend(p.map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8));
        }
    }
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, bytes).unwrap()
}

/// Writes `merged` over `live` (each over white) into
/// `$SUE_BRUSH_SHOTS/<name>.png`.
fn shoot(name: &str, merged: &RasterTile2D, live: &RasterTile2D) {
    let Some(folder) = std::env::var_os("SUE_BRUSH_SHOTS") else {
        return;
    };
    let (width, height) = (merged.width() as usize, merged.height() as usize);
    let mut pixels = Vec::with_capacity(width * height * 2);
    for raster in [live, merged] {
        for p in raster.bytes().unwrap().chunks(4) {
            let a = f32::from(p[3]) / 255.0;
            let over = |c: u8| (f32::from(c) * a + 255.0 * (1.0 - a)).round() as u8;
            pixels.push([over(p[0]), over(p[1]), over(p[2])]);
        }
    }
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        std::path::Path::new(&folder).join(format!("{name}.png")),
        png(width, height * 2, &pixels),
    )
    .unwrap();
}

/// Strokes of every kind side by side, live and committed, for the eye.
#[test]
fn a_sheet_of_strokes_live_and_committed() {
    if std::env::var_os("SUE_BRUSH_SHOTS").is_none() {
        return;
    }
    let (width, height) = (900_u32, 420_u32);
    let mut merged = white(width, height);
    let mut live = white(width, height);
    let rows: [(BrushPreset, f32); 5] = [
        (pen(4.0, 1.0), 40.0),
        (pen(14.0, 1.0), 110.0),
        (pencil(10.0), 180.0),
        (pencil(40.0), 260.0),
        (pen(90.0, 0.0), 350.0),
    ];
    for (preset, y) in rows {
        let samples = wave([40.0, y], [860.0, y + 10.0], 0.7, 18.0);
        let brush = black(preset);
        let mut worker = StrokeWorker::start(shared_pool(), &brush, Settings::new(Device::Pen));
        // The live picture: everything but the lift, as it stands.
        let (body, up) = samples.split_at(samples.len() - 1);
        for frame in body.chunks(3) {
            worker.push_all(frame);
            let _ = worker.poll();
        }
        while worker.is_busy() {
            std::thread::yield_now();
            let _ = worker.poll();
        }
        let view = worker.live();
        let bytes = live.bytes_mut().unwrap();
        for py in 0..height as i64 {
            for px in 0..width as i64 {
                let i = ((py * i64::from(width) + px) * 4) as usize;
                let under = [0, 1, 2, 3].map(|c| f32::from(bytes[i + c]) / 255.0);
                let p = view.over(px, py, under);
                for c in 0..4 {
                    bytes[i + c] = (p[c].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
        }
        worker.push_all(up);
        let stroke = worker.finish().unwrap();
        stroke
            .commit(&mut merged, [0, 0], EntityId::new(), "Stroke")
            .unwrap();
    }
    shoot("sheet", &merged, &live);
}

/// An RGB picture as a PNG with stored (uncompressed) deflate blocks.
fn png(width: usize, height: usize, pixels: &[[u8; 3]]) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = !0_u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity(height * (width * 3 + 1));
    for row in pixels.chunks(width) {
        raw.push(0);
        for pixel in row {
            raw.extend(pixel);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        zlib.extend(len.to_le_bytes());
        zlib.extend((!len).to_le_bytes());
        zlib.extend(*block);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend(((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = Vec::new();
    header.extend((width as u32).to_be_bytes());
    header.extend((height as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

// ---------------------------------------------------------------------
// Reading what is shown a tile at a time
// ---------------------------------------------------------------------

/// A tile read whole from the live view holds what the view shows pixel
/// by pixel, and a tile the stroke never reached reads as nothing.
#[test]
fn a_tile_of_the_live_view_reads_as_its_pixels() {
    let brush = black(pen(18.0, 1.0));
    let stroke = draw(
        Arc::new(JobPool::inline()),
        &brush,
        &wave([20.0, 40.0], [180.0, 60.0], 0.3, 6.0),
        8,
    );
    let live = stroke.live();
    let key = sue_brush::buffer::TileKey::of_pixel(64, 48);
    let mut tile = vec![0_u16; sue_brush::buffer::AREA];
    assert!(live.tile_coverage(key, &mut tile), "the stroke crosses it");
    let [ox, oy] = key.origin();
    for y in 0..TILE {
        for x in 0..TILE {
            assert_eq!(
                tile[(y * TILE + x) as usize],
                live.coverage(i64::from(ox + x), i64::from(oy + y))
            );
        }
    }
    let far = sue_brush::buffer::TileKey::of_pixel(4000, 4000);
    assert!(!live.tile_coverage(far, &mut tile), "nothing there");
}

/// A flat tip (thinner than it is wide) is not a swept round tip: the
/// worker lays it by dabs, which turn it, so a flat marker and a
/// calligraphy nib paint flat.
#[test]
fn a_flat_tip_is_laid_by_dabs_not_swept_round() {
    let round = sue_brush::presets::find("sue.pen.g_pen").expect("the G-pen");
    assert!(Brush::new(round.clone(), [0.0; 3]).is_plain());
    let mut flat = round;
    flat.set(sue_model::brush::param::ASPECT, 0.3);
    assert!(!Brush::new(flat, [0.0; 3]).is_plain());
    for id in ["sue.pen.calligraphy", "sue.pen.flat_marker"] {
        let preset = sue_brush::presets::find(id).expect(id);
        assert!(!Brush::new(preset, [0.0; 3]).is_plain(), "{id}");
    }
}

/// A brush with paint behaviours (an airbrush that builds up, here with
/// a soft round tip and its size and flow following pressure) goes
/// through the worker too: what the live view shows is, pixel for
/// pixel, what the merge lays on the layer, its copies lay once, and the
/// stroke painted again from what a recorder kept gives the same bytes.
#[test]
fn a_brush_with_paint_behaviours_shows_what_it_lays_and_replays() {
    use sue_brush::replay::{self, ENGINE, Recorder};
    use sue_brush::worker::Canvas;
    let preset = sue_brush::presets::find("sue.airbrush.soft").expect("the soft airbrush");
    let brush = Brush::new(preset.clone(), [0.2, 0.3, 0.8]);
    assert!(!brush.is_plain(), "an airbrush builds up");
    let layer = patterned(256, 160);
    let settings = Settings::new(Device::Pen);
    let mut recorder = Recorder::new(
        ENGINE,
        [7; 32],
        &settings,
        sue_brush::paint::Colors {
            main: brush.color,
            sub: brush.sub_color,
        },
        Vec::new(),
    );
    let canvas = Canvas {
        snapshot: Some(layer.clone()),
        ..Canvas::default()
    };
    let pool = Arc::new(JobPool::new(2));
    let mut worker = StrokeWorker::start_on(pool, &brush, recorder.settings(), canvas);
    let samples = wave([30.0, 80.0], [220.0, 70.0], 0.4, 12.0);
    for frame in samples.chunks(3) {
        for sample in frame {
            if let Some(kept) = recorder.take(*sample) {
                worker.push(kept);
            }
        }
        let _ = worker.poll();
    }
    let live = worker.live();
    let mut stroke = worker.finish().expect("finished");
    assert!(stroke.paints_behaviours());
    stroke.let_go_of_layer();
    let mut merged = layer.clone();
    let edit = stroke
        .commit(&mut merged, [0, 0], EntityId::NIL, "Airbrush")
        .expect("laid");
    assert!(!edit.is_empty(), "it painted");
    let (width, height) = (merged.width() as i64, merged.height() as i64);
    let bytes = merged.bytes().unwrap();
    let under = layer.bytes().unwrap();
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            let before =
                [under[i], under[i + 1], under[i + 2], under[i + 3]].map(|v| f32::from(v) / 255.0);
            let shown = live.over(x, y, before).map(|v| (v * 255.0).round() as u8);
            assert_eq!(
                &shown[..],
                &bytes[i..i + 4],
                "pixel {x}, {y}: shown is laid"
            );
        }
    }
    held_still(&live, &layer, &merged);
    // Painted again from what was kept.
    let kept = recorder.finish();
    let mut again = layer.clone();
    replay::paint(
        &kept,
        &preset,
        sue_brush::paint::Resources::default(),
        &mut again,
        [0, 0],
        false,
    )
    .expect("replayed");
    assert_eq!(
        again.bytes(),
        merged.bytes(),
        "the replay lays the same bytes"
    );
}

#[test]
fn a_sparse_preparation_clips_edges_and_merges_overlapping_copies_once() {
    use sue_brush::worker::Canvas;

    let base = patterned(201, 153);
    let queue = wave([-28.0, -15.0], [229.0, 170.0], 0.15, 9.0);
    let once = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mirrored = [once, [-1.0, 0.0, 0.0, 1.0, 201.0, 0.0]];
    // A tiled picture's nine, most of them far outside it.
    let mut tiled = vec![once];
    for (x, y) in (-1..=1).flat_map(|y| (-1..=1).map(move |x| (x, y))) {
        if (x, y) != (0, 0) {
            tiled.push([1.0, 0.0, 0.0, 1.0, x as f32 * 201.0, y as f32 * 153.0]);
        }
    }
    let oil = sue_brush::presets::find("sue.brush.oil_paint").unwrap();
    // An edge that blurs the whole stroke at once.
    let mut soft = pen(20.0, 0.8);
    sue_brush::paint::Behaviours {
        watercolor: Some(sue_brush::paint::WatercolorEdge {
            range: 6.0,
            blur: 5.0,
            ..Default::default()
        }),
        ..Default::default()
    }
    .write_to(&mut soft);
    for (preset, copies) in [
        (pen(12.0, 0.8), &[][..]),
        (pen(12.0, 0.8), &mirrored),
        (pen(12.0, 0.8), &tiled),
        (oil.clone(), &mirrored),
        (oil, &tiled),
        (soft.clone(), &[]),
        (soft, &tiled),
    ] {
        let brush = black(preset);
        let canvas = Canvas {
            snapshot: Some(base.clone()),
            keep_alpha: !copies.is_empty(),
            copies: copies.to_vec(),
            ..Canvas::default()
        };
        let mut stroke = Stroke::on(&brush, Settings::new(Device::Pen), 1, canvas);
        stroke
            .update(&mut queue.clone().into(), None, None)
            .unwrap();
        stroke.prepare(&base, EntityId::NIL, "Paint");
        let apart = stroke.take_edit().unwrap().unwrap();
        let mut layer = base.clone();
        let direct = stroke
            .commit(&mut layer, [0, 0], EntityId::NIL, "Paint")
            .unwrap();
        assert!(!direct.is_empty());
        assert!(apart.patches() == direct.patches());
    }
}

/// A pen bends its line by a pixel or two as it lands and lifts, and
/// rests on its last place. A band (a picture longer than it is high)
/// still starts and ends square, in the live stroke as in the layer.
#[test]
fn a_band_ends_square_though_the_pen_hooks() {
    use sue_brush::raster::TipImage;
    use sue_brush::worker::Canvas;
    use sue_model::brush::{EngineKind, Pick, PictureRef, TipSource};

    let mut preset = BrushPreset::new("Band");
    preset.engine = EngineKind::Ribbon;
    preset.set(param::SIZE, 40.0);
    preset.input.stabilization = 0;
    preset.tip = TipSource::Images {
        pictures: vec![PictureRef::Hash([1; 32])],
        pick: Pick::Random,
        keep_colors: false,
    };
    let mut brush = Brush::new(preset, [0.0; 3]);
    brush.resources.pictures = vec![TipImage::from_coverage(16, 8, &[255; 128]).unwrap()].into();

    let mut places = vec![[40.0, 46.8], [39.2, 48.4]];
    places.extend((0..=40).map(|k| [40.0 + k as f32 * 4.0, 48.0]));
    places.extend([[200.6, 49.4], [199.8, 50.6], [199.8, 50.6]]);
    let base = white(240, 96);
    let mut stroke = Stroke::on(
        &brush,
        Settings::new(Device::Pen),
        1,
        Canvas {
            snapshot: Some(base.clone()),
            ..Canvas::default()
        },
    );
    let live = stroke.live();
    let last = places.len() - 1;
    for (index, at) in places.into_iter().enumerate() {
        let kind = match index {
            0 => Kind::Down,
            _ if index == last => Kind::Up,
            _ => Kind::Move,
        };
        let sample = Sample::new(kind, at, index as f64 * 0.01).pressing(0.8);
        stroke.update(&mut [sample].into(), None, None).unwrap();
        if index == last - 1 {
            assert_eq!(live.pixel(204, 48).unwrap_or([255; 4]), [255; 4]);
            assert_eq!(live.pixel(196, 36), Some([0, 0, 0, 255]));
            assert_eq!(live.pixel(196, 60), Some([0, 0, 0, 255]));
        }
    }
    let mut arena = Arena::new();
    let layer = arena.spawn("layer", base);
    commit(&mut arena, layer, &stroke, [0, 0]);
    let drawn = layer_bytes(&arena, layer);
    let ink = |x: usize, y: usize| 255 - drawn[(y * 240 + x) * 4];
    for y in 35..62 {
        assert_eq!([ink(43, y), ink(196, y)], [255; 2], "row {y}");
        assert_eq!([ink(36, y), ink(204, y)], [0; 2], "row {y}");
    }
}

#[test]
fn ribbon_preview_commit_replay_and_history_match_for_grayscale_and_wet_color() {
    use sue_brush::paint::{Behaviours, Colors, PaperChoice, TextureChoice};
    use sue_brush::raster::TipImage;
    use sue_brush::replay::{self, ENGINE, Recorder};
    use sue_brush::texture::{Paper, TextureSettings};
    use sue_brush::worker::Canvas;
    use sue_model::brush::{EngineKind, Mixing, Pick, PictureRef, TipSource};

    let base = white(240, 96);
    let path = [
        Sample::new(Kind::Down, [24.0, 48.0], 0.0),
        Sample::new(Kind::Move, [48.0, 48.0], 0.015),
        Sample::new(Kind::Move, [96.0, 48.0], 0.03),
        Sample::new(Kind::Move, [155.0, 48.0], 0.06),
        Sample::new(Kind::Move, [216.0, 48.0], 0.09),
        Sample::new(Kind::Up, [216.0, 48.0], 0.10),
    ];
    let rgb: Vec<u8> = (0..64)
        .flat_map(|i| if i % 8 < 4 { [255, 0, 0] } else { [0, 0, 255] })
        .collect();
    for (color, wet) in [(false, false), (false, true), (true, true)] {
        let mut preset = BrushPreset::new("Ribbon");
        preset.engine = EngineKind::Ribbon;
        preset.set(param::SIZE, 24.0);
        preset.input.stabilization = 0;
        preset.tip = TipSource::Images {
            pictures: vec![PictureRef::Hash([1; 32])],
            pick: Pick::Random,
            keep_colors: color,
        };
        preset.color.tip = !color;
        preset.color.hue = 0.75;
        preset.mix = wet.then_some(Mixing {
            amount: 0.6,
            load: 0.8,
            pull: 0.2,
            blur: 0.0,
        });
        Behaviours {
            texture: Some(TextureChoice {
                paper: PaperChoice::Picture([2; 32]),
                settings: TextureSettings {
                    per_dab: true,
                    ..TextureSettings::default()
                },
            }),
            ..Behaviours::default()
        }
        .write_to(&mut preset);
        let mut brush = Brush::new(preset.clone(), [0.0, 0.9, 0.0]);
        brush.resources.pictures =
            vec![TipImage::from_rgb8(8, 8, &[255; 64], &rgb).unwrap()].into();
        brush.resources.paper = Some(Arc::new(Paper::from_texels(2, 2, &[0.5; 4]).unwrap()));
        let mut recorder = Recorder::new(
            ENGINE,
            [9; 32],
            &Settings::new(Device::MOUSE),
            Colors {
                main: brush.color,
                sub: brush.sub_color,
            },
            Vec::new(),
        );
        let mut stroke = Stroke::on(
            &brush,
            recorder.settings(),
            1,
            Canvas {
                snapshot: Some(base.clone()),
                ..Canvas::default()
            },
        );
        let live = stroke.live();
        for (index, sample) in path.iter().enumerate() {
            let mut queue = recorder.take(*sample).into_iter().collect();
            stroke.update(&mut queue, None, None).unwrap();
            if index == 1 {
                // There cannot be a committed segment yet. The tail alone
                // must show paper and paint, with the square end of a strip.
                let p = live.pixel(34, 48).expect("visible provisional ribbon");
                let darkest = *p[..3].iter().min().unwrap();
                assert!(
                    (90..250).contains(&darkest),
                    "color={color}, wet={wet}, live={p:?}"
                );
                assert_eq!(live.pixel(18, 48).unwrap_or([255; 4]), [255; 4]);
            }
        }
        let mut arena = Arena::new();
        let layer = arena.spawn("layer", base.clone());
        let edit = commit(&mut arena, layer, &stroke, [0, 0]);
        assert!(!edit.is_empty(), "color={color}, wet={wet}");
        let drawn = layer_bytes(&arena, layer);
        for x in 28..210 {
            let i = (48 * 240 + x) * 4;
            assert_ne!(&drawn[i..i + 4], &[255; 4], "gap at {x}");
        }
        for (i, pixel) in drawn.as_chunks::<4>().0.iter().enumerate() {
            let shown = live
                .pixel(i as i64 % 240, i as i64 / 240)
                .unwrap_or([255; 4]);
            assert_eq!(
                shown.as_slice(),
                pixel,
                "color={color}, wet={wet}, pixel={i}"
            );
        }
        let mut again = base.clone();
        replay::paint(
            &recorder.finish(),
            &preset,
            brush.resources,
            &mut again,
            [0, 0],
            false,
        )
        .unwrap();
        assert!(
            again.bytes().unwrap() == drawn,
            "replay, color={color}, wet={wet}"
        );
        let mut history = UndoStack::new();
        history.record(edit);
        history.undo(&mut arena).unwrap();
        assert!(base.bytes().unwrap() == layer_bytes(&arena, layer));
        history.redo(&mut arena).unwrap();
        assert!(drawn == layer_bytes(&arena, layer));
    }
}

#[test]
fn watercolor_pooling_replays_and_undoes_a_prepared_tiled_stroke() {
    use sue_brush::paint::{Behaviours, Colors, Resources, WatercolorEdge};
    use sue_brush::replay::{self, ENGINE, Recorder};
    use sue_brush::worker::Canvas;
    let base = patterned(233, 119);
    let mut arena = Arena::new();
    let layer = arena.spawn("layer", base.clone());
    let id = arena.get(layer).unwrap().id();
    for (wet, build_up, after_stroke, vivid) in [
        (true, false, true, false),
        (true, true, false, false),
        (false, false, true, false),
        (true, false, true, true),
        (true, true, false, true),
        (false, false, true, true),
    ] {
        let mut preset = pencil(33.0);
        preset.build_up = build_up;
        preset.mix = wet.then_some(sue_model::brush::Mixing {
            load: 0.67,
            ..sue_model::brush::Mixing::new(0.4)
        });
        Behaviours {
            watercolor: Some(WatercolorEdge {
                after_stroke,
                ..WatercolorEdge::default()
            }),
            vivid: vivid.then(sue_brush::paint::VividEdge::default),
            pooling: if vivid { 0.0 } else { 0.8 },
            ..Behaviours::default()
        }
        .write_to(&mut preset);
        let brush = Brush::new(preset.clone(), [0.15, 0.55, 0.8]);
        let mut recorder = Recorder::new(
            ENGINE,
            [8; 32],
            &Settings::new(Device::Pen),
            Colors {
                main: brush.color,
                sub: brush.sub_color,
            },
            Vec::new(),
        );
        let mut stroke = Stroke::on(
            &brush,
            recorder.settings(),
            1,
            Canvas {
                snapshot: Some(base.clone()),
                ..Canvas::default()
            },
        );
        let live = stroke.live();
        for part in wave([10.0, 30.0], [222.0, 80.0], 0.3, 16.0).chunks(12) {
            let mut frame = part.iter().filter_map(|s| recorder.take(*s)).collect();
            stroke.update(&mut frame, None, None).unwrap();
        }
        stroke.prepare(&base, id, "Wash");
        let prepared = stroke.take_edit().unwrap().unwrap();
        let direct = commit(&mut arena, layer, &stroke, [0, 0]);
        assert!(direct.patches().len() > 2);
        assert!(prepared.patches() == direct.patches());
        let drawn = layer_bytes(&arena, layer);
        for (i, px) in drawn.as_chunks::<4>().0.iter().enumerate() {
            let background: [u8; 4] = base.bytes().unwrap()[i * 4..i * 4 + 4].try_into().unwrap();
            let shown = live
                .pixel(i as i64 % 233, i as i64 / 233)
                .unwrap_or(background);
            assert_eq!(shown.as_slice(), px, "preview at pixel {i}");
        }
        let mut again = base.clone();
        replay::paint(
            &recorder.finish(),
            &preset,
            Resources::default(),
            &mut again,
            [0, 0],
            false,
        )
        .unwrap();
        assert!(again.bytes().unwrap() == drawn);
        let mut history = UndoStack::new();
        history.record(prepared);
        history.undo(&mut arena).unwrap();
        assert!(base.bytes().unwrap() == layer_bytes(&arena, layer));
        history.redo(&mut arena).unwrap();
        assert!(drawn == layer_bytes(&arena, layer));
        history.undo(&mut arena).unwrap();
    }
}

/// An oil brush used to stay completely invisible until enough points
/// were final. With a percentage taper that meant the entire stroke.
#[test]
fn wet_paint_shows_from_the_first_contact_and_leaves_no_preview_behind() {
    use sue_brush::worker::Canvas;
    let raster = white(227, 117);
    let path = [
        Sample::new(Kind::Down, [32.0, 58.0], 0.0),
        Sample::new(Kind::Move, [86.0, 39.0], 0.03),
        Sample::new(Kind::Move, [144.0, 68.0], 0.06),
        Sample::new(Kind::Move, [193.0, 53.0], 0.09),
        Sample::new(Kind::Up, [193.0, 53.0], 0.10),
    ];
    for name in [
        "sue.brush.oil_paint",
        "sue.brush.gouache",
        "sue.brush.wet_wash",
    ] {
        let mut preset = sue_brush::presets::find(name).unwrap();
        preset.input.stabilization = 0;
        preset.set(param::SIZE, 20.0);
        preset.taper = Taper {
            start: 15.0,
            end: 15.0,
            mode: TaperMode::Percent,
            ..Taper::default()
        };
        let brush = black(preset);
        let start = || {
            Stroke::on(
                &brush,
                Settings::new(Device::MOUSE),
                1,
                Canvas {
                    snapshot: Some(raster.clone()),
                    ..Canvas::default()
                },
            )
        };
        let mut stepped = start();
        let live = stepped.live();
        stepped.update(&mut [path[0]].into(), None, None).unwrap();
        assert!(
            live.pixel(32, 58).is_some_and(|p| p[0] < 255),
            "{name} at landing"
        );
        assert!(live.bounds().is_some(), "{name} has visible paint");
        for sample in &path[1..4] {
            stepped.update(&mut [*sample].into(), None, None).unwrap();
        }
        assert!(
            live.pixel(144, 68).is_some_and(|p| p[0] < 255),
            "{name} follows the pen"
        );
        stepped.update(&mut [path[4]].into(), None, None).unwrap();
        let mut one = start();
        one.update(&mut path.into(), None, None).unwrap();
        let merge = |stroke: &Stroke| {
            let mut layer = raster.clone();
            stroke
                .commit(&mut layer, [0, 0], EntityId::NIL, "Paint")
                .unwrap();
            layer
        };
        let final_layer = merge(&one);
        assert_eq!(
            final_layer.bytes(),
            merge(&stepped).bytes(),
            "{name} never picks up a preview"
        );
        for (i, px) in final_layer
            .bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            let x = i as i64 % 227;
            let y = i as i64 / 227;
            assert_eq!(
                live.pixel(x, y).unwrap_or([255; 4]).as_slice(),
                px,
                "{name} at {x},{y}"
            );
        }
    }
}

/// A scribble can revisit a small square enough times to exceed a frame's
/// budget on lift. With percentage taper none of it was final until Up.
#[test]
fn a_long_provisional_tail_counts_as_work_on_lift() {
    let base = white(256, 256);
    let mut samples = vec![Sample::new(Kind::Down, [72.0, 128.0], 0.0)];
    for i in 1..=2400 {
        let t = f64::from(i) / RATE;
        let angle = t * 24.0;
        samples.push(Sample::new(
            Kind::Move,
            [
                128.0 - 56.0 * angle.cos() as f32,
                128.0 + 46.0 * angle.sin() as f32,
            ],
            t,
        ));
    }
    let last = *samples.last().unwrap();
    let up = Sample {
        kind: Kind::Up,
        time: last.time + 1.0 / RATE,
        ..last
    };
    let mut preset = BrushPreset::new("Tapered pen");
    preset.input.stabilization = 0;
    preset.set(param::SIZE, 112.0);
    preset.taper = Taper {
        start: 8.0,
        end: 8.0,
        mode: TaperMode::Percent,
        ..Taper::default()
    };
    for buildup in [false, true] {
        preset.build_up = buildup;
        let brush = black(preset.clone());
        let render = |preview: bool| {
            let mut worker = StrokeWorker::start(
                Arc::new(JobPool::inline()),
                &brush,
                Settings::new(Device::MOUSE),
            );
            worker.push_all(&samples);
            if preview {
                let _ = worker.poll();
                assert_eq!(worker.live().progress().0, samples.len() as u64);
            }
            worker.push(up);
            if preview {
                let remaining = worker.work_left(112 * 112);
                assert!(remaining > 16_777_216, "on lift {remaining}");
            }
            for _ in 0..100 {
                let _ = worker.poll();
                if worker.is_settled() {
                    break;
                }
            }
            assert!(worker.is_settled());
            assert_eq!(worker.work_left(112 * 112), 0);
            let stroke = worker.finish().expect("finished");
            let mut layer = base.clone();
            stroke
                .commit(&mut layer, [0, 0], EntityId::NIL, "Stroke")
                .expect("edit")
        };
        let preview = render(true);
        assert!(!preview.is_empty());
        assert!(preview.patches() == render(false).patches());
    }
}

#[test]
fn a_stopped_lift_keeps_the_same_pixels_on_busy_and_inline_workers() {
    let mut samples = wave([20.0, 40.0], [204.0, 40.0], 0.1, 0.0);
    let mut up = samples.pop().unwrap();
    up.time = samples.last().unwrap().time + 0.034;
    for build_up in [false, true] {
        let render = |flick: bool, stop: bool, poll: bool, pool: Arc<JobPool>| {
            let mut preset = BrushPreset::new("Stopped pen");
            preset.set(param::SIZE, 12.0);
            preset.input.flick = flick;
            preset.build_up = build_up;
            let mut worker = StrokeWorker::start(pool, &black(preset), Settings::new(Device::Pen));
            worker.push_all(&samples);
            let _ = worker.poll();
            if stop {
                worker.suppress_flick();
            }
            worker.push(up);
            if poll {
                let _ = worker.poll();
            }
            let stroke = worker.finish().unwrap();
            assert_eq!(stroke.paints_behaviours(), build_up);
            let mut layer = white(274, 88);
            stroke
                .commit(&mut layer, [0, 0], EntityId::NIL, "Stroke")
                .unwrap();
            layer
        };
        let inline = Arc::new(JobPool::inline());
        let busy = Arc::new(JobPool::new(2));
        let reference = render(false, false, false, inline.clone());
        let carried = render(true, false, true, inline.clone());
        assert!(reference.bytes().unwrap() != carried.bytes().unwrap());
        for pool in [inline, busy] {
            for poll in [true, false] {
                let actual = render(true, true, poll, pool.clone());
                assert!(
                    reference.bytes().unwrap() == actual.bytes().unwrap(),
                    "build up {build_up}, {} threads, poll {poll}",
                    pool.threads()
                );
            }
        }
        let label = if build_up { "build-up" } else { "pen" };
        shoot(&format!("stop-{label}"), &carried, &reference);
    }
}
