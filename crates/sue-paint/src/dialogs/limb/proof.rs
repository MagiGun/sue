//! A clipped, resolution-bounded frame proof. Interaction uses the inverse
//! common-parent transform, including any animated folder and camera.
use super::*;
use crate::{doc, panels::run_button::UNTINTED};
use egui::{
    Align2, Color32, ColorImage, CursorIcon, Painter, PointerButton, Pos2, Rect, Response, Sense,
    Shape, Stroke, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use sue_model::picture::{self, LayerStyle};
use sue_picture::{
    anim::motion::limb::solve,
    composite::{self, FrameView},
};
use sue_wm::ui::{Density, FOCUS_RING_WIDTH, Space, TextRole};

#[derive(Clone, Copy, PartialEq)]
struct ImageKey {
    parts: Parts,
    stamp: u64,
    frame: u32,
    crop: [i64; 4],
    resolution: [u32; 2],
    solo: bool,
}

#[derive(Clone)]
pub(super) struct Drag {
    before: Draft,
    joint: usize,
    offset: Vec2,
    created: bool,
}

#[derive(Clone, Default)]
pub(super) struct Card {
    pub(super) drag: Option<Drag>,
    zoom: f32,
    pan: Vec2,
    pinching: bool,
    source: Option<(u32, Arc<FrameView>)>,
    key: Option<ImageKey>,
    texture: Option<TextureHandle>,
    pub(super) hidden: bool,
    pub(super) local: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Map {
    pub(super) canvas: Rect,
    pub(super) scale: f32,
    pub(super) inverse: [f32; 6],
}

impl Map {
    pub(super) fn screen(self, [u, v]: Point) -> Pos2 {
        let [a, b, c, d, x, y] = self.inverse;
        let det = a * d - b * c;
        let [u, v] = [u as f32 - x, v as f32 - y];
        self.canvas.min + vec2(d * u - b * v, a * v - c * u) * (self.scale / det)
    }

    pub(super) fn parent(self, at: Pos2) -> Point {
        let [a, b, c, d, x, y] = self.inverse;
        let v = (at - self.canvas.min) / self.scale;
        [a * v.x + b * v.y + x, c * v.x + d * v.y + y].map(f64::from)
    }

    fn crop(self, area: Rect) -> ([i64; 4], Rect) {
        let visible = self.canvas.intersect(area);
        let lo = ((visible.min - self.canvas.min) / self.scale).floor();
        let hi = ((visible.max - self.canvas.min) / self.scale).ceil();
        let target = Rect::from_min_max(
            self.canvas.min + lo * self.scale,
            self.canvas.min + hi * self.scale,
        );
        (
            [
                lo.x as i64,
                lo.y as i64,
                (hi.x - lo.x) as i64,
                (hi.y - lo.y) as i64,
            ],
            target,
        )
    }
}

impl Card {
    pub(super) fn fit(&mut self) {
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
    }

    pub(super) fn zoom(&mut self, factor: f32, anchor: Vec2) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let start = self.zoom.max(1.);
        self.zoom = (start * factor).clamp(1., 32.);
        self.pan += (anchor - self.pan) * (1. - self.zoom / start);
    }

    fn map(&mut self, area: Rect, size: [u32; 2], inverse: [f32; 6]) -> Option<Map> {
        let [a, b, c, d, _, _] = inverse;
        let det = a * d - b * c;
        if !inverse.iter().all(|x| x.is_finite()) || !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let size = vec2(size[0] as f32, size[1] as f32);
        self.zoom = self.zoom.max(1.);
        let scale = (area.width() / size.x).min(area.height() / size.y) * self.zoom;
        let freedom = ((size * scale - area.size()) * 0.5).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-freedom, freedom);
        let canvas = Rect::from_center_size(area.center() + self.pan, size * scale);
        Some(Map {
            canvas,
            scale,
            inverse,
        })
    }
}

