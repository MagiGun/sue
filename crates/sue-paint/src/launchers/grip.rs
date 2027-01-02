//! Classic's floating Selection Launcher. Park it in viewport points so
//! moving, transforming or zooming the selection leaves the tools at hand.
//! Touch layouts already reserve their own action strip outside the canvas.

use super::{Slot, bar_rect, controls, frame};
use crate::studio::Doc;
use egui::{
    CursorIcon, Event, Id, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Ui, Vec2, vec2,
};
use sue_wm::Theme;
use sue_wm::ui::{Radius, ScrollView, Space, Tip};

#[derive(Debug, Default)]
pub(crate) struct Placement {
    /// Top left relative to the canvas viewport, or follow the selection.
    parked: Option<Vec2>,
    /// Only releasing the grip commits a new position.
    drag: Option<Drag>,
}

#[derive(Debug)]
struct Drag {
    press: Pos2,
    origin: Pos2,
    moved: bool,
}

/// Keep the complete bar in the canvas, including the grip. A temporary
/// reduction in room must not overwrite the position chosen on a wide view.
fn fit(room: Rect, at: Pos2, size: Vec2) -> Rect {
    let size = size.min(room.size());
    // Subtracting a fractional width can put the maximum a fraction
    // of a screen point below the minimum when the row fills the view.
    Rect::from_min_size(at.clamp(room.min, (room.max - size).max(room.min)), size)
}

impl Placement {
    /// A parked bar only needs the expensive selection bounds again
    /// when the user might be returning to automatic positioning.
    pub(super) fn needs_bounds(&self, ui: &Ui) -> bool {
        self.parked.is_none()
            || ui.input(|i| {
                i.key_pressed(Key::Escape)
                    || i.pointer.button_double_clicked(PointerButton::Primary)
            })
    }

    pub(crate) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    fn position(&self, room: Rect, natural: Rect) -> Rect {
        let at = self.parked.map_or(natural.min, |offset| room.min + offset);
        fit(room, at, natural.size())
    }

    fn place(&mut self, ui: &Ui, id: Id, room: Rect, natural: Rect, threshold: f32) -> Rect {
        let current = self.position(room, natural);
        // Egui resolves a press against the last pass. Read it first so
        // the grip, buttons and canvas exclusion zone move in the same pass.
        let Some(response) = ui.ctx().read_response(id) else {
            self.drag = None;
            return current;
        };
        let (press, pointer, released, cancelled) = ui.input(|i| {
            let released = i.pointer.primary_released();
            let cancelled = !i.focused
                || i.events.iter().any(|event| {
                    matches!(
                        event,
                        Event::WindowFocused(false)
                            | Event::Touch {
                                phase: egui::TouchPhase::Cancel,
                                ..
                            }
                    ) || (!released && matches!(event, Event::PointerGone))
                });
            (
                i.pointer
                    .primary_pressed()
                    .then(|| i.pointer.press_origin())
                    .flatten(),
                i.pointer.interact_pos(),
                released,
                cancelled,
            )
        });
        let held = response.is_pointer_button_down_on();
        if cancelled {
            self.drag = None;
            return current;
        }
        if held && let Some(press) = press.filter(|p| response.rect.contains(*p)) {
            self.drag = Some(Drag {
                press,
                origin: current.min,
                moved: false,
            });
        }
        // Escape clears egui's drag capture before widgets run. Our
        // press still identifies the grip even after the pointer moved.
        if response.double_clicked_by(PointerButton::Primary)
            || (self.drag.is_some()
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)))
        {
            *self = Self::default();
            return fit(room, natural.min, natural.size());
        }
        if let Some(mut drag) = self.drag.take()
            && (held || released)
            && let Some(pointer) = pointer
        {
            let delta = pointer - drag.press;
            drag.moved |= delta.length() >= threshold;
            let preview = if drag.moved {
                fit(room, drag.origin + delta, natural.size())
            } else {
                current
            };
            if !released {
                self.drag = Some(drag);
            } else if drag.moved {
                self.parked = Some(preview.min - room.min);
            }
            return preview;
        }
        current
    }
}

/// A short mark on a full-width hit strip, clear of every command.
fn handle(ui: &Ui, id: Id, strip: Rect, theme: &Theme) {
    let response = ui.interact(strip, id, Sense::click_and_drag());
    let held = response.is_pointer_button_down_on();
    let hot = held || response.hovered();
    if hot {
        ui.ctx().set_cursor_icon(if held {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });
    }
    let width = theme.space(Space::P48).min(strip.width() * 0.75);
    let mark = Rect::from_center_size(strip.center(), vec2(width, theme.space(Space::P2)));
    let color = if hot {
        theme.text
    } else {
        theme.border_strong_on(theme.surface(2))
    };
    ui.painter()
        .rect_filled(mark, theme.radius(Radius::Xs), color);
    let label = tr!("selection-launcher-grip");
    let help = tr!("selection-launcher-grip-reset");
    let tip = Tip::new(&label).help(&help);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, tip.spoken()));
    sue_wm::ui::tooltip(response, &tip, theme);
}

