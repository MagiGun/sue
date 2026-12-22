//! The layer toolbar keeps like operations together. The lead control
//! of each row can grow into a labelled button. In a short or narrow
//! palette leave space for the layer list and move the rest into More.

use egui::{Id, Rect, Ui, pos2, vec2};
use sue_wm::ui::{Density, MenuEvent, MenuRequest, button, icon_button};
use sue_wm::{AppletContext, ItemState, MenuItem, Theme};

use super::{Metrics, SuePaint, WmIcon, palette_button};

const ROWS: [[&str; 7]; 3] = [
    [
        "layer.new",
        "layer.new.vector",
        "layer.new.folder",
        "layer.duplicate",
        "layer.transfer_down",
        "layer.merge_down",
        "layer.delete",
    ],
    [
        "layer.toggle.lock",
        "layer.toggle.lock_alpha",
        "layer.toggle.clip",
        "layer.toggle.reference",
        "layer.toggle.draft",
        "layer.toggle.layer_color",
        "palette.color",
    ],
    [
        "layer.mask.outside",
        "layer.mask.toggle",
        "palette.mask_link",
        "layer.mask.apply",
        "palette.ruler",
        "palette.two_panes",
        "palette.search",
    ],
];
const MORE: &str = "palette.more";
const QUICK: [&str; 13] = [
    "layer.new",
    "layer.new.folder",
    "layer.new.vector",
    "layer.duplicate",
    "layer.merge_down",
    "layer.delete",
    "layer.toggle.lock",
    "layer.toggle.clip",
    "layer.mask.outside",
    "layer.toggle.lock_alpha",
    "palette.search",
    "palette.color",
    "palette.ruler",
];

#[derive(Clone, Copy)]
struct Slot {
    command: &'static str,
    rect: Rect,
    lead: Option<usize>,
    divider: bool,
}

struct Bar {
    slots: Vec<Slot>,
    bottom: f32,
}

impl Bar {
    fn new(area: Rect, side: f32, gap: f32, title: f32, row: f32) -> Self {
        let slots = Vec::with_capacity(21);
        let mut bar = Self {
            slots,
            bottom: area.top(),
        };
        let across = (((area.width() + gap) / (side + gap)).floor() as usize).max(1);
        let full = across >= 7 && area.height() >= (side + gap) * 3. + row;
        let lines = if full {
            3
        } else if area.height() >= 2. * (side + gap) + row {
            2
        } else {
            1
        };
        let columns = if full { 7 } else { across.min(7) };
        let available = area.width() - (columns - 1) as f32 * gap;
        let extra = if columns == 7 && available >= side * 6. + title + 2. * gap {
            2. * gap
        } else {
            0.
        };
        let labeled = full && extra > 0.;
        let lead = if labeled { title } else { 0. };
        let others = if labeled { 6 } else { columns };
        let width = ((available - lead - extra) / others as f32).max(0.);
        let height = if area.height() >= (side + 2. * gap) * lines as f32 + row {
            side + gap
        } else {
            side
        };
        for (line, group) in ROWS.iter().enumerate().take(lines) {
            let mut x = area.left();
            let y = area.top() + line as f32 * (height + gap);
            let split = [3, 3, 4][line];
            for (column, &action) in group.iter().enumerate().take(columns) {
                let idx = line * columns + column;
                let command = if full {
                    action
                } else if idx + 1 == lines * columns {
                    MORE
                } else {
                    QUICK[idx]
                };
                let divider = column == split && extra > 0.;
                if divider {
                    x += extra;
                }
                let first = labeled && column == 0;
                let w = if first { lead } else { width };
                let rect = Rect::from_min_size(pos2(x, y), vec2(w, height));
                bar.slots.push(Slot {
                    command,
                    rect,
                    lead: first.then_some(line),
                    divider,
                });
                x += w + gap;
                bar.bottom = rect.bottom() + gap * 2.;
            }
        }
        bar
    }

    fn visible(&self, command: &str) -> bool {
        self.slots.iter().any(|slot| slot.command == command)
    }
}

