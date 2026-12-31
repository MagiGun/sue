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
        .apply(&arena, input.generate(light()).unwrap(), false)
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
    assert!(prepare(&arena, page, shadow, None).is_ok());
    let mut locked = anim::timeline(&arena, aside).unwrap().clone();
    locked.tracks[0].locked = true;
    history
        .apply(&mut arena, anim::set(aside, locked, "Lock take"))
        .unwrap();
    assert!(prepare(&arena, page, shadow, None).is_err());
    assert!(history.undo(&mut arena).unwrap());
    assert!(prepare(&arena, page, shadow, None).is_ok());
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

// Relighting works through the same transaction as the first light.
fn pixels(arena: &Arena, layer: EntityId) -> Vec<u8> {
    doc::raster(arena, layer).unwrap().bytes().unwrap().to_vec()
}

fn lit(arena: &Arena, page: EntityId) -> Vec<u8> {
    crate::composite::flatten(
        arena,
        page,
        crate::composite::RenderOptions {
            paper: false,
            drafts: true,
        },
    )
    .unwrap()
    .bytes()
    .unwrap()
    .to_vec()
}

fn alpha(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>().0.iter().map(|c| c[3]).collect()
}

#[test]
fn relight_uses_the_same_layer_and_preserves_the_feathered_selection_and_mask() {
    use sue_core::txn::Rename;
    let (mut arena, page, base) = drawing();
    let mut selection = vec![255; 256];
    for row in selection.as_chunks_mut::<16>().0 {
        row[..5].fill(0);
        row[12] = 128;
    }
    let selection = Selection::from_mask(16, 16, selection).unwrap();
    let mut history = UndoStack::new();
    let original = pixels(&arena, base);
    let input = prepare(&arena, page, base, Some(&selection)).unwrap();
    assert!(input.matches_input(&[base], Some(&selection)));
    assert!(!input.matches_input(&[base], None));
    let changed = Selection::from_mask(16, 16, vec![41; 256]).unwrap();
    assert!(!input.matches_input(&[base], Some(&changed)));
    let (edit, shadow) = input
        .apply(&arena, input.generate(light()).unwrap(), false)
        .unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(
        link(arena.get_by_id(shadow).unwrap()),
        Some((base, light()))
    );
    assert_eq!(alpha(&lit(&arena, page)), alpha(&original));
    let first = pixels(&arena, shadow);
    let (mut mask, mask_id) =
        doc::new_mask(&arena, shadow, |x, _| if x == 11 { 0.5 } else { 1. }).unwrap();
    mask.apply(&mut arena).unwrap();
    Rename::new(shadow, "Dusk").apply(&mut arena).unwrap();
    doc::set(shadow, picture::OPACITY, 0.625)
        .apply(&mut arena)
        .unwrap();
    let input = prepare(&arena, page, shadow, None).unwrap();
    assert!(!input.edited());
    assert_eq!(input.settings(), Some(light()));
    assert_eq!(input.selection(), Some(selection.mask().as_slice()));
    assert!((input.shadow_at(11, 6) - 0.3125).abs() < 0.003);
    assert_eq!(
        prepare(&arena, page, base, None).unwrap().shadow(),
        Some(shadow)
    );
    let next = Settings {
        angle: 0.,
        color: [12, 190, 228],
        ..light()
    };
    let (edit, updated) = input
        .apply(&arena, input.generate(next).unwrap(), false)
        .unwrap();
    assert_eq!(shadow, updated);
    history.apply(&mut arena, edit).unwrap();
    let second = pixels(&arena, shadow);
    assert_ne!(first, second);
    assert_eq!(pixels(&arena, base), original);
    assert_eq!(alpha(&lit(&arena, page)), alpha(&original));
    assert_eq!(picture::layers(&arena, page), [base, shadow]);
    assert_eq!(doc::mask_of(&arena, shadow), Some(mask_id));
    let item = arena.get_by_id(shadow).unwrap();
    assert_eq!(item.name(), "Dusk");
    assert!((LayerStyle::of(item).opacity - 0.625).abs() < 0.001);
    assert_eq!(link(item), Some((base, next)));
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(pixels(&arena, shadow), first);
    assert_eq!(
        prepare(&arena, page, base, None).unwrap().settings(),
        Some(light())
    );
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(pixels(&arena, shadow), second);
}

