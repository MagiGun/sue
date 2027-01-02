//! One line drawn while the view zooms: as wide on the screen as the pen
//! says at every moment, whole at every depth, and one step to undo.

use egui::{Event, Key, Modifiers, Pos2, vec2};
use sue_paint::endless::{Cell, Line};

use std::time::Duration;

use sue_core::clock::Instant;

use super::key;
use super::paint_endless::{Eye, Sight, lines, wave};

/// Where the line went, as it lies on the screen now, and how many times
/// as wide as the pen it is there.
#[derive(Default)]
struct Way(Vec<([f64; 2], f64)>);

impl Way {
    /// The view zoomed `by` levels at `at`.
    fn zoom(&mut self, at: Pos2, by: f64) {
        let (larger, about) = (by.exp2(), [at.x, at.y].map(f64::from));
        for (pos, wide) in &mut self.0 {
            *pos = [0, 1].map(|axis| about[axis] + (pos[axis] - about[axis]) * larger);
            *wide *= larger;
        }
    }

    /// Goes round and round the middle, `steps` frames, each `by` levels
    /// closer.
    fn round(&mut self, eye: &mut Eye, steps: usize, by: f64) {
        for _ in 0..steps {
            let turn = self.0.len() as f32 * 0.13;
            let to = eye.middle + vec2(turn.cos(), turn.sin()) * 130.0;
            let mut events = vec![Event::PointerMoved(to)];
            if by != 0.0 {
                events.push(Event::Zoom(by.exp2() as f32));
            }
            eye.driver.step(events);
            self.zoom(to, by);
            self.0.push(([to.x, to.y].map(f64::from), 1.0));
        }
    }

    /// Where of it can be seen well in `sight` and is not covered: every
    /// place where it is to be dark.
    fn missing(&self, eye: &Eye, sight: &Sight, wide: f64) -> Vec<(usize, Pos2)> {
        let mut out = Vec::new();
        for (at, ([x, y], times)) in self.0.iter().enumerate() {
            let pos = Pos2::new(*x as f32, *y as f32);
            if times * wide > 3.0 && eye.area.shrink(2.0).contains(pos) && sight.at(pos)[1] > 100 {
                out.push((at, pos));
            }
        }
        out
    }
}

/// Whether there is no paint at `at` nor next to it. The streaks of a
/// bristle brush are a little lighter at one level than at another, so a
/// single pixel does not say it.
fn is_bare(sight: &Sight, at: Pos2) -> bool {
    let near = -3..=3;
    near.clone().all(|y| {
        let mut row = near.clone();
        row.all(|x| sight.at(at + vec2(x as f32, y as f32))[1] > 130)
    })
}

/// How wide the line through `at` is on its way round `middle`.
fn width(sight: &Sight, middle: Pos2, at: Pos2) -> f32 {
    let out = (at - middle).normalized();
    let dark = |by: i32| sight.at(at + out * (by as f32 * 0.25))[1] < 128;
    let far = |way: i32| (0..400).take_while(|by| dark(by * way)).count() as f32;
    (far(1) + far(-1) - 1.0).max(0.0) * 0.25
}

fn there(eye: &Eye) -> Vec<(Cell, Line)> {
    lines(&eye.driver.runtime.engine.world.arena)
}

