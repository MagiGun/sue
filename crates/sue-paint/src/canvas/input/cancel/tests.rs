//! Interrupt real canvas gestures between pointer-down and release.
//! Compare the stored pixels and properties, not just the overlays.

use super::*;
use crate::canvas::fill::tests::{SIZE, picture as ink, with_layers};
use crate::select::Selection;
use crate::tools::Tool;
use crate::transform_ui::{FrameGrip, Pivot};
use egui::{Modifiers, Pos2, Rect, TouchPhase, pos2, vec2};

fn viewport() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(SIZE[0] as f32, SIZE[1] as f32))
}

fn touch(paint: &mut SuePaint, cx: &mut AppletContext<'_>, id: u64, phase: TouchPhase) {
    let p = if phase == TouchPhase::Start {
        pos2(20., 18.)
    } else {
        pos2(38., 22.)
    };
    paint.track_touch(id, phase, p, 0., viewport(), SIZE, cx);
}

fn begin(paint: &mut SuePaint, cx: &mut AppletContext<'_>) {
    touch(paint, cx, 1, TouchPhase::Start);
    paint.press(pos2(20., 18.), Modifiers::NONE, false, viewport(), SIZE, cx);
    touch(paint, cx, 1, TouchPhase::Move);
    paint.drag(pos2(38., 22.), viewport(), SIZE, cx);
}

