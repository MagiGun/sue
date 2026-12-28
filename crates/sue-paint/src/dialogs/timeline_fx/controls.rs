//! Stage order is global for the layer. Values and interpolation belong to
//! the selected effect at the frame under the scrubber.

use super::*;
use egui::{RichText, Ui};
use sue_wm::icons::Icon;

pub(super) fn caption(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(theme.text_font(wm::TextRole::Caption))
                .color(theme.text_muted()),
        )
        .wrap(),
    );
}

pub(super) fn title(kind: Kind) -> String {
    match kind {
        Kind::Glow => tr!("glow"),
        Kind::Shadow => tr!("drop-shadow"),
        Kind::Blur => tr!("gaussian-blur"),
        Kind::Color => tr!("timeline-fx-color"),
    }
}

fn setting(kind: Kind, i: usize) -> String {
    match (kind, i) {
        (Kind::Glow, 0) => tr!("strength"),
        (Kind::Shadow, 0) => tr!("opacity"),
        (Kind::Shadow, 1) => tr!("offset-x"),
        (Kind::Shadow, 2) => tr!("offset-y"),
        (Kind::Shadow, _) => tr!("blur"),
        (Kind::Color, 0) => tr!("hue"),
        (Kind::Color, 1) => tr!("saturation"),
        (Kind::Color, _) => tr!("timeline-fx-lightness"),
        _ => tr!("radius"),
    }
}

fn unit(kind: Kind, i: usize) -> &'static str {
    match (kind, i) {
        (Kind::Color, 0) => "°",
        (Kind::Glow | Kind::Shadow, 0) | (Kind::Color, _) => "%",
        _ => " px",
    }
}

