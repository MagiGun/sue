//! What Tool Property does to the picked lines of an endless canvas: other
//! colors, sizes, opacities and brushes, and lines that stay as thick
//! while their box is scaled.

use std::time::Duration;

use egui::{Event, Key, Modifiers, Pos2, Rect, Vec2, vec2};
use sue_paint::endless::restyle::widest;
use sue_paint::endless::{Cell, Line, store};

use super::paint_endless::{Eye, Sight, lines, many, wave};
use super::paint_endless_cut::{other, over, steps, there};
use super::paint_endless_pick::{click, drag, mark};
use super::*;

/// Takes up the Object tool, with its Tool Property in front.
fn object(eye: &mut Eye) {
    eye.driver.command("subtool.operation.Object");
    eye.driver.settle(2);
    eye.driver.click_text("Tool Property");
}

/// Where the row named `label` of the picked lines' settings starts.
fn row(eye: &Eye, label: &str) -> Pos2 {
    let top = eye
        .driver
        .rect_of("Editing vector")
        .unwrap_or_else(|| panic!("the rows: {:?}", eye.driver.texts));
    (eye.driver.texts.iter())
        .filter(|(text, rect)| {
            text == label && rect.top() > top.top() && (rect.left() - top.left()).abs() < 40.0
        })
        .map(|(_, rect)| rect.left_center())
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or_else(|| panic!("{label:?} is a row: {:?}", eye.driver.texts))
}

fn tap(eye: &mut Eye, at: Pos2) {
    eye.driver.step(vec![Event::PointerMoved(at)]);
    eye.driver.step(vec![Eye::press(at, true)]);
    eye.driver.step(vec![Eye::press(at, false)]);
    eye.driver.settle(6);
}

/// Types `code` over the hex code of the row `label`.
fn recolor(eye: &mut Eye, label: &str, code: &str) -> Sight {
    let at = row(eye, label);
    let field = (eye.driver.texts.iter())
        .find(|(text, rect)| text.starts_with('#') && (rect.center().y - at.y).abs() < 12.0)
        .map(|(_, rect)| rect.center())
        .expect("a code");
    tap(eye, field);
    eye.driver.step(vec![key(Key::A, Modifiers::COMMAND)]);
    eye.driver.step(vec![Event::Text(code.to_owned())]);
    eye.driver.step(vec![key(Key::Enter, Modifiers::NONE)]);
    eye.rest()
}

/// Drags the slider of the row `label` from `from` to `to` points after
/// where its bar starts: what shows before it is let go, and after.
fn slide(eye: &mut Eye, label: &str, from: f32, to: f32) -> [Sight; 2] {
    let start = row(eye, label) + vec2(106.0, 0.0);
    let held = drag(eye, start + vec2(from, 0.0), vec2(to - from, 0.0));
    [held, eye.rest()]
}

/// Picks `name`, one of the first dozen, in the list of brushes.
fn rebrush(eye: &mut Eye, name: &str) -> Sight {
    let at = row(eye, "Brush shape") + vec2(140.0, 0.0);
    tap(eye, at);
    let entry = (eye.driver.texts.iter())
        .filter(|(text, _)| text == name)
        .map(|(_, rect)| rect.center())
        .min_by(|a, b| (a.x - at.x).abs().total_cmp(&(b.x - at.x).abs()))
        .unwrap_or_else(|| panic!("{name:?} is in the list: {:?}", eye.driver.texts));
    tap(eye, entry);
    eye.rest()
}

fn same_way(a: &(Cell, Line), b: &(Cell, Line), off: f64) -> bool {
    let ends = |(cell, line): &(Cell, Line)| {
        let map = cell.map(&a.0).unwrap();
        [line.knots[0].at, line.knots[line.knots.len() - 1].at].map(|at| map.at(at))
    };
    ends(a)
        .iter()
        .zip(ends(b))
        .all(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]) <= off)
}

