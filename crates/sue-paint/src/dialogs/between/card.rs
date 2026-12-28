//! Live proof using the same rendering path as Generate. Cache both
//! pixels and sampled guides. A stationary dialog spends no clock ticks.
use super::{
    Arena, Mode, Review,
    guides::{self, Map, Sample, Traces},
};
use crate::panels::run_button::UNTINTED;
use egui::{
    Color32, ColorImage, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, TextureHandle,
    TextureOptions, Ui, pos2, vec2,
};
use std::sync::Arc;
use sue_model::picture;
use sue_picture::anim::between::Anchor;
use sue_wm::{
    Theme,
    ui::{Density, FOCUS_RING_WIDTH, Space},
};

#[derive(Clone)]
struct Proof {
    generation: u64,
    fraction: f32,
    size: [u32; 2],
    bounds: [f32; 4],
    texture: TextureHandle,
}

#[derive(Clone, Copy)]
struct Drag {
    map: Map,
    origin: [f32; 2],
    index: usize,
    anchor: Anchor,
    saved: bool,
}

#[derive(Clone, Default)]
pub(super) struct Card {
    generation: u64,
    proof: Option<Proof>,
    pub guides: Option<Arc<Traces>>,
    drag: Option<Drag>,
    pub dark: bool,
}

impl Card {
    pub fn clear_drag(&mut self) {
        self.drag = None;
    }
    pub fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.guides = None;
    }
}

