//! Every command on a huge painted canvas: which make the person wait.
//! By hand, in parts: `SUE_PART=0/4 SUE_CORES=2 cargo test -p sue
//! --release --lib what_waits -- --ignored --nocapture`.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton};
use sue_core::EntityId;

/// What reaches outside Sue, or is no edit of the drawing.
const OUTSIDE: &[&str] = &[
    "edit.undo",
    "edit.redo",
    "edit.clear_history",
    "figure.hand",
    "file.print",
    "file.quit",
    "help.",
    "tool.",
    "subtool.",
    "window.",
];

fn focus(paint: &PaintDriver) -> Option<EntityId> {
    let id = sue_wm::AppletId::new(sue_paint::ID).unwrap();
    paint.runtime.applets.get(&id)?.focus()
}

/// A canvas filled all over, with a line and a part of it selected.
fn painted(name: &str, side: u32) -> PaintDriver {
    let (runtime, root) = runtime(name);
    last_canvas(&root, side, side);
    let mut paint = PaintDriver::with(runtime, root);
    sue_paint::wait_for_edits(sue_paint::Patience::Moment);
    paint.command("view.fit");
    paint.command("edit.fill");
    paint.settle(20);
    paint.command("subtool.pen.G-pen");
    paint.settle(4);
    let middle = paint_middle(&paint.runtime);
    let by = egui::vec2(60.0, 40.0);
    paint.drag(middle - by, middle + by, PointerButton::Primary);
    paint.settle(10);
    paint.command("tool.selection");
    paint.settle(2);
    paint.drag(middle - by * 2.0, middle + by, PointerButton::Primary);
    paint.settle(20);
    paint
}

#[test]
#[ignore = "minutes; run by hand in parts"]
fn what_waits() {
    let read = |key: &str, or: &str| std::env::var(key).unwrap_or_else(|_| or.to_owned());
    let part = read("SUE_PART", "0/1");
    let (part, parts) = part.split_once('/').expect("part/parts");
    let (part, parts): (usize, usize) = (part.parse().unwrap(), parts.parse().unwrap());
    let side: u32 = read("SUE_SIDE", "10000").parse().unwrap();
    let least: f64 = read("SUE_LEAST", "60").parse().unwrap();
    let only = std::env::var("SUE_ONLY").ok();
    let commands: Vec<&str> = sue_paint::registry()
        .iter()
        .filter(|command| !command.is_family())
        .map(|command| command.name)
        .filter(|name| !OUTSIDE.iter().any(|out| name.starts_with(out)))
        .filter(|name| {
            only.as_ref()
                .is_none_or(|only| only.split(' ').any(|o| o == *name))
        })
        .collect();
    let press = |key: Key| {
        vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]
    };
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1000.0;
    let mut paint = painted(&format!("waits-{part}"), side);
    let mut of = focus(&paint);
    let mut tried = 0;
    for command in commands.into_iter().skip(part).step_by(parts) {
        let depth = |paint: &PaintDriver| paint.runtime.engine.history.depth();
        let steps = depth(&paint);
        let from = Instant::now();
        paint.command(command);
        let at_once = ms(from);
        let frames = |paint: &mut PaintDriver, events: Vec<Event>| {
            let mut longest = 0.0_f64;
            let mut events = Some(events);
            let mut each = Vec::new();
            for _ in 0..12 {
                let from = Instant::now();
                paint.step(events.take().unwrap_or_default());
                longest = longest.max(ms(from));
                each.push(ms(from).round());
                std::thread::sleep(Duration::from_millis(8));
            }
            if only.is_some() {
                println!("  frames: {each:?}");
            }
            longest
        };
        let after = frames(&mut paint, Vec::new());
        let entered = if paint.rect_of("OK").is_some() {
            frames(&mut paint, press(Key::Enter))
        } else {
            0.0
        };
        // Any key finds what is still being worked out done.
        let a_key = frames(&mut paint, press(Key::F20));
        frames(&mut paint, press(Key::Escape));
        frames(&mut paint, press(Key::Escape));
        tried += 1;
        if focus(&paint) != of {
            println!("{at_once:>7.0} {after:>7.0} {entered:>7.0} {a_key:>7.0}  {command} (other)");
            paint = painted(&format!("waits-{part}-{tried}"), side);
            of = focus(&paint);
            continue;
        }
        let mut undone = 0.0_f64;
        while depth(&paint) > steps {
            let from = Instant::now();
            paint.command("edit.undo");
            undone = undone.max(ms(from)).max(frames(&mut paint, Vec::new()));
        }
        // What was undone is not kept: a hundred of them fill the memory.
        paint.command("edit.clear_history");
        paint.settle(1);
        if [at_once, after, entered, a_key, undone]
            .iter()
            .any(|took| *took >= least)
        {
            println!(
                "{at_once:>7.0} {after:>7.0} {entered:>7.0} {a_key:>7.0} {undone:>7.0}  {command}"
            );
        }
    }
    println!("part {part}: {tried} tried");
}
