//! Exporting the animation: a movie, an animated picture, a sequence of
//! pictures or the cels. Each export asks for its settings first (the
//! dialogs of `dialogs/anim.rs`), then where the file goes; what the
//! settings dialog kept waits on the studio until the file is picked.

use std::path::Path;

use sue_core::{EntityId, PixelFormat, RasterTile2D, Rate};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest};

use super::forms::{
    Animated, AnimatedForm, CelsForm, MovieForm, MoviePlan, Range, SequenceForm, retimed,
};
use crate::anim;
use crate::composite::{self, RenderOptions};
use crate::dialogs::{AnimDialog, Dialog};
use crate::studio::SuePaint;
use crate::studio::exports::{Done, Staged, Steps, What, write_whole};

mod cels;
mod files;
#[cfg(test)]
mod movie_tests;
#[cfg(test)]
mod retained;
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
}

/// `tile` scaled to `size` (straight RGBA8), as it is when it is that size
/// already.
fn scaled(tile: RasterTile2D, size: [u32; 2]) -> RasterTile2D {
    let [width, height] = size.map(|side| side.max(1));
    if (tile.width(), tile.height()) == (width, height) {
        return tile;
    }
    let Some(pixels) = tile.bytes() else {
        return tile;
    };
    let resized = sue_io::picture_ops::resize(
        pixels,
        (tile.width(), tile.height()),
        (width, height),
        sue_io::picture_ops::Filter::Bicubic,
    );
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, resized).unwrap_or(tile)
}

use crate::anim::setup::cropped;