/// Draws two waves with `pen`, gives the upper one everything there is,
/// and takes it all back. `next` is another brush.
fn restyle(eye: &mut Eye, pen: &str, next: &str, name: &str) {
    let middle = eye.middle;
    eye.driver.command(pen);
    eye.driver.settle(2);
    let up = wave(middle - vec2(0.0, 80.0), 300.0);
    eye.stroke(&up);
    eye.stroke(&wave(middle + vec2(0.0, 120.0), 300.0));
    object(eye);
    eye.driver.settle(4);
    let (first, drawn) = (eye.rest(), there(eye));
    let (at, low) = (drawn.len() - 2, drawn[drawn.len() - 1].clone());
    let depth = steps(eye);
    click(eye, up[up.len() / 2], Modifiers::NONE);
    eye.rest();
    assert!(mark(eye, "corner.0").is_some(), "{name}: picked");
    eye.driver
        .rect_of("1 line picked")
        .unwrap_or_else(|| panic!("it says so: {:?}", eye.driver.texts));
    // All that is not near the picked line, its box and its marks.
    let near = Rect::from_center_size(middle - vec2(0.0, 80.0), vec2(460.0, 240.0));
    let base = eye.rest();

    let red = recolor(eye, "Main color", "#c02020");
    red.shot(&format!("{name}-color"));
    let now = there(eye);
    assert_eq!((now.len(), steps(eye)), (drawn.len(), depth + 1), "{name}");
    let color = now[at].1.color.map(|v| (v * 255.0).round() as u8);
    assert_eq!(color, [0xc0, 0x20, 0x20], "{name}");
    assert!(now[at].1.knots == drawn[at].1.knots && now[at + 1] == low);

    let [held, pale] = slide(eye, "Opacity", 60.0, 30.0);
    pale.shot(&format!("{name}-opacity"));
    held.shot(&format!("{name}-opacity-held"));
    assert_eq!(steps(eye), depth + 2, "{name}: one step for the drag");
    let now = there(eye);
    let opacity = now[at].1.opacity;
    assert!((0.5..0.9).contains(&opacity), "{name}: {opacity}");
    assert!(now[at + 1] == low);
    let (_, many) = held.unlike(&pale, 24);
    assert!(
        many < 200,
        "{name}: {many} pixels of what was in the hand are others"
    );

    let was = widest(&now[at].1);
    let [held, wide] = slide(eye, "Brush Size", 40.0, 75.0);
    wide.shot(&format!("{name}-size"));
    held.shot(&format!("{name}-size-held"));
    assert_eq!(steps(eye), depth + 3, "{name}: one step for the drag");
    let now = there(eye);
    let times = widest(&now[at].1) / was;
    assert!(times > 1.3, "{name}: {times} times as wide");
    assert!(now[at + 1] == low && same_way(&now[at], &drawn[at], 0.0));
    let (_, many) = held.unlike(&wide, 40);
    assert!(
        many < 300,
        "{name}: {many} pixels of what was in the hand are others"
    );

    let brushed = rebrush(eye, next);
    brushed.shot(&format!("{name}-brush"));
    assert_eq!(steps(eye), depth + 4, "{name}");
    let now = there(eye);
    let line = &now[at].1;
    assert!(now[at + 1] == low);
    assert_eq!(line.brushed.is_some(), next != "G-pen", "{name}");
    let off = widest(line) * 0.6;
    assert!(same_way(&now[at], &drawn[at], off), "{name}: where it was");
    for sight in [&red, &pale, &wide, &brushed] {
        assert_eq!(other(&base, sight, near), 0, "{name}: only that line");
    }

    // All of it back, and there again.
    eye.driver.command("select.none");
    let last = eye.rest();
    for _ in 0..4 {
        eye.driver.command("edit.undo");
    }
    assert!(there(eye) == drawn, "{name}: undone");
    assert!(eye.rest() == first, "{name}: undone");
    for _ in 0..4 {
        eye.driver.command("edit.redo");
    }
    assert!(there(eye) == now, "{name}: done again");
    assert!(eye.rest() == last, "{name}: done again");
}

