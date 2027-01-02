//! Frames and balloons on a page too large to draw again within a frame:
//! every edit is worked out beside the interface, lands as one step, and
//! undoes and redoes exactly. The benchmark says what the window waits
//! for on a page of 20,000 by 20,000 pixels.

use super::boundaries::nearest;
use super::*;
use egui::{Event, Key, Modifiers, PointerButton};
use std::hash::{DefaultHasher, Hash, Hasher};
use sue_core::EntityId;
use sue_paint::{Patience, doc, manga};

/// Every thing in the arena with its properties and its pixels.
fn state(driver: &PaintDriver) -> Vec<(EntityId, u64)> {
    let arena = &driver.runtime.engine.world.arena;
    let mut all: Vec<_> = arena
        .iter()
        .map(|(_, entity)| {
            let mut sum = DefaultHasher::new();
            format!("{:?}", entity.properties()).hash(&mut sum);
            if let Some(pixels) = doc::raster(arena, entity.id()) {
                pixels.bytes().hash(&mut sum);
                pixels.fine().hash(&mut sum);
            }
            (entity.id(), sum.finish())
        })
        .collect();
    all.sort_unstable();
    all
}

/// Frames as a window draws them, and the longest of them.
struct Watch<'a> {
    driver: &'a mut PaintDriver,
    /// At the pace of a hand.
    paced: bool,
    longest: Duration,
}

impl Watch<'_> {
    fn step(&mut self, events: Vec<Event>) {
        let from = Instant::now();
        self.driver.step(events);
        let took = from.elapsed();
        self.longest = self.longest.max(took);
        // A hand's pace.
        if self.paced {
            std::thread::sleep(Duration::from_millis(16).saturating_sub(took));
        }
    }

    fn depth(&self) -> usize {
        self.driver.runtime.engine.history.depth()
    }

    /// The frames that follow by themselves.
    fn rest(&mut self) {
        for _ in 0..if self.paced { 60 } else { 8 } {
            self.step(Vec::new());
        }
    }

    /// Frames until the page has `steps` steps.
    #[track_caller]
    fn until(&mut self, steps: usize) {
        let from = Instant::now();
        while self.depth() != steps {
            assert!(
                from.elapsed() < Duration::from_secs(120),
                "{} steps, not {steps}: {:?}",
                self.depth(),
                self.driver.texts
            );
            self.step(Vec::new());
            std::thread::sleep(Duration::from_millis(4));
        }
        self.rest();
        assert_eq!(self.depth(), steps, "one step and no more");
    }

    /// A drag from `a` to `b` that makes one step; whether the pen was
    /// let go before that step was worked out.
    fn drag(&mut self, a: Pos2, b: Pos2) -> bool {
        let edge = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let steps = self.depth();
        self.step(vec![Event::PointerMoved(a)]);
        self.step(vec![edge(a, true)]);
        for part in 1..=10 {
            self.step(vec![Event::PointerMoved(a.lerp(b, part as f32 / 10.0))]);
        }
        self.step(vec![edge(b, false)]);
        let free = self.depth() == steps;
        self.until(steps + 1);
        free
    }
}

