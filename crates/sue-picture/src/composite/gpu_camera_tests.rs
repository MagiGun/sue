//! Layers seen through an animation camera, drawn by the GPU program
//! through the camera (see `warp_drawn` in `gpu.rs`), against the CPU
//! compositor: a camera moved, zoomed in and out and turned, over layers
//! with masks, clipping, an offset, an isolated folder, a Through folder
//! with a mask and a camera of its own, a fill layer and a correction
//! with masks. A camera that moves sends no page again. Each passes when
//! this machine has no GPU.

use sue_core::{Arena, Color, EntityId, UndoStack};
use sue_model::picture;

use super::gpu::GpuCompositor;
use super::gpu_tests::{differences, noise, picture, set, with_gpu};
use super::{FrameView, RenderOptions, render_view};
use crate::camera::Camera;
use crate::doc;

/// How many pixels in a thousand may differ by more than 1: a mask is
/// read at the nearest pixel, and where the point the camera sees falls
/// a hair from a pixel's edge the GPU's rounding may pick its neighbor.
const MASK_EDGE_PER_MILLE: usize = 1;

/// The picture: what the camera sees, and the layers it moves.
struct Scene {
    arena: Arena,
    picture: EntityId,
    size: [u32; 2],
    /// Every layer the camera moves (not the folders).
    moved: Vec<EntityId>,
    /// A Through folder with a mask and a camera of its own.
    through: EntityId,
}

fn apply(arena: &mut Arena, history: &mut UndoStack<Arena>, edit: doc::Edit) {
    history.apply(arena, edit).unwrap();
}

/// A mask of sharp steps.
fn steps(x: i64, y: i64) -> f32 {
    ((x / 7 + y / 5).rem_euclid(3)) as f32 / 2.0
}

fn scene() -> Scene {
    let size = [700, 520];
    let (mut arena, picture, mut history) =
        picture(size[0], size[1], Some(Color::srgb8(255, 255, 255)));
    let history = &mut history;
    let mut moved = Vec::new();
    moved.push(noise(&mut arena, history, picture, 21, |_, _| true));
    // Multiply, with a mask of sharp steps, off the picture's corner.
    let masked = noise(&mut arena, history, picture, 22, |x, y| {
        let (dx, dy) = (x as f32 - 330.0, y as f32 - 260.0);
        dx.hypot(dy) < 230.0
    });
    set(&mut arena, history, masked, picture::BLEND, "multiply");
    set(&mut arena, history, masked, picture::X, 13_i64);
    set(&mut arena, history, masked, picture::Y, -9_i64);
    let (edit, _) = doc::new_mask(&arena, masked, steps).unwrap();
    apply(&mut arena, history, edit);
    moved.push(masked);
    // Clipped to it, at 70%.
    let clipped = noise(&mut arena, history, picture, 23, |x, _| x % 9 != 0);
    set(&mut arena, history, clipped, picture::CLIP, true);
    set(&mut arena, history, clipped, picture::OPACITY, 0.7);
    moved.push(clipped);
    // An isolated folder of two layers, one Screen, one masked.
    let screen = noise(&mut arena, history, picture, 24, |x, y| (x / 64 + y / 64) % 2 == 0);
    set(&mut arena, history, screen, picture::BLEND, "screen");
    let (edit, folder) = doc::new_folder(&arena, picture, Some(screen), true);
    apply(&mut arena, history, edit);
    set(&mut arena, history, folder, picture::BLEND, "normal");
    let inside = noise(&mut arena, history, picture, 25, |x, y| x > 200 && y < 400);
    let edit = doc::set_folder(&arena, inside, Some(folder)).unwrap();
    apply(&mut arena, history, edit);
    let (edit, _) = doc::new_mask(&arena, inside, |x, _| if x < 450 { 1.0 } else { 0.4 }).unwrap();
    apply(&mut arena, history, edit);
    moved.extend([screen, inside]);
    // A Through folder with a mask, holding an Overlay layer.
    let overlay = noise(&mut arena, history, picture, 26, |x, y| y > x / 3);
    set(&mut arena, history, overlay, picture::BLEND, "overlay");
    let (edit, through) = doc::new_folder(&arena, picture, Some(overlay), true);
    apply(&mut arena, history, edit);
    let (edit, _) = doc::new_mask(&arena, through, |_, y| 1.0 - y as f32 / 520.0).unwrap();
    apply(&mut arena, history, edit);
    moved.push(overlay);
    // A fill layer laid by Multiply through a mask, and an Invert
    // correction with a mask: the camera moves only their masks.
    let (edit, fill) = doc::new_fill_layer(
        &arena,
        picture,
        Some(through),
        "Tint",
        Color::srgb8(180, 150, 90),
    );
    apply(&mut arena, history, edit);
    set(&mut arena, history, fill, picture::BLEND, "multiply");
    let (edit, _) = doc::new_mask(&arena, fill, |x, y| if (x + y) % 160 < 80 { 1.0 } else { 0.0 })
        .unwrap();
    apply(&mut arena, history, edit);
    let (edit, invert) = doc::new_correction(&arena, picture, Some(fill), "Invert", "invert");
    apply(&mut arena, history, edit);
    let (edit, _) = doc::new_mask(&arena, invert, steps).unwrap();
    apply(&mut arena, history, edit);
    moved.extend([fill, invert]);
    Scene {
        arena,
        picture,
        size,
        moved,
        through,
    }
}

