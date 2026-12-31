//! The runtime shared by the live window and offscreen snapshots: one egui
//! frame of the shell, timers, engine commands, the system's file dialogs,
//! and opening and saving files and projects.
//!
//! Pacing: frames keep coming while something asks egui for them with
//! `request_repaint` (a stroke, a progress bar) and for a short riced grace period
//! after any change. Then the window sleeps at 0 FPS, waking only for timed
//! work: the audio queue while something plays, a status message to clear,
//! a typing burst to close into one undo step, unsaved work to keep.
//!
//! The work Sue remembers ([`WorkList`]): every file opened or saved goes
//! first in the recent list, and work nobody saved is kept by itself
//! (`general.autosave_seconds` after a change, and at quit) for the Hub to
//! recover or discard. Saving and keeping run on background jobs from a
//! snapshot of the arena, listed in the transfers ([`save`]); whether the
//! work changed is told by the arena's revision. Opening another project keeps the unsaved work it
//! replaces the same way.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sue_core::SueFile;
use sue_io::{IngestOptions, NativeJxlPipeline, ingest_bytes, meta};
use sue_platform::fs::project::Stamp;
use sue_platform::time::Instant;
use sue_platform::{
    AudioConfig, AudioOutput, AudioSink, FramePacing, PickNews, Picking, TextureUpload,
    write_atomic,
};
use sue_rice::{RiceSchema, SetRiceValues};
use sue_wm::{
    AppletId, AppletRole, Applets, Autosave, FilePick, Kept, RiceEdit, Shell, ShellIo,
    ShellRequest, Theme, TransferKind, Transfers, Transport, Typing, WorkList, unix_now,
};

use crate::engine::Engine;
use crate::update::{self, Updater};
use save::{Running, SaveInput};

mod recovery;
mod save;
mod shared;
use crate::util::{file_name, human_bytes};

/// How often the audio queue is topped up while something plays.
const FEED_INTERVAL: Duration = Duration::from_millis(40);
/// How often a file dialog open beside Sue (phones and tablets) is asked
/// for its answer.
const PICK_POLL: Duration = Duration::from_millis(200);
/// How often running transfers report their progress.
const TRANSFER_POLL: Duration = Duration::from_millis(100);

/// The largest file Sue opens, in MiB.
const MAX_INGEST_MIB: u64 = 512;

/// Columns in the byte map of a file Sue does not know.
const BYTE_MAP_WIDTH: u32 = 64;

/// Values whose change means the Settings catalog must be rebuilt.
fn catalog_fingerprint(rice: &RiceSchema) -> String {
    ["packages.require_signatures", "display.gpu_preference"]
        .iter()
        .map(|path| {
            rice.get(path)
                .map_or_else(String::new, |value| value.to_string())
        })
        // The pages read in Sue's language and name each studio's own.
        .chain(
            rice.entries()
                .iter()
                .filter(|entry| entry.key() == "language")
                .map(|entry| entry.parameter().value().to_string()),
        )
        .chain(std::iter::once(sue_lang::generation().to_string()))
        .collect::<Vec<_>>()
        .join("\u{1F}")
}

/// Borrows everything a shell frame touches, field by field.
macro_rules! shell_io {
    ($runtime:expr, $textures:expr) => {
        ShellIo {
            world: &mut $runtime.engine.world,
            history: &mut $runtime.engine.history,
            sue_history: if $runtime.engine.history_key == crate::engine::HistoryKey::Sue {
                None
            } else {
                Some(
                    $runtime
                        .engine
                        .parked
                        .entry(crate::engine::HistoryKey::Sue)
                        .or_default(),
                )
            },
            typing: &mut $runtime.typing,
            applets: &mut $runtime.applets,
            catalog: &$runtime.engine.catalog,
            textures: &mut *$textures,
            audio: $runtime.engine.audio.as_deref_mut(),
            transport: &mut $runtime.transport,
            requests: &mut $runtime.engine.requests,
            work: &$runtime.work,
            project: $runtime.project.as_deref(),
            transfers: &mut $runtime.transfers,
        }
    };
}

mod keep;

/// The engine plus everything the shell needs between frames.
pub struct Runtime {
    /// Every subsystem.
    pub engine: Engine,
    /// The shell.
    pub shell: Shell,
    /// The live applets.
    pub applets: Applets,
    /// Typing waiting to become one undo step.
    pub typing: Typing,
    /// The audio transport.
    pub transport: Transport,
    applied_revision: u64,
    saved_revision: u64,
    catalog_fingerprint: String,
    /// The open Settings window has the running applets' shortcut lists.
    live_keymaps: bool,
    /// The revision of where Sue Paint's canvas is composited, as the
    /// catalog shows it.
    canvas_status: u64,
    audio_config: Option<AudioConfig>,
    next_feed: Option<Instant>,
    next_tick: Option<Instant>,
    asked_for_audio: bool,
    quit: bool,
    restart: bool,
    interactive: bool,
    booted: bool,
    /// A file dialog a headless run could not show, kept for scripted runs
    /// to answer ([`Runtime::answer_pick`]).
    pending_pick: Option<FilePick>,
    /// A file dialog open beside Sue (phones and tablets), whose answer
    /// comes later ([`sue_platform::poll_picks`]).
    waiting_pick: Option<FilePick>,
    /// When to ask the system's file pickers for news again, while one is
    /// open or a picked file is being copied.
    next_pick_poll: Option<Instant>,
    /// Where the open project lives, once saved or opened.
    project: Option<PathBuf>,
    /// Bytes opened or successfully written at this path. A failed save
    /// may update the encoder cache but must never advance this stamp.
    project_stamp: Option<Stamp>,
    /// The open project file, so chunks this build does not know survive.
    /// Shared, so a keep's job can start from it without a copy on the
    /// interface thread.
    project_file: Arc<SueFile>,
    /// The files of late and the work Sue kept (the Hub's lists).
    work: WorkList,
    /// The files brought in, written out and copied in this run.
    pub(crate) transfers: Transfers,
    /// When to read running transfers' progress next.
    next_transfer_poll: Option<Instant>,
    /// The arena's revision when the work was last looked at for keeping.
    autosave_seen: u64,
    /// When to keep the work next, while a change waits for it.
    next_autosave: Option<Instant>,
    /// A suspension or failed provider write arrived during another keep.
    keep_pending: bool,
    /// The arena's revision when the project was last saved or opened
    /// (`None`: unknown, as after a recovery), so unchanged work is not
    /// kept.
    saved_at: Option<u64>,
    /// The arena's revision the work kept by this run holds.
    kept_at: Option<u64>,
    /// The kept work as its files hold it, so the next keep adds only
    /// what changed (`None`: the next keep writes it whole).
    kept: Option<Kept>,
    /// The project save running on a job: its result, where it goes.
    saving: Option<(Running<SavedFile>, PathBuf)>,
    /// Where to save once the running save is done, asked for meanwhile.
    save_next: Option<PendingSave>,
    /// Save As captures its destination immediately, independent of any
    /// previous project write still occupying the transfer workers.
    destination_checks: Option<sue_core::JobPool>,
    /// The unsaved work being kept on a job, and where.
    keeping: Option<(Running<KeptWork>, Autosave)>,
    /// Named recovery points have no part in saved_at or the journal.
    recovery_job: Option<Running<Result<recovery::Finished, String>>>,
    /// Working in a folder with others.
    together: shared::Together,
    /// The person's things being written to a folder of theirs.
    keep_job: Option<Running<Result<sue_wm::keepsakes::Saved, String>>>,
    /// Holds a project save's job until it is let go (tests).
    #[cfg(test)]
    pub(crate) save_gate: Option<std::sync::mpsc::Receiver<()>>,
    /// Holds a keep's job until it is let go (tests).
    #[cfg(test)]
    pub(crate) keep_gate: Option<std::sync::mpsc::Receiver<()>>,
    /// Makes a project save fail after this many bytes (tests).
    #[cfg(test)]
    pub(crate) fail_save_after: Option<u64>,
    /// The Hub was open in the last frame; its lists are read again each
    /// time it opens.
    hub_was_open: bool,
    /// Sue's own updates.
    updater: Updater,
    /// The memory everything that can be undone may take, in bytes.
    undo_memory: usize,
    /// When to read a running update check or download next.
    next_update_poll: Option<Instant>,
}

/// Said after opening something over unsaved work, which was kept.
fn replaced_work() -> String {
    tr!("the-work-before-is-kept")
}

/// What a project save's job hands back: the project's file, for the
/// next save, and how the write went.
type SavedFile = (SueFile, Result<sue_wm::shared::Written, String>);

struct PendingSave {
    path: PathBuf,
    document: Option<sue_core::EntityId>,
    expected: Option<Stamp>,
    /// A picker approval applies only to the revision selected.
    selected: Option<sue_core::JobHandle<Option<Stamp>>>,
}

/// What a keep's job hands back: the kept work's new state.
type KeptWork = Result<Kept, String>;

