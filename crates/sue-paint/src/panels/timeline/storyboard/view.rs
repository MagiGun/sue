//! Only the visible strip and current animatic frame need textures.

mod compact;

use super::*;
use crate::anim::storyboard::{Frame, MAX_FRAMES};
use egui::{
    Align2, ColorImage, Key, Modifiers, Pos2, Rect, RichText, Sense, StrokeKind, TextureHandle,
    TextureOptions, Ui, pos2, vec2,
};
use std::collections::VecDeque;
use std::time::Duration;
use sue_wm::Theme;
use sue_wm::ui::{self as wm_ui, TextRole};

#[derive(Clone, Default)]
pub(super) struct Cache {
    tiles: VecDeque<(Frame, TextureHandle)>,
    large: Option<(Frame, TextureHandle)>,
    made_tile: bool,
    page: compact::Page,
    editing: bool,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Storyboard previews")
            .field("cards", &self.tiles.len())
            .finish()
    }
}

impl Cache {
    fn texture(
        &mut self,
        ui: &Ui,
        arena: &Arena,
        frame: Frame,
        large: bool,
    ) -> Option<TextureHandle> {
        if large {
            if let Some((key, texture)) = &self.large
                && *key == frame
            {
                return Some(texture.clone());
            }
        } else {
            if let Some((_, texture)) = self.tiles.iter().find(|(key, _)| *key == frame) {
                return Some(texture.clone());
            }
            if self.made_tile {
                ui.ctx().request_repaint();
                return None;
            }
            self.made_tile = true;
        }
        let max = if large { [480, 288] } else { [192, 112] };
        let (bytes, [width, height]) = frame.render(arena, max)?;
        let image = ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &bytes);
        let texture = ui
            .ctx()
            .load_texture("sue-storyboard", image, TextureOptions::LINEAR);
        if large {
            self.large = Some((frame, texture.clone()));
        } else {
            self.tiles.push_front((frame, texture.clone()));
            self.tiles.truncate(16);
        }
        Some(texture)
    }

    fn image(
        &mut self,
        ui: &Ui,
        theme: &Theme,
        arena: &Arena,
        rect: Rect,
        frame: Option<Frame>,
        large: bool,
    ) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, theme.corner(wm_ui::Radius::Sm), theme.surface(0));
        let Some(frame) = frame else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                tr!("board-offline"),
                theme.text_font(TextRole::Caption),
                theme.warning(),
            );
            return;
        };
        let Some(texture) = self.texture(ui, arena, frame, large) else {
            return;
        };
        let size = texture.size_vec2();
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        let image = Rect::from_center_size(rect.center(), size * scale);
        painter.image(
            texture.id(),
            image,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            crate::panels::run_button::UNTINTED,
        );
    }
}

fn button(ui: &mut Ui, theme: &Theme, id: &'static str, text: &str, enabled: bool) -> bool {
    wm_ui::button(id, text)
        .enabled(enabled)
        .show(ui, theme)
        .clicked()
}

pub(super) fn caption(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(theme.text_font(TextRole::Caption))
                .color(theme.text_muted()),
        )
        .wrap(),
    );
}

fn number(ui: &mut Ui, theme: &Theme, id: &'static str, value: &mut u32, max: u32) {
    let mut shown = f64::from(*value);
    if wm_ui::number_field(id, &mut shown)
        .range(1.0..=f64::from(max.max(1)))
        .decimals(0)
        .step(1.0)
        .show(ui, theme)
        .changed()
    {
        *value = shown.round().clamp(1.0, f64::from(max.max(1))) as u32;
    }
}

impl Form {
    fn toolbar(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        ui.horizontal_wrapped(|ui| {
            self.manage(ui, theme, arena);
            self.switches(ui, theme);
        });
    }

