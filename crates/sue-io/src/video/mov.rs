//! A QuickTime movie of ProRes pictures and 24-bit PCM sound, after
//! Apple's published QuickTime File Format. The pictures and the sound
//! due under each go straight to the output; the index follows them, so
//! only a few numbers for each frame stay in memory and a movie may be
//! as long as the disk.

use std::io::{Cursor, Seek, SeekFrom, Write};

use super::prores::{FramePixels, ProRes, ProResProfile};
use super::{MovieError, MovieFormat, MovieSettings, MovieSink, mp4_wrap};
use sue_core::RasterTile2D;

#[cfg(test)]
mod tests;

/// Bytes of a PCM sample.
const DEEP: usize = 3;
/// The file type box; the media data box follows it at once.
const TYPE: [u8; 20] = *b"\0\0\0\x14ftypqt  \x20\x05\x03\0qt  ";
/// The most sound kept for frames still to come.
const MOST_AHEAD: usize = 16 * 1024 * 1024;

/// A ProRes movie being written frame by frame, into memory or
/// ([`Self::stream`]) any output that can seek.
#[derive(Debug)]
pub struct ProResMov<W = Cursor<Vec<u8>>> {
    settings: MovieSettings,
    profile: ProResProfile,
    encoder: ProRes,
    out: W,
    /// Where the next byte goes.
    at: u64,
    /// Where each frame is and its size.
    frames: Vec<(u64, u32)>,
    /// Where each piece of sound is and its sample frames.
    pieces: Vec<(u64, u32)>,
    /// Sound for frames still to come.
    queued: Vec<u8>,
    /// Sample frames written.
    sounded: u64,
}

impl ProResMov {
    /// Begins a movie in memory as a [`MovieSink`].
    ///
    /// # Errors
    /// Settings [`MovieSettings::check`] refuses.
    pub fn sink(profile: ProResProfile, settings: MovieSettings) -> Result<Self, MovieError> {
        Self::stream(profile, settings, Cursor::default())
    }
}

fn format_of(profile: ProResProfile) -> MovieFormat {
    match profile {
        ProResProfile::Hq422 => MovieFormat::ProRes422,
        ProResProfile::P4444 => MovieFormat::ProRes4444,
    }
}

fn io_error(error: std::io::Error) -> MovieError {
    MovieError::Encoder(error.to_string())
}

impl<W: Write + Seek> ProResMov<W> {
    /// Begins a movie in an empty output.
    ///
    /// # Errors
    /// Settings [`MovieSettings::check`] refuses, or a failed write.
    pub fn stream(
        profile: ProResProfile,
        settings: MovieSettings,
        out: W,
    ) -> Result<Self, MovieError> {
        settings.check(format_of(profile))?;
        let mut movie = Self {
            settings,
            profile,
            encoder: ProRes::new(profile, settings.width, settings.height, settings.rate),
            out,
            at: 0,
            frames: Vec::new(),
            pieces: Vec::new(),
            queued: Vec::new(),
            sounded: 0,
        };
        movie.write(&TYPE)?;
        // Room for a data box longer than 4 GB, filled in at the end.
        movie.write(&[0; 16])?;
        Ok(movie)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), MovieError> {
        self.out.write_all(bytes).map_err(io_error)?;
        self.at += bytes.len() as u64;
        Ok(())
    }

    /// Adds the next frame.
    ///
    /// # Errors
    /// A frame of another size, or a failed write.
    pub fn write_pixels(&mut self, pixels: FramePixels<'_>) -> Result<(), MovieError> {
        let frame = self.encoder.encode(pixels).ok_or(MovieError::WrongSize)?;
        self.write_encoded(&frame)
    }

    /// Adds a frame [`ProRes::encode`] made with the same settings.
    ///
    /// # Errors
    /// A failed write.
    pub fn write_encoded(&mut self, frame: &[u8]) -> Result<(), MovieError> {
        self.frames.push((self.at, frame.len() as u32));
        self.write(frame)?;
        self.write_due_sound()
    }

