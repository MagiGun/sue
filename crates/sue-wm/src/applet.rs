//! The applet contract every studio, tool and window implements.
//!
//! Nothing in the shell names an applet. Studios (Sue Paint, the one
//! workspace for now), tools (Sue ships none; a package may add one) and
//! the Settings window all register at runtime and describe themselves
//! through an [`AppletManifest`] and their [`FileTemplate`]s: the Sue
//! menu, Settings and the command palette are read from them.

use std::fmt;
use std::path::{Path, PathBuf};
use sue_platform::time::Instant;

use egui::Ui;
use sue_core::{Arena, AssetHandle, CoreError, Entity, ReversibleTransaction, TxnError, UndoStack};
use sue_platform::{AudioSink, FormFactor, TextureUpload};
use sue_rice::{HardwareProfile, RiceDeclaration, RiceSchema, SetRiceValue};

use crate::files::Thumbnailer;
use crate::icons::Icon;
use crate::keepsakes::{Keepsake, OpenCopies};
use crate::{
    Catalog, Choice, RiceEdit, SettingsPage, Theme, Transport, Typing, WmError, WorkList, World,
};

/// An applet's unique id: `[a-z][a-z0-9-]*`, e.g. `paint`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AppletId(String);

impl AppletId {
    /// Validates and wraps an id.
    ///
    /// # Errors
    /// [`WmError::InvalidAppletId`].
    pub fn new(id: &str) -> Result<Self, WmError> {
        let starts_with_letter = id
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase());
        let body_ok = id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if starts_with_letter && body_ok {
            Ok(Self(id.to_owned()))
        } else {
            Err(WmError::InvalidAppletId(id.to_owned()))
        }
    }

    /// The id text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppletId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where an applet lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppletRole {
    /// A whole workspace for making something (Sue Paint). It fills the
    /// page under the top bar.
    Studio,
    /// A focused job on a file or an entity (Sue ships none of its own; a
    /// package may add one). It opens like a studio, in a page of its own,
    /// and is offered in the command palette.
    Tool,
    /// A floating window over the page (Settings).
    Window,
}

impl AppletRole {
    /// `true` for the roles that fill the page: studios and tools.
    #[must_use]
    pub const fn is_page(self) -> bool {
        matches!(self, Self::Studio | Self::Tool)
    }
}

/// A kind of new file an applet makes. The Sue menu's New submenu shows
/// the categories, and each category its exact kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTemplate {
    /// The kind of file, e.g. `Picture`.
    pub category: String,
    /// The exact kind, e.g. `Square Post`.
    pub label: String,
    /// What the applet's [`SueApplet::create`] gets back.
    pub key: String,
    /// Optional canvas size in pixels, for the new canvas choices on Sue START.
    pub canvas: Option<[u32; 2]>,
    /// What Sue START says in the place of that size.
    pub detail: Option<String>,
    /// Optional pictogram for touch launchers. Unknown presets keep their aspect preview.
    pub icon: Option<crate::icons::Icon>,
    /// Open this template for a first tap on Draw if there is no work
    /// to resume. Desktop launch and explicit New are unaffected.
    pub touch_default: bool,
}

impl FileTemplate {
    /// A template.
    pub fn new(
        category: impl Into<String>,
        label: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        Self {
            category: category.into(),
            label: label.into(),
            key: key.into(),
            canvas: None,
            detail: None,
            icon: None,
            touch_default: false,
        }
    }
}

/// Static facts about an applet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppletManifest {
    /// Unique id.
    pub id: AppletId,
    /// Display name.
    pub name: String,
    /// What it does, in a sentence (Settings shows it in its list of applets).
    pub summary: String,
    /// Where it lives.
    pub role: AppletRole,
    /// Its icon, from Sue's icon set (an icon pack can replace it by
    /// the icon's name).
    pub icon: Icon,
    /// Sort key among applets of the same role (lower first).
    pub order: i32,
    /// The namespace of the language database its text lives in, e.g.
    /// `paint`. With one, its name and summary are read from the messages
    /// `applet-name` and `applet-summary` there, in the language in use
    /// ([`Self::title`], [`Self::blurb`]); `name` and `summary` are what
    /// shows where no language has them.
    pub namespace: Option<String>,
}

impl AppletManifest {
    /// A manifest with the required facts; the rest is empty.
    ///
    /// # Panics
    /// If `id` is not a valid applet id (a programming error).
    #[must_use]
    pub fn new(id: &str, name: &str, role: AppletRole, icon: Icon) -> Self {
        Self {
            id: AppletId::new(id).expect("built-in applet ids are valid"),
            name: name.to_owned(),
            summary: String::new(),
            role,
            icon,
            order: 0,
            namespace: None,
        }
    }

    /// The same manifest, reading its name and summary from `namespace` in
    /// the language database.
    #[must_use]
    pub fn localized(mut self, namespace: &str) -> Self {
        self.namespace = Some(namespace.to_owned());
        self
    }

    /// Its name in the language in use.
    #[must_use]
    pub fn title(&self) -> String {
        match &self.namespace {
            Some(namespace) => sue_lang::text_or(namespace, "applet-name", &self.name),
            None => self.name.clone(),
        }
    }

    /// What it does, in the language in use.
    #[must_use]
    pub fn blurb(&self) -> String {
        match &self.namespace {
            Some(namespace) => sue_lang::text_or(namespace, "applet-summary", &self.summary),
            None => self.summary.clone(),
        }
    }
}

