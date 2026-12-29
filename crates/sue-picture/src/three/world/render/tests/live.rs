//! The reference shot uses the native flat composite as a temporary raster.
//! It never shares the live gathering or effect-window code under test.

use super::*;
use crate::anim::motion::{Ease, fx};
use crate::brush::Tip;
use crate::composite::{self, RenderOptions};
use crate::{effects, vector};
use sue_core::{SueFile, Time, UndoStack};

mod bounds;

const SIZE: [u32; 2] = [137, 79];

fn line(y: f32) -> vector::Line {
    vector::figure_line(
        &[[10., y], [123., y]],
        Tip {
            size: 10.,
            ..Tip::default()
        },
        [[1., 0., 0.], [1.; 3]],
        true,
    )
}

fn vector(scene: &mut Scene, parent: Option<EntityId>, y: f32) -> EntityId {
    let (mut edit, id) = doc::add_vector_lines(
        &scene.arena,
        scene.picture,
        parent,
        "Horizon".into(),
        &[line(y)],
    )
    .unwrap();
    edit.apply(&mut scene.arena).unwrap();
    id
}

// Lettering owns the font engine. Use a deterministic glyph and the same
// native text property and raster it commits, independent of installed fonts.
fn text(scene: &mut Scene, parent: Option<EntityId>) -> EntityId {
    let [w, h] = scene.size;
    let mut tile = RasterTile2D::new(w, h, PixelFormat::Rgba8).unwrap();
    let pixels = tile.bytes_mut().unwrap().as_chunks_mut::<4>().0;
    for y in 27..53 {
        for x in 53..77 {
            if y < 34 || (61..69).contains(&x) {
                pixels[(y * w + x) as usize] = BLUE;
            }
        }
    }
    let layer = Entity::new("Title", tile)
        .with_class(doc::TEXT)
        .with_property("text.content", "T");
    let id = layer.id();
    doc::landed(&scene.arena, scene.picture, parent, layer)
        .apply(&mut scene.arena)
        .unwrap();
    id
}

fn folder(scene: &mut Scene, parent: Option<EntityId>) -> EntityId {
    let (mut edit, id) = doc::new_folder(&scene.arena, scene.picture, parent, false);
    edit.apply(&mut scene.arena).unwrap();
    id
}

fn attach(scene: &mut Scene, id: EntityId) {
    assert!(world::can_attach(
        &scene.arena,
        scene.picture,
        scene.world,
        id
    ));
    world::attach(&scene.arena, scene.picture, scene.world, id)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
}

fn flat(scene: &Scene, frame: &FrameView) -> RasterTile2D {
    composite::flatten_view(
        &scene.arena,
        scene.picture,
        RenderOptions::default(),
        Some(frame),
    )
    .unwrap()
}

fn same(expected: &RasterTile2D, actual: &RasterTile2D) {
    let a = expected.bytes().unwrap().as_chunks::<4>().0;
    let b = actual.bytes().unwrap().as_chunks::<4>().0;
    assert_eq!(a.len(), b.len());
    if let Some(i) = a.iter().zip(b).position(|(p, q)| p != q) {
        let w = expected.width() as usize;
        panic!(
            "Pixel ({}, {}) expected {:?}, got {:?}",
            i % w,
            i / w,
            a[i],
            b[i]
        );
    }
}

fn reopen(scene: &mut Scene) {
    let mut file = SueFile::new();
    file.set_arena(&scene.arena);
    scene.arena = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
}

