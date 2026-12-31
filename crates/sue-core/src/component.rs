//! The seven typed buffer components every entity is built from.

use std::fmt;
use std::ops::Range;

use crate::codec::{CodecError, Reader, Writer};
use crate::pixels::{FINE, PixelReader, PixelWriter, TILED};
use crate::{CoreError, EntityId, Shared};

pub mod deep;

/// Discriminant of the seven typed buffer components.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ComponentKind {
    /// UTF-8 text.
    StringBuffer,
    /// Interleaved 32-bit float audio.
    PCMFloat1D,
    /// Cubic Bézier chain in 2D.
    VectorSpline2D,
    /// A tile of pixels.
    RasterTile2D,
    /// Indexed triangle mesh.
    MeshBuffer3D,
    /// Interval on the global flick clock.
    TimeSpan,
    /// Syntax or scene-graph node.
    ASTNode,
}

impl ComponentKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 7] = [
        Self::StringBuffer,
        Self::PCMFloat1D,
        Self::VectorSpline2D,
        Self::RasterTile2D,
        Self::MeshBuffer3D,
        Self::TimeSpan,
        Self::ASTNode,
    ];

    /// The kind's canonical name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::StringBuffer => "StringBuffer",
            Self::PCMFloat1D => "PCMFloat1D",
            Self::VectorSpline2D => "VectorSpline2D",
            Self::RasterTile2D => "RasterTile2D",
            Self::MeshBuffer3D => "MeshBuffer3D",
            Self::TimeSpan => "TimeSpan",
            Self::ASTNode => "ASTNode",
        }
    }

    /// The kind with [`Self::name`] `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The class an entity gets when this kind is its base.
    #[must_use]
    pub const fn default_class(self) -> &'static str {
        match self {
            Self::StringBuffer => "sue.text",
            Self::PCMFloat1D => "sue.audio",
            Self::VectorSpline2D => "sue.vector",
            Self::RasterTile2D => "sue.image",
            Self::MeshBuffer3D => "sue.mesh",
            Self::TimeSpan => "sue.span",
            Self::ASTNode => "sue.node",
        }
    }
}

impl fmt::Display for ComponentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

// ─── StringBuffer ───────────────────────────────────────────────────────────

/// UTF-8 text addressed by byte offsets that must fall on character boundaries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StringBuffer {
    text: String,
}

impl StringBuffer {
    /// An empty buffer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// `true` if the buffer holds no text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Inserts `text` at byte `offset`.
    ///
    /// # Errors
    /// [`CoreError::OutOfBounds`] or [`CoreError::NotCharBoundary`] for a bad offset.
    pub fn insert(&mut self, offset: usize, text: &str) -> Result<(), CoreError> {
        self.check_offset(offset)?;
        self.text.insert_str(offset, text);
        Ok(())
    }

    /// Removes the byte `range` and returns the removed text.
    ///
    /// # Errors
    /// [`CoreError::OutOfBounds`] or [`CoreError::NotCharBoundary`] for a bad range.
    pub fn remove(&mut self, range: Range<usize>) -> Result<String, CoreError> {
        if range.start > range.end {
            return Err(CoreError::OutOfBounds {
                offset: range.start,
                len: self.text.len(),
            });
        }
        self.check_offset(range.start)?;
        self.check_offset(range.end)?;
        Ok(self.text.drain(range).collect())
    }

    fn check_offset(&self, offset: usize) -> Result<(), CoreError> {
        if offset > self.text.len() {
            return Err(CoreError::OutOfBounds {
                offset,
                len: self.text.len(),
            });
        }
        if !self.text.is_char_boundary(offset) {
            return Err(CoreError::NotCharBoundary { offset });
        }
        Ok(())
    }
}

impl From<&str> for StringBuffer {
    fn from(text: &str) -> Self {
        Self { text: text.into() }
    }
}

impl From<String> for StringBuffer {
    fn from(text: String) -> Self {
        Self { text }
    }
}

// ─── PCMFloat1D ─────────────────────────────────────────────────────────────

/// Interleaved 32-bit float PCM audio. Snapshots and live mixes share
/// the sample buffer. Only the first write to a shared recording copies it.
#[derive(Clone, Debug, PartialEq)]
pub struct PCMFloat1D {
    sample_rate: u32,
    channels: u16,
    samples: Shared<Vec<f32>>,
}

impl PCMFloat1D {
    /// Wraps interleaved `samples`.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if the rate or channel count is zero, or the
    /// sample count is not a multiple of the channel count.
    pub fn new(sample_rate: u32, channels: u16, samples: Vec<f32>) -> Result<Self, CoreError> {
        if sample_rate == 0 {
            return Err(CoreError::InvalidBuffer("sample rate must be non-zero"));
        }
        if channels == 0 {
            return Err(CoreError::InvalidBuffer("channel count must be non-zero"));
        }
        if !samples.len().is_multiple_of(usize::from(channels)) {
            return Err(CoreError::InvalidBuffer(
                "sample count must be a multiple of the channel count",
            ));
        }
        Ok(Self {
            sample_rate,
            channels,
            samples: Shared::new(samples),
        })
    }

    /// `frames` frames of silence.
    ///
    /// # Errors
    /// Same conditions as [`PCMFloat1D::new`].
    pub fn silence(sample_rate: u32, channels: u16, frames: usize) -> Result<Self, CoreError> {
        let len = frames
            .checked_mul(usize::from(channels))
            .ok_or(CoreError::InvalidBuffer("sample count overflows usize"))?;
        Self::new(sample_rate, channels, vec![0.0; len])
    }

    /// Samples per second, per channel.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Number of interleaved channels.
    #[must_use]
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Number of frames (samples per channel).
    #[must_use]
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    /// Duration in seconds.
    #[must_use]
    pub fn duration_seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.sample_rate)
    }

    /// The interleaved samples.
    #[must_use]
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// The interleaved samples, mutably. The length is fixed.
    pub fn samples_mut(&mut self) -> &mut [f32] {
        self.samples.make_mut().as_mut_slice()
    }
}

// ─── VectorSpline2D ─────────────────────────────────────────────────────────

/// A chain of cubic Bézier segments stored as `3n + 1` knots:
/// `p0, c0a, c0b, p1, c1a, c1b, p2, …`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VectorSpline2D {
    knots: Vec<[f32; 2]>,
    closed: bool,
}

impl VectorSpline2D {
    /// Wraps a knot list.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] unless the list is empty or has `3n + 1` knots.
    pub fn new(knots: Vec<[f32; 2]>, closed: bool) -> Result<Self, CoreError> {
        if !knots.is_empty() && !(knots.len() - 1).is_multiple_of(3) {
            return Err(CoreError::InvalidBuffer(
                "a cubic Bézier chain needs 3n + 1 knots",
            ));
        }
        Ok(Self { knots, closed })
    }

    /// The knots.
    #[must_use]
    pub fn knots(&self) -> &[[f32; 2]] {
        &self.knots
    }

    /// `true` if the last point connects back to the first.
    #[must_use]
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// Number of cubic segments.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.knots.len().saturating_sub(1) / 3
    }

    /// Evaluates `segment` at `t ∈ [0, 1]` (clamped) with the Bernstein form.
    #[must_use]
    pub fn point_at(&self, segment: usize, t: f32) -> Option<[f32; 2]> {
        let start = segment.checked_mul(3)?;
        let p = self.knots.get(start..start.checked_add(4)?)?;
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let mut point = [0.0_f32; 2];
        for (knot, weight) in p.iter().zip(weights) {
            point[0] += knot[0] * weight;
            point[1] += knot[1] * weight;
        }
        Some(point)
    }
}

// ─── RasterTile2D ───────────────────────────────────────────────────────────

/// Pixel layout of a [`RasterTile2D`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    /// One 8-bit channel.
    Gray8,
    /// Four 8-bit channels.
    Rgba8,
    /// Four 32-bit float channels (HDR / linear light).
    RgbaF32,
}

