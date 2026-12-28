use super::*;

#[test]
fn neighboring_accents_keep_their_place_while_their_curvature_changes() {
    let edge = stroke(&[[2., 1.], [93., 61.]]);
    let curve =
        |x: f32, rise: f32| stroke(&[[x - 4., 25. - rise], [x, 25. + rise], [x + 4., 25. - rise]]);
    let first = [edge.clone(), curve(31., 1.25), curve(40., 0.)];
    let last = [
        edge,
        curve(40., 1.25),
        curve(31., 0.),
        stroke(&[[55., 40.]]),
    ];
    let (arena, picture, folder) = fixture(&first, &last);
    let p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.pairs[1].to, 2);
    assert_eq!(p.pairs[2].to, 1);
    assert_eq!(p.unpaired(true), [3]);
}

#[test]
fn a_row_of_partially_covered_marks_does_not_cross_as_the_lid_falls() {
    let iris = |x, length: f32| {
        let mut s = stroke(&[[x, 47. - length], [x, 47.]]);
        s.tip.size = 4.;
        s
    };
    let mut a = vec![stroke(&[[7., 6.], [89., 59.]])];
    let mut b = a.clone();
    for (i, open, closed) in [
        (0, 30., 1.5),
        (1, 39., 4.),
        (2, 42., 6.),
        (3, 37., 4.),
        (4, 30., 1.5),
    ] {
        let x = 36. + i as f32 * 5.;
        a.push(iris(x, open));
        b.push(iris(x + 1., closed));
    }
    a.push(stroke(&[[24., 6.]]));
    for (source, target) in [(&a, &b), (&b, &a)] {
        let (arena, picture, folder) = fixture(source, target);
        let p = plan(&arena, picture, folder, 2).unwrap();
        assert_eq!(p.pairs.len(), 6);
        assert!(p.pairs.iter().all(|pair| pair.from == pair.to));
    }
}

#[test]
fn a_bold_lid_keeps_its_weight_when_it_closes_against_a_fine_lash() {
    let path = |v, w| {
        let mut line = stroke(&[[20., 30.], [34., v], [46., v], [60., 30.]]);
        line.tip.size = w;
        line
    };
    // Their geometry now points at the other stroke. Line weight and
    // location provide better evidence than the change in curvature.
    let first = [path(24., 9.), path(36., 1.5)];
    let last = [path(26., 1.5), path(34., 9.), stroke(&[[80., 20.]])];
    let (arena, picture, folder) = fixture(&first, &last);
    let p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.pairs[0].to, 1);
    assert_eq!(p.pairs[1].to, 0);
    let lines = p.preview(&arena, 0.4).unwrap();
    assert_eq!(lines[0].tip.size, 9.);
    assert_eq!(lines[1].tip.size, 1.5);
}

#[test]
fn an_unrelated_new_detail_is_left_free_and_can_still_be_rejoined() {
    let still: Vec<_> = (0..8)
        .map(|i| {
            let x = 20. + i as f32 * 7.;
            stroke(&[[x, 14.], [x, 50.]])
        })
        .collect();
    let mut a = vec![stroke(&[[4., 45.], [8., 48.]])];
    a.extend(still.clone());
    let mut b = still.clone();
    b.push(stroke(&[[74., 4.], [90., 4.]]));
    b.push(stroke(&[[50., 55.]]));
    let (arena, picture, folder) = fixture(&a, &b);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.unpaired(false), [0]);
    assert_eq!(p.unpaired(true), [8, 9]);
    assert!(p.rematch(0, 8));
    assert_eq!(p.pairs.len(), 9);
    assert_eq!(p.unpaired(true), [9]);
    assert_eq!(p.preview(&arena, 0.75).unwrap().len(), 10);

    // A change in order with the same stroke itself is not a disappearance.
    b[8] = a[0].clone();
    let (arena, picture, folder) = fixture(&a, &b);
    let p = plan(&arena, picture, folder, 2).unwrap();
    assert!(p.unpaired(false).is_empty());
    assert_eq!(p.pairs[0].to, 8);
}

