//! Selection and undo checks for touching up a transformed animation cel.

use super::*;
use crate::anim;
use crate::canvas::with_test_layers;
use crate::select::Selection;

fn index(x: usize, y: usize) -> usize {
    y * 80 + x
}

fn drawing() -> (Vec<u8>, Selection) {
    let mut ink = vec![0; 80 * 40 * 4];
    let mut mask = vec![0; 80 * 40];
    for y in 5..25 {
        for x in 10..30 {
            if x < 20 || y < 15 {
                mask[index(x, y)] = 255;
            }
            if (12..28).contains(&x) && (7..23).contains(&y) {
                ink[index(x, y) * 4 + 3] = 255;
            }
        }
    }
    mask[index(13, 8)] = 91;
    mask[index(14, 9)] = 0;
    (ink, Selection::from_mask(80, 40, mask).unwrap())
}

fn pixels(arena: &sue_core::Arena, layer: EntityId) -> &[u8] {
    doc::raster(arena, layer).unwrap().bytes().unwrap()
}

#[test]
fn duplicate_then_mesh_keeps_the_lasso_on_the_drawing_for_touch_up() {
    let (ink, mask) = drawing();
    with_test_layers(vec![(ink.clone(), false)], |paint, cx, ids| {
        let picture = paint.picture().unwrap();
        let (create, folder, track) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, create));
        let edit = doc::set_folder(&cx.world.arena, ids[0], Some(folder)).unwrap();
        assert!(SuePaint::apply(cx, edit));
        let timeline = anim::timeline(&cx.world.arena, picture).unwrap();
        let seq = anim::assign(timeline, track, 0, Some(ids[0]), picture, 24);
        assert!(SuePaint::apply(cx, anim::set(picture, seq, "exposure")));
        paint.timeline_on = true;
        paint.pick_timing(&cx.world.arena, track, 0, false);
        paint.run("anim.cel.duplicate", cx);
        let layer = paint.layer().unwrap();
        assert_ne!(layer, ids[0]);
        assert_eq!(paint.doc().unwrap().frame, 1);
        paint.doc_mut().unwrap().set_selection(Some(mask.clone()));
        let depth = cx.history.depth();
        paint.run("edit.transform.mesh", cx);
        let session = paint.transform.as_mut().unwrap();
        assert_eq!(session.rect, [10., 5., 30., 25.]);
        let mesh = session.mesh.as_mut().unwrap();
        for point in &mut mesh.to {
            point[0] += 35.;
        }
        // Bend the upper right independently of the left edge.
        mesh.to[mesh.columns - 1][1] += 3.;
        paint.transform_preview(cx);
        paint.finish_transform(cx, true);
        assert_eq!(cx.history.depth(), depth + 1);
        let doc = paint.doc().unwrap();
        let moved = doc.selection.as_ref().unwrap().mask();
        assert_eq!(doc.last_selection.as_ref(), Some(&mask));
        assert_eq!(moved[index(13, 8)], 0);
        assert_eq!(moved[index(48, 8)], 91);
        assert_eq!(moved[index(49, 9)], 0);
        assert_eq!(moved[index(60, 20)], 0);
        assert_eq!(moved[index(46, 6)], 255, "empty margin travels too");
        assert_eq!(moved[index(64, 5)], 0, "the corner bent down");
        let moved_mask = moved.to_vec();
        let after = pixels(&cx.world.arena, layer).to_vec();
        assert_eq!(after[index(48, 8) * 4 + 3], 91);
        assert_eq!(after[index(25, 20) * 4 + 3], 255, "unselected ink");
        assert!(cx.history.undo(cx.world).unwrap());
        paint.sync_docs(&cx.world.arena);
        assert_eq!(paint.doc().unwrap().selection.as_ref(), Some(&mask));
        assert_eq!(pixels(&cx.world.arena, layer), ink);
        paint.run("edit.redo", cx);
        assert_eq!(
            paint.doc().unwrap().selection.as_ref().unwrap().mask(),
            moved_mask
        );
        assert_eq!(pixels(&cx.world.arena, layer), after);
        paint.run("edit.fill", cx);
        let finished = pixels(&cx.world.arena, layer);
        assert_eq!(finished[index(46, 6) * 4 + 3], 255);
        assert_eq!(finished[index(49, 9) * 4 + 3], 0, "hole still protects ink");
        assert_eq!(finished[index(11, 6) * 4 + 3], 0);
        assert_eq!(pixels(&cx.world.arena, ids[0]), ink);
    });
}

