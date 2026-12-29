//! Compare camera pixels with the ordinary straight-alpha layer stack.

use super::*;
use crate::composite::{self, RenderOptions};

fn mode(scene: &mut Scene, id: EntityId, blend: BlendMode) {
    doc::set(id, picture::BLEND, blend.name())
        .apply(&mut scene.arena)
        .unwrap();
}

// Let the regular compositor see the same layers, style, masks and frame.
// The now empty camera is transparent. Restore every link for the next draw.
fn flat(scene: &mut Scene, frame: &FrameView) -> RasterTile2D {
    let mut edits = Vec::new();
    for member in world::members(&scene.arena, scene.picture, scene.world) {
        let mut release = world::detach(&scene.arena, scene.world, member).unwrap();
        release.apply(&mut scene.arena).unwrap();
        edits.push(release);
    }
    let pixels = composite::flatten_view(
        &scene.arena,
        scene.picture,
        RenderOptions::default(),
        Some(frame),
    )
    .unwrap();
    for edit in edits.iter_mut().rev() {
        edit.revert(&mut scene.arena).unwrap();
    }
    pixels
}

fn same(expected: &RasterTile2D, actual: &RasterTile2D, what: &str) {
    assert_eq!(expected.width(), actual.width());
    assert_eq!(expected.height(), actual.height());
    let a = expected.bytes().unwrap().as_chunks::<4>().0;
    let b = actual.bytes().unwrap().as_chunks::<4>().0;
    if let Some(i) = a.iter().zip(b).position(|(a, b)| a != b) {
        let w = expected.width() as usize;
        panic!(
            "{what} at ({}, {}) expected {:?}, got {:?}",
            i % w,
            i / w,
            a[i],
            b[i]
        );
    }
}

// Compare all four channels, including the edges of the cropped passes.
fn windows(scene: &Scene, frame: &FrameView) -> RasterTile2D {
    let camera = world::home();
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        &camera,
        scene.size,
        Some(frame),
        true,
    )
    .unwrap();
    let native = paint(&shot, None, false).unwrap();
    same(&native, &scene.draw(camera, Some(frame)), "culled");
    let mut planes = super::super::coverage::PlaneBounds::default();
    let mut tiled = None;
    for half in Window::full(scene.size).halves().unwrap() {
        for quarter in half.halves().unwrap() {
            for eighth in quarter.halves().unwrap() {
                paint_window(&shot, None, true, eighth, &mut tiled, &mut planes).unwrap();
            }
        }
    }
    same(&native, &tiled.unwrap(), "window");
    native
}

#[test]
fn every_layer_mode_matches_flat_over_partial_alpha_with_masks_and_keyed_opacity() {
    let mut scene = Scene::new([131, 17]);
    scene.plane([61, 129, 194, 108]);
    let light = scene.plane([173, 42, 64, 152]);
    mode(&mut scene, light, BlendMode::AddGlow);
    doc::set(light, picture::OPACITY, 0.61)
        .apply(&mut scene.arena)
        .unwrap();
    let art = scene.plane([214, 77, 13, 198]);
    doc::set(art, picture::OPACITY, 0.23)
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(art, picture::X, 3_i64)
        .apply(&mut scene.arena)
        .unwrap();
    doc::new_mask(&scene.arena, art, |x, y| {
        ((29 * x + 71 * y) % 256) as f32 / 255.
    })
    .unwrap()
    .0
    .apply(&mut scene.arena)
    .unwrap();
    let frame = FrameView {
        opacities: vec![(art, 0.74)],
        ..Default::default()
    };
    for blend in BlendMode::ALL {
        mode(&mut scene, art, blend);
        let expected = flat(&mut scene, &frame);
        let actual = scene.draw(world::home(), Some(&frame));
        same(&expected, &actual, blend.name());
        assert!((1..255).contains(&pixel(&actual, 65, 8)[3]));
    }
}

