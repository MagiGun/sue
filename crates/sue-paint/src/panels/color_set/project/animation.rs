//! Project Colors in the context of an animation. The strip and numbers
//! seek the real playhead. Only the explicit key and look buttons commit.
use egui::{Color32, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use sue_core::{Arena, Color, EntityId, Time};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use crate::doc::swatches::animation::{self as keys, ColorKey, Transition};
use crate::doc::{self, swatches};
use crate::studio::SuePaint;
use crate::studio::swatches::{ColorFrame, KeyDraft, KeyEditor, rgb};

#[cfg(test)]
mod tests;

fn note(ui: &mut Ui, theme: &Theme, label: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(label)
                .font(theme.text_font(TextRole::Caption))
                .color(theme.text_muted()),
        )
        .wrap(),
    );
}

fn rgba(color: Color) -> [u8; 4] {
    let [r, g, b] = rgb(color);
    [r, g, b, (color.alpha.clamp(0., 1.) * 255.).round() as u8]
}

fn color([r, g, b, a]: [u8; 4]) -> Color {
    Color {
        alpha: f32::from(a) / 255.,
        ..Color::srgb8(r, g, b)
    }
}

fn segments(ui: &mut Ui, theme: &Theme, id: &'static str, labels: [String; 2], second: &mut bool) {
    let mut i = usize::from(*second);
    if ui.available_width() < 150. {
        ui::dropdown(id, &mut i, &labels)
            .width(ui.available_width().max(0.))
            .show(ui, theme);
    } else if let Some(choice) = ui::segmented(id, &labels, Some(i))
        .full_width()
        .show(ui, theme)
        .picked
    {
        i = choice;
    }
    *second = i == 1;
}

fn transition(ui: &mut Ui, theme: &Theme, current: &mut Transition) {
    note(ui, theme, &tr!("swatch-time-outgoing"));
    let mut linear = *current == Transition::Linear;
    segments(
        ui,
        theme,
        "key-transition",
        [tr!("swatch-time-hold"), tr!("swatch-time-linear")],
        &mut linear,
    );
    *current = if linear {
        Transition::Linear
    } else {
        Transition::Hold
    };
}

fn number(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    id: &'static str,
    length: u32,
    initial: u32,
    width: f32,
) -> Option<u32> {
    let mut value = f64::from(initial + 1);
    ui::number_field(id, &mut value)
        .label(label)
        .range(1.0..=f64::from(length))
        .step(1.)
        .speed(0.2)
        .decimals(0)
        .width(width.max(0.))
        .show(ui, theme)
        .changed()
        .then(|| (value.round() as u32).clamp(1, length) - 1)
}

struct Showing<'a> {
    arena: &'a Arena,
    id: EntityId,
    at: ColorFrame,
    theme: &'a Theme,
}

#[derive(Default)]
struct Action {
    seek: Option<u32>,
    edit: Option<doc::Edit>,
    saved_look: Option<String>,
}

