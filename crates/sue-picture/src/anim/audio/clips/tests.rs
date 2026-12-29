use super::*;
use crate::anim::audio::{Mixer, Window, sample_at};
use crate::anim::{self, MIX_RATE};
use sue_core::{Entity, Rate, UndoStack};
use sue_model::{SequenceEdit, Track};

/// A recording of noise, `frames` long, and a timeline that plays it.
fn shot(rate: Rate, hz: u32, frames: usize) -> (Arena, Sequence, EntityId) {
    let mut seed = 7_u32;
    let samples = (0..frames * 2)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 16_777_216.0 - 0.5
        })
        .collect();
    let mut arena = Arena::new();
    let take = Entity::new("Take", PCMFloat1D::new(hz, 2, samples).unwrap());
    let id = take.id();
    arena.insert(take);
    let mut sequence = Sequence::new(rate, MIX_RATE);
    let mut track = Track::new("Take", AUDIO);
    let length = Time::from_samples(frames as i64, hz);
    track.insert(Clip::new(id, Time::from_frames(3, rate), length));
    sequence.tracks.push(track);
    (arena, sequence, id)
}

fn heard(arena: &Arena, sequence: &Sequence) -> Vec<f32> {
    anim::mix(arena, sequence).unwrap().samples().to_vec()
}

fn only(sequence: &Sequence) -> (Place, &Clip) {
    let clip = &sequence.tracks[0].clips()[0];
    ((0, clip.id), clip)
}

#[test]
fn a_cut_recording_sounds_exactly_like_the_whole_one_even_inside_its_fades() {
    for (rate, hz) in [
        (Rate::FPS_24, 48_000),
        (Rate::FPS_29_97, 48_000),
        (Rate::FPS_29_97, 44_100),
        (Rate::FPS_23_976, 22_050),
        (Rate::FPS_30, 96_000),
    ] {
        let (arena, sequence, _) = shot(rate, hz, hz as usize / 2);
        let (place, _) = only(&sequence);
        // Both fades run into each other, so every cut lies in one.
        let (whole, _) = change(&arena, &sequence, place, Op::Fades([0.31, 0.27])).unwrap();
        let expected = heard(&arena, &whole);
        let mut cut = whole;
        let mut chosen = only(&cut).0;
        for frame in [5, 6, 9, 13] {
            let op = Op::Split(Time::from_frames(frame, rate));
            let (next, right) = change(&arena, &cut, chosen, op).unwrap();
            cut = next;
            chosen = right.unwrap();
        }
        assert_eq!(cut.tracks[0].clips().len(), 5);
        assert!(heard(&arena, &cut) == expected, "{rate:?} at {hz} Hz");
        // The same stretch in blocks, as playback and movies ask for it.
        let mixer = Mixer::new(&arena, &cut);
        let mut block = vec![0.0; 2 * 777];
        for first in (0..mixer.end().unwrap()).step_by(777) {
            mixer.render(first, &mut block);
            let from = first as usize * 2;
            let left = expected.len().min(from + block.len()) - from;
            assert!(block[..left] == expected[from..from + left]);
        }
        // Each piece still knows which of its samples a frame plays, and
        // that none do before its own first frame.
        let pcm = recording(&arena, only(&cut).1.source).unwrap();
        for clip in cut.tracks[0].clips() {
            let window = Window::new(clip, pcm);
            let frame = anim::frame_index(clip.start, rate) as u32;
            assert_eq!(window.before(sample_at(frame, rate)), 0);
            assert!(window.before(sample_at(frame + 1, rate)) > 1);
            let end = window.before(clip.end().sample(MIX_RATE) as u64 + 2);
            assert_eq!(end, window.frames());
        }
    }
}

#[test]
fn an_end_is_dragged_no_further_than_the_recording_and_comes_back() {
    let (arena, sequence, _) = shot(Rate::FPS_24, 44_100, 44_100);
    let (_, clip) = only(&sequence);
    let at = |frame| Time::from_frames(frame, Rate::FPS_24);
    let edit = |sequence: &Sequence, op| {
        let place = only(sequence).0;
        change(&arena, sequence, place, op).unwrap().0
    };
    let short = edit(&edit(&sequence, Op::Start(at(8))), Op::End(at(20)));
    let clip_of = |sequence: &Sequence| sequence.tracks[0].clips()[0].clone();
    let cut = clip_of(&short);
    assert_eq!(
        (cut.start, cut.end(), cut.source_in),
        (at(8), at(20), at(5))
    );
    // What still plays did not move against the picture.
    let (before, after) = (heard(&arena, &sequence), heard(&arena, &short));
    assert!(after[..8 * 4000].iter().all(|&sample| sample == 0.0));
    assert!(after[8 * 4000..] == before[8 * 4000..20 * 4000]);
    let place = (0, cut.id);
    let wide = edit(&edit(&short, Op::Start(at(-50))), Op::End(at(900)));
    let mut back = clip_of(&wide);
    back.id = clip.id;
    assert_eq!(back, *clip);
    assert!(change(&arena, &wide, place, Op::End(at(900))).is_none());
    // At least one sample stays, and nothing starts before the timeline.
    let pcm = recording(&arena, clip.source).unwrap();
    let least = Time::from_samples(1, 44_100);
    assert_eq!(shaped(clip, pcm, Op::Start(at(99))).duration, least);
    assert_eq!(shaped(clip, pcm, Op::End(at(0))).duration, least);
    let early = shaped(
        clip,
        pcm,
        Op::Move {
            track: 0,
            start: at(-9),
        },
    );
    assert_eq!(early.start, Time::ZERO);
}

