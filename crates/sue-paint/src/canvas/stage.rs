//! Reserve the World controls before fitting or interacting with the
//! drawing. A gesture, popup or playback can temporarily hide controls
//! without changing the canvas coordinates under the stylus.
use egui::{Pos2, Rect, Ui, vec2};
use sue_core::{Arena, EntityId};
use sue_wm::{
    Theme,
    ui::{Density, Space},
};

use crate::{
    studio::SuePaint,
    three::{self, world},
    tools::Tool,
};

#[cfg(test)]
mod tests;

pub(crate) struct Stage {
    pub canvas: Rect,
    pub density: Density,
    pub camera: Option<CameraBar>,
    pub camera_menu: Option<Rect>,
    pub picker: Option<Rect>,
    /// Either a row at the bottom or a column at the side.
    pub actions: Option<Rect>,
    pub column: bool,
    pub members: Vec<EntityId>,
}

pub(crate) struct CameraBar {
    pub bounds: Rect,
    pub buttons: [Rect; 6],
}

struct Metrics {
    rim: f32,
    side: f32,
    height: f32,
    pad: f32,
    gap: f32,
    select: f32,
}

impl SuePaint {
    pub(in crate::canvas) fn stage(
        &self,
        ui: &Ui,
        viewport: Rect,
        arena: &Arena,
        theme: &Theme,
    ) -> Stage {
        let touch = sue_wm::widgets::is_touch(ui.ctx());
        let density = if touch {
            Density::Touch
        } else {
            Density::of(ui)
        };
        let mut result = Stage::plain(viewport, density);
        // On a narrow screen bare only removes the status and scroll bars.
        // Keep the World controls until the artist asks for fullscreen.
        if self.touch.fullscreen || self.light_tool {
            return result;
        }
        let Some(layer) = self.layer() else {
            return result;
        };
        let camera = world::is_world(arena, layer);
        let owner = if camera {
            layer
        } else {
            if three::is_3d(arena, layer) {
                return result;
            }
            let Some(owner) = world::owner(arena, layer) else {
                return result;
            };
            owner
        };
        if !three::scene::editable(arena, owner) {
            return result;
        }
        let operation = self.toolbox.tool() == Tool::Operation && self.toolbox.current().mode == 0;
        let buttons = camera && (touch || self.pose_controls.show_camera_bar);
        let actions = !camera || operation;
        if !buttons && !actions {
            return result;
        }
        if camera
            && operation
            && let Some(picture) = self.picture()
        {
            result.members = world::members(arena, picture, layer);
            result.members.reverse();
        }
        let metrics = Metrics {
            rim: theme.space(if self.ruler_bar {
                Space::P32
            } else {
                Space::P8
            }),
            side: density.min_hit().max(30.),
            height: density.control_height().max(density.min_hit()),
            pad: theme.space(Space::P2),
            gap: theme.space(Space::P4),
            select: theme.space(Space::P48) * 4.,
        };
        let widths = buttons.then(|| Self::world_camera_widths(ui, theme, density));
        let picker = !result.members.is_empty();
        result.arrange(&metrics, widths, actions, picker);
        result
    }
}

impl Stage {
    fn plain(canvas: Rect, density: Density) -> Self {
        Self {
            canvas,
            density,
            camera: None,
            camera_menu: None,
            picker: None,
            actions: None,
            column: false,
            members: Vec::new(),
        }
    }

    fn arrange(&mut self, m: &Metrics, labels: Option<[f32; 6]>, actions: bool, picker: bool) {
        let outer = self.canvas;
        let room = outer.shrink(m.rim);
        if room.width() < m.side + 2. * m.pad || room.height() < m.side * 2. {
            return;
        }
        // A short landscape viewport can put the two groups outside the
        // artwork on the left and right. Leave enough width for drawing.
        if room.width() > room.height() * 1.84
            && room.height() < m.side * 10.
            && let Some(labels) = labels
            && actions
            && self.sides(room, m, labels, picker)
        {
            return;
        }
        // A docked timeline can leave just a few rows on a phone. Keep the
        // active mode visible and unfold the drag handles only when requested.
        if self.density == Density::Touch
            && actions
            && labels.is_some()
            && room.height() < 8. * m.side
            && self.single_row(room, m, picker)
        {
            return;
        }
        let h = m.height + 2. * m.pad;
        let show_actions = actions && room.height() >= h + m.side;
        if show_actions {
            let mut row = room;
            row.min.y = row.max.y - h;
            self.actions = Some(row);
            self.canvas.max.y = row.top();
        }
        let Some(labels) = labels else {
            if picker && show_actions {
                self.picker_above(room, m);
            }
            return;
        };
        let max_height = self.canvas.bottom() - room.top() - m.side;
        let width = room.width() - 2. * m.pad;
        let pad = m.pad;
        let fits = |columns: usize, widths: &[f32; 6]| {
            widths
                .chunks(columns)
                .all(|row| row.iter().sum::<f32>() <= width)
                && (6 / columns) as f32 * m.side + 2. * pad <= max_height
        };
        let mut widths = labels;
        // In a tablet dock prefer one shared row of controls over another
        // row that would force the fitted scene to shrink.
        if picker
            && self.density == Density::Touch
            && room.height() < m.side * 11.
            && labels.iter().sum::<f32>() + m.gap + m.select > width
            && 6. * m.side + m.gap + m.select <= width
        {
            widths = [m.side; 6];
        }
        let Some(columns) = [6, 3, 2]
            .into_iter()
            .find(|&n| fits(n, &widths))
            .or_else(|| {
                widths = [m.side; 6];
                [6, 3, 2, 1].into_iter().find(|&n| fits(n, &widths))
            })
        else {
            if picker && show_actions {
                self.picker_above(room, m);
            }
            return;
        };
        let w = widths
            .chunks(columns)
            .map(|r| r.iter().sum::<f32>())
            .fold(0., f32::max)
            + 2. * pad;
        let height = (6 / columns) as f32 * m.side + 2. * pad;
        let select = m.select.min(room.width());
        let beside = picker && w + m.gap + select <= room.width() && m.height <= height;
        let x = if beside {
            room.left()
        } else {
            room.center().x - w * 0.5
        };
        let bounds = Rect::from_min_size(egui::pos2(x, room.top()), vec2(w, height));
        let mut buttons = [Rect::NOTHING; 6];
        for (r, widths) in widths.chunks(columns).enumerate() {
            let mut x = bounds.center().x - widths.iter().sum::<f32>() * 0.5;
            for (c, &width) in widths.iter().enumerate() {
                let at = egui::pos2(x, room.top() + pad + r as f32 * m.side);
                buttons[r * columns + c] = Rect::from_min_size(at, vec2(width, m.side));
                x += width;
            }
        }
        self.canvas.min.y = bounds.bottom();
        self.camera = Some(CameraBar { bounds, buttons });
        if beside {
            self.picker = Some(Rect::from_min_size(
                egui::pos2(room.right() - select, bounds.center().y - m.height * 0.5),
                vec2(select, m.height),
            ));
        } else if picker && show_actions {
            self.picker_above(room, m);
        }
    }

