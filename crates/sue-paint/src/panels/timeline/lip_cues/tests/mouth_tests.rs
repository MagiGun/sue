//! End-to-end previews use real layer memberships, audio timing and undo.

use super::*;
use crate::doc;
use sue_core::{Entity, ReversibleTransaction, Time, UndoStack, txn::SetExtension};
use sue_model::{SequenceEdit, picture};

/// Eight frames of speech starting on the fourth frame, with one sample
/// per frame. Manual annotations cover every frame of the mouth row.
fn shot() -> (Arena, Sequence, AudioClipForm, [EntityId; 3]) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 4,
        height: 4,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 8, 16)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    let cels = [0, 1, 2].map(|frame| {
        let (mut create, id) = anim::new_cel(&arena, picture, folder, frame).unwrap();
        create.apply(&mut arena).unwrap();
        id
    });
    let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
    let mouth = &mut sequence.tracks[0];
    mouth.clips_mut().clear();
    mouth
        .properties
        .set(editing::TRACK_NOTES, "0\t16\tKeep\nunknown row");
    mouth.properties.set(editing::TRACK_LABELS, "5:inbetween");
    let pcm = PCMFloat1D::new(8, 1, vec![0., 0.06, 0.2, 0.11, 0.05, 0.01, 0.14, 0.]).unwrap();
    let voice = Entity::new("Voice", pcm);
    let sound = voice.id();
    arena.insert(voice);
    let mut audio = Track::new("Speech", anim::AUDIO);
    audio.insert(Clip::new(
        sound,
        Time::from_frames(3, sequence.rate),
        Time::SECOND,
    ));
    let (_, revision) = audio::clip_sound(&arena, sound).unwrap();
    let signature = audio::signature(&audio.clips()[0], revision);
    sequence.tracks.push(audio);
    SetExtension::set(picture, sequence.clone())
        .apply(&mut arena)
        .unwrap();
    let mut form = AudioClipForm {
        picture,
        signature,
        track: 1,
        clip: 0,
        volume_db: 0.,
        cut_start: 0.,
        cut_end: 0.,
        fade_in: 0.,
        fade_out: 0.,
        seconds: 1.,
        lips: LipCues {
            folder: Some((0, folder)),
            threshold: -20.,
            ..Default::default()
        },
    };
    let mouth = &mut form.lips.mouth;
    mouth.mode = Mode::Loudness;
    mouth.closed = Some(cels[0]);
    mouth.half = Some(cels[1]);
    mouth.open = Some(cels[2]);
    (arena, sequence, form, cels)
}

#[test]
fn open_half_closed_place_and_stop_on_the_reviewed_frames_with_one_sound_undo() {
    let (mut arena, before, mut form, [closed, half, open]) = shot();
    let mut after = before.clone();
    form.lips.mouth.lead = 1;
    form.volume_db = -6.;
    form.lips.threshold = -26.;
    assert!(form.apply_lips(&arena, &mut after).is_err());
    form.preview_lips(&arena, &before).unwrap();
    let clip = &mut after.tracks[1].clips_mut()[0];
    let (pcm, _) = audio::clip_sound(&arena, clip.source).unwrap();
    assert!(form.apply(clip, pcm));
    form.apply_lips(&arena, &mut after).unwrap();
    let plan = form.lips.mouth.reviewed().unwrap();
    assert_eq!(plan.conflicts, 0);
    assert_eq!(
        plan.keys,
        [
            (2, closed),
            (3, half),
            (4, open),
            (6, half),
            (7, closed),
            (8, open),
            (9, closed)
        ]
    );
    let mut expected: Vec<_> = plan.keys.iter().map(|&(at, id)| (at, Some(id))).collect();
    expected.push((10, None));
    assert_eq!(anim::keys(&after.tracks[0], after.rate), expected);
    assert_eq!(after.tracks[0].properties, before.tracks[0].properties);
    let edit = SequenceEdit::between(form.picture, "Mouth", &before, &after).unwrap();
    assert_eq!(edit.tracks_held(), 2);
    let mut undo = UndoStack::new();
    undo.apply(&mut arena, edit).unwrap();
    undo.undo(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, form.picture), Some(&before));
    undo.redo(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, form.picture), Some(&after));
}

#[test]
fn minimum_hold_delays_switches_and_lead_clips_only_at_timeline_edges() {
    let (arena, before, mut form, [closed, half, open]) = shot();
    form.lips.mouth.hold = 2;
    form.lips.mouth.lead = -6;
    form.preview_lips(&arena, &before).unwrap();
    let plan = form.lips.mouth.reviewed().unwrap();
    assert_eq!(plan.keys, [(9, closed), (11, open), (13, half), (15, open)]);
    assert_eq!(plan.end, 16);
    form.lips.mouth.lead = 6;
    form.preview_lips(&arena, &before).unwrap();
    let plan = form.lips.mouth.reviewed().unwrap();
    assert_eq!(plan.keys, [(0, open), (1, half), (3, open)]);
    form.lips.mouth.lead = 11;
    assert!(form.preview_lips(&arena, &before).is_err());
    form.lips.mouth.lead = 0;
    form.lips.mouth.half = None;
    form.lips.mouth.hold = 1;
    form.preview_lips(&arena, &before).unwrap();
    let plan = form.lips.mouth.reviewed().unwrap();
    let notes = form
        .lips
        .peaks
        .as_ref()
        .unwrap()
        .runs(&Track::default(), 1., 0.1);
    assert_eq!(
        plan.keys,
        notes
            .iter()
            .map(|r| (r.frame, if r.open { open } else { closed }))
            .collect::<Vec<_>>()
    );
}

