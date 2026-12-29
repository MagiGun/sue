//! Studio Mode, Sue Paint's fuller touch layout on phones and tablets,
//! closer to the desktop: a tool column at the left (the menu, swap with
//! the eraser, the pen, the lasso, the object tool, then size and opacity
//! on tall sliders and the color), a row of palettes and editing tools
//! along the bottom, a fullscreen toggle, and the edge key bar: Esc,
//! Ctrl, Shift, Alt, Space and seven keys of your own (T1 to T7, commands
//! kept in the rice).
//!
//! The keyboard button opens the shortcut keys in their own space.
//! A narrow, upright phone uses two rows. A wide display can also bring
//! the keys in from either side with an edge swipe. Pin keeps them in
//! place after running a custom command.
//!
//! What fingers do on the canvas is here too ([`Gestures`]): with Draw
//! with Fingers off, a finger moves the view and only the pen draws;
//! two fingers pan, pinch and turn the view as the settings allow.

mod pose;
mod timing;
mod workspace;

pub(crate) use pose::PoseKey;

use egui::{Align2, Color32, CornerRadius, Rect, Sense, TouchPhase, Ui, Vec2, pos2, vec2};
use sue_rice::{RiceDeclaration, RiceParameter, RiceSchema, RiceValue, SetRiceValue};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Space, TextRole, Tip};
use sue_wm::{AppletContext, Facts, ShellRequest, Theme};

use crate::mobile::bars::{self, EDIT, GLYPH, ROW, TARGET};
use crate::phone::Sheet;
use crate::studio::SuePaint;
use crate::tools::Tool;

/// How many keys of their own people have.
pub const CUSTOM_KEYS: usize = 7;
/// The commands T1 to T7 run at first.
pub const CUSTOM_DEFAULTS: [&str; CUSTOM_KEYS] = [
    "edit.undo",
    "edit.redo",
    "select.all",
    "select.none",
    "layer.new",
    "view.fit",
    "view.flip_h",
];

/// The rice key of Draw with Fingers: whether a finger on the canvas
/// draws with the tool (Clip Studio Paint's "Use tools with finger").
pub const FINGER_KEY: &str = "sue_paint.finger_draws";
/// The rice key of what a two-finger swipe does: `move` or `none`.
pub const SWIPE_KEY: &str = "sue_paint.two_finger_swipe";
/// The rice key of what a two-finger pinch does: `scale` or `none`.
pub const PINCH_KEY: &str = "sue_paint.two_finger_pinch";
/// The rice key of what turning two fingers does: `rotate` or `none`.
pub const ROTATE_KEY: &str = "sue_paint.two_finger_rotation";

