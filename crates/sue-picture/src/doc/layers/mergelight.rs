//! A light changes the drawing's RGB. Merging or transferring it must
//! preserve the drawing's coverage and leave no obsolete lighting recipe.

use sue_core::{Arena, EntityId, ReversibleTransaction, UndoStack, Value};
use sue_model::picture;

use crate::composite::{RenderOptions, render};
use crate::doc;
use crate::select::Selection;
use crate::shading::{Settings, layer};

fn lit(folder: bool) -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, page) = doc::create(&doc::NewPicture {
        width: 16,
        height: 16,
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let ink = picture::layers(&arena, page)[0];
    let pixels = doc::raster_mut(&mut arena, ink)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for y in 2..13 {
        for x in 2..13 {
            let at = (16 * y + x) * 4;
            pixels[at..at + 4].copy_from_slice(&[200, 100, 50, if x == 12 { 128 } else { 255 }]);
        }
    }
    let base = if folder {
        let (mut wrap, group) = doc::new_folder(&arena, page, Some(ink), true);
        wrap.apply(&mut arena).unwrap();
        doc::set(group, picture::BLEND, "normal")
            .apply(&mut arena)
            .unwrap();
        group
    } else {
        ink
    };
    let selection = Selection::from_mask(16, 16, vec![192; 256]).unwrap();
    let input = layer::prepare(&arena, page, base, Some(&selection)).unwrap();
    let rendered = input
        .generate(Settings {
            angle: 180.0,
            strength: 1.0,
            bands: 1,
            ..Settings::default()
        })
        .unwrap();
    let (mut add, shadow) = input.apply(&arena, rendered, false).unwrap();
    add.apply(&mut arena).unwrap();
    (arena, page, base, shadow)
}

fn shown(arena: &Arena, page: EntityId) -> Vec<u8> {
    render(arena, page, [0, 0, 16, 16], RenderOptions::default())
}

fn pixels(arena: &Arena, id: EntityId) -> &[u8] {
    doc::raster(arena, id).unwrap().bytes().unwrap()
}

fn detached(arena: &Arena, id: EntityId) {
    let item = arena.get_by_id(id).unwrap();
    assert!(layer::link(item).is_none());
    assert!(
        !item
            .properties()
            .iter()
            .any(|(key, _)| key.starts_with("shade."))
    );
}

fn black(arena: &mut Arena, shadow: EntityId) {
    let data = doc::raster_mut(arena, shadow).unwrap().bytes_mut().unwrap();
    data.as_chunks_mut::<4>().0.fill([0, 0, 0, 255]);
}

#[test]
fn merging_and_transferring_light_keep_half_alpha_and_erased_gaps() {
    for transfer in [false, true] {
        let (mut arena, page, base, shadow) = lit(false);
        black(&mut arena, shadow);
        // Erase a pixel after generating the light. Keep its hidden RGB.
        let gap = 4 * (7 * 16 + 11);
        doc::raster_mut(&mut arena, base)
            .unwrap()
            .bytes_mut()
            .unwrap()[gap + 3] = 0;
        let drawing = pixels(&arena, base).to_vec();
        let light = pixels(&arena, shadow).to_vec();
        let before = shown(&arena, page);
        assert_eq!(before[gap..gap + 8], [0, 0, 0, 0, 0, 0, 0, 128]);
        let command = if transfer {
            doc::transfer_down
        } else {
            doc::merge_down
        };
        let (edit, into) = command(&arena, page, shadow).unwrap();
        assert_eq!(into, base);
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(shown(&arena, page), before);
        assert_eq!(
            pixels(&arena, base)[gap..gap + 8],
            [200, 100, 50, 0, 0, 0, 0, 128]
        );
        if transfer {
            detached(&arena, shadow);
            assert!(pixels(&arena, shadow).iter().all(|&v| v == 0));
        } else {
            assert!(arena.get_by_id(shadow).is_err());
        }
        assert_eq!(
            layer::prepare(&arena, page, base, None).unwrap().shadow(),
            None
        );
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(pixels(&arena, base), drawing);
        assert_eq!(pixels(&arena, shadow), light);
        assert_eq!(
            layer::prepare(&arena, page, base, None).unwrap().shadow(),
            Some(shadow)
        );
        assert_eq!(shown(&arena, page), before);
        assert!(history.redo(&mut arena).unwrap());
        assert_eq!(shown(&arena, page), before);
    }
}

#[test]
fn masks_and_opacity_are_applied_once_at_their_canvas_offsets() {
    for command in [doc::merge_down, doc::transfer_down] {
        let (mut arena, page, base, shadow) = lit(false);
        black(&mut arena, shadow);
        for (id, x) in [(base, 1_i64), (shadow, 2_i64)] {
            doc::set(id, picture::X, x).apply(&mut arena).unwrap();
            doc::set(id, picture::OPACITY, 0.5)
                .apply(&mut arena)
                .unwrap();
        }
        let (mut mask, drawing_mask) =
            doc::new_mask(&arena, base, |x, _| if x == 7 { 0. } else { 0.5 }).unwrap();
        mask.apply(&mut arena).unwrap();
        let (mut mask, light_mask) = doc::new_mask(&arena, shadow, |x, _| match x {
            8 => 0.5,
            9 => 0.0,
            _ => 1.0,
        })
        .unwrap();
        mask.apply(&mut arena).unwrap();
        doc::set_mask_linked(&arena, shadow, false)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let before = shown(&arena, page);
        let at = 4 * (7 * 16 + 7);
        assert_eq!(
            before[at..at + 12],
            [0, 0, 0, 0, 150, 75, 37, 64, 200, 100, 50, 64]
        );
        let (edit, _) = command(&arena, page, shadow).unwrap();
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(shown(&arena, page), before);
        assert_eq!(doc::mask_of(&arena, base), Some(drawing_mask));
        assert_eq!(
            arena.get_by_id(light_mask).is_ok(),
            arena.get_by_id(shadow).is_ok()
        );
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(doc::mask_of(&arena, shadow), Some(light_mask));
        assert_eq!(shown(&arena, page), before);
    }
}

#[test]
fn merging_a_shaded_folder_removes_the_recipe_and_undo_restores_an_editable_light() {
    let (mut arena, page, folder, shadow) = lit(true);
    let before = shown(&arena, page);
    let settings = layer::prepare(&arena, page, shadow, None)
        .unwrap()
        .settings();
    assert!(settings.is_some());
    let (edit, merged) = doc::merge_layers(&arena, page, &[folder, shadow]).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(shown(&arena, page), before);
    detached(&arena, merged);
    let fresh = layer::prepare(&arena, page, merged, None).unwrap();
    assert_eq!(fresh.source_id(), merged);
    assert_eq!(fresh.shadow(), None);
    assert!(history.undo(&mut arena).unwrap());
    let restored = layer::prepare(&arena, page, shadow, None).unwrap();
    assert_eq!(restored.source_id(), folder);
    assert_eq!(restored.settings(), settings);
    assert!(!restored.edited());
    assert_eq!(shown(&arena, page), before);
}

#[test]
fn a_detached_light_or_one_with_effects_cannot_be_baked_as_plain_pixels() {
    let (mut arena, page, base, shadow) = lit(false);
    for edit in [
        doc::set(shadow, "shade.source", Value::Entity(page)),
        doc::set(shadow, picture::CLIP, false),
        doc::set(shadow, picture::BLEND, "normal"),
        doc::set(base, picture::CLIP, true),
        doc::set(base, crate::effects::COLOR, true),
        doc::set(shadow, crate::effects::COLOR, true),
    ] {
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        assert!(doc::merge_down(&arena, page, shadow).is_err());
        assert!(doc::transfer_down(&arena, page, shadow).is_err());
        assert!(history.undo(&mut arena).unwrap());
    }
    let input = layer::prepare(&arena, page, shadow, None).unwrap();
    let next = input.generate(input.settings().unwrap()).unwrap();
    let (mut variation, active) = input.apply(&arena, next, true).unwrap();
    variation.apply(&mut arena).unwrap();
    for id in [active, shadow] {
        assert!(doc::merge_down(&arena, page, id).is_err());
        assert!(doc::transfer_down(&arena, page, id).is_err());
    }
}

#[test]
fn an_ordinary_multiply_layer_still_adds_coverage() {
    for command in [doc::merge_down, doc::transfer_down] {
        let (mut arena, page, base, shadow) = lit(false);
        let (mut add, ordinary) = doc::add_raster_layer(
            &arena,
            page,
            Some(base),
            "Paint".into(),
            Some([0, 0, 0, 255]),
        )
        .unwrap();
        add.apply(&mut arena).unwrap();
        doc::set(ordinary, picture::BLEND, "multiply")
            .apply(&mut arena)
            .unwrap();
        // The inserted layer cannot take the light intended for the drawing.
        assert!(command(&arena, page, shadow).is_err());
        let (mut edit, into) = command(&arena, page, ordinary).unwrap();
        edit.apply(&mut arena).unwrap();
        assert_eq!(into, base);
        assert_eq!(pixels(&arena, base)[..4], [0, 0, 0, 255]);
    }
}

#[test]
fn ordinary_paint_cannot_disappear_into_a_generated_shadow_or_take_its_source_away() {
    let (mut arena, page, base, shadow) = lit(false);
    let (mut add, paint) = doc::add_raster_layer(
        &arena,
        page,
        Some(shadow),
        "Red".into(),
        Some([255, 0, 0, 255]),
    )
    .unwrap();
    add.apply(&mut arena).unwrap();
    let before = shown(&arena, page);
    assert_eq!(before[..4], [255, 0, 0, 255]);
    for command in [doc::merge_down, doc::transfer_down] {
        assert!(command(&arena, page, paint).is_err());
    }
    assert!(doc::merge_layers(&arena, page, &[paint, shadow]).is_err());
    assert!(doc::merge_layers(&arena, page, &[paint, base]).is_err());
    assert_eq!(shown(&arena, page), before);
    let (mut under, _) = super::add_raster_layer_at(
        &arena,
        page,
        doc::key_below(&arena, page, base),
        "Under".into(),
        None,
    )
    .unwrap();
    under.apply(&mut arena).unwrap();
    let row = picture::layers(&arena, page);
    assert_ne!(row[0], base);
    for command in [doc::merge_down, doc::transfer_down] {
        assert!(command(&arena, page, base).is_err());
    }
}

#[test]
fn moving_or_enabling_another_light_never_silently_doubles_the_shadow() {
    let (mut arena, page, base, shadow) = lit(false);
    let (mut add, mid) =
        doc::add_raster_layer(&arena, page, Some(base), "Tint".into(), None).unwrap();
    add.apply(&mut arena).unwrap();
    doc::set(mid, picture::CLIP, true)
        .apply(&mut arena)
        .unwrap();
    assert!(layer::prepare(&arena, page, base, None).is_err());
    add.revert(&mut arena).unwrap();
    let mut unclip = doc::set(shadow, picture::CLIP, false);
    unclip.apply(&mut arena).unwrap();
    assert!(layer::prepare(&arena, page, base, None).is_err());
    unclip.revert(&mut arena).unwrap();
    let input = layer::prepare(&arena, page, shadow, None).unwrap();
    let (mut add, new) = input
        .apply(
            &arena,
            input.generate(input.settings().unwrap()).unwrap(),
            true,
        )
        .unwrap();
    add.apply(&mut arena).unwrap();
    doc::set(shadow, picture::VISIBLE, true)
        .apply(&mut arena)
        .unwrap();
    for target in [base, shadow, new] {
        assert!(layer::prepare(&arena, page, target, None).is_err());
    }
}

#[test]
fn variations_follow_separate_clip_boundaries_in_each_timeline_and_undo_restores_tracks() {
    use crate::anim::{self, setup};
    use sue_core::Time;
    let (mut arena, page, base, shadow) = lit(false);
    for (fps, frames) in [(12, 3), (24, 5)] {
        setup::create_timeline(&arena, page, fps, 6, &setup::Settings::of(&arena, page))
            .apply(&mut arena)
            .unwrap();
        let mut seq = anim::timeline(&arena, page).unwrap().clone();
        let index = setup::track_of_layer(&seq, shadow).unwrap();
        seq.tracks[index].clips_mut()[0].duration = Time::from_frames(frames, seq.rate);
        anim::set(page, seq, "Trim").apply(&mut arena).unwrap();
    }
    let aside = setup::timelines(&arena, page)
        .into_iter()
        .find_map(|entry| entry.aside)
        .unwrap();
    for command in [doc::merge_down, doc::transfer_down] {
        assert!(command(&arena, page, shadow).is_err());
    }
    assert!(doc::merge_layers(&arena, page, &[base, shadow]).is_err());
    let input = layer::prepare(&arena, page, shadow, None).unwrap();
    let (edit, new) = input
        .apply(
            &arena,
            input.generate(input.settings().unwrap()).unwrap(),
            true,
        )
        .unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    for redo in [false, true] {
        if redo {
            assert!(history.undo(&mut arena).unwrap());
            for owner in [page, aside] {
                assert!(
                    setup::track_of_layer(anim::timeline(&arena, owner).unwrap(), new).is_none()
                );
            }
            assert!(history.redo(&mut arena).unwrap());
        }
        for (owner, stop) in [(page, 5), (aside, 3)] {
            let seq = anim::timeline(&arena, owner).unwrap();
            for frame in 0..6 {
                let off = setup::off_clip(seq, frame);
                assert_eq!(off.contains(&shadow), frame >= stop);
                assert_eq!(off.contains(&new), frame >= stop);
            }
            let track = setup::track_of_layer(seq, new).unwrap();
            assert_eq!(seq.tracks[track].clips()[0].source, new);
        }
    }
}

#[test]
fn static_merge_retires_only_the_shadow_track_and_undo_restores_it() {
    use crate::anim::{self, setup};
    let (mut arena, page, base, shadow) = lit(false);
    setup::create_timeline(&arena, page, 12, 6, &setup::Settings::of(&arena, page))
        .apply(&mut arena)
        .unwrap();
    let before = anim::timeline(&arena, page).unwrap().clone();
    let (edit, _) = doc::merge_down(&arena, page, shadow).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let seq = anim::timeline(&arena, page).unwrap();
    assert!(setup::track_of_layer(seq, base).is_some());
    assert!(setup::track_of_layer(seq, shadow).is_none());
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(anim::timeline(&arena, page).unwrap(), &before);

    let (mut wrap, folder) = doc::folder_insert(&arena, page, &[base, shadow]).unwrap();
    wrap.apply(&mut arena).unwrap();
    use anim::motion;
    motion::key(
        &arena,
        folder,
        sue_core::Time::ZERO,
        &[(motion::POSITION_X, 0.5)],
        motion::Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    assert!(doc::merge_down(&arena, page, shadow).is_err());
    assert!(doc::transfer_down(&arena, page, shadow).is_err());
    assert!(doc::merge_layers(&arena, page, &[folder]).is_err());
}

#[test]
fn photoshop_export_warns_about_lighting_and_keeps_the_layered_artwork_intact() {
    let (arena, page, _, _) = lit(false);
    for big in [false, true] {
        let (bytes, features) = crate::psd_io::encode(&arena, page, big).unwrap();
        assert!(features.relight);
        assert!(bytes.starts_with(b"8BPS"));
    }
}
