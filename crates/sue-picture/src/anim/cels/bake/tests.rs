use crate::anim::{self, setup};
use crate::{camera, doc, shading};
use sue_core::{Arena, EntityId, ReversibleTransaction, SueFile, Time, UndoStack};
use sue_model::{Clip, Marker, Sequence, Track, Transition, picture};

fn page() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: 16,
        height: 16,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let base = picture::layers(&arena, picture)[0];
    (arena, picture, base)
}

fn over(arena: &mut Arena, picture: EntityId, base: EntityId) -> EntityId {
    let (mut add, ink) = doc::add_raster_layer(
        arena,
        picture,
        Some(base),
        "Ink".into(),
        Some([22, 14, 31, 255]),
    )
    .unwrap();
    add.apply(arena).unwrap();
    ink
}

// The two takes have different gaps, rates and labels. A foreign row can
// use the same source ID without being a layer or cel track.
fn takes(arena: &mut Arena, picture: EntityId, layer: EntityId) -> EntityId {
    for (fps, first, name) in [(12, 1, "First"), (24, 2, "Second")] {
        setup::create_timeline(arena, picture, fps, 12, &setup::Settings::named(name))
            .apply(arena)
            .unwrap();
        let mut seq = anim::timeline(arena, picture).unwrap().clone();
        let rate = seq.rate;
        let at = |frame| Time::from_frames(frame, rate);
        let index = setup::track_of_layer(&seq, layer).unwrap();
        let row = &mut seq.tracks[index];
        row.properties.set("test.take", name);
        let clip = &mut row.clips_mut()[0];
        clip.start = at(first);
        clip.duration = at(2);
        clip.source_in = at(3);
        clip.link = 7;
        clip.properties.set("test.label", "hold");
        row.insert(Clip::new(layer, at(7), at(2)));
        let mut reference = Track::new("Reference", "video");
        reference.locked = true;
        reference.insert(Clip::new(layer, at(0), at(10)));
        seq.tracks.push(reference);
        seq.markers.push(Marker::new(at(7), name));
        seq.ensure_ids();
        let row = &mut seq.tracks[index];
        let id = row.clips()[1].id;
        row.transitions
            .push(Transition::new("dip", at(7), at(1), 0, id));
        anim::set(picture, seq, "Time the shot")
            .apply(arena)
            .unwrap();
    }
    setup::timelines(arena, picture)
        .into_iter()
        .find_map(|entry| entry.aside)
        .unwrap()
}

// Compare whole sequences, including row order, clip IDs, transitions and
// markers. Reopening must keep the alternate take as well as the active one.
fn check(
    arena: &mut Arena,
    picture: EntityId,
    (edit, result): (doc::Edit, EntityId),
    expected: impl Fn(&mut Sequence, EntityId),
) -> Arena {
    let takes: Vec<_> = setup::timelines(arena, picture)
        .into_iter()
        .map(|entry| {
            let owner = entry.aside.unwrap_or(picture);
            let old = anim::timeline(arena, owner).unwrap().clone();
            let mut new = old.clone();
            expected(&mut new, result);
            (owner, old, new)
        })
        .collect();
    let original = picture::layers(arena, picture);
    let mut history = UndoStack::new();
    history.apply(arena, edit).unwrap();
    let mut file = SueFile::new();
    file.set_arena(arena);
    let opened = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    for (owner, _, new) in &takes {
        assert_eq!(anim::timeline(arena, *owner), Some(new));
        assert_eq!(anim::timeline(&opened, *owner), Some(new));
    }
    assert!(history.undo(arena).unwrap());
    assert_eq!(picture::layers(arena, picture), original);
    for (owner, old, _) in &takes {
        assert_eq!(anim::timeline(arena, *owner), Some(old));
    }
    assert!(history.redo(arena).unwrap());
    for (owner, _, new) in &takes {
        assert_eq!(anim::timeline(arena, *owner), Some(new));
    }
    assert!(history.undo(arena).unwrap());
    opened
}

fn replace(seq: &mut Sequence, old: EntityId, new: EntityId) {
    let index = setup::track_of_layer(seq, old).unwrap();
    let row = &mut seq.tracks[index];
    row.properties.set(setup::TRACK_LAYER, new);
    row.clips_mut()[0].source = new;
    row.clips_mut()[1].source = new;
    assert!(setup::off_clip(seq, 4).contains(&new));
    assert!(!setup::off_clip(seq, 7).contains(&new));
}

fn remove(seq: &mut Sequence, old: EntityId) {
    let index = setup::track_of_layer(seq, old).unwrap();
    seq.tracks.remove(index);
}