#[test]
fn one_line_goes_through_sixty_levels_and_back() {
    let mut eye = Eye::new("endless-spiral");
    let steps = eye.driver.runtime.engine.history.depth();
    let start = eye.middle + vec2(130.0, 0.0);
    let mut way = Way::default();
    eye.driver.step(vec![Event::PointerMoved(start)]);
    eye.driver.step(vec![Eye::press(start, true)]);
    way.0.push(([start.x, start.y].map(f64::from), 1.0));
    // Some of it with the view at rest, to compare with.
    way.round(&mut eye, 40, 0.0);
    let sight = eye.frame(Vec::new());
    let wide = f64::from(width(&sight, eye.middle, {
        let ([x, y], _) = way.0[20];
        Pos2::new(x as f32, y as f32)
    }));
    assert!(wide > 3.0, "{wide}");
    let mut seen = Vec::new();
    for (round, by) in [0.2, 0.2, 0.2, 0.0, -0.2, -0.2, -0.2, -0.2, 0.1]
        .into_iter()
        .enumerate()
    {
        way.round(&mut eye, 100, by);
        let sight = eye.frame(Vec::new());
        sight.shot(&format!("spiral-{round}"));
        // Where the pen was a moment ago, as wide as it is by now.
        let ([x, y], times) = way.0[way.0.len() - 4];
        let now = f64::from(width(&sight, eye.middle, Pos2::new(x as f32, y as f32)));
        seen.push((now, times * wide));
        let missing = way.missing(&eye, &sight, wide);
        assert!(missing.len() < 3, "{round}: {missing:?}");
    }
    for (now, right) in &seen {
        assert!((now - right).abs() < 1.5 + right * 0.15, "{seen:?}");
    }
    let last = way.0.last().unwrap().0;
    let last = Pos2::new(last[0] as f32, last[1] as f32);
    let before = eye.frame(Vec::new());
    eye.driver.step(vec![Eye::press(last, false)]);
    let after = eye.rest();
    after.shot("spiral-kept");
    let (worst, many) = before.unlike(&after, 90);
    assert!(many < 400, "it changed when it was kept: {worst} {many}");
    assert_eq!(eye.driver.runtime.engine.history.depth(), steps + 1);
    let whole = there(&eye);
    assert!(whole.len() > 20, "{}", whole.len());
    let parts: Vec<u32> = whole.iter().map(|(_, line)| line.part).collect();
    assert_eq!(parts, (1..=whole.len() as u32).collect::<Vec<_>>());
    // It is there at every depth.
    for round in 0..60 {
        eye.zoom(
            eye.middle,
            2.0_f32.powf(if round < 30 { 1.0 } else { -1.0 }),
            1,
        );
        way.zoom(eye.middle, if round < 30 { 1.0 } else { -1.0 });
        if round % 6 == 5 {
            let sight = eye.rest();
            sight.shot(&format!("spiral-back-{round}"));
            // Its very end is a point.
            let missing = way.missing(&eye, &sight, wide);
            assert!(missing.len() < 2, "{round}: {missing:?}");
        }
    }
    eye.driver.command("edit.undo");
    assert!(there(&eye).is_empty());
    eye.driver.command("edit.redo");
    assert_eq!(there(&eye), whole);
}

/// How far the view is in, as the Navigator says it.
fn percent(eye: &Eye) -> f64 {
    let texts = eye.driver.texts.iter();
    texts
        .filter_map(|(text, _)| text.strip_suffix('%')?.replace(',', "").parse::<f64>().ok())
        .fold(0.0, f64::max)
}

/// The wheel and the keys zoom while the button is held, a brush that lets
/// some of what is under it through shows its line once wherever it
/// crosses itself, and what shows while drawing is what is kept.
#[test]
fn the_wheel_and_the_keys_zoom_under_the_pen() {
    for tool in [
        "subtool.airbrush.Soft",
        "subtool.pen.G-pen",
        "subtool.eraser.Hard",
    ] {
        let mut eye = Eye::new("endless-wheel");
        for at in [-60.0, 0.0, 60.0] {
            eye.stroke(&wave(eye.middle + vec2(0.0, at), 420.0));
        }
        let under = there(&eye);
        eye.driver.command(tool);
        let steps = eye.driver.runtime.engine.history.depth();
        let start = eye.middle - vec2(150.0, 0.0);
        eye.driver.step(vec![Event::PointerMoved(start)]);
        eye.driver.step(vec![Eye::press(start, true)]);
        let first = percent(&eye);
        let mut to = start;
        for step in 0..120 {
            let turn = step as f32 * 0.21;
            to = start + vec2(step as f32 * 2.2, turn.sin() * 46.0);
            let mut events = vec![Event::PointerMoved(to)];
            // Closer, further away than it was, and closer again.
            let notch = if (30..90).contains(&step) { -1.0 } else { 1.0 };
            if step % 3 == 0 {
                events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(0.0, notch),
                    modifiers: Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                });
            }
            if step == 100 {
                events.push(key(Key::Plus, Modifiers::COMMAND));
            }
            eye.driver.step(events);
            if step == 29 {
                assert!(percent(&eye) > first * 2.0, "{} {first}", percent(&eye));
            }
        }
        // The view is still before it lifts.
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(4));
            eye.driver.step(Vec::new());
        }
        let before = eye.frame(Vec::new());
        before.shot(&format!("wheel-{tool}"));
        eye.driver.step(vec![Eye::press(to, false)]);
        let after = eye.rest();
        after.shot(&format!("wheel-{tool}-kept"));
        let (worst, many) = before.unlike(&after, 90);
        assert!(
            many < 500,
            "{tool}: it changed when it was kept: {worst} {many}"
        );
        assert_eq!(eye.driver.runtime.engine.history.depth(), steps + 1);
        let more = there(&eye).len() - under.len();
        assert!(more > 1, "{tool}: {more}");
        eye.driver.command("edit.undo");
        assert!(there(&eye) == under);
    }
}

