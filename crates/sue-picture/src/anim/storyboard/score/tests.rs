use super::*;
use crate::anim::{self, MIX_RATE, audio, setup};
use crate::doc;
use sue_core::txn::SetExtension;
use sue_core::{Entity, EntityId, PCMFloat1D, ReversibleTransaction, Time};
use sue_model::{Clip, Track};

fn canvas() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width: 8,
        height: 8,
        ..Default::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, picture)
}

fn add_take(arena: &mut Arena, picture: EntityId, name: &str, sign: f32) {
    setup::create_timeline(arena, picture, 12, 24, &setup::Settings::named(name))
        .apply(arena)
        .unwrap();
    // An untouched one-frame leader and tail surround three stereo blocks.
    let data = [1.0, 0.25, 0.5, 0.75, 1.0]
        .into_iter()
        .flat_map(|v| [sign * v, -sign * v].repeat(4000))
        .collect();
    let pcm = PCMFloat1D::new(MIX_RATE, 2, data).unwrap();
    let entity = Entity::new("Take", pcm);
    let mut clip = Clip::new(
        entity.id(),
        Time::from_samples(4000, MIX_RATE),
        Time::SECOND,
    );
    let pcm = entity
        .component(sue_core::ComponentKind::PCMFloat1D)
        .unwrap()
        .as_pcm()
        .unwrap();
    assert!(audio::set_timing(
        &mut clip,
        pcm,
        [1.0 / 12.0; 2],
        [2.0 / 48000.0; 2]
    ));
    audio::set_volume(&mut clip, 0.5);
    arena.insert(entity);
    let mut sequence = timeline(arena, picture).unwrap().clone();
    let mut track = Track::new(name, anim::AUDIO);
    track.insert(clip);
    sequence.tracks.push(track);
    SetExtension::set(picture, sequence).apply(arena).unwrap();
}

#[test]
fn held_dialogue_reverse_and_retiming_share_the_trimmed_faded_source_across_timelines() {
    let (mut arena, picture) = canvas();
    add_take(&mut arena, picture, "One", 1.0);
    add_take(&mut arena, picture, "Two", -1.0);
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 0, 0, "Still".into()).unwrap();
    board.panels[0].duration = 6;
    board.add(1, 3, 1, "Reverse".into()).unwrap();
    board.add(0, 1, 3, "Rush".into()).unwrap();
    board.panels[2].duration = 2;
    let score = board.score(&arena).unwrap();
    assert_eq!(score.samples(), 44_000);
    assert_eq!(score.at(6), 24_000);
    let mut all = vec![42.0; 44_010 * 2];
    score.render(0, &mut all);
    let pair = |frame: usize| [all[frame * 2], all[frame * 2 + 1]];
    assert_eq!(pair(3999), [0.0; 2]);
    assert_eq!(pair(4000), [0.0; 2]);
    assert_eq!(pair(4001), [0.125, -0.125]);
    assert_eq!(pair(8000), [0.25, -0.25]);
    assert_eq!(pair(15998), [0.375, -0.375]);
    assert_eq!(pair(15999), [0.0; 2]);
    assert_eq!(pair(16000), [0.0; 2]);
    assert_eq!(pair(23999), [0.0; 2]);
    assert_eq!(pair(24000), [0.0; 2]);
    assert_eq!(pair(24001), [-0.375, 0.375]);
    assert_eq!(pair(30000), [-0.25, 0.25]);
    assert_eq!(pair(35998), [-0.125, 0.125]);
    assert_eq!(pair(35999), [0.0; 2]);
    assert_eq!(pair(36000), [0.0; 2]);
    assert_eq!(pair(37000), [0.125, -0.125]);
    assert_eq!(pair(40000), [0.25, -0.25]);
    assert_eq!(pair(43000), [0.375, -0.375]);
    assert_eq!(pair(43999), [0.0; 2]);
    assert_eq!(pair(44009), [0.0; 2]);
    let mut pieces = vec![0.0; all.len()];
    for (i, part) in pieces.chunks_mut(997 * 2).enumerate() {
        score.render((i * 997) as u64, part);
    }
    assert!(all == pieces);
}

