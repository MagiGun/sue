//! Quick Access: sets of buttons, each with its icon and its name, a tab
//! per set. Its buttons are the command bar's kinds (commands, tools, sub
//! tools, drawing colors, palettes that pop up, Auto Actions, groups) and
//! share its right-click menu, its drags and its settings dialog.
//!
//! Quick Access at the pointer ([`AT_POINTER`], the Q key held) shows the
//! first eight buttons of the set showing in Sue's shared pie
//! ([`sue_wm::ui::pie`]) around the pointer: a flick toward one and
//! letting go of the key runs it, letting go in the middle or Esc closes.

use egui::{Id, Pos2, Rect, Sense, Ui, pos2, vec2};
use sue_wm::ui::{Density, PieFace, PieItem, Space, Tab, TextRole};
use sue_wm::{AppletContext, Theme};

use super::command_bar::Look;
use crate::bar_items::{Holder, Item, Slot};
use crate::studio::SuePaint;

/// The command that opens Quick Access at the pointer.
pub(crate) const AT_POINTER: &str = "window.quick_access.at_pointer";

/// Quick Access at the pointer, while it is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct QuickPie {
    /// Its middle, placed on the first frame it shows.
    pub center: Option<Pos2>,
    /// The keys of [`AT_POINTER`] that opened it, while they are down;
    /// none when they were let go, or when no key opened it (a menu, a
    /// button), and then it waits for a click.
    pub keys: Vec<egui::Key>,
    /// Just opened: which keys opened it is read on its first frame.
    pub fresh: bool,
}

/// What a button shows in the pie: its icon (a group's first member's),
/// its color, or its name's first letter.
fn pie_face(slot: &Slot) -> PieFace {
    let shown = match &slot.item {
        Item::Group(members) => members.first().unwrap_or(slot),
        _ => slot,
    };
    match (&shown.item, shown.shown_icon()) {
        (Item::Color([r, g, b]), _) => PieFace::Swatch(egui::Color32::from_rgb(*r, *g, *b)),
        (_, Some(icon)) => PieFace::Icon(icon),
        _ => PieFace::Letter,
    }
}

/// The commands of Quick Access's palette menu: a new set, the set
/// showing gone, and its settings (also its own button in Set 1).
pub(crate) const MENU_COMMANDS: [&str; 3] = [
    "window.quick_access.new_set",
    "window.quick_access.delete_set",
    "window.quick_access.settings",
];

