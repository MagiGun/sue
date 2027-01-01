//! Exporting the animation: a movie, an animated picture, a sequence of
//! pictures or the cels. Each export asks for its settings first (the
//! dialogs of `dialogs/anim.rs`), then where the file goes; what the
//! settings dialog kept waits on the studio until the file is picked.

use std::path::Path;
use std::sync::Arc;

use sue_core::{EntityId, PixelFormat, RasterTile2D, Rate};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest};

use super::forms::{
    Animated, AnimatedForm, CelsForm, MOST_PERCENT, MovieForm, MoviePlan, Range, SequenceForm,
    is_small, retimed,
};
use crate::anim;
use crate::composite::{self, RenderOptions};
use crate::depth;
use crate::dialogs::{AnimDialog, Dialog};
use crate::studio::SuePaint;
use crate::studio::exports::{Done, Staged, Steps, What, write_file, write_whole};
pub(crate) use cuts::{CutsExport, CutsJobs};
pub(crate) use job::{Export, Kind, Store};
pub(crate) use sheet::{Data, SheetForm};

mod cels;
mod cuts;
mod files;
mod job;
#[cfg(test)]
pub(crate) mod movie_tests;
#[cfg(test)]
mod node_tests;
#[cfg(test)]
mod retained;
mod sheet;
#[cfg(test)]
mod speed67;

/// What a picked file is exported with: the settings kept in the dialog
/// before it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pending {
    pub movie: Option<MovieForm>,
    pub sequence: Option<SequenceForm>,
    pub animated: Option<AnimatedForm>,
    pub cels: Option<CelsForm>,
    pub sheet: Option<(SheetForm, Range)>,
    /// The cuts for the queue, whose folder is picked next.
    pub cuts: Option<CutsExport>,
    /// Add to Queue was pressed, not Export.
    pub queue: bool,
}

/// `tile` scaled to `size` (straight RGBA), as it is when it is that size
/// already.
fn scaled(tile: RasterTile2D, size: [u32; 2]) -> RasterTile2D {
    let [width, height] = size.map(|side| side.max(1));
    if (tile.width(), tile.height()) == (width, height) {
        return tile;
    }
    let Some(mut pixels) = depth::Samples::of(&tile) else {
        return tile;
    };
    let from = (tile.width(), tile.height());
    let filter = sue_io::picture_ops::Filter::Bicubic;
    let resized = match pixels.pixels() {
        depth::Pixels::Bytes(pixels) => depth::Samples::Bytes(sue_io::picture_ops::resize(
            pixels,
            from,
            (width, height),
            filter,
        )),
        depth::Pixels::Deep(pixels) => depth::Samples::Deep(sue_io::picture_ops::resize(
            pixels,
            from,
            (width, height),
            filter,
        )),
    };
    resized
        .into_raster([width, height], PixelFormat::Rgba8)
        .unwrap_or(tile)
}

/// The size a picture is made in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Size {
    pub pixels: [u32; 2],
    /// At a whole multiple each pixel becomes a block of pixels.
    pub hard: bool,
}

impl Size {
    /// `tile` in this size.
    fn of(self, tile: RasterTile2D) -> RasterTile2D {
        let [width, height] = self.pixels;
        let times = (width / tile.width().max(1)) as usize;
        let whole = width as usize == tile.width() as usize * times
            && height as usize == tile.height() as usize * times;
        if !self.hard || !whole || times < 2 || tile.is_deep() {
            return scaled(tile, self.pixels);
        }
        let Some(from) = tile.bytes().filter(|_| tile.format() == PixelFormat::Rgba8) else {
            return scaled(tile, self.pixels);
        };
        let mut pixels = Vec::with_capacity(from.len() * times * times);
        for row in from.chunks_exact(tile.width() as usize * 4) {
            let at = pixels.len();
            for pixel in row.as_chunks::<4>().0 {
                for _ in 0..times {
                    pixels.extend_from_slice(pixel);
                }
            }
            let end = pixels.len();
            for _ in 1..times {
                pixels.extend_from_within(at..end);
            }
        }
        RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).unwrap_or(tile)
    }
}

