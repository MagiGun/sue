use super::*;

fn sparse(size: [u32; 2], count: u32) -> (Scene, Vec<EntityId>) {
    let mut scene = Scene::new(size);
    let mut ids = Vec::new();
    let [w, h] = size;
    for i in 0..count {
        let id = scene.plane([183, 20, 255, 0]);
        ids.push(id);
        if i % 5 == 4 {
            continue;
        }
        let tile = doc::raster_mut(&mut scene.arena, id).unwrap();
        let pixels = tile.bytes_mut().unwrap().as_chunks_mut::<4>().0;
        let (x, y) = ((i * 79) % w, (i * 23) % h);
        for row in y..(y + h / 7).min(h) {
            for col in x..(x + w / 9).min(w) {
                pixels[(row * w + col) as usize] =
                    [19, (i * 7) as u8, 230, 1 + ((row + col) % 255) as u8];
            }
        }
        scene.place(
            id,
            Placement {
                position: [if i % 4 == 1 { 20. } else { 0. }, 0., (i % 3) as f32 * -0.2],
                turn: [((i * 61) % 160) as f32 - 80., i as f32 * 4., -11.],
                scale: 0.35 + (i % 5) as f32 * 0.3,
            },
        );
    }
    (scene, ids)
}

fn compare(s: &Scene, view: &View3D, frame: Option<&FrameView>) {
    let shot = Shot::new(&s.arena, s.picture, s.world, view, s.size, frame, true).unwrap();
    let reference = paint(&shot, None, false).unwrap();
    let culled = paint(&shot, None, true).unwrap();
    assert!(
        reference == culled,
        "visibility checks rejected a contributing sample"
    );
}

#[test]
fn opaque_depth_rejects_ties_but_a_later_plane_can_cross_in_front() {
    let mut s = Scene::new([64; 2]);
    let lower = s.plane(BLUE);
    let upper = s.plane(RED);
    let view = world::home();
    let at = [32.5; 2];
    {
        let shot = Shot::new(&s.arena, s.picture, s.world, &view, s.size, None, true).unwrap();
        let mut passes = Vec::new();
        shot.passes(None, None, true, |p| passes.push(p)).unwrap();
        assert_eq!(passes[0].id, upper);
        assert_eq!(passes[1].id, lower);
        let front = passes[0].at(at, &view).unwrap();
        assert_eq!(front.alpha, 1.);
        assert_eq!(passes[1].at(at, &view).unwrap().depth, front.depth);
        assert!(
            passes[1]
                .before(at, &view, front.depth, &mut ArtworkSampler::default())
                .is_none()
        );
    }
    compare(&s, &view, None);
    assert_eq!(pixel(&s.draw(view, None), 32, 32), RED);
    assert_eq!(
        pick(&s.arena, s.picture, s.world, &view, at, None, true)
            .unwrap()
            .id,
        upper
    );

    // The first candidate is opaque across the entire canvas. The
    // earlier depth is useful on the right only.
    s.place(
        lower,
        Placement {
            turn: [45., 0., 0.],
            ..Default::default()
        },
    );
    let tile = s.draw(view, None);
    for (x, color, id) in [(24, BLUE, lower), (40, RED, upper)] {
        assert_eq!(pixel(&tile, x, 32), color);
        let hit = pick(
            &s.arena,
            s.picture,
            s.world,
            &view,
            [x as f32 + 0.5, 32.5],
            None,
            true,
        )
        .unwrap();
        assert_eq!(hit.id, id);
        assert!(!hit.blank);
    }
    for (yaw, fast, shrink) in [(0., false, 1), (12., true, 1), (-22., false, 3)] {
        compare(
            &s,
            &View3D {
                yaw,
                fast,
                shrink,
                ..view
            },
            None,
        );
    }
}

#[test]
fn opaque_depth_skips_hidden_texel_reads_in_the_real_paint_loop() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug)]
    struct Reads(EntityId, AtomicUsize);
    impl LiveStroke for Reads {
        fn layer(&self) -> EntityId {
            self.0
        }
        fn bounds(&self) -> Option<[i64; 4]> {
            Some([0, 0, 64, 64])
        }
        fn over(&self, _: i64, _: i64, color: [f32; 4]) -> [f32; 4] {
            self.1.fetch_add(1, Ordering::Relaxed);
            color
        }
    }

    let mut s = Scene::new([64; 2]);
    let reads = Reads(s.plane(BLUE), AtomicUsize::new(0));
    s.plane(RED);
    let shot = Shot::new(
        &s.arena,
        s.picture,
        s.world,
        &world::home(),
        s.size,
        None,
        true,
    )
    .unwrap();
    let reference = paint(&shot, Some(&reads), false).unwrap();
    assert_eq!(reads.1.swap(0, Ordering::Relaxed), 64 * 64);
    let culled = paint(&shot, Some(&reads), true).unwrap();
    assert_eq!(reads.1.load(Ordering::Relaxed), 0);
    assert!(reference == culled);
}

