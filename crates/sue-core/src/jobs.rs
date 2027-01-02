//! Background jobs. Rendering, exporting, transcoding, simulation, indexing
//! and AI inference must never block the interface. A [`JobPool`] runs
//! them on a few worker threads that sleep when idle; each job reports
//! progress, can be cancelled, and a panic inside it becomes an error
//! instead of taking Sue down. Jobs read shared data through
//! [`Shared`](crate::Shared) handles and hand back a result; the interface
//! applies the result as a transaction, so undo still covers it.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

type Work = Box<dyn FnOnce() + Send>;

/// A job's work until a worker begins it: the next one that is free, or
/// one that waits for it.
#[derive(Clone)]
struct Turn(Arc<Mutex<Option<Work>>>);

impl Turn {
    fn new(work: Work) -> Self {
        Self(Arc::new(Mutex::new(Some(work))))
    }

    /// Runs the work here, unless someone has begun it.
    fn run(&self) {
        let work = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        // A panic in it is caught in there.
        if let Some(work) = work {
            work();
        }
    }
}

impl fmt::Debug for Turn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Turn")
    }
}

/// What each worker does once before its first job.
static AT_START: OnceLock<fn()> = OnceLock::new();

/// Workers, of any pool, that are at a job now.
static BUSY: AtomicUsize = AtomicUsize::new(0);

std::thread_local! {
    /// Whether this thread is a pool's worker.
    static WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How many cores this computer has; `SUE_CORES` says otherwise, to see
/// how Sue does on a smaller one.
#[must_use]
pub fn cores() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(|| {
        std::env::var("SUE_CORES")
            .ok()
            .and_then(|count| count.parse().ok())
            .filter(|count| *count > 0)
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from))
    })
}

/// How many threads, the calling one among them, may share work it then
/// waits for: as many as there are cores. While a worker is at a job (the
/// brush, an export), only the cores [`JobPool::for_this_machine`] leaves
/// free: one more thread would stand in line for a core, and whoever
/// waits for it with it, a whole time slice of the system, where the
/// calling thread alone is done at once. A worker itself may always take
/// them all: nobody watches it.
#[must_use]
pub fn threads_to_share() -> usize {
    if WORKER.get() || BUSY.load(Ordering::Relaxed) == 0 {
        cores()
    } else {
        cores().saturating_sub(for_this_machine()).max(1)
    }
}

/// How many workers [`JobPool::for_this_machine`] has.
fn for_this_machine() -> usize {
    workers_on(cores())
}

/// A worker for each of up to four cores: the interface needs a part of
/// one and goes first (`sue_platform::serve_interface_first`), and a
/// core kept free for it would leave a small computer's brush half of
/// it. With more, one stays free; and at most eight work.
const fn workers_on(cores: usize) -> usize {
    match cores {
        0 => 1,
        1..=4 => cores,
        5..=8 => cores - 1,
        _ => 8,
    }
}

/// Has every worker of every pool run `step` once, before its next job:
/// how the platform tells the system that the interface goes before
/// them. The first step given stays.
pub fn before_first_job(step: fn()) {
    let _ = AT_START.set(step);
}

/// Why a job produced no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobError {
    /// [`JobHandle::cancel`] was called and the job stopped.
    Cancelled,
    /// The job returned an error.
    Failed(String),
    /// The job panicked.
    Panicked(String),
    /// The pool shut down before the job ran.
    Dropped,
}

impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::Failed(message) => write!(f, "failed: {message}"),
            Self::Panicked(message) => write!(f, "crashed: {message}"),
            Self::Dropped => f.write_str("the job pool shut down"),
        }
    }
}

impl std::error::Error for JobError {}

/// What a running job sees.
#[derive(Clone, Debug, Default)]
pub struct JobContext {
    progress: Arc<AtomicU32>,
    cancelled: Arc<AtomicBool>,
}

