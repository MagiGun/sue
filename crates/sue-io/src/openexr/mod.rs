//! OpenEXR files: the way pictures and renders go to and from Nuke, After
//! Effects, Blender and Fusion.
//!
//! [`read`] gives a file's parts and channels as they are stored: linear
//! light, color multiplied by its alpha, each part in a window of its own
//! that need not match the picture's. [`write`] writes one part with every
//! channel under its own name, ZIP compressed. [`File::picture`] and
//! [`encode`] go between that and Sue's straight sRGB pixels.
//!
//! Every size is held against a limit before memory is taken for it, so a
//! damaged file gives a plain message. The texts are in `io.ftl`.

mod format;
mod picture;
#[cfg(test)]
mod tests;

use std::io::Cursor;

use exr::block::chunk::{Chunk, CompressedBlock};
use exr::block::writer::ChunksWriter;
use exr::block::{self, UncompressedBlock};
use exr::meta::header::Header;
use exr::meta::{BlockDescription, attribute as attr};
use exr::prelude::{Compression, IntegerBounds, SampleType, Vec2, f16};

pub use format::OpenExrFormat;
pub use picture::{Layer, ORDER, Picture, color, encode, linear, pixels};

/// The longest side of a picture or a part.
const MAX_SIDE: usize = 20_000;
/// The most parts, and the most channels in all of them.
const MAX_PARTS: usize = 256;
const MAX_CHANNELS: usize = 1024;
/// The most bytes the channels may take once unpacked.
const MAX_BYTES: u64 = if usize::BITS >= 64 {
    2 << 30
} else {
    256 << 20
};

pub(crate) const BROKEN: &str = "the OpenEXR file is damaged";
pub(crate) const DEEP: &str = "Sue cannot read deep OpenEXR files";
pub(crate) const PACKED: &str = "Sue cannot read this kind of OpenEXR file";
pub(crate) const LARGE: &str = "the OpenEXR file is too large";
pub(crate) const EMPTY: &str = "the OpenEXR file has no pictures";

/// The primaries and white of sRGB: red, green, blue, white.
pub const REC709: [[f32; 2]; 4] = [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06], [0.3127, 0.329]];

/// A rectangle of pixels. Its corner may be negative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl Window {
    /// A window of this size with its corner at 0, 0.
    #[must_use]
    pub fn of(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            ..Self::default()
        }
    }

    fn area(self) -> usize {
        self.width as usize * self.height as usize
    }

    fn bounds(self) -> IntegerBounds {
        IntegerBounds::new(
            (self.x, self.y),
            (self.width as usize, self.height as usize),
        )
    }

    fn from_bounds(bounds: IntegerBounds) -> Self {
        Self {
            x: bounds.position.0,
            y: bounds.position.1,
            width: bounds.size.0 as u32,
            height: bounds.size.1 as u32,
        }
    }
}

/// A channel's values, row by row from the top.
#[derive(Clone, Debug, PartialEq)]
pub enum Samples {
    /// 16-bit float.
    Half(Vec<f16>),
    /// 32-bit float.
    Float(Vec<f32>),
    /// Whole numbers, as object ids are kept.
    Uint(Vec<u32>),
}

impl Samples {
    /// 16-bit floats of `values`.
    #[must_use]
    pub fn half(values: impl IntoIterator<Item = f32>) -> Self {
        Self::Half(values.into_iter().map(f16::from_f32).collect())
    }

    fn len(&self) -> usize {
        match self {
            Self::Half(values) => values.len(),
            Self::Float(values) => values.len(),
            Self::Uint(values) => values.len(),
        }
    }

    /// The value at `index`, as a number.
    #[must_use]
    pub fn get(&self, index: usize) -> f32 {
        match self {
            Self::Half(values) => values[index].to_f32(),
            Self::Float(values) => values[index],
            Self::Uint(values) => values[index] as f32,
        }
    }

