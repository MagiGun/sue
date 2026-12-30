//! Animation sound edits live on the clip. Playback, scrubbing, the
//! waveform and exports all read the same part of the original recording.

use std::borrow::Cow;
use std::ops::Range;

use sue_core::{PCMFloat1D, Time, Value};
use sue_model::Clip;

use super::{MIX_RATE, VOLUME};

pub mod clips;
pub mod effects;
mod limit;
pub mod mix;
mod rack;

pub(super) use limit::limited;
use mix::{At, Fader, Group, Strip};
use rack::Rack;

const FADES: [&str; 2] = ["audio.fade_in", "audio.fade_out"];
// Where in the recording a fade in starts and a fade out ends, for a clip
// that was cut in the middle of one. Both halves then share the ramp.
// Without it a fade starts at its end of the clip.
const RAMPS: [&str; 2] = ["audio.fade_in_from", "audio.fade_out_to"];

/// Complete sample frames before a video frame at this rational rate.
/// Use the absolute frame at both ends of a cut to avoid rounding drift.
#[must_use]
pub fn sample_at(frame: u32, rate: sue_core::Rate) -> u64 {
    let count = u128::from(frame) * u128::from(MIX_RATE) * u128::from(rate.denominator());
    u64::try_from(count / u128::from(rate.numerator())).unwrap_or(u64::MAX)
}

fn ramp(clip: &Clip, side: usize) -> Option<Time> {
    match clip.properties.get(RAMPS[side]) {
        Some(Value::Time(at)) => Some(*at),
        _ => None,
    }
}

fn lengths(clip: &Clip) -> [f64; 2] {
    FADES.map(|key| {
        clip.properties
            .get(key)
            .and_then(Value::as_f64)
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or_default()
    })
}

/// Fade lengths in seconds, measured from the cut edges.
#[must_use]
pub fn fades(clip: &Clip) -> [f64; 2] {
    let [rise, fall] = lengths(clip);
    let span = clip.duration.seconds();
    [
        ramp(clip, 0).map_or(rise, |from| {
            ((from - clip.source_in).seconds() + rise).clamp(0.0, span)
        }),
        ramp(clip, 1).map_or(fall, |to| {
            ((clip.source_in + clip.duration - to).seconds() + fall).clamp(0.0, span)
        }),
    ]
}

/// The fades with everything about them that is heard or drawn, to tell
/// one state of a clip from another.
#[must_use]
pub fn fade_key(clip: &Clip) -> ([u64; 2], [Option<Time>; 2]) {
    (
        lengths(clip).map(f64::to_bits),
        [0, 1].map(|side| ramp(clip, side)),
    )
}

/// Change the gain of just this use of the recording.
pub fn set_volume(clip: &mut Clip, volume: f32) {
    if !volume.is_finite() || (volume - 1.0).abs() < 1e-6 {
        clip.properties.remove(VOLUME);
    } else {
        clip.properties
            .set(VOLUME, f64::from(volume.clamp(0.0, 2.0)));
    }
}

/// Apply absolute cuts from the original ends and fades from the new
/// ends, all in seconds. Reject empty or invalid edits without changing
/// the clip. The clip stays at the same place on the timeline.
#[must_use]
pub fn set_timing(clip: &mut Clip, pcm: &PCMFloat1D, cuts: [f64; 2], ramps: [f64; 2]) -> bool {
    if cuts
        .into_iter()
        .chain(ramps)
        .any(|v| !v.is_finite() || v < 0.0)
    {
        return false;
    }
    let rate = pcm.sample_rate();
    let [head, tail] = cuts.map(|seconds| frames_at(seconds, rate));
    let left = pcm.frames().saturating_sub(head).saturating_sub(tail);
    if left == 0 {
        return false;
    }
    let shown = fades(clip);
    let kept = Window::new(clip, pcm).cuts();
    clip.source_in = Time::from_samples(head as i64, rate);
    clip.duration = Time::from_samples(left as i64, rate);
    for side in 0..2 {
        // The rest of a ramp that was cut through stays as it is until
        // its own end or length changes.
        if ramp(clip, side).is_some() && ramps[side] == shown[side] && cuts[side] == kept[side] {
            continue;
        }
        clip.properties.remove(RAMPS[side]);
        if ramps[side] == 0.0 {
            clip.properties.remove(FADES[side]);
        } else {
            clip.properties
                .set(FADES[side], ramps[side].min(pcm.duration_seconds()));
        }
    }
    true
}

// Time is rounded to a whole flick. Round back to the nearest source
// sample so repeated edits also keep their bounds at unusual rates.
fn frames_at(seconds: f64, rate: u32) -> usize {
    (seconds * f64::from(rate)).round() as usize
}

/// A borrowed view of one clip, in source sample frames. It includes the
/// fades. Volume stays separate because file formats may carry it live.
#[derive(Clone, Copy)]
pub struct Window<'a> {
    pcm: &'a PCMFloat1D,
    trim: Trim,
}

