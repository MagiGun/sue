//! Movies through the system's own encoders. `sue-io` holds the neutral
//! part (formats, settings, NV12 and the [`MovieSink`] trait); this module
//! says which formats this system can write and opens a sink for one.
//!
//! - Windows: "MP4 (H.264)" through Media Foundation (the audited
//!   `sue-windows` crate), H.264 High and AAC-LC, encoded by Windows
//!   itself; where Windows has no encoder (Windows N without the Media
//!   Feature Pack) only the AVI is offered.
//! - Everywhere: "AVI (Motion JPEG)" and the two kinds of ProRes in MOV,
//!   Sue's own writers with PCM sound.
//! - Linux, macOS and FreeBSD: "MP4 (H.264)" through an installed
//!   `ffmpeg` program ([`ffmpeg`]); without one MP4 is not offered.
//! - The browser: "MP4 (H.264)" with the browser's own encoders, which
//!   answer between frames of the page. So [`Mp4`] is for a future that
//!   [`run`] keeps going.
//! - Android and iOS have no MP4 route yet.

#[cfg(not(target_arch = "wasm32"))]
use sue_core::RasterTile2D;
use sue_io::{MjpegAvi, MovieError, MovieFormat, MovieSettings, MovieSink, ProResMov};

// Tests run it on Windows too.
#[cfg(any(
    test,
    not(any(
        target_os = "windows",
        target_os = "android",
        target_os = "ios",
        target_arch = "wasm32"
    ))
))]
mod ffmpeg;

#[cfg(target_arch = "wasm32")]
pub use crate::web::movie::{Mp4, run};

/// Whether an MP4 is only made between frames of the page: through [`run`],
/// not [`now`] or [`open`].
pub const MP4_BETWEEN_FRAMES: bool = cfg!(target_arch = "wasm32");

/// An MP4 being made by a future. The encoders of a desktop answer at
/// once.
#[cfg(not(target_arch = "wasm32"))]
pub struct Mp4(Box<dyn MovieSink>);

#[cfg(not(target_arch = "wasm32"))]
#[expect(clippy::unused_async, reason = "a browser's has to wait")]
impl Mp4 {
    /// Begins a movie.
    ///
    /// # Errors
    /// As [`open`].
    pub async fn begin(settings: MovieSettings) -> Result<Self, MovieError> {
        open(MovieFormat::Mp4H264, settings).map(Self)
    }

    /// Adds the next frame with the sound under it.
    ///
    /// # Errors
    /// A frame of another size or kind, or a failing encoder.
    pub async fn add(&mut self, frame: &RasterTile2D, sound: &[f32]) -> Result<(), MovieError> {
        if !sound.is_empty() {
            self.0.push_sound(sound)?;
        }
        self.0.push_frame(frame)
    }

    /// The whole file.
    ///
    /// # Errors
    /// A failing encoder.
    pub async fn finish(self) -> Result<Vec<u8>, MovieError> {
        self.0.finish()
    }
}

/// Runs `future`, which waits for nothing but an [`Mp4`].
#[cfg(not(target_arch = "wasm32"))]
pub fn run(future: impl Future<Output = ()> + 'static) {
    now(future);
}

/// What `future` gives when it waits for nothing but an [`Mp4`]. None in a
/// browser, whose encoders cannot answer at once.
pub fn now<T>(future: impl Future<Output = T>) -> Option<T> {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut context) {
        std::task::Poll::Ready(made) => Some(made),
        std::task::Poll::Pending => None,
    }
}

/// Whether MP4 comes with an installed `ffmpeg` program here.
pub const MP4_NEEDS_FFMPEG: bool = cfg!(not(any(
    target_os = "windows",
    target_os = "android",
    target_os = "ios",
    target_arch = "wasm32"
)));

/// Whether this system can write "MP4 (H.264)" now.
#[must_use]
pub fn mp4_available() -> bool {
    system::video()
}

/// Whether an MP4 can carry sound here (an AAC encoder is present).
#[must_use]
pub fn mp4_sound_available() -> bool {
    system::sound()
}

