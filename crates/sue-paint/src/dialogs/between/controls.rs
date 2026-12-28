//! A large proof beside the inspector on desktop. On a narrow display
//! the proof, its controls and the inspector share the host's scroll.
use super::{Arena, Mode, Review, marks::widest};
use crate::dialogs::note;
use egui::{Align, Layout, Ui, vec2};
use std::time::Duration;
use sue_picture::anim::between::{MAX_ANCHORS, MAX_OFFSET, Timing};
use sue_wm::{
    Theme,
    icons::Icon,
    ui::{self, Density, Space},
};

impl Review {
    pub(super) fn layout(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let width = ui.available_width();
        let sidebar = theme.space(Space::P48) * 6.;
        let gap = theme.space(Space::P16);
        let wide = width >= sidebar * 2. + gap;
        if wide {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    egui::Vec2::X * (width - sidebar - gap),
                    Layout::top_down(Align::Min),
                    |ui| {
                        self.proof_ui(ui, theme, arena, true);
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::Vec2::X * sidebar,
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme.space(Space::P8);
                        self.inspect(ui, theme, arena);
                    },
                );
            });
        } else {
            self.proof_ui(ui, theme, arena, false);
            self.inspect(ui, theme, arena);
        }
    }

    fn proof_ui(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, wide: bool) {
        let names = [tr!("preview"), tr!("between-match"), tr!("between-bend")];
        let modes = [Mode::Preview, Mode::Match, Mode::Bend];
        let active = modes.iter().position(|mode| *mode == self.mode);
        if let Some(index) = segment(ui, theme, "between-work", &names, active) {
            self.mode = modes[index];
            self.schedule.stop();
            self.card.clear_drag();
            self.last = false;
            self.warning = None;
        }
        let step = theme.space(Space::P48);
        let screen = ui.ctx().content_rect().height();
        let height = if wide {
            (screen * 0.52).clamp(4. * step, 7. * step)
        } else {
            (screen * 0.36).clamp(2.5 * step, 7. * step)
        };
        let now = ui.input(|i| i.time);
        if let Some(next) = self.schedule.advance(now) {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(next));
        }
        self.draw(ui, theme, arena, height);
        match self.mode {
            Mode::Preview => self.transport(ui, theme, now),
            Mode::Match => {
                let first = tr!("between-first-frame", frame = self.plan.start + 1);
                let last = tr!("between-last-frame", frame = self.plan.end + 1);
                if let Some(index) = segment(
                    ui,
                    theme,
                    "between-end",
                    &[first, last],
                    Some(usize::from(self.last)),
                ) {
                    self.last = index == 1;
                    self.warning = None;
                    ui.ctx().request_repaint();
                }
                note(
                    ui,
                    &if self.last {
                        tr!("between-pick-last")
                    } else {
                        tr!("between-pick-first")
                    },
                    theme,
                );
            }
            Mode::Bend => note(ui, &tr!("between-bend-help"), theme),
        }
        if self.plan.ink_layers() != [self.plan.first, self.plan.last] {
            note(ui, &tr!("between-vector-ink-only"), theme);
        }
        if let Some(warning) = &self.warning {
            note(ui, warning, theme);
        }
    }

    fn transport(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        let clock = &mut self.schedule;
        let mut at = f64::from(clock.frame) + 1.;
        if ui::slider(
            "between-time",
            &mut at,
            (f64::from(clock.first) + 1.)..=(f64::from(clock.last) + 1.),
        )
        .name(&tr!("frame"))
        .step(1.)
        .decimals(0)
        .show(ui, theme)
        .changed()
        {
            clock.move_to((at.round() as u32).saturating_sub(1));
            ui.ctx().request_repaint();
        }
        ui.horizontal_wrapped(|ui| {
            if ui::icon_button("between-prev", Icon::FramePrev, &tr!("between-prev"))
                .enabled(clock.frame > clock.first)
                .show(ui, theme)
                .clicked()
            {
                clock.move_to(clock.frame.saturating_sub(1));
                ui.ctx().request_repaint();
            }
            let (icon, action) = if clock.playing() {
                (Icon::Pause, tr!("between-pause"))
            } else {
                (Icon::Play, tr!("play"))
            };
            if ui::icon_button("between-play", icon, &action)
                .show(ui, theme)
                .clicked()
            {
                if clock.playing() {
                    clock.stop();
                } else {
                    clock.play(now);
                }
                ui.ctx().request_repaint();
            }
            if ui::icon_button("between-next", Icon::FrameNext, &tr!("between-next"))
                .enabled(clock.frame < clock.last)
                .show(ui, theme)
                .clicked()
            {
                clock.move_to(clock.frame.saturating_add(1));
                ui.ctx().request_repaint();
            }
            note(
                ui,
                &tr!(
                    "between-readout",
                    frame = clock.frame + 1,
                    progress = (100. * clock.fraction()).round() as u32
                ),
                theme,
            );
        });
    }

    fn inspect(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let name = arena.get_by_id(self.folder).map_or("", |e| e.name());
        ui::heading(
            ui,
            &tr!(
                "between-range",
                name = name,
                first = self.plan.start + 1,
                last = self.plan.end + 1
            ),
            theme,
        );
        let state = |review: &Review| {
            (
                review.schedule.stride,
                review.schedule.timing,
                review.selected,
                review.last,
                review.pair().to,
                review.pair().reverse,
                review.card.dark,
                review.anchor,
                review.warning.is_some(),
            )
        };
        let controls = state(self);
        match self.mode {
            Mode::Preview => self.timing(ui, theme),
            Mode::Match => self.matching(ui, theme),
            Mode::Bend => self.bending(ui, theme),
        }
        if self.mode != Mode::Preview {
            self.corrections(ui, theme, arena);
        }
        if ui::checkbox("between-dark", &tr!("between-dark"), self.card.dark)
            .show(ui, theme)
            .clicked()
        {
            self.card.dark = !self.card.dark;
        }
        if controls != state(self) {
            ui.ctx().request_repaint();
        }
        let count = self.schedule.count();
        let message = if count == 0 {
            tr!("between-empty")
        } else if count > self.schedule.limit {
            tr!("between-limit", max = self.schedule.limit)
        } else if count == 1 {
            tr!("between-one")
        } else {
            tr!("between-count", count = count)
        };
        note(ui, &message, theme);
    }

    fn timing(&mut self, ui: &mut Ui, theme: &Theme) {
        let clock = &mut self.schedule;
        // Keep the common exposure choices within reach above custom timing.
        let labels = [
            tr!("between-ones"),
            tr!("between-twos"),
            tr!("between-threes"),
        ];
        let chosen = (clock.stride <= 3).then_some(clock.stride as usize - 1);
        if let Some(index) = segment(ui, theme, "between-cadence", &labels, chosen) {
            clock.expose(index as u32 + 1);
        }
        ui::form_grid(ui, "between-timing", theme, |form| {
            form.row(&tr!("between-timing"), |ui| {
                let labels = [
                    tr!("between-linear"),
                    tr!("between-in"),
                    tr!("between-out"),
                    tr!("between-both"),
                ];
                let mut index = Timing::ALL
                    .iter()
                    .position(|t| *t == clock.timing)
                    .unwrap_or_default();
                if ui::input::dropdown_wheel_on_focus(ui, |ui| {
                    ui::dropdown("between-timing", &mut index, &labels)
                        .label(&tr!("between-timing"))
                        .show(ui, theme)
                })
                .changed()
                {
                    clock.timing = Timing::ALL[index];
                }
            });
            form.row(&tr!("between-step"), |ui| {
                let mut step = f64::from(clock.stride);
                if ui::number_field("between-step", &mut step)
                    .label(&tr!("between-step"))
                    .range(1.0..=f64::from((clock.last - clock.first - 1).max(3)))
                    .step(1.)
                    .speed(0.125)
                    .decimals(0)
                    .show(ui, theme)
                    .changed()
                {
                    clock.expose(step.round() as u32);
                }
            });
        });
        note(ui, &tr!("between-timing-help"), theme);
        let pairs = self.plan.pairs.len() as u32;
        note(ui, &tr!("between-pairs", count = pairs), theme);
    }

    fn matching(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.plan.pairs.len();
        ui::form_grid(ui, "between-pair", theme, |form| {
            let first = tr!("between-source");
            form.row(&first, |ui| {
                if let Some(index) =
                    number(ui, theme, "between-source", &first, self.selected, count)
                {
                    self.select(index);
                    self.last = false;
                    self.warning = None;
                }
            });
            let last = tr!("between-target");
            form.row(&last, |ui| {
                if let Some(index) =
                    number(ui, theme, "between-target", &last, self.pair().to, count)
                {
                    self.match_to(index);
                    self.last = true;
                }
            });
        });
        if ui::checkbox(
            "between-reverse",
            &tr!("between-reverse"),
            self.pair().reverse,
        )
        .show(ui, theme)
        .clicked()
        {
            self.reverse();
        }
        note(ui, &tr!("between-direction"), theme);
        note(ui, &tr!("between-rematch-help"), theme);
    }

    fn bending(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.plan.pairs.len();
        ui::form_grid(ui, "between-bend-select", theme, |form| {
            let label = tr!("between-source");
            form.row(&label, |ui| {
                if let Some(index) = number(
                    ui,
                    theme,
                    "between-bend-source",
                    &label,
                    self.selected,
                    count,
                ) {
                    self.select(index);
                }
            });
            if let Some(active) = self.anchor {
                let label = tr!("between-point");
                form.row(&label, |ui| {
                    if let Some(index) = number(
                        ui,
                        theme,
                        "between-handle",
                        &label,
                        active,
                        self.pair().anchors.len(),
                    ) {
                        self.anchor = Some(index);
                    }
                });
            }
        });
        let dot = self.plan.dot_pair(self.selected);
        ui.horizontal_wrapped(|ui| {
            let count = self.pair().anchors.len();
            let u = widest(&self.pair().anchors);
            if ui::button("between-add", &tr!("between-add"))
                .enabled(u.is_some() && count < MAX_ANCHORS && (!dot || count == 0))
                .show(ui, theme)
                .clicked()
                && let Some(u) = u
            {
                self.add_at(u);
            }
            if ui::button("between-remove", &tr!("remove"))
                .enabled(self.anchor.is_some())
                .show(ui, theme)
                .clicked()
                && let Some(index) = self.anchor
            {
                self.remove(index);
            }
        });
        if let Some(index) = self.anchor {
            let mut anchor = self.pair().anchors[index];
            let before = anchor;
            let mut first = anchor.from * 100.;
            let mut last = anchor.to * 100.;
            let [mut dx, mut dy] = anchor.offset;
            ui::form_grid(ui, "between-proportions", theme, |form| {
                for (id, label, value, range, unit) in [
                    ("u", tr!("between-from"), &mut first, 0.0..=100.0, "%"),
                    ("v", tr!("between-to"), &mut last, 0.0..=100.0, "%"),
                    (
                        "x",
                        tr!("between-x"),
                        &mut dx,
                        -MAX_OFFSET..=MAX_OFFSET,
                        " px",
                    ),
                    (
                        "y",
                        tr!("between-y"),
                        &mut dy,
                        -MAX_OFFSET..=MAX_OFFSET,
                        " px",
                    ),
                ] {
                    if (dot
                        || (self.plan.loop_pair(self.selected)
                            && (before.from == 0. || before.from == 1.)))
                        && matches!(id, "u" | "v")
                    {
                        continue;
                    }
                    form.row(&label, |ui| {
                        let mut n = f64::from(*value);
                        if ui::number_field(("between-detail", id, index, self.selected), &mut n)
                            .label(&label)
                            .range(f64::from(*range.start())..=f64::from(*range.end()))
                            .decimals(1)
                            .step(0.1)
                            .speed(0.5)
                            .suffix(unit)
                            .show(ui, theme)
                            .changed()
                        {
                            *value = n as f32;
                        }
                    });
                }
            });
            if first != before.from * 100. {
                anchor.from = first / 100.;
            }
            if last != before.to * 100. {
                anchor.to = last / 100.;
            }
            anchor.offset = [dx, dy];
            if anchor != before {
                self.adjust(index, anchor, true);
                ui.ctx().request_repaint();
            }
        }
    }

    fn corrections(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        ui.horizontal_wrapped(|ui| {
            if ui::button("between-undo", &tr!("undo"))
                .enabled(!self.undo.is_empty())
                .show(ui, theme)
                .clicked()
            {
                self.recall();
                self.warning = None;
                ui.ctx().request_repaint();
            }
            if ui::button("between-reset", &tr!("between-reset"))
                .show(ui, theme)
                .clicked()
                && let Ok(fresh) =
                    super::between::plan(arena, self.picture, self.folder, self.plan.start)
                && fresh.pairs != self.plan.pairs
            {
                self.remember(None);
                if let Some(last) = self.undo.last_mut() {
                    last.extend(
                        self.plan
                            .pairs
                            .iter()
                            .filter(|p| p.from != self.selected)
                            .cloned(),
                    );
                }
                self.plan = fresh;
                self.anchor = (!self.pair().anchors.is_empty()).then_some(0);
                self.card.changed();
                self.warning = None;
                ui.ctx().request_repaint();
            }
        });
    }
}

fn number(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    label: &str,
    index: usize,
    count: usize,
) -> Option<usize> {
    let mut n = (index + 1) as f64;
    ui::number_field(id, &mut n)
        .label(label)
        .range(1.0..=count as f64)
        .step(1.)
        .speed(0.1)
        .decimals(0)
        .enabled(count > 1)
        .show(ui, theme)
        .changed()
        .then(|| n.round() as usize - 1)
}

fn segment(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    labels: &[String],
    active: Option<usize>,
) -> Option<usize> {
    let height = Density::of(ui).control_height();
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), height));
    ui::segmented(id, labels, active)
        .full_width()
        .show_at(ui, rect, theme)
        .picked
}