impl Runtime {
    /// Wraps a booted engine.
    ///
    /// # Errors
    /// Never today; kept for start-up checks.
    pub fn new(engine: Engine) -> Result<Self, String> {
        let theme = Theme::from_rice(&engine.world.rice);
        let shell = Shell::new(
            engine.config.clone(),
            theme,
            engine.profile,
            engine.capabilities.display_refresh_hz,
            engine.form_factor,
        );
        let applets = engine.launchpad.instantiate();
        let revision = engine.world.rice.revision();
        let fingerprint = catalog_fingerprint(&engine.world.rice);
        let updater = Updater::new(&engine.paths);
        Ok(Self {
            engine,
            shell,
            applets,
            typing: Typing::default(),
            transport: Transport::default(),
            applied_revision: revision,
            saved_revision: revision,
            catalog_fingerprint: fingerprint,
            live_keymaps: false,
            canvas_status: sue_paint::canvas_compositing_revision(),
            audio_config: None,
            next_feed: None,
            next_tick: None,
            asked_for_audio: false,
            quit: false,
            restart: false,
            interactive: false,
            booted: false,
            pending_pick: None,
            waiting_pick: None,
            next_pick_poll: None,
            project: None,
            project_stamp: None,
            project_file: Arc::default(),
            work: WorkList::default(),
            transfers: Transfers::default(),
            next_transfer_poll: None,
            autosave_seen: 0,
            next_autosave: None,
            keep_pending: false,
            saved_at: None,
            kept_at: None,
            kept: None,
            saving: None,
            save_next: None,
            destination_checks: None,
            keeping: None,
            recovery_job: None,
            together: shared::Together::new(),
            keep_job: None,
            #[cfg(test)]
            save_gate: None,
            #[cfg(test)]
            keep_gate: None,
            #[cfg(test)]
            fail_save_after: None,
            hub_was_open: false,
            updater,
            undo_memory: sue_platform::undo_memory(),
            next_update_poll: None,
        })
    }