/// An error raised by an applet.
#[derive(Debug)]
pub struct AppletError {
    message: String,
}

impl AppletError {
    /// An error with a message.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for AppletError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AppletError {}

impl From<CoreError> for AppletError {
    fn from(error: CoreError) -> Self {
        Self::new(error.to_string())
    }
}

impl From<TxnError> for AppletError {
    fn from(error: TxnError) -> Self {
        Self::new(error.to_string())
    }
}

/// Something an applet asks the shell or the engine for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellRequest {
    /// A message for the status bar.
    Notify(String),
    /// An error for the status bar.
    Fail(String),
    /// An error whose notice offers the next step: a button reading
    /// `action` ("Save As...") that asks for `then`.
    FailWith {
        /// What happened and what to do.
        text: String,
        /// The button's words.
        action: String,
        /// What the button asks for.
        then: Box<ShellRequest>,
    },
    /// Read a file and open it in the studio or tool that takes it.
    OpenFile(PathBuf),
    /// An engine command such as `audio.start`, `file.open` or `rice.reload`.
    Command(String),
    /// Open Settings, optionally at a page.
    OpenSettings(Option<String>),
    /// Make a new file from an applet's template.
    Create {
        /// The applet.
        applet: AppletId,
        /// The template's key.
        key: String,
    },
    /// Open the command palette.
    Palette,
    /// Fill the page with a studio or tool.
    Open(AppletId),
    /// Go back to Sue START (the variant keeps the Hub's name).
    Hub,
    /// Ask for a file through the system's open or save dialog.
    PickFile(FilePick),
    /// The file a [`FilePick`] asked for.
    Picked {
        /// The request it answers.
        pick: FilePick,
        /// The chosen file (for a save, where to write it).
        path: PathBuf,
    },
    /// Show an applet's window (its `window_ui`) floating over the page.
    OpenWindow(AppletId),
    /// Run one of an applet's commands, as the palette does.
    AppletCommand {
        /// The applet.
        applet: AppletId,
        /// The command, e.g. `file.export.png`.
        command: String,
    },
    /// Open an entity in a studio or tool (it gets the entity through
    /// [`SueApplet::take_entity`] with the purpose `open`, then fills the
    /// page). How work moves between studios.
    OpenIn {
        /// The entity.
        entity: sue_core::EntityId,
        /// The studio or tool.
        applet: AppletId,
    },
    /// Hand an entity to an applet (`SueApplet::take_entity`), e.g. a
    /// picture to Sue Writer as a figure.
    SendEntity {
        /// Who gets it.
        to: AppletId,
        /// What it is for.
        purpose: String,
        /// The entity.
        entity: sue_core::EntityId,
    },
    /// Open the Sue menu.
    SueMenu,
    /// Open the About Sue dialog: the version, the copyright, the
    /// license and where the source is.
    About,
    /// Set Sue's language: a language tag, or `system` for the system's.
    Language(String),
    /// Hand a file to an applet, as if it had picked it.
    SendFile {
        /// Who gets it.
        to: AppletId,
        /// What it is for, e.g. `import`.
        purpose: String,
        /// The file or folder.
        path: PathBuf,
    },
    /// Close the floating window.
    CloseWindow,
    /// A file was written: say where, and show it in its folder on a click.
    Saved {
        /// The file.
        path: PathBuf,
        /// What it is, e.g. `JPEG XL, lossless, 1.2 MiB`.
        note: String,
    },
    /// Put a file first in the work Sue remembers (Sue START's list
    /// and every Open Recent): it was opened, or `saved`.
    Remember {
        /// The file.
        path: PathBuf,
        /// `true` when it was saved, `false` when opened.
        saved: bool,
    },
    /// Forget a file in the work Sue remembers.
    Forget(PathBuf),
    /// Bring a file this run forgot back to its place in the work Sue
    /// remembers (the Undo of Sue START's Remove from the List).
    PutBack(PathBuf),
    /// List the named recovery points in this workspace.
    RecoveryPoints,
    /// Something about a shared folder and its window.
    Shared(crate::shared::SharedAsk),
    /// Keep this project separately, without marking any document saved.
    CreateRecoveryPoint(String),
    /// Ask where to create an independent project from this point.
    CopyRecoveryPoint(sue_core::EntityId),
    /// Bring back work Sue kept by itself (an autosave, by its id) and open
    /// it in its studio.
    Recover(String),
    /// Throw away work Sue kept by itself (an autosave, by its id); its
    /// notice offers Undo, which sends [`Self::Restore`].
    Discard(String),
    /// Bring back work Sue kept by itself that was just discarded (an
    /// autosave, by its id) to Sue START's list.
    Restore(String),
    /// Change the labels of the work Sue remembers (favorites, Work and
    /// the labels people add).
    Labels(crate::LabelEdit),
    /// Show one of an applet's views ([`SueApplet::view_ui`]) in a
    /// window of its own, which can be moved to another screen. Where
    /// the system gives Sue one window (phones, tablets, the browser) it
    /// floats inside it. Asking again for a view that is open brings its
    /// window to the front.
    OpenView {
        /// The applet that draws it.
        applet: AppletId,
        /// Which of its views, in the applet's own words (such as
        /// `canvas:<entity id>`); stays the same while the window is open.
        view: String,
        /// The window's title, in the reader's language.
        title: String,
    },
    /// Close the window of one of an applet's views.
    CloseView {
        /// The applet that draws it.
        applet: AppletId,
        /// Which of its views.
        view: String,
    },
}

