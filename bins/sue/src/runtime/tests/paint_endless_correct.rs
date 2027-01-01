//! Correct Line on an endless canvas: with plain and with whole brushes,
//! far further in, in a turned view and along lines drawn while the view
//! zoomed. What a tool does not touch keeps its numbers and its pixels.

use std::time::Duration;

use egui::{Event, Pos2, Rect, Vec2, vec2};
use sue_core::clock::Instant;
use sue_paint::endless::restyle::widest;
use sue_paint::endless::{Cell, Line};

use super::next_frame_input;
use super::p6_tools_a::{choose, scroll_tool_property};
use super::paint_endless::{Eye, Sight, wave};
use super::paint_endless_cut::{lifted, other, over, quiet, steps, there};
use super::paint_endless_pick::click;
use super::paint_endless_restyle::fill;

/// Takes up a sub tool of Correct Line.
fn take(eye: &mut Eye, name: &str) {
    eye.driver.command(&format!("subtool.correct_line.{name}"));
    eye.driver.settle(4);
}

/// Has `row` of Tool Property on screen.
fn show(eye: &mut Eye, row: &str) {
    for _ in 0..2 {
        // The first time it goes, if it is behind another one.
        if eye.driver.rect_of(row).is_none() {
            eye.driver.command("window.tool_property");
            eye.driver.settle(4);
        }
    }
    for _ in 0..6 {
        if eye.driver.rect_of(row).is_some() {
            return;
        }
        scroll_tool_property(&mut eye.driver, -60.0);
    }
    panic!("{row} in Tool Property: {:?}", eye.driver.texts);
}

fn check(eye: &mut Eye, row: &str) {
    show(eye, row);
    eye.driver.click_text(row);
    eye.driver.settle(3);
}

/// The pens all of this is done with, and how far past its middle each
/// lays something.
const PENS: [(&str, f32, &str); 3] = [
    ("subtool.pen.G-pen", 10.0, "pen"),
    ("subtool.pencil.Pencil", 12.0, "pencil"),
    ("subtool.brush.Gouache", 40.0, "gouache"),
];

/// Draws a wave and another one under it.
fn two(eye: &mut Eye, pen: &str) -> Vec<Pos2> {
    let middle = eye.middle;
    eye.driver.command(pen);
    eye.driver.settle(3);
    let way = wave(middle - vec2(0.0, 90.0), 420.0);
    eye.stroke(&way);
    eye.stroke(&wave(middle + vec2(0.0, 150.0), 420.0));
    way
}

/// The line `at` ended as `is`, one step and nothing else different, and
/// it comes back and goes again to the same pixels.
struct Kept {
    drawn: Vec<(Cell, Line)>,
    depth: usize,
    before: Sight,
}

impl Kept {
    fn new(eye: &mut Eye, name: &str) -> Self {
        let before = eye.rest();
        before.shot(&format!("correct-{name}-before"));
        Self {
            drawn: there(eye),
            depth: steps(eye),
            before,
        }
    }

    /// `near` is where it may look different. What shows now.
    fn against(&self, eye: &mut Eye, near: Rect, name: &str) -> Sight {
        let (now, after) = (there(eye), eye.rest());
        after.shot(&format!("correct-{name}-after"));
        assert_eq!(steps(eye), self.depth + 1, "{name}: one step");
        let low = self.drawn.last().unwrap();
        assert!(now.contains(low), "{name}: the other line stays");
        assert!(now != self.drawn, "{name}: it did something");
        assert_eq!(
            other(&self.before, &after, near),
            0,
            "{name}: the rest stays"
        );
        eye.driver.command("edit.undo");
        assert!(there(eye) == self.drawn, "{name}: undone");
        assert!(eye.rest() == self.before, "{name}: undone");
        eye.driver.command("edit.redo");
        assert!(there(eye) == now, "{name}: done again");
        assert!(eye.rest() == after, "{name}: done again");
        after
    }
}

/// The box around the places `way` goes through, `by` larger.
fn around(way: &[Pos2], by: f32) -> Rect {
    Rect::from_points(way).expand(by)
}

/// Where a line along `way` may look different once it changed in `near`:
/// a brush that lays dabs lays them anew from there to its end.
fn rest_of(way: &[Pos2], near: Rect, pen: &str) -> Rect {
    if pen == PENS[0].0 {
        near
    } else {
        near.union(around(way, 40.0))
    }
}

