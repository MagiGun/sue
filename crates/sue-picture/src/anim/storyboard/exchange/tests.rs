//! A board sent to an editing program and the cut that comes back.

use super::*;
use crate::anim::storyboard::tests::{bytes, scene, undo_redo};
use crate::anim::{MIX_RATE, setup};
use sue_core::{PCMFloat1D, ReversibleTransaction};
use sue_io::cut::{any, read_edl, read_otio, write_edl, write_otio};

const RATE: f64 = MIX_RATE as f64;

/// Noise: any other place in it has other samples.
fn noise(seconds: f64, mut seed: u32) -> PCMFloat1D {
    let samples = (0..(seconds * RATE) as usize)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65_536.0 * 0.2 - 0.1
        })
        .collect();
    PCMFloat1D::new(MIX_RATE, 1, samples).unwrap()
}

/// Two seconds at 12 fps with a voice, cut at its start, and music that
/// overlaps itself.
fn sounding() -> (Arena, EntityId) {
    let (mut arena, picture) = scene();
    for (name, seconds, seed, frame) in [
        ("Voice", 1.5, 7, 3),
        ("Music", 1.0, 11, 0),
        ("Music", 1.25, 23, 9),
    ] {
        let sequence = timeline(&arena, picture).unwrap().clone();
        let (mut edit, _) =
            crate::anim::add_audio(picture, &sequence, name, noise(seconds, seed), frame);
        edit.apply(&mut arena).unwrap();
    }
    let mut sequence = timeline(&arena, picture).unwrap().clone();
    let audio = crate::anim::audio_tracks(&sequence);
    assert_eq!(audio.len(), 3);
    // The second music clip joins the first on its track.
    let moved = sequence.tracks[audio[2]].clips()[0].clone();
    sequence.tracks.remove(audio[2]);
    sequence.tracks[audio[1]].insert(moved);
    let voice = &mut sequence.tracks[audio[0]].clips_mut()[0];
    voice.source_in = Time::from_samples(6000, MIX_RATE);
    voice.duration = Time::from_samples(60_000, MIX_RATE);
    crate::anim::set(picture, sequence, "Sounds")
        .apply(&mut arena)
        .unwrap();
    (arena, picture)
}

fn board(arena: &Arena, picture: EntityId) -> Board {
    let mut board = Board::open(arena, picture).unwrap();
    board.add(0, 4, 15, "Harbour".into()).unwrap();
    board.add(0, 10, 10, "Boat, near?".into()).unwrap();
    board.add(0, 23, 18, "Mira".into()).unwrap();
    board.add(0, 0, 7, "Theo".into()).unwrap();
    board.panels[1].overlap = 3;
    board.panels[1].notes = "She waits.\nWind.".into();
    board.panels[3].overlap = 2;
    board.panels[3].transition = Transition::Wipe;
    board
}

/// The list with the media beside it, frame for frame.
fn exported(board: &Board, arena: &Arena) -> Cut {
    let sent = board.sent(arena, "Crossing", board.rate(), 1).unwrap();
    with_files(board, sent.cut)
}

fn with_files(board: &Board, mut cut: Cut) -> Cut {
    for (index, shot) in cut.shots.iter_mut().enumerate() {
        shot.media = Some(Media::File {
            path: format!("N:/Film/{}.mp4", board.file_stem(index)),
            length: f64::from(shot.length),
        });
    }
    cut
}

fn named(cut: &Cut) -> Vec<&str> {
    cut.shots.iter().map(|shot| shot.name.as_str()).collect()
}

