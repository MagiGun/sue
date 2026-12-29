use super::{Camera, Cut, NEAR, segment};
use crate::composite::{FrameView, RenderOptions};
use crate::doc;
use crate::three::{self, Surface, Texture, View3D, Window, surface, world};
use std::sync::Arc;
use sue_core::{Arena, Entity, MeshBuffer3D, ReversibleTransaction};
use sue_model::{Geometry, PrimKind};

const FRAME: ([f32; 3], f32) = ([0.; 3], 2.);
const SIZE: [u32; 2] = [193, 177];
const MID: usize = 88 * 193 + 96;
const CENTER: [f32; 2] = [96.5, 88.5];
// The tip lies at zero camera depth. At the center ray the two bottom
// vertices each carry 1/18 of the weight, the tip carries 8/9.
const POINTS: [[f32; 3]; 3] = [[-0.25, -0.25, 1.], [0.25, -0.25, 1.], [0., 0.03125, 2.]];

fn view() -> View3D {
    View3D {
        yaw: 0.,
        pitch: 0.,
        distance: 2.,
        fov: 90.,
        style: 0,
        fast: true,
        ..View3D::default()
    }
}

fn mesh(points: [[f32; 3]; 3]) -> MeshBuffer3D {
    MeshBuffer3D::new(points.to_vec(), vec![0, 1, 2]).unwrap()
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-6, "{a} differs from {b}");
}

#[test]
fn crossing_either_way_keeps_the_visible_piece_and_only_that_piece() {
    let lens = Camera::new(&view(), SIZE, FRAME);
    assert!(lens.project(POINTS[2]).is_none());
    let two_behind = [
        [0., 0.03125, 1.],
        [-0.03125, -0.03125, 2.0625],
        [0.03125, -0.03125, 2.0625],
    ];
    for (points, depth) in [(POINTS, 1. / 9.), (two_behind, 0.46875)] {
        for positions in [points, [points[2], points[1], points[0]]] {
            let smooth = Surface::smooth(positions.to_vec(), vec![0, 1, 2]);
            let flat = three::render_framed(&mesh(positions), &view(), SIZE, Some(FRAME));
            let shaded = three::render_surface(&smooth, &view(), SIZE, FRAME);
            close(flat.depth[MID], depth);
            close(shaded.depth[MID], depth);
            for (i, &z) in flat.depth.iter().enumerate() {
                assert_eq!(z, shaded.depth[i]);
                assert!(z >= NEAR);
                if points == POINTS {
                    // This face projects to a rectangle. X/Z is between
                    // -1/4 and 1/4. Y/Z ends at the near intersection.
                    let x = (i % 193) as f32 + 0.5;
                    let y = (i / 193) as f32 + 0.5;
                    let u = (x - CENTER[0]) / lens.focal;
                    let v = (CENTER[1] - y) / lens.focal;
                    let inside = u.abs() <= 0.25 && (-0.25..=0.34375).contains(&v);
                    assert_eq!(z.is_finite(), inside, "({x}, {y})");
                    if inside {
                        close(z, 0.03125 / (v + 0.28125));
                    }
                }
            }
        }
    }
}

#[test]
fn fully_hidden_faces_and_their_guides_leave_both_buffers_clear() {
    for z in [1.97, 2., 2.25] {
        let points = POINTS.map(|[x, y, _]| [x, y, z]);
        let mut smooth = Surface::smooth(points.to_vec(), vec![0, 1, 2]);
        smooth.guides.push([points[0], points[2]]);
        for b in [
            three::render_framed(&mesh(points), &view(), SIZE, Some(FRAME)),
            three::render_surface(&smooth, &view(), SIZE, FRAME),
        ] {
            assert!(b.depth.iter().all(|z| *z == f32::INFINITY));
            let tile = three::draw(&b, &view()).unwrap();
            assert!(
                tile.bytes()
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| p[3] == 0)
            );
        }
    }
    assert!(segment([0.; 3], [0., 1., -1.]).is_none());
    // A triangle merely touching the plane at an edge has no area.
    assert!(Cut::new([[0., 0., NEAR], [1., 1., NEAR], [1., 0., -1.]]).is_none());
    assert!(Cut::new([[0.; 3], [0., 0., 1.], [f32::NAN; 3]]).is_none());
}