/// Makes the middle of a wave wider, and the other wave stays.
fn widen(eye: &mut Eye, (pen, half, _): (&str, f32, &str), name: &str) {
    let way = two(eye, pen);
    take(eye, "Adjust_line_width");
    let kept = Kept::new(eye, name);
    // There and back, a few times.
    let part = &way[20..40];
    let mut path: Vec<Pos2> = Vec::new();
    for _ in 0..4 {
        path.extend(part);
        path.extend(part.iter().rev());
    }
    over(eye, &path);
    let near = around(part, 20.0 + 2.0 * half + 8.0);
    let after = kept.against(eye, rest_of(&way, near, pen), name);
    let (was, is) = (kept.before.dark(near), after.dark(near));
    assert!(is > was + 400, "{name}: {was} {is}");
    let (was, is) = (&kept.drawn, there(eye));
    assert_eq!(was.len(), is.len(), "{name}");
}

#[test]
fn a_line_gets_wider_where_the_tool_goes() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for pen in PENS {
        let mut eye = Eye::new(&format!("endless-widen-{}", pen.2));
        widen(&mut eye, pen, &format!("width-{}", pen.2));
    }
}

/// Thirty levels further in, in a view that is turned and mirrored.
#[test]
fn a_line_gets_wider_deep_in_a_turned_view() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-widen-deep");
    let middle = eye.middle;
    eye.stroke(&wave(middle + vec2(0.0, 150.0), 500.0));
    eye.zoom(middle, 2.0, 30);
    for _ in 0..3 {
        eye.driver.command("view.rotate_left");
    }
    eye.driver.command("view.flip_h");
    eye.driver.settle(4);
    let first = there(&eye)[0].clone();
    widen(&mut eye, PENS[1], "width-deep");
    assert!(there(&eye)[0] == first);
    assert!(there(&eye)[1].0.level - first.0.level >= 29);
}

/// Draws along `way` while the view zooms in round the pen.
fn through(eye: &mut Eye, way: &[Pos2]) {
    eye.driver.step(vec![Event::PointerMoved(way[0])]);
    eye.driver.step(vec![Eye::press(way[0], true)]);
    for (at, pos) in way[1..].iter().enumerate() {
        let mut events = vec![Event::PointerMoved(*pos)];
        if (15..35).contains(&at) {
            events.push(Event::Zoom(1.1));
        }
        eye.driver.step(events);
    }
    eye.driver.step(vec![Eye::press(way[way.len() - 1], false)]);
}

/// Each of `parts`, which are one line, begins where the one before it
/// ends, as wide.
fn hold_together(parts: &[(Cell, Line)]) {
    for pair in parts.windows(2) {
        let map = pair[0].0.map(&pair[1].0).unwrap();
        let end = pair[0].1.knots.last().unwrap().mapped(&map);
        let start = pair[1].1.knots[0];
        let off = (end.at[0] - start.at[0]).hypot(end.at[1] - start.at[1]);
        let wide = (end.radius - start.radius).abs();
        assert!(
            off < 0.01 && wide < 0.02 + start.radius * 0.01,
            "{off} {wide}"
        );
        // Numbers that go on are one line.
        assert_eq!(pair[0].1.part + 1, pair[1].1.part);
        assert_eq!(pair[0].1.order + 1, pair[1].1.order);
    }
}

