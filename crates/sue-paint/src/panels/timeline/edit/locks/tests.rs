use crate::anim::editing::Selection;
use crate::canvas::with_test_layers;
use crate::dialogs::Dialog;
use crate::panels::timeline::Action;
use crate::studio::SuePaint;
use crate::{anim, doc};
use sue_core::EntityId;
use sue_model::picture;
use sue_wm::AppletContext;

/// Two drawings held over 0..4 and 4..12, with the playhead in the first hold.
fn setup(paint: &mut SuePaint, cx: &mut AppletContext<'_>) -> [EntityId; 4] {
    let pic = paint.picture().unwrap();
    let make = anim::new_timeline(&cx.world.arena, pic, 12, 12);
    assert!(SuePaint::apply(cx, make));
    let row = &anim::timeline(&cx.world.arena, pic).unwrap().tracks[0];
    let folder = anim::track_folder(row).unwrap();
    let mut add = |frame| {
        let (edit, cel) = anim::new_cel(&cx.world.arena, pic, folder, frame).unwrap();
        assert!(SuePaint::apply(cx, edit));
        cel
    };
    let (a, b) = (add(0), add(4));
    paint.timeline_on = true;
    paint.pick_timing(&cx.world.arena, 0, 1, false);
    paint.anim_ui.selection_picture = Some(pic);
    paint.anim_ui.selection = Some(Selection::dragged(vec![0], 1, 6));
    [pic, folder, a, b]
}

fn lock_row(cx: &AppletContext<'_>, pic: EntityId, row: usize) -> doc::Edit {
    let mut seq = anim::timeline(&cx.world.arena, pic).unwrap().clone();
    seq.tracks[row].locked = true;
    anim::set(pic, seq, "Lock")
}

