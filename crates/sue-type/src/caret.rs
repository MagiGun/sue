//! The caret's blink: it jumps to its new place at once and blinks only
//! while it rests.
//!
//! - **It blinks only at rest.** Each move (typing, Backspace and Delete,
//!   the arrows, Home and End, a click, text wrapping to a new line) starts
//!   the blink over, lit first. After [`BLINK_FOR`] seconds without a move
//!   it stays lit, so an idle editor draws nothing.
//!
//! Nothing asks for a frame unless the blink turns.

use egui::Rect;

/// How long the caret blinks after its last move (seconds); then it stays
/// lit.
pub const BLINK_FOR: f64 = 10.0;

/// How the caret blinks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaretMotion {
    /// How long the caret is lit, then dark, in a blink (seconds); `None`
    /// keeps it lit.
    pub blink: Option<(f64, f64)>,
}

impl CaretMotion {
    /// A caret that never blinks.
    pub const STILL: Self = Self { blink: None };

    /// The blink of egui's text cursor style (`motion.caret_blink_ms`).
    #[must_use]
    pub fn new(cursor: &egui::style::TextCursorStyle) -> Self {
        let blink =
            (cursor.blink && cursor.on_duration > 0.0 && cursor.off_duration > 0.0).then(|| {
                (
                    f64::from(cursor.on_duration),
                    f64::from(cursor.off_duration),
                )
            });
        Self { blink }
    }
}

/// What the editor knows about the caret in one frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Where the caret belongs, in content space.
    pub target: Rect,
    /// What puts it there: the caret and its document's revision. The
    /// blink starts over when this changes.
    pub cause: u64,
    /// The caret is drawn this frame (the editor has the keyboard).
    pub shown: bool,
    /// egui's clock, in seconds.
    pub now: f64,
}

/// How to draw the caret this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Where, in content space.
    pub bar: Rect,
    /// Drawn at all (`false` while the blink has it dark).
    pub lit: bool,
    /// The blink turns in this many seconds: draw a frame then. `None`:
    /// nothing changes until something moves it.
    pub wake: Option<f64>,
}

/// The caret's blink between frames.
#[derive(Clone, Debug, Default)]
pub struct CaretBlink {
    /// Whether the caret was drawn last frame.
    was_shown: bool,
    cause: u64,
    /// When the blink starts over: the last move.
    rested: f64,
}

impl CaretBlink {
    /// Advances to this frame; returns where and how to draw the caret.
    pub fn frame(&mut self, f: Frame, motion: CaretMotion) -> Look {
        let edited = f.cause != self.cause;
        self.cause = f.cause;
        if !(f.shown && is_finite(f.target) && f.now.is_finite()) {
            self.was_shown = false;
            return Look {
                bar: f.target,
                lit: false,
                wake: None,
            };
        }
        if !self.was_shown || edited {
            // Coming back or moved: lit, and the blink starts over.
            self.rested = f.now;
        }
        self.was_shown = true;
        let (lit, wake) = blink(f.now - self.rested, motion.blink);
        Look {
            bar: f.target,
            lit,
            wake,
        }
    }
}

/// Whether a resting caret is lit `since` seconds after its blink started
/// over (lit for `on`, dark for `off`, and again), and in how many seconds
/// that changes. After [`BLINK_FOR`] it stays lit.
#[must_use]
pub fn blink(since: f64, blink: Option<(f64, f64)>) -> (bool, Option<f64>) {
    let Some((on, off)) = blink else {
        return (true, None);
    };
    if !since.is_finite() || since >= BLINK_FOR {
        return (true, None);
    }
    let since = since.max(0.0);
    let phase = since % (on + off);
    let (lit, turn) = if phase < on {
        (true, on - phase)
    } else {
        (false, on + off - phase)
    };
    (lit, Some(turn.min(BLINK_FOR - since)))
}

fn is_finite(rect: Rect) -> bool {
    rect.min.x.is_finite()
        && rect.min.y.is_finite()
        && rect.max.x.is_finite()
        && rect.max.y.is_finite()
}

#[cfg(test)]
mod tests {
    use egui::pos2;

