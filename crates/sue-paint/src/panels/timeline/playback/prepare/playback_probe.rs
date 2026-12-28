//! Read-only CPU playback probe for a native 60 fps project.
//! SUE_PLAYBACK_FILE is required. Optional SUE_PLAYBACK_ settings are
//! BUDGET_MIB=80,20 (0 disables preparation), START=0, FRAMES=60,
//! FROM=START, LOOPS=3, WALL=1, DIVISOR=1. Frame numbers are zero based. No output files.

use super::{Buffer, Compositor, DESKTOP, MOBILE, SuePaint, anim, playback_view, world};
use crate::canvas::with_test_layers;
use std::time::Duration;
use sue_core::{Arena, EntityId, Rate, ReversibleTransaction, SueFile};
use sue_platform::{FormFactor, time::Instant};
use sue_wm::AppletContext;

fn option(key: &str, default: u32) -> u32 {
    std::env::var(format!("SUE_PLAYBACK_{key}"))
        .map_or(default, |text| text.parse().expect("unsigned integer"))
}

struct Shot {
    picture: EntityId,
    size: [u32; 2],
    first: u32,
    count: u32,
    from: u32,
    loops: u32,
    divisor: u32,
}

impl Shot {
    fn load(arena: &mut Arena) -> Self {
        let picture = arena
            .iter()
            .filter(|(_, e)| sue_model::picture::is_picture(e))
            .map(|(_, e)| e.id())
            .filter(|&id| anim::timeline(arena, id).is_some())
            .max_by_key(|&id| anim::timeline(arena, id).unwrap().tracks.len())
            .expect("picture with timeline");
        assert_eq!(anim::timeline(arena, picture).unwrap().rate, Rate::FPS_60);
        let size = sue_model::picture::size(arena.get_by_id(picture).unwrap()).unwrap();
        let length = anim::length(arena, picture);
        let first = option("START", 0);
        let count = option("FRAMES", 60);
        let from = option("FROM", first);
        let loops = option("LOOPS", 3);
        let divisor = option("DIVISOR", 1);
        assert!(matches!(divisor, 1 | 2 | 4));
        assert!((1..=600).contains(&count) && (1..=30).contains(&loops));
        assert!(first < length && count <= length - first);
        assert!((first..first + count).contains(&from));
        // Use the normal player and markers in this in-memory test copy.
        let mut settings = anim::setup::Settings::of(arena, picture);
        settings.start = first;
        settings.end = Some(first + count - 1);
        settings.apply(picture).apply(arena).unwrap();
        eprintln!(
            "playback size={size:?} first={first} frames={count} from={from} loops={loops} divisor={divisor} workers={}",
            crate::composite::workers()
        );
        Self {
            picture,
            size,
            first,
            count,
            from,
            loops,
            divisor,
        }
    }

    fn prepare(
        &self,
        paint: &mut SuePaint,
        cx: &mut AppletContext<'_>,
        ctx: &egui::Context,
        budget: usize,
    ) -> (u32, usize) {
        let mobile = budget == MOBILE;
        cx.view.form_factor = if mobile {
            FormFactor::Mobile
        } else {
            FormFactor::Desktop
        };
        let arena = &mut cx.world.arena;
        let mut play = anim::setup::Playback::of(arena, self.picture);
        play.render_first = budget > 0;
        play.real_time = true;
        play.preview_divisor = self.divisor;
        play.apply(self.picture).apply(arena).unwrap();
        paint.activate(arena, self.picture);
        paint.timeline_on = true;
        paint.looping = true;
        paint.anim_ui.preview_3d = world::Preview::Full;
        paint.go_to_frame(arena, i64::from(self.from));
        // Reset the active tile cache between cases. Match studio/frame.rs.
        let mut screen = Compositor::new(self.picture);
        screen.set_tile_memory(if mobile { 24 << 20 } else { 96 << 20 });
        paint.doc_mut().unwrap().compositor = screen;
        paint.animate(cx, ctx, None);
        let palette = cx
            .rice()
            .get_bool(crate::commands::PALETTE_ON_CANVAS)
            .unwrap_or(false);
        paint
            .doc_mut()
            .unwrap()
            .compositor
            .set_palette_colors(palette);
        paint.bring_screen(paint.active, None, cx);

        let start = Instant::now();
        paint.toggle_playback(cx);
        if !matches!(budget, 0 | DESKTOP | MOBILE) {
            let session = paint.doc().unwrap().playing.unwrap();
            let range = (self.first, self.first + self.count - 1);
            paint.anim_ui.buffer = Buffer::begin(
                self.picture,
                session,
                range,
                self.size,
                paint.anim_ui.preview_3d,
                budget,
            );
            if let Some(b) = paint.anim_ui.buffer.as_mut() {
                b.divisor = self.divisor;
            }
        }
        let mut passes = 0;
        let mut longest = Duration::ZERO;
        let mut over_tick = 0;
        while paint.preparing_frames().is_some() {
            let work = Instant::now();
            paint.animate(cx, ctx, None);
            let cost = work.elapsed();
            longest = longest.max(cost);
            over_tick += usize::from(cost.as_nanos() * 60 > 1_000_000_000);
            passes += 1;
            assert!(passes < 100_000, "preparation stalled");
        }
        let ms = start.elapsed().as_secs_f64() * 1000.;
        let (warm, charged) = paint
            .anim_ui
            .buffer
            .as_ref()
            .map_or((0, 0), |b| (b.frames.len() as u32, budget - b.remaining));
        eprintln!(
            "playback budget_mib={} prepared={warm}/{} charged_bytes={charged} prep_ms={ms:.3} passes={passes} palette={palette} worst_pass_ms={:.3} passes_over_tick={over_tick}",
            budget >> 20,
            self.count,
            longest.as_secs_f64() * 1000.
        );
        (warm, charged)
    }