impl SuePaint {
    /// The Quick Access palette: its sets as tabs along the top (dragged
    /// to reorder), then the set's buttons in columns that fill the
    /// palette's width, a line across between groups.
    pub(crate) fn quick_access_panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, theme.panel);
        let density = Density::of(ui);
        // The dock's header above holds the palette's name and menu: the
        // sets' tabs take the whole width.
        let strip = Rect::from_min_size(rect.min, vec2(rect.width(), density.tab_strip()));
        let names: Vec<String> = self
            .quick_access
            .sets
            .iter()
            .map(|set| set.name.clone())
            .collect();
        let tabs: Vec<Tab<'_>> = names
            .iter()
            .enumerate()
            .map(|(index, name)| Tab::new(("quick-set", index), name))
            .collect();
        let mut strip_ui = super::child(ui, strip, "quick-access-sets");
        let output = sue_wm::ui::tab_strip("sue-paint-quick-sets", &tabs, self.quick_access.shown)
            .reorder(true)
            .label(&tr!("quick-access"))
            .show(&mut strip_ui, theme);
        if let Some(chosen) = output.chosen {
            self.quick_access.shown = chosen;
            self.bar_ui.open = None;
            self.save_bars(cx);
        }
        if let Some((from, to)) = output.moved {
            let set = self.quick_access.sets.remove(from);
            self.quick_access.sets.insert(to, set);
            self.quick_access.shown = to;
            self.save_bars(cx);
        }
        let body = Rect::from_min_max(pos2(rect.left(), strip.bottom()), rect.max)
            .shrink(theme.space(Space::P4));
        let holder = Holder::QuickAccess(self.quick_access.shown);
        let looks: Vec<Look> = self
            .holder_items(holder)
            .iter()
            .map(|slot| self.look_of(slot, cx))
            .collect();
        let (places, height) = self.quick_access_places(holder, body.width(), density, theme);
        let background = ui.interact(body, Id::unique("sue-paint-quick-ground"), Sense::click());
        let mut inner = super::child(ui, body, "quick-access-buttons");
        // A set with more buttons than the palette is high scrolls, and
        // then its bar stays in sight, so the buttons below are found.
        let shown = sue_wm::ui::ScrollView::vertical(("sue-paint-quick-set", holder))
            .on(theme.panel)
            .always_bars(height > body.height() + 0.5)
            .show(&mut inner, theme, |ui| {
                let (content, _) =
                    ui.allocate_exact_size(vec2(body.width(), height), Sense::hover());
                let rects: Vec<Rect> = places
                    .iter()
                    .map(|place| place.translate(content.min.to_vec2()))
                    .collect();
                let (clicked, menu) =
                    self.bar_buttons(ui, holder, &rects, &looks, true, &background, theme);
                (rects, clicked, menu)
            });
        let (rects, clicked, menu) = shown.inner;
        if let Some((index, caret)) = clicked {
            self.press_button(holder, index, rects[index], caret, cx);
        }
        if places.is_empty() {
            inner.painter().text(
                body.center_top() + egui::Vec2::Y * density.row(),
                egui::Align2::CENTER_CENTER,
                tr!("quick-access-empty"),
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
        }
        self.bar_menu(&inner, holder, &menu, cx, theme);
        self.bar_drops(&inner, holder, body, &rects, cx, theme);
        self.bar_popovers(&inner, holder, cx, theme);
    }

    /// Where the buttons of `holder` lie in a set `width` points wide,
    /// from the set's top left, and how high the set is: columns as wide
    /// as a name needs, as many as fit, a line across between groups.
    fn quick_access_places(
        &self,
        holder: Holder,
        width: f32,
        density: Density,
        theme: &Theme,
    ) -> (Vec<Rect>, f32) {
        let row = density.row();
        let least = theme.space(Space::P48) * 4.0;
        let columns = ((width / least).floor() as usize).max(1);
        let column = width / columns as f32;
        let items = self.holder_items(holder);
        let mut places = Vec::with_capacity(items.len());
        let mut at = 0_usize;
        let mut y = 0.0;
        for slot in items {
            if slot.item == Item::Separator {
                if at > 0 {
                    y += row;
                    at = 0;
                }
                let line = theme.space(Space::P8);
                places.push(Rect::from_min_size(pos2(0.0, y), vec2(width, line)));
                y += line;
                continue;
            }
            if at == columns {
                y += row;
                at = 0;
            }
            places.push(Rect::from_min_size(
                pos2(column * at as f32, y),
                vec2(column, row),
            ));
            at += 1;
        }
        let height = if at > 0 { y + row } else { y };
        (places, height)
    }

    /// How high Quick Access's body is when it shows the set it shows
    /// whole, `width` points wide: the sets' tabs and every button (an
    /// empty set: the room its note takes). The palette that pops out of
    /// the strip is made this high when the window has the room.
    pub(crate) fn quick_access_height(&self, width: f32, density: Density, theme: &Theme) -> f32 {
        let pad = theme.space(Space::P4);
        let holder = Holder::QuickAccess(self.quick_access.shown);
        let (_, height) = self.quick_access_places(holder, width - pad * 2.0, density, theme);
        density.tab_strip() + pad * 2.0 + height.max(density.row() * 2.0)
    }

    /// The buttons Quick Access at the pointer shows: the first
    /// [`sue_wm::ui::pie::PIE_ITEMS`] of the set showing, lines between
    /// groups left out, by their place in the set.
    pub(crate) fn quick_pie_entries(&self) -> Vec<usize> {
        self.holder_items(Holder::QuickAccess(self.quick_access.shown))
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.item != Item::Separator)
            .map(|(index, _)| index)
            .take(sue_wm::ui::pie::PIE_ITEMS)
            .collect()
    }

    /// Opens Quick Access at the pointer: never in the middle of a stroke
    /// or another gesture on the canvas, and not again while it is open.
    pub(crate) fn open_quick_pie(&mut self) {
        if self.gesture.is_some() || self.tool_palettes.pie.is_some() {
            return;
        }
        self.tool_palettes.pie = Some(QuickPie {
            fresh: true,
            ..QuickPie::default()
        });
    }

    /// Quick Access at the pointer, each frame before the other keys:
    /// follows its key, draws the pie and runs what was picked. `true`
    /// while it is open, when the other keys wait.
    pub(crate) fn quick_pie(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>) -> bool {
        let Some(mut pie) = self.tool_palettes.pie.take() else {
            return false;
        };
        let entries = self.quick_pie_entries();
        if entries.is_empty() {
            return false;
        }
        let screen = ctx.content_rect();
        let center = *pie.center.get_or_insert_with(|| {
            let at = ctx.pointer_latest_pos().unwrap_or(screen.center());
            sue_wm::ui::pie_center(at, screen)
        });
        // Its first frame: the keys of its command that are down now are
        // the ones that opened it.
        if pie.fresh {
            pie.fresh = false;
            let table = crate::studio::shortcut_table();
            let chords = sue_wm::shortcuts::resolve(cx.rice(), crate::studio::KEYS_SECTION, table);
            pie.keys = ctx.input(|input| {
                table
                    .iter()
                    .zip(&chords)
                    .filter(|(shortcut, _)| shortcut.command == AT_POINTER)
                    .flat_map(|(_, chords)| chords.chords().iter())
                    .filter_map(|chord| sue_wm::keys::egui_key(chord.key))
                    .filter(|key| input.key_down(*key))
                    .collect()
            });
        }
        let holder = Holder::QuickAccess(self.quick_access.shown);
        let items: Vec<PieItem> = entries
            .iter()
            .filter_map(|index| self.holder_items(holder).get(*index))
            .map(|slot| {
                let look = self.look_of(slot, cx);
                PieItem {
                    face: pie_face(slot),
                    name: look.name,
                    enabled: look.enabled,
                    on: look.on,
                }
            })
            .collect();
        let held = !pie.keys.is_empty();
        let answer = sue_wm::ui::pie(ctx, "sue-paint-quick-pie", center, &items, held, cx.theme);
        let mut run = answer.picked;
        let mut close = answer.closed || run.is_some();
        if held && !close && !ctx.input(|input| pie.keys.iter().any(|key| input.key_down(*key))) {
            // The key let go: the item pointed at runs; in the middle,
            // nothing does.
            run = ctx
                .pointer_latest_pos()
                .and_then(|at| sue_wm::ui::pie_pick(center, at, items.len()))
                .filter(|index| items[*index].enabled);
            close = true;
        }
        if let Some(picked) = run {
            self.run_quick_pie(holder, entries[picked], cx);
        }
        if !close {
            self.tool_palettes.pie = Some(pie);
        }
        ctx.request_repaint();
        true
    }

    /// Runs button `index` of `holder` picked in the pie: as its button
    /// would, but a palette it pops up is shown where it lives, since the
    /// pie has no place to pop it up at.
    fn run_quick_pie(&mut self, holder: Holder, index: usize, cx: &mut AppletContext<'_>) {
        let Some(slot) = self.holder_items(holder).get(index).cloned() else {
            return;
        };
        match slot.item {
            Item::Popup(palette) => self.show_palette(palette),
            item => self.run_item(&item, cx),
        }
    }
}
