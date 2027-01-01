//! Long sessions of anything: strokes with every tool, commands, Undo and
//! Redo in any order. At each step of the history the document is what it
//! was when that step was made, bit by bit, and a project saved and opened
//! again is the same. By hand, in parts:
//! `SUE_PART=0/8 SUE_SECONDS=60 cargo test -p sue --lib long_sessions --
//! --ignored --nocapture`; `SUE_SEED=17` repeats one session, and with
//! `SUE_TALK` it says what it does. With
//! `SUE_SLOW=1` every edit is worked out beside the interface and takes up
//! to 0.7 s, as on a slow computer with a huge canvas, and what is done
//! next does not wait for it to end. `SUE_CORES=2` runs them as on a
//! computer with two cores.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;
use egui::{Event, Key, Modifiers, PointerButton, pos2};
use sue_core::EntityId;

use crate::engine::HistoryKey;

/// What reaches outside Sue, waits for the network or changes the program
/// and not the document.
const OUTSIDE: &[&str] = &[
    "edit.undo",
    "edit.redo",
    "edit.clear_history",
    "figure.hand_scanner",
    "layer.new.figure",
    "anim.export",
    "anim.play",
    "anim.render",
    "story.export",
    "story.import",
    "story.preview",
];

const TOOLS: &[&str] = &[
    "tool.pen",
    "tool.pen",
    "tool.eraser",
    "tool.blend",
    "tool.fill",
    "tool.selection",
    "tool.auto_select",
    "tool.move_layer",
    "tool.operation",
    "tool.correct_line",
    "tool.next_sub",
    "tool.next",
    "subtool.pen.Pixel_pen",
    "subtool.pen.Dither_pen",
    "subtool.pen.Shade_pen",
    "subtool.figure.Pixel_ellipse",
    "subtool.fill.Dither_fill",
    "subtool.gradient.Dither_Gradient",
    "view.tiled_both",
];