#[test]
fn replacement_requires_review_of_the_actual_hold_and_resumes_its_metadata() {
    let (mut arena, seq, mut form, [closed, _, open]) = shot();
    let mut before = anim::assign(&seq, 0, 1, Some(closed), form.picture, 16);
    before = anim::assign(&before, 0, 14, Some(open), form.picture, 16);
    let hold = &mut before.tracks[0].clips_mut()[0];
    hold.id = 17;
    hold.properties.set("custom", true);
    form.preview_lips(&arena, &before).unwrap();
    assert_eq!(form.lips.mouth.reviewed().unwrap().conflicts, 1);
    let mut after = before.clone();
    assert!(form.apply_lips(&arena, &mut after).is_err());
    assert_eq!(before, after);
    form.lips.mouth.replace = true;
    after.tracks[0].locked = true;
    assert!(form.apply_lips(&arena, &mut after).is_err());
    after.tracks[0].locked = false;
    let folder = form.lips.folder.unwrap().1;
    let mut lock = doc::set(folder, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(form.apply_lips(&arena, &mut after).is_err());
    lock.revert(&mut arena).unwrap();
    after.tracks[0].clips_mut()[0].source = open;
    assert!(form.apply_lips(&arena, &mut after).is_err());
    form.preview_lips(&arena, &after).unwrap();
    assert!(!form.lips.mouth.replace);
    form.preview_lips(&arena, &before).unwrap();
    form.lips.mouth.replace = true;
    after = before.clone();
    form.apply_lips(&arena, &mut after).unwrap();
    let clips = after.tracks[0].clips();
    assert_eq!(clips[0].id, 17);
    assert_eq!(clips[0].duration, Time::from_frames(2, after.rate));
    let resumed = &clips[clips.len() - 2];
    assert_eq!(resumed.id, 0);
    assert_eq!(resumed.start, Time::from_frames(11, after.rate));
    assert_eq!(resumed.duration, Time::from_frames(3, after.rate));
    assert_eq!(resumed.properties, clips[0].properties);
    assert_eq!(resumed.source, closed);
    assert_eq!(clips.last(), before.tracks[0].clips().last());
}

#[test]
fn mouth_rechecks_requested_displaced_and_held_drawings_after_review() {
    let (mut arena, seq, mut form, [held, displaced, requested]) = shot();
    form.lips.mouth.mode = Mode::Timings;
    form.lips.mouth.text = "1 A".to_owned();
    form.lips.mouth.symbols.insert("A".into(), Some(requested));
    let before = anim::assign(&seq, 0, 1, Some(held), form.picture, 16);
    let before = anim::assign(&before, 0, 10, Some(displaced), form.picture, 16);
    for cel in [held, displaced, requested] {
        form.preview_lips(&arena, &before).unwrap();
        assert_eq!(form.lips.mouth.reviewed().unwrap().keys, [(3, requested)]);
        form.lips.mouth.replace = true;
        let mut lock = doc::set(cel, picture::LOCKED, true);
        lock.apply(&mut arena).unwrap();
        let mut after = before.clone();
        assert!(form.apply_lips(&arena, &mut after).is_err());
        assert_eq!(after, before);
        assert!(form.preview_lips(&arena, &before).is_err());
        lock.revert(&mut arena).unwrap();
    }

    // Keys at both boundaries keep the locked drawing outside [3, 11).
    let before = anim::assign(&before, 0, 3, Some(displaced), form.picture, 16);
    let before = anim::assign(&before, 0, 11, Some(held), form.picture, 16);
    doc::set(held, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    form.preview_lips(&arena, &before).unwrap();
    form.lips.mouth.replace = true;
    let mut after = before.clone();
    form.apply_lips(&arena, &mut after).unwrap();
    assert_eq!(
        anim::keys(&after.tracks[0], after.rate),
        [(1, Some(held)), (3, Some(requested)), (11, Some(held))]
    );
}

#[test]
fn pasted_frame_symbol_pairs_are_strict_clip_relative_and_never_guessed() {
    for invalid in [
        "", "0 X", "3", "1 A\n1 B", "3 X\n2 B", "1 A B", "-3 X", "3.5 X",
    ] {
        assert!(mouth::timings(invalid).is_err());
    }
    let many = (1..=33).map(|i| format!("{i} S{i}\n")).collect::<String>();
    assert!(mouth::timings(&many).is_err());
    let (arena, before, mut form, [closed, _, open]) = shot();
    form.lips.mouth.mode = Mode::Timings;
    form.lips.mouth.text = " 3\tA\r\n4 AH\n\n7 MBP".to_owned();
    assert!(form.preview_lips(&arena, &before).is_err());
    form.lips.mouth.symbols = [
        ("A".into(), Some(open)),
        ("AH".into(), Some(open)),
        ("MBP".into(), Some(closed)),
    ]
    .into();
    form.lips.mouth.hold = 90;
    form.preview_lips(&arena, &before).unwrap();
    let mut after = before.clone();
    form.apply_lips(&arena, &mut after).unwrap();
    assert_eq!(
        anim::keys(&after.tracks[0], after.rate),
        [(5, Some(open)), (9, Some(closed)), (11, None)]
    );
    form.lips.mouth.text.push_str("\n9 MBP");
    assert!(form.preview_lips(&arena, &before).is_err());
    form.lips.mouth.text = "1 A".to_owned();
    form.lips
        .mouth
        .symbols
        .insert("A".into(), Some(EntityId::new()));
    assert!(form.preview_lips(&arena, &before).is_err());
}

#[test]
fn wanted_blank_crossing_both_edges_is_protected_then_resumed() {
    let (arena, seq, mut form, _) = shot();
    let mut before = anim::assign(&seq, 0, 0, None, form.picture, 16);
    before.tracks[0].clips_mut()[0]
        .properties
        .set(editing::WANTED_CEL, "Wait");
    form.preview_lips(&arena, &before).unwrap();
    let mut after = before.clone();
    assert!(form.apply_lips(&arena, &mut after).is_err());
    form.lips.mouth.replace = true;
    form.apply_lips(&arena, &mut after).unwrap();
    assert_eq!(
        editing::wanted_cels(&after.tracks[0], after.rate),
        [(0, "Wait".into()), (11, "Wait".into())]
    );
}

#[test]
fn the_visible_replace_checkbox_gates_accept_and_resets_for_a_different_range() {
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let ctx = egui::Context::default();
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    theme.apply(&ctx, None, None);
    ctx.enable_accesskit();
    let (mut arena, seq, mut form, [closed, _, _]) = shot();
    let before = anim::assign(&seq, 0, 0, Some(closed), form.picture, 16);
    SetExtension::set(form.picture, before.clone())
        .apply(&mut arena)
        .unwrap();
    let mut tick = 0;
    let mut frame = |form: &mut AudioClipForm, events: Vec<Event>| {
        tick += 1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 950.))),
            time: Some(tick as f64 / 60.),
            events,
            ..Default::default()
        };
        let mut valid = false;
        let output = ctx.run_ui(input, |ui| {
            valid = form.lip_controls(ui, &theme, &arena);
        });
        let label = tr!("lip-replace", count = 1);
        let nodes = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let bounds = nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label.as_str()))
            .and_then(|(_, n)| n.bounds())
            .unwrap();
        let center = pos2(
            (bounds.x0 + bounds.x1) as f32 * 0.5,
            (bounds.y0 + bounds.y1) as f32 * 0.5,
        );
        output.drop_without_applying_deltas();
        (valid, center)
    };
    assert!(!frame(&mut form, vec![]).0);
    let (_, at) = frame(&mut form, vec![]);
    assert!((0.0..420.).contains(&at.x) && (0.0..950.).contains(&at.y));
    let press = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(&mut form, vec![Event::PointerMoved(at)]);
    frame(&mut form, vec![press(true)]);
    frame(&mut form, vec![press(false)]);
    assert!(frame(&mut form, vec![]).0);
    form.lips.mouth.lead = 1;
    assert!(!frame(&mut form, vec![]).0);
    assert_eq!(anim::timeline(&arena, form.picture), Some(&before));
}

