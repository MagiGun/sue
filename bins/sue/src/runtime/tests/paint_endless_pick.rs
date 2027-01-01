//! Lines of an endless canvas in the hand: the Object tool picks them,
//! moves them, makes them larger, turns them, deletes and copies them.

use std::time::Duration;

use egui::{Event, Key, Modifiers, Pos2, Rect, Vec2, vec2};
use sue_paint::endless::{self, Cell, Line};

use super::paint_endless::{Eye, Sight, lines, wave};
use super::*;

/// How many steps can be undone.
fn steps(eye: &Eye) -> usize {
    eye.driver.runtime.engine.history.depth()
}

/// Where the mark `id` was drawn last, if it was.
pub(super) fn mark(eye: &Eye, id: &str) -> Option<Pos2> {
    let name = format!("mark.endless.{id}");
    sue_paint::shown_buttons(&eye.driver.ctx)
        .into_iter()
        .find(|(found, _)| *found == name)
        .map(|(_, area)| area.center())
}

pub(super) fn press(at: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    match Eye::press(at, pressed) {
        Event::PointerButton { pos, button, .. } => Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        },
        event => event,
    }
}

/// Drags from `from` by `by`; what shows shortly before it lifts.
pub(super) fn drag(eye: &mut Eye, from: Pos2, by: Vec2) -> Sight {
    eye.driver.step(vec![Event::PointerMoved(from)]);
    eye.driver.step(vec![Eye::press(from, true)]);
    for step in 1..=8 {
        let at = from + by * (step as f32 / 8.0);
        eye.driver.step(vec![Event::PointerMoved(at)]);
    }
    // Time for the lines to be read and to show on their own.
    let mut seen = eye.frame(Vec::new());
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(5));
        seen = eye.frame(Vec::new());
    }
    eye.driver.step(vec![Eye::press(from + by, false)]);
    seen
}