    /// Adds a picture as the next frame: 8-bit or float RGBA.
    ///
    /// # Errors
    /// A frame of another size or kind, or a failed write.
    pub fn write_frame(&mut self, frame: &RasterTile2D) -> Result<(), MovieError> {
        let packet = self.encoder.encode_tile(frame)?;
        self.write_encoded(&packet)
    }

    /// Adds interleaved sound, before, between or after the frames.
    ///
    /// # Errors
    /// No sound track, part of a sample frame, sound too far ahead of the
    /// frames, or a failed write.
    pub fn write_sound(&mut self, samples: &[f32]) -> Result<(), MovieError> {
        let sound = self.settings.sound.ok_or(MovieError::NoSoundTrack)?;
        if !samples.len().is_multiple_of(usize::from(sound.channels)) {
            return Err(MovieError::BadSound);
        }
        if self.queued.len() + samples.len() * DEEP > MOST_AHEAD {
            return Err(MovieError::SoundAhead);
        }
        self.queued.extend(samples.iter().flat_map(|sample| {
            let value = (f64::from(sample.clamp(-1.0, 1.0)) * 8_388_607.0).round() as i32;
            let [_, high, middle, low] = value.to_be_bytes();
            [high, middle, low]
        }));
        self.write_due_sound()
    }

    /// The bytes of a sample frame.
    fn stride(&self) -> usize {
        self.settings
            .sound
            .map_or(0, |sound| usize::from(sound.channels) * DEEP)
    }

    /// Writes the queued sound that belongs under the frames so far.
    fn write_due_sound(&mut self) -> Result<(), MovieError> {
        let stride = self.stride();
        if stride == 0 {
            return Ok(());
        }
        let due = self.settings.sound_frames(self.frames.len()) - self.sounded;
        let count = due.min((self.queued.len() / stride) as u64);
        if count > 0 {
            let mut piece = std::mem::take(&mut self.queued);
            self.queued = piece.split_off(count as usize * stride);
            self.write_piece(&piece, count)?;
        }
        Ok(())
    }

    fn write_piece(&mut self, piece: &[u8], count: u64) -> Result<(), MovieError> {
        self.pieces.push((self.at, count as u32));
        self.sounded += count;
        self.write(piece)
    }

