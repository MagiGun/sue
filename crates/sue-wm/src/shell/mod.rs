//! The shell: Sue's whole window as one immediate-mode egui frame.
//!
//! A top bar runs across the window. The Sue button sits once, in its top
//! left corner, and opens the Sue menu: on Sue START only the command
//! palette, Check for Updates, Settings and Quit; in the workspace also
//! Sue START, the applets' own submenus and the interface. The studio or
//! tool filling the page draws its own menus right after it
//! ([`SueApplet::bar_ui`](crate::SueApplet::bar_ui)). Under the bar is the
//! page: Sue START (the recent projects), or the studio or tool itself;
//! messages show as notices at its bottom. The command palette and the
//! Settings window float over everything. Nothing here names an applet: the menus
//! and the palette are read from the registered manifests.
//!
//! Nothing here animates: a page, a window or the palette is there or it
//! is not. While something asks for frames (a stroke, a progress bar) the
//! loop runs at the display rate; once nothing does (plus a short grace
//! period) it sleeps at 0 FPS.

use std::path::PathBuf;
use std::time::Duration;

use sue_platform::time::Instant;

use egui::{Align, Layout, Rect, Ui, UiBuilder, vec2};
use sue_core::{ReversibleTransaction, UndoStack};
use sue_platform::{AudioSink, FormFactor, FramePacing, SafeAreaInsets, TextureUpload};
use sue_rice::{HardwareProfile, RiceSchema, RiceValue};

use crate::palette::Palette;
use crate::ui::dialog::places as dialog_places;
use crate::{
    AppletContext, AppletId, AppletRole, Applets, Catalog, FilePick, FrameScheduler, LayoutRequest,
    MenuBar, MenuItem, ShellRequest, ShellView, Theme, Transport, Typing, WmConfig, WorkList,
    World, solve_layout,
};

mod about;
mod bar;
mod command_palette;
mod hub;
mod keys;
mod quit;
mod recovery;
mod shared;
mod status;
mod sue_menu;
mod window;

pub use hub::{HubRow, StartButton};
pub use window::view_key;

/// Where Sue opens at launch, Sue START or the workspace.
pub const OPEN_AT_LAUNCH_KEY: &str = "launchpad.open_at_launch";

/// The rice key of the layout the whole app uses: `auto`, `desktop`,
/// `tablet` or `phone`.
pub const INTERFACE_KEY: &str = "display.interface";

/// How much of the screen's height the window takes in a phone's shape.
const PHONE_TALL: f32 = 7.0 / 8.0;

/// What the window was before it took a phone's shape.
struct BeforePhone {
    size: egui::Vec2,
    maximized: bool,
}

/// A hardware profile as people read it, e.g. `Legacy Low Spec`.
#[must_use]
pub fn profile_label(profile: HardwareProfile) -> String {
    profile
        .rice_name()
        .split('-')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `true` when `rice` asks Sue to open in the workspace at launch, even
/// when Sue START has something to show.
#[must_use]
pub fn opens_in_workspace(rice: &RiceSchema) -> bool {
    rice.get_str(OPEN_AT_LAUNCH_KEY).map(str::trim) == Some("workspace")
}

/// Everything outside the shell that a frame reads and changes.
pub struct ShellIo<'a> {
    /// The arena and the live rice.
    pub world: &'a mut World,
    /// The undo tree of the studio or tool on the page and its document (or
    /// Sue's own on Sue START).
    pub history: &'a mut UndoStack<World>,
    /// Sue's own undo tree, for settings, pins and the language, when it
    /// is not [`Self::history`].
    pub sue_history: Option<&'a mut UndoStack<World>>,
    /// Typing waiting to become an undo step.
    pub typing: &'a mut Typing,
    /// The live applets.
    pub applets: &'a mut Applets,
    /// Settings pages and tables.
    pub catalog: &'a Catalog,
    /// Image uploads.
    pub textures: &'a mut dyn TextureUpload,
    /// The audio output, once opened.
    pub audio: Option<&'a mut (dyn AudioSink + 'static)>,
    /// The audio transport.
    pub transport: &'a mut Transport,
    /// Requests for the engine.
    pub requests: &'a mut Vec<ShellRequest>,
    /// The files of late and the work Sue kept, for Sue START.
    pub work: &'a WorkList,
    /// The open project's file, once it was saved or opened.
    pub project: Option<&'a std::path::Path>,
    /// The files brought in, written out and copied in this run.
    pub transfers: &'a mut crate::Transfers,
}

impl ShellIo<'_> {
    /// Applies a change of Sue's own (a setting, a pin, the language) and
    /// records it in Sue's history, not a document's.
    ///
    /// # Errors
    /// The change's own error; nothing is recorded then.
    pub fn apply_sue(
        &mut self,
        txn: impl ReversibleTransaction<World> + 'static,
    ) -> Result<sue_core::NodeId, sue_core::TxnError> {
        let stack = match self.sue_history.as_deref_mut() {
            Some(sue) => sue,
            None => &mut *self.history,
        };
        stack.apply(self.world, txn)
    }
}

fn split<'b>(
    io: &'b mut ShellIo<'_>,
    theme: &'b Theme,
    view: ShellView,
) -> (&'b mut Applets, AppletContext<'b>) {
    let cx = AppletContext {
        world: &mut *io.world,
        history: &mut *io.history,
        sue_history: io.sue_history.as_deref_mut(),
        typing: &mut *io.typing,
        requests: &mut *io.requests,
        catalog: io.catalog,
        theme,
        textures: &mut *io.textures,
        audio: io.audio.as_deref_mut(),
        transport: &mut *io.transport,
        work: io.work,
        transfers: &mut *io.transfers,
        view,
    };
    (&mut *io.applets, cx)
}