impl JobContext {
    /// Reports progress from 0 to 1.
    pub fn set_progress(&self, fraction: f32) {
        self.progress
            .store(fraction.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// `true` once the job was cancelled; long jobs should check this and
    /// return an error (any error counts as a clean cancel).
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// How the job ended, from what its work gave.
    fn outcome<T>(&self, result: Result<T, String>) -> Result<T, JobError> {
        match result {
            Ok(value) => {
                self.set_progress(1.0);
                Ok(value)
            }
            Err(_) if self.is_cancelled() => Err(JobError::Cancelled),
            Err(message) => Err(JobError::Failed(message)),
        }
    }
}

/// A job that was submitted.
#[derive(Debug)]
pub struct JobHandle<T> {
    label: String,
    context: JobContext,
    result: Receiver<Result<T, JobError>>,
    done: Option<Result<T, JobError>>,
    /// The work, for a worker that waits for it before another begins it.
    turn: Option<Turn>,
}

impl<T: 'static> JobHandle<T> {
    /// A job done elsewhere, such as by a future on a browser's page:
    /// what it sees, and what to call with its result.
    pub fn elsewhere(
        label: impl Into<String>,
    ) -> (Self, JobContext, impl FnOnce(Result<T, String>) + 'static) {
        let context = JobContext::default();
        let (reply, result) = mpsc::channel();
        let ended = context.clone();
        let handle = Self {
            label: label.into(),
            context: context.clone(),
            result,
            done: None,
            turn: None,
        };
        let tell = move |result| {
            let _ = reply.send(ended.outcome(result));
        };
        (handle, context, tell)
    }
}

impl<T> JobHandle<T> {
    /// The job's label.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Progress from 0 to 1.
    #[must_use]
    pub fn progress(&self) -> f32 {
        f32::from_bits(self.context.progress.load(Ordering::Relaxed))
    }

    /// Asks the job to stop.
    pub fn cancel(&self) {
        self.context.cancelled.store(true, Ordering::Relaxed);
    }

