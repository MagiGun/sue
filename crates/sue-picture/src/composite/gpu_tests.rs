//! The GPU compositor against the CPU one: every blend mode as a layer's
//! and as a folder's, with opacity, clipping, masks, Through and isolated
//! folders, paper and fill layers, pages kept and sent again, and what
//! the GPU leaves to the CPU. Each test says so and passes when this
//! machine has no GPU; `SUE_GPU` (`integrated`, `discrete`) and
//! `WGPU_BACKEND` (`dx12`, `vulkan`, `gl`) pick the one tested.

use std::sync::{Mutex, OnceLock};

use sue_core::{Arena, Color, EntityId, PixelFormat, RasterTile2D, UndoStack};
use sue_model::{BlendMode, picture};
use sue_platform::{CanvasGpu, GpuCanvas, GpuContext, PAGE};

use super::gpu::{GpuCompositor, GpuRenderError};
use super::{RenderOptions, render_view};
use crate::doc::{self, NewPicture};

struct TestGpu {
    _gpu: GpuContext,
    canvas: GpuCanvas,
    compositor: GpuCompositor,
}

/// The GPU the tests share, made once a process (and never dropped, so
/// nothing of it runs while the process ends).
static GPU: OnceLock<Mutex<Option<TestGpu>>> = OnceLock::new();

/// Runs `work` on the GPU, or says there is none and gives `None`.
pub(super) fn with_gpu<R>(work: impl FnOnce(&mut GpuCanvas, &mut GpuCompositor) -> R) -> Option<R> {
    let gpu = GPU.get_or_init(|| {
        Mutex::new(match GpuContext::headless_for_tests() {
            Ok(gpu) => {
                println!("GPU compositor on {}", gpu.adapter_label());
                let canvas = GpuCanvas::new(&gpu);
                Some(TestGpu {
                    _gpu: gpu,
                    canvas,
                    compositor: GpuCompositor::new(1),
                })
            }
            Err(error) => {
                println!("skipped on the GPU: no GPU adapter to test on ({error})");
                None
            }
        })
    });
    let mut gpu = gpu
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match gpu.as_mut() {
        Some(gpu) => Some(work(&mut gpu.canvas, &mut gpu.compositor)),
        None => {
            println!("skipped on the GPU: no GPU adapter to test on");
            None
        }
    }
}

/// Runs `work` on a canvas of its own on the test GPU (for what changes
/// the canvas's settings).
pub(super) fn with_own_canvas<R>(work: impl FnOnce(&mut GpuCanvas) -> R) -> Option<R> {
    with_gpu(|_, _| ())?;
    let gpu = GPU.get()?;
    let gpu = gpu
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut canvas = GpuCanvas::new(&gpu.as_ref()?._gpu);
    Some(work(&mut canvas))
}

/// [`with_own_canvas`] for what draws a lot: not on a GPU the system
/// draws itself (where it takes many minutes) unless `SUE_GPU` asks for
/// that one.
pub(super) fn with_quick_canvas<R>(work: impl FnOnce(&mut GpuCanvas) -> R) -> Option<R> {
    with_gpu(|_, _| ())?;
    let slow = GPU.get()?.lock().is_ok_and(|gpu| {
        gpu.as_ref()
            .is_some_and(|gpu| gpu._gpu.is_drawn_by_system())
    });
    if slow && std::env::var("SUE_GPU").as_deref() != Ok("software") {
        println!("skipped on the GPU: too slow for this test");
        return None;
    }
    with_own_canvas(work)
}

/// `rect` of `picture` composited on the GPU, straight RGBA8.
pub(super) fn gpu_render(
    arena: &Arena,
    picture: EntityId,
    rect: [u32; 4],
) -> Option<Result<Vec<u8>, GpuRenderError>> {
    with_gpu(|canvas, compositor| {
        compositor.render(canvas, arena, picture, RenderOptions::default(), None)?;
        Ok(canvas.read(1, rect)?)
    })
}

/// The largest difference of a channel between `a` and `b`, and how
/// many pixels differ by more than 1.
pub(super) fn differences(a: &[u8], b: &[u8]) -> (u8, usize) {
    let mut most = 0;
    let mut over = 0;
    for (p, q) in a.chunks(4).zip(b.chunks(4)) {
        let d = p
            .iter()
            .zip(q)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0);
        most = most.max(d);
        if d > 1 {
            over += 1;
        }
    }
    (most, over)
}

/// Checks that the GPU draws `rect` of `picture` as the CPU does, to
/// within 1 a channel (for the folder tests); nothing without a GPU.
pub(super) fn agrees(arena: &Arena, picture: EntityId, rect: [u32; 4]) {
    let Some(gpu) = gpu_render(arena, picture, rect) else {
        return;
    };
    let gpu = gpu.expect("the GPU draws it");
    let cpu = render_view(arena, picture, rect, RenderOptions::default(), None);
    let (most, _) = differences(&cpu, &gpu);
    assert!(
        most <= 1,
        "the GPU differs by {most}:\n cpu {cpu:?}\n gpu {gpu:?}"
    );
}

