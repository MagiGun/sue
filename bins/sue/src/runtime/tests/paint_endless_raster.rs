//! Raster layers on an endless canvas: a stroke there looks like one on a
//! vector layer and is kept as pixels, far further in too; a layer of
//! lines can become one.

use std::time::Duration;

use egui::{Event, Pos2, vec2};
use sue_core::clock::Instant;
use sue_core::{Arena, EntityId};
use sue_paint::endless::{self, store};

use super::paint_endless::{Eye, lines, wave};
use super::paint_endless_cut::steps;

fn arena(eye: &Eye) -> &Arena {
    &eye.driver.runtime.engine.world.arena
}

/// The raster layers, and how many cells of pixels each has.
fn rasters(eye: &Eye) -> Vec<(EntityId, usize)> {
    let arena = arena(eye);
    let layers = arena.iter().map(|(_, entity)| entity.id());
    layers
        .filter(|id| endless::is_raster(arena, *id))
        .map(|id| (id, store::cells(arena, id).len()))
        .collect()
}

fn panes(eye: &Eye) -> usize {
    rasters(eye).iter().map(|(_, count)| count).sum()
}

/// An endless canvas with a raster layer in hand, and the tool `tool`.
fn eye(tag: &str, tool: &str) -> Eye {
    let mut eye = Eye::new(tag);
    eye.driver.command("layer.new");
    eye.driver.command(tool);
    eye.driver.settle(3);
    assert_eq!(rasters(&eye).len(), 1);
    eye
}

/// Draws through `points` and does not wait for what becomes of it.
fn quickly(eye: &mut Eye, points: &[Pos2]) {
    eye.driver.step(vec![Event::PointerMoved(points[0])]);
    eye.driver.step(vec![Eye::press(points[0], true)]);
    for &at in &points[1..] {
        eye.driver.step(vec![Event::PointerMoved(at)]);
    }
    let last = points[points.len() - 1];
    eye.driver.step(vec![Eye::press(last, false)]);
}

#[test]
fn a_stroke_on_a_raster_layer_is_kept_as_pixels() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (tool, name) in [
        ("subtool.pen.G-pen", "raster-pen"),
        ("subtool.pencil.Pencil", "raster-pencil"),
        ("subtool.brush.Gouache", "raster-gouache"),
        ("subtool.airbrush.Soft", "raster-airbrush"),
    ] {
        let mut vector = Eye::new(&format!("{name}-vector"));
        vector.driver.command(tool);
        vector.driver.settle(3);
        let mut eye = eye(name, tool);
        let blank = eye.rest();
        let depth = steps(&eye);
        let way = wave(eye.middle, 400.0);
        vector.stroke(&way);
        eye.stroke(&way);
        let (line, drawn) = (vector.rest(), eye.rest());
        drawn.shot(name);
        assert!(lines(arena(&eye)).is_empty(), "{name}: no line is left");
        assert!(panes(&eye) > 0, "{name}: pixels");
        let (worst, many) = drawn.unlike(&line, 2);
        // The seed of a brush's chance is another one each time.
        if tool.contains("G-pen") || tool.contains("Soft") {
            assert_eq!((worst.max(2), many), (2, 0), "{name}: as on a vector layer");
        }
        assert!(drawn.unlike(&blank, 20).1 > 300, "{name}: it shows");

        eye.driver.command("edit.undo");
        assert_eq!(panes(&eye), 0, "{name}: undone");
        assert!(eye.rest() == blank, "{name}: undone");
        eye.driver.command("edit.redo");
        assert!(eye.rest() == drawn, "{name}: done again");
        assert_eq!(steps(&eye), depth + 1, "{name}: one step");
    }
}

