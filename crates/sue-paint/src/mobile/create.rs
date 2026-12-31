//! The touch canvas chooser. Registered templates keep their original
//! actions. The built-in image and custom size cards get direct controls.

use egui::text::{LayoutJob, TextWrapping};
use egui::{Color32, Rect, Sense, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};
use sue_wm::Theme;
use sue_wm::icons::{self, Icon};
use sue_wm::ui::{self, Radius, TextRole};

use super::bars::{GLYPH, TARGET};
use super::{Act, NewCanvas};
use crate::doc::{MAX_SIDE, NewPicture};
use crate::templates::{CanvasTemplate, CanvasTemplates, Make};

const GAP: f32 = 10.0;
const CUSTOM_HEIGHT: f32 = 184.0;

/// Dimensions are kept in source pixels, independent of screen rotation.
#[derive(Debug)]
pub(super) struct Custom {
    width: f64,
    height: f64,
    clear: bool,
    pub(super) changed: bool,
}

impl Default for Custom {
    fn default() -> Self {
        let initial = NewPicture::default();
        Self {
            width: f64::from(initial.width),
            height: f64::from(initial.height),
            clear: initial.paper.is_none(),
            changed: false,
        }
    }
}

impl Custom {
    pub(super) fn spec(&self) -> NewPicture {
        let mut spec = NewPicture {
            width: (self.width.round() as u32).clamp(1, MAX_SIDE),
            height: (self.height.round() as u32).clamp(1, MAX_SIDE),
            ..NewPicture::default()
        };
        if self.clear {
            spec.paper = None;
        }
        spec
    }

    /// A convenient shape preset never enlarges the longer side.
    /// Round the short side once from the original pixel length.
    fn ratios(&mut self, ui: &Ui, row: Rect, theme: &Theme) {
        let long = self.width.max(self.height);
        for (i, (w, h)) in [(1, 1), (4, 5), (9, 16), (16, 9)].into_iter().enumerate() {
            let name = format!("{w}:{h}");
            let scale = long / f64::from(w.max(h));
            let target = [w, h].map(|n| (scale * f64::from(n)).round().max(1.));
            let width = (row.width() - 12.) / 4.;
            let at = Rect::from_min_size(
                pos2(row.left() + (width + 4.) * i as f32, row.top()),
                vec2(width, row.height()),
            );
            if ui::toggle_button(
                ("touch-aspect", i),
                &name,
                [self.width, self.height] == target,
            )
            .show_at(ui, at, theme)
            .clicked()
            {
                [self.width, self.height] = target;
                self.changed = true;
            }
        }
    }

    fn edit(&mut self, ui: &mut Ui, card: Rect, theme: &Theme) -> bool {
        frame(ui, card, false, theme);
        let inner = card.shrink(12.0);
        let heading = Rect::from_min_size(inner.min, vec2(inner.width() - 42.0, 27.0));
        label(
            ui,
            heading,
            &tr!("template-custom-size"),
            TextRole::Title,
            theme,
        );
        let preview =
            Rect::from_center_size(heading.right_center() + vec2(23.0, 0.0), vec2(36.0, 26.0));
        paper(
            ui,
            preview,
            self.width as f32 / self.height as f32,
            self.clear,
            theme,
        );
        let fields = Rect::from_min_size(
            inner.left_top() + vec2(0.0, 59.0),
            vec2(inner.width(), TARGET),
        );
        let button = Rect::from_center_size(fields.center(), Vec2::splat(TARGET));
        let width = ((fields.width() - TARGET) / 2.0 - 4.0).max(0.0);
        let px = tr!("px");
        for (left, name, side) in [
            (fields.left(), "width-2", &mut self.width),
            (fields.right() - width, "height-2", &mut self.height),
        ] {
            let field = Rect::from_min_size(pos2(left, fields.top()), vec2(width, TARGET));
            let title = tr!(name);
            label(
                ui,
                field.translate(vec2(0.0, -34.0)),
                &title,
                TextRole::Caption,
                theme,
            );
            self.changed |= ui::number_field(("sue-touch-dimension", name), side)
                .range(1.0..=f64::from(MAX_SIDE))
                .speed(2.0)
                .step(1.0)
                .label(&title)
                .suffix(&px)
                .show_at(ui, field, theme)
                .changed();
        }
        if ui::icon_button(
            "sue-touch-rotate-size",
            Icon::Swap,
            &tr!("swap-width-and-height"),
        )
        .min_icon_size(GLYPH)
        .show_at(ui, button, theme)
        .clicked()
        {
            std::mem::swap(&mut self.width, &mut self.height);
            self.changed = true;
        }
        let mut row = inner;
        row.min.y = inner.bottom() - TARGET;
        if card.height() >= CUSTOM_HEIGHT + TARGET {
            self.ratios(ui, row.translate(vec2(0., -TARGET - 6.)), theme);
        }
        let mut create = row;
        create.min.x = row.right() - (row.width() * 0.45).min(176.0);
        row.max.x = create.left() - 8.0;
        if ui::checkbox("sue-touch-clear", &tr!("mobile-transparent"), self.clear)
            .show_at(ui, row, theme)
            .clicked()
        {
            self.clear = !self.clear;
            self.changed = true;
        }
        ui::button("sue-touch-create", &tr!("mobile-create"))
            .primary()
            .icon(Icon::Plus)
            .show_at(ui, create, theme)
            .clicked()
    }
}