impl PixelFormat {
    /// The byte that names this format in a file. Codes are never reused.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Gray8 => 0,
            Self::Rgba8 => 1,
            Self::RgbaF32 => 2,
        }
    }

    /// The code kept for 16-bit integer gray (one little-endian `u16`
    /// sample per pixel). No build reads it yet: a raster of this code is
    /// kept as it is and not drawn, so a `.psd` or `.clip` of 16 bits has
    /// a place to land without another arena version.
    pub const GRAY16_CODE: u8 = 3;
    /// The code kept for 16-bit integer RGBA (four little-endian `u16`
    /// samples per pixel), as [`Self::GRAY16_CODE`].
    pub const RGBA16_CODE: u8 = 4;

    /// The format a file's code names, if this build knows it.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Gray8),
            1 => Some(Self::Rgba8),
            2 => Some(Self::RgbaF32),
            _ => None,
        }
    }

    /// Channels per pixel.
    #[must_use]
    pub const fn channels(self) -> usize {
        match self {
            Self::Gray8 => 1,
            Self::Rgba8 | Self::RgbaF32 => 4,
        }
    }

    /// Bytes per pixel.
    #[must_use]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Gray8 => 1,
            Self::Rgba8 => 4,
            Self::RgbaF32 => 16,
        }
    }
}

/// Backing storage of a [`RasterTile2D`]. The samples sit in a [`Shared`]
/// buffer, so a clone is another handle to the same samples and copies
/// none of them.
#[derive(Clone, Debug, PartialEq)]
pub enum PixelStorage {
    /// 8-bit channels (`Gray8`, `Rgba8`).
    U8(Shared<Vec<u8>>),
    /// 32-bit float channels (`RgbaF32`).
    F32(Shared<Vec<f32>>),
}

/// A rectangular tile of pixels.
///
/// The pixels are shared and copy-on-write. `clone` is a snapshot that
/// costs a reference count: a clone of a raster, of its entity or of the
/// whole arena reads the pixels as they were at that moment, on any
/// thread, for as long as it lives. The first write after a snapshot was
/// taken ([`Self::bytes_mut`], [`Self::f32_samples_mut`]) copies the
/// buffer once, and only if the snapshot is still alive; a raster nobody
/// else holds is written in place. [`crate::shared_copies`] counts the
/// copies.
///
/// Every 256 px tile ([`crate::pixels::TILE_SIZE`]) carries a revision
/// ([`Self::tile_revisions`]): a number no other write anywhere was
/// given, set whenever the tile may have changed. Each way to write the
/// pixels sets it ([`Self::bytes_mut`] and [`Self::f32_samples_mut`] for
/// every tile, [`Self::bytes_mut_in`] for the tiles a rectangle touches),
/// and a clone keeps the revisions of what it shares, so two tiles with
/// one revision hold the same pixels. Saving uses it to skip tiles that
/// did not change. Revisions are not part of the file and play no part in
/// `==`.
///
/// A layer of a picture of 16 bits a channel holds what its bytes round
/// away in a second buffer, the fine part ([`Self::fine`], [`deep`]).
#[derive(Clone, Debug)]
pub struct RasterTile2D {
    width: u32,
    height: u32,
    format: PixelFormat,
    pixels: PixelStorage,
    /// What 16-bit samples hold beyond the bytes; `None` is all zero.
    fine: Option<Shared<Vec<i8>>>,
    /// Whether 16-bit samples are to be kept here.
    deep: bool,
    revisions: Vec<u64>,
    /// The revision the tiles got when the raster was made all zero, 0
    /// for one made of other pixels: a tile that still has it was never
    /// written ([`Self::is_blank_tile`]).
    zero: u64,
}

impl PartialEq for RasterTile2D {
    /// Same size, format and pixels; tile revisions do not count.
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.format == other.format
            && self.pixels == other.pixels
            && match (&self.fine, &other.fine) {
                (None, None) => true,
                (Some(a), Some(b)) => a == b,
                // No fine part is a fine part of zeros.
                (Some(fine), None) | (None, Some(fine)) => fine.iter().all(|part| *part == 0),
            }
    }
}

/// A revision no tile was given before, in this run.
fn fresh_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The revisions of a new `width` by `height` raster: one fresh number.
fn new_revisions(width: u32, height: u32) -> Vec<u64> {
    let size = crate::pixels::TILE_SIZE;
    let count = width.div_ceil(size) as usize * height.div_ceil(size) as usize;
    vec![fresh_revision(); count]
}

/// From how many samples a buffer is asked for in a way that can fail
/// first, and blank 8-bit buffers are shared ([`RasterTile2D::blank`]).
const LARGE_BUFFER: usize = 1 << 20;

/// Whether `len` samples of `T` can be had now. `vec!` ends the program
/// when there is no memory; a canvas too large for the computer must be
/// an error someone can read instead.
fn fits_in_memory<T>(len: usize) -> Result<(), CoreError> {
    if len < LARGE_BUFFER {
        return Ok(());
    }
    let mut probe: Vec<T> = Vec::new();
    probe
        .try_reserve_exact(len)
        .map_err(|_| CoreError::InvalidBuffer("not enough memory for a picture this large"))
}

/// The blank 8-bit buffers alive now, by length: watched, never held.
static BLANKS: std::sync::Mutex<Vec<(usize, std::sync::Weak<Vec<u8>>)>> =
    std::sync::Mutex::new(Vec::new());

/// A zeroed 8-bit buffer of `len` samples: the one other blank rasters
/// of that length still share, else a new one.
fn blank_bytes(len: usize) -> Result<Shared<Vec<u8>>, CoreError> {
    if len < LARGE_BUFFER {
        return Ok(Shared::new(vec![0; len]));
    }
    let mut blanks = BLANKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    blanks.retain(|(_, watched)| watched.strong_count() > 0);
    if let Some(shared) = blanks
        .iter()
        .filter(|(length, _)| *length == len)
        .find_map(|(_, watched)| Shared::revive(watched))
    {
        return Ok(shared);
    }
    fits_in_memory::<u8>(len)?;
    let shared = Shared::new(vec![0; len]);
    blanks.push((len, shared.watch()));
    Ok(shared)
}

impl RasterTile2D {
    /// A zero-filled tile with a buffer of its own.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] for a zero or overflowing size, or
    /// one there is no memory for.
    pub fn new(width: u32, height: u32, format: PixelFormat) -> Result<Self, CoreError> {
        let len = Self::sample_count(width, height, format)?;
        let pixels = match format {
            PixelFormat::Gray8 | PixelFormat::Rgba8 => {
                fits_in_memory::<u8>(len)?;
                PixelStorage::U8(Shared::new(vec![0; len]))
            }
            PixelFormat::RgbaF32 => {
                fits_in_memory::<f32>(len)?;
                PixelStorage::F32(Shared::new(vec![0.0; len]))
            }
        };
        let revisions = new_revisions(width, height);
        Ok(Self {
            width,
            height,
            format,
            pixels,
            fine: None,
            deep: false,
            zero: revisions[0],
            revisions,
        })
    }

    /// A zero-filled tile for a layer nothing is drawn on yet. Large
    /// blank tiles of one size share one buffer of zeros until each is
    /// first written (copy-on-write, as any shared pixels), so the blank
    /// pages of a comic and the new layers of a page cost no memory
    /// until they are drawn on: eight pages at 600 dots an inch took
    /// 835 MB before a line was drawn, and a few hundred pages more than
    /// a computer has, which ended the program.
    ///
    /// # Errors
    /// As [`Self::new`].
    pub fn blank(width: u32, height: u32, format: PixelFormat) -> Result<Self, CoreError> {
        if format == PixelFormat::RgbaF32 {
            return Self::new(width, height, format);
        }
        let len = Self::sample_count(width, height, format)?;
        let revisions = new_revisions(width, height);
        Ok(Self {
            width,
            height,
            format,
            pixels: PixelStorage::U8(blank_bytes(len)?),
            fine: None,
            deep: false,
            zero: revisions[0],
            revisions,
        })
    }

