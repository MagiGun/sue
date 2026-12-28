//! Exercise the review in both directions, including the real timeline,
//! raster segmentation, correction restart and collision pass.

use crate::anim::color_pins::{
    Mark, Pins, Review,
    track::{Hit, Problem},
};
use crate::{anim, doc};
use sue_core::{Arena, EntityId, ReversibleTransaction};

type BoxOutline = (u32, u32, u32);

struct Scene {
    arena: Arena,
    page: EntityId,
    folder: EntityId,
    inks: Vec<EntityId>,
}

impl Scene {
    fn new(frames: &[(u32, &[BoxOutline])]) -> Self {
        let mut arena = Arena::new();
        let (mut make, page) = doc::create(&doc::NewPicture {
            width: 420,
            height: 84,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        anim::new_timeline(&arena, page, 12, 16)
            .apply(&mut arena)
            .unwrap();
        let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
        let mut inks = Vec::new();
        for &(frame, shapes) in frames {
            let (mut add, ink) = anim::new_cel(&arena, page, folder, frame).unwrap();
            add.apply(&mut arena).unwrap();
            doc::rewrite(&arena, ink, "Ink", |pixels, w, _| {
                for &(x, y, radius) in shapes {
                    for row in y - radius..=y + radius {
                        for col in x - radius..=x + radius {
                            if row.abs_diff(y) == radius || col.abs_diff(x) == radius {
                                pixels[((row * w + col) * 4 + 3) as usize] = 255;
                            }
                        }
                    }
                }
            })
            .unwrap()
            .unwrap()
            .apply(&mut arena)
            .unwrap();
            inks.push(ink);
        }
        Self {
            arena,
            page,
            folder,
            inks,
        }
    }

    fn mark(&self, index: usize, x: u32) -> Mark {
        Mark {
            ink: self.inks[index],
            at: [x as f32 + 0.5, 40.5],
        }
    }

    fn review(&self, start: u32, reverse: bool, pins: Pins) -> Review {
        Review::new(
            &self.arena,
            self.page,
            self.folder,
            start..=15,
            reverse,
            pins,
        )
        .unwrap()
    }

    fn finish(&self, review: &mut Review) {
        for _ in review.processed()..review.drawings().len() {
            review.step(&self.arena).unwrap();
        }
        assert!(review.ready());
    }

    fn hit<'a>(&self, review: &'a Review, index: usize) -> &'a Hit {
        &review
            .drawings()
            .iter()
            .find(|d| d.ink == self.inks[index])
            .unwrap()
            .hits[0]
    }
}

fn paint(first: Mark) -> Pins {
    let mut pins = Pins::default();
    pins.add(first, [0, 120, 255, 255], None, false).unwrap();
    pins
}

fn painted(hit: &Hit, x: u32, y: u32) -> bool {
    hit.problem.is_none()
        && hit
            .spans
            .iter()
            .any(|&[row, a, b]| row == y && (a..b).contains(&x))
}

#[test]
fn timed_marks_rescue_a_fast_jump_through_holds_blanks_and_a_reused_endpoint() {
    let mut scene = Scene::new(&[
        (0, &[(20, 40, 4)]),
        (4, &[(110, 40, 4)]),
        (12, &[(350, 40, 4)]),
    ]);
    let seq = anim::timeline(&scene.arena, scene.page).unwrap();
    let seq = anim::assign(seq, 0, 2, None, scene.folder, 16);
    let seq = anim::assign(&seq, 0, 14, Some(scene.inks[0]), scene.folder, 16);
    anim::set(scene.page, seq, "Reuse")
        .apply(&mut scene.arena)
        .unwrap();
    // The review starts during the first hold. From 1 to 12 the feature
    // moves 30 pixels per frame. The only middle drawing is at frame 4.
    for reverse in [false, true] {
        let (a, b) = (scene.mark(0, 20), scene.mark(2, 350));
        let mut pins = paint(if reverse { b } else { a });
        let mut run = scene.review(1, reverse, pins.clone());
        scene.finish(&mut run);
        assert_eq!(run.drawings().len(), 3);
        assert_eq!(scene.hit(&run, 1).problem, Some(Problem::Lost));
        pins.pins[0].place(if reverse { a } else { b });
        pins.pins[0].marks.reverse();
        run.restart(pins.clone()).unwrap();
        scene.finish(&mut run);
        assert_eq!(run.regions(), 3);
        assert!(painted(scene.hit(&run, 1), 110, 40));
        assert_eq!(run.pins(), &pins);
        let mut copy = run.clone();
        scene.finish(&mut copy);
        assert!(painted(scene.hit(&copy, 1), 110, 40));
        pins.pins[0].marks.remove(0);
        run.restart(pins).unwrap();
        scene.finish(&mut run);
        assert_eq!(scene.hit(&run, 1).problem, Some(Problem::Lost));
    }
}

