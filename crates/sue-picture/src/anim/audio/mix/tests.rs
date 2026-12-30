//! The mix is checked against sums worked out by hand: levels, pan, mute
//! and solo, groups, keyed fades, stems and the way it is kept.

use super::*;
use crate::anim::audio::{Mixer, Stem, sample_at};
use crate::anim::motion::Ease;
use crate::anim::{self, add_audio, timeline};
use sue_core::{ComponentRegistry, PCMFloat1D, Rate, SueFile, UndoStack};

const SECOND: usize = MIX_RATE as usize;

/// A picture with one second of a steady value on each track.
fn scene(values: &[[f32; 2]]) -> (Arena, UndoStack<Arena>, EntityId) {
    let mut arena = Arena::new();
    let picture = Entity::empty("Animation", sue_model::class::IMAGE);
    let id = picture.id();
    arena.insert(picture);
    let mut history = UndoStack::new();
    for (index, value) in values.iter().enumerate() {
        let sequence = timeline(&arena, id)
            .cloned()
            .unwrap_or_else(|| Sequence::new(Rate::FPS_24, MIX_RATE));
        let pcm = PCMFloat1D::new(MIX_RATE, 2, value.repeat(SECOND)).unwrap();
        let (edit, _) = add_audio(id, &sequence, &format!("Take {index}"), pcm, 0);
        history.apply(&mut arena, edit).unwrap();
    }
    (arena, history, id)
}

fn seq(arena: &Arena, picture: EntityId) -> Sequence {
    timeline(arena, picture).unwrap().clone()
}

fn change(arena: &mut Arena, picture: EntityId, edit: impl FnOnce(&mut Sequence)) {
    let mut sequence = seq(arena, picture);
    edit(&mut sequence);
    UndoStack::new()
        .apply(arena, anim::set(picture, sequence, "Test"))
        .unwrap();
}

fn turn(arena: &mut Arena, picture: EntityId, strip: Strip, channel: &'static str, value: f64) {
    let sequence = seq(arena, picture);
    let edit = strip
        .set(
            arena,
            picture,
            &sequence,
            channel,
            value,
            Time::ZERO,
            Ease::Linear,
        )
        .unwrap();
    UndoStack::new().apply(arena, edit).unwrap();
}

fn mixer(arena: &Arena, picture: EntityId) -> Mixer {
    Mixer::new(arena, timeline(arena, picture).unwrap())
}

fn heard(arena: &Arena, picture: EntityId, at: u64) -> [f32; 2] {
    let mut out = [0.0; 2];
    mixer(arena, picture).render(at, &mut out);
    out
}

fn near(found: [f32; 2], wanted: [f32; 2]) {
    for side in 0..2 {
        assert!(
            (found[side] - wanted[side]).abs() < 1e-6,
            "{found:?} instead of {wanted:?}"
        );
    }
}

#[test]
fn levels_are_decibels_and_a_pan_turns_the_other_side_down() {
    assert_eq!(gain(0.0), 1.0);
    assert!((gain(-6.0) - 0.501_187_2).abs() < 1e-6);
    assert!((gain(6.0) - 1.995_262_3).abs() < 1e-6);
    assert_eq!(gain(SILENT), 0.0);
    let (mut arena, _, id) = scene(&[[0.4, 0.2]]);
    near(heard(&arena, id, 100), [0.4, 0.2]);
    turn(&mut arena, id, Strip::Track(0), LEVEL, -6.0);
    near(heard(&arena, id, 100), [0.200_474_9, 0.100_237_4]);
    turn(&mut arena, id, Strip::Track(0), LEVEL, 0.0);
    for (pan, wanted) in [
        (-1.0, [0.4, 0.0]),
        (-0.5, [0.4, 0.1]),
        (0.0, [0.4, 0.2]),
        (0.25, [0.3, 0.2]),
        (1.0, [0.0, 0.2]),
    ] {
        turn(&mut arena, id, Strip::Track(0), PAN, pan);
        near(heard(&arena, id, 100), wanted);
    }
    turn(&mut arena, id, Strip::Track(0), PAN, 0.0);
    turn(&mut arena, id, Strip::Track(0), LEVEL, SILENT);
    assert!(mixer(&arena, id).end().is_none(), "nothing is left to play");
}