#[test]
fn clipped_vertices_keep_the_original_face_color_uv_normal_and_guide() {
    let mut surface = Surface::smooth(POINTS.to_vec(), vec![0, 1, 2]);
    surface.normals = vec![[0., 0., 1.], [0.6, 0., 0.8], [0., 0.6, 0.8]];
    surface.colors = vec![[1., 0.2, 0.1], [0.1, 1., 0.2], [0.2, 0.1, 1.]];
    surface.uvs = vec![[0.25, 0.25], [0.75, 0.25], [0.45, 0.75]];
    surface.textures = vec![
        Arc::new(Texture {
            size: [1, 1],
            rgba: vec![0; 4],
        }),
        Arc::new(Texture {
            size: [2, 2],
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        }),
    ];
    surface.skins = vec![1];
    surface.guides.push([[0., -0.25, 1.], POINTS[2]]);
    let b = three::render_surface(&surface, &view(), SIZE, FRAME);
    let mix = |a: f32, b: f32, c: f32| (a + b + 16. * c) / 18.;
    let uv = [0, 1].map(|k| mix(surface.uvs[0][k], surface.uvs[1][k], surface.uvs[2][k]));
    let texture = surface.textures[1].at(uv[0], uv[1]);
    let normal = three::normalized([mix(0., 0.6, 0.), mix(0., 0., 0.6), mix(1., 0.8, 0.8)]);
    close(b.depth[MID], 1. / 9.);
    close(b.cover[MID], 1.);
    assert!(b.guide[MID] > 0.95);
    for k in 0..3 {
        let color = mix(
            surface.colors[0][k],
            surface.colors[1][k],
            surface.colors[2][k],
        );
        close(b.color[MID][k], color * texture[k]);
        close(b.normal[MID][k], normal[k]);
    }
}

#[test]
fn opposite_windings_share_the_clipped_edge_through_pixel_centers() {
    let lens = Camera::new(&view(), SIZE, FRAME);
    let midpoint = [0., -0.25, 1.];
    let a = lens.see(midpoint).1;
    let b = lens.see(POINTS[2]).1;
    let [start, end] = segment(a, b).unwrap();
    assert_eq!(start, a);
    assert_eq!(end[2], NEAR);
    assert_eq!(segment(b, a), Some([end, start]));
    let points = vec![midpoint, POINTS[1], POINTS[2], POINTS[0]];
    let full = three::render_framed(&mesh(POINTS), &view(), SIZE, Some(FRAME));
    for indices in [vec![0, 1, 2, 0, 2, 3], vec![3, 2, 0, 2, 1, 0]] {
        let split = Surface::smooth(points.clone(), indices);
        let drawn = three::render_surface(&split, &view(), SIZE, FRAME);
        for (i, &z) in full.depth.iter().enumerate() {
            assert_eq!(drawn.covered(i), z.is_finite(), "pixel {i}");
            if z.is_finite() {
                close(z, drawn.depth[i]);
            }
        }
    }
}

#[test]
fn moving_the_fitted_camera_through_the_tip_is_continuous() {
    let mesh = mesh(POINTS);
    let surface = Surface::smooth(POINTS.to_vec(), vec![0, 1, 2]);
    for distance in [1.0499, 1.0501] {
        let camera = View3D { distance, ..view() };
        let lens = Camera::fitting(&mesh, &camera, SIZE);
        assert_eq!(lens.project(POINTS[2]).is_some(), distance > 1.05);
        let flat = three::render_buffers(&mesh, &camera, SIZE);
        let smooth = three::render_surface(&surface, &camera, SIZE, surface.frame());
        close(flat.depth[MID], distance);
        close(smooth.depth[MID], distance);
    }
}