    /// Wraps 8-bit pixel data without copying it.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if `format` is not 8-bit or the length is wrong.
    pub fn from_bytes(
        width: u32,
        height: u32,
        format: PixelFormat,
        bytes: Vec<u8>,
    ) -> Result<Self, CoreError> {
        if format == PixelFormat::RgbaF32 {
            return Err(CoreError::InvalidBuffer("RgbaF32 tiles need f32 samples"));
        }
        if bytes.len() != Self::sample_count(width, height, format)? {
            return Err(CoreError::InvalidBuffer(
                "pixel byte count does not match size",
            ));
        }
        Ok(Self {
            width,
            height,
            format,
            pixels: PixelStorage::U8(Shared::new(bytes)),
            fine: None,
            deep: false,
            revisions: new_revisions(width, height),
            zero: 0,
        })
    }

    /// Wraps `RgbaF32` samples without copying them.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if the sample count does not match the size.
    pub fn from_f32(width: u32, height: u32, samples: Vec<f32>) -> Result<Self, CoreError> {
        if samples.len() != Self::sample_count(width, height, PixelFormat::RgbaF32)? {
            return Err(CoreError::InvalidBuffer("sample count does not match size"));
        }
        Ok(Self {
            width,
            height,
            format: PixelFormat::RgbaF32,
            pixels: PixelStorage::F32(Shared::new(samples)),
            fine: None,
            deep: false,
            revisions: new_revisions(width, height),
            zero: 0,
        })
    }

    fn sample_count(width: u32, height: u32, format: PixelFormat) -> Result<usize, CoreError> {
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidBuffer("tile dimensions must be non-zero"));
        }
        (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(format.channels()))
            .ok_or(CoreError::InvalidBuffer("tile size overflows usize"))
    }

    /// Width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Pixel layout.
    #[must_use]
    pub fn format(&self) -> PixelFormat {
        self.format
    }

    /// The backing storage.
    #[must_use]
    pub fn pixels(&self) -> &PixelStorage {
        &self.pixels
    }

    /// The memory the pixels take, in bytes.
    #[must_use]
    pub fn held(&self) -> usize {
        let pixels = match &self.pixels {
            PixelStorage::U8(bytes) => bytes.len(),
            PixelStorage::F32(samples) => samples.len() * 4,
        };
        pixels + self.fine.as_ref().map_or(0, |fine| fine.len())
    }

    /// 8-bit channel data, if the tile is 8-bit.
    #[must_use]
    pub fn bytes(&self) -> Option<&[u8]> {
        match &self.pixels {
            PixelStorage::U8(bytes) => Some(bytes.as_slice()),
            PixelStorage::F32(_) => None,
        }
    }

    /// 8-bit channel data, mutably. The length is fixed.
    ///
    /// Copies the buffer first if a snapshot of it is alive (see the type);
    /// the snapshot keeps the bytes it had. Asking is what copies, not
    /// writing, so ask only when about to write.
    /// Every tile counts as changed ([`Self::tile_revisions`]); a caller
    /// that writes only part of the raster says which with
    /// [`Self::bytes_mut_in`].
    pub fn bytes_mut(&mut self) -> Option<&mut [u8]> {
        match &mut self.pixels {
            PixelStorage::U8(bytes) => {
                let written = Written::of(&self.revisions, self.zero, self.width);
                let channels = self.format.channels();
                let bytes = written.detach(bytes, channels);
                self.revisions.fill(fresh_revision());
                Some(bytes)
            }
            PixelStorage::F32(_) => None,
        }
    }

    /// 8-bit channel data, mutably, for a write that stays inside the
    /// rectangle `[x, y, width, height]`: only the tiles it touches count
    /// as changed. Writing outside it is a bug that a save would miss, so
    /// a caller that cannot name its rectangle uses [`Self::bytes_mut`].
    /// The rectangle is clipped to the raster.
    pub fn bytes_mut_in(&mut self, rect: [u32; 4]) -> Option<&mut [u8]> {
        match &mut self.pixels {
            PixelStorage::U8(bytes) => {
                let written = Written::of(&self.revisions, self.zero, self.width);
                let channels = self.format.channels();
                let bytes = written.detach(bytes, channels);
                mark_tiles(&mut self.revisions, self.width, self.height, rect);
                Some(bytes)
            }
            PixelStorage::F32(_) => None,
        }
    }

    /// [`Self::bytes_mut_in`] for a write inside any of `rects`.
    pub fn bytes_mut_over(&mut self, rects: impl Iterator<Item = [u32; 4]>) -> Option<&mut [u8]> {
        let PixelStorage::U8(bytes) = &mut self.pixels else {
            return None;
        };
        let written = Written::of(&self.revisions, self.zero, self.width);
        let bytes = written.detach(bytes, self.format.channels());
        for rect in rects {
            mark_tiles(&mut self.revisions, self.width, self.height, rect);
        }
        Some(bytes)
    }

    /// The revision of each 256 px tile ([`crate::pixels::TILE_SIZE`]), in
    /// rows from the top left. Two tiles of the same place with the same
    /// revision hold the same pixels; a write gives the tiles it may
    /// change a revision never used before.
    #[must_use]
    pub fn tile_revisions(&self) -> &[u64] {
        &self.revisions
    }

    /// `true` when 256 px tile `index` (as [`Self::tile_revisions`]
    /// counts them) was never written since the raster was made all zero:
    /// it holds only zeros, known without reading it. `false` says
    /// nothing.
    #[must_use]
    pub fn is_blank_tile(&self, index: usize) -> bool {
        self.zero != 0 && self.revisions.get(index) == Some(&self.zero)
    }

    /// [`Self::is_blank_tile`] for every tile the pixels `[x0, y0, x1, y1]`
    /// lie in. Memory never written is slow to read the first time: the
    /// system hands out each of its pages then.
    #[must_use]
    pub fn is_blank_over(&self, [x0, y0, x1, y1]: [u32; 4]) -> bool {
        if self.zero == 0 {
            return false;
        }
        let size = crate::pixels::TILE_SIZE;
        let columns = self.width.div_ceil(size);
        (y0 / size..y1.div_ceil(size)).all(|ty| {
            (x0 / size..x1.div_ceil(size))
                .all(|tx| tx >= columns || self.is_blank_tile((ty * columns + tx) as usize))
        })
    }

    /// Has the system hand out the memory of the 256 px tiles the pixels
    /// `[x0, y0, x1, y1]` lie in, where they were never written: writing
    /// there for the first time waits for that, page by page. For a
    /// thread that has the time, before the one that has not writes.
    pub fn warm(&self, [x0, y0, x1, y1]: [u32; 4]) {
        let side = crate::pixels::TILE_SIZE;
        let (x0, y0) = (x0 / side * side, y0 / side * side);
        let x1 = x1.min(self.width).next_multiple_of(side).min(self.width);
        let y1 = y1.min(self.height).next_multiple_of(side).min(self.height);
        if x0 >= x1 || y0 >= y1 || !self.is_blank_over([x0, y0, x1, y1]) {
            return;
        }
        let Some(bytes) = self.bytes() else {
            return;
        };
        // The smallest page of any system Sue runs on.
        const PAGE: usize = 4096;
        let pixel = self.format.bytes_per_pixel();
        let stride = self.width as usize * pixel;
        let mut any = 0;
        for y in y0 as usize..y1 as usize {
            let row = y * stride + x0 as usize * pixel..y * stride + x1 as usize * pixel;
            for at in row.clone().step_by(PAGE).chain([row.end - 1]) {
                any |= bytes[at];
            }
        }
        std::hint::black_box(any);
    }

    /// Notes that the 256 px tiles `tiles` hold only zeros, as a reader
    /// that filled the others knows.
    pub(crate) fn set_blank_tiles(&mut self, tiles: &std::collections::BTreeSet<usize>) {
        if tiles.is_empty() || self.zero != 0 {
            return;
        }
        self.zero = fresh_revision();
        for tile in tiles {
            if let Some(revision) = self.revisions.get_mut(*tile) {
                *revision = self.zero;
            }
        }
    }

    /// Float channel data, if the tile is `RgbaF32`.
    #[must_use]
    pub fn f32_samples(&self) -> Option<&[f32]> {
        match &self.pixels {
            PixelStorage::F32(samples) => Some(samples.as_slice()),
            PixelStorage::U8(_) => None,
        }
    }

    /// Float channel data, mutably. The length is fixed. Copies the buffer
    /// first if a snapshot of it is alive, as [`Self::bytes_mut`] does.
    pub fn f32_samples_mut(&mut self) -> Option<&mut [f32]> {
        match &mut self.pixels {
            PixelStorage::F32(samples) => {
                self.revisions.fill(fresh_revision());
                Some(samples.make_mut().as_mut_slice())
            }
            PixelStorage::U8(_) => None,
        }
    }

    /// Size of the pixel data in bytes, without the fine part. Every
    /// raster that shares one buffer reports it, so a sum over snapshots
    /// counts it more than once.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        match &self.pixels {
            PixelStorage::U8(bytes) => bytes.len(),
            PixelStorage::F32(samples) => samples.len() * size_of::<f32>(),
        }
    }

    /// `true` while a snapshot shares this raster's pixels, which is when
    /// the next [`Self::bytes_mut`] or [`Self::f32_samples_mut`] copies
    /// them.
    #[must_use]
    pub fn is_shared(&self) -> bool {
        match &self.pixels {
            PixelStorage::U8(bytes) => bytes.is_shared(),
            PixelStorage::F32(samples) => samples.is_shared(),
        }
    }

    /// `true` if `other` reads the very same buffer: one is a snapshot of
    /// the other and neither was written since.
    #[must_use]
    pub fn shares_pixels_with(&self, other: &Self) -> bool {
        match (&self.pixels, &other.pixels) {
            (PixelStorage::U8(a), PixelStorage::U8(b)) => Shared::ptr_eq(a, b),
            (PixelStorage::F32(a), PixelStorage::F32(b)) => Shared::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Which tiles of a raster hold anything, for giving it a buffer of its
/// own: the zeros of a layer nothing was drawn on yet are shared
/// ([`RasterTile2D::blank`]), and so is a layer a save still reads.
struct Written<'a> {
    revisions: &'a [u64],
    zero: u64,
    width: u32,
}

impl<'a> Written<'a> {
    const fn of(revisions: &'a [u64], zero: u64, width: u32) -> Self {
        Self {
            revisions,
            zero,
            width,
        }
    }

    /// `buffer` (`channels` samples a pixel), mutably. When another
    /// handle shares it, only the tiles ever written are copied to a new
    /// one: the first line on a layer of 250 megapixels copied a gigabyte
    /// of zeros, and took a gigabyte of memory with them, while the pen
    /// was going down.
    fn detach<'b, T: Copy + Default + Send + Sync>(
        &self,
        buffer: &'b mut Shared<Vec<T>>,
        channels: usize,
    ) -> &'b mut [T] {
        let blank = |tile: &u64| self.zero != 0 && *tile == self.zero;
        let large = size_of::<T>() * buffer.len() >= crate::pixels::LARGE;
        if !buffer.is_shared() || !(large || self.revisions.iter().any(blank)) {
            return buffer.make_mut().as_mut_slice();
        }
        // Zeroed memory comes from the system untouched: a page is only
        // taken once something is written to it.
        let mut own = vec![T::default(); buffer.len()];
        let size = crate::pixels::TILE_SIZE as usize;
        let stride = self.width as usize * channels;
        let columns = (self.width as usize).div_ceil(size).max(1);
        let from: &[T] = buffer;
        let rows = |band: usize, own: &mut [T]| {
            let Some(tiles) = self.revisions.chunks(columns).nth(band) else {
                return;
            };
            let from = &from[band * size * stride..][..own.len()];
            for (column, _) in tiles.iter().enumerate().filter(|(_, tile)| !blank(tile)) {
                let part = column * size * channels..((column + 1) * size * channels).min(stride);
                for (own, from) in own.chunks_mut(stride).zip(from.chunks(stride)) {
                    own[part.clone()].copy_from_slice(&from[part.clone()]);
                }
            }
        };
        if large {
            crate::pixels::in_bands(&mut own, size * stride, rows);
        } else {
            for (band, own) in own.chunks_mut(size * stride).enumerate() {
                rows(band, own);
            }
        }
        let copied = self.revisions.iter().any(|tile| !blank(tile));
        buffer.replace(own, copied);
        buffer.make_mut().as_mut_slice()
    }
}

