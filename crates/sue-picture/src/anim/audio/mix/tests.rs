//! The mix is checked against sums worked out by hand: levels, pan, mute
//! and solo, groups, keyed fades, stems and the way it is kept.

use super::*;
use crate::anim::audio::effects::{self, COMPRESSOR, LOW_CUT, REVERB, SIZE};
use crate::anim::audio::rack::Rack;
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

fn effect(arena: &mut Arena, picture: EntityId, strip: Strip, name: &str, value: f64) {
    change(arena, picture, |sequence| {
        strip.set_effect(sequence, name, value);
    });
}

/// Three voices of words and pauses in stereo, `seconds` long.
fn voices(seconds: usize) -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let picture = Entity::empty("Animation", sue_model::class::IMAGE);
    let id = picture.id();
    arena.insert(picture);
    let mut sequence = Sequence::new(Rate::FPS_24, MIX_RATE);
    for (index, hertz) in [180.0_f64, 310.0, 95.0].into_iter().enumerate() {
        let wave: Vec<f32> = (0..SECOND * seconds)
            .flat_map(|i| {
                let t = i as f64 / f64::from(MIX_RATE);
                let word = (t * (1.3 + index as f64 * 0.4)).sin().max(0.0);
                let turn = std::f64::consts::TAU * hertz * t;
                let value = (turn.sin() + (turn * 7.03).sin() * 0.4) * word * 0.25;
                [value as f32, (value * 0.6) as f32]
            })
            .collect();
        let pcm = PCMFloat1D::new(MIX_RATE, 2, wave).unwrap();
        let (edit, _) = add_audio(id, &sequence, "Voice", pcm, 0);
        UndoStack::new().apply(&mut arena, edit).unwrap();
        sequence = seq(&arena, id);
        set_group(&mut sequence, index, Some(Group::ALL[index]));
        UndoStack::new()
            .apply(&mut arena, anim::set(id, sequence.clone(), "Group"))
            .unwrap();
    }
    (arena, id)
}

/// Every effect on a track, a group and Master.
fn all_effects(arena: &mut Arena, id: EntityId) {
    for (strip, name, value) in [
        (Strip::Track(0), LOW_CUT, 90.0),
        (Strip::Track(0), effects::LOW, -4.0),
        (Strip::Track(0), COMPRESSOR, 60.0),
        (Strip::Track(1), effects::HIGH, 5.0),
        (Strip::Track(1), REVERB, 30.0),
        (Strip::Track(1), SIZE, 20.0),
        (Strip::Group(Group::Dialogue), REVERB, 40.0),
        (Strip::Group(Group::Dialogue), SIZE, 0.0),
        (Strip::Master, effects::MID, 2.0),
        (Strip::Master, COMPRESSOR, 30.0),
    ] {
        effect(arena, id, strip, name, value);
    }
}

/// The mix as it was made before strips had effects, sample for sample.
fn before_effects(mixer: &Mixer, out: &mut [f32]) {
    const BLOCK: usize = 512;
    for (index, out) in out.chunks_mut(BLOCK * 2).enumerate() {
        let first = (index * BLOCK) as u64;
        let (at, range) = (At::From(first), first..first + out.len() as u64 / 2);
        for group in [None].into_iter().chain(Group::ALL.map(Some)) {
            let mut sum = [0.0; BLOCK * 2];
            let sum = &mut sum[..out.len()];
            for lane in mixer.tracks.iter().filter(|lane| lane.group == group) {
                let mut own = [0.0; BLOCK * 2];
                let own = &mut own[..out.len()];
                lane.add(at, range.clone(), own);
                lane.bus.fader.apply(at, own);
                for (sum, value) in sum.iter_mut().zip(own) {
                    *sum += *value;
                }
            }
            if let Some(group) = group {
                mixer.groups[group as usize].fader.apply(at, sum);
            }
            for (sum, value) in out.iter_mut().zip(sum) {
                *sum += *value;
            }
        }
        mixer.master.fader.apply(at, out);
    }
}

