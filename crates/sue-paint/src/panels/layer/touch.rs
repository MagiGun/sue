//! A touch list has no drag handles. Swiping a row scrolls it, and the
//! Actions page provides explicit moves. Use the palette's actual
//! selection events, thumbnail cache, property editing and commands.

use egui::{Id, Rect, Sense, Ui, pos2, vec2};
use sue_core::EntityId;
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Space, TextRole};
use sue_wm::{AppletContext, Facts, Theme};

use super::{FOLD_COMMANDS, RowEvents, SuePaint, folded_parent, mark_active_folder};
use crate::doc;
use crate::panels::child;

const QUICK: [&str; 5] = [
    "layer.new",
    "layer.new.folder",
    "layer.duplicate",
    "layer.toggle.lock",
    "layer.delete",
];
const EXTRA: [&str; 6] = [
    "layer.new.vector",
    "layer.toggle.clip",
    "layer.toggle.lock_alpha",
    "layer.mask.outside",
    "layer.mask.edit",
    "layer.merge_down",
];

/// Place controls and list side by side on short landscape displays.
/// Reserve enough space for both the title and the pick button.
fn parts(body: Rect, gap: f32, quick: f32) -> (Rect, Rect) {
    let line = Density::Touch.control_height();
    if body.width() >= 576.0 && body.height() < 360.0 {
        let width = (body.width() * 0.46).clamp(284.0, 320.0);
        let split = body.left() + width;
        (
            Rect::from_min_max(body.min, pos2(split, body.bottom())),
            Rect::from_min_max(pos2(split + gap, body.top()), body.max),
        )
    } else {
        let split = body.top() + line + quick + gap;
        (
            Rect::from_min_max(body.min, pos2(body.right(), split)),
            Rect::from_min_max(pos2(body.left(), split + gap), body.max),
        )
    }
}

fn slot(area: Rect, index: usize, count: usize, gap: f32) -> Rect {
    let width = (area.width() - gap * (count - 1) as f32) / count as f32;
    Rect::from_min_size(
        pos2(area.left() + index as f32 * (width + gap), area.top()),
        vec2(width, area.height()),
    )
}

// Give Duplicate the spare width first. Keep all six controls on a
// single row, with equal targets when no spare space remains.
fn quick_slot(area: Rect, index: usize, gap: f32, simple: bool) -> Rect {
    if !simple {
        return slot(area, index, 6, gap);
    }
    let gap = (gap * 0.5).min(((area.width() - 6. * Density::Touch.icon_button()) / 5.).max(0.));
    let room = area.width() - 5. * gap;
    let spare = (room - 6. * Density::Touch.icon_button()).clamp(0., 20.);
    let width = (room - spare) / 6.;
    let x = area.left() + index as f32 * (width + gap) + if index > 2 { spare } else { 0. };
    let w = if index == 2 { width + spare } else { width };
    Rect::from_min_size(pos2(x, area.top()), vec2(w, area.height()))
}

// Prefer complete rows over a few extra points of padding. Grow only
// after enough room is reserved for the next reachable row (up to five).
fn row_height(height: f32, gap: f32) -> f32 {
    let slots = ((height + gap) / (48. + gap)).floor().clamp(1., 5.);
    ((height + gap) / slots - gap).floor().clamp(48., 56.)
}

fn filter_id(picture: EntityId) -> Id {
    Id::unique(("sue-touch-layer-filter", picture))
}

