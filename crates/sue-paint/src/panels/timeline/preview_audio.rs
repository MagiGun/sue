//! One clock for animation playback and its sound, including the part
//! of a frame already gone by the time the display repaints.

use std::sync::Arc;
use std::time::Duration;

use sue_core::{Arena, EntityId, Rate};
use sue_model::Sequence;
use sue_platform::time::Instant;
use sue_wm::{AppletContext, Clip, ClipSource};

use crate::anim::{
    self, MIX_RATE,
    audio::{Mixer, sample_at},
};

const OWNER: &str = "sue-paint";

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
    signature: Option<u64>,
}

struct CachedMix {
    picture: EntityId,
    revision: u64,
    signature: Option<u64>,
    mixer: Arc<Mixer>,
}

#[derive(Default)]
pub(super) struct Preview {
    mix: Option<CachedMix>,
    playing: Option<Run>,
    still: Option<(EntityId, u32)>,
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
        {
            return (cache.signature, Arc::clone(&cache.mixer));
        }
        let signature = super::audio::mix_signature(arena, sequence);
        if let Some(cache) = &mut self.mix
            && cache.picture == picture
            && cache.signature == signature
        {
            cache.revision = revision;
            return (signature, Arc::clone(&cache.mixer));
        }
        let mixer = Arc::new(Mixer::new(arena, sequence));
        self.mix = Some(CachedMix {
            picture,
            revision,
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

    /// Reload the ring on a new lap, a marker drag or a sound edit.
    /// A device that fell behind after a stall can seek inside the same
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
        let (samples, mixer) = if let Some((started, at)) = cursor {
            self.still = None;
            let (signature, mixer) = self.mix(arena, picture, sequence);
            let run = Run {
                picture,
                started,
                rate: sequence.rate,
                range: at.range,
                lap: at.lap,
                signature,
            };
            if self.playing.as_ref() == Some(&run) {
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
            (
                at.sample..sample_at(at.range.1.saturating_add(1), sequence.rate),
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
            let start = sample_at(frame, sequence.rate);
            let next = sample_at(frame.saturating_add(1), sequence.rate);
            let (_, mixer) = self.mix(arena, picture, sequence);
            (
                start..next.max(start.saturating_add(u64::from(MIX_RATE / 12))),
                mixer,
            )
        };
        let Some(clip) = sound_clip(picture, mixer, samples) else {
            stop(cx);
            return;
        };
        cx.transport.load(clip, cx.audio.as_deref_mut());
        cx.transport.set_playing(true, cx.audio.as_deref_mut());
    }
}

/// The transport retains the indexed cues and shared sample buffers.
/// A seek to a late cue pays for the requested samples only.
fn sound_clip(picture: EntityId, mixer: Arc<Mixer>, samples: std::ops::Range<u64>) -> Option<Clip> {
    if !mixer.intersects(samples.clone()) {
        return None;
    }
    Some(Clip {
        source: ClipSource::Blocks {
            sample_rate: MIX_RATE,
            render: Arc::new(move |world, first, out| {
                if anim::timeline(&world.arena, picture).is_none() {
                    return false;
                }
                mixer.render(first as u64, out);
                true
            }),
        },
        start: usize::try_from(samples.start).ok()?,
        end: usize::try_from(samples.end).ok()?,
        gain: 1.0,
        owner: OWNER.to_owned(),
    })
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
}
