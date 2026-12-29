use super::*;
use crate::anim::{cels, editing};
use sue_core::{ReversibleTransaction, UndoStack, txn::SetProperty};

const SIZE: [u32; 2] = [96, 64];

#[test]
fn turning_at_a_moving_wrist_keeps_the_reach_at_mid_motion() {
    let pivot = Guide {
        from: [10., 10.],
        to: [20., 20.],
        offset: [1., -3.],
    };
    let tip = Guide {
        from: [20., 10.],
        to: [20., 30.],
        offset: [7., 5.],
    };
    let mut r = Region {
        guides: vec![pivot, tip],
        ..Default::default()
    };
    let g = r.turn_about(0).unwrap();
    assert_eq!(g[0], pivot);
    let p = g[0].point(0.5);
    let q = g[1].point(0.5);
    assert_eq!(p, [16., 12.]);
    for i in 0..2 {
        assert!((q[i] - p[i] - 5. * 2_f32.sqrt()).abs() < 1e-4);
    }
    assert_eq!(g[1].point(0.), tip.from);
    assert_eq!(g[1].point(1.), tip.to);
    assert_eq!(r.guides[1], tip);
    r.guides = g.clone();
    assert_eq!(r.turn_about(0).unwrap(), g);
    assert!(r.turn_about(2).is_none());
    // A half-turn moves the tip around the wrist instead of through it.
    r.guides[1].to = [10., 20.];
    let q = r.turn_about(0).unwrap()[1].point(0.5);
    assert!((q[0] - p[0]).abs() < 1e-4);
    assert!((q[1] - p[1] - 10.).abs() < 1e-4);
    r.guides[1].to = pivot.to;
    assert!(r.turn_about(0).is_none());
}

const RED: [u8; 4] = [195, 19, 32, 255];
const BLUE: [u8; 4] = [18, 56, 212, 255];

fn ink(rectangles: &[([u32; 4], [u8; 4])]) -> Vec<u8> {
    let mut bytes = vec![0; (SIZE[0] * SIZE[1] * 4) as usize];
    for &([l, top, r, b], rgba) in rectangles {
        for y in top..b {
            for x in l..r {
                let at = ((y * SIZE[0] + x) * 4) as usize;
                bytes[at..at + 4].copy_from_slice(&rgba);
            }
        }
    }
    bytes
}

fn tile(pixels: Vec<u8>) -> RasterTile2D {
    RasterTile2D::from_bytes(SIZE[0], SIZE[1], PixelFormat::Rgba8, pixels).unwrap()
}

fn at(bytes: &[u8], x: usize, y: usize) -> [u8; 4] {
    bytes.as_chunks::<4>().0[y * SIZE[0] as usize + x]
}

fn fixture(first: Vec<u8>, last: Vec<u8>) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 12, 32)
        .apply(&mut arena)
        .unwrap();
    let mut timeline = anim::timeline(&arena, picture).unwrap().clone();
    let folder = anim::track_folder(&timeline.tracks[0]).unwrap();
    for (name, frame, pixels) in [("1", 2, first), ("2", 12, last)] {
        let (mut add, id) =
            doc::add_layer_pixels(&arena, picture, Some(folder), name.into(), tile(pixels))
                .unwrap();
        add.apply(&mut arena).unwrap();
        timeline = anim::assign(&timeline, 0, frame, Some(id), picture, 32);
    }
    timeline.tracks[0].clips_mut()[0]
        .properties
        .set("test.hold", "keep");
    anim::set(picture, timeline, "Keys")
        .apply(&mut arena)
        .unwrap();
    (arena, picture, folder)
}

fn simple() -> (Arena, EntityId, EntityId) {
    fixture(
        ink(&[([10, 20, 14, 24], RED)]),
        ink(&[([30, 20, 34, 24], RED)]),
    )
}

fn guide(from: Point, to: Point) -> Guide {
    Guide {
        from,
        to,
        ..Guide::default()
    }
}

fn mask([x, y, r, b]: [u32; 4]) -> Vec<Point> {
    [[x, y], [r, y], [r, b], [x, b]]
        .map(|p| p.map(|v| v as f32))
        .to_vec()
}

