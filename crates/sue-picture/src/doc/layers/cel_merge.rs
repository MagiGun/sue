use crate::{anim, doc};
use sue_core::{Arena, EntityId, ReversibleTransaction};

fn shot() -> (Arena, EntityId, EntityId, usize) {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: 16,
        height: 16,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let (mut add, folder, track) = anim::add_folder(&arena, picture, None);
    add.apply(&mut arena).unwrap();
    for frame in [0, 4] {
        anim::new_cel(&arena, picture, folder, frame)
            .unwrap()
            .0
            .apply(&mut arena)
            .unwrap();
    }
    let sequence = anim::timeline(&arena, picture).unwrap();
    let blank = anim::assign(sequence, track, 2, None, picture, 24);
    anim::set(picture, blank, "Fixture")
        .apply(&mut arena)
        .unwrap();
    (arena, picture, folder, track)
}

#[test]
fn a_blank_frame_must_never_merge_the_animation_folder() {
    let (arena, picture, folder, track) = shot();
    let seq = anim::timeline(&arena, picture).unwrap();
    // Seeking a blank selects the folder itself. This is the target a
    // recorded Merge Selected Layers step would otherwise receive.
    let target = anim::cel_at(&seq.tracks[track], seq.rate, 2).unwrap_or(folder);
    assert_eq!(target, folder);
    assert!(
        doc::merge_layers(&arena, picture, &[target]).is_err(),
        "Merge Selected would replace both drawings with a single raster"
    );
    assert!(doc::merge_picked(&arena, picture, &[target]).is_err());
    assert!(doc::rasterize_at(&arena, picture, target, 2).is_err());
    assert!(doc::merge_visible_here_at(&arena, picture, 2).is_err());
    assert!(doc::merge_visible_at(&arena, picture, 2, false).is_ok());
}

#[test]
fn merging_an_animation_folder_down_cannot_discard_its_cels() {
    let (arena, picture, folder, _) = shot();
    assert!(doc::merge_down(&arena, picture, folder).is_err());
}

#[test]
fn selecting_an_outer_group_or_other_layers_does_not_bypass_the_guard() {
    let (mut arena, picture, folder, _) = shot();
    let (mut insert, group) = doc::new_folder(&arena, picture, Some(folder), true);
    insert.apply(&mut arena).unwrap();
    let others = doc::layers(&arena, picture);
    let other = others
        .iter()
        .find(|info| info.id != group && doc::folder_of(&arena, info.id).is_none())
        .unwrap()
        .id;
    assert!(doc::merge_layers(&arena, picture, &[group]).is_err());
    assert!(doc::merge_layers(&arena, picture, &[other, folder]).is_err());
    assert!(doc::merge_down(&arena, picture, group).is_err());
}

#[test]
fn an_individual_folder_cel_can_still_merge_on_an_unlocked_track_and_undo() {
    let (mut arena, picture, folder, track) = shot();
    let seq = anim::timeline(&arena, picture).unwrap();
    let original = anim::cel_at(&seq.tracks[track], seq.rate, 0).unwrap();
    let (insert, cel) = doc::new_folder(&arena, picture, Some(original), true);
    let link = anim::cels::wrap_cel(&arena, picture, original, cel).unwrap();
    insert.then(link).apply(&mut arena).unwrap();
    let mut child_lock =
        sue_core::txn::SetProperty::new(original, sue_model::picture::LOCKED, true);
    child_lock.apply(&mut arena).unwrap();
    assert!(doc::merge_layers(&arena, picture, &[cel]).is_err());
    assert!(doc::merge_down(&arena, picture, cel).is_err());
    assert!(doc::rasterize_at(&arena, picture, cel, 0).is_err());
    child_lock.revert(&mut arena).unwrap();
    let mut locked = anim::timeline(&arena, picture).unwrap().clone();
    locked.tracks[track].locked = true;
    let mut lock = anim::set(picture, locked, "Lock");
    lock.apply(&mut arena).unwrap();
    assert!(doc::merge_layers(&arena, picture, &[cel]).is_err());
    lock.revert(&mut arena).unwrap();

    let (mut bake, baked) = doc::rasterize_at(&arena, picture, cel, 0).unwrap();
    bake.apply(&mut arena).unwrap();
    let after = anim::timeline(&arena, picture).unwrap();
    assert_eq!(
        anim::cel_at(&after.tracks[track], after.rate, 0),
        Some(baked)
    );
    assert_eq!(anim::cel_at(&after.tracks[track], after.rate, 2), None);
    assert!(anim::cel_at(&after.tracks[track], after.rate, 4).is_some_and(|id| id != baked));
    bake.revert(&mut arena).unwrap();
    let (merge, raster) = doc::merge_layers(&arena, picture, &[cel]).unwrap();
    let keep = anim::cels::rekeyed(&arena, picture, &[cel], raster).unwrap();
    let mut edit = merge.then(keep);
    edit.apply(&mut arena).unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    assert_eq!(anim::cel_at(&seq.tracks[track], seq.rate, 0), Some(raster));
    assert_eq!(anim::cel_folder(&arena, raster), Some(folder));
    assert!(anim::is_animation_folder(&arena, folder));
    edit.revert(&mut arena).unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    assert_eq!(anim::cel_at(&seq.tracks[track], seq.rate, 0), Some(cel));
    assert_eq!(doc::folder_of(&arena, original), Some(cel));
}
