//! The design tokens: every radius, gap, size, stroke, shadow, layer, type
//! step and color role the interface is drawn from. Read this file before
//! drawing anything; a number that is not here does not belong in a
//! layout.
//!
//! A token is a name for a decision, so a studio writes
//! `theme.radius(Radius::Md)` or `Space::P8.pt()` where it used to write
//! `4.0`. Sizes are constants (there is no setting for them: the one knob
//! is `display.ui_scale`, which scales everything at once); colors come
//! from the [`Theme`], which reads them from the rice.
//!
//! In short (all in points):
//!
//! - Type ([`TextRole`]): Caption 12, Body 13, BodyStrong 13 Medium,
//!   Title 15 Medium, Heading 20 SemiBold, Display 28 SemiBold, Mono 12.
//!   The one smaller text is [`BRUSH_SIZE_NUMBER`] (11).
//! - Space ([`Space`]): 2, 4, 8, 12, 16, 24, 32, 48. Nothing else.
//! - Density ([`Density`]): Compact (palettes, docks, bars) controls and
//!   rows 24, icon 16, icon button 24, gap 4, padding 8; Regular
//!   (dialogs, Settings, menus, Sue START) 28, 16, 28, gap 8, padding 16;
//!   Touch keeps finger sizes (44).
//! - Radii ([`Radius`]): marks 2, controls 3, cards and floating surfaces
//!   5, bars, panels and tabs 0. No pills.
//! - Bars: [`MENU_BAR_HEIGHT`] 28, [`COMMAND_BAR_HEIGHT`] 32,
//!   [`DOCK_TAB_STRIP_HEIGHT`] 26, [`CANVAS_TAB_STRIP_HEIGHT`] 28,
//!   [`DIALOG_TITLE_HEIGHT`] 36, [`TOOL_COLUMN_WIDTH`] 40 with
//!   [`TOOL_BUTTON`] 32 and [`TOOL_ICON`] 20, [`SIDEBAR_WIDTH`] 216.
//! - Lines: a hairline is one physical pixel ([`hairline_width`]); the
//!   focus ring is [`FOCUS_RING_WIDTH`] (2) of `border_active` inside the
//!   control's edge; scroll bars are [`SCROLL_BAR_WIDTH`] (8) wide.
//! - Crisp: [`snap`], [`snap_rect`] and [`snap_line`] put a position on
//!   whole physical pixels.

use std::sync::atomic::{AtomicU32, Ordering};

use egui::epaint::Shadow;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Stroke, Ui, UiBuilder, UiStackInfo};

use crate::Theme;
use crate::fonts::{Weight, weight_family};

/// The least contrast of text against what it lies on (WCAG 2, AA).
pub const TEXT_CONTRAST: f32 = 4.5;

/// The least contrast of a control's edge and of the focus ring against
/// the surface around them (WCAG 2, non-text contrast).
pub const EDGE_CONTRAST: f32 = 3.0;

/// The least contrast of primary text on a panel (the redesign's rule,
/// stricter than WCAG's AA).
pub const PRIMARY_TEXT_CONTRAST: f32 = 9.0;

/// The least contrast of secondary (muted) text on a panel.
pub const MUTED_TEXT_CONTRAST: f32 = 5.0;

/// The least contrast of disabled text on a panel.
pub const DISABLED_TEXT_CONTRAST: f32 = 3.0;

/// The least contrast of a value bar's lit part against the page beside
/// it, so how full a bar is reads at a glance.
pub const VALUE_FILL_CONTRAST: f32 = 2.5;

/// The least contrast of a number on a value bar's lit part.
pub const VALUE_TEXT_CONTRAST: f32 = 4.5;

/// The least contrast of a hairline against each surface beside it.
pub const HAIRLINE_CONTRAST: f32 = 1.25;

/// The least contrast of the chosen fill (`active`) against a panel.
pub const CHOSEN_FILL_CONTRAST: f32 = 1.5;

/// No text is smaller than this, but for [`BRUSH_SIZE_NUMBER`].
pub const MIN_TEXT_SIZE: f32 = 12.0;

/// The numbers under the dots of the Brush Size palette: the one text
/// under [`MIN_TEXT_SIZE`] (Inter Regular).
pub const BRUSH_SIZE_NUMBER: f32 = 11.0;

/// Height of the menu bar.
pub const MENU_BAR_HEIGHT: f32 = 28.0;
/// Height of a command bar (Sue Paint's row of command buttons).
pub const COMMAND_BAR_HEIGHT: f32 = 32.0;
/// Height of a dock's palette tab strip.
pub const DOCK_TAB_STRIP_HEIGHT: f32 = 26.0;
/// Height of the strip of canvas tabs.
pub const CANVAS_TAB_STRIP_HEIGHT: f32 = 28.0;
/// Height of a dialog's title bar.
pub const DIALOG_TITLE_HEIGHT: f32 = 36.0;
/// Width of a tool column.
pub const TOOL_COLUMN_WIDTH: f32 = 40.0;
/// Width of a side bar of labelled buttons (Sue START's).
pub const SIDEBAR_WIDTH: f32 = 216.0;
/// Side of a button in a tool column.
pub const TOOL_BUTTON: f32 = 32.0;
/// Side of the icon of a tool button.
pub const TOOL_ICON: f32 = 20.0;
/// Width of a scroll bar (its thumb is square cornered).
pub const SCROLL_BAR_WIDTH: f32 = 8.0;
/// Width of the focus ring, drawn inside the control's edge: two points,
/// the least perimeter WCAG 2.2 asks a focus mark to have.
pub const FOCUS_RING_WIDTH: f32 = 2.0;
/// Width of a form's label column at most (a form's labels are as wide
/// as the longest of them, up to this).
pub const FORM_LABEL_MAX_WIDTH: f32 = 160.0;
/// Width of a number box in Compact density.
pub const NUMBER_BOX_COMPACT: f32 = 64.0;
/// Width of a number box in Regular density.
pub const NUMBER_BOX_REGULAR: f32 = 80.0;
/// The least width of a labelled button in Regular density.
pub const BUTTON_MIN_WIDTH: f32 = 72.0;
/// Space between a button's edge and its label.
pub const BUTTON_PADDING: f32 = 12.0;
/// Thickness of a slider's track.
pub const SLIDER_TRACK: f32 = 4.0;
/// Width and height of a slider's thumb (a rectangle, radius 2).
pub const SLIDER_THUMB: [f32; 2] = [12.0, 16.0];
/// Side of a checkbox.
pub const CHECKBOX: f32 = 16.0;
/// How long the pointer rests on something before its tooltip shows.
pub const TOOLTIP_DELAY_SECONDS: f32 = 0.5;