    fn kind(&self) -> SampleType {
        match self {
            Self::Half(_) => SampleType::F16,
            Self::Float(_) => SampleType::F32,
            Self::Uint(_) => SampleType::U32,
        }
    }

    fn blank(kind: SampleType, count: usize) -> Result<Self, &'static str> {
        fn zeros<T: Clone + Default>(count: usize) -> Result<Vec<T>, &'static str> {
            let mut values = Vec::new();
            values.try_reserve_exact(count).map_err(|_| LARGE)?;
            values.resize(count, T::default());
            Ok(values)
        }
        Ok(match kind {
            SampleType::F16 => Self::Half(zeros(count)?),
            SampleType::F32 => Self::Float(zeros(count)?),
            SampleType::U32 => Self::Uint(zeros(count)?),
        })
    }
}

/// One named channel, such as `R`, `Z` or `shadow.A`.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    /// Its name, the layer before the last dot.
    pub name: String,
    /// One value for each pixel of the part's window.
    pub samples: Samples,
}

/// One picture of a file. Most files have a single part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    /// Its name, empty when it has none.
    pub name: String,
    /// The pixels it holds, in the coordinates of [`File::window`].
    pub window: Window,
    /// Its channels.
    pub channels: Vec<Channel>,
}

/// What an OpenEXR file holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    /// The picture's frame. A part may reach past it or fill less of it.
    pub window: Window,
    /// The parts.
    pub parts: Vec<Part>,
    /// The primaries and white of its colors. None means [`REC709`].
    pub colors: Option<[[f32; 2]; 4]>,
    /// Frames each second, as a fraction.
    pub rate: Option<[u32; 2]>,
    /// The number of its frame.
    pub frame: Option<i32>,
    /// Its text attributes.
    pub texts: Vec<(String, String)>,
}

/// Whether `bytes` start as an OpenEXR file does.
#[must_use]
pub fn is_exr(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01])
}

/// The texts [`read`] fails with.
#[cfg(test)]
pub(crate) const TEXTS: [&str; 5] = [BROKEN, DEEP, PACKED, LARGE, EMPTY];

fn broken(error: exr::error::Error) -> &'static str {
    match error {
        exr::error::Error::NotSupported(_) => PACKED,
        _ => BROKEN,
    }
}

/// The size of the picture in a file, from its first bytes alone.
#[must_use]
pub fn size(bytes: &[u8]) -> Option<[u32; 2]> {
    let reader = block::read(Cursor::new(bytes), false).ok()?;
    check(reader.headers(), bytes.len()).ok()?;
    let window = describe(reader.headers()).window;
    Some([window.width, window.height])
}

