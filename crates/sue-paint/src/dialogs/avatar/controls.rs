//! The same rig inspector on every screen. The portrait stays still as
//! individual groups of settings scroll, even in phone landscape.
use super::*;
use egui::{Align, Layout, Rect, Vec2, vec2};
use sue_wm::{
    icons::Icon,
    ui::{self, Density, Space},
};

pub(super) fn segment(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    labels: &[String],
    selected: Option<usize>,
) -> Option<usize> {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), Density::of(ui).control_height()));
    ui::segmented(id, labels, selected)
        .full_width()
        .show_at(ui, rect, theme)
        .picked
}

pub(super) fn choice(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    selected: &mut usize,
    labels: &[String],
) -> bool {
    ui::input::dropdown_wheel_on_focus(ui, |ui| {
        let current = labels.get(*selected).map_or("", String::as_str);
        ui::dropdown(id, selected, labels)
            .label(current)
            .width(ui.available_width())
            .enabled(labels.len() > 1)
            .show(ui, theme)
    })
    .changed()
}

pub(super) fn slider(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    label: &str,
    value: &mut f32,
    range: [f32; 2],
    precision: usize,
) -> bool {
    let mut n = f64::from(*value);
    let step = 10.0_f64.powi(-(precision as i32));
    let changed = ui::slider(id, &mut n, f64::from(range[0])..=f64::from(range[1]))
        .label(label)
        .label_width((ui.available_width() * 0.48).min(theme.space(Space::P48) * 2.75))
        .step(step)
        .decimals(precision)
        .show(ui, theme)
        .changed();
    if changed {
        *value = n as f32;
    }
    changed
}

fn section(ui: &mut Ui, r: Rect, key: &str) -> Ui {
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(key)
            .max_rect(r)
            .layout(Layout::top_down(Align::Min)),
    );
    inner.set_clip_rect(r.intersect(ui.clip_rect()));
    inner
}

impl Review {
    pub(super) fn layout(&mut self, ui: &mut Ui, theme: &Theme, a: &Arena, now: f64) {
        let w = ui.available_width();
        let h = ui.available_height().min(ui.clip_rect().height()).floor();
        let unit = Density::of(ui).control_height();
        let gap = theme.space(Space::P8);
        let (_, body) = ui.allocate_space(vec2(w, h.max(4. * unit + gap)));
        let wide =
            w > theme.space(Space::P48) * 11. || w > h * 1.6 && w >= theme.space(Space::P48) * 9.;
        let mut stage = body;
        let mut panel = body;
        if wide {
            let width =
                (w * 0.38).clamp(theme.space(Space::P48) * 5.5, theme.space(Space::P48) * 7.5);
            panel.min.x = body.right() - width;
            stage.max.x = panel.left() - gap;
        } else {
            let height = (h * 0.51).min(h - unit * 3. - gap).max(unit * 2.);
            stage.max.y = stage.top() + height;
            panel.min.y = stage.bottom() + gap;
        }
        let mut tools = section(ui, panel, "avatar-tools");
        let pages = [
            tr!("avatar-pose"),
            tr!("avatar-parts"),
            tr!("avatar-warp"),
            tr!("avatar-motion"),
            tr!("export"),
        ];
        if let Some(i) = segment(
            &mut tools,
            theme,
            "avatar-pages",
            &pages,
            Some(self.page as usize),
        ) {
            self.go([
                Page::Pose,
                Page::Parts,
                Page::Warp,
                Page::Motion,
                Page::Export,
            ][i]);
        }
        let mut proof = section(ui, stage, "avatar-proof");
        proof.spacing_mut().item_spacing.x = theme.space(Space::P2);
        proof.spacing_mut().item_spacing.y = theme.space(Space::P4);
        self.toolbar(&mut proof, theme);
        let caption = wide && proof.available_height() >= theme.space(Space::P48) * 7.;
        let height = proof.available_height() - if caption { unit + gap } else { 0. };
        self.stage(&mut proof, theme, now, height.max(unit));
        if caption {
            let tip = match self.page {
                Page::Pose => tr!("avatar-tip-pose"),
                Page::Parts => tr!("avatar-tip-parts"),
                Page::Warp => tr!("avatar-tip-warp"),
                Page::Motion => tr!("avatar-tip-motion"),
                Page::Export => tr!("avatar-tip-export"),
            };
            note(&mut proof, &tip, theme);
        }
        // Keep the file action in reach while options scroll on small
        // screens. Leave one full row for the settings above it. Tall
        // inspectors can keep the button next to the selected options.
        let available = tools.available_height().max(0.);
        let pinned =
            self.page == Page::Export && (2. * unit + gap..13. * unit).contains(&available);
        let action = pinned.then(|| {
            let mut row = panel;
            row.min.y = row.max.y - unit;
            section(ui, row, "avatar-write-row")
        });
        let settings_height = if pinned {
            available - unit - gap
        } else {
            available
        };
        let scroll = tools.spacing().scroll;
        tools.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical()
            .id_salt(("avatar-inspect", self.page as usize))
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .max_height(settings_height)
            .show(&mut tools, |ui| {
                ui.spacing_mut().scroll = scroll;
                ui.spacing_mut().item_spacing.x = theme.space(Space::P4);
                ui.spacing_mut().item_spacing.y = theme.space(Space::P4);
                if let Some(msg) = self.message.as_ref().or(self.cache.error.as_ref()) {
                    note(ui, msg, theme);
                }
                match self.page {
                    Page::Pose => self.pose_panel(ui, theme, now),
                    Page::Parts => self.parts_panel(ui, theme, a),
                    Page::Warp => self.warp_panel(ui, theme),
                    Page::Motion => self.motion_panel(ui, theme, now),
                    Page::Export => self.export_panel(ui, theme, action),
                }
            });
    }