impl Review {
    fn proof(&mut self, ui: &Ui, arena: &Arena, rect: Rect) -> Result<[f32; 4], String> {
        let scale = (ui.ctx().pixels_per_point()).min(1024. / rect.width().max(rect.height()));
        let size = [rect.width(), rect.height()]
            .map(|side| (side * scale).round().clamp(1., 1024.) as u32);
        let fraction = self.fraction();
        let generation = self.card.generation;
        if let Some(proof) = &self.card.proof
            && proof.fraction == fraction
            && proof.generation == generation
            && proof.size == size
        {
            return Ok(proof.bounds);
        }
        let image = self.plan.bitmap(arena, fraction, size)?;
        let pixels =
            ColorImage::from_rgba_unmultiplied(image.size.map(|n| n as usize), &image.rgba);
        let texture = if let Some(mut old) = self.card.proof.take() {
            old.texture.set(pixels, TextureOptions::LINEAR);
            old.texture
        } else {
            ui.ctx()
                .load_texture("between-preview", pixels, TextureOptions::LINEAR)
        };
        self.card.proof = Some(Proof {
            generation,
            fraction,
            size,
            bounds: image.bounds,
            texture,
        });
        Ok(image.bounds)
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, height: f32) {
        let width = ui.available_width().max(theme.space(Space::P48));
        let sense = match self.mode {
            Mode::Preview => Sense::hover(),
            Mode::Match => Sense::click(),
            Mode::Bend => Sense::click_and_drag(),
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Image, true, tr!("between-proof"))
        });
        let bounds = match self.proof(ui, arena, rect) {
            Ok(bounds) => {
                self.error = None;
                bounds
            }
            Err(error) => {
                self.error = Some(error);
                self.schedule.stop();
                return;
            }
        };
        // Keep the same picture coordinates under the pen during a drag,
        // even if the dialog changes size.
        let map = self.card.drag.map_or(Map { rect, bounds }, |drag| drag.map);
        let painter = ui.painter_at(rect);
        let paper = if self.card.dark { theme.void } else { UNTINTED };
        let Some([width, height]) = arena.get_by_id(self.picture).ok().and_then(picture::size)
        else {
            return;
        };
        let canvas = map.area([0., 0., width as f32, height as f32]);
        painter.rect_filled(rect, theme.control_radius, theme.pill);
        painter.rect_filled(canvas, egui::CornerRadius::ZERO, paper);
        painter.rect_stroke(
            canvas,
            egui::CornerRadius::ZERO,
            theme.hairline(),
            egui::StrokeKind::Outside,
        );
        if let Some(proof) = &self.card.proof {
            // Linear texture filtering must not bleed ink into the bars.
            // The editable guide overlay can still cross a canvas edge.
            painter.with_clip_rect(canvas).image(
                proof.texture.id(),
                map.area(bounds),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                UNTINTED,
            );
        }
        if self.mode == Mode::Preview {
            return;
        }
        let radius = Density::of(ui).control_height() * 0.48;
        if let Some(lines) = self.traces(arena) {
            self.overlay(&painter, theme, arena, &lines, map);
            self.interact(&response, arena, &lines, map, radius);
        }
    }

    fn interact(
        &mut self,
        response: &Response,
        arena: &Arena,
        lines: &Traces,
        map: Map,
        radius: f32,
    ) {
        if response.clicked() || response.drag_started() {
            let at = if response.drag_started() {
                response.ctx.input(|input| input.pointer.press_origin())
            } else {
                response.interact_pointer_pos()
            };
            if let Some(at) = at.filter(|p| map.rect.contains(*p)) {
                if self.mode == Mode::Match {
                    if let Some(index) =
                        guides::pick_line(&self.plan, arena, self.last, map, at, radius)
                    {
                        if self.last {
                            self.match_to(index);
                        } else {
                            self.select_source(index);
                            self.last = true;
                        }
                    }
                } else {
                    self.start_bend(lines, map, at, radius, response.drag_started());
                }
                response.ctx.request_repaint();
            }
        }
        if let Some(drag) = self.card.drag {
            if let Some(at) = response.interact_pointer_pos() {
                let mut anchor = drag.anchor;
                let point = drag.map.picture(at);
                for (i, value) in anchor.offset.iter_mut().enumerate() {
                    *value += point[i] - drag.origin[i];
                }
                if anchor != drag.anchor || drag.saved {
                    self.adjust(drag.index, anchor, !drag.saved);
                    self.card.drag = Some(Drag {
                        saved: true,
                        ..drag
                    });
                }
            }
            if response.drag_stopped() || !response.dragged() {
                self.card.clear_drag();
            }
            response.ctx.request_repaint();
        }
    }

    fn start_bend(&mut self, lines: &Traces, map: Map, at: Pos2, radius: f32, drag: bool) {
        let nearest = lines
            .handles
            .iter()
            .enumerate()
            .map(|(i, p)| (i, map.screen(*p).distance_sq(at)))
            .filter(|(_, d)| *d <= radius * radius)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let (index, saved) = if let Some((i, _)) = nearest {
            self.anchor = Some(i);
            (i, false)
        } else if let Some((_, u)) = guides::pick(&lines.middle, map, at, radius)
            && self.add_at(u)
            && let Some(i) = self.anchor
        {
            (i, true)
        } else {
            return;
        };
        if drag {
            self.card.drag = Some(Drag {
                map,
                origin: map.picture(at),
                index,
                anchor: self.pair().anchors[index],
                saved,
            });
        }
    }

    fn overlay(&self, painter: &Painter, theme: &Theme, arena: &Arena, lines: &Traces, map: Map) {
        let onion = crate::anim::Onion::of(arena, self.picture);
        let tint = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let before = tint(onion.before_color);
        let after = tint(onion.after_color);
        let r = theme.space(Space::P4);
        let paper = if self.card.dark { theme.void } else { UNTINTED };
        let ink = theme.text_muted_on(paper);
        let line = |points: &[Sample], color: Color32, width: f32| {
            if points.is_empty() {
                return;
            }
            let path = points.iter().map(|s| map.screen(s.point)).collect();
            painter.add(Shape::line(path, Stroke::new(width, color)));
        };
        let hairline = theme.hairline().width;
        if self.mode == Mode::Match {
            let (active, ghost, color, other) = if self.last {
                (&lines.end, &lines.start, after, before)
            } else {
                (&lines.start, &lines.end, before, after)
            };
            // Squares mark one-sided strokes beside the round direction marks.
            if self.plan.has_extras() {
                for i in self.plan.unpaired(self.last) {
                    if let Some(point) = self.plan.stroke_point(arena, i, self.last, 0.5) {
                        let center = map.screen(point);
                        let bounds = Rect::from_center_size(
                            center,
                            egui::Vec2::splat(r + r + FOCUS_RING_WIDTH),
                        );
                        for (width, tint) in [
                            (FOCUS_RING_WIDTH + hairline, paper),
                            (FOCUS_RING_WIDTH, ink),
                        ] {
                            painter.rect_stroke(
                                bounds,
                                egui::CornerRadius::ZERO,
                                Stroke::new(width, tint),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                }
            }
            line(ghost, other, hairline);
            line(active, ink, FOCUS_RING_WIDTH + hairline);
            line(active, color, FOCUS_RING_WIDTH);
            // A solid start and a hollow end keep direction readable
            // even with identical onion colors or a monochrome setup.
            if let Some(point) = active.last() {
                painter.circle(
                    map.screen(point.point),
                    r,
                    paper,
                    Stroke::new(FOCUS_RING_WIDTH, color),
                );
            }
            if let Some(point) = active.first() {
                painter.circle(
                    map.screen(point.point),
                    r,
                    color,
                    Stroke::new(hairline, ink),
                );
            }
        } else {
            line(&lines.start, before, hairline);
            line(&lines.end, after, hairline);
            line(&lines.middle, ink, FOCUS_RING_WIDTH);
            if let Some(index) = self.anchor
                && let Some(anchor) = self.pair().anchors.get(index)
            {
                let middle = map.screen(lines.handles[index]);
                for (last, u, color) in [(false, anchor.from, before), (true, anchor.to, after)] {
                    if let Some(p) = self.plan.point(arena, self.pair().from, last, u) {
                        let end = map.screen(p);
                        painter.line_segment([end, middle], Stroke::new(hairline, color));
                        painter.circle(end, r, color, Stroke::new(hairline, ink));
                    }
                }
            }
            for (i, p) in lines.handles.iter().enumerate() {
                let at = map.screen(*p);
                let selected = Some(i) == self.anchor;
                painter.circle(
                    at,
                    r,
                    if selected { ink } else { paper },
                    Stroke::new(hairline, ink),
                );
                if selected {
                    painter.circle_stroke(
                        at,
                        theme.space(Space::P8),
                        Stroke::new(FOCUS_RING_WIDTH, ink),
                    );
                }
            }
        }
    }
}
