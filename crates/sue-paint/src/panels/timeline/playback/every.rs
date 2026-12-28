//! Play Every Frame follows the displayed playhead. Keep its pacing
//! separate from the Play press that identifies prepared frames.

use sue_core::Rate;
use sue_platform::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Run {
    pub tab: u64,
    pub session: (Instant, u32),
    pub range: (u32, u32),
    pub rate: Rate,
}

pub(in crate::panels::timeline) struct Clock {
    run: Run,
    last: Instant,
    phase: u128,
}

impl Clock {
    pub(super) fn belongs_to(&self, tab: u64, session: (Instant, u32)) -> bool {
        self.run.tab == tab && self.run.session == session
    }
}

impl Run {
    /// Show the starting frame even if its first repaint was late. Marker
    /// and rate changes give the clamped playhead a fresh interval too.
    /// None stops after the inclusive out frame has been shown.
    pub(super) fn frame(
        self,
        clock: &mut Option<Clock>,
        current: u32,
        now: Instant,
        looping: bool,
        first_pass: bool,
    ) -> Option<u32> {
        let (first, last) = self.range;
        let frame = current.clamp(first, last);
        let Some(clock) = clock.as_mut().filter(|c| c.run == self) else {
            *clock = Some(Clock {
                run: self,
                last: now,
                phase: 0,
            });
            return Some(frame);
        };
        // egui can repeat a discarded layout pass before presentation.
        if !first_pass {
            return Some(frame);
        }
        let elapsed = now.saturating_duration_since(clock.last);
        clock.last = now;
        let tick = 1_000_000_000 * u128::from(self.rate.denominator());
        clock.phase += elapsed.as_nanos() * u128::from(self.rate.numerator());
        if clock.phase < tick {
            return Some(frame);
        }
        // Keep subframe time at normal refresh rates, but drop accumulated
        // debt after a stall. Never advance twice to make up lost time.
        clock.phase = if clock.phase >= 2 * tick {
            0
        } else {
            clock.phase - tick
        };
        if frame < last {
            Some(frame + 1)
        } else {
            looping.then_some(first)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{anim, canvas::with_test_layers, studio::SuePaint};
    use std::time::Duration;
    use sue_wm::Facts;

    const REAL_TIME: &str = "anim.playback.real_time";
    const EVERY: &str = "anim.playback.every_frame";

    #[test]
    fn fast_refresh_keeps_fractional_rate_without_accumulating_rounding_error() {
        let now = Instant::now();
        let run = Run {
            tab: 1,
            session: (now, 13),
            range: (9, 100),
            rate: Rate::FPS_29_97,
        };
        let mut clock = None;
        let mut frame = 13;
        for ms in 0..=2002 {
            let t = now + Duration::from_millis(ms);
            frame = run.frame(&mut clock, frame, t, false, true).unwrap();
            assert_eq!(frame, 13 + (ms * 30 / 1001) as u32);
        }
        assert_eq!(frame, 73);
    }

    #[test]
    fn stalls_repeat_passes_marker_changes_and_restarts_see_each_frame() {
        let mut now = Instant::now();
        let mut run = Run {
            tab: 1,
            session: (now, 7),
            range: (6, 8),
            rate: Rate::new(10, 1),
        };
        let mut clock = None;
        let mut frame = 7;
        // A delayed first pass, one long stall, a repeated layout pass,
        // a wrap, then normal pacing. No debt carries over from the stall.
        for (ms, first_pass, expected) in [
            (2700, true, 7),
            (1675, true, 8),
            (360, false, 8),
            (40, true, 6),
            (99, true, 6),
            (1, true, 7),
        ] {
            now += Duration::from_millis(ms);
            frame = run.frame(&mut clock, frame, now, true, first_pass).unwrap();
            assert_eq!(frame, expected);
        }
        run.range = (11, 11);
        now += Duration::from_secs(9);
        assert_eq!(run.frame(&mut clock, 7, now, true, true), Some(11));
        now += Duration::from_secs(9);
        assert_eq!(run.frame(&mut clock, 11, now, true, true), Some(11));
        now += Duration::from_millis(100);
        assert_eq!(run.frame(&mut clock, 11, now, false, true), None);

        run.session = (now, 11);
        now += Duration::from_secs(5);
        assert_eq!(run.frame(&mut clock, 11, now, false, true), Some(11));
        run.range = (3, 4);
        assert_eq!(run.frame(&mut clock, 11, now, false, true), Some(4));
        now += Duration::from_millis(100);
        assert_eq!(run.frame(&mut clock, 4, now, false, true), None);
    }

    #[test]
    fn playback_choices_are_exclusive_undoable_and_independent_of_markers() {
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            assert!(!paint.state(EVERY, &Facts::of(cx)).enabled);
            let mut settings = anim::setup::Settings::named("Take");
            settings.start = 2;
            settings.end = Some(7);
            let timeline =
                anim::setup::create_timeline(&cx.world.arena, picture, 10, 12, &settings);
            assert!(SuePaint::apply(cx, timeline));
            let original = anim::setup::Playback {
                render_first: true,
                render_camera: false,
                prefer_quality: true,
                ..Default::default()
            };
            assert!(SuePaint::apply(cx, original.apply(picture)));
            let depth = cx.history.depth();
            assert_eq!(paint.state(REAL_TIME, &Facts::of(cx)).checked, Some(true));
            paint.run(REAL_TIME, cx);
            assert_eq!(cx.history.depth(), depth);
            paint.run(EVERY, cx);
            paint.run(EVERY, cx);
            assert_eq!(cx.history.depth(), depth + 1);
            assert_eq!(paint.state(EVERY, &Facts::of(cx)).checked, Some(true));
            assert_eq!(paint.state(REAL_TIME, &Facts::of(cx)).checked, Some(false));
            let every = anim::setup::Playback {
                real_time: false,
                ..original
            };
            assert_eq!(anim::setup::Playback::of(&cx.world.arena, picture), every);
            assert_eq!(
                anim::setup::Settings::of(&cx.world.arena, picture),
                settings
            );
            assert!(cx.undo(false).unwrap());
            assert_eq!(
                anim::setup::Playback::of(&cx.world.arena, picture),
                original
            );
            assert!(cx.undo(true).unwrap());
            paint.run("anim.play_range.clear", cx);
            assert_eq!(
                anim::setup::Settings::of(&cx.world.arena, picture).range(12),
                (0, 11)
            );
            assert_eq!(anim::setup::Playback::of(&cx.world.arena, picture), every);
        });
    }