/// However long the tiles take, what was drawn of a line stays in sight
/// through every level the view comes by, and nothing else goes away.
#[test]
fn nothing_goes_while_the_tiles_are_late() {
    for (tool, late) in [
        ("subtool.pen.G-pen", 30),
        ("subtool.pen.G-pen", 400),
        ("subtool.brush.Gouache", 30),
        ("subtool.brush.Gouache", 400),
    ] {
        let mut eye = Eye::new("endless-late");
        let far = eye.middle - vec2(0.0, 190.0);
        eye.stroke(&wave(far, 420.0));
        eye.rest();
        eye.driver.command(tool);
        let start = eye.middle + vec2(130.0, 0.0);
        let mut way = Way(vec![([start.x, start.y].map(f64::from), 1.0)]);
        eye.driver.step(vec![Event::PointerMoved(start)]);
        eye.driver.step(vec![Eye::press(start, true)]);
        way.round(&mut eye, 30, 0.0);
        sue_paint::drag_tiles_out(Some(Duration::from_millis(late)));
        let mut last = eye.frame(Vec::new());
        // How far the way was there in some frame before: a busy computer
        // lays the newest paint a little later.
        let mut newest = 0;
        for step in 0..110 {
            let by = if (35..85).contains(&step) { -0.2 } else { 0.2 };
            way.round(&mut eye, 1, by);
            let sight = eye.frame(Vec::new());
            // But for its thin beginning.
            let missing = way.missing(&eye, &sight, 6.0);
            let missing = missing.iter().filter(|(at, _)| *at > 4);
            let first = missing.clone().next().map(|(at, _)| *at);
            // Its very tip is thin, and the edges of its marks are a pixel
            // further in at one level than at another.
            let mut bare = missing.filter(|(_, at)| is_bare(&sight, *at));
            let gone = bare.find(|(at, _)| at + 4 < newest || at + 20 < way.0.len());
            newest = newest.max(first.unwrap_or(way.0.len()));
            if gone.is_some() {
                last.shot(&format!("late-{tool}-{late}-before"));
                sight.shot(&format!("late-{tool}-{late}-gone"));
            }
            assert!(gone.is_none(), "{tool} {late} {step}: {gone:?} {newest}");
            last = sight;
        }
        sue_paint::drag_tiles_out(None);
        let ([x, y], _) = way.0[way.0.len() - 1];
        let last = Pos2::new(x as f32, y as f32);
        eye.driver.step(vec![Eye::press(last, false)]);
        eye.rest();
        eye.driver.command("edit.undo");
        eye.driver.command("view.fit");
        assert_eq!(there(&eye).len(), 1);
    }
}

fn click(eye: &mut Eye, at: Pos2) {
    eye.driver.step(vec![Event::PointerMoved(at)]);
    eye.driver.step(vec![Eye::press(at, true)]);
    eye.driver.step(vec![Eye::press(at, false)]);
}

/// Puts the pen down with `events` and draws round and round while the
/// view goes 6 levels further in.
fn begin(eye: &mut Eye, events: Vec<Event>) -> (Way, Pos2) {
    let start = eye.middle + vec2(130.0, 0.0);
    eye.driver.step(vec![Event::PointerMoved(start)]);
    eye.driver.step(events);
    let mut way = Way(vec![([start.x, start.y].map(f64::from), 1.0)]);
    way.round(eye, 30, 0.2);
    let [x, y] = way.0[30].0;
    (way, Pos2::new(x as f32, y as f32))
}

