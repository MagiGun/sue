use super::super::passes::{FAR, Stage, Surfaces, crypto, surfaces};
use super::lighting::cube;
use super::*;

impl Scene {
    fn surfaces(&self, frame: &FrameView, next: Option<&FrameView>) -> Surfaces {
        let Self {
            arena,
            picture,
            world,
            size,
        } = self;
        surfaces(arena, *picture, *world, *size, Some(frame), next).unwrap()
    }

    fn id(&self, layer: EntityId) -> u32 {
        crypto::names(&self.arena, self.picture, self.world)
            .into_iter()
            .find(|(id, ..)| *id == layer)
            .unwrap()
            .2
    }
}

fn at(position: [f32; 3]) -> Placement {
    Placement {
        position,
        ..Placement::default()
    }
}

/// The ids of a pixel and what each covers.
fn ranks(pixel: [f32; 2 * crypto::RANKS]) -> Vec<(u32, f32)> {
    let ranks = pixel.as_chunks::<2>().0.iter();
    ranks
        .filter(|rank| rank[1] > 0.)
        .map(|rank| (rank[0].to_bits(), rank[1]))
        .collect()
}

#[test]
fn ids_are_the_hashes_of_the_public_specification() {
    // From the specification and its reference implementations.
    for (name, hash) in [
        ("torus", 4_053_562_365),
        (
            "\u{440}\u{430}\u{432}\u{43d}\u{438}\u{43d}\u{430}",
            2_518_896_926,
        ),
        ("bunny", 0x1385_1a76),
        ("default", 0x42c9_679f),
        ("", 0),
    ] {
        assert_eq!(crypto::hash(name.as_bytes()), hash, "{name}");
    }
    assert_eq!(crypto::id("bunny"), 0x1385_1a76);
    assert_eq!(crypto::id(""), 0x0080_0000, "no ordinary number");
    for index in 0..20_000 {
        assert!(f32::from_bits(crypto::id(&format!("Layer {index}"))).is_normal());
    }

    let mut scene = Scene::new([32; 2]);
    let ids = [scene.plane(RED), scene.plane(RED), scene.plane(RED)];
    for (id, name) in ids.iter().zip(["Tree", "Tree", "A \"b\" \\ c"]) {
        scene.arena.get_by_id_mut(*id).unwrap().set_name(name);
    }
    let names = crypto::names(&scene.arena, scene.picture, scene.world);
    let words: Vec<&str> = names.iter().map(|(_, name, _)| name.as_str()).collect();
    assert_eq!(words, ["Tree", "Tree 2", "A \"b\" \\ c"]);
    let texts = crypto::attributes("CryptoObject", &names);
    let keys: Vec<&str> = texts.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        ["name", "hash", "conversion", "manifest"].map(|end| format!("cryptomatte/3ae39a5/{end}"))
    );
    let [tree, second, odd] = [0, 1, 2].map(|index| names[index].2);
    assert_eq!(
        texts[3].1,
        format!(r#"{{"Tree":"{tree:08x}","Tree 2":"{second:08x}","A \"b\" \\ c":"{odd:08x}"}}"#)
    );
}

