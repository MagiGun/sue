//! The render queue: exports of the animation that wait their turn and
//! are made one after another in the background, File, Export Animation,
//! Render Queue.
//!
//! - **A folder for each job.** Add to Queue writes the pictures as they
//!   are now into the job's own folder (`queue` in Sue's work folder)
//!   beside a note of what to make, so drawing goes on and the job is
//!   still there after Sue was closed or crashed. The folder goes when
//!   the job is done or removed.
//! - **Finished frames stay.** Where every frame of the format stands on
//!   its own ([`Export::keeps_frames`]) each is kept as soon as it is
//!   made. A job that was stopped goes on after the last whole one.
//! - **Nothing is overwritten by surprise.** The file picked is
//!   remembered by its content. One that changed or came since is left
//!   alone and the job says so.
//!
//! Only desktops have it: a browser and a phone hand Sue one file at a
//! time and stop it in the background.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sue_core::pixels::PixelOptions;
use sue_core::{Arena, JobError, JobHandle, JobPool, SueFile};
use sue_platform::fs;
use sue_platform::fs::project::{Destination, Stamp};
use sue_wm::icons::Icon;
use sue_wm::ui::{self as wm_ui, Dialog, DialogHost, ProgressBar, RowAction, Space, TextRole};
use sue_wm::{AppletContext, Theme, TransferKind};

use super::SuePaint;
use super::exports::{Done, Steps, before_beginning};
use crate::panels::timeline::{Export, Store};

#[cfg(test)]
mod tests;

/// Whether this system has the queue.
#[must_use]
pub(crate) fn offered() -> bool {
    !crate::panels::timeline::archive_required()
}

/// What a job makes, and how the place it goes to looked when it was
/// added.
#[derive(Clone, Debug)]
struct Order {
    export: Export,
    was: Option<Stamp>,
}

impl Order {
    fn read(dir: &Path) -> Option<Self> {
        let text = fs::read_to_string(dir.join("job.txt")).ok()?;
        let (was, export) = text.strip_prefix("was=")?.split_once('\n')?;
        let was = match was {
            "" => None,
            was => Some(Stamp::from_note(was)?),
        };
        let export = Export::from_text(export)?;
        Some(Self { export, was })
    }

    /// Written after everything else, so a job with a note is whole.
    fn write(&self, dir: &Path) -> Result<(), String> {
        let was = self.was.map(Stamp::note).unwrap_or_default();
        let export = self.export.to_text().ok_or_else(|| tr!("queue-path"))?;
        fs::write_atomic(
            &dir.join("job.txt"),
            format!("was={was}\n{export}").as_bytes(),
        )
        .map_err(|error| error.to_string())
    }
}

#[derive(Debug)]
enum State {
    /// The pictures are being written into its folder.
    Saving(JobHandle<Order>),
    Waiting(Order),
    Running(Order, JobHandle<Done>),
    Failed(Order, String),
    Done,
}

/// One export in the queue.
#[derive(Debug)]
struct Job {
    dir: PathBuf,
    /// The file it makes, a sequence's first.
    path: PathBuf,
    format: String,
    state: State,
    /// Removed while it worked: it goes as soon as the work stops.
    gone: bool,
    /// Tells another running Sue that this job has an owner.
    lock: Option<File>,
}

