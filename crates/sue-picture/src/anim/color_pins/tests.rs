//! End-to-end review, persistence and rendering. Keep the production
//! tracker and commit path in this test, including repeated exposures.

use super::*;
use crate::composite::{RenderOptions, render_view};
use sue_core::{ReversibleTransaction, SueFile, UndoStack};
use sue_model::picture;

const HAIR: [u8; 4] = [46, 36, 84, 255];
const IRIS: [u8; 4] = [0, 118, 166, 255];

fn scene() -> (Arena, EntityId, EntityId, [EntityId; 3]) {
    let mut arena = Arena::new();
    let (mut create, page) = doc::create(&doc::NewPicture {
        width: 128,
        height: 88,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, page, 12, 10)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    // Two nested eye contours (iris and white catchlight), a separate
    // hair mass and a changing width and position across the turn.
    let inks = [0, 2, 4].map(|frame| {
        let (mut add, ink) = anim::new_cel(&arena, page, folder, frame).unwrap();
        add.apply(&mut arena).unwrap();
        let dx = frame * 2;
        doc::rewrite(&arena, ink, "Ink", |pixels, w, _| {
            for [left, top, right, bottom] in [
                [12 + dx, 7, 99 + dx, 30],
                [44 + dx, 39, 75 + frame, 73],
                [50 + dx, 44, 57 + dx, 51],
            ] {
                for y in top..=bottom {
                    for x in left..=right {
                        if x == left || x == right || y == top || y == bottom {
                            pixels[((y * w + x) * 4 + 3) as usize] = 255;
                        }
                    }
                }
            }
        })
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
        ink
    });
    let seq = anim::assign(
        anim::timeline(&arena, page).unwrap(),
        0,
        6,
        None,
        folder,
        10,
    );
    let seq = anim::assign(&seq, 0, 8, Some(inks[0]), folder, 10);
    anim::set(page, seq, "Reuse").apply(&mut arena).unwrap();
    (arena, page, folder, inks)
}

fn marks(ink: EntityId) -> Pins {
    let mut pins = Pins::default();
    for (at, color, exclude) in [
        ([24., 19.], HAIR, false),
        ([61., 63.], IRIS, false),
        ([54., 47.], [255; 4], true),
    ] {
        pins.add(Mark { ink, at }, color, None, exclude).unwrap();
    }
    pins
}

fn advance(run: &mut Review, arena: &Arena) {
    for i in 1..=run.drawings().len() {
        assert_eq!(run.step(arena).unwrap(), i == run.drawings().len());
        assert_eq!(run.processed(), i);
    }
    assert!(run.ready());
    assert!(run.step(arena).unwrap());
}

fn pixel(arena: &Arena, page: EntityId, frame: u32, x: u32, y: u32) -> Vec<u8> {
    let view = anim::frame_view(arena, page, frame, None, Some(false)).unwrap();
    render_view(
        arena,
        page,
        [x, y, x + 1, y + 1],
        RenderOptions::default(),
        Some(&view),
    )
}

#[test]
fn head_turn_protects_catchlights_and_blank_reuses_results_and_reopens() {
    let (mut arena, page, folder, [a, b, c]) = scene();
    let pins = marks(a);
    let mut run = Review::new(&arena, page, folder, 1..=9, false, pins.clone()).unwrap();
    assert_eq!(
        run.drawings()
            .iter()
            .map(|d| (d.frame, d.ink, d.repeated))
            .collect::<Vec<_>>(),
        [(1, a, true), (2, b, true), (4, c, true)]
    );
    let revision = arena.revision();
    assert!(run.edit(&arena, false).is_err());
    advance(&mut run, &arena);
    assert_eq!(run.regions(), 6);
    assert!(run.drawings().iter().all(|d| !d.uncertain()));
    assert_eq!(arena.revision(), revision);
    let mut history = UndoStack::new();
    let edit = run.edit(&arena, false).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert!(run.edit(&arena, false).is_err());
    assert_eq!(Pins::read(&arena, folder), Some(pins.clone()));
    assert!(result_for(&arena, c, 3).is_none());
    for frame in 0..10 {
        let blank = matches!(frame, 6 | 7);
        let dx = if frame >= 6 { 0 } else { frame / 2 * 4 };
        assert_eq!(
            pixel(&arena, page, frame, 23 + dx, 15),
            if blank { [0; 4] } else { HAIR }
        );
        assert_eq!(
            pixel(&arena, page, frame, 60 + dx, 62),
            if blank { [0; 4] } else { IRIS }
        );
        assert_eq!(pixel(&arena, page, frame, 52 + dx, 48), [0; 4]);
        assert_eq!(pixel(&arena, page, frame, 0, 0), [0; 4]);
    }
    let original = result_for(&arena, b, 2).unwrap();
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(Pins::read(&arena, folder), Some(Pins::default()));
    assert_eq!(pixel(&arena, page, 2, 62, 62), [0; 4]);
    assert!(history.redo(&mut arena).unwrap());
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let mut loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let mut saved = Pins::read(&loaded, folder).unwrap();
    assert_eq!(saved, pins);
    saved.pins[1].color = HAIR;
    let mut revise = Review::new(&loaded, page, folder, 0..=9, false, saved).unwrap();
    advance(&mut revise, &loaded);
    revise
        .edit(&loaded, false)
        .unwrap()
        .apply(&mut loaded)
        .unwrap();
    assert_eq!(result_for(&loaded, b, 2), Some(original));
    assert_eq!(pixel(&loaded, page, 2, 62, 62), HAIR);
}

#[test]
fn open_highlight_flags_one_held_drawing_and_only_that_iris_needs_a_retry() {
    let (mut arena, page, folder, [a, b, c]) = scene();
    doc::rewrite(&arena, b, &tr!("color-pins-paint"), |pixels, w, _| {
        pixels[((44 * w + 57) * 4 + 3) as usize] = 0;
    })
    .unwrap()
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    let mut pins = marks(a);
    let mut run = Review::new(&arena, page, folder, 0..=9, false, pins.clone()).unwrap();
    advance(&mut run, &arena);
    assert_eq!(run.regions(), 5);
    assert_eq!(
        run.drawings()
            .iter()
            .filter(|d| d.uncertain())
            .map(|d| (d.ink, d.frame, d.repeated))
            .collect::<Vec<_>>(),
        [(b, 2, true)]
    );
    for h in &run.drawings()[1].hits[1..] {
        assert_eq!(h.problem, Some(track::Problem::Conflict));
        assert!(h.spans.is_empty());
    }
    let mut history = UndoStack::new();
    let edit = run.edit(&arena, false).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(Pins::read(&arena, folder), Some(pins.clone()));
    assert!(result_for(&arena, b, 2).is_none());
    let hair = result_for(&arena, b, 1).unwrap();
    let last = result_for(&arena, c, 2).unwrap();
    for frame in [2, 3] {
        assert_eq!(pixel(&arena, page, frame, 28, 19), HAIR);
        assert_eq!(pixel(&arena, page, frame, 65, 63), [0; 4]);
        assert_eq!(pixel(&arena, page, frame, 58, 47), [0; 4]);
    }
    assert_eq!(pixel(&arena, page, 4, 69, 63), IRIS);
    assert_eq!(pixel(&arena, page, 4, 62, 47), [0; 4]);
    assert_eq!(pixel(&arena, page, 8, 61, 63), IRIS);

    // Correct only this drawing, with a supported one-pixel repair.
    pins.gap = 1;
    pins.pins[1].place(Mark {
        ink: b,
        at: [65., 63.],
    });
    pins.pins[2].place(Mark {
        ink: b,
        at: [58., 47.],
    });
    let mut retry = Review::new(&arena, page, folder, 2..=3, false, pins).unwrap();
    advance(&mut retry, &arena);
    assert_eq!(retry.regions(), 1);
    assert!(!retry.drawings()[0].uncertain());
    let edit = retry.edit(&arena, false).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(result_for(&arena, b, 1), Some(hair));
    assert_eq!(result_for(&arena, c, 2), Some(last));
    for frame in [2, 3] {
        assert_eq!(pixel(&arena, page, frame, 65, 63), IRIS);
        assert_eq!(pixel(&arena, page, frame, 58, 47), [0; 4]);
        assert_eq!(pixel(&arena, page, frame, 57, 44), [0; 4]);
    }
    assert!(history.undo(&mut arena).unwrap());
    assert!(result_for(&arena, b, 2).is_none());
    assert_eq!(pixel(&arena, page, 3, 65, 63), [0; 4]);
    assert_eq!(pixel(&arena, page, 3, 28, 19), HAIR);
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(pixel(&arena, page, 3, 65, 63), IRIS);
    assert_eq!(pixel(&arena, page, 3, 58, 47), [0; 4]);
}

#[test]
fn corrections_do_not_change_a_held_drawing_twice_or_recycle_its_pin_number() {
    let (mut arena, page, folder, [a, b, c]) = scene();
    let mut p = marks(a);
    let mut r = Review::new(&arena, page, folder, 0..=9, true, p.clone()).unwrap();
    assert_eq!(
        r.drawings().iter().map(|d| d.ink).collect::<Vec<_>>(),
        [a, c, b]
    );
    p.pins[1].place(Mark {
        ink: c,
        at: [0., 0.],
    });
    r.restart(p.clone()).unwrap();
    advance(&mut r, &arena);
    assert!(r.drawings()[1].uncertain());
    p.pins[1].place(Mark {
        ink: c,
        at: [64., 60.],
    });
    assert_eq!(p.pins[1].marks.len(), 2);
    p.pins.remove(2);
    let id = p
        .add(
            Mark {
                ink: a,
                at: [54., 47.],
            },
            [255; 4],
            None,
            true,
        )
        .unwrap();
    assert_eq!(id, 4);
    r.restart(p.clone()).unwrap();
    assert_eq!(r.processed(), 0);
    assert_eq!(r.regions(), 0);
    advance(&mut r, &arena);
    assert!(!r.drawings()[1].uncertain());
    r.edit(&arena, true).unwrap().apply(&mut arena).unwrap();
    assert_eq!(Pins::read(&arena, folder), Some(p));
    assert_eq!(pixel(&arena, page, 4, 64, 60), [0; 4]);
    assert!(result_for(&arena, a, 1).is_none());
}

#[test]
fn invalid_or_stale_analyses_cannot_paint() {
    let (mut arena, page, folder, [a, _, _]) = scene();
    let mut p = marks(a);
    assert!(Review::new(&arena, page, folder, 6..=7, false, p.clone()).is_err());
    assert!(Review::new(&arena, page, folder, 0..=10, false, p.clone()).is_err());
    let mut review = Review::new(&arena, page, folder, 0..=9, false, p.clone()).unwrap();
    p.gap = 4;
    assert!(review.restart(p).is_err());
    assert!(candidates(&arena, a, 4).is_none());
    let regions = candidates(&arena, a, 0).unwrap();
    assert_eq!(regions.len(), 3);
    assert_eq!(regions[0].bounds, [13, 8, 99, 30]);
    assert_eq!(regions[0].area, 86 * 22);
    assert!(!review.step(&arena).unwrap());
    doc::set(a, picture::X, 2_i64).apply(&mut arena).unwrap();
    assert!(review.step(&arena).is_err());
    assert!(review.edit(&arena, true).is_err());
}

#[test]
fn memory_rejection_aborts_the_whole_pass_and_a_retry_starts_clean() {
    let (mut arena, page, folder, [a, _, _]) = scene();
    let mut review = Review::new(&arena, page, folder, 0..=9, false, marks(a)).unwrap();
    assert!(!review.step(&arena).unwrap());
    assert!(review.regions() > 0);
    review.budget = 1;
    assert!(review.step(&arena).is_err());
    assert_eq!(review.failure(), Some(&ReviewError::Masks(2)));
    assert_eq!(review.regions(), 0);
    assert!(review.drawings().iter().all(|d| d.hits.is_empty()));
    assert!(review.step(&arena).is_err());
    assert!(!review.ready());
    assert!(review.edit(&arena, false).is_err());
    let save = review.edit(&arena, true).unwrap();
    review.restart(marks(a)).unwrap();
    advance(&mut review, &arena);
    assert_eq!(review.regions(), 6);
    let mut history = UndoStack::new();
    history.apply(&mut arena, save).unwrap();
    assert_eq!(Pins::read(&arena, folder), Some(marks(a)));
    assert!(result_for(&arena, a, 1).is_none());
    assert!(review.edit(&arena, false).is_err());
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(Pins::read(&arena, folder), Some(Pins::default()));
}

#[test]
fn saving_a_draft_checks_sources_and_locks_before_any_tracking() {
    let (mut arena, page, folder, [a, b, _]) = scene();
    let mut draft = marks(a);
    // An earlier correction stays valid when a later drawing is reviewed.
    draft.pins[0].place(Mark {
        ink: b,
        at: [28., 19.],
    });
    let review = Review::new(&arena, page, folder, 2..=3, false, draft.clone()).unwrap();
    assert_eq!(review.processed(), 0);
    assert!(review.edit(&arena, false).is_err());
    assert!(review.edit(&arena, true).is_ok());
    let mut bad = draft.clone();
    bad.pins[0].marks[0].at[0] = 128.;
    assert!(save_marks(&arena, page, folder, &bad).is_err());
    doc::set(a, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(review.edit(&arena, true).is_err());
    assert!(save_marks(&arena, page, folder, &draft).is_err());
    let mut timeline = anim::timeline(&arena, page).unwrap().clone();
    timeline.tracks[0].locked = true;
    anim::set(page, timeline, "Lock").apply(&mut arena).unwrap();
    assert!(save_marks(&arena, page, folder, &marks(b)).is_err());
    assert_eq!(Pins::read(&arena, folder), Some(Pins::default()));
}

#[test]
fn a_lock_on_another_take_protects_shared_folder_marks() {
    let (mut arena, page, folder, [a, _, _]) = scene();
    let open = anim::timeline(&arena, page).unwrap().clone();
    let mut locked = open.clone();
    locked.tracks[0].locked = true;
    anim::set(page, locked, "Lock first take")
        .apply(&mut arena)
        .unwrap();
    anim::setup::create_timeline(
        &arena,
        page,
        12,
        10,
        &anim::setup::Settings::named("Second take"),
    )
    .apply(&mut arena)
    .unwrap();
    anim::set(page, open, "Share folder")
        .apply(&mut arena)
        .unwrap();
    assert!(!editable(&arena, page, folder));
    assert!(save_marks(&arena, page, folder, &marks(a)).is_err());
    assert_eq!(Pins::read(&arena, folder), Some(Pins::default()));
}

#[test]
fn narrowing_or_retiming_preserves_dormant_pins_but_cannot_move_them() {
    let (mut arena, page, folder, [a, _, _]) = scene();
    let mut draft = marks(a);
    save_marks(&arena, page, folder, &draft)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let seq = anim::assign(
        anim::timeline(&arena, page).unwrap(),
        0,
        0,
        None,
        folder,
        10,
    );
    let seq = anim::assign(&seq, 0, 8, None, folder, 10);
    anim::set(page, seq, "Unexpose").apply(&mut arena).unwrap();
    draft.gap = 1;
    save_marks(&arena, page, folder, &draft)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut moved = draft.clone();
    moved.pins[0].marks[0].at[0] += 1.;
    assert!(save_marks(&arena, page, folder, &moved).is_err());
    assert_eq!(Pins::read(&arena, folder), Some(draft));
    assert!(result_for(&arena, a, 1).is_none());
}

#[test]
fn recoloring_an_existing_mark_preserves_tracking_and_never_reuses_moved_marks() {
    let (arena, page, folder, [first, _, _]) = scene();
    let mut p = marks(first);
    let mut r = Review::new(&arena, page, folder, 0..=9, false, p.clone()).unwrap();
    assert!(!r.step(&arena).unwrap());
    p.pins[0].color = IRIS;
    r.restart(p.clone()).unwrap();
    assert_eq!(r.processed(), 1);
    while !r.step(&arena).unwrap() {}
    let count = r.regions();
    p.pins[1].color = HAIR;
    r.restart(p.clone()).unwrap();
    assert!(r.ready());
    assert_eq!(r.regions(), count);
    p.pins[1].marks[0].at = [55., 61.];
    r.restart(p).unwrap();
    assert!(!r.ready());
    assert_eq!(r.processed(), 0);
}
