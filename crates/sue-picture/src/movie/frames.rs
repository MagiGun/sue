//! Decoded pictures: a cache with a memory budget, and worker threads
//! that decode what is asked for. Sue Paint's movie layers
//! ([`super`]) and Sue VE's monitors use the same ones.
//!
//! A worker owns one decoder (a decoder stays on the thread that opened
//! it). It takes the newest request only, so a scrub that asks for forty
//! frames in a second decodes the few it can and never falls behind:
//!
//! - **exact** (paused, stepping): it seeks to the key frame before the
//!   frame and reads on to it, or reads straight on when the decoder is a
//!   few frames short of it already;
//! - **fast** (scrubbing): it seeks and decodes the key frame only, which
//!   the monitor shows until the exact frame is there;
//! - **ahead** (playing): it reads on from the frame shown, filling the
//!   cache ahead of the playhead.
//!
//! Every frame decoded on the way goes into the cache, so stepping back
//! and forth costs nothing. The cache keeps frames by source, size and
//! index, and drops the least recently used beyond its budget. A picture
//! a movie holds for longer than one frame (a screen recording, a phone's
//! uneven rate, the end of a file whose sound is longer) is kept once and
//! answers for every frame it covers.
//!
//! An export or a flattened picture must have the exact frame:
//! [`Exact`] answers each question in turn and never drops one.
//!
//! Adapted in spirit from FilmCraft's GOP caches with a shared frame
//! budget (`docs/performance.md`, MEM2 and MEM3, of
//! <https://github.com/storytold/filmcraft>, MIT OR Apache-2.0): one
//! budget for every source, least recently used out first.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sue_core::{EntityId, PixelFormat, RasterTile2D};

use super::kept::Kept;

/// One decoded picture, shared by handle (rule 5): the cache, the
/// canvas, the monitors and the export read the same bytes.
#[derive(Debug)]
pub struct VideoFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Its pixels, none when they do not make a picture of that size.
    tile: Option<RasterTile2D>,
    /// Its index in its source (frames from the start).
    pub index: i64,
    /// Unique per frame made: textures upload again when it changes.
    pub serial: u64,
}

static SERIAL: AtomicU64 = AtomicU64::new(1);

impl VideoFrame {
    /// A frame of `rgba` pixels, `width` by `height`.
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>, index: i64) -> Self {
        Self {
            width,
            height,
            tile: RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, rgba).ok(),
            index,
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Opaque or straight alpha RGBA, row by row.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        self.tile
            .as_ref()
            .and_then(RasterTile2D::bytes)
            .unwrap_or_default()
    }

    /// The same pixels as a layer reads them. A clone shares them.
    #[must_use]
    pub fn tile(&self) -> Option<&RasterTile2D> {
        self.tile.as_ref()
    }

    /// Bytes held.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.rgba().len()
    }
}

/// Which copy of a source a frame is from: its size class (0 full, 1
/// half, 2 quarter, 3 thumbnail) and whether it came from the proxy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Variant {
    /// 0 full size, 1 half, 2 quarter, 3 a thumbnail.
    pub size: u8,
    /// From the proxy file.
    pub proxy: bool,
}

struct Entry {
    frame: Arc<VideoFrame>,
    /// The first frame it no longer answers for.
    until: i64,
    used: u64,
}

/// Decoded frames under one memory budget.
#[derive(Default)]
pub struct FrameCache {
    frames: HashMap<(EntityId, Variant), BTreeMap<i64, Entry>>,
    bytes: usize,
    budget: usize,
    clock: u64,
    /// Frames asked for and found.
    pub hits: u64,
    /// Frames asked for and not found.
    pub misses: u64,
}

impl std::fmt::Debug for FrameCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameCache")
            .field("bytes", &self.bytes)
            .field("budget", &self.budget)
            .finish_non_exhaustive()
    }
}

