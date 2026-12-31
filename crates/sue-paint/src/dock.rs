//! Where Sue Paint's palettes sit, and how people move them, as in Clip
//! Studio Paint: docked in columns at the left and right of the canvas, in
//! the row across the top (the command bar's) or the row under the canvas
//! (the timeline's), stacked as tabs, floating over the canvas, popped out
//! into windows of their own, or collapsed to icons in a strip at the far
//! right. People drag a palette by its title bar, grip, tab or icon to
//! move it, tear a tab off a palette into a palette of its own, drag a
//! column's edge to make it wider (the tool palette grows more columns)
//! and the line between two palettes to share the room differently. When
//! the window is too narrow for every column, the widest collapse to icons
//! by themselves and come back when there is room.
//!
//! The layout itself (columns, groups, tabs, splitters, drop targets and
//! the lines it is kept as) is Sue's shared dock, [`sue_wm::dock`]; this
//! module says what Sue Paint's palettes are and draws them.

mod icons;
mod trail;

pub(crate) use trail::Trail;

use egui::{Id, Order, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use sue_wm::dock::{
    COLUMN_BAR, Column, DockPanel, Group, Holder, LaidGroup, LayoutStyle, STRIP, TAB_STRIP,
    TabFace, Target,
};
use sue_wm::icons::Icon as WmIcon;
use sue_wm::ui::{Density, MenuEvent, MenuRequest, MenuState, Space};
use sue_wm::{AppletContext, ItemState, MenuItem, Theme};

use crate::studio::{Panels, SuePaint};

use sue_wm::dock::Row;
pub(crate) use sue_wm::dock::Side;

/// Where every palette is.
pub(crate) type Dock = sue_wm::dock::DockLayout<Palette>;

/// Where everything goes this frame.
pub(crate) type Laid = sue_wm::dock::Laid<Palette>;

/// A palette people can dock, tab, float or collapse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Palette {
    /// The command bar.
    CommandBar,
    /// Quick Access: sets of buttons with their names.
    QuickAccess,
    /// The tool strip.
    Tools,
    /// Sub Tool and Tool Property.
    SubTool,
    /// The brush size presets.
    BrushSize,
    /// The color wheel and sliders.
    Color,
    /// The color set and history.
    ColorSet,
    /// The navigator and sub view.
    Navigator,
    /// The layers, their properties, history and animation cels.
    Layer,
    /// The materials.
    Material,
    /// The current layer's properties and effects.
    LayerProperty,
    /// The undo history.
    History,
    /// The light table and cel buttons.
    Cels,
    /// A picture to look at or pick colors from.
    SubView,
    /// Recorded steps to play again.
    AutoAction,
    /// Things kept to use again.
    ItemBank,
    /// The notes on the pictures (Review).
    Review,
    /// The pointer's place and the canvas's size.
    Info,
    /// The animation timeline.
    Timeline,
    /// Tool Property, torn off Sub Tool's tabs.
    ToolProperty,
    /// The brush size presets, torn off Sub Tool's tabs.
    BrushGrid,
    /// Color Slider, torn off the color wheel's tabs.
    ColorSlider,
    /// Intermediate Color, torn off the color wheel's tabs.
    Intermediate,
    /// Approximate Color, torn off the color wheel's tabs.
    Approximate,
    /// Shading Ramp: the colors to shade one color with.
    Ramp,
    /// Color History, torn off the color set's tabs.
    ColorHistory,
    /// Sub Tool Detail: every setting of the picked sub tool.
    SubToolDetail,
    /// The Audio Mixer: levels and pans of the timeline's sound.
    Mixer,
    /// The Node Compositor: what playback and exports make of the picture.
    Nodes,
    /// The Cut List: the cuts of an episode and how far each has come.
    Cuts,
}

/// The palettes the "Clip Studio" style keeps folded in the strip at the
/// right from the start: Clip Studio Paint's Material, then the ones it
/// does not show at first (Animation Cels, and Sue's own Tool Sliders).
pub(crate) const STRIP_PALETTES: [Palette; 4] = [
    Palette::QuickAccess,
    Palette::Material,
    Palette::Cels,
    Palette::BrushSize,
];

/// The six color palettes, tabs of one group in the "Clip Studio" style.
/// Shading Ramp joins them when it is asked for.
pub(crate) const COLOR_PALETTES: [Palette; 6] = [
    Palette::Color,
    Palette::ColorSlider,
    Palette::ColorSet,
    Palette::Intermediate,
    Palette::Approximate,
    Palette::ColorHistory,
];

const NAVIGATOR_TABS: [Palette; 4] = [
    Palette::Navigator,
    Palette::SubView,
    Palette::ItemBank,
    Palette::Info,
];
const LAYER_TABS: [Palette; 3] = [Palette::Layer, Palette::History, Palette::AutoAction];
const TOOL_WIDTH: f32 = 322.0;
const LAYER_WIDTH: f32 = 300.0;

/// A group of `tabs`, the first one showing.
fn tabs(tabs: &[Palette], weight: f32) -> Group<Palette> {
    Group {
        tabs: tabs.to_vec(),
        active: 0,
        weight,
    }
}

/// The "Clip Studio" layout style's arrangement, Clip Studio Paint's as
/// the tutorials show it: the command bar across the top; at the left the
/// Tool palette, then one column of Sub Tool, Tool Property, Brush Size
/// and the six color palettes as tabs; at the right Navigator with Sub
/// View, Item Bank and Information as tabs, Layer Property, and Layer
/// with History and Auto Action; the Timeline folded to an icon under
/// the canvas; Material and the rest as icons in the strip.
#[must_use]
pub(crate) fn classic_layout() -> Dock {
    let mut dock = Dock::empty();
    dock.top = vec![Group::one(Palette::CommandBar, 1.0)];
    dock.top_height = sue_wm::ui::COMMAND_BAR_HEIGHT;
    dock.left = vec![
        Column::of(&[(Palette::Tools, 1.0)], sue_wm::ui::TOOL_COLUMN_WIDTH),
        Column {
            groups: vec![
                // Sub Tool tall enough for five sub tools with their
                // sample strokes on a 900 point high window and six on a
                // 1080 one, nearer the seven Clip Studio Paint lists; Tool
                // Property its first rows, Opacity among them; Brush Size
                // two rows of sizes; the color wheel the rest.
                Group::one(Palette::SubTool, 0.285),
                Group::one(Palette::ToolProperty, 0.27),
                Group::one(Palette::BrushGrid, 0.165),
                tabs(&COLOR_PALETTES, 0.28),
            ],
            width: TOOL_WIDTH,
            manual_width: false,
            manual_heights: false,
        },
    ];
    dock.right = vec![Column {
        groups: vec![
            tabs(&NAVIGATOR_TABS, 0.3),
            Group::one(Palette::LayerProperty, 0.2),
            tabs(&LAYER_TABS, 0.5),
        ],
        width: LAYER_WIDTH,
        manual_width: false,
        manual_heights: false,
    }];
    dock.bottom = vec![Group::one(Palette::Timeline, 1.0)];
    dock.bottom_height = TIMELINE_HEIGHT;
    dock.row_folded[sue_wm::dock::Row::Bottom.index()] = true;
    dock.iconized = STRIP_PALETTES.to_vec();
    dock
}

/// The Timeline's height under the canvas until a person drags it: room
/// for the ruler, a folder's row of frames with its thumbnails and two
/// more tracks, as Clip Studio Paint's animation workspace gives it.
pub(crate) const TIMELINE_HEIGHT: f32 = 250.0;

/// Every palette.
const PALETTES: [Palette; 30] = [
    Palette::CommandBar,
    Palette::QuickAccess,
    Palette::Tools,
    Palette::SubTool,
    Palette::BrushSize,
    Palette::Color,
    Palette::ColorSet,
    Palette::Navigator,
    Palette::Layer,
    Palette::Material,
    Palette::LayerProperty,
    Palette::History,
    Palette::Cels,
    Palette::SubView,
    Palette::AutoAction,
    Palette::ItemBank,
    Palette::Review,
    Palette::Info,
    Palette::Timeline,
    Palette::ToolProperty,
    Palette::BrushGrid,
    Palette::ColorSlider,
    Palette::Intermediate,
    Palette::Approximate,
    Palette::Ramp,
    Palette::ColorHistory,
    Palette::SubToolDetail,
    Palette::Mixer,
    Palette::Nodes,
    Palette::Cuts,
];

/// The Window menu's commands that show each palette.
const WINDOW_COMMANDS: [(&str, Palette); 30] = [
    ("window.command_bar", Palette::CommandBar),
    ("window.quick_access", Palette::QuickAccess),
    ("window.tool", Palette::Tools),
    ("window.sub_tool", Palette::SubTool),
    ("window.tool_property", Palette::ToolProperty),
    ("window.brush_size", Palette::BrushSize),
    ("window.color_wheel", Palette::Color),
    ("window.color_set", Palette::ColorSet),
    ("window.navigator", Palette::Navigator),
    ("window.layer", Palette::Layer),
    ("window.timeline", Palette::Timeline),
    ("window.brush_grid", Palette::BrushGrid),
    ("window.color_slider", Palette::ColorSlider),
    ("window.intermediate", Palette::Intermediate),
    ("window.approximate", Palette::Approximate),
    ("window.shading_ramp", Palette::Ramp),
    ("window.color_history", Palette::ColorHistory),
    ("window.sub_tool_detail", Palette::SubToolDetail),
    ("window.material", Palette::Material),
    ("window.sub_view", Palette::SubView),
    ("window.layer_property", Palette::LayerProperty),
    ("window.history", Palette::History),
    ("window.cels", Palette::Cels),
    ("window.auto_actions", Palette::AutoAction),
    ("window.item_bank", Palette::ItemBank),
    ("window.review", Palette::Review),
    ("window.info", Palette::Info),
    ("window.audio_mixer", Palette::Mixer),
    ("window.nodes", Palette::Nodes),
    ("window.cuts", Palette::Cuts),
];

impl Palette {
    /// What its window and icon are called.
    pub fn title(self) -> String {
        match self {
            Self::CommandBar => tr!("command-bar"),
            Self::QuickAccess => tr!("quick-access"),
            Self::Tools => tr!("tool"),
            Self::SubTool => tr!("sub-tool"),
            Self::BrushSize => tr!("tool-sliders"),
            Self::Color => tr!("color-wheel"),
            Self::ColorSet => tr!("color-set"),
            Self::Navigator => tr!("navigator"),
            Self::Layer => tr!("layer-2"),
            Self::Material => tr!("material"),
            Self::LayerProperty => tr!("layer-property"),
            Self::History => tr!("history"),
            Self::Cels => tr!("animation-cels"),
            Self::SubView => tr!("sub-view"),
            Self::AutoAction => tr!("auto-actions"),
            Self::ItemBank => tr!("item-bank"),
            Self::Review => tr!("review-notes"),
            Self::Info => tr!("info"),
            Self::Timeline => tr!("timeline"),
            Self::ToolProperty => tr!("tool-settings"),
            Self::BrushGrid => tr!("brush-size"),
            Self::ColorSlider => tr!("color-slider"),
            Self::Intermediate => tr!("intermediate-color"),
            Self::Approximate => tr!("approximate-color"),
            Self::Ramp => tr!("shading-ramp"),
            Self::ColorHistory => tr!("color-history"),
            Self::SubToolDetail => tr!("sub-tool-detail"),
            Self::Mixer => tr!("audio-mixer"),
            Self::Nodes => tr!("node-compositor"),
            Self::Cuts => tr!("cuts-title"),
        }
    }

    /// The Window menu switch that belongs to this palette alone, if it
    /// has one; the rest are always on in the menu and close by leaving
    /// the layout instead.
    fn switch(self, panels: &mut Panels) -> Option<&mut bool> {
        let flag = match self {
            Self::CommandBar => &mut panels.command_bar,
            Self::Tools => &mut panels.tool,
            Self::SubTool => &mut panels.sub_tool,
            Self::ToolProperty => &mut panels.tool_property,
            Self::BrushSize => &mut panels.brush_size,
            Self::Color => &mut panels.color,
            Self::ColorSet => &mut panels.color_set,
            Self::Navigator => &mut panels.navigator,
            Self::Layer => &mut panels.layer,
            Self::Timeline => &mut panels.timeline,
            _ => return None,
        };
        Some(flag)
    }

    /// `true` when the Window menu shows it.
    pub fn shown(self, panels: &Panels) -> bool {
        let mut scratch = *panels;
        self.switch(&mut scratch).is_none_or(|on| *on)
    }

    /// The palette a Window menu command shows, or hides when it shows:
    /// every palette is one of its own, opened as itself.
    pub fn of_window_command(command: &str) -> Option<Self> {
        WINDOW_COMMANDS
            .iter()
            .find(|(found, _)| *found == command)
            .map(|(_, palette)| *palette)
    }