    fn manage(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let count = self.board.panels.len();
        let room = count < MAX_PANELS;
        if button(ui, theme, "board-add", &tr!("board-add"), room) {
            match append(&mut self.board, arena, self.range) {
                Ok(index) => self.select(index),
                Err(reason) => self.error = Some(reason),
            }
        }
        if button(ui, theme, "board-labels", &tr!("board-labels"), room) {
            match self.board.add_labels(arena) {
                Ok(index) => self.select(index),
                Err(reason) => self.error = Some(reason),
            }
        }
        if button(
            ui,
            theme,
            "board-copy",
            &tr!("board-duplicate"),
            count > 0 && room,
        ) {
            self.duplicate()
        }
        if button(
            ui,
            theme,
            "board-earlier",
            &tr!("board-earlier"),
            self.selected > 0,
        ) {
            self.move_by(-1)
        }
        if button(
            ui,
            theme,
            "board-later",
            &tr!("board-later"),
            self.selected + 1 < count,
        ) {
            self.move_by(1)
        }
        if button(ui, theme, "board-remove", &tr!("board-remove"), count > 0) {
            self.remove_selected();
        }
    }

    fn switches(&mut self, ui: &mut Ui, theme: &Theme) {
        if wm_ui::checkbox("board-camera", &tr!("board-camera"), self.board.camera)
            .show(ui, theme)
            .clicked()
        {
            self.board.camera = !self.board.camera;
        }
        if self.has_sound
            && wm_ui::checkbox("board-sound", &tr!("board-sound"), self.sound)
                .show(ui, theme)
                .clicked()
        {
            self.sound = !self.sound;
        }
    }