/// The pixels per point of the frame being drawn, as `f32` bits: what
/// [`hairline_width`] and [`snap`] round to. Sue's theme keeps it up to
/// date at the start of every frame of a context it was applied to.
static PIXELS_PER_POINT: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// The pixels per point of the frame being drawn (1 until a theme was
/// applied).
#[must_use]
pub fn pixels_per_point() -> f32 {
    let ppp = f32::from_bits(PIXELS_PER_POINT.load(Ordering::Relaxed));
    if ppp.is_finite() && ppp > 0.0 {
        ppp
    } else {
        1.0
    }
}

/// Keeps [`pixels_per_point`] following `ctx`, from the start of each of
/// its frames on. Calling it again for the same context changes nothing.
pub fn follow_pixels(ctx: &egui::Context) {
    let id = egui::Id::unique("sue-follow-pixels");
    if ctx.data(|data| data.get_temp::<bool>(id).is_some()) {
        return;
    }
    ctx.data_mut(|data| data.insert_temp(id, true));
    set_pixels_per_point(ctx.pixels_per_point());
    ctx.on_begin_pass(
        "sue-pixels",
        std::sync::Arc::new(|ui: &mut Ui| set_pixels_per_point(ui.ctx().pixels_per_point())),
    );
}

/// Sets what [`pixels_per_point`] answers (the snapshot renderer and the
/// tests call it for frames they draw themselves).
pub fn set_pixels_per_point(ppp: f32) {
    PIXELS_PER_POINT.store(ppp.to_bits(), Ordering::Relaxed);
}

/// One physical pixel, in points: the width of every hairline.
#[must_use]
pub fn hairline_width() -> f32 {
    1.0 / pixels_per_point()
}

/// `points` rounded to the nearest whole physical pixel.
#[must_use]
pub fn snap(points: f32) -> f32 {
    let ppp = pixels_per_point();
    (points * ppp).round() / ppp
}

/// `rect` with every edge on a whole physical pixel.
#[must_use]
pub fn snap_rect(rect: Rect) -> Rect {
    Rect::from_min_max(
        Pos2::new(snap(rect.min.x), snap(rect.min.y)),
        Pos2::new(snap(rect.max.x), snap(rect.max.y)),
    )
}

/// `points` on the middle of a physical pixel, where a hairline one pixel
/// wide is drawn crisp.
#[must_use]
pub fn snap_line(points: f32) -> f32 {
    let ppp = pixels_per_point();
    ((points * ppp).floor() + 0.5) / ppp
}

/// The corner radius steps. Controls are slightly rounded, floating
/// surfaces and cards a little more, bars, panels and tabs not at all
/// (draw those with no radius). There are no pills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Radius {
    /// 2: marks inside controls: the checkbox, the slider's thumb,
    /// swatches.
    Xs,
    /// 3: the same as [`Md`](Self::Md), for small controls inside strips
    /// (chips, tab-like buttons, menu rows).
    Sm,
    /// 3: buttons, fields, icon buttons, tooltips.
    Md,
    /// 5: cards, notices and palettes that float.
    Lg,
    /// 5: dialogs, sheets, menus, popovers and the command palette.
    Xl,
}

impl Radius {
    /// Every step, smallest first.
    pub const ALL: [Self; 5] = [Self::Xs, Self::Sm, Self::Md, Self::Lg, Self::Xl];

    /// The radius in points.
    #[must_use]
    pub const fn pt(self) -> f32 {
        match self {
            Self::Xs => 2.0,
            Self::Sm | Self::Md => 3.0,
            Self::Lg | Self::Xl => 5.0,
        }
    }
}

/// The radius of something that sits `gap` inside a corner of radius
/// `outer`, so both curves share a center: `outer - gap`, never under 2
/// (or under `outer`, when that is sharper still).
#[must_use]
pub fn nested_radius(outer: f32, gap: f32) -> f32 {
    (outer - gap).max(2.0_f32.min(outer)).max(0.0)
}

/// The spacing scale: every gap, margin and padding is one of these
/// steps, named by their size in points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Space {
    /// 2.
    P2,
    /// 4: the gap of Compact density.
    P4,
    /// 8: the gap of Regular density, the padding of Compact.
    P8,
    /// 12.
    P12,
    /// 16: the padding of Regular density (dialog bodies).
    P16,
    /// 24.
    P24,
    /// 32.
    P32,
    /// 48.
    P48,
}

impl Space {
    /// Every step, smallest first.
    pub const ALL: [Self; 8] = [
        Self::P2,
        Self::P4,
        Self::P8,
        Self::P12,
        Self::P16,
        Self::P24,
        Self::P32,
        Self::P48,
    ];

    /// The step in points.
    #[must_use]
    pub const fn pt(self) -> f32 {
        match self {
            Self::P2 => 2.0,
            Self::P4 => 4.0,
            Self::P8 => 8.0,
            Self::P12 => 12.0,
            Self::P16 => 16.0,
            Self::P24 => 24.0,
            Self::P32 => 32.0,
            Self::P48 => 48.0,
        }
    }
}

/// How large controls are: small in palettes, roomy in dialogs, finger
/// sized on touch. One control height per density: buttons, fields,
/// dropdowns and list rows of one density are all as tall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Density {
    /// Palettes, docks and bars: 24 high, gap 4, padding 8.
    Compact,
    /// Dialogs, Settings, menus and Sue START: 28 high, gap 8, padding
    /// 16.
    #[default]
    Regular,
    /// Touch layouts: 44 high.
    Touch,
}

/// The tag a [`Density::scope`] leaves on its `Ui`.
const DENSITY_TAG: &str = "sue-density";
const DESKTOP_TAG: &str = "sue-desktop-panes";

impl Density {
    /// Every density.
    pub const ALL: [Self; 3] = [Self::Compact, Self::Regular, Self::Touch];

