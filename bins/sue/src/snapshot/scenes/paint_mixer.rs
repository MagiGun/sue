//! The Audio Mixer at the sizes it is used in, its keys on the timeline
//! and in the graph editor, and the sound export that writes the groups.

use sue_core::txn::Batch;
use sue_core::{Arena, EntityId, PCMFloat1D, Time};
use sue_paint::anim::audio::effects;
use sue_paint::anim::audio::mix::{self, Group, LEVEL, PAN, Strip};
use sue_paint::anim::{self, motion::Ease};
use sue_platform::{AudioSink, AudioStreamInfo, NullAudio, RealtimeStatus};
use sue_rice::RiceValue;

use super::Tour;
use super::paint_dialogs::click;

type Edit = Batch<Arena>;

/// A tone that swells and falls away, louder on one side.
fn tone(pitch: f32, loud: f32, seconds: f32) -> PCMFloat1D {
    let frames = (seconds * 48_000.0) as usize;
    let samples = (0..frames)
        .flat_map(|index| {
            let time = index as f32 / 48_000.0;
            let swell = 0.55 + 0.45 * (time * 5.0).sin();
            let sample = (time * pitch * std::f32::consts::TAU).sin() * loud * swell;
            [sample, sample * 0.8]
        })
        .collect();
    PCMFloat1D::new(48_000, 2, samples).expect("a tone")
}

/// Changes the open picture's timeline with `edit`.
fn change(
    tour: &mut Tour<'_>,
    edit: impl FnOnce(&Arena, EntityId, &sue_model::Sequence) -> Edit,
) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let arena = &cx.world.arena;
            let (picture, sequence) = arena
                .iter()
                .find_map(|(_, entity)| Some((entity.id(), anim::timeline(arena, entity.id())?)))
                .ok_or("no timeline")?;
            let edit = edit(arena, picture, sequence);
            cx.apply(sue_wm::ArenaEdit(edit))
                .map(|_| ())
                .map_err(|error| error.to_string())
        })
}

pub(super) fn sounds(tour: &mut Tour<'_>) -> Result<(), String> {
    for (name, pitch, loud, seconds, at, group) in [
        ("Mira", 220.0, 0.5, 2.4, 6, Some(Group::Dialogue)),
        ("Theo", 160.0, 0.4, 1.6, 40, Some(Group::Dialogue)),
        ("Theme", 330.0, 0.45, 4.0, 0, Some(Group::Music)),
        (
            "Rain on the window",
            90.0,
            0.3,
            3.5,
            10,
            Some(Group::Effects),
        ),
        ("Room", 60.0, 0.12, 4.0, 0, None),
    ] {
        change(tour, |_, picture, sequence| {
            anim::add_audio(picture, sequence, name, tone(pitch, loud, seconds), at).0
        })?;
        change(tour, |_, picture, sequence| {
            let mut after = sequence.clone();
            let track = *anim::audio_tracks(&after).last().expect("a track");
            mix::set_group(&mut after, track, group);
            anim::set(picture, after, "Group")
        })?;
    }
    for (strip, channel, value, frame, keyed) in [
        (0, PAN, -0.3, 0, false),
        (1, PAN, 0.35, 0, false),
        (1, LEVEL, -4.5, 0, false),
        (2, LEVEL, -9.0, 0, true),
        (2, LEVEL, -18.0, 30, true),
        (2, LEVEL, -6.0, 60, true),
        (3, LEVEL, -7.5, 0, false),
    ] {
        change(tour, |arena, picture, sequence| {
            let strip = Strip::Track(anim::audio_tracks(sequence)[strip]);
            let time = Time::from_frames(frame, sequence.rate);
            let edit = if keyed && frame == 0 {
                strip.key_here(arena, picture, sequence, time, Ease::Linear)
            } else {
                strip.set(arena, picture, sequence, channel, value, time, Ease::Linear)
            };
            edit.expect("an edit")
        })?;
    }
    Ok(())
}

/// A device that plays as much as a screen refresh takes each time it is
/// fed, so the meters have something to show.
struct Speakers(NullAudio);

impl AudioSink for Speakers {
    fn info(&self) -> &AudioStreamInfo {
        self.0.info()
    }
    fn free_frames(&self) -> usize {
        self.0.free_frames()
    }
    fn queued_frames(&self) -> usize {
        self.0.queued_frames()
    }
    fn push(&mut self, samples: &[f32]) -> usize {
        let pushed = self.0.push(samples);
        self.0.advance(800);
        pushed
    }
    fn clear(&mut self) {
        self.0.clear();
    }
    fn replace(&mut self, samples: &[f32]) {
        self.0.replace(samples);
    }
    fn set_playing(&mut self, playing: bool) {
        self.0.set_playing(playing);
    }
    fn set_volume(&mut self, volume: f32) {
        self.0.set_volume(volume);
    }
    fn played_frames(&self) -> u64 {
        self.0.played_frames()
    }
    fn underruns(&self) -> u64 {
        0
    }
    fn realtime(&self) -> RealtimeStatus {
        self.0.realtime()
    }
}

/// A picture of the mixer while the timeline runs.
fn playing(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let path = tour.dir.join(format!("{name}.png"));
    let speakers = Speakers(NullAudio::new(anim::MIX_RATE, 2, 24_000));
    tour.runtime.engine.audio = Some(Box::new(speakers));
    tour.camera.shoot_after(&mut tour.runtime, &path, 30)?;
    tour.taken(path);
    Ok(())
}

