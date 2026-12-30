//! Movies. The neutral part of movie export lives here: the formats Sue
//! offers ([`MovieFormat`]), what a person picks ([`MovieSettings`]), the
//! picture conversion every system encoder wants (RGBA to [`Nv12`], in
//! safe Rust) and the small [`MovieSink`] trait every writer implements.
//!
//! Two writers are Sue's own: Motion JPEG in an AVI container
//! ([`MjpegAvi`]), which the players people already have open, and ProRes
//! in a QuickTime movie ([`ProResMov`]), which editors and studios ask
//! for. Every frame of both is a whole picture. [`MovieFile`] is either of
//! them, written straight into a file. The MP4 sinks stand on encoders of
//! the system, so they live in `sue-platform` (`sue_platform::movie`);
//! this crate holds nothing of the system.
//!
//! The texts stay English here; the interface reads them in the language in
//! use through `sue_lang::translate("io", ...)`.

use sue_core::{PixelFormat, RasterTile2D, Rate};

mod avi;
mod cadence;
mod mov;
mod mp4;
mod prores;
pub use avi::MjpegAvi;
pub use cadence::mp4_set_cadence;
pub use mov::ProResMov;
pub use mp4::{Mp4Packets, PacketHeads};
pub use prores::{FramePixels, ProRes, ProResProfile};

/// "MP4 (H.264)", the name a dialog shows for [`MovieFormat::Mp4H264`].
const MP4_NAME: &str = "MP4 (H.264)";
/// "AVI (Motion JPEG)", the name for [`MovieFormat::MjpegAvi`].
const AVI_NAME: &str = "AVI (Motion JPEG)";
/// The names of the two kinds of ProRes.
const PRORES_422_NAME: &str = "ProRes 422 HQ (MOV)";
const PRORES_4444_NAME: &str = "ProRes 4444 with transparency (MOV)";
/// The names of the three qualities.
const SMALL_NAME: &str = "Small file";
const NORMAL_NAME: &str = "Normal";
const HIGH_NAME: &str = "High quality";
/// The errors, in the words a person reads.
const NO_ENCODER: &str = "this system has no MP4 (H.264) encoder";
const NO_SOUND_TRACK: &str = "this movie format carries no sound";
const WRONG_SIZE: &str = "every frame must be the movie's size";
const BAD_SIZE: &str = "the movie size is outside what the format allows";
const BAD_RATE: &str = "the frame rate is not usable";
const BAD_SOUND: &str = "the sound's rate or channel count does not fit the format";
const NO_PIXELS: &str = "the frame has no 8-bit RGBA pixels";
const NO_FRAMES: &str = "the movie has no frames";
const AVI_FULL: &str =
    "this AVI exceeds the 4 GiB RIFF limit or available storage. Export a shorter range";
const SOUND_AHEAD: &str =
    "the sound runs too far ahead of the video. Send the movie in shorter blocks";
const ENCODER_FAILED: &str = "the system encoder failed";
/// What a movie dialog says when it pads an odd size by one pixel.
pub const PADDED_NOTE: &str = "MP4 needs an even width and height: one pixel is added";

/// The most 16 by 16 blocks an MP4 picture may have: H.264 level 5.2, for
/// example 4096 by 2304 or 3840 by 2160. Windows' encoder writes larger
/// pictures only at level 6, which Windows' own decoder refuses.
pub const MP4_MOST_BLOCKS: u32 = 36_864;

/// The movie formats Sue writes, in the order a dialog offers them. Their
/// [`MovieFormat::id`]s are stable names (saved in settings and presets).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MovieFormat {
    /// H.264 High video and AAC-LC sound in MP4, encoded by the operating
    /// system (`sue_platform::movie` says whether this system has it).
    Mp4H264,
    /// Motion JPEG in AVI with optional 16-bit PCM sound on every system.
    MjpegAvi,
    /// ProRes 422 HQ and 24-bit PCM sound in MOV, on every system.
    ProRes422,
    /// ProRes 4444 with the alpha of the pictures, sound as above.
    ProRes4444,
}

impl MovieFormat {
    /// Every format, the ones for watching first.
    pub const ALL: [Self; 4] = [
        Self::Mp4H264,
        Self::MjpegAvi,
        Self::ProRes422,
        Self::ProRes4444,
    ];

    /// The stable name, as presets and settings store it.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Mp4H264 => "mp4-h264",
            Self::MjpegAvi => "avi-mjpeg",
            Self::ProRes422 => "mov-prores-422-hq",
            Self::ProRes4444 => "mov-prores-4444",
        }
    }

    /// The format of a stable name.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.id() == id)
    }

    /// The file extension, without the dot.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4H264 => "mp4",
            Self::MjpegAvi => "avi",
            Self::ProRes422 | Self::ProRes4444 => "mov",
        }
    }

    /// The name a dialog shows, in English (`io.ftl` has it).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Mp4H264 => MP4_NAME,
            Self::MjpegAvi => AVI_NAME,
            Self::ProRes422 => PRORES_422_NAME,
            Self::ProRes4444 => PRORES_4444_NAME,
        }
    }

    /// The kind of ProRes, or none.
    #[must_use]
    pub fn prores(self) -> Option<ProResProfile> {
        match self {
            Self::Mp4H264 | Self::MjpegAvi => None,
            Self::ProRes422 => Some(ProResProfile::Hq422),
            Self::ProRes4444 => Some(ProResProfile::P4444),
        }
    }

    /// Whether see-through pixels stay see-through. Other formats lay
    /// them over white.
    #[must_use]
    pub fn keeps_alpha(self) -> bool {
        self == Self::ProRes4444
    }

    /// Whether [`MovieQuality`] and a bit rate change anything. ProRes
    /// has one rate for each of its kinds.
    #[must_use]
    pub fn has_quality(self) -> bool {
        self.prores().is_none()
    }

    /// Whether the format carries a sound track.
    #[must_use]
    pub fn carries_sound(self) -> bool {
        !self.sound_rates().is_empty()
    }

    /// The sound rates the format takes: Windows' AAC encoder takes 44100
    /// and 48000 (the timeline mixes at 48000).
    #[must_use]
    pub fn sound_rates(self) -> &'static [u32] {
        match self {
            Self::Mp4H264 | Self::MjpegAvi | Self::ProRes422 | Self::ProRes4444 => {
                &[44_100, 48_000]
            }
        }
    }

    /// Whether width and height must be even (4:2:0 video). An odd size
    /// is padded by one pixel, repeating the last column or row.
    #[must_use]
    pub fn needs_even_size(self) -> bool {
        matches!(self, Self::Mp4H264)
    }

    /// The smallest and largest width and height the format takes. The
    /// Windows H.264 encoder refuses a side of 32 and takes 34; up to 4096
    /// it takes any picture of at most [`MP4_MOST_BLOCKS`] blocks.
    #[must_use]
    pub fn size_limits(self) -> (u32, u32) {
        match self {
            Self::Mp4H264 => (34, 4096),
            Self::MjpegAvi => (1, 0x7FFF),
            // The sides of an 8K picture.
            Self::ProRes422 | Self::ProRes4444 => (1, 8192),
        }
    }
}

/// How much a movie is squeezed. The stable names are `small`, `normal`
/// and `high`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MovieQuality {
    /// The smallest file that still looks clean.
    Small,
    /// The default.
    #[default]
    Normal,
    /// Close to the picture, larger files.
    High,
}

impl MovieQuality {
    /// Every quality, smallest file first.
    pub const ALL: [Self; 3] = [Self::Small, Self::Normal, Self::High];

    /// The stable name.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }

    /// The quality of a stable name.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|quality| quality.id() == id)
    }

    /// The name a dialog shows, in English (`io.ftl` has it).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Small => SMALL_NAME,
            Self::Normal => NORMAL_NAME,
            Self::High => HIGH_NAME,
        }
    }

    /// The JPEG quality of a Motion JPEG frame.
    #[must_use]
    pub fn jpeg_quality(self) -> u8 {
        match self {
            Self::Small => 75,
            Self::Normal => 90,
            Self::High => 97,
        }
    }

    /// The quality number (1 to 100) of a quality based H.264 encoder.
    /// Measured on flat colour animation and on a painted screen with the
    /// Windows encoder (`docs/movie-export.md`).
    #[must_use]
    pub fn h264_quality(self) -> u32 {
        match self {
            Self::Small => 60,
            Self::Normal => 75,
            Self::High => 90,
        }
    }
}

/// The sound track of a movie: interleaved 32-bit float samples at `rate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovieSound {
    /// Samples a second (the timeline mixes at 48000).
    pub rate: u32,
    /// 1 or 2.
    pub channels: u16,
}

/// What a movie is: its picture size, frame rate, quality and sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovieSettings {
    /// The width of the frames pushed in, in pixels.
    pub width: u32,
    /// The height of the frames pushed in, in pixels.
    pub height: u32,
    /// Frames a second, as `numerator / denominator` (24/1, 30000/1001).
    pub rate: (u32, u32),
    /// How much it is squeezed.
    pub quality: MovieQuality,
    /// The sound track, or none.
    pub sound: Option<MovieSound>,
    /// An average bit rate in bits a second for encoders that take one
    /// (MP4): `None` lets [`MovieSettings::quality`] decide, as before.
    pub bitrate: Option<u32>,
}

