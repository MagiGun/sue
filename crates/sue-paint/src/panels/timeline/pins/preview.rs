//! Bounded, composited frame preview. Screen handles live in unbent
//! layer space and follow the same folder, layer and camera transforms.

use super::*;
use crate::canvas::marks;
use crate::composite::{self, FrameView};
use egui::{
    Align2, ColorImage, CursorIcon, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use sue_model::picture::{self, LayerStyle};
use sue_wm::Theme;
use sue_wm::ui::{self as wm_ui, TextRole};

#[derive(Clone, Default)]
pub(super) struct Preview {
    zoom: f32,
    pan: Vec2,
    source: Option<(u32, Arc<FrameView>)>,
    image: Option<TextureHandle>,
    cached: Option<(u32, bool, bool, [i64; 4])>,
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pin preview")
            .field("cached", &self.cached)
            .finish()
    }
}

impl Preview {
    pub(super) fn invalidate(&mut self) {
        self.cached = None;
    }

    pub(super) fn fit(&mut self) {
        self.pan = Vec2::ZERO;
        self.zoom = 1.;
    }

    fn view(&mut self, ui: &Ui, area: Rect, canvas: Vec2, response: &egui::Response) -> Rect {
        let fit = (area.width() / canvas.x).min(area.height() / canvas.y);
        self.zoom = self.zoom.max(1.);
        if response.hovered()
            && !response.dragged()
            && let Some(cursor) = ui.ctx().pointer_hover_pos()
        {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta != 0. {
                let zoom = (self.zoom * (0.005 * delta).exp()).clamp(1., 32.);
                self.pan += (cursor - area.center() - self.pan) * (1. - zoom / self.zoom);
                self.zoom = zoom;
                ui.input_mut(|i| i.smooth_scroll_delta.y = 0.);
            }
        }
        if response.dragged_by(PointerButton::Middle) {
            self.pan += ui.input(|i| i.pointer.delta());
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        let size = canvas * (fit * self.zoom);
        let freedom = ((size - area.size()) * 0.5).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-freedom, freedom);
        Rect::from_center_size(area.center() + self.pan, size)
    }
}

#[derive(Clone, Copy)]
struct Space {
    canvas: Rect,
    scale: f32,
    inverse: [f32; 6],
    offset: [i64; 2],
}

impl Space {
    fn layer(self, p: Pos2) -> [f32; 2] {
        let q = (p - self.canvas.min) / self.scale;
        let [a, b, c, d, x, y] = self.inverse;
        [
            a * q.x + b * q.y + x - self.offset[0] as f32,
            c * q.x + d * q.y + y - self.offset[1] as f32,
        ]
    }

    fn screen(self, p: [f32; 2]) -> Pos2 {
        let [a, b, c, d, x, y] = self.inverse;
        let x = p[0] + self.offset[0] as f32 - x;
        let y = p[1] + self.offset[1] as f32 - y;
        let det = a * d - b * c;
        self.canvas.min + vec2(d * x - b * y, a * y - c * x) * (self.scale / det)
    }

    fn crop(self, area: Rect) -> ([i64; 4], Rect) {
        let visible = self.canvas.intersect(area);
        let min = ((visible.min - self.canvas.min) / self.scale).floor();
        let max = ((visible.max - self.canvas.min) / self.scale).ceil();
        let rect = Rect::from_min_max(
            self.canvas.min + min * self.scale,
            self.canvas.min + max * self.scale,
        );
        (
            [
                min.x as i64,
                min.y as i64,
                (max.x - min.x) as i64,
                (max.y - min.y) as i64,
            ],
            rect,
        )
    }
}

