//! Classic RIFF AVI. A frame is a JPEG followed by exactly the PCM
//! samples due by its end. Index offsets count from the movi tag.
//! A seekable output keeps only the index and any early audio in RAM.

use super::{
    MovieError, MovieFormat, MovieSettings, MovieSink, MovieSound, PixelFormat, RasterTile2D,
};
use std::collections::VecDeque;
use std::io::{Cursor, Seek, SeekFrom, Write};

#[cfg(test)]
mod tests;

const VIDEO_HEADER: usize = 224;
const AUDIO_HEADER: usize = 100;
const MAX_LEAD: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
struct Packet {
    offset: u32,
    size: u32,
}

impl Packet {
    fn sound_offset(self) -> u32 {
        self.offset + 8 + self.size + self.size % 2
    }
}

/// A Motion JPEG AVI being written frame by frame. The default in-memory
/// writer implements [`MovieSink`]. [`Self::stream`] writes to a seekable
/// destination without retaining the encoded video.
#[derive(Debug)]
pub struct MjpegAvi<W = Cursor<Vec<u8>>> {
    settings: MovieSettings,
    out: W,
    body_len: u32,
    index: Vec<Packet>,
    largest: u32,
    largest_sound: u32,
    /// PCM sent ahead of the corresponding frames.
    queued: VecDeque<u8>,
    /// First packet that still has room for incoming sound and the
    /// number of bytes already filled in it.
    next_sound: usize,
    filled: usize,
    received: u64,
}

fn put(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(tag);
    put(out, body.len() as u32);
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

fn list(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(b"LIST");
    put(out, body.len() as u32 + 4);
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
}

fn io_error(error: std::io::Error) -> MovieError {
    MovieError::Encoder(error.to_string())
}

fn zeros(out: &mut impl Write, mut bytes: usize) -> Result<(), MovieError> {
    const BLOCK: &[u8] = &[0; 4096];
    while bytes > 0 {
        let n = BLOCK.len().min(bytes);
        out.write_all(&BLOCK[..n]).map_err(io_error)?;
        bytes -= n;
    }
    Ok(())
}

fn audio_header(sound: MovieSound, frames: u32, largest: u32) -> Vec<u8> {
    let block = sound.channels * 2;
    let per_second = sound.rate * u32::from(block);
    let mut header = Vec::with_capacity(56);
    header.extend_from_slice(b"auds");
    // Handler, flags, priority/language, initial frames, scale, rate,
    // start, length in samples, buffer, quality, sample size, rectangle.
    for value in [
        0,
        0,
        0,
        0,
        u32::from(block),
        per_second,
        0,
        frames,
        largest,
        u32::MAX,
        u32::from(block),
        0,
        0,
    ] {
        put(&mut header, value);
    }
    let mut format = Vec::with_capacity(16);
    format.extend_from_slice(&1_u16.to_le_bytes()); // WAVE_FORMAT_PCM
    format.extend_from_slice(&sound.channels.to_le_bytes());
    put(&mut format, sound.rate);
    put(&mut format, per_second);
    format.extend_from_slice(&block.to_le_bytes());
    format.extend_from_slice(&16_u16.to_le_bytes());
    let mut stream = Vec::new();
    chunk(&mut stream, b"strh", &header);
    chunk(&mut stream, b"strf", &format);
    stream
}

/// `frame` as the JPEG a movie of `settings` holds.
pub(super) fn jpeg_frame(
    frame: &RasterTile2D,
    settings: &MovieSettings,
) -> Result<Vec<u8>, MovieError> {
    if (frame.width(), frame.height()) != (settings.width, settings.height) {
        return Err(MovieError::WrongSize);
    }
    if frame.format() != PixelFormat::Rgba8 || frame.bytes().is_none() {
        return Err(MovieError::NoPixels);
    }
    crate::encode_as(frame, "jpg", settings.quality.jpeg_quality(), 1).map_err(MovieError::Encoder)
}

impl MjpegAvi {
    /// A silent video of `width` by `height` pictures, `fps` a second.
    #[must_use]
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        Self::start(
            MovieSettings::new(width, height, fps.max(1)),
            Cursor::default(),
        )
    }

    /// Begins a Motion JPEG AVI as a [`MovieSink`].
    ///
    /// # Errors
    /// Settings [`MovieSettings::check`] refuses for this format.
    pub fn sink(settings: MovieSettings) -> Result<Self, MovieError> {
        Self::stream(settings, Cursor::default())
    }

    /// The finished in-memory file. Every size check happens on input.
    #[must_use]
    pub fn finish(mut self) -> Vec<u8> {
        self.complete().expect("writing to a memory cursor");
        self.out.into_inner()
    }
}