/// A request for a file, answered by the system's own open or save dialog:
/// one to open, or where to save one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePick {
    /// Who gets the file: an applet, or `None` for the shell and engine
    /// (opening a file, saving the project).
    pub requester: Option<AppletId>,
    /// The document choosing to move its Save target to the project.
    /// The choice takes effect only when that project write succeeds.
    pub project_document: Option<sue_core::EntityId>,
    /// What the file is for, handed back with it, e.g. `open` or `layer`.
    pub purpose: String,
    /// The dialog's title, e.g. `Open Picture`.
    pub title: String,
    /// Extensions it takes, without the dot; empty takes any file.
    pub extensions: Vec<String>,
    /// `Some(name)` to choose where to save, starting with that file name.
    pub save_as: Option<String>,
    /// The folder to start in.
    pub start: Option<PathBuf>,
    /// `true` to choose a folder instead of a file.
    pub folders: bool,
    /// The kinds of file to choose between ("save as type"), first the
    /// default. The chosen file's extension says which was picked.
    pub types: Vec<FileType>,
    /// `true` to let the person choose several files at once (desktops;
    /// elsewhere the dialog still gives one).
    pub many: bool,
    /// The other files chosen with the one handed back, when several
    /// were (see [`Self::many`]), in the order the dialog gave them.
    pub also: Vec<PathBuf>,
}

/// One kind of file a pick offers, e.g. `PNG picture` with `png`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileType {
    /// What people read.
    pub name: String,
    /// Its extensions, without the dot, the usual one first.
    pub extensions: Vec<String>,
}

impl FileType {
    /// A kind of file.
    #[must_use]
    pub fn new(name: &str, extensions: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            extensions: extensions.iter().map(|&ext| ext.to_owned()).collect(),
        }
    }

    /// `true` if `path` has one of its extensions.
    #[must_use]
    pub fn takes(&self, path: &Path) -> bool {
        path.extension()
            .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
            .is_some_and(|ext| self.extensions.contains(&ext))
    }
}

impl FilePick {
    /// A request for a file to open.
    #[must_use]
    pub fn open(requester: Option<AppletId>, purpose: &str, title: &str) -> Self {
        Self {
            requester,
            purpose: purpose.to_owned(),
            title: title.to_owned(),
            ..Self::default()
        }
    }

    /// A request for where to save `name`.
    #[must_use]
    pub fn save(requester: Option<AppletId>, purpose: &str, title: &str, name: &str) -> Self {
        Self {
            save_as: Some(name.to_owned()),
            ..Self::open(requester, purpose, title)
        }
    }

    /// Carries the initiating document through a deferred save picker.
    #[must_use]
    pub fn for_document(mut self, document: sue_core::EntityId) -> Self {
        self.project_document = Some(document);
        self
    }

    /// The same request, taking only these extensions.
    #[must_use]
    pub fn extensions(mut self, extensions: &[&str]) -> Self {
        self.extensions = extensions.iter().map(|&ext| ext.to_owned()).collect();
        self
    }

    /// The same request, letting the person choose several files: the
    /// first comes back as the path, the rest in [`Self::also`].
    #[must_use]
    pub fn many(mut self) -> Self {
        self.many = true;
        self
    }

    /// Every file chosen: `path` (the one handed back) and the others.
    #[must_use]
    pub fn chosen(&self, path: &Path) -> Vec<PathBuf> {
        let mut all = vec![path.to_path_buf()];
        all.extend(self.also.iter().cloned());
        all
    }

    /// The same request, for a folder instead of a file.
    #[must_use]
    pub fn folder(mut self) -> Self {
        self.folders = true;
        self
    }

    /// The same request, starting in `folder`.
    #[must_use]
    pub fn starting_in(mut self, folder: Option<PathBuf>) -> Self {
        self.start = folder;
        self
    }

    /// The same request, offering these kinds of file (the first is the
    /// default). Their extensions are what it takes.
    #[must_use]
    pub fn types(mut self, types: Vec<FileType>) -> Self {
        for kind in &types {
            for ext in &kind.extensions {
                if !self.extensions.contains(ext) {
                    self.extensions.push(ext.clone());
                }
            }
        }
        self.types = types;
        self
    }

    /// The kind of file `path` is among the offered ones.
    #[must_use]
    pub fn type_of(&self, path: &Path) -> Option<&FileType> {
        self.types.iter().find(|kind| kind.takes(path))
    }

    /// The filters the system dialog offers: the kinds of file, else one
    /// filter of every extension, else none (any file).
    #[must_use]
    pub fn filters(&self) -> Vec<sue_platform::FileFilter> {
        if !self.types.is_empty() {
            return self
                .types
                .iter()
                .map(|kind| sue_platform::FileFilter {
                    name: kind.name.clone(),
                    extensions: kind.extensions.clone(),
                })
                .collect();
        }
        if self.extensions.is_empty() {
            Vec::new()
        } else {
            vec![sue_platform::FileFilter {
                name: tr!("files"),
                extensions: self.extensions.clone(),
            }]
        }
    }

    /// `true` when `path` has one of the extensions (or any are taken).
    #[must_use]
    pub fn takes(&self, path: &Path) -> bool {
        self.extensions.is_empty()
            || path
                .extension()
                .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
                .is_some_and(|ext| self.extensions.contains(&ext))
    }
}