pub(super) fn picture(
    width: u32,
    height: u32,
    paper: Option<Color>,
) -> (Arena, EntityId, UndoStack<Arena>) {
    let mut arena = Arena::new();
    let mut history = UndoStack::new();
    let (edit, picture) = doc::create(&NewPicture {
        width,
        height,
        paper,
        ..NewPicture::default()
    })
    .unwrap();
    history.apply(&mut arena, edit).unwrap();
    let first = doc::layers(&arena, picture)
        .into_iter()
        .find(|info| info.kind == picture::LayerKind::Raster)
        .unwrap()
        .id;
    history
        .apply(
            &mut arena,
            doc::Edit::new("Delete").then(doc::delete(first)),
        )
        .unwrap();
    (arena, picture, history)
}

/// A number from `seed` and a pixel, the same every run.
fn hash(seed: u32, x: u32, y: u32) -> u32 {
    let mut h = seed
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(x.wrapping_mul(0x85eb_ca6b))
        .wrapping_add(y.wrapping_mul(0xc2b2_ae35));
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// A byte from `h`, often one of the values where modes change course
/// (0, 127, 128, 255).
fn byte(h: u32) -> u8 {
    match h % 10 {
        0 => 0,
        1 => 255,
        2 => 128,
        3 => 127,
        _ => (h >> 8) as u8,
    }
}

/// A layer of noise over the whole picture, or only where `inside` says.
pub(super) fn noise(
    arena: &mut Arena,
    history: &mut UndoStack<Arena>,
    picture: EntityId,
    seed: u32,
    inside: impl Fn(u32, u32) -> bool,
) -> EntityId {
    let [width, height] = picture::size(arena.get_by_id(picture).unwrap()).unwrap();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            if inside(x, y) {
                for channel in 0..4 {
                    pixels.push(byte(hash(seed * 4 + channel, x, y)));
                }
            } else {
                pixels.extend_from_slice(&[0; 4]);
            }
        }
    }
    let raster = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).unwrap();
    let (spawn, id) =
        doc::add_layer_pixels(arena, picture, None, format!("Noise {seed}"), raster).unwrap();
    history
        .apply(arena, doc::Edit::new("Add").then(spawn))
        .unwrap();
    id
}

pub(super) fn set(
    arena: &mut Arena,
    history: &mut UndoStack<Arena>,
    id: EntityId,
    key: &str,
    value: impl Into<sue_core::Value>,
) {
    history.apply(arena, doc::set(id, key, value)).unwrap();
}

/// The modes whose answer jumps at a threshold (two values that differ by
/// a rounding fall on either side of it), and how many pixels in a
/// thousand may differ by more than 1 there.
const THRESHOLDS: [BlendMode; 3] = [
    BlendMode::HardMix,
    BlendMode::DarkerColor,
    BlendMode::LighterColor,
];
const THRESHOLD_CEILING_PER_MILLE: usize = 1;

/// Compares the GPU with the CPU on `rect` for `mode`; prints what it
/// found.
pub(super) fn compare(
    what: &str,
    mode: BlendMode,
    arena: &Arena,
    picture: EntityId,
    rect: [u32; 4],
) -> Option<(u8, usize)> {
    let gpu = gpu_render(arena, picture, rect)?.expect("the GPU draws it");
    let cpu = render_view(arena, picture, rect, RenderOptions::default(), None);
    let (most, over) = differences(&cpu, &gpu);
    println!("{what:>7} {:<14} most {most}, over 1: {over}", mode.label());
    let pixels = cpu.len() / 4;
    if THRESHOLDS.contains(&mode) {
        assert!(
            over * 1000 <= pixels * THRESHOLD_CEILING_PER_MILLE,
            "{what} {mode:?}: {over} of {pixels} pixels differ by more than 1"
        );
    } else {
        assert!(most <= 1, "{what} {mode:?}: differs by {most}");
    }
    Some((most, over))
}

#[test]
fn every_blend_mode_of_a_layer_matches_the_cpu() {
    // Larger than a tile, with the top layer moved so it reads 2 by 2
    // pages in each tile and hangs off the top.
    let (width, height) = (300, 270);
    let mut over = 0;
    for mode in BlendMode::ALL {
        let (mut arena, picture, mut history) = picture(width, height, None);
        noise(&mut arena, &mut history, picture, 1, |_, _| true);
        let top = noise(&mut arena, &mut history, picture, 2, |x, y| {
            (x + y) % 97 != 0
        });
        set(&mut arena, &mut history, top, picture::X, 37_i64);
        set(&mut arena, &mut history, top, picture::Y, -19_i64);
        set(&mut arena, &mut history, top, picture::BLEND, mode.name());
        set(&mut arena, &mut history, top, picture::OPACITY, 0.8);
        let Some((_, count)) = compare("layer", mode, &arena, picture, [0, 0, width, height])
        else {
            return;
        };
        over += count;
    }
    println!("pixels over 1 in all modes: {over}");
}

