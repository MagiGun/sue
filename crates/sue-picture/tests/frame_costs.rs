//! What a frame of Sue Paint costs on the CPU and in taking pixels to the
//! GPU, part by part, for the work that keeps the canvas moving: strokes,
//! layer changes, the view, 3D layers, a filter preview and a transform.
//!
//! It is a benchmark, ignored by default; run it in a release build:
//!
//! ```text
//! cargo test --release -p sue-picture --test frame_costs -- --ignored --nocapture --test-threads 1
//! ```
//!
//! `SUE_FRAMES_CASES` keeps the cases whose name holds the text
//! (`first`, `stroke`, `layer`, `view`, `camera`, `3d`, `filter`,
//! `transform`),
//! `SUE_FRAMES_FILTERS` the filters of the filter case whose name holds
//! the text (`SUE_FRAMES_GPU_ONLY` times only the GPU's previews there),
//! `SUE_FRAMES_LAYERS` the layer counts (`1,20,20fx,100` by default;
//! `fx` adds tones, a gradient layer and a hue correction),
//! `SUE_GPU` picks the GPU the uploads go to (`discrete` by default, or
//! `integrated`, or `none`) and `WGPU_BACKEND` its API (`dx12`,
//! `vulkan`).
//!
//! Each frame is timed in parts, as the interface thread does them:
//!
//! - brush: the brush engine laying a frame's samples (in Sue it runs on
//!   the brush worker beside the interface, sharing its cores);
//! - composite: the compositor bringing its screen image up to date;
//! - upload: handing the changed pixels to the GPU (queued, CPU side);
//! - gpu: waiting until the GPU has copied them and rebuilt the smaller
//!   levels (in Sue nobody waits; it shows how busy the GPU is);
//! - other: whatever else the case does (a 3D render, a filter);
//! - gpu ui, gpu wait: the same frame through the GPU compositor
//!   instead (Settings, `display.gpu_compositing`), which Sue Paint does
//!   in place of compositing and uploading: what its render costs the
//!   interface thread, smaller levels included, and the wait until the
//!   GPU is done. The `gpu mem` lines give what its pages and canvas
//!   take on the GPU.
//!
//! The pictures: white paper and `n` raster layers, each painted over a
//! quarter of the picture in its own place. From 20 layers on, some are
//! laid by Multiply, Screen, Overlay and Add, one is clipped to the layer
//! below it, one has a mask, and a folder (Normal, not Through) holds two
//! layers. The layer painted on is in the middle of the stack. With `fx`
//! a gradient layer lies over the paper, a layer below the painted one
//! shows as tone, a fill layer above it is a tone layer laid by Multiply,
//! and a Hue, Saturation and Luminosity correction is on top: what a
//! comic page or an illustration has, and what the GPU bakes or draws
//! itself.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use sue_core::clock::Instant;

use sue_brush::buffer::TILE;
use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::paint::{Behaviours, Resources};
use sue_brush::texture::Paper;
use sue_brush::worker::{Brush, Canvas, Stroke};
use sue_core::txn::SetProperty;
use sue_core::{Arena, Color, EntityId, JobPool, ReversibleTransaction};
use sue_model::brush::param;
use sue_model::picture;
use sue_picture::composite::gpu::{GpuCompositor, LayerFilter};
use sue_picture::composite::{BrushLive, Compositor, LiveStroke, RenderOptions, share_pool};
use sue_picture::doc::{self, NewPicture};
use sue_platform::{EguiPainter, GpuContext, GpuPreference, TextureUpload, wgpu};

/// The pen's packets a second, and a frame's worth of them at 60 frames
/// a second.
const RATE: f64 = 240.0;
const FRAME: usize = 4;

/// What the compositor may keep of composited tiles, as Sue Paint lets it
/// on a desktop.
const TILE_MEMORY: usize = 96 << 20;

/// A frame's parts, in milliseconds.
#[derive(Clone, Copy, Default)]
struct Parts {
    brush: f64,
    composite: f64,
    upload: f64,
    gpu: f64,
    other: f64,
    gpu_ui: f64,
    gpu_wait: f64,
}

impl Parts {
    /// What the interface thread spends: everything but the brush and
    /// the wait for the GPU.
    fn interface(&self) -> f64 {
        self.composite + self.upload + self.other
    }
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn worst(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::max)
}

fn header() {
    println!(
        "{:<44} {:>6} {:>8} {:>8} | {:>7} {:>9} {:>7} {:>7} {:>7} | {:>8} | {:>7} {:>8} {:>9}",
        "case",
        "frames",
        "ui med",
        "ui worst",
        "brush",
        "composite",
        "upload",
        "gpu",
        "other",
        "all worst",
        "gpu ui",
        "gpu wait",
        "gpu worst"
    );
}

/// One line of the table: the interface's frame cost (median and worst)
/// and the median of each part.
fn report(name: &str, frames: &[Parts]) {
    let mut ui: Vec<f64> = frames.iter().map(Parts::interface).collect();
    let all: Vec<f64> = frames
        .iter()
        .map(|p| p.brush + p.interface() + p.gpu)
        .collect();
    let part = |pick: fn(&Parts) -> f64| {
        let mut values: Vec<f64> = frames.iter().map(pick).collect();
        median(&mut values)
    };
    let ui_worst = worst(&ui);
    let on_gpu: Vec<f64> = frames.iter().map(|p| p.gpu_ui + p.gpu_wait).collect();
    println!(
        "{:<44} {:>6} {:>8.2} {:>8.2} | {:>7.2} {:>9.2} {:>7.2} {:>7.2} {:>7.2} | {:>8.2} | {:>7.2} {:>8.2} {:>9.2}",
        name,
        frames.len(),
        median(&mut ui),
        ui_worst,
        part(|p| p.brush),
        part(|p| p.composite),
        part(|p| p.upload),
        part(|p| p.gpu),
        part(|p| p.other),
        worst(&all),
        part(|p| p.gpu_ui),
        part(|p| p.gpu_wait),
        worst(&on_gpu),
    );
}

/// The GPU canvas the GPU compositor draws into.
const CANVAS: u64 = 77;

/// A GPU compositor for `scene` on the benchmark's GPU, its first
/// composite done, and what that took (render and wait).
fn gpu_path(scene: &Scene, gpu: &mut Option<Gpu>) -> (Option<GpuCompositor>, f64) {
    let Some(gpu) = gpu.as_mut() else {
        return (None, 0.0);
    };
    let mut compositor = GpuCompositor::shown(CANVAS);
    let mut parts = Parts::default();
    if !gpu_frame(gpu, &mut compositor, scene, &mut parts) {
        if let Some(canvas) = gpu.painter.canvas_gpu() {
            compositor.release(canvas);
            canvas.free_canvas(CANVAS);
        }
        return (None, 0.0);
    }
    (Some(compositor), parts.gpu_ui + parts.gpu_wait)
}

/// One frame of the GPU compositor as Sue Paint's canvas does it: render
/// what changed, refill the smaller levels there, then wait for the GPU.
/// `false` when the picture is left to the CPU (said once).
fn gpu_frame(
    gpu: &mut Gpu,
    compositor: &mut GpuCompositor,
    scene: &Scene,
    parts: &mut Parts,
) -> bool {
    let start = Instant::now();
    let Some(canvas) = gpu.painter.canvas_gpu() else {
        return false;
    };
    let drawn = match compositor.render(
        canvas,
        &scene.arena,
        scene.picture,
        RenderOptions::default(),
        None,
    ) {
        Ok(drawn) => drawn,
        Err(error) => {
            println!("{:<44} on the GPU: {error}", "");
            return false;
        }
    };
    let rendered = ms(start);
    let _ = gpu.painter.canvas_texture(CANVAS, Some(&drawn), false);
    if std::env::var("SUE_FRAMES_TRACE").is_ok() {
        eprintln!(
            "drawn {} render {rendered:.2} levels {:.2}",
            drawn.len(),
            ms(start) - rendered
        );
    }
    parts.gpu_ui += ms(start);
    let start = Instant::now();
    gpu.finish();
    parts.gpu_wait += ms(start);
    true
}

