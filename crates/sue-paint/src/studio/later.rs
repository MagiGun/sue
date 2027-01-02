//! Edits too large for one frame.
//!
//! What fills, merges or masks a huge canvas is worked out by a worker
//! from the document as it is (its pixels are shared, not copied), and the
//! canvas goes on: it can be looked round, zoomed and turned meanwhile.
//! What was made is kept as one step once it is there. Whatever changes
//! the document next (a press on the canvas, a key, a click on a palette)
//! comes after it, so the steps keep their order: it waits a moment, and
//! then a small window says what is being worked on and can stop it. The
//! interface never stands still.

use std::cell::Cell;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sue_core::clock::Instant;
use sue_core::{Arena, JobHandle, JobPool};
use sue_wm::AppletContext;
use sue_wm::ui::{Dialog, Space, Spinner, TextRole};

use super::SuePaint;

/// The most pixels of a canvas that are worked on between two frames, for
/// each core and in all.
const AT_ONCE: u64 = 512 * 1024;
const MOST_AT_ONCE: u64 = 4 << 20;

/// After this long the pointer says that something is under way.
const NOTICED: Duration = Duration::from_millis(150);

/// How long what comes next waits for it before it is said that something
/// is still being worked out.
const SOON: Duration = Duration::from_millis(400);

/// Who waits for an edit that is worked out beside the interface, and how
/// long.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Patience {
    /// What comes next waits a moment, then a window says what is going on:
    /// what people get.
    Moment,
    /// What comes next waits as long as it takes.
    NextStep,
    /// Everything does: each edit is worked out at once (tests and
    /// pictures, the same however few cores the machine has).
    AtOnce,
}

thread_local! {
    static PATIENCE: Cell<Patience> = const { Cell::new(Patience::Moment) };
    static DRAG_OUT: Cell<Option<Duration>> = const { Cell::new(None) };
    static TILES_OUT: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// Has every edit of this thread's interface that could take long, however
/// small, worked out beside it and take at least this long from now on: a
/// rehearsal of a slow computer with a huge canvas, on a small one.
#[doc(hidden)]
pub fn drag_edits_out(least: Option<Duration>) {
    DRAG_OUT.set(least);
}

/// Has every tile of an endless canvas take at least this long to paint
/// from now on: a rehearsal of a slow computer, or of a full canvas.
#[doc(hidden)]
pub fn drag_tiles_out(least: Option<Duration>) {
    TILES_OUT.set(least);
}

/// How long a tile takes to paint at least.
pub(crate) fn tiles_take() -> Option<Duration> {
    TILES_OUT.get()
}

/// How long this thread's interface waits for edits from now on.
#[doc(hidden)]
pub fn wait_for_edits(patience: Patience) {
    PATIENCE.set(patience);
}

/// Whether this thread's interface is a test's or a picture's: whatever is
/// worked out beside it is there in the same frame.
pub(crate) fn hurried() -> bool {
    PATIENCE.get() != Patience::Moment
}

/// Whether nothing is to be worked out beside this thread's interface.
pub(crate) fn at_once() -> bool {
    PATIENCE.get() == Patience::AtOnce
}

/// Told whether the work is not wanted any more.
pub(crate) type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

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
    /// Something came that has to wait for it: a window says so.
    asked: bool,
    /// The window has been drawn.
    shown: bool,
    /// How often it was begun anew for a changed document.
    again: u8,
    /// What was to be done with it there ([`SuePaint::once_done`]).
    then: Option<Done>,
    /// The command it is of, which ends when this does.
    pub(crate) of: Option<crate::commands::Ran>,
}

impl std::fmt::Debug for Later {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Later")
            .field("label", &self.label)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// The worker that does them, and one more for when an edit given up is
/// still on its way out.
fn worker() -> &'static JobPool {
    static WORKER: OnceLock<JobPool> = OnceLock::new();
    WORKER.get_or_init(|| JobPool::new(2))
}

/// Whether work on so many pixels takes longer than a frame has.
pub(crate) fn takes_long(pixels: u64) -> bool {
    pixels > (AT_ONCE * sue_core::threads_to_share() as u64).min(MOST_AT_ONCE)
}

/// How many pixels a canvas of `size` has.
pub(crate) fn pixels([width, height]: [u32; 2]) -> u64 {
    u64::from(width) * u64::from(height)
}

/// How many pixels picture `picture` has.
pub(crate) fn picture_pixels(arena: &Arena, picture: sue_core::EntityId) -> u64 {
    let entity = arena.get_by_id(picture).ok();
    entity.and_then(sue_model::picture::size).map_or(0, pixels)
}