    fn toolbar(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.horizontal(|ui| {
            if ui::icon_button("avatar-undo", Icon::Undo, &tr!("undo"))
                .enabled(!self.undo.is_empty())
                .show(ui, theme)
                .clicked()
            {
                self.recall(false);
            }
            if ui::icon_button("avatar-redo", Icon::Redo, &tr!("redo"))
                .enabled(!self.redo.is_empty())
                .show(ui, theme)
                .clicked()
            {
                self.recall(true);
            }
            if ui::icon_button("avatar-hand", Icon::ToolHand, &tr!("avatar-pan"))
                .selected(self.pan)
                .show(ui, theme)
                .clicked()
            {
                self.pan = !self.pan;
            }
            if ui::icon_button("avatar-out", Icon::ZoomOut, &tr!("zoom-out"))
                .show(ui, theme)
                .clicked()
            {
                self.canvas.zoom(1. / 1.4, Vec2::ZERO);
            }
            if ui::icon_button("avatar-in", Icon::ZoomIn, &tr!("zoom-in"))
                .show(ui, theme)
                .clicked()
            {
                self.canvas.zoom(1.4, Vec2::ZERO);
            }
            if ui::icon_button("avatar-fit", Icon::ZoomFit, &tr!("fit"))
                .show(ui, theme)
                .clicked()
            {
                self.canvas.fit();
                self.pan = false;
            }
        });
    }