#[test]
fn depth_and_ids_follow_what_shows() {
    let mut scene = Scene::new([64; 2]);
    let back = scene.plane(BLUE);
    let front = scene.plane([0, 255, 0, 102]);
    scene.place(front, at([1., 0., 1.]));
    // A hole all the way through on the left edge.
    let raster = doc::raster_mut(&mut scene.arena, back).unwrap();
    for row in raster.bytes_mut().unwrap().as_chunks_mut::<{ 64 * 4 }>().0 {
        row[..4 * 4].fill(0);
    }
    let still = FrameView::default();
    let seen = scene.surfaces(&still, None);
    let index = |x: usize| 32 * 64 + x;
    assert_eq!(ranks(seen.ids[index(1)]), []);
    assert_eq!(seen.depth[index(1)], FAR);
    assert_eq!(ranks(seen.ids[index(8)]), [(scene.id(back), 1.)]);
    let far = seen.depth[index(8)];
    let [(first, most), (second, least)] = ranks(seen.ids[index(50)])[..] else {
        panic!("two layers show");
    };
    assert_eq!([first, second], [scene.id(back), scene.id(front)]);
    assert!((most - 0.6).abs() < 1e-6 && (least - 0.4).abs() < 1e-6);
    // The nearer one is a unit nearer, though it covers less.
    assert!((far - seen.depth[index(50)] - 1.).abs() < 1e-4);
    assert!(seen.motion.iter().all(|moved| *moved == [0.; 2]));

    // The camera's own layer moves, fades and masks the data with it.
    let shown = FrameView {
        opacities: vec![(scene.world, 0.5)],
        moves: vec![(scene.world, [1., 0., 0., 1., -10., 0.])],
        ..FrameView::default()
    };
    let moved = scene.surfaces(&shown, None);
    assert_eq!(moved.depth[index(5)], FAR);
    assert_eq!(moved.depth[index(18)], far);
    assert_eq!(ranks(moved.ids[index(18)]), [(scene.id(back), 0.5)]);
    let hidden = FrameView::default().hiding([scene.world]);
    let (arena, size) = (&scene.arena, scene.size);
    assert!(surfaces(arena, scene.picture, scene.world, size, Some(&hidden), None).is_none());
}

#[test]
fn a_shadow_on_the_floor_is_no_object() {
    let mut scene = Scene::new([96; 2]);
    let model = cube(&mut scene, [0.; 3], 0.6);
    let view = View3D {
        style: 0,
        shadows: true,
        floor: true,
        light_height: 30.,
        ..View3D::default()
    };
    for (name, value) in view.values() {
        doc::set(model, name, value)
            .apply(&mut scene.arena)
            .unwrap();
    }
    for (name, value) in (View3D {
        pitch: 25.,
        ..world::home()
    })
    .values()
    {
        doc::set(scene.world, name, value)
            .apply(&mut scene.arena)
            .unwrap();
    }
    let camera = View3D::of(scene.arena.get_by_id(scene.world).unwrap());
    let drawn = |stage| {
        let frame = FrameView {
            world_stage: stage,
            ..FrameView::default()
        };
        scene.draw(camera, Some(&frame))
    };
    let (light, shadow) = (drawn(Stage::Light), drawn(Stage::Shadow));
    let seen = scene.surfaces(&FrameView::default(), None);
    let (mut floor, mut body) = (0, 0);
    for index in 0..96 * 96 {
        let alpha = |tile: &RasterTile2D| tile.bytes().unwrap()[index * 4 + 3];
        let ids = ranks(seen.ids[index]);
        if alpha(&light) == 0 && alpha(&shadow) > 0 {
            floor += 1;
            assert_eq!((ids.len(), seen.depth[index]), (0, FAR));
        } else if alpha(&light) == 255 {
            body += 1;
            assert_eq!(ids, [(scene.id(model), 1.)]);
            assert!(seen.depth[index] < 100.);
        }
    }
    assert!(floor > 50 && body > 200, "{floor} {body}");
}

#[test]
fn stages_leave_out_what_comes_later() {
    let mut scene = Scene::new([96; 2]);
    let model = cube(&mut scene, [0.; 3], 0.7);
    let view = View3D {
        style: 2,
        line_width: 3.,
        line_color: [250, 0, 0],
        fog: 0.4,
        ..View3D::default()
    };
    for (name, value) in view.values() {
        doc::set(model, name, value)
            .apply(&mut scene.arena)
            .unwrap();
    }
    scene.place(
        model,
        Placement {
            turn: [20., 30., 0.],
            scale: 0.7,
            ..Placement::default()
        },
    );
    let colors = Stage::ALL.map(|stage| {
        let frame = FrameView {
            world_stage: stage,
            ..FrameView::default()
        };
        let tile = scene.draw(world::home(), Some(&frame));
        let pixels = tile.bytes().unwrap().as_chunks::<4>().0.iter();
        let mut colors: Vec<_> = pixels.filter(|p| p[3] == 255).copied().collect();
        colors.sort_unstable();
        colors.dedup();
        colors
    });
    assert_eq!(colors[0], [[255; 4]], "plain clay in its own color");
    assert!(colors[1].len() > 2, "sides of their own brightness");
    assert!(colors[1].iter().all(|[r, g, b, _]| r == g && g == b));
    assert_eq!(colors[1], colors[2], "nothing throws a shadow here");
    assert!(colors[3].iter().any(|[r, g, _, _]| r > g), "red lines");
}

