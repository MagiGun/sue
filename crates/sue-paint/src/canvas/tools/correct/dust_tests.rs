//! Real canvas gestures, including their target and undo history.

use super::*;
use crate::canvas::fill::tests::{SIZE, picture as ink, with_layers};
use crate::select::Selection;
use egui::{Modifiers, pos2, vec2};
use sue_core::{EntityId, txn::SetProperty};

fn index(x: u32, y: u32) -> usize {
    (y * SIZE[0] + x) as usize
}

fn select(paint: &mut SuePaint, points: &[(u32, u32, u8)]) {
    let mut mask = vec![0; (SIZE[0] * SIZE[1]) as usize];
    for &(x, y, cover) in points {
        mask[index(x, y)] = cover;
    }
    paint
        .doc_mut()
        .unwrap()
        .set_selection(Selection::from_mask(SIZE[0], SIZE[1], mask));
}

fn bytes<'a>(cx: &'a AppletContext<'_>, id: EntityId) -> &'a [u8] {
    doc::raster(&cx.world.arena, id).unwrap().bytes().unwrap()
}

fn act(paint: &mut SuePaint, cx: &mut AppletContext<'_>, name: &str, drag: Option<[Pos2; 2]>) {
    paint.toolbox.pick(Tool::CorrectLine);
    let sub = paint.toolbox.current_mut();
    *sub = SubTool::builtin(Tool::CorrectLine, name).unwrap();
    sub.amount = 2.;
    let view = Rect::from_min_size(Pos2::ZERO, vec2(SIZE[0] as f32, SIZE[1] as f32));
    let [from, to] = drag.unwrap_or([pos2(12., 10.); 2]);
    paint.press(from, Modifiers::NONE, false, view, SIZE, cx);
    if from != to {
        paint.drag(to, view, SIZE, cx);
    }
    paint.release(view, SIZE, cx);
}

#[test]
fn leftover_uses_soft_picture_coverage_on_a_moved_layer_and_undo_restores_hidden_rgb() {
    // One hole off the canvas, a pair, an unselected hole and a long
    // channel. Selecting a single point on the channel must not fill it.
    let mut art = ink(|x, y| !(y == 10 && matches!(x, 2 | 10 | 11 | 20 | 30..=40)));
    for pixel in art.as_chunks_mut::<4>().0 {
        pixel[..3].copy_from_slice(&[23, 67, 190]);
    }
    with_layers(vec![(art.clone(), false)], |paint, cx, layers| {
        let layer = layers[0];
        assert!(SuePaint::apply(
            cx,
            SetProperty::new(layer, picture::X, -4_i64)
        ));
        assert!(SuePaint::apply(
            cx,
            SetProperty::new(layer, picture::Y, 3_i64)
        ));
        paint.set_drawing_color([209, 86, 41]);
        select(paint, &[(6, 13, 128), (7, 13, 255), (26, 13, 255)]);
        let depth = cx.history.depth();
        act(paint, cx, "Fill leftover", None);
        let mut expected = art.clone();
        expected[index(10, 10) * 4..][..8].copy_from_slice(&[209, 86, 41, 128, 209, 86, 41, 255]);
        assert_eq!(bytes(cx, layer), expected.as_slice());
        assert_eq!(cx.history.depth(), depth + 1);
        cx.history.undo(cx.world).unwrap();
        assert_eq!(bytes(cx, layer), art.as_slice());
        cx.history.redo(cx.world).unwrap();
        assert_eq!(bytes(cx, layer), expected.as_slice());
    });
}

#[test]
fn dust_erases_part_of_the_original_alpha_inside_both_the_drag_and_selection() {
    let mut art = ink(|x, y| y == 10 && matches!(x, 10 | 11 | 14 | 22));
    art[index(10, 10) * 4..][..4].copy_from_slice(&[7, 18, 200, 217]);
    with_layers(vec![(art.clone(), false)], |paint, cx, layers| {
        let layer = layers[0];
        assert!(SuePaint::apply(
            cx,
            SetProperty::new(layer, picture::X, 8_i64)
        ));
        assert!(SuePaint::apply(
            cx,
            SetProperty::new(layer, picture::Y, -3_i64)
        ));
        select(paint, &[(18, 7, 128), (19, 7, 255), (30, 7, 255)]);
        let depth = cx.history.depth();
        let drag = [pos2(26., 11.), pos2(16., 4.)];
        act(paint, cx, "Remove dust", Some(drag));
        let mut expected = art.clone();
        expected[index(10, 10) * 4 + 3] = 108;
        expected[index(11, 10) * 4 + 3] = 0;
        assert_eq!(bytes(cx, layer), expected.as_slice());
        assert_eq!(cx.history.depth(), depth + 1);
        cx.history.undo(cx.world).unwrap();
        assert_eq!(bytes(cx, layer), art.as_slice());
        cx.history.redo(cx.world).unwrap();
        assert_eq!(bytes(cx, layer), expected.as_slice());
    });
}

