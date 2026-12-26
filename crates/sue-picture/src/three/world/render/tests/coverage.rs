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
        "a conservative block rejected a visible sample"
    );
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