    /// The density `ui` draws at: [`Touch`](Self::Touch) on a touch
    /// layout outside a desktop workspace, else what the nearest [`scope`](Self::scope) around it
    /// said, else [`Regular`](Self::Regular).
    #[must_use]
    pub fn of(ui: &Ui) -> Self {
        if crate::widgets::is_touch(ui.ctx())
            && !ui
                .stack()
                .iter()
                .any(|node| node.tags().get_downcast::<bool>(DESKTOP_TAG).is_some())
        {
            return Self::Touch;
        }
        ui.stack()
            .iter()
            .find_map(|node| node.tags().get_downcast::<Self>(DENSITY_TAG).copied())
            .unwrap_or_default()
    }

    /// Respect the palette and tab sizes of a desktop dock on a touch
    /// device. Scopes in this subtree can still opt into Touch. Popups,
    /// dialogs and other roots keep finger targets by default.
    pub fn desktop_workspace<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
        let info = UiStackInfo::default().with_tag_value(DESKTOP_TAG, true);
        ui.scope_builder(UiBuilder::new().ui_stack_info(info), add_contents)
            .inner
    }

    /// Draws `add_contents` at this density: every [`Density::of`] inside
    /// answers with it (a touch layout stays [`Touch`](Self::Touch)).
    pub fn scope<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
        let info = UiStackInfo::default().with_tag_value(DENSITY_TAG, self);
        ui.scope_builder(UiBuilder::new().ui_stack_info(info), add_contents)
            .inner
    }

    /// Height of buttons, fields, dropdowns and segmented choices.
    #[must_use]
    pub const fn control_height(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Regular => 28.0,
            Self::Touch => 44.0,
        }
    }

    /// Side of a square icon button.
    #[must_use]
    pub const fn icon_button(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Regular => 28.0,
            Self::Touch => 44.0,
        }
    }

    /// Side of an icon.
    #[must_use]
    pub const fn icon(self) -> f32 {
        match self {
            Self::Compact | Self::Regular => 16.0,
            Self::Touch => 22.0,
        }
    }

    /// Height of a list row and of a menu row.
    #[must_use]
    pub const fn row(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Regular => 28.0,
            Self::Touch => 44.0,
        }
    }

    /// Height of a tab strip: a dock's (26) in Compact, the canvas tabs'
    /// (28) in Regular.
    #[must_use]
    pub const fn tab_strip(self) -> f32 {
        match self {
            Self::Compact => DOCK_TAB_STRIP_HEIGHT,
            Self::Regular => CANVAS_TAB_STRIP_HEIGHT,
            Self::Touch => 44.0,
        }
    }

    /// The least side of anything that takes a click or a tap.
    #[must_use]
    pub const fn min_hit(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Regular => 28.0,
            Self::Touch => 44.0,
        }
    }

    /// Space between controls side by side and between rows.
    #[must_use]
    pub const fn gap(self) -> f32 {
        match self {
            Self::Compact => 4.0,
            Self::Regular | Self::Touch => 8.0,
        }
    }

    /// Space between a panel's (or a dialog body's) edge and what it
    /// holds.
    #[must_use]
    pub const fn padding(self) -> f32 {
        match self {
            Self::Compact => 8.0,
            Self::Regular | Self::Touch => 16.0,
        }
    }

    /// Width of a number box (a value beside a slider): 64 in Compact, 80
    /// otherwise.
    #[must_use]
    pub const fn number_box(self) -> f32 {
        match self {
            Self::Compact => NUMBER_BOX_COMPACT,
            Self::Regular | Self::Touch => NUMBER_BOX_REGULAR,
        }
    }
}

/// How far a surface floats above the page: its shadow. The interface is
/// flat: only floating surfaces (menus, popovers, tooltips, notices,
/// dialogs) cast a shadow, and all the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Elevation {
    /// Docked panels and cards: no shadow.
    Flat,
    /// Palettes pulled out of the dock: no shadow either (a hairline
    /// edges them).
    Raised,
    /// Menus, popovers, tooltips, notices: the one shadow.
    Floating,
    /// Dialogs, sheets, the command palette: the same one shadow.
    Modal,
}

impl Elevation {
    /// Every level, lowest first.
    pub const ALL: [Self; 4] = [Self::Flat, Self::Raised, Self::Floating, Self::Modal];

    /// `true` when it casts the shadow.
    #[must_use]
    pub const fn casts_shadow(self) -> bool {
        matches!(self, Self::Floating | Self::Modal)
    }
}

/// What lies over what, lowest first. The one place that maps Sue's
/// layers to egui's [`Order`](egui::Order).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Layer {
    /// The page: bars, docked palettes, the canvas.
    Page,
    /// Palettes pulled out of the dock.
    FloatingPalette,
    /// Menus, dropdown lists, pickers.
    Popover,
    /// Dialogs and sheets, over their scrim.
    Dialog,
    /// Notices. The tooltip of a button in one lies over it.
    Toast,
    /// Tooltips, over everything but what is dragged.
    Tooltip,
    /// What is being dragged, and where it would land.
    Drag,
}

impl Layer {
    /// Every layer, lowest first.
    pub const ALL: [Self; 7] = [
        Self::Page,
        Self::FloatingPalette,
        Self::Popover,
        Self::Dialog,
        Self::Toast,
        Self::Tooltip,
        Self::Drag,
    ];

    /// The egui order of this layer. egui has five orders for Sue's seven
    /// layers: within one order, what was opened or touched last is on
    /// top, which is what popovers, dialogs and toasts want of each other.
    #[must_use]
    pub const fn order(self) -> egui::Order {
        match self {
            Self::Page => egui::Order::Background,
            Self::FloatingPalette => egui::Order::Middle,
            Self::Popover | Self::Dialog | Self::Toast => egui::Order::Foreground,
            Self::Tooltip => egui::Order::Tooltip,
            Self::Drag => egui::Order::Debug,
        }
    }

    /// The egui layer of this order named `id`.
    #[must_use]
    pub fn id(self, id: egui::Id) -> egui::LayerId {
        egui::LayerId::new(self.order(), id)
    }
}

/// The type scale: one family (Inter, Hack for Mono), these sizes and
/// weights, and a line height of about 1.4 times the size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRole {
    /// 12 Regular: secondary lines, hints, units, table headers.
    Caption,
    /// 13 Regular: everything by default: labels, menus, lists, inputs.
    Body,
    /// 13 Medium: the chosen tab, the selected row's name, button labels.
    BodyStrong,
    /// 15 Medium: dialog and window titles, section titles.
    Title,
    /// 20 SemiBold: page titles (the name of a Settings page).
    Heading,
    /// 28 SemiBold: the Sue START wordmark only.
    Display,
    /// 12 Regular Hack: paths, code, byte views.
    Mono,
}