fn pixels(cx: &AppletContext<'_>, layer: EntityId) -> Vec<u8> {
    doc::raster(&cx.world.arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec()
}

fn position(cx: &AppletContext<'_>, layer: EntityId) -> [Option<Value>; 2] {
    let entity = cx.world.arena.get_by_id(layer).unwrap();
    [picture::X, picture::Y].map(|key| entity.property(key).cloned())
}

#[test]
fn pinch_and_android_cancel_reverse_a_move_without_touching_history() {
    with_layers(vec![(ink(|_, _| true), false); 2], |paint, cx, layers| {
        cx.world
            .arena
            .get_by_id_mut(layers[0])
            .unwrap()
            .properties_mut()
            .set(picture::X, 3_i64);
        cx.world
            .arena
            .get_by_id_mut(layers[1])
            .unwrap()
            .properties_mut()
            .remove(picture::Y);
        paint.doc_mut().unwrap().picked = vec![layers[0]];
        paint.toolbox.pick(Tool::MoveLayer);
        let sub = paint.toolbox.current_mut();
        sub.move_clicked = false;
        sub.move_in_selection = false;
        let before = layers
            .iter()
            .map(|&id| position(cx, id))
            .collect::<Vec<_>>();
        let cursor = cx.history.cursor();
        for pinch in [true, false] {
            begin(paint, cx);
            for (index, &layer) in layers.iter().enumerate() {
                assert_ne!(position(cx, layer), before[index]);
            }
            if pinch {
                touch(paint, cx, 2, TouchPhase::Start);
                touch(paint, cx, 2, TouchPhase::End);
                touch(paint, cx, 1, TouchPhase::End);
            } else {
                touch(paint, cx, 1, TouchPhase::Cancel);
            }
            assert!(paint.gesture.is_none());
            assert!(paint.touches.is_empty());
            assert_eq!(cx.history.cursor(), cursor);
            for (index, &layer) in layers.iter().enumerate() {
                assert_eq!(position(cx, layer), before[index]);
            }
        }
        // The next deliberate drag must still be one ordinary undo step.
        begin(paint, cx);
        touch(paint, cx, 1, TouchPhase::End);
        paint.release(viewport(), SIZE, cx);
        assert_ne!(cx.history.cursor(), cursor);
        assert!(cx.undo(false).unwrap());
        assert_eq!(cx.history.cursor(), cursor);
        for (index, &layer) in layers.iter().enumerate() {
            assert_eq!(position(cx, layer), before[index]);
        }
    });
}

#[test]
fn selection_cancel_preserves_reselect_and_exits_a_private_move() {
    with_layers(vec![(ink(|x, _| x < 30), false)], |paint, cx, layers| {
        let cursor = cx.history.cursor();
        let layer = layers[0];
        let before = pixels(cx, layer);
        let selected = Selection::all(SIZE[0], SIZE[1]);
        let older = Selection::new(SIZE[0], SIZE[1]);
        let doc = paint.doc_mut().unwrap();
        doc.selection = Some(selected.clone());
        doc.last_selection = Some(older.clone());
        paint.toolbox.pick(Tool::Select);
        paint.toolbox.current_mut().mode = 5;
        begin(paint, cx);
        assert_ne!(paint.doc().unwrap().selection.as_ref(), Some(&selected));
        touch(paint, cx, 1, TouchPhase::Cancel);
        assert_eq!(paint.doc().unwrap().selection.as_ref(), Some(&selected));
        assert_eq!(paint.doc().unwrap().last_selection.as_ref(), Some(&older));
        paint.toolbox.pick(Tool::MoveLayer);
        let sub = paint.toolbox.current_mut();
        sub.move_clicked = false;
        sub.move_in_selection = false;
        begin(paint, cx);
        assert!(paint.move_lift && paint.transform.is_some());
        touch(paint, cx, 1, TouchPhase::Cancel);
        assert!(!paint.move_lift && paint.transform.is_none());
        assert_eq!(paint.doc().unwrap().selection.as_ref(), Some(&selected));
        assert_eq!(pixels(cx, layer), before);
        assert_eq!(cx.history.cursor(), cursor);
    });
}

#[test]
fn explicit_transform_and_warp_survive_the_cancel_of_one_drag() {
    with_layers(
        vec![(
            ink(|x, y| (5..60).contains(&x) && (4..33).contains(&y)),
            false,
        )],
        |paint, cx, layers| {
            let cursor = cx.history.cursor();
            let original = pixels(cx, layers[0]);
            paint.start_transform_in(cx, crate::transform::Mode::ScaleRotate, false);
            let session = paint.transform.as_mut().unwrap();
            session.center = [34., 19.];
            session.scale = [0.72, 0.68];
            session.angle = 0.13;
            session.pivot = Pivot::Free;
            session.pivot_at = [37.25, 15.75];
            let quad = session.quad();
            paint.transform_preview(cx);
            let prior = pixels(cx, layers[0]);
            begin(paint, cx);
            assert_ne!(paint.transform.as_ref().unwrap().quad(), quad);
            touch(paint, cx, 1, TouchPhase::Cancel);
            let restored = paint.transform.as_ref().unwrap();
            assert_eq!(restored.quad(), quad);
            assert_eq!(restored.pivot_at, [37.25, 15.75]);
            assert_eq!(restored.pivot, Pivot::Free);
            assert_eq!(pixels(cx, layers[0]), prior);
            paint.finish_transform(cx, false);
            assert_eq!(pixels(cx, layers[0]), original);
            paint.start_warp(cx);
            paint.transform_prefs.puppet.click_adds_pins = true;
            begin(paint, cx);
            assert_eq!(paint.warp.as_ref().unwrap().pins.len(), 1);
            touch(paint, cx, 1, TouchPhase::Cancel);
            assert!(paint.warp.as_ref().unwrap().pins.is_empty());
            assert_eq!(pixels(cx, layers[0]), original);
            assert_eq!(cx.history.cursor(), cursor);
        },
    );
}

#[test]
fn interrupted_ruler_light_table_and_key_preview_restore_raw_properties() {
    with_layers(vec![(ink(|_, _| true), false)], |paint, cx, layers| {
        let picture = paint.picture().unwrap();
        let layer = layers[0];
        let cursor = cx.history.cursor();
        let handle = crate::rulers::Handle::LinearEnd(0);
        let initial = "12.00,15.00,31.00,14.00";
        paint.gesture = Some(Gesture::RulerHandle {
            picture,
            handle,
            before: Some(initial.into()),
        });
        let property = |arena: &Arena, id: EntityId, key: &str| {
            arena.get_by_id(id).unwrap().property(key).cloned()
        };
        cx.world
            .arena
            .get_by_id_mut(picture)
            .unwrap()
            .properties_mut()
            .set(handle.key(), "25,24,31,14");
        paint.abandon_touch(cx);
        assert_eq!(
            property(&cx.world.arena, picture, handle.key()),
            Some(initial.into())
        );

        let quad = [[0., 0.], [80., 0.], [80., 40.], [0., 40.]];
        paint.gesture = Some(Gesture::LightTable {
            layers: vec![crate::anim::LightPlacement::read(&cx.world.arena, None, layer).unwrap()],
            preview: None,
            centre: [3.25, -2.],
            start: pos2(12., 12.),
            grip: FrameGrip::Inside,
            quad,
        });
        paint.drag(pos2(18., 16.), viewport(), SIZE, cx);
        assert!(property(&cx.world.arena, layer, crate::anim::PLACE).is_some());
        paint.abandon_touch(cx);
        assert!(property(&cx.world.arena, layer, crate::anim::PLACE).is_none());
        assert_eq!(paint.light_centre, [3.25, -2.]);

        let before = position(cx, layer);
        let mut edit = doc::Edit::new("Preview").then(sue_core::txn::SetProperty::new(
            layer,
            picture::X,
            37_i64,
        ));
        edit.apply(&mut cx.world.arena).unwrap();
        paint.gesture = Some(Gesture::Keyed {
            layer,
            start: [10., 12.],
            base: crate::anim::motion::Pose::still(SIZE),
            grip: FrameGrip::Inside,
            quad,
            preview: Some(Box::new(edit)),
        });
        assert_ne!(position(cx, layer), before);
        paint.abandon_touch(cx);
        assert_eq!(position(cx, layer), before);
        assert_eq!(cx.history.cursor(), cursor);
    });
}

#[test]
fn shift_and_trace_changes_only_the_picked_reference_and_cancels_cleanly() {
    use crate::anim;
    with_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let edit = anim::new_timeline(&cx.world.arena, picture, 12, 12);
        assert!(SuePaint::apply(cx, edit));
        let sequence = anim::timeline(&cx.world.arena, picture).unwrap();
        let folder = anim::track_folder(&sequence.tracks[0]).unwrap();
        let [a, b, c] = [0, 4, 8].map(|frame| {
            let (edit, cel) = anim::new_cel(&cx.world.arena, picture, folder, frame).unwrap();
            assert!(SuePaint::apply(cx, edit));
            cel
        });
        let doc = paint.doc_mut().unwrap();
        doc.layer = Some(b);
        doc.frame = 5;
        doc.track = 0;
        paint.viewport = viewport();
        let original = [a, b, c].map(|id| (position(cx, id), pixels(cx, id)));
        let depth = cx.history.depth();
        for command in [
            "anim.light_table.previous",
            "anim.light_table.next",
            "anim.light_table.previous",
        ] {
            assert!(paint.anim_command(command, cx));
        }
        assert_eq!(
            cx.history.depth(),
            depth + 2,
            "register each reference once"
        );
        assert_eq!(anim::light_table(&cx.world.arena, b), [a, c]);
        assert_eq!(paint.layer(), Some(b));
        assert_eq!(paint.doc().unwrap().frame, 5);
        assert!(paint.light_tool && paint.light_cel && paint.light_table);
        let place = |arena: &Arena, id| {
            anim::LightPlacement::read(arena, Some(b), id)
                .unwrap()
                .place
        };
        let drag = |paint: &mut SuePaint, cx: &mut AppletContext<'_>| {
            paint.press(pos2(40., 20.), Modifiers::NONE, false, viewport(), SIZE, cx);
            paint.drag(pos2(43., 21.), viewport(), SIZE, cx);
            paint.drag(pos2(50., 22.), viewport(), SIZE, cx);
        };
        drag(paint, cx);
        assert_eq!(place(&cx.world.arena, a).dx, 10.0);
        assert!(place(&cx.world.arena, c).is_still());
        paint.abandon_touch(cx);
        assert!(place(&cx.world.arena, a).is_still());
        assert_eq!(cx.history.depth(), depth + 2);
        drag(paint, cx);
        paint.release(viewport(), SIZE, cx);
        assert_eq!(
            cx.history.depth(),
            depth + 3,
            "two drag updates are one step"
        );
        cx.history.undo(cx.world).unwrap();
        assert!(place(&cx.world.arena, a).is_still());
        cx.history.redo(cx.world).unwrap();
        assert_eq!(place(&cx.world.arena, a).dx, 10.0);
        assert!(paint.anim_command("anim.light_table.all", cx));
        assert_eq!(paint.light_placements(&cx.world.arena, false).len(), 2);
        drag(paint, cx);
        paint.release(viewport(), SIZE, cx);
        assert_eq!(place(&cx.world.arena, a).dx, 20.0);
        assert_eq!(place(&cx.world.arena, c).dx, 10.0);
        assert!(paint.anim_command("anim.light_table.next", cx));
        assert!(paint.anim_command("anim.light_table.reset", cx));
        assert_eq!(place(&cx.world.arena, a).dx, 20.0);
        assert!(place(&cx.world.arena, c).is_still());
        let hidden = anim::LightEntry {
            shown: false,
            opacity: 0.25,
            mode: anim::EntryMode::Own,
        };
        let edit = anim::set_entry(&cx.world.arena, b, anim::LIGHT_TABLE, c, hidden).unwrap();
        assert!(SuePaint::apply(cx, edit));
        assert!(paint.light_table_box(&cx.world.arena).is_none());
        drag(paint, cx);
        assert!(
            paint.gesture.is_none(),
            "no fallthrough to the drawing tool"
        );
        assert!(paint.anim_command("anim.light_table.all", cx));
        assert_eq!(paint.light_placements(&cx.world.arena, false).len(), 1);
        assert!(paint.anim_command("anim.light_table.next", cx));
        assert_eq!(
            anim::entry(&cx.world.arena, b, anim::LIGHT_TABLE, c),
            anim::LightEntry {
                shown: true,
                ..hidden
            }
        );
        assert!(paint.anim_command("anim.light_table.reset_all", cx));
        assert!(place(&cx.world.arena, a).is_still());
        assert!(paint.anim_command("anim.light_table.tool", cx));
        assert!(
            !paint.light_tool && paint.light_table,
            "draw while the reference stays up"
        );
        assert!(paint.anim_command("anim.light_table", cx));
        assert!(paint.light_table_box(&cx.world.arena).is_none());
        assert_eq!(
            [a, b, c].map(|id| (position(cx, id), pixels(cx, id))),
            original
        );
    });
}