    /// Its icon from Sue's icon set (so an icon pack replaces it): the
    /// icon of the Window menu command that shows it.
    pub fn symbol(self) -> WmIcon {
        self.window_command()
            .and_then(|command| crate::commands::registry().find(command))
            .and_then(|(command, _)| WmIcon::from_name(command.icon))
            .unwrap_or(WmIcon::Info)
    }

    /// The Window menu command that shows it.
    pub fn window_command(self) -> Option<&'static str> {
        WINDOW_COMMANDS
            .iter()
            .find(|(_, palette)| *palette == self)
            .map(|(command, _)| *command)
    }

    /// The palette's own commands, at the top of its menu (the menu at the
    /// top left of its header), before where it docks and "Hide X
    /// Palette". Each palette's owner fills in its own list.
    pub fn menu_commands(self) -> &'static [&'static str] {
        match self {
            Self::Layer => &[
                "layer.new",
                "layer.new.vector",
                "layer.new.folder",
                "layer.duplicate",
                "layer.delete",
                "layer.rename",
                "layer.properties",
            ],
            Self::CommandBar => &["file.command_bar"],
            Self::QuickAccess => &crate::panels::QUICK_ACCESS_COMMANDS,
            // The Timeline palette's owner keeps its list.
            Self::Timeline => crate::panels::timeline::MENU,
            Self::Navigator => &crate::panels::NAVIGATOR_COMMANDS,
            Self::SubView => &crate::panels::SUB_VIEW_COMMANDS,
            Self::Info => &crate::panels::INFO_COMMANDS,
            Self::ItemBank => &crate::panels::ITEM_BANK_COMMANDS,
            Self::AutoAction => &crate::panels::AUTO_ACTION_COMMANDS,
            Self::Material => &crate::panels::MATERIAL_COMMANDS,
            Self::Tools => crate::panels::TOOL_MENU,
            Self::SubTool => crate::panels::SUB_TOOL_MENU,
            Self::ToolProperty | Self::SubToolDetail => crate::panels::PROPERTY_MENU,
            _ => &[],
        }
    }

    /// A palette laid out along a row rather than down a column: the
    /// command bar or the tool palette, in the top or bottom row (wider
    /// than tall).
    pub(crate) fn sideways(self, body: Rect) -> bool {
        (self == Self::CommandBar || self.fixed_width().is_some())
            && body.width() > body.height() * 1.3
    }
}

impl DockPanel for Palette {
    fn all() -> &'static [Self] {
        &PALETTES
    }

    fn key(self) -> &'static str {
        match self {
            Self::CommandBar => "command_bar",
            Self::QuickAccess => "quick_access",
            Self::Tools => "tool",
            Self::SubTool => "sub_tool",
            Self::BrushSize => "brush_size",
            Self::Color => "color",
            Self::ColorSet => "color_set",
            Self::Navigator => "navigator",
            Self::Layer => "layer",
            Self::Material => "material",
            Self::LayerProperty => "layer_property",
            Self::History => "history",
            Self::Cels => "animation_cels",
            Self::SubView => "sub_view",
            Self::AutoAction => "auto_action",
            Self::ItemBank => "item_bank",
            Self::Review => "review",
            Self::Info => "info",
            Self::Timeline => "timeline",
            Self::ToolProperty => "tool_property",
            Self::BrushGrid => "brush_grid",
            Self::ColorSlider => "color_slider",
            Self::Intermediate => "intermediate_color",
            Self::Approximate => "approximate_color",
            Self::Ramp => "shading_ramp",
            Self::ColorHistory => "color_history",
            Self::SubToolDetail => "sub_tool_detail",
            Self::Mixer => "audio_mixer",
            Self::Nodes => "node_compositor",
            Self::Cuts => "cut_list",
        }
    }

    /// Its key, or (in layouts saved before keys) its title.
    fn named(text: &str) -> Option<Self> {
        PALETTES
            .into_iter()
            .find(|palette| palette.key() == text)
            .or_else(|| PALETTES.into_iter().find(|palette| palette.title() == text))
    }

    fn fixed_width(self) -> Option<f32> {
        match self {
            Self::Tools => Some(sue_wm::ui::TOOL_COLUMN_WIDTH),
            Self::BrushSize => Some(86.0),
            _ => None,
        }
    }

    /// Sub Tool Detail, the Audio Mixer, the Node Compositor, the Cut List
    /// and Review are nowhere until they are opened (Tool Property's
    /// wrench, the Animation menu, Window), and then float beside the
    /// palettes. Shading Ramp is too, and joins the color palettes.
    fn optional(self) -> bool {
        matches!(
            self,
            Self::SubToolDetail
                | Self::Mixer
                | Self::Nodes
                | Self::Cuts
                | Self::Review
                | Self::Ramp
        )
    }

    /// The command bar in a column of its own is as narrow as the tool
    /// column, its buttons one under another.
    fn column_width(self) -> f32 {
        match self {
            Self::CommandBar => sue_wm::ui::TOOL_COLUMN_WIDTH,
            _ => self.fixed_width().unwrap_or(260.0),
        }
    }

    /// Below 1440 points the two stock columns share the shortfall so
    /// the canvas keeps its width while they can spare it. Leave room
    /// for the settings and the nine layer actions. The dock calls this
    /// only for columns whose width nobody has set by hand.
    fn fitted_column_width(column: &Column<Self>, room: f32) -> f32 {
        if room >= 1440.0 {
            return column.width;
        }
        let short = (1440.0 - room) * 0.5;
        // Tearing off a tab or moving it across the canvas must not
        // change both columns' widths. Only columns at their stock
        // widths adapt. A hand-set width bypasses this hook entirely.
        // Make extra room for the canvas on small pen displays. Keep
        // the full laptop size at 1280 and never change a manual width.
        let narrow = egui::remap_clamp(room, 1180.0..=1280.0, 1.0..=0.0);
        if column.width == TOOL_WIDTH {
            (TOOL_WIDTH - short.floor()).max(264.0 - (40.0 * narrow).round())
        } else if column.width == LAYER_WIDTH {
            (LAYER_WIDTH - short.ceil()).max(252.0 - (30.0 * narrow).round())
        } else {
            column.width
        }
    }

    fn min_width(self) -> f32 {
        match self {
            Self::Tools => sue_wm::ui::TOOL_COLUMN_WIDTH,
            Self::CommandBar => 46.0,
            Self::BrushSize => 56.0,
            _ => 170.0,
        }
    }

    fn min_height(self) -> f32 {
        match self {
            // A row of tools is enough: the rest wait behind "more".
            Self::CommandBar | Self::Tools => sue_wm::ui::COMMAND_BAR_HEIGHT,
            Self::BrushSize => 120.0,
            Self::Color => 150.0,
            // Its group tabs, five sub tools and the buttons under them:
            // the others give up room before it.
            Self::SubTool => 230.0,
            // Its blend mode, opacity and tools, and three layers: in a
            // crowded column the others give up room before its list.
            Self::Layer => 250.0,
            // Its zoom and angle rows and its buttons, laid from its
            // bottom, and a strip of the picture above them: shorter, the
            // rows ran up over its own header.
            Self::Navigator => 170.0,
            _ => 90.0,
        }
    }

    /// The Sub Tool list and size grid can scroll and the wheel can
    /// put its channels beside it. In a short column let them do that
    /// before taking space from the brush settings. At the short end
    /// there is still room for two tools, one row of sizes and the
    /// color channels.
    fn fitted_min_height(self, room: f32) -> f32 {
        let short = match self {
            Self::SubTool => 154.0,
            Self::BrushGrid => 56.0,
            Self::Color => 104.0,
            _ => return self.min_height(),
        };
        let fraction = egui::remap_clamp(room, 576.0..=768.0, 0.0..=1.0);
        egui::lerp(short..=self.min_height(), fraction)
    }

    /// The tool palette takes the room its buttons need along a row or
    /// a column; the others share theirs.
    fn snug(self, across: f32) -> Option<f32> {
        if self != Self::Tools {
            return None;
        }
        // Along a row it lies on its side; in a column as narrow as the
        // tool column it is the column's height, as it always was.
        let sideways = across < sue_wm::ui::TOOL_BUTTON * 2.0;
        if !sideways && across <= sue_wm::ui::TOOL_COLUMN_WIDTH + 1.0 {
            return None;
        }
        crate::panels::tool::snug(across, sideways)
    }

    fn float_size(self) -> Vec2 {
        match self {
            Self::CommandBar => vec2(620.0, 44.0),
            Self::Tools => vec2(44.0, 420.0),
            Self::BrushSize => vec2(62.0, 360.0),
            Self::Layer | Self::Review => vec2(300.0, 420.0),
            Self::Timeline => vec2(640.0, 220.0),
            Self::SubToolDetail => vec2(640.0, 660.0),
            Self::Mixer => vec2(560.0, 380.0),
            Self::Nodes => vec2(1080.0, 600.0),
            Self::Cuts => vec2(800.0, 520.0),
            _ => vec2(260.0, 320.0),
        }
    }

    /// Every palette but the command bar and the tool palette, which
    /// have a grip, has the dock's header: its one title.
    fn headed(self) -> bool {
        !matches!(self, Self::CommandBar | Self::Tools)
    }

    /// The menu button's room, at the header's left; a palette as narrow
    /// as Tool Sliders has its menu button under it instead.
    fn header_inset(self) -> f32 {
        // The tool palette has a header only among tabs, and its menu
        // button is there then, as every palette's.
        if self.fixed_width().is_some() && self != Self::Tools {
            0.0
        } else {
            TAB_STRIP
        }
    }

    /// The tool palette reflows to any shape, so it may share a group
    /// with Sub Tool or any other palette.
    fn joins(self) -> bool {
        self.fixed_width().is_none() || self == Self::Tools
    }

    fn anchored(self) -> bool {
        self == Self::Tools
    }

    /// Every layout style, the default ("Clip Studio") first.
    fn styles() -> &'static [LayoutStyle<Self>] {
        &crate::layout_style::STYLES
    }
}

/// A small button of the dock's chrome at `rect` (the bars that hide,
/// fold and open a side or a row): the shared icon button, with its
/// focus ring and its name on hover. `name` says which one it is, such
/// as `close-side-left`: where it was drawn is kept with the frame's
/// pass under [`chrome_id`], for what points at it (a test, a tour).
/// `true` when clicked.
fn chrome_button(
    ui: &mut Ui,
    rect: Rect,
    icon: WmIcon,
    name: &str,
    tip: &str,
    theme: &Theme,
) -> bool {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|data| data.insert_temp(chrome_id(name), (pass, rect)));
    Density::Compact.scope(ui, |ui| {
        sue_wm::ui::icon_button(("sue-paint-chrome", name), icon, tip)
            .quiet()
            .show_at(ui, rect, theme)
            .clicked()
    })
}

/// Where [`chrome_button`] keeps where it drew the button `name`.
fn chrome_id(name: &str) -> Id {
    Id::unique(("sue-paint-chrome-place", name))
}

/// A side's word in the names of [`chrome_button`]s.
fn side_word(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
    }
}

/// What a floating palette's header buttons asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FloatAction {
    /// Nothing.
    None,
    /// Roll it up to its header, or down again.
    Roll,
    /// Dock it again.
    Dock,
    /// Hide it.
    Close,
}

/// Where the strip's right-click menu is open (the clicked icon's corner).
const STRIP_MENU: &str = "sue-paint-strip-menu";

/// Where people grab a palette laid in `rect` to drag it: its header,
/// clear of its menu button at the left. The command bar, and the tool
/// palette along a row, have a grip at their left end instead; a tool
/// palette in a column is grabbed by the bar above it (`above`, its
/// column's), or its top.
fn title_bar(group: &LaidGroup<Palette>, above: Option<Rect>) -> Rect {
    let palette = group.active;
    let rect = chrome_rect(group);
    if group.tabs.len() == 1 && palette.sideways(rect) {
        Rect::from_min_size(rect.min, vec2(GRIP, rect.height()))
    } else if !group.tab_rects.is_empty() {
        Rect::from_min_max(
            pos2(rect.left() + palette.header_inset(), rect.top()),
            pos2(rect.right(), rect.top() + TAB_STRIP),
        )
    } else {
        above.unwrap_or_else(|| Rect::from_min_size(rect.min, vec2(rect.width(), COLUMN_BAR)))
    }
}

