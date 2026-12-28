//! Project-local swatches. Only the visible names and colors are read
//! from the arena. Personal sets remain accessible with the back arrow.

use egui::{Rect, RichText, Sense, Ui, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, ListRow, Space, TextRole};
use sue_wm::{AppletContext, Facts, ShellRequest, Theme};

use crate::doc::swatches;
use crate::panels::child;
use crate::studio::{SuePaint, swatches::rgb};

mod animation;

impl SuePaint {
    pub(super) fn project_colors_body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        self.project_colors.load(&cx.world.arena);
        let frame = self.project_frame(&cx.world.arena);
        let editing = self.project_colors.keys.showing
            && frame.is_some()
            && self.project_colors.selected.is_some();
        let density = Density::of(ui);
        let gap = theme.space(Space::P2);
        let height = density.control_height().min(body.height() / 3.0);
        let side = density
            .icon_button()
            .min(height)
            .min(body.width() / if frame.is_some() { 7.0 } else { 6.0 });
        if side <= 0.0 {
            return;
        }
        let top = Rect::from_min_size(body.min, vec2(body.width(), height));
        let bottom = top.translate(egui::Vec2::Y * (body.height() - height));
        let at = |x, row: Rect| {
            Rect::from_min_size(pos2(x, row.center().y - side * 0.5), vec2(side, side))
        };
        let left = at(body.left(), top);
        let back = if editing {
            tr!("swatch-time-back")
        } else {
            tr!("project-colors-back")
        };
        if ui::icon_button("project-colors-back", Icon::ArrowLeft, &back)
            .show_at(ui, left, theme)
            .clicked()
        {
            if editing {
                self.project_colors.keys.showing = false;
            } else {
                self.project_colors.showing = false;
            }
            return;
        }
        let mut action = None;
        let right = |i: f32| at(body.right() - i * (side + gap) + gap, top);
        let title = if editing {
            if self.project_colors.dirty() {
                tr!("swatch-time-dirty")
            } else {
                tr!("swatch-time-title")
            }
        } else if self.project_colors.dirty() {
            tr!("project-colors-unsaved")
        } else {
            tr!("project-colors")
        };
        let title_rect = Rect::from_min_max(
            pos2(left.right() + gap, top.top()),
            pos2(right(3.0).left() - gap, top.bottom()),
        );
        if title_rect.is_positive() {
            ui.put(
                title_rect,
                egui::Label::new(
                    RichText::new(title)
                        .font(theme.text_font(TextRole::BodyStrong))
                        .color(theme.text),
                )
                .truncate(),
            );
        }
        if ui::icon_button(
            "project-colors-save",
            Icon::Save,
            &tr!("project-colors-save"),
        )
        .show_at(ui, right(3.0), theme)
        .clicked()
        {
            cx.request(ShellRequest::Command("file.save".to_owned()));
        }
        for (command, icon, rect) in [
            ("color.project.undo", Icon::Undo, right(2.0)),
            ("color.project.redo", Icon::Redo, right(1.0)),
        ] {
            if self.swatch_button(ui, cx, command, icon, rect, theme) {
                action = Some(command);
            }
        }

        if editing && let Some(at) = frame {
            if let Some(command) = action {
                self.run(command, cx);
            }
            let area = Rect::from_min_max(pos2(body.left(), top.bottom() + gap), body.max);
            if area.is_positive() {
                let mut inner = child(ui, area, "project-color-keys");
                self.project_color_keys(&mut inner, cx, at, theme);
            }
            return;
        }