impl Form {
    fn image(
        &mut self,
        ui: &Ui,
        arena: &Arena,
        source: &FrameView,
        crop: [i64; 4],
    ) -> Option<&TextureHandle> {
        let key = (self.draft.frame, self.draft.bind, self.solo, crop);
        if self.preview.cached != Some(key) {
            let mut view = source.clone();
            let layer = self.draft.rig.layer();
            if self.solo {
                for id in picture::layers(arena, self.picture) {
                    if id != layer && !crate::doc::is_folder(arena, id) {
                        view.hidden.insert(id);
                    }
                }
            }
            self.draft
                .rig
                .preview(&mut view, self.time(), self.draft.bind);
            let (pixels, [w, h]) =
                composite::preview_frame(arena, self.picture, [768, 432], &view, Some(crop))?;
            let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels);
            if let Some(texture) = self.preview.image.as_mut() {
                texture.set(image, TextureOptions::LINEAR);
            } else {
                self.preview.image = Some(ui.ctx().load_texture(
                    "pin-preview",
                    image,
                    TextureOptions::LINEAR,
                ));
            }
            self.preview.cached = Some(key);
        }
        self.preview.image.as_ref()
    }

    fn point(&self, index: usize) -> Option<[f32; 2]> {
        let pin = self.draft.rig.pin(index, self.time())?;
        Some(if self.draft.bind { pin.from } else { pin.to })
    }

    fn hit(&self, space: Space, cursor: Pos2) -> Option<usize> {
        (0..self.draft.rig.len())
            .filter_map(|i| {
                let distance = space.screen(self.point(i)?).distance(cursor);
                (distance <= 12.).then_some((i, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn gesture(&mut self, ui: &Ui, response: &egui::Response, space: Space) {
        let button = PointerButton::Primary;
        let cursor = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.interact_pos()));
        if response.hovered()
            && let Some(cursor) = cursor
        {
            ui.ctx()
                .set_cursor_icon(if self.hit(space, cursor).is_some() {
                    CursorIcon::Grab
                } else if self.draft.bind {
                    CursorIcon::Crosshair
                } else {
                    CursorIcon::Default
                });
        }
        if response.clicked_by(button)
            && let Some(cursor) = cursor
        {
            response.request_focus();
            if let Some(index) = self.hit(space, cursor) {
                self.draft.index = index;
            } else if self.draft.bind && space.canvas.contains(cursor) {
                self.add(space.layer(cursor));
            }
        }
        if response.drag_started_by(button)
            && let Some(start) = ui.input(|i| i.pointer.press_origin()).or(cursor)
            && let Some(index) = self.hit(space, start)
            && let Some(point) = self.point(index)
        {
            response.request_focus();
            self.draft.index = index;
            self.drag = Some(Drag {
                before: self.draft.clone(),
                start: space.layer(start),
                point,
            });
        }
        if self.drag.is_some() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if let Some(drag) = self.drag.take() {
                self.draft = drag.before;
            }
            self.preview.invalidate();
            return;
        }
        if (response.dragged_by(button) || response.drag_stopped_by(button))
            && let Some(cursor) = cursor
            && let Some(drag) = &self.drag
        {
            let now = space.layer(cursor);
            let mut delta = [now[0] - drag.start[0], now[1] - drag.start[1]];
            if ui.input(|i| i.modifiers.shift) {
                let fixed = usize::from(delta[0].abs() > delta[1].abs());
                delta[fixed] = 0.;
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            self.place([drag.point[0] + delta[0], drag.point[1] + delta[1]]);
        }
        if response.drag_stopped_by(button)
            && let Some(drag) = self.drag.take()
        {
            self.remember(drag.before);
        } else if self.drag.is_some()
            && !ui.input(|i| i.pointer.button_down(button))
            && let Some(drag) = self.drag.take()
        {
            // Lost capture, e.g. the window went inactive before release.
            self.draft = drag.before;
            self.preview.invalidate();
        }
    }

    fn handles(&self, painter: &egui::Painter, theme: &Theme, space: Space) {
        let font = theme.text_font(TextRole::Caption);
        let accent = theme.border_active;
        // The same two-tone guides as the canvas stay visible over arbitrary art.
        let [shadow, _, light] = marks::outline_tones();
        let dark = shadow.to_opaque();
        let outline = Stroke::new(marks::hair(theme) + Theme::STRONG_STROKE, shadow);
        let guide = Stroke::new(marks::hair(theme), light);
        let ring = marks::knob(theme);
        let radius = font.size / 2. + marks::hair(theme);
        let selected_radius = radius + Theme::STRONG_STROKE;
        let clip = painter
            .clip_rect()
            .expand(selected_radius + outline.width + marks::hair(theme));
        if !self.draft.bind
            && let Some(pin) = self.draft.rig.pin(self.draft.index, self.time())
        {
            let rest = space.screen(pin.from);
            painter.line_segment([rest, space.screen(pin.to)], outline);
            painter.line_segment([rest, space.screen(pin.to)], guide);
            painter.circle_stroke(rest, ring, outline);
            painter.circle_stroke(rest, ring, guide);
            // A short sampled trail in layer space even on long timelines.
            let mut last = None;
            let steps = (self.length - 1).clamp(1, 64);
            for step in 0..=steps {
                let frame = u64::from(step) * u64::from(self.length - 1) / u64::from(steps);
                let time = Time::from_frames(frame as i64, self.rate);
                if let Some(pin) = self.draft.rig.pin(self.draft.index, time) {
                    let at = space.screen(pin.to);
                    if let Some(prev) = last {
                        painter.line_segment([prev, at], outline);
                        painter.line_segment([prev, at], Stroke::new(marks::firm(theme), accent));
                    }
                    last = Some(at);
                }
            }
        }
        for i in (0..self.draft.rig.len())
            .filter(|&i| i != self.draft.index)
            .chain(std::iter::once(self.draft.index))
        {
            let Some(pin) = self.point(i) else { continue };
            let at = space.screen(pin);
            if !clip.contains(at) {
                continue;
            }
            let selected = self.draft.index == i;
            let radius = if selected { selected_radius } else { radius };
            painter.circle_filled(at, radius + Theme::STRONG_STROKE, dark);
            painter.circle_filled(at, radius, if selected { accent } else { light });
            if selected {
                painter.circle_stroke(
                    at,
                    radius + outline.width,
                    Stroke::new(marks::firm(theme), light),
                );
            }
            let text = if selected && wm_ui::contrast(accent, light) > wm_ui::contrast(accent, dark)
            {
                light
            } else {
                dark
            };
            painter.text(
                at,
                Align2::CENTER_CENTER,
                (i + 1).to_string(),
                font.clone(),
                text,
            );
        }
    }

    pub(super) fn canvas(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let Ok(page) = arena.get_by_id(self.picture) else {
            return;
        };
        let Some([w, h]) = picture::size(page) else {
            return;
        };
        if w == 0 || h == 0 {
            return;
        }
        let layer = self.draft.rig.layer();
        let Ok(entity) = arena.get_by_id(layer) else {
            return;
        };
        let style = LayerStyle::of(entity);
        let frame = self.draft.frame;
        let view = match &self.preview.source {
            Some((cached, view)) if *cached == frame => view.clone(),
            _ => {
                let view = Arc::new(
                    anim::frame_view(arena, self.picture, frame, None, None).unwrap_or_default(),
                );
                self.preview.source = Some((frame, view.clone()));
                view
            }
        };
        let inverse = view.warp(arena, layer).unwrap_or([1., 0., 0., 1., 0., 0.]);
        let visible = style.visible
            && !style.draft
            && !view.hidden.contains(&layer)
            && crate::doc::folders_around(arena, layer).iter().all(|id| {
                !view.hidden.contains(id)
                    && arena
                        .get_by_id(*id)
                        .is_ok_and(|e| LayerStyle::of(e).visible)
            });
        let height = (ui.ctx().content_rect().height() - 345.).clamp(150., 320.);
        let (area, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), height),
            Sense::click_and_drag(),
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr!("anim-pins")));
        let area = area.shrink(theme.space(wm_ui::Space::P2));
        let canvas = self
            .preview
            .view(ui, area, vec2(w as f32, h as f32), &response);
        let space = Space {
            canvas,
            scale: canvas.width() / w as f32,
            inverse,
            offset: style.offset,
        };
        let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        painter.rect_filled(area, theme.corner(wm_ui::Radius::Md), theme.surface(0));
        if self.playing.is_none() && visible && ui.is_enabled() {
            self.gesture(ui, &response, space);
        }
        let (crop, image) = space.crop(area);
        if let Some(texture) = self.image(ui, arena, &view, crop) {
            painter.image(
                texture.id(),
                image,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                crate::panels::run_button::UNTINTED,
            );
        }
        if self.playing.is_none() && visible {
            self.handles(&painter, theme, space);
        } else if self.playing.is_none() {
            let notice = Rect::from_center_size(
                area.center(),
                vec2(area.width(), wm_ui::Density::Regular.row()),
            );
            painter.rect_filled(notice, egui::CornerRadius::ZERO, theme.panel);
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                tr!("pins-hidden"),
                theme.text_font(TextRole::Caption),
                theme.warning(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_handles_round_trip_rotated_translated_and_zoomed_rasters() {
        let space = Space {
            canvas: Rect::from_min_size(pos2(-51., 144.), vec2(640., 360.)),
            scale: 1.75,
            inverse: [0., 0.5, -0.5, 0., 10., 50.],
            offset: [12, -7],
        };
        let p = [18.25, 30.5];
        assert_eq!(space.layer(space.screen(p)), p);
    }
}
