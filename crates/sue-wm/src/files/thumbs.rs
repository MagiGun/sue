//! Small pictures of files for the browser's cards, made in the
//! background and kept while the file stays the same.
//!
//! A `.sue` file that holds a preview (its `THMB` part, which every
//! save of a project writes) is shown from that: the file's chunk frames
//! are read and the preview fetched, and nothing of the document (its
//! `ARNA` or `PIXL`) is read at all. Any other file goes to the
//! [`Thumbnailer`] of the studio whose work it is
//! ([`crate::SueApplet::thumbnail`]); without one, Sue reads the picture
//! formats it knows by itself.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sue_core::clock::Instant;
use sue_core::{JobContext, JobHandle, JobPool, RasterTile2D};
use sue_platform::fs::Metadata;

use crate::AppletId;

/// A picture made small for a card: RGBA8, laid over white.
#[derive(Clone, Debug)]
pub struct Thumb {
    /// Width and height in pixels.
    pub size: [u32; 2],
    /// The pixels, four bytes each.
    pub pixels: Vec<u8>,
    /// The size in pixels of the picture it was made from, when that was
    /// read on the way (a `.sue` file's preview does not tell it).
    pub source: Option<[u32; 2]>,
}

/// The work a studio does to make a [`Thumb`] of a file: given the file,
/// its bytes, the longest side wanted and the background job it runs in.
type Make = dyn Fn(&Path, &[u8], u32, &JobContext) -> Option<Thumb> + Send + Sync;

/// A file or an in-memory document. A studio can seek over unrelated
/// chunks and layers instead of loading the whole file to make a card.
pub trait ThumbnailInput: Read + Seek {}
impl<R: Read + Seek> ThumbnailInput for R {}

type ReadThumb =
    dyn Fn(&Path, &mut dyn ThumbnailInput, u32, &JobContext) -> Option<Thumb> + Send + Sync;

#[derive(Clone)]
enum Maker {
    Bytes(Arc<Make>),
    Reader(Arc<ReadThumb>),
}

/// How a studio turns one of its files into a [`Thumb`], in the
/// background. Cloning it is cheap.
#[derive(Clone)]
pub struct Thumbnailer(Maker);

impl Thumbnailer {
    /// A thumbnailer that runs `make`.
    pub fn new(
        make: impl Fn(&Path, &[u8], u32, &JobContext) -> Option<Thumb> + Send + Sync + 'static,
    ) -> Self {
        Self(Maker::Bytes(Arc::new(make)))
    }

    /// A maker that can fetch just the parts of a file it needs.
    pub fn from_reader(
        make: impl Fn(&Path, &mut dyn ThumbnailInput, u32, &JobContext) -> Option<Thumb>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self(Maker::Reader(Arc::new(make)))
    }

    /// The thumbnail of `path`, whose bytes are `bytes`, at most `side`
    /// pixels on its long edge.
    #[must_use]
    pub fn make(&self, path: &Path, bytes: &[u8], side: u32, job: &JobContext) -> Option<Thumb> {
        match &self.0 {
            Maker::Bytes(make) => make(path, bytes, side, job),
            Maker::Reader(make) => make(path, &mut std::io::Cursor::new(bytes), side, job),
        }
    }
}

impl std::fmt::Debug for Thumbnailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Thumbnailer")
    }
}

/// How many pixels a card's picture has on its long edge.
pub const SIDE: u32 = 256;

// A card occupies at most 256 KiB. Keep two pages plus a little
// backtracking, and never submit more than a page and a few new cards.
const KEEP: usize = 32;
const PENDING: usize = 16;
const RECHECK: Duration = Duration::from_millis(500);

#[derive(Debug)]
struct Pending {
    file: Metadata,
    studio: Option<AppletId>,
    job: JobHandle<Thumb>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.job.cancel();
    }
}

#[derive(Debug)]
struct Cached {
    file: Metadata,
    studio: Option<AppletId>,
    revision: u64,
    thumb: Option<Thumb>,
    checked: Instant,
    seen: Instant,
}

