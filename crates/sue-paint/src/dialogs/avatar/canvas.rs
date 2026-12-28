//! The proof always uses the final rig. Posing, painting over an expression
//! and zooming use one reversible mapping between UI and picture coordinates.
use super::*;
use crate::panels::run_button::UNTINTED;
use egui::{
    ColorImage, Painter, PointerButton, Pos2, Rect, Response, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2, pos2, vec2,
};
use sue_wm::ui::{Density, Space, TextRole};

#[derive(Clone)]
pub(super) struct Drag {
    start: Pos2,
    before: Arc<Rig>,
    pin: Option<(usize, Pin)>,
}

#[derive(Clone)]
pub(super) struct Stage {
    pan: Vec2,
    zoom: f32,
    pinch: bool,
    texture: Option<TextureHandle>,
    ready: Option<(Pose, [u32; 2])>,
    last_pick: Option<Pos2>,
    pub drag: Option<Drag>,
    pub selected_pin: Option<usize>,
}
impl Default for Stage {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 1.,
            pinch: false,
            texture: None,
            ready: None,
            last_pick: None,
            drag: None,
            selected_pin: None,
        }
    }
}
#[derive(Clone, Copy)]
struct Map {
    picture: Rect,
    size: [f32; 2],
    scale: f32,
}
impl Map {
    fn xy(self, [x, y]: [f32; 2]) -> Pos2 {
        self.picture.min + vec2(x, y) * self.scale
    }
    fn normalized(self, p: Pos2) -> [f32; 2] {
        let v = (p - self.picture.min) / self.picture.size();
        [v.x, v.y]
    }
    fn at(self, p: Pos2) -> [f32; 2] {
        let v = (p - self.picture.min) / self.scale;
        [v.x, v.y]
    }
}
impl Stage {
    pub(super) fn invalidate(&mut self) {
        self.ready = None;
    }
    pub(super) fn fit(&mut self) {
        self.pan = Vec2::ZERO;
        self.zoom = 1.;
    }
    pub(super) fn zoom(&mut self, factor: f32, at: Vec2) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let next = (self.zoom * factor).clamp(0.4, 12.);
        self.pan = at + (self.pan - at) * (next / self.zoom);
        self.zoom = next;
    }
    fn map(&mut self, area: Rect, dims: [u32; 2]) -> Map {
        let [w, h] = dims.map(|n| n as f32);
        let scale = (area.width() / w).min(area.height() / h).max(0.0001) * self.zoom;
        let size = vec2(w, h) * scale;
        let limit = 0.44 * (area.size() + size);
        self.pan = self.pan.clamp(-limit, limit);
        Map {
            picture: Rect::from_center_size(area.center() + self.pan, size),
            size: [w, h],
            scale,
        }
    }
    fn upload(
        &mut self,
        ui: &Ui,
        studio: &Studio,
        pose: Pose,
        size: [u32; 2],
    ) -> Result<(), String> {
        let key = (pose, size);
        if self.ready == Some(key) {
            return Ok(());
        }
        let rgba = studio.render(pose, size)?;
        let image = ColorImage::from_rgba_unmultiplied(size.map(|n| n as usize), &rgba);
        if let Some(t) = &mut self.texture {
            t.set(image, TextureOptions::LINEAR);
        } else {
            self.texture = Some(ui.ctx().load_texture(
                "avatar-portrait",
                image,
                TextureOptions::LINEAR,
            ));
        }
        self.ready = Some(key);
        Ok(())
    }
}

impl Review {
    fn navigate(&mut self, ui: &Ui, r: &Response) -> bool {
        let area = r.rect;
        if let Some(touch) = ui
            .input(|i| i.multi_touch())
            .filter(|t| area.contains(t.center_pos) || self.canvas.pinch)
        {
            if let Some(drag) = self.canvas.drag.take() {
                self.rig = drag.before;
                if self.grouping {
                    self.undo.pop_back();
                    self.grouping = false;
                }
                self.recalling = true;
            }
            self.canvas.pinch = true;
            self.canvas.pan += touch.translation_delta;
            self.canvas
                .zoom(touch.zoom_delta, touch.center_pos - area.center());
            return true;
        }
        if self.canvas.pinch {
            self.canvas.pinch = ui.input(|i| i.pointer.primary_down());
            return true;
        }
        if r.hovered()
            && !r.dragged()
            && (r.has_focus() || ui.input(|i| i.modifiers.command))
            && let Some(pos) = r.hover_pos()
        {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy != 0. {
                self.canvas.zoom((dy * 0.005).exp(), pos - area.center());
                ui.input_mut(|i| i.smooth_scroll_delta.y = 0.);
            }
        }
        let pan = self.pan || self.page == Page::Export;
        if r.dragged_by(PointerButton::Middle) || pan && r.dragged() {
            self.canvas.pan += r.drag_delta();
            return true;
        }
        pan
    }

