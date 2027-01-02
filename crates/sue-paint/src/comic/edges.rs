//! Resize adjacent frame boundaries in picture space. Only the border
//! and its mask change. Artwork inside the folders stays in place.

mod geometry;
#[cfg(test)]
mod tests;

use super::shapes::{corners, is_smooth};
use super::styles::reshaped;
use super::{ComicEdit, Edit, bounds};
use crate::canvas::marks;
use crate::doc;
use crate::manga::{self, Panel};
use crate::studio::SuePaint;
use egui::{CursorIcon, Pos2, Vec2, pos2, vec2};
use geometry::{Edge, middle, rotate, sides, stretch};
use sue_core::{Arena, EntityId};
use sue_wm::AppletContext;

#[derive(Debug, Clone, Copy)]
enum Grip {
    /// Move only the selected side and optionally its neighbors.
    Edge(Edge),
    /// Close a single gutter, up to a neighboring edge or the canvas.
    Extend(Edge),
    /// Scale the entire contour around the opposite corner or side.
    Size {
        anchor: Pos2,
        corner: Pos2,
    },
    Turn(Pos2),
}

#[derive(Debug, Clone, Copy)]
struct Mark {
    at: Pos2,
    grip: Grip,
}

fn marks_for(panel: &Panel, reach: f32, size: [u32; 2]) -> Vec<Mark> {
    if panel.len() < 3 || reach <= 0. || !reach.is_finite() {
        return Vec::new();
    }
    let rect @ [l, t, r, b] = bounds(panel);
    let centre = middle(rect);
    let mut marks = Vec::new();
    let vertices = corners(panel).collect::<Vec<_>>();
    let smooth = is_smooth(panel);
    if !smooth {
        // Only a side between two corners can slide, not a step of a curve.
        let ends = |e: &Edge| {
            [e.index, (e.index + 1) % panel.len()]
                .iter()
                .all(|i| vertices.contains(i))
        };
        for edge in sides(panel).filter(|e| e.length > reach * 3. && ends(e)) {
            let at = edge.middle();
            marks.push(Mark {
                at,
                grip: Grip::Edge(edge),
            });
            let arrow = at - edge.out * (reach * 2.15);
            let back = at - edge.out * (reach * 3.6);
            if edge.margin(size).is_some_and(|d| d > 0.01)
                && manga::outside(panel, arrow.into()) < 0.
                && manga::outside(panel, back.into()) < 0.
            {
                marks.push(Mark {
                    at: arrow,
                    grip: Grip::Extend(edge),
                });
            }
        }
    }
    let pad = reach * 1.45;
    let box_corner = |p: Pos2, delta: Vec2| Mark {
        at: p + delta * pad,
        grip: Grip::Size {
            anchor: centre + (centre - p),
            corner: p,
        },
    };
    marks.extend([
        box_corner(pos2(l, t), vec2(-1., -1.)),
        box_corner(pos2(r, t), vec2(1., -1.)),
        box_corner(pos2(r, b), vec2(1., 1.)),
        box_corner(pos2(l, b), vec2(-1., 1.)),
    ]);
    if smooth {
        marks.extend([
            box_corner(pos2(centre.x, t), vec2(0., -1.)),
            box_corner(pos2(centre.x, b), vec2(0., 1.)),
            box_corner(pos2(l, centre.y), vec2(-1., 0.)),
            box_corner(pos2(r, centre.y), vec2(1., 0.)),
        ]);
    }
    marks.push(Mark {
        at: pos2(centre.x, t - pad - reach * 2.25),
        grip: Grip::Turn(centre),
    });
    marks
}

#[derive(Debug, Clone)]
struct Slide {
    panel: usize,
    edge: Edge,
    sign: f32,
}

#[derive(Debug, Clone)]
struct Group {
    layer: EntityId,
    base: Vec<Panel>,
    now: Vec<Panel>,
    slides: Vec<Slide>,
}

