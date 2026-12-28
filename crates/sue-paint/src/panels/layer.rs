//! The Layer palette and the thumbnail of a layer.
//!
//! Its parts, top to bottom: the blend mode and opacity of the current
//! layer; grouped buttons, each a command of the Layer menu (its icon,
//! its name and key in the tooltip, grayed with the reason when it cannot
//! run); the search bar while searching; and the list of layers, in one
//! pane or two. Each row holds, from the left: the palette color, the eye,
//! the pen on the layer being edited or a box that picks it with others,
//! the thumbnail, the mask and its link, the mode and opacity over the
//! name, the effect badges and the lock.

use egui::{Align2, Color32, CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2};
use sue_core::{EntityId, Value};
use sue_model::BlendMode;
use sue_model::picture::{self, LayerKind};
use sue_wm::icons::Icon as WmIcon;
use sue_wm::ui::tokens::{Density, Radius, Space, TextRole};
use sue_wm::ui::tooltip::{Tip, tooltip};
use sue_wm::{AppletContext, Facts, Theme};

use super::search_layer::SearchLayer;
use crate::anim::DropPlace;
use crate::doc;
use crate::dock::Palette;
use crate::icons::Icon;
use crate::panels::{child, tearable_with};
use crate::studio::{KEYS_SECTION, SuePaint, texture_key};

/// How strongly a palette color tints its cells of a row: a label that
/// must not drown the row's text.
const TINT: f32 = 0.45;

/// How see-through the copy of a dragged row is.
const GHOST: f32 = 0.7;

/// What the Layer palette keeps between frames.
#[derive(Clone, Debug, Default)]
pub(crate) struct LayerPalette {
    /// A temporary canvas override renewed only while the list is drawn.
    pub(crate) blend_preview: Option<(EntityId, BlendMode)>,
    /// Whether the list was drawn open. Its keyboard and dismissal
    /// events belong to the list for the following pass.
    blend_open: bool,
    pub(crate) blend_was_open: bool,
    /// Reveal this layer once when jumping to a search result or source.
    pub(crate) reveal: Option<EntityId>,
    /// The list shows in two panes, one over the other, each scrolled on
    /// its own (Clip Studio Paint's Split Layer List).
    pub two_panes: bool,
    /// Searching, and for what (Search Layer).
    pub search: Option<SearchLayer>,
    /// Commands that do not fit in a small palette.
    more: sue_wm::ui::MenuState,
    /// The palette color menu is open.
    pub color_menu: bool,
    /// The ruler menu is open.
    pub ruler_menu: bool,
    /// Where the buttons that take a dragged layer were last drawn: New
    /// Raster Layer (a copy) and New Layer Folder (wrapped in one).
    pub(crate) drop_targets: Vec<(Rect, &'static str)>,
    /// Where every button of the palette was last drawn, with its command.
    pub(crate) buttons: Vec<(Rect, &'static str)>,
    /// A press on an eye that goes on over other eyes (see [`EyeSweep`]).
    pub(crate) eye_sweep: Option<EyeSweep>,
}

impl LayerPalette {
    pub(crate) fn take_blend_preview(&mut self) -> Option<(EntityId, BlendMode)> {
        self.blend_was_open = std::mem::take(&mut self.blend_open);
        self.blend_preview.take()
    }
}

/// A press on a layer's eye held and moved over the eyes of other
/// layers: each shows or hides as the first one did, and the whole sweep
/// is one step to undo.
#[derive(Clone, Debug, Default)]
pub(crate) struct EyeSweep {
    /// Last point in the previous frame. A fast pen crosses several rows
    /// between reports and may lift in the frame of the last move.
    last: Option<Pos2>,
    /// Shown (`true`) or hidden.
    visible: bool,
    /// The layers it changed, each with what it had before.
    old: Vec<(EntityId, Option<Value>)>,
}

#[cfg(test)]
#[path = "layer/tests/blend.rs"]
mod blend_tests;
mod drop_target;
#[cfg(test)]
#[path = "layer/tests/folders.rs"]
mod folder_tests;
mod toolbar;
mod touch;

const FOLD_COMMANDS: [&str; 2] = ["layer.collapse_all", "layer.reveal_active"];

/// The first shut folder from the outside is the only one still visible.
fn folded_parent(arena: &sue_core::Arena, layer: EntityId) -> Option<EntityId> {
    doc::folders_around(arena, layer)
        .into_iter()
        .rev()
        .find(|&folder| !doc::is_open(arena, folder))
}

/// Repeat the pen from the active row at the corner of its folder, leaving
/// both the pick box and the disclosure arrow available.
fn mark_active_folder(painter: &egui::Painter, rect: Rect, theme: &Theme) {
    let size = egui::Vec2::splat((rect.height() * 0.5).clamp(10.0, 16.0));
    let badge = Rect::from_min_size(rect.max - size, size);
    painter.rect_filled(badge, theme.radius(Radius::Xs), theme.void);
    sue_wm::icons::paint(painter, badge.shrink(1.0), WmIcon::ToolPen, theme.text);
}

/// Keep turns within a frame. A sideways trip outside the visibility
/// column must leave the layers it passes alone.
fn eye_path(ui: &Ui, area: Rect, last: Option<Pos2>) -> Vec<(Pos2, Pos2)> {
    let mut from = last;
    let mut path = Vec::new();
    ui.input(|input| {
        for event in &input.events {
            let (to, end) = match event {
                egui::Event::PointerMoved(pos) => (*pos, false),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } => (*pos, true),
                egui::Event::PointerGone => break,
                _ => continue,
            };
            if let Some(start) = from {
                path.push((start, to));
            }
            if end {
                break;
            }
            from = Some(to);
        }
    });
    path.retain(|&(_, b)| area.contains(b) && ui.ctx().layer_id_at(b) == Some(ui.layer_id()));
    path
}

/// What happened in the list this frame, done once it is drawn.
#[derive(Default)]
struct RowEvents {
    /// A plain click: the layer becomes the only one picked.
    pick: Option<EntityId>,
    /// A right click on a picked layer: it becomes the current one and
    /// every picked layer stays picked.
    current: Option<EntityId>,
    /// Ctrl+click or the box: the layer joins the picked ones or leaves.
    also: Option<EntityId>,
    /// Shift+click: every layer from the current one to it.
    range: Option<EntityId>,
    /// Ctrl+click on the thumbnail: a selection of what it holds.
    select_from: Option<EntityId>,
    /// A cel of an animation folder was clicked: the playhead goes where it
    /// starts.
    cel: Option<(usize, u32)>,
    toggle: Option<(EntityId, bool)>,
    rename: Option<(EntityId, String, bool)>,
    fold: Option<(EntityId, bool)>,
    mask: Option<EntityId>,
    link: Option<(EntityId, bool)>,
    reopen: Option<(EntityId, crate::filters::Filter, String)>,
    dragging: Option<EntityId>,
    dropped: Option<EntityId>,
    /// One destination shared by the row marker, drag label and release.
    target: Option<drop_target::Target>,
    /// An eye was pressed: the layer shows or hides, and a sweep begins.
    sweep_from: Option<(EntityId, bool)>,
    /// The eyes the pointer is held over while a sweep goes on.
    swept: Vec<EntityId>,
    menu: Option<String>,
    /// Where the pointer is.
    pointer: Option<Pos2>,
    /// The main button is held.
    pointer_down: bool,
}

/// The sizes of the palette, from the theme's tokens.
struct Metrics {
    gap: f32,
    pad: f32,
    /// Twice the pad: around the dragged row's copy.
    wide: f32,
    /// A folder's picture in its row: two icons high.
    folder: f32,
    button: f32,
    icon: f32,
    /// The cell of the eye and of the pen or pick box.
    cell: f32,
    row: f32,
    indent: f32,
    thumb: egui::Vec2,
}

impl Metrics {
    fn of(theme: &Theme) -> Self {
        // A row of 40: the eye and the mark in cells of 24, a square
        // thumbnail of 32 with 4 above and below, a name and a caption.
        let density = Density::Compact;
        let pad = theme.space(Space::P4);
        let thumb = theme.space(Space::P32);
        Self {
            gap: theme.space(Space::P2),
            pad,
            wide: theme.space(Space::P8),
            folder: thumb,
            button: density.icon_button(),
            icon: density.icon(),
            cell: density.icon_button(),
            row: thumb + pad * 2.0,
            indent: theme.space(Space::P12),
            thumb: egui::Vec2::splat(thumb),
        }
    }
}

/// Keep a separate, directly editable number even in narrow palettes.
/// The track gives up its space before the field or the blend list does.
struct Header {
    color: Option<Rect>,
    blend: Rect,
    track: Option<Rect>,
    number: Rect,
}

fn header(area: Rect, density: Density, gap: f32) -> Header {
    let swatch = density.icon() * 2.0 + gap * 2.0;
    let least = density.min_hit();
    let field = density.number_box();
    let span = |left, right| Rect::from_min_max(pos2(left, area.top()), pos2(right, area.bottom()));
    // Give the blend label room for Normal and Multiply plus the
    // chevron before offering a second opacity control.
    let readable = if density == Density::Touch {
        114.
    } else {
        102.
    };
    let color = (area.width() >= swatch + field + 92.0 + gap * 2.0)
        .then(|| span(area.left(), area.left() + swatch));
    let start = color.map_or(area.left(), |rect| rect.right() + gap);
    let field_width = field.min((area.right() - start - gap - least).max(least));
    let number = span(area.right() - field_width, area.right());
    let end = number.left() - gap;
    let room = end - start;
    let blend_width = (room * 0.58).max(readable);
    let track = (room >= blend_width + gap + least).then(|| span(start + blend_width + gap, end));
    let blend = span(start, track.map_or(end, |rect| rect.left() - gap));
    Header {
        color,
        blend,
        track,
        number,
    }
}

/// The icon of the shared set named `name`, or a plain one.
fn wm_icon(name: &str) -> WmIcon {
    WmIcon::from_name(name).unwrap_or(WmIcon::Layers)
}

/// The keys that run `command` now, as Settings shows them; empty for
/// none.
pub(super) fn keys_of(cx: &AppletContext<'_>, command: &str) -> String {
    crate::commands::shortcut_table()
        .iter()
        .find(|shortcut| shortcut.command == command)
        .map(|shortcut| sue_wm::shortcuts::chords(cx.rice(), KEYS_SECTION, shortcut).to_string())
        .unwrap_or_default()
}

/// A button of the palette at `rect`: the icon, the name and keys
/// in its tooltip with `why` under them, read out by name. Returns its
/// response.
#[allow(clippy::too_many_arguments, reason = "one button and all it says")]
fn palette_button(
    ui: &Ui,
    rect: Rect,
    icon: WmIcon,
    name: &str,
    keys: &str,
    why: &str,
    on: Option<bool>,
    enabled: bool,
    label: Option<&str>,
    theme: &Theme,
) -> egui::Response {
    let id = ("sue-paint-layer-button", name);
    let response = if let Some(label) = label {
        let control = match on {
            Some(on) => sue_wm::ui::toggle_button(id, label, on),
            None => sue_wm::ui::button(id, label),
        };
        // Both creation buttons keep their type names at laptop widths.
        // Their icons come back as soon as they also fit.
        let with_icon = sue_wm::ui::button("layer-width", label)
            .icon(icon)
            .size(ui.painter(), theme, Density::of(ui))
            .x;
        let control = if with_icon <= rect.width() {
            control.icon(icon)
        } else {
            control
        };
        control.ghost().enabled(enabled).show_at(ui, rect, theme)
    } else {
        let mut button = sue_wm::ui::icon_button(id, icon, "")
            .enabled(enabled)
            .quiet();
        if let Some(on) = on {
            button = button.selected(on);
        }
        button.show_at(ui, rect, theme)
    };
    response.widget_info(|| match on {
        Some(on) => egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, name),
    });
    tooltip(response, &Tip::new(name).shortcut(keys).help(why), theme)
}

