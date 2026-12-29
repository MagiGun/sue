use super::*;
use crate::anim::motion::{self, POSITION_X, POSITION_Y, graph};
use crate::doc;
use sue_core::{ReversibleTransaction, SueFile, UndoStack};

const FREE: fn(f64) -> [f64; 2] = |_| [f64::NEG_INFINITY, f64::INFINITY];

fn rate() -> Rate {
    Rate::new(12, 1)
}

fn at(frame: i64) -> Time {
    Time::from_frames(frame, rate())
}

fn pick(times: &[Time]) -> Selection<'_> {
    Selection {
        channel: POSITION_X,
        times,
        rate: rate(),
        length: 48,
    }
}

fn read(arena: &Arena, layer: EntityId, name: &str) -> Channel {
    Channel::read(arena.get_by_id(layer).unwrap(), name)
}

fn arms(key: Key) -> ([f64; 2], [f64; 2]) {
    let Interpolation::Bezier { out, incoming } = key.interpolation else {
        panic!("expected a smooth segment")
    };
    (out, incoming)
}

fn layer() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture::default()).unwrap();
    make.apply(&mut arena).unwrap();
    let layer = doc::layers(&arena, picture).last().unwrap().id;
    (arena, layer)
}

/// Smooth keys on frames 0, 6, 12 and 18, the second segment by hand.
fn shaped() -> (Arena, EntityId) {
    let (mut arena, layer) = layer();
    for frame in [0, 6, 12, 18] {
        let value = frame as f64;
        let values = [(POSITION_X, value), (POSITION_Y, -value)];
        motion::key(&arena, layer, at(frame), &values, Ease::Smooth)
            .apply(&mut arena)
            .unwrap();
    }
    for (side, offset) in [
        (graph::Side::Out, [0.125, 2.]),
        (graph::Side::In, [-0.0625, -3.]),
    ] {
        let start = at(6);
        let drag = graph::Drag::Handle {
            start,
            side,
            offset,
        };
        graph::edit(&arena, layer, POSITION_X, drag)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    (arena, layer)
}

#[test]
fn a_group_moves_onto_its_own_old_frames_in_one_undo_step_that_is_saved() {
    let (mut arena, layer) = shaped();
    let before = arena.get_by_id(layer).unwrap().clone();
    let times = [at(6), at(12), at(18)];
    let group = pick(&times);
    let op = Op::Move {
        frames: 6,
        value: -1.,
    };
    let shown = group.preview(&before, op).unwrap();
    assert_eq!(shown.times, [at(12), at(18), at(24)]);
    assert_eq!(shown.curve.sample(at(12)), Some(5.));
    assert_eq!(shown.curve.keys().len(), 4);
    let edit = group.edit(&arena, layer, op).unwrap();
    assert_eq!(arena.get_by_id(layer).unwrap(), &before);
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let exact = |arena: &Arena| {
        let after = read(arena, layer, POSITION_X);
        assert_eq!(after.curve, shown.curve);
        assert_eq!(after.manual, BTreeSet::from([at(12)]));
        assert_eq!(
            read(arena, layer, POSITION_Y),
            Channel::read(&before, POSITION_Y)
        );
    };
    exact(&arena);
    history.undo(&mut arena).unwrap();
    assert_eq!(arena.get_by_id(layer).unwrap(), &before);
    history.redo(&mut arena).unwrap();
    exact(&arena);
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    exact(&loaded);
}

#[test]
fn a_drag_stops_beside_the_keys_that_stay_and_at_the_ends_of_the_timeline() {
    let (arena, layer) = shaped();
    let source = read(&arena, layer, POSITION_X).curve;
    let entity = arena.get_by_id(layer).unwrap();
    let moved = |times: &[Time], frames| {
        let op = Op::Move { frames, value: 0. };
        assert_eq!(
            pick(times).preview(entity, op).is_some(),
            pick(times).fit(&source, op, FREE) == Some(op) && frames != 0
        );
        match pick(times).fit(&source, op, FREE) {
            Some(Op::Move { frames, .. }) => frames,
            other => panic!("{other:?}"),
        }
    };
    // The key on frame 12 stays, and holds both of its neighbours.
    let apart = [at(6), at(18)];
    assert_eq!(moved(&apart, 9), 5);
    assert_eq!(moved(&apart, -30), -5);
    assert_eq!(moved(&[at(0), at(6)], -3), 0);
    let tail = [at(12), at(18)];
    assert_eq!(moved(&tail, 100), 29);
    assert_eq!(moved(&tail, 4), 4);

    let spread = |times: &[Time], first, last| {
        let op = pick(times).fit(&source, Op::Retime { first, last }, FREE);
        let Some(Op::Retime { first, last }) = op else {
            panic!("{op:?}")
        };
        [first, last]
    };
    // Frame 12 lies between the two, so frame 6 may not reach it.
    assert_eq!(spread(&apart, 17, 18), [11, 18]);
    assert_eq!(spread(&apart, -4, 18), [1, 18]);
    assert_eq!(spread(&apart, 6, 90), [6, 47]);
    // Four keys need four frames, and never swap.
    let all = [0, 6, 12, 18].map(at);
    assert_eq!(spread(&all, 0, -20), [0, 3]);
    assert_eq!(spread(&all, 40, 18), [15, 18]);
    let packed = Op::Retime { first: 0, last: 3 };
    let shown = pick(&all).preview(entity, packed).unwrap();
    assert_eq!(shown.times, [0, 1, 2, 3].map(at));
    let crowded = Op::Retime { first: 0, last: 2 };
    assert!(pick(&all).edit(&arena, layer, crowded).is_none());
}

#[test]
fn values_stop_together_at_the_limit_and_keep_a_value_already_past_it() {
    let (mut arena, layer) = layer();
    for (frame, value) in [(0, 0.2), (4, 0.7), (8, 1.5)] {
        motion::key(
            &arena,
            layer,
            at(frame),
            &[(POSITION_X, value)],
            Ease::Linear,
        )
        .apply(&mut arena)
        .unwrap();
    }
    let source = read(&arena, layer, POSITION_X).curve;
    let unit = |_: f64| [0., 1.];
    let near = |op: Option<Op>, want: f64| {
        let (Some(Op::Move { value, .. }) | Some(Op::Scale { factor: value, .. })) = op else {
            panic!("{op:?}")
        };
        assert!((value - want).abs() < 1e-9, "{value} is not {want}");
    };
    let two = [at(0), at(4)];
    let up = |value| Op::Move { frames: 0, value };
    near(pick(&two).fit(&source, up(5.), unit), 0.3);
    near(pick(&two).fit(&source, up(-5.), unit), -0.2);
    let last = [at(4), at(8)];
    near(pick(&last).fit(&source, up(0.1), unit), 0.);
    near(pick(&last).fit(&source, up(-0.4), unit), -0.4);
    let grow = |factor| Op::Scale { pivot: 0.2, factor };
    near(pick(&two).fit(&source, grow(4.), unit), 1.6);
    near(pick(&two).fit(&source, grow(-4.), unit), -0.4);
    for op in [up(f64::NAN), grow(f64::INFINITY)] {
        assert_eq!(pick(&two).fit(&source, op, unit), None);
        assert!(pick(&two).edit(&arena, layer, op).is_none());
    }
}

#[test]
fn hand_shaped_segments_follow_retiming_and_scaling() {
    let (arena, layer) = shaped();
    let entity = arena.get_by_id(layer).unwrap();
    let both = [at(6), at(12)];
    let run = |times: &[Time], op| pick(times).preview(entity, op).unwrap().curve;
    let wide = Op::Retime { first: 1, last: 13 };
    assert_eq!(
        arms(run(&both, wide).keys()[1]),
        ([0.25, 2.], [-0.125, -3.])
    );
    let flip = Op::Scale {
        pivot: 4.,
        factor: -2.,
    };
    let flipped = run(&both, flip);
    assert_eq!(flipped.sample(at(6)), Some(0.));
    assert_eq!(arms(flipped.keys()[1]), ([0.125, -4.], [-0.0625, 6.]));
    // Only the arm on the scaled key grows when the other end stays.
    let grow = Op::Scale {
        pivot: 0.,
        factor: 3.,
    };
    let right = run(&[at(12), at(18)], grow);
    assert_eq!(arms(right.keys()[1]), ([0.125, 2.], [-0.0625, -9.]));
}

#[test]
fn easing_and_deleting_a_group_leave_the_other_keys_and_channels() {
    let (mut arena, layer) = shaped();
    let before = arena.get_by_id(layer).unwrap().clone();
    let times = [at(0), at(6)];
    let mut ease = pick(&times).ease(&arena, layer, Ease::Hold).unwrap();
    ease.apply(&mut arena).unwrap();
    let held = read(&arena, layer, POSITION_X);
    let modes = held.curve.keys().iter().map(|k| Ease::of(k.interpolation));
    assert!(modes.eq([Ease::Hold, Ease::Hold, Ease::Smooth, Ease::Smooth]));
    assert!(held.manual.is_empty());
    ease.revert(&mut arena).unwrap();
    assert_eq!(arena.get_by_id(layer).unwrap(), &before);
    let mut gone = pick(&times).delete(&arena, layer).unwrap();
    gone.apply(&mut arena).unwrap();
    let kept = read(&arena, layer, POSITION_X);
    assert!(
        kept.curve
            .keys()
            .iter()
            .map(|k| k.time)
            .eq([at(12), at(18)])
    );
    assert_eq!(read(&arena, layer, POSITION_Y).curve.keys().len(), 4);
    // The keys are gone, so the same choice has nothing left to edit.
    assert!(pick(&times).delete(&arena, layer).is_none());
    let op = Op::Move {
        frames: 1,
        value: 0.,
    };
    assert!(pick(&times).edit(&arena, layer, op).is_none());
    gone.revert(&mut arena).unwrap();
    assert_eq!(arena.get_by_id(layer).unwrap(), &before);
}

#[test]
fn keys_between_frames_keep_their_distance_at_any_rate() {
    for rate in [Rate::new(13, 1), Rate::new(24_000, 1001)] {
        let (mut arena, layer) = layer();
        let time = |frame| Time::from_frames(frame, rate);
        let times = [time(1), time(5), time(9) + Time(1)];
        for (stamp, value) in times.into_iter().zip([1., 5., 9.]) {
            motion::key(&arena, layer, stamp, &[(POSITION_X, value)], Ease::Linear)
                .apply(&mut arena)
                .unwrap();
        }
        let source = read(&arena, layer, POSITION_X).curve;
        let entity = arena.get_by_id(layer).unwrap();
        let group = |times| Selection {
            rate,
            ..pick(times)
        };
        let shift = Op::Move {
            frames: 1,
            value: 0.,
        };
        let last = group(&times[2..]);
        assert_eq!(
            last.preview(entity, shift).unwrap().times,
            [time(10) + Time(1)]
        );
        // One flick after frame 9 is still frame 9.
        let far = Op::Move {
            frames: 7,
            value: 0.,
        };
        let near = Op::Move {
            frames: 3,
            value: 0.,
        };
        let first = group(&times[..2]);
        assert_eq!(first.fit(&source, far, FREE), Some(near));
        let wide = Op::Retime { first: 1, last: 19 };
        assert_eq!(
            group(&times).preview(entity, wide).unwrap().times,
            [time(1), time(10), time(19) + Time(1)]
        );
    }
}
