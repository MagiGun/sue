use super::*;
use crate::anim::{self, motion, setup};
use crate::camera;
use sue_core::txn::{SetProperty, SpawnEntity};
use sue_core::{
    CHILD, OrderKey, PixelFormat, RasterTile2D, Rate, Relation, ReversibleTransaction, Time,
};
use sue_model::class;

const SIZE: [u32; 2] = [8, 8];

// The old evaluation for these 2D shots. Read each linked row separately
// and use the public layer, folder, camera and pose queries as the oracle.
fn reference(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    frame: u32,
    onion: Option<&Onion>,
    cameras: bool,
) -> FrameView {
    let mut view = anim::view(sequence, frame, onion);
    for i in folders(sequence) {
        let track = &sequence.tracks[i];
        if let Some(folder) = track_folder(track) {
            let now = cel_at(track, sequence.rate, frame);
            for layer in doc::layers(arena, picture) {
                if doc::folder_of(arena, layer.id) == Some(folder) && Some(layer.id) != now {
                    view.hidden.insert(layer.id);
                }
            }
        }
    }
    let mut view = anim::cels::whole_folders(arena, picture, view);
    view.hidden.extend(
        setup::off_clip(sequence, frame)
            .into_iter()
            .filter(|&layer| setup::standalone_layer(arena, layer)),
    );
    let time = Time::from_frames(i64::from(frame), sequence.rate);
    if cameras {
        view.cameras = camera::views(arena, picture, Some(time), SIZE);
        view.opacities
            .extend(camera::opacities(arena, picture, time));
    }
    let mut view = anim::cels::whole_folders(arena, picture, view);
    for layer in doc::layers(arena, picture) {
        if let Some(pose) = motion::pose(arena, layer.id, time, SIZE) {
            if !pose.is_still() {
                view.moves.push((layer.id, pose.map()));
            }
            if let Some(opacity) = pose.opacity {
                view.opacities.push((layer.id, opacity));
            }
        }
    }
    view
}

// A timed group under a camera. Each animation row starts with a nested
// folder cel, leaves one drawing unkeyed, then goes blank and reuses a cel.
fn shot(rows: usize, drawings: u32) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let rate = Rate::new(23, 1);
    let length = drawings * 2 + 2;
    let mut sequence = Sequence::new(rate, anim::MIX_RATE);
    let camera = Entity::empty("Camera", class::FOLDER).with_property(camera::CAMERA, true);
    let lens = camera.id();
    let group = Entity::empty("Group", class::FOLDER);
    let root = group.id();
    let mut stack = vec![(camera, None), (group, Some(lens))];
    let mut ink = EntityId::NIL;
    for row in 0..rows {
        let name = format!("Animation {row}");
        let folder =
            Entity::empty(name.clone(), class::FOLDER).with_property(anim::ANIMATION, true);
        let id = folder.id();
        stack.push((folder, Some(root)));
        let mut keys = Vec::new();
        for n in 0..drawings {
            let tile = RasterTile2D::new(SIZE[0], SIZE[1], PixelFormat::Rgba8).unwrap();
            let paint = Entity::new(format!("Drawing {n}"), tile).with_class(class::LAYER);
            let cel = if n == 0 {
                ink = paint.id();
                let cel = Entity::empty("Cel", class::FOLDER);
                let outer = cel.id();
                let inner =
                    Entity::empty("Ink", class::FOLDER).with_property(picture::BLEND, "normal");
                let lines = inner.id();
                stack.extend([(cel, Some(id)), (inner, Some(outer)), (paint, Some(lines))]);
                outer
            } else {
                let direct = paint.id();
                stack.push((paint, Some(id)));
                direct
            };
            if n + 1 < drawings {
                keys.push((n * 2, Some(cel)));
            }
        }
        keys.push((length - 4, None));
        keys.push((length - 2, keys[0].1));
        sequence
            .tracks
            .push(anim::exposure_track(&name, id, rate, length, keys));
    }
    sequence
        .tracks
        .push(setup::layer_track("Group", root, rate, length - 1));
    // An old clip for a layer now in a cel must not cut off its exposure.
    sequence
        .tracks
        .push(setup::layer_track("Old", ink, rate, 1));
    let base = doc::layers(&arena, picture).pop().unwrap().order;
    let order = OrderKey::sequence(Some(&base), stack.len());
    for ((entity, parent), order) in stack.into_iter().zip(order.into_iter().rev()) {
        let id = entity.id();
        let mut spawn = SpawnEntity::new(entity)
            .with_relation(Relation::new(picture, CHILD, id).ordered(order));
        if let Some(parent) = parent {
            spawn = spawn.with_relation(Relation::new(parent, doc::MEMBER, id));
        }
        spawn.apply(&mut arena).unwrap();
    }
    doc::new_mask(&arena, ink, |x, _| if x < 4 { 0. } else { 1. })
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    for (frame, value) in [(0, 1.), (6, 0.25)] {
        let time = Time::from_frames(frame, rate);
        camera::key_value(
            &arena,
            lens,
            camera::OPACITY,
            time,
            value,
            motion::Ease::Linear,
        )
        .apply(&mut arena)
        .unwrap();
        motion::key(
            &arena,
            ink,
            time,
            &[(motion::POSITION_X, value), (motion::OPACITY, value)],
            motion::Ease::Linear,
        )
        .apply(&mut arena)
        .unwrap();
    }
    anim::set(picture, sequence, "Timing")
        .then(SetProperty::new(picture, anim::LENGTH, i64::from(length)))
        .apply(&mut arena)
        .unwrap();
    (arena, picture, ink)
}