pub(super) fn click(eye: &mut Eye, at: Pos2, modifiers: Modifiers) {
    eye.driver.step(vec![
        Event::ModifiersChanged(modifiers),
        Event::PointerMoved(at),
    ]);
    eye.driver.step(vec![press(at, true, modifiers)]);
    eye.driver.step(vec![press(at, false, modifiers)]);
    eye.driver
        .step(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    eye.driver.settle(20);
}

/// `sight` with what is in `area` moved by `by` and the paper where it was.
pub(super) fn moved(sight: &Sight, area: Rect, by: Vec2) -> Sight {
    let mut out = sight.clone();
    let mut put = Vec::new();
    for y in area.top() as usize..area.bottom() as usize {
        for x in area.left() as usize..area.right() as usize {
            let at = y * sight.size[0] + x;
            put.push((at, sight.pixels[at]));
            out.pixels[at] = [255; 3];
        }
    }
    for (at, color) in put {
        let to = at as i64 + by.x as i64 + by.y as i64 * sight.size[0] as i64;
        if color != [255; 3] {
            out.pixels[to as usize] = color;
        }
    }
    out
}

#[test]
fn picked_lines_are_moved_and_come_back() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-pick");
    let middle = eye.middle;
    let (upper, lower) = (middle - vec2(80.0, 120.0), middle + vec2(0.0, 110.0));
    eye.stroke(&wave(upper, 300.0));
    eye.stroke(&wave(lower, 400.0));
    eye.driver.command("subtool.operation.Object");
    let before = eye.rest();
    let there = |eye: &Eye| lines(&eye.driver.runtime.engine.world.arena);
    let (drawn, depth) = (there(&eye), steps(&eye));
    let by = vec2(64.0, -32.0);
    let from = wave(upper, 300.0)[30];
    // A drag that begins on a line that is not picked goes round lines.
    drag(&mut eye, from, by);
    assert_eq!((eye.rest() == before, steps(&eye)), (true, depth));
    assert!(mark(&eye, "corner.0").is_none());
    click(&mut eye, from, Modifiers::NONE);
    eye.rest();
    let seen = drag(&mut eye, from, by);
    let after = eye.rest();
    after.shot("pick-moved");
    let around = Rect::from_center_size(upper, vec2(340.0, 120.0));
    let expected = moved(&before, around, by);
    let (worst, many) = after.unlike(&expected, 24);
    assert_eq!(many, 0, "{worst} at most");
    let (worst, many) = seen.unlike(&expected, 24);
    assert!(many < 30, "in the hand: {many} pixels, {worst} at most");
    assert_eq!(steps(&eye), depth + 1);
    // The box stays with it, and takes it further.
    let corner = mark(&eye, "corner.0").unwrap();
    assert!(around.translate(by).contains(corner));
    drag(&mut eye, from + by + vec2(6.0, 14.0), -by);
    let back = eye.rest();
    assert_eq!(back.unlike(&before, 8).1, 0, "back where it was");
    assert_eq!(steps(&eye), depth + 2);
    for _ in 0..2 {
        eye.driver.command("edit.undo");
    }
    assert!(there(&eye) == drawn);
    assert_eq!(eye.rest().unlike(&before, 0).1, 0);
    eye.driver.command("edit.redo");
    assert_eq!(eye.rest().unlike(&after, 0).1, 0);
    eye.driver.command("edit.undo");
    eye.rest();

    // Two drags at once after each other, the second before the first one
    // is on the canvas again.
    let twice = [vec2(100.0, 0.0), vec2(0.0, 40.0)];
    let mut at = from;
    for by in twice {
        eye.driver.step(vec![Event::PointerMoved(at)]);
        eye.driver.step(vec![Eye::press(at, true)]);
        for step in 1..=6 {
            let to = at + by * (step as f32 / 6.0);
            eye.driver.step(vec![Event::PointerMoved(to)]);
        }
        at += by;
        eye.driver.step(vec![Eye::press(at, false)]);
    }
    let expected = moved(&before, around, twice[0] + twice[1]);
    assert_eq!(
        eye.rest().unlike(&expected, 24).1,
        0,
        "nothing stays behind"
    );
    for _ in 0..2 {
        eye.driver.command("edit.undo");
    }
    assert_eq!(eye.rest().unlike(&before, 0).1, 0);

    // A drag that is given up leaves all as it was.
    let depth = steps(&eye);
    eye.driver.step(vec![Event::PointerMoved(from)]);
    eye.driver.step(vec![Eye::press(from, true)]);
    for step in 1..20 {
        std::thread::sleep(Duration::from_millis(4));
        let at = from + vec2(step as f32 * 9.0, 0.0);
        eye.driver.step(vec![Event::PointerMoved(at)]);
    }
    eye.driver.step(vec![key(Key::Escape, Modifiers::NONE)]);
    eye.driver
        .step(vec![Eye::press(from + vec2(171.0, 0.0), false)]);
    assert_eq!(eye.rest().unlike(&before, 0).1, 0);
    assert!(there(&eye) == drawn && steps(&eye) == depth);
}

/// On a slow computer a move is still worked out after it lifted. The
/// lines show at their new place all the time, and Escape puts them back.
#[test]
fn a_move_that_takes_long_shows_at_once_and_escape_stops_it() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-pick-slow");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    eye.driver.command("subtool.operation.Object");
    let before = eye.rest();
    let depth = steps(&eye);
    let (from, by) = (wave(middle, 300.0)[30], vec2(48.0, 96.0));
    click(&mut eye, from, Modifiers::NONE);
    eye.rest();
    let around = Rect::from_center_size(middle, vec2(340.0, 120.0));
    let expected = moved(&before, around, by);
    sue_paint::wait_for_edits(sue_paint::Patience::Moment);
    sue_paint::drag_edits_out(Some(Duration::from_secs(20)));
    drag(&mut eye, from, by);
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(4));
        let now = eye.frame(Vec::new());
        assert!(now.unlike(&expected, 24).1 < 30, "it stays where it is");
    }
    assert_eq!(steps(&eye), depth, "not in the document yet");
    eye.driver.step(vec![key(Key::Escape, Modifiers::NONE)]);
    assert_eq!(eye.rest().unlike(&before, 0).1, 0, "back where it was");
    assert_eq!(steps(&eye), depth);
    // It is still in the hand, and can be moved once more.
    sue_paint::drag_edits_out(None);
    drag(&mut eye, from, by);
    assert_eq!(eye.rest().unlike(&expected, 24).1, 0, "moved after all");
    assert_eq!(steps(&eye), depth + 1);
}

