//! A short measurement of whether a GPU composites pictures faster than
//! the processor here, for the automatic choice of Sue Paint's canvas
//! (`display.gpu_compositing` set to auto).
//!
//! It paints what painting pays for each frame on a small picture of 16
//! layers over 1024 by 1024 pixels with a few blend modes, a clipped and
//! a masked layer: a change to one 64 pixel square of a layer (a tile
//! sent again) and frames of a soft airbrush stroke shown live. Both
//! compositors do the same frames through their real code, the GPU's
//! timed until the GPU is done, a few rounds each, and the best round of
//! each counts. The processor's side leaves out handing its screen image
//! to the GPU, and the GPU's leaves out making the canvas's smaller
//! levels; both cost about the same.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use sue_core::clock::Instant;

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::worker::{Brush, Canvas, Stroke};
use sue_core::txn::SetProperty;
use sue_core::{Arena, Color, EntityId, ReversibleTransaction};
use sue_model::brush::param;
use sue_model::picture;
use sue_platform::CanvasGpu;

use super::gpu::{GpuCompositor, GpuRenderError};
use super::{BrushLive, Compositor, LiveStroke, RenderOptions};
use crate::doc::{self, NewPicture};

/// The side of the measured picture.
const SIDE: u32 = 1024;
/// Its layers.
const LAYERS: usize = 16;
/// Rounds measured; the best of each side counts.
const ROUNDS: usize = 4;
/// Stroke frames in a round.
const STROKE_FRAMES: usize = 3;
/// Pen samples in a frame (240 a second at 60 frames a second).
const SAMPLES: usize = 4;
/// The canvas it draws into on the GPU it is given.
const CANVAS: u64 = u64::MAX - 0x9_0B5E;

/// How many times faster than the processor a GPU must composite the
/// measured frames before auto uses it: clearly, as the screen also
/// makes the canvas's smaller levels and shares the GPU with the window.
/// Measured on one machine (8 processor threads): its RTX 5070 7 to 11
/// times as fast, its two-unit Radeon of a Ryzen 7000 1.1 to 1.2 times.
/// A laptop's integrated GPU has several times the units of the latter.
pub const MARGIN: f64 = 2.0;

/// The same for a picture with a 3D layer: all but a GPU much slower at
/// compositing will do. Turning or posing a figure on a 2400 by 1800
/// picture with four processor cores took the small Radeon above 17 ms a
/// frame and the processor 38, while the two are a few milliseconds
/// apart at compositing a stroke.
pub const MARGIN_3D: f64 = 0.5;

/// What the measurement found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    /// The best round on the processor.
    pub cpu: Duration,
    /// The best round on the GPU, until the GPU was done.
    pub gpu: Duration,
    /// Of those, the best change of a tile on each (processor, GPU).
    pub tile: (Duration, Duration),
    /// How long the whole measurement took, picture making included.
    pub took: Duration,
}

impl Measured {
    /// Whether the GPU won by [`MARGIN`].
    #[must_use]
    pub fn gpu_wins(&self) -> bool {
        self.gpu_wins_by(MARGIN)
    }

    /// Whether the GPU was at least `margin` times as fast.
    #[must_use]
    pub fn gpu_wins_by(&self, margin: f64) -> bool {
        gpu_wins_by(margin, self.cpu, self.gpu)
    }

    /// How many times faster the GPU was (below 1: slower).
    #[must_use]
    pub fn speedup(&self) -> f64 {
        self.cpu.as_secs_f64() / self.gpu.as_secs_f64().max(1e-9)
    }
}

/// Whether a GPU that took `gpu` for what the processor did in `cpu` is
/// at least `margin` times as fast.
#[must_use]
pub fn gpu_wins_by(margin: f64, cpu: Duration, gpu: Duration) -> bool {
    gpu.as_secs_f64() * margin <= cpu.as_secs_f64() && !gpu.is_zero()
}

/// How many times auto measures a discrete GPU again after it lost (a
/// card busy at launch, with a game or a render, would otherwise leave
/// the canvas on the processor for the whole session).
pub const RETRIES: u32 = 6;

/// How long after the last measurement a discrete GPU that lost is
/// measured again when a picture opens, the first time; each try after
/// waits three times as long, up to [`RETRY_LONGEST`]: 20 s, 1 min,
/// 3 min, 9 min, then every 10 min, so a load of some minutes (a render,
/// a game) does not use up every try while it lasts.
pub const RETRY_ON_OPEN: Duration = Duration::from_secs(20);

