//! What a stroke, a flatten, the screen, a blur and a correction cost, to
//! see that pictures of 8 bits did not get slower and what 16 bits add.
//! Run by hand:
//!
//! ```text
//! cargo nextest run -p sue-picture --test depth_speed --run-ignored all --no-capture
//! ```

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::worker::{Brush, Canvas, Stroke};
use sue_core::clock::Instant;
use sue_core::{Arena, Color, EntityId, ReversibleTransaction};
use sue_picture::at_depth;
use sue_picture::composite::{Compositor, RenderOptions, flatten};
use sue_picture::depth::Samples;
use sue_picture::doc::{self, NewPicture};
use sue_picture::filters::Filter;

/// The middle of `runs` timings, in milliseconds.
fn middle(runs: usize, mut work: impl FnMut() -> f64) -> f64 {
    let mut times: Vec<f64> = (0..runs).map(|_| work()).collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn picture(size: u32) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&NewPicture {
        name: "Speed".to_owned(),
        width: size,
        height: size,
        paper: Some(Color::srgb8(255, 255, 255)),
        ..NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let mut below = doc::layers(&arena, picture).last().map(|info| info.id);
    for i in 0..4_usize {
        let (mut spawn, layer) =
            doc::add_raster_layer(&arena, picture, below, format!("L{i}"), None).unwrap();
        spawn.apply(&mut arena).unwrap();
        let bytes = doc::raster_mut(&mut arena, layer)
            .and_then(|raster| raster.bytes_mut())
            .unwrap();
        for (n, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (n % size as usize, n / size as usize);
            if (x + y + i * 300) % 900 < 500 {
                *pixel = [(x / 16) as u8, 90, (y / 16) as u8, 180];
            }
        }
        below = Some(layer);
    }
    (arena, picture, below.unwrap())
}

fn wave(brush: &Brush, canvas: Canvas) -> Stroke {
    let mut settings = Settings::new(Device::Pen);
    settings.seed = 7;
    let mut stroke = Stroke::on(brush, settings, 1, canvas);
    let mut queue: std::collections::VecDeque<Sample> = (0..=240)
        .map(|i| {
            let t = f64::from(i) / 240.0;
            let x = 200.0 + 2600.0 * t;
            let y = 1500.0 + 900.0 * (t * 9.0).sin();
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            Sample::new(kind, [x as f32, y as f32], 1.0 + t).pressing(0.7)
        })
        .collect();
    let last = queue[queue.len() - 1];
    queue.push_back(Sample::new(Kind::Up, last.pos, last.time + 0.004));
    stroke.update(&mut queue, None, None).unwrap();
    stroke
}

fn strokes(arena: &mut Arena, layer: EntityId, name: &str) {
    for (label, id, size) in [
        ("g pen 20", "sue.pen.g_pen", 20.0),
        ("soft airbrush 300", "sue.airbrush.soft", 300.0),
        ("watercolor 120", "sue.brush.round_watercolor", 120.0),
        ("eraser 200", "sue.eraser.soft", 200.0),
    ] {
        let Some(mut preset) = sue_brush::presets::find(id) else {
            println!("{name}: no brush {id}");
            continue;
        };
        preset.set(sue_model::brush::param::SIZE, size);
        let brush = Brush::new(preset, [0.2, 0.3, 0.6]);
        let mut lay = 0.0;
        let commit = middle(7, || {
            let raster = doc::raster(arena, layer).unwrap().clone();
            let start = Instant::now();
            let mut stroke = wave(
                &brush,
                Canvas {
                    snapshot: Some(raster.clone()),
                    ..Canvas::default()
                },
            );
            lay = start.elapsed().as_secs_f64() * 1000.0;
            let start = Instant::now();
            stroke.prepare(&raster, layer, "Stroke");
            drop(raster);
            let mut edit = stroke.take_edit().unwrap().unwrap();
            edit.apply(arena).unwrap();
            let time = start.elapsed().as_secs_f64() * 1000.0;
            edit.revert(arena).unwrap();
            time
        });
        println!("{name}: {label}: laid in {lay:.1} ms, into the layer {commit:.2} ms");
    }
}

#[test]
#[ignore = "a benchmark"]
fn what_painting_and_flattening_cost() {
    let (mut arena, picture, top) = picture(3000);
    measure(&mut arena, picture, top, "8 bit");
    let mut deepen = sue_picture::depth::convert(&arena, picture, true).unwrap();
    deepen.apply(&mut arena).unwrap();
    // Something finer than 8 bits in every pixel painted.
    let mut soften = doc::rewrite_deep(&arena, top, "Soften", |pixels, w, h| {
        at_depth!(pixels, pixels => {
            Filter::GaussianBlur { radius: 3.0 }.apply(pixels, w, h, None, [0, 0]);
        });
    })
    .unwrap()
    .unwrap();
    soften.apply(&mut arena).unwrap();
    measure(&mut arena, picture, top, "16 bit");
}

fn measure(arena: &mut Arena, picture: EntityId, top: EntityId, name: &str) {
    strokes(arena, top, name);
    let flat = middle(7, || {
        let start = Instant::now();
        let flat = flatten(arena, picture, RenderOptions::default());
        assert!(flat.is_some());
        start.elapsed().as_secs_f64() * 1000.0
    });
    println!("{name}: flatten 3000 x 3000, 5 layers: {flat:.1} ms");
    let screen = middle(5, || {
        let mut compositor = Compositor::new(picture);
        let start = Instant::now();
        compositor.sync(arena);
        start.elapsed().as_secs_f64() * 1000.0
    });
    println!("{name}: screen 3000 x 3000: {screen:.1} ms");
    for (label, filter) in [
        ("blur 12", Filter::GaussianBlur { radius: 12.0 }),
        (
            "levels",
            Filter::Levels {
                black: 0.4,
                white: 0.45,
                gamma: 1.0,
                out_black: 0.0,
                out_white: 1.0,
            },
        ),
    ] {
        let time = middle(5, || {
            let mut samples = Samples::of(doc::raster(arena, top).unwrap()).unwrap();
            let start = Instant::now();
            at_depth!(samples.pixels(), pixels => {
                filter.apply(pixels, 3000, 3000, None, [0, 0]);
            });
            start.elapsed().as_secs_f64() * 1000.0
        });
        println!("{name}: {label}: {time:.1} ms");
    }
}