/// It is picked, erased, given up and taken back as a whole.
#[test]
fn a_line_through_many_levels_is_one_line() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-one-line");
    let middle = eye.middle;
    eye.stroke(&wave(middle - vec2(0.0, 200.0), 300.0));
    let under = there(&eye);
    let steps = |eye: &Eye| eye.driver.runtime.engine.history.depth();
    let before = eye.rest();

    // A second finger gives it up, though much of it is kept already.
    let touch = |id: u64, phase, pos| Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase,
        pos,
        force: None,
    };
    let down = middle + vec2(130.0, 0.0);
    let (_, last) = begin(
        &mut eye,
        vec![
            touch(1, egui::TouchPhase::Start, down),
            Eye::press(down, true),
        ],
    );
    assert!(there(&eye).len() > under.len() + 1, "{}", there(&eye).len());
    eye.driver.step(vec![touch(
        2,
        egui::TouchPhase::Start,
        last + vec2(60.0, 0.0),
    )]);
    eye.driver.step(vec![
        touch(2, egui::TouchPhase::End, last + vec2(60.0, 0.0)),
        touch(1, egui::TouchPhase::End, last),
        Eye::press(last, false),
    ]);
    eye.rest();
    assert!(there(&eye) == under);
    assert_eq!(steps(&eye), 1);
    eye.driver.command("view.fit");
    let fitted = eye.rest();
    // So does Undo, which takes nothing else back.
    let (_, last) = begin(&mut eye, vec![Eye::press(down, true)]);
    assert!(there(&eye).len() > under.len() + 1);
    eye.driver.command("edit.undo");
    eye.driver.step(vec![Eye::press(last, false)]);
    eye.rest();
    assert!(there(&eye) == under);
    assert_eq!(steps(&eye), 1);
    eye.driver.command("view.fit");
    assert_eq!(eye.rest().unlike(&fitted, 1).1, 0);
    assert!(before.dark(eye.area) > 100);

    // Kept, it goes with one click.
    let (way, last) = begin(&mut eye, vec![Eye::press(down, true)]);
    eye.driver.step(vec![Eye::press(last, false)]);
    eye.rest();
    let whole = there(&eye);
    assert!(whole.len() > under.len() + 2);
    let ([x, y], _) = way.0[24];
    let on = Pos2::new(x as f32, y as f32);
    eye.driver.command("subtool.operation.Object");
    click(&mut eye, on);
    eye.rest();
    eye.driver.command("edit.clear");
    eye.rest();
    assert!(there(&eye) == under, "{}", there(&eye).len());
    eye.driver.command("edit.undo");
    assert!(there(&eye) == whole);
    // Copied and pasted it is one line again.
    click(&mut eye, on);
    eye.rest();
    eye.driver.command("edit.copy");
    eye.driver.command("edit.paste");
    eye.rest();
    let parts = |lines: &[(Cell, Line)]| {
        let parts = lines.iter().map(|(_, line)| line.part);
        parts.filter(|part| *part > 0).collect::<Vec<_>>()
    };
    let twice = parts(&there(&eye));
    let once = parts(&whole);
    assert_eq!(twice, [once.clone(), once].concat());
}

/// With Shift the way is straight from where it began, however much the
/// view zoomed since, and gets wider or narrower on the way.
#[test]
fn a_straight_line_goes_through_a_zoom() {
    for by in [0.2_f64, -0.2] {
        let mut eye = Eye::new("endless-straight");
        let held = |mut event: Event| {
            if let Event::PointerButton { modifiers, .. } = &mut event {
                *modifiers = Modifiers::SHIFT;
            }
            event
        };
        let start = eye.middle - vec2(60.0, 40.0);
        let to = eye.middle + vec2(60.0, 40.0);
        eye.driver.step(vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::PointerMoved(start),
        ]);
        eye.driver.step(vec![held(Eye::press(start, true))]);
        let mut way = Way(vec![([start.x, start.y].map(f64::from), 1.0)]);
        for _ in 0..15 {
            eye.driver
                .step(vec![Event::PointerMoved(to), Event::Zoom(by.exp2() as f32)]);
            way.zoom(to, by);
        }
        let before = eye.frame(Vec::new());
        before.shot(&format!("straight-{by}"));
        eye.driver.step(vec![held(Eye::press(to, false))]);
        eye.driver
            .step(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        let after = eye.rest();
        after.shot(&format!("straight-{by}-kept"));
        let (worst, many) = before.unlike(&after, 90);
        assert!(many < 300, "{by}: {worst} {many}");
        let ([x, y], _) = way.0[0];
        for step in 1..8 {
            let share = step as f32 / 8.0;
            let at = Pos2::new(x as f32, y as f32).lerp(to, share);
            if eye.area.contains(at) {
                assert!(after.at(at)[1] < 100, "{by}: {share} {at:?}");
            }
        }
        assert_eq!(eye.driver.runtime.engine.history.depth(), 1);
    }
}

