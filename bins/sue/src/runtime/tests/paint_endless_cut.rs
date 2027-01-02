//! The eraser that takes lines up to an intersection, on an endless canvas:
//! with plain and with whole brushes, far further in and in a turned view,
//! and a little of it in each frame where there are very many lines.

use std::time::Duration;

use egui::{Event, Pos2, Rect, Vec2, vec2};
use sue_core::clock::Instant;
use sue_paint::endless::{Cell, Line};

use super::paint_endless::{Eye, Sight, lines, wave};
use super::paint_endless_restyle::fill;

pub(super) fn there(eye: &Eye) -> Vec<(Cell, Line)> {
    lines(&eye.driver.runtime.engine.world.arena)
}

pub(super) fn steps(eye: &Eye) -> usize {
    eye.driver.runtime.engine.history.depth()
}

/// A plain pen, and half its width.
const PEN: (&str, f32) = ("subtool.pen.G-pen", 5.0);

/// Draws along the straight way from `from` to `to`.
fn straight(eye: &mut Eye, from: Pos2, to: Pos2) {
    let points: Vec<Pos2> = (0..=20)
        .map(|at| from + (to - from) * (at as f32 / 20.0))
        .collect();
    eye.stroke(&points);
}

/// Goes over `way` with the tool in hand.
pub(super) fn over(eye: &mut Eye, way: &[Pos2]) {
    lifted(eye, way);
    wait(eye);
}

/// The same, but the tool may be at work still.
pub(super) fn lifted(eye: &mut Eye, way: &[Pos2]) {
    eye.driver.step(vec![Event::PointerMoved(way[0])]);
    eye.driver.step(vec![Eye::press(way[0], true)]);
    for at in &way[1..] {
        eye.driver.step(vec![Event::PointerMoved(*at)]);
    }
    eye.driver.step(vec![Eye::press(way[way.len() - 1], false)]);
}

/// The same pixels outside of `area`: how many are not.
pub(super) fn other(a: &Sight, b: &Sight, area: Rect) -> usize {
    let mut out = 0;
    for y in 0..a.size[1] {
        for x in 0..a.size[0] {
            let at = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
            out += usize::from(!area.contains(at) && a.at(at) != b.at(at));
        }
    }
    out
}

/// Draws a wave and two lines across it and takes the piece between them.
fn take_the_middle(eye: &mut Eye, (pen, half): (&str, f32), name: &str) {
    let middle = eye.middle;
    let wide = 420.0;
    eye.driver.command(pen);
    eye.driver.settle(3);
    eye.stroke(&wave(middle, wide));
    eye.driver.command("subtool.pen.G-pen");
    eye.driver.settle(3);
    let across = [-90.0, 100.0];
    for x in across {
        straight(eye, middle + vec2(x, -110.0), middle + vec2(x, 110.0));
    }
    let (drawn, depth, before) = (there(eye), steps(eye), eye.rest());
    before.shot(&format!("{name}-before"));

    eye.driver.command("subtool.eraser.Vector");
    eye.driver.settle(4);
    // Once over the wave, between the two.
    let on = wave(middle, wide)[30];
    let way: Vec<Pos2> = (-4..=4).map(|y| on + vec2(0.0, y as f32 * 6.0)).collect();
    over(eye, &way);
    let (left, after) = (there(eye), eye.rest());
    after.shot(&format!("{name}-after"));
    assert_eq!(steps(eye), depth + 1, "{name}: one step");
    assert_eq!(left.len(), drawn.len() + 1, "{name}: two ends");
    for line in &drawn[drawn.len() - 2..] {
        assert!(left.contains(line), "{name}: the lines across stay");
    }
    // What is left looks as it did, all the rest too, and there is paper
    // where the piece was. Near the cuts it lay over what is left, as far
    // as half the width of the brush.
    let room = half + 4.0;
    let gone = Rect::from_min_max(
        middle + vec2(across[0] - room, -120.0),
        middle + vec2(across[1] + room, 120.0),
    );
    assert_eq!(other(&before, &after, gone), 0, "{name}: the ends stay");
    let empty = Rect::from_min_max(
        middle + vec2(across[0] + 30.0, -120.0),
        middle + vec2(across[1] - 30.0, 120.0),
    );
    let ink = |sight: &Sight| {
        let mut out = 0;
        for y in empty.top() as i32..empty.bottom() as i32 {
            for x in empty.left() as i32..empty.right() as i32 {
                out += usize::from(sight.at(Pos2::new(x as f32, y as f32))[1] < 250);
            }
        }
        out
    };
    assert!(ink(&before) > 100, "{name}: {}", ink(&before));
    assert_eq!(ink(&after), 0, "{name}: the piece is gone");

    eye.driver.command("edit.undo");
    assert!(there(eye) == drawn, "{name}: undone");
    assert!(eye.rest() == before, "{name}: undone");
    eye.driver.command("edit.redo");
    assert!(there(eye) == left, "{name}: done again");
    assert!(eye.rest() == after, "{name}: done again");
}

