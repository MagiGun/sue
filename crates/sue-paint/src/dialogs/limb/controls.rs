//! Compact inspector with the same controls above and below tablet width.
use super::*;
use crate::dialogs::note;
use egui::{Align, Layout, vec2};
use sue_wm::{
    icons::Icon,
    ui::{self, Density, Space},
};

fn segment(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    labels: &[String],
    active: Option<usize>,
) -> Option<usize> {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), Density::of(ui).control_height()));
    ui::segmented(id, labels, active)
        .full_width()
        .show_at(ui, rect, theme)
        .picked
}

impl Review {
    pub(super) fn layout(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, now: f64) {
        let width = ui.available_width();
        let inspector = theme.space(Space::P48) * 6.;
        let gap = theme.space(Space::P16);
        let wide = width >= inspector * 2. + gap;
        // The dialog host already subtracted its header, buttons and margins.
        // The outer scroll area's clip also bounds the room on rotation.
        let screen = ui.ctx().content_rect();
        let height = ui.available_height().min(ui.clip_rect().height()).floor();
        if wide
            && screen.width() > screen.height()
            && height >= Density::of(ui).control_height() * 4.
            && height < theme.space(Space::P48) * 8.
        {
            self.landscape(ui, theme, arena, now, inspector, height);
        } else if wide {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    egui::Vec2::X * (width - inspector - gap),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme.space(Space::P4);
                        self.work_area(ui, theme, arena, now, true);
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::Vec2::X * inspector,
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme.space(Space::P8);
                        self.inspect(ui, theme, arena);
                    },
                );
            });
        } else {
            self.work_area(ui, theme, arena, now, false);
            self.inspect(ui, theme, arena);
        }
    }

    fn work_area(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, now: f64, wide: bool) {
        self.modes(ui, theme);
        ui.horizontal_wrapped(|ui| {
            self.history_tools(ui, theme);
            self.view_tools(ui, theme);
            self.solo_tool(ui, theme);
        });
        let unit = theme.space(Space::P48);
        let available = ui.ctx().content_rect().height();
        let height = if wide {
            (available * 0.48).clamp(unit * 3.5, unit * 7.)
        } else {
            (available * 0.34).clamp(unit * 2.75, unit * 6.)
        };
        self.canvas(ui, theme, arena, height);
        if !self.draft.release {
            self.transport(ui, theme, now, false);
        }
        self.hints(ui, theme);
    }

    /// A short dialog has room for the proof and one touch-height strip.
    /// Reserve them together so a long inspector, warning or wrapped label
    /// never scrolls the joint handles or timeline behind the footer.
    fn landscape(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        now: f64,
        inspector: f32,
        height: f32,
    ) {
        let row_gap = ui.spacing().item_spacing.y;
        let small = theme.space(Space::P4);
        let gap = theme.space(Space::P8);
        let control = Density::of(ui).control_height();
        let (_, body) = ui.allocate_space(vec2(ui.available_width(), height));
        let column = |ui: &mut Ui, left: f32, width: f32| {
            let rect = egui::Rect::from_min_size(egui::pos2(left, body.top()), vec2(width, height));
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            child.set_clip_rect(ui.clip_rect().intersect(rect));
            child.spacing_mut().item_spacing = vec2(small, small);
            child
        };
        let right = body.right() - inspector;
        let rail = right - gap - control;
        let mut tools = column(ui, rail, control);
        tools.spacing_mut().item_spacing.y = ((height - 4. * control) / 3.)
            .floor()
            .min(theme.space(Space::P16));
        self.view_tools(&mut tools, theme);

        let mut settings = column(ui, right, inspector);
        self.modes(&mut settings, theme);
        let mut stage = column(ui, body.left(), rail - small - body.left());
        let preview = if self.draft.release {
            height
        } else {
            height - control - small
        };
        self.canvas(&mut stage, theme, arena, preview);
        if !self.draft.release {
            self.scrub_row(&mut stage, theme, now);
        }

        let style = settings.spacing().scroll;
        settings.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical()
            .id_salt(("limb-inspector", self.draft.mode as u8, self.draft.release))
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .max_height(settings.available_height())
            .show(&mut settings, |ui| {
                ui.spacing_mut().scroll = style;
                ui.horizontal_wrapped(|ui| {
                    self.history_tools(ui, theme);
                    self.solo_tool(ui, theme);
                });
                self.hints(ui, theme);
                if !self.draft.release {
                    self.transport(ui, theme, now, true);
                }
                ui.spacing_mut().item_spacing = vec2(gap, row_gap);
                self.inspect(ui, theme, arena);
            });
    }

    fn modes(&mut self, ui: &mut Ui, theme: &Theme) {
        let names = [tr!("limb-bind"), tr!("limb-pose"), tr!("preview")];
        let modes = [Mode::Bind, Mode::Pose, Mode::Preview];
        if !self.draft.release
            && let Some(index) = segment(
                ui,
                theme,
                "limb-mode",
                &names,
                modes.iter().position(|&m| m == self.draft.mode),
            )
        {
            self.mode(modes[index]);
        }
    }

    fn history_tools(&mut self, ui: &mut Ui, theme: &Theme) {
        if ui::icon_button("limb-undo", Icon::Undo, &tr!("undo"))
            .enabled(!self.undo.is_empty())
            .show(ui, theme)
            .clicked()
        {
            self.recall(false);
        }
        if ui::icon_button("limb-redo", Icon::Redo, &tr!("redo"))
            .enabled(!self.redo.is_empty())
            .show(ui, theme)
            .clicked()
        {
            self.recall(true);
        }
    }

    fn view_tools(&mut self, ui: &mut Ui, theme: &Theme) {
        if ui::icon_button("limb-hand", Icon::ToolHand, &tr!("limb-pan"))
            .selected(self.pan)
            .enabled(self.draft.mode != Mode::Preview)
            .show(ui, theme)
            .clicked()
        {
            self.pan = !self.pan;
        }
        if ui::icon_button("limb-out", Icon::ZoomOut, &tr!("zoom-out"))
            .show(ui, theme)
            .clicked()
        {
            self.card.zoom(1. / 1.5, egui::Vec2::ZERO);
        }
        if ui::icon_button("limb-in", Icon::ZoomIn, &tr!("zoom-in"))
            .show(ui, theme)
            .clicked()
        {
            self.card.zoom(1.5, egui::Vec2::ZERO);
        }
        if ui::icon_button("limb-fit", Icon::ZoomFit, &tr!("fit"))
            .show(ui, theme)
            .clicked()
        {
            self.card.fit();
            self.pan = false;
        }
    }

    fn solo_tool(&mut self, ui: &mut Ui, theme: &Theme) {
        if ui::checkbox("limb-solo", &tr!("limb-solo"), self.solo)
            .show(ui, theme)
            .clicked()
        {
            self.solo = !self.solo;
            ui.ctx().request_repaint();
        }
    }

    fn hints(&self, ui: &mut Ui, theme: &Theme) {
        let hint = if self.draft.release {
            tr!("limb-release-hint")
        } else if let Some(warning) = &self.warning {
            warning.clone()
        } else if !self.draft.rig.linked() {
            tr!("limb-unlinked")
        } else if self.pan && self.draft.mode != Mode::Preview {
            tr!("limb-pan-help")
        } else if self.clock.is_some() {
            tr!("limb-running")
        } else {
            match self.draft.mode {
                Mode::Bind => match self.draft.placed {
                    0 => tr!("limb-place-1"),
                    1 => tr!("limb-place-2"),
                    2 => tr!("limb-place-3"),
                    _ if !self.draft.ready() => tr!("limb-short"),
                    _ => tr!("limb-bind-help"),
                },
                Mode::Pose => tr!("limb-pose-help"),
                Mode::Preview => tr!("limb-play-help"),
            }
        };
        note(ui, &hint, theme);
        if self.card.hidden {
            note(ui, &tr!("limb-hidden"), theme);
        }
        if self.card.local {
            note(ui, &tr!("limb-local"), theme);
        }
    }

    fn inspect(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let saved = self.draft.rig.saved();
        match self.draft.mode {
            Mode::Bind if !self.draft.release => self.setup(ui, theme, arena),
            Mode::Pose => self.pose_ui(ui, theme),
            Mode::Preview => {
                ui::heading(ui, &tr!("limb-timing"), theme);
                let parts = self.draft.rig.parts();
                let name = arena.get_by_id(parts.upper).map_or("", |e| e.name());
                note(ui, &tr!("limb-track", name = name), theme);
                note(ui, &tr!("limb-keys", count = self.frames().len()), theme);
                note(ui, &tr!("limb-shortcuts"), theme);
            }
            Mode::Bind => {}
        }
        if self.new_timeline {
            note(ui, &tr!("limb-new"), theme);
        }
        if saved
            && self.draft.mode == Mode::Bind
            && ui::checkbox("limb-unbind", &tr!("limb-release"), self.draft.release)
                .show(ui, theme)
                .clicked()
        {
            let before = self.draft.clone();
            self.draft.release = !self.draft.release;
            self.record(before, false);
        }
    }

    fn setup(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        ui::heading(ui, &tr!("limb-parts"), theme);
        let roles = [tr!("limb-upper"), tr!("limb-lower"), tr!("limb-end")];
        let saved = self.draft.rig.saved();
        ui::form_grid(ui, "limb-parts", theme, |form| {
            for (role, label) in roles.iter().enumerate() {
                form.row(label, |ui| {
                    let parts = self.draft.rig.parts();
                    let current = [Some(parts.upper), Some(parts.lower), parts.end];
                    let mut ids = Vec::new();
                    let mut names = Vec::new();
                    if role == 2 {
                        ids.push(None);
                        names.push(tr!("none"));
                    }
                    for (i, &id) in self.draft.rig.choices().iter().enumerate() {
                        if saved && (role == 0) != (id == parts.upper) {
                            continue;
                        }
                        if let Ok(layer) = arena.get_by_id(id) {
                            ids.push(Some(id));
                            names.push(tr!("limb-layer", index = i + 1, name = layer.name()));
                        }
                    }
                    let mut selected = ids
                        .iter()
                        .position(|&id| id == current[role])
                        .unwrap_or_else(|| {
                            ids.push(current[role]);
                            names.push(tr!("limb-missing"));
                            ids.len() - 1
                        });
                    if ui::input::dropdown_wheel_on_focus(ui, |ui| {
                        ui::dropdown(("limb-role", role), &mut selected, &names)
                            .label(label)
                            .enabled(names.len() > 1)
                            .show(ui, theme)
                    })
                    .changed()
                    {
                        let mut next = current;
                        if ids[selected].is_some()
                            && let Some(i) = current.iter().position(|id| *id == ids[selected])
                        {
                            next.swap(i, role);
                        } else {
                            next[role] = ids[selected];
                        }
                        if let [Some(upper), Some(lower), end] = next {
                            let before = self.draft.clone();
                            match self.draft.rig.assign(arena, Parts { upper, lower, end }) {
                                Ok(()) => self.record(before, false),
                                Err(message) => self.warning = Some(message),
                            }
                        } else {
                            self.warning = Some(tr!("limb-conflict"));
                        }
                    }
                });
            }
        });
        note(ui, &tr!("limb-bind-parts"), theme);
        if self.draft.placed > 0 {
            ui::heading(ui, &tr!("limb-joints"), theme);
            self.location(ui, theme, true);
            if ui::button("limb-place", &tr!("limb-restart"))
                .show(ui, theme)
                .clicked()
            {
                let before = self.draft.clone();
                self.draft.placed = 0;
                self.draft.selected = 0;
                self.pan = false;
                self.record(before, false);
            }
        }
        if self.draft.ready()
            && ui::button("limb-start", &tr!("limb-start"))
                .show(ui, theme)
                .clicked()
        {
            self.mode(Mode::Pose);
        }
    }

    fn location(&mut self, ui: &mut Ui, theme: &Theme, bind: bool) {
        let choices = if bind {
            vec![
                (0, tr!("limb-root")),
                (1, tr!("limb-middle")),
                (2, tr!("limb-target")),
            ]
        } else {
            vec![(0, tr!("limb-root")), (2, tr!("limb-target"))]
        };
        let visible = choices.len().min(self.draft.placed);
        let labels = choices[..visible]
            .iter()
            .map(|(_, label)| label.clone())
            .collect::<Vec<_>>();
        let active = choices.iter().position(|(i, _)| *i == self.draft.selected);
        if let Some(index) = segment(ui, theme, "limb-joint", &labels, active) {
            self.draft.selected = choices[index].0;
            ui.ctx().request_repaint();
        }
        let selected = self.draft.selected;
        let mut point = if bind {
            self.draft.rig.rest()[selected]
        } else if selected == 0 {
            self.targets().root
        } else {
            self.targets().goal
        };
        let size = self.draft.rig.size().map(f64::from);
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let available =
                (ui.available_width() - theme.space(Space::P48) - theme.space(Space::P16)) * 0.5;
            for (axis, label) in [tr!("pins-horizontal"), tr!("pins-vertical")]
                .iter()
                .enumerate()
            {
                ui.label(label);
                changed |= ui::number_field(
                    ("limb-axis", axis, selected, bind, self.draft.frame),
                    &mut point[axis],
                )
                .label(label)
                .step(0.25)
                .speed(0.25)
                .decimals(2)
                .width(available.max(theme.space(Space::P48)))
                .range((-4. * size[axis])..=(5. * size[axis]))
                .show(ui, theme)
                .changed();
            }
        });
        if changed {
            self.position(
                selected,
                point,
                !self.planted,
                ui.input(|i| i.pointer.primary_down()),
            );
        }
    }

    fn pose_ui(&mut self, ui: &mut Ui, theme: &Theme) {
        let time = self.time();
        let frame = self.movement_frame() + 1;
        let has_key = self.draft.rig.ease(time).is_some();
        let grouped = ui.input(|i| i.pointer.primary_down());
        ui::heading(
            ui,
            &if has_key {
                tr!("limb-keyed", frame = frame)
            } else {
                tr!("limb-pose-at", frame = frame)
            },
            theme,
        );
        self.location(ui, theme, false);
        if ui::checkbox("limb-plant", &tr!("limb-plant"), self.planted)
            .show(ui, theme)
            .clicked()
        {
            self.planted = !self.planted;
        }
        ui.horizontal_wrapped(|ui| {
            if ui::button("limb-flip", &tr!("limb-flip"))
                .show(ui, theme)
                .clicked()
            {
                self.flip();
            }
            if ui::button("limb-neutral", &tr!("limb-neutral"))
                .show(ui, theme)
                .clicked()
            {
                self.pose(Targets::neutral(self.draft.rig.rest()), false);
            }
        });
        let mut limit = self.draft.rig.max_bend();
        if ui::slider("limb-limit", &mut limit, 0.0..=180.)
            .name(&tr!("limb-limit"))
            .step(1.)
            .decimals(0)
            .suffix("°")
            .show(ui, theme)
            .changed()
        {
            let before = self.draft.clone();
            self.draft.rig.set_max_bend(limit);
            if !self.draft.rig.has_keys() {
                self.draft.rig.key(time, self.targets(), self.ease());
            }
            self.record(before, grouped);
        }
        if let Some(solution) = self.draft.rig.solved(time) {
            let bend = solution.bend.abs().round() as u32;
            note(
                ui,
                &if solution.reached {
                    tr!("limb-reach", bend = bend)
                } else {
                    tr!("limb-limited", bend = bend)
                },
                theme,
            );
        }
        if self.draft.rig.parts().end.is_some() {
            let follow = self.draft.rig.follow();
            if ui::checkbox("limb-follow", &tr!("limb-follow"), follow)
                .show(ui, theme)
                .clicked()
            {
                let before = self.draft.clone();
                self.draft.rig.set_follow(!follow);
                self.record(before, false);
            }
            let mut target = self.targets();
            ui::form_grid(ui, "limb-turn", theme, |form| {
                let label = tr!("limb-turn");
                form.row(&label, |ui| {
                    if ui::number_field(("limb-twist", self.draft.frame), &mut target.twist)
                        .label(&label)
                        .decimals(1)
                        .suffix("°")
                        .speed(0.5)
                        .step(1.)
                        .range(-3600.0..=3600.)
                        .show(ui, theme)
                        .changed()
                    {
                        self.pose(target, grouped);
                    }
                });
            });
        }
        ui::heading(ui, &tr!("limb-timing"), theme);
        let names = [tr!("smooth"), tr!("linear"), tr!("keyframe-hold")];
        let current = Ease::ALL.iter().position(|ease| *ease == self.ease());
        if let Some(n) = segment(ui, theme, "limb-ease", &names, current) {
            self.ease = Ease::ALL[n];
            let before = self.draft.clone();
            if self.draft.rig.set_ease(time, self.ease) {
                self.record(before, false);
            }
        }
        if ui::checkbox("limb-trail", &tr!("limb-trail"), self.trail)
            .show(ui, theme)
            .clicked()
        {
            self.trail = !self.trail;
            ui.ctx().request_repaint();
        }
        note(ui, &tr!("limb-key-help"), theme);
    }
}