/// Thumbnails, made in the background.
#[derive(Debug, Default)]
pub struct Thumbs {
    // Drop (cancel) outstanding work before the pool joins its worker.
    jobs: HashMap<PathBuf, Pending>,
    pool: Option<JobPool>,
    done: HashMap<PathBuf, Cached>,
    revision: u64,
    /// What turns a file without a preview of its own into a picture,
    /// when no studio's own maker is known for it.
    maker: Option<Thumbnailer>,
    /// Each studio's own maker, for its work.
    makers: HashMap<AppletId, Thumbnailer>,
}

/// When `path` last changed, in seconds since 1970 (0: unknown).
#[must_use]
pub fn stamp(path: &Path) -> u64 {
    sue_platform::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified())
        .and_then(|time| time.duration_since(sue_platform::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs())
}

impl Thumbs {
    /// Thumbnails that `maker` makes, for files without a preview of their
    /// own.
    #[must_use]
    pub fn new(maker: Option<Thumbnailer>) -> Self {
        Self {
            maker,
            ..Self::default()
        }
    }

    /// Hands `studio`'s work to `maker` (the studio's
    /// [`crate::SueApplet::thumbnail`]) instead of the maker of
    /// [`Self::new`].
    pub fn set_maker(&mut self, studio: AppletId, maker: Thumbnailer) {
        self.makers.insert(studio, maker);
    }

    /// The thumbnail of `path` and its texture revision, starting it
    /// in the background if it is new or changed.
    pub fn get(&mut self, path: &Path) -> Option<(u64, &Thumb)> {
        self.get_for(path, None)
    }

    /// The thumbnail of `path`, the work of `studio` when that is known,
    /// and its texture revision, starting it in the background if
    /// it is new or changed. The studio's own maker makes it, if it has
    /// one ([`Self::set_maker`]).
    pub fn get_for(&mut self, path: &Path, studio: Option<&AppletId>) -> Option<(u64, &Thumb)> {
        let now = Instant::now();
        let file = self
            .jobs
            .get(path)
            .map(|pending| pending.file)
            .or_else(|| {
                self.done
                    .get(path)
                    .filter(|cached| now.duration_since(cached.checked) < RECHECK)
                    .map(|cached| cached.file)
            })
            .or_else(|| sue_platform::fs::metadata(path).ok());
        self.lookup(path, studio, file, now)
    }

    /// As [`Self::get_for`], reusing the directory entry already checked
    /// for the card. A missing file also cancels its outstanding work.
    pub fn get_for_metadata(
        &mut self,
        path: &Path,
        studio: Option<&AppletId>,
        file: Option<Metadata>,
    ) -> Option<(u64, &Thumb)> {
        self.lookup(path, studio, file, Instant::now())
    }

    fn lookup(
        &mut self,
        path: &Path,
        studio: Option<&AppletId>,
        file: Option<Metadata>,
        now: Instant,
    ) -> Option<(u64, &Thumb)> {
        let studio = studio.filter(|id| self.makers.contains_key(*id));
        let file = file.filter(Metadata::is_file);
        if let Some(pending) = self.jobs.get(path) {
            if file == Some(pending.file) && (studio.is_none() || studio == pending.studio.as_ref())
            {
                return None;
            }
            self.jobs.remove(path);
        }
        let Some(file) = file else {
            self.done.remove(path);
            return None;
        };
        let fresh = self.done.get(path).is_some_and(|cached| {
            cached.file == file && (studio.is_none() || studio == cached.studio.as_ref())
        });
        if fresh {
            let cached = self.done.get_mut(path)?;
            cached.seen = now;
            if now.duration_since(cached.checked) >= RECHECK {
                cached.checked = now;
            }
            return Some((cached.revision, cached.thumb.as_ref()?));
        }
        if self.jobs.len() >= PENDING {
            return None;
        }
        let old = self.done.remove(path);
        let studio = studio
            .cloned()
            .or_else(|| old.and_then(|cached| cached.studio));
        let maker = studio
            .as_ref()
            .and_then(|id| self.makers.get(id))
            .or(self.maker.as_ref())
            .cloned();
        let pool = self.pool.get_or_insert_with(|| JobPool::new(1));
        let source = path.to_path_buf();
        let job = pool.spawn(tr!("start-thumbnail"), move |job| {
            thumbnail(&source, maker.as_ref(), SIDE, job).ok_or_else(String::new)
        });
        self.jobs
            .insert(path.to_path_buf(), Pending { file, studio, job });
        None
    }