/// Strokes come faster than they become pixels: each is a step of its own
/// all the same, in the order they were drawn in, also between those on a
/// vector layer.
#[test]
fn strokes_do_not_wait_for_the_pixels_of_the_one_before() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = eye("raster-quick", "subtool.pencil.Pencil");
    let raster = rasters(&eye)[0].0;
    let depth = steps(&eye);
    let middle = eye.middle;
    let mut seen = vec![eye.rest()];
    sue_paint::cut_lines_for(Some(Duration::ZERO));
    let mut waited = false;
    for at in 0..5 {
        quickly(
            &mut eye,
            &wave(middle + vec2(0.0, at as f32 * 30.0 - 60.0), 300.0),
        );
        waited |= eye.driver.runtime.applets.holds_preview();
    }
    assert!(waited, "one was not done when its pen had lifted");
    sue_paint::cut_lines_for(None);
    let all = eye.rest();
    all.shot("raster-quick");
    assert_eq!(steps(&eye), depth + 5);
    assert!(lines(arena(&eye)).is_empty());
    for _ in 0..5 {
        seen.push(eye.rest());
        eye.driver.command("edit.undo");
    }
    assert!(eye.rest() == seen[0], "all undone");
    assert_eq!(panes(&eye), 0);
    for before in seen[1..].iter().rev() {
        eye.driver.command("edit.redo");
        assert!(eye.rest() == *before, "done again one by one");
    }

    // Undo while there is still work: what was drawn last goes first.
    sue_paint::cut_lines_for(Some(Duration::ZERO));
    quickly(&mut eye, &wave(middle + vec2(0.0, 90.0), 300.0));
    eye.driver.command("edit.undo");
    sue_paint::cut_lines_for(None);
    assert!(eye.rest() == all, "only the last is undone");
    assert_eq!(rasters(&eye)[0].0, raster);
}

/// A stroke given up half way, others before it still on their way to
/// pixels, leaves nothing behind.
#[test]
fn a_stroke_given_up_leaves_nothing() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = eye("raster-give-up", "subtool.pencil.Pencil");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    let (before, depth) = (eye.rest(), steps(&eye));
    let way = wave(middle + vec2(0.0, 40.0), 300.0);
    eye.driver.step(vec![Event::PointerMoved(way[0])]);
    eye.driver.step(vec![Eye::press(way[0], true)]);
    for (at, &pos) in way[1..].iter().enumerate() {
        // Through a few levels, so parts of it are in the document.
        let mut events = vec![Event::PointerMoved(pos)];
        if at % 10 == 9 {
            events.push(Event::Zoom(1.7));
        }
        eye.driver.step(events);
    }
    eye.driver.command("edit.undo");
    eye.driver.step(vec![Eye::press(way[60], false)]);
    eye.driver.command("view.fit");
    eye.driver.command("view.actual");
    assert_eq!(steps(&eye), depth);
    assert!(lines(arena(&eye)).is_empty());
    let after = eye.rest();
    eye.driver.command("edit.undo");
    eye.driver.command("edit.redo");
    assert!(eye.rest() == after);
    assert!(before.dark(eye.area) > 0);
}

/// One stroke while the view zooms in and out is one step, in pixels of
/// the depths it was drawn at.
#[test]
fn a_stroke_through_a_zoom_becomes_pixels() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = eye("raster-through", "subtool.pen.G-pen");
    let blank = eye.rest();
    let depth = steps(&eye);
    let way = wave(eye.middle, 300.0);
    eye.driver.step(vec![Event::PointerMoved(way[0])]);
    eye.driver.step(vec![Eye::press(way[0], true)]);
    for &at in &way[1..] {
        eye.driver
            .step(vec![Event::PointerMoved(at), Event::Zoom(1.12)]);
    }
    eye.driver.step(vec![Eye::press(way[60], false)]);
    let drawn = eye.rest();
    drawn.shot("raster-through-in");
    assert_eq!(steps(&eye), depth + 1, "one step");
    assert!(lines(arena(&eye)).is_empty());
    assert!(panes(&eye) > 8, "{}", panes(&eye));
    eye.driver.command("view.fit");
    let whole = eye.rest();
    whole.shot("raster-through-all");
    assert!(whole.dark(eye.area) > 300);
    eye.driver.command("edit.undo");
    assert_eq!(panes(&eye), 0);
    assert_eq!(eye.rest().dark(eye.area), blank.dark(eye.area));
    eye.driver.command("edit.redo");
    assert!(eye.rest() == whole);
}