impl FrameCache {
    /// A cache that holds at most `budget` bytes of pictures.
    #[must_use]
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            ..Self::default()
        }
    }

    /// Bytes held now.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Frames held now.
    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.values().map(BTreeMap::len).sum()
    }

    /// `true` when it holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Changes the budget (dropping frames when it shrank).
    pub fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
        self.trim();
    }

    /// `true` when frame `index` of `source` is held.
    #[must_use]
    pub fn has(&self, source: EntityId, variant: Variant, index: i64) -> bool {
        self.frames
            .get(&(source, variant))
            .and_then(|frames| frames.range(..=index).next_back())
            .is_some_and(|(_, entry)| index < entry.until)
    }

    /// Frame `index`, if held.
    pub fn get(
        &mut self,
        source: EntityId,
        variant: Variant,
        index: i64,
    ) -> Option<Arc<VideoFrame>> {
        self.clock += 1;
        let clock = self.clock;
        let found = self
            .frames
            .get_mut(&(source, variant))
            .and_then(|frames| frames.range_mut(..=index).next_back())
            .filter(|(_, entry)| index < entry.until)
            .map(|(_, entry)| {
                entry.used = clock;
                Arc::clone(&entry.frame)
            });
        if found.is_some() {
            self.hits += 1;
        } else {
            self.misses += 1;
        }
        found
    }

    /// The held frame nearest `index` at or before it (else the nearest
    /// after it), for a monitor to show while the exact one decodes.
    pub fn nearest(
        &mut self,
        source: EntityId,
        variant: Variant,
        index: i64,
    ) -> Option<Arc<VideoFrame>> {
        let frames = self.frames.get(&(source, variant))?;
        let before = frames.range(..=index).next_back();
        let after = frames.range(index..).next();
        let entry = before.or(after)?;
        Some(Arc::clone(&entry.1.frame))
    }

    /// Keeps `frame` for the one frame it is.
    pub fn put(&mut self, source: EntityId, variant: Variant, frame: Arc<VideoFrame>) {
        let index = frame.index;
        self.put_for(source, variant, frame, index..index.saturating_add(1));
    }

    /// Keeps `frame` for every frame in `covers`.
    pub fn put_for(
        &mut self,
        source: EntityId,
        variant: Variant,
        frame: Arc<VideoFrame>,
        covers: std::ops::Range<i64>,
    ) {
        self.clock += 1;
        let bytes = frame.bytes();
        let old = self.frames.entry((source, variant)).or_default().insert(
            covers.start,
            Entry {
                frame,
                until: covers.end,
                used: self.clock,
            },
        );
        self.bytes += bytes;
        if let Some(old) = old {
            self.bytes -= old.frame.bytes();
        }
        self.trim();
    }

    /// The picture kept for frame `index` still shows until frame `until`.
    fn hold(&mut self, source: EntityId, variant: Variant, index: i64, until: i64) {
        if let Some(entry) = self
            .frames
            .get_mut(&(source, variant))
            .and_then(|frames| frames.get_mut(&index))
        {
            entry.until = entry.until.max(until);
        }
    }

    /// Forgets every frame of `source`.
    pub fn forget(&mut self, source: EntityId) {
        let keys: Vec<(EntityId, Variant)> = self
            .frames
            .keys()
            .filter(|(id, _)| *id == source)
            .copied()
            .collect();
        for key in keys {
            if let Some(frames) = self.frames.remove(&key) {
                self.bytes -= frames
                    .values()
                    .map(|entry| entry.frame.bytes())
                    .sum::<usize>();
            }
        }
    }

    // One picture always stays, however large: it is the one asked for.
    fn trim(&mut self) {
        while self.bytes > self.budget && self.len() > 1 {
            let oldest = self
                .frames
                .iter()
                .flat_map(|(key, frames)| {
                    frames
                        .iter()
                        .map(move |(index, entry)| (entry.used, *key, *index))
                })
                .min_by_key(|(used, _, _)| *used);
            let Some((_, key, index)) = oldest else {
                break;
            };
            if let Some(entry) = self
                .frames
                .get_mut(&key)
                .and_then(|frames| frames.remove(&index))
            {
                self.bytes -= entry.frame.bytes();
            }
        }
    }
}

/// The cache, shared with the workers.
pub type SharedCache = Arc<Mutex<FrameCache>>;

/// Locks the cache; a worker that panicked holding it leaves it usable.
pub fn lock(cache: &SharedCache) -> std::sync::MutexGuard<'_, FrameCache> {
    cache.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A movie a worker decodes.
#[derive(Clone, Debug, PartialEq)]
pub struct Movie {
    /// The source entity.
    pub id: EntityId,
    /// The file to read (the original, or its proxy).
    pub path: PathBuf,
    /// Its frame rate as numerator and denominator.
    pub rate: (u32, u32),
    /// The size to decode at.
    pub size: (u32, u32),
    /// Which copy this is.
    pub variant: Variant,
    /// Decode on the graphics card when it can.
    pub hardware: bool,
    /// The movie's bytes when `path` is Sue's own copy of them, written
    /// when a decoder first needs it.
    pub kept: Option<Arc<Kept>>,
}

