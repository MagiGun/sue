use crate::{anim, doc};
use sue_core::{Arena, EntityId, ReversibleTransaction, UndoStack};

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
    assert!(doc::merge_visible(&arena, picture, true).is_err());
    assert!(doc::merge_visible_at(&arena, picture, 2, true).is_err());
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
    let (mut edit, raster) = doc::merge_layers(&arena, picture, &[cel]).unwrap();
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

fn keep_aside(arena: &mut Arena, picture: EntityId) -> EntityId {
    anim::setup::create_timeline(
        arena,
        picture,
        12,
        24,
        &anim::setup::Settings::named("Alternate"),
    )
    .apply(arena)
    .unwrap();
    anim::setup::timelines(arena, picture)
        .into_iter()
        .find_map(|entry| entry.aside)
        .unwrap()
}

fn wrap(arena: &mut Arena, picture: EntityId, original: EntityId) -> EntityId {
    let (insert, cel) = doc::new_folder(arena, picture, Some(original), true);
    let link = anim::cels::wrap_cel(arena, picture, original, cel).unwrap();
    insert.then(link).apply(arena).unwrap();
    cel
}

fn paint_layer(arena: &mut Arena, picture: EntityId, over: Option<EntityId>) -> EntityId {
    let (mut add, id) =
        doc::add_raster_layer(arena, picture, over, "Ink".into(), Some([6, 8, 11, 255])).unwrap();
    add.apply(arena).unwrap();
    id
}

#[test]
fn replacing_a_folder_cel_rekeys_both_takes_in_one_undo_step() {
    let (mut arena, picture, folder, row) = shot();
    let before = anim::timeline(&arena, picture).unwrap();
    let original = anim::cel_at(&before.tracks[row], before.rate, 0).unwrap();
    let cel = wrap(&mut arena, picture, original);
    paint_layer(&mut arena, picture, Some(original));
    let seq = anim::timeline(&arena, picture).unwrap();
    let mut old = anim::assign(seq, row, 7, Some(cel), picture, 24);
    old.tracks[row].clips_mut()[3]
        .properties
        .set("test.label", "repeat");
    anim::set(picture, old.clone(), "Repeat")
        .apply(&mut arena)
        .unwrap();
    let other = keep_aside(&mut arena, picture);
    let seq = anim::timeline(&arena, picture).unwrap();
    let active = anim::track_of(seq, folder).unwrap();
    let now = anim::assign(seq, active, 3, Some(cel), picture, 24);
    anim::set(picture, now.clone(), "Alternate timing")
        .apply(&mut arena)
        .unwrap();
    for (edit, id) in [
        doc::merge_layers_at(&arena, picture, &[cel], 3).unwrap(),
        doc::rasterize_at(&arena, picture, cel, 3).unwrap(),
    ] {
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        let mut expected = now.clone();
        expected.tracks[active].clips_mut()[0].source = id;
        let mut hidden = old.clone();
        for index in [0, 3] {
            hidden.tracks[row].clips_mut()[index].source = id;
        }
        assert_eq!(anim::timeline(&arena, picture), Some(&expected));
        assert_eq!(anim::timeline(&arena, other), Some(&hidden));
        assert!(arena.handle_of(cel).is_none());
        assert_eq!(anim::cel_folder(&arena, id), Some(folder));
        let mut swap = anim::setup::switch_timeline(&arena, picture, other).unwrap();
        swap.apply(&mut arena).unwrap();
        let shown = anim::timeline(&arena, picture).unwrap();
        assert_eq!(anim::cel_at(&shown.tracks[row], shown.rate, 1), Some(id));
        assert_eq!(anim::cel_at(&shown.tracks[row], shown.rate, 2), None);
        assert_eq!(anim::cel_at(&shown.tracks[row], shown.rate, 7), Some(id));
        assert_eq!(
            &doc::raster(&arena, id).unwrap().bytes().unwrap()[..4],
            &[6, 8, 11, 255]
        );
        swap.revert(&mut arena).unwrap();
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(anim::timeline(&arena, picture), Some(&now));
        assert_eq!(anim::timeline(&arena, other), Some(&old));
        assert_eq!(doc::folder_of(&arena, original), Some(cel));
        assert!(history.redo(&mut arena).unwrap());
        assert_eq!(anim::timeline(&arena, picture), Some(&expected));
        assert_eq!(anim::timeline(&arena, other), Some(&hidden));
        assert!(history.undo(&mut arena).unwrap());
    }
}

