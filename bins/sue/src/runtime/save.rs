//! Saving the project and keeping unsaved work, on a background job.
//!
//! The interface thread takes a snapshot of the arena (a clone shares
//! every raster's pixels, D21) and hands it, with the open project's
//! [`SueFile`], to a job in the transfers list, so people go on working
//! while the file is written. The job saves into that `SueFile`, which is
//! incremental: only tiles changed since the last save are read, hashed
//! and encoded (D12). It adds the project's preview (`THMB`) and streams
//! the file into a temporary one that replaces the old file, so a save
//! that fails at any point leaves the old file whole. The `SueFile`
//! comes back with the result, for the next save.
//!
//! Unsaved work goes the same way into the Hub's kept work, as a record
//! of its changes ([`sue_wm::Autosave::write`]).

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use sue_core::file::{Chunk, THUMBNAIL};
use sue_core::pixels::PixelOptions;
use sue_core::{Arena, JobContext, SueFile};
use sue_paint::composite::{RenderOptions, flatten};
use sue_platform::fs::project::{self, Stamp};
use sue_wm::shared::{Saved, SharedFolder, Written};

use crate::engine::HistoryKey;

#[derive(Clone, Copy)]
pub(super) enum Event<'a> {
    Starting(Option<sue_core::EntityId>),
    Finished(Option<&'a Path>),
}

impl super::Runtime {
    /// A queued save gets fresh marks when its turn actually starts.
    /// Looking at a parked history never switches the active document.
    pub(super) fn project_save_event(&mut self, event: Event<'_>) {
        let engine = &self.engine;
        for (manifest, applet) in self.applets.iter_mut() {
            let cursor = |scope| {
                let key = HistoryKey::Applet(manifest.id.clone(), Some(scope));
                if key == engine.history_key {
                    engine.history.cursor()
                } else {
                    engine
                        .parked
                        .get(&key)
                        .map_or(sue_core::NodeId::ROOT, sue_core::UndoStack::cursor)
                }
            };
            match event {
                Event::Starting(document) => {
                    applet.project_saving(&engine.world.arena, document, &cursor)
                }
                Event::Finished(path) => {
                    applet.project_save_finished(&engine.world.arena, path, &cursor)
                }
            }
        }
    }
}

/// The version of the `THMB` chunk this build writes: PNG bytes.
const PREVIEW_VERSION: u32 = 1;

/// The project's preview for the Hub's cards: its first picture flattened
/// on its paper, at most [`sue_wm::files::thumbs::SIDE`] pixels on its
/// long edge, as PNG. `None` when the project holds no picture.
pub(crate) fn preview(arena: &Arena) -> Option<Chunk> {
    preview_for(arena, None)
}

const CANVAS: &str = "sue.paint.open_canvas";

/// Some older projects start with an unused blank tab. When a project
/// has multiple separate canvases and no bookmark, prefer the first one
/// with work. Never skip a blank page that belongs to a managed story.
pub(super) fn legacy_canvas(
    arena: &Arena,
    path: Option<&std::path::Path>,
) -> Option<sue_core::EntityId> {
    let mut pictures = arena
        .iter()
        .map(|(_, e)| e)
        .filter(|e| sue_model::picture::is_picture(e))
        .peekable();
    let first = pictures.next()?.id();
    if pictures.peek().is_none() || sue_paint::story::story_of(arena, first).is_some() {
        return None;
    }
    let has_work = |id| {
        let layers = sue_model::picture::layers(arena, id);
        if layers.len() > 2 {
            return true;
        }
        layers.iter().any(|&layer| {
            arena.get_by_id(layer).is_ok_and(|entity| {
                if entity.class() == sue_model::class::PAPER {
                    return false;
                }
                if entity.class() != sue_model::class::LAYER {
                    return true;
                }
                sue_paint::doc::raster(arena, layer)
                    .and_then(|r| r.bytes())
                    .is_some_and(|pixels| pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0))
            })
        })
    };
    // In old multi-canvas files only, a unique numbered page can
    // identify a separately named page copy. Never guess between
    // multiple numbers, duplicate matches or pages of managed books.
    if let Some(stem) = path
        .and_then(std::path::Path::file_stem)
        .and_then(|s| s.to_str())
    {
        let mut numbers = stem
            .split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty());
        if let Some(n) = numbers.next().and_then(|s| s.parse::<u32>().ok())
            && n > 0
            && numbers.next().is_none()
        {
            let mut matches = arena
                .iter()
                .map(|(_, e)| e)
                .filter(|e| sue_model::picture::is_picture(e))
                .filter(|e| {
                    let name = e.name();
                    name.get(..4)
                        .is_some_and(|p| p.eq_ignore_ascii_case("page"))
                        && name[4..].trim_start_matches([' ', '-', '_']).parse::<u32>() == Ok(n)
                });
            if let Some(page) = matches.next()
                && matches.next().is_none()
                && sue_paint::story::story_of(arena, page.id()).is_none()
                && has_work(page.id())
            {
                return Some(page.id());
            }
        }
    }
    if has_work(first) {
        return None;
    }
    pictures.map(sue_core::Entity::id).find(|&id| has_work(id))
}