    // Drive the real Cursor at exact 1x sample positions. Round each
    // timestamp up to a microsecond independently so Windows clock
    // precision cannot place a 60 Hz tick in the preceding frame.
    fn tick(
        &self,
        paint: &mut SuePaint,
        cx: &mut AppletContext<'_>,
        ctx: &egui::Context,
        n: u32,
        warm: u32,
    ) -> (u32, Duration) {
        let (start, from) = paint.doc().unwrap().playing.expect("transport stopped");
        assert_eq!(from, self.from);
        let at = self.first + (from - self.first + n) % self.count;
        cx.view.now = start + Duration::from_micros((u64::from(n) * 1_000_000).div_ceil(60));
        let begin = Instant::now();
        paint.animate(cx, ctx, None);
        paint.bring_screen(paint.active, None, cx);
        let elapsed = begin.elapsed();
        let doc = paint.doc_mut().unwrap();
        assert_eq!(doc.frame, at, "clock tick {n}");
        assert!(!doc.compositor.take_starved() && !doc.compositor.settling());
        assert_eq!(doc.compositor.display().1, self.size);
        if at - self.first < warm {
            // A rejected prepared frame would have discarded this buffer.
            let buffer = paint.anim_ui.buffer.as_ref().expect("buffer invalidated");
            assert_eq!(paint.doc().unwrap().playing, Some(buffer.session));
            assert!(buffer.frame(at).is_some());
        }
        (at, elapsed)
    }

    // Pace callbacks against a monotonic wall clock. A late callback must
    // advance to the real tick rather than pay back queued samples. Count
    // completed CPU frames separately from skipped and late ticks. This
    // deliberately excludes the GPU upload, display and audio device.
    fn wall_clock(
        &self,
        paint: &mut SuePaint,
        cx: &mut AppletContext<'_>,
        ctx: &egui::Context,
        warm: u32,
    ) {
        let from = paint.doc().unwrap().frame;
        let retained = paint.anim_ui.buffer.as_ref().map(|b| b.frames.len());
        paint.toggle_playback(cx);
        assert!(paint.doc().unwrap().playing.is_none());
        paint.toggle_playback(cx);
        assert!(paint.preparing_frames().is_none(), "pause lost the cache");
        assert_eq!(
            paint.anim_ui.buffer.as_ref().map(|b| b.frames.len()),
            retained
        );
        let (started, _) = paint.doc().unwrap().playing.unwrap();
        let ticks = self.loops * self.count;
        let deadline = |i: u32| Duration::from_nanos((u64::from(i) * 1_000_000_000).div_ceil(60));
        let mut next = 0;
        let mut late = 0;
        let mut hits = 0;
        let mut max_gap = Duration::ZERO;
        let mut prior = Duration::ZERO;
        let mut samples = Vec::new();
        let origin = Instant::now();
        while next < ticks {
            let remaining = deadline(next).saturating_sub(origin.elapsed());
            if !remaining.is_zero() {
                std::thread::sleep(remaining);
            }
            let elapsed = origin.elapsed();
            let now = (elapsed.as_nanos() * 60 / 1_000_000_000).min(u128::from(ticks)) as u32;
            if now >= ticks {
                break;
            }
            if now < next {
                continue;
            }
            cx.view.now = started + elapsed;
            paint.animate(cx, ctx, None);
            paint.bring_screen(paint.active, None, cx);
            let done = origin.elapsed();
            let frame = self.first + (from - self.first + now) % self.count;
            assert_eq!(
                paint.doc().unwrap().frame,
                frame,
                "clock drift on tick {now}"
            );
            if frame - self.first < warm {
                assert!(
                    paint
                        .anim_ui
                        .buffer
                        .as_ref()
                        .is_some_and(|b| b.frame(frame).is_some())
                );
                hits += 1;
            }
            next = now + 1;
            late += u32::from(done > deadline(next));
            max_gap = max_gap.max(done.saturating_sub(prior));
            prior = done;
            samples.push((frame, done - elapsed));
        }
        report("paced_cpu", &samples);
        eprintln!(
            "playback wall scheduled={ticks} completed={} skipped={} late={late} cached={hits} max_gap_ms={:.3} elapsed_ms={:.3}",
            samples.len(),
            ticks as usize - samples.len(),
            max_gap.as_secs_f64() * 1000.,
            origin.elapsed().as_secs_f64() * 1000.
        );
    }