#[test]
fn painting_on_a_shadow_requires_a_variation_and_never_erases_the_artists_work() {
    let (mut arena, page, base) = drawing();
    let mut history = UndoStack::new();
    let input = prepare(&arena, page, base, None).unwrap();
    let (edit, shadow) = input
        .apply(&arena, input.generate(light()).unwrap(), false)
        .unwrap();
    history.apply(&mut arena, edit).unwrap();
    doc::raster_mut(&mut arena, shadow)
        .unwrap()
        .bytes_mut()
        .unwrap()[300..304]
        .copy_from_slice(&[5, 14, 123, 201]);
    let custom = pixels(&arena, shadow);
    let input = prepare(&arena, page, shadow, None).unwrap();
    assert!(input.edited());
    let revision = arena.revision();
    let result = input
        .generate(Settings {
            angle: 0.,
            ..light()
        })
        .unwrap();
    assert!(input.apply(&arena, result.clone(), false).is_err());
    assert_eq!(arena.revision(), revision);
    let (edit, fresh) = input.apply(&arena, result, true).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_ne!(fresh, shadow);
    assert_eq!(picture::layers(&arena, page), [base, fresh, shadow]);
    assert!(!LayerStyle::of(arena.get_by_id(shadow).unwrap()).visible);
    assert_eq!(pixels(&arena, shadow), custom);
    assert_eq!(
        prepare(&arena, page, base, None).unwrap().shadow(),
        Some(fresh)
    );
    assert!(history.undo(&mut arena).unwrap());
    assert!(LayerStyle::of(arena.get_by_id(shadow).unwrap()).visible);
    assert_eq!(pixels(&arena, shadow), custom);
    assert!(arena.get_by_id(fresh).is_err());
    doc::set(shadow, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(prepare(&arena, page, base, None).is_err());
    assert!(prepare(&arena, page, shadow, None).is_err());
}

#[test]
fn group_flats_in_one_undo_and_relight_the_folder_above_them() {
    let (mut arena, page, base) = drawing();
    let add = |arena: &mut Arena, above, name: &str| {
        let (mut edit, id) =
            doc::add_raster_layer(arena, page, Some(above), name.into(), None).unwrap();
        edit.apply(arena).unwrap();
        id
    };
    let trim = add(&mut arena, base, "Trim");
    let ink = add(&mut arena, trim, "Free ink");
    let body = pixels(&arena, base);
    paint(&mut arena, trim);
    let data = doc::raster_mut(&mut arena, trim)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for color in data.as_chunks_mut::<4>().0 {
        color[0] = 32;
    }
    doc::set(trim, picture::X, 2_i64).apply(&mut arena).unwrap();
    let (mut mask, mask_id) =
        doc::new_mask(&arena, trim, |x, _| if x < 5 { 0. } else { 1. }).unwrap();
    mask.apply(&mut arena).unwrap();
    let trim_first = pixels(&arena, trim);
    // Leave a separate ink mark out of the light even where it overlaps.
    doc::raster_mut(&mut arena, ink)
        .unwrap()
        .bytes_mut()
        .unwrap()[336..340]
        .copy_from_slice(&[28, 27, 24, 255]);
    let stack = picture::layers(&arena, page);
    let original = lit(&arena, page);
    let mut history = UndoStack::new();
    assert!(prepare_picked(&arena, page, base, &[ink], None).is_err());
    let input = prepare_picked(&arena, page, trim, &[trim, base], None).unwrap();
    assert_eq!(input.grouping(), 2);
    assert!(input.matches_input(&[base, trim], None));
    assert!(!input.matches_input(&[trim], None));
    let different = prepare(&arena, page, trim, None).unwrap();
    assert!(
        input
            .apply(&arena, different.generate(light()).unwrap(), false)
            .is_err()
    );
    assert!(
        input
            .apply(&arena, input.clone().generate(light()).unwrap(), false)
            .is_ok()
    );
    assert_ne!(input.source()[336..340], original[336..340]);
    let (edit, shadow) = input
        .apply(&arena, input.generate(light()).unwrap(), false)
        .unwrap();
    history.apply(&mut arena, edit).unwrap();
    let folder = doc::folder_of(&arena, base).unwrap();
    assert_eq!(doc::members(&arena, page, folder), [base, trim]);
    assert_eq!(
        picture::layers(&arena, page),
        [base, trim, folder, shadow, ink]
    );
    assert_eq!(doc::folder_blend(&arena, folder), BlendMode::Normal);
    assert_eq!(doc::folder_of(&arena, shadow), None);
    assert_eq!(doc::mask_of(&arena, trim), Some(mask_id));
    assert_eq!(pixels(&arena, base), body);
    assert_eq!(pixels(&arena, trim), trim_first);
    assert_eq!(alpha(&lit(&arena, page)), alpha(&original));
    assert_eq!(lit(&arena, page)[336..340], original[336..340]);
    for target in [shadow, folder] {
        let next = prepare(&arena, page, target, None).unwrap();
        assert_eq!(next.settings(), Some(light()));
        assert_eq!(next.source(), input.source());
        assert_eq!(next.source_id(), folder);
    }
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(picture::layers(&arena, page), stack);
    assert_eq!(doc::folder_of(&arena, trim), None);
    assert_eq!(lit(&arena, page), original);
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(doc::folder_of(&arena, base), Some(folder));
    doc::set(folder, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(prepare(&arena, page, shadow, None).is_err());
}

#[test]
fn choosing_a_variation_preserves_shadow_offset_and_a_moving_source_stays_linked() {
    let (mut a, page, base) = drawing();
    let input = prepare(&a, page, base, None).unwrap();
    let (mut light_edit, shadow) = input
        .apply(&a, input.generate(light()).unwrap(), false)
        .unwrap();
    light_edit.apply(&mut a).unwrap();
    doc::set(base, picture::X, 2_i64).apply(&mut a).unwrap();
    let relight = prepare(&a, page, shadow, None).unwrap();
    assert!(!relight.edited());
    let (mut update, id) = relight
        .apply(&a, relight.generate(light()).unwrap(), false)
        .unwrap();
    assert_eq!(id, shadow);
    update.apply(&mut a).unwrap();
    let offset = |a: &Arena, id| LayerStyle::of(a.get_by_id(id).unwrap()).offset;
    assert_eq!(offset(&a, shadow), [2, 0]);
    doc::set(shadow, picture::Y, 3_i64).apply(&mut a).unwrap();
    let edited = prepare(&a, page, shadow, None).unwrap();
    assert!(edited.edited());
    let result = edited.generate(light()).unwrap();
    assert!(edited.apply(&a, result.clone(), false).is_err());
    let (mut variation, new) = edited.apply(&a, result, true).unwrap();
    variation.apply(&mut a).unwrap();
    assert_eq!(offset(&a, shadow), [2, 3]);
    assert_eq!(offset(&a, new), [2, 0]);
}

#[test]
fn translucent_through_folders_do_not_lose_their_overlapping_coverage() {
    let (mut a, page, base) = drawing();
    let (mut create, second) =
        doc::add_raster_layer(&a, page, Some(base), "Sleeve".into(), None).unwrap();
    create.apply(&mut a).unwrap();
    paint(&mut a, second);
    let (mut insert, group) = doc::folder_insert(&a, page, &[base, second]).unwrap();
    insert.apply(&mut a).unwrap();
    let (mut outer, container) = doc::new_folder(&a, page, Some(group), true);
    outer.apply(&mut a).unwrap();
    let batch = |a: &Arena| prepare_picked(a, page, second, &[base], None);
    assert!(batch(&a).is_ok());
    doc::set(container, picture::OPACITY, 0.5)
        .apply(&mut a)
        .unwrap();
    let before = lit(&a, page);
    assert_eq!(before[(4 * 16 + 4) * 4 + 3], 191);
    assert!(batch(&a).is_err());
    assert_eq!(lit(&a, page), before);
    doc::set(container, picture::OPACITY, 1.)
        .apply(&mut a)
        .unwrap();
    let (mut mask, _) = doc::new_mask(&a, container, |_, _| 0.5).unwrap();
    mask.apply(&mut a).unwrap();
    assert!(batch(&a).is_err());
    doc::set(group, picture::BLEND, "normal")
        .apply(&mut a)
        .unwrap();
    let unlit = lit(&a, page);
    let input = batch(&a).unwrap();
    let (mut edit, shadow) = input
        .apply(&a, input.generate(light()).unwrap(), false)
        .unwrap();
    edit.apply(&mut a).unwrap();
    doc::set(shadow, picture::VISIBLE, false)
        .apply(&mut a)
        .unwrap();
    assert_eq!(lit(&a, page), unlit);
}

#[test]
fn grouped_lighting_adds_both_new_layers_to_an_existing_timeline_in_one_step() {
    let (mut a, page, base) = drawing();
    let (mut create, second) =
        doc::add_raster_layer(&a, page, Some(base), "Sleeve".into(), None).unwrap();
    create.apply(&mut a).unwrap();
    paint(&mut a, second);
    anim::new_timeline(&a, page, 12, 6).apply(&mut a).unwrap();
    let before = anim::timeline(&a, page).unwrap().tracks.len();
    let input = prepare_picked(&a, page, second, &[base], None).unwrap();
    let (edit, shadow) = input
        .apply(&a, input.generate(light()).unwrap(), false)
        .unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut a, edit).unwrap();
    let folder = doc::folder_of(&a, base).unwrap();
    for redo in [false, true] {
        if redo {
            history.undo(&mut a).unwrap();
            assert_eq!(anim::timeline(&a, page).unwrap().tracks.len(), before);
            history.redo(&mut a).unwrap();
        }
        let sequence = anim::timeline(&a, page).unwrap();
        assert_eq!(sequence.tracks.len(), before + 2);
        assert_eq!(anim::setup::track_of_layer(sequence, folder), Some(before));
        assert_eq!(
            anim::setup::track_of_layer(sequence, shadow),
            Some(before + 1)
        );
    }
}

#[test]
fn grouping_never_extends_a_clip_across_through_folders_or_corrections() {
    for through in [false, true] {
        let (mut a, page, first) = drawing();
        let (mut create, second) =
            doc::add_raster_layer(&a, page, Some(first), "Badge".into(), None).unwrap();
        create.apply(&mut a).unwrap();
        paint(&mut a, second);
        doc::set(second, picture::X, 9_i64).apply(&mut a).unwrap();
        let next = if through {
            let (mut wrap, group) = doc::folder_insert(&a, page, &[first, second]).unwrap();
            wrap.apply(&mut a).unwrap();
            assert_eq!(doc::folder_blend(&a, group), BlendMode::Through);
            // None lands at the root, above the entire Through group.
            None
        } else {
            let (mut correction, id) =
                doc::new_correction(&a, page, Some(second), "Invert", "invert");
            correction.apply(&mut a).unwrap();
            Some(id)
        };
        let (mut create, clip) =
            doc::add_raster_layer(&a, page, next, "Badge color".into(), Some([255, 0, 0, 255]))
                .unwrap();
        create.apply(&mut a).unwrap();
        doc::set(clip, picture::CLIP, true).apply(&mut a).unwrap();
        assert_eq!(doc::folder_of(&a, clip), None);
        let before = lit(&a, page);
        assert_ne!(before[4 * (16 * 4 + 4)..4 * (16 * 4 + 5)], [255, 0, 0, 255]);
        assert_eq!(
            before[4 * (16 * 4 + 13)..4 * (16 * 4 + 14)],
            [255, 0, 0, 255]
        );
        let rev = a.revision();
        assert!(prepare_picked(&a, page, first, &[second], None).is_err());
        assert_eq!(rev, a.revision());
        assert_eq!(before, lit(&a, page));
        if through {
            let group = doc::folder_of(&a, first).unwrap();
            doc::set(group, picture::BLEND, "normal")
                .apply(&mut a)
                .unwrap();
        } else {
            // Another ordinary base between our flats and the clip is safe.
            let (mut intervening, _) =
                doc::add_raster_layer(&a, page, next, "Other".into(), None).unwrap();
            intervening.apply(&mut a).unwrap();
        }
        assert!(prepare_picked(&a, page, first, &[second], None).is_ok());
    }
}
