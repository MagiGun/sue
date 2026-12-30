use super::*;
use world::lighting::{self, Light};

mod slopes;

const WHITE: [u8; 4] = [255; 4];

fn sun() -> Light {
    Light {
        enabled: true,
        angle: 45.,
        elevation: 0.,
        opacity: 1.,
        softness: 0.,
        ambient: 0.,
        ..Light::default()
    }
}

fn frame(scene: &Scene, light: Light) -> FrameView {
    FrameView {
        world_lights: vec![(scene.world, light)],
        ..FrameView::default()
    }
}

pub(super) fn cube(scene: &mut Scene, position: [f32; 3], scale: f32) -> EntityId {
    let (mut edit, id) = world::add_object(&scene.arena, scene.picture, scene.world, 0).unwrap();
    edit.apply(&mut scene.arena).unwrap();
    scene.place(
        id,
        Placement {
            position,
            scale,
            ..Placement::default()
        },
    );
    id
}

fn wall() -> (Scene, EntityId, EntityId) {
    let mut scene = Scene::new([120; 2]);
    let wall = scene.plane(WHITE);
    let model = cube(&mut scene, [0., 0., 1.], 0.2);
    (scene, wall, model)
}

fn mapped(scene: &Scene, view: &FrameView) -> bool {
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &world::home(),
        scene.size,
        Some(view),
        true,
    )
    .unwrap();
    let _ = paint(&shot, None, true).unwrap();
    shot.shadows.get().and_then(Option::as_ref).is_some()
}

#[test]
fn shared_lighting_is_optional_and_ignores_a_disabled_preview() {
    let (mut scene, wall, model) = wall();
    let original = scene.draw(world::home(), None);
    let off = Light {
        enabled: false,
        angle: 160.,
        ..sun()
    };
    assert_eq!(
        Light::of(scene.arena.get_by_id(scene.world).unwrap()),
        Light::default()
    );
    assert!(lighting::casts(&scene.arena, model));
    assert!(!lighting::casts(&scene.arena, wall));
    assert!(lighting::receives(&scene.arena, wall));
    assert!(lighting::receives(&scene.arena, model));
    assert!(!mapped(&scene, &frame(&scene, off)));
    let direct = Light {
        angle: 0.,
        opacity: 0.,
        ..sun()
    };
    let mut edit = lighting::set(&scene.arena, scene.world, &direct).unwrap();
    edit.apply(&mut scene.arena).unwrap();
    let lit = scene.draw(world::home(), None);
    assert_ne!(pixel(&lit, 60, 60), pixel(&original, 60, 60));
    assert_eq!(pixel(&lit, 20, 60), WHITE);
    let mut view = frame(&scene, sun());
    assert!(mapped(&scene, &view));
    view.world_lights.push((scene.world, off));
    assert_eq!(
        scene.draw(world::home(), Some(&view)).bytes(),
        original.bytes()
    );
    edit.revert(&mut scene.arena).unwrap();
    assert_eq!(scene.draw(world::home(), None).bytes(), original.bytes());
}

#[test]
fn a_distant_fully_masked_model_cannot_change_a_nearby_contact_shadow() {
    let (mut scene, _, _) = wall();
    let view = frame(&scene, sun());
    let reference = scene.draw(world::home(), Some(&view));
    assert_ne!(pixel(&reference, 20, 60), WHITE);
    let remote = cube(&mut scene, [97., 0., 1.], 0.4);
    doc::new_mask(&scene.arena, remote, |_, _| 0.)
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    let second = scene.draw(world::home(), Some(&view));
    assert_eq!(second.bytes(), reference.bytes());
}

#[test]
fn transparent_art_receives_colored_shadow_only_where_painted() {
    let (mut scene, wall, model) = wall();
    let rgba = doc::raster_mut(&mut scene.arena, wall)
        .unwrap()
        .bytes_mut()
        .unwrap();
    let ink = [220, 160, 90, 129];
    let pixels = rgba.as_chunks_mut::<4>().0;
    pixels.fill(ink);
    pixels[60 * 120 + 12] = [255, 0, 255, 0];
    let light = Light {
        tint: [1., 0., 0.],
        ..sun()
    };
    let mut view = frame(&scene, light);
    // At Z=0, one world unit is 40 pixels. The ray from Z=1
    // travels one unit toward negative X at a 45 degree azimuth.
    let full = scene.draw(world::home(), Some(&view));
    assert_eq!(pixel(&full, 20, 60), [220, 0, 0, 129]);
    assert_eq!(pixel(&full, 12, 60), [0; 4]);
    assert_eq!(pixel(&full, 100, 60), ink);
    assert_eq!(
        pick(
            &scene.arena,
            scene.picture,
            scene.world,
            &world::home(),
            [20.5, 60.5],
            Some(&view),
            true
        )
        .unwrap()
        .id,
        wall
    );
    view.opacities.push((model, 0.5));
    let half = scene.draw(world::home(), Some(&view));
    assert_eq!(pixel(&half, 20, 60), [220, 80, 45, 129]);
    view.hidden.insert(model);
    assert_eq!(pixel(&scene.draw(world::home(), Some(&view)), 20, 60), ink);
    view.hidden.clear();
    doc::new_mask(&scene.arena, model, |_, _| 0.)
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    assert!(!mapped(&scene, &view));
    assert_eq!(pixel(&scene.draw(world::home(), Some(&view)), 20, 60), ink);
}

