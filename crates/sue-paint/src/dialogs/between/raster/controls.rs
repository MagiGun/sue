//! The same schedule and transport as vector inbetweens. Two keys share
//! the proof on a wide display. A phone switches them in the same space.

use super::*;
use egui::{Align, Layout, Rect, pos2, vec2};
use std::time::Duration;
use sue_wm::{
    icons::Icon,
    ui::{self as wm, Density, Space, TextRole},
};

fn button(ui: &mut Ui, theme: &Theme, id: &str, label: &str, enabled: bool) -> bool {
    wm::button(id, label)
        .enabled(enabled)
        .show(ui, theme)
        .clicked()
}

impl Review {
    pub(super) fn layout(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        self.error = None;
        let width = ui.available_width().max(1.);
        let height = ui
            .available_height()
            .min(ui.clip_rect().height())
            .floor()
            .max(1.);
        let gap = theme.space(Space::P4);
        let gutter = theme.space(Space::P8);
        let control = Density::of(ui).control_height();
        let preferred = theme.space(Space::P48) * 6.;
        let side = width >= preferred * 2. + gutter
            || width >= theme.space(Space::P48) * 9. && height < control * 8.;
        let (_, body) = ui.allocate_space(vec2(width, height));
        let bar = Rect::from_min_size(body.min, vec2(width, control));
        let history = width >= preferred + 2. * (control + gap);
        let zoom_room = (control + gap) * 5.;
        let top_zoom = width >= preferred + zoom_room;
        let mut tabs = bar;
        if history {
            tabs.max.x -= if top_zoom {
                zoom_room
            } else {
                2. * (control + gap)
            };
        }
        self.tools(ui, theme, tabs);
        if history {
            self.history_ui(ui, theme, bar, top_zoom);
        }
        let now = ui.input(|i| i.time);
        if let Some(next) = self.schedule.advance(now) {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(next));
        }
        // Only the settings scroll. In a short landscape dialog, keeping
        // the proof and inspector side by side preserves the whole cel.
        let mut stage = body;
        stage.min.y = bar.bottom() + gap;
        let mut panel = stage;
        if side {
            panel.min.x = body.right() - preferred.min((width * 0.46).floor());
            stage.max.x = panel.left() - gutter;
        } else {
            stage.max.y = stage.top() + (stage.height() * 0.46).floor();
            panel.min.y = stage.bottom() + gap;
        }
        let scroll_history = !history && panel.height() < 2. * control + gap;
        let row_zoom = !history && panel.width() >= zoom_room + theme.space(Space::P16);
        if !history && !scroll_history {
            let row = Rect::from_min_size(panel.min, vec2(panel.width(), control));
            self.history_ui(ui, theme, row, row_zoom);
            panel.min.y = row.bottom() + gap;
        }
        let pane = |ui: &mut Ui, rect: Rect| {
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            child.set_clip_rect(ui.clip_rect().intersect(rect));
            child.spacing_mut().item_spacing = vec2(gap, gap);
            child
        };
        let transport = self.selected.tool == Tool::Preview
            && stage.width() >= preferred + 2. * control
            && stage.height() >= control * 6.;
        if stage.is_positive() {
            let mut proof = pane(ui, stage);
            let room = stage.height()
                - if transport {
                    2. * control + 4. * gap
                } else {
                    0.
                };
            self.proof_ui(&mut proof, theme, arena, room.max(1.));
            if transport {
                self.transport(&mut proof, theme, now);
            }
        }
        if !panel.is_positive() {
            return;
        }
        let mut settings = pane(ui, panel);
        let style = settings.spacing().scroll;
        settings.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical()
            .id_salt((
                "raster-guide-settings",
                self.selected.tool as u8,
                self.pairing.is_some(),
            ))
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .max_height(panel.height())
            .show(&mut settings, |ui| {
                ui.spacing_mut().scroll = style;
                if scroll_history {
                    let row = ui.allocate_space(vec2(ui.available_width(), control)).1;
                    self.history_ui(ui, theme, row, row_zoom);
                }
                if !top_zoom && !row_zoom {
                    ui.horizontal_wrapped(|ui| {
                        for step in [-1, 1, 0] {
                            let slot = ui.allocate_space(vec2(control, control)).1;
                            self.zoom_button(ui, theme, step, slot);
                        }
                    });
                }
                if !transport && self.selected.tool == Tool::Preview {
                    self.transport(ui, theme, now);
                }
                if self.selected.tool != Tool::Preview {
                    self.problem(ui, theme);
                }
                self.edit_tools(ui, theme);
                if self.zoom_available(-1) {
                    let message = if self.selected.tool == Tool::Preview && self.reviewed.is_none()
                    {
                        tr!("raster-guide-fit")
                    } else {
                        tr!("raster-guide-pan")
                    };
                    note(ui, &message, theme);
                }
                self.inspector(ui, theme, arena);
            });
    }
    fn zoom_button(&mut self, ui: &Ui, theme: &Theme, step: i32, slot: Rect) {
        let (id, icon, label) = match step {
            -1 => ("raster-zoom-out", Icon::ZoomOut, tr!("zoom-out")),
            1 => ("raster-zoom-in", Icon::ZoomIn, tr!("zoom-in")),
            _ => ("raster-fit", Icon::ZoomFit, tr!("fit")),
        };
        if wm::icon_button(id, icon, &label)
            .enabled(self.dragging.is_none() && self.zoom_available(step))
            .show_at(ui, slot, theme)
            .clicked()
        {
            self.zoom(step);
            ui.ctx().request_repaint();
        }
    }

    fn history_ui(&mut self, ui: &mut Ui, theme: &Theme, bar: Rect, zoom: bool) {
        let size = bar.height();
        let gap = theme.space(Space::P4);
        let rect = |distance: f32| {
            Rect::from_min_size(
                pos2(bar.right() - size - distance * (size + gap), bar.top()),
                vec2(size, size),
            )
        };
        if zoom {
            for (step, index) in [(-1, 4.), (1, 3.), (0, 2.)] {
                self.zoom_button(ui, theme, step, rect(index));
            }
        }
        if wm::icon_button("raster-undo", Icon::Undo, &tr!("undo"))
            .enabled(
                self.dragging.is_none() && (self.pairing.is_some() || !self.history.is_empty()),
            )
            .show_at(ui, rect(1.), theme)
            .clicked()
        {
            self.undo();
            ui.ctx().request_repaint();
        }
        if wm::icon_button("raster-redo", Icon::Redo, &tr!("redo"))
            .enabled(self.dragging.is_none() && self.pairing.is_none() && !self.redo.is_empty())
            .show_at(ui, rect(0.), theme)
            .clicked()
        {
            self.redo();
            ui.ctx().request_repaint();
        }
    }
    fn tools(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect) {
        let labels = [
            tr!("preview"),
            tr!("between-match"),
            tr!("between-bend"),
            tr!("raster-guide-masks"),
        ];
        let tools = [Tool::Preview, Tool::Match, Tool::Bend, Tool::Masks];
        let current = tools.iter().position(|t| *t == self.selected.tool);
        if let Some(i) = wm::segmented("raster-guides", &labels, current)
            .enabled(self.pairing.is_none() && self.dragging.is_none())
            .full_width()
            .show_at(ui, rect, theme)
            .picked
        {
            self.change_tool(tools[i]);
            ui.ctx().request_repaint();
        }
    }
    fn labels(&self) -> [String; 2] {
        [
            tr!("between-first-frame", frame = self.plan.start + 1),
            tr!("between-last-frame", frame = self.plan.end + 1),
        ]
    }
    fn proof_ui(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, height: f32) {
        let sides = matches!(self.selected.tool, Tool::Match | Tool::Masks);
        if sides && ui.available_width() >= 440. && height >= 160. {
            let labels = self.labels();
            // Prefer the layout that gives the artwork more room.
            // For a widescreen cut two columns can waste most of the
            // proof on letterboxing. A portrait cut benefits from them.
            let width = ui.available_width();
            let gap = theme.space(Space::P4);
            let title = theme.line_height(TextRole::Caption) + gap;
            let [w, h] = self.plan.size;
            let aspect = w as f32 / h as f32;
            let column = (width - gap) * 0.5;
            let row = (height - gap) * 0.5;
            let stack = row - title >= Density::of(ui).control_height() * 3.
                && width.min((row - title) * aspect) > column.min((height - title) * aspect);
            let size = if stack {
                vec2(width, row)
            } else {
                vec2(column, height)
            };
            let (_, body) = ui.allocate_space(vec2(width, height));
            for (i, label) in labels.iter().enumerate() {
                let min = if i == 0 { body.min } else { body.max - size };
                let rect = Rect::from_min_size(min, size);
                let mut key = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("between-key", i))
                        .max_rect(rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                key.set_clip_rect(ui.clip_rect().intersect(rect));
                note(&mut key, label, theme);
                let area = key.available_height().clamp(1., size.y);
                self.draw(&mut key, theme, arena, area, i == 1);
            }
        } else {
            self.draw(ui, theme, arena, height, sides && self.selected.last);
        }
    }
    fn transport(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        if matches!(self.checked, Some(Ok(()))) {
            self.schedule.transport(ui, theme, now);
            if self.error.is_some() {
                self.schedule.stop();
            }
        } else {
            self.schedule.stop();
            note(ui, &tr!("raster-guide-fix"), theme);
        }
    }
    fn edit_tools(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.selected.tool == Tool::Preview {
            return;
        }
        let sides = matches!(self.selected.tool, Tool::Match | Tool::Masks);
        let labels = self.labels();
        if let Some(pairing) = self.pairing {
            let help = match pairing {
                Pairing::First => tr!("raster-guide-pick-first"),
                Pairing::Last(_) => tr!("raster-guide-pick-last"),
            };
            note(ui, &help, theme);
            if button(
                ui,
                theme,
                "raster-cancel-pair",
                &tr!("raster-guide-cancel"),
                true,
            ) {
                self.cancel_pair();
                ui.ctx().request_repaint();
            }
            return;
        }
        if sides
            && let Some(i) = segment(
                ui,
                theme,
                "raster-side",
                &labels,
                Some(usize::from(self.selected.last)),
            )
        {
            self.selected.last = i == 1;
            self.proof.stop_drag();
            ui.ctx().request_repaint();
        }
        ui.horizontal_wrapped(|ui| match self.selected.tool {
            Tool::Match => {
                if button(
                    ui,
                    theme,
                    "raster-add",
                    &tr!("raster-guide-add"),
                    self.region().guides.len() < MAX_GUIDES,
                ) {
                    self.start_pair();
                    ui.ctx().request_repaint();
                }
                if button(
                    ui,
                    theme,
                    "raster-remove",
                    &tr!("raster-guide-remove"),
                    self.guide().is_some(),
                ) {
                    self.remove_pair();
                }
            }
            Tool::Bend => {
                if let Some(mut guide) = self.guide()
                    && button(
                        ui,
                        theme,
                        "raster-straight",
                        &tr!("raster-guide-straight"),
                        guide.offset != [0.; 2],
                    )
                {
                    guide.offset = [0.; 2];
                    self.replace_guide(guide);
                }
                if self.region().guides.len() > 1 {
                    let turned = self
                        .region()
                        .turn_about(self.selected.guide)
                        .filter(|guides| *guides != self.region().guides);
                    if button(
                        ui,
                        theme,
                        "raster-turn",
                        &tr!("raster-guide-turn"),
                        turned.is_some(),
                    ) && let Some(guides) = turned
                    {
                        self.remember();
                        self.region_mut().guides = guides;
                        ui.ctx().request_repaint();
                    }
                }
            }
            Tool::Masks => {
                if button(
                    ui,
                    theme,
                    "raster-add-region",
                    &tr!("raster-guide-new-region"),
                    self.plan.regions.len() < MAX_REGIONS,
                ) {
                    self.add_region();
                }
            }
            Tool::Preview => {}
        });
        let help = match self.selected.tool {
            Tool::Match => tr!("raster-guide-match-help"),
            Tool::Bend if self.region().guides.len() > 1 => tr!("raster-guide-turn-help"),
            Tool::Bend => tr!("raster-guide-bend-help"),
            Tool::Masks => tr!("raster-guide-mask-help"),
            Tool::Preview => return,
        };
        note(ui, &help, theme);
    }

    fn inspector(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let name = arena.get_by_id(self.folder).map_or("", |e| e.name());
        wm::heading(
            ui,
            &tr!(
                "between-range",
                name = name,
                first = self.plan.start + 1,
                last = self.plan.end + 1
            ),
            theme,
        );
        if self.selected.tool == Tool::Preview {
            let timing = (self.schedule.stride, self.schedule.timing);
            self.schedule.timing(ui, theme);
            if timing != (self.schedule.stride, self.schedule.timing) {
                if !self.adjusting {
                    let mut before = self.snapshot();
                    before.timing = timing;
                    self.record(before);
                }
                self.adjusting = ui.input(|i| i.pointer.primary_down());
                self.reviewed = None;
                self.change_tool(Tool::Preview);
                ui.ctx().request_repaint();
            }
            self.schedule.summary(ui, theme);
            let guides = self
                .plan
                .regions
                .iter()
                .map(|r| r.guides.len())
                .sum::<usize>();
            note(
                ui,
                &tr!(
                    "raster-guide-status",
                    pairs = guides,
                    regions = self.plan.regions.len()
                ),
                theme,
            );
            note(ui, &tr!("raster-guide-intro"), theme);
            note(ui, &tr!("raster-guide-crop"), theme);
        } else if self.pairing.is_none() {
            self.region_ui(ui, theme);
            if self.selected.tool == Tool::Masks {
                self.mask_ui(ui, theme);
            } else {
                self.guide_ui(ui, theme);
            }
            note(ui, &tr!("raster-guide-review"), theme);
        }
        if wm::checkbox("raster-dark", &tr!("between-dark"), self.dark)
            .show(ui, theme)
            .clicked()
        {
            self.dark = !self.dark;
            ui.ctx().request_repaint();
        }
        if self.checked.is_none() {
            ui.ctx().request_repaint();
        }
    }

    fn region_ui(&mut self, ui: &mut Ui, theme: &Theme) {
        let labels: Vec<_> = (0..self.plan.regions.len())
            .map(|i| {
                if i == 0 && self.whole() {
                    tr!("raster-guide-base")
                } else {
                    tr!("raster-guide-region", index = i + 1)
                }
            })
            .collect();
        let mut active = self.selected.region;
        if wm::input::dropdown_wheel_on_focus(ui, |ui| {
            wm::dropdown("raster-region", &mut active, &labels)
                .label(&tr!("raster-guide-area"))
                .width(ui.available_width())
                .enabled(labels.len() > 1)
                .show(ui, theme)
        })
        .changed()
        {
            self.select_region(active);
            ui.ctx().request_repaint();
        }
    }

    fn guide_ui(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.region().guides.len();
        if count == 0 {
            note(ui, &tr!("raster-guide-no-pairs"), theme);
            return;
        }
        let bend = self.selected.tool == Tool::Bend;
        let last = self.selected.last;
        wm::form_grid(ui, "raster-points", theme, |grid| {
            let label = tr!("raster-guide-pair");
            grid.row(&label, |ui| {
                if let Some(n) =
                    number(ui, theme, "raster-pair", &label, self.selected.guide, count)
                {
                    self.selected.guide = n;
                    ui.ctx().request_repaint();
                }
            });
            let Some(mut guide) = self.guide() else {
                return;
            };
            let point = if bend {
                &mut guide.offset
            } else if last {
                &mut guide.to
            } else {
                &mut guide.from
            };
            let labels = if bend {
                [tr!("raster-guide-bend-x"), tr!("raster-guide-bend-y")]
            } else {
                [tr!("raster-guide-x"), tr!("raster-guide-y")]
            };
            for (axis, label) in labels.iter().enumerate() {
                let limit = if bend {
                    -MAX_OFFSET..=MAX_OFFSET
                } else {
                    0.0..=self.plan.size[axis] as f32
                };
                grid.row(label, |ui| {
                    let mut value = f64::from(point[axis]);
                    if wm::number_field(
                        (
                            "raster-point",
                            self.selected.region,
                            self.selected.guide,
                            bend,
                            last,
                            axis,
                        ),
                        &mut value,
                    )
                    .label(label)
                    .range(f64::from(*limit.start())..=f64::from(*limit.end()))
                    .step(0.5)
                    .speed(0.2)
                    .decimals(2)
                    .show(ui, theme)
                    .changed()
                    {
                        point[axis] = value as f32;
                    }
                });
            }
            if self.guide() != Some(guide) {
                self.adjust();
                let index = self.selected.guide;
                self.region_mut().guides[index] = guide;
            }
        });
        if !bend {
            let motion = match count {
                1 => tr!("raster-guide-translate"),
                2 => tr!("raster-guide-segment"),
                _ => tr!("raster-guide-warp"),
            };
            note(ui, &motion, theme);
        }
    }

    fn mask_ui(&mut self, ui: &mut Ui, theme: &Theme) {
        let last = self.selected.last;
        let count = self.mask(last).len();
        note(
            ui,
            &tr!(
                "raster-guide-vertices",
                first = self.mask(false).len(),
                last = self.mask(true).len(),
                max = MAX_VERTICES
            ),
            theme,
        );
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                theme,
                "raster-copy-mask",
                &tr!("raster-guide-copy-mask"),
                count >= 3 && self.mask(!last).is_empty(),
            ) {
                let outline = self.mask(last).to_vec();
                self.remember();
                *self.mask_mut(!last) = outline;
                self.selected.last = !last;
            }
            if button(
                ui,
                theme,
                "raster-clear-mask",
                &tr!("raster-guide-clear-mask"),
                count > 0,
            ) {
                self.remember();
                self.mask_mut(last).clear();
            }
        });
        let mut percent = f64::from(self.region().switch_at) * 100.;
        let label = tr!("raster-guide-switch");
        note(ui, &label, theme);
        if wm::slider("raster-switch", &mut percent, 0.0..=100.)
            .name(&label)
            .suffix("%")
            .step(1.)
            .decimals(0)
            .show(ui, theme)
            .changed()
        {
            self.adjust();
            self.region_mut().switch_at = (percent / 100.) as f32;
        }
        if self.plan.regions.len() > 1 {
            let i = self.selected.region;
            let first = usize::from(self.whole());
            ui.horizontal_wrapped(|ui| {
                if button(
                    ui,
                    theme,
                    "raster-back",
                    &tr!("raster-guide-back"),
                    i > first,
                ) {
                    self.move_region(i - 1);
                }
                if button(
                    ui,
                    theme,
                    "raster-front",
                    &tr!("raster-guide-front"),
                    i >= first && i + 1 < self.plan.regions.len(),
                ) {
                    self.move_region(i + 1);
                }
                if button(ui, theme, "raster-drop", &tr!("raster-guide-drop"), true) {
                    self.remove_region();
                }
            });
        }
        note(
            ui,
            &if self.whole() {
                tr!("raster-guide-front-wins")
            } else {
                tr!("raster-guide-outside")
            },
            theme,
        );
    }
}