/// Gives the tiles of a `width` by `height` raster that `[x, y, w, h]`
/// touches one fresh revision.
fn mark_tiles(revisions: &mut [u64], width: u32, height: u32, [x, y, w, h]: [u32; 4]) {
    let size = crate::pixels::TILE_SIZE;
    let right = x.saturating_add(w).min(width);
    let bottom = y.saturating_add(h).min(height);
    if x >= right || y >= bottom {
        return;
    }
    let columns = width.div_ceil(size) as usize;
    let revision = fresh_revision();
    for row in (y / size)..=((bottom - 1) / size) {
        for column in (x / size)..=((right - 1) / size) {
            if let Some(slot) = revisions.get_mut(row as usize * columns + column as usize) {
                *slot = revision;
            }
        }
    }
}

// ─── MeshBuffer3D ───────────────────────────────────────────────────────────

/// An indexed triangle mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshBuffer3D {
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl MeshBuffer3D {
    /// Wraps vertex positions and triangle indices.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if the index count is not a multiple of three
    /// or an index points past the last vertex.
    pub fn new(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> Result<Self, CoreError> {
        if !indices.len().is_multiple_of(3) {
            return Err(CoreError::InvalidBuffer(
                "index count must be a multiple of three",
            ));
        }
        if indices
            .iter()
            .any(|&index| index as usize >= positions.len())
        {
            return Err(CoreError::InvalidBuffer("triangle index out of bounds"));
        }
        Ok(Self { positions, indices })
    }

    /// A `width × height` quad in the XY plane: the 3D projection of a 2D tile.
    #[must_use]
    pub fn quad(width: f32, height: f32) -> Self {
        Self {
            positions: vec![
                [0.0, 0.0, 0.0],
                [width, 0.0, 0.0],
                [width, height, 0.0],
                [0.0, height, 0.0],
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
        }
    }

    /// Vertex positions.
    #[must_use]
    pub fn positions(&self) -> &[[f32; 3]] {
        &self.positions
    }

    /// Triangle indices.
    #[must_use]
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// Number of vertices.
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Number of triangles.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

// ─── TimeSpan ───────────────────────────────────────────────────────────────

/// Ticks per second of the global clock. A flick divides evenly by every common
/// frame rate (24 to 120 fps) and audio sample rate (8 to 192 kHz).
pub const FLICKS_PER_SECOND: i64 = 705_600_000;

/// A half-open interval `[start, start + duration)` in flicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeSpan {
    start: i64,
    duration: i64,
}

impl TimeSpan {
    /// A span starting at `start` flicks and lasting `duration` flicks.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] for a negative duration or an end that overflows.
    pub fn new(start: i64, duration: i64) -> Result<Self, CoreError> {
        if duration < 0 {
            return Err(CoreError::InvalidBuffer("duration must be non-negative"));
        }
        if start.checked_add(duration).is_none() {
            return Err(CoreError::InvalidBuffer("span end overflows the clock"));
        }
        Ok(Self { start, duration })
    }

    /// A span given in seconds, rounded to the nearest flick.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] for non-finite input, or as for [`TimeSpan::new`].
    pub fn from_seconds(start: f64, duration: f64) -> Result<Self, CoreError> {
        if !start.is_finite() || !duration.is_finite() {
            return Err(CoreError::InvalidBuffer("time must be finite"));
        }
        let to_flicks = |seconds: f64| (seconds * FLICKS_PER_SECOND as f64).round() as i64;
        Self::new(to_flicks(start), to_flicks(duration))
    }

    /// Start, in flicks.
    #[must_use]
    pub const fn start(self) -> i64 {
        self.start
    }

    /// Duration, in flicks.
    #[must_use]
    pub const fn duration(self) -> i64 {
        self.duration
    }

    /// Exclusive end, in flicks.
    #[must_use]
    pub const fn end(self) -> i64 {
        self.start + self.duration
    }

    /// `true` if instant `t` lies inside the span.
    #[must_use]
    pub fn contains(self, t: i64) -> bool {
        (self.start..self.end()).contains(&t)
    }

    /// Duration in seconds.
    #[must_use]
    pub fn duration_seconds(self) -> f64 {
        self.duration as f64 / FLICKS_PER_SECOND as f64
    }
}

// ─── ASTNode ────────────────────────────────────────────────────────────────

/// A node of a syntax tree or scene graph. `span` is a byte range into the
/// entity's `StringBuffer`; children are other entities (by stable id),
/// forming a DAG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ASTNode {
    kind: String,
    span: Range<usize>,
    children: Vec<EntityId>,
}

impl ASTNode {
    /// A node of `kind` covering `span`.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if the span is reversed.
    pub fn new(kind: impl Into<String>, span: Range<usize>) -> Result<Self, CoreError> {
        if span.start > span.end {
            return Err(CoreError::InvalidBuffer("AST span start exceeds its end"));
        }
        Ok(Self {
            kind: kind.into(),
            span,
            children: Vec::new(),
        })
    }

    /// Adds child entities.
    #[must_use]
    pub fn with_children(mut self, children: impl IntoIterator<Item = EntityId>) -> Self {
        self.children.extend(children);
        self
    }

    /// The node kind, e.g. `"fn_item"` or `"mesh_instance"`.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Byte span in the source text.
    #[must_use]
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }

    /// Child entities.
    #[must_use]
    pub fn children(&self) -> &[EntityId] {
        &self.children
    }

    /// Points every child link through `map`.
    pub fn remap_children(&mut self, map: &mut dyn FnMut(EntityId) -> EntityId) {
        for child in &mut self.children {
            *child = map(*child);
        }
    }
}