#[test]
fn a_strip_without_effects_gives_the_samples_it_always_gave() {
    let (mut arena, id) = voices(3);
    let check = |arena: &Arena| {
        let mixer = mixer(arena, id);
        let mut found = vec![0.0; SECOND * 6];
        mixer.raw(0, &mut found);
        let mut wanted = vec![0.0; found.len()];
        before_effects(&mixer, &mut wanted);
        let bits = |sound: &[f32]| sound.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert!(bits(&found) == bits(&wanted));
        found
    };
    check(&arena);
    turn(&mut arena, id, Strip::Track(0), LEVEL, -7.3);
    turn(&mut arena, id, Strip::Track(1), PAN, 0.4);
    turn(&mut arena, id, Strip::Group(Group::Effects), LEVEL, 2.1);
    turn(&mut arena, id, Strip::Master, PAN, -0.2);
    let moved = check(&arena);
    // An effect that was on and is off again leaves nothing behind.
    effect(&mut arena, id, Strip::Master, REVERB, 30.0);
    effect(&mut arena, id, Strip::Master, REVERB, 0.0);
    assert!(check(&arena) == moved);
}

#[test]
fn a_start_anywhere_gives_the_samples_of_the_whole() {
    let (mut arena, id) = voices(9);
    all_effects(&mut arena, id);
    turn(&mut arena, id, Strip::Track(1), LEVEL, -3.0);
    let whole = anim::mix(&arena, &seq(&arena, id)).unwrap();
    let whole = whole.samples();
    assert!(whole.iter().any(|sample| sample.abs() > 0.1));
    // One mixer that goes on, in pieces of any size.
    let going = mixer(&arena, id);
    let mut out = Vec::new();
    for frames in [1, 511, 512, 513, 7, 40_000, 1_024, 70_001]
        .into_iter()
        .cycle()
    {
        let first = out.len() / 2;
        let frames = frames.min(whole.len() / 2 - first);
        if frames == 0 {
            break;
        }
        let mut part = vec![0.0; frames * 2];
        going.render(first as u64, &mut part);
        out.extend(part);
    }
    assert!(out == whole, "in pieces");
    // A new mixer for each start, then one that jumps about.
    let jumps = mixer(&arena, id);
    for (first, frames) in [
        (300_000, 2_000),
        (0, 700),
        (150_333, 1_601),
        (150_000, 90_000),
        (431_000, 3_000),
        (72_704, 4_096),
        (5, 1),
    ] {
        let wanted = &whole[first * 2..(first + frames) * 2];
        for mixer in [&mixer(&arena, id), &jumps] {
            let mut part = vec![0.0; frames * 2];
            mixer.render(first as u64, &mut part);
            assert!(part == wanted, "from {first}");
        }
    }
    // Backwards, and between two samples.
    let mut back = vec![0.0; 6_000];
    going.mapped(&mut back, |index| (200_000 - index) as f64);
    let mut half = vec![0.0; 2_000];
    going.mapped(&mut half, |index| 90_000.0 + index as f64 * 1.5);
    let mut raw = vec![0.0; whole.len()];
    going.raw(0, &mut raw);
    for (index, frame) in back.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!(frame[0], raw[(200_000 - index) * 2]);
    }
    for (index, frame) in half.as_chunks::<2>().0.iter().enumerate() {
        let at = 90_000 + index * 3 / 2;
        let (a, b) = (raw[at * 2], raw[at * 2 + 2]);
        let wanted = if index % 2 == 0 { a } else { a + (b - a) * 0.5 };
        assert_eq!(frame[0], wanted);
    }
}

