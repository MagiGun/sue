//! The window manager's riceables and the typed config read from them.

use std::time::Duration;

use sue_rice::{Keybinds, RiceDeclaration, RiceError, RiceParameter, RiceSchema};

use crate::{LayoutMetrics, WmError};

/// Every parameter the shell reads, with defaults. The shipped
/// `default.suerice` must match these exactly (tested below).
#[must_use]
pub fn rice_declarations() -> Vec<RiceDeclaration> {
    let int = |value, min, max| RiceParameter::IntRange {
        value,
        min: Some(min),
        max: Some(max),
    };
    let chord = |text: &str| RiceParameter::Keybind {
        value: text
            .parse()
            .unwrap_or_else(|error| panic!("built-in keybind {text}: {error}")),
    };
    let color = |hex: &str| RiceParameter::ColorHex {
        value: hex
            .parse()
            .unwrap_or_else(|error| panic!("built-in color {hex}: {error}")),
    };
    let choice = |value: &str, options: &[&str]| RiceParameter::EnumChoice {
        value: value.to_owned(),
        options: options.iter().map(|&option| option.to_owned()).collect(),
    };
    let declare = RiceDeclaration::new;
    vec![
        declare(
            "launchpad.open_at_launch",
            choice("start", &["start", "workspace"]),
            "Open on Sue START or go straight to the workspace",
        )
        .labeled("Open At Launch"),
        declare(
            crate::LANGUAGE_KEY,
            RiceParameter::Text {
                value: sue_lang::SYSTEM.to_owned(),
            },
            "Sue's language, which every studio and tool follows unless set apart (system follows the system's language)",
        )
        .labeled("Language"),
        declare(
            crate::scale::UI_SCALE_KEY,
            choice("100", &crate::scale::UI_SCALE_CHOICES),
            "Interface size relative to Sue’s default (Ctrl+Alt+= and Ctrl+Alt+- change the size)",
        )
        .labeled("Interface Scale"),
        declare(
            "display.interface",
            choice("auto", &["auto", "desktop", "tablet", "phone"]),
            "Layout: auto follows the device (touch layouts on tablets and phones); pick one to switch",
        )
        .labeled("Interface"),
        declare(
            crate::brand::KEY,
            choice("plume",&crate::brand::CHOICES),
            "Choose the icon in Sue, its browser tab and supported windows. Installed shortcuts keep the default icon.",
        ).labeled("App icon"),
        declare(
            "display.show_notifications",
            RiceParameter::Bool { value: false },
            "Show popups after saves, copies and other routine actions. Errors, undo and transfer controls stay visible.",
        ).labeled("Show routine notifications"),
        declare(
            crate::ui::dialog::places::PLACES_KEY,
            RiceParameter::Text {
                value: String::new(),
            },
            "Where each dialog was last put and the size it was made; Sue keeps this itself (empty opens every dialog in the middle again)",
        ),
        declare(
            "display.gpu_preference",
            choice("auto", &["auto", "integrated", "discrete"]),
            "GPU that draws the window; auto uses the display's GPU (applies after a restart)",
        ),
        declare(
            "display.gpu_compositing",
            choice("auto", &["auto", "on", "off"]),
            "Composite pictures on the graphics card; auto does where a short measurement at start finds it clearly faster than the processor (Vulkan, Direct3D 12 or Metal, unless the device is low spec)",
        ),
        declare("colors.void", color("#2b2b2b"), "Page background"),
        declare("colors.panel", color("#3a3a3a"), "Bars and panels"),
        declare(
            "colors.pill",
            color("#444444"),
            "Menus, boxes and floating surfaces",
        ),
        declare("colors.hover", color("#505050"), "Hovered controls"),
        declare(
            "colors.active",
            color("#5e5e5e"),
            "Pressed and chosen controls",
        ),
        declare("colors.border", color("#161616"), "Hairline borders"),
        declare(
            "colors.border_active",
            color("#d8d8d8"),
            "Borders of hovered boxes and focused controls",
        ),
        declare(
            "colors.text",
            color("#e6e6e6"),
            "Primary text and active icons",
        ),
        declare("colors.muted", color("#c4c4c4"), "Secondary text"),
        declare(
            "colors.selection",
            color("#6a6a6a"),
            "Text selection highlight",
        ),
        declare(
            "colors.selection_text",
            color("#ffffff"),
            "Text inside a selection",
        ),
        declare(
            "colors.grid",
            color("#474747"),
            "Grid lines in curve editors",
        ),
        declare(
            "colors.shadow",
            color("#141414"),
            "Shadow under floating surfaces",
        ),
        declare(
            "input.wheel_line_px",
            int(48, 8, 200),
            "Pixels scrolled per mouse-wheel notch in lists",
        ),
        declare(
            "keys.command_palette",
            chord("Ctrl+Enter or Tab"),
            "Open the command palette",
        ),
        declare(
            "keys.command_palette_alt",
            chord("/"),
            "Open the command palette (alternative)",
        ),
        declare("keys.open_settings", chord("Ctrl+,"), "Open Settings"),
        declare("keys.open_file", chord("Ctrl+O"), "Open a file"),
        declare("keys.save", chord("Ctrl+S"), "Save the project"),
        declare("keys.quit", chord("Ctrl+Q"), "Quit Sue"),
        declare("keys.undo", chord("Ctrl+Z"), "Undo the last change"),
        declare("keys.redo", chord("Ctrl+Shift+Z"), "Redo"),
        declare("keys.redo_alt", chord("Ctrl+Y"), "Redo (alternative)"),
    ]
}