/// Reads a file whole: any mix of parts, scan lines or tiles, whichever
/// way it is packed. Of a file with smaller copies, the full size is read.
///
/// # Errors
/// A damaged file, deep data, channels of different sizes, or more pixels
/// than Sue holds.
pub fn read(bytes: &[u8]) -> Result<File, &'static str> {
    if bytes.get(5).is_some_and(|flags| flags & 8 != 0) && is_exr(bytes) {
        return Err(DEEP);
    }
    let reader = block::read(Cursor::new(bytes), false).map_err(broken)?;
    check(reader.headers(), bytes.len())?;
    let meta = reader.meta_data().clone();
    let mut file = describe(&meta.headers);
    for header in &meta.headers {
        let window = Window::from_bounds(header.data_window());
        let channels = header
            .channels
            .list
            .iter()
            .map(|channel| {
                Ok(Channel {
                    name: text(&channel.name),
                    samples: Samples::blank(channel.sample_type, window.area())?,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        file.parts.push(Part {
            name: header
                .own_attributes
                .layer_name
                .as_ref()
                .map_or_else(String::new, text),
            window,
            channels,
        });
    }
    let mut chunks = reader.all_chunks(false).map_err(broken)?;
    loop {
        // A few at a time, so that only those are held unpacked.
        let batch = chunks
            .by_ref()
            .take(cores() * 4)
            .collect::<Result<Vec<_>, _>>()
            .map_err(broken)?;
        if batch.is_empty() {
            return Ok(file);
        }
        for block in on_cores(batch, |chunk| unpack(chunk, &meta)) {
            let Some(block) = block? else { continue };
            let header = &meta.headers[block.index.layer];
            let part = &mut file.parts[block.index.layer];
            for line in block.lines(&header.channels) {
                let at = line.location;
                let start = at.position.1 * part.window.width as usize + at.position.0;
                let row = start..start + at.sample_count;
                match &mut part.channels[at.channel].samples {
                    Samples::Half(values) => line.read_samples_into_slice(&mut values[row]),
                    Samples::Float(values) => line.read_samples_into_slice(&mut values[row]),
                    Samples::Uint(values) => line.read_samples_into_slice(&mut values[row]),
                }
                .map_err(broken)?;
            }
        }
    }
}

fn text(text: &attr::Text) -> String {
    String::from_utf8_lossy(text.as_slice()).into_owned()
}

/// Holds what the headers ask for against the limits. Nothing has been
/// allocated for the pixels yet.
fn check(headers: &[Header], length: usize) -> Result<(), &'static str> {
    if headers.len() > MAX_PARTS {
        return Err(LARGE);
    }
    let (mut channels, mut bytes, mut chunks) = (0, 0_u64, 0_u64);
    for header in headers {
        let display = header.shared_attributes.display_window.size;
        let tile = match header.blocks {
            BlockDescription::Tiles(tiles) => tiles.tile_size,
            BlockDescription::ScanLines => Vec2(1, 1),
        };
        for side in [display, header.layer_size, tile] {
            if side.0 == 0 || side.1 == 0 {
                return Err(BROKEN);
            }
            if side.0 > MAX_SIDE || side.1 > MAX_SIDE {
                return Err(LARGE);
            }
        }
        let list = &header.channels.list;
        if list.iter().any(|channel| channel.sampling != Vec2(1, 1)) {
            return Err(PACKED);
        }
        if list.is_empty() {
            return Err(BROKEN);
        }
        channels += list.len();
        bytes += header.layer_size.area() as u64 * header.channels.bytes_per_pixel as u64;
        chunks += header.chunk_count as u64;
    }
    if channels > MAX_CHANNELS || bytes > MAX_BYTES {
        return Err(LARGE);
    }
    // Each block has a place in the offset table and a head of its own.
    if chunks * 16 > length as u64 {
        return Err(BROKEN);
    }
    Ok(())
}

/// What the headers say about the whole file.
fn describe(headers: &[Header]) -> File {
    let shared = &headers[0].shared_attributes;
    let mut file = File {
        window: Window::from_bounds(shared.display_window),
        colors: shared
            .chromaticities
            .map(|c| [c.red, c.green, c.blue, c.white].map(|Vec2(x, y)| [x, y])),
        ..File::default()
    };
    for header in headers {
        let own = &header.own_attributes;
        if let Some((frames, seconds)) = own.frames_per_second
            && let Ok(frames) = u32::try_from(frames)
        {
            file.rate = Some([frames, seconds]);
        }
        for (name, value) in own.other.iter().chain(&shared.other) {
            match value {
                attr::AttributeValue::I32(frame) if name.as_slice() == b"imageCounter" => {
                    file.frame = Some(*frame);
                }
                attr::AttributeValue::Text(value) => file.texts.push((text(name), text(value))),
                _ => {}
            }
        }
    }
    file.texts.sort();
    file.texts.dedup();
    file
}

/// Unpacks a block, unless it belongs to one of the smaller copies.
fn unpack(
    chunk: Chunk,
    meta: &exr::meta::MetaData,
) -> Result<Option<UncompressedBlock>, &'static str> {
    let header = meta.headers.get(chunk.layer_index).ok_or(BROKEN)?;
    let data = match &chunk.compressed_block {
        CompressedBlock::ScanLine(block) => &block.compressed_pixels_le,
        CompressedBlock::Tile(block) if block.coordinates.level_index != Vec2(0, 0) => {
            return Ok(None);
        }
        CompressedBlock::Tile(block) => &block.compressed_pixels_le,
        _ => return Err(DEEP),
    };
    let area = header.max_block_pixel_size();
    let area = area.0.min(header.layer_size.0) * area.1.min(header.layer_size.1);
    if !honest(
        header.compression,
        data,
        area * header.channels.bytes_per_pixel,
    ) {
        return Err(BROKEN);
    }
    UncompressedBlock::decompress_chunk(chunk, meta, false)
        .map(Some)
        .map_err(broken)
}

/// Whether a block unpacks to no more than `most` bytes, for the two ways
/// of packing where the decoder takes the file's word for it.
fn honest(compression: Compression, data: &[u8], most: usize) -> bool {
    match compression {
        Compression::RLE => data.len() >= most || run_length(data) <= most + 256,
        Compression::DWAA(_) | Compression::DWAB(_) => {
            let word = |index: usize| {
                let bytes = data.get(index * 8..index * 8 + 8)?;
                usize::try_from(u64::from_le_bytes(bytes.try_into().ok()?)).ok()
            };
            // The sizes a DWA block starts with: plain bytes unpacked, then
            // the packed size of each section, runs, runs unpacked, and how
            // many values the two others hold.
            let words: Option<Vec<usize>> = (0..10).map(word).collect();
            let Some(words) = words else {
                return data.is_empty();
            };
            // The frequencies are made of whole squares of 8 by 8.
            let room = most.saturating_mul(2) + (1 << 20);
            if [1, 6, 7, 8, 9].iter().any(|&index| words[index] > room) {
                return false;
            }
            if words[7] == 0 {
                return true;
            }
            // The runs come last, packed once more.
            let runs = data.len().checked_sub(words[5]).map(|start| &data[start..]);
            runs.and_then(|runs| {
                miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(runs, room).ok()
            })
            .is_some_and(|runs| run_length(&runs) <= room)
        }
        _ => true,
    }
}

/// How many bytes run-length packed bytes unpack to.
fn run_length(data: &[u8]) -> usize {
    let (mut at, mut length) = (0, 0);
    while at < data.len() {
        let count = data[at] as i8;
        let run = usize::from(count.unsigned_abs());
        if count < 0 {
            length += run;
            at += run + 1;
        } else {
            length += run + 1;
            at += 2;
        }
    }
    length
}

/// Whether a picture of this size with so many channels, `bytes` for each
/// pixel in all, stays within what Sue reads again.
///
/// # Errors
/// More than that.
pub fn room(window: Window, channels: usize, bytes: usize) -> Result<(), &'static str> {
    let sides = [window.width, window.height];
    let fits = sides.iter().all(|side| *side as usize <= MAX_SIDE)
        && channels <= MAX_CHANNELS
        && window.area() as u64 * bytes as u64 <= MAX_BYTES;
    if fits { Ok(()) } else { Err(LARGE) }
}

