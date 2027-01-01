//! A line of a whole brush on an endless canvas is a line like any other:
//! picked, moved, scaled, turned, copied, saved and taken back, it keeps
//! the look it was drawn with.

use egui::{Event, Modifiers, Pos2, Rect, Vec2, pos2, vec2};
use sue_core::{Arena, EntityId};
use sue_paint::endless::store;

use super::paint_endless::{Eye, Sight, lines, wave};
use super::paint_endless_pick::{click, drag, mark, moved, press};
use super::*;

/// Brushes of every kind: paper, hairs, a wash with an edge, stamps left to
/// chance, a spray and a picture laid along the way.
const BRUSHES: [&str; 6] = [
    "subtool.pencil.Pencil",
    "subtool.brush.Gouache",
    "subtool.brush.Round_watercolor_brush",
    "subtool.decoration.Leaves",
    "subtool.airbrush.Spray",
    "subtool.decoration.Chain",
];

fn arena(eye: &Eye) -> &Arena {
    &eye.driver.runtime.engine.world.arena
}

fn all_of(arena: &Arena, class: &str) -> usize {
    arena
        .iter()
        .filter(|(_, entity)| entity.class() == class)
        .count()
}

/// How dark a pixel is, 0 to 1.
fn ink(px: [u8; 3]) -> f64 {
    1.0 - px.iter().map(|v| f64::from(*v)).sum::<f64>() / 765.0
}

/// How much is drawn in `area`.
fn amount(sight: &Sight, area: Rect) -> f64 {
    let mut out = 0.0;
    for y in area.top() as i32..area.bottom() as i32 {
        for x in area.left() as i32..area.right() as i32 {
            out += ink(sight.at(Pos2::new(x as f32, y as f32)));
        }
    }
    out
}

/// How much `now` differs from `was` with each place `to` of it taken from
/// where `from` says, as a share of all that is drawn. Looked at a few
/// pixels together: a grain that lies half a pixel further is the same.
fn apart(was: &Sight, now: &Sight, area: Rect, from: impl Fn(Vec2) -> Vec2) -> f64 {
    const WIDE: i32 = 6;
    let look = |sight: &Sight, at: Pos2| ink(sight.at(at.clamp(Pos2::ZERO, pos2(1439.0, 899.0))));
    let about = area.center();
    let (mut off, mut all) = (0.0, 0.0);
    let half = [area.width(), area.height()].map(|side| (side / 2.0) as i32 / WIDE);
    for y in -half[1]..half[1] {
        for x in -half[0]..half[0] {
            let (mut a, mut b) = (0.0, 0.0);
            for at in 0..WIDE * WIDE {
                let to = vec2(
                    (x * WIDE + at % WIDE) as f32 + 0.5,
                    (y * WIDE + at / WIDE) as f32 + 0.5,
                );
                a += look(was, about + from(to));
                b += look(now, about + to);
            }
            off += (a - b).abs();
            all += a;
        }
    }
    off / all.max(1e-9)
}

#[test]
fn a_line_on_paper_is_moved_scaled_and_turned() {
    moved_scaled_and_turned(&BRUSHES[..2]);
}

#[test]
fn a_line_of_leaves_is_moved_scaled_and_turned() {
    moved_scaled_and_turned(&BRUSHES[2..4]);
}

#[test]
fn a_line_of_spray_is_moved_scaled_and_turned() {
    moved_scaled_and_turned(&BRUSHES[4..]);
}

