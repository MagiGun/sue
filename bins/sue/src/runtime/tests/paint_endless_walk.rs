//! Long sessions of anything on an endless canvas: strokes, zooms, lines
//! in the hand, layers, Undo and Redo in any order. At each step of the
//! history the document is what it was when that step was made, the
//! picture shows what it showed in the same view, and nothing on it is
//! older than the document. A project saved and opened again is the same.
//! By hand: `SUE_SECONDS=60 cargo test -p sue --lib endless_sessions --
//! --ignored --nocapture`; `SUE_SEED=17` repeats one session, and with
//! `SUE_TALK` it says what it does.

use std::collections::HashMap;

use egui::{Event, Pos2, Rect, vec2};

use super::p87_walk::{Dice, Look, apart, look};
use super::paint_endless::{Eye, Sight, lines};
use super::*;
use crate::engine::HistoryKey;

const TOOLS: &[&str] = &[
    "subtool.pen.G-pen",
    "subtool.pen.G-pen",
    "subtool.brush.Gouache",
    "subtool.pencil.Pencil",
    "subtool.brush.Flat_watercolor_brush",
    "subtool.decoration.Leaves",
    "subtool.airbrush.Soft",
    "subtool.airbrush.Spray",
    "subtool.eraser.Hard",
    "subtool.eraser.Hard",
    "subtool.eraser.Vector",
    "subtool.correct_line.Adjust_line_width",
    "subtool.correct_line.Redraw_vector_line_width",
    "subtool.correct_line.Control_point",
    "subtool.correct_line.Pinch_vector_line",
    "subtool.correct_line.Simplify_vector_line",
    "subtool.correct_line.Connect_vector_lines",
    "subtool.correct_line.Redraw_vector_line",
    "subtool.figure.Rectangle",
    "subtool.figure.Filled_Ellipse",
    "subtool.figure.Lasso_fill",
];

const VIEWS: &[&str] = &[
    "view.fit",
    "view.flip_h",
    "view.flip_v",
    "view.rotate_right",
    "view.rotate_reset",
    "view.reset_display",
    "view.actual",
];

const LAYERS: &[&str] = &[
    "layer.new",
    "layer.new.vector",
    "layer.rasterize",
    "layer.duplicate",
    "layer.delete",
    "layer.select_above",
    "layer.select_below",
    "layer.order.up",
    "layer.order.down",
    "layer.toggle.clip",
    "layer.toggle.visible",
    "layer.toggle.lock",
    "color.swap",
    "brush.bigger",
    "brush.smaller",
];

const HELD: &[&str] = &[
    "edit.clear",
    "edit.copy",
    "edit.cut",
    "edit.paste",
    "edit.paste",
    "select.all",
    "select.none",
];

type Step = (HistoryKey, sue_core::NodeId);

struct Session {
    eye: Eye,
    dice: Dice,
    log: Vec<String>,
    seen: HashMap<Step, Look>,
    /// What showed at a step, for each view since the last change of it.
    shown: HashMap<Step, Sight>,
    again: usize,
    /// The longest it took to rest, and after what.
    longest: (Duration, String),
}

impl Session {
    /// Keeps what is done, and says it with `SUE_TALK`.
    fn note(&mut self, what: String) {
        if std::env::var_os("SUE_TALK").is_some() {
            println!("  {what}");
        }
        self.log.push(what);
    }

    fn rest(&mut self) -> Sight {
        let began = Instant::now();
        let sight = self.eye.rest();
        if began.elapsed() > self.longest.0 {
            let from = self.log.len().saturating_sub(5);
            self.longest = (began.elapsed(), self.log[from..].join(" | "));
        }
        sight
    }

    fn at(&mut self) -> Pos2 {
        let area = self.eye.area.shrink(30.0);
        let [x, y] = [area.width(), area.height()].map(|side| self.dice.up_to(side as usize));
        area.min + vec2(x as f32, y as f32)
    }

    fn step(&mut self, event: Event) {
        self.eye.driver.step(vec![event]);
    }

    fn drag(&mut self, points: &[Pos2]) {
        self.step(Event::PointerMoved(points[0]));
        self.step(Eye::press(points[0], true));
        for at in &points[1..] {
            self.step(Event::PointerMoved(*at));
        }
        self.step(Eye::press(points[points.len() - 1], false));
    }

    /// Draws through `points` while the view zooms, sometimes in and out
    /// again, and rarely gives it up.
    fn zoomed(&mut self, points: &[Pos2]) -> bool {
        let times = [0.5, 0.9, 1.1, 1.4, 2.0][self.dice.up_to(5)];
        let (turn, up) = (self.dice.up_to(20), self.dice.up_to(6) == 0);
        self.note(format!("while zooming {times} {turn} {up}"));
        self.step(Event::PointerMoved(points[0]));
        self.step(Eye::press(points[0], true));
        for (at, pos) in points[1..].iter().enumerate() {
            let times = if at < turn { times } else { 1.0 / times };
            let events = vec![Event::PointerMoved(*pos), Event::Zoom(times)];
            self.eye.driver.step(events);
        }
        if up {
            self.eye.driver.command("edit.undo");
        }
        self.step(Eye::press(points[points.len() - 1], false));
        true
    }

