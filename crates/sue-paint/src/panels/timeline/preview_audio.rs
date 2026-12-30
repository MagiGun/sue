//! One clock for animation playback and its sound, including the part
//! of a frame already gone by the time the display repaints.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sue_core::{Arena, EntityId, Rate};
use sue_model::Sequence;
use sue_platform::time::Instant;
use sue_wm::{AppletContext, Clip, ClipSource};

use crate::anim::{
    self, MIX_RATE,
    audio::{Mixer, mix::Strip, sample_at},
};

const OWNER: &str = "sue-paint";
/// A change to the sound that plays fades in over this many samples.
const BLEND: u64 = 480;

/// A fader, dial or effect held in the Audio Mixer: heard before it is
/// kept.
pub(super) type Held = (Strip, &'static str, f64);

/// What the transport plays. It is changed in place while it runs, so a
/// fader is heard without a gap.
struct Heard {
    mixer: Arc<Mixer>,
    // What played before, and the sample the change starts at.
    before: Option<(Arc<Mixer>, u64)>,
}

impl Heard {
    fn render(&self, first: u64, out: &mut [f32]) {
        self.mixer.render(first, out);
        // A seek to somewhere else needs no blend.
        let Some((before, from)) = self
            .before
            .as_ref()
            .filter(|(_, from)| (from.saturating_sub(1)..from + BLEND).contains(&first))
        else {
            return;
        };
        let mut old = [0.0; (BLEND as usize + 1) * 2];
        let frames = ((from + BLEND - first) as usize).min(out.len() / 2);
        let old = &mut old[..frames * 2];
        before.render(first, old);
        for (index, frame) in out[..frames * 2]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .enumerate()
        {
            let at = first + index as u64;
            let new = at.saturating_sub(*from) as f32 / BLEND as f32;
            for side in 0..2 {
                let was = old[index * 2 + side];
                frame[side] = was + (frame[side] - was) * new;
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Cursor {
    pub frame: u32,
    pub lap: u64,
    range: (u32, u32),
    sample: u64,
}

impl Cursor {
    /// Frame markers are inclusive. Keep the phase in units of
    /// 1 / (rate.numerator * 1e9) seconds until both divisions so neither
    /// a late repaint nor repeated loops can round the sound back a frame.
    pub fn at(elapsed: Duration, from: u32, range: (u32, u32), rate: Rate) -> Self {
        let (first, last) = range;
        let tick = 1_000_000_000 * u128::from(rate.denominator());
        let span = (u128::from(last - first) + 1) * tick;
        let passed = u128::from(from.clamp(first, last) - first) * tick
            + elapsed.as_nanos() * u128::from(rate.numerator());
        let phase = u128::from(first) * tick + passed % span;
        let sample = phase * u128::from(MIX_RATE) / (1_000_000_000 * u128::from(rate.numerator()));
        Self {
            frame: (phase / tick) as u32,
            lap: (passed / span) as u64,
            range,
            sample: u64::try_from(sample).unwrap_or(u64::MAX),
        }
    }
}

#[derive(PartialEq)]
struct Run {
    picture: EntityId,
    started: Instant,
    rate: Rate,
    range: (u32, u32),
    lap: u64,
}

struct CachedMix {
    picture: EntityId,
    revision: u64,
    held: Option<Held>,
    signature: Option<u64>,
    mixer: Arc<Mixer>,
}

#[derive(Default)]
pub(super) struct Preview {
    mix: Option<CachedMix>,
    playing: Option<Run>,
    heard: Option<Arc<Mutex<Heard>>>,
    signature: Option<u64>,
    still: Option<(EntityId, u32)>,
    pub held: Option<Held>,
}

fn stop(cx: &mut AppletContext<'_>) {
    if cx.transport.clip().is_some_and(|clip| clip.owner == OWNER) {
        cx.transport.stop(cx.audio.as_deref_mut());
    }
}

impl Preview {
    // An unchanged arena costs a revision check even with thousands of
    // cues. Drawing on a cel can bump that revision without changing the
    // sound. Compare audio signatures then, preserving the queue.
    fn mix(
        &mut self,
        arena: &Arena,
        picture: EntityId,
        sequence: &Sequence,
    ) -> (Option<u64>, Arc<Mixer>) {
        let revision = arena.revision();
        if let Some(cache) = &self.mix
            && cache.picture == picture
            && cache.revision == revision
            && cache.held == self.held
        {
            return (cache.signature, Arc::clone(&cache.mixer));
        }
        let signature = super::audio::mix_signature(arena, sequence).map(|mix| {
            let mut hash = DefaultHasher::new();
            mix.hash(&mut hash);
            self.held
                .map(|(strip, channel, value)| (strip, channel, value.to_bits()))
                .hash(&mut hash);
            hash.finish()
        });
        if let Some(cache) = &mut self.mix
            && cache.picture == picture
            && cache.signature == signature
        {
            cache.revision = revision;
            cache.held = self.held;
            return (signature, Arc::clone(&cache.mixer));
        }
        let mut mixer = Mixer::held(arena, sequence, self.held);
        if let Some(cache) = &self.mix {
            mixer.keep(&cache.mixer);
        }
        let mixer = Arc::new(mixer);
        self.mix = Some(CachedMix {
            picture,
            revision,
            held: self.held,
            signature,
            mixer: Arc::clone(&mixer),
        });
        (signature, mixer)
    }

    pub fn reset(&mut self, cx: &mut AppletContext<'_>) {
        *self = Self::default();
        stop(cx);
    }

    /// Silent playback may follow a scrub or a real-time preview. Stop
    /// either and remember the playhead for the next manual seek.
    pub fn silence(&mut self, cx: &mut AppletContext<'_>, current: (EntityId, u32)) {
        self.playing = None;
        self.still = Some(current);
        stop(cx);
    }

    /// The mix that plays now and the sample being heard, for the meters.
    pub fn playing(&self, transport: &sue_wm::Transport) -> Option<(Arc<Mixer>, u64)> {
        let heard = self.heard.as_ref().filter(|_| self.playing.is_some())?;
        transport.is_playing_for(OWNER).then(|| {
            let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
            (Arc::clone(&heard.mixer), transport.position() as u64)
        })
    }

    // Put a new mix under the sound that plays, from the first sample that
    // is not on its way to the speakers yet. `false` when there is nothing
    // playing that could go on.
    fn change(
        &mut self,
        cx: &mut AppletContext<'_>,
        signature: Option<u64>,
        mixer: &Arc<Mixer>,
    ) -> bool {
        let Some(shared) = self
            .heard
            .as_ref()
            .filter(|_| cx.transport.is_playing_for(OWNER))
        else {
            return false;
        };
        let Some(clip) = cx.transport.clip() else {
            return false;
        };
        if !mixer.intersects(clip.start as u64..clip.end as u64) {
            return false;
        }
        let sink = cx.audio.as_deref_mut();
        let from = sink
            .as_deref()
            .map_or(0.0, |sink| cx.transport.unsettled(sink, MIX_RATE));
        let start = from.ceil() as u64;
        {
            let mut heard = shared.lock().unwrap_or_else(PoisonError::into_inner);
            // Let the last change finish. This one follows on a later pass.
            if heard
                .before
                .as_ref()
                .is_some_and(|(_, last)| start < last + BLEND)
                && sink.is_some()
            {
                return true;
            }
            let before = std::mem::replace(&mut heard.mixer, Arc::clone(mixer));
            heard.before = sink.is_some().then_some((before, start));
        }
        self.signature = signature;
        if let Some(sink) = sink {
            cx.transport.requeue(cx.world, sink, from);
        }
        true
    }

    /// Reload the ring on a new lap or a marker drag. A sound edit goes
    /// into the queue that plays. A device that fell behind after a stall can seek inside the same
    /// stream. Allow two ordinary 40 ms transport ticks before correcting.
    pub fn sync(
        &mut self,
        cx: &mut AppletContext<'_>,
        current: (EntityId, u32),
        cursor: Option<(Instant, Cursor)>,
        scrub: bool,
    ) {
        let (picture, frame) = current;
        let arena = &cx.world.arena;
        let Some(sequence) = anim::timeline(arena, picture) else {
            self.reset(cx);
            return;
        };
        let rate = sequence.rate;
        let (samples, mixer) = if let Some((started, at)) = cursor {
            self.still = None;
            let (signature, mixer) = self.mix(arena, picture, sequence);
            let run = Run {
                picture,
                started,
                rate,
                range: at.range,
                lap: at.lap,
            };
            if self.playing.as_ref() == Some(&run)
                && (self.signature == signature || self.change(cx, signature, &mixer))
            {
                if cx.audio.is_some()
                    && cx.transport.is_playing_for(OWNER)
                    && (cx.transport.position() - at.sample as f64).abs()
                        > f64::from(MIX_RATE) / 10.0
                {
                    cx.transport.seek(at.sample as f64, cx.audio.as_deref_mut());
                }
                return;
            }
            self.playing = Some(run);
            self.signature = signature;
            (
                at.sample..sample_at(at.range.1.saturating_add(1), rate),
                mixer,
            )
        } else {
            let previous = self.still.replace(current);
            if self.playing.take().is_some() {
                stop(cx);
                return;
            }
            if !scrub || previous.is_none_or(|(id, was)| id != picture || was == frame) {
                return;
            }
            // Audition one frame, with a minimum of a twelfth of a second.
            let start = sample_at(frame, rate);
            let next = sample_at(frame.saturating_add(1), rate);
            let (_, mixer) = self.mix(arena, picture, sequence);
            (
                start..next.max(start.saturating_add(u64::from(MIX_RATE / 12))),
                mixer,
            )
        };
        let Some((clip, heard)) = sound_clip(picture, mixer, samples) else {
            self.heard = None;
            stop(cx);
            return;
        };
        self.heard = Some(heard);
        cx.transport.load(clip, cx.audio.as_deref_mut());
        cx.transport.set_playing(true, cx.audio.as_deref_mut());
    }
}

/// The transport retains the indexed cues and shared sample buffers.
/// A seek to a late cue pays for the requested samples only.
fn sound_clip(
    picture: EntityId,
    mixer: Arc<Mixer>,
    samples: std::ops::Range<u64>,
) -> Option<(Clip, Arc<Mutex<Heard>>)> {
    if !mixer.intersects(samples.clone()) {
        return None;
    }
    let shared = Arc::new(Mutex::new(Heard {
        mixer,
        before: None,
    }));
    let heard = Arc::clone(&shared);
    let clip = Clip {
        source: ClipSource::Blocks {
            sample_rate: MIX_RATE,
            render: Arc::new(move |world, first, out| {
                if anim::timeline(&world.arena, picture).is_none() {
                    return false;
                }
                heard
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .render(first as u64, out);
                true
            }),
        },
        start: usize::try_from(samples.start).ok()?,
        end: usize::try_from(samples.end).ok()?,
        gain: 1.0,
        owner: OWNER.to_owned(),
    };
    Some((clip, shared))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{Entity, PCMFloat1D, Time};
    use sue_model::Track;
    use sue_platform::NullAudio;
    use sue_wm::World;

    #[test]
    fn long_playback_keeps_fractional_frames_and_audio_in_phase_over_many_loops() {
        let rate = Rate::FPS_29_97;
        let range = (69_997, 99_996);
        // 30,000 NTSC frames are exactly 1,001 seconds. Start three
        // frames from the end of a range whose in point is fractional.
        for lap in [0, 1, 100, 100_000] {
            let elapsed = Duration::from_secs(lap * 1001) + Duration::from_millis(9);
            let at = Cursor::at(elapsed, 99_994, range, rate);
            assert_eq!((at.lap, at.frame), (lap, 99_994));
            assert_eq!(at.sample, sample_at(at.frame, rate) + 432);
            let wrapped = Cursor::at(
                elapsed + Duration::from_micros(100_100),
                99_994,
                range,
                rate,
            );
            assert_eq!((wrapped.lap, wrapped.frame), (lap + 1, range.0));
            assert_eq!(wrapped.sample, sample_at(range.0, rate) + 432);
        }
    }

    #[test]
    fn long_timeline_plays_and_scrubs_late_cues_with_fades_and_reloads_after_undo() {
        let rate = Rate::FPS_24;
        let mut world = World::default();
        let sound = Entity::new(
            "Voice",
            PCMFloat1D::new(24_000, 1, vec![0.5; 4000]).unwrap(),
        );
        let id = sound.id();
        world.arena.insert(sound);
        let mut sequence = Sequence::new(rate, MIX_RATE);
        let mut track = Track::new("Dialogue", anim::AUDIO);
        let pcm = super::super::audio::clip_sound(&world.arena, id).unwrap().0;
        let mut cue = sue_model::Clip::new(id, Time::ZERO, Time::SECOND);
        assert!(anim::audio::set_timing(&mut cue, pcm, [0.01; 2], [0.01; 2]));
        anim::audio::set_volume(&mut cue, 0.5);
        for frame in (0..100_000).step_by(10) {
            cue.start = Time::from_frames(frame, rate);
            track.insert(cue.clone());
        }
        sequence.tracks.push(track);
        let picture = Entity::empty("Reel", sue_model::class::IMAGE).with_ext(sequence);
        let picture_id = picture.id();
        world.arena.insert(picture);
        let mut rice = sue_rice::RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
        sue_wm::register_rice(&mut rice).unwrap();
        let theme = sue_wm::Theme::from_rice(&rice);
        let mut sink = NullAudio::new(MIX_RATE, 2, 8192);
        let start = Instant::now();
        let mut cx = AppletContext {
            world: &mut world,
            history: &mut sue_core::UndoStack::new(),
            sue_history: None,
            typing: &mut sue_wm::Typing::default(),
            requests: &mut Vec::new(),
            catalog: &sue_wm::Catalog::default(),
            theme: &theme,
            textures: &mut sue_platform::NoTextures,
            audio: Some(&mut sink),
            transport: &mut sue_wm::Transport::default(),
            work: &sue_wm::WorkList::default(),
            transfers: &mut sue_wm::Transfers::default(),
            view: sue_wm::ShellView {
                form_factor: sue_platform::FormFactor::Desktop,
                profile: sue_rice::HardwareProfile::Balanced,
                now: start,
                dt: 0.0,
                page: None,
                reveal: 1.0,
                interactive: false,
            },
        };
        let mut preview = Preview::default();
        let current = (picture_id, 99_990);
        let play = Some((
            start,
            Cursor::at(Duration::ZERO, current.1, (99_990, 99_990), rate),
        ));
        preview.sync(&mut cx, (picture_id, current.1 - 1), None, true);
        preview.sync(&mut cx, current, None, true);
        let first = sample_at(current.1, rate) as usize;
        let clip = cx.transport.clip().unwrap();
        assert_eq!((clip.start, clip.end), (first, first + 4000));
        let ClipSource::Blocks { render, .. } = &clip.source else {
            panic!("expected bounded sound")
        };
        let mut block = vec![0.0; 8000];
        assert!(render(cx.world, first, &mut block));
        assert_eq!(block[0], 0.0);
        assert!(block[200] > 0.0 && block[200] < 0.25);
        assert_eq!(block[2000], 0.25);
        assert_eq!(
            block,
            anim::mix_range(
                &cx.world.arena,
                anim::timeline(&cx.world.arena, picture_id).unwrap(),
                first,
                4000
            )
            .unwrap()
        );

        preview.sync(&mut cx, current, play, true);
        let clip = cx.transport.clip().unwrap();
        assert_eq!((clip.start, clip.end), (first, first + 2000));
        let sink = cx.audio.as_deref_mut().unwrap();
        assert!(!cx.transport.pump(cx.world, sink, 1.0));
        assert_eq!(
            sink.queued_frames(),
            2000,
            "no sound queued after the out marker"
        );
        let mut muted = anim::timeline(&cx.world.arena, picture_id).unwrap().clone();
        muted.tracks[0].muted = true;
        assert!(crate::studio::SuePaint::apply(
            &mut cx,
            anim::set(picture_id, muted, "Mute")
        ));
        preview.sync(&mut cx, current, play, true);
        assert!(!cx.transport.is_playing());
        assert_eq!(cx.audio.as_ref().unwrap().queued_frames(), 0);
        cx.history.undo(cx.world).unwrap();
        preview.sync(&mut cx, current, play, true);
        assert!(cx.transport.is_playing_for(OWNER));
        preview.sync(&mut cx, current, None, true);
        assert!(cx.transport.clip().is_none());
    }

    /// A device that plays what it is given and writes it down.
    struct Tape {
        info: sue_platform::AudioStreamInfo,
        queue: std::collections::VecDeque<f32>,
        heard: Vec<f32>,
        played: u64,
        empty: u64,
        playing: bool,
    }

    impl Tape {
        const ROOM: usize = MIX_RATE as usize / 2;

        fn new() -> Self {
            Self {
                info: sue_platform::AudioSink::info(&NullAudio::new(MIX_RATE, 2, 8)).clone(),
                queue: std::collections::VecDeque::new(),
                heard: Vec::new(),
                played: 0,
                empty: 0,
                playing: false,
            }
        }

        fn play(&mut self, frames: usize) {
            for _ in 0..if self.playing { frames } else { 0 } {
                match (self.queue.pop_front(), self.queue.pop_front()) {
                    (Some(left), Some(right)) => {
                        self.heard.extend([left, right]);
                        self.played += 1;
                    }
                    _ => self.empty += 1,
                }
            }
        }
    }

    impl sue_platform::AudioSink for Tape {
        fn info(&self) -> &sue_platform::AudioStreamInfo {
            &self.info
        }
        fn free_frames(&self) -> usize {
            Self::ROOM - self.queued_frames()
        }
        fn queued_frames(&self) -> usize {
            self.queue.len() / 2
        }
        fn push(&mut self, samples: &[f32]) -> usize {
            let frames = (samples.len() / 2).min(self.free_frames());
            self.queue.extend(&samples[..frames * 2]);
            frames
        }
        fn clear(&mut self) {
            self.queue.clear();
        }
        fn replace(&mut self, samples: &[f32]) {
            let count = samples.len().min(self.queue.len());
            let from = self.queue.len() - count;
            let new = &samples[samples.len() - count..];
            for (old, new) in self.queue.range_mut(from..).zip(new) {
                *old = *new;
            }
        }
        fn set_playing(&mut self, playing: bool) {
            self.playing = playing;
        }
        fn set_volume(&mut self, _: f32) {}
        fn played_frames(&self) -> u64 {
            self.played
        }
        fn underruns(&self) -> u64 {
            self.empty
        }
        fn realtime(&self) -> sue_platform::RealtimeStatus {
            NullAudio::new(MIX_RATE, 2, 8).realtime()
        }
    }

    const RATE: Rate = Rate::FPS_24;
    const SECONDS: usize = 6;

    fn tone(at: usize) -> f32 {
        (at as f32 * 0.05).sin() * 0.5
    }

    /// Plays six seconds of a tone, sixty passes a second, `act` before
    /// each. Returns what the device played and the picture it is in.
    fn played(
        turns: u32,
        mut act: impl FnMut(u32, &mut AppletContext<'_>, &mut Preview, EntityId),
    ) -> (World, EntityId, Tape) {
        let mut world = World::default();
        let samples = (0..MIX_RATE as usize * SECONDS).map(tone).collect();
        let sound = Entity::new("Tone", PCMFloat1D::new(MIX_RATE, 1, samples).unwrap());
        let id = sound.id();
        world.arena.insert(sound);
        let mut sequence = Sequence::new(RATE, MIX_RATE);
        let mut track = Track::new("Music", anim::AUDIO);
        let length = Time::from_frames(24 * SECONDS as i64, RATE);
        track.insert(sue_model::Clip::new(id, Time::ZERO, length));
        sequence.tracks.push(track);
        let picture = Entity::empty("Reel", sue_model::class::IMAGE).with_ext(sequence);
        let picture_id = picture.id();
        world.arena.insert(picture);
        let mut rice = sue_rice::RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
        sue_wm::register_rice(&mut rice).unwrap();
        let theme = sue_wm::Theme::from_rice(&rice);
        let mut history = sue_core::UndoStack::new();
        let mut transport = sue_wm::Transport::default();
        let mut tape = Tape::new();
        let mut preview = Preview::default();
        let start = Instant::now();
        for turn in 0..turns {
            tape.play(PASS);
            let mut cx = AppletContext {
                world: &mut world,
                history: &mut history,
                sue_history: None,
                typing: &mut sue_wm::Typing::default(),
                requests: &mut Vec::new(),
                catalog: &sue_wm::Catalog::default(),
                theme: &theme,
                textures: &mut sue_platform::NoTextures,
                audio: Some(&mut tape),
                transport: &mut transport,
                work: &sue_wm::WorkList::default(),
                transfers: &mut sue_wm::Transfers::default(),
                view: sue_wm::ShellView {
                    form_factor: sue_platform::FormFactor::Desktop,
                    profile: sue_rice::HardwareProfile::Balanced,
                    now: start,
                    dt: 0.0,
                    page: None,
                    reveal: 1.0,
                    interactive: false,
                },
            };
            act(turn, &mut cx, &mut preview, picture_id);
            let elapsed = Duration::from_secs_f64(f64::from(turn) / 60.0);
            let cursor = Cursor::at(elapsed, 0, (0, 24 * SECONDS as u32 - 1), RATE);
            preview.sync(
                &mut cx,
                (picture_id, cursor.frame),
                Some((start, cursor)),
                false,
            );
            let sink = cx.audio.as_deref_mut().unwrap();
            cx.transport.pump(cx.world, sink, 1.0);
        }
        (world, picture_id, tape)
    }

    /// Frames in a pass.
    const PASS: usize = MIX_RATE as usize / 60;

    #[test]
    fn held_effects_are_heard_while_playing_without_a_gap_or_a_jump() {
        use crate::anim::audio::effects::{COMPRESSOR, HIGH, LOW_CUT, MID, REVERB};
        let strip = Strip::Track(0);
        // Each goes up over a third of a second and is let go.
        let names = [LOW_CUT, MID, HIGH, COMPRESSOR, REVERB];
        let (world, picture_id, tape) = played(300, |turn, cx, preview, picture_id| {
            let Some((name, step)) = turn
                .checked_sub(60)
                .and_then(|turn| Some((*names.get(turn as usize / 24)?, turn % 24)))
            else {
                return;
            };
            let most = *effects_range(name).end();
            match step {
                0..20 => preview.held = Some((strip, name, most * f64::from(step + 1) / 20.0)),
                20 => {
                    let (_, _, value) = preview.held.take().unwrap();
                    let before = anim::timeline(&cx.world.arena, picture_id).unwrap();
                    let mut after = before.clone();
                    strip.set_effect(&mut after, name, value);
                    let edit = anim::set(picture_id, after, "Effects");
                    assert!(crate::studio::SuePaint::apply(cx, edit));
                }
                _ => {}
            }
        });
        assert_eq!(tape.empty, 0, "the device never ran dry");
        let heard = tape.heard.as_chunks::<2>().0;
        // At first the tone alone, at last what an export has there.
        for (at, pair) in heard[..MIX_RATE as usize * 3 / 4].iter().enumerate() {
            assert_eq!(pair[0], tone(at), "sample {at}");
        }
        let sequence = anim::timeline(&world.arena, picture_id).unwrap();
        assert!(
            names
                .iter()
                .all(|name| { strip.effects(sequence).get(name) == *effects_range(name).end() })
        );
        let after = heard.len() - MIX_RATE as usize / 2;
        let mut wanted = vec![0.0; (heard.len() - after) * 2];
        Mixer::new(&world.arena, sequence).render(after as u64, &mut wanted);
        assert_eq!(heard[after..].as_flattened(), wanted);
        // No click on the way: a click is a jump of the slope, far above
        // what the tone (0.025 a sample, turning by 0.00125) does itself
        // at the four times it can be raised to.
        for at in 2..heard.len() {
            let [a, b, c] = [heard[at - 2][0], heard[at - 1][0], heard[at][0]];
            assert!((c - 2.0 * b + a).abs() < 0.02, "sample {at}: {a} {b} {c}");
        }
    }

    fn effects_range(name: &str) -> std::ops::RangeInclusive<f64> {
        crate::anim::audio::effects::range(name)
    }

    #[test]
    fn a_held_fader_is_heard_while_playing_without_a_gap_or_a_jump() {
        use crate::anim::audio::mix::{LEVEL, gain};
        let strip = Strip::Track(0);
        // The fader goes down to -20 dB over one second, is let go, and
        // the change is undone two seconds later.
        let mut asked = Vec::new();
        let (_, _, tape) = played(300, |turn, cx, preview, picture_id| {
            let arena = &cx.world.arena;
            let sequence = anim::timeline(arena, picture_id).unwrap();
            let mut level = strip.values(arena, sequence, Time::ZERO)[0];
            match turn {
                60..120 => {
                    level = -f64::from(turn - 59) / 3.0;
                    preview.held = Some((strip, LEVEL, level));
                }
                120 => {
                    let (_, _, value) = preview.held.take().unwrap();
                    let ease = anim::motion::Ease::Linear;
                    let edit = strip
                        .set(arena, picture_id, sequence, LEVEL, value, Time::ZERO, ease)
                        .unwrap();
                    assert!(crate::studio::SuePaint::apply(cx, edit));
                    level = value;
                }
                240 => {
                    cx.history.undo(cx.world).unwrap();
                    level = 0.0;
                }
                _ => {}
            }
            asked.push((cx.audio.as_ref().unwrap().played_frames() as usize, level));
        });
        assert_eq!(tape.empty, 0, "the device never ran dry");
        let heard = tape.heard.as_chunks::<2>().0;
        assert!(heard.len() > MIX_RATE as usize * 4);
        for (at, pair) in heard.iter().enumerate() {
            assert_eq!(pair[0], pair[1]);
            // The same tone goes on, never skipped or played twice, at a
            // level asked for within the last tenth of a second.
            let now = asked.partition_point(|(sample, _)| *sample <= at);
            let near = &asked[now.saturating_sub(7)..now];
            let low = near
                .iter()
                .map(|(_, level)| *level)
                .fold(f64::MAX, f64::min);
            let high = near
                .iter()
                .map(|(_, level)| *level)
                .fold(f64::MIN, f64::max);
            let (soft, loud) = (tone(at).abs() * gain(low), tone(at).abs() * gain(high));
            let level = pair[0].abs();
            assert!(
                level >= soft - 1e-6 && level <= loud + 1e-6,
                "sample {at}: {level} is not from {soft} to {loud}"
            );
            assert!(pair[0] * tone(at) >= 0.0);
            // No jump: the tone moves by 0.025 a sample at most.
            if at > 0 {
                assert!((pair[0] - heard[at - 1][0]).abs() < 0.026, "sample {at}");
            }
        }
        let quiet = &heard[MIX_RATE as usize * 3];
        assert_eq!(quiet[0], tone(MIX_RATE as usize * 3) * gain(-20.0));
        assert_eq!(heard.last().unwrap()[0], tone(heard.len() - 1));
    }
}
