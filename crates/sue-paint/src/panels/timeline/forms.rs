//! What the animation dialogs hold while they are open: New Timeline
//! and Change Settings, the four export dialogs (movie, image sequence,
//! animated picture, cels) and Audio Clip Settings. The dialogs draw them
//! (`dialogs/anim.rs`); the timeline acts on them when they are kept.

use sue_core::{Arena, EntityId, Rate};
use sue_io::{MovieFormat, MovieQuality};

use crate::anim;
use crate::anim::tags::Tag;

mod preflight;
pub(crate) use preflight::{MoviePlan, duration};

/// The frames an export covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Range {
    /// Every frame of the timeline.
    All,
    /// The frames played (the playback range).
    Played,
    /// Frames `from` to `to`, both included, counted from 1.
    Frames(u32, u32),
}

impl Range {
    /// The frames covered, from 0, the last not included, on a timeline
    /// `length` long whose playback range is `played` (from 0, both
    /// included).
    #[must_use]
    pub(crate) fn frames(self, length: u32, played: (u32, u32)) -> std::ops::Range<u32> {
        let length = length.max(1);
        match self {
            Self::All => 0..length,
            Self::Played => played.0.min(length - 1)..(played.1 + 1).min(length),
            Self::Frames(from, to) => {
                let first = from.clamp(1, length) - 1;
                let last = to.clamp(1, length).max(first + 1);
                first..last
            }
        }
    }

    /// The index of the choice in [`Range::choices`].
    #[must_use]
    pub(crate) fn index(self, tags: &[Tag]) -> usize {
        match self {
            Self::All => 0,
            Self::Played => 1,
            Self::Frames(..) => tags
                .iter()
                .position(|tag| self == Self::of(tag))
                .map_or(2, |at| at + 3),
        }
    }

    /// The frames of `tag`.
    pub(crate) fn of(tag: &Tag) -> Self {
        Self::Frames(tag.from + 1, tag.to + 1)
    }

    /// The choices a dialog offers, in their order: the timeline's tags
    /// come last.
    #[must_use]
    pub(crate) fn choices(tags: &[Tag]) -> Vec<String> {
        let mut choices = vec![
            tr!("export-range-all-frames"),
            tr!("export-range-played-frames"),
            tr!("export-range-these-frames"),
        ];
        choices.extend(
            tags.iter()
                .map(|tag| tr!("export-range-tag", name = tag.name.as_str())),
        );
        choices
    }
}

/// New Timeline and Change Settings: a timeline's name, frame rate,
/// length, playback range, scene, shot and division line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TimelineForm {
    /// `true` for New Timeline, `false` for Change Settings.
    pub new: bool,
    /// Its name.
    pub name: String,
    /// Preserve the exact time base when unrelated settings change.
    pub rate: Rate,
    /// Its length in frames.
    pub length: u32,
    /// The first frame played, counted from 1.
    pub start: u32,
    /// The last frame played, counted from 1.
    pub end: u32,
    /// The scene number.
    pub scene: u32,
    /// The shot number.
    pub shot: u32,
    /// A division line every so many frames.
    pub division: u32,
}

impl TimelineForm {
    /// New Timeline's answers before anything is changed: the next name,
    /// 24 frames a second, 24 frames.
    #[must_use]
    pub(crate) fn new_timeline(arena: &Arena, picture: EntityId) -> Self {
        let count = anim::setup::timelines(arena, picture).len();
        Self {
            new: true,
            name: tr!("timeline-number", value = count + 1),
            rate: Rate::FPS_24,
            length: 24,
            start: 1,
            end: 24,
            scene: 1,
            shot: 1,
            division: 6,
        }
    }

    /// Change Settings as `picture`'s timeline is now.
    #[must_use]
    pub(crate) fn of(arena: &Arena, picture: EntityId) -> Option<Self> {
        let sequence = anim::timeline(arena, picture)?;
        let length = anim::length(arena, picture);
        let settings = anim::setup::Settings::of(arena, picture);
        let (start, end) = settings.range(length);
        Some(Self {
            new: false,
            name: settings.name,
            rate: sequence.rate,
            length,
            start: start + 1,
            end: end + 1,
            scene: settings.scene,
            shot: settings.shot,
            division: settings.division,
        })
    }