/// Registers [`rice_declarations`].
///
/// # Errors
/// If a user value cannot be reconciled with its declaration.
pub fn register_rice(schema: &mut RiceSchema) -> Result<(), RiceError> {
    schema.register_all(&rice_declarations())
}

/// The global shortcuts the shell handles before applets see input. Each
/// action may have any number of chords.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    /// Open the command palette.
    pub command_palette: Keybinds,
    /// Open the command palette (alternative).
    pub command_palette_alt: Keybinds,
    /// Open Settings.
    pub open_settings: Keybinds,
    /// Open a file.
    pub open_file: Keybinds,
    /// Save the project.
    pub save: Keybinds,
    /// Quit.
    pub quit: Keybinds,
    /// Undo.
    pub undo: Keybinds,
    /// Redo.
    pub redo: Keybinds,
    /// Redo (alternative).
    pub redo_alt: Keybinds,
}

/// The typed window-manager config, read from the rice.
#[derive(Clone, Debug, PartialEq)]
pub struct WmConfig {
    /// Layout sizes.
    pub metrics: LayoutMetrics,
    /// How long to keep drawing after the last change.
    pub settle_grace: Duration,
    /// Caret blink half period, `None` for a solid caret.
    pub caret_blink: Option<Duration>,
    /// How long a notice stays.
    pub message_duration: Duration,
    /// Show routine informational and file-saved popups.
    pub show_notifications: bool,
    /// `display.ui_scale`: a percentage of Sue’s base size on each monitor.
    pub ui_scale: crate::scale::UiScale,
    /// `display.interface`: `auto`, `desktop`, `tablet` or `phone`.
    pub interface: String,
    /// Global shortcuts.
    pub keymap: Keymap,
    /// Points per wheel line in lists.
    pub wheel_line_px: f32,
    /// `general.language`: a language tag, or `system`.
    pub language: String,
}

impl WmConfig {
    /// How long Sue keeps drawing after the last change.
    pub const SETTLE_GRACE: Duration = Duration::from_millis(300);
    /// The caret's blink: this long on, this long off.
    pub const CARET_BLINK: Duration = Duration::from_millis(530);
    /// How long a notice stays.
    pub const MESSAGE_DURATION: Duration = Duration::from_secs(4);