#[derive(Clone, Copy, PartialEq)]
struct Trim {
    first: usize,
    frames: usize,
    // In sample frames of the recording: where the fade in starts and
    // how long it is, where the fade out ends and how long it is.
    rise: (usize, usize),
    fall: (usize, usize),
    // The mix sample on which the recording's own first sample would
    // play. Cutting a clip never moves it, so both halves read the same
    // recording at the same instants as the whole did.
    zero: i64,
    // The mix sample the clip itself starts on.
    start: i64,
}

impl<'a> Window<'a> {
    /// Intersect the clip's bounds with the recording, even when another
    /// studio has shortened that recording since this clip was placed.
    #[must_use]
    pub fn new(clip: &Clip, pcm: &'a PCMFloat1D) -> Self {
        let rate = pcm.sample_rate();
        let first = frames_at(clip.source_in.seconds(), rate).min(pcm.frames());
        let frames = frames_at(clip.duration.seconds(), rate).min(pcm.frames() - first);
        let [rise, fall] = lengths(clip).map(|s| frames_at(s, rate));
        let sample = |at: Time| frames_at(at.seconds(), rate);
        Self {
            pcm,
            trim: Trim {
                first,
                frames,
                rise: ramp(clip, 0).map_or((first, rise.min(frames)), |at| (sample(at), rise)),
                fall: ramp(clip, 1)
                    .map_or((first + frames, fall.min(frames)), |at| (sample(at), fall)),
                zero: (clip.start - clip.source_in).sample(MIX_RATE),
                start: clip.start.sample(MIX_RATE),
            },
        }
    }

    /// The whole recording, to draw it once for all its clips.
    #[must_use]
    pub fn whole(pcm: &'a PCMFloat1D) -> Self {
        let frames = pcm.frames();
        Self {
            pcm,
            trim: Trim {
                first: 0,
                frames,
                rise: (0, 0),
                fall: (frames, 0),
                zero: 0,
                start: 0,
            },
        }
    }

    /// The two cuts, in seconds of original audio.
    #[must_use]
    pub fn cuts(self) -> [f64; 2] {
        [
            self.trim.first,
            self.pcm.frames() - self.trim.first - self.trim.frames,
        ]
        .map(|n| n as f64 / f64::from(self.pcm.sample_rate()))
    }

    /// Number of source sample frames that play.
    #[must_use]
    pub fn frames(self) -> usize {
        self.trim.frames
    }

    fn channels(self) -> usize {
        usize::from(self.pcm.channels())
    }

    fn samples(self) -> &'a [f32] {
        let channels = self.channels();
        &self.pcm.samples()
            [self.trim.first * channels..(self.trim.first + self.trim.frames) * channels]
    }

    /// The first sample frame of the recording that plays.
    #[must_use]
    pub fn first(self) -> usize {
        self.trim.first
    }

    /// A linear ramp reaches silence on its outermost sample, including
    /// a one-sample fade. When the two ramps overlap both apply. `frame`
    /// counts from the start of the recording.
    fn level(self, frame: usize) -> f32 {
        let mut gain = 1.0;
        let mut apply = |passed: usize, count: usize| {
            if passed < count {
                gain *= passed as f32 / (count - 1).max(1) as f32;
            }
        };
        let (from, count) = self.trim.rise;
        apply(frame.saturating_sub(from), count);
        let (to, count) = self.trim.fall;
        apply(to.saturating_sub(frame + 1), count);
        gain
    }

    /// No fade touches this clip-relative range.
    #[must_use]
    pub fn steady(self, range: Range<usize>) -> bool {
        let (from, rise) = self.trim.rise;
        let (to, fall) = self.trim.fall;
        self.trim.first + range.start >= from.saturating_add(rise)
            && self.trim.first + range.end <= to.saturating_sub(fall)
    }

    /// The largest absolute sample in a clip-relative range, all channels.
    #[must_use]
    pub fn peak(self, range: Range<usize>) -> f32 {
        let end = range.end.min(self.trim.frames);
        let first = range.start.min(end);
        let channels = self.channels();
        let samples = &self.samples()[first * channels..end * channels];
        let peak = |frame: &[f32]| frame.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
        if self.steady(first..end) {
            return peak(samples);
        }
        samples
            .chunks_exact(channels)
            .enumerate()
            .map(|(index, frame)| peak(frame) * self.level(self.trim.first + first + index))
            .fold(0.0, f32::max)
    }

    /// Source-rate sound for formats without editable cuts or fades.
    /// A whole, unaltered sound is passed through by reference.
    #[must_use]
    pub fn rendered(self) -> Option<Cow<'a, PCMFloat1D>> {
        if self.trim.frames == 0 {
            return None;
        }
        if self.trim.frames == self.pcm.frames() && self.steady(0..self.trim.frames) {
            return Some(Cow::Borrowed(self.pcm));
        }
        let mut out = Vec::with_capacity(self.samples().len());
        for (frame, values) in self.samples().chunks_exact(self.channels()).enumerate() {
            let gain = self.level(self.trim.first + frame);
            out.extend(values.iter().map(|sample| sample * gain));
        }
        PCMFloat1D::new(self.pcm.sample_rate(), self.pcm.channels(), out)
            .ok()
            .map(Cow::Owned)
    }

    /// The mix samples `clip` plays on. A clip that runs to the end of
    /// its recording plays all of it. Any other stops where a clip that
    /// starts at that time would begin.
    fn plays(self, clip: &Clip) -> Range<u64> {
        let end = if self.trim.first + self.trim.frames == self.pcm.frames() {
            let frames = self.pcm.frames() as f64 * f64::from(MIX_RATE);
            self.trim.zero + (frames / f64::from(self.pcm.sample_rate())).ceil() as i64
        } else {
            clip.end().sample(MIX_RATE)
        };
        let start = clip.start.sample(MIX_RATE).max(0);
        start as u64..end.max(start) as u64
    }

    /// How many of the clip's sample frames play before this mix sample.
    /// None do before the clip starts, also when the cut fell between two
    /// samples of the recording.
    #[must_use]
    pub fn before(self, sample: u64) -> usize {
        if i128::from(sample) <= i128::from(self.trim.start) {
            return 0;
        }
        let passed = (i128::from(sample) - i128::from(self.trim.zero)).max(0) as u128;
        let frame = (passed * u128::from(self.pcm.sample_rate())).div_ceil(u128::from(MIX_RATE));
        usize::try_from(frame)
            .unwrap_or(usize::MAX)
            .saturating_sub(self.trim.first)
            .min(self.trim.frames)
    }

    /// Add the recording at sample frame `t`, between two samples in
    /// proportion. A cut picks when the recording is heard and not what
    /// it is made of, so the last instant before one still leans on the
    /// sample after it. That is what makes a cut inaudible.
    fn add(self, frame: &mut [f32], t: f64, volume: f32) {
        let samples = self.pcm.samples();
        let channels = self.channels();
        let last = self.pcm.frames() - 1;
        let first = (t as usize).min(last);
        let second = (first + 1).min(last);
        let fraction = (t - first as f64) as f32;
        let a = self.level(first);
        let b = self.level(second);
        for (channel, output) in frame.iter_mut().enumerate() {
            let channel = channel.min(channels - 1);
            let left = samples[first * channels + channel] * a;
            let right = samples[second * channels + channel] * b;
            *output += (left + (right - left) * fraction) * volume;
        }
    }
}