impl Movie {
    /// One frame's length in 100 nanosecond units.
    #[must_use]
    pub fn frame_ticks(&self) -> f64 {
        let (numerator, denominator) = self.rate;
        if numerator == 0 {
            return 10_000_000.0 / 30.0;
        }
        10_000_000.0 * f64::from(denominator) / f64::from(numerator)
    }

    /// The index of the frame showing at `ticks` (100 ns).
    #[must_use]
    pub fn index_at(&self, ticks: i64) -> i64 {
        ((ticks as f64 + 1.0) / self.frame_ticks()).floor() as i64
    }

    /// The index of a decoded picture that starts at `ticks`. Files round
    /// their times (a QuickTime clock of 600 a second at 23.976), so the
    /// nearest frame is the one meant.
    fn index_of(&self, ticks: i64) -> i64 {
        ((ticks as f64 / self.frame_ticks()).round() as i64).max(0)
    }

    /// When frame `index` starts.
    #[must_use]
    pub fn ticks_of(&self, index: i64) -> i64 {
        (index as f64 * self.frame_ticks()).round() as i64
    }
}

/// What a monitor wants of a worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    /// The frame.
    pub index: i64,
    /// The exact frame (else the key frame before it will do).
    pub exact: bool,
    /// Frames after it to decode too (playing).
    pub ahead: u32,
}

/// How a worker is doing, for the monitors and the measurements.
#[derive(Debug)]
pub struct WorkerStats {
    /// Frames decoded.
    pub decoded: AtomicU64,
    /// Seeks made.
    pub seeks: AtomicU64,
    /// Decoding on the graphics card.
    pub hardware: AtomicBool,
    /// The last error, if decoding failed.
    pub error: Mutex<Option<String>>,
    /// The last frame asked for that the file does not have.
    lost: AtomicI64,
    /// The last request it is done with.
    answered: AtomicU64,
}

impl Default for WorkerStats {
    fn default() -> Self {
        Self {
            decoded: AtomicU64::new(0),
            seeks: AtomicU64::new(0),
            hardware: AtomicBool::new(false),
            error: Mutex::new(None),
            lost: AtomicI64::new(-1),
            answered: AtomicU64::new(0),
        }
    }
}

impl WorkerStats {
    fn fail(&self, why: String) {
        *self.error.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
    }
}

/// A worker thread decoding one movie.
#[derive(Debug)]
pub struct Worker {
    movie: Movie,
    to: Sender<(u64, Want)>,
    last: Option<Want>,
    asked: u64,
    /// How it is doing.
    pub stats: Arc<WorkerStats>,
}

impl Worker {
    /// Starts a worker for `movie`, decoding into `cache`.
    #[must_use]
    pub fn start(movie: Movie, cache: SharedCache) -> Self {
        let (to, from) = std::sync::mpsc::channel();
        let stats = Arc::new(WorkerStats::default());
        let thread_stats = Arc::clone(&stats);
        let thread_movie = movie.clone();
        let spawned = std::thread::Builder::new()
            .name("sue-movie".to_owned())
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(&thread_movie, &cache, &from, &thread_stats);
                }));
                if outcome.is_err() {
                    thread_stats.fail(STOPPED.to_owned());
                    thread_stats.answered.store(u64::MAX, Ordering::Release);
                }
            });
        if let Err(error) = spawned {
            stats.fail(error.to_string());
        }
        Self {
            movie,
            to,
            last: None,
            asked: 0,
            stats,
        }
    }

    /// The movie it decodes.
    #[must_use]
    pub fn movie(&self) -> &Movie {
        &self.movie
    }

    /// Asks for a frame (nothing is sent when the same was asked last).
    pub fn want(&mut self, want: Want) {
        if self.last == Some(want) {
            return;
        }
        self.again(want);
    }

    /// Asks for a frame even when the same was asked last (it was decoded
    /// and dropped since).
    pub fn again(&mut self, want: Want) {
        self.last = Some(want);
        self.asked += 1;
        if self.to.send((self.asked, want)).is_err() {
            self.stats.answered.store(u64::MAX, Ordering::Release);
        }
    }

    /// `true` while it works on what was asked last.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.stats.answered.load(Ordering::Acquire) < self.asked
    }

    /// `true` when the file turned out not to have frame `index`: asking
    /// for it again is no use.
    #[must_use]
    pub fn lacks(&self, index: i64) -> bool {
        self.stats.lost.load(Ordering::Relaxed) == index
    }

    /// The last error, if decoding failed.
    #[must_use]
    pub fn error(&self) -> Option<String> {
        self.stats
            .error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

const STOPPED: &str = "the decoder stopped";

/// How far ahead of the decoder a frame may be and still be read to
/// rather than seeked to.
const READ_ON: i64 = 24;

/// How long the decoder of a kept movie stays open with nothing asked of
/// it. It holds memory of its own, and the file.
const IDLE: Duration = Duration::from_secs(20);

/// What one step of a [`Reader`] did.
enum Step {
    /// It decoded a picture; `true` right after a seek (a key frame).
    Read(bool),
    /// The file has nothing more that way.
    End,
    /// Decoding failed.
    Failed(String),
}

/// A decoder and where it stands.
struct Reader<'a> {
    movie: &'a Movie,
    decoder: Option<sue_platform::video::VideoDecoder>,
    /// The index of the last frame read: the decoder sits just after it.
    position: Option<i64>,
    /// The frame the last seek was for: the decoder reads on to it from
    /// the key frame, however far that is.
    seeked_for: Option<i64>,
    begin: Begin,
    rgba: Vec<u8>,
}

