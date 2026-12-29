//! Map touch and mouse input through the model's letterboxed preview.
//! A drag keeps the map it started on, even if the inspector reflows.

use super::*;
use crate::panels::run_button::UNTINTED;
use egui::{
    Align2, ColorImage, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, TextureHandle,
    TextureOptions, pos2, vec2,
};
use sue_wm::ui::{Density, Space, TextRole};

#[derive(Clone)]
struct Image {
    fraction: f32,
    size: [u32; 2],
    bounds: [f32; 4],
    texture: TextureHandle,
}

/// A common magnification keeps corresponding line widths comparable.
/// Panning one key should leave the other key in place. The moving proof
/// uses its own view. Offsets are fractions of the fitted artwork.
#[derive(Clone, Default)]
struct Lens {
    step: usize,
    offsets: [egui::Vec2; 3],
}

const ZOOMS: [f32; 9] = [1., 1.5, 2., 3., 4., 6., 8., 12., 16.];

impl Lens {
    fn factor(&self) -> f32 {
        ZOOMS[self.step]
    }

    fn map(&mut self, fit: Map, slot: usize, [w, h]: [u32; 2], delta: egui::Vec2) -> Map {
        let zoom = self.factor();
        if zoom == 1. {
            return fit;
        }
        let view = fit.rect.size();
        let paper = fit.area([0., 0., w as f32, h as f32]).size() * zoom;
        // Constrain the picture edges rather than the padded texture.
        let range = ((paper - view) * 0.5).max(egui::Vec2::ZERO);
        // A low zoom or letterboxing can constrain a landmark on either
        // axis. Keep the intended focus through redraws and rotation.
        // Only a real pan changes it, starting from the visible edge.
        let visible = (self.offsets[slot] * paper).clamp(-range, range);
        let shift = (visible + delta).clamp(-range, range);
        for axis in 0..2 {
            if shift[axis] != visible[axis] && paper[axis] > 0. {
                self.offsets[slot][axis] = shift[axis] / paper[axis];
            }
        }
        Map {
            rect: Rect::from_center_size(fit.rect.center() + shift, view * zoom),
            bounds: fit.bounds,
        }
    }
}

impl Review {
    pub(super) fn zoom_available(&self, step: i32) -> bool {
        let i = self.proof.lens.step;
        if step > 0 { i + 1 < ZOOMS.len() } else { i > 0 }
    }

    pub(super) fn zoom(&mut self, step: i32) {
        if self.dragging.is_some() || !self.zoom_available(step) {
            return;
        }
        if step == 0 || (step < 0 && self.proof.lens.step == 1) {
            self.proof.lens = Lens::default();
            return;
        }
        // The first step centers each drawing on the selected landmark.
        // Subsequent steps stay where the artist panned.
        if self.proof.lens.step == 0
            && let Some(pair) = self.guide()
        {
            let [w, h] = self.plan.size.map(|v| v as f32);
            let size = vec2(w, h);
            let center = Pos2::ZERO + size * 0.5;
            self.proof.lens.offsets =
                [pair.from, pair.to, pair.point(0.5)].map(|[x, y]| (center - pos2(x, y)) / size);
        }
        self.proof.lens.step = self
            .proof
            .lens
            .step
            .saturating_add_signed(step.signum() as isize);
    }
}

#[derive(Clone, Copy)]
struct Drag {
    last: bool,
    density: f32,
    map: Map,
    index: usize,
    start: Point,
    origin: Point,
    saved: bool,
}

#[derive(Clone, Default)]
pub(super) struct Canvas {
    pub(super) binding: raster::Preview,
    images: [Option<Image>; 2],
    lens: Lens,
    drag: Option<Drag>,
    pan: Option<Pan>,
    failed: Option<(f32, String)>,
}

#[derive(Clone, Copy)]
struct Pan {
    slot: usize,
    button: egui::PointerButton,
    position: Pos2,
    density: f32,
}

impl std::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Raster guides").finish_non_exhaustive()
    }
}

impl Canvas {
    pub(super) fn stop_drag(&mut self) {
        self.drag = None;
        self.pan = None;
    }

    // Track the entire pointer travel, including motion before the drag
    // threshold and on release. Primary handles take priority over panning.
    fn pan(&mut self, response: &Response, slot: usize, fit: Map, size: [u32; 2]) {
        use egui::PointerButton::{Middle, Primary};
        let density = response.ctx.pixels_per_point();
        if let Some(button) = [Primary, Middle]
            .into_iter()
            .find(|&b| response.drag_started_by(b))
            && let Some(position) = response.ctx.input(|i| i.pointer.press_origin())
        {
            self.pan = Some(Pan {
                slot,
                button,
                position,
                density,
            });
        }
        let Some(mut pan) = self.pan.filter(|p| p.slot == slot) else {
            return;
        };
        let held = response.dragged_by(pan.button);
        if pan.density == density
            && (held || response.drag_stopped_by(pan.button))
            && let Some(position) = response.interact_pointer_pos()
            && position != pan.position
        {
            self.lens.map(fit, slot, size, position - pan.position);
            pan.position = position;
            response.ctx.request_repaint();
        }
        self.pan = (held && pan.density == density).then_some(pan);
    }