/// What one edit did: its name, whether it left the interface free, its
/// longest frame, and the longest of undo and redo.
struct Edited(&'static str, bool, Duration, Duration);

/// A frame cut with what is in it, a border moved together with its
/// neighbor, and a balloon moved with its words, on a page of `side`.
/// With `exactly` the whole page is compared after every undo and redo.
fn edits(name: &str, side: [u32; 2], exactly: bool) -> Vec<Edited> {
    let (runtime, root) = runtime(name);
    last_canvas(&root, side[0], side[1]);
    let mut driver = PaintDriver::with(runtime, root);
    sue_paint::wait_for_edits(Patience::NextStep);
    test_gutters(&mut driver, 12, 37);
    driver.command("view.fit");
    driver.command("layer.new.frame");
    driver.settle(4);
    let steps = driver.runtime.engine.history.depth();
    driver.click_text("OK");
    let mut watch = Watch {
        driver: &mut driver,
        paced: !exactly,
        longest: Duration::ZERO,
    };
    watch.until(steps + 1);
    let mut done = Vec::new();
    let mut edit = |driver: &mut PaintDriver, name, a: Pos2, b: Pos2| {
        let compare = |driver: &PaintDriver| if exactly { state(driver) } else { Vec::new() };
        let before = compare(driver);
        let mut watch = Watch {
            driver,
            paced: !exactly,
            longest: Duration::ZERO,
        };
        let free = watch.drag(a, b);
        let edit = std::mem::take(&mut watch.longest);
        let after = compare(watch.driver);
        assert!(!exactly || after != before, "{name} changes the page");
        for (command, expected) in [
            ("edit.undo", &before),
            ("edit.redo", &after),
            ("edit.undo", &before),
            ("edit.redo", &after),
        ] {
            let from = Instant::now();
            watch.driver.command(command);
            watch.longest = watch.longest.max(from.elapsed());
            watch.rest();
            assert!(compare(watch.driver) == *expected, "{command} of {name}");
        }
        done.push(Edited(name, free, edit, watch.longest));
    };
    let middle = paint_middle(&driver.runtime);
    driver.command("subtool.frame_border.Divide_Frame_Folder");
    driver.settle(4);
    let down = vec2(0.0, 60.0);
    edit(&mut driver, "frame cut", middle - down, middle + down);
    assert_eq!(frame_panels(&driver).unwrap().1.len(), 2);
    driver.step(vec![key(Key::O, Modifiers::NONE)]);
    press_at(
        &mut driver,
        middle - vec2(100.0, 0.0),
        PointerButton::Primary,
    );
    let border = nearest(&driver, "mark.frame-edge-", middle);
    let by = vec2(40.0, 11.0);
    edit(&mut driver, "border move", border, border + by);
    // A balloon, its words in it, and both carried off.
    driver.command("tool.pick.balloon");
    driver.settle(4);
    let radius = vec2(100.0, 65.0);
    edit(&mut driver, "balloon", middle - radius, middle + radius);
    driver.command("tool.pick.text");
    driver.settle(4);
    let steps = driver.runtime.engine.history.depth();
    press_at(&mut driver, middle, PointerButton::Primary);
    let mut watch = Watch {
        driver: &mut driver,
        paced: !exactly,
        longest: Duration::ZERO,
    };
    watch.step(vec![Event::Text("Hi".to_owned())]);
    watch.step(vec![key(Key::Enter, Modifiers::COMMAND)]);
    watch.until(steps + 1);
    let typed = watch.longest;
    let class = |driver: &PaintDriver, class: &str| {
        let arena = &driver.runtime.engine.world.arena;
        let mut all = arena.iter().map(|(_, entity)| entity);
        let found = all.find(|entity| entity.class() == class);
        found.unwrap_or_else(|| panic!("a {class}")).clone()
    };
    let at = |driver: &PaintDriver| {
        let words = class(driver, doc::TEXT);
        ["text.x", "text.y"].map(|key| words.property(key).and_then(|v| v.as_f64()).unwrap())
    };
    let was = at(&driver);
    driver.command("tool.operation");
    driver.settle(4);
    let body = middle - vec2(70.0, 0.0);
    edit(&mut driver, "balloon move", body, body + vec2(32.0, 14.0));
    let [x, y] = at(&driver);
    assert!(x > was[0] && y > was[1], "the words went along");
    assert!(
        class(&driver, manga::BALLOON)
            .property(manga::SHAPES)
            .is_some()
    );
    done.push(Edited("words", true, typed, Duration::ZERO));
    done
}

#[test]
fn edits_of_a_large_page_leave_the_interface_free_and_undo_exactly() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for Edited(name, free, ..) in edits("comic-large", [5_200, 4_600], true) {
        assert!(free, "{name} is worked out beside the interface");
    }
}

/// `SUE_SIDE` is another width and height.
#[test]
#[ignore = "a benchmark: prints the interface's longest frames"]
fn huge_page_frames_benchmark() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let side = std::env::var("SUE_SIDE").ok();
    let side = side.and_then(|side| side.parse().ok()).unwrap_or(20_000);
    sue_platform::serve_interface_first();
    for Edited(name, free, edit, undo) in edits("comic-huge", [side; 2], false) {
        println!(
            "{side} x {side}, {name}: longest frame {:.0} ms, of undo and redo {:.0} ms{}",
            edit.as_secs_f64() * 1000.0,
            undo.as_secs_f64() * 1000.0,
            if free { "" } else { ", at once" }
        );
    }
}
