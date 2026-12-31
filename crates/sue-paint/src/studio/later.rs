//! Edits too large for one frame.
//!
//! What fills, merges or masks a huge canvas is worked out by a worker
//! from the document as it is (its pixels are shared, not copied), and the
//! canvas goes on: it can be looked round, zoomed and turned meanwhile.
//! What was made is kept as one step once it is there. Whatever changes
//! the document next (a press on the canvas, a command, Undo) waits for
//! it, so the steps keep their order.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sue_core::clock::Instant;
use sue_core::{Arena, JobHandle, JobPool};
use sue_wm::AppletContext;

use super::SuePaint;

/// The most pixels of a canvas that are worked on between two frames, for
/// each core and in all.
const AT_ONCE: u64 = 512 * 1024;
const MOST_AT_ONCE: u64 = 4 << 20;

/// After this long the pointer says that something is under way.
const NOTICED: Duration = Duration::from_millis(150);

/// Told whether the work is not wanted any more.
pub(crate) type Stop<'a> = &'a dyn Fn() -> bool;

/// What is left to do with what was made, on the interface's thread.
pub(crate) type Done = Box<dyn FnOnce(&mut SuePaint, &mut AppletContext<'_>) + Send>;

type Work = dyn Fn(&Arena, Stop<'_>) -> Result<Done, String> + Send + Sync;

/// An edit being worked out.
pub(crate) struct Later {
    label: String,
    work: Arc<Work>,
    job: JobHandle<Result<Done, String>>,
    /// Takes away what showed what is being made (a preview), before it is
    /// kept or when it is given up.
    back: Option<Done>,
    /// The document it is worked out from.
    revision: u64,
    begun: Instant,
}

impl std::fmt::Debug for Later {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Later")
            .field("label", &self.label)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// The one worker that does them.
fn worker() -> &'static JobPool {
    static WORKER: OnceLock<JobPool> = OnceLock::new();
    WORKER.get_or_init(|| JobPool::new(1))
}

/// Whether work on so many pixels takes longer than a frame has.
pub(crate) fn takes_long(pixels: u64) -> bool {
    pixels > (AT_ONCE * sue_core::threads_to_share() as u64).min(MOST_AT_ONCE)
}

/// How many pixels a canvas of `size` has.
pub(crate) fn pixels([width, height]: [u32; 2]) -> u64 {
    u64::from(width) * u64::from(height)
}

fn start(label: &str, work: &Arc<Work>, arena: &Arena) -> JobHandle<Result<Done, String>> {
    let (work, arena) = (Arc::clone(work), arena.clone());
    // What it names is in the language read here.
    let language = sue_lang::current();
    worker().spawn(label, move |job| {
        let _language = sue_lang::scope(&language);
        let made = work(&arena, &|| job.is_cancelled());
        // The layers are this thread's no more: they can be written.
        drop(arena);
        Ok(made)
    })
}

impl SuePaint {
    /// Does `work` and what it leaves to do: now, or with `long` by a
    /// worker. `work` only reads the document and has to give the same
    /// each time it is asked.
    pub(crate) fn later(
        &mut self,
        cx: &mut AppletContext<'_>,
        label: &str,
        long: bool,
        work: impl Fn(&Arena, Stop<'_>) -> Result<Done, String> + Send + Sync + 'static,
    ) {
        self.later_after(cx, label, long, None, work);
    }

    /// [`Self::later`] with something that shows meanwhile what is being
    /// made: `back` takes it away, right before that is kept or when it is
    /// given up.
    pub(crate) fn later_after(
        &mut self,
        cx: &mut AppletContext<'_>,
        label: &str,
        long: bool,
        back: Option<Done>,
        work: impl Fn(&Arena, Stop<'_>) -> Result<Done, String> + Send + Sync + 'static,
    ) {
        self.settle_later(cx);
        if !long {
            let made = work(&cx.world.arena, &|| false);
            self.done_later(back, made, cx);
            return;
        }
        let work: Arc<Work> = Arc::new(work);
        self.later = Some(Later {
            label: label.to_owned(),
            job: start(label, &work, &cx.world.arena),
            work,
            back,
            revision: cx.world.arena.revision(),
            begun: Instant::now(),
        });
    }

    fn done_later(
        &mut self,
        back: Option<Done>,
        made: Result<Done, String>,
        cx: &mut AppletContext<'_>,
    ) {
        if let Some(back) = back {
            back(self, cx);
        }
        match made {
            Ok(done) => done(self, cx),
            Err(error) => cx.fail(error),
        }
    }

    /// Every frame: keeps what the worker has made by now.
    pub(super) fn poll_later(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>) {
        let Some(later) = &mut self.later else {
            return;
        };
        if later.job.is_finished() {
            self.settle_later(cx);
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(8));
        }
    }

    /// The pointer while something has been worked on for a while.
    pub(crate) fn later_cursor(&self, ctx: &egui::Context) {
        if (self.later.as_ref()).is_some_and(|later| later.begun.elapsed() > NOTICED) {
            ctx.set_cursor_icon(egui::CursorIcon::Progress);
        }
    }

    /// Whether an edit is still being worked out.
    pub(crate) fn has_later(&self) -> bool {
        self.later.is_some()
    }

    /// Whatever changes the document next finds the edit done.
    pub(crate) fn settle_later(&mut self, cx: &mut AppletContext<'_>) {
        let Some(later) = self.later.take() else {
            return;
        };
        let made = if later.revision == cx.world.arena.revision() {
            later.job.wait().ok()
        } else {
            // Something else changed the document meanwhile: what was made
            // is of a picture that is no more.
            later.job.cancel();
            let _ = later.job.wait();
            None
        };
        let made = made.unwrap_or_else(|| (later.work)(&cx.world.arena, &|| false));
        self.done_later(later.back, made, cx);
    }

    /// Gives an edit up that is still being worked out (Esc).
    pub(crate) fn cancel_later(&mut self, cx: &mut AppletContext<'_>) {
        let Some(later) = self.later.take() else {
            return;
        };
        later.job.cancel();
        if let Some(back) = later.back {
            back(self, cx);
        }
    }
}