#[test]
fn native_lines_and_words_survive_edit_history_detach_and_reopen() {
    let mut scene = Scene::new(SIZE);
    let ink = vector(&mut scene, None, 14.);
    let title = text(&mut scene, None);
    let frame = FrameView::default();
    let original = flat(&scene, &frame);
    assert!(pixel(&original, 70, 14)[3] > 0);
    assert_eq!(pixel(&original, 64, 40), BLUE);
    attach(&mut scene, ink);
    attach(&mut scene, title);
    same(&original, &scene.draw(world::home(), Some(&frame)));
    for id in [ink, title] {
        assert!(world::is_live_plane(&scene.arena, id));
        assert_eq!(world::member(&scene.arena, id), id);
        assert!(fx::target(&scene.arena, scene.picture, id));
        assert!(world::cels::convert(&scene.arena, scene.picture, scene.world, id).is_err());
    }

    let mut history = UndoStack::new();
    let relined = vector::relined(&mut scene.arena, ink, "Move horizon", |_| {
        Some(vec![line(63.)])
    })
    .unwrap();
    history.record(relined);
    let moved = scene.draw(world::home(), None);
    assert_eq!(pixel(&moved, 70, 14), [0; 4]);
    assert!(pixel(&moved, 70, 63)[3] > 0);
    let patch = doc::rewrite(&scene.arena, title, "Change title", |bytes, w, _| {
        for y in 27..34 {
            for x in 53..77 {
                if !(61..69).contains(&x) {
                    bytes.as_chunks_mut::<4>().0[(y * w + x) as usize] = [0; 4];
                }
            }
        }
    })
    .unwrap()
    .unwrap();
    history
        .apply(
            &mut scene.arena,
            doc::set(title, "text.content", "I").then(patch),
        )
        .unwrap();
    let revised = scene.draw(world::home(), None);
    assert_eq!(pixel(&revised, 55, 29), [0; 4]);
    assert_eq!(pixel(&moved, 55, 29), BLUE);
    history.undo(&mut scene.arena).unwrap();
    same(&moved, &scene.draw(world::home(), None));
    history.undo(&mut scene.arena).unwrap();
    same(&original, &scene.draw(world::home(), None));
    history.redo(&mut scene.arena).unwrap();
    history.redo(&mut scene.arena).unwrap();
    world::set_plane_facing(&scene.arena, scene.world, title, Some(true))
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    reopen(&mut scene);
    same(&revised, &scene.draw(world::home(), None));
    assert_eq!(world::plane_facing(&scene.arena, title), Some(true));
    assert_eq!(vector::layer_lines(&scene.arena, ink).len(), 1);
    assert_eq!(
        scene
            .arena
            .get_by_id(title)
            .unwrap()
            .property("text.content")
            .and_then(sue_core::Value::as_str),
        Some("I")
    );
    let mut release = world::detach(&scene.arena, scene.world, title).unwrap();
    release.apply(&mut scene.arena).unwrap();
    assert_eq!(world::owner(&scene.arena, title), None);
    same(&revised, &flat(&scene, &frame));
    release.revert(&mut scene.arena).unwrap();
    same(&revised, &scene.draw(world::home(), None));
}