#[test]
fn a_line_is_erased_up_to_where_others_cross_it() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, half, name) in [
        ("subtool.pen.G-pen", 5.0, "erase-crossing-pen"),
        ("subtool.pencil.Pencil", 6.0, "erase-crossing-pencil"),
        ("subtool.brush.Gouache", 25.0, "erase-crossing-gouache"),
    ] {
        let mut eye = Eye::new(name);
        take_the_middle(&mut eye, (pen, half), name);
    }
}

/// Thirty levels further in than the first line, over that one.
#[test]
fn lines_far_further_in_are_erased_up_to_a_crossing() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-cut-deep");
    let middle = eye.middle;
    eye.stroke(&wave(middle + vec2(0.0, 150.0), 500.0));
    eye.zoom(middle, 2.0, 30);
    eye.driver.settle(4);
    let first = there(&eye)[0].clone();
    take_the_middle(&mut eye, PEN, "erase-crossing-deep");
    assert!(there(&eye)[0] == first);
    let deep = there(&eye)[1].0.level - first.0.level;
    assert!(deep >= 29, "{deep}");
}

#[test]
fn lines_are_erased_up_to_a_crossing_in_a_turned_view() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-cut-turned");
    for _ in 0..3 {
        eye.driver.command("view.rotate_left");
    }
    eye.driver.command("view.flip_h");
    eye.driver.settle(4);
    take_the_middle(&mut eye, PEN, "erase-crossing-turned");
}

/// An end that stuck out is gone up to the line it went past, each of them
/// in a drag along them all; one that nothing crosses goes whole; a filled
/// shape says why it stays.
#[test]
fn ends_that_stick_out_go() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-cut-ends");
    let middle = eye.middle;
    let side = middle + vec2(100.0, 0.0);
    straight(&mut eye, side - vec2(0.0, 150.0), side + vec2(0.0, 150.0));
    for y in [-90.0, -45.0, 0.0, 45.0, 90.0] {
        straight(&mut eye, middle + vec2(-200.0, y), middle + vec2(160.0, y));
    }
    let (drawn, depth, before) = (there(&eye), steps(&eye), eye.rest());
    before.shot("erase-ends-before");
    eye.driver.command("subtool.eraser.Vector");
    eye.driver.settle(4);
    // Fast: four moves for all of them.
    let way: Vec<Pos2> = (0..=4)
        .map(|at| middle + vec2(140.0, -120.0 + 60.0 * at as f32))
        .collect();
    over(&mut eye, &way);
    let (left, after) = (there(&eye), eye.rest());
    after.shot("erase-ends-after");
    assert_eq!((left.len(), steps(&eye)), (drawn.len(), depth + 1));
    assert!(left.contains(&drawn[0]));
    let out = Rect::from_min_max(middle + vec2(108.0, -140.0), middle + vec2(220.0, 140.0));
    assert!(before.dark(out) > 300);
    assert_eq!(after.dark(out), 0);
    let kept = Rect::from_min_max(middle + vec2(95.0, -160.0), middle + vec2(220.0, 160.0));
    assert_eq!(other(&before, &after, kept), 0);

    // The one across goes whole from where the first end meets it on.
    over(
        &mut eye,
        &[side + vec2(0.0, 130.0), side + vec2(0.0, 134.0)],
    );
    eye.rest().shot("erase-ends-across");
    assert_eq!(there(&eye).len(), drawn.len());
    let low = Rect::from_center_size(side + vec2(0.0, 125.0), Vec2::new(20.0, 50.0));
    assert!(after.dark(low) > 50);
    assert_eq!(eye.rest().dark(low), 0);

    // Filled, it stays and says so.
    eye.driver.command("subtool.figure.Filled_Rectangle");
    let corner = middle + vec2(-180.0, 130.0);
    eye.stroke(&[corner, corner + vec2(80.0, 60.0)]);
    let (drawn, depth) = (there(&eye), steps(&eye));
    eye.driver.command("subtool.eraser.Vector");
    eye.driver.settle(4);
    over(
        &mut eye,
        &[corner + vec2(30.0, 30.0), corner + vec2(40.0, 30.0)],
    );
    eye.driver.settle(4);
    assert!(there(&eye) == drawn && steps(&eye) == depth);
    let told = eye.driver.runtime.shell.message();
    let why = "A filled shape has no line to cut. Erase it with Whole line.";
    assert_eq!(told, Some((why, false)));
}

