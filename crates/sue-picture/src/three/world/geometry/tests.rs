use super::*;
use crate::three::world;
use sue_core::txn::SetProperty;
use sue_core::{Entity, PixelFormat, RasterTile2D, ReversibleTransaction, SueFile};
use sue_model::class;

const SIZE: [u32; 2] = [160, 90];

fn scene() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let (mut make, world) = world::create(&arena, picture, None).unwrap();
    make.apply(&mut arena).unwrap();
    (arena, picture, world)
}

fn shot() -> View3D {
    View3D {
        yaw: -53.,
        pitch: 27.,
        pan: [1.3, -0.6],
        travel: 0.55,
        distance: 6.,
        fov: 52.,
        manga: 0.45,
        shrink: 3,
        ..world::home()
    }
}

fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.005, "{actual} != {expected}");
}

#[test]
fn facing_overrides_follow_or_ignore_the_world_and_undo_without_changing_placement() {
    let (mut arena, picture, world) = scene();
    let (mut add, id) = world::add_plane(&arena, picture, world).unwrap();
    add.apply(&mut arena).unwrap();
    let authored = Placement {
        turn: [71., -32., 110.],
        ..Placement::default()
    };
    world::place(&arena, world, id, &authored)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(world::plane_facing(&arena, id), None);
    world::set_facing(&arena, world, true)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(faces_camera(&arena, world, id));
    let mut fix = world::set_plane_facing(&arena, world, id, Some(false)).unwrap();
    fix.apply(&mut arena).unwrap();
    assert!(!faces_camera(&arena, world, id));
    assert!(world::facing(&arena, world));
    fix.revert(&mut arena).unwrap();
    assert_eq!(world::plane_facing(&arena, id), None);
    assert!(faces_camera(&arena, world, id));
    world::set_facing(&arena, world, false)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    world::set_plane_facing(&arena, world, id, Some(true))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let mut saved = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert!(faces_camera(&saved, world, id));
    let mut inherit = world::set_plane_facing(&saved, world, id, None).unwrap();
    inherit.apply(&mut saved).unwrap();
    assert_eq!(world::plane_facing(&saved, id), None);
    assert!(!faces_camera(&saved, world, id));
    inherit.revert(&mut saved).unwrap();
    assert!(faces_camera(&saved, world, id));
    assert_eq!(Placement::of(saved.get_by_id(id).unwrap()), authored);
    SetProperty::new(id, picture::LOCKED, true)
        .apply(&mut saved)
        .unwrap();
    assert!(world::set_plane_facing(&saved, world, id, None).is_err());
    assert!(world::set_plane_facing(&saved, world, world, Some(true)).is_err());
}

#[test]
fn animation_folders_use_the_canvas_and_models_never_inherit_drawing_rotations() {
    let (mut arena, picture, world) = scene();
    let folder = Entity::empty("Cels", class::FOLDER).with_property(crate::anim::ANIMATION, true);
    let id = folder.id();
    world::spawn(&arena, picture, world, folder)
        .apply(&mut arena)
        .unwrap();
    world::set_facing(&arena, world, true)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(faces_camera(&arena, world, id));
    let pose = Placement {
        turn: [68., -50., 38.],
        ..Placement::default()
    };
    let fitted = fit_plane(&arena, world, id, &shot(), pose).unwrap();
    close(fitted.yaw, 68.);
    close(fitted.pitch, 50.);
    let lens = camera(&fitted, SIZE);
    let edge = lens
        .project(face_viewer(&fitted, pose).apply([0., 1.5, 0.]))
        .unwrap();
    close(edge[1], 0.);
    world::set_plane_facing(&arena, world, id, Some(true))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let kept = fit_plane(&arena, world, id, &shot(), pose).unwrap();
    assert_eq!([kept.yaw, kept.pitch], [shot().yaw, shot().pitch]);
    let (mut add, model) = world::add_object(&arena, picture, world, 0).unwrap();
    add.apply(&mut arena).unwrap();
    assert!(!faces_camera(&arena, world, model));
    assert!(world::set_plane_facing(&arena, world, model, Some(true)).is_err());
    assert!(fit_plane(&arena, world, model, &shot(), pose).is_err());
}

#[test]
fn front_fit_centers_all_four_corners_of_a_rolled_offset_image_even_at_the_poles() {
    let (mut arena, picture, world) = scene();
    let tile = RasterTile2D::blank(44, 21, PixelFormat::Rgba8).unwrap();
    let layer = Entity::new("Cutout", tile)
        .with_class(class::IMAGE)
        .with_property(picture::X, 118_i64)
        .with_property(picture::Y, -7_i64);
    let id = layer.id();
    doc::landed(&arena, picture, None, layer)
        .apply(&mut arena)
        .unwrap();
    world::attach(&arena, picture, world, id)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let view = shot();
    for pitch in [41., -90., 90., 157.] {
        let at = Placement {
            position: [2.5, -1.5, -4.],
            turn: [64., pitch, 31.],
            scale: 1.8,
        };
        let fitted = fit_plane(&arena, world, id, &view, at).unwrap();
        assert_eq!([fitted.fov, fitted.manga], [view.fov, view.manga]);
        assert!(fitted.pitch.abs() <= 89.);
        let lens = camera(&fitted, SIZE);
        let normal = at.matrix().map(|row| row[2]);
        assert!(dot(lens.forward, normal) < -0.9998);
        let project = |x: f32, y: f32| {
            lens.project(at.apply([(x - 80.) / 30., (45. - y) / 30., 0.]))
                .unwrap()
        };
        let [cx, cy] = project(140., 3.5);
        close(cx, 80.);
        close(cy, 45.);
        let mut nearest = f32::INFINITY;
        for x in [118., 162.] {
            for y in [-7., 14.] {
                let [u, v] = project(x, y);
                nearest = nearest.min(u).min(160. - u).min(v).min(90. - v);
            }
        }
        close(nearest, 0.);
    }
    // The evaluated placement was supplied directly, not baked onto the image.
    assert!(Placement::of(arena.get_by_id(id).unwrap()).is_identity());
}

