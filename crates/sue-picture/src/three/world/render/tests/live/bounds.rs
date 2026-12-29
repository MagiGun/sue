//! A sparse sign must stay byte exact across cameras, edits and tiling.

use super::super::super::coverage::{Grid, SOURCE_LOOKUPS};
use super::*;

fn grid(scene: &Scene, frame: &FrameView) -> Grid {
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &world::home(),
        scene.size,
        Some(frame),
        true,
    )
    .unwrap();
    let mut passes = Vec::new();
    shot.passes(None, None, true, |pass| passes.push(pass))
        .unwrap();
    assert_eq!(passes.len(), 1);
    assert!(matches!(&passes[0].source, Source::Artwork(..)));
    same(
        &paint(&shot, None, false).unwrap(),
        &paint(&shot, None, true).unwrap(),
    );
    Grid::new(&passes, scene.size, 1, true)
}

#[test]
fn masked_sign_reuses_its_alpha_bounds_across_windows_and_scans_again_after_an_edit() {
    let mut scene = Scene::new(SIZE);
    let title = text(&mut scene, None);
    doc::new_mask(&scene.arena, title, |x, _| if x < 69 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(title, effects::COLOR, true)
        .apply(&mut scene.arena)
        .unwrap();
    let mut frame = FrameView {
        opacities: vec![(title, 0.72)],
        ..Default::default()
    };
    let art = flat(&scene, &frame);
    attach(&mut scene, title);
    let cells = grid(&scene, &frame);
    assert!(cells.at([2.5, 2.5]).is_empty());
    assert!(!cells.at([64.5, 39.5]).is_empty());
    assert!(cells.at([125.5, 76.5]).is_empty());
    for at in [
        Placement::default(),
        Placement {
            turn: [51., -8., 0.],
            scale: 0.34,
            ..Default::default()
        },
        Placement {
            turn: [74., 0., 0.],
            position: [0., 0., 3.85],
            ..Default::default()
        },
    ] {
        frame.world_placements = vec![(title, at)];
        let reference = source_camera(&art, at);
        SOURCE_LOOKUPS.set(0);
        let actual = split(&scene, &world::home(), &frame);
        assert_eq!(SOURCE_LOOKUPS.get(), 1);
        same(&reference.draw(world::home(), None), &actual);
        for (yaw, fast, shrink) in [(21., true, 2), (-32., false, 3)] {
            let camera = View3D {
                yaw,
                fast,
                shrink,
                ..world::home()
            };
            same(
                &reference.draw(camera, None),
                &scene.draw(camera, Some(&frame)),
            );
        }
    }
    frame.world_placements.clear();
    let mut history = UndoStack::new();
    let empty = doc::rewrite(&scene.arena, title, "Clear", |bytes, _, _| {
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel[3] = 0;
        }
    })
    .unwrap()
    .unwrap();
    history.apply(&mut scene.arena, empty).unwrap();
    assert!(grid(&scene, &frame).empty());
    let dot = doc::rewrite(&scene.arena, title, "Dot", |bytes, _, _| {
        bytes[..4].copy_from_slice(&[200, 30, 100, 2]);
    })
    .unwrap()
    .unwrap();
    history.apply(&mut scene.arena, dot).unwrap();
    let cells = grid(&scene, &frame);
    assert!(!cells.at([0.5, 0.5]).is_empty());
    assert!(cells.at([64.5, 39.5]).is_empty());
    history.undo(&mut scene.arena).unwrap();
    assert!(grid(&scene, &frame).empty());
    history.undo(&mut scene.arena).unwrap();
    same(&art, &split(&scene, &world::home(), &frame));
}

#[test]
fn masked_groups_combine_translated_sources_and_clip_at_the_canvas_edge() {
    let mut scene = Scene::new(SIZE);
    let root = folder(&mut scene, None);
    let group = folder(&mut scene, Some(root));
    doc::set(group, picture::BLEND, "normal")
        .apply(&mut scene.arena)
        .unwrap();
    let a = text(&mut scene, Some(group));
    let b = text(&mut scene, Some(group));
    for (id, x) in [(a, -58_i64), (b, 49)] {
        doc::set(id, picture::X, x).apply(&mut scene.arena).unwrap();
    }
    doc::new_mask(&scene.arena, root, |_, y| if y > 30 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    let mut frame = FrameView::default();
    let reference = flat(&scene, &frame);
    attach(&mut scene, root);
    let cells = grid(&scene, &frame);
    assert!(!cells.at([5.5, 40.5]).is_empty());
    assert!(!cells.at([113.5, 40.5]).is_empty());
    assert!(cells.at([5.5, 2.5]).is_empty());
    SOURCE_LOOKUPS.set(0);
    same(&reference, &split(&scene, &world::home(), &frame));
    assert_eq!(SOURCE_LOOKUPS.get(), 2);
    frame.hidden.insert(b);
    let cells = grid(&scene, &frame);
    assert!(!cells.at([5.5, 40.5]).is_empty());
    assert!(cells.at([113.5, 40.5]).is_empty());
    doc::set(a, picture::X, -90_i64)
        .apply(&mut scene.arena)
        .unwrap();
    assert!(grid(&scene, &frame).empty());
}

#[test]
fn local_motion_and_spreading_effects_keep_the_whole_sheet() {
    let mut scene = Scene::new(SIZE);
    let title = text(&mut scene, None);
    attach(&mut scene, title);
    let full = |scene: &Scene, frame: &FrameView| {
        let cells = grid(scene, frame);
        assert!(!cells.at([1.5, 1.5]).is_empty());
        assert!(!cells.at([135.5, 77.5]).is_empty());
    };
    let mut view = FrameView::default();
    view.moves.push((title, [1., 0., 0., 1., 38.7, -14.4]));
    full(&scene, &view);
    view.moves.clear();
    let mut pin = warp::Pin::at([64., 39.]);
    pin.to = [110., 40.];
    view.pins
        .push((title, composite::PinWarp::new(SIZE, vec![pin]).unwrap()));
    full(&scene, &view);
    view.pins.clear();
    let mut shadow = fx::Draft::default();
    shadow.add(fx::Kind::Shadow, Time::ZERO);
    view.preview_fx(title, shadow.sample(Time::ZERO));
    full(&scene, &view);
    view.preview_fx(title, None);
    for effect in [effects::BORDER, effects::TONE] {
        let mut edit = doc::set(title, effect, true);
        edit.apply(&mut scene.arena).unwrap();
        full(&scene, &view);
        edit.revert(&mut scene.arena).unwrap();
    }
}