#[test]
fn rasterizing_keeps_split_exposures_and_does_not_rewrite_foreign_sources() {
    let (mut arena, picture, base) = page();
    let (mut add, vector) =
        doc::add_vector_layer(&arena, picture, Some(base), "Line".into()).unwrap();
    add.apply(&mut arena).unwrap();
    let other = takes(&mut arena, picture, vector);
    let mut seq = anim::timeline(&arena, other).unwrap().clone();
    let index = setup::track_of_layer(&seq, vector).unwrap();
    seq.tracks[index].insert(Clip::new(
        base,
        Time::from_frames(10, seq.rate),
        Time::from_frames(1, seq.rate),
    ));
    let seq = anim::with_folder(&seq, "Loose");
    let legacy = seq.tracks.len() - 1;
    let seq = anim::assign(&seq, legacy, 2, Some(vector), picture, 12);
    anim::set(other, seq, "Other clip")
        .apply(&mut arena)
        .unwrap();
    let bake = doc::rasterize_at(&arena, picture, vector, 2).unwrap();
    check(&mut arena, picture, bake, |seq, new| {
        replace(seq, vector, new);
        if let Some(row) = seq.tracks.get_mut(legacy) {
            row.clips_mut()[0].source = new;
        }
    });
}

#[test]
fn merging_a_folder_retires_its_children_and_camera_but_preserves_its_own_exposures() {
    let (mut arena, picture, base) = page();
    let child = over(&mut arena, picture, base);
    let (mut make, group) = doc::new_folder(&arena, picture, Some(child), true);
    make.apply(&mut arena).unwrap();
    let (mut make, camera) = camera::new_camera(&arena, picture, Some(child));
    make.apply(&mut arena).unwrap();
    assert_eq!(doc::folder_of(&arena, camera), Some(group));
    takes(&mut arena, picture, group);
    for bake in [
        doc::merge_layers_at(&arena, picture, &[group], 2).unwrap(),
        doc::rasterize_at(&arena, picture, group, 2).unwrap(),
        doc::merge_down_at(&arena, picture, group, 2).unwrap(),
    ] {
        check(&mut arena, picture, bake, |seq, new| {
            remove(seq, camera);
            remove(seq, child);
            if new == base {
                remove(seq, group);
            } else {
                replace(seq, group, new);
            }
        });
    }
}

#[test]
fn direct_merges_keep_the_lower_timing_with_or_without_a_generated_light() {
    for light in [false, true] {
        let (mut arena, picture, base) = page();
        // A flat filling the canvas has no edge to cast a shadow.
        let pixels = doc::raster_mut(&mut arena, base)
            .unwrap()
            .bytes_mut()
            .unwrap();
        for row in &mut pixels.as_chunks_mut::<{ 16 * 4 }>().0[2..13] {
            row.as_chunks_mut::<4>().0[2..13].fill([200, 100, 50, 255]);
        }
        let top = if light {
            let input = shading::layer::prepare(&arena, picture, base, None).unwrap();
            let result = input.generate(shading::Settings::default()).unwrap();
            let (mut add, shadow) = input.apply(&arena, result, false).unwrap();
            add.apply(&mut arena).unwrap();
            shadow
        } else {
            over(&mut arena, picture, base)
        };
        takes(&mut arena, picture, base);
        if light {
            assert!(doc::merge_visible_here_at(&arena, picture, 4).is_err());
        }
        for bake in [
            doc::merge_down_at(&arena, picture, top, 2).unwrap(),
            doc::merge_layers_at(&arena, picture, &[base, top], 2).unwrap(),
        ] {
            check(&mut arena, picture, bake, |seq, new| {
                assert_eq!(new, base);
                remove(seq, top);
            });
        }
    }
}

#[test]
fn dormant_layer_rows_and_live_keys_change_in_the_same_delta() {
    let (mut arena, picture, base) = page();
    let child = over(&mut arena, picture, base);
    let (mut make, cel) = doc::new_folder(&arena, picture, Some(child), true);
    make.apply(&mut arena).unwrap();
    takes(&mut arena, picture, cel);
    // Moving an ordinary group into an animation folder leaves its old
    // standalone rows dormant. The new cel row comes after both of them.
    let (mut make, folder, row) = anim::add_folder(&arena, picture, None);
    make.apply(&mut arena).unwrap();
    doc::set_folder(&arena, cel, Some(folder))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    let seq = anim::assign(seq, row, 1, Some(cel), picture, 12);
    let seq = anim::assign(&seq, row, 4, None, cel, 12);
    let seq = anim::assign(&seq, row, 7, Some(cel), picture, 12);
    anim::set(picture, seq, "Expose").apply(&mut arena).unwrap();
    for bake in [
        doc::merge_layers_at(&arena, picture, &[cel], 2).unwrap(),
        doc::rasterize_at(&arena, picture, cel, 2).unwrap(),
    ] {
        check(&mut arena, picture, bake, |seq, new| {
            if let Some(row) = anim::track_of(seq, folder) {
                seq.tracks[row].clips_mut()[0].source = new;
                // The blank's placeholder ID is deliberately left alone.
                seq.tracks[row].clips_mut()[2].source = new;
            }
            remove(seq, child);
            replace(seq, cel, new);
        });
    }
}