    use super::*;

    const DT: f64 = 1.0 / 60.0;
    const BLINKS: CaretMotion = CaretMotion {
        blink: Some((0.53, 0.53)),
    };

    fn bar(x: f32, y: f32) -> Rect {
        Rect::from_min_max(pos2(x, y), pos2(x + 1.0, y + 16.0))
    }

    /// A caret driven frame by frame, as the editor drives it.
    struct Rig {
        caret: CaretBlink,
        motion: CaretMotion,
        f: Frame,
    }

    impl Rig {
        fn new(at: Rect) -> Self {
            let f = Frame {
                target: at,
                cause: 1,
                shown: true,
                now: 100.0,
            };
            let mut rig = Self {
                caret: CaretBlink::default(),
                motion: BLINKS,
                f,
            };
            let first = rig.caret.frame(rig.f, rig.motion);
            assert_eq!((first.bar, first.lit), (at, true));
            rig
        }

        fn step(&mut self, dt: f64) -> Look {
            self.f.now += dt;
            self.caret.frame(self.f, self.motion)
        }

        fn move_to(&mut self, to: Rect) -> Look {
            self.f.target = to;
            self.f.cause += 1;
            self.step(DT)
        }

        fn rest(&mut self, secs: f64) -> Look {
            let mut look = self.step(DT);
            for _ in 1..(secs / DT).round() as usize {
                look = self.step(DT);
            }
            look
        }
    }

    #[test]
    fn a_move_lands_at_once() {
        let mut r = Rig::new(bar(0.0, 0.0));
        let look = r.move_to(bar(90.0, 20.0));
        assert_eq!((look.bar, look.lit), (bar(90.0, 20.0), true));
    }

    #[test]
    fn it_blinks_only_at_rest_and_starts_over_after_each_move() {
        assert_eq!(blink(0.0, BLINKS.blink), (true, Some(0.53)));
        assert!(!blink(0.6, BLINKS.blink).0);
        assert!(blink(1.1, BLINKS.blink).0);
        assert_eq!(blink(3.0, None), (true, None), "a solid caret never wakes");
        assert_eq!(
            blink(BLINK_FOR, BLINKS.blink),
            (true, None),
            "then it rests lit"
        );
        assert_eq!(blink(f64::NAN, BLINKS.blink), (true, None));

        let mut r = Rig::new(bar(0.0, 0.0));
        assert!(r.rest(0.3).lit);
        assert!(!r.rest(0.4).lit, "dark after 0.53 s");
        // A move while it is dark: lit at once, and the blink starts over.
        assert!(r.move_to(bar(50.0, 0.0)).lit);
        assert!(r.rest(0.4).lit);
        assert!(!r.rest(0.3).lit);
        // An edit that leaves the caret where it is (Delete) starts it over too.
        r.f.cause += 1;
        assert!(r.step(DT).lit);
    }

    #[test]
    fn an_idle_caret_asks_for_no_frames() {
        let mut r = Rig::new(bar(0.0, 0.0));
        let look = r.rest(BLINK_FOR + 1.0);
        assert_eq!((look.lit, look.wake), (true, None));
        r.motion.blink = None;
        let look = r.move_to(bar(80.0, 0.0));
        assert_eq!(look.wake, None);
    }

    #[test]
    fn hidden_carets_and_hostile_numbers_never_panic() {
        let cursor = egui::style::TextCursorStyle::default();
        let solid = egui::style::TextCursorStyle {
            blink: false,
            ..cursor
        };
        assert_eq!(CaretMotion::new(&solid).blink, None);
        let mut r = Rig::new(bar(0.0, 0.0));
        let junk = Rect::from_min_max(pos2(f32::NAN, 0.0), pos2(f32::INFINITY, 1.0));
        assert!(!r.move_to(junk).lit);
        assert_eq!(r.move_to(bar(50.0, 0.0)).bar, bar(50.0, 0.0));
        assert!(!r.step(f64::NAN).lit, "a bad clock: nothing drawn");
        r.f.shown = false;
        assert!(!r.step(DT).lit);
    }
}