// ─── ComponentData ──────────────────────────────────────────────────────────

/// One typed buffer component.
#[derive(Clone, Debug, PartialEq)]
pub enum ComponentData {
    /// UTF-8 text.
    StringBuffer(StringBuffer),
    /// Interleaved float audio.
    PCMFloat1D(PCMFloat1D),
    /// Cubic Bézier chain.
    VectorSpline2D(VectorSpline2D),
    /// Pixel tile.
    RasterTile2D(RasterTile2D),
    /// Triangle mesh.
    MeshBuffer3D(MeshBuffer3D),
    /// Clock interval.
    TimeSpan(TimeSpan),
    /// Syntax / scene node.
    ASTNode(ASTNode),
}

impl ComponentData {
    /// The memory its pixels take, in bytes: 0 for the other kinds, which
    /// weigh little beside a picture.
    #[must_use]
    pub fn held(&self) -> usize {
        match self {
            Self::RasterTile2D(raster) => raster.held(),
            _ => 0,
        }
    }

    /// The component's kind.
    #[must_use]
    pub const fn kind(&self) -> ComponentKind {
        match self {
            Self::StringBuffer(_) => ComponentKind::StringBuffer,
            Self::PCMFloat1D(_) => ComponentKind::PCMFloat1D,
            Self::VectorSpline2D(_) => ComponentKind::VectorSpline2D,
            Self::RasterTile2D(_) => ComponentKind::RasterTile2D,
            Self::MeshBuffer3D(_) => ComponentKind::MeshBuffer3D,
            Self::TimeSpan(_) => ComponentKind::TimeSpan,
            Self::ASTNode(_) => ComponentKind::ASTNode,
        }
    }

    /// Approximate heap footprint of the payload, in bytes.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        match self {
            Self::StringBuffer(text) => text.len(),
            Self::PCMFloat1D(pcm) => size_of_val(pcm.samples()),
            Self::VectorSpline2D(spline) => size_of_val(spline.knots()),
            Self::RasterTile2D(tile) => tile.byte_len(),
            Self::MeshBuffer3D(mesh) => size_of_val(mesh.positions()) + size_of_val(mesh.indices()),
            Self::TimeSpan(_) => 0,
            Self::ASTNode(node) => node.kind.len() + size_of_val(node.children()),
        }
    }

    /// A borrowed `f32` tensor view of the numeric payload, if it has one.
    /// This is the zero-copy interface used by AI kernels.
    #[must_use]
    pub fn f32_view(&self) -> Option<&[f32]> {
        match self {
            Self::PCMFloat1D(pcm) => Some(pcm.samples()),
            Self::VectorSpline2D(spline) => Some(spline.knots.as_flattened()),
            Self::RasterTile2D(tile) => tile.f32_samples(),
            Self::MeshBuffer3D(mesh) => Some(mesh.positions.as_flattened()),
            Self::StringBuffer(_) | Self::TimeSpan(_) | Self::ASTNode(_) => None,
        }
    }

    /// A mutable `f32` tensor view. Lengths are fixed, so invariants hold.
    pub fn f32_view_mut(&mut self) -> Option<&mut [f32]> {
        match self {
            Self::PCMFloat1D(pcm) => Some(pcm.samples_mut()),
            Self::VectorSpline2D(spline) => Some(spline.knots.as_flattened_mut()),
            Self::RasterTile2D(tile) => tile.f32_samples_mut(),
            Self::MeshBuffer3D(mesh) => Some(mesh.positions.as_flattened_mut()),
            Self::StringBuffer(_) | Self::TimeSpan(_) | Self::ASTNode(_) => None,
        }
    }

    /// The text payload, if this is a `StringBuffer`.
    #[must_use]
    pub fn as_string_buffer(&self) -> Option<&StringBuffer> {
        match self {
            Self::StringBuffer(text) => Some(text),
            _ => None,
        }
    }

    /// The text payload, mutably.
    pub fn as_string_buffer_mut(&mut self) -> Option<&mut StringBuffer> {
        match self {
            Self::StringBuffer(text) => Some(text),
            _ => None,
        }
    }

    /// The audio payload, if this is a `PCMFloat1D`.
    #[must_use]
    pub fn as_pcm(&self) -> Option<&PCMFloat1D> {
        match self {
            Self::PCMFloat1D(pcm) => Some(pcm),
            _ => None,
        }
    }

    /// The audio payload, mutably.
    pub fn as_pcm_mut(&mut self) -> Option<&mut PCMFloat1D> {
        match self {
            Self::PCMFloat1D(pcm) => Some(pcm),
            _ => None,
        }
    }

    /// The raster payload, if this is a `RasterTile2D`.
    #[must_use]
    pub fn as_raster(&self) -> Option<&RasterTile2D> {
        match self {
            Self::RasterTile2D(tile) => Some(tile),
            _ => None,
        }
    }

    /// The mesh payload, if this is a `MeshBuffer3D`.
    #[must_use]
    pub fn as_mesh(&self) -> Option<&MeshBuffer3D> {
        match self {
            Self::MeshBuffer3D(mesh) => Some(mesh),
            _ => None,
        }
    }

    /// The interval, if this is a `TimeSpan`.
    #[must_use]
    pub fn as_time_span(&self) -> Option<TimeSpan> {
        match self {
            Self::TimeSpan(span) => Some(*span),
            _ => None,
        }
    }
}

fn invalid(input: &Reader<'_>, error: &CoreError) -> CodecError {
    input.error(error.to_string())
}

impl ComponentData {
    /// Writes the payload. The seven built-in encodings are frozen: new data
    /// types are extension components, never new built-in kinds.
    pub fn encode(&self, out: &mut Writer) {
        match self {
            Self::StringBuffer(text) => out.str(text.as_str()),
            Self::PCMFloat1D(pcm) => {
                out.u32(pcm.sample_rate);
                out.varint(u64::from(pcm.channels));
                out.f32s(&pcm.samples);
            }
            Self::VectorSpline2D(spline) => {
                out.bool(spline.closed);
                out.f32s(spline.knots.as_flattened());
            }
            Self::RasterTile2D(tile) => {
                out.u32(tile.width);
                out.u32(tile.height);
                out.u8(tile.format.code() | if tile.is_deep() { FINE } else { 0 });
                match &tile.pixels {
                    PixelStorage::U8(bytes) => out.bytes(bytes),
                    PixelStorage::F32(samples) => out.f32s(samples),
                }
                if tile.is_deep() {
                    let fine = tile.fine().unwrap_or_default();
                    out.bytes(&fine.iter().map(|part| *part as u8).collect::<Vec<_>>());
                }
            }
            Self::MeshBuffer3D(mesh) => {
                out.f32s(mesh.positions.as_flattened());
                out.len(mesh.indices.len());
                mesh.indices.iter().for_each(|index| out.u32(*index));
            }
            Self::TimeSpan(span) => {
                out.varint_signed(span.start);
                out.varint_signed(span.duration);
            }
            Self::ASTNode(node) => {
                out.str(&node.kind);
                out.varint(node.span.start as u64);
                out.varint(node.span.end as u64);
                out.len(node.children.len());
                node.children
                    .iter()
                    .for_each(|child| out.raw(&child.to_bytes()));
            }
        }
    }