impl Scene {
    /// The view through `camera`, the Through folder also through
    /// `folder` when given.
    fn view(&self, camera: Camera, folder: Option<Camera>) -> FrameView {
        let map = camera.map(self.size);
        FrameView {
            moves: self.moved.iter().map(|id| (*id, map)).collect(),
            cameras: folder
                .map(|folder| (self.through, folder.map(self.size)))
                .into_iter()
                .collect(),
            ..FrameView::default()
        }
    }
}

/// `rect` composited both ways through `view` on `compositor` (canvas
/// `key`), compared; `None` without a GPU.
fn compare_view(
    what: &str,
    scene: &Scene,
    view: &FrameView,
    compositor: &mut GpuCompositor,
    key: u64,
    rect: [u32; 4],
) -> Option<(u8, usize)> {
    let gpu = with_gpu(|canvas, _| {
        compositor
            .render(
                canvas,
                &scene.arena,
                scene.picture,
                RenderOptions::default(),
                Some(view),
            )
            .expect("the GPU draws it");
        sue_platform::CanvasGpu::read(canvas, key, rect).expect("read back")
    })?;
    let cpu = render_view(
        &scene.arena,
        scene.picture,
        rect,
        RenderOptions::default(),
        Some(view),
    );
    let (most, over) = differences(&cpu, &gpu);
    let pixels = cpu.len() / 4;
    println!("{what:>12}: most {most}, over 1: {over} of {pixels}");
    assert!(
        over * 1000 <= pixels * MASK_EDGE_PER_MILLE,
        "{what}: {over} of {pixels} pixels differ by more than 1 (most {most})"
    );
    Some((most, over))
}

fn cameras(size: [u32; 2]) -> Vec<(&'static str, Camera)> {
    let middle = [size[0] as f32 / 2.0, size[1] as f32 / 2.0];
    vec![
        (
            "moved",
            Camera {
                center: [middle[0] + 37.3, middle[1] - 21.7],
                scale: 1.0,
                angle: 0.0,
            },
        ),
        (
            "zoomed in",
            Camera {
                center: [middle[0] - 61.0, middle[1] + 18.5],
                scale: 1.7,
                angle: 0.0,
            },
        ),
        (
            "zoomed out",
            Camera {
                center: middle,
                scale: 0.45,
                angle: 0.0,
            },
        ),
        (
            "turned",
            Camera {
                center: [middle[0] + 11.0, middle[1] + 5.0],
                scale: 1.2,
                angle: 0.35,
            },
        ),
    ]
}

#[test]
fn layers_seen_through_a_camera_match_the_cpu() {
    let scene = scene();
    let mut compositor = GpuCompositor::new(1);
    for (what, camera) in cameras(scene.size) {
        let view = scene.view(camera, None);
        let rect = [0, 0, scene.size[0], scene.size[1]];
        if compare_view(what, &scene, &view, &mut compositor, 1, rect).is_none() {
            return;
        }
    }
    // The Through folder turned again by a camera of its own, and a part
    // of the picture at an odd place.
    let [(_, outer), (_, inner)] = [cameras(scene.size)[3], cameras(scene.size)[1]];
    let view = scene.view(outer, Some(inner));
    compare_view(
        "two cameras",
        &scene,
        &view,
        &mut compositor,
        1,
        [0, 0, scene.size[0], scene.size[1]],
    );
    compare_view(
        "part",
        &scene,
        &view,
        &mut compositor,
        1,
        [13, 7, 671, 509],
    );
    with_gpu(|canvas, _| compositor.release(canvas));
}

#[test]
fn a_moving_camera_sends_no_page_again() {
    let scene = scene();
    // A compositor of its own, so the other tests' pictures do not count.
    let key = 7;
    let mut compositor = GpuCompositor::new(key);
    let rect = [0, 0, scene.size[0], scene.size[1]];
    let all = cameras(scene.size);
    if compare_view(
        "first",
        &scene,
        &scene.view(all[0].1, None),
        &mut compositor,
        key,
        rect,
    )
    .is_none()
    {
        return;
    }
    let sent = compositor.pages_sent();
    for (what, camera) in &all[1..] {
        compare_view(
            what,
            &scene,
            &scene.view(*camera, None),
            &mut compositor,
            key,
            rect,
        );
        assert_eq!(
            compositor.pages_sent(),
            sent,
            "{what}: the camera moved, no page is sent again"
        );
    }
    with_gpu(|canvas, _| {
        compositor.release(canvas);
        sue_platform::CanvasGpu::free_canvas(canvas, key);
    });
}

#[test]
fn a_layer_seen_through_a_camera_is_not_baked_unless_painted_on() {
    let scene = scene();
    let view = scene.view(cameras(scene.size)[3].1, None);
    let layers = super::gather::gather_view(
        &scene.arena,
        scene.picture,
        RenderOptions::default(),
        Some(&view),
    );
    let warped: Vec<_> = layers.iter().filter(|layer| layer.warp.is_some()).collect();
    assert!(!warped.is_empty());
    for layer in warped {
        assert_eq!(super::gpu::bake_reason_of(layer), None);
    }
}
