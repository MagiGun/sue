//! Draw the same scene in one allocation and in small overlapping windows.
//! The expected pixels always come from a full-size projection.

use super::super::coverage::{PlaneBounds, SOURCE_LOOKUPS};
use super::*;
use crate::composite::{PinWarp, RenderOptions};

mod planning;

fn object(scene: &mut Scene, kind: usize) -> EntityId {
    let (mut add, id) = world::add_object(&scene.arena, scene.picture, scene.world, kind).unwrap();
    add.apply(&mut scene.arena).unwrap();
    id
}

fn style(scene: &mut Scene, id: EntityId, view: &View3D) {
    for (name, value) in view.values() {
        doc::set(id, name, value).apply(&mut scene.arena).unwrap();
    }
}

fn same_pixels(native: &RasterTile2D, tiled: &RasterTile2D) {
    assert_eq!(native.width(), tiled.width());
    assert_eq!(native.height(), tiled.height());
    let a = native.bytes().unwrap().as_chunks::<4>().0;
    let b = tiled.bytes().unwrap().as_chunks::<4>().0;
    if let Some(i) = a.iter().zip(b).position(|(a, b)| a != b) {
        let w = native.width() as usize;
        panic!(
            "pixel ({}, {}) changed {:?} to {:?}",
            i % w,
            i / w,
            a[i],
            b[i]
        );
    }
}

fn compare(scene: &Scene, camera: View3D, frame: &FrameView) -> RasterTile2D {
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &camera,
        scene.size,
        Some(frame),
        false,
    )
    .unwrap();
    // Small scenes take the ordinary single-pass route. Disable visibility
    // culling in the oracle so a missed footprint is also a failure.
    let native = paint(&shot, None, false).unwrap();
    assert!(
        native
            .bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0)
    );
    let mut tiled = None;
    let mut planes = PlaneBounds::default();
    for half in Window::full(scene.size).halves().unwrap() {
        for quarter in half.halves().unwrap() {
            for eighth in quarter.halves().unwrap() {
                paint_window(&shot, None, true, eighth, &mut tiled, &mut planes).unwrap();
            }
        }
    }
    same_pixels(&native, &tiled.unwrap());
    native
}

