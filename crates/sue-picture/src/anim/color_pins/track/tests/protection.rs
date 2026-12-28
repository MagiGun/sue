use super::*;

// The iris narrows during the turn. One reflection can open while a
// second, identical one remains closed a few pixels away.
fn eye(dx: u32, twin: bool, missing: u32) -> Vec<u8> {
    let mut image = blank();
    outline(&mut image, 12 + dx, 7, 99 + dx, 30);
    outline(&mut image, 44 + dx, 39, 75 + dx / 2, 73);
    outline(&mut image, 50 + dx, 44, 57 + dx, 51);
    if twin {
        outline(&mut image, 59 + dx, 44, 66 + dx, 51);
    }
    for n in 0..missing {
        image[alpha(52 + dx + n, 44)] = 0;
    }
    image
}

fn marks(dx: u32) -> [Seed; 3] {
    let x = dx as f32;
    [
        pin(1, 24. + x, 19.),
        pin(2, 61. + x, 63.),
        Seed {
            exclude: true,
            ..pin(3, 54. + x, 47.)
        },
    ]
}

fn check_clear(hit: &Hit, dx: u32) {
    assert_eq!(hit.problem, None);
    assert!(hit.spans.is_empty());
    assert!((51 + dx..57 + dx).contains(&(hit.x as u32)));
    assert!((45..51).contains(&(hit.y as u32)));
}

#[test]
fn an_open_reflection_cannot_borrow_its_twin_or_receive_iris_paint() {
    for twin in [false, true] {
        for (missing, gap) in [(1, 0), (1, 1), (4, 3)] {
            for [start, end] in [[0, 8], [8, 0], [0, 0]] {
                let mut tracker = Tracker::new();
                tracker
                    .step(&eye(start, twin, 0), W, H, &marks(start), gap)
                    .unwrap();
                let middle = tracker
                    .step(&eye(4, twin, missing), W, H, &[], gap)
                    .unwrap();
                check_hit(&middle[0], 28, 19);
                assert!(!contains(&middle[1], 58, 47));
                if missing > gap {
                    for hit in &middle[1..] {
                        assert_eq!(hit.problem, Some(Problem::Conflict));
                        assert!(hit.spans.is_empty());
                        assert_eq!(hit.score, 0.);
                    }
                    assert!((55..61).contains(&(middle[2].x as u32)));
                } else {
                    check_hit(&middle[1], 65, 63);
                    check_clear(&middle[2], 4);
                }
                let last = tracker.step(&eye(end, twin, 0), W, H, &[], gap).unwrap();
                check_hit(&last[1], 61 + end, 63);
                assert!(!contains(&last[1], 54 + end, 47));
                check_clear(&last[2], end);
            }
        }
    }
}

#[test]
fn a_merged_hold_does_not_train_the_tracker_or_disable_a_manual_correction() {
    let mut tracker = Tracker::new();
    tracker.step(&eye(0, true, 0), W, H, &marks(0), 0).unwrap();
    for dx in [4, 4, 8, 8, 4] {
        let hits = tracker.step(&eye(dx, true, 1), W, H, &[], 0).unwrap();
        check_hit(&hits[0], 24 + dx, 19);
        assert!(
            hits[1..]
                .iter()
                .all(|h| h.problem == Some(Problem::Conflict) && h.spans.is_empty())
        );
    }
    let back = tracker.step(&eye(0, true, 0), W, H, &[], 0).unwrap();
    check_hit(&back[1], 61, 63);
    check_clear(&back[2], 0);

    // An explicit move to the other reflection supersedes protection.
    let correction = Seed {
        x: 67.,
        ..marks(4)[2]
    };
    let hits = tracker
        .step(&eye(4, true, 1), W, H, &[correction], 0)
        .unwrap();
    check_hit(&hits[1], 58, 47);
    assert!(!contains(&hits[1], 67, 47));
    assert_eq!((hits[2].x, hits[2].score, hits[2].problem), (67., 1., None));
}