    /// The model's settings these answers give (the playback range from
    /// 0; the last frame left open when it is the timeline's end).
    #[must_use]
    pub(crate) fn settings(&self) -> anim::setup::Settings {
        let length = self.length.clamp(1, anim::MAX_TIMELINE_FRAMES);
        let end = self.end.clamp(1, length);
        let start = self.start.clamp(1, end);
        anim::setup::Settings {
            name: self.name.trim().to_owned(),
            scene: self.scene,
            shot: self.shot,
            division: self.division.max(1),
            start: start - 1,
            end: (end < length).then_some(end - 1),
        }
    }
}

/// File, Export Animation, Movie.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MovieForm {
    /// The formats this system writes, MP4 first where it has an encoder.
    pub formats: Vec<MovieFormat>,
    /// The index of the one chosen in `formats`.
    pub format: usize,
    /// The movie's width and height (pixels).
    pub size: [u32; 2],
    /// The picture's own size, for keeping the shape.
    pub source: [u32; 2],
    /// Keep the shape when one side changes.
    pub keep_shape: bool,
    /// The timeline clock to restore after trying a conversion.
    pub source_rate: Rate,
    /// The clock for both video and audio output.
    pub rate: Rate,
    /// How much it is squeezed.
    pub quality: MovieQuality,
    /// Seen through the 2D camera folders.
    pub camera: bool,
    /// Include the timeline's sound when the selected range has audio.
    pub sound: bool,
    /// Whether the timeline has sound at all.
    pub has_sound: bool,
    /// The frames written.
    pub range: Range,
}

impl MovieForm {
    /// The format chosen.
    #[must_use]
    pub(crate) fn chosen(&self) -> MovieFormat {
        self.formats
            .get(self.format)
            .copied()
            .unwrap_or(MovieFormat::MjpegAvi)
    }

    /// The settings the sink is opened with, for `frames` frames.
    #[must_use]
    pub(crate) fn settings(&self) -> sue_io::MovieSettings {
        let sound = (self.sound && self.has_sound && self.chosen().carries_sound()).then_some(
            sue_io::MovieSound {
                rate: anim::MIX_RATE,
                channels: 2,
            },
        );
        sue_io::MovieSettings {
            width: self.size[0],
            height: self.size[1],
            rate: (self.rate.numerator(), self.rate.denominator()),
            quality: self.quality,
            sound,
            bitrate: None,
        }
    }

    /// Sets the width, and the height with it while the shape is kept.
    pub(crate) fn set_width(&mut self, width: u32) {
        self.size[0] = width.max(1);
        if self.keep_shape && self.source[0] > 0 {
            self.size[1] = ((u64::from(self.size[0]) * u64::from(self.source[1]))
                / u64::from(self.source[0]))
            .max(1) as u32;
        }
    }

    /// Sets the height, and the width with it while the shape is kept.
    pub(crate) fn set_height(&mut self, height: u32) {
        self.size[1] = height.max(1);
        if self.keep_shape && self.source[1] > 0 {
            self.size[0] = ((u64::from(self.size[1]) * u64::from(self.source[0]))
                / u64::from(self.source[1]))
            .max(1) as u32;
        }
    }
}

/// A browser download or native mobile document picker hands back one
/// chosen file. Sibling paths and nested folders may stay in the cache.
pub(crate) fn archive_required() -> bool {
    single_file_picker(sue_platform::OsFamily::current())
}

fn single_file_picker(os: sue_platform::OsFamily) -> bool {
    os.is_mobile() || os == sue_platform::OsFamily::Web
}

