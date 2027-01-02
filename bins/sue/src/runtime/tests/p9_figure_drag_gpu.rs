//! Sue Paint 0.0.9: the drawing figure drag of `p9_figure_drag` again,
//! with the canvas composited on a GPU (headless), where the drag is
//! shown by the 3D layer drawn on the GPU in place of its pixels. The
//! layer's pixels are not touched while it shows; let go, the layer
//! holds exactly what drawing it without any preview gives; taken back
//! (Esc, a second finger) the arena is exactly as before. Each test
//! passes when this machine has no GPU.

use sue_platform::{CanvasGpu, GpuCanvas, GpuContext, TextureUpload};

use super::p81_figures::{on_screen, screen_of, sight};
use super::paint_3d::{arena_bytes, new_3d, pixels};
use super::*;

/// A host with a GPU and no screen: the canvas composited on it, every
/// other image left out (as [`NoTextures`]).
pub(super) struct HeadlessGpu {
    pub(super) _gpu: GpuContext,
    pub(super) canvas: GpuCanvas,
}

impl TextureUpload for HeadlessGpu {
    fn texture(
        &mut self,
        _key: u64,
        _version: u64,
        _size: [u32; 2],
        _channels: u8,
        _pixels: &[u8],
        _nearest: bool,
    ) -> Option<egui::TextureId> {
        None
    }

    fn canvas_gpu(&mut self) -> Option<&mut dyn CanvasGpu> {
        Some(&mut self.canvas)
    }

    fn canvas_gpu_suits(&self) -> Option<bool> {
        Some(true)
    }

    fn canvas_texture(
        &mut self,
        canvas: u64,
        _changed: Option<&[[u32; 4]]>,
        _nearest: bool,
    ) -> Option<egui::TextureId> {
        Some(egui::TextureId::User(canvas))
    }

    fn canvas_gpu_probe(&self) -> Option<Box<dyn CanvasGpu + Send>> {
        Some(Box::new(GpuCanvas::new(&self._gpu)))
    }
}

/// The GPU of `paint`.
pub(super) fn gpu(paint: &mut PaintDriver) -> &mut dyn CanvasGpu {
    paint
        .textures
        .as_mut()
        .and_then(|textures| textures.canvas_gpu())
        .expect("a GPU")
}

/// The GPU canvas showing the 2400 by 1800 picture, once there is one.
fn canvas_key(paint: &mut PaintDriver) -> Option<u64> {
    // Every canvas of this process has had one, those of other tests too.
    (1..100_000).find(|key| gpu(paint).read(*key, [2399, 1799, 2400, 1800]).is_ok())
}

/// Sue Paint with a new 2400 by 1800 picture and a drawing figure on it,
/// shown from the GPU; `None` without a GPU.
fn big_figure_on_gpu(tag: &str) -> Option<(PaintDriver, sue_core::EntityId, u64)> {
    big_on_gpu(tag, |paint| new_3d(paint, "layer.new.figure"))
}