#[test]
fn a_distant_extra_cannot_steal_either_stationary_bar() {
    let bar = |x| stroke(&[[x, 10.], [x, 30.]]);
    for disappearing in [false, true] {
        let mut a = vec![bar(10.), bar(20.)];
        let mut b = vec![bar(10.), bar(20.), bar(80.)];
        if disappearing {
            std::mem::swap(&mut a, &mut b);
        }
        let (arena, picture, folder) = fixture(&a, &b);
        let p = plan(&arena, picture, folder, 2).unwrap();
        assert_eq!(
            p.pairs.iter().map(|p| (p.from, p.to)).collect::<Vec<_>>(),
            [(0, 0), (1, 1)]
        );
        assert_eq!(p.unpaired(!disappearing), [2]);
        let keys = [p.first, p.last].map(|id| vector::layer_lines(&arena, id));
        for t in [0.25, 0.5, 0.75] {
            let lines = p.preview(&arena, t).unwrap();
            assert_eq!(lines, keys[usize::from(t >= 0.5)]);
        }
    }
}

#[test]
fn translating_repeated_bars_do_not_cross_at_an_accidental_overlap() {
    let bar = |x| stroke(&[[x, 10.], [x, 30.]]);
    for disappearing in [false, true] {
        let mut a = vec![bar(10.), bar(20.)];
        let mut b = vec![bar(20.), bar(30.), bar(80.)];
        if disappearing {
            std::mem::swap(&mut a, &mut b);
        }
        let (arena, picture, folder) = fixture(&a, &b);
        let p = plan(&arena, picture, folder, 2).unwrap();
        assert_eq!((p.pairs[0].to, p.pairs[1].to), (0, 1));
        assert_eq!(p.unpaired(!disappearing), [2]);
        let lines = p.preview(&arena, 0.5).unwrap();
        assert!(near(lines[0].samples[0].at, [15., 10.]));
        assert!(near(lines[1].samples[0].at, [25., 10.]));
    }
    // Both zero and ten pixels explain the whole set. Favor still ink.
    let (arena, picture, folder) = fixture(&[bar(10.), bar(20.)], &[bar(10.), bar(20.), bar(30.)]);
    let p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.unpaired(true), [2]);
}

#[test]
fn a_unique_reversed_copy_keeps_its_brush_but_manual_edits_win() {
    let bar = |x| stroke(&[[x, 10.], [x, 30.]]);
    let mut heavy = bar(20.);
    heavy.tip.size = 7.;
    let reverse = stroke(&[[20., 30.], [20., 10.]]);
    let (arena, picture, folder) =
        fixture(&[bar(10.), bar(20.)], &[heavy, reverse, bar(80.), bar(10.)]);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.unpaired(true), [0, 2]);
    assert_eq!((p.pairs[1].to, p.pairs[1].reverse), (1, true));
    p.pairs[0].anchors.push(Anchor {
        from: 0.5,
        to: 0.5,
        offset: [2., 1.],
    });
    let keep = p.pairs[0].clone();
    assert!(p.rematch(1, 2));
    assert_eq!(p.pairs[0], keep);
    assert_eq!(p.unpaired(true), [0, 1]);
    p.switch_at = 1.;
    let lines = p.preview(&arena, 0.5).unwrap();
    assert!(lines[0].samples.iter().any(|s| near(s.at, [12., 21.])));
    assert!(near(lines[1].samples[0].at, [50., 10.]));

    // When the whole drawing translates, a stroke can land exactly on
    // another stroke's old position. Keep the original full assignment.
    let (arena, picture, folder) = fixture(&[bar(10.), bar(20.)], &[bar(20.), bar(30.)]);
    let p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!((p.pairs[0].to, p.pairs[1].to), (0, 1));
}

