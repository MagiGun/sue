//! The audio transport every studio and tool shares (Sue Paint's
//! animation sound today). A clip plays an arena entity, or a decoded track
//! held in a [`Shared`] buffer (a mix made on the fly, which is not project
//! data); each tick feeds the platform sink's ring with the next slice of the
//! clip, resampled to the device rate (the ring is the device boundary,
//! like a texture upload for images). A generated source instead renders
//! only the stereo block the ring needs, on the producer's thread.

use std::sync::Arc;

use sue_core::{AssetHandle, ComponentKind, PCMFloat1D, Shared};
use sue_platform::AudioSink;

use crate::World;

/// Most device frames queued in one tick.
const FEED_CHUNK: usize = 16_384;

/// Device time that is left alone when the sound of a playing clip
/// changes: the system may take it from the queue at any moment.
const SETTLED: f64 = 0.04;

/// The decoded audio of `handle`.
#[must_use]
pub fn pcm_of(world: &World, handle: AssetHandle) -> Option<&PCMFloat1D> {
    world
        .arena
        .get(handle)
        .ok()?
        .component(ComponentKind::PCMFloat1D)?
        .as_pcm()
}

/// Up to `free` device frames from `pcm` starting at track frame `start`,
/// stopping at `end`, resampled linearly with channels mapped and `gain`
/// applied.
fn resample(
    pcm: &PCMFloat1D,
    start: f64,
    end: usize,
    ratio: f64,
    free: usize,
    channels_out: usize,
    gain: f32,
) -> Vec<f32> {
    let channels_in = usize::from(pcm.channels());
    let samples = pcm.samples();
    let end = end.min(pcm.frames());
    let mut out = Vec::with_capacity(free * channels_out);
    for frame in 0..free {
        let t = start + frame as f64 * ratio;
        if !(0.0..end as f64).contains(&t) {
            break;
        }
        let i0 = t.floor() as usize;
        // Hold the last frame for interpolation without taking a sample
        // from beyond the out point, even on a one-frame clip.
        let i1 = (i0 + 1).min(end - 1);
        let mix = (t - i0 as f64) as f32;
        let sample = |channel: usize| {
            let a = samples[i0 * channels_in + channel];
            let b = samples[i1 * channels_in + channel];
            (a + (b - a) * mix) * gain
        };
        for channel in 0..channels_out {
            out.push(match (channels_in, channels_out) {
                (1, _) if channel < 2 => sample(0),
                (_, 1) => (sample(0) + sample(1)) / 2.0,
                (inputs, _) if channel < inputs => sample(channel),
                _ => 0.0,
            });
        }
    }
    out
}

type Render = dyn Fn(&World, usize, &mut [f32]) -> bool + Send + Sync;

/// Where a clip's sound comes from.
#[derive(Clone)]
pub enum ClipSource {
    /// An audio entity in the arena.
    Entity(AssetHandle),
    /// A decoded track outside the arena, shared without copying.
    Stream(Shared<PCMFloat1D>),
    /// Interleaved stereo rendered on demand. The callback receives the
    /// first absolute source frame and the sample buffer to fill. It
    /// returns false when the source has gone away.
    Blocks {
        sample_rate: u32,
        render: Arc<Render>,
    },
}

impl PartialEq for ClipSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Entity(a), Self::Entity(b)) => a == b,
            (Self::Stream(a), Self::Stream(b)) => a == b,
            (
                Self::Blocks {
                    sample_rate: a,
                    render: left,
                },
                Self::Blocks {
                    sample_rate: b,
                    render: right,
                },
            ) => a == b && Arc::ptr_eq(left, right),
            _ => false,
        }
    }
}

impl std::fmt::Debug for ClipSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Entity(handle) => f.debug_tuple("Entity").field(handle).finish(),
            Self::Stream(pcm) => write!(f, "Stream({} frames)", pcm.frames()),
            Self::Blocks { sample_rate, .. } => write!(f, "Blocks({sample_rate} Hz)"),
        }
    }
}

impl ClipSource {
    /// The entity, if the sound comes from the arena.
    #[must_use]
    pub fn entity(&self) -> Option<AssetHandle> {
        match self {
            Self::Entity(handle) => Some(*handle),
            Self::Stream(_) | Self::Blocks { .. } => None,
        }
    }