#[test]
fn clips_overlap_and_change_tracks_without_touching_each_other() {
    let (mut arena, sequence, _) = shot(Rate::FPS_24, 48_000, 48_000);
    let at = |frame| Time::from_frames(frame, Rate::FPS_24);
    let (place, _) = only(&sequence);
    let (two, chosen) = change(&arena, &sequence, place, Op::Split(at(15))).unwrap();
    let right = chosen.unwrap();
    let to = |track, frame| Op::Move {
        track,
        start: at(frame),
    };
    let (over, _) = change(&arena, &two, right, to(0, 9)).unwrap();
    let whole = heard(&arena, &sequence);
    let mix = heard(&arena, &over);
    let sum = |frame: usize| whole[frame * 4000 + 6] + whole[(frame + 6) * 4000 + 6];
    assert!((mix[10 * 4000 + 6] - sum(10)).abs() < 1e-6);
    assert_eq!(mix[4 * 4000 + 6], whole[4 * 4000 + 6]);

    let mut three = over.clone();
    three.tracks.push(Track::new("Effects", AUDIO));
    let (moved, now) = change(&arena, &three, right, to(1, 9)).unwrap();
    assert_eq!(now, Some((1, right.1)));
    assert_eq!(moved.tracks[0].clips(), &over.tracks[0].clips()[..1]);
    assert!(heard(&arena, &moved) == mix);
    three.tracks[1].locked = true;
    assert!(change(&arena, &three, right, to(1, 9)).is_none());
    three.tracks[0].locked = true;
    assert!(change(&arena, &three, right, Op::Delete).is_none());

    // One step, that undo takes back.
    let picture = Entity::empty("Shot", sue_model::class::IMAGE).with_ext(moved.clone());
    let id = picture.id();
    arena.insert(picture);
    let (gone, none) = change(&arena, &moved, (1, right.1), Op::Delete).unwrap();
    assert_eq!((none, gone.tracks[1].clips().len()), (None, 0));
    let mut history = UndoStack::new();
    let edit = SequenceEdit::between(id, "Delete", &moved, &gone).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(anim::timeline(&arena, id), Some(&gone));
    history.undo(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, id), Some(&moved));
}

#[test]
fn a_fade_that_was_cut_through_starts_anew_when_its_end_moves() {
    let (arena, sequence, _) = shot(Rate::FPS_24, 48_000, 48_000);
    let at = |frame| Time::from_frames(frame, Rate::FPS_24);
    let (place, _) = only(&sequence);
    let (faded, chosen) = change(&arena, &sequence, place, Op::Fades([0.5, 0.0])).unwrap();
    let (cut, right) = change(&arena, &faded, chosen.unwrap(), Op::Split(at(9))).unwrap();
    let right = right.unwrap();
    let lengths = |sequence: &Sequence, index: usize| fades(&sequence.tracks[0].clips()[index]);
    // Half of the ramp in each piece: it was 12 frames long from frame 3.
    assert_eq!(lengths(&cut, 0), [0.25, 0.0]);
    assert!((lengths(&cut, 1)[0] - 0.25).abs() < 1e-9);
    let sound = heard(&arena, &cut);
    assert!(
        sound[9 * 4000..9 * 4000 + 200]
            .iter()
            .any(|s| s.abs() > 0.1)
    );
    let (trimmed, _) = change(&arena, &cut, right, Op::Start(at(10))).unwrap();
    let sound = heard(&arena, &trimmed);
    assert_eq!(sound[10 * 4000..10 * 4000 + 2], [0.0; 2]);
    // Its far end can move without that.
    let (shorter, _) = change(&arena, &cut, right, Op::End(at(20))).unwrap();
    assert!(heard(&arena, &shorter)[..] == heard(&arena, &cut)[..20 * 4000]);
}