/// The movie formats this system writes, in the order a dialog offers
/// them: MP4 first where there is an encoder, then what Sue writes itself.
#[must_use]
pub fn formats() -> Vec<MovieFormat> {
    MovieFormat::ALL
        .into_iter()
        .filter(|format| *format != MovieFormat::Mp4H264 || mp4_available())
        .collect()
}

/// Acts, on this thread, as a system without an MP4 encoder (`true`) or
/// as it is (`false`), so tests can try the fallback on a machine that has
/// one.
pub fn pretend_no_mp4_encoder(pretend: bool) {
    system::pretend_none(pretend);
}

/// The encoders of Windows.
#[cfg(target_os = "windows")]
mod system {
    use super::{MovieError, MovieSettings, MovieSink, windows_mp4};
    pub(super) use sue_windows::media::{
        h264_encoder_present as video, pretend_no_encoder as pretend_none,
    };

    pub(super) fn sound() -> bool {
        video() && sue_windows::media::aac_encoder_present()
    }

    pub(super) fn open(settings: MovieSettings) -> Result<Box<dyn MovieSink>, MovieError> {
        Ok(Box::new(windows_mp4::Mp4Sink::begin(settings)?))
    }
}

/// An installed ffmpeg.
#[cfg(not(any(
    target_os = "windows",
    target_os = "android",
    target_os = "ios",
    target_arch = "wasm32"
)))]
mod system {
    use super::{MovieError, MovieSettings, MovieSink, ffmpeg};

    thread_local! {
        static NONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub(super) fn pretend_none(pretend: bool) {
        NONE.set(pretend);
    }

    fn encoder() -> Option<ffmpeg::Encoder> {
        if NONE.get() {
            None
        } else {
            ffmpeg::Encoder::find()
        }
    }

    pub(super) fn video() -> bool {
        encoder().is_some()
    }

    pub(super) fn sound() -> bool {
        encoder().is_some_and(|encoder| encoder.sound)
    }

    pub(super) fn open(settings: MovieSettings) -> Result<Box<dyn MovieSink>, MovieError> {
        let encoder = encoder().ok_or(MovieError::NoEncoder)?;
        Ok(Box::new(ffmpeg::Sink::begin(encoder, settings)?))
    }
}

/// Phones have none, and those of a browser are reached by [`Mp4`] only.
#[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))]
mod system {
    use super::{MovieError, MovieSettings, MovieSink};
    #[cfg(target_arch = "wasm32")]
    pub(super) use crate::web::movie::{sound, video};

    pub(super) fn pretend_none(_pretend: bool) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn video() -> bool {
        false
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn sound() -> bool {
        false
    }

    pub(super) fn open(_settings: MovieSettings) -> Result<Box<dyn MovieSink>, MovieError> {
        Err(MovieError::NoEncoder)
    }
}

/// Begins a movie in `format`. The sink stays on the thread that opened
/// it.
///
/// # Errors
/// [`MovieError::NoEncoder`] where this system cannot write the format;
/// settings the format refuses ([`MovieSettings::check`]); a system
/// encoder that will not start.
pub fn open(
    format: MovieFormat,
    settings: MovieSettings,
) -> Result<Box<dyn MovieSink>, MovieError> {
    settings.check(format)?;
    match format.prores() {
        Some(profile) => Ok(Box::new(ProResMov::sink(profile, settings)?)),
        None if format == MovieFormat::Mp4H264 => system::open(settings),
        None => Ok(Box::new(MjpegAvi::sink(settings)?)),
    }
}

/// A float sample in -1 to 1 as a 16-bit one, clamped and rounded.
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
fn to_pcm16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16
}

#[cfg(target_os = "windows")]
mod windows_mp4 {
    use super::{MovieError, MovieFormat, MovieSettings, MovieSink, RasterTile2D, to_pcm16};
    use sue_core::PixelFormat;
    use sue_io::TICKS_PER_SECOND;
    use sue_windows::media::{AudioSpec, MediaError, Mp4Writer, VideoSpec};

