//! Sue Paint 0.0.9: a filter's preview while its slider is dragged, on
//! the CPU (made beside the interface and written into the layer) and
//! with the canvas composited on a GPU (headless), where the preview is
//! drawn there and the layer's pixels are not touched. Either way Cancel
//! (Esc) finds the arena exactly as before, OK keeps exactly what the
//! filter gives without any preview, one undo step, and while a preview
//! is in the layer Sue keeps no work by itself. The GPU tests pass when
//! this machine has no GPU.

use sue_platform::{GpuCanvas, GpuContext};

use super::p9_figure_drag_gpu::{HeadlessGpu, button, gpu};
use super::paint_3d::{arena_bytes, picture, pixels};
use super::*;

const SIZE: [u32; 2] = [1200, 900];

/// Paints `layer` with colors that change from pixel to pixel, a clear
/// band and half clear pixels. Set up before any step is recorded.
fn paint_pattern(paint: &mut PaintDriver, layer: sue_core::EntityId) {
    let raster = sue_paint::doc::raster_mut(&mut paint.runtime.engine.world.arena, layer)
        .expect("a raster layer");
    let width = raster.width() as usize;
    let bytes = raster.bytes_mut().expect("8-bit pixels");
    for (index, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (index % width, index / width);
        let hash = (x as u32).wrapping_mul(0x9E37_79B9) ^ (y as u32).wrapping_mul(0x85EB_CA6B);
        let hash = hash ^ (hash >> 13);
        let mut rgba = [
            (x * 255 / width) as u8,
            (y % 256) as u8,
            (hash & 0xFF) as u8,
            255,
        ];
        if x < width / 8 {
            rgba[3] = 0;
        } else if x < width / 4 {
            rgba[3] = 128;
        }
        pixel.copy_from_slice(&rgba);
    }
}

