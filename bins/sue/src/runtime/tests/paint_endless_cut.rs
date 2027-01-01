//! The eraser that takes lines up to an intersection, on an endless canvas:
//! with plain and with whole brushes, far further in and in a turned view.

use egui::{Event, Pos2, Rect, Vec2, vec2};
use sue_paint::endless::{Cell, Line};

use super::paint_endless::{Eye, Sight, lines, wave};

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
