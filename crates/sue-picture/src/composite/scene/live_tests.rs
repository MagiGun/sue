//! The retained camera, CPU canvas and fresh exports must agree after a
//! local pixel edit, a mask edit, a reparent and a change of frame.

use super::*;
use crate::composite::{self, Compositor};
use crate::doc;
use crate::three::world;
use sue_core::{ReversibleTransaction, UndoStack};
use sue_model::picture;

#[test]
fn live_folder_tracks_child_edits_and_membership_across_undo_and_redo() {
    let mut arena = Arena::new();
    let (mut make, page) = doc::create(&doc::NewPicture {
        width: 72,
        height: 36,
        paper: Some(sue_core::Color::srgb8(250, 250, 250)),
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let camera = |arena: &mut Arena| {
        let (mut make, id) = world::create(arena, page, None).unwrap();
        make.apply(arena).unwrap();
        id
    };
    let active = camera(&mut arena);
    let still = camera(&mut arena);
    let (mut make, root) = doc::new_folder(&arena, page, None, false);
    make.apply(&mut arena).unwrap();
    let (mut make, group) = doc::new_folder(&arena, page, Some(root), false);
    make.apply(&mut arena).unwrap();
    let (mut make, art) = doc::add_raster_layer(
        &arena,
        page,
        Some(group),
        "Banner".into(),
        Some([250, 50, 12, 255]),
    )
    .unwrap();
    make.apply(&mut arena).unwrap();
    let (mut make, mask) =
        doc::new_mask(&arena, group, |x, _| if x < 36 { 1. } else { 0. }).unwrap();
    make.apply(&mut arena).unwrap();
    world::attach(&arena, page, active, root)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut screen = Compositor::new(page);
    let mut cache = CameraRasters::default();
    let mut frame = FrameView::default();
    let mut held = None;
    let mut draw = |arena: &Arena, frame: &FrameView| {
        let layers = cache.gather(arena, page, RenderOptions::default(), Some(frame), None);
        let current = Arc::clone(&cache.0[&active]);
        if let Some(other) = &held {
            assert!(Arc::ptr_eq(other, &cache.0[&still]));
        } else {
            held = Some(Arc::clone(&cache.0[&still]));
        }
        let fresh = composite::render_view(
            arena,
            page,
            [0, 0, 72, 36],
            RenderOptions::default(),
            Some(frame),
        );
        assert!(composite::view::render_layers::<u8>(layers, [0, 0, 72, 36]) == fresh);
        screen.set_view(Some(frame.clone()));
        screen.sync(arena);
        assert!(screen.display().0 == fresh);
        current
    };
    let first = draw(&arena, &frame);
    assert!(Arc::ptr_eq(&first, &draw(&arena, &frame)));
    let mut history = UndoStack::new();
    let recolor = doc::rewrite(&arena, art, "Change ink", |bytes, _, _| {
        bytes[..4].copy_from_slice(&[0, 20, 240, 255]);
    })
    .unwrap()
    .unwrap();
    history.apply(&mut arena, recolor).unwrap();
    let second = draw(&arena, &frame);
    assert_ne!(first.pixels.bytes(), second.pixels.bytes());
    history.undo(&mut arena).unwrap();
    assert_eq!(first.pixels.bytes(), draw(&arena, &frame).pixels.bytes());
    history.redo(&mut arena).unwrap();
    assert_eq!(second.pixels.bytes(), draw(&arena, &frame).pixels.bytes());
    let hide = doc::rewrite(&arena, mask, "Mask", |bytes, _, _| bytes.fill(0))
        .unwrap()
        .unwrap();
    history.apply(&mut arena, hide).unwrap();
    let hidden = draw(&arena, &frame);
    assert!(hidden.pixels.bytes().unwrap().iter().all(|&byte| byte == 0));
    history.undo(&mut arena).unwrap();
    assert_eq!(second.pixels.bytes(), draw(&arena, &frame).pixels.bytes());
    // Only a relation changes. The child still belongs to the same
    // World and the order of the picture's layers remains identical.
    let order = picture::layers(&arena, page);
    let move_out = doc::set_folder(&arena, art, Some(root)).unwrap();
    history.apply(&mut arena, move_out).unwrap();
    assert_eq!(picture::layers(&arena, page), order);
    let unmasked = draw(&arena, &frame);
    assert_ne!(unmasked.pixels.bytes(), second.pixels.bytes());
    history.undo(&mut arena).unwrap();
    assert_eq!(second.pixels.bytes(), draw(&arena, &frame).pixels.bytes());
    frame.opacities.push((art, 0.28));
    frame.moves.push((group, [1., 0., 0., 1., -5., 0.]));
    let moving = draw(&arena, &frame);
    assert_ne!(moving.pixels.bytes(), second.pixels.bytes());
    assert!(Arc::ptr_eq(&moving, &draw(&arena, &frame)));
    frame.hidden.insert(art);
    assert_eq!(hidden.pixels.bytes(), draw(&arena, &frame).pixels.bytes());
    frame.hidden.clear();
    assert_eq!(moving.pixels.bytes(), draw(&arena, &frame).pixels.bytes());
}

#[test]
fn moving_the_camera_folder_or_its_drawing_updates_the_mask_on_a_held_frame() {
    for live in [false, true] {
        let mut arena = Arena::new();
        let (mut make, page) = doc::create(&doc::NewPicture {
            width: 64,
            height: 32,
            ..Default::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, camera) = world::create(&arena, page, None).unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, rig) = doc::new_folder(&arena, page, Some(camera), true);
        make.apply(&mut arena).unwrap();
        let (mut make, masked) = doc::new_folder(&arena, page, None, false);
        make.apply(&mut arena).unwrap();
        let (mut make, _) =
            doc::new_mask(&arena, masked, |x, _| if x < 32 { 1. } else { 0. }).unwrap();
        make.apply(&mut arena).unwrap();
        doc::set(masked, picture::OPACITY, 0.5)
            .apply(&mut arena)
            .unwrap();
        let (mut make, art) = doc::add_raster_layer(
            &arena,
            page,
            Some(masked),
            "Train sign".into(),
            Some([240, 60, 10, 255]),
        )
        .unwrap();
        make.apply(&mut arena).unwrap();
        let member = if live {
            let (mut make, sign) = doc::new_folder(&arena, page, Some(art), true);
            make.apply(&mut arena).unwrap();
            sign
        } else {
            art
        };
        world::attach(&arena, page, camera, member)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        // Shift the source so masking it in picture space gives a
        // different right edge from masking the projected drawing.
        let frame = FrameView {
            world_placements: vec![(
                member,
                three::Placement {
                    position: [0.75, 0., 0.],
                    ..Default::default()
                },
            )],
            ..Default::default()
        };
        let mut screen = Compositor::new(page);
        screen.set_view(Some(frame.clone()));
        let mut cache = CameraRasters::default();
        let order = picture::layers(&arena, page);
        let mut draw = |arena: &Arena| {
            assert_eq!(picture::layers(arena, page), order);
            let options = RenderOptions::default();
            let rect = [0, 0, 64, 32];
            let fresh = composite::render_view(arena, page, rect, options, Some(&frame));
            let layers = cache.gather(arena, page, options, Some(&frame), None);
            assert!(composite::view::render_layers::<u8>(layers, rect) == fresh);
            screen.sync(arena);
            assert!(screen.display().0 == fresh);
            (Arc::clone(&cache.0[&camera]), fresh)
        };
        let (first, before) = draw(&arena);
        assert!(Arc::ptr_eq(&first, &draw(&arena).0));
        let mut history = UndoStack::new();
        let change = if live {
            // The camera keeps its immediate parent. The outer mask
            // now affects the camera once, after projection.
            doc::set_folder(&arena, rig, Some(masked))
        } else {
            doc::set_folder(&arena, art, None)
        };
        history.apply(&mut arena, change.unwrap()).unwrap();
        let (second, after) = draw(&arena);
        assert!(!Arc::ptr_eq(&first, &second));
        assert!(before != after);
        assert!(Arc::ptr_eq(&second, &draw(&arena).0));
        history.undo(&mut arena).unwrap();
        assert!(before == draw(&arena).1);
        history.redo(&mut arena).unwrap();
        assert!(after == draw(&arena).1);
    }
}