struct Placed {
    pcm: PCMFloat1D,
    trim: Trim,
    start: u64,
    end: u64,
    // Latest end of any clip up to and including this one on its track.
    // This stays monotonic even when a shorter clip lies inside another.
    through: u64,
    ratio: f64,
    volume: f32,
}

impl Placed {
    fn sound(&self) -> Window<'_> {
        Window {
            pcm: &self.pcm,
            trim: self.trim,
        }
    }

    /// Both play the same samples. Recordings share their buffer until
    /// one of them changes.
    fn same(&self, other: &Self) -> bool {
        let sound = |clip: &Self| {
            let samples = clip.pcm.samples();
            (samples.as_ptr(), samples.len(), clip.pcm.channels())
        };
        sound(self) == sound(other)
            && self.trim == other.trim
            && (self.start, self.end) == (other.start, other.end)
            && (self.ratio, self.volume) == (other.ratio, other.volume)
    }
}

/// What a strip does to its sound: its effects, then its fader.
struct Bus {
    rack: Option<Rack>,
    fader: Fader,
}

impl Bus {
    /// It changes nothing.
    fn open(&self) -> bool {
        self.rack.is_none() && self.fader.open()
    }

    fn same(&self, other: &Self) -> bool {
        let effects = |bus: &Self| bus.rack.as_ref().map(Rack::effects);
        effects(self) == effects(other) && self.fader == other.fader
    }

    /// How long after its input its sound is nothing at all.
    fn over(&self) -> u64 {
        self.rack.as_ref().map_or(0, Rack::over)
    }

    fn tail(&self) -> u64 {
        self.rack.as_ref().map_or(0, Rack::tail)
    }

    fn reads(&self) -> u64 {
        self.rack.as_ref().map_or(0, Rack::reads)
    }
}

struct Lane {
    // Its place among the tracks of the timeline.
    track: usize,
    group: Option<Group>,
    bus: Bus,
    clips: Vec<Placed>,
}

impl Lane {
    /// Seek into the sorted clips, preserving the original order of
    /// summation where they overlap. No allocation on the render path.
    fn active(&self, range: Range<u64>) -> impl Iterator<Item = &Placed> {
        let (from, to) = (range.start, range.end);
        let first = self.clips.partition_point(|clip| clip.through <= from);
        self.clips[first..]
            .iter()
            .take_while(move |clip| clip.start < to)
            .filter(move |clip| clip.volume > 0.0 && clip.end > from)
    }

    /// Something of it is left in this range, `after` a clip ended.
    fn sounds(&self, range: &Range<u64>, after: u64) -> bool {
        self.active(range.start.saturating_sub(after)..range.end)
            .next()
            .is_some()
    }