#[test]
fn cropped_supersamples_use_the_same_rays_and_shading_as_a_full_camera() {
    let size = [321, 281];
    let camera = View3D {
        fov: 50.,
        fast: false,
        fog: 0.45,
        shadows: true,
        style: 2,
        line_width: 5.,
        ..view()
    };
    let area = Window {
        x: 100,
        y: 80,
        right: 221,
        bottom: 201,
    };
    let mut smooth = Surface::smooth(POINTS.to_vec(), vec![0, 1, 2]);
    smooth.guides.push([[0., -0.25, 1.], POINTS[2]]);
    smooth.colors = vec![[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    for flat in [true, false] {
        let draw = |window| {
            if flat {
                three::framed_window(&mesh(POINTS), &camera, size, Some(FRAME), window)
            } else {
                surface::coated_window(&smooth, &camera, size, FRAME, None, window)
            }
        };
        let full = draw(Window::full(size));
        let crop = draw(area);
        let first = three::draw(&full, &camera).unwrap();
        let second = three::draw(&crop, &camera).unwrap();
        for y in area.y + 56..area.bottom - 56 {
            for x in area.x + 56..area.right - 56 {
                let i = y * 321 + x;
                let j = (y - area.y) * area.grid()[0] as usize + x - area.x;
                assert!(full.covered(i));
                assert_eq!(full.depth[i], crop.depth[j]);
                assert_eq!(full.normal[i], crop.normal[j]);
                assert_eq!(full.light[i], crop.light[j]);
                assert_eq!(full.fog[i], crop.fog[j]);
                assert_eq!(
                    first.bytes().unwrap().as_chunks::<4>().0[i],
                    second.bytes().unwrap().as_chunks::<4>().0[j]
                );
            }
        }
    }
}

#[test]
fn world_pick_uses_the_same_clipped_depth_as_the_exported_model() {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let (mut add, world) = world::create(&arena, picture, None).unwrap();
    add.apply(&mut arena).unwrap();
    let mut geometry = Geometry::new();
    let points = POINTS.map(|p| geometry.add_point(p.map(f64::from)));
    geometry.add_prim(PrimKind::Polygon, &points).unwrap();
    let entity = Entity::empty("Triangle", sue_model::class::MODEL).with_ext(geometry);
    let model = entity.id();
    let camera = View3D {
        fast: false,
        ..view()
    };
    // The isolated layer fits this one-unit model into two camera
    // units. At distance one its tip lies on the eye.
    let fitted = View3D {
        distance: 1.,
        ..camera
    };
    let (mut add, layer) =
        three::new_layer_viewed(&arena, picture, None, "Triangle", entity, Some(fitted)).unwrap();
    add.apply(&mut arena).unwrap();
    let grabbed = three::scene::Grab::at(&arena, &[layer], CENTER).unwrap();
    assert_eq!(grabbed.layer(), layer);
    world::attach(&arena, picture, world, layer)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    for smooth in [false, true] {
        doc::set(model, crate::model3d::SMOOTH, smooth)
            .apply(&mut arena)
            .unwrap();
        let mut export = FrameView::export_renderer(
            &arena,
            picture,
            RenderOptions {
                paper: false,
                drafts: false,
            },
        );
        let frame = |lens| FrameView {
            views_3d: vec![(world, lens)],
            ..FrameView::default()
        };
        let visible = frame(camera);
        let shot = export(&visible).unwrap();
        let mut relit = visible.clone();
        relit.views_3d.push((
            layer,
            View3D {
                ambient: 1.,
                intensity: 0.,
                ..camera
            },
        ));
        let lit = export(&relit).unwrap();
        assert!(lit.bytes() != shot.bytes());
        assert!(lit.bytes() == export(&relit).unwrap().bytes());
        let hidden = frame(View3D {
            travel: 1.1,
            ..camera
        });
        assert!(
            export(&hidden)
                .unwrap()
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 0)
        );
        assert!(shot.bytes() == export(&visible).unwrap().bytes());
        let expected = if smooth {
            let surface = Surface::smooth(POINTS.to_vec(), vec![0, 1, 2]);
            three::render_surface(&surface, &camera, SIZE, FRAME)
        } else {
            three::render_framed(&mesh(POINTS), &camera, SIZE, Some(FRAME))
        };
        for y in [55, 60, 88, 105, 112] {
            let p = [CENTER[0], y as f32 + 0.5];
            let i = y * 193 + 96;
            let pick = world::render::pick(&arena, picture, world, &camera, p, None, false);
            assert_eq!(pick.is_some(), expected.covered(i));
            assert_eq!(shot.bytes().unwrap()[i * 4 + 3] > 0, expected.covered(i));
            if let Some(hit) = pick {
                assert_eq!(hit.id, layer);
                close(hit.depth, expected.depth[i]);
            }
        }
    }
}