impl NewCanvas {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        category: usize,
        templates: &CanvasTemplates,
        theme: &Theme,
    ) -> Option<Act> {
        let bounds = ui.max_rect();
        let inset = if bounds.height() < 360.0 { 8.0 } else { 14.0 };
        let body = bounds.shrink(inset);
        let body =
            Rect::from_center_size(body.center(), vec2(body.width().min(864.0), body.height()));
        let mut page = ui.new_child(UiBuilder::new().max_rect(body));
        let categories = templates.categories();
        let labels: Vec<_> = categories
            .iter()
            .map(|(_, label)| crate::localize(label))
            .collect();
        let (id, _) = categories.get(category)?;
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt(("sue-touch-canvas-grid", category))
            .auto_shrink([false, false])
            .show(&mut page, |ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                let width = ui.available_width();
                let single = width >= 590.0 && labels.len() <= 4;
                let (_, mut actions) = ui.allocate_space(vec2(width, TARGET));
                let tabs = if single {
                    let mut rect = actions;
                    actions.min.x = actions.right() - 280.0;
                    rect.max.x = actions.left() - GAP;
                    rect
                } else {
                    ui.allocate_space(vec2(width, TARGET)).1
                };
                let mut import = actions;
                import.max.x = import.left() + (actions.width() - GAP) * 0.39;
                let mut advanced = actions;
                advanced.min.x = import.right() + GAP;
                if ui::button("sue-touch-import", &tr!("start-import"))
                    .icon(Icon::Picture)
                    .show_at(ui, import, theme)
                    .clicked()
                {
                    action = Some(Act::ImportImage);
                }
                let settings = tr!("start-advanced-settings");
                let mut button = ui::button("sue-touch-advanced", &settings);
                if advanced.width() > 176.0 {
                    button = button.icon(Icon::Settings);
                }
                if button.show_at(ui, advanced, theme).clicked() {
                    action = Some(Act::Advanced(category));
                }
                // Additional registered categories wrap onto their own line.
                let per_row = if tabs.width() < 320. && labels.len() == 4 {
                    2
                } else {
                    (tabs.width() / 80.0).floor().max(1.0) as usize
                };
                for (i, names) in labels.chunks(per_row).enumerate() {
                    let row = if i == 0 {
                        tabs
                    } else {
                        ui.allocate_space(vec2(width, TARGET)).1
                    };
                    let start = i * per_row;
                    let active = category.checked_sub(start).filter(|n| *n < names.len());
                    if let Some(index) = ui::segmented(("sue-touch-categories", i), names, active)
                        .show_at(ui, row, theme)
                        .picked
                    {
                        self.category = Some(start + index);
                    }
                }
                let mut custom = false;
                let cards: Vec<_> = templates
                    .of(id)
                    .filter(|template| match template.id.as_str() {
                        "sue_paint.from_image" => false,
                        "sue_paint.custom" => {
                            custom = true;
                            false
                        }
                        _ => true,
                    })
                    .collect();
                let mut first = 0;
                if custom {
                    let height = if body.height() >= 460. {
                        CUSTOM_HEIGHT + TARGET + 6.
                    } else {
                        CUSTOM_HEIGHT
                    };
                    let (_, mut card) = ui.allocate_space(vec2(width, height));
                    if width >= 520.0
                        && let Some(template) = cards.first()
                    {
                        let mut adjacent = card;
                        card.max.x = card.left() + (width - GAP) * 0.6;
                        adjacent.min.x = card.right() + GAP;
                        if preset(ui, adjacent, template, self.screen, theme) {
                            action = Some(Act::Template(template.id.clone()));
                        }
                        first = 1;
                    }
                    if self.custom.edit(ui, card, theme) {
                        action = Some(Act::Create);
                    }
                }
                let columns = if width >= 528.0 { 3 } else { 1 };
                let height = if columns == 1 { 86.0 } else { CUSTOM_HEIGHT };
                let cell = (width + GAP) / columns as f32 - GAP;
                for chunk in cards[first..].chunks(columns) {
                    let (_, row) = ui.allocate_space(vec2(width, height));
                    for (column, template) in chunk.iter().enumerate() {
                        let left = row.left() + column as f32 * (cell + GAP);
                        let card = Rect::from_min_size(pos2(left, row.top()), vec2(cell, height));
                        if preset(ui, card, template, self.screen, theme) {
                            action = Some(Act::Template(template.id.clone()));
                        }
                    }
                }
            });
        action
    }
}