fn moved_scaled_and_turned(brushes: &[&str]) {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut wrong = Vec::new();
    for name in brushes {
        let mut eye = Eye::new("endless-lines-move");
        let middle = eye.middle;
        eye.driver.command(name);
        eye.driver.settle(1);
        let path = wave(middle, 240.0);
        eye.stroke(&path);
        eye.driver.command("subtool.operation.Object");
        let before = eye.rest();
        let depth = eye.driver.runtime.engine.history.depth();
        before.shot(&format!("lines-{}", &name[8..]));
        click(&mut eye, path[path.len() / 2], Modifiers::NONE);
        eye.rest();
        assert!(mark(&eye, "corner.0").is_some(), "{name} is not picked");

        // Moved it is the same, pixel by pixel.
        let by = vec2(40.0, -24.0);
        let around = Rect::from_center_size(middle, vec2(500.0, 300.0));
        let held = drag(&mut eye, path[path.len() / 2], by);
        let after = eye.rest();
        let expected = moved(&before, around, by);
        let (far, many) = after.unlike(&expected, 24);
        let (_, held) = held.unlike(&expected, 40);
        if many > 20 || held > 400 {
            expected.shot("lines-expected");
            after.shot("lines-moved");
            wrong.push(format!(
                "{name} moved: {many} others, {far} at most, {held} in the hand"
            ));
        }

        // Turned by a quarter, and then half as large.
        let [a, c] = ["corner.0", "corner.2"].map(|id| mark(&eye, id).unwrap());
        let (about, stalk) = (a + (c - a) * 0.5, mark(&eye, "stalk").unwrap());
        let arm = stalk - about;
        let held = drag(&mut eye, stalk, about + vec2(-arm.y, arm.x) - stalk);
        let turned = eye.rest();
        turned.shot(&format!("lines-{}-turned", &name[8..]));
        let wide = Rect::from_center_size(about, vec2(360.0, 360.0));
        let off = apart(&after, &turned, wide, |to| vec2(to.y, -to.x));
        let held = apart(&held, &turned, wide, |to| to);
        if off > 0.12 || held > 0.12 {
            wrong.push(format!(
                "{name} turned: {off:.3} off, {held:.3} in the hand"
            ));
        }
        let corners = ["corner.0", "corner.1", "corner.2", "corner.3"];
        let corners = corners.map(|id| mark(&eye, id).unwrap());
        let held = drag(&mut eye, corners[2], (corners[0] - corners[2]) * 0.5);
        let small = eye.rest();
        small.shot(&format!("lines-{}-small", &name[8..]));
        let stays = corners[0] - about;
        let off = apart(&turned, &small, wide, |to| stays + (to - stays) * 2.0);
        let (was, is) = (amount(&turned, wide), amount(&small, wide) * 4.0);
        let held = apart(&held, &small, wide, |to| to);
        if (is / was - 1.0).abs() > 0.15 || held > 0.15 {
            wrong.push(format!(
                "{name} half as large: {was:.0} is {is:.0}, {off:.3} off, {held:.3} in the hand"
            ));
        }
        println!("{name}: {many} moved, {:.3} small", is / was);

        assert_eq!(eye.driver.runtime.engine.history.depth(), depth + 3);
        for _ in 0..3 {
            eye.driver.command("edit.undo");
        }
        assert_eq!(eye.rest().unlike(&before, 0).1, 0, "{name} comes back");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The brush of a line goes where the line goes: into a copy of its layer,
/// onto another canvas and into the file, and away with the line.
#[test]
fn a_line_takes_its_brush_along() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-lines-copy");
    let middle = eye.middle;
    let empty = eye.rest();
    let brushes = |eye: &Eye| all_of(arena(eye), store::BRUSHES);
    let steps = |eye: &Eye| eye.driver.runtime.engine.history.depth();
    let depth = steps(&eye);
    for (at, name) in BRUSHES.iter().enumerate() {
        eye.driver.command(name);
        eye.driver.settle(1);
        let path = wave(middle + vec2(0.0, at as f32 * 76.0 - 190.0), 300.0);
        eye.stroke(&path);
    }
    let drawn = eye.rest();
    drawn.shot("lines-six");
    let there = lines(arena(&eye));
    assert_eq!((there.len(), brushes(&eye)), (6, 6));
    // One more with a brush that is there brings no other.
    eye.stroke(&wave(middle, 100.0));
    assert_eq!((lines(arena(&eye)).len(), brushes(&eye)), (7, 6));
    eye.driver.command("edit.undo");
    while steps(&eye) > depth {
        eye.driver.command("edit.undo");
    }
    assert_eq!((lines(arena(&eye)).len(), brushes(&eye)), (0, 0));
    assert_eq!(eye.rest().unlike(&empty, 0).1, 0);
    for _ in 0..6 {
        eye.driver.command("edit.redo");
    }
    assert!(lines(arena(&eye)) == there);
    assert_eq!(eye.rest().unlike(&drawn, 0).1, 0);

    // A copy of the layer, and the first one away.
    eye.driver.command("layer.duplicate");
    eye.rest();
    eye.driver.command("edit.undo");
    assert_eq!(eye.rest().unlike(&drawn, 0).1, 0);

    // Saved and opened by another run.
    let path = eye.driver.root.join("brushes.sue");
    std::fs::create_dir_all(&eye.driver.root).unwrap();
    eye.driver.runtime.save_project_to(&path).unwrap();
    eye.driver.command("view.fit");
    let drawn = eye.rest();
    let bytes = std::fs::read(&path).unwrap();
    let mut other = Eye::keeping("endless-lines-open");
    other.driver.runtime.open_project(&path, &bytes).unwrap();
    other.driver.settle(8);
    other.driver.click_text("Endless Canvas");
    assert!(lines(arena(&other)) == there);
    other.driver.command("view.fit");
    assert_eq!(other.rest().unlike(&drawn, 0).1, 0, "as it was saved");

    // All of it onto another endless canvas.
    eye.driver.command("subtool.operation.Object");
    eye.driver.command("select.all");
    eye.rest();
    eye.driver.command("edit.copy");
    eye.driver.command("file.new_endless");
    eye.driver.settle(6);
    assert_eq!(eye.rest().dark(eye.area), 0);
    eye.driver.command("edit.paste");
    eye.rest();
    eye.driver.command("select.none");
    eye.driver.command("view.fit");
    let pasted = eye.rest();
    pasted.shot("lines-pasted");
    assert_eq!((lines(arena(&eye)).len(), brushes(&eye)), (6, 12));
    let area = eye.area;
    let (was, is) = (amount(&drawn, area), amount(&pasted, area));
    assert!((is / was - 1.0).abs() < 0.03, "{was} and {is}");
}

/// A line whose brush is not in the file any more is drawn with an even
/// tip: it is not lost, and nothing breaks.
#[test]
fn a_line_without_its_brush_is_still_there() {
    let mut eye = Eye::new("endless-lines-lost");
    let middle = eye.middle;
    eye.driver.command("subtool.brush.Gouache");
    eye.driver.settle(1);
    eye.stroke(&wave(middle, 300.0));
    eye.driver.command("view.fit");
    let drawn = eye.rest();
    let gone: Vec<EntityId> = (arena(&eye).iter())
        .filter(|(_, entity)| entity.class() == store::BRUSHES)
        .map(|(_, entity)| entity.id())
        .collect();
    assert_eq!(gone.len(), 1);
    let path = eye.driver.root.join("lost.sue");
    std::fs::create_dir_all(&eye.driver.root).unwrap();
    for id in gone {
        let arena = &mut eye.driver.runtime.engine.world.arena;
        let handle = arena.handle_of(id).unwrap();
        arena.despawn(handle).unwrap();
    }
    eye.driver.runtime.save_project_to(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let mut other = Eye::keeping("endless-lines-found");
    other.driver.runtime.open_project(&path, &bytes).unwrap();
    other.driver.settle(8);
    other.driver.click_text("Endless Canvas");
    other.driver.command("view.fit");
    let shown = other.rest();
    shown.shot("lines-lost");
    let (was, is) = (amount(&drawn, eye.area), amount(&shown, eye.area));
    assert!(is > was * 0.5 && is < was * 2.0, "{was} and {is}");
}

/// Shift draws a straight line, worked out again with every move. Whatever
/// the brush, it is in sight all the while, and in the end as it was seen.
#[test]
fn a_straight_line_is_in_sight_on_its_way() {
    for name in [
        "subtool.brush.Gouache",
        "subtool.brush.Flat_watercolor_brush",
    ] {
        let mut eye = Eye::new("endless-lines-straight");
        let start = eye.middle - vec2(200.0, 60.0);
        eye.driver.command(name);
        eye.driver.settle(1);
        eye.driver.step(vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::PointerMoved(start),
        ]);
        eye.driver.step(vec![press(start, true, Modifiers::SHIFT)]);
        let end = |step: i32| start + vec2(60.0 + step as f32 * 5.0, step as f32 * 2.0);
        let mut last = 0.0;
        for step in 0..60 {
            let sight = eye.frame(vec![Event::PointerMoved(end(step))]);
            let seen = amount(&sight, eye.area);
            if step > 12 {
                assert!(
                    seen > last * 0.8 && seen > 100.0,
                    "{name} {step}: {seen} of {last}"
                );
            }
            last = seen;
        }
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(4));
            eye.driver.step(Vec::new());
        }
        let seen = eye.frame(Vec::new());
        seen.shot(&format!("straight-{}", &name[8..]));
        eye.driver
            .step(vec![press(end(59), false, Modifiers::SHIFT)]);
        let kept = eye.rest();
        let off = apart(&seen, &kept, eye.area, |to| to);
        assert!(off < 0.12, "{name}: {off} other when kept");
    }
}
