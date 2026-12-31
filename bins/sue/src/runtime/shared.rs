//! Working in a shared folder ([`sue_wm::shared`]): says who this Sue is
//! while a page of one is open, takes a look at the folder once a minute
//! on a job, and tells what others did. The folder may be a slow drive or
//! one that is gone, so nothing here waits for it on the interface thread,
//! except opening a page, which reads the page there too.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sue_core::{Arena, EntityId, JobContext, JobHandle, JobPool, SueFile, pixels::PixelOptions};
use sue_paint::story;
use sue_platform::TextureUpload;
use sue_platform::time::Instant;
use sue_wm::shared::{
    BEAT, Claim, Earlier, Me, PageSeen, Pages, Round, Saved, Session, SharedAsk, SharedFolder,
    Version, Watch,
};
use sue_wm::{FilePick, ShellRequest, TransferKind, unix_now};

use super::{Running, Runtime, save};

/// The pick that chooses a folder.
pub(super) const PICK: &str = "shared-folder";

/// How soon after opening a page the folder is looked at again: somebody
/// may have opened it in the same moment.
const SOON: Duration = Duration::from_secs(10);
/// How often a running look is asked whether it is done.
const POLL: Duration = Duration::from_millis(100);

/// What a job found.
enum Found {
    /// A round of this folder.
    Round(PathBuf, Watch, Result<Round, String>),
    /// The earlier versions of this page.
    Earlier(PathBuf, Result<Vec<Earlier>, String>),
    /// The shared folder a file of late lies in, for the window.
    Last(Option<PathBuf>),
    /// Nothing to tell.
    Done,
}

/// The page of a shared folder that is open here.
struct Place {
    folder: SharedFolder,
    page: PathBuf,
    claim: Claim,
}

/// What this Sue keeps while it works with others.
pub(super) struct Together {
    /// The project [`Self::place`] was worked out for; nothing: work it
    /// out again.
    seen: Option<Option<PathBuf>>,
    place: Option<Place>,
    /// The opening its saves are counted in.
    session: Session,
    /// The folder last looked at and what was seen there; a running round
    /// has it.
    watch: Option<(PathBuf, Watch)>,
    looking: bool,
    /// Every page of the folder at [`Self::place`], as last seen; nothing
    /// until all were looked at once.
    pages: Option<Vec<PageSeen>>,
    /// The last look was at all of them, whatever came of it.
    whole: bool,
    pool: Option<JobPool>,
    jobs: Vec<JobHandle<Found>>,
    /// The open project being put into a folder.
    putting: Option<(Running<Result<(), String>>, PathBuf)>,
    /// When to look again.
    next: Option<Instant>,
    poll: Option<Instant>,
    /// Whom and what the person was told of already.
    pub told: HashSet<String>,
    /// How wrong this computer's clock is, in seconds (tests).
    #[cfg(test)]
    pub clock_off: i64,
}

impl Together {
    pub fn new() -> Self {
        Self {
            seen: None,
            place: None,
            session: Session::begin(),
            watch: None,
            looking: false,
            pages: None,
            whole: false,
            pool: None,
            jobs: Vec::new(),
            putting: None,
            next: None,
            poll: None,
            told: HashSet::new(),
            #[cfg(test)]
            clock_off: 0,
        }
    }

    /// When the timer has something to do here next, while `project` is
    /// open.
    pub fn wake(&self, project: Option<&Path>, now: Instant) -> Option<Instant> {
        if self.seen.as_ref().map(Option::as_deref) != Some(project) {
            return Some(now);
        }
        let next = self.next.filter(|_| !self.looking);
        [next, self.poll].into_iter().flatten().min()
    }

    /// `true` while a job runs.
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty() || self.putting.is_some()
    }

    /// Another file is open now, also one with the same name.
    pub fn reopened(&mut self) {
        self.seen = None;
    }

    fn clock(&self) -> u64 {
        #[cfg(test)]
        return unix_now().saturating_add_signed(self.clock_off);
        #[cfg(not(test))]
        unix_now()
    }

    fn run(&mut self, now: Instant, work: impl FnOnce() -> Found + Send + 'static) {
        let pool = self.pool.get_or_insert_with(|| JobPool::new(1));
        self.jobs
            .push(pool.spawn("shared folder", move |_| Ok(work())));
        self.poll = Some(now + POLL);
    }
}