/// The Sue menu's submenus every applet can add to.
pub mod sue_menu {
    /// Projects: open, save, save as.
    pub const PROJECT: &str = "Project";
    /// Files: open and convert.
    pub const FILE: &str = "File";
    /// The thing in focus, into another studio or tool.
    pub const SEND_TO: &str = "Send To";
}

/// One thing the Sue menu offers, for the thing in focus or for Sue as a
/// whole. Applets add them (`SueApplet::sue_actions`), so the menu grows
/// with every studio and tool, and none has to be named by the shell.
#[derive(Clone, Debug, PartialEq)]
pub struct SueAction {
    /// The submenu it sits in: one of [`sue_menu`], or a name of its own.
    pub menu: String,
    /// What people read.
    pub label: String,
    /// What it asks for.
    pub request: ShellRequest,
}

impl SueAction {
    /// An action in submenu `menu`.
    pub fn new(menu: impl Into<String>, label: impl Into<String>, request: ShellRequest) -> Self {
        Self {
            menu: menu.into(),
            label: label.into(),
            request,
        }
    }
}

/// What an applet's tick asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    /// Redraw once.
    pub repaint: bool,
    /// Keep drawing every frame (something moves).
    pub animating: bool,
    /// Run the tick again at this instant.
    pub wake: Option<Instant>,
}

impl Tick {
    /// Combines two ticks.
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        Self {
            repaint: self.repaint || other.repaint,
            animating: self.animating || other.animating,
            wake: match (self.wake, other.wake) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        }
    }
}

/// What the shell shows right now, for applets to read.
#[derive(Clone, Debug, PartialEq)]
pub struct ShellView {
    /// The layout to draw: the device's own, or the one chosen in the Sue
    /// menu's Layout (`display.interface`).
    pub form_factor: FormFactor,
    /// The active hardware profile.
    pub profile: HardwareProfile,
    /// This frame's time.
    pub now: Instant,
    /// Seconds since the last frame (clamped).
    pub dt: f32,
    /// The studio or tool filling the page, if any (`None` on Sue START and
    /// while one leaves).
    pub page: Option<AppletId>,
    /// How far the page has come in, 0 (Sue START) to 1 (all in place).
    /// Between the two it is entering or leaving.
    pub reveal: f32,
    /// `true` in the desktop window, where native dialogs can open;
    /// `false` in headless runs.
    pub interactive: bool,
}

/// One entry of the command palette.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteEntry {
    /// Where the command lives, e.g. `Layer › Layer Mask`; the applet's
    /// own name stands in when it is empty.
    pub group: String,
    /// Alternative search phrases separated by a vertical bar. Only the
    /// current display label appears in the command palette.
    pub aliases: String,
    /// What the user reads, e.g. `Export .jxl`.
    pub label: String,
    /// The command an applet's [`SueApplet::command`] runs.
    pub command: String,
    /// The shortcut, if any.
    pub hint: String,
    /// It cannot run right now: found, and shown gray.
    pub grayed: bool,
}

/// Moves `steps` one change back, or one forward when `forward` is set.
///
/// Every Undo and Redo in Sue lands here (the shell's shortcuts, the
/// menus, the command palette and each studio's own buttons), so they all
/// behave alike. Text still being typed is closed into a step of its own
/// before anything moves, which makes it the first thing undone. `Ok(false)`
/// means the history had no step in that direction.
///
/// # Errors
/// When the step fails to apply.
pub fn step_history(
    typed: &mut Typing,
    steps: &mut UndoStack<World>,
    world: &mut World,
    forward: bool,
) -> Result<bool, TxnError> {
    typed.flush(steps);
    match forward {
        true => steps.redo(world),
        false => steps.undo(world),
    }
}

/// Everything an applet may touch during a call.
pub struct AppletContext<'a> {
    /// The arena and the live rice.
    pub world: &'a mut World,
    /// The undo tree of the document in focus: each studio and tool keeps
    /// one per document it works on (Sue Paint one per canvas), so undo
    /// takes back only that document's changes.
    pub history: &'a mut UndoStack<World>,
    /// Sue's own undo tree, for settings changed from inside a studio, when
    /// it is not [`Self::history`] (Sue START and Settings use Sue's).
    pub sue_history: Option<&'a mut UndoStack<World>>,
    /// Typing waiting to become one undo step.
    pub typing: &'a mut Typing,
    /// Requests for the shell and the engine.
    pub requests: &'a mut Vec<ShellRequest>,
    /// Settings pages, live choices and system tables.
    pub catalog: &'a Catalog,
    /// The theme.
    pub theme: &'a Theme,
    /// Texture uploads for images.
    pub textures: &'a mut dyn TextureUpload,
    /// The audio output, once opened.
    pub audio: Option<&'a mut (dyn AudioSink + 'static)>,
    /// The shared audio transport.
    pub transport: &'a mut Transport,
    /// The files of late and the work Sue kept; change it with
    /// [`ShellRequest::Remember`] and [`ShellRequest::Forget`].
    pub work: &'a WorkList,
    /// The files brought in, written out and copied in this run; long
    /// transfers run here as background jobs.
    pub transfers: &'a mut crate::Transfers,
    /// What the shell shows.
    pub view: ShellView,
}

