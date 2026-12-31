//! Whatever is done while a transform box is open, the picture and its
//! history stay in step: undone all the way it is the blank canvas again,
//! redone all the way it is what it was.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use sue_core::{Arena, EntityId};

fn arena(paint: &PaintDriver) -> &Arena {
    &paint.runtime.engine.world.arena
}

fn focus(paint: &PaintDriver) -> EntityId {
    let applets = &paint.runtime.applets;
    let id = sue_wm::AppletId::new(sue_paint::ID).unwrap();
    let applet = applets.get(&id).expect("Sue Paint");
    applet.focus().expect("a canvas")
}

/// The layers of a picture as [`look`] sees them.
type Look = Vec<(EntityId, Vec<u8>, String)>;

/// Every layer of `picture`: its id, its pixels and how it is shown.
fn look(paint: &PaintDriver, picture: EntityId) -> Look {
    let layers = sue_paint::doc::layers(arena(paint), picture);
    let layers = layers.into_iter().map(|layer| {
        let raster = sue_paint::doc::raster(arena(paint), layer.id);
        let bytes = raster.and_then(sue_core::RasterTile2D::bytes);
        let bytes = bytes.map(<[u8]>::to_vec).unwrap_or_default();
        (layer.id, bytes, format!("{:?}", layer.style))
    });
    layers.collect()
}

fn key(paint: &mut PaintDriver, key: Key, modifiers: Modifiers) {
    paint.step(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }]);
    paint.settle(6);
}

/// The steps to undo on the canvas in front.
fn steps(paint: &PaintDriver) -> usize {
    paint.runtime.engine.history.depth()
}

/// The history of the canvas in front, all the way back or forth.
fn all_the_way(paint: &mut PaintDriver, command: &str) {
    for _ in 0..12 {
        paint.command(command);
        paint.settle(3);
    }
}

/// A canvas with a stroke, a transform box around it, moved.
fn moved(name: &str) -> (PaintDriver, EntityId, Look) {
    let mut paint = PaintDriver::new(name);
    paint.settle(3);
    let picture = focus(&paint);
    let blank = look(&paint, picture);
    let (a, b) = (pos2(620.0, 400.0), pos2(760.0, 460.0));
    paint.drag(a, b, PointerButton::Primary);
    paint.settle(6);
    assert_ne!(look(&paint, picture), blank, "a stroke");
    let drawn = look(&paint, picture);
    paint.command("edit.transform.scale");
    paint.settle(4);
    // Beside the middle, which is the mark it turns around.
    let middle: Pos2 = a + (b - a) * 0.3;
    paint.drag(middle, middle + vec2(40.0, 60.0), PointerButton::Primary);
    paint.settle(4);
    assert!(look(&paint, picture) != drawn, "the box moves the stroke");
    (paint, picture, blank)
}

/// Does `act` with the box open, ends the box if it still is, and goes
/// back and forth through the whole history.
fn in_step(name: &str, act: impl FnOnce(&mut PaintDriver)) {
    let (mut paint, picture, blank) = moved(name);
    act(&mut paint);
    paint.settle(4);
    key(&mut paint, Key::Enter, Modifiers::NONE);
    paint.settle(6);
    let done = look(&paint, picture);
    all_the_way(&mut paint, "edit.undo");
    assert!(
        look(&paint, picture) == blank,
        "{name}: undone, it is blank"
    );
    all_the_way(&mut paint, "edit.redo");
    let again = look(&paint, picture);
    // Undo in the middle leaves a step to redo: then there is more.
    assert!(again == done || name == "transform-undo", "{name}: redone");
    all_the_way(&mut paint, "edit.undo");
    assert!(look(&paint, picture) == blank, "{name}: undone again");
}

#[test]
fn nothing_else_done() {
    in_step("transform-only", |_| {});
}

#[test]
fn undo_by_key() {
    in_step("transform-undo", |paint| {
        key(paint, Key::Z, Modifiers::COMMAND);
    });
}

#[test]
fn undo_by_command() {
    in_step("transform-undo", |paint| paint.command("edit.undo"));
}

#[test]
fn a_new_layer() {
    in_step("transform-new-layer", |paint| {
        paint.command("layer.new");
    });
}

#[test]
fn the_layer_cleared() {
    in_step("transform-clear", |paint| paint.command("edit.clear"));
}

#[test]
fn the_layer_deleted() {
    in_step("transform-delete", |paint| paint.command("layer.delete"));
}

#[test]
fn the_canvas_turned() {
    in_step("transform-turn", |paint| {
        paint.command("canvas.rotate_right");
    });
}