#[test]
fn a_second_mark_resolves_a_tie_but_does_not_steer_a_clear_curved_match() {
    for (x, y, ambiguous) in [(70, 40, true), (100, 32, false)] {
        let scene = Scene::new(&[
            (0, &[(100, 40, 4)]),
            (1, &[(x, y, 4), (130, 40, 4)]),
            (2, &[(160, 40, 4)]),
            (3, &[(300, 40, 4)]),
        ]);
        let mut pins = paint(scene.mark(0, 100));
        let mut run = scene.review(0, false, pins.clone());
        scene.finish(&mut run);
        if ambiguous {
            assert_eq!(scene.hit(&run, 1).problem, Some(Problem::Ambiguous));
        } else {
            assert!(painted(scene.hit(&run, 1), x, y));
        }
        pins.pins[0].place(scene.mark(2, 160));
        run.restart(pins).unwrap();
        scene.finish(&mut run);
        let middle = scene.hit(&run, 1);
        assert_eq!(painted(middle, 130, 40), ambiguous);
        assert_eq!(painted(middle, x, y), !ambiguous);
        assert_eq!(scene.hit(&run, 2).x, 160.5);
        assert_eq!(scene.hit(&run, 3).problem, Some(Problem::Lost));
    }
}

#[test]
fn a_guess_needs_both_real_endpoints_and_cannot_take_a_stationary_neighbor() {
    for end in [
        &[(390, 40, 4)][..],
        &[(320, 40, 16)],
        &[(320, 40, 4), (170, 40, 4)],
    ] {
        let scene = Scene::new(&[(0, &[(20, 40, 4)]), (1, &[(170, 40, 4)]), (2, end)]);
        let mut pins = paint(scene.mark(0, 20));
        pins.pins[0].place(scene.mark(2, 320));
        let mut run = scene.review(0, false, pins);
        for _ in 0..2 {
            assert!(!run.step(&scene.arena).unwrap());
        }
        assert!(scene.hit(&run, 1).spans.is_empty());
        scene.finish(&mut run);
        assert!(scene.hit(&run, 1).spans.is_empty());
        assert_eq!(scene.hit(&run, 1).problem, Some(Problem::Lost));
    }
}

#[test]
fn an_exclusion_and_a_color_claiming_the_same_prediction_both_stay_empty() {
    let scene = Scene::new(&[
        (0, &[(20, 40, 4), (60, 40, 4)]),
        (1, &[(170, 40, 4)]),
        (2, &[(320, 40, 4), (280, 40, 4)]),
    ]);
    let mut pins = paint(scene.mark(0, 20));
    pins.pins[0].place(scene.mark(2, 320));
    pins.add(scene.mark(0, 60), [0; 4], None, true).unwrap();
    pins.pins[1].place(scene.mark(2, 280));
    let mut run = scene.review(0, false, pins.clone());
    scene.finish(&mut run);
    let hits = &run.drawings()[1].hits;
    assert_eq!(hits.len(), 2);
    assert!(
        hits.iter()
            .all(|h| h.problem == Some(Problem::Conflict) && h.spans.is_empty())
    );
    pins.pins.remove(0);
    run.restart(pins).unwrap();
    scene.finish(&mut run);
    assert_eq!(scene.hit(&run, 1).problem, None);
    assert_eq!(run.regions(), 0);
}

#[test]
fn a_hidden_feature_does_not_license_a_large_region_or_a_late_reappearance() {
    let scene = Scene::new(&[
        (0, &[(20, 40, 4)]),
        (1, &[(90, 40, 15)]),
        (2, &[(160, 40, 15)]),
        (3, &[(230, 40, 15)]),
        (4, &[(300, 40, 4)]),
        (5, &[(370, 40, 4)]),
    ]);
    let mut pins = paint(scene.mark(0, 20));
    pins.pins[0].place(scene.mark(5, 370));
    let mut run = scene.review(0, false, pins);
    scene.finish(&mut run);
    assert_eq!(run.regions(), 2);
    for i in 1..5 {
        assert_eq!(scene.hit(&run, i).problem, Some(Problem::Lost));
        assert!(scene.hit(&run, i).spans.is_empty());
    }
}

#[test]
fn prediction_never_snaps_from_ink_or_exterior_or_decides_between_near_twins() {
    for middle in [
        &[(174, 40, 4)][..],
        &[(210, 40, 4)],
        &[(170, 40, 4), (180, 40, 4)],
    ] {
        let scene = Scene::new(&[(0, &[(20, 40, 4)]), (1, middle), (2, &[(320, 40, 4)])]);
        let mut pins = paint(scene.mark(0, 20));
        pins.pins[0].place(scene.mark(2, 320));
        let mut run = scene.review(0, false, pins);
        scene.finish(&mut run);
        assert!(scene.hit(&run, 1).spans.is_empty());
    }
}

#[test]
fn a_turn_uses_the_nearest_pair_and_saves_only_real_marks() {
    let mut scene = Scene::new(&[
        (0, &[(20, 40, 4)]),
        (1, &[(110, 40, 4)]),
        (2, &[(200, 40, 4)]),
        (3, &[(110, 40, 4)]),
        (4, &[(20, 40, 4)]),
    ]);
    let mut pins = paint(scene.mark(4, 20));
    pins.pins[0].place(scene.mark(0, 20));
    pins.pins[0].place(scene.mark(2, 200));
    let mut run = scene.review(0, false, pins.clone());
    scene.finish(&mut run);
    assert_eq!(run.regions(), 5);
    for index in [1, 3] {
        assert!(painted(scene.hit(&run, index), 110, 40));
    }
    run.edit(&scene.arena, false)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    assert_eq!(Pins::read(&scene.arena, scene.folder), Some(pins));
}
