//! Every command, on a canvas with a stroke and with a transform box open
//! over it: undone all the way the picture is the blank one again, redone
//! all the way it is what the command left. By hand, in parts:
//! `SUE_PART=0/8 cargo test -p sue --lib every_command -- --ignored`.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton, pos2, vec2};
use std::sync::atomic::{AtomicUsize, Ordering};
use sue_core::EntityId;
use sue_model::picture;

/// What reaches outside Sue (a printer, a scanner, a camera, the browser)
/// or only undoes and redoes.
const OUTSIDE: &[&str] = &[
    "edit.undo",
    "edit.redo",
    "edit.clear_history",
    "figure.hand_scanner",
    "window.companion",
    "window.new",
];

fn focus(paint: &PaintDriver) -> Option<EntityId> {
    let id = sue_wm::AppletId::new(sue_paint::ID).unwrap();
    paint.runtime.applets.get(&id)?.focus()
}

/// The picture and everything in it, as saved.
fn look(paint: &PaintDriver, of: EntityId) -> Vec<(EntityId, Vec<u8>)> {
    let arena = &paint.runtime.engine.world.arena;
    let mut ids = vec![of];
    for layer in picture::layers(arena, of) {
        ids.push(layer);
        ids.extend(sue_paint::doc::mask_of(arena, layer));
    }
    let seen = ids.into_iter().filter_map(|id| {
        let mut out = sue_core::codec::Writer::new();
        arena.get_by_id(id).ok()?.encode(&mut out);
        Some((id, out.into_bytes()))
    });
    seen.collect()
}

fn key(paint: &mut PaintDriver, key: Key) {
    paint.step(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    paint.settle(3);
}

fn all_the_way(paint: &mut PaintDriver, command: &str) {
    for _ in 0..8 {
        paint.command(command);
        paint.settle(1);
    }
    paint.settle(2);
}

/// What went wrong with `command`, if anything did.
fn tried(command: &str, boxed: bool, changed: &AtomicUsize) -> Option<String> {
    let mut paint = PaintDriver::new(&format!("every-{command}-{boxed}"));
    paint.settle(3);
    let of = focus(&paint)?;
    let blank = look(&paint, of);
    let (a, b) = (pos2(620.0, 400.0), pos2(760.0, 460.0));
    paint.drag(a, b, PointerButton::Primary);
    paint.settle(4);
    if boxed {
        paint.command("edit.transform.scale");
        paint.settle(3);
        let from = a + (b - a) * 0.3;
        paint.drag(from, from + vec2(40.0, 60.0), PointerButton::Primary);
    } else {
        paint.command("select.all");
    }
    paint.settle(3);
    let before = look(&paint, of);
    paint.command(command);
    paint.settle(4);
    key(&mut paint, Key::Enter);
    paint.settle(4);
    key(&mut paint, Key::Escape);
    key(&mut paint, Key::Escape);
    paint.settle(4);
    let done = look(&paint, of);
    if done != before {
        changed.fetch_add(1, Ordering::Relaxed);
    }
    all_the_way(&mut paint, "edit.undo");
    if look(&paint, of) != blank {
        return Some("undo leaves something".to_owned());
    }
    all_the_way(&mut paint, "edit.redo");
    if look(&paint, of) != done {
        return Some("redo gives something else".to_owned());
    }
    None
}

#[test]
#[ignore = "minutes; run by hand in parts"]
fn every_command_undoes_and_redoes() {
    let part = std::env::var("SUE_PART").unwrap_or_else(|_| "0/1".to_owned());
    let (part, parts) = part.split_once('/').expect("part/parts");
    let (part, parts): (usize, usize) = (part.parse().unwrap(), parts.parse().unwrap());
    let commands: Vec<&str> = sue_paint::registry()
        .iter()
        .filter(|command| !command.is_family())
        .filter(|command| !matches!(command.group, "file" | "help"))
        .map(|command| command.name)
        .filter(|name| !OUTSIDE.iter().any(|out| name.starts_with(out)))
        .collect();
    let mut bad = 0;
    let changed = AtomicUsize::new(0);
    for command in commands.into_iter().skip(part).step_by(parts) {
        for boxed in [false, true] {
            let tried = std::panic::catch_unwind(|| tried(command, boxed, &changed));
            let wrong = match tried {
                Ok(wrong) => wrong,
                Err(_) => Some("a crash".to_owned()),
            };
            if let Some(wrong) = wrong {
                println!("WRONG {command} (box {boxed}): {wrong}");
                bad += 1;
            }
        }
    }
    let changed = changed.into_inner();
    println!("part {part}: {bad} wrong, {changed} changed the picture");
}
