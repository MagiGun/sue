use super::*;

mod unequal;
mod unpair;
use crate::brush::Tip;
use crate::vector::{CORNER, figure_engine_line, figure_line};
use sue_brush::input::Device;
use sue_core::UndoStack;
use sue_core::txn::SetProperty;
use sue_model::brush::param;

fn stroke(points: &[[f32; 2]]) -> Line {
    figure_line(
        points,
        Tip {
            size: 3.,
            ..Tip::default()
        },
        [[0.; 3], [1.; 3]],
        false,
    )
}

fn fixture(a: &[Line], b: &[Line]) -> (Arena, EntityId, EntityId) {
    on_canvas(a, b, [96, 64])
}

fn on_canvas(a: &[Line], b: &[Line], size: [u32; 2]) -> (Arena, EntityId, EntityId) {
    with_end(a, b, size, 10)
}

fn with_end(
    a: &[Line],
    b: &[Line],
    [width, height]: [u32; 2],
    end: u32,
) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width,
        height,
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 13, 128)
        .apply(&mut arena)
        .unwrap();
    let row = &anim::timeline(&arena, picture).unwrap().tracks[0];
    let folder = anim::track_folder(row).unwrap();
    let mut seq = anim::timeline(&arena, picture).unwrap().clone();
    for (name, lines, frame) in [("1", a, 2), ("2", b, end)] {
        let (mut spawn, id) =
            doc::add_vector_lines(&arena, picture, Some(folder), name.into(), lines).unwrap();
        spawn.apply(&mut arena).unwrap();
        seq = anim::assign(&seq, 0, frame, Some(id), picture, 128);
    }
    seq.tracks[0].clips_mut()[0]
        .properties
        .set("test.note", "kept");
    anim::set(picture, seq, "Keys").apply(&mut arena).unwrap();
    (arena, picture, folder)
}

fn simple() -> (Arena, EntityId, EntityId) {
    fixture(
        &[stroke(&[[10., 10.], [30., 10.]])],
        &[stroke(&[[50., 30.], [30., 30.]])],
    )
}

fn near(p: [f32; 2], q: [f32; 2]) -> bool {
    (p[0] - q[0]).hypot(p[1] - q[1]) < 0.001
}

#[test]
fn sparse_spacing_keeps_the_original_keys_and_undo_restores_ids_and_pixels() {
    let (mut arena, picture, folder) = simple();
    let p = plan(&arena, picture, folder, 5).unwrap();
    assert_eq!([p.start, p.end], [2, 10]);
    assert_eq!(p.frame_limit(&arena), 7);
    let originals = [p.first, p.last].map(|id| vector::layer_lines(&arena, id));
    let before = anim::timeline(&arena, picture).unwrap().clone();
    let revision = arena.revision();
    let (edit, drawings) = p.generate(&arena, &[4, 6, 9], Timing::EaseIn).unwrap();
    assert_eq!(arena.revision(), revision);
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(history.depth(), 1);
    let after = anim::timeline(&arena, picture).unwrap().clone();
    let clips = after.tracks[0].clips();
    assert_eq!(clips.len(), 5);
    assert_eq!(clips[4], before.tracks[0].clips()[1]);
    let mut split = before.tracks[0].clips()[0].clone();
    split.duration = clips[0].duration;
    assert_eq!(clips[0], split);
    for window in clips.windows(2) {
        assert_eq!(window[0].start + window[0].duration, window[1].start);
    }
    let stack = anim::cels(&arena, picture, folder);
    assert_eq!(
        stack,
        [p.first, drawings[0].1, drawings[1].1, drawings[2].1, p.last]
    );
    for (&(frame, id), name) in drawings.iter().zip(["1a", "1b", "1c"]) {
        let entity = arena.get_by_id(id).unwrap();
        assert_eq!(entity.name(), name);
        assert_eq!(
            cels::drawing::Role::of(entity),
            Some(cels::drawing::Role::Between)
        );
        assert!(vector::is_vector(&arena, id));
        assert_eq!(anim::cel_at(&after.tracks[0], after.rate, frame), Some(id));
        let lines = vector::layer_lines(&arena, id);
        let u = ((frame - 2) as f32 / 8.).powi(2);
        assert!(near(lines[0].samples[0].at, [10. + 20. * u, 10. + 20. * u]));
        assert_eq!(
            doc::raster(&arena, id),
            vector::render(&lines, 96, 64).as_ref()
        );
    }
    assert_eq!(
        anim::cel_at(&after.tracks[0], after.rate, 8),
        Some(drawings[1].1)
    );
    assert_eq!(
        [p.first, p.last].map(|id| vector::layer_lines(&arena, id)),
        originals
    );
    let handles = drawings
        .iter()
        .map(|&(_, id)| arena.handle_of(id))
        .collect::<Vec<_>>();
    history.undo(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, picture), Some(&before));
    assert_eq!(anim::cels(&arena, picture, folder), [p.first, p.last]);
    assert!(drawings.iter().all(|d| arena.handle_of(d.1).is_none()));
    history.redo(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, picture), Some(&after));
    assert_eq!(
        handles,
        drawings
            .iter()
            .map(|d| arena.handle_of(d.1))
            .collect::<Vec<_>>()
    );
}