#[test]
fn a_mixer_that_is_not_used_changes_no_sample() {
    let mut arena = Arena::new();
    let picture = Entity::empty("Animation", sue_model::class::IMAGE);
    let id = picture.id();
    arena.insert(picture);
    let mut plain = vec![0.0_f32; SECOND * 2];
    let mut sequence = Sequence::new(Rate::FPS_24, MIX_RATE);
    for (hertz, level) in [(441.0, 0.31), (97.3, 0.27), (1234.5, 0.19)] {
        let wave: Vec<f32> = (0..SECOND)
            .flat_map(|i| {
                let t = i as f64 / f64::from(MIX_RATE);
                let value = (std::f64::consts::TAU * hertz * t).sin() as f32 * level;
                [value, -value * 0.7]
            })
            .collect();
        for (sum, value) in plain.iter_mut().zip(&wave) {
            *sum += *value;
        }
        let pcm = PCMFloat1D::new(MIX_RATE, 2, wave).unwrap();
        let (edit, _) = add_audio(id, &sequence, "Tone", pcm, 0);
        UndoStack::new().apply(&mut arena, edit).unwrap();
        sequence = seq(&arena, id);
    }
    assert_eq!(anim::mix(&arena, &sequence).unwrap().samples(), plain);
    // Groups with their faders at rest do not change it either.
    set_group(&mut sequence, 0, Some(Group::Dialogue));
    set_group(&mut sequence, 2, Some(Group::Effects));
    assert_eq!(anim::mix(&arena, &sequence).unwrap().samples(), plain);
}

#[test]
fn mute_wins_over_solo_and_a_soloed_group_brings_its_tracks() {
    let (mut arena, _, id) = scene(&[[0.1; 2], [0.2; 2], [0.4; 2]]);
    change(&mut arena, id, |seq| {
        set_group(seq, 0, Some(Group::Dialogue));
        set_group(seq, 1, Some(Group::Music));
    });
    let level = |edit: &dyn Fn(&mut Sequence)| {
        let mut sequence = seq(&arena, id);
        edit(&mut sequence);
        let mut out = [0.0; 2];
        Mixer::new(&arena, &sequence).render(9, &mut out);
        assert_eq!(out[0], out[1]);
        (out[0] * 10.0).round() as i32
    };
    let (one, two, three) = (Strip::Track(0), Strip::Track(1), Strip::Track(2));
    let talk = Strip::Group(Group::Dialogue);
    let song = Strip::Group(Group::Music);
    assert_eq!(level(&|_| {}), 7);
    assert_eq!(level(&|s| two.set_solo(s, true)), 2);
    assert_eq!(level(&|s| talk.set_solo(s, true)), 1);
    let both = |s: &mut Sequence| {
        talk.set_solo(s, true);
        three.set_solo(s, true);
    };
    assert_eq!(level(&both), 5);
    let muted = |s: &mut Sequence| {
        one.set_solo(s, true);
        one.set_muted(s, true);
    };
    assert_eq!(level(&muted), 0, "soloed, but muted: silence");
    let group_muted = |s: &mut Sequence| {
        two.set_solo(s, true);
        three.set_solo(s, true);
        song.set_muted(s, true);
    };
    assert_eq!(
        level(&group_muted),
        4,
        "a muted group mutes its soloed track"
    );
    assert_eq!(level(&|s| song.set_muted(s, true)), 5);
    assert_eq!(level(&|s| Strip::Master.set_muted(s, true)), 0);
    let mut sequence = seq(&arena, id);
    Strip::Master.set_solo(&mut sequence, true);
    assert_eq!(sequence, seq(&arena, id), "Master cannot be soloed");
    two.set_solo(&mut sequence, true);
    let heard = Strip::all(&sequence)
        .into_iter()
        .map(|strip| strip.heard(&sequence))
        .collect::<Vec<_>>();
    assert_eq!(heard, [false, true, false, false, true, false, true]);
}