#[test]
fn shift_all_needs_a_target_and_switching_pictures_frees_the_pen() {
    use crate::anim;
    with_layers(vec![], |paint, cx, _| {
        let still = paint.picture().unwrap();
        let (create, shot) = doc::create(&doc::NewPicture {
            width: SIZE[0],
            height: SIZE[1],
            ..Default::default()
        })
        .unwrap();
        assert!(SuePaint::apply(cx, create));
        paint.activate(&cx.world.arena, shot);
        let timeline = anim::new_timeline(&cx.world.arena, shot, 12, 12);
        assert!(SuePaint::apply(cx, timeline));
        let row = &anim::timeline(&cx.world.arena, shot).unwrap().tracks[0];
        let folder = anim::track_folder(row).unwrap();
        let [_, current] = [0, 4].map(|at| {
            let (edit, cel) = anim::new_cel(&cx.world.arena, shot, folder, at).unwrap();
            assert!(SuePaint::apply(cx, edit));
            cel
        });
        let doc = paint.doc_mut().unwrap();
        doc.frame = 5;
        doc.track = 0;
        doc.layer = Some(current);
        paint.toolbox.pick(Tool::Pen);
        let all = "anim.light_table.all";
        assert!(!paint.state(all, &sue_wm::Facts::of(cx)).enabled);
        paint.run(all, cx);
        assert!(!paint.light_tool);
        paint.run("anim.light_table.previous", cx);
        assert!(paint.light_tool && paint.state(all, &sue_wm::Facts::of(cx)).enabled);
        let depth = cx.history.depth();
        paint.light_opacity = 0.;
        assert!(!paint.state(all, &sue_wm::Facts::of(cx)).enabled);
        let picked = paint.picked_light(&cx.world.arena);
        paint.run(all, cx);
        assert_eq!(paint.picked_light(&cx.world.arena), picked);
        paint.press(pos2(40., 20.), Modifiers::NONE, false, viewport(), SIZE, cx);
        assert!(paint.gesture.is_none());
        assert!(paint.light_tool);
        paint.run("window.next_tab", cx);
        assert_eq!(paint.picture(), Some(still));
        assert!(!paint.light_tool);
        paint.press(pos2(40., 20.), Modifiers::NONE, false, viewport(), SIZE, cx);
        assert!(matches!(paint.gesture, Some(Gesture::Engine(_))));
        paint.abandon_touch(cx);
        paint.activate(&cx.world.arena, shot);
        assert!(!paint.light_tool);
        assert_eq!(cx.history.depth(), depth);
    });
}