fn unchanged(
    paint: &mut SuePaint,
    cx: &mut AppletContext<'_>,
    attempt: impl FnOnce(&mut SuePaint, &mut AppletContext<'_>),
) {
    let picture = paint.picture().unwrap();
    let mark = cx.history.cursor();
    let layers = doc::layers(&cx.world.arena, picture);
    let timeline = anim::timeline(&cx.world.arena, picture).cloned();
    let length = anim::length(&cx.world.arena, picture);
    let focus = paint.doc().map(|doc| (doc.frame, doc.track, doc.layer));
    attempt(paint, cx);
    assert_eq!(cx.history.cursor(), mark);
    assert_eq!(doc::layers(&cx.world.arena, picture), layers);
    assert_eq!(anim::timeline(&cx.world.arena, picture), timeline.as_ref());
    assert_eq!(anim::length(&cx.world.arena, picture), length);
    assert_eq!(
        paint.doc().map(|doc| (doc.frame, doc.track, doc.layer)),
        focus
    );
}

#[test]
fn clip_commands_respect_row_parent_and_held_drawing_locks_at_execution() {
    with_test_layers(vec![], |paint, cx, _| {
        let [pic, folder, a, b] = setup(paint, cx);
        let (create, parent) = doc::new_folder(&cx.world.arena, pic, Some(folder), true);
        assert!(SuePaint::apply(cx, create));
        let mut seq = anim::timeline(&cx.world.arena, pic).unwrap().clone();
        seq.tracks
            .push(anim::setup::layer_track("Parent", parent, seq.rate, 12));
        assert!(SuePaint::apply(cx, anim::set(pic, seq, "Parent")));
        let commands = ["split", "merge", "first", "last"];
        for lock in [
            lock_row(cx, pic, 0),
            lock_row(cx, pic, 1),
            doc::set(folder, picture::LOCKED, true),
            doc::set(parent, picture::LOCKED, true),
            doc::set(a, picture::LOCKED, true),
            doc::set(pic, picture::LOCKED, true),
        ] {
            assert!(SuePaint::apply(cx, lock));
            for command in commands {
                unchanged(paint, cx, |paint, cx| paint.timeline_clip(cx, command));
            }
            assert!(cx.undo(false).unwrap());
        }
        for command in commands {
            let depth = cx.history.depth();
            paint.timeline_clip(cx, command);
            assert_eq!(cx.history.depth(), depth + 1, "{command}");
            let seq = anim::timeline(&cx.world.arena, pic).unwrap();
            let row = &seq.tracks[0];
            let at = |frame| anim::cel_at(row, seq.rate, frame);
            match command {
                "split" => assert!(anim::keys(row, seq.rate).contains(&(1, Some(a)))),
                "merge" => assert_eq!((at(6), at(7)), (Some(a), Some(b))),
                "first" => assert_eq!((at(0), at(1)), (None, Some(a))),
                "last" => assert_eq!((at(1), at(2), at(4)), (Some(a), None, Some(b))),
                _ => unreachable!(),
            }
            assert!(cx.undo(false).unwrap());
        }
    });
}

#[test]
fn merge_checks_every_drawing_in_its_range_but_a_neighbor_can_still_split() {
    with_test_layers(vec![], |paint, cx, _| {
        let [pic, _, a, b] = setup(paint, cx);
        let (wrap, group) = doc::new_folder(&cx.world.arena, pic, Some(b), true);
        assert!(SuePaint::apply(cx, wrap));
        let seq = anim::timeline(&cx.world.arena, pic).unwrap();
        let changed = anim::assign(seq, 0, 4, Some(group), pic, 12);
        assert!(SuePaint::apply(cx, anim::set(pic, changed, "Group")));
        assert!(SuePaint::apply(cx, doc::set(b, picture::LOCKED, true)));
        unchanged(paint, cx, |paint, cx| paint.timeline_clip(cx, "merge"));
        paint.timeline_clip(cx, "split");
        let seq = anim::timeline(&cx.world.arena, pic).unwrap();
        assert_eq!(
            anim::keys(&seq.tracks[0], seq.rate),
            [(0, Some(a)), (1, Some(a)), (4, Some(group))]
        );
    });
}

#[test]
fn cross_folder_placement_checks_both_sides_before_the_source_moves() {
    with_test_layers(vec![], |paint, cx, _| {
        let [pic, folder, a, _] = setup(paint, cx);
        let (add, other, row) = anim::add_folder(&cx.world.arena, pic, None);
        assert!(SuePaint::apply(cx, add));
        let (add, source) = anim::new_cel(&cx.world.arena, pic, other, 0).unwrap();
        assert!(SuePaint::apply(cx, add));
        for lock in [
            lock_row(cx, pic, 0),
            lock_row(cx, pic, row),
            doc::set(source, picture::LOCKED, true),
            doc::set(a, picture::LOCKED, true),
        ] {
            assert!(SuePaint::apply(cx, lock));
            unchanged(paint, cx, |paint, cx| {
                paint.place_layer_on_cel(cx, 0, 1, source)
            });
            assert_eq!(doc::folder_of(&cx.world.arena, source), Some(other));
            assert!(cx.undo(false).unwrap());
        }
        let depth = cx.history.depth();
        paint.place_layer_on_cel(cx, 0, 1, source);
        assert_eq!(cx.history.depth(), depth + 1);
        let seq = anim::timeline(&cx.world.arena, pic).unwrap();
        assert_eq!(anim::cel_at(&seq.tracks[0], seq.rate, 1), Some(source));
        assert_eq!(doc::folder_of(&cx.world.arena, source), Some(folder));
        assert!(cx.undo(false).unwrap());
        assert_eq!(doc::folder_of(&cx.world.arena, source), Some(other));
        let seq = anim::timeline(&cx.world.arena, pic).unwrap();
        assert_eq!(anim::cel_at(&seq.tracks[row], seq.rate, 0), Some(source));
    });
}

#[test]
fn assignment_and_drag_check_both_drawings_even_when_the_previous_hold_grows() {
    with_test_layers(vec![], |paint, cx, _| {
        let [pic, _, a, b] = setup(paint, cx);
        let actions = [
            Action::Assign {
                track: 0,
                frame: 1,
                cel: Some(b),
            },
            Action::MoveKey {
                track: 0,
                from: 4,
                to: 5,
            },
            Action::MoveKey {
                track: 0,
                from: 4,
                to: 2,
            },
        ];
        for id in [a, b] {
            assert!(SuePaint::apply(cx, doc::set(id, picture::LOCKED, true)));
            for action in actions.clone() {
                unchanged(paint, cx, |paint, cx| paint.timeline_action(cx, action));
            }
            assert!(cx.undo(false).unwrap());
        }
        for (action, frame) in actions.into_iter().zip([1, 5, 2]) {
            paint.timeline_action(cx, action);
            let seq = anim::timeline(&cx.world.arena, pic).unwrap();
            assert_eq!(anim::cel_at(&seq.tracks[0], seq.rate, frame - 1), Some(a));
            assert_eq!(anim::cel_at(&seq.tracks[0], seq.rate, frame), Some(b));
            assert!(cx.undo(false).unwrap());
        }
    });
}

#[test]
fn standalone_clip_checks_its_own_row_and_layer() {
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, layers| {
        let [pic, _, _, _] = setup(paint, cx);
        let layer = layers[0];
        let mut seq = anim::timeline(&cx.world.arena, pic).unwrap().clone();
        seq.tracks
            .push(anim::setup::layer_track("Bg", layer, seq.rate, 12));
        assert!(SuePaint::apply(cx, anim::set(pic, seq, "Background")));
        paint.pick_timing(&cx.world.arena, 1, 1, false);
        for lock in [lock_row(cx, pic, 1), doc::set(layer, picture::LOCKED, true)] {
            assert!(SuePaint::apply(cx, lock));
            unchanged(paint, cx, |paint, cx| paint.timeline_clip(cx, "split"));
            assert!(cx.undo(false).unwrap());
        }
        let lock = lock_row(cx, pic, 0);
        assert!(SuePaint::apply(cx, lock));
        paint.timeline_clip(cx, "split");
        assert_eq!(
            anim::timeline(&cx.world.arena, pic).unwrap().tracks[1]
                .clips()
                .len(),
            2
        );
    });
}