    /// Add what plays of the track, before its effects and its fader, to
    /// a stereo block.
    /// Evaluate a mapped sample at the original recording rate to avoid a
    /// second resampling pass or a temporary mix of the whole cut.
    fn add(&self, at: At<'_>, range: Range<u64>, out: &mut [f32]) {
        for clip in self.active(range.clone()) {
            let sound = clip.sound();
            if let At::From(first) = at {
                let from = first.max(clip.start);
                let until = range.end.min(clip.end);
                let block = &mut out[(from - first) as usize * 2..(until - first) as usize * 2];
                for (i, frame) in block.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let t = ((from as i64 + i as i64) - clip.trim.zero) as f64 * clip.ratio;
                    sound.add(frame, t, clip.volume);
                }
                continue;
            }
            let (start, end) = (clip.start as f64, clip.end as f64);
            for (i, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let at = at.sample(i);
                if (start..end).contains(&at) {
                    let t = (at - clip.trim.zero as f64) * clip.ratio;
                    sound.add(frame, t, clip.volume);
                }
            }
        }
    }
}

/// The files a mix can be written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stem {
    /// What goes through one group, as loud as it is in the full mix.
    Group(Group),
    /// Everything.
    Master,
}

/// The loudest samples of a stretch, left and right, after each strip's
/// fader. Master is measured before its safety limiter: above 1 the mix
/// is overloaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peaks {
    /// The tracks that play, by their place in the timeline.
    pub tracks: Vec<(usize, [f32; 2])>,
    /// Dialogue, Music and Effects.
    pub groups: [[f32; 2]; 3],
    /// The whole mix.
    pub master: [f32; 2],
}

impl Peaks {
    /// The peaks of `strip`, silent when it is not in the mix.
    #[must_use]
    pub fn of(&self, strip: Strip) -> [f32; 2] {
        match strip {
            Strip::Track(track) => self
                .tracks
                .iter()
                .find(|(index, _)| *index == track)
                .map_or([0.0; 2], |(_, peak)| *peak),
            Strip::Group(group) => self.groups[group as usize],
            Strip::Master => self.master,
        }
    }
}

fn louder(peak: &mut [f32; 2], block: &[f32]) {
    for frame in block.as_chunks::<2>().0 {
        for side in 0..2 {
            peak[side] = peak[side].max(frame[side].abs());
        }
    }
}

const BLOCK: usize = effects::BLOCK;

/// A snapshot of the sounds that are heard, sharing the recordings'
/// sample buffers, with the mixer's faders and effects. The one place
/// where the sound of a timeline is mixed. A live transport can retain it
/// across ticks without borrowing the arena or producing a complete
/// timeline-sized recording.
pub struct Mixer {
    tracks: Vec<Lane>,
    groups: [Bus; 3],
    master: Bus,
    // Master's effects on the file of one group alone. Its Compressor
    // follows the full mix there, so the files still add up to it.
    stems: [Option<Rack>; 3],
    // No fader is moved and no effect is on: the clips are summed as they
    // are.
    open: bool,
}

impl Mixer {
    /// Gather enabled clips on the tracks that are heard once. Each keeps
    /// its own source window, fades and gain, even if a recording appears
    /// twice.
    #[must_use]
    pub fn new(arena: &sue_core::Arena, sequence: &sue_model::Sequence) -> Self {
        Self::held(arena, sequence, None)
    }

    /// As [`Self::new`], with one fader, dial or effect held at a value
    /// that is not kept yet.
    #[must_use]
    pub fn held(
        arena: &sue_core::Arena,
        sequence: &sue_model::Sequence,
        held: Option<(Strip, &str, f64)>,
    ) -> Self {
        // `after` is how far back the strips behind this one read.
        let bus = |strip: Strip, after: u64| {
            let mut fader = Fader::new(arena, sequence, strip);
            let mut effects = strip.effects(sequence);
            if let Some((held, channel, value)) = held
                && held == strip
                && !effects.set(channel, value)
            {
                fader.hold(channel, value);
            }
            let rack = Rack::new(effects, after);
            Bus { rack, fader }
        };
        let master = bus(Strip::Master, 0);
        let stems = [(); 3].map(|()| {
            let rack = master.rack.as_ref()?;
            Rack::new(rack.effects(), 0).map(Rack::listening)
        });
        let groups = Group::ALL.map(|group| bus(Strip::Group(group), master.reads()));
        let mut tracks = Vec::new();
        for index in super::audio_tracks(sequence) {
            let track = &sequence.tracks[index];
            let group = Group::of(sequence, index);
            let behind = group.map_or(0, |group| groups[group as usize].reads());
            let bus = bus(Strip::Track(index), behind + master.reads());
            if !Strip::Track(index).heard(sequence)
                || bus.fader.shut()
                || master.fader.shut()
                || group.is_some_and(|group| groups[group as usize].fader.shut())
            {
                continue;
            }
            let mut clips = Vec::new();
            let mut through = 0;
            for clip in track.clips().iter().filter(|clip| clip.enabled) {
                let Some(pcm) = arena
                    .get_by_id(clip.source)
                    .ok()
                    .and_then(|entity| entity.component(sue_core::ComponentKind::PCMFloat1D))
                    .and_then(|component| component.as_pcm())
                else {
                    continue;
                };
                let sound = Window::new(clip, pcm);
                if sound.frames() == 0 {
                    continue;
                }
                let Range { start, end } = sound.plays(clip);
                through = through.max(end);
                clips.push(Placed {
                    pcm: pcm.clone(),
                    trim: sound.trim,
                    start,
                    end,
                    through,
                    ratio: f64::from(pcm.sample_rate()) / f64::from(MIX_RATE),
                    volume: super::volume_of(clip),
                });
            }
            if !clips.is_empty() {
                tracks.push(Lane {
                    track: index,
                    group,
                    bus,
                    clips,
                });
            }
        }
        let open = master.open()
            && groups.iter().all(Bus::open)
            && tracks.iter().all(|lane| lane.bus.open());
        Self {
            tracks,
            groups,
            master,
            stems,
            open,
        }
    }