fn stack(scene: &mut Scene) -> [EntityId; 4] {
    let root = folder(scene, None);
    let group = folder(scene, Some(root));
    let ink = vector(scene, Some(group), 38.);
    let title = text(scene, Some(group));
    doc::set(root, picture::BLEND, "normal")
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(group, picture::OPACITY, 0.78)
        .apply(&mut scene.arena)
        .unwrap();
    doc::new_mask(&scene.arena, root, |x, _| if x < 105 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    doc::new_mask(&scene.arena, group, |x, _| if x < 31 { 0. } else { 1. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    doc::new_mask(&scene.arena, title, |_, y| if y >= 32 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut scene.arena)
        .unwrap();
    [root, group, ink, title]
}

#[test]
fn folder_shares_placement_preserves_masks_and_opens_the_native_stack_for_editing() {
    let mut scene = Scene::new(SIZE);
    let [root, group, ink, title] = stack(&mut scene);
    let frame = FrameView::default();
    let original = flat(&scene, &frame);
    assert_eq!(pixel(&original, 18, 38), [0; 4]);
    assert_eq!(pixel(&original, 119, 38), [0; 4]);
    assert_eq!(pixel(&original, 64, 28), [0; 4]);
    assert!(pixel(&original, 64, 38)[3] > 0);
    attach(&mut scene, root);
    assert_eq!(
        world::members(&scene.arena, scene.picture, scene.world),
        [root]
    );
    for id in [root, group, ink, title] {
        assert!(world::is_live_plane(&scene.arena, id));
        assert_eq!(world::owner(&scene.arena, id), Some(scene.world));
        assert_eq!(world::member(&scene.arena, id), root);
        assert!(!world::can_attach(
            &scene.arena,
            scene.picture,
            scene.world,
            id
        ));
    }
    assert!(doc::raster(&scene.arena, root).is_none());
    same(&original, &scene.draw(world::home(), None));
    same(&original, &flat(&scene, &frame));
    let at = Placement {
        turn: [48., -7., 0.],
        scale: 0.78,
        ..Default::default()
    };
    scene.place(root, at);
    let tilted = flat(&scene, &frame);
    assert_ne!(tilted.bytes(), original.bytes());
    same(&tilted, &scene.draw(world::home(), None));
    let map = drawing(&scene.arena, scene.world, title, &world::home(), None).unwrap();
    let p = map.to_canvas([64.5, 38.5]).unwrap();
    let hit = pick(
        &scene.arena,
        scene.picture,
        scene.world,
        &world::home(),
        p,
        None,
        true,
    )
    .unwrap();
    assert_eq!(hit.id, root);
    assert!(!hit.blank);
    let uv = map.to_plane(p).unwrap();
    assert!((uv[0] - 64.5).abs() < 0.01 && (uv[1] - 38.5).abs() < 0.01);
    assert!(world::fit_plane(&scene.arena, scene.world, root, &world::home(), at).is_ok());
    for selected in [root, ink, title] {
        for guide in [false, true] {
            let view = FrameView {
                world_edit: Some(selected),
                world_guide: guide,
                ..Default::default()
            };
            same(&original, &flat(&scene, &view));
        }
    }
    reopen(&mut scene);
    assert_eq!(doc::folder_of(&scene.arena, title), Some(group));
    assert_eq!(world::member(&scene.arena, ink), root);
    assert!(doc::mask_of(&scene.arena, group).is_some());
    assert_eq!(Placement::of(scene.arena.get_by_id(root).unwrap()), at);
    same(&tilted, &flat(&scene, &frame));
    let mut release = world::detach(&scene.arena, scene.world, root).unwrap();
    release.apply(&mut scene.arena).unwrap();
    assert_eq!(world::member(&scene.arena, title), title);
    same(&original, &flat(&scene, &frame));
    release.revert(&mut scene.arena).unwrap();
    same(&tilted, &flat(&scene, &frame));
}

fn source_camera(art: &RasterTile2D, at: Placement) -> Scene {
    let mut scene = Scene::new(SIZE);
    let sheet = scene.plane([0; 4]);
    doc::raster_mut(&mut scene.arena, sheet)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .copy_from_slice(art.bytes().unwrap());
    scene.place(sheet, at);
    scene
}

fn split(scene: &Scene, camera: &View3D, frame: &FrameView) -> RasterTile2D {
    let shot = Shot::new(
        &scene.arena,
        scene.picture,
        scene.world,
        camera,
        scene.size,
        Some(frame),
        true,
    )
    .unwrap();
    let whole = paint(&shot, None, false).unwrap();
    let mut parts = None;
    let mut planes = super::super::coverage::PlaneBounds::default();
    for half in Window::full(scene.size).halves().unwrap() {
        for quarter in half.halves().unwrap() {
            paint_window(&shot, None, true, quarter, &mut parts, &mut planes).unwrap();
        }
    }
    same(&whole, &parts.unwrap());
    whole
}

#[test]
fn clipped_masked_artwork_matches_a_flat_reference_from_front_side_and_moving_camera() {
    let mut scene = Scene::new(SIZE);
    let [root, group, ink, title] = stack(&mut scene);
    doc::set(title, picture::CLIP, true)
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(title, picture::BLEND, BlendMode::Multiply.name())
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(ink, effects::BORDER, true)
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(ink, effects::BORDER_WIDTH, 3.25)
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(ink, effects::WATERCOLOR, true)
        .apply(&mut scene.arena)
        .unwrap();
    doc::set(group, effects::COLOR, true)
        .apply(&mut scene.arena)
        .unwrap();
    let mut frame = FrameView {
        opacities: vec![(title, 0.82), (root, 0.86)],
        moves: vec![
            (group, [1., 0., 0., 1., -2., 1.]),
            (title, [1., 0., 0., 1., 4., 0.]),
        ],
        ..Default::default()
    };
    let original = flat(&scene, &frame);
    let reference = source_camera(&original, Placement::default());
    attach(&mut scene, root);
    let front = scene.draw(world::home(), Some(&frame));
    same(&reference.draw(world::home(), None), &front);
    let at = Placement {
        turn: [12., -6., 0.],
        scale: 0.86,
        ..Default::default()
    };
    frame.world_placements.push((root, at));
    let reference = source_camera(&original, at);
    let mut export =
        FrameView::export_renderer(&scene.arena, scene.picture, RenderOptions::default());
    let mut first = None;
    for angle in [0., 74., 28., -32., 28., 0.] {
        let camera = View3D {
            yaw: angle,
            ..world::home()
        };
        frame.views_3d = vec![(scene.world, camera)];
        let expected = reference.draw(camera, None);
        let actual = split(&scene, &camera, &frame);
        same(&expected, &actual);
        same(&expected, &export(&frame).unwrap());
        same(&expected, &export(&frame).unwrap());
        if let Some(initial) = &first {
            if angle == 0. {
                same(initial, &actual);
            } else {
                assert_ne!(initial.bytes(), actual.bytes());
            }
        } else {
            first = Some(actual);
        }
    }
}

#[test]
fn child_and_folder_timeline_effects_cross_source_tiles_and_refresh_on_seek() {
    let mut scene = Scene::new(SIZE);
    let [root, group, _, title] = stack(&mut scene);
    let mut shadow = fx::Draft::default();
    shadow.add(fx::Kind::Shadow, Time::ZERO);
    shadow
        .stage_mut(0)
        .unwrap()
        .key(Time::ZERO, &[100., 21., 9., 0., 12., 40., 124.], Ease::Hold);
    let mut color = fx::Draft::default();
    color.add(fx::Kind::Color, Time::ZERO);
    color
        .stage_mut(0)
        .unwrap()
        .key(Time::ZERO, &[90., 0., 0.], Ease::Hold);
    let off = FrameView::default();
    let mut on = off.clone();
    on.preview_fx(title, color.sample(Time::ZERO));
    on.preview_fx(group, shadow.sample(Time::ZERO));
    let plain = flat(&scene, &off);
    let styled = flat(&scene, &on);
    assert_eq!(pixel(&plain, 85, 58), [0; 4]);
    assert!(pixel(&styled, 85, 58)[3] > 0);
    attach(&mut scene, root);
    let mut export =
        FrameView::export_renderer(&scene.arena, scene.picture, RenderOptions::default());
    for (frame, expected) in [
        (&off, &plain),
        (&on, &styled),
        (&on, &styled),
        (&off, &plain),
    ] {
        same(expected, &export(frame).unwrap());
        same(expected, &split(&scene, &world::home(), frame));
    }
}

#[test]
fn a_transparent_hole_picks_the_sheet_behind_the_folder() {
    let mut scene = Scene::new(SIZE);
    let rear = scene.plane(RED);
    scene.place(
        rear,
        Placement {
            position: [0., 0., -0.2],
            ..Default::default()
        },
    );
    let [root, _, _, _] = stack(&mut scene);
    attach(&mut scene, root);
    let camera = world::home();
    let find = |point| {
        pick(
            &scene.arena,
            scene.picture,
            scene.world,
            &camera,
            point,
            None,
            true,
        )
        .unwrap()
    };
    let front = find([64.5, 38.5]);
    let back = find([118.5, 38.5]);
    assert_eq!((front.id, back.id), (root, rear));
    assert!(!front.blank && !back.blank && front.depth < back.depth);
    assert_eq!(pixel(&scene.draw(camera, None), 118, 38), RED);
}

#[test]
fn cameras_and_separately_linked_layers_cannot_be_captured_as_folder_art() {
    let mut scene = Scene::new(SIZE);
    let [root, _, ink, _] = stack(&mut scene);
    let (mut create, second) = world::create(&scene.arena, scene.picture, None).unwrap();
    create.apply(&mut scene.arena).unwrap();
    attach(&mut scene, ink);
    for camera in [scene.world, second] {
        assert!(world::attach(&scene.arena, scene.picture, camera, root).is_err());
    }
    world::detach(&scene.arena, scene.world, ink)
        .unwrap()
        .apply(&mut scene.arena)
        .unwrap();
    let mut nest = doc::set_folder(&scene.arena, second, Some(root)).unwrap();
    nest.apply(&mut scene.arena).unwrap();
    assert!(!world::can_attach(
        &scene.arena,
        scene.picture,
        scene.world,
        root
    ));
    assert!(!world::can_attach(
        &scene.arena,
        scene.picture,
        second,
        root
    ));
    nest.revert(&mut scene.arena).unwrap();
    attach(&mut scene, root);
    // Moving a camera into an already linked subtree still cannot create
    // recursion. A camera never inherits another layer's owner.
    nest.apply(&mut scene.arena).unwrap();
    assert_eq!(world::owner(&scene.arena, second), None);
    assert!(pixel(&scene.draw(world::home(), None), 64, 38)[3] > 0);
}

#[test]
fn hidden_and_draft_through_folders_do_not_leak_into_a_live_shot() {
    let mut scene = Scene::new(SIZE);
    let [root, group, _, _] = stack(&mut scene);
    attach(&mut scene, root);
    let camera = world::home();
    let mut frame = FrameView::default();
    let front = scene.draw(camera, Some(&frame));
    assert!(pixel(&front, 64, 38)[3] > 0);
    frame.hidden.insert(group);
    assert_eq!(pixel(&scene.draw(camera, Some(&frame)), 64, 38), [0; 4]);
    frame.hidden.clear();
    doc::set(group, picture::DRAFT, true)
        .apply(&mut scene.arena)
        .unwrap();
    same(&front, &scene.draw(camera, Some(&frame)));
    let export = render(
        &scene.arena,
        scene.picture,
        scene.world,
        &camera,
        SIZE,
        Some(&frame),
        false,
    )
    .unwrap();
    assert_eq!(pixel(&export, 64, 38), [0; 4]);
}
