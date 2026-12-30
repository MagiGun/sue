//! The Timeline palette's bar. On touch screens an existing timeline
//! puts playback first. Other buttons stay available under More.

use egui::{Rect, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self as wm_ui, Density, Space};
use sue_wm::{AppletContext, Theme};

use super::TimeUnit;
use crate::anim;
use crate::studio::SuePaint;

/// A button of the bar: its icon's stable name, its command, and whether
/// it is lit. `None` starts a new group.
type Button = Option<(&'static str, &'static str, bool)>;

#[cfg(test)]
mod tests;

/// Both layouts use the same commands and selection state. On touch
/// screens New stays first until the picture has a timeline.
fn controls(
    transport_first: bool,
    graph_open: bool,
    playing: bool,
    looping: bool,
    edits: &[Button],
) -> impl Iterator<Item = Button> {
    let new = Some(("timeline-new", "anim.timeline.new", false));
    let graph = Some(("graph", "anim.graph", graph_open));
    let settings = Some(("settings", "anim.timeline.settings", false));
    let folder = Some(("animation-folder", "anim.layer.folder", false));
    let zoom_out = Some(("zoom-out", "anim.zoom_out", false));
    let zoom_in = Some(("zoom-in", "anim.zoom_in", false));
    let first = Some(("frame-first", "anim.first", false));
    let prev = Some(("frame-prev", "anim.prev", false));
    let play = Some((if playing { "stop" } else { "play" }, "anim.play", playing));
    let next = Some(("frame-next", "anim.next", false));
    let last = Some(("frame-last", "anim.last", false));
    let repeat = Some(("loop", "anim.loop", looping));
    let buttons = if transport_first {
        [
            prev, play, next, graph, repeat, None, first, last, zoom_out, zoom_in, None, new,
            settings, folder,
        ]
    } else {
        [
            new, graph, settings, folder, None, zoom_out, zoom_in, None, first, prev, play, next,
            last, repeat,
        ]
    };
    // The graph has its own channel-scoped key controls. Keep edits
    // to hidden cel tracks out of both the bar and its menu.
    let edits: &[Button] = if graph_open { &[] } else { edits };
    buttons.into_iter().chain(edits.iter().copied())
}

/// Reserve the transport and More before measuring text. A stable share
/// keeps controls still as the frame, held cel and playback rate change.
fn touch_readout(width: f32, side: f32, gap: f32, group: f32) -> f32 {
    let controls = group + 3.0 * (side + gap) + side;
    (width - controls).min(width * 0.34).max(0.0)
}

/// When a separator fits but its button does not, send both to More.
/// The last button also needs a gap before More.
fn touch_fits(button: Button, room: f32, side: f32, gap: f32, group: f32) -> bool {
    let separator = if button.is_none() { group } else { 0.0 };
    separator + side + gap <= room
}

/// Use the chosen unit where possible, falling back to a one-based
/// frame number on very narrow sheets with a long time code.
fn fit_readout(
    full: String,
    current: String,
    frame: u32,
    room: f32,
    width: impl Fn(&str) -> f32,
) -> Option<String> {
    [full, current]
        .into_iter()
        .chain(std::iter::once_with(|| TimeUnit::Frames.show(frame, 1)))
        .find(|text| width(text) <= room)
}

/// An icon of the shared set by its stable name.
pub(crate) fn icon(name: &str) -> Icon {
    Icon::from_name(name).unwrap_or(Icon::More)
}

/// Assignment menus count cels by name, including in-betweens and
/// multi-digit numbers, whatever order the layers were stacked in.
pub(super) fn cel_choices(
    arena: &sue_core::Arena,
    picture: sue_core::EntityId,
    folder: sue_core::EntityId,
) -> Vec<(sue_core::EntityId, &str)> {
    let mut choices: Vec<_> = anim::cels(arena, picture, folder)
        .into_iter()
        .filter_map(|cel| Some((cel, arena.get_by_id(cel).ok()?.name())))
        .collect();
    choices.sort_by(|a, b| crate::studio::import_many::natural(a.1, b.1));
    choices
}