#[test]
fn missing_trace_target_keeps_done_clickable_on_desktop_and_touch() {
    use egui::{Event, PointerButton, RawInput};
    with_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let timeline = crate::anim::new_timeline(&cx.world.arena, picture, 12, 12);
        assert!(SuePaint::apply(cx, timeline));
        let depth = cx.history.depth();
        for touch in [false, true] {
            let command = "anim.light_table.tool";
            paint.run(command, cx);
            assert!(paint.light_tool);
            assert!(paint.light_table_box(&cx.world.arena).is_none());
            let ctx = egui::Context::default();
            let theme = cx.theme;
            theme.apply(&ctx, None, None);
            sue_wm::widgets::set_touch(&ctx, touch);
            let area = Rect::from_min_size(Pos2::ZERO, vec2(320., 440.));
            let mut frame = |events| {
                let input = RawInput {
                    screen_rect: Some(area),
                    events,
                    ..Default::default()
                };
                ctx.run_ui(input, |ui| {
                    let _ = crate::launchers::take(ui.ctx());
                    let viewport = paint.touch_room(ui, area, cx, theme);
                    paint.light_table_launcher(ui, viewport, SIZE, cx, theme);
                })
                .drop_without_applying_deltas();
            };
            frame(vec![]);
            let shown = crate::launchers::shown_buttons(&ctx);
            let [(name, rect)] = shown.as_slice() else {
                panic!("Expected only Done, got {shown:?}")
            };
            assert_eq!(name, command);
            let pos = rect.center();
            assert!(area.contains(pos));
            frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(vec![Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                }]);
            }
            assert!(!paint.light_tool && paint.light_table);
            assert_eq!(cx.history.depth(), depth);
        }
    });
}