#[test]
fn motion_ends_where_the_next_frame_shows_the_point() {
    let mut scene = Scene::new([128; 2]);
    let sheet = scene.plane(RED);
    let model = cube(&mut scene, [0.; 3], 0.3);
    let placed = |sheet_at: Placement, model_at: Placement| FrameView {
        world_placements: vec![(sheet, sheet_at), (model, model_at)],
        ..FrameView::default()
    };
    let turned = Placement {
        turn: [0., 20., 0.],
        ..at([0.3, 0.1, -0.5])
    };
    let small = |position| Placement {
        scale: 0.3,
        ..at(position)
    };
    let now = placed(at([0., 0., -0.5]), small([0., 0., 0.5]));
    let mut next = placed(turned, small([0.2, -0.1, 0.5]));
    next.views_3d.push((
        scene.world,
        View3D {
            yaw: 4.,
            ..world::home()
        },
    ));
    let seen = scene.surfaces(&now, Some(&next));

    // A drawing: through the same map a brush would take.
    let map = |frame: &FrameView| {
        let view = frame.view_3d(scene.world).unwrap_or_else(world::home);
        drawing(&scene.arena, scene.world, sheet, &view, Some(frame)).unwrap()
    };
    let (from, to) = (map(&now), map(&next));
    for [x, y] in [[20_usize, 30_usize], [100, 20], [30, 110]] {
        let index = y * 128 + x;
        assert_eq!(ranks(seen.ids[index]), [(scene.id(sheet), 1.)]);
        let point = [x as f32 + 0.5, y as f32 + 0.5];
        let end = to.to_canvas(from.to_plane(point).unwrap()).unwrap();
        let moved = seen.motion[index];
        for axis in 0..2 {
            assert!((point[axis] + moved[axis] - end[axis]).abs() < 0.01);
        }
        assert!(moved[0].abs() > 1.);
    }

    // The front of the cube, a flat face the size of 0.3 at its depth.
    let camera = |frame: &FrameView| {
        let view = frame.view_3d(scene.world).unwrap_or_else(world::home);
        Camera::new(&view, scene.size, FRAME)
    };
    let (lens, after) = (camera(&now), camera(&next));
    let index = 64 * 128 + 66;
    assert_eq!(ranks(seen.ids[index]), [(scene.id(model), 1.)]);
    let depth = seen.depth[index];
    let across = |n: f32| n * 128. / (2. * (world::home().fov.to_radians() / 2.).tan());
    let scale = across(1.) / depth;
    let spot = [2.5 / scale, -0.5 / scale, lens.eye[2] - depth];
    let [x, y] = lens.project(spot).unwrap();
    assert!((x - 66.5).abs() < 0.01 && (y - 64.5).abs() < 0.01);
    let [x, y] = after
        .project([spot[0] + 0.2, spot[1] - 0.1, spot[2]])
        .unwrap();
    let moved = seen.motion[index];
    assert!((66.5 + moved[0] - x).abs() < 0.01, "{moved:?} {x}");
    assert!((64.5 + moved[1] - y).abs() < 0.01, "{moved:?} {y}");

    // Nothing moves, nothing is written.
    let rest = scene.surfaces(&now, Some(&now));
    assert!(rest.motion.iter().all(|moved| *moved == [0.; 2]));
}