#[test]
fn geometric_assignment_matches_reordered_strokes_and_reorients_unequal_paths() {
    let a = [
        stroke(&[[5., 5.], [25., 5.]]),
        stroke(&[[12., 15.], [12., 48.]]),
    ];
    let b = [
        stroke(&[[32., 25.], [32., 58.]]),
        stroke(&[[45., 15.], [38., 15.], [25., 15.]]),
    ];
    let (arena, picture, folder) = fixture(&a, &b);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    assert_eq!((p.pairs[0].to, p.pairs[0].reverse), (1, true));
    assert_eq!((p.pairs[1].to, p.pairs[1].reverse), (0, false));
    assert_eq!(p.point(&arena, 0, true, 0.), Some([25., 15.]));
    let lines = p.preview(&arena, 0.5).unwrap();
    assert_eq!(lines[0].samples.len(), 3);
    assert!(near(lines[0].samples[1].at, [28., 10.]));
    assert!(near(lines[1].samples[0].at, [22., 20.]));
    p.pairs[0].anchors.push(Anchor {
        from: 0.2,
        to: 0.4,
        offset: [1., 2.],
    });
    assert!(p.rematch(0, 0));
    assert_eq!((p.pairs[0].to, p.pairs[1].to), (0, 1));
    assert!(p.pairs.iter().all(|pair| pair.anchors.is_empty()));
    assert!(!p.rematch(4, 0));
    p.pairs[0].reverse = true;
    assert_eq!(p.point(&arena, 0, true, 0.), Some([32., 58.]));
    p.pairs[1].to = 0;
    assert!(p.preview(&arena, 0.5).is_err());
}

#[test]
fn two_features_bend_the_motion_without_moving_the_original_drawings() {
    let (arena, picture, folder) = simple();
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    p.pairs[0].anchors = vec![
        Anchor {
            from: 0.75,
            to: 0.8,
            offset: [3., -4.],
        },
        Anchor {
            from: 0.25,
            to: 0.4,
            offset: [1., 6.],
        },
    ];
    let middle = p.preview(&arena, 0.5).unwrap();
    let path = &middle[0];
    for point in [[27.5, 26.], [38.5, 16.]] {
        let i = path.samples.iter().position(|s| near(s.at, point)).unwrap();
        assert!(path.controls().contains(&i));
    }
    assert!(path.samples.len() > 4);
    let (v, offset) = p.pairs[0].mapped(0.5);
    assert!((v - 0.6).abs() < 0.001 && near(offset, [2., 1.]));
    for (t, id) in [(0., p.first), (1., p.last)] {
        assert_eq!(
            p.preview(&arena, t).unwrap(),
            vector::layer_lines(&arena, id)
        );
    }
    let proof = p.bitmap(&arena, 0.5, [160, 80]).unwrap();
    assert_eq!(proof.rgba.len(), 160 * 80 * 4);
    assert!(proof.rgba.as_chunks::<4>().0.iter().any(|c| c[3] > 0));
    let [l, t, r, b] = proof.bounds;
    assert!(((r - l) / (b - t) - 2.).abs() < 0.001);
    assert_eq!(
        proof.bounds,
        p.bitmap(&arena, 0., [160, 80]).unwrap().bounds
    );
    assert!(p.bitmap(&arena, 0.5, [2049, 1]).is_err());
    assert!(p.bitmap(&arena, 0.5, [16, 0]).is_err());
    assert_eq!(
        Timing::ALL.map(|ease| ease.weight(0.25)),
        [0.25, 0.0625, 0.4375, 0.15625]
    );
}