/// Sample the frame visible at each output timestamp. Round the duration
/// only once, keeping at least one picture for any nonempty source range.
/// Integer ratios keep exact frame boundaries even at NTSC rates.
pub(super) fn retimed(count: u32, from: Rate, to: Rate) -> impl ExactSizeIterator<Item = u32> {
    let source = u128::from(from.numerator()) * u128::from(to.denominator());
    let output = u128::from(to.numerator()) * u128::from(from.denominator());
    let total = (u128::from(count) * output + source / 2) / source;
    let total = total.clamp(u128::from(count.min(1)), u128::from(u32::MAX)) as u32;
    (0..total).map(move |index| (u128::from(index) * source / output) as u32)
}

/// Source indices relative to the start of an image sequence. Without an
/// output rate each source frame appears once. Returns `None` for a rate
/// outside 1 to 240 fps or more than 100,000 output pictures.
#[must_use]
pub fn sequence_frame_indices(
    count: u32,
    source: Rate,
    fps: Option<u32>,
) -> Option<impl ExactSizeIterator<Item = u32>> {
    let target = match fps {
        None => None,
        Some(fps @ 1..=240) => Some(Rate::new(fps, 1)),
        _ => return None,
    };
    sequence_frame_indices_at_rate(count, source, target)
}

/// Like [`sequence_frame_indices`], with an exact output rate. Omitting
/// the target keeps one frame per source picture, even at unusual rates.
#[must_use]
pub fn sequence_frame_indices_at_rate(
    count: u32,
    source: Rate,
    target: Option<Rate>,
) -> Option<impl ExactSizeIterator<Item = u32>> {
    if let Some(rate) = target
        && !(rate.denominator()..=rate.denominator().saturating_mul(240))
            .contains(&rate.numerator())
    {
        return None;
    }
    let order = retimed(count, source, target.unwrap_or(source));
    (order.len() <= 100_000).then_some(order)
}

/// File, Export Animation, Image Sequence.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SequenceForm {
    pub archive: bool,
    /// What each file's name starts with; empty takes the name typed in
    /// the save dialog.
    pub prefix: String,
    /// The number of the first file.
    pub first_number: u32,
    /// How many digits each number has, at least.
    pub digits: u32,
    /// The index of the format in `sue_io::PICTURE_SAVE_TYPES`.
    pub format: usize,
    /// The frames written.
    pub range: Range,
    /// Timeline settings for the dialog's output count preview.
    pub source_rate: Rate,
    pub length: u32,
    pub played: (u32, u32),
    /// None keeps the exact timeline rate, including fractional rates.
    pub rate: Option<Rate>,
    /// The size each picture is written at, in percent.
    pub scale: u32,
    /// At a whole multiple each pixel becomes a block of pixels.
    pub hard: bool,
    /// The output frame, if this canvas has one.
    pub output: Option<anim::setup::OutputFrame>,
    /// Crop the sequence to the output rectangle, excluding overflow.
    pub crop: bool,
    /// Honor a visible Paper layer in this export.
    pub paper: bool,
    /// Seen through the 2D camera folders.
    pub camera: bool,
    /// Every layer too, in OpenEXR files.
    pub layers: bool,
    /// The passes of the World Space cameras too, in OpenEXR files. None
    /// when the picture has no such camera.
    pub world: Option<bool>,
}

impl Default for SequenceForm {
    fn default() -> Self {
        Self {
            archive: archive_required(),
            prefix: String::new(),
            first_number: 1,
            digits: 4,
            format: 0,
            range: Range::All,
            source_rate: Rate::FPS_24,
            length: 24,
            played: (0, 23),
            rate: None,
            scale: 100,
            hard: false,
            output: None,
            crop: true,
            paper: true,
            camera: true,
            layers: false,
            world: None,
        }
    }
}

impl SequenceForm {
    pub(crate) fn output_fps(&self) -> f64 {
        self.rate.unwrap_or(self.source_rate).as_f64()
    }