    /// Takes over what the effects of `old` worked out wherever a strip
    /// still hears and does the same, so that a fader that moves while it
    /// plays only costs the strips behind it.
    pub fn keep(&mut self, old: &Self) {
        fn share(new: &mut Bus, old: &Bus) {
            if let (Some(new), Some(old)) = (&mut new.rack, &old.rack) {
                new.share(old);
            }
        }
        let mut all = true;
        for group in [None].into_iter().chain(Group::ALL.map(Some)) {
            let mut before = old.tracks.iter().filter(|lane| lane.group == group);
            let mut same = true;
            for lane in self.tracks.iter_mut().filter(|lane| lane.group == group) {
                let heard = |was: &Lane| {
                    was.clips.len() == lane.clips.len()
                        && was.clips.iter().zip(&lane.clips).all(|(a, b)| a.same(b))
                };
                same &= before
                    .next()
                    .is_some_and(|was| heard(was) && was.bus.same(&lane.bus));
                // The clips may be the same while the fader is not.
                let was = old.tracks.iter().find(|was| was.track == lane.track);
                if let Some(was) = was.filter(|was| lane.bus.rack.is_some() && heard(was)) {
                    share(&mut lane.bus, &was.bus);
                }
            }
            same &= before.next().is_none();
            if let Some(group) = group {
                let (new, was) = (
                    &mut self.groups[group as usize],
                    &old.groups[group as usize],
                );
                if same {
                    share(new, was);
                }
                same &= new.same(was);
            }
            all &= same;
        }
        if all {
            share(&mut self.master, &old.master);
        }
    }

    fn bus(&self, group: Option<Group>) -> Option<&Bus> {
        group.map(|group| &self.groups[group as usize])
    }

    /// Exclusive output frame at the end of the last sound, a reverb's
    /// tail with it, or no sound.
    #[must_use]
    pub fn end(&self) -> Option<u64> {
        self.tracks
            .iter()
            .filter_map(|lane| Some(lane.clips.last()?.through + self.tail(lane)))
            .max()
    }

    /// How long after a clip nothing at all of it is left before Master.
    fn over(&self, lane: &Lane) -> u64 {
        lane.bus.over() + self.bus(lane.group).map_or(0, Bus::over)
    }

    /// How long the effects a track goes through sound on.
    fn tail(&self, lane: &Lane) -> u64 {
        lane.bus.tail() + self.bus(lane.group).map_or(0, Bus::tail) + self.master.tail()
    }

    /// True when a nonzero-gain clip, or what the effects make last of it,
    /// overlaps this half-open interval of stereo sample frames at
    /// [`MIX_RATE`].
    #[must_use]
    pub fn intersects(&self, range: Range<u64>) -> bool {
        !range.is_empty()
            && self
                .tracks
                .iter()
                .any(|lane| lane.sounds(&range, self.tail(lane)))
    }

    /// Fill an interleaved stereo block at [`MIX_RATE`]. Empty parts of
    /// the range are silent, including the tail beyond the final clip.
    pub fn render(&self, first: u64, out: &mut [f32]) {
        limited(first, out, |first, out| self.raw(first, out));
    }

    /// As [`Self::render`], one of the files of the mix. The groups add up
    /// to the full mix, but for tracks that go straight to Master.
    pub fn stem(&self, stem: Stem, first: u64, out: &mut [f32]) {
        limited(first, out, |first, out| self.raw_stem(stem, first, out));
    }

    fn raw_stem(&self, stem: Stem, first: u64, out: &mut [f32]) {
        let only = match stem {
            Stem::Group(group) => Some(group),
            Stem::Master => None,
        };
        out.fill(0.0);
        let end = first.saturating_add((out.len() / 2) as u64);
        self.sum(At::From(first), first..end, out, only, None);
    }

    /// The mix before its safety limiter.
    pub(super) fn raw(&self, first: u64, out: &mut [f32]) {
        self.raw_stem(Stem::Master, first, out);
    }