#[test]
fn displaced_dot_leaves_the_frame_but_keeps_its_editable_path() {
    let dot = [stroke(&[[32., 32.]])];
    let (mut arena, picture, folder) = on_canvas(&dot, &dot, [64, 64]);
    let mut p = plan(&arena, picture, folder, 2).unwrap();
    let start = p.bitmap(&arena, 0., [320, 64]).unwrap();
    assert!(start.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
    p.pairs[0].anchors.push(Anchor {
        from: 0.5,
        to: 0.5,
        offset: [100., 0.],
    });
    assert!(p.bounds(&arena).unwrap()[2] >= 132.);
    assert_eq!(
        p.preview(&arena, 0.5).unwrap()[0].samples[0].at,
        [132., 32.]
    );
    let end = p.bitmap(&arena, 1., [320, 64]).unwrap();
    assert_eq!(end.bounds, start.bounds);
    assert_eq!(end.rgba, start.rgba);
    // The dot would be inside the proof's right bar if it were not clipped.
    for size in [[64, 64], [320, 64], [160, 32], [641, 128]] {
        let proof = p.bitmap(&arena, 0.5, size).unwrap();
        assert_eq!(proof.size, size);
        assert!(proof.rgba.iter().all(|v| *v == 0));
    }
    let (mut edit, drawings) = p.generate(&arena, &[6], Timing::Linear).unwrap();
    edit.apply(&mut arena).unwrap();
    let id = drawings[0].1;
    let tile = doc::raster(&arena, id).unwrap();
    assert!(tile.bytes().unwrap().iter().all(|v| *v == 0));
    assert_eq!(
        vector::layer_lines(&arena, id)[0].samples[0].at,
        [132., 32.]
    );
}

#[test]
fn proof_crops_crossing_strokes_at_every_canvas_edge() {
    let cross = [
        stroke(&[[-20., 32.], [116., 32.]]),
        stroke(&[[48., -20.], [48., 84.]]),
    ];
    let (arena, picture, folder) = fixture(&cross, &cross);
    let p = plan(&arena, picture, folder, 2).unwrap();
    let native = p.bitmap(&arena, 0.5, [96, 64]).unwrap();
    let lines = p.preview(&arena, 0.5).unwrap();
    let expected = vector::render(&lines, 96, 64).unwrap();
    assert_eq!(native.rgba.as_slice(), expected.bytes().unwrap());
    for (size, bounds, pad) in [
        ([128, 64], [-16., 0., 112., 64.], [16, 0]),
        ([96, 96], [0., -16., 96., 80.], [0, 16]),
        ([64, 32], [-16., 0., 112., 64.], [8, 0]),
        ([192, 192], [0., -16., 96., 80.], [0, 32]),
    ] {
        let proof = p.bitmap(&arena, 0.5, size).unwrap();
        assert_eq!(proof.bounds, bounds);
        let [w, h] = size.map(|n| n as usize);
        let [x, y] = pad;
        let painted = |u: usize, v: usize| proof.rgba[(v * w + u) * 4 + 3] != 0;
        for v in 0..h {
            assert!(
                (0..w)
                    .all(|u| !painted(u, v) || (x..w - x).contains(&u) && (y..h - y).contains(&v))
            );
        }
        assert!(painted(x, h / 2) && painted(w - x - 1, h / 2));
        assert!(painted(w / 2, y) && painted(w / 2, h - y - 1));
    }
}

#[test]
fn closed_paths_choose_a_common_seam_and_keep_correct_line_corners() {
    let square = |points: &[[f32; 2]]| figure_line(points, Tip::default(), [[0.; 3]; 2], true);
    let a = square(&[[10., 10.], [30., 10.], [30., 30.], [10., 30.], [10., 10.]]);
    let b = square(&[[50., 30.], [50., 10.], [30., 10.], [30., 30.], [50., 30.]]);
    let (arena, picture, folder) = fixture(&[a], &[b]);
    let mut p = plan(&arena, picture, folder, 4).unwrap();
    assert!(p.loop_pair(0) && !p.dot_pair(0));
    assert!(p.pairs[0].reverse);
    assert_eq!(p.point(&arena, 0, true, 0.), Some([30., 10.]));
    assert_eq!(p.pairs[0].anchors.len(), 3);
    let line = &p.preview(&arena, 0.5).unwrap()[0];
    assert_eq!(line.samples.len(), 5);
    assert_eq!(line.samples[0].at, [20., 10.]);
    assert_eq!(line.samples[0].at, line.samples[4].at);
    assert!(line.marks.iter().all(|mark| mark & CORNER != 0));
    p.pairs[0].anchors.push(Anchor {
        offset: [0., 1.],
        ..Anchor::default()
    });
    assert!(p.preview(&arena, 0.5).is_err());
}

#[test]
fn recorded_ink_keeps_pressure_twist_and_taper_when_direction_changes() {
    let make = |back: bool| {
        let (points, size, start, end, color) = if back {
            ([[62., 40.], [18., 40.]], 8., 8., 6., [0., 0., 1.])
        } else {
            ([[10., 10.], [50., 10.]], 4., 2., 4., [1., 0., 0.])
        };
        let mut line = figure_engine_line(
            &points,
            Tip {
                size,
                taper_start: start,
                taper_end: end,
                ..Tip::default()
            },
            [color, [1.; 3]],
            false,
        );
        let pen = line.engine.as_mut().unwrap();
        pen.device = Device::Pen;
        let n = (pen.pen.len() - 1) as f32;
        for (i, packet) in pen.pen.iter_mut().enumerate() {
            let u = i as f32 / n;
            packet.pressure = Some(if back { 0.9 - 0.6 * u } else { 0.2 + 0.6 * u });
            packet.twist = Some(if back { 10. } else { 350. });
            packet.tilt = Some(if back { [0.4, 0.2] } else { [0.2, 0.] });
        }
        line
    };
    let (mut arena, picture, folder) = fixture(&[make(false)], &[make(true)]);
    let p = plan(&arena, picture, folder, 2).unwrap();
    assert!(p.pairs[0].reverse);
    let (mut edit, ids) = p.generate(&arena, &[6], Timing::Linear).unwrap();
    edit.apply(&mut arena).unwrap();
    let lines = vector::layer_lines(&arena, ids[0].1);
    assert!(vector::can_replay(&lines));
    let line = &lines[0];
    let engine = line.engine.as_ref().unwrap();
    let brush = engine.brush.as_ref().unwrap();
    assert_eq!(brush.hash(), engine.brush_hash);
    assert_eq!(brush.preset.value(param::SIZE), Some(6.));
    assert_eq!((brush.preset.taper.start, brush.preset.taper.end), (4., 6.));
    assert_eq!((line.tip.taper_start, line.tip.taper_end), (4., 6.));
    assert_eq!(line.colors[0], [0.5, 0., 0.5]);
    assert_eq!(engine.pen.len(), line.samples.len());
    assert!(
        engine
            .pen
            .windows(2)
            .all(|parts| parts[0].time <= parts[1].time)
    );
    assert_eq!(engine.pen[0].time, 0.);
    assert!((line.samples[0].pressure - 0.25).abs() < 0.001);
    assert!((line.samples.last().unwrap().pressure - 0.85).abs() < 0.001);
    assert!(near(line.samples[0].lean, [0.3, 0.1]));
    assert_eq!(engine.pen[0].twist, Some(0.));
    assert_eq!(
        doc::raster(&arena, ids[0].1),
        vector::render(&lines, 96, 64).as_ref()
    );
}

#[test]
fn stationary_landing_and_lift_packets_survive_interpolation() {
    let a = vector::to_engine(&stroke(&[[10., 10.], [30., 10.]])).unwrap();
    let mut b = a.clone();
    for sample in &mut b.samples {
        sample.at[1] += 10.;
    }
    let n = a.samples.len();
    let (arena, picture, folder) = fixture(&[a], &[b]);
    let p = plan(&arena, picture, folder, 3).unwrap();
    let mid = p.preview(&arena, 0.5).unwrap();
    assert_eq!(mid[0].samples.len(), n);
    assert_eq!(mid[0].samples[0].at, [10., 15.]);
    let pen = &mid[0].engine.as_ref().unwrap().pen;
    assert_eq!(pen.len(), n);
    assert!(
        pen.windows(2)
            .all(|packets| packets[0].time < packets[1].time)
    );
}

#[test]
fn invalid_anchors_timing_and_memory_requests_never_mutate_the_document() {
    let (mut arena, picture, folder) = simple();
    let mut p = plan(&arena, picture, folder, 3).unwrap();
    let revision = arena.revision();
    for frames in [
        &[][..],
        &[1],
        &[2],
        &[4, 4],
        &[7, 6],
        &[10],
        &[3, 11],
        &[4; MAX_FRAMES + 1],
    ] {
        assert!(p.generate(&arena, frames, Timing::Linear).is_err());
    }
    let pin = |from, to| Anchor {
        from,
        to,
        offset: [0.; 2],
    };
    for anchors in [
        vec![pin(0.7, 0.2), pin(0.3, 0.4)],
        vec![pin(0.2, 0.4), pin(0.2, 0.6)],
        vec![pin(0., 0.1)],
        vec![pin(0.3, f32::NAN)],
        vec![Anchor {
            offset: [0., f32::INFINITY],
            ..Anchor::default()
        }],
        vec![Anchor::default(); MAX_ANCHORS + 1],
    ] {
        p.pairs[0].anchors = anchors;
        assert!(p.generate(&arena, &[4], Timing::Linear).is_err());
    }
    p.pairs[0].anchors.clear();
    assert!(p.preview(&arena, f32::NAN).is_err());
    assert!(p.point(&arena, 0, false, 1.1).is_none());
    assert_eq!(arena.revision(), revision);
    for key in [picture::WIDTH, picture::HEIGHT] {
        SetProperty::new(picture, key, i64::from(doc::MAX_SIDE))
            .apply(&mut arena)
            .unwrap();
    }
    assert_eq!(p.frame_limit(&arena), 0);
    assert!(p.generate(&arena, &[4], Timing::Linear).is_err());
}

#[test]
fn a_new_blank_planned_drawing_or_lock_blocks_generation_and_delayed_edits() {
    let (mut arena, picture, folder) = simple();
    let p = plan(&arena, picture, folder, 5).unwrap();
    let (mut prepared, ids) = p.generate(&arena, &[6], Timing::Linear).unwrap();
    let sequence = anim::timeline(&arena, picture).unwrap();
    let mut changed = anim::assign(sequence, 0, 6, None, picture, 128);
    changed.tracks[0].clips_mut()[1]
        .properties
        .set(editing::WANTED_CEL, "3");
    let mut protect = anim::set(picture, changed, "Planned drawing");
    protect.apply(&mut arena).unwrap();
    let revision = arena.revision();
    assert!(prepared.apply(&mut arena).is_err());
    assert!(ids.iter().all(|d| arena.handle_of(d.1).is_none()));
    assert!(p.generate(&arena, &[4], Timing::Linear).is_err());
    assert!(plan(&arena, picture, folder, 2).is_err());
    assert!(plan(&arena, picture, folder, 6).is_err());
    assert_eq!(arena.revision(), revision);
    protect.revert(&mut arena).unwrap();
    let mut lock = SetProperty::new(folder, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(plan(&arena, picture, folder, 2).is_err());
    assert!(p.generate(&arena, &[3], Timing::Linear).is_err());
    lock.revert(&mut arena).unwrap();
    SetProperty::new(p.first, picture::X, 3_i64)
        .apply(&mut arena)
        .unwrap();
    assert!(p.generate(&arena, &[3], Timing::Linear).is_err());
    assert!(p.point(&arena, 0, false, 0.).is_none());
    let shifted = plan(&arena, picture, folder, 3).unwrap();
    assert_eq!(shifted.point(&arena, 0, false, 0.), Some([13., 10.]));
    assert!(near(
        shifted.preview(&arena, 0.5).unwrap()[0].samples[0].at,
        [21.5, 20.]
    ));
}

#[test]
fn hidden_folders_and_locked_alternate_takes_protect_the_keys() {
    use crate::anim::setup;
    let (mut arena, picture, folder) = simple();
    let active = anim::timeline(&arena, picture).unwrap().clone();
    setup::create_timeline(
        &arena,
        picture,
        12,
        128,
        &setup::Settings::named("Alternate"),
    )
    .apply(&mut arena)
    .unwrap();
    anim::set(picture, active, "Original")
        .apply(&mut arena)
        .unwrap();
    let other = setup::timelines(&arena, picture)
        .into_iter()
        .find_map(|e| e.aside)
        .unwrap();
    let mut locked = anim::timeline(&arena, other).unwrap().clone();
    locked.tracks[0].locked = true;
    let plan_before = plan(&arena, picture, folder, 2).unwrap();
    let (mut prepared, ids) = plan_before.generate(&arena, &[6], Timing::Smooth).unwrap();
    let mut lock = anim::set(other, locked, "Lock");
    lock.apply(&mut arena).unwrap();
    let revision = arena.revision();
    assert!(plan(&arena, picture, folder, 2).is_err());
    assert!(plan_before.generate(&arena, &[6], Timing::Smooth).is_err());
    assert!(prepared.apply(&mut arena).is_err());
    assert!(ids.iter().all(|d| arena.handle_of(d.1).is_none()));
    assert_eq!(arena.revision(), revision);
    lock.revert(&mut arena).unwrap();
    assert!(plan(&arena, picture, folder, 2).is_ok());
    SetProperty::new(folder, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    assert!(plan(&arena, picture, folder, 2).is_err());
}

#[test]
fn dots_are_editable_marks_and_incompatible_topology_is_refused() {
    let dot = stroke(&[[5., 6.]]);
    let bar = stroke(&[[6., 5.], [8., 10.]]);
    let (arena, picture, folder) = fixture(
        &[dot.clone(), bar.clone()],
        &[bar.clone(), stroke(&[[15., 12.]])],
    );
    let mut p = plan(&arena, picture, folder, 3).unwrap();
    assert!(p.dot_pair(0));
    assert!(!p.rematch(0, 0));
    p.pairs[0].anchors.push(Anchor {
        from: 0.5,
        to: 0.5,
        offset: [1., -2.],
    });
    let mid = p.preview(&arena, 0.5).unwrap();
    assert_eq!(mid[0].samples.len(), 1);
    assert_eq!(mid[0].samples[0].at, [11., 7.]);
    let (arena, picture, folder) = fixture(std::slice::from_ref(&dot), std::slice::from_ref(&bar));
    assert!(plan(&arena, picture, folder, 3).is_err());
    let (arena, picture, folder) = fixture(&[dot.clone(), bar], &[dot]);
    let plan = plan(&arena, picture, folder, 3).unwrap();
    assert!(plan.dot_pair(0));
    assert_eq!(plan.unpaired(false), [1]);
}

#[test]
fn inbetweens_go_between_painted_keys_with_their_original_ink_and_fills_intact() {
    use crate::anim::color_pins;
    let (mut arena, picture, folder) = simple();
    let plain = plan(&arena, picture, folder, 2).unwrap();
    let ink = [plain.first, plain.last];
    let base = ink.map(|id| vector::layer_lines(&arena, id));
    let fills = ink.map(|id| color_pins::Fill {
        ink: id,
        id: 1,
        color: [150, 30, 40, 255],
        swatch: None,
        spans: vec![[14, 10, 16]],
    });
    color_pins::apply(&arena, picture, &fills)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(plain.preview(&arena, 0.5).is_err());
    let p = plan(&arena, picture, folder, 5).unwrap();
    let ends = [p.first, p.last];
    assert_ne!(ink, ends);
    assert_eq!(p.ink_layers(), ink);
    let painted = ink.map(|id| color_pins::result_for(&arena, id, 1).unwrap());
    let (edit, drawings) = p.generate(&arena, &[4, 6, 8], Timing::Linear).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(
        anim::cels(&arena, picture, folder),
        [p.first, drawings[0].1, drawings[1].1, drawings[2].1, p.last]
    );
    for (_, id) in &drawings {
        assert!(vector::is_vector(&arena, *id));
        assert_eq!(doc::folder_of(&arena, *id), Some(folder));
    }
    assert_eq!(ink.map(|id| vector::layer_lines(&arena, id)), base);
    assert_eq!(
        ink.map(|id| color_pins::result_for(&arena, id, 1).unwrap()),
        painted
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(anim::cels(&arena, picture, folder), ends);
    assert_eq!(ink.map(|id| doc::folder_of(&arena, id).unwrap()), ends);
    let more = stroke(&[[10., 4.], [24., 14.]]);
    let (mut spawn, _) =
        doc::add_vector_lines(&arena, picture, Some(p.first), "Second ink".into(), &[more])
            .unwrap();
    spawn.apply(&mut arena).unwrap();
    assert!(plan(&arena, picture, folder, 2).is_err());
    assert!(p.preview(&arena, 0.5).is_err());
}
