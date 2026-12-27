//! Geometry of the cel strip. A drawing's role stays at its first frame.
//! A run too tight for pictures can use the space below the role for
//! alternate captions. The row's pointer targets still follow the ruler.

use egui::{
    Color32, FontId, Painter, Rect, Vec2, pos2,
    text::{LayoutJob, TextWrapping},
};
use sue_core::Entity;

use crate::anim::cels::drawing::Role;

pub(super) fn marked_name(entity: &Entity) -> String {
    let Some(role) = Role::of(entity) else {
        return entity.name().to_owned();
    };
    let label = match role {
        Role::Key => tr!("cel-mark-key"),
        Role::Breakdown => tr!("cel-mark-breakdown"),
        Role::Between => tr!("cel-mark-between"),
    };
    tr!("cel-marked-name", name = entity.name(), role = label)
}

/// One pass from left to right, reserving only the ink already drawn.
pub(super) struct Strip {
    area: Rect,
    row: f32,
    gap: f32,
    right: [f32; 2],
}

impl Strip {
    pub(super) fn new(area: Rect, row: f32, gap: f32) -> Self {
        Self {
            area,
            row,
            gap,
            right: [area.left(); 2],
        }
    }

    pub(super) fn baseline(&self) -> f32 {
        self.area.top() + self.row - self.gap * 2.
    }

    fn compact(&self, width: f32) -> bool {
        width < self.gap * 10.
    }

    /// Borrow at most half of a compact neighbor on either side.
    /// A hold wide enough for a picture always keeps its whole column.
    pub(super) fn slot(&self, span: Rect, before: f32, after: f32) -> Rect {
        let mut slot = span;
        if self.compact(span.width()) {
            let borrow = |width: f32| {
                if self.compact(width) { width * 0.5 } else { 0. }
            };
            slot.min.x -= borrow(before);
            slot.max.x += borrow(after);
        }
        slot.intersect(self.area)
    }

    /// Never move a number away from its own drawing just to fit another.
    fn place(&mut self, span: Rect, slot: Rect, size: Vec2) -> Option<Rect> {
        let tight = self.compact(span.width());
        let middle = span.intersect(self.area).center().x;
        let bottom = self.area.top() + self.row;
        let inset = self.gap * 0.5;
        let min = slot.left() + inset;
        let max = slot.right() - inset - size.x;
        let ideal = if span.width() < self.row * 2. {
            middle - size.x * 0.5
        } else {
            min + self.gap
        };
        for lane in 0..=usize::from(tight) {
            let left = min.max(self.right[lane] + inset);
            if left > max {
                continue;
            }
            let x = ideal.clamp(left, max);
            if tight && (x + size.x * 0.5 - middle).abs() > span.width() / 3. {
                continue;
            }
            let y = if lane == 0 {
                let ceiling = self.baseline() - self.gap * 2.;
                (self.area.top() + ceiling - size.y) * 0.5
            } else {
                if bottom + size.y > self.area.bottom() {
                    continue;
                }
                bottom
            };
            let rect = Rect::from_min_size(pos2(x, y), size);
            self.right[lane] = rect.right() + inset;
            return Some(rect);
        }
        None
    }

    pub(super) fn label(
        &mut self,
        painter: &Painter,
        span: Rect,
        slot: Rect,
        name: &str,
        font: FontId,
        ink: Color32,
    ) {
        if !slot.is_positive() || name.is_empty() {
            return;
        }
        let width = slot.width() - self.gap;
        let allow_ellipsis = width >= font.size * 1.5 && !name.chars().all(char::is_numeric);
        let mut job = LayoutJob::simple_singleline(name.to_owned(), font, ink);
        job.wrap = TextWrapping::truncate_at_width(width.max(0.));
        let galley = painter.layout_job(job);
        // A partial number can describe a different drawing. Reserve
        // ellipses for names with enough space for a meaningful prefix.
        if galley.elided && !allow_ellipsis {
            return;
        }
        if let Some(rect) = self.place(span, slot, galley.size()) {
            let mut clip = slot;
            if rect.top() < self.baseline() {
                clip.max.y = self.baseline() - self.gap * 2.;
            }
            painter.with_clip_rect(clip).galley(rect.min, galley, ink);
        }
    }