impl TextRole {
    /// Every role.
    pub const ALL: [Self; 7] = [
        Self::Caption,
        Self::Body,
        Self::BodyStrong,
        Self::Title,
        Self::Heading,
        Self::Display,
        Self::Mono,
    ];

    /// The size in points.
    #[must_use]
    pub const fn size(self) -> f32 {
        match self {
            Self::Caption | Self::Mono => 12.0,
            Self::Body | Self::BodyStrong => 13.0,
            Self::Title => 15.0,
            Self::Heading => 20.0,
            Self::Display => 28.0,
        }
    }

    /// The weight of the interface font it is set in (Mono is Hack's one
    /// weight).
    #[must_use]
    pub const fn weight(self) -> Weight {
        match self {
            Self::Caption | Self::Body | Self::Mono => Weight::Regular,
            Self::BodyStrong | Self::Title => Weight::Medium,
            Self::Heading | Self::Display => Weight::SemiBold,
        }
    }

    /// The distance from one line's baseline to the next: 1.4 times the
    /// size in whole points (Caption and Mono 17, Body 18, Title 21,
    /// Heading 28), but tighter for the one large word: Display 36.
    #[must_use]
    pub const fn line_height(self) -> f32 {
        match self {
            Self::Caption | Self::Mono => 17.0,
            Self::Body | Self::BodyStrong => 18.0,
            Self::Title => 21.0,
            Self::Heading => 28.0,
            Self::Display => 36.0,
        }
    }

    /// The font.
    #[must_use]
    pub fn font(self) -> FontId {
        match self {
            Self::Mono => FontId::monospace(self.size()),
            _ => FontId::new(self.size(), weight_family(self.weight())),
        }
    }
}

/// The interface font's ascender, as a share of the size (Inter: 1984
/// of 2048 units).
const INTER_ASCENT: f32 = 1984.0 / 2048.0;
/// The interface font's cap height, as a share of the size (Inter: 1490
/// of 2048 units).
const INTER_CAP_HEIGHT: f32 = 1490.0 / 2048.0;

/// The top of a line of text of `size` points whose capitals are centered
/// on `center_y`, on a whole physical pixel: labels and values in one row
/// then share a baseline whatever their size. (For Inter this is also the
/// middle of the line box, so text egui centers by its box agrees.)
#[must_use]
pub fn cap_centered_top(center_y: f32, size: f32) -> f32 {
    snap(center_y - (INTER_ASCENT - INTER_CAP_HEIGHT / 2.0) * size)
}