/// The longest wait between two tries.
pub const RETRY_LONGEST: Duration = Duration::from_secs(600);

/// How long after the last measurement a discrete GPU that lost is
/// measured again with no picture opening, at the least.
pub const RETRY_AFTER: Duration = Duration::from_secs(180);

/// How long after the last measurement try `retries` (from 0) waits for a
/// picture to open (see [`RETRY_ON_OPEN`]).
#[must_use]
pub fn retry_wait(retries: u32) -> Duration {
    RETRY_ON_OPEN
        .saturating_mul(3_u32.saturating_pow(retries))
        .min(RETRY_LONGEST)
}

/// Whether auto measures the GPU again now: the last measurement found it
/// slower than the margin asks (`won` false), it is a discrete card (an
/// integrated GPU or a software one that loses is not busy, it is that
/// slow), it was measured again fewer than [`RETRIES`] times (`retries`),
/// and a picture just opened at least [`retry_wait`] after the last
/// measurement (`since`), or [`RETRY_AFTER`] (or that wait, if longer)
/// passed.
#[must_use]
pub fn measure_again(
    won: bool,
    discrete: bool,
    retries: u32,
    since: Duration,
    opened: bool,
) -> bool {
    let wait = retry_wait(retries);
    !won && discrete
        && retries < RETRIES
        && (since >= RETRY_AFTER.max(wait) || (opened && since >= wait))
}

/// Measures compositing on `gpu` against the processor (see the module).
/// It makes, uses and gives back a canvas and pages of its own on `gpu`.
///
/// # Errors
/// When the GPU cannot composite the picture or fails.
pub fn measure(gpu: &mut dyn CanvasGpu) -> Result<Measured, GpuRenderError> {
    let start = Instant::now();
    let mut probe = Probe::new();
    let mut on_gpu = GpuCompositor::shown(CANVAS);
    let result = probe.run(gpu, &mut on_gpu);
    on_gpu.release(gpu);
    gpu.free_canvas(CANVAS);
    let (cpu, gpu, tile) = result?;
    Ok(Measured {
        cpu,
        gpu,
        tile,
        took: start.elapsed(),
    })
}

/// The picture measured and its stroke.
struct Probe {
    arena: Arena,
    picture: EntityId,
    layers: Vec<EntityId>,
}

fn apply(arena: &mut Arena, mut edit: impl ReversibleTransaction<Arena>) {
    // A picture made here: its edits do not fail.
    let _ = edit.apply(arena);
}

impl Probe {
    fn new() -> Self {
        let mut arena = Arena::new();
        let (mut edit, picture) = doc::create(&NewPicture {
            name: "Probe".to_owned(),
            width: SIDE,
            height: SIDE,
            dpi: 72.0,
            paper: Some(Color::srgb8(255, 255, 255)),
            timelapse: false,
            deep: false,
        })
        .unwrap_or_else(|_| unreachable!("a picture of a valid size"));
        let _ = edit.apply(&mut arena);
        let mut layers: Vec<EntityId> = doc::layers(&arena, picture)
            .last()
            .map(|info| info.id)
            .into_iter()
            .collect();
        for index in layers.len()..LAYERS {
            if let Ok((spawn, id)) = doc::add_raster_layer(
                &arena,
                picture,
                layers.last().copied(),
                format!("Layer {index}"),
                None,
            ) {
                apply(&mut arena, spawn);
                layers.push(id);
            }
        }
        for (index, layer) in layers.iter().enumerate() {
            fill(&mut arena, *layer, index);
            let mode = match index % 8 {
                2 => "multiply",
                4 => "screen",
                6 => "overlay",
                7 => "add",
                _ => continue,
            };
            apply(&mut arena, SetProperty::new(*layer, picture::BLEND, mode));
        }
        if let Some(&clipped) = layers.get(5) {
            apply(&mut arena, SetProperty::new(clipped, picture::CLIP, true));
        }
        if let Some(&masked) = layers.get(9)
            && let Ok((edit, _)) = doc::new_mask(&arena, masked, |x, y| {
                if (x / 128 + y / 128) % 2 == 0 {
                    1.0
                } else {
                    0.4
                }
            })
        {
            apply(&mut arena, edit);
        }
        Self {
            arena,
            picture,
            layers,
        }
    }