    fn run(&self, paint: &mut SuePaint, cx: &mut AppletContext<'_>, budget: usize) {
        let ctx = egui::Context::default();
        let (warm, charged) = self.prepare(paint, cx, &ctx, budget);
        let mut mixed = Vec::new();
        for lap in 0..self.loops {
            let start = mixed.len();
            for i in 0..self.count {
                mixed.push(self.tick(paint, cx, &ctx, lap * self.count + i, warm));
            }
            report(&format!("lap_{}", lap + 1), &mixed[start..]);
        }
        report("all", &mixed);
        let (hits, misses): (Vec<_>, Vec<_>) = mixed
            .into_iter()
            .partition(|(at, _)| *at < self.first + warm);
        report("cached", &hits);
        report("fallback", &misses);

        // Replay just the retained prefix, including wraparound, with no
        // intervening CPU fallback rendering. The clock stays monotonic.
        let mut origin =
            self.loops * self.count + (self.first + self.count - self.from) % self.count;
        if warm > 0 {
            let mut isolated = Vec::new();
            for _ in 0..self.loops {
                for i in 0..warm {
                    isolated.push(self.tick(paint, cx, &ctx, origin + i, warm));
                }
                origin += self.count;
            }
            report("cached_only", &isolated);
        }

        // Keep this pass entirely outside the latency samples. Compare
        // every pixel, including every uncached tail and the loop seam.
        let mut reference = Compositor::new(self.picture);
        reference.set_tile_memory(0);
        let mut replay = Compositor::new(self.picture);
        replay.set_tile_memory(0);
        let palette = cx
            .rice()
            .get_bool(crate::commands::PALETTE_ON_CANVAS)
            .unwrap_or(false);
        reference.set_palette_colors(palette);
        replay.set_palette_colors(palette);
        let mut previous = None;
        let mut charges = Vec::new();
        for i in 0..self.count {
            let (at, _) = self.tick(paint, cx, &ctx, origin + i, warm);
            assert_eq!(at, self.first + i);
            let arena = &cx.world.arena;
            let seq = anim::timeline(arena, self.picture).unwrap();
            let mut view = playback_view(arena, self.picture, seq, at, 1);
            view.palette_colors = palette;
            let held = previous.is_some() && reference.view() == Some(&view);
            replay.set_view(Some(view.clone()));
            reference.set_view(Some(view));
            reference.sync(arena);
            assert!(!reference.take_starved() && !reference.settling());
            let actual = paint.doc().unwrap().compositor.display().0;
            let expected = reference.display().0;
            let proxy = if self.divisor == 1 {
                None
            } else {
                Some(reduced(expected, self.size, self.divisor))
            };
            let stored = proxy.as_deref().unwrap_or(expected);
            check_pixels(
                "playback",
                at,
                actual,
                if i < warm { stored } else { expected },
            );
            // Count the whole shot even if it exceeds the budget. Only
            // retain one predecessor, just enough to test strip sharing.
            if held {
                charges.push(0);
            } else {
                let (frame, cost) = reference
                    .prepare_preview(previous.as_ref(), usize::MAX, self.divisor)
                    .unwrap();
                previous = Some(frame);
                charges.push(cost);
            }
            // Also exercise unpacking for every tail frame that did not
            // fit in the actual playback budget.
            assert!(replay.show_prepared(arena, previous.as_ref().unwrap()));
            check_pixels("prepared", at, replay.display().0, stored);
        }
        let frame_link = |charge: &usize| {
            if *charge == 0 {
                0
            } else {
                *charge + super::FRAME_LINK
            }
        };
        let index_bytes = paint.anim_ui.buffer.as_ref().map_or(0, |b| {
            b.frames.capacity() * size_of::<std::sync::Arc<super::PreparedFrame>>()
        });
        assert_eq!(
            charges[..warm as usize]
                .iter()
                .map(frame_link)
                .sum::<usize>()
                + index_bytes,
            charged
        );
        let all = charges.iter().map(|b| frame_link(b) as u64).sum::<u64>()
            + u64::from(self.count) * size_of::<std::sync::Arc<super::PreparedFrame>>() as u64;
        eprintln!(
            "playback equal_frames={} full_charge_bytes={all} first_bytes={} additional_bytes={} per_frame_bytes={charges:?}",
            self.count,
            charges[0],
            all - charges[0] as u64
        );
        if option("WALL", 1) > 0 {
            self.wall_clock(paint, cx, &ctx, warm);
        }
        paint.toggle_playback(cx);
    }
}