pub(super) fn show(
    ui: &mut Ui,
    viewport: Rect,
    corners: &[Pos2],
    slots: &[Slot],
    theme: &Theme,
    doc: &mut Doc,
) -> (Option<String>, Rect) {
    let (mut natural, side, line) = bar_rect(viewport, corners, slots, ui, theme);
    let inset = theme.space(Space::P4);
    let room = viewport.shrink(inset);
    let height = theme.space(Space::P12);
    natural.max.y += height;
    if room.width() < side + inset || room.height() < natural.height() {
        doc.selection_bar.cancel_drag();
        return (None, Rect::NOTHING);
    }
    let id = Id::unique(("sue-paint-selection-grip", doc.picture, doc.window));
    let bar = doc.selection_bar.place(ui, id, room, natural, inset);
    frame(ui, bar, theme);
    let mut row = bar;
    row.max.y -= height;
    let mut strip = bar;
    strip.min.y = row.bottom();
    handle(ui, id, strip, theme);
    let clicked = if natural.width() > room.width() {
        // A narrow split view or a long customized set still has access
        // to Settings. Scroll only the buttons, never the grip.
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id.with("row")).max_rect(row));
        child.shrink_clip_rect(row);
        ScrollView::horizontal(id)
            .on(theme.surface(2))
            .show(&mut child, theme, |ui| {
                let full =
                    Rect::from_min_size(ui.min_rect().min, vec2(natural.width(), row.height()));
                ui.expand_to_include_rect(full);
                controls(ui, full, side, line, slots, theme)
            })
            .inner
    } else {
        controls(ui, row, side, line, slots, theme)
    };
    (clicked, bar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::select::{Op, Selection};
    use egui::pos2;
    use sue_core::EntityId;

    #[test]
    fn the_grip_stays_inside_each_view_without_losing_a_parked_position() {
        let room = Rect::from_min_size(pos2(100., 80.), vec2(800., 600.));
        let bar = Rect::from_min_size(pos2(320., 280.), vec2(390., 44.));
        let mut anchor = Placement::default();
        assert_eq!(anchor.position(room, bar), bar);
        for corner in [pos2(-500., -500.), pos2(2000., 2000.)] {
            assert!(room.contains_rect(fit(room, corner, bar.size())));
        }
        anchor.parked = Some(vec2(380., 520.));
        let placed = anchor.position(room, bar);
        assert_eq!(placed.min, pos2(480., 600.));
        let moved = bar.translate(vec2(-100., 200.));
        assert_eq!(anchor.position(room, moved), placed);
        let shift = vec2(25., -10.);
        assert_eq!(
            anchor.position(room.translate(shift), moved),
            placed.translate(shift)
        );
        let narrow = Rect::from_min_size(room.min, vec2(200., 120.));
        let reduced = anchor.position(narrow, moved);
        assert_eq!(reduced.width(), narrow.width());
        assert_eq!(reduced.bottom(), narrow.bottom());
        assert_eq!(anchor.position(room, moved), placed);
    }

    #[test]
    fn only_a_new_selection_or_deselect_forgets_the_position() {
        let shape = |mask: [u8; 4]| Selection::from_mask(2, 2, mask).unwrap();
        let mut doc = Doc::new(EntityId::new());
        doc.combine_selection(&shape([255, 0, 0, 0]), Op::Replace);
        let parked = Some(vec2(90., 120.));
        doc.selection_bar.parked = parked;
        assert!(Doc::new(doc.picture).selection_bar.parked.is_none());
        doc.combine_selection(&shape([0, 0, 255, 255]), Op::Add);
        assert_eq!(doc.selection_bar.parked, parked);
        doc.combine_selection(&shape([255, 0, 0, 0]), Op::Subtract);
        assert_eq!(doc.selection_bar.parked, parked);
        doc.set_selection(Some(Selection::all(2, 2)));
        assert_eq!(doc.selection_bar.parked, parked);
        doc.combine_selection(&shape([255; 4]), Op::Replace);
        assert!(doc.selection_bar.parked.is_none());
        assert_eq!(doc.selection, doc.last_selection);
        doc.selection_bar.parked = parked;
        doc.combine_selection(&shape([0; 4]), Op::Intersect);
        assert!(doc.selection.is_none());
        assert!(doc.selection_bar.parked.is_none());
    }
}