/// What is far larger than the screen by now is no work any more: a soft
/// line that was drawn far into is there as soon as any other.
#[test]
fn a_soft_line_drawn_far_into_is_there_at_once() {
    for (tool, by) in [
        ("subtool.airbrush.Soft", 2.0),
        ("subtool.airbrush.Soft", 0.5),
        ("subtool.eraser.Soft", 1.6),
    ] {
        let mut eye = Eye::new("endless-far-into");
        eye.stroke(&wave(eye.middle, 420.0));
        eye.rest();
        eye.driver.command(tool);
        let way: Vec<Pos2> = (0..=16)
            .map(|at| {
                let turn = at as f32 * 0.25;
                eye.middle + vec2(turn.cos(), turn.sin()) * 130.0
            })
            .collect();
        eye.driver.step(vec![Event::PointerMoved(way[0])]);
        eye.driver.step(vec![Eye::press(way[0], true)]);
        for at in &way[1..] {
            eye.driver
                .step(vec![Event::PointerMoved(*at), Event::Zoom(by)]);
        }
        eye.driver.step(vec![Eye::press(way[16], false)]);
        let began = Instant::now();
        eye.rest().shot(&format!("far-into-{tool}-{by}"));
        let took = began.elapsed();
        assert!(took < Duration::from_secs(20), "{tool} {by}: {took:?}");
        assert!(there(&eye).len() > 8);
    }
}

