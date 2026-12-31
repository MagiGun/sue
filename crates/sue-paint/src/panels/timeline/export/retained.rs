//! A moving caption over a World Space cel held by an actor.

use super::{Frames, RenderOptions, composite, cropped};
use crate::{
    anim::{self, motion},
    doc,
    three::{Placement, View3D, world},
};
use sue_core::{Arena, ReversibleTransaction, Time};

#[test]
fn overlay_seeks_and_camera_changes_match_fresh_transparent_and_cropped_frames() {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: 96,
        height: 72,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let (mut make, camera) = world::create(&arena, picture, None).unwrap();
    make.apply(&mut arena).unwrap();
    let (mut make, actor) =
        world::add_object(&arena, picture, camera, world::DRAWING_FIGURE).unwrap();
    make.apply(&mut arena).unwrap();
    let start = Placement {
        position: [0., -0.85, 0.],
        ..Placement::default()
    };
    world::place(&arena, camera, actor, &start)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let (mut make, plane) = world::add_plane(&arena, picture, camera).unwrap();
    make.apply(&mut arena).unwrap();
    let size = Placement {
        scale: 0.45,
        ..Placement::default()
    };
    world::place(&arena, camera, plane, &size)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let (mut make, overlay) =
        doc::add_raster_layer(&arena, picture, Some(camera), "Caption".into(), None).unwrap();
    make.apply(&mut arena).unwrap();
    let pixels = doc::raster_mut(&mut arena, overlay)
        .unwrap()
        .bytes_mut()
        .unwrap();
    pixels.as_chunks_mut::<4>().0[6 * 96 + 5..6 * 96 + 14].fill([35, 113, 231, 255]);
    let (mut wrap, folder, _) = world::cels::convert(&arena, picture, camera, plane).unwrap();
    wrap.apply(&mut arena).unwrap();
    let (mut add, next, _) = world::cels::new_cel(&arena, picture, camera, folder, 4).unwrap();
    add.apply(&mut arena).unwrap();
    for (cel, color) in [(plane, [205, 23, 77, 192]), (next, [35, 190, 78, 212])] {
        doc::raster_mut(&mut arena, cel)
            .unwrap()
            .bytes_mut()
            .unwrap()
            .as_chunks_mut::<4>()
            .0
            .fill(color);
    }
    doc::new_mask(&arena, plane, |x, _| if x < 35 { 0. } else { 1. })
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    let hand = world::Parent {
        member: actor,
        joint: Some(10),
    };
    world::snap(&arena, camera, folder, hand, None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    doc::set(actor, sue_model::picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    let sequence = anim::timeline(&arena, picture).unwrap().clone();
    let time = |frame| Time::from_frames(frame, sequence.rate);
    for (frame, yaw) in [(0, 0.), (4, 0.), (8, 28.)] {
        let view = View3D {
            yaw,
            ..world::home()
        };
        motion::key_camera(&arena, camera, time(frame), &view, motion::Ease::Linear)
            .apply(&mut arena)
            .unwrap();
    }
    for frame in [0, 9] {
        let mut at = motion::Pose::still([96, 72]);
        at.position[0] = frame as f32 * 3.;
        motion::key_pose(&arena, overlay, time(frame), &at, motion::Ease::Linear)
            .apply(&mut arena)
            .unwrap();
    }
    let frames = Frames {
        arena: arena.into(),
        picture,
        frames: 0..10,
        camera: true,
        output: Some([-2, 1, 92, 67]),
        sequence,
        after: Vec::new(),
    };

    let first = frames.view(0).unwrap();
    assert_eq!(
        first.view_3d(camera),
        frames.view(3).unwrap().view_3d(camera)
    );
    assert_ne!(
        first.view_3d(camera),
        frames.view(8).unwrap().view_3d(camera)
    );
    assert!(first.hidden.contains(&next) && frames.view(4).unwrap().hidden.contains(&plane));
    let mut faded = first.clone();
    faded.opacities.push((folder, 0.33));
    let mut moved = first.clone();
    let walking = Placement {
        position: [0.46, -0.85, 0.],
        ..start
    };
    moved.world_placements.push((actor, walking));
    let hidden = first.clone().hiding([folder]);
    for (area, paper) in [(None, false), (frames.output, true)] {
        let mut render = frames.renderer(area, paper);
        let mut check = |view: &composite::FrameView| {
            let options = RenderOptions {
                paper,
                drafts: false,
            };
            let fresh =
                composite::flatten_view(&frames.arena, picture, options, Some(view)).unwrap();
            let expected = match area {
                Some(rect) => cropped(&fresh, rect).unwrap(),
                None => fresh,
            };
            let got = render(view).unwrap();
            assert_eq!(
                [got.width(), got.height()],
                [expected.width(), expected.height()]
            );
            assert!(got.bytes().unwrap() == expected.bytes().unwrap());
            got
        };
        let base = check(&first);
        for view in [&faded, &moved, &hidden] {
            assert!(check(view) != base);
            assert!(check(&first) == base);
        }
        assert!(check(&frames.view(1).unwrap()) != base);
        for index in (0..10).chain([7, 1, 9, 0, 3, 5, 4, 8, 2]) {
            check(&frames.view(index).unwrap());
        }
    }
}