#[test]
fn unrelated_blend_layers_leave_the_normal_path_unchanged() {
    let mut s = Scene::new([67, 35]);
    // The red channel lands on a rounding boundary. Switching the entire
    // scene to a different accumulation order would change this pixel.
    s.plane([204, 78, 91, 2]);
    s.plane([52, 148, 31, 10]);
    let frame = FrameView::default();
    let before = s.draw(world::home(), Some(&frame));
    let light = s.plane([97, 148, 69, 255]);
    mode(&mut s, light, BlendMode::Screen);
    s.place(
        light,
        Placement {
            position: [20., 0., 0.],
            ..Default::default()
        },
    );
    same(&before, &windows(&s, &frame), "off camera");
    s.place(light, Placement::default());
    doc::new_mask(&s.arena, light, |x, _| if x == 31 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut s.arena)
        .unwrap();
    let after = windows(&s, &frame);
    // Both rays visit the same visibility block.
    assert_eq!(pixel(&after, 30, 17), pixel(&before, 30, 17));
    assert_ne!(pixel(&after, 31, 17), pixel(&before, 31, 17));
}

#[test]
fn sparse_blends_keep_straight_color_at_zero_and_one_byte_of_coverage() {
    let mut s = Scene::new([67, 35]);
    let back = s.plane([255, 0, 255, 0]);
    let top = s.plane([0, 255, 0, 0]);
    let pixels = |arena: &mut Arena, id, x: usize, color| {
        doc::raster_mut(arena, id)
            .unwrap()
            .bytes_mut()
            .unwrap()
            .as_chunks_mut::<4>()
            .0[17 * 67 + x] = color;
    };
    pixels(&mut s.arena, back, 31, [19, 73, 119, 1]);
    pixels(&mut s.arena, back, 32, [119, 63, 31, 1]);
    pixels(&mut s.arena, top, 32, [93, 102, 201, 1]);
    pixels(&mut s.arena, top, 33, [93, 102, 201, 1]);
    pixels(&mut s.arena, top, 63, [73, 149, 39, 255]);
    pixels(&mut s.arena, top, 64, [73, 149, 39, 255]);
    doc::new_mask(&s.arena, top, |x, _| match x {
        63 => 0.,
        64 => 1. / 255.,
        _ => 1.,
    })
    .unwrap()
    .0
    .apply(&mut s.arena)
    .unwrap();
    let frame = FrameView::default();
    for blend in [
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Add,
        BlendMode::AddGlow,
    ] {
        mode(&mut s, top, blend);
        let expected = flat(&mut s, &frame);
        let actual = windows(&s, &frame);
        same(&expected, &actual, blend.name());
        assert_eq!(pixel(&actual, 31, 17), [19, 73, 119, 1]);
        assert_eq!(pixel(&actual, 32, 17)[3], 2);
        assert_eq!(pixel(&actual, 33, 17), [93, 102, 201, 1]);
        assert_eq!(pixel(&actual, 63, 17), [0; 4]);
        assert_eq!(pixel(&actual, 64, 17), [73, 149, 39, 1]);
        assert_eq!(pixel(&actual, 65, 17), [0; 4]);
    }
}

#[test]
fn minification_filters_clear_green_out_before_applying_add_glow_once() {
    let mut s = Scene::new([64; 2]);
    s.plane([77, 43, 152, 175]);
    let ink = s.plane(RED);
    mode(&mut s, ink, BlendMode::AddGlow);
    let bytes = doc::raster_mut(&mut s.arena, ink)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for texel in bytes.as_chunks_mut::<4>().0.iter_mut().skip(1).step_by(2) {
        *texel = [0, 255, 0, 0];
    }
    s.place(
        ink,
        Placement {
            scale: 0.25,
            ..Default::default()
        },
    );
    // Eight of sixteen taps carry red. The flat reference uses one red
    // texel at exactly half strength, without an intermediate alpha byte.
    let mut frame = FrameView {
        opacities: vec![(ink, 0.375)],
        ..Default::default()
    };
    let expected = flat(&mut s, &frame);
    frame.opacities[0].1 = 0.75;
    let actual = windows(&s, &frame);
    assert_eq!(pixel(&actual, 32, 32), pixel(&expected, 32, 32));
    assert_eq!(pixel(&actual, 32, 32), [185, 37, 130, 205]);
    assert_eq!(pixel(&actual, 23, 32), [77, 43, 152, 175]);
}

