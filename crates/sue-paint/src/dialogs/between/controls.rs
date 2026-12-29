//! A large proof beside the inspector on desktop. On a narrow display
//! the proof, its controls and the inspector share the host's scroll.
use super::{Arena, Mode, Review, Schedule, marks::widest};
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
                        self.inspect(ui, theme, arena, true);
                    },
                );
            });
        } else {
            self.proof_ui(ui, theme, arena, false);
            self.inspect(ui, theme, arena, false);
        }
    }

    fn proof_ui(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, wide: bool) {
        let names = [tr!("preview"), tr!("between-match"), tr!("between-bend")];
        let modes = [Mode::Preview, Mode::Match, Mode::Bend];
        let active = modes.iter().position(|mode| *mode == self.mode);
        if let Some(index) = segment(ui, theme, "between-work", &names, active) {
            self.mode = modes[index];
            self.pending = None;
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
            Mode::Preview => self.schedule.transport(ui, theme, now),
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
                // Keep Unpair and Undo at the same height as the selected
                // side changes, above any wrapping instructions on a phone.
                if !wide {
                    self.corrections(ui, theme, arena);
                }
                note(
                    ui,
                    &if self.last && self.plan.has_extras() {
                        tr!("between-choose-partner")
                    } else if self.last {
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

    fn inspect(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, wide: bool) {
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
                review.pending,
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
            Mode::Match => {
                if wide {
                    self.corrections(ui, theme, arena);
                }
                self.matching(ui, theme);
            }
            Mode::Bend => self.bending(ui, theme),
        }
        if self.mode == Mode::Bend {
            self.corrections(ui, theme, arena);
        }
        if self.plan.has_extras() && self.mode != Mode::Bend {
            self.extra_ink(ui, theme);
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
        self.schedule.limit = self.plan.frame_limit(arena) as u32;
        self.schedule.summary(ui, theme);
    }

    fn timing(&mut self, ui: &mut Ui, theme: &Theme) {
        self.schedule.timing(ui, theme);
        let pairs = self.plan.pairs.len() as u32;
        note(ui, &tr!("between-pairs", count = pairs), theme);
    }

    fn extra_ink(&mut self, ui: &mut Ui, theme: &Theme) {
        let [first, last] = self.plan.stroke_counts();
        let paired = self.plan.pairs.len();
        note(
            ui,
            &tr!(
                "between-extra-count",
                first = first - paired,
                last = last - paired
            ),
            theme,
        );
        if self.mode == Mode::Match {
            note(ui, &tr!("between-free-strokes"), theme);
            return;
        }
        let mut percent = f64::from(self.plan.switch_at) * 100.;
        let label = tr!("between-switch");
        note(ui, &label, theme);
        if ui::slider("between-switch", &mut percent, 0.0..=100.0)
            .name(&label)
            .suffix("%")
            .step(1.)
            .decimals(0)
            .show(ui, theme)
            .changed()
        {
            self.plan.switch_at = (percent / 100.) as f32;
            self.schedule.stop();
            self.card.changed();
            ui.ctx().request_repaint();
        }
        if ui::checkbox("between-follow", &tr!("between-follow"), self.plan.follow)
            .show(ui, theme)
            .clicked()
        {
            self.plan.follow = !self.plan.follow;
            self.schedule.stop();
            self.card.changed();
            ui.ctx().request_repaint();
        }
        note(ui, &tr!("between-extra-help"), theme);
    }

    fn matching(&mut self, ui: &mut Ui, theme: &Theme) {
        let [first_count, last_count] = self.plan.stroke_counts();
        ui::form_grid(ui, "between-pair", theme, |form| {
            let first = tr!("between-source");
            form.row(&first, |ui| {
                if let Some(index) = number(
                    ui,
                    theme,
                    "between-source",
                    &first,
                    self.source(),
                    first_count,
                ) {
                    self.select_source(index);
                    self.last = self.pending.is_some();
                }
            });
            let last = tr!("between-target");
            form.row(&last, |ui| {
                let target = if self.pending.is_some() {
                    // Zero is an empty selection. Even when the last key
                    // has one line the artist must be able to pick it.
                    let mut n = 0.;
                    ui::number_field("between-pending-target", &mut n)
                        .label(&last)
                        .range(0.0..=last_count as f64)
                        .step(1.)
                        .speed(0.1)
                        .decimals(0)
                        .show(ui, theme)
                        .changed()
                        .then(|| n.round() as usize)
                        .and_then(|n| n.checked_sub(1))
                } else {
                    number(
                        ui,
                        theme,
                        "between-target",
                        &last,
                        self.pair().to,
                        last_count,
                    )
                };
                if let Some(index) = target {
                    self.match_to(index);
                    self.last = true;
                }
            });
        });
        if self.pending.is_some() {
            note(ui, &tr!("between-join-help"), theme);
            return;
        }
        ui.horizontal_wrapped(|ui| {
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
        });
        if self.plan.pairs.len() == 1 {
            note(ui, &tr!("between-keep-match"), theme);
        } else {
            note(ui, &tr!("between-unpair-help"), theme);
        }
        note(ui, &tr!("between-direction"), theme);
    }

    fn bending(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.plan.pairs.len();
        ui::form_grid(ui, "between-bend-select", theme, |form| {
            let label = if self.plan.has_extras() {
                tr!("between-pair-number")
            } else {
                tr!("between-source")
            };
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
        if self.plan.has_extras() {
            note(
                ui,
                &tr!(
                    "between-pair-ids",
                    first = self.pair().from + 1,
                    last = self.pair().to + 1
                ),
                theme,
            );
        }
        let dot = self.plan.dot_pair(self.pair().from);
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
                        || (self.plan.loop_pair(self.pair().from)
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
            if self.mode == Mode::Match
                && ui::button("between-unpair", &tr!("between-unpair"))
                    .enabled(self.pending.is_none() && self.plan.pairs.len() > 1)
                    .show(ui, theme)
                    .clicked()
            {
                self.unpair();
                ui.ctx().request_repaint();
            }
            if ui::button("between-undo", &tr!("undo"))
                .enabled(!self.undo.is_empty())
                .show(ui, theme)
                .clicked()
            {
                self.recall();
                ui.ctx().request_repaint();
            }
            if ui::button("between-reset", &tr!("between-reset"))
                .show(ui, theme)
                .clicked()
            {
                self.reset_matches(arena);
                ui.ctx().request_repaint();
            }
        });
    }
}

impl Schedule {
    pub(super) fn transport(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        let clock = self;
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

    pub(super) fn summary(&self, ui: &mut Ui, theme: &Theme) {
        let count = self.count();
        let message = if count == 0 {
            tr!("between-empty")
        } else if count > self.limit {
            tr!("between-limit", max = self.limit)
        } else if count == 1 {
            tr!("between-one")
        } else {
            tr!("between-count", count = count)
        };
        note(ui, &message, theme);
    }

    pub(super) fn timing(&mut self, ui: &mut Ui, theme: &Theme) {
        let clock = self;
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
    }
}

pub(super) fn number(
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

pub(super) fn segment(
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
