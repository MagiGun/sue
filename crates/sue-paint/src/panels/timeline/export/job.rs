//! An export of the animation as its dialog left it: everything but the
//! picture. It is made at once, or waits in the render queue beside a
//! copy of the picture ([`crate::studio::queue`]), where [`Store`] keeps
//! its finished frames.

use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use sue_core::codec::crc32;
use sue_core::{Arena, EntityId, Rate};
use sue_io::{AnimationFormat, MovieFormat, MovieQuality, MovieSettings, MovieSound};

use super::files::Pictures;
use super::{Frames, SheetForm, Size, sheet, write_animated, write_movie_output};
use crate::anim;
use crate::panels::timeline::forms::{SequenceForm, valid_component};
use crate::studio::exports::{Done, Steps, What, cannot};

#[cfg(test)]
mod tests;

/// An export and the file it goes to.
#[derive(Clone, Debug)]
pub(crate) struct Export {
    /// The file picked in Save As. A sequence takes its names from it.
    pub target: PathBuf,
    pub picture: EntityId,
    /// The timeline's frames that go out (from 0).
    pub frames: std::ops::Range<u32>,
    /// Seen through the 2D camera folders.
    pub camera: bool,
    pub kind: Kind,
    /// The pictures whose timelines follow in the same movie, and which
    /// of their frames.
    pub after: Vec<(EntityId, std::ops::Range<u32>)>,
}

/// What is made, with its settings.
#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Movie(MovieFormat, MovieSettings),
    /// One animated picture, and its size unless it is the picture's own.
    Animation(AnimationFormat, Option<Size>),
    Sequence(SequenceForm),
    /// The drawings in one picture.
    Sheet(SheetForm),
}

impl Export {
    pub(crate) fn what(&self) -> What {
        match self.kind {
            Kind::Movie(..) => What::Movie,
            Kind::Animation(..) | Kind::Sheet(_) => What::Animation,
            Kind::Sequence(_) => What::Sequence,
        }
    }

    /// The format, as people read it.
    pub(crate) fn format(&self) -> String {
        match &self.kind {
            Kind::Movie(format, _) => sue_lang::translate("io", format.name()),
            Kind::Animation(AnimationFormat::Gif { .. }, _) => tr!("animated-gif"),
            Kind::Animation(AnimationFormat::Apng, _) => tr!("animated-png"),
            Kind::Animation(AnimationFormat::WebP, _) => tr!("animated-webp"),
            Kind::Sheet(_) => tr!("sprite-sheet"),
            Kind::Sequence(form) => tr!(
                "queue-sequence",
                format = self.extension(form).to_ascii_uppercase()
            ),
        }
    }

    /// The export of `arena`'s frames, or nothing when it has no such
    /// timeline.
    pub(crate) fn frames(&self, arena: impl Into<Arc<Arena>>) -> Option<Frames> {
        let arena = arena.into();
        let part = |picture: EntityId, frames: &std::ops::Range<u32>| {
            let output = anim::setup::OutputFrame::of(&arena, picture);
            Some(Frames {
                sequence: anim::timeline(&arena, picture)?.clone(),
                arena: Arc::clone(&arena),
                picture,
                frames: frames.clone(),
                camera: self.camera,
                output: output.map(|frame| frame.rect()),
                after: Vec::new(),
            })
        };
        let after = self
            .after
            .iter()
            .map(|(picture, frames)| part(*picture, frames));
        Some(Frames {
            after: after.collect::<Option<_>>()?,
            ..part(self.picture, &self.frames)?
        })
    }

    /// The ending of a sequence's files: the one typed, else the format's.
    fn extension(&self, form: &SequenceForm) -> String {
        self.target
            .extension()
            .filter(|_| !form.archive)
            .map_or_else(
                || form.extension().to_owned(),
                |typed| typed.to_string_lossy().to_ascii_lowercase(),
            )
    }

