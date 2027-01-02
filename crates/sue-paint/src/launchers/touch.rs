//! Contextual actions on a touch screen. Allocate the strip *before*
//! fitting the picture or dispatching raw touches. A pen, finger or
//! synthetic mouse press in a gutter is outside the canvas as well.

use super::{Button, Slot, buttons, note};
use crate::mobile::bars::{self, GLYPH, ROW, TARGET};
use crate::studio::SuePaint;
use crate::tools::Tool;
use egui::{Id, Rect, Ui};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density};
use sue_wm::{AppletContext, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Selection,
    Text,
    TextDraft,
    Object,
    Light,
    Figure,
    Camera,
    Place,
    Transform,
    Pins,
}

/// A sheet belongs to this action on this layer of this document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Band {
    kind: Kind,
    id: Id,
    pub(crate) rect: Rect,
    more: bool,
    pub(crate) details: bool,
}

/// Keep the order identical on the strip and in its settings. Change
/// only the factory order. A file with separators or custom commands
/// is left alone on either layout.
pub(super) fn selection_items(mut items: Vec<String>) -> Vec<String> {
    if items
        .iter()
        .map(String::as_str)
        .eq(super::SELECTION_DEFAULT)
    {
        const FIRST: [&str; 6] = [
            "select.none",
            "edit.transform.scale",
            "edit.fill",
            "edit.copy_paste",
            "select.invert",
            "edit.crop",
        ];
        items.sort_by_key(|id| {
            FIRST
                .iter()
                .position(|name| *name == id)
                .unwrap_or(FIRST.len())
        });
    }
    items
}

/// A short caption is useful on a touch screen where a hover hint
/// would require a long press. User-assigned commands keep their name.
fn caption(button: &Button) -> String {
    match button.id.as_str() {
        "launcher.place.transform" | "edit.transform.scale" => tr!("move"),
        "launcher.place.done" => tr!("done"),
        "launcher.transform.settings" | "launcher.settings" => tr!("phone-settings"),
        "launcher.transform.aspect" => tr!("aspect-ratio"),
        "launcher.transform.original" => tr!("touch-keep"),
        "launcher.transform.delete" | "layer.delete" => tr!("delete"),
        "launcher.more" => tr!("simple-more"),
        "launcher.figure.library" => tr!("pose-touch-library"),
        "launcher.figure.key" => tr!("figure-key-short"),
        "launcher.figure.views" => tr!("pose-touch-views"),
        "launcher.figure.orbit" => tr!("pose-touch-turn"),
        "launcher.figure.pan" => tr!("move"),
        "launcher.figure.dolly" => tr!("zoom"),
        "launcher.figure.cycle" => tr!("pose-touch-next"),
        "launcher.figure.focus-hand" => tr!("pose-touch-focus"),
        "launcher.figure.restore-view" => tr!("back"),
        "launcher.figure.pin" if button.on => tr!("pose-touch-unpin"),
        "launcher.figure.pin" => tr!("pose-touch-pin"),
        "launcher.figure.flip" => tr!("flip"),
        "launcher.figure.reset" => tr!("reset"),
        "launcher.figure.object.ground" => tr!("pose-touch-ground"),
        "launcher.figure.left" => tr!("pose-touch-less"),
        "launcher.figure.right" => tr!("pose-touch-more"),
        "select.none" => tr!("deselect"),
        "edit.fill" => tr!("fill"),
        "edit.copy_paste" => tr!("copy-2"),
        "select.invert" => tr!("touch-invert"),
        "edit.crop" => tr!("crop"),
        "edit.flip_h" => tr!("touch-flip-h"),
        "edit.flip_v" => tr!("touch-flip-v"),
        "window.layer_property" | "launcher.text.detail" => tr!("touch-details"),
        "launcher.text.edit" => tr!("edit"),
        "launcher.text.smaller" => tr!("touch-smaller"),
        "launcher.text.larger" => tr!("touch-larger"),
        "launcher.text.vertical" => tr!("pref-vertical"),
        "launcher.text.center" => tr!("pivot-middle"),
        "launcher.text.fit" => tr!("fit"),
        "launcher.light.flip" => tr!("flip"),
        "anim.light_table.reset" => tr!("reset"),
        _ => button.name.clone(),
    }
}

impl Band {
    pub(crate) fn open(self) -> bool {
        self.more || self.details
    }

    pub(crate) fn is(self, kind: Kind) -> bool {
        self.kind == kind
    }

    /// Controls common to the touch bars, including the placement
    /// actions and the edit sessions. Never give the same press to two
    /// buttons, even if the first one changes the current tool.
    pub(crate) fn show(&mut self, ui: &mut Ui, slots: &[Slot], theme: &Theme) -> Option<String> {
        self.show_with_handles(ui, slots, theme, |_, _, _| {})
    }

