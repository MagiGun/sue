//! The grid becomes a filmstrip on a short screen. A two-row toolbar
//! keeps the same eight actions even at 320 points across.

use egui::{Rect, Vec2, pos2, vec2};
use sue_wm::ui::{Density, Space, TextRole};

pub(super) struct Layout {
    stage: Rect,
    pub(super) bar: Rect,
    pub(super) columns: usize,
    pub(super) status: Option<Rect>,
    gap: f32,
}

impl Layout {
    pub(super) fn new(mut room: Rect, unit: f32, status: bool) -> Self {
        let gap = if room.width() < 400. || room.height() < 220. {
            Space::P4.pt()
        } else {
            Space::P8.pt()
        };
        let status = (status || room.height() > 275.).then(|| {
            let height = TextRole::Caption.line_height() + Space::P4.pt();
            let rect = Rect::from_min_size(room.min, vec2(room.width(), height));
            room.min.y += rect.height() + gap;
            rect
        });
        let right = room.width() >= 10. * unit && room.height() < 225.;
        let columns = if right {
            if room.height() >= 4. * unit { 2 } else { 4 }
        } else if room.width() < 8. * unit {
            4
        } else {
            8
        };
        let rows = 8 / columns;
        let bar = if right {
            let width = columns as f32 * unit;
            let bar = Rect::from_min_max(pos2(room.right() - width, room.top()), room.max);
            room.max.x = bar.left() - gap;
            bar
        } else {
            let height = (rows as f32 * unit).min(room.height().max(0.) * 0.55);
            let bar = Rect::from_min_max(pos2(room.left(), room.bottom() - height), room.max);
            room.max.y = bar.top() - gap;
            bar
        };
        Self {
            stage: room,
            bar,
            columns,
            status,
            gap,
        }
    }

    pub(super) fn button(&self, index: usize) -> Rect {
        // On desktop the two magnifiers are compact. Give the saved
        // space to the named controls so translations need less clipping.
        if self.named() {
            let zoom = self.bar.height().max(Density::Touch.min_hit());
            let width = (self.bar.width() - zoom * 2.) / 6.;
            let compact = matches!(index, 2 | 3);
            let before = index.saturating_sub(2).min(2);
            let x = (index - before) as f32 * width + before as f32 * zoom;
            let w = if compact { zoom } else { width };
            return Rect::from_min_size(self.bar.min + Vec2::X * x, vec2(w, self.bar.height()));
        }
        let rows = 8 / self.columns;
        let max_side = Density::Touch.icon_button() + Space::P24.pt();
        let cell =
            (self.bar.size() / vec2(self.columns as f32, rows as f32)).min(Vec2::splat(max_side));
        let start = self.bar.center() - cell * vec2(self.columns as f32, rows as f32) * 0.5;
        let offset = vec2((index % self.columns) as f32, (index / self.columns) as f32);
        Rect::from_min_size(start + cell * offset, cell)
    }

    pub(super) fn named(&self) -> bool {
        self.columns == 8 && self.bar.width() >= 700.
    }

    pub(super) fn pane(&self, index: usize, expanded: bool) -> Rect {
        if expanded {
            return self.stage;
        }
        let columns = if self.stage.width() > self.stage.height() * 2.45 {
            4
        } else {
            2
        };
        let rows = 4 / columns;
        let step = (self.stage.size() + Vec2::splat(self.gap)) / vec2(columns as f32, rows as f32);
        let offset = vec2((index % columns) as f32, (index / columns) as f32);
        Rect::from_min_size(self.stage.min + step * offset, step - Vec2::splat(self.gap))
    }
}

pub(super) fn image(area: Rect, [w, h]: [u32; 2]) -> Rect {
    let size = vec2(w.max(1) as f32, h.max(1) as f32);
    let scale = (area.width() / size.x).min(area.height() / size.y).max(0.);
    Rect::from_center_size(area.center(), size * scale)
}