impl SuePaint {
    pub(super) fn palette_buttons(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        top: f32,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> (Option<&'static str>, f32) {
        let m = Metrics::of(theme);
        let edge = Density::Compact.padding().min(body.width() * 0.1);
        let area = Rect::from_min_max(
            pos2(body.left() + edge, top),
            pos2(body.right() - edge, body.bottom()),
        );
        let labels = [tr!("layer-bar-new"), tr!("layer-bar-lock"), tr!("mask")];
        let title = labels
            .iter()
            .map(|text| {
                button("layer-label-size", text)
                    .icon(WmIcon::Layers)
                    .size(ui.painter(), theme, Density::Compact)
                    .x
            })
            .fold(0.0_f32, f32::max);
        let bar = Bar::new(area, m.button, m.gap, title, m.row);
        let mut clicked = None;
        self.layer_palette.buttons.clear();
        self.layer_palette.drop_targets.clear();
        let mut more = None;
        for &Slot {
            command,
            rect,
            lead,
            divider,
        } in &bar.slots
        {
            if divider {
                ui.painter().vline(
                    rect.left() - 1.5 * m.gap,
                    rect.shrink(m.pad).y_range(),
                    theme.hairline(),
                );
            }
            if command == MORE {
                more = Some(rect);
                continue;
            }
            let (name, icon, keys, on, enabled) = self.button_state(command, cx);
            let why = if enabled {
                String::new()
            } else {
                self.why_not(command, &cx.world.arena)
            };
            let label = lead.map(|idx| labels[idx].as_str());
            let response = palette_button(
                ui, rect, icon, &name, &keys, &why, on, enabled, label, theme,
            );
            if response.clicked() && enabled {
                clicked = Some(command);
            }
            if matches!(command, "layer.new" | "layer.new.folder") {
                self.layer_palette.drop_targets.push((rect, command));
            }
            self.layer_palette.buttons.push((rect, command));
        }
        if let Some(anchor) = more {
            // A menu entry can itself open a popover. Give it the same
            // anchor as the overflow button, including after a resize.
            for id in ["palette.color", "palette.ruler"] {
                if !bar.visible(id) {
                    self.layer_palette.buttons.push((anchor, id));
                }
            }
            if let Some(id) = self.layer_overflow(ui, anchor, &bar, cx, theme) {
                clicked = Some(id);
            }
        } else {
            self.layer_palette.more.close();
            self.layer_palette.more.idle(ui.ctx());
        }
        (clicked, bar.bottom)
    }

    fn layer_overflow(
        &mut self,
        ui: &Ui,
        anchor: Rect,
        bar: &Bar,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> Option<&'static str> {
        let more = &mut self.layer_palette.more;
        if icon_button("layer-more", WmIcon::More, &tr!("layer-bar-more"))
            .selected(more.is_open())
            .quiet()
            .show_at(ui, anchor, theme)
            .clicked()
        {
            if more.is_open() {
                more.close();
            } else {
                more.open();
            }
        }
        if !more.is_open() {
            more.idle(ui.ctx());
            return None;
        }
        let mut items = Vec::new();
        let mut states = Vec::new();
        for group in ROWS {
            let mut separate = !items.is_empty();
            for command in group {
                if bar.visible(command) {
                    continue;
                }
                let (name, _, keys, checked, enabled) = self.button_state(command, cx);
                if separate {
                    items.push(MenuItem::Separator);
                    separate = false;
                }
                let mut item = MenuItem::action(name, command).key(keys);
                if !enabled {
                    item = item.note(self.why_not(command, &cx.world.arena));
                }
                items.push(item);
                states.push((command, ItemState { enabled, checked }));
            }
        }
        let state = |cmd: &str| {
            states
                .iter()
                .find(|(id, _)| *id == cmd)
                .map_or(ItemState::off(), |(_, s)| *s)
        };
        let request = MenuRequest {
            id: Id::unique("layer-palette-more"),
            anchor: anchor.left_bottom(),
            owner: anchor,
            items: &items,
            state: &state,
            density: Density::of(ui),
        };
        match self.layer_palette.more.show(ui.ctx(), &request, theme) {
            MenuEvent::Picked(id) => ROWS.into_iter().flatten().find(|&cmd| cmd == id),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layer_toolbar_keeps_actions_visible_or_in_its_menu() {
        for width in [76., 110., 144., 180., 202., 248., 296., 450.] {
            for height in [70., 104., 134., 300.] {
                let area = Rect::from_min_size(pos2(0., 0.), vec2(width, height));
                let bar = Bar::new(area, 24., 2., 68., 40.);
                let all = ROWS
                    .into_iter()
                    .flatten()
                    .filter(|id| bar.visible(id))
                    .count();
                assert_eq!(bar.slots.len(), all + usize::from(bar.visible(MORE)));
                assert!(all == 21 || bar.visible(MORE));
                assert!(bar.bottom <= height - 36., "width={width}, height={height}");
                assert!(bar.visible("layer.new"));
                assert!(bar.visible("layer.new.folder"));
                for (i, slot) in bar.slots.iter().enumerate() {
                    assert!(slot.rect.width() >= 23.99);
                    assert!(slot.rect.right() <= area.right() + 0.01);
                    assert!(
                        bar.slots[..i]
                            .iter()
                            .all(|other| !other.rect.intersects(slot.rect))
                    );
                }
            }
        }
    }
}