#[test]
fn a_dot_and_a_fold_can_trade_places_without_converting_recorded_ink() {
    let outline = stroke(&[[10., 10.], [30., 10.]]);
    let dot = stroke(&[[24., 13.]]);
    let fold = stroke(&[[24., 10.], [24., 15.]]);
    let first = [outline.clone(), dot.clone()];
    let last = [outline.clone(), fold.clone()];
    let (arena, picture, folder) = fixture(&first, &last);
    let p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.pairs.len(), 1);
    assert_eq!((p.pairs[0].from, p.pairs[0].to), (0, 0));
    assert_eq!(p.unpaired(false), [1]);
    assert_eq!(p.unpaired(true), [1]);
    assert_eq!(
        p.preview(&arena, 0.25).unwrap(),
        vector::layer_lines(&arena, p.first)
    );
    assert_eq!(
        p.preview(&arena, 0.5).unwrap(),
        vector::layer_lines(&arena, p.last)
    );

    let recorded = vector::to_engine(&fold).unwrap();
    let (arena, picture, folder) = fixture(&last, &[outline.clone(), recorded.clone()]);
    assert!(plan(&arena, picture, folder, 2).is_err());
    let (arena, picture, folder) = fixture(
        &[outline.clone(), dot.clone(), recorded],
        &[outline, vector::to_engine(&dot).unwrap(), fold],
    );
    assert!(plan(&arena, picture, folder, 2).is_err());
}

#[test]
fn a_tuft_on_a_sharp_corner_follows_the_actual_contour_and_its_bend() {
    for appearing in [false, true] {
        let head = |dx| {
            if appearing {
                // The same V, dense enough to split the search into sections.
                let points: Vec<_> = (0..=32)
                    .map(|i| {
                        let x = 20. + 10. * i as f32;
                        [x + dx, 70. + (x - 170.).abs()]
                    })
                    .collect();
                stroke(&points)
            } else {
                stroke(&[[20. + dx, 220.], [170. + dx, 70.], [340. + dx, 240.]])
            }
        };
        let dot = stroke(&[[177., 70.]]);
        let tuft = vector::to_engine(&stroke(&[[170., 70.], [170., 40.]])).unwrap();
        let detail = [head(0.), dot.clone(), tuft];
        let mut other = [head(80.), dot];
        let (a, b) = if appearing {
            other[0].samples.reverse();
            (other.as_slice(), detail.as_slice())
        } else {
            (detail.as_slice(), other.as_slice())
        };
        let (arena, picture, folder) = on_canvas(a, b, [480, 300]);
        let mut p = plan(&arena, picture, folder, 2).unwrap();
        assert_eq!(p.unpaired(appearing), [2]);
        p.switch_at = if appearing { 0. } else { 1. };
        let middle = p.preview(&arena, 0.5).unwrap();
        assert!(middle[0].samples.iter().any(|s| near(s.at, [210., 70.])));
        assert!(near(middle[2].samples[0].at, [210., 70.]));
        let cusp = if appearing { 17. / 32. } else { 15. / 32. };
        p.pairs[0].anchors.push(Anchor {
            from: cusp,
            to: cusp,
            offset: [3., -6.],
        });
        let bent = p.preview(&arena, 0.5).unwrap();
        assert!(near(bent[2].samples[0].at, [213., 64.]));
    }
}

#[test]
fn exact_eased_percentages_switch_preview_and_generation_on_the_same_frame() {
    let bar = stroke(&[[10., 10.], [30., 10.]]);
    let dot = stroke(&[[20., 14.]]);
    for (timing, elapsed, switch_at) in [
        (Timing::EaseOut, 2, 0.36),
        (Timing::EaseIn, 7, 0.49),
        (Timing::EaseIn, 9, 0.81),
    ] {
        let (mut arena, picture, folder) = with_end(
            std::slice::from_ref(&bar),
            &[bar.clone(), dot.clone()],
            [96, 64],
            12,
        );
        let mut p = plan(&arena, picture, folder, 2).unwrap();
        p.switch_at = switch_at;
        let t = timing.frame_weight(elapsed, 10);
        assert_eq!(t, switch_at);
        let preview = p.preview(&arena, t).unwrap();
        assert_eq!(preview.len(), 2);
        let frame = p.start + elapsed;
        let (mut edit, generated) = p.generate(&arena, &[frame - 1, frame], timing).unwrap();
        edit.apply(&mut arena).unwrap();
        assert_eq!(vector::layer_lines(&arena, generated[0].1).len(), 1);
        assert_eq!(vector::layer_lines(&arena, generated[1].1), preview);
    }
}