#[test]
fn free_transform_clips_the_lasso_to_the_canvas_and_keeps_overhanging_ink() {
    let (ink, mask) = drawing();
    with_test_layers(vec![(ink.clone(), false)], |paint, cx, ids| {
        paint.doc_mut().unwrap().set_selection(Some(mask));
        let depth = cx.history.depth();
        paint.run("edit.transform.free", cx);
        for corner in &mut paint.transform.as_mut().unwrap().corners {
            corner[0] -= 13.;
        }
        paint.finish_transform(cx, true);
        let moved = paint.doc().unwrap().selection.as_ref().unwrap();
        assert_eq!(moved.bounds(), Some([0, 5, 17, 25]));
        assert_eq!(moved.mask()[index(0, 8)], 91);
        assert_eq!(moved.mask()[index(1, 9)], 0);
        assert_eq!(moved.mask()[index(12, 20)], 0);
        let layer = paint.layer_info(&cx.world.arena).unwrap();
        assert_eq!(layer.style.offset, [-1, 0]);
        let grown = doc::raster(&cx.world.arena, ids[0]).unwrap();
        assert_eq!(grown.width(), 81);
        assert_eq!(grown.bytes().unwrap()[7 * 81 * 4 + 3], 255);
        assert_eq!(cx.history.depth(), depth + 1);
        paint.doc_mut().unwrap().set_selection(None);
        paint.run("edit.undo", cx);
        assert!(
            paint.doc().unwrap().selection.is_none(),
            "a new choice wins over the old lasso"
        );
        assert_eq!(pixels(&cx.world.arena, ids[0]), ink);
        assert_eq!(
            paint.layer_info(&cx.world.arena).unwrap().style.offset,
            [0, 0]
        );
    });
}

#[test]
fn cancelled_or_reset_transforms_leave_partial_coverage_and_history_unchanged() {
    let (ink, mask) = drawing();
    with_test_layers(vec![(ink.clone(), false)], |paint, cx, ids| {
        paint.doc_mut().unwrap().set_selection(Some(mask.clone()));
        let cursor = cx.history.cursor();
        for command in ["edit.transform.free", "edit.transform.mesh"] {
            for reset in [false, true] {
                paint.run(command, cx);
                let session = paint.transform.as_mut().unwrap();
                if let Some(mesh) = &mut session.mesh {
                    mesh.to[0][0] += 5.;
                } else {
                    session.corners[0][0] += 5.;
                }
                paint.transform_preview(cx);
                if reset {
                    paint.transform.as_mut().unwrap().reset();
                    paint.transform_preview(cx);
                    assert_eq!(pixels(&cx.world.arena, ids[0]), ink);
                }
                paint.finish_transform(cx, reset);
                assert_eq!(cx.history.cursor(), cursor);
                assert_eq!(pixels(&cx.world.arena, ids[0]), ink);
                assert_eq!(paint.doc().unwrap().selection.as_ref(), Some(&mask));
                assert!(paint.doc().unwrap().last_selection.is_none());
            }
        }
    });
}

#[test]
fn two_moves_and_a_history_jump_restore_the_right_lasso_each_time() {
    let (ink, mask) = drawing();
    with_test_layers(vec![(ink.clone(), false)], |paint, cx, ids| {
        paint.doc_mut().unwrap().set_selection(Some(mask.clone()));
        let depth = cx.history.depth();
        let mut steps = Vec::new();
        for dx in [20., 10.] {
            paint.run("edit.transform.free", cx);
            for corner in &mut paint.transform.as_mut().unwrap().corners {
                corner[0] += dx;
            }
            paint.finish_transform(cx, true);
            steps.push((
                paint.doc().unwrap().selection.clone(),
                pixels(&cx.world.arena, ids[0]).to_vec(),
            ));
        }
        assert_eq!(cx.history.depth(), depth + 2);
        assert_eq!(steps[1].0.as_ref().unwrap().bounds(), Some([40, 5, 60, 25]));
        assert!(cx.history.undo(cx.world).unwrap());
        assert!(cx.history.undo(cx.world).unwrap());
        paint.sync_docs(&cx.world.arena);
        assert_eq!(paint.doc().unwrap().selection.as_ref(), Some(&mask));
        assert_eq!(pixels(&cx.world.arena, ids[0]), ink);
        for (selection, rgba) in steps {
            paint.run("edit.redo", cx);
            assert_eq!(paint.doc().unwrap().selection, selection);
            assert_eq!(pixels(&cx.world.arena, ids[0]), rgba);
        }
        let mut replacement = Selection::new(80, 40);
        replacement.dab([5., 5.], 2., 1., 1., true);
        paint
            .doc_mut()
            .unwrap()
            .set_selection(Some(replacement.clone()));
        paint.run("edit.undo", cx);
        paint.run("edit.redo", cx);
        assert_eq!(paint.doc().unwrap().selection.as_ref(), Some(&replacement));
    });
}

#[test]
fn off_page_ink_recovers_a_soft_lasso_even_after_it_disappeared() {
    let (ink, mask) = drawing();
    with_test_layers(vec![(ink.clone(), false)], |paint, cx, ids| {
        paint.doc_mut().unwrap().set_selection(Some(mask.clone()));
        paint.run("edit.transform.free", cx);
        for corner in &mut paint.transform.as_mut().unwrap().corners {
            corner[0] -= 38.;
        }
        paint.finish_transform(cx, true);
        assert!(paint.doc().unwrap().selection.is_none());
        let moved = pixels(&cx.world.arena, ids[0]).to_vec();
        assert_ne!(moved, ink);
        paint.run("edit.undo", cx);
        assert_eq!(paint.doc().unwrap().selection.as_ref(), Some(&mask));
        assert_eq!(pixels(&cx.world.arena, ids[0]), ink);
        paint.run("edit.redo", cx);
        assert!(paint.doc().unwrap().selection.is_none());
        assert_eq!(pixels(&cx.world.arena, ids[0]), moved);
    });
}