        let list = Rect::from_min_max(
            pos2(body.left(), top.bottom() + gap),
            pos2(body.right(), bottom.top() - gap),
        );
        if list.is_positive() {
            let mut inner = child(ui, list, "project-color-list");
            let reveal = self.project_colors.reveal.take();
            let palette = &self.project_colors;
            if palette.ids.is_empty() {
                ui::ScrollView::vertical("project-colors-empty").show(&mut inner, theme, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr!("project-colors-empty"))
                                .font(theme.text_font(TextRole::Caption))
                                .color(theme.text_muted()),
                        )
                        .wrap(),
                    );
                    if ui::button("project-add-start", &tr!("project-color-add-current"))
                        .full_width()
                        .show(ui, theme)
                        .clicked()
                    {
                        action = Some("color.project.add");
                    }
                    if ui::button("project-copy-start", &tr!("project-color-copy-set"))
                        .full_width()
                        .show(ui, theme)
                        .clicked()
                    {
                        action = Some("color.project.copy_set");
                    }
                });
            } else {
                inner.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
                let row = ListRow::height(theme, density, false);
                let mut pick = None;
                ui::ScrollView::vertical("project-colors-rows")
                    .on(theme.panel)
                    .show_rows(&mut inner, theme, row, palette.ids.len(), |ui, range| {
                        if let Some(index) = reveal {
                            let offset = (index as f32 - range.start as f32) * row;
                            let target = Rect::from_min_size(
                                ui.cursor().min + egui::Vec2::Y * offset,
                                vec2(ui.available_width(), row),
                            );
                            ui.scroll_to_rect_animation(
                                target,
                                Some(egui::Align::Center),
                                egui::style::ScrollAnimation::none(),
                            );
                        }
                        for &id in &palette.ids[range] {
                            let arena = &cx.world.arena;
                            let (Ok(entry), Some(color)) =
                                (arena.get_by_id(id), swatches::color(arena, id))
                            else {
                                ui.add_space(row);
                                continue;
                            };
                            let color = frame
                                .and_then(|at| swatches::animation::sample(arena, id, at.time()))
                                .unwrap_or(color);
                            let [r, g, b] = rgb(color);
                            let hex = crate::color::hex([r, g, b]);
                            let width = ui.available_width().max(0.0);
                            let chip = (row * 1.4).min(width * 0.32);
                            let mut item =
                                ListRow::new(("project-color", id.to_u128()), entry.name())
                                    .width(width - chip)
                                    .selected(palette.selected == Some(id));
                            let count =
                                frame.map_or(0, |_| swatches::animation::times(arena, id).len());
                            let note;
                            if count > 0 && list.width() >= 132.0 {
                                note = tr!("swatch-time-key-count", count = count);
                                item = item.note(&note);
                            } else if entry.name() != hex && list.width() >= 168.0 {
                                item = item.note(&hex);
                            }
                            let response = item.show(ui, theme).response;
                            let at =
                                Rect::from_min_size(response.rect.right_top(), vec2(chip, row));
                            let alpha = (color.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                            sue_wm::swatch(
                                ui,
                                at.shrink(gap.min(chip * 0.25)),
                                [r, g, b, alpha],
                                theme,
                            );
                            let sample = ui
                                .interact(at, response.id.with("sample"), Sense::click())
                                .on_hover_text(&hex);
                            if response.clicked() || sample.clicked() {
                                pick = Some(id);
                            }
                            if response.double_clicked() || sample.double_clicked() {
                                pick = Some(id);
                                action = Some(if count > 0 {
                                    "color.project.animate"
                                } else {
                                    "color.project.edit"
                                });
                            }
                        }
                    });
                if let Some(id) = pick {
                    self.pick_project_color(&cx.world.arena, id);
                }
            }
        }
        let can_link = self.state("color.project.link", &Facts::of(cx)).enabled;
        let linked = !can_link && self.state("color.project.unlink", &Facts::of(cx)).enabled;
        let buttons = [
            ("color.project.add", Icon::Plus),
            ("color.project.edit", Icon::Edit),
            ("color.project.rename", Icon::Rename),
            ("color.project.remove", Icon::Delete),
            ("color.project.new_fill", Icon::ToolFill),
            (
                if linked {
                    "color.project.unlink"
                } else {
                    "color.project.link"
                },
                Icon::Link,
            ),
            ("color.project.animate", Icon::Keyframes),
        ];
        let count = buttons.len() - usize::from(frame.is_none());
        let step = (body.width() - side) / (count - 1) as f32;
        for (i, (command, icon)) in buttons.into_iter().take(count).enumerate() {
            let rect = at(body.left() + i as f32 * step, bottom);
            if self.swatch_button(ui, cx, command, icon, rect, theme) {
                action = Some(command);
            }
        }
        if let Some(command) = action {
            self.run(command, cx);
        }
    }

    fn swatch_button(
        &self,
        ui: &Ui,
        cx: &AppletContext<'_>,
        command: &str,
        icon: Icon,
        rect: Rect,
        theme: &Theme,
    ) -> bool {
        let name = crate::commands::registry()
            .label(command)
            .unwrap_or_default();
        ui::icon_button(("project-swatch", command), icon, &name)
            .enabled(self.state(command, &Facts::of(cx)).enabled)
            .show_at(ui, rect, theme)
            .clicked()
    }
}