#[test]
fn a_cel_keyed_only_in_another_take_can_be_wrapped_and_baked() {
    let (mut arena, picture, folder, row) = shot();
    let seq = anim::timeline(&arena, picture).unwrap();
    let original = anim::cel_at(&seq.tracks[row], seq.rate, 0).unwrap();
    let other = keep_aside(&mut arena, picture);
    let mut now = anim::timeline(&arena, picture).unwrap().clone();
    now.tracks
        .retain(|track| anim::track_folder(track) != Some(folder));
    anim::set(picture, now.clone(), "Remove row")
        .apply(&mut arena)
        .unwrap();
    let cel = wrap(&mut arena, picture, original);
    let old = anim::timeline(&arena, other).unwrap().clone();
    assert_eq!(anim::cel_at(&old.tracks[row], old.rate, 0), Some(cel));
    let (mut edit, id) = doc::merge_layers(&arena, picture, &[cel]).unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, picture), Some(&now));
    let hidden = anim::timeline(&arena, other).unwrap();
    assert_eq!(anim::cel_at(&hidden.tracks[row], hidden.rate, 0), Some(id));
    edit.revert(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, other), Some(&old));
}

#[test]
fn an_inactive_lock_protects_the_whole_drawing_but_not_unrelated_layers() {
    let (mut arena, picture, folder, row) = shot();
    let seq = anim::timeline(&arena, picture).unwrap();
    let original = anim::cel_at(&seq.tracks[row], seq.rate, 0).unwrap();
    let cel = wrap(&mut arena, picture, original);
    let ink = paint_layer(&mut arena, picture, Some(original));
    let other = keep_aside(&mut arena, picture);
    let mut locked = anim::timeline(&arena, other).unwrap().clone();
    locked.tracks[row].locked = true;
    let mut lock = anim::set(other, locked.clone(), "Lock first take");
    lock.apply(&mut arena).unwrap();
    for layer in [folder, cel, original, ink] {
        assert!(!anim::editing::range::layer_editable(&arena, layer));
    }
    let (_, replacement) = doc::new_folder(&arena, picture, Some(cel), true);
    assert!(anim::cels::wrap_cel(&arena, picture, cel, replacement).is_none());
    assert!(anim::cels::rekeyed(&arena, picture, &[cel], replacement).is_none());
    assert!(doc::merge_layers(&arena, picture, &[cel]).is_err());
    assert!(doc::merge_layers(&arena, picture, &[original, ink]).is_err());
    assert!(doc::rasterize_at(&arena, picture, cel, 0).is_err());
    assert!(doc::merge_down(&arena, picture, ink).is_err());
    assert!(doc::transfer_down(&arena, picture, ink).is_err());
    assert!(doc::folder_insert(&arena, picture, &[original, ink]).is_none());
    let low = paint_layer(&mut arena, picture, None);
    let top = paint_layer(&mut arena, picture, Some(low));
    let now = anim::timeline(&arena, picture).unwrap().clone();
    for (mut edit, id) in [
        doc::merge_layers(&arena, picture, &[low, top]).unwrap(),
        doc::merge_down(&arena, picture, top).unwrap(),
        doc::transfer_down(&arena, picture, top).unwrap(),
    ] {
        assert_eq!(id, low);
        edit.apply(&mut arena).unwrap();
        assert_eq!(anim::timeline(&arena, other), Some(&locked));
        assert_eq!(anim::timeline(&arena, picture), Some(&now));
        edit.revert(&mut arena).unwrap();
    }
    lock.revert(&mut arena).unwrap();
    assert_eq!(doc::merge_down(&arena, picture, ink).unwrap().1, original);
    assert!(doc::transfer_down(&arena, picture, ink).is_ok());
    assert!(doc::folder_insert(&arena, picture, &[original, ink]).is_some());
}