/// Twenty levels further in there is as much detail as anywhere, and what
/// is drawn far out again lies over it.
#[test]
fn pixels_are_as_fine_as_where_they_were_drawn() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = eye("raster-deep", "subtool.pen.G-pen");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    let far = eye.rest();
    // Next to the line, where there is nothing.
    let at = middle + vec2(60.0, -15.0);
    assert_eq!(far.at(at), [255; 3]);
    eye.zoom(at, 2.0, 20);
    assert_eq!(eye.rest().dark(eye.area), 0);
    eye.stroke(&wave(middle + vec2(0.0, 30.0), 300.0));
    let deep = eye.rest();
    deep.shot("raster-deep-in");
    assert!(deep.dark(eye.area) > 300);
    // Nearer yet it is as soft as pixels are, and no less there.
    eye.zoom(middle, 2.0, 3);
    eye.rest().shot("raster-deep-near");
    eye.zoom(middle, 0.5, 3);
    eye.zoom(at, 0.5, 20);
    let out = eye.rest();
    assert!(out.unlike(&far, 40).1 < 40, "a dot by now");
    eye.zoom(at, 2.0, 20);
    // So far out a hair is many pixels in there: it is not the same view.
    let (again, dark) = (eye.rest(), deep.dark(eye.area));
    again.shot("raster-deep-again");
    let there = again.dark(eye.area);
    assert!(there.abs_diff(dark) < 20, "as it was: {there}, {dark}");
    // What is erased far out is erased with all there is in it.
    eye.zoom(at, 0.5, 20);
    eye.driver.command("subtool.eraser.Hard");
    eye.driver.settle(3);
    eye.stroke(&wave(at, 300.0));
    eye.rest().shot("raster-deep-erased");
    eye.zoom(at, 2.0, 20);
    assert_eq!(eye.rest().dark(eye.area), 0, "the detail is erased too");
    eye.driver.command("edit.undo");
    let there = eye.rest().dark(eye.area);
    assert!(there.abs_diff(dark) < 20, "and back: {there}, {dark}");
}

/// Rasterize: the lines of a layer become pixels that look the same, and
/// undo brings the lines back.
#[test]
fn a_layer_of_lines_becomes_pixels() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = Eye::new("raster-ize");
    let middle = eye.middle;
    for (tool, by) in [
        ("subtool.pen.G-pen", -60.0),
        ("subtool.pencil.Pencil", 0.0),
        ("subtool.brush.Gouache", 60.0),
    ] {
        eye.driver.command(tool);
        eye.driver.settle(3);
        eye.stroke(&wave(middle + vec2(0.0, by), 300.0));
    }
    eye.zoom(middle, 2.0, 6);
    eye.stroke(&wave(middle, 200.0));
    let (near, drawn) = (eye.rest(), lines(arena(&eye)));
    assert_eq!(drawn.len(), 4);
    eye.driver.command("view.fit");
    let all = eye.rest();
    let depth = steps(&eye);
    eye.driver.command("layer.rasterize");
    let pixels = eye.rest();
    all.shot("raster-ize-lines");
    pixels.shot("raster-ize-pixels");
    assert_eq!(steps(&eye), depth + 1);
    assert!(lines(arena(&eye)).is_empty() && rasters(&eye).len() == 1);
    let (worst, many) = pixels.unlike(&all, 24);
    assert!(many < 60, "it looks the same: {worst}, {many}");
    // Once more there is nothing to do.
    eye.driver.command("layer.rasterize");
    assert_eq!(steps(&eye), depth + 1);
    eye.driver.command("edit.undo");
    assert!(lines(arena(&eye)) == drawn, "the lines are back");
    assert!(eye.rest() == all);
    eye.driver.command("edit.redo");
    assert!(eye.rest() == pixels);
    eye.driver.command("view.actual");
    let _ = near;
}

/// Delete clears a raster layer, and the tools that work on lines say
/// that there are none.
#[test]
fn what_works_on_lines_says_so_on_a_raster_layer() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = eye("raster-says", "subtool.pen.G-pen");
    let middle = eye.middle;
    let blank = eye.rest();
    eye.stroke(&wave(middle, 300.0));
    let (drawn, depth) = (eye.rest(), steps(&eye));
    for tool in ["tool.operation", "tool.correct_line"] {
        eye.driver.command(tool);
        eye.driver.settle(3);
        quickly(&mut eye, &wave(middle, 100.0));
        eye.driver.settle(2);
        let said = eye.driver.runtime.shell.message();
        let said = said.map_or("", |(text, _)| text);
        assert!(said.contains("holds pixels and no lines"), "{tool}: {said}");
        assert_eq!(steps(&eye), depth, "{tool}");
    }
    // The vector eraser erases where it touches there.
    eye.driver.command("subtool.eraser.Vector");
    eye.driver.settle(3);
    eye.stroke(&wave(middle, 20.0));
    let erased = eye.rest();
    assert!(erased != drawn && erased != blank, "a part of it is gone");
    eye.driver.command("edit.clear");
    let cleared = eye.rest();
    assert_eq!(panes(&eye), 0, "cleared");
    let (worst, many) = cleared.unlike(&blank, 0);
    assert!(many == 0, "cleared: {many}, {worst}");
    eye.driver.command("edit.undo");
    assert!(eye.rest() == erased);
}