impl Job {
    /// Takes the folder `dir`, unless another Sue has it.
    fn lock(dir: &Path) -> Option<File> {
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("lock"))
            .ok()?;
        match file.try_lock() {
            Err(TryLockError::WouldBlock) => None,
            // A disk without locks is only ever used by one Sue.
            Ok(()) | Err(TryLockError::Error(_)) => Some(file),
        }
    }

    /// A job an earlier run of Sue left in `dir`.
    fn adopt(dir: PathBuf) -> Option<Self> {
        let mut lock = Some(Self::lock(&dir)?);
        let Some(order) = Order::read(&dir) else {
            // Sue stopped before it was whole.
            lock.take();
            let _ = fs::remove_dir_all(&dir);
            return None;
        };
        let state = match fs::read_to_string(dir.join("failed")) {
            Ok(why) => State::Failed(order, why),
            // A job that takes Sue down each time must not do so at every
            // start.
            Err(_) if fs::metadata(dir.join("tries")).is_ok_and(|tries| tries.len() > 1) => {
                State::Failed(order, tr!("queue-crashed"))
            }
            Err(_) => State::Waiting(order),
        };
        let (State::Waiting(order) | State::Failed(order, _)) = &state else {
            return None;
        };
        Some(Self {
            path: order.export.target.clone(),
            format: order.export.format(),
            dir,
            state,
            gone: false,
            lock,
        })
    }

    fn working(&self) -> bool {
        matches!(self.state, State::Saving(_) | State::Running(..))
    }

    fn name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// Takes away its folder. The note goes first: without it no other
    /// Sue takes the job for one of its own.
    fn clear(&mut self) {
        let _ = fs::remove_file(self.dir.join("job.txt"));
        self.lock = None;
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Makes the job in `dir`, from the pictures kept there.
fn render(dir: &Path, order: &Order, first: &Path, steps: Steps<'_>) -> Result<Done, String> {
    before_beginning(first, steps);
    steps.go_on()?;
    let read = |error: &dyn std::fmt::Display| tr!("queue-unreadable", error = error);
    let arena = fs::read(dir.join("picture.sue"))
        .map_err(|error| read(&error))
        .and_then(|bytes| SueFile::from_bytes(&bytes).map_err(|error| read(&error)))?
        .arena(&sue_model::registry())
        .map_err(|error| read(&error))?;
    let export = &order.export;
    let frames = export
        .frames(arena)
        .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
    // Another version of Sue may draw a frame differently.
    let frames_file = dir.join(concat!("frames-", env!("CARGO_PKG_VERSION")));
    let mut store = match export.keeps_frames() {
        true => Some(Store::open(&frames_file).map_err(|error| error.to_string())?),
        false => None,
    };
    export.write(&frames, store.as_mut(), steps)
}

/// The exports in the queue.
#[derive(Debug, Default)]
pub(crate) struct Queue {
    jobs: Vec<Job>,
    /// One worker writes new jobs down while the other renders.
    pool: Option<JobPool>,
    /// Stop was pressed. Kept over a restart.
    stopped: bool,
    /// The jobs an earlier run left were taken in.
    read: bool,
    added: usize,
    /// Its window shows.
    pub(crate) open: bool,
}

impl Drop for Queue {
    /// The worker is waited for: a render stops here and goes on the next
    /// time Sue runs, a job still being written down is finished.
    fn drop(&mut self) {
        self.interrupt();
    }
}

impl Queue {
    fn interrupt(&self) {
        for job in &self.jobs {
            if let State::Running(_, handle) = &job.state {
                handle.cancel();
            }
        }
    }

    fn busy(&self) -> bool {
        self.jobs.iter().any(Job::working)
            || !self.stopped
                && self
                    .jobs
                    .iter()
                    .any(|job| matches!(job.state, State::Waiting(_)))
    }

    fn set_stopped(&mut self, root: &Path, stopped: bool) {
        self.stopped = stopped;
        let mark = root.join("stopped");
        if stopped {
            let _ = fs::write(mark, b"");
            self.interrupt();
        } else {
            let _ = fs::remove_file(mark);
        }
    }

    /// Takes in the jobs an earlier run of Sue left, the oldest first.
    fn take_in(&mut self, root: &Path) {
        self.read = true;
        self.stopped = fs::exists(root.join("stopped"));
        let mut dirs: Vec<PathBuf> = fs::list_dir(root, false)
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| entry.is_dir)
            .map(|entry| entry.path)
            .collect();
        dirs.sort();
        self.jobs.extend(dirs.into_iter().filter_map(Job::adopt));
    }

    /// Adds `export` with the pictures of `arena`. With `alone` its folder
    /// gets only the page it is made of, so an episode is not written
    /// down once for each of its cuts.
    fn add(
        &mut self,
        root: &Path,
        arena: impl Into<Arc<Arena>>,
        export: Export,
        first: &Path,
        alone: bool,
    ) -> Result<(), String> {
        let arena = arena.into();
        let place = Destination::capture(&export.target).map_err(|error| error.to_string())?;
        let now = sue_platform::time::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        self.added += 1;
        let dir = root.join(format!("{now:015}-{}-{}", std::process::id(), self.added));
        fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        // A queue that was stopped and has run empty starts again.
        if !self
            .jobs
            .iter()
            .any(|job| matches!(job.state, State::Waiting(_)))
        {
            self.set_stopped(root, false);
        }
        self.open |= !self.busy();
        let (path, format) = (first.to_path_buf(), export.format());
        let lock = Job::lock(&dir);
        let into = dir.clone();
        let pool = self.pool.get_or_insert_with(|| JobPool::new(2));
        let saving = pool.spawn("queue", move |_| {
            let was = place
                .fingerprint(&export.target, || Ok(()))
                .map_err(|error| error.to_string())?;
            let mut file = SueFile::default();
            let page = alone.then(|| crate::cuts::alone(&arena, export.picture));
            let kept = page.as_ref().unwrap_or(&arena);
            file.set_arena_with(kept, &|_| true, &PixelOptions::AUTOSAVE);
            fs::write_atomic_with(&into.join("picture.sue"), |mut out| file.write_to(&mut out))
                .map_err(|error| error.to_string())?;
            let order = Order { export, was };
            order.write(&into)?;
            Ok(order)
        });
        self.jobs.push(Job {
            dir,
            path,
            format,
            state: State::Saving(saving),
            gone: false,
            lock,
        });
        Ok(())
    }

    /// Takes in what ended and starts the next job. `tell` hears how each
    /// one went.
    fn poll(&mut self, mut tell: impl FnMut(&Job, Result<Done, String>)) {
        for job in &mut self.jobs {
            let state = match &mut job.state {
                State::Saving(handle) => match handle.try_take() {
                    Some(Ok(order)) => State::Waiting(order),
                    Some(Err(error)) => {
                        // It was never whole, so there is nothing to retry.
                        job.gone = true;
                        tell(job, Err(why(error)));
                        State::Done
                    }
                    None => continue,
                },
                State::Running(order, handle) => match handle.try_take() {
                    Some(ended) => {
                        let _ = fs::remove_file(job.dir.join("tries"));
                        let order = order.clone();
                        match ended {
                            Ok(done) => {
                                tell(job, Ok(done));
                                job.clear();
                                State::Done
                            }
                            Err(JobError::Cancelled | JobError::Dropped) => State::Waiting(order),
                            Err(error) => {
                                let why = why(error);
                                let _ = fs::write(job.dir.join("failed"), &why);
                                tell(job, Err(why.clone()));
                                State::Failed(order, why)
                            }
                        }
                    }
                    None => continue,
                },
                _ => continue,
            };
            job.state = state;
        }
        self.jobs.retain_mut(|job| {
            let gone = job.gone && !job.working();
            if gone {
                job.clear();
            }
            !gone
        });
        self.start_next();
    }

    fn start_next(&mut self) {
        let running = |job: &Job| matches!(job.state, State::Running(..));
        if self.stopped || self.jobs.iter().any(running) {
            return;
        }
        // In the order they were added: one that is still being written
        // down is waited for.
        let next =
            |job: &&mut Job| !job.gone && matches!(job.state, State::Saving(_) | State::Waiting(_));
        let Some(job) = self.jobs.iter_mut().find(next) else {
            return;
        };
        let State::Waiting(order) = &job.state else {
            return;
        };
        let order = order.clone();
        let _ = fs::append(job.dir.join("tries"), b"+");
        let pool = self.pool.get_or_insert_with(|| JobPool::new(2));
        let (dir, first, work) = (job.dir.clone(), job.path.clone(), order.clone());
        let handle = pool.spawn("render", move |running| {
            render(&dir, &work, &first, Steps::queued(running, work.was))
        });
        job.state = State::Running(order, handle);
    }

    fn retry(&mut self, index: usize) {
        if let Some(job) = self.jobs.get_mut(index)
            && let State::Failed(order, _) = &job.state
        {
            for file in ["failed", "tries"] {
                let _ = fs::remove_file(job.dir.join(file));
            }
            job.state = State::Waiting(order.clone());
        }
    }

    fn remove(&mut self, index: usize) {
        if let Some(job) = self.jobs.get_mut(index) {
            job.gone = true;
            if let State::Running(_, handle) = &job.state {
                handle.cancel();
            }
        }
    }
}