#[test]
fn a_run_in_is_as_good_as_playing_from_the_first_frame() {
    // The largest hall behind the strongest compressor, for a minute.
    let mut effects = effects::Effects::default();
    for (name, value) in [
        (LOW_CUT, 40.0),
        (effects::LOW, 12.0),
        (COMPRESSOR, 100.0),
        (REVERB, 100.0),
        (SIZE, 100.0),
    ] {
        effects.set(name, value);
    }
    let sound = |first: u64, out: &mut [f32], _: Option<&mut [f32]>| {
        for (index, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let t = (first + index as u64) as f64 / f64::from(MIX_RATE);
            let word = (t * 1.7).sin().max(0.0) * (t * 0.31).cos().powi(2);
            let value = ((t * 1_400.0).sin() + (t * 380.0).sin()) * word * 0.4;
            *frame = [value as f32, (value * 0.8) as f32];
        }
    };
    let plan = effects::Plan::new(effects).unwrap();
    let mut chain = effects::Chain::new(&plan);
    let rack = Rack::new(effects, 0).unwrap();
    let late = plan.late() as usize;
    let mut before = [0.0; effects::BLOCK * 2];
    let mut worst = 0.0_f32;
    let mut loudest = 0.0_f32;
    for block in 0..5_600_u64 {
        let first = block * effects::BLOCK as u64;
        let mut whole = [0.0; effects::BLOCK * 2];
        sound(first, &mut whole, None);
        chain.run(&plan, &mut whole, None);
        if block > 0 {
            let mut parts = [0.0; effects::BLOCK * 2];
            let at = At::From(first - effects::BLOCK as u64);
            rack.read(at, &mut parts, &mut |first, out, key| {
                sound(first, out, key)
            });
            let wanted = before[late * 2..].iter().chain(&whole[..late * 2]);
            for (found, wanted) in parts.iter().zip(wanted) {
                worst = worst.max((found - wanted).abs());
                loudest = loudest.max(wanted.abs());
            }
        }
        before = whole;
    }
    let apart = 20.0 * (worst / loudest).log10();
    println!("a run-in is {apart:.1} dB beside playing it all");
    assert!(apart < -80.0, "{apart:.1} dB");
}

#[test]
fn a_reverb_sounds_on_after_the_last_clip_and_then_ends() {
    let (mut arena, _, id) = scene(&[[0.4; 2]]);
    let clip_ends = SECOND as u64;
    assert_eq!(mixer(&arena, id).end(), Some(clip_ends));
    effect(&mut arena, id, Strip::Master, REVERB, 50.0);
    let mix = mixer(&arena, id);
    let end = mix.end().unwrap();
    assert!(end > clip_ends + SECOND as u64 / 2 && end < clip_ends + SECOND as u64 * 2);
    assert!(mix.intersects(clip_ends + 1_000..clip_ends + 2_000));
    assert!(!mix.intersects(end..end + 1_000));
    let mut tail = vec![0.0; 40_000 * 4];
    mix.render(clip_ends, &mut tail);
    let top = |range: std::ops::Range<usize>| {
        tail[range]
            .iter()
            .fold(0.0_f32, |top, value| top.max(value.abs()))
    };
    let after = (end - clip_ends) as usize * 2;
    assert!(top(0..4_800) > 0.05);
    assert!(
        top(after..after + 2_000) < 0.4 * 1e-4,
        "{}",
        top(after..after + 2_000)
    );
    assert_eq!(
        anim::mix(&arena, &seq(&arena, id)).unwrap().frames() as u64,
        end
    );
}

#[test]
fn the_files_of_the_groups_add_up_to_the_mix_through_masters_effects() {
    let (mut arena, id) = voices(4);
    all_effects(&mut arena, id);
    effect(&mut arena, id, Strip::Master, COMPRESSOR, 100.0);
    effect(&mut arena, id, Strip::Master, REVERB, 40.0);
    effect(&mut arena, id, Strip::Master, SIZE, 0.0);
    let mix = mixer(&arena, id);
    let mut full = vec![0.0; SECOND * 8];
    mix.raw(0, &mut full);
    let mut sum = vec![0.0; full.len()];
    let mut stem = vec![0.0; full.len()];
    for group in Group::ALL {
        mix.raw_stem(Stem::Group(group), 0, &mut stem);
        assert!(stem.iter().any(|value| value.abs() > 0.01));
        for (sum, value) in sum.iter_mut().zip(&stem) {
            *sum += *value;
        }
    }
    let worst = full
        .iter()
        .zip(&sum)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(worst < 2e-6, "{worst} off");
}

