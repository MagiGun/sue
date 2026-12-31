//! The History palette: the active steps and a diagram of all versions.

use egui::{Id, Rect, Ui, vec2};
use sue_core::{NodeId, UndoStack};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, ListRow, ScrollView, Tip, button, tooltip};
use sue_wm::{AppletContext, Theme};

use crate::panels::child;
use crate::studio::SuePaint;

mod branches;
mod tips;

pub(crate) use tips::Tips;

/// The route through the current step, including the steps Redo would
/// follow. Applying, undoing and checking out a step all set preferred
/// children along this path. Keep only ids here, even in a long history.
fn route<T>(history: &UndoStack<T>) -> (Vec<NodeId>, bool) {
    let mut path = Vec::with_capacity(history.depth() + 1);
    let mut forked = false;
    let mut step = Some(history.first());
    while let Some(node) = step {
        path.push(node);
        forked |= history.children(node).len() > 1;
        step = history.preferred_child(node);
    }
    (path, forked)
}

impl SuePaint {
    /// The picker is available even when a fork has scrolled out of view.
    /// A straight history keeps the full palette for the steps.
    pub(crate) fn history_tab(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        Density::Compact.scope(ui, |ui| {
            self.history_tab_body(ui, body, cx, theme);
        });
    }

    fn history_tab_body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if !ui.is_rect_visible(body) {
            return;
        }
        self.remember_history_tip(ui, cx);
        let history = &*cx.history;
        let (path, forked) = route(history);
        let picture = self.picture();
        let mut inner = child(ui, body, "layer-history");
        inner.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
        let id = Id::unique(("sue-paint-history-branches", picture));
        let mut picking = forked && inner.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
        let mut opening = false;
        if forked {
            let (label, hint, icon) = if picking {
                (
                    tr!("history-back"),
                    tr!("history-back-hint"),
                    Icon::ChevronLeft,
                )
            } else {
                (
                    tr!("history-branches"),
                    tr!("history-graph-hint"),
                    Icon::PaletteSubTools,
                )
            };
            let size = vec2(
                inner.available_width(),
                Density::of(&inner).control_height(),
            );
            let rect = inner.allocate_space(size).1;
            crate::launchers::note_palette_mark(ui.ctx(), "history.branches", rect.center());
            if button("sue-history-switch", &label)
                .icon(icon)
                .hint(&hint)
                .show_at(&inner, rect, theme)
                .clicked()
            {
                picking = !picking;
                opening = picking;
            }
        }

        let go = if picking {
            branches::show(
                &mut inner,
                theme,
                history,
                &path,
                opening,
                &mut self.history_tips,
            )
        } else {
            let start = picture
                .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
                .map_or_else(|| tr!("picture"), |entity| entity.name().to_owned());
            step_list(&mut inner, theme, history, &path, &start)
        };
        if let Some(node) = go {
            picking = false;
            if node != history.cursor() {
                self.step_open(cx, false);
                cx.typing.flush(cx.history);
                if let Err(error) = cx.history.checkout(cx.world, node) {
                    cx.fail(tr!("undo-failed", error = crate::why(&error)));
                }
            }
        }
        inner.data_mut(|data| data.insert_temp(id, picking));
    }
}

/// A click on any step goes directly to it. The step where paths split
/// stays a normal step, with a branch mark and the number of choices.
fn step_list<T>(
    ui: &mut Ui,
    theme: &Theme,
    history: &UndoStack<T>,
    path: &[NodeId],
    start: &str,
) -> Option<NodeId> {
    let mut go = None;
    let height = ListRow::height(theme, Density::of(ui), false);
    let undone = tr!("history-undone");
    let earlier = tr!("history-earlier");
    ScrollView::vertical("sue-paint-history")
        .on(theme.panel)
        .stick_to_bottom(true)
        .show_rows(ui, theme, height, path.len(), |ui, range| {
            for index in range {
                let node = path[index];
                let label = if node == NodeId::ROOT {
                    start
                } else if node == history.first() {
                    &earlier
                } else {
                    history.label(node).unwrap_or_default()
                };
                let count = history.children(node).len();
                let mut row =
                    ListRow::new(("history", node), label).selected(node == history.cursor());
                let fork;
                if count > 1 {
                    fork = tr!("history-fork", count = count);
                    let icon = if index > history.depth() {
                        Icon::Redo
                    } else {
                        Icon::PaletteSubTools
                    };
                    row = row.icon(icon).note(&fork);
                } else if index > history.depth() {
                    row = row.icon(Icon::Redo).note(&undone);
                }
                let response = row.show(ui, theme).response;
                if response.clicked() {
                    go = Some(node);
                }
                if count > 1 {
                    tooltip(
                        response,
                        &Tip::new(label).help(&tr!("history-fork-hint")),
                        theme,
                    );
                }
            }
        });
    go
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::txn::Batch;

    #[test]
    fn branch_numbers_survive_new_forks_and_follow_each_oldest_child() {
        let mut history = UndoStack::<()>::new();
        let add = |h: &mut UndoStack<()>| h.record(Batch::new("Pen"));
        let first = add(&mut history);
        let original = add(&mut history);
        history.checkout(&mut (), NodeId::ROOT).unwrap();
        let second = add(&mut history);
        history.checkout(&mut (), first).unwrap();
        let third = add(&mut history);
        let tip = add(&mut history);
        let tips = branches::numbered_tips;
        assert_eq!(tips(&history), [original, second, tip]);
        history.undo(&mut ()).unwrap();
        assert_eq!(
            route(&history),
            (vec![NodeId::ROOT, first, third, tip], true)
        );
        history.checkout(&mut (), second).unwrap();
        let extended = add(&mut history);
        assert_eq!(tips(&history), [original, extended, tip]);
        assert_eq!(
            route(&history),
            (vec![NodeId::ROOT, second, extended], true)
        );
        assert_eq!(history.take_since(NodeId::ROOT).len(), 2);
        assert_eq!(tips(&history), [original, tip]);
    }
}