#[test]
fn visible_merge_leaves_hidden_rows_and_flatten_retires_only_paint_rows() {
    let (mut arena, picture, base) = page();
    let top = over(&mut arena, picture, base);
    doc::set(base, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    takes(&mut arena, picture, top);
    let copy = doc::merge_visible_at(&arena, picture, 2, false).unwrap();
    check(&mut arena, picture, copy, |_, _| {});
    let merge = doc::merge_visible_here_at(&arena, picture, 2).unwrap();
    check(&mut arena, picture, merge, |seq, _| remove(seq, top));
    let flatten = doc::merge_visible_at(&arena, picture, 2, true).unwrap();
    check(&mut arena, picture, flatten, |seq, _| {
        remove(seq, top);
        remove(seq, base);
    });
}

#[test]
fn visible_merge_preserves_a_drawing_outside_its_clip_or_its_folders_clip() {
    use crate::composite::{RenderOptions, render_view};

    for grouped in [false, true] {
        let (mut arena, picture, base) = page();
        let ink = over(&mut arena, picture, base);
        let timed = if grouped {
            let (mut make, group) = doc::new_folder(&arena, picture, Some(ink), true);
            make.apply(&mut arena).unwrap();
            group
        } else {
            ink
        };
        let other = takes(&mut arena, picture, timed);
        // At frame 1 only the alternate take shows the ink.
        let merge = doc::merge_visible_here_at(&arena, picture, 1).unwrap();
        let mut opened = check(&mut arena, picture, merge, |seq, _| remove(seq, base));
        let pixel = |arena: &Arena, frame| {
            let view = anim::frame_view(arena, picture, frame, None, Some(false)).unwrap();
            render_view(
                arena,
                picture,
                [0, 0, 1, 1],
                RenderOptions::default(),
                Some(&view),
            )
        };
        assert_eq!(pixel(&opened, 1)[3], 0);
        assert_eq!(pixel(&opened, 7), [22, 14, 31, 255]);
        setup::switch_timeline(&opened, picture, other)
            .unwrap()
            .apply(&mut opened)
            .unwrap();
        assert_eq!(pixel(&opened, 1), [22, 14, 31, 255]);
    }
}

#[test]
fn an_ambiguous_legacy_assignment_or_lock_in_another_take_blocks_removal() {
    let (mut arena, picture, base) = page();
    let top = over(&mut arena, picture, base);
    let other = takes(&mut arena, picture, top);
    let original = anim::timeline(&arena, other).unwrap().clone();
    let legacy = anim::with_folder(&original, "Loose");
    let legacy = anim::assign(&legacy, legacy.tracks.len() - 1, 2, Some(top), picture, 12);
    let mut locked = original.clone();
    let index = setup::track_of_layer(&locked, top).unwrap();
    locked.tracks[index].locked = true;
    for protected in [legacy, locked] {
        anim::set(other, protected.clone(), "Protect")
            .apply(&mut arena)
            .unwrap();
        assert!(doc::merge_down(&arena, picture, top).is_err());
        assert!(doc::merge_layers(&arena, picture, &[base, top]).is_err());
        assert!(doc::merge_visible_here_at(&arena, picture, 2).is_err());
        assert!(doc::merge_visible_at(&arena, picture, 2, true).is_err());
        assert!(doc::merge_visible_at(&arena, picture, 2, false).is_ok());
        assert_eq!(anim::timeline(&arena, other), Some(&protected));
    }
}

#[test]
fn flattening_a_world_retires_the_camera_and_its_plane_in_both_takes() {
    use crate::three::world;

    let (mut arena, picture, base) = page();
    let (mut add, world) = world::create(&arena, picture, Some(base)).unwrap();
    add.apply(&mut arena).unwrap();
    let (mut add, plane) = world::add_plane(&arena, picture, world).unwrap();
    add.apply(&mut arena).unwrap();
    takes(&mut arena, picture, world);
    assert!(doc::rasterize_at(&arena, picture, world, 2).is_err());
    let merge = doc::merge_visible_here_at(&arena, picture, 4).unwrap();
    check(&mut arena, picture, merge, |seq, _| remove(seq, base));
    let flatten = doc::merge_visible_at(&arena, picture, 2, true).unwrap();
    check(&mut arena, picture, flatten, |seq, _| {
        remove(seq, world);
        remove(seq, plane);
        remove(seq, base);
    });
    assert_eq!(world::owner(&arena, plane), Some(world));
    let mut seq = anim::timeline(&arena, picture).unwrap().clone();
    let index = setup::track_of_layer(&seq, plane).unwrap();
    seq.tracks[index].clips_mut().clear();
    anim::set(picture, seq, "Hide the plane")
        .apply(&mut arena)
        .unwrap();
    assert!(doc::merge_visible_here_at(&arena, picture, 2).is_err());
}
