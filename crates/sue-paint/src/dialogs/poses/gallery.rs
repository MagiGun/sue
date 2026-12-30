//! Compact cards on the right, a live figure on the left. On narrow
//! windows these become a single column in the same dialog.
use super::{Group, Library, source};
use crate::dialogs::Outcome;
use crate::figure::{Kind, Side};
use crate::launchers::note_palette_mark;
use egui::{Align2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sue_wm::Theme;
use sue_wm::ui::{self, Radius, Space, TextRole, Tip};

impl Library {
    pub(in crate::dialogs) fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        self.cache.poll(ui);
        let gap = theme.space(Space::P8);
        let width = ui.available_width();
        let mut changed = false;
        ui.spacing_mut().item_spacing.y = gap;
        let short = ui.clip_rect().height() < 318.;
        if width < 460. || (width < 600. && !short) {
            self.preview(ui, theme, true);
            changed |= self.sources(ui, theme, true);
        } else {
            let preview_width = if short {
                (width * 0.24).min(170.)
            } else {
                (width * 0.38).min(340.)
            };
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::Vec2::X * preview_width,
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(preview_width);
                        self.preview(ui, theme, short);
                    },
                );
                ui.add_space(gap);
                ui.vertical(|ui| {
                    changed |= self.sources(ui, theme, short);
                });
            });
        }
        if changed {
            self.result = self.target();
            self.revision = self.revision.wrapping_add(1);
            ui.ctx().request_repaint();
        }
        if self.cache.idle() && self.cache.shows(self.revision) {
            note_palette_mark(ui.ctx(), "poses.ready", ui.min_rect().center());
        }
        if self.motion.as_ref().is_some_and(|motion| motion.put) {
            return Outcome::Ok;
        }
        Outcome::Open
    }

    fn preview(&mut self, ui: &mut Ui, theme: &Theme, narrow: bool) {
        let width = ui.available_width().max(1.);
        let height = if narrow {
            (ui.clip_rect().height() * 0.25)
                .clamp(100., 178.)
                .min(width * 1.15)
        } else {
            (width * 1.12).min(374.)
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        note_palette_mark(ui.ctx(), "poses.orbit", rect.center());
        let before = self.angles;
        if response.dragged() {
            let delta = response.drag_delta();
            self.angles[0] = (self.angles[0] - delta.x * 0.65).rem_euclid(360.);
            self.angles[1] = (self.angles[1] + delta.y * 0.65).clamp(-85., 85.);
        }
        if response.double_clicked() {
            self.angles = super::preview::default_angles(self.body.kind);
        }
        if before != self.angles {
            self.revision = self.revision.wrapping_add(1);
        }
        let _ = ui::tooltip(response, &Tip::new(&tr!("pose-lib-orbit")), theme);
        let painter = ui.painter_at(rect);
        let radius = theme.radius(Radius::Md);
        painter.rect_filled(rect, radius, theme.surface(2));
        let (image, ready, failed) = self.cache.figure(
            ui,
            self.revision,
            self.body,
            self.result.as_ref().unwrap_or(&self.base),
            self.angles,
        );
        if let Some(image) = image.filter(|_| !failed) {
            let size = image.size_vec2();
            let scale = (width / size.x).min(height / size.y);
            painter.image(
                image.id(),
                Rect::from_center_size(rect.center(), size * scale),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                crate::panels::run_button::UNTINTED,
            );
        }
        if !ready && (image.is_none() || failed) {
            let label = if failed {
                tr!("cannot-draw-the-model")
            } else {
                tr!("pose-lib-loading")
            };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                theme.text_font(TextRole::Body),
                theme.text_muted(),
            );
        }
        let selected = self.selected.and_then(|i| self.entries.get(i));
        let name = match (self.motion.as_ref(), self.group, selected) {
            (Some(m), _, _) if m.clip.is_some() => tr!("pose-lib-frame-label", frame = m.frame + 1),
            (_, Group::Mirror, _) => tr!("pose-lib-mirror"),
            (_, _, Some(entry)) => entry.name.clone(),
            _ => tr!("pose-lib-current"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(name);
            if !ready && !failed && image.is_some() {
                ui.weak(tr!("pose-lib-updating"));
            }
            if !self.pins.is_empty() {
                ui.weak(tr!("pose-lib-pins", count = self.pins.len()));
            }
        });
        if !narrow {
            ui.weak(tr!("pose-lib-orbit"));
        }
    }

    fn sources(&mut self, ui: &mut Ui, theme: &Theme, narrow: bool) -> bool {
        let mut changed = false;
        let row = self.motion.is_none()
            && self.group != Group::Mirror
            && ui.available_width() >= 260.
            && (narrow || ui.available_width() < 435.);
        if row {
            ui.horizontal(|ui| {
                changed |= self.selectors(ui, theme, narrow, true);
            });
        } else {
            changed |= self.selectors(ui, theme, narrow, false);
        }
        let gallery = self.motion.is_none() && self.group != Group::Mirror;
        let short = ui.clip_rect().height() < 318. && ui.available_width() >= 340.;
        if short && gallery {
            ui.horizontal(|ui| {
                let width = ui.available_width();
                changed |= self.strength(ui, theme, width * 0.50);
                self.filter(ui, theme);
            });
        } else {
            changed |= self.strength(ui, theme, ui.available_width());
            if gallery {
                self.filter(ui, theme);
            }
        }
        if gallery {
            changed |= self.tiles(ui, theme, narrow);
        }
        if self.result.is_none() && self.selected.is_some() && !changed {
            ui.weak(tr!("pose-lib-no-fit"));
        }
        changed
    }

    fn strength(&mut self, ui: &mut Ui, theme: &Theme, width: f32) -> bool {
        ui::slider("poses-strength", &mut self.amount, 0.0..=100.0)
            .width(width)
            .label(&tr!("pose-lib-strength"))
            .suffix("%")
            .decimals(0)
            .show(ui, theme)
            .changed()
    }

    fn filter(&mut self, ui: &mut Ui, theme: &Theme) {
        let width = ui.available_width();
        ui::search_field("poses-filter", &mut self.search)
            .hint(&tr!("pose-lib-search"))
            .width(width)
            .show(ui, theme);
    }

    fn selectors(&mut self, ui: &mut Ui, theme: &Theme, narrow: bool, wide: bool) -> bool {
        let mut changed = false;
        if let Some(motion) = &mut self.motion {
            changed |= motion.ui(ui, theme);
        } else {
            let options = self
                .groups
                .iter()
                .copied()
                .map(Group::label)
                .collect::<Vec<_>>();
            let mut now = self
                .groups
                .iter()
                .position(|g| *g == self.group)
                .unwrap_or(0);
            if wide || narrow || ui.available_width() < 435. {
                let size = ui.available_width();
                ui::dropdown("poses-group", &mut now, &options)
                    .width(if wide { (size * 0.395).min(168.) } else { size })
                    .label(&tr!("pose-lib-source"))
                    .show(ui, theme);
            } else if let Some(picked) = ui::segmented("poses-group", &options, Some(now))
                .full_width()
                .show(ui, theme)
                .picked
            {
                now = picked;
            }
            if self.groups[now] != self.group {
                self.select_group(self.groups[now]);
                changed = true;
            }
        }

        if self.group == Group::Mirror {
            if !wide {
                changed |= self.mirror_controls(ui, theme);
            }
        } else {
            let kind = self
                .selected
                .and_then(|i| self.entries.get(i))
                .map(|entry| entry.kind)
                .or_else(|| self.group.preset())
                .unwrap_or(Kind::Body);
            let parts = source::parts(self.body.kind, kind);
            let labels = parts.iter().map(|(_, text)| text).collect::<Vec<_>>();
            let mut at = parts
                .iter()
                .position(|(part, _)| *part == self.part)
                .unwrap_or(0);
            if parts.len() > 1 {
                ui::dropdown("poses-part", &mut at, &labels)
                    .width(ui.available_width())
                    .label(&tr!("pose-lib-apply-to"))
                    .show(ui, theme);
            }
            if parts[at].0 != self.part {
                self.part = parts[at].0;
                changed = true;
            }
        }

        changed
    }

    fn mirror_controls(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        let mut changed = false;
        let options = [
            tr!("pose-lib-left-right"),
            tr!("pose-lib-right-left"),
            tr!("pose-lib-swap"),
        ];
        let from = [Some(Side::Left), Some(Side::Right), None];
        let mut index = from.iter().position(|&item| item == self.from).unwrap_or(0);
        if ui::dropdown("poses-mirror", &mut index, &options)
            .label(&tr!("pose-lib-direction"))
            .show(ui, theme)
            .changed()
        {
            self.from = from[index];
            changed = true;
        }
        ui.horizontal_wrapped(|ui| {
            for (key, label, value) in [
                ("poses-arms", tr!("pose-lib-arms"), &mut self.mirror.arms),
                ("poses-hands", tr!("pose-lib-hands"), &mut self.mirror.hands),
                ("poses-legs", tr!("pose-lib-legs"), &mut self.mirror.legs),
            ] {
                if ui::checkbox(key, &label, *value).show(ui, theme).clicked() {
                    *value = !*value;
                    changed = true;
                }
            }
        });
        ui.weak(tr!("pose-lib-mirror-note"));
        changed
    }

    fn tiles(&mut self, ui: &mut Ui, theme: &Theme, narrow: bool) -> bool {
        let mut changed = false;
        if self.group == Group::Saved
            && let Some(job) = &self.saving
        {
            if let Some(result) = job.take(ui) {
                self.saving = None;
                self.entries = result.unwrap_or_default();
                self.saved = Some(self.entries.clone());
            } else {
                ui.weak(tr!("pose-lib-reading"));
                return false;
            }
        }
        if self.entries.is_empty() {
            ui.weak(tr!("pose-lib-empty"));
            return false;
        }
        let query = self.search.trim().to_lowercase();
        let matches: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| query.is_empty() || entry.name.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect();
        if matches.is_empty() {
            ui.weak(tr!("pose-lib-no-match"));
        }
        let gap = theme.space(Space::P8);
        // Reserve the available space for one scrollable gallery. A
        // second scrollbar on the outer dialog would steal touch drags.
        let remaining = ui.clip_rect().bottom() - ui.cursor().top() - 3.;
        let height = if narrow {
            remaining.clamp(72., 480.)
        } else {
            remaining.clamp(108., 504.)
        };
        let key = self.group as usize;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("poses-scroll", key))
            .auto_shrink([false, false])
            .max_height(height);
        if ui.data_mut(|d| {
            let id = ui.scope_id().with(("pose-query", key));
            let old = d.get_temp_mut_or_default::<String>(id);
            if *old == query {
                false
            } else {
                old.clone_from(&query);
                true
            }
        }) {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show(ui, |ui| {
            let width = (ui.available_width() - gap).max(1.);
            let columns = ((width + gap) / 108.).floor().clamp(1., 6.) as usize;
            let w = ((width - gap * (columns - 1) as f32) / columns as f32)
                .floor()
                .max(1.);
            let desired = (w * 1.08).clamp(104., 134.);
            // If a row almost fits, trim the cards instead of hiding
            // all of its labels under the confirmation bar.
            let rows = ((height + gap) / (desired + gap)).ceil().max(1.);
            let fit = ((height + gap) / rows - gap).floor();
            let h = if fit >= desired * 0.83 && fit >= 94. {
                fit
            } else {
                desired.min(height.max(72.))
            };
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for row in matches.chunks(columns) {
                ui.horizontal(|ui| {
                    for &i in row {
                        let entry = &self.entries[i];
                        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let id = ui.scope_id().with(("poses", key, i));
                        let response = ui.interact(rect, id, Sense::click());
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::accesskit::Role::Button,
                                ui.is_enabled(),
                                self.selected == Some(i),
                                &entry.name,
                            )
                        });
                        if ui.clip_rect().contains(rect.center()) {
                            note_palette_mark(ui.ctx(), &format!("poses.entry.{i}"), rect.center());
                        }
                        if response.clicked() {
                            self.selected = Some(i);
                            // A saved hand or head has its own valid targets.
                            if !source::parts(self.body.kind, entry.kind)
                                .iter()
                                .any(|v| v.0 == self.part)
                            {
                                self.part = source::parts(self.body.kind, entry.kind)[0].0;
                            }
                            changed = true;
                        }
                        let selected = self.selected == Some(i);
                        let hovered = response.hovered() || response.has_focus();
                        let p = ui.painter_at(rect);
                        let rounded = theme.radius(Radius::Md);
                        p.rect_filled(
                            rect,
                            rounded,
                            theme.surface(if hovered || selected { 3 } else { 2 }),
                        );
                        if selected || hovered {
                            p.rect_stroke(
                                rect,
                                rounded,
                                Stroke::new(
                                    if selected {
                                        Theme::STRONG_STROKE
                                    } else {
                                        theme.hairline().width
                                    },
                                    if selected {
                                        theme.text
                                    } else {
                                        theme.border_strong()
                                    },
                                ),
                                StrokeKind::Inside,
                            );
                        }
                        let caption_height =
                            theme.line_height(TextRole::Caption) + theme.space(Space::P4);
                        let well = Rect::from_min_max(
                            rect.min,
                            rect.right_bottom() - egui::Vec2::Y * caption_height,
                        );
                        if let Some(image) = self.cache.tile(ui, (key, i), entry.kind, &entry.pose)
                        {
                            let size = image.size_vec2();
                            let ratio = (well.width() / size.x).min(well.height() / size.y);
                            p.image(
                                image.id(),
                                Rect::from_center_size(well.center(), size * ratio),
                                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                                crate::panels::run_button::UNTINTED,
                            );
                        }
                        let font = theme.text_font(TextRole::Caption);
                        let ink = if selected {
                            theme.text
                        } else {
                            theme.text_muted()
                        };
                        let mut layout =
                            egui::text::LayoutJob::simple_singleline(entry.name.clone(), font, ink);
                        layout.wrap.max_width = (w - gap * 1.5).max(1.);
                        layout.wrap.max_rows = 1;
                        let caption = p.layout_job(layout);
                        p.galley(
                            pos2(rect.center().x - caption.size().x * 0.5, well.bottom()),
                            caption,
                            ink,
                        );
                        let _ = ui::tooltip(response, &Tip::new(&entry.name), theme);
                    }
                });
            }
        });
        changed
    }
}