#[test]
fn long_holds_advance_monotonically_and_reach_the_last_key_only_at_the_end() {
    for timing in Timing::ALL {
        let mut previous = 0.;
        for frame in 0..99_999 {
            let weight = timing.frame_weight(frame, 99_999);
            assert!(weight >= previous && weight < 1., "{timing:?} at {frame}");
            previous = weight;
        }
        assert_eq!(timing.frame_weight(99_999, 99_999), 1.);
    }
}

#[test]
fn new_tuft_moves_with_a_translated_head_and_keeps_its_brush_and_stack_position() {
    let head = |x: f32| stroke(&[[x, 20.], [x + 24., 20.], [x + 24., 48.], [x, 48.], [x, 20.]]);
    let tuft = figure_engine_line(
        &[[52., 20.], [49., 12.], [56., 15.]],
        Tip {
            size: 2.,
            ..Tip::default()
        },
        [[0.2, 0.4, 0.6], [1.; 3]],
        false,
    );
    // An unrelated, stationary dot must not dilute the head's translation.
    let dot = stroke(&[[80., 50.]]);
    let (mut arena, picture, folder) = fixture(&[head(10.), dot.clone()], &[tuft, dot, head(40.)]);
    let mut plan = plan(&arena, picture, folder, 4).unwrap();
    assert_eq!(plan.stroke_counts(), [2, 3]);
    assert!(plan.loop_pair(0) && plan.dot_pair(1));
    assert_eq!(plan.pairs[0].to, 2);
    assert_eq!(plan.unpaired(true), [0]);
    assert!(plan.unpaired(false).is_empty());
    let keys = [plan.first, plan.last].map(|id| vector::layer_lines(&arena, id));
    assert_eq!(plan.preview(&arena, 0.).unwrap(), keys[0]);
    assert_eq!(plan.preview(&arena, 1.).unwrap(), keys[1]);
    assert_eq!(plan.preview(&arena, 0.49).unwrap().len(), 2);
    let middle = plan.preview(&arena, 0.5).unwrap();
    let mut carried = keys[1][0].clone();
    for sample in &mut carried.samples {
        sample.at[0] -= 15.;
    }
    assert_eq!(middle.len(), 3);
    assert_eq!(middle[0], carried);
    assert!(near(middle[2].samples[0].at, [25., 20.]));
    assert!(vector::can_replay(&middle));
    plan.follow = false;
    assert_eq!(plan.preview(&arena, 0.5).unwrap()[0], keys[1][0]);
    plan.switch_at = 0.75;
    assert_eq!(plan.preview(&arena, 0.5).unwrap().len(), 2);
    assert_eq!(plan.preview(&arena, 0.75).unwrap().len(), 3);
    plan.follow = true;
    plan.switch_at = 0.5;
    let (edit, generated) = plan.generate(&arena, &[4, 6], Timing::Linear).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(vector::layer_lines(&arena, generated[0].1).len(), 2);
    assert_eq!(vector::layer_lines(&arena, generated[1].1), middle);
    assert_eq!(
        [plan.first, plan.last].map(|id| vector::layer_lines(&arena, id)),
        keys
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(anim::cels(&arena, picture, folder), [plan.first, plan.last]);
    history.redo(&mut arena).unwrap();
    assert_eq!(vector::layer_lines(&arena, generated[1].1), middle);
}

#[test]
fn disappearing_fold_follows_a_bent_reversed_line_and_holds_until_the_switch() {
    let fold = stroke(&[[20., 10.], [20., 15.]]);
    let bar = stroke(&[[10., 10.], [30., 10.]]);
    let end = stroke(&[[50., 20.], [30., 20.]]);
    let (arena, picture, folder) = fixture(&[fold, bar], &[end]);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.unpaired(false), [0]);
    assert_eq!(p.pair_index(1), Some(0));
    assert!(p.pairs[0].reverse);
    p.pairs[0].anchors.push(Anchor {
        from: 0.5,
        to: 0.5,
        offset: [3., -5.],
    });
    p.switch_at = 1.;
    let middle = p.preview(&arena, 0.5).unwrap();
    assert_eq!(middle.len(), 2);
    assert!(near(middle[0].samples[0].at, [33., 10.]));
    assert!(near(middle[0].samples[1].at, [33., 15.]));
    assert!(middle[1].samples.iter().any(|s| near(s.at, [33., 10.])));
    assert_eq!(p.preview(&arena, 1.).unwrap().len(), 1);
    p.switch_at = 0.;
    assert_eq!(p.preview(&arena, 0.).unwrap().len(), 2);
    assert_eq!(p.preview(&arena, 0.01).unwrap().len(), 1);
}

