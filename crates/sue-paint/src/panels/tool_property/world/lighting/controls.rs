//! A single row when closed, then the mode and key controls common
//! to both pages. Keep the camera's layer list within easy reach.

use super::{Change, Ease, Editor, Light, State};
use crate::panels::tool_property::{
    small_text,
    three::{Slid, slide},
};
use egui::{Ui, vec2};
use sue_wm::{
    Theme,
    icons::Icon,
    ui::{self, Density, Tip},
};

impl Editor {
    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        state: State,
        value: &mut Light,
    ) -> (Option<Change>, Slid) {
        let mut shared = value.enabled;
        ui.add_enabled_ui(state.writable && !state.playing, |ui| {
            choice(
                ui,
                theme,
                "source",
                &tr!("world-light-title"),
                [tr!("world-light-local"), tr!("world-light-shared")],
                &mut shared,
            );
        });
        if shared != value.enabled {
            return (Some(Change::Enabled(shared)), Slid::default());
        }
        let note = small_text(theme);
        if !state.writable {
            ui.label(note(&tr!("world-light-locked")));
        } else if state.playing {
            ui.label(note(&tr!("world-light-playing")));
        }
        if !shared {
            ui.label(note(&tr!("world-light-local-help")));
            return (None, Slid::default());
        }

        let action = ui
            .add_enabled_ui(state.writable && !state.playing, |ui| {
                key_controls(ui, theme, state)
            })
            .inner;
        if state.keyed && !state.can_adjust() && !state.playing && state.writable {
            return (action, Slid::default());
        }

        choice(
            ui,
            theme,
            "page",
            &tr!("world-light-page"),
            [tr!("light"), tr!("world-light-shadows")],
            &mut self.shadows,
        );
        let slid = ui
            .add_enabled_ui(state.can_adjust(), |ui| {
                if self.shadows {
                    shadow_controls(ui, theme, value)
                } else {
                    light_controls(ui, theme, value, state.yaw)
                }
            })
            .inner;
        (action, slid)
    }
}

fn key_controls(ui: &mut Ui, theme: &Theme, state: State) -> Option<Change> {
    let mut change = None;
    let time = state.target.time;
    let caption = if state.paused {
        tr!("world-light-paused")
    } else if !state.create && time.is_none() {
        tr!("world-timeline-off")
    } else if state.keyed {
        tr!("world-light-active", frame = state.frame + 1)
    } else {
        tr!("world-light-static")
    };
    ui.label(small_text(theme)(&caption));
    ui.horizontal_wrapped(|ui| {
        let (title, help) = if state.create {
            (tr!("new-timeline-ellipsis"), tr!("light-key-start"))
        } else {
            (tr!("light-key-add"), tr!("world-light-key-help"))
        };
        let mut button = ui::button("key", &title).icon(Icon::KeyframeAdd);
        if button.size(ui.painter(), theme, Density::of(ui)).x > ui.available_width() {
            button = ui::button("key", &title);
        }
        let mut size = button.size(ui.painter(), theme, Density::of(ui));
        size.x = size.x.min(ui.available_width());
        let rect = ui.allocate_space(size).1;
        let response = button
            .enabled(!state.paused && !state.here && (state.create || time.is_some()))
            .show_at(ui, rect, theme);
        if ui::tooltip(response, &Tip::new(&title).help(&help), theme).clicked() {
            change = if state.create {
                Some(Change::NewTimeline)
            } else {
                time.map(|time| Change::Key(time, state.value))
            };
        }
        if state.keyed {
            let remove = ui::icon_button("remove", Icon::Delete, &tr!("light-key-remove"))
                .enabled(state.here && state.can_adjust())
                .show(ui, theme);
            if ui::tooltip(
                remove,
                &Tip::new(&tr!("light-key-remove")).help(&tr!("world-light-remove-help")),
                theme,
            )
            .clicked()
            {
                change = time.map(Change::Remove);
            }
        }
        let (title, help) = if state.keyed {
            (tr!("light-key-reset"), tr!("world-light-reset-here"))
        } else {
            (tr!("reset"), tr!("world-light-reset-help"))
        };
        let reset = ui::icon_button("reset", Icon::Reset, &title)
            .enabled(state.can_adjust())
            .show(ui, theme);
        if ui::tooltip(reset, &Tip::new(&title).help(&help), theme).clicked() {
            change = if state.keyed {
                time.map(Change::Reset)
            } else {
                state.adjustment(Light {
                    enabled: true,
                    ..Default::default()
                })
            };
        }
    });

    if state.keyed
        && let Some(time) = time
        && !state.paused
    {
        let mut options = vec![
            tr!("keyframe-smooth"),
            tr!("keyframe-linear"),
            tr!("keyframe-hold"),
        ];
        let mut selected = state
            .ease
            .and_then(|mode| Ease::ALL.iter().position(|&ease| ease == mode))
            .unwrap_or_else(|| {
                options.push(if state.here {
                    tr!("figure-key-mixed")
                } else {
                    tr!("figure-key-tween")
                });
                options.len() - 1
            });
        if ui::dropdown("ease", &mut selected, &options)
            .width(ui.available_width())
            .label(&tr!("light-key-mode"))
            .enabled(state.here && state.can_adjust())
            .show(ui, theme)
            .changed()
            && let Some(&ease) = Ease::ALL.get(selected)
        {
            change = Some(Change::Ease(time, ease));
        }
    }
    change
}