impl Group {
    fn new(layer: EntityId, panels: Vec<Panel>) -> Self {
        Self {
            layer,
            now: panels.clone(),
            base: panels,
            slides: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Boundary {
    groups: Vec<Group>,
    panel: usize,
    grip: Grip,
    start: Pos2,
    tap_limit: f32,
}

impl Boundary {
    fn begin(
        mut groups: Vec<Group>,
        panel: usize,
        grip: Grip,
        start: Pos2,
        mode: u8,
        size: [u32; 2],
        tap_limit: f32,
    ) -> Option<Self> {
        groups.first()?.base.get(panel)?;
        let mut close = None;
        match grip {
            Grip::Edge(reference) | Grip::Extend(reference) => {
                let mut gap = None::<f32>;
                for (i, group) in groups.iter().enumerate() {
                    for (j, shape) in group.base.iter().enumerate() {
                        if (i, j) == (0, panel) {
                            continue;
                        }
                        for edge in sides(shape) {
                            if let Some(info) = reference.relative(edge)
                                && info.opposite
                                && info.adjacent
                                && info.distance >= -0.5
                            {
                                let width = info.distance.max(0.);
                                gap = Some(gap.map_or(width, |g| g.min(width)));
                            }
                        }
                    }
                }
                let extend = matches!(grip, Grip::Extend(_));
                if extend {
                    let limit = reference.margin(size).filter(|d| *d >= 0.);
                    let by = gap.map(|g| limit.map_or(g, |edge| edge.min(g))).or(limit)?;
                    if by <= 0.01 {
                        return None;
                    }
                    close = Some(by);
                }
                let across_rows =
                    mode == 1 || (mode == 2 && reference.out.y.abs() >= reference.out.x.abs());
                for (i, group) in groups.iter_mut().enumerate() {
                    for (j, shape) in group.base.iter().enumerate() {
                        if (i, j) == (0, panel) {
                            group.slides.push(Slide {
                                panel,
                                edge: reference,
                                sign: 1.,
                            });
                            continue;
                        }
                        if extend || mode == 0 {
                            continue;
                        }
                        for edge in sides(shape) {
                            let Some(info) = reference.relative(edge) else {
                                continue;
                            };
                            let linked = if info.opposite {
                                (info.adjacent || across_rows)
                                    && gap.is_some_and(|d| (d - info.distance).abs() <= 0.55)
                            } else {
                                across_rows && info.distance.abs() <= 0.55
                            };
                            if linked {
                                group.slides.push(Slide {
                                    panel: j,
                                    edge,
                                    sign: if info.opposite { -1. } else { 1. },
                                });
                                break;
                            }
                        }
                    }
                }
                groups.retain(|g| !g.slides.is_empty());
            }
            _ => groups.truncate(1),
        }
        let mut result = Self {
            groups,
            panel,
            grip,
            start,
            tap_limit,
        };
        if let Some(by) = close
            && !result.slide(by)
        {
            return None;
        }
        Some(result)
    }

    fn slide(&mut self, distance: f32) -> bool {
        for group in &mut self.groups {
            for s in &group.slides {
                let Some(changed) = s.edge.slide(&group.base[s.panel], distance * s.sign) else {
                    return false;
                };
                group.now[s.panel] = changed;
            }
        }
        true
    }

    pub(super) fn drag(&mut self, p: Pos2, snap: bool) {
        if !p.is_finite() {
            return;
        }
        let delta = p - self.start;
        match self.grip {
            Grip::Edge(edge) => {
                let wanted = delta.dot(edge.out);
                if !self.slide(wanted) {
                    // Stop everyone at the first collapsing panel. Using
                    // the same displacement preserves both sides of a gap.
                    let (mut lo, mut hi) = (0., wanted);
                    for _ in 0..14 {
                        let mid = (lo + hi) * 0.5;
                        if self.slide(mid) {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    self.slide(lo);
                }
            }
            Grip::Extend(_) => {
                // A triangle is a tap, never an accidental drag.
                if delta.length_sq() > self.tap_limit * self.tap_limit {
                    let group = &mut self.groups[0];
                    group.now.clone_from(&group.base);
                }
            }
            Grip::Size { anchor, corner } => {
                let group = &mut self.groups[0];
                group.now[self.panel] =
                    stretch(&group.base[self.panel], anchor, corner, delta, snap);
            }
            Grip::Turn(center) => {
                let group = &mut self.groups[0];
                group.now[self.panel] =
                    rotate(&group.base[self.panel], center, self.start, p, snap);
            }
        }
    }

    pub(super) fn outlines(&self) -> Vec<Panel> {
        let mut result = Vec::new();
        for group in &self.groups {
            for (index, (a, b)) in group.base.iter().zip(&group.now).enumerate() {
                if a != b || (group.layer == self.groups[0].layer && index == self.panel) {
                    result.push(b.clone());
                }
            }
        }
        result
    }
}

fn movable(arena: &Arena, layer: EntityId) -> bool {
    use sue_model::picture;
    std::iter::once(layer)
        .chain(doc::folders_around(arena, layer))
        .all(|id| {
            arena.get_by_id(id).is_ok_and(|e| {
                !picture::is_locked(e)
                    && e.property(picture::VISIBLE)
                        .and_then(sue_core::Value::as_bool)
                        .unwrap_or(true)
            })
        })
}

fn hit(panel: &Panel, p: Pos2, reach: f32, size: [u32; 2]) -> Option<Grip> {
    marks_for(panel, reach, size)
        .into_iter()
        .filter_map(|mark| {
            let distance = mark.at.distance_sq(p);
            (distance <= reach * reach).then_some((distance, mark.grip))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, grip)| grip)
}

impl Grip {
    fn cursor(self) -> CursorIcon {
        let axis = match self {
            Self::Extend(_) => return CursorIcon::PointingHand,
            Self::Turn(_) => return CursorIcon::Grab,
            Self::Edge(edge) => edge.out,
            Self::Size { anchor, corner } => corner - anchor,
        };
        if axis.x.abs() * 2.4 < axis.y.abs() {
            CursorIcon::ResizeVertical
        } else if axis.y.abs() * 2.4 < axis.x.abs() {
            CursorIcon::ResizeHorizontal
        } else if axis.x * axis.y > 0. {
            CursorIcon::ResizeNwSe
        } else {
            CursorIcon::ResizeNeSw
        }
    }
}

impl SuePaint {
    pub(super) fn focused_frame(&self, arena: &Arena) -> Option<EntityId> {
        let id = self.layer()?;
        if manga::is_frame_folder(arena, id) {
            let layer = self.frame_layer_near(arena)?;
            (doc::folder_of(arena, layer) == Some(id)).then_some(layer)
        } else {
            (arena.get_by_id(id).ok()?.class() == manga::FRAME).then_some(id)
        }
    }

    fn other_frames(&self, arena: &Arena, active: EntityId) -> Vec<EntityId> {
        let Some(picture) = self.picture() else {
            return Vec::new();
        };
        sue_model::picture::layers(arena, picture)
            .into_iter()
            .rev()
            .filter(|&id| {
                id != active
                    && arena.get_by_id(id).is_ok_and(|e| e.class() == manga::FRAME)
                    && movable(arena, id)
            })
            .collect()
    }

    pub(crate) fn boundary_cursor(&self, arena: &Arena, p: Pos2, reach: f32) -> Option<CursorIcon> {
        let (layer, picked) = self.comic_picked.as_ref()?;
        if picked.len() != 1 || *layer != self.focused_frame(arena)? || !movable(arena, *layer) {
            return None;
        }
        let panels = doc::comic::panels(arena, *layer)?;
        picked
            .iter()
            .rev()
            .filter_map(|&index| panels.get(index))
            .find_map(|panel| hit(panel, p, reach, self.page(arena)?.1).map(Grip::cursor))
    }

    fn start_boundary(
        &self,
        arena: &Arena,
        active: EntityId,
        panels: &[Panel],
        p: Pos2,
        reach: f32,
    ) -> Option<ComicEdit> {
        let (on, picked) = self.comic_picked.as_ref()?;
        if picked.len() != 1 || *on != active || !movable(arena, active) {
            return None;
        }
        let (panel, grip) = picked.iter().rev().find_map(|&idx| {
            hit(panels.get(idx)?, p, reach, self.page(arena)?.1).map(|grip| (idx, grip))
        })?;
        let mut groups = vec![Group::new(active, panels.to_owned())];
        if matches!(grip, Grip::Extend(_))
            || (matches!(grip, Grip::Edge(_)) && self.frame_alignment != 0)
        {
            groups.extend(
                self.other_frames(arena, active)
                    .into_iter()
                    .filter_map(|id| {
                        doc::comic::panels(arena, id).map(|panels| Group::new(id, panels))
                    }),
            );
        }
        let size = self.page(arena)?.1;
        let change = Boundary::begin(groups, panel, grip, p, self.frame_alignment, size, reach)?;
        Some(ComicEdit::Boundary(Box::new(change)))
    }

    pub(super) fn press_frame(
        &mut self,
        arena: &Arena,
        active: EntityId,
        p: Pos2,
        reach: f32,
        add: bool,
    ) -> Option<ComicEdit> {
        let pick = |layer: EntityId, panels: Vec<Panel>| {
            let (panel, corner) = panels
                .iter()
                .enumerate()
                .find_map(|(i, points)| {
                    corners(points)
                        .filter_map(|idx| {
                            let d = Pos2::from(points[idx]).distance_sq(p);
                            (d <= reach * reach).then_some((idx, d))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(idx, _)| (i, Some(idx)))
                })
                .or_else(|| {
                    panels
                        .iter()
                        .position(|shape| manga::outside(shape, p.into()) <= 0.)
                        .map(|idx| (idx, None))
                })?;
            Some((layer, panels, panel, corner))
        };
        let mut found = None;
        if movable(arena, active)
            && let Some(panels) = doc::comic::panels(arena, active)
        {
            if let Some(edit) = self.start_boundary(arena, active, &panels, p, reach) {
                return Some(edit);
            }
            found = pick(active, panels);
        }
        let result = found.or_else(|| {
            self.other_frames(arena, active)
                .into_iter()
                .find_map(|id| pick(id, doc::comic::panels(arena, id)?))
        });
        let Some((layer, panels, panel, corner)) = result else {
            if !add {
                self.comic_picked = None;
            }
            return None;
        };
        if self.layer() != Some(layer)
            && let Some(doc) = self.doc_mut()
        {
            doc.layer = Some(layer);
            doc.picked.clear();
            doc.mask_edit = false;
        }
        self.pick_panel(layer, panel, add);
        Some(ComicEdit::Panel {
            layer,
            now: panels.clone(),
            base: panels,
            panel,
            corner,
            start: p.into(),
        })
    }

    pub(super) fn finish_boundary(&mut self, change: Boundary, cx: &mut AppletContext<'_>) {
        let label = tr!("edit-frame");
        let mut groups = change.groups;
        groups.retain(|group| group.now != group.base);
        if groups.is_empty() {
            return;
        }
        self.comic_step(
            cx,
            &label.clone(),
            move |arena| {
                let mut edit = Edit::new(&label);
                let as_dragged = |group: &Group| {
                    movable(arena, group.layer)
                        && doc::comic::panels(arena, group.layer).as_ref() == Some(&group.base)
                };
                if !groups.iter().all(as_dragged) {
                    return Ok((edit, ()));
                }
                for group in &groups {
                    edit = edit.then(reshaped(arena, group.layer, &group.now, &label)?);
                }
                Ok((edit, ()))
            },
            |_, _, ()| (),
        );
    }
}

pub(super) fn draw(
    ui: &egui::Ui,
    painter: &egui::Painter,
    panel: &Panel,
    screen: impl Fn([f32; 2]) -> Pos2,
    reach: f32,
    theme: &sue_wm::Theme,
    size: [u32; 2],
) {
    use crate::launchers::note_palette_mark;
    let cursor = ui.ctx().pointer_hover_pos();
    let hovered = |at: Pos2| {
        cursor.is_some_and(|p| p.distance(at) < marks::grab_reach(sue_wm::ui::Density::of(ui)))
    };
    for i in corners(panel) {
        let at = screen(panel[i]);
        marks::dot(painter, at, hovered(at), theme);
    }
    for m in marks_for(panel, reach, size) {
        let at = screen(m.at.into());
        let active = hovered(at);
        match m.grip {
            Grip::Edge(e) => {
                marks::handle(painter, at, active, theme);
                note_palette_mark(ui.ctx(), &format!("frame-edge-{}", e.index), at);
            }
            Grip::Turn(_) => {
                let [l, t, r, _] = bounds(panel);
                marks::stalk(painter, screen([(l + r) * 0.5, t]), at, active, theme);
                note_palette_mark(ui.ctx(), "frame-turn", at);
            }
            Grip::Extend(e) => {
                let dir = (screen(e.middle().into()) - at).normalized();
                let side = vec2(-dir.y, dir.x);
                let d = if active {
                    marks::control_point(theme)
                } else {
                    marks::knob(theme)
                };
                let base = at - dir * d;
                let points = vec![at + dir * d, base + side * d, base - side * d];
                painter.add(egui::Shape::convex_polygon(
                    points,
                    theme.warning(),
                    egui::Stroke::new(marks::hair(theme), theme.panel),
                ));
                note_palette_mark(ui.ctx(), &format!("frame-extend-{}", e.index), at);
            }
            Grip::Size { .. } => marks::handle(painter, at, active, theme),
        }
    }
}
