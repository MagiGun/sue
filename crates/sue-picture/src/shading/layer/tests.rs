use super::*;
use crate::anim::cels::drawing::{self, Role};
use sue_core::{ReversibleTransaction, UndoStack};

fn paint(arena: &mut Arena, layer: EntityId) {
    let pixels = doc::raster_mut(arena, layer).unwrap().bytes_mut().unwrap();
    for y in 2..13 {
        for x in 2..13 {
            let i = 4 * (16 * y + x);
            pixels[i..i + 4].copy_from_slice(&[230, 150, 110, if x == 12 { 128 } else { 255 }]);
        }
    }
}

fn drawing() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, page) = doc::create(&doc::NewPicture {
        width: 16,
        height: 16,
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let layer = picture::layers(&arena, page)[0];
    paint(&mut arena, layer);
    (arena, page, layer)
}

fn light() -> Settings {
    Settings {
        angle: 180.0,
        strength: 1.0,
        bands: 1,
        ..Settings::default()
    }
}

#[test]
fn selection_and_live_mask_follow_the_offset_once_in_an_ordinary_folder() {
    let (mut arena, page, src) = drawing();
    let (mut wrap, folder) = doc::new_folder(&arena, page, Some(src), true);
    wrap.apply(&mut arena).unwrap();
    doc::set(src, picture::X, 2_i64).apply(&mut arena).unwrap();
    doc::set(src, picture::Y, -1_i64).apply(&mut arena).unwrap();
    doc::set(src, picture::ALPHA_LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    let (mut created, mask) =
        doc::new_mask(&arena, src, |x, _| if x == 14 { 0.5 } else { 1.0 }).unwrap();
    created.apply(&mut arena).unwrap();
    let mut coverage = vec![255; 256];
    coverage[6 * 16 + 14] = 128;
    coverage[7 * 16 + 14] = 0;
    let selection = Selection::from_mask(16, 16, coverage).unwrap();
    let local = 7 * 16 + 12;
    let prepare_at = |arena: &Arena| prepare(arena, page, src, Some(&selection)).unwrap();
    let linked = prepare_at(&arena);
    assert_eq!(linked.offset(), [2, -1]);
    assert_eq!(linked.selection().unwrap()[local], 64);
    assert_eq!(linked.selection().unwrap()[local + 16], 0);
    assert_eq!(linked.selection().unwrap()[0], 0);
    doc::set_mask_linked(&arena, src, false)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let input = prepare_at(&arena);
    assert_eq!(input.selection(), linked.selection());
    let worker = input.clone();
    assert_eq!(worker.source().as_ptr(), input.source().as_ptr());
    assert_eq!(
        worker.selection().unwrap().as_ptr(),
        input.selection().unwrap().as_ptr()
    );
    let tile = worker.render(light()).unwrap();
    let alpha = |i: usize| tile.bytes().unwrap()[i * 4 + 3];
    // The clip will apply the 50% mask and 50% source alpha. The
    // generated layer itself retains the selection's 50% opacity.
    assert!((126..=129).contains(&alpha(local)));
    assert_eq!(alpha(local + 16), 0);
    let before = picture::layers(&arena, page);
    let mut history = UndoStack::new();
    let (edit, shade) = input.insert(&arena, tile).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(picture::layers(&arena, page), [src, shade, folder]);
    assert_eq!(doc::folder_of(&arena, shade), Some(folder));
    let style = LayerStyle::of(arena.get_by_id(shade).unwrap());
    assert_eq!(style.blend, BlendMode::Multiply);
    assert!(style.clip);
    assert_eq!(style.offset, input.offset());
    assert_eq!(doc::mask_of(&arena, src), Some(mask));
    assert!(picture::is_alpha_locked(arena.get_by_id(src).unwrap()));
    assert_eq!(
        doc::raster(&arena, src).unwrap().bytes(),
        Some(input.source())
    );
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(picture::layers(&arena, page), before);
    assert!(arena.get_by_id(shade).is_err());
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(doc::folder_of(&arena, shade), Some(folder));
}

#[test]
fn assigned_cel_keeps_its_holds_blanks_and_role_with_one_undo() {
    let (mut arena, page, _) = drawing();
    anim::new_timeline(&arena, page, 12, 6)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    let (mut add, cel) = anim::cels::new_cel(&arena, page, folder, 0).unwrap();
    add.apply(&mut arena).unwrap();
    paint(&mut arena, cel);
    let seq = anim::assign(anim::timeline(&arena, page).unwrap(), 0, 2, None, folder, 6);
    let seq = anim::assign(&seq, 0, 4, Some(cel), folder, 6);
    anim::set(page, seq, "Timing").apply(&mut arena).unwrap();
    drawing::mark(&arena, page, 0, 0, Some(Role::Key))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let input = prepare(&arena, page, cel, None).unwrap();
    let (edit, shadow) = input
        .insert(&arena, input.render(light()).unwrap())
        .unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let group = doc::folder_of(&arena, cel).unwrap();
    assert_eq!(doc::folder_of(&arena, shadow), Some(group));
    assert_eq!(anim::cels(&arena, page, folder), [group]);
    assert_eq!(doc::members(&arena, page, group), [cel, shadow]);
    assert_eq!(Role::of(arena.get_by_id(group).unwrap()), Some(Role::Key));
    assert_eq!(Role::of(arena.get_by_id(cel).unwrap()), None);
    let seq = anim::timeline(&arena, page).unwrap();
    assert_eq!(seq.tracks.len(), 1);
    for frame in 0..6 {
        let show = !(2..4).contains(&frame);
        let view = anim::view_in(&arena, page, seq, frame, None);
        assert_eq!(
            anim::cel_at(&seq.tracks[0], seq.rate, frame),
            show.then_some(group)
        );
        assert_eq!(!view.hidden.contains(&cel), show);
        assert_eq!(!view.hidden.contains(&shadow), show);
    }
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(anim::cels(&arena, page, folder), [cel]);
    assert_eq!(Role::of(arena.get_by_id(cel).unwrap()), Some(Role::Key));
    assert!(arena.get_by_id(shadow).is_err() && arena.get_by_id(group).is_err());
    let seq = anim::timeline(&arena, page).unwrap();
    assert_eq!(anim::cel_at(&seq.tracks[0], seq.rate, 5), Some(cel));
    assert!(history.redo(&mut arena).unwrap());
    // A second shadow in this folder cel must not create another cel.
    let input = prepare(&arena, page, cel, None).unwrap();
    let (edit, second) = input
        .insert(&arena, input.render(light()).unwrap())
        .unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(doc::members(&arena, page, group), [cel, second, shadow]);
    assert_eq!(anim::cels(&arena, page, folder), [group]);
    assert_eq!(anim::timeline(&arena, page).unwrap().tracks.len(), 1);
}

#[test]
fn rejects_stale_tiles_wrong_selections_locked_folders_and_non_rasters() {
    let (mut arena, page, src) = drawing();
    assert!(prepare(&arena, page, src, Some(&Selection::all(4, 4))).is_err());
    assert!(prepare(&arena, EntityId::new(), src, None).is_err());
    let input = prepare(&arena, page, src, None).unwrap();
    let tile = input.render(light()).unwrap();
    assert!(
        input
            .render(Settings {
                strength: 0.0,
                ..light()
            })
            .is_err()
    );
    assert!(
        input
            .insert(
                &arena,
                RasterTile2D::blank(1, 1, PixelFormat::Rgba8).unwrap()
            )
            .is_err()
    );
    doc::set(src, picture::CLIP, true)
        .apply(&mut arena)
        .unwrap();
    assert!(prepare(&arena, page, src, None).is_err());
    doc::set(src, picture::CLIP, false)
        .apply(&mut arena)
        .unwrap();
    assert!(input.insert(&arena, tile).is_err());
    let (mut wrap, folder) = doc::new_folder(&arena, page, Some(src), true);
    wrap.apply(&mut arena).unwrap();
    assert!(prepare(&arena, page, folder, None).is_err());
    doc::set(folder, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(prepare(&arena, page, src, None).is_err());
}

#[test]
fn rejects_world_members_unassigned_drawings_and_locked_tracks() {
    let (mut arena, page, src) = drawing();
    let (mut add, camera) = world::create(&arena, page, Some(src)).unwrap();
    add.apply(&mut arena).unwrap();
    world::attach(&arena, page, camera, src)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(prepare(&arena, page, src, None).is_err());
    let (mut arena, page, _) = drawing();
    anim::new_timeline(&arena, page, 12, 6)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    let (mut spawn, cel) =
        doc::add_raster_layer(&arena, page, Some(folder), "Unused".into(), None).unwrap();
    spawn.apply(&mut arena).unwrap();
    assert!(prepare(&arena, page, cel, None).is_err());
    let mut seq = anim::assign(
        anim::timeline(&arena, page).unwrap(),
        0,
        0,
        Some(cel),
        folder,
        6,
    );
    seq.tracks[0].locked = true;
    anim::set(page, seq, "Locked").apply(&mut arena).unwrap();
    assert!(prepare(&arena, page, cel, None).is_err());
}

#[test]
fn shade_with_a_white_mask_keeps_opaque_paper_detection() {
    let (mut arena, page, src) = drawing();
    for p in doc::raster_mut(&mut arena, src)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
    {
        if p[3] == 0 {
            *p = [255; 4];
        }
    }
    let plain = prepare(&arena, page, src, None)
        .unwrap()
        .render(light())
        .unwrap();
    let (mut mask, _) = doc::new_mask(&arena, src, |_, _| 1.0).unwrap();
    mask.apply(&mut arena).unwrap();
    let prepared = prepare(&arena, page, src, None).unwrap();
    assert!(prepared.selection().is_none());
    assert_eq!(prepared.render(light()).unwrap(), plain);
}

#[test]
fn shade_shared_cel_updates_every_timeline_and_preserves_holds_and_blanks() {
    let (mut arena, page, _) = drawing();
    anim::new_timeline(&arena, page, 12, 6)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    let (mut add, cel) = anim::cels::new_cel(&arena, page, folder, 0).unwrap();
    add.apply(&mut arena).unwrap();
    paint(&mut arena, cel);
    let first = anim::assign(anim::timeline(&arena, page).unwrap(), 0, 2, None, folder, 6);
    anim::set(page, first, "Timing").apply(&mut arena).unwrap();
    anim::setup::create_timeline(
        &arena,
        page,
        24,
        6,
        &anim::setup::Settings::of(&arena, page),
    )
    .apply(&mut arena)
    .unwrap();
    let aside = anim::setup::timelines(&arena, page)
        .into_iter()
        .find_map(|entry| entry.aside)
        .unwrap();
    let live = anim::timeline(&arena, page).unwrap();
    let track = anim::track_of(live, folder).unwrap();
    let second = anim::assign(live, track, 0, None, folder, 6);
    let second = anim::assign(&second, track, 3, Some(cel), folder, 6);
    anim::set(page, second, "Timing 2")
        .apply(&mut arena)
        .unwrap();
    let input = prepare(&arena, page, cel, None).unwrap();
    let (edit, shadow) = input
        .insert(&arena, input.render(light()).unwrap())
        .unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let group = doc::folder_of(&arena, cel).unwrap();
    let check = |arena: &Arena, target| {
        let first = anim::timeline(arena, aside).unwrap();
        let second = anim::timeline(arena, page).unwrap();
        for frame in 0..6 {
            assert_eq!(
                anim::cel_at(&first.tracks[0], first.rate, frame),
                (frame < 2).then_some(target)
            );
            assert_eq!(
                anim::cel_at(&second.tracks[track], second.rate, frame),
                (frame >= 3).then_some(target)
            );
        }
    };
    check(&arena, group);
    assert!(history.undo(&mut arena).unwrap());
    check(&arena, cel);
    assert!(history.redo(&mut arena).unwrap());
    check(&arena, group);
    anim::setup::switch_timeline(&arena, page, aside)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let first = anim::timeline(&arena, page).unwrap();
    for frame in 0..6 {
        let shown = anim::view_in(&arena, page, first, frame, None);
        assert_eq!(shown.hidden.contains(&shadow), frame >= 2);
        assert_eq!(shown.hidden.contains(&cel), frame >= 2);
    }
}