/// A line drawn while the view zoomed is several parts, which stay one
/// line: where they meet they are as wide as each other.
#[test]
fn a_line_drawn_through_a_zoom_gets_wider_as_one() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, _, name) in &PENS[..2] {
        let mut eye = Eye::new(&format!("endless-widen-zoomed-{name}"));
        let middle = eye.middle;
        eye.driver.command(pen);
        eye.driver.settle(3);
        through(&mut eye, &wave(middle, 360.0));
        take(&mut eye, "Adjust_line_width");
        let (before, drawn, depth) = (eye.rest(), there(&eye), steps(&eye));
        before.shot(&format!("correct-width-zoomed-{name}-before"));
        assert!(drawn.len() > 2, "{name}: {}", drawn.len());
        let path: Vec<Pos2> = (0..=60)
            .map(|at| middle + vec2(-250.0 + 500.0 * at as f32 / 60.0, 0.0))
            .collect();
        for _ in 0..3 {
            over(&mut eye, &path);
        }
        let (after, now) = (eye.rest(), there(&eye));
        after.shot(&format!("correct-width-zoomed-{name}-after"));
        assert_eq!((now.len(), steps(&eye)), (drawn.len(), depth + 3), "{name}");
        let mut wider = 0;
        for (was, is) in drawn.iter().zip(&now) {
            assert_eq!((was.1.order, was.1.part), (is.1.order, is.1.part));
            assert!(widest(&is.1) >= widest(&was.1) * 0.999, "{name}");
            wider += usize::from(was.1 != is.1);
        }
        assert!(wider > 1, "{name}: {wider} parts are wider");
        hold_together(&now);
        for _ in 0..3 {
            eye.driver.command("edit.undo");
        }
        assert!(there(&eye) == drawn && eye.rest() == before, "{name}");
        for _ in 0..3 {
            eye.driver.command("edit.redo");
        }
        assert!(there(&eye) == now && eye.rest() == after, "{name}");
    }
}

/// Process whole line: once, over all of the line, however often the tool
/// comes over it.
#[test]
fn a_whole_line_gets_wider_once() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-widen-whole");
    let way = two(&mut eye, PENS[0].0);
    take(&mut eye, "Adjust_line_width");
    check(&mut eye, "Process whole line");
    let drawn = there(&eye);
    let path = [&way[20..30], &way[25..35]].concat();
    over(&mut eye, &path);
    let now = there(&eye);
    assert!(now[1] == drawn[1]);
    assert_eq!(now[0].1.knots.len(), drawn[0].1.knots.len());
    for (was, is) in drawn[0].1.knots.iter().zip(&now[0].1.knots) {
        assert_eq!(was.at, is.at);
        // One pixel all in all, by the setting it starts with.
        assert!((is.radius - was.radius - 0.5).abs() < 1e-3);
    }
}

/// Goes over `way` with a pen, pressed as hard as `force` says.
fn pressed(eye: &mut Eye, way: &[Pos2], force: impl Fn(f32) -> f32) {
    let touch = |phase, pos, force| Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase,
        pos,
        force: Some(force),
    };
    let last = way.len() - 1;
    for (at, pos) in way.iter().enumerate() {
        let force = force(at as f32 / last as f32);
        let phase = if at == 0 {
            egui::TouchPhase::Start
        } else {
            egui::TouchPhase::Move
        };
        let mut events = vec![touch(phase, *pos, force), Event::PointerMoved(*pos)];
        if at == 0 {
            events.push(Eye::press(*pos, true));
        }
        eye.driver.step(events);
    }
    eye.driver.step(vec![
        touch(egui::TouchPhase::End, way[last], 0.0),
        Eye::press(way[last], false),
    ]);
}

/// Redraw vector line width: the line is thin where the pen was hardly
/// pressed, and stays where it was not gone over.
#[test]
fn a_line_takes_the_width_of_a_second_pen_stroke() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, half, name) in PENS {
        let mut eye = Eye::new(&format!("endless-trace-{name}"));
        let way = two(&mut eye, pen);
        take(&mut eye, "Redraw_vector_line_width");
        let name = format!("trace-{name}");
        let kept = Kept::new(&mut eye, &name);
        let part = &way[16..46];
        pressed(&mut eye, part, |t| 1.0 - 0.9 * t);
        let near = rest_of(&way, around(part, 10.0 + 2.0 * half), pen);
        let after = kept.against(&mut eye, near, &name);
        let at =
            |sight: &Sight, at: Pos2| sight.dark(Rect::from_center_size(at, Vec2::splat(60.0)));
        let (was, is) = (at(&kept.before, part[26]), at(&after, part[26]));
        assert!(is * 2 < was, "{name}: {was} {is}");
    }
}

/// `count` places from one place to another.
fn steps_to(from: Pos2, to: Pos2, count: usize) -> Vec<Pos2> {
    (0..=count)
        .map(|at| from + (to - from) * (at as f32 / count as f32))
        .collect()
}

/// How many pixels are dark around `at`.
fn ink(sight: &Sight, at: Pos2) -> usize {
    sight.dark(Rect::from_center_size(at, Vec2::splat(12.0)))
}