/// Saved and opened again, all is there; duplicated, the copy has pixels
/// of its own.
#[test]
fn pixels_are_saved_and_copied() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut eye = eye("raster-save", "subtool.pencil.Pencil");
    let middle = eye.middle;
    eye.stroke(&wave(middle, 300.0));
    eye.zoom(middle, 2.0, 8);
    eye.stroke(&wave(middle, 200.0));
    eye.driver.command("view.fit");
    let seen = eye.rest();
    let count = panes(&eye);
    let path = eye.driver.root.join("raster.sue");
    std::fs::create_dir_all(&eye.driver.root).unwrap();
    eye.driver.runtime.save_project_to(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let mut other = Eye::keeping("raster-open");
    other.driver.runtime.open_project(&path, &bytes).unwrap();
    other.driver.settle(8);
    other.driver.click_text("Endless Canvas");
    other.driver.command("view.fit");
    assert!(other.rest() == seen, "as saved");

    eye.driver.command("layer.duplicate");
    assert_eq!(panes(&eye), count * 2, "the copy has its own");
    eye.driver.command("subtool.eraser.Hard");
    eye.driver.settle(3);
    eye.stroke(&wave(middle, 300.0));
    eye.driver.command("layer.delete");
    assert!(eye.rest() == seen, "the first is as it was");
}

/// What a stroke on a raster layer costs: the longest frames while it is
/// drawn and after, and how long until it is pixels (`--ignored
/// --nocapture raster_strokes_cost`).
#[test]
#[ignore = "a benchmark: prints what strokes on a raster layer cost"]
fn raster_strokes_cost() {
    use super::paint_crisp::{Real, real_frame};
    use super::{PaintDriver, paint_middle, runtime};
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    sue_platform::serve_interface_first();
    let gpu = sue_platform::GpuContext::quick_for_tests().expect("a graphics card");
    for layer in ["layer.new.vector", "layer.new"] {
        for (tool, bigger) in [
            ("pen.G-pen", 0),
            ("pencil.Pencil", 0),
            ("brush.Gouache", 0),
            ("brush.Gouache", 8),
            ("brush.Oil_paint", 8),
            ("airbrush.Soft", 4),
        ] {
            let (runtime, root) = runtime("raster-cost");
            let mut driver = PaintDriver::with(runtime, root);
            driver.command("file.new_endless");
            driver.command(layer);
            driver.command(&format!("subtool.{tool}"));
            driver.settle(4);
            for _ in 0..bigger {
                driver.command("brush.bigger");
            }
            let mut host = Real::new(&gpu);
            sue_paint::wait_for_edits(sue_paint::Patience::Moment);
            driver.ctx = egui::Context::default();
            for _ in 0..40 {
                real_frame(&mut driver, &mut host, Vec::new());
            }
            let middle = paint_middle(&driver.runtime);
            let (mut drawn, mut after) = (Vec::new(), Vec::new());
            let mut until = Duration::ZERO;
            for at in 0..12 {
                let way = wave(middle + vec2(0.0, at as f32 * 24.0 - 140.0), 700.0);
                let press = vec![Event::PointerMoved(way[0]), Eye::press(way[0], true)];
                drawn.push(real_frame(&mut driver, &mut host, press));
                for &at in &way[1..] {
                    let moved = vec![Event::PointerMoved(at)];
                    drawn.push(real_frame(&mut driver, &mut host, moved));
                }
                let began = Instant::now();
                let lift = vec![Eye::press(way[60], false)];
                after.push(real_frame(&mut driver, &mut host, lift));
                // The next one comes when half of them are through.
                for _ in 0..if at % 2 == 0 { 3 } else { 60 } {
                    after.push(real_frame(&mut driver, &mut host, Vec::new()));
                    if driver.runtime.applets.holds_preview() {
                        until = until.max(began.elapsed());
                    }
                }
            }
            let of = |mut frames: Vec<Duration>| {
                frames.sort();
                let [half, last] = [frames.len() / 2, frames.len() - 1].map(|at| frames[at]);
                format!("{last:.1?} at most, {half:.1?} mostly")
            };
            println!(
                "{layer:17} {tool:14} {bigger} times bigger: drawing {}; after it {}; done within {until:.0?}",
                of(drawn),
                of(after)
            );
        }
    }
}