#[test]
fn a_way_round_lines_picks_them_for_the_handles_and_delete() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-pick-round");
    let middle = eye.middle;
    let (left, right) = (middle - vec2(150.0, 0.0), middle + vec2(200.0, 60.0));
    eye.stroke(&wave(left - vec2(0.0, 30.0), 160.0));
    eye.stroke(&wave(left + vec2(0.0, 30.0), 160.0));
    eye.stroke(&wave(right, 120.0));
    eye.driver.command("subtool.operation.Object");
    let before = eye.rest();
    let there = |eye: &Eye| lines(&eye.driver.runtime.engine.world.arena);
    let (drawn, depth) = (there(&eye), steps(&eye));
    // Round the two on the left.
    let round: Vec<Pos2> = (0..=30)
        .map(|step| {
            let (sin, cos) = (step as f32 * 0.21).sin_cos();
            left + vec2(cos * 120.0, sin * 95.0)
        })
        .collect();
    let around = |eye: &mut Eye| {
        eye.driver.step(vec![Event::PointerMoved(round[0])]);
        eye.driver.step(vec![Eye::press(round[0], true)]);
        for at in &round[1..] {
            eye.driver.step(vec![Event::PointerMoved(*at)]);
        }
        eye.driver.step(vec![Eye::press(round[30], false)]);
        eye.rest();
    };
    around(&mut eye);
    assert_eq!(steps(&eye), depth, "picking is no step");
    let [a, c] = ["corner.0", "corner.2"].map(|id| mark(&eye, id).unwrap());
    assert!((c.x - a.x - 164.0).abs() < 8.0, "{a:?} to {c:?}");
    // Half as large, the corner across stays.
    drag(&mut eye, c, (a - c) * 0.5);
    let small = eye.rest();
    small.shot("pick-small");
    let [a2, c2] = ["corner.0", "corner.2"].map(|id| mark(&eye, id).unwrap());
    assert!(a2.distance(a) < 1.0 && c2.distance(a + (c - a) * 0.5) < 1.5);
    let now = there(&eye);
    let wide = |of: &(Cell, Line)| {
        let level = 2.0_f64.powi(-of.0.level as i32);
        of.1.knots
            .iter()
            .map(|knot| knot.radius)
            .fold(0.0, f64::max)
            * level
    };
    for at in 0..2 {
        let half = wide(&now[at]) / wide(&drawn[at]);
        assert!((half - 0.5).abs() < 0.02, "as thick as it is large: {half}");
    }
    assert!(now[2] == drawn[2]);
    // Turned by the handle on its stalk.
    let stalk = mark(&eye, "stalk").unwrap();
    let about = a2 + (c2 - a2) * 0.5;
    let arm = stalk - about;
    drag(&mut eye, stalk, about + vec2(-arm.y, arm.x) - stalk);
    eye.rest().shot("pick-turned");
    let corner = mark(&eye, "corner.0").unwrap() - about;
    let was = a2 - about;
    // The box is around them as they lie now.
    let quarter = (corner - vec2(was.y, was.x)).length();
    assert!(quarter < 1.5, "a quarter round, {quarter} off");
    assert_eq!(steps(&eye), depth + 2);
    for _ in 0..2 {
        eye.driver.command("edit.undo");
    }
    assert_eq!(eye.rest().unlike(&before, 0).1, 0);

    // A click on one of them in the box picks that one alone, and one
    // beside them none.
    let one = wave(left - vec2(0.0, 30.0), 160.0)[20];
    let high = |eye: &Eye| {
        let [a, c] = ["corner.0", "corner.2"].map(|id| mark(eye, id));
        a.zip(c).map(|(a, c)| c.y - a.y)
    };
    assert!(high(&eye).unwrap() > 80.0);
    click(&mut eye, one, Modifiers::NONE);
    eye.rest();
    assert!(high(&eye).unwrap() < 50.0);
    around(&mut eye);
    click(&mut eye, left, Modifiers::NONE);
    eye.rest();
    assert_eq!(high(&eye), None);
    around(&mut eye);

    // Delete takes what is picked; Shift takes one out of it first.
    click(&mut eye, one, Modifiers::SHIFT);
    eye.rest();
    eye.driver.command("edit.clear");
    eye.rest();
    assert_eq!(there(&eye), [drawn[0].clone(), drawn[2].clone()]);
    eye.rest();
    assert!(mark(&eye, "corner.0").is_none(), "nothing is picked now");
    let nothing = steps(&eye);
    eye.driver.command("edit.clear");
    eye.rest();
    assert_eq!(steps(&eye), nothing);
    eye.driver.command("edit.undo");
    assert_eq!(eye.rest().unlike(&before, 0).1, 0);
    // All of the layer, and none.
    eye.driver.command("select.all");
    eye.rest();
    let wide = mark(&eye, "corner.2").unwrap() - mark(&eye, "corner.0").unwrap();
    assert!(wide.x > 420.0, "{wide:?}");
    eye.driver.command("select.none");
    eye.rest();
    assert!(mark(&eye, "corner.0").is_none());
}