#[test]
fn overlaps_keep_outlines_floor_shadows_masks_and_the_depth_of_a_crossing_sheet() {
    let mut scene = Scene::new([289, 195]);
    let a = object(&mut scene, 0);
    let b = object(&mut scene, 1);
    // A flat mesh and a supersampled surface have distinct rasterizers.
    let model = three::model_of(&scene.arena, b).unwrap();
    doc::set(model, crate::model3d::SMOOTH, true)
        .apply(&mut scene.arena)
        .unwrap();
    let art = scene.plane([220, 45, 170, 127]);
    let view = View3D {
        style: 2,
        line_width: 19.5,
        line_color: [8, 47, 63],
        line_opacity: 0.63,
        fog: 0.5,
        fog_height: 0.8,
        shadows: true,
        floor: true,
        light_height: 27.,
        ..View3D::default()
    };
    style(&mut scene, a, &view);
    style(&mut scene, b, &view);
    doc::set(a, picture::X, -11_i64)
        .apply(&mut scene.arena)
        .unwrap();
    doc::new_mask(&scene.arena, a, |x, _| if x < 132 { 0.43 } else { 1. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    scene.place(
        a,
        Placement {
            position: [-0.46, 0., 0.3],
            turn: [18., 13., -11.],
            scale: 0.63,
        },
    );
    scene.place(
        b,
        Placement {
            position: [0.78, -0.1, -0.26],
            turn: [16., -48., 5.],
            scale: 0.83,
        },
    );
    scene.place(
        art,
        Placement {
            position: [0., -0.05, 0.47],
            turn: [42., -3., 7.],
            scale: 0.8,
        },
    );
    let camera = View3D {
        yaw: 14.,
        pitch: -19.,
        pan: [0.2, 0.03],
        manga: 0.35,
        ..world::home()
    };
    let frame = FrameView {
        moves: vec![(a, [0.98, -0.18, 0.18, 0.98, -7.1, 8.25])],
        opacities: vec![(b, 0.72)],
        views_3d: vec![(
            b,
            View3D {
                light: -55.,
                intensity: 1.32,
                ..view
            },
        )],
        ..FrameView::default()
    };
    let first = compare(&scene, camera, &frame);
    let mut bent = frame;
    let mut moved = warp::Pin::at([156., 100.]);
    moved.to = [93., 67.];
    moved.angle = 1.2;
    let pin = PinWarp::new(
        scene.size,
        vec![
            warp::Pin::at([35., 36.]),
            moved,
            warp::Pin::at([232., 120.]),
        ],
    )
    .unwrap();
    bent.pins.push((b, pin));
    let second = compare(&scene, camera, &bent);
    assert!(first != second, "the bend must affect a visible model");
}

#[test]
fn tinted_surface_and_figure_use_identical_samples_across_a_window_edge() {
    let mut scene = Scene::new([205, 159]);
    let figure = object(&mut scene, world::DRAWING_FIGURE);
    let still = View3D::of(scene.arena.get_by_id(figure).unwrap());
    style(
        &mut scene,
        figure,
        &View3D {
            shadows: true,
            floor: true,
            style: 2,
            line_width: 3.4,
            ..still
        },
    );
    let painted = crate::model3d::import(
        crate::model3d::sample::painted_gltf(false),
        "Painted",
        "gltf",
        &|_| None,
    )
    .unwrap();
    let (mut add, id) =
        three::new_layer(&scene.arena, scene.picture, None, "Painted", painted).unwrap();
    add.apply(&mut scene.arena).unwrap();
    world::attach(&scene.arena, scene.picture, scene.world, id)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    scene.place(
        id,
        Placement {
            position: [-0.55, -0.1, 0.7],
            turn: [13., -8., 7.],
            scale: 1.22,
        },
    );
    let frame = FrameView {
        opacities: vec![(id, 0.45)],
        ..FrameView::default()
    };
    let _ = compare(&scene, world::home(), &frame);
}

#[test]
fn a_probe_on_the_seam_agrees_with_the_native_depth_and_coverage() {
    let mut scene = Scene::new([193, 173]);
    let cube = object(&mut scene, 0);
    scene.place(
        cube,
        Placement {
            turn: [2., 8., -11.],
            scale: 0.6,
            ..Placement::default()
        },
    );
    let frame = FrameView {
        moves: vec![(cube, [1., 0., 0., 1., 4.13, -2.25])],
        ..FrameView::default()
    };
    let view = world::home();
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &view,
        scene.size,
        Some(&frame),
        false,
    )
    .unwrap();
    let mut passes = Vec::new();
    shot.passes(None, None, true, |pass| passes.push(pass))
        .unwrap();
    assert_eq!(passes.len(), 1);
    let mut hits = 0;
    for x in (0..193).step_by(7) {
        let point = [x as f32 + 0.5, 86.5];
        let expected = passes[0].at(point, &view).map(|hit| hit.depth);
        let actual = pick(
            &scene.arena,
            scene.picture,
            scene.world,
            &view,
            point,
            Some(&frame),
            false,
        );
        assert_eq!(actual.map(|hit| hit.depth), expected, "x={x}");
        hits += usize::from(expected.is_some());
    }
    assert!(hits > 0 && hits < 28);
}

#[test]
fn hundreds_of_windows_check_a_blank_and_a_sparse_plane_once_each() {
    // Count lookups before the cross-frame revision cache. That cache
    // cannot retain a 20,000 px square source (6,241 revisions). This
    // catches repeated visits without allocating a 1.6 GB test raster.
    let mut scene = Scene::new([97, 65]);
    scene.plane([43, 32, 210, 0]);
    let sparse = scene.plane([0; 4]);
    doc::raster_mut(&mut scene.arena, sparse)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0[32 * 97 + 48] = RED;
    let outside = scene.plane(BLUE);
    scene.place(
        outside,
        Placement {
            position: [20., 0., 0.],
            ..Placement::default()
        },
    );
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &world::home(),
        scene.size,
        None,
        true,
    )
    .unwrap();
    let native = paint(&shot, None, false).unwrap();
    assert_eq!(pixel(&native, 48, 32), RED);
    let mut parts = vec![Window::full(scene.size)];
    for _ in 0..8 {
        parts = parts
            .into_iter()
            .flat_map(|w| w.halves().unwrap())
            .collect();
    }
    assert_eq!(parts.len(), 256);
    let mut tiled = None;
    let mut planes = PlaneBounds::default();
    SOURCE_LOOKUPS.set(0);
    for tile in parts {
        paint_window(&shot, None, true, tile, &mut tiled, &mut planes).unwrap();
    }
    assert_eq!(SOURCE_LOOKUPS.get(), 2);
    same_pixels(&native, &tiled.unwrap());
}

#[test]
fn rotated_window_covers_the_center_even_when_every_corner_misses() {
    let mut scene = Scene::new([129; 2]);
    let id = object(&mut scene, 0);
    doc::set(id, picture::X, 7_i64)
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(id, picture::Y, -5_i64)
        .apply(&mut scene.arena)
        .unwrap();
    let frame = FrameView {
        moves: vec![(id, [2., -2., 2., 2., 71.5, -68.5])],
        ..FrameView::default()
    };
    let layer = Layer::new(&scene.arena, id, Some(&frame), &[], false, 72.).unwrap();
    let corner = Window::full([64; 2]);
    assert!(layer.affine.is_some());
    for x in [0.5, 63.5] {
        for y in [0.5, 63.5] {
            let (point, _) = layer.locate([x, y]);
            assert!(point.iter().any(|v| !(0.0..129.).contains(v)));
        }
    }
    assert_eq!(layer.locate([32., 32.]).0, [64.5; 2]);
    assert_eq!(
        corner.source(&layer, scene.size, None),
        Some(Window::full(scene.size))
    );
    let _ = compare(&scene, world::home(), &frame);
}

