//! Edits of a canvas too large for one frame: they are worked out beside
//! the interface, land as one step, and whatever is done meanwhile finds
//! them done.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use std::time::Duration;
use sue_core::clock::Instant;
use sue_core::{Arena, EntityId, RasterTile2D};
use sue_paint::Patience;

const SIZE: [u32; 2] = [5_200, 4_600];

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// Sue Paint with a canvas of [`SIZE`], seen whole, and the Fill tool.
fn large(name: &str) -> PaintDriver {
    let (runtime, root) = runtime(name);
    last_canvas(&root, SIZE[0], SIZE[1]);
    let mut driver = PaintDriver::with(runtime, root);
    sue_paint::wait_for_edits(Patience::NextStep);
    driver.command("view.fit");
    driver.command("tool.fill");
    driver.settle(4);
    driver
}

fn arena(driver: &PaintDriver) -> &Arena {
    &driver.runtime.engine.world.arena
}

/// The layers, bottom first.
fn stack(driver: &PaintDriver) -> Vec<EntityId> {
    let arena = arena(driver);
    let picture = arena
        .iter()
        .find(|(_, entity)| sue_model::picture::is_picture(entity))
        .map(|(_, entity)| entity.id())
        .expect("a picture");
    let layers = sue_paint::doc::layers(arena, picture);
    layers.into_iter().map(|layer| layer.id).collect()
}

fn pixels(driver: &PaintDriver, layer: EntityId) -> &RasterTile2D {
    sue_paint::doc::raster(arena(driver), layer).expect("pixels")
}

/// How opaque the top layer is at `(x, y)`.
fn alpha(driver: &PaintDriver, [x, y]: [u32; 2]) -> u8 {
    let raster = pixels(driver, *stack(driver).last().expect("a layer"));
    raster.bytes().expect("bytes")[((y * SIZE[0] + x) * 4 + 3) as usize]
}

fn depth(driver: &PaintDriver) -> usize {
    driver.runtime.engine.history.depth()
}

/// Frames until there are `steps` steps, at most a minute.
fn until(driver: &mut PaintDriver, steps: usize) {
    let began = Instant::now();
    while depth(driver) != steps {
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "never landed: {} steps, not {steps}; {:?}",
            depth(driver),
            driver.texts
        );
        driver.step(Vec::new());
        std::thread::sleep(Duration::from_millis(1));
    }
    driver.settle(3);
    assert_eq!(depth(driver), steps, "one step and no more");
}

/// A press of the Fill tool in the middle of the canvas.
fn pour(driver: &mut PaintDriver) -> Pos2 {
    let middle = paint_middle(&driver.runtime);
    driver.step(vec![Event::PointerMoved(middle)]);
    driver.step(vec![button(middle, true)]);
    driver.step(vec![button(middle, false)]);
    middle
}

#[test]
fn a_large_fill_lands_as_one_step_and_undoes_exactly() {
    let mut driver = large("large-fill");
    let (steps, corner) = (depth(&driver), [SIZE[0] - 1, SIZE[1] - 1]);
    assert_eq!(alpha(&driver, corner), 0);
    pour(&mut driver);
    until(&mut driver, steps + 1);
    assert_eq!((alpha(&driver, [0, 0]), alpha(&driver, corner)), (255, 255));
    driver.command("edit.undo");
    assert_eq!((alpha(&driver, [0, 0]), alpha(&driver, corner)), (0, 0));
    driver.command("edit.redo");
    assert_eq!(alpha(&driver, corner), 255);
}

#[test]
fn a_command_and_a_stroke_find_a_large_fill_done() {
    let mut driver = large("large-fill-then");
    let steps = depth(&driver);
    let middle = pour(&mut driver);
    // A new layer goes over the filled one, whether it had landed or not.
    driver.command("layer.new");
    assert_eq!(depth(&driver), steps + 2);
    driver.command("edit.undo");
    assert_eq!(alpha(&driver, [3, 3]), 255);
    driver.command("edit.undo");
    assert_eq!(alpha(&driver, [3, 3]), 0);

    pour(&mut driver);
    driver.command("tool.eraser");
    driver.step(vec![Event::PointerMoved(middle)]);
    driver.step(vec![button(middle, true)]);
    for k in 1..=12 {
        driver.step(vec![Event::PointerMoved(
            middle + vec2(6.0, 3.0) * k as f32,
        )]);
    }
    driver.step(vec![button(middle + vec2(72.0, 36.0), false)]);
    until(&mut driver, steps + 2);
    // The stroke is the last step, the fill the one before it.
    driver.command("edit.undo");
    assert_eq!(alpha(&driver, [3, 3]), 255);
    driver.command("edit.undo");
    assert_eq!(alpha(&driver, [3, 3]), 0);
}