    fn pose_panel(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        self.gestures(ui, theme);
        ui.horizontal_wrapped(|ui| {
            let playing = self.performance.is_some();
            let title = if playing {
                tr!("avatar-stop")
            } else {
                tr!("avatar-play")
            };
            if ui::button("avatar-playing", &title)
                .enabled(self.cache.studio.is_some())
                .show(ui, theme)
                .clicked()
            {
                self.toggle(now);
            }
            if ui::checkbox("avatar-talk", &tr!("avatar-talk"), self.speak)
                .show(ui, theme)
                .clicked()
            {
                self.speak = !self.speak;
                if !playing {
                    self.toggle(now);
                }
            }
            if playing
                && ui::button("avatar-hold", &tr!("avatar-hold"))
                    .show(ui, theme)
                    .clicked()
            {
                self.set_pose(self.pose(now));
            }
        });
        self.pose_controls(ui, theme, self.rig.pose);
        self.presets(ui, theme);
    }
    pub(super) fn gestures(&mut self, ui: &mut Ui, theme: &Theme) {
        let gestures = [tr!("avatar-turn"), tr!("avatar-look"), tr!("avatar-tilt")];
        if let Some(i) = segment(
            ui,
            theme,
            "avatar-gesture",
            &gestures,
            Some(self.gesture as usize),
        ) {
            self.gesture = [Gesture::Turn, Gesture::Look, Gesture::Tilt][i];
            self.pan = false;
        }
    }
    pub(super) fn pose_controls(&mut self, ui: &mut Ui, theme: &Theme, pose: Pose) {
        let styles = Expression::ALL;
        for (row, expr) in styles.chunks(3).enumerate() {
            let labels: Vec<_> = expr.iter().map(|x| x.label()).collect();
            let active = expr.iter().position(|e| Pose::expression(*e) == pose);
            if let Some(i) = segment(
                ui,
                theme,
                if row == 0 {
                    "avatar-emotes"
                } else {
                    "avatar-emotes2"
                },
                &labels,
                active,
            ) {
                self.set_pose(Pose::expression(expr[i]));
            }
        }
        if ui::checkbox("avatar-linked", &tr!("avatar-linked"), self.mirror)
            .show(ui, theme)
            .clicked()
        {
            self.mirror = !self.mirror;
        }
        for ch in Channel::ALL {
            let pair = match ch {
                Channel::BlinkL => Some(Channel::BlinkR),
                Channel::BrowL => Some(Channel::BrowR),
                _ => None,
            };
            if self.mirror && matches!(ch, Channel::BrowR | Channel::BlinkR) {
                continue;
            }
            let name = match ch {
                Channel::BlinkL if self.mirror => tr!("avatar-blink"),
                Channel::BrowL if self.mirror => tr!("avatar-brows"),
                _ => ch.label(),
            };
            let mut n = pose.get(ch);
            let values = ch.axis();
            let max = values[values.len() - 1];
            if slider(
                ui,
                theme,
                ch.id(),
                &name,
                &mut n,
                [values[0], max],
                if max > 1. { 1 } else { 2 },
            ) {
                let mut next = pose.with(ch, n);
                if self.mirror
                    && let Some(other) = pair
                {
                    next.set(other, n);
                }
                self.set_pose(next);
            }
        }
    }
    fn presets(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.rig.expressions.len();
        self.selected_preset = self.selected_preset.min(count.saturating_sub(1));
        super::super::label(ui, &tr!("avatar-saved"), theme);
        if count > 0 {
            let names: Vec<_> = self
                .rig
                .expressions
                .iter()
                .map(|(s, _)| s.clone())
                .collect();
            if choice(
                ui,
                theme,
                "avatar-presets",
                &mut self.selected_preset,
                &names,
            ) {
                self.set_pose(self.rig.expressions[self.selected_preset].1);
            }
            ui.horizontal_wrapped(|ui| {
                if ui::button("avatar-use", &tr!("avatar-recall"))
                    .show(ui, theme)
                    .clicked()
                {
                    self.set_pose(self.rig.expressions[self.selected_preset].1);
                }
                if ui::button("avatar-update", &tr!("avatar-update"))
                    .show(ui, theme)
                    .clicked()
                {
                    let current = self.rig.pose;
                    Arc::make_mut(&mut self.rig).expressions[self.selected_preset].1 = current;
                }
                if ui::button("avatar-delete", &tr!("delete"))
                    .show(ui, theme)
                    .clicked()
                {
                    Arc::make_mut(&mut self.rig)
                        .expressions
                        .remove(self.selected_preset);
                }
            });
        }
        ui::text_field("avatar-expression", &mut self.preset_name)
            .label(&tr!("avatar-expression-name"))
            .show(ui, theme);
        let name = self.preset_name.trim();
        let available = !name.is_empty()
            && name.chars().count() <= 80
            && !name.chars().any(char::is_control)
            && self.rig.expressions.len() < sue_picture::avatar::MAX_EXPRESSIONS
            && !self.rig.expressions.iter().any(|(n, _)| n == name);
        if ui::button("avatar-add-expression", &tr!("avatar-add-expression"))
            .enabled(available)
            .full_width()
            .show(ui, theme)
            .clicked()
        {
            let current = self.rig.pose;
            self.selected_preset = self.rig.expressions.len();
            Arc::make_mut(&mut self.rig)
                .expressions
                .push((name.to_owned(), current));
            self.preset_name.clear();
        }
    }
}