fn why<T>(result: std::io::Result<T>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

impl Runtime {
    fn me(&self) -> Me {
        Me {
            person: sue_wm::person(&self.engine.world.rice),
            computer: sue_platform::computer_name().unwrap_or_default(),
            clock: self.together.clock(),
        }
    }

    /// Who saves, and which save it is. Every save gets one; only those
    /// into a shared folder use it.
    pub(super) fn next_version(&mut self) -> (Me, Version) {
        (self.me(), self.together.session.next_version())
    }

    /// Keeps up with the project that is open: a page of a shared folder is
    /// said to be open while it is, and let go when another one is.
    pub(super) fn follow_shared(&mut self, now: Instant) {
        if self.together.seen.as_ref() == Some(&self.project) {
            return;
        }
        self.together.seen = Some(self.project.clone());
        let before = self.together.place.as_ref();
        let before = before.map(|place| place.folder.root().to_path_buf());
        self.leave_shared(now);
        self.together.session = Session::begin();
        self.together.told.clear();
        let place = self
            .project
            .as_ref()
            .and_then(|page| Some((SharedFolder::of(page)?, page.clone())));
        // From one page to the next the folder stays the same.
        if place.as_ref().map(|(folder, _)| folder.root()) != before.as_deref() {
            self.together.pages = None;
        }
        self.together.whole = false;
        let Some((folder, page)) = place else {
            self.hand_shared();
            return;
        };
        let me = self.me();
        let name = page.file_name().unwrap_or_default().to_string_lossy();
        self.together.place = Some(Place {
            claim: Claim {
                session: self.together.session.id.clone(),
                person: me.person,
                computer: me.computer,
                page: name.into_owned(),
                opened: me.clock,
                beat: me.clock,
                count: 0,
            },
            folder,
            page,
        });
        self.together.next = Some(now);
        self.hand_shared();
    }

    /// Hands the studios the folder as it was last seen.
    fn hand_shared(&mut self) {
        let place = self.together.place.as_ref();
        let pages = place.zip(self.together.pages.as_ref());
        let pages = pages.map(|(place, pages)| Pages {
            open: place.page.clone(),
            all: pages.clone(),
        });
        for (_, app) in self.applets.iter_mut() {
            app.see_shared(pages.clone());
        }
    }

    /// Whether a studio shows the whole folder of the open page. While the
    /// window is at another folder, that one is looked at.
    fn shows_shared(&self) -> bool {
        self.together.place.as_ref().is_some_and(|place| {
            let shown = self.shell.shared_root();
            shown.is_none_or(|root| root == place.folder.root())
        }) && self.applets.iter().any(|(_, app)| app.shows_shared())
    }

    /// When the timer has something to do here next.
    pub(super) fn shared_wake(&self, now: Instant) -> Option<Instant> {
        let first = !self.together.looking && !self.together.whole && self.shows_shared();
        first
            .then_some(now)
            .or_else(|| self.together.wake(self.project.as_deref(), now))
    }

    /// Says that the page open here is open no more.
    fn leave_shared(&mut self, now: Instant) {
        if let Some(place) = self.together.place.take()
            && place.claim.count > 0
        {
            self.together.run(now, move || {
                place.folder.let_go(&place.claim.session);
                Found::Done
            });
        }
    }

    /// Quitting: lets go of the page and waits for it a moment.
    pub(super) fn end_shared(&mut self) {
        self.leave_shared(Instant::now());
        for _ in 0..100 {
            self.together.jobs.retain_mut(|job| !job.is_finished());
            if self.together.jobs.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // The drive does not answer: its worker is left to it.
        std::mem::forget(self.together.pool.take());
    }

    /// The part of the timer that is due here. Returns `true` when
    /// something shown changed.
    pub(super) fn shared_timer(&mut self, now: Instant) -> bool {
        self.follow_shared(now);
        let changed = self.take_shared(now) | self.take_put_in(now);
        let due = self.together.next.is_some_and(|due| due <= now)
            || !self.together.whole && self.shows_shared();
        if !self.together.looking && due {
            self.look_shared(now);
        }
        self.together.poll = self.together.busy().then(|| now + POLL);
        changed
    }

    /// Starts a look at the folder: all its pages while its window or a
    /// list of them is open, else the page that is open here.
    fn look_shared(&mut self, now: Instant) {
        // Sue START may show with the project still in hand; closed
        // canvases are nobody's any more.
        let drawing = self.applets.iter().any(|(_, app)| app.focus().is_some());
        let me = self.me();
        let mine = self.together.place.as_mut().map(|place| {
            place.claim.count = if drawing { place.claim.count + 1 } else { 0 };
            place.claim.beat = me.clock;
            (place.folder.clone(), place.claim.clone())
        });
        let shown = self.shell.shared_root().map(Path::to_path_buf);
        let all = shown.is_some() || self.shows_shared();
        let open = self.together.place.as_ref();
        let Some(root) = shown
            .clone()
            .or_else(|| Some(open?.folder.root().to_path_buf()))
        else {
            self.together.next = None;
            return;
        };
        let only = open.map(|place| place.page.clone()).filter(|_| !all);
        self.together.whole = all && open.is_some_and(|place| place.folder.root() == root);
        let mut watch = self
            .together
            .watch
            .take()
            .filter(|(of, _)| *of == root)
            .map(|(_, watch)| watch)
            .unwrap_or_default();
        self.together.looking = true;
        self.together.run(now, move || {
            match mine {
                // Unsaid, it only warns nobody; the round says why.
                Some((folder, claim)) if claim.count > 0 => drop(folder.claim(&claim)),
                Some((folder, claim)) => folder.let_go(&claim.session),
                None => {}
            }
            let found = SharedFolder::at(&root)
                .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
                .and_then(|folder| folder.round(&mut watch, &me, only.as_deref(), now));
            Found::Round(root, watch, why(found))
        });
    }

    /// Takes in what jobs found.
    fn take_shared(&mut self, now: Instant) -> bool {
        let mut done = Vec::new();
        self.together.jobs.retain_mut(|job| match job.try_take() {
            Some(found) => {
                done.push(found);
                false
            }
            None => true,
        });
        let changed = !done.is_empty();
        for found in done {
            match found {
                Ok(Found::Round(root, watch, round)) => {
                    self.together.looking = false;
                    self.together.watch = Some((root.clone(), watch));
                    let first = self
                        .together
                        .place
                        .as_ref()
                        .is_some_and(|place| place.claim.count == 1);
                    // The window may have been opened meanwhile.
                    if self.together.next.is_none_or(|due| due <= now) {
                        self.together.next = Some(now + if first { SOON } else { BEAT });
                    }
                    if let Ok(round) = &round {
                        self.tell_shared(round);
                        let place = self.together.place.as_ref();
                        let ours = place.is_some_and(|place| place.folder.root() == root);
                        if ours && self.together.whole {
                            self.together.pages = Some(round.pages.clone());
                            self.hand_shared();
                        }
                    }
                    self.shell
                        .show_shared(&root, round.map(|round| round.pages));
                }
                Ok(Found::Earlier(page, versions)) => self.shell.show_earlier(&page, versions),
                // The artist may have chosen one or closed the window.
                Ok(Found::Last(root)) => {
                    if root.is_some() && self.shell.shared_wants_folder() {
                        self.show_shared_window(root, now);
                    }
                }
                Ok(Found::Done) => {}
                // The look crashed: the next one starts afresh.
                Err(_) => {
                    self.together.looking = false;
                    self.together.next = Some(now + BEAT);
                }
            }
        }
        changed
    }

    /// Says `text`, with a way to the window of the folder.
    fn warn_shared(&mut self, text: String) {
        self.shell.warn_with(
            text,
            sue_lang::text("wm", "shared-folder-item"),
            ShellRequest::Shared(SharedAsk::Window),
        );
    }

    /// Tells what others did to the page open here, once each.
    fn tell_shared(&mut self, round: &Round) {
        for (person, file) in &round.beside {
            let text = tr!("shared-two-saves", name = person, file = file);
            self.warn_shared(text);
        }
        let Some(page) = self.together.place.as_ref().map(|place| place.page.clone()) else {
            return;
        };
        let Some(seen) = round.pages.iter().find(|seen| seen.page.path == page) else {
            return;
        };
        let PageSeen {
            page: at,
            look,
            open,
        } = seen;
        for claim in open {
            if self.together.told.insert(claim.session.clone()) {
                let text = tr!(
                    "shared-also-open",
                    name = claim.person,
                    computer = claim.computer,
                    page = at.name
                );
                self.warn_shared(text);
            }
        }
        // The project's file is lent to a save that runs.
        if self.saving.is_some() {
            return;
        }
        if let (Some(saved), Some(mine)) = (&look.saved, Saved::of(&self.project_file))
            && !mine.history.holds(&saved.version)
            && self.together.told.insert(saved.version.to_string())
        {
            self.shell.warn_with(
                tr!("shared-newer", name = saved.person, page = at.name),
                tr!("shared-open-newer"),
                ShellRequest::OpenFile(page),
            );
        }
    }

    /// Before the page at `path` is opened: asks when somebody else has it
    /// open. Returns `true` when it asked.
    pub(super) fn shared_question(&mut self, path: &Path, now: Instant) -> bool {
        if self.project.as_deref() == Some(path) {
            return false;
        }
        let Some(folder) = SharedFolder::of(path) else {
            return false;
        };
        let me = self.me();
        let others = match &mut self.together.watch {
            Some((root, watch)) if root == folder.root() => watch.others(&folder, path, &me, now),
            _ => Watch::default().others(&folder, path, &me, now),
        };
        let others = others.unwrap_or_default();
        self.shell.ask_open_shared(path, &others);
        !others.is_empty()
    }

    /// `true` when the open page of a shared folder is saved and nothing
    /// was drawn since: another save would only be one more version, or a
    /// copy beside a page that somebody went on with.
    pub(super) fn nothing_to_share(&mut self) -> bool {
        self.settle_applets();
        self.typing.flush(&mut self.engine.history);
        self.saved_at == Some(self.engine.world.arena.revision())
            && self.saving.is_none()
            && self.project.as_deref().is_some_and(|page| {
                SharedFolder::of(page).is_some() && sue_platform::fs::exists(page)
            })
    }

    /// Says that a save of `page` went into `copy`, as `theirs` had saved
    /// the page meanwhile.
    pub(super) fn tell_beside(&mut self, page: &Path, copy: &Path, theirs: &str) {
        let name = |path: &Path| {
            path.file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
        };
        let theirs = if theirs.is_empty() {
            sue_lang::text("wm", "person-unnamed")
        } else {
            theirs.to_owned()
        };
        self.shell.warn_with(
            tr!(
                "shared-saved-beside",
                name = theirs,
                page = name(page),
                copy = name(copy)
            ),
            tr!("shared-open-theirs"),
            ShellRequest::OpenFile(page.to_path_buf()),
        );
    }

    // ----- The window ------------------------------------------------------

    /// Does what the window asks for.
    pub(super) fn shared_ask(
        &mut self,
        ask: SharedAsk,
        textures: &mut dyn TextureUpload,
        now: Instant,
    ) {
        match ask {
            SharedAsk::Window => {
                let root = |path: &Path| Some(SharedFolder::of(path)?.root().to_path_buf());
                if let Some(root) = self.project.as_deref().and_then(root) {
                    self.show_shared_window(Some(root), now);
                    return;
                }
                // The last one may lie on a drive that is slow to answer or
                // gone: the window is there at once and turns to it.
                self.show_shared_window(None, now);
                let late: Vec<PathBuf> = self.work.recent().map(|file| file.path.clone()).collect();
                self.together.run(now, move || {
                    Found::Last(late.iter().find_map(|path| root(path)))
                });
            }
            SharedAsk::Choose => {
                let start = self.shell.shared_root().map(Path::to_path_buf);
                self.engine.requests.push(ShellRequest::PickFile(
                    FilePick::open(None, PICK, &tr!("shared-pick"))
                        .folder()
                        .starting_in(start),
                ));
            }
            SharedAsk::Begin(root) => {
                if let Err(error) = SharedFolder::begin(&root) {
                    let error = sue_wm::plain_error(&error);
                    self.shell
                        .notify(tr!("shared-cannot-begin", error = error), true);
                    return;
                }
                // The open project may lie in it.
                self.together.reopened();
                self.show_shared_window(Some(root), now);
            }
            SharedAsk::PutIn(root) => self.put_in(root, now),
            SharedAsk::NewCut => self.new_cut_beside(now),
            SharedAsk::Open(page) => self.open_path(&page, textures, now),
            SharedAsk::OpenAnyway(page) => self.open_file(&page, textures, now),
            SharedAsk::Earlier(page) => {
                self.shell.list_earlier(&page);
                self.together.run(now, move || {
                    let found = SharedFolder::of(&page)
                        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
                        .and_then(|folder| folder.earlier(&page));
                    Found::Earlier(page, why(found))
                });
            }
            SharedAsk::GoBack { page, version } => match self.go_back(&page, &version) {
                Ok(()) => drop(self.open_first_page(None, textures, now)),
                Err(error) => self
                    .shell
                    .notify(tr!("shared-cannot-go-back", error = error), true),
            },
        }
    }

    pub(super) fn show_shared_window(&mut self, root: Option<PathBuf>, now: Instant) {
        let shared = root.as_deref().and_then(SharedFolder::at).is_some();
        let inside = self.project.as_deref().and_then(Path::parent) == root.as_deref();
        let drawing = self.applets.iter().any(|(_, app)| app.focus().is_some());
        self.shell.open_shared(root, shared, drawing && !inside);
        self.together.next = Some(now);
    }

    /// Opens an earlier version of `page` in its place, not saved yet: a
    /// save puts it there, and what the page is now stays among the
    /// earlier versions.
    fn go_back(&mut self, page: &Path, version: &Path) -> Result<(), String> {
        let folder = SharedFolder::of(page).ok_or_else(|| tr!("shared-gone"))?;
        let (file, stamp) = folder.go_back(page, version)?;
        self.load_project(page, file, stamp, false)
    }

    /// Puts the open project into the shared folder at `root`: each page of
    /// a comic as a file of its own, so different people can draw them at
    /// the same time; anything else as one file. The project itself stays
    /// as it is.
    /// Puts the open project into the folder `root`, a file for each page.
    fn put_in(&mut self, root: PathBuf, now: Instant) {
        let (title, _) = self.what_is_open();
        let named = self.project.as_deref().and_then(Path::file_stem);
        let title = named.map_or(title, |stem| stem.to_string_lossy().into_owned());
        let label = tr!("shared-putting-in");
        self.write_pages(&root, &label, now, move |job, arena, focus, put| {
            let parts = parts(arena, focus, &title, put.folder);
            let count = parts.len();
            for (index, (name, part)) in parts.into_iter().enumerate() {
                if job.is_cancelled() {
                    return Err(tr!("the-save-stopped"));
                }
                match part {
                    Some(page) => put.page(&name, &story::alone(arena, page))?,
                    None => put.page(&name, arena)?,
                }
                job.set_progress((index + 1) as f32 / count as f32);
            }
            Ok(())
        });
    }

    /// Puts a blank cut like the open one into its shared folder, as the
    /// file after it.
    fn new_cut_beside(&mut self, now: Instant) {
        let Some(open) = self.project.clone() else {
            return;
        };
        let Some(folder) = SharedFolder::of(&open) else {
            self.shell.notify(tr!("shared-gone"), true);
            return;
        };
        let root = folder.root().to_path_buf();
        self.write_pages(
            &root,
            &tr!("shared-new-cut"),
            now,
            move |_, arena, focus, put| {
                let Some(focus) = focus else {
                    return Ok(());
                };
                let pages = put.folder.pages().map_err(|error| error.to_string())?;
                let files = pages.iter().map(|page| &*page.name).collect();
                let stem = open.file_stem().unwrap_or_default().to_string_lossy();
                let name = sue_paint::cuts::next_name(&stem, &files);
                let cuts: Vec<String> = pages
                    .iter()
                    .flat_map(|page| sue_paint::cuts::names(page.card.as_ref()))
                    .collect();
                let taken = cuts.iter().map(String::as_str).collect();
                let number = sue_paint::cuts::number_of(&name).unwrap_or(1);
                let part = sue_paint::cuts::new_file(arena, focus, number, &taken)?;
                put.page(&name, &part)
            },
        );
    }

    /// Runs `work`, which writes pages made from the open project into the
    /// folder `root`, beside the drawing.
    fn write_pages(
        &mut self,
        root: &Path,
        label: &str,
        now: Instant,
        work: impl FnOnce(&JobContext, &Arena, Option<EntityId>, &Put<'_>) -> Result<(), String>
        + Send
        + 'static,
    ) {
        let (Some(folder), None, None) =
            (SharedFolder::at(root), &self.together.putting, &self.saving)
        else {
            self.shell.notify(tr!("shared-busy"), true);
            return;
        };
        self.settle_applets();
        self.typing.flush(&mut self.engine.history);
        let arena = self.engine.world.arena.clone();
        let base = Arc::clone(&self.project_file);
        let me = self.me();
        let focus = self.applets.iter().find_map(|(_, app)| app.focus());
        let running = Running::spawn(
            &mut self.transfers,
            TransferKind::Copy,
            label,
            Some(root.to_path_buf()),
            arena.revision(),
            move |job| {
                let put = Put {
                    folder: &folder,
                    base: &base,
                    me: &me,
                };
                let result = work(job, &arena, focus, &put);
                (result.clone(), result)
            },
        );
        self.together.putting = Some((running, root.to_path_buf()));
        self.together.poll = Some(now + POLL);
        self.shell.touch();
    }

    fn take_put_in(&mut self, now: Instant) -> bool {
        let Some((running, _)) = &self.together.putting else {
            return false;
        };
        self.transfers.poll();
        let result = running.take();
        if result.is_none() && !running.lost(&self.transfers) {
            return false;
        }
        self.together.putting = None;
        if let Some(Err(error)) = result {
            let error = sue_wm::plain_error(&error);
            self.shell
                .notify(tr!("shared-cannot-put-in", error = error), true);
        }
        self.together.next = Some(now);
        true
    }
}

/// Where new pages go.
struct Put<'a> {
    folder: &'a SharedFolder,
    /// The project they are made from.
    base: &'a SueFile,
    me: &'a Me,
}

impl Put<'_> {
    /// Writes `part` as the page `name`.
    fn page(&self, name: &str, part: &Arena) -> Result<(), String> {
        let mut file = SueFile::clone(self.base);
        Saved::take_out(&mut file);
        save::fill(&mut file, part, &PixelOptions::SAVE, None);
        if let Some(card) = save::card(&file, part) {
            sue_wm::shared::put_card(&mut file, card);
        }
        let written = self.folder.save(
            &self.folder.root().join(format!("{name}.sue")),
            &mut file,
            None,
            self.me,
            Session::begin().next_version(),
            &|path, expected, file| save::replace_sue(path, file, expected, None, None),
        );
        written.map(drop).map_err(|error| error.to_string())
    }
}

/// The files a project makes in a shared folder: their names, and the page
/// each holds (nothing: all of it).
fn parts(
    arena: &Arena,
    focus: Option<sue_core::EntityId>,
    title: &str,
    folder: &SharedFolder,
) -> Vec<(String, Option<sue_core::EntityId>)> {
    let title = sue_wm::shared::for_file_name(title);
    let Some(book) = focus.and_then(|page| story::story_of(arena, page)) else {
        return vec![(title, None)];
    };
    let first = story::Folio::of(arena, book).first;
    let pages = story::pages(arena, book);
    let named = |word: &str| -> Vec<(String, Option<sue_core::EntityId>)> {
        pages
            .iter()
            .zip(first..)
            .map(|(page, number)| (format!("{word} {number:03}"), Some(*page)))
            .collect()
    };
    let plain = named(&tr!("shared-page"));
    let taken = |(name, _): &(String, Option<sue_core::EntityId>)| {
        sue_platform::fs::exists(folder.root().join(format!("{name}.sue")))
    };
    if plain.iter().any(taken) {
        named(&title)
    } else {
        plain
    }
}