/// The baseline of a line of text of `size` points whose capitals are
/// centered on `center_y`.
#[must_use]
pub fn cap_centered_baseline(center_y: f32, size: f32) -> f32 {
    cap_centered_top(center_y, size) + INTER_ASCENT * size
}
/// Relative luminance of `color` (WCAG 2), from 0 for black to 1 for
/// white. Opacity is not looked at.
fn luminance(color: Color32) -> f32 {
    let linear = |channel: u8| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

/// The contrast ratio of two colors (WCAG 2): 1 for the same color, 21 for
/// black on white.
#[must_use]
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `from` moved the share `t` of the way to `to`, channel by channel.
fn mix(from: Color32, to: Color32, t: f32) -> Color32 {
    let channel = |a: u8, b: u8| {
        let (a, b) = (f32::from(a), f32::from(b));
        (a + (b - a) * t.clamp(0.0, 1.0)).round() as u8
    };
    Color32::from_rgb(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
    )
}

/// How finely [`toward`] steps from one color to the other.
const MIX_STEPS: u16 = 64;

/// The color nearest `from`, on the way to `to` and no nearer than the
/// share `start`, that `passes`; `to` itself when none does.
/// How far the shine of [`Theme::silver`] goes toward the text color.
const SILVER_SHINE: f32 = 0.7;

fn toward(from: Color32, to: Color32, start: f32, passes: impl Fn(Color32) -> bool) -> Color32 {
    (0..=MIX_STEPS)
        .map(|step| f32::from(step) / f32::from(MIX_STEPS))
        .filter(|share| *share >= start)
        .map(|share| mix(from, to, share))
        .find(|color| passes(*color))
        .unwrap_or(to)
}

impl Theme {
    /// Width of the outline of what is chosen (a card with keyboard
    /// focus, a picked swatch).
    pub const STRONG_STROKE: f32 = 2.0;

    /// A corner radius step, in points.
    #[must_use]
    pub fn radius(&self, step: Radius) -> f32 {
        step.pt()
    }

    /// A corner radius step, as egui takes it.
    #[must_use]
    pub fn corner(&self, step: Radius) -> CornerRadius {
        CornerRadius::same(step.pt() as u8)
    }

    /// A step of the spacing scale, in points (the same as
    /// [`Space::pt`]).
    #[must_use]
    pub fn space(&self, step: Space) -> f32 {
        step.pt()
    }

    /// Space between a dialog's edge and what it holds (16).
    #[must_use]
    pub fn dialog_margin(&self) -> f32 {
        Density::Regular.padding()
    }

    /// Space between a card's edge and what it holds (12).
    #[must_use]
    pub fn card_padding(&self) -> f32 {
        Space::P12.pt()
    }

    /// Space between the rows of a form (8).
    #[must_use]
    pub fn form_row_gap(&self) -> f32 {
        Space::P8.pt()
    }

    /// Space between a form's label column and its controls (12).
    #[must_use]
    pub fn label_gap(&self) -> f32 {
        Space::P12.pt()
    }

    /// The size of a text role, in points.
    #[must_use]
    pub fn text_size(&self, role: TextRole) -> f32 {
        role.size()
    }

    /// The font of a text role.
    #[must_use]
    pub fn text_font(&self, role: TextRole) -> FontId {
        role.font()
    }

    /// The line height of a text role, in points.
    #[must_use]
    pub fn line_height(&self, role: TextRole) -> f32 {
        role.line_height()
    }

    /// How thick the lines of an icon `size` points across are: 1.5 for
    /// icons of 16 to 20 points, in step with the size outside that.
    #[must_use]
    pub fn icon_stroke(&self, size: f32) -> f32 {
        1.5 * (size / size.clamp(16.0, 20.0)).max(0.0)
    }

    /// The stroke of the focus ring: [`FOCUS_RING_WIDTH`] of
    /// `border_active`, drawn inside the control's edge.
    #[must_use]
    pub fn focus_stroke(&self) -> Stroke {
        Stroke::new(FOCUS_RING_WIDTH, self.focus())
    }

    /// The outline of what is chosen.
    #[must_use]
    pub fn selected_stroke(&self) -> Stroke {
        Stroke::new(Self::STRONG_STROKE, self.border_active)
    }

    /// The shadow of an elevation level: none for [`Elevation::Flat`] and
    /// [`Elevation::Raised`], the one shadow of floating surfaces for the
    /// others.
    #[must_use]
    pub fn elevation(&self, level: Elevation) -> Shadow {
        if !level.casts_shadow() {
            return Shadow::NONE;
        }
        Shadow {
            offset: [0, 4],
            blur: 16,
            spread: 0,
            color: self.shadow.gamma_multiply(0.5),
        }
    }

    /// The fill of a surface: 0 the page, 1 bars and panels, 2 cards and
    /// fields, 3 and up popovers (as far above the cards as those are
    /// above the panels).
    #[must_use]
    pub fn surface(&self, level: u8) -> Color32 {
        match level {
            0 => self.void,
            1 => self.panel,
            2 => self.pill,
            _ => {
                let step = |pill: u8, panel: u8| {
                    (i16::from(pill) * 2 - i16::from(panel)).clamp(0, 255) as u8
                };
                Color32::from_rgb(
                    step(self.pill.r(), self.panel.r()),
                    step(self.pill.g(), self.panel.g()),
                    step(self.pill.b(), self.panel.b()),
                )
            }
        }
    }

    /// The fill of a control under the pointer.
    #[must_use]
    pub fn fill_hover(&self) -> Color32 {
        self.hover
    }

    /// The fill of a control being pressed.
    #[must_use]
    pub fn fill_pressed(&self) -> Color32 {
        self.active
    }

    /// The fill of what is chosen. Text on it is [`Theme::text`]:
    /// secondary text need not read on it (see
    /// [`text_muted_on`](Self::text_muted_on)).
    #[must_use]
    pub fn fill_selected(&self) -> Color32 {
        self.active
    }

    /// The lit part of a value bar: the selected fill moved toward the
    /// text until it stands apart from the page
    /// ([`VALUE_FILL_CONTRAST`]), short of where the number would stop
    /// reading on it ([`VALUE_TEXT_CONTRAST`]).
    #[must_use]
    pub fn fill_value(&self) -> Color32 {
        toward(self.active, self.text, 0.0, |color| {
            contrast(color, self.void) >= VALUE_FILL_CONTRAST
                || contrast(mix(color, self.text, 1.0 / f32::from(MIX_STEPS)), self.text)
                    < VALUE_TEXT_CONTRAST
        })
    }

    /// Secondary text. It reads (4.5 to 1) on every surface and on a
    /// hovered control.
    #[must_use]
    pub fn text_muted(&self) -> Color32 {
        self.muted
    }

    /// Secondary text on `fill`: the muted color where that reads, else
    /// as much nearer the text color as it takes.
    #[must_use]
    pub fn text_muted_on(&self, fill: Color32) -> Color32 {
        toward(self.muted, self.text, 0.0, |color| {
            contrast(color, fill) >= TEXT_CONTRAST
        })
    }

    /// The text and icons of what cannot be used now, on `surface`: the
    /// text color at 38 percent over it, or as much more as it takes to
    /// reach 3 to 1. The one rule for every disabled thing.
    #[must_use]
    pub fn text_disabled(&self, surface: Color32) -> Color32 {
        toward(surface, self.text, 0.38, |color| {
            contrast(color, surface) >= EDGE_CONTRAST
        })
    }

    /// The outline of fields and cards on `surface`: the border color
    /// moved toward the text color until it reaches 3 to 1.
    #[must_use]
    pub fn border_strong_on(&self, surface: Color32) -> Color32 {
        toward(self.border, self.text, 0.0, |color| {
            contrast(color, surface) >= EDGE_CONTRAST
        })
    }

    /// The outline of fields and cards, wherever they lie: it reaches 3 to
    /// 1 on the page, on panels and on cards alike.
    #[must_use]
    pub fn border_strong(&self) -> Color32 {
        toward(self.border, self.text, 0.0, |color| {
            (0..=2).all(|level| contrast(color, self.surface(level)) >= EDGE_CONTRAST)
        })
    }

    /// Silver: a metallic gray for a large word that should shine without
    /// shouting (the START of Sue START). The lower tone starts at the
    /// muted color and moves toward the text color only until it reads on
    /// the page as large text must (3 to 1), so it holds in every theme
    /// and stands apart from the text color. [`Theme::silver_shine`] is
    /// the bright upper tone drawn over it.
    #[must_use]
    pub fn silver(&self) -> Color32 {
        let page = self.surface(0);
        toward(self.muted, self.text, 0.0, |color| {
            contrast(color, page) >= EDGE_CONTRAST
        })
    }

    /// The bright upper tone of [`Theme::silver`]: most of the way to the
    /// text color, so the word looks lit from above like polished metal.
    #[must_use]
    pub fn silver_shine(&self) -> Color32 {
        mix(self.silver(), self.text, SILVER_SHINE)
    }

    /// The color of the focus ring.
    #[must_use]
    pub fn focus(&self) -> Color32 {
        self.border_active
    }

    /// Red for a Record control. Keep the glyph and label readable when
    /// the pointer moves over the button, including on a custom palette.
    #[must_use]
    pub fn record_ink(&self) -> Color32 {
        let red = Color32::from_rgb(255, 70, 76);
        toward(red, self.text, 0.0, |ink| {
            contrast(ink, self.panel) >= TEXT_CONTRAST
                && contrast(ink, self.fill_hover()) >= TEXT_CONTRAST
                && contrast(ink, self.fill_pressed()) >= EDGE_CONTRAST
        })
    }

    /// The dimmed backdrop behind dialogs and sheets.
    #[must_use]
    pub fn scrim(&self) -> Color32 {
        self.shadow.gamma_multiply(0.45)
    }

    /// What deletes or cannot be undone, and errors. The text color in the
    /// shipped themes, which stay monochrome: such things are always
    /// drawn with a glyph too, never told apart by color alone.
    #[must_use]
    pub fn danger(&self) -> Color32 {
        self.text
    }

    /// Warnings. See [`danger`](Self::danger).
    #[must_use]
    pub fn warning(&self) -> Color32 {
        self.text
    }

    /// What went well. See [`danger`](Self::danger).
    #[must_use]
    pub fn success(&self) -> Color32 {
        self.text
    }

    /// Notes. See [`danger`](Self::danger).
    #[must_use]
    pub fn info(&self) -> Color32 {
        self.text
    }

    /// Links. See [`danger`](Self::danger).
    #[must_use]
    pub fn link(&self) -> Color32 {
        self.text
    }
}

#[cfg(test)]
mod tests {
    use sue_rice::RiceSchema;

    use super::*;

    /// Sue's theme with each built-in preset's colors.
    fn presets() -> Vec<(String, Theme)> {
        let mut rice = RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
        crate::register_rice(&mut rice).unwrap();
        let sue = Theme::from_rice(&rice);
        sue_rice::builtin_presets()
            .iter()
            .map(|preset| (preset.id.clone(), sue.with_preset(preset)))
            .collect()
    }

    fn default_theme() -> Theme {
        let mut rice = RiceSchema::new();
        crate::register_rice(&mut rice).unwrap();
        Theme::from_rice(&rice)
    }

    #[test]
    fn contrast_is_the_wcag_ratio() {
        let (black, white) = (Color32::BLACK, Color32::WHITE);
        assert!((contrast(black, white) - 21.0).abs() < 1e-3);
        assert!((contrast(white, black) - 21.0).abs() < 1e-3);
        assert!((contrast(white, white) - 1.0).abs() < 1e-6);
        // The gray that is 4.5 to 1 on white, as the standard's own
        // examples have it.
        assert!(contrast(Color32::from_gray(0x76), white) >= 4.5);
        assert!(contrast(Color32::from_gray(0x78), white) < 4.5);
    }

    #[test]
    fn record_stands_out_on_both_palette_backgrounds() {
        for (id, theme) in presets() {
            let ink = theme.record_ink();
            assert!(ink.r() > ink.g() && ink.r() > ink.b(), "{id}");
            assert!(contrast(ink, theme.panel) >= TEXT_CONTRAST, "{id}");
            assert!(contrast(ink, theme.fill_hover()) >= TEXT_CONTRAST, "{id}");
            assert!(contrast(ink, theme.fill_pressed()) >= EDGE_CONTRAST, "{id}");
        }
    }

    #[test]
    fn every_preset_reads() {
        let presets = presets();
        assert_eq!(presets.len(), 2);
        for (id, theme) in &presets {
            let surfaces: Vec<Color32> = (0..=3).map(|level| theme.surface(level)).collect();
            let fills = [
                theme.fill_hover(),
                theme.fill_pressed(),
                theme.fill_selected(),
            ];
            // Text reads on every surface and on every state of a control.
            for ground in surfaces.iter().chain(&fills) {
                let ratio = contrast(theme.text, *ground);
                assert!(ratio >= TEXT_CONTRAST, "{id}: text on {ground:?} {ratio}");
                for role in [
                    theme.danger(),
                    theme.warning(),
                    theme.success(),
                    theme.info(),
                    theme.link(),
                ] {
                    assert!(contrast(role, *ground) >= TEXT_CONTRAST, "{id} {ground:?}");
                }
                // Secondary text too, once it is asked what it lies on.
                let muted = contrast(theme.text_muted_on(*ground), *ground);
                assert!(muted >= TEXT_CONTRAST, "{id}: muted on {ground:?} {muted}");
            }
            // Secondary text as it is reads on every surface and on a
            // hovered control.
            for ground in surfaces.iter().chain([&theme.fill_hover()]) {
                let ratio = contrast(theme.text_muted(), *ground);
                assert!(ratio >= TEXT_CONTRAST, "{id}: muted on {ground:?} {ratio}");
                assert_eq!(theme.text_muted_on(*ground), theme.muted, "{id}");
            }
            // Outlines, the focus ring and disabled text reach 3 to 1.
            for ground in &surfaces {
                let focus = contrast(theme.focus(), *ground);
                assert!(focus >= EDGE_CONTRAST, "{id}: focus on {ground:?} {focus}");
                let edge = contrast(theme.border_strong_on(*ground), *ground);
                assert!(edge >= EDGE_CONTRAST, "{id}: edge on {ground:?} {edge}");
                let off = contrast(theme.text_disabled(*ground), *ground);
                assert!(off >= EDGE_CONTRAST, "{id}: disabled on {ground:?} {off}");
                // Disabled text is fainter than secondary text.
                assert!(
                    off < contrast(theme.text_muted(), *ground),
                    "{id} {ground:?}"
                );
            }
            for ground in &surfaces[..3] {
                let edge = contrast(theme.border_strong(), *ground);
                assert!(edge >= EDGE_CONTRAST, "{id}: edge on {ground:?} {edge}");
            }
            for ground in &fills {
                let focus = contrast(theme.focus(), *ground);
                assert!(focus >= EDGE_CONTRAST, "{id}: focus on {ground:?} {focus}");
            }
            // A hairline is its own gray: neither the hover fill nor the
            // surface it is drawn on.
            assert_ne!(theme.border, theme.hover, "{id}");
            assert!(surfaces[..3].iter().all(|ground| *ground != theme.border));
            // Every role is a gray.
            for color in [
                theme.surface(3),
                theme.border_strong(),
                theme.text_disabled(theme.panel),
                theme.text_muted_on(theme.active),
                theme.scrim(),
            ] {
                assert!(color.r() == color.g() && color.g() == color.b(), "{id}");
            }
        }
    }

    #[test]
    fn the_redesign_contrast_rules_hold_in_both_presets() {
        for (id, theme) in &presets() {
            let panel = theme.panel;
            let text = contrast(theme.text, panel);
            assert!(text >= PRIMARY_TEXT_CONTRAST, "{id}: text on panel {text}");
            let muted = contrast(theme.muted, panel);
            assert!(muted >= MUTED_TEXT_CONTRAST, "{id}: muted on panel {muted}");
            let off = contrast(theme.text_disabled(panel), panel);
            assert!(
                off >= DISABLED_TEXT_CONTRAST,
                "{id}: disabled on panel {off}"
            );
            // A hairline stands apart from the page, the panels and the
            // fields it separates.
            for (name, ground) in [
                ("void", theme.void),
                ("panel", theme.panel),
                ("pill", theme.pill),
            ] {
                let edge = contrast(theme.border, ground);
                assert!(edge >= HAIRLINE_CONTRAST, "{id}: hairline on {name} {edge}");
            }
            let chosen = contrast(theme.active, panel);
            assert!(
                chosen >= CHOSEN_FILL_CONTRAST,
                "{id}: chosen fill on panel {chosen}"
            );
        }
    }

    #[test]
    fn a_value_bar_lit_part_stands_apart_and_its_number_reads() {
        for (id, theme) in &presets() {
            let lit = theme.fill_value();
            let apart = contrast(lit, theme.void);
            assert!(apart >= VALUE_FILL_CONTRAST, "{id}: lit on void {apart}");
            let reads = contrast(theme.text, lit);
            assert!(reads >= VALUE_TEXT_CONTRAST, "{id}: number on lit {reads}");
            let page = contrast(theme.text, theme.void);
            assert!(page >= VALUE_TEXT_CONTRAST, "{id}: number on void {page}");
        }
    }

    #[test]
    fn radii_are_small_and_there_are_no_pills() {
        let theme = default_theme();
        let radii: Vec<f32> = Radius::ALL.iter().map(|step| theme.radius(*step)).collect();
        assert_eq!(radii, [2.0, 3.0, 3.0, 5.0, 5.0]);
        assert_eq!(theme.corner(Radius::Md), CornerRadius::same(3));
        assert_eq!(theme.corner(Radius::Xl), CornerRadius::same(5));
        // Inner corners share the outer corner's center, down to 2.
        assert_eq!(nested_radius(14.0, 8.0), 6.0);
        assert_eq!(nested_radius(6.0, 8.0), 2.0);
        assert_eq!(nested_radius(1.0, 8.0), 1.0);
        assert_eq!(nested_radius(0.0, 4.0), 0.0);
    }

    #[test]
    fn spacing_is_the_eight_steps_of_the_scale() {
        let theme = default_theme();
        let steps: Vec<f32> = Space::ALL.iter().map(|step| theme.space(*step)).collect();
        assert_eq!(steps, [2.0, 4.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0]);
        assert_eq!(theme.dialog_margin(), 16.0);
        assert_eq!(theme.card_padding(), 12.0);
        assert_eq!(theme.form_row_gap(), 8.0);
        assert_eq!(theme.label_gap(), 12.0);
        // Every size token is on the 4 point grid (the 2 step and the
        // hairline aside).
        for size in [
            MENU_BAR_HEIGHT,
            COMMAND_BAR_HEIGHT,
            CANVAS_TAB_STRIP_HEIGHT,
            DIALOG_TITLE_HEIGHT,
            TOOL_COLUMN_WIDTH,
            TOOL_BUTTON,
            TOOL_ICON,
            SCROLL_BAR_WIDTH,
            NUMBER_BOX_COMPACT,
            NUMBER_BOX_REGULAR,
            BUTTON_MIN_WIDTH,
            BUTTON_PADDING,
            SLIDER_TRACK,
            CHECKBOX,
            FORM_LABEL_MAX_WIDTH,
        ] {
            assert_eq!(size % 4.0, 0.0, "{size}");
        }
        // The dock's tab strip is the one bar of 26.
        assert_eq!(DOCK_TAB_STRIP_HEIGHT, 26.0);
    }

    #[test]
    fn the_type_scale_has_four_sizes_two_weights_and_a_floor() {
        let theme = default_theme();
        let sizes: Vec<f32> = TextRole::ALL
            .iter()
            .map(|role| theme.text_size(*role))
            .collect();
        assert_eq!(sizes, [12.0, 13.0, 13.0, 15.0, 20.0, 28.0, 12.0]);
        assert!(sizes.iter().all(|size| *size >= MIN_TEXT_SIZE));
        // The one exception, the brush size numbers, is below the floor.
        const { assert!(BRUSH_SIZE_NUMBER < MIN_TEXT_SIZE) };
        let lines: Vec<f32> = TextRole::ALL
            .iter()
            .map(|role| role.line_height())
            .collect();
        assert_eq!(lines, [17.0, 18.0, 18.0, 21.0, 28.0, 36.0, 17.0]);
        assert_eq!(TextRole::Body.weight(), Weight::Regular);
        assert_eq!(TextRole::BodyStrong.weight(), Weight::Medium);
        assert_eq!(TextRole::Title.weight(), Weight::Medium);
        assert_eq!(TextRole::Heading.weight(), Weight::SemiBold);
        assert_eq!(
            theme.text_font(TextRole::Mono).family,
            egui::FontFamily::Monospace
        );
        assert_eq!(
            theme.text_font(TextRole::Body),
            FontId::new(13.0, egui::FontFamily::Proportional)
        );
        assert_eq!(
            theme.text_font(TextRole::Title),
            FontId::new(15.0, weight_family(Weight::Medium))
        );
    }

    #[test]
    fn text_of_any_size_centered_on_one_line_shares_its_capitals_middle() {
        set_pixels_per_point(1.0);
        // The middle of the capitals of 12 and 15 point text centered on
        // one row lies on that row's middle, to a pixel.
        for size in [12.0, 13.0, 15.0, 20.0] {
            let top = cap_centered_top(50.0, size);
            let cap_middle = top + (INTER_ASCENT - INTER_CAP_HEIGHT / 2.0) * size;
            assert!((cap_middle - 50.0).abs() <= 0.5, "{size}: {cap_middle}");
            assert_eq!(top.fract(), 0.0, "on a whole pixel");
            let baseline = cap_centered_baseline(50.0, size);
            assert!((baseline - top - INTER_ASCENT * size).abs() < 1e-4);
        }
    }

    #[test]
    fn hairlines_are_one_pixel_and_edges_land_on_pixels() {
        for ppp in [1.0, 1.25, 1.5, 1.75, 2.0] {
            set_pixels_per_point(ppp);
            assert!((hairline_width() * ppp - 1.0).abs() < 1e-5, "{ppp}");
            let rect = snap_rect(Rect::from_min_max(
                Pos2::new(10.3, 7.7),
                Pos2::new(99.9, 33.1),
            ));
            for edge in [rect.min.x, rect.min.y, rect.max.x, rect.max.y] {
                let pixels = edge * ppp;
                assert!((pixels - pixels.round()).abs() < 1e-3, "{ppp}: {edge}");
            }
            let line = snap_line(20.2) * ppp;
            assert!((line.fract() - 0.5).abs() < 1e-3, "{ppp}: {line}");
        }
        set_pixels_per_point(1.0);
    }

    #[test]
    fn densities_grow_from_palettes_to_touch() {
        let sizes = |density: Density| {
            [
                density.control_height(),
                density.icon_button(),
                density.icon(),
                density.row(),
                density.tab_strip(),
                density.min_hit(),
                density.gap(),
                density.padding(),
                density.number_box(),
            ]
        };
        assert_eq!(
            sizes(Density::Compact),
            [24.0, 24.0, 16.0, 24.0, 26.0, 24.0, 4.0, 8.0, 64.0]
        );
        assert_eq!(
            sizes(Density::Regular),
            [28.0, 28.0, 16.0, 28.0, 28.0, 28.0, 8.0, 16.0, 80.0]
        );
        assert_eq!(
            sizes(Density::Touch),
            [44.0, 44.0, 22.0, 44.0, 44.0, 44.0, 8.0, 16.0, 80.0]
        );
        for density in Density::ALL {
            // One control height per density, and nothing that takes a
            // click is smaller than the hit area.
            assert_eq!(density.control_height(), density.row());
            assert!(density.control_height() >= density.min_hit());
            assert!(density.icon_button() >= density.min_hit());
            assert!(density.icon() < density.icon_button());
        }
    }

    #[test]
    fn a_density_reaches_everything_drawn_inside_its_scope() {
        let ctx = egui::Context::default();
        let mut seen = Vec::new();
        let mut done = ctx.run_ui(egui::RawInput::default(), |ui| {
            seen.push(Density::of(ui));
            Density::Compact.scope(ui, |ui| {
                seen.push(Density::of(ui));
                ui.horizontal(|ui| {
                    ui.vertical(|ui| seen.push(Density::of(ui)));
                    // The nearest scope wins.
                    Density::Regular.scope(ui, |ui| seen.push(Density::of(ui)));
                });
            });
            seen.push(Density::of(ui));
        });
        done.textures_delta.clear();
        assert_eq!(
            seen,
            [
                Density::Regular,
                Density::Compact,
                Density::Compact,
                Density::Regular,
                Density::Regular
            ]
        );
        // A touch layout is touch sized whatever a scope says.
        ctx.data_mut(|data| data.insert_temp(egui::Id::NULL.with("sue-touch"), true));
        let mut touch = None;
        let mut done = ctx.run_ui(egui::RawInput::default(), |ui| {
            Density::Compact.scope(ui, |ui| touch = Some(Density::of(ui)));
        });
        done.textures_delta.clear();
        assert_eq!(touch, Some(Density::Touch));
    }

    #[test]
    fn only_floating_surfaces_cast_the_one_shadow() {
        let theme = default_theme();
        for level in [Elevation::Flat, Elevation::Raised] {
            assert_eq!(theme.elevation(level), Shadow::NONE, "{level:?}");
        }
        assert_eq!(
            theme.elevation(Elevation::Floating),
            theme.elevation(Elevation::Modal)
        );
        assert!(theme.elevation(Elevation::Modal).blur > 0);
        assert_eq!(theme.shadow(), theme.elevation(Elevation::Floating));
    }

    #[test]
    fn layers_never_go_down_in_eguis_order() {
        let orders: Vec<egui::Order> = Layer::ALL.iter().map(|layer| layer.order()).collect();
        assert!(orders.is_sorted(), "{orders:?}");
        assert!(Layer::ALL.is_sorted());
        // What is dragged is over the tooltips, and those over the rest.
        assert!(Layer::Drag.order() > Layer::Tooltip.order());
        assert!(Layer::Tooltip.order() > Layer::Toast.order());
        // Popovers, dialogs and toasts share an order: the one opened
        // last is on top.
        assert_eq!(Layer::Popover.order(), Layer::Toast.order());
        assert_eq!(Layer::Page.order(), egui::Order::Background);
        assert_eq!(Layer::FloatingPalette.order(), egui::Order::Middle);
        assert_eq!(
            Layer::Dialog.id(egui::Id::unique("x")).order,
            egui::Order::Foreground
        );
    }

    #[test]
    fn strokes_have_one_rule() {
        let theme = default_theme();
        set_pixels_per_point(1.0);
        assert_eq!(theme.hairline().width, 1.0);
        assert_eq!(
            theme.focus_stroke(),
            Stroke::new(FOCUS_RING_WIDTH, theme.border_active)
        );
        // WCAG 2.2 focus appearance: at least a 2 px perimeter.
        assert_eq!(theme.focus_stroke().width, 2.0);
        assert_eq!(theme.selected_stroke().width, 2.0);
        for size in [16.0, 18.0, 20.0] {
            assert_eq!(theme.icon_stroke(size), 1.5);
        }
        assert_eq!(theme.icon_stroke(8.0), 0.75);
        assert_eq!(theme.icon_stroke(40.0), 3.0);
    }

    #[test]
    fn surfaces_step_up_and_the_scrim_dims() {
        let theme = default_theme();
        assert_eq!(theme.surface(0), Color32::from_gray(0x2b));
        assert_eq!(theme.surface(1), Color32::from_gray(0x3a));
        assert_eq!(theme.surface(2), Color32::from_gray(0x44));
        assert_eq!(theme.surface(3), Color32::from_gray(0x4e));
        assert_eq!(theme.surface(9), theme.surface(3));
        assert_eq!(theme.scrim(), theme.shadow.gamma_multiply(0.45));
        assert!(theme.scrim().a() > 0 && theme.scrim().a() < 255);
        // Disabled text starts at 38 percent of the way to the text.
        assert_eq!(theme.text_disabled(theme.panel), Color32::from_gray(0x83));
        assert_eq!(theme.border, Color32::from_gray(0x16));
    }
}