#[test]
fn indexed_exposures_match_the_stack_with_nested_cels_and_ended_clips() {
    let (arena, picture, ink) = shot(1, 3);
    let sequence = anim::timeline(&arena, picture).unwrap();
    let folder = track_folder(&sequence.tracks[0]).unwrap();
    let cels = anim::cels(&arena, picture, folder);
    assert_eq!(cels.len(), 3);
    assert_eq!(
        cels.last().copied(),
        cel_at(&sequence.tracks[0], sequence.rate, 0)
    );
    let mask = doc::mask_of(&arena, ink).unwrap();
    let skin = Onion::default();
    for frame in 0..anim::length(&arena, picture) {
        for onion in [None, Some(&skin)] {
            for cameras in [true, false] {
                let view = anim::frame_view(&arena, picture, frame, onion, Some(cameras)).unwrap();
                assert_eq!(
                    view,
                    reference(&arena, picture, sequence, frame, onion, cameras)
                );
                assert!(!view.hidden.contains(&mask));
                assert!(view.hidden.contains(&cels[0]));
                assert_eq!(view.cameras.len(), usize::from(cameras));
                assert_eq!(view.opacities.last().map(|pair| pair.0), Some(ink));
                if onion.is_none() {
                    assert_eq!(view.hidden.contains(&ink), !matches!(frame, 0 | 1 | 6));
                }
            }
        }
    }
}

#[test]
fn rows_linked_to_the_same_folder_keep_their_individual_exclusions() {
    let (arena, picture, _) = shot(2, 4);
    let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
    let folder = track_folder(&sequence.tracks[0]).unwrap();
    let cel = cel_at(&sequence.tracks[0], sequence.rate, 0);
    sequence.tracks.push(anim::exposure_track(
        "Other",
        folder,
        sequence.rate,
        10,
        vec![(0, cel)],
    ));
    for frame in 0..10 {
        let got = setup::frame_on(&arena, picture, &sequence, frame, None, Some(true));
        assert_eq!(
            got,
            reference(&arena, picture, &sequence, frame, None, true)
        );
    }
}

#[test]
#[ignore = "frame evaluation timing, run with --ignored --nocapture"]
fn cel_stack_timing() {
    use sue_core::clock::Instant;
    let (arena, picture, _) = shot(10, 32);
    let sequence = anim::timeline(&arena, picture).unwrap();
    let length = anim::length(&arena, picture);
    let run = |indexed| {
        let start = Instant::now();
        let frames: Vec<_> = (0..length)
            .step_by(3)
            .chain([length - 1])
            .map(|frame| {
                if indexed {
                    anim::frame_view(&arena, picture, frame, None, Some(true)).unwrap()
                } else {
                    reference(&arena, picture, sequence, frame, None, true)
                }
            })
            .collect();
        (frames, start.elapsed())
    };
    let (before, old) = run(false);
    let (after, new) = run(true);
    assert!(before == after);
    println!(
        "320 drawings, 10 animation folders, {} identical frames. Layer scans {old:?}, indexed {new:?}",
        before.len()
    );
}