    /// As [`Self::encode`], but a raster goes by reference into the pixel
    /// store of the file being written, when there is one.
    pub(crate) fn encode_with(&self, out: &mut Writer, pixels: Option<&mut PixelWriter<'_>>) {
        match (self, pixels) {
            (Self::RasterTile2D(tile), Some(pixels)) => pixels.write_raster(tile, out),
            _ => self.encode(out),
        }
    }

    /// As [`Self::decode_if_known`], reading a raster written by reference
    /// from `pixels`, the store of the file being read. Without a store, a
    /// raster by reference is one this build cannot read, kept as bytes.
    ///
    /// # Errors
    /// If the bytes are malformed, or a tile is missing or damaged.
    pub(crate) fn decode_if_known_with(
        kind: ComponentKind,
        input: &mut Reader<'_>,
        pixels: Option<&PixelReader<'_>>,
    ) -> Result<Option<Self>, CodecError> {
        if kind == ComponentKind::RasterTile2D
            && let Some(pixels) = pixels
        {
            let mut peek = input.clone();
            let tiled = peek
                .raw(8)
                .and_then(|_| peek.u8())
                .is_ok_and(|code| code & TILED != 0);
            if tiled {
                let mut body = input.clone();
                return Ok(match pixels.read_raster(&mut body)? {
                    Some(tile) => {
                        *input = body;
                        Some(Self::RasterTile2D(tile))
                    }
                    None => None,
                });
            }
        }
        Self::decode_if_known(kind, input)
    }

    /// As [`Self::decode`], but a payload this build cannot read because a
    /// newer Sue wrote it gives `None` and leaves `input` where it was, so
    /// the caller can keep the bytes and write them back (Rule 3). Today
    /// that is a raster whose pixel format code is not one of
    /// [`PixelFormat`]'s.
    ///
    /// # Errors
    /// If the bytes are malformed or break an invariant.
    pub fn decode_if_known(
        kind: ComponentKind,
        input: &mut Reader<'_>,
    ) -> Result<Option<Self>, CodecError> {
        if kind == ComponentKind::RasterTile2D {
            // Width, height, then the format code.
            let mut peek = input.clone();
            let code = peek.raw(8).and_then(|_| peek.u8());
            if code.is_ok_and(|code| PixelFormat::from_code(code & !FINE).is_none()) {
                return Ok(None);
            }
        }
        Self::decode(kind, input).map(Some)
    }

    /// Reads a payload of `kind` written by [`Self::encode`], checking every
    /// invariant the constructors check.
    ///
    /// # Errors
    /// If the bytes are malformed or break an invariant.
    pub fn decode(kind: ComponentKind, input: &mut Reader<'_>) -> Result<Self, CodecError> {
        let usize_of = |input: &mut Reader<'_>| -> Result<usize, CodecError> {
            let value = input.varint()?;
            usize::try_from(value).map_err(|_| input.error("offset overflows"))
        };
        Ok(match kind {
            ComponentKind::StringBuffer => Self::StringBuffer(StringBuffer::from(input.str()?)),
            ComponentKind::PCMFloat1D => {
                let rate = input.u32()?;
                let channels =
                    u16::try_from(input.varint()?).map_err(|_| input.error("too many channels"))?;
                let samples = input.f32s()?;
                let pcm = PCMFloat1D::new(rate, channels, samples);
                Self::PCMFloat1D(pcm.map_err(|error| invalid(input, &error))?)
            }
            ComponentKind::VectorSpline2D => {
                let closed = input.bool()?;
                let flat = input.f32s()?;
                if flat.len() % 2 != 0 {
                    return Err(input.error("odd spline coordinate count"));
                }
                let knots = flat.as_chunks::<2>().0.to_vec();
                let spline = VectorSpline2D::new(knots, closed);
                Self::VectorSpline2D(spline.map_err(|error| invalid(input, &error))?)
            }
            ComponentKind::RasterTile2D => {
                let (width, height) = (input.u32()?, input.u32()?);
                let code = input.u8()?;
                let tile = match PixelFormat::from_code(code & !FINE) {
                    Some(format @ (PixelFormat::Gray8 | PixelFormat::Rgba8)) => {
                        let bytes = input.bytes()?.to_vec();
                        if code & FINE == 0 {
                            RasterTile2D::from_bytes(width, height, format, bytes)
                        } else {
                            let fine = input.bytes()?;
                            let fine = (!fine.is_empty())
                                .then(|| fine.iter().map(|part| *part as i8).collect());
                            RasterTile2D::from_parts(width, height, format, bytes, fine)
                        }
                    }
                    Some(PixelFormat::RgbaF32) => {
                        RasterTile2D::from_f32(width, height, input.f32s()?)
                    }
                    // `decode_if_known` keeps such a raster as it is.
                    None => return Err(input.error(format!("unknown pixel format {code}"))),
                };
                Self::RasterTile2D(tile.map_err(|error| invalid(input, &error))?)
            }
            ComponentKind::MeshBuffer3D => {
                let flat = input.f32s()?;
                if flat.len() % 3 != 0 {
                    return Err(input.error("mesh coordinate count is not a multiple of three"));
                }
                let positions = flat.as_chunks::<3>().0.to_vec();
                let count = input.len(4)?;
                let indices = (0..count).map(|_| input.u32()).collect::<Result<_, _>>()?;
                let mesh = MeshBuffer3D::new(positions, indices);
                Self::MeshBuffer3D(mesh.map_err(|error| invalid(input, &error))?)
            }
            ComponentKind::TimeSpan => {
                let (start, duration) = (input.varint_signed()?, input.varint_signed()?);
                let span = TimeSpan::new(start, duration);
                Self::TimeSpan(span.map_err(|error| invalid(input, &error))?)
            }
            ComponentKind::ASTNode => {
                let kind = input.str()?;
                let (start, end) = (usize_of(input)?, usize_of(input)?);
                let count = input.len(16)?;
                let mut children = Vec::with_capacity(count);
                for _ in 0..count {
                    let mut bytes = [0; 16];
                    bytes.copy_from_slice(input.raw(16)?);
                    children.push(EntityId::from_bytes(bytes));
                }
                let node =
                    ASTNode::new(kind, start..end).map_err(|error| invalid(input, &error))?;
                Self::ASTNode(node.with_children(children))
            }
        })
    }
}

macro_rules! component_from {
    ($($variant:ident),* $(,)?) => {
        $(
            impl From<$variant> for ComponentData {
                fn from(value: $variant) -> Self {
                    Self::$variant(value)
                }
            }
        )*
    };
}

component_from!(
    StringBuffer,
    PCMFloat1D,
    VectorSpline2D,
    RasterTile2D,
    MeshBuffer3D,
    TimeSpan,
    ASTNode,
);

#[cfg(test)]
mod tests {
    use super::*;