impl AppletContext<'_> {
    /// The live rice.
    #[must_use]
    pub fn rice(&self) -> &RiceSchema {
        &self.world.rice
    }

    /// The arena.
    #[must_use]
    pub fn arena(&self) -> &Arena {
        &self.world.arena
    }

    /// Applies `txn` and records it in the global history, closing any open
    /// typing group first.
    ///
    /// # Errors
    /// The transaction's own error; nothing is recorded then.
    pub fn apply<X>(&mut self, txn: X) -> Result<sue_core::NodeId, TxnError>
    where
        X: ReversibleTransaction<World> + 'static,
    {
        self.typing.flush(self.history);
        self.history.apply(self.world, txn)
    }

    /// Undoes (or, with `redo`, redoes) the last change anywhere, as
    /// `Ctrl+Z` does. Returns `false` when there was nothing to undo.
    ///
    /// # Errors
    /// If the change could not be undone.
    pub fn undo(&mut self, forward: bool) -> Result<bool, TxnError> {
        step_history(self.typing, self.history, self.world, forward)
    }

    /// Records `txn`, whose effect already happened in place (a finished
    /// paint stroke), closing any open typing group first.
    pub fn record<X>(&mut self, mut txn: X) -> sue_core::NodeId
    where
        X: ReversibleTransaction<World> + 'static,
    {
        txn.settle(self.world);
        self.typing.flush(self.history);
        self.history.record(txn)
    }

    /// Applies a rice edit (see [`Self::apply`]).
    ///
    /// # Errors
    /// The transaction's own error.
    pub fn edit_rice(&mut self, txn: SetRiceValue) -> Result<sue_core::NodeId, TxnError> {
        // A setting is Sue's, not the document's: it goes to Sue's history.
        match self.sue_history.as_deref_mut() {
            Some(sue) => sue.apply(self.world, RiceEdit(txn)),
            None => self.apply(RiceEdit(txn)),
        }
    }

    /// Records text a text field already typed into `handle`.
    pub fn record_typing(&mut self, handle: AssetHandle, ops: Vec<sue_core::txn::TextOp>) {
        let now = self.view.now;
        self.typing.record(self.history, handle, ops, now);
    }

    /// Records rich text typed into `handle` (entity `id`) whose formatting
    /// component moved with it: `before` is that component as it was before
    /// `ops`, so one undo step puts back both.
    pub fn record_rich_typing(
        &mut self,
        handle: AssetHandle,
        id: sue_core::EntityId,
        ops: Vec<sue_core::txn::TextOp>,
        before: Box<dyn sue_core::Component>,
    ) {
        let now = self.view.now;
        self.typing
            .record_with(self.history, handle, id, ops, before, now);
    }

    /// Records typing already done in place that is not a text buffer's (a
    /// table cell's): edits with the same `key` in a burst are one undo
    /// step, and `undo` (built before this edit) is kept from the first.
    pub fn record_held_typing<X>(&mut self, key: u64, undo: X)
    where
        X: ReversibleTransaction<World> + 'static,
    {
        let now = self.view.now;
        self.typing.hold(self.history, key, Box::new(undo), now);
    }

    /// A message for the status bar.
    pub fn notify(&mut self, text: impl Into<String>) {
        self.requests.push(ShellRequest::Notify(text.into()));
    }

    /// An error for the status bar.
    pub fn fail(&mut self, text: impl Into<String>) {
        self.requests.push(ShellRequest::Fail(text.into()));
    }

    /// An error whose notice has a button reading `action` that asks the
    /// shell for `then` (a failed save offers Save As...).
    pub fn fail_with(
        &mut self,
        text: impl Into<String>,
        action: impl Into<String>,
        then: ShellRequest,
    ) {
        self.requests.push(ShellRequest::FailWith {
            text: text.into(),
            action: action.into(),
            then: Box::new(then),
        });
    }

    /// Tells where a file was written (`note` says what it is), and offers
    /// to show it in its folder.
    pub fn saved(&mut self, path: impl Into<PathBuf>, note: impl Into<String>) {
        self.requests.push(ShellRequest::Saved {
            path: path.into(),
            note: note.into(),
        });
    }

    /// Asks the shell or engine for something.
    pub fn request(&mut self, request: ShellRequest) {
        self.requests.push(request);
    }

    /// The audio output, if open.
    pub fn sink(&mut self) -> Option<&mut (dyn AudioSink + 'static)> {
        self.audio.as_deref_mut()
    }
}

/// An optional editable example in the studio catalog. The studio provides its own
/// thumbnail and opens a fresh project through [`SueApplet::create`].
pub struct StartSample {
    /// The key to pass to the studio when the example is chosen.
    pub key: &'static str,
    /// Display name of the example.
    pub title: String,
    /// Optional preview for clients that explicitly request it.
    pub preview: fn() -> Option<crate::files::Thumb>,
}

/// A completed brush installation in the applet's session palette.
/// Counts are per sub tool. A single tool can have multiple caveats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrushImport {
    /// Changes for each successful installation, including a repeated file.
    pub serial: u64,
    /// File name without the containing directory.
    pub file: String,
    /// Sub tools installed in the palette.
    pub added: usize,
    /// Sub tools the applet could not install.
    pub skipped: usize,
    /// Added tools that use at least one preview image as a substitute.
    pub preview: usize,
    /// Added tools for which at least one material is missing.
    pub missing: usize,
    /// Added tools whose resources were not all saved.
    pub temporary: usize,
    /// Stable identifier of the selected tool family.
    pub tool: &'static str,
    /// Display name of the sub tool picked by the import.
    pub picked: String,
}