fn interpolation_command(ease: anim::motion::Ease) -> (&'static str, String) {
    use anim::motion::Ease;
    match ease {
        Ease::Hold => ("anim.key.new.hold", tr!("keyframe-hold")),
        Ease::Linear => ("anim.key.new.linear", tr!("keyframe-linear")),
        Ease::Smooth => ("anim.key.new.smooth", tr!("keyframe-smooth")),
    }
}

impl SuePaint {
    /// Before a method is chosen, use the default for the active track.
    pub(crate) fn creation_ease(&self, arena: &sue_core::Arena) -> anim::motion::Ease {
        self.anim_ui.new_key_ease.unwrap_or_else(|| {
            if self.mixer_strip(arena).is_some()
                || self
                    .timeline_key_layer(arena)
                    .is_some_and(|layer| crate::camera::is_camera(arena, layer))
            {
                anim::motion::Ease::Linear
            } else {
                anim::motion::Ease::Smooth
            }
        })
    }

    /// The name a button of `command` shows on hover, with the keys of
    /// [`SuePaint::command_keys`] beside it.
    pub(crate) fn button_name(command: &str) -> String {
        crate::commands::registry()
            .label(command)
            .unwrap_or_else(|| command.to_owned())
            .trim_end_matches("...")
            .to_owned()
    }

    /// Whether `command` can run now (the registry's own state).
    pub(super) fn command_enabled(&self, cx: &AppletContext<'_>, command: &str) -> bool {
        crate::commands::registry()
            .state(self, &sue_wm::Facts::of(cx), command)
            .enabled
    }

    /// Whether the current track is an animation folder's.
    fn folder_track_here(&self, cx: &AppletContext<'_>) -> bool {
        let track = self.doc().map_or(0, |doc| doc.track);
        self.picture()
            .and_then(|picture| anim::timeline(&cx.world.arena, picture))
            .is_some_and(|sequence| {
                sequence
                    .tracks
                    .get(track)
                    .and_then(anim::track_folder)
                    .is_some()
            })
    }