    /// Large blank rasters of one size share one buffer of zeros until
    /// one is written: that one gets pixels of its own, the rest stay
    /// blank and shared. A comic's blank pages cost one page of memory.
    #[test]
    fn blank_rasters_share_their_zeros_until_written() {
        // A size no other test uses, so the shared buffer is this test's.
        let (width, height) = (1031, 517);
        let mut first = RasterTile2D::blank(width, height, PixelFormat::Rgba8).unwrap();
        let second = RasterTile2D::blank(width, height, PixelFormat::Rgba8).unwrap();
        let third = second.clone();
        assert!(first.shares_pixels_with(&second));
        assert_eq!(first, second);
        assert_ne!(first.tile_revisions(), second.tile_revisions());
        let copies = crate::shared::copies();
        first.bytes_mut().unwrap()[0] = 255;
        assert_eq!(crate::shared::copies(), copies, "zeros are not copied");
        assert!(!first.shares_pixels_with(&second));
        assert!(second.shares_pixels_with(&third));
        assert!(second.bytes().unwrap().iter().all(|byte| *byte == 0));
        // The last blank one is written without a copy, and the next
        // blank raster starts from zeros again.
        drop(third);
        let mut second = second;
        let copies = crate::shared::copies();
        second.bytes_mut().unwrap()[4] = 9;
        assert_eq!(crate::shared::copies(), copies, "nobody else holds it");
        let fresh = RasterTile2D::blank(width, height, PixelFormat::Rgba8).unwrap();
        assert!(fresh.bytes().unwrap().iter().all(|byte| *byte == 0));
        assert!(!fresh.shares_pixels_with(&second));
        // A raster made with `new` has its own buffer; small ones too.
        let own = RasterTile2D::new(width, height, PixelFormat::Rgba8).unwrap();
        assert!(!own.shares_pixels_with(&fresh));
        let small = RasterTile2D::blank(8, 8, PixelFormat::Rgba8).unwrap();
        let other = RasterTile2D::blank(8, 8, PixelFormat::Rgba8).unwrap();
        assert!(!small.shares_pixels_with(&other));
    }

    /// A layer a save still holds is written without copying the parts
    /// nothing was ever drawn on, and the save keeps what it held.
    #[test]
    fn a_shared_raster_copies_only_what_was_drawn() {
        let (width, height) = (700, 600);
        let mut raster = RasterTile2D::new(width, height, PixelFormat::Rgba8).unwrap();
        let at = |x: usize, y: usize| (y * width as usize + x) * 4;
        raster.bytes_mut_in([300, 300, 10, 10]).unwrap()[at(301, 302)] = 7;
        assert!(raster.is_blank_tile(0) && !raster.is_blank_tile(4));
        let kept = raster.clone();
        let copies = crate::shared::copies();
        raster.bytes_mut_in([600, 0, 100, 100]).unwrap()[at(699, 3)] = 9;
        assert_eq!(crate::shared::copies(), copies + 1);
        assert!(!raster.shares_pixels_with(&kept));
        assert_eq!(raster.bytes().unwrap()[at(301, 302)], 7, "copied");
        assert_eq!(kept.bytes().unwrap()[at(699, 3)], 0, "as it was");
        let mut same = kept.clone();
        same.bytes_mut_in([600, 0, 100, 100]).unwrap()[at(699, 3)] = 9;
        assert_eq!(same, raster);
        // The fine part of 16 bits goes the same way.
        raster.set_deep(true);
        raster.parts_mut_in([0, 0, 4, 4]).unwrap().1.unwrap()[2] = 3;
        let kept = raster.clone();
        raster.parts_mut_in([0, 0, 4, 4]).unwrap().1.unwrap()[2] = 5;
        assert_eq!((kept.fine().unwrap()[2], raster.fine().unwrap()[2]), (3, 5));
        assert_eq!(raster.bytes(), kept.bytes());
    }

    /// A raster there is no memory for is an error, not the end of the
    /// program.
    #[test]
    fn a_raster_too_large_for_memory_is_an_error() {
        for make in [RasterTile2D::new, RasterTile2D::blank] {
            for format in [PixelFormat::Rgba8, PixelFormat::RgbaF32] {
                assert!(matches!(
                    make(u32::MAX, u32::MAX, format),
                    Err(CoreError::InvalidBuffer(_))
                ));
            }
        }
    }

    #[test]
    fn string_buffer_respects_char_boundaries() {
        let mut text = StringBuffer::from("héllo");
        assert_eq!(
            text.insert(2, "x"),
            Err(CoreError::NotCharBoundary { offset: 2 })
        );
        text.insert(0, "¡").unwrap();
        assert_eq!(text.as_str(), "¡héllo");
        assert_eq!(text.remove(0.."¡".len()).unwrap(), "¡");
        assert_eq!(
            text.remove(4..99),
            Err(CoreError::OutOfBounds { offset: 99, len: 6 })
        );
    }

    #[test]
    fn pcm_snapshots_share_samples_until_a_tensor_or_audio_write() {
        let before = crate::shared_copies();
        let mut recording = PCMFloat1D::silence(48_000, 2, 480_000).unwrap();
        recording.samples_mut()[0] = 0.25;
        let mut tensor = ComponentData::from(recording.clone());
        let snapshot = tensor.clone();
        assert_eq!(recording.samples.holders(), 3);
        assert_eq!(crate::shared_copies(), before);
        tensor.f32_view_mut().unwrap()[0] = -0.5;
        tensor.f32_view_mut().unwrap()[1] = 0.75;
        assert_eq!(crate::shared_copies(), before + 1);
        recording.samples_mut()[0] = 1.0;
        recording.samples_mut()[1] = 0.5;
        assert_eq!(crate::shared_copies(), before + 2);
        assert_eq!(&snapshot.f32_view().unwrap()[..2], &[0.25, 0.0]);
        assert_eq!(&tensor.f32_view().unwrap()[..2], &[-0.5, 0.75]);
        assert_eq!(&recording.samples()[..2], &[1.0, 0.5]);
    }

    #[test]
    fn shared_pcm_preserves_the_interleaved_wire_format() {
        let recording = PCMFloat1D::new(48_000, 2, vec![1.0, -0.5]).unwrap();
        let snapshot = ComponentData::from(recording.clone());
        let mut out = Writer::new();
        snapshot.encode(&mut out);
        let bytes = out.into_bytes();
        assert_eq!(
            bytes,
            [0x80, 0xbb, 0, 0, 2, 2, 0, 0, 0x80, 0x3f, 0, 0, 0, 0xbf]
        );
        let loaded =
            ComponentData::decode(ComponentKind::PCMFloat1D, &mut Reader::new(&bytes)).unwrap();
        assert_eq!(loaded, snapshot);
        assert_eq!(recording.samples.holders(), 2);
    }

    #[test]
    fn pcm_validates_layout() {
        assert!(PCMFloat1D::new(48_000, 2, vec![0.0; 3]).is_err());
        assert!(PCMFloat1D::new(0, 2, vec![]).is_err());
        let pcm = PCMFloat1D::silence(48_000, 2, 480).unwrap();
        assert_eq!(pcm.frames(), 480);
        assert!((pcm.duration_seconds() - 0.01).abs() < 1e-12);
    }

    #[test]
    fn spline_needs_3n_plus_1_knots_and_hits_endpoints() {
        assert!(VectorSpline2D::new(vec![[0.0, 0.0]; 3], false).is_err());
        let spline =
            VectorSpline2D::new(vec![[0.0, 0.0], [1.0, 2.0], [3.0, 2.0], [4.0, 0.0]], false)
                .unwrap();
        assert_eq!(spline.segment_count(), 1);
        assert_eq!(spline.point_at(0, 0.0), Some([0.0, 0.0]));
        assert_eq!(spline.point_at(0, 1.0), Some([4.0, 0.0]));
        assert_eq!(spline.point_at(0, 0.5), Some([2.0, 1.5]));
        assert_eq!(spline.point_at(1, 0.5), None);
    }

    #[test]
    fn raster_sizes_are_checked() {
        assert!(RasterTile2D::new(0, 4, PixelFormat::Gray8).is_err());
        assert!(RasterTile2D::from_bytes(2, 2, PixelFormat::Rgba8, vec![0; 15]).is_err());
        let tile = RasterTile2D::from_f32(2, 1, vec![0.5; 8]).unwrap();
        assert_eq!(tile.byte_len(), 32);
        assert_eq!(
            ComponentData::from(tile).f32_view().map(<[f32]>::len),
            Some(8)
        );
    }