#[test]
fn opaque_depth_respects_partial_texels_opacity_masks_and_antialiasing() {
    let mut s = Scene::new([64; 2]);
    s.plane(BLUE);
    let upper = s.plane(RED);
    let view = world::home();
    let translucent = FrameView {
        opacities: vec![(upper, 254. / 255.)],
        ..Default::default()
    };
    compare(&s, &view, Some(&translucent));
    assert_eq!(
        pixel(&s.draw(view, Some(&translucent)), 20, 20),
        [254, 0, 1, 255]
    );

    let (mut mask, _) =
        doc::new_mask(&s.arena, upper, |x, _| if x < 32 { 0.5 } else { 1. }).unwrap();
    mask.apply(&mut s.arena).unwrap();
    compare(&s, &view, None);
    let masked = s.draw(view, None);
    assert!(pixel(&masked, 20, 20)[2] > 0);
    assert_eq!(pixel(&masked, 40, 20), RED);
    mask.revert(&mut s.arena).unwrap();

    // Half the samples are transparent. At quarter size all sixteen
    // taps must be combined before the background can be rejected.
    let pixels = doc::raster_mut(&mut s.arena, upper)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0;
    for p in pixels.iter_mut().skip(1).step_by(2) {
        p[3] = 0;
    }
    pixels[20 * 64 + 20][3] = 254;
    compare(&s, &view, None);
    let full = s.draw(view, None);
    assert_eq!(pixel(&full, 20, 20), [254, 0, 1, 255]);
    assert_eq!(pixel(&full, 21, 20), BLUE);
    s.place(
        upper,
        Placement {
            scale: 0.25,
            ..Default::default()
        },
    );
    compare(&s, &view, None);
    assert_eq!(pixel(&s.draw(view, None), 32, 32), [128, 0, 128, 255]);
}

#[test]
fn blocks_preserve_clipped_edges_transparency_and_filtered_guide_pixels() {
    let (mut scene, ids) = sparse([113, 87], 12);
    scene.place(
        ids[0],
        Placement {
            position: [0., 0., 3.85],
            turn: [78., 0., -6.],
            scale: 1.,
        },
    );
    let (mut make, cube) = world::add_object(&scene.arena, scene.picture, scene.world, 0).unwrap();
    make.apply(&mut scene.arena).unwrap();
    scene.place(
        cube,
        Placement {
            scale: 0.3,
            ..Default::default()
        },
    );
    let mut frame = FrameView {
        moves: vec![(ids[3], [1., 0., 0., 1., 4., -2.])],
        ..Default::default()
    };
    for (yaw, shrink, fast) in [(0., 1, false), (70., 1, true), (-26., 3, false)] {
        let view = View3D {
            yaw,
            shrink,
            fast,
            ..world::home()
        };
        compare(&scene, &view, Some(&frame));
    }
    frame.world_edit = Some(ids[4]);
    frame.world_guide = true;
    compare(&scene, &world::home(), Some(&frame));
}

#[derive(Debug)]
struct Stroke(EntityId);

impl LiveStroke for Stroke {
    fn layer(&self) -> EntityId {
        self.0
    }
    fn bounds(&self) -> Option<[i64; 4]> {
        Some([39, 19, 54, 35])
    }
    fn over(&self, _: i64, _: i64, _: [f32; 4]) -> [f32; 4] {
        [1., 0., 0., 1.]
    }
}

#[test]
fn live_stroke_on_a_cached_blank_matches_the_painted_plane_after_lift() {
    let mut scene = Scene::new([96, 64]);
    let id = scene.plane([0; 4]);
    let view = View3D {
        yaw: 19.,
        pitch: -8.,
        ..world::home()
    };
    let blank = scene.draw(view, None);
    let live = render_live(
        &scene.arena,
        scene.picture,
        scene.world,
        &view,
        scene.size,
        None,
        true,
        Some(&Stroke(id)),
    )
    .unwrap();
    assert!(blank != live);
    assert!(scene.draw(view, None) == blank);
    let pixels = doc::raster_mut(&mut scene.arena, id)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0;
    for y in 19..35 {
        pixels[y * 96 + 39..y * 96 + 54].fill(RED);
    }
    assert!(live == scene.draw(view, None));
}

#[test]
fn entirely_empty_or_offscreen_passes_leave_no_work_in_the_grid() {
    let mut scene = Scene::new([96, 64]);
    scene.plane([255, 255, 0, 0]);
    let outside = scene.plane(RED);
    scene.place(
        outside,
        Placement {
            position: [20., 0., 0.],
            ..Default::default()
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
    let mut passes = Vec::new();
    shot.passes(None, None, true, |pass| passes.push(pass))
        .unwrap();
    assert_eq!(passes.len(), 2);
    assert!(super::super::coverage::Grid::new(&passes, scene.size, 1, true).empty());
    compare(&scene, &world::home(), None);
}

#[test]
#[ignore = "headless timing comparison, run with --ignored --nocapture"]
fn world_many_planes_timing() {
    use sue_core::clock::Instant;
    let (scene, _) = sparse([480, 270], 36);
    let view = View3D {
        yaw: 11.,
        pitch: -3.,
        ..world::home()
    };
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &view,
        scene.size,
        None,
        true,
    )
    .unwrap();
    let run = |cull| {
        let start = Instant::now();
        let pixels = paint(&shot, None, cull).unwrap();
        (pixels, start.elapsed())
    };
    let (before, all) = run(false);
    let (first, cold) = run(true);
    let (again, warm) = run(true);
    assert!(before == first && first == again);
    assert!(
        before
            .bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] != 0)
    );
    println!(
        "36 planes at 480x270, RGBA identical. All passes {all:?}, culled {cold:?}, cached bounds {warm:?}"
    );
}