#[test]
fn an_effect_belongs_to_its_strip_alone() {
    let (mut arena, id) = voices(3);
    let mut plain = vec![0.0; SECOND * 4];
    mixer(&arena, id).render(0, &mut plain);
    // Effects without anything on are not there at all.
    effect(&mut arena, id, Strip::Track(1), SIZE, 90.0);
    assert!(mixer(&arena, id).open);
    let mut same = vec![0.0; plain.len()];
    mixer(&arena, id).render(0, &mut same);
    assert!(same == plain);
    // The others' own files stay as they are, bit for bit.
    let stem = |arena: &Arena, group| {
        let mut out = vec![0.0; SECOND * 4];
        mixer(arena, id).stem(Stem::Group(group), 0, &mut out);
        out
    };
    let [talk, song, noise] = Group::ALL.map(|group| stem(&arena, group));
    effect(&mut arena, id, Strip::Track(1), COMPRESSOR, 80.0);
    assert!(stem(&arena, Group::Dialogue) == talk);
    assert!(stem(&arena, Group::Music) != song);
    assert!(stem(&arena, Group::Effects) == noise);
    // The meters show what comes out of the effects.
    let peaks = mixer(&arena, id).peaks(0..SECOND as u64 * 2);
    let top = |samples: &[f32]| samples.iter().fold(0.0_f32, |top, v| top.max(v.abs()));
    let song = stem(&arena, Group::Music);
    assert_eq!(peaks.of(Strip::Track(1))[0], top(&song));
    assert_eq!(peaks.of(Strip::Group(Group::Music))[0], top(&song));
}

#[test]
fn a_value_held_is_heard_and_the_rest_goes_on_from_what_is_known() {
    let (mut arena, id) = voices(6);
    all_effects(&mut arena, id);
    let sequence = seq(&arena, id);
    let playing = mixer(&arena, id);
    let mut out = vec![0.0; 40_000];
    playing.render(100_000, &mut out);
    for (strip, name, value) in [
        (Strip::Track(0), LEVEL, -5.0),
        (Strip::Track(0), COMPRESSOR, 10.0),
        (Strip::Track(1), SIZE, 70.0),
        (Strip::Group(Group::Dialogue), LOW_CUT, 120.0),
        (Strip::Master, REVERB, 25.0),
        (Strip::Master, PAN, 0.5),
    ] {
        let fresh = Mixer::held(&arena, &sequence, Some((strip, name, value)));
        let mut kept = Mixer::held(&arena, &sequence, Some((strip, name, value)));
        kept.keep(&playing);
        let mut wanted = vec![0.0; 30_000];
        fresh.render(104_000, &mut wanted);
        let mut found = vec![0.0; wanted.len()];
        kept.render(104_000, &mut found);
        assert!(found == wanted, "{strip:?} {name}");
        let mut before = vec![0.0; wanted.len()];
        playing.render(104_000, &mut before);
        assert!(found != before, "{strip:?} {name} is heard");
        // And it is what is kept once it is let go.
        let mut after = arena.clone();
        if name == LEVEL || name == PAN {
            turn(
                &mut after,
                id,
                strip,
                if name == PAN { PAN } else { LEVEL },
                value,
            );
        } else {
            effect(&mut after, id, strip, name, value);
        }
        mixer(&after, id).render(104_000, &mut found);
        assert!(found == wanted, "{strip:?} {name}, let go");
        assert_ne!(
            revision(&after, &seq(&after, id)),
            revision(&arena, &sequence)
        );
    }
}

#[test]
fn effects_are_saved_and_undone() {
    let (mut arena, _, id) = scene(&[[0.5; 2]]);
    let before = seq(&arena, id);
    let mut after = before.clone();
    Strip::Track(0).set_effect(&mut after, LOW_CUT, 80.0);
    Strip::Master.set_effect(&mut after, REVERB, 15.0);
    let edit = SequenceEdit::between(id, "Effects", &before, &after).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let mut types = ComponentRegistry::new();
    sue_model::register(&mut types);
    let reopened = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&types)
        .unwrap();
    let read = seq(&reopened, id);
    assert_eq!(read, after);
    assert_eq!(Strip::Track(0).effects(&read).get(LOW_CUT), 80.0);
    assert_eq!(anim::mix(&reopened, &read), anim::mix(&arena, &after));
    history.undo(&mut arena).unwrap();
    assert_eq!(seq(&arena, id), before);
}