    pub(super) fn thumbnail(&self, span: Rect, aspect: f32) -> Option<Rect> {
        if self.compact(span.width()) {
            return None;
        }
        let height = self.area.height() - self.row - self.gap * 4.;
        let width = (span.width() - self.gap * 2.).min(height * aspect);
        let fitted_height = height.min(width / aspect);
        if width.min(fitted_height) < self.gap * 4. {
            return None;
        }
        let start = pos2(
            span.left() + self.gap,
            self.area.top() + self.row + self.gap,
        );
        Some(Rect::from_min_size(start, egui::vec2(width, fitted_height)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    fn cell(x: f32, width: f32, height: f32) -> Rect {
        Rect::from_min_size(pos2(x, 0.), vec2(width, height))
    }

    #[test]
    fn short_pairs_keep_two_digit_names_clear_of_marks_and_the_next_hold() {
        // Five drawings on ones, followed by a drawing on twos.
        let step = 11.8;
        let mut strip = Strip::new(cell(0., step * 7., 60.), 24., 2.);
        let mut labels: Vec<Rect> = Vec::new();
        for index in 0..5 {
            let span = cell(index as f32 * step, step, 60.);
            let before = if index == 0 { 0. } else { step };
            let after = if index == 4 { step * 2. } else { step };
            let slot = strip.slot(span, before, after);
            let text = strip.place(span, slot, vec2(15., 15.)).expect("two digits");
            assert!(span.contains(text.center()));
            assert!(text.right() <= 5. * step);
            assert!(text.bottom() <= strip.baseline() - 4. || text.top() >= strip.baseline() + 4.);
            assert!(labels.iter().all(|previous| !text.intersects(*previous)));
            assert!(strip.thumbnail(span, 4. / 3.).is_none());
            labels.push(text);
        }
        let hold = cell(5. * step, 2. * step, 60.);
        let thumb = strip.thumbnail(hold, 4. / 3.).unwrap();
        let slot = strip.slot(hold, step, 0.);
        let text = strip.place(hold, slot, vec2(15., 15.)).unwrap();
        assert!(hold.contains_rect(thumb) && hold.contains_rect(text));
        assert!(
            labels
                .iter()
                .all(|other| !other.intersects(text) && !other.intersects(thumb))
        );
    }

    #[test]
    fn no_hidden_picture_lane_or_minimum_width_overflow_at_small_zoom() {
        let area = cell(0., 160., 24.);
        let mut strip = Strip::new(area, 24., 2.);
        let dense = cell(48., 4., 24.);
        let slot = strip.slot(dense, 4., 4.);
        assert!(strip.place(dense, slot, vec2(15., 15.)).is_none());
        assert!(strip.thumbnail(dense, 1.).is_none());
        let first = cell(60., 12., 24.);
        let second = cell(72., 12., 24.);
        let slot = strip.slot(first, 12., 12.);
        assert!(strip.place(first, slot, vec2(15., 15.)).is_some());
        let slot = strip.slot(second, 12., 12.);
        assert!(strip.place(second, slot, vec2(15., 15.)).is_none());
        assert!(strip.thumbnail(area, 1.).is_none());
    }

    #[test]
    fn named_hold_scrolled_from_the_left_can_still_show_its_caption() {
        let area = cell(40., 180., 60.);
        let mut strip = Strip::new(area, 24., 2.);
        let span = cell(-300., 450., 60.);
        let slot = strip.slot(span, 0., 12.);
        let label = strip.place(span, slot, vec2(89., 16.)).unwrap();
        assert!(area.contains_rect(label) && span.contains_rect(label));
        assert!(label.left() <= area.left() + 4.);
        assert!(strip.thumbnail(cell(0., 60., 60.), 0.01).is_none());
        assert!(strip.thumbnail(cell(0., 60., 60.), 12.).is_none());
    }
}