#[test]
fn grouped_layer_and_photoshop_drops_check_later_exposures_before_inserting() {
    use sue_io::psd::{Psd, PsdLayer, encode_psd};
    with_test_layers(
        vec![(vec![0; 80 * 40 * 4], false); 2],
        |paint, cx, layers| {
            let [_, folder, a, b] = setup(paint, cx);
            paint.pick_timing(&cx.world.arena, 0, 3, false);
            assert_eq!(paint.layer(), Some(a));
            let drop_allowed = |paint: &SuePaint, cx: &AppletContext<'_>, items: &[EntityId]| {
                paint.layer_drop_editable(&cx.world.arena, items, folder, anim::DropPlace::Into)
            };
            let document = Psd {
                width: 2,
                height: 2,
                layers: vec![PsdLayer::pixels("Line", 0, 0, 2, 2, vec![255; 16]); 2],
                merged: vec![255; 16],
                ..Psd::default()
            };
            let bytes = encode_psd(&document, false).unwrap();
            assert!(SuePaint::apply(cx, doc::set(b, picture::LOCKED, true)));
            assert!(drop_allowed(paint, cx, &layers[..1]));
            assert!(!drop_allowed(paint, cx, &layers));
            unchanged(paint, cx, |paint, cx| {
                assert!(
                    paint
                        .open_bytes(cx, "layers.psd".as_ref(), &bytes, true)
                        .is_err()
                );
            });
            // Each two-layer file fits separately. Together they reach a
            // protected third frame. Refuse before creating either pair.
            paint.pick_timing(&cx.world.arena, 0, 2, false);
            let paths = [1, 2].map(|n| {
                let path = std::env::temp_dir().join(format!("sue-locked-{a}-{n}.psd"));
                std::fs::write(&path, &bytes).unwrap();
                path
            });
            paint.ask_import_many(cx, paths.to_vec());
            let Some(Dialog::ImportMany(many)) = paint.dialog.take() else {
                panic!("Expected the layer import dialog");
            };
            unchanged(paint, cx, |paint, cx| paint.import_many_ok(cx, &many));
            for path in paths {
                std::fs::remove_file(path).unwrap();
            }
            assert!(cx.undo(false).unwrap());
            assert!(drop_allowed(paint, cx, &layers));
            paint
                .open_bytes(cx, "layers.psd".as_ref(), &bytes, true)
                .unwrap();
            assert_eq!(paint.unkeyed_cels(&cx.world.arena).unwrap().len(), 2);
        },
    );
}

