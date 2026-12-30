//! # sue-wm: Sue's shell
//!
//! Every studio, tool and window is a [`SueApplet`] registered at runtime
//! with the [`Launchpad`]. The [`Shell`] draws Sue's window with egui: a top
//! bar with the Sue button in its corner (the Sue menu, a
//! [`MenuBar::dropdown`]) followed by the open studio's or tool's menus,
//! the page under it (Sue START, the recent projects, or the studio or
//! tool itself), a status bar,
//! a fuzzy command [`Palette`] and the Settings window.
//!
//! The interface does not animate: pages, menus and windows appear and go
//! at once. [`solve_layout`] places the bars and the page for every
//! form factor, and [`FrameScheduler`] keeps the frame cap of the hardware
//! profile. The [`Theme`] binds the rice palette into egui's style. Text
//! fields edit the arena in place through [`ArenaText`] and become undo
//! steps through [`Typing`] (backbone rule 2).
//!
//! Every string the shell shows comes from the language database
//! (`sue-lang`, namespace `wm`), in the language [`lang`] picks for Sue or
//! for the studio or tool being drawn.
//!
//! Specification: `HUMANZ.md` §3.2 to §3.6.

/// Text from the language database's `wm` namespace.
macro_rules! tr {
    ($($arg:tt)*) => { sue_lang::tr!("wm", $($arg)*) };
}

pub mod about;
mod applet;
pub mod brand;
mod catalog;
mod color_pick;
pub mod commands;
mod config;
pub mod cover;
mod density;
pub mod dock;
mod error;
pub mod export;
pub mod files;
pub mod fonts;
pub mod icons;
pub mod job_list;
pub mod keepsakes;
pub mod keys;
mod lang;
mod launchpad;
mod layout;
mod menubar;
pub mod packages;
mod palette;
mod plain;
pub mod scale;
mod scheduler;
pub mod shared;
mod shell;
pub mod shortcuts;
pub mod start;
mod text;
mod theme;
mod transfers;
mod transport;
pub mod ui;
pub mod widgets;
mod work;
mod world;

pub use applet::{
    AppletContext, AppletError, AppletId, AppletManifest, AppletRole, BrushImport, FilePick,
    FileTemplate, FileType, PaletteEntry, PlaybackCursor, ShellRequest, ShellView, StartSample,
    SueAction, SueApplet, Tick, sue_menu,
};
pub use catalog::{
    Catalog, Choice, CommandButton, InfoTable, KeyCommand, KeyGroup, KeyMap, Property,
    PropertyGroup, SettingsGroup, SettingsItem, SettingsPage,
};
pub use color_pick::{
    ColorPick, WheelColor, WheelShape, alpha_bar, checker_fill, color_button, color_code,
    color_wheel, hls_of, hsv_of, parse_rgb_code, rgb_of, set_wheel_shape, swatch, wheel_shape,
};
pub use commands::{Call, Command, CommandRegistry, Facts, Flags};
pub use config::{Keymap, WmConfig, register_rice, rice_declarations};
pub use error::WmError;
pub use export::{ExportDialog, ExportPage, PictureSettings, SizeMode, SoundSettings};
pub use job_list::{JobList, JobListRequest, JobOutput, RunSummary, Start, Treatment};
pub use lang::{
    LANGUAGE_KEY, applet_language, applet_language_choices, language_declaration, language_key,
    rice_section, sue_language, sue_language_choices,
};
pub use launchpad::{AppletFactory, Applets, Launchpad};
pub use layout::{
    LayoutMetrics, LayoutRequest, LayoutSolution, bar_height, sheet_rect, solve_layout,
};
pub use menubar::{ItemState, Menu, MenuBar, MenuItem, context_items};
pub use menubar::{Skeleton, Slot, note_coming_later, note_needs_selection};
pub use palette::{Palette, PaletteOutcome, fuzzy_score};
pub use plain::plain_error;
pub use scheduler::{Damage, FrameScheduler, FrameTicket, RenderDemand};
pub use shell::view_key;
pub use shell::{
    HubRow, INTERFACE_KEY, OPEN_AT_LAUNCH_KEY, Shell, ShellIo, StartButton, opens_in_workspace,
    profile_label,
};
pub use text::{ArenaText, TYPING_PAUSE, Typing};
pub use theme::{COLOR_KEYS, Theme};
pub use transfers::{Transfer, TransferKind, TransferState, Transfers};
pub use transport::{Clip, ClipSource, Transport, pcm_of};
pub use work::{
    Autosave, Kept, LabelEdit, RecentFile, RecoveryPoint, RecoveryPoints, WorkList, ago, date_of,
    person, unix_now,
};
pub use world::{ArenaEdit, Batch, RiceEdit, World};