    /// Lets the runtime use the OS: native dialogs, the file manager, audio.
    #[must_use]
    pub fn interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self.shell.set_interactive(interactive);
        self.remembering(interactive)
    }

    /// Lets the runtime remember work in Sue's data folder: the files of
    /// late and the work it keeps. Off, nothing is written there (tests and
    /// the self-check run beside people's own lists).
    #[must_use]
    pub fn remembering(mut self, on: bool) -> Self {
        if !on {
            self.work = WorkList::default();
            return self;
        }
        let dir = self.engine.paths.data_dir.join("work");
        let first = !sue_platform::fs::exists(dir.join("recent.txt"));
        self.work = WorkList::open(dir);
        // Sue Paint kept its own recent files before Sue did.
        if first
            && let Ok(text) = sue_platform::fs::read_to_string(
                self.engine.paths.data_dir.join("paint").join("recent.txt"),
            )
        {
            let paint = AppletId::new(sue_paint::ID).ok();
            let now = unix_now();
            let paths: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect();
            for (age, path) in paths.iter().enumerate().rev() {
                let when = now.saturating_sub(age as u64);
                let _ = self
                    .work
                    .remember(Path::new(path), false, paint.clone(), when);
            }
        }
        self.work.refresh();
        self.autosave_seen = self.engine.world.arena.revision();
        self
    }

    /// The files of late and the work Sue kept (tests and the
    /// self-check).
    #[must_use]
    pub fn work(&self) -> &WorkList {
        &self.work
    }

    /// Sue's updates, for the snapshot tour to show a release without
    /// the network.
    pub(crate) fn updater_mut(&mut self) -> &mut Updater {
        &mut self.updater
    }

    /// The current theme.
    pub fn theme(&self) -> &Theme {
        self.shell.theme()
    }

    /// `true` once the user confirmed quitting.
    #[must_use]
    pub fn wants_exit(&self) -> bool {
        self.quit
    }

    /// `true` when Sue should start again after closing (Restart Sue).
    #[must_use]
    pub fn wants_restart(&self) -> bool {
        self.restart
    }

    /// The applets' views that want windows of their own, for the host
    /// to open (none where the system gives Sue one window).
    #[must_use]
    pub fn windows(&self) -> Vec<sue_platform::WindowSpec> {
        self.shell.os_windows()
    }

    /// Builds one frame of the window of the view named `key` into `ui`,
    /// which covers that window, then serves what it asked for.
    pub fn window_ui(
        &mut self,
        key: &str,
        ui: &mut egui::Ui,
        textures: &mut dyn TextureUpload,
        now: Instant,
    ) {
        let _language = sue_lang::scope(&sue_wm::sue_language(&self.engine.world.rice));
        {
            let mut io = shell_io!(self, textures);
            self.shell.view_window_ui(key, ui, &mut io, now);
        }
        self.image_drop(ui.ctx());
        self.serve_requests(textures, now);
        self.refresh_rice();
    }

    /// The window of the view named `key` was closed (its close button,
    /// or the system's).
    pub fn window_closed(&mut self, key: &str, textures: &mut dyn TextureUpload, now: Instant) {
        let mut io = shell_io!(self, textures);
        self.shell.close_view(key, &mut io, now);
    }

    /// Changes whenever what a window shows may have changed: a document
    /// or a setting.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.engine
            .world
            .arena
            .revision()
            .wrapping_add(self.engine.world.rice.revision())
    }

    /// Builds one frame of the whole window into the root `ui`.
    /// Puts in use the history of the studio or tool on the page and its
    /// document, or Sue's own on the Hub; typing still open goes to the
    /// history it was typed in first.
    pub fn follow_history(&mut self) {
        self.engine.return_history();
        let arena = &self.engine.world.arena;
        let applet = self.shell.page().and_then(|page| self.applets.get(page));
        let scope = applet.and_then(|applet| applet.history_scope(arena));
        let same = matches!(&self.engine.history_key,
            crate::engine::HistoryKey::Applet(id, _) if self.shell.page() == Some(id));
        if same && scope.is_some_and(|document| arena.get_by_id(document).is_err()) {
            // The document shown was just undone. What shows instead is
            // known once the page has drawn; until then Redo is here.
            self.engine.history_mark = self.engine.history.cursor();
            return;
        }
        let key = match self.shell.page() {
            Some(page) => crate::engine::HistoryKey::Applet(page.clone(), scope),
            None => crate::engine::HistoryKey::Sue,
        };
        if key == self.engine.history_key {
            self.engine.use_history(key, Vec::new());
            return;
        }
        let goes_on = matches!(&self.engine.history_key,
        crate::engine::HistoryKey::Applet(_, Some(before))
            if same && applet.is_some_and(|applet| {
                applet.history_scope_of(arena, *before) == scope
            }));
        self.typing.flush(&mut self.engine.history);
        if goes_on {
            self.engine.continue_history(key.clone());
        }
        // The steps that made a new document are that document's; what was
        // open on the one before is not.
        let made = self.engine.made(&key);
        if let crate::engine::HistoryKey::Applet(was, _) = &self.engine.history_key {
            let was = was.clone();
            let mut textures = sue_platform::NoTextures;
            let textures = &mut textures;
            let mut io = shell_io!(self, textures);
            self.shell.leave_history(&was, &mut io, Instant::now());
        }
        self.engine.use_history(key, made);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, textures: &mut dyn TextureUpload, now: Instant) {
        let _language = sue_lang::scope(&sue_wm::sue_language(&self.engine.world.rice));
        if !self.booted {
            self.booted = true;
            // The icon pack chosen in Settings, and icons replaced one by
            // one, from the first frame on.
            let icons = sue_wm::icons::pack::IconHome::of(&self.engine.paths);
            if icons.chosen().is_some() || !icons.overrides().is_empty() {
                let _ = sue_wm::icons::pack::refresh(ui.ctx(), &icons);
            }
            let mut io = shell_io!(self, textures);
            self.shell.boot(&mut io);
            // The canvas's GPU program, made beside the interface from the
            // launch on (seconds through Direct3D 12's compiler), so it is
            // ready when the first picture opens.
            if self.interactive
                && self.engine.world.rice.get_str(sue_paint::GPU_COMPOSITING) != Some("off")
            {
                sue_paint::warm_gpu(textures);
            }
            if self.interactive
                && self
                    .engine
                    .world
                    .rice
                    .get_bool("updates.check_automatically")
                    .unwrap_or(true)
            {
                self.updater.check_at_start();
            }
        }
        self.poll_system_dialogs(textures, now);
        self.follow_history();
        self.engine.keep_histories_within(self.undo_memory);
        if self.engine.os.take_system_back(ui.ctx()) {
            self.shell.request_system_back();
        }
        {
            let mut io = shell_io!(self, textures);
            self.shell.ui(ui, &mut io, now);
        }
        self.scale_keys(ui.ctx());
        self.updates(ui.ctx(), textures, now);
        self.image_drop(ui.ctx());
        // Input or a request may have changed what an applet's tick
        // looks after (Space starts a clock, a click asks a monitor for
        // a frame): the ticks run right after this frame, not only when
        // something else wakes the loop.
        let asked =
            !self.engine.requests.is_empty() || ui.ctx().input(|input| !input.events.is_empty());
        self.serve_requests(textures, now);
        if asked {
            self.next_tick = Some(self.next_tick.map_or(now, |due| due.min(now)));
        }
        self.refresh_rice();
        // Where the canvas is composited is decided after start.
        let canvas = sue_paint::canvas_compositing_revision();
        if canvas != self.canvas_status {
            self.canvas_status = canvas;
            self.rebuild_catalog();
        }
        self.refresh_keymaps(ui.ctx());
        // Sue START's list is read again each time it opens.
        let hub = self.shell.hub_open();
        if hub && !self.hub_was_open {
            self.work.refresh();
        }
        self.hub_was_open = hub;
        self.schedule_autosave(now);
        #[cfg(target_arch = "wasm32")]
        sue_platform::web::protect_unsaved(
            !self.quit
                && (self.applets.holds_preview()
                    || self
                        .applets
                        .iter()
                        .any(|(_, applet)| !applet.unsaved(&self.engine.world.arena).is_empty())),
        );
        if !ui.ctx().input(|input| input.pointer.any_down())
            && let Some(Err(error)) = self.persist()
        {
            self.shell
                .notify(tr!("could-not-save-the-rice", error = error), true);
        }
    }

    /// Ask once before contacting the site of a dropped image.
    fn image_drop(&mut self, ctx: &egui::Context) {
        use sue_platform::fs::image_drop;
        use sue_wm::ui::{Answer, Dialog, Tone, confirm};

        if image_drop::take_failure(ctx) {
            self.shell.notify(tr!("image-drop-failed"), true);
        }
        if let Some(domain) = image_drop::domain(ctx) {
            let title = tr!("image-drop-title");
            let message = tr!("image-drop-question", domain = domain);
            let dialog = Dialog::new("sue-image-download", &title, self.theme())
                .accept(tr!("image-drop-download"))
                .cancel();
            if let Some(answer) = confirm(ctx, dialog, Tone::Info, &message) {
                image_drop::answer(ctx, answer == Answer::Accept);
            }
        }
    }

    /// Ctrl+Alt+= and Ctrl+Alt+- step the interface scale, when nothing
    /// in the frame took the keys first.
    /// The change applies at once, as one from Settings does.
    fn scale_keys(&mut self, ctx: &egui::Context) {
        let current = self.engine.config.ui_scale;
        if let Some(next) = sue_wm::scale::shortcut(ctx, current) {
            let _ = self.engine.world.rice.set(
                sue_wm::scale::UI_SCALE_KEY,
                sue_rice::RiceValue::Text(next.as_rice()),
            );
            ctx.request_repaint();
        }
    }

    /// Reads a running update check or download and draws the update
    /// window when it shows.
    fn updates(&mut self, ctx: &egui::Context, textures: &mut dyn TextureUpload, now: Instant) {
        self.follow_keeping();
        let polled = self.updater.poll();
        let theme = self.shell.theme().clone();
        let clicked = self.updater.ui(ctx, &theme);
        for action in [polled, clicked].into_iter().flatten() {
            match action {
                update::Action::OpenUrl(link) => self.open_url(&link),
                update::Action::Copy(text) => match sue_platform::copy_text(&text) {
                    Ok(()) => self.shell.notify(tr!("update-command-copied"), false),
                    Err(error) => self.shell.notify(error, true),
                },
                update::Action::Quit => {
                    self.shutdown();
                    self.quit = true;
                }
                update::Action::CheckAgain => self.updater.check(false),
                update::Action::OfferToKeep(updating) => {
                    self.offer_to_keep(updating, textures, now);
                }
                update::Action::PickKeepFolder => self.pick_keep_folder(),
                update::Action::KeepIn(folder) => self.keep_in(folder, textures, now),
                update::Action::StopKeeping => self.stop_keeping(),
                update::Action::ShowFolder(folder) => self.reveal(&folder),
            }
        }
        self.next_update_poll =
            (self.updater.busy() || self.keep_job.is_some()).then(|| now + update::POLL);
    }

    fn rebuild_catalog(&mut self) {
        self.engine.rebuild_catalog();
        self.live_keymaps = false;
    }

    /// Registration uses fresh applets. Ask the live ones for their
    /// current commands once per opening and after a catalog rebuild.
    fn refresh_keymaps(&mut self, ctx: &egui::Context) {
        if self.shell.window().map(AppletId::as_str) != Some(crate::settings::ID) {
            self.live_keymaps = false;
            return;
        }
        if self.live_keymaps {
            return;
        }
        self.live_keymaps = true;
        let catalog = &mut self.engine.catalog;
        for (_, applet) in self.applets.iter() {
            if let Some(map) = applet.live_keymap(catalog)
                && let Some(slot) = catalog.keymaps.iter_mut().find(|known| known.id == map.id)
                && *slot != map
            {
                *slot = map;
                ctx.request_repaint();
            }
        }
    }

    /// Re-applies config, profile and theme after any rice change (an edit,
    /// a live slider preview, an undo or a redo).
    fn refresh_rice(&mut self) {
        let revision = self.engine.world.rice.revision();
        if revision == self.applied_revision {
            return;
        }
        self.applied_revision = revision;
        if let Err(error) = self.engine.refresh_config() {
            self.shell
                .notify(tr!("settings-error", error = error), true);
            return;
        }
        if self.interactive {
            // Threads outside the frame (background jobs) read the global
            // language; frames open a scope of their own.
            sue_lang::set_language(&self.engine.config.language);
        }
        let theme = Theme::from_rice(&self.engine.world.rice);
        self.shell
            .apply_config(self.engine.config.clone(), theme, self.engine.profile);
        let fingerprint = catalog_fingerprint(&self.engine.world.rice);
        if fingerprint != self.catalog_fingerprint {
            self.catalog_fingerprint = fingerprint;
            self.rebuild_catalog();
        }
        // An open audio stream follows its settings.
        if self.engine.audio.is_some()
            && self.audio_config.as_ref() != Some(&self.engine.audio_config())
        {
            self.open_audio();
        }
    }

    /// What the loop should do next.
    pub fn pacing(&self, now: Instant) -> FramePacing {
        if self.quit {
            return FramePacing::Sleep;
        }
        let shell = self.shell.pacing(now);
        let shell_wake = match shell {
            FramePacing::WakeAt(at) => Some(at),
            _ => None,
        };
        let wake = [
            shell_wake,
            self.transport
                .is_playing()
                .then_some(self.next_feed.unwrap_or(now)),
            self.typing.deadline(),
            self.next_tick,
            self.next_pick_poll,
            self.next_autosave,
            self.next_transfer_poll,
            self.next_update_poll,
            self.shared_wake(now),
        ]
        .into_iter()
        .flatten()
        .min();
        if matches!(shell, FramePacing::Animate { .. }) {
            // The loop runs the timer only for a wake that is due: one
            // that is due goes first, so the applets' ticks (a playing
            // clock) never starve while the shell animates.
            return match wake {
                Some(at) if at <= now => FramePacing::WakeAt(at),
                _ => shell,
            };
        }
        wake.map_or(FramePacing::Sleep, FramePacing::WakeAt)
    }

    /// Runs timed work that is due. Returns `true` if the window must be
    /// redrawn.
    pub fn timer(&mut self, textures: &mut dyn TextureUpload, now: Instant) -> bool {
        let _language = sue_lang::scope(&sue_wm::sue_language(&self.engine.world.rice));
        let mut redraw = self.shell.expire(now);
        redraw |= self.poll_system_dialogs(textures, now);
        if self.typing.flush_if_paused(&mut self.engine.history, now) {
            redraw = true;
        }
        if self.transport.is_playing() && self.next_feed.is_none_or(|due| due <= now) {
            let volume = self
                .engine
                .world
                .rice
                .get_f64("audio.volume")
                .unwrap_or(0.8) as f32;
            match self.engine.audio.as_deref_mut() {
                Some(sink) => {
                    self.asked_for_audio = false;
                    self.transport.pump(&self.engine.world, sink, volume);
                }
                None if !self.asked_for_audio => {
                    self.asked_for_audio = true;
                    self.open_audio();
                }
                None => {}
            }
            self.next_feed = Some(now + FEED_INTERVAL);
            redraw = true;
        }
        if !self.transport.is_playing() {
            self.next_feed = None;
        }
        if self.next_tick.is_none_or(|due| due <= now) {
            let tick = {
                let mut io = shell_io!(self, textures);
                self.shell.tick(&mut io, now)
            };
            self.next_tick = tick.wake;
            redraw |= tick.repaint || tick.animating;
            self.serve_requests(textures, now);
        }
        if self.next_autosave.is_some_and(|due| due <= now) {
            self.next_autosave = None;
            self.autosave();
            redraw = true;
        }
        if self.next_transfer_poll.is_none_or(|due| due <= now) {
            let seen = self.transfers.revision();
            self.next_transfer_poll = self.transfers.poll().then_some(now + TRANSFER_POLL);
            redraw |= self.finish_jobs();
            if self.transfers.revision() != seen {
                // The start pages show the progress.
                self.shell.touch();
                redraw = true;
            }
        }
        // A running update check or download is read, and its window
        // drawn, in the frame.
        if self.next_update_poll.is_some_and(|due| due <= now) {
            self.next_update_poll = None;
            redraw = true;
        }
        redraw |= self.shared_timer(now);
        self.schedule_autosave(now);
        redraw
    }

    /// Closing: each piece of work not saved is asked about first (the
    /// shell's Save, Do Not Save, Cancel), then Sue quits. Returns `true`
    /// to close now.
    pub fn close_requested(&mut self) -> bool {
        if self.quit {
            return true;
        }
        // A drag still held (the window closed under the pen) ends
        // first, so what is asked about and saved is the finished work.
        self.settle_applets();
        if !self.interactive {
            return self.quit_checked();
        }
        self.shell.begin_quit();
        false
    }

    /// Has every applet end what it changed in place and has not finished
    /// (a drag still held), as it would be let go.
    fn settle_applets(&mut self) {
        let mut textures = sue_platform::NoTextures;
        let textures = &mut textures;
        let mut io = shell_io!(self, textures);
        self.shell.settle(&mut io, Instant::now());
    }

    /// Waits for an edit an applet still works out beside the interface,
    /// before an agent reads or changes the document.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(crate) fn finish_edits(&mut self) {
        let mut textures = sue_platform::NoTextures;
        let textures = &mut textures;
        let mut io = shell_io!(self, textures);
        self.shell.finish_edits(&mut io, Instant::now());
    }

    /// Every piece of work not saved has been asked about: quit. Returns
    /// `true` when closing.
    fn quit_checked(&mut self) -> bool {
        self.shutdown();
        self.quit = true;
        true
    }

    /// Saves what must survive: the open typing group, the rice, and the
    /// work nobody saved (kept for the Hub to offer next time).
    pub fn shutdown(&mut self) {
        self.settle_applets();
        self.typing.flush(&mut self.engine.history);
        if let Some(Err(error)) = self.persist() {
            eprintln!("sue: could not save the rice: {error}");
        }
        self.end_keeping();
        // A save that runs is let finish, then the work is kept.
        self.wait_jobs();
        self.autosave();
        self.wait_jobs();
        self.end_shared();
        sue_paint::movie::close();
    }

    /// A suspended app may get no further frames before its process ends.
    /// Settle in-place edits and launch local recovery without blocking
    /// Android's lifecycle on a slow document provider.
    pub fn suspend(&mut self) {
        self.settle_applets();
        self.typing.flush(&mut self.engine.history);
        self.transfers.poll();
        self.finish_jobs();
        self.keep_now();
    }

    fn keep_now(&mut self) {
        self.keep_pending = self.keeping.is_some() || self.recovery_job.is_some();
        if !self.keep_pending && self.autosave_interval().is_some() {
            // Retry a failed keep even when there has been no further input.
            self.autosave_seen = self.engine.world.arena.revision().wrapping_add(1);
            self.next_autosave = None;
            self.keep_changes(true);
        }
    }

    /// How often unsaved work is kept, or `None` when it is not (no folder
    /// to keep it in, or `general.autosave_seconds` is 0).
    fn autosave_interval(&self) -> Option<Duration> {
        self.work.dir()?;
        let seconds = self
            .engine
            .world
            .rice
            .get_i64("general.autosave_seconds")
            .unwrap_or(60);
        u64::try_from(seconds)
            .ok()
            .filter(|seconds| *seconds > 0)
            .map(Duration::from_secs)
    }

    /// After a change, keeps the work once the riced interval has passed.
    fn schedule_autosave(&mut self, now: Instant) {
        if self.next_autosave.is_none()
            && self.engine.world.arena.revision() != self.autosave_seen
            && let Some(interval) = self.autosave_interval()
        {
            self.next_autosave = Some(now + interval);
        }
    }

    /// Keeps the work if it changed and nobody saved it, for the Hub to
    /// offer under Unsaved Work, on a job from a snapshot of the arena
    /// (only what changed since the last keep is written); lets the kept
    /// copy go once the work is saved (or empty) again. While a save or a
    /// keep runs it waits for the next turn.
    fn autosave(&mut self) {
        self.keep_changes(false);
    }

    fn keep_changes(&mut self, urgent: bool) {
        if self.autosave_interval().is_none()
            || (!urgent && self.saving.is_some())
            || self.keeping.is_some()
            || self.recovery_job.is_some()
        {
            return;
        }
        // A preview shown in place (a 3D layer dragged) is never kept:
        // the keep waits for the drag to end.
        if self.applets.holds_preview() {
            self.next_autosave = Some(Instant::now() + Duration::from_secs(1));
            return;
        }
        let revision = self.engine.world.arena.revision();
        if revision == self.autosave_seen {
            return;
        }
        self.autosave_seen = revision;
        if (self.engine.world.arena.is_empty() && self.project.is_none())
            || Some(revision) == self.saved_at
        {
            self.release_kept();
            return;
        }
        if Some(revision) == self.kept_at {
            return;
        }
        let (name, page) = self.what_is_open();
        let Some(mut autosave) =
            self.work
                .next_keep(self.project.as_deref(), &name, page, unix_now())
        else {
            return;
        };
        // A later keep must never legitimize another artist's disk edits.
        autosave.project_stamp = self.project_stamp;
        // The first keep starts from the open project's file, so chunks
        // this build does not know are kept too. The job copies it, not
        // the interface thread.
        let kept = self.kept.take();
        let project_file = kept.is_none().then(|| Arc::clone(&self.project_file));
        let snapshot = self.engine.world.arena.clone();
        let target = autosave.clone();
        #[cfg(test)]
        let gate = self.keep_gate.take();
        let running = Running::spawn(
            &mut self.transfers,
            TransferKind::Export,
            &tr!("unsaved-work-transfer", title = autosave.title()),
            None,
            revision,
            move |job| {
                #[cfg(test)]
                if let Some(gate) = gate {
                    let _ = gate.recv();
                }
                let kept = kept.unwrap_or_else(|| {
                    Kept::starting_from(project_file.map(Arc::unwrap_or_clone).unwrap_or_default())
                });
                let mut next = kept.file.clone();
                next.set_arena_with(
                    &snapshot,
                    &|_| true,
                    &sue_core::pixels::PixelOptions::AUTOSAVE,
                );
                job.set_progress(0.5);
                let written = target
                    .write(Some(kept), next, || save::preview(&snapshot))
                    .map_err(|error| error.to_string());
                job.set_progress(1.0);
                let result = written.as_ref().map(|_| ()).map_err(Clone::clone);
                (written, result)
            },
        );
        self.keeping = Some((running, autosave));
        self.next_transfer_poll = Some(Instant::now());
    }

    /// Lets go of the work this run kept: it is saved, or there is none.
    fn release_kept(&mut self) {
        self.kept_at = None;
        self.kept = None;
        let _ = self.work.release();
    }

    /// Takes in the saves and keeps that finished. Returns `true` if one
    /// did.
    fn finish_jobs(&mut self) -> bool {
        let mut done = self.finish_recovery();
        if let Some((running, path)) = &self.saving {
            if let Some((file, result)) = running.take() {
                let (revision, path) = (running.revision, path.clone());
                self.saving = None;
                self.project_file = Arc::new(file);
                self.saved(&path, revision, result);
                done = true;
            } else if running.lost(&self.transfers) {
                // The job crashed with the file. The project's file on
                // disk was not replaced, so it is read again for the
                // chunks this build does not know (Rule 3). What it says
                // about its save holds only while it is the one opened.
                let path = path.clone();
                self.saving = None;
                let stamp = self.project_stamp;
                let read = |project: &Path| {
                    let bytes = sue_platform::fs::read(project).ok()?;
                    let mut file = SueFile::from_bytes(&bytes).ok()?;
                    if stamp != Some(Stamp::of_bytes(&bytes)) {
                        sue_wm::shared::Saved::take_out(&mut file);
                    }
                    Some(file)
                };
                self.project_file =
                    Arc::new(self.project.as_deref().and_then(read).unwrap_or_default());
                self.save_failed(&path, &tr!("the-save-stopped"));
                done = true;
            }
        }
        if let Some((running, autosave)) = &self.keeping {
            let finished = running.take();
            if finished.is_some() || running.lost(&self.transfers) {
                let (revision, autosave) = (running.revision, autosave.clone());
                self.keeping = None;
                match finished {
                    Some(Ok(kept)) => {
                        self.kept = Some(kept);
                        self.kept_at = Some(revision);
                        self.work.kept(autosave);
                        // A save that ended while this keep ran holds this
                        // work or newer: what was just kept goes.
                        if self.saved_at.is_some_and(|saved| saved >= revision) {
                            self.release_kept();
                        }
                    }
                    Some(Err(error)) => {
                        // Written whole next time.
                        self.kept = None;
                        self.shell
                            .notify(tr!("could-not-keep-unsaved-work", error = error), true);
                    }
                    None => self.kept = None,
                }
                done = true;
            }
        }
        if done
            && self.saving.is_none()
            && self.recovery_job.is_none()
            && let Some(next) = self.save_next.take()
        {
            self.begin_save(next);
        }
        if done && self.keep_pending {
            self.keep_now();
        }
        done
    }

    /// Waits for the running save and keep to finish, and takes them in
    /// (the self-check, which reads the file next).
    pub fn finish_jobs_now(&mut self) {
        self.wait_jobs();
    }

    /// Waits for the running save and keep to finish, and takes them in.
    fn wait_jobs(&mut self) {
        while self.saving.is_some()
            || self.keeping.is_some()
            || self.save_next.is_some()
            || self.recovery_job.is_some()
        {
            self.transfers.poll();
            if !self.finish_jobs() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// Keeps the work about to be replaced if nobody saved it, so the Hub
    /// offers it; what comes next is kept apart from it. Returns `true`
    /// when something was kept.
    fn set_aside(&mut self) -> bool {
        if self.autosave_interval().is_none() {
            self.wait_jobs();
            return false;
        }
        self.wait_jobs();
        // Look again, whether or not the timer came.
        self.autosave_seen = self.engine.world.arena.revision().wrapping_add(1);
        self.autosave();
        self.wait_jobs();
        // A failed journal write may leave an older revision on disk.
        let kept = self.kept_at == Some(self.engine.world.arena.revision());
        self.work.start_over();
        self.kept_at = None;
        self.kept = None;
        self.next_autosave = None;
        kept
    }

    /// What the page shows, by name, and the page: for the kept work's
    /// note.
    fn what_is_open(&self) -> (String, Option<AppletId>) {
        let page = self.shell.page().cloned();
        let focus = page
            .as_ref()
            .and_then(|id| self.applets.get(id))
            .and_then(|applet| applet.focus())
            .and_then(|id| self.engine.world.arena.get_by_id(id).ok())
            .map(|entity| entity.name().to_owned());
        match focus {
            Some(name) => (name, page),
            None => self.first_page(page.as_ref()).map_or_else(
                || (String::new(), page.clone()),
                |(entity, applet)| {
                    let name = self
                        .engine
                        .world
                        .arena
                        .get_by_id(entity)
                        .map(|entity| entity.name().to_owned())
                        .unwrap_or_default();
                    (name, Some(applet))
                },
            ),
        }
    }

    /// The first thing in the project a studio works on (or else a tool),
    /// and where: `prefer` first, when it takes something.
    fn first_page(&self, prefer: Option<&AppletId>) -> Option<(sue_core::EntityId, AppletId)> {
        let mut studio = None;
        let mut tool = None;
        for (_, entity) in self.engine.world.arena.iter() {
            if let Some(prefer) = prefer
                && self
                    .applets
                    .get(prefer)
                    .is_some_and(|applet| applet.accepts(entity))
            {
                return Some((entity.id(), prefer.clone()));
            }
            let Some(applet) = self.applets.page_for(entity) else {
                continue;
            };
            let role = self.applets.manifest(&applet).map(|manifest| manifest.role);
            if role == Some(AppletRole::Studio) {
                studio.get_or_insert((entity.id(), applet));
            } else {
                tool.get_or_insert((entity.id(), applet));
            }
        }
        studio.or(tool)
    }

    /// Opens what the project holds in its studio (`prefer` first). Returns
    /// the studio or tool, if anything opened.
    pub(crate) fn open_first_page(
        &mut self,
        prefer: Option<&AppletId>,
        textures: &mut dyn TextureUpload,
        now: Instant,
    ) -> Option<AppletId> {
        let paint = AppletId::new(sue_paint::ID).ok()?;
        let selected = save::canvas(&self.project_file, &self.engine.world.arena)
            .or_else(|| save::legacy_canvas(&self.engine.world.arena, self.project.as_deref()))
            .filter(|_| prefer.is_none_or(|p| p == &paint) && self.applets.get(&paint).is_some())
            .map(|id| (id, paint));
        let (entity, applet) = selected.or_else(|| self.first_page(prefer))?;
        self.request(
            ShellRequest::OpenIn {
                entity,
                applet: applet.clone(),
            },
            textures,
            now,
        );
        Some(applet)
    }

    /// Brings back the work kept as `id` and opens it in its studio. The
    /// work it replaces is kept first if nobody saved it.
    fn recover(&mut self, id: &str, textures: &mut dyn TextureUpload, now: Instant) {
        let Some(kept) = self.work.autosave(id).cloned() else {
            self.shell.notify(tr!("that-unsaved-work-is-gone"), true);
            return;
        };
        let file = match kept.load() {
            Ok(file) => file,
            Err(error) => {
                self.shell.notify(
                    tr!("cannot-recover", title = kept.title(), error = error),
                    true,
                );
                return;
            }
        };
        let replaced = self.set_aside();
        self.typing.flush(&mut self.engine.history);
        self.transport
            .set_playing(false, self.engine.audio.as_deref_mut());
        if let Err(error) = self.engine.world.load_file(&file, &sue_model::registry()) {
            self.shell.notify(
                tr!("cannot-recover", title = kept.title(), error = error),
                true,
            );
            return;
        }
        self.engine.forget_histories();
        self.typing = Typing::default();
        // Keep provider recovery separate from a document someone may
        // have changed elsewhere. Save asks for a fresh destination.
        self.project = kept
            .project
            .as_ref()
            .filter(|path| !sue_platform::fs::provider_project(path))
            .cloned();
        self.project_stamp = kept.project_stamp.filter(|_| {
            self.project
                .as_deref()
                .is_some_and(sue_platform::fs::project::tracked)
        });
        for (_, applet) in self.applets.iter_mut() {
            applet.project_replaced(&self.engine.world.arena, None);
        }
        self.project_file = Arc::new(file);
        self.together.reopened();
        // This run keeps it from now on, until it is saved; its next keep
        // writes it whole.
        self.work.adopt(&kept.id);
        self.saved_at = None;
        self.kept_at = Some(self.engine.world.arena.revision());
        self.kept = None;
        self.autosave_seen = self.engine.world.arena.revision();
        self.shell.notify(
            tr!(
                "recovered-save-keep",
                title = kept.title(),
                value = if replaced {
                    replaced_work()
                } else {
                    String::new()
                }
            ),
            false,
        );
        self.open_first_page(kept.page.as_ref(), textures, now);
    }

    /// Throws away the work kept as `id`; its notice's Undo brings it
    /// back until Sue starts again.
    fn discard(&mut self, id: &str) {
        let title = self
            .work
            .autosave(id)
            .map_or_else(String::new, sue_wm::Autosave::title);
        match self.work.set_aside(id) {
            Ok(Some(_)) => self.shell.notify_undoable(
                tr!("discarded", title = title),
                ShellRequest::Restore(id.to_owned()),
            ),
            Ok(None) => {}
            Err(error) => self
                .shell
                .notify(tr!("cannot-discard", title = title, error = error), true),
        }
    }

    /// Puts `path` first in the files of late.
    fn remember(&mut self, path: &Path, saved: bool, page: Option<AppletId>) {
        if sue_platform::fs::image_drop::bytes(path).is_some() {
            return;
        }
        if !saved {
            self.transfers.done(
                TransferKind::Import,
                &file_name(path),
                Some(path.to_path_buf()),
            );
        }
        if let Err(error) = self.work.remember(path, saved, page, unix_now()) {
            self.shell
                .notify(tr!("cannot-remember-the-recent-files", error = error), true);
        }
    }

    /// Writes the rice back to its file if it changed. Untouched lines are
    /// written byte for byte.
    pub fn persist(&mut self) -> Option<std::io::Result<PathBuf>> {
        let revision = self.engine.world.rice.revision();
        if revision == self.saved_revision {
            return None;
        }
        self.saved_revision = revision;
        let path = self.engine.rice_path();
        Some(write_atomic(&path, self.engine.world.rice.to_suerice().as_bytes()).map(|()| path))
    }

    /// Carries out what applets and the shell asked the engine for.
    fn serve_requests(&mut self, textures: &mut dyn TextureUpload, now: Instant) {
        for _ in 0..8 {
            let requests = std::mem::take(&mut self.engine.requests);
            if requests.is_empty() {
                break;
            }
            for request in requests {
                let leftover = {
                    let mut io = shell_io!(self, textures);
                    self.shell.handle(request, &mut io, now)
                };
                match leftover {
                    Some(ShellRequest::Notify(text)) => self.shell.notify(text, false),
                    Some(ShellRequest::Fail(text)) => self.shell.notify(text, true),
                    Some(ShellRequest::OpenFile(path)) => self.open_path(&path, textures, now),
                    Some(ShellRequest::Command(command)) if command == "app.save_my_things" => {
                        self.offer_to_keep(false, textures, now);
                    }
                    Some(ShellRequest::Command(command)) => self.run_command(&command),
                    Some(ShellRequest::Picked { pick, path }) => {
                        self.picked(&pick, &path, textures, now);
                    }
                    Some(ShellRequest::PickFile(pick)) => self.pick_with_system_dialog(pick),
                    Some(ShellRequest::Remember { path, saved }) => {
                        let page = self.shell.page().cloned();
                        self.remember(&path, saved, page);
                    }
                    Some(ShellRequest::Forget(path)) => {
                        let _ = self.work.forget(&path);
                    }
                    Some(ShellRequest::PutBack(path)) => {
                        if let Err(error) = self.work.put_back(&path) {
                            self.shell.notify(
                                tr!("cannot-remember-the-recent-files", error = error),
                                true,
                            );
                        }
                    }
                    Some(ShellRequest::Recover(id)) => self.recover(&id, textures, now),
                    Some(ShellRequest::Shared(ask)) => self.shared_ask(ask, textures, now),
                    Some(ShellRequest::CreateRecoveryPoint(name)) => self.create_point(&name),
                    Some(ShellRequest::CopyRecoveryPoint(id)) => self.pick_point_copy(id),
                    Some(ShellRequest::Discard(id)) => self.discard(&id),
                    Some(ShellRequest::Restore(id)) => {
                        if let Err(error) = self.work.restore(&id) {
                            self.shell
                                .notify(tr!("cannot-bring-back", error = error), true);
                        }
                    }
                    Some(ShellRequest::Labels(edit)) => {
                        if let Err(error) = self.work.edit_labels(&edit) {
                            self.shell.notify(
                                tr!("cannot-remember-the-recent-files", error = error),
                                true,
                            );
                        }
                    }
                    Some(_) | None => {}
                }
            }
        }
        if self.transfers.running() > 0 {
            self.next_transfer_poll.get_or_insert(now + TRANSFER_POLL);
        }
        // Files just written to paths a dialog chose go on to the place
        // the person chose, where the system keeps it apart (phones and
        // tablets).
        if self.recovery_job.is_none() {
            // A picked path can be phone staging. Never deliver a
            // recovery copy while it is still being written.
            sue_platform::deliver_picked_files();
        }
        if sue_platform::picks_busy() {
            self.next_pick_poll.get_or_insert(now + PICK_POLL);
        } else {
            self.next_pick_poll = None;
        }
    }

    fn run_command(&mut self, command: &str) {
        match command {
            "file.open" => self.pick_and_open(),
            "file.save" => self.save_project(false),
            "file.save_as" => self.save_project(true),
            "app.quit" => {
                if self.close_requested() {
                    self.quit = true;
                }
            }
            "app.quit.checked" => {
                self.quit_checked();
            }
            "rice.reload" => self.reload_rice(),
            "app.check_updates" => {
                if self.interactive {
                    self.updater.check(false);
                    self.shell.touch();
                } else {
                    self.shell.notify(tr!("checking-for-updates"), false);
                }
            }
            "rice.export" => self.export_rice(),
            "rice.reveal" => {
                let dir = self.engine.paths.rice_dir();
                self.reveal(&dir);
            }
            "app.restart" => {
                self.shutdown();
                self.restart = true;
                self.quit = true;
            }
            "audio.start" => {
                if self.engine.audio.is_none() {
                    self.open_audio();
                }
            }
            other => {
                if let Some(path) = other.strip_prefix("reveal:") {
                    self.reveal(Path::new(path));
                } else if let Some(path) = other.strip_prefix("reveal-file:") {
                    self.reveal_file(Path::new(path));
                } else if let Some(link) = other.strip_prefix("open-url:") {
                    self.open_url(link);
                } else {
                    self.shell
                        .notify(tr!("unknown-command", other = other), true);
                }
            }
        }
    }

    /// Opens a web page in the system's browser.
    fn open_url(&mut self, link: &str) {
        if !self.interactive {
            self.shell.notify(tr!("link", link = link), false);
            return;
        }
        if let Err(error) = sue_platform::open_url(link) {
            self.shell
                .notify(tr!("cannot-open-the-link", error = error), true);
        }
    }

    fn reveal(&mut self, dir: &Path) {
        if !self.interactive {
            self.shell.notify(tr!("folder", dir = dir.display()), false);
            return;
        }
        if let Err(error) = sue_platform::reveal_folder(dir) {
            self.shell
                .notify(tr!("cannot-open-the-folder", error = error), true);
        }
    }

    /// Shows a file selected in the system file manager.
    fn reveal_file(&mut self, path: &Path) {
        if !self.interactive {
            self.shell.notify(tr!("file", path = path.display()), false);
            return;
        }
        if let Err(error) = sue_platform::reveal_file(path) {
            self.shell
                .notify(tr!("cannot-show-the-file", error = error), true);
        }
    }

    /// Asks the system's dialog for a file to open.
    fn pick_and_open(&mut self) {
        self.engine
            .requests
            .push(ShellRequest::PickFile(FilePick::open(
                None,
                "open",
                &tr!("open-file"),
            )));
    }

    /// Carries out a file the system's dialog picked for the shell or
    /// engine.
    fn picked(
        &mut self,
        pick: &FilePick,
        path: &Path,
        textures: &mut dyn TextureUpload,
        now: Instant,
    ) {
        match pick.purpose.as_str() {
            "open" => self.open_path(path, textures, now),
            "save-project" => self.save_to(path, pick.project_document, true),
            keep::PICK => self.updater.keep_picked(path.to_path_buf()),
            shared::PICK => self.show_shared_window(Some(path.to_path_buf()), now),
            value if value.starts_with(recovery::PICK) => {
                self.copy_point(&value[recovery::PICK.len()..], path);
            }
            "export-rice" => {
                let text = self.engine.world.rice.to_suerice();
                match write_atomic(path, text.as_bytes()) {
                    Ok(()) => self.shell.notify_saved(path, "rice"),
                    Err(error) => self.shell.notify(tr!("export-failed", error = error), true),
                }
            }
            other => self
                .shell
                .notify(tr!("nothing-asked-file", other = other), true),
        }
    }

    /// Shows the system's open, save or folder dialog for `pick`; the
    /// chosen path comes back as [`ShellRequest::Picked`], at once on
    /// desktops and later on phones and tablets. A headless run keeps the
    /// pick for a script to answer.
    fn pick_with_system_dialog(&mut self, pick: FilePick) {
        if !self.interactive {
            self.shell
                .notify(tr!("choosing-files-needs-desktop-window"), false);
            self.pending_pick = Some(pick);
            return;
        }
        let filters = pick.filters();
        let start = pick
            .start
            .clone()
            .unwrap_or_else(|| self.engine.paths.home_dir.clone());
        let mut pick = pick;
        let answer = match &pick.save_as {
            Some(name) => sue_platform::pick_save_file(&pick.title, Some(&start), name, &filters),
            None if pick.folders => sue_platform::pick_folder(&pick.title, Some(&start)),
            // Several files: the first is the answer, the rest go with it.
            None if pick.many => {
                match sue_platform::pick_open_files(&pick.title, Some(&start), &filters) {
                    Ok(mut files) => {
                        let first = files.remove(0);
                        pick.also = files;
                        Picking::Chosen(first)
                    }
                    Err(answer) => answer,
                }
            }
            None => sue_platform::pick_open_file(&pick.title, Some(&start), &filters),
        };
        self.answered(pick, answer);
    }

    /// Carries out a system dialog's answer to `pick`.
    fn answered(&mut self, pick: FilePick, answer: Picking) {
        match answer {
            Picking::Chosen(path) => self
                .engine
                .requests
                .push(ShellRequest::Picked { pick, path }),
            Picking::Cancelled => {}
            Picking::Waiting => self.waiting_pick = Some(pick),
            Picking::Failed(why) => self
                .shell
                .notify(tr!("cannot-choose-a-file", why = why), true),
        }
    }

    /// Takes the answers of file dialogs open beside Sue (phones and
    /// tablets) and serves them. Returns `true` if any came.
    fn poll_system_dialogs(&mut self, textures: &mut dyn TextureUpload, now: Instant) -> bool {
        if self.next_pick_poll.is_none() {
            return false;
        }
        let news = sue_platform::poll_picks();
        self.next_pick_poll = sue_platform::picks_busy().then_some(now + PICK_POLL);
        if news.is_empty() {
            return false;
        }
        for news in news {
            match news {
                PickNews::Answered(answer) => {
                    if let Some(pick) = self.waiting_pick.take() {
                        self.answered(pick, answer);
                    }
                }
                PickNews::Failed(why) => self.shell.notify(why, true),
            }
        }
        self.serve_requests(textures, now);
        true
    }

    /// Cancel a scripted file choice without satisfying another request.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn cancel_pick(&mut self) -> bool {
        self.pending_pick.take().is_some()
    }

    /// The file dialog a headless run could not show, if any.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    #[must_use]
    pub fn pending_pick(&self) -> Option<&FilePick> {
        self.pending_pick.as_ref()
    }

    /// Answers the pending file dialog with `path`, as if it had been
    /// chosen there (scripted runs, snapshots and tests). Returns `false`
    /// when no dialog was waiting.
    pub fn answer_pick(
        &mut self,
        path: &Path,
        textures: &mut dyn TextureUpload,
        now: Instant,
    ) -> bool {
        let Some(pick) = self.pending_pick.take() else {
            return false;
        };
        self.request(
            ShellRequest::Picked {
                pick,
                path: path.to_path_buf(),
            },
            textures,
            now,
        );
        true
    }

    /// The open project's path, if it has one.
    #[must_use]
    pub fn project(&self) -> Option<&Path> {
        self.project.as_deref()
    }

    /// Saves the project to its file, asking where first if it has none
    /// (or when `choose` is set).
    pub fn save_project(&mut self, choose: bool) {
        if !choose && self.nothing_to_share() {
            return;
        }
        // What is still open on the canvas (a transform) is kept first, so
        // the file holds finished work.
        self.settle_applets();
        let path = match (&self.project, choose) {
            // Old recovery notes have no baseline. Save As obtains a new
            // approval without guessing from the time of an autosave.
            (Some(path), false)
                if self.project_stamp.is_some() || !sue_platform::fs::project::tracked(path) =>
            {
                path.clone()
            }
            _ => {
                // The system's dialog asks where; `picked` saves.
                let start = self
                    .project
                    .as_ref()
                    .and_then(|path| path.parent().map(Path::to_path_buf))
                    .unwrap_or_else(|| self.engine.paths.home_dir.clone());
                let mut pick = FilePick::save(
                    None,
                    "save-project",
                    &tr!("save-project"),
                    &tr!("untitled-sue"),
                )
                .types(vec![sue_wm::FileType::new(&tr!("sue-project"), &["sue"])])
                .starting_in(Some(start));
                if choose {
                    pick.project_document = self
                        .shell
                        .page()
                        .and_then(|page| self.applets.get(page))
                        .and_then(|applet| applet.focus());
                }
                self.engine.requests.push(ShellRequest::PickFile(pick));
                return;
            }
        };
        self.save_to(&path, None, false);
    }

    /// Saves the project to `path`: on a job when people work in Sue's
    /// window ([`Self::start_save`]), before it returns in a scripted run
    /// (tests, the self-check, snapshots), whose next step reads the file.
    fn save_to(&mut self, path: &Path, document: Option<sue_core::EntityId>, confirmed: bool) {
        if document.is_some_and(|id| self.engine.world.arena.get_by_id(id).is_err()) {
            self.shell
                .notify(sue_lang::text("wm", "that-is-gone"), true);
            return;
        }
        let mut next = self.pending_save(path, confirmed);
        next.document = document;
        if self.interactive {
            self.begin_save(next);
        } else {
            // A failure is said by `saved`.
            let _ = self.save_project_for(next);
        }
    }

    /// Starts writing the project to `path` on a job, from a snapshot of
    /// the document; people go on working meanwhile, and the transfers
    /// list shows how far it got. A save asked for while one runs follows
    /// it.
    pub fn start_save(&mut self, path: &Path) {
        let next = self.pending_save(path, false);
        self.begin_save(next);
    }

    fn pending_save(&mut self, path: &Path, confirmed: bool) -> PendingSave {
        // Scripts can also name a new destination explicitly. A repeated
        // Save to a file being written follows that job's result instead.
        let different = self.project.as_deref() != Some(path)
            && self
                .saving
                .as_ref()
                .is_none_or(|(_, target)| target != path);
        let selected = if (confirmed || different) && sue_platform::fs::project::tracked(path) {
            let destination = sue_platform::fs::project::Destination::capture(path);
            let pool = self
                .destination_checks
                .get_or_insert_with(|| sue_core::JobPool::new(1));
            let path = path.to_path_buf();
            Some(pool.spawn(file_name(&path), move |job| {
                destination
                    .and_then(|chosen| {
                        chosen.fingerprint(&path, || {
                            if job.is_cancelled() {
                                Err(std::io::ErrorKind::Interrupted.into())
                            } else {
                                Ok(())
                            }
                        })
                    })
                    .map_err(|error| {
                        if error.kind() == std::io::ErrorKind::AlreadyExists {
                            tr!("project-save-conflict")
                        } else {
                            error.to_string()
                        }
                    })
            }))
        } else {
            None
        };
        PendingSave {
            path: path.to_path_buf(),
            document: None,
            expected: self.expected_stamp(path),
            selected,
        }
    }

    fn expected_stamp(&self, path: &Path) -> Option<Stamp> {
        self.project_stamp
            .filter(|_| self.project.as_deref() == Some(path))
    }

    fn begin_save(&mut self, mut next: PendingSave) {
        if self.saving.is_some() || self.recovery_job.is_some() {
            if let Some(old) = self.save_next.replace(next)
                && let Some(check) = old.selected
            {
                check.cancel();
            }
            return;
        }
        let input = self.save_input(&mut next);
        let path = next.path.as_path();
        #[cfg(test)]
        let gate = self.save_gate.take();
        let running = Running::spawn(
            &mut self.transfers,
            TransferKind::Export,
            &file_name(path),
            Some(path.to_path_buf()),
            self.engine.world.arena.revision(),
            move |job| {
                #[cfg(test)]
                if let Some(gate) = gate {
                    let _ = gate.recv();
                }
                let (file, result) = save::save(input, Some(job));
                ((file, result.clone()), result.map(|_| ()))
            },
        );
        self.saving = Some((running, next.path));
        self.next_transfer_poll = Some(Instant::now());
        self.shell.touch();
    }

    /// `true` while a project save runs (tests).
    #[cfg(test)]
    #[must_use]
    pub fn is_saving(&self) -> bool {
        self.saving.is_some() || self.save_next.is_some()
    }

    /// What a save of the document now to `path` takes to its job: the
    /// project's file (lent, it comes back) and a snapshot of the arena,
    /// which shares every raster's pixels.
    fn save_input(&mut self, next: &mut PendingSave) -> SaveInput {
        use sue_core::file::{ARENA, PIXELS, THUMBNAIL};

        let version = self.next_version();
        let path = next.path.as_path();
        let document = next.document;

        self.typing.flush(&mut self.engine.history);
        self.follow_history();
        self.project_save_event(save::Event::Starting(document));
        // Suspension may need a separate keep while the provider owns the
        // save. Ordinary picture files can be rebuilt from the arena. Keep
        // a shared base for files carrying other chunks or header data.
        let preserve = sue_platform::fs::provider_project(path)
            && (!self.project_file.header_extension().is_empty()
                || self
                    .project_file
                    .chunks()
                    .iter()
                    .any(|chunk| !matches!(chunk.tag, ARENA | PIXELS | THUMBNAIL)));
        let active = document
            .or_else(|| {
                self.shell
                    .page()
                    .and_then(|page| self.applets.get(page))
                    .and_then(|applet| applet.focus())
            })
            .filter(|&id| {
                self.engine
                    .world
                    .arena
                    .get_by_id(id)
                    .is_ok_and(sue_model::picture::is_picture)
            });
        SaveInput {
            active,
            // A preceding Save may have advanced this file. A preceding
            // Save As may instead have switched away from this file.
            expected: self.expected_stamp(path).or(next.expected),
            selected: next.selected.take(),
            file: if preserve {
                Arc::clone(&self.project_file)
            } else {
                std::mem::take(&mut self.project_file)
            },
            arena: self.engine.world.arena.clone(),
            path: path.to_path_buf(),
            version,
            #[cfg(test)]
            fail_after: self.fail_save_after,
            #[cfg(not(test))]
            fail_after: None,
        }
    }

    /// Writes the project to `path` (atomically) and remembers the path,
    /// before it returns: the same work as [`Self::start_save`], here.
    ///
    /// # Errors
    /// The file system's message.
    pub fn save_project_to(&mut self, path: &Path) -> Result<(), String> {
        let next = self.pending_save(path, false);
        self.save_project_for(next)
    }

    fn save_project_for(&mut self, mut next: PendingSave) -> Result<(), String> {
        self.wait_jobs();
        let input = self.save_input(&mut next);
        let path = next.path.as_path();
        let revision = input.arena.revision();
        let (file, result) = save::save(input, None);
        self.project_file = Arc::new(file);
        match &result {
            Ok(_) => self.transfers.done(
                TransferKind::Export,
                &file_name(path),
                Some(path.to_path_buf()),
            ),
            Err(error) => self.transfers.failed(
                TransferKind::Export,
                &file_name(path),
                Some(path.to_path_buf()),
                error,
            ),
        };
        self.saved(path, revision, result.clone());
        result.map(|_| ())
    }

    /// Says a save to `path` failed with `error`, in plain words, that the
    /// work is still open, and offers Save As... to keep it elsewhere.
    fn save_failed(&mut self, path: &Path, error: &str) {
        self.project_save_event(save::Event::Finished(None));
        if sue_platform::fs::provider_project(path) {
            self.keep_now();
        }
        let text = format!(
            "{} {}",
            tr!(
                "cannot-save",
                value = file_name(path),
                error = sue_wm::plain_error(&error.to_owned())
            ),
            sue_lang::text("wm", "error-work-kept"),
        );
        self.shell.notify_with(
            text,
            sue_lang::text("wm", "menu-save-as"),
            ShellRequest::Command("file.save_as".to_owned()),
        );
    }

    /// A save of the arena at `revision` to `path` ended with `result`.
    fn saved(
        &mut self,
        asked: &Path,
        revision: u64,
        result: Result<sue_wm::shared::Written, String>,
    ) {
        let written = match result {
            Ok(written) => written,
            Err(error) => {
                self.save_failed(asked, &error);
                return;
            }
        };
        // In a shared folder it may have gone beside the page.
        let path = written.path.as_path();
        self.project_stamp = written.stamp;
        self.project = Some(path.to_path_buf());
        self.saved_at = Some(revision);
        self.project_save_event(save::Event::Finished(Some(path)));
        // Saved: nothing is kept for it any more, unless it changed while
        // the save ran.
        if self.engine.world.arena.revision() == revision {
            self.release_kept();
            self.autosave_seen = revision;
            self.next_autosave = None;
        }
        let page = self.shell.page().cloned();
        self.remember(path, true, page);
        match &written.beside {
            Some(theirs) => self.tell_beside(asked, path, theirs),
            None => self.shell.notify_saved(path, "project"),
        }
    }

    /// Replaces the open document with the project in `bytes`.
    ///
    /// # Errors
    /// Why the project could not be read; nothing changes then.
    pub fn open_project(&mut self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        // All project loading routes converge here, including file-picker
        // replies and files recognized by their contents on drop. A private
        // agent process cannot recover a replaced project after it exits.
        if sue_platform::is_agent_session()
            && (self.project.is_some()
                || self.applets.iter().any(|(_, app)| {
                    app.focus().is_some() || !app.unsaved(&self.engine.world.arena).is_empty()
                }))
        {
            return Err(tr!("project-open-unsaved"));
        }
        let mut file = SueFile::from_bytes(bytes).map_err(|error| error.to_string())?;
        if sue_wm::shared::SharedFolder::of(path).is_some() {
            // What this one is made from, also for a file put there by hand.
            sue_wm::shared::Saved::of_opened(&file, bytes).put(&mut file);
        } else {
            // A copy taken out of a shared folder is a file like any other.
            sue_wm::shared::Saved::take_out(&mut file);
        }
        self.load_project(path, file, Stamp::opened(path, bytes), true)
    }

    /// Replaces the open document with `file`, whose place is `path`; what
    /// is there now is `stamp`, which `file` equals when it is `saved`.
    fn load_project(
        &mut self,
        path: &Path,
        file: SueFile,
        stamp: Option<Stamp>,
        saved: bool,
    ) -> Result<(), String> {
        // A drop can arrive during an edit, even on top of a preview.
        if self.applets.holds_preview() {
            return Err(tr!("project-open-preview"));
        }
        self.settle_applets();
        let replaced = self.set_aside();
        // No recovery folder, autosave disabled, or the last write failed.
        // Keep the live project and its history until the user can save it.
        let arena = &self.engine.world.arena;
        if !replaced
            && self.saved_at != Some(arena.revision())
            && (self.project.is_some()
                || self
                    .applets
                    .iter()
                    .any(|(_, applet)| !applet.unsaved(arena).is_empty()))
        {
            return Err(tr!("project-open-unsaved"));
        }
        self.typing.flush(&mut self.engine.history);
        self.transport
            .set_playing(false, self.engine.audio.as_deref_mut());
        self.engine
            .world
            .load_file(&file, &sue_model::registry())
            .map_err(|error| error.to_string())?;
        // Old steps name entities that are gone.
        self.engine.forget_histories();
        self.typing = Typing::default();
        self.project = Some(path.to_path_buf());
        self.project_stamp = stamp;
        for (_, applet) in self.applets.iter_mut() {
            applet.project_replaced(&self.engine.world.arena, saved.then_some(path));
        }
        self.project_file = Arc::new(file);
        self.together.reopened();
        self.shell.close_shared();
        self.saved_at = saved.then(|| self.engine.world.arena.revision());
        self.kept_at = None;
        self.kept = None;
        self.autosave_seen = self.engine.world.arena.revision();
        // Opening shows the file itself; only what happened behind it
        // (the work before it was kept) is worth a notice.
        if replaced {
            self.shell.notify(
                tr!(
                    "opened-2",
                    value = file_name(path),
                    value2 = replaced_work()
                ),
                false,
            );
        }
        Ok(())
    }

    /// Reads a file into the arena and opens it in the first studio or tool
    /// that works on it. A `.sue` project replaces the document. A file an
    /// applet takes itself (a Word document or a text file, for Sue Writer)
    /// goes to that applet instead.
    ///
    /// Asks first when somebody else has the file open in a shared folder.
    pub fn open_path(&mut self, path: &Path, textures: &mut dyn TextureUpload, now: Instant) {
        if !self.shared_question(path, now) {
            self.open_file(path, textures, now);
        }
    }

    fn open_file(&mut self, path: &Path, textures: &mut dyn TextureUpload, now: Instant) {
        if self.interactive
            && let Some(answer) = sue_platform::fs::refresh_project(path)
        {
            self.answered(FilePick::open(None, "open", &tr!("open-file")), answer);
            self.next_pick_poll = Some(now + PICK_POLL);
            return;
        }
        let taker = self
            .applets
            .iter()
            .find(|(_, applet)| applet.opens_file(path))
            .map(|(manifest, _)| manifest.id.clone());
        if let Some(to) = taker {
            self.remember(path, false, Some(to.clone()));
            self.request(
                ShellRequest::SendFile {
                    to,
                    purpose: "import".to_owned(),
                    path: path.to_path_buf(),
                },
                textures,
                now,
            );
            return;
        }
        let name = file_name(path);
        let limit_mib = MAX_INGEST_MIB;
        let limit = limit_mib * 1024 * 1024;
        let bytes = match sue_platform::fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => Err(tr!("it-is-a-folder")),
            Ok(metadata) if metadata.len() > limit => Err(tr!(
                "over-mib-limit-io-max-ingest",
                value = human_bytes(metadata.len()),
                limit_mib = limit_mib
            )),
            Ok(_) => sue_platform::fs::read(path).map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(reason) => {
                self.shell
                    .notify(tr!("cannot-open", name = name, reason = reason), true);
                return;
            }
        };
        if SueFile::sniff(&bytes) {
            match self.open_project(path, &bytes) {
                Ok(()) => {
                    // Back in the studio it was saved from, if it takes
                    // what the project holds.
                    let prefer = self
                        .work
                        .recent()
                        .find(|file| file.path == path)
                        .and_then(|file| file.page.clone());
                    let page = self.open_first_page(prefer.as_ref(), textures, now);
                    self.remember(path, false, page);
                }
                Err(reason) => self
                    .shell
                    .notify(tr!("cannot-open", name = name, reason = reason), true),
            }
            self.serve_requests(textures, now);
            return;
        }
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sue"))
        {
            self.shell.notify(
                tr!(
                    "cannot-open",
                    name = name,
                    reason = tr!("invalid-native-project")
                ),
                true,
            );
            return;
        }
        let ingested = match ingest_bytes(
            &mut self.engine.world.arena,
            &name,
            bytes,
            &NativeJxlPipeline,
            IngestOptions {
                byte_map_width: BYTE_MAP_WIDTH,
                clock: sue_platform::time::since_start,
            },
        ) {
            Ok(ingested) => ingested,
            Err(error) => {
                self.shell
                    .notify(tr!("cannot-open", name = name, reason = error), true);
                return;
            }
        };
        let Ok(entity) = self.engine.world.arena.get_mut(ingested.handle) else {
            return;
        };
        entity.set_meta(meta::SOURCE, path.display().to_string());
        let id = entity.id();
        let page = self
            .engine
            .world
            .arena
            .get(ingested.handle)
            .ok()
            .and_then(|entity| self.applets.page_for(entity));
        let Some(applet) = page else {
            // Nothing shows it: it does not stay in the project unseen.
            let _ = self.engine.world.arena.despawn(ingested.handle);
            self.shell
                .notify(tr!("no-studio-tool-opens-yet", name = name), true);
            return;
        };
        if let Some(note) = ingested.note {
            self.shell.notify(format!("{name}: {note}"), false);
        }
        self.remember(path, false, Some(applet.clone()));
        self.request(ShellRequest::OpenIn { entity: id, applet }, textures, now);
    }

    /// Opens (or reopens) the audio output with the riced device and format.
    fn open_audio(&mut self) {
        if !self.interactive {
            self.engine.audio_error = Some(tr!("there-no-audio-device-mode"));
            self.rebuild_catalog();
            return;
        }
        let config = self.engine.audio_config();
        self.engine.audio = None;
        match AudioOutput::open(&config) {
            Ok(output) => {
                let mut sink: Box<dyn AudioSink> = Box::new(output);
                sink.set_volume(
                    self.engine
                        .world
                        .rice
                        .get_f64("audio.volume")
                        .unwrap_or(0.8) as f32,
                );
                self.engine.audio = Some(sink);
                self.engine.audio_error = None;
                // The queue of the old stream is gone: start the clip again.
                let position = self.transport.position();
                self.transport
                    .seek(position, self.engine.audio.as_deref_mut());
                let playing = self.transport.is_playing();
                self.transport
                    .set_playing(playing, self.engine.audio.as_deref_mut());
            }
            Err(error) => {
                self.shell.notify(tr!("audio", error = error), true);
                self.engine.audio_error = Some(error.to_string());
            }
        }
        self.audio_config = Some(config);
        self.rebuild_catalog();
    }

    /// Re-reads the rice file and applies what differs as one undoable step.
    fn reload_rice(&mut self) {
        let path = self.engine.rice_path();
        let text = match sue_platform::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                self.shell.notify(
                    tr!("cannot-read", path = path.display(), error = error),
                    true,
                );
                return;
            }
        };
        let disk = match RiceSchema::parse(&text) {
            Ok(disk) => disk,
            Err(error) => {
                self.shell
                    .notify(tr!("rice-file-has-error", error = error), true);
                return;
            }
        };
        let changes: Vec<(String, sue_rice::RiceValue)> = disk
            .entries()
            .iter()
            .filter_map(|entry| {
                let mut value = entry.parameter().value();
                // Reload reads the file's choices without registering the
                // live ones. Resolve a saved "auto" as at startup before
                // validating the whole batch of edits.
                if entry.path() == sue_wm::scale::UI_SCALE_KEY
                    && let sue_rice::RiceValue::Text(scale) = &mut value
                {
                    *scale = sue_wm::scale::UiScale::parse(scale).as_rice();
                }
                let current = self.engine.world.rice.get(entry.path())?;
                (current != value).then(|| (entry.path().to_owned(), value))
            })
            .collect();
        if changes.is_empty() {
            self.shell
                .notify(tr!("rice-file-matches-what-sue-shows"), false);
            return;
        }
        let count = changes.len();
        let txn = SetRiceValues::new(tr!("reload-default-suerice"), changes);
        self.typing.flush(&mut self.engine.history);
        // Settings are Sue's: they go to Sue's own history.
        let world = &mut self.engine.world;
        let sue = if self.engine.history_key == crate::engine::HistoryKey::Sue {
            &mut self.engine.history
        } else {
            self.engine
                .parked
                .entry(crate::engine::HistoryKey::Sue)
                .or_default()
        };
        match sue.apply(world, RiceEdit(txn)) {
            Ok(_) => self
                .shell
                .notify(tr!("reloaded-values-from-disk", count = count), false),
            Err(error) => self.shell.notify(tr!("reload-failed", error = error), true),
        }
        self.refresh_rice();
    }

    fn export_rice(&mut self) {
        // The system's dialog asks where; `picked` writes it.
        let start = self.engine.paths.home_dir.clone();
        self.engine.requests.push(ShellRequest::PickFile(
            FilePick::save(None, "export-rice", &tr!("export-rice"), "my.suerice")
                .extensions(&["suerice"])
                .starting_in(Some(start)),
        ));
    }

    /// Runs `work` with an applet context, as an applet would (snapshots,
    /// scripted runs and tests), then serves what it asked for.
    pub fn with_context<R>(
        &mut self,
        textures: &mut dyn TextureUpload,
        now: Instant,
        work: impl FnOnce(&mut sue_wm::AppletContext<'_>) -> R,
    ) -> R {
        let result = {
            let mut io = shell_io!(self, textures);
            self.shell.with_context(&mut io, now, work)
        };
        self.serve_requests(textures, now);
        result
    }

    /// Runs `work` with the shell and everything a frame touches (tests),
    /// then serves what it asked for.
    #[cfg(test)]
    pub fn with_shell<R>(
        &mut self,
        textures: &mut dyn TextureUpload,
        now: Instant,
        work: impl FnOnce(&mut Shell, &mut ShellIo<'_>, Instant) -> R,
    ) -> R {
        let result = {
            let mut io = shell_io!(self, textures);
            work(&mut self.shell, &mut io, now)
        };
        self.serve_requests(textures, now);
        result
    }

    /// Runs a shell request as if an applet had asked (snapshots, scripted
    /// runs and tests).
    pub fn request(
        &mut self,
        request: ShellRequest,
        textures: &mut dyn TextureUpload,
        now: Instant,
    ) {
        self.engine.requests.push(request);
        self.serve_requests(textures, now);
        self.next_tick = Some(self.next_tick.map_or(now, |due| due.min(now)));
    }
}

#[cfg(test)]
pub(crate) mod tests;