fn light_controls(ui: &mut Ui, theme: &Theme, value: &mut Light, yaw: f32) -> Slid {
    let mut slid = slide(
        ui,
        theme,
        "angle",
        &tr!("direction"),
        &mut value.angle,
        -180.0..=180.0,
        &tr!("deg"),
        1,
    );
    slid |= slide(
        ui,
        theme,
        "elevation",
        &tr!("world-light-elevation"),
        &mut value.elevation,
        -89.0..=89.0,
        &tr!("deg"),
        1,
    );
    slid |= slide(
        ui,
        theme,
        "intensity",
        &tr!("light-intensity"),
        &mut value.intensity,
        0.0..=2.0,
        "",
        2,
    );
    slid |= percent(
        ui,
        theme,
        "ambient",
        &tr!("ambient-light"),
        &mut value.ambient,
    );
    slid |= percent(
        ui,
        theme,
        "follow",
        &tr!("world-light-follow"),
        &mut value.follow,
    );
    let angle = value.azimuth(yaw).round() as i32;
    ui.label(small_text(theme)(&tr!(
        "world-light-direction",
        angle = angle
    )))
    .on_hover_text(tr!("world-light-follow-help"));
    slid
}

fn shadow_controls(ui: &mut Ui, theme: &Theme, value: &mut Light) -> Slid {
    let mut slid = percent(ui, theme, "opacity", &tr!("opacity"), &mut value.opacity);
    slid |= percent(
        ui,
        theme,
        "softness",
        &tr!("shadow-softness"),
        &mut value.softness,
    );
    let [r, g, b] = value.tint.map(|v| (255. * v.clamp(0., 1.)).round() as u8);
    let mut color = [r, g, b, 255];
    ui::heading(ui, &tr!("world-light-tint"), theme);
    ui.horizontal_wrapped(|ui| {
        let pick = sue_wm::color_button(ui, "shadow-tint", &mut color, false, theme);
        let [r, g, b, _] = color;
        let rgb = [r, g, b];
        if pick.changed {
            value.tint = rgb.map(|v| f32::from(v) / 255.);
        }
        slid |= Slid {
            changed: pick.changed,
            released: pick.released || (pick.changed && !pick.dragging),
        };
        ui.label(crate::color::hex(rgb));
    });
    let strength = (value.strength() * 100.).round() as u32;
    ui.label(small_text(theme)(&tr!(
        "world-light-strength",
        percent = strength
    )))
    .on_hover_text(tr!("world-light-strength-help"));
    slid
}

fn percent(ui: &mut Ui, theme: &Theme, id: &str, name: &str, value: &mut f32) -> Slid {
    let mut percent = 100. * *value;
    let result = slide(
        ui,
        theme,
        id,
        name,
        &mut percent,
        0.0..=100.0,
        &tr!("percent"),
        1,
    );
    if result.changed {
        *value = percent / 100.;
    }
    result
}

/// Prefer two visible choices. A compact dock or long translation
/// uses the same alternatives in a full-width picker.
fn choice(ui: &mut Ui, theme: &Theme, id: &str, label: &str, names: [String; 2], value: &mut bool) {
    let mut pick = usize::from(*value);
    let strip = ui::segmented(id, &names, Some(pick));
    let size = strip.size(ui.painter(), theme, Density::of(ui));
    if size.x <= ui.available_width() {
        let rect = ui.allocate_space(vec2(ui.available_width(), size.y)).1;
        pick = strip.show_at(ui, rect, theme).picked.unwrap_or(pick);
    } else {
        ui::input::dropdown_wheel_on_focus(ui, |ui| {
            ui::dropdown(id, &mut pick, &names)
                .label(label)
                .width(ui.available_width())
                .show(ui, theme)
        });
    }
    *value = pick == 1;
}
