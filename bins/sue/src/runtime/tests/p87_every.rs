//! Every command on every kind of layer, and with a transform box open:
//! undone all the way the picture is the blank one again, redone all the
//! way it is what the command left. By hand, in parts, of one scene or
//! all: `SUE_SCENE=vector SUE_PART=0/8 cargo test -p sue --lib
//! every_command -- --ignored --nocapture`.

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
    for _ in 0..12 {
        paint.command(command);
        paint.settle(1);
    }
    paint.settle(2);
}

/// What is on the canvas when a command is tried.
const SCENES: &[&str] = &[
    "raster",
    "box",
    "vector",
    "text",
    "balloon",
    "mask",
    "folder",
    "frame",
    "ruler",
    "correction",
    "gradient",
    "animation",
    "figure",
    "pages",
];

fn stroke(paint: &mut PaintDriver) {
    let (a, b) = (pos2(620.0, 400.0), pos2(760.0, 460.0));
    paint.drag(a, b, PointerButton::Primary);
    paint.settle(4);
}

fn asked(paint: &mut PaintDriver, command: &str) {
    paint.command(command);
    paint.settle(4);
    key(paint, Key::Enter);
}

/// Puts `scene` on a canvas that has a stroke.
fn set(paint: &mut PaintDriver, scene: &str) {
    if scene == "animation" {
        paint.new_timeline();
    }
    if scene == "vector" {
        paint.command("layer.new.vector");
        paint.settle(3);
    }
    stroke(paint);
    match scene {
        "raster" => paint.command("select.all"),
        "box" => {
            paint.command("edit.transform.scale");
            paint.settle(3);
            let from = pos2(662.0, 418.0);
            paint.drag(from, from + vec2(40.0, 60.0), PointerButton::Primary);
        }
        "text" => {
            paint.command("tool.text");
            paint.settle(3);
            let at = pos2(640.0, 520.0);
            paint.drag(at, at, PointerButton::Primary);
            paint.step(vec![Event::Text("Sue".into())]);
            paint.settle(3);
            key(paint, Key::Escape);
        }
        "balloon" => asked(paint, "layer.new.balloon"),
        "mask" => {
            paint.command("tool.selection");
            paint.settle(2);
            paint.drag(
                pos2(640.0, 380.0),
                pos2(720.0, 480.0),
                PointerButton::Primary,
            );
            paint.command("layer.mask.outside");
        }
        "folder" => paint.command("layer.folder_insert"),
        "frame" => asked(paint, "layer.new.frame"),
        "ruler" => asked(paint, "layer.ruler.perspective"),
        "correction" => asked(paint, "layer.correction.invert"),
        "gradient" => asked(paint, "layer.new.gradient"),
        "figure" => asked(paint, "layer.new.figure"),
        "pages" => paint.command("story.add"),
        _ => {}
    }
    paint.settle(4);
}

/// What went wrong with `command`, if anything did.
fn tried(command: &str, scene: &str, changed: &AtomicUsize) -> Option<String> {
    let mut paint = PaintDriver::new(&format!("every-{command}-{scene}"));
    paint.settle(3);
    let first = focus(&paint)?;
    let blank = look(&paint, first);
    set(&mut paint, scene);
    let of = focus(&paint)?;
    let before = look(&paint, of);
    paint.command(command);
    paint.settle(4);
    key(&mut paint, Key::Enter);
    paint.settle(4);
    key(&mut paint, Key::Escape);
    key(&mut paint, Key::Escape);
    paint.settle(4);
    if focus(&paint) != Some(of) {
        // Another canvas came to the front, with a history of its own.
        return None;
    }
    let done = look(&paint, of);
    if done != before {
        changed.fetch_add(1, Ordering::Relaxed);
    }
    all_the_way(&mut paint, "edit.undo");
    let said = |paint: &PaintDriver| {
        let message = paint.runtime.shell.message();
        message.map_or_else(String::new, |(text, _)| text.to_owned())
    };
    if look(&paint, first) != blank {
        let said = said(&paint);
        return Some(format!("undo leaves something ({said})"));
    }
    all_the_way(&mut paint, "edit.redo");
    if look(&paint, of) != done {
        let said = said(&paint);
        return Some(format!("redo gives something else ({said})"));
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
    let only = std::env::var("SUE_SCENE").unwrap_or_else(|_| SCENES.join(" "));
    let scenes: Vec<&str> = only.split_whitespace().collect();
    let mut bad = 0;
    let changed = AtomicUsize::new(0);
    for command in commands.into_iter().skip(part).step_by(parts) {
        for scene in &scenes {
            let tried = std::panic::catch_unwind(|| tried(command, scene, &changed));
            let wrong = match tried {
                Ok(wrong) => wrong,
                Err(_) => Some("a crash".to_owned()),
            };
            if let Some(wrong) = wrong {
                println!("WRONG {scene}: {command}: {wrong}");
                bad += 1;
            }
        }
    }
    let changed = changed.into_inner();
    println!("part {part}: {bad} wrong, {changed} changed the picture");
}
