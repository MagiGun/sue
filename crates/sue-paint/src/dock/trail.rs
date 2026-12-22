//! The undo list for palette placement is independent of the picture
//! and of named workspaces. Capture settled positions, so dragging a
//! divider across many frames only ever contributes one step.

use std::collections::VecDeque;

use super::{Dock, Panels, SuePaint};
use crate::bar_items::{Bar, QuickAccess};

const LIMIT: usize = 32;

struct Layout {
    dock: Dock,
    switches: Panels,
    strip_as_tab: bool,
}

/// The rest of the saved workspace. Changes to the bar should reach disk
/// but never make Undo Palette Layout change the artist's shortcuts.
struct Controls {
    style: &'static str,
    bar: Bar,
    quick: QuickAccess,
    menus_hidden: bool,
}

#[derive(Default)]
pub(crate) struct Trail {
    current: Option<Layout>,
    back: VecDeque<Layout>,
    forward: Vec<Layout>,
    controls: Option<Controls>,
    restored: bool,
    /// On enabling layout saving, compare the settled arrangement to disk.
    pending_save: bool,
}

impl Trail {
    pub(crate) fn request_save_when_enabled(&mut self) {
        self.pending_save = true;
    }
}

impl SuePaint {
    /// Compare the actual data first. Formatting a complete workspace
    /// (including every command and Quick Access entry) on each pen
    /// packet makes the cost of drawing depend on the toolbar's size.
    pub(crate) fn observe_layout(&mut self, released: bool) -> bool {
        let (switches, dock) = self
            .hidden_all
            .as_ref()
            .map_or((&self.panels, &self.dock), |(panels, dock)| (panels, dock));
        let trail = &mut self.dock_trail;
        if trail
            .controls
            .as_ref()
            .is_some_and(|c| c.style != self.layout_style)
        {
            *trail = Trail::default();
        }
        let controls_changed = trail.controls.as_ref().is_none_or(|c| {
            c.bar != self.bar || c.quick != self.quick_access || c.menus_hidden != self.menus_hidden
        });
        if controls_changed {
            trail.controls = Some(Controls {
                style: self.layout_style,
                bar: self.bar.clone(),
                quick: self.quick_access.clone(),
                menus_hidden: self.menus_hidden,
            });
        }
        let restored = std::mem::take(&mut trail.restored);
        let pending_save = std::mem::take(&mut trail.pending_save);
        if trail.current.as_ref().is_some_and(|previous| {
            previous.switches == *switches
                && previous.strip_as_tab == self.strip_as_tab
                && previous.dock == *dock
        }) {
            return controls_changed || restored || pending_save;
        }
        let next = Layout {
            dock: dock.clone(),
            switches: *switches,
            strip_as_tab: self.strip_as_tab,
        };
        if let Some(previous) = trail.current.replace(next)
            && !restored
            && (previous.switches != *switches
                || previous.strip_as_tab != self.strip_as_tab
                || !previous.dock.same_arrangement(dock, released))
        {
            if trail.back.len() == LIMIT {
                trail.back.pop_front();
            }
            trail.back.push_back(previous);
            trail.forward.clear();
        }
        true
    }

    pub(crate) fn can_step_layout(&self, redo: bool) -> bool {
        let trail = &self.dock_trail;
        self.hidden_all.is_none()
            && !self.dock.dragging()
            && if redo {
                !trail.forward.is_empty()
            } else {
                !trail.back.is_empty()
            }
    }

