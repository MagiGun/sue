use super::*;
use crate::{
    anim::{cadence, cels, setup},
    doc,
};
use sue_core::ReversibleTransaction;

#[test]
fn held_pins_follow_cel_timing_for_drag_keys_preview_apply_and_undo() {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 64,
        height: 32,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, picture, 60, 20, &setup::Settings::named("Wave"))
        .apply(&mut arena)
        .unwrap();
    let (mut add, folder, row) = anim::add_folder(&arena, picture, None);
    add.apply(&mut arena).unwrap();
    let (mut make, layer) = cels::new_cel_at(&arena, picture, folder, 0).unwrap();
    make.apply(&mut arena).unwrap();
    cadence::plan(
        &arena,
        picture,
        &cadence::Request {
            tracks: vec![row],
            frames: 0..15,
            drawings: None,
            motion: Some(12),
            respace: false,
        },
    )
    .unwrap()
    .edit
    .unwrap()
    .apply(&mut arena)
    .unwrap();

    let mut form = Form::open(&arena, picture, layer, 7).unwrap();
    form.add([12., 16.]);
    form.add([48., 16.]);
    form.draft.bind = false;
    let (zero, tick, raw) = (form.at(0), form.at(5), form.at(7));
    // A private pin draft can move while its unedited source is identical.
    let mut cache = PoseSource::default();
    let held = cache.frame(&arena, picture, 5, 5);
    assert!(Arc::ptr_eq(&held, &cache.frame(&arena, picture, 7, 5)));
    assert!(!Arc::ptr_eq(&held, &cache.frame(&arena, picture, 10, 10)));
    let original = [51., 24.];
    assert!(form.draft.rig.key(1, raw, original, Ease::Linear));
    form.key(true, false);
    assert_eq!(form.draft.rig.times(0), [zero, tick]);
    let before = form.draft.clone();
    form.place([43., 13.]);
    form.place([40., 10.]);
    form.remember(before);
    assert_eq!(form.time(), tick);
    assert_eq!(form.draft.frame, 7);
    assert_eq!(form.draft.rig.pin(1, tick).unwrap().to, [40., 10.]);
    assert_eq!(form.draft.rig.pin(1, raw).unwrap().to, original);
    form.delete_key();
    assert_eq!(form.draft.rig.times(1), [zero, raw]);
    form.history(false);
    assert_eq!(&*form.key_frames(), &[0, 5, 7]);

    // Dragging the explicit off-tick key across a held key cannot overwrite
    // the latter. A free drop moves that exact source to the visible tick.
    let before = form.draft.clone();
    form.marker_drag = Some((7, before.clone()));
    form.drag_key(8);
    assert_eq!(form.draft.rig, before.rig);
    assert!(form.error.is_some());
    form.drag_key(12);
    assert_eq!(form.draft.frame, 12);
    assert_eq!(form.time(), form.at(10));
    assert_eq!(form.draft.rig.times(1), [zero, tick, form.at(10)]);
    assert_eq!(form.draft.rig.pin(1, form.time()).unwrap().to, original);
    form.marker_drag = None;
    form.remember(before);
    form.history(false);
    assert_eq!(form.draft.frame, 7);

    let mut preview = anim::frame_view(&arena, picture, 7, None, None).unwrap();
    form.draft.rig.preview(&mut preview, raw, false);
    assert_eq!(preview.pins.len(), 1);
    let mut edit = form.draft.rig.edit(&arena).unwrap().unwrap();
    edit.apply(&mut arena).unwrap();
    let rendered = anim::frame_view(&arena, picture, 7, None, None).unwrap();
    assert_eq!(preview.pins, rendered.pins);
    assert_eq!(
        preview.pins,
        anim::frame_view(&arena, picture, 5, None, None)
            .unwrap()
            .pins
    );
    let reopened = Form::open(&arena, picture, layer, 7).unwrap();
    assert_eq!(
        reopened.draft.rig.pin(1, reopened.time()).unwrap().to,
        [40., 10.]
    );
    assert_eq!(reopened.draft.rig.pin(1, raw).unwrap().to, original);
    edit.revert(&mut arena).unwrap();
    assert!(
        anim::frame_view(&arena, picture, 7, None, None)
            .unwrap()
            .pins
            .is_empty()
    );
}