    fn movie_error(error: MediaError) -> MovieError {
        match error {
            MediaError::NoEncoder => MovieError::NoEncoder,
            other => MovieError::Encoder(other.to_string()),
        }
    }

    /// The most sound frames handed over in one sample (a tenth of a
    /// second at 48000).
    const SOUND_PIECE: u64 = 4_800;

    /// An MP4 through Media Foundation.
    pub(super) struct Mp4Sink {
        writer: Mp4Writer,
        settings: MovieSettings,
        size: (u32, u32),
        frames: u64,
        /// The NV12 picture being converted, kept between frames.
        nv12: Vec<u8>,
        /// Sound pushed but not yet handed over, interleaved.
        sound: Vec<f32>,
        /// Sound frames handed over so far.
        sound_written: u64,
    }

    impl Mp4Sink {
        pub(super) fn begin(settings: MovieSettings) -> Result<Self, MovieError> {
            let size = settings.encoded_size(MovieFormat::Mp4H264);
            // A key frame every two seconds.
            let key_interval = (settings.fps() * 2.0).round().clamp(1.0, 600.0) as u32;
            let video = VideoSpec {
                width: size.0,
                height: size.1,
                rate: settings.rate,
                quality: settings.quality.h264_quality(),
                key_interval,
                bitrate: settings.bitrate,
            };
            let audio = settings.sound.map(|sound| AudioSpec {
                rate: sound.rate,
                channels: sound.channels,
            });
            let writer = Mp4Writer::new(video, audio).map_err(movie_error)?;
            Ok(Self {
                writer,
                settings,
                size,
                frames: 0,
                nv12: Vec::new(),
                sound: Vec::new(),
                sound_written: 0,
            })
        }

        /// Send complete sound frames through the current picture boundary.
        fn flush_sound(&mut self) -> Result<(), MovieError> {
            let Some(sound) = self.settings.sound else {
                return Ok(());
            };
            let (rate, channels) = (u64::from(sound.rate), usize::from(sound.channels));
            // Converting through whole 100 ns ticks can lose a sample.
            let due = self.settings.sound_frames(self.frames());
            while self.sound_written < due && !self.sound.is_empty() {
                let pending = (self.sound.len() / channels) as u64;
                let take = (due - self.sound_written).min(pending).min(SOUND_PIECE);
                if take == 0 {
                    break;
                }
                let samples = take as usize * channels;
                let pcm: Vec<i16> = self.sound.drain(..samples).map(to_pcm16).collect();
                let time = self.sound_written * TICKS_PER_SECOND / rate;
                let end = (self.sound_written + take) * TICKS_PER_SECOND / rate;
                self.writer
                    .write_audio(&pcm, time as i64, (end - time) as i64)
                    .map_err(movie_error)?;
                self.sound_written += take;
            }
            Ok(())
        }
    }

    impl MovieSink for Mp4Sink {
        fn format(&self) -> MovieFormat {
            MovieFormat::Mp4H264
        }

        fn settings(&self) -> &MovieSettings {
            &self.settings
        }

        fn push_frame(&mut self, frame: &RasterTile2D) -> Result<(), MovieError> {
            if (frame.width(), frame.height()) != (self.settings.width, self.settings.height) {
                return Err(MovieError::WrongSize);
            }
            if frame.format() != PixelFormat::Rgba8 {
                return Err(MovieError::NoPixels);
            }
            let rgba = frame.bytes().ok_or(MovieError::NoPixels)?;
            sue_io::rgba_to_nv12_into(
                rgba,
                frame.width(),
                frame.height(),
                self.size.0,
                self.size.1,
                &mut self.nv12,
            )?;
            let time = self.settings.frame_time(self.frames);
            let end = self.settings.frame_time(self.frames + 1);
            self.writer
                .write_video(&self.nv12, time as i64, (end - time) as i64)
                .map_err(movie_error)?;
            self.frames += 1;
            self.flush_sound()
        }