/// Pinch vector line: the line comes along with the hand, and its ends and
/// what is farther away stay.
fn pinch(eye: &mut Eye, (pen, half, name): (&str, f32, &str)) {
    let way = two(eye, pen);
    take(eye, "Pinch_vector_line");
    let name = format!("pinch-{name}");
    let kept = Kept::new(eye, &name);
    let to = way[30] + vec2(6.0, -60.0);
    over(eye, &steps_to(way[30], to, 12));
    let near = Rect::from_two_pos(way[30], to).expand(60.0 + half);
    let after = kept.against(eye, rest_of(&way, near, pen), &name);
    assert!(ink(&after, to) > 4, "{name}: {}", ink(&after, to));
    assert!(ink(&kept.before, to) == 0, "{name}");
    let (was, is) = (&kept.drawn, there(eye));
    assert_eq!(was.len(), is.len(), "{name}");
    let at = was.len() - 2;
    assert_eq!(was[at].1.knots[0], is[at].1.knots[0], "{name}");
    assert_eq!(was[at].1.knots.last(), is[at].1.knots.last(), "{name}");
}

/// Redraw vector line: a stretch of it goes another way.
fn redraw(eye: &mut Eye, (pen, half, name): (&str, f32, &str)) {
    let way = two(eye, pen);
    take(eye, "Redraw_vector_line");
    let name = format!("redraw-{name}");
    let kept = Kept::new(eye, &name);
    // A bow over the middle of it.
    let (from, to) = (way[15], way[45]);
    let path: Vec<Pos2> = (0..=30)
        .map(|at| {
            let t = at as f32 / 30.0;
            let up = (t * std::f32::consts::PI).sin() * 90.0;
            from + (to - from) * t - vec2(0.0, up)
        })
        .collect();
    over(eye, &path);
    let near = around(&path, half + 20.0).union(around(&way[15..46], half + 20.0));
    let after = kept.against(eye, rest_of(&way, near, pen), &name);
    assert!(
        ink(&after, path[15]) > 4 && ink(&kept.before, path[15]) == 0,
        "{name}"
    );
    assert!(
        ink(&after, way[30]) * 4 < ink(&kept.before, way[30]),
        "{name}"
    );
    assert_eq!(there(eye).len(), kept.drawn.len(), "{name}");
}

/// Connect vector lines: two halves with a gap become one line.
fn connect(eye: &mut Eye, (pen, half, name): (&str, f32, &str)) {
    let middle = eye.middle;
    eye.driver.command(pen);
    eye.driver.settle(3);
    let up = wave(middle - vec2(0.0, 90.0), 420.0);
    eye.stroke(&up[..30]);
    let back: Vec<Pos2> = up[31..].iter().rev().copied().collect();
    eye.stroke(&back);
    eye.stroke(&wave(middle + vec2(0.0, 150.0), 420.0));
    take(eye, "Connect_vector_lines");
    let name = format!("connect-{name}");
    let kept = Kept::new(eye, &name);
    over(eye, &steps_to(up[29], up[31], 2));
    let near = around(&up[24..37], half + 30.0);
    let after = kept.against(eye, rest_of(&up, near, pen), &name);
    let gap = up[29] + (up[31] - up[29]) * 0.5;
    assert!(
        ink(&after, gap) > 4 && ink(&kept.before, gap) < ink(&after, gap),
        "{name}"
    );
    let now = there(eye);
    let parts: Vec<(Cell, Line)> = (now.iter())
        .filter(|part| !kept.drawn.contains(part))
        .cloned()
        .collect();
    hold_together(&parts);
    assert_eq!(parts.len(), if pen == PENS[0].0 { 1 } else { 2 }, "{name}");
    assert!(after.dark(near) > kept.before.dark(near), "{name}");
}

