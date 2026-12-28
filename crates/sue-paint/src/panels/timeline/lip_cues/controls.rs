//! Audio Clip Settings keeps manual notes available alongside the two
//! drawing sources. Only a reviewed range can enable replacement.

use super::*;
use mouth::timings;

impl AudioClipForm {
    pub(crate) fn show_sound_controls(&mut self, grid: &mut wm::FormGrid<'_, '_>) -> bool {
        let mouth = &mut self.lips.mouth;
        if self.lips.folder.is_none() || mouth.mode == Mode::Notes {
            return true;
        }
        grid.disclosure(&tr!("lip-sound-settings"), &mut mouth.sound_open);
        mouth.sound_open
    }

    pub(crate) fn lip_controls(&mut self, ui: &mut egui::Ui, theme: &Theme, arena: &Arena) -> bool {
        let Some(sequence) = anim::timeline(arena, self.picture) else {
            return self.lips.folder.is_none();
        };
        let mut names = vec![tr!("off")];
        let mut targets = vec![None];
        for (i, track) in sequence.tracks.iter().enumerate() {
            if let Some(folder) = destination(arena, track) {
                names.push(format!("{}. {}", i + 1, anim::track_name(arena, track)));
                targets.push(Some((i, folder)));
            }
        }
        if targets.len() == 1 && self.lips.folder.is_none() {
            return true;
        }
        // A lost or locked destination must not silently turn an assignment
        // into an audio-only edit when accepting the dialog.
        if !targets.contains(&self.lips.folder) {
            targets.push(self.lips.folder);
            names.push(tr!("lip-unavailable"));
        }
        let mut selected = targets
            .iter()
            .position(|&id| id == self.lips.folder)
            .unwrap_or(0);
        wm::form_grid(ui, "lip-controls", theme, |grid| {
            grid.row(&tr!("lip-folder"), |ui| {
                wm::dropdown("lip-target", &mut selected, &names)
                    .label(&tr!("lip-folder"))
                    .show(ui, theme);
                if self.lips.folder != targets[selected] {
                    self.lips.folder = targets[selected];
                    let mouth = &mut self.lips.mouth;
                    mouth.forget();
                    mouth.closed = None;
                    mouth.half = None;
                    mouth.open = None;
                    mouth.symbols.clear();
                }
            });
            if self.lips.folder.is_none() {
                return;
            }
            let mouth = &mut self.lips.mouth;
            grid.row(&tr!("lip-output"), |ui| {
                let modes = [Mode::Notes, Mode::Loudness, Mode::Timings];
                let names = [tr!("lip-notes"), tr!("lip-loudness"), tr!("lip-timings")];
                let mut pick = modes.iter().position(|m| *m == mouth.mode).unwrap_or(0);
                wm::dropdown("lip-mode", &mut pick, &names)
                    .label(&tr!("lip-output"))
                    .show(ui, theme);
                if mouth.mode != modes[pick] {
                    mouth.mode = modes[pick];
                    mouth.sound_open = false;
                    mouth.forget();
                }
            });
            if mouth.mode != Mode::Timings {
                grid.row(&tr!("lip-threshold"), |ui| {
                    wm::number_field("lip-level", &mut self.lips.threshold)
                        .range(-54.0..=0.0)
                        .decimals(0)
                        .step(1.0)
                        .suffix(" dB")
                        .show(ui, theme);
                });
            }
        });

        let Some((_, folder)) = self.lips.folder else {
            return true;
        };
        if self.lips.mouth.mode != Mode::Notes {
            let cels = anim::cels(arena, self.picture, folder);
            self.lips.mouth.controls(ui, theme, arena, &cels);
        }
        match self.preview_lips(arena, sequence) {
            Ok(text) => {
                caption(ui, theme, &text, false);
                self.lips.mouth.mode == Mode::Notes || self.lips.mouth.preview_ui(ui, theme, arena)
            }
            Err(error) => {
                self.lips.mouth.forget();
                caption(ui, theme, &error, true);
                false
            }
        }
    }
}

fn caption(ui: &mut egui::Ui, theme: &Theme, text: &str, warning: bool) {
    let color = if warning {
        theme.warning()
    } else {
        theme.text_muted()
    };
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(theme.text_font(wm::TextRole::Caption))
                .color(color),
        )
        .wrap(),
    );
}