#[test]
fn a_picked_line_gets_another_color_size_opacity_and_brush() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, next, name) in [
        ("subtool.pen.G-pen", "Textured pen", "restyle-pen"),
        ("subtool.pencil.Pencil", "G-pen", "restyle-pencil"),
    ] {
        restyle(&mut Eye::new(name), pen, next, name);
    }
}

/// Thirty levels further in, in a turned and mirrored view.
#[test]
fn a_line_far_further_in_is_restyled_in_a_turned_view() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-restyle-deep");
    let middle = eye.middle;
    eye.zoom(middle, 2.0, 30);
    for _ in 0..3 {
        eye.driver.command("view.rotate_left");
    }
    eye.driver.command("view.flip_h");
    eye.driver.settle(4);
    restyle(
        &mut eye,
        "subtool.pen.G-pen",
        "Textured pen",
        "restyle-deep",
    );
    assert!(there(&eye).iter().all(|(cell, _)| cell.level >= 29));
}

/// Several lines keep their proportion to each other, or all get the size.
#[test]
fn several_lines_get_a_size_in_proportion_or_the_same() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-restyle-several");
    let middle = eye.middle;
    eye.stroke(&wave(middle - vec2(0.0, 80.0), 300.0));
    // Twice as far in, so twice as thin there.
    eye.zoom(middle, 2.0, 1);
    eye.driver.settle(4);
    eye.stroke(&wave(middle + vec2(0.0, 80.0), 300.0));
    object(&mut eye);
    eye.driver.command("select.all");
    eye.rest().shot("restyle-several-before");
    eye.driver
        .rect_of("2 lines picked")
        .unwrap_or_else(|| panic!("it says so: {:?}", eye.driver.texts));
    let here = there(&eye)[0].0.clone();
    let wide = |eye: &Eye| -> Vec<f64> {
        (there(eye).iter())
            .map(|(cell, line)| widest(line) * cell.map(&here).unwrap().scale)
            .collect()
    };
    let (was, depth) = (wide(&eye), steps(&eye));
    slide(&mut eye, "Brush Size", 50.0, 80.0)[1].shot("restyle-several-ratio");
    let now = wide(&eye);
    assert!(now[0] > was[0] * 1.2, "{was:?} {now:?}");
    assert!((now[0] / now[1] - was[0] / was[1]).abs() < 0.01);
    let at = row(&eye, "In proportion");
    tap(&mut eye, at);
    slide(&mut eye, "Brush Size", 80.0, 60.0)[1].shot("restyle-several-same");
    let now = wide(&eye);
    assert!((now[0] / now[1] - 1.0).abs() < 1e-3, "{now:?}");
    assert_eq!(steps(&eye), depth + 2);
}