/// Lines all over the middle, every second one across the others, and the
/// eraser in hand.
fn net(tag: &str) -> Eye {
    let mut eye = Eye::new(tag);
    let middle = eye.middle;
    for at in -4..=4 {
        let by = at as f32 * 22.0;
        straight(
            &mut eye,
            middle + vec2(-130.0, by),
            middle + vec2(130.0, by + 9.0),
        );
        straight(
            &mut eye,
            middle + vec2(by, -110.0),
            middle + vec2(by + 9.0, 110.0),
        );
    }
    eye.driver.command("subtool.eraser.Vector");
    eye.driver.settle(4);
    eye
}

/// A way through most of them.
fn through(eye: &Eye) -> Vec<Pos2> {
    (0..=8)
        .map(|at| eye.middle + vec2(-105.0 + 26.0 * at as f32, -95.0 + 23.0 * at as f32))
        .collect()
}

/// What is there but for the numbers, which only say what lies on what.
fn looks(eye: &Eye) -> Vec<(Cell, Line)> {
    let mut lines = there(eye);
    for (at, (_, line)) in lines.iter_mut().enumerate() {
        line.order = at as i64;
    }
    lines
}

/// Has what is cut take as many frames as there are lines and places.
struct Slowly;

impl Slowly {
    fn new() -> Self {
        sue_paint::cut_lines_for(Some(Duration::ZERO));
        Self
    }
}

impl Drop for Slowly {
    fn drop(&mut self) {
        sue_paint::cut_lines_for(None);
    }
}

/// Goes on until the tool that lifted is done; how many frames it took. It
/// has to wait until the lines are known, which a worker sees to.
fn wait(eye: &mut Eye) -> usize {
    for frame in 0..20_000 {
        if !eye.driver.runtime.applets.holds_preview() {
            return frame;
        }
        std::thread::sleep(Duration::from_millis(1));
        eye.driver.step(Vec::new());
    }
    panic!("the tool comes to no end");
}

/// However little of it is done in a frame, the same is cut, in one step.
#[test]
fn erasing_a_little_in_each_frame_comes_to_the_same() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = net("endless-cut-whole");
    let (drawn, depth) = (there(&eye), steps(&eye));
    let way = through(&eye);
    over(&mut eye, &way);
    assert!(!eye.driver.runtime.applets.holds_preview());
    assert_eq!(steps(&eye), depth + 1);
    let (cut, pixels) = (looks(&eye), eye.rest());
    pixels.shot("erase-net-after");
    assert!(cut.len() > drawn.len() + 10, "{}", cut.len());

    let mut eye = net("endless-cut-slowly");
    assert!(there(&eye) == drawn);
    let slowly = Slowly::new();
    lifted(&mut eye, &way);
    // The pen is up, and most of it still to be done.
    assert!(eye.driver.runtime.applets.holds_preview());
    assert_eq!(steps(&eye), depth);
    let frames = wait(&mut eye);
    assert!(frames > 30, "{frames}");
    assert_eq!(steps(&eye), depth + 1);
    drop(slowly);
    assert!(looks(&eye) == cut);
    assert!(eye.rest() == pixels);
    let left = there(&eye);
    eye.driver.command("edit.undo");
    assert!(there(&eye) == drawn);
    eye.driver.command("edit.redo");
    assert!(there(&eye) == left);
}