/// The shell's state between frames.
pub struct Shell {
    config: WmConfig,
    theme: Theme,
    applied_theme: Option<Theme>,
    profile: HardwareProfile,
    form_factor: FormFactor,
    safe_area: SafeAreaInsets,
    scheduler: FrameScheduler,
    /// The studio or tool asked for; `None` is Sue START.
    page: Option<AppletId>,
    palette: Option<Palette>,
    /// What the open palette lists, read as it opened.
    palette_rows: Vec<(crate::PaletteEntry, command_palette::PaletteAction)>,
    window: Option<AppletId>,
    /// Whether the window is open (it goes once this is off).
    window_open: bool,
    /// The Sue button's menu: which submenus are open.
    sue_menu: MenuBar,
    /// The Sue menu, built for the context it opened in.
    sue_items: Vec<MenuItem>,
    /// What each of its items (`sue:<index>`) runs, and whether it shows a
    /// check mark.
    sue_runs: Vec<(ShellRequest, bool)>,
    interactive: bool,
    message: Option<(String, bool, Instant)>,
    last_error: (u64, String),
    message_path: Option<PathBuf>,
    last_frame: Option<Instant>,
    last_change: Option<Instant>,
    page_rect: Rect,
    /// Where the last frame drew the Sue button.
    sue_button: Rect,
    /// Where the last frame drew the floating window (Settings).
    window_rect: Rect,
    /// The window's title as last sent.
    window_title: String,
    /// What the window was before it took a phone's shape, while it has it.
    before_phone: Option<BeforePhone>,
    /// Sue draws the main window's frame itself (see
    /// `sue_platform::own_frames`).
    own_frame: bool,
    /// Quitting: the work not saved that was let go without saving. While
    /// it is `Some`, each other piece of work not saved is asked about.
    quitting: Option<Vec<(AppletId, String)>>,
    /// Quitting: the person chose Stop and Quit, so the exports still
    /// running were stopped and are not asked about again.
    quit_stops_work: bool,
    /// Save All was answered while quitting: what is still not saved is
    /// asked about one by one.
    quit_saving_all: bool,
    /// The About Sue dialog, while it is open, and which page it shows.
    about: Option<about::AboutPage>,
    recovery: Option<recovery::RecoveryDialog>,
    /// The window of a shared folder, while it is open.
    shared: Option<shared::SharedWindow>,
    /// The question before a page somebody else has open is opened.
    shared_question: Option<shared::SharedQuestion>,
    /// Where the last frame drew the cards of Sue START and their Remove.
    hub_rows: Vec<(HubRow, Rect)>,
    booted: bool,
    /// The languages in use when the fonts last covered them, and the
    /// characters they (and every language's name) need.
    scripts: (Vec<String>, String),
    /// Sue START's pictures and keyboard walk.
    hub: hub::HubState,
    /// One system Back is routed to just the front surface this frame.
    pending_back: bool,
    /// The notices on screen (each [`notify`](Self::notify) puts one up).
    toasts: crate::ui::Toasts,
    /// The notices of saved files still showing, each with the file its
    /// button shows, the newest last.
    revealed: Vec<(crate::ui::ToastId, PathBuf)>,
    /// The notices of errors still showing whose button asks for a next
    /// step ([`ShellRequest::FailWith`]), each with what it asks for.
    next_steps: Vec<(crate::ui::ToastId, ShellRequest)>,
    /// The notices that offer Undo, each with what its button asks for.
    undoable: Vec<(crate::ui::ToastId, ShellRequest)>,
    /// The notices of noticed transfers still running: the transfer and
    /// its notice ([`crate::Transfers::spawn_noticed`]).
    working: Vec<(u64, crate::ui::ToastId)>,
    /// Noticed transfers whose notice the person closed: the work goes
    /// on in the Transfers list, and no notice comes back for it.
    hidden: Vec<u64>,
    /// The applets' views in windows of their own (or floating), the
    /// front one last.
    views: Vec<window::View>,
    /// The view whose window was asked for again, to bring to the front.
    raise_view: Option<String>,
    /// How many windows the system gives Sue.
    window_support: sue_platform::WindowSupport,
}

impl std::fmt::Debug for Shell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shell")
            .field("page", &self.page)
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

/// Every applet's file templates, in applet order (each in its applet's
/// language).
fn templates(applets: &Applets, rice: &RiceSchema) -> Vec<(AppletId, crate::FileTemplate)> {
    applets
        .iter()
        .flat_map(|(manifest, applet)| {
            let _language = sue_lang::scope(&crate::applet_language(rice, &manifest.id));
            applet
                .templates()
                .into_iter()
                .map(|template| (manifest.id.clone(), template))
        })
        .collect()
}