#[test]
fn scrub_reuses_a_partition_until_guides_or_artwork_change() {
    let first = ink(&[([4, 4, 24, 25], RED)]);
    let last = ink(&[([34, 4, 54, 25], RED)]);
    let (mut arena, picture, folder) = fixture(first, last);
    let mut plan = plan(&arena, picture, folder, 3).unwrap();
    plan.regions[0].first_mask = mask([2, 2, 28, 33]);
    plan.regions[0].last_mask = mask([32, 2, 58, 33]);
    let mut proof = Preview::default();
    let original = plan.preview(&arena, 0.5, SIZE, &mut proof).unwrap();
    let bound = proof.binding.clone().unwrap();
    for t in [0., 0.2, 0.8, 1., 0.5] {
        let image = plan.preview(&arena, t, [64, 40], &mut proof).unwrap();
        assert_eq!(image.rgba, plan.bitmap(&arena, t, [64, 40]).unwrap().rgba);
        assert!(std::sync::Arc::ptr_eq(
            &bound,
            proof.binding.as_ref().unwrap()
        ));
    }
    plan.regions[0].guides[0].offset = [0., 2.];
    let changed = plan.preview(&arena, 0.5, SIZE, &mut proof).unwrap();
    assert_ne!(original.rgba, changed.rgba);
    assert!(!std::sync::Arc::ptr_eq(
        &bound,
        proof.binding.as_ref().unwrap()
    ));
    let (edit, created) = plan
        .generate_reviewed(&arena, &[7], Timing::Smooth, &proof)
        .unwrap();
    UndoStack::new().apply(&mut arena, edit).unwrap();
    assert_eq!(
        doc::raster(&arena, created[0].1).unwrap().bytes().unwrap(),
        &changed.rgba
    );
    assert!(plan.preview(&arena, 0.5, SIZE, &mut proof).is_err());
    assert!(
        plan.generate_reviewed(&arena, &[8], Timing::Smooth, &proof)
            .is_err()
    );
}

#[test]
fn a_pair_carries_disconnected_ink_with_a_bend_and_splits_only_the_hold() {
    let light = [32, 40, 105, 127];
    let first = ink(&[([8, 10, 12, 13], RED), ([16, 25, 18, 28], light)]);
    let last = ink(&[([38, 24, 42, 27], RED), ([46, 39, 48, 42], light)]);
    let (mut arena, picture, folder) = fixture(first.clone(), last.clone());
    assert!(applicable(&arena, picture, folder, 5));
    let mut p = plan(&arena, picture, folder, 5).unwrap();
    assert_eq!([p.start, p.end], [2, 12]);
    assert_eq!(p.key_bounds(), [[8, 10, 18, 28], [38, 24, 48, 42]]);
    assert_eq!(p.layers(), [p.first, p.last]);
    assert_eq!(p.frame_limit(&arena), 9);
    p.regions[0].guides[0].offset = [0., -4.];
    assert_eq!(p.bitmap(&arena, 0., SIZE).unwrap().rgba, first);
    assert_eq!(p.bitmap(&arena, 1., SIZE).unwrap().rgba, last);
    assert_eq!(
        p.bitmap(&arena, 0.5, SIZE).unwrap().rgba,
        ink(&[([23, 13, 27, 16], RED), ([31, 28, 33, 31], light)])
    );
    let proof = p.bitmap(&arena, 0.5, [96, 96]).unwrap();
    assert_eq!(proof.bounds, [0., -16., 96., 80.]);
    let frames = [4, 7, 10];
    let expected = frames.map(|f| {
        p.bitmap(&arena, Timing::Smooth.frame_weight(f - 2, 10), SIZE)
            .unwrap()
            .rgba
    });
    let before = anim::timeline(&arena, picture).unwrap().clone();
    let revision = arena.revision();
    let (edit, created) = p.generate(&arena, &frames, Timing::Smooth).unwrap();
    assert_eq!(revision, arena.revision());
    let mut undo = UndoStack::new();
    undo.apply(&mut arena, edit).unwrap();
    assert_eq!(undo.depth(), 1);
    let after = anim::timeline(&arena, picture).unwrap().clone();
    let clips = after.tracks[0].clips();
    assert_eq!(clips.len(), 5);
    assert_eq!(clips[4], before.tracks[0].clips()[1]);
    let mut split = before.tracks[0].clips()[0].clone();
    split.duration = clips[0].duration;
    assert_eq!(clips[0], split);
    assert!(
        clips
            .windows(2)
            .all(|pair| pair[0].start + pair[0].duration == pair[1].start)
    );
    for (i, &(frame, id)) in created.iter().enumerate() {
        assert_eq!(frame, frames[i]);
        assert_eq!(
            doc::raster(&arena, id).unwrap().bytes().unwrap(),
            &expected[i]
        );
        let entity = arena.get_by_id(id).unwrap();
        assert_eq!(entity.name(), ["1a", "1b", "1c"][i]);
        assert_eq!(
            cels::drawing::Role::of(entity),
            Some(cels::drawing::Role::Between)
        );
    }
    assert_eq!(
        anim::cel_at(&after.tracks[0], after.rate, 9),
        Some(created[1].1)
    );
    let handle = arena.handle_of(created[1].1);
    undo.undo(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, picture), Some(&before));
    assert_eq!(anim::cels(&arena, picture, folder), [p.first, p.last]);
    assert_eq!(
        doc::raster(&arena, p.first).unwrap().bytes().unwrap(),
        &first
    );
    assert_eq!(doc::raster(&arena, p.last).unwrap().bytes().unwrap(), &last);
    assert!(created.iter().all(|&(_, id)| arena.handle_of(id).is_none()));
    undo.redo(&mut arena).unwrap();
    assert_eq!(arena.handle_of(created[1].1), handle);
    assert_eq!(anim::timeline(&arena, picture), Some(&after));
}