#[test]
fn only_explicit_sibling_selection_can_combine_whole_cels() {
    let (mut arena, picture, folder, row) = shot();
    let cels = anim::cels(&arena, picture, folder);
    let [a, b] = [cels[0], cels[1]];
    let plain = paint_layer(&mut arena, picture, None);
    assert!(doc::merge_down(&arena, picture, b).is_err());
    assert!(doc::transfer_down(&arena, picture, b).is_err());
    assert!(doc::merge_layers(&arena, picture, &[a, plain]).is_err());
    assert!(doc::folder_insert(&arena, picture, &[a, b]).is_none());
    let old = anim::timeline(&arena, picture).unwrap().clone();
    let (mut edit, merged) = doc::merge_layers(&arena, picture, &[a, b]).unwrap();
    edit.apply(&mut arena).unwrap();
    let now = anim::timeline(&arena, picture).unwrap();
    assert_eq!(anim::cel_folder(&arena, merged), Some(folder));
    assert_eq!(
        anim::keys(&now.tracks[row], now.rate),
        [(0, Some(merged)), (2, None), (4, Some(merged))]
    );
    edit.revert(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, picture), Some(&old));
}

#[test]
fn rekey_only_changes_real_exposures_including_legacy_unlinked_rows() {
    let (mut arena, picture, _, row) = shot();
    let seq = anim::timeline(&arena, picture).unwrap();
    let a = anim::cel_at(&seq.tracks[row], seq.rate, 0).unwrap();
    let b = anim::cel_at(&seq.tracks[row], seq.rate, 4).unwrap();
    let mut seq = anim::with_folder(seq, "Unlinked");
    let legacy = seq.tracks.len() - 1;
    seq = anim::assign(&seq, legacy, 8, Some(a), picture, 24);
    seq.tracks
        .push(anim::setup::layer_track("Other", a, seq.rate, 24));
    // Blank source IDs are placeholders and may happen to match a drawing.
    seq.tracks[row].clips_mut()[1].source = a;
    anim::set(picture, seq.clone(), "Legacy")
        .apply(&mut arena)
        .unwrap();
    let mut rekey = anim::cels::rekeyed(&arena, picture, &[a, b], b).unwrap();
    rekey.apply(&mut arena).unwrap();
    let mut expected = seq.clone();
    expected.tracks[row].clips_mut()[0].source = b;
    expected.tracks[legacy].clips_mut()[0].source = b;
    assert_eq!(anim::timeline(&arena, picture), Some(&expected));
    rekey.revert(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, picture), Some(&seq));
    seq.tracks[legacy].locked = true;
    anim::set(picture, seq, "Lock unlinked")
        .apply(&mut arena)
        .unwrap();
    keep_aside(&mut arena, picture);
    assert!(!anim::editing::range::layer_editable(&arena, a));
    assert!(anim::editing::range::layer_editable(&arena, b));
    assert!(anim::cels::rekeyed(&arena, picture, &[a], b).is_none());
}

#[test]
fn inactive_standalone_folder_lock_allows_a_snapshot_but_prevents_flattening() {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: 4,
        height: 4,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let low = paint_layer(&mut arena, picture, None);
    let top = paint_layer(&mut arena, picture, Some(low));
    let (mut group, folder) = doc::folder_insert(&arena, picture, &[low, top]).unwrap();
    group.apply(&mut arena).unwrap();
    let mut first = anim::setup::new_sequence(&arena, picture, 24, 24);
    let row = anim::setup::track_of_layer(&first, folder).unwrap();
    first.tracks[row].locked = true;
    anim::set(picture, first, "Locked group")
        .apply(&mut arena)
        .unwrap();
    let other = keep_aside(&mut arena, picture);
    assert!(!anim::editing::range::layer_editable(&arena, top));
    assert!(doc::merge_down(&arena, picture, top).is_err());
    assert!(doc::merge_layers(&arena, picture, &[low, top]).is_err());
    assert!(doc::rasterize_at(&arena, picture, folder, 0).is_err());
    assert!(doc::merge_visible_here_at(&arena, picture, 0).is_err());
    assert!(doc::merge_visible_at(&arena, picture, 0, true).is_err());
    assert!(doc::merge_visible_at(&arena, picture, 0, false).is_ok());
    let mut first = anim::timeline(&arena, other).unwrap().clone();
    first.tracks[row].locked = false;
    anim::set(other, first, "Unlock group")
        .apply(&mut arena)
        .unwrap();
    assert!(doc::merge_layers(&arena, picture, &[low, top]).is_ok());
    assert!(doc::merge_visible_at(&arena, picture, 0, true).is_ok());
}