#[test]
fn every_blend_mode_of_a_folder_matches_the_cpu() {
    // On paper: a folder of the mode with a mask, holding a layer and one
    // clipped to it in the same mode, and a fill layer through it all.
    let (width, height) = (290, 280);
    for mode in BlendMode::ALL {
        let (mut arena, picture, mut history) =
            picture(width, height, Some(Color::srgb8(240, 230, 200)));
        noise(&mut arena, &mut history, picture, 3, |x, _| x % 50 < 40);
        let inner = noise(&mut arena, &mut history, picture, 4, |x, y| {
            (x / 30 + y / 30) % 3 != 0
        });
        let clipped = noise(&mut arena, &mut history, picture, 5, |_, _| true);
        set(&mut arena, &mut history, clipped, picture::CLIP, true);
        set(
            &mut arena,
            &mut history,
            clipped,
            picture::BLEND,
            mode.name(),
        );
        set(&mut arena, &mut history, clipped, picture::X, -11_i64);
        let (edit, folder) = doc::new_folder(&arena, picture, Some(clipped), true);
        history.apply(&mut arena, edit).unwrap();
        for member in [inner, clipped] {
            if doc::folder_of(&arena, member) != Some(folder) {
                let into = doc::set_folder(&arena, member, Some(folder)).unwrap();
                history.apply(&mut arena, into).unwrap();
            }
        }
        set(
            &mut arena,
            &mut history,
            folder,
            picture::BLEND,
            mode.name(),
        );
        set(&mut arena, &mut history, folder, picture::OPACITY, 0.9);
        let (edit, _) =
            doc::new_mask(&arena, folder, |x, y| ((x + 2 * y) % 256) as f32 / 255.0).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let (edit, fill) = doc::new_fill_layer(
            &arena,
            picture,
            None,
            "Fill",
            Color {
                alpha: 0.4,
                ..Color::srgb8(30, 90, 200)
            },
        );
        history.apply(&mut arena, edit).unwrap();
        set(&mut arena, &mut history, fill, picture::BLEND, mode.name());
        if compare("folder", mode, &arena, picture, [0, 0, width, height]).is_none() {
            return;
        }
    }
}