    fn single_row(&mut self, room: Rect, m: &Metrics, picker: bool) -> bool {
        let height = m.height + m.pad * 2.;
        // On the smallest screens, shorten the camera and overflow buttons
        // before sacrificing the layer name to the dropdown arrow.
        let compact = picker && room.width() < 7. * m.side;
        let action_min = if compact {
            m.side + m.pad * 2.
        } else {
            2. * m.side
        };
        let picker_min = if picker { m.side + m.gap } else { 0. };
        let spare = room.width() - m.gap - action_min - picker_min;
        if spare < m.side || room.height() < height + m.side {
            return false;
        }
        let width = if compact {
            m.side
        } else {
            (spare * 0.45).clamp(m.side, m.side * 2.)
        };
        let y = room.top() + m.pad;
        let camera = Rect::from_min_size(Pos2::new(room.left(), y), vec2(width, m.height));
        self.camera_menu = Some(camera);
        let mut left = camera.right() + m.gap;
        if picker {
            let cap = room.right() - left - m.gap;
            let available = (cap - action_min).min(m.select);
            let w = if compact {
                available
            } else {
                available.min((cap * 0.46).max(m.side * 2.5))
            };
            let pick = Rect::from_min_size(Pos2::new(left, y), vec2(w, m.height));
            self.picker = Some(pick);
            left = pick.right() + m.gap;
        }
        let actions = Rect::from_min_max(
            Pos2::new(left, room.top()),
            Pos2::new(room.right(), room.top() + height),
        );
        self.actions = Some(actions);
        self.canvas.min.y = actions.bottom() + m.gap;
        true
    }

    fn picker_above(&mut self, room: Rect, m: &Metrics) {
        let Some(row) = self.actions else {
            return;
        };
        let bottom = row.top() - m.gap;
        if bottom - m.height < self.canvas.top() + m.side {
            return;
        }
        let pick = Rect::from_center_size(
            egui::pos2(room.center().x, bottom - m.height * 0.5),
            vec2(m.select.min(room.width()), m.height),
        );
        self.canvas.max.y = pick.top();
        self.picker = Some(pick);
    }

    fn sides(&mut self, room: Rect, m: &Metrics, widths: [f32; 6], picker: bool) -> bool {
        let max = widths.into_iter().fold(m.side, f32::max);
        let Some(cols) = [1usize, 2, 3]
            .into_iter()
            .find(|n| (6 / *n) as f32 * m.side + 2. * m.pad <= room.height())
        else {
            return false;
        };
        let top = if picker {
            room.top() + m.height + m.gap
        } else {
            room.top()
        };
        let margin = egui::Vec2::splat(m.pad);
        // On a short phone prefer a narrower picker to moving three
        // rows of controls onto the drawing's vertical axis.
        let keep = room.height().min(m.side * 5.);
        let spare = room.width() - (m.gap + m.pad) * 2.;
        let target = (m.select * 0.82).max(m.side * 3.);
        let minimum = m.side * 3.;
        let max = if spare - max * (cols as f32) < minimum + keep {
            m.side
        } else {
            max
        };
        let size = vec2(max * cols as f32, (6 / cols) as f32 * m.side) + margin * 2.;
        let available = room.width() - size.x - 2. * m.gap;
        let w = (available - keep).clamp(minimum, target);
        if available - w < keep || room.bottom() - top < 2. * m.height + 2. * m.pad {
            return false;
        }
        let bounds = Rect::from_center_size(
            egui::pos2(room.left() + size.x * 0.5, room.center().y),
            size,
        );
        let buttons = std::array::from_fn(|i| {
            let at = bounds.left_top()
                + vec2(
                    m.pad + (i % cols) as f32 * max,
                    m.pad + (i / cols) as f32 * m.side,
                );
            Rect::from_min_size(at, vec2(max, m.side))
        });
        let x = room.right() - w;
        self.camera = Some(CameraBar { bounds, buttons });
        self.actions = Some(Rect::from_min_max(Pos2::new(x, top), room.right_bottom()));
        self.picker =
            picker.then(|| Rect::from_min_size(Pos2::new(x, room.top()), vec2(w, m.height)));
        self.canvas.min.x = bounds.right() + m.gap;
        self.canvas.max.x = x - m.gap;
        self.column = true;
        true
    }
}