/// Lines stay as thick as they were while their box is scaled, when they
/// are to: what shows in the hand and what is kept.
#[test]
fn lines_keep_their_thickness_when_they_are_to() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, name) in [
        ("subtool.pen.G-pen", "thickness-pen"),
        ("subtool.pencil.Pencil", "thickness-pencil"),
    ] {
        let mut eye = Eye::new(name);
        let middle = eye.middle;
        eye.driver.command(pen);
        eye.driver.settle(2);
        let path = wave(middle, 240.0);
        eye.stroke(&path);
        object(&mut eye);
        click(&mut eye, path[path.len() / 2], Modifiers::NONE);
        eye.rest().shot(&format!("{name}-before"));
        let drawn = there(&eye);
        let here = drawn[0].0.clone();
        let wide = |eye: &Eye| {
            let (cell, line) = &there(eye)[0];
            widest(line) * cell.map(&here).unwrap().scale
        };
        let (was, depth) = (wide(&eye), steps(&eye));
        let corners = |eye: &Eye| ["corner.0", "corner.2"].map(|id| mark(eye, id).unwrap());
        let [a, c] = corners(&eye);
        drag(&mut eye, c, (c - a) * 0.5);
        eye.rest().shot(&format!("{name}-with"));
        assert!((wide(&eye) / was - 1.5).abs() < 0.05, "{name}");
        eye.driver.command("edit.undo");
        eye.rest();

        let at = row(&eye, "Adjust line thickness when scaling");
        tap(&mut eye, at);
        let [a, c] = corners(&eye);
        let held = drag(&mut eye, c, (c - a) * 0.5);
        let after = eye.rest();
        after.shot(&format!("{name}-without"));
        held.shot(&format!("{name}-held"));
        assert!((wide(&eye) / was - 1.0).abs() < 1e-3, "{name}");
        assert_eq!(steps(&eye), depth + 1, "{name}");
        let (_, many) = held.unlike(&after, 40);
        assert!(many < 300, "{name}: {many} others in the hand");

        // A drag that is given up leaves nothing of it behind.
        eye.driver.command("edit.undo");
        let before = eye.rest();
        let [a, c] = corners(&eye);
        eye.driver.step(vec![Event::PointerMoved(c)]);
        eye.driver.step(vec![Eye::press(c, true)]);
        for step in 1..=10 {
            let by = (c - a) * (0.05 * step as f32);
            eye.driver.step(vec![Event::PointerMoved(c + by)]);
        }
        eye.driver.step(vec![key(Key::Escape, Modifiers::NONE)]);
        eye.driver.step(vec![Eye::press(c, false)]);
        assert!(there(&eye) == drawn, "{name}: given up");
        assert!(eye.rest() == before, "{name}: given up");
    }
}

/// The Edit menu's flips mirror picked lines about the middle of their box
/// and leave the others; twice, as fast as keys come, is as it was.
#[test]
fn picked_lines_are_flipped_and_turned_over() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (pen, name) in [
        ("subtool.pen.G-pen", "flip-pen"),
        ("subtool.pencil.Pencil", "flip-pencil"),
    ] {
        let mut eye = Eye::new(name);
        let middle = eye.middle;
        eye.driver.command(pen);
        eye.driver.settle(2);
        let path: Vec<Pos2> = (0..=40)
            .map(|at| {
                let t = at as f32 / 40.0;
                middle + vec2(-150.0 + 300.0 * t, 90.0 * (t * 4.0).sin() * t - 60.0)
            })
            .collect();
        eye.stroke(&path);
        eye.stroke(&wave(middle + vec2(0.0, 150.0), 300.0));
        object(&mut eye);
        // With nothing picked there is nothing to flip.
        let depth = steps(&eye);
        eye.driver.command("edit.flip_h");
        eye.driver.settle(4);
        assert_eq!(steps(&eye), depth);
        click(&mut eye, path[20], Modifiers::NONE);
        let (before, drawn) = (eye.rest(), there(&eye));
        before.shot(&format!("{name}-before"));
        let [a, c] = ["corner.0", "corner.2"].map(|id| mark(&eye, id).unwrap());
        for (command, flip) in [
            ("edit.flip_h", [true, false]),
            ("edit.flip_v", [false, true]),
            ("edit.rotate180", [true, true]),
        ] {
            eye.driver.command(command);
            let after = eye.rest();
            after.shot(&format!("{name}-{}", &command[5..]));
            assert_eq!(steps(&eye), depth + 1, "{name} {command}");
            let now = there(&eye);
            assert!(now[1] == drawn[1], "{name} {command}: the other stays");
            let ends = |(cell, line): &(Cell, Line)| {
                let map = cell.map(&drawn[0].0).unwrap();
                [0, line.knots.len() - 1].map(|at| map.at(line.knots[at].at))
            };
            let (was, is) = (ends(&drawn[0]), ends(&now[0]));
            for axis in 0..2 {
                let (was, is) = (was[1][axis] - was[0][axis], is[1][axis] - is[0][axis]);
                let was = if flip[axis] { -was } else { was };
                assert!((was - is).abs() < 1e-2, "{name} {command}: {was} {is}");
            }
            // The box is where it was.
            for (id, was) in [("corner.0", a), ("corner.2", c)] {
                let is = mark(&eye, id).unwrap();
                assert!(is.distance(was) < 1.5, "{name} {command}: {was} {is}");
            }
            eye.driver.command("edit.undo");
            assert!(there(&eye) == drawn && eye.rest() == before, "{command}");
        }
        eye.driver.command("edit.flip_h");
        eye.driver.command("edit.flip_h");
        let (_, many) = eye.rest().unlike(&before, 16);
        assert!(many < 20, "{name}: {many} others after two flips");
        assert_eq!(steps(&eye), depth + 2);
    }
}