    /// A visible action can also act as a drag handle. Hidden actions
    /// and the More button only accept taps.
    pub(crate) fn show_with_handles(
        &mut self,
        ui: &mut Ui,
        slots: &[Slot],
        theme: &Theme,
        mut handle: impl FnMut(&Ui, usize, &egui::Response),
    ) -> Option<String> {
        let items: Vec<_> = slots
            .iter()
            .filter_map(|slot| match slot {
                Slot::Button(b) => Some(b),
                Slot::Separator => None,
            })
            .collect();
        let fit = (self.rect.width() / TARGET).floor() as usize;
        // Keep More in the same place after rotating a phone. A line of
        // twelve similar icons also makes the long side harder to read.
        let fit = if self.kind == Kind::Selection {
            fit.min(7)
        } else {
            fit
        };
        let overflow = items.len() > fit;
        let n = items.len().min(fit);
        let visible = n.saturating_sub(usize::from(overflow));
        let mut clicked = None;
        let mut placed = Vec::new();
        let extra = Button::own("more", Icon::More, tr!("touch-action-list")).lit(self.more);
        let shown = items
            .iter()
            .copied()
            .take(visible)
            .chain(overflow.then_some(&extra));
        note(ui.ctx(), self.rect);
        for (index, button) in shown.enumerate() {
            let at = bars::slot(self.rect, n, index);
            let key = (self.id, index, &button.id);
            let label = caption(button);
            let button_ui = ui::icon_button(key, button.icon, &button.name)
                .caption(&label)
                .min_icon_size(GLYPH)
                .selected(button.on)
                .enabled(button.enabled && !self.open());
            let button_ui = if matches!(
                button.id.as_str(),
                "launcher.transform.ok" | "launcher.text.ok"
            ) {
                button_ui.kind(ui::ButtonKind::Primary)
            } else {
                button_ui
            };
            let response = button_ui.show_at(ui, at, theme);
            if index < visible && response.enabled() {
                handle(ui, index, &response);
            }
            if response.clicked() && button.enabled {
                if index == visible {
                    self.more = true;
                } else {
                    clicked = Some(button.id.clone());
                }
            }
            placed.push((button.id.clone(), at));
        }
        if self.more {
            // Repeat the visible actions with labels, so an unfamiliar
            // icon never needs a long press to find out what it does.
            let title = match self.kind {
                Kind::Selection => tr!("selection"),
                Kind::Text | Kind::TextDraft => tr!("text"),
                Kind::Object | Kind::Camera => tr!("object"),
                Kind::Light => tr!("light-table"),
                Kind::Figure => tr!("pose-touch-actions"),
                Kind::Place => tr!("touch-image-actions"),
                Kind::Transform => tr!("transform"),
                Kind::Pins => tr!("puppet-warp-2"),
            };
            let resp = self.sheet(ui, theme, &title, |ui| {
                let mut hidden = items[visible..].to_vec();
                if hidden.last().is_some_and(|b| b.id == "launcher.settings") {
                    hidden.rotate_right(1);
                }
                for (index, button) in hidden.iter().chain(&items[..visible]).enumerate() {
                    if index == items.len() - visible && visible > 0 {
                        ui.separator();
                    }
                    let response = ui::list_row((self.id, "item", index, &button.id), &button.name)
                        .icon(button.icon)
                        .selected(button.on)
                        .enabled(button.enabled)
                        .show(ui, theme)
                        .response;
                    if button.enabled && response.clicked() {
                        clicked = Some(button.id.clone());
                    }
                    let at = response.rect.intersect(ui.clip_rect());
                    if at.is_positive() {
                        placed.push((format!("menu.{}", button.id), at));
                    }
                }
            });
            if resp || clicked.is_some() {
                self.more = false;
                ui.ctx().request_repaint();
            }
        }
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<Vec<(String, Rect)>>(buttons())
                .extend(placed)
        });
        clicked
    }

    /// Use a bounded, scrollable sheet for settings and longer lists.
    /// Block the scrim as well as the controls while a sheet is open.
    pub(crate) fn sheet(
        self,
        ui: &Ui,
        theme: &Theme,
        title: &str,
        body: impl FnOnce(&mut Ui),
    ) -> bool {
        note(ui.ctx(), ui.ctx().content_rect());
        let host = ui::Sheet::new((self.id, "actions", self.more), title, theme).touch_header();
        if !self.details {
            return host
                .max_width(540.)
                .show(ui.ctx(), |ui| Density::Touch.scope(ui, body))
                .dismissed;
        }
        // Keep an editable picture beside the settings. In landscape the
        // scrolling sheet docks to the right, in portrait to the bottom.
        let screen = ui.ctx().content_rect();
        let side = screen.width() > screen.height() * 1.12 && screen.width() >= 550.;
        let choice = self.id.with("expand-details");
        let room = self.id.with("details-room");
        let expanded = ui.data(|d| d.get_temp::<bool>(choice)).unwrap_or(false);
        let height = if expanded || side {
            screen.height()
        } else {
            (screen.height() * 0.54 - 14.).clamp(218., 580.)
        };
        let width = if side && !expanded {
            (screen.width() * 0.50).clamp(334., 488.)
        } else {
            540.
        };
        let shown = host
            .max_width(width)
            .palette_height(height)
            .expandable(expanded, side)
            .show(ui.ctx(), |ui| {
                Density::Touch.scope(ui, body);
            });
        if shown.dismissed {
            ui.data_mut(|d| {
                d.remove::<bool>(choice);
                d.remove::<(Rect, Rect, bool)>(room);
            });
        } else if shown.toggle_expansion {
            ui.data_mut(|d| d.insert_temp(choice, !expanded));
            ui.ctx().request_repaint();
        } else if !ui.input(|i| i.pointer.any_down()) {
            let next = (!expanded).then_some((screen, shown.rect, side));
            if ui.data(|d| d.get_temp::<(Rect, Rect, bool)>(room)) != next {
                ui.data_mut(|d| {
                    if let Some(value) = next {
                        d.insert_temp(room, value);
                    } else {
                        d.remove::<(Rect, Rect, bool)>(room);
                    }
                });
                ui.ctx().request_repaint();
            }
        }
        shown.dismissed
    }
}

