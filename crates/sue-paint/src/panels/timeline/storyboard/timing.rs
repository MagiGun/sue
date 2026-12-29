//! Panel timing, in storyboard frames. A transition spans the incoming
//! cut. The sound editor keeps the original picture cuts as its zeroes.

use super::{Form, view::caption};
use crate::anim::storyboard::{MAX_FRAMES, Transition};
use egui::Ui;
use sue_wm::{Theme, ui as wm};

const LIMIT: i32 = MAX_FRAMES as i32;

fn frames(
    grid: &mut wm::FormGrid<'_, '_>,
    theme: &Theme,
    id: &'static str,
    label: &str,
    value: i32,
    min: i32,
    max: i32,
) -> i32 {
    let mut shown = f64::from(value);
    grid.row(label, |ui| {
        wm::number_field(id, &mut shown)
            .label(label)
            .range(f64::from(min)..=f64::from(max))
            .enabled(min < max)
            .step(1.)
            .decimals(0)
            .show(ui, theme);
    });
    shown.round().clamp(f64::from(min), f64::from(max)) as i32
}

impl Form {
    pub(super) fn minimum_duration(&self) -> u32 {
        let panels = &self.board.panels;
        let panel = &panels[self.selected];
        let outgoing = panels.get(self.selected + 1).map_or(0, |p| p.overlap);
        let sound = (panel.sound_in - panel.sound_out).max(0) as u32;
        (panel.overlap + outgoing + 1).max(sound).min(MAX_FRAMES)
    }

    pub(super) fn duration_row(&mut self, grid: &mut wm::FormGrid<'_, '_>, theme: &Theme) {
        let min = self.minimum_duration();
        let panel = &mut self.board.panels[self.selected];
        panel.duration = frames(
            grid,
            theme,
            "board-duration",
            &tr!("board-duration"),
            panel.duration as i32,
            min as i32,
            LIMIT,
        ) as u32;
        if min > 1 {
            grid.wide(|ui| caption(ui, theme, &tr!("board-minimum", count = min)));
        }
    }

    pub(super) fn timing_ui(&mut self, ui: &mut Ui, theme: &Theme) {
        let i = self.selected;
        ui.push_id(("board-timing", i), |ui| {
            wm::form_grid(ui, "board-timing-rows", theme, |grid| {
                self.duration_row(grid, theme);
                let maximum = self.board.max_overlap(i);
                let panel = &mut self.board.panels[i];
                if maximum == 0 {
                    let help = if i == 0 {
                        tr!("board-first-cut")
                    } else {
                        tr!("board-no-overlap")
                    };
                    grid.wide(|ui| caption(ui, theme, &help));
                } else {
                    let choices = [tr!("board-cut"), tr!("board-dissolve"), tr!("board-wipe")];
                    let mut mode = if panel.overlap == 0 {
                        0
                    } else if panel.transition == Transition::Dissolve {
                        1
                    } else {
                        2
                    };
                    let label = tr!("board-transition");
                    grid.row(&label, |ui| {
                        if wm::dropdown("board-transition", &mut mode, &choices)
                            .label(&label)
                            .width(ui.available_width())
                            .show(ui, theme)
                            .changed()
                        {
                            if mode == 0 {
                                panel.overlap = 0;
                                panel.transition = Transition::Dissolve;
                            } else {
                                panel.transition = if mode == 1 {
                                    Transition::Dissolve
                                } else {
                                    Transition::Wipe
                                };
                                panel.overlap = panel.overlap.max(1);
                            }
                        }
                    });
                    if panel.overlap > 0 {
                        panel.overlap = frames(
                            grid,
                            theme,
                            "board-overlap",
                            &tr!("board-overlap", count = maximum),
                            panel.overlap as i32,
                            1,
                            maximum as i32,
                        ) as u32;
                    }
                }
                let duration = panel.duration as i32;
                panel.sound_in = frames(
                    grid,
                    theme,
                    "board-in",
                    &tr!("board-sound-in"),
                    panel.sound_in,
                    -LIMIT,
                    LIMIT.min(duration + panel.sound_out),
                );
                panel.sound_out = frames(
                    grid,
                    theme,
                    "board-out",
                    &tr!("board-sound-out"),
                    panel.sound_out,
                    (-LIMIT).max(panel.sound_in - duration),
                    LIMIT,
                );
            });
            caption(ui, theme, &tr!("board-sound-hint"));
            let panel = &self.board.panels[i];
            if panel.sound_in == panel.duration as i32 + panel.sound_out {
                caption(ui, theme, &tr!("board-panel-muted"));
            } else if !self.has_sound {
                caption(ui, theme, &tr!("board-no-sound"));
            }
        });
    }
}