#[test]
fn half_pixel_translation_keeps_color_and_coverage_at_a_canvas_edge() {
    let color = [219, 31, 12, 128];
    let (arena, picture, folder) =
        fixture(ink(&[([0, 3, 1, 4], color)]), ink(&[([1, 3, 2, 4], color)]));
    let p = plan(&arena, picture, folder, 2).unwrap();
    let proof = p.bitmap(&arena, 0.5, SIZE).unwrap();
    assert_eq!(proof.rgba, ink(&[([0, 3, 2, 4], [219, 31, 12, 64])]));
}

#[test]
fn the_front_finger_owns_an_overlap_and_the_unselected_backdrop_holds() {
    let left = [10, 20, 14, 32];
    let right = [50, 20, 54, 32];
    let still = [80, 4, 90, 12];
    let (arena, picture, folder) = fixture(
        ink(&[(left, RED), (right, BLUE), (still, RED)]),
        ink(&[(right, RED), (left, BLUE), (still, BLUE)]),
    );
    let mut p = plan(&arena, picture, folder, 3).unwrap();
    p.regions = vec![
        Region {
            guides: vec![guide([12., 26.], [52., 26.])],
            first_mask: mask(left),
            last_mask: mask(right),
            ..Region::default()
        },
        Region {
            guides: vec![guide([52., 26.], [12., 26.])],
            first_mask: mask(right),
            last_mask: mask(left),
            ..Region::default()
        },
    ];
    let mid = [30, 20, 34, 32];
    assert_eq!(
        p.bitmap(&arena, 0.5, SIZE).unwrap().rgba,
        ink(&[(mid, BLUE), (still, RED)])
    );
    p.regions.reverse();
    assert_eq!(
        p.bitmap(&arena, 0.5, SIZE).unwrap().rgba,
        ink(&[(mid, RED), (still, RED)])
    );
}

#[test]
fn unpaired_details_switch_on_the_exact_eased_frame_without_leaving_a_ghost() {
    let a = [8, 8, 12, 11];
    let b = [40, 8, 44, 11];
    let (mut arena, picture, folder) = fixture(
        ink(&[(a, BLUE), ([10, 40, 16, 44], RED)]),
        ink(&[(b, BLUE), ([20, 40, 26, 44], RED)]),
    );
    let mut p = plan(&arena, picture, folder, 5).unwrap();
    p.regions[0].guides = vec![guide([13., 42.], [23., 42.])];
    p.regions.push(Region {
        first_mask: mask(a),
        last_mask: mask(b),
        switch_at: 0.36,
        ..Region::default()
    });
    let early = p.bitmap(&arena, 0.36_f32.next_down(), SIZE).unwrap();
    assert_eq!(at(&early.rgba, 8, 8), BLUE);
    assert_eq!(at(&early.rgba, 40, 8), [0; 4]);
    let proof = p
        .bitmap(&arena, Timing::EaseOut.frame_weight(2, 10), SIZE)
        .unwrap();
    assert_eq!(at(&proof.rgba, 8, 8), [0; 4]);
    assert_eq!(at(&proof.rgba, 40, 8), BLUE);
    assert_eq!(at(&proof.rgba, 15, 42), RED);
    let (mut edit, created) = p.generate(&arena, &[4], Timing::EaseOut).unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(
        doc::raster(&arena, created[0].1).unwrap().bytes().unwrap(),
        &proof.rgba
    );
}

