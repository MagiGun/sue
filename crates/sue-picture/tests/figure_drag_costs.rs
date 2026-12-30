//! What a frame costs while a drawing figure is posed or its camera
//! orbited on a big picture, part by part: building the posed skin,
//! rasterizing it, drawing the layer's pixels, putting them in the layer
//! and compositing the rectangle that changed. Then the fine render
//! that runs when the drag is let go.
//!
//! It is a benchmark, ignored by default; run it in a release build:
//!
//! ```text
//! cargo test --release -p sue-picture --test figure_drag_costs -- --ignored --nocapture --test-threads 1
//! ```
//!
//! `SUE_DRAG_SIZES` picks the picture sizes (`1600x1200,4000x3000` by
//! default) and `SUE_DRAG_FRAMES` the frames timed per case (60).

use sue_core::clock::Instant;

use sue_core::{Arena, Color, EntityId, JobPool, ReversibleTransaction};
use sue_picture::composite::{Compositor, share_pool};
use sue_picture::doc::{self, NewPicture};
use sue_picture::{figure, three};

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn median(values: &[f64]) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

fn worst(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::max)
}

/// A white picture of `size` with a drawing figure's 3D layer on it.
fn scene(size: [u32; 2]) -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&NewPicture {
        name: "Bench".to_owned(),
        width: size[0],
        height: size[1],
        dpi: 72.0,
        paper: Some(Color::srgb8(255, 255, 255)),
        timelapse: false,
        deep: false,
    })
    .expect("a picture");
    edit.apply(&mut arena).expect("made");
    let below = doc::layers(&arena, picture).last().map(|info| info.id);
    let model = figure::new_model("Figure");
    let model_id = model.id();
    let (mut edit, layer) =
        three::new_layer(&arena, picture, below, "Figure", model).expect("a 3D layer");
    edit.apply(&mut arena).expect("added");
    (arena, picture, layer, model_id)
}

/// Copies the rows of `from` that differ into `into`; the rectangle that
/// changed.
fn copy_changed(into: &mut [u8], from: &[u8], width: usize) -> Option<[u32; 4]> {
    let stride = width * 4;
    let mut rect: Option<[u32; 4]> = None;
    for (y, (row, new)) in into.chunks_mut(stride).zip(from.chunks(stride)).enumerate() {
        if row == new {
            continue;
        }
        let first = row.iter().zip(new).position(|(a, b)| a != b).unwrap_or(0) / 4;
        let last = row.iter().zip(new).rposition(|(a, b)| a != b).unwrap_or(0) / 4 + 1;
        row.copy_from_slice(new);
        let y = y as u32;
        rect = Some(rect.map_or([first as u32, y, last as u32, y + 1], |r| {
            [r[0].min(first as u32), r[1], r[2].max(last as u32), y + 1]
        }));
    }
    rect
}

/// A frame's parts, in milliseconds.
#[derive(Clone, Copy, Default)]
struct Parts {
    read: f64,
    skin: f64,
    raster: f64,
    draw: f64,
    copy: f64,
    composite: f64,
}

impl Parts {
    fn all(&self) -> f64 {
        self.read + self.skin + self.raster + self.draw + self.copy + self.composite
    }
}

fn report(name: &str, frames: &[Parts]) {
    let all: Vec<f64> = frames.iter().map(Parts::all).collect();
    let part = |pick: fn(&Parts) -> f64| median(&frames.iter().map(pick).collect::<Vec<_>>());
    println!(
        "{:<44} {:>7.2} {:>7.2} | {:>6.2} {:>6.2} {:>7.2} {:>6.2} {:>6.2} {:>9.2}",
        name,
        median(&all),
        worst(&all),
        part(|p| p.read),
        part(|p| p.skin),
        part(|p| p.raster),
        part(|p| p.draw),
        part(|p| p.copy),
        part(|p| p.composite),
    );
}

