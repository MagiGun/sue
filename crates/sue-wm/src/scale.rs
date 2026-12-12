//! The interface scale: `display.ui_scale`, a choice of Auto or a fixed
//! percentage, on top of the system's own scale.
//!
//! Auto reads the monitor the window is on: a monitor under 1200 points
//! tall (in the system's points) shows Sue at 100 percent, one from 1200
//! to under 1800 at 125 percent, a taller one at 150 percent, so a 2560 by
//! 1440 display at the system's 100 percent is not tiny. It follows the
//! window to another monitor. Ctrl+Alt+= and Ctrl+Alt+- step through the
//! choices, Ctrl+Alt+0 goes back to Auto ([`shortcut`]).

use egui::{Key, KeyboardShortcut, Modifiers};

/// The rice key of the interface scale.
pub const UI_SCALE_KEY: &str = "display.ui_scale";

/// The choices of [`UI_SCALE_KEY`], as the rice keeps them.
pub const UI_SCALE_CHOICES: [&str; 6] = ["auto", "100", "125", "150", "175", "200"];

/// The fixed percentages, smallest first.
const PERCENTS: [u16; 5] = [100, 125, 150, 175, 200];

/// The interface scale people chose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UiScale {
    /// From the monitor's height ([`auto_factor`]).
    #[default]
    Auto,
    /// This many percent of the system scale.
    Percent(u16),
}

impl UiScale {
    /// Reads a choice as the rice keeps it (`auto`, `125`); anything else
    /// is Auto.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        text.trim()
            .trim_end_matches('%')
            .parse::<u16>()
            .ok()
            .filter(|percent| PERCENTS.contains(percent))
            .map_or(Self::Auto, Self::Percent)
    }

    /// The choice as the rice keeps it.
    #[must_use]
    pub fn as_rice(self) -> String {
        match self {
            Self::Auto => "auto".to_owned(),
            Self::Percent(percent) => percent.to_string(),
        }
    }

    /// The factor egui's zoom is set to on a monitor `logical_height`
    /// points tall (in the system's points; `None` when unknown, read as
    /// a monitor under 1200).
    #[must_use]
    pub fn factor(self, logical_height: Option<f32>) -> f32 {
        match self {
            Self::Auto => auto_factor(logical_height.unwrap_or(0.0)),
            Self::Percent(percent) => f32::from(percent) / 100.0,
        }
    }

    /// The next choice up (`true`) or down from this one on a monitor
    /// `logical_height` tall; Auto steps from the percentage it shows.
    /// The ends stay where they are.
    #[must_use]
    pub fn step(self, up: bool, logical_height: Option<f32>) -> Self {
        let now = (self.factor(logical_height) * 100.0).round() as u16;
        let next = if up {
            PERCENTS.iter().copied().find(|percent| *percent > now)
        } else {
            PERCENTS
                .iter()
                .rev()
                .copied()
                .find(|percent| *percent < now)
        };
        next.map_or(
            match self {
                Self::Auto => Self::Percent(now),
                fixed => fixed,
            },
            Self::Percent,
        )
    }
}

/// Auto's factor on a monitor `logical_height` points tall: 1.0 under
/// 1200, 1.25 from 1200 to under 1800, 1.5 from 1800.
#[must_use]
pub fn auto_factor(logical_height: f32) -> f32 {
    if logical_height >= 1800.0 {
        1.5
    } else if logical_height >= 1200.0 {
        1.25
    } else {
        1.0
    }
}

/// The height of the monitor `ctx`'s window is on, in the system's points
/// (as if Sue's own zoom were 1), when the platform says.
#[must_use]
pub fn monitor_height(ctx: &egui::Context) -> Option<f32> {
    let size = ctx.input(|input| input.viewport().monitor_size)?;
    Some(size.y * ctx.zoom_factor()).filter(|height| *height > 0.0)
}

/// The zoom factor `ctx` should have for `choice`.
#[must_use]
pub fn zoom_for(ctx: &egui::Context, choice: UiScale) -> f32 {
    choice.factor(monitor_height(ctx))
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
/// The keys that go back to Auto.
pub const SCALE_AUTO: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::ALT), Key::Num0);

/// Takes a scale shortcut pressed this frame, if nothing before took the
/// keys, and answers the choice it leads to from `current`.
pub fn shortcut(ctx: &egui::Context, current: UiScale) -> Option<UiScale> {
    let height = monitor_height(ctx);
    ctx.input_mut(|input| {
        if input.consume_shortcut(&SCALE_UP) || input.consume_shortcut(&SCALE_UP_PLUS) {
            Some(current.step(true, height))
        } else if input.consume_shortcut(&SCALE_DOWN) {
            Some(current.step(false, height))
        } else if input.consume_shortcut(&SCALE_AUTO) {
            Some(UiScale::Auto)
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
    fn auto_follows_the_monitors_height() {
        assert_eq!(auto_factor(1080.0), 1.0);
        assert_eq!(auto_factor(1199.0), 1.0);
        assert_eq!(auto_factor(1200.0), 1.25);
        assert_eq!(auto_factor(1440.0), 1.25);
        assert_eq!(auto_factor(1799.0), 1.25);
        assert_eq!(auto_factor(2160.0), 1.5);
        assert_eq!(UiScale::Auto.factor(None), 1.0);
        assert_eq!(UiScale::Percent(175).factor(Some(2160.0)), 1.75);
    }

    #[test]
    fn the_choice_reads_and_writes_as_the_rice_keeps_it() {
        for text in UI_SCALE_CHOICES {
            assert_eq!(UiScale::parse(text).as_rice(), text);
        }
        assert_eq!(UiScale::parse("150%"), UiScale::Percent(150));
        assert_eq!(UiScale::parse("130"), UiScale::Auto);
        assert_eq!(UiScale::parse(""), UiScale::Auto);
    }

    #[test]
    fn steps_go_through_the_choices_and_stop_at_the_ends() {
        let tall = Some(1440.0);
        assert_eq!(UiScale::Auto.step(true, tall), UiScale::Percent(150));
        assert_eq!(UiScale::Auto.step(false, tall), UiScale::Percent(100));
        assert_eq!(UiScale::Auto.step(false, None), UiScale::Percent(100));
        assert_eq!(
            UiScale::Percent(175).step(true, None),
            UiScale::Percent(200)
        );
        assert_eq!(
            UiScale::Percent(200).step(true, None),
            UiScale::Percent(200)
        );
        assert_eq!(
            UiScale::Percent(100).step(false, None),
            UiScale::Percent(100)
        );
    }

    #[test]
    fn the_shortcuts_step_and_return_to_auto() {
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
            (Key::Equals, UiScale::Percent(100)),
            (Key::Minus, UiScale::Percent(150)),
            (Key::Num0, UiScale::Percent(150)),
            (Key::Num0, UiScale::Auto),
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
                Some(UiScale::Percent(125)),
                Some(UiScale::Percent(125)),
                Some(UiScale::Auto),
                None
            ]
        );
    }
}