#[test]
fn canceled_multilayer_vector_eraser_restores_pixels_and_keeps_paths() {
    with_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let line = crate::vector::figure_line(
            &[[8., 18.], [65., 18.]],
            crate::brush::Tip {
                size: 4.,
                ..Default::default()
            },
            [[0.; 3], [1.; 3]],
            true,
        );
        let mut layers = Vec::new();
        for title in ["first", "second"] {
            let (edit, layer) = doc::add_vector_lines(
                &cx.world.arena,
                picture,
                None,
                title.to_owned(),
                std::slice::from_ref(&line),
            )
            .unwrap();
            assert!(SuePaint::apply(cx, edit));
            layers.push(layer);
        }
        let doc = paint.doc_mut().unwrap();
        doc.layer = Some(layers[1]);
        doc.picked = vec![layers[0]];
        let cursor = cx.history.cursor();
        let before = pixels(cx, layers[0]);
        // The stored vector format makes the identity copy explicit.
        // Compare both layers with their own decoded paths before input.
        let originals: Vec<_> = layers
            .iter()
            .map(|&layer| crate::vector::layer_lines(&cx.world.arena, layer))
            .collect();
        assert!(
            originals
                .iter()
                .all(|paths| paths.len() == 1 && paths[0].samples == line.samples)
        );
        let mut eraser = paint.toolbox.current().clone();
        eraser.kind = 2;
        assert!(paint.vector_erase_layers_press(pos2(20., 18.), 8., &eraser, cx));
        paint.drag(pos2(32., 18.), viewport(), SIZE, cx);
        assert!(layers.iter().all(|&layer| pixels(cx, layer) != before));
        paint.abandon_touch(cx);
        for (layer, original) in layers.into_iter().zip(originals) {
            assert_eq!(pixels(cx, layer), before);
            assert_eq!(crate::vector::layer_lines(&cx.world.arena, layer), original);
        }
        assert_eq!(cx.history.cursor(), cursor);
    });
}

#[test]
fn blend_and_gray_mask_cancellation_restore_exact_sample_values() {
    with_layers(vec![(ink(|x, _| x < 30), false)], |paint, cx, layers| {
        let layer = layers[0];
        let cursor = cx.history.cursor();
        let before = pixels(cx, layer);
        paint.gesture = Some(Gesture::Blend {
            layer,
            before: doc::held(&cx.world.arena, layer).unwrap(),
            last: [20., 18.],
            since: 0.,
            offset: [0, 0],
            label: "Blur".into(),
            work: None,
            source: None,
        });
        doc::raster_mut(&mut cx.world.arena, layer)
            .unwrap()
            .bytes_mut()
            .unwrap()
            .fill(192);
        paint.abandon_touch(cx);
        assert_eq!(pixels(cx, layer), before);
        let values = [3, 0, 64, 255];
        *doc::raster_mut(&mut cx.world.arena, layer).unwrap() =
            sue_core::RasterTile2D::from_bytes(2, 2, sue_core::PixelFormat::Gray8, vec![12; 4])
                .unwrap();
        let held =
            sue_core::RasterTile2D::from_bytes(2, 2, sue_core::PixelFormat::Gray8, values.to_vec())
                .unwrap();
        SuePaint::restore_preview_pixels(&mut cx.world.arena, layer, held);
        assert_eq!(pixels(cx, layer), values);
        assert_eq!(cx.history.cursor(), cursor);
    });
}