#[test]
fn tilted_receiver_and_translated_source_agree_across_split_windows() {
    let (mut scene, wall, model) = wall();
    scene.place(
        wall,
        Placement {
            turn: [30., 0., 0.],
            ..Placement::default()
        },
    );
    let mut view = frame(&scene, sun());
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &world::home(),
        scene.size,
        Some(&view),
        true,
    )
    .unwrap();
    let native = paint(&shot, None, false).unwrap();
    // On the turned plane z = -x tan(30). The center of the cast
    // is at x=-0.634, z=0.366, or column 32 after projection.
    assert_eq!(pixel(&native, 32, 60), [0, 0, 0, 255]);
    let map = shot.shadows.get().unwrap().as_ref().unwrap();
    let mut planes = super::super::coverage::PlaneBounds::default();
    let mut tiled = None;
    for half in Window::full(scene.size).halves().unwrap() {
        for quarter in half.halves().unwrap() {
            paint_window(&shot, None, true, quarter, &mut tiled, &mut planes).unwrap();
            assert!(std::ptr::eq(
                map,
                shot.shadows.get().unwrap().as_ref().unwrap()
            ));
        }
    }
    assert_eq!(native.bytes(), tiled.unwrap().bytes());
    drop(shot);
    view.world_placements.push((
        model,
        Placement {
            position: [1., 0., 1.],
            scale: 0.2,
            ..Default::default()
        },
    ));
    let moved = scene.draw(world::home(), Some(&view));
    assert_eq!(pixel(&moved, 32, 60), WHITE);
    assert_eq!(pixel(&moved, 60, 60), [0, 0, 0, 255]);
}

#[test]
fn model_blocks_another_model_and_a_closer_surface_stays_lit() {
    let mut scene = Scene::new([120; 2]);
    let back = cube(&mut scene, [0., 0., -0.5], 1.);
    let front = cube(&mut scene, [0., 0., 1.2], 0.13);
    let view = frame(&scene, sun());
    let direct = frame(
        &scene,
        Light {
            opacity: 0.,
            ..sun()
        },
    );
    let unblocked = scene.draw(world::home(), Some(&direct));
    let dark = scene.draw(world::home(), Some(&view));
    assert!(pixel(&unblocked, 28, 60)[0] > 100);
    assert_eq!(pixel(&dark, 28, 60), [0, 0, 0, 255]);
    assert_eq!(pixel(&dark, 60, 60), pixel(&unblocked, 60, 60));
    for (column, id) in [(28., back), (60., front)] {
        let hit = pick(
            &scene.arena,
            scene.picture,
            scene.world,
            &world::home(),
            [column + 0.5, 60.5],
            Some(&view),
            true,
        )
        .unwrap();
        assert_eq!(hit.id, id);
    }
    lighting::set_receives(&scene.arena, back, false)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    assert_eq!(
        scene.draw(world::home(), Some(&view)).bytes(),
        unblocked.bytes()
    );
    let closer = scene.plane(WHITE);
    scene.place(
        closer,
        Placement {
            position: [0., 0., 1.7],
            ..Default::default()
        },
    );
    assert_eq!(
        pixel(&scene.draw(world::home(), Some(&view)), 60, 60),
        WHITE
    );
}

#[test]
fn camera_near_clipping_does_not_erase_an_offscreen_caster() {
    let (scene, _, model) = wall();
    let mut view = frame(
        &scene,
        Light {
            angle: 14.,
            ..sun()
        },
    );
    for z in [3.9, 3.95, 4.3] {
        view.world_placements = vec![(
            model,
            Placement {
                position: [0.25, 0., z],
                scale: 0.1,
                ..Default::default()
            },
        )];
        let rendered = scene.draw(world::home(), Some(&view));
        let column = (60. + 40. * (0.25 - z * 14_f32.to_radians().tan())) as usize;
        assert_eq!(pixel(&rendered, column, 60), [0, 0, 0, 255]);
        assert_eq!(pixel(&rendered, 60, 60), WHITE);
    }
}

