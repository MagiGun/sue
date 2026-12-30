//! Sue's design system: the tokens every surface is drawn from and the
//! focus ring.
//!
//! - [`tokens`]: radii, the spacing scale, control sizes per [`Density`],
//!   the type scale, strokes, elevation, the layer order and the color
//!   roles. All of them are read from a [`Theme`](crate::Theme), which
//!   reads them from the rice, so a settings file restyles every one.
//! - [`focus`]: the focus ring, and a [`FocusScope`] that gives a group of
//!   controls a first focus, keeps Tab inside it and walks it with the
//!   arrow keys.
//!
//! The components built on these (buttons, fields, menus, dialogs) get one
//! file each beside these three.
//!
//! - [`mod@button`]: buttons in four kinds, toggle, icon and split buttons,
//!   links.
//! - [`choice`]: checkboxes, radio buttons, switches, segmented strips
//!   and chips.
//! - [`tabs`]: the tab strip (icons and names, folding to icons, dragged
//!   to reorder and torn off) and the column of side tabs.
//! - [`mod@card`]: cards, groups and sections, tiles and thumbnail cards.
//! - [`list`]: list rows, tree rows, the empty state, dividers and
//!   headings.
//! - [`progress`]: the progress bar, the spinner and the skeleton.
//! - [`property`]: the property grid, the one row layout of a
//!   palette's settings.
//! - [`scroll`]: the scroll view, with thin bars over its content and
//!   edges that fade where there is more.
//! - [`mod@splitter`]: the line between two panes.
//! - [`input`]: text, search and number fields, the dropdown and the
//!   combo box.
//! - [`mod@slider`]: the slider, the tall opacity slider and the range.
//! - [`dial`]: the angle dial and the knob, round controls with an
//!   optional button in their middle.
//! - [`menu`]: the one menu of the menu bar, the Sue menu, context menus
//!   and popovers.
//! - [`mod@pie`]: up to eight items in a ring at the pointer, picked by
//!   their direction.
//! - [`mod@tooltip`]: tooltips and the note beside a menu row.
//! - [`dialog`]: the dialog host, the confirmation, the sheet and form
//!   rows.
//! - [`toast`]: the stack of notices above the status bar.

pub mod button;
pub mod card;
pub mod choice;
pub mod dial;
pub mod dialog;
pub mod focus;
pub mod input;
pub mod list;
pub mod menu;
pub mod pie;
pub mod progress;
pub mod property;
pub mod scroll;
pub mod slider;
pub mod splitter;
pub mod tabs;
pub mod toast;
pub mod tokens;
pub mod tooltip;

pub use button::{
    Button, ButtonKind, IconButton, Link, SidebarButton, SplitButton, SplitResponse, button,
    icon_button, link, sidebar_button, split_button, toggle_button,
};
pub use card::{
    Card, Thumbnail, ThumbnailCard, ThumbnailOutput, Tile, card, group, section, thumbnail_card,
    tile,
};
pub use choice::{
    Check, Chip, ChipResponse, Marked, Segmented, SegmentedResponse, checkbox, chip, radio, rove,
    segmented, switch,
};
pub use dial::{Dial, DialResponse, Zero, angle_dial, dial_side, knob, paint_compass, whole_turn};
pub use dialog::{
    Answer, Dialog, DialogHost, DialogResponse, FormGrid, Sheet, SheetResponse, confirm, form_grid,
    form_row,
};
pub use focus::{FocusScope, Roving, focus_ring, focus_visible, paint_focus_ring, watch_focus};
pub use input::{
    Combo, Dropdown, NumberField, TextField, combo, dropdown, number_field, picker_box,
    search_field, text_field,
};
pub use list::{
    EmptyState, Leading, ListRow, RowAction, RowOutput, TreeOutput, TreeRow, divider, empty_state,
    heading, list_row, tree_row,
};
pub use menu::{MenuEvent, MenuRequest, MenuState, context_menu, open_context_menu, popover};
pub use pie::{PieFace, PieItem, PieResponse, pie, pie_center, pie_item_center, pie_pick};
pub use progress::{
    ProgressBar, Skeleton, Spinner, paint_skeleton, progress_bar, skeleton, spinner,
};
pub use property::{
    PROPERTY_LABEL_WIDTH, PropertyGrid, PropertyRow, property_grid, property_label,
};
pub use scroll::ScrollView;
pub use slider::{RangeSlider, Scale, Slider, TallSlider, range, slider, tall_slider, tall_track};
pub use splitter::{SplitAxis, Splitter, splitter};
pub use tabs::{SideOutput, SidebarTabs, Tab, TabStrip, TabsOutput, sidebar_tabs, tab_strip};
pub use toast::{Toast, ToastEvent, ToastId, ToastRects, Toasts, Tone};
pub use tokens::{
    BRUSH_SIZE_NUMBER, BUTTON_MIN_WIDTH, BUTTON_PADDING, CANVAS_TAB_STRIP_HEIGHT, CHECKBOX,
    CHOSEN_FILL_CONTRAST, COMMAND_BAR_HEIGHT, DIALOG_TITLE_HEIGHT, DISABLED_TEXT_CONTRAST,
    DOCK_TAB_STRIP_HEIGHT, Density, EDGE_CONTRAST, Elevation, FOCUS_RING_WIDTH,
    FORM_LABEL_MAX_WIDTH, HAIRLINE_CONTRAST, Layer, MENU_BAR_HEIGHT, MIN_TEXT_SIZE,
    MUTED_TEXT_CONTRAST, NUMBER_BOX_COMPACT, NUMBER_BOX_REGULAR, PRIMARY_TEXT_CONTRAST, Radius,
    SCROLL_BAR_WIDTH, SIDEBAR_WIDTH, SLIDER_THUMB, SLIDER_TRACK, Space, TEXT_CONTRAST, TOOL_BUTTON,
    TOOL_COLUMN_WIDTH, TOOL_ICON, TOOLTIP_DELAY_SECONDS, TextRole, cap_centered_baseline,
    cap_centered_top, contrast, follow_pixels, hairline_width, nested_radius, pixels_per_point,
    set_pixels_per_point, snap, snap_line, snap_rect,
};
pub use tooltip::{Side, Tip, tip_beside, tooltip};

/// `at` on the screen, in the points `ui` is laid out in. The two differ
/// on a layer that is drawn larger or smaller, as a graph of nodes is.
pub(crate) fn within(ui: &egui::Ui, at: egui::Pos2) -> egui::Pos2 {
    match ui.ctx().layer_transform_from_global(ui.layer_id()) {
        Some(inwards) => inwards * at,
        None => at,
    }
}

/// Where `rect` of `ui` is on the screen (see [`within`]).
pub(crate) fn on_screen(ui: &egui::Ui, rect: egui::Rect) -> egui::Rect {
    match ui.ctx().layer_transform_to_global(ui.layer_id()) {
        Some(outwards) => outwards * rect,
        None => rect,
    }
}