    pub(super) fn stage(&mut self, ui: &mut Ui, theme: &Theme, now: f64, height: f32) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Image, true, tr!("avatar-proof"))
        });
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme.control_radius, theme.void);
        if response.clicked() {
            response.request_focus();
        }
        let Some(dims) = self.cache.studio.as_ref().map(Studio::size) else {
            let label = tr!("avatar-no-preview");
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
            return;
        };
        let nav = self.navigate(ui, &response);
        let margin = theme.space(Space::P4);
        let map = self.canvas.map(rect.shrink(margin), dims);
        if !nav && ui.is_enabled() {
            self.interact(ui, &response, map, now);
        }
        let pose = self.pose(now);
        let Some(studio) = self.cache.studio.as_ref() else {
            return;
        };
        let fast = self.performance.is_some()
            || self.motion.playing()
            || self.grouping
            || self.canvas.drag.is_some()
            || ui.input(|i| i.pointer.primary_down());
        let edge = (map.picture.size().max_elem() * ui.ctx().pixels_per_point()).ceil() as u32;
        let cap = if fast { 352 } else { 1152 };
        let size = studio.fitted(edge.min(cap));
        if let Err(e) = self.canvas.upload(ui, studio, pose, size) {
            self.performance = None;
            self.cache.error = Some(e);
            return;
        }
        if let Some(t) = &self.canvas.texture {
            sue_wm::checker_fill(
                &painter,
                map.picture.intersect(rect),
                theme.control_radius,
                theme.space(Space::P12),
            );
            painter.image(
                t.id(),
                map.picture,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                UNTINTED,
            );
        }
        if matches!(self.page, Page::Parts | Page::Warp) {
            self.outline(&painter, theme, map, pose);
        }
    }

    fn interact(&mut self, ui: &Ui, r: &Response, map: Map, now: f64) {
        let Some(pos) = r.interact_pointer_pos() else {
            return;
        };
        if self.page == Page::Parts {
            if r.clicked()
                && let Some(studio) = &self.cache.studio
            {
                let hits = studio.hits(self.rig.pose, map.at(pos));
                let repeat = self
                    .canvas
                    .last_pick
                    .is_some_and(|v| v.distance(pos) < Density::of(ui).control_height() * 0.22);
                let next = self
                    .rig
                    .parts
                    .get(self.selected)
                    .and_then(|s| hits.iter().position(|&v| v == s.layer))
                    .map_or(0, |i| if repeat { i + 1 } else { 0 });
                if let Some(&id) = hits.get(next).or_else(|| hits.first())
                    && let Some(i) = self.rig.parts.iter().position(|p| p.layer == id)
                {
                    self.select(i);
                    self.canvas.last_pick = Some(pos);
                }
            }
            return;
        }
        if !r.dragged_by(PointerButton::Primary) && !r.clicked() {
            return;
        }
        if self.canvas.drag.is_none() {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let mut drag = Drag {
                start,
                before: Arc::clone(&self.rig),
                pin: None,
            };
            if self.page == Page::Warp && self.tool == Tool::Shape {
                let Some(i) = self.mesh_index() else {
                    return;
                };
                let near = Density::of(ui).control_height() * 0.42;
                let pose = self.pose(now);
                let shape = self.current();
                let selected =
                    shape.pins.iter().enumerate().rev().find(|(_, p)| {
                        self.anchor(i, map, pose, p.position).distance(start) <= near
                    });
                if let Some((n, &pin)) = selected {
                    drag.pin = Some((n, pin));
                    self.canvas.selected_pin = Some(n);
                    self.radius = pin.radius;
                } else if let Some([x, y]) = self
                    .cache
                    .studio
                    .as_ref()
                    .and_then(|s| s.rest(i, pose, map.at(start)))
                {
                    let [w, h] = map.size;
                    let n = shape.pins.len();
                    if n >= sue_picture::avatar::MAX_PINS {
                        self.message = Some(tr!("avatar-pin-limit"));
                        return;
                    }
                    drag.pin = Some((
                        n,
                        Pin {
                            position: [x / w, y / h],
                            shift: [0.; 2],
                            radius: self.radius,
                        },
                    ));
                    self.canvas.selected_pin = Some(n);
                } else {
                    self.canvas.selected_pin = None;
                    return;
                }
            }
            self.canvas.drag = Some(drag);
        }
        let Some(drag) = self.canvas.drag.clone() else {
            return;
        };
        let [x, y] = map.normalized(pos);
        let [x0, y0] = map.normalized(drag.start);
        let delta = [x - x0, y - y0];
        match self.page {
            Page::Pose | Page::Motion => {
                let base = if self.page == Page::Motion {
                    if !r.dragged_by(PointerButton::Primary) {
                        return;
                    }
                    self.motion.pose(&drag.before)
                } else {
                    drag.before.pose
                };
                let mut pose = base;
                let mut adjust = |ch, amount| pose.set(ch, base.get(ch) + amount);
                match self.gesture {
                    Gesture::Turn => {
                        adjust(Channel::HeadYaw, delta[0] * 83.);
                        adjust(Channel::HeadPitch, delta[1] * 83.);
                    }
                    Gesture::Look => {
                        adjust(Channel::GazeX, delta[0] * 4.);
                        adjust(Channel::GazeY, delta[1] * 4.);
                    }
                    Gesture::Tilt => {
                        adjust(Channel::HeadRoll, delta[0] * 85.);
                        adjust(Channel::BodyLean, delta[0] * 1.5);
                    }
                }
                self.set_pose(pose);
            }
            Page::Warp if self.mesh_index().is_some() => {
                let shift =
                    |base: [f32; 2]| std::array::from_fn(|i| (base[i] + delta[i]).clamp(-2., 2.));
                let mut form = self.current();
                match self.tool {
                    Tool::Pivot => {
                        let pivot = [x, y].map(|v| v.clamp(-1., 2.));
                        Arc::make_mut(&mut self.rig).parts[self.selected].pivot = Some(pivot);
                        return;
                    }
                    Tool::Move => {
                        let origin = drag.before.parts[self.selected]
                            .form(self.channel, self.stop)
                            .map_or([0.; 2], |f| f.shift);
                        form.shift = shift(origin);
                    }
                    Tool::Shape => {
                        let Some((i, mut pin)) = drag.pin else {
                            return;
                        };
                        pin.shift = shift(pin.shift);
                        if i == form.pins.len() {
                            form.pins.push(pin);
                        } else if let Some(item) = form.pins.get_mut(i) {
                            *item = pin;
                        }
                    }
                }
                self.key(form);
            }
            _ => {}
        }
    }

    fn anchor(&self, i: usize, map: Map, pose: Pose, [x, y]: [f32; 2]) -> Pos2 {
        let rest = [x * map.size[0], y * map.size[1]];
        let p = self
            .cache
            .studio
            .as_ref()
            .and_then(|s| s.project(i, pose, rest))
            .unwrap_or(rest);
        map.xy(p)
    }
    fn outline(&self, painter: &Painter, theme: &Theme, map: Map, pose: Pose) {
        let Some(i) = self.mesh_index() else {
            return;
        };
        let Some(s) = &self.cache.studio else {
            return;
        };
        let (Some(part), Some((positions, _))) = (s.mesh(i), s.posed(i, pose)) else {
            return;
        };
        let line = theme.hairline().width;
        let selected = theme.selected_stroke().width;
        let ring = theme.space(Space::P4);
        let halo = ring + selected;
        let accent = theme.border_active;
        let ink = theme.text;
        let show = self.page == Page::Warp;
        for &[a, b, c] in &part.triangles {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                let [j, k] = [u, v].map(usize::from);
                let [a, b] = [part.uvs[j], part.uvs[k]];
                let border = (0..2).any(|n| a[n] == b[n] && (a[n] == 0. || a[n] == 1.));
                if border || show && j < k {
                    let path = [map.xy(positions[j]), map.xy(positions[k])];
                    if border {
                        painter.line_segment(path, Stroke::new(line + selected, theme.void));
                    }
                    painter.line_segment(
                        path,
                        Stroke::new(line, if border { ink } else { theme.text_muted() }),
                    );
                }
            }
        }
        if !show {
            return;
        }
        let pivot = map.xy(s.parts()[i].pivot);
        painter.circle_filled(pivot, halo, theme.void);
        painter.circle_stroke(pivot, ring, Stroke::new(selected, ink));
        if self.tool != Tool::Shape {
            return;
        }
        if let Some(form) = self.rig.parts[self.selected].form(self.channel, self.stop) {
            for (n, p) in form.pins.iter().enumerate() {
                let center = self.anchor(i, map, pose, p.position);
                if self.canvas.selected_pin == Some(n) {
                    let radius = p.radius * map.picture.size().min_elem();
                    painter.circle_stroke(center, radius, Stroke::new(line, accent));
                }
                painter.circle_filled(center, halo, theme.void);
                painter.circle_filled(
                    center,
                    ring,
                    if self.canvas.selected_pin == Some(n) {
                        ink
                    } else {
                        accent
                    },
                );
            }
        }
    }
}