#[test]
fn single_image_and_delayed_auto_keying_recheck_the_live_row() {
    with_test_layers(vec![], |paint, cx, _| {
        let [pic, folder, _, _] = setup(paint, cx);
        let row_lock = lock_row(cx, pic, 0);
        assert!(SuePaint::apply(cx, row_lock));
        let tile = sue_core::RasterTile2D::new(2, 2, sue_core::PixelFormat::Rgba8).unwrap();
        let png = sue_io::encode_png(&tile).unwrap();
        unchanged(paint, cx, |paint, cx| {
            assert!(
                paint
                    .open_bytes(cx, "image.png".as_ref(), &png, true)
                    .is_err()
            );
        });
        assert!(cx.undo(false).unwrap());
        let before = paint.unkeyed_cels(&cx.world.arena);
        let recorded = cx.history.len();
        let (spawn, _) =
            doc::add_raster_layer(&cx.world.arena, pic, Some(folder), "Loose".into(), None)
                .unwrap();
        assert!(SuePaint::apply(cx, spawn));
        let row_lock = lock_row(cx, pic, 0);
        assert!(SuePaint::apply(cx, row_lock));
        unchanged(paint, cx, |paint, cx| {
            paint.cel_new_layers(cx, before.as_deref(), recorded)
        });
    });
}

#[test]
fn layer_import_rechecks_all_destinations_after_the_dialog_opens() {
    with_test_layers(vec![], |paint, cx, _| {
        use sue_core::{PixelFormat, RasterTile2D};
        let [pic, folder, a, b] = setup(paint, cx);
        paint.pick_timing(&cx.world.arena, 0, 3, false);
        paint.doc_mut().unwrap().layer = Some(a);
        let png =
            sue_io::encode_png(&RasterTile2D::new(2, 2, PixelFormat::Rgba8).unwrap()).unwrap();
        let paths = [1, 2].map(|i| {
            let path = std::env::temp_dir().join(format!("sue-locked-{pic}-{i}.png"));
            std::fs::write(&path, &png).unwrap();
            path
        });
        paint.ask_import_many(cx, paths.to_vec());
        let Some(Dialog::ImportMany(mut many)) = paint.dialog.take() else {
            panic!("Expected the layer import dialog");
        };
        for lock in [lock_row(cx, pic, 0), doc::set(b, picture::LOCKED, true)] {
            assert!(SuePaint::apply(cx, lock));
            unchanged(paint, cx, |paint, cx| paint.import_many_ok(cx, &many));
            assert!(cx.undo(false).unwrap());
        }
        let depth = cx.history.depth();
        paint.import_many_ok(cx, &many);
        assert_eq!(cx.history.depth(), depth + 1);
        let seq = anim::timeline(&cx.world.arena, pic).unwrap();
        let cels = anim::cels(&cx.world.arena, pic, folder);
        assert_eq!(cels.len(), 4);
        let exposed = |frame| anim::cel_at(&seq.tracks[0], seq.rate, frame).unwrap();
        assert!(![a, b].contains(&exposed(3)));
        assert!(![a, b, exposed(3)].contains(&exposed(4)));
        assert!(cx.undo(false).unwrap());
        assert_eq!(anim::cels(&cx.world.arena, pic, folder).len(), 2);
        // Frames creates a sibling of the animation folder. Only its actual
        // parent controls the new folder, not the row next to it.
        paint.doc_mut().unwrap().layer = Some(a);
        many.how = crate::studio::import_many::ImportAs::Frames;
        let (wrap, parent) = doc::new_folder(&cx.world.arena, pic, Some(folder), true);
        assert!(SuePaint::apply(cx, wrap));
        let lock = lock_row(cx, pic, 0);
        assert!(SuePaint::apply(cx, lock));
        assert!(SuePaint::apply(cx, doc::set(parent, picture::LOCKED, true)));
        unchanged(paint, cx, |paint, cx| paint.import_many_ok(cx, &many));
        assert!(cx.undo(false).unwrap());
        let old = anim::timeline(&cx.world.arena, pic).unwrap().tracks[0].clone();
        paint.import_many_ok(cx, &many);
        for path in paths {
            std::fs::remove_file(path).unwrap();
        }
        let seq = anim::timeline(&cx.world.arena, pic).unwrap();
        assert_eq!(seq.tracks[0], old);
        assert_eq!(seq.tracks.len(), 2);
        let sibling = anim::track_folder(&seq.tracks[1]).unwrap();
        assert_eq!(doc::folder_of(&cx.world.arena, sibling), Some(parent));
    });
}
