//! Whole brushes on an endless canvas: a line drawn with any of them is
//! what the pen was seen to paint, and it is a line: it is picked, moved,
//! scaled, copied, saved, and goes and comes back with undo and redo.

use egui::{Event, vec2};
use sue_paint::brush::engine;
use sue_paint::tools::{Tool, Toolbox};

use super::paint_endless::{Eye, Sight, lines, wave};
use super::*;

/// The commands that pick the sub tools of `tool` that are more than an
/// even round tip.
fn brushes(tool: Tool, key: &str) -> Vec<String> {
    let only = std::env::var("SUE_BRUSH").unwrap_or_default();
    (Toolbox::default().subs(tool).iter())
        // There are no pixels to draw on.
        .filter(|sub| sub.brush_rows.pixel.is_none())
        .filter(|sub| {
            let base = engine::builtin(key, &sub.name);
            !engine::is_plain(&engine::line_brush(&sub.tip, base.as_ref()).preset)
        })
        .map(|sub| format!("subtool.{key}.{}", sub.name.replace(' ', "_")))
        .filter(|name| name.contains(&only))
        .collect()
}

fn pick(eye: &mut Eye, name: &str) {
    eye.driver.command(name);
    eye.driver.settle(1);
}

/// How much two pictures differ by, in whole pixels.
fn changed(a: &Sight, b: &Sight) -> f64 {
    let mut out = 0.0;
    for (a, b) in a.pixels.iter().zip(&b.pixels) {
        let by: f64 = (0..3).map(|c| f64::from(a[c].abs_diff(b[c]))).sum();
        out += by / 765.0;
    }
    out
}