fn frame(ui: &Ui, card: Rect, hover: bool, theme: &Theme) {
    let fill = if hover {
        theme.fill_hover()
    } else {
        theme.surface(1)
    };
    ui.painter()
        .rect_filled(card, theme.corner(Radius::Lg), fill);
    ui.painter().rect_stroke(
        card,
        theme.corner(Radius::Lg),
        theme.hairline(),
        StrokeKind::Inside,
    );
}

fn label(ui: &Ui, rect: Rect, text: &str, role: TextRole, theme: &Theme) {
    let color = if role == TextRole::Caption {
        theme.text_muted()
    } else {
        theme.text
    };
    let mut job = LayoutJob::simple_singleline(text.to_owned(), theme.text_font(role), color);
    job.wrap = TextWrapping::truncate_at_width(rect.width().max(0.0));
    let line = ui.painter().layout_job(job);
    ui.painter().galley(
        rect.left_center() - vec2(0.0, line.size().y / 2.0),
        line,
        color,
    );
}

fn paper(ui: &Ui, frame: Rect, ratio: f32, clear: bool, theme: &Theme) {
    let height = frame.height().min(frame.width() / ratio.max(0.001));
    let width = (height * ratio).max(4.0);
    let rect = Rect::from_center_size(frame.center(), vec2(width, height.max(4.0)));
    let painter = ui.painter();
    painter.rect_filled(
        rect.translate(vec2(2.0, 2.0)),
        2.0,
        Color32::from_black_alpha(50),
    );
    painter.rect_filled(rect, 1.0, Color32::WHITE);
    if clear {
        let painter = painter.with_clip_rect(rect);
        for j in 0..(rect.height() / 5.0).ceil() as usize {
            for i in 0..(rect.width() / 5.0).ceil() as usize {
                if (i + j) % 2 == 0 {
                    let origin = rect.min + vec2(i as f32, j as f32) * 5.0;
                    painter.rect_filled(
                        Rect::from_min_size(origin, Vec2::splat(5.0)),
                        0.0,
                        Color32::LIGHT_GRAY,
                    );
                }
            }
        }
    }
    painter.rect_stroke(rect, 1.0, theme.hairline(), StrokeKind::Inside);
}

fn preset(ui: &Ui, card: Rect, template: &CanvasTemplate, screen: [u32; 2], theme: &Theme) -> bool {
    let response = ui.interact(card, ui.scope_id().with(&template.id), Sense::click());
    let size = template.size_text(screen);
    let name = if template.name.is_empty() {
        size.clone()
    } else {
        crate::localize(&template.name)
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &name));
    if ui.is_rect_visible(card) {
        frame(ui, card, response.hovered(), theme);
        ui::focus_ring(ui, &response, theme.radius(Radius::Lg), theme);
        let inner = card.shrink(12.0);
        let mut preview = inner;
        let mut text = inner;
        if card.height() < 120.0 {
            preview.max.x = preview.left() + preview.height();
            text.min.x = preview.right() + 14.0;
        } else {
            preview.max.y = inner.bottom() - 54.0;
            text.min.y = preview.bottom() + 10.0;
        }
        if let Some(spec) = template.picture(screen) {
            paper(
                ui,
                preview,
                spec.width as f32 / spec.height as f32,
                false,
                theme,
            );
        } else {
            let icon = match template.make {
                Make::FromMovie => Icon::Film,
                Make::FromImage => Icon::Picture,
                Make::Endless => Icon::DocEndless,
                _ => Icon::Plus,
            };
            icons::paint(
                ui.painter(),
                Rect::from_center_size(preview.center(), Vec2::splat(34.0)),
                icon,
                theme.text,
            );
        }
        let arrow = Rect::from_center_size(text.right_center() - vec2(8.0, 0.0), Vec2::splat(18.0));
        icons::paint(ui.painter(), arrow, Icon::ChevronRight, theme.text_muted());
        text.max.x = arrow.left() - 4.0;
        let detail = match template.make {
            Make::Size { dpi, .. } if template.name.is_empty() => format!("{dpi:.0}{}", tr!("dpi")),
            _ => size,
        };
        if detail.is_empty() {
            label(ui, text, &name, TextRole::Title, theme);
        } else {
            label(
                ui,
                text.translate(vec2(0.0, -10.0)),
                &name,
                TextRole::Title,
                theme,
            );
            label(
                ui,
                text.translate(vec2(0.0, 10.0)),
                &detail,
                TextRole::Caption,
                theme,
            );
        }
    }
    response.clicked()
}