/// Current view of a timeline. Scrubbing changes the view without
/// creating a document edit or changing the project's undo history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackCursor {
    /// Zero-based frame index within the open document.
    pub frame: u32,
    /// Whether the document is playing.
    pub playing: bool,
    /// Whether timeline evaluation is enabled for the view.
    pub enabled: bool,
}

/// The trait every studio, tool and window implements.
pub trait SueApplet: Send {
    /// Static facts about the applet.
    fn manifest(&self) -> AppletManifest;

    /// Riceable parameters the applet declares.
    fn rice_declarations(&self) -> Vec<RiceDeclaration> {
        Vec::new()
    }

    /// The applet's own page of Settings, if it has one, so Settings is
    /// built from what applets register instead of a list kept by hand.
    fn settings_page(&self) -> Option<SettingsPage> {
        None
    }

    /// A replacement for the registered key map when Settings opens, for
    /// applets whose available commands depend on what people have made.
    fn live_keymap(&self, _catalog: &Catalog) -> Option<crate::KeyMap> {
        None
    }

    /// Live choices for its settings, as (rice path, choices) pairs: what a
    /// drop-down in Settings offers for that path, where a choice may be
    /// shown but not chosen ([`Choice::enabled`]).
    fn setting_choices(&self) -> Vec<(String, Vec<Choice>)> {
        Vec::new()
    }

    /// How this applet makes a small picture of one of its files for the
    /// cards of Sue START when the file holds none of its own (a `.sue` file's
    /// `THMB` part is read without asking). The [`Thumbnailer`] runs in
    /// the background, so Sue START never waits for it. `None`: Sue START
    /// draws only the pictures Sue reads by itself.
    fn thumbnail(&self) -> Option<Thumbnailer> {
        None
    }

    /// What this applet keeps for a person outside their own files, made
    /// into files for their copy of it ([`crate::keepsakes`]): brushes,
    /// materials, color sets, settings. What cannot be made into a file
    /// is left out here and goes along with the applet's own folder.
    fn keepsakes(&mut self, cx: &mut AppletContext<'_>) -> Vec<Keepsake> {
        let _ = cx;
        Vec::new()
    }

    /// How this applet writes a project as files that every version of
    /// Sue and other programs open ([`crate::keepsakes`]). Runs on a job.
    fn open_copies(&self) -> Option<OpenCopies> {
        None
    }

    /// `true` if this studio or tool works on `entity`: a file opened
    /// anywhere goes to the first that takes it, and the Sue menu's Send To
    /// offers every other one.
    fn accepts(&self, entity: &Entity) -> bool {
        let _ = entity;
        false
    }

    /// An editable example, if the studio has one.
    fn start_sample(&self) -> Option<StartSample> {
        None
    }

    /// Editable examples in presentation order, default first. Each key
    /// should be unique and stable. This query should not render previews.
    fn start_samples(&self) -> Vec<StartSample> {
        self.start_sample().into_iter().collect()
    }

    /// The kinds of new files it makes.
    fn templates(&self) -> Vec<FileTemplate> {
        Vec::new()
    }

    /// Makes a new file from template `key` and opens it (asking for its
    /// page with [`ShellRequest::Open`]).
    fn create(&mut self, key: &str, cx: &mut AppletContext<'_>) {
        let _ = (key, cx);
    }

    /// The entity this studio or tool works on, for the Sue menu's Send To.
    fn focus(&self) -> Option<sue_core::EntityId> {
        None
    }

    /// Whether it shows what else lies in the shared folder of the open
    /// project ([`Self::see_shared`]).
    fn shows_shared(&self) -> bool {
        false
    }

    /// Hands over the shared folder the open project is a page of, each
    /// time it was looked at; nothing when it lies in none.
    fn see_shared(&mut self, pages: Option<crate::shared::Pages>) {
        let _ = pages;
    }

    /// Last successful brush installation in this applet's palette.
    /// Compare serials around an action. Failures and cancelled reviews
    /// do not publish a new result or alter the document's undo history.
    fn last_brush_import(&self) -> Option<&BrushImport> {
        None
    }

    /// Primary item under edit inside the focused document, if any.
    fn active_item(&self) -> Option<sue_core::EntityId> {
        None
    }

    /// Select a primary item without modifying the document's contents.
    /// The owning applet checks membership and unfinished interactions.
    fn set_active_item(&mut self, _arena: &Arena, _id: sue_core::EntityId) -> bool {
        false
    }

    /// The active document's timeline cursor, if it has a timeline.
    fn playhead(&self, _arena: &Arena) -> Option<PlaybackCursor> {
        None
    }

    /// Stop playback and navigate, following the same selection rules
    /// as scrubbing the timeline. Return false for unavailable positions.
    fn set_playhead(&mut self, _arena: &Arena, _frame: u32) -> bool {
        false
    }

    /// The document whose undo history is in use: each gets its own, so
    /// undo in one canvas or file never takes back another's changes. The
    /// entity in [`Self::focus`] by default; `None` shares one history for
    /// the whole studio or tool.
    fn history_scope(&self, arena: &sue_core::Arena) -> Option<sue_core::EntityId> {
        let _ = arena;
        self.focus()
    }

