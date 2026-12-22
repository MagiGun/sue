//! Keep the active palette on screen in a narrow stack. The dropdown
//! lists every member, including the ones that cannot fit.

use super::*;
use crate::ui::{MenuEvent, MenuRequest, MenuState, icon_button};
use crate::{ItemState, MenuItem};

fn range(count: usize, active: usize, width: f32) -> std::ops::Range<usize> {
    // Keep one named tab and a few generously spaced pen targets on
    // a busy bar. Switching tabs must not change the number of slots.
    // Very narrow floating windows still offer a neighbour when it fits.
    let crowded = count > 4 && width < 90.0 + (count - 1) as f32 * 36.0;
    if count <= 1 || !crowded && width >= count as f32 * TAB_STRIP {
        return 0..count;
    }
    let room = (width - TAB_STRIP).max(0.0);
    let icons = (room / TAB_STRIP) as usize;
    let spaced = 1 + ((room - 112.0).max(0.0) / 36.0) as usize;
    let slots = icons.min(spaced.max(2)).clamp(1, count);
    let start = active.saturating_sub(slots / 2).min(count - slots);
    start..start + slots
}

impl<P: DockPanel> DockLayout<P> {
    pub(super) fn tab_window(
        &mut self,
        ui: &mut Ui,
        area: &mut Rect,
        group: &LaidGroup<P>,
        faces: &[TabFace],
        chosen: usize,
        theme: &Theme,
    ) -> std::ops::Range<usize> {
        let visible = range(faces.len(), chosen, area.width());
        if visible.len() == faces.len() {
            return visible;
        }
        let key = ("sue-dock-more", group.holder, group.index);
        let id = Id::unique(key);
        let mut menu: MenuState = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let size = area.width().clamp(0.0, TAB_STRIP);
        let owner = Rect::from_min_max(pos2(area.right() - size, area.top()), area.max);
        area.max.x = owner.left();
        let clicked = Density::Compact.scope(ui, |ui| {
            icon_button(key, Icon::ChevronDown, &tr!("dock-choose-tab"))
                .selected(menu.is_open())
                .quiet()
                .show_at(ui, owner, theme)
                .clicked()
        });
        if clicked {
            if menu.is_open() {
                menu.close();
            } else {
                menu.open();
            }
        }
        if menu.is_open() {
            let items: Vec<_> = group
                .tabs
                .iter()
                .zip(faces)
                .map(|(tab, face)| {
                    MenuItem::action(face.name.clone(), tab.key()).key(face.keys.clone())
                })
                .collect();
            let state = |command: &str| ItemState::check(command == group.active.key());
            let event = menu.show(
                ui.ctx(),
                &MenuRequest {
                    id,
                    anchor: owner.left_bottom(),
                    owner,
                    items: &items,
                    state: &state,
                    density: Density::Compact,
                },
                theme,
            );
            if let MenuEvent::Picked(command) = event
                && let Some(panel) = group.tabs.iter().find(|tab| tab.key() == command)
            {
                self.choose(*panel);
            }
        }
        ui.data_mut(|data| data.insert_temp(id, menu));
        visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crowded_laptop_palette_leaves_room_for_names_and_pen_targets() {
        assert_eq!(range(6, 0, 258.0), 0..4);
        assert_eq!(range(6, 5, 258.0), 2..6);
        assert_eq!(range(6, 0, 314.0), 0..6);
        assert_eq!(range(5, 0, 260.0), 0..5);
        assert_eq!(range(6, 0, 118.0), 0..2);
    }

    #[test]
    fn narrow_dock_tabs_always_include_the_selected_palette() {
        for width in [16.0, 65.0, 80.0, 250.0, 1440.0] {
            for active in 0..21 {
                let shown = range(21, active, width);
                assert!(shown.contains(&active));
                assert!(shown.end <= 21);
                let cells = shown.len() + usize::from(shown.len() != 21);
                assert!(cells as f32 * TAB_STRIP <= width.max(2.0 * TAB_STRIP));
            }
        }
    }
}