    /// How many frames it has.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.frames.len()
    }

    /// Fills the sound up with silence, writes the index and answers the
    /// size of the file.
    ///
    /// # Errors
    /// No frames, or a failed write.
    pub fn finish_stream(mut self) -> Result<u64, MovieError> {
        self.complete()
    }

    fn complete(&mut self) -> Result<u64, MovieError> {
        if self.frames.is_empty() {
            return Err(MovieError::NoFrames);
        }
        let total = self.settings.sound_frames(self.frames.len());
        while self.sounded < total {
            let count = (total - self.sounded).min(48_000);
            self.write_piece(&vec![0; count as usize * self.stride()], count)?;
        }
        let end = self.at;
        let index = self.index()?;
        self.write(&index)?;
        // The data box began right after the file type: with a 64-bit
        // size only when it needs one, behind an empty box otherwise.
        let start = TYPE.len() as u64;
        let mut head = [0; 16];
        if let Ok(short) = u32::try_from(end - start - 8) {
            head[..8].copy_from_slice(b"\0\0\0\x08wide");
            head[8..12].copy_from_slice(&short.to_be_bytes());
            head[12..].copy_from_slice(b"mdat");
        } else {
            head[..8].copy_from_slice(b"\0\0\0\x01mdat");
            head[8..].copy_from_slice(&(end - start).to_be_bytes());
        }
        self.out.seek(SeekFrom::Start(start)).map_err(io_error)?;
        self.out.write_all(&head).map_err(io_error)?;
        self.out.seek(SeekFrom::Start(self.at)).map_err(io_error)?;
        self.out.flush().map_err(io_error)?;
        Ok(self.at)
    }

    /// The `moov` box.
    fn index(&self) -> Result<Vec<u8>, MovieError> {
        let (ticks, step) = self.settings.clock();
        let long = u64::from(step) * self.frames.len() as u64;
        let long = u32::try_from(long).map_err(|_| MovieError::BadRate)?;
        let mut body = movie_header(ticks, long, 2 + u32::from(!self.pieces.is_empty()));
        body.extend(track(
            &Track {
                number: 1,
                length: long,
                size: (self.settings.width, self.settings.height),
                ticks,
                media_length: long,
                description: self.picture_description(),
                times: vec![(self.frames.len() as u32, step)],
                sound: false,
                mp4: None,
            },
            &self
                .frames
                .iter()
                .map(|(at, _)| (*at, 1))
                .collect::<Vec<_>>(),
            Sizes::Each(self.frames.iter().map(|(_, size)| *size).collect()),
        ));
        if let Some(sound) = self.settings.sound
            && !self.pieces.is_empty()
        {
            let count = u32::try_from(self.sounded).map_err(|_| MovieError::BadSound)?;
            body.extend(track(
                &Track {
                    number: 2,
                    length: long,
                    size: (0, 0),
                    ticks: sound.rate,
                    media_length: count,
                    description: sound_description(sound.rate, sound.channels),
                    times: vec![(count, 1)],
                    sound: true,
                    mp4: None,
                },
                &self.pieces,
                Sizes::Same(self.stride() as u32, count),
            ));
        }
        Ok(mp4_wrap(b"moov", &body))
    }

    /// The sample description of the pictures.
    fn picture_description(&self) -> Vec<u8> {
        let mut body = vec![0; 6];
        put16(&mut body, &[1, 0, 0]);
        body.extend_from_slice(b"sue ");
        put32(&mut body, &[0, 1023]);
        put16(
            &mut body,
            &[self.settings.width as u16, self.settings.height as u16],
        );
        // 72 dots an inch, no size, a frame in each sample.
        put32(&mut body, &[72 << 16, 72 << 16, 0]);
        put16(&mut body, &[1]);
        let mut name = [0; 32];
        let text = self.profile.name().as_bytes();
        name[0] = text.len() as u8;
        name[1..=text.len()].copy_from_slice(text);
        body.extend_from_slice(&name);
        let depth = if self.profile.has_alpha() { 32 } else { 24 };
        put16(&mut body, &[depth, u16::MAX]);
        // BT.709 colours, curve and matrix; whole frames; square pixels.
        body.extend(mp4_wrap(b"colr", b"nclc\0\x01\0\x01\0\x01"));
        body.extend(mp4_wrap(b"fiel", &[1, 0]));
        body.extend(mp4_wrap(b"pasp", &[0, 0, 0, 1, 0, 0, 0, 1]));
        mp4_wrap(&self.profile.code(), &body)
    }
}

impl MovieSettings {
    /// Ticks a second and ticks a frame: thousands of ticks for a whole
    /// rate, as editors write it, and always exact.
    pub(super) fn clock(&self) -> (u32, u32) {
        let (over, under) = self.rate;
        let times = if over < 1000 { 1000 } else { 1 };
        match (over.checked_mul(times), under.checked_mul(times)) {
            (Some(ticks), Some(step)) => (ticks, step),
            _ => (over, under),
        }
    }
}

