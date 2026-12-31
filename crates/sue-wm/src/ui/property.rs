//! The property grid: the one row layout of every palette's settings.
//!
//! A row is [`Density::row`] high (24 in a palette) with
//! [`Density::gap`] (2) between rows, and four columns:
//!
//! ```text
//! | label (96) | control (the rest) | value (64) | icon (24, optional) |
//! ```
//!
//! The label is Body in `muted`, its capitals centered on the row like
//! the value's, so both share a baseline. The control and the value are
//! 8 apart. A [`Slider`] shown at [`PropertyRow::field`] is one value
//! bar over both columns, its number at the right end where the value
//! column's numbers stand.
//! A grid with an icon column keeps it on every row (empty where a row
//! has no icon), so the value boxes of a palette line up.
//!
//! ```ignore
//! let grid = property_grid();
//! grid.show(ui, |ui| {
//!     grid.slider(ui, theme, "Opacity", slider("opacity", &mut value, 0.0..=100.0));
//!     let row = grid.row(ui, theme, "Mode");
//!     dropdown("mode", &mut chosen, &modes).show_at(ui, row.field(), theme);
//! });
//! ```

use egui::{Color32, Painter, Rect, Response, Sense, Ui, pos2, vec2};

use super::{Density, Slider, Space, TextRole};
use crate::Theme;

/// The width of a grid's label column unless it says otherwise.
pub const PROPERTY_LABEL_WIDTH: f32 = 96.0;

/// The grid of a palette's setting rows. Made by [`property_grid`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropertyGrid {
    label_width: f32,
    icon_column: bool,
}

/// A grid with a label column of [`PROPERTY_LABEL_WIDTH`] and no icon
/// column.
#[must_use]
pub fn property_grid() -> PropertyGrid {
    PropertyGrid {
        label_width: PROPERTY_LABEL_WIDTH,
        icon_column: false,
    }
}

/// Where the parts of one row lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropertyRow {
    /// The whole row.
    pub rect: Rect,
    /// The label column (empty width when the grid has no labels).
    pub label: Rect,
    /// The control column: from after the label to before the value.
    pub control: Rect,
    /// The value column, [`Density::number_box`] wide.
    pub value: Rect,
    /// The icon column, a square at the row's end, when the grid has one.
    pub icon: Option<Rect>,
}

impl PropertyRow {
    /// The control and the value columns together: where a slider's
    /// value bar, a dropdown or any control as wide as the row's
    /// controls goes.
    #[must_use]
    pub fn field(&self) -> Rect {
        Rect::from_min_max(self.control.min, self.value.max)
    }
}

impl PropertyGrid {
    /// Makes the label column `width` wide.
    #[must_use]
    pub fn label_width(mut self, width: f32) -> Self {
        self.label_width = width.max(0.0);
        self
    }

    /// Keeps a square icon column at the end of every row.
    #[must_use]
    pub fn icon_column(mut self, on: bool) -> Self {
        self.icon_column = on;
        self
    }

    /// Draws the rows `add` adds at Compact density, [`Density::gap`]
    /// apart.
    pub fn show<R>(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        Density::Compact.scope(ui, |ui| {
            ui.spacing_mut().item_spacing.y = Density::of(ui).gap();
            add(ui)
        })
    }

    /// The columns of a row filling `rect` at `density`. A palette too
    /// narrow for the label column gives it up to two fifths of its
    /// width.
    #[must_use]
    pub fn cells(&self, rect: Rect, density: Density) -> PropertyRow {
        let gap = Space::P8.pt();
        let icon_side = density.icon_button();
        let mut right = rect.right();
        let icon = self.icon_column.then(|| {
            let icon = Rect::from_min_size(
                pos2(right - icon_side, rect.center().y - icon_side / 2.0),
                vec2(icon_side, icon_side),
            );
            right -= icon_side + density.gap();
            icon
        });
        let value_width = density.number_box().min((right - rect.left()).max(0.0));
        let value = Rect::from_min_max(
            pos2(right - value_width, rect.top()),
            pos2(right, rect.bottom()),
        );
        let label_width = self.label_width.min(rect.width() * 0.4).max(0.0);
        let label = Rect::from_min_size(rect.min, vec2(label_width, rect.height()));
        let left = if label_width > 0.0 {
            label.right() + gap
        } else {
            rect.left()
        };
        let control = Rect::from_min_max(
            pos2(left, rect.top()),
            pos2((value.left() - gap).max(left), rect.bottom()),
        );
        PropertyRow {
            rect,
            label,
            control,
            value,
            icon,
        }
    }