#[test]
fn dust_and_leftover_follow_the_unlinked_gray_mask_and_keep_color_art_intact() {
    for fill in [true, false] {
        let art = ink(|x, y| x == 8 && y == 8);
        with_layers(vec![(art.clone(), false)], |paint, cx, layers| {
            let layer = layers[0];
            let (edit, mask) = doc::new_mask(&cx.world.arena, layer, |x, y| {
                let dot = y == 8 && matches!(x, 7 | 14);
                f32::from(u8::from(dot != fill))
            })
            .unwrap();
            assert!(SuePaint::apply(cx, edit));
            let unlink = doc::set_mask_linked(&cx.world.arena, layer, false).unwrap();
            assert!(SuePaint::apply(cx, unlink));
            assert!(SuePaint::apply(
                cx,
                SetProperty::new(layer, picture::X, 19_i64)
            ));
            assert!(SuePaint::apply(
                cx,
                SetProperty::new(layer, picture::ALPHA_LOCKED, true)
            ));
            paint.doc_mut().unwrap().mask_edit = true;
            let before = bytes(cx, mask).to_vec();
            let depth = cx.history.depth();
            if !fill {
                act(paint, cx, "Select garbage", None);
                let selected = paint.doc().unwrap().selection.as_ref().unwrap();
                assert_eq!(selected.at(7, 8), 1.);
                assert_eq!(selected.at(14, 8), 1.);
                assert_eq!(selected.at(26, 8), 0.);
                assert_eq!(bytes(cx, mask), before.as_slice());
                assert_eq!(cx.history.depth(), depth);
            }
            select(paint, &[(7, 8, 128)]);
            act(
                paint,
                cx,
                if fill { "Fill leftover" } else { "Remove dust" },
                None,
            );
            let mut expected = before.clone();
            expected[index(7, 8)] = if fill { 128 } else { 127 };
            assert_eq!(bytes(cx, mask), expected.as_slice());
            assert_eq!(bytes(cx, layer), art.as_slice());
            assert_eq!(cx.history.depth(), depth + 1);
            cx.history.undo(cx.world).unwrap();
            assert_eq!(bytes(cx, mask), before.as_slice());
            cx.history.redo(cx.world).unwrap();
            assert_eq!(bytes(cx, mask), expected.as_slice());
            assert_eq!(bytes(cx, layer), art.as_slice());
        });
    }
}

#[test]
fn a_picture_of_16_bits_loses_its_dust_and_keeps_its_fine_colors() {
    let art = ink(|x, y| y == 10 && (x == 10 || (20..40).contains(&x)));
    with_layers(vec![(art, false)], |paint, cx, layers| {
        let layer = layers[0];
        let picture = paint.picture().unwrap();
        let deep = SetProperty::new(picture, picture::DEPTH, 16_i64);
        assert!(SuePaint::apply(cx, deep));
        let samples = |cx: &AppletContext<'_>| {
            let raster = doc::raster_to_edit(&cx.world.arena, layer).unwrap();
            raster.samples16().unwrap()
        };
        let before = samples(cx);
        act(paint, cx, "Remove dust", None);
        let mut expected = before.clone();
        expected[index(10, 10) * 4..][..4].fill(0);
        assert_ne!(expected, before);
        assert_eq!(samples(cx), expected);
        cx.history.undo(cx.world).unwrap();
        assert_eq!(samples(cx), before);
    });
}

#[test]
fn locks_missing_mask_transparent_fill_and_empty_overlap_record_nothing() {
    let art = ink(|x, y| {
        (x == 10 && y == 10)
            || ((20..30).contains(&x) && (5..15).contains(&y) && (x, y) != (25, 10))
    });
    with_layers(vec![(art.clone(), false)], |paint, cx, layers| {
        let layer = layers[0];
        let guarded = |paint: &mut SuePaint, cx: &mut AppletContext<'_>| {
            let cursor = cx.history.cursor();
            for tool in ["Fill leftover", "Remove dust"] {
                act(paint, cx, tool, None);
                assert_eq!(bytes(cx, layer), art.as_slice());
                assert_eq!(cx.history.cursor(), cursor);
            }
        };
        paint.transparent = true;
        let depth = cx.history.depth();
        act(paint, cx, "Fill leftover", None);
        assert_eq!(cx.history.depth(), depth);
        paint.transparent = false;
        select(paint, &[(50, 10, 255)]);
        guarded(paint, cx);
        paint.doc_mut().unwrap().set_selection(None);
        paint.doc_mut().unwrap().mask_edit = true;
        guarded(paint, cx);
        paint.doc_mut().unwrap().mask_edit = false;
        let (edit, folder) =
            doc::new_folder(&cx.world.arena, paint.picture().unwrap(), Some(layer), true);
        assert!(SuePaint::apply(cx, edit));
        for (id, key, value) in [
            (layer, picture::ALPHA_LOCKED, true),
            (layer, picture::LOCKED, true),
            (folder, picture::LOCKED, true),
            (folder, picture::VISIBLE, false),
        ] {
            assert!(SuePaint::apply(cx, SetProperty::new(id, key, value)));
            guarded(paint, cx);
            cx.history.undo(cx.world).unwrap();
        }
        act(paint, cx, "Fill leftover", None);
        act(paint, cx, "Remove dust", None);
        assert_eq!(bytes(cx, layer)[index(25, 10) * 4 + 3], 255);
        assert_eq!(bytes(cx, layer)[index(10, 10) * 4 + 3], 0);
    });
}