    /// Check the output count before allocating names or opening a file.
    pub(crate) fn indices(
        &self,
        count: u32,
        source: Rate,
    ) -> Result<impl ExactSizeIterator<Item = u32>, String> {
        let order = sequence_frame_indices_at_rate(count, source, self.rate)
            .ok_or_else(|| tr!("sequence-output-limit"))?;
        if self.archive && order.len() >= usize::from(u16::MAX) {
            return Err(tr!("animation-zip-limit"));
        }
        if self
            .first_number
            .checked_add((order.len() as u32).saturating_sub(1))
            .is_none()
        {
            return Err(tr!("sequence-number-limit"));
        }
        Ok(order)
    }

    /// A prefix is part of a single filename on every platform.
    pub(crate) fn valid_prefix(&self) -> bool {
        valid_component(&self.prefix)
    }

    /// The file name of the picture numbered `number`, with `stem` when
    /// no prefix was given.
    #[must_use]
    pub(crate) fn file_name(&self, stem: &str, number: u32, extension: &str) -> String {
        let prefix = if self.prefix.trim().is_empty() {
            format!("{stem}-")
        } else {
            self.prefix.clone()
        };
        let width = self.digits.clamp(1, 9) as usize;
        format!("{prefix}{number:0width$}.{extension}")
    }

    /// The extension of the format chosen.
    #[must_use]
    pub(crate) fn extension(&self) -> &'static str {
        sue_io::PICTURE_SAVE_TYPES
            .get(self.format)
            .and_then(|(_, extensions)| extensions.first())
            .copied()
            .unwrap_or("png")
    }
}

/// The animated pictures: a GIF, an animated PNG or an animated WebP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Animated {
    Gif,
    Apng,
    WebP,
}

impl Animated {
    /// The kind a File command exports.
    #[must_use]
    pub(crate) fn of_command(command: &str) -> Option<Self> {
        match command {
            "file.export.gif" => Some(Self::Gif),
            "file.export.apng" => Some(Self::Apng),
            "file.export.webp_animation" => Some(Self::WebP),
            _ => None,
        }
    }

    /// The file's extension.
    #[must_use]
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Gif => "gif",
            Self::Apng => "png",
            Self::WebP => "webp",
        }
    }
}

/// Animated GIF, Animated Sticker (APNG) and Animated WebP.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AnimatedForm {
    /// Which picture.
    pub kind: Animated,
    /// Its width and height (pixels).
    pub size: [u32; 2],
    /// The picture's own size, for keeping the shape.
    pub source: [u32; 2],
    /// How many times it plays; 0 for ever (GIF only).
    pub loops: u32,
    /// The frames written.
    pub range: Range,
    /// Frames a second (read from the timeline, shown only).
    pub rate: Rate,
    /// Seen through the 2D camera folders.
    pub camera: bool,
    /// Dithered, so smooth shading shows as dots instead of bands (GIF
    /// only).
    pub dither: bool,
    /// Made a whole number of times larger, each pixel a block.
    pub hard: bool,
    /// The timeline's tags, to choose the frames of one.
    pub tags: Vec<Tag>,
}

/// The most a picture of a sequence is enlarged, in percent.
pub(crate) const MOST_PERCENT: u32 = 1600;

/// Whether a picture is as small as pixel art, which is enlarged without
/// softening it.
pub(crate) fn is_small([width, height]: [u32; 2]) -> bool {
    width.max(height) <= 512
}

impl AnimatedForm {
    /// Sets the width, keeping the shape.
    pub(crate) fn set_width(&mut self, width: u32) {
        self.size[0] = width.max(1);
        if self.source[0] > 0 {
            self.size[1] = ((u64::from(self.size[0]) * u64::from(self.source[1]))
                / u64::from(self.source[0]))
            .max(1) as u32;
        }
    }
}

/// Export Animation Cels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CelsForm {
    pub archive: bool,
    /// The canvas the settings were opened for.
    pub picture: EntityId,
    pub output: Option<anim::setup::OutputFrame>,
    /// Use the output rectangle instead of the full drawing area.
    pub crop: bool,
    /// Number distinct cels in timeline order within each folder.
    pub numbered: bool,
    /// The index of the format in `sue_io::PICTURE_SAVE_TYPES`.
    pub format: usize,
    /// Each animation folder's cels go in a folder of its own.
    pub per_folder: bool,
}

