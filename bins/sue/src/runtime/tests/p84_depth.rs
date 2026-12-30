//! Sue Paint 0.0.84: pictures of 16 bits a channel. New and Canvas
//! Properties set the color depth, the brushes, filters and transforms
//! keep it, each edit is one undo step that comes back bit for bit, and
//! the Sue file and the PNG carry all of it. A picture of 8 bits has
//! nothing of it.

use std::time::Duration;
use sue_core::clock::Instant;
use sue_core::{EntityId, RasterTile2D};

use super::paint_3d::{arena_bytes, picture};
use super::*;

/// The picture's raster layer.
fn layer(paint: &PaintDriver) -> EntityId {
    let arena = &paint.runtime.engine.world.arena;
    sue_paint::doc::layers(arena, picture(paint))
        .into_iter()
        .rev()
        .find(|info| info.kind == sue_model::picture::LayerKind::Raster)
        .expect("a raster layer")
        .id
}

fn raster(paint: &PaintDriver) -> RasterTile2D {
    sue_paint::doc::raster(&paint.runtime.engine.world.arena, layer(paint))
        .expect("its pixels")
        .clone()
}

fn is_deep(paint: &PaintDriver) -> bool {
    sue_paint::depth::is_deep(&paint.runtime.engine.world.arena, picture(paint))
}

/// How many samples lie between two levels of 8 bits.
fn between(raster: &RasterTile2D) -> usize {
    raster
        .fine()
        .map_or(0, |fine| fine.iter().filter(|part| **part != 0).count())
}

fn picked(paint: &mut PaintDriver, pick: sue_wm::FilePick, path: &std::path::Path) {
    paint.runtime.request(
        ShellRequest::Picked {
            pick,
            path: path.to_path_buf(),
        },
        &mut NoTextures,
        paint.now,
    );
    let start = Instant::now();
    while !path.exists() || paint.runtime.transfers.poll() {
        assert!(start.elapsed() < Duration::from_secs(120), "the file ends");
        paint.step(Vec::new());
    }
    paint.settle(8);
}

/// A soft line across the middle with the soft airbrush.
fn airbrush(paint: &mut PaintDriver) {
    paint.command("tool.pick.airbrush");
    paint.settle(4);
    let middle = paint_middle(&paint.runtime);
    paint.drag(
        middle - vec2(120.0, 30.0),
        middle + vec2(120.0, 30.0),
        egui::PointerButton::Primary,
    );
    paint.settle(20);
}

#[test]
fn p84_a_new_picture_of_16_bits_keeps_them_through_tools_undo_and_files() {
    let mut paint = PaintDriver::new("p84-depth-new");
    assert!(!is_deep(&paint), "a picture is of 8 bits unless asked");
    airbrush(&mut paint);
    assert!(raster(&paint).fine().is_none(), "and has nothing finer");
    // New, with 16 bits.
    paint.step(vec![key(egui::Key::N, egui::Modifiers::COMMAND)]);
    paint.settle(10);
    paint.click_text("16 bit");
    paint.click_text("OK");
    paint.settle(30);
    assert!(is_deep(&paint), "{:?}", paint.texts);
    airbrush(&mut paint);
    let drawn = raster(&paint);
    assert!(
        between(&drawn) > 1000,
        "{} samples between",
        between(&drawn)
    );
    // A blur through its dialog, as one step.
    let depth = paint.runtime.engine.history.depth();
    paint.command("filter.gaussian");
    paint.settle(4);
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(8);
    let blurred = raster(&paint);
    assert!(blurred != drawn && between(&blurred) > between(&drawn) / 2);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    paint.command("edit.undo");
    paint.settle(3);
    assert!(raster(&paint) == drawn, "undo brings every bit back");
    paint.command("edit.redo");
    paint.settle(3);
    assert!(raster(&paint) == blurred, "redo as well");
    // Flipped over as well.
    paint.command("edit.flip_h");
    paint.settle(4);
    // The PNG holds 16 bits.
    std::fs::create_dir_all(&paint.root).unwrap();
    let id = AppletId::new(sue_paint::ID).unwrap();
    let last = raster(&paint);
    let png = paint.root.join("deep.png");
    let pick = sue_wm::FilePick::save(Some(id.clone()), "save-as", "Save As", "deep.png");
    picked(&mut paint, pick, &png);
    let bytes = std::fs::read(&png).unwrap();
    assert_eq!(bytes[24], 16);
    // As does the Sue file.
    let path = paint.root.join("deep.sue");
    let mut pick = sue_wm::FilePick::save(None, "save-project", "Save", "");
    pick.project_document = Some(picture(&paint));
    picked(&mut paint, pick, &path);
    let bytes = std::fs::read(&path).unwrap();
    let (mut runtime, root) = runtime("p84-depth-again");
    runtime.open_project(&path, &bytes).expect("the file opens");
    let mut again = PaintDriver::with(runtime, root);
    let arena = &again.runtime.engine.world.arena;
    assert!(sue_paint::doc::raster(arena, layer(&paint)).unwrap() == &last);
    assert!(sue_paint::depth::is_deep(arena, picture(&paint)));
    // The PNG opened is a picture of 16 bits.
    let pick = sue_wm::FilePick::open(Some(id), "open", "Open");
    picked(&mut again, pick, &png);
    assert!(is_deep(&again), "the PNG opens in 16 bits");
    assert!(between(&raster(&again)) > 1000);
}