#[test]
fn a_world_goes_along_with_the_line_it_is_in() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-pick-deep");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 500.0));
    eye.zoom(middle + vec2(-190.0, 30.0), 2.0, 60);
    eye.stroke(&wave(middle, 300.0));
    eye.driver.command("view.places");
    eye.driver.settle(4);
    eye.driver.click_text("Keep This View");
    eye.driver.settle(3);
    eye.driver.step(vec![key(Key::Escape, Modifiers::NONE)]);
    eye.driver.settle(3);
    let deep = eye.rest();
    let go = |eye: &mut Eye| {
        eye.driver.command("view.places");
        eye.driver.settle(4);
        eye.driver.click_text("Place 1");
        eye.driver.settle(2);
        eye.driver.click_text("Go There");
        eye.driver.settle(3);
        eye.rest()
    };
    eye.driver.command("view.fit");
    eye.rest();
    eye.driver.command("select.all");
    eye.rest();
    let at = middle + vec2(40.0, 0.0);
    drag(&mut eye, at, vec2(0.0, 70.0));
    eye.rest();
    let gone = go(&mut eye);
    assert_eq!(gone.dark(eye.area), 0, "neither of the two is there now");
    eye.driver.command("view.fit");
    eye.rest();
    // The view is on the lines again, as they are the whole drawing.
    drag(&mut eye, at, vec2(0.0, 0.0));
    eye.driver.command("edit.undo");
    let back = go(&mut eye);
    assert_eq!(back.unlike(&deep, 0).1, 0);
    eye.driver.command("edit.redo");
    // The one inside is as it was in what is around it: moved by as much.
    let now = lines(&eye.driver.runtime.engine.world.arena);
    assert_eq!(now.len(), 2);
    assert!(now[1].0.level > now[0].0.level + 55);
}