/// Ignore an old bookmark if the picture is gone or the metadata was
/// written by a newer version. Never replace opaque metadata.
pub(super) fn canvas(file: &SueFile, arena: &Arena) -> Option<sue_core::EntityId> {
    if file.chunk(sue_core::file::META)?.version != 1 {
        return None;
    }
    let id = file.meta().ok()?.get(CANVAS)?.as_entity()?;
    arena
        .get_by_id(id)
        .ok()
        .filter(|e| sue_model::picture::is_picture(e))
        .map(|_| id)
}

/// `active`, else the first picture there is.
fn shown(arena: &Arena, active: Option<sue_core::EntityId>) -> Option<sue_core::EntityId> {
    active.or_else(|| {
        arena
            .iter()
            .find(|(_, entity)| sue_model::picture::is_picture(entity))
            .map(|(_, entity)| entity.id())
    })
}

/// What `file` tells of its cuts when it is a page of a shared folder.
pub(super) fn card(file: &SueFile, arena: &Arena) -> Option<sue_core::Value> {
    let canvas = shown(arena, canvas(file, arena))?;
    Some(sue_paint::cuts::card(arena, canvas))
}

fn preview_for(arena: &Arena, active: Option<sue_core::EntityId>) -> Option<Chunk> {
    let picture = shown(arena, active)?;
    let flat = flatten(
        arena,
        picture,
        RenderOptions {
            paper: true,
            drafts: false,
        },
    )?;
    let thumb = sue_wm::files::thumbs::shrink(&flat, sue_wm::files::thumbs::SIDE);
    let png = sue_io::encode_png_rgba(thumb.size[0], thumb.size[1], &thumb.pixels).ok()?;
    Some(Chunk {
        tag: THUMBNAIL,
        version: PREVIEW_VERSION,
        payload: png,
    })
}

/// `arena` saved into `file` (incrementally) with its preview, the way
/// Save writes a project. The preview of a project without a picture is
/// removed, so no card shows what the project no longer holds.
pub(crate) fn fill(
    file: &mut SueFile,
    arena: &Arena,
    options: &PixelOptions,
    job: Option<&JobContext>,
) {
    file.set_arena_with(arena, &|_| true, options);
    if let Some(job) = job {
        job.set_progress(0.5);
    }
    match preview_for(arena, canvas(file, arena)) {
        Some(chunk) => file.set(chunk),
        None => {
            file.remove(THUMBNAIL);
        }
    }
    if let Some(job) = job {
        job.set_progress(0.7);
    }
}

/// What a project save takes to its job.
pub(crate) struct SaveInput {
    /// The open project's file (chunks this build does not know survive),
    /// copied by the job only if a keep's job still holds it too.
    pub file: Arc<SueFile>,
    /// A snapshot of the document.
    pub arena: Arena,
    pub active: Option<sue_core::EntityId>,
    /// Where it goes.
    pub path: PathBuf,
    /// The project revision the artist started from, if overwriting it.
    pub expected: Option<Stamp>,
    /// Who saves, and which save it is, for a shared folder.
    pub version: (sue_wm::shared::Me, sue_wm::shared::Version),
    /// This picker result supersedes an earlier baseline, even at the same path.
    pub selected: Option<sue_core::JobHandle<Option<Stamp>>>,
    /// A test makes the write fail after this many bytes.
    pub fail_after: Option<u64>,
}