/// [`gpu_frame`] when there is a GPU and a GPU compositor.
fn gpu_step(
    gpu: &mut Option<Gpu>,
    compositor: &mut Option<GpuCompositor>,
    scene: &Scene,
    parts: &mut Parts,
) {
    if let (Some(gpu), Some(compositor)) = (gpu.as_mut(), compositor.as_mut()) {
        gpu_frame(gpu, compositor, scene, parts);
    }
}

/// Gives the GPU compositor's pages and canvas back, after a line saying
/// how much GPU memory they took.
fn gpu_done(gpu: &mut Option<Gpu>, compositor: Option<GpuCompositor>, size: [u32; 2]) -> u64 {
    let (Some(gpu), Some(mut compositor)) = (gpu.as_mut(), compositor) else {
        return 0;
    };
    // The canvas with its smaller levels, a third more.
    let canvas = u64::from(size[0]) * u64::from(size[1]) * 4 * 4 / 3;
    let used = compositor.memory() + canvas;
    if let Some(gpu_canvas) = gpu.painter.canvas_gpu() {
        compositor.release(gpu_canvas);
        gpu_canvas.free_canvas(CANVAS);
    }
    used
}

/// The GPU the uploads go to, and egui's texture keeper on it.
struct Gpu {
    context: GpuContext,
    painter: EguiPainter,
}