/// `tile` as large as it fits into `size`, in the middle of it. What
/// stays free beside it is black, or clear unless it is `solid`.
fn fitted(tile: RasterTile2D, size: [u32; 2], solid: bool) -> RasterTile2D {
    fn placed<T: Copy>(from: &[T], own: [usize; 2], size: [usize; 2], free: [T; 4]) -> Vec<T> {
        let mut all = free.repeat(size[0] * size[1]);
        let (left, top) = ((size[0] - own[0]) / 2, (size[1] - own[1]) / 2);
        for (y, row) in from.chunks_exact(own[0] * 4).enumerate() {
            let at = ((top + y) * size[0] + left) * 4;
            all[at..at + row.len()].copy_from_slice(row);
        }
        all
    }
    let size = size.map(|side| side.max(1));
    let own = [tile.width(), tile.height()].map(|side| side.max(1));
    // Side `at` when the other one fills `size`.
    let side = |at: usize| {
        let (own, other) = (u64::from(own[at]), u64::from(own[1 - at]));
        let side = (own * u64::from(size[1 - at]) + other / 2) / other;
        side.clamp(1, u64::from(u32::MAX)) as u32
    };
    // A pixel more or less is only rounding.
    let own = match [side(0), side(1)] {
        [_, high] if high.abs_diff(size[1]) <= 1 => size,
        [_, high] if high < size[1] => [size[0], high],
        [wide, _] => [wide.min(size[0]), size[1]],
    };
    let tile = scaled(tile, own);
    if own == size {
        return tile;
    }
    let (inside, all) = (
        own.map(|side| side as usize),
        size.map(|side| side as usize),
    );
    let pixels = match depth::Samples::of(&tile) {
        Some(depth::Samples::Bytes(from)) => {
            let free = [0, 0, 0, if solid { u8::MAX } else { 0 }];
            depth::Samples::Bytes(placed(&from, inside, all, free))
        }
        Some(depth::Samples::Deep(from)) => {
            let free = [0, 0, 0, if solid { u16::MAX } else { 0 }];
            depth::Samples::Deep(placed(&from, inside, all, free))
        }
        None => return tile,
    };
    pixels.into_raster(size, PixelFormat::Rgba8).unwrap_or(tile)
}

use crate::anim::setup::cropped;

/// The frames of an export: a snapshot of the document, and which of its
/// timeline's frames go out, rendered one at a time as the export needs
/// them ([`SuePaint::export_frames`]).
pub(crate) struct Frames {
    /// The document as it was when the export began.
    arena: Arc<sue_core::Arena>,
    picture: EntityId,
    /// The timeline frames written (from 0).
    frames: std::ops::Range<u32>,
    /// Seen through the 2D camera folders.
    camera: bool,
    /// The output frame's rect, when there is one.
    output: Option<[i64; 4]>,
    /// The timeline, for its exact frame rate and sound.
    sequence: sue_model::Sequence,
    /// The timelines that follow in the same movie, one after another.
    after: Vec<Frames>,
}

impl Frames {
    /// How many frames go out.
    pub(crate) fn len(&self) -> usize {
        self.frames.len()
    }

    /// The first frame written (from 0).
    pub(crate) fn first(&self) -> u32 {
        self.frames.start
    }

    /// The timelines of a movie of `rate`, each with the output frame it
    /// begins at, and how many output frames there are.
    fn parts(&self, rate: Rate) -> (Vec<(&Self, usize)>, usize) {
        let mut total = 0;
        let parts = std::iter::once(self)
            .chain(&self.after)
            .map(|part| {
                let begin = total;
                total += retimed(part.len() as u32, part.sequence.rate, rate).len();
                (part, begin)
            })
            .collect();
        (parts, total)
    }

    /// A single frame with a fresh renderer for reference comparisons.
    #[cfg(test)]
    pub(crate) fn render(&self, index: usize) -> Option<RasterTile2D> {
        self.renderer(self.output, true)(&self.view(index)?)
    }

    fn view(&self, index: usize) -> Option<composite::FrameView> {
        let frame = self.frames.start.checked_add(u32::try_from(index).ok()?)?;
        if frame >= self.frames.end {
            return None;
        }
        let mut view = anim::frame_view(&self.arena, self.picture, frame, None, Some(self.camera))?;
        let time = sue_core::Time::from_frames(frame.into(), self.sequence.rate);
        crate::nodes::finish(&self.arena, self.picture, Some(time), &mut view);
        Some(view)
    }