/// The frames of an export: a snapshot of the document, and which of its
/// timeline's frames go out, rendered one at a time as the export needs
/// them ([`SuePaint::export_frames`]).
pub(crate) struct Frames {
    /// The document as it was when the export began.
    arena: sue_core::Arena,
    picture: EntityId,
    /// The timeline frames written (from 0).
    frames: std::ops::Range<u32>,
    /// Seen through the 2D camera folders.
    camera: bool,
    /// The output frame's rect, when there is one.
    output: Option<[i64; 4]>,
    /// The timeline, for its exact frame rate and sound.
    sequence: sue_model::Sequence,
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
        anim::frame_view(&self.arena, self.picture, frame, None, Some(self.camera))
    }

    // The crop, format and Paper choice are constant for this snapshot.
    // Reuse one encoded image only while every visual input is unchanged.
    // Each exposure still gets its own file, number and cancellation check.
    fn write_sequence(
        &self,
        form: &SequenceForm,
        extension: &str,
        steps: Steps<'_>,
        mut write: impl FnMut(usize, &[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        let order = form.indices(self.len() as u32, self.sequence.rate)?;
        let total = order.len();
        let area = if form.crop { self.output } else { None };
        let mut render = self.renderer(area, form.paper);
        let scale = u64::from(form.scale.clamp(1, 400));
        let mut previous = None;
        let mut last_source = None;
        let mut bytes = Vec::new();
        for (index, source) in order.enumerate() {
            steps.go_on()?;
            steps.part(index, total, 0.95);
            if last_source == Some(source) {
                write(index, &bytes)?;
                continue;
            }
            let failed = || tr!("sequence-frame-failed", value = index + 1);
            let view = self.view(source as usize).ok_or_else(failed)?;
            if previous.as_ref() != Some(&view) {
                let frame = render(&view).ok_or_else(failed)?;
                let size = [frame.width(), frame.height()]
                    .map(|n| (u64::from(n) * scale / 100).max(1) as u32);
                let frame = scaled(frame, size);
                bytes = sue_io::encode_as(&frame, extension, 90, 7).map_err(|error| {
                    tr!(
                        "cannot-export-frame",
                        value = index + 1,
                        error = crate::why(&error)
                    )
                })?;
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

fn movie_error(error: sue_io::MovieError) -> String {
    match error {
        sue_io::MovieError::Encoder(detail) => detail,
        _ => error.text().to_owned(),
    }
}

/// The timeline mix is read under the retimed output clock. Picture
/// repeats reuse the scaled tile, but each audio block advances once.
fn encode_movie(
    frames: &Frames,
    settings: sue_io::MovieSettings,
    mix: Option<&anim::audio::Mixer>,
    paper: bool,
    steps: Steps<'_>,
    mut send: impl FnMut(&RasterTile2D, &[f32]) -> Result<(), sue_io::MovieError>,
) -> Result<usize, String> {
    let target = Rate::new(settings.rate.0.max(1), settings.rate.1.max(1));
    let order = retimed(frames.len() as u32, frames.sequence.rate, target);
    let total = order.len();
    // Preserve the previous bound (a full timeline at 1 fps exported at
    // 240 fps), without speeding up a slower source to fit that bound.
    if total > anim::MAX_TIMELINE_FRAMES as usize * 240 {
        return Err(tr!("movie-output-limit"));
    }
    let mut render = frames.renderer(frames.output, paper);
    let mut last: Option<(usize, composite::FrameView, RasterTile2D)> = None;
    let mut sound = Vec::new();
    for (at, index) in order.enumerate() {
        let index = index as usize;
        steps.go_on()?;
        steps.part(at, total, 0.95);
        if last.as_ref().is_none_or(|(was, ..)| *was != index) {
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
            if let Some((was, previous, _)) = &mut last
                && *previous == view
            {
                *was = index;
            } else {
                let frame = render(&view).ok_or_else(unavailable)?;
                last = Some((
                    index,
                    view,
                    scaled(frame, [settings.width, settings.height]),
                ));
            }
        }
        if let Some(mix) = mix {
            let begin = settings.sound_frames(at);
            let count = (settings.sound_frames(at + 1) - begin) as usize;
            sound.resize(count * 2, 0.0);
            frames.sound_block(mix, begin, &mut sound);
        }
        if let Some((_, _, frame)) = &last {
            send(frame, &sound).map_err(movie_error)?;
        }
    }
    steps.go_on()?;
    Ok(total)
}

/// AVI and ProRes write directly into the atomic temporary file,
/// including their index. The system MP4 encoder keeps its normal byte
/// sink. A movie that keeps transparency leaves the Paper out.
fn write_movie(
    target: &Path,
    frames: &Frames,
    form: &MovieForm,
    steps: Steps<'_>,
) -> Result<Done, String> {
    write_movie_output(target, frames, form.chosen(), form.settings(), steps).map(|(done, _)| done)
}

fn write_movie_output(
    target: &Path,
    frames: &Frames,
    format: sue_io::MovieFormat,
    mut settings: sue_io::MovieSettings,
    steps: Steps<'_>,
) -> Result<(Done, bool), String> {
    let mix = settings
        .sound
        .map(|_| anim::audio::Mixer::new(&frames.arena, &frames.sequence))
        .filter(|mix| mix.intersects(frames.samples()));
    if mix.is_none() {
        settings.sound = None;
    }
    let mut done = Done {
        files: 1,
        ..Done::default()
    };
    let (mix, paper) = (mix.as_ref(), !format.keeps_alpha());
    if format != sue_io::MovieFormat::Mp4H264 {
        sue_platform::fs::write_atomic_seekable(target, |out| {
            let error = std::io::Error::other;
            let mut movie = sue_io::MovieFile::begin(format, settings, out)
                .map_err(movie_error)
                .map_err(error)?;
            done.frames = encode_movie(frames, settings, mix, paper, steps, |frame, sound| {
                if !sound.is_empty() {
                    movie.write_sound(sound)?;
                }
                movie.write_frame(frame)
            })
            .map_err(error)?;
            done.bytes = movie.finish().map_err(movie_error).map_err(error)?;
            crate::studio::exports::before_writing(target, steps).map_err(error)
        })
        .map_err(|error| error.to_string())?;
    } else {
        let mut sink = sue_platform::movie::open(format, settings).map_err(movie_error)?;
        done.frames = encode_movie(frames, settings, mix, paper, steps, |frame, sound| {
            if !sound.is_empty() {
                sink.push_sound(sound)?;
            }
            sink.push_frame(frame)
        })?;
        let bytes = sink.finish().map_err(movie_error)?;
        done.bytes = bytes.len();
        write_whole(target, &bytes, steps)?;
    }
    Ok((done, mix.is_some()))
}

/// Stream each frame to the atomic temporary file. A failed frame
/// cancels the export instead of shortening the shot or shifting timing.
fn write_animated(
    target: &Path,
    frames: &Frames,
    format: sue_io::AnimationFormat,
    size: Option<[u32; 2]>,
    steps: Steps<'_>,
) -> Result<Done, String> {
    let count = frames.len();
    let mut bytes = 0;
    sue_platform::fs::write_atomic_seekable(target, |out| {
        let error = std::io::Error::other;
        let mut render = frames.renderer(frames.output, true);
        let written = sue_io::write_animation(out, format, frames.sequence.rate, count, |index| {
            steps.go_on()?;
            steps.part(index, count, 0.95);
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
            Ok(match size {
                Some(size) => scaled(frame, size),
                None => frame,
            })
        })
        .map_err(error)?;
        bytes = usize::try_from(written).map_err(std::io::Error::other)?;
        crate::studio::exports::before_writing(target, steps).map_err(error)
    })
    .map_err(|error| error.to_string())?;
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
            arena: arena.clone(),
            picture,
            frames: range,
            camera,
            output: anim::setup::OutputFrame::of(arena, picture).map(|frame| frame.rect()),
            sequence: sequence.clone(),
        };
        write_movie_output(target, &frames, format, settings, Steps::NOW)
            .map(|(done, sound)| (done.frames, sound))
    }

    /// The size an export starts from: the output frame's, else the
    /// canvas's.
    pub(crate) fn export_size(&self, arena: &sue_core::Arena) -> [u32; 2] {
        let Some(picture) = self.picture() else {
            return [1, 1];
        };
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
        let Some((picture, sequence, length)) = self.timeline_here(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        let arena = &cx.world.arena;
        let size = self.export_size(arena);
        let rate = sequence.rate;
        let played = anim::setup::Settings::of(arena, picture).range(length);
        let range = if played == (0, length.saturating_sub(1)) {
            Range::All
        } else {
            Range::Played
        };
        let dialog = if command == "file.export.movie" {
            let mix = anim::audio::Mixer::new(arena, &sequence);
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
            })
        } else {
            let mut form = self.anim_ui.pending.sequence.clone().unwrap_or_default();
            form.range = range;
            form.source_rate = sequence.rate;
            form.length = length;
            form.played = played;
            form.output = anim::setup::OutputFrame::of(arena, picture);
            AnimDialog::Sequence(form)
        };
        self.dialog = Some(Dialog::Anim(Box::new(dialog)));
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
        let Some(frames) = self.export_frames(&cx.world.arena, form.range, form.camera) else {
            return;
        };
        let target = path.to_path_buf();
        self.run_export(cx, What::Movie, path, move |steps| {
            write_movie(&target, &frames, &form, steps)
        });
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
            arena: arena.clone(),
            picture,
            frames: range.frames(length, played),
            camera,
            output: anim::setup::OutputFrame::of(arena, picture).map(|frame| frame.rect()),
            sequence,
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
        let Some(frames) = self.export_frames(&cx.world.arena, range, camera) else {
            return;
        };
        let size = form.as_ref().map(|form| form.size);
        let loops = form.as_ref().map_or(0, |form| form.loops);
        let dither = form.as_ref().is_some_and(|form| form.dither);
        let target = path.to_path_buf();
        let format = match kind {
            Animated::WebP => sue_io::AnimationFormat::WebP,
            Animated::Apng => sue_io::AnimationFormat::Apng,
            Animated::Gif => sue_io::AnimationFormat::Gif {
                loops: u16::try_from(loops).ok().filter(|loops| *loops > 0),
                dither,
            },
        };
        self.run_export(cx, What::Animation, path, move |steps| {
            write_animated(&target, &frames, format, size, steps)
        });
    }

    /// Numbered pictures, one a frame. They appear together when the last
    /// is made, and none does when the export stops early.
    fn export_sequence(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let form = self.anim_ui.pending.sequence.take().unwrap_or_default();
        let Some(frames) = self.export_frames(&cx.world.arena, form.range, form.camera) else {
            return;
        };
        let extension = path.extension().filter(|_| !form.archive).map_or_else(
            || form.extension().to_owned(),
            |ext| ext.to_string_lossy().to_ascii_lowercase(),
        );
        let stem = path
            .file_stem()
            .map_or_else(|| tr!("frame"), |stem| stem.to_string_lossy().into_owned());
        let dir = path
            .parent()
            .filter(|_| !form.archive)
            .unwrap_or_else(|| Path::new(""));
        let total = match form.indices(frames.len() as u32, frames.sequence.rate) {
            Ok(order) => order.len(),
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let mut targets = Vec::with_capacity(total);
        for index in 0..total {
            let number = form.first_number + index as u32;
            let name = form.file_name(&stem, number, &extension);
            if !super::forms::valid_component(&name) {
                cx.fail(tr!("sequence-invalid-prefix"));
                return;
            }
            targets.push(dir.join(name));
        }
        let pictures = files::Pictures {
            archive: form.archive.then(|| path.to_owned()),
            targets,
        };
        let Some(first) = pictures.first() else {
            return;
        };
        self.run_export(cx, What::Sequence, &first, move |steps| {
            pictures.write(steps, |send| {
                frames.write_sequence(&form, &extension, steps, send)
            })
        });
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
            arena,
            picture: EntityId::new(),
            frames: 0..2,
            camera: false,
            output: None,
            sequence,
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