impl Gpu {
    fn open() -> Option<Self> {
        let preference = match std::env::var("SUE_GPU").unwrap_or_default().as_str() {
            "none" => return None,
            "integrated" => GpuPreference::Integrated,
            _ => GpuPreference::Discrete,
        };
        let context = GpuContext::headless_on(preference).ok()?;
        let painter = EguiPainter::new(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
        Some(Self { context, painter })
    }

    fn finish(&self) {
        let _ = self
            .context
            .device
            .poll(wgpu::PollType::wait_indefinitely());
    }
}

/// Hands the compositor's screen image to the GPU as Sue Paint's canvas
/// does (only what changed, when the texture holds an older version),
/// timing the queueing and the wait for the GPU into `parts`.
fn upload(gpu: &mut Option<Gpu>, compositor: &Compositor, parts: &mut Parts) {
    let Some(gpu) = gpu.as_mut() else {
        return;
    };
    let (pixels, size, version) = compositor.display();
    let start = Instant::now();
    let _ = gpu.painter.texture_changed(
        compositor.picture().to_u128() as u64,
        version,
        size,
        4,
        pixels,
        false,
        &|since| compositor.changed_since(since),
    );
    parts.upload += ms(start);
    let start = Instant::now();
    gpu.finish();
    parts.gpu += ms(start);
}

// ---------------------------------------------------------------------
// Pictures
// ---------------------------------------------------------------------

struct Scene {
    arena: Arena,
    picture: EntityId,
    size: [u32; 2],
    /// The layer painted on, in the middle of the stack.
    painted: EntityId,
}

fn apply(arena: &mut Arena, mut edit: impl ReversibleTransaction<Arena>) {
    edit.apply(arena).expect("an edit");
}

/// Paints layer `index` of a picture of `size`: a quarter of the picture,
/// in its own place, bands of color with clear gaps.
fn fill(arena: &mut Arena, layer: EntityId, index: usize, size: [u32; 2]) {
    let [width, height] = size;
    let (w, h) = (width / 2, height / 2);
    let x0 = (index as u32 * 373) % (width - w);
    let y0 = (index as u32 * 211) % (height - h);
    let raster = doc::raster_mut(arena, layer).expect("a raster");
    let bytes = raster.bytes_mut().expect("pixels");
    let tint = [(index * 47 % 256) as u8, (index * 91 % 256) as u8, 160];
    for y in y0..y0 + h {
        let row = (y * width) as usize * 4;
        for x in x0..x0 + w {
            if (x / 96 + y / 128) % 4 == 3 {
                continue;
            }
            let shade = ((x + y) % 64) as u8;
            let at = row + x as usize * 4;
            bytes[at..at + 4].copy_from_slice(&[
                tint[0].wrapping_add(shade),
                tint[1],
                tint[2].wrapping_sub(shade),
                220,
            ]);
        }
    }
}

fn scene(size: [u32; 2], count: usize) -> Scene {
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
    let first = doc::layers(&arena, picture)
        .last()
        .map(|info| info.id)
        .expect("a layer");
    let mut layers = vec![first];
    for index in 1..count {
        let (spawn, id) = doc::add_raster_layer(
            &arena,
            picture,
            layers.last().copied(),
            format!("Layer {index}"),
            None,
        )
        .expect("a layer");
        apply(&mut arena, spawn);
        layers.push(id);
    }
    for (index, layer) in layers.iter().enumerate() {
        fill(&mut arena, *layer, index, size);
    }
    let painted = layers[count / 2];
    if count >= 20 {
        for (index, layer) in layers.iter().enumerate() {
            let mode = match index % 10 {
                _ if *layer == painted => continue,
                3 => "multiply",
                5 => "screen",
                7 => "overlay",
                9 => "add",
                _ => continue,
            };
            apply(&mut arena, SetProperty::new(*layer, picture::BLEND, mode));
        }
        let clipped = layers[count / 4 + 1];
        apply(&mut arena, SetProperty::new(clipped, picture::CLIP, true));
        let masked = layers[count / 4 + 3];
        let (edit, _) = doc::new_mask(&arena, masked, |x, y| {
            if (x / 200 + y / 200) % 2 == 0 {
                1.0
            } else {
                0.3
            }
        })
        .expect("a mask");
        apply(&mut arena, edit);
        let inside = layers[count * 3 / 4];
        let (edit, folder) = doc::new_folder(&arena, picture, Some(inside), true);
        apply(&mut arena, edit);
        apply(
            &mut arena,
            SetProperty::new(folder, picture::BLEND, "normal"),
        );
        let (spawn, second) = doc::add_raster_layer(
            &arena,
            picture,
            Some(inside),
            "In the folder".to_owned(),
            None,
        )
        .expect("a layer");
        apply(&mut arena, spawn);
        fill(&mut arena, second, count + 1, size);
    }
    Scene {
        arena,
        picture,
        size,
        painted,
    }
}

/// Gives `scene` what most real pictures have (see the module): tones, a
/// gradient layer and a hue correction.
fn dress(scene: &mut Scene) {
    let arena = &mut scene.arena;
    let [width, height] = scene.size;
    let bottom = doc::layers(arena, scene.picture)
        .last()
        .map(|info| info.id)
        .expect("a layer");
    let sky = doc::Gradient::two(
        [[0.0, 0.0], [0.0, height as f32]],
        [[0.3, 0.4, 0.9, 1.0], [1.0, 0.7, 0.5, 0.6]],
        false,
    );
    let (edit, _) = doc::new_gradient_layer(arena, scene.picture, Some(bottom), "Sky", sky);
    apply(arena, edit);
    let shaded = doc::layers(arena, scene.picture)
        .iter()
        .rev()
        .nth(3)
        .map(|info| info.id)
        .expect("a layer");
    for (key, value) in [
        (sue_picture::effects::TONE, sue_core::Value::from(true)),
        (
            sue_picture::effects::TONE_LINES,
            sue_core::Value::from(10.0),
        ),
    ] {
        apply(arena, SetProperty::new(shaded, key, value));
    }
    let (edit, tone) = doc::new_fill_layer(
        arena,
        scene.picture,
        Some(scene.painted),
        "Tone",
        Color::srgb8(90, 90, 90),
    );
    apply(arena, edit);
    for (key, value) in [
        (sue_picture::effects::TONE, sue_core::Value::from(true)),
        (sue_picture::effects::TONE_LINES, sue_core::Value::from(8.0)),
        (picture::BLEND, sue_core::Value::from("multiply")),
    ] {
        apply(arena, SetProperty::new(tone, key, value));
    }
    let (edit, _) = doc::new_mask(arena, tone, |x, y| {
        if x < i64::from(width / 2) && y < i64::from(height / 2) {
            1.0
        } else {
            0.0
        }
    })
    .expect("a mask");
    apply(arena, edit);
    let (edit, _) = doc::new_correction(arena, scene.picture, None, "Hue", "hue:25,0.3,0.05");
    apply(arena, edit);
}

fn compositor(scene: &Scene, gpu: &mut Option<Gpu>) -> (Compositor, f64) {
    let mut compositor = Compositor::new(scene.picture);
    compositor.set_tile_memory(TILE_MEMORY);
    let start = Instant::now();
    compositor.sync(&scene.arena);
    let first = ms(start);
    let mut parts = Parts::default();
    upload(gpu, &compositor, &mut parts);
    (compositor, first)
}

// ---------------------------------------------------------------------
// Strokes
// ---------------------------------------------------------------------

fn brush(id: &str, size: f32) -> Brush {
    let mut preset = sue_brush::presets::find(id).expect("a built-in brush");
    preset.set(param::SIZE, size);
    let behaviours = Behaviours::from_preset(&preset);
    let paper = behaviours
        .texture
        .as_ref()
        .and_then(|texture| match &texture.paper {
            sue_brush::paint::PaperChoice::Builtin(name) => Paper::builtin(name),
            sue_brush::paint::PaperChoice::Picture(_) => None,
        });
    let resources = Resources {
        paper: paper.map(Arc::new),
        ..Resources::default()
    };
    Brush::new(preset, [0.12, 0.2, 0.55]).with(resources, [0.9, 0.6, 0.1])
}

/// A long wavy stroke across the picture at about 1200 pixels a second,
/// pressing in and out, and its lift.
fn long_stroke(size: [u32; 2]) -> Vec<Sample> {
    let (left, right) = (300.0, f64::from(size[0]) - 300.0);
    let middle = f64::from(size[1]) / 2.0;
    let count = ((right - left) / 1200.0 * RATE) as usize;
    let mut samples: Vec<Sample> = (0..=count)
        .map(|i| {
            let t = i as f64 / RATE;
            let x = left + 1200.0 * t;
            let y = middle + 250.0 * (t * 2.3).sin();
            let pressure = 0.7 + 0.25 * (t * 3.1).sin();
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            Sample::new(kind, [x as f32, y as f32], 1.0 + t).pressing(pressure as f32)
        })
        .collect();
    let last = samples[samples.len() - 1];
    samples.push(Sample::new(Kind::Up, last.pos, last.time + 1.0 / RATE));
    samples
}

/// Paints one long stroke on the scene's painted layer the way Sue
/// Paint's canvas does: the brush lays a frame's samples, the compositor
/// shows the stroke live over its layer for the tiles laid, the changed
/// pixels go to the GPU; at the lift the stroke merges into its layer.
fn stroke_case(
    name: &str,
    scene: &mut Scene,
    brush: &Brush,
    pool: &Arc<JobPool>,
    gpu: &mut Option<Gpu>,
) {
    let (mut compositor, _) = compositor(scene, gpu);
    let (mut on_gpu, _) = gpu_path(scene, gpu);
    let layer = scene.painted;
    let snapshot = doc::raster(&scene.arena, layer).cloned();
    let mut settings = Settings::new(Device::Pen);
    settings.seed = 0x5EED_0081;
    let bands = pool.threads().clamp(1, 8);
    let mut stroke = Stroke::on(
        brush,
        settings,
        bands,
        Canvas {
            snapshot,
            ..Canvas::default()
        },
    );
    stroke.share(Arc::clone(pool));
    let live: Arc<dyn LiveStroke> = Arc::new(BrushLive::new(layer, stroke.live()));
    compositor.set_live(&scene.arena, Some(Arc::clone(&live)));
    if let Some(on_gpu) = &mut on_gpu {
        on_gpu.set_live(Some(live));
    }
    let samples = long_stroke(scene.size);
    let (body, up) = samples.split_at(samples.len() - 1);
    let visible = [0, 0, scene.size[0], scene.size[1]];
    // What a refresh costs whatever it paints: one pixel's worth.
    let mut fixed: Vec<f64> = (0..20)
        .map(|i| {
            let start = Instant::now();
            compositor.refresh_view(&scene.arena, &[[i, 0, i + 1, 1]], Some(layer), visible, 1);
            ms(start)
        })
        .collect();
    let mut queue = VecDeque::new();
    let mut frames = Vec::new();
    for chunk in body.chunks(FRAME) {
        let mut parts = Parts::default();
        queue.extend(chunk.iter().copied());
        let start = Instant::now();
        stroke.update(&mut queue, None, Some(pool)).expect("laid");
        let dirty = stroke.take_dirty();
        parts.brush = ms(start);
        let rects: Vec<[u32; 4]> = dirty
            .iter()
            .map(|key| {
                let [x, y] = key.origin();
                let at = |v: i32| v.max(0) as u32;
                [at(x), at(y), at(x + TILE), at(y + TILE)]
            })
            .collect();
        let start = Instant::now();
        if !rects.is_empty() {
            compositor.refresh_view(&scene.arena, &rects, Some(layer), visible, 1);
        }
        parts.composite = ms(start);
        upload(gpu, &compositor, &mut parts);
        let start = Instant::now();
        if let Some(on_gpu) = &mut on_gpu {
            on_gpu.live_changed(&rects);
        }
        parts.gpu_ui += ms(start);
        gpu_step(gpu, &mut on_gpu, scene, &mut parts);
        frames.push(parts);
    }
    report(&format!("{name} (pen down)"), &frames);
    println!(
        "{:<44} a refresh of one pixel: {:.2} ms (median)",
        "",
        median(&mut fixed)
    );
    // The lift: the last samples laid, the stroke merged into its layer
    // as one undo step, the live view let go and the merged tiles shown
    // from the layer.
    let mut parts = Parts::default();
    queue.extend(up.iter().copied());
    let start = Instant::now();
    stroke.update(&mut queue, None, Some(pool)).expect("laid");
    stroke.let_go_of_layer();
    let edit = stroke
        .commit(
            doc::raster_mut(&mut scene.arena, layer).expect("a raster"),
            [0, 0],
            layer,
            "Stroke",
        )
        .expect("merged");
    parts.brush = ms(start);
    let start = Instant::now();
    stroke.live().end();
    compositor.set_live(&scene.arena, None);
    let rects: Vec<[u32; 4]> = edit
        .patches()
        .iter()
        .map(|p| [p.x, p.y, p.x + p.width, p.y + p.height])
        .collect();
    compositor.refresh_view(&scene.arena, &rects, Some(layer), visible, 1);
    parts.composite = ms(start);
    upload(gpu, &compositor, &mut parts);
    if let Some(on_gpu) = &mut on_gpu {
        on_gpu.set_live(None);
    }
    gpu_step(gpu, &mut on_gpu, scene, &mut parts);
    report(&format!("{name} (lift and merge)"), &[parts]);
    let used = gpu_done(gpu, on_gpu, scene.size);
    println!("{:<44} gpu mem {} MB", "", used >> 20);
}

/// A pen going down right after a change of a layer: on the CPU the
/// compositor first composites the change over the whole picture (Sue
/// Paint brings the screen exact before a stroke shows), on the GPU the
/// change and the first frame of the stroke are one render.
fn pen_down_case(name: &str, scene: &mut Scene, pool: &Arc<JobPool>, gpu: &mut Option<Gpu>) {
    let (mut compositor, _) = compositor(scene, gpu);
    let (mut on_gpu, _) = gpu_path(scene, gpu);
    let layer = scene.painted;
    apply(
        &mut scene.arena,
        SetProperty::new(layer, picture::OPACITY, 0.75),
    );
    let mut settings = Settings::new(Device::Pen);
    settings.seed = 0x5EED_0082;
    let mut stroke = Stroke::on(
        &brush("sue.pen.g_pen", 8.0),
        settings,
        pool.threads().clamp(1, 8),
        Canvas {
            snapshot: doc::raster(&scene.arena, layer).cloned(),
            ..Canvas::default()
        },
    );
    stroke.share(Arc::clone(pool));
    let live: Arc<dyn LiveStroke> = Arc::new(BrushLive::new(layer, stroke.live()));
    let mut queue: VecDeque<Sample> = long_stroke(scene.size).into_iter().take(FRAME).collect();
    let mut parts = Parts::default();
    let start = Instant::now();
    stroke.update(&mut queue, None, Some(pool)).expect("laid");
    let dirty = stroke.take_dirty();
    parts.brush = ms(start);
    let rects: Vec<[u32; 4]> = dirty
        .iter()
        .map(|key| {
            let [x, y] = key.origin();
            let at = |v: i32| v.max(0) as u32;
            [at(x), at(y), at(x + TILE), at(y + TILE)]
        })
        .collect();
    let visible = [0, 0, scene.size[0], scene.size[1]];
    let start = Instant::now();
    compositor.sync(&scene.arena);
    compositor.set_live(&scene.arena, Some(Arc::clone(&live)));
    compositor.refresh_view(&scene.arena, &rects, Some(layer), visible, 1);
    parts.composite = ms(start);
    upload(gpu, &compositor, &mut parts);
    if let Some(on_gpu) = &mut on_gpu {
        on_gpu.set_live(Some(live));
        on_gpu.live_changed(&rects);
    }
    gpu_step(gpu, &mut on_gpu, scene, &mut parts);
    report(name, &[parts]);
    stroke.live().end();
    apply(
        &mut scene.arena,
        SetProperty::new(layer, picture::OPACITY, 1.0),
    );
    gpu_done(gpu, on_gpu, scene.size);
}

// ---------------------------------------------------------------------
// Layer changes
// ---------------------------------------------------------------------

/// `frames` frames of a change of the layers (`change` makes frame `i`'s),
/// the screen brought up to date at once each frame (Sue Paint's `sync`),
/// then the same with the 8 ms a frame Sue Paint gives while a button is
/// held (`sync_within`), counting the frames until the image is exact
/// after the last change.
fn layer_case(
    name: &str,
    scene: &mut Scene,
    frames: usize,
    gpu: &mut Option<Gpu>,
    mut change: impl FnMut(&mut Arena, usize),
) {
    let (mut compositor, _) = compositor(scene, gpu);
    let (mut on_gpu, _) = gpu_path(scene, gpu);
    let mut exact = Vec::new();
    for frame in 0..frames {
        let mut parts = Parts::default();
        change(&mut scene.arena, frame);
        let start = Instant::now();
        compositor.sync(&scene.arena);
        parts.composite = ms(start);
        upload(gpu, &compositor, &mut parts);
        gpu_step(gpu, &mut on_gpu, scene, &mut parts);
        exact.push(parts);
    }
    gpu_done(gpu, on_gpu, scene.size);
    report(&format!("{name}, exact each frame"), &exact);
    let visible = [0, 0, scene.size[0], scene.size[1]];
    let budget = std::time::Duration::from_millis(8);
    let mut held = Vec::new();
    for frame in frames..frames * 2 {
        let mut parts = Parts::default();
        change(&mut scene.arena, frame);
        let start = Instant::now();
        compositor.sync_within(&scene.arena, visible, 1, budget);
        parts.composite = ms(start);
        upload(gpu, &compositor, &mut parts);
        held.push(parts);
    }
    let mut after = 0;
    let start = Instant::now();
    while compositor.settling() {
        let mut parts = Parts::default();
        compositor.sync_within(&scene.arena, visible, 1, budget);
        upload(gpu, &compositor, &mut parts);
        after += 1;
    }
    report(&format!("{name}, 8 ms a frame"), &held);
    println!(
        "{:<44} {after} more frames, {:.1} ms, until exact",
        "",
        ms(start)
    );
}

// ---------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------

/// Pan, zoom and rotate change only where the canvas quad is drawn: what
/// the compositor and the upload do then, each frame.
fn view_case(name: &str, scene: &Scene, gpu: &mut Option<Gpu>) {
    let (mut compositor, _) = compositor(scene, gpu);
    let (mut on_gpu, _) = gpu_path(scene, gpu);
    let mut frames = Vec::new();
    let mut changed = 0;
    for _ in 0..60 {
        let mut parts = Parts::default();
        let start = Instant::now();
        if compositor.sync(&scene.arena) {
            changed += 1;
        }
        parts.composite = ms(start);
        upload(gpu, &compositor, &mut parts);
        gpu_step(gpu, &mut on_gpu, scene, &mut parts);
        frames.push(parts);
    }
    gpu_done(gpu, on_gpu, scene.size);
    report(name, &frames);
    println!("{:<44} recomposited in {changed} of 60 frames", "");
}

// ---------------------------------------------------------------------
// The first composite
// ---------------------------------------------------------------------

/// Opening a picture on the GPU, in parts, each on a fresh GPU canvas:
/// making the program (once a launch; the first try of the run and the
/// best of three, as the driver keeps programs it made), then the first
/// composite with the program made: its render on the interface thread
/// (every page made and sent) and the wait until the GPU is done.
fn first_case(name: &str, scene: &Scene, gpu: &mut Option<Gpu>) {
    use sue_picture::composite::gpu::{PROGRAM_KEY, program};
    let Some(gpu) = gpu.as_mut() else {
        return;
    };
    let source = program(true);
    let (mut made, mut first_made) = (f64::MAX, None);
    let (mut render, mut wait, mut pages) = (f64::MAX, f64::MAX, 0);
    for _ in 0..3 {
        let mut painter = EguiPainter::new(&gpu.context, wgpu::TextureFormat::Rgba8UnormSrgb);
        let Some(canvas) = painter.canvas_gpu() else {
            return;
        };
        let start = Instant::now();
        if let Err(error) = canvas.program(PROGRAM_KEY ^ 1, &source) {
            println!("{name:<44} the program failed: {error}");
            return;
        }
        let took = ms(start);
        first_made.get_or_insert(took);
        made = made.min(took);
        let mut compositor = GpuCompositor::shown(CANVAS);
        let start = Instant::now();
        let drawn = compositor.render(
            canvas,
            &scene.arena,
            scene.picture,
            RenderOptions::default(),
            None,
        );
        let rendered = ms(start);
        let start = Instant::now();
        canvas.finish();
        let waited = ms(start);
        if let Err(error) = drawn {
            println!("{name:<44} on the GPU: {error}");
            return;
        }
        if rendered + waited < render + wait {
            (render, wait) = (rendered, waited);
        }
        pages = compositor.pages_sent();
        compositor.release(canvas);
        canvas.free_canvas(CANVAS);
    }
    println!(
        "{name:<44} program {:.1} ms (best {made:.1}); first composite {render:.1} ms + wait {wait:.1} ms, {pages} pages",
        first_made.unwrap_or(0.0)
    );
}

// ---------------------------------------------------------------------
// An animation camera
// ---------------------------------------------------------------------

/// Playback through a moving camera: every layer of the picture seen
/// through it, the camera panning, zooming in and turning a little each
/// frame. `composite` is the CPU compositor's frame with the view set;
/// `gpu ui` and `gpu wait` the GPU compositor's.
fn camera_case(name: &str, scene: &Scene, gpu: &mut Option<Gpu>) {
    use sue_picture::camera::Camera;
    use sue_picture::composite::FrameView;
    let layers: Vec<EntityId> = doc::layers(&scene.arena, scene.picture)
        .into_iter()
        .filter(|info| info.kind == picture::LayerKind::Raster)
        .map(|info| info.id)
        .collect();
    let size = scene.size;
    let view = |frame: usize| {
        let t = frame as f32 / 15.0;
        let camera = Camera {
            center: [
                size[0] as f32 * (0.5 + 0.1 * t),
                size[1] as f32 * (0.5 - 0.05 * t),
            ],
            scale: 1.0 + 0.5 * t,
            angle: 0.2 * t,
        };
        let map = camera.map(size);
        FrameView {
            moves: layers.iter().map(|id| (*id, map)).collect(),
            ..FrameView::default()
        }
    };
    let mut cpu = Compositor::new(scene.picture);
    cpu.set_tile_memory(TILE_MEMORY);
    cpu.set_view(Some(view(0)));
    cpu.sync(&scene.arena);
    let mut on_gpu = gpu.as_mut().map(|_| GpuCompositor::shown(CANVAS));
    let mut first = 0.0;
    let mut frames = Vec::new();
    for frame in 0..16 {
        let mut parts = Parts::default();
        let shown = view(frame);
        let start = Instant::now();
        cpu.set_view(Some(shown.clone()));
        cpu.sync(&scene.arena);
        parts.composite = ms(start);
        if let (Some(gpu), Some(compositor)) = (gpu.as_mut(), on_gpu.as_mut()) {
            let start = Instant::now();
            let Some(canvas) = gpu.painter.canvas_gpu() else {
                break;
            };
            match compositor.render(
                canvas,
                &scene.arena,
                scene.picture,
                RenderOptions::default(),
                Some(&shown),
            ) {
                Ok(drawn) => {
                    let _ = gpu.painter.canvas_texture(CANVAS, Some(&drawn), false);
                }
                Err(error) => {
                    println!("{:<44} on the GPU: {error}", "");
                    on_gpu = None;
                }
            }
            parts.gpu_ui = ms(start);
            let start = Instant::now();
            gpu.finish();
            parts.gpu_wait = ms(start);
        }
        // The first frame sends every page: it is the open, not the
        // camera moving.
        if frame == 0 {
            first = parts.gpu_ui + parts.gpu_wait;
            continue;
        }
        frames.push(parts);
    }
    gpu_done(gpu, on_gpu, scene.size);
    report(name, &frames);
    println!("{:<44} first frame on the GPU {first:.1} ms", "");
}

// ---------------------------------------------------------------------
// 3D
// ---------------------------------------------------------------------

/// A figure dragged on a 3D layer, a joint posed or the camera turned,
/// as Sue Paint previews it: the quick drawing (drawn smaller on a big
/// canvas and brought up, `three::Quick`), put into the layer's pixels
/// and composited (`other`, `composite`, `upload`, `gpu`); and in the
/// `gpu ui` and `gpu wait` columns the GPU compositor showing the layer
/// drawn on the GPU at full size in its place (`three::gpu`), the model
/// made ready on the interface thread included.
fn three_case(size: [u32; 2], gpu: &mut Option<Gpu>) {
    use sue_picture::{figure, three};
    let mut scene = scene(size, 1);
    let model = figure::new_model("Figure");
    let model_id = model.id();
    let (edit, layer) = three::new_layer(
        &scene.arena,
        scene.picture,
        Some(scene.painted),
        "Figure",
        model,
    )
    .expect("a 3D layer");
    apply(&mut scene.arena, edit);
    let (mut compositor, _) = compositor(&scene, gpu);
    // The GPU's own picture, whose layer keeps its pixels as Sue Paint
    // keeps them while the GPU shows the drag.
    let gpu_scene = Scene {
        arena: scene.arena.clone(),
        ..scene
    };
    let (mut gpu_compositor, _) = gpu_path(&gpu_scene, gpu);
    if let (Some(gpu), Some(_)) = (gpu.as_mut(), gpu_compositor.as_ref())
        && let Some(canvas) = gpu.painter.canvas_gpu()
    {
        while !canvas
            .mesh_ready(three::gpu::PROGRAM_KEY, three::gpu::PROGRAM, 16)
            .expect("the mesh program")
        {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    let entity = scene.arena.get_by_id(model_id).expect("the model").clone();
    let body = figure::Body {
        place: three::Placement::of(&entity),
        ..figure::Body::of(&entity)
    };
    let start_pose = figure::Pose::of(&entity);
    let joints = body.joints();
    let elbow = joints
        .iter()
        .position(|joint| joint.name.to_lowercase().contains("forearm"))
        .or_else(|| {
            joints
                .iter()
                .position(|joint| joint.name.to_lowercase().contains("elbow"))
        })
        .unwrap_or(joints.len() / 2);
    let view = three::View3D::of(scene.arena.get_by_id(layer).expect("the layer"));
    let mut shown = None;
    for (case, orbit) in [("pose one joint", false), ("orbit the camera", true)] {
        let mut frames = Vec::new();
        let mut render_ms = Vec::new();
        let mut mesh_ms = Vec::new();
        for frame in 0..40 {
            let mut parts = Parts::default();
            let mut pose = start_pose.clone();
            let mut seen = view;
            if orbit {
                seen.yaw += frame as f32 * 2.0;
            } else if let Some(turn) = pose.0.get_mut(elbow) {
                turn[0] += frame as f32 * 2.0;
            }
            // Today: the quick drawing into the layer's pixels.
            let start = Instant::now();
            let quick = three::Quick::view(&seen, size);
            let buffers = figure::render(&pose, &body, &quick, size);
            render_ms.push(ms(start));
            let drawn = three::Quick::draw(&buffers, &quick, size).expect("drawn");
            let changed = doc::raster_mut(&mut scene.arena, layer)
                .and_then(sue_core::RasterTile2D::bytes_mut)
                .and_then(|into| drawn.put(into, shown));
            shown = Some(drawn.rect());
            parts.other = ms(start);
            let start = Instant::now();
            if let Some(changed) = changed {
                compositor.refresh_rects(&scene.arena, &[changed], Some(layer));
            }
            parts.composite = ms(start);
            upload(gpu, &compositor, &mut parts);
            // On the GPU: the layer drawn there in place of its pixels.
            if let (Some(gpu), Some(gpu_compositor)) = (gpu.as_mut(), gpu_compositor.as_mut()) {
                let start = Instant::now();
                let mut posed = entity.clone();
                posed.properties_mut().set(figure::POSE, pose.to_text());
                let mesh = three::gpu::layer_mesh(layer, &posed, &seen, size, &body.place)
                    .expect("a mesh");
                gpu_compositor.set_preview(Some(Arc::new(mesh)));
                let made = ms(start);
                mesh_ms.push(made);
                parts.gpu_ui += made;
                gpu_frame(gpu, gpu_compositor, &gpu_scene, &mut parts);
                assert!(gpu_compositor.preview_shown(), "the GPU shows the preview");
            }
            frames.push(parts);
        }
        report(&format!("3D {}x{}: {case}", size[0], size[1]), &frames);
        println!(
            "{:<44} quick render {:.2} ms; on the GPU the model made ready {:.2} ms (medians)",
            "",
            median(&mut render_ms),
            median(&mut mesh_ms)
        );
    }
    if let Some(gpu_compositor) = gpu_compositor.as_mut() {
        gpu_compositor.set_preview(None);
    }
    gpu_done(gpu, gpu_compositor, size);
    // The fine render when the drag is let go.
    let start = Instant::now();
    let buffers = figure::render(&start_pose, &body, &view, size);
    let _ = three::draw(&buffers, &view);
    println!(
        "{:<44} fine render on release: {:.2} ms",
        format!("3D {}x{}", size[0], size[1]),
        ms(start)
    );
}

// ---------------------------------------------------------------------
// Filter preview and transform
// ---------------------------------------------------------------------

/// The GPU's own previews of `filter_at` alone, drawn in parts as the
/// canvas draws them (no full composite forced between frames): the
/// frames and the time from the first frame that draws to the preview
/// shown, each setting, and the GPU memory the filter keeps meanwhile;
/// the whole layer in view, then a sixteenth of it (zoomed in).
fn filter_on_gpu(
    scene: &mut Scene,
    gpu: &mut Option<Gpu>,
    name: &str,
    filter_at: &dyn Fn(f32) -> sue_picture::filters::Filter,
) {
    let layer = scene.painted;
    if !GpuCompositor::previews_filter_on(&filter_at(0.0), scene.size, false) {
        println!("filter {name}: the GPU does not draw it");
        return;
    }
    let (mut on_gpu, _) = gpu_path(scene, gpu);
    let [w, h] = scene.size;
    let zoomed = [w * 3 / 8, h * 3 / 8, w * 5 / 8, h * 5 / 8];
    let views = [(Some(zoomed), "zoomed"), (None, "whole")];
    if let (Some(gpu_now), Some(on)) = (gpu.as_mut(), on_gpu.as_mut()) {
        for (frame, (view, seen)) in (0..4).flat_map(|frame| views.map(|view| (frame, view))) {
            on.set_filter_preview(Some(LayerFilter {
                view,
                ..LayerFilter::new(layer, filter_at(frame as f32 + 0.5))
            }));
            let (mut most, mut pages) = (0, 0);
            let (mut drawn, mut longest, mut first) = (0, 0.0_f64, None);
            for _ in 0..20000 {
                let mut timed = Parts::default();
                let at = Instant::now();
                gpu_frame(gpu_now, on, scene, &mut timed);
                if let Some(canvas) = gpu_now.painter.canvas_gpu() {
                    most = most.max(canvas.filter_bytes());
                    pages = pages.max(on.filter_preview_bytes());
                }
                let shown = on.filter_preview_shown();
                if frame > 0 || shown || timed.gpu_wait > 1.0 {
                    first.get_or_insert(at);
                    longest = longest.max(timed.gpu_ui + timed.gpu_wait);
                    drawn += 1;
                }
                if shown {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            println!(
                "filter {name} on the GPU, {seen}, setting {frame}: {drawn} frames, {:.0} ms to show, longest frame {longest:.1} ms, filter textures {} MB, preview pages {} MB",
                first.map_or(0.0, ms),
                most >> 20,
                pages >> 20
            );
        }
        on.set_filter_preview(None);
    }
    gpu_done(gpu, on_gpu, scene.size);
}

/// A filter's slider dragged over the painted layer, frame by frame, the
/// setting a little different each time, as the dialog previewed it
/// before 0.0.9 (`before`: the filter over the whole layer on the
/// interface thread, written into the layer and composited; in the gpu
/// columns the GPU compositor then sending the layer's pages again) and
/// as it does now (`after`): on the CPU the worker's finished preview
/// written into the layer and composited (the worker's own time on the
/// line under it), and in the gpu columns the GPU drawing the preview
/// itself in place of the layer's pixels.
fn filter_case(scene: &mut Scene, gpu: &mut Option<Gpu>) {
    use sue_picture::filter_preview;
    use sue_picture::filters::Filter;
    let layer = scene.painted;
    let original = doc::raster(&scene.arena, layer)
        .and_then(sue_core::RasterTile2D::bytes)
        .expect("pixels")
        .to_vec();
    let [width, height] = scene.size;
    // What a 1600 by 1000 window shows of the picture at 100 percent.
    let visible = [1200, 1000, 2800, 2000];
    type Setting = Box<dyn Fn(f32) -> Filter>;
    let filters: Vec<(&str, Setting)> = vec![
        (
            "gaussian blur 10",
            Box::new(|t| Filter::GaussianBlur { radius: 10.0 + t }),
        ),
        (
            "gaussian blur 50",
            Box::new(|t| Filter::GaussianBlur { radius: 50.0 + t }),
        ),
        (
            "sharpen",
            Box::new(|t| Filter::Sharpen {
                amount: 1.0 + t * 0.1,
            }),
        ),
        (
            "unsharp mask",
            Box::new(|t| Filter::Unsharp {
                radius: 4.0 + t,
                amount: 1.0,
                threshold: 0.02,
            }),
        ),
        (
            "hue and saturation",
            Box::new(|t| Filter::HueSaturation {
                hue: 10.0 * t,
                saturation: 0.2,
                luminosity: 0.0,
            }),
        ),
        (
            "brightness and contrast",
            Box::new(|t| Filter::BrightnessContrast {
                brightness: 0.05 * t,
                contrast: 0.2,
            }),
        ),
        (
            "level correction",
            Box::new(|t| Filter::Levels {
                black: 0.02 * t,
                white: 0.9,
                gamma: 1.2,
                out_black: 0.0,
                out_white: 1.0,
            }),
        ),
        (
            "motion blur 30",
            Box::new(|t| Filter::MotionBlur {
                angle: 10.0 * t,
                distance: 30.0,
            }),
        ),
        (
            "motion blur 200",
            Box::new(|t| Filter::MotionBlur {
                angle: 10.0 * t,
                distance: 200.0,
            }),
        ),
        (
            "radial blur 20",
            Box::new(|t| Filter::RadialBlur {
                angle: 20.0 + t,
                center: [0.5, 0.5],
            }),
        ),
        (
            "zoom blur",
            Box::new(|t| Filter::ZoomBlur {
                amount: 0.3 + 0.05 * t,
                center: [0.5, 0.5],
            }),
        ),
        (
            "lens blur 20",
            Box::new(|t| Filter::LensBlur {
                radius: 20 + t as u32,
            }),
        ),
        (
            "mosaic 16",
            Box::new(|t| Filter::Mosaic {
                size: 16 + t as u32,
            }),
        ),
        (
            "noise",
            Box::new(|t| Filter::Noise {
                amount: 0.2 + 0.05 * t,
            }),
        ),
        (
            "twirl",
            Box::new(|t| Filter::Twirl {
                angle: 90.0 + 10.0 * t,
            }),
        ),
        (
            "wave",
            Box::new(|t| Filter::Wave {
                amplitude: 10.0 + t,
                wavelength: 80.0,
            }),
        ),
    ];
    let restore = |scene: &mut Scene| {
        doc::raster_mut(&mut scene.arena, layer)
            .and_then(sue_core::RasterTile2D::bytes_mut)
            .expect("pixels")
            .copy_from_slice(&original);
    };
    let only = std::env::var("SUE_FRAMES_FILTERS").unwrap_or_default();
    let gpu_only = std::env::var("SUE_FRAMES_GPU_ONLY").is_ok();
    for (name, filter_at) in &filters {
        if !name.contains(only.as_str()) {
            continue;
        }
        if gpu_only {
            filter_on_gpu(scene, gpu, name, filter_at.as_ref());
            continue;
        }
        // Before: everything on the interface thread.
        let (mut cpu, _) = compositor(scene, gpu);
        let (mut on_gpu, _) = gpu_path(scene, gpu);
        let mut frames = Vec::new();
        for frame in 0..4 {
            let mut parts = Parts::default();
            let filter = filter_at(frame as f32);
            let start = Instant::now();
            let mut pixels = original.clone();
            filter.apply(&mut pixels, width, height, None, [0, 0]);
            doc::raster_mut(&mut scene.arena, layer)
                .and_then(sue_core::RasterTile2D::bytes_mut)
                .expect("pixels")
                .copy_from_slice(&pixels);
            parts.other = ms(start);
            let start = Instant::now();
            cpu.refresh(&scene.arena, [0, 0, u32::MAX, u32::MAX]);
            parts.composite = ms(start);
            upload(gpu, &cpu, &mut parts);
            gpu_step(gpu, &mut on_gpu, scene, &mut parts);
            frames.push(parts);
        }
        gpu_done(gpu, on_gpu, scene.size);
        report(&format!("filter {name}: before"), &frames);
        restore(scene);
        // After: the CPU writes in what the worker finished; the GPU
        // draws the preview itself.
        let (mut cpu, _) = compositor(scene, gpu);
        let (mut on_gpu, _) = gpu_path(scene, gpu);
        let gpu_shows = GpuCompositor::previews_filter_on(&filter_at(0.0), scene.size, false);
        let mut frames = Vec::new();
        let (mut part_ms, mut whole_ms) = (Vec::new(), Vec::new());
        for frame in 0..4 {
            let mut parts = Parts::default();
            let filter = filter_at(frame as f32);
            // The worker's part, timed here, then written in.
            let start = Instant::now();
            let part = filter_preview::part(&filter, &original, scene.size, visible, None, [0, 0]);
            if part.is_some() {
                part_ms.push(ms(start));
            }
            let start = Instant::now();
            let mut whole = original.clone();
            filter.apply(&mut whole, width, height, None, [0, 0]);
            whole_ms.push(ms(start));
            let (rect, pixels) = match part {
                Some(pixels) => (visible, pixels),
                None => ([0, 0, width, height], whole),
            };
            let start = Instant::now();
            let row = (rect[2] - rect[0]) as usize * 4;
            let bytes = doc::raster_mut(&mut scene.arena, layer)
                .and_then(|raster| {
                    raster.bytes_mut_in([rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1]])
                })
                .expect("pixels");
            for (y, from) in (rect[1] as usize..rect[3] as usize).zip(pixels.chunks_exact(row)) {
                let at = (y * width as usize + rect[0] as usize) * 4;
                bytes[at..at + row].copy_from_slice(from);
            }
            parts.other = ms(start);
            let start = Instant::now();
            cpu.refresh_rects(&scene.arena, &[rect], Some(layer));
            parts.composite = ms(start);
            upload(gpu, &cpu, &mut parts);
            frames.push(parts);
        }
        restore(scene);
        // The GPU's own preview, over the layer's pixels from before.
        // Drawn in parts, a frame each: the gpu columns add up every frame
        // until the preview shows (the program made before), and the line
        // under them gives the frames and the longest wait for one.
        let mut in_parts = Vec::new();
        if gpu_shows && let (Some(gpu_now), Some(on)) = (gpu.as_mut(), on_gpu.as_mut()) {
            for (frame, parts) in frames.iter_mut().enumerate() {
                let start = Instant::now();
                on.set_filter_preview(Some(LayerFilter::new(layer, filter_at(frame as f32 + 0.5))));
                parts.gpu_ui += ms(start);
                let (mut tries, mut drawn, mut longest) = (0, 0, 0.0_f64);
                let mut first = None;
                loop {
                    let mut timed = Parts::default();
                    let at = Instant::now();
                    gpu_frame(gpu_now, on, scene, &mut timed);
                    let shown = on.filter_preview_shown();
                    if frame > 0 || shown || timed.gpu_wait > 1.0 {
                        first.get_or_insert(at);
                        parts.gpu_ui += timed.gpu_ui;
                        parts.gpu_wait += timed.gpu_wait;
                        longest = longest.max(timed.gpu_wait);
                        drawn += 1;
                    }
                    if shown || tries > 20000 {
                        break;
                    }
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                in_parts.push((drawn, longest, first.map_or(0.0, ms)));
            }
            on.set_filter_preview(None);
        } else {
            for parts in &mut frames {
                parts.gpu_ui = 0.0;
                parts.gpu_wait = 0.0;
            }
        }
        gpu_done(gpu, on_gpu, scene.size);
        report(&format!("filter {name}: after"), &frames);
        if !in_parts.is_empty() {
            let frames: Vec<String> = in_parts
                .iter()
                .map(|(n, _, took)| format!("{n} ({took:.0} ms)"))
                .collect();
            let longest = in_parts.iter().map(|(_, l, _)| *l).fold(0.0, f64::max);
            println!(
                "{:<44} gpu frames to show each (wall time): {}, longest wait {longest:.1} ms",
                "",
                frames.join(", ")
            );
        }
        println!(
            "{:<44} worker beside it: on screen {}, whole layer {:.0} ms{}",
            "",
            if part_ms.is_empty() {
                "(whole only)".to_owned()
            } else {
                format!("{:.0} ms", median(&mut part_ms))
            },
            median(&mut whole_ms),
            if gpu_shows {
                ""
            } else {
                "; the GPU does not draw it"
            }
        );
    }
}

/// The painted layer turned a little more each frame, as Transform's
/// layer redraw does: the layer put back where the piece was and will
/// be, the piece placed through its box, the rectangle composited.
fn transform_case(name: &str, scene: &mut Scene, gpu: &mut Option<Gpu>) {
    use sue_picture::transform;
    let (mut compositor, _) = compositor(scene, gpu);
    let layer = scene.painted;
    let size = scene.size;
    let original = doc::raster(&scene.arena, layer)
        .and_then(sue_core::RasterTile2D::bytes)
        .expect("pixels")
        .to_vec();
    let (rect, piece, rest) = transform::lift(&original, size[0], size[1], None).expect("a piece");
    let piece_size = [rect[2] - rect[0], rect[3] - rect[1]];
    let center = [
        (rect[0] + rect[2]) as f32 / 2.0,
        (rect[1] + rect[3]) as f32 / 2.0,
    ];
    let mut shown: Option<[u32; 4]> = None;
    let mut frames = Vec::new();
    for frame in 1..=12 {
        let mut parts = Parts::default();
        let quad = transform::rotated(
            center,
            piece_size[0] as f32,
            piece_size[1] as f32,
            [1.0, 1.0],
            frame as f32 * 0.02,
        );
        let start = Instant::now();
        let reach = transform::reach(&quad, size).expect("on the layer");
        let dirty = shown.map_or(reach, |old| {
            [
                old[0].min(reach[0]),
                old[1].min(reach[1]),
                old[2].max(reach[2]),
                old[3].max(reach[3]),
            ]
        });
        let bytes = doc::raster_mut(&mut scene.arena, layer)
            .and_then(sue_core::RasterTile2D::bytes_mut)
            .expect("pixels");
        let stride = size[0] as usize * 4;
        for y in dirty[1]..dirty[3] {
            let from = y as usize * stride + dirty[0] as usize * 4;
            let to = y as usize * stride + dirty[2] as usize * 4;
            bytes[from..to].copy_from_slice(&rest[from..to]);
        }
        transform::place_into(
            bytes,
            size,
            &piece,
            piece_size,
            &quad,
            transform::Interpolation::Smooth,
            dirty,
        );
        shown = Some(reach);
        parts.other = ms(start);
        let start = Instant::now();
        compositor.refresh(&scene.arena, dirty);
        parts.composite = ms(start);
        upload(gpu, &compositor, &mut parts);
        frames.push(parts);
    }
    report(name, &frames);
}

// ---------------------------------------------------------------------
// The benchmark
// ---------------------------------------------------------------------

#[test]
#[ignore = "a benchmark: seconds of painting and compositing on big pictures"]
fn frame_costs() {
    let only = std::env::var("SUE_FRAMES_CASES").unwrap_or_default();
    let wanted = |case: &str| only.is_empty() || only.split(',').any(|w| case.contains(w));
    let counts: Vec<(usize, bool)> = std::env::var("SUE_FRAMES_LAYERS")
        .unwrap_or_else(|_| "1,20,20fx,100".to_owned())
        .split(',')
        .filter_map(|n| {
            let n = n.trim();
            let dressed = n.ends_with("fx");
            let n = n.trim_end_matches("fx").parse().ok()?;
            Some((n, dressed))
        })
        .collect();
    let pool = Arc::new(JobPool::for_this_machine());
    share_pool(&pool);
    let mut gpu = Gpu::open();
    println!(
        "{} threads; uploads to {}",
        pool.threads(),
        gpu.as_ref()
            .map_or("no GPU".to_owned(), |gpu| gpu.context.adapter_label())
    );
    // The programs made the first time in this process, before anything
    // else asks for them (what a launch pays once): the compositor's
    // plain one, the one with the extras, the 3D one and the filters'.
    if let Some(gpu) = gpu.as_mut()
        && let Some(canvas) = gpu.painter.canvas_gpu()
    {
        use sue_picture::composite::gpu::{program_key, program_with};
        for (extra, name) in [(false, "plain"), (true, "with the extras")] {
            let start = Instant::now();
            let made = canvas.program(program_key(true, extra), &program_with(true, extra));
            println!(
                "compositor program ({name}) made in {:.0} ms{}",
                ms(start),
                made.err()
                    .map(|error| format!(" (failed: {error})"))
                    .unwrap_or_default()
            );
        }
        let start = Instant::now();
        while matches!(
            canvas.mesh_ready(
                sue_picture::three::gpu::PROGRAM_KEY,
                sue_picture::three::gpu::PROGRAM,
                16
            ),
            Ok(false)
        ) {
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("3D program made in {:.0} ms", ms(start));
        // The filter programs as `composite::gpu::filter` makes them.
        let text = include_str!("../src/filters.wgsl");
        let mut parts = text.split("\n//// ");
        let shared = parts.next().unwrap_or_default();
        let filters: Vec<String> = parts.map(|part| format!("{shared}\n// {part}")).collect();
        let start = Instant::now();
        let mut ready = vec![false; filters.len()];
        while !ready.iter().all(|done| *done) {
            for (index, text) in filters.iter().enumerate() {
                if !ready[index] {
                    ready[index] = !matches!(
                        canvas.filter_ready(0x5375_655f_6669_6c80 + index as u64, text),
                        Ok(false)
                    );
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        println!(
            "{} filter programs made in {:.0} ms",
            filters.len(),
            ms(start)
        );
    }
    let size = [4000, 3000];
    for &(count, dressed) in &counts {
        let start = Instant::now();
        let mut picture = scene(size, count);
        if dressed {
            dress(&mut picture);
        }
        let made = ms(start);
        let (_, first) = compositor(&picture, &mut gpu);
        let (on_gpu, gpu_first) = gpu_path(&picture, &mut gpu);
        let gpu_memory = gpu_done(&mut gpu, on_gpu, picture.size);
        println!(
            "\n== 4000x3000, {count} layers{} (made in {made:.0} ms; first full composite {first:.1} ms; \
             on the GPU {gpu_first:.1} ms, {} MB)",
            if dressed {
                " with tones, a gradient and a hue correction"
            } else {
                ""
            },
            gpu_memory >> 20
        );
        header();
        if wanted("first") {
            first_case("first composite on the GPU", &picture, &mut gpu);
        }
        if wanted("stroke") {
            for (name, id, size) in [
                ("pen 8", "sue.pen.g_pen", 8.0),
                ("soft airbrush 300", "sue.airbrush.soft", 300.0),
                ("oil mixing 300", "sue.brush.oil_paint", 300.0),
                ("watercolor 300", "sue.brush.round_watercolor", 300.0),
            ] {
                stroke_case(
                    &format!("stroke {name}"),
                    &mut picture,
                    &brush(id, size),
                    &pool,
                    &mut gpu,
                );
            }
        }
        if wanted("pen-down") {
            pen_down_case(
                "pen down right after a layer change",
                &mut picture,
                &pool,
                &mut gpu,
            );
        }
        if wanted("layer") {
            let target = picture.painted;
            layer_case(
                "layer opacity drag",
                &mut picture,
                20,
                &mut gpu,
                |arena, frame| {
                    let opacity = 1.0 - 0.02 * (frame as f64 + 1.0);
                    apply(arena, SetProperty::new(target, picture::OPACITY, opacity));
                },
            );
            layer_case(
                "layer visibility toggle",
                &mut picture,
                6,
                &mut gpu,
                |arena, frame| {
                    apply(
                        arena,
                        SetProperty::new(target, picture::VISIBLE, frame % 2 == 1),
                    );
                },
            );
            layer_case("layer move", &mut picture, 20, &mut gpu, |arena, frame| {
                apply(
                    arena,
                    SetProperty::new(target, picture::X, (frame as i64 + 1) * 4),
                );
            });
            apply(
                &mut picture.arena,
                SetProperty::new(target, picture::X, 0_i64),
            );
        }
        if wanted("view") {
            view_case("view pan, zoom, rotate", &picture, &mut gpu);
        }
        if wanted("camera") {
            camera_case("camera moving (playback)", &picture, &mut gpu);
        }
        if wanted("filter") {
            filter_case(&mut picture, &mut gpu);
        }
        if wanted("transform") {
            transform_case("transform drag (rotate layer)", &mut picture, &mut gpu);
        }
    }
    if wanted("3d") {
        println!();
        header();
        for size in [[1600, 1200], [4000, 3000]] {
            three_case(size, &mut gpu);
        }
    }
}