#[test]
fn six_hd_models_and_one_uhd_model_exceed_a_single_native_window() {
    for (size, count) in [([1920, 1080], 6), ([3840, 2160], 1)] {
        let full = Window::full(size);
        assert!(model::shrink(size, 1, count) > 1);
        let mut area = 0;
        let mut pieces = vec![full];
        while let Some(window) = pieces.pop() {
            let padded = window.padded(size);
            if padded.pixels() > model::WORKING || window.pixels() * count > model::RETAINED {
                pieces.extend(window.halves().unwrap());
            } else {
                area += window.pixels();
            }
        }
        assert_eq!(area, full.pixels());
    }
}

#[test]
#[ignore = "native-size export above the model workspace cap, run on its own"]
fn export_above_the_cap_keeps_a_flat_models_single_pixel_silhouette() {
    let size = [1603, 1561];
    assert_eq!(model::shrink(size, 1, 1), 2);
    let mut scene = Scene::new(size);
    let id = object(&mut scene, 0);
    let camera = View3D {
        style: 0,
        shadows: false,
        floor: false,
        line_color: [0; 3],
        ..world::home()
    };
    style(&mut scene, id, &camera);
    let at = Placement {
        turn: [17., 21., -12.],
        scale: 0.55,
        ..Placement::default()
    };
    scene.place(id, at);
    // No auto scale or intermediate upsampling in the independent flat
    // renderer. Release its large channels before starting an export.
    let native = {
        let mesh = at.mesh(&three::shape(0).to_mesh());
        let buffers = three::render_framed(&mesh, &camera, size, Some(FRAME));
        three::draw(&buffers, &camera).unwrap()
    };
    let opts = RenderOptions {
        paper: false,
        drafts: false,
    };
    let mut export = FrameView::export_renderer(&scene.arena, scene.picture, opts);
    let frame = |camera| FrameView {
        views_3d: vec![(scene.world, camera)],
        ..FrameView::default()
    };
    let fast = frame(View3D {
        fast: true,
        shrink: 2,
        ..camera
    });
    let preview = export(&fast).unwrap();
    let exact = frame(camera);
    let full = export(&exact).unwrap();
    assert!(preview != full, "a preview leaked into the export");
    same_pixels(&native, &full);
    same_pixels(&full, &export(&exact).unwrap());
    same_pixels(&preview, &export(&fast).unwrap());
    same_pixels(&native, &export(&exact).unwrap());
}

#[test]
#[ignore = "compare HD and UHD production-size windows against a full projection, one at a time"]
fn output_windows_match_native_hd_and_uhd_in_every_channel() {
    for (size, count) in [([1920, 1080], 6usize), ([3840, 2160], 1usize)] {
        let mut scene = Scene::new(size);
        let figure = object(&mut scene, world::DRAWING_FIGURE);
        let still = View3D::of(scene.arena.get_by_id(figure).unwrap());
        style(
            &mut scene,
            figure,
            &View3D {
                shadows: true,
                floor: count > 1,
                line_width: 2.1,
                ..still
            },
        );
        for kind in [7, 8, 8, 8, 7].into_iter().take(count - 1) {
            let _ = object(&mut scene, kind);
        }
        let camera = View3D {
            yaw: -6.,
            pitch: 1.5,
            ..world::home()
        };
        let frame = FrameView {
            views_3d: vec![(scene.world, camera)],
            ..Default::default()
        };
        let mut shot = Shot::new(
            &scene.arena,
            scene.picture,
            scene.world,
            &camera,
            size,
            Some(&frame),
            false,
        )
        .unwrap();
        let full = Window::full(size);
        assert_eq!(
            shot.window_passes(None, None, full, false, |_| panic!("over-budget pass")),
            Some(false)
        );
        shot.limits = window::Limits {
            working: usize::MAX,
            retained: usize::MAX,
        };
        let native = paint(&shot, None, false).unwrap();
        let interior = native
            .bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count();
        assert!(interior > 50000);
        let options = RenderOptions {
            paper: false,
            drafts: false,
        };
        let mut export = FrameView::export_renderer(&scene.arena, scene.picture, options);
        let tiled = export(&frame).unwrap();
        same_pixels(&native, &tiled);
        same_pixels(&tiled, &export(&frame).unwrap());
    }
}