impl Mouth {
    fn controls(&mut self, ui: &mut egui::Ui, theme: &Theme, arena: &Arena, cels: &[EntityId]) {
        let mut names = vec![tr!("lip-choose-cel")];
        for (i, id) in cels.iter().enumerate() {
            let name = arena.get_by_id(*id).map_or("", |e| e.name());
            names.push(format!("{}. {}", i + 1, name));
        }
        if self.mode == Mode::Timings {
            caption(ui, theme, &tr!("lip-sheet-help"), false);
            egui::ScrollArea::vertical()
                .id_salt("lip-sheet-scroll")
                .max_height(wm::Density::of(ui).row() * 4.0)
                .show(ui, |ui| {
                    wm::text_field("lip-sheet", &mut self.text)
                        .label(&tr!("lip-sheet"))
                        .hint(&tr!("lip-sheet-example"))
                        .lines(3)
                        .show(ui, theme);
                });
        }
        wm::form_grid(ui, "lip-map", theme, |grid| {
            let mut choice =
                |key: &str, label: &str, slot: &mut Option<EntityId>, optional: bool| {
                    names[0] = if optional {
                        tr!("off")
                    } else {
                        tr!("lip-choose-cel")
                    };
                    let mut pick = slot
                        .and_then(|id| cels.iter().position(|&cel| cel == id))
                        .map_or(0, |i| i + 1);
                    let missing = pick == 0 && slot.is_some();
                    if missing {
                        pick = names.len();
                        names.push(tr!("lip-unavailable"));
                    }
                    grid.row(label, |ui| {
                        wm::dropdown(("lip-map", key), &mut pick, &names)
                            .label(label)
                            .width(ui.available_width())
                            .show(ui, theme);
                    });
                    if missing {
                        names.pop();
                    }
                    if pick < names.len() {
                        *slot = pick.checked_sub(1).map(|i| cels[i]);
                    }
                };
            if self.mode == Mode::Loudness {
                choice("closed", &tr!("lip-mouth-closed"), &mut self.closed, false);
                choice("half", &tr!("lip-mouth-half"), &mut self.half, true);
                choice("open", &tr!("lip-mouth-open"), &mut self.open, false);
            } else if let Ok(rows) = timings(&self.text) {
                let symbols: std::collections::BTreeSet<_> = rows.iter().map(|(_, s)| *s).collect();
                self.symbols.retain(|s, _| symbols.contains(s.as_str()));
                for symbol in symbols {
                    let cel = self.symbols.entry(symbol.to_owned()).or_default();
                    choice(symbol, symbol, cel, false);
                }
            }
            let mut lead = f64::from(self.lead);
            grid.row(&tr!("lip-lead"), |ui| {
                if wm::number_field("lip-lead", &mut lead)
                    .range(-240.0..=240.0)
                    .decimals(0)
                    .step(1.0)
                    .show(ui, theme)
                    .changed()
                {
                    self.lead = lead.round() as i32;
                }
            });
            if self.mode == Mode::Loudness {
                let mut hold = f64::from(self.hold);
                grid.row(&tr!("lip-hold"), |ui| {
                    if wm::number_field("lip-hold", &mut hold)
                        .range(1.0..=120.0)
                        .decimals(0)
                        .step(1.0)
                        .show(ui, theme)
                        .changed()
                    {
                        self.hold = hold.round() as u32;
                    }
                });
            }
        });
        if self.mode == Mode::Loudness && self.half.is_some() {
            caption(ui, theme, &tr!("lip-half-help"), false);
        }
        caption(ui, theme, &tr!("lip-lead-help"), false);
    }

    fn preview_ui(&mut self, ui: &mut egui::Ui, theme: &Theme, arena: &Arena) -> bool {
        let Some(plan) = self.reviewed() else {
            return false;
        };
        let conflicts = plan.conflicts;
        let font = theme.text_font(wm::TextRole::Caption);
        let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
        egui::ScrollArea::vertical()
            .id_salt("lip-exposures")
            .max_height((height + ui.spacing().item_spacing.y) * 4.0)
            .show_rows(ui, height, plan.keys.len(), |ui, rows| {
                for i in rows {
                    let (at, cel) = plan.keys[i];
                    let end = plan.keys.get(i + 1).map_or(plan.end, |key| key.0);
                    let name = arena.get_by_id(cel).map_or("", |e| e.name());
                    let text = if end == at + 1 {
                        tr!("lip-single", frame = end, name = name)
                    } else {
                        tr!("lip-hold-range", start = at + 1, end = end, name = name)
                    };
                    let label = egui::RichText::new(text)
                        .font(font.clone())
                        .color(theme.text);
                    ui.add(egui::Label::new(label).truncate());
                }
            });
        if conflicts == 0 {
            return true;
        }
        let label = tr!("lip-replace", count = conflicts);
        if wm::checkbox("lip-allow-replace", &label, self.replace)
            .show(ui, theme)
            .clicked()
        {
            self.replace = !self.replace;
        }
        self.replace
    }
}