        fn push_sound(&mut self, samples: &[f32]) -> Result<(), MovieError> {
            let Some(sound) = self.settings.sound else {
                return Err(MovieError::NoSoundTrack);
            };
            if !samples.len().is_multiple_of(usize::from(sound.channels)) {
                return Err(MovieError::BadSound);
            }
            self.sound.extend_from_slice(samples);
            self.flush_sound()
        }

        fn frames(&self) -> usize {
            self.frames as usize
        }

        fn finish(mut self: Box<Self>) -> Result<Vec<u8>, MovieError> {
            if self.frames == 0 {
                return Err(MovieError::NoFrames);
            }
            // The frames make the movie's length: sound past it is cut.
            self.flush_sound()?;
            let frames = self.frames();
            let bytes = self.writer.finish().map_err(movie_error)?;
            self.settings.finish_mp4(bytes, frames, self.sound_written)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::PixelFormat;
    use sue_io::MovieSound;

    fn frame(width: u32, height: u32, rgba: [u8; 4]) -> RasterTile2D {
        RasterTile2D::from_bytes(
            width,
            height,
            PixelFormat::Rgba8,
            rgba.repeat((width * height) as usize),
        )
        .unwrap()
    }

    #[test]
    fn to_pcm16_clamps_and_rounds() {
        assert_eq!(to_pcm16(0.0), 0);
        assert_eq!(to_pcm16(1.0), 32_767);
        assert_eq!(to_pcm16(-1.0), -32_767);
        assert_eq!(to_pcm16(4.0), 32_767);
        assert_eq!(to_pcm16(0.5), 16_384);
    }

    #[test]
    fn what_sue_writes_itself_is_always_offered() {
        pretend_no_mp4_encoder(true);
        assert_eq!(formats(), MovieFormat::ALL[1..]);
        assert!(!mp4_available());
        let refused = open(MovieFormat::Mp4H264, MovieSettings::new(64, 48, 24)).err();
        pretend_no_mp4_encoder(false);
        assert_eq!(refused, Some(MovieError::NoEncoder), "a clean refusal");
        // The fallback writes.
        let mut avi = open(MovieFormat::MjpegAvi, MovieSettings::new(8, 8, 12)).unwrap();
        avi.push_frame(&frame(8, 8, [0, 0, 0, 255])).unwrap();
        assert!(avi.finish().unwrap().starts_with(b"RIFF"));
        let mut mov = open(MovieFormat::ProRes4444, MovieSettings::new(8, 8, 12)).unwrap();
        assert_eq!(mov.format(), MovieFormat::ProRes4444);
        mov.push_frame(&frame(8, 8, [0, 0, 0, 0])).unwrap();
        assert_eq!(&mov.finish().unwrap()[4..12], b"ftypqt  ");
    }

    #[test]
    fn stereo_avi_streaming_error_or_interruption_preserves_the_previous_movie() {
        let folder = std::env::temp_dir().join(format!("sue-avi-{}", sue_core::EntityId::new()));
        let path = folder.join("existing.avi");
        crate::write_atomic(&path, b"earlier export").unwrap();
        let mut settings = MovieSettings::new(8, 8, 12);
        settings.sound = Some(MovieSound {
            rate: 48_000,
            channels: 2,
        });
        for cancel in [true, false] {
            let result = crate::fs::write_atomic_seekable(&path, |out| {
                let error = std::io::Error::other;
                let mut movie = MjpegAvi::stream(settings, out).map_err(error)?;
                movie.write_sound(&[0.5; 8]).map_err(error)?;
                movie
                    .write_frame(&frame(8, 8, [0, 0, 0, 255]))
                    .map_err(error)?;
                if !cancel {
                    movie.write_frame(&frame(9, 8, [255; 4])).map_err(error)?;
                }
                movie.finish_stream().map_err(error)?;
                Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "cancelled",
                ))
            });
            let error = result.unwrap_err();
            if cancel {
                assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
            } else {
                assert_eq!(error.to_string(), MovieError::WrongSize.to_string());
            }
            assert_eq!(std::fs::read(&path).unwrap(), b"earlier export");
            assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&folder).unwrap();
    }