/// Sue Paint with a new picture whose raster layer is painted, on a
/// headless GPU when `on_gpu` (`None` then without a GPU), and the GPU
/// canvas showing it.
fn studio(tag: &str, on_gpu: bool) -> Option<(PaintDriver, sue_core::EntityId, Option<u64>)> {
    let headless = if on_gpu {
        match GpuContext::quick_for_tests() {
            Ok(gpu) => {
                println!("filter preview on {}", gpu.adapter_label());
                let canvas = GpuCanvas::new(&gpu);
                Some(HeadlessGpu { _gpu: gpu, canvas })
            }
            Err(error) => {
                println!("skipped on the GPU: {error}");
                return None;
            }
        }
    } else {
        None
    };
    let (mut runtime, root) = runtime(tag);
    if on_gpu {
        runtime
            .engine
            .world
            .rice
            .set(
                sue_paint::GPU_COMPOSITING,
                sue_rice::RiceValue::Text("on".to_owned()),
            )
            .expect("the setting");
    }
    last_canvas(&root, SIZE[0], SIZE[1]);
    let mut paint = PaintDriver::with(runtime, root);
    paint.textures = headless.map(|gpu| Box::new(gpu) as Box<dyn sue_platform::TextureUpload>);
    paint.settle(4);
    let layer = sue_paint::doc::layers(&paint.runtime.engine.world.arena, picture(&paint))
        .into_iter()
        .rev()
        .find(|info| info.kind == sue_model::picture::LayerKind::Raster)
        .expect("a raster layer")
        .id;
    paint_pattern(&mut paint, layer);
    paint.settle(4);
    let mut key = None;
    if on_gpu {
        let started = sue_core::clock::Instant::now();
        while !sue_paint::composite::gpu::program_ready(gpu(&mut paint)).expect("the program") {
            assert!(started.elapsed().as_secs() < 120, "the program is made");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // By the clock, not by frames: a slow GPU still makes programs.
        while key.is_none() && started.elapsed().as_secs() < 240 {
            paint.settle(1);
            std::thread::sleep(std::time::Duration::from_millis(5));
            // Every canvas of this process has had one, those of other
            // tests too.
            key = (1..100_000).find(|key| {
                gpu(&mut paint)
                    .read(*key, [SIZE[0] - 1, SIZE[1] - 1, SIZE[0], SIZE[1]])
                    .is_ok()
            });
        }
        assert!(
            key.is_some(),
            "the GPU shows the picture: {}",
            sue_paint::canvas_compositing()
        );
        paint.settle(2);
    }
    Some((paint, layer, key))
}

/// The whole GPU canvas.
fn screen(paint: &mut PaintDriver, key: u64) -> Vec<u8> {
    gpu(paint)
        .read(key, [0, 0, SIZE[0], SIZE[1]])
        .expect("read")
}

/// Opens `command`'s dialog and presses on its slider `label`, holding;
/// where the pointer is.
fn press_slider(paint: &mut PaintDriver, command: &str, label: &str) -> Pos2 {
    paint.command(command);
    paint.settle(10);
    // The dialog's own slider (a palette may hold one of the name):
    // the one nearest above OK.
    let ok = paint.rect_of("OK").expect("the dialog's OK");
    let row = paint
        .texts
        .iter()
        .filter(|(text, rect)| text == label && rect.top() < ok.top())
        .map(|(_, rect)| *rect)
        .min_by(|a, b| {
            a.distance_to_pos(ok.center())
                .total_cmp(&b.distance_to_pos(ok.center()))
        })
        .unwrap_or_else(|| panic!("{label}: {:?}", paint.texts));
    let from = egui::pos2(row.left() + 160.0, row.center().y);
    paint.step(vec![egui::Event::PointerMoved(from)]);
    paint.step(vec![button(from, true)]);
    from
}

/// Drags the held slider by `by` in a few frames, then lets the preview
/// catch up (the CPU's beside the interface) while still holding.
fn drag_slider(paint: &mut PaintDriver, from: Pos2, by: f32) -> Pos2 {
    let mut at = from;
    for step in 1..=4 {
        at = from + vec2(by * step as f32 / 4.0, 0.0);
        paint.step(vec![egui::Event::PointerMoved(at)]);
    }
    for _ in 0..200 {
        paint.step(Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    at
}

/// Drags `command`'s slider, checking the preview shows where it should
/// (in the layer, or on the GPU with the layer untouched); then lets go
/// and ends the dialog with `end`. The layer's pixels after.
fn drag_and_end(
    paint: &mut PaintDriver,
    layer: sue_core::EntityId,
    gpu_key: Option<u64>,
    command: &str,
    label: &str,
    end: egui::Key,
) -> Vec<u8> {
    let before = pixels(paint, layer);
    let shown = gpu_key.map(|key| screen(paint, key));
    let from = press_slider(paint, command, label);
    let at = drag_slider(paint, from, 90.0);
    match gpu_key {
        Some(key) => {
            // The CPU's preview shows until the GPU's filter programs are
            // made beside the interface (longer on a busy machine).
            let started = sue_core::clock::Instant::now();
            while (pixels(paint, layer) != before || Some(screen(paint, key)) == shown)
                && started.elapsed().as_secs() < 240
            {
                paint.step(Vec::new());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(
                pixels(paint, layer) == before,
                "{command}: the layer's pixels are not touched while the GPU shows the preview"
            );
            assert!(
                Some(screen(paint, key)) != shown,
                "{command}: the GPU shows the preview"
            );
        }
        None => {
            // Made beside the interface: later on a busy machine.
            let started = sue_core::clock::Instant::now();
            while pixels(paint, layer) == before && started.elapsed().as_secs() < 240 {
                paint.step(Vec::new());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(
                pixels(paint, layer) != before,
                "{command}: the preview is in the layer"
            );
            assert!(
                paint.runtime.applets.holds_preview(),
                "{command}: Sue keeps no work while a preview is in the layer"
            );
        }
    }
    // Further while held: the preview follows.
    let at = drag_slider(paint, at, 40.0);
    paint.step(vec![button(at, false)]);
    paint.settle(4);
    paint.step(vec![key(end, egui::Modifiers::NONE)]);
    paint.settle(6);
    assert!(
        paint.rect_of("OK").is_none(),
        "{command}: the dialog is closed"
    );
    assert!(
        !paint.runtime.applets.holds_preview(),
        "{command}: no preview is held"
    );
    pixels(paint, layer)
}

const FILTERS: [(&str, &str); 5] = [
    ("filter.gaussian", "Radius"),
    ("filter.hue", "Hue"),
    ("filter.unsharp", "Radius"),
    ("filter.motion_blur", "Distance"),
    ("filter.mosaic", "Block Size"),
];

/// Esc after dragging each filter's slider: the arena exactly as before.
fn cancel_takes_it_back(tag: &str, on_gpu: bool) {
    let Some((mut paint, layer, key)) = studio(tag, on_gpu) else {
        return;
    };
    take_back_each(&mut paint, layer, key, &FILTERS);
}

fn take_back_each(
    paint: &mut PaintDriver,
    layer: sue_core::EntityId,
    key: Option<u64>,
    filters: &[(&str, &str)],
) {
    for &(command, label) in filters {
        let before = arena_bytes(paint);
        let depth = paint.runtime.engine.history.depth();
        drag_and_end(paint, layer, key, command, label, egui::Key::Escape);
        assert!(
            arena_bytes(paint) == before,
            "{command}: Esc takes it all back"
        );
        assert_eq!(
            paint.runtime.engine.history.depth(),
            depth,
            "{command}: nothing recorded"
        );
    }
}

#[test]
fn filter_preview_on_the_cpu_esc_takes_it_back_exactly() {
    cancel_takes_it_back("p9-filter-cpu-esc", false);
}

#[test]
fn filter_preview_on_the_gpu_esc_takes_it_back_exactly() {
    cancel_takes_it_back("p9-filter-gpu-esc", true);
}

/// With something selected the GPU still draws the preview (the
/// selection mixed in on the GPU), the layer untouched; Esc takes it
/// back exactly, and OK keeps what the CPU keeps.
#[test]
fn filter_preview_with_a_selection_on_the_gpu() {
    let Some((mut on_gpu, gpu_layer, key)) = studio("p9-filter-gpu-select", true) else {
        return;
    };
    let Some((mut on_cpu, cpu_layer, _)) = studio("p9-filter-cpu-select", false) else {
        return;
    };
    for paint in [&mut on_gpu, &mut on_cpu] {
        paint.command("select.all");
        paint.settle(4);
    }
    let filters = [
        ("filter.gaussian", "Radius"),
        ("filter.motion_blur", "Distance"),
    ];
    take_back_each(&mut on_gpu, gpu_layer, key, &filters);
    for (command, label) in filters {
        let kept_gpu = drag_and_end(
            &mut on_gpu,
            gpu_layer,
            key,
            command,
            label,
            egui::Key::Enter,
        );
        let kept_cpu = drag_and_end(
            &mut on_cpu,
            cpu_layer,
            None,
            command,
            label,
            egui::Key::Enter,
        );
        assert!(
            kept_gpu == kept_cpu,
            "{command}: OK keeps the same either way"
        );
    }
}

/// OK after the same drag of each filter's slider, on the CPU and on
/// the GPU: the same pixels kept, one undo step that gives the arena
/// back exactly; the layer then filtered again from there.
#[test]
fn filter_preview_ok_keeps_the_same_on_the_gpu_as_on_the_cpu() {
    let Some((mut on_gpu, gpu_layer, key)) = studio("p9-filter-gpu-ok", true) else {
        return;
    };
    let Some((mut on_cpu, cpu_layer, _)) = studio("p9-filter-cpu-ok", false) else {
        return;
    };
    assert!(pixels(&on_gpu, gpu_layer) == pixels(&on_cpu, cpu_layer));
    for (command, label) in FILTERS {
        let before = arena_bytes(&on_gpu);
        let depth = on_gpu.runtime.engine.history.depth();
        let kept_gpu = drag_and_end(
            &mut on_gpu,
            gpu_layer,
            key,
            command,
            label,
            egui::Key::Enter,
        );
        let kept_cpu = drag_and_end(
            &mut on_cpu,
            cpu_layer,
            None,
            command,
            label,
            egui::Key::Enter,
        );
        assert!(
            kept_gpu == kept_cpu,
            "{command}: OK keeps the same either way"
        );
        assert_eq!(
            on_gpu.runtime.engine.history.depth(),
            depth + 1,
            "{command}: one step"
        );
        on_gpu.command("edit.undo");
        on_gpu.settle(4);
        assert!(
            arena_bytes(&on_gpu) == before,
            "{command}: undo gives it back exactly"
        );
        on_gpu.command("edit.redo");
        on_gpu.settle(4);
        assert!(
            pixels(&on_gpu, gpu_layer) == kept_gpu,
            "{command}: redo keeps it again"
        );
    }
}