/// Media time counts in 100 nanosecond units, as Media Foundation and
/// most containers do.
pub const TICKS_PER_SECOND: u64 = 10_000_000;

impl MovieSettings {
    /// A silent movie of `width` by `height` at `fps` frames a second.
    #[must_use]
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        Self {
            width,
            height,
            rate: (fps, 1),
            quality: MovieQuality::Normal,
            sound: None,
            bitrate: None,
        }
    }

    /// The size the encoder is given: odd sides gain one pixel where the
    /// format needs even ones.
    #[must_use]
    pub fn encoded_size(&self, format: MovieFormat) -> (u32, u32) {
        if format.needs_even_size() {
            (
                self.width.saturating_add(self.width % 2),
                self.height.saturating_add(self.height % 2),
            )
        } else {
            (self.width, self.height)
        }
    }

    /// Whether the size is padded for `format` (a dialog says so, with
    /// [`PADDED_NOTE`]).
    #[must_use]
    pub fn is_padded(&self, format: MovieFormat) -> bool {
        self.encoded_size(format) != (self.width, self.height)
    }

    /// When frame `index` starts, in [`TICKS_PER_SECOND`] units. Exact on
    /// whole ticks, so no drift builds up over a long movie.
    #[must_use]
    pub fn frame_time(&self, index: u64) -> u64 {
        let (numerator, denominator) = self.rate;
        let ticks =
            u128::from(index) * u128::from(TICKS_PER_SECOND) * u128::from(denominator.max(1));
        u64::try_from(ticks / u128::from(numerator.max(1))).unwrap_or(u64::MAX)
    }

    /// Frames a second as a number.
    #[must_use]
    pub fn fps(&self) -> f64 {
        f64::from(self.rate.0) / f64::from(self.rate.1.max(1))
    }

    /// Number of complete sample frames under the first `frames` video
    /// frames. Divide the accumulated duration once, so adjacent cuts
    /// meet exactly even at fractional video rates.
    #[must_use]
    pub fn sound_frames(&self, frames: usize) -> u64 {
        let Some(sound) = self.sound else { return 0 };
        let samples = frames as u128 * u128::from(sound.rate) * u128::from(self.rate.1);
        u64::try_from(samples / u128::from(self.rate.0.max(1))).unwrap_or(u64::MAX)
    }

    /// Checks the settings against `format`.
    ///
    /// # Errors
    /// A size outside [`MovieFormat::size_limits`], a frame rate outside
    /// 1 to 240 a second, or a sound track the format cannot carry or
    /// with an unusable rate or channel count.
    pub fn check(&self, format: MovieFormat) -> Result<(), MovieError> {
        let (least, most) = format.size_limits();
        let (width, height) = self.encoded_size(format);
        if !(least..=most).contains(&width) || !(least..=most).contains(&height) {
            return Err(MovieError::BadSize);
        }
        if format == MovieFormat::Mp4H264
            && width.div_ceil(16) * height.div_ceil(16) > MP4_MOST_BLOCKS
        {
            return Err(MovieError::BadSize);
        }
        let fps = self.fps();
        if self.rate.0 == 0 || self.rate.1 == 0 || !(1.0..=240.0).contains(&fps) {
            return Err(MovieError::BadRate);
        }
        if let Some(sound) = self.sound {
            if !format.carries_sound() {
                return Err(MovieError::NoSoundTrack);
            }
            if !(1..=2).contains(&sound.channels) || !format.sound_rates().contains(&sound.rate) {
                return Err(MovieError::BadSound);
            }
        }
        Ok(())
    }
}

/// Why a movie could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MovieError {
    /// The system has no encoder for the format (Windows N without the
    /// Media Feature Pack, or a system Sue has no MP4 route on yet).
    NoEncoder,
    /// Sound was given to a format without a sound track.
    NoSoundTrack,
    /// A frame is not the size the movie was begun with.
    WrongSize,
    /// The movie's size is outside what the format allows.
    BadSize,
    /// The frame rate is zero or out of range.
    BadRate,
    /// The sound's rate or channel count is unusable.
    BadSound,
    /// A frame is not straight 8-bit RGBA.
    NoPixels,
    /// No frame was pushed.
    NoFrames,
    /// The AVI would exceed the classic RIFF limit or available storage.
    AviFull,
    /// More than 16 MiB of audio was queued before its frames.
    SoundAhead,
    /// The system encoder refused; the detail is the system's own text.
    Encoder(String),
}

impl MovieError {
    /// The English text a person reads (`io.ftl` has it), without the
    /// system's detail.
    #[must_use]
    pub fn text(&self) -> &'static str {
        match self {
            Self::NoEncoder => NO_ENCODER,
            Self::NoSoundTrack => NO_SOUND_TRACK,
            Self::WrongSize => WRONG_SIZE,
            Self::BadSize => BAD_SIZE,
            Self::BadRate => BAD_RATE,
            Self::BadSound => BAD_SOUND,
            Self::NoPixels => NO_PIXELS,
            Self::NoFrames => NO_FRAMES,
            Self::AviFull => AVI_FULL,
            Self::SoundAhead => SOUND_AHEAD,
            Self::Encoder(_) => ENCODER_FAILED,
        }
    }
}

impl std::fmt::Display for MovieError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Encoder(detail) => write!(f, "{} ({detail})", self.text()),
            _ => f.write_str(self.text()),
        }
    }
}

impl std::error::Error for MovieError {}

/// A movie writer: begun with its settings (each sink's constructor),
/// fed frames and sound, then finished into the file's bytes.
///
/// Sound may come before, between or after the frames: a sink that needs
/// the two interleaved keeps what is ahead and writes it in time order.
/// Sound past the last frame's end is cut, since the frames make the
/// movie's length.
pub trait MovieSink {
    /// The format being written.
    fn format(&self) -> MovieFormat;

    /// The settings it was begun with.
    fn settings(&self) -> &MovieSettings;

    /// Adds the next frame: straight 8-bit RGBA of the settings' size
    /// (ProRes takes float RGBA too). See-through pixels are laid over
    /// white unless [`MovieFormat::keeps_alpha`].
    ///
    /// # Errors
    /// A frame of another size or kind, or a failing encoder.
    fn push_frame(&mut self, frame: &RasterTile2D) -> Result<(), MovieError>;

    /// Adds sound: interleaved float samples in -1 to 1, at the settings'
    /// rate and channel count, following what came before.
    ///
    /// # Errors
    /// [`MovieError::NoSoundTrack`] when the movie was begun without sound
    /// or the format has none; a failing encoder.
    fn push_sound(&mut self, samples: &[f32]) -> Result<(), MovieError>;

    /// How many frames it has.
    fn frames(&self) -> usize;

    /// Ends the movie and gives the file's bytes.
    ///
    /// # Errors
    /// No frames, or a failing encoder.
    fn finish(self: Box<Self>) -> Result<Vec<u8>, MovieError>;
}

/// A movie Sue writes itself ([`MjpegAvi`] or [`ProResMov`]), straight
/// into a file or any other output that can seek, so its length never
/// has to fit in memory.
#[derive(Debug)]
pub enum MovieFile<W> {
    /// Motion JPEG.
    Avi(MjpegAvi<W>),
    /// ProRes.
    Mov(Box<ProResMov<W>>),
}

impl<W: std::io::Write + std::io::Seek> MovieFile<W> {
    /// Begins a movie in an empty output.
    ///
    /// # Errors
    /// [`MovieError::NoEncoder`] for a format the system encodes, settings
    /// the format refuses, or a failed write.
    pub fn begin(format: MovieFormat, settings: MovieSettings, out: W) -> Result<Self, MovieError> {
        match format.prores() {
            Some(profile) => {
                ProResMov::stream(profile, settings, out).map(|movie| Self::Mov(Box::new(movie)))
            }
            None if format == MovieFormat::MjpegAvi => {
                MjpegAvi::stream(settings, out).map(Self::Avi)
            }
            None => Err(MovieError::NoEncoder),
        }
    }

    /// Adds the next frame, as [`MovieSink::push_frame`].
    ///
    /// # Errors
    /// A frame of another size or kind, or a failed write.
    pub fn write_frame(&mut self, frame: &RasterTile2D) -> Result<(), MovieError> {
        match self {
            Self::Avi(movie) => movie.write_frame(frame),
            Self::Mov(movie) => movie.write_frame(frame),
        }
    }

    /// Adds the next frame, as a [`FrameEncoder`] with the same format
    /// and settings made it.
    ///
    /// # Errors
    /// A failed write, or an AVI that is full.
    pub fn write_packet(&mut self, packet: &[u8]) -> Result<(), MovieError> {
        match self {
            Self::Avi(movie) => movie.push_jpeg(packet),
            Self::Mov(movie) => movie.write_encoded(packet),
        }
    }