impl Showing<'_> {
    // Bounded by the visible width, even on a very long shot.
    fn strip(&self, ui: &mut Ui, action: &mut Action) {
        let Self {
            arena,
            id,
            at,
            theme,
        } = *self;
        let h = Density::of(ui).control_height();
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), h),
            Sense::click_and_drag(),
        );
        if !ui.is_rect_visible(rect) {
            return;
        }
        let end = at.length - 1;
        let x = |f: u32| rect.left() + rect.width() * (f as f32 + 0.5) / at.length as f32;
        let n = at.length.min((rect.width().ceil() as u32).clamp(1, 256));
        sue_wm::swatch(ui, rect, [0; 4], theme);
        for i in 0..n {
            let frame = ((u64::from(i) * u64::from(end)) / u64::from((n - 1).max(1))) as i64;
            let time = Time::from_frames(frame, at.rate);
            if let Some(sample) = keys::sample(arena, id, time) {
                let [r, g, b, a] = rgba(sample);
                let edge = |k: u32| rect.left() + rect.width() * k as f32 / n as f32;
                let block =
                    Rect::from_min_max(pos2(edge(i), rect.top()), pos2(edge(i + 1), rect.bottom()));
                ui.painter().rect_filled(
                    block,
                    theme.corner(ui::Radius::Sm),
                    Color32::from_rgba_unmultiplied(r, g, b, a),
                );
            }
        }
        let pointer = response
            .interact_pointer_pos()
            .filter(|_| response.clicked() || response.dragged());
        let mut closest = None;
        let ring = theme.hairline().width;
        let dot = theme.space(Space::P2);
        let radius = dot + ring;
        let mut distance = radius + dot;
        let mut last = f32::NEG_INFINITY;
        for frame in keys::times(arena, id).filter_map(|time| at.at(time)) {
            let mark = x(frame);
            if let Some(pos) = pointer
                && (pos.x - mark).abs() < distance
            {
                closest = Some(frame);
                distance = (pos.x - mark).abs();
            }
            if mark - last >= radius {
                ui.painter()
                    .circle_filled(pos2(mark, rect.center().y), radius, theme.surface(0));
                ui.painter()
                    .circle_filled(pos2(mark, rect.center().y), dot, theme.text);
                last = mark;
            }
        }
        if let Some(pos) = pointer {
            let pct = ((pos.x - rect.left()) / rect.width()).clamp(0., 1.);
            let frame = ((pct * at.length as f32) as u32).min(end);
            action.seek = Some(closest.unwrap_or(frame));
        }
        let playhead = x(at.frame);
        for (width, tint) in [(3. * ring, theme.surface(0)), (ring, theme.text)] {
            ui.painter()
                .vline(playhead, rect.y_range(), Stroke::new(width, tint));
        }
        response.on_hover_text(tr!("swatch-time-strip"));
    }

    fn navigation(&self, ui: &mut Ui, action: &mut Action) {
        let Self {
            arena,
            id,
            at,
            theme,
        } = *self;
        let prev = at.neighbor(arena, id, false);
        let next = at.neighbor(arena, id, true);
        ui.horizontal(|ui| {
            if ui::icon_button(
                "color-before",
                Icon::FramePrev,
                &tr!("swatch-time-previous"),
            )
            .enabled(prev.is_some())
            .show(ui, theme)
            .clicked()
            {
                action.seek = prev;
            }
            let width =
                ui.available_width() - Density::of(ui).icon_button() - ui.spacing().item_spacing.x;
            if let Some(frame) = number(
                ui,
                theme,
                &tr!("frame"),
                "color-playhead",
                at.length,
                at.frame,
                width,
            ) {
                action.seek = Some(frame);
            }
            if ui::icon_button("color-after", Icon::FrameNext, &tr!("swatch-time-next"))
                .enabled(next.is_some())
                .show(ui, theme)
                .clicked()
            {
                action.seek = next;
            }
        });
        self.strip(ui, action);
    }

    fn key(&self, ui: &mut Ui, editor: &mut KeyEditor, drawing: [u8; 3], action: &mut Action) {
        let Self {
            arena,
            id,
            at,
            theme,
        } = *self;
        let time = at.time();
        let Ok(entry) = arena.get_by_id(id) else {
            return;
        };
        if let Some(message) = at.key_warning(arena, id) {
            note(ui, theme, &message);
            ui::button("color-key", &tr!("swatch-time-key"))
                .primary()
                .full_width()
                .enabled(false)
                .show(ui, theme);
            return;
        }
        let revision = entry.revision();
        let current = keys::exact(arena, id, time);
        let Some(visible) = keys::sample(arena, id, time) else {
            return;
        };
        if editor
            .draft
            .as_ref()
            .is_none_or(|draft| (draft.id, draft.time, draft.revision) != (id, time, revision))
        {
            let previous = keys::times(arena, id)
                .rfind(|&t| t < time)
                .and_then(|t| keys::exact(arena, id, t));
            let value = current.unwrap_or(ColorKey {
                color: visible,
                transition: previous.map_or(Transition::Hold, |k| k.transition),
            });
            editor.draft = Some(KeyDraft {
                id,
                time,
                revision,
                value,
            });
            editor.target = if at.frame + 1 < at.length {
                at.frame + 1
            } else {
                at.frame.saturating_sub(1)
            };
        }
        let Some(draft) = editor.draft.as_mut() else {
            return;
        };
        let key = &mut draft.value;
        let status = if current.is_some() {
            tr!("swatch-time-exact", frame = at.frame + 1)
        } else if keys::times(arena, id).next().is_none_or(|t| t > time) {
            tr!("swatch-time-before", frame = at.frame + 1)
        } else {
            tr!("swatch-time-sampled", frame = at.frame + 1)
        };
        note(ui, theme, &status);
        ui.horizontal(|ui| {
            let mut bytes = rgba(key.color);
            if sue_wm::color_button(ui, ("swatch-key-picker", id, time), &mut bytes, true, theme)
                .changed
            {
                key.color = color(bytes);
            }
            let hex = crate::color::hex(rgb(key.color));
            let opacity = (key.color.alpha * 100.).round() as u32;
            ui.add(egui::Label::new(format!("{hex}  {opacity}%")).truncate());
        });
        ui.columns(2, |columns| {
            if ui::button("color-from-base", &tr!("swatch-time-base"))
                .full_width()
                .show(&mut columns[0], theme)
                .clicked()
                && let Some(base) = swatches::color(arena, id)
            {
                key.color = base;
            }
            if ui::button("color-from-drawing", &tr!("swatch-time-drawing"))
                .full_width()
                .show(&mut columns[1], theme)
                .clicked()
            {
                let [r, g, b] = drawing;
                key.color = Color {
                    alpha: key.color.alpha,
                    ..Color::srgb8(r, g, b)
                };
            }
        });
        transition(ui, theme, &mut key.transition);
        let set = if current.is_some() {
            tr!("swatch-time-update")
        } else {
            tr!("swatch-time-key")
        };
        if ui::button("color-key", &set)
            .primary()
            .full_width()
            .enabled(Some(*key) != current)
            .show(ui, theme)
            .clicked()
        {
            action.edit = keys::put(arena, id, time, *key);
        }
        if current.is_some() {
            if ui::button("color-unkey", &tr!("swatch-time-delete"))
                .full_width()
                .show(ui, theme)
                .clicked()
            {
                action.edit = keys::remove(arena, id, time);
            }
            ui.separator();
            note(ui, theme, &tr!("swatch-time-target"));
            let width = ui.available_width();
            if let Some(frame) = number(
                ui,
                theme,
                &tr!("swatch-time-target"),
                "color-target",
                at.length,
                editor.target.min(at.length - 1),
                width,
            ) {
                editor.target = frame;
            }
            let target = ColorFrame {
                frame: editor.target.min(at.length - 1),
                ..at
            };
            let to = target.time();
            let occupied = keys::occupied(arena, id, to);
            ui.columns(2, |columns| {
                for (i, label) in [tr!("swatch-time-move"), tr!("swatch-time-duplicate")]
                    .into_iter()
                    .enumerate()
                {
                    if ui::button(("key-at", i), &label)
                        .enabled(!occupied)
                        .full_width()
                        .show(&mut columns[i], theme)
                        .clicked()
                    {
                        action.edit = keys::retime(arena, id, time, to, i == 1);
                        if action.edit.is_some() {
                            action.seek = Some(target.frame);
                        }
                    }
                }
            });
            if occupied {
                let message = target
                    .key_warning(arena, id)
                    .unwrap_or_else(|| tr!("swatch-time-taken"));
                note(ui, theme, &message);
            }
        }
        note(ui, theme, &tr!("swatch-time-help"));
    }

    fn looks(&self, ui: &mut Ui, editor: &mut KeyEditor, ids: &[EntityId], action: &mut Action) {
        let Self {
            arena, at, theme, ..
        } = *self;
        let looks = keys::looks(arena, ids);
        if !looks.is_empty() {
            let names: Vec<_> = looks.keys().map(String::as_str).collect();
            let mut chosen = names
                .iter()
                .position(|&name| name == editor.chosen)
                .unwrap_or_default();
            ui::dropdown("swatch-look", &mut chosen, &names)
                .width(ui.available_width().max(0.))
                .label(&tr!("swatch-time-looks"))
                .show(ui, theme);
            let name = names[chosen];
            name.clone_into(&mut editor.chosen);
            let saved = &looks[name];
            let h = Density::of(ui).control_height();
            let width = ui.available_width().max(1.);
            let count = saved.len().min(((width / 8.) as usize).max(1));
            let (bar, response) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            let edge = |i: usize| bar.left() + bar.width() * i as f32 / count as f32;
            for (i, (_, value)) in saved.iter().take(count).enumerate() {
                let rect =
                    Rect::from_min_max(pos2(edge(i), bar.top()), pos2(edge(i + 1), bar.bottom()));
                sue_wm::swatch(ui, rect, rgba(*value), theme);
            }
            response.on_hover_ui(|ui| {
                for (id, _) in saved.iter().take(20) {
                    if let Ok(entry) = arena.get_by_id(*id) {
                        ui.label(entry.name());
                    }
                }
            });
            note(
                ui,
                theme,
                &tr!(
                    "swatch-time-look-count",
                    count = saved.len(),
                    frame = at.frame + 1
                ),
            );
            let warning = saved.iter().find_map(|&(id, _)| at.key_warning(arena, id));
            if let Some(message) = &warning {
                note(ui, theme, message);
            }
            transition(ui, theme, &mut editor.transition);
            if ui::button("look-apply", &tr!("swatch-time-apply-look"))
                .enabled(warning.is_none())
                .full_width()
                .primary()
                .show(ui, theme)
                .clicked()
            {
                action.edit = keys::apply_look(arena, name, at.time(), editor.transition, false);
            }
            if ui::button("look-base", &tr!("swatch-time-base-look"))
                .enabled(warning.is_none())
                .full_width()
                .show(ui, theme)
                .clicked()
            {
                action.edit = keys::apply_look(arena, name, at.time(), editor.transition, true);
            }
            if ui::button("look-forget", &tr!("swatch-time-forget-look"))
                .full_width()
                .show(ui, theme)
                .clicked()
            {
                action.edit = keys::forget_look(arena, name);
            }
            ui.separator();
        }
        note(
            ui,
            theme,
            &tr!("swatch-time-create-look", frame = at.frame + 1),
        );
        ui::text_field("new-look-name", &mut editor.name)
            .hint(&tr!("swatch-time-name"))
            .label(&tr!("swatch-time-name"))
            .width(ui.available_width().max(0.))
            .show(ui, theme);
        let row = Density::of(ui).control_height();
        ui::ScrollView::vertical("look-members")
            .on(theme.panel)
            .max_height(5. * row)
            .auto_shrink(false, true)
            .show_rows(ui, theme, row, ids.len(), |ui, range| {
                for &id in &ids[range] {
                    let Ok(entry) = arena.get_by_id(id) else {
                        continue;
                    };
                    let checked = editor.group.contains(&id);
                    let rect = ui.allocate_space(vec2(ui.available_width().max(0.), row)).1;
                    let chip = row.min(rect.width() * 0.2);
                    let label =
                        Rect::from_min_max(rect.min, pos2(rect.right() - chip, rect.bottom()));
                    let click = ui::checkbox(("look-include", id), entry.name(), checked)
                        .show_at(ui, label, theme);
                    if click.clicked() {
                        if checked {
                            editor.group.remove(&id);
                        } else {
                            editor.group.insert(id);
                        }
                    }
                    if let Some(value) = keys::sample(arena, id, at.time()) {
                        let block = Rect::from_min_max(pos2(label.right(), rect.top()), rect.max);
                        sue_wm::swatch(ui, block.shrink(1.), rgba(value), theme);
                    }
                }
            });
        let name = editor.name.trim();
        let taken = looks.contains_key(name);
        let ok =
            !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control);
        if taken {
            note(ui, theme, &tr!("swatch-time-name-used"));
        } else if !ok && !name.is_empty() {
            note(ui, theme, &tr!("swatch-time-name-limit"));
        }
        if ui::button(
            "look-save",
            &tr!("swatch-time-save-count", count = editor.group.len()),
        )
        .enabled(ok && !taken && !editor.group.is_empty())
        .full_width()
        .show(ui, theme)
        .clicked()
        {
            let group: Vec<_> = ids
                .iter()
                .copied()
                .filter(|id| editor.group.contains(id))
                .collect();
            action.edit = keys::save_look(arena, &group, name, at.time());
            if action.edit.is_some() {
                action.saved_look = Some(name.to_owned());
            }
        }
    }
}