#[test]
fn a_missing_reflection_cannot_borrow_its_twin_before_a_later_break() {
    for open in [false, true] {
        let mut tracker = Tracker::new();
        tracker.step(&eye(0, true, 0), W, H, &marks(0), 0).unwrap();
        let mut blink = eye(3, true, 0);
        for y in 44..=51 {
            for x in 53..=60 {
                blink[alpha(x, y)] = 0;
            }
        }
        let hit = tracker.step(&blink, W, H, &[], 0).unwrap();
        check_hit(&hit[1], 65, 63);
        assert_eq!(hit[2].problem, Some(Problem::Lost));
        assert_eq!(hit[2].open_outline_id, None);
        let next = tracker
            .step(&eye(4, true, u32::from(open)), W, H, &[], 0)
            .unwrap();
        if open {
            for hit in &next[1..] {
                assert_eq!(hit.problem, Some(Problem::Conflict));
                assert_eq!(hit.open_outline_id, Some(3));
                assert!(hit.spans.is_empty());
            }
        } else {
            check_clear(&next[2], 4);
        }
        let closed = tracker.step(&eye(5, true, 0), W, H, &[], 0).unwrap();
        check_clear(&closed[2], 5);
    }
}

#[test]
fn an_exclusion_reserves_only_its_own_outline() {
    let mut tracker = Tracker::new();
    let mut seeds = marks(0);
    seeds[2].x = 63.;
    tracker.step(&eye(0, true, 0), W, H, &seeds, 0).unwrap();
    let hits = tracker.step(&eye(4, true, 1), W, H, &[], 0).unwrap();
    check_hit(&hits[1], 58, 47);
    assert!(!contains(&hits[1], 67, 47));
    assert_eq!(hits[2].problem, None);

    // A missing contour with no remaining separating ink is insufficient
    // evidence to withhold the surrounding fill.
    let mut tracker = Tracker::new();
    tracker.step(&eye(0, false, 0), W, H, &marks(0), 0).unwrap();
    let mut blink = eye(4, false, 0);
    for y in 44..=51 {
        for x in 54..=61 {
            blink[alpha(x, y)] = 0;
        }
    }
    let hits = tracker.step(&blink, W, H, &[], 0).unwrap();
    check_hit(&hits[1], 65, 63);
    assert_eq!(hits[2].problem, Some(Problem::Lost));
}

#[test]
fn a_break_into_a_narrow_neighbor_only_vetoes_paint_in_the_joined_area() {
    // Gap repair closes the ends of a channel between two highlights.
    // A wider break opens the left one into that channel, not the iris.
    let mut open = eye(4, true, 0);
    for y in 46..50 {
        open[alpha(61, y)] = 0;
    }
    for paint in [false, true] {
        let mut tracker = Tracker::new();
        tracker.step(&eye(0, true, 0), W, H, &marks(0), 3).unwrap();
        let extra = [pin(4, 62., 47.)];
        let hits = tracker
            .step(&open, W, H, if paint { &extra } else { &[] }, 3)
            .unwrap();
        check_hit(&hits[1], 65, 63);
        assert!(hits.iter().all(|h| !contains(h, 58, 47)));
        if paint {
            assert!(
                hits[2..]
                    .iter()
                    .all(|h| h.problem == Some(Problem::Conflict))
            );
        } else {
            assert_eq!(hits[2].problem, Some(Problem::Lost));
            let back = tracker.step(&eye(8, true, 0), W, H, &[], 3).unwrap();
            check_clear(&back[2], 8);
        }
    }
}

#[test]
fn a_clear_mark_can_wait_for_separation_before_the_first_fill() {
    let mut tracker = Tracker::new();
    tracker
        .step(&eye(0, true, 0), W, H, &[marks(0)[2]], 0)
        .unwrap();
    let open = tracker.step(&eye(4, true, 1), W, H, &[], 0).unwrap();
    assert_eq!(open[0].problem, Some(Problem::Lost));
    assert!(open[0].spans.is_empty());
    let back = tracker
        .step(&eye(8, true, 0), W, H, &[marks(8)[1]], 0)
        .unwrap();
    check_hit(&back[0], 69, 63);
    check_clear(&back[1], 8);
}