    /// The bar of buttons along the top of the Timeline palette.
    pub(crate) fn timeline_bar(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let here = self.picture().and_then(|picture| {
            let arena = &cx.world.arena;
            Some((
                picture,
                anim::timeline(arena, picture)?,
                anim::length(arena, picture),
            ))
        });
        let playing = self.doc().is_some_and(|doc| doc.playing.is_some());
        let active_ease = self.creation_ease(&cx.world.arena);
        let (interpolation, choice) = interpolation_command(active_ease);
        let keyed = self.layer().is_some_and(|layer| {
            cx.world
                .arena
                .get_by_id(layer)
                .is_ok_and(anim::motion::keyframes_on)
        });
        let lock = self.locked_cel(&cx.world.arena);
        let density = Density::of(ui);
        let touch = density == Density::Touch;
        let transport_first = touch && here.is_some();
        let graph = self.anim_ui.graph.open && here.is_some();
        let has_timing = here.is_some();
        let edits: [Button; 13] = [
            None,
            Some(("cel-new", "anim.cel.new", false)),
            Some(("cel-specify", "anim.cel.list", false)),
            Some(("cel-lock", "anim.cel.lock", lock.is_some())),
            Some(("minus", "anim.key.delete", false)),
            Some(("plus", "anim.frame.insert", false)),
            Some(("delete", "anim.frame.delete", false)),
            None,
            // The layer's own keys, as Clip Studio Paint's bar: Add
            // Keyframe, and Enable Keyframes on This Layer at its right.
            Some(("keyframe-add", "anim.key.layer", false)),
            Some(("caret-down", interpolation, false)),
            Some(("keyframes", "anim.keyframes", keyed)),
            None,
            Some(("onion-skin", "anim.onion", self.onion)),
        ];
        let side = density.icon_button();
        let gap = theme.space(Space::P2);
        let group = theme.space(Space::P8);
        // The readout at the right: the frame shown, then the playback
        // range, in the unit chosen.
        let (readout, readout_width) = here.map_or((None, 0.0), |(picture, sequence, length)| {
            let fps = anim::fps(sequence).round().max(1.0) as u32;
            let unit = self.anim_ui.unit;
            let frame = self.doc().map_or(0, |doc| doc.frame);
            let (start, end) = anim::setup::Settings::of(&cx.world.arena, picture).range(length);
            let current = unit.show(frame, fps);
            let mut text = format!(
                "{}   {} {}  {}",
                current,
                unit.show(start, fps),
                tr!("to"),
                unit.show(end, fps),
            );
            if let Some((done, total)) = self.preparing_frames() {
                let progress = format!("{done}/{total}");
                text = tr!("timeline-render-progress", progress = progress.clone());
                let reserved = touch_readout(bar.width(), side, gap, group);
                let width = |s: &str| {
                    wm_ui::button("timeline-goto", s)
                        .size(ui.painter(), theme, density)
                        .x
                };
                let cap = if touch { reserved } else { bar.width() * 0.42 };
                let label = if width(&text) <= cap { text } else { progress };
                let used = if touch { reserved } else { width(&label) };
                return ((width(&label) <= cap).then_some(label), used);
            }
            if playing && self.anim_ui.measured > 0.0 {
                text = format!(
                    "{text}   {}",
                    tr!(
                        "fps-reached",
                        value = format!("{:.1}", self.anim_ui.measured)
                    )
                );
            }
            if unit == TimeUnit::Seconds {
                text = format!("{text}   ({})", tr!("seconds-and-frames"));
            }
            // Show the held drawing as well as the frame number when both fit.
            let reserved = touch_readout(bar.width(), side, gap, group);
            let width = |s: &str| {
                wm_ui::button("timeline-goto", s)
                    .size(ui.painter(), theme, density)
                    .x
            };
            if let Some(cel) = lock
                && !playing
                && let Ok(layer) = cx.world.arena.get_by_id(cel)
            {
                let named = format!("{text}   {}", tr!("timeline-held-cel", name = layer.name()));
                let cap = if touch { reserved } else { bar.width() * 0.42 };
                if width(&named) < cap {
                    text = named;
                }
            }
            if touch {
                return (fit_readout(text, current, frame, reserved, width), reserved);
            }
            let measured = width(&text);
            if measured + 2. * side + 2. * group <= bar.width() {
                (Some(text), measured)
            } else {
                (None, 0.0)
            }
        });
        let limit = bar.right() - readout_width - side;
        let top = bar.center().y - side / 2.0;
        let mut x = bar.left() + group;
        let mut run = None;
        let mut overflow: Vec<Option<&'static str>> = Vec::new();
        for button in controls(transport_first, graph, playing, self.looping, &edits) {
            let fits = if touch || readout.is_some() {
                touch_fits(button, limit - x, side, gap, group)
            } else {
                button.is_none() || x + side <= limit
            };
            if !overflow.is_empty() || !fits {
                overflow.push(button.map(|(_, command, _)| command));
                continue;
            }
            let Some((icon_name, command, lit)) = button else {
                ui.painter().vline(
                    x + group / 2.0 - gap,
                    (top + gap)..=(top + side - gap),
                    theme.hairline(),
                );
                x += group;
                continue;
            };
            if command == interpolation {
                // Keep the choice adjacent to Add Keyframe. When room runs
                // short, keep a compact arrow or use the same submenu in More.
                let title = tr!("keyframe-interpolation");
                let hint = format!("{title} ({choice})");
                let label = wm_ui::button("timeline-interpolation", &choice)
                    .hint(&hint)
                    .enabled(has_timing);
                let width = label.size(ui.painter(), theme, density).x;
                let (response, used) = if width + side + gap <= limit - x {
                    let rect = Rect::from_min_size(pos2(x, top), vec2(width, side));
                    (label.show_at(ui, rect, theme), width)
                } else {
                    let rect = Rect::from_min_size(pos2(x, top), egui::Vec2::splat(side));
                    (
                        wm_ui::icon_button("timeline-interpolation", icon(icon_name), &hint)
                            .enabled(has_timing)
                            .show_at(ui, rect, theme),
                        side,
                    )
                };
                egui::Popup::menu(&response).show(|ui| {
                    ui.label(title);
                    for ease in anim::motion::Ease::ALL {
                        let (action, name) = interpolation_command(ease);
                        if ui
                            .add(egui::Button::selectable(ease == active_ease, name))
                            .clicked()
                        {
                            run = Some(action.to_owned());
                            ui.close();
                        }
                    }
                });
                x += used + gap;
                continue;
            }
            let rect = Rect::from_min_size(pos2(x, top), egui::Vec2::splat(side));
            // Specify Cels opens the list of the folder's cels; it is the
            // palette's own, not a command.
            let (name, enabled) = if command == "anim.cel.list" {
                (tr!("specify-cels-list"), self.folder_track_here(cx))
            } else {
                (
                    Self::button_name(command),
                    self.command_enabled(cx, command),
                )
            };
            let keys = self.command_keys(command, &cx.world.rice);
            let response = wm_ui::icon_button(("timeline-bar", command), icon(icon_name), &name)
                .shortcut(&keys)
                .selected(lit)
                .enabled(enabled)
                .show_at(ui, rect, theme);
            if response.clicked() {
                run = Some(command.to_owned());
            }
            if command == "anim.cel.list" {
                self.cel_list_popup(&response, cx);
            }
            x += side + gap;
        }
        if !overflow.is_empty() || transport_first {
            // What did not fit, under More, in the bar's order, so nothing
            // is out of reach on a narrow palette: Specify Cels as a
            // submenu of the folder's cels.
            let rect = Rect::from_min_size(pos2(x, top), egui::Vec2::splat(side));
            if let Some(command) = self.bar_more(ui, rect, &overflow, cx, theme) {
                run = Some(command);
            }
        }
        if let Some(text) = readout {
            let rect = Rect::from_min_size(
                pos2(bar.right() - readout_width, top),
                vec2(readout_width, side),
            );
            let name = Self::button_name("anim.goto");
            let keys = self.command_keys("anim.goto", &cx.world.rice);
            let hint = match self.preview_details() {
                Some(details) => format!("{name}\n{details}"),
                None => name.clone(),
            };
            let response = wm_ui::button("timeline-goto", &text)
                .hint(&hint)
                .shortcut(&keys)
                .show_at(ui, rect, theme);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} {text}"))
            });
            if response.clicked() {
                run = Some("anim.goto".to_owned());
            }
        }
        if let Some(command) = run
            && command != "anim.cel.list"
        {
            self.anim_command(&command, cx);
        }
    }

    /// The More button at `rect` and its menu (the shared menu): the
    /// bar's buttons that did not fit (`overflow`, with a line where a
    /// group starts), each with its name and keys. Returns the command
    /// picked.
    fn bar_more(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        overflow: &[Option<&'static str>],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Option<String> {
        let id = egui::Id::unique("sue-paint-timeline-more");
        let mut state: wm_ui::MenuState = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let response = wm_ui::icon_button("timeline-bar-more", icon("more"), &tr!("more-buttons"))
            .selected(state.is_open())
            .show_at(ui, rect, theme);
        if response.clicked() {
            if state.is_open() {
                state.close();
            } else {
                state.open();
            }
        }
        let mut items = self.bar_more_items(overflow, cx);
        if Density::of(ui) == Density::Touch && self.current_timeline(&cx.world.arena).is_some() {
            // Compact Studio has no permanent Animation menu. Keep the
            // palette's playback choices in reach even on the graph tab.
            let mut transport = super::menu::items(&[super::menu::PLAYBACK], &|command| {
                self.command_keys(command, &cx.world.rice)
            });
            if !items.is_empty() {
                transport.push(sue_wm::MenuItem::Separator);
            }
            transport.append(&mut items);
            items = transport;
        }
        let facts = sue_wm::Facts::of(cx);
        let registry = crate::commands::registry();
        let event = state.show(
            ui.ctx(),
            &wm_ui::MenuRequest {
                id,
                anchor: rect.left_bottom() + egui::Vec2::Y * theme.space(Space::P2),
                owner: rect,
                items: &items,
                state: &|command: &str| registry.state(self, &facts, command),
                density: if Density::of(ui) == Density::Touch {
                    Density::Touch
                } else {
                    Density::Compact
                },
            },
            theme,
        );
        ui.data_mut(|data| data.insert_temp(id, state));
        match event {
            wm_ui::MenuEvent::Picked(command) => Some(command),
            _ => None,
        }
    }

    /// What the More menu holds: each button left over, as its command
    /// labeled with its name and keys; Specify Cels as the list of the
    /// current folder's cels and a blank.
    pub(crate) fn bar_more_items(
        &self,
        overflow: &[Option<&'static str>],
        cx: &AppletContext<'_>,
    ) -> Vec<sue_wm::MenuItem> {
        use sue_wm::MenuItem;
        let registry = crate::commands::registry();
        let mut items: Vec<MenuItem> = Vec::new();
        for entry in overflow {
            let Some(command) = entry else {
                if items
                    .last()
                    .is_some_and(|item| !matches!(item, MenuItem::Separator))
                {
                    items.push(MenuItem::Separator);
                }
                continue;
            };
            if command.starts_with("anim.key.new.") {
                let choices = anim::motion::Ease::ALL
                    .into_iter()
                    .map(|ease| {
                        let (action, label) = interpolation_command(ease);
                        MenuItem::action(label, action)
                            .key(self.command_keys(action, &cx.world.rice))
                    })
                    .collect();
                items.push(MenuItem::sub(tr!("keyframe-interpolation"), choices));
                continue;
            }
            if *command == "anim.cel.list" {
                items.push(MenuItem::sub(tr!("specify-cels-list"), self.cel_items(cx)));
                continue;
            }
            let label = registry
                .label(command)
                .unwrap_or_else(|| (*command).to_owned())
                .trim_end_matches("...")
                .to_owned();
            items.push(
                MenuItem::action(label, *command).key(self.command_keys(command, &cx.world.rice)),
            );
        }
        if matches!(items.last(), Some(MenuItem::Separator)) {
            items.pop();
        }
        items
    }

    /// The cels of the current animation folder as menu items that show
    /// one from the frame shown, then a blank.
    fn cel_items(&self, cx: &AppletContext<'_>) -> Vec<sue_wm::MenuItem> {
        use sue_wm::MenuItem;
        let mut items = Vec::new();
        if let Some((picture, sequence, _)) = self.current_timeline(&cx.world.arena) {
            let track = self.doc().map_or(0, |doc| doc.track);
            if let Some(folder) = sequence.tracks.get(track).and_then(anim::track_folder) {
                for (cel, name) in cel_choices(&cx.world.arena, picture, folder) {
                    items.push(MenuItem::action(name, format!("anim.cel.show.{cel}")));
                }
            }
        }
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.push(MenuItem::action(
            tr!("blank-from-here"),
            "anim.cel.show.blank",
        ));
        items
    }

    /// The list Specify Cels opens: the cels of the current animation
    /// folder (folder cels included), the one shown marked; a pick shows
    /// it from the frame shown.
    fn cel_list_popup(&mut self, response: &egui::Response, cx: &mut AppletContext<'_>) {
        let Some((picture, sequence, _)) = self.current_timeline(&cx.world.arena) else {
            return;
        };
        let (frame, track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
        let Some(folder) = sequence.tracks.get(track).and_then(anim::track_folder) else {
            return;
        };
        let arena = &cx.world.arena;
        let shown = anim::cel_at(&sequence.tracks[track], sequence.rate, frame);
        let cels = cel_choices(arena, picture, folder);
        let mut picked = None;
        egui::Popup::menu(response).show(|ui| {
            if cels.is_empty() {
                ui.label(tr!("this-folder-has-no-cels"));
            }
            for (cel, name) in cels {
                if ui
                    .add(egui::Button::selectable(shown == Some(cel), name))
                    .clicked()
                {
                    picked = Some(Some(cel));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(tr!("blank-from-here")).clicked() {
                picked = Some(None);
                ui.close();
            }
        });
        if let Some(cel) = picked {
            self.timeline_action(cx, super::Action::Assign { track, frame, cel });
        }
    }
}