/// A control can move between the tool column, bottom bar and menu.
/// Sheet and tool entries are not registry commands.
#[derive(Clone, Copy, Debug)]
enum Action {
    Panel(Sheet, Icon, &'static str),
    Command(&'static str),
    Pick(Tool, Icon, &'static str),
}

const SELECTION: [Action; 2] = [
    Action::Pick(Tool::Select, Icon::ToolSelectLasso, "studio-lasso"),
    Action::Pick(Tool::Operation, Icon::ToolOperation, "studio-object"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct StripFit {
    row: usize,
    selection: usize,
    pen_in_row: bool,
    timing: bool,
}

/// Wrap the modifier keys and shortcuts into columns in landscape.
/// Pinning removes precisely this much room from the drawing surface.
struct KeyGrid {
    width: f32,
    columns: usize,
    height: f32,
}

impl KeyGrid {
    const COUNT: usize = 5 + CUSTOM_KEYS + 3;

    fn new(area: Rect, widest: f32) -> Self {
        let max_rows = (((area.height() - 6.0) / (TARGET + 2.0)).floor() as usize).max(1);
        let columns = Self::COUNT.div_ceil(max_rows);
        let rows = Self::COUNT.div_ceil(columns) as f32;
        let width =
            (6.0 + columns as f32 * (widest + 2.0)).min((area.width() - TARGET * 2.0).max(0.0));
        Self {
            width,
            columns,
            height: ((area.height() - 6.0) / rows - 2.0).clamp(0.0, TARGET),
        }
    }

    fn slot(&self, bar: Rect, index: usize) -> Rect {
        let step = (self.width - 6.0).max(0.0) / self.columns as f32;
        let x = bar.left() + 4.0 + (index % self.columns) as f32 * step;
        let y = bar.top() + 4.0 + (index / self.columns) as f32 * (self.height + 2.0);
        Rect::from_min_size(pos2(x, y), vec2((step - 2.0).max(0.0), self.height))
    }
}

impl StripFit {
    fn new(row: Rect, column: Rect) -> Self {
        let tools = ((column.height() - 6.0) / (TARGET + 2.0)).floor() as usize;
        Self {
            row: (row.width() / TARGET).floor() as usize,
            selection: tools.saturating_sub(4).min(SELECTION.len()),
            pen_in_row: false,
            timing: false,
        }
    }

    fn actions(self) -> impl Iterator<Item = Action> {
        use Action::{Command, Panel};
        let mut panels = [
            Panel(
                Sheet::ToolSettings,
                Icon::PaletteToolProperty,
                "tool-settings",
            ),
            Panel(Sheet::Navigator, Icon::PaletteNavigator, "navigator"),
            Command(EDIT[0]),
            Command(EDIT[1]),
            Panel(Sheet::Layers, Icon::Layers, "layers-3"),
            Panel(Sheet::Palettes, Icon::LayoutStyle, "studio-all-palettes"),
            Panel(
                Sheet::Materials,
                Icon::PaletteMaterials,
                "start-manage-materials",
            ),
            Panel(Sheet::Reference, Icon::PaletteSubView, "simple-reference"),
            Panel(
                Sheet::LayerProperty,
                Icon::LayerProperty,
                "studio-layer-property",
            ),
            Panel(Sheet::Timeline, Icon::PaletteTimeline, "timeline"),
        ];
        // Keep timing one tap away on narrow animation canvases. Navigator
        // moves to the same overflow menu that would hold the timeline.
        if self.timing && self.row < panels.len() {
            panels.swap(1, 9);
        }
        panels
            .into_iter()
            .chain(
                self.pen_in_row
                    .then_some(Panel(Sheet::Tools, Icon::ToolPen, "simple-pens")),
            )
            .chain(SELECTION.into_iter().skip(self.selection))
            .chain(
                [
                    "select.all",
                    "edit.copy",
                    "edit.cut",
                    "edit.paste",
                    "file.timelapse.record",
                ]
                .map(Command),
            )
    }
}

/// How far a swipe goes in from an edge before it counts.
const SWIPE: Space = Space::P32;
/// How far in from an edge a swipe may start.
const EDGE: Space = Space::P12;
/// The rice key of custom key `index` (0 is T1).
#[must_use]
pub fn custom_key(index: usize) -> String {
    format!("sue_paint.custom_key_{}", index + 1)
}

/// What fingers do on the canvas, as the settings say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Gestures {
    /// A finger draws with the tool; off, it moves the view.
    pub(crate) finger_draws: bool,
    /// Two fingers moving together move the view.
    pub(crate) swipe: bool,
    /// Two fingers pinching zoom the view.
    pub(crate) pinch: bool,
    /// Two fingers turning turn the view.
    pub(crate) rotate: bool,
}

impl Gestures {
    /// The gestures as `rice` has them (each on when it is not set).
    #[must_use]
    pub(crate) fn of(rice: &RiceSchema) -> Self {
        let on = |key: &str| rice.get_str(key) != Some("none");
        Self {
            finger_draws: rice.get_bool(FINGER_KEY).unwrap_or(true),
            swipe: on(SWIPE_KEY),
            pinch: on(PINCH_KEY),
            rotate: on(ROTATE_KEY),
        }
    }
}

/// The settings of the touch gestures, for Settings and the rice file.
#[must_use]
pub(crate) fn declarations() -> Vec<RiceDeclaration> {
    let choice = |value: &str| RiceParameter::EnumChoice {
        value: value.to_owned(),
        options: vec![value.to_owned(), "none".to_owned()],
    };
    vec![
        RiceDeclaration::new(
            FINGER_KEY,
            RiceParameter::Bool { value: true },
            "A finger on the canvas draws with the tool; off, fingers only move, zoom and turn the view and the pen draws (Preferences, Touch gestures)",
        )
        .labeled("Draw with fingers"),
        RiceDeclaration::new(
            SWIPE_KEY,
            choice("move"),
            "What two fingers moving together on the canvas do (Preferences, Touch gestures)",
        )
        .labeled("Two-finger swipe"),
        RiceDeclaration::new(
            PINCH_KEY,
            choice("scale"),
            "What pinching two fingers on the canvas does (Preferences, Touch gestures)",
        )
        .labeled("Two-finger pinch"),
        RiceDeclaration::new(
            ROTATE_KEY,
            choice("rotate"),
            "What turning two fingers on the canvas does (Preferences, Touch gestures)",
        )
        .labeled("Two-finger rotation"),
    ]
}

/// Sets the switch `key` in the rice, so Settings shows it too.
pub(crate) fn set_bool(cx: &mut AppletContext<'_>, key: &str, on: bool) {
    if let Err(error) = cx.edit_rice(SetRiceValue::new(key, RiceValue::Bool(on))) {
        cx.fail(error.to_string());
    }
}

/// Use the system's tool identity whenever available. Android can
/// report the same force for a finger and a stylus. Only use the old
/// pressure fallback on a contact whose source is unknown.
#[must_use]
pub(crate) fn is_finger(id: u64, force: Option<f32>) -> bool {
    sue_platform::stylus::touch_is_pen(id).map_or(force.is_none(), |pen| !pen)
}

/// Where the edge key bar is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum KeyBar {
    /// Away: only its tab shows at the edge.
    #[default]
    Hidden,
    /// Open until a custom shortcut is used.
    Peek,
    /// Open until explicitly closed.
    Pinned,
}

/// The side of the canvas the edge key bar comes in from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Edge {
    Left,
    #[default]
    Right,
}

/// Studio Mode's state between frames, and what fingers are doing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Touch {
    /// A narrow Studio view presents the same desktop palettes one at a time.
    pub(crate) handheld: bool,
    /// Explicit layout choice for this session. None follows available space.
    pub(crate) docks: Option<bool>,
    /// A Window command can target a palette collapsed by the available
    /// width, even though the saved dock still puts it in a column.
    pub(crate) reveal: Option<crate::dock::Palette>,
    /// Active, fully visible tabs in the most recently rendered layout.
    pub(crate) visible: u32,
    /// The current document's action strip and its sheet.
    pub(crate) actions: Option<crate::launchers::touch::Band>,
    /// Simple Mode can leave both sliders to the brush sheet.
    pub(crate) hide_sliders: bool,
    /// The promoted preset to return to after erasing, across either touch layout.
    prior_brush: Option<(usize, egui::Id)>,
    /// What fit on this frame. The rest of the actions go into Menu.
    strip: StripFit,
    pub(crate) timeline_open: bool,
    /// Only the canvas shows.
    pub(crate) fullscreen: bool,
    /// The edge key bar.
    pub(crate) bar: KeyBar,
    /// The side it is on.
    pub(crate) edge: Edge,
    /// The modifier keys latched on, as if held.
    pub(crate) ctrl: bool,
    pub(crate) shift: bool,
    pub(crate) alt: bool,
    pub(crate) space: bool,
    /// The last safe workspace, used to invalidate grabs in old coordinates.
    pub(crate) room: Option<Rect>,
    /// A stylus explicitly identified by the host. Its contact owns the
    /// canvas until lift, even when the primary pointer is a resting hand.
    pub(crate) pen: Option<u64>,
    /// The touch the pointer follows is a finger, until a press on the
    /// canvas reads it.
    pub(crate) finger: bool,
    /// The finger, edge and starting coordinate of a shortcut bar swipe.
    swipe: Option<(u64, Edge, f32)>,
    /// Its press and the matching emulated pointer press belong to the bar.
    pub(crate) swipe_press: Option<egui::Pos2>,
}

impl Touch {
    /// The latched modifiers, to add to the keyboard's.
    #[must_use]
    pub(crate) fn modifiers(&self) -> egui::Modifiers {
        egui::Modifiers {
            alt: self.alt,
            ctrl: self.ctrl,
            shift: self.shift,
            mac_cmd: false,
            command: self.ctrl,
        }
    }