/// Why a job ended, without the "failed" before it.
fn why(error: JobError) -> String {
    match error {
        JobError::Failed(why) => why,
        error => error.to_string(),
    }
}

/// Where the jobs are kept. None when Sue has no folder of its own.
fn root(cx: &AppletContext<'_>) -> Option<PathBuf> {
    cx.work
        .dir()
        .filter(|_| offered())
        .map(|dir| dir.join("queue"))
}

impl SuePaint {
    /// Puts `export` in the queue with the pictures as they are now.
    /// `first` is the first file it makes.
    pub(crate) fn add_to_queue(
        &mut self,
        cx: &mut AppletContext<'_>,
        export: Export,
        first: &Path,
    ) {
        let Some(root) = root(cx) else {
            cx.fail(tr!("queue-no-folder"));
            return;
        };
        if let Some(dir) = first.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        let arena = cx.world.arena.clone();
        if let Err(error) = self.queue.add(&root, arena, export, first, false) {
            cx.fail(super::exports::cannot(&error));
        }
    }

    /// Puts the export of one of several cuts in the queue, with nothing
    /// but that cut of `arena`, or that of one movie of them all. `false`
    /// when it could not.
    pub(crate) fn add_cut_to_queue(
        &mut self,
        cx: &mut AppletContext<'_>,
        arena: &Arc<Arena>,
        export: Export,
        first: &Path,
    ) -> bool {
        let Some(root) = root(cx) else {
            cx.fail(tr!("queue-no-folder"));
            return false;
        };
        let alone = export.after.is_empty();
        let added = self
            .queue
            .add(&root, Arc::clone(arena), export, first, alone);
        if let Err(error) = &added {
            cx.fail(super::exports::cannot(error));
        }
        added.is_ok()
    }