    /// Returns `true` while work remains or a card just changed. Sue START
    /// polls after drawing, so even the last result needs one more frame.
    pub fn poll(&mut self) -> bool {
        let mut finished = Vec::new();
        for (path, pending) in &mut self.jobs {
            if let Some(result) = pending.job.try_take() {
                finished.push((path.clone(), result.ok()));
            }
        }
        let redraw = !finished.is_empty();
        for (path, thumb) in finished {
            let Some(pending) = self.jobs.remove(&path) else {
                continue;
            };
            // A save can replace the file while the worker holds the old one.
            // Recheck the full timestamp and length before publishing pixels.
            let file = sue_platform::fs::metadata(&path)
                .ok()
                .filter(Metadata::is_file);
            let now = Instant::now();
            if file != Some(pending.file) {
                self.lookup(&path, pending.studio.as_ref(), file, now);
                continue;
            }
            if self.done.len() >= KEEP
                && let Some(old) = self
                    .done
                    .iter()
                    .min_by_key(|(_, cached)| cached.seen)
                    .map(|(old, _)| old.clone())
            {
                self.done.remove(&old);
            }
            self.revision = self.revision.wrapping_add(1).max(1);
            let thumb = thumb.filter(|thumb| {
                let [w, h] = thumb.size;
                (1..=SIDE).contains(&w)
                    && (1..=SIDE).contains(&h)
                    && thumb.pixels.len() == (w * h * 4) as usize
            });
            self.done.insert(
                path,
                Cached {
                    file: pending.file,
                    studio: pending.studio.clone(),
                    revision: self.revision,
                    thumb,
                    checked: now,
                    seen: now,
                },
            );
        }
        redraw || !self.jobs.is_empty()
    }

    /// Forgets every thumbnail made, so each is made again when shown.
    pub fn clear(&mut self) {
        self.jobs.clear();
        self.done.clear();
    }
}

/// The thumbnail of `path`: the preview a `.sue` file holds, else what
/// `maker` makes of it, else the picture Sue reads by itself.
fn thumbnail(
    path: &Path,
    maker: Option<&Thumbnailer>,
    side: u32,
    job: &JobContext,
) -> Option<Thumb> {
    if job.is_cancelled() {
        return None;
    }
    let mut input = sue_platform::fs::open(path).ok()?;
    let mut head = [0; 8];
    if input.read_exact(&mut head).is_ok() && sue_core::SueFile::sniff(&head) {
        let thumb = preview_from(&mut input, side);
        if thumb.is_some() || maker.is_none() {
            return thumb;
        }
    }
    if job.is_cancelled() {
        return None;
    }
    input.rewind().ok()?;
    match maker.map(|maker| &maker.0) {
        Some(Maker::Reader(read)) => read(path, &mut input, side, job),
        Some(Maker::Bytes(make)) => make(path, &read_bytes(&mut input, job)?, side, job),
        None => {
            let bytes = read_bytes(&mut input, job)?;
            if !sue_io::picture_ops::thumbnail_fits(path, &bytes, PHOTO_PIXELS) {
                return None;
            }
            let tile = sue_io::picture_ops::read_picture(path, &bytes).ok()?;
            Some(shrink(&tile, side))
        }
    }
}

/// Maximum decoded area for a card which must use a full photo decoder.
/// At 24 megapixels, one RGBA image alone occupies about 96 MB.
pub const PHOTO_PIXELS: u64 = 24 * 1024 * 1024;

/// Load a file for a codec which needs all its bytes. A gallery must
/// not read a multi-gigabyte document to fill a placeholder.
pub fn read_bytes(input: &mut dyn ThumbnailInput, job: &JobContext) -> Option<Vec<u8>> {
    let len = input.seek(SeekFrom::End(0)).ok()?;
    if len > 64 << 20 || job.is_cancelled() {
        return None;
    }
    input.rewind().ok()?;
    let mut bytes = vec![0; len as usize];
    for block in bytes.chunks_mut(256 << 10) {
        if job.is_cancelled() {
            return None;
        }
        input.read_exact(block).ok()?;
    }
    Some(bytes)
}