/// 20,000 lines that go as those of `like` do, put into the picture.
pub(super) fn fill(eye: &mut Eye, like: &[Line]) {
    let arena = &eye.driver.runtime.engine.world.arena;
    let layer = arena
        .iter()
        .map(|(_, entity)| entity.id())
        .find(|id| sue_paint::endless::is_endless(arena, *id))
        .into_iter()
        .flat_map(|picture| sue_model::picture::layers(arena, picture))
        .find(|layer| store::takes_lines(arena, *layer))
        .expect("a layer");
    let mut edit = sue_paint::doc::Edit::new("Lines");
    for (cell, lines) in &many(3, like) {
        edit = store::add(edit, layer, None, cell, lines).0;
    }
    let engine = &mut eye.driver.runtime.engine;
    let edit = sue_wm::ArenaEdit(edit);
    engine.history.apply(&mut engine.world, edit).unwrap();
}

/// The longest frame, without its painting, of restyling 20,000 lines at
/// once and of erasing through them up to the crossings.
#[test]
#[ignore = "a benchmark: prints what other settings cost"]
fn restyle_cost() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("endless-restyle-cost");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 200.0));
    let like = vec![there(&eye)[0].1.clone()];
    fill(&mut eye, &like);
    eye.driver.command("view.fit");
    object(&mut eye);
    eye.driver.command("select.all");
    eye.rest().shot("restyle-cost");
    sue_paint::wait_for_edits(sue_paint::Patience::Moment);
    let count = lines(&eye.driver.runtime.engine.world.arena).len();
    let run = |eye: &mut Eye, name: &str, events: Vec<Vec<Event>>| {
        let (began, mut frames, mut still) = (Instant::now(), Vec::new(), 0);
        let mut events = events.into_iter();
        while still < 10 && began.elapsed() < Duration::from_secs(90) {
            let now = events.next();
            let more = now.is_some();
            let began = Instant::now();
            eye.driver.step(now.unwrap_or_default());
            frames.push(began.elapsed());
            let busy = more || eye.driver.ctx.has_requested_repaint();
            still = if busy { 0 } else { still + 1 };
            std::thread::sleep(Duration::from_millis(4));
        }
        frames.sort();
        let (all, last) = (frames.len(), frames[frames.len() - 1]);
        println!(
            "{name} ({count} lines): longest frame {last:?}, 99 of 100 under {:?}, done after {:?}",
            frames[all * 99 / 100],
            began.elapsed()
        );
    };
    let way = |from: Pos2, by: Vec2| -> Vec<Vec<Event>> {
        let to = |at: u16| from + by * (f32::from(at) / 60.0);
        let first = [
            vec![Event::PointerMoved(from)],
            vec![Eye::press(from, true)],
        ];
        let last = vec![Eye::press(from + by, false)];
        (first.into_iter())
            .chain((1..=60).map(|at| vec![Event::PointerMoved(to(at))]))
            .chain([last])
            .collect()
    };
    for label in ["Opacity", "Brush Size"] {
        let from = row(&eye, label) + vec2(146.0, 0.0);
        run(&mut eye, label, way(from, vec2(30.0, 0.0)));
    }
    eye.driver.command("select.none");
    eye.driver.command("subtool.eraser.Vector");
    eye.rest();
    run(
        &mut eye,
        "Erase up to intersection",
        way(middle - vec2(120.0, 0.0), vec2(240.0, 30.0)),
    );
    over(&mut eye, &[middle, middle + vec2(4.0, 0.0)]);
}