pub(super) fn put16(out: &mut Vec<u8>, values: &[u16]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

pub(super) fn put32(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

/// Shown as it is: no turning, scaling or moving.
const UPRIGHT: [u32; 9] = [1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30];

pub(super) fn movie_header(ticks: u32, long: u32, next: u32) -> Vec<u8> {
    let mut body = Vec::new();
    // Version, two dates left out, the clock, normal speed and loudness.
    put32(&mut body, &[0, 0, 0, ticks, long, 1 << 16]);
    put16(&mut body, &[1 << 8, 0, 0, 0, 0, 0]);
    put32(&mut body, &UPRIGHT);
    put32(&mut body, &[0; 6]);
    put32(&mut body, &[next]);
    mp4_wrap(b"mvhd", &body)
}

/// Signed 24-bit samples, the highest byte first.
fn sound_description(rate: u32, channels: u16) -> Vec<u8> {
    let mut body = vec![0; 6];
    // Version 1, which says how the bytes make sample frames.
    put16(&mut body, &[1, 1, 0, 0, 0, channels, 16, 0, 0]);
    put32(&mut body, &[rate << 16]);
    let deep = DEEP as u32;
    put32(&mut body, &[1, deep, deep * u32::from(channels), 2]);
    // One in the middle, or left and right.
    let layout = if channels == 1 {
        100 << 16 | 1
    } else {
        101 << 16 | 2
    };
    let mut place = Vec::new();
    put32(&mut place, &[0, layout, 0, 0]);
    body.extend(mp4_wrap(b"chan", &place));
    mp4_wrap(b"in24", &body)
}

pub(super) struct Track {
    pub number: u32,
    /// On the movie's clock.
    pub length: u32,
    pub size: (u32, u32),
    /// The track's own clock and its length on it.
    pub ticks: u32,
    pub media_length: u32,
    pub description: Vec<u8>,
    /// Runs of samples and how long each lasts.
    pub times: Vec<(u32, u32)>,
    pub sound: bool,
    /// Set in an MP4, whose boxes differ a little from QuickTime's.
    pub mp4: Option<Mp4Track>,
}

/// What only the tracks of an MP4 have.
pub(super) struct Mp4Track {
    /// Where on its own clock the movie begins.
    pub begin: u32,
    /// How long after it is decoded each picture is shown, unless all are
    /// at once.
    pub shifts: Vec<u32>,
    /// The numbers of the pictures that need no other.
    pub alone: Vec<u32>,
}

/// The sizes of a track's samples.
pub(super) enum Sizes {
    Each(Vec<u32>),
    Same(u32, u32),
}

/// A `trak` box; `chunks` are places in the file and how many samples
/// each holds.
pub(super) fn track(track: &Track, chunks: &[(u64, u32)], sizes: Sizes) -> Vec<u8> {
    let mut header = Vec::new();
    // Used in the movie, the preview and QuickTime's poster.
    let used = if track.mp4.is_some() { 7 } else { 0xF };
    put32(
        &mut header,
        &[used, 0, 0, track.number, 0, track.length, 0, 0],
    );
    put16(
        &mut header,
        &[0, 0, if track.sound { 1 << 8 } else { 0 }, 0],
    );
    put32(&mut header, &UPRIGHT);
    put32(&mut header, &[track.size.0 << 16, track.size.1 << 16]);

    let mut media = Vec::new();
    let mut clock = Vec::new();
    put32(&mut clock, &[0, 0, 0, track.ticks, track.media_length]);
    // No language ("und").
    put16(&mut clock, &[0x55C4, 0]);
    media.extend(mp4_wrap(b"mdhd", &clock));
    media.extend(handler(
        if track.mp4.is_some() {
            &[0; 4]
        } else {
            b"mhlr"
        },
        if track.sound { b"soun" } else { b"vide" },
    ));
    let mut info = if track.sound {
        mp4_wrap(b"smhd", &[0; 8])
    } else {
        mp4_wrap(b"vmhd", &[0, 0, 0, 1, 0, 0x40, 0x80, 0, 0x80, 0, 0x80, 0])
    };
    let here = if track.mp4.is_some() {
        b"url "
    } else {
        info.extend(handler(b"dhlr", b"alis"));
        b"alis"
    };
    // The data is in this very file.
    let mut place = Vec::new();
    put32(&mut place, &[0, 1]);
    place.extend(mp4_wrap(here, &[0, 0, 0, 1]));
    info.extend(mp4_wrap(b"dinf", &mp4_wrap(b"dref", &place)));

    let mut table = Vec::new();
    let mut body = Vec::new();
    put32(&mut body, &[0, 1]);
    body.extend_from_slice(&track.description);
    table.extend(mp4_wrap(b"stsd", &body));

    body.clear();
    put32(&mut body, &[0, track.times.len() as u32]);
    for (count, long) in &track.times {
        put32(&mut body, &[*count, *long]);
    }
    table.extend(mp4_wrap(b"stts", &body));

    if let Some(mp4) = &track.mp4 {
        for (kind, list) in [(b"ctts", &mp4.shifts), (b"stss", &mp4.alone)] {
            if list.is_empty() {
                continue;
            }
            body.clear();
            put32(&mut body, &[0, list.len() as u32]);
            for value in list {
                put32(&mut body, if kind == b"ctts" { &[1] } else { &[] });
                put32(&mut body, &[*value]);
            }
            table.extend(mp4_wrap(kind, &body));
        }
        if track.sound {
            // A packet sounds right only after the one before it.
            table.extend(mp4_wrap(
                b"sgpd",
                b"\x01\0\0\0roll\0\0\0\x02\0\0\0\x01\xff\xff",
            ));
            body.clear();
            body.extend_from_slice(b"\0\0\0\0roll");
            put32(&mut body, &[1, chunks.len() as u32, 1]);
            table.extend(mp4_wrap(b"sbgp", &body));
        }
    }

    // Chunks with as many samples as the one before share an entry.
    let mut runs: Vec<[u32; 3]> = Vec::new();
    for (at, (_, count)) in chunks.iter().enumerate() {
        if runs.last().is_none_or(|run| run[1] != *count) {
            runs.push([at as u32 + 1, *count, 1]);
        }
    }
    body.clear();
    put32(&mut body, &[0, runs.len() as u32]);
    for run in &runs {
        put32(&mut body, run);
    }
    table.extend(mp4_wrap(b"stsc", &body));

    body.clear();
    match sizes {
        Sizes::Same(size, count) => put32(&mut body, &[0, size, count]),
        Sizes::Each(sizes) => {
            put32(&mut body, &[0, 0, sizes.len() as u32]);
            put32(&mut body, &sizes);
        }
    }
    table.extend(mp4_wrap(b"stsz", &body));

    body.clear();
    put32(&mut body, &[0, chunks.len() as u32]);
    let last = chunks.last().map_or(0, |(at, _)| *at);
    if u32::try_from(last).is_ok() {
        body.extend(chunks.iter().flat_map(|(at, _)| (*at as u32).to_be_bytes()));
        table.extend(mp4_wrap(b"stco", &body));
    } else {
        body.extend(chunks.iter().flat_map(|(at, _)| at.to_be_bytes()));
        table.extend(mp4_wrap(b"co64", &body));
    }
    info.extend(mp4_wrap(b"stbl", &table));
    media.extend(mp4_wrap(b"minf", &info));

    let mut body = mp4_wrap(b"tkhd", &header);
    if let Some(mp4) = track.mp4.as_ref().filter(|mp4| mp4.begin > 0) {
        let mut edit = Vec::new();
        put32(&mut edit, &[0, 1, track.length, mp4.begin, 1 << 16]);
        body.extend(mp4_wrap(b"edts", &mp4_wrap(b"elst", &edit)));
    }
    body.extend(mp4_wrap(b"mdia", &media));
    mp4_wrap(b"trak", &body)
}

/// A handler box: what the media or the data is.
fn handler(part: &[u8; 4], kind: &[u8; 4]) -> Vec<u8> {
    let mut body = vec![0; 4];
    body.extend_from_slice(part);
    body.extend_from_slice(kind);
    // No maker, no flags and an empty name.
    body.extend_from_slice(&[0; 13]);
    mp4_wrap(b"hdlr", &body)
}

impl MovieSink for ProResMov {
    fn format(&self) -> MovieFormat {
        format_of(self.profile)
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
        self.frames.len()
    }
    fn finish(mut self: Box<Self>) -> Result<Vec<u8>, MovieError> {
        self.complete()?;
        Ok(self.out.into_inner())
    }
}
