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
#[track_caller]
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

/// An Auto Action whose steps take long goes on by itself, step after
/// step, while Sue stays awake. A command comes after all of it, a key is
/// answered with the window, and Esc ends it where it is.
#[test]
fn an_auto_action_over_a_large_canvas_does_every_step_in_order() {
    let mut driver = large("large-action");
    let start = depth(&driver);
    let steps = [
        "edit.fill",
        "filter.invert",
        "layer.new",
        "edit.fill",
        "layer.merge_down",
        "filter.invert",
    ];
    driver.command("auto.new");
    driver.command("auto.record");
    for step in steps {
        driver.command(step);
    }
    driver.command("auto.record");
    driver.settle(2);
    let all = start + steps.len();
    assert_eq!(depth(&driver), all, "recorded as it is done");
    let top = |driver: &PaintDriver| pixels(driver, *stack(driver).last().unwrap()).clone();
    let (made, layers) = (top(&driver), stack(&driver).len());
    let back = |driver: &mut PaintDriver| {
        while depth(driver) > start {
            driver.command("edit.undo");
        }
        driver.settle(2);
    };
    let same = |driver: &PaintDriver| {
        assert_eq!(stack(driver).len(), layers);
        assert!(top(driver) == made, "as recorded");
    };
    back(&mut driver);

    // By itself.
    sue_paint::wait_for_edits(Patience::Moment);
    driver.command("auto.play");
    assert_eq!(depth(&driver), start, "the first step is being worked out");
    until(&mut driver, all);
    same(&driver);

    // A command right behind it comes after the last step.
    back(&mut driver);
    driver.command("auto.play");
    driver.command("layer.new");
    assert_eq!(depth(&driver), all + 1);
    assert_eq!(stack(&driver).len(), layers + 1);
    driver.command("edit.undo");
    same(&driver);

    // A key is not heard, and a window says so, until all of it is done.
    back(&mut driver);
    driver.command("auto.play");
    driver.step(vec![key(egui::Key::Z, Modifiers::COMMAND)]);
    driver.step(Vec::new());
    let working = |driver: &PaintDriver| driver.rect_of("Cancel").is_some();
    assert!(working(&driver) || depth(&driver) == all);
    until(&mut driver, all);
    assert!(!working(&driver), "{:?}", driver.texts);
    same(&driver);

    // Esc ends all of it, not only the step.
    back(&mut driver);
    driver.command("auto.play");
    driver.step(vec![key(egui::Key::Escape, Modifiers::NONE)]);
    let there = depth(&driver);
    assert!(there < all, "stopped");
    for _ in 0..40 {
        driver.step(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(depth(&driver), there, "nothing goes on");
}

/// Quick Filter on everything shown: its window comes up once the merged
/// layer is there, on that one. Cancel takes the layer back.
#[test]
fn quick_filter_over_all_layers_waits_for_the_merged_one() {
    let mut driver = large("large-quick");
    // A color the first look changes.
    driver.command("color.settings");
    driver.settle(4);
    let hex = super::paint_color::control(&mut driver, "Hex");
    super::paint_color::click(&mut driver, hex.center(), PointerButton::Primary);
    super::paint_color::type_over(&mut driver, "#336699");
    driver.click_text("OK");
    let (steps, layers) = (depth(&driver) + 1, stack(&driver));
    pour(&mut driver);
    until(&mut driver, steps);
    sue_paint::wait_for_edits(Patience::Moment);
    let open = |driver: &PaintDriver| driver.rect_of("Cancel").is_some();
    driver.command("filter.quick.all");
    assert_eq!(depth(&driver), steps, "the merged layer is being made");
    until(&mut driver, steps + 1);
    assert!(open(&driver), "{:?}", driver.texts);
    let merged = *stack(&driver).last().unwrap();
    assert!(!layers.contains(&merged));
    let filled = pixels(&driver, layers[layers.len() - 1]).clone();
    let before = pixels(&driver, merged).clone();
    let first = before.bytes().unwrap_or_default().get(..3).map(Vec::from);
    assert_eq!(first, Some(vec![0x33, 0x66, 0x99]), "the color typed");
    driver.step(vec![key(egui::Key::Enter, Modifiers::NONE)]);
    until(&mut driver, steps + 2);
    assert!(pixels(&driver, merged) != &before, "the merged layer");
    assert!(pixels(&driver, layers[layers.len() - 1]) == &filled);
    driver.command("edit.undo");
    driver.command("edit.undo");
    assert_eq!(stack(&driver), layers);

    driver.command("filter.quick.all");
    until(&mut driver, steps + 1);
    assert!(open(&driver));
    driver.step(vec![key(egui::Key::Escape, Modifiers::NONE)]);
    driver.settle(2);
    assert_eq!(stack(&driver), layers, "taken back");
    assert!(!open(&driver));
}

/// A layer that takes long to make is in the Timeline like any other, in
/// the same step.
#[test]
fn a_layer_made_from_a_large_canvas_gets_its_track() {
    let mut driver = large("large-track");
    let steps = depth(&driver);
    pour(&mut driver);
    until(&mut driver, steps + 1);
    driver.command("anim.timeline.new");
    driver.settle(2);
    driver.step(vec![key(egui::Key::Enter, Modifiers::NONE)]);
    driver.settle(4);
    let steps = depth(&driver);
    let track = |driver: &PaintDriver, layer: EntityId| {
        let arena = arena(driver);
        let picture = arena
            .iter()
            .find(|(_, entity)| sue_model::picture::is_picture(entity))
            .map(|(_, entity)| entity.id())
            .unwrap();
        let sequence = sue_paint::anim::timeline(arena, picture).expect("a timeline");
        sue_paint::anim::setup::track_of_layer(sequence, layer).is_some()
    };
    let old = stack(&driver);
    assert!(track(&driver, *old.last().unwrap()));
    sue_paint::wait_for_edits(Patience::Moment);
    driver.command("layer.merge_visible");
    until(&mut driver, steps + 1);
    let new = stack(&driver);
    assert_eq!(new.len(), old.len() + 1);
    let made = *new.iter().find(|layer| !old.contains(layer)).unwrap();
    assert!(track(&driver, made), "it is in the Timeline");
    driver.command("edit.undo");
    assert_eq!(stack(&driver), old);
}

/// Commands of two parts do the second when the first is there: Cut and
/// Paste is one step, and Pose Scanner asks for the photo of the figure it
/// just made.
#[test]
fn what_follows_a_long_edit_waits_for_it() {
    let mut driver = large("large-two-parts");
    let steps = depth(&driver);
    pour(&mut driver);
    until(&mut driver, steps + 1);
    let (old, corner) = (stack(&driver), [3, 3]);
    let filled = pixels(&driver, *old.last().unwrap()).clone();
    sue_paint::wait_for_edits(Patience::Moment);
    driver.command("edit.cut_paste");
    until(&mut driver, steps + 2);
    let new = stack(&driver);
    assert_eq!(new.len(), old.len() + 1);
    assert_eq!(alpha(&driver, corner), 255, "pasted");
    let below = pixels(&driver, *old.last().unwrap()).bytes().unwrap();
    assert!(below.iter().skip(3).step_by(4).all(|alpha| *alpha == 0));
    driver.command("edit.undo");
    assert_eq!(stack(&driver), old);
    assert!(pixels(&driver, *old.last().unwrap()) == &filled);

    driver.command("file.import.pose_scanner");
    until(&mut driver, steps + 2);
    let asked = driver
        .runtime
        .pending_pick()
        .map(|pick| pick.purpose.clone());
    assert!(asked.is_some(), "it asks for the photo: {:?}", driver.texts);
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