#[test]
fn no_depth_map_is_allocated_without_a_shadow_pair_or_direct_light() {
    let (mut scene, wall, caster) = wall();
    for light in [
        Light {
            enabled: false,
            ..sun()
        },
        Light {
            opacity: 0.,
            ..sun()
        },
        Light {
            intensity: 0.,
            ..sun()
        },
        Light {
            ambient: 1.,
            ..sun()
        },
        Light {
            tint: [1.; 3],
            ..sun()
        },
    ] {
        assert!(!mapped(&scene, &frame(&scene, light)));
    }
    let view = frame(&scene, sun());
    let mut receive = lighting::set_receives(&scene.arena, wall, false).unwrap();
    receive.apply(&mut scene.arena).unwrap();
    assert!(!mapped(&scene, &view));
    receive.revert(&mut scene.arena).unwrap();
    let mut cast = lighting::set_casts(&scene.arena, caster, false).unwrap();
    cast.apply(&mut scene.arena).unwrap();
    assert!(!mapped(&scene, &view));
    assert_eq!(
        pixel(&scene.draw(world::home(), Some(&view)), 20, 60),
        WHITE
    );
    cast.revert(&mut scene.arena).unwrap();
    assert!(mapped(&scene, &view));
}

#[test]
fn drawing_casts_only_its_visible_alpha_and_settings_follow_cel_conversion() {
    let mut scene = Scene::new([120; 2]);
    let wall = scene.plane(WHITE);
    let art = scene.plane([0; 4]);
    let pixels = doc::raster_mut(&mut scene.arena, art)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0;
    for y in 50..70 {
        pixels[y * 120 + 48..y * 120 + 56].fill([255, 0, 0, 128]);
        pixels[y * 120 + 64..y * 120 + 72].fill(RED);
    }
    scene.place(
        art,
        Placement {
            position: [0., 0., 1.],
            ..Default::default()
        },
    );
    let view = frame(&scene, sun());
    assert!(!mapped(&scene, &view));
    lighting::set_casts(&scene.arena, art, true)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    lighting::set_receives(&scene.arena, art, false)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    let cast = scene.draw(world::home(), Some(&view));
    let red = pixel(&cast, 12, 60);
    assert!(red[0].abs_diff(127) <= 1 && red[3] == 255);
    assert_eq!(pixel(&cast, 20, 60), WHITE);
    assert_eq!(pixel(&cast, 28, 60), [0, 0, 0, 255]);
    assert_eq!(pixel(&cast, 71, 60), RED);
    let (mut edit, folder, _) =
        world::cels::convert(&scene.arena, scene.picture, scene.world, art).unwrap();
    edit.apply(&mut scene.arena).unwrap();
    assert_eq!(world::member(&scene.arena, art), folder);
    assert!(lighting::casts(&scene.arena, art));
    assert!(lighting::casts(&scene.arena, folder));
    assert!(!lighting::receives(&scene.arena, folder));
    assert!(lighting::set_casts(&scene.arena, art, false).is_err());
    assert_eq!(scene.draw(world::home(), Some(&view)).bytes(), cast.bytes());
    edit.revert(&mut scene.arena).unwrap();
    let mut detach = world::detach(&scene.arena, scene.world, art).unwrap();
    detach.apply(&mut scene.arena).unwrap();
    assert!(!lighting::casts(&scene.arena, art));
    assert!(!lighting::member_editable(&scene.arena, art));
    assert!(lighting::set_receives(&scene.arena, art, true).is_err());
    assert!(!mapped(&scene, &view));
    detach.revert(&mut scene.arena).unwrap();
    assert_eq!(scene.draw(world::home(), Some(&view)).bytes(), cast.bytes());
    doc::new_mask(&scene.arena, art, |x, _| if x >= 60 { 0. } else { 1. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    let masked = scene.draw(world::home(), Some(&view));
    assert_eq!(pixel(&masked, 28, 60), WHITE);
    assert_eq!(pixel(&masked, 12, 60), red);
    assert!(lighting::receives(&scene.arena, wall));
}

#[test]
fn opt_in_live_folder_caster_follows_child_visibility_and_opacity() {
    let mut scene = Scene::new([120; 2]);
    scene.plane(WHITE);
    let (mut edit, folder) = doc::new_folder(&scene.arena, scene.picture, None, false);
    edit.apply(&mut scene.arena).unwrap();
    let mut tile = RasterTile2D::new(120, 120, PixelFormat::Rgba8).unwrap();
    for row in tile
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .as_chunks_mut::<120>()
        .0
        .iter_mut()
        .skip(50)
        .take(20)
    {
        row[50..70].fill(BLUE);
    }
    let label = Entity::new("Ink", tile)
        .with_class(doc::TEXT)
        .with_property("text.content", "Ink");
    let child = label.id();
    doc::landed(&scene.arena, scene.picture, Some(folder), label)
        .apply(&mut scene.arena)
        .unwrap();
    world::attach(&scene.arena, scene.picture, scene.world, folder)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    scene.place(
        folder,
        Placement {
            position: [0., 0., 1.],
            ..Default::default()
        },
    );
    lighting::set_casts(&scene.arena, folder, true)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    assert_eq!(world::member(&scene.arena, child), folder);
    assert!(lighting::casts(&scene.arena, child));
    let mut view = frame(&scene, sun());
    let sample = |view: &FrameView| pixel(&scene.draw(world::home(), Some(view)), 20, 60);
    assert_eq!(sample(&view), [0, 0, 0, 255]);
    view.opacities.push((child, 0.5));
    assert!(sample(&view)[0].abs_diff(128) <= 1);
    view.hidden.insert(child);
    assert_eq!(sample(&view), WHITE);
}

#[test]
fn camera_follow_changes_both_direction_and_projection_and_softness_filters_coverage() {
    let (mut scene, _, model) = wall();
    let hard = scene.draw(world::home(), Some(&frame(&scene, sun())));
    let soft = scene.draw(
        world::home(),
        Some(&frame(
            &scene,
            Light {
                softness: 1.,
                ..sun()
            },
        )),
    );
    assert_eq!(pixel(&hard, 4, 60), [0, 0, 0, 255]);
    assert!((1..255).contains(&pixel(&soft, 4, 60)[0]));
    assert_eq!(pixel(&soft, 20, 60), [0, 0, 0, 255]);
    let dim = scene.draw(
        world::home(),
        Some(&frame(
            &scene,
            Light {
                ambient: 0.5,
                ..sun()
            },
        )),
    );
    assert_eq!(pixel(&dim, 20, 60), [128, 128, 128, 255]);
    scene.place(
        model,
        Placement {
            position: [0., 0., 1.],
            scale: 0.08,
            ..Default::default()
        },
    );
    let camera = View3D {
        yaw: 45.,
        ..world::home()
    };
    let fixed = Light { angle: 0., ..sun() };
    let follow = Light {
        follow: 1.,
        ..fixed
    };
    assert_eq!(fixed.direction(camera.yaw), [0., 0., 1.]);
    assert_eq!(follow.direction(camera.yaw), sun().direction(0.));
    let steady = scene.draw(camera, Some(&frame(&scene, fixed)));
    let turned = scene.draw(camera, Some(&frame(&scene, follow)));
    assert_eq!(pixel(&steady, 60, 60), [0, 0, 0, 255]);
    assert_eq!(pixel(&turned, 60, 60), WHITE);
    let lens = Camera::new(&camera, scene.size, FRAME);
    let x = lens.project([-1., 0., 0.]).unwrap()[0] as usize;
    assert_eq!(pixel(&turned, x, 60), [0, 0, 0, 255]);
    assert_eq!(pixel(&steady, x, 60), WHITE);
}

#[test]
fn rejecting_a_camera_crop_keeps_its_shadow_on_a_visible_sheet() {
    let (mut scene, _, model) = wall();
    scene.place(
        model,
        Placement {
            position: [1.6, 0., 1.],
            scale: 0.1,
            ..Placement::default()
        },
    );
    let view = frame(&scene, sun());
    let setup = || {
        Shot::new(
            &scene.arena,
            scene.picture,
            scene.world,
            &world::home(),
            scene.size,
            Some(&view),
            true,
        )
        .unwrap()
    };
    let native = paint(&setup(), None, false).unwrap();
    // The cube projects past the right edge. Its shadow center lies
    // at x = 60 + 40 * (1.6 - 1) on the sheet.
    assert_eq!(pixel(&native, 84, 60), [0, 0, 0, 255]);
    let mut shot = setup();
    shot.limits.working = Window::full(scene.size).pixels() - 1;
    let planned = paint(&shot, None, true).unwrap();
    assert_eq!(shot.projected.borrow()[&model], None);
    assert!(shot.shadows.get().and_then(Option::as_ref).is_some());
    assert_eq!(planned.bytes(), native.bytes());
}
