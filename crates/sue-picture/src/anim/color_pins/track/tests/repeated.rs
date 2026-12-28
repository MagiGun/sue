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