    // The crop, format and Paper choice are constant for this snapshot.
    // Reuse one encoded image only while every visual input is unchanged.
    // Each exposure still gets its own file, number and cancellation check.
    // The pictures before `from` are there already.
    fn write_sequence(
        &self,
        form: &SequenceForm,
        extension: &str,
        from: usize,
        steps: Steps<'_>,
        mut write: impl FnMut(usize, &[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        let order = form.indices(self.len() as u32, self.sequence.rate)?;
        let total = order.len();
        let area = if form.crop { self.output } else { None };
        let mut render = self.renderer(area, form.paper);
        let scale = u64::from(form.scale.clamp(1, MOST_PERCENT));
        let openexr = extension.eq_ignore_ascii_case("exr");
        let mut previous = None;
        let mut last_source = None;
        let mut bytes = Vec::new();
        for (index, source) in order.enumerate().skip(from) {
            steps.go_on()?;
            steps.part(index, total, 0.95);
            if last_source == Some(source) {
                write(index, &bytes)?;
                continue;
            }
            let failed = || tr!("sequence-frame-failed", value = index + 1);
            let cannot =
                |error: String| tr!("cannot-export-frame", value = index + 1, error = error);
            let view = self.view(source as usize).ok_or_else(failed)?;
            if openexr {
                // It names its frame and what moves next, so a held drawing
                // is not the same file again.
                let export = crate::exr::Export {
                    frame: Some(self.frames.start + source),
                    rate: form.rate,
                    cameras: self.camera,
                    paper: form.paper,
                    area,
                    scale: form.scale.clamp(1, MOST_PERCENT),
                    layers: form.layers,
                    world: form.world.unwrap_or_default(),
                };
                bytes = crate::exr::encode(&self.arena, self.picture, &export).map_err(cannot)?;
            } else if previous.as_ref() != Some(&view) {
                let frame = render(&view).ok_or_else(failed)?;
                let size = [frame.width(), frame.height()]
                    .map(|n| (u64::from(n) * scale / 100).max(1) as u32);
                let size = Size {
                    pixels: size,
                    hard: form.hard,
                };
                let frame = size.of(frame);
                bytes = sue_io::encode_as(&frame, extension, 90, 7)
                    .map_err(|error| cannot(crate::why(&error)))?;
                previous = Some(view);
            }
            last_source = Some(source);
            write(index, &bytes)?;
        }
        steps.go_on()
    }

    fn renderer(
        &self,
        area: Option<[i64; 4]>,
        paper: bool,
    ) -> impl FnMut(&composite::FrameView) -> Option<RasterTile2D> + '_ {
        let options = RenderOptions {
            paper,
            drafts: false,
        };
        let mut flatten = composite::FrameView::export_renderer(&self.arena, self.picture, options);
        move |view| {
            let tile = flatten(view)?;
            match area {
                Some(rect) => cropped(&tile, rect),
                None => Some(tile),
            }
        }
    }

    fn samples(&self) -> std::ops::Range<u64> {
        let at = |frame| anim::audio::sample_at(frame, self.sequence.rate);
        at(self.first())..at(self.frames.end)
    }

    /// Render only the sound under this output block. Rounding the output
    /// frame count can extend the movie slightly. Pad that remainder with
    /// silence instead of borrowing the shot following the selected range.
    fn sound_block(&self, mix: &anim::audio::Mixer, offset: u64, out: &mut [f32]) {
        let range = self.samples();
        let start = range.start.saturating_add(offset);
        let n = range.end.saturating_sub(start).min((out.len() / 2) as u64) as usize * 2;
        mix.render(start, &mut out[..n]);
        out[n..].fill(0.0);
    }
}

pub(super) fn movie_error(error: sue_io::MovieError) -> String {
    match error {
        sue_io::MovieError::Encoder(detail) => detail,
        _ => error.text().to_owned(),
    }
}

/// A frame of a movie: its number, the picture, and whether it is another
/// one than before. The frames of a hold share theirs.
type MovieFrame = (usize, RasterTile2D, bool);

/// How many frames a movie has, and those from output frame `from` on,
/// each rendered when it is asked for.
fn movie_frames<'a>(
    frames: &'a Frames,
    settings: sue_io::MovieSettings,
    paper: bool,
    from: usize,
    steps: Steps<'a>,
) -> Result<
    (
        usize,
        impl Iterator<Item = Result<MovieFrame, String>> + use<'a>,
    ),
    String,
> {
    let target = output_rate(settings);
    let (parts, total) = frames.parts(target);
    // Preserve the previous bound (a full timeline at 1 fps exported at
    // 240 fps), without speeding up a slower source to fit that bound.
    if total > anim::MAX_TIMELINE_FRAMES as usize * 240 {
        return Err(tr!("movie-output-limit"));
    }
    let size = [settings.width, settings.height];
    let several = parts.len() > 1;
    let pictures = parts.into_iter().flat_map(move |(frames, begin)| {
        let mut render = frames.renderer(frames.output, paper);
        let mut last: Option<(usize, composite::FrameView, RasterTile2D)> = None;
        let order = retimed(frames.len() as u32, frames.sequence.rate, target);
        order
            .enumerate()
            .skip(from.saturating_sub(begin))
            .map(move |(at, index)| {
                let at = begin + at;
                let index = index as usize;
                steps.go_on()?;
                steps.part(at, total, 0.95);
                if let Some((was, _, frame)) = &last
                    && *was == index
                {
                    return Ok((at, frame.clone(), false));
                }
                let unavailable = || {
                    tr!(
                        "movie-frame-unavailable",
                        number = frames.first() as usize + index + 1
                    )
                };
                // Only the view varies within this immutable export. Compare
                // every input to flatten, including clips, cameras, pins,
                // motion and opacity even while a cel stays on screen.
                let view = frames.view(index).ok_or_else(unavailable)?;
                if let Some((was, previous, frame)) = &mut last
                    && *previous == view
                {
                    *was = index;
                    return Ok((at, frame.clone(), false));
                }
                let frame = render(&view).ok_or_else(unavailable)?;
                // A cut of another shape keeps it. A picture alone is made
                // exactly the size asked for.
                let frame = if several {
                    fitted(frame, size, paper)
                } else {
                    scaled(frame, size)
                };
                last = Some((index, view, frame.clone()));
                Ok((at, frame, true))
            })
    });
    Ok((total, pictures))
}

/// The sound of a movie, a timeline's at a time.
struct Sound<'a> {
    parts: Vec<(&'a Frames, usize)>,
    /// The mix of the part it is at, and which that is.
    mix: Option<(usize, anim::audio::Mixer)>,
}