/// Saves `input` to its path; the file comes back either way, with the
/// error as people read it on failure.
pub(super) fn save(input: SaveInput, job: Option<&JobContext>) -> super::SavedFile {
    let SaveInput {
        file,
        arena,
        active,
        path,
        expected,
        version,
        selected,
        fail_after,
    } = input;
    let mut file = Arc::unwrap_or_clone(file);
    if job.is_some_and(JobContext::is_cancelled) {
        if let Some(selection) = selected {
            selection.cancel();
        }
        return (file, Err(tr!("the-save-stopped")));
    }
    let in_place = selected.is_none();
    let expected = match selected {
        Some(selection) => match selection.wait() {
            Ok(stamp) => stamp,
            Err(sue_core::JobError::Failed(message)) => return (file, Err(message)),
            Err(_) => return (file, Err(tr!("the-save-stopped"))),
        },
        None => expected,
    };
    if let Some(active) = active
        && arena
            .iter()
            .any(|(_, e)| e.id() != active && sue_model::picture::is_picture(e))
        && file
            .chunk(sue_core::file::META)
            .is_none_or(|chunk| chunk.version == 1)
        && let Ok(mut meta) = file.meta()
    {
        meta.set(CANVAS, active);
        file.set_meta(&meta);
    }
    fill(&mut file, &arena, &PixelOptions::SAVE, job);
    let card = card(&file, &arena);
    // The snapshot's pixels are let go before the write, so a stroke made
    // meanwhile copies nothing more than it must.
    drop(arena);
    let folder = match SharedFolder::of(&path) {
        // Its own part of the folder is gone, or not there yet: the page
        // was opened from a shared folder and goes on as one.
        None if in_place && Saved::of(&file).is_some() => {
            path.parent().map(SharedFolder::begin).transpose()
        }
        folder => Ok(folder),
    };
    let result = match folder {
        Err(error) => Err(error),
        Ok(Some(folder)) => {
            let (me, version) = version;
            if let Some(card) = card {
                sue_wm::shared::put_card(&mut file, card);
            }
            folder.save(
                &path,
                &mut file,
                expected,
                &me,
                version,
                &|path, expected, file| replace_sue(path, file, expected, fail_after, job),
            )
        }
        Ok(None) => {
            Saved::take_out(&mut file);
            write_sue(&path, &file, expected, fail_after, job).map(|stamp| Written {
                path,
                stamp,
                beside: None,
            })
        }
    }
    .map_err(|error| error.to_string());
    if let Some(job) = job {
        job.set_progress(1.0);
    }
    (file, result)
}

/// Writes `file` to `path` atomically, streamed.
pub(crate) fn write_sue(
    path: &Path,
    file: &SueFile,
    expected: Option<Stamp>,
    fail_after: Option<u64>,
    job: Option<&JobContext>,
) -> io::Result<Option<Stamp>> {
    replace_sue(path, file, expected, fail_after, job).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::other(tr!("project-save-conflict"))
        } else {
            error
        }
    })
}

/// As [`write_sue`]; that `path` holds something else than `expected` is
/// [`io::ErrorKind::AlreadyExists`].
pub(crate) fn replace_sue(
    path: &Path,
    file: &SueFile,
    expected: Option<Stamp>,
    fail_after: Option<u64>,
    job: Option<&JobContext>,
) -> io::Result<Option<Stamp>> {
    let check = || {
        if job.is_some_and(JobContext::is_cancelled) {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                tr!("the-save-stopped"),
            ))
        } else {
            Ok(())
        }
    };
    check()?;
    let stamp = project::replace(path, expected, check, |mut out| {
        match fail_after {
            Some(left) => file.write_to(&mut FailAfter { out, left }),
            None => file.write_to(&mut out),
        }?;
        // A cancellation during streaming abandons only the temporary file.
        check()
    })?;
    // A provider may already have accepted a cancelled request. Avoid
    // marking the project clean if cancellation came during handover.
    if sue_platform::fs::provider_project(path) {
        check()?;
    }
    Ok(stamp)
}

/// A writer that fails once it passed `left` bytes on: a full disk or a
/// pulled drive, for the tests.
struct FailAfter<'a> {
    out: &'a mut dyn Write,
    left: u64,
}

impl Write for FailAfter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::Error::other("the disk is full"));
        }
        let take = bytes
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let written = self.out.write(&bytes[..take])?;
        self.left -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// A job's result, waiting to be taken on the interface thread.
pub(crate) struct Running<T> {
    slot: Arc<Mutex<Option<T>>>,
    /// Its entry in the transfers list.
    pub transfer: u64,
    /// The arena's revision of the snapshot it works on.
    pub revision: u64,
}

impl<T: Send + 'static> Running<T> {
    /// Starts `work` as a transfer of `kind` named `label`.
    pub fn spawn(
        transfers: &mut sue_wm::Transfers,
        kind: sue_wm::TransferKind,
        label: &str,
        path: Option<PathBuf>,
        revision: u64,
        work: impl FnOnce(&JobContext) -> (T, Result<(), String>) + Send + 'static,
    ) -> Self {
        let slot = Arc::new(Mutex::new(None));
        let out = Arc::clone(&slot);
        let transfer = transfers.spawn(kind, label, path, move |job| {
            let (value, result) = work(job);
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
            result
        });
        Self {
            slot,
            transfer,
            revision,
        }
    }

    /// The result, once the job finished.
    pub fn take(&self) -> Option<T> {
        self.slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// `true` once the job ended without a result (it crashed).
    pub fn lost(&self, transfers: &sue_wm::Transfers) -> bool {
        transfers
            .get(self.transfer)
            .is_none_or(sue_wm::Transfer::finished)
            && self
                .slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_none()
    }
}