/// The same with the 3D layer `make` adds.
fn big_on_gpu(
    tag: &str,
    make: impl FnOnce(&mut PaintDriver) -> sue_core::EntityId,
) -> Option<(PaintDriver, sue_core::EntityId, u64)> {
    let gpu_context = match GpuContext::quick_for_tests() {
        Ok(gpu) => gpu,
        Err(error) => {
            println!("skipped on the GPU: {error}");
            return None;
        }
    };
    println!("3D drag on {}", gpu_context.adapter_label());
    let canvas = GpuCanvas::new(&gpu_context);
    let (mut runtime, root) = runtime(tag);
    runtime
        .engine
        .world
        .rice
        .set(
            sue_paint::GPU_COMPOSITING,
            sue_rice::RiceValue::Text("on".to_owned()),
        )
        .expect("the setting");
    last_canvas(&root, 2400, 1800);
    let mut paint = PaintDriver::with(runtime, root);
    paint.textures = Some(Box::new(HeadlessGpu {
        _gpu: gpu_context,
        canvas,
    }));
    let layer = make(&mut paint);
    // Both programs made before the drag, as a drag after the first
    // finds them.
    let (key, source) = (
        sue_paint::three::gpu::PROGRAM_KEY,
        sue_paint::three::gpu::PROGRAM,
    );
    let started = sue_core::clock::Instant::now();
    while !(gpu(&mut paint)
        .mesh_ready(key, source, 16)
        .expect("the mesh program")
        && sue_paint::composite::gpu::program_ready(gpu(&mut paint)).expect("the program"))
    {
        assert!(started.elapsed().as_secs() < 120, "the programs are made");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // By the clock, not by frames: a slow GPU still makes programs.
    let key = loop {
        paint.settle(1);
        if let Some(key) = canvas_key(&mut paint) {
            break key;
        }
        assert!(
            started.elapsed().as_secs() < 240,
            "the GPU shows the picture: {}",
            sue_paint::canvas_compositing()
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    paint.settle(2);
    Some((paint, layer, key))
}

/// The layer as the fine render draws it from what the arena holds now,
/// without any preview before it.
fn fine(paint: &PaintDriver, layer: sue_core::EntityId) -> Vec<u8> {
    let arena = &paint.runtime.engine.world.arena;
    let raster = sue_paint::doc::raster(arena, layer).unwrap();
    let size = [raster.width(), raster.height()];
    let view = sue_paint::three::View3D::of(arena.get_by_id(layer).unwrap());
    let buffers = sue_paint::three::buffers_of(arena, layer, &view, size).unwrap();
    sue_paint::three::draw(&buffers, &view)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec()
}

pub(super) fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Presses at `from` and drags by `by` in six frames, still holding;
/// where the pointer is.
pub(super) fn hold(paint: &mut PaintDriver, from: Pos2, by: egui::Vec2) -> Pos2 {
    paint.step(vec![egui::Event::PointerMoved(from)]);
    paint.step(vec![button(from, true)]);
    let mut at = from;
    for step in 1..=6 {
        at = from + by * (step as f32 / 6.0);
        paint.step(vec![egui::Event::PointerMoved(at)]);
    }
    at
}

/// Presses away from the figure (the camera turns) or on its left wrist
/// (the arm follows) and drags, holding.
fn hold_drag(paint: &mut PaintDriver, layer: sue_core::EntityId, pose: bool) -> Pos2 {
    if pose {
        let (base, body, _) = sight(paint, layer);
        let wrist = sue_paint::figure::solve(&base, &body)[7].0;
        let from = on_screen(paint, layer, wrist);
        hold(paint, from, vec2(-36.0, -70.0))
    } else {
        let from = screen_of(paint, [300.0, 300.0]);
        hold(paint, from, vec2(80.0, 20.0))
    }
}

/// The whole GPU canvas.
fn screen(paint: &mut PaintDriver, key: u64) -> Vec<u8> {
    gpu(paint).read(key, [0, 0, 2400, 1800]).expect("read")
}

/// Drags on: the GPU shows the drag, and the layer's pixels stay as they
/// are while it does. Where the pointer is.
fn on_the_gpu(paint: &mut PaintDriver, layer: sue_core::EntityId, key: u64, at: Pos2) -> Pos2 {
    let shown = screen(paint, key);
    let held = pixels(paint, layer);
    let mut at = at;
    for _ in 0..3 {
        at += vec2(6.0, 3.0);
        paint.step(vec![egui::Event::PointerMoved(at)]);
        assert!(paint.runtime.applets.holds_preview(), "a preview is held");
        assert!(
            pixels(paint, layer) == held,
            "the layer's pixels are not touched while the GPU shows the drag"
        );
    }
    assert!(screen(paint, key) != shown, "the GPU shows the drag go on");
    at
}

#[test]
fn figure_drag_on_the_gpu_let_go_draws_the_layer_as_without_a_preview() {
    let Some((mut paint, layer, key)) = big_figure_on_gpu("p9-gpu-drag-release") else {
        return;
    };
    for (what, pose) in [("camera", false), ("pose", true)] {
        let before = arena_bytes(&paint);
        let depth = paint.runtime.engine.history.depth();
        let at = hold_drag(&mut paint, layer, pose);
        let at = on_the_gpu(&mut paint, layer, key, at);
        paint.step(vec![button(at, false)]);
        paint.settle(4);
        assert!(!paint.runtime.applets.holds_preview(), "{what}: let go");
        assert_eq!(
            paint.runtime.engine.history.depth(),
            depth + 1,
            "{what}: one step"
        );
        let kept = pixels(&paint, layer);
        assert!(kept == fine(&paint, layer), "{what}: drawn finely");
        // The same change made with no preview before it: the very same
        // bytes.
        let arena = &paint.runtime.engine.world.arena;
        let model = sue_paint::three::model_of(arena, layer).unwrap();
        let view = sue_paint::three::View3D::of(arena.get_by_id(layer).unwrap());
        let posed = sue_paint::figure::Pose::of(arena.get_by_id(model).unwrap());
        paint.command("edit.undo");
        paint.settle(3);
        assert!(arena_bytes(&paint) == before, "{what}: undone exactly");
        let arena = &mut paint.runtime.engine.world.arena;
        let mut edit = if pose {
            sue_paint::figure::set_pose(arena, layer, &posed, "pose").unwrap()
        } else {
            sue_paint::three::set_view(arena, layer, &view, "camera").unwrap()
        };
        sue_core::ReversibleTransaction::apply(&mut edit, arena).unwrap();
        assert!(
            pixels(&paint, layer) == kept,
            "{what}: as without a preview"
        );
        let arena = &mut paint.runtime.engine.world.arena;
        sue_core::ReversibleTransaction::revert(&mut edit, arena).unwrap();
        assert!(arena_bytes(&paint) == before, "{what}: back");
        paint.settle(3);
    }
}

#[test]
fn figure_drag_on_the_gpu_esc_takes_it_back_exactly() {
    let Some((mut paint, layer, key)) = big_figure_on_gpu("p9-gpu-drag-esc") else {
        return;
    };
    for (what, pose) in [("camera", false), ("pose", true)] {
        let before = arena_bytes(&paint);
        let depth = paint.runtime.engine.history.depth();
        let at = hold_drag(&mut paint, layer, pose);
        let at = on_the_gpu(&mut paint, layer, key, at);
        paint.step(vec![key_event(egui::Key::Escape)]);
        assert!(!paint.runtime.applets.holds_preview(), "{what}: taken back");
        paint.step(vec![egui::Event::PointerMoved(at + vec2(30.0, 0.0))]);
        paint.step(vec![button(at + vec2(30.0, 0.0), false)]);
        paint.settle(4);
        assert!(arena_bytes(&paint) == before, "{what}: exactly as before");
        assert_eq!(
            paint.runtime.engine.history.depth(),
            depth,
            "{what}: nothing kept"
        );
    }
}

#[test]
fn a_moved_model_on_the_gpu_shows_where_it_is_let_go() {
    let Some((mut paint, layer, key)) = big_on_gpu("p9-gpu-move", |paint| ball(paint, 2000)) else {
        return;
    };
    super::paint_3d::click_control(&mut paint, "Move objects");
    let middle = screen_of(&paint, [1200.0, 900.0]);
    let before = screen(&mut paint, key);
    // Twice: the second from where the first let it go.
    for by in [vec2(90.0, 20.0), vec2(-40.0, -60.0)] {
        let from = middle
            + if by.x < 0.0 {
                vec2(108.0, 29.0)
            } else {
                vec2(0.0, 0.0)
            };
        let at = hold(&mut paint, from, by);
        let at = on_the_gpu(&mut paint, layer, key, at);
        let shown = screen(&mut paint, key);
        paint.step(vec![button(at, false)]);
        paint.settle(4);
        assert!(!paint.runtime.applets.holds_preview(), "let go");
        assert!(pixels(&paint, layer) == fine(&paint, layer), "drawn finely");
        let kept = screen(&mut paint, key);
        let off = |a: &[u8], b: &[u8]| {
            let pixels = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
            pixels
                .filter(|(a, b)| (0..3).any(|at| a[at].abs_diff(b[at]) > 24))
                .count()
        };
        let (moved, apart) = (off(&before, &kept), off(&shown, &kept));
        assert!(moved > 50_000, "it went somewhere: {moved}");
        assert!(apart < moved / 50, "{apart} of {moved} pixels elsewhere");
    }
}

#[test]
fn figure_drag_on_the_gpu_a_second_finger_takes_it_back_exactly() {
    let Some((mut paint, layer, key)) = big_figure_on_gpu("p9-gpu-drag-finger") else {
        return;
    };
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let at = hold_drag(&mut paint, layer, false);
    let at = on_the_gpu(&mut paint, layer, key, at);
    let finger = |id: u64, pos: Pos2| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase: egui::TouchPhase::Start,
        pos,
        force: None,
    };
    paint.step(vec![finger(1, at), finger(2, at + vec2(120.0, 40.0))]);
    assert!(!paint.runtime.applets.holds_preview(), "taken back");
    paint.step(vec![button(at, false)]);
    paint.settle(4);
    assert!(arena_bytes(&paint) == before, "exactly as before");
    assert_eq!(paint.runtime.engine.history.depth(), depth, "nothing kept");
}

fn key_event(key: egui::Key) -> egui::Event {
    super::key(key, egui::Modifiers::NONE)
}

/// A ball of about `triangles` triangles from a file, as a 3D layer.
fn ball(paint: &mut PaintDriver, triangles: usize) -> sue_core::EntityId {
    use std::fmt::Write as _;
    let rows = ((triangles / 4) as f64).sqrt() as usize;
    let around = rows * 2;
    let mut text = String::new();
    for row in 0..=rows {
        let down = std::f64::consts::PI * row as f64 / rows as f64;
        for step in 0..around {
            let turn = std::f64::consts::TAU * step as f64 / around as f64;
            let (x, z) = (down.sin() * turn.cos(), down.sin() * turn.sin());
            writeln!(text, "v {x} {} {z}", down.cos()).unwrap();
        }
    }
    for row in 0..rows {
        for step in 0..around {
            let next = (step + 1) % around;
            let at = |row: usize, step: usize| row * around + step + 1;
            let [a, b] = [at(row, step), at(row, next)];
            let [c, d] = [at(row + 1, step), at(row + 1, next)];
            writeln!(text, "f {a} {b} {d}\nf {a} {d} {c}").unwrap();
        }
    }
    let file = std::env::temp_dir().join(format!("sue-ball-{}.obj", std::process::id()));
    std::fs::write(&file, text).unwrap();
    paint.command("file.import.3d");
    paint.settle(2);
    let now = paint.now;
    let _ = paint.runtime.answer_pick(&file, &mut NoTextures, now);
    paint.settle(6);
    std::fs::remove_file(&file).unwrap();
    super::paint_3d::show_tool_property(paint);
    let arena = &paint.runtime.engine.world.arena;
    sue_paint::doc::layers(arena, super::paint_3d::picture(paint))
        .into_iter()
        .rev()
        .find(|info| sue_paint::three::is_3d(arena, info.id))
        .expect("the imported model")
        .id
}

/// What a frame of a 3D drag costs with the canvas on the processor and
/// on the GPU `SUE_GPU` names, and what the measurement at launch says of
/// the two: `-- --ignored --nocapture`. `SUE_MODEL=100000` turns a ball
/// of that many triangles from a file instead of the figure.
#[test]
#[ignore = "a measurement"]
fn time_of_a_3d_drag_on_either() {
    let triangles = std::env::var("SUE_MODEL").ok();
    let triangles: Option<usize> = triangles.and_then(|count| count.parse().ok());
    let Some((mut paint, layer, _)) = big_on_gpu("p9-gpu-drag-time", |paint| match triangles {
        Some(count) => ball(paint, count),
        None => new_3d(paint, "layer.new.figure"),
    }) else {
        return;
    };
    // A press on the ball moves it, as one on a wrist takes the arm.
    let other = if triangles.is_some() { "move" } else { "pose" };
    for setting in ["on", "off"] {
        let rice = &mut paint.runtime.engine.world.rice;
        let text = sue_rice::RiceValue::Text(setting.to_owned());
        rice.set(sue_paint::GPU_COMPOSITING, text).unwrap();
        paint.settle(4);
        // Once objects move, a press on nothing turns no camera.
        let whats = if setting == "off" && other == "move" {
            vec![other]
        } else {
            vec!["camera", other]
        };
        for what in whats {
            let mut at = if what == "move" {
                if setting == "on" {
                    super::paint_3d::click_control(&mut paint, "Move objects");
                }
                let middle = screen_of(&paint, [1200.0, 900.0]);
                hold(&mut paint, middle, vec2(30.0, 10.0))
            } else {
                hold_drag(&mut paint, layer, what == "pose")
            };
            let model = |paint: &PaintDriver| {
                let arena = &paint.runtime.engine.world.arena;
                let model = sue_paint::three::model_of(arena, layer).unwrap();
                arena.get_by_id(model).unwrap().revision()
            };
            let before = model(&paint);
            let mut times = Vec::new();
            for _ in 0..30 {
                at += vec2(2.0, 1.0);
                let started = sue_core::clock::Instant::now();
                paint.step(vec![egui::Event::PointerMoved(at)]);
                gpu(&mut paint).finish();
                times.push(started.elapsed().as_secs_f64() * 1e3);
            }
            assert_eq!(model(&paint) != before, what != "camera", "what it times");
            times.sort_by(f64::total_cmp);
            println!(
                "{setting} {what}: middle {:.1} ms, longest {:.1} ms",
                times[15], times[29]
            );
            paint.step(vec![key_event(egui::Key::Escape)]);
            paint.step(vec![button(at, false)]);
            paint.settle(4);
        }
    }
    let mut probe = paint.textures.as_ref().unwrap().canvas_gpu_probe();
    if let Some(probe) = &mut probe {
        let measured = sue_paint::composite::gpu_probe::measure(probe.as_mut()).unwrap();
        println!("2D measured at launch: {:.2} times", measured.speedup());
    }
}