#[test]
fn keyed_fades_are_the_same_from_every_start_and_exact_on_the_key() {
    let (mut arena, mut history, id) = scene(&[[0.5; 2]]);
    let at = |frame| Time::from_frames(frame, Rate::FPS_24);
    let strip = Strip::Track(0);
    let first = strip.key_here(&arena, id, &seq(&arena, id), at(0), Ease::Linear);
    history.apply(&mut arena, first.unwrap()).unwrap();
    for (frame, level, ease) in [(6, -20.0, Ease::Hold), (12, -40.0, Ease::Linear)] {
        let edit = strip.set(&arena, id, &seq(&arena, id), LEVEL, level, at(frame), ease);
        history.apply(&mut arena, edit.unwrap()).unwrap();
    }
    assert_eq!(strip.keyed(&arena, &seq(&arena, id)), [true, true]);
    let [level, _] = strip.values(&arena, &seq(&arena, id), at(3));
    assert!((level + 10.0).abs() < 1e-9);
    let mix = mixer(&arena, id);
    let mut whole = vec![0.0; SECOND * 2];
    mix.render(0, &mut whole);
    let sample = |frame| sample_at(frame, Rate::FPS_24) as usize;
    let value = |index: usize| f64::from(whole[index * 2]);
    for (index, db) in [
        (0, 0.0),
        (sample(3), -10.0),
        (sample(6), -20.0),
        (sample(12) - 16, -20.0),
        (sample(12), -40.0),
        (sample(20), -40.0),
    ] {
        let wanted = 0.5 * 10_f64.powf(db / 20.0);
        assert!(
            (value(index) - wanted).abs() < 1e-7,
            "sample {index}: {} instead of {wanted}",
            value(index)
        );
    }
    // Off the grid the fade is a hair from the true curve, never a step.
    let worst = (0..sample(6))
        .map(|i| {
            let wanted = 0.5 * 10_f64.powf(-(i as f64) / sample(6) as f64);
            (value(i) - wanted).abs()
        })
        .fold(0.0, f64::max);
    assert!(worst < 1e-6, "{worst} off");
    for (from, frames) in [(1, 1), (777, 1_025), (sample(12) - 5, 40), (20_000, 5_000)] {
        let mut part = vec![0.0; frames * 2];
        mix.render(from as u64, &mut part);
        assert_eq!(part, whole[from * 2..(from + frames) * 2]);
    }
    // The other way, and at half speed.
    let mut back = vec![0.0; 2_000];
    mix.mapped(&mut back, |i| (sample(6) - i) as f64);
    for (i, frame) in back.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!(frame[0], whole[(sample(6) - i) * 2]);
    }
}