pub(super) struct Dice(pub u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn up_to(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    fn at(&mut self) -> egui::Pos2 {
        pos2(
            430.0 + self.up_to(560) as f32,
            200.0 + self.up_to(420) as f32,
        )
    }
}

/// Every entity as it would be saved, by the hash of its bytes.
pub(super) type Look = BTreeMap<EntityId, u64>;

pub(super) fn look(runtime: &Runtime) -> Look {
    let items = runtime.engine.world.arena.iter();
    items
        .map(|(_, item)| {
            let mut out = sue_core::codec::Writer::new();
            item.encode(&mut out);
            let mut hash = DefaultHasher::new();
            out.into_bytes().hash(&mut hash);
            (item.id(), hash.finish())
        })
        .collect()
}

/// What differs, in words.
pub(super) fn apart(runtime: &Runtime, now: &Look, then: &Look) -> Option<String> {
    let arena = &runtime.engine.world.arena;
    let mut said = Vec::new();
    for (id, hash) in now {
        let how = match then.get(id) {
            None => "new",
            Some(was) if was != hash => "changed",
            Some(_) => continue,
        };
        let class = arena
            .get_by_id(*id)
            .map(|item| format!("{:?}", item.class()));
        said.push(format!("{how} {}", class.unwrap_or_default()));
    }
    let gone = then.keys().filter(|id| !now.contains_key(id)).count();
    if gone > 0 {
        said.push(format!("{gone} gone"));
    }
    (!said.is_empty()).then(|| said.join(", "))
}

fn key(paint: &mut PaintDriver, key: Key) {
    paint.step(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    paint.settle(2);
}

fn press(pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

struct Session {
    paint: PaintDriver,
    dice: Dice,
    log: Vec<String>,
    seen: HashMap<(HistoryKey, sue_core::NodeId), Look>,
    /// How often a step was seen again, and how many different ones.
    again: usize,
}

/// Keeps what is done next, and says it with `SUE_TALK`.
fn note(log: &mut Vec<String>, what: String) {
    if std::env::var_os("SUE_TALK").is_some() {
        println!("  {what}");
    }
    log.push(what);
}

impl Session {
    fn did(&mut self, commands: &[&'static str]) {
        let paint = &mut self.paint;
        match self.dice.up_to(20) {
            0..=3 => {
                let (from, to) = (self.dice.at(), self.dice.at());
                note(&mut self.log, format!("drag {from:?} to {to:?}"));
                paint.drag(from, to, PointerButton::Primary);
            }
            4..=5 => {
                // One stroke or more, the next before the last has landed.
                let strokes = 1 + self.dice.up_to(3);
                note(&mut self.log, format!("scribble {strokes}"));
                for _ in 0..strokes {
                    let from = self.dice.at();
                    paint.step(vec![Event::PointerMoved(from), press(from, true)]);
                    let mut at = from;
                    for _ in 0..2 + self.dice.up_to(12) {
                        at = self.dice.at();
                        paint.step(vec![Event::PointerMoved(at)]);
                    }
                    paint.step(vec![press(at, false)]);
                }
            }
            6 => {
                let command = ["brush.bigger", "brush.smaller"][self.dice.up_to(2)];
                let times = 5 + self.dice.up_to(40);
                note(&mut self.log, format!("{command} {times}"));
                for _ in 0..times {
                    paint.command(command);
                }
            }
            7..=8 => {
                let tool = TOOLS[self.dice.up_to(TOOLS.len())];
                note(&mut self.log, tool.to_owned());
                paint.command(tool);
            }
            9..=11 => {
                let times = 1 + self.dice.up_to(4);
                note(&mut self.log, format!("undo {times}"));
                for _ in 0..times {
                    paint.command("edit.undo");
                    paint.settle(1);
                }
            }
            12..=13 => {
                let times = 1 + self.dice.up_to(4);
                note(&mut self.log, format!("redo {times}"));
                for _ in 0..times {
                    paint.command("edit.redo");
                    paint.settle(1);
                }
            }
            _ => {
                let command = commands[self.dice.up_to(commands.len())];
                note(&mut self.log, command.to_owned());
                paint.command(command);
                paint.settle(3);
                key(paint, Key::Enter);
                if self.dice.up_to(2) == 0 {
                    note(&mut self.log, "Esc".to_owned());
                    key(paint, Key::Escape);
                    key(paint, Key::Escape);
                }
            }
        }
        self.paint.settle(4);
    }

    /// Has the strokes on their way land: inside a selection they show in
    /// the layer itself, frame by frame, before their step is made.
    fn land(&mut self) {
        let mut was = look(&self.paint.runtime);
        let mut still = 0;
        // A brush as wide as the picture takes a second in a debug build.
        let enough = if std::env::var_os("SUE_SLOW").is_some() {
            15
        } else {
            5
        };
        while still < enough {
            // A wide brush lays its next part in this time.
            std::thread::sleep(Duration::from_millis(60));
            self.paint.settle(4);
            let now = look(&self.paint.runtime);
            still = if now == was { still + 1 } else { 0 };
            was = now;
        }
    }

    /// The document against what it was at this step of the history.
    fn same(&mut self) -> Result<(), String> {
        let engine = &self.paint.runtime.engine;
        let at = (engine.history_key.clone(), engine.history.cursor());
        let now = look(&self.paint.runtime);
        let was = self.seen.get(&at);
        self.again += usize::from(was.is_some());
        let apart = was.and_then(|was| apart(&self.paint.runtime, &now, was));
        match apart {
            Some(apart) => Err(format!("{apart} at {:?}", engine.history.undo_label())),
            None => {
                self.seen.insert(at, now);
                Ok(())
            }
        }
    }
}

fn session(seed: u64, commands: &[&'static str]) -> Result<[usize; 3], String> {
    let mut paint = PaintDriver::new(&format!("walk-{seed}"));
    paint.settle(3);
    let mut dice = Dice(seed);
    if std::env::var_os("SUE_SLOW").is_some() {
        sue_paint::wait_for_edits(sue_paint::Patience::Moment);
        let least = Duration::from_millis([0, 5, 30, 200, 700][dice.up_to(5)]);
        sue_paint::drag_edits_out(Some(least));
    }
    let mut session = Session {
        paint,
        dice,
        log: Vec::new(),
        seen: HashMap::new(),
        again: 0,
    };
    let told = |session: &Session, wrong: String| {
        let from = session.log.len().saturating_sub(12);
        format!("{wrong}\n    after {}", session.log[from..].join(" | "))
    };
    for _ in 0..30 {
        session.did(commands);
        let drew = |did: &String| did.starts_with("drag") || did.starts_with("scribble");
        if session.log.last().is_some_and(drew) {
            session.land();
        }
        // Only what is at rest is compared: an open box is its own.
        if session.paint.runtime.applets.holds_preview() {
            continue;
        }
        session.same().map_err(|wrong| told(&session, wrong))?;
    }
    session.paint.runtime.finish_edits();
    session.paint.settle(4);
    let made = [session.log.len(), session.seen.len(), session.again];
    let path = session.paint.root.join("walk.sue");
    std::fs::create_dir_all(&session.paint.root).unwrap();
    let saved = session.paint.runtime.save_project_to(&path);
    saved.map_err(|error| told(&session, format!("not saved: {error}")))?;
    let then = look(&session.paint.runtime);
    let bytes = std::fs::read(&path).unwrap();
    let (mut again, _) = runtime(&format!("walk-again-{seed}"));
    let opened = again.open_project(&path, &bytes);
    opened.map_err(|error| told(&session, format!("not opened: {error}")))?;
    if let Some(apart) = apart(&again, &look(&again), &then) {
        return Err(told(&session, format!("saved and opened: {apart}")));
    }
    let _ = std::fs::remove_dir_all(&session.paint.root);
    Ok(made)
}

#[test]
#[ignore = "as long as it is given; run by hand in parts"]
fn long_sessions_undo_redo_and_save() {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let part = std::env::var("SUE_PART").unwrap_or_else(|_| "0/1".to_owned());
    let (part, parts) = part.split_once('/').expect("part/parts");
    let (part, parts): (u64, u64) = (part.parse().unwrap(), parts.parse().unwrap());
    let from = number("SUE_FROM").unwrap_or(0);
    let commands: Vec<&'static str> = sue_paint::registry()
        .iter()
        .filter(|command| !command.is_family())
        .filter(|command| {
            matches!(
                command.group,
                "edit" | "layer" | "select" | "filter" | "canvas" | "anim" | "story"
            )
        })
        .map(|command| command.name)
        .filter(|name| !OUTSIDE.iter().any(|out| name.starts_with(out)))
        .collect();
    let seeds: Vec<u64> = match number("SUE_SEED") {
        Some(seed) => vec![seed],
        None => (0..10_000).map(|at| from + part + at * parts).collect(),
    };
    let long = Duration::from_secs(number("SUE_SECONDS").unwrap_or(60));
    let began = Instant::now();
    let (mut good, mut bad, mut sums) = (0, 0, [0; 3]);
    for seed in seeds {
        if began.elapsed() > long {
            break;
        }
        match std::panic::catch_unwind(|| session(seed, &commands)) {
            Ok(Ok(made)) => {
                good += 1;
                for (sum, made) in sums.iter_mut().zip(made) {
                    *sum += made;
                }
            }
            Ok(Err(wrong)) => {
                println!("WRONG seed {seed}: {wrong}");
                bad += 1;
            }
            Err(_) => {
                println!("WRONG seed {seed}: a crash");
                bad += 1;
            }
        }
    }
    let [done, states, again] = sums;
    println!(
        "part {part}: {bad} wrong, {good} good sessions, {done} things done, \
         {states} states, {again} seen again"
    );
}