    fn command(&mut self, name: &str) {
        self.note(name.to_owned());
        self.eye.driver.command(name);
        self.eye.driver.settle(1);
    }

    /// Where the lines in the hand can be taken hold of.
    fn handles(&self) -> Vec<Pos2> {
        let marks: Vec<Pos2> = sue_paint::shown_buttons(&self.eye.driver.ctx)
            .into_iter()
            .filter(|(name, _)| name.starts_with("mark.endless."))
            .map(|(_, area)| area.center())
            .collect();
        let around = Rect::from_points(&marks);
        let inside = (marks.len() > 4).then(|| around.center());
        (marks.into_iter().chain(inside))
            .filter(|at| self.eye.area.contains(*at))
            .collect()
    }

    /// Does something; `true` when it changed the view.
    fn did(&mut self) -> bool {
        let pick = |dice: &mut Dice, from: &[&'static str]| from[dice.up_to(from.len())];
        match self.dice.up_to(24) {
            0..=5 => {
                let tool = pick(&mut self.dice, TOOLS);
                self.command(tool);
                let (from, to, by) = (self.at(), self.at(), self.at());
                self.note(format!("stroke {from:?} {by:?} {to:?}"));
                let curve = (0..=16).map(|step| {
                    let t = step as f32 / 16.0;
                    from.lerp(by, t).lerp(by.lerp(to, t), t)
                });
                if self.dice.up_to(3) == 0 {
                    return self.zoomed(&curve.collect::<Vec<_>>());
                }
                self.drag(&curve.collect::<Vec<_>>());
            }
            6..=8 => {
                let at = self.at();
                let steps = [1, 2, 3, 5, 24][self.dice.up_to(5)];
                let times = [0.5, 0.8, 1.3, 2.0, 2.0][self.dice.up_to(5)];
                self.note(format!("zoom {times} {steps} times {at:?}"));
                self.eye.zoom(at, times, steps);
                return true;
            }
            9 => {
                let view = pick(&mut self.dice, VIEWS);
                self.command(view);
                return true;
            }
            10..=14 => {
                self.command("subtool.operation.Object");
                if self.handles().is_empty() || self.dice.up_to(3) == 0 {
                    let (at, wide) = (self.at(), 20.0 + self.dice.up_to(200) as f32);
                    if self.dice.up_to(2) == 0 {
                        self.note(format!("click {at:?}"));
                        self.drag(&[at, at]);
                    } else {
                        self.note(format!("loop {at:?} {wide}"));
                        // Beside the canvas it would take hold of a palette.
                        let area = self.eye.area.shrink(4.0);
                        let round = (0..=24).map(|step| {
                            let (sin, cos) = (step as f32 * 0.26).sin_cos();
                            area.clamp(at + vec2(cos, sin) * wide)
                        });
                        self.drag(&round.collect::<Vec<_>>());
                    }
                    if self.dice.up_to(3) > 0 {
                        self.rest();
                    }
                }
                let handles = self.handles();
                if !handles.is_empty() {
                    let from = handles[self.dice.up_to(handles.len())];
                    let to = self.at();
                    self.note(format!("hold {from:?} to {to:?}"));
                    let way = (0..=6).map(|step| from.lerp(to, step as f32 / 6.0));
                    self.drag(&way.collect::<Vec<_>>());
                }
            }
            15..=17 => {
                let held = pick(&mut self.dice, HELD);
                self.command(held);
            }
            18..=19 => {
                let layer = pick(&mut self.dice, LAYERS);
                self.command(layer);
            }
            20..=22 => {
                for _ in 0..=self.dice.up_to(4) {
                    self.command("edit.undo");
                }
            }
            _ => {
                for _ in 0..=self.dice.up_to(4) {
                    self.command("edit.redo");
                }
            }
        }
        // Mostly the next thing is not done at once.
        false
    }

    fn step_now(&self) -> Step {
        let engine = &self.eye.driver.runtime.engine;
        (engine.history_key.clone(), engine.history.cursor())
    }

    /// The document and the picture against what they were at this step.
    fn same(&mut self) -> Result<(), String> {
        let sight = self.rest();
        let at = self.step_now();
        let now = look(&self.eye.driver.runtime);
        if let Some(was) = self.seen.get(&at) {
            self.again += 1;
            if let Some(apart) = apart(&self.eye.driver.runtime, &now, was) {
                return Err(apart);
            }
        }
        self.seen.insert(at.clone(), now);
        if let Some(was) = self.shown.get(&at) {
            let (worst, many) = sight.unlike(was, 1);
            if many > 0 {
                was.shot("walk-then");
                sight.shot("walk-now");
                return Err(format!("{many} pixels are others, {worst} at most"));
            }
        }
        self.shown.insert(at, sight);
        Ok(())
    }

    /// The picture against one that is painted anew: all tiles are when a
    /// layer comes back.
    fn fresh(&mut self) -> Result<(), String> {
        let sight = self.rest();
        let from = self.step_now();
        self.command("layer.toggle.visible");
        self.rest();
        if self.step_now() != from {
            self.command("edit.undo");
        }
        let anew = self.rest();
        let (worst, many) = anew.unlike(&sight, 1);
        if many == 0 {
            return Ok(());
        }
        sight.shot("walk-was");
        anew.shot("walk-anew");
        Err(format!("{many} pixels were old, {worst} at most"))
    }
}

fn session(seed: u64, long: usize) -> Result<[usize; 3], String> {
    let eye = Eye::new(&format!("endless-walk-{seed}"));
    // Some on a computer that takes long for each edit: what comes next
    // comes before it is there, or finds the window about it.
    let least = [0, 0, 5, 30, 200, 700][seed as usize % 6];
    sue_paint::drag_edits_out((least > 0).then(|| Duration::from_millis(least)));
    if least > 0 {
        sue_paint::wait_for_edits(sue_paint::Patience::Moment);
    }
    let mut session = Session {
        eye,
        dice: Dice(seed),
        log: Vec::new(),
        seen: HashMap::new(),
        shown: HashMap::new(),
        again: 0,
        longest: (Duration::ZERO, String::new()),
    };
    let told = |session: &Session, wrong: String| {
        let from = session.log.len().saturating_sub(14);
        format!("{wrong}\n    after {}", session.log[from..].join(" | "))
    };
    for _ in 0..long {
        if session.did() {
            session.shown.clear();
        }
        if session.dice.up_to(3) == 0 {
            // The next thing comes before this one is done.
            continue;
        }
        session.same().map_err(|wrong| told(&session, wrong))?;
        if session.dice.up_to(3) == 0 {
            session.fresh().map_err(|wrong| told(&session, wrong))?;
        }
    }
    let made = [session.log.len(), session.seen.len(), session.again];
    let (longest, after) = &session.longest;
    println!("seed {seed}, {least} ms an edit, rested in {longest:.1?} after {after}");
    // What is in the document is what a project keeps, and shows the same.
    session.command("select.none");
    session.command("view.reset_display");
    session.command("view.fit");
    let sight = session.eye.rest();
    let driver = &mut session.eye.driver;
    std::fs::create_dir_all(&driver.root).unwrap();
    let path = driver.root.join("walk.sue");
    let saved = driver.runtime.save_project_to(&path);
    let (then, drawn) = (
        look(&driver.runtime),
        lines(&driver.runtime.engine.world.arena),
    );
    saved.map_err(|error| told(&session, format!("not saved: {error}")))?;
    let bytes = std::fs::read(&path).unwrap();
    let mut again = Eye::keeping(&format!("endless-walk-again-{seed}"));
    let opened = again.driver.runtime.open_project(&path, &bytes);
    opened.map_err(|error| told(&session, format!("not opened: {error}")))?;
    if let Some(apart) = apart(&again.driver.runtime, &look(&again.driver.runtime), &then) {
        return Err(told(&session, format!("saved and opened: {apart}")));
    }
    again.driver.settle(8);
    // The driver's own canvas was saved too, and is in front.
    again.driver.click_text("Endless Canvas");
    again.driver.command("view.reset_display");
    again.driver.command("view.fit");
    let opened = again.rest();
    // Far off, a line of a brush is made of what was seen of it from
    // nearer by, or painted so small when there is no such thing any more:
    // not to the last bit the same.
    let (worst, many) = opened.unlike(&sight, 32);
    if many > 0 {
        sight.shot("walk-saved");
        opened.shot("walk-opened");
        let wrong = format!(
            "opened, {many} pixels are others, {worst} at most, {} lines",
            drawn.len()
        );
        return Err(told(&session, wrong));
    }
    let _ = std::fs::remove_dir_all(&session.eye.driver.root);
    Ok(made)
}

#[test]
fn a_short_session_on_an_endless_canvas_is_exact() {
    for seed in [3, 12] {
        if let Err(wrong) = session(seed, 14) {
            panic!("seed {seed}: {wrong}");
        }
    }
}

#[test]
#[ignore = "as long as it is given; run by hand"]
fn endless_sessions_undo_redo_and_show_what_is_there() {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let from = number("SUE_FROM").unwrap_or(0);
    let seeds: Vec<u64> = match number("SUE_SEED") {
        Some(seed) => vec![seed],
        None => (from..from + 10_000).collect(),
    };
    let long = Duration::from_secs(number("SUE_SECONDS").unwrap_or(60));
    let began = Instant::now();
    let (mut good, mut bad, mut sums) = (0, 0, [0; 3]);
    for seed in seeds {
        if began.elapsed() > long {
            break;
        }
        match std::panic::catch_unwind(|| session(seed, 40)) {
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
        "{bad} wrong, {good} good sessions, {done} things done, \
         {states} states, {again} seen again"
    );
}