/// Where the active palette of `group` has its menu button: at the left
/// end of its header (the tool palette's too, among tabs), at the right
/// end of a palette along a row, under a palette as narrow as the tool
/// palette.
fn menu_button(group: &LaidGroup<Palette>) -> Rect {
    let palette = group.active;
    let rect = chrome_rect(group);
    let tabbed = !group.tab_rects.is_empty() && palette.header_inset() > 0.0;
    let side = Density::Compact.icon_button();
    let at = if !tabbed && palette.sideways(rect) {
        pos2(
            rect.right() - side,
            rect.top() + (rect.height().min(STRIP) - side) / 2.0,
        )
    } else if (palette.fixed_width().is_some() || palette == Palette::CommandBar) && !tabbed {
        pos2(rect.center().x - side / 2.0, rect.bottom() - side)
    } else {
        rect.min + Vec2::splat((TAB_STRIP - side) / 2.0)
    };
    Rect::from_min_size(at, Vec2::splat(side))
}

/// What a palette's menu runs to move it: this and a word (`left`,
/// `float`, `close`), apart from the palette's own commands.
const PLACE: &str = "sue-paint-palette-place:";

/// The width of the grip at the left of a palette laid along a row.
pub(crate) const GRIP: f32 = 14.0;

/// The grip's dots, for a palette whose grip is at its left end.
fn grip_dots(ui: &Ui, palette: Palette, body: Rect, theme: &Theme) {
    if !palette.sideways(body) {
        return;
    }
    let center = pos2(
        body.left() + GRIP / 2.0,
        body.top() + body.height().min(38.0) / 2.0,
    );
    for step in [-6.0, -2.0, 2.0, 6.0] {
        ui.painter()
            .circle_filled(center + vec2(0.0, step), 1.2, theme.muted);
    }
}

/// Where a group's chrome (its grip and menu button) is laid: its whole
/// rect when it has a header, the palette's own rect without one.
fn chrome_rect(group: &LaidGroup<Palette>) -> Rect {
    if group.tab_rects.is_empty() {
        group.body
    } else {
        group.rect
    }
}

/// A floating or popped-up group. The header leaves room for the window
/// buttons. Even the tool strip needs a header when it shares a window.
fn detached_group(
    palette: Palette,
    tabs: Vec<Palette>,
    rect: Rect,
    header: f32,
) -> LaidGroup<Palette> {
    let headed = tabs.len() > 1 || palette.headed();
    let strip = if headed { TAB_STRIP } else { 0.0 };
    let tab = Rect::from_min_size(
        pos2(rect.left() + palette.header_inset(), rect.top()),
        vec2((header - palette.header_inset()).max(0.0), strip),
    );
    LaidGroup {
        holder: Holder::Top,
        // Apart from every docked group, and from each other.
        index: usize::MAX - palette as usize,
        rect: Rect::from_min_size(rect.min, vec2(header, rect.height())),
        tabs,
        active: palette,
        body: Rect::from_min_max(pos2(rect.left(), rect.top() + strip), rect.max),
        tab_rects: if headed {
            vec![(palette, tab)]
        } else {
            Vec::new()
        },
    }
}

/// The column bar right above `group`, when it is the first in a column.
fn bar_above(laid: &Laid, group: &LaidGroup<Palette>) -> Option<Rect> {
    let Holder::Column(side, column) = group.holder else {
        return None;
    };
    laid.columns
        .iter()
        .find(|(found, index, rect)| {
            *found == side
                && *index == column
                && (rect.top() + COLUMN_BAR - group.rect.top()).abs() < 0.5
        })
        .map(|(_, _, rect)| Rect::from_min_size(rect.min, vec2(rect.width(), COLUMN_BAR)))
}

/// Where [`palette_place`] keeps a docked palette's place.
fn palette_place_id(key: &str) -> Id {
    Id::unique(("sue-paint-palette-place", key))
}

/// Where the docked group showing the palette whose key is `key` was laid
/// in the last frame (its header and body): for a test or a tour that
/// looks at how much room a palette has.
#[must_use]
pub fn palette_place(ctx: &egui::Context, key: &str) -> Option<Rect> {
    let now = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<(u64, Rect)>(palette_place_id(key)))
        .filter(|(pass, _)| pass + 1 >= now)
        .map(|(_, place)| place)
}

/// A docked palette with nothing for the tool out (`empty`, such as Brush
/// Size while the Operation tool is out) keeps only its header; the rest
/// of its height goes to the nearest palette above it in its column (below
/// it when none is above) for as long as that holds. The layout itself is
/// not changed, so the room comes back when a tool with that content is
/// picked. The lines that resize a palette left with only its header are
/// left out meanwhile.
fn give_room_away(laid: &mut Laid, empty: &dyn Fn(Palette) -> bool) {
    let mut holders: Vec<Holder> = Vec::new();
    for group in &laid.groups {
        if !group.holder.is_row() && !holders.contains(&group.holder) {
            holders.push(group.holder);
        }
    }
    for holder in holders {
        let mut members: Vec<usize> = (0..laid.groups.len())
            .filter(|at| laid.groups[*at].holder == holder)
            .collect();
        members.sort_by(|a, b| {
            laid.groups[*a]
                .rect
                .top()
                .total_cmp(&laid.groups[*b].rect.top())
        });
        let mut heights: Vec<f32> = members
            .iter()
            .map(|at| laid.groups[*at].rect.height())
            .collect();
        let bare: Vec<bool> = members
            .iter()
            .map(|at| empty(laid.groups[*at].active))
            .collect();
        let mut shut = Vec::new();
        for (at, member) in members.iter().enumerate() {
            let group = &laid.groups[*member];
            let header = group.body.top() - group.rect.top();
            let spare = heights[at] - header;
            if !bare[at] || header <= 0.0 || spare <= 0.0 {
                continue;
            }
            let taker = (0..at)
                .rev()
                .chain(at + 1..members.len())
                .find(|other| !bare[*other]);
            if let Some(taker) = taker {
                heights[at] = header;
                heights[taker] += spare;
                shut.push(group.index);
            }
        }
        if shut.is_empty() {
            continue;
        }
        let mut top = laid.groups[members[0]].rect.top();
        for (member, height) in members.iter().zip(&heights) {
            let group = &mut laid.groups[*member];
            let shift = vec2(0.0, top - group.rect.top());
            let header = group.body.top() - group.rect.top();
            group.rect =
                Rect::from_min_size(group.rect.min + shift, vec2(group.rect.width(), *height));
            group.body = Rect::from_min_max(
                pos2(group.body.left(), group.rect.top() + header),
                pos2(group.body.right(), group.rect.bottom()),
            );
            for (_, tab) in &mut group.tab_rects {
                *tab = tab.translate(shift);
            }
            top = group.rect.bottom();
        }
        laid.splits.retain(|split| {
            split.holder != holder || !(shut.contains(&split.upper) || shut.contains(&split.lower))
        });
        for split in laid
            .splits
            .iter_mut()
            .filter(|split| split.holder == holder)
        {
            if let Some(upper) = laid
                .groups
                .iter()
                .find(|group| group.holder == holder && group.index == split.upper)
            {
                split.rect = Rect::from_center_size(
                    pos2(split.rect.center().x, upper.rect.bottom()),
                    split.rect.size(),
                );
            }
        }
    }
}

impl SuePaint {
    /// `true` while `palette` has nothing for the tool out: Brush Size and
    /// Tool Sliders while the tool has no brush size.
    pub(crate) fn palette_empty(&self, palette: Palette) -> bool {
        match palette {
            Palette::BrushGrid | Palette::BrushSize => !self.has_brush_size(),
            _ => false,
        }
    }