    /// The best round of each side.
    fn run(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        on_gpu: &mut GpuCompositor,
    ) -> Result<(Duration, Duration, (Duration, Duration)), GpuRenderError> {
        let mut cpu = Compositor::new(self.picture);
        // Quiet frames after the first composite: the processor's
        // compositor then knows what each tile shows, as it does between
        // edits in Sue.
        let calm = |cpu: &mut Compositor, arena: &Arena| {
            for _ in 0..3 {
                cpu.sync(arena);
            }
        };
        calm(&mut cpu, &self.arena);
        let render = |on_gpu: &mut GpuCompositor, gpu: &mut dyn CanvasGpu, arena: &Arena| {
            let drawn = on_gpu.render(gpu, arena, self.picture, RenderOptions::default(), None);
            gpu.finish();
            drawn.map(|_| ())
        };
        render(on_gpu, gpu, &self.arena)?;
        // A 64 pixel square of a layer changed (a fill, a small edit).
        let mut tile = (Duration::MAX, Duration::MAX);
        for round in 0..ROUNDS {
            let layer = self.layers[3 + round % 4];
            let at = [64 + 192 * round as u32, 640];
            if let Some(raster) = doc::raster_mut(&mut self.arena, layer)
                && let Some(bytes) = raster.bytes_mut_in([at[0], at[1], 64, 64])
            {
                for y in at[1]..at[1] + 64 {
                    for x in at[0]..at[0] + 64 {
                        let i = ((y * SIDE + x) * 4) as usize;
                        bytes[i..i + 4].copy_from_slice(&[40, 90 + round as u8 * 30, 200, 255]);
                    }
                }
            }
            let start = Instant::now();
            cpu.sync(&self.arena);
            let on_cpu = start.elapsed();
            let start = Instant::now();
            render(on_gpu, gpu, &self.arena)?;
            tile = (tile.0.min(on_cpu), tile.1.min(start.elapsed()));
            calm(&mut cpu, &self.arena);
        }
        // Frames of a stroke shown live.
        let painted = self.layers[LAYERS / 2];
        let mut stroke = Stroke::on(
            &airbrush(),
            {
                let mut settings = Settings::new(Device::Pen);
                settings.seed = 0x5EED_0091;
                settings
            },
            1,
            Canvas {
                snapshot: doc::raster(&self.arena, painted).cloned(),
                ..Canvas::default()
            },
        );
        let live: Arc<dyn LiveStroke> = Arc::new(BrushLive::new(painted, stroke.live()));
        cpu.set_live(&self.arena, Some(Arc::clone(&live)));
        on_gpu.set_live(Some(live));
        render(on_gpu, gpu, &self.arena)?;
        let mut samples: VecDeque<Sample> = wavy().into();
        let mut queue = VecDeque::new();
        let visible = [0, 0, SIDE, SIDE];
        let mut strokes = (Duration::MAX, Duration::MAX);
        for _ in 0..ROUNDS {
            let (mut on_cpu, mut on_gpu_took) = (Duration::ZERO, Duration::ZERO);
            for _ in 0..STROKE_FRAMES {
                queue.extend(samples.drain(..SAMPLES.min(samples.len())));
                if stroke.update(&mut queue, None, None).is_err() {
                    break;
                }
                let rects: Vec<[u32; 4]> = stroke
                    .take_dirty()
                    .iter()
                    .map(|key| {
                        let [x, y] = key.origin();
                        let tile = sue_brush::buffer::TILE;
                        let at = |v: i32| v.max(0) as u32;
                        [at(x), at(y), at(x + tile), at(y + tile)]
                    })
                    .collect();
                let start = Instant::now();
                if !rects.is_empty() {
                    cpu.refresh_view(&self.arena, &rects, Some(painted), visible, 1);
                }
                on_cpu += start.elapsed();
                let start = Instant::now();
                on_gpu.live_changed(&rects);
                render(on_gpu, gpu, &self.arena)?;
                on_gpu_took += start.elapsed();
            }
            strokes = (strokes.0.min(on_cpu), strokes.1.min(on_gpu_took));
        }
        Ok((tile.0 + strokes.0, tile.1 + strokes.1, tile))
    }
}

