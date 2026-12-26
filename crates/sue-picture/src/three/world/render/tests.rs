use super::*;
use crate::three::world;
use sue_core::{Entity, ReversibleTransaction};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

struct Scene {
    arena: Arena,
    picture: EntityId,
    world: EntityId,
    size: [u32; 2],
}

impl Scene {
    fn new(size: [u32; 2]) -> Self {
        let mut arena = Arena::new();
        let (mut make, picture) = doc::create(&doc::NewPicture {
            width: size[0],
            height: size[1],
            paper: None,
            ..doc::NewPicture::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, world) = world::create(&arena, picture, None).unwrap();
        make.apply(&mut arena).unwrap();
        Self {
            arena,
            picture,
            world,
            size,
        }
    }

    fn plane(&mut self, color: [u8; 4]) -> EntityId {
        let (mut make, id) = world::add_plane(&self.arena, self.picture, self.world).unwrap();
        make.apply(&mut self.arena).unwrap();
        doc::raster_mut(&mut self.arena, id)
            .unwrap()
            .bytes_mut()
            .unwrap()
            .as_chunks_mut::<4>()
            .0
            .fill(color);
        id
    }

    fn place(&mut self, id: EntityId, at: Placement) {
        world::place(&self.arena, self.world, id, &at)
            .unwrap()
            .apply(&mut self.arena)
            .unwrap();
    }

    fn draw(&self, view: View3D, frame: Option<&FrameView>) -> RasterTile2D {
        render(
            &self.arena,
            self.picture,
            self.world,
            &view,
            self.size,
            frame,
            true,
        )
        .unwrap()
    }
}

fn pixel(tile: &RasterTile2D, x: usize, y: usize) -> [u8; 4] {
    tile.bytes().unwrap().as_chunks::<4>().0[y * tile.width() as usize + x]
}

#[test]
fn home_preserves_pixel_centers_alpha_and_native_layer_offsets() {
    let mut s = Scene::new([109, 87]);
    let source = [RED, [0, 70, 40, 9], BLUE, [32, 19, 0, 123]];
    let tile =
        RasterTile2D::from_bytes(2, 2, PixelFormat::Rgba8, source.as_flattened().to_vec()).unwrap();
    let layer = Entity::new("Small drawing", tile)
        .with_class(sue_model::class::LAYER)
        .with_property(picture::X, 107_i64)
        .with_property(picture::Y, 85_i64);
    let id = layer.id();
    doc::landed(&s.arena, s.picture, None, layer)
        .apply(&mut s.arena)
        .unwrap();
    world::attach(&s.arena, s.picture, s.world, id)
        .unwrap()
        .apply(&mut s.arena)
        .unwrap();
    let drawn = s.draw(world::home(), None);
    for (i, color) in source.into_iter().enumerate() {
        assert_eq!(pixel(&drawn, 107 + i % 2, 85 + i / 2), color);
    }
    assert_eq!(pixel(&drawn, 106, 86), [0; 4]);
    assert_eq!(pixel(&drawn, 108, 84), [0; 4]);
}

#[test]
fn transparent_colors_do_not_fringe_and_smaller_art_averages_thin_strokes() {
    let mut s = Scene::new([96; 2]);
    let id = s.plane(RED);
    let bytes = doc::raster_mut(&mut s.arena, id)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for p in bytes.as_chunks_mut::<4>().0.iter_mut().skip(1).step_by(2) {
        *p = [0, 255, 0, 0];
    }
    let moved = s.draw(
        View3D {
            pan: [0.5 / 32., 0.],
            ..world::home()
        },
        None,
    );
    let [r, g, b, a] = pixel(&moved, 48, 48);
    assert_eq!([r, g, b], [255, 0, 0]);
    assert!(a.abs_diff(128) <= 1);
    s.place(
        id,
        Placement {
            scale: 0.25,
            ..Placement::default()
        },
    );
    let small = s.draw(world::home(), None);
    assert_eq!(pixel(&small, 48, 48), [255, 0, 0, 128]);
    assert_eq!(pixel(&small, 24, 48), [0; 4]);
}

#[test]
fn equal_depth_uses_layer_order_masks_frame_opacity_and_visibility() {
    let mut s = Scene::new([48; 2]);
    let bottom = s.plane(BLUE);
    let top = s.plane(RED);
    doc::new_mask(&s.arena, top, |x, _| if x == 7 { 0. } else { 1. })
        .unwrap()
        .0
        .apply(&mut s.arena)
        .unwrap();
    let still = s.draw(world::home(), None);
    assert_eq!(pixel(&still, 7, 5), BLUE);
    assert_eq!(pixel(&still, 8, 5), RED);
    let mut frame = FrameView {
        opacities: vec![(top, 0.5)],
        ..FrameView::default()
    };
    assert_eq!(
        pixel(&s.draw(world::home(), Some(&frame)), 8, 5),
        [128, 0, 128, 255]
    );
    frame.hidden.insert(top);
    assert_eq!(pixel(&s.draw(world::home(), Some(&frame)), 8, 5), BLUE);
    s.arena
        .get_by_id_mut(bottom)
        .unwrap()
        .properties_mut()
        .set(picture::VISIBLE, false);
    assert_eq!(pixel(&s.draw(world::home(), Some(&frame)), 8, 5), [0; 4]);
}

#[test]
fn a_tilted_drawing_crosses_a_cube_in_the_same_frame() {
    let mut s = Scene::new([96; 2]);
    let (mut add, cube) = world::add_object(&s.arena, s.picture, s.world, 0).unwrap();
    add.apply(&mut s.arena).unwrap();
    s.place(
        cube,
        Placement {
            scale: 0.5,
            ..Placement::default()
        },
    );
    let alone = s.draw(world::home(), None);
    assert_eq!(pixel(&alone, 55, 48)[3], 255);
    assert_eq!(pixel(&alone, 80, 48), [0; 4]);
    let art = s.plane(RED);
    s.place(
        art,
        Placement {
            position: [0., 0., 0.5],
            turn: [45., 0., 0.],
            scale: 1.,
        },
    );
    let both = s.draw(world::home(), None);
    assert_eq!(
        pixel(&both, 40, 48),
        RED,
        "left of center the drawing is nearer"
    );
    assert_eq!(
        pixel(&both, 55, 48),
        pixel(&alone, 55, 48),
        "right of center the cube is nearer"
    );
    assert_eq!(
        pixel(&both, 71, 48),
        RED,
        "the drawing continues behind the cube"
    );
}

#[test]
fn a_fixed_plane_turns_edge_on_and_facing_restores_the_art_without_editing_it() {
    let mut s = Scene::new([96; 2]);
    let id = s.plane(RED);
    let at = Placement {
        turn: [90., 0., 0.],
        scale: 0.5,
        ..Placement::default()
    };
    s.place(id, at);
    let fixed = s.draw(world::home(), None);
    assert!(fixed.bytes().unwrap().iter().all(|&b| b == 0));
    let mut switch = world::set_facing(&s.arena, s.world, true).unwrap();
    switch.apply(&mut s.arena).unwrap();
    let orbit = s.draw(
        View3D {
            yaw: 57.,
            pitch: -32.,
            ..world::home()
        },
        None,
    );
    assert_eq!(pixel(&orbit, 30, 32), RED);
    assert_eq!(pixel(&orbit, 17, 32), [0; 4]);
    assert_eq!(Placement::of(s.arena.get_by_id(id).unwrap()), at);
    switch.revert(&mut s.arena).unwrap();
    assert_eq!(s.draw(world::home(), None), fixed);
}

#[test]
fn panning_moves_the_nearer_drawing_farther_and_preview_placement_is_temporary() {
    let mut s = Scene::new([120; 2]);
    let id = s.plane(RED);
    let move_by = |z| {
        let frame = FrameView {
            world_place: Some((
                id,
                Placement {
                    position: [0., 0., z],
                    scale: 0.2,
                    ..Placement::default()
                },
            )),
            ..FrameView::default()
        };
        let center = |pan| {
            let tile = s.draw(
                View3D {
                    pan: [pan, 0.],
                    ..world::home()
                },
                Some(&frame),
            );
            let xs = (0..120).filter(|&x| pixel(&tile, x, 60)[3] > 127);
            xs.clone().sum::<usize>() as f32 / xs.count() as f32
        };
        center(0.375) - center(0.)
    };
    assert!((move_by(1.) - 20.).abs() < 0.1);
    assert!((move_by(-1.) - 12.).abs() < 0.1);
    assert_eq!(
        Placement::of(s.arena.get_by_id(id).unwrap()),
        Placement::default()
    );
}

#[test]
fn a_model_keeps_local_placement_and_a_shared_world_scale() {
    let mut s = Scene::new([96; 2]);
    let model = crate::model3d::import(
        crate::model3d::sample::painted_gltf(false),
        "Square",
        "gltf",
        &|_| None,
    )
    .unwrap()
    .with_property(three::OBJECT_X, 0.25);
    let (mut make, id) = three::new_layer(&s.arena, s.picture, None, "Square", model).unwrap();
    make.apply(&mut s.arena).unwrap();
    world::attach(&s.arena, s.picture, s.world, id)
        .unwrap()
        .apply(&mut s.arena)
        .unwrap();
    s.place(
        id,
        Placement {
            position: [0.5, 0., 0.],
            scale: 0.5,
            ..Placement::default()
        },
    );
    let raster = s.draw(world::home(), None);
    // One unit square, scaled to half a unit. Its center is at (0.625, 0.25).
    assert_eq!(pixel(&raster, 68, 40)[3], 255);
    assert_eq!(pixel(&raster, 62, 40)[3], 255);
    assert_eq!(pixel(&raster, 74, 40)[3], 255);
    assert_eq!(pixel(&raster, 56, 40)[3], 0);
    assert_eq!(pixel(&raster, 80, 40)[3], 0);
    assert_eq!(pixel(&raster, 68, 52)[3], 0);
}

#[test]
fn model_buffers_are_bounded_and_preview_returns_the_canvas_size() {
    assert_eq!(model::shrink([1920, 1080], 1, 5), 1);
    assert_eq!(model::shrink([8000, 4000], 1, 0), 1);
    for count in [1, 10, 100] {
        let size = [20_000, 19_999];
        let step = model::shrink(size, 1, count);
        let pixels = size[0].div_ceil(step) as usize * size[1].div_ceil(step) as usize;
        assert!(pixels <= 2_500_000 && pixels * count <= 12_000_000);
    }
    let mut s = Scene::new([100, 94]);
    s.plane(BLUE);
    let preview = s.draw(
        View3D {
            shrink: 3,
            fast: true,
            ..world::home()
        },
        None,
    );
    assert_eq!([preview.width(), preview.height()], s.size);
    assert_eq!(pixel(&preview, 50, 47), BLUE);
    assert_eq!(pixel(&preview, 99, 93), BLUE);
}

#[test]
fn a_drawing_and_model_points_have_the_same_projection_and_depth() {
    let size = [320, 200];
    let view = View3D {
        yaw: 24.,
        pitch: -17.,
        pan: [0.3, 0.1],
        manga: 0.4,
        ..world::home()
    };
    let lens = Camera::new(&view, size, FRAME);
    let at = Placement {
        position: [0.2, -0.3, -0.4],
        turn: [-19., 12., 35.],
        scale: 0.7,
    };
    for facing in [false, true] {
        let projection = plane::Projection::new(&lens, size, &at, facing).unwrap();
        for [x, y] in [[-0.6, 0.4], [0.5, 0.1], [0., -0.5]] {
            let point = if facing {
                [0, 1, 2].map(|k| at.position[k] + at.scale * (x * lens.right[k] + y * lens.up[k]))
            } else {
                at.apply([x, y, 0.])
            };
            let pixel = lens.project(point).unwrap();
            let ([u, v], depth) = projection.project(pixel).unwrap();
            assert!((depth - lens.see(point).1[2]).abs() < 1e-4);
            assert!((u - (160. + x * 200. / 3.)).abs() < 0.001);
            assert!((v - (100. - y * 200. / 3.)).abs() < 0.001);
        }
    }
}

#[test]
fn world_space_keeps_layer_and_sub_color_without_baking_into_the_plane() {
    use crate::effects;
    use sue_core::{Color, txn::SetProperty};
    let mut scene = Scene::new([32, 24]);
    let id = scene.plane([255, 255, 255, 147]);
    let before = scene.draw(world::home(), None);
    let mut on = SetProperty::new(id, effects::COLOR, true);
    on.apply(&mut scene.arena).unwrap();
    SetProperty::new(id, effects::COLOR_VALUE, Color::srgb8(20, 51, 99))
        .apply(&mut scene.arena)
        .unwrap();
    assert_eq!(
        pixel(&scene.draw(world::home(), None), 10, 9),
        [20, 51, 99, 147]
    );
    SetProperty::new(id, effects::COLOR_SUB, Color::srgb8(255, 230, 160))
        .apply(&mut scene.arena)
        .unwrap();
    assert_eq!(
        pixel(&scene.draw(world::home(), None), 10, 9),
        [255, 230, 160, 147]
    );
    on.revert(&mut scene.arena).unwrap();
    assert!(scene.draw(world::home(), None) == before);
}

#[test]
fn world_space_guide_aligns_with_a_turned_plane_and_stays_out_of_output() {
    let mut scene = Scene::new([128, 96]);
    let back = scene.plane(BLUE);
    let front = scene.plane(RED);
    let at = Placement {
        position: [0.18, 0., 0.5],
        turn: [24., 15., -7.],
        scale: 0.84,
    };
    scene.place(front, at);
    scene.place(
        back,
        Placement {
            position: [0., 0., -1.],
            scale: 2.,
            ..Placement::default()
        },
    );
    let edit = FrameView {
        world_edit: Some(front),
        world_guide: true,
        ..Default::default()
    };
    for yaw in [-16., 0., 21.] {
        let view = View3D {
            yaw,
            pitch: 6.,
            pan: [0.15, -0.03],
            ..world::home()
        };
        let camera = Camera::new(&view, scene.size, FRAME);
        for facing in [false, true] {
            let projection = plane::Projection::new(&camera, scene.size, &at, facing).unwrap();
            for uv in [[16.5, 22.5], [48.5, 32.5], [105.5, 78.5]] {
                let screen = projection.screen(uv).unwrap();
                let (again, _) = projection.project(screen).unwrap();
                assert!((again[0] - uv[0]).abs().max((again[1] - uv[1]).abs()) < 0.001);
            }
        }
        let before = scene.draw(view, None);
        assert_eq!(
            pixel(&scene.draw(view, Some(&edit)), 64, 48),
            [0, 0, 255, 82]
        );
        assert!(before == scene.draw(view, None));
        assert_eq!(pixel(&before, 64, 48), RED);
    }
}