    /// The mix before its safety limiter, each sample from wherever the
    /// caller maps it to in the timeline. The run is monotonic.
    pub(super) fn mapped(&self, out: &mut [f32], position: impl Fn(usize) -> f64) {
        out.fill(0.0);
        if out.len() < 2 {
            return;
        }
        let (a, b) = (position(0), position(out.len() / 2 - 1));
        let range = a.min(b) as u64..(b.max(a) as u64).saturating_add(1);
        self.sum(At::Mapped(&position), range, out, None, None);
    }

    /// How loud each strip is over a stretch of the timeline.
    #[must_use]
    pub fn peaks(&self, range: Range<u64>) -> Peaks {
        let mut peaks = Peaks::default();
        let mut block = [0.0; BLOCK * 2];
        let mut at = range.start;
        while at < range.end {
            let frames = (range.end - at).min(BLOCK as u64) as usize;
            let out = &mut block[..frames * 2];
            out.fill(0.0);
            self.sum(
                At::From(at),
                at..at + frames as u64,
                out,
                None,
                Some(&mut peaks),
            );
            at += frames as u64;
        }
        peaks
    }

    /// Clips to tracks, tracks to groups, groups to Master, all in f32,
    /// added to a silent `out`.
    fn sum(
        &self,
        at: At<'_>,
        range: Range<u64>,
        out: &mut [f32],
        only: Option<Group>,
        mut peaks: Option<&mut Peaks>,
    ) {
        if self.open && peaks.is_none() {
            let lanes = self.tracks.iter();
            for lane in lanes.filter(|lane| only.is_none() || lane.group == only) {
                lane.add(at, range.clone(), out);
            }
            return;
        }
        // The file of one group goes through a rack of its own.
        let rack = match only {
            Some(group) => &self.stems[group as usize],
            None => &self.master.rack,
        };
        for (index, out) in out.chunks_mut(BLOCK * 2).enumerate() {
            let skip = index * BLOCK;
            let frames = out.len() / 2;
            let shifted = |i: usize| at.sample(skip + i);
            let (at, range) = match at {
                At::From(first) => {
                    let first = first.saturating_add(skip as u64);
                    (At::From(first), first..first.saturating_add(frames as u64))
                }
                At::Mapped(_) => (At::Mapped(&shifted), range.clone()),
            };
            match rack {
                Some(rack) => {
                    if peaks.is_some() {
                        // The strips before the effects, for their meters.
                        let mut before = [0.0; BLOCK * 2];
                        let before = &mut before[..out.len()];
                        self.groups(at, &range, before, only, peaks.as_deref_mut());
                    }
                    let left = self.tracks.iter().any(|lane| {
                        (only.is_none() || lane.group == only)
                            && lane.sounds(&range, self.over(lane) + rack.over())
                    });
                    if left {
                        rack.read(at, out, &mut |first, sound, full| {
                            let range = first..first.saturating_add(BLOCK as u64);
                            self.groups(At::From(first), &range, sound, only, None);
                            if let Some(full) = full {
                                self.groups(At::From(first), &range, full, None, None);
                            }
                        });
                    }
                }
                None => self.groups(at, &range, out, only, peaks.as_deref_mut()),
            }
            self.master.fader.apply(at, out);
            if let Some(peaks) = peaks.as_deref_mut() {
                louder(&mut peaks.master, out);
            }
        }
    }

    /// The input of Master, added to `out`: a block at most.
    fn groups(
        &self,
        at: At<'_>,
        range: &Range<u64>,
        out: &mut [f32],
        only: Option<Group>,
        mut peaks: Option<&mut Peaks>,
    ) {
        for group in [None]
            .into_iter()
            .chain(Group::ALL.map(Some))
            .filter(|group| only.is_none() || *group == only)
        {
            let mut lanes = self.tracks.iter().filter(|lane| lane.group == group);
            if !lanes.any(|lane| lane.sounds(range, self.over(lane))) {
                continue;
            }
            let bus = self.bus(group);
            let mut sum = [0.0; BLOCK * 2];
            let sum = &mut sum[..out.len()];
            match bus.and_then(|bus| bus.rack.as_ref()) {
                Some(rack) => {
                    if peaks.is_some() {
                        let mut before = [0.0; BLOCK * 2];
                        let before = &mut before[..out.len()];
                        self.lanes(group, at, range, before, peaks.as_deref_mut());
                    }
                    rack.read(at, sum, &mut |first, sound, _| {
                        let range = first..first.saturating_add(BLOCK as u64);
                        self.lanes(group, At::From(first), &range, sound, None);
                    });
                }
                None => self.lanes(group, at, range, sum, peaks.as_deref_mut()),
            }
            if let (Some(bus), Some(group)) = (bus, group) {
                bus.fader.apply(at, sum);
                if let Some(peaks) = peaks.as_deref_mut() {
                    louder(&mut peaks.groups[group as usize], sum);
                }
            }
            for (sum, value) in out.iter_mut().zip(sum) {
                *sum += *value;
            }
        }
    }