/// Paints layer `index`: half the picture in its own place, in bands.
fn fill(arena: &mut Arena, layer: EntityId, index: usize) {
    let half = SIDE / 2;
    let x0 = (index as u32 * 97) % half;
    let y0 = (index as u32 * 61) % half;
    let tint = [(index * 47 % 256) as u8, (index * 91 % 256) as u8, 160];
    let Some(bytes) = doc::raster_mut(arena, layer).and_then(|raster| raster.bytes_mut()) else {
        return;
    };
    for y in y0..y0 + half {
        for x in x0..x0 + half {
            if (x / 48 + y / 64) % 4 == 3 {
                continue;
            }
            let shade = ((x + y) % 64) as u8;
            let at = ((y * SIDE + x) * 4) as usize;
            bytes[at..at + 4].copy_from_slice(&[
                tint[0].wrapping_add(shade),
                tint[1],
                tint[2].wrapping_sub(shade),
                220,
            ]);
        }
    }
}

/// A soft airbrush of 120 pixels.
fn airbrush() -> Brush {
    let mut preset = sue_brush::presets::find("sue.airbrush.soft")
        .unwrap_or_else(|| unreachable!("a built-in brush"));
    preset.set(param::SIZE, 120.0);
    Brush::new(preset, [0.12, 0.2, 0.55])
}