#[test]
fn tiny_offset_image_fills_the_short_axis_even_at_minimum_camera_distance() {
    let (mut arena, picture, world) = scene();
    let tile = RasterTile2D::from_bytes(4, 4, PixelFormat::Rgba8, vec![255; 64]).unwrap();
    let layer = Entity::new("Stamp", tile)
        .with_class(class::LAYER)
        .with_property(picture::X, 145_i64)
        .with_property(picture::Y, -3_i64);
    let id = layer.id();
    world::spawn(&arena, picture, world, layer)
        .apply(&mut arena)
        .unwrap();
    let at = Placement {
        position: [0.8, 1.2, -2.3],
        turn: [38., -27., 0.],
        scale: 1.1,
    };
    world::place(&arena, world, id, &at)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let view = fit_plane(&arena, world, id, &world::home(), at).unwrap();
    assert_eq!(view.distance, 0.5);
    let rendered = world::render(&arena, picture, world, &view, SIZE, None, true).unwrap();
    let alpha = |x: usize, y: usize| rendered.bytes().unwrap()[(y * 160 + x) * 4 + 3];
    assert_eq!(alpha(2, 45), 0);
    assert_eq!(alpha(80, 15), 255);
    assert_eq!(alpha(80, 75), 255);
    assert_eq!(alpha(157, 45), 0);
}

#[test]
fn new_planes_cover_the_current_shot_and_face_once_only_changes_rotation() {
    let (mut arena, picture, world) = scene();
    assert!(plane_in_view(&world::home()).is_identity());
    for view in [
        shot(),
        View3D {
            pitch: 89.,
            distance: 0.5,
            fov: 5.,
            ..shot()
        },
        View3D {
            distance: 30.,
            fov: 140.,
            ..shot()
        },
    ] {
        let (mut make, id) = world::add_plane_in_view(&arena, picture, world, &view).unwrap();
        make.apply(&mut arena).unwrap();
        let at = Placement::of(arena.get_by_id(id).unwrap());
        assert!(Placement::SCALES.contains(&at.scale));
        assert_eq!(world::plane_facing(&arena, id), None);
        let lens = camera(&view, SIZE);
        for [x, y] in [[0.5, 0.5], [159.5, 89.5], [60., 32.]] {
            let p = at.apply([(x - 80.) / 30., (45. - y) / 30., 0.]);
            let [u, v] = lens.project(p).unwrap();
            close(u, x);
            close(v, y);
        }
        let once = face_viewer(&world::home(), at);
        assert_eq!(once.position, at.position);
        assert_eq!(once.scale, at.scale);
        assert_eq!(once.turn, [0.; 3]);
        make.revert(&mut arena).unwrap();
        assert!(arena.get_by_id(id).is_err());
    }
}

#[test]
fn drag_uses_the_picked_depth_and_canvas_pixels_at_any_preview_scale() {
    let view = shot();
    let lens = camera(&view, SIZE);
    let at = Placement {
        position: [0.25, 0.5, -0.2],
        turn: [25., 35., 80.],
        scale: 1.7,
    };
    let delta = [15., -10.];
    for point in [[0.; 3], [0.45, -0.2, 0.6]] {
        let start = at.apply(point);
        let [x, y] = lens.project(start).unwrap();
        let depth = lens.see(start).1[2];
        let moved = move_at_depth(&view, SIZE, at, delta, depth).unwrap();
        if point == [0.; 3] {
            assert_eq!(move_in_view(&view, SIZE, at, delta), Some(moved));
        }
        assert_eq!(moved.turn, at.turn);
        assert_eq!(moved.scale, at.scale);
        let end = moved.apply(point);
        close(lens.see(end).1[2], depth);
        let [u, v] = lens.project(end).unwrap();
        close(u - x, delta[0]);
        close(v - y, delta[1]);
    }
    assert!(move_in_view(&view, [0, 1], at, delta).is_none());
    assert!(move_at_depth(&view, SIZE, at, delta, f32::NAN).is_none());
    assert!(move_at_depth(&view, SIZE, at, delta, 0.05).is_none());
    assert!(
        move_in_view(
            &view,
            SIZE,
            Placement {
                position: lens.eye,
                ..at
            },
            delta
        )
        .is_none()
    );
}

#[test]
fn frame_an_offscreen_animated_plane_across_the_half_turn() {
    let (mut arena, picture, world) = scene();
    let (mut edit, id) = world::add_plane(&arena, picture, world).unwrap();
    edit.apply(&mut arena).unwrap();
    let at = Placement {
        turn: [-179., 0., 0.],
        ..Default::default()
    };
    world::place(&arena, world, id, &at)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let view = View3D {
        yaw: 179.,
        ..world::home()
    };
    let frame = crate::composite::FrameView {
        moves: vec![(id, [1., 0., 0., 1., -240., 22.])],
        ..Default::default()
    };
    let fit = fit_at_frame(&arena, world, id, &view, at, Some(&frame)).unwrap();
    close(fit.yaw, 181.);
    let drawing = world::render::drawing(&arena, world, id, &fit, Some(&frame)).unwrap();
    let [x, y] = drawing.center().unwrap();
    close(x, 80.);
    close(y, 45.);
    for [x, y] in drawing.corners().unwrap() {
        assert!((-0.01..=160.01).contains(&x) && (-0.01..=90.01).contains(&y));
    }
    close(face_viewer(&view, at).turn[0], -181.);
}