#[test]
fn the_second_piece_of_a_cut_recording_gets_its_own_drawings() {
    use crate::anim::audio::clips::{Op, change};
    let (arena, before, mut form, _) = shot();
    form.preview_lips(&arena, &before).unwrap();
    let whole = form.lips.mouth.reviewed().unwrap();
    let (keys, end) = (whole.keys.clone(), whole.end);
    let cut = keys[2].0;
    let at = Op::Split(Time::from_frames(i64::from(cut), before.rate));
    let (pieces, right) = change(&arena, &before, (1, 0), at).unwrap();
    let (track, id) = right.unwrap();
    let clip = pieces.tracks[track].clip(id).unwrap();
    let (pcm, revision) = audio::clip_sound(&arena, clip.source).unwrap();
    // The settings open on what the chosen piece plays.
    [form.cut_start, form.cut_end] = anim::audio::Window::new(clip, pcm).cuts();
    form.clip = id;
    form.signature = audio::signature(clip, revision);
    form.preview_lips(&arena, &pieces).unwrap();
    let plan = form.lips.mouth.reviewed().unwrap();
    assert_eq!(plan.keys, keys[2..]);
    assert_eq!(plan.end, end);
    // The first piece is another clip, with another sound to it.
    form.clip = pieces.tracks[1].clips()[0].id;
    assert!(form.preview_lips(&arena, &pieces).is_err());
}
