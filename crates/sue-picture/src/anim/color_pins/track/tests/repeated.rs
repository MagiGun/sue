use super::*;

fn eyes(left: u32, right: Option<u32>, swap: bool) -> Vec<u8> {
    let mut image = blank();
    for (index, x) in [Some(left), right].into_iter().enumerate() {
        let Some(x) = x else { continue };
        let w = if (index == 0) ^ swap { 14 } else { 17 };
        outline(&mut image, x - w, 27, x + w, 49);
        outline(&mut image, x - 5, 32, x + 5, 44);
    }
    image
}

#[test]
fn paired_contours_keep_both_colors_when_the_next_eye_occupies_the_old_spot() {
    let marks = [
        pin(1, 32., 38.),
        pin(2, 40., 38.),
        pin(3, 88., 38.),
        pin(4, 96., 38.),
    ];
    let mut tracker = Tracker::new();
    let first = eyes(32, Some(88), false);
    let last = eyes(88, Some(144), true);
    tracker.step(&first, W, H, &marks, 0).unwrap();
    for (here, x) in [(&last, 88), (&first, 32), (&first, 32)] {
        let hits = tracker.step(here, W, H, &[], 0).unwrap();
        for (hit, dx) in hits.iter().zip([0, 8, 56, 64]) {
            check_hit(hit, x + dx, 38);
        }
    }
}

#[test]
fn a_missing_pair_or_a_second_mark_in_the_same_region_cannot_supply_support() {
    let marks = [
        pin(1, 32., 38.),
        pin(2, 40., 38.),
        pin(3, 88., 38.),
        pin(4, 96., 38.),
    ];
    let mut tracker = Tracker::new();
    tracker
        .step(&eyes(32, Some(88), false), W, H, &marks, 0)
        .unwrap();
    let votes = |p: &Tracker, image: Vec<u8>| {
        matching::paired::supported(&p.pins, &Frame::read(&image, W, H, 0).unwrap())
    };
    assert!(
        votes(&tracker, eyes(88, Some(144), true))
            .iter()
            .all(Option::is_some)
    );
    assert!(
        votes(&tracker, eyes(88, None, true))
            .iter()
            .all(Option::is_none)
    );
    let mut tracker = Tracker::new();
    tracker
        .step(
            &eyes(32, Some(88), false),
            W,
            H,
            &[marks[0], marks[2], pin(5, 34., 38.), pin(6, 90., 38.)],
            0,
        )
        .unwrap();
    assert!(
        votes(&tracker, eyes(88, Some(144), true))
            .iter()
            .all(Option::is_none)
    );
}

fn face(x: u32, show: bool, split: bool) -> Vec<u8> {
    let mut image = blank();
    // The third oval is a trailing lookalike. Two asymmetrical details
    // beneath the ovals move together even on the drawing with a blink.
    for center in [x - 28, x] {
        outline(&mut image, center - 9, 30, center + 9, 38);
    }
    if show {
        outline(&mut image, x + 30, 30, x + 48, 38);
    } else if split {
        for y in [22, 38] {
            outline(&mut image, x + 30, y, x + 48, y + 8);
        }
    }
    outline(&mut image, x - 3, 53, x + 25, 81);
    outline(&mut image, x + 54, 56, x + 60, 78);
    image
}

#[test]
fn moving_landmarks_leave_missing_or_ambiguous_regions_dry_then_resume() {
    for split in [false, true] {
        let mut tracker = Tracker::new();
        let marks = [pin(1, 45., 34.), pin(2, 84., 34.)];
        tracker
            .step(&face(45, true, false), W, H, &marks, 0)
            .unwrap();
        let middle = tracker.step(&face(84, false, split), W, H, &[], 0).unwrap();
        check_hit(&middle[0], 84, 34);
        assert!(middle[1].spans.is_empty());
        assert_eq!(
            middle[1].problem,
            Some(if split {
                Problem::Ambiguous
            } else {
                Problem::Lost
            })
        );
        let last = tracker.step(&face(123, true, false), W, H, &[], 0).unwrap();
        check_hit(&last[0], 123, 34);
        check_hit(&last[1], 162, 34);
    }
}

fn nested(dx: u32, left: bool, right: bool, inner: bool) -> Vec<u8> {
    let mut rgba = blank();
    for (cx, ring) in [(40 + dx, left), (108 + dx, right)] {
        if ring {
            outline(&mut rgba, cx - 15, 20, cx + 15, 42);
        }
        if ring || inner {
            outline(&mut rgba, cx - 5, 25, cx + 5, 37);
        }
    }
    // A small independent landmark. Its position follows the drawing.
    outline(&mut rgba, 60 + dx, 64, 90 + dx, 72);
    rgba
}

#[test]
fn alternating_occlusions_do_not_give_a_newly_visible_detail_the_other_sides_color() {
    let first = nested(2, true, true, false);
    let mut tracker = Tracker::new();
    let marks = [
        pin(1, 31., 31.),
        pin(2, 42., 31.),
        pin(3, 119., 31.),
        pin(4, 110., 31.),
    ];
    tracker.step(&first, W, H, &marks, 0).unwrap();
    for (dx, left, right) in [(17, true, false), (22, false, true), (34, true, true)] {
        let rgba = nested(dx, left, right, false);
        let hits = tracker.step(&rgba, W, H, &[], 0).unwrap();
        for (side, center, pair) in [(left, 40 + dx, &hits[..2]), (right, 108 + dx, &hits[2..])] {
            if side {
                check_hit(&pair[0], center + 10, 31);
                check_hit(&pair[1], center, 31);
            } else {
                assert!(
                    pair.iter()
                        .all(|h| h.problem.is_some() && h.spans.is_empty())
                );
            }
        }
    }
}