/// What zooming far into a picture of real brushes and out again costs, as
/// people do it: the longest frames, and how long until all is sharp
/// (`--ignored --nocapture zooming_deep_cost`, `SUE_CORES=2` bound to two
/// of them for a small computer).
#[test]
#[ignore = "a benchmark: prints what deep zooms cost"]
fn zooming_deep_cost() {
    use sue_wm::AppletId;
    use sue_wm::ShellRequest;

    use super::paint_crisp::{REAL, Real, real_frame};
    use super::{NoTextures, PaintDriver, paint_middle, runtime};
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    sue_platform::serve_interface_first();
    let gpu = sue_platform::GpuContext::quick_for_tests().expect("a graphics card");
    let (runtime, root) = runtime("endless-deep-cost");
    std::fs::create_dir_all(&root).unwrap();
    let mut driver = PaintDriver::with(runtime.remembering(true), root);
    driver.command("file.new_endless");
    driver.settle(4);
    let middle = paint_middle(&driver.runtime);
    let brushes = [
        "pencil.Pencil",
        "pen.Textured pen",
        "brush.Oil paint",
        "brush.Round watercolor brush",
        "brush.Gouache",
        "pen.G-pen",
        "airbrush.Soft",
        "pencil.Charcoal",
    ];
    for (at, brush) in brushes.iter().cycle().take(48).enumerate() {
        let request = ShellRequest::AppletCommand {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            command: format!("subtool.{brush}"),
        };
        driver.runtime.request(request, &mut NoTextures, driver.now);
        // Every other one goes right by where it is zoomed in on.
        let way = (at as f32 * 2.4).sin_cos();
        let far = [1.5, 160.0][at % 16 / 8];
        let from = middle + vec2(way.1, way.0) * far;
        let points = wave(from, 90.0 + (at % 5) as f32 * 60.0);
        driver.step(vec![Event::PointerMoved(points[0])]);
        driver.step(vec![Eye::press(points[0], true)]);
        for at in points.iter().step_by(2) {
            driver.step(vec![Event::PointerMoved(*at)]);
        }
        driver.step(vec![Eye::press(points[points.len() - 1], false)]);
        driver.settle(3);
    }
    let count = lines(&driver.runtime.engine.world.arena).len();
    let mut host = Real::new(&gpu);
    sue_paint::wait_for_edits(sue_paint::Patience::Moment);
    driver.ctx = egui::Context::default();
    for _ in 0..60 {
        real_frame(&mut driver, &mut host, Vec::new());
    }
    println!("{count} lines, {} cores", sue_core::cores());
    // The window is larger than the one it was drawn in.
    let at = paint_middle(&driver.runtime);
    let dir = std::env::var_os("SUE_SHOT_DIR").map(std::path::PathBuf::from);
    let mut depth = 0;
    let mut run = |driver: &mut PaintDriver, times: f32, steps: usize| {
        let mut events = vec![vec![Event::PointerMoved(at)]];
        events.extend((0..steps).map(|_| vec![Event::Zoom(times)]));
        let began = Instant::now();
        let mut frames: Vec<Duration> = Vec::new();
        for events in events {
            let frame = Instant::now();
            frames.push(real_frame(driver, &mut host, events));
            // As often as a screen shows one.
            std::thread::sleep(Duration::from_micros(16_600).saturating_sub(frame.elapsed()));
        }
        let (moved, mut still, mut sharp) = (began.elapsed(), 0, began.elapsed());
        // How often what one looks at is different though nobody moves.
        let middle = |host: &Real| -> Vec<u8> {
            let wide = REAL[0] as usize * 4;
            let rows = host.seen.chunks_exact(wide).skip(at.y as usize - 400);
            let from = (at.x as usize - 700) * 4;
            (rows.take(800).step_by(4))
                .flat_map(|row| {
                    row[from..from + 1400 * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .step_by(4)
                })
                .flatten()
                .copied()
                .collect()
        };
        let (mut was, mut pops) = (middle(&host), 0);
        while still < 12 && began.elapsed() < moved + Duration::from_secs(20) {
            let frame = Instant::now();
            frames.push(real_frame(driver, &mut host, Vec::new()));
            let now = middle(&host);
            let pop = now.iter().zip(&was).filter(|(a, b)| a.abs_diff(**b) > 40);
            if pop.count() > 50 {
                pops += 1;
                if let Some(dir) = dir.as_ref().filter(|_| pops < 20) {
                    // What it was, beside what it is.
                    let both: Vec<u8> = (was.chunks(1400).zip(now.chunks(1400)))
                        .flat_map(|(a, b)| a.iter().chain(b).copied().collect::<Vec<u8>>())
                        .collect();
                    let png = sue_io::encode_png_rgba(700, 200, &both).unwrap();
                    std::fs::write(dir.join(format!("pop{depth:03}-{pops:02}.png")), png).unwrap();
                }
            }
            was = now;
            if driver.ctx.has_requested_repaint() {
                (still, sharp) = (0, began.elapsed());
            } else {
                still += 1;
            }
            std::thread::sleep(Duration::from_micros(8_000).saturating_sub(frame.elapsed()));
        }
        frames.sort();
        depth += (f64::from(times).log2() * steps as f64).round() as i64;
        let ms = |time: Duration| time.as_secs_f64() * 1e3;
        println!(
            "to {depth:3}: longest frame {:5.1} ms, half under {:4.1}; sharp {:6.0} ms after, in {pops} steps",
            ms(frames[frames.len() - 1]),
            ms(frames[frames.len() / 2]),
            ms(sharp.saturating_sub(moved)),
        );
        if let Some(dir) = &dir {
            let png = sue_io::encode_png_rgba(REAL[0], REAL[1], &host.seen).unwrap();
            std::fs::write(
                dir.join(format!("deep{depth:03}-{}.png", sue_core::cores())),
                png,
            )
            .unwrap();
        }
    };
    for _ in 0..8 {
        run(&mut driver, 2.0_f32.powf(0.1), 10);
    }
    run(&mut driver, 2.0_f32.powf(0.1), 80);
    run(&mut driver, 2.0_f32.powf(-0.1), 100);
    run(&mut driver, 2.0_f32.powf(-0.1), 100);
    run(&mut driver, 2.0_f32.powf(0.1), 50);
}
