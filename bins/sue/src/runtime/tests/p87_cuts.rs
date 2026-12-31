//! The Cut List by keyboard: the arrows go from cut to cut, Enter opens
//! one, and the one-letter keys stay the tools'.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton};
use sue_core::EntityId;
use sue_paint::cuts;

fn press(paint: &mut PaintDriver, key: Key, modifiers: Modifiers) {
    paint.step(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }]);
    paint.settle(4);
}

fn shown(paint: &PaintDriver) -> EntityId {
    let id = sue_wm::AppletId::new(sue_paint::ID).unwrap();
    let applet = paint.runtime.applets.get(&id).expect("Sue Paint");
    applet.focus().expect("a canvas")
}

#[test]
fn the_arrow_keys_go_from_cut_to_cut() {
    let mut paint = PaintDriver::new("cuts-keys");
    paint.settle(3);
    paint.command("window.cuts");
    paint.settle(4);
    for _ in 0..3 {
        paint.click_text("New Cut");
        paint.settle(6);
    }
    let first = shown(&paint);
    let all = cuts::beside(&paint.runtime.engine.world.arena, first);
    assert_eq!(all.len(), 4);
    assert_eq!(all[0].id, first);
    // The last New Cut is picked, but the list has no keys yet.
    let row = paint.rect_of(&all[1].name).expect("the row").center();
    paint.drag(row, row, PointerButton::Primary);
    paint.settle(4);
    press(&mut paint, Key::ArrowDown, Modifiers::NONE);
    press(&mut paint, Key::Enter, Modifiers::NONE);
    assert_eq!(shown(&paint), all[2].id, "one down, opened");
    // Past the last there is nothing; Home is the first.
    for _ in 0..5 {
        press(&mut paint, Key::ArrowDown, Modifiers::NONE);
    }
    press(&mut paint, Key::ArrowUp, Modifiers::NONE);
    press(&mut paint, Key::Enter, Modifiers::NONE);
    assert_eq!(shown(&paint), all[2].id);
    press(&mut paint, Key::End, Modifiers::NONE);
    press(&mut paint, Key::Enter, Modifiers::NONE);
    assert_eq!(shown(&paint), all[3].id);
    press(&mut paint, Key::Home, Modifiers::NONE);
    press(&mut paint, Key::Enter, Modifiers::NONE);
    assert_eq!(shown(&paint), first);
    // A tool's letter still picks the tool: P goes from the pen to the
    // pencil.
    assert!(paint.rect_of("Mechanical pencil").is_none());
    press(&mut paint, Key::P, Modifiers::NONE);
    assert!(paint.rect_of("Mechanical pencil").is_some());
}