impl Form {
    pub(crate) fn ui(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> Outcome {
        if !self.current(arena) {
            caption(ui, theme, &tr!("timeline-fx-changed"));
            return Outcome::Invalid;
        }
        let narrow = ui.available_width() < 485.;
        let short = ui.ctx().content_rect().height() < 465.;
        if narrow || short {
            self.compact(ui, theme, arena, short && !narrow);
        } else {
            self.heading(ui, theme, arena);
            self.scrub(ui, theme, false);
            ui.columns(2, |cols| {
                self.proof(&mut cols[0], theme, arena, None);
                self.route(&mut cols[1], theme);
            });
            self.parameters(ui, theme);
        }
        if crate::doc::is_folder(arena, self.layer)
            && crate::doc::folder_blend(arena, self.layer) == sue_model::BlendMode::Through
        {
            caption(ui, theme, &tr!("timeline-fx-through"));
        }
        Outcome::Open
    }

    pub(super) fn heading(&self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let name = arena.get_by_id(self.layer).map_or("", |e| e.name());
        let heading = tr!("timeline-fx-heading", name = name);
        ui.add(
            egui::Label::new(
                RichText::new(heading)
                    .font(theme.text_font(wm::TextRole::BodyStrong))
                    .color(theme.text),
            )
            .truncate(),
        );
    }

    pub(super) fn scrub(&mut self, ui: &mut Ui, theme: &Theme, compact: bool) {
        let mut at = f64::from(self.frame + 1);
        let label = tr!("timeline-fx-position", count = self.length);
        if wm::slider("fx-frame", &mut at, 1.0..=f64::from(self.length.max(2)))
            .label(&label)
            .label_width((ui.available_width() * 0.48).min(theme.space(wm::Space::P8) * 16.))
            .step(1.)
            .enabled(self.length > 1)
            .show(ui, theme)
            .changed()
        {
            self.frame = (at.round() as u32).clamp(1, self.length) - 1;
            ui.ctx().request_repaint();
        }
        if self.draft.stages().is_empty() {
            return;
        }
        let prev = self.seek_key(false);
        let next = self.seek_key(true);
        let i = self.selection;
        let time = self.time();
        let times = self.draft.stages()[i].times();
        let on_key = times.binary_search(&time).is_ok();
        ui.horizontal_wrapped(|ui| {
            for (id, icon, label, to) in [
                ("prev", Icon::FramePrev, tr!("timeline-fx-previous"), prev),
                ("next", Icon::FrameNext, tr!("timeline-fx-next"), next),
            ] {
                let response = if compact {
                    wm::icon_button(("fx-seek", id), icon, &label)
                        .enabled(to.is_some())
                        .show(ui, theme)
                } else {
                    wm::button(("fx-seek", id), &label)
                        .enabled(to.is_some())
                        .show(ui, theme)
                };
                if response.clicked()
                    && let Some(at) = to
                {
                    self.frame = at;
                    ui.ctx().request_repaint();
                }
            }
            let label = if on_key {
                tr!("delete-keyframe")
            } else {
                tr!("add-keyframe")
            };
            if wm::button("fx-key", &label).show(ui, theme).clicked() {
                if on_key {
                    self.draft.delete_key(i, time);
                    self.select(i);
                } else if let Some(stage) = self.draft.stage_mut(i) {
                    stage.key(time, &stage.values(time), stage.ease(time));
                }
                self.compare = false;
                ui.ctx().request_repaint();
            }
            let frames = times
                .iter()
                .take(8)
                .map(|&t| (anim::frame_index(t, self.rate) + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let text = if times.len() > 8 {
                tr!(
                    "timeline-fx-more-keys",
                    frames = frames,
                    count = times.len()
                )
            } else {
                tr!("timeline-fx-keys", frames = frames)
            };
            if !compact || self.stack_open {
                caption(ui, theme, &text);
            }
        });
    }

    pub(super) fn route(&mut self, ui: &mut Ui, theme: &Theme) {
        let available: Vec<_> = Kind::ALL
            .into_iter()
            .filter(|kind| {
                !self
                    .draft
                    .stages()
                    .iter()
                    .any(|stage| stage.kind() == *kind)
            })
            .collect();
        let mut change = false;
        if !available.is_empty() {
            let names: Vec<_> = available.iter().copied().map(title).collect();
            self.add = self.add.min(names.len() - 1);
            ui.horizontal(|ui| {
                wm::dropdown("fx-new", &mut self.add, &names)
                    .label(&tr!("timeline-fx-effect"))
                    .width((ui.available_width() - 84.).max(80.))
                    .show(ui, theme);
                if wm::button("fx-add", &tr!("timeline-fx-add"))
                    .show(ui, theme)
                    .clicked()
                {
                    self.selection = self.draft.add(available[self.add], self.time());
                    self.stack_open = false;
                    self.add = 0;
                    change = true;
                }
            });
        }
        if self.draft.stages().is_empty() {
            caption(ui, theme, &tr!("timeline-fx-start"));
            return;
        }
        for i in 0..self.draft.stages().len() {
            let Some(stage) = self.draft.stage_mut(i) else {
                continue;
            };
            let name = title(stage.kind());
            let label = format!("{}. {}", i + 1, name);
            ui.horizontal(|ui| {
                let flag = if stage.enabled { tr!("on") } else { tr!("off") };
                if wm::checkbox(("fx-enable", i), &flag, stage.enabled)
                    .show(ui, theme)
                    .clicked()
                {
                    stage.enabled = !stage.enabled;
                    change = true;
                }
                if wm::toggle_button(("fx-stage", i), &label, self.selection == i)
                    .show(ui, theme)
                    .clicked()
                {
                    self.selection = i;
                    ui.ctx().request_repaint();
                }
            });
        }
        let index = self.selection;
        ui.horizontal_wrapped(|ui| {
            for (name, icon, to, label) in [
                (
                    "earlier",
                    Icon::ArrowUp,
                    index.checked_sub(1),
                    tr!("timeline-fx-up"),
                ),
                (
                    "later",
                    Icon::ArrowDown,
                    (index + 1 < self.draft.stages().len()).then_some(index + 1),
                    tr!("timeline-fx-down"),
                ),
            ] {
                if wm::icon_button(("fx-order", name), icon, &label)
                    .enabled(to.is_some())
                    .show(ui, theme)
                    .on_hover_text(&label)
                    .clicked()
                    && let Some(at) = to
                {
                    self.draft.swap(index, at);
                    self.selection = at;
                    change = true;
                }
            }
            if wm::button("fx-remove", &tr!("remove"))
                .icon(Icon::Delete)
                .show(ui, theme)
                .clicked()
            {
                self.draft.remove(index);
                self.select(index);
                change = true;
            }
        });
        if change {
            self.compare = false;
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn parameters(&mut self, ui: &mut Ui, theme: &Theme) {
        let time = self.time();
        let Some(stage) = self.draft.stage_mut(self.selection) else {
            return;
        };
        let kind = stage.kind();
        let mut values = stage.values(time);
        let mut changed = false;
        let mut ease = Ease::ALL
            .iter()
            .position(|&e| e == stage.ease(time))
            .unwrap_or(1);
        wm::form_grid(ui, "fx-parameters", theme, |grid| {
            grid.section(&title(kind));
            grid.row(&tr!("timeline-fx-easing"), |ui| {
                let names = [
                    tr!("keyframe-smooth"),
                    tr!("keyframe-linear"),
                    tr!("keyframe-hold"),
                ];
                changed |= wm::dropdown("fx-ease", &mut ease, &names)
                    .label(&tr!("timeline-fx-easing"))
                    .show(ui, theme)
                    .changed();
            });
            let n = kind.sliders();
            for (i, p) in kind.params()[..n].iter().enumerate() {
                let label = setting(kind, i);
                grid.row(&label, |ui| {
                    changed |= wm::slider(p.name, &mut values[i], p.low..=p.high)
                        .name(&label)
                        .step(0.5)
                        .decimals(1)
                        .suffix(unit(kind, i))
                        .show(ui, theme)
                        .changed();
                });
            }
            if values.len() == n + 3 {
                grid.row(&tr!("color"), |ui| {
                    let mut rgba = [
                        values[n].round() as u8,
                        values[n + 1].round() as u8,
                        values[n + 2].round() as u8,
                        255,
                    ];
                    if sue_wm::color_button(
                        ui,
                        ("timeline-fx-color", kind as i64),
                        &mut rgba,
                        false,
                        theme,
                    )
                    .changed
                    {
                        for (v, byte) in values[n..].iter_mut().zip(rgba) {
                            *v = f64::from(byte);
                        }
                        changed = true;
                    }
                });
            }
        });
        if changed {
            stage.key(time, &values, Ease::ALL[ease]);
            self.compare = false;
            ui.ctx().request_repaint();
        }
        caption(ui, theme, &tr!("timeline-fx-edit-help"));
    }
}