/// A wavy stroke across the picture, enough for every round.
fn wavy() -> Vec<Sample> {
    let count = ROUNDS * STROKE_FRAMES * SAMPLES;
    (0..count)
        .map(|i| {
            let t = i as f64 / count as f64;
            let x = 120.0 + 780.0 * t;
            let y = 400.0 + 160.0 * (t * 9.0).sin();
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            Sample::new(kind, [x as f32, y as f32], 1.0 + i as f64 / 240.0).pressing(0.8)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gpu_must_win_by_the_margin() {
        let ms = Duration::from_millis;
        let gpu_wins = |cpu, gpu| gpu_wins_by(MARGIN, cpu, gpu);
        assert!(gpu_wins(ms(30), ms(10)));
        assert!(gpu_wins(ms(20), ms(10)));
        assert!(!gpu_wins(ms(19), ms(10)));
        // As measured: an RTX 5070 and the Radeon of a Ryzen 7000.
        assert!(gpu_wins(ms(22), ms(3)));
        assert!(!gpu_wins(ms(24), ms(20)));
        assert!(!gpu_wins(ms(10), ms(10)));
        assert!(!gpu_wins(ms(10), ms(30)));
        assert!(!gpu_wins(ms(10), Duration::ZERO));
        let measured = Measured {
            cpu: ms(40),
            gpu: ms(10),
            tile: (ms(4), ms(1)),
            took: ms(300),
        };
        assert!(measured.gpu_wins());
        assert!((measured.speedup() - 4.0).abs() < 1e-9);
    }

    #[test]
    fn a_picture_with_3d_takes_any_gpu_not_much_slower() {
        let ms = Duration::from_millis;
        let wins = |cpu, gpu| gpu_wins_by(MARGIN_3D, cpu, gpu);
        // The Radeon of a Ryzen 7000, and one not as fast as it.
        assert!(wins(ms(24), ms(20)));
        assert!(wins(ms(24), ms(40)));
        assert!(!wins(ms(24), ms(60)));
        assert!(!wins(ms(24), Duration::ZERO));
    }

    #[test]
    fn a_discrete_gpu_that_lost_is_measured_again_a_few_times() {
        let s = Duration::from_secs;
        // Lost on a discrete card: again when a picture opens a while
        // later, or after some minutes.
        assert!(measure_again(false, true, 0, s(25), true));
        assert!(!measure_again(false, true, 0, s(25), false));
        assert!(measure_again(false, true, 0, s(200), false));
        // Not right after the last try, even when a picture opens.
        assert!(!measure_again(false, true, 0, s(5), true));
        // Each try waits three times as long, up to ten minutes.
        assert!(!measure_again(false, true, 1, s(40), true));
        assert!(measure_again(false, true, 1, s(60), true));
        assert!(!measure_again(false, true, 2, s(170), true));
        assert!(measure_again(false, true, 2, s(180), false));
        assert!(!measure_again(false, true, 3, s(500), true));
        assert!(measure_again(false, true, 3, s(540), true));
        assert_eq!(retry_wait(4), RETRY_LONGEST);
        assert_eq!(retry_wait(40), RETRY_LONGEST);
        // A few times only.
        assert!(measure_again(false, true, RETRIES - 1, s(600), true));
        assert!(!measure_again(false, true, RETRIES, s(10_000), true));
        // A GPU that won stays; an integrated or software one that lost
        // is that slow, not busy.
        assert!(!measure_again(true, true, 0, s(10_000), true));
        assert!(!measure_again(false, false, 0, s(10_000), true));
    }

    /// Keeps the test GPU busy for `SUE_LOAD_SECONDS` (60): the probe's
    /// picture composited again and again, a layer's opacity changed each
    /// frame so every tile is drawn. For trying `measure_again` with a
    /// busy card from a second process (`busy_card_is_measured_again`).
    #[test]
    #[ignore = "loads the GPU for a minute; run by hand"]
    fn load_the_gpu() {
        let seconds: u64 = std::env::var("SUE_LOAD_SECONDS")
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(60);
        let _ = super::super::gpu_tests::with_own_canvas(|canvas| {
            let mut probe = Probe::new();
            let mut on_gpu = GpuCompositor::shown(CANVAS);
            let start = Instant::now();
            let mut frames = 0_u64;
            while start.elapsed() < Duration::from_secs(seconds) {
                // Every render redraws the whole picture: a layer's
                // opacity changes before each, and the queue never runs
                // dry between rounds.
                for step in 0..32_u32 {
                    let opacity = 0.5 + f64::from((frames as u32 * 32 + step) % 64) / 128.0;
                    apply(
                        &mut probe.arena,
                        SetProperty::new(probe.layers[0], picture::OPACITY, opacity),
                    );
                    let _ = on_gpu.render(
                        canvas,
                        &probe.arena,
                        probe.picture,
                        RenderOptions::default(),
                        None,
                    );
                }
                canvas.finish();
                frames += 1;
            }
            println!("loaded the GPU {seconds} s, {frames} rounds");
        });
    }

    /// Auto's measurement and `measure_again` as Sue Paint runs them,
    /// for `SUE_RETRY_SECONDS` (420), a picture opening every 30 s: run
    /// it beside `load_the_gpu` to see a busy card win once it is free.
    #[test]
    #[ignore = "takes minutes; run by hand beside load_the_gpu"]
    fn busy_card_is_measured_again() {
        let seconds: u64 = std::env::var("SUE_RETRY_SECONDS")
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(420);
        let _ = super::super::gpu_tests::with_own_canvas(|canvas| {
            let start = Instant::now();
            let say = |measured: &Result<Measured, GpuRenderError>| match measured {
                Ok(m) => println!(
                    "{:>5.0} s: processor {:.2} ms, GPU {:.2} ms ({:.2} times): {}",
                    start.elapsed().as_secs_f64(),
                    m.cpu.as_secs_f64() * 1e3,
                    m.gpu.as_secs_f64() * 1e3,
                    m.speedup(),
                    if m.gpu_wins() { "GPU" } else { "processor" }
                ),
                Err(error) => println!("{:>5.0} s: failed {error}", start.elapsed().as_secs_f64()),
            };
            let mut last = measure(canvas);
            say(&last);
            let mut at = Instant::now();
            let mut retries = 0;
            let mut opened_at = Instant::now();
            while start.elapsed() < Duration::from_secs(seconds) {
                std::thread::sleep(Duration::from_secs(1));
                let opened = opened_at.elapsed() >= Duration::from_secs(30);
                if opened {
                    opened_at = Instant::now();
                }
                let won = last.as_ref().is_ok_and(Measured::gpu_wins);
                if measure_again(won, true, retries, at.elapsed(), opened) {
                    retries += 1;
                    last = measure(canvas);
                    at = Instant::now();
                    say(&last);
                }
            }
        });
    }

    #[test]
    fn the_probe_gives_an_answer_on_the_test_gpu() {
        let measured = super::super::gpu_tests::with_own_canvas(|canvas| measure(canvas));
        let Some(measured) = measured else {
            return;
        };
        let measured = measured.expect("measured");
        println!(
            "probe: processor {:.2} ms, GPU {:.2} ms ({:.2} times; a tile {:.2} against {:.2} ms), took {} ms, GPU wins: {}",
            measured.cpu.as_secs_f64() * 1e3,
            measured.gpu.as_secs_f64() * 1e3,
            measured.speedup(),
            measured.tile.0.as_secs_f64() * 1e3,
            measured.tile.1.as_secs_f64() * 1e3,
            measured.took.as_millis(),
            measured.gpu_wins()
        );
        assert!(measured.cpu > Duration::ZERO && measured.gpu > Duration::ZERO);
    }
}