impl SuePaint {
    /// Blending and opacity stay together. Filter temporarily replaces
    /// them on the narrow layout, leaving the list in the same place.
    pub(crate) fn touch_layer_list(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(picture) = self.picture() else {
            crate::dialogs::note(ui, &tr!("no-canvas"), theme);
            return;
        };
        let line = Density::Touch.control_height();
        let gap = theme.space(Space::P4);
        let simple = self.simple_sheet(cx);
        let quick = if simple && body.height() >= 210. {
            line + theme.space(Space::P8)
        } else {
            line
        };
        let (controls, list) = parts(body, gap, quick);
        let filter = filter_id(picture);
        let mut query = ui.data(|data| data.get_temp::<String>(filter));
        let searching = query.is_some();
        let focus = filter.with("open-keyboard");
        let current = self.layer_info(&cx.world.arena);
        let bar = |n: u32| {
            let height = if n == 1 { quick } else { line };
            Rect::from_min_size(
                pos2(
                    controls.left(),
                    controls.top()
                        + n as f32 * (line + gap)
                        + if n >= 2 { quick - line } else { 0. },
                ),
                vec2(controls.width(), height),
            )
        };
        if let Some(text) = &mut query {
            let name = tr!("phone-filter-layers");
            let response = ui::search_field(("touch-layer-query", picture), text)
                .label(&name)
                .hint(&name)
                .show_at(ui, bar(0), theme);
            // Focus once on entry. Returning from a page, scrolling the
            // list and closing the keyboard must not summon it again.
            if simple && let Some(button) = ui.data(|d| d.get_temp::<Rect>(focus)) {
                ui.data_mut(|d| d.remove::<Rect>(focus));
                response.request_focus();
                // Find opens an empty field away from the tap. The browser
                // keyboard must be requested during the same gesture. Cover
                // both targets for this one pass, then use the normal caret.
                let global = ui
                    .ctx()
                    .layer_transform_to_global(ui.layer_id())
                    .unwrap_or_default();
                let field = response.rect;
                let line_height = field.height() * 0.5;
                let caret = Rect::from_center_size(
                    field.left_center() + egui::Vec2::X * field.height(),
                    vec2(theme.hairline().width, line_height),
                );
                ui.output_mut(|out| {
                    out.ime = Some(egui::output::IMEOutput {
                        purpose: egui::IMEPurpose::Normal,
                        rect: global * field.union(button),
                        cursor_rect: global * caret,
                        should_interrupt_composition: false,
                    });
                });
            }
            if response.changed() {
                ui.data_mut(|data| data.insert_temp(filter, text.clone()));
            }
        } else if let Some(color) = self.blend_and_opacity(ui, bar(0), current.as_ref(), cx, theme)
        {
            self.palette_color_menu(ui, color, cx, theme);
        }
        let mut command = None;
        let facts = Facts::of(cx);
        let captions = simple.then(|| {
            [
                tr!("phone-layer-add"),
                tr!("phone-layer-folder"),
                tr!("duplicate"),
                if current.as_ref().is_some_and(|info| info.locked) {
                    tr!("phone-layer-unlock")
                } else {
                    tr!("phone-layer-lock")
                },
                tr!("delete"),
                if searching {
                    tr!("done")
                } else {
                    tr!("phone-layer-find")
                },
            ]
        });
        for (i, key) in QUICK.iter().enumerate() {
            let caption = captions.as_ref().map(|names| names[i].as_str());
            if self.touch_command_caption(
                ui,
                quick_slot(bar(1), i, gap, simple),
                key,
                caption,
                &facts,
                theme,
            ) {
                command = Some(*key);
            }
        }
        let name = tr!("search-layer");
        let icon = if simple && searching {
            Icon::Check
        } else {
            Icon::Search
        };
        let mut find = ui::icon_button("touch-layer-filter", icon, &name).selected(searching);
        if let Some(names) = &captions {
            find = find
                .strong_caption(&names[5])
                .min_icon_size(theme.space(Space::P24));
        }
        let search = find.show_at(ui, quick_slot(bar(1), 5, gap, simple), theme);
        if search.clicked() {
            ui.data_mut(|data| {
                if searching {
                    data.remove::<String>(filter);
                } else {
                    data.insert_temp(filter, String::new());
                    if simple {
                        data.insert_temp(focus, search.rect);
                    }
                }
            });
            if simple && !searching {
                ui.ctx()
                    .request_discard("open the layer filter on the Find tap");
            }
        }
        if controls.height() >= quick + line * 2.0 + gap * 2.0 {
            for (i, key) in EXTRA.iter().enumerate() {
                if self.touch_command_button(
                    ui,
                    slot(bar(2), i, EXTRA.len(), gap),
                    key,
                    &facts,
                    theme,
                ) {
                    command = Some(*key);
                }
            }
        }
        if let Some(key) = command {
            self.run(key, cx);
            return;
        }
        if !list.is_positive() {
            return;
        }
        let stack = doc::layers(&cx.world.arena, picture);
        let query = query.unwrap_or_default().trim().to_lowercase();
        let shown: Vec<_> = stack
            .iter()
            .rev()
            .filter_map(|info| {
                if !query.is_empty() && !info.name.to_lowercase().contains(&query) {
                    return None;
                }
                let parents = doc::folders_around(&cx.world.arena, info.id);
                if query.is_empty() && parents.iter().any(|id| !doc::is_open(&cx.world.arena, *id))
                {
                    return None;
                }
                Some((info, parents.len()))
            })
            .collect();
        let mut inner = child(ui, list, "touch-layer-list");
        inner.spacing_mut().item_spacing.y = if simple { theme.space(Space::P2) } else { gap };
        if shown.is_empty() {
            crate::dialogs::note(&mut inner, &tr!("phone-no-layers"), theme);
            return;
        }
        let height = if simple {
            row_height(list.height(), inner.spacing().item_spacing.y)
        } else {
            line + theme.space(Space::P8)
        };
        let target = if simple {
            theme.space(Space::P48)
        } else {
            line
        };
        let glyph = if simple {
            theme.space(Space::P24)
        } else {
            Density::Touch.icon()
        };
        let name_role = if simple {
            TextRole::Title
        } else {
            TextRole::Body
        };
        let detail = if simple {
            TextRole::Body
        } else {
            TextRole::Caption
        };
        let top = if simple {
            let lines = ui.fonts_mut(|fonts| {
                fonts.row_height(&theme.text_font(name_role))
                    + fonts.row_height(&theme.text_font(detail))
            });
            ((height - lines) * 0.5).max(0.)
        } else {
            gap
        };
        let mut events = RowEvents::default();
        let selected = current.map(|info| info.id);
        let parent = selected
            .filter(|_| query.is_empty())
            .and_then(|id| folded_parent(&cx.world.arena, id));
        let reveal = self
            .layer_palette
            .reveal
            .and_then(|id| shown.iter().position(|(info, _)| info.id == id));
        ui::ScrollView::vertical(("touch-layer-rows", picture, query.as_str()))
            .on(theme.panel)
            .min_scrolled_height(0.0)
            .show_rows(&mut inner, theme, height, shown.len(), |ui, rows| {
                // An offscreen row has no widget yet. Locate it relative
                // to the first row drawn, including the gap between rows.
                if let Some(index) = reveal {
                    let step = height + ui.spacing().item_spacing.y;
                    let y = ui.cursor().top() + (index as f32 - rows.start as f32) * step;
                    ui.scroll_to_rect_animation(
                        Rect::from_min_size(
                            pos2(ui.cursor().left(), y),
                            vec2(ui.available_width(), height),
                        ),
                        Some(egui::Align::Center),
                        egui::style::ScrollAnimation::none(),
                    );
                    self.layer_palette.reveal = None;
                }
                for index in rows {
                    let (info, depth) = shown[index];
                    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), height));
                    let active = selected == Some(info.id);
                    let also = self.doc().is_some_and(|doc| doc.picked.contains(&info.id));
                    if active || also {
                        ui.painter().rect_filled(
                            rect,
                            theme.radius(ui::Radius::Sm),
                            theme.fill_selected(),
                        );
                    }
                    let eye = Rect::from_min_size(rect.min, vec2(target, height));
                    let right = Rect::from_min_size(
                        pos2(rect.right() - target, rect.top()),
                        vec2(target, height),
                    );
                    let visible = info.style.visible;
                    let label = if visible {
                        tr!("phone-hide", name = info.name.as_str())
                    } else {
                        tr!("phone-show", name = info.name.as_str())
                    };
                    if ui::icon_button(
                        ("touch-eye", info.id),
                        if visible { Icon::Eye } else { Icon::EyeOff },
                        &label,
                    )
                    .min_icon_size(glyph)
                    .show_at(ui, eye, theme)
                    .clicked()
                    {
                        events.toggle = Some((info.id, !visible));
                    }
                    let folder = doc::is_folder(&cx.world.arena, info.id);
                    let open = folder && doc::is_open(&cx.world.arena, info.id);
                    let mask = doc::mask_of(&cx.world.arena, info.id).is_some();
                    let editing = active && self.doc().is_some_and(|doc| doc.mask_edit);
                    let (symbol, name, on) = if folder {
                        (
                            if open {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            },
                            if parent == Some(info.id) {
                                tr!("open-active-layer-folder", name = info.name.as_str())
                            } else {
                                tr!("phone-fold", name = info.name.as_str())
                            },
                            false,
                        )
                    } else if mask {
                        (
                            Icon::LayerMask,
                            tr!("phone-mask", name = info.name.as_str()),
                            editing,
                        )
                    } else {
                        (
                            if also || active {
                                Icon::Check
                            } else {
                                Icon::Plus
                            },
                            tr!("phone-select", name = info.name.as_str()),
                            also,
                        )
                    };
                    if active && !folder && !mask {
                        // A selection mark, never a disabled action. Keep
                        // its contrast high even on dark muted themes.
                        sue_wm::icons::paint(
                            ui.painter(),
                            Rect::from_center_size(right.center(), egui::Vec2::splat(glyph)),
                            Icon::Check,
                            theme.text,
                        );
                    } else if ui::icon_button(("touch-also", info.id), symbol, &name)
                        .selected(on)
                        .min_icon_size(glyph)
                        .show_at(ui, right, theme)
                        .clicked()
                    {
                        if folder {
                            events.fold = Some((info.id, !open));
                        } else if mask {
                            events.mask = Some(info.id);
                        } else {
                            events.also = Some(info.id);
                        }
                    }
                    let content = Rect::from_min_max(eye.right_top(), right.left_bottom());
                    let pick = ui.interact(
                        content,
                        ui.scope_id().with(("touch-pick", info.id)),
                        Sense::click(),
                    );
                    pick.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            true,
                            active || also,
                            &info.name,
                        )
                    });
                    if pick.clicked() {
                        events.pick = Some(info.id);
                        if editing && let Some(doc) = self.doc_mut() {
                            doc.mask_edit = false;
                        }
                    }
                    let side = if simple { line } else { line - gap };
                    let left = content.left() + gap * (depth.min(4) as f32);
                    let thumb = Rect::from_min_size(
                        pos2(left, content.center().y - side * 0.5),
                        vec2(side, side),
                    );
                    if ui.is_rect_visible(thumb) {
                        self.layer_thumbnail(ui, thumb, info.id, info.revision, cx, theme);
                        if parent == Some(info.id) {
                            mark_active_folder(ui.painter(), thumb, theme);
                        }
                    }
                    let text =
                        Rect::from_min_max(pos2(thumb.right() + gap, rect.top()), content.max);
                    if text.width() > 0.0 {
                        let mut row = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(text)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        row.set_clip_rect(text.intersect(ui.clip_rect()));
                        row.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
                        row.add_space(top);
                        let name = egui::RichText::new(&info.name)
                            .font(theme.text_font(name_role))
                            .color(if visible {
                                theme.text
                            } else {
                                theme.text_muted()
                            });
                        row.add(
                            egui::Label::new(name)
                                .truncate()
                                .selectable(false)
                                .sense(Sense::hover()),
                        );
                        let mode = sue_lang::translate("model", info.style.blend.label());
                        let status = tr!(
                            "phone-layer-style",
                            opacity = sue_lang::number(f64::from(info.style.opacity) * 100.0, 0),
                            mode = mode
                        );
                        let status = if info.locked {
                            tr!("phone-layer-locked", status = status)
                        } else {
                            status
                        };
                        row.add(
                            egui::Label::new(
                                egui::RichText::new(status)
                                    .font(theme.text_font(detail))
                                    .color(theme.text_muted()),
                            )
                            .truncate()
                            .selectable(false)
                            .sense(Sense::hover()),
                        );
                    }
                }
            });
        self.row_events(events, &stack, cx);
    }

    /// Return to the list after an action that reveals a row there.
    pub(crate) fn touch_layer_actions(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        let mut inner = child(ui, body, "touch-layer-actions");
        let mut command = None;
        let current = self.layer_info(&cx.world.arena);
        let facts = Facts::of(cx);
        let registry = crate::commands::registry();
        let groups: &[&[&str]] = &[
            // Keep both move targets visible above the fold on a short phone.
            &["layer.order.up", "layer.order.down"],
            &FOLD_COMMANDS,
            &[
                "layer.properties",
                "layer.toggle.lock",
                "layer.toggle.lock_alpha",
                "layer.toggle.clip",
                "layer.toggle.reference",
                "layer.toggle.draft",
                "layer.toggle.layer_color",
            ],
            &[
                "layer.new",
                "layer.new.vector",
                "layer.new.folder",
                "layer.duplicate",
                "layer.folder_insert",
                "layer.ungroup",
            ],
            &[
                "layer.mask.outside",
                "layer.mask.inside",
                "layer.mask.toggle",
                "layer.mask.edit",
                "palette.mask_link",
                "layer.mask.apply",
                "layer.mask.delete",
            ],
            &[
                "layer.link.paste",
                "layer.rasterize",
                "layer.convert",
                "layer.transfer_down",
                "layer.merge_down",
                "layer.merge_selected",
                "layer.merge_visible_here",
                "layer.merge_visible",
                "layer.delete",
            ],
        ];
        ui::ScrollView::vertical("touch-layer-action-items")
            .on(theme.panel)
            .show(&mut inner, theme, |ui| {
                if let Some(info) = &current {
                    ui::heading(ui, &info.name, theme);
                }
                for (index, group) in groups.iter().enumerate() {
                    if index > 0 {
                        ui::divider(ui, theme);
                    }
                    for &key in *group {
                        let (name, icon, enabled, on) = if key == "palette.mask_link" {
                            let mask = current
                                .as_ref()
                                .filter(|info| doc::mask_of(&cx.world.arena, info.id).is_some());
                            (
                                tr!("phone-link-mask"),
                                Icon::Link,
                                mask.is_some(),
                                mask.is_some_and(|info| doc::mask_linked(&cx.world.arena, info.id)),
                            )
                        } else {
                            let Some((entry, _)) = registry.find(key) else {
                                continue;
                            };
                            let icon = Icon::from_name(entry.icon).unwrap_or(Icon::Layers);
                            let state = self.state(key, &facts);
                            let (name, icon) = match key {
                                "layer.order.up" => (tr!("phone-move-up"), Icon::ArrowUp),
                                "layer.order.down" => (tr!("phone-move-down"), Icon::ArrowDown),
                                _ => (registry.label(key).unwrap_or_default(), icon),
                            };
                            (name, icon, state.enabled, state.checked == Some(true))
                        };
                        if ui::list_row(("touch-layer-command", key), &name)
                            .icon(icon)
                            .enabled(enabled)
                            .selected(on)
                            .show(ui, theme)
                            .response
                            .clicked()
                        {
                            command = Some(key);
                        }
                    }
                }
            });
        if let Some(key) = command {
            self.palette_command(key, cx);
            if FOLD_COMMANDS.contains(&key)
                && let Some(picture) = self.picture()
            {
                ui.data_mut(|data| data.remove::<String>(filter_id(picture)));
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mobile_sheet_duplicate_borrows_only_spare_space() {
        for (h, n) in [(102., 2.), (170., 3.), (274., 5.)] {
            let row = row_height(h, 2.);
            assert!(row >= 48. && n * row + (n - 1.) * 2. <= h);
        }
        for width in [280., 284., 302., 342., 734.] {
            let strip = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 52.));
            let mut last = 0.;
            for i in 0..6 {
                let rect = quick_slot(strip, i, 4., true);
                assert!(rect.width() >= 43.99 && rect.left() >= last);
                assert!(rect.right() <= width + 0.01);
                last = rect.right();
                assert_eq!(quick_slot(strip, i, 4., false), slot(strip, i, 6, 4.));
            }
            assert!((last - width).abs() < 0.01);
            assert!(
                quick_slot(strip, 2, 4., true).width() > quick_slot(strip, 3, 4., true).width()
            );
        }
    }
    #[test]
    fn mobile_sheet_layer_rows_and_commands_fit_both_phone_orientations() {
        for body in [vec2(302.0, 383.0), vec2(622.0, 190.0), vec2(734.0, 570.0)] {
            let (controls, rows) = parts(
                Rect::from_min_size(egui::Pos2::ZERO, body),
                4.0,
                Density::Touch.control_height(),
            );
            assert!(!controls.intersects(rows));
            assert!(rows.height() >= 3.0 * 52.0 && rows.width() >= 260.0);
            assert!(slot(controls, 0, 6, 4.0).width() >= 44.0);
        }
    }
}