impl Review {
    fn camera(&mut self, ui: &Ui, response: &Response) -> bool {
        let area = response.rect;
        let touch = ui.input(|i| i.multi_touch());
        if let Some(touch) = touch.filter(|t| area.contains(t.center_pos) || self.card.pinching) {
            if let Some(drag) = self.card.drag.take() {
                self.draft = drag.before;
                if self.grouping {
                    self.undo.pop_back();
                    self.grouping = false;
                }
                self.invalidate();
            }
            self.card.pinching = true;
            self.card.pan += touch.translation_delta;
            self.card
                .zoom(touch.zoom_delta, touch.center_pos - area.center());
            return true;
        }
        if self.card.pinching {
            self.card.pinching = ui.input(|i| i.pointer.primary_down());
            return true;
        }
        if response.hovered()
            && !response.dragged()
            && let Some(cursor) = ui.ctx().pointer_hover_pos()
        {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta != 0. && (response.has_focus() || ui.input(|i| i.modifiers.command)) {
                self.card
                    .zoom((0.005 * delta).exp(), cursor - area.center());
                ui.input_mut(|i| i.smooth_scroll_delta.y = 0.);
            }
        }
        let pan = self.pan || self.draft.mode == Mode::Preview || self.draft.release;
        if response.dragged_by(PointerButton::Middle) || pan && response.dragged() {
            self.card.pan += ui.input(|i| i.pointer.delta());
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            return true;
        }
        if pan && response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        pan
    }

    fn refresh(&mut self, ui: &Ui, arena: &Arena, source: &FrameView, key: ImageKey) -> bool {
        if self.card.key == Some(key) {
            return true;
        }
        let mut view = source.clone();
        let rig = &self.draft.rig;
        let parts = rig.parts();
        let is_part = |id| id == parts.upper || id == parts.lower || parts.end == Some(id);
        if self.solo {
            for id in picture::layers(arena, rig.picture()) {
                if !is_part(id)
                    && !doc::is_folder(arena, id)
                    && !doc::folders_around(arena, id).into_iter().any(is_part)
                {
                    view.hidden.insert(id);
                }
            }
        }
        let rest = self.draft.mode == Mode::Bind || self.draft.release;
        rig.preview(arena, &mut view, self.time(), rest);
        let layers = [Some(parts.upper), Some(parts.lower), parts.end];
        self.card.hidden = layers.into_iter().flatten().any(|id| {
            std::iter::once(id)
                .chain(doc::folders_around(arena, id))
                .any(|part| {
                    view.hidden.contains(&part)
                        || arena.get_by_id(part).is_ok_and(|entity| {
                            let style = LayerStyle::of(entity);
                            !style.visible || style.draft
                        })
                })
        });
        self.card.local = layers.into_iter().flatten().any(|id| {
            anim::motion::pose(arena, id, self.time(), rig.size())
                .is_some_and(|pose| !pose.is_still())
        });
        let Some((rgba, [w, h])) =
            composite::preview_frame(arena, rig.picture(), key.resolution, &view, Some(key.crop))
        else {
            return false;
        };
        let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        if let Some(texture) = &mut self.card.texture {
            texture.set(image, TextureOptions::LINEAR);
        } else {
            self.card.texture = Some(ui.ctx().load_texture(
                "limb-proof",
                image,
                TextureOptions::LINEAR,
            ));
        }
        self.card.key = Some(key);
        true
    }