#[test]
fn foreshortened_fingers_match_a_separately_drawn_breakdown() {
    let first = ink(&[
        ([8, 32, 48, 56], RED),
        ([8, 12, 16, 32], RED),
        ([24, 8, 32, 32], RED),
        ([40, 16, 48, 32], RED),
    ]);
    let last = ink(&[
        ([44, 32, 64, 56], RED),
        ([44, 12, 48, 32], RED),
        ([52, 8, 56, 32], RED),
        ([60, 16, 64, 32], RED),
    ]);
    let reference = ink(&[
        ([26, 32, 56, 56], RED),
        ([26, 12, 32, 32], RED),
        ([38, 8, 44, 32], RED),
        ([50, 16, 56, 32], RED),
    ]);
    let (arena, picture, folder) = fixture(first, last);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    p.regions[0].guides = vec![
        guide([8., 12.], [44., 12.]),
        guide([48., 16.], [64., 16.]),
        guide([8., 56.], [44., 56.]),
    ];
    let proof = p.bitmap(&arena, 0.5, SIZE).unwrap();
    for (actual, expected) in proof
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0)
    {
        assert_eq!(actual[3] >= 128, expected[3] >= 128);
        if actual[3] > 0 {
            assert_eq!(actual[..3], RED[..3]);
        }
    }
}

#[test]
fn local_bends_move_a_landmark_while_the_surrounding_guides_stay_put() {
    let source = ink(&[([4, 4, 48, 48], RED), ([23, 23, 26, 26], BLUE)]);
    let (arena, picture, folder) = fixture(source.clone(), source);
    let mut p = plan(&arena, picture, folder, 5).unwrap();
    p.regions[0].guides = [[6., 6.], [46., 6.], [46., 46.], [6., 46.], [24.5, 24.5]]
        .map(|p| guide(p, p))
        .to_vec();
    p.regions[0].guides[4].offset = [0., 2.];
    let mid = p.bitmap(&arena, 0.5, SIZE).unwrap();
    assert_eq!(at(&mid.rgba, 24, 26), BLUE);
    assert_eq!(at(&mid.rgba, 6, 6), RED);
    assert_eq!(at(&mid.rgba, 24, 23), RED);
}

#[test]
fn a_static_mask_stays_editable_and_never_leaks_hidden_color_or_squares_coverage() {
    let hidden = [5, 20, 6, 24];
    let (mut arena, picture, folder) = fixture(
        ink(&[(hidden, BLUE), ([10, 20, 14, 24], RED)]),
        ink(&[(hidden, BLUE), ([30, 20, 34, 24], RED)]),
    );
    let keys = plan(&arena, picture, folder, 3).unwrap().layers();
    let masks = keys.map(|id| {
        let (mut edit, mask) =
            doc::new_mask(&arena, id, |x, _| if x < 8 { 0. } else { 0.5 }).unwrap();
        edit.apply(&mut arena).unwrap();
        mask
    });
    let p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!(p.key_bounds(), [[10, 20, 14, 24], [30, 20, 34, 24]]);
    let proof = p.bitmap(&arena, 0.5, SIZE).unwrap();
    assert_eq!(at(&proof.rgba, 20, 20), [195, 19, 32, 128]);
    assert_eq!(at(&proof.rgba, 5, 20), [0; 4]);
    assert_eq!(at(&proof.rgba, 15, 20), [0; 4]);
    let (edit, created) = p.generate(&arena, &[7], Timing::Linear).unwrap();
    let mut undo = UndoStack::new();
    undo.apply(&mut arena, edit).unwrap();
    let id = created[0].1;
    let bytes = doc::raster(&arena, id).unwrap().bytes().unwrap();
    assert_eq!(at(bytes, 20, 20), RED);
    assert_eq!(at(bytes, 5, 20), BLUE);
    let copy = doc::mask_of(&arena, id).unwrap();
    assert!(!masks.contains(&copy));
    assert_eq!(doc::raster(&arena, copy), doc::raster(&arena, masks[0]));
    undo.undo(&mut arena).unwrap();
    assert!(arena.handle_of(copy).is_none());
    SetProperty::new(keys[1], doc::MASK_ON, false)
        .apply(&mut arena)
        .unwrap();
    assert!(plan(&arena, picture, folder, 3).is_err());
}