#[test]
fn silent_intervals_disabled_clips_zero_gain_and_muted_tracks_need_no_audio_stream() {
    let (mut arena, picture) = canvas();
    add_take(&mut arena, picture, "One", 1.0);
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 8, 12, "Empty".into()).unwrap();
    assert!(board.has_audio_tracks(&arena));
    assert!(board.score(&arena).is_none());
    board.panels[0].first = 1;
    assert!(board.score(&arena).is_some());
    let original = timeline(&arena, picture).unwrap().clone();
    for i in 0..3 {
        let mut sequence = original.clone();
        let track = sequence.tracks.last_mut().unwrap();
        match i {
            0 => track.muted = true,
            1 => track.clips_mut()[0].enabled = false,
            _ => audio::set_volume(&mut track.clips_mut()[0], 0.0),
        }
        SetExtension::set(picture, sequence)
            .apply(&mut arena)
            .unwrap();
        assert!(board.score(&arena).is_none());
    }
}

#[test]
fn adjacent_fractional_cuts_join_on_the_exact_timeline_sample() {
    let (mut arena, picture) = canvas();
    add_take(&mut arena, picture, "One", 1.0);
    let mut sequence = timeline(&arena, picture).unwrap().clone();
    sequence.rate = Rate::FPS_29_97;
    let full = anim::mix(&arena, &sequence).unwrap();
    SetExtension::set(picture, sequence)
        .apply(&mut arena)
        .unwrap();
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 0, 1, "First".into()).unwrap();
    board.add(0, 2, 4, "Second".into()).unwrap();
    let score = board.score(&arena).unwrap();
    assert_eq!(score.at(2), 3203);
    assert_eq!(score.samples(), 8008);
    let mut out = vec![0.0; 16016];
    score.render(0, &mut out);
    assert!(out == full.samples()[..16016]);
}

#[test]
fn independent_sound_handles_keep_sync_through_an_overlap_and_random_seeks() {
    let (mut arena, picture) = canvas();
    add_take(&mut arena, picture, "One", 1.0);
    add_take(&mut arena, picture, "Two", -1.0);
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 1, 2, "Out".into()).unwrap();
    board.add(1, 2, 3, "In".into()).unwrap();
    // Extend each voice one frame into the adjacent picture. The two
    // middle frames mix without moving either recording's sync point.
    board.panels[0].sound_out = 1;
    board.panels[1].sound_in = -1;
    let score = board.score(&arena).unwrap();
    assert_eq!(score.samples(), 16_000);
    let mut all = vec![0.0; 32_000];
    score.render(0, &mut all);
    for (i, expected) in [(100, 0.125), (4100, 0.125), (8100, 0.125), (12100, -0.375)] {
        assert_eq!(&all[i * 2..i * 2 + 2], &[expected, -expected]);
    }
    let mut block = [0.0; 1414];
    for at in [11999, 0, 7491, 3629, 11000, 5299] {
        score.render(at as u64, &mut block);
        assert_eq!(&block[..], &all[at * 2..at * 2 + block.len()]);
    }
    // Picture overlap and offset sound cuts are independent. Here both
    // voices leave a one-frame silent gap during the dissolve.
    board.panels[1].overlap = 1;
    board.panels[0].sound_out = -1;
    board.panels[1].sound_in = 1;
    let score = board.score(&arena).unwrap();
    assert_eq!(score.samples(), 12_000);
    score.render(0, &mut all);
    assert_eq!(all[200], 0.125);
    assert!(all[8000..16_000].iter().all(|v| *v == 0.0));
    assert_eq!(all[16_200], -0.375);
    assert!(all[24_000..].iter().all(|v| *v == 0.0));
    board.panels[0].sound_out = -2;
    board.panels[1].sound_in = 2;
    assert!(board.score(&arena).is_none());
}

#[test]
fn extending_a_held_or_reversed_panel_uses_available_handles_and_then_silence() {
    let (mut arena, picture) = canvas();
    add_take(&mut arena, picture, "One", 1.0);
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 10, 11, "Lead".into()).unwrap();
    board.add(0, 2, 2, "Voice".into()).unwrap();
    board.add(0, 10, 11, "Tail".into()).unwrap();
    board.panels[1].duration = 1;
    board.panels[1].sound_in = -2;
    board.panels[1].sound_out = 2;
    let mut samples = vec![0.0; 40_000];
    board.score(&arena).unwrap().render(0, &mut samples);
    for (i, expected) in [0.0, 0.125, 0.25, 0.375, 0.0].into_iter().enumerate() {
        assert_eq!(samples[8000 * i + 200], expected);
    }
    board.panels[1].last = 1;
    board.panels[1].duration = 2;
    let mut samples = vec![0.0; 48_000];
    board.score(&arena).unwrap().render(0, &mut samples);
    for (i, expected) in [0.0, 0.375, 0.25, 0.125, 0.0, 0.0].into_iter().enumerate() {
        assert_eq!(samples[8000 * i + 200], expected);
    }
}
