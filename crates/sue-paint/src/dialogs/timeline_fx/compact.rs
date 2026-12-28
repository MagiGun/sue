//! Keep the proof on screen while editing the effect. The inspector
//! scrolls separately on short or narrow screens.
use super::{Form, controls::title, wm};
use egui::Ui;
use sue_core::Arena;
use sue_wm::{
    Theme,
    ui::{Density, Space},
};

impl Form {
    pub(super) fn compact(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, landscape: bool) {
        let row = Density::of(ui).control_height();
        let gap = ui.spacing().item_spacing.y;
        let start = ui.cursor().top();
        let room =
            (ui.clip_rect().bottom() - start).min(ui.available_height()) - theme.space(Space::P8);
        if landscape {
            // Give the inspector its own vertical scroll even when the
            // system keyboard reduces the height of the window.
            ui.columns(2, |cols| {
                let preview = (room - row - gap * 2.).max(row * 2.);
                self.proof(&mut cols[0], theme, arena, Some(preview));
                self.inspector(&mut cols[1], theme, arena, room, true);
            });
        } else {
            self.heading(ui, theme, arena);
            self.scrub(ui, theme, true);
            let preview = (room * 0.26).clamp(row * 2.4, theme.space(Space::P48) * 4.);
            self.proof(ui, theme, arena, Some(preview));
            let rest = room - (ui.cursor().top() - start);
            self.inspector(ui, theme, arena, rest, false);
        }
    }

    fn inspector(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, room: f32, landscape: bool) {
        let min = Density::of(ui).control_height() * 2.;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(room.max(min))
            .id_salt(("fx-inspector", self.stack_open, self.selection))
            .show(ui, |ui| {
                if landscape {
                    self.heading(ui, theme, arena);
                    self.scrub(ui, theme, true);
                }
                if self.draft.stages().is_empty() {
                    self.stack_open = false;
                    self.route(ui, theme);
                    return;
                }
                let names: Vec<_> = self
                    .draft
                    .stages()
                    .iter()
                    .enumerate()
                    .map(|(i, stage)| {
                        let name = title(stage.kind());
                        if stage.enabled {
                            format!("{}. {}", i + 1, name)
                        } else {
                            tr!("timeline-fx-bypassed", name = name)
                        }
                    })
                    .collect();
                ui.horizontal(|ui| {
                    let label = if self.stack_open {
                        tr!("timeline-fx-settings")
                    } else {
                        tr!("timeline-fx-stack")
                    };
                    let room = ui.available_width() - theme.space(Space::P8) * 13.;
                    let mut picked = self.selection;
                    if wm::dropdown("fx-current", &mut picked, &names)
                        .label(&tr!("timeline-fx-selected"))
                        .width(room.max(theme.space(Space::P48)))
                        .show(ui, theme)
                        .changed()
                    {
                        self.select(picked);
                        self.stack_open = false;
                    }
                    if wm::button("fx-stack", &label).show(ui, theme).clicked() {
                        self.stack_open = !self.stack_open;
                    }
                });
                if self.stack_open {
                    self.route(ui, theme);
                } else {
                    self.parameters(ui, theme);
                }
            });
    }
}