#[test]
fn losing_an_outer_contour_does_not_erase_the_matching_closed_detail() {
    let mut tracker = Tracker::new();
    let marks = [pin(1, 30., 31.), pin(2, 40., 31.)];
    tracker
        .step(&nested(0, true, true, false), W, H, &marks, 0)
        .unwrap();
    let hits = tracker
        .step(&nested(8, false, true, true), W, H, &[], 0)
        .unwrap();
    assert!(hits[0].problem.is_some() && hits[0].spans.is_empty());
    check_hit(&hits[1], 48, 31);
    // An explicit change of sides always wins.
    let correction = [pin(2, 120., 31.)];
    let hits = tracker
        .step(&nested(12, true, true, false), W, H, &correction, 0)
        .unwrap();
    assert_eq!(hits[1].score, 1.);
    check_hit(&hits[1], 120, 31);
}

// Two independent movements with similar shapes. One detail can be
// hidden by a fold exactly as a different one reaches its old position.
fn moving_details(top: Option<(u32, bool)>, bottom: u32) -> Vec<u8> {
    let mut pixels = blank();
    for (x, y, visible) in top
        .map(|(x, v)| (x, 28, v))
        .into_iter()
        .chain([(bottom, 91, true)])
    {
        if visible {
            outline(&mut pixels, x - 7, y - 6, x + 7, y + 6);
        }
        outline(&mut pixels, x - 31, y - 6, x - 17, y + 6);
        outline(&mut pixels, x - 17, y + 10, x - 1, y + 18);
        outline(&mut pixels, x + 13, y - 11, x + 25, y + 5);
        outline(&mut pixels, x - 9, y - 21, x + 9, y - 13);
    }
    pixels
}

#[test]
fn independent_groups_keep_their_colors_past_a_moving_fold() {
    let mut tracker = Tracker::new();
    tracker
        .step(
            &moving_details(Some((60, true)), 140),
            W,
            H,
            &[pin(1, 60., 28.), pin(2, 140., 91.)],
            0,
        )
        .unwrap();
    for (x, seen) in [(84, true), (108, false), (132, true), (156, true)] {
        let pixels = moving_details(Some((x, seen)), 200 - x);
        let hits = tracker.step(&pixels, W, H, &[], 0).unwrap();
        check_hit(&hits[1], 200 - x, 91);
        if seen {
            check_hit(&hits[0], x, 28)
        } else {
            assert!(hits[0].problem.is_some());
            assert!(hits[0].spans.is_empty());
        }
    }
}

#[test]
fn losing_an_entire_group_never_recolors_a_remote_copy() {
    let mut tracker = Tracker::new();
    let pixels = moving_details(Some((52, true)), 145);
    tracker.step(&pixels, W, H, &[pin(1, 52., 28.)], 0).unwrap();
    let pixels = moving_details(None, 147);
    let hits = tracker.step(&pixels, W, H, &[], 0).unwrap();
    assert!(hits[0].problem.is_some());
    assert!(hits[0].spans.is_empty());
}

fn cuff(x: u32, visible: bool) -> Vec<u8> {
    let mut ink = blank();
    if visible {
        outline(&mut ink, x - 13, 44, x + 13, 62)
    }
    outline(&mut ink, x - 12, 65, x + 12, 81);
    outline(&mut ink, x - 42, 26, x - 29, 55);
    outline(&mut ink, x - 28, 19, x - 2, 35);
    outline(&mut ink, x + 23, 25, x + 31, 41);
    outline(&mut ink, x + 23, 59, x + 42, 92);
    ink
}

#[test]
fn a_hidden_ornament_cannot_claim_a_similar_button_without_local_support() {
    let mut line = blank();
    outline(&mut line, 38, 16, 69, 24);
    outline(&mut line, 27, 63, 49, 97);
    let mut visible = line.clone();
    outline(&mut visible, 50, 40, 67, 57);
    let mut tracker = Tracker::new();
    tracker
        .step(&visible, W, H, &[pin(1, 59., 48.)], 0)
        .unwrap();
    let covered = tracker.step(&line, W, H, &[], 0).unwrap();
    assert!(covered[0].problem.is_some());
    outline(&mut line, 85, 58, 102, 75);
    let elsewhere = tracker.step(&line, W, H, &[], 0).unwrap();
    assert!(elsewhere[0].problem.is_some() && elsewhere[0].spans.is_empty());
    let back = tracker.step(&visible, W, H, &[], 0).unwrap();
    check_hit(&back[0], 59, 48);
}

#[test]
fn cuff_keeps_its_color_when_a_matching_stripe_slides_beside_it() {
    let mut tracker = Tracker::new();
    tracker
        .step(&cuff(53, true), W, H, &[pin(1, 53., 53.)], 0)
        .unwrap();
    for x in [76, 99, 122] {
        let hits = tracker.step(&cuff(x, true), W, H, &[], 0).unwrap();
        check_hit(&hits[0], x, 53);
        assert!(!contains(&hits[0], x, 73));
    }
}

#[test]
fn missing_stripe_cannot_claim_its_neighbor_as_the_cuff_moves() {
    let mut tracker = Tracker::new();
    tracker
        .step(&cuff(53, true), W, H, &[pin(1, 53., 53.)], 0)
        .unwrap();
    let hidden = tracker.step(&cuff(76, false), W, H, &[], 0).unwrap();
    assert!(hidden[0].problem.is_some() && hidden[0].spans.is_empty());
    let back = tracker.step(&cuff(99, true), W, H, &[], 0).unwrap();
    check_hit(&back[0], 99, 53);
}
