use super::*;

fn bend(offset: [f32; 2]) -> Anchor {
    Anchor {
        from: 0.5,
        to: 0.5,
        offset,
    }
}

#[test]
fn a_lash_and_a_crease_switch_in_place_of_an_unwanted_morph() {
    let first = [
        stroke(&[[20., 10.], [20., 16.]]),
        stroke(&[[10., 10.], [30., 10.]]),
    ];
    let last = [
        stroke(&[[50., 20.], [30., 20.]]),
        stroke(&[[40., 20.], [46., 25.]]),
    ];
    let (mut arena, picture, folder) = fixture(&first, &last);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    if p.pairs[1].to != 0 {
        assert!(p.rematch(1, 0));
    }
    assert!(p.pairs[1].reverse);
    let direction = p.pairs[0].reverse;
    p.pairs[0].reverse = !direction;
    p.pairs[0].anchors.push(bend([8., 3.]));
    p.pairs[1].anchors.push(bend([2., -4.]));
    let prior = p.clone();
    let keys = [p.first, p.last].map(|id| vector::layer_lines(&arena, id));
    assert!(p.preview(&arena, 0.5).is_ok());
    assert_eq!(p.lookup.ranked_sides(), [false, false]);
    assert!(p.unpair(0));
    assert!(!p.unpair(1));
    assert_eq!(p.pairs, prior.pairs[1..]);
    assert_eq!(p.pair_index(1), Some(0));
    assert_eq!(p.unpaired(false), [0]);
    assert_eq!(p.unpaired(true), [1]);
    assert!(p.point(&arena, 0, false, 0.).is_none());
    assert_eq!(p.stroke_point(&arena, 0, false, 0.), Some([20., 10.]));
    assert_eq!(p.preview(&arena, 0.).unwrap(), keys[0]);
    assert_eq!(p.preview(&arena, 1.).unwrap(), keys[1]);
    p.follow = false;
    assert_eq!(p.preview(&arena, 0.25).unwrap()[0], keys[0][0]);
    assert_eq!(p.preview(&arena, 0.5).unwrap()[1], keys[1][1]);
    assert!(p.bounds(&arena).is_some());
    assert_eq!(p.lookup.ranked_sides(), [false, false]);

    p.follow = true;
    let early = p.preview(&arena, 0.25).unwrap();
    assert_eq!(early[0].samples[0].at, [26.5, 9.5]);
    assert_eq!(early[0].samples[1].at, [26.5, 15.5]);
    assert_eq!(p.lookup.ranked_sides(), [true, false]);
    assert!(p.bounds(&arena).is_some());
    assert_eq!(prior.lookup.ranked_sides(), [true, true]);
    let middle = p.preview(&arena, 0.5).unwrap();
    assert_eq!(middle[1].samples[0].at, [32., 11.]);
    assert_eq!(middle[1].samples[1].at, [38., 16.]);
    let image = p.bitmap(&arena, 0.5, [96, 64]).unwrap();
    assert_eq!(
        image.rgba.as_slice(),
        vector::render(&middle, 96, 64).unwrap().bytes().unwrap()
    );
    let (edit, created) = p.generate(&arena, &[4, 6], Timing::Linear).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(vector::layer_lines(&arena, created[0].1), early);
    assert_eq!(vector::layer_lines(&arena, created[1].1), middle);
    assert_eq!(
        [p.first, p.last].map(|id| vector::layer_lines(&arena, id)),
        keys
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(anim::cels(&arena, picture, folder), [p.first, p.last]);
    history.redo(&mut arena).unwrap();
    assert_eq!(vector::layer_lines(&arena, created[1].1), middle);

    assert!(p.rematch(0, 1));
    assert!(!p.has_extras());
    assert_eq!(p.pairs[0].reverse, direction);
    assert!(p.pairs[0].anchors.is_empty());
    assert_eq!(p.pairs[1], prior.pairs[1]);
    p.replace_pairs(prior.pairs.clone()).unwrap();
    assert_eq!(p, prior);
}

#[test]
fn explicit_splits_do_not_legalize_conflicts_or_truncated_pair_lists() {
    let bar = stroke(&[[10., 20.], [40., 20.]]);
    let keys = [
        stroke(&[[12., 8.]]),
        bar.clone(),
        stroke(&[[10., 40.], [40., 40.]]),
        vector::to_engine(&bar).unwrap(),
    ];
    let (arena, picture, folder) = fixture(&keys, &keys);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    let original = p.clone();
    assert!(!p.unpair(usize::MAX));
    for i in [0, 1, 3] {
        assert!(p.unpair(i));
        assert!(!p.unpair(i));
    }
    assert_eq!(p.pairs[0].from, 2);
    let separated = p.clone();
    assert!(!p.unpair(2));
    assert!(!p.rematch(0, 1));
    assert!(!p.rematch(1, 3));
    assert!(!p.rematch(3, 0));
    assert!(!p.rematch(1, usize::MAX));
    assert!(p.replace_pairs(Vec::new()).is_err());
    for (index, to) in [(0, 1), (1, 2), (3, usize::MAX)] {
        let mut bad = original.pairs.clone();
        bad[index].to = to;
        assert!(p.replace_pairs(bad).is_err());
    }
    let mut bad = original.pairs.clone();
    bad[1].anchors.push(bend([f32::NAN, 0.]));
    assert!(p.replace_pairs(bad).is_err());
    assert_eq!(p, separated);
    for i in [3, 1, 0] {
        assert!(p.rematch(i, i));
        assert!(p.preview(&arena, 0.5).is_ok());
    }
    assert_eq!(p, original);
    p.pairs.pop();
    assert!(!p.unpair(1));
    assert!(!p.rematch(3, 3));
    assert!(p.preview(&arena, 0.5).is_err());
    assert!(p.generate(&arena, &[6], Timing::Linear).is_err());
}

#[test]
fn existing_extras_can_take_a_freed_partner_on_either_key() {
    let bar = |x| stroke(&[[x, 10.], [x, 30.]]);
    let few = [bar(10.), bar(20.)];
    let more = [bar(10.), bar(20.), bar(80.)];
    for extra_last in [true, false] {
        let (a, b) = if extra_last {
            (few.as_slice(), more.as_slice())
        } else {
            (more.as_slice(), few.as_slice())
        };
        let (arena, picture, folder) = fixture(a, b);
        let mut p = plan(&arena, picture, folder, 2).unwrap();
        assert_eq!(p.lookup.ranked_sides(), [!extra_last, extra_last]);
        assert!(p.unpair(0));
        assert_eq!(p.unpaired(extra_last), [0, 2]);
        assert_eq!(p.unpaired(!extra_last), [0]);
        assert!(p.bounds(&arena).is_some());
        assert_eq!(p.lookup.ranked_sides(), [true, true]);
        let (from, to) = if extra_last { (0, 2) } else { (2, 0) };
        assert!(p.rematch(from, to));
        assert_eq!(p.unpaired(extra_last), [0]);
        assert!(p.unpaired(!extra_last).is_empty());
        assert_eq!(p.pairs[p.pair_index(from).unwrap()].to, to);
        assert_eq!(p.preview(&arena, 0.25).unwrap().len(), a.len());
        assert_eq!(p.preview(&arena, 0.75).unwrap().len(), b.len());
    }
}