    /// The document whose undo history the changes of `document` go to
    /// now: itself, unless it became part of a larger one (a picture that
    /// is a story's page). That one then goes on with its history.
    fn history_scope_of(
        &self,
        arena: &sue_core::Arena,
        document: sue_core::EntityId,
    ) -> Option<sue_core::EntityId> {
        let _ = arena;
        Some(document)
    }

    /// Route a validated edit to an applet-owned history shared across
    /// documents. A missing scope is never redirected to the current tab.
    /// Return `None` when this applet has no such history.
    fn apply_project_edit(
        &mut self,
        _arena: &mut Arena,
        _scope: &str,
        _edit: sue_core::txn::Batch<Arena>,
    ) -> Option<Result<(), String>> {
        None
    }

    /// A project snapshot is being taken now. Each document can record
    /// its own undo position, including a history parked in another tab.
    /// Only a successful [`Self::project_save_finished`] commits the marks.
    fn project_saving(
        &mut self,
        _arena: &Arena,
        _document: Option<sue_core::EntityId>,
        _cursor: &dyn Fn(sue_core::EntityId) -> sue_core::NodeId,
    ) {
    }

    /// The write has ended. A missing path means it failed or was stopped.
    /// The live cursors may have advanced while the write was in progress.
    fn project_save_finished(
        &mut self,
        _arena: &Arena,
        _path: Option<&Path>,
        _cursor: &dyn Fn(sue_core::EntityId) -> sue_core::NodeId,
    ) {
    }

    /// Replacing the whole project also replaces all document histories,
    /// even if an incoming entity has the same id as one that was open.
    fn project_replaced(&mut self, _arena: &Arena, _path: Option<&Path>) {}