fn drag_case(size: [u32; 2], frames: usize) {
    let (mut arena, picture, layer, model) = scene(size);
    let mut compositor = Compositor::new(picture);
    compositor.set_tile_memory(96 << 20);
    compositor.sync(&arena);
    let entity = arena.get_by_id(model).expect("the model");
    let body = figure::Body {
        place: three::Placement::of(entity),
        ..figure::Body::of(entity)
    };
    let start_pose = figure::Pose::of(entity);
    let elbow = body
        .joints()
        .iter()
        .position(|joint| joint.name.to_lowercase().contains("forearm"))
        .unwrap_or(0);
    let view = three::View3D::of(arena.get_by_id(layer).expect("the layer"));
    let width = size[0] as usize;
    for (case, orbit, reduced) in [
        ("pose, full size (before)", false, false),
        ("pose, quick preview", false, true),
        ("orbit, full size (before)", true, false),
        ("orbit, quick preview", true, true),
    ] {
        let mut parts = Vec::new();
        let mut shown: Option<[u32; 4]> = None;
        for frame in 0..frames {
            let mut pose = start_pose.clone();
            let mut seen = view;
            if orbit {
                seen.yaw += frame as f32 * 2.0;
            } else if let Some(turn) = pose.0.get_mut(elbow) {
                turn[0] += frame as f32 * 2.0;
            }
            let mut part = Parts::default();
            // As Sue Paint does: the pose put on the model as text, then
            // the model's pose and body read back from it.
            let start = Instant::now();
            if let Ok(entity) = arena.get_by_id_mut(model) {
                entity.properties_mut().set(figure::POSE, pose.to_text());
            }
            let entity = arena.get_by_id(model).expect("the model");
            let (pose, body) = (
                figure::Pose::of(entity),
                figure::Body {
                    place: three::Placement::of(entity),
                    ..figure::Body::of(entity)
                },
            );
            part.read = ms(start);
            let start = Instant::now();
            let surface = figure::surface(&pose, &body);
            part.skin = ms(start);
            let quick = if reduced {
                three::Quick::view(&seen, size)
            } else {
                three::View3D { fast: true, ..seen }
            };
            let start = Instant::now();
            let buffers = three::render_surface(&surface, &quick, size, body.frame());
            part.raster = ms(start);
            let changed = if reduced {
                let start = Instant::now();
                let drawn = three::Quick::draw(&buffers, &quick, size).expect("drawn");
                part.draw = ms(start);
                let start = Instant::now();
                let into = doc::raster_mut(&mut arena, layer)
                    .and_then(sue_core::RasterTile2D::bytes_mut)
                    .expect("pixels");
                let changed = drawn.put(into, shown);
                shown = Some(drawn.rect());
                part.copy = ms(start);
                changed
            } else {
                let start = Instant::now();
                let drawn = three::draw(&buffers, &quick).expect("drawn");
                part.draw = ms(start);
                let start = Instant::now();
                let changed = doc::raster_mut(&mut arena, layer)
                    .and_then(sue_core::RasterTile2D::bytes_mut)
                    .zip(drawn.bytes())
                    .and_then(|(into, from)| copy_changed(into, from, width));
                part.copy = ms(start);
                changed
            };
            let start = Instant::now();
            if let Some(changed) = changed {
                compositor.refresh_rects(&arena, &[changed], Some(layer));
            }
            part.composite = ms(start);
            parts.push(part);
        }
        report(&format!("{}x{} {case}", size[0], size[1]), &parts);
    }
    let start = Instant::now();
    let buffers = figure::render(&start_pose, &body, &view, size);
    let _ = three::draw(&buffers, &view);
    println!(
        "{:<44} {:>7.2}",
        format!("{}x{} fine render on release", size[0], size[1]),
        ms(start)
    );
}

#[test]
#[ignore = "a benchmark: seconds of 3D rendering on big pictures"]
fn figure_drag_costs() {
    let sizes: Vec<[u32; 2]> = std::env::var("SUE_DRAG_SIZES")
        .unwrap_or_else(|_| "1600x1200,4000x3000".to_owned())
        .split(',')
        .filter_map(|size| {
            let (w, h) = size.trim().split_once('x')?;
            Some([w.parse().ok()?, h.parse().ok()?])
        })
        .collect();
    let frames = std::env::var("SUE_DRAG_FRAMES")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(60);
    let pool = JobPool::for_this_machine();
    share_pool(&pool);
    println!("{} threads", pool.threads());
    println!(
        "{:<44} {:>7} {:>7} | {:>6} {:>6} {:>7} {:>6} {:>6} {:>9}",
        "case", "median", "worst", "read", "skin", "raster", "draw", "copy", "composite"
    );
    for size in sizes {
        drag_case(size, frames);
    }
}