#[test]
fn groups_add_up_to_the_mix_and_master_turns_them_all_down() {
    let (mut arena, _, id) = scene(&[[0.11, 0.07], [0.23, 0.19], [0.05, 0.31], [0.13, 0.02]]);
    change(&mut arena, id, |seq| {
        set_group(seq, 0, Some(Group::Dialogue));
        set_group(seq, 1, Some(Group::Music));
        set_group(seq, 2, Some(Group::Effects));
        set_group(seq, 3, Some(Group::Effects));
    });
    turn(&mut arena, id, Strip::Track(1), LEVEL, 3.0);
    turn(&mut arena, id, Strip::Track(3), PAN, -0.4);
    turn(&mut arena, id, Strip::Group(Group::Effects), LEVEL, -4.5);
    turn(&mut arena, id, Strip::Master, LEVEL, -2.0);
    turn(&mut arena, id, Strip::Master, PAN, 0.2);
    let mix = mixer(&arena, id);
    let mut full = vec![0.0; 20_000];
    mix.stem(Stem::Master, 5, &mut full);
    let mut sum = vec![0.0; full.len()];
    let mut stem = vec![0.0; full.len()];
    for group in Group::ALL {
        mix.stem(Stem::Group(group), 5, &mut stem);
        assert!(stem.iter().any(|value| *value != 0.0));
        for (sum, value) in sum.iter_mut().zip(&stem) {
            *sum += *value;
        }
    }
    let worst = full
        .iter()
        .zip(&sum)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1e-6, "{worst} off");
    let left = 0.8
        * 10_f64.powf(-0.1)
        * (0.11 + 0.23 * 10_f64.powf(0.15) + (0.05 + 0.13) * 10_f64.powf(-0.225));
    assert!((f64::from(full[0]) - left).abs() < 1e-6);
    let peaks = mix.peaks(100..5_000);
    near(peaks.of(Strip::Master), [full[0], full[1]]);
    mix.stem(Stem::Group(Group::Music), 0, &mut stem);
    let master = 10_f64.powf(-0.1) as f32;
    let [left, right] = peaks.of(Strip::Group(Group::Music));
    near([left * master * 0.8, right * master], [stem[0], stem[1]]);
    near(peaks.of(Strip::Track(3)), [0.13, 0.02 * 0.6]);
}

#[test]
fn an_overload_is_turned_down_and_marked_and_never_cut() {
    let (mut arena, _, id) = scene(&[[0.9, 0.3], [0.9, 0.3]]);
    let mix = mixer(&arena, id);
    assert_eq!(mix.peaks(0..2_000).master, [1.8, 0.6]);
    // Both sides go down together, so the picture of the sound stays.
    near(heard(&arena, id, 24_000), [1.0, 1.0 / 3.0]);
    turn(&mut arena, id, Strip::Master, LEVEL, -6.0);
    assert!(mixer(&arena, id).peaks(0..2_000).master[0] < 1.0);
}

#[test]
fn a_mixer_is_undone_in_one_step_and_saved_with_its_keys() {
    let (mut arena, mut history, id) = scene(&[[0.5; 2], [0.25; 2]]);
    let before = seq(&arena, id);
    let music = Strip::Group(Group::Music);
    let count = arena.len();
    let edit = music
        .set(&arena, id, &before, LEVEL, -6.0, Time::ZERO, Ease::Linear)
        .unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(arena.len(), count + 1);
    assert_ne!(
        revision(&arena, &seq(&arena, id)),
        revision(&arena, &before)
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(seq(&arena, id), before);
    assert_eq!(arena.len(), count);
    history.redo(&mut arena).unwrap();
    let key = music.key_here(&arena, id, &seq(&arena, id), Time::SECOND, Ease::Smooth);
    history.apply(&mut arena, key.unwrap()).unwrap();
    change(&mut arena, id, |seq| {
        set_group(seq, 1, Some(Group::Music));
        Strip::Track(0).set_solo(seq, true);
        music.set_solo(seq, true);
    });
    let sequence = seq(&arena, id);
    let mix = anim::mix(&arena, &sequence).unwrap();
    near(
        [mix.samples()[0], mix.samples()[1]],
        [0.5 + 0.25 * gain(-6.0); 2],
    );

    let mut file = SueFile::new();
    file.set_arena(&arena);
    let mut types = ComponentRegistry::new();
    sue_model::register(&mut types);
    let reopened = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&types)
        .unwrap();
    assert_eq!(seq(&reopened, id), sequence);
    assert_eq!(anim::mix(&reopened, &sequence).unwrap(), mix);
    assert_eq!(music.keyed(&reopened, &sequence), [true, true]);
    assert_eq!(entities(&sequence).len(), 1);
}
