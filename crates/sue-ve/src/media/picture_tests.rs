use super::*;
use crate::export::Renderer;
use sue_core::{Entity, Rate, ReversibleTransaction};
use sue_picture::{anim, anim::motion, composite, doc, three};

const SIZE: (u32, u32) = (96, 64);

fn at(frame: i64) -> Time {
    Time::from_frames(frame, Rate::FPS_24)
}

fn scene() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: SIZE.0,
        height: SIZE.1,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let model = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
    let (mut insert, layer) = three::new_layer(&arena, picture, None, "Model", model).unwrap();
    insert.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 24, 24)
        .apply(&mut arena)
        .unwrap();
    let view = three::View3D {
        yaw: 80.,
        pitch: -10.,
        ..three::View3D::default()
    };
    motion::key_camera(&arena, layer, at(12), &view, motion::Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    (arena, picture, layer)
}

#[test]
fn a_picture_clip_exports_the_same_camera_frames_as_paint() {
    let (mut arena, picture, _) = scene();
    let mut sequence = model::empty_sequence(SIZE.0, SIZE.1, Rate::FPS_24, 1, 0);
    let mut clip = sue_model::Clip::new(picture, Time::ZERO, at(24));
    clip.id = sequence.alloc_id();
    sequence.tracks[0].insert(clip);
    let edit = Entity::empty("Edit", sue_model::class::SEQUENCE).with_ext(sequence);
    let id = edit.id();
    sue_core::txn::SpawnEntity::new(edit)
        .apply(&mut arena)
        .unwrap();
    let mut export = Renderer::new(arena, id, SIZE, false).unwrap();
    let first = export.frame(at(0));
    for index in [6, 12, 18, 0] {
        let rendered = export.frame(at(index));
        let view = anim::frame_view(export.arena(), picture, index as u32, None, None).unwrap();
        let expected =
            composite::flatten_view(export.arena(), picture, Default::default(), Some(&view))
                .unwrap();
        assert!(rendered == expected.bytes().unwrap(), "frame {index}");
        assert_eq!(rendered == first, index == 0);
    }
}

fn monitor(hub: &mut MediaHub, arena: &Arena, id: EntityId, index: i64) -> Arc<VideoFrame> {
    for _ in 0..500 {
        hub.poll();
        if let Some(found) = hub
            .frame(
                arena,
                id,
                &SourceKind::Picture,
                at(index),
                SIZE,
                Quality::Full,
                Need::Exact,
            )
            .filter(|found| found.exact)
        {
            return found.frame;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the requested picture frame did not arrive");
}

#[test]
fn the_monitor_follows_camera_and_model_edits_but_reuses_unrelated_frames() {
    let (mut arena, picture, layer) = scene();
    let mut hub = MediaHub::new(64);
    let shown = monitor(&mut hub, &arena, picture, 12);
    let start = monitor(&mut hub, &arena, picture, 0);
    assert!(shown.rgba() != start.rgba());
    let snapshot = Arc::clone(&hub.snapshots[&picture].arena);
    let (mut unrelated, _) = doc::create(&doc::NewPicture {
        width: 8,
        height: 8,
        ..Default::default()
    })
    .unwrap();
    unrelated.apply(&mut arena).unwrap();
    assert!(Arc::ptr_eq(&shown, &monitor(&mut hub, &arena, picture, 12)));
    assert!(Arc::ptr_eq(&snapshot, &hub.snapshots[&picture].arena));

    let view = three::View3D {
        pan: [1., 0.],
        ..three::View3D::default()
    };
    let mut change = motion::key_camera(&arena, layer, at(12), &view, motion::Ease::Linear);
    change.apply(&mut arena).unwrap();
    let moved = monitor(&mut hub, &arena, picture, 12);
    assert!(moved.rgba() != shown.rgba());
    assert!(monitor(&mut hub, &arena, picture, 0).rgba() == start.rgba());
    change.revert(&mut arena).unwrap();
    assert!(monitor(&mut hub, &arena, picture, 12).rgba() == shown.rgba());

    let model = three::model_of(&arena, layer).unwrap();
    doc::set(model, three::OBJECT_Y, 0.75)
        .apply(&mut arena)
        .unwrap();
    assert!(monitor(&mut hub, &arena, picture, 12).rgba() != shown.rgba());
}