/// Writes how a drawing figure looks on a 4000 by 3000 picture while it
/// is dragged, before (the whole canvas drawn quickly) and now (the
/// quick preview drawn smaller and brought up), and the fine render
/// when it is let go, as PNG files in `SUE_DRAG_SHOTS` (the whole
/// picture a quarter of the size, and 1:1 crops of the head and a
/// hand).
#[test]
#[ignore = "writes pictures to look at"]
fn figure_drag_pictures() {
    let Ok(folder) = std::env::var("SUE_DRAG_SHOTS") else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&folder).expect("the folder");
    let size = [4000, 3000];
    let model = figure::new_model("Figure").with_property(figure::GUIDES, true);
    let place = three::Placement::of(&model);
    let view = three::View3D {
        style: 2,
        line_width: 3.0,
        ..three::figure_view(figure::Kind::Body)
    };
    let render = |seen: &three::View3D| three::render_model(&model, seen, size, &place).unwrap();
    let fast = three::View3D { fast: true, ..view };
    let before = three::draw(&render(&fast), &fast).unwrap();
    let quick = three::Quick::view(&view, size);
    let drawn = three::Quick::draw(&render(&quick), &quick, size).unwrap();
    let mut after = vec![0_u8; 4000 * 3000 * 4];
    drawn.put(&mut after, None);
    let fine = three::draw(&render(&view), &view).unwrap();
    // On white, as the picture shows it.
    let on_white = |pixels: &[u8]| -> Vec<u8> {
        pixels
            .chunks(4)
            .flat_map(|p| {
                let a = u32::from(p[3]);
                let mix = |c: u8| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8;
                [mix(p[0]), mix(p[1]), mix(p[2]), 255]
            })
            .collect()
    };
    let crop = |pixels: &[u8], [x, y, w, h]: [usize; 4]| -> Vec<u8> {
        (y..y + h)
            .flat_map(|row| pixels[(row * 4000 + x) * 4..(row * 4000 + x + w) * 4].to_vec())
            .collect()
    };
    let lens = three::Camera::new(&view, size, figure::Body::of(&model).frame());
    let body = figure::Body::of(&model);
    let joints = figure::solve(&figure::Pose::of(&model), &body);
    let at = |joint: usize| {
        let p = lens.project(joints[joint].0).expect("seen");
        [p[0] as usize, p[1] as usize]
    };
    let names = body.joints();
    let find = |part: &str| {
        names
            .iter()
            .position(|joint| joint.name.to_lowercase().contains(part))
            .unwrap_or(0)
    };
    let head = at(find("head"));
    let hand = at(find("hand"));
    for (name, pixels) in [
        ("before", before.bytes().unwrap()),
        ("after", &after[..]),
        ("fine", fine.bytes().unwrap()),
    ] {
        let white = on_white(pixels);
        let write = |file: String, w: u32, h: u32, bytes: &[u8]| {
            let png = sue_io::encode_png_rgba(w, h, bytes).expect("a PNG");
            std::fs::write(folder.join(file), png).expect("written");
        };
        // The whole picture a quarter of the size each way.
        let small: Vec<u8> = (0..750 * 1000)
            .flat_map(|at| {
                let (x, y) = (at % 1000 * 4, at / 1000 * 4);
                let mut sum = [0_u32; 4];
                for row in y..y + 4 {
                    for column in x..x + 4 {
                        for (k, value) in sum.iter_mut().enumerate() {
                            *value += u32::from(white[(row * 4000 + column) * 4 + k]);
                        }
                    }
                }
                sum.map(|value| (value / 16) as u8)
            })
            .collect();
        write(format!("{name}-whole.png"), 1000, 750, &small);
        for (part, [x, y]) in [("head", head), ("hand", hand)] {
            let rect = [
                x.saturating_sub(300).min(3400),
                y.saturating_sub(300).min(2400),
                600,
                600,
            ];
            write(format!("{name}-{part}.png"), 600, 600, &crop(&white, rect));
        }
    }
}