impl Sound<'_> {
    /// The sound under output frame `at`, read under the retimed output
    /// clock: each block advances once, whatever picture is held. A part
    /// begins with its first picture and is cut off with its last.
    fn under(&mut self, settings: sue_io::MovieSettings, at: usize, sound: &mut Vec<f32>) {
        let index = self.parts.partition_point(|(_, begin)| *begin <= at) - 1;
        let (frames, first) = self.parts[index];
        let mix = match &mut self.mix {
            Some((was, mix)) if *was == index => mix,
            other => {
                let mix = anim::audio::Mixer::new(&frames.arena, &frames.sequence);
                &mut other.insert((index, mix)).1
            }
        };
        let begin = settings.sound_frames(at);
        let count = (settings.sound_frames(at + 1) - begin) as usize;
        sound.resize(count * 2, 0.0);
        frames.sound_block(mix, begin - settings.sound_frames(first), sound);
    }
}

/// The frame rate of a movie of `settings`.
fn output_rate(settings: sue_io::MovieSettings) -> Rate {
    Rate::new(settings.rate.0.max(1), settings.rate.1.max(1))
}

/// Encodes the frames of a format Sue writes itself, from output frame
/// `from` on. A hold is encoded once.
fn movie_packets(
    frames: &Frames,
    format: sue_io::MovieFormat,
    settings: sue_io::MovieSettings,
    from: usize,
    steps: Steps<'_>,
    mut send: impl FnMut(usize, &[u8]) -> Result<(), String>,
) -> Result<usize, String> {
    let mut encoder = sue_io::FrameEncoder::new(format, settings).map_err(movie_error)?;
    let mut packet = Vec::new();
    let paper = !format.keeps_alpha();
    let (total, pictures) = movie_frames(frames, settings, paper, from, steps)?;
    for picture in pictures {
        let (at, frame, fresh) = picture?;
        if fresh {
            packet = encoder.encode(&frame).map_err(movie_error)?;
        }
        send(at, &packet)?;
    }
    steps.go_on()?;
    Ok(total)
}

/// The sound for a movie, unless there is none in its frames. `settings`
/// have no sound then either.
fn movie_sound<'a>(frames: &'a Frames, settings: &mut sue_io::MovieSettings) -> Option<Sound<'a>> {
    let (parts, _) = frames.parts(output_rate(*settings));
    let mix = settings.sound.and_then(|_| {
        parts.iter().enumerate().find_map(|(index, (part, _))| {
            let mix = anim::audio::Mixer::new(&part.arena, &part.sequence);
            mix.intersects(part.samples()).then_some((index, mix))
        })
    });
    if mix.is_none() {
        settings.sound = None;
    }
    mix.map(|mix| Sound {
        parts,
        mix: Some(mix),
    })
}

/// The system's MP4 encoder gives the whole file at the end. In a browser
/// it works between frames of the page.
async fn write_mp4(
    target: &Path,
    frames: &Frames,
    mut settings: sue_io::MovieSettings,
    steps: Steps<'_>,
) -> Result<(Done, bool), String> {
    let mut mix = movie_sound(frames, &mut settings);
    let mut movie = sue_platform::movie::Mp4::begin(settings)
        .await
        .map_err(movie_error)?;
    let mut sound = Vec::new();
    let (total, pictures) = movie_frames(frames, settings, true, 0, steps)?;
    for picture in pictures {
        let (at, frame, _) = picture?;
        if let Some(mix) = &mut mix {
            mix.under(settings, at, &mut sound);
        }
        movie.add(&frame, &sound).await.map_err(movie_error)?;
    }
    steps.go_on()?;
    let bytes = movie.finish().await.map_err(movie_error)?;
    write_whole(target, &bytes, steps)?;
    let done = Done {
        frames: total,
        bytes: bytes.len(),
        files: 1,
    };
    Ok((done, mix.is_some()))
}

/// AVI and ProRes write directly into the atomic temporary file,
/// including their index. A movie that keeps transparency leaves the
/// Paper out. With a `store` every frame goes there first, and those it
/// has stay.
fn write_movie_output(
    target: &Path,
    frames: &Frames,
    format: sue_io::MovieFormat,
    mut settings: sue_io::MovieSettings,
    store: Option<&mut Store>,
    steps: Steps<'_>,
) -> Result<(Done, bool), String> {
    if format == sue_io::MovieFormat::Mp4H264 {
        return sue_platform::movie::now(write_mp4(target, frames, settings, steps))
            .unwrap_or_else(|| Err(movie_error(sue_io::MovieError::NoEncoder)));
    }
    let mut mix = movie_sound(frames, &mut settings);
    let mut done = Done {
        files: 1,
        ..Done::default()
    };
    let store = match store {
        Some(store) => {
            let from = store.len();
            movie_packets(frames, format, settings, from, steps, |_, packet| {
                store.push(packet)
            })?;
            Some(store)
        }
        None => None,
    };
    write_file(target, steps, |out| {
        let mut movie = sue_io::MovieFile::begin(format, settings, out).map_err(movie_error)?;
        let mut sound = Vec::new();
        let mut add = |at: usize, packet: &[u8]| {
            if let Some(mix) = &mut mix {
                mix.under(settings, at, &mut sound);
                movie.write_sound(&sound).map_err(movie_error)?;
            }
            movie.write_packet(packet).map_err(movie_error)
        };
        done.frames = match store {
            Some(store) => {
                for at in 0..store.len() {
                    steps.go_on()?;
                    add(at, &store.read(at)?)?;
                }
                store.len()
            }
            None => movie_packets(frames, format, settings, 0, steps, add)?,
        };
        done.bytes = movie.finish().map_err(movie_error)?;
        Ok(())
    })?;
    Ok((done, mix.is_some()))
}