/// Simplify vector line: a shaky line gets calm.
fn simplify(eye: &mut Eye, (pen, half, name): (&str, f32, &str)) {
    let middle = eye.middle;
    eye.driver.command(pen);
    eye.driver.settle(3);
    let shaky: Vec<Pos2> = (0..=84)
        .map(|at| {
            let up = if at % 2 == 0 { 3.0 } else { -3.0 };
            middle + vec2(-210.0 + 5.0 * at as f32, -90.0 + up)
        })
        .collect();
    eye.stroke(&shaky);
    eye.stroke(&wave(middle + vec2(0.0, 150.0), 420.0));
    take(eye, "Simplify_vector_line");
    let name = format!("simplify-{name}");
    let kept = Kept::new(eye, &name);
    let path = steps_to(middle - vec2(210.0, 90.0), middle + vec2(0.0, -90.0), 12);
    over(eye, &path);
    let near = around(&path, 2.0 * half + 60.0);
    kept.against(eye, rest_of(&shaky, near, pen), &name);
    // How much it turns, all in all.
    let turns = |(_, line): &(Cell, Line)| -> f64 {
        let ways: Vec<[f64; 2]> = (line.knots.windows(2))
            .map(|pair| [0, 1].map(|axis| pair[1].at[axis] - pair[0].at[axis]))
            .filter(|way| way[0].hypot(way[1]) > 0.0)
            .collect();
        (ways.windows(2))
            .map(|pair| {
                let [a, b] = [pair[0], pair[1]];
                (a[0] * b[1] - a[1] * b[0])
                    .atan2(a[0] * b[0] + a[1] * b[1])
                    .abs()
            })
            .sum()
    };
    let now = there(eye);
    let at = now.len() - 2;
    let (was, is) = (turns(&kept.drawn[at]), turns(&now[at]));
    assert!(is < was * 0.7, "{name}: {was} {is}");
}

#[test]
fn a_line_is_pulled_into_shape() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for pen in PENS {
        pinch(&mut Eye::new(&format!("endless-pinch-{}", pen.2)), pen);
    }
}

#[test]
fn a_stretch_of_a_line_is_drawn_again() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for pen in PENS {
        redraw(&mut Eye::new(&format!("endless-redraw-{}", pen.2)), pen);
    }
}

#[test]
fn two_lines_become_one() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for pen in PENS {
        connect(&mut Eye::new(&format!("endless-connect-{}", pen.2)), pen);
    }
}

#[test]
fn a_shaky_line_gets_calm() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for pen in PENS {
        simplify(&mut Eye::new(&format!("endless-simplify-{}", pen.2)), pen);
    }
}

/// All of them thirty levels further in, where the view is turned and
/// mirrored.
#[test]
fn lines_are_corrected_deep_in_a_turned_view() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for at in 0..4 {
        let mut eye = Eye::new(&format!("endless-correct-deep-{at}"));
        let middle = eye.middle;
        eye.zoom(middle, 2.0, 30);
        for _ in 0..3 {
            eye.driver.command("view.rotate_left");
        }
        eye.driver.command("view.flip_h");
        eye.driver.settle(4);
        let pen = (PENS[at % 2].0, PENS[at % 2].1, "deep");
        match at {
            0 => pinch(&mut eye, pen),
            1 => redraw(&mut eye, pen),
            2 => connect(&mut eye, pen),
            _ => simplify(&mut eye, pen),
        }
        assert!(there(&eye)[0].0.level >= 29);
    }
}

/// A line drawn through a zoom stays one line of as many parts, without a
/// gap or a kink, whatever is done to it where two of them meet.
#[test]
fn a_line_drawn_through_a_zoom_is_bent_as_one() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, _, name) in &PENS[..2] {
        for tool in ["Pinch", "Simplify", "Redraw"] {
            let mut eye = Eye::new(&format!("endless-bent-{tool}-{name}"));
            let middle = eye.middle;
            eye.driver.command(pen);
            eye.driver.settle(3);
            let way = wave(middle, 360.0);
            through(&mut eye, &way);
            take(&mut eye, &format!("{tool}_vector_line"));
            let (before, drawn, depth) = (eye.rest(), there(&eye), steps(&eye));
            // Where two parts that are on the screen meet.
            let (home, last) = drawn.last().unwrap();
            let last = last.knots.last().unwrap().at;
            let zoom = 1.1_f64.powi(20) * (-home.level as f64).exp2();
            let meets = (drawn[..drawn.len() - 1].iter())
                .map(|(cell, line)| {
                    let at = line
                        .knots
                        .last()
                        .unwrap()
                        .mapped(&cell.map(home).unwrap())
                        .at;
                    let by = [0, 1].map(|axis| ((at[axis] - last[axis]) * zoom) as f32);
                    way[way.len() - 1] + vec2(by[0], by[1])
                })
                .find(|at| at.distance(middle) < 200.0)
                .expect("two parts meet on the screen");
            assert!(ink(&before, meets) > 4, "{meets:?}");
            let path = match tool {
                "Pinch" => steps_to(meets, meets + vec2(10.0, 40.0), 8),
                "Simplify" => steps_to(meets - vec2(60.0, 0.0), meets + vec2(60.0, 0.0), 8),
                _ => steps_to(meets, meets + vec2(120.0, -80.0), 8),
            };
            over(&mut eye, &path);
            let (after, now) = (eye.rest(), there(&eye));
            after.shot(&format!("correct-bent-{tool}-{name}"));
            let what = format!("{tool}, {name}");
            assert_eq!(steps(&eye), depth + 1, "{what}");
            assert!(now != drawn, "{what}");
            if tool != "Redraw" {
                assert_eq!(now.len(), drawn.len(), "{what}");
            }
            hold_together(&now);
            eye.driver.command("edit.undo");
            assert!(there(&eye) == drawn && eye.rest() == before, "{what}");
            eye.driver.command("edit.redo");
            assert!(there(&eye) == now && eye.rest() == after, "{what}");
        }
    }
}