#[test]
fn undo_takes_back_a_large_fill_still_being_worked_out() {
    let mut driver = large("large-fill-undo");
    let steps = depth(&driver);
    pour(&mut driver);
    driver.step(vec![key(Key::Z, Modifiers::COMMAND)]);
    driver.settle(3);
    assert_eq!(depth(&driver), steps, "the fill and nothing before it");
    assert_eq!(alpha(&driver, [3, 3]), 0);
    driver.step(vec![key(Key::Y, Modifiers::COMMAND)]);
    driver.settle(3);
    assert_eq!(alpha(&driver, [3, 3]), 255, "and it can be had again");
}

#[test]
fn escape_gives_up_a_large_fill_or_leaves_it_whole() {
    let mut driver = large("large-fill-escape");
    let steps = depth(&driver);
    pour(&mut driver);
    let landed = depth(&driver) > steps;
    driver.step(vec![key(Key::Escape, Modifiers::NONE)]);
    for _ in 0..200 {
        driver.step(Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    let filled = alpha(&driver, [3, 3]) == 255;
    assert_eq!(filled, depth(&driver) == steps + 1);
    assert_eq!(filled, landed, "given up, it never comes");
}

#[test]
fn large_layers_merge_as_one_step() {
    let mut driver = large("large-merge");
    pour(&mut driver);
    driver.command("layer.new");
    driver.command("subtool.pen.G-pen");
    let middle = paint_middle(&driver.runtime);
    let (from, to) = (middle - vec2(60.0, 0.0), middle + vec2(60.0, 0.0));
    let steps = depth(&driver);
    driver.drag(from, to, PointerButton::Primary);
    until(&mut driver, steps + 1);
    let above = stack(&driver);
    let [.., low, top] = above[..] else {
        panic!("two layers");
    };
    let line = pixels(&driver, top).clone();
    let fill = pixels(&driver, low).clone();
    driver.command("layer.merge_down");
    until(&mut driver, steps + 2);
    assert_eq!(stack(&driver).len(), above.len() - 1);
    let merged = pixels(&driver, low);
    let (line, fill) = (line.bytes().unwrap(), fill.bytes().unwrap());
    let made = merged.bytes().unwrap();
    for at in (0..made.len()).step_by(4 * 997) {
        let (over, under) = (&line[at..at + 4], &fill[at..at + 4]);
        if over[3] == 0 {
            assert_eq!(made[at..at + 4], *under);
        } else if over[3] == 255 {
            assert_eq!(made[at..at + 4], *over);
        }
    }
    driver.command("edit.undo");
    assert_eq!(stack(&driver), above);
    assert!(pixels(&driver, top).bytes().unwrap() == line);
    assert!(pixels(&driver, low).bytes().unwrap() == fill);
}

#[test]
fn a_mask_of_a_large_selection_is_what_the_tools_draw_on_next() {
    let mut driver = large("large-mask");
    pour(&mut driver);
    driver.command("select.all");
    let steps = depth(&driver);
    driver.command("layer.mask.outside");
    until(&mut driver, steps + 1);
    let layer = *stack(&driver).last().unwrap();
    let mask = sue_paint::doc::mask_of(arena(&driver), layer).expect("a mask");
    assert!(
        pixels(&driver, mask)
            .bytes()
            .unwrap()
            .iter()
            .all(|v| *v == 255)
    );
    driver.command("edit.undo");
    assert_eq!(sue_paint::doc::mask_of(arena(&driver), layer), None);
}

#[test]
fn a_large_filter_is_kept_as_its_preview_showed_it() {
    let mut driver = large("large-filter");
    let steps = depth(&driver);
    pour(&mut driver);
    until(&mut driver, steps + 1);
    let filled = pixels(&driver, *stack(&driver).last().unwrap()).clone();
    let first = |driver: &PaintDriver| {
        let raster = pixels(driver, *stack(driver).last().unwrap());
        <[u8; 4]>::try_from(&raster.bytes().unwrap()[..4]).unwrap()
    };
    let was = first(&driver);

    // One without a dialog, and Esc right after it: whole or not at all.
    driver.command("filter.invert");
    until(&mut driver, steps + 2);
    let turned = first(&driver);
    assert_eq!(turned, [255 - was[0], 255 - was[1], 255 - was[2], 255]);
    driver.command("edit.undo");
    assert_eq!(first(&driver), was);

    // One with a dialog: Cancel leaves nothing, OK one step.
    let shown = |driver: &mut PaintDriver| {
        driver.command("filter.gaussian");
        for _ in 0..40 {
            driver.step(Vec::new());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    shown(&mut driver);
    driver.step(vec![key(Key::Escape, Modifiers::NONE)]);
    driver.settle(3);
    assert_eq!(depth(&driver), steps + 1);
    let now = pixels(&driver, *stack(&driver).last().unwrap());
    assert!(now.bytes().unwrap() == filled.bytes().unwrap());
    // Something to blur.
    driver.command("tool.eraser");
    let middle = paint_middle(&driver.runtime);
    let (from, to) = (middle - vec2(80.0, 0.0), middle + vec2(80.0, 0.0));
    driver.drag(from, to, PointerButton::Primary);
    until(&mut driver, steps + 2);
    let line = pixels(&driver, *stack(&driver).last().unwrap()).clone();
    shown(&mut driver);
    driver.step(vec![key(Key::Enter, Modifiers::NONE)]);
    until(&mut driver, steps + 3);
    let soft = pixels(&driver, *stack(&driver).last().unwrap()).clone();
    assert!(soft.bytes().unwrap() != line.bytes().unwrap());
    driver.command("edit.undo");
    let now = pixels(&driver, *stack(&driver).last().unwrap());
    assert!(now.bytes().unwrap() == line.bytes().unwrap());
    driver.command("edit.redo");
    let now = pixels(&driver, *stack(&driver).last().unwrap());
    assert!(now.bytes().unwrap() == soft.bytes().unwrap());
}

/// A key while a long filter is worked out: Sue answers at once, with a
/// window that names it. Cancel takes the filter back; else the window
/// goes when it is done, and what was pressed meanwhile did nothing.
#[test]
fn a_key_during_a_long_filter_is_answered_and_does_not_wait() {
    let mut driver = large("large-busy");
    let steps = depth(&driver);
    pour(&mut driver);
    until(&mut driver, steps + 1);
    sue_paint::wait_for_edits(Patience::Moment);
    let before = pixels(&driver, *stack(&driver).last().unwrap()).clone();
    let long = |driver: &mut PaintDriver| {
        driver.command("filter.radial_blur");
        driver.settle(3);
        driver.step(vec![key(egui::Key::Enter, Modifiers::NONE)]);
    };
    let working = |driver: &PaintDriver| driver.rect_of("Cancel").is_some();

    long(&mut driver);
    let start = Instant::now();
    driver.step(vec![key(egui::Key::Z, Modifiers::COMMAND)]);
    assert!(start.elapsed() < Duration::from_secs(3), "it did not wait");
    driver.settle(2);
    // The canvas shows the filter's preview still: what is kept for after
    // a crash waits until there is a step for it.
    assert!(driver.runtime.applets.holds_preview());
    assert!(working(&driver), "{:?}", driver.texts);
    driver.step(vec![key(egui::Key::Escape, Modifiers::NONE)]);
    driver.settle(2);
    assert!(!working(&driver) && !driver.runtime.applets.holds_preview());
    assert_eq!(depth(&driver), steps + 1);
    assert_eq!(pixels(&driver, *stack(&driver).last().unwrap()), &before);

    long(&mut driver);
    driver.step(vec![key(egui::Key::Z, Modifiers::COMMAND)]);
    until(&mut driver, steps + 2);
    driver.settle(2);
    assert!(!working(&driver), "{:?}", driver.texts);
    driver.command("edit.undo");
    assert_eq!(pixels(&driver, *stack(&driver).last().unwrap()), &before);
}

/// Each of these keeps the layer as it was, near 100 MB of it: given less
/// memory than they take together, the oldest are let go of. What is left
/// undoes exactly, and the canvas still counts as changed.
#[test]
fn undo_lets_go_of_the_oldest_steps_when_they_fill_the_memory() {
    let mut driver = large("large-undo");
    let steps = depth(&driver);
    pour(&mut driver);
    until(&mut driver, steps + 1);
    let top = |driver: &PaintDriver| {
        pixels(driver, *stack(driver).last().unwrap())
            .bytes()
            .unwrap()[..4]
            .to_vec()
    };
    let filled = top(&driver);
    for n in 0..5 {
        driver.command("filter.invert");
        until(&mut driver, steps + 2 + n);
    }
    let inverted = top(&driver);
    assert_ne!(inverted, filled);
    let layer = SIZE[0] as usize * SIZE[1] as usize * 4;
    let held = driver.runtime.engine.history.held();
    assert!(held >= layer * 5 && held < layer * 8, "{held}");

    driver.runtime.undo_memory = layer * 3 + layer / 2;
    driver.settle(3);
    let history = &driver.runtime.engine.history;
    assert!(history.held() <= driver.runtime.undo_memory);
    assert_eq!(history.history().len(), 3);
    assert_eq!(top(&driver), inverted, "nothing on the canvas changed");
    let mut shown = Vec::new();
    while driver.runtime.engine.history.can_undo() {
        driver.command("edit.undo");
        shown.push(top(&driver));
    }
    assert_eq!(shown, [filled.clone(), inverted.clone(), filled.clone()]);
    driver.command("edit.undo");
    assert_eq!(top(&driver), filled, "no step before that one");
    for _ in 0..3 {
        driver.command("edit.redo");
    }
    assert_eq!(top(&driver), inverted);

    // However little there is, the last two can be undone.
    driver.runtime.undo_memory = 1;
    driver.settle(3);
    assert_eq!(driver.runtime.engine.history.history().len(), 2);
}