/// The preview a `.sue` file's `THMB` part holds (PNG or JPEG XL bytes),
/// made at most `side` on its long edge. `None` for any other file, a
/// file without one, or one that cannot be read; nothing else of the
/// document is decoded.
#[must_use]
pub fn preview(bytes: &[u8], side: u32) -> Option<Thumb> {
    if !sue_core::SueFile::sniff(bytes) {
        return None;
    }
    preview_from(&mut std::io::Cursor::new(bytes), side)
}

/// The preview a `.sue` file's `THMB` part holds, read from `input`: the
/// header, the frame of each chunk and the preview, and nothing else.
/// `None` as for [`preview`].
pub fn preview_from<R: std::io::Read + std::io::Seek>(input: &mut R, side: u32) -> Option<Thumb> {
    let directory = sue_core::SueFile::scan(input).ok()?;
    let entry = directory.chunk(sue_core::file::THUMBNAIL)?;
    if entry.len > 8 << 20 {
        return None;
    }
    let chunk = sue_core::file::Directory::read(input, entry).ok()?;
    let name = if chunk.payload.starts_with(b"\x89PNG") {
        "preview.png"
    } else {
        "preview.jxl"
    };
    let path = Path::new(name);
    if !sue_io::picture_ops::thumbnail_fits(path, &chunk.payload, 4 << 20) {
        return None;
    }
    let tile = sue_io::picture_ops::read_picture(path, &chunk.payload).ok()?;
    // The preview is smaller than the picture it shows.
    Some(Thumb {
        source: None,
        ..shrink(&tile, side)
    })
}