impl Shell {
    /// A shell on Sue START.
    #[must_use]
    pub fn new(
        config: WmConfig,
        theme: Theme,
        profile: HardwareProfile,
        display_hz: u32,
        form_factor: FormFactor,
    ) -> Self {
        let scheduler = FrameScheduler::new(profile, display_hz);
        Self {
            page: None,
            palette: None,
            palette_rows: Vec::new(),
            window: None,
            window_open: false,
            sue_menu: MenuBar::new(),
            sue_items: Vec::new(),
            sue_runs: Vec::new(),
            interactive: false,
            message: None,
            last_error: (0, String::new()),
            message_path: None,
            last_frame: None,
            last_change: None,
            page_rect: Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0)),
            sue_button: Rect::NOTHING,
            window_rect: Rect::NOTHING,
            window_title: "Sue".to_owned(),
            before_phone: None,
            own_frame: false,
            quitting: None,
            quit_stops_work: false,
            quit_saving_all: false,
            about: None,
            recovery: None,
            shared: None,
            shared_question: None,
            hub_rows: Vec::new(),
            booted: false,
            scripts: (Vec::new(), String::new()),
            hub: hub::HubState::default(),
            pending_back: false,
            toasts: crate::ui::Toasts::new("sue-notices"),
            revealed: Vec::new(),
            next_steps: Vec::new(),
            undoable: Vec::new(),
            working: Vec::new(),
            hidden: Vec::new(),
            views: Vec::new(),
            raise_view: None,
            window_support: sue_platform::WindowSupport::default(),
            config,
            theme,
            applied_theme: None,
            profile,
            form_factor,
            safe_area: SafeAreaInsets::default(),
            scheduler,
        }
    }

    /// The config.
    #[must_use]
    pub fn config(&self) -> &WmConfig {
        &self.config
    }

    /// The theme.
    #[must_use]
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// The active hardware profile.
    #[must_use]
    pub fn profile(&self) -> HardwareProfile {
        self.profile
    }

    /// Frames per second while animating.
    #[must_use]
    pub fn target_hz(&self) -> u32 {
        self.scheduler.target_hz()
    }

    /// The page area of the last frame, in screen points.
    #[must_use]
    pub fn page_rect(&self) -> Rect {
        self.page_rect
    }

    /// The layout every studio and tool draws: the device's own, or the
    /// one chosen in the Sue menu's Layout.
    #[must_use]
    pub fn form_factor(&self) -> FormFactor {
        self.form_factor.chosen(&self.config.interface)
    }

    /// The device's own form factor, as the system detected it.
    #[must_use]
    pub fn device_form_factor(&self) -> FormFactor {
        self.form_factor
    }

    /// Starts quitting: each studio's work not saved is asked about first
    /// (one in one question, several in one that lists them), then
    /// `app.quit.checked` is requested.
    pub fn begin_quit(&mut self) {
        if self.quitting.is_none() {
            self.quitting = Some(Vec::new());
            self.quit_stops_work = false;
            self.quit_saving_all = false;
        }
        self.touch();
    }

    /// `true` while quitting asks about work not saved.
    #[must_use]
    pub fn quitting(&self) -> bool {
        self.quitting.is_some()
    }

    /// Draws the main window's frame (and those of Sue's windows of their
    /// own) itself, the system's frame being off.
    pub fn set_own_frame(&mut self, own: bool) {
        self.own_frame = own;
    }

    /// Where the last frame drew the floating window (Settings), if one is
    /// open.
    #[must_use]
    pub fn window_rect(&self) -> Option<Rect> {
        self.window.as_ref().map(|_| self.window_rect)
    }

    /// Where the last frame drew the Sue button.
    #[must_use]
    pub fn sue_button(&self) -> Rect {
        self.sue_button
    }

    /// Where the last frame drew the cards of Sue START and their Remove
    /// buttons (empty when a page covered it).
    #[must_use]
    pub fn hub_rows(&self) -> &[(HubRow, Rect)] {
        &self.hub_rows
    }

    /// The studio or tool filling the page (`None` on Sue START, and as
    /// soon as one starts leaving for it).
    #[must_use]
    pub fn page(&self) -> Option<&AppletId> {
        self.page.as_ref()
    }

    /// `true` while Sue START is the page.
    #[must_use]
    pub fn hub_open(&self) -> bool {
        self.page.is_none()
    }

    /// Marks the shell as running in the desktop window, where applets may
    /// open native dialogs.
    pub fn set_interactive(&mut self, interactive: bool) {
        self.interactive = interactive;
    }

    /// The open window applet, if any.
    #[must_use]
    pub fn window(&self) -> Option<&AppletId> {
        self.window.as_ref()
    }

    /// `true` while the palette is open.
    #[must_use]
    pub fn palette_open(&self) -> bool {
        self.palette.is_some()
    }

    /// `true` while the Sue menu is open.
    #[must_use]
    pub fn sue_menu_open(&self) -> bool {
        self.sue_menu.is_open()
    }

    /// Insets for notches and system bars.
    pub fn set_safe_area(&mut self, safe_area: SafeAreaInsets) {
        self.safe_area = safe_area;
    }

    /// Follows a rice change.
    pub fn apply_config(&mut self, config: WmConfig, theme: Theme, profile: HardwareProfile) {
        self.profile = profile;
        self.scheduler.set_profile(profile);
        if self.config.show_notifications && !config.show_notifications {
            // Close existing confirmations immediately, even behind Settings.
            self.toasts.clear_routine();
            self.revealed.clear();
        }
        self.config = config;
        self.theme = theme;
        self.touch();
    }

    /// Applies the interface scale (`display.ui_scale`) when it changed:
    /// at once, to every window, dialog and palette, since egui's zoom is
    /// the whole context's, and its text and icons are drawn again at the
    /// new size, never stretched. While a pointer is held it waits, so
    /// the slider that changes it is not scaled out from under the
    /// pointer. Wait for the last finger too, even if the primary
    /// touch has already ended.
    fn apply_scale(&mut self, ctx: &egui::Context) {
        let scale = self.config.ui_scale.factor();
        if (ctx.zoom_factor() - scale).abs() < f32::EPSILON {
            return;
        }
        if ctx.input(|input| input.pointer.any_down() || input.any_touches()) {
            return;
        }
        ctx.set_zoom_factor(scale);
        self.touch();
    }

    /// Marks a change: keep drawing through the grace period.
    pub fn touch(&mut self) {
        self.last_change = Some(Instant::now());
    }

    /// Puts up a notice: plain news, or an error.
    pub fn notify(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        let stay = self.config.message_duration;
        if error {
            self.record_error(&text);
        }
        self.push_notice(&text, error, stay, None);
        self.message = Some((text, error, Instant::now() + stay));
        self.message_path = None;
        self.touch();
    }

    /// Shows an error whose notice has a button reading `action` that
    /// asks for `then`: a failed save offers Save As....
    pub fn notify_with(
        &mut self,
        text: impl Into<String>,
        action: impl Into<String>,
        then: ShellRequest,
    ) {
        let text = text.into();
        self.record_error(&text);
        self.push_next_step(crate::ui::Toast::error(&text), text, true, action, then);
    }

    /// Shows a warning whose notice has a button reading `action` that
    /// asks for `then`. Nothing failed, but the person has to know, so it
    /// shows also where routine notices do not.
    pub fn warn_with(
        &mut self,
        text: impl Into<String>,
        action: impl Into<String>,
        then: ShellRequest,
    ) {
        let text = text.into();
        self.push_next_step(crate::ui::Toast::warning(&text), text, false, action, then);
    }

    fn push_next_step(
        &mut self,
        toast: crate::ui::Toast,
        text: String,
        error: bool,
        action: impl Into<String>,
        then: ShellRequest,
    ) {
        let stay = self.config.message_duration.max(Duration::from_secs(10));
        let id = self
            .toasts
            .push(toast.action(action).seconds(stay.as_secs_f32()));
        self.next_steps.retain(|(shown, _)| *shown != id);
        self.next_steps.push((id, then));
        self.message = Some((text, error, Instant::now() + stay));
        self.message_path = None;
        self.touch();
    }

    /// Says where a file was written, for long enough to read the folder;
    /// a click on the message shows the file in its folder, where the
    /// system has a file manager. A file a phone's picker chose reads as
    /// what was chosen (`Picture.png in Download`), not Sue's copy.
    pub fn notify_saved(&mut self, path: &std::path::Path, note: &str) {
        let (name, folder) = match sue_platform::shown_place(path) {
            Some(shown) => (shown.name, shown.folder),
            None => (
                path.file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                Some(
                    path.parent()
                        .map_or_else(String::new, |folder| folder.display().to_string()),
                ),
            ),
        };
        let note = if note.is_empty() {
            String::new()
        } else {
            format!(" ({note})")
        };
        let folder = folder.map_or_else(String::new, |folder| {
            tr!("saved-in-folder", folder = folder)
        });
        // Where the system has a file manager, the notice's button shows
        // the file in it.
        let reveal = sue_platform::file_manager().is_some();
        let text = tr!("saved-file", name = name, note = note, folder = folder);
        let stay = self.config.message_duration.max(Duration::from_secs(10));
        self.push_notice(&text, false, stay, reveal.then(|| path.to_path_buf()));
        self.message = Some((text, false, Instant::now() + stay));
        self.message_path = reveal.then(|| path.to_path_buf());
        self.touch();
    }

    fn record_error(&mut self, text: &str) {
        self.last_error.0 = self.last_error.0.wrapping_add(1);
        text.clone_into(&mut self.last_error.1);
    }

    /// Serial and text of the most recently reported error. An identical
    /// error counts again even if its notice is already visible. Expiring,
    /// dismissing or stacking other notices leaves the serial unchanged.
    #[must_use]
    pub fn last_error(&self) -> (u64, &str) {
        (self.last_error.0, &self.last_error.1)
    }

    /// The file the last notice is about, if it is about one (scripted
    /// runs and tests).
    #[must_use]
    pub fn message_path(&self) -> Option<&std::path::Path> {
        self.message_path.as_deref()
    }

    /// The last notice's text and whether it was an error, if any
    /// (scripted runs and tests).
    #[must_use]
    pub fn message(&self) -> Option<(&str, bool)> {
        self.message
            .as_ref()
            .map(|(text, error, _)| (text.as_str(), *error))
    }

    /// What the loop should do next.
    #[must_use]
    pub fn pacing(&self, now: Instant) -> FramePacing {
        let target_hz = self.scheduler.target_hz();
        if self
            .last_change
            .is_some_and(|change| now < change + self.config.settle_grace)
        {
            return FramePacing::Animate { target_hz };
        }
        self.message
            .as_ref()
            .map(|(_, _, until)| *until)
            .map_or(FramePacing::Sleep, FramePacing::WakeAt)
    }

    /// Clears an expired message. Returns `true` if the window must redraw.
    pub fn expire(&mut self, now: Instant) -> bool {
        if self
            .message
            .as_ref()
            .is_some_and(|(_, _, until)| *until <= now)
        {
            self.message = None;
            self.message_path = None;
            return true;
        }
        false
    }

    fn view(&self, now: Instant, dt: f32) -> ShellView {
        ShellView {
            form_factor: self.form_factor(),
            profile: self.profile,
            now,
            dt,
            page: self.page.clone(),
            reveal: if self.page.is_some() { 1.0 } else { 0.0 },
            interactive: self.interactive,
        }
    }

    // ----- Windows and overlays ---------------------------------------------

    /// Opens the window applet `id` (Settings).
    pub fn open_window(&mut self, id: AppletId) {
        self.dismiss_overlays();
        self.window = Some(id);
        self.window_open = true;
        self.touch();
    }

    /// Closes the window.
    pub fn close_window(&mut self) {
        self.window_open = false;
        self.touch();
    }

    /// Opens the command palette.
    pub fn open_palette(&mut self) {
        self.sue_menu.close();
        if self.palette.is_none() {
            self.palette = Some(Palette::open());
            self.touch();
        }
    }

    /// Types into the open palette (scripted runs).
    pub fn palette_query(&mut self, text: &str) {
        if let Some(palette) = self.palette.as_mut() {
            palette.set_query(text);
        }
    }

    /// Closes the palette and the Sue menu.
    pub fn dismiss_overlays(&mut self) {
        if let Some(palette) = self.palette.as_mut() {
            palette.close();
        }
        self.sue_menu.close();
        self.touch();
    }

    // ----- Pages ------------------------------------------------------------

    /// Fills the page with studio or tool `id`, which comes in over Sue START
    /// (or takes the place of the one open).
    pub fn open(&mut self, id: AppletId, applets: &Applets) {
        match applets.manifest(&id).map(|manifest| manifest.role) {
            Some(role) if role.is_page() => {}
            Some(AppletRole::Window) => {
                self.open_window(id);
                return;
            }
            _ => {
                self.notify(tr!("there-no-studio-tool-called", id = id), true);
                return;
            }
        }
        self.dismiss_overlays();
        self.hub.leave();
        self.page = Some(id);
        self.touch();
    }

    /// Goes back to Sue START.
    pub fn hub(&mut self) {
        self.dismiss_overlays();
        self.page = None;
        self.touch();
    }

    /// Makes sure the fonts draw the languages in use (Sue's and each
    /// studio's and tool's) and every language's own name.
    fn cover_scripts(&mut self, ctx: &egui::Context, io: &ShellIo<'_>) {
        let mut tags = vec![crate::sue_language(&io.world.rice)];
        for manifest in io.applets.manifests() {
            let tag = crate::applet_language(&io.world.rice, &manifest.id);
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        if tags != self.scripts.0 {
            let mut text: String = sue_lang::languages()
                .into_iter()
                .map(|language| language.name)
                .collect();
            for tag in &tags {
                text.push_str(&sue_lang::characters(tag));
            }
            self.scripts = (tags, text);
        }
        crate::fonts::cover(ctx, &self.scripts.1);
    }

    // ----- Requests ---------------------------------------------------------

    /// Handles a request meant for the shell; returns the ones for the
    /// engine (messages, files, commands, file dialogs).
    pub fn handle(
        &mut self,
        request: ShellRequest,
        io: &mut ShellIo<'_>,
        now: Instant,
    ) -> Option<ShellRequest> {
        let _language = sue_lang::scope(&crate::sue_language(&io.world.rice));
        match request {
            ShellRequest::OpenSettings(page) => {
                let id = io
                    .applets
                    .with_role(AppletRole::Window)
                    .next()
                    .map(|manifest| manifest.id.clone());
                if let Some(id) = id {
                    if let (Some(page), Some(applet)) = (page, io.applets.get_mut(&id)) {
                        applet.navigate(&page);
                    }
                    self.open_window(id);
                }
            }
            ShellRequest::Create { applet, key } => {
                let view = self.view(now, 0.0);
                let theme = self.theme.clone();
                let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &applet));
                let (applets, mut cx) = split(io, &theme, view);
                if let Some(target) = applets.get_mut(&applet) {
                    target.create(&key, &mut cx);
                }
            }
            ShellRequest::Palette => self.open_palette(),
            ShellRequest::Open(id) => self.open(id, io.applets),
            ShellRequest::Hub => self.hub(),
            ShellRequest::Language(setting) => self.set_language(&setting, io),
            ShellRequest::SueMenu => self.open_sue_menu(io),
            ShellRequest::About => self.open_about(),
            ShellRequest::RecoveryPoints => self.open_recovery(io.work),
            ShellRequest::OpenIn { entity, applet } => {
                if io.world.arena.get_by_id(entity).is_err() {
                    self.notify(tr!("that-is-gone"), true);
                    return None;
                }
                if !io
                    .applets
                    .manifest(&applet)
                    .is_some_and(|manifest| manifest.role.is_page())
                {
                    self.notify(tr!("there-no-studio-tool-called", id = applet), true);
                    return None;
                }
                {
                    let view = self.view(now, 0.0);
                    let theme = self.theme.clone();
                    let _language =
                        sue_lang::scope(&crate::applet_language(&io.world.rice, &applet));
                    let (applets, mut cx) = split(io, &theme, view);
                    if let Some(target) = applets.get_mut(&applet) {
                        target.take_entity("open", entity, &mut cx);
                    }
                }
                self.open(applet, io.applets);
            }
            ShellRequest::SendEntity {
                to,
                purpose,
                entity,
            } => {
                let view = self.view(now, 0.0);
                let theme = self.theme.clone();
                let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &to));
                let (applets, mut cx) = split(io, &theme, view);
                if let Some(applet) = applets.get_mut(&to) {
                    applet.take_entity(&purpose, entity, &mut cx);
                }
            }
            ShellRequest::Saved { path, note } => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                // A background export is in the list already.
                if !io.transfers.claim_written(&path) {
                    io.transfers
                        .done(crate::TransferKind::Export, &name, Some(path.clone()));
                }
                self.notify_saved(&path, &note);
            }
            ShellRequest::FailWith { text, action, then } => {
                self.notify_with(text, action, *then);
            }
            ShellRequest::CloseWindow => self.close_window(),
            ShellRequest::OpenView {
                applet,
                view,
                title,
            } => self.open_view(applet, &view, &title),
            ShellRequest::CloseView { applet, view } => {
                self.close_view(&window::view_key(&applet, &view), io, now);
            }
            ShellRequest::OpenWindow(id) => self.open_window(id),
            ShellRequest::AppletCommand { applet, command } => {
                let view = self.view(now, 0.0);
                let theme = self.theme.clone();
                let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &applet));
                let (applets, mut cx) = split(io, &theme, view);
                if let Some(target) = applets.get_mut(&applet)
                    && !target.command(&command, &mut cx)
                {
                    cx.fail(tr!("is-not-available", command = command));
                }
            }
            ShellRequest::SendFile { to, purpose, path } => {
                let pick = FilePick::open(Some(to.clone()), &purpose, "");
                let view = self.view(now, 0.0);
                let theme = self.theme.clone();
                let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &to));
                let (applets, mut cx) = split(io, &theme, view);
                if let Some(applet) = applets.get_mut(&to) {
                    applet.picked(&pick, &path, &mut cx);
                }
            }
            ShellRequest::Picked { pick, path } => {
                let Some(requester) = pick.requester.clone() else {
                    return Some(ShellRequest::Picked { pick, path });
                };
                let view = self.view(now, 0.0);
                let theme = self.theme.clone();
                let _language =
                    sue_lang::scope(&crate::applet_language(&io.world.rice, &requester));
                let (applets, mut cx) = split(io, &theme, view);
                if let Some(applet) = applets.get_mut(&requester) {
                    applet.picked(&pick, &path, &mut cx);
                }
            }
            other => return Some(other),
        }
        self.touch();
        None
    }

    /// Keep any page selected by a launch request. Otherwise the startup
    /// preference applies, including on the first run.
    pub fn boot(&mut self, io: &mut ShellIo<'_>) {
        if self.booted {
            return;
        }
        self.booted = true;
        if self.page.is_some() {
            return;
        }
        let into = opens_in_workspace(&io.world.rice)
            .then(|| io.applets.with_role(AppletRole::Studio).next())
            .flatten()
            .map(|manifest| manifest.id.clone());
        if let Some(id) = into {
            self.open(id, io.applets);
        }
    }

    fn undo(&mut self, io: &mut ShellIo<'_>, redo: bool) {
        if let Some(page) = self.page.clone() {
            let theme = self.theme.clone();
            let view = self.view(Instant::now(), 0.0);
            let (applets, mut cx) = split(io, &theme, view);
            if let Some(applet) = applets.get_mut(&page)
                && applet.before_history(&mut cx, redo)
            {
                self.touch();
                return;
            }
        }
        let outcome = crate::applet::step_history(io.typing, io.history, io.world, redo);
        match outcome {
            Ok(true) => {}
            Ok(false) => self.notify(
                if redo {
                    tr!("nothing-to-redo")
                } else {
                    tr!("nothing-to-undo")
                },
                false,
            ),
            Err(error) => self.notify(tr!("undo-failed", error = error), true),
        }
        self.touch();
    }

    // ----- The frame --------------------------------------------------------

    /// On a computer the phone layout gives the window the shape of a
    /// phone's screen, 9 to 16 and nearly as tall as the screen it is on:
    /// what one records there is an upright video as it is. Leaving the
    /// layout gives the window its size back.
    fn shape_window(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand::{InnerSize, Maximized};
        let phone = self.form_factor() == FormFactor::Mobile
            && self.form_factor == FormFactor::Desktop
            && !cfg!(target_arch = "wasm32");
        if phone == self.before_phone.is_some() {
            return;
        }
        if let Some(before) = self.before_phone.take() {
            ctx.send_viewport_cmd(InnerSize(before.size));
            if before.maximized {
                ctx.send_viewport_cmd(Maximized(true));
            }
            return;
        }
        let (screen, window, maximized) = ctx.input(|input| {
            let window = input.viewport();
            (window.monitor_size, window.inner_rect, window.maximized)
        });
        // Until the system says how large the screen is, the window stays.
        let (Some(screen), Some(window)) = (screen, window) else {
            return;
        };
        let maximized = maximized.unwrap_or(false);
        self.before_phone = Some(BeforePhone {
            size: window.size(),
            maximized,
        });
        if maximized {
            ctx.send_viewport_cmd(Maximized(false));
        }
        let tall = (screen.y * PHONE_TALL).round();
        ctx.send_viewport_cmd(InnerSize(egui::vec2((tall * 9.0 / 16.0).round(), tall)));
    }

    /// Builds one frame into the root `ui`.
    pub fn ui(&mut self, root: &mut Ui, io: &mut ShellIo<'_>, now: Instant) {
        let _language = sue_lang::scope(&crate::sue_language(&io.world.rice));
        let ctx = root.ctx().clone();
        let touch = self.form_factor() != FormFactor::Desktop;
        let touch_changed = crate::widgets::is_touch(&ctx) != touch;
        crate::widgets::set_touch(&ctx, touch);
        crate::widgets::set_own_frames(&ctx, self.own_frame);
        // The window's title: `Sue`, or what the open studio has open.
        let title = self
            .page
            .as_ref()
            .and_then(|page| io.applets.get(page))
            .and_then(|applet| applet.window_title(&io.world.arena))
            .unwrap_or_else(|| "Sue".to_owned());
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        self.shape_window(&ctx);
        crate::cover::begin_frame(&ctx);
        self.cover_scripts(&ctx, io);
        // Real wall-clock time, clamped; after a sleep, one nominal frame.
        let nominal = 1.0 / self.scheduler.target_hz().max(1) as f32;
        let raw_dt = self
            .last_frame
            .map_or(nominal, |last| now.duration_since(last).as_secs_f32());
        let dt = if raw_dt > 0.1 {
            nominal
        } else {
            raw_dt.clamp(0.0001, 0.05)
        };
        self.last_frame = Some(now);

        if touch_changed || self.applied_theme.as_ref() != Some(&self.theme) {
            self.theme
                .apply(&ctx, self.config.caret_blink, self.applied_theme.as_ref());
            ctx.options_mut(|options| {
                options.input_options.line_scroll_speed = self.config.wheel_line_px;
                // The interface scale is the rice's alone: egui's own
                // Ctrl+Minus and Ctrl+0 would change it behind Settings'
                // back (and take keys the studios use).
                options.zoom_with_keyboard = false;
            });
            self.applied_theme = Some(self.theme.clone());
        }
        self.apply_scale(&ctx);
        // Where the dialogs were put, kept in the rice between runs.
        dialog_places::load(
            &ctx,
            io.world
                .rice
                .get_str(dialog_places::PLACES_KEY)
                .unwrap_or(""),
        );
        if let Some(places) = dialog_places::take_settled(&ctx) {
            // Kept by Sue, not an edit of anyone's: no undo step.
            let _ = io
                .world
                .rice
                .set(dialog_places::PLACES_KEY, RiceValue::Text(places));
        }
        let theme = self.theme.clone();

        // Files dropped anywhere open in the studio or tool that takes them.
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        });
        if self.recovery.is_none() && self.shared_question.is_none() {
            for path in dropped {
                io.requests.push(ShellRequest::OpenFile(path));
            }
            if !self.pending_back {
                self.before_input(&ctx, io, now);
                self.global_keys(&ctx, io, now);
            }
        }

        if !self.window_open {
            self.window = None;
        }
        if self.palette.as_ref().is_some_and(Palette::is_gone) {
            self.palette = None;
            self.palette_rows.clear();
        }

        if self.pending_back {
            self.route_system_back(&ctx, io, now);
        }

        let mut window = root.max_rect();
        if self.own_frame {
            // Sue's own title bar, as Clip Studio Paint's: the title in the
            // middle, the window's buttons at the right.
            let bar =
                Rect::from_min_size(window.min, vec2(window.width(), crate::widgets::TITLE_BAR));
            let title = self.window_title.clone();
            if crate::widgets::title_bar(root, bar, &title, true, &theme) {
                io.requests
                    .push(ShellRequest::Command("app.quit".to_owned()));
            }
            window.min.y = bar.bottom();
        }
        let layout = solve_layout(&LayoutRequest {
            viewport: window,
            safe_area: self.safe_area,
            form_factor: self.form_factor(),
            metrics: self.config.metrics,
        });
        self.page_rect = layout.page;
        self.sue_button = layout.sue_button;
        self.hub_rows.clear();
        // Sue START, unless a page covers it.
        if self.page.is_none() {
            self.hub_ui(root, layout.page, io, &theme, now);
        }
        self.pending_back = false;
        // The page, wearing its own theme if it has one, with its menus in
        // the bar after the Sue button.
        let page = self
            .page
            .clone()
            .map(|id| (id.clone(), Self::page_theme(&id, &io.world.rice, &theme)));
        if let Some((id, page_theme)) = &page {
            self.with_theme(&ctx, page_theme, |shell| {
                shell.page_layer(root, id, layout.page, io, page_theme, now, dt);
            });
        }
        let bar_theme = page.as_ref().map_or(&theme, |(_, theme)| theme).clone();
        self.with_theme(&ctx, &bar_theme, |shell| {
            shell.bar_ui(
                root,
                &layout,
                page.as_ref().map(|(id, _)| id),
                io,
                &bar_theme,
                now,
                dt,
            );
        });
        self.views_ui(&ctx, layout.page, io, &theme, now, dt);
        let mut room = self.start_notice_room(layout.page);

        // A studio may keep the notices off its work (Sue Paint: on the
        // canvas's view, never on a timeline or a palette docked under
        // it). A small room keeps them too: a notice narrows to it, and
        // never falls back over the work around it.
        if !self.hub_open()
            && let Some((id, _)) = &page
            && let Some(clear) = io.applets.get(id).and_then(|applet| applet.notice_room())
        {
            let inside = clear.intersect(room);
            if inside.is_positive() {
                room = inside;
            }
        }
        self.notice_ui(&ctx, room, io, &theme);
        self.palette_ui(&ctx, io, &theme, now);
        self.window_ui(&ctx, window, io, &theme, now, dt);
        self.about_ui(&ctx, io, &theme);
        self.recovery_ui(&ctx, io, &theme);
        self.shared_ui(&ctx, io, &theme);
        self.quit_ui(&ctx, io, &theme, now);
        if self.own_frame {
            crate::widgets::resize_edges(root, root.max_rect());
        }

        if io.typing.flush_if_paused(io.history, now) {
            self.touch();
        }
        crate::theme::reshape_handles(&ctx);
    }

    /// The theme a page wears: Sue's, shaded as its rice section says
    /// (Sue Paint's Adjust density).
    fn page_theme(id: &AppletId, rice: &RiceSchema, theme: &Theme) -> Theme {
        let section = id.as_str().replace('-', "_");
        theme.with_density_from(rice, &section)
    }

    /// Runs `draw` with `theme` as egui's style, so menus and popups wear it
    /// too, and Sue's again afterwards.
    fn with_theme(&mut self, ctx: &egui::Context, theme: &Theme, draw: impl FnOnce(&mut Self)) {
        let own = *theme != self.theme;
        if own {
            let visuals = theme.visuals(self.config.caret_blink);
            ctx.all_styles_mut(|style| style.visuals = visuals.clone());
        }
        draw(self);
        if own {
            let visuals = self.theme.visuals(self.config.caret_blink);
            ctx.all_styles_mut(|style| style.visuals = visuals.clone());
        }
    }

    /// The studio or tool itself, over the page's rect.
    #[allow(clippy::too_many_arguments, reason = "one layer of a page")]
    fn page_layer(
        &mut self,
        root: &mut Ui,
        id: &AppletId,
        area: Rect,
        io: &mut ShellIo<'_>,
        theme: &Theme,
        now: Instant,
        dt: f32,
    ) {
        let view = self.view(now, dt);
        // A child takes its parent's style, not the context's: the page
        // wears its own theme only when handed the style `with_theme` set.
        let builder = UiBuilder::new()
            .max_rect(area)
            .id_salt(("sue-page", id.as_str()))
            .style(root.ctx().global_style())
            .layout(Layout::top_down(Align::Min));
        let mut page_ui = root.new_child(builder);
        page_ui.set_clip_rect(area);
        page_ui.painter().rect_filled(area, 0.0, theme.void);
        let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, id));
        let (applets, mut cx) = split(io, theme, view);
        match applets.get_mut(id) {
            Some(applet) => applet.page_ui(&mut page_ui, &mut cx),
            None => self.page = None,
        }
    }

    /// Runs every applet's tick. Returns what they asked for.
    pub fn tick(&mut self, io: &mut ShellIo<'_>, now: Instant) -> crate::Tick {
        let view = self.view(now, 0.0);
        let theme = self.theme.clone();
        let languages: Vec<String> = io
            .applets
            .manifests()
            .map(|manifest| crate::applet_language(&io.world.rice, &manifest.id))
            .collect();
        let (applets, mut cx) = split(io, &theme, view);
        let mut tick = crate::Tick::default();
        for ((_, applet), language) in applets.iter_mut().zip(&languages) {
            let _language = sue_lang::scope(language);
            tick = tick.merge(applet.tick(&mut cx));
        }
        tick
    }

    /// Has every applet end what it changed in place and has not finished
    /// ([`crate::SueApplet::settle`]), before Sue quits.
    pub fn settle(&mut self, io: &mut ShellIo<'_>, now: Instant) {
        self.each_applet(io, now, |applet, cx| applet.settle(cx));
    }

    /// Has every applet wait for an edit it still works out
    /// ([`crate::SueApplet::finish_edits`]).
    pub fn finish_edits(&mut self, io: &mut ShellIo<'_>, now: Instant) {
        self.each_applet(io, now, |applet, cx| applet.finish_edits(cx));
    }

    fn each_applet(
        &mut self,
        io: &mut ShellIo<'_>,
        now: Instant,
        mut work: impl FnMut(&mut dyn crate::SueApplet, &mut AppletContext<'_>),
    ) {
        let view = self.view(now, 0.0);
        let theme = self.theme.clone();
        let languages: Vec<String> = io
            .applets
            .manifests()
            .map(|manifest| crate::applet_language(&io.world.rice, &manifest.id))
            .collect();
        let (applets, mut cx) = split(io, &theme, view);
        for ((_, applet), language) in applets.iter_mut().zip(&languages) {
            let _language = sue_lang::scope(language);
            work(applet.as_mut(), &mut cx);
        }
    }

    /// The history in `io` is about to be put away for another document's:
    /// lets the applet it is of keep what is open there.
    pub fn leave_history(&mut self, id: &AppletId, io: &mut ShellIo<'_>, now: Instant) {
        let view = self.view(now, 0.0);
        let theme = self.theme.clone();
        let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, id));
        let (applets, mut cx) = split(io, &theme, view);
        if let Some(applet) = applets.get_mut(id) {
            applet.before_leaving_history(&mut cx);
        }
    }

    /// What every applet keeps for the person, and how it writes a project
    /// as open files, for a copy of it all ([`crate::keepsakes`]). The
    /// projects are the caller's to add.
    pub fn keepsakes(&self, io: &mut ShellIo<'_>, now: Instant) -> crate::keepsakes::Parcel {
        let view = self.view(now, 0.0);
        let (applets, mut cx) = split(io, &self.theme, view);
        let mut parcel = crate::keepsakes::Parcel::default();
        for (_, applet) in applets.iter_mut() {
            parcel.keepsakes.extend(applet.keepsakes(&mut cx));
            parcel.copies.extend(applet.open_copies());
        }
        parcel
    }

    /// Runs `work` with an applet context over `io`, as an applet would see
    /// it this frame (scripted runs, snapshots and tests).
    pub fn with_context<R>(
        &self,
        io: &mut ShellIo<'_>,
        now: Instant,
        work: impl FnOnce(&mut AppletContext<'_>) -> R,
    ) -> R {
        let view = self.view(now, 0.0);
        let (_, mut cx) = split(io, &self.theme, view);
        work(&mut cx)
    }

    /// Duration of the grace period.
    #[must_use]
    pub fn settle_grace(&self) -> Duration {
        self.config.settle_grace
    }
}

#[cfg(test)]
mod tests;