#[test]
fn through_folders_corrections_and_layer_colors_match_the_cpu() {
    let (width, height) = (300, 260);
    let (mut arena, picture, mut history) =
        picture(width, height, Some(Color::srgb8(255, 255, 255)));
    noise(&mut arena, &mut history, picture, 6, |_, _| true);
    // A Multiply layer in a Through folder at 70% with a mask, inside a
    // Screen folder.
    let gray = noise(&mut arena, &mut history, picture, 7, |x, y| {
        let (dx, dy) = (x as f32 - 150.0, y as f32 - 130.0);
        dx.hypot(dy) < 100.0
    });
    set(&mut arena, &mut history, gray, picture::BLEND, "multiply");
    let (edit, through) = doc::new_folder(&arena, picture, Some(gray), true);
    history.apply(&mut arena, edit).unwrap();
    set(&mut arena, &mut history, through, picture::OPACITY, 0.7);
    let (edit, _) = doc::new_mask(&arena, through, |_, y| 1.0 - y as f32 / 260.0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, screen) = doc::new_folder(&arena, picture, Some(through), true);
    history.apply(&mut arena, edit).unwrap();
    set(&mut arena, &mut history, screen, picture::BLEND, "screen");
    // An Invert correction with a mask, and a layer with a layer color
    // and a sub color, clipped.
    let (edit, invert) = doc::new_correction(&arena, picture, Some(screen), "Invert", "invert");
    history.apply(&mut arena, edit).unwrap();
    let (edit, _) = doc::new_mask(&arena, invert, |x, _| if x < 150 { 1.0 } else { 0.3 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let ink = noise(&mut arena, &mut history, picture, 8, |x, _| x % 7 != 0);
    set(&mut arena, &mut history, ink, crate::effects::COLOR, true);
    set(
        &mut arena,
        &mut history,
        ink,
        crate::effects::COLOR_VALUE,
        Color::srgb8(200, 20, 20),
    );
    set(
        &mut arena,
        &mut history,
        ink,
        crate::effects::COLOR_SUB,
        Color::srgb8(20, 200, 220),
    );
    set(&mut arena, &mut history, ink, picture::CLIP, true);
    set(&mut arena, &mut history, ink, picture::OPACITY, 0.6);
    compare(
        "through",
        BlendMode::Normal,
        &arena,
        picture,
        [0, 0, width, height],
    );
    // Part of it, at an odd place.
    compare(
        "part",
        BlendMode::Normal,
        &arena,
        picture,
        [13, 7, 271, 259],
    );
}

#[test]
fn only_the_tiles_that_changed_go_up_again() {
    let (width, height) = (600, 300);
    let (mut arena, picture, mut history) = picture(width, height, None);
    let layer = noise(&mut arena, &mut history, picture, 9, |x, _| x < 500);
    // A compositor of its own, so the other tests' pictures do not count.
    let mut own = GpuCompositor::new(5);
    let pages = |own: &mut GpuCompositor, arena: &Arena| {
        with_gpu(|canvas, _| {
            own.render(canvas, arena, picture, RenderOptions::default(), None)
                .expect("the GPU draws it");
            own.memory() / u64::from(PAGE * PAGE * 4)
        })
    };
    let Some(used) = pages(&mut own, &arena) else {
        return;
    };
    // 3 by 2 tiles, the last column empty.
    assert_eq!(used, 4);
    // One pixel painted: one tile changes, and the picture still agrees.
    let mut raster = doc::raster(&arena, layer).unwrap().clone();
    raster.bytes_mut().unwrap()[(10 * width as usize + 290) * 4..][..4]
        .copy_from_slice(&[1, 2, 3, 255]);
    history
        .apply(
            &mut arena,
            doc::Edit::new("Paint")
                .then(sue_core::txn::ReplaceComponent::new(layer, raster, "Paint")),
        )
        .unwrap();
    compare(
        "painted",
        BlendMode::Normal,
        &arena,
        picture,
        [0, 0, width, height],
    );
    assert_eq!(pages(&mut own, &arena), Some(4));
    // Hidden, the layer's pages are kept while they fit, so showing it
    // again sends nothing.
    set(&mut arena, &mut history, layer, picture::VISIBLE, false);
    agrees(&arena, picture, [0, 0, width, height]);
    assert_eq!(pages(&mut own, &arena), Some(4));
    let sent = own.pages_sent();
    set(&mut arena, &mut history, layer, picture::VISIBLE, true);
    assert_eq!(pages(&mut own, &arena), Some(4));
    assert_eq!(own.pages_sent(), sent, "nothing sent again");
    // Past the budget, what is not shown goes first.
    set(&mut arena, &mut history, layer, picture::VISIBLE, false);
    with_gpu(|canvas, _| {
        let budget = canvas.budget();
        canvas.set_budget(u64::from(PAGE * PAGE * 4) * 2);
        own.render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("the GPU draws it");
        canvas.set_budget(budget);
    });
    assert_eq!(own.memory(), 0);
    with_gpu(|canvas, _| {
        own.release(canvas);
        canvas.free_canvas(5);
    });
}

#[test]
fn every_mode_has_its_own_number() {
    let mut codes: Vec<u32> = BlendMode::ALL
        .iter()
        .map(|mode| super::gpu::mode_code(*mode))
        .collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), BlendMode::ALL.len());
    assert_eq!(
        super::gpu::mode_code(BlendMode::Through),
        super::gpu::mode_code(BlendMode::Normal)
    );
}

// ---------------------------------------------------------------------
// A stroke being painted
// ---------------------------------------------------------------------

fn brush(id: &str, size: f32) -> sue_brush::worker::Brush {
    use sue_brush::paint::{Behaviours, PaperChoice, Resources};
    let mut preset = sue_brush::presets::find(id).expect("a built-in brush");
    preset.set(sue_model::brush::param::SIZE, size);
    let behaviours = Behaviours::from_preset(&preset);
    let paper = behaviours
        .texture
        .as_ref()
        .and_then(|texture| match &texture.paper {
            PaperChoice::Builtin(name) => sue_brush::texture::Paper::builtin(name),
            PaperChoice::Picture(_) => None,
        });
    let resources = Resources {
        paper: paper.map(std::sync::Arc::new),
        ..Resources::default()
    };
    sue_brush::worker::Brush::new(preset, [0.12, 0.2, 0.55]).with(resources, [0.9, 0.6, 0.1])
}

/// A wavy stroke across a picture of `size`, pressing in and out, and its
/// lift as the last sample.
fn wavy(size: [u32; 2]) -> Vec<sue_brush::input::Sample> {
    use sue_brush::input::{Kind, Sample};
    let count = 90;
    let mut samples: Vec<Sample> = (0..=count)
        .map(|i| {
            let t = i as f32 / count as f32;
            let x = 20.0 + t * (size[0] as f32 - 40.0);
            let y = size[1] as f32 / 2.0 + 70.0 * (t * 9.0).sin();
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            Sample::new(kind, [x, y], 1.0 + f64::from(t)).pressing(0.6 + 0.35 * (t * 7.0).sin())
        })
        .collect();
    let last = samples[samples.len() - 1];
    samples.push(Sample::new(Kind::Up, last.pos, last.time + 0.01));
    samples
}