#[test]
fn p84_canvas_properties_change_the_color_depth_as_one_step() {
    let mut paint = PaintDriver::new("p84-depth-canvas");
    airbrush(&mut paint);
    let eight = raster(&paint);
    let depth = paint.runtime.engine.history.depth();
    paint.command("edit.canvas_properties");
    paint.settle(6);
    paint.click_text("16 bit");
    paint.click_text("OK");
    paint.settle(6);
    assert!(is_deep(&paint));
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    assert_eq!(raster(&paint).bytes(), eight.bytes(), "no pixel changed");
    paint.command("filter.gaussian");
    paint.settle(4);
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(8);
    let sixteen = raster(&paint);
    assert!(between(&sixteen) > 1000);
    // Back to 8: what it looked like, and undo has the rest again.
    paint.command("edit.canvas_properties");
    paint.settle(6);
    paint.click_text("8 bit");
    paint.click_text("OK");
    paint.settle(6);
    assert!(!is_deep(&paint) && raster(&paint).fine().is_none());
    assert_eq!(raster(&paint).bytes(), sixteen.bytes());
    paint.command("edit.undo");
    paint.settle(3);
    assert!(is_deep(&paint) && raster(&paint) == sixteen);
}

/// A press at `from`, a drag to `to` and Enter.
fn drag_and_enter(paint: &mut PaintDriver, from: Pos2, to: Pos2) {
    paint.settle(4);
    paint.drag(from, to, egui::PointerButton::Primary);
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(8);
}