/// Where the pictures of a movie begin. A few files start late, and then
/// their first picture stands for the frames before it. The system's
/// decoder may also skip the first pictures after a seek when the
/// computer is busy, which looks the same. Only what happens every time
/// is believed.
#[derive(Debug, Default)]
struct Begin {
    known: Option<i64>,
    tries: u8,
}

impl Begin {
    /// `true` when the first picture after a seek to `target` came too
    /// late to be believed yet: open the file again and look once more.
    fn doubts(&mut self, index: i64, target: i64) -> bool {
        if index <= target || self.known.is_some_and(|known| index <= known) {
            self.tries = 0;
            return false;
        }
        self.tries += 1;
        if self.tries <= 2 {
            return true;
        }
        self.tries = 0;
        self.known = Some(index);
        false
    }
}

impl<'a> Reader<'a> {
    fn new(movie: &'a Movie) -> Self {
        Self {
            movie,
            decoder: None,
            position: None,
            seeked_for: None,
            begin: Begin::default(),
            rgba: Vec::new(),
        }
    }

    fn close(&mut self) {
        self.decoder = None;
        self.position = None;
        self.seeked_for = None;
        self.rgba = Vec::new();
    }

    /// Decodes one picture on the way to frame `target`, into `cache`.
    fn step(&mut self, target: i64, cache: &SharedCache, stats: &WorkerStats) -> Step {
        let movie = self.movie;
        if self.decoder.is_none() {
            let opened = movie
                .kept
                .as_ref()
                .map_or(Ok(()), |kept| kept.write())
                .and_then(|()| {
                    sue_platform::video::VideoDecoder::open(
                        &movie.path,
                        Some(movie.size),
                        movie.hardware,
                    )
                    .map_err(|error| error.to_string())
                });
            match opened {
                Ok(opened) => {
                    stats.hardware.store(opened.hardware(), Ordering::Relaxed);
                    self.decoder = Some(opened);
                }
                Err(error) => return Step::Failed(error),
            }
        }
        let Some(decoder) = self.decoder.as_mut() else {
            return Step::End;
        };
        // While the playhead is dragged the target moves on every few
        // milliseconds. Starting over at the key frame each time would
        // never arrive.
        let before = self.position.filter(|at| {
            *at < target
                && (target - at <= READ_ON
                    || self.seeked_for.is_some_and(|aim| target - aim <= READ_ON))
        });
        if before.is_none() {
            self.position = None;
            if let Err(error) = decoder.seek(movie.ticks_of(target)) {
                return Step::Failed(error.to_string());
            }
            stats.seeks.fetch_add(1, Ordering::Relaxed);
        }
        if self
            .seeked_for
            .is_none_or(|aim| before.is_none() || aim < target)
        {
            self.seeked_for = Some(target);
        }
        match decoder.next_frame(&mut self.rgba) {
            Ok(Some(frame)) => {
                stats.decoded.fetch_add(1, Ordering::Relaxed);
                let index = movie.index_of(frame.time);
                if before.is_none() && self.begin.doubts(index, target) {
                    self.close();
                    return self.step(target, cache, stats);
                }
                let until = movie
                    .index_of(frame.time.saturating_add(frame.duration.max(0)))
                    .max(index + 1);
                // A movie may begin after its start: its first picture
                // stands for the frames before it.
                let from = if before.is_none() {
                    index.min(target)
                } else {
                    index
                };
                let (width, height) = decoder.size();
                let picture = Arc::new(VideoFrame::new(
                    width,
                    height,
                    std::mem::take(&mut self.rgba),
                    index,
                ));
                let mut cache = lock(cache);
                if let Some(before) = before {
                    cache.hold(movie.id, movie.variant, before, index);
                }
                cache.put_for(movie.id, movie.variant, picture, from..until);
                self.position = Some(from);
                Step::Read(before.is_none())
            }
            Ok(None) => {
                if let Some(before) = before {
                    lock(cache).hold(movie.id, movie.variant, before, i64::MAX);
                }
                self.position = None;
                Step::End
            }
            Err(error) => {
                self.position = None;
                Step::Failed(error.to_string())
            }
        }
    }
}

