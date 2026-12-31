//! A picture that becomes a story keeps its history: undo and redo run
//! through the step that began the story, strokes before it included.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton, pos2};
use sue_core::{Arena, EntityId};

fn arena(paint: &PaintDriver) -> &Arena {
    &paint.runtime.engine.world.arena
}

/// How much of the document there is: its entities, and the painted
/// bytes of every layer.
fn all(paint: &PaintDriver) -> (Vec<EntityId>, usize) {
    let mut ids: Vec<_> = arena(paint).iter().map(|(_, item)| item.id()).collect();
    ids.sort_unstable();
    let painted = |id: &EntityId| {
        sue_paint::doc::raster(arena(paint), *id)
            .and_then(sue_core::RasterTile2D::bytes)
            .map_or(0, |bytes| bytes.iter().filter(|byte| **byte != 0).count())
    };
    let painted = ids.iter().map(painted).sum();
    (ids, painted)
}

fn key(paint: &mut PaintDriver, key: Key) {
    paint.step(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }]);
    paint.settle(4);
}

/// Draws, runs `make`, which begins a story, and goes all the way back
/// and forth again.
fn through(name: &str, make: impl FnOnce(&mut PaintDriver)) {
    let mut paint = PaintDriver::new(name);
    paint.settle(3);
    let blank = all(&paint);
    paint.drag(
        pos2(620.0, 400.0),
        pos2(760.0, 460.0),
        PointerButton::Primary,
    );
    paint.settle(6);
    let drawn = all(&paint);
    assert!(drawn.1 > blank.1, "a stroke");
    make(&mut paint);
    paint.settle(6);
    let made = all(&paint);
    assert!(made.0.len() > drawn.0.len() + 1, "a story and a page");
    for round in 0..2 {
        key(&mut paint, Key::Z);
        assert_eq!(all(&paint), drawn, "{round}: the story goes in one step");
        key(&mut paint, Key::Z);
        assert_eq!(all(&paint), blank, "{round}: then the stroke");
        key(&mut paint, Key::Y);
        assert_eq!(all(&paint), drawn, "{round}: the stroke is back");
        key(&mut paint, Key::Y);
        assert_eq!(all(&paint), made, "{round}: and the story");
    }
}

#[test]
fn undo_and_redo_run_through_the_first_added_page() {
    through("redo-add-page", |paint| paint.command("story.add"));
}

#[test]
fn undo_and_redo_run_through_the_first_new_cut() {
    through("redo-new-cut", |paint| {
        paint.command("window.cuts");
        paint.settle(4);
        paint.click_text("New Cut");
    });
}
