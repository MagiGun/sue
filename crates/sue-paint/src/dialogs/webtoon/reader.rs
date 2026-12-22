//! A small reader. Keep a little more than a screen of sampled pixels so
//! short scrolls do not have to redraw every layer.

use std::ops::Range;

use egui::{Align, CornerRadius, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use sue_core::Arena;
use sue_wm::Theme;
use sue_wm::ui::{ScrollView, Space, TextRole};

use super::{Layout, SCREENS, Webtoon, layout::OPTIONS};

#[derive(Clone)]
struct Slice {
    source: Range<u32>,
    width: u32,
    texture: egui::TextureHandle,
}

#[derive(Clone, Default)]
pub(super) struct Reader {
    cached: Option<Slice>,
    pub(super) jump: Option<u32>,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("jump", &self.jump)
            .finish_non_exhaustive()
    }
}

impl Webtoon {
    pub(super) fn show_reader(
        &mut self,
        ui: &mut Ui,
        arena: &Arena,
        layout: Layout,
        theme: &Theme,
    ) {
        let ratio = SCREENS[self.screen].2;
        let height = (ui.available_width() / ratio).min(theme.space(Space::P8) * 44.0);
        let size = vec2(height * ratio, height);
        let (frame, _) = ui.allocate_exact_size(size, Sense::hover());
        if !frame.is_positive() {
            return;
        }
        ui.painter()
            .rect_filled(frame, CornerRadius::ZERO, theme.panel);
        let mut inner = ui.new_child(
            UiBuilder::new()
                .max_rect(frame)
                .layout(egui::Layout::top_down(Align::Min)),
        );
        inner.set_clip_rect(frame.intersect(ui.clip_rect()));
        ScrollView::vertical(("webtoon-reader", self.canvas.to_u128()))
            .max_height(frame.height())
            .on(theme.panel)
            .always_bars(true)
            .show(&mut inner, theme, |ui| {
                let scale = frame.width() / layout.size[0] as f32;
                let strip_size = vec2(frame.width(), (layout.size[1] as f32 * scale).max(1.0));
                let (strip, _) = ui.allocate_exact_size(strip_size, Sense::hover());
                let step = scale * layout.cut as f32;
                if let Some(number) = self.reader.jump.take() {
                    let y = strip.top() + number as f32 * step;
                    let at = Rect::from_center_size(pos2(strip.center().x, y), Vec2::ONE);
                    ui.scroll_to_rect_animation(
                        at,
                        Some(Align::Center),
                        egui::style::ScrollAnimation::none(),
                    );
                }
                let visible = strip.intersect(frame).intersect(ui.clip_rect());
                if !visible.is_positive() {
                    return;
                }
                if !self.paint_slice(ui, arena, strip, visible) {
                    ui.painter().text(
                        visible.center(),
                        egui::Align2::CENTER_CENTER,
                        tr!("webtoon-reader-failed"),
                        theme.text_font(TextRole::Caption),
                        theme.text_muted(),
                    );
                }
                if self.guides && layout.pieces() > 1 {
                    self.show_cuts(ui, layout, strip, visible, step, theme);
                }
            });
        ui.painter().rect_stroke(
            frame,
            CornerRadius::ZERO,
            theme.hairline(),
            egui::StrokeKind::Inside,
        );
    }

    fn paint_slice(&mut self, ui: &Ui, arena: &Arena, strip: Rect, visible: Rect) -> bool {
        let samples = (strip.width() * ui.ctx().pixels_per_point())
            .round()
            .clamp(1.0, 480.0) as u32;
        let h = self.source[1];
        let row = |y: f32| ((y - strip.top()) / strip.height()).clamp(0.0, 1.0) * h as f32;
        let start = (row(visible.top()).floor() as u32).min(h - 1);
        let end = (row(visible.bottom()).ceil() as u32).clamp(start + 1, h);
        if self.reader.cached.as_ref().is_none_or(|slice| {
            slice.width != samples || slice.source.start > start || slice.source.end < end
        }) {
            let extra = (end - start).div_ceil(4);
            let source = start.saturating_sub(extra)..end.saturating_add(extra).min(h);
            let height = ((source.end - source.start) as f32 / self.source[0] as f32
                * samples as f32)
                .ceil()
                .clamp(1.0, 1600.0) as u32;
            let Some(pixels) = crate::composite::preview_rows(
                arena,
                self.canvas,
                source.clone(),
                [samples, height],
                OPTIONS,
            ) else {
                return false;
            };
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [samples as usize, height as usize],
                &pixels,
            );
            let texture =
                ui.ctx()
                    .load_texture("webtoon-page", image, egui::TextureOptions::LINEAR);
            self.reader.cached = Some(Slice {
                source,
                width: samples,
                texture,
            });
        }
        let Some(slice) = &self.reader.cached else {
            return false;
        };
        let y = |i: u32| strip.top() + i as f32 / h as f32 * strip.height();
        let rect = Rect::from_min_max(
            pos2(strip.left(), y(slice.source.start)),
            pos2(strip.right(), y(slice.source.end)),
        );
        ui.painter().with_clip_rect(visible).image(
            slice.texture.id(),
            rect,
            Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
            crate::panels::run_button::UNTINTED,
        );
        true
    }

    fn show_cuts(
        &self,
        ui: &Ui,
        layout: Layout,
        strip: Rect,
        visible: Rect,
        step: f32,
        theme: &Theme,
    ) {
        let first = ((visible.top() - strip.top()) / step).floor() as u32 + 1;
        let end = (((visible.bottom() - strip.top()) / step).ceil() as u32).min(layout.pieces());
        let painter = ui.painter().with_clip_rect(visible);
        let side = theme.text_size(TextRole::Caption) + theme.space(Space::P4);
        for number in first..end {
            let y = strip.top() + step * number as f32;
            let hit = self
                .review
                .next_cut(layout, number - 1)
                .is_some_and(|(index, _)| index == number);
            let color = if hit {
                theme.warning()
            } else {
                theme.border_active
            };
            painter.hline(
                strip.x_range(),
                y,
                egui::Stroke::new(Theme::STRONG_STROKE, color),
            );
            if step > side * 1.5 {
                let label = format!("{number:03}");
                let width = side * label.len() as f32 * 0.65;
                let badge = Rect::from_min_size(pos2(strip.left(), y - side), vec2(width, side));
                painter.rect_filled(badge, CornerRadius::ZERO, theme.panel);
                painter.text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    theme.text_font(TextRole::Caption),
                    theme.text,
                );
            }
        }
    }
}