/// Whatever comes next finds it done: undo and redo, another tool, a press
/// on a palette, a key, a line drawn, a second time over the lines, an
/// agent, and Sue Paint left.
#[test]
fn what_comes_after_erasing_finds_it_done() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = net("endless-cut-next");
    let (drawn, depth) = (there(&eye), steps(&eye));
    let way = through(&eye);
    over(&mut eye, &way);
    let (cut, pixels) = (looks(&eye), eye.rest());
    eye.driver.command("edit.undo");
    let _slowly = Slowly::new();
    let begin = |eye: &mut Eye| {
        assert!(there(eye) == drawn && steps(eye) == depth);
        lifted(eye, &way);
        assert!(eye.driver.runtime.applets.holds_preview());
        assert!(there(eye) != drawn || steps(eye) == depth);
    };
    let back = |eye: &mut Eye, name: &str| {
        assert!(!eye.driver.runtime.applets.holds_preview(), "{name}");
        assert_eq!(steps(eye), depth + 1, "{name}");
        assert!(looks(eye) == cut, "{name}");
        eye.driver.command("edit.undo");
    };

    begin(&mut eye);
    eye.driver.command("edit.undo");
    assert!(there(&eye) == drawn && steps(&eye) == depth);
    assert!(!eye.driver.runtime.applets.holds_preview());
    eye.driver.command("edit.redo");
    assert!(eye.rest() == pixels);
    back(&mut eye, "redo");

    begin(&mut eye);
    eye.driver.command("subtool.pen.G-pen");
    back(&mut eye, "another tool");
    eye.driver.command("subtool.eraser.Vector");
    eye.driver.settle(3);

    begin(&mut eye);
    let layer = eye.driver.rect_of("Layer 1").expect("the layer").center();
    eye.driver
        .step(vec![Event::PointerMoved(layer), Eye::press(layer, true)]);
    back(&mut eye, "a palette");
    eye.driver.step(vec![Eye::press(layer, false)]);
    eye.driver.settle(3);

    begin(&mut eye);
    eye.driver.runtime.finish_edits();
    back(&mut eye, "an agent");

    begin(&mut eye);
    eye.driver.step(vec![Event::Key {
        key: egui::Key::F9,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    back(&mut eye, "a key");

    // The next stroke of the same eraser waits for its turn.
    begin(&mut eye);
    let more = [
        eye.middle + vec2(-90.0, 60.0),
        eye.middle + vec2(-60.0, 75.0),
    ];
    lifted(&mut eye, &more);
    assert!(eye.driver.runtime.applets.holds_preview());
    wait(&mut eye);
    assert_eq!(steps(&eye), depth + 2, "one after the other");
    eye.driver.command("edit.undo");
    back(&mut eye, "one after the other");

    // A line goes on top of what is left.
    begin(&mut eye);
    eye.driver.command("subtool.pen.G-pen");
    eye.driver.command("edit.undo");
    eye.driver.command("subtool.eraser.Vector");
    eye.driver.settle(2);
    begin(&mut eye);
    eye.driver.command("view.rotate_left");
    back(&mut eye, "the view");
}

/// A second finger down takes the gesture back, whatever is done of it.
#[test]
fn erasing_given_up_half_way_puts_all_back() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = net("endless-cut-cancel");
    let (drawn, depth, before) = (there(&eye), steps(&eye), eye.rest());
    let _slowly = Slowly::new();
    let way = through(&eye);
    eye.driver.step(vec![Event::PointerMoved(way[0])]);
    eye.driver.step(vec![Eye::press(way[0], true)]);
    for at in &way[1..] {
        eye.driver.step(vec![Event::PointerMoved(*at)]);
    }
    for _ in 0..20_000 {
        if there(&eye) != drawn {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
        eye.driver.step(Vec::new());
    }
    assert!(there(&eye) != drawn);
    eye.driver.command("edit.undo");
    assert!(there(&eye) == drawn && steps(&eye) == depth);
    eye.driver.step(vec![Eye::press(way[8], false)]);
    assert!(!eye.driver.runtime.applets.holds_preview());
    assert!(there(&eye) == drawn && steps(&eye) == depth);
    assert!(eye.rest() == before);
}

/// Waits until all of a full canvas is drawn.
pub(super) fn quiet(eye: &mut Eye) {
    let mut still = 0;
    for _ in 0..100_000 {
        std::thread::sleep(Duration::from_millis(4));
        eye.driver.step(Vec::new());
        let busy = eye.driver.ctx.has_requested_repaint();
        still = if busy { 0 } else { still + 1 };
        if still == 6 {
            return;
        }
    }
    panic!("never rests");
}

/// What the longest frame is where 20,000 lines lie on each other, plain
/// and with a pencil's grain.
#[test]
#[ignore = "a benchmark: prints what erasing in a full picture costs"]
fn erase_cost() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for pen in ["subtool.pen.G-pen", "subtool.pencil.Pencil"] {
        let mut eye = Eye::new("endless-erase-cost");
        let middle = eye.middle;
        eye.driver.command(pen);
        eye.driver.settle(3);
        eye.stroke(&wave(middle, 200.0));
        let like = vec![there(&eye)[0].1.clone()];
        fill(&mut eye, &like);
        eye.driver.command("view.fit");
        eye.driver.command("subtool.eraser.Vector");
        quiet(&mut eye);
        let drawn = there(&eye).len();
        let way: Vec<Pos2> = (0..=60)
            .map(|at| middle - vec2(120.0, 0.0) + vec2(240.0, 30.0) * (at as f32 / 60.0))
            .collect();
        let mut cut = Vec::new();
        for limit in [Some(Duration::MAX), None] {
            sue_paint::wait_for_edits(sue_paint::Patience::Moment);
            sue_paint::cut_lines_for(limit);
            let mut frames = Vec::new();
            let mut step = |eye: &mut Eye, events: Vec<Event>| {
                let began = Instant::now();
                eye.driver.step(events);
                frames.push(began.elapsed());
                std::thread::sleep(Duration::from_millis(4));
            };
            let began = Instant::now();
            step(&mut eye, vec![Event::PointerMoved(way[0])]);
            step(&mut eye, vec![Eye::press(way[0], true)]);
            for at in &way[1..] {
                step(&mut eye, vec![Event::PointerMoved(*at)]);
            }
            step(&mut eye, vec![Eye::press(way[60], false)]);
            let lifted = began.elapsed();
            while eye.driver.runtime.applets.holds_preview() {
                step(&mut eye, Vec::new());
            }
            let (all, whole) = (frames.len(), began.elapsed());
            frames.sort();
            println!(
                "{pen}, {drawn} lines, limit {}: longest {:?}, 99 of 100 under {:?}, \
                 lifted after {lifted:?}, done after {whole:?}",
                if limit.is_some() { "off" } else { "on" },
                frames[all - 1],
                frames[all * 99 / 100],
            );
            sue_paint::cut_lines_for(None);
            sue_paint::wait_for_edits(sue_paint::Patience::NextStep);
            cut.push(looks(&eye));
            quiet(&mut eye);
            eye.rest().shot("erase-cost");
            eye.driver.command("edit.undo");
            quiet(&mut eye);
        }
        assert!(cut[0] == cut[1]);
        println!("{} lines after it", cut[0].len());
    }
}

/// A browser has no threads to paint on: tiles are painted between the
/// frames there, and an edit may come just when one is done. What shows
/// then has to be the same.
#[test]
fn edits_show_as_well_without_threads() {
    let tests = [
        "paint_endless_cut::ends_that_stick_out_go",
        "paint_endless_cut::what_comes_after_erasing_finds_it_done",
        "paint_endless_correct::a_line_is_pulled_into_shape",
        "paint_endless_lines::a_line_takes_its_brush_along",
    ];
    let done = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .args(tests.map(|test| format!("runtime::tests::{test}")))
        .env("SUE_WORKERS", "0")
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success() && told.contains("4 passed"),
        "{told}{}",
        String::from_utf8_lossy(&done.stderr)
    );
}