/// Control point's Split line makes two lines of one, and what it shows is
/// the same but for the place itself.
#[test]
fn a_line_is_split_where_it_is_pressed() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, half, name) in PENS {
        let mut eye = Eye::new(&format!("endless-split-{name}"));
        let way = two(&mut eye, pen);
        take(&mut eye, "Control_point");
        show(&mut eye, "Process");
        choose(&mut eye.driver, "Process", "Split line");
        eye.driver.settle(3);
        let name = format!("split-{name}");
        let kept = Kept::new(&mut eye, &name);
        over(&mut eye, &way[30..32]);
        let near = around(&way[30..31], half + 20.0);
        kept.against(&mut eye, rest_of(&way, near, pen), &name);
        let now = there(&eye);
        assert_eq!(now.len(), 3, "{name}");
        // Each can be taken alone.
        eye.driver.command("tool.operation");
        eye.driver.settle(3);
        click(&mut eye, way[10], egui::Modifiers::NONE);
        eye.rest();
        eye.driver.command("edit.clear");
        eye.rest();
        assert_eq!(there(&eye).len(), 2, "{name}");
    }
}

/// Undo while a line is pulled puts it back, and with Connect lines an end
/// that is pulled onto that of another line joins it, in the same step.
#[test]
fn a_pull_is_given_up_or_joins_an_end() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-pinch-join");
    let middle = eye.middle;
    eye.stroke(&steps_to(
        middle - vec2(200.0, 0.0),
        middle - vec2(20.0, 0.0),
        30,
    ));
    eye.stroke(&steps_to(
        middle + vec2(20.0, 30.0),
        middle + vec2(200.0, 30.0),
        30,
    ));
    take(&mut eye, "Pinch_vector_line");
    let (drawn, before, depth) = (there(&eye), eye.rest(), steps(&eye));
    let path = steps_to(middle - vec2(24.0, 0.0), middle + vec2(12.0, 30.0), 10);
    eye.driver.step(vec![Event::PointerMoved(path[0])]);
    eye.driver.step(vec![Eye::press(path[0], true)]);
    for at in &path[1..] {
        eye.driver.step(vec![Event::PointerMoved(*at)]);
    }
    eye.driver.step(Vec::new());
    assert!(there(&eye) != drawn, "it shows while it is pulled");
    eye.driver.command("edit.undo");
    eye.driver.step(vec![Eye::press(path[10], false)]);
    eye.driver.settle(3);
    assert!(there(&eye) == drawn && eye.rest() == before);
    assert_eq!(steps(&eye), depth);

    show(&mut eye, "Fix end");
    choose(&mut eye.driver, "Fix end", "Free");
    check(&mut eye, "Connect lines");
    over(&mut eye, &path);
    assert_eq!((there(&eye).len(), steps(&eye)), (1, depth + 1));
    eye.rest().shot("correct-pinch-joined");
    eye.driver.command("edit.undo");
    assert!(there(&eye) == drawn && eye.rest() == before);
}