    /// Adds sound, as [`MovieSink::push_sound`].
    ///
    /// # Errors
    /// No sound track, part of a sample frame, or a failed write.
    pub fn write_sound(&mut self, samples: &[f32]) -> Result<(), MovieError> {
        match self {
            Self::Avi(movie) => movie.write_sound(samples),
            Self::Mov(movie) => movie.write_sound(samples),
        }
    }

    /// Ends the movie and answers the size of the file.
    ///
    /// # Errors
    /// No frames, or a failed write.
    pub fn finish(self) -> Result<usize, MovieError> {
        match self {
            Self::Avi(movie) => movie.finish_stream(),
            Self::Mov(movie) => movie
                .finish_stream()
                .map(|size| usize::try_from(size).unwrap_or(usize::MAX)),
        }
    }
}

/// Makes the frames of a [`MovieFile`], each a whole picture, so they can
/// be kept and put into the file later.
#[derive(Debug)]
pub struct FrameEncoder {
    settings: MovieSettings,
    /// None makes JPEG.
    prores: Option<ProRes>,
}

impl FrameEncoder {
    /// An encoder for `format`.
    ///
    /// # Errors
    /// [`MovieError::NoEncoder`] for a format the system encodes, or
    /// settings the format refuses.
    pub fn new(format: MovieFormat, settings: MovieSettings) -> Result<Self, MovieError> {
        if format == MovieFormat::Mp4H264 {
            return Err(MovieError::NoEncoder);
        }
        settings.check(format)?;
        let prores = format
            .prores()
            .map(|profile| ProRes::new(profile, settings.width, settings.height, settings.rate));
        Ok(Self { settings, prores })
    }

    /// The bytes of `frame`.
    ///
    /// # Errors
    /// A frame of another size or kind.
    pub fn encode(&mut self, frame: &RasterTile2D) -> Result<Vec<u8>, MovieError> {
        match &mut self.prores {
            Some(prores) => prores.encode_tile(frame),
            None => avi::jpeg_frame(frame, &self.settings),
        }
    }
}

/// A picture in NV12, the layout system H.264 encoders take: the full
/// size luma plane, then one plane of interleaved Cb and Cr samples at
/// half width and half height. BT.709 colours, limited range (luma 16 to
/// 235, chroma 16 to 240), as the movie's colour tags say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nv12 {
    /// Width in pixels, even.
    pub width: u32,
    /// Height in pixels, even.
    pub height: u32,
    /// `width * height` luma bytes, then `width * height / 2` chroma bytes.
    pub bytes: Vec<u8>,
}

/// Fixed point: coefficients scaled by 2^16.
const SHIFT: u32 = 16;
const HALF: i32 = 1 << (SHIFT - 1);

/// `value * 2^16`, rounded, at compile time.
const fn fixed(value: f64) -> i32 {
    (value * 65_536.0 + 0.5) as i32
}

// BT.709: Kr = 0.2126, Kb = 0.0722, Kg = 1 - Kr - Kb. Limited range: luma
// spans 219 steps and chroma 224 steps of the 255 an RGB value spans.
const KR: f64 = 0.2126;
const KB: f64 = 0.0722;
const KG: f64 = 1.0 - KR - KB;
const Y_R: i32 = fixed(219.0 / 255.0 * KR);
const Y_G: i32 = fixed(219.0 / 255.0 * KG);
const Y_B: i32 = fixed(219.0 / 255.0 * KB);
const CB_R: i32 = fixed(-224.0 / 255.0 * KR / (2.0 * (1.0 - KB)));
const CB_G: i32 = fixed(-224.0 / 255.0 * KG / (2.0 * (1.0 - KB)));
const CB_B: i32 = fixed(224.0 / 255.0 / 2.0);
const CR_R: i32 = fixed(224.0 / 255.0 / 2.0);
const CR_G: i32 = fixed(-224.0 / 255.0 * KG / (2.0 * (1.0 - KR)));
const CR_B: i32 = fixed(-224.0 / 255.0 * KB / (2.0 * (1.0 - KR)));

/// An 8-bit value from a fixed point sum plus its offset.
fn to_byte(sum: i32, offset: i32) -> u8 {
    ((sum + HALF) >> SHIFT).saturating_add(offset).clamp(0, 255) as u8
}

/// The colour of a straight RGBA pixel laid over white, as RGB.
fn over_white(pixel: &[u8]) -> [i32; 3] {
    let alpha = i32::from(pixel[3]);
    let lay = |channel: u8| (i32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255;
    if alpha == 255 {
        [
            i32::from(pixel[0]),
            i32::from(pixel[1]),
            i32::from(pixel[2]),
        ]
    } else {
        [lay(pixel[0]), lay(pixel[1]), lay(pixel[2])]
    }
}

/// Converts straight RGBA8 pixels of `width` by `height` into NV12 of
/// `out_width` by `out_height` (even, at least the source's size, at most
/// one larger), repeating the last column and row into the padding.
/// Transparent pixels are laid over white. Each 2 by 2 block's chroma is
/// taken from the block's average colour.
///
/// # Errors
/// [`MovieError::NoPixels`] when `rgba` is not `width * height * 4` bytes;
/// [`MovieError::BadSize`] when the output size is odd, smaller than the
/// source, more than one larger, or zero.
pub fn rgba_to_nv12_into(
    rgba: &[u8],
    width: u32,
    height: u32,
    out_width: u32,
    out_height: u32,
    out: &mut Vec<u8>,
) -> Result<(), MovieError> {
    let (w, h) = (width as usize, height as usize);
    if rgba.len() != w * h * 4 {
        return Err(MovieError::NoPixels);
    }
    if width == 0
        || height == 0
        || out_width % 2 == 1
        || out_height % 2 == 1
        || !(width..=width + 1).contains(&out_width)
        || !(height..=height + 1).contains(&out_height)
    {
        return Err(MovieError::BadSize);
    }
    let (ow, oh) = (out_width as usize, out_height as usize);
    out.clear();
    out.resize(ow * oh * 3 / 2, 0);
    let pixel = |x: usize, y: usize| -> [i32; 3] {
        let at = (y.min(h - 1) * w + x.min(w - 1)) * 4;
        over_white(&rgba[at..at + 4])
    };
    let (luma, chroma) = out.split_at_mut(ow * oh);
    for (y, row) in luma.chunks_exact_mut(ow).enumerate() {
        for (x, value) in row.iter_mut().enumerate() {
            let [r, g, b] = pixel(x, y);
            *value = to_byte(Y_R * r + Y_G * g + Y_B * b, 16);
        }
    }
    for (by, row) in chroma.chunks_exact_mut(ow).enumerate() {
        for (bx, pair) in row.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (x, y) = (bx * 2, by * 2);
            let mut sum = [0_i32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let rgb = pixel(x + dx, y + dy);
                for channel in 0..3 {
                    sum[channel] += rgb[channel];
                }
            }
            // The average, still times 4: the sums are divided by 4 in
            // the shift below, which keeps the rounding in one place.
            let [r, g, b] = sum;
            let quarter = |total: i32| (total + 2) >> 2;
            pair[0] = to_byte(quarter(CB_R * r + CB_G * g + CB_B * b), 128);
            pair[1] = to_byte(quarter(CR_R * r + CR_G * g + CR_B * b), 128);
        }
    }
    Ok(())
}

/// [`rgba_to_nv12_into`] for a whole tile, padded to the even size.
///
/// # Errors
/// As [`rgba_to_nv12_into`]; a tile that is not 8-bit RGBA.
pub fn rgba_to_nv12(tile: &RasterTile2D) -> Result<Nv12, MovieError> {
    if tile.format() != PixelFormat::Rgba8 {
        return Err(MovieError::NoPixels);
    }
    let bytes = tile.bytes().ok_or(MovieError::NoPixels)?;
    let (width, height) = (tile.width(), tile.height());
    let (out_width, out_height) = (width + width % 2, height + height % 2);
    let mut out = Vec::new();
    rgba_to_nv12_into(bytes, width, height, out_width, out_height, &mut out)?;
    Ok(Nv12 {
        width: out_width,
        height: out_height,
        bytes: out,
    })
}

/// One top-level box of an MP4: where it starts and how long it is.
struct Mp4Box {
    kind: [u8; 4],
    start: usize,
    len: usize,
}

/// The boxes laid one after another in `bytes`, or `None` if they do not
/// tile it exactly.
fn mp4_boxes(bytes: &[u8]) -> Option<Vec<Mp4Box>> {
    let mut boxes = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let head = bytes.get(at..at + 8)?;
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let kind = [head[4], head[5], head[6], head[7]];
        let len = match size {
            0 => bytes.len() - at,
            1 => {
                let large = bytes.get(at + 8..at + 16)?;
                usize::try_from(u64::from_be_bytes(large.try_into().ok()?)).ok()?
            }
            size => size as usize,
        };
        if len < 8 || at.checked_add(len)? > bytes.len() {
            return None;
        }
        boxes.push(Mp4Box {
            kind,
            start: at,
            len,
        });
        at += len;
    }
    Some(boxes)
}