    /// Takes one row of the room left in `ui`, writes `label` in its
    /// label column and says where its other columns are. An empty
    /// label writes nothing (a check box then sits in the control
    /// column, in line with the sliders above it).
    pub fn row(&self, ui: &mut Ui, theme: &Theme, label: &str) -> PropertyRow {
        let density = Density::of(ui);
        let width = ui.available_width().max(0.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, density.row()), Sense::hover());
        let row = self.cells(rect, density);
        property_label(ui, theme, row.label, label);
        row
    }

    /// A row of `label` holding `slider`, its value bar over the control
    /// and the value columns. The slider is named `label` for assistive
    /// technology.
    pub fn slider(&self, ui: &mut Ui, theme: &Theme, label: &str, slider: Slider<'_>) -> Response {
        let row = self.row(ui, theme, label);
        slider.name(label).show_at(ui, row.field(), theme)
    }
}

/// Writes a row's `label` in Body `muted` in `rect`, its capitals
/// centered on the rect, cut short with an ellipsis (the whole of it in a
/// tooltip then): the label of a row laid out by hand.
pub fn property_label(ui: &Ui, theme: &Theme, rect: Rect, label: &str) {
    row_label(ui, theme, rect, label, theme.text_muted());
}

/// Writes a row's `label` in `ink` as [`property_label`] does: the one
/// label of every value row, the sliders' included.
pub(super) fn row_label(ui: &Ui, theme: &Theme, rect: Rect, label: &str, ink: Color32) {
    if paint_row_label(ui.painter(), theme, rect, label, ink) {
        let id = ui.make_persistent_id(("sue-property-label", label));
        let _ = ui.interact(rect, id, Sense::hover()).on_hover_text(label);
    }
}

/// Paints a row's `label` in Body, in `ink`, its capitals centered on
/// `rect`; in Caption where only that fits, and cut short with an ellipsis
/// where it is wider still. `true` when it was cut.
pub(super) fn paint_row_label(
    painter: &Painter,
    theme: &Theme,
    rect: Rect,
    label: &str,
    ink: Color32,
) -> bool {
    if label.is_empty() || rect.width() <= 0.0 {
        return false;
    }
    let mut font = theme.text_font(TextRole::Body);
    let mut galley = super::input::line(painter, label, font.clone(), rect.width());
    if galley.elided {
        let small = theme.text_font(TextRole::Caption);
        let smaller = super::input::line(painter, label, small.clone(), rect.width());
        if !smaller.elided {
            (font, galley) = (small, smaller);
        }
    }
    let cut = galley.elided;
    painter.galley(
        pos2(
            super::snap(rect.left()),
            super::cap_centered_top(rect.center().y, font.size),
        ),
        galley,
        ink,
    );
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(grid: PropertyGrid, width: f32) -> PropertyRow {
        grid.cells(
            Rect::from_min_size(pos2(10.0, 20.0), vec2(width, 24.0)),
            Density::Compact,
        )
    }

    #[test]
    fn columns_follow_the_spec() {
        let row = cells(property_grid(), 300.0);
        assert_eq!(row.label.width(), 96.0);
        assert_eq!(row.value.width(), 64.0);
        assert_eq!(row.value.right(), 310.0);
        assert_eq!(row.control.left(), row.label.right() + 8.0);
        assert_eq!(row.control.right(), row.value.left() - 8.0);
        assert!(row.icon.is_none());
        assert_eq!(row.field().width(), 300.0 - 96.0 - 8.0);
    }

    #[test]
    fn an_icon_column_ends_every_row_and_moves_the_value_in() {
        let row = cells(property_grid().icon_column(true), 300.0);
        let icon = row.icon.expect("an icon column");
        assert_eq!(icon.size(), vec2(24.0, 24.0));
        assert_eq!(icon.right(), 310.0);
        assert_eq!(row.value.right(), icon.left() - 2.0);
    }

    #[test]
    fn a_narrow_row_shrinks_its_label_not_its_value() {
        let row = cells(property_grid().label_width(64.0), 120.0);
        assert_eq!(row.label.width(), 48.0);
        assert_eq!(row.value.width(), 64.0);
        assert!(row.control.width() >= 0.0);
    }
}