    /// Lets go of every latched key.
    pub(crate) fn release(&mut self) {
        self.ctrl = false;
        self.shift = false;
        self.alt = false;
        self.space = false;
    }

    pub(crate) fn cancel_swipe(&mut self) {
        self.swipe = None;
        self.swipe_press = None;
    }

    pub(crate) fn hide_keys(&mut self) {
        self.release();
        self.cancel_swipe();
        self.bar = KeyBar::Hidden;
    }

    /// A swipe in from `edge`: the bar comes in temporarily, a second
    /// swipe from the same side pins it, one from the other side moves
    /// it there.
    pub(crate) fn swiped_in(&mut self, edge: Edge) {
        self.bar = match self.bar {
            KeyBar::Peek if self.edge == edge => KeyBar::Pinned,
            KeyBar::Pinned => KeyBar::Pinned,
            _ => KeyBar::Peek,
        };
        self.edge = edge;
    }
}

/// The icon of `tool`, as the tool commands give it.
#[must_use]
pub(crate) fn tool_glyph(tool: Tool) -> Icon {
    let registry = crate::commands::registry();
    // The Frame Border tool's command is `tool.pick.frame`.
    let short = tool.id().split('_').next().unwrap_or_default();
    [
        format!("tool.pick.{}", tool.id()),
        format!("tool.pick.{short}"),
        format!("tool.{}", tool.id()),
    ]
    .iter()
    .filter_map(|name| registry.find(name))
    .find_map(|(command, _)| Icon::from_name(command.icon))
    .unwrap_or(Icon::ToolPen)
}

impl SuePaint {
    /// A touch on the canvas, after the canvas has counted it: the first
    /// finger down tells whether the pointer it moves is a finger. Once
    /// every touch has lifted, the pointer is no finger's any more, so a
    /// mouse press after a touch the canvas did not take still draws.
    pub(crate) fn touch_seen(&mut self, id: u64, phase: TouchPhase, force: Option<f32>) {
        match phase {
            TouchPhase::Start if self.touches.len() == 1 => {
                self.touch.finger = is_finger(id, force);
            }
            TouchPhase::End | TouchPhase::Cancel if self.touches.is_empty() => {
                self.touch.finger = false;
            }
            _ => {}
        }
    }

    /// A press on the canvas: `true` when it is a finger's and fingers do
    /// not draw, so the press moves the view instead of using the tool.
    pub(crate) fn finger_moves_view(&mut self, cx: &AppletContext<'_>) -> bool {
        std::mem::take(&mut self.touch.finger) && !Gestures::of(cx.rice()).finger_draws
    }

    /// A button at `rect` that runs `command`: its icon and name from the
    /// registry, grayed or lit as the command is now, with its keys in
    /// the tooltip. Returns `true` when it was pressed.
    pub(crate) fn touch_command_button(
        &self,
        ui: &Ui,
        rect: Rect,
        command: &str,
        facts: &Facts<'_>,
        theme: &Theme,
    ) -> bool {
        self.touch_command_caption(ui, rect, command, None, facts, theme)
    }

    /// An optional short caption keeps the command name, shortcut,
    /// enablement, check state and accessible role of the original control.
    pub(crate) fn touch_command_caption(
        &self,
        ui: &Ui,
        rect: Rect,
        command: &str,
        caption: Option<&str>,
        facts: &Facts<'_>,
        theme: &Theme,
    ) -> bool {
        let registry = crate::commands::registry();
        let icon = registry
            .find(command)
            .and_then(|(found, _)| Icon::from_name(found.icon))
            .unwrap_or(Icon::More);
        let name = registry.label(command).unwrap_or_default();
        let keys = self.keys_of(command);
        let state = self.state(command, facts);
        let mut button = ui::icon_button(("sue-paint-touch", command), icon, &name)
            .enabled(state.enabled)
            .min_icon_size(GLYPH)
            .shortcut(&keys);
        if let Some(label) = caption {
            button = button
                .strong_caption(label)
                .min_icon_size(theme.space(sue_wm::ui::Space::P24));
        }
        let finger_action;
        if let Some(on) = state.checked {
            button = button.selected(on);
            if command == "touch.finger_draws" {
                // This is a finger preference independent of the pen tool.
                finger_action = if on {
                    tr!("start-draw")
                } else {
                    tr!("drag-pan")
                };
                button = if facts.rice.get_str(crate::simple::MODE_KEY) == Some("studio") {
                    button.caption(&finger_action)
                } else {
                    let icon = if on { Icon::FingerDraw } else { Icon::ToolHand };
                    button.icon(icon).strong_caption(&finger_action)
                };
            }
        }
        button.show_at(ui, rect, theme).clicked()
    }

