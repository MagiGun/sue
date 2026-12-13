//! The canvas composited on the graphics card against the processor:
//! `SUE_SNAPSHOT_ONLY=gpu` opens the README's sample pictures (many
//! layers and blend modes, a comic page, an animation with onion skins,
//! a figure study) and shoots each with `display.gpu_compositing` off
//! and on (`<name>-cpu`, `<name>-gpu`). Every picture is also composited
//! straight through both compositors and compared pixel by pixel, and
//! the layers only the processor draws are hidden for a second round
//! (`<name>-gpu-only`), so the graphics card draws the rest. It runs on
//! the adapter the desktop window would take (`display.gpu_preference`,
//! or `SUE_GPU`, with `WGPU_BACKEND` choosing its API), measures it as
//! auto does at launch, and times each picture's first composite there.
//! The findings go to `gpu-report.txt` beside the pictures.

use std::fmt::Write as _;

use sue_core::{Arena, EntityId};
use sue_paint::composite::gpu::{GpuCompositor, cpu_only_layers};
use sue_paint::composite::{Compositor, RenderOptions};
use sue_platform::TextureUpload;
use sue_rice::RiceValue;
use sue_wm::ArenaEdit;

use super::super::Tour;
use super::readme_art;

/// The GPU canvas the comparison draws into.
const CANVAS: u64 = 0x0067_7075_5f63_6d70;

/// The largest difference of a channel between `a` and `b`, and how many
/// pixels differ at all.
fn differences(a: &[u8], b: &[u8]) -> (u8, usize) {
    let mut most = 0;
    let mut count = 0;
    for (p, q) in a.chunks(4).zip(b.chunks(4)) {
        let d = p
            .iter()
            .zip(q)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0);
        most = most.max(d);
        count += usize::from(d > 0);
    }
    (most, count)
}

/// `picture` composited over the checkerboard by the CPU compositor and
/// by the GPU compositor, compared: a line for the report.
fn composite_both(tour: &mut Tour<'_>, picture: EntityId) -> String {
    let arena: &Arena = &tour.runtime.engine.world.arena;
    let mut cpu = Compositor::new(picture);
    cpu.sync(arena);
    let (cpu_pixels, size, _) = cpu.display();
    let Some(gpu) = tour.camera.painter.canvas_gpu() else {
        return "no GPU canvas".to_owned();
    };
    let mut shown = GpuCompositor::shown(CANVAS);
    let start = sue_core::clock::Instant::now();
    let rendered = shown.render(gpu, arena, picture, RenderOptions::default(), None);
    gpu.finish();
    let first = start.elapsed().as_secs_f64() * 1e3;
    let line = match rendered {
        Ok(_) => match gpu.read(CANVAS, [0, 0, size[0], size[1]]) {
            Ok(gpu_pixels) => {
                let (most, count) = differences(cpu_pixels, &gpu_pixels);
                format!(
                    "composited {} x {}: most {most} a channel, {count} of {} pixels differ, \
                     {} MB on the GPU, first composite {first:.1} ms",
                    size[0],
                    size[1],
                    size[0] * size[1],
                    shown.memory() >> 20
                )
            }
            Err(error) => format!("could not read the GPU canvas: {error}"),
        },
        Err(error) => format!("left to the CPU: {error}"),
    };
    shown.release(gpu);
    gpu.free_canvas(CANVAS);
    line
}

/// The measurement auto makes at launch, on the window's GPU: a line
/// for the report. The program is made first and timed on its own.
fn probe_line(tour: &mut Tour<'_>) -> String {
    let Some(gpu) = tour.camera.painter.canvas_gpu() else {
        return "no GPU canvas to measure".to_owned();
    };
    let start = sue_core::clock::Instant::now();
    let made = gpu.program(
        sue_paint::composite::gpu::PROGRAM_KEY ^ 1,
        &sue_paint::composite::gpu::program(true),
    );
    let program = start.elapsed().as_secs_f64() * 1e3;
    if let Err(error) = made {
        return format!("the program failed: {error}");
    }
    let Some(mut canvas) = tour.camera.painter.canvas_gpu_probe() else {
        return "no GPU canvas to measure".to_owned();
    };
    match sue_paint::composite::gpu_probe::measure(canvas.as_mut()) {
        Ok(measured) => format!(
            "program made in {program:.0} ms; measured as auto does: processor {:.1} ms, GPU {:.1} ms \
             ({:.1} times as fast, took {} ms): auto composites on the {}",
            measured.cpu.as_secs_f64() * 1e3,
            measured.gpu.as_secs_f64() * 1e3,
            measured.speedup(),
            measured.took.as_millis(),
            if measured.gpu_wins() {
                "GPU"
            } else {
                "processor"
            }
        ),
        Err(error) => format!("program made in {program:.0} ms; the measurement failed: {error}"),
    }
}

