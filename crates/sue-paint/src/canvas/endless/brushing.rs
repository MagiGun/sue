//! A line of a whole brush on its way, painted beside the interface.
//!
//! The brush engine lays such a line dab by dab, with its pictures and its
//! paper. Most brushes are done with what a frame brings well within that
//! frame, and the frame waits for them that long. A brush that takes
//! longer falls behind the pen for a moment, and the canvas does not.

use std::sync::OnceLock;
use std::time::Duration;

use sue_core::clock::Instant;
use sue_core::{JobHandle, JobPool};
use sue_picture::endless::brush::{Patch, Running, Spot};
use sue_picture::endless::live::Live;
use sue_picture::endless::{Cell, Line};

/// How many points are painted at once: what is there of a long line that
/// is painted again shows meanwhile.
const AT_ONCE: usize = 512;

/// How long a frame waits for what is new of a line.
const SOON: Duration = Duration::from_millis(4);

/// The thread the lines being drawn are painted on. None in the browser.
fn pool() -> &'static JobPool {
    static POOL: OnceLock<JobPool> = OnceLock::new();
    POOL.get_or_init(|| JobPool::new(1))
}

/// Who has the line.
#[derive(Debug)]
enum Runner {
    /// Nobody yet.
    New,
    Idle(Box<Running>),
    Busy(JobHandle<(Box<Running>, Vec<Patch>)>),
    /// It could not be painted. It shows once it is on the canvas.
    Gone,
}

/// A line that is painted as it is drawn.
#[derive(Debug)]
pub(super) struct Brushing {
    runner: Runner,
    /// How it is painted, the cell its points are in and the level whose
    /// pixels it is painted in.
    paint: Line,
    home: Cell,
    level: i64,
    /// All that stays of it, and how much of that is painted.
    laid: Vec<Spot>,
    done: usize,
    /// What may still change.
    tail: Vec<Spot>,
    /// There is something the runner does not know of.
    fresh: bool,
    /// There is no more to come.
    whole: bool,
}

/// Paints `more` and `tail` of a line.
fn paint(
    mut running: Box<Running>,
    more: &[Spot],
    tail: &[Spot],
    whole: bool,
) -> (Box<Running>, Vec<Patch>) {
    running.go_on(more, tail);
    if whole {
        running.finish();
    }
    let changed = running.changed();
    (running, changed)
}

/// Whether `job` is done by the time a frame that began to wait when it
/// was `started` has no more for it. Who waits for the system, or lets
/// others go first, waits many times as long as that on some.
fn finishes<T: Send + 'static>(job: &mut JobHandle<T>, started: Instant) -> bool {
    while !job.is_finished() {
        if started.elapsed() > SOON {
            return false;
        }
        for _ in 0..200 {
            std::hint::spin_loop();
        }
    }
    true
}

impl Brushing {
    /// For the line `live`; `None` when it needs no brush.
    pub fn new(live: &Live) -> Option<Self> {
        live.is_brushed().then(|| Self {
            runner: Runner::New,
            paint: live.paint().clone(),
            home: live.home().clone(),
            level: live.level(),
            laid: Vec::new(),
            done: 0,
            tail: Vec::new(),
            fresh: false,
            whole: false,
        })
    }

    /// Paints all of it again, as `live` shows it now.
    pub fn again(&mut self, live: &Live) {
        self.runner = Runner::New;
        self.level = live.level();
        self.done = 0;
        self.fresh = true;
    }

    /// It goes on over `more`, which stays, to `tail`, which may still
    /// change. There is no more of it when it is `whole`.
    pub fn go_on(&mut self, more: &[Spot], tail: &[Spot], whole: bool) {
        self.laid.extend_from_slice(more);
        self.tail.clear();
        self.tail.extend_from_slice(tail);
        self.whole |= whole;
        self.fresh = true;
    }

    /// Whether some of it is not painted yet.
    pub fn is_busy(&self) -> bool {
        match self.runner {
            Runner::New | Runner::Idle(_) => self.fresh,
            Runner::Busy(_) => true,
            Runner::Gone => false,
        }
    }

    /// Goes on painting, waits for it as long as a frame has time and
    /// hands over what is painted.
    pub fn step(&mut self) -> Vec<Patch> {
        let started = Instant::now();
        let mut out = Vec::new();
        loop {
            match std::mem::replace(&mut self.runner, Runner::Gone) {
                Runner::Gone => break,
                Runner::Busy(mut job) => {
                    if !finishes(&mut job, started) {
                        self.runner = Runner::Busy(job);
                        break;
                    }
                    if let Some(Ok((running, changed))) = job.try_take() {
                        self.runner = Runner::Idle(running);
                        out.extend(changed);
                    }
                }
                idle @ (Runner::New | Runner::Idle(_)) => {
                    if !self.fresh || started.elapsed() > SOON {
                        self.runner = idle;
                        break;
                    }
                    let end = self.laid.len().min(self.done + AT_ONCE);
                    let more = self.laid[self.done..end].to_vec();
                    self.done = end;
                    self.fresh = end < self.laid.len();
                    let tail = if self.fresh {
                        Vec::new()
                    } else {
                        self.tail.clone()
                    };
                    let whole = self.whole && !self.fresh;
                    let run: Box<dyn FnOnce() -> Option<_> + Send> = match idle {
                        Runner::Idle(running) => {
                            Box::new(move || Some(paint(running, &more, &tail, whole)))
                        }
                        // Its pictures are made as large as they are seen.
                        _ => {
                            let (line, home) = (self.paint.clone(), self.home.clone());
                            let level = self.level;
                            Box::new(move || {
                                let running = Box::new(Running::new(&line, &home, level)?);
                                Some(paint(running, &more, &tail, whole))
                            })
                        }
                    };
                    if pool().threads() > 0 {
                        let job =
                            pool().spawn("Endless canvas", move |_| run().ok_or_else(String::new));
                        self.runner = Runner::Busy(job);
                    } else if let Some((running, changed)) = run() {
                        self.runner = Runner::Idle(running);
                        out.extend(changed);
                    }
                }
            }
        }
        out
    }
}