fn start(label: &str, work: &Arc<Work>, arena: &Arena) -> JobHandle<Result<Done, String>> {
    let least = DRAG_OUT.get().unwrap_or_default();
    let (work, arena) = (Arc::clone(work), arena.clone());
    // What it names is in the language read here.
    let language = sue_lang::current();
    worker().spawn(label, move |job| {
        let _language = sue_lang::scope(&language);
        let begun = Instant::now();
        while begun.elapsed() < least && !job.is_cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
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
        if at_once() || !long && DRAG_OUT.get().is_none() {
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
            asked: false,
            shown: false,
            again: 0,
            then: None,
            of: None,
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

    /// Every frame: keeps what the worker has made by now, and goes on
    /// with the Auto Action that waited for it.
    pub(super) fn poll_later(&mut self, cx: &mut AppletContext<'_>) {
        let asked = self.later.as_ref().is_some_and(|later| later.asked);
        self.keep_later(cx);
        if self.auto.paused && !self.has_later() {
            self.auto_continue(cx);
            // Something waits for the whole action: the window stays.
            if let Some(later) = &mut self.later {
                later.asked |= asked;
            }
        }
    }

    fn keep_later(&mut self, cx: &mut AppletContext<'_>) {
        let Some(later) = &mut self.later else {
            return;
        };
        if !later.job.is_finished() {
            return;
        }
        let revision = cx.world.arena.revision();
        if later.revision != revision && later.again < 3 {
            // Of a document that is no more: once more, of this one.
            later.again += 1;
            later.revision = revision;
            later.job = start(&later.label, &later.work, &cx.world.arena);
            return;
        }
        self.settle_later(cx);
    }

    /// The start of a frame, and again before the studio is drawn: Esc
    /// gives an edit up that is still being worked out. Any other key, or
    /// a press elsewhere than on the canvas, finds it done or is not
    /// heard while the window about it is there.
    pub(super) fn guard_later(
        &mut self,
        ctx: &egui::Context,
        layer: egui::LayerId,
        cx: &mut AppletContext<'_>,
    ) {
        use egui::{Event, Key};
        // The hand goes round the canvas meanwhile.
        let hand = |event: &Event| {
            matches!(
                event,
                Event::Key {
                    key: Key::Space,
                    ..
                }
            )
        };
        let hand = ctx.input(|input| input.events.iter().any(hand));
        if self.is_sweeping() && !hand && self.engine_barrier(ctx, layer) {
            self.finish_sweeping(cx);
        }
        let Some(asked) = self.later.as_ref().map(|later| later.asked) else {
            return;
        };
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.cancel_later(cx);
            return;
        }
        if !asked && (hand || !self.engine_barrier(ctx, layer) || self.later_is_done(cx)) {
            return;
        }
        ctx.input_mut(|input| {
            let heard = |event: &Event| {
                !matches!(
                    event,
                    Event::Key { pressed: true, .. }
                        | Event::Text(_)
                        | Event::Paste(_)
                        | Event::Copy
                        | Event::Cut
                )
            };
            input.events.retain(heard);
        });
    }

    /// Whether what comes next finds the edit done, after a moment's wait
    /// for it. Where it does not, a window says what is being worked on.
    pub(crate) fn later_is_done(&mut self, cx: &mut AppletContext<'_>) -> bool {
        let Some(later) = &mut self.later else {
            return true;
        };
        if PATIENCE.get() != Patience::Moment
            || (!self.auto.paused && later.job.finishes_within(SOON))
        {
            self.finish_later(cx);
            return true;
        }
        later.asked = true;
        false
    }

    /// The window about an edit something waits for. Whether it has just
    /// come up: from then on it keeps every press for itself.
    pub(super) fn show_later(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>) -> bool {
        let Some(later) = &mut self.later else {
            return false;
        };
        // Looked after until it is there.
        ctx.request_repaint_after(Duration::from_millis(8));
        if !later.asked {
            return false;
        }
        let first = !std::mem::replace(&mut later.shown, true);
        let theme = cx.theme;
        let shown = Dialog::new("sue-paint-later", &later.label, theme)
            .width(420.0)
            .no_close_button()
            .cancel()
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme.space(Space::P8);
                    let words = tr!("later-working");
                    Spinner::new().label(&words).show(ui, theme);
                    let font = theme.text_font(TextRole::Body);
                    let words = egui::RichText::new(words).font(font).color(theme.text);
                    ui.add(egui::Label::new(words).wrap());
                });
            });
        if shown.answer.is_some() {
            self.cancel_later(cx);
        }
        first
    }

    /// The pointer while something has been worked on for a while.
    pub(crate) fn later_cursor(&self, ctx: &egui::Context) {
        if (self.later.as_ref()).is_some_and(|later| later.begun.elapsed() > NOTICED) {
            ctx.set_cursor_icon(egui::CursorIcon::Progress);
        }
    }

    /// Whether the document shows what is still being worked out, before
    /// there is a step for it.
    pub(super) fn later_shows_preview(&self) -> bool {
        (self.later.as_ref()).is_some_and(|later| later.back.is_some())
    }

    /// Whether an edit is still being worked out.
    pub(crate) fn has_later(&self) -> bool {
        self.later.is_some()
    }

    /// Whatever changes the document next finds the edit done.
    pub(crate) fn settle_later(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_sweeping(cx);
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
        if let Some(then) = later.then {
            then(self, cx);
        }
        if let Some(ran) = later.of {
            self.after_command(&ran, cx);
        }
    }

    /// Does `then` once the edit just begun is there: now, if it is. An
    /// edit given up never comes to that.
    pub(crate) fn once_done(
        &mut self,
        cx: &mut AppletContext<'_>,
        then: impl FnOnce(&mut Self, &mut AppletContext<'_>) + Send + 'static,
    ) {
        match &mut self.later {
            Some(later) => later.then = Some(Box::new(then)),
            None => then(self, cx),
        }
    }

    /// What comes next finds the edit done, and the rest of the Auto
    /// Action it is a step of.
    pub(crate) fn finish_later(&mut self, cx: &mut AppletContext<'_>) {
        self.settle_later(cx);
        while self.auto.paused {
            self.auto_continue(cx);
            self.settle_later(cx);
        }
    }

    /// Gives an edit up that is still being worked out (Esc), and the rest
    /// of the Auto Action it is a step of.
    pub(crate) fn cancel_later(&mut self, cx: &mut AppletContext<'_>) {
        let Some(later) = self.later.take() else {
            return;
        };
        if self.auto.paused {
            self.end_auto();
        }
        later.job.cancel();
        if let Some(back) = later.back {
            back(self, cx);
        }
        if let Some(ran) = later.of {
            self.after_command(&ran, cx);
        }
    }
}