#[test]
fn a_copy_is_as_large_on_the_screen_wherever_it_is_pasted() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-pick-paste");
    let middle = eye.middle;
    let there = |eye: &Eye| lines(&eye.driver.runtime.engine.world.arena);
    eye.stroke(&wave(middle, 260.0));
    eye.driver.command("subtool.operation.Object");
    let first = eye.rest();
    let depth = steps(&eye);
    eye.driver.command("edit.paste");
    assert_eq!(steps(&eye), depth, "nothing was copied yet");
    click(&mut eye, wave(middle, 260.0)[30], Modifiers::NONE);
    eye.driver.command("edit.copy");
    // Twenty levels in, beside the line, with the view turned.
    eye.zoom(middle + vec2(40.0, 90.0), 2.0, 20);
    for _ in 0..3 {
        eye.driver.command("view.rotate_right");
    }
    assert_eq!(eye.rest().dark(eye.area), 0);
    eye.driver.command("edit.paste");
    let pasted = eye.rest();
    pasted.shot("pick-pasted");
    assert_eq!(steps(&eye), depth + 1);
    let (was, is) = (first.dark(eye.area), pasted.dark(eye.area));
    assert!(was > 200 && was.abs_diff(is) < was / 20, "{was} and {is}");
    let (worst, many) = pasted.unlike(&first, 90);
    assert!(many < 30, "{many} pixels, {worst} at most");
    let now = there(&eye);
    assert_eq!(now.len(), 2);
    assert_eq!(now[1].0.level, now[0].0.level + 20);
    // It is picked, so it can be moved at once.
    assert!(mark(&eye, "corner.0").is_some());
    eye.driver.command("edit.cut");
    eye.rest();
    assert!(there(&eye) == now[..1]);
    eye.driver.command("edit.paste");
    eye.rest();
    assert_eq!(there(&eye).len(), 2);

    // What was rubbed out of a line goes along, on a layer of its own.
    eye.driver.command("edit.undo");
    eye.driver.command("edit.undo");
    eye.driver.command("edit.undo");
    eye.driver.command("view.fit");
    eye.rest();
    let layers = |eye: &Eye| {
        let arena = &eye.driver.runtime.engine.world.arena;
        let picture = arena.iter().map(|(_, entity)| entity.id());
        let picture = picture
            .into_iter()
            .find(|id| endless::is_endless(arena, *id))
            .unwrap();
        sue_model::picture::layers(arena, picture).len()
    };
    eye.driver.command("subtool.eraser.Hard");
    eye.stroke(&[
        middle + vec2(60.0, -90.0),
        middle + vec2(62.0, 0.0),
        middle + vec2(60.0, 90.0),
    ]);
    eye.driver.command("subtool.operation.Object");
    eye.rest();
    let count = layers(&eye);
    eye.driver.command("select.none");
    eye.driver.command("select.all");
    eye.rest();
    eye.driver.command("edit.copy");
    eye.driver.command("edit.paste");
    eye.rest();
    assert_eq!((there(&eye).len(), layers(&eye)), (4, count + 1));
    eye.driver.command("edit.undo");
    assert_eq!((there(&eye).len(), layers(&eye)), (2, count));
}

/// What is held in the hand shows as it will be once it is put down, also
/// in a view that is turned and mirrored, and three levels further in than
/// it was drawn.
#[test]
fn a_turned_and_mirrored_view_shows_lines_in_the_hand_as_they_will_be() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-pick-mirrored");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 40.0));
    eye.driver.command("subtool.operation.Object");
    eye.zoom(middle, 2.0, 3);
    eye.driver.command("view.flip_h");
    for _ in 0..2 {
        eye.driver.command("view.rotate_right");
    }
    eye.rest();
    click(&mut eye, middle, Modifiers::NONE);
    eye.rest();
    for (id, by) in [
        ("stalk", vec2(70.0, 50.0)),
        ("corner.2", vec2(-30.0, -24.0)),
        ("corner.1", vec2(44.0, 10.0)),
        ("stalk", vec2(-20.0, 90.0)),
    ] {
        let handle = mark(&eye, id).expect("a handle");
        let seen = drag(&mut eye, handle, by);
        let after = eye.rest();
        let (worst, many) = after.unlike(&seen, 40);
        let there = after.dark(eye.area);
        assert!(there > 300, "{id}: it shows, {there}");
        assert!(
            many < there / 100,
            "{id}: {many} of {there}, {worst} at most"
        );
    }
}