/// Twelve tracks of a minute, all of it on or none.
#[test]
#[ignore = "a benchmark"]
fn speed_of_twelve_tracks_with_and_without_effects() {
    let mut arena = Arena::new();
    let picture = Entity::empty("Animation", sue_model::class::IMAGE);
    let id = picture.id();
    arena.insert(picture);
    let mut sequence = Sequence::new(Rate::FPS_24, MIX_RATE);
    let seconds = 60;
    for index in 0..12 {
        let wave: Vec<f32> = (0..SECOND * seconds)
            .map(|i| (i as f32 * (0.01 + index as f32 * 0.003)).sin() * 0.07)
            .collect();
        let pcm = PCMFloat1D::new(MIX_RATE, 1, wave).unwrap();
        let (edit, _) = add_audio(id, &sequence, "Track", pcm, 0);
        UndoStack::new().apply(&mut arena, edit).unwrap();
        sequence = seq(&arena, id);
    }
    let time = |label: &str, sequence: &Sequence, first: u64, frames: usize| {
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let mixer = Mixer::new(&arena, sequence);
            let start = sue_core::clock::Instant::now();
            let mut block = vec![0.0; 2_048];
            for at in (0..frames).step_by(1_024) {
                mixer.render(first + at as u64, &mut block);
            }
            best = best.min(start.elapsed().as_secs_f64() * 1_000.0);
        }
        let sound = frames as f64 / f64::from(MIX_RATE) * 1_000.0;
        println!("{label}: {best:.1} ms, {:.0} times real time", sound / best);
    };
    let minute = SECOND * seconds;
    time("without", &sequence, 0, minute);
    let set = |names: &[(&str, f64)]| {
        let mut sequence = sequence.clone();
        for track in 0..12 {
            for (name, value) in names {
                Strip::Track(track).set_effect(&mut sequence, name, *value);
            }
        }
        sequence
    };
    let tone = [
        (LOW_CUT, 80.0),
        (effects::LOW, 3.0),
        (effects::MID, 2.0),
        (effects::HIGH, 3.0),
    ];
    time("Low Cut and Equalizer", &set(&tone), 0, minute);
    time("Compressor", &set(&[(COMPRESSOR, 50.0)]), 0, minute);
    time("Reverb", &set(&[(REVERB, 30.0)]), 0, minute);
    let mut all = tone.to_vec();
    all.extend([(COMPRESSOR, 50.0), (REVERB, 30.0)]);
    time("all", &set(&all), 0, minute);
    all.push((SIZE, 100.0));
    let hall = set(&all);
    time("all, largest room", &hall, 0, minute);
    time(
        "a start in the middle, all",
        &set(&all[..6]),
        1_400_000,
        1_024,
    );
    time(
        "a start in the middle, largest room",
        &hall,
        1_400_000,
        1_024,
    );
    let mut master = hall.clone();
    Strip::Master.set_effect(&mut master, REVERB, 30.0);
    Strip::Master.set_effect(&mut master, SIZE, 100.0);
    time("and on Master too", &master, 1_400_000, 1_024);
    // A fader that moves while all of it plays.
    let playing = Mixer::new(&arena, &master);
    let mut block = vec![0.0; 2_048];
    playing.render(1_400_000, &mut block);
    for (strip, name, value) in [
        (Strip::Track(3), LEVEL, -4.0),
        (Strip::Track(3), COMPRESSOR, 20.0),
        (Strip::Master, SIZE, 40.0),
    ] {
        let start = sue_core::clock::Instant::now();
        let mut held = Mixer::held(&arena, &master, Some((strip, name, value)));
        held.keep(&playing);
        held.render(1_401_000, &mut block);
        let took = start.elapsed().as_secs_f64() * 1_000.0;
        println!("{strip:?} {name} held: {took:.1} ms");
    }
}