    fn poll(&mut self) {
        if self.done.is_none() {
            match self.result.try_recv() {
                Ok(result) => self.done = Some(result),
                Err(TryRecvError::Disconnected) => self.done = Some(Err(JobError::Dropped)),
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// `true` once a result is waiting.
    pub fn is_finished(&mut self) -> bool {
        self.poll();
        self.done.is_some()
    }

    /// Blocks until the job finishes, or `most` is over. Whether it has.
    pub fn finishes_within(&mut self, most: Duration) -> bool {
        if !self.is_finished() {
            match self.result.recv_timeout(most) {
                Ok(result) => self.done = Some(result),
                Err(RecvTimeoutError::Disconnected) => self.done = Some(Err(JobError::Dropped)),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        self.done.is_some()
    }

    /// The result, if the job finished. Returns it once.
    pub fn try_take(&mut self) -> Option<Result<T, JobError>> {
        self.poll();
        self.done.take()
    }

    /// Blocks until the job finishes. A worker that waits for a job
    /// nobody has begun does it itself: it has nothing better to do, and
    /// jobs that hand out parts of their work to their own pool never
    /// wait for each other, however many there are.
    ///
    /// # Errors
    /// Why the job produced no result.
    pub fn wait(mut self) -> Result<T, JobError> {
        if let Some(done) = self.done.take() {
            return done;
        }
        if let Some(turn) = self.turn.take().filter(|_| WORKER.get()) {
            turn.run();
        }
        self.result.recv().unwrap_or(Err(JobError::Dropped))
    }
}

/// A small pool of worker threads.
#[derive(Debug)]
pub struct JobPool {
    sender: Option<Sender<Turn>>,
    workers: Vec<JoinHandle<()>>,
}

impl JobPool {
    /// A pool with `threads` workers (at least one). Where no thread can
    /// start (a browser, or with `SUE_WORKERS=0`), it is [`Self::inline`]
    /// instead.
    #[must_use]
    pub fn new(threads: usize) -> Self {
        // To see on a computer what it is like in a browser.
        if std::env::var_os("SUE_WORKERS").is_some_and(|count| count == "0") {
            return Self::inline();
        }
        let (sender, receiver) = mpsc::channel::<Turn>();
        let receiver = Arc::new(Mutex::new(receiver));
        let workers = (0..threads.max(1))
            .map(|index| {
                let receiver = Arc::clone(&receiver);
                std::thread::Builder::new()
                    .name(format!("sue-job-{index}"))
                    .spawn(move || {
                        WORKER.set(true);
                        let mut started = false;
                        loop {
                            // Blocks (sleeps) until work arrives or the pool drops.
                            let next = receiver
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .recv();
                            if !started && let Some(step) = AT_START.get() {
                                step();
                                started = true;
                            }
                            match next {
                                Ok(work) => {
                                    BUSY.fetch_add(1, Ordering::Relaxed);
                                    work.run();
                                    BUSY.fetch_sub(1, Ordering::Relaxed);
                                }
                                Err(_) => break,
                            }
                        }
                    })
            })
            .collect::<Result<Vec<_>, _>>();
        let Ok(workers) = workers else {
            return Self::inline();
        };
        Self {
            sender: Some(sender),
            workers,
        }
    }

    /// A pool without threads: each job runs at once on the thread that
    /// spawns it, and its handle is finished when `spawn` returns.
    #[must_use]
    pub fn inline() -> Self {
        Self {
            sender: None,
            workers: Vec::new(),
        }
    }

    /// A pool as large as this computer has use for beside the interface.
    #[must_use]
    pub fn for_this_machine() -> Self {
        Self::new(for_this_machine())
    }

    /// Number of workers.
    #[must_use]
    pub fn threads(&self) -> usize {
        self.workers.len()
    }

    /// Runs `work` on a worker.
    pub fn spawn<T, F>(&self, label: impl Into<String>, work: F) -> JobHandle<T>
    where
        T: Send + 'static,
        F: FnOnce(&JobContext) -> Result<T, String> + Send + 'static,
    {
        let context = JobContext::default();
        let (reply, result) = mpsc::channel();
        let job_context = context.clone();
        let run = Turn::new(Box::new(move || {
            let outcome = if job_context.is_cancelled() {
                Err(JobError::Cancelled)
            } else {
                match catch_unwind(AssertUnwindSafe(|| work(&job_context))) {
                    Ok(result) => job_context.outcome(result),
                    Err(panic) => {
                        let message = panic
                            .downcast_ref::<&str>()
                            .map(|text| (*text).to_owned())
                            .or_else(|| panic.downcast_ref::<String>().cloned())
                            .unwrap_or_else(|| "unknown panic".to_owned());
                        Err(JobError::Panicked(message))
                    }
                }
            };
            // The handle may have been dropped; the result is then unwanted.
            let _ = reply.send(outcome);
        }));
        match &self.sender {
            Some(sender) => {
                let _ = sender.send(run.clone());
            }
            None => run.run(),
        }
        JobHandle {
            label: label.into(),
            context,
            result,
            done: None,
            turn: Some(run),
        }
    }
}

impl Drop for JobPool {
    /// Finishes queued jobs, then stops the workers.
    fn drop(&mut self) {
        self.sender = None;
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shared;

    #[test]
    fn every_worker_takes_the_first_step_once() {
        static STEPS: AtomicU32 = AtomicU32::new(0);
        thread_local! {
            static MINE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        }
        before_first_job(|| {
            STEPS.fetch_add(1, Ordering::Relaxed);
            MINE.set(MINE.get() + 1);
        });
        before_first_job(|| panic!("only the first step counts"));
        let pool = JobPool::new(1);
        for _ in 0..3 {
            assert_eq!(pool.spawn("mine", |_| Ok(MINE.get())).wait(), Ok(1));
        }
        assert!(STEPS.load(Ordering::Relaxed) >= 1);
    }

    #[test]
    fn who_waits_shares_only_with_free_cores() {
        let (say, heard) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        let pool = JobPool::new(1);
        let job = pool.spawn("busy", move |_| {
            say.send(threads_to_share()).unwrap();
            wait.recv().unwrap();
            Ok(())
        });
        // The worker itself may take every core.
        assert_eq!(heard.recv(), Ok(cores()));
        let free = cores().saturating_sub(for_this_machine()).max(1);
        assert_eq!(threads_to_share(), free);
        go.send(()).unwrap();
        assert_eq!(job.wait(), Ok(()));
    }

    /// Jobs that hand out parts of their work and wait for them, as many
    /// as the pool has workers: a part nobody has begun is done by who
    /// waits for it, or all would wait for ever.
    #[test]
    fn jobs_that_wait_for_their_parts_never_hold_each_other_up() {
        let (say, heard) = mpsc::channel();
        std::thread::spawn(move || {
            let pool = Arc::new(JobPool::new(2));
            let together = Arc::new(std::sync::Barrier::new(2));
            let jobs: Vec<_> = (0..2_u32)
                .map(|job| {
                    let (parts, together) = (Arc::clone(&pool), Arc::clone(&together));
                    pool.spawn("whole", move |_| {
                        // Both are under way before either hands out.
                        together.wait();
                        let part = |n: u32| parts.spawn("part", move |_| Ok(job * 10 + n));
                        let given: Vec<_> = (0..3).map(part).collect();
                        let sums = given.into_iter().map(|part| part.wait().unwrap());
                        Ok(sums.sum::<u32>())
                    })
                })
                .collect();
            let sums: Vec<_> = jobs.into_iter().map(JobHandle::wait).collect();
            say.send(sums).unwrap();
        });
        let sums = heard.recv_timeout(Duration::from_secs(20));
        assert_eq!(sums, Ok(vec![Ok(3), Ok(33)]));
    }

    #[test]
    fn jobs_run_report_and_fail_safely() {
        let pool = JobPool::new(2);
        let data = Shared::new((1..=1000_u64).collect::<Vec<_>>());
        let input = data.clone();
        let sum = pool.spawn("sum", move |context| {
            context.set_progress(0.5);
            Ok(input.iter().sum::<u64>())
        });
        assert_eq!(sum.wait(), Ok(500_500));
        let failed = pool.spawn("fail", |_| Err::<(), _>("disk full".to_owned()));
        assert_eq!(failed.wait(), Err(JobError::Failed("disk full".into())));
        let crashed = pool.spawn("crash", |_| -> Result<(), String> { panic!("boom") });
        assert_eq!(crashed.wait(), Err(JobError::Panicked("boom".into())));
        // The pool still works after a panic.
        let mut again = pool.spawn("again", |_| Ok(7));
        let value = loop {
            if let Some(result) = again.try_take() {
                break result;
            }
            std::thread::yield_now();
        };
        assert_eq!(value, Ok(7));
        assert_eq!(data.holders(), 1, "the job released its handle");
    }

    #[test]
    fn a_small_computer_works_with_every_core() {
        let workers: Vec<usize> = (0..=16).map(workers_on).collect();
        assert_eq!(workers, [1, 1, 2, 3, 4, 4, 5, 6, 7, 8, 8, 8, 8, 8, 8, 8, 8]);
    }

    /// Who drops the handle of a job waits for nothing, and it still runs.
    #[test]
    fn a_job_nobody_waits_for_runs_once() {
        let runs = Arc::new(AtomicUsize::new(0));
        let pool = JobPool::new(1);
        for _ in 0..3 {
            let runs = Arc::clone(&runs);
            drop(pool.spawn("alone", move |_| {
                runs.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }));
        }
        drop(pool);
        assert_eq!(runs.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn an_inline_pool_runs_each_job_as_it_is_spawned() {
        let pool = JobPool::inline();
        assert_eq!(pool.threads(), 0);
        let mut job = pool.spawn("sum", |context| {
            context.set_progress(0.5);
            Ok(2 + 2)
        });
        assert!(job.is_finished());
        assert!((job.progress() - 1.0).abs() < f32::EPSILON);
        assert_eq!(job.wait(), Ok(4));
        let failed = pool.spawn::<(), _>("fail", |_| Err("no".to_owned()));
        assert_eq!(failed.wait(), Err(JobError::Failed("no".to_owned())));
    }

    #[test]
    fn a_job_done_elsewhere_reports_like_any_other() {
        let (mut job, context, tell) = JobHandle::elsewhere("page");
        context.set_progress(0.25);
        assert!((job.progress() - 0.25).abs() < f32::EPSILON && !job.is_finished());
        tell(Ok(3));
        assert_eq!(job.wait(), Ok(3));
        let (job, _, tell) = JobHandle::<()>::elsewhere("page");
        job.cancel();
        tell(Err("stopped".to_owned()));
        assert_eq!(job.wait(), Err(JobError::Cancelled));
        let (job, _, tell) = JobHandle::<()>::elsewhere("page");
        drop(tell);
        assert_eq!(job.wait(), Err(JobError::Dropped));
    }

    #[test]
    fn a_job_is_waited_for_no_longer_than_said() {
        let pool = JobPool::new(1);
        let (go, wait) = mpsc::channel::<()>();
        let mut job = pool.spawn("held", move |_| {
            wait.recv().ok();
            Ok(7)
        });
        assert!(!job.finishes_within(Duration::from_millis(5)));
        go.send(()).unwrap();
        assert!(job.finishes_within(Duration::from_secs(60)));
        assert_eq!(job.wait(), Ok(7));
    }

    #[test]
    fn jobs_can_be_cancelled() {
        let pool = JobPool::new(1);
        let (started, wait) = mpsc::channel();
        let job = pool.spawn("long", move |context| {
            started.send(()).ok();
            while !context.is_cancelled() {
                std::thread::yield_now();
            }
            Err::<(), _>("stopped".to_owned())
        });
        wait.recv().unwrap();
        job.cancel();
        assert_eq!(job.wait(), Err(JobError::Cancelled));
        assert!(pool.threads() == 1);
    }
}