/// An animated picture's format with the settings its dialog has: how
/// often it plays (0 for ever) and whether its colors are dithered.
fn animation_format(kind: Animated, loops: u32, dither: bool) -> sue_io::AnimationFormat {
    match kind {
        Animated::WebP => sue_io::AnimationFormat::WebP,
        Animated::Apng => sue_io::AnimationFormat::Apng,
        Animated::Gif => sue_io::AnimationFormat::Gif {
            loops: u16::try_from(loops).ok().filter(|loops| *loops > 0),
            dither,
        },
    }
}

/// Stream each frame to the atomic temporary file. A failed frame
/// cancels the export instead of shortening the shot or shifting timing.
fn write_animated(
    target: &Path,
    frames: &Frames,
    format: sue_io::AnimationFormat,
    size: Option<Size>,
    steps: Steps<'_>,
) -> Result<Done, String> {
    let count = frames.len();
    let mut bytes = 0;
    write_file(target, steps, |out| {
        // What is held is one picture that shows longer.
        let mut starts = Vec::new();
        let mut before = None;
        for index in 0..count {
            let view = frames.view(index);
            if index == 0 || view != before {
                starts.push(index);
            }
            before = view;
        }
        starts.push(count);
        let mut render = frames.renderer(frames.output, true);
        let rate = frames.sequence.rate;
        let written = sue_io::write_held_animation(out, format, rate, &starts, |held| {
            let index = starts[held];
            steps.go_on()?;
            let frame = frames
                .view(index)
                .as_ref()
                .and_then(&mut render)
                .ok_or_else(|| {
                    tr!(
                        "movie-frame-unavailable",
                        number = frames.first() as usize + index + 1
                    )
                })?;
            steps.part(starts[held + 1], count, 0.95);
            Ok(match size {
                Some(size) => size.of(frame),
                None => frame,
            })
        })?;
        bytes = usize::try_from(written).map_err(|error| error.to_string())?;
        Ok(())
    })?;
    Ok(Done {
        frames: count,
        bytes,
        files: 1,
    })
}

impl SuePaint {
    /// Write a movie on the calling thread using the regular timeline
    /// renderer, output frame, mixer and encoders. The source range is
    /// zero-based and excludes its end. Returns the frame count and
    /// whether the selected range contained an exported sound track.
    ///
    /// # Errors
    /// A missing timeline, invalid range, unsupported settings or encoder,
    /// render or file error. Sound must use the stereo timeline mix.
    pub fn write_timeline_movie(
        arena: &sue_core::Arena,
        picture: EntityId,
        range: std::ops::Range<u32>,
        camera: bool,
        format: sue_io::MovieFormat,
        settings: sue_io::MovieSettings,
        target: &Path,
    ) -> Result<(usize, bool), String> {
        let sequence = anim::timeline(arena, picture)
            .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
        if range.is_empty() || range.end > anim::length(arena, picture) {
            return Err(movie_error(sue_io::MovieError::NoFrames));
        }
        if settings
            .sound
            .is_some_and(|s| s.rate != anim::MIX_RATE || s.channels != 2)
        {
            return Err(movie_error(sue_io::MovieError::BadSound));
        }
        settings.check(format).map_err(movie_error)?;
        let frames = Frames {
            arena: arena.clone().into(),
            picture,
            frames: range,
            camera,
            output: anim::setup::OutputFrame::of(arena, picture).map(|frame| frame.rect()),
            sequence: sequence.clone(),
            after: Vec::new(),
        };
        write_movie_output(target, &frames, format, settings, None, Steps::NOW)
            .map(|(done, sound)| (done.frames, sound))
    }

    /// The size an export starts from: the output frame's, else the
    /// canvas's.
    pub(crate) fn export_size(&self, arena: &sue_core::Arena) -> [u32; 2] {
        self.picture()
            .map_or([1, 1], |picture| Self::export_size_of(arena, picture))
    }

    /// [`Self::export_size`] of `picture`.
    pub(crate) fn export_size_of(arena: &sue_core::Arena, picture: EntityId) -> [u32; 2] {
        anim::setup::OutputFrame::of(arena, picture).map_or_else(
            || {
                arena
                    .get_by_id(picture)
                    .ok()
                    .and_then(sue_model::picture::size)
                    .unwrap_or([1, 1])
            },
            |frame| frame.size,
        )
    }

    /// Asks for an animation export's settings: a movie, an animated GIF,
    /// PNG or WebP or a picture sequence.
    pub(crate) fn ask_export_animation(&mut self, cx: &mut AppletContext<'_>, command: &str) {
        let arena = &cx.world.arena;
        let dialog = self
            .picture()
            .and_then(|picture| self.export_dialog(arena, picture, command));
        match dialog {
            Some(dialog) => self.dialog = Some(Dialog::Anim(Box::new(dialog))),
            None => cx.fail(tr!("make-timeline-first-animation-timeline-new")),
        }
    }