/// Where the next frame shows control points.
fn points_shown(eye: &mut Eye) -> Vec<Pos2> {
    let blue = egui::Color32::from_rgb(120, 160, 255);
    let driver = &mut eye.driver;
    let raw = next_frame_input(&driver.ctx, Vec::new());
    driver.now += Duration::from_millis(16);
    let now = driver.now;
    let (runtime, textures) = (&mut driver.runtime, driver.textures.as_mut().unwrap());
    let output = driver
        .ctx
        .run_ui(raw, |ui| runtime.ui(ui, textures.as_mut(), now));
    let shown = (output.shapes.iter())
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.fill == blue || rect.stroke.color == blue => {
                Some(rect.rect.center())
            }
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();
    shown
}

/// Control point: moved, made wider, one more, one less and a corner,
/// each one step, and the rest of the line stays. They show around the
/// pen.
#[test]
fn control_points_change_a_line_around_them() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, half, name) in PENS {
        let mut eye = Eye::new(&format!("endless-points-{name}"));
        let way = two(&mut eye, pen);
        take(&mut eye, "Control_point");
        // Where one is: the middle of the wave is at the middle.
        let knots = there(&eye)[0].1.knots.clone();
        let (first, last) = (knots[0].at, knots[knots.len() - 1].at);
        let count = knots.len() / 2;
        let at = knots[count / 2 * 2].at;
        let place = way[0] + vec2((at[0] - first[0]) as f32, (at[1] - first[1]) as f32);
        assert!(((last[0] - first[0]) as f32 - (way[way.len() - 1].x - way[0].x)).abs() < 3.0);

        // All of the line the pen is at show, and none beside both.
        eye.rest();
        eye.driver.step(vec![Event::PointerMoved(place)]);
        let shown = points_shown(&mut eye);
        assert_eq!(shown.len(), count + 1, "{name}");
        assert!(shown[0].distance(way[0]) < 3.0 && shown[count / 2].distance(place) < 3.0);
        let beside = eye.middle + vec2(0.0, 30.0);
        eye.driver.step(vec![Event::PointerMoved(beside)]);
        assert!(points_shown(&mut eye).is_empty(), "{name}");
        eye.driver.step(vec![Event::PointerMoved(place)]);
        let job = |eye: &mut Eye, what: &str, path: &[Pos2]| {
            let name = format!("point-{what}-{name}");
            let kept = Kept::new(eye, &name);
            over(eye, path);
            let near = around(&way[22..39], 60.0 + half).union(around(path, 60.0 + half));
            let after = kept.against(eye, rest_of(&way, near, pen), &name);
            (kept, after)
        };
        let to = place + vec2(8.0, -50.0);
        let (kept, after) = job(&mut eye, "moved", &steps_to(place, to, 10));
        assert!(ink(&after, to) > 4 && ink(&kept.before, to) == 0, "{name}");

        show(&mut eye, "Process");
        choose(&mut eye.driver, "Process", "Adjust line width");
        let (kept, after) = job(&mut eye, "wide", &steps_to(to, to - vec2(0.0, 40.0), 8));
        let near = Rect::from_center_size(to, Vec2::splat(60.0));
        assert!(after.dark(near) > kept.before.dark(near) + 20, "{name}");

        let many = |eye: &Eye| there(eye)[0].1.knots.len() / 2;
        choose(&mut eye.driver, "Process", "Delete control point");
        let before = many(&eye);
        job(&mut eye, "gone", &[to, to]);
        assert!(many(&eye) < before, "{name}");
        choose(&mut eye.driver, "Process", "Add control point");
        let before = many(&eye);
        let drawn = there(&eye);
        over(&mut eye, &way[12..13]);
        assert!(
            many(&eye) == before + 1 && there(&eye)[1] == drawn[1],
            "{name}"
        );
        choose(&mut eye.driver, "Process", "Switch corner");
        job(&mut eye, "corner", &way[12..13]);
    }
}

/// An end that is moved onto that of another line joins it, in the one
/// step.
#[test]
fn an_end_moved_onto_another_joins_it() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-point-join");
    let middle = eye.middle;
    let left = steps_to(middle - vec2(200.0, 0.0), middle - vec2(60.0, 0.0), 30);
    let right = steps_to(middle + vec2(20.0, 30.0), middle + vec2(200.0, 30.0), 30);
    eye.stroke(&left);
    eye.stroke(&right);
    take(&mut eye, "Control_point");
    let (drawn, depth) = (there(&eye), steps(&eye));
    over(
        &mut eye,
        &steps_to(left[30], right[0] + vec2(-2.0, 1.0), 10),
    );
    assert_eq!((there(&eye).len(), steps(&eye)), (1, depth + 1));
    eye.driver.command("edit.undo");
    assert!(there(&eye) == drawn);
}