impl SuePaint {
    fn action_kind(&mut self, cx: &AppletContext<'_>) -> Option<Kind> {
        // Match press_keys. Shift takes the press even without handles.
        if self.light_tool {
            return Some(Kind::Light);
        }
        if self.transform.is_some() {
            return Some(Kind::Transform);
        }
        if self.warp.is_some() {
            return Some(Kind::Pins);
        }
        // Text takes precedence over a selection. Keep it intact so
        // its own actions return when the edit ends.
        if self.typing.is_some() {
            return self.text_launcher.then_some(Kind::TextDraft);
        }
        let doc = self.doc()?;
        if self.launcher && doc.selection.as_ref().is_some_and(|s| !s.is_empty()) {
            return Some(Kind::Selection);
        }
        if self.placed_here(cx) {
            return Some(Kind::Place);
        }
        let tool = self.toolbox.tool();
        if !matches!(tool, Tool::Operation | Tool::Text) {
            return None;
        }
        let layer = cx.world.arena.get_by_id(doc.layer?).ok()?;
        if crate::lettering::Lettering::of(layer).is_some() {
            return (self.text_launcher && crate::lettering::area_of(layer).is_some())
                .then_some(Kind::Text);
        }
        if let Some(kind) = self.touch_3d_kind(&cx.world.arena) {
            return Some(kind);
        }
        (self.object_launcher && tool == Tool::Operation && self.object_area(cx).is_some())
            .then_some(Kind::Object)
    }

    pub(crate) fn touch_room(
        &mut self,
        ui: &Ui,
        mut viewport: Rect,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> Rect {
        let prev = self.touch.actions.take();
        if !sue_wm::widgets::is_touch(ui.ctx()) {
            return viewport;
        }
        if self.sheet.is_some()
            || self.dialog.is_some()
            || self.files.dialog_open()
            || viewport.width() < TARGET
            || viewport.height() < ROW + 24.
        {
            self.launcher_set.settings = false;
            return viewport;
        }
        let Some(kind) = self.action_kind(cx) else {
            self.launcher_set.settings = false;
            return viewport;
        };
        if kind != Kind::Selection {
            self.launcher_set.settings = false;
        }
        let id = Id::unique(("paint-actions", kind, self.picture(), self.layer()));
        let mut rect = viewport;
        // Rest the action strip above the bottom tools where a thumb
        // can reach it. Keep it entirely outside the input viewport.
        rect.min.y = rect.max.y - ROW;
        viewport.max.y = rect.top();
        self.touch.actions = Some(Band {
            rect,
            ..prev.filter(|band| band.id == id).unwrap_or(Band {
                id,
                kind,
                rect,
                details: false,
                more: false,
            })
        });
        bars::band(ui, rect, theme);
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), theme.hairline());
        if self.touch.actions.is_some_and(|band| band.details)
            && let Some((was, panel, side)) =
                ui.data(|d| d.get_temp::<(Rect, Rect, bool)>(id.with("details-room")))
            && was == ui.ctx().content_rect()
        {
            if side && panel.left() - viewport.left() > 96. {
                viewport.max.x = (panel.left() - 2.).min(viewport.right());
            } else if !side && panel.top() - viewport.top() > 92. {
                viewport.max.y = (panel.top() - 2.).min(viewport.bottom());
            }
        }
        viewport
    }

    pub(crate) fn touch_popup(&self) -> bool {
        self.touch.actions.is_some_and(Band::open)
            || (self.touch.actions.is_some() && self.launcher_set.settings)
    }

    pub(super) fn action_bar(
        &mut self,
        kind: Kind,
        ui: &mut Ui,
        viewport: Rect,
        corners: &[egui::Pos2],
        slots: &[Slot],
        theme: &Theme,
    ) -> (Option<String>, Rect) {
        if !sue_wm::widgets::is_touch(ui.ctx()) {
            return super::bar(ui, viewport, corners, slots, theme);
        }
        match self.touch.actions.as_mut().filter(|b| b.is(kind)) {
            Some(band) => (band.show(ui, slots, theme), band.rect),
            None => (None, Rect::NOTHING),
        }
    }
}
