//! A held shot is invalidated only by the light or members of that shot.

use super::*;
use crate::{
    anim::{self, motion, setup},
    composite::{self, Compositor},
    doc,
    three::{
        Placement,
        world::{
            self,
            lighting::{self, Light},
        },
    },
};
use sue_core::{Rate, ReversibleTransaction, Time};

#[test]
fn light_and_caster_motion_refresh_only_the_affected_camera() {
    let mut arena = Arena::new();
    let (mut edit, page) = doc::create(&doc::NewPicture {
        width: 120,
        height: 120,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, camera) = world::create(&arena, page, None).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, other) = world::create(&arena, page, None).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, wall) = world::add_plane(&arena, page, camera).unwrap();
    edit.apply(&mut arena).unwrap();
    doc::raster_mut(&mut arena, wall)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .fill(255);
    let (mut edit, caster) = world::add_object(&arena, page, camera, 0).unwrap();
    edit.apply(&mut arena).unwrap();
    let start = Placement {
        position: [0., 0., 1.],
        scale: 0.16,
        ..Default::default()
    };
    let end = Placement {
        position: [-0.5, 0., 1.],
        ..start
    };
    world::place(&arena, camera, caster, &start)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    setup::create_timeline(&arena, page, 12, 24, &setup::Settings::named("Lighting"))
        .apply(&mut arena)
        .unwrap();
    let time = |n| Time::from_frames(n, Rate::new(12, 1));
    let light = Light {
        enabled: true,
        angle: 45.,
        elevation: 0.,
        opacity: 1.,
        softness: 0.,
        ambient: 0.,
        ..Default::default()
    };
    let finish = Light {
        angle: -45.,
        ..light
    };
    for (n, value) in [(0, light), (6, finish)] {
        lighting::key(&arena, camera, time(n), &value, motion::Ease::Linear)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    for (n, value) in [(6, start), (12, end)] {
        motion::key_placement(&arena, caster, time(n), &value, motion::Ease::Linear)
            .apply(&mut arena)
            .unwrap();
    }
    let mut cache = CameraRasters::default();
    let mut screen = Compositor::new(page);
    let mut held = None;
    let mut draw = |arena: &Arena, frame: &FrameView| {
        let layers = cache.gather(arena, page, RenderOptions::default(), Some(frame), None);
        let current = Arc::clone(&cache.0[&camera]);
        if let Some(previous) = &held {
            assert!(Arc::ptr_eq(previous, &cache.0[&other]));
        } else {
            held = Some(Arc::clone(&cache.0[&other]));
        }
        let rect = [0, 0, 120, 120];
        let fresh =
            composite::render_view(arena, page, rect, RenderOptions::default(), Some(frame));
        assert!(composite::view::render_layers::<u8>(layers, rect) == fresh);
        screen.set_view(Some(frame.clone()));
        screen.sync(arena);
        assert!(screen.display().0 == fresh);
        current
    };
    let frame = |n| anim::frame_view(&arena, page, n, None, Some(false)).unwrap();
    let first = draw(&arena, &frame(0));
    let turned = draw(&arena, &frame(6));
    let moved = draw(&arena, &frame(12));
    let color =
        |shot: &Kept, x: usize| shot.pixels.bytes().unwrap().as_chunks::<4>().0[60 * 120 + x];
    assert_eq!(color(&first, 20), [0, 0, 0, 255]);
    assert_eq!(color(&turned, 20), [255; 4]);
    assert_eq!(color(&turned, 100), [0, 0, 0, 255]);
    assert_eq!(color(&moved, 80), [0, 0, 0, 255]);
    assert_eq!(color(&moved, 100), [255; 4]);
    assert!(!Arc::ptr_eq(&first, &turned));
    assert!(!Arc::ptr_eq(&turned, &moved));
    assert!(Arc::ptr_eq(&moved, &draw(&arena, &frame(18))));
    let mut preview = frame(18);
    preview.world_lights.push((
        camera,
        Light {
            opacity: 0.,
            ..finish
        },
    ));
    let clear = draw(&arena, &preview);
    assert_eq!(color(&clear, 80), [255; 4]);
    assert!(!Arc::ptr_eq(&clear, &moved));
    assert!(Arc::ptr_eq(&clear, &draw(&arena, &preview)));
    assert_eq!(
        draw(&arena, &frame(18)).pixels.bytes(),
        moved.pixels.bytes()
    );
    let original = frame(18);
    let mut switch = lighting::set_casts(&arena, caster, false).unwrap();
    switch.apply(&mut arena).unwrap();
    assert_eq!(draw(&arena, &original).pixels.bytes(), clear.pixels.bytes());
    switch.revert(&mut arena).unwrap();
    assert_eq!(draw(&arena, &original).pixels.bytes(), moved.pixels.bytes());
}