/// The picture as the CPU compositor shows it (over the checkerboard),
/// with `live` on its layer.
pub(super) fn cpu_shown(
    arena: &Arena,
    picture: EntityId,
    live: Option<std::sync::Arc<dyn super::LiveStroke>>,
) -> Vec<u8> {
    let mut compositor = super::Compositor::new(picture);
    compositor.set_live(arena, live);
    compositor.sync(arena);
    compositor.display().0.to_vec()
}

/// The GPU's screen image of `picture` with `live`, through `shown`.
pub(super) fn gpu_shown(
    canvas: &mut GpuCanvas,
    shown: &mut GpuCompositor,
    arena: &Arena,
    picture: EntityId,
    size: [u32; 2],
) -> Vec<u8> {
    shown
        .render(canvas, arena, picture, RenderOptions::default(), None)
        .expect("the GPU draws it");
    canvas
        .read(shown.canvas(), [0, 0, size[0], size[1]])
        .expect("read")
}

/// Paints a stroke with brush `id` on a layer in the middle of a stack
/// (moved, with a mask, a layer clipped to it, a Multiply layer above),
/// and compares the GPU's screen image with the CPU's while the pen is
/// down, after the lift, and after an undo and a redo of the stroke.
fn live_case(id: &str, size: f32, keep_alpha: bool) {
    live_case_with(id, size, keep_alpha, |_, _, _| {});
}