impl<W: Write + Seek> MjpegAvi<W> {
    fn start(settings: MovieSettings, out: W) -> Self {
        Self {
            settings,
            out,
            body_len: 0,
            index: Vec::new(),
            largest: 0,
            largest_sound: 0,
            queued: VecDeque::new(),
            next_sound: 0,
            filled: 0,
            received: 0,
        }
    }

    /// Write an AVI to an empty stream positioned at zero. Finish with
    /// [`Self::finish_stream`] before committing a temporary file.
    ///
    /// # Errors
    /// Unusable frame, rate or sound settings.
    pub fn stream(settings: MovieSettings, out: W) -> Result<Self, MovieError> {
        settings.check(MovieFormat::MjpegAvi)?;
        Ok(Self::start(settings, out))
    }

    fn header_len(&self) -> usize {
        VIDEO_HEADER
            + if self.settings.sound.is_some() {
                AUDIO_HEADER
            } else {
                0
            }
    }

    fn index_len(&self, frames: usize) -> u64 {
        frames as u64
            * if self.settings.sound.is_some() {
                32
            } else {
                16
            }
    }

    fn pcm_len(&self, frames: usize) -> u64 {
        self.settings.sound_frames(frames)
            * self.settings.sound.map_or(0, |s| 2 * u64::from(s.channels))
    }

    fn audio_bytes(&self, i: usize) -> usize {
        (self.pcm_len(i + 1) - self.pcm_len(i)) as usize
    }

    /// Exact total including both streams, padding, all headers and idx1.
    fn size(&self, frames: usize, body_len: u64) -> Result<u32, MovieError> {
        let total = self.header_len() as u64 + body_len + 8 + self.index_len(frames);
        u32::try_from(total).map_err(|_| MovieError::AviFull)
    }

    /// Adds a frame already encoded as a JPEG of the video's size.
    ///
    /// # Errors
    /// Rejects a file that no longer fits a classic RIFF size field or
    /// a failed write. Discard the partial stream on error.
    pub fn push_jpeg(&mut self, jpeg: &[u8]) -> Result<(), MovieError> {
        let i = self.frames();
        let size = u32::try_from(jpeg.len()).map_err(|_| MovieError::AviFull)?;
        let packet = Packet {
            offset: self.body_len + 4,
            size,
        };
        let pcm = self.audio_bytes(i);
        let extra = if pcm == 0 { 0 } else { 8 + pcm as u64 };
        let body_len = u64::from(self.body_len) + 8 + u64::from(size) + u64::from(size % 2) + extra;
        self.size(i + 1, body_len)?;
        self.index.try_reserve(1).map_err(|_| MovieError::AviFull)?;
        if i == 0 {
            let header_len = self.header_len();
            zeros(&mut self.out, header_len)?;
        }
        self.write_chunk(b"00dc", size)?;
        self.out.write_all(jpeg).map_err(io_error)?;
        if size % 2 == 1 {
            self.out.write_all(&[0]).map_err(io_error)?;
        }
        self.index.push(packet);
        self.body_len = body_len as u32;
        self.largest = self.largest.max(size);
        if pcm > 0 {
            self.write_chunk(b"01wb", pcm as u32)?;
            self.largest_sound = self.largest_sound.max(pcm as u32);
            // If the caller supplies sound later, reserve silence in the
            // right place now. The normal movie path fills it immediately.
            let written = if self.next_sound == i {
                self.flush_pcm()?
            } else {
                0
            };
            zeros(&mut self.out, pcm - written)?;
        }
        Ok(())
    }

    fn write_chunk(&mut self, tag: &[u8; 4], size: u32) -> Result<(), MovieError> {
        self.out.write_all(tag).map_err(io_error)?;
        self.out.write_all(&size.to_le_bytes()).map_err(io_error)
    }

    fn flush_pcm(&mut self) -> Result<usize, MovieError> {
        let remaining = self.audio_bytes(self.next_sound) - self.filled;
        let n = remaining.min(self.queued.len());
        let (a, b) = self.queued.as_slices();
        let first = n.min(a.len());
        self.out.write_all(&a[..first]).map_err(io_error)?;
        self.out.write_all(&b[..n - first]).map_err(io_error)?;
        self.queued.drain(..n);
        if n == remaining {
            self.next_sound += 1;
            self.filled = 0;
        } else {
            self.filled += n;
        }
        Ok(n)
    }