impl CelsForm {
    pub fn new(arena: &Arena, picture: EntityId) -> Self {
        Self {
            archive: archive_required(),
            picture,
            output: anim::setup::OutputFrame::of(arena, picture),
            crop: false,
            numbered: false,
            format: 0,
            per_folder: true,
        }
    }

    pub fn extension(&self) -> &'static str {
        sue_io::PICTURE_SAVE_TYPES
            .get(self.format)
            .and_then(|(_, extensions)| extensions.first())
            .copied()
            .unwrap_or("png")
    }
}

/// Reject path separators and reserved characters even on systems where
/// they would be legal. A ZIP may be extracted on another system.
pub(super) fn valid_component(text: &str) -> bool {
    !text
        .chars()
        .any(|ch| ch.is_control() || r#"\/:*?"<>|"#.contains(ch))
}

/// Audio Clip Settings: what changes about one audio clip's sound.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AudioClipForm {
    pub lips: super::lip_cues::LipCues,
    /// The picture and clip settings the dialog opened on.
    pub picture: EntityId,
    pub signature: u64,
    /// The audio track, and the clip on it by its id.
    pub track: usize,
    pub clip: u64,
    /// How loud it plays, in decibels (the clip's volume).
    pub volume_db: f64,
    /// Seconds cut from the start.
    pub cut_start: f64,
    /// Seconds cut from the end.
    pub cut_end: f64,
    /// Seconds of fade in.
    pub fade_in: f64,
    /// Seconds of fade out.
    pub fade_out: f64,
    /// Original recording length in seconds, before either cut.
    pub seconds: f64,
}

impl AudioClipForm {
    /// The quietest volume a clip is set to, in decibels; a clip plays at
    /// most twice as loud (about +6 dB).
    pub(crate) const QUIETEST_DB: f64 = -60.0;
    /// The loudest volume, in decibels.
    pub(crate) const LOUDEST_DB: f64 = 6.0;

    /// A volume (a factor, 0 to 2) in decibels.
    #[must_use]
    pub(crate) fn decibels(volume: f32) -> f64 {
        if volume <= 0.0 {
            Self::QUIETEST_DB
        } else {
            (20.0 * f64::from(volume).log10()).clamp(Self::QUIETEST_DB, Self::LOUDEST_DB)
        }
    }

    /// A volume in decibels as a factor; the quietest is silence.
    #[must_use]
    pub(crate) fn factor(decibels: f64) -> f32 {
        if decibels <= Self::QUIETEST_DB {
            0.0
        } else {
            10_f64.powf(decibels / 20.0).clamp(0.0, 2.0) as f32
        }
    }

    /// Change this one clip. Leaving a field untouched must not round a
    /// precise gain or a time imported from another studio.
    pub(crate) fn apply(&self, clip: &mut sue_model::Clip, pcm: &sue_core::PCMFloat1D) -> bool {
        let cuts = [self.cut_start, self.cut_end];
        let fades = [self.fade_in, self.fade_out];
        if (cuts != anim::audio::Window::new(clip, pcm).cuts() || fades != anim::audio::fades(clip))
            && !anim::audio::set_timing(clip, pcm, cuts, fades)
        {
            return false;
        }
        if self.volume_db != Self::decibels(anim::volume_of(clip)) {
            anim::audio::set_volume(clip, Self::factor(self.volume_db));
        }
        true
    }
}

/// A named track label: the track, the frame (from 0), its name and how
/// many frames it covers when Range is ticked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrackNoteForm {
    /// The track it goes on.
    pub track: usize,
    /// The frame, from 0.
    pub frame: u32,
    /// The name; empty takes the label away.
    pub name: String,
    /// Whether it covers more than its frame.
    pub range: bool,
    /// How many frames it covers when `range` is on.
    pub frames: u32,
}