#[test]
fn a_pair_of_cel_folders_keeps_the_static_foreground_as_a_separate_layer() {
    let (mut arena, picture, folder) = simple();
    let layers = plan(&arena, picture, folder, 5).unwrap().layers();
    let foreground = ink(&[([22, 20, 24, 24], BLUE)]);
    let mut overlays = Vec::new();
    let roots = layers.map(|id| {
        let (wrap, wrapper) = doc::new_folder(&arena, picture, Some(id), true);
        let keep = cels::wrap_cel(&arena, picture, id, wrapper).unwrap();
        wrap.then(keep).apply(&mut arena).unwrap();
        let (mut add, static_layer) = doc::add_layer_pixels(
            &arena,
            picture,
            Some(wrapper),
            "Foreground".into(),
            tile(foreground.clone()),
        )
        .unwrap();
        add.apply(&mut arena).unwrap();
        overlays.push(static_layer);
        wrapper
    });
    assert!(applicable(&arena, picture, folder, 2));
    let p = plan(&arena, picture, folder, 5).unwrap();
    assert_eq!(p.layers(), layers);
    assert_eq!([p.first, p.last], roots);
    let proof = p.bitmap(&arena, 0.5, SIZE).unwrap();
    assert_eq!(at(&proof.rgba, 20, 20), RED);
    assert_eq!(at(&proof.rgba, 22, 20), BLUE);
    let (edit, created) = p.generate(&arena, &[4, 7], Timing::Linear).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(
        anim::cels(&arena, picture, folder),
        [roots[0], created[0].1, created[1].1, roots[1]]
    );
    let new = created[1].1;
    let stack = doc::members(&arena, picture, new);
    assert_eq!(stack.len(), 2);
    assert!(!overlays.contains(&stack[1]));
    assert_eq!(arena.get_by_id(stack[1]).unwrap().name(), "Foreground");
    assert!(
        doc::raster(&arena, stack[1])
            .unwrap()
            .shares_pixels_with(doc::raster(&arena, overlays[0]).unwrap())
    );
    assert_eq!(
        at(
            doc::raster(&arena, stack[0]).unwrap().bytes().unwrap(),
            22,
            20
        ),
        RED
    );
    history.undo(&mut arena).unwrap();
    assert!(stack.iter().all(|&id| arena.handle_of(id).is_none()));
    assert_eq!(anim::cels(&arena, picture, folder), roots);
    SetProperty::new(overlays[1], picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(plan(&arena, picture, folder, 2).is_err());
}

#[test]
fn a_planned_key_a_blank_or_a_lock_protects_the_hold_and_pending_batch() {
    let (mut arena, picture, folder) = simple();
    let p = plan(&arena, picture, folder, 5).unwrap();
    let (mut edit, created) = p.generate(&arena, &[6], Timing::Linear).unwrap();
    let mut sequence = anim::assign(
        anim::timeline(&arena, picture).unwrap(),
        0,
        6,
        None,
        picture,
        32,
    );
    let mut blank = anim::set(picture, sequence.clone(), "Blank");
    blank.apply(&mut arena).unwrap();
    assert!(plan(&arena, picture, folder, 2).is_err());
    assert!(plan(&arena, picture, folder, 6).is_err());
    blank.revert(&mut arena).unwrap();
    sequence.tracks[0].clips_mut()[1]
        .properties
        .set(editing::WANTED_CEL, "3");
    let mut planned = anim::set(picture, sequence, "Planned");
    planned.apply(&mut arena).unwrap();
    let revision = arena.revision();
    assert!(plan(&arena, picture, folder, 2).is_err());
    assert!(p.generate(&arena, &[5], Timing::Linear).is_err());
    assert!(edit.apply(&mut arena).is_err());
    assert_eq!(revision, arena.revision());
    assert!(arena.handle_of(created[0].1).is_none());
    planned.revert(&mut arena).unwrap();
    let mut lock = SetProperty::new(folder, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(plan(&arena, picture, folder, 3).is_err());
    lock.revert(&mut arena).unwrap();
    SetProperty::new(p.last, picture::X, 1_i64)
        .apply(&mut arena)
        .unwrap();
    assert!(plan(&arena, picture, folder, 3).is_err());
}

#[test]
fn incomplete_masks_still_show_the_keys_and_invalid_corrections_never_commit() {
    let (arena, picture, folder) = simple();
    let p = plan(&arena, picture, folder, 2).unwrap();
    let revision = arena.revision();
    let reject = |q: &Plan| {
        assert!(q.validate(&arena).is_err());
        assert!(q.bitmap(&arena, 0.5, SIZE).is_err());
        assert!(q.generate(&arena, &[4], Timing::Linear).is_err());
        assert_eq!(arena.revision(), revision);
    };
    let mut q = p.clone();
    q.regions[0].first_mask = vec![[0., 0.], [12., 24.]];
    reject(&q);
    for t in [0., 1.] {
        assert_eq!(
            q.bitmap(&arena, t, SIZE).unwrap().rgba,
            p.bitmap(&arena, t, SIZE).unwrap().rgba
        );
    }
    q.regions[0].first_mask = vec![[0., 0.], [45., 40.], [0., 40.], [45., 0.]];
    q.regions[0].last_mask = mask([20, 10, 40, 30]);
    reject(&q);
    q.regions[0].first_mask = mask([0, 0, 5, 5]);
    reject(&q);
    q = p.clone();
    q.regions[0].guides.clear();
    reject(&q);
    q.regions[0].guides = vec![guide([10., 20.], [30., 20.]), guide([10., 20.], [34., 20.])];
    reject(&q);
    q.regions[0].guides = vec![guide([10., 20.], [34., 20.]), guide([14., 20.], [30., 20.])];
    reject(&q);
    q = p.clone();
    q.regions[0].guides[0].offset = [f32::NAN, 0.];
    reject(&q);
    q = p.clone();
    q.regions[0].switch_at = 1.1;
    reject(&q);
    q = p.clone();
    q.size = [1, 1];
    reject(&q);
    for frames in [&[][..], &[2], &[12], &[4, 4], &[5, 3]] {
        assert!(p.generate(&arena, frames, Timing::Smooth).is_err());
    }
    assert!(p.bitmap(&arena, 0.5, [0, 1]).is_err());
    assert!(p.bitmap(&arena, f32::NAN, SIZE).is_err());
    assert_eq!(capacity([doc::MAX_SIDE; 2]), 0);
    assert_eq!(capacity(SIZE), MAX_FRAMES);
    assert!(capacity([1920, 1080]) < MAX_FRAMES);
}

#[test]
fn a_reduced_proof_preserves_thin_ink_and_generation_keeps_transparent_rgb() {
    let clear = [73, 29, 201, 0];
    let first = ink(&[([0, 0, 1, 64], RED), ([35, 2, 36, 3], clear)]);
    let last = ink(&[([16, 0, 17, 64], RED)]);
    let (mut arena, picture, folder) = fixture(first, last);
    let p = plan(&arena, picture, folder, 2).unwrap();
    let small = p.bitmap(&arena, 0.5, [12, 8]).unwrap();
    assert_eq!(small.rgba.as_chunks::<4>().0[1], [195, 19, 32, 32]);
    let (mut edit, created) = p.generate(&arena, &[7], Timing::Linear).unwrap();
    edit.apply(&mut arena).unwrap();
    let layer = doc::raster(&arena, created[0].1).unwrap().bytes().unwrap();
    assert_eq!(at(layer, 35, 2), clear);
    assert_eq!(at(layer, 8, 2), RED);
}

#[test]
fn a_thin_receding_contour_keeps_its_projected_coverage_between_pixel_centers() {
    let first = ink(&[([8, 12, 9, 36], RED)]);
    let last = ink(&[([40, 12, 41, 36], RED)]);
    let (arena, picture, folder) = fixture(first, last);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    p.regions[0].switch_at = 1.;
    p.regions[0].guides = vec![
        guide([0., 0.], [40., 0.]),
        guide([64., 0.], [44., 0.]),
        guide([0., 48.], [40., 48.]),
    ];
    // At 80 percent, x maps to 32 + x / 4. No pixel center lands
    // inside the projected line from x=34 to x=34.25.
    let proof = p.bitmap(&arena, 0.8, SIZE).unwrap();
    assert_eq!(proof.rgba, ink(&[([34, 12, 35, 36], [195, 19, 32, 64])]));
}

#[test]
fn an_enclosing_mask_protects_hidden_ink_without_becoming_a_second_cel_mask() {
    let hidden = [5, 20, 6, 24];
    let (mut arena, picture, folder) = fixture(
        ink(&[(hidden, BLUE), ([10, 20, 14, 24], RED)]),
        ink(&[(hidden, BLUE), ([30, 20, 34, 24], RED)]),
    );
    let (mut add, mask) =
        doc::new_mask(&arena, folder, |x, _| if x < 8 { 0. } else { 0.5 }).unwrap();
    add.apply(&mut arena).unwrap();
    let p = plan(&arena, picture, folder, 3).unwrap();
    assert_eq!(p.key_bounds(), [[10, 20, 14, 24], [30, 20, 34, 24]]);
    let proof = p.bitmap(&arena, 0.5, SIZE).unwrap();
    assert_eq!(at(&proof.rgba, 5, 20), [0; 4]);
    assert_eq!(at(&proof.rgba, 15, 20), [0; 4]);
    assert_eq!(at(&proof.rgba, 20, 20), [195, 19, 32, 128]);
    let (mut edit, created) = p.generate(&arena, &[7], Timing::Linear).unwrap();
    edit.apply(&mut arena).unwrap();
    let id = created[0].1;
    assert_eq!(doc::mask_of(&arena, folder), Some(mask));
    assert_eq!(doc::mask_of(&arena, id), None);
    let raw = doc::raster(&arena, id).unwrap().bytes().unwrap();
    assert_eq!(at(raw, 5, 20), BLUE);
    assert_eq!(at(raw, 20, 20), RED);
    SetProperty::new(mask, picture::X, 1_i64)
        .apply(&mut arena)
        .unwrap();
    assert!(plan(&arena, picture, folder, 3).is_err());
}

#[test]
fn explicit_guides_can_own_the_entire_drawing_above_a_suggested_pair() {
    let (arena, picture, folder) = simple();
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    let mut pair = guide([12., 22.], [32., 22.]);
    pair.offset = [0., 5.];
    p.regions.push(Region {
        guides: vec![pair],
        first_mask: mask([10, 20, 14, 24]),
        last_mask: mask([30, 20, 34, 24]),
        ..Region::default()
    });
    let proof = p.bitmap(&arena, 0.5, SIZE).unwrap();
    assert_eq!(proof.rgba, ink(&[([20, 25, 24, 29], RED)]));
    p.regions[1].guides.clear();
    assert!(p.generate(&arena, &[7], Timing::Linear).is_err());
}

#[test]
fn a_straight_row_of_landmarks_can_bend_on_either_key() {
    let marks = |y: u32| {
        ink(&[
            ([9, 19, 12, 22], RED),
            ([29, y - 1, 32, y + 2], BLUE),
            ([49, 19, 52, 22], RED),
        ])
    };
    for [a, b] in [[20, 24], [24, 20]] {
        let (arena, picture, folder) = fixture(marks(a), marks(b));
        let mut p = plan(&arena, picture, folder, 3).unwrap();
        p.regions[0].guides = vec![
            guide([10.5, 20.5], [10.5, 20.5]),
            guide([30.5, a as f32 + 0.5], [30.5, b as f32 + 0.5]),
            guide([50.5, 20.5], [50.5, 20.5]),
        ];
        p.validate(&arena).unwrap();
        let mid = p.bitmap(&arena, 0.5, SIZE).unwrap();
        assert_eq!(at(&mid.rgba, 10, 20), RED);
        assert_eq!(at(&mid.rgba, 30, 22), BLUE);
        assert_eq!(at(&mid.rgba, 50, 20), RED);
    }
}

// Four independently moving details require a mesh. Their alternating
// vertical offsets have zero affine component. The unpinned fine line
// between them must still follow the common transform.
fn bent_hair(x: u32, place: impl Fn(f32, f32) -> Point) -> Vec<u8> {
    let key = ink(&[
        ([x, 20, x + 1, 40], RED),
        ([4, 8, 7, 11], BLUE),
        ([48, 8, 51, 11], BLUE),
        ([4, 48, 7, 51], BLUE),
        ([48, 48, 51, 51], BLUE),
    ]);
    let (mut arena, picture, folder) = fixture(key.clone(), key);
    let mut p = plan(&arena, picture, folder, 3).unwrap();
    p.regions[0].guides = [
        [5.5, 9.5, 1.],
        [49.5, 9.5, -1.],
        [5.5, 49.5, -1.],
        [49.5, 49.5, 1.],
    ]
    .map(|[x, y, dy]| {
        let [u, v] = place(x, y);
        Guide {
            from: [x, y],
            to: [x, y],
            offset: [u - x, v - y + dy],
        }
    })
    .to_vec();
    assert!(motion::local(&p.regions[0].guides, 0).unwrap());
    let proof = p.bitmap(&arena, 0.5, SIZE).unwrap();
    let (mut edit, created) = p.generate(&arena, &[7], Timing::Linear).unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(
        doc::raster(&arena, created[0].1).unwrap().bytes().unwrap(),
        &proof.rgba
    );
    proof.rgba
}

#[test]
fn local_pins_keep_fractional_coverage_when_an_edge_moves_inward() {
    for (edge, near, shift) in [(0, 1, 0.75), (95, 94, -0.75)] {
        let bytes = bent_hair(edge, |x, y| [x + shift, y]);
        assert_eq!(at(&bytes, edge as usize, 25), [195, 19, 32, 64]);
        assert_eq!(at(&bytes, near, 25), [195, 19, 32, 191]);
    }
}

#[test]
fn local_pins_keep_a_one_pixel_stroke_under_contraction_and_a_quarter_turn() {
    let straight = bent_hair(8, |x, y| [32. + x / 4., y]);
    let rotated = bent_hair(8, |x, y| [68. - y, 10. + x / 4.]);
    for y in 20..40 {
        assert_eq!(at(&straight, 34, y), [195, 19, 32, 64]);
        assert_eq!(at(&rotated, 67 - y, 12), [195, 19, 32, 64]);
    }
}

#[test]
fn a_through_mask_is_inherited_per_layer_until_an_isolated_folder() {
    let (mut arena, picture, folder) = simple();
    let layers = plan(&arena, picture, folder, 5).unwrap().layers();
    let roots = layers.map(|id| {
        let (wrap, wrapper) = doc::new_folder(&arena, picture, Some(id), true);
        let keep = cels::wrap_cel(&arena, picture, id, wrapper).unwrap();
        wrap.then(keep).apply(&mut arena).unwrap();
        let (mut add, _) = doc::add_layer_pixels(
            &arena,
            picture,
            Some(wrapper),
            "Foreground".into(),
            tile(ink(&[([22, 20, 24, 24], BLUE)])),
        )
        .unwrap();
        add.apply(&mut arena).unwrap();
        let (mut edit, _) = doc::new_mask(&arena, wrapper, |_, _| 0.5).unwrap();
        edit.apply(&mut arena).unwrap();
        wrapper
    });
    let proof = |arena: &Arena| {
        plan(arena, picture, folder, 5)
            .unwrap()
            .bitmap(arena, 0.5, SIZE)
            .unwrap()
            .rgba
    };
    let through = proof(&arena);
    assert_eq!(at(&through, 20, 20), [195, 19, 32, 128]);
    assert_eq!(at(&through, 22, 20), [77, 44, 152, 192]);
    SetProperty::new(roots[0], picture::BLEND, "normal")
        .apply(&mut arena)
        .unwrap();
    assert!(plan(&arena, picture, folder, 5).is_err());
    SetProperty::new(roots[1], picture::BLEND, "normal")
        .apply(&mut arena)
        .unwrap();
    let isolated = proof(&arena);
    assert_eq!(at(&isolated, 22, 20), [18, 56, 212, 128]);
}

#[test]
fn touching_masks_sharing_a_translation_leave_no_half_pixel_cut() {
    let (arena, picture, folder) = fixture(
        ink(&[([10, 20, 14, 25], RED)]),
        ink(&[([11, 20, 15, 25], RED)]),
    );
    let mut p = plan(&arena, picture, folder, 3).unwrap();
    let whole = p.bitmap(&arena, 0.5, SIZE).unwrap().rgba;
    p.regions = [10, 12]
        .map(|x| Region {
            first_mask: mask([x, 20, x + 2, 25]),
            last_mask: mask([x + 1, 20, x + 3, 25]),
            guides: vec![guide([x as f32 + 1., 22.], [x as f32 + 2., 22.])],
            ..Region::default()
        })
        .to_vec();
    let split = p.bitmap(&arena, 0.5, SIZE).unwrap().rgba;
    assert_eq!(at(&split, 12, 22), RED);
    assert_eq!(split, whole);
}