/// `true` when nothing holds the bytes of a kept movie any more.
fn gone(movie: &Movie) -> bool {
    movie.kept.as_ref().is_some_and(|kept| kept.gone())
}

fn run(movie: &Movie, cache: &SharedCache, from: &Receiver<(u64, Want)>, stats: &WorkerStats) {
    let mut reader = Reader::new(movie);
    let mut job: Option<(u64, Want)> = None;
    let mut failed = false;
    loop {
        if job.is_none() {
            let next = if movie.kept.is_some() {
                from.recv_timeout(IDLE)
            } else {
                from.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(want) => job = Some(want),
                Err(RecvTimeoutError::Timeout) => {
                    reader.close();
                    if gone(movie) {
                        lock(cache).forget(movie.id);
                        if let Some(kept) = &movie.kept {
                            kept.remove();
                        }
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        loop {
            match from.try_recv() {
                Ok(want) => job = Some(want),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        let Some((asked, want)) = job else { continue };
        let done = || stats.answered.store(asked, Ordering::Release);
        if failed {
            done();
            job = None;
            continue;
        }
        // The first frame of the request not held yet.
        let missing = {
            let cache = lock(cache);
            let last = want.index + i64::from(want.ahead);
            (want.index..=last).find(|index| !cache.has(movie.id, movie.variant, *index))
        };
        let Some(target) = missing else {
            done();
            job = None;
            continue;
        };
        // Decode one frame, keep it, and look at the requests again.
        match reader.step(target, cache, stats) {
            // A fast request is answered by the key frame itself.
            Step::Read(key) => {
                if key && !want.exact {
                    done();
                    job = None;
                }
            }
            // The end: nothing more to decode this way.
            Step::End => {
                if !lock(cache).has(movie.id, movie.variant, target) {
                    stats.lost.store(target, Ordering::Relaxed);
                }
                done();
                job = None;
            }
            Step::Failed(error) => {
                failed = reader.decoder.is_none();
                stats.fail(error);
                done();
                job = None;
            }
        }
    }
}

type Question = (i64, Sender<Result<Arc<VideoFrame>, String>>);

/// A thread that answers with exact frames, one question after another,
/// from a decoder of its own: an export never moves the canvas's decoder
/// and two exports never drop each other's frame. It ends by itself once
/// nobody asked for a while.
#[derive(Clone, Debug)]
pub struct Exact {
    to: Sender<Question>,
}

impl Exact {
    /// Starts one for `movie`, keeping at most `budget` bytes of pictures.
    #[must_use]
    pub fn start(movie: Movie, budget: usize) -> Self {
        let (to, from) = std::sync::mpsc::channel::<Question>();
        let _ = std::thread::Builder::new()
            .name("sue-movie-exact".to_owned())
            .spawn(move || {
                let cache: SharedCache = Arc::new(Mutex::new(FrameCache::new(budget)));
                let stats = WorkerStats::default();
                let mut reader = Reader::new(&movie);
                while let Ok((index, answer)) = from.recv_timeout(IDLE) {
                    let _ = answer.send(find(&mut reader, index, &cache, &stats));
                }
            });
        Self { to }
    }

    /// Frame `index`, however long it takes. `None` when the thread is
    /// gone (idle for a while): start another.
    #[must_use]
    pub fn frame(&self, index: i64) -> Option<Result<Arc<VideoFrame>, String>> {
        let (answer, from) = std::sync::mpsc::channel();
        self.to.send((index, answer)).ok()?;
        from.recv().ok()
    }
}

fn find(
    reader: &mut Reader<'_>,
    index: i64,
    cache: &SharedCache,
    stats: &WorkerStats,
) -> Result<Arc<VideoFrame>, String> {
    loop {
        let (id, variant) = (reader.movie.id, reader.movie.variant);
        if let Some(frame) = lock(cache).get(id, variant, index) {
            return Ok(frame);
        }
        match reader.step(index, cache, stats) {
            Step::Read(_) => {}
            Step::End => {
                return lock(cache)
                    .get(id, variant, index)
                    .ok_or_else(|| "the movie has no picture there".to_owned());
            }
            Step::Failed(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(index: i64, bytes: u32) -> Arc<VideoFrame> {
        Arc::new(VideoFrame::new(
            bytes / 4,
            1,
            vec![0; bytes as usize],
            index,
        ))
    }

    #[test]
    fn the_cache_keeps_its_budget_and_drops_the_least_used_first() {
        let id = EntityId::new();
        let full = Variant {
            size: 0,
            proxy: false,
        };
        let mut cache = FrameCache::new(100);
        for index in 0..5 {
            cache.put(id, full, frame(index, 32));
        }
        assert_eq!(cache.len(), 3);
        assert!(cache.bytes() <= 100);
        assert!(!cache.has(id, full, 0) && !cache.has(id, full, 1));
        // Use 2: then 3 is the oldest and goes next.
        assert!(cache.get(id, full, 2).is_some());
        cache.put(id, full, frame(9, 32));
        assert!(cache.has(id, full, 2) && !cache.has(id, full, 3));
        // The nearest earlier frame stands in for one not decoded.
        assert_eq!(cache.nearest(id, full, 8).unwrap().index, 4);
        assert_eq!(cache.nearest(id, full, 1).unwrap().index, 2);
        cache.forget(id);
        assert!(cache.is_empty() && cache.bytes() == 0);
        // One picture stays even beyond the budget.
        cache.put(id, full, frame(0, 400));
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn a_held_picture_is_kept_once_for_every_frame_it_covers() {
        let id = EntityId::new();
        let full = Variant {
            size: 0,
            proxy: false,
        };
        let mut cache = FrameCache::new(1000);
        cache.put_for(id, full, frame(4, 32), 4..7);
        assert!(!cache.has(id, full, 3) && !cache.has(id, full, 7));
        assert_eq!(cache.get(id, full, 6).unwrap().index, 4);
        assert_eq!(cache.bytes(), 32);
        cache.hold(id, full, 4, i64::MAX);
        assert!(cache.has(id, full, 90_000));
    }

    #[test]
    fn a_late_first_picture_is_believed_when_it_comes_every_time() {
        let mut begin = Begin::default();
        // The key frame before the target: nothing to doubt.
        assert!(!begin.doubts(24, 30));
        // Skipped under load, there the second time.
        assert!(begin.doubts(4, 0));
        assert!(!begin.doubts(0, 0));
        assert_eq!(begin.known, None);
        // A movie that really starts at frame 5: asked three times, once.
        assert!(begin.doubts(5, 0) && begin.doubts(5, 0));
        assert!(!begin.doubts(5, 0));
        assert!(!begin.doubts(5, 2));
        // Later than that is doubted again.
        assert!(begin.doubts(9, 0));
    }

    #[test]
    fn frame_times_and_indices_agree_at_ntsc_rates() {
        let movie = Movie {
            id: EntityId::new(),
            path: PathBuf::new(),
            rate: (30_000, 1001),
            size: (2, 2),
            variant: Variant {
                size: 0,
                proxy: false,
            },
            hardware: false,
            kept: None,
        };
        for index in [0, 1, 29, 30, 1799, 107_892] {
            assert_eq!(movie.index_at(movie.ticks_of(index)), index);
            assert_eq!(movie.index_at(movie.ticks_of(index) + 3), index);
            // A file's clock of 600 a second puts a frame up to 1/1200 s off.
            assert_eq!(movie.index_of(movie.ticks_of(index) - 8000), index);
            assert_eq!(movie.index_of(movie.ticks_of(index) + 8000), index);
        }
    }
}