    /// The input of a group, added to `out`: a block at most.
    fn lanes(
        &self,
        group: Option<Group>,
        at: At<'_>,
        range: &Range<u64>,
        out: &mut [f32],
        mut peaks: Option<&mut Peaks>,
    ) {
        for lane in self.tracks.iter().filter(|lane| lane.group == group) {
            if !lane.sounds(range, lane.bus.over()) {
                continue;
            }
            let mut own = [0.0; BLOCK * 2];
            let own = &mut own[..out.len()];
            match &lane.bus.rack {
                Some(rack) => rack.read(at, own, &mut |first, sound, _| {
                    let range = first..first.saturating_add(BLOCK as u64);
                    lane.add(At::From(first), range, sound);
                }),
                None => lane.add(at, range.clone(), own),
            }
            lane.bus.fader.apply(at, own);
            if let Some(peaks) = peaks.as_deref_mut() {
                match peaks.tracks.iter_mut().find(|(i, _)| *i == lane.track) {
                    Some((_, peak)) => louder(peak, own),
                    None => {
                        let mut peak = [0.0; 2];
                        louder(&mut peak, own);
                        peaks.tracks.push((lane.track, peak));
                    }
                }
            }
            for (sum, value) in out.iter_mut().zip(own) {
                *sum += *value;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{self, AUDIO};
    use sue_core::{
        Arena, ComponentKind, ComponentRegistry, Entity, EntityId, Rate, SueFile, UndoStack,
    };
    use sue_model::{Sequence, SequenceEdit, Track};

    fn source(arena: &Arena, id: EntityId) -> &PCMFloat1D {
        arena
            .get_by_id(id)
            .unwrap()
            .component(ComponentKind::PCMFloat1D)
            .unwrap()
            .as_pcm()
            .unwrap()
    }

    #[test]
    fn indexed_mix_keeps_overlapping_cues_and_pinned_samples_after_source_changes() {
        let mut arena = Arena::new();
        let original = Entity::new(
            "Take",
            PCMFloat1D::new(MIX_RATE, 1, vec![0.25; 1024]).unwrap(),
        );
        let id = original.id();
        let handle = arena.insert(original);
        let mut sequence = Sequence::new(Rate::FPS_24, MIX_RATE);
        let mut track = Track::new("Timing", AUDIO);
        let time = |samples| Time::from_samples(samples, MIX_RATE);
        // The nested clip ends first. A seek past it must still find the long take.
        for (start, length) in [(0, 1024), (10, 4), (250, 11), (2000, 5)] {
            track.insert(Clip::new(id, time(start), time(length)));
        }
        sequence.tracks.push(track);
        let mixer = Mixer::new(&arena, &sequence);
        let old = source(&arena, id).samples().as_ptr();
        assert_eq!(mixer.tracks[0].clips[0].pcm.samples().as_ptr(), old);
        assert!(mixer.intersects(1023..1024));
        assert!(!mixer.intersects(1024..2000));
        assert!(mixer.intersects(1999..2001));
        let mut block = [0.0; 16];
        mixer.render(12, &mut block);
        assert_eq!(block[..4], [0.5; 4]);
        assert_eq!(block[4..], [0.25; 12]);
        mixer.mapped(&mut block, |index| (17 - index) as f64);
        assert_eq!(block[..8], [0.25; 8]);
        assert_eq!(block[8..], [0.5; 8]);

        let before = sue_core::shared_copies();
        arena
            .get_mut(handle)
            .unwrap()
            .component_mut(ComponentKind::PCMFloat1D)
            .unwrap()
            .as_pcm_mut()
            .unwrap()
            .samples_mut()
            .fill(-0.25);
        assert_eq!(sue_core::shared_copies(), before + 1);
        mixer.render(1018, &mut block);
        assert_eq!(block[..12], [0.25; 12]);
        assert_eq!(block[12..], [0.0; 4]);
        Mixer::new(&arena, &sequence).render(1018, &mut block);
        assert_eq!(block[..12], [-0.25; 12]);
    }

    #[test]
    fn audio_edits_share_the_recording_undo_redo_and_reset_after_reopening() {
        let mut arena = Arena::new();
        let picture = Entity::empty("Animation", sue_model::class::IMAGE);
        let id = picture.id();
        arena.insert(picture);
        let mut history = UndoStack::new();
        let sequence = Sequence::new(Rate::FPS_24, MIX_RATE);
        let original = [0.5, -0.25].repeat(12);
        let pcm = PCMFloat1D::new(MIX_RATE, 2, original.clone()).unwrap();
        let (edit, sound) = anim::add_audio(id, &sequence, "Tone", pcm, 0);
        history.apply(&mut arena, edit).unwrap();
        let revision = arena.get_by_id(sound).unwrap().revision();
        let mut before = anim::timeline(&arena, id).unwrap().clone();
        let mut second = before.tracks[0].clone();
        second.clips_mut()[0].start = Time::from_samples(16, MIX_RATE);
        before.tracks.push(second);
        history
            .apply(&mut arena, anim::set(id, before.clone(), "Reuse sound"))
            .unwrap();
        let mut after = before.clone();
        let clip = &mut after.tracks[0].clips_mut()[0];
        let sample = 1.0 / f64::from(MIX_RATE);
        assert!(set_timing(
            clip,
            source(&arena, sound),
            [2.0 * sample; 2],
            [3.0 * sample; 2]
        ));
        set_volume(clip, 0.5);
        let edit = SequenceEdit::between(id, "Trim and fade", &before, &after).unwrap();
        assert_eq!(edit.tracks_held(), 1);
        history.apply(&mut arena, edit).unwrap();
        let mix = anim::mix(&arena, anim::timeline(&arena, id).unwrap()).unwrap();
        assert_eq!(
            &mix.samples()[..6],
            &[0.0, 0.0, 0.125, -0.0625, 0.25, -0.125]
        );
        assert!(mix.samples()[14..32].iter().all(|&v| v == 0.0));
        assert_eq!(
            &mix.samples()[32..],
            original,
            "the other clip still plays in full"
        );
        history.undo(&mut arena).unwrap();
        assert_eq!(anim::timeline(&arena, id), Some(&before));
        history.redo(&mut arena).unwrap();
        assert_eq!(anim::timeline(&arena, id), Some(&after));
        assert_eq!(arena.get_by_id(sound).unwrap().revision(), revision);

        let mut file = SueFile::new();
        file.set_arena(&arena);
        let mut types = ComponentRegistry::new();
        sue_model::register(&mut types);
        let reopened = SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&types)
            .unwrap();
        let mut read = anim::timeline(&reopened, id).unwrap().clone();
        assert_eq!(read, after);
        assert_eq!(anim::mix(&reopened, &read).unwrap(), mix);
        let stored = source(&reopened, sound);
        assert_eq!(stored.samples(), original);
        let clip = &mut read.tracks[0].clips_mut()[0];
        assert!(set_timing(clip, stored, [0.0; 2], [0.0; 2]));
        set_volume(clip, 1.0);
        assert_eq!(
            read, before,
            "reset restores every sample without an undo history"
        );
    }

    #[test]
    fn audio_edits_resample_across_the_cuts_and_hold_the_last_sample_of_the_recording() {
        let mut arena = Arena::new();
        let pcm = PCMFloat1D::new(24_000, 1, vec![1.0, 0.25, 0.5, -1.0]).unwrap();
        let entity = Entity::new("Tone", pcm);
        let id = entity.id();
        arena.insert(entity);
        let mut clip = Clip::new(id, Time::ZERO, Time::SECOND);
        assert!(set_timing(
            &mut clip,
            source(&arena, id),
            [1.0 / 24_000.0; 2],
            [0.0; 2]
        ));
        let mut track = Track::new("Track", AUDIO);
        track.insert(clip);
        let mut sequence = Sequence::new(Rate::FPS_24, MIX_RATE);
        sequence.tracks.push(track);
        let expected = [0.25, 0.25, 0.375, 0.375, 0.5, 0.5, -0.25, -0.25];
        assert_eq!(anim::mix(&arena, &sequence).unwrap().samples(), &expected);
        assert_eq!(
            anim::scrub(&arena, &sequence, 0).unwrap().samples(),
            &expected
        );
        assert_eq!(
            anim::mix_range(&arena, &sequence, 1, 2).unwrap(),
            &expected[2..6]
        );
        assert!(
            anim::mix_range(&arena, &sequence, 4, 99)
                .unwrap()
                .is_empty()
        );
        let clip = &mut sequence.tracks[0].clips_mut()[0];
        assert!(set_timing(clip, source(&arena, id), [0.0; 2], [0.0; 2]));
        assert_eq!(
            anim::mix(&arena, &sequence).unwrap().samples()[12..],
            [-1.0; 4]
        );
        sequence.tracks[0].clips_mut()[0].enabled = false;
        assert!(anim::mix(&arena, &sequence).is_none());
    }

    #[test]
    fn audio_edits_are_absolute_and_invalid_cuts_change_nothing() {
        let pcm = PCMFloat1D::new(44_099, 1, vec![1.0; 19]).unwrap();
        let mut clip = Clip::new(EntityId::new(), Time::SECOND, Time::SECOND);
        let cuts = [8.0 / 44_099.0, 6.0 / 44_099.0];
        let ramps = [5.0 / 44_099.0; 2];
        assert!(set_timing(&mut clip, &pcm, cuts, ramps));
        let once = clip.clone();
        let window = Window::new(&clip, &pcm);
        assert_eq!(window.cuts(), cuts);
        assert_eq!(window.frames(), 5);
        assert_eq!(
            window.rendered().unwrap().samples(),
            &[0.0, 0.1875, 0.25, 0.1875, 0.0]
        );
        assert!(set_timing(&mut clip, &pcm, window.cuts(), ramps));
        for bad in [[1.0, 0.0], [0.0, f64::NAN], [-0.1, 0.0]] {
            assert!(!set_timing(&mut clip, &pcm, bad, [0.0; 2]));
        }
        assert_eq!(clip, once);
        let shortened = PCMFloat1D::new(44_099, 1, vec![0.5; 3]).unwrap();
        let empty = Window::new(&clip, &shortened);
        assert!(empty.rendered().is_none());
        assert_eq!(empty.peak(0..5), 0.0);
    }
}
