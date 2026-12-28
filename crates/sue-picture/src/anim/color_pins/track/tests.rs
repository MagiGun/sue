mod protection;
mod repeated;

use super::*;

const W: u32 = 200;
const H: u32 = 120;

fn blank() -> Vec<u8> {
    vec![0; (W * H * 4) as usize]
}

fn alpha(x: u32, y: u32) -> usize {
    ((y * W + x) * 4 + 3) as usize
}

fn outline(pixels: &mut [u8], left: u32, top: u32, right: u32, bottom: u32) {
    for x in left..=right {
        pixels[alpha(x, top)] = 255;
        pixels[alpha(x, bottom)] = 255;
    }
    for y in top..=bottom {
        pixels[alpha(left, y)] = 255;
        pixels[alpha(right, y)] = 255;
    }
}

fn pin(id: u32, x: f32, y: f32) -> Seed {
    Seed {
        id,
        x,
        y,
        exclude: false,
    }
}

fn contains(hit: &Hit, x: u32, y: u32) -> bool {
    hit.spans
        .iter()
        .any(|&[row, a, b]| row == y && (a..b).contains(&x))
}

fn check_hit(hit: &Hit, x: u32, y: u32) {
    assert_eq!(hit.problem, None, "pin {} at {x}, {y}", hit.id);
    assert!((0.5..=1.0).contains(&hit.score));
    assert!(
        contains(hit, x, y),
        "pin {} landed at {}, {} instead of {x}, {y}",
        hit.id,
        hit.x,
        hit.y
    );
    assert!(contains(hit, hit.x as u32, hit.y as u32));
    assert!(hit.spans.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn inner_holes_and_ink_are_left_clear_and_exterior_never_paints() {
    let mut image = blank();
    outline(&mut image, 19, 10, 80, 90);
    outline(&mut image, 39, 40, 56, 63);
    for y in 11..90 {
        image[alpha(19, y)] = 136;
        image[alpha(20, y)] = 44;
    }
    let pins = [
        pin(4, 19.3, 20.2),
        Seed {
            exclude: true,
            ..pin(2, 42.0, 50.0)
        },
        pin(1, 26.0, 34.0),
        pin(3, 0.0, 25.0),
        pin(5, 208.0, 2.0),
        Seed {
            exclude: true,
            ..pin(6, 0.0, 0.0)
        },
    ];
    let hits = Tracker::new().step(&image, W, H, &pins, 0).unwrap();
    check_hit(&hits[0], 20, 50);
    assert_eq!(hits[0].spans.first(), Some(&[11, 20, 80]));
    assert!(!contains(&hits[0], 19, 50) && !contains(&hits[0], 41, 51));
    assert!(hits[1..].iter().all(|hit| hit.spans.is_empty()));
    assert_eq!(hits[1].problem, None);
    assert_eq!(hits[2].problem, Some(Problem::Outside));
    assert_eq!(hits[3].problem, Some(Problem::Ink));
    assert_eq!(hits[4].problem, Some(Problem::Outside));
    assert_eq!(hits[5].problem, None);
}

#[test]
fn close_only_short_supported_breaks_and_preserve_the_tiny_enclosure() {
    for missing in 1..=4 {
        let mut image = blank();
        outline(&mut image, 10, 8, 61, 72);
        outline(&mut image, 30, 23, 32, 25);
        for i in 0..missing {
            image[alpha(25 + i, 8)] = 0;
            image[alpha(61, 40 + i)] = 0;
        }
        let pins = [pin(1, 14.0, 12.0), pin(2, 31.5, 24.5)];
        for gap in 0..=3 {
            let hits = Tracker::new().step(&image, W, H, &pins, gap).unwrap();
            if gap >= missing {
                check_hit(&hits[0], 13, 12);
                assert!(!contains(&hits[0], 25, 7));
                assert!(!contains(&hits[0], 62, 40));
            } else {
                assert_eq!(hits[0].problem, Some(Problem::Outside));
                assert!(hits[0].spans.is_empty());
            }
            assert_eq!(hits[1].spans, [[24, 31, 32]]);
        }
    }
}

#[test]
fn repeated_shapes_travel_more_than_their_width_including_across_a_hold() {
    let mut tracker = Tracker::new();
    let mut pins = vec![pin(1, 23.0, 40.0), pin(2, 54.0, 40.0)];
    for (x, y) in [(23, 40), (54, 42), (54, 42), (84, 48), (114, 54), (145, 57)] {
        let mut image = blank();
        for u in [x, x + 31] {
            outline(&mut image, u - 6, y - 4, u + 6, y + 4);
        }
        let hits = tracker.step(&image, W, H, &pins, 0).unwrap();
        check_hit(&hits[0], x, y);
        check_hit(&hits[1], x + 31, y);
        assert!(hits[0].score > 0.73);
        pins.clear();
    }
}

#[test]
fn rotation_foreshortening_and_a_mild_perspective_change_carry_an_offset_pin() {
    let mut tracker = Tracker::new();
    let mut pins = vec![pin(1, 47.5, 50.5)];
    for (i, (cx, cy, a, b, angle)) in [
        (40.5, 50.5, 19.0, 10.0, 0.0),
        (73.5, 47.5, 17.0, 8.0, 0.42),
        (104.5, 49.5, 22.0, 9.0, 0.91),
        (132.5, 56.5, 24.0, 8.0, 1.32),
        (158.5, 64.5, 21.0, 7.0, 1.80),
    ]
    .into_iter()
    .enumerate()
    {
        let mut image = blank();
        for y in 0..H {
            for x in 0..W {
                let p = Point(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy).turn(-angle);
                let slope = 1.0 + 0.03 * i as f32 * p.0 / a;
                let d = (p.0 / a).hypot(p.1 / (b * slope));
                if (d - 1.0).abs() * b < 0.8 {
                    image[alpha(x, y)] = 255;
                }
            }
        }
        let hits = tracker.step(&image, W, H, &pins, 0).unwrap();
        check_hit(&hits[0], cx as u32, cy as u32);
        let expected = Point(cx, cy) + Point(a * 7.0 / 19.0, 0.0).turn(angle);
        let error = (Point(hits[0].x, hits[0].y) - expected).length();
        assert!(error < 2.2, "drawing {i}: {error}");
        pins.clear();
    }
}

#[test]
fn a_hidden_region_does_not_steal_a_stationary_neighbor_and_can_return() {
    let mut tracker = Tracker::new();
    let mut pins = vec![pin(7, 26.0, 45.0)];
    for x in [26, 45, 0, 83] {
        let mut image = blank();
        outline(&mut image, 94, 40, 106, 50);
        if x != 0 {
            outline(&mut image, x - 6, 40, x + 6, 50);
        }
        let hits = tracker.step(&image, W, H, &pins, 0).unwrap();
        if x == 0 {
            assert_eq!(hits[0].problem, Some(Problem::Lost));
            assert!(hits[0].spans.is_empty());
        } else {
            check_hit(&hits[0], x, 45);
        }
        pins.clear();
    }
}

#[test]
fn a_removed_divider_or_equally_plausible_continuations_require_review() {
    let mut tracker = Tracker::new();
    let mut image = blank();
    outline(&mut image, 30, 30, 70, 50);
    for y in 30..=50 {
        image[alpha(50, y)] = 255;
    }
    tracker
        .step(&image, W, H, &[pin(3, 40.0, 40.0)], 0)
        .unwrap();
    for y in 31..50 {
        image[alpha(50, y)] = 0;
    }
    let merged = tracker.step(&image, W, H, &[], 0).unwrap();
    assert!(merged[0].problem.is_some() && merged[0].spans.is_empty());

    let mut tracker = Tracker::new();
    let mut image = blank();
    outline(&mut image, 60, 50, 80, 70);
    tracker
        .step(&image, W, H, &[pin(3, 70.0, 60.0)], 0)
        .unwrap();
    let mut split = blank();
    for x in [40, 100] {
        outline(&mut split, x - 10, 50, x + 10, 70);
    }
    let hits = tracker.step(&split, W, H, &[], 0).unwrap();
    assert_eq!(hits[0].problem, Some(Problem::Ambiguous));
    assert!(hits[0].spans.is_empty());
}

#[test]
fn exclusions_conflicts_and_corrections_do_not_disturb_other_pins() {
    let mut tracker = Tracker::new();
    let mut image = blank();
    outline(&mut image, 20, 20, 36, 42);
    outline(&mut image, 80, 40, 92, 50);
    let pins = [pin(1, 22.0, 25.0), pin(2, 84.0, 44.0)];
    tracker.step(&image, W, H, &pins, 0).unwrap();
    let block = Seed {
        exclude: true,
        ..pin(3, 28.0, 40.0)
    };
    let hits = tracker.step(&image, W, H, &[block], 0).unwrap();
    for index in [0, 2] {
        assert_eq!(hits[index].problem, Some(Problem::Conflict));
        assert!(hits[index].spans.is_empty());
    }
    check_hit(&hits[1], 84, 44);
    for _ in 0..3 {
        let hits = tracker.step(&image, W, H, &[], 0).unwrap();
        assert!(hits[0].spans.is_empty() && hits[2].spans.is_empty());
        assert_eq!(hits[0].problem, Some(Problem::Conflict));
        check_hit(&hits[1], 84, 44);
    }
    let fixed = [Seed { x: 2.0, ..block }];
    let hits = tracker.step(&image, W, H, &fixed, 0).unwrap();
    check_hit(&hits[0], 22, 25);
    let fixed = [pin(1, 33.0, 24.0)];
    let hits = tracker.step(&image, W, H, &fixed, 0).unwrap();
    check_hit(&hits[0], 33, 24);
    assert_eq!((hits[0].x, hits[0].y), (33.0, 24.0));
    check_hit(&hits[1], 84, 44);
    assert!(hits[2].spans.is_empty());
}

#[test]
fn invalid_input_never_partially_updates_the_tracker() {
    let mut image = blank();
    outline(&mut image, 4, 5, 41, 39);
    let mut tracker = Tracker::new();
    let seed = pin(4, 12.0, 16.0);
    tracker.step(&image, W, H, &[seed], 0).unwrap();
    assert!(
        tracker
            .step(&image[..99], W, H, &[pin(4, 0.0, 0.0)], 0)
            .is_none()
    );
    assert!(tracker.step(&image, u32::MAX, u32::MAX, &[], 0).is_none());
    assert!(tracker.step(&image, W, H, &[seed, seed], 0).is_none());
    assert!(
        tracker
            .step(&image, W, H, &[pin(4, 5.0, f32::NAN)], 0)
            .is_none()
    );
    for _ in 0..4 {
        check_hit(&tracker.step(&image, W, H, &[], 0).unwrap()[0], 12, 16);
    }
}

#[test]
fn nearby_moving_contours_outweigh_identical_stationary_distractors() {
    let mut tracker = Tracker::new();
    let mut seeds = vec![pin(1, 33.0, 42.0), pin(2, 57.0, 42.0)];
    for (cx, cy) in [(45, 42), (69, 53), (93, 57), (117, 50)] {
        let mut image = blank();
        outline(&mut image, cx - 36, cy - 37, cx + 36, cy + 38);
        outline(&mut image, cx - 13, cy + 14, cx + 13, cy + 19);
        for x in [cx - 12, cx + 12] {
            outline(&mut image, x - 3, cy - 3, x + 3, cy + 3);
        }
        for x in [8, 46, 84, 122, 160] {
            outline(&mut image, x - 3, 80, x + 3, 86);
        }
        let hits = tracker.step(&image, W, H, &seeds, 0).unwrap();
        check_hit(&hits[0], cx - 12, cy);
        check_hit(&hits[1], cx + 12, cy);
        seeds.clear();
    }
}

#[test]
fn small_motion_in_a_repeated_grid_stays_local() {
    let mut tracker = Tracker::new();
    for shift in 0..4 {
        let mut image = blank();
        for y in (12..105).step_by(20) {
            for x in (11..187).step_by(20) {
                let x = x + shift;
                outline(&mut image, x - 4, y - 4, x + 4, y + 4);
            }
        }
        let seeds = [pin(1, 71.25, 52.5), pin(2, 111.0, 72.0)];
        let hits = tracker
            .step(&image, W, H, if shift == 0 { &seeds } else { &[] }, 0)
            .unwrap();
        check_hit(&hits[0], 71 + shift, 52);
        check_hit(&hits[1], 111 + shift, 72);
    }
}

#[test]
fn diagonal_breaks_can_be_closed_without_painting_the_bridge() {
    let mut image = blank();
    for i in 0..=20 {
        for x in [40 - i, 40 + i] {
            image[alpha(x, 20 + i)] = 255;
            image[alpha(x, 60 - i)] = 255;
        }
    }
    image[alpha(46, 26)] = 0;
    image[alpha(47, 27)] = 0;
    let pins = [pin(8, 40.0, 40.0)];
    let open = Tracker::new().step(&image, W, H, &pins, 1).unwrap();
    assert_eq!(open[0].problem, Some(Problem::Outside));
    let closed = Tracker::new().step(&image, W, H, &pins, 2).unwrap();
    check_hit(&closed[0], 40, 40);
    assert!(!contains(&closed[0], 46, 26));
}

#[test]
fn a_long_absence_needs_a_fresh_observation() {
    let mut tracker = Tracker::new();
    let mut image = blank();
    outline(&mut image, 10, 16, 26, 22);
    let seeds = [pin(42, 16.0, 19.0)];
    tracker.step(&image, W, H, &seeds, 0).unwrap();
    let empty = blank();
    for drawing in [&empty, &empty, &empty, &image] {
        let h = tracker.step(drawing, W, H, &[], 0).unwrap();
        assert_eq!(h[0].problem, Some(Problem::Lost));
        assert!(h[0].spans.is_empty());
    }
    check_hit(&tracker.step(&image, W, H, &seeds, 0).unwrap()[0], 16, 19);
}

#[test]
fn scanline_regions_match_four_connected_floods() {
    // Compare an independent pixel flood with long rows, islands,
    // splits and joins at several different densities.
    let (w, h) = (37_usize, 28_usize);
    let mut state = 1_u32;
    for threshold in [20, 64, 112, 140, 190, 230] {
        let mut rgba = vec![0; 4 * w * h];
        for p in rgba.as_chunks_mut::<4>().0 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            p[3] = if (state >> 24) < threshold { 255 } else { 0 };
        }
        let frame = Frame::read(&rgba, w as u32, h as u32, 0).unwrap();
        let mut seen = vec![false; w * h];
        let mut found = vec![false; frame.regions.len()];
        found[0] = true;
        for i in 0..w * h {
            if seen[i] || rgba[4 * i + 3] != 0 {
                continue;
            }
            let locate = |j: usize| frame.locate(Point((j % w) as f32, (j / w) as f32)).unwrap();
            let label = locate(i);
            let mut outside = false;
            let mut todo = vec![i];
            while let Some(j) = todo.pop() {
                if seen[j] || rgba[4 * j + 3] != 0 {
                    continue;
                }
                seen[j] = true;
                assert_eq!(locate(j), label);
                let (x, y) = (j % w, j / w);
                outside |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
                if x > 0 {
                    todo.push(j - 1);
                }
                if y > 0 {
                    todo.push(j - w);
                }
                if x + 1 < w {
                    todo.push(j + 1);
                }
                if y + 1 < h {
                    todo.push(j + w);
                }
            }
            assert_eq!(label == 0, outside);
            if !outside {
                assert!(!found[label]);
                found[label] = true;
            }
        }
        assert!(found.into_iter().all(|v| v));
    }
}

#[test]
fn auto_paint_covers_antialiasing_under_the_ink_but_preserves_the_silhouette() {
    let mut data = blank();
    outline(&mut data, 10, 10, 60, 65);
    for n in 13..=58 {
        data[alpha(n, 9)] = 144;
        data[alpha(n, 11)] = 144;
        data[alpha(9, n)] = 217;
        data[alpha(11, n)] = 217;
        data[alpha(n, 24)] = 124;
    }
    data[alpha(30, 10)] = 0;
    data[alpha(30, 11)] = 0;
    let hits = Tracker::new()
        .step(&data, W, H, &[pin(1, 18., 33.)], 1)
        .unwrap();
    let h = &hits[0];
    check_hit(h, 18, 33);
    assert!(contains(h, 20, 11) && contains(h, 11, 20) && contains(h, 40, 24));
    assert!(!contains(h, 20, 9) && !contains(h, 9, 20) && !contains(h, 30, 10));
    assert!(!contains(h, 22, 10) && !contains(h, 10, 20));
}

#[test]
fn auto_paint_shared_soft_ink_has_one_owner_and_cannot_cover_an_exclusion() {
    let mut data = blank();
    outline(&mut data, 10, 10, 60, 65);
    for n in 11..65 {
        data[alpha(30, n)] = 145;
    }
    let a = pin(1, 20., 30.);
    let mut b = pin(2, 40., 30.);
    let hits = Tracker::new().step(&data, W, H, &[a, b], 0).unwrap();
    assert_eq!(hits.iter().filter(|h| contains(h, 30, 20)).count(), 1);
    assert!(!contains(&hits[0], 31, 20) && !contains(&hits[1], 29, 20));
    b.exclude = true;
    let hits = Tracker::new().step(&data, W, H, &[a, b], 0).unwrap();
    assert!(contains(&hits[0], 29, 20));
    assert!(!contains(&hits[0], 30, 20) && !contains(&hits[0], 31, 20));
    assert!(hits[1].spans.is_empty());
}