    /// The dialog the export `command` asks with for `picture`, if it has
    /// a timeline.
    fn export_dialog(
        &self,
        arena: &sue_core::Arena,
        picture: EntityId,
        command: &str,
    ) -> Option<AnimDialog> {
        let sequence = anim::timeline(arena, picture)?;
        let length = anim::length(arena, picture);
        let size = Self::export_size_of(arena, picture);
        let rate = sequence.rate;
        let played = anim::setup::Settings::of(arena, picture).range(length);
        let range = if played == (0, length.saturating_sub(1)) {
            Range::All
        } else {
            Range::Played
        };
        Some(if command == "file.export.movie" {
            let mix = anim::audio::Mixer::new(arena, sequence);
            let formats = sue_platform::movie::formats();
            let has_sound = mix.intersects(0..anim::audio::sample_at(length, rate));
            let aac = has_sound
                && formats.contains(&sue_io::MovieFormat::Mp4H264)
                && sue_platform::movie::mp4_sound_available();
            let plan = MoviePlan::new(length, rate, played, mix, aac);
            let format = plan.initial_format(range, &formats);
            AnimDialog::Movie(
                MovieForm {
                    formats,
                    format,
                    size,
                    source: size,
                    keep_shape: true,
                    source_rate: rate,
                    rate,
                    quality: sue_io::MovieQuality::Normal,
                    camera: true,
                    sound: true,
                    has_sound,
                    range,
                },
                plan,
            )
        } else if command == "file.export.sprite_sheet" {
            let kept = self.anim_ui.pending.sheet.clone();
            AnimDialog::Sprites(
                kept.map(|(form, _)| form).unwrap_or_default(),
                range,
                anim::tags::of(sequence),
            )
        } else if let Some(kind) = Animated::of_command(command) {
            AnimDialog::Animated(AnimatedForm {
                kind,
                size,
                source: size,
                loops: 0,
                range,
                rate,
                camera: true,
                dither: false,
                hard: is_small(size),
                tags: anim::tags::of(sequence),
            })
        } else {
            let mut form = self.anim_ui.pending.sequence.clone().unwrap_or_default();
            if self.anim_ui.pending.sequence.is_none() {
                form.hard = is_small(size);
            }
            form.range = range;
            form.source_rate = sequence.rate;
            form.length = length;
            form.played = played;
            form.output = anim::setup::OutputFrame::of(arena, picture);
            form.world =
                crate::exr::has_world(arena, picture).then(|| form.world.unwrap_or_default());
            AnimDialog::Sequence(form)
        })
    }