#[test]
fn opaque_blends_retain_the_backdrop_at_equal_depth_and_pick_the_top_layer() {
    let mut scene = Scene::new([65, 49]);
    scene.plane([113, 87, 32, 255]);
    let middle = scene.plane([49, 58, 101, 255]);
    mode(&mut scene, middle, BlendMode::Add);
    let top = scene.plane([211, 109, 87, 255]);
    doc::new_mask(&scene.arena, top, |x, _| if x == 31 { 0. } else { 1. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    let frame = FrameView::default();
    for blend in [
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Add,
        BlendMode::AddGlow,
    ] {
        mode(&mut scene, top, blend);
        let expected = flat(&mut scene, &frame);
        let actual = windows(&scene, &frame);
        same(&expected, &actual, blend.name());
        assert_eq!(pixel(&actual, 31, 20), [162, 145, 133, 255]);
        assert_ne!(pixel(&actual, 32, 20), [211, 109, 87, 255]);
        for (x, id) in [(31.5, middle), (32.5, top)] {
            let hit = pick(
                &scene.arena,
                scene.picture,
                scene.world,
                &world::home(),
                [x, 20.5],
                None,
                true,
            )
            .unwrap();
            assert_eq!(hit.id, id);
        }
    }
}

// All source colors are constant except the unturned sheet's mask. In
// the central region the two possible flat stacks give exact references.
fn crossing(tilted_on_top: bool) -> (Scene, FrameView) {
    let mut scene = Scene::new([129, 97]);
    let base = scene.plane([73, 102, 119, 97]);
    scene.place(
        base,
        Placement {
            position: [0., 0., -2.],
            scale: 2.,
            ..Default::default()
        },
    );
    let a = [211, 121, 34, 181];
    let b = [37, 173, 202, 209];
    let (fixed, tilted) = if tilted_on_top {
        (scene.plane(a), scene.plane(b))
    } else {
        let tilted = scene.plane(b);
        (scene.plane(a), tilted)
    };
    mode(&mut scene, fixed, BlendMode::Multiply);
    mode(&mut scene, tilted, BlendMode::Screen);
    doc::new_mask(&scene.arena, fixed, |x, y| match (x + 2 * y) % 7 {
        0 => 0.,
        1 | 2 => 0.43,
        _ => 1.,
    })
    .unwrap()
    .0
    .apply(&mut scene.arena)
    .unwrap();
    scene.place(
        tilted,
        Placement {
            turn: [37., 0., 0.],
            scale: 1.2,
            ..Default::default()
        },
    );
    let frame = FrameView {
        opacities: vec![(fixed, 0.87), (tilted, 0.69)],
        ..Default::default()
    };
    (scene, frame)
}

#[test]
fn crossing_translucent_sheets_switch_order_at_a_window_edge_and_keep_straight_alpha() {
    let (mut scene, frame) = crossing(true);
    let (mut reversed, other) = crossing(false);
    let left = flat(&mut scene, &frame);
    let right = flat(&mut reversed, &other);
    let actual = windows(&scene, &frame);
    let reversed = windows(&reversed, &other);
    assert_ne!(pixel(&left, 53, 48), pixel(&right, 53, 48));
    for y in 30..67 {
        for x in 40..89 {
            if x == 64 {
                continue;
            }
            let expected = pixel(if x < 64 { &left } else { &right }, x, y);
            assert!((1..255).contains(&expected[3]));
            assert_eq!(pixel(&actual, x, y), expected, "camera at {x}, {y}");
            assert_eq!(pixel(&reversed, x, y), expected, "reordered at {x}, {y}");
        }
    }
}

#[test]
fn a_masked_model_and_a_tilted_sheet_blend_in_both_depth_orders() {
    const SIZE: [u32; 2] = [193, 173];
    const INK: [u8; 4] = [217, 71, 121, 149];
    let mut scene = Scene::new(SIZE);
    let (mut add, cube) = world::add_object(&scene.arena, scene.picture, scene.world, 0).unwrap();
    add.apply(&mut scene.arena).unwrap();
    scene.place(
        cube,
        Placement {
            scale: 0.5,
            ..Default::default()
        },
    );
    let surface = scene.draw(world::home(), None);
    let sheet = scene.plane(INK);
    scene.place(
        sheet,
        Placement {
            position: [0., 0., 0.5],
            turn: [45., 0., 0.],
            scale: 1.,
        },
    );
    let style = |s: &mut Scene, model, art| {
        mode(s, model, BlendMode::Screen);
        mode(s, art, BlendMode::Multiply);
        doc::new_mask(&s.arena, model, |x, _| if x < 96 { 0.58 } else { 1. })
            .unwrap()
            .0
            .apply(&mut s.arena)
            .unwrap();
        FrameView {
            opacities: vec![(model, 0.75)],
            ..Default::default()
        }
    };
    let frame = style(&mut scene, cube, sheet);
    let actual = windows(&scene, &frame);
    for (x, front) in [(83, sheet), (110, cube)] {
        let at = [x as f32 + 0.5, 86.5];
        let picked = pick(
            &scene.arena,
            scene.picture,
            scene.world,
            &world::home(),
            at,
            Some(&frame),
            true,
        )
        .unwrap();
        assert_eq!(picked.id, front);
        assert_eq!(pixel(&surface, x, 86)[3], 255);
        // Give the flat compositor the already lit, unmasked model pass.
        let mut reference = Scene::new(SIZE);
        let lower = reference.plane(INK);
        let upper = reference.plane(INK);
        let (model, art) = if front == cube {
            (upper, lower)
        } else {
            (lower, upper)
        };
        *doc::raster_mut(&mut reference.arena, model).unwrap() = surface.clone();
        let view = style(&mut reference, model, art);
        let expected = flat(&mut reference, &view);
        assert_eq!(pixel(&actual, x, 86), pixel(&expected, x, 86));
        assert!((1..255).contains(&pixel(&actual, x, 86)[3]));
    }
}

#[test]
fn a_through_cel_track_keeps_the_drawing_mode_and_an_isolated_track_uses_its_own() {
    let mut s = Scene::new([97, 65]);
    s.plane([69, 115, 184, 105]);
    let cel = s.plane([222, 136, 65, 189]);
    let (mut edit, folder, _) = world::cels::convert(&s.arena, s.picture, s.world, cel).unwrap();
    edit.apply(&mut s.arena).unwrap();
    mode(&mut s, cel, BlendMode::Multiply);
    doc::new_mask(&s.arena, cel, |x, _| if x % 3 == 0 { 0.7 } else { 1. })
        .unwrap()
        .0
        .apply(&mut s.arena)
        .unwrap();
    doc::new_mask(&s.arena, folder, |x, _| if x < 48 { 0. } else { 0.6 })
        .unwrap()
        .0
        .apply(&mut s.arena)
        .unwrap();
    let mut frame = FrameView {
        opacities: vec![(cel, 0.75), (folder, 0.5)],
        ..Default::default()
    };
    let through = flat(&mut s, &frame);
    same(&through, &s.draw(world::home(), Some(&frame)), "cel");
    frame.blend_preview = Some((folder, BlendMode::AddGlow));
    let isolated = flat(&mut s, &frame);
    same(
        &isolated,
        &s.draw(world::home(), Some(&frame)),
        "track preview",
    );
    assert_ne!(pixel(&through, 48, 32), pixel(&isolated, 48, 32));
    assert_eq!(pixel(&isolated, 47, 32), [69, 115, 184, 105]);
    mode(&mut s, folder, BlendMode::AddGlow);
    frame.blend_preview = None;
    same(&isolated, &s.draw(world::home(), Some(&frame)), "track");
    frame.blend_preview = Some((folder, BlendMode::Through));
    same(&through, &s.draw(world::home(), Some(&frame)), "restore");
}

#[test]
fn a_shared_camera_folder_applies_its_mask_and_opacity_only_after_projection() {
    let mut s = Scene::new([65, 33]);
    let camera = s.world;
    let (mut insert, folder) = doc::new_folder(&s.arena, s.picture, Some(camera), true);
    insert.apply(&mut s.arena).unwrap();
    s.plane([87, 193, 71, 255]);
    let art = s.plane([181, 62, 105, 137]);
    mode(&mut s, art, BlendMode::Screen);
    assert_eq!(doc::folder_of(&s.arena, art), Some(folder));
    let raw = s.draw(world::home(), None);
    mode(&mut s, folder, BlendMode::Multiply);
    for id in [camera, folder] {
        doc::set(id, picture::OPACITY, 0.5)
            .apply(&mut s.arena)
            .unwrap();
    }
    doc::new_mask(&s.arena, folder, |x, _| if x < 32 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut s.arena)
        .unwrap();
    same(
        &raw,
        &s.draw(world::home(), None),
        "camera before outer style",
    );
    let output = composite::flatten(&s.arena, s.picture, RenderOptions::default()).unwrap();
    let [r, g, b, _] = pixel(&raw, 31, 16);
    assert_eq!(pixel(&output, 31, 16), [r, g, b, 64]);
    assert_eq!(pixel(&output, 32, 16), [0; 4]);
}