/// Every tool on a picture of 16 bits: the layer keeps more than 8 bits
/// where it changed, and each is taken back and done again bit for bit.
#[test]
fn p84_each_tool_writes_16_bits_and_undoes_exactly() {
    let mut paint = PaintDriver::new("p84-depth-tools");
    paint.command("edit.canvas_properties");
    paint.settle(6);
    paint.click_text("16 bit");
    paint.click_text("OK");
    paint.settle(6);
    airbrush(&mut paint);
    let middle = paint_middle(&paint.runtime);
    let across = |paint: &mut PaintDriver| {
        paint.settle(4);
        paint.drag(
            middle + vec2(-90.0, 40.0),
            middle + vec2(90.0, -40.0),
            egui::PointerButton::Primary,
        );
        paint.settle(20);
    };
    type Act<'a> = &'a dyn Fn(&mut PaintDriver);
    let acts: [(&str, Act<'_>); 9] = [
        ("a soft airbrush over it", &airbrush),
        ("blend", &|paint| {
            paint.command("tool.blend");
            across(paint);
        }),
        ("gradient", &|paint| {
            paint.command("tool.pick.gradient");
            across(paint);
        }),
        ("soft eraser", &|paint| {
            paint.command("tool.eraser");
            across(paint);
        }),
        ("scale and rotate", &|paint| {
            paint.command("edit.transform.scale");
            drag_and_enter(paint, middle, middle + vec2(13.0, 40.0));
        }),
        ("puppet warp", &|paint| {
            paint.command("edit.transform.puppet");
            paint.settle(2);
            paint.drag(middle, middle, egui::PointerButton::Primary);
            drag_and_enter(paint, middle + vec2(60.0, 40.0), middle + vec2(60.0, 0.0));
        }),
        ("flip", &|paint| {
            paint.command("edit.flip_v");
            paint.settle(4);
        }),
        ("copy and paste", &|paint| {
            paint.command("edit.copy_paste");
            paint.settle(6);
        }),
        ("merge the visible layers", &|paint| {
            paint.command("layer.merge_visible");
            paint.settle(6);
        }),
    ];
    for (what, act) in acts {
        let before = arena_bytes(&paint);
        let depth = paint.runtime.engine.history.depth();
        act(&mut paint);
        let after = arena_bytes(&paint);
        assert!(after != before, "{what} changed the picture");
        assert_eq!(
            paint.runtime.engine.history.depth(),
            depth + 1,
            "{what} is one step"
        );
        assert!(is_deep(&paint));
        let count = between(&raster(&paint));
        println!("{what}: {count} samples between the levels of 8 bits");
        assert!(count > 1000, "{what}: {count}");
        paint.command("edit.undo");
        paint.settle(3);
        assert!(arena_bytes(&paint) == before, "{what} is taken back");
        paint.command("edit.redo");
        paint.settle(3);
        assert!(arena_bytes(&paint) == after, "{what} is done again");
    }
}

/// Inside a selection, on a mask and as lines: strokes that take another
/// way into their pixels than a plain one.
#[test]
fn p84_selections_masks_and_lines_keep_16_bits() {
    let mut paint = PaintDriver::new("p84-depth-ways");
    paint.command("edit.canvas_properties");
    paint.settle(6);
    paint.click_text("16 bit");
    paint.click_text("OK");
    paint.settle(6);
    paint.command("select.all");
    paint.settle(4);
    let before = raster(&paint);
    airbrush(&mut paint);
    let inside = raster(&paint);
    assert!(between(&inside) > 1000, "in a selection");
    paint.command("edit.undo");
    paint.settle(3);
    assert!(raster(&paint) == before);
    paint.command("edit.redo");
    paint.settle(3);
    assert!(raster(&paint) == inside);
    // On its mask.
    let below = layer(&paint);
    paint.command("layer.mask.outside");
    paint.settle(4);
    paint.command("select.none");
    paint.settle(2);
    // All of it shows, so only an eraser changes it.
    paint.command("tool.eraser");
    paint.settle(4);
    let middle = paint_middle(&paint.runtime);
    paint.drag(
        middle - vec2(90.0, 40.0),
        middle + vec2(90.0, 40.0),
        egui::PointerButton::Primary,
    );
    paint.settle(20);
    let arena = &paint.runtime.engine.world.arena;
    let mask = sue_paint::doc::mask_of(arena, below).expect("a mask");
    let mask = sue_paint::doc::raster(arena, mask).expect("its pixels");
    println!("{} samples between in the mask", between(mask));
    assert!(between(mask) > 1000, "{}", between(mask));
    // As lines of a vector layer, moved after that.
    paint.command("layer.new.vector");
    paint.settle(4);
    let lines = layer_on_top(&paint);
    assert_ne!(lines, below);
    airbrush(&mut paint);
    let arena = &paint.runtime.engine.world.arena;
    let drawn = sue_paint::doc::raster(arena, lines).unwrap().clone();
    assert!(between(&drawn) > 1000, "lines: {}", between(&drawn));
    paint.command("edit.transform.scale");
    // Beside the middle, where the pivot sits.
    let inside = middle + vec2(40.0, 10.0);
    drag_and_enter(&mut paint, inside, inside + vec2(20.0, 50.0));
    let arena = &paint.runtime.engine.world.arena;
    let moved = sue_paint::doc::raster(arena, lines).unwrap().clone();
    assert_ne!(moved.bytes(), drawn.bytes(), "the lines moved");
    assert!(between(&moved) > 1000, "moved lines: {}", between(&moved));
    paint.command("edit.undo");
    paint.settle(3);
    let arena = &paint.runtime.engine.world.arena;
    assert!(sue_paint::doc::raster(arena, lines).unwrap() == &drawn);
}

/// The layer on top, of any kind.
fn layer_on_top(paint: &PaintDriver) -> EntityId {
    let arena = &paint.runtime.engine.world.arena;
    sue_paint::doc::layers(arena, picture(paint))
        .last()
        .expect("a layer")
        .id
}