    /// The file pick of an animation export, named for the picture.
    fn pick_export(
        &self,
        cx: &mut AppletContext<'_>,
        purpose: &str,
        types: Vec<FileType>,
        extension: &str,
    ) {
        let name = self
            .picture()
            .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
            .map_or_else(|| tr!("animation"), |entity| entity.name().to_owned());
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                Some(sue_wm::AppletId::new(crate::ID).expect("a valid id")),
                purpose,
                &tr!("export-animation"),
                &format!("{name}.{extension}"),
            )
            .types(types)
            .starting_in(self.last_dir.clone()),
        ));
    }

    /// The movie's settings were kept: where does it go?
    pub(crate) fn ask_movie_file(&mut self, cx: &mut AppletContext<'_>, form: MovieForm) {
        let format = form.chosen();
        let types = vec![FileType::new(
            &sue_lang::translate("io", format.name()),
            &[format.extension()],
        )];
        self.anim_ui.pending.movie = Some(form);
        self.pick_export(cx, "anim-movie", types, format.extension());
    }

    fn pick_animation_zip(&self, cx: &mut AppletContext<'_>, purpose: &str) {
        let types = vec![FileType::new(&tr!("animation-zip-format"), &["zip"])];
        self.pick_export(cx, purpose, types, "zip");
    }

    /// The sequence's settings were kept: where do the pictures go?
    pub(crate) fn ask_sequence_file(&mut self, cx: &mut AppletContext<'_>, form: SequenceForm) {
        if !form.valid_prefix() {
            cx.fail(tr!("sequence-invalid-prefix"));
            return;
        }
        if form.archive {
            self.pick_animation_zip(cx, "anim-sequence");
        } else {
            let types = sue_io::PICTURE_SAVE_TYPES
                .get(form.format)
                .map(|(what, extensions)| vec![FileType::new(what, extensions)])
                .unwrap_or_default();
            self.pick_export(cx, "anim-sequence", types, form.extension());
        }
        self.anim_ui.pending.sequence = Some(form);
    }

    /// The animated picture's settings were kept: where does it go?
    pub(crate) fn ask_animated_file(&mut self, cx: &mut AppletContext<'_>, form: AnimatedForm) {
        let (what, extensions): (String, &[&str]) = match form.kind {
            Animated::Gif => (tr!("animated-gif"), &["gif"]),
            Animated::Apng => (tr!("animated-png"), &["png", "apng"]),
            Animated::WebP => (tr!("animated-webp"), &["webp"]),
        };
        let extension = form.kind.extension();
        self.anim_ui.pending.animated = Some(form);
        self.pick_export(
            cx,
            "anim-gif",
            vec![FileType::new(&what, extensions)],
            extension,
        );
    }

    /// Writes the animation to `path` as a movie, in the format and with
    /// the settings its dialog kept (MP4 first where the system has an
    /// encoder, else the Motion JPEG AVI), the timeline's sound with it,
    /// in the background ([`crate::studio::exports`]).
    pub(crate) fn export_movie(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let form = self.anim_ui.pending.movie.take().unwrap_or_else(|| {
            // A pick with no dialog before it: the AVI at the canvas size.
            let size = self.export_size(&cx.world.arena);
            let rate = self
                .current_timeline(&cx.world.arena)
                .map_or(Rate::FPS_24, |(_, sequence, _)| sequence.rate);
            MovieForm {
                formats: vec![sue_io::MovieFormat::MjpegAvi],
                format: 0,
                size,
                source: size,
                keep_shape: true,
                source_rate: rate,
                rate,
                quality: sue_io::MovieQuality::Normal,
                camera: true,
                sound: true,
                has_sound: self
                    .timeline_here(&cx.world.arena)
                    .is_some_and(|(_, sequence, _)| !anim::audio_tracks(&sequence).is_empty()),
                range: Range::All,
            }
        });
        let kind = Kind::Movie(form.chosen(), form.settings());
        self.deliver(cx, path, form.range, form.camera, kind);
    }

    /// Makes an export whose file was picked: at once in the background,
    /// or in its turn when Add to Queue was pressed.
    fn deliver(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        range: Range,
        camera: bool,
        kind: Kind,
    ) {
        let queue = std::mem::take(&mut self.anim_ui.pending.queue);
        let Some(frames) = self.export_frames(&cx.world.arena, range, camera) else {
            return;
        };
        let export = Export {
            target: path.to_path_buf(),
            picture: frames.picture,
            frames: frames.frames.clone(),
            camera,
            kind,
            after: Vec::new(),
        };
        let first = match export.first(&frames) {
            Ok(first) => first,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        if queue {
            self.add_to_queue(cx, export, &first);
        } else if sue_platform::movie::MP4_BETWEEN_FRAMES
            && let Kind::Movie(sue_io::MovieFormat::Mp4H264, settings) = export.kind
        {
            self.run_export_between_frames(cx, What::Movie, &first, async move |job| {
                write_mp4(&export.target, &frames, settings, Steps::job(&job))
                    .await
                    .map(|(done, _)| done)
            });
        } else {
            self.run_export(cx, export.what(), &first, move |steps| {
                export.write(&frames, None, steps)
            });
        }
    }

    /// The frames `range` of the timeline covers, to be flattened as they
    /// play (layer keyframes, clips, folder cels), through the 2D cameras
    /// when `camera` says so, and cut to the output frame when there is
    /// one: read from a snapshot of the document taken now, so an export
    /// made from them never sees what is drawn meanwhile.
    pub(crate) fn export_frames(
        &self,
        arena: &sue_core::Arena,
        range: Range,
        camera: bool,
    ) -> Option<Frames> {
        let (picture, sequence, length) = self.timeline_here(arena)?;
        let played = anim::setup::Settings::of(arena, picture).range(length);
        Some(Frames {
            // Shares every raster (D21): a reference count, not a copy.
            arena: arena.clone().into(),
            picture,
            frames: range.frames(length, played),
            camera,
            output: anim::setup::OutputFrame::of(arena, picture).map(|frame| frame.rect()),
            sequence,
            after: Vec::new(),
        })
    }

    /// Writes the animation to `path`: one GIF, animated PNG or animated
    /// WebP (`animated`, with the settings its dialog kept), or a sequence
    /// of pictures named as its dialog said, in the background.
    pub(crate) fn export_animation(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        animated: bool,
    ) {
        if animated {
            self.export_animated(cx, path);
        } else {
            self.export_sequence(cx, path);
        }
    }

    /// An animated GIF, PNG or WebP.
    fn export_animated(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let extension = path
            .extension()
            .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let kind = match extension.as_str() {
            "png" | "apng" => Animated::Apng,
            "webp" => Animated::WebP,
            _ => Animated::Gif,
        };
        let form = self.anim_ui.pending.animated.take();
        let (range, camera) = form
            .as_ref()
            .map_or((Range::All, true), |form| (form.range, form.camera));
        let size = form.as_ref().map(|form| Size {
            pixels: form.size,
            hard: form.hard,
        });
        let (loops, dither) = form
            .as_ref()
            .map_or((0, false), |form| (form.loops, form.dither));
        let format = animation_format(kind, loops, dither);
        self.deliver(cx, path, range, camera, Kind::Animation(format, size));
    }

    /// Numbered pictures, one a frame. They appear together when the last
    /// is made, and none does when the export stops early.
    fn export_sequence(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let form = self.anim_ui.pending.sequence.take().unwrap_or_default();
        let (range, camera) = (form.range, form.camera);
        self.deliver(cx, path, range, camera, Kind::Sequence(form));
    }

    /// The cels each animation folder of the timeline shows, by folder:
    /// the folder's name and its cels (folder cels included), in timeline
    /// order with no cel twice.
    pub(crate) fn cels_by_folder(&self, arena: &sue_core::Arena) -> Vec<(String, Vec<EntityId>)> {
        let Some((_, sequence, _)) = self.current_timeline(arena) else {
            return Vec::new();
        };
        anim::folders(sequence)
            .into_iter()
            .map(|index| {
                let track = &sequence.tracks[index];
                let mut seen = std::collections::HashSet::new();
                let mut cels: Vec<EntityId> = Vec::new();
                for (_, cel) in anim::keys(track, sequence.rate) {
                    if let Some(cel) = cel
                        && seen.insert(cel)
                        && cels::printable(arena, cel)
                    {
                        cels.push(cel);
                    }
                }
                (anim::track_name(arena, track), cels)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{cropped, retimed, scaled};
    use sue_core::{PixelFormat, RasterTile2D};

    #[test]
    fn audio_edits_movie_ranges_join_at_the_same_samples_as_playback() {
        use crate::anim;
        use sue_core::{Arena, Entity, EntityId, PCMFloat1D, Rate, Time};
        use sue_model::{Clip, Sequence, Track};

        let pcm = PCMFloat1D::new(24_000, 1, vec![0.5; 12_000]).unwrap();
        let mut arena = Arena::new();
        let entity = Entity::new("Sound", pcm);
        let mut clip = Clip::new(entity.id(), Time::ZERO, Time::SECOND);
        let pcm = entity
            .component(sue_core::ComponentKind::PCMFloat1D)
            .unwrap()
            .as_pcm()
            .unwrap();
        assert!(anim::audio::set_timing(
            &mut clip,
            pcm,
            [0.05; 2],
            [0.1, 0.2]
        ));
        arena.insert(entity);
        let mut track = Track::new("Sound", anim::AUDIO);
        track.insert(clip);
        let mut sequence = Sequence::new(Rate::FPS_29_97, anim::MIX_RATE);
        sequence.tracks.push(track);
        let full = anim::mix(&arena, &sequence).unwrap();
        let mut movie = super::Frames {
            arena: arena.into(),
            picture: EntityId::new(),
            frames: 0..2,
            camera: false,
            output: None,
            sequence,
            after: Vec::new(),
        };
        let render = |movie: &super::Frames| {
            let mixer = anim::audio::Mixer::new(&movie.arena, &movie.sequence);
            let range = movie.samples();
            let mut samples = vec![0.0; (range.end - range.start) as usize * 2];
            movie.sound_block(&mixer, 0, &mut samples);
            samples
        };
        let mut parts = render(&movie);
        movie.frames = 2..12;
        parts.extend(render(&movie));
        assert!(&parts[..full.samples().len()] == full.samples());
        assert!(parts[full.samples().len()..].iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_movie_at_another_frame_rate_lasts_as_long_as_the_timeline() {
        use sue_core::Rate;
        let retimed =
            |n, from, to| retimed(n, Rate::new(from, 1), Rate::new(to, 1)).collect::<Vec<_>>();
        // The same rate: every frame once.
        assert_eq!(retimed(4, 24, 24), vec![0, 1, 2, 3]);
        // Half the rate: every other frame, half as many.
        assert_eq!(retimed(6, 24, 12), vec![0, 2, 4]);
        // Twice the rate: each frame twice.
        assert_eq!(retimed(3, 12, 24), vec![0, 0, 1, 1, 2, 2]);
        // 24 frames at 24 a second make one second at 30 a second.
        let thirty = retimed(24, 24, 30);
        assert_eq!(thirty.len(), 30);
        assert_eq!((thirty[0], thirty[29]), (0, 23));
        assert!(retimed(0, 24, 30).is_empty());
    }

    fn card(width: u32, height: u32) -> RasterTile2D {
        let pixels = (0..width * height)
            .flat_map(|index| [(index % 251) as u8, 90, 200, 255])
            .collect();
        RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).unwrap()
    }

    #[test]
    fn a_crop_takes_the_output_frame_and_leaves_outside_clear() {
        let tile = card(10, 8);
        let part = cropped(&tile, [2, 1, 4, 3]).unwrap();
        assert_eq!((part.width(), part.height()), (4, 3));
        assert_eq!(
            &part.bytes().unwrap()[..4],
            &tile.bytes().unwrap()[(10 + 2) * 4..(10 + 2) * 4 + 4]
        );
        // Over the edge: transparent.
        let over = cropped(&tile, [8, 0, 4, 1]).unwrap();
        assert_eq!(over.bytes().unwrap()[2 * 4 + 3], 0);
        let above = cropped(&tile, [-1, -1, 3, 2]).unwrap();
        assert_eq!(&above.bytes().unwrap()[..16], &[0; 16]);
        assert_eq!(&above.bytes().unwrap()[16..], &tile.bytes().unwrap()[..8]);
    }

    #[test]
    fn a_scale_reaches_the_size_asked() {
        let tile = scaled(card(10, 8), [5, 4]);
        assert_eq!((tile.width(), tile.height()), (5, 4));
    }
}