#[test]
fn a_timeline_without_a_storyboard_is_sent_as_its_labels_or_whole() {
    let (mut arena, picture) = scene();
    let before = bytes(&arena);
    let whole = Board::of_film(&arena, picture).unwrap();
    assert_eq!(whole.panels.len(), 1);
    let panel = &whole.panels[0];
    assert_eq!(
        (
            panel.title.as_str(),
            panel.first,
            panel.last,
            panel.duration
        ),
        ("Close", 0, 23, 24)
    );
    for (frame, name) in [(6, "Near"), (12, "Far")] {
        setup::set_label(&arena, picture, frame, Some(name))
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    let labels = Board::of_film(&arena, picture).unwrap();
    let ranges: Vec<_> = labels
        .panels
        .iter()
        .map(|p| (p.title.as_str(), p.first, p.last, p.duration))
        .collect();
    assert_eq!(
        ranges,
        [("Close", 0, 5, 6), ("Near", 6, 11, 6), ("Far", 12, 23, 12)]
    );
    assert_eq!(labels.frames(), 24);
    let sent = labels.to_cut(&arena, "Film").unwrap();
    assert_eq!(sent.cut.start, 24 * 3600);
    assert!(sent.cut.tracks.is_empty() && sent.lost.is_empty());
    // Nothing is written to the picture to be able to send it.
    for (frame, _) in [(6, ""), (12, "")] {
        setup::set_label(&arena, picture, frame, None)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    assert_eq!(bytes(&arena).len(), before.len());
    // A list of it comes back by the names alone, as a storyboard.
    let mut cut = exported(&labels, &arena);
    cut.shots.swap(0, 2);
    let revision = labels.revise(&arena, &cut, &[]).unwrap();
    assert_eq!(revision.changes.len(), 2);
}

#[test]
fn the_sounds_of_a_list_are_the_sound_of_the_board() {
    let (arena, picture) = sounding();
    let mut board = board(&arena, picture);
    // Forwards and holds only: a list has no words for the resampling.
    board.panels.remove(2);
    board.panels[2].overlap = 2;
    board.panels[0].sound_out = 5;
    board.panels[1].sound_in = -2;
    board.panels[2].sound_in = 1;
    let sent = board.to_cut(&arena, "Crossing").unwrap();
    let score = board.score(&arena).unwrap();
    let mut mix = vec![0.0_f32; score.samples() as usize * 2];
    score.render(0, &mut mix);
    let per_frame = RATE / sent.cut.rate.as_f64();
    let mut sum = vec![0.0_f32; score.samples() as usize];
    for track in &sent.cut.tracks {
        let mut end = 0.0;
        for sound in &track.sounds {
            assert!(sound.start >= end, "two at once on {}", track.name);
            end = sound.start + sound.length;
            assert_eq!(sound.speed, 1.0);
            let Some(Media::File { path, length }) = &sound.media else {
                panic!("a sound without its file");
            };
            assert!(sound.first + sound.length <= length + 1e-6);
            let (id, _) = sent
                .recordings
                .iter()
                .find(|(_, file)| file == path)
                .unwrap();
            let entity = arena.get_by_id(*id).unwrap();
            let pcm = entity
                .component(ComponentKind::PCMFloat1D)
                .unwrap()
                .as_pcm()
                .unwrap();
            let [start, first, count] =
                [sound.start, sound.first, sound.length].map(|f| (f * per_frame).round() as usize);
            for i in 0..count {
                sum[start + i] += pcm.samples()[first + i];
            }
        }
    }
    let far = sum
        .iter()
        .zip(mix.as_chunks::<2>().0)
        .map(|(sum, mix)| (sum - mix[0]).abs().max((sum - mix[1]).abs()))
        .fold(0.0, f32::max);
    assert!(far < 1e-6, "{far}");
    assert!(sum.iter().filter(|s| **s != 0.0).count() > 60_000);
    let names: Vec<_> = sent.cut.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Voice", "Voice 2", "Music", "Music 2", "Music 3"]);
    let files: Vec<_> = sent.recordings.iter().map(|(_, f)| f.as_str()).collect();
    assert_eq!(files, ["Voice.wav", "Music.wav", "Music 2.wav"]);
    assert!(sent.lost.is_empty());
}

#[test]
fn an_untouched_list_changes_nothing_in_either_format() {
    let (mut arena, picture) = sounding();
    let cut = exported(&board(&arena, picture), &arena);
    let (_, unread) = write_edl(&cut).unwrap();
    // Five sounds at once are one too many for an EDL.
    assert_eq!(unread, [Unread::Track("Music".into())]);
    let mut sequence = timeline(&arena, picture).unwrap().clone();
    let music = crate::anim::audio_tracks(&sequence)[1];
    sequence.tracks[music].clips_mut()[1].enabled = false;
    crate::anim::set(picture, sequence, "Off")
        .apply(&mut arena)
        .unwrap();
    let board = board(&arena, picture);
    let cut = exported(&board, &arena);
    let otio = read_otio(write_otio(&cut).as_bytes(), &any).unwrap();
    let (text, unread) = write_edl(&cut).unwrap();
    assert_eq!(unread, []);
    let edl = read_edl(text.as_bytes(), board.rate(), &any).unwrap();
    for (mut read, unread) in [otio, edl] {
        // With the ids, and by the names of the files alone.
        for _ in 0..2 {
            let revision = board.revise(&arena, &read, &unread).unwrap();
            assert_eq!(revision.changes, Vec::<String>::new());
            assert_eq!(revision.lost, Vec::<String>::new());
            assert_eq!(revision.board.panels, board.panels);
            for shot in &mut read.shots {
                shot.id.clear();
                shot.origin = None;
                shot.name = shot.media.as_ref().unwrap().name().to_owned();
            }
        }
    }
}

#[test]
fn a_rate_no_editing_program_has_is_held_until_it_is_one() {
    let (arena, picture) = sounding();
    let mut old = board(&arena, picture);
    for (rate, list, held) in [
        ((12, 1), (24, 1), 2),
        ((8, 1), (24, 1), 3),
        ((10, 1), (30, 1), 3),
        ((15, 1), (30, 1), 2),
        ((25, 2), (25, 1), 2),
        ((12_000, 1001), (24_000, 1001), 2),
        ((24, 1), (24, 1), 1),
        ((30_000, 1001), (30_000, 1001), 1),
        ((18, 1), (18, 1), 1),
        ((120, 1), (120, 1), 1),
        ((u32::MAX, 1), (u32::MAX, 1), 1),
    ] {
        old.rate = Rate::new(rate.0, rate.1);
        assert_eq!(old.list_rate(), (Rate::new(list.0, list.1), held));
    }
    old.rate = Rate::new(12, 1);
    let sent = old.to_cut(&arena, "Crossing").unwrap();
    assert_eq!((sent.cut.rate, sent.held), (Rate::FPS_24, 2));
    let mut cut = with_files(&old, sent.cut);
    let lengths: Vec<_> = cut.shots.iter().map(|s| (s.length, s.overlap)).collect();
    assert_eq!(lengths, [(24, 0), (24, 6), (12, 0), (16, 4)]);
    let otio = read_otio(write_otio(&cut).as_bytes(), &any).unwrap();
    let revision = old.revise(&arena, &otio.0, &otio.1).unwrap();
    assert_eq!(revision.board.panels, old.panels);
    assert!(revision.changes.is_empty() && revision.lost.is_empty());

    // Two frames of the board off the head, and one more of the list.
    cut.shots[0].first = 4.0;
    cut.shots[0].length = 20;
    let gap = [Unread::Gap {
        after: "Mira".into(),
        frames: 8,
    }];
    let revision = old.revise(&arena, &cut, &gap).unwrap();
    let panel = &revision.board.panels[0];
    assert_eq!((panel.first, panel.last, panel.duration), (6, 15, 10));
    assert!(revision.lost[0].starts_with("4 empty frames"));
    assert!(!revision.lost.iter().any(|line| line.contains("rounded")));
    cut.shots[0].length = 21;
    let revision = old.revise(&arena, &cut, &gap).unwrap();
    assert!(revision.lost[1].contains("rounded"), "{:?}", revision.lost);
}

#[test]
fn a_revised_cut_changes_order_and_lengths_in_one_step() {
    let (mut arena, picture) = sounding();
    let first = board(&arena, picture);
    first
        .edit(&arena, None)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let old = Board::open(&arena, picture).unwrap();
    let mut cut = exported(&old, &arena);
    // The editor drops the last shot, takes the third first, trims two
    // frames off the head of the first one and lets its tail run on.
    cut.shots.pop();
    let mira = cut.shots.remove(2);
    cut.shots.insert(0, mira);
    cut.shots[1].first = 2.0;
    cut.shots[1].length = 15;
    cut.shots[1].name = "Harbour, dawn".into();
    cut.shots[2].overlap = 0;
    let new = Shot {
        name: "Logo".into(),
        length: 10,
        speed: 1.0,
        ..Shot::default()
    };
    cut.shots.push(new);
    let revision = old.revise(&arena, &cut, &[]).unwrap();
    assert_eq!(
        revision.changes,
        [
            "\u{201c}Mira\u{201d} moves from place 3 to 1.",
            "\u{201c}Harbour\u{201d} is now called \u{201c}Harbour, dawn\u{201d}.",
            "\u{201c}Harbour\u{201d} lasts 15 frames instead of 12.",
            "\u{201c}Harbour\u{201d} shows frames 7 to 21 of its timeline.",
            "\u{201c}Boat, near?\u{201d} starts with a cut.",
            "\u{201c}Theo\u{201d} is taken out.",
        ]
    );
    assert_eq!(revision.lost.len(), 2, "{:?}", revision.lost);
    assert!(revision.lost[0].contains("Logo"));
    let board = &revision.board;
    assert_eq!(
        board
            .panels
            .iter()
            .map(|p| (p.first, p.last, p.duration, p.overlap))
            .collect::<Vec<_>>(),
        [(23, 18, 6, 0), (6, 20, 15, 0), (10, 10, 12, 0)]
    );
    assert_eq!(board.panels[2].notes, "She waits.\nWind.");
    let edit = board.edit(&arena, None).unwrap().unwrap();
    undo_redo(&mut arena, edit);
    let saved = Board::open(&arena, picture).unwrap();
    assert_eq!(saved.panels, board.panels);
    // The first list still finds its frames in the changed storyboard.
    let again = saved.revise(&arena, &exported(&old, &arena), &[]);
    let again = again.unwrap();
    assert_eq!(again.board.panels[0].first, 4);
    assert_eq!(again.board.panels[0].last, 15);
    assert_eq!(again.board.panels.len(), 3);
}

#[test]
fn a_shot_cut_in_two_becomes_two_panels_and_its_sound_edges_stay_outside() {
    let (arena, picture) = sounding();
    let mut old = board(&arena, picture);
    old.panels[0].sound_out = 5;
    old.panels[0].sound_in = -1;
    let mut cut = exported(&old, &arena);
    let mut half = cut.shots[0].clone();
    cut.shots[0].length = 5;
    half.first = 5.0;
    half.length = 7;
    cut.shots.insert(1, half);
    let revision = old.revise(&arena, &cut, &[]).unwrap();
    let panels = &revision.board.panels;
    assert_eq!(panels.len(), 5);
    assert_eq!((panels[0].first, panels[0].last), (4, 8));
    assert_eq!((panels[1].first, panels[1].last), (9, 15));
    assert_eq!(panels[0].id, old.panels[0].id);
    assert_ne!(panels[1].id, old.panels[0].id);
    assert_eq!((panels[0].sound_in, panels[0].sound_out), (-1, 0));
    assert_eq!((panels[1].sound_in, panels[1].sound_out), (0, 5));
    assert_eq!(revision.board.frames(), old.frames());
    assert!(revision.board.validate().is_ok());
    assert!(revision.changes[1].contains("used again as shot 2"));
}

#[test]
fn what_a_storyboard_cannot_hold_is_listed_in_words() {
    let (arena, picture) = sounding();
    let old = board(&arena, picture);
    let mut cut = exported(&old, &arena);
    // Longer than the timeline, a fade as long as its shot, half speed.
    cut.shots[0].length = 40;
    cut.shots[1].overlap = 12;
    cut.shots[3].speed = 0.5;
    cut.shots[3].length = 16;
    let unread = [
        Unread::Gap {
            after: "Mira".into(),
            frames: 4,
        },
        Unread::Effect {
            clip: "Theo".into(),
            effect: "Blur".into(),
        },
        Unread::Markers(1),
        Unread::Fade(String::new()),
    ];
    let revision = old.revise(&arena, &cut, &unread).unwrap();
    assert!(revision.board.validate().is_ok());
    let text = revision.lost.join("\n");
    for words in [
        "4 empty frames after",
        "The effect Blur on",
        "One marker.",
        "A fade to or from black.",
        "needs 20 frames more than its timeline has",
        "is shortened to 11 frames",
    ] {
        assert!(text.contains(words), "{words}: {text}");
    }
    let slow = &revision.board.panels[3];
    assert_eq!((slow.first, slow.last, slow.duration), (0, 7, 16));

    let mut one = exported(&old, &arena);
    one.tracks[0].sounds[0].start += 6.0;
    let revision = old.revise(&arena, &one, &[]).unwrap();
    assert!(revision.changes.is_empty() && revision.lost.len() == 1);
    assert!(revision.lost[0].starts_with("One sound is moved"));

    let mut none = cut.clone();
    for shot in &mut none.shots {
        *shot = Shot {
            name: "Other".into(),
            length: 5,
            speed: 1.0,
            ..Shot::default()
        };
    }
    assert!(old.revise(&arena, &none, &[]).is_err());

    // At twice the rate every length is halved, and said to be.
    let mut fast = exported(&old, &arena);
    fast.rate = sue_core::Rate::FPS_24;
    let revision = old.revise(&arena, &fast, &[]).unwrap();
    assert_eq!(revision.board.panels[0].duration, 6);
    assert!(revision.lost[0].contains("24 fps"));
}

#[test]
fn shots_are_known_by_id_then_file_then_title() {
    let (arena, picture) = sounding();
    let mut old = board(&arena, picture);
    // Two shots of one title, as cards of one scene have.
    old.panels[2].title = "Harbour".into();
    let mut cut = exported(&old, &arena);
    assert_eq!(named(&cut), ["Harbour", "Boat, near?", "Harbour", "Theo"]);
    for shot in &mut cut.shots {
        shot.id.clear();
        shot.origin = None;
    }
    cut.shots.swap(0, 2);
    let by_file = old.revise(&arena, &cut, &[]).unwrap();
    assert_eq!(by_file.board.panels[0].id, old.panels[2].id);
    for shot in &mut cut.shots {
        shot.media = None;
    }
    // By the title alone the first is the first of them.
    let by_title = old.revise(&arena, &cut, &[]).unwrap();
    assert_eq!(by_title.board.panels[0].id, old.panels[0].id);
    assert_eq!(by_title.board.panels[2].id, old.panels[2].id);
    // A file that was numbered in another order.
    cut.shots.truncate(1);
    cut.shots[0].name = "007 Boat, near.mov".into();
    let numbered = old.revise(&arena, &cut, &[]).unwrap();
    assert_eq!(numbered.board.panels[0].id, old.panels[1].id);
    assert_eq!(numbered.board.panels[0].title, "Boat, near?");
    // Numbered pictures, named in the ways programs name them.
    for name in [
        "002_Boat_near_[0001-0012].png",
        "002_Boat_near_0001.png",
        "002_Boat_near",
    ] {
        cut.shots[0].name = name.into();
        let pictures = old.revise(&arena, &cut, &[]).unwrap();
        assert_eq!(pictures.board.panels[0].id, old.panels[1].id, "{name}");
    }
}

#[test]
fn what_a_list_cannot_say_about_the_sound_is_told() {
    let (mut arena, picture) = sounding();
    let board = board(&arena, picture);
    assert!(board.to_cut(&arena, "").unwrap().lost.is_empty());
    let mut sequence = timeline(&arena, picture).unwrap().clone();
    let audio = crate::anim::audio_tracks(&sequence);
    sequence.tracks[audio[0]].muted = true;
    audio::set_volume(&mut sequence.tracks[audio[1]].clips_mut()[0], 0.5);
    crate::anim::set(picture, sequence, "Mute")
        .apply(&mut arena)
        .unwrap();
    let sent = board.to_cut(&arena, "").unwrap();
    assert!(sent.cut.tracks.iter().all(|t| t.name.starts_with("Music")));
    assert_eq!(sent.lost.len(), 2);
    assert!(sent.lost[0].contains("Voice"));
}

#[test]
fn file_names_are_safe_on_every_system() {
    assert_eq!(clean("Boat, near?"), "Boat, near");
    assert_eq!(clean("a/b\\c:  d..."), "a b c d");
    assert_eq!(clean("..."), "Panel");
    assert_eq!(clean("Mövenpick 夜"), "Mövenpick 夜");
    assert_eq!(plain(" 001 Theo.MP4 "), "001 theo");
    assert_eq!(plain("Scene 2.5"), "scene 2.5");
    assert_eq!(safe("004 Caf\u{e9} #2, 100%"), "004_Caf_2_100");
    assert_eq!(safe("005 \u{591c}"), "005");
    assert_eq!(in_order(&[2, 0, 1, 3]).len(), 3);
    assert_eq!(in_order(&[2, 1, 0]), [1]);
    assert_eq!(in_order(&[]), Vec::<usize>::new());
}

#[test]
fn a_list_says_that_it_leaves_the_effects_of_the_mixer_out() {
    use crate::anim::audio::effects::{REVERB, SIZE};
    let (mut arena, picture) = sounding();
    let board = board(&arena, picture);
    let mut set = |strip: Strip, name, value| {
        let mut sequence = timeline(&arena, picture).unwrap().clone();
        strip.set_effect(&mut sequence, name, value);
        crate::anim::set(picture, sequence, "Effects")
            .apply(&mut arena)
            .unwrap();
        board.to_cut(&arena, "Crossing").unwrap()
    };
    // A size without any reverb is not heard.
    let plain = set(Strip::Master, SIZE, 80.0);
    assert!(plain.lost.is_empty());
    let sent = set(Strip::Master, REVERB, 20.0);
    assert_eq!(sent.lost, [tr!("cut-mixed-effects")]);
    assert_eq!(sent.cut, plain.cut, "the sounds stay as they were recorded");
}