    fn strip(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let count = self.board.panels.len();
        let width = ui.available_width().max(1.0);
        let capacity = ((width / 142.0).floor() as usize).clamp(1, 6);
        let visible = count.min(capacity);
        let first = self
            .selected
            .saturating_sub(visible / 2)
            .min(count - visible);
        let gap = theme.space(wm_ui::Space::P8);
        let side = ((width + gap) / capacity as f32 - gap).max(1.0);
        let height = (side * 0.54).clamp(56.0, 86.0) + 38.0;
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        for col in 0..visible {
            let index = first + col;
            let card = Rect::from_min_size(
                area.min + egui::Vec2::X * (col as f32 * (side + gap)),
                vec2(side, height),
            );
            let response = ui.interact(
                card,
                ui.scope_id().with(("story-card", index)),
                Sense::click(),
            );
            if response.clicked() {
                self.select(index)
            }
            if response.double_clicked() {
                self.select(index);
                self.finish = Finish::Jump
            }
            let chosen = self.selected == index;
            let fill = if chosen {
                theme.fill_selected()
            } else if response.hovered() {
                theme.fill_hover()
            } else {
                theme.surface(1)
            };
            let corner = theme.corner(wm_ui::Radius::Lg);
            ui.painter().rect_filled(card, corner, fill);
            let mut preview = card.shrink(theme.space(wm_ui::Space::P4));
            preview.max.y -= 34.0;
            self.cache
                .image(ui, theme, arena, preview, self.board.frame(index, 0), false);
            let panel = &self.board.panels[index];
            let text = ui
                .painter()
                .with_clip_rect(card.shrink(3.0).intersect(ui.clip_rect()));
            text.text(
                pos2(card.left() + 6.0, card.bottom() - 33.0),
                Align2::LEFT_TOP,
                format!("{}. {}", index + 1, panel.title),
                theme.text_font(TextRole::Caption),
                theme.text,
            );
            text.text(
                pos2(card.left() + 6.0, card.bottom() - 18.0),
                Align2::LEFT_TOP,
                if panel.overlap > 0 {
                    let mode = match panel.transition {
                        crate::anim::storyboard::Transition::Dissolve => tr!("board-dissolve"),
                        crate::anim::storyboard::Transition::Wipe => tr!("board-wipe"),
                    };
                    tr!(
                        "board-card-overlap",
                        mode = mode,
                        count = panel.overlap,
                        duration = panel.duration
                    )
                } else {
                    tr!(
                        "board-card-time",
                        count = panel.duration,
                        seconds = format!(
                            "{:.2}",
                            f64::from(panel.duration) / self.board.rate().as_f64()
                        )
                    )
                },
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
            ui.painter().rect_stroke(
                card,
                corner,
                if chosen || response.has_focus() {
                    theme.focus_stroke()
                } else {
                    theme.hairline()
                },
                StrokeKind::Inside,
            );
        }
    }

    fn details(&mut self, ui: &mut Ui, theme: &Theme) {
        let tabs = [tr!("board-tab-panel"), tr!("board-tab-timing")];
        if let Some(index) =
            wm_ui::segmented("board-properties", &tabs, Some(usize::from(self.timing)))
                .full_width()
                .show(ui, theme)
                .picked
        {
            self.timing = index == 1;
        }
        self.edit_fields(ui, theme);
    }

    fn edit_fields(&mut self, ui: &mut Ui, theme: &Theme) {
        let i = self.selected;
        if self.timing {
            self.timing_ui(ui, theme);
        } else {
            self.panel_ui(ui, theme);
        }
        self.local = self
            .local
            .min(self.board.panels[i].duration.saturating_sub(1));
    }

    fn panel_ui(&mut self, ui: &mut Ui, theme: &Theme) {
        let i = self.selected;
        let source = self.board.source(i);
        let mut choices: Vec<_> = self
            .board
            .sources()
            .iter()
            .enumerate()
            .map(|(index, source)| format!("{}. {}", index + 1, source.name))
            .collect();
        if source.is_none() {
            choices.push(tr!("board-offline"))
        }
        let mut index = source.unwrap_or(choices.len() - 1);
        ui.push_id(("board-details", i), |ui| {
            wm_ui::form_grid(ui, "board-card", theme, |grid| {
                grid.row(&tr!("board-panel-title"), |ui| {
                    wm_ui::text_field("board-title", &mut self.board.panels[i].title)
                        .show(ui, theme);
                });
                grid.row(&tr!("board-source"), |ui| {
                    wm_ui::dropdown("board-source", &mut index, &choices)
                        .width(ui.available_width())
                        .show(ui, theme);
                });
                if Some(index) != source && index < self.board.sources().len() {
                    self.board.relink(i, index);
                    self.local = 0;
                    self.error = None;
                }
                let length = self
                    .board
                    .sources()
                    .get(index)
                    .map_or(MAX_FRAMES, |source| source.length);
                let panel = &mut self.board.panels[i];
                grid.row(&tr!("board-first"), |ui| {
                    let mut n = panel.first + 1;
                    number(ui, theme, "board-first", &mut n, length);
                    panel.first = n - 1;
                });
                grid.row(&tr!("board-last"), |ui| {
                    let mut n = panel.last + 1;
                    number(ui, theme, "board-last", &mut n, length);
                    panel.last = n - 1;
                });
                self.duration_row(grid, theme);
                grid.row(&tr!("board-notes"), |ui| {
                    wm_ui::text_field("board-notes", &mut self.board.panels[i].notes)
                        .lines(2)
                        .show(ui, theme);
                });
            });
        });
    }

    fn large(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let panel = &self.board.panels[self.selected];
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(
            vec2(width, (width * 0.58).clamp(112.0, 220.0)),
            Sense::hover(),
        );
        self.cache.image(
            ui,
            theme,
            arena,
            rect,
            self.board.frame(self.selected, self.local),
            true,
        );
        caption(
            ui,
            theme,
            &tr!(
                "board-reading",
                number = self.selected + 1,
                total = self.board.panels.len(),
                frame = panel.frame(self.local) + 1,
                seconds = format!("{:.2}", f64::from(self.time()) / self.board.rate().as_f64())
            ),
        );
    }

    fn transport_keys(&mut self, ui: &mut Ui, now: f64) {
        let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if !ui.ctx().text_edit_focused() {
            if key(Key::PageUp) {
                self.select(self.selected.saturating_sub(1))
            }
            if key(Key::PageDown) {
                self.select(self.selected + 1)
            }
            if ui.ctx().memory(|memory| memory.focused().is_none()) && key(Key::Space) {
                self.toggle(now);
            }
        }
    }
    fn transport(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        let count = self.board.panels.len();
        self.transport_keys(ui, now);
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                theme,
                "board-prev",
                &tr!("board-previous-panel"),
                self.selected > 0,
            ) {
                self.select(self.selected - 1)
            }
            if button(
                ui,
                theme,
                "board-next",
                &tr!("board-next-panel"),
                self.selected + 1 < count,
            ) {
                self.select(self.selected + 1)
            }
            self.play_controls(ui, theme, now);
            self.clock(ui, theme);
        });
        self.scrub(ui, theme);
    }
    fn play_controls(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        if button(ui, theme, "board-first-panel", &tr!("board-rewind"), true) {
            self.select(0)
        }
        let play = if self.playing.is_some() {
            tr!("board-pause")
        } else {
            tr!("board-play")
        };
        if button(ui, theme, "board-play", &play, true) {
            self.toggle(now)
        }
    }
    fn clock(&self, ui: &mut Ui, theme: &Theme) {
        caption(
            ui,
            theme,
            &tr!(
                "board-clock",
                count = self.board.frames(),
                rate = format!("{:.2}", self.board.rate().as_f64()),
                seconds = format!(
                    "{:.2}",
                    f64::from(self.board.frames()) / self.board.rate().as_f64()
                )
            ),
        );
    }
    fn scrub(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut time = f64::from(self.time() + 1);
        let frames = self.board.frames();
        if wm_ui::slider("board-scrub", &mut time, 1.0..=f64::from(frames.max(2)))
            .label(&tr!("board-frame"))
            .step(1.0)
            .decimals(0)
            .enabled(frames > 1)
            .show(ui, theme)
            .changed()
        {
            self.playing = None;
            self.seek((time.round() as u32).saturating_sub(1));
        }
    }

    fn actions(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.horizontal_wrapped(|ui| {
            if button(ui, theme, "board-go", &tr!("board-jump"), true) {
                self.finish = Finish::Jump
            }
            if button(ui, theme, "board-sheet", &tr!("board-sheet"), true) {
                self.finish = Finish::Sheet
            }
            if button(ui, theme, "board-avi", &tr!("board-movie"), true) {
                self.finish = Finish::Movie
            }
            if button(ui, theme, "board-avi-full", &tr!("board-avi-full"), true) {
                self.finish = Finish::FullMovie
            }
            if button(ui, theme, "board-cut-out", &tr!("cut-export-title"), true) {
                self.finish = Finish::ExportList
            }
            if button(ui, theme, "board-cut-in", &tr!("cut-import-title"), true) {
                self.finish = Finish::ImportList
            }
        });
        caption(ui, theme, &tr!("board-avi-hint"));
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> bool {
        // A numeric field releases focus on Enter. Keep the same key
        // from also accepting (or discarding) the entire storyboard.
        // Escape can clear focus at the start of the pass, before
        // a field gets to draw its final value.
        let editing = self.cache.editing || ui.ctx().text_edit_focused();
        self.cache.made_tile = false;
        let now = ui.input(|input| input.time);
        self.tick(now);
        if compact::needed(ui, theme) {
            self.compact(ui, theme, arena, now);
        } else {
            self.toolbar(ui, theme, arena);
            if self.board.panels.is_empty() {
                caption(ui, theme, &tr!("board-empty"));
            } else {
                self.transport(ui, theme, now);
                self.strip(ui, theme, arena);
                self.actions(ui, theme);
                ui.columns(2, |cols| {
                    self.large(&mut cols[0], theme, arena);
                    cols[1].add_enabled_ui(self.playing.is_none(), |ui| self.details(ui, theme));
                });
                caption(ui, theme, &tr!("board-note"));
            }
        }
        if let Some(reason) = &self.error {
            ui.label(RichText::new(reason).color(theme.warning()));
        }
        if self.playing.is_some() {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(
                1.0 / self.board.rate().as_f64().clamp(1.0, 60.0),
            ));
        }
        self.cache.editing = ui.ctx().text_edit_focused();
        if editing {
            ui.input_mut(|input| {
                input.consume_key(Modifiers::NONE, Key::Enter);
                input.consume_key(Modifiers::NONE, Key::Escape);
            });
        }
        self.finish != Finish::Keep
    }
}
