//! The layer toolbar keeps like operations together. The lead control
//! of each row can grow into a labelled button. In a short or narrow
//! palette leave space for the layer list and move the rest into More.

use egui::{Id, Rect, Ui, pos2, vec2};
use sue_wm::ui::{Density, MenuEvent, MenuRequest, button, icon_button};
use sue_wm::{AppletContext, ItemState, MenuItem, Theme};

use super::{FOLD_COMMANDS, Metrics, SuePaint, WmIcon, palette_button};

const ROWS: [[&str; 7]; 3] = [
    [
        "layer.new",
        "layer.new.vector",
        "layer.new.folder",
        "layer.duplicate",
        "layer.merge_down",
        "layer.delete",
        // In the header on a full palette. Keep it in the overflow
        // list too when the palette is narrow.
        "palette.color",
    ],
    [
        "layer.toggle.lock",
        "layer.toggle.lock_alpha",
        "layer.toggle.clip",
        "layer.toggle.reference",
        "layer.toggle.draft",
        "layer.toggle.layer_color",
        "layer.transfer_down",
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
    "layer.transfer_down",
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
    fn new(area: Rect, side: f32, gap: f32, title: f32, types: [f32; 2], row: f32) -> Self {
        let slots = Vec::with_capacity(22);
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
        let height = if area.height() >= (side + 2. * gap) * lines as f32 + row {
            side + gap
        } else {
            side
        };
        for (line, group) in ROWS.iter().enumerate().take(lines) {
            let navigation = full && line == 2;
            let columns = if full && line == 0 {
                6
            } else if navigation {
                across.min(group.len() + FOLD_COMMANDS.len())
            } else {
                across.min(7)
            };
            let available = area.width() - (columns - 1) as f32 * gap;
            // Name both layer types. Drop the glyphs before dropping
            // the words, and never shrink an icon below its hit size.
            let pair = if full && line == 0 {
                types
                    .into_iter()
                    .find(|width| available >= side * 4.0 + width * 2.0)
            } else {
                None
            };
            let (lead_count, lead) = if let Some(width) = pair {
                (2, width)
            } else if full && available >= side * (columns - 1) as f32 + title {
                (1, title)
            } else {
                (0, 0.0)
            };
            let rest = (columns - lead_count) as f32;
            let spare = available - lead * lead_count as f32;
            let extra = if full && spare >= rest * side + gap * 2.0 {
                gap * 2.0
            } else {
                0.0
            };
            let width = ((spare - extra) / rest).max(0.0);
            let mut x = area.left();
            let y = area.top() + line as f32 * (height + gap);
            let split = [3, 3, 4][line];
            for (column, &action) in group.iter().chain(&FOLD_COMMANDS).enumerate().take(columns) {
                let idx = line * columns + column;
                // Keep Search in place. At seven columns put Split in
                // More too. At eight only the two folder commands move.
                let command = if navigation && matches!((columns, column), (7, 5) | (8, 7)) {
                    MORE
                } else if full {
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
                let labeled = column < lead_count;
                let w = if labeled { lead } else { width };
                let rect = Rect::from_min_size(pos2(x, y), vec2(w, height));
                bar.slots.push(Slot {
                    command,
                    rect,
                    lead: labeled.then_some(if column == 0 { line } else { 3 }),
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
        let labels = [
            tr!("layer-bar-raster"),
            tr!("layer-bar-lock"),
            tr!("mask"),
            tr!("vector"),
        ];
        let title = labels
            .iter()
            .map(|text| {
                button("layer-label-size", text)
                    .icon(WmIcon::Layers)
                    .size(ui.painter(), theme, Density::Compact)
                    .x
            })
            .fold(0.0_f32, f32::max);
        let text_width = [&labels[0], &labels[3]]
            .into_iter()
            .map(|text| {
                button("layer-type-width", text)
                    .size(ui.painter(), theme, Density::Compact)
                    .x
            })
            .fold(0.0_f32, f32::max);
        let bar = Bar::new(area, m.button, m.gap, title, [title, text_width], m.row);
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
        for group in ROWS
            .iter()
            .map(|row| row.as_slice())
            .chain([FOLD_COMMANDS.as_slice()])
        {
            let mut separate = !items.is_empty();
            for &command in group {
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
            MenuEvent::Picked(id) => ROWS
                .into_iter()
                .flatten()
                .chain(FOLD_COMMANDS)
                .find(|&cmd| cmd == id),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layer_toolbar_keeps_actions_visible_or_in_its_menu() {
        for width in [76., 110., 144., 180., 202., 218., 248., 296., 450.] {
            for height in [70., 104., 134., 300.] {
                let area = Rect::from_min_size(pos2(0., 0.), vec2(width, height));
                let bar = Bar::new(area, 24., 2., 80., [80., 56.], 40.);
                let all = ROWS
                    .into_iter()
                    .flatten()
                    .chain(FOLD_COMMANDS)
                    .filter(|id| bar.visible(id))
                    .count();
                assert_eq!(bar.slots.len(), all + usize::from(bar.visible(MORE)));
                assert!(all == 22 || bar.visible(MORE));
                for command in FOLD_COMMANDS {
                    assert_eq!(bar.visible(command), !bar.visible(MORE));
                }
                assert!(!bar.visible("palette.color"), "the header owns the swatch");
                if width >= 248. && height >= 134. {
                    assert_eq!(bar.slots[0].lead, Some(0));
                    assert_eq!(bar.slots[1].lead, Some(3));
                    assert_eq!(bar.slots[1].command, "layer.new.vector");
                }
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