    /// Reads the config from `schema`.
    ///
    /// # Errors
    /// [`WmError::MissingRice`] if a parameter was never registered.
    pub fn from_rice(schema: &RiceSchema) -> Result<Self, WmError> {
        let number = |path: &'static str| {
            schema
                .get_f64(path)
                .map(|value| value as f32)
                .ok_or(WmError::MissingRice(path))
        };
        let key = |path: &'static str| schema.get_keybind(path).ok_or(WmError::MissingRice(path));
        Ok(Self {
            metrics: LayoutMetrics {
                bar_height: LayoutMetrics::BAR_HEIGHT,
            },
            settle_grace: Self::SETTLE_GRACE,
            caret_blink: Some(Self::CARET_BLINK),
            message_duration: Self::MESSAGE_DURATION,
            show_notifications: schema
                .get_bool("display.show_notifications")
                .unwrap_or(false),
            ui_scale: crate::scale::UiScale::parse(
                schema
                    .get_str(crate::scale::UI_SCALE_KEY)
                    .ok_or(WmError::MissingRice(crate::scale::UI_SCALE_KEY))?,
            ),
            interface: schema
                .get_str("display.interface")
                .unwrap_or("auto")
                .to_owned(),
            keymap: Keymap {
                command_palette: key("keys.command_palette")?,
                command_palette_alt: key("keys.command_palette_alt")?,
                open_settings: key("keys.open_settings")?,
                open_file: key("keys.open_file")?,
                save: key("keys.save")?,
                quit: key("keys.quit")?,
                undo: key("keys.undo")?,
                redo: key("keys.redo")?,
                redo_alt: key("keys.redo_alt")?,
            },
            wheel_line_px: number("input.wheel_line_px")?,
            language: schema
                .get_str(crate::LANGUAGE_KEY)
                .unwrap_or(sue_lang::SYSTEM)
                .trim()
                .to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> RiceSchema {
        let mut schema = RiceSchema::new();
        register_rice(&mut schema).unwrap();
        schema
    }

    #[test]
    fn the_config_reads_every_declaration() {
        let config = WmConfig::from_rice(&schema()).unwrap();
        assert_eq!(config.metrics.bar_height, 28.0);
        assert!(!config.show_notifications);
        assert_eq!(config.ui_scale.as_rice(), "100");
        assert_eq!(
            config.keymap.command_palette.to_string(),
            "Ctrl+Enter or Tab"
        );
    }

    #[test]
    fn saved_scale_reloads_at_100_for_auto_and_preserves_manual_choices() {
        use crate::scale::{UI_SCALE_CHOICES, UI_SCALE_KEY};

        let load = |source: &str| {
            let mut rice = RiceSchema::parse(source).unwrap();
            register_rice(&mut rice).unwrap();
            rice
        };
        for saved in ["auto", "100", "125", "150", "175", "200"] {
            let expected = if saved == "auto" { "100" } else { saved };
            let source = format!(
                "[display]\nui_scale = \"{saved}\" # {{auto|100|125|150|175|200}}\ninterface = \"tablet\" # {{auto|desktop|tablet|phone}}\n"
            );
            let rice = load(&source);
            assert_eq!(rice.get_str(UI_SCALE_KEY), Some(expected));
            let reopened = load(&rice.to_suerice());
            assert_eq!(reopened.get_str("display.interface"), Some("tablet"));
            assert_eq!(
                WmConfig::from_rice(&reopened).unwrap().ui_scale.as_rice(),
                expected
            );
        }

        let mut rice = load(sue_rice::DEFAULT_RICE);
        for choice in UI_SCALE_CHOICES {
            rice.set(UI_SCALE_KEY, sue_rice::RiceValue::Text(choice.to_owned()))
                .unwrap();
            let reopened = load(&rice.to_suerice());
            assert_eq!(reopened.get_str(UI_SCALE_KEY), Some(choice));
            assert_eq!(
                WmConfig::from_rice(&reopened).unwrap().ui_scale.as_rice(),
                choice
            );
        }
    }

    #[test]
    fn the_shipped_palette_is_achromatic() {
        for declaration in rice_declarations() {
            if let RiceParameter::ColorHex { value } = &declaration.default {
                assert!(
                    value.r == value.g && value.g == value.b,
                    "{} is not a gray",
                    declaration.path
                );
            }
        }
    }

    #[test]
    fn the_shipped_rice_describes_every_parameter_like_the_code() {
        let shipped = RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
        for declaration in rice_declarations() {
            let entry = shipped
                .entry(&declaration.path)
                .unwrap_or_else(|| panic!("{} is missing", declaration.path));
            assert_eq!(
                entry.description(),
                Some(declaration.description.as_str()),
                "{}",
                declaration.path
            );
            assert_eq!(
                entry.parameter().value(),
                declaration.default.value(),
                "{}",
                declaration.path
            );
        }
    }
}