    pub(crate) fn step_layout(&mut self, redo: bool) {
        if !self.can_step_layout(redo) {
            return;
        }
        let trail = &mut self.dock_trail;
        let (Some(placement), Some(current)) = (
            if redo {
                trail.forward.pop()
            } else {
                trail.back.pop_back()
            },
            trail.current.take(),
        ) else {
            return;
        };
        if redo {
            trail.back.push_back(current);
        } else {
            trail.forward.push(current);
        }
        self.dock.restore_arrangement(placement.dock.clone());
        self.panels = placement.switches;
        self.panels_seen = self.panels;
        self.strip_as_tab = placement.strip_as_tab;
        trail.current = Some(placement);
        trail.restored = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::Palette;
    use egui::{Rect, pos2, vec2};

    #[test]
    fn palette_steps_ignore_tabs_and_menus_and_keep_lock_and_bar() {
        let mut paint = SuePaint::default();
        assert!(paint.observe_layout(false));
        assert!(!paint.observe_layout(false));
        let panel = Palette::History;
        paint.dock.choose(panel);
        paint.dock.menu = Some(panel);
        assert!(paint.observe_layout(true));
        assert!(!paint.can_step_layout(false));
        let before = paint.dock.find(panel).unwrap();
        paint.dock.float(panel, pos2(450., 250.));
        assert!(paint.observe_layout(true));
        assert!(paint.can_step_layout(false));
        paint.dock.locked = true;
        paint.bar.items.clear();
        paint.quick_access.sets.clear();
        paint.menus_hidden = true;
        assert!(paint.observe_layout(false));
        paint.step_layout(false);
        assert_eq!(paint.dock.find(panel), Some(before));
        assert!(paint.dock.locked);
        assert!(paint.dock.menu.is_none());
        assert!(paint.bar.items.is_empty() && paint.quick_access.sets.is_empty());
        assert!(paint.menus_hidden && !paint.can_step_layout(false));
        assert!(paint.observe_layout(false));
        assert!(!paint.observe_layout(false));
        paint.step_layout(true);
        assert!(paint.dock.find(panel).is_none());
        assert!(paint.dock.locked);
        paint.observe_layout(false);
        // A window shrinking with the viewport is not a user adjustment.
        let rect = Rect::from_min_size(pos2(450., 250.), vec2(250., 250.));
        paint.dock.set_floating_rect(panel, rect);
        paint.observe_layout(false);
        assert_eq!(paint.dock_trail.back.len(), 1);
        paint
            .dock
            .set_floating_rect(panel, rect.translate(vec2(100., 100.)));
        paint.observe_layout(true);
        assert_eq!(paint.dock_trail.back.len(), 2);
        paint.step_layout(false);
        assert_eq!(paint.dock.floating[0].1, rect);
        paint.observe_layout(false);
        paint.close_palette(Palette::Layer);
        paint.observe_layout(true);
        assert!(!paint.can_step_layout(true));
        paint.step_layout(false);
        assert!(paint.panels.layer);
    }

    #[test]
    fn dock_steps_are_bounded_and_switching_layout_clears_them() {
        let mut paint = SuePaint::default();
        paint.observe_layout(false);
        for n in 0..(LIMIT + 5) {
            paint
                .dock
                .set_column_width(crate::dock::Side::Right, 0, 300. + n as f32);
            paint.observe_layout(true);
        }
        assert_eq!(paint.dock_trail.back.len(), LIMIT);
        paint.use_preset("window.workspace.preset.comics");
        paint.observe_layout(false);
        assert!(!paint.can_step_layout(false) && !paint.can_step_layout(true));
        assert!(paint.workspace_trail.can_return());
    }

    #[test]
    #[ignore = "diagnostic, timing depends on build and hardware"]
    fn idle_workspace_cost() {
        use std::hint::black_box;
        use sue_core::clock::Instant;
        let mut paint = SuePaint::default();
        paint.observe_layout(false);
        const N: u128 = 2_000;
        let began = Instant::now();
        for _ in 0..N {
            black_box(black_box(&paint).workspace_now(""));
        }
        let before = began.elapsed().as_nanos();
        let began = Instant::now();
        for _ in 0..N {
            assert!(!black_box(&mut paint).observe_layout(false));
        }
        eprintln!(
            "Workspace idle ns/frame, text {} compare {}",
            before / N,
            began.elapsed().as_nanos() / N
        );
    }
}