#[test]
fn trading_unpaired_sources_and_targets_keeps_unrelated_guides_and_refuses_corruption() {
    let bar = |y| stroke(&[[10., y], [30., y]]);
    let dot = stroke(&[[52., 30.]]);
    let (arena, picture, folder) =
        fixture(&[bar(6.), dot.clone(), bar(30.)], &[dot.clone(), bar(30.)]);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    let dot_index = p.pair_index(1).unwrap();
    p.pairs[dot_index].anchors.push(Anchor {
        from: 0.5,
        to: 0.5,
        offset: [-3., 2.],
    });
    let keep = p.pairs[dot_index].clone();
    let extra = p.unpaired(false)[0];
    assert!(p.rematch(extra, 1));
    assert_eq!(p.pairs[p.pair_index(1).unwrap()], keep);
    assert!(p.point(&arena, extra, true, 0.).is_some());
    assert!(p.preview(&arena, 0.25).is_ok());
    let before = p.pairs.clone();
    assert!(!p.rematch(extra, 0));
    assert!(!p.rematch(usize::MAX, 1));
    assert_eq!(p.pairs, before);
    for bad in [f32::NAN, -0.001, 1.001] {
        p.switch_at = bad;
        assert!(p.generate(&arena, &[4], Timing::Linear).is_err());
    }
    p.switch_at = 0.5;
    p.pairs.swap(0, 1);
    assert!(p.preview(&arena, 0.5).is_err());
    p.pairs = before;
    p.pairs.pop();
    assert!(p.preview(&arena, 0.5).is_err());

    let (arena, picture, folder) = fixture(&[dot.clone(), bar(30.)], &[bar(6.), dot, bar(30.)]);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    let spare = p.unpaired(true)[0];
    assert!(p.rematch(1, spare));
    assert_eq!(p.pairs[1].to, spare);
    assert_eq!(p.preview(&arena, 0.5).unwrap().len(), 3);
}

#[test]
fn unequal_keys_reject_no_common_ink_and_never_force_incompatible_pairs() {
    let dot = stroke(&[[12., 12.]]);
    let bar = stroke(&[[10., 10.], [30., 10.]]);
    let looped = stroke(&[[15., 10.], [25., 20.], [10., 20.], [15., 10.]]);
    let recorded = vector::to_engine(&bar).unwrap();
    let (arena, picture, folder) = fixture(
        std::slice::from_ref(&bar),
        &[dot.clone(), looped.clone(), recorded.clone()],
    );
    assert!(plan(&arena, picture, folder, 3).is_err());
    let (arena, picture, folder) = fixture(&[bar, dot.clone()], &[dot, looped, recorded]);
    let p = plan(&arena, picture, folder, 3).unwrap();
    assert_eq!(p.pairs.len(), 1);
    assert!(p.dot_pair(1));
    assert_eq!(p.unpaired(false), [0]);
    assert_eq!(p.unpaired(true), [1, 2]);
    assert_eq!(p.preview(&arena, 0.25).unwrap().len(), 2);
    assert_eq!(p.preview(&arena, 0.75).unwrap().len(), 3);
}

#[test]
fn parallel_extra_does_not_steal_stationary_ink_or_switch_early_on_a_long_hold() {
    let still = stroke(&[[10., 10.], [30., 10.]]);
    let other = stroke(&[[10., 50.], [30., 50.]]);
    let (arena, picture, folder) = fixture(std::slice::from_ref(&still), &[other, still.clone()]);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.pairs[0].to, 1);
    p.switch_at = 1.;
    for timing in Timing::ALL {
        let before = timing.weight(99_998. / 99_999.);
        assert_eq!(p.preview(&arena, before).unwrap().len(), 1);
        assert_eq!(p.preview(&arena, timing.weight(1.)).unwrap().len(), 2);
    }
}
