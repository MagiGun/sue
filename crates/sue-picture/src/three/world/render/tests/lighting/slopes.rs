use super::*;

fn sheet(scene: &mut Scene, color: [u8; 4], facing: bool, z: f32) -> EntityId {
    let id = scene.plane(color);
    scene.place(
        id,
        Placement {
            position: [0., 0., z],
            turn: if facing { [0.; 3] } else { [60., 0., 0.] },
            ..Default::default()
        },
    );
    world::set_plane_facing(&scene.arena, scene.world, id, Some(facing))
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    id
}

fn caster(scene: &mut Scene, facing: bool, z: f32) {
    let art = sheet(scene, [255, 255, 255, 128], facing, z);
    lighting::set_casts(&scene.arena, art, true)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
}

fn front(softness: f32) -> Light {
    Light {
        angle: 0.,
        softness,
        ..sun()
    }
}

#[test]
fn slanted_cels_shadow_only_the_sheet_behind_them() {
    for facing in [false, true] {
        let view = if facing {
            View3D {
                yaw: 60.,
                pitch: -19.,
                ..world::home()
            }
        } else {
            world::home()
        };
        for gap in [-0.024, 0.024] {
            let mut scene = Scene::new([128; 2]);
            let _ = sheet(&mut scene, WHITE, facing, 0.);
            caster(&mut scene, facing, gap);
            for softness in [0., 1.] {
                let tile = scene.draw(view, Some(&frame(&scene, front(softness))));
                // A rear cel cannot dim the white sheet. A half-opaque
                // front cel casts a half-shadow visible through its alpha.
                let expected = if gap < 0. { 255 } else { 191 };
                for row in 61..67 {
                    for col in 61..67 {
                        let [r, g, b, a] = pixel(&tile, col, row);
                        assert_eq!([g, b, a], [r, r, 255]);
                        assert!(
                            r.abs_diff(expected) <= 1,
                            "facing {facing}, gap {gap}, softness {softness}, pixel {col} {row} = {r}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn rear_art_cannot_shadow_a_parallel_tilted_model_across_windows() {
    let mut scene = Scene::new([256; 2]);
    let (mut add, plate) = world::add_object(&scene.arena, scene.picture, scene.world, 4).unwrap();
    add.apply(&mut scene.arena).unwrap();
    // The built-in model starts on the XZ plane. Turn it upright then
    // rotate it by the same angle as the sheet behind it.
    scene.place(
        plate,
        Placement {
            turn: [60., 90., 0.],
            ..Default::default()
        },
    );
    doc::set(plate, three::STYLE, 0_i64)
        .apply(&mut scene.arena)
        .unwrap();
    lighting::set_casts(&scene.arena, plate, false)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    caster(&mut scene, false, -0.024);
    let camera = world::home();
    let direct = scene.draw(
        camera,
        Some(&frame(
            &scene,
            Light {
                opacity: 0.,
                ..front(1.)
            },
        )),
    );
    let view = frame(&scene, front(1.));
    let mut shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &camera,
        scene.size,
        Some(&view),
        true,
    )
    .unwrap();
    let native = paint(&shot, None, false).unwrap();
    for y in 122..134 {
        for x in 122..134 {
            let reference = pixel(&direct, x, y);
            assert!(reference[0] > 90 && reference[3] == 255);
            assert_eq!(pixel(&native, x, y), reference);
        }
    }
    shot.limits.working = 40_000;
    shot.limits.retained = 12_000;
    let tiled = paint(&shot, None, true).unwrap();
    assert_eq!(native.bytes(), tiled.bytes());
}
