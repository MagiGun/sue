//! Force native planning on small images so the uncropped oracle remains cheap.

use super::*;

fn setup<'a>(scene: &'a Scene, frame: Option<&'a FrameView>) -> Shot<'a> {
    Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &world::home(),
        scene.size,
        frame,
        false,
    )
    .unwrap()
}

fn prop(scene: &mut Scene, x: f32) -> EntityId {
    let id = object(scene, 0);
    style(
        scene,
        id,
        &View3D {
            floor: false,
            ..world::home()
        },
    );
    scene.place(
        id,
        Placement {
            position: [x, 0., 0.],
            scale: 0.18,
            ..Placement::default()
        },
    );
    id
}

fn rejected(shot: &Shot<'_>, cull: bool) {
    let area = Window::full(shot.size);
    assert_eq!(
        shot.window_passes(None, None, area, cull, |_| panic!(
            "visited an incomplete plan"
        )),
        Some(false)
    );
}

#[test]
fn one_placement_pays_both_crop_and_filter_overlap() {
    let mut scene = Scene::new([399, 263]);
    let id = prop(&mut scene, 0.);
    let mut shot = setup(&scene, None);
    let native = paint(&shot, None, false).unwrap();
    assert!(pixel(&native, 199, 131)[3] > 0);
    let full = Window::full(scene.size);
    shot.limits.working = full.pixels() - 1;
    model::PLACED.set(0);
    same_pixels(&native, &paint(&shot, None, true).unwrap());
    assert_eq!(
        model::PLACED.get(),
        1,
        "the first projection must feed the draw"
    );
    let keep = shot.projected.borrow()[&id].unwrap();
    let padded = keep.padded(scene.size);
    assert!(keep.pixels() < padded.pixels() && padded.pixels() < full.pixels());

    shot.limits.working = padded.pixels() - 1;
    rejected(&shot, true);
    shot.limits.working = padded.pixels();
    shot.limits.retained = keep.pixels() - 1;
    rejected(&shot, true);
    shot.limits.retained += 1;
    rejected(&shot, false);
    assert_eq!(
        model::PLACED.get(),
        1,
        "failed parents only needed the rectangle"
    );
    let mut seen = Vec::new();
    shot.passes(None, None, true, |pass| seen.push(pass.id))
        .unwrap();
    assert_eq!(seen, [id]);
}

#[test]
fn six_models_stop_measuring_once_the_retained_pixels_fit() {
    let mut scene = Scene::new([305, 199]);
    let ids = (0..6).map(|_| prop(&mut scene, 0.)).collect::<Vec<_>>();
    let mut shot = setup(&scene, None);
    let full = Window::full(scene.size);
    let native = paint(&shot, None, false).unwrap();
    shot.limits.retained = full.pixels() * ids.len() - 1;
    rejected(&shot, false);
    model::PLACED.set(0);
    let mut seen = Vec::new();
    shot.passes(None, None, true, |pass| seen.push(pass.id))
        .unwrap();
    assert_eq!(seen.len(), ids.len());
    assert!(ids.iter().all(|id| seen.contains(id)));
    assert_eq!(shot.projected.borrow().len(), 1);
    assert_eq!(model::PLACED.get(), ids.len() + 1);
    // All six props have identical positions and footprints. A shortage
    // of even one retained pixel must split before the first visitor.
    let keep = shot.projected.borrow()[&seen[0]].unwrap();
    shot.limits.retained = keep.pixels() * ids.len() - 1;
    rejected(&shot, true);
    assert_eq!(shot.projected.borrow().len(), ids.len());
    shot.limits.retained += 1;
    same_pixels(&native, &paint(&shot, None, true).unwrap());
}