/// The popup of `strip`, some of its effects on.
fn effects_shown(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    // The button of the strip that is leftmost.
    let button = super::paint_dialogs::texts(tour)
        .into_iter()
        .filter(|(text, _)| text == "Effects")
        .map(|(_, rect)| rect.center())
        .min_by(|a, b| a.x.total_cmp(&b.x))
        .ok_or("no Effects button is drawn")?;
    tour.camera.click(button);
    tour.settle();
    tour.shoot_entering(name, 12)?;
    tour.camera.click(egui::pos2(4.0, 4.0));
    tour.settle();
    Ok(())
}

/// Effects on the first voice, on Dialogue and on Master.
fn effects_on(tour: &mut Tour<'_>) -> Result<(), String> {
    change(tour, |_, picture, sequence| {
        let mut after = sequence.clone();
        let voice = Strip::Track(anim::audio_tracks(sequence)[0]);
        for (strip, name, value) in [
            (voice, effects::LOW_CUT, 80.0),
            (voice, effects::LOW, -3.0),
            (voice, effects::HIGH, 2.5),
            (voice, effects::COMPRESSOR, 40.0),
            (voice, effects::REVERB, 15.0),
            (voice, effects::SIZE, 30.0),
            (Strip::Group(Group::Dialogue), effects::REVERB, 10.0),
            (Strip::Master, effects::COMPRESSOR, 20.0),
        ] {
            strip.set_effect(&mut after, name, value);
        }
        anim::set(picture, after, "Effects")
    })
}

/// `SUE_SNAPSHOT_ONLY=mixer`.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1600, 1000];
    super::open_paint(tour);
    tour.settle();
    timeline(tour)?;
    sounds(tour)?;
    tour.paint_command("view.fit");
    tour.paint_command("anim.first");
    tour.runtime.shell.clear_notices();
    tour.paint_command("window.audio_mixer");
    tour.shoot_entering("mixer-1-open", 12)?;
    effects_shown(tour, "mixer-1-effects-off")?;
    effects_on(tour)?;
    effects_shown(tour, "mixer-1-effects")?;
    // The strip picked shows its keys to the graph editor too.
    click(tour, "Theme")?;
    for _ in 0..24 {
        tour.paint_command("anim.next");
    }
    tour.shoot_entering("mixer-2-picked", 12)?;
    tour.paint_command("anim.graph");
    tour.shoot_entering("mixer-3-graph", 12)?;
    tour.paint_command("anim.graph");
    tour.settle();
    tour.paint_command("anim.play");
    playing(tour, "mixer-4-playing")?;
    // Far too loud: the mark over Master's meter.
    change(tour, |arena, picture, sequence| {
        Strip::Master
            .set(
                arena,
                picture,
                sequence,
                LEVEL,
                12.0,
                Time::ZERO,
                Ease::Linear,
            )
            .expect("an edit")
    })?;
    playing(tour, "mixer-5-overload")?;
    tour.paint_command("anim.play");
    tour.paint_command("edit.undo");
    tour.paint_command("anim.export.audio");
    tour.settle();
    click(
        tour,
        "Also write Dialogue, Music and Effects as files of their own",
    )?;
    tour.shoot_entering("mixer-6-export", 12)?;
    click(tour, "Cancel")?;
    tour.settle();
    tour.camera.size = [1024, 600];
    tour.settle();
    tour.shoot_entering("mixer-7-small", 12)?;
    tour.set("display.interface", RiceValue::Text("tablet".to_owned()));
    for (name, size) in [("wide", [1180, 820]), ("tall", [820, 1180])] {
        tour.camera.size = size;
        tour.settle();
        tour.paint_command("anim.audio.mixer");
        tour.shoot_entering(&format!("mixer-8-tablet-{name}"), 12)?;
    }
    tour.set("display.interface", RiceValue::Text("phone".to_owned()));
    for (name, size) in [("tall", [360, 740]), ("short", [740, 360])] {
        tour.camera.size = size;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
        tour.paint_command("anim.audio.mixer");
        tour.shoot_entering(&format!("mixer-9-phone-{name}"), 12)?;
        effects_shown(tour, &format!("mixer-9-phone-{name}-effects"))?;
    }
    // The same palettes as the desktop has, on a tablet and a phone.
    let mode = |name: &str| RiceValue::Text(name.to_owned());
    tour.set(sue_paint::simple::MODE_KEY, mode("studio"));
    for (name, interface, size) in [
        ("tablet", "tablet", [1180, 820]),
        ("phone", "phone", [360, 740]),
    ] {
        tour.set("display.interface", mode(interface));
        tour.camera.size = size;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
        tour.paint_command("anim.audio.mixer");
        tour.shoot_entering(&format!("mixer-10-studio-{name}"), 12)?;
        effects_shown(tour, &format!("mixer-10-studio-{name}-effects"))?;
    }
    Ok(())
}

/// A timeline of four seconds on the sample picture.
pub(super) fn timeline(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let arena = &cx.world.arena;
            let picture = arena
                .iter()
                .find(|(_, entity)| sue_model::picture::size(entity).is_some())
                .map(|(_, entity)| entity.id())
                .ok_or("no picture")?;
            let edit = anim::new_timeline(arena, picture, 24, 96);
            cx.apply(sue_wm::ArenaEdit(edit))
                .map(|_| ())
                .map_err(|error| error.to_string())
        })
}