    #[cfg(target_os = "windows")]
    mod on_windows {
        use super::*;
        use sue_io::{MovieQuality, rgba_to_nv12};
        use sue_windows::media::read_mp4;

        /// A short known animation: a black square moving right over
        /// white, 65 by 49 (odd, so padded to 66 by 50), 12 frames at 12
        /// a second, with a second of sound.
        fn animation() -> Vec<RasterTile2D> {
            (0..12)
                .map(|step| {
                    let mut pixels = [255_u8; 65 * 49 * 4].to_vec();
                    for y in 16..32 {
                        for x in step * 4..step * 4 + 16 {
                            let at = (y * 65 + x) * 4;
                            pixels[at..at + 3].copy_from_slice(&[0, 0, 0]);
                        }
                    }
                    RasterTile2D::from_bytes(65, 49, PixelFormat::Rgba8, pixels).unwrap()
                })
                .collect()
        }

        #[test]
        fn fractional_movies_start_at_zero_and_keep_presentation_times() {
            if !mp4_available() {
                return;
            }
            for (n, d) in [
                (24000, 1001),
                (30000, 1001),
                (60000, 1001),
                (2997, 100),
                (121, 5),
            ] {
                let mut settings = MovieSettings::new(65, 49, n);
                settings.rate.1 = d;
                let mut sink = open(MovieFormat::Mp4H264, settings).unwrap();
                for frame in animation() {
                    sink.push_frame(&frame).unwrap();
                }
                let data = sink.finish().unwrap();
                let read = read_mp4(&data, 0).unwrap();
                assert_eq!(read.frames, 12);
                assert_eq!(read.times.len(), 12);
                for (i, time) in read.times.iter().enumerate() {
                    let target = settings.frame_time(i as u64) as i64;
                    assert!(
                        time.abs_diff(target) <= 3,
                        "{n}/{d} frame {i} at {time}, expected {target}"
                    );
                }
            }
        }

        #[test]
        fn mp4_is_offered_first_here() {
            // The development machine runs Windows 11 Home, with encoders.
            assert!(mp4_available() && mp4_sound_available());
            assert_eq!(formats(), MovieFormat::ALL);
        }

