//! MP4 through the `ffmpeg` program a person has installed, on the
//! systems without an encoder Sue can call (Linux, macOS, FreeBSD).
//!
//! The pictures go to the program through a pipe, in the same NV12 Windows'
//! encoder gets. The sound waits in a file and is joined to the finished
//! pictures by a second, short run, since a pipe carries one stream. Both
//! work in a folder of their own that goes with the movie, however it
//! ends, and the caller gets whole bytes: no part of a movie ever stands
//! under its final name.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, PoisonError};

use sue_core::{PixelFormat, RasterTile2D};
use sue_io::{MovieError, MovieFormat, MovieQuality, MovieSettings, MovieSink};

use super::to_pcm16;

/// The folders of the usual installers. A program started from a desktop
/// may not see the `PATH` of a terminal.
const FOLDERS: [&str; 7] = [
    "/usr/bin",
    "/usr/local/bin",
    "/opt/homebrew/bin",
    "/opt/local/bin",
    "/home/linuxbrew/.linuxbrew/bin",
    "/run/current-system/sw/bin",
    "/snap/bin",
];

/// The H.264 encoders used, the best first. Distributions that leave out
/// the first have the second, and macOS has the last.
const CODECS: [&str; 3] = ["libx264", "libopenh264", "h264_videotoolbox"];

/// What is told when the program was stopped from outside (`io.ftl`).
const STOPPED: &str = "ffmpeg stopped before the movie was done.";

/// An installed ffmpeg that writes H.264.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Encoder {
    program: PathBuf,
    codec: &'static str,
    /// It writes AAC, so a movie can have sound.
    pub(super) sound: bool,
}

impl Encoder {
    /// The one on this computer. One that was found is remembered; while
    /// there is none every call looks again, so a new installation counts
    /// at once.
    pub(super) fn find() -> Option<Self> {
        static FOUND: Mutex<Option<Encoder>> = Mutex::new(None);
        let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
        if found.as_ref().is_none_or(|known| !known.program.is_file()) {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let folders = std::env::split_paths(&path).chain(FOLDERS.map(PathBuf::from));
            *found = programs(folders).find_map(|program| Self::ask(&program));
        }
        found.clone()
    }

    /// Asks `program` what it can write.
    fn ask(program: &Path) -> Option<Self> {
        let answer = Command::new(program)
            .args(["-hide_banner", "-v", "error", "-encoders"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        Self::of(program, &String::from_utf8_lossy(&answer.stdout))
    }

    /// Reads ffmpeg's list, a line for each: `V....D libx264  words`.
    fn of(program: &Path, list: &str) -> Option<Self> {
        let has = |name| {
            list.lines()
                .any(|line| line.split_whitespace().nth(1) == Some(name))
        };
        Some(Self {
            program: program.to_owned(),
            codec: CODECS.into_iter().find(|codec| has(codec))?,
            sound: has("aac"),
        })
    }

    /// How much the pictures are squeezed.
    fn quality(&self, settings: &MovieSettings, size: (u32, u32)) -> Vec<String> {
        let bits = |rate: u64| vec!["-b:v".to_owned(), rate.to_string()];
        if let Some(rate) = settings.bitrate {
            return bits(rate.into());
        }
        // The x264 factor, and for the encoders without one the bits for
        // a thousand pixels.
        let (factor, thousand) = match settings.quality {
            MovieQuality::Small => (26, 80),
            MovieQuality::Normal => (20, 180),
            MovieQuality::High => (14, 400),
        };
        if self.codec == "libx264" {
            return ["-crf", &factor.to_string()].map(str::to_owned).to_vec();
        }
        let pixels = f64::from(size.0) * f64::from(size.1) * settings.fps();
        bits((pixels * f64::from(thousand) / 1000.0).max(500_000.0) as u64)
    }
}

/// The ffmpeg programs in `folders`. A folder without a full path is
/// skipped: nothing out of the folder Sue happens to run in is started.
fn programs(folders: impl Iterator<Item = PathBuf>) -> impl Iterator<Item = PathBuf> {
    folders
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX)))
        .filter(|program| program.is_file())
}

/// A movie being written.
pub(super) struct Sink {
    encoder: Encoder,
    settings: MovieSettings,
    size: (u32, u32),
    frames: u64,
    /// The NV12 picture being converted, kept between frames.
    nv12: Vec<u8>,
    sound: Option<BufWriter<File>>,
    folder: PathBuf,
    child: Option<Child>,
    pipe: Option<ChildStdin>,
}