#[test]
fn a_page_added() {
    in_step("transform-page", |paint| paint.command("story.add"));
}

#[test]
fn saved_with_the_box_open() {
    let (mut paint, picture, blank) = moved("transform-save");
    paint.command("file.save");
    paint.settle(4);
    let kept = look(&paint, picture);
    assert_eq!(steps(&paint), 2, "the stroke and the transform");
    all_the_way(&mut paint, "edit.undo");
    assert!(look(&paint, picture) == blank);
    all_the_way(&mut paint, "edit.redo");
    assert!(look(&paint, picture) == kept);
}

#[test]
fn undo_takes_back_the_box_and_only_it() {
    for by_key in [true, false] {
        let (mut paint, picture, blank) = moved("transform-undo-once");
        let undo = |paint: &mut PaintDriver| {
            if by_key {
                key(paint, Key::Z, Modifiers::COMMAND);
            } else {
                paint.command("edit.undo");
                paint.settle(4);
            }
        };
        assert_eq!(steps(&paint), 1);
        undo(&mut paint);
        assert_eq!(steps(&paint), 1, "the stroke is still there");
        let drawn = look(&paint, picture);
        assert!(drawn != blank);
        key(&mut paint, Key::Enter, Modifiers::NONE);
        assert!(look(&paint, picture) == drawn, "no box is left");
        undo(&mut paint);
        assert!(look(&paint, picture) == blank);
        key(&mut paint, Key::Y, Modifiers::COMMAND);
        assert!(look(&paint, picture) == drawn, "the stroke as it was drawn");
    }
}

#[test]
fn a_puppet_warp_open() {
    for command in ["edit.clear", "layer.delete", "edit.undo", "window.next_tab"] {
        let mut paint = PaintDriver::new("warp-open");
        paint.settle(3);
        let picture = focus(&paint);
        let blank = look(&paint, picture);
        let (a, b) = (pos2(620.0, 400.0), pos2(760.0, 460.0));
        paint.drag(a, b, PointerButton::Primary);
        paint.settle(6);
        let drawn = look(&paint, picture);
        paint.command("edit.transform.puppet");
        paint.settle(4);
        // A pin at each end, then one of them dragged.
        for at in [a, b] {
            paint.drag(at, at, PointerButton::Primary);
        }
        paint.drag(b, b + vec2(30.0, 50.0), PointerButton::Primary);
        paint.settle(4);
        assert!(look(&paint, picture) != drawn, "the pin bends the stroke");
        paint.command(command);
        paint.settle(4);
        key(&mut paint, Key::Enter, Modifiers::NONE);
        all_the_way(&mut paint, "edit.undo");
        assert!(look(&paint, picture) == blank, "{command}: undone");
    }
}

#[test]
fn another_canvas_shown() {
    let (mut paint, picture, blank) = moved("transform-tab");
    paint.command("file.new");
    paint.settle(4);
    key(&mut paint, Key::Enter, Modifiers::NONE);
    paint.settle(20);
    let other = focus(&paint);
    assert_ne!(other, picture, "a second canvas");
    let empty = look(&paint, other);
    let kept = look(&paint, picture);
    key(&mut paint, Key::Enter, Modifiers::NONE);
    assert_eq!(steps(&paint), 0, "the new canvas has no step");
    all_the_way(&mut paint, "edit.undo");
    assert!(look(&paint, other) == empty);
    paint.command("window.next_tab");
    paint.settle(6);
    assert_eq!(focus(&paint), picture);
    assert!(look(&paint, picture) == kept, "as it was left");
    all_the_way(&mut paint, "edit.undo");
    assert!(look(&paint, picture) == blank, "undone, it is blank");
    all_the_way(&mut paint, "edit.redo");
    assert!(look(&paint, picture) == kept, "redone");

    // And with the tab itself, a transform open.
    paint.command("edit.transform.scale");
    paint.settle(4);
    paint.drag(
        pos2(730.0, 490.0),
        pos2(700.0, 470.0),
        PointerButton::Primary,
    );
    paint.settle(4);
    let shifted = look(&paint, picture);
    assert!(shifted != kept, "the box moves it");
    paint.command("window.next_tab");
    paint.settle(6);
    assert_eq!(focus(&paint), other);
    key(&mut paint, Key::Enter, Modifiers::NONE);
    assert_eq!(steps(&paint), 0, "nothing lands on the other");
    assert!(look(&paint, other) == empty);
    assert!(look(&paint, picture) == shifted, "what was moved is kept");
    paint.command("window.next_tab");
    paint.settle(6);
    all_the_way(&mut paint, "edit.undo");
    assert!(look(&paint, picture) == blank, "undone, it is blank again");
}