/// Moves every chunk offset (`stco`, `co64`) found under the container
/// boxes of `body` through `moved`.
fn mp4_shift_offsets(
    body: &mut [u8],
    moved: &dyn Fn(u64) -> Option<u64>,
) -> Result<(), MovieError> {
    let broken = || MovieError::Encoder("the MP4 index cannot be read".to_owned());
    let children = mp4_boxes(body).ok_or_else(broken)?;
    for child in children {
        let inner = child.start + 8..child.start + child.len;
        match &child.kind {
            b"trak" | b"mdia" | b"minf" | b"stbl" => {
                mp4_shift_offsets(&mut body[inner], moved)?;
            }
            b"stco" | b"co64" => {
                let wide = &child.kind == b"co64";
                let table = &mut body[inner];
                let count = table
                    .get(4..8)
                    .map(|count| u32::from_be_bytes([count[0], count[1], count[2], count[3]]))
                    .ok_or_else(broken)? as usize;
                let size = if wide { 8 } else { 4 };
                let entries = table.get_mut(8..8 + count * size).ok_or_else(broken)?;
                for entry in entries.chunks_exact_mut(size) {
                    let old = if wide {
                        u64::from_be_bytes(entry.try_into().map_err(|_| broken())?)
                    } else {
                        u64::from(u32::from_be_bytes(entry.try_into().map_err(|_| broken())?))
                    };
                    let new = moved(old).ok_or_else(broken)?;
                    if wide {
                        entry.copy_from_slice(&new.to_be_bytes());
                    } else {
                        let new = u32::try_from(new).map_err(|_| {
                            MovieError::Encoder(
                                "the MP4 is too large to put its index first".to_owned(),
                            )
                        })?;
                        entry.copy_from_slice(&new.to_be_bytes());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A box of `kind` around `body`, with a 64-bit size only when needed.
fn mp4_wrap(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 16);
    match u32::try_from(body.len() + 8) {
        Ok(size) => {
            out.extend_from_slice(&size.to_be_bytes());
            out.extend_from_slice(kind);
        }
        Err(_) => {
            out.extend_from_slice(&1_u32.to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(&((body.len() + 16) as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(body);
    out
}

/// The header length of the box at the start of `bytes`: 8, or 16 with
/// a 64-bit size.
fn mp4_header(bytes: &[u8]) -> usize {
    if bytes.get(..4) == Some(&[0, 0, 0, 1]) {
        16
    } else {
        8
    }
}

/// The body of the first child of `kind` among the boxes of `body`.
fn mp4_child<'a>(body: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let found = mp4_boxes(body)?
        .into_iter()
        .find(|found| &found.kind == kind)?;
    let whole = &body[found.start..found.start + found.len];
    whole.get(mp4_header(whole)..)
}

/// A big-endian u32 at `at` of `bytes`.
fn mp4_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([four[0], four[1], four[2], four[3]]))
}

/// Walks a track's decode times (`stts`) sample by sample, a run at a
/// time.
struct DecodeTimes<'a> {
    stts: &'a [u8],
    runs: usize,
    run: usize,
    left: u64,
    delta: i64,
    time: i64,
}

impl DecodeTimes<'_> {
    /// Makes sure the current run has a sample left; `None` past the end.
    fn ready(&mut self) -> Option<()> {
        while self.left == 0 {
            if self.run >= self.runs {
                return None;
            }
            self.left = u64::from(mp4_u32(self.stts, 8 + self.run * 8)?);
            self.delta = i64::from(mp4_u32(self.stts, 12 + self.run * 8)?);
            self.run += 1;
        }
        Some(())
    }

    /// Steps past `count` samples.
    fn skip(&mut self, mut count: u64) -> Option<()> {
        while count > 0 {
            self.ready()?;
            let take = count.min(self.left);
            let step = self.delta.saturating_mul(i64::try_from(take).ok()?);
            self.time = self.time.saturating_add(step);
            self.left -= take;
            count -= take;
        }
        Some(())
    }
}

/// The earliest presentation time of a track's samples, in its media
/// time scale, from its `stbl` body: the decode times of `stts` plus the
/// offsets of `ctts`. `None` when the track has no `ctts` (each sample is
/// shown when it is decoded) or the tables cannot be read.
fn mp4_first_presentation(stbl: &[u8]) -> Option<i64> {
    let ctts = mp4_child(stbl, b"ctts")?;
    let stts = mp4_child(stbl, b"stts")?;
    let signed = ctts.first() == Some(&1);
    let mut times = DecodeTimes {
        stts,
        runs: mp4_u32(stts, 4)? as usize,
        run: 0,
        left: 0,
        delta: 0,
        time: 0,
    };
    let mut earliest: Option<i64> = None;
    for entry in 0..mp4_u32(ctts, 4)? as usize {
        let count = u64::from(mp4_u32(ctts, 8 + entry * 8)?);
        let raw = mp4_u32(ctts, 12 + entry * 8)?;
        let offset = if signed {
            i64::from(raw.cast_signed())
        } else {
            i64::from(raw)
        };
        if count == 0 {
            continue;
        }
        if times.ready().is_none() {
            break;
        }
        // In a run of one offset the first sample decodes, and so shows,
        // earliest.
        let shown = times.time.saturating_add(offset);
        earliest = Some(earliest.map_or(shown, |seen| seen.min(shown)));
        if times.skip(count).is_none() {
            break;
        }
    }
    earliest
}

/// A `trak` box (whole, header included) with an edit list added when its
/// first picture is shown later than zero, or `None` when it needs none.
///
/// Windows' H.264 encoder writes B frames, so the first picture is shown
/// one frame after it is decoded (`ctts`), and Media Foundation's MPEG-4
/// sink writes no edit list. Without one, players (Windows' own and
/// ffmpeg alike) start the pictures one frame after the sound, and the
/// movie runs one frame long. The edit list (`edts` holding `elst`) starts
/// the track at its first shown picture, as other MP4 writers do.
fn mp4_track_with_edit(trak: &[u8]) -> Option<Vec<u8>> {
    let body = trak.get(mp4_header(trak)..)?;
    let tkhd = mp4_child(body, b"tkhd")?;
    let stbl = mp4_child(mp4_child(mp4_child(body, b"mdia")?, b"minf")?, b"stbl")?;
    let start = mp4_first_presentation(stbl)?;
    if start <= 0 {
        return None;
    }
    // The track's length on the movie's time scale.
    let duration = if tkhd.first() == Some(&1) {
        u64::from_be_bytes(tkhd.get(28..36)?.try_into().ok()?)
    } else {
        u64::from(mp4_u32(tkhd, 20)?)
    };
    mp4_add_edit(body, duration, start)
}

// Duration is in movie ticks. Start is on this track's media clock.
fn mp4_add_edit(body: &[u8], duration: u64, start: i64) -> Option<Vec<u8>> {
    let children = mp4_boxes(body)?;
    if children.iter().any(|child| &child.kind == b"edts") {
        return None;
    }
    let mut elst = Vec::with_capacity(28);
    if let (Ok(duration), Ok(start)) = (u32::try_from(duration), i32::try_from(start)) {
        elst.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        elst.extend_from_slice(&duration.to_be_bytes());
        elst.extend_from_slice(&start.to_be_bytes());
    } else {
        elst.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 1]);
        elst.extend_from_slice(&duration.to_be_bytes());
        elst.extend_from_slice(&start.to_be_bytes());
    }
    // Played at normal speed: 1.0 in 16.16 fixed point.
    elst.extend_from_slice(&[0, 1, 0, 0]);
    let edts = mp4_wrap(b"edts", &mp4_wrap(b"elst", &elst));
    let mut inner = Vec::with_capacity(body.len() + edts.len());
    for child in &children {
        inner.extend_from_slice(&body[child.start..child.start + child.len]);
        if &child.kind == b"tkhd" {
            inner.extend_from_slice(&edts);
        }
    }
    Some(mp4_wrap(b"trak", &inner))
}

/// The `moov` box (whole) with an edit list in every track that needs one
/// ([`mp4_track_with_edit`]); as it was when none does.
fn mp4_index_with_edits(moov: &[u8]) -> Vec<u8> {
    let Some(children) = moov
        .get(mp4_header(moov)..)
        .and_then(|body| mp4_boxes(body).map(|children| (body, children)))
    else {
        return moov.to_vec();
    };
    let (body, children) = children;
    let mut changed = false;
    let mut inner = Vec::with_capacity(body.len() + 72);
    for child in &children {
        let whole = &body[child.start..child.start + child.len];
        let edited = if &child.kind == b"trak" {
            mp4_track_with_edit(whole)
        } else {
            None
        };
        if let Some(trak) = edited {
            inner.extend_from_slice(&trak);
            changed = true;
        } else {
            inner.extend_from_slice(whole);
        }
    }
    if changed {
        mp4_wrap(b"moov", &inner)
    } else {
        moov.to_vec()
    }
}

/// The MP4 `bytes` with its index (`moov`) moved in front of the picture
/// and sound data (`mdat`), so the file starts playing while it loads and
/// sites take it as it is ("fast start"). Every chunk offset is moved
/// with the data it points at. A track whose first picture is shown later
/// than zero (B frames) gains an edit list, so pictures and sound start
/// together ([`mp4_track_with_edit`]). A file whose index is already first
/// and needs no edit list comes back unchanged.
///
/// # Errors
/// When the boxes cannot be read, an offset points outside every box, or
/// a 32-bit offset table would overflow (a file of nearly 4 GB); the file
/// as given is still a valid MP4 then.
pub fn mp4_index_first(bytes: &[u8]) -> Result<Vec<u8>, MovieError> {
    mp4_reindex(bytes, None)
}

// The encoder can finish an audio track before fast start. Relocate
// chunks once, with the final sizes of both the audio and video edits.
fn mp4_reindex(bytes: &[u8], edited: Option<Vec<u8>>) -> Result<Vec<u8>, MovieError> {
    let broken = || MovieError::Encoder("the MP4 boxes cannot be read".to_owned());
    let boxes = mp4_boxes(bytes).ok_or_else(broken)?;
    let moov = boxes
        .iter()
        .position(|found| &found.kind == b"moov")
        .ok_or_else(broken)?;
    let Some(first_data) = boxes.iter().position(|found| &found.kind == b"mdat") else {
        return Ok(bytes.to_vec());
    };
    let index = &boxes[moov];
    let old_index = &bytes[index.start..index.start + index.len];
    let mut index_bytes = edited.unwrap_or_else(|| mp4_index_with_edits(old_index));
    if moov < first_data && index_bytes == old_index {
        return Ok(bytes.to_vec());
    }
    // The new order: what came before the data, the index, then the rest.
    let mut order: Vec<usize> = (0..first_data).filter(|at| *at != moov).collect();
    order.push(moov);
    order.extend((first_data..boxes.len()).filter(|at| *at != moov));
    // Where each box lands; the index may have grown by its edit lists.
    let mut landing = vec![0_u64; boxes.len()];
    let mut at = 0_u64;
    for position in &order {
        landing[*position] = at;
        at += if *position == moov {
            index_bytes.len() as u64
        } else {
            boxes[*position].len as u64
        };
    }
    // Chunks live in the data boxes, never in the index.
    let moved = |offset: u64| -> Option<u64> {
        let (position, found) = boxes.iter().enumerate().find(|(position, found)| {
            *position != moov
                && (found.start as u64..(found.start + found.len) as u64).contains(&offset)
        })?;
        Some(landing[position] + (offset - found.start as u64))
    };
    let header = mp4_header(&index_bytes);
    mp4_shift_offsets(&mut index_bytes[header..], &moved)?;
    let mut out = Vec::with_capacity(bytes.len() + index_bytes.len());
    for position in order {
        if position == moov {
            out.extend_from_slice(&index_bytes);
        } else {
            let found = &boxes[position];
            out.extend_from_slice(&bytes[found.start..found.start + found.len]);
        }
    }
    Ok(out)
}

/// The most frames [`decode_frames`] reads from one file.
pub const MAX_FRAMES: usize = 3_000;

/// The frames of a movie or an animated picture, each a straight RGBA8
/// tile, and its frames per second: animated GIF, animated PNG, animated
/// WebP and Motion JPEG AVI (as Sue writes it). At most [`MAX_FRAMES`].
/// Keeps the legacy 1 to 120 fps range. Use [`decode_frames_at_rate`]
/// to retain exact movie rates up to 240 fps.
///
/// # Errors
/// If the file is none of these or cannot be read.
pub fn decode_frames(bytes: &[u8]) -> Result<(Vec<RasterTile2D>, f64), String> {
    decode_frames_at_rate(bytes).map(|(tiles, rate)| (tiles, rate.as_f64().clamp(1.0, 120.0)))
}

/// Like [`decode_frames`], with the stream's exact clock for a new timeline.
/// Animated pictures with unequal delays use their mean frame duration.
///
/// # Errors
/// If the file is unsupported or its pictures cannot be decoded.
pub fn decode_frames_at_rate(bytes: &[u8]) -> Result<(Vec<RasterTile2D>, Rate), String> {
    use image::AnimationDecoder;
    use std::io::Cursor;
    let collect = |frames: image::Frames<'_>| -> Result<(Vec<RasterTile2D>, Rate), String> {
        let mut tiles = Vec::new();
        let mut total_ms = 0.0;
        let mut first = None;
        let mut constant = true;
        for frame in frames.take(MAX_FRAMES) {
            let frame = frame.map_err(|error| error.to_string())?;
            let (numer, denom) = frame.delay().numer_denom_ms();
            constant &= *first.get_or_insert((numer, denom)) == (numer, denom);
            total_ms += f64::from(numer) / f64::from(denom.max(1));
            let buffer = frame.into_buffer();
            let (width, height) = buffer.dimensions();
            tiles.push(
                RasterTile2D::from_bytes(
                    width,
                    height,
                    sue_core::PixelFormat::Rgba8,
                    buffer.into_raw(),
                )
                .map_err(|error| error.to_string())?,
            );
        }
        if tiles.is_empty() {
            return Err("the file has no frames".to_owned());
        }
        // An APNG delay can hold an exact frame ratio. GIF and WebP
        // usually have whole millisecond delays, even when they vary.
        let ticks = 1000 * tiles.len() as u32;
        let rate = if total_ms == 0.0 {
            Rate::new(12, 1)
        } else if constant
            && let Some((n, d)) = first
            && let Some(hz) = d.checked_mul(1000)
            && (n..=n.saturating_mul(240)).contains(&hz)
        {
            Rate::new(hz, n)
        } else if total_ms.fract() == 0.0 && (1.0..=f64::from(ticks)).contains(&total_ms) {
            Rate::new(ticks.min((total_ms as u32) * 240), total_ms as u32)
        } else {
            let fps = (f64::from(ticks) / total_ms).clamp(1.0, 240.0);
            Rate::new((fps * 1_000_000.0).round() as u32, 1_000_000)
        };
        Ok((tiles, rate))
    };
    if bytes.starts_with(b"GIF8") {
        let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
            .map_err(|error| error.to_string())?;
        return collect(decoder.into_frames());
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let decoder = image::codecs::png::PngDecoder::new(Cursor::new(bytes))
            .map_err(|error| error.to_string())?;
        if decoder.is_apng().map_err(|error| error.to_string())? {
            let frames = decoder
                .apng()
                .map_err(|error| error.to_string())?
                .into_frames();
            return collect(frames);
        }
        let tile = crate::decode_png(bytes)?.tile;
        return Ok((vec![tile], Rate::new(12, 1)));
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
            .map_err(|error| error.to_string())?;
        return collect(decoder.into_frames());
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"AVI ") {
        return avi_frames(bytes);
    }
    Err("Sue reads movies as animated GIF, PNG or WebP, or Motion JPEG AVI".to_owned())
}

// Walk RIFF boundaries so a stream tag in JUNK, audio or JPEG data
// cannot supply the clock. Split before adding any padding on 32-bit.
fn avi_chunk<'a>(bytes: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
    let data = *bytes;
    let (header, rest) = data.split_at_checked(8)?;
    let size = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
    let (body, rest) = rest.split_at_checked(size)?;
    *bytes = rest.get(size % 2..)?;
    Some((&header[..4], body))
}

fn avi_clock(mut header: &[u8], video: u8) -> Rate {
    let mut fallback = Rate::new(12, 1);
    let mut stream_index = 0_usize;
    while let Some((tag, data)) = avi_chunk(&mut header) {
        if tag == b"avih" && data.len() >= 56 {
            let micros = u32::from_le_bytes(data[..4].try_into().unwrap());
            if (4166..=1_000_000).contains(&micros) {
                // Old headers may have only integer microseconds. Recover
                // familiar clocks only within that one tick of uncertainty.
                let rounded = (1_000_000 + micros / 2) / micros;
                fallback = [
                    Rate::new(rounded, 1),
                    Rate::FPS_23_976,
                    Rate::FPS_29_97,
                    Rate::FPS_59_94,
                ]
                .into_iter()
                .find(|rate| {
                    let scale = u64::from(rate.numerator());
                    (scale * u64::from(micros)).abs_diff(1_000_000 * u64::from(rate.denominator()))
                        < scale
                })
                .unwrap_or_else(|| Rate::new(1_000_000, micros));
            }
        }
        if tag == b"LIST"
            && let Some(mut stream) = data.strip_prefix(b"strl")
        {
            let index = stream_index;
            stream_index += 1;
            if index != usize::from(video) {
                continue;
            }
            while let Some((kind, body)) = avi_chunk(&mut stream) {
                if kind != b"strh" {
                    continue;
                }
                if body.len() >= 56 && body.starts_with(b"vids") {
                    let scale = u32::from_le_bytes(body[20..24].try_into().unwrap());
                    let rate = u32::from_le_bytes(body[24..28].try_into().unwrap());
                    if scale != 0 && (scale..=scale.saturating_mul(240)).contains(&rate) {
                        return Rate::new(rate, scale);
                    }
                }
                break;
            }
        }
    }
    fallback
}

/// The JPEG frames of a Motion JPEG AVI and its frame rate.
fn avi_frames(mut bytes: &[u8]) -> Result<(Vec<RasterTile2D>, Rate), String> {
    let (_, riff) = avi_chunk(&mut bytes).ok_or("the AVI is cut short")?;
    let mut lists = riff.strip_prefix(b"AVI ").ok_or("the AVI has no frames")?;
    let mut header = &[][..];
    let mut movie = loop {
        let (tag, body) = avi_chunk(&mut lists).ok_or("the AVI has no frames")?;
        if tag == b"LIST" {
            if let Some(data) = body.strip_prefix(b"hdrl") {
                header = data;
            } else if let Some(data) = body.strip_prefix(b"movi") {
                break data;
            }
        }
    };
    let mut tiles = Vec::new();
    let mut video = None;
    let mut record: &[u8] = &[];
    while (!movie.is_empty() || !record.is_empty()) && tiles.len() < MAX_FRAMES {
        let in_record = !record.is_empty();
        let (tag, body) = avi_chunk(if in_record { &mut record } else { &mut movie })
            .ok_or("the AVI is cut short")?;
        if !in_record && tag == b"LIST" {
            record = body.strip_prefix(b"rec ").unwrap_or_default();
            continue;
        }
        if (tag[2..] == *b"dc" || tag[2..] == *b"db") && tag[..2].iter().all(u8::is_ascii_digit) {
            // The first two digits select a strl by its order in hdrl.
            // A second video stream cannot change the first one's clock.
            let stream = (tag[0] - b'0') * 10 + (tag[1] - b'0');
            if *video.get_or_insert(stream) != stream {
                continue;
            }
            if body.starts_with(&[0xFF, 0xD8]) {
                tiles.push(crate::decode_jpeg(body)?.tile);
            } else {
                return Err("only Motion JPEG AVI movies are read".to_owned());
            }
        }
    }
    let video = video.ok_or("the AVI has no frames")?;
    Ok((tiles, avi_clock(header, video)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    fn scored_avi(rate: Rate) -> Vec<u8> {
        let mut settings = MovieSettings::new(8, 8, 24);
        settings.rate = (rate.numerator(), rate.denominator());
        settings.sound = Some(MovieSound {
            rate: 48_000,
            channels: 2,
        });
        let mut writer = MjpegAvi::sink(settings).unwrap();
        writer.write_frame(&solid(8, 8, [40, 60, 80, 255])).unwrap();
        writer.finish()
    }

    #[test]
    fn exact_video_clocks_round_trip_through_avi_and_apng() {
        for rate in [
            Rate::FPS_23_976,
            Rate::FPS_29_97,
            Rate::FPS_59_94,
            Rate::new(2997, 100),
            Rate::new(25, 2),
            Rate::FPS_24,
            Rate::new(240, 1),
        ] {
            let avi = scored_avi(rate);
            assert_eq!(decode_frames_at_rate(&avi).unwrap().1, rate);
            assert_eq!(decode_frames(&avi).unwrap().1, rate.as_f64().min(120.0));
            let mut png = std::io::Cursor::new(Vec::new());
            crate::write_animation(&mut png, crate::AnimationFormat::Apng, rate, 2, |i| {
                Ok(solid(8, 8, [i as u8, 30, 50, 255]))
            })
            .unwrap();
            assert_eq!(decode_frames_at_rate(png.get_ref()).unwrap().1, rate);
        }
    }

    #[test]
    fn avi_uses_only_video_headers_even_with_audio_first_or_bad_metadata() {
        let rate = Rate::new(2997, 100);
        let mut bytes = scored_avi(rate);
        let find = |data: &[u8], tag: &[u8; 4]| data.windows(4).position(|s| s == tag).unwrap();
        let avih = find(&bytes, b"avih") + 8;
        bytes[avih..avih + 4].copy_from_slice(&50_000_u32.to_le_bytes());
        let video_list = find(&bytes, b"strl") - 8;
        let width = 8 + read(&bytes, video_list + 4) as usize;
        let movie = find(&bytes, b"movi");
        bytes[video_list..movie - 8].rotate_left(width);
        // Renumber the interleaved video and PCM chunks for the new order.
        let sound = movie + 12 + (read(&bytes, movie + 8) as usize).next_multiple_of(2);
        bytes[movie + 4..movie + 6].copy_from_slice(b"01");
        bytes[sound..sound + 2].copy_from_slice(b"00");
        let audio = find(&bytes, b"auds");
        let video = find(&bytes, b"vids");
        assert!(audio < video);
        bytes[audio + 20..audio + 24].copy_from_slice(&1_u32.to_le_bytes());
        bytes[audio + 24..audio + 28].copy_from_slice(&48_u32.to_le_bytes());
        assert_eq!(decode_frames_at_rate(&bytes).unwrap().1, rate);
        let mut unrelated = bytes.clone();
        unrelated[audio..audio + 4].copy_from_slice(b"vids");
        assert_eq!(decode_frames_at_rate(&unrelated).unwrap().1, rate);
        for (scale, hz) in [(0_u32, 30_u32), (1, 0), (1, u32::MAX), (u32::MAX, 1)] {
            let mut bad = bytes.clone();
            bad[video + 20..video + 24].copy_from_slice(&scale.to_le_bytes());
            bad[video + 24..video + 28].copy_from_slice(&hz.to_le_bytes());
            assert_eq!(decode_frames_at_rate(&bad).unwrap().1, Rate::new(20, 1));
        }
        // A plausible strh inside another chunk is not a stream.
        bytes[video - 20..video - 16].copy_from_slice(b"JUNK");
        assert_eq!(decode_frames_at_rate(&bytes).unwrap().1, Rate::new(20, 1));
        bytes[avih..avih + 4].copy_from_slice(&33_366_u32.to_le_bytes());
        assert_eq!(decode_frames_at_rate(&bytes).unwrap().1, Rate::FPS_29_97);
        bytes[avih..avih + 4].fill(0);
        assert_eq!(decode_frames_at_rate(&bytes).unwrap().1, Rate::new(12, 1));
        bytes[movie + 8..movie + 12].fill(255);
        assert!(decode_frames_at_rate(&bytes).is_err());
    }

    #[test]
    fn movies_and_animations_read_back_frame_by_frame() {
        let frame = |shade: u8| {
            RasterTile2D::from_bytes(
                8,
                6,
                PixelFormat::Rgba8,
                [shade, shade, shade, 255].repeat(48),
            )
            .unwrap()
        };
        let mut video = MjpegAvi::new(8, 6, 10);
        for shade in [0_u8, 255] {
            video.push_frame(&frame(shade), 95).unwrap();
        }
        let (frames, fps) = decode_frames(&video.finish()).unwrap();
        assert_eq!(frames.len(), 2);
        assert!((fps - 10.0).abs() < 0.01);
        assert!(frames[1].bytes().unwrap()[0] > 200, "the white frame");
        let gif = crate::encode_gif_animation(&[frame(0), frame(255), frame(0)], 50).unwrap();
        let (frames, fps) = decode_frames(&gif).unwrap();
        assert_eq!(frames.len(), 3);
        assert!((fps - 20.0).abs() < 0.5);
        assert!(decode_frames(b"not a movie").is_err());
    }

    #[test]
    fn frames_become_an_indexed_motion_jpeg_avi() {
        let mut video = MjpegAvi::new(32, 16, 12);
        for shade in [0_u8, 128, 255] {
            let tile = RasterTile2D::from_bytes(
                32,
                16,
                PixelFormat::Rgba8,
                [shade, shade, shade, 255].repeat(32 * 16),
            )
            .unwrap();
            video.push_frame(&tile, 80).unwrap();
        }
        let wrong = RasterTile2D::new(8, 8, PixelFormat::Rgba8).unwrap();
        assert!(
            video.push_frame(&wrong, 80).is_err(),
            "every frame the same size"
        );
        assert_eq!(video.frames(), 3);
        let bytes = video.finish();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(read(&bytes, 4) as usize, bytes.len() - 8);
        assert_eq!(&bytes[8..12], b"AVI ");
        // The main header: frame time, frame count, size.
        let avih = bytes.windows(4).position(|tag| tag == b"avih").unwrap() + 8;
        assert_eq!(read(&bytes, avih), 1_000_000 / 12);
        assert_eq!(read(&bytes, avih + 16), 3);
        assert_eq!((read(&bytes, avih + 32), read(&bytes, avih + 36)), (32, 16));
        // The index points at each frame, a JPEG.
        let movi = bytes.windows(4).position(|tag| tag == b"movi").unwrap();
        let idx1 = bytes.windows(4).rposition(|tag| tag == b"idx1").unwrap();
        assert_eq!(read(&bytes, idx1 + 4), 3 * 16);
        for entry in 0..3 {
            let at = idx1 + 8 + entry * 16;
            assert_eq!(&bytes[at..at + 4], b"00dc");
            let frame = movi + read(&bytes, at + 8) as usize;
            assert_eq!(&bytes[frame..frame + 4], b"00dc");
            assert_eq!(
                &bytes[frame + 8..frame + 10],
                [0xFF, 0xD8],
                "a JPEG starts there"
            );
            let decoded =
                crate::decode_jpeg(&bytes[frame + 8..frame + 8 + read(&bytes, at + 12) as usize])
                    .unwrap();
            assert_eq!((decoded.tile.width(), decoded.tile.height()), (32, 16));
        }
    }

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> RasterTile2D {
        RasterTile2D::from_bytes(
            width,
            height,
            PixelFormat::Rgba8,
            rgba.repeat((width * height) as usize),
        )
        .unwrap()
    }

    /// The luma, Cb and Cr of a solid picture.
    fn yuv(rgba: [u8; 4]) -> (u8, u8, u8) {
        let nv12 = rgba_to_nv12(&solid(2, 2, rgba)).unwrap();
        assert_eq!(nv12.bytes.len(), 6);
        assert!(nv12.bytes[..4].iter().all(|luma| *luma == nv12.bytes[0]));
        (nv12.bytes[0], nv12.bytes[4], nv12.bytes[5])
    }

    #[test]
    fn nv12_matches_bt709_limited_range_computed_by_hand() {
        // Y = 16 + 219 (0.2126 R + 0.7152 G + 0.0722 B) / 255,
        // Cb = 128 + 224 (B - Y') / (1.8556 * 255),
        // Cr = 128 + 224 (R - Y') / (1.5748 * 255), Y' the unscaled sum.
        assert_eq!(yuv([255, 255, 255, 255]), (235, 128, 128), "white");
        assert_eq!(yuv([0, 0, 0, 255]), (16, 128, 128), "black");
        // Red: 16 + 46.56; 128 - 25.66; 128 + 112.
        assert_eq!(yuv([255, 0, 0, 255]), (63, 102, 240), "red");
        // Green: 16 + 156.63; 128 - 86.34; 128 - 101.73.
        assert_eq!(yuv([0, 255, 0, 255]), (173, 42, 26), "green");
        // Blue: 16 + 15.81; 128 + 112; 128 - 10.27.
        assert_eq!(yuv([0, 0, 255, 255]), (32, 240, 118), "blue");
        // Mid grey 128: 16 + 109.93.
        assert_eq!(yuv([128, 128, 128, 255]), (126, 128, 128), "grey");
        // Half transparent black over white is grey 128 (127.5 rounds up).
        assert_eq!(yuv([0, 0, 0, 128]), yuv([127, 127, 127, 255]), "over white");
        assert_eq!(yuv([9, 99, 199, 0]), (235, 128, 128), "clear is white");
    }

    #[test]
    fn nv12_planes_are_laid_out_and_odd_sizes_padded_with_the_edge() {
        // 3 by 3: a red column, a green column, a blue column; the padded
        // fourth column repeats the blue and the fourth row the third.
        let mut pixels = Vec::new();
        for _ in 0..3 {
            for color in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
                pixels.extend_from_slice(&color);
            }
        }
        let tile = RasterTile2D::from_bytes(3, 3, PixelFormat::Rgba8, pixels).unwrap();
        let nv12 = rgba_to_nv12(&tile).unwrap();
        assert_eq!((nv12.width, nv12.height), (4, 4));
        assert_eq!(nv12.bytes.len(), 16 + 8);
        for row in nv12.bytes[..16].chunks(4) {
            assert_eq!(row, [63, 173, 32, 32], "luma per column");
        }
        // The left block averages red and green (127.5, 127.5, 0); the
        // right block is all blue.
        let chroma = &nv12.bytes[16..];
        assert_eq!(chroma[..4], chroma[4..], "both chroma rows alike");
        assert_eq!(&chroma[2..4], [240, 118], "blue block");
        // (128,128,0) by hand: Cb 128 - 224 * 0.9278 * 128 / (1.8556 * 255)
        // = 71.8; Cr 128 + 224 * 0.0722 * 128 / (1.5748 * 255) = 133.2.
        let (cb, cr) = (chroma[0], chroma[1]);
        assert!((71..=72).contains(&cb), "{cb}");
        assert!((133..=134).contains(&cr), "{cr}");
        // Wrong lengths and sizes are refused, never a panic.
        let mut out = Vec::new();
        assert_eq!(
            rgba_to_nv12_into(&[0; 15], 2, 2, 2, 2, &mut out),
            Err(MovieError::NoPixels)
        );
        assert_eq!(
            rgba_to_nv12_into(&[0; 16], 2, 2, 3, 2, &mut out),
            Err(MovieError::BadSize)
        );
        assert_eq!(
            rgba_to_nv12_into(&[0; 16], 2, 2, 4, 2, &mut out),
            Err(MovieError::BadSize)
        );
        assert_eq!(
            rgba_to_nv12_into(&[], 0, 0, 0, 0, &mut out),
            Err(MovieError::BadSize)
        );
        let float = RasterTile2D::new(2, 2, PixelFormat::RgbaF32).unwrap();
        assert_eq!(rgba_to_nv12(&float), Err(MovieError::NoPixels));
    }

    #[test]
    fn movie_settings_pad_time_and_check() {
        let mut settings = MovieSettings::new(1921, 1081, 24);
        assert_eq!(settings.encoded_size(MovieFormat::Mp4H264), (1922, 1082));
        assert_eq!(settings.encoded_size(MovieFormat::MjpegAvi), (1921, 1081));
        assert!(settings.is_padded(MovieFormat::Mp4H264));
        assert!(!settings.is_padded(MovieFormat::MjpegAvi));
        assert_eq!(settings.frame_time(24), TICKS_PER_SECOND);
        assert_eq!(settings.frame_time(1), 416_666);
        settings.rate = (30_000, 1001);
        assert_eq!(settings.frame_time(1), 333_666);
        assert_eq!(settings.frame_time(30_000), 1001 * TICKS_PER_SECOND);
        assert!(settings.check(MovieFormat::Mp4H264).is_ok());
        settings.rate = (0, 1);
        assert_eq!(
            settings.check(MovieFormat::Mp4H264),
            Err(MovieError::BadRate)
        );
        settings.rate = (24, 1);
        settings.sound = Some(MovieSound {
            rate: 48_000,
            channels: 2,
        });
        assert!(settings.check(MovieFormat::Mp4H264).is_ok());
        assert!(settings.check(MovieFormat::MjpegAvi).is_ok());
        settings.sound = Some(MovieSound {
            rate: 48_000,
            channels: 6,
        });
        assert_eq!(
            settings.check(MovieFormat::Mp4H264),
            Err(MovieError::BadSound)
        );
        settings.sound = Some(MovieSound {
            rate: 22_050,
            channels: 2,
        });
        assert_eq!(
            settings.check(MovieFormat::Mp4H264),
            Err(MovieError::BadSound)
        );
        for (width, height) in [(4096, 4096), (7680, 4320), (4098, 1000)] {
            let huge = MovieSettings::new(width, height, 24);
            assert_eq!(huge.check(MovieFormat::Mp4H264), Err(MovieError::BadSize));
        }
        for (width, height) in [(3840, 2160), (4096, 2304), (2304, 4096), (34, 34)] {
            let fits = MovieSettings::new(width, height, 24);
            assert!(
                fits.check(MovieFormat::Mp4H264).is_ok(),
                "{width} by {height}"
            );
        }
        let tiny = MovieSettings::new(16, 16, 24);
        assert_eq!(tiny.check(MovieFormat::Mp4H264), Err(MovieError::BadSize));
        assert!(tiny.check(MovieFormat::MjpegAvi).is_ok());
    }

    #[test]
    fn format_and_quality_names_are_stable() {
        // Saved in settings and presets: never renamed (rule 4).
        let ids: Vec<_> = MovieFormat::ALL.iter().map(|format| format.id()).collect();
        assert_eq!(
            ids,
            [
                "mp4-h264",
                "avi-mjpeg",
                "mov-prores-422-hq",
                "mov-prores-4444"
            ]
        );
        let ids: Vec<_> = MovieQuality::ALL
            .iter()
            .map(|quality| quality.id())
            .collect();
        assert_eq!(ids, ["small", "normal", "high"]);
        for format in MovieFormat::ALL {
            assert_eq!(MovieFormat::from_id(format.id()), Some(format));
        }
        for quality in MovieQuality::ALL {
            assert_eq!(MovieQuality::from_id(quality.id()), Some(quality));
        }
        assert_eq!(MovieFormat::from_id("mov"), None);
        assert_eq!(MovieFormat::Mp4H264.extension(), "mp4");
        assert!(MovieFormat::Mp4H264.carries_sound());
        assert!(MovieFormat::MjpegAvi.carries_sound());
        // Higher quality never squeezes harder.
        for pair in MovieQuality::ALL.windows(2) {
            assert!(pair[0].h264_quality() < pair[1].h264_quality());
            assert!(pair[0].jpeg_quality() < pair[1].jpeg_quality());
        }
    }

    #[test]
    fn motion_jpeg_avi_is_one_movie_sink() {
        let mut settings = MovieSettings::new(16, 8, 12);
        settings.rate = (25, 2);
        let mut sink: Box<dyn MovieSink> = Box::new(MjpegAvi::sink(settings).unwrap());
        assert_eq!(sink.format(), MovieFormat::MjpegAvi);
        assert_eq!(sink.settings(), &settings);
        assert_eq!(
            sink.push_frame(&solid(8, 8, [0, 0, 0, 255])),
            Err(MovieError::WrongSize)
        );
        assert_eq!(sink.push_sound(&[0.0; 4]), Err(MovieError::NoSoundTrack));
        for shade in [0_u8, 255] {
            sink.push_frame(&solid(16, 8, [shade, shade, shade, 255]))
                .unwrap();
        }
        assert_eq!(sink.frames(), 2);
        let bytes = sink.finish().unwrap();
        let (frames, fps) = decode_frames(&bytes).unwrap();
        assert_eq!(frames.len(), 2);
        assert!((fps - 12.5).abs() < 0.01, "{fps}");
        let empty: Box<dyn MovieSink> = Box::new(MjpegAvi::sink(settings).unwrap());
        assert_eq!(empty.finish(), Err(MovieError::NoFrames));
        settings.sound = Some(MovieSound {
            rate: 48_000,
            channels: 2,
        });
        let mut scored: Box<dyn MovieSink> = Box::new(MjpegAvi::sink(settings).unwrap());
        scored.push_frame(&solid(16, 8, [90, 90, 90, 255])).unwrap();
        scored.push_sound(&[0.5, -0.5]).unwrap();
        let bytes = scored.finish().unwrap();
        assert!(bytes.windows(4).any(|tag| tag == b"auds"));
        assert_eq!(decode_frames(&bytes).unwrap().0.len(), 1);
        // The sink writes what the plain writer writes.
        let mut plain = MjpegAvi::new(16, 8, 12);
        plain
            .push_frame(
                &solid(16, 8, [9, 9, 9, 255]),
                MovieQuality::Normal.jpeg_quality(),
            )
            .unwrap();
        let mut sink: Box<dyn MovieSink> =
            Box::new(MjpegAvi::sink(MovieSettings::new(16, 8, 12)).unwrap());
        sink.push_frame(&solid(16, 8, [9, 9, 9, 255])).unwrap();
        assert_eq!(sink.finish().unwrap(), plain.finish());
    }

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    /// An MP4 shaped like Media Foundation's: ftyp, mdat, then moov whose
    /// one track's chunk offsets point at the two chunks in mdat.
    fn index_last() -> (Vec<u8>, [&'static [u8]; 2]) {
        let chunks: [&[u8]; 2] = [b"FIRST-CHUNK", b"SECOND"];
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isomavc1");
        let mdat_start = ftyp.len() + 8;
        let offsets = [mdat_start, mdat_start + chunks[0].len()];
        let mut stco = vec![0, 0, 0, 0, 0, 0, 0, 2];
        for offset in offsets {
            stco.extend_from_slice(&(offset as u32).to_be_bytes());
        }
        let stbl = mp4_box(b"stbl", &mp4_box(b"stco", &stco));
        let trak = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"minf", &stbl)));
        let moov = mp4_box(b"moov", &[mp4_box(b"mvhd", &[0; 12]), trak].concat());
        let mdat = mp4_box(b"mdat", &chunks.concat());
        ([ftyp, mdat, moov].concat(), chunks)
    }

    #[test]
    fn the_mp4_index_moves_first_with_its_offsets() {
        let (file, chunks) = index_last();
        let moved = mp4_index_first(&file).unwrap();
        assert_eq!(moved.len(), file.len());
        let tags: Vec<_> = mp4_boxes(&moved)
            .unwrap()
            .iter()
            .map(|found| found.kind)
            .collect();
        assert_eq!(tags, [*b"ftyp", *b"moov", *b"mdat"]);
        // Each offset still points at its chunk.
        let stco = moved.windows(4).position(|tag| tag == b"stco").unwrap() + 4;
        for (entry, chunk) in chunks.iter().enumerate() {
            let at = stco + 8 + entry * 4;
            let offset = u32::from_be_bytes(moved[at..at + 4].try_into().unwrap()) as usize;
            assert_eq!(&moved[offset..offset + chunk.len()], *chunk);
        }
        // Already first: unchanged. Moving twice changes nothing more.
        assert_eq!(mp4_index_first(&moved).unwrap(), moved);
        // Not an MP4, or cut short: an error, never a panic.
        assert!(mp4_index_first(b"not an mp4 file").is_err());
        assert!(mp4_index_first(&file[..file.len() - 3]).is_err());
        let no_index = [mp4_box(b"ftyp", b"isom"), mp4_box(b"mdat", b"x")].concat();
        assert!(mp4_index_first(&no_index).is_err());
    }

    /// A track as Media Foundation writes one: `tkhd` (version 0, length
    /// `duration`), then `mdia`, `minf`, `stbl` with `stts` (three samples
    /// 1000 apart), `ctts` (`offsets`) and `stco` (`chunk`).
    fn track(duration: u32, offsets: [u32; 3], chunk: u32) -> Vec<u8> {
        let mut tkhd = vec![0_u8; 20];
        tkhd.extend_from_slice(&duration.to_be_bytes());
        tkhd.extend_from_slice(&[0; 60]);
        let stts = [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0x03, 0xE8];
        let mut ctts = vec![0, 0, 0, 0, 0, 0, 0, 3];
        for offset in offsets {
            ctts.extend_from_slice(&1_u32.to_be_bytes());
            ctts.extend_from_slice(&offset.to_be_bytes());
        }
        let mut stco = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stco.extend_from_slice(&chunk.to_be_bytes());
        let stbl = mp4_box(
            b"stbl",
            &[
                mp4_box(b"stts", &stts),
                mp4_box(b"ctts", &ctts),
                mp4_box(b"stco", &stco),
            ]
            .concat(),
        );
        let mdia = mp4_box(b"mdia", &mp4_box(b"minf", &stbl));
        mp4_box(b"trak", &[mp4_box(b"tkhd", &tkhd), mdia].concat())
    }

    #[test]
    fn b_frames_get_an_edit_list_so_pictures_start_with_the_sound() {
        // Pictures shown at 1000, 4000 and 2000 (B frames): the first
        // shown is at 1000, one frame late without an edit list. Sound
        // shown as decoded (offsets of zero) needs none.
        let chunks: [&[u8]; 2] = [b"PICTURES", b"SOUND"];
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isomavc1");
        let mdat_start = (ftyp.len() + 8) as u32;
        let video = track(3000, [1000, 3000, 0], mdat_start);
        let sound = track(3000, [0, 0, 0], mdat_start + chunks[0].len() as u32);
        let moov = mp4_box(
            b"moov",
            &[mp4_box(b"mvhd", &[0; 12]), video, sound].concat(),
        );
        let mdat = mp4_box(b"mdat", &chunks.concat());
        let file = [ftyp, mdat, moov].concat();
        let moved = mp4_index_first(&file).unwrap();
        assert_eq!(moved.len(), file.len() + 36, "one edts of 36 bytes");
        let tags: Vec<_> = mp4_boxes(&moved).unwrap().iter().map(|b| b.kind).collect();
        assert_eq!(tags, [*b"ftyp", *b"moov", *b"mdat"]);
        // One edit list: the whole length, starting at the first shown
        // picture, at normal speed.
        let elsts: Vec<_> = moved
            .windows(4)
            .enumerate()
            .filter(|(_, tag)| *tag == b"elst")
            .map(|(at, _)| at + 4)
            .collect();
        assert_eq!(elsts.len(), 1, "only the picture track needs one");
        let elst = &moved[elsts[0]..elsts[0] + 20];
        assert_eq!(elst[..8], [0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(read_be(elst, 8), 3000, "the track's length");
        assert_eq!(read_be(elst, 12), 1000, "starts at the first shown");
        assert_eq!(read_be(elst, 16), 0x0001_0000, "normal speed");
        // It sits right after tkhd, and each offset still finds its chunk.
        let edts = moved.windows(4).position(|tag| tag == b"edts").unwrap();
        let tkhd = moved.windows(4).position(|tag| tag == b"tkhd").unwrap();
        assert_eq!(tkhd + 4 + 84, edts - 4);
        let stcos: Vec<_> = moved
            .windows(4)
            .enumerate()
            .filter(|(_, tag)| *tag == b"stco")
            .map(|(at, _)| at + 4)
            .collect();
        for (stco, chunk) in stcos.iter().zip(chunks) {
            let offset = read_be(&moved, stco + 8) as usize;
            assert_eq!(&moved[offset..offset + chunk.len()], chunk);
        }
        // A second pass changes nothing.
        assert_eq!(mp4_index_first(&moved).unwrap(), moved);
    }

    fn read_be(bytes: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn every_movie_text_is_in_the_language_database() {
        let mut texts = vec![PADDED_NOTE];
        texts.extend(MovieFormat::ALL.iter().map(|format| format.name()));
        texts.extend(MovieQuality::ALL.iter().map(|quality| quality.name()));
        for error in [
            MovieError::NoEncoder,
            MovieError::NoSoundTrack,
            MovieError::WrongSize,
            MovieError::BadSize,
            MovieError::BadRate,
            MovieError::BadSound,
            MovieError::NoPixels,
            MovieError::NoFrames,
            MovieError::AviFull,
            MovieError::SoundAhead,
            MovieError::Encoder(String::new()),
        ] {
            texts.push(error.text());
        }
        for text in texts {
            assert!(sue_lang::has_english("io", text), "{text}");
        }
    }
}