impl SuePaint {
    /// Scroll to the active row or its visible parent after folding. A
    /// search lists matches across closed folders, so return to the tree.
    pub(crate) fn reveal_layer_row(&mut self, arena: &sue_core::Arena) {
        self.layer_palette.reveal = self
            .layer()
            .map(|id| folded_parent(arena, id).unwrap_or(id));
        if self.sheet != Some(crate::phone::Sheet::Layers) {
            self.layer_palette.search = None;
            self.layer_tab = 0;
            self.show_search_result(Palette::Layer);
        }
    }

    /// Why `command` cannot run now, in the words of its tooltip; empty
    /// when it can.
    fn why_not(&self, command: &str, arena: &sue_core::Arena) -> String {
        let info = self.layer_info(arena);
        let folder = info
            .as_ref()
            .is_some_and(|info| doc::is_folder(arena, info.id));
        let paper = info
            .as_ref()
            .is_some_and(|info| info.kind == LayerKind::Paper);
        match command {
            "layer.collapse_all" => tr!("why-no-open-layer-folders"),
            _ if info.is_none() => tr!("why-pick-a-layer"),
            "layer.mask.toggle" | "layer.mask.apply" | "palette.mask_link" => {
                tr!("why-needs-a-mask")
            }
            "layer.mask.outside" if paper => tr!("why-not-on-paper"),
            "layer.mask.outside" => tr!("why-has-a-mask"),
            "layer.merge_down" | "layer.transfer_down" if paper => tr!("why-not-on-paper"),
            "layer.merge_down" | "layer.transfer_down" => tr!("why-needs-raster-below"),
            "layer.merge_selected" => tr!("why-pick-two-layers"),
            "layer.rasterize" => tr!("why-nothing-to-rasterize"),
            "layer.convert" if folder => tr!("why-not-on-a-folder"),
            "layer.convert" => tr!("why-needs-raster-or-vector"),
            "layer.delete" => tr!("why-last-layer"),
            _ if folder => tr!("why-not-on-a-folder"),
            _ if paper => tr!("why-not-on-paper"),
            _ => tr!("why-needs-a-raster-layer"),
        }
    }

    /// How a palette button stands now: its name, icon, keys, whether it
    /// is on and whether it works, and why not.
    fn button_state(
        &self,
        command: &str,
        cx: &AppletContext<'_>,
    ) -> (String, WmIcon, String, Option<bool>, bool) {
        let arena = &cx.world.arena;
        let current = self.layer();
        let mask = current.and_then(|layer| doc::mask_of(arena, layer));
        match command {
            "palette.mask_link" => (
                if current.is_some_and(|layer| doc::mask_linked(arena, layer)) {
                    tr!("unlink-mask-from-layer")
                } else {
                    tr!("link-mask-to-layer")
                },
                WmIcon::Link,
                String::new(),
                Some(current.is_some_and(|layer| mask.is_some() && doc::mask_linked(arena, layer))),
                mask.is_some(),
            ),
            "palette.color" => (
                tr!("change-palette-color"),
                WmIcon::PaletteColorSet,
                String::new(),
                Some(self.layer_palette.color_menu),
                current.is_some(),
            ),
            "palette.ruler" => (
                tr!("set-showing-area-of-ruler"),
                WmIcon::ToolRuler,
                keys_of(cx, "layer.ruler.show"),
                Some(
                    self.layer_palette.ruler_menu || self.doc().is_some_and(|doc| doc.show_rulers),
                ),
                true,
            ),
            "palette.two_panes" => (
                tr!("split-layer-list"),
                WmIcon::ViewList,
                String::new(),
                Some(self.layer_palette.two_panes),
                true,
            ),
            "palette.search" => (
                tr!("search-layer"),
                WmIcon::Search,
                String::new(),
                Some(self.layer_palette.search.is_some()),
                true,
            ),
            _ => {
                let registry = crate::commands::registry();
                let state = self.state(command, &Facts::of(cx));
                let icon = registry
                    .find(command)
                    .map_or(WmIcon::Layers, |(found, _)| wm_icon(found.icon));
                (
                    registry
                        .label(command)
                        .unwrap_or_else(|| command.to_owned()),
                    icon,
                    keys_of(cx, command),
                    state.checked,
                    state.enabled,
                )
            }
        }
    }