    /// The active drawing color in front of the other swatch. A slash
    /// identifies transparent paint even when the active paint is white.
    pub(crate) fn color_swatch(&mut self, ui: &Ui, rect: Rect, theme: &Theme) {
        let response = ui.interact(
            rect,
            ui.scope_id().with("sue-paint-touch-color"),
            Sense::click(),
        );
        self.paint_swatch(ui.painter(), rect, theme, response.hovered());
        ui::focus_ring(ui, &response, rect.width().min(rect.height()) / 2.0, theme);
        let name = tr!("color-2");
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &name));
        if ui::tooltip(response, &Tip::new(&name), theme).clicked() {
            self.toggle_sheet(Sheet::Color);
        }
    }

    /// Both touch layouts show the same colors, including transparent paint.
    pub(crate) fn paint_swatch(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        theme: &Theme,
        hovered: bool,
    ) {
        let side = rect.width().min(rect.height());
        let active = rect.center() - Vec2::splat(side) * 0.075;
        let other = rect.center() + Vec2::splat(side) * 0.17;
        let radius = side * 0.32;
        let secondary_radius = side * 0.24;
        let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let back = if self.sub_active { self.main } else { self.sub };
        painter.circle_filled(other, secondary_radius, color(back));
        painter.circle_stroke(other, secondary_radius, theme.hairline_active());
        painter.circle_filled(active, radius + theme.space(Space::P2), theme.panel);
        painter.circle_filled(
            active,
            radius,
            if self.transparent {
                theme.panel
            } else {
                color(self.drawing_color())
            },
        );
        if self.transparent {
            let offset = vec2(radius, -radius) * 0.7;
            painter.line_segment([active - offset, active + offset], (2.0, theme.text));
        }
        painter.circle_stroke(
            active,
            radius,
            if hovered {
                theme.focus_stroke()
            } else {
                theme.hairline_active()
            },
        );
    }

    pub(crate) fn studio_bar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if self.new_canvas.category.is_none() && self.touch.use_docks(ui.ctx().content_rect()) {
            self.workspace_header(ui, bar, cx, theme);
        } else if let Some(command) = self.touch_header(ui, bar, cx, theme, true) {
            self.run(&command, cx);
        }
    }

    pub(crate) fn studio_frame(
        &mut self,
        ui: &mut Ui,
        full: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if self.new_canvas.category.is_some() {
            return;
        }
        if !self.touch.handheld {
            self.workspace_body(ui, full, cx, theme);
            return;
        }
        let mut run = None;
        let mut area = full;
        let mut column = full;
        let mut bottom = full;
        let mut strip = None;
        if !self.touch.fullscreen {
            bottom.min.y = (full.bottom() - ROW).max(full.top());
            column.max = pos2((full.left() + ROW).min(full.right()), bottom.top());
            area = Rect::from_min_max(column.right_top(), bottom.right_top());
            strip = self.key_strip(Rect::from_min_max(full.min, bottom.right_top()));
            if let Some(keys) = strip {
                area.max.y = keys.top();
                column.max.y = keys.top();
            }
            let key_width = (bottom.width() / 7.).min(ROW);
            bottom.max.x -= key_width;
            self.touch.strip = StripFit::new(bottom, column);
            self.touch.strip.timing = self.timeline_on
                && self
                    .picture()
                    .is_some_and(|page| crate::anim::timeline(&cx.world.arena, page).is_some());
        }
        let time_room = self.touch.time_room(&mut area, &mut column);
        if time_room.is_some() {
            self.touch.strip.selection = StripFit::new(bottom, column).selection;
        } else if self.touch.timing_docked()
            && self.sheet.is_none()
            && self.touch.bar == KeyBar::Hidden
        {
            self.touch.timeline_open = false;
            self.sheet = Some(Sheet::Timeline);
        }
        let mut swipe = area;
        swipe.min.y = swipe.top().max(self.viewport.top());
        swipe.max.y = swipe.bottom().min(self.viewport.bottom());
        self.edge_swipes(ui, swipe, theme);
        let mut canvas = area;
        if self.touch.bar != KeyBar::Hidden && strip.is_none() {
            let width = Self::key_grid(ui, area, theme).width;
            match self.touch.edge {
                Edge::Left => canvas.min.x += width,
                Edge::Right => canvas.max.x -= width,
            }
        }
        // Tabs, status and scroll bars would consume more than a third of a
        // short phone's canvas. View and document actions stay in Menu.
        self.bare = self.touch.fullscreen || full.height() < 520.0 || full.width() < 600.0;
        let page_room = self.beside_palette(ui, canvas);
        self.canvas_area(ui, page_room, cx, theme);
        self.bare = false;
        if let Some(panel) = time_room {
            self.draw_time_room(ui, panel, cx, theme);
        }
        if !self.touch.fullscreen {
            let facts = Facts::of(cx);
            self.tool_column(ui, column, &facts, theme, &mut run);
            bars::band(ui, bottom, theme);
            let fit = self.touch.strip;
            let count = fit.actions().count().min(fit.row);
            for (index, action) in fit.actions().take(count).enumerate() {
                let rect = bars::slot(bottom, count, index);
                if index == 2 || index == 5 || index == 9 || index == 11 - fit.selection {
                    bars::divider(ui, rect, theme);
                }
                if self.action_button(ui, rect, action, &facts, theme) {
                    self.choose_action(action, &mut run);
                }
            }
        }
        if let Some(strip) = strip {
            self.key_strip_ui(ui, strip, cx, theme, &mut run);
        } else {
            self.key_bar_body(ui, area, cx, theme, &mut run);
        }
        if !self.touch.fullscreen {
            let cell = Rect::from_min_max(bottom.right_top(), full.max);
            bars::band(ui, cell, theme);
            bars::divider(ui, cell, theme);
            let open = self.touch.bar != KeyBar::Hidden;
            let name = if open && strip.is_some() {
                tr!("edge-key-bar-hide")
            } else {
                tr!("edge-key-bar")
            };
            if ui::icon_button("sue-paint-key-tab", Icon::Keyboard, &name)
                .selected(open)
                .min_icon_size(GLYPH)
                .shortcut(&self.keys_of("touch.key_bar"))
                .show_at(ui, bars::slot(cell, 1, 0), theme)
                .clicked()
            {
                if open {
                    self.touch.hide_keys();
                } else {
                    self.touch.bar = KeyBar::Peek;
                }
                ui.ctx().request_repaint();
            }
        }
        if let Some(sheet) = self.sheet {
            self.phone_sheet(ui, canvas, sheet, cx, theme, &mut run);
        }
        if let Some(command) = run {
            self.run(&command, cx);
        }
    }

    fn action_button(
        &self,
        ui: &Ui,
        rect: Rect,
        action: Action,
        facts: &Facts<'_>,
        theme: &Theme,
    ) -> bool {
        match action {
            Action::Panel(sheet, icon, name) => {
                ui::icon_button(("sue-paint-studio-sheet", sheet), icon, &tr!(name))
                    .selected(
                        self.sheet == Some(sheet)
                            || (sheet == Sheet::Timeline && self.touch.timing_docked()),
                    )
                    .min_icon_size(GLYPH)
                    .show_at(ui, rect, theme)
                    .clicked()
            }
            Action::Pick(picked, icon, name) => {
                ui::icon_button(("sue-paint-studio-tool", picked.id()), icon, &tr!(name))
                    .selected(self.toolbox.tool() == picked)
                    .enabled(picked.available())
                    .min_icon_size(GLYPH)
                    .show_at(ui, rect, theme)
                    .clicked()
            }
            Action::Command(command) => self.touch_command_button(ui, rect, command, facts, theme),
        }
    }

    fn choose_action(&mut self, action: Action, run: &mut Option<String>) {
        match action {
            Action::Panel(Sheet::Timeline, ..) if self.touch.strip.timing => {
                self.touch.hide_keys();
                self.touch.timeline_open = !self.touch.timeline_open;
                self.sheet = None;
                self.timeline_view.reveal_current();
            }
            Action::Panel(sheet, ..) => self.toggle_sheet(sheet),
            Action::Pick(tool, ..) => {
                self.remember_touch_brush();
                self.toolbox.pick(tool);
                self.sheet = None;
            }
            Action::Command(command) => {
                *run = Some(command.to_owned());
                self.sheet = None;
            }
        }
    }

    /// Buttons take their own space before allocating the pair of sliders.
    /// The color button is anchored to the foot of the column.
    fn tool_column(
        &mut self,
        ui: &mut Ui,
        column: Rect,
        facts: &Facts<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        ui.painter()
            .rect_filled(column, CornerRadius::ZERO, theme.panel);
        sue_wm::cover::cover(ui.ctx(), ui.layer_id(), column);
        ui.painter()
            .vline(column.right(), column.y_range(), theme.hairline());
        let rail = self.pose_rail(facts.arena, column);
        let layout = rail.as_ref().map(|rail| rail.fit);
        if let Some(fit) = layout {
            self.touch.strip.selection = fit.selection;
            self.touch.strip.pen_in_row = !fit.pen;
        }
        let (pad, gap) = if layout.is_some() {
            pose::Fit::spacing(column.height())
        } else {
            (4., 2.)
        };
        let button = ((column.height() - pad * 2.0 - gap * 3.0) / 4.0).clamp(0.0, TARGET);
        let x = column.center().x;
        let mut y = column.top() + pad;
        let mut next = |height: f32| {
            let rect = Rect::from_min_size(pos2(x - TARGET / 2.0, y), vec2(TARGET, height));
            y += height + gap;
            rect
        };
        let tool = self.toolbox.tool();
        let pen = if tool.paints() {
            tool
        } else {
            self.drawing_tool
        };
        if ui::icon_button("sue-paint-studio-menu", Icon::Menu, &tr!("menus-2"))
            .selected(self.sheet == Some(Sheet::Menu))
            .min_icon_size(GLYPH)
            .show_at(ui, next(button), theme)
            .clicked()
        {
            self.toggle_sheet(Sheet::Menu);
        }
        if layout.is_none_or(|fit| fit.swap)
            && ui::icon_button("sue-paint-studio-swap", Icon::Swap, &tr!("simple-swap"))
                .selected(tool == Tool::Eraser)
                .min_icon_size(GLYPH)
                .show_at(ui, next(button), theme)
                .clicked()
        {
            self.swap_eraser();
        }
        if layout.is_none_or(|fit| fit.pen)
            && ui::icon_button("sue-paint-studio-pen", tool_glyph(pen), &tr!("simple-pens"))
                .selected(tool == pen)
                .min_icon_size(GLYPH)
                .show_at(ui, next(button), theme)
                .clicked()
        {
            if tool == pen {
                self.toggle_sheet(Sheet::Tools);
            } else {
                self.toolbox.pick(pen);
            }
        }
        let count = self.touch.strip.selection;
        for action in SELECTION.into_iter().take(count) {
            if self.action_button(ui, next(button), action, facts, theme) {
                self.choose_action(action, &mut None);
            }
        }
        let color = Rect::from_center_size(
            pos2(x, column.bottom() - button / 2.0 - pad),
            vec2(TARGET, button),
        );
        if layout.is_none_or(|fit| fit.swatch) {
            self.color_swatch(ui, color, theme);
        }
        if let Some(rail) = rail {
            if let Some(command) = rail.show(ui, theme, || next(button)) {
                self.choose_action(Action::Command(command), run);
            }
            return;
        }
        let caption = theme.text_size(TextRole::Caption) * 2.0 + gap;
        let remaining = color.top() - column.top() - pad - (button + gap) * (3 + count) as f32;
        let lane = remaining / 2.0 - caption - 2.0 * gap;
        if lane < TARGET {
            if remaining >= button + gap
                && ui::icon_button(
                    "sue-paint-studio-size",
                    Icon::PaletteBrushSize,
                    &tr!("brush-size"),
                )
                .min_icon_size(GLYPH)
                .show_at(ui, next(button), theme)
                .clicked()
            {
                self.tool_tab = 2;
                self.sheet = Some(Sheet::ToolSettings);
            }
            return;
        }
        let sub = self.toolbox.current();
        let tip = &sub.tip;
        let mut size = f64::from(tip.size);
        let mut opacity = f64::from(tip.opacity) * 100.0;
        for (index, value) in [&mut size, &mut opacity].into_iter().enumerate() {
            let (name, text) = if index == 0 {
                (tr!("size-2"), format!("{:.1}\n{}", *value, tr!("px")))
            } else {
                (tr!("opacity"), format!("{:.0}\n%", *value))
            };
            let label = next(caption);
            ui.painter().text(
                label.center(),
                Align2::CENTER_CENTER,
                text,
                theme.text_font(TextRole::Caption),
                theme.text,
            );
            let slider = if index == 0 {
                ui::tall_slider(("sue-paint-studio-slider", index), value, 0.5..=1000.0)
                    .logarithmic()
                    .decimals(1)
            } else {
                ui::tall_slider(("sue-paint-studio-slider", index), value, 0.0..=100.0).fading()
            };
            let response = slider
                .label(&name)
                .enabled(!sub.locked)
                .show_at(ui, next(lane), theme);
            let _ = ui::tooltip(response, &Tip::new(&name), theme);
        }
        if let Some(sub) = self.toolbox.settings_mut() {
            sub.tip.size = size as f32;
            sub.tip.opacity = (opacity / 100.0) as f32;
        }
    }

    /// The palette may have been rearranged while erasing. Check the slot
    /// and preset before returning to a brush promoted out of its family.
    fn promoted_brush(slot: &crate::tools::ToolSlot) -> Option<egui::Id> {
        if slot.key.is_some() {
            return None;
        }
        let sub = slot.subs().get(slot.picked())?;
        Some(egui::Id::unique((
            "paint-touch-brush",
            &slot.name,
            sub.tool,
            &sub.name,
            sub.shared_brush.as_ref().map(|source| source.id),
        )))
    }

    pub(crate) fn remember_touch_brush(&mut self) {
        let tool = self.toolbox.tool();
        if tool != Tool::Eraser && tool.paints() {
            self.drawing_tool = tool;
            self.touch.prior_brush = Self::promoted_brush(self.toolbox.current_entry())
                .map(|id| (self.toolbox.current_slot(), id));
        }
    }

    /// Swaps the drawing tool for the eraser, and back.
    pub(crate) fn swap_eraser(&mut self) {
        if self.toolbox.tool() == Tool::Eraser {
            if let Some((at, id)) = self.touch.prior_brush.take()
                && self.toolbox.slots().get(at).and_then(Self::promoted_brush) == Some(id)
            {
                self.toolbox.pick_slot(at);
            } else {
                self.toolbox.pick(self.drawing_tool);
            }
        } else {
            self.remember_touch_brush();
            self.toolbox.pick(Tool::Eraser);
        }
    }

    /// The edge key bar's keys: what each says, as a key of the bar.
    fn key_labels() -> Vec<String> {
        let mut keys = vec![
            tr!("studio-key-esc"),
            tr!("studio-key-ctrl"),
            tr!("studio-key-shift"),
            tr!("studio-key-alt"),
            tr!("studio-key-space"),
        ];
        keys.extend((0..CUSTOM_KEYS).map(|index| format!("T{}", index + 1)));
        keys
    }

    fn key_grid(ui: &Ui, area: Rect, theme: &Theme) -> KeyGrid {
        let density = Density::Touch;
        let widest = Self::key_labels()
            .iter()
            .map(|label| {
                ui::button("sue-paint-key-measure", label)
                    .size(ui.painter(), theme, density)
                    .x
            })
            .fold(density.icon_button(), f32::max);
        KeyGrid::new(area, widest)
    }

    /// The side dock uses the same width removed from the drawing area.
    fn key_bar_body(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        if self.touch.bar == KeyBar::Hidden {
            return;
        }
        let grid = Self::key_grid(ui, area, theme);
        let width = grid.width;
        let bar = match self.touch.edge {
            Edge::Left => Rect::from_min_max(area.min, pos2(area.left() + width, area.bottom())),
            Edge::Right => Rect::from_min_max(pos2(area.right() - width, area.top()), area.max),
        };
        let keys = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        keys.painter()
            .rect_filled(bar, CornerRadius::ZERO, theme.panel);
        sue_wm::cover::cover(ui.ctx(), ui.layer_id(), bar);
        let inner = match self.touch.edge {
            Edge::Left => bar.right(),
            Edge::Right => bar.left(),
        };
        keys.painter().vline(inner, bar.y_range(), theme.hairline());
        // A swipe back out over the bar puts it away.
        let away = keys.interact(
            bar,
            keys.scope_id().with("sue-paint-key-bar"),
            Sense::drag(),
        );
        if away.drag_stopped() {
            let moved = away.drag_delta();
            let out = match self.touch.edge {
                Edge::Left => -moved.x,
                Edge::Right => moved.x,
            };
            if out > 0.0 {
                self.touch.hide_keys();
            }
        }
        if let (Some(from), Some(at)) = (
            ui.input(|input| input.pointer.press_origin()),
            away.interact_pointer_pos(),
        ) && away.dragged()
        {
            let out = match self.touch.edge {
                Edge::Left => from.x - at.x,
                Edge::Right => at.x - from.x,
            };
            if out >= theme.space(SWIPE) {
                self.touch.hide_keys();
                return;
            }
        }
        self.key_buttons(
            &keys,
            (0..KeyGrid::COUNT).map(|index| grid.slot(bar, index)),
            cx,
            theme,
            run,
        );
    }

    /// A narrow, tall screen keeps both rows of keys below the whole
    /// workspace, including the dock in a forced desktop layout.
    fn key_strip(&self, room: Rect) -> Option<Rect> {
        (self.touch.bar != KeyBar::Hidden && room.width() < 540. && room.height() >= 384. - ROW)
            .then(|| {
                Rect::from_min_max(
                    pos2(room.left(), room.bottom() - (2. * TARGET + 8.)),
                    room.max,
                )
            })
    }

    fn key_strip_ui(
        &mut self,
        ui: &Ui,
        strip: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        bars::band(ui, strip, theme);
        self.key_buttons(
            ui,
            (0..KeyGrid::COUNT).map(|index| {
                let (column, row) = match index {
                    0 => (0, 0),
                    1 => return Rect::NOTHING, // The keyboard button closes the strip.
                    2..=6 => (index - 1, 0),
                    7..=13 => (index - 7, 1),
                    _ => (6, 0),
                };
                let y = strip.top() + 4. + TARGET * row as f32;
                bars::slot(
                    Rect::from_min_max(pos2(strip.left(), y), pos2(strip.right(), y + TARGET)),
                    7,
                    column,
                )
            }),
            cx,
            theme,
            run,
        );
    }

    fn key_buttons(
        &mut self,
        keys: &Ui,
        mut slots: impl Iterator<Item = Rect>,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        let labels = Self::key_labels();
        let peek = self.touch.bar == KeyBar::Peek;
        let close_icon = match self.touch.edge {
            Edge::Left => Icon::ChevronLeft,
            Edge::Right => Icon::ChevronRight,
        };
        if let Some(rect) = slots.next()
            && ui::icon_button("sue-paint-key-pin", Icon::Pin, &tr!("edge-key-bar-pin"))
                .min_icon_size(GLYPH)
                .selected(!peek)
                .show_at(keys, rect, theme)
                .clicked()
        {
            self.touch.bar = if peek { KeyBar::Pinned } else { KeyBar::Peek };
        }
        if let Some(rect) = slots.next()
            && rect.is_positive()
            && ui::icon_button("sue-paint-key-close", close_icon, &tr!("edge-key-bar-hide"))
                .min_icon_size(GLYPH)
                .show_at(keys, rect, theme)
                .clicked()
        {
            self.touch.hide_keys();
        }
        for (index, label) in labels.iter().enumerate() {
            let Some(rect) = slots.next() else { break };
            let latched = match index {
                1 => Some(self.touch.ctrl),
                2 => Some(self.touch.shift),
                3 => Some(self.touch.alt),
                4 => Some(self.touch.space),
                _ => None,
            };
            let key = match latched {
                Some(on) => ui::toggle_button(("sue-paint-key", index), label, on),
                None => ui::button(("sue-paint-key", index), label),
            };
            let custom = index.checked_sub(5);
            let hint = custom
                .map(|custom| {
                    let command = self.custom_command(custom, cx);
                    crate::commands::registry()
                        .label(&command)
                        .unwrap_or(command)
                })
                .unwrap_or_default();
            let response = key.show_at(keys, rect, theme);
            let response = ui::tooltip(response, &Tip::new(label).help(&hint), theme);
            if response.clicked() {
                match index {
                    0 => self.touch_escape(cx),
                    1 => self.touch.ctrl = !self.touch.ctrl,
                    2 => self.touch.shift = !self.touch.shift,
                    3 => self.touch.alt = !self.touch.alt,
                    4 => self.touch.space = !self.touch.space,
                    _ => {
                        *run = custom.map(|custom| format!("touch.custom.{custom}"));
                        if peek {
                            self.touch.hide_keys();
                        }
                    }
                }
            }
        }
        if let Some(rect) = slots.next()
            && ui::icon_button(
                "sue-paint-key-settings",
                Icon::Settings,
                &tr!("edge-key-bar-choose"),
            )
            .min_icon_size(GLYPH)
            .show_at(keys, rect, theme)
            .clicked()
        {
            self.open_touch_settings(cx);
        }
    }

    /// Only a finger can claim an edge. Painting an invisible drag widget
    /// over the edge would also steal pen and mouse strokes from the canvas.
    fn edge_swipes(&mut self, ui: &Ui, canvas: Rect, theme: &Theme) {
        if ui.max_rect().width() < 540.
            || !canvas.is_positive()
            || !ui.is_enabled()
            || !ui.input(|input| input.focused)
            || self.sheet.is_some()
            || self.touch_popup()
            || self.dialog.is_some()
            || self.menubar.is_open()
            || self.files.dialog_open()
            || self.touch.pen.is_some()
            || !self.touches.is_empty()
        {
            self.touch.cancel_swipe();
            return;
        }
        if self.touch.swipe.is_none() {
            let start = ui.input(|input| {
                input.events.iter().find_map(|event| match *event {
                    egui::Event::Touch {
                        id,
                        phase: TouchPhase::Start,
                        pos,
                        force,
                        ..
                    } => Some((id.0, pos, force)),
                    _ => None,
                })
            });
            let Some((id, pos, force)) = start else {
                return;
            };
            let reach = theme.space(EDGE);
            let edge = if pos.x <= canvas.left() + reach {
                Edge::Left
            } else if pos.x >= canvas.right() - reach {
                Edge::Right
            } else {
                return;
            };
            let layer = ui.layer_id();
            if !canvas.contains(pos)
                || !is_finger(id, force)
                || (self.touch.bar == KeyBar::Pinned && self.touch.edge == edge)
                || ui
                    .ctx()
                    .layer_id_at(pos)
                    .is_some_and(|top| top != layer && top.order >= layer.order)
            {
                return;
            }
            self.touch.swipe = Some((id, edge, pos.x));
            self.touch.swipe_press = Some(pos);
            if ui.input(|i| i.pointer.primary_down() && i.pointer.press_origin() == Some(pos)) {
                // Keep the pointer emulated by this finger off dock dividers.
                ui.ctx()
                    .set_dragged_id(ui.scope_id().with("sue-paint-edge"));
            }
        }
        let Some((finger, edge, from)) = self.touch.swipe else {
            return;
        };
        let distance = theme.space(SWIPE);
        ui.input(|input| {
            for event in &input.events {
                let egui::Event::Touch { id, phase, pos, .. } = *event else {
                    continue;
                };
                if id.0 != finger {
                    continue;
                }
                let inward = match edge {
                    Edge::Left => pos.x - from,
                    Edge::Right => from - pos.x,
                };
                if phase != TouchPhase::Cancel && inward >= distance {
                    self.touch.swiped_in(edge);
                    self.touch.swipe = None;
                    break;
                }
                if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                    self.touch.swipe = None;
                    break;
                }
            }
        });
    }

    /// Opens Settings on Sue Paint's page, where the touch settings and
    /// the commands of T1 to T7 are.
    pub(crate) fn open_touch_settings(&mut self, cx: &mut AppletContext<'_>) {
        cx.request(ShellRequest::OpenSettings(Some(
            crate::studio::ID.to_owned(),
        )));
        self.sheet = None;
    }

    /// The command custom key `index` runs, as the rice has it.
    pub(crate) fn custom_command(&self, index: usize, cx: &AppletContext<'_>) -> String {
        cx.rice()
            .get_str(&custom_key(index))
            .map(str::trim)
            .filter(|command| !command.is_empty())
            .unwrap_or(CUSTOM_DEFAULTS.get(index).copied().unwrap_or(""))
            .to_owned()
    }

    /// Actions that would crowd the toolbar use the same state, icon
    /// and command here. Only the missing controls appear a second level in.
    fn toolbar_overflow(
        &mut self,
        ui: &mut Ui,
        cx: &AppletContext<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        let strip = self.touch.strip;
        let facts = Facts::of(cx);
        let actions = bars::extra_commands(ui, true)
            .iter()
            .copied()
            .map(Action::Command)
            .chain(strip.actions().skip(strip.row))
            .chain((self.docs.len() > 1).then_some(Action::Command("window.next_tab")))
            .chain(
                (ui.ctx().content_rect().width() < 8.0 * TARGET + ROW)
                    .then_some(Action::Command("view.fit")),
            );
        let mut actions = actions.peekable();
        if actions.peek().is_none() {
            return;
        }
        let count = (ui.available_width() / TARGET).floor().max(1.0) as usize;
        while actions.peek().is_some() {
            let width = ui.available_width();
            let (_, row) = ui.allocate_space(vec2(width, TARGET));
            for (index, action) in actions.by_ref().take(count).enumerate() {
                if self.action_button(ui, bars::slot(row, count, index), action, &facts, theme) {
                    self.choose_action(action, run);
                }
            }
        }
        ui::divider(ui, theme);
    }

    /// Studio Mode's Menu sheet: toolbar overflow, navigation and the
    /// full desktop menus.
    pub(crate) fn studio_menu(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        if self.touch.handheld {
            self.toolbar_overflow(ui, cx, theme, run);
        }
        self.studio_layout_choices(ui, theme);
        let rows = [
            (Icon::LayoutStyle, tr!("studio-to-simple")),
            (Icon::Plus, tr!("start-new-canvas")),
            (Icon::Home, tr!("studio-return-home")),
            (Icon::Settings, tr!("studio-app-settings")),
        ];
        for (index, (icon, title)) in rows.iter().enumerate() {
            if ui::list_row(("sue-paint-studio-menu", index), title)
                .icon(*icon)
                .show(ui, theme)
                .response
                .clicked()
            {
                match index {
                    2 => {
                        cx.request(ShellRequest::Hub);
                        self.sheet = None;
                    }
                    0 => {
                        self.touch.hide_keys();
                        self.menubar.close();
                        crate::simple::set_mode(cx, false);
                        self.sheet = None;
                    }
                    1 => {
                        self.new_canvas.category = Some(0);
                        self.sheet = None;
                    }
                    _ => self.open_touch_settings(cx),
                }
            }
        }
        ui::divider(ui, theme);
        self.menu_list(ui, cx, theme, run);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latched_keys_count_as_held_until_let_go() {
        let mut touch = Touch {
            ctrl: true,
            shift: true,
            space: true,
            ..Touch::default()
        };
        let held = touch.modifiers();
        assert!(held.ctrl && held.command && held.shift && !held.alt);
        touch.release();
        assert_eq!(touch.modifiers(), egui::Modifiers::NONE);
        assert!(!touch.space);
        assert_eq!(custom_key(0), "sue_paint.custom_key_1");
        assert_eq!(CUSTOM_DEFAULTS.len(), CUSTOM_KEYS);
    }

    #[test]
    fn a_swipe_brings_the_bar_in_see_through_and_a_second_pins_it() {
        let mut touch = Touch::default();
        assert_eq!(touch.bar, KeyBar::Hidden);
        touch.swiped_in(Edge::Left);
        assert_eq!((touch.bar, touch.edge), (KeyBar::Peek, Edge::Left));
        // From the other side: it moves there, still temporary.
        touch.swiped_in(Edge::Right);
        assert_eq!((touch.bar, touch.edge), (KeyBar::Peek, Edge::Right));
        touch.swiped_in(Edge::Right);
        assert_eq!((touch.bar, touch.edge), (KeyBar::Pinned, Edge::Right));
        touch.swiped_in(Edge::Right);
        assert_eq!(touch.bar, KeyBar::Pinned, "it stays pinned");
    }

    #[test]
    fn gestures_follow_the_settings_and_default_on() {
        let mut rice = RiceSchema::new();
        rice.register_all(&declarations()).unwrap();
        let all = Gestures::of(&rice);
        assert!(all.finger_draws && all.swipe && all.pinch && all.rotate);
        rice.set(FINGER_KEY, RiceValue::Bool(false)).unwrap();
        rice.set(PINCH_KEY, RiceValue::Text("none".to_owned()))
            .unwrap();
        let some = Gestures::of(&rice);
        assert!(!some.finger_draws && some.swipe && !some.pinch && some.rotate);
    }

    #[test]
    fn a_touch_with_force_is_the_pen_where_the_system_does_not_say() {
        assert!(is_finger(9_001, None));
        assert!(!is_finger(9_002, Some(0.4)));
        // The system's word wins over the force.
        sue_platform::stylus::mark_touch_for_test(9_003, false);
        assert!(is_finger(9_003, Some(0.4)));
        sue_platform::stylus::mark_touch_for_test(9_004, true);
        assert!(!is_finger(9_004, None));
        assert!(!is_finger(9_004, Some(0.4)));
        sue_platform::stylus::forget_for_test();
    }

    #[test]
    fn every_tool_has_an_icon_of_its_own_command() {
        for tool in Tool::ALL {
            let icon = tool_glyph(tool);
            assert!(
                icon.name().starts_with("tool-"),
                "{}: {}",
                tool.id(),
                icon.name()
            );
        }
        assert_eq!(tool_glyph(Tool::Pencil), Icon::ToolPencil);
        assert_eq!(tool_glyph(Tool::Frame), Icon::ToolFrame);
    }
}