/// However little of it is done in a frame, the lines come out the same,
/// and a drag that is given up leaves them as they were.
#[test]
fn correcting_a_little_in_each_frame_comes_to_the_same() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-correct-slowly");
    let middle = eye.middle;
    for at in -5..=5 {
        eye.stroke(&wave(middle + vec2(0.0, at as f32 * 7.0), 300.0));
    }
    take(&mut eye, "Adjust_line_width");
    let (drawn, before) = (there(&eye), eye.rest());
    let path: Vec<Pos2> = (0..=10)
        .map(|at| middle + vec2(-100.0 + 20.0 * at as f32, 0.0))
        .collect();
    over(&mut eye, &path);
    let (now, after) = (there(&eye), eye.rest());
    assert!(now != drawn);
    eye.driver.command("edit.undo");
    assert!(there(&eye) == drawn && eye.rest() == before);

    sue_paint::cut_lines_for(Some(Duration::ZERO));
    lifted(&mut eye, &path);
    assert!(there(&eye) != now, "it is at work still");
    let mut frames = 0;
    while eye.driver.runtime.applets.holds_preview() {
        eye.driver.step(Vec::new());
        frames += 1;
        assert!(frames < 5000, "it comes to an end");
    }
    assert!(frames > 20, "{frames}");
    assert!(there(&eye) == now && eye.rest() == after);
    eye.driver.command("edit.undo");
    assert!(there(&eye) == drawn);

    // Undo while the pen is down takes back what it did so far.
    eye.driver.step(vec![Event::PointerMoved(path[0])]);
    eye.driver.step(vec![Eye::press(path[0], true)]);
    for at in &path[1..] {
        eye.driver.step(vec![Event::PointerMoved(*at)]);
    }
    eye.driver.command("edit.undo");
    eye.driver.step(vec![Eye::press(path[10], false)]);
    sue_paint::cut_lines_for(None);
    eye.driver.settle(4);
    assert!(there(&eye) == drawn && eye.rest() == before);
}

/// What the longest frame is where 20,000 lines lie on each other, plain
/// and with a pencil's grain.
#[test]
#[ignore = "a benchmark: prints what correcting in a full picture costs"]
fn correct_cost() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for pen in ["subtool.pen.G-pen", "subtool.pencil.Pencil"] {
        let mut eye = Eye::new("endless-correct-cost");
        let middle = eye.middle;
        eye.driver.command(pen);
        eye.driver.settle(3);
        eye.stroke(&wave(middle, 200.0));
        let like = vec![there(&eye)[0].1.clone()];
        fill(&mut eye, &like);
        eye.driver.command("view.fit");
        for tool in COSTS {
            take(&mut eye, tool);
            quiet(&mut eye);
            let way: Vec<Pos2> = (0..=60)
                .map(|at| middle - vec2(60.0, 0.0) + vec2(120.0, 15.0) * (at as f32 / 60.0))
                .collect();
            sue_paint::wait_for_edits(sue_paint::Patience::Moment);
            let (drawn, depth) = (there(&eye), steps(&eye));
            assert!(drawn.len() > 20_000, "all of them are there");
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
            let others = (there(&eye).iter().zip(&drawn))
                .filter(|(is, was)| is != was)
                .count();
            println!(
                "{pen}, {tool}, {} lines, {others} places other: longest {:?}, \
                 99 of 100 under {:?}, lifted after {lifted:?}, done after {whole:?}",
                there(&eye).len(),
                frames[all - 1],
                frames[all * 99 / 100],
            );
            sue_paint::wait_for_edits(sue_paint::Patience::NextStep);
            // One that had nothing to do has no step to take back.
            if steps(&eye) > depth {
                eye.driver.command("edit.undo");
            }
            assert!(there(&eye) == drawn, "{tool}");
        }
    }
}

const COSTS: [&str; 7] = [
    "Adjust_line_width",
    "Redraw_vector_line_width",
    "Simplify_vector_line",
    "Connect_vector_lines",
    "Pinch_vector_line",
    "Redraw_vector_line",
    "Control_point",
];