// Independent, intentionally plain reference. Keep it out of timing.
fn reduced(rgba: &[u8], [width, height]: [u32; 2], step: u32) -> Vec<u8> {
    let mut pixels = vec![0; rgba.len()];
    let step = step as usize;
    let (w, h) = (width as usize, height as usize);
    for top in (0..h).step_by(step) {
        for left in (0..w).step_by(step) {
            let mut n = 0u32;
            let mut sum = [0u32; 4];
            let points = || {
                (top..(top + step).min(h))
                    .flat_map(|y| (left..(left + step).min(w)).map(move |x| (y * w + x) * 4))
            };
            for i in points() {
                let a = u32::from(rgba[i + 3]);
                for c in 0..3 {
                    sum[c] += u32::from(rgba[i + c]) * a;
                }
                sum[3] += a;
                n += 1;
            }
            let a = (sum[3] + n / 2) / n;
            if a != 0 {
                let mut color = [0; 4];
                color[3] = a as u8;
                for c in 0..3 {
                    color[c] = ((sum[c] + sum[3] / 2) / sum[3]) as u8;
                }
                for i in points() {
                    pixels[i..i + 4].copy_from_slice(&color);
                }
            }
        }
    }
    pixels
}

fn check_pixels(path: &str, at: u32, actual: &[u8], expected: &[u8]) {
    assert_eq!(actual.len(), expected.len());
    if actual != expected {
        let byte = actual
            .iter()
            .zip(expected)
            .position(|(a, b)| a != b)
            .unwrap();
        panic!(
            "{path} frame {at} byte {byte} got {} expected {}",
            actual[byte], expected[byte]
        );
    }
}

fn report(section: &str, samples: &[(u32, Duration)]) {
    if samples.is_empty() {
        return;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable_by_key(|&(_, cost)| cost);
    let n = sorted.len();
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let percentile = |p: usize| ms(sorted[(n * p).div_ceil(100) - 1].1);
    let (frame, worst) = sorted[n - 1];
    let total = sorted.iter().map(|&(_, t)| ms(t)).sum::<f64>();
    let late = sorted
        .iter()
        .filter(|(_, t)| t.as_nanos() * 60 > 1_000_000_000)
        .count();
    eprintln!(
        "playback {section} n={n} p50_ms={:.3} p95_ms={:.3} worst_ms={:.3} worst_frame={frame} over_tick={late} total_ms={total:.3} cpu_fps={:.2}",
        percentile(50),
        percentile(95),
        ms(worst),
        n as f64 * 1000. / total
    );
}

#[test]
#[ignore = "native CPU playback measurement using SUE_PLAYBACK_FILE"]
fn prepared_playback_from_project() {
    let Some(path) = std::env::var_os("SUE_PLAYBACK_FILE") else {
        eprintln!("Set SUE_PLAYBACK_FILE to a native 60 fps project");
        return;
    };
    with_test_layers(Vec::new(), |paint, cx, _| {
        cx.world.arena = SueFile::from_bytes(&std::fs::read(path).unwrap())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        let shot = Shot::load(&mut cx.world.arena);
        let budgets = std::env::var("SUE_PLAYBACK_BUDGET_MIB").unwrap_or_else(|_| "80,20".into());
        for text in budgets.split(',') {
            let mib: usize = text.trim().parse().expect("whole MiB");
            assert!(mib <= 512);
            shot.run(paint, cx, mib << 20);
        }
    });
}