/// [`live_case`] with `dress` done to the painted layer first.
pub(super) fn live_case_with(
    id: &str,
    size: f32,
    keep_alpha: bool,
    dress: impl Fn(&mut Arena, &mut UndoStack<Arena>, EntityId),
) {
    use sue_brush::worker::{Canvas, Stroke};
    let picture_size = [300, 260];
    let (mut arena, picture, mut history) = picture(
        picture_size[0],
        picture_size[1],
        Some(Color::srgb8(250, 248, 240)),
    );
    noise(&mut arena, &mut history, picture, 11, |x, _| x % 90 < 60);
    let layer = noise(&mut arena, &mut history, picture, 12, |x, y| {
        (x / 40 + y / 40) % 2 == 0
    });
    set(&mut arena, &mut history, layer, picture::X, 21_i64);
    set(&mut arena, &mut history, layer, picture::Y, -13_i64);
    let (edit, _) = doc::new_mask(&arena, layer, |x, _| if x < 200 { 1.0 } else { 0.4 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    dress(&mut arena, &mut history, layer);
    let clipped = noise(&mut arena, &mut history, picture, 13, |_, y| y % 50 < 25);
    set(&mut arena, &mut history, clipped, picture::CLIP, true);
    set(&mut arena, &mut history, clipped, picture::OPACITY, 0.5);
    let multiply = noise(&mut arena, &mut history, picture, 14, |x, y| {
        (x + y) % 70 < 30
    });
    set(
        &mut arena,
        &mut history,
        multiply,
        picture::BLEND,
        "multiply",
    );
    let snapshot = doc::raster(&arena, layer).cloned();
    let mut settings = sue_brush::input::Settings::new(sue_brush::input::Device::Pen);
    settings.seed = 0x5EED_0090;
    let mut stroke = Stroke::on(
        &brush(id, size),
        settings,
        2,
        Canvas {
            snapshot,
            keep_alpha,
            ..Canvas::default()
        },
    );
    let samples = wavy(picture_size);
    let (body, up) = samples.split_at(samples.len() - 1);
    let (first, rest) = body.split_at(body.len() / 2);
    let mut queue: std::collections::VecDeque<_> = first.iter().copied().collect();
    stroke.update(&mut queue, None, None).expect("laid");
    let _ = stroke.take_dirty();
    let live: std::sync::Arc<dyn super::LiveStroke> =
        std::sync::Arc::new(super::BrushLive::new(layer, stroke.live()));
    let all = [0, 0, picture_size[0], picture_size[1]];
    let checked = with_gpu(|canvas, _| {
        let mut shown = GpuCompositor::shown(2);
        let mut compare = |what: &str,
                           arena: &Arena,
                           live: Option<std::sync::Arc<dyn super::LiveStroke>>,
                           shown: &mut GpuCompositor,
                           changed: &[[u32; 4]]| {
            shown.set_live(live.clone());
            shown.live_changed(changed);
            let gpu = gpu_shown(canvas, shown, arena, picture, picture_size);
            let cpu = cpu_shown(arena, picture, live);
            let (most, over) = differences(&cpu, &gpu);
            println!("{id:<28} {what:<10} most {most}, over 1: {over}");
            assert!(most <= 1, "{id} {what}: differs by {most}");
        };
        compare("pen down", &arena, Some(live.clone()), &mut shown, &[all]);
        // Painted on for more frames: only the tiles the brush says
        // changed are read again, as the canvas tells it.
        queue.extend(rest.iter().copied());
        stroke.update(&mut queue, None, None).expect("laid");
        let changed: Vec<[u32; 4]> = stroke
            .take_dirty()
            .iter()
            .map(|key| {
                let [x, y] = key.origin();
                let at = |v: i32| v.max(0) as u32;
                [at(x + 21), at(y - 13), at(x + 21 + 64), at(y - 13 + 64)]
            })
            .collect();
        compare("more", &arena, Some(live.clone()), &mut shown, &changed);
        // The lift: merged into the layer, the stroke let go.
        queue.extend(up.iter().copied());
        stroke.update(&mut queue, None, None).expect("laid");
        stroke.let_go_of_layer();
        let before = doc::raster(&arena, layer).cloned().unwrap();
        stroke
            .commit(
                doc::raster_mut(&mut arena, layer).unwrap(),
                [0, 0],
                layer,
                "Stroke",
            )
            .expect("merged");
        stroke.live().end();
        compare("lift", &arena, None, &mut shown, &[]);
        // Undone and done again right after.
        history
            .apply(
                &mut arena,
                doc::Edit::new("Undo")
                    .then(sue_core::txn::ReplaceComponent::new(layer, before, "Undo")),
            )
            .unwrap();
        compare("undo", &arena, None, &mut shown, &[]);
        history.undo(&mut arena).unwrap();
        compare("redo", &arena, None, &mut shown, &[]);
        shown.release(canvas);
        canvas.free_canvas(2);
    });
    if checked.is_none() {
        println!("skipped: {id}");
    }
}

#[test]
fn a_pen_stroke_shows_on_the_gpu_as_on_the_cpu() {
    live_case("sue.pen.g_pen", 8.0, false);
}

#[test]
fn a_soft_airbrush_stroke_shows_on_the_gpu_as_on_the_cpu() {
    live_case("sue.airbrush.soft", 120.0, false);
}

#[test]
fn a_mixing_stroke_shows_on_the_gpu_as_on_the_cpu() {
    live_case("sue.brush.oil_paint", 80.0, false);
}

#[test]
fn a_watercolor_stroke_shows_on_the_gpu_as_on_the_cpu() {
    live_case("sue.brush.round_watercolor", 80.0, false);
}

#[test]
fn an_eraser_stroke_shows_on_the_gpu_as_on_the_cpu() {
    live_case("sue.eraser.hard", 40.0, false);
}

#[test]
fn a_stroke_on_locked_transparency_shows_on_the_gpu_as_on_the_cpu() {
    live_case("sue.pen.g_pen", 30.0, true);
}

// ---------------------------------------------------------------------
// The CPU compositor handing the screen over and taking it back
// ---------------------------------------------------------------------

#[test]
fn a_parked_compositor_follows_the_version_and_comes_back_exact() {
    let (mut arena, picture, mut history) = picture(300, 200, Some(Color::srgb8(240, 240, 240)));
    let layer = noise(&mut arena, &mut history, picture, 21, |x, _| x % 70 < 40);
    let mut compositor = super::Compositor::new(picture);
    compositor.sync(&arena);
    let (_, _, before) = compositor.display();
    compositor.park();
    assert!(compositor.is_parked());
    // Nothing changed: the version stays.
    assert!(!compositor.sync(&arena));
    assert_eq!(compositor.display().2, before);
    // A change moves the version on without compositing.
    set(&mut arena, &mut history, layer, picture::OPACITY, 0.3);
    let stale = compositor.display().0.to_vec();
    assert!(compositor.sync(&arena));
    assert_ne!(compositor.display().2, before);
    assert_eq!(compositor.display().0, &stale[..]);
    // Refreshes are kept for whoever shows the picture.
    compositor.refresh(&arena, [1, 2, 3, 4]);
    assert_eq!(compositor.take_parked_changes(), vec![[1, 2, 3, 4]]);
    // A new size is followed, blank.
    let edit = doc::resize_canvas(&arena, picture, [320, 210], [0, 0]).unwrap();
    history.apply(&mut arena, edit).unwrap();
    compositor.sync(&arena);
    assert_eq!(compositor.display().1, [320, 210]);
    // Taken back, the screen image is the picture's, whole.
    compositor.unpark();
    compositor.sync(&arena);
    let fresh = cpu_shown(&arena, picture, None);
    assert_eq!(compositor.display().0, &fresh[..]);
    // And a picture shown on the GPU and then the CPU again agrees.
    history.undo(&mut arena).unwrap();
    compositor.sync(&arena);
    assert_eq!(
        compositor.display().0,
        &cpu_shown(&arena, picture, None)[..]
    );
}

#[test]
fn shown_pixel_is_the_cpu_screen_pixel() {
    let (mut arena, picture, mut history) = picture(200, 150, None);
    let layer = noise(&mut arena, &mut history, picture, 31, |x, y| {
        (x + y) % 9 < 5
    });
    set(&mut arena, &mut history, layer, picture::OPACITY, 0.6);
    let mut compositor = super::Compositor::new(picture);
    compositor.sync(&arena);
    for (x, y) in [(0, 0), (7, 3), (199, 149), (100, 75), (13, 140)] {
        assert_eq!(
            super::shown_pixel(&arena, picture, x, y, RenderOptions::default(), None),
            compositor.pixel(x, y),
            "at {x}, {y}"
        );
    }
    assert_eq!(
        super::shown_pixel(&arena, picture, 200, 0, RenderOptions::default(), None),
        None
    );
}

#[test]
fn a_picture_past_the_budget_is_left_to_the_cpu_and_not_sent_again() {
    let (mut arena, picture, mut history) = picture(600, 300, None);
    noise(&mut arena, &mut history, picture, 41, |_, _| true);
    let layer = noise(&mut arena, &mut history, picture, 42, |_, _| true);
    noise(&mut arena, &mut history, picture, 44, |x, y| {
        (x + y) % 5 < 3
    });
    with_own_canvas(|canvas| {
        // Less room than one layer's six pages.
        canvas.set_budget(u64::from(PAGE * PAGE * 4) * 4);
        let mut compositor = GpuCompositor::shown(3);
        let first = compositor.render(canvas, &arena, picture, RenderOptions::default(), None);
        assert_eq!(
            first,
            Err(GpuRenderError::Unsupported("pictures this large"))
        );
        assert_eq!(compositor.memory(), 0, "its pages are given back");
        assert_eq!(canvas.pages_used(sue_platform::PageKind::Color), 0);
        // The same layers are not sent again.
        let again = compositor.render(canvas, &arena, picture, RenderOptions::default(), None);
        assert_eq!(
            again,
            Err(GpuRenderError::Unsupported("pictures this large"))
        );
        assert_eq!(canvas.pages_used(sue_platform::PageKind::Color), 0);
        // Room for 14 pages: not the three layers (18), so the lower two
        // are baked into one layer and the top one stays its own.
        canvas.set_budget(u64::from(PAGE * PAGE * 4) * 14);
        set(&mut arena, &mut history, layer, picture::OPACITY, 0.5);
        let mut compositor = GpuCompositor::shown(3);
        compositor
            .render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("it fits now");
        assert_eq!(compositor.memory(), u64::from(PAGE * PAGE * 4) * 12);
        let gpu = canvas.read(3, [0, 0, 600, 300]).expect("read");
        let (most, _) = differences(&gpu, &cpu_shown(&arena, picture, None));
        assert!(most <= 1, "differs by {most}");
        compositor.release(canvas);
    });
}

#[test]
fn a_compositor_that_forgot_a_lost_gpu_sends_everything_to_a_new_one() {
    let (mut arena, picture, mut history) = picture(300, 200, None);
    noise(&mut arena, &mut history, picture, 43, |x, _| x % 70 < 40);
    let mut compositor = GpuCompositor::shown(4);
    let first = with_own_canvas(|canvas| {
        compositor
            .render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("the GPU draws it");
        compositor.pages_sent()
    });
    let Some(first) = first else {
        return;
    };
    compositor.forget();
    assert_eq!(compositor.memory(), 0);
    // A new device: every page goes up again and the picture agrees.
    with_own_canvas(|canvas| {
        let drawn = compositor
            .render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("the GPU draws it");
        assert_eq!(drawn.len(), 2, "every tile drawn");
        assert_eq!(compositor.pages_sent(), first * 2);
        let gpu = canvas.read(4, [0, 0, 300, 200]).expect("read");
        let (most, _) = differences(&gpu, &cpu_shown(&arena, picture, None));
        assert!(most <= 1, "differs by {most}");
        compositor.release(canvas);
    });
}

#[test]
fn a_compositor_given_a_new_device_sends_everything_again_by_itself() {
    let (mut arena, picture, mut history) = picture(300, 200, None);
    noise(&mut arena, &mut history, picture, 44, |x, _| x % 50 < 30);
    let mut compositor = GpuCompositor::shown(4);
    let first = with_own_canvas(|canvas| {
        compositor
            .render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("the GPU draws it");
        compositor.pages_sent()
    });
    let Some(first) = first else {
        return;
    };
    // Nobody told it the old device went: the canvas says it is another.
    with_own_canvas(|canvas| {
        let drawn = compositor
            .render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("the GPU draws it");
        assert_eq!(drawn.len(), 2, "every tile drawn");
        assert_eq!(compositor.pages_sent(), first * 2);
        let gpu = canvas.read(4, [0, 0, 300, 200]).expect("read");
        let (most, _) = differences(&gpu, &cpu_shown(&arena, picture, None));
        assert!(most <= 1, "differs by {most}");
        compositor.release(canvas);
    });
}

/// A mesh program drawing each vertex where it says (canvas pixels of
/// the drawn rectangle, `params[0].xy` its size), in its own color.
const FLAT_MESH: &str = r"
struct Seen {
    @builtin(position) at: vec4<f32>,
    @location(0) tint: vec4<f32>,
}

fn clip(place: vec4<f32>) -> vec4<f32> {
    let size = params[0].xy;
    return vec4<f32>(place.x / size.x * 2.0 - 1.0, 1.0 - place.y / size.y * 2.0, place.z, 1.0);
}

@vertex
fn mesh_vertex(@location(0) place: vec4<f32>, @location(1) tint: vec4<f32>) -> Seen {
    return Seen(clip(place), tint);
}

@fragment
fn mesh_fragment(seen: Seen) -> SurfaceOut {
    return SurfaceOut(vec4<f32>(0.0), vec4<f32>(0.0), seen.tint);
}

@vertex
fn shadow_vertex(@location(0) place: vec4<f32>) -> @builtin(position) vec4<f32> {
    return clip(place);
}

@fragment
fn shadow_fragment() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

@vertex
fn guide_vertex(@location(0) start: vec4<f32>, @location(1) end: vec4<f32>) -> @builtin(position) vec4<f32> {
    return clip(start);
}

@fragment
fn guide_fragment() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

@fragment
fn edge_fragment() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

@fragment
fn finish_fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(g_color, vec2<i32>(at.xy), 0);
}
";

#[test]
fn a_layer_shows_its_preview_in_place_of_its_pixels_and_then_itself_again() {
    let (mut arena, picture, mut history) = picture(600, 300, None);
    let layer = noise(&mut arena, &mut history, picture, 45, |_, _| true);
    let mut compositor = GpuCompositor::new(5);
    with_own_canvas(|canvas| {
        let own = |compositor: &mut GpuCompositor, canvas: &mut GpuCanvas| {
            compositor
                .render(canvas, &arena, picture, RenderOptions::default(), None)
                .expect("the GPU draws it");
            canvas.read(5, [0, 0, 600, 300]).expect("read")
        };
        let plain = own(&mut compositor, canvas);
        // A green rectangle from (100, 50) to (400, 250), as two
        // triangles in the drawn rectangle's pixels.
        let rect = [100, 50, 400, 250];
        let corner = |x: f32, y: f32| [x, y, 0.5, 1.0, 0.0, 1.0, 0.0, 1.0];
        let mesh = super::gpu::LayerMesh {
            layer,
            program: (0x7e57, FLAT_MESH),
            rect,
            solid: std::sync::Arc::new(super::gpu::Solid {
                stride: 8,
                vertices: [
                    corner(0.0, 0.0),
                    corner(300.0, 0.0),
                    corner(0.0, 200.0),
                    corner(300.0, 200.0),
                ]
                .concat(),
                indices: vec![0, 1, 2, 1, 3, 2],
                ..super::gpu::Solid::default()
            }),
            params: vec![[300.0, 200.0, 0.0, 0.0]],
            ..super::gpu::LayerMesh::default()
        };
        compositor.set_preview(Some(std::sync::Arc::new(mesh)));
        let mut shown = own(&mut compositor, canvas);
        for _ in 0..1000 {
            if compositor.preview_shown() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            compositor.invalidate();
            shown = own(&mut compositor, canvas);
        }
        assert!(compositor.preview_shown(), "the mesh program was made");
        for y in (0..300).step_by(7) {
            for x in (0..600).step_by(7) {
                let i = ((y * 600 + x) * 4) as usize;
                let inside = (100..400).contains(&x) && (50..250).contains(&y);
                let want: [u8; 4] = if inside { [0, 255, 0, 255] } else { [0; 4] };
                assert_eq!(shown[i..i + 4], want, "at ({x}, {y})");
            }
        }
        compositor.set_preview(None);
        let again = own(&mut compositor, canvas);
        assert!(!compositor.preview_shown());
        assert!(again == plain, "the layer shows itself again");
        compositor.release(canvas);
        assert_eq!(canvas.pages_used(sue_platform::PageKind::Color), 0);
    });
}
