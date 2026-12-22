//! Divider gestures start at the layout the artist actually sees. A
//! divider between two groups borrows only from those two, even after
//! automatic minimum sizes changed the previous weights.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Resize {
    holder: Holder,
    origin: f32,
    upper: usize,
    lower: usize,
    /// Each visible group's original index, length and minimum length.
    pieces: Vec<(usize, f32, f32)>,
    /// All weights, even for tabs hidden by the workspace.
    original: Vec<f32>,
    manual: bool,
}

impl Resize {
    fn new<P: DockPanel>(
        dock: &DockLayout<P>,
        laid: &Laid<P>,
        split: Split,
        at: Pos2,
    ) -> Option<Self> {
        let holder = split.holder;
        let (groups, manual) = match holder {
            Holder::Column(side, index) => {
                let column = dock.columns(side).get(index)?;
                (&column.groups, column.manual_heights)
            }
            Holder::Top => (&dock.top, false),
            Holder::Bottom => (&dock.bottom, false),
        };
        let mut pieces = Vec::new();
        for group in laid.groups.iter().filter(|g| g.holder == holder) {
            let (length, least) = if holder.is_row() {
                let least = group
                    .tabs
                    .iter()
                    .map(|p| p.min_width())
                    .fold(46.0, f32::max)
                    .min(120.0);
                (group.rect.width(), least)
            } else {
                (
                    group.rect.height(),
                    group.body.top() - group.rect.top() + MANUAL_BODY,
                )
            };
            pieces.push((group.index, length, least.min(length)));
        }
        let index = |which| pieces.iter().position(|(i, _, _)| *i == which);
        Some(Self {
            holder,
            origin: if holder.is_row() { at.x } else { at.y },
            upper: index(split.upper)?,
            lower: index(split.lower)?,
            pieces,
            original: groups.iter().map(|g| g.weight).collect(),
            manual,
        })
    }

    fn move_to<P: DockPanel>(&self, dock: &mut DockLayout<P>, at: Option<Pos2>) {
        let delta = at.map_or(
            0.0,
            |p| if self.holder.is_row() { p.x } else { p.y } - self.origin,
        );
        let (_, a, min_a) = self.pieces[self.upper];
        let (_, b, min_b) = self.pieces[self.lower];
        let delta = delta.clamp(min_a - a, b - min_b);
        let restore = delta.abs() < 0.01;
        if let Holder::Column(side, index) = self.holder
            && let Some(column) = dock.columns_mut(side).get_mut(index)
        {
            column.manual_heights = self.manual || !restore;
        }
        let Some(groups) = dock.groups_mut(self.holder) else {
            return;
        };
        if groups.len() != self.original.len() {
            return;
        }
        if restore {
            for (g, weight) in groups.iter_mut().zip(&self.original) {
                g.weight = *weight;
            }
            return;
        }
        // Keep the total weight of visible groups. A hidden palette keeps
        // its share for the day it comes back.
        let sum: f32 = self
            .pieces
            .iter()
            .map(|(i, _, _)| self.original[*i].max(0.01))
            .sum();
        let length: f32 = self.pieces.iter().map(|(_, length, _)| *length).sum();
        let scale = sum / length.max(1.0);
        for (pos, &(index, base, _)) in self.pieces.iter().enumerate() {
            let change = if pos == self.upper {
                delta
            } else if pos == self.lower {
                -delta
            } else {
                0.0
            };
            groups[index].weight = ((base + change) * scale).max(0.01);
        }
    }
}

impl<P: DockPanel> DockLayout<P> {
    fn edge_start(&self, laid: &Laid<P>, side: Side, index: usize, at: Pos2) -> Option<Drag<P>> {
        let column = self.columns(side).get(index)?;
        let (_, _, rect) = laid
            .columns
            .iter()
            .find(|(s, i, _)| (*s, *i) == (side, index))?;
        // Prevent a widening column from suddenly collapsing itself or
        // another column into the icon strip. The artist can fold it.
        let most = rect.width() + (laid.center.width() - MIN_CENTER).max(0.0);
        Some(Drag::Edge {
            side,
            column: index,
            from: at.x,
            width: rect.width(),
            original: column.width,
            manual: column.manual_width,
            most,
        })
    }

    /// Undo the live size change if Escape is pressed. Dropping a panel
    /// already waits until release, so there is nothing to undo for it.
    fn resize_to(&mut self, drag: &Drag<P>, at: Option<Pos2>) {
        match *drag {
            Drag::Edge {
                side,
                column,
                from,
                width,
                original,
                manual,
                most,
            } => {
                if let Some(point) = at.filter(|p| (p.x - from).abs() >= 0.01) {
                    let delta = if side == Side::Left {
                        point.x - from
                    } else {
                        from - point.x
                    };
                    self.set_column_width(side, column, (width + delta).min(most));
                } else if let Some(col) = self.columns_mut(side).get_mut(column) {
                    col.width = original;
                    col.manual_width = manual;
                }
            }
            Drag::Split(ref split) => split.move_to(self, at),
            Drag::Bottom {
                from,
                height,
                most,
                original,
            } => {
                self.bottom_height = at.filter(|p| p.y != from).map_or(original, |p| {
                    (height + from - p.y).clamp(BOTTOM_LEAST, most)
                });
            }
            Drag::Top {
                from,
                height,
                most,
                original,
            } => {
                let least = self
                    .top
                    .iter()
                    .flat_map(|group| group.tabs.iter())
                    .map(|tab| tab.min_height())
                    .fold(24.0, f32::max)
                    .min(90.0);
                self.top_height = at.filter(|p| p.y != from).map_or(original, |p| {
                    (height + p.y - from).clamp(least, most.max(least))
                });
            }
            Drag::Panel { .. } => {}
        }
    }