/// `tile` box-filtered down to at most `side` on its long edge, over
/// white. Convert gray and float samples only where the filter reads.
#[must_use]
pub fn shrink(tile: &RasterTile2D, side: u32) -> Thumb {
    let (width, height) = (tile.width().max(1), tile.height().max(1));
    let scale = (side as f32 / width.max(height) as f32).min(1.0);
    let (w, h) = (
        ((width as f32 * scale).round() as u32).max(1),
        ((height as f32 * scale).round() as u32).max(1),
    );
    let bytes = tile.bytes().unwrap_or(&[]);
    let floats = tile.f32_samples().unwrap_or(&[]);
    let sample = |index: usize| -> Option<[u8; 4]> {
        match tile.format() {
            sue_core::PixelFormat::Rgba8 => bytes.get(index * 4..index * 4 + 4)?.try_into().ok(),
            sue_core::PixelFormat::Gray8 => {
                let gray = *bytes.get(index)?;
                Some([gray, gray, gray, 255])
            }
            sue_core::PixelFormat::RgbaF32 => {
                let rgba: [f32; 4] = floats.get(index * 4..index * 4 + 4)?.try_into().ok()?;
                Some(rgba.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8))
            }
        }
    };
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let (y0, y1) = (
            y * height / h,
            ((y + 1) * height / h).max(y * height / h + 1),
        );
        for x in 0..w {
            let (x0, x1) = (x * width / w, ((x + 1) * width / w).max(x * width / w + 1));
            let mut sum = [0_u64; 4];
            let mut count = 0_u64;
            // At most a 4 by 4 sample of the box, so big pictures stay quick.
            let step_y = ((y1 - y0) / 4).max(1);
            let step_x = ((x1 - x0) / 4).max(1);
            for sy in (y0..y1.min(height)).step_by(step_y as usize) {
                for sx in (x0..x1.min(width)).step_by(step_x as usize) {
                    let at = sy as usize * width as usize + sx as usize;
                    if let Some(pixel) = sample(at) {
                        // Over white, as on paper.
                        let alpha = u64::from(pixel[3]);
                        for channel in 0..3 {
                            sum[channel] +=
                                (u64::from(pixel[channel]) * alpha + 255 * (255 - alpha)) / 255;
                        }
                        sum[3] += 255;
                        count += 1;
                    }
                }
            }
            let count = count.max(1);
            pixels.extend(sum.map(|value| (value / count) as u8));
        }
    }
    Thumb {
        size: [w, h],
        pixels,
        source: Some([width, height]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use sue_core::PixelFormat;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sue-wm-thumbs-{tag}-{}", std::process::id()));
        let _ = sue_platform::fs::remove_dir_all(&dir);
        sue_platform::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Waits for the background to finish.
    fn settle(thumbs: &mut Thumbs) {
        let start = sue_core::clock::Instant::now();
        while thumbs.poll() {
            assert!(start.elapsed().as_secs() < 20);
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_resave_invalidates_pixels_and_the_texture_revision() {
        let root = temp("resave");
        let path = root.join("card.art");
        let write = |bytes: &[u8], millis| {
            sue_platform::fs::write(&path, bytes).unwrap();
            let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_modified(
                sue_platform::time::UNIX_EPOCH
                    + Duration::from_secs(1_700_000_000)
                    + Duration::from_millis(millis),
            )
            .unwrap();
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let made = Arc::clone(&calls);
        let maker = Thumbnailer::new(move |_, bytes, _, _| {
            made.fetch_add(1, Ordering::Relaxed);
            Some(Thumb {
                size: [1, 1],
                pixels: vec![bytes[0]; 4],
                source: None,
            })
        });
        let mut thumbs = Thumbs {
            pool: Some(JobPool::inline()),
            ..Thumbs::new(Some(maker))
        };
        write(&[1], 100);
        for _ in 0..20 {
            assert!(thumbs.get(&path).is_none());
        }
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(thumbs.poll(), "the final result must request a frame");
        assert!(!thumbs.poll());
        let first = thumbs.get(&path).unwrap().0;
        let original = thumbs.done[&path].file;
        let seconds = stamp(&path);
        write(&[2], 400);
        assert_eq!(stamp(&path), seconds);
        if sue_platform::fs::metadata(&path).unwrap() == original {
            // A volume with coarse timestamps must at least notice length.
            write(&[2, 2], 400);
        }
        let metadata = sue_platform::fs::metadata(&path).ok();
        assert!(thumbs.get_for_metadata(&path, None, metadata).is_none());
        // A second save lands while the first result is in transit.
        write(&[3, 3, 3], 400);
        assert!(thumbs.poll());
        assert!(!thumbs.done.contains_key(&path));
        settle(&mut thumbs);
        let (revision, thumb) = thumbs.get(&path).unwrap();
        assert_ne!(first, revision);
        assert_eq!(thumb.pixels, [3; 4]);
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        assert!(thumbs.get_for_metadata(&path, None, None).is_none());
        assert!(!thumbs.done.contains_key(&path));
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn clearing_cards_stops_running_and_waiting_work() {
        let pool = JobPool::new(1);
        if pool.threads() == 0 {
            return;
        }
        let root = temp("cancel");
        let paths = [root.join("first"), root.join("second")];
        for path in &paths {
            sue_platform::fs::write(path, [9]).unwrap();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate = Arc::clone(&released);
        let maker = Thumbnailer::new(move |_, _, _, job| {
            tx.send("began").unwrap();
            let start = Instant::now();
            while !gate.load(Ordering::Acquire) {
                assert!(start.elapsed().as_secs() < 10);
                std::thread::yield_now();
            }
            if job.is_cancelled() {
                tx.send("stopped").unwrap();
            }
            None
        });
        let mut thumbs = Thumbs {
            pool: Some(pool),
            ..Thumbs::new(Some(maker))
        };
        for path in &paths {
            assert!(thumbs.get(path).is_none());
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "began");
        thumbs.clear();
        released.store(true, Ordering::Release);
        assert!(!thumbs.poll());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "stopped");
        drop(thumbs);
        assert!(rx.try_recv().is_err(), "the queued maker should never run");
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn cards_are_bounded_and_an_explicit_studio_can_upgrade_a_cached_miss() {
        let root = temp("bounds");
        let mut thumbs = Thumbs {
            pool: Some(JobPool::inline()),
            ..Thumbs::default()
        };
        let paint = AppletId::new("sue-paint").unwrap();
        thumbs.set_maker(paint.clone(), solid(99));
        for i in 0..KEEP + PENDING {
            let path = root.join(i.to_string());
            sue_platform::fs::write(&path, b"not a picture").unwrap();
            assert!(thumbs.get(&path).is_none());
            if i == 0 {
                settle(&mut thumbs);
                assert!(thumbs.get_for(&path, Some(&paint)).is_none());
                settle(&mut thumbs);
                assert_eq!(thumbs.get(&path).unwrap().1.pixels, [99; 4]);
            }
            if i.is_multiple_of(PENDING) {
                assert!(thumbs.jobs.len() <= PENDING);
                settle(&mut thumbs);
            }
        }
        settle(&mut thumbs);
        assert_eq!(thumbs.done.len(), KEEP);
        thumbs.clear();
        assert!(thumbs.done.is_empty());
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn gray_and_float_cards_need_no_full_image_conversion() {
        let gray = RasterTile2D::from_bytes(2, 1, PixelFormat::Gray8, vec![4, 20]).unwrap();
        assert_eq!(shrink(&gray, 1).pixels, [12, 12, 12, 255]);
        let float = RasterTile2D::from_f32(1, 1, vec![-1.0, 0.5, 3.0, 1.0]).unwrap();
        assert_eq!(shrink(&float, 1).pixels, [0, 128, 255, 255]);
    }

    #[test]
    fn thumbnails_shrink_to_fit_over_white() {
        let mut pixels = Vec::new();
        for _ in 0..(400 * 200) {
            pixels.extend([255, 0, 0, 0]);
        }
        let tile = RasterTile2D::from_bytes(400, 200, PixelFormat::Rgba8, pixels).unwrap();
        let thumb = shrink(&tile, 100);
        assert_eq!(thumb.size, [100, 50]);
        // Clear pixels show the paper.
        assert_eq!(&thumb.pixels[..4], &[255, 255, 255, 255]);
        // A real picture file comes back small in the background.
        let root = temp("thumb");
        let png = sue_io::encode_png_rgba(64, 32, &vec![0; 64 * 32 * 4]).unwrap();
        let path = root.join("small.png");
        sue_platform::fs::write(&path, png).unwrap();
        let mut thumbs = Thumbs::default();
        assert!(thumbs.get(&path).is_none());
        settle(&mut thumbs);
        assert_eq!(thumbs.get(&path).unwrap().1.size, [64, 32]);
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_sue_file_shows_its_own_preview_and_others_go_to_the_studio() {
        let root = temp("preview");
        // A project that holds a 40 by 20 preview, solid black.
        let png = sue_io::encode_png_rgba(40, 20, &[0, 0, 0, 255].repeat(40 * 20)).unwrap();
        let mut file = sue_core::SueFile::new();
        file.set(sue_core::file::Chunk {
            tag: sue_core::file::THUMBNAIL,
            version: 1,
            payload: png,
        });
        let project = root.join("with-preview.sue");
        sue_platform::fs::write(&project, file.to_bytes()).unwrap();
        // A project without one, and a file Sue cannot read itself.
        let bare = root.join("bare.sue");
        sue_platform::fs::write(&bare, sue_core::SueFile::new().to_bytes()).unwrap();
        let odd = root.join("odd.thing");
        sue_platform::fs::write(&odd, b"not a picture").unwrap();

        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        let maker = Thumbnailer::new(move |path, bytes, side, _job| {
            seen.lock().unwrap().push(path.to_path_buf());
            assert!(!bytes.is_empty());
            Some(Thumb {
                size: [side.min(8), 1],
                pixels: vec![9; side.min(8) as usize * 4],
                source: None,
            })
        });
        let mut thumbs = Thumbs::new(Some(maker));
        for path in [&project, &bare, &odd] {
            assert!(thumbs.get(path).is_none());
        }
        settle(&mut thumbs);
        let (_, shown) = thumbs.get(&project).unwrap();
        assert_eq!(shown.size, [40, 20]);
        assert_eq!(&shown.pixels[..4], &[0, 0, 0, 255]);
        assert_eq!(thumbs.get(&bare).unwrap().1.size, [8, 1]);
        assert_eq!(thumbs.get(&odd).unwrap().1.size, [8, 1]);
        let mut asked = asked.lock().unwrap().clone();
        asked.sort();
        assert_eq!(
            asked,
            [bare.clone(), odd.clone()],
            "never the previewed one"
        );

        // Without a studio's thumbnailer a file Sue cannot read has none.
        let mut plain = Thumbs::default();
        assert!(plain.get(&odd).is_none());
        settle(&mut plain);
        assert!(plain.get(&odd).is_none());
        // A damaged preview is no preview.
        assert!(preview(b"SUE\0FILE", SIDE).is_none());
        assert!(preview(b"\x89PNG", SIDE).is_none());
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    /// Counts the bytes read through it.
    struct Counted<R> {
        inner: R,
        read: usize,
    }

    impl<R: std::io::Read> std::io::Read for Counted<R> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = self.inner.read(buffer)?;
            self.read += count;
            Ok(count)
        }
    }

    impl<R: std::io::Seek> std::io::Seek for Counted<R> {
        fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(to)
        }
    }

    #[test]
    fn the_preview_is_read_without_the_document() {
        // A large document (a damaged one, even) and a small preview after it.
        let png = sue_io::encode_png_rgba(8, 4, &[200, 0, 0, 255].repeat(8 * 4)).unwrap();
        let mut file = sue_core::SueFile::new();
        for tag in [sue_core::file::ARENA, sue_core::file::PIXELS] {
            file.set(sue_core::file::Chunk {
                tag,
                version: 1,
                payload: vec![0xee; 2 << 20],
            });
        }
        file.set(sue_core::file::Chunk {
            tag: sue_core::file::THUMBNAIL,
            version: 1,
            payload: png.clone(),
        });
        let bytes = file.to_bytes();
        let mut input = Counted {
            inner: std::io::Cursor::new(&bytes),
            read: 0,
        };
        let thumb = preview_from(&mut input, SIDE).unwrap();
        assert_eq!(thumb.size, [8, 4]);
        assert_eq!(&thumb.pixels[..4], &[200, 0, 0, 255]);
        assert!(
            input.read < png.len() + 4096,
            "{} bytes read of {}",
            input.read,
            bytes.len()
        );
        // From a file on disk the same.
        let root = temp("no-document");
        let path = root.join("big.sue");
        sue_platform::fs::write(&path, &bytes).unwrap();
        let mut thumbs = Thumbs::new(Some(solid(3)));
        assert!(thumbs.get(&path).is_none());
        settle(&mut thumbs);
        assert_eq!(thumbs.get(&path).unwrap().1.size, [8, 4]);
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    /// A thumbnailer that makes a one pixel picture of `shade`.
    fn solid(shade: u8) -> Thumbnailer {
        Thumbnailer::new(move |_, _, _, _| {
            Some(Thumb {
                size: [1, 1],
                pixels: vec![shade; 4],
                source: None,
            })
        })
    }

    #[test]
    fn each_studios_work_goes_to_its_own_thumbnailer() {
        let root = temp("studios");
        let paint = AppletId::new("sue-paint").unwrap();
        let writer = AppletId::new("sue-writer").unwrap();
        let [picture, story, stray] =
            ["picture.thing", "story.thing", "stray.thing"].map(|name| root.join(name));
        for path in [&picture, &story, &stray] {
            sue_platform::fs::write(path, b"not a picture").unwrap();
        }
        let mut thumbs = Thumbs::new(Some(solid(1)));
        thumbs.set_maker(paint.clone(), solid(2));
        thumbs.set_maker(writer.clone(), solid(3));
        assert!(thumbs.get_for(&picture, Some(&paint)).is_none());
        assert!(thumbs.get_for(&story, Some(&writer)).is_none());
        // Work of no known studio goes to the maker every file has.
        assert!(thumbs.get(&stray).is_none());
        settle(&mut thumbs);
        let shade = |thumbs: &mut Thumbs, path: &Path| thumbs.get(path).unwrap().1.pixels[0];
        assert_eq!(shade(&mut thumbs, &picture), 2);
        assert_eq!(shade(&mut thumbs, &story), 3);
        assert_eq!(shade(&mut thumbs, &stray), 1);
        let _ = sue_platform::fs::remove_dir_all(&root);
    }
}