/// Shoots the canvas as it is with compositing on the graphics card off
/// and on, and compares the two pictures.
fn shoot_both(tour: &mut Tour<'_>, name: &str, report: &mut String) -> Result<(), String> {
    let mut shots = Vec::new();
    for (setting, suffix) in [("off", "cpu"), ("on", "gpu")] {
        tour.set(
            sue_paint::GPU_COMPOSITING,
            RiceValue::Text(setting.to_owned()),
        );
        // Two frames to switch and come to rest.
        tour.settle();
        let file = format!("{name}-{suffix}");
        tour.shoot(&file)?;
        let path = tour.dir.join(format!("{file}.png"));
        let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
        let picture = sue_io::decode_png(&bytes).map_err(|error| error.to_string())?;
        shots.push(picture.tile);
    }
    let (cpu, gpu) = (&shots[0], &shots[1]);
    let line = match (cpu.bytes(), gpu.bytes()) {
        (Some(a), Some(b)) if a.len() == b.len() => {
            let (most, count) = differences(a, b);
            format!("screen: most {most} a channel, {count} pixels differ")
        }
        _ => "screen: the two pictures differ in size".to_owned(),
    };
    let _ = writeln!(report, "  {name}: {line}");
    Ok(())
}

/// Compares `picture`, shown on the canvas now, both ways; then again with
/// the layers only the CPU draws hidden.
fn compare(
    tour: &mut Tour<'_>,
    name: &str,
    picture: EntityId,
    report: &mut String,
) -> Result<(), String> {
    tour.paint_command("view.fit");
    let cpu_only = cpu_only_layers(
        &tour.runtime.engine.world.arena,
        picture,
        RenderOptions::default(),
        None,
    );
    let _ = writeln!(report, "{name}:");
    for (layer, what) in &cpu_only {
        let layer_name = tour
            .runtime
            .engine
            .world
            .arena
            .get_by_id(*layer)
            .map(|entity| entity.name().to_owned())
            .unwrap_or_default();
        let _ = writeln!(report, "  only the CPU draws {layer_name:?}: {what}");
    }
    let line = composite_both(tour, picture);
    let _ = writeln!(report, "  {line}");
    shoot_both(tour, name, report)?;
    if cpu_only.is_empty() {
        return Ok(());
    }
    // Hidden, the rest of the picture composites on the GPU.
    let hidden: Vec<EntityId> = cpu_only.iter().map(|(layer, _)| *layer).collect();
    let hide = tour
        .runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let mut edit = sue_paint::doc::Edit::new("Hide");
            for layer in &hidden {
                edit = edit.then(sue_core::txn::SetProperty::new(
                    *layer,
                    sue_model::picture::VISIBLE,
                    false,
                ));
            }
            cx.apply(ArenaEdit(edit)).is_ok()
        });
    if !hide {
        return Err(format!("the layers of {name} could not be hidden"));
    }
    let _ = writeln!(report, "{name}, those layers hidden:");
    let line = composite_both(tour, picture);
    let _ = writeln!(report, "  {line}");
    shoot_both(tour, &format!("{name}-gpu-only"), report)
}

/// Every comparison, in the order of the README.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1920, 1080];
    tour.camera.scale = 1.0;
    let mut report = String::new();
    let suits = tour.camera.painter.canvas_gpu_suits();
    let _ = writeln!(
        report,
        "The window would draw on {} (display.gpu_preference {:?}, SUE_GPU {}, WGPU_BACKEND {})",
        tour.runtime.engine.gpu_label().unwrap_or("no GPU"),
        crate::desktop::gpu_preference(),
        std::env::var("SUE_GPU").unwrap_or_else(|_| "unset".to_owned()),
        std::env::var("WGPU_BACKEND").unwrap_or_else(|_| "unset".to_owned())
    );
    let _ = writeln!(report, "GPU compositing worth measuring here: {suits:?}");
    let _ = writeln!(report, "{}", probe_line(tour));
    let make = |tour: &mut Tour<'_>,
                make: fn(&mut sue_wm::AppletContext<'_>) -> Option<EntityId>| {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, make)
    };
    let (dusk, _, _) = tour
        .runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, readme_art::dusk)
        .ok_or("the landscape could not be made")?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("tool.hand");
    compare(tour, "dusk", dusk, &mut report)?;

    let page = make(tour, readme_art::comic).ok_or("the comic page could not be made")?;
    tour.settle();
    compare(tour, "comic", page, &mut report)?;

    let ball = tour
        .runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let ball = readme_art::bounce(cx)?;
            let onion = sue_paint::anim::Onion {
                before: 2,
                after: 2,
                mode: 1,
                before_color: [70, 110, 235],
                after_color: [40, 170, 95],
                opacity: Some((0.5, 0.2)),
            };
            let edit = sue_paint::doc::set(ball, sue_paint::anim::ONION, onion.to_text());
            cx.apply(ArenaEdit(edit)).ok()?;
            Some(ball)
        })
        .ok_or("the animation could not be made")?;
    tour.settle();
    tour.paint_command("window.timeline");
    tour.paint_command("anim.onion");
    tour.paint_command("anim.first");
    for _ in 0..6 {
        tour.paint_command("anim.next");
    }
    compare(tour, "animation", ball, &mut report)?;

    let pose = make(tour, readme_art::pose_study).ok_or("the study could not be made")?;
    tour.settle();
    compare(tour, "study", pose, &mut report)?;

    tour.set(
        sue_paint::GPU_COMPOSITING,
        RiceValue::Text("auto".to_owned()),
    );
    println!("{report}");
    std::fs::write(tour.dir.join("gpu-report.txt"), report).map_err(|error| error.to_string())
}