    /// Cancel a divider or panel grab even if the dock is no longer
    /// drawn, for example after switching to a compact layout mid-drag.
    pub fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            if let Drag::Panel {
                panel,
                floating: Some(original),
                ..
            } = drag
            {
                self.set_floating_rect(panel, original);
            } else {
                self.resize_to(&drag, None);
            }
        }
    }

    /// A touch cancel may be followed by an emulated pointer release.
    /// In that case the release must not keep the live resize or drop.
    pub(super) fn drag_cancelled(input: &egui::InputState) -> bool {
        input.key_pressed(egui::Key::Escape)
            || !input.focused
            || input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::WindowFocused(false)
                        | egui::Event::Touch {
                            phase: egui::TouchPhase::Cancel,
                            ..
                        }
                )
            })
    }

    /// Drag columns and row edges, and the dividers between groups. Use
    /// the initial press and final release, even if a pen supplies both
    /// the last move and the release in a single frame.
    pub fn splitters(&mut self, ui: &mut Ui, laid: &Laid<P>, theme: &Theme) {
        let (pointer, press, down, release, cancel) = ui.input(|input| {
            let p = &input.pointer;
            (
                p.interact_pos(),
                p.press_origin().or(p.interact_pos()),
                p.primary_down(),
                p.button_released(egui::PointerButton::Primary),
                Self::drag_cancelled(input),
            )
        });
        let locked = self.locked;
        let touch = crate::widgets::is_touch(ui.ctx());
        let line = |rect: Rect, id: Id, across: bool| {
            if locked {
                return false;
            }
            // Keep the hairline and the actual panel edges fixed. A
            // finger can grab either side of it without pixel hunting.
            let grab = if touch {
                rect.expand2(if across { vec2(4., 0.) } else { vec2(0., 4.) })
            } else {
                rect
            };
            if touch {
                // Paint reads raw input too. Prevent the canvas half of
                // the grab area from starting a stroke while resizing.
                crate::cover::cover(ui.ctx(), ui.layer_id(), grab);
            }
            let response = ui.interact(grab, id, Sense::drag());
            if response.hovered() || response.dragged() {
                let lit = Stroke::new(
                    if response.dragged() { 2.0 } else { 1.0 },
                    theme.border_active,
                );
                if across {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    ui.painter().vline(rect.center().x, rect.y_range(), lit);
                } else {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                    ui.painter().hline(rect.x_range(), rect.center().y, lit);
                }
            }
            response.drag_started_by(egui::PointerButton::Primary)
        };
        for &(side, column, rect) in &laid.edges {
            if line(rect, Id::unique(("sue-dock-edge", side, column)), true)
                && let Some(at) = press
            {
                self.drag = self.edge_start(laid, side, column, at);
            }
        }
        for split in &laid.splits {
            if line(
                split.rect,
                Id::unique(("sue-dock-split", split.holder, split.upper)),
                split.holder.is_row(),
            ) && let Some(at) = press
            {
                self.drag = Resize::new(self, laid, *split, at).map(Drag::Split);
            }
        }
        if let Some(row) = laid.bottom {
            let pass = ui.ctx().cumulative_pass_nr();
            ui.ctx()
                .data_mut(|data| data.insert_temp(Id::unique("sue-dock-bottom-row"), (pass, row)));
            let rect = Rect::from_center_size(row.center_top(), vec2(row.width(), 6.0));
            if line(rect, Id::unique("sue-dock-bottom-edge"), false)
                && let Some(at) = press
            {
                let room = row.bottom() - laid.center.top() - BOTTOM_LEAVES;
                self.drag = Some(Drag::Bottom {
                    from: at.y,
                    height: row.height(),
                    most: room.max(BOTTOM_LEAST),
                    original: self.bottom_height,
                });
            }
        }
        if let Some(row) = laid.top {
            let rect = Rect::from_center_size(row.center_bottom(), vec2(row.width(), 6.0));
            if line(rect, Id::unique("sue-dock-top-edge"), false)
                && let Some(at) = press
            {
                let room = row.height() + laid.center.height() - BOTTOM_LEAVES;
                self.drag = Some(Drag::Top {
                    from: at.y,
                    height: row.height(),
                    most: room.clamp(row.height().min(520.0), 520.0),
                    original: self.top_height,
                });
            }
        }
        if self.dragged_panel().is_some() {
            return;
        }
        let Some(drag) = self.drag.take() else { return };
        if locked || cancel || (!down && !release) {
            self.resize_to(&drag, None);
        } else {
            if let Some(point) = pointer {
                self.resize_to(&drag, Some(point));
            }
            if down {
                self.drag = Some(drag);
            }
        }
        ui.ctx().request_repaint();
    }
}