    /// Goes on with the queue. Returns whether it has work to do.
    pub(crate) fn poll_queue(&mut self, cx: &mut AppletContext<'_>) -> bool {
        let Some(root) = root(cx) else {
            return false;
        };
        if !self.queue.read {
            self.queue.take_in(&root);
        }
        self.queue.poll(|job, how| {
            let (name, path) = (job.name(), Some(job.path.clone()));
            match how {
                Ok(_) => {
                    cx.transfers.done(TransferKind::Export, &name, path);
                }
                Err(why) => {
                    cx.transfers.failed(TransferKind::Export, &name, path, &why);
                    cx.fail(tr!("queue-failed", name = name, error = why));
                }
            }
        });
        self.queue.busy()
    }

    /// The Render Queue window, while it is open.
    pub(super) fn queue_ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if !self.queue.open {
            return;
        }
        let title = tr!("render-queue");
        let shown = Dialog::new("sue-render-queue", &title, theme)
            .host(DialogHost::Window)
            .modeless()
            .resizable()
            .width(theme.space(Space::P48) * 10.0)
            .show(ctx, |ui| queue_body(ui, theme, &self.queue));
        self.queue.open = shown.answer.is_none();
        match shown.inner {
            Some(asked @ (Asked::Start | Asked::Stop)) => {
                if let Some(root) = root(cx) {
                    self.queue.set_stopped(&root, matches!(asked, Asked::Stop));
                }
            }
            Some(Asked::Retry(index)) => self.queue.retry(index),
            Some(Asked::Remove(index)) => self.queue.remove(index),
            Some(Asked::Show(path)) => super::files::reveal_file(cx, &path),
            None => {}
        }
        if self.queue.jobs.iter().any(Job::working) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

/// What was pressed in the window.
enum Asked {
    Start,
    Stop,
    Retry(usize),
    Remove(usize),
    /// Show this file in its folder.
    Show(PathBuf),
}

fn queue_body(ui: &mut egui::Ui, theme: &Theme, queue: &Queue) -> Option<Asked> {
    let mut asked = None;
    if queue.jobs.is_empty() {
        let tall = theme.space(Space::P48) * 3.0;
        let room = egui::vec2(ui.available_width(), tall);
        ui.allocate_ui(room, |ui| {
            wm_ui::empty_state("sue-queue-empty", &tr!("queue-empty"))
                .icon(Icon::Film)
                .detail(&tr!("queue-empty-detail"))
                .show(ui, theme);
        });
        return None;
    }
    ui.horizontal(|ui| {
        let left = |job: &Job| !matches!(job.state, State::Done | State::Failed(..));
        let left = queue.jobs.iter().any(left);
        let start = wm_ui::button("sue-queue-start", &tr!("queue-start"))
            .icon(Icon::Play)
            .enabled(left && queue.stopped)
            .show(ui, theme);
        if start.clicked() {
            asked = Some(Asked::Start);
        }
        let stop = wm_ui::button("sue-queue-stop", &tr!("queue-stop"))
            .icon(Icon::Stop)
            .enabled(left && !queue.stopped)
            .show(ui, theme);
        if stop.clicked() {
            asked = Some(Asked::Stop);
        }
    });
    ui.add_space(theme.space(Space::P8));
    let (retry, remove) = (tr!("queue-retry"), tr!("queue-remove"));
    let actions = [
        RowAction::new(Icon::Redo, &retry),
        RowAction::new(Icon::Close, &remove),
    ];
    wm_ui::group(ui, theme, |ui| {
        for (index, job) in queue.jobs.iter().enumerate().filter(|(_, job)| !job.gone) {
            let failed = matches!(job.state, State::Failed(..));
            let (icon, note) = match &job.state {
                State::Saving(_) => (Icon::Film, tr!("queue-saving")),
                State::Waiting(_) => (Icon::Film, tr!("queue-waiting")),
                State::Running(_, handle) => (
                    Icon::Film,
                    tr!(
                        "queue-percent",
                        percent = (handle.progress() * 100.0) as u32
                    ),
                ),
                State::Failed(..) => (Icon::Error, tr!("queue-not-made")),
                State::Done => (Icon::Check, tr!("queue-done")),
            };
            let name = job.name();
            let row = wm_ui::list_row(("sue-queue-job", &job.dir), &name)
                .icon(icon)
                .detail(&job.format)
                .note(&note)
                .actions(if failed { &actions } else { &actions[1..] })
                .show(ui, theme);
            match row.action {
                Some(0) if failed => asked = Some(Asked::Retry(index)),
                Some(_) => asked = Some(Asked::Remove(index)),
                None if matches!(job.state, State::Done) && row.response.clicked() => {
                    asked = Some(Asked::Show(job.path.clone()));
                }
                None => {}
            }
            match &job.state {
                State::Running(_, handle) => {
                    ProgressBar::new(handle.progress())
                        .label(&name)
                        .show(ui, theme);
                }
                State::Failed(_, why) => {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(why)
                                .font(theme.text_font(TextRole::Caption))
                                .color(theme.text_muted()),
                        )
                        .wrap(),
                    );
                    ui.add_space(theme.space(Space::P4));
                }
                _ => {}
            }
        }
    });
    asked
}
