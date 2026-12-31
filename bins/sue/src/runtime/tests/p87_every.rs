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

/// The commands and scenes this run is to try, and which part it is.
fn asked_for() -> (usize, Vec<&'static str>, Vec<String>) {
    let part = std::env::var("SUE_PART").unwrap_or_else(|_| "0/1".to_owned());
    let (part, parts) = part.split_once('/').expect("part/parts");
    let (part, parts): (usize, usize) = (part.parse().unwrap(), parts.parse().unwrap());
    let commands: Vec<&str> = sue_paint::registry()
        .iter()
        .filter(|command| !command.is_family())
        .filter(|command| !matches!(command.group, "file" | "help"))
        .map(|command| command.name)
        .filter(|name| !OUTSIDE.iter().any(|out| name.starts_with(out)))
        .filter(|name| !std::env::var("SUE_COMMAND").is_ok_and(|one| one != *name))
        .collect();
    let only = std::env::var("SUE_SCENE").unwrap_or_else(|_| SCENES.join(" "));
    let scenes = only.split_whitespace().map(str::to_owned).collect();
    let commands = commands.into_iter().skip(part).step_by(parts).collect();
    (part, commands, scenes)
}

#[test]
#[ignore = "minutes; run by hand in parts"]
fn every_command_undoes_and_redoes() {
    let mut bad = 0;
    let changed = AtomicUsize::new(0);
    let (part, commands, scenes) = asked_for();
    for command in commands {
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

/// Frames until whatever is worked out beside the interface has landed.
fn landed(paint: &mut PaintDriver) {
    for _ in 0..40 {
        paint.step(Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // What takes longer still.
    paint.runtime.finish_edits();
    paint.settle(2);
}

/// The picture in words that are the same each time it is made: each layer
/// with what it has and a sum of its pixels, its timeline, how many steps
/// there are and what the screen says.
fn told(paint: &PaintDriver, of: EntityId) -> Vec<String> {
    use std::hash::{Hash, Hasher};
    let arena = &paint.runtime.engine.world.arena;
    let mut ids = vec![of];
    for layer in picture::layers(arena, of) {
        ids.push(layer);
        ids.extend(sue_paint::doc::mask_of(arena, layer));
    }
    // An id made while it was done is another each time.
    let random =
        |word: &str| word.len() == 36 && word.chars().all(|c| c == '-' || c.is_ascii_hexdigit());
    let named = |mut text: String| {
        for (index, id) in ids.iter().enumerate() {
            text = text.replace(&id.to_string(), &format!("#{index}"));
        }
        let words = text.split('"').filter(|word| !random(word));
        words.collect::<Vec<_>>().join("\"")
    };
    let mut out: Vec<String> = Vec::new();
    for id in &ids {
        let entity = arena.get_by_id(*id).unwrap();
        let mut sum = std::hash::DefaultHasher::new();
        if let Some(raster) = sue_paint::doc::raster(arena, *id) {
            raster.bytes().hash(&mut sum);
        }
        out.push(named(format!(
            "{:?} {:?} {:?} {:x}",
            entity.name(),
            entity.class(),
            entity.properties(),
            sum.finish()
        )));
    }
    let timeline = sue_paint::anim::timeline(arena, of);
    let tracks = timeline.map_or(0, |timeline| timeline.tracks.len());
    let depth = paint.runtime.engine.history.depth();
    out.push(format!("{tracks} tracks, {depth} steps"));
    let mut words: Vec<&str> = paint.texts.iter().map(|(text, _)| text.as_str()).collect();
    // Tips are numbered on and on.
    words.retain(|word| !word.starts_with("Tip "));
    words.sort_unstable();
    words.dedup();
    out.push(words.join(" | "));
    out
}

/// What `command` leaves, done at once or worked out beside the interface:
/// right after it, after Enter, and with a layer made on what is current.
fn left(command: &str, scene: &str, beside: bool) -> Option<(bool, Vec<String>, Vec<String>)> {
    sue_paint::drag_edits_out(None);
    let mut paint = PaintDriver::new(&format!("beside-{command}-{scene}"));
    paint.settle(3);
    set(&mut paint, scene);
    let of = focus(&paint)?;
    if beside {
        sue_paint::wait_for_edits(sue_paint::Patience::Moment);
        sue_paint::drag_edits_out(Some(std::time::Duration::from_millis(15)));
    }
    paint.command(command);
    landed(&mut paint);
    let first = told(&paint, of);
    let preview = paint.runtime.applets.holds_preview();
    let mut out = Vec::new();
    key(&mut paint, Key::Enter);
    landed(&mut paint);
    out.extend(told(&paint, of));
    key(&mut paint, Key::Escape);
    key(&mut paint, Key::Escape);
    paint.command("layer.new");
    landed(&mut paint);
    out.extend(told(&paint, of));
    sue_paint::drag_edits_out(None);
    Some((preview, first, out))
}

/// Whatever is worked out beside the interface leaves what it would at
/// once, with all that follows it.
#[test]
#[ignore = "minutes; run by hand in parts"]
fn every_command_leaves_the_same_beside_as_at_once() {
    let mut bad = 0;
    let (part, commands, scenes) = asked_for();
    for command in commands {
        for scene in &scenes {
            let left = |beside| std::panic::catch_unwind(|| left(command, scene, beside));
            let (once, beside) = (left(false), left(true));
            let (Ok(once), Ok(beside)) = (once, beside) else {
                println!("WRONG {scene}: {command}: a crash");
                bad += 1;
                continue;
            };
            let (once, beside) = (once.unwrap_or_default(), beside.unwrap_or_default());
            // A filter's preview comes when it comes: while one side still
            // waits for it, neither side's pixels and steps count.
            let preview = once.0 || beside.0;
            let all = |(_, mut first, after): (bool, Vec<String>, Vec<String>)| {
                if preview {
                    first.drain(..first.len().saturating_sub(1));
                }
                first.extend(after);
                first
            };
            let (once, beside) = (all(once), all(beside));
            if once != beside {
                bad += 1;
                let apart = once.iter().zip(&beside).find(|(a, b)| a != b);
                let (a, b) = apart.map_or((String::new(), String::new()), |(a, b)| {
                    let from = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count();
                    let from = from.saturating_sub(40);
                    let piece = |text: &str| text.chars().skip(from).take(240).collect();
                    (piece(a), piece(b))
                });
                println!("WRONG {scene}: {command}:\n  once   {a}\n  beside {b}");
            }
        }
    }
    println!("part {part}: {bad} wrong");
}