    pub(super) fn invalidate(&mut self) {
        self.binding = raster::Preview::default();
        self.failed = None;
        // An endpoint is always the original key, including when the
        // artist is part way through tracing a new mask.
        for image in &mut self.images {
            if image
                .as_ref()
                .is_some_and(|p| p.fraction > 0. && p.fraction < 1.)
            {
                *image = None;
            }
        }
    }
}

fn point(tool: Tool, guide: Guide, last: bool) -> Point {
    if tool == Tool::Bend {
        guide.point(0.5)
    } else if last {
        guide.to
    } else {
        guide.from
    }
}

fn nearest(
    map: Map,
    points: impl Iterator<Item = Point>,
    pos: Pos2,
    radius: f32,
) -> Option<(usize, Point)> {
    points
        .enumerate()
        .map(|(i, p)| (map.screen(p).distance(pos), i, p))
        .filter(|(d, _, _)| *d <= radius)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i, p)| (i, p))
}

impl Review {
    fn image(
        &mut self,
        ui: &Ui,
        arena: &Arena,
        rect: Rect,
        last: bool,
        t: f32,
    ) -> Result<&Image, String> {
        let zoom = self.proof.lens.factor();
        let limit = if zoom > 1. { 2048. } else { 768. };
        let scale =
            (ui.ctx().pixels_per_point() * zoom).min(limit / rect.width().max(rect.height()));
        let size =
            [rect.width(), rect.height()].map(|n| (n * scale).round().clamp(1., limit) as u32);
        if let Some((failed, reason)) = &self.proof.failed
            && *failed == t
        {
            return Err(reason.clone());
        }
        let slot = &mut self.proof.images[usize::from(last)];
        if slot
            .as_ref()
            .is_none_or(|p| p.size != size || p.fraction != t)
        {
            let image = self
                .plan
                .preview(arena, t, size, &mut self.proof.binding)
                .inspect_err(|reason| self.proof.failed = Some((t, reason.clone())))?;
            let pixels =
                ColorImage::from_rgba_unmultiplied(image.size.map(|n| n as usize), &image.rgba);
            let texture = if let Some(mut old) = slot.take() {
                old.texture.set(pixels, TextureOptions::LINEAR);
                old.texture
            } else {
                ui.ctx()
                    .load_texture("raster-between", pixels, TextureOptions::LINEAR)
            };
            *slot = Some(Image {
                fraction: t,
                size,
                bounds: image.bounds,
                texture,
            });
        }
        slot.as_ref().ok_or_else(|| tr!("between-stale"))
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        height: f32,
        last: bool,
    ) {
        let preview = self.selected.tool == Tool::Preview;
        let valid = matches!(self.checked, Some(Ok(())));
        let t = match self.selected.tool {
            Tool::Preview if valid => self.schedule.fraction(),
            Tool::Bend if valid => 0.5,
            _ => {
                if last {
                    1.
                } else {
                    0.
                }
            }
        };
        let magnified = self.proof.lens.step > 0;
        let sense = if magnified {
            Sense::click_and_drag()
        } else if preview {
            Sense::hover()
        } else if self.pairing.is_some() {
            Sense::click()
        } else {
            Sense::click_and_drag()
        };
        let width = ui.available_width().max(theme.space(Space::P4));
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme.control_radius, theme.pill);
        let mut fallback = self.selected.tool == Tool::Bend && !valid;
        let result = if preview && !valid {
            Err(self
                .checked
                .as_ref()
                .and_then(|check| check.as_ref().err())
                .cloned()
                .unwrap_or_else(|| tr!("raster-guide-fix")))
        } else {
            self.image(ui, arena, rect, last, t)
                .map(|image| (image.texture.id(), image.bounds))
        };
        let (id, bounds) = match result {
            Ok(value) => value,
            Err(error) => {
                self.error = Some(error.clone());
                self.schedule.stop();
                self.reviewed = None;
                // A path can fold mid-drag. Leave its handles live on
                // the unmodified first drawing so it can be repaired.
                if self.selected.tool == Tool::Bend
                    && let Ok(image) = self.image(ui, arena, rect, false, 0.)
                {
                    fallback = true;
                    (image.texture.id(), image.bounds)
                } else {
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Image, false, &error)
                    });
                    let message = painter.layout(
                        error,
                        theme.text_font(TextRole::Caption),
                        theme.warning(),
                        (rect.width() - 12.).max(1.),
                    );
                    painter.galley(
                        rect.center() - message.size() * 0.5,
                        message,
                        theme.warning(),
                    );
                    return;
                }
            }
        };
        let name = match self.selected.tool {
            Tool::Bend if fallback => tr!("raster-guide-fallback"),
            Tool::Preview => tr!("raster-guide-proof"),
            Tool::Bend => tr!("raster-guide-midpoint"),
            _ if last => tr!("between-last-frame", frame = self.plan.end + 1),
            _ => tr!("between-first-frame", frame = self.plan.start + 1),
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &name));
        let fit = Map { rect, bounds };
        let slot = if matches!(self.selected.tool, Tool::Match | Tool::Masks) {
            usize::from(last)
        } else {
            2
        };
        let map = self
            .proof
            .lens
            .map(fit, slot, self.plan.size, egui::Vec2::ZERO);
        let [w, h] = self.plan.size;
        let canvas = map.area([0., 0., w as f32, h as f32]);
        let paper = if self.dark { theme.void } else { UNTINTED };
        painter.rect_filled(canvas, egui::CornerRadius::ZERO, paper);
        painter
            .with_clip_rect(canvas.intersect(painter.clip_rect()))
            .image(
                id,
                map.rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                UNTINTED,
            );
        let holding = self.proof.drag.is_some();
        if !preview {
            if fallback {
                let inset = theme.space(Space::P4);
                let caption = painter.layout(
                    name,
                    theme.text_font(TextRole::Caption),
                    theme.warning(),
                    (rect.width() - 4. * inset).max(1.),
                );
                let origin = rect.min + egui::Vec2::splat(theme.space(Space::P8));
                painter.rect_filled(
                    Rect::from_min_size(origin, caption.size()).expand(inset),
                    theme.control_radius,
                    theme.pill,
                );
                painter.galley(origin, caption, theme.warning());
            }
            self.overlay(&painter, theme, map, last);
            let radius = Density::of(ui).control_height() * 0.45;
            self.interact(&response, map, last, radius);
        }
        if magnified && !holding && self.proof.drag.is_none() {
            self.proof.pan(&response, slot, fit, self.plan.size);
        }
        if preview
            && valid
            && t > 0.
            && t < 1.
            && painter.clip_rect().expand(1.).contains_rect(canvas)
            && ui.is_rect_visible(canvas)
        {
            self.reviewed = Some((self.schedule.stride, self.schedule.timing));
        }
    }

    fn overlay(&self, painter: &Painter, theme: &Theme, map: Map, last: bool) {
        let active = self.selected.tool;
        let ink = theme.border_active;
        let paper = theme.surface(1);
        let corner = theme.space(Space::P4);
        let radius = theme.space(Space::P8) + Theme::STRONG_STROKE;
        let edge = theme.icon_stroke(radius * 2.);
        let shadow = Stroke::new(edge + Theme::STRONG_STROKE, theme.shadow);
        let line = |points: Vec<Pos2>, color| {
            if points.len() > 1 {
                painter.add(Shape::line(points.clone(), shadow));
                painter.add(Shape::line(points, Stroke::new(edge, color)));
            }
        };
        if active == Tool::Masks || active == Tool::Match {
            for (index, region) in self.plan.regions.iter().enumerate() {
                let mask = if last {
                    &region.last_mask
                } else {
                    &region.first_mask
                };
                let mut points: Vec<_> = mask.iter().map(|&p| map.screen(p)).collect();
                let selected = index == self.selected.region;
                if selected && active == Tool::Masks {
                    for &at in &points {
                        painter.circle(at, corner, paper, Stroke::new(edge, ink));
                    }
                }
                if points.len() > 2 {
                    points.push(points[0]);
                }
                line(points, if selected { ink } else { theme.text_muted() });
            }
        }
        for (index, &guide) in self.region().guides.iter().enumerate() {
            let selected = index == self.selected.guide && self.pairing.is_none();
            let at = map.screen(point(active, guide, last));
            if active == Tool::Bend && selected {
                line(
                    (0..=24)
                        .map(|n| map.screen(guide.point(n as f32 / 24.)))
                        .collect(),
                    ink,
                );
                for end in [guide.from, guide.to] {
                    painter.circle(map.screen(end), corner, paper, Stroke::new(edge, ink));
                }
            }
            if active == Tool::Masks {
                painter.circle(at, corner, ink, shadow);
                continue;
            }
            let fill = if selected {
                theme.fill_selected()
            } else {
                paper
            };
            painter.circle(at, radius + 1., fill, shadow);
            painter.circle_stroke(
                at,
                radius,
                if selected {
                    theme.selected_stroke()
                } else {
                    Stroke::new(edge, ink)
                },
            );
            painter.text(
                at,
                Align2::CENTER_CENTER,
                index + 1,
                theme.text_font(TextRole::Caption),
                theme.text_muted_on(fill),
            );
        }
        if !last && let Some(Pairing::Last(p)) = self.pairing {
            painter.circle(
                map.screen(p),
                radius,
                ink,
                Stroke::new(Theme::STRONG_STROKE, paper),
            );
        }
    }

    fn interact(&mut self, response: &Response, map: Map, last: bool, radius: f32) {
        let primary = egui::PointerButton::Primary;
        // Take the handle on the initial press. A slow finger can still
        // be inside the click threshold when egui emits a long touch and
        // gives up its pending drag. This surface has no context menu.
        let down = response.is_pointer_button_down_on()
            && response.ctx.input(|i| i.pointer.button_pressed(primary));
        let started = self.pairing.is_none()
            && (down || response.drag_started_by(primary) || response.long_touched());
        if self.proof.drag.is_none() && (response.clicked() || started) {
            let pos = if started {
                response.ctx.input(|i| i.pointer.press_origin())
            } else {
                response.interact_pointer_pos()
            };
            if let Some(pos) = pos.filter(|p| map.rect.contains(*p)) {
                self.press(
                    map,
                    last,
                    pos,
                    radius,
                    started.then(|| response.ctx.pixels_per_point()),
                );
                response.ctx.request_repaint();
            }
        }
        if let Some(mut drag) = self.proof.drag.filter(|d| d.last == last) {
            let (held, released, pos, multiple) = response.ctx.input(|i| {
                (
                    i.pointer.button_down(primary),
                    i.pointer.button_released(primary),
                    i.pointer.interact_pos(),
                    i.multi_touch().is_some(),
                )
            });
            if multiple || response.ctx.pixels_per_point() != drag.density {
                // The next pointer event is in a different coordinate system.
                // Keep the last good edit and wait for a fresh press.
                self.proof.stop_drag();
                return;
            }
            if (held || released)
                && let Some(pos) = pos
                && (drag.saved || drag.map.screen(drag.origin).distance(pos) >= radius * 0.2)
            {
                let at = drag.map.picture(pos);
                let to = std::array::from_fn(|i| drag.start[i] + at[i] - drag.origin[i]);
                self.move_handle(&mut drag, to);
                response.ctx.request_repaint();
            }
            self.proof.drag = (held && !released).then_some(drag);
        }
    }

    fn press(&mut self, map: Map, last: bool, pos: Pos2, radius: f32, density: Option<f32>) {
        let dragging = density.is_some();
        let at = map.picture(pos);
        let inside = (0..2).all(|i| (0.0..=self.plan.size[i] as f32).contains(&at[i]));
        if self.pairing.is_some() {
            if inside && !dragging {
                self.place_partner(last, at);
            }
            return;
        }
        self.selected.last = last;
        let tool = self.selected.tool;
        let found = if tool == Tool::Masks {
            nearest(map, self.mask(last).iter().copied(), pos, radius * 0.6)
        } else {
            nearest(
                map,
                self.region().guides.iter().map(|g| point(tool, *g, last)),
                pos,
                radius,
            )
        };
        if let Some((index, start)) = found {
            if tool != Tool::Masks {
                self.selected.guide = index;
            }
            if let Some(density) = density {
                self.proof.drag = Some(Drag {
                    last,
                    density,
                    map,
                    index,
                    start,
                    origin: at,
                    saved: false,
                });
            }
        } else if !dragging && inside && tool == Tool::Masks {
            self.add_vertex(last, at);
        } else if !dragging
            && inside
            && tool == Tool::Bend
            && let Some(mut guide) = self.guide()
        {
            guide.offset = offset(guide, at);
            self.replace_guide(guide);
        }
    }

    fn move_handle(&mut self, drag: &mut Drag, mut to: Point) {
        if !drag.saved {
            self.dragging = Some(self.snapshot());
            drag.saved = true;
        }
        self.changed();
        if self.selected.tool != Tool::Bend {
            for (n, max) in to.iter_mut().zip(self.plan.size) {
                *n = n.clamp(0., max as f32);
            }
        }
        match self.selected.tool {
            Tool::Masks => self.mask_mut(drag.last)[drag.index] = to,
            Tool::Bend => {
                let guide = &mut self.region_mut().guides[drag.index];
                guide.offset = offset(*guide, to);
            }
            Tool::Match => {
                let guide = &mut self.region_mut().guides[drag.index];
                if drag.last {
                    guide.to = to;
                } else {
                    guide.from = to;
                }
            }
            Tool::Preview => {}
        }
    }
}

fn offset(guide: Guide, at: Point) -> Point {
    std::array::from_fn(|i| {
        (at[i] - (guide.from[i] + guide.to[i]) * 0.5).clamp(-MAX_OFFSET, MAX_OFFSET)
    })
}