        #[test]
        fn a_short_animation_encodes_and_reads_back() {
            let mut settings = MovieSettings::new(65, 49, 12);
            settings.quality = MovieQuality::High;
            settings.sound = Some(MovieSound {
                rate: 48_000,
                channels: 2,
            });
            // Below the size floor and odd sizes are refused or padded.
            assert_eq!(
                open(MovieFormat::Mp4H264, MovieSettings::new(30, 30, 12)).err(),
                Some(MovieError::BadSize)
            );
            let frames = animation();
            let mut sink = open(MovieFormat::Mp4H264, settings).unwrap();
            assert_eq!(sink.format(), MovieFormat::Mp4H264);
            assert_eq!(
                sink.push_frame(&frame(8, 8, [0, 0, 0, 255])),
                Err(MovieError::WrongSize)
            );
            // Sound first, the whole second (and a half more, to be cut).
            let tone: Vec<f32> = (0..72_000)
                .flat_map(|at| {
                    let value = (at as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
                    [value, value]
                })
                .collect();
            sink.push_sound(&tone).unwrap();
            assert_eq!(sink.push_sound(&[0.0]), Err(MovieError::BadSound));
            for frame in &frames {
                sink.push_frame(frame).unwrap();
            }
            assert_eq!(sink.frames(), 12);
            let bytes = sink.finish().unwrap();
            // ftyp, then the index before the data.
            let at = |tag: &[u8]| bytes.windows(4).position(|window| window == tag);
            assert_eq!(at(b"ftyp"), Some(4));
            assert!(at(b"moov").unwrap() < at(b"mdat").unwrap(), "index first");
            let read = read_mp4(&bytes, 12).unwrap();
            assert_eq!(read.frames, 12, "every frame is there");
            // Windows' decoder shows each picture when it was pushed: the
            // first at zero, with the sound, not one frame late (the edit
            // list over the encoder's B frames).
            let pushed: Vec<i64> = (0..12).map(|at| settings.frame_time(at) as i64).collect();
            for (shown, pushed) in read.times.iter().zip(&pushed) {
                assert!((shown - pushed).abs() <= 1, "{:?}", read.times);
            }
            assert_eq!((read.width, read.height), (66, 50), "padded to even");
            assert_eq!(read.profile, 100, "High profile");
            assert_eq!(read.sound, Some((48_000, 2)));
            assert!(
                (46_000..=51_000).contains(&read.sound_frames),
                "a second of sound, the rest cut: {}",
                read.sound_frames
            );
            // Each decoded frame matches its source within a small error.
            for (index, (decoded, source)) in read.pictures.iter().zip(&frames).enumerate() {
                let want = rgba_to_nv12(source).unwrap();
                assert_eq!(decoded.len(), want.bytes.len());
                let luma = 66 * 50;
                let error = decoded[..luma]
                    .iter()
                    .zip(&want.bytes[..luma])
                    .map(|(a, b)| f64::from(a.abs_diff(*b)))
                    .sum::<f64>()
                    / luma as f64;
                assert!(error < 4.0, "frame {index}: mean luma error {error:.2}");
            }
        }

        #[test]
        fn mp4_with_short_mono_sound_keeps_the_picture_clock() {
            if !mp4_sound_available() {
                return;
            }
            let mut settings = MovieSettings::new(64, 64, 60000);
            settings.rate.1 = 1001;
            settings.sound = Some(MovieSound {
                rate: 44_100,
                channels: 1,
            });
            for (count, samples) in [(1, 317), (61, 1357)] {
                let mut sink = open(MovieFormat::Mp4H264, settings).unwrap();
                let mut click = vec![0.; samples];
                click[52..88].fill(0.5);
                sink.push_sound(&click).unwrap();
                let image = frame(64, 64, [200, 30, 30, 255]);
                for _ in 0..count {
                    sink.push_frame(&image).unwrap();
                }
                let data = sink.finish().unwrap();
                let movie = read_mp4(&data, 0).unwrap();
                assert_eq!(movie.frames, count);
                assert_eq!(movie.sound, Some((44_100, 1)));
                assert_eq!(movie.times.first(), Some(&0));
                assert_eq!(movie.times.len(), count);
                let last = settings.frame_time(count as u64 - 1);
                assert!(movie.times[count - 1].abs_diff(last as i64) <= 3);
            }
        }

        #[test]
        fn a_silent_movie_has_no_sound_track() {
            let mut sink = open(MovieFormat::Mp4H264, MovieSettings::new(64, 64, 24)).unwrap();
            assert_eq!(sink.push_sound(&[0.0, 0.0]), Err(MovieError::NoSoundTrack));
            for _ in 0..3 {
                sink.push_frame(&frame(64, 64, [200, 30, 30, 255])).unwrap();
            }
            let read = read_mp4(&sink.finish().unwrap(), 0).unwrap();
            assert_eq!((read.frames, read.sound), (3, None));
            assert_eq!(read.times.first(), Some(&0), "starts at zero");
            let empty = open(MovieFormat::Mp4H264, MovieSettings::new(64, 64, 24)).unwrap();
            assert_eq!(empty.finish(), Err(MovieError::NoFrames));
        }

        /// A 1280 by 720 clip of `frames` frames: "flat" is flat colour
        /// shapes and black lines moving over paper, as cel animation
        /// is; "painted" is soft gradients with fine grain, as a painted
        /// picture is.
        fn clip(painted: bool, frames: u32) -> Vec<RasterTile2D> {
            let (width, height) = (1280_u32, 720_u32);
            (0..frames)
                .map(|step| {
                    let mut pixels = vec![0_u8; (width * height * 4) as usize];
                    for y in 0..height {
                        for x in 0..width {
                            let at = ((y * width + x) * 4) as usize;
                            let (cx, cy) = (200.0 + step as f32 * 12.0, 360.0);
                            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                            let inside = dx * dx + dy * dy < 150.0 * 150.0;
                            let edge = (dx * dx + dy * dy).sqrt();
                            let rgb = if painted {
                                // A pseudo random grain, the same each run.
                                let grain =
                                    ((x * 7919 + y * 104_729 + step * 31) % 23) as f32 - 11.0;
                                let r = 120.0 + 100.0 * (x as f32 / 1280.0) + grain;
                                let g = 80.0 + 120.0 * (y as f32 / 720.0) + grain;
                                let b = if inside { 220.0 - edge * 0.5 } else { 140.0 } + grain;
                                [r, g, b].map(|value| value.clamp(0.0, 255.0) as u8)
                            } else if (edge - 150.0).abs() < 3.0 || (x + step * 6) % 160 < 3 {
                                [20, 20, 20]
                            } else if inside {
                                [230, 120, 60]
                            } else {
                                [250, 248, 240]
                            };
                            pixels[at..at + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        }
                    }
                    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).unwrap()
                })
                .collect()
        }

        /// Measures the three qualities on both clips and writes the
        /// movies to `SUE_MOVIE_OUT` when it is set:
        /// `cargo test -p sue-platform --lib measure_movie_qualities -- --ignored --nocapture`.
        #[test]
        #[ignore = "a measurement, it prints a table"]
        fn measure_movie_qualities() {
            let out = std::env::var_os("SUE_MOVIE_OUT").map(std::path::PathBuf::from);
            println!("| clip | quality | KiB | luma PSNR dB | worst frame dB |");
            println!("| --- | --- | --- | --- | --- |");
            for painted in [false, true] {
                let frames = clip(painted, 48);
                let name = if painted { "painted" } else { "flat" };
                for quality in MovieQuality::ALL {
                    let mut settings = MovieSettings::new(1280, 720, 24);
                    settings.quality = quality;
                    settings.sound = Some(MovieSound {
                        rate: 48_000,
                        channels: 2,
                    });
                    let mut sink = open(MovieFormat::Mp4H264, settings).unwrap();
                    let tone: Vec<f32> = (0..96_000)
                        .flat_map(|at| {
                            let value =
                                (at as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.3;
                            [value, value]
                        })
                        .collect();
                    sink.push_sound(&tone).unwrap();
                    for frame in &frames {
                        sink.push_frame(frame).unwrap();
                    }
                    let bytes = sink.finish().unwrap();
                    let read = read_mp4(&bytes, frames.len()).unwrap();
                    assert_eq!(read.frames, frames.len());
                    let luma = 1280 * 720;
                    let mut total = 0.0;
                    let mut worst = f64::MAX;
                    for (decoded, source) in read.pictures.iter().zip(&frames) {
                        let want = rgba_to_nv12(source).unwrap();
                        let mse = decoded[..luma]
                            .iter()
                            .zip(&want.bytes[..luma])
                            .map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2))
                            .sum::<f64>()
                            / luma as f64;
                        let psnr = 10.0 * (255.0 * 255.0 / mse.max(1e-9)).log10();
                        total += psnr;
                        worst = worst.min(psnr);
                    }
                    println!(
                        "| {name} | {} | {} | {:.1} | {:.1} |",
                        quality.id(),
                        bytes.len() / 1024,
                        total / frames.len() as f64,
                        worst
                    );
                    if let Some(dir) = &out {
                        std::fs::create_dir_all(dir).unwrap();
                        std::fs::write(dir.join(format!("{name}-{}.mp4", quality.id())), &bytes)
                            .unwrap();
                        if quality == MovieQuality::Normal {
                            let png = sue_io::encode_png(&frames[24]).unwrap();
                            std::fs::write(dir.join(format!("{name}-source-24.png")), png).unwrap();
                        }
                    }
                }
            }
        }
    }
}