/// Assign Multiple Cels: the cels a folder's track shows one after
/// another from a frame, each for some frames, some times over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AssignManyForm {
    /// The animation folder's track.
    pub track: usize,
    /// The folder's name, for the help line.
    pub folder: String,
    /// The folder's cels' names, in the Layer palette's order from the
    /// bottom.
    pub known: Vec<String>,
    /// The cels as typed: names split by commas or spaces, `1-6` a run.
    pub cels: String,
    /// The first frame, from 0.
    pub start: u32,
    /// How many frames each cel shows.
    pub each: u32,
    /// How many times the run goes.
    pub times: u32,
}

/// A timeline label: the frame (from 0) and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LabelForm {
    /// The frame, from 0.
    pub frame: u32,
    /// The name; empty takes the label away.
    pub name: String,
}

/// The selection that the repeat dialog describes, frozen until OK.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RepeatForm {
    pub picture: EntityId,
    pub revision: u64,
    pub length: u32,
    pub selection: anim::editing::Selection,
    pub cycle: anim::editing::range::Cycle,
}

/// Insert Frame: how many frames go in after the frame shown, on which
/// tracks, and whether the cel showing there is split around them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InsertForm {
    /// The frame they go in after, from 0.
    pub frame: u32,
    /// How many.
    pub count: u32,
    /// Only on the tracks picked (the frame's track when none is).
    pub selected_only: bool,
    /// The cel showing at the frame shows again after the new frames,
    /// which stay blank, instead of being held through them.
    pub split: bool,
    /// The Timeline palette shows the result while the dialog is open.
    pub preview: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_covers_the_frames_it_names_and_stays_on_the_timeline() {
        assert_eq!(Range::All.frames(24, (0, 23)), 0..24);
        assert_eq!(Range::Played.frames(24, (4, 9)), 4..10);
        assert_eq!(Range::Frames(3, 5).frames(24, (0, 23)), 2..5);
        assert_eq!(Range::Frames(30, 40).frames(24, (0, 23)), 23..24);
        assert_eq!(Range::Frames(5, 2).frames(24, (0, 23)), 4..5);
    }

    #[test]
    fn staged_pickers_get_one_archive_and_a_prefix_never_selects_a_folder() {
        use sue_platform::OsFamily;
        for os in [OsFamily::Web, OsFamily::Android, OsFamily::Ios] {
            assert!(single_file_picker(os));
        }
        for os in [OsFamily::Windows, OsFamily::MacOs, OsFamily::Linux] {
            assert!(!single_file_picker(os));
        }
        let mut form = SequenceForm::default();
        for bad in ["../other/", r"..\other\", "/root", "C:other", "a\nb", "x*"] {
            form.prefix = bad.into();
            assert!(!form.valid_prefix(), "{bad:?}");
        }
        form.prefix = "歩行 2_".into();
        assert!(form.valid_prefix());
    }

    #[test]
    fn a_sequence_is_named_by_prefix_number_and_digits() {
        let mut form = SequenceForm::default();
        assert_eq!(form.file_name("Walk", 1, "png"), "Walk-0001.png");
        form.prefix = "take_".to_owned();
        form.first_number = 10;
        form.digits = 2;
        assert_eq!(form.file_name("Walk", 10, "jpg"), "take_10.jpg");
        assert_eq!(form.file_name("Walk", 100, "jpg"), "take_100.jpg");
    }

    #[test]
    fn sequence_samples_at_output_times_and_rounds_only_the_duration() {
        let rate = Rate::new(12, 1);
        let indices = |n, fps| {
            sequence_frame_indices(n, rate, Some(fps))
                .unwrap()
                .collect::<Vec<_>>()
        };
        let order = indices(24, 30);
        assert_eq!(order.len(), 60);
        assert_eq!(&order[..10], &[0, 0, 0, 1, 1, 2, 2, 2, 3, 3]);
        assert_eq!(order[59], 23);
        assert_eq!(indices(5, 15), [0, 0, 1, 2, 3, 4]);
        assert_eq!(indices(3, 6), [0, 2]);
        assert_eq!(indices(1, 1), [0]);
        assert!(indices(0, 30).is_empty());
        let native = sequence_frame_indices(30_000, Rate::FPS_29_97, None).unwrap();
        assert!(native.eq(0..30_000));
        let mut ntsc = sequence_frame_indices(30_000, Rate::FPS_29_97, Some(30)).unwrap();
        assert_eq!(ntsc.len(), 30_030);
        assert_eq!(ntsc.nth(1000), Some(999));
        assert_eq!(ntsc.next(), Some(1000));
    }

    #[test]
    fn exact_sequence_settings_resample_long_cuts_and_restore_matching_rate() {
        let mut form = SequenceForm {
            source_rate: Rate::FPS_24,
            rate: Some(Rate::FPS_23_976),
            archive: false,
            ..Default::default()
        };
        let mut sampled = form.indices(100_000, form.source_rate).unwrap();
        assert_eq!(sampled.len(), 99_900);
        assert_eq!(sampled.nth(1000), Some(1001));
        assert_eq!(sampled.last(), Some(99_998));
        form.rate = Some(Rate::new(121, 5));
        assert_eq!(form.indices(120, form.source_rate).unwrap().len(), 121);
        form.rate = None;
        assert!(
            form.indices(100_000, form.source_rate)
                .unwrap()
                .eq(0..100_000)
        );
    }

    #[test]
    fn sequence_limits_count_the_requested_files_before_rendering() {
        let rate = Rate::new(1, 1);
        assert_eq!(
            sequence_frame_indices(1000, rate, Some(100)).unwrap().len(),
            100_000
        );
        assert!(sequence_frame_indices(1001, rate, Some(100)).is_none());
        assert!(sequence_frame_indices(1, rate, Some(0)).is_none());
        assert!(sequence_frame_indices(1, rate, Some(241)).is_none());
        assert!(sequence_frame_indices(u32::MAX, Rate::new(1, u32::MAX), Some(240)).is_none());
        let mut form = SequenceForm {
            rate: Some(Rate::new(2, 1)),
            archive: true,
            ..Default::default()
        };
        assert_eq!(form.indices(32_767, rate).unwrap().len(), 65_534);
        assert!(form.indices(32_768, rate).is_err());
        form.archive = false;
        assert_eq!(form.indices(32_768, rate).unwrap().len(), 65_536);
        form.first_number = u32::MAX;
        assert!(form.indices(1, rate).is_err());
    }

    #[test]
    fn decibels_and_factors_turn_into_each_other() {
        assert!((AudioClipForm::decibels(1.0)).abs() < 1e-9);
        assert!((AudioClipForm::decibels(0.5) + 6.0206).abs() < 1e-3);
        assert_eq!(AudioClipForm::decibels(0.0), AudioClipForm::QUIETEST_DB);
        assert!((AudioClipForm::factor(-6.0206) - 0.5).abs() < 1e-4);
        assert_eq!(AudioClipForm::factor(AudioClipForm::QUIETEST_DB), 0.0);
        assert!(AudioClipForm::factor(12.0) <= 2.0);
    }

    #[test]
    fn a_movie_keeps_its_shape_when_one_side_changes() {
        let mut form = MovieForm {
            formats: vec![MovieFormat::MjpegAvi],
            format: 0,
            size: [1920, 1080],
            source: [1920, 1080],
            keep_shape: true,
            source_rate: Rate::FPS_24,
            rate: Rate::FPS_24,
            quality: MovieQuality::Normal,
            camera: true,
            sound: true,
            has_sound: true,
            range: Range::All,
        };
        form.set_width(1280);
        assert_eq!(form.size, [1280, 720]);
        form.keep_shape = false;
        form.set_height(500);
        assert_eq!(form.size, [1280, 500]);
        assert_eq!(
            form.settings().sound,
            Some(sue_io::MovieSound {
                rate: anim::MIX_RATE,
                channels: 2
            })
        );
        form.sound = false;
        assert!(form.settings().sound.is_none());
        form.sound = true;
        form.has_sound = false;
        assert!(form.settings().sound.is_none());
    }
}