    /// Adds interleaved audio before, between or after the pictures.
    /// Missing samples stay silent and samples after the last frame
    /// are discarded. Send up to 16 MiB of PCM ahead of the pictures.
    ///
    /// # Errors
    /// Missing sound track, partial sample frames, excessive audio lead
    /// or an I/O failure.
    pub fn write_sound(&mut self, samples: &[f32]) -> Result<(), MovieError> {
        let sound = self.settings.sound.ok_or(MovieError::NoSoundTrack)?;
        if !samples.len().is_multiple_of(usize::from(sound.channels)) {
            return Err(MovieError::BadSound);
        }
        let received = self.received.saturating_add(samples.len() as u64 * 2);
        if received > self.pcm_len(self.frames()) + MAX_LEAD {
            return Err(MovieError::SoundAhead);
        }
        let mut restore = false;
        for block in samples.chunks(8192) {
            self.queued
                .try_reserve(block.len() * 2)
                .map_err(|_| MovieError::AviFull)?;
            self.queued.extend(block.iter().flat_map(|value| {
                ((value.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()
            }));
            while !self.queued.is_empty() && self.next_sound < self.frames() {
                let packet = self.index[self.next_sound];
                let position = self.header_len() as u64 - 4
                    + u64::from(packet.sound_offset())
                    + 8
                    + self.filled as u64;
                self.out.seek(SeekFrom::Start(position)).map_err(io_error)?;
                restore = true;
                self.flush_pcm()?;
            }
        }
        self.received = received;
        if restore {
            let end = self.header_len() as u64 + u64::from(self.body_len);
            self.out.seek(SeekFrom::Start(end)).map_err(io_error)?;
        }
        Ok(())
    }

    /// Adds `tile` as a frame, a JPEG at `quality` over white.
    ///
    /// # Errors
    /// If the tile is not the video's size or will not encode.
    pub fn push_frame(&mut self, tile: &RasterTile2D, quality: u8) -> Result<(), String> {
        if tile.width() != self.settings.width || tile.height() != self.settings.height {
            return Err(format!(
                "every frame is {} by {} pixels",
                self.settings.width, self.settings.height
            ));
        }
        let jpeg = crate::encode_as(tile, "jpg", quality, 1)?;
        self.push_jpeg(&jpeg).map_err(|error| error.to_string())
    }

    /// Encodes a frame using the quality requested at creation.
    ///
    /// # Errors
    /// An invalid frame, size limit, JPEG error or I/O failure.
    pub fn write_frame(&mut self, frame: &RasterTile2D) -> Result<(), MovieError> {
        self.push_jpeg(&jpeg_frame(frame, &self.settings)?)
    }

    /// How many frames it has.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.index.len()
    }

    fn header(&self, file_size: u32) -> Vec<u8> {
        let frames = self.frames() as u32;
        let (numerator, denominator) = self.settings.rate;
        let fps = numerator.div_ceil(denominator).max(1);
        let micros = u64::from(denominator) * 1_000_000 / u64::from(numerator);
        let audio = self.settings.sound;
        let per_second = audio.map_or(0, |s| s.rate * 2 * u32::from(s.channels));
        let mut avih = Vec::with_capacity(56);
        put(&mut avih, u32::try_from(micros).unwrap_or(u32::MAX));
        put(
            &mut avih,
            self.largest.saturating_mul(fps).saturating_add(per_second),
        );
        put(&mut avih, 0);
        put(&mut avih, if audio.is_some() { 0x110 } else { 0x10 });
        put(&mut avih, frames);
        put(&mut avih, 0);
        put(&mut avih, 1 + u32::from(audio.is_some()));
        put(&mut avih, self.largest.max(self.largest_sound));
        put(&mut avih, self.settings.width);
        put(&mut avih, self.settings.height);
        for _ in 0..4 {
            put(&mut avih, 0);
        }
        let mut strh = Vec::with_capacity(56);
        strh.extend_from_slice(b"vids");
        strh.extend_from_slice(b"MJPG");
        put(&mut strh, 0);
        put(&mut strh, 0); // Priority and language.
        put(&mut strh, 0);
        put(&mut strh, denominator); // Scale over rate is the frame time.
        put(&mut strh, numerator);
        put(&mut strh, 0);
        put(&mut strh, frames);
        put(&mut strh, self.largest);
        put(&mut strh, u32::MAX);
        put(&mut strh, 0);
        let (w, h) = (
            self.settings.width.min(0x7FFF) as u16,
            self.settings.height.min(0x7FFF) as u16,
        );
        for value in [0_u16, 0, w, h] {
            strh.extend_from_slice(&value.to_le_bytes());
        }
        let mut strf = Vec::with_capacity(40);
        put(&mut strf, 40);
        put(&mut strf, self.settings.width);
        put(&mut strf, self.settings.height);
        strf.extend_from_slice(&1_u16.to_le_bytes());
        strf.extend_from_slice(&24_u16.to_le_bytes());
        strf.extend_from_slice(b"MJPG");
        put(
            &mut strf,
            self.settings
                .width
                .saturating_mul(self.settings.height)
                .saturating_mul(3),
        );
        for _ in 0..4 {
            put(&mut strf, 0);
        }
        let mut strl = Vec::new();
        chunk(&mut strl, b"strh", &strh);
        chunk(&mut strl, b"strf", &strf);
        let mut hdrl = Vec::new();
        chunk(&mut hdrl, b"avih", &avih);
        list(&mut hdrl, b"strl", &strl);

        if let Some(sound) = audio {
            let samples = self.settings.sound_frames(self.frames()) as u32;
            list(
                &mut hdrl,
                b"strl",
                &audio_header(sound, samples, self.largest_sound),
            );
        }
        let mut out = Vec::with_capacity(self.header_len());
        out.extend_from_slice(b"RIFF");
        put(&mut out, file_size - 8);
        out.extend_from_slice(b"AVI ");
        list(&mut out, b"hdrl", &hdrl);
        out.extend_from_slice(b"LIST");
        put(&mut out, self.body_len + 4);
        out.extend_from_slice(b"movi");
        debug_assert_eq!(out.len(), self.header_len());
        out
    }

    fn complete(&mut self) -> Result<usize, MovieError> {
        let size = self.size(self.frames(), u64::from(self.body_len))?;
        if self.frames() == 0 {
            let header_len = self.header_len();
            zeros(&mut self.out, header_len)?;
        }
        self.write_chunk(b"idx1", self.index_len(self.frames()) as u32)?;
        let mut block = Vec::with_capacity(8192);
        for (i, packet) in self.index.iter().enumerate() {
            block.extend_from_slice(b"00dc");
            put(&mut block, 0x10); // Every JPEG is a key frame.
            put(&mut block, packet.offset);
            put(&mut block, packet.size);
            if self.settings.sound.is_some() {
                block.extend_from_slice(b"01wb");
                put(&mut block, 0x10);
                put(&mut block, packet.sound_offset());
                put(&mut block, self.audio_bytes(i) as u32);
            }
            if block.len() >= 8192 {
                self.out.write_all(&block).map_err(io_error)?;
                block.clear();
            }
        }
        self.out.write_all(&block).map_err(io_error)?;
        let header = self.header(size);
        self.out.rewind().map_err(io_error)?;
        self.out.write_all(&header).map_err(io_error)?;
        self.out
            .seek(SeekFrom::Start(u64::from(size)))
            .map_err(io_error)?;
        Ok(size as usize)
    }

    /// Writes the index, fills the headers and returns the final file size.
    ///
    /// # Errors
    /// No frames were supplied, or a write or seek failed.
    pub fn finish_stream(mut self) -> Result<usize, MovieError> {
        if self.index.is_empty() {
            return Err(MovieError::NoFrames);
        }
        self.complete()
    }
}

impl MovieSink for MjpegAvi {
    fn format(&self) -> MovieFormat {
        MovieFormat::MjpegAvi
    }
    fn settings(&self) -> &MovieSettings {
        &self.settings
    }
    fn push_frame(&mut self, frame: &RasterTile2D) -> Result<(), MovieError> {
        self.write_frame(frame)
    }
    fn push_sound(&mut self, samples: &[f32]) -> Result<(), MovieError> {
        self.write_sound(samples)
    }
    fn frames(&self) -> usize {
        self.index.len()
    }
    fn finish(mut self: Box<Self>) -> Result<Vec<u8>, MovieError> {
        if self.index.is_empty() {
            return Err(MovieError::NoFrames);
        }
        self.complete()?;
        Ok(self.out.into_inner())
    }
}