    fn source<'w>(&'w self, world: &'w World) -> Option<Source<'w>> {
        match self {
            Self::Entity(handle) => Some(Source::Pcm(pcm_of(world, *handle)?)),
            Self::Stream(pcm) => Some(Source::Pcm(pcm)),
            Self::Blocks {
                sample_rate,
                render,
            } if *sample_rate > 0 => Some(Source::Blocks(*sample_rate, render.as_ref(), world)),
            Self::Blocks { .. } => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Pcm(&'a PCMFloat1D),
    Blocks(u32, &'a Render, &'a World),
}

impl Source<'_> {
    fn bounds(self, end: usize) -> (u32, usize) {
        match self {
            Self::Pcm(pcm) => (pcm.sample_rate(), end.min(pcm.frames())),
            Self::Blocks(rate, ..) => (rate, end),
        }
    }

    /// Limit both the device request and the source scratch space, even
    /// when downsampling. Include the adjacent source sample required for
    /// interpolation, without ever asking for a frame beyond the cut.
    fn samples(
        self,
        start: f64,
        end: usize,
        ratio: f64,
        free: usize,
        channels: usize,
        gain: f32,
    ) -> Option<Vec<f32>> {
        match self {
            Self::Pcm(pcm) => Some(resample(pcm, start, end, ratio, free, channels, gain)),
            Self::Blocks(rate, render, world) => {
                let first = start.floor() as usize;
                let offset = start.fract();
                let free = free.min((FEED_CHUNK as f64 / ratio).floor().max(1.0) as usize);
                let last = (offset + free.saturating_sub(1) as f64 * ratio).floor() as usize;
                let count = (last + 2).min(end.saturating_sub(first));
                let mut block = PCMFloat1D::silence(rate, 2, count).ok()?;
                if !render(world, first, block.samples_mut()) {
                    return None;
                }
                Some(resample(&block, offset, count, ratio, free, channels, gain))
            }
        }
    }
}

/// What is loaded into the transport.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// Where the sound comes from.
    pub source: ClipSource,
    /// First frame to play.
    pub start: usize,
    /// Frame to stop at.
    pub end: usize,
    /// Linear gain.
    pub gain: f32,
    /// Who started it, e.g. `"sue-paint"`.
    pub owner: String,
}

/// Plays one clip at a time through the platform sink.
#[derive(Debug, Default)]
pub struct Transport {
    clip: Option<Clip>,
    playing: bool,
    anchor_frame: f64,
    anchor_played: u64,
    // Accepted device frames since the last seek. Convert once from the
    // anchor so fractional resampling steps cannot accumulate drift.
    fed: u64,
    position: f64,
    last_played: u64,
}

impl Transport {
    /// Loads `clip` at its start, paused. What was queued is dropped.
    pub fn load(&mut self, clip: Clip, sink: Option<&mut (dyn AudioSink + 'static)>) {
        let start = clip.start as f64;
        self.clip = Some(clip);
        self.seek(start, sink);
    }

    /// The loaded clip.
    #[must_use]
    pub fn clip(&self) -> Option<&Clip> {
        self.clip.as_ref()
    }

    /// `true` while playing.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// `true` if `owner` loaded the clip and it plays.
    #[must_use]
    pub fn is_playing_for(&self, owner: &str) -> bool {
        self.playing && self.clip.as_ref().is_some_and(|clip| clip.owner == owner)
    }

    /// The track frame being heard.
    #[must_use]
    pub fn position(&self) -> f64 {
        self.position
    }

    /// Starts or pauses.
    pub fn set_playing(&mut self, playing: bool, sink: Option<&mut (dyn AudioSink + 'static)>) {
        self.playing = playing && self.clip.is_some();
        if let Some(sink) = sink {
            sink.set_playing(self.playing);
        }
    }

    /// The first source frame of the playing clip that can still sound
    /// different when its source does, without a gap or a jump. What is
    /// queued before it is about to be heard.
    #[must_use]
    pub fn unsettled(&self, sink: &(dyn AudioSink + 'static), rate: u32) -> f64 {
        let device = f64::from(sink.info().sample_rate.max(1));
        let settled = (device * SETTLED) as usize;
        let late = sink.queued_frames().saturating_sub(settled) as u64;
        self.anchor_frame + self.fed.saturating_sub(late) as f64 * f64::from(rate) / device
    }

    /// Renders what is queued from source frame `from` on once more, for
    /// a source that sounds different from there. `from` is one that
    /// [`Self::unsettled`] gave.
    pub fn requeue(&mut self, world: &World, sink: &mut (dyn AudioSink + 'static), from: f64) {
        let Some(clip) = self.clip.as_ref().filter(|_| self.playing) else {
            return;
        };
        let Some(source) = clip.source.source(world) else {
            return;
        };
        let (rate, end) = source.bounds(clip.end);
        let ratio = f64::from(rate) / f64::from(sink.info().sample_rate.max(1));
        let channels = usize::from(sink.info().channels.max(1));
        let first = ((from - self.anchor_frame) / ratio).round().max(0.0) as u64;
        let mut samples = Vec::new();
        let mut at = first;
        while at < self.fed {
            let count = usize::try_from(self.fed - at).unwrap_or(FEED_CHUNK);
            let start = self.anchor_frame + at as f64 * ratio;
            let Some(block) = source.samples(start, end, ratio, count, channels, clip.gain) else {
                return;
            };
            let frames = block.len() / channels;
            if frames == 0 {
                return;
            }
            samples.extend(block);
            at += frames as u64;
        }
        sink.replace(&samples);
    }

    /// Changes the gain of the loaded clip.
    pub fn set_gain(&mut self, gain: f32) {
        if let Some(clip) = self.clip.as_mut() {
            clip.gain = gain;
        }
    }

    /// Jumps to track frame `frame`, dropping what is queued.
    pub fn seek(&mut self, frame: f64, sink: Option<&mut (dyn AudioSink + 'static)>) {
        let frame = frame.max(0.0);
        self.anchor_frame = frame;
        self.fed = 0;
        self.position = frame;
        if let Some(sink) = sink {
            sink.clear();
            self.anchor_played = sink.played_frames();
            self.last_played = self.anchor_played;
        } else {
            self.anchor_played = 0;
            self.last_played = 0;
        }
    }

    /// Stops and unloads.
    pub fn stop(&mut self, sink: Option<&mut (dyn AudioSink + 'static)>) {
        self.playing = false;
        self.clip = None;
        if let Some(sink) = sink {
            sink.clear();
            sink.set_playing(false);
        }
    }

    fn missing_source(&mut self, sink: &mut dyn AudioSink) -> bool {
        self.stop(None);
        sink.clear();
        sink.set_playing(false);
        true
    }

    /// Feeds the sink and advances the position. Returns `true` when the
    /// clip finished (and stops).
    pub fn pump(&mut self, world: &World, sink: &mut dyn AudioSink, volume: f32) -> bool {
        let Some(clip) = self.clip.clone() else {
            return false;
        };
        if !self.playing {
            return false;
        }
        let Some(source) = clip.source.source(world) else {
            return self.missing_source(sink);
        };
        let (rate, end) = source.bounds(clip.end);
        let played = sink.played_frames();
        if played < self.last_played {
            // A new device: what was queued is gone, carry on from here.
            self.anchor_frame = self.position;
            self.anchor_played = played;
            self.fed = 0;
        }
        self.last_played = played;
        sink.set_volume(volume);
        sink.set_playing(true);
        let ratio = f64::from(rate) / f64::from(sink.info().sample_rate.max(1));
        let free = sink.free_frames().min(FEED_CHUNK);
        let feed = self.anchor_frame + self.fed as f64 * ratio;
        if free > 0 && feed < end as f64 {
            let channels = usize::from(sink.info().channels.max(1));
            let Some(samples) = source.samples(feed, end, ratio, free, channels, clip.gain) else {
                return self.missing_source(sink);
            };
            let pushed = sink.push(&samples);
            self.fed = self.fed.saturating_add(pushed as u64);
        }
        self.position = (self.anchor_frame
            + (played.saturating_sub(self.anchor_played)) as f64 * ratio)
            .min(end as f64);
        if self.anchor_frame + self.fed as f64 * ratio >= end as f64 && sink.queued_frames() == 0 {
            self.position = end as f64;
            self.playing = false;
            sink.set_playing(false);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_platform::NullAudio;

    fn world_with_tone(rate: u32, seconds: usize) -> (World, AssetHandle) {
        let mut world = World::default();
        let samples = (0..rate as usize * seconds)
            .map(|i| (i as f32 * 0.01).sin() * 0.5)
            .collect();
        let pcm = PCMFloat1D::new(rate, 1, samples).unwrap();
        let handle = world.arena.spawn("tone", pcm);
        (world, handle)
    }

    #[test]
    fn resampling_includes_the_final_frame_without_leaking_the_cut_tail() {
        let pcm = PCMFloat1D::new(24_000, 1, vec![0.25, 0.5, -1.0]).unwrap();
        assert_eq!(resample(&pcm, 1.0, 2, 1.0, 8, 1, 1.0), [0.5]);
        assert_eq!(
            resample(&pcm, 0.0, 2, 0.5, 8, 1, 1.0),
            [0.25, 0.375, 0.5, 0.5]
        );
        assert!(resample(&pcm, 0.0, 0, 1.0, 8, 1, 1.0).is_empty());
    }

    #[test]
    fn a_clip_range_plays_through_the_sink_and_ends() {
        let (world, handle) = world_with_tone(8_000, 1);
        let mut sink = NullAudio::new(8_000, 2, 4_000);
        let mut transport = Transport::default();
        transport.load(
            Clip {
                source: ClipSource::Entity(handle),
                start: 2_000,
                end: 4_000,
                gain: 0.5,
                owner: "test".to_owned(),
            },
            Some(&mut sink),
        );
        transport.set_playing(true, Some(&mut sink));
        assert!(transport.is_playing_for("test"));
        let mut ended = false;
        for _ in 0..64 {
            ended = transport.pump(&world, &mut sink, 1.0);
            sink.advance(1_000);
            if ended {
                break;
            }
        }
        assert!(ended, "the clip never ended");
        assert!(!transport.is_playing());
        assert!(transport.position() >= 3_999.0);
    }

    #[test]
    fn generated_stereo_matches_the_same_pcm_across_fractional_boundaries_and_a_cut() {
        let world = World::default();
        let rate = 48_000;
        let samples: Vec<_> = (0..8192).map(|index| (index % 17) as f32 / 16.0).collect();
        let pcm = PCMFloat1D::new(rate, 2, samples.clone()).unwrap();
        let source = ClipSource::Blocks {
            sample_rate: rate,
            render: Arc::new(move |_, first, out| {
                let end = 2 * first + out.len();
                assert!(end <= 4001 * 2, "never borrow from the next shot");
                out.copy_from_slice(&samples[2 * first..end]);
                true
            }),
        };
        let generated = source.source(&world).unwrap();
        for device in [8_000, 44_100, 48_000, 96_000] {
            let ratio = f64::from(rate) / f64::from(device);
            let whole = resample(&pcm, 3.25, 4001, ratio, 8192, 1, 0.7);
            let mut fed = 0;
            while fed < whole.len() {
                let start = 3.25 + fed as f64 * ratio;
                let next = generated.samples(start, 4001, ratio, 137, 1, 0.7).unwrap();
                assert!(!next.is_empty());
                for (i, value) in next.iter().enumerate() {
                    assert!((whole[fed + i] - value).abs() < 1e-5);
                }
                fed += next.len();
            }
            assert_eq!(fed, whole.len());
        }
    }

    #[test]
    fn long_stream_seeks_with_bounded_blocks_and_stops_when_removed() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let world = World::default();
        let mut sink = NullAudio::new(44_100, 2, 65_536);
        let mut transport = Transport::default();
        let alive = Arc::new(AtomicBool::new(true));
        let present = alive.clone();
        let hour = 48_000 * 3600;
        transport.load(
            Clip {
                source: ClipSource::Blocks {
                    sample_rate: 48_000,
                    render: Arc::new(move |_, first, out| {
                        assert!(first >= hour);
                        assert!(out.len() <= 2 * (FEED_CHUNK + 2));
                        assert!(first + out.len() / 2 <= 3 * hour);
                        present.load(Ordering::Relaxed)
                    }),
                },
                start: hour,
                end: 3 * hour,
                gain: 1.0,
                owner: "movie".to_owned(),
            },
            Some(&mut sink),
        );
        transport.set_playing(true, Some(&mut sink));
        for _ in 0..32 {
            assert!(!transport.pump(&world, &mut sink, 1.0));
            sink.advance(441);
        }
        transport.seek((3 * hour - 480) as f64, Some(&mut sink));
        assert_eq!(sink.queued_frames(), 0);
        assert!(!transport.pump(&world, &mut sink, 1.0));
        assert_eq!(sink.queued_frames(), 441);
        sink.advance(441);
        assert!(transport.pump(&world, &mut sink, 1.0));
        assert_eq!(transport.position(), (3 * hour) as f64);
        transport.seek(hour as f64, Some(&mut sink));
        transport.set_playing(true, Some(&mut sink));
        assert!(!transport.pump(&world, &mut sink, 1.0));
        alive.store(false, Ordering::Relaxed);
        assert!(transport.pump(&world, &mut sink, 1.0));
        assert!(!transport.is_playing());
        assert!(transport.clip().is_none());
        assert_eq!(sink.queued_frames(), 0);
    }

    #[test]
    fn a_shared_track_plays_without_the_arena() {
        let pcm = PCMFloat1D::new(8_000, 1, vec![0.25; 8_000]).unwrap();
        let shared = Shared::new(pcm);
        let mut sink = NullAudio::new(8_000, 2, 4_000);
        let mut transport = Transport::default();
        transport.load(
            Clip {
                source: ClipSource::Stream(shared.clone()),
                start: 0,
                end: 8_000,
                gain: 1.0,
                owner: "mix".to_owned(),
            },
            Some(&mut sink),
        );
        transport.set_playing(true, Some(&mut sink));
        let world = World::default();
        let mut ended = false;
        for _ in 0..64 {
            ended = transport.pump(&world, &mut sink, 1.0);
            sink.advance(1_000);
            if ended {
                break;
            }
        }
        assert!(ended);
        assert_eq!(shared.holders(), 2, "played from the one buffer, no copy");
    }
}