    /// Palette color is a label for the layer and its timeline track.
    /// Show the current color on the button itself, beside the arrow.
    fn palette_color_button(&mut self, ui: &Ui, rect: Rect, cx: &AppletContext<'_>, theme: &Theme) {
        let name = tr!("change-palette-color");
        let enabled = self.layer().is_some();
        let open = self.layer_palette.color_menu;
        let response = sue_wm::ui::toggle_button("layer-color-dropdown", "", open)
            .enabled(enabled)
            .show_at(ui, rect, theme);
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, open, &name));
        let side = Density::of(ui).icon();
        let gap = theme.space(Space::P4);
        let arrow = Rect::from_center_size(
            pos2(rect.right() - gap - side / 2.0, rect.center().y),
            egui::Vec2::splat(side),
        );
        sue_wm::icons::paint(ui.painter(), arrow, WmIcon::ChevronDown, theme.text);
        let swatch = Rect::from_center_size(
            pos2((rect.left() + arrow.left()) / 2.0, rect.center().y),
            egui::Vec2::splat(side),
        );
        let color = self
            .layer()
            .and_then(|id| doc::palette_color(&cx.world.arena, id));
        if let Some(color) = color {
            let [r, g, b] = crate::color::bytes(color.to_space(sue_core::ColorSpace::Srgb).rgb);
            ui.painter()
                .rect_filled(swatch, theme.radius(Radius::Xs), Color32::from_rgb(r, g, b));
        } else {
            ui.painter().line_segment(
                [swatch.left_bottom(), swatch.right_top()],
                Stroke::new(sue_wm::ui::hairline_width(), theme.text_muted()),
            );
        }
        ui.painter().rect_stroke(
            swatch,
            theme.radius(Radius::Xs),
            Stroke::new(sue_wm::ui::hairline_width(), theme.text_muted()),
            StrokeKind::Inside,
        );
        let help = tr!("layer-palette-color-hint");
        if tooltip(response, &Tip::new(&name).help(&help), theme).clicked() {
            self.layer_palette.color_menu = !open;
        }
    }

    /// The palette color, blend mode and opacity of the current layer.
    /// Leave the color menu in More when even the number hardly fits.
    fn blend_and_opacity(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        current: Option<&doc::LayerInfo>,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Option<Rect> {
        let arena = &cx.world.arena;
        let folder = current.is_some_and(|info| doc::is_folder(arena, info.id));
        let modes: &[BlendMode] = if folder {
            &BlendMode::FOLDER
        } else {
            &BlendMode::ALL
        };
        let names: Vec<String> = modes
            .iter()
            .map(|mode| sue_lang::translate("model", mode.label()))
            .collect();
        let blend = current.map_or(BlendMode::Normal, |info| info.style.blend);
        let mut chosen = modes.iter().position(|mode| *mode == blend).unwrap_or(0);
        let can_blend = current.is_some_and(|info| info.kind != LayerKind::Paper);
        let gap = theme.space(Space::P4);
        let density = if area.height() >= Density::Touch.control_height() {
            Density::Touch
        } else {
            Density::Compact
        };
        let controls = header(area, density, gap);
        let mut preview = None;
        let mut opacity = current.map_or(100.0, |info| f64::from(info.style.opacity) * 100.0);
        let (changed, number, slider) = density.scope(ui, |ui| {
            if let Some(color) = controls.color {
                self.palette_color_button(ui, color, cx, theme);
            }
            let label = tr!("blending-mode");
            let changed = sue_wm::ui::dropdown(
                ("sue-paint-blend", current.map(|info| info.id)),
                &mut chosen,
                &names,
            )
            .label(&label)
            .preview(&mut preview)
            .enabled(can_blend)
            .show_at(ui, controls.blend, theme)
            .changed();
            let dismissing =
                self.layer_palette.blend_was_open && ui.input(|i| i.pointer.any_pressed());
            let name = tr!("opacity");
            let number = sue_wm::ui::number_field(
                ("layer-opacity-percent", current.map(|info| info.id)),
                &mut opacity,
            )
            .label(&name)
            .range(0.0..=100.0)
            .step(1.0)
            .decimals(0)
            .suffix(&tr!("lt-percent"))
            .default_value(100.0)
            .enabled(current.is_some() && !dismissing)
            .show_at(ui, controls.number, theme);
            let help = tr!("layer-opacity-type-hint");
            let number = tooltip(number, &Tip::new(&name).help(&help), theme);
            let slider = controls.track.map(|track| {
                sue_wm::ui::slider("sue-paint-layer-opacity", &mut opacity, 0.0..=100.0)
                    .field(false)
                    .name(&name)
                    .decimals(0)
                    .default_value(100.0)
                    .enabled(current.is_some() && !dismissing)
                    .show_at(ui, track, theme)
            });
            (changed, number, slider)
        });
        self.layer_palette.blend_open = preview.is_some();
        self.layer_palette.blend_preview = current.and_then(|info| {
            let mode = *modes.get(preview?)?;
            (mode != blend).then_some((info.id, mode))
        });
        let Some(info) = current else {
            return controls.color;
        };
        // Confirming the preview can leave exactly the same pixels on
        // screen. Saving must still include this property change.
        if changed
            && let Some(mode) = modes.get(chosen)
            && Self::apply(cx, doc::set(info.id, picture::BLEND, mode.name()))
            && let Some(picture) = self.picture()
        {
            self.clean.insert(picture, u64::MAX);
        }
        let response = slider
            .as_ref()
            .filter(|bar| {
                bar.changed()
                    || bar.drag_stopped()
                    || bar.clicked()
                    || (bar.lost_focus() && !number.changed())
            })
            .unwrap_or(&number);
        self.live_property(
            cx,
            response,
            info.id,
            picture::OPACITY,
            Value::Float(opacity / 100.0),
        );
        controls.color
    }

    pub(crate) fn layer_panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let tabs = [
            (Palette::Layer.title(), Icon::Layers, true, None),
            tearable_with(Palette::LayerProperty, Icon::LayerProperty),
            tearable_with(Palette::History, Icon::History),
            tearable_with(Palette::Cels, Icon::Cel),
        ];
        let (body, tab) = self.torn_header(ui, rect, &tabs, self.layer_tab, theme);
        self.layer_tab = tab;
        let Some(picture_id) = self.picture() else {
            ui.painter().text(
                body.center(),
                Align2::CENTER_CENTER,
                tr!("no-canvas"),
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
            return;
        };
        let current = self.layer_info(&cx.world.arena);
        match self.layer_tab {
            1 => {
                let pad = theme.space(Space::P8);
                let mut inner = child(ui, body.shrink(pad), "layer-property");
                self.layer_property(&mut inner, current.as_ref(), cx, theme);
                return;
            }
            2 => {
                self.history_tab(ui, body, cx, theme);
                return;
            }
            3 => {
                self.cels_tab(ui, body, cx, theme);
                return;
            }
            _ => {}
        }
        let metrics = Metrics::of(theme);
        let control = Density::Compact.control_height();
        let edge = Density::Compact.padding();
        let top = Rect::from_min_size(
            body.min + egui::Vec2::splat(edge),
            egui::Vec2::new(body.width() - edge * 2.0, control),
        );
        let color = self.blend_and_opacity(ui, top, current.as_ref(), cx, theme);
        let (clicked, below) = Density::Compact.scope(ui, |ui| {
            self.palette_buttons(ui, body, top.bottom() + metrics.gap * 2.0, cx, theme)
        });
        if let Some(anchor) = color {
            self.layer_palette.buttons.push((anchor, "palette.color"));
        }
        let anchor = color.or_else(|| {
            self.layer_palette
                .buttons
                .iter()
                .find(|(_, command)| *command == "palette.color")
                .map(|(rect, _)| *rect)
        });
        if let Some(command) = clicked {
            self.palette_command(command, cx);
            return;
        }
        if let Some(anchor) = anchor {
            self.palette_color_menu(ui, anchor, cx, theme);
        }
        let ruler = self
            .layer_palette
            .buttons
            .iter()
            .find(|(_, command)| *command == "palette.ruler")
            .map(|(rect, _)| *rect);
        if let Some(anchor) = ruler {
            self.ruler_menu(ui, anchor, cx, theme);
        }
        // The search bar, then the list, top layer first.
        let mut list_top = below;
        ui.painter()
            .hline(body.x_range(), list_top, theme.hairline());
        let searched = Rect::from_min_max(pos2(body.left(), list_top), body.max);
        list_top += self.search_layer_bar(ui, searched, theme);
        let list = Rect::from_min_max(pos2(body.left(), list_top), body.max);
        let stack = doc::layers(&cx.world.arena, picture_id);
        let mut events = RowEvents {
            pointer: ui.ctx().pointer_latest_pos(),
            pointer_down: ui.input(|input| input.pointer.primary_down()),
            ..RowEvents::default()
        };
        if self.layer_palette.two_panes && list.height() > metrics.row * 2.0 {
            let middle = list.center().y;
            let upper = Rect::from_min_max(list.min, pos2(list.right(), middle));
            let lower = Rect::from_min_max(pos2(list.left(), middle), list.max);
            self.layer_rows(ui, upper, "upper", &stack, cx, theme, &mut events);
            ui.painter().hline(list.x_range(), middle, theme.hairline());
            self.layer_rows(ui, lower, "lower", &stack, cx, theme, &mut events);
        } else {
            self.layer_rows(ui, list, "one", &stack, cx, theme, &mut events);
        }
        self.drag_feedback(ui, &stack, events.target, theme);
        self.row_events(events, &stack, cx);
    }

    /// Runs a button of the palette: a command, or a switch of its own.
    fn palette_command(&mut self, command: &str, cx: &mut AppletContext<'_>) {
        match command {
            "palette.mask_link" => {
                if let Some(layer) = self.layer() {
                    let linked = doc::mask_linked(&cx.world.arena, layer);
                    if let Some(edit) = doc::set_mask_linked(&cx.world.arena, layer, !linked) {
                        Self::apply(cx, edit);
                    }
                }
            }
            "palette.color" => self.layer_palette.color_menu = !self.layer_palette.color_menu,
            "palette.ruler" => self.layer_palette.ruler_menu = !self.layer_palette.ruler_menu,
            "palette.two_panes" => self.layer_palette.two_panes = !self.layer_palette.two_panes,
            "palette.search" => {
                self.layer_palette.search = match self.layer_palette.search.take() {
                    Some(_) => None,
                    None => Some(SearchLayer::default()),
                };
            }
            _ => self.run(command, cx),
        }
    }

    /// The palette color menu under `anchor`: No Palette Color and each
    /// offered color, for the current and every picked layer.
    fn palette_color_menu(
        &mut self,
        ui: &Ui,
        anchor: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if !self.layer_palette.color_menu {
            return;
        }
        // The press opening the swatch is outside the popover. Let the
        // popover start listening for outside clicks on the next frame.
        if ui.input(|input| {
            input.pointer.any_click()
                && input
                    .pointer
                    .latest_pos()
                    .is_some_and(|p| anchor.contains(p))
        }) {
            ui.ctx().request_repaint();
            return;
        }
        let mut open = true;
        let mut chosen = None;
        let current = self
            .layer()
            .and_then(|layer| doc::palette_color(&cx.world.arena, layer));
        sue_wm::ui::popover(
            ui.ctx(),
            Id::unique("sue-paint-palette-color"),
            anchor,
            &mut open,
            theme,
            |ui| {
                let density = if anchor.height() >= Density::Touch.control_height() {
                    Density::Touch
                } else {
                    Density::Compact
                };
                ui.spacing_mut().item_spacing.y = theme.space(Space::P2);
                let width = theme.space(Space::P8) * 20.0;
                let options = std::iter::once(("none", None)).chain(
                    doc::PALETTE_COLORS
                        .iter()
                        .map(|(name, rgb)| (*name, Some(*rgb))),
                );
                for (name, rgb) in options {
                    let label = if rgb.is_some() {
                        sue_lang::text("paint", &format!("palette-color-{name}"))
                    } else {
                        tr!("no-palette-color")
                    };
                    let (rect, response) = ui
                        .allocate_exact_size(egui::Vec2::new(width, density.row()), Sense::click());
                    let on = rgb.map(|[r, g, b]| sue_core::Color::srgb8(r, g, b)) == current;
                    if response.hovered() || on {
                        ui.painter().rect_filled(
                            rect,
                            theme.radius(Radius::Sm),
                            if on {
                                theme.fill_selected()
                            } else {
                                theme.fill_hover()
                            },
                        );
                    }
                    let swatch = Rect::from_center_size(
                        pos2(rect.left() + density.row() / 2.0, rect.center().y),
                        egui::Vec2::splat(density.icon()),
                    );
                    let _ = match rgb {
                        Some([r, g, b]) => ui.painter().rect_filled(
                            swatch,
                            theme.radius(Radius::Xs),
                            Color32::from_rgb(r, g, b),
                        ),
                        None => ui.painter().rect_stroke(
                            swatch,
                            theme.radius(Radius::Xs),
                            theme.hairline(),
                            StrokeKind::Inside,
                        ),
                    };
                    ui.painter().text(
                        pos2(rect.left() + density.row(), rect.center().y),
                        Align2::LEFT_CENTER,
                        &label,
                        theme.text_font(TextRole::Body),
                        theme.text,
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, &label)
                    });
                    sue_wm::ui::focus_ring(ui, &response, theme.radius(Radius::Sm), theme);
                    if response.clicked() {
                        chosen = Some(name);
                    }
                }
            },
        );
        if let Some(name) = chosen {
            self.set_palette_color_named(cx, name);
            open = false;
        }
        self.layer_palette.color_menu = open;
    }

    /// The ruler menu under `anchor` (Clip Studio Paint's Set showing area
    /// of ruler): Show Ruler, then where the rulers show; a choice other
    /// than all layers links them to the current layer.
    fn ruler_menu(&mut self, ui: &Ui, anchor: Rect, cx: &mut AppletContext<'_>, theme: &Theme) {
        if !self.layer_palette.ruler_menu {
            return;
        }
        let Some(picture) = self.picture() else {
            return;
        };
        let mut open = true;
        let mut chosen = None;
        let mut show = false;
        let mut link: Option<&str> = None;
        let linked = [
            crate::rulers::layer_linked(&cx.world.arena, picture),
            crate::rulers::guides_linked(&cx.world.arena, picture),
        ];
        let now = crate::rulers::ShowRange::of(&cx.world.arena, picture);
        let showing = self.doc().is_some_and(|doc| doc.show_rulers);
        sue_wm::ui::popover(
            ui.ctx(),
            Id::unique("sue-paint-ruler-menu"),
            anchor,
            &mut open,
            theme,
            |ui| {
                let label = crate::commands::registry()
                    .label("layer.ruler.show")
                    .unwrap_or_default();
                if sue_wm::ui::checkbox("sue-paint-ruler-show", &label, showing)
                    .show(ui, theme)
                    .clicked()
                {
                    show = true;
                }
                sue_wm::ui::divider(ui, theme);
                for range in crate::rulers::ShowRange::ALL {
                    if sue_wm::ui::radio(
                        ("sue-paint-ruler-range", range.id()),
                        &range.label(),
                        range == now,
                    )
                    .show(ui, theme)
                    .clicked()
                    {
                        chosen = Some(range);
                    }
                }
                sue_wm::ui::divider(ui, theme);
                for (command, on) in [
                    ("layer.ruler.link_guide", linked[1]),
                    ("layer.ruler.link_layer", linked[0]),
                ] {
                    let label = crate::commands::registry()
                        .label(command)
                        .unwrap_or_default();
                    if sue_wm::ui::checkbox(("sue-paint-ruler-link", command), &label, on)
                        .show(ui, theme)
                        .clicked()
                    {
                        link = Some(command);
                    }
                }
            },
        );
        if show {
            self.run("layer.ruler.show", cx);
        }
        if let Some(command) = link {
            self.run(command, cx);
        }
        if let Some(range) = chosen {
            let layer = (range != crate::rulers::ShowRange::AllLayers)
                .then(|| self.layer())
                .flatten();
            Self::apply(cx, range.edit(picture, layer, &range.label()));
        }
        self.layer_palette.ruler_menu = open && chosen.is_none() && !show && link.is_none();
    }

    /// The rows of the list in `area`, scrolled on their own (`salt`).
    #[allow(clippy::too_many_arguments, reason = "one pane of the list")]
    #[expect(clippy::too_many_lines, reason = "one row and all it shows")]
    fn layer_rows(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        salt: &str,
        stack: &[doc::LayerInfo],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        events: &mut RowEvents,
    ) {
        let metrics = Metrics::of(theme);
        let mut list_ui = child(ui, area, &format!("layer-list-{salt}"));
        let menu = self.layer_row_menu();
        let search = self
            .layer_palette
            .search
            .clone()
            .filter(SearchLayer::is_active);
        let parent = self
            .layer()
            .filter(|_| search.is_none())
            .and_then(|id| folded_parent(&cx.world.arena, id));
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let sequence = self
            .picture()
            .and_then(|picture| crate::anim::timeline(&cx.world.arena, picture))
            .cloned();
        sue_wm::ui::ScrollView::vertical(("sue-paint-layers", salt)).show(
            &mut list_ui,
            theme,
            |ui| {
                // A row dragged to the list's top or bottom edge scrolls
                // the list, so it reaches a row that was out of sight.
                let pointer = ui.ctx().pointer_latest_pos();
                if self.layer_drag.is_some()
                    && let Some(at) = pointer
                    && area.x_range().contains(at.x)
                {
                    let step = (metrics.row * 0.4).round();
                    let reach = metrics.row * 0.75;
                    let pull = if (area.top() - reach..area.top() + reach).contains(&at.y) {
                        step
                    } else if (area.bottom() - reach..area.bottom() + reach).contains(&at.y) {
                        -step
                    } else {
                        0.0
                    };
                    if pull != 0.0 {
                        ui.scroll_with_delta(egui::Vec2::DOWN * pull);
                        ui.ctx().request_repaint();
                    }
                }
                let sweeping = self
                    .layer_palette
                    .eye_sweep
                    .as_ref()
                    .map(|sweep| (sweep.visible, eye_path(ui, area, sweep.last)));
                let (pressed, down) = ui.input(|input| {
                    (
                        input.pointer.primary_pressed(),
                        input.pointer.primary_down(),
                    )
                });
                // Each half of a gap belongs to its nearer row. One
                // pointer and one marker per pane, even at a shared edge.
                let between = ui.spacing().item_spacing.y / 2.;
                let dragging = self.layer_drag.and_then(|dragged| {
                    let at = ui.input(|input| input.pointer.interact_pos())?;
                    (area.contains(at)
                        && ui.clip_rect().contains(at)
                        && ui.ctx().layer_id_at(at) == Some(ui.layer_id()))
                    .then_some((dragged, at))
                });
                let mut mark: Option<drop_target::Mark> = None;
                let mut shown = 0_usize;
                for info in stack.iter().rev() {
                    let arena = &cx.world.arena;
                    let around = doc::folders_around(arena, info.id);
                    // Searching shows every match, wherever it is; else
                    // layers in a closed folder stay out of sight.
                    if let Some(search) = &search {
                        if !search.matches(arena, info.id) {
                            continue;
                        }
                    } else if around.iter().any(|folder| !doc::is_open(arena, *folder)) {
                        continue;
                    }
                    shown += 1;
                    let depth = if search.is_some() { 0 } else { around.len() };
                    // Studio's desktop dock supports layer drags. The touch
                    // sheet keeps swipe scrolling in its separate list.
                    let (full, response) = ui.allocate_exact_size(
                        egui::Vec2::new(ui.available_width(), metrics.row),
                        if Density::of(ui) != Density::Touch {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        },
                    );
                    if self.layer_palette.reveal == Some(info.id)
                        && self.sheet != Some(crate::phone::Sheet::Layers)
                    {
                        ui.scroll_to_rect_animation(
                            full,
                            Some(egui::Align::Center),
                            egui::style::ScrollAnimation::none(),
                        );
                        self.layer_palette.reveal = None;
                    }
                    if response.drag_started() {
                        events.dragging = Some(info.id);
                    }
                    if response.drag_stopped() {
                        events.dropped = Some(info.id);
                    }
                    // A search can show matching children at the same
                    // indent as their folder. Keep using their parents.
                    if let Some(mark) = &mut mark {
                        mark.include(full, &around);
                    }
                    // A row out of sight draws nothing and takes no
                    // pointer: a long list costs what shows of it. The
                    // dragged row and the one being renamed go on.
                    if !ui.is_rect_visible(full)
                        && self.layer_drag != Some(info.id)
                        && self.renaming.as_ref().is_none_or(|(id, _)| *id != info.id)
                    {
                        continue;
                    }
                    let is_folder = doc::is_folder(arena, info.id);
                    if let Some((dragged, at)) = dragging
                        && events.target.is_none()
                        && dragged != info.id
                        && full.expand2(egui::Vec2::DOWN * between).contains(at)
                    {
                        let row = drop_target::Row {
                            info,
                            parents: &around,
                            rect: full,
                        };
                        let target = row.target(self, arena, stack, dragged, at.y);
                        events.target = Some(target);
                        mark = drop_target::Mark::new(target, full, depth);
                    }
                    let chosen = Some(info.id) == self.layer();
                    let also = self.doc().is_some_and(|doc| doc.picked.contains(&info.id));
                    let painter = ui.painter().clone();
                    let fill = if chosen {
                        Some(theme.fill_selected())
                    } else if also {
                        Some(theme.fill_pressed())
                    } else if response.hovered() {
                        Some(theme.fill_hover())
                    } else {
                        None
                    };
                    if let Some(fill) = fill {
                        painter.rect_filled(full, CornerRadius::ZERO, fill);
                    }
                    // Secondary text and marks stay readable on the row's
                    // fill in every preset (4.5 to 1).
                    let muted =
                        fill.map_or_else(|| theme.text_muted(), |fill| theme.text_muted_on(fill));
                    painter.hline(full.x_range(), full.bottom(), theme.hairline());
                    // The row is a control of its own: Tab reaches it,
                    // Space or Enter picks it, and it is read by its name.
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::ListItem,
                            true,
                            chosen || also,
                            &info.name,
                        )
                    });
                    sue_wm::ui::focus_ring(ui, &response, theme.radius(Radius::Xs), theme);
                    let mid = full.center().y;
                    let cell = if area.width() >= 240.0 {
                        Density::Regular.icon_button()
                    } else {
                        metrics.cell
                    };
                    let target = egui::Vec2::new(cell, metrics.row - metrics.gap * 2.0);
                    // The palette color: the eye's and the box's cells
                    // tinted (only a label, the picture never shows it).
                    let tint = doc::palette_color(arena, info.id).map(|color| {
                        let [r, g, b] =
                            crate::color::bytes(color.to_space(sue_core::ColorSpace::Srgb).rgb);
                        Color32::from_rgb(r, g, b)
                    });
                    let lead = Rect::from_min_size(
                        pos2(full.left() + metrics.gap, full.top()),
                        egui::Vec2::new(cell * 2.0, metrics.row),
                    );
                    if let Some(tint) = tint {
                        painter.rect_filled(lead, CornerRadius::ZERO, tint.linear_multiply(TINT));
                    }
                    // Layer Settings, Display palette colors in parent
                    // folder: a folder's row shows the palette colors of
                    // what it holds, one chip each, at its right.
                    if is_folder
                        && cx
                            .rice()
                            .get_bool(crate::commands::PALETTE_IN_FOLDER)
                            .unwrap_or(false)
                    {
                        let side = (metrics.icon * 0.5).round().max(6.0);
                        let mut right = full.right() - metrics.pad;
                        for (name, color) in Self::palette_colors_inside(arena, info.id) {
                            let chip = Rect::from_min_size(
                                pos2(right - side, mid - side / 2.0),
                                egui::Vec2::splat(side),
                            );
                            painter.rect_filled(chip, theme.radius(Radius::Xs), color);
                            painter.rect_stroke(
                                chip,
                                theme.radius(Radius::Xs),
                                theme.hairline(),
                                StrokeKind::Inside,
                            );
                            let said = tr!("palette-color-inside", name = name.as_str());
                            ui.interact(
                                chip,
                                egui::Id::unique((
                                    "sue-paint-folder-palette",
                                    info.id.to_u128(),
                                    right as i64,
                                )),
                                Sense::hover(),
                            )
                            .widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Image, true, &said)
                            });
                            right -= side + metrics.gap;
                        }
                    }
                    // A draft layer: a dashed bar at the row's left edge.
                    if info.style.draft {
                        let edge = full.left() + metrics.gap;
                        painter.add(egui::Shape::dashed_line(
                            &[pos2(edge, full.top()), pos2(edge, full.bottom())],
                            Stroke::new(Theme::STRONG_STROKE, muted),
                            metrics.pad,
                            metrics.gap,
                        ));
                    }
                    // Visibility: in an animation folder only the cel now
                    // shown has its eye open.
                    let folder = doc::folder_of(arena, info.id)
                        .filter(|folder| crate::anim::is_animation_folder(arena, *folder));
                    let shown_cel = folder.zip(sequence.as_ref()).map(|(folder, sequence)| {
                        crate::anim::cels::shows_at(sequence, folder, info.id, frame)
                    });
                    let visible = shown_cel.unwrap_or(info.style.visible);
                    let eye = Rect::from_center_size(pos2(lead.left() + cell / 2.0, mid), target);
                    let eye_name = if visible {
                        tr!("hide-layer")
                    } else {
                        tr!("show-layer")
                    };
                    let button = sue_wm::ui::icon_button(
                        ("sue-paint-eye", info.id.to_u128()),
                        if visible { WmIcon::Eye } else { WmIcon::EyeOff },
                        &eye_name,
                    )
                    .min_icon_size(20.0);
                    let button = if visible { button } else { button.quiet() };
                    let eye_response = button.show_at(ui, eye, theme);
                    if shown_cel.is_none() {
                        let over = ui.rect_contains_pointer(eye);
                        // A docked eye can sweep down a full list on a tablet.
                        let desktop = Density::of(ui) != Density::Touch;
                        if desktop && pressed && over && eye_response.is_pointer_button_down_on() {
                            // A press shows or hides at once, and held
                            // it goes on over the eyes it is moved to.
                            events.sweep_from = Some((info.id, !info.style.visible));
                        } else if let Some((visible, path)) = &sweeping {
                            let crossed = path.iter().any(|&(a, b)| {
                                eye.contains(b)
                                    || (area.contains(a)
                                        && eye.x_range().contains(a.x)
                                        && eye.x_range().contains(b.x)
                                        && (a.y.min(b.y)..=a.y.max(b.y)).contains(&mid))
                            });
                            if ((down && over) || crossed) && info.style.visible != *visible {
                                events.swept.push(info.id);
                            }
                        } else if eye_response.clicked() {
                            // Space or Enter on the eye.
                            events.toggle = Some((info.id, !info.style.visible));
                        }
                    }
                    // The pen on the layer being edited, a box on the rest
                    // to pick several (a cel locked against keyframes shows
                    // a lock beside the pen).
                    let pick_cell =
                        Rect::from_center_size(pos2(lead.left() + cell * 1.5, mid), target);
                    if chosen {
                        sue_wm::icons::paint(
                            &painter,
                            Rect::from_center_size(
                                pick_cell.center(),
                                egui::Vec2::splat(metrics.icon),
                            ),
                            WmIcon::ToolPen,
                            theme.text,
                        );
                    } else {
                        let pick_name = tr!("pick-this-layer", name = info.name.as_str());
                        let check =
                            sue_wm::ui::checkbox(("sue-paint-pick", info.id.to_u128()), "", also)
                                .bare()
                                .show_at(ui, pick_cell, theme);
                        check.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::CheckBox, true, also, &pick_name)
                        });
                        if tooltip(
                            check,
                            &Tip::new(&pick_name).shortcut(&tr!("ctrl-click")),
                            theme,
                        )
                        .clicked()
                        {
                            events.also = Some(info.id);
                        }
                    }
                    let mut left = lead.right() + metrics.gap + depth as f32 * metrics.indent;
                    // A folder's open and close arrow and its picture, or
                    // the thumbnail.
                    let thumb =
                        Rect::from_min_size(pos2(left, full.top() + metrics.pad), metrics.thumb);
                    if is_folder {
                        let open = doc::is_open(arena, info.id);
                        let arrow = Rect::from_min_size(
                            pos2(left, mid - cell / 2.0),
                            egui::Vec2::splat(cell),
                        );
                        let arrow_name = if open {
                            tr!("close-the-folder")
                        } else if parent == Some(info.id) {
                            tr!("open-active-layer-folder", name = info.name.as_str())
                        } else {
                            tr!("open-the-folder")
                        };
                        if sue_wm::ui::icon_button(
                            ("sue-paint-fold", info.id.to_u128()),
                            if open {
                                WmIcon::ChevronDown
                            } else {
                                WmIcon::ChevronRight
                            },
                            &arrow_name,
                        )
                        .quiet()
                        .show_at(ui, arrow, theme)
                        .clicked()
                        {
                            events.fold = Some((info.id, !open));
                        }
                        let animation = crate::anim::is_animation_folder(arena, info.id);
                        let picture_rect = Rect::from_min_size(
                            pos2(arrow.right(), mid - metrics.folder / 2.0),
                            egui::Vec2::splat(metrics.folder),
                        );
                        sue_wm::icons::paint(
                            &painter,
                            picture_rect,
                            if animation {
                                WmIcon::AnimationFolder
                            } else {
                                WmIcon::Folder
                            },
                            theme.text,
                        );
                        if parent == Some(info.id) {
                            mark_active_folder(&painter, picture_rect, theme);
                        }
                        left = picture_rect.right() + metrics.wide;
                    } else {
                        self.layer_thumbnail(ui, thumb, info.id, info.revision, cx, theme);
                        left = thumb.right() + metrics.wide;
                        // Ctrl+click on the thumbnail: Selection from Layer. It
                        // takes a click only with Ctrl held, so a plain click
                        // picks the row as anywhere else on it.
                        let command = ui.input(|input| input.modifiers.command);
                        let thumb_response = ui.interact(
                            thumb,
                            Id::unique(("sue-paint-thumb", info.id.to_u128())),
                            if command {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        let select_name = crate::commands::registry()
                            .label("select.from_layer")
                            .unwrap_or_default();
                        if tooltip(
                            thumb_response,
                            &Tip::new(&select_name).shortcut(&tr!("ctrl-click")),
                            theme,
                        )
                        .clicked()
                            && command
                        {
                            events.select_from = Some(info.id);
                        }
                    }
                    let arena = &cx.world.arena;
                    // The mask beside the layer and the link between them.
                    if let Some(mask) = doc::mask_of(arena, info.id) {
                        let linked = doc::mask_linked(arena, info.id);
                        let link = Rect::from_center_size(
                            pos2(left + metrics.icon / 2.0, mid),
                            egui::Vec2::new(metrics.icon, cell),
                        );
                        let link_name = if linked {
                            tr!("unlink-mask-from-layer")
                        } else {
                            tr!("link-mask-to-layer")
                        };
                        if sue_wm::ui::icon_button(
                            ("sue-paint-mask-link", info.id.to_u128()),
                            WmIcon::Link,
                            &link_name,
                        )
                        .selected(linked)
                        .quiet()
                        .show_at(ui, link, theme)
                        .clicked()
                        {
                            events.link = Some((info.id, !linked));
                        }
                        let mask_rect = Rect::from_min_size(
                            pos2(link.right() + metrics.gap, thumb.top()),
                            metrics.thumb,
                        );
                        let revision = arena.get_by_id(mask).map_or(0, sue_core::Entity::revision);
                        self.layer_thumbnail(ui, mask_rect, mask, revision, cx, theme);
                        let on = doc::mask_on(&cx.world.arena, info.id);
                        if !on {
                            ui.painter()
                                .rect_filled(mask_rect, CornerRadius::ZERO, theme.scrim());
                        }
                        let editing = chosen && self.doc().is_some_and(|doc| doc.mask_edit);
                        if editing {
                            ui.painter().rect_stroke(
                                mask_rect,
                                theme.radius(Radius::Xs),
                                theme.selected_stroke(),
                                StrokeKind::Outside,
                            );
                        }
                        let mask_name = tr!("draw-mask-pen-shows-eraser-hides");
                        let mask_response = ui.interact(
                            mask_rect,
                            Id::unique(("sue-paint-mask", info.id.to_u128())),
                            Sense::click(),
                        );
                        mask_response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                true,
                                editing,
                                &mask_name,
                            )
                        });
                        sue_wm::ui::focus_ring(ui, &mask_response, theme.radius(Radius::Xs), theme);
                        if tooltip(mask_response, &Tip::new(&mask_name), theme).clicked() {
                            events.mask = Some(info.id);
                        }
                        left = mask_rect.right() + metrics.wide;
                    }
                    let arena = &cx.world.arena;
                    // The marks at the right end: the lock, the badges of
                    // effects that are on, keyframes. Each tells its name
                    // when the pointer rests on it.
                    let mut right = full.right() - metrics.pad;
                    let mut marks: Vec<(Rect, String)> = Vec::new();
                    let mut mark = |right: &mut f32, icon: WmIcon, color: Color32, name: String| {
                        let at = Rect::from_min_size(
                            pos2(*right - metrics.icon, mid - metrics.icon / 2.0),
                            egui::Vec2::splat(metrics.icon),
                        );
                        sue_wm::icons::paint(&painter, at, icon, color);
                        *right = at.left() - metrics.gap;
                        marks.push((at, name));
                        at
                    };
                    if info.locked {
                        mark(&mut right, WmIcon::Lock, muted, tr!("layer-mark-locked"));
                    }
                    if let Ok(entity) = arena.get_by_id(info.id) {
                        let effects = crate::effects::Effects::of(entity, 72.0);
                        if crate::anim::motion::keyframes_on(entity) {
                            let pen = mark(
                                &mut right,
                                WmIcon::ToolPen,
                                muted,
                                tr!("layer-mark-keyframes"),
                            );
                            let small = Rect::from_min_size(pen.center(), pen.size() / 2.0);
                            sue_wm::icons::paint(&painter, small, WmIcon::Lock, theme.text);
                        }
                        if effects.tone.is_some() {
                            mark(&mut right, WmIcon::Tone, muted, tr!("layer-mark-tone"));
                        }
                        if effects.border.is_some() {
                            mark(
                                &mut right,
                                WmIcon::BorderEffect,
                                muted,
                                tr!("layer-mark-border"),
                            );
                        }
                        if let Some(color) = effects.color {
                            // The layer color, and its sub color beside it.
                            let chips = [
                                (Some(color), tr!("layer-mark-color")),
                                (effects.sub_color, tr!("layer-mark-sub-color")),
                            ];
                            for (rgb, name) in chips.into_iter().rev() {
                                let Some(rgb) = rgb else {
                                    continue;
                                };
                                let [r, g, b] = crate::color::bytes(rgb);
                                let chip = Rect::from_min_size(
                                    pos2(right - metrics.icon / 2.0, mid - metrics.icon / 2.0),
                                    egui::Vec2::new(metrics.icon / 2.0, metrics.icon),
                                );
                                painter.rect_filled(
                                    chip,
                                    theme.radius(Radius::Xs),
                                    Color32::from_rgb(r, g, b),
                                );
                                painter.rect_stroke(
                                    chip,
                                    theme.radius(Radius::Xs),
                                    theme.hairline(),
                                    StrokeKind::Inside,
                                );
                                right = chip.left() - metrics.gap;
                                marks.push((chip, name));
                            }
                        }
                    }
                    if info.style.draft {
                        let edge = full.left() + metrics.gap;
                        marks.push((
                            Rect::from_min_max(
                                pos2(full.left(), full.top()),
                                pos2(edge + metrics.gap, full.bottom()),
                            ),
                            tr!("layer-mark-draft"),
                        ));
                    }
                    for (at, name) in marks {
                        let told = ui.interact(
                            at,
                            Id::unique(("sue-paint-layer-mark", info.id.to_u128(), name.as_str())),
                            Sense::hover(),
                        );
                        told.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Image, true, &name)
                        });
                        tooltip(told, &Tip::new(&name), theme);
                    }
                    // Text: the name, and under it the opacity and mode in
                    // the caption size; a paper layer has its name alone.
                    let paper = info.kind == LayerKind::Paper;
                    let width = (right - left).max(0.0);
                    let text_clip =
                        Rect::from_min_max(pos2(left, full.top()), pos2(right, full.bottom()));
                    if !paper {
                        let caption_line = format!(
                            "{} % {}",
                            sue_lang::number(f64::from(info.style.opacity) * 100.0, 0),
                            sue_lang::translate("model", info.style.blend.label())
                        );
                        painter.with_clip_rect(text_clip).text(
                            pos2(left, mid),
                            Align2::LEFT_TOP,
                            caption_line,
                            theme.text_font(TextRole::Caption),
                            muted,
                        );
                    }
                    let renaming = self
                        .renaming
                        .as_ref()
                        .filter(|(id, _)| *id == info.id)
                        .map(|(_, name)| name.clone());
                    if let Some(mut name) = renaming {
                        let field = Rect::from_center_size(
                            pos2(left + width / 2.0, mid),
                            egui::Vec2::new(width, Density::Compact.control_height()),
                        );
                        let edit = sue_wm::ui::text_field(
                            ("sue-paint-rename", info.id.to_u128()),
                            &mut name,
                        )
                        .label(&tr!("change-layer-name-ellipsis"))
                        .show_at(ui, field, theme);
                        // The field takes the keys once, as it opens, with
                        // the whole name selected for typing over; asking
                        // every frame would keep the focus through Enter,
                        // so the new name would never be taken. It asks
                        // once the double click that opened it is over: a
                        // press or release beside the field in the frame
                        // it asks would take the focus straight back.
                        let opened = Id::unique(("sue-paint-rename-opened", info.id.to_u128()));
                        let clicking = ui.input(|input| {
                            input.pointer.any_down() || input.pointer.any_released()
                        });
                        if !clicking
                            && !ui.data(|data| data.get_temp::<bool>(opened).unwrap_or(false))
                        {
                            ui.data_mut(|data| data.insert_temp(opened, true));
                            edit.request_focus();
                            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), edit.id) {
                                state.cursor.set_char_range(Some(
                                    egui::text::CCursorRange::select_all_str(&name),
                                ));
                                state.store(ui.ctx(), edit.id);
                            }
                        }
                        if edit.lost_focus() {
                            ui.data_mut(|data| data.remove::<bool>(opened));
                            events.rename = Some((
                                info.id,
                                name.clone(),
                                ui.input(|input| input.key_pressed(egui::Key::Escape)),
                            ));
                        }
                        self.renaming = Some((info.id, name));
                    } else {
                        // A rename that ended without the field letting go
                        // (Layer, Change Layer Name moved it to another
                        // layer) leaves no mark, so the next one takes the
                        // keys again.
                        let opened = Id::unique(("sue-paint-rename-opened", info.id.to_u128()));
                        ui.data_mut(|data| data.remove::<bool>(opened));
                        let arena = &cx.world.arena;
                        // An animation folder names the cel it shows now.
                        let shows = (is_folder && crate::anim::is_animation_folder(arena, info.id))
                            .then_some(sequence.as_ref())
                            .flatten()
                            .and_then(|sequence| {
                                let track = crate::anim::track_of(sequence, info.id)?;
                                crate::anim::cel_at(&sequence.tracks[track], sequence.rate, frame)
                            })
                            .and_then(|cel| arena.get_by_id(cel).ok())
                            .map(|cel| cel.name().to_owned());
                        let name = match (shows, doc::is_reference(arena, info.id)) {
                            (Some(cel), _) => {
                                tr!("folder-shows-cel", name = info.name.as_str(), cel = cel)
                            }
                            (None, true) => tr!("reference", name = info.name.as_str()),
                            _ if crate::three::is_3d(arena, info.id) => {
                                tr!("layer-3d-name", name = info.name.as_str())
                            }
                            _ => info.name.clone(),
                        };
                        let font = theme.text_font(TextRole::Body);
                        let (at, align) = if paper {
                            (
                                pos2(left, sue_wm::ui::cap_centered_top(mid, font.size)),
                                Align2::LEFT_TOP,
                            )
                        } else {
                            (pos2(left, mid), Align2::LEFT_BOTTOM)
                        };
                        let mut title = egui::text::LayoutJob::simple_singleline(
                            name.clone(),
                            font,
                            theme.text,
                        );
                        title.wrap = egui::text::TextWrapping::truncate_at_width(width);
                        let galley = painter.layout_job(title);
                        if galley.elided && ui.rect_contains_pointer(text_clip) {
                            tooltip(response.clone(), &Tip::new(&name), theme);
                        }
                        let origin = align.anchor_size(at, galley.size()).min;
                        painter
                            .with_clip_rect(text_clip)
                            .galley_with_override_text_color(
                                origin,
                                galley,
                                if visible { theme.text } else { muted },
                            );
                    }
                    if info.style.clip {
                        // Clipped to the layer below: a line down the left
                        // of its thumbnail.
                        let x = thumb.left() - metrics.gap;
                        painter.vline(
                            x,
                            full.shrink(metrics.pad).y_range(),
                            theme.selected_stroke(),
                        );
                    }
                    let arena = &cx.world.arena;
                    let correction = arena
                        .get_by_id(info.id)
                        .ok()
                        .filter(|entity| entity.class() == doc::CORRECTION)
                        .and_then(|entity| entity.property(doc::CORRECTION_FILTER))
                        .and_then(Value::as_str)
                        .and_then(|text| {
                            crate::filters::Filter::from_text(text)
                                .map(|filter| (filter, text.to_owned()))
                        });
                    let modifiers = ui.input(|input| input.modifiers);
                    if response.double_clicked()
                        && let Some((filter, text)) = correction
                    {
                        // A correction layer's settings, as Clip Studio Paint
                        // opens them on a double-click.
                        events.reopen = Some((info.id, filter, text));
                    } else if response.double_clicked() {
                        self.renaming = Some((info.id, info.name.clone()));
                    } else if response.clicked() && modifiers.shift {
                        events.range = Some(info.id);
                    } else if response.clicked() && modifiers.command {
                        // Ctrl+click picks more layers.
                        events.also = Some(info.id);
                    } else if response.secondary_clicked() && also {
                        // A right click on one of the picked layers keeps
                        // them all picked, so its list acts on every one.
                        events.current = Some(info.id);
                    } else if response.clicked() || response.secondary_clicked() {
                        events.pick = Some(info.id);
                        if let (Some(folder), Some(sequence)) = (folder, sequence.as_ref())
                            && let Some(track) = crate::anim::track_of(sequence, folder)
                            && let Some(start) =
                                crate::anim::cels::first_frame_of(sequence, track, info.id)
                        {
                            events.cel = Some((track, start));
                        }
                    }
                    let state = |command: &str| self.state(command, &Facts::of(cx));
                    response.context_menu(|ui| {
                        if let Some(command) = sue_wm::context_items(ui, &menu, &state) {
                            events.menu = Some(command);
                        }
                    });
                }
                if let Some(mark) = mark {
                    mark.paint(ui, between, &metrics, theme);
                }
                // A search that finds nothing says so, instead of an
                // empty list that looks like a picture with no layers.
                if shown == 0 && search.is_some() {
                    sue_wm::ui::empty_state(
                        ("sue-paint-search-none", salt),
                        &tr!("search-layer-none"),
                    )
                    .icon(WmIcon::Search)
                    .detail(&tr!("search-layer-none-detail"))
                    .show(ui, theme);
                }
            },
        );
    }

    /// The short list a right click on a layer opens, in Clip Studio
    /// Paint's order: making layers, then masks, rulers, settings and
    /// selections, then turning and merging.
    fn layer_row_menu(&self) -> Vec<sue_wm::MenuItem> {
        use sue_wm::MenuItem;
        let menus = crate::menus::menus();
        let all: Vec<&MenuItem> = menus.iter().flat_map(|menu| menu.items.iter()).collect();
        // The submenu of the menus that holds `command`.
        fn holding<'m>(items: &[&'m MenuItem], command: &str) -> Option<&'m MenuItem> {
            fn has(items: &[MenuItem], command: &str) -> bool {
                items.iter().any(|item| match item {
                    MenuItem::Action { command: found, .. } => found == command,
                    MenuItem::Sub { items, .. } => has(items, command),
                    MenuItem::Separator => false,
                })
            }
            items.iter().copied().find_map(|item| match item {
                MenuItem::Sub { items: inner, .. } if has(inner, command) => {
                    let children: Vec<&MenuItem> = inner.iter().collect();
                    holding(&children, command).or(Some(item))
                }
                _ => None,
            })
        }
        let action = |command: &str| {
            let label = crate::commands::registry()
                .label(command)
                .unwrap_or_else(|| command.to_owned());
            MenuItem::action(label, command)
        };
        let sub_of = |command: &str| holding(&all, command).cloned();
        let palette_colors = MenuItem::sub(
            tr!("change-palette-color"),
            std::iter::once(MenuItem::action(
                tr!("no-palette-color"),
                "layer.palette_color.none",
            ))
            .chain(doc::PALETTE_COLORS.iter().map(|(name, _)| {
                MenuItem::action(
                    sue_lang::text("paint", &format!("palette-color-{name}")),
                    format!("layer.palette_color.{name}"),
                )
            }))
            .collect(),
        );
        let mut items = vec![action("layer.new.raster_top")];
        items.extend(sub_of("layer.new.vector"));
        items.extend(sub_of("layer.correction.levels"));
        items.extend(
            [
                "layer.new.folder",
                "layer.folder_insert",
                "layer.ungroup",
                "layer.duplicate",
                "layer.delete",
            ]
            .map(action),
        );
        items.push(MenuItem::Separator);
        items.extend(sub_of("layer.link.paste"));
        items.extend(sub_of("layer.mask.apply"));
        items.extend(sub_of("layer.ruler.show"));
        items.extend(sub_of("layer.toggle.draft"));
        items.push(palette_colors);
        items.extend(sub_of("select.add_layer"));
        items.extend(["layer.rasterize", "layer.convert"].map(action));
        items.push(MenuItem::Separator);
        items.extend(
            [
                "layer.transfer_down",
                "layer.merge_down",
                "layer.merge_selected",
                "layer.merge_visible_here",
                "layer.merge_visible",
                "layer.flatten",
            ]
            .map(action),
        );
        items
    }

    /// The dragged name follows the pointer. Over a row it also names
    /// the proposed placement, or shows that the move is unavailable.
    fn drag_feedback(
        &self,
        ui: &Ui,
        stack: &[doc::LayerInfo],
        target: Option<drop_target::Target>,
        theme: &Theme,
    ) {
        let Some(dragged) = self.layer_drag else {
            return;
        };
        let Some(at) = ui.input(|input| input.pointer.interact_pos()) else {
            return;
        };
        let Some(info) = stack.iter().find(|info| info.id == dragged) else {
            return;
        };
        let metrics = Metrics::of(theme);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::unique("sue-paint-layer-ghost"),
        ));
        let takes = self
            .layer_palette
            .drop_targets
            .iter()
            .any(|(rect, _)| rect.contains(at));
        let over_button = self
            .layer_palette
            .buttons
            .iter()
            .any(|(rect, _)| rect.contains(at));
        let screen = ui.ctx().content_rect().shrink(metrics.pad);
        let line = |text, role| {
            let mut job =
                egui::text::LayoutJob::simple_singleline(text, theme.text_font(role), theme.text);
            let width = (screen.width() - metrics.wide).clamp(1., metrics.row * 7.);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width);
            painter.layout_job(job)
        };
        let galley = line(info.name.clone(), TextRole::Body);
        let caption = target
            .and_then(|target| target.caption(stack))
            .map(|text| line(text, TextRole::Caption));
        let mut size = galley.size();
        if let Some(label) = &caption {
            size.x = size.x.max(label.size().x);
            size.y += label.size().y + metrics.gap;
        }
        size += egui::Vec2::splat(metrics.wide);
        let ghost = drop_target::label_rect(screen, at, size, metrics.wide, target);
        painter.rect_filled(
            ghost,
            theme.radius(Radius::Sm),
            if target.is_some() {
                theme.surface(3)
            } else {
                theme.surface(3).linear_multiply(GHOST)
            },
        );
        let origin = ghost.min + egui::Vec2::splat(metrics.pad);
        if let Some(label) = caption {
            painter.galley(
                origin + egui::Vec2::DOWN * (galley.size().y + metrics.gap),
                label,
                theme.text,
            );
        }
        painter.galley(origin, galley, theme.text);
        if (over_button && !takes) || target == Some(drop_target::Target::Blocked) {
            let sign = Rect::from_center_size(at, egui::Vec2::splat(metrics.icon));
            sue_wm::icons::paint(&painter, sign, WmIcon::Cancel, theme.danger());
        }
    }

    /// Does what the rows asked for this frame.
    fn row_events(
        &mut self,
        events: RowEvents,
        stack: &[doc::LayerInfo],
        cx: &mut AppletContext<'_>,
    ) {
        if let Some(id) = events.pick
            && let Some(doc) = self.doc_mut()
        {
            if doc.layer != Some(id) {
                doc.mask_edit = false;
                doc.picked.clear();
            }
            doc.layer = Some(id);
        }
        if let Some(id) = events.current
            && let Some(doc) = self.doc_mut()
        {
            doc.picked.retain(|known| *known != id);
            if let Some(before) = doc.layer.replace(id) {
                doc.picked.push(before);
            }
            doc.mask_edit = false;
        }
        if let Some((track, frame)) = events.cel {
            if let Some(doc) = self.doc_mut() {
                doc.track = track;
            }
            self.go_to_frame(&cx.world.arena, i64::from(frame));
        }
        if let Some(id) = events.also
            && let Some(doc) = self.doc_mut()
            && doc.layer != Some(id)
        {
            if let Some(at) = doc.picked.iter().position(|known| *known == id) {
                doc.picked.remove(at);
            } else {
                doc.picked.push(id);
            }
        }
        if let Some(id) = events.range {
            self.pick_range(id, stack, &cx.world.arena);
        }
        if let Some(id) = events.select_from {
            if let Some(doc) = self.doc_mut() {
                doc.layer = Some(id);
                doc.picked.clear();
            }
            self.run("select.from_layer", cx);
        }
        if let Some((id, visible)) = events.toggle {
            // The eye of a picked layer shows or hides every picked one.
            let picked = self.picked_layers(&cx.world.arena);
            let ids = if picked.contains(&id) {
                picked
            } else {
                vec![id]
            };
            if let Some(edit) = doc::set_layers(&cx.world.arena, &ids, picture::VISIBLE, visible) {
                Self::apply(cx, edit);
            }
        }
        // An eye pressed, and the eyes the press is held over: each
        // layer changes at once, in place, and the sweep is recorded as
        // one step when the button is let go.
        let mut swept = events.swept.clone();
        if let Some((id, visible)) = events.sweep_from {
            self.end_eye_sweep(cx);
            self.layer_palette.eye_sweep = Some(EyeSweep {
                last: events.pointer,
                visible,
                old: Vec::new(),
            });
            let picked = self.picked_layers(&cx.world.arena);
            swept = if picked.contains(&id) {
                picked
            } else {
                vec![id]
            };
        }
        if let Some(sweep) = &mut self.layer_palette.eye_sweep {
            sweep.last = events.pointer;
            for id in swept {
                if sweep.old.iter().any(|(known, _)| *known == id) {
                    continue;
                }
                let Ok(entity) = cx.world.arena.get_by_id_mut(id) else {
                    continue;
                };
                sweep
                    .old
                    .push((id, entity.property(picture::VISIBLE).cloned()));
                entity
                    .properties_mut()
                    .set(picture::VISIBLE, Value::Bool(sweep.visible));
            }
        }
        if !events.pointer_down {
            self.end_eye_sweep(cx);
        }
        if let Some(command) = events.menu {
            self.run(&command, cx);
        }
        if let Some((id, open)) = events.fold {
            Self::apply(cx, doc::set(id, doc::OPEN, open));
        }
        if let Some((id, linked)) = events.link
            && let Some(edit) = doc::set_mask_linked(&cx.world.arena, id, linked)
        {
            Self::apply(cx, edit);
        }
        // A press on an eye moved over other eyes sweeps them: the row
        // under the eye is not dragged by it.
        if let Some(id) = events.dragging
            && self.layer_palette.eye_sweep.is_none()
        {
            self.layer_drag = Some(id);
        }
        if let Some(dragged) = events.dropped
            && self.layer_drag.take() == Some(dragged)
        {
            let recorded = cx.history.len();
            let unkeyed = self.unkeyed_cels(&cx.world.arena);
            let from = self
                .picture()
                .filter(|_| self.auto.recording.is_some())
                .and_then(|picture| {
                    crate::anim::sibling_position(&cx.world.arena, picture, dragged)
                });
            // Let go over a frame of the timeline: the layer is placed
            // there; anywhere else it moves in the stack.
            let placed = events
                .pointer
                .is_some_and(|at| self.place_dropped(dragged, at, cx));
            if !placed {
                self.drop_layer(
                    dragged,
                    events.target.and_then(drop_target::Target::placement),
                    events.pointer,
                    cx,
                );
            }
            // An Auto Action being recorded keeps where the layer went.
            if let Some(from) = from
                && cx.history.len() != recorded
            {
                self.record_layer_move(&cx.world.arena, dragged, from);
            }
            // A layer dragged out of an animation folder gets a track,
            // and one dragged into one a cel on its timeline.
            self.track_new_layers(cx, recorded);
            // An explicit timeline drop has already keyed its destination.
            // A drawing it displaced can now be unkeyed, but is not new.
            if !placed {
                self.cel_new_layers(cx, unkeyed.as_deref(), recorded);
            }
        }
        if let Some((id, filter, text)) = events.reopen {
            self.dialog = Some(crate::dialogs::Dialog::Correction(id, filter, text, false));
        }
        if let Some(id) = events.mask
            && let Some(doc) = self.doc_mut()
        {
            // The mask of the current layer toggles; another layer's mask
            // picks that layer with its mask.
            doc.mask_edit = doc.layer != Some(id) || !doc.mask_edit;
            doc.layer = Some(id);
        }
        if let Some((id, name, cancelled)) = events.rename {
            self.renaming = None;
            let name = name.trim().to_owned();
            let old = cx
                .world
                .arena
                .get_by_id(id)
                .map(|entity| entity.name().to_owned())
                .unwrap_or_default();
            if !cancelled && !name.is_empty() && name != old {
                Self::apply(cx, sue_core::txn::Rename::new(id, name));
            }
        }
    }

    /// Shift+click: every shown layer from the current one to `to` is
    /// picked.
    fn pick_range(&mut self, to: EntityId, stack: &[doc::LayerInfo], arena: &sue_core::Arena) {
        let search = self
            .layer_palette
            .search
            .clone()
            .filter(SearchLayer::is_active);
        let shown: Vec<EntityId> = stack
            .iter()
            .filter(|info| match &search {
                Some(search) => search.matches(arena, info.id),
                None => doc::folders_around(arena, info.id)
                    .iter()
                    .all(|folder| doc::is_open(arena, *folder)),
            })
            .map(|info| info.id)
            .collect();
        let Some(doc) = self.doc_mut() else {
            return;
        };
        let from = doc
            .layer
            .and_then(|layer| shown.iter().position(|id| *id == layer));
        let Some(end) = shown.iter().position(|id| *id == to) else {
            return;
        };
        let Some(start) = from else {
            doc.layer = Some(to);
            return;
        };
        let (low, high) = (start.min(end), start.max(end));
        doc.picked = shown[low..=high]
            .iter()
            .copied()
            .filter(|id| doc.layer != Some(*id))
            .collect();
    }

    /// The palette colors of the layers inside `folder`, each once, in
    /// the order they stand from the top, with their names.
    pub(crate) fn palette_colors_inside(
        arena: &sue_core::Arena,
        folder: EntityId,
    ) -> Vec<(String, Color32)> {
        let Some(picture) = sue_model::picture::picture_of(arena, folder) else {
            return Vec::new();
        };
        let mut out: Vec<(String, Color32)> = Vec::new();
        for info in doc::layers(arena, picture).into_iter().rev() {
            if !doc::folders_around(arena, info.id).contains(&folder) {
                continue;
            }
            let Some(color) = doc::palette_color(arena, info.id) else {
                continue;
            };
            let [r, g, b] = crate::color::bytes(color.to_space(sue_core::ColorSpace::Srgb).rgb);
            let shown = Color32::from_rgb(r, g, b);
            if out.iter().any(|(_, known)| *known == shown) {
                continue;
            }
            let name = doc::PALETTE_COLORS
                .iter()
                .find(|(_, of)| *of == [r, g, b])
                .and_then(|(name, _)| {
                    crate::commands::registry().label(&format!("layer.palette_color.{name}"))
                })
                .unwrap_or_else(|| format!("#{r:02x}{g:02x}{b:02x}"));
            out.push((name, shown));
        }
        out
    }

    /// A dragged layer let go: onto New Raster Layer it is copied, onto
    /// New Layer Folder it goes into a new folder, onto a folder in it,
    /// onto a layer right above it.
    fn drop_layer(
        &mut self,
        dragged: EntityId,
        onto: Option<(EntityId, DropPlace)>,
        at: Option<Pos2>,
        cx: &mut AppletContext<'_>,
    ) {
        // Let go over a light table of the Animation Cels palette: it is
        // registered there.
        if let Some(at) = at
            && self.register_dropped(dragged, at, cx)
        {
            return;
        }
        let target = at.and_then(|at| {
            self.layer_palette
                .drop_targets
                .iter()
                .find(|(rect, _)| rect.contains(at))
                .map(|(_, command)| *command)
        });
        // A picked layer brings every picked layer with it.
        let picked = self.picked_layers(&cx.world.arena);
        let several = picked.len() > 1 && picked.contains(&dragged);
        match target {
            Some(command) => {
                if !several && let Some(doc) = self.doc_mut() {
                    doc.layer = Some(dragged);
                    doc.picked.clear();
                }
                self.run(
                    if command == "layer.new" {
                        "layer.duplicate"
                    } else {
                        "layer.folder_insert"
                    },
                    cx,
                );
            }
            None => {
                let (Some(picture), Some(onto)) = (self.picture(), onto) else {
                    return;
                };
                let (onto, place) = onto;
                let moving = if several {
                    Self::outermost(&cx.world.arena, &picked)
                } else {
                    vec![dragged]
                };
                if !self.layer_drop_editable(&cx.world.arena, &moving, onto, place) {
                    return cx.fail(tr!("timeline-locked-rows"));
                }
                if let Some(edit) =
                    Self::drop_several(&cx.world.arena, picture, &moving, onto, place)
                {
                    Self::apply(cx, edit);
                }
            }
        }
    }

    /// Ends a sweep over the eyes: what it changed in place becomes one
    /// step to undo.
    pub(crate) fn end_eye_sweep(&mut self, cx: &mut AppletContext<'_>) {
        let Some(sweep) = self.layer_palette.eye_sweep.take() else {
            return;
        };
        if sweep.old.is_empty() {
            return;
        }
        let label = doc::label(picture::VISIBLE, &Value::Bool(sweep.visible));
        let mut edit = doc::Edit::new(label);
        for (id, old) in sweep.old {
            edit = edit.then(match old {
                Some(old) => sue_core::txn::SetProperty::new(id, picture::VISIBLE, old),
                None => sue_core::txn::SetProperty::remove(id, picture::VISIBLE),
            });
        }
        cx.record(sue_wm::ArenaEdit(edit));
    }

    /// The layers of `ids` (bottom first) that are not inside another of
    /// them: a picked folder goes with what it holds.
    fn outermost(arena: &sue_core::Arena, ids: &[EntityId]) -> Vec<EntityId> {
        ids.iter()
            .copied()
            .filter(|id| {
                !doc::folders_around(arena, *id)
                    .iter()
                    .any(|folder| ids.contains(folder))
            })
            .collect()
    }

    /// The one step that drops `moving` (bottom first) at `place` of the
    /// row of `onto`: right above or below a layer, or at the top inside
    /// a folder, in their order. Each layer's move is worked out on a
    /// copy of the arena (its pixels are shared, not copied) after the
    /// moves before it.
    fn drop_several(
        arena: &sue_core::Arena,
        picture: EntityId,
        moving: &[EntityId],
        onto: EntityId,
        place: DropPlace,
    ) -> Option<doc::Edit> {
        use sue_core::ReversibleTransaction;
        if let [only] = moving {
            return crate::anim::drop_layer_at(arena, picture, *only, onto, place);
        }
        // Above a row the top one goes first, so each next one lands
        // under it; below a layer and into a folder the bottom one goes
        // first, each next one landing over it.
        let mut order: Vec<EntityId> = moving.iter().copied().filter(|id| *id != onto).collect();
        if place == DropPlace::Above {
            order.reverse();
        }
        let mut scratch = arena.clone();
        let mut edit = doc::Edit::new(tr!("move-layer"));
        let mut any = false;
        for layer in order {
            let (Some(mut tried), Some(step)) = (
                crate::anim::drop_layer_at(&scratch, picture, layer, onto, place),
                crate::anim::drop_layer_at(&scratch, picture, layer, onto, place),
            ) else {
                continue;
            };
            tried.apply(&mut scratch).ok()?;
            edit = edit.then(step);
            any = true;
        }
        any.then_some(edit)
    }

    /// The thumbnail of the layer or mask `id` at `revision`, fitted into
    /// `rect` over the checkerboard of see-through pixels.
    fn layer_thumbnail(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        id: EntityId,
        revision: u64,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if crate::three::world::is_world(&cx.world.arena, id) {
            sue_wm::icons::paint(ui.painter(), rect, WmIcon::Film, theme.text);
            return;
        }
        let key = texture_key(id, 0x7448_554d_4253);
        let arena = &cx.world.arena;
        let entity = arena.get_by_id(id).ok();
        let material = entity.is_some_and(|entity| entity.class() == doc::MATERIAL_LAYER);
        let swatch = entity.and_then(doc::swatches::link);
        let revision = if material {
            use std::hash::{Hash, Hasher};

            let mut stamp = std::collections::hash_map::DefaultHasher::new();
            revision.hash(&mut stamp);
            if let Some(image) = doc::linked::image_id(arena, id)
                && let Ok(entity) = arena.get_by_id(image)
            {
                (image, entity.revision()).hash(&mut stamp);
            }
            stamp.finish()
        } else if let Some(swatch) = swatch {
            revision
                ^ doc::swatches::color(arena, swatch).map_or(u64::MAX, doc::swatches::color_stamp)
        } else {
            revision
        };
        if self
            .thumbs
            .get(&id)
            .is_none_or(|(known, _, _)| *known != revision)
        {
            if let Some((pixels, size)) = crate::composite::thumbnail(arena, id, [96, 72]) {
                self.thumbs.insert(id, (revision, pixels, size));
            } else {
                self.thumbs.remove(&id);
            }
        }
        let texture = self.thumbs.get(&id).and_then(|(revision, pixels, size)| {
            cx.textures.texture(key, *revision, *size, 4, pixels, false)
        });
        ui.painter().rect_filled(rect, 0.0, theme.void);
        if let Some(texture) = texture {
            let aspect = self
                .thumbs
                .get(&id)
                .map_or(4.0 / 3.0, |(_, _, [w, h])| *w as f32 / (*h).max(1) as f32);
            let size = if aspect > rect.width() / rect.height() {
                egui::vec2(rect.width(), rect.width() / aspect)
            } else {
                egui::vec2(rect.height() * aspect, rect.height())
            };
            let image = Rect::from_center_size(rect.center(), size);
            ui.painter().image(
                texture,
                image,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            ui.painter()
                .rect_stroke(image, 0.0, theme.hairline(), StrokeKind::Outside);
        }
        let linked = if material {
            doc::linked::source(arena, id)
                .map(|source| doc::linked::artwork(arena, source).is_some())
        } else {
            swatch.map(|swatch| doc::swatches::color(arena, swatch).is_some())
        };
        if let Some(available) = linked {
            let side = (rect.height() * 0.5).clamp(10.0, 16.0);
            let badge =
                Rect::from_min_size(rect.max - egui::Vec2::splat(side), egui::Vec2::splat(side));
            let color = if available {
                theme.text
            } else {
                theme.danger()
            };
            ui.painter().rect_filled(badge, 2.0, theme.void);
            sue_wm::icons::paint(ui.painter(), badge.shrink(1.0), WmIcon::Link, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_header_preserves_the_number_and_touch_targets_as_space_runs_out() {
        for density in [Density::Compact, Density::Touch] {
            let least = density.min_hit();
            for width in [132.0, 174.0, 208.0, 236.0, 284.0, 360.0, 560.0] {
                let area =
                    Rect::from_min_size(Pos2::ZERO, egui::vec2(width, density.control_height()));
                let layout = header(area, density, 4.0);
                let mut right = area.left();
                for rect in [
                    layout.color,
                    Some(layout.blend),
                    layout.track,
                    Some(layout.number),
                ]
                .into_iter()
                .flatten()
                {
                    assert!(rect.left() >= right, "{density:?} {width}: {rect:?}");
                    assert!(rect.width() >= least && rect.height() >= least);
                    right = rect.right();
                }
                assert_eq!(right, area.right());
                assert!(layout.number.width() >= density.number_box());
                if width >= 208. && density == Density::Compact {
                    assert!(layout.blend.width() >= 92., "{:?}", layout.blend);
                }
                if width >= 236.0 {
                    assert!(layout.color.is_some());
                }
                if width >= 360.0 {
                    assert!(layout.track.is_some());
                }
            }
        }
    }
}