    /// The files of a sequence made from `frames`.
    fn pictures(&self, form: &SequenceForm, frames: &Frames) -> Result<Pictures, String> {
        let total = form
            .indices(frames.len() as u32, frames.sequence.rate)?
            .len();
        let extension = self.extension(form);
        let stem = self
            .target
            .file_stem()
            .map_or_else(|| tr!("frame"), |stem| stem.to_string_lossy().into_owned());
        let folder = self.target.parent().filter(|_| !form.archive);
        let folder = folder.unwrap_or_else(|| Path::new(""));
        let targets = (0..total as u32)
            .map(|index| {
                let name = form.file_name(&stem, form.first_number + index, &extension);
                if valid_component(&name) {
                    Ok(folder.join(name))
                } else {
                    Err(tr!("sequence-invalid-prefix"))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Pictures {
            archive: form.archive.then(|| self.target.clone()),
            targets,
        })
    }

    /// The first file it will write.
    pub(crate) fn first(&self, frames: &Frames) -> Result<PathBuf, String> {
        match &self.kind {
            Kind::Sequence(form) => {
                let pictures = self.pictures(form, frames)?;
                Ok(pictures.first().unwrap_or_else(|| self.target.clone()))
            }
            _ => Ok(self.target.clone()),
        }
    }

    /// Whether its frames can be kept one by one in a [`Store`]. A GIF or
    /// an H.264 frame means nothing without the ones before it.
    pub(crate) fn keeps_frames(&self) -> bool {
        match self.kind {
            Kind::Movie(format, _) => format != MovieFormat::Mp4H264,
            Kind::Animation(..) | Kind::Sheet(_) => false,
            Kind::Sequence(_) => true,
        }
    }

    /// Makes it. With a `store`, frames it has already are not made again.
    pub(crate) fn write(
        &self,
        frames: &Frames,
        store: Option<&mut Store>,
        steps: Steps<'_>,
    ) -> Result<Done, String> {
        let target = &self.target;
        match &self.kind {
            Kind::Movie(format, settings) => {
                write_movie_output(target, frames, *format, *settings, store, steps)
                    .map(|(done, _)| done)
            }
            Kind::Animation(format, size) => write_animated(target, frames, *format, *size, steps),
            Kind::Sheet(form) => sheet::write(target, frames, form, steps),
            Kind::Sequence(form) => {
                let pictures = self.pictures(form, frames)?;
                let extension = self.extension(form);
                let Some(store) = store else {
                    return pictures.write(steps, |send| {
                        frames.write_sequence(form, &extension, 0, steps, send)
                    });
                };
                pictures.check_free()?;
                frames.write_sequence(form, &extension, store.len(), steps, |_, bytes| {
                    store.push(bytes)
                })?;
                pictures.write(steps, |send| {
                    (0..store.len()).try_for_each(|index| {
                        steps.go_on()?;
                        send(index, &store.read(index)?)
                    })
                })
            }
        }
    }

    /// It as lines of text, for the queue's folder. A path that is no
    /// plain text cannot be kept.
    pub(crate) fn to_text(&self) -> Option<String> {
        let target = self.target.to_str().filter(|path| !path.contains('\n'))?;
        let mut lines = vec![
            format!("target={target}"),
            format!("picture={}", self.picture),
            format!("frames={} {}", self.frames.start, self.frames.end),
            format!("camera={}", self.camera),
        ];
        for (picture, frames) in &self.after {
            lines.push(format!("then={picture} {} {}", frames.start, frames.end));
        }
        match &self.kind {
            Kind::Movie(format, settings) => {
                lines.extend([
                    format!("movie={}", format.id()),
                    format!("size={} {}", settings.width, settings.height),
                    format!("rate={} {}", settings.rate.0, settings.rate.1),
                    format!("quality={}", settings.quality.id()),
                ]);
                lines.extend(
                    settings
                        .sound
                        .map(|sound| format!("sound={} {}", sound.rate, sound.channels)),
                );
            }
            Kind::Animation(format, size) => {
                lines.push(match format {
                    AnimationFormat::Gif { loops, dither } => {
                        format!("gif={} {dither}", loops.unwrap_or(0))
                    }
                    AnimationFormat::Apng => "apng=".to_owned(),
                    AnimationFormat::WebP => "webp=".to_owned(),
                });
                if let Some(Size { pixels, hard }) = size {
                    lines.push(format!("size={} {}", pixels[0], pixels[1]));
                    lines.push(format!("hard={hard}"));
                }
            }
            Kind::Sheet(form) => lines.push(format!("sheet={}", form.to_text())),
            Kind::Sequence(form) => {
                lines.extend([
                    format!("sequence={}", form.extension()),
                    format!("archive={}", form.archive),
                    format!("prefix={}", form.prefix),
                    format!("numbers={} {}", form.first_number, form.digits),
                    format!("scale={}", form.scale),
                    format!("hard={}", form.hard),
                    format!("crop={}", form.crop),
                    format!("paper={}", form.paper),
                    format!("layers={}", form.layers),
                ]);
                lines.extend(form.world.map(|world| format!("world={world}")));
                lines.extend(
                    form.rate
                        .map(|rate| format!("rate={} {}", rate.numerator(), rate.denominator())),
                );
            }
        }
        Some(lines.join("\n") + "\n")
    }

    /// Reads [`Self::to_text`].
    pub(crate) fn from_text(text: &str) -> Option<Self> {
        let get = |key: &str| {
            text.lines()
                .filter_map(|line| line.split_once('='))
                .find_map(|(name, value)| (name == key).then_some(value))
        };
        let flag = |key| get(key).and_then(|value| value.parse::<bool>().ok());
        let size = || get("size").and_then(pair::<u32>);
        // A queue of an earlier build has no such line.
        let hard = flag("hard").unwrap_or_default();
        let sized = || size().map(|pixels| Size { pixels, hard });
        let rate = || {
            get("rate")
                .and_then(pair::<u32>)
                .filter(|rate| !rate.contains(&0))
        };
        let kind = if let Some(format) = get("movie") {
            let ([width, height], [n, d]) = (size()?, rate()?);
            let mut settings = MovieSettings::new(width, height, n);
            settings.rate.1 = d;
            settings.quality = MovieQuality::from_id(get("quality")?)?;
            settings.sound = match get("sound") {
                Some(sound) => {
                    let [rate, channels] = pair(sound)?;
                    let channels = u16::try_from(channels).ok()?;
                    Some(MovieSound { rate, channels })
                }
                None => None,
            };
            Kind::Movie(MovieFormat::from_id(format)?, settings)
        } else if let Some(gif) = get("gif") {
            let (loops, dither) = gif.split_once(' ')?;
            let format = AnimationFormat::Gif {
                loops: loops.parse().ok().filter(|loops| *loops > 0),
                dither: dither.parse().ok()?,
            };
            Kind::Animation(format, sized())
        } else if get("apng").is_some() {
            Kind::Animation(AnimationFormat::Apng, sized())
        } else if get("webp").is_some() {
            Kind::Animation(AnimationFormat::WebP, sized())
        } else if let Some(sheet) = get("sheet") {
            Kind::Sheet(SheetForm::from_text(sheet)?)
        } else {
            let extension = get("sequence")?;
            let [first_number, digits] = pair(get("numbers")?)?;
            Kind::Sequence(SequenceForm {
                format: sue_io::PICTURE_SAVE_TYPES
                    .iter()
                    .position(|(_, extensions)| extensions.first() == Some(&extension))?,
                archive: flag("archive")?,
                prefix: get("prefix")?.to_owned(),
                first_number,
                digits,
                scale: get("scale")?.parse().ok()?,
                hard,
                crop: flag("crop")?,
                paper: flag("paper")?,
                layers: flag("layers")?,
                world: flag("world"),
                rate: rate().map(|[n, d]| Rate::new(n, d)),
                ..SequenceForm::default()
            })
        };
        let [start, end] = pair(get("frames")?)?;
        let after = text.lines().filter_map(|line| line.strip_prefix("then="));
        let after = after.map(|then| {
            let (picture, frames) = then.split_once(' ')?;
            let [start, end] = pair(frames)?;
            Some((picture.parse().ok()?, start..end))
        });
        Some(Self {
            after: after.collect::<Option<_>>()?,
            target: get("target")?.into(),
            picture: get("picture")?.parse().ok()?,
            frames: start..end,
            camera: flag("camera")?,
            kind,
        })
    }
}

fn pair<T: FromStr>(text: &str) -> Option<[T; 2]> {
    let (a, b) = text.split_once(' ')?;
    Some([a.parse().ok()?, b.parse().ok()?])
}

/// The finished frames of an export in one file, each with its length and
/// checksum. Opened again after a stop, it has the frames that were
/// written whole.
#[derive(Debug)]
pub(crate) struct Store {
    file: std::fs::File,
    /// Where each frame is, and how long.
    places: Vec<(u64, u32)>,
    end: u64,
    /// The last frame pushed. A held one is not stored again.
    last: Vec<u8>,
}

/// In place of the checksum: the frame before this one, once more.
const AGAIN: u32 = 0x4147_4149;

impl Store {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let mut file = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let whole = file.metadata()?.len();
        let (mut places, mut end, mut last) = (Vec::new(), 0, Vec::new());
        let mut input = BufReader::new(&mut file);
        let mut head = [0; 8];
        while input.read_exact(&mut head).is_ok() {
            let [length, sum] = [0, 4]
                .map(|at| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]));
            if length == 0 {
                match places.last() {
                    Some(place) if sum == AGAIN => places.push(*place),
                    _ => break,
                }
            } else {
                if u64::from(length) > whole - end - 8 {
                    break;
                }
                let mut bytes = vec![0; length as usize];
                input.read_exact(&mut bytes)?;
                if crc32(&bytes) != sum {
                    break;
                }
                places.push((end + 8, length));
                last = bytes;
            }
            end += 8 + u64::from(length);
        }
        drop(input);
        // What was cut off or damaged, and all after it, is made again.
        file.set_len(end)?;
        Ok(Self {
            file,
            places,
            end,
            last,
        })
    }

    /// How many frames it has.
    pub(crate) fn len(&self) -> usize {
        self.places.len()
    }

    /// Adds the next frame.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<(), String> {
        let place = self.places.last().filter(|_| self.last == bytes).copied();
        let length = if place.is_some() { 0 } else { bytes.len() };
        let length = u32::try_from(length).map_err(|error| cannot(&error.to_string()))?;
        let sum = if place.is_some() { AGAIN } else { crc32(bytes) };
        let mut head = [0; 8];
        head[..4].copy_from_slice(&length.to_le_bytes());
        head[4..].copy_from_slice(&sum.to_le_bytes());
        self.file
            .seek(SeekFrom::Start(self.end))
            .and_then(|_| self.file.write_all(&head))
            .and_then(|()| self.file.write_all(&bytes[..length as usize]))
            .map_err(|error| cannot(&error.to_string()))?;
        self.places.push(place.unwrap_or((self.end + 8, length)));
        self.end += 8 + u64::from(length);
        if place.is_none() {
            self.last.clear();
            self.last.extend_from_slice(bytes);
        }
        Ok(())
    }

    /// Frame `index`.
    pub(crate) fn read(&mut self, index: usize) -> Result<Vec<u8>, String> {
        let (place, length) = self.places[index];
        let mut bytes = vec![0; length as usize];
        self.file
            .seek(SeekFrom::Start(place))
            .and_then(|_| self.file.read_exact(&mut bytes))
            .map_err(|error| cannot(&error.to_string()))?;
        Ok(bytes)
    }
}