    #[test]
    fn prepared_playback_keeps_its_session_while_looping_a_short_range() {
        with_test_layers(
            vec![([124, 16, 25, 255].repeat(80 * 40), false)],
            |paint, cx, _| {
                let picture = paint.picture().unwrap();
                let settings = anim::setup::Settings {
                    start: 3,
                    end: Some(5),
                    ..anim::setup::Settings::named("Loop")
                };
                let timeline =
                    anim::setup::create_timeline(&cx.world.arena, picture, 24, 12, &settings);
                assert!(SuePaint::apply(cx, timeline));
                paint.timeline_on = true;
                paint.looping = true;
                paint.run(EVERY, cx);
                paint.run("anim.playback.render_first", cx);
                paint.go_to_frame(&cx.world.arena, 4);
                let ctx = egui::Context::default();
                paint.animate(cx, &ctx, None);
                paint.toggle_playback(cx);
                for _ in 0..32 {
                    if paint.preparing_frames().is_none() {
                        break;
                    }
                    cx.view.now += Duration::from_secs(1);
                    paint.animate(cx, &ctx, None);
                    assert_eq!(paint.doc().unwrap().frame, 4);
                }
                assert!(paint.preparing_frames().is_none());
                let session = paint.doc().unwrap().playing.unwrap();
                for frame in [5, 3, 4, 5, 3] {
                    cx.view.now += Duration::from_secs(2);
                    paint.animate(cx, &ctx, None);
                    assert_eq!(paint.doc().unwrap().frame, frame);
                    assert_eq!(paint.doc().unwrap().playing, Some(session));
                    assert!(paint.show_buffered_frame(paint.active, &cx.world.arena));
                }
            },
        );
    }

    #[test]
    fn silent_inspection_stops_sound_preserves_scrubbing_and_resumes_in_sync() {
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let timeline = anim::new_timeline(&cx.world.arena, picture, 10, 12);
            assert!(SuePaint::apply(cx, timeline));
            let seq = anim::timeline(&cx.world.arena, picture).unwrap();
            let tone = sue_core::PCMFloat1D::new(24_000, 1, vec![0.25; 48_000]).unwrap();
            let (sound, _) = anim::add_audio(picture, seq, "Cue", tone, 0);
            assert!(SuePaint::apply(cx, sound));
            paint.timeline_on = true;
            paint.looping = false;
            paint.anim_ui.scrub = true;
            paint.go_to_frame(&cx.world.arena, 2);
            let ctx = egui::Context::default();
            paint.animate(cx, &ctx, None);
            paint.toggle_playback(cx);
            cx.view.now += Duration::from_millis(230);
            paint.animate(cx, &ctx, None);
            assert_eq!(paint.doc().unwrap().frame, 4);
            assert!(cx.transport.is_playing_for("sue-paint"));

            paint.run(EVERY, cx);
            for frame in [4, 5, 6] {
                cx.view.now += Duration::from_secs(2);
                paint.animate(cx, &ctx, None);
                assert_eq!(paint.doc().unwrap().frame, frame);
                assert!(cx.transport.clip().is_none());
            }
            let seq = anim::timeline(&cx.world.arena, picture).unwrap();
            assert!(!seq.tracks[anim::audio_tracks(seq)[0]].muted);
            assert!(anim::mix_range(&cx.world.arena, seq, 0, 8).unwrap()[0] > 0.0);
            assert!(cx.undo(false).unwrap());
            cx.view.now += Duration::from_secs(2);
            paint.animate(cx, &ctx, None);
            assert_eq!(paint.doc().unwrap().frame, 6);
            assert_eq!(
                cx.transport.clip().unwrap().start,
                anim::MIX_RATE as usize * 6 / 10
            );

            paint.run(EVERY, cx);
            for frame in [6, 7, 8, 9, 10, 11, 11] {
                cx.view.now += Duration::from_secs(2);
                paint.animate(cx, &ctx, None);
                assert_eq!(paint.doc().unwrap().frame, frame);
                assert!(cx.transport.clip().is_none());
            }
            assert!(paint.doc().unwrap().playing.is_none());
            assert!(paint.anim_ui.scrub);
            paint.go_to_frame(&cx.world.arena, 2);
            paint.animate(cx, &ctx, None);
            assert!(cx.transport.is_playing_for("sue-paint"));
            paint.toggle_playback(cx);
            paint.animate(cx, &ctx, None);
            assert!(cx.transport.clip().is_none());
            paint.run(REAL_TIME, cx);
            paint.animate(cx, &ctx, None);
            assert!(cx.transport.is_playing_for("sue-paint"));
        });
    }
}
