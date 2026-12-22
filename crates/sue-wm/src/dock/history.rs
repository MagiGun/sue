//! Which parts of a saved dock count as arranging the workspace.
//! Selecting a tab and opening an icon both change what is on screen.
//! Neither should consume a user's next Undo Palette Layout.

use super::{Column, DockLayout, DockPanel, Group};

fn same_groups<P: Eq>(a: &[Group<P>], b: &[Group<P>]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.tabs == b.tabs && a.weight == b.weight)
}

fn same_columns<P: Eq>(a: &[Column<P>], b: &[Column<P>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.width == b.width
                && a.manual_width == b.manual_width
                && a.manual_heights == b.manual_heights
                && same_groups(&a.groups, &b.groups)
        })
}

impl<P: DockPanel> DockLayout<P> {
    /// Compare the places of the panels and all their docked sizes.
    /// A floating window can settle to a new rectangle without any
    /// gesture (for instance, on a screen resize). Callers decide when
    /// its position or size should count as a user edit.
    #[must_use]
    pub fn same_arrangement(&self, other: &Self, include_rects: bool) -> bool {
        let windows = |a: &[(P, egui::Rect)], b: &[(P, egui::Rect)]| {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((p, r), (q, s))| p == q && (!include_rects || r == s))
        };
        self.folded == other.folded
            && self.hidden == other.hidden
            && self.row_folded == other.row_folded
            && self.row_hidden == other.row_hidden
            && self.left_pins == other.left_pins
            && self.icon_joined == other.icon_joined
            && self.iconized == other.iconized
            && self.closed == other.closed
            && self.bottom_height == other.bottom_height
            && self.top_height == other.top_height
            && same_groups(&self.top, &other.top)
            && same_groups(&self.bottom, &other.bottom)
            && same_groups(&self.float_tabs, &other.float_tabs)
            && windows(&self.windows, &other.windows)
            && windows(&self.floating, &other.floating)
            && same_columns(&self.left, &other.left)
            && same_columns(&self.right, &other.right)
    }

    /// Restore a settled arrangement while keeping today's drag lock.
    /// Menu and pointer state are transient, including in a layout
    /// captured from a palette menu.
    pub fn restore_arrangement(&mut self, mut saved: Self) {
        saved.locked = self.locked;
        saved.popped = None;
        saved.menu = None;
        saved.drag = None;
        *self = saved;
    }
}
