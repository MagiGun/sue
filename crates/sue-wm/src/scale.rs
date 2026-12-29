//! The fixed interface scale on top of the system's own DPI scale.
//! Ctrl+Alt+= and Ctrl+Alt+- step through the same choices as Settings.

use egui::{Key, KeyboardShortcut, Modifiers};

/// The rice key of the interface scale.
pub const UI_SCALE_KEY: &str = "display.ui_scale";

/// Rice falls back to the first choice for an unrecognized value, including
/// a saved "auto". Settings and shortcuts present the choices in numeric order.
pub const UI_SCALE_CHOICES: [&str; 10] = [
    "100", "75", "80", "85", "90", "110", "125", "150", "175", "200",
];

/// The fixed percentages, smallest first.
const PERCENTS: [u16; UI_SCALE_CHOICES.len()] = [75, 80, 85, 90, 100, 110, 125, 150, 175, 200];

/// 100% in Sue is nine tenths of a system point. Keep this independent
/// of both native DPI and the zoom of any artwork or document.
const BASE_PERCENT: u16 = 90;

/// The interface scale people chose, in percent of Sue’s base size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UiScale(u16);

impl Default for UiScale {
    fn default() -> Self {
        Self(100)
    }
}

impl UiScale {
    /// Reads a choice as the rice keeps it. Invalid choices use 100%.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        text.trim()
            .trim_end_matches('%')
            .parse::<u16>()
            .ok()
            .filter(|percent| PERCENTS.contains(percent))
            .map(Self)
            .unwrap_or_default()
    }

    /// The choice as the rice keeps it.
    #[must_use]
    pub fn as_rice(self) -> String {
        self.0.to_string()
    }

    /// egui applies this zoom on top of each monitor's native scale.
    #[must_use]
    pub fn factor(self) -> f32 {
        // Apply both percentages before the one conversion to floating point.
        f32::from(self.0 * BASE_PERCENT) / 10_000.0
    }

    /// The next choice up or down, stopping at the ends.
    #[must_use]
    pub fn step(self, up: bool) -> Self {
        let next = if up {
            PERCENTS.iter().find(|&&percent| percent > self.0)
        } else {
            PERCENTS.iter().rfind(|&&percent| percent < self.0)
        };
        next.copied().map_or(self, Self)
    }
}

/// The keys that step the scale up.
pub const SCALE_UP: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::ALT), Key::Equals);
/// The keys that step the scale up on keyboards whose = needs Shift.
pub const SCALE_UP_PLUS: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::ALT), Key::Plus);
/// The keys that step the scale down.
pub const SCALE_DOWN: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::ALT), Key::Minus);

/// Takes a scale shortcut pressed this frame, if nothing before took the
/// keys, and answers the choice it leads to from `current`.
pub fn shortcut(ctx: &egui::Context, current: UiScale) -> Option<UiScale> {
    ctx.input_mut(|input| {
        if input.consume_shortcut(&SCALE_UP) || input.consume_shortcut(&SCALE_UP_PLUS) {
            Some(current.step(true))
        } else if input.consume_shortcut(&SCALE_DOWN) {
            Some(current.step(false))
        } else {
            None
        }
    })
    .filter(|next| *next != current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_reads_and_writes_as_the_rice_keeps_it() {
        for text in UI_SCALE_CHOICES {
            assert_eq!(UiScale::parse(text).as_rice(), text);
        }
        assert_eq!(UiScale::parse("150%"), UiScale(150));
        for text in ["auto", "130", ""] {
            assert_eq!(UiScale::parse(text), UiScale(100));
        }
    }

    #[test]
    fn the_default_is_the_previous_ninety_and_every_step_is_proportional() {
        assert_eq!(UiScale::default().as_rice(), "100");
        assert_eq!(UiScale::default().factor(), 0.9);
        for (value, zoom) in [
            ("75", 0.675),
            ("80", 0.72),
            ("85", 0.765),
            ("90", 0.81),
            ("100", 0.90),
            ("110", 0.99),
            ("125", 1.125),
            ("150", 1.35),
            ("175", 1.575),
            ("200", 1.80),
            ("auto", 0.90),
            ("bogus", 0.90),
        ] {
            assert_eq!(UiScale::parse(value).factor(), zoom, "{value}");
        }
    }

    #[test]
    fn steps_go_through_the_choices_and_stop_at_the_ends() {
        let mut choices = UI_SCALE_CHOICES.map(UiScale::parse);
        choices.sort_by_key(|scale| scale.0);
        assert_eq!(choices.map(|scale| scale.0), PERCENTS);
        assert_eq!(UiScale(75).step(false), UiScale(75));
        assert_eq!(UiScale(200).step(true), UiScale(200));
        for pair in choices.windows(2) {
            assert_eq!(pair[0].step(true), pair[1]);
            assert_eq!(pair[1].step(false), pair[0]);
        }
    }

    #[test]
    fn the_shortcuts_step_and_leave_ctrl_alt_0_alone() {
        let ctx = egui::Context::default();
        let press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL.plus(Modifiers::ALT),
        };
        let mut seen = Vec::new();
        for (key, from) in [
            (Key::Equals, UiScale(100)),
            (Key::Minus, UiScale(150)),
            (Key::Minus, UiScale(100)),
            (Key::Minus, UiScale(75)),
            (Key::Num0, UiScale(150)),
        ] {
            let raw = egui::RawInput {
                events: vec![press(key)],
                ..egui::RawInput::default()
            };
            let mut output = ctx.run_ui(raw, |ui| seen.push(shortcut(ui.ctx(), from)));
            output.textures_delta.clear();
        }
        assert_eq!(
            seen,
            [
                Some(UiScale(110)),
                Some(UiScale(125)),
                Some(UiScale(90)),
                None,
                // Ctrl+Alt+0 is Sue Paint's 100 percent view.
                None
            ]
        );
    }
}