#[test]
fn a_floor_forces_splitting_with_a_bent_masked_model_and_a_crossing_sheet() {
    let mut scene = Scene::new([337, 239]);
    let ground = prop(&mut scene, -0.3);
    style(
        &mut scene,
        ground,
        &View3D {
            shadows: true,
            floor: true,
            light_height: 23.,
            ..world::home()
        },
    );
    let id = prop(&mut scene, 0.05);
    doc::set(id, picture::X, -5_i64)
        .apply(&mut scene.arena)
        .unwrap();
    doc::new_mask(&scene.arena, id, |x, _| if x < 170 { 0.42 } else { 1. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    let art = scene.plane([119, 50, 150, 90]);
    scene.place(
        art,
        Placement {
            turn: [27., -6., 3.],
            ..Placement::default()
        },
    );
    let mut bent = warp::Pin::at([165., 121.]);
    bent.to = [178., 110.];
    bent.angle = 0.3;
    let pin = PinWarp::new(
        scene.size,
        vec![warp::Pin::at([20., 20.]), bent, warp::Pin::at([280., 200.])],
    )
    .unwrap();
    let frame = FrameView {
        moves: vec![
            (ground, [1., 0., 0., 1., 4.5, -3.2]),
            (art, [1., 0.15, -0.15, 1., 0., -5.]),
        ],
        pins: vec![(id, pin)],
        ..FrameView::default()
    };
    let mut shot = setup(&scene, Some(&frame));
    let full = Window::full(scene.size);
    let native = paint(&shot, None, false).unwrap();
    shot.limits.retained = full.pixels();
    rejected(&shot, true);
    assert_eq!(shot.projected.borrow()[&ground], Some(full));
    assert!(shot.projected.borrow()[&id].unwrap().pixels() < full.pixels());
    same_pixels(&native, &paint(&shot, None, true).unwrap());
}

#[test]
fn an_offscreen_source_needs_no_additional_placement_or_visitor() {
    let mut scene = Scene::new([257, 195]);
    let outside = prop(&mut scene, 20.);
    let inside = prop(&mut scene, 0.);
    let mut shot = setup(&scene, None);
    let native = paint(&shot, None, false).unwrap();
    let full = Window::full(scene.size);
    shot.limits.working = full.pixels() - 1;
    let mut seen = Vec::new();
    shot.passes(None, None, true, |pass| seen.push(pass.id))
        .unwrap();
    assert_eq!(seen, [inside]);
    assert_eq!(shot.projected.borrow()[&outside], None);
    model::PLACED.set(0);
    same_pixels(&native, &paint(&shot, None, true).unwrap());
    assert_eq!(model::PLACED.get(), 1);
}

#[test]
fn a_camera_clipped_model_cannot_use_a_vertex_only_crop() {
    let mut scene = Scene::new([301, 207]);
    let id = prop(&mut scene, 0.);
    let camera = View3D {
        travel: 2. * world::home().distance,
        ..world::home()
    };
    let mut shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &camera,
        scene.size,
        None,
        false,
    )
    .unwrap();
    let full = Window::full(scene.size);
    shot.limits.working = full.pixels() - 1;
    rejected(&shot, true);
    assert_eq!(shot.projected.borrow()[&id], Some(full));
}

#[test]
fn probes_and_previews_do_not_prepare_full_projection_bounds() {
    let mut scene = Scene::new([301, 207]);
    let id = prop(&mut scene, 0.);
    let mut shot = setup(&scene, None);
    shot.limits.working = Window::full(scene.size).pixels() - 1;
    let point = [150.5, 103.5];
    let mut expected = None;
    shot.passes(None, Some(point), true, |pass| {
        assert_eq!(pass.id, id);
        expected = pass.at(point, &shot.view).map(|hit| hit.depth);
    })
    .unwrap();
    assert!(expected.is_some());
    assert!(shot.projected.borrow().is_empty());
    shot.limits = window::LIMITS;
    shot.passes(None, None, false, |pass| {
        assert_eq!(expected, pass.at(point, &shot.view).map(|hit| hit.depth));
    })
    .unwrap();
    for view in [
        View3D {
            fast: true,
            ..world::home()
        },
        View3D {
            shrink: 2,
            ..world::home()
        },
    ] {
        let mut preview = Shot::new(
            &scene.arena,
            scene.picture,
            scene.world,
            &view,
            scene.size,
            None,
            false,
        )
        .unwrap();
        let native = paint(&preview, None, true).unwrap();
        preview.limits = window::Limits {
            working: 1,
            retained: 1,
        };
        same_pixels(&native, &paint(&preview, None, true).unwrap());
        assert!(preview.projected.borrow().is_empty());
    }
}

#[test]
#[ignore = "exercise production budgets with full-size source previews in isolation"]
fn sparse_hd_and_uhd_shots_fit_in_one_exact_window() {
    for (size, count) in [([1920, 1080], 6usize), ([3840, 2160], 1usize)] {
        let mut scene = Scene::new(size);
        for i in 0..count {
            let _ = prop(&mut scene, (i as f32 - (count - 1) as f32 / 2.) * 0.6);
        }
        let shot = setup(&scene, None);
        rejected(&shot, false);
        model::PLACED.set(0);
        let mut visits = 0;
        shot.passes(None, None, true, |_| visits += 1).unwrap();
        assert_eq!(visits, count);
        assert_eq!(shot.projected.borrow().len(), 1);
        assert_eq!(model::PLACED.get(), if count == 1 { 1 } else { count + 1 });
    }
}