    pub(super) fn canvas(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, height: f32) {
        let width = ui.available_width().max(theme.space(Space::P48));
        let (area, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tr!("limb-proof")));
        let picture = self.draft.rig.picture();
        let frame = self.draft.frame;
        let source = match &self.card.source {
            Some((cached, view)) if *cached == frame => view.clone(),
            _ => {
                let view = Arc::new(
                    anim::frame_view(arena, picture, frame, None, None).unwrap_or_default(),
                );
                self.card.source = Some((frame, view.clone()));
                view
            }
        };
        let parent = doc::folder_of(arena, self.draft.rig.parts().upper);
        let inverse = parent
            .and_then(|id| source.warp(arena, id))
            .unwrap_or([1., 0., 0., 1., 0., 0.]);
        let navigated = self.camera(ui, &response);
        let margin = theme.space(Space::P8);
        let Some(map) = self
            .card
            .map(area.shrink(margin), self.draft.rig.size(), inverse)
        else {
            self.clock = None;
            self.error = Some(tr!("limb-render"));
            return;
        };
        let hit = Density::of(ui).control_height() * 0.55;
        if !navigated {
            self.interact(ui, &response, map, hit);
        }
        let (crop, rect) = map.crop(area);
        let fast = self.clock.is_some()
            || self.card.pinching
            || self.grouping
            || self.scrub
            || response.dragged();
        let cap = if fast { [448, 320] } else { [960, 720] };
        let resolution =
            [rect.width(), rect.height()].map(|n| (n * ui.ctx().pixels_per_point()).ceil() as u32);
        let stamp = if self.draft.mode == Mode::Bind && !self.solo && !self.draft.release {
            0
        } else {
            self.update.wrapping_add(1)
        };
        let key = ImageKey {
            parts: self.draft.rig.parts(),
            stamp,
            frame,
            crop,
            solo: self.solo,
            resolution: std::array::from_fn(|i| resolution[i].clamp(1, cap[i])),
        };
        if !self.refresh(ui, arena, &source, key) {
            self.clock = None;
            self.error = Some(tr!("limb-render"));
            return;
        }
        self.error = None;
        let painter = ui.painter_at(area);
        painter.rect_filled(area, theme.control_radius, theme.void);
        if let Some(texture) = &self.card.texture {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                UNTINTED,
            );
        }
        if self.draft.mode != Mode::Preview && !self.draft.release {
            self.overlay(&painter, theme, arena, map);
        }
    }

    fn joints(&self) -> [Point; 3] {
        let rig = &self.draft.rig;
        if self.draft.mode == Mode::Bind || !rig.has_keys() {
            rig.rest()
        } else {
            rig.solved(self.time())
                .map_or_else(|| rig.rest(), |s| s.joints)
        }
    }

    fn hit(&self, map: Map, pos: Pos2, radius: f32) -> Option<(usize, Pos2)> {
        let joints = self.joints();
        let goal = (self.draft.mode == Mode::Pose).then(|| (2, self.targets().goal));
        joints
            .into_iter()
            .enumerate()
            .take(self.draft.placed)
            .chain(goal)
            .map(|(i, p)| (i, map.screen(p)))
            .filter(|(_, p)| p.distance(pos) <= radius)
            .min_by(|(i, a), (j, b)| {
                a.distance(pos)
                    .total_cmp(&b.distance(pos))
                    .then_with(|| j.cmp(i))
            })
    }

    fn interact(&mut self, ui: &Ui, response: &Response, map: Map, hit: f32) {
        let primary = PointerButton::Primary;
        let cursor = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.interact_pos()));
        if response.hovered()
            && let Some(pos) = cursor
        {
            let cursor = if self.hit(map, pos, hit).is_some() {
                CursorIcon::Grab
            } else {
                CursorIcon::Crosshair
            };
            ui.ctx().set_cursor_icon(cursor);
        }
        let click = response.clicked_by(primary);
        if (click || response.drag_started_by(primary))
            && let Some(pos) = if click {
                cursor
            } else {
                ui.input(|i| i.pointer.press_origin()).or(cursor)
            }
        {
            response.request_focus();
            self.clock = None;
            self.warning = None;
            let placing = self.draft.mode == Mode::Bind && self.draft.placed < 3;
            let found = self.hit(map, pos, hit);
            if !map.canvas.contains(pos) && found.is_none() {
                return;
            }
            let (joint, offset) = if placing {
                (self.draft.placed, Vec2::ZERO)
            } else if let Some((id, handle)) = found {
                if click {
                    if id == 1 && self.draft.mode == Mode::Pose {
                        self.flip();
                    } else {
                        self.draft.selected = id;
                    }
                    ui.ctx().request_repaint();
                    return;
                }
                (id, handle - pos)
            } else if self.draft.mode == Mode::Pose {
                (2, Vec2::ZERO)
            } else {
                (self.draft.selected, Vec2::ZERO)
            };
            self.card.drag = Some(Drag {
                before: self.draft.clone(),
                joint,
                offset,
                created: placing,
            });
        }
        let stop = click || response.drag_stopped_by(primary);
        if (stop || response.dragged_by(primary))
            && let Some(pos) = cursor
            && let Some(drag) = self.card.drag.clone()
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let at = map.parent(pos + drag.offset);
            if self.draft.mode == Mode::Pose && drag.joint == 1 {
                let current = self.targets();
                let other = Targets {
                    flip: !current.flip,
                    ..current
                };
                let distance = |targets| {
                    let rig = &self.draft.rig;
                    solve(rig.rest(), targets, rig.max_bend(), rig.follow())
                        .map_or(f32::INFINITY, |s| map.screen(s.joints[1]).distance(pos))
                };
                if distance(other) < distance(current) {
                    self.pose(other, true);
                }
            } else {
                let move_goal = self.planted == ui.input(|i| i.modifiers.shift);
                self.position(drag.joint, at, move_goal, true);
            }
            if stop {
                self.card.drag = None;
                if drag.created && self.draft.ready() {
                    self.mode(Mode::Pose);
                }
            }
        }
    }

    fn overlay(&self, painter: &Painter, theme: &Theme, arena: &Arena, map: Map) {
        let onion = anim::Onion::of(arena, self.draft.rig.picture());
        let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let colors = [color(onion.before_color), color(onion.after_color)];
        let edge = crate::canvas::marks::outline_tones()[0].to_opaque();
        let hair = theme.hairline().width;
        let size = theme.space(Space::P4);
        let font = theme.text_font(TextRole::Caption);
        let radius = font.size * 0.5 + theme.space(Space::P2);
        let points = self.joints().map(|p| map.screen(p));
        let rig = &self.draft.rig;
        if self.draft.mode == Mode::Pose {
            if self.trail && rig.has_keys() {
                let n = (self.length - 1).clamp(1, 64);
                let path: Vec<_> = (0..=n)
                    .filter_map(|i| {
                        let frame =
                            (u64::from(i) * u64::from(self.length - 1) / u64::from(n)) as u32;
                        Some(map.screen(rig.solved(self.at(frame))?.joints[2]))
                    })
                    .collect();
                painter.add(Shape::line(
                    path.clone(),
                    Stroke::new(FOCUS_RING_WIDTH + hair, UNTINTED),
                ));
                painter.add(Shape::line(path, Stroke::new(hair, edge)));
            }
            let goal = map.screen(self.targets().goal);
            if points[2].distance(goal) > radius {
                painter.line_segment(
                    [points[2], goal],
                    Stroke::new(FOCUS_RING_WIDTH + hair, UNTINTED),
                );
                painter.line_segment([points[2], goal], Stroke::new(hair, edge));
                for axis in [Vec2::X, Vec2::Y] {
                    painter.line_segment(
                        [goal - radius * axis, goal + radius * axis],
                        Stroke::new(FOCUS_RING_WIDTH, edge),
                    );
                }
                painter.circle_stroke(goal, radius, Stroke::new(hair, edge));
            }
        }
        for i in 0..self.draft.placed.saturating_sub(1) {
            let a = points[i];
            let b = points[i + 1];
            let v = b - a;
            let mid = a + v * 0.32;
            let normal = vec2(-v.y, v.x).normalized() * size.min(v.length() * 0.16);
            painter.add(Shape::convex_polygon(
                vec![a, mid - normal, b, mid + normal],
                colors[i],
                Stroke::new(hair, edge),
            ));
            painter.line_segment([a, b], Stroke::new(hair, UNTINTED));
        }
        for (i, at) in points.into_iter().enumerate().take(self.draft.placed) {
            let selected = i == self.draft.selected;
            let fill = if selected {
                colors[usize::from(i != 0)]
            } else {
                UNTINTED
            };
            painter.circle(at, radius, fill, Stroke::new(hair, edge));
            if selected {
                painter.circle_stroke(
                    at,
                    radius + size,
                    Stroke::new(FOCUS_RING_WIDTH + hair, UNTINTED),
                );
                painter.circle_stroke(at, radius + size, Stroke::new(FOCUS_RING_WIDTH, fill));
            }
            painter.text(
                at,
                Align2::CENTER_CENTER,
                (i + 1).to_string(),
                font.clone(),
                if sue_wm::ui::contrast(edge, fill) > sue_wm::ui::contrast(UNTINTED, fill) {
                    edge
                } else {
                    UNTINTED
                },
            );
        }
    }
}