/// Draws with each of `names` and looks at it while the pen is down, when
/// it is kept, without it and with it again.
fn drawn_as_seen(tag: &str, names: &[String]) {
    let mut eye = Eye::new(&format!("endless-brush-{tag}"));
    let middle = eye.middle;
    // For those that erase.
    pick(&mut eye, "subtool.brush.Gouache");
    eye.stroke(&[middle - vec2(300.0, 0.0), middle + vec2(300.0, 0.0)]);
    let empty = eye.rest();
    let mut wrong = Vec::new();
    for name in names {
        pick(&mut eye, name);
        let path = wave(middle, 420.0);
        eye.driver.step(vec![Event::PointerMoved(path[0])]);
        eye.driver.step(vec![Eye::press(path[0], true)]);
        for at in &path[1..] {
            eye.driver.step(vec![Event::PointerMoved(*at)]);
        }
        let last = path[path.len() - 1];
        for _ in 0..4 {
            eye.frame(Vec::new());
        }
        eye.driver.step(vec![Eye::press(last, false)]);
        let seen = eye.frame(Vec::new());
        let kept = eye.rest();
        kept.shot(&format!("brush-{}", &name[8..]));
        let drawn = lines(&eye.driver.runtime.engine.world.arena);
        let (ink, off) = (changed(&kept, &empty), changed(&kept, &seen));
        let told = format!(
            "{name}: {ink:.0} painted, {:.1} % other when kept, {} points",
            off / ink * 100.0,
            drawn[1..]
                .iter()
                .map(|(_, line)| line.knots.len())
                .sum::<usize>()
        );
        println!("{told}");
        let brushed = drawn.iter().all(|(_, line)| line.brushed.is_some());
        if drawn.len() != 2 || !brushed || ink < 60.0 || off > ink * 0.25 {
            wrong.push(told);
        }
        eye.driver.command("edit.undo");
        let (worst, many) = eye.rest().unlike(&empty, 1);
        assert!(many == 0, "{name}: {many} pixels stay, {worst} at most");
        eye.driver.command("edit.redo");
        let (worst, many) = eye.rest().unlike(&kept, 1);
        assert!(many == 0, "{name}: {many} others, {worst} at most");
        eye.driver.command("edit.undo");
        eye.rest();
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// [`drawn_as_seen`] with one of `of` shares of the brushes of a tool.
fn some_as_seen(tool: Tool, key: &str, share: usize, of: usize) {
    let all = brushes(tool, key).into_iter().skip(share).step_by(of);
    drawn_as_seen(&format!("{key}-{share}"), &all.collect::<Vec<_>>());
}

#[test]
fn what_a_pen_paints_was_seen() {
    some_as_seen(Tool::Pen, "pen", 0, 1);
}

#[test]
fn what_a_pencil_paints_was_seen() {
    some_as_seen(Tool::Pencil, "pencil", 0, 1);
}

#[test]
fn what_a_brush_paints_was_seen() {
    some_as_seen(Tool::Brush, "brush", 0, 1);
}

#[test]
fn what_an_airbrush_paints_was_seen() {
    some_as_seen(Tool::Airbrush, "airbrush", 0, 1);
}

#[test]
fn what_an_eraser_takes_was_seen() {
    some_as_seen(Tool::Eraser, "eraser", 0, 1);
}

#[test]
fn what_a_decoration_paints_was_seen() {
    some_as_seen(Tool::Decoration, "decoration", 0, 4);
}

#[test]
fn what_a_second_decoration_paints_was_seen() {
    some_as_seen(Tool::Decoration, "decoration", 1, 4);
}

#[test]
fn what_a_third_decoration_paints_was_seen() {
    some_as_seen(Tool::Decoration, "decoration", 2, 4);
}

#[test]
fn what_a_fourth_decoration_paints_was_seen() {
    some_as_seen(Tool::Decoration, "decoration", 3, 4);
}

/// A smoothed line comes late behind its pen. Where the view went far out
/// meanwhile, each part of it still knows how large its brush was when it
/// was drawn, so it has the grain of the brush and no more cells to show
/// it than it is on.
#[test]
fn a_brush_keeps_its_size_when_the_view_rushes_out() {
    let mut eye = Eye::new("endless-brush-rush");
    eye.zoom(eye.middle, 2.0, 24);
    pick(&mut eye, "subtool.brush.Gouache");
    let start = eye.middle + vec2(20.0, -230.0);
    eye.driver.step(vec![Event::PointerMoved(start)]);
    eye.driver.step(vec![Eye::press(start, true)]);
    for step in 1..=16_u8 {
        let at = start + vec2(-14.0, 9.0) * f32::from(step);
        let events = vec![Event::PointerMoved(at), Event::Zoom(0.5)];
        eye.driver.step(events);
        if step == 16 {
            eye.driver.step(vec![Eye::press(at, false)]);
        }
    }
    eye.rest();
    let drawn = lines(&eye.driver.runtime.engine.world.arena);
    assert!(drawn.len() > 3, "{} parts", drawn.len());
    for (_, line) in &drawn {
        let brushed = line.brushed.as_ref().expect("a brush");
        let wide = line.knots.iter().map(|knot| knot.radius * 2.0);
        let wide = wide.fold(0.0, f64::max);
        let larger = wide / brushed.unit;
        assert!((4.0..4000.0).contains(&larger), "{larger} pixels wide");
        assert!(brushed.reach < wide * 20.0, "{} of {wide}", brushed.reach);
    }
}

/// A line of some brushes goes on through many levels: what was seen stays
/// when it is kept, and it is as wide on the way as the brush says.
#[test]
fn a_brush_goes_on_while_the_view_zooms() {
    let mut wrong = Vec::new();
    for name in [
        "subtool.pencil.Pencil",
        "subtool.brush.Oil_paint",
        "subtool.airbrush.Spray",
        "subtool.airbrush.Soft",
        "subtool.decoration.Chain",
        "subtool.brush.Flat_watercolor_brush",
        "subtool.brush.Wet_wash",
    ] {
        let mut eye = Eye::new("endless-brush-zoom");
        pick(&mut eye, name);
        let steps = eye.driver.runtime.engine.history.depth();
        let start = eye.middle + vec2(130.0, 0.0);
        eye.driver.step(vec![Event::PointerMoved(start)]);
        eye.driver.step(vec![Eye::press(start, true)]);
        let mut at = start;
        for step in 0..150_u8 {
            let turn = f32::from(step) * 0.11;
            at = eye.middle + vec2(turn.cos(), turn.sin()) * 130.0;
            let mut events = vec![Event::PointerMoved(at)];
            if (30..120).contains(&step) {
                events.push(Event::Zoom(if step < 90 { 1.06 } else { 0.94 }));
            }
            eye.driver.step(events);
        }
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(4));
            eye.driver.step(Vec::new());
        }
        eye.driver.step(vec![Eye::press(at, false)]);
        let seen = eye.frame(Vec::new());
        seen.shot(&format!("zoom-{}-seen", &name[8..]));
        let kept = eye.rest();
        kept.shot(&format!("zoom-{}-kept", &name[8..]));
        assert_eq!(eye.driver.runtime.engine.history.depth(), steps + 1);
        let drawn = lines(&eye.driver.runtime.engine.world.arena);
        eye.driver.command("view.fit");
        let all = eye.rest();
        all.shot(&format!("zoom-{}-all", &name[8..]));
        eye.driver.command("edit.undo");
        let none = eye.rest();
        let (ink, off) = (changed(&kept, &none), changed(&kept, &seen));
        let told = format!(
            "{name}: {} parts, {ink:.0} painted, {:.1} % other when kept",
            drawn.len(),
            off / ink * 100.0
        );
        println!("{told}");
        if drawn.len() < 3 || ink < 500.0 || off > ink * 0.05 || changed(&all, &none) < 60.0 {
            wrong.push(told);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