    /// A group of palettes laid in the dock or in a window: the grip it is
    /// dragged by, the palette showing, and its header (its tabs). Returns
    /// where the header laid each tab. `above` is the bar of its column
    /// right over it, which a tool palette is dragged by.
    fn group_ui(
        &mut self,
        ui: &mut Ui,
        group: &LaidGroup<Palette>,
        above: Option<Rect>,
        salt: &str,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Vec<(Palette, Rect)> {
        // The grip first, so what is drawn over it (tabs, buttons) stays
        // on top and keeps its clicks.
        if self.ready {
            let grab = title_bar(group, above);
            self.dock.grip(ui, grab, group.active, salt);
        }
        let headed = !group.tab_rects.is_empty();
        self.draw_palette(ui, group.active, group.body, headed, cx, theme);
        grip_dots(ui, group.active, group.body, theme);
        let faces: Vec<(Palette, TabFace)> = group
            .tabs
            .iter()
            .map(|palette| (*palette, self.tab_face(*palette)))
            .collect();
        let face = |palette: Palette| {
            faces
                .iter()
                .find(|(found, _)| *found == palette)
                .map(|(_, face)| face.clone())
                .unwrap_or_default()
        };
        self.dock.tabs_ui(ui, group, &face, theme)
    }

    pub(crate) fn mark_palette(&self, ui: &Ui, palette: Palette, rect: Rect) {
        let pass = ui.ctx().cumulative_pass_nr();
        ui.ctx()
            .data_mut(|d| d.insert_temp(palette_place_id(palette.key()), (pass, rect)));
    }

    /// Draws one palette into `rect`. `headed`: the dock drew its title
    /// already (its header, or a window's title bar), so the palette
    /// draws none of its own.
    pub(crate) fn draw_palette(
        &mut self,
        ui: &mut Ui,
        palette: Palette,
        rect: Rect,
        headed: bool,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        ui.painter().rect_filled(rect, 0.0, theme.panel);
        let flag = Id::unique(crate::panels::HEADED);
        ui.ctx().data_mut(|data| data.insert_temp(flag, headed));
        // Palettes are Compact: 24 high rows and controls, 4 apart.
        sue_wm::ui::Density::Compact.scope(ui, |ui| match palette {
            Palette::CommandBar => self.command_bar(ui, rect, cx, theme),
            Palette::QuickAccess => self.quick_access_panel(ui, rect, cx, theme),
            Palette::Tools => self.tool_strip(ui, rect, cx, theme),
            Palette::SubTool => self.tool_panel(ui, rect, cx, theme),
            Palette::BrushSize => self.size_column(ui, rect, theme),
            Palette::Color => self.color_panel(ui, rect, cx, theme),
            Palette::ColorSet => self.color_set_panel(ui, rect, cx, theme),
            Palette::Navigator => self.navigator(ui, rect, cx, theme),
            Palette::Layer => self.layer_panel(ui, rect, cx, theme),
            Palette::Timeline => self.timeline_panel(ui, rect, cx, theme),
            other => self.single_palette(ui, other, rect, cx, theme),
        });
        ui.ctx().data_mut(|data| data.remove::<bool>(flag));
    }

    /// A palette's menu button, at the top left of its header as in Clip
    /// Studio Paint, and its menu (the shared menu, [`MenuState`]): the
    /// palette's own commands ([`Palette::menu_commands`]) with their
    /// keys, where it docks and floats, and "Hide X Palette" last.
    fn palette_menu(
        &mut self,
        ui: &mut Ui,
        group: &LaidGroup<Palette>,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        self.palette_menu_at(
            ui,
            group.active,
            menu_button(group),
            chrome_rect(group),
            cx,
            theme,
        );
    }

    pub(crate) fn palette_menu_at(
        &mut self,
        ui: &mut Ui,
        palette: Palette,
        button: Rect,
        area: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let open = self.dock.menu == Some(palette);
        let name = tr!("palette-menu-of", title = palette.title());
        let clicked = Density::Compact.scope(ui, |ui| {
            sue_wm::ui::icon_button(
                ("sue-paint-palette-menu", palette.key()),
                WmIcon::Menu,
                &name,
            )
            .selected(open)
            .quiet()
            .show_at(ui, button, theme)
            .clicked()
        });
        let id = Id::unique(("sue-paint-dock-menu", palette.key()));
        let mut state: MenuState = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        if clicked {
            if open {
                self.dock.menu = None;
                state.close();
            } else {
                self.dock.menu = Some(palette);
                state.open();
            }
        }
        // Opened another way too (a script going to `dock/menu/<key>`).
        if self.dock.menu == Some(palette) && !state.is_open() {
            state.open();
        }
        if self.dock.menu != Some(palette) {
            if state.is_open() {
                state.close();
            }
            ui.data_mut(|data| data.insert_temp(id, state));
            return;
        }
        let items = self.palette_menu_items(
            palette,
            ui.ctx().embed_viewports() || sue_wm::widgets::is_touch(ui.ctx()),
        );
        let facts = sue_wm::Facts::of(cx);
        let event = {
            let item_state = |command: &str| {
                if command.starts_with(PLACE) {
                    ItemState::on()
                } else {
                    self.state(command, &facts)
                }
            };
            state.show(
                ui.ctx(),
                &MenuRequest {
                    id,
                    anchor: pos2(button.left(), button.bottom() + theme.space(Space::P2)),
                    owner: button,
                    items: &items,
                    state: &item_state,
                    density: if sue_wm::widgets::is_touch(ui.ctx()) {
                        Density::Touch
                    } else {
                        Density::Compact
                    },
                },
                theme,
            )
        };
        ui.data_mut(|data| data.insert_temp(id, state));
        match event {
            MenuEvent::Picked(command) => {
                self.dock.menu = None;
                match command.strip_prefix(PLACE) {
                    Some(word) => self.place_palette(palette, word, area),
                    None => self.run(&command, cx),
                }
            }
            MenuEvent::Closed => self.dock.menu = None,
            _ => {}
        }
    }

    /// What a palette's menu holds: its own commands with their keys,
    /// then where it can go (where it is now left out), then "Hide X
    /// Palette". Where it goes runs as [`PLACE`] and a word.
    fn palette_menu_items(&self, palette: Palette, embedded: bool) -> Vec<MenuItem> {
        let registry = crate::commands::registry();
        let commands = |names: &[&str]| -> Vec<MenuItem> {
            names
                .iter()
                .map(|command| {
                    let label = registry
                        .label(command)
                        .unwrap_or_else(|| (*command).to_owned());
                    MenuItem::action(label, *command).key(self.keys_of(command))
                })
                .collect()
        };
        // The Timeline palette's menu has submenus, as Clip Studio Paint's.
        let mut items: Vec<MenuItem> = if palette == Palette::Timeline {
            crate::panels::timeline::menu::items(crate::panels::timeline::menu::TREE, &|command| {
                self.keys_of(command)
            })
        } else {
            commands(palette.menu_commands())
        };
        if palette == Palette::Material {
            items.push(MenuItem::sub(
                tr!("material-sorting"),
                commands(&crate::panels::MATERIAL_SORT_COMMANDS),
            ));
        }
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        let place = self.dock.find(palette).map(|(holder, _)| holder);
        let side = self.dock.side_of(palette);
        let floating = self
            .dock
            .floating
            .iter()
            .any(|(found, _)| *found == palette);
        // A window of its own needs Sue's own windows (not on a phone).
        let popped_out = self.dock.windows.iter().any(|(found, _)| *found == palette);
        let iconized = self.dock.iconized.contains(&palette);
        let pinned = self.dock.pinned_side(palette);
        for (shown, label, word) in [
            (side != Some(Side::Left), tr!("dock-on-the-left"), "left"),
            (true, tr!("new-column-on-the-left"), "new_left"),
            (side != Some(Side::Right), tr!("dock-on-the-right"), "right"),
            (true, tr!("new-column-on-the-right"), "new_right"),
            (place != Some(Holder::Top), tr!("dock-at-the-top"), "top"),
            (
                place != Some(Holder::Bottom),
                tr!("dock-at-the-bottom"),
                "bottom",
            ),
            (!floating, tr!("float-in-a-window"), "float"),
            (
                !embedded && !popped_out,
                tr!("pop-out-into-a-window"),
                "window",
            ),
            (
                !iconized || pinned == Some(Side::Left),
                tr!("collapse-to-an-icon"),
                "icon",
            ),
            (
                pinned != Some(Side::Left),
                tr!("dock-pin-palette-left"),
                "pin_left",
            ),
        ] {
            if shown {
                items.push(MenuItem::action(label, format!("{PLACE}{word}")));
            }
        }
        items.push(MenuItem::Separator);
        let lock = if self.dock.locked {
            tr!("dock-unlock-dragging")
        } else {
            tr!("dock-lock-dragging")
        };
        items.push(MenuItem::action(lock, format!("{PLACE}lock")));
        // With the keys of its Window menu item, which hide it too.
        let keys = palette
            .window_command()
            .map(|command| self.keys_of(command))
            .unwrap_or_default();
        items.push(
            MenuItem::action(
                tr!("hide-palette", title = palette.title()),
                format!("{PLACE}close"),
            )
            .key(keys),
        );
        items
    }

    /// Moves `palette`, drawn in `rect`, where its menu's `word` says.
    fn place_palette(&mut self, palette: Palette, word: &str, rect: Rect) {
        if self.touch.handheld && word != "close" {
            self.reveal_desktop_layout();
            self.set_switch(palette, true);
            if !self.dock.has(palette) {
                self.place_as_style(palette);
            }
            self.touch.reveal = Some(palette);
        }
        let column = |side| Target::Column { side, beside: None };
        // Where a palette floats: down and in from where it was, clear of
        // the window's edge.
        let step = Density::Compact.icon_button();
        match word {
            "lock" => self.dock.locked = !self.dock.locked,
            "left" => self.dock.dock(palette, Side::Left),
            "right" => self.dock.dock(palette, Side::Right),
            "new_left" => self.dock.put(palette, column(Side::Left)),
            "new_right" => self.dock.put(palette, column(Side::Right)),
            "top" => self.dock.put(palette, Target::Top),
            "bottom" => self.dock.put(palette, Target::Bottom),
            "float" => {
                let at = rect.min + vec2(-step, step);
                self.dock.float(palette, at.max(pos2(step, step)));
            }
            "window" => {
                let at = (rect.min + Vec2::splat(step)).max(pos2(step, step));
                self.dock
                    .pop_out(palette, Rect::from_min_size(at, palette.float_size()));
            }
            "icon" => self.dock.pin(palette, Side::Right),
            "pin_left" => self.dock.pin(palette, Side::Left),
            "close" => self.close_palette(palette),
            _ => {}
        }
    }

    /// The keys a command runs by, as the menus show them (empty for
    /// none).
    pub(crate) fn keys_of(&self, command: &str) -> String {
        fn find(items: &[MenuItem], command: &str) -> Option<String> {
            items.iter().find_map(|item| match item {
                MenuItem::Action {
                    command: found,
                    shortcut,
                    ..
                } if found == command => Some(shortcut.clone()),
                MenuItem::Sub { items, .. } => find(items, command),
                _ => None,
            })
        }
        self.menus
            .iter()
            .find_map(|menu| find(&menu.items, command))
            .unwrap_or_default()
    }

    /// How `palette`'s tab looks in a dock header: its name, its icon and
    /// the keys of the Window menu item that shows it.
    pub(crate) fn tab_face(&self, palette: Palette) -> TabFace {
        TabFace {
            name: palette.title(),
            icon: Some(palette.symbol()),
            keys: palette
                .window_command()
                .map(|command| self.keys_of(command))
                .unwrap_or_default(),
        }
    }

    /// The arrangement of the layout style in use: where a palette goes
    /// back to when it is shown again, and what Reset to Default makes.
    pub(crate) fn style_layout(&self) -> Dock {
        Palette::style_layout(self.layout_style)
    }

    /// Hides `palette` for good, as its Close does in Clip Studio Paint,
    /// floating, docked or collapsed: only the Window menu shows it again.
    /// A palette with a switch of its own in [`Panels`] keeps its place;
    /// any other leaves the layout and comes back where the style has it.
    pub(crate) fn close_palette(&mut self, closing: Palette) {
        if closing == Palette::Timeline && self.touch.timing_docked() {
            self.touch.timeline_open = false;
            if matches!(
                self.sheet,
                Some(
                    crate::phone::Sheet::Timeline | crate::phone::Sheet::Desktop(Palette::Timeline)
                )
            ) {
                self.sheet = None;
            }
            self.dock.menu = None;
            return;
        }
        if self.sheet == Some(crate::phone::Sheet::Desktop(closing)) {
            self.sheet = None;
            self.dock.menu = None;
            if self.touch.handheld {
                return;
            }
        }
        if closing == Palette::Mixer {
            self.anim_ui.close_mixer();
        }
        if closing == Palette::Nodes {
            self.nodes.close();
        }
        if closing == Palette::Cuts {
            self.cuts.close();
        }
        if let Some(on) = closing.switch(&mut self.panels) {
            *on = false;
        } else {
            self.dock.close(closing);
        }
        // Nothing may stay opened beside the strip or with its menu up.
        for slot in [&mut self.dock.popped, &mut self.dock.menu] {
            if *slot == Some(closing) {
                *slot = None;
            }
        }
    }

    /// `true` while `palette` shows: its switch is on and it is open
    /// (docked in a row or column that is not folded, floating, in a
    /// window) or opened beside the strip. Only an icon, it is not.
    pub(crate) fn palette_showing(&self, palette: Palette) -> bool {
        if palette == Palette::Timeline && self.touch.timing_docked() {
            return true;
        }
        let sheet = self.sheet == Some(crate::phone::Sheet::Desktop(palette));
        if self.touch.handheld || sheet {
            return sheet;
        }
        if self.touch.fullscreen
            && self
                .laid_for
                .is_some_and(|f| f != sue_platform::FormFactor::Desktop)
        {
            return false;
        }
        if self
            .laid_for
            .is_some_and(|f| f != sue_platform::FormFactor::Desktop)
            && self.dock.find(palette).is_some()
            && self.dock.popped != Some(palette)
        {
            return self.touch.visible & (1 << (palette as u32)) != 0
                && palette.shown(&self.panels);
        }
        let folded_row = match self.dock.find(palette) {
            Some((Holder::Top, _)) => self.dock.row_folded[Row::Top.index()],
            Some((Holder::Bottom, _)) => self.dock.row_folded[Row::Bottom.index()],
            _ => false,
        };
        palette.shown(&self.panels)
            && ((self.dock.is_open(palette) && !folded_row) || self.dock.popped == Some(palette))
    }

    /// Turns the timeline on for an animation just made. On the desktop
    /// its palette opens too, out of a folded row as well. A phone or a
    /// tablet keeps the canvas in sight.
    pub(crate) fn show_timeline(&mut self) {
        self.panels.timeline = true;
        self.timeline_on = true;
        let desktop = self
            .laid_for
            .is_none_or(|form| form == sue_platform::FormFactor::Desktop);
        if desktop && !self.touch.handheld {
            self.show_palette(Palette::Timeline);
        }
    }

    /// Shows `palette` as the Window menu does: its switch on, at the
    /// front of its tabs, open beside the strip if it is an icon there;
    /// a palette the layout lacks (closed for good) goes back where the
    /// style in use has it.
    pub(crate) fn show_palette(&mut self, palette: Palette) {
        if self.touch.handheld {
            self.touch.fullscreen = false;
            if palette == Palette::Timeline && self.touch.can_dock_timing() {
                self.touch.hide_keys();
                self.touch.timeline_open = true;
                self.sheet = None;
                self.timeline_view.reveal_current();
            } else {
                self.sheet = Some(crate::phone::Sheet::Desktop(palette));
            }
            return;
        }
        if self
            .laid_for
            .is_some_and(|f| f != sue_platform::FormFactor::Desktop)
        {
            self.touch.reveal = Some(palette);
            self.touch.fullscreen = false;
            if palette == Palette::CommandBar {
                self.menus_hidden = false;
            }
            if let Some(side) = self.dock.side_of(palette) {
                self.dock.hidden[side.index()] = false;
            }
        }
        // A palette shown while all are hidden: the rest come back too.
        if self.hidden_all.is_some() {
            self.toggle_hide_all();
        }
        self.set_switch(palette, true);
        if !self.dock.has(palette) {
            self.place_as_style(palette);
        }
        // The Animation Cels palette takes layers dragged from the Layer
        // palette, so shown by its Window item it docks in a column of its
        // own beside the Layer palette's, both whole and in sight, rather
        // than popping out of its icon over them and closing at the first
        // click elsewhere.
        if palette == Palette::Cels
            && self.dock.iconized.contains(&palette)
            && let Some(Holder::Column(side, _)) =
                self.dock.find(Palette::Layer).map(|(holder, _)| holder)
        {
            self.dock.put(
                palette,
                Target::Column {
                    side,
                    beside: Some((Palette::Layer, true)),
                },
            );
            self.dock.choose(Palette::Layer);
        }
        self.dock.choose(palette);
        if let Some(side) = self.dock.pinned_side(palette) {
            self.dock.hidden[side.index()] = false;
            self.dock.popped = Some(palette);
        }
        // In a row folded into icons: the row opens.
        if let Some((holder, _)) = self.dock.find(palette)
            && holder.is_row()
        {
            let row = if holder == Holder::Top {
                Row::Top
            } else {
                Row::Bottom
            };
            self.dock.row_folded[row.index()] = false;
            self.dock.row_hidden[row.index()] = false;
        }
    }

    /// A layout from its kept lines, palettes the lines lack placed as
    /// `model` (the style in use) has them.
    pub(crate) fn read_layout(lines: &[String], model: &Dock) -> Option<Dock> {
        let mut dock = Dock::from_lines_with(lines, model)?;
        dock.fill_missing_from(model);
        Some(dock)
    }

    /// Hide All Palettes, and Show All Palettes while they are hidden:
    /// hiding keeps the palettes and the dock exactly as they are and
    /// leaves only the command bar; showing puts that back.
    pub(crate) fn toggle_hide_all(&mut self) {
        if let Some((panels, dock)) = self.hidden_all.take() {
            self.panels = panels;
            self.dock = dock;
            // Shown again: nothing counts as newly shown.
            self.panels_seen = panels;
            return;
        }
        self.hidden_all = Some((self.panels, self.dock.clone()));
        let command_bar = self.panels.command_bar;
        self.panels = Panels {
            command_bar,
            tool: false,
            sub_tool: false,
            tool_property: false,
            brush_size: false,
            color: false,
            color_set: false,
            navigator: false,
            layer: false,
            timeline: false,
        };
        for palette in PALETTES {
            if palette != Palette::CommandBar {
                self.dock.remove(palette);
            }
        }
        self.dock.popped = None;
        self.dock.menu = None;
    }

    /// Shows `palette`, or hides it for good when it shows.
    pub(crate) fn toggle_palette(&mut self, palette: Palette) {
        if self.palette_showing(palette) {
            self.close_palette(palette);
        } else {
            self.show_palette(palette);
        }
    }

    /// Turns `palette`'s switch in [`Panels`] on or off, if it has one.
    fn set_switch(&mut self, palette: Palette, on: bool) {
        let panels = &mut self.panels;
        match palette {
            Palette::CommandBar => panels.command_bar = on,
            Palette::Tools => panels.tool = on,
            Palette::SubTool => panels.sub_tool = on,
            Palette::ToolProperty => panels.tool_property = on,
            Palette::BrushSize => panels.brush_size = on,
            Palette::Color => panels.color = on,
            Palette::ColorSet => panels.color_set = on,
            Palette::Navigator => panels.navigator = on,
            Palette::Layer => panels.layer = on,
            Palette::Timeline => panels.timeline = on,
            _ => {}
        }
    }

    /// Puts `palette`, which the layout lacks, where the style in use has
    /// it: as a tab of a palette its group there shares, else in a column
    /// on the same side, the same row, floating where it floats, or as an
    /// icon; a palette the style does not place floats over the canvas.
    /// Shading Ramp goes with the color palettes, as Approximate Color does.
    fn place_as_style(&mut self, palette: Palette) {
        let model = self.style_layout();
        self.dock.remove(palette);
        let like = match palette {
            Palette::Ramp if model.find(palette).is_none() => Palette::Approximate,
            _ => palette,
        };
        let mates: Vec<Palette> = match model.find(like) {
            Some((holder, index)) => {
                let groups = match holder {
                    Holder::Column(side, column) => {
                        let columns = match side {
                            Side::Left => &model.left,
                            Side::Right => &model.right,
                        };
                        columns.get(column).map(|column| &column.groups)
                    }
                    Holder::Top => Some(&model.top),
                    Holder::Bottom => Some(&model.bottom),
                };
                groups
                    .and_then(|groups| groups.get(index))
                    .map(|group| group.tabs.clone())
                    .unwrap_or_default()
            }
            None => Vec::new(),
        };
        if let Some(anchor) = mates
            .iter()
            .copied()
            .find(|mate| *mate != palette && self.dock.find(*mate).is_some())
        {
            self.dock.put(
                palette,
                Target::Join {
                    anchor,
                    before: false,
                },
            );
            return;
        }
        match model.find(like) {
            Some((Holder::Column(side, _), _)) => self.dock.dock(palette, side),
            Some((Holder::Top, _)) => self.dock.put(palette, Target::Top),
            Some((Holder::Bottom, _)) => self.dock.put(palette, Target::Bottom),
            None if model.iconized.contains(&palette) => self.dock.iconize(palette),
            None => {
                let at = model
                    .floating
                    .iter()
                    .find(|(found, _)| *found == palette)
                    .map_or(pos2(360.0, 160.0), |(_, rect)| rect.min);
                self.dock.float(palette, at);
            }
        }
    }

    /// The palettes, docked, collapsed and floating, around the canvas and
    /// under it. Keep the measurements for the canvas and its dividers.
    pub(crate) fn dock_ui(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Laid {
        let panels = self.panels;
        // A palette the Window menu shows again comes to the front of its
        // tabs.
        for palette in PALETTES {
            if palette.shown(&panels) && !palette.shown(&self.panels_seen) {
                self.dock.choose(palette);
            }
        }
        self.panels_seen = panels;
        // Window, Hide Menus takes the command bar away with the menus.
        let bar_away = self.menus_hidden;
        let shown = move |candidate: Palette| {
            let hidden_bar = bar_away && candidate == Palette::CommandBar;
            !hidden_bar && candidate.shown(&panels)
        };
        let mut laid = self.dock.layout(body, &shown, self.hide);
        give_room_away(&mut laid, &|palette| self.palette_empty(palette));
        if sue_wm::widgets::is_touch(ui.ctx()) {
            self.touch.visible = laid
                .groups
                .iter()
                .fold(0_u32, |mask, g| mask | (1 << (g.active as u32)));
            // A short or narrow workspace can omit an entire row. A
            // Window command still opens the real palette on a sheet.
            // Give it back to the dock as soon as the row fits again.
            use crate::phone::Sheet;
            let sheet = match self.sheet {
                Some(Sheet::Desktop(panel)) => Some(panel),
                _ => None,
            };
            if let Some(palette) = self.touch.reveal.take().or(sheet) {
                let folded = laid.icons.contains(&palette) || laid.left_icons.contains(&palette);
                self.dock.popped = folded.then_some(palette);
                let in_row = self
                    .dock
                    .find(palette)
                    .is_some_and(|(holder, _)| holder.is_row());
                if in_row && shown(palette) && self.touch.visible & (1 << (palette as u32)) == 0 {
                    self.sheet = Some(Sheet::Desktop(palette));
                } else if sheet.is_some() {
                    self.sheet = None;
                }
            }
        }
        for (_, _, rect) in &laid.columns {
            ui.painter().rect_filled(*rect, 0.0, theme.panel);
            let bar = Rect::from_min_size(rect.min, vec2(rect.width(), COLUMN_BAR));
            ui.painter().rect_filled(bar, 0.0, theme.void);
        }
        let mut placed = Vec::with_capacity(laid.groups.len());
        let pass = ui.ctx().cumulative_pass_nr();
        for group in &laid.groups {
            ui.ctx().data_mut(|data| {
                data.insert_temp(palette_place_id(group.active.key()), (pass, group.rect));
            });
            let above = bar_above(&laid, group);
            placed.push(self.group_ui(ui, group, above, "docked", cx, theme));
            if group.holder.is_row() {
                ui.painter()
                    .vline(group.rect.right(), group.rect.y_range(), theme.hairline());
            }
            if group.holder != Holder::Bottom {
                ui.painter()
                    .hline(group.rect.x_range(), group.rect.bottom(), theme.hairline());
            }
        }
        // Drops between tabs go where the tabs were drawn.
        for (group, places) in laid.groups.iter_mut().zip(placed) {
            if !places.is_empty() {
                group.tab_rects = places;
            }
        }
        for (side, _, rect) in &laid.columns {
            let x = match side {
                Side::Left => rect.right(),
                Side::Right => rect.left(),
            };
            ui.painter().vline(x, rect.y_range(), theme.hairline());
        }
        if self.ready {
            for group in &laid.groups {
                self.palette_menu(ui, group, cx, theme);
            }
        }
        if let Some(strip) = laid.strip {
            let groups = &laid.icon_groups;
            self.strip_ui(ui, strip, Side::Right, &laid.icons, groups, cx, theme);
        }
        if let Some(strip) = laid.left_strip {
            let groups = &laid.left_icon_groups;
            self.strip_ui(ui, strip, Side::Left, &laid.left_icons, groups, cx, theme);
        }
        // A palette popped out of a strip it is no longer in closes.
        if let Some(popped) = self.dock.popped {
            let right = laid.strip.is_some() && laid.icons.contains(&popped);
            let left = laid.left_strip.is_some() && laid.left_icons.contains(&popped);
            if !right && !left {
                self.dock.popped = None;
            }
        }
        self.side_arrows(ui, &laid, theme);
        self.row_strips(ui, &laid, theme);
        if self.ready {
            // A palette drawn docked this frame (floated by its menu just
            // now) floats from the next: one widget is never on two layers.
            let docked: Vec<Palette> = laid.groups.iter().map(|group| group.active).collect();
            self.floating_palettes(ui, body, &shown, &docked, cx, theme);
            let hide = self.hide;
            // Predict the result with the same empty-palette rules as
            // the live workspace. No second set of widgets is drawn.
            let empty = self.dock.dragged_panel().map(|_| {
                PALETTES
                    .iter()
                    .copied()
                    .filter(|p| self.palette_empty(*p))
                    .collect::<Vec<_>>()
            });
            self.dock.drop_ui(
                ui,
                &laid,
                &|palette: Palette| palette.title(),
                theme,
                &|dock| {
                    let mut proposal = dock.layout(body, &shown, hide);
                    if let Some(empty) = &empty {
                        give_room_away(&mut proposal, &|p| empty.contains(&p));
                    }
                    proposal
                },
            );
        }
        laid
    }

    /// The chevrons at the top of each side: one folds the
    /// side's palette columns into icons and opens them again, two close
    /// the whole side; a closed side leaves a thin bar whose arrows open it.
    fn side_arrows(&mut self, ui: &mut Ui, laid: &Laid, theme: &Theme) {
        for (side, handle) in &laid.handles {
            ui.painter().rect_filled(*handle, 0.0, theme.panel);
            let edge = match side {
                Side::Left => handle.right(),
                Side::Right => handle.left(),
            };
            ui.painter().vline(edge, handle.y_range(), theme.hairline());
            let top = Rect::from_min_size(handle.min, vec2(handle.width(), COLUMN_BAR + 4.0));
            // Pointing in: the side comes back.
            let icon = if *side == Side::Left {
                WmIcon::ChevronsRight
            } else {
                WmIcon::ChevronsLeft
            };
            let name = format!("open-side-{}", side_word(*side));
            if chrome_button(ui, top, icon, &name, &tr!("show-palettes"), theme) {
                self.dock.hidden[side.index()] = false;
            }
        }
        for side in [Side::Left, Side::Right] {
            if self.dock.hidden[side.index()] {
                continue;
            }
            // The arrows sit at the outer end of the outermost bar: the
            // strip's, or the outermost column's.
            let strip = match side {
                Side::Left => laid.left_strip,
                Side::Right => laid.strip,
            };
            let outermost = laid
                .columns
                .iter()
                .filter(|(found, _, _)| *found == side)
                .map(|(_, _, rect)| *rect)
                .reduce(|a, b| match side {
                    Side::Left if b.left() < a.left() => b,
                    Side::Right if b.right() > a.right() => b,
                    _ => a,
                });
            let Some(host) = strip.or(outermost) else {
                continue;
            };
            let bar = Rect::from_min_size(host.min, vec2(host.width(), COLUMN_BAR));
            let (close_at, fold_at) = match side {
                Side::Left => (bar.left(), bar.left() + 16.0),
                Side::Right => (bar.right() - 16.0, bar.right() - 32.0),
            };
            let close = Rect::from_min_size(pos2(close_at, bar.top()), vec2(16.0, COLUMN_BAR));
            let close_id = format!("close-side-{}", side_word(side));
            let away = if side == Side::Left {
                WmIcon::ChevronsLeft
            } else {
                WmIcon::ChevronsRight
            };
            if chrome_button(ui, close, away, &close_id, &tr!("hide-palettes"), theme) {
                self.dock.hidden[side.index()] = true;
                self.dock.popped = None;
            }
            let columns = match side {
                Side::Left => &self.dock.left,
                Side::Right => &self.dock.right,
            };
            let foldable = columns.iter().any(|column| {
                !column
                    .groups
                    .iter()
                    .any(|group| group.tabs.iter().any(|palette| palette.anchored()))
            });
            if !foldable {
                continue;
            }
            let folded = self.dock.folded[side.index()];
            let fold = Rect::from_min_size(pos2(fold_at, bar.top()), vec2(16.0, COLUMN_BAR));
            // Pointing away folds the side in; pointing in opens it.
            let (outward, tip) = if folded {
                (false, tr!("open-palettes"))
            } else {
                (true, tr!("fold-column-into-icons"))
            };
            let icon = if outward == (side == Side::Left) {
                WmIcon::ChevronLeft
            } else {
                WmIcon::ChevronRight
            };
            let fold_id = format!("fold-side-{}", side_word(side));
            if chrome_button(ui, fold, icon, &fold_id, &tip, theme) {
                self.dock.folded[side.index()] = !folded;
                self.dock.popped = None;
            }
        }
    }

    /// An icon strip (the right one, or the left one while the left side
    /// is folded), and the collapsed palette it shows. Icons drag out to
    /// dock or float their palettes.
    #[allow(
        clippy::too_many_arguments,
        reason = "a strip, its icons and their groups"
    )]
    fn strip_ui(
        &mut self,
        ui: &mut Ui,
        strip: Rect,
        side: Side,
        icons_shown: &[Palette],
        groups: &[Vec<Palette>],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        ui.painter().rect_filled(strip, 0.0, theme.panel);
        ui.painter().rect_filled(
            Rect::from_min_size(strip.min, vec2(strip.width(), COLUMN_BAR)),
            0.0,
            theme.void,
        );
        let edge = match side {
            Side::Left => strip.right(),
            Side::Right => strip.left(),
        };
        ui.painter().vline(edge, strip.y_range(), theme.hairline());
        let area = Rect::from_min_max(strip.min + vec2(0.0, COLUMN_BAR), strip.max);
        let page = icons::page(ui, area, true, side_word(side), icons_shown.len(), 0, theme);
        for (index, palette) in icons_shown
            .iter()
            .enumerate()
            .skip(page.first)
            .take(page.count)
        {
            let rect = Rect::from_min_size(
                pos2(
                    strip.center().x - page.side / 2.0,
                    area.top() + page.inset + (index - page.first) as f32 * 32.0,
                ),
                Vec2::splat(page.side),
            );
            // Palettes that were tabs of one group keep together as icons,
            // a line between one group and the next (as Clip Studio Paint
            // groups them). Which group an icon is in is kept for a test or
            // a tour to read.
            let group = groups.iter().position(|group| group.contains(palette));
            ui.ctx().data_mut(|data| {
                data.insert_temp(
                    Id::unique(("sue-paint-strip-group", palette.key())),
                    group.unwrap_or(usize::MAX),
                );
            });
            if index > page.first {
                let before = groups
                    .iter()
                    .position(|group| group.contains(&icons_shown[index - 1]));
                if before != group {
                    let y = rect.top() - 3.0;
                    ui.painter()
                        .hline(rect.x_range().expand(2.0), y, theme.hairline());
                }
            }
            let open = self.dock.popped == Some(*palette);
            // Lay the drag grip down before the icon button. Whatever egui
            // adds later sits above, and a click under a widget that only
            // senses drags is lost (`hit_test_on_close`), so the button
            // has to be the top one.
            if self.ready {
                self.dock.grip(ui, rect, *palette, "icon");
            }
            let clicked = Density::Compact.scope(ui, |ui| {
                sue_wm::ui::icon_button(
                    ("sue-paint-strip-icon", palette.key()),
                    palette.symbol(),
                    &palette.title(),
                )
                .selected(open)
                .quiet()
                .show_at(ui, rect, theme)
                .clicked()
            });
            if clicked {
                self.dock.popped = if open { None } else { Some(*palette) };
            }
            // Right-click: Display palette as tab, or as pop-up.
            let right_clicked = ui.input(|input| {
                input.pointer.secondary_clicked()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|point| rect.contains(point))
            });
            if right_clicked {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(Id::unique(STRIP_MENU), rect.left_bottom());
                });
            }
        }
        self.strip_mode_menu(ui, theme);
        let Some(palette) = self
            .dock
            .popped
            .filter(|palette| icons_shown.contains(palette))
        else {
            // Not this strip's (the other strip may show it).
            return;
        };
        // The collapsed palette, beside the strip, until a click elsewhere.
        // A palette that knows how high it is whole is made that high when
        // the strip has the room (Quick Access, so a set's last buttons are
        // never below its edge); it scrolls past that.
        let room = (strip.height() - 8.0).max(220.0);
        let size = match palette.fixed_width() {
            Some(width) => vec2(width + 8.0, (strip.height() * 0.7).max(240.0)),
            None => {
                let width = 280.0;
                let whole = (palette == Palette::QuickAccess)
                    .then(|| self.quick_access_height(width, Density::of(ui), theme) + TAB_STRIP);
                let height = whole.map_or((strip.height() * 0.7).clamp(220.0, 560.0), |whole| {
                    whole.clamp(220.0, room)
                });
                vec2(width, height)
            }
        };
        let size = if sue_wm::widgets::is_touch(ui.ctx()) {
            let room = ui.clip_rect().intersect(ui.ctx().content_rect());
            let width = match side {
                Side::Left => room.right() - strip.right(),
                Side::Right => strip.left() - room.left(),
            };
            size.min(vec2(width - 8., strip.height() - 8.).max(Vec2::splat(1.)))
        } else {
            size
        };
        let at = match side {
            Side::Left => pos2(strip.right() + 4.0, strip.top() + 4.0),
            Side::Right => pos2(strip.left() - size.x - 4.0, strip.top() + 4.0),
        };
        let beside_strip = Id::unique("sue-paint-beside-strip").with(palette.key());
        let area = egui::Area::new(beside_strip)
            .order(Order::Foreground)
            .fade_in(false)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter()
                    .rect_filled(rect.expand(1.0), 0.0, theme.border);
                let group = detached_group(palette, vec![palette], rect, rect.width());
                self.mark_palette(ui, palette, rect);
                Density::desktop_workspace(ui, |ui| {
                    self.group_ui(ui, &group, None, "popped", cx, theme);
                    self.palette_menu(ui, &group, cx, theme);
                });
                rect
            });
        let inside = area.inner;
        let clicked_outside = ui.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|point| !inside.contains(point) && !strip.contains(point))
        });
        // Displayed as a tab, it stays until its icon is clicked again.
        if clicked_outside
            && !self.strip_as_tab
            && self.dock.menu.is_none()
            && !self.dock.dragging()
        {
            self.dock.popped = None;
        }
    }

    /// The menu a right-click on a strip icon opens: Display palette as
    /// tab (it stays open beside the strip) or as pop-up (a click
    /// elsewhere closes it), for every icon of the strip.
    fn strip_mode_menu(&mut self, ui: &mut Ui, theme: &Theme) {
        let id = Id::unique(STRIP_MENU);
        let Some(at) = ui.ctx().data(|data| data.get_temp::<Pos2>(id)) else {
            return;
        };
        let mut chosen = None;
        let shown = egui::Area::new(Id::unique("sue-paint-strip-menu"))
            .order(Order::Tooltip)
            .fade_in(false)
            .fixed_pos(pos2(at.x - 200.0, at.y).max(pos2(4.0, 4.0)))
            .show(ui.ctx(), |ui| {
                sue_wm::widgets::window_frame(theme)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_min_width(190.0);
                        for (label, as_tab) in [
                            (tr!("display-palette-as-tab"), true),
                            (tr!("display-palette-as-pop-up"), false),
                        ] {
                            let entry = egui::Button::new(label)
                                .selected(self.strip_as_tab == as_tab)
                                .frame(false);
                            if ui.add(entry).clicked() {
                                chosen = Some(as_tab);
                            }
                        }
                    });
            });
        let inside = shown.response.rect;
        let outside = ui.input(|input| {
            input.pointer.primary_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|point| !inside.contains(point))
        });
        if let Some(as_tab) = chosen {
            self.strip_as_tab = as_tab;
        }
        if chosen.is_some() || outside {
            ui.ctx().data_mut(|data| data.remove::<Pos2>(id));
        }
    }

    /// The top and bottom rows folded into icons (the Timeline under the
    /// canvas, as Clip Studio Paint starts), closed rows' thin bars, and
    /// the arrows of an open bottom row: one folds it into icons, two
    /// close it.
    fn row_strips(&mut self, ui: &mut Ui, laid: &Laid, theme: &Theme) {
        for (row, strip) in [
            (Row::Top, laid.top_strip.as_ref()),
            (Row::Bottom, laid.bottom_strip.as_ref()),
        ] {
            let Some(strip) = strip else {
                continue;
            };
            let rect = strip.rect;
            ui.painter().rect_filled(rect, 0.0, theme.panel);
            let edge = if row == Row::Bottom {
                rect.top()
            } else {
                rect.bottom()
            };
            ui.painter().hline(rect.x_range(), edge, theme.hairline());
            let count = strip.groups.iter().map(Vec::len).sum();
            let label = match row {
                Row::Top => "top",
                Row::Bottom => "bottom",
            };
            let page = icons::page(
                ui,
                rect,
                false,
                label,
                count,
                strip.groups.len().saturating_sub(1),
                theme,
            );
            let mut x = rect.left() + page.inset;
            let mut index = 0;
            for group in &strip.groups {
                for palette in group {
                    index += 1;
                    if index <= page.first || index > page.first + page.count {
                        continue;
                    }
                    let icon = Rect::from_min_size(
                        pos2(x, rect.center().y - page.side * 0.5),
                        Vec2::splat(page.side),
                    );
                    x += 30.0;
                    if self.ready {
                        self.dock.grip(ui, icon, *palette, "row-icon");
                    }
                    let clicked = Density::Compact.scope(ui, |ui| {
                        sue_wm::ui::icon_button(
                            ("sue-paint-row-icon", palette.key()),
                            palette.symbol(),
                            &palette.title(),
                        )
                        .quiet()
                        .show_at(ui, icon, theme)
                        .clicked()
                    });
                    if clicked {
                        // The row opens on that palette.
                        self.dock.row_folded[row.index()] = false;
                        self.dock.choose(*palette);
                    }
                }
                if page.inset == 6.0 {
                    x += 6.0;
                }
            }
        }
        for (row, bar) in &laid.row_handles {
            ui.painter().rect_filled(*bar, 0.0, theme.panel);
            let at = Rect::from_center_size(bar.center(), vec2(24.0, bar.height()));
            let name = format!("open-row-{}", row.index());
            // Pointing in: the row comes back.
            let icon = if *row == Row::Top {
                WmIcon::ChevronDown
            } else {
                WmIcon::ChevronUp
            };
            if chrome_button(ui, at, icon, &name, &tr!("show-palettes"), theme) {
                self.dock.row_hidden[row.index()] = false;
            }
        }
        // An open bottom row folds into icons, or closes, from the right end
        // of its header.
        if let Some(row) = laid.bottom {
            let fold =
                Rect::from_min_size(pos2(row.right() - 40.0, row.top() + 6.0), vec2(16.0, 16.0));
            let close = fold.translate(vec2(18.0, 0.0));
            let tip = tr!("fold-column-into-icons");
            if chrome_button(ui, fold, WmIcon::ChevronDown, "fold-bottom", &tip, theme) {
                self.dock.row_folded[Row::Bottom.index()] = true;
            }
            let tip = tr!("hide-palettes");
            if chrome_button(ui, close, WmIcon::Close, "close-bottom", &tip, theme) {
                self.dock.row_hidden[Row::Bottom.index()] = true;
            }
        }
    }

    /// Floating palettes, each in a window over the canvas people move and
    /// resize, and those popped out into windows of their own (which can
    /// go outside Sue's window; on a phone they float too). A floating
    /// palette drags out of its window by its title bar, onto a column, a
    /// row or the strip.
    fn floating_palettes(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        visible: &dyn Fn(Palette) -> bool,
        docked: &[Palette],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let floating = self
            .dock
            .floating
            .iter()
            .filter(|(palette, _)| self.dock.floating_front(*palette, visible) == Some(*palette))
            .map(|(palette, rect)| (*palette, *rect, false));
        let windows = self
            .dock
            .windows
            .iter()
            .map(|(palette, rect)| (*palette, *rect, true));
        let all: Vec<(Palette, Rect, bool)> = floating.chain(windows).collect();
        // Docked or hidden again, a palette opens whole next time.
        let still = &self.dock.floating;
        self.dock
            .rolled
            .retain(|palette| still.iter().any(|(found, _)| found == palette));
        for (palette, rect, own) in all {
            if !visible(palette) || docked.contains(&palette) {
                continue;
            }
            if own && !ui.ctx().embed_viewports() && !sue_wm::widgets::is_touch(ui.ctx()) {
                self.palette_window(ui, palette, rect, body, cx, theme);
                continue;
            }
            // Its header is its title bar: the name once, its menu at the
            // left, roll up, dock again and close at the right. Dragging
            // the header moves the window and, over the dock, docks it.
            let mut members = self.dock.stack_tabs(palette);
            let window_key = members.first().copied().unwrap_or(palette).key();
            let single = members.len() == 1;
            members.retain(|tab| visible(*tab));
            // Keep the tabs reachable when switching to the narrow tool
            // strip, even if the window is rolled up.
            let buttons = Density::Compact.icon_button() * 3.0;
            let min_width = members
                .iter()
                .map(|tab| tab.min_width().min(180.0))
                .fold(buttons + 44.0, f32::max);
            let rolled = self.dock.rolled.contains(&palette);
            let start_id = Id::unique(("sue-paint-float-from", palette.key()));
            let moved = match self.dock.panel_drag() {
                Some((dragged, by)) if dragged == palette && single => {
                    let from = ui
                        .data_mut(|data| *data.get_temp_mut_or_insert_with(start_id, || rect.min));
                    Some(from + by)
                }
                _ => {
                    ui.data_mut(|data| data.remove::<Pos2>(start_id));
                    None
                }
            };
            // The dock owns placement, including after the same palette
            // has floated before. egui's defaults only apply on first use.
            let window_id = Id::unique(("sue-paint-float", window_key, rolled));
            let restore_size = !rolled
                && ui.ctx().memory(|m| {
                    m.area_rect(window_id)
                        .is_some_and(|old| (old.size() - rect.size()).length() > 1.0)
                });
            // Rolled up and unrolled are two windows to egui, so each keeps
            // its own size; both stand where the palette is.
            let mut window = egui::Window::new(palette.title())
                .id(window_id)
                .default_rect(rect)
                .current_pos(moved.unwrap_or(rect.min))
                .constrain_to(body)
                .movable(!self.dock.locked && single)
                .title_bar(false)
                .collapsible(false);
            window = if rolled {
                // As wide as it was, and as tall as its header and the
                // window's margins: egui's sizes are the window's outer
                // ones.
                let margins = ui.ctx().global_style().spacing.window_margin.sum().y;
                window.fixed_size(vec2(rect.width().max(min_width), TAB_STRIP + margins))
            } else {
                // Never narrower than its header's menu, roll up, dock
                // again and close buttons, so a narrow palette (the tools,
                // Tool Sliders) can still be closed by its X.
                let least = vec2(min_width, palette.min_height().min(120.0));
                if restore_size {
                    // Seed this window with the chosen workspace's size
                    // for one frame, then allow its edges to resize again.
                    window.fixed_size(rect.size().max(least).min(body.size()))
                } else {
                    window.resizable(!self.dock.locked).min_size(least)
                }
            };
            let shown_window = window.show(ui.ctx(), |ui| {
                let area = ui.available_rect_before_wrap();
                let area = if rolled {
                    Rect::from_min_size(area.min, vec2(area.width(), TAB_STRIP))
                } else {
                    Rect::from_min_size(area.min, area.size().max(vec2(40.0, STRIP)))
                };
                // No spacing after it: the margin under a rolled up
                // header is the window's own, as above it.
                let spacing = ui.spacing().item_spacing;
                if rolled {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                }
                ui.allocate_rect(area, Sense::hover());
                ui.spacing_mut().item_spacing = spacing;
                // Drawn in a child of its own: the palette's scopes stand
                // at the area's top, never past its bottom, so the window
                // keeps its size instead of growing every frame.
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area));
                if !rolled {
                    self.mark_palette(ui, palette, area);
                }
                let header = (area.width() - buttons).max(0.0);
                let group = detached_group(palette, members, area, header);
                Density::desktop_workspace(&mut inner, |ui| {
                    self.floating_palette(ui, group, area, rolled, cx, theme)
                })
            });
            let action = shown_window
                .as_ref()
                .and_then(|inner| inner.inner)
                .unwrap_or(FloatAction::None);
            if let Some(inner) = &shown_window {
                let at = inner.response.rect;
                if rolled {
                    // Rolled up, it keeps its size: only where it is.
                    self.keep_window(palette, Rect::from_min_size(at.min, rect.size()));
                } else {
                    self.keep_window(palette, at);
                }
            }
            match action {
                FloatAction::Close => self.close_palette(palette),
                FloatAction::Dock => self.redock(palette, rect, body),
                FloatAction::Roll => self.roll(palette, !rolled),
                FloatAction::None => {}
            }
        }
    }

    /// A floating palette inside its window's `area`: its header (with
    /// roll up, dock again and close at the right) and, unless `rolled`
    /// up, the palette. Returns what its buttons asked for.
    fn floating_palette(
        &mut self,
        ui: &mut Ui,
        mut group: LaidGroup<Palette>,
        area: Rect,
        rolled: bool,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> FloatAction {
        let palette = group.active;
        let side = Density::Compact.icon_button();
        let buttons = [
            (
                FloatAction::Roll,
                if rolled {
                    WmIcon::ChevronDown
                } else {
                    WmIcon::ChevronUp
                },
                if rolled {
                    tr!("palette-unroll")
                } else {
                    tr!("palette-roll-up")
                },
            ),
            (FloatAction::Dock, WmIcon::ArrowUp, tr!("dock-it-again")),
            (
                FloatAction::Close,
                WmIcon::Close,
                tr!("hide-palette", title = palette.title()),
            ),
        ];
        let header = group.rect.width();
        // A palette without a header of its own (the tools, the command
        // bar) gets one here, a row above it, so its first buttons are
        // never under roll up, dock again and close; the row's free part
        // moves the window.
        let headless = group.tab_rects.is_empty() && !rolled;
        if headless {
            group.body.min.y = (area.top() + TAB_STRIP).min(group.body.max.y);
        }
        // The header's room for the buttons, as the header itself.
        let pill_left = if headless { 0.0 } else { header };
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(area.left() + pill_left, area.top()),
                pos2(area.right(), area.top() + TAB_STRIP),
            ),
            0.0,
            theme.pill,
        );
        if headless && self.ready {
            let grab = Rect::from_min_size(area.min, vec2(header, TAB_STRIP));
            self.dock.grip(ui, grab, palette, "floating-header");
        }
        if rolled {
            if self.ready {
                let grab = title_bar(&group, None);
                self.dock.grip(ui, grab, palette, "floating");
            }
            let faces: Vec<_> = group.tabs.iter().map(|p| (*p, self.tab_face(*p))).collect();
            self.dock.tabs_ui(
                ui,
                &group,
                &|tab| {
                    faces
                        .iter()
                        .find(|(p, _)| *p == tab)
                        .map(|(_, face)| face.clone())
                        .unwrap_or_default()
                },
                theme,
            );
        } else {
            self.group_ui(ui, &group, None, "floating", cx, theme);
        }
        ui.painter().hline(
            area.x_range(),
            area.top() + TAB_STRIP - theme.border_width / 2.0,
            theme.hairline(),
        );
        self.palette_menu(ui, &group, cx, theme);
        let mut action = FloatAction::None;
        Density::Compact.scope(ui, |ui| {
            for (index, (what, icon, name)) in buttons.iter().enumerate() {
                let at = Rect::from_min_size(
                    pos2(
                        area.left() + header + side * index as f32,
                        area.top() + (TAB_STRIP - side) / 2.0,
                    ),
                    Vec2::splat(side),
                );
                // Where it is, for what points at it (a test, a tour).
                let place = Id::unique(("sue-paint-float-button", palette.key(), index));
                ui.data_mut(|data| data.insert_temp(place, at));
                let clicked = sue_wm::ui::icon_button(
                    ("sue-paint-float-button", palette.key(), index),
                    *icon,
                    name,
                )
                .quiet()
                .show_at(ui, at, theme)
                .clicked();
                if clicked {
                    action = *what;
                }
            }
        });
        // A double click on its title rolls it up or down, as Clip Studio
        // Paint's floating palettes do (its menu button and its own
        // buttons left out).
        let title =
            Rect::from_min_max(area.min, pos2(area.left() + header, area.top() + TAB_STRIP));
        let menu = menu_button(&group);
        let double = ui.input(|input| {
            input
                .pointer
                .button_double_clicked(egui::PointerButton::Primary)
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|at| title.contains(at) && !menu.contains(at))
        });
        if double && action == FloatAction::None {
            action = FloatAction::Roll;
        }
        action
    }

    /// Rolls a floating `palette` up to its header, or down again.
    pub(crate) fn roll(&mut self, palette: Palette, up: bool) {
        let members = self.dock.stack_tabs(palette);
        self.dock.rolled.retain(|found| !members.contains(found));
        if up {
            self.dock.rolled.extend(members);
        }
    }

    /// Keeps where a floating or popped-out `palette`'s window is now.
    fn keep_window(&mut self, palette: Palette, rect: Rect) {
        self.dock.set_floating_rect(palette, rect);
        if let Some(slot) = self
            .dock
            .windows
            .iter_mut()
            .find(|(owner, _)| *owner == palette)
        {
            slot.1 = rect;
        }
    }

    /// Docks a floating `palette` again on the side its window is nearer
    /// (the command bar at the top, the timeline at the bottom).
    fn redock(&mut self, palette: Palette, rect: Rect, body: Rect) {
        let row = (palette == Palette::CommandBar)
            .then_some(Target::Top)
            .or((palette == Palette::Timeline).then_some(Target::Bottom));
        if let Some(target) = row {
            self.dock.put(palette, target);
            return;
        }
        let nearer = if rect.center().x >= body.center().x {
            Side::Right
        } else {
            Side::Left
        };
        self.dock.dock(palette, nearer);
    }

    /// A floating palette in a window of its own, as Clip Studio Paint's:
    /// it can go anywhere, outside Sue's window too, and be resized. Its
    /// place is kept relative to Sue's window.
    fn palette_window(
        &mut self,
        ui: &mut Ui,
        palette: Palette,
        rect: Rect,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let ctx = ui.ctx().clone();
        let main = ctx
            .input(|input| input.viewport().inner_rect)
            .map_or(Pos2::ZERO, |inner| inner.min);
        let own_frame = sue_wm::widgets::own_frames(&ctx);
        let bar = if own_frame {
            sue_wm::widgets::TITLE_BAR
        } else {
            0.0
        };
        // Its place and size are asked of the window when it opens only:
        // after that it is where it is moved and as big as it is made
        // (its title bar and edges, or the system's), and that is kept.
        // Asked every frame, the window could not be moved, and its own
        // title bar made it a bar taller each frame.
        let shown_key = egui::Id::NULL.with(("sue-paint-palette-window", palette.key()));
        let pass = ctx.cumulative_pass_nr();
        let open = ctx
            .data(|data| data.get_temp::<u64>(shown_key))
            .is_some_and(|last| last + 1 >= pass);
        ctx.data_mut(|data| data.insert_temp(shown_key, pass));
        let mut builder = egui::ViewportBuilder::default()
            .with_title(palette.title())
            .with_min_inner_size(vec2(palette.fixed_width().unwrap_or(160.0), 100.0 + bar))
            .with_resizable(true)
            .with_decorations(!own_frame);
        if !open {
            // `rect` is the palette below its title bar.
            builder = builder
                .with_position(main + rect.min.to_vec2() - vec2(0.0, bar))
                .with_inner_size(rect.size() + vec2(0.0, bar));
        }
        let (closed, redock, now) = ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of((palette.key(), "sue-paint-own-window")),
            builder,
            |ui, _| {
                let whole = ui.max_rect();
                let mut area = whole;
                let mut shut = false;
                if own_frame {
                    // Sue's own title bar, as Clip Studio Paint's.
                    let top = Rect::from_min_size(whole.min, vec2(whole.width(), bar));
                    shut = sue_wm::widgets::title_bar(ui, top, &palette.title(), false, theme);
                    area.min.y = top.bottom();
                }
                // The window's title bar names it: the palette draws no
                // title of its own.
                self.draw_palette(ui, palette, area, true, cx, theme);
                // Back into a column, from inside its window.
                let side = Density::Compact.icon_button();
                let back = Rect::from_min_size(area.max - Vec2::splat(side), Vec2::splat(side));
                let redock = Density::Compact.scope(ui, |ui| {
                    sue_wm::ui::icon_button(
                        ("sue-paint-window-dock", palette.key()),
                        WmIcon::ArrowUp,
                        &tr!("dock-it-again"),
                    )
                    .quiet()
                    .show_at(ui, back, theme)
                    .clicked()
                });
                if own_frame {
                    sue_wm::widgets::resize_edges(ui, whole);
                }
                let (closed, now) = ui.input(|input| {
                    let viewport = input.viewport();
                    (viewport.close_requested(), viewport.inner_rect)
                });
                (closed || shut, redock, now)
            },
        );
        if let Some(now) = now {
            let below_bar = Rect::from_min_max(now.min + vec2(0.0, bar), now.max);
            self.keep_window(palette, below_bar.translate(-main.to_vec2()));
        }
        if closed {
            self.close_palette(palette);
        } else if redock {
            self.redock(palette, rect, body);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_wm::dock::{STRIP, Target};

    fn all(_: Palette) -> bool {
        true
    }

    fn body() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0))
    }

    #[test]
    fn the_stock_columns_follow_the_window_until_arranged_or_sized_by_hand() {
        let mut dock = classic_layout();
        let initial = dock.to_lines();
        let view = |dock: &Dock, width| {
            let body = Rect::from_min_size(Pos2::ZERO, vec2(width, 740.0));
            dock.layout(body, &all, 0.0).center
        };
        let wide = view(&dock, 1600.0);
        let laptop = view(&dock, 1366.0);
        assert_eq!(laptop.width(), view(&dock, 1440.0).width());
        assert_eq!(laptop.width(), 744.0);
        assert!(view(&dock, 1280.0).width() >= 680.0);
        assert_eq!(view(&dock, 1600.0), wide);
        assert_eq!(dock.to_lines(), initial);
        // Choosing, rearranging and tearing off tabs leave widths alone.
        dock.choose(Palette::History);
        assert_eq!(view(&dock, 1366.0), laptop);
        dock.left[1].groups.swap(0, 1);
        assert_eq!(view(&dock, 1366.0), laptop);
        dock.left[1].groups.swap(0, 1);
        dock.put(
            Palette::History,
            Target::Join {
                anchor: Palette::SubTool,
                before: false,
            },
        );
        assert_eq!(view(&dock, 1366.0), laptop);
        // A person may drag to the exact original width. It stays there
        // even after saving and opening the workspace.
        dock.set_column_width(Side::Left, 1, TOOL_WIDTH);
        dock.set_column_width(Side::Right, 0, 280.0);
        let back = Dock::from_lines(&dock.to_lines()).unwrap();
        let kept = view(&back, 1366.0);
        assert_eq!(kept.left(), wide.left());
        assert_eq!(kept.right(), 1366.0 - 280.0 - STRIP);
    }

    #[test]
    fn the_clip_studio_style_is_arranged_as_clip_studio_paint_is() {
        let dock = Dock::default();
        assert_eq!(dock, classic_layout(), "the default style's");
        let laid = dock.layout(body(), &all, 0.0);
        // The command bar, the tools, Sub Tool, Tool Property, Brush Size,
        // the color tabs, then Navigator, Layer Property and Layer.
        assert_eq!(laid.groups.len(), 9);
        let bar = laid.top.unwrap();
        let high = sue_wm::ui::COMMAND_BAR_HEIGHT;
        assert_eq!((bar.width(), bar.height()), (1600.0, high));
        assert_eq!(laid.center.top(), high);
        assert_eq!(laid.center.left(), sue_wm::ui::TOOL_COLUMN_WIDTH + 322.0);
        assert_eq!(laid.center.right(), 1600.0 - 300.0 - STRIP);
        // Sub Tool, Tool Property and Brush Size are three palettes
        // stacked in one column, over the six color palettes as tabs.
        let left: Vec<Vec<Palette>> = dock.left[1]
            .groups
            .iter()
            .map(|group| group.tabs.clone())
            .collect();
        assert_eq!(
            left,
            [
                vec![Palette::SubTool],
                vec![Palette::ToolProperty],
                vec![Palette::BrushGrid],
                COLOR_PALETTES.to_vec(),
            ]
        );
        let place = |palette| {
            laid.docked()
                .find(|(found, _)| *found == palette)
                .unwrap()
                .1
        };
        // Its body, under the column bar and its header.
        assert_eq!(place(Palette::SubTool).top(), high + COLUMN_BAR + TAB_STRIP);
        assert!(place(Palette::ToolProperty).top() > place(Palette::SubTool).top());
        assert!(place(Palette::BrushGrid).top() > place(Palette::ToolProperty).top());
        assert!((place(Palette::Color).bottom() - 900.0).abs() < 0.5);
        // The Timeline starts folded to an icon under the canvas.
        assert!(laid.bottom.is_none());
        let strip = laid.bottom_strip.unwrap();
        assert_eq!(strip.groups, [vec![Palette::Timeline]]);
        assert_eq!(strip.rect.x_range(), laid.center.x_range());
        // Material and the rest in the strip at the right.
        assert_eq!(laid.icons, STRIP_PALETTES);
        // Every palette has a place: none is left out, and none shows in
        // two places.
        // Sub Tool Detail and Review wait until they are opened.
        for palette in PALETTES.into_iter().filter(|palette| !palette.optional()) {
            let places = usize::from(dock.find(palette).is_some())
                + usize::from(dock.iconized.contains(&palette));
            assert_eq!(places, 1, "{palette:?}");
        }
    }

    #[test]
    fn a_palette_with_nothing_for_the_tool_gives_its_room_to_the_one_above() {
        let laid = Dock::default().layout(body(), &all, 0.0);
        let rect = |laid: &Laid, palette| {
            laid.groups
                .iter()
                .find(|group| group.active == palette)
                .unwrap()
                .rect
        };
        let mut given = laid.clone();
        give_room_away(&mut given, &|palette| palette == Palette::BrushGrid);
        let (size, property) = (
            rect(&laid, Palette::BrushGrid),
            rect(&laid, Palette::ToolProperty),
        );
        let (shut, grown) = (
            rect(&given, Palette::BrushGrid),
            rect(&given, Palette::ToolProperty),
        );
        assert!((shut.height() - TAB_STRIP).abs() < 0.5, "{shut:?}");
        assert!((grown.height() - (property.height() + size.height() - TAB_STRIP)).abs() < 0.5);
        assert_eq!(grown.top(), property.top());
        assert!((shut.top() - grown.bottom()).abs() < 0.5);
        assert!(
            (shut.bottom() - size.bottom()).abs() < 0.5,
            "the colors stay put"
        );
        assert_eq!(rect(&given, Palette::Color), rect(&laid, Palette::Color));
        let body = given
            .groups
            .iter()
            .find(|group| group.active == Palette::BrushGrid)
            .unwrap()
            .body;
        assert!(body.height() < 0.5);
        // No line resizes the palette left with only its header.
        assert_eq!(given.splits.len() + 2, laid.splits.len());
        // Nothing empty: nothing moves.
        let mut same = laid.clone();
        give_room_away(&mut same, &|_| false);
        assert_eq!(same, laid);
    }

    #[test]
    fn the_command_bar_and_tools_move_and_the_tools_widen() {
        let mut dock = Dock::default();
        // The command bar into a column, and back to the top.
        dock.dock(Palette::CommandBar, Side::Right);
        assert_eq!(dock.side_of(Palette::CommandBar), Some(Side::Right));
        let laid = dock.layout(body(), &all, 0.0);
        assert!(laid.top.is_none(), "an empty top row leaves the room");
        dock.put(Palette::CommandBar, Target::Top);
        assert_eq!(dock.find(Palette::CommandBar), Some((Holder::Top, 0)));
        assert_eq!(dock.top_height, sue_wm::ui::COMMAND_BAR_HEIGHT);
        // The tool palette's column widens into several columns of tools.
        dock.set_column_width(Side::Left, 0, 120.0);
        let laid = dock.layout(body(), &all, 0.0);
        let tools = laid
            .docked()
            .find(|(palette, _)| *palette == Palette::Tools)
            .unwrap()
            .1;
        assert_eq!(tools.width(), 120.0);
        // Along the bottom row (opened) it lies on its side, gripped at
        // its left.
        dock.row_folded = [false; 2];
        dock.put(Palette::Tools, Target::Bottom);
        let laid = dock.layout(body(), &all, 0.0);
        let tools = laid
            .groups
            .iter()
            .find(|group| group.active == Palette::Tools)
            .unwrap();
        assert!(Palette::Tools.sideways(tools.rect));
        assert_eq!(title_bar(tools, None).width(), GRIP);
        let back = Dock::from_lines(&dock.to_lines()).unwrap();
        assert_eq!(back, dock);
    }

    #[test]
    fn the_tools_become_a_tab_of_sub_tool_and_come_back_on_reset() {
        let mut dock = Dock::default();
        let laid = dock.layout(body(), &all, 0.0);
        let sub_tool = laid
            .docked()
            .find(|(palette, _)| *palette == Palette::SubTool)
            .unwrap()
            .1;
        let (drop, _) = dock.drop_at(&laid, sub_tool.center(), Palette::Tools);
        assert_eq!(
            drop,
            Target::Join {
                anchor: Palette::SubTool,
                before: false
            }
        );
        dock.put(Palette::Tools, drop);
        let (holder, index) = dock.find(Palette::Tools).unwrap();
        assert_eq!(dock.find(Palette::SubTool), Some((holder, index)));
        let back = Dock::from_lines(&dock.to_lines()).unwrap();
        assert_eq!(back, dock, "kept in the layout file");
        assert_ne!(dock, Dock::default());
    }

    /// A tab can be put beside another palette, popped out into its own
    /// window or closed, and the layout file keeps each of those states.
    #[test]
    fn tabs_tear_off_into_palettes_of_their_own_and_close_for_good() {
        let reread = |dock: &Dock| Dock::from_lines(&dock.to_lines()).unwrap();
        let mut dock = Dock::default();
        let torn = Palette::ColorHistory;
        dock.put(
            torn,
            Target::Beside {
                anchor: Palette::Layer,
                after: false,
            },
        );
        assert!(dock.is_open(torn));
        assert_eq!(dock.side_of(torn), Some(Side::Right), "beside Layer");
        assert_eq!(reread(&dock), dock, "the new place is saved by key");

        let window = Rect::from_min_size(pos2(40.0, -60.0), vec2(300.0, 240.0));
        dock.pop_out(Palette::Approximate, window);
        assert!(
            dock.windows
                .iter()
                .any(|(p, r)| *p == Palette::Approximate && *r == window)
        );
        assert_eq!(reread(&dock).windows, dock.windows, "own windows are saved");

        dock.close(torn);
        dock.fill_missing();
        assert!(!dock.has(torn), "filling gaps does not bring it back");
        let after = reread(&dock);
        assert!(after.is_closed(torn));
        assert!(!after.has(torn));
    }

    #[test]
    fn layouts_kept_before_the_command_bar_moved_still_open() {
        // Lines as Sue Paint kept them before the top row (layout.txt and
        // workspaces of the docking before this one).
        let old: Vec<String> = [
            "column left 46 1:tool",
            "column left 236 0.44:sub_tool 0.3:color 0.26:color_set",
            "column left 86 1:brush_size",
            "column right 320 0.42:navigator 0.58:layer+history@1",
            "bottom 200 1:timeline",
            "icon material",
            "fold right",
        ]
        .map(String::from)
        .to_vec();
        let read = Dock::from_lines(&old).unwrap();
        assert_eq!(read.find(Palette::CommandBar), Some((Holder::Top, 0)));
        assert_eq!(read.top_height, 38.0);
        assert_eq!(read.right[0].width, 320.0);
        assert_eq!(
            read.right[0].groups[1].tabs,
            [Palette::Layer, Palette::History]
        );
        assert_eq!(read.bottom_height, 200.0);
        assert!(read.folded[1]);
        assert!(read.windows.is_empty());
    }

    #[test]
    fn sides_fold_into_icons_and_close_and_come_back() {
        let mut dock = Dock::default();
        let open = dock.layout(body(), &all, 0.0);
        dock.folded[1] = true;
        let laid = dock.layout(body(), &all, 0.0);
        assert!(laid.icons.contains(&Palette::Navigator));
        assert!(!laid.docked().any(|(p, _)| p == Palette::Layer));
        dock.folded[0] = true;
        let laid = dock.layout(body(), &all, 0.0);
        assert!(
            laid.docked().any(|(p, _)| p == Palette::Tools),
            "the tools stay"
        );
        assert!(laid.left_icons.contains(&Palette::SubTool));
        dock.hidden = [true; 2];
        let back = Dock::from_lines(&dock.to_lines()).unwrap();
        assert_eq!((back.folded, back.hidden), ([true; 2], [true; 2]));
        dock.hidden = [false; 2];
        dock.folded = [false; 2];
        assert_eq!(dock.layout(body(), &all, 0.0), open);
    }

    #[test]
    fn palettes_tab_float_collapse_dock_and_come_back() {
        let mut dock = Dock::default();
        dock.put(
            Palette::Color,
            Target::Join {
                anchor: Palette::Layer,
                before: false,
            },
        );
        assert_eq!(dock.side_of(Palette::Color), Some(Side::Right));
        dock.put(Palette::Navigator, Target::Bottom);
        assert_eq!(dock.find(Palette::Navigator), Some((Holder::Bottom, 1)));
        dock.float(Palette::Layer, pos2(100.0, 100.0));
        assert_eq!(dock.side_of(Palette::Layer), None);
        dock.iconize(Palette::ColorSet);
        let laid = dock.layout(body(), &all, 0.0);
        assert_eq!(laid.icons.last(), Some(&Palette::ColorSet));
        dock.dock(Palette::BrushSize, Side::Right);
        assert!(
            dock.right
                .iter()
                .any(|column| column.groups == [Group::one(Palette::BrushSize, 1.0)])
        );
        // Kept as lines, by key, and read back the same.
        let back = Dock::from_lines(&dock.to_lines()).unwrap();
        assert_eq!(back, dock);
        // Reset.
        dock = Dock::default();
        assert_eq!(dock, Palette::default_layout());
    }
}