impl SuePaint {
    pub(super) fn project_color_keys(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        at: ColorFrame,
        theme: &Theme,
    ) {
        let arena = &cx.world.arena;
        let Some(selected) = self.project_colors.selected else {
            return;
        };
        let drawing = self.drawing_color();
        let palette = &mut self.project_colors;
        let ids = &palette.ids;
        let editor = &mut palette.keys;
        let Some(mut i) = ids.iter().position(|&id| id == selected) else {
            return;
        };
        let names: Vec<_> = ids
            .iter()
            .map(|&id| arena.get_by_id(id).map_or("", |e| e.name()))
            .collect();
        let mut action = Action::default();
        ui::ScrollView::vertical("palette-keys")
            .on(theme.panel)
            .show(ui, theme, |ui| {
                ui::dropdown("key-swatch", &mut i, &names)
                    .label(&tr!("swatch-time-color"))
                    .width(ui.available_width().max(0.))
                    .show(ui, theme);
                let id = ids[i];
                let showing = Showing {
                    arena,
                    id,
                    at,
                    theme,
                };
                showing.navigation(ui, &mut action);
                let before = editor.looks;
                segments(
                    ui,
                    theme,
                    "palette-tabs",
                    [tr!("swatch-time-title"), tr!("swatch-time-looks")],
                    &mut editor.looks,
                );
                if editor.looks {
                    if !before && editor.group.is_empty() {
                        editor.group.insert(id);
                    }
                    showing.looks(ui, editor, ids, &mut action);
                } else {
                    showing.key(ui, editor, drawing, &mut action);
                }
            });
        palette.selected = Some(ids[i]);
        if let Some(edit) = action.edit
            && !palette.change(cx, edit)
        {
            return;
        }
        if let Some(name) = action.saved_look {
            palette.keys.chosen = name;
            palette.keys.name.clear();
        }
        if let Some(frame) = action.seek {
            self.go_to_frame(&cx.world.arena, i64::from(frame));
        }
    }
}