    /// Draws the applet's part of the top bar, right after the Sue button:
    /// its menus (with a [`crate::MenuBar`]), or on a phone a row of large
    /// buttons. `ui` covers that part of the bar.
    fn bar_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        let _ = (ui, cx);
    }

    /// Draws a studio's or tool's page: `ui` covers everything between the
    /// top bar and the status bar.
    fn page_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        let _ = (ui, cx);
    }

    /// Draws a window's content.
    fn window_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        let _ = (ui, cx);
    }

    /// Timed work between frames.
    fn tick(&mut self, cx: &mut AppletContext<'_>) -> Tick {
        let _ = cx;
        Tick::default()
    }

    /// Entries for the command palette.
    fn commands(&self) -> Vec<PaletteEntry> {
        Vec::new()
    }

    /// Runs a command. Returns `false` if the applet does not have it.
    fn command(&mut self, name: &str, cx: &mut AppletContext<'_>) -> bool {
        let _ = (name, cx);
        false
    }

    /// The keys of [`Self::commands`]'s `name` (empty for none), or
    /// `None` when there is no such command.
    fn command_keys(&self, name: &str) -> Option<String> {
        self.commands()
            .into_iter()
            .find(|entry| entry.command == name)
            .map(|entry| entry.hint)
    }

    /// Whether [`Self::commands`]'s `name` can run right now. The command
    /// palette grays it out when it cannot.
    fn command_ready(&self, _name: &str, _facts: &crate::Facts<'_>) -> bool {
        true
    }

    /// Moves to a place inside the applet, e.g. a Settings page.
    fn navigate(&mut self, target: &str) -> bool {
        let _ = target;
        false
    }

    /// `true` while the applet needs every key first (recording a shortcut).
    fn captures_keys(&self) -> bool {
        false
    }

    /// `true` while a gesture under way shows a preview in the document's
    /// own data, in place (a 3D layer drawn quickly while it is dragged):
    /// the work is not kept by itself until it ends.
    fn holds_preview(&self) -> bool {
        false
    }

    /// Ends whatever is under way that changed the document in place (a
    /// drag still held), so what is saved or kept is the finished work:
    /// Sue calls it before it quits.
    fn settle(&mut self, cx: &mut AppletContext<'_>) {
        let _ = cx;
    }

    /// Waits for an edit that is still being worked out beside the
    /// interface, so whoever reads the document next (an agent) finds it.
    fn finish_edits(&mut self, cx: &mut AppletContext<'_>) {
        let _ = cx;
    }

    /// The start of a frame of the open applet, before Sue or any control
    /// takes what was pressed and typed. While an edit that takes long is
    /// still being worked out, an applet keeps that input from whatever
    /// would have to wait for it.
    fn before_input(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>) {
        let _ = (ctx, cx);
    }

    /// Undo or Redo was asked for: an edit made but still being worked
    /// out is kept first, so that it is the step they take. `true` when
    /// that was all there is to do (Undo took back something the history
    /// does not hold yet, a transform still open).
    fn before_history(&mut self, cx: &mut AppletContext<'_>, redo: bool) -> bool {
        let _ = (cx, redo);
        false
    }

    /// Another document is in front now, and its history comes into use:
    /// what is still open on the one before is kept in the history that
    /// is its own, the one in `cx`.
    fn before_leaving_history(&mut self, cx: &mut AppletContext<'_>) {
        let _ = cx;
    }

    /// Receives the file a [`FilePick`] this applet sent asked for.
    fn picked(&mut self, pick: &FilePick, path: &Path, cx: &mut AppletContext<'_>) {
        let _ = (pick, path, cx);
    }

    /// Work open in this applet with changes not saved, as (key, name)
    /// pairs: Sue asks about each before it quits, as Clip Studio Paint
    /// does ("Illustration has been changed. Do you want to save it?").
    fn unsaved(&self, arena: &sue_core::Arena) -> Vec<(String, String)> {
        let _ = arena;
        Vec::new()
    }

    /// Saves the work `key` from [`Self::unsaved`]; it may ask where, with
    /// the system's dialog, and stays unsaved if that is cancelled.
    fn save_unsaved(&mut self, key: &str, cx: &mut AppletContext<'_>) {
        let _ = (key, cx);
    }

    /// The window's title while this applet fills the page: what is open
    /// in it, as the program it models shows it (Sue Paint's is Clip Studio
    /// Paint's: the file, its size and resolution, the zoom and the color
    /// profile, then the studio's name). `None` keeps the title `Sue`.
    fn window_title(&self, arena: &sue_core::Arena) -> Option<String> {
        let _ = arena;
        None
    }

    /// What the Sue menu offers from this applet for `focus` (the entity
    /// the open studio or tool works on). `current` is `true` when this
    /// applet fills the page.
    fn sue_actions(&self, focus: Option<&Entity>, current: bool) -> Vec<SueAction> {
        let _ = (focus, current);
        Vec::new()
    }

    /// Receives an entity another applet sent with
    /// [`ShellRequest::SendEntity`], or one to open
    /// ([`ShellRequest::OpenIn`], purpose `open`).
    fn take_entity(
        &mut self,
        purpose: &str,
        entity: sue_core::EntityId,
        cx: &mut AppletContext<'_>,
    ) {
        let _ = (purpose, entity, cx);
    }

    /// `true` if this applet takes files like `path` itself when one is
    /// opened anywhere in Sue (a word processor's documents go to it as
    /// they are, not read into the arena first). It gets them through
    /// [`SueApplet::picked`] with the purpose `import`.
    fn opens_file(&self, path: &Path) -> bool {
        let _ = path;
        false
    }

    /// Chords a studio uses itself while it is open, which the shell then
    /// leaves to it (Sue Paint's `Tab` hides its palettes, as painting apps
    /// do, instead of opening the command palette).
    fn reserved_keys(&self) -> Vec<sue_rice::Keybind> {
        Vec::new()
    }

    /// Where on its page the notices (an export's progress among them)
    /// may sit, as it was drawn last, so they never cover what a person
    /// works on: Sue Paint's is the canvas's view, above a timeline
    /// docked under it. `None`: anywhere at the bottom of the page.
    fn notice_room(&self) -> Option<egui::Rect> {
        None
    }

    /// Draws the view `view` it opened in a window of its own with
    /// [`ShellRequest::OpenView`]: `ui` covers the window's inside, below
    /// its title bar. Runs in that window's own frames (only those, where
    /// the system gives Sue many windows).
    fn view_ui(&mut self, view: &str, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        let _ = (view, ui, cx);
    }

    /// The window of view `view` closed: the person closed it, or
    /// [`ShellRequest::CloseView`] asked.
    fn view_closed(&mut self, view: &str, cx: &mut AppletContext<'_>) {
        let _ = (view, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_hand_the_system_dialog_their_kinds_of_file() {
        let any = FilePick::open(None, "open", "Open File");
        assert!(any.filters().is_empty(), "any file");
        assert!(any.takes(Path::new("song.flac")));
        let project = FilePick::open(None, "open", "Open Project").extensions(&["sue"]);
        let filters = project.filters();
        assert_eq!(filters.len(), 1);
        assert_eq!(filters[0].extensions, ["sue"]);
        assert!(!project.takes(Path::new("a.png")));
        let save = FilePick::save(None, "save-as", "Save Picture As", "a.png").types(vec![
            FileType::new("PNG picture", &["png"]),
            FileType::new("JPEG picture", &["jpg", "jpeg"]),
        ]);
        let names: Vec<String> = save
            .filters()
            .into_iter()
            .map(|filter| filter.name)
            .collect();
        assert_eq!(names, ["PNG picture", "JPEG picture"]);
        assert_eq!(
            save.type_of(Path::new("b.JPEG"))
                .map(|kind| kind.name.as_str()),
            Some("JPEG picture")
        );
        assert!(save.takes(Path::new("c.jpg")));
        let folder = FilePick::open(None, "folder", "Choose a Folder").folder();
        assert!(folder.folders);
    }

    /// An applet that says only who it is.
    struct Bare;

    impl SueApplet for Bare {
        fn manifest(&self) -> AppletManifest {
            AppletManifest::new("bare", "Bare", AppletRole::Studio, Icon::AppGeneric)
        }
    }

    #[test]
    fn the_start_and_settings_hooks_do_nothing_unless_an_applet_fills_them() {
        let bare = Bare;
        assert!(bare.settings_page().is_none());
        assert!(bare.setting_choices().is_empty());
        assert!(bare.thumbnail().is_none());
        assert!(bare.start_samples().is_empty());
    }

    #[test]
    fn a_single_start_sample_is_offered_without_loading_the_preview() {
        struct Single;
        impl SueApplet for Single {
            fn manifest(&self) -> AppletManifest {
                Bare.manifest()
            }

            fn start_sample(&self) -> Option<StartSample> {
                Some(StartSample {
                    key: "example",
                    title: "One".into(),
                    preview: || panic!("querying the launcher should be cheap"),
                })
            }
        }
        let examples = Single.start_samples();
        assert_eq!(examples.len(), 1);
        assert_eq!(examples[0].key, "example");
    }
}