    #[test]
    fn a_raster_is_written_as_size_format_and_samples() {
        // The bytes 0.0.75 wrote, by hand: two little-endian u32, the
        // format code, a varint count, then the samples.
        let encode = |tile: RasterTile2D| {
            let mut out = Writer::new();
            ComponentData::from(tile).encode(&mut out);
            out.into_bytes()
        };
        let rgba = RasterTile2D::from_bytes(2, 1, PixelFormat::Rgba8, (1..=8).collect()).unwrap();
        assert_eq!(
            encode(rgba),
            [2, 0, 0, 0, 1, 0, 0, 0, 1, 8, 1, 2, 3, 4, 5, 6, 7, 8]
        );
        let gray = RasterTile2D::from_bytes(3, 1, PixelFormat::Gray8, vec![9, 8, 7]).unwrap();
        assert_eq!(encode(gray), [3, 0, 0, 0, 1, 0, 0, 0, 0, 3, 9, 8, 7]);
        let float = RasterTile2D::from_f32(1, 1, vec![0.0, 1.0, -2.0, 0.5]).unwrap();
        assert_eq!(
            encode(float),
            [
                1, 0, 0, 0, 1, 0, 0, 0, 2, 4, 0, 0, 0, 0, 0, 0, 0x80, 0x3F, 0, 0, 0, 0xC0, 0, 0, 0,
                0x3F
            ]
        );
        // A count above 127 takes two varint bytes.
        let wide = RasterTile2D::from_bytes(6, 6, PixelFormat::Rgba8, vec![7; 144]).unwrap();
        let bytes = encode(wide);
        assert_eq!(bytes[..11], [6, 0, 0, 0, 6, 0, 0, 0, 1, 0x90, 0x01]);
        assert_eq!(bytes[11..], [7; 144]);
    }

    #[test]
    fn a_cloned_raster_shares_its_pixels_until_one_is_written() {
        let start = crate::shared_copies();
        let mut layer = RasterTile2D::from_bytes(2, 2, PixelFormat::Rgba8, vec![5; 16]).unwrap();
        assert!(!layer.is_shared());
        // Nobody else holds it: written where it lies.
        let address = layer.bytes().unwrap().as_ptr();
        layer.bytes_mut().unwrap()[0] = 6;
        assert_eq!(layer.bytes().unwrap().as_ptr(), address);
        assert_eq!(crate::shared_copies(), start);

        let snapshot = layer.clone();
        assert!(layer.is_shared() && snapshot.is_shared());
        assert!(layer.shares_pixels_with(&snapshot));
        assert_eq!(snapshot.bytes().unwrap().as_ptr(), address);
        assert_eq!(layer, snapshot);
        assert_eq!(crate::shared_copies(), start, "a clone copies no pixel");

        // A write while the snapshot is alive leaves its bytes as they were.
        layer.bytes_mut().unwrap()[1] = 7;
        assert_eq!(crate::shared_copies(), start + 1);
        assert!(!layer.shares_pixels_with(&snapshot));
        assert_eq!(snapshot.bytes().unwrap()[..2], [6, 5]);
        assert_eq!(snapshot.bytes().unwrap().as_ptr(), address);
        assert_eq!(layer.bytes().unwrap()[..2], [6, 7]);
        assert_ne!(layer, snapshot);
        assert!(!layer.is_shared() && !snapshot.is_shared());
        layer.bytes_mut().unwrap()[2] = 8;
        assert_eq!(crate::shared_copies(), start + 1, "the copy is made once");

        // Once the snapshot is gone, a write copies nothing.
        let mut layer = snapshot.clone();
        drop(snapshot);
        layer.bytes_mut().unwrap()[3] = 9;
        assert_eq!(layer.bytes().unwrap().as_ptr(), address);
        assert_eq!(crate::shared_copies(), start + 1);
        // An 8-bit raster has no float samples to hand out, shared or not.
        assert!(layer.f32_samples_mut().is_none());
    }

    #[test]
    fn float_rasters_share_and_copy_the_same_way() {
        let start = crate::shared_copies();
        let mut layer = RasterTile2D::from_f32(1, 2, vec![0.25; 8]).unwrap();
        let snapshot = layer.clone();
        assert!(layer.shares_pixels_with(&snapshot));
        let mut data = ComponentData::from(layer);
        assert_eq!(crate::shared_copies(), start);
        data.f32_view_mut().unwrap()[0] = 1.0;
        assert_eq!(crate::shared_copies(), start + 1);
        assert_eq!(snapshot.f32_samples().unwrap()[0], 0.25);
        assert_eq!(data.f32_view().unwrap()[0], 1.0);
        layer = data.as_raster().unwrap().clone();
        assert!(layer.bytes_mut().is_none());
        // Rasters of different sample types never share.
        let bytes = RasterTile2D::new(1, 2, PixelFormat::Rgba8).unwrap();
        assert!(!bytes.shares_pixels_with(&snapshot));
    }

    #[test]
    fn mesh_indices_are_checked() {
        assert!(MeshBuffer3D::new(vec![[0.0; 3]; 3], vec![0, 1]).is_err());
        assert!(MeshBuffer3D::new(vec![[0.0; 3]; 3], vec![0, 1, 3]).is_err());
        let quad = MeshBuffer3D::quad(2.0, 1.0);
        assert_eq!((quad.vertex_count(), quad.triangle_count()), (4, 2));
        let data = ComponentData::from(quad);
        assert_eq!(data.f32_view().map(<[f32]>::len), Some(12));
    }

    #[test]
    fn flicks_divide_common_rates() {
        for rate in [24, 25, 30, 48, 50, 60, 90, 100, 120] {
            assert_eq!(FLICKS_PER_SECOND % rate, 0, "{rate} fps");
        }
        for rate in [
            8_000, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 192_000,
        ] {
            assert_eq!(FLICKS_PER_SECOND % rate, 0, "{rate} Hz");
        }
    }

    #[test]
    fn time_span_bounds() {
        let span = TimeSpan::from_seconds(1.0, 0.5).unwrap();
        assert_eq!(span.start(), FLICKS_PER_SECOND);
        assert!(span.contains(span.start()));
        assert!(!span.contains(span.end()));
        assert!(TimeSpan::new(0, -1).is_err());
        assert!(TimeSpan::new(i64::MAX, 1).is_err());
    }

    #[test]
    fn ast_nodes_link_children() {
        let node = ASTNode::new("fn_item", 0..12)
            .unwrap()
            .with_children([EntityId::from_u128(3)]);
        assert_eq!(node.children(), &[EntityId::from_u128(3)]);
        let (start, end) = (5, 1);
        assert!(ASTNode::new("bad", start..end).is_err());
    }

    #[test]
    fn every_built_in_component_round_trips() {
        let components: Vec<ComponentData> = vec![
            StringBuffer::from("héllo").into(),
            PCMFloat1D::new(44_100, 2, vec![0.5, -0.5, 0.25, 1.0])
                .unwrap()
                .into(),
            VectorSpline2D::new(vec![[0.0, 0.0], [1.0, 2.0], [3.0, 2.0], [4.0, 0.0]], true)
                .unwrap()
                .into(),
            RasterTile2D::from_bytes(2, 1, PixelFormat::Rgba8, vec![1, 2, 3, 4, 5, 6, 7, 8])
                .unwrap()
                .into(),
            RasterTile2D::from_f32(1, 1, vec![0.1, 0.2, 0.3, 1.0])
                .unwrap()
                .into(),
            MeshBuffer3D::quad(2.0, 1.0).into(),
            TimeSpan::new(-5, 10).unwrap().into(),
            ASTNode::new("fn_item", 2..9)
                .unwrap()
                .with_children([EntityId::new()])
                .into(),
        ];
        for component in components {
            let mut out = Writer::new();
            component.encode(&mut out);
            let bytes = out.into_bytes();
            let mut input = Reader::new(&bytes);
            assert_eq!(
                ComponentData::decode(component.kind(), &mut input).unwrap(),
                component
            );
            assert!(input.is_empty());
        }
        let mut out = Writer::new();
        out.u32(0);
        out.varint(1);
        out.f32s(&[]);
        let bytes = out.into_bytes();
        assert!(
            ComponentData::decode(ComponentKind::PCMFloat1D, &mut Reader::new(&bytes)).is_err()
        );
        assert_eq!(
            ComponentKind::from_name("RasterTile2D"),
            Some(ComponentKind::RasterTile2D)
        );
    }

    #[test]
    fn kinds_match_variants() {
        let data = ComponentData::from(StringBuffer::from("x"));
        assert_eq!(data.kind(), ComponentKind::StringBuffer);
        assert!(data.f32_view().is_none());
        assert_eq!(ComponentKind::ALL.len(), 7);
    }
}