/// Writes a file: ZIP compressed scan lines.
///
/// # Errors
/// A file with no pixels, or channels that do not fill their window.
pub fn write(file: &File) -> Result<Vec<u8>, String> {
    let name = |text: &str| attr::Text::from_slice_unchecked(text.as_bytes());
    let mut long = false;
    let mut order = Vec::new();
    let mut headers = exr::meta::Headers::new();
    for part in &file.parts {
        let mut channels: Vec<&Channel> = part.channels.iter().collect();
        channels.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        if channels
            .iter()
            .any(|channel| channel.samples.len() != part.window.area())
        {
            return Err("a channel does not fill its picture".to_owned());
        }
        long |= channels.iter().any(|channel| channel.name.len() > 31);
        let size = Vec2(part.window.width as usize, part.window.height as usize);
        let list = channels
            .iter()
            .map(|channel| {
                attr::ChannelDescription::new(name(&channel.name), channel.samples.kind(), false)
            })
            .collect();
        let mut header = Header::new(name(&part.name), size, list)
            .with_encoding(
                Compression::ZIP16,
                BlockDescription::ScanLines,
                attr::LineOrder::Increasing,
            )
            .with_display_window(file.window.bounds())
            .with_position(Vec2(part.window.x, part.window.y));
        header.shared_attributes.chromaticities = file.colors.map(|colors| {
            let [red, green, blue, white] = colors.map(|[x, y]| Vec2(x, y));
            attr::Chromaticities {
                red,
                green,
                blue,
                white,
            }
        });
        let own = &mut header.own_attributes;
        if part.name.is_empty() {
            own.layer_name = None;
        }
        own.frames_per_second = file
            .rate
            .and_then(|[frames, seconds]| Some((i32::try_from(frames).ok()?, seconds)));
        if let Some(frame) = file.frame {
            own.other
                .insert(name("imageCounter"), attr::AttributeValue::I32(frame));
        }
        for (key, value) in &file.texts {
            own.other
                .insert(name(key), attr::AttributeValue::Text(name(value)));
        }
        headers.push(header);
        order.push(channels);
    }
    let mut out = Cursor::new(Vec::new());
    block::write(&mut out, headers, true, |meta, writer| {
        let mut blocks = meta.enumerate_ordered_header_block_indices();
        loop {
            let batch: Vec<_> = blocks.by_ref().take(cores() * 4).collect();
            if batch.is_empty() {
                return Ok(());
            }
            for packed in on_cores(batch, |(index, block)| {
                let channels = &order[block.layer];
                let pixels = UncompressedBlock::from_lines(
                    &meta.headers[block.layer].channels,
                    block,
                    |line| {
                        let at = line.location;
                        let start = at.position.1 * meta.headers[block.layer].layer_size.0;
                        let row = start..start + at.sample_count;
                        let written = match &channels[at.channel].samples {
                            Samples::Half(values) => line.write_samples_from_slice(&values[row]),
                            Samples::Float(values) => line.write_samples_from_slice(&values[row]),
                            Samples::Uint(values) => line.write_samples_from_slice(&values[row]),
                        };
                        debug_assert!(written.is_ok(), "a line is as wide as its picture");
                    },
                );
                pixels
                    .compress_to_chunk(&meta.headers)
                    .map(|chunk| (index, chunk))
            }) {
                let (index, chunk) = packed?;
                writer.write_chunk(index, chunk)?;
            }
        }
    })
    .map_err(|error| error.to_string())?;
    let mut bytes = out.into_inner();
    if long {
        // The writer looks at the names of attributes only.
        bytes[5] |= 4;
    }
    Ok(bytes)
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

/// Does `work` on every item, on every core, and gives the results in
/// order. Where threads cannot start (a browser), it runs here.
fn on_cores<I: Send, O: Send>(items: Vec<I>, work: impl Fn(I) -> O + Sync) -> Vec<O> {
    let threads = if cfg!(target_family = "wasm") {
        1
    } else {
        cores().min(items.len())
    };
    if threads < 2 {
        return items.into_iter().map(work).collect();
    }
    let size = items.len().div_ceil(threads);
    let mut parts: Vec<Vec<I>> = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        if index % size == 0 {
            parts.push(Vec::with_capacity(size));
        }
        parts.last_mut().expect("pushed above").push(item);
    }
    let work = &work;
    std::thread::scope(|scope| {
        let threads: Vec<_> = parts
            .into_iter()
            .map(|part| scope.spawn(move || part.into_iter().map(work).collect::<Vec<O>>()))
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| {
                thread
                    .join()
                    .unwrap_or_else(|p| std::panic::resume_unwind(p))
            })
            .collect()
    })
}
