//! The GPU compositor against the CPU one: every blend mode as a layer's
//! and as a folder's, with opacity, clipping, masks, Through and isolated
//! folders, paper and fill layers, pages kept and sent again, and what
//! the GPU leaves to the CPU. Each test says so and passes when this
//! machine has no GPU; `SUE_GPU` (`integrated`, `discrete`) and
//! `WGPU_BACKEND` (`dx12`, `vulkan`, `gl`) pick the one tested.

use std::sync::{Mutex, OnceLock};

use sue_core::{Arena, Color, EntityId, PixelFormat, RasterTile2D, UndoStack};
use sue_model::{BlendMode, picture};
use sue_platform::{CanvasGpu, GpuCanvas, GpuContext, PageKind};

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
fn with_gpu<R>(work: impl FnOnce(&mut GpuCanvas, &mut GpuCompositor) -> R) -> Option<R> {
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

/// `rect` of `picture` composited on the GPU, straight RGBA8.
fn gpu_render(
    arena: &Arena,
    picture: EntityId,
    rect: [u32; 4],
) -> Option<Result<Vec<u8>, GpuRenderError>> {
    with_gpu(|canvas, compositor| {
        compositor.render(canvas, arena, picture, rect, RenderOptions::default(), None)?;
        Ok(canvas.read(1, rect)?)
    })
}

/// The largest difference of a channel between `a` and `b`, and how
/// many pixels differ by more than 1.
fn differences(a: &[u8], b: &[u8]) -> (u8, usize) {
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

fn picture(width: u32, height: u32, paper: Option<Color>) -> (Arena, EntityId, UndoStack<Arena>) {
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
fn noise(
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

fn set(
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
fn compare(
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
    let Some(first) = gpu_render(&arena, picture, [0, 0, width, height]) else {
        return;
    };
    first.expect("the GPU draws it");
    let used = with_gpu(|canvas, _| canvas.pages_used(PageKind::Color)).unwrap();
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
    assert_eq!(
        with_gpu(|canvas, _| canvas.pages_used(PageKind::Color)),
        Some(4)
    );
    // Hidden, the layer's pages go back.
    set(&mut arena, &mut history, layer, picture::VISIBLE, false);
    agrees(&arena, picture, [0, 0, width, height]);
    assert_eq!(
        with_gpu(|canvas, _| canvas.pages_used(PageKind::Color)),
        Some(0)
    );
}

#[test]
fn what_the_gpu_does_not_draw_is_left_to_the_cpu() {
    let (mut arena, picture, mut history) = picture(64, 64, None);
    let gradient = doc::Gradient::two(
        [[0.0, 0.0], [64.0, 0.0]],
        [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]],
        false,
    );
    let (edit, _) = doc::new_gradient_layer(&arena, picture, None, "Gradient", gradient);
    history.apply(&mut arena, edit).unwrap();
    let Some(result) = gpu_render(&arena, picture, [0, 0, 64, 64]) else {
        return;
    };
    assert_eq!(result, Err(GpuRenderError::Unsupported("gradient layers")));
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