impl Sink {
    pub(super) fn begin(encoder: Encoder, settings: MovieSettings) -> Result<Self, MovieError> {
        settings.check(MovieFormat::Mp4H264)?;
        if settings.sound.is_some() && !encoder.sound {
            return Err(MovieError::NoSoundTrack);
        }
        let folder = std::env::temp_dir().join(format!("sue-movie-{}", sue_core::EntityId::new()));
        std::fs::create_dir_all(&folder).map_err(failed)?;
        // From here on dropping it takes the folder away.
        let mut sink = Self {
            size: settings.encoded_size(MovieFormat::Mp4H264),
            encoder,
            settings,
            frames: 0,
            nv12: Vec::new(),
            sound: None,
            folder,
            child: None,
            pipe: None,
        };
        if settings.sound.is_some() {
            let file = File::create(sink.folder.join("sound")).map_err(failed)?;
            sink.sound = Some(BufWriter::new(file));
        }
        let (width, height) = sink.size;
        let rate = format!("{}/{}", settings.rate.0, settings.rate.1);
        // A key frame every two seconds and no B frames, as on Windows.
        let keys = (settings.fps() * 2.0).round().clamp(1.0, 600.0);
        let mut args = words("-f rawvideo -pix_fmt nv12 -color_range tv -video_size");
        args.extend([format!("{width}x{height}"), "-framerate".into(), rate]);
        // The tags are set on the pictures: ffmpeg takes them from there
        // and ignores options that say otherwise.
        args.extend(words(
            "-i pipe:0 -an -vf \
             setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709 -c:v",
        ));
        args.push(sink.encoder.codec.to_owned());
        args.extend(sink.encoder.quality(&settings, sink.size));
        args.extend(words("-pix_fmt yuv420p -profile:v high -bf 0 -g"));
        args.push(keys.to_string());
        args.extend(words("-movflags +faststart -f mp4"));
        let mut child = sink.start(&args, "pictures", Stdio::piped())?;
        sink.pipe = child.stdin.take();
        sink.child = Some(child);
        Ok(sink)
    }

    /// Starts ffmpeg on `args`, writing the file `name`.
    fn start(&self, args: &[String], name: &str, stdin: Stdio) -> Result<Child, MovieError> {
        let said = File::create(self.folder.join("said")).map_err(failed)?;
        Command::new(&self.encoder.program)
            .args(["-hide_banner", "-v", "error", "-y"])
            .args(args)
            .arg(self.folder.join(name))
            .stdin(stdin)
            .stdout(Stdio::null())
            .stderr(said)
            .spawn()
            .map_err(failed)
    }

    /// Waits for `child` and answers with its own last words when it did
    /// not end well.
    fn end(&self, mut child: Child) -> Result<(), MovieError> {
        if child.wait().map_err(failed)?.success() {
            return Ok(());
        }
        let said = std::fs::read(self.folder.join("said")).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let last = said.lines().map(str::trim).rfind(|line| !line.is_empty());
        Err(MovieError::Encoder(match last {
            Some(last) => format!("ffmpeg: {last}"),
            None => STOPPED.to_owned(),
        }))
    }

    fn write(&mut self) -> Result<(), MovieError> {
        let sent = match &mut self.pipe {
            Some(pipe) => pipe.write_all(&self.nv12),
            None => return Err(MovieError::NoEncoder),
        };
        let Err(error) = sent else {
            return Ok(());
        };
        // The pipe breaks when the program is gone, and it knows why.
        self.pipe = None;
        match self.child.take() {
            Some(child) => self.end(child).and(Err(failed(error))),
            None => Err(failed(error)),
        }
    }
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn failed(error: std::io::Error) -> MovieError {
    MovieError::Encoder(error.to_string())
}

impl MovieSink for Sink {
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
        sue_io::rgba_to_nv12_into(
            frame.bytes().ok_or(MovieError::NoPixels)?,
            frame.width(),
            frame.height(),
            self.size.0,
            self.size.1,
            &mut self.nv12,
        )?;
        self.write()?;
        self.frames += 1;
        Ok(())
    }

    fn push_sound(&mut self, samples: &[f32]) -> Result<(), MovieError> {
        let (Some(sound), Some(out)) = (self.settings.sound, &mut self.sound) else {
            return Err(MovieError::NoSoundTrack);
        };
        if !samples.len().is_multiple_of(usize::from(sound.channels)) {
            return Err(MovieError::BadSound);
        }
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|sample| to_pcm16(*sample).to_le_bytes())
            .collect();
        out.write_all(&bytes).map_err(failed)
    }

    fn frames(&self) -> usize {
        self.frames as usize
    }

    fn finish(mut self: Box<Self>) -> Result<Vec<u8>, MovieError> {
        if self.frames == 0 {
            return Err(MovieError::NoFrames);
        }
        // The end of the pipe is the end of the movie.
        self.pipe = None;
        if let Some(child) = self.child.take() {
            self.end(child)?;
        }
        let mut name = "pictures";
        if let (Some(sound), Some(out)) = (self.settings.sound, self.sound.take()) {
            // The frames make the length: more sound is cut and what is
            // missing is silent.
            let frames = self.settings.sound_frames(self.frames());
            let file = out
                .into_inner()
                .map_err(|error| failed(error.into_error()))?;
            file.set_len(frames * u64::from(sound.channels) * 2)
                .map_err(failed)?;
            drop(file);
            let place = |name| self.folder.join(name).to_string_lossy().into_owned();
            let mut args = vec!["-i".to_owned(), place(name)];
            args.extend(words("-f s16le -ar"));
            args.extend([sound.rate.to_string(), "-ac".into()]);
            args.extend([sound.channels.to_string(), "-i".into(), place("sound")]);
            args.extend(words(
                "-map 0:v -map 1:a -c:v copy -c:a aac -b:a 192k -movflags +faststart -f mp4",
            ));
            name = "movie";
            self.end(self.start(&args, name, Stdio::null())?)?;
        }
        std::fs::read(self.folder.join(name)).map_err(failed)
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        self.pipe = None;
        self.sound = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[cfg(test)]
mod tests;
