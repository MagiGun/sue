use super::super::Drawings;
use super::*;
use crate::{anim, canvas::with_test_layers, dialogs::Dialog, doc, studio::SuePaint};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, accesskit::Role, pos2, vec2};
use sue_wm::{AppletContext, ui::Density};

fn open(paint: &mut SuePaint, cx: &mut AppletContext<'_>) -> Box<Review> {
    let picture = paint.picture().unwrap();
    let timeline = anim::new_timeline(&cx.world.arena, picture, 12, 24);
    assert!(SuePaint::apply(cx, timeline));
    let sequence = anim::timeline(&cx.world.arena, picture).unwrap();
    let folder = anim::track_folder(&sequence.tracks[0]).unwrap();
    for (frame, x) in [(1, 10), (9, 30)] {
        let (add, cel) = anim::new_cel(&cx.world.arena, picture, folder, frame).unwrap();
        assert!(SuePaint::apply(cx, add));
        let raster = doc::raster_mut(&mut cx.world.arena, cel).unwrap();
        assert_eq!((raster.width(), raster.height()), (80, 40));
        let pixels = raster.bytes_mut().unwrap().as_chunks_mut::<4>().0;
        for y in 12..26 {
            pixels[y * 80 + x..y * 80 + x + 12].fill([37, 109, 186, 255]);
        }
    }
    paint.pick_timing(&cx.world.arena, 0, 2, false);
    let revision = cx.world.arena.revision();
    paint.open_between(cx);
    assert_eq!(cx.world.arena.revision(), revision);
    let Some(Dialog::Between(Drawings::Raster(review))) = paint.dialog.take() else {
        panic!("raster dialog")
    };
    review
}

struct Screen<'a> {
    ctx: egui::Context,
    theme: &'a Theme,
    width: f32,
    height: f32,
    body: Option<Rect>,
    actions: [Option<Rect>; 2],
    density: Density,
    tick: u32,
}

impl<'a> Screen<'a> {
    fn new(theme: &'a Theme, width: f32, density: Density) -> Self {
        let ctx = egui::Context::default();
        theme.apply(&ctx, None, None);
        ctx.enable_accesskit();
        Self {
            ctx,
            theme,
            width,
            height: 840.,
            body: None,
            actions: [None, None],
            density,
            tick: 0,
        }
    }

    fn frame(&mut self, review: &mut Review, arena: &Arena, events: Vec<Event>) -> Vec<Rect> {
        self.tick += 1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(self.width, self.height),
            )),
            time: Some(f64::from(self.tick) / 60.),
            events,
            ..Default::default()
        };
        let output = self.ctx.run_ui(input, |ui| {
            self.density.scope(ui, |ui| {
                if let Some(body) = self.body {
                    let mut host = ui.new_child(egui::UiBuilder::new().max_rect(body));
                    host.set_clip_rect(body);
                    let shown = egui::ScrollArea::both()
                        .min_scrolled_width(0.)
                        .min_scrolled_height(0.)
                        .max_height(body.height())
                        .auto_shrink([false, false])
                        .show(&mut host, |ui| review.show(ui, self.theme, arena));
                    assert!(shown.content_size.x <= body.width() + 1., "{body:?}");
                    assert!(shown.content_size.y <= body.height() + 1., "{body:?}");
                    assert_eq!(shown.state.clamped_offset(), egui::Vec2::ZERO);
                } else {
                    let _ = review.show(ui, self.theme, arena);
                }
                assert!(
                    ui.min_rect().width() <= self.width + 1.,
                    "{:?}",
                    ui.min_rect()
                );
            });
        });
        self.actions = [tr!("undo"), tr!("redo")].map(|name| {
            let b = output
                .platform_output
                .accesskit_update
                .as_ref()?
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == Role::Button && node.label() == Some(name.as_str())
                })?
                .1
                .bounds()?;
            Some(Rect::from_min_max(
                pos2(b.x0 as f32, b.y0 as f32),
                pos2(b.x1 as f32, b.y1 as f32),
            ))
        });
        let mut rects: Vec<_> = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Image)
            .filter_map(|(_, node)| node.bounds())
            .map(|b| {
                Rect::from_min_max(
                    pos2(b.x0 as f32, b.y0 as f32),
                    pos2(b.x1 as f32, b.y1 as f32),
                )
            })
            .filter(|r| r.width() > 100. && r.height() > 100.)
            .collect();
        output.drop_without_applying_deltas();
        rects.sort_by(|a, b| a.left().total_cmp(&b.left()));
        rects
    }

    fn gesture(&mut self, review: &mut Review, arena: &Arena, at: Pos2, to: Pos2) {
        self.gesture_with(review, arena, at, to, PointerButton::Primary);
    }
    fn gesture_with(
        &mut self,
        review: &mut Review,
        arena: &Arena,
        at: Pos2,
        to: Pos2,
        button: PointerButton,
    ) {
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button,
            modifiers: Modifiers::NONE,
        };
        for event in [
            Event::PointerMoved(at),
            press(at, true),
            Event::PointerMoved(to),
            press(to, false),
        ] {
            self.frame(review, arena, vec![event]);
        }
    }

    fn map(&mut self, review: &mut Review, arena: &Arena, last: bool) -> Map {
        let rects = self.frame(review, arena, vec![]);
        let double = self.width > 600. && matches!(review.selected.tool, Tool::Match | Tool::Masks);
        assert_eq!(rects.len(), if double { 2 } else { 1 });
        let rect = rects[usize::from(double && last)];
        let scale = self
            .ctx
            .pixels_per_point()
            .min(768. / rect.width().max(rect.height()));
        let size =
            [rect.width(), rect.height()].map(|n| (n * scale).round().clamp(1., 768.) as u32);
        Map {
            rect,
            bounds: review.plan.bitmap(arena, 0., size).unwrap().bounds,
        }
    }
}

#[test]
fn phone_and_desktop_match_a_pair_drag_a_bend_and_undo_locally() {
    for (width, density) in [(284., Density::Touch), (788., Density::Regular)] {
        with_test_layers(vec![], |paint, cx, _| {
            let mut review = open(paint, cx);
            let arena = &cx.world.arena;
            let before = arena.revision();
            let mut screen = Screen::new(cx.theme, width, density);
            assert!(!review.can_apply());
            screen.frame(&mut review, arena, vec![]);
            assert!(review.can_apply());
            let original = review.plan.clone();
            review.start_pair();
            for (last, point) in [(false, [30., 14.]), (true, [50., 14.])] {
                assert_eq!(review.selected.last, last);
                let at = screen.map(&mut review, arena, last).screen(point);
                screen.gesture(&mut review, arena, at, at);
            }
            assert!(review.pairing.is_none());
            assert_eq!(review.region().guides.len(), 2);
            let guide = review.guide().unwrap();
            assert!((guide.from[0] - 30.).abs() < 0.5 && (guide.to[0] - 50.).abs() < 0.5);
            review.change_tool(Tool::Bend);
            let at = screen
                .map(&mut review, arena, false)
                .screen(guide.point(0.5));
            screen.gesture(&mut review, arena, at, at + vec2(2., 18.));
            assert!(review.guide().unwrap().offset[1] > 2.);
            assert_eq!(review.history.len(), 2);
            assert!(!review.can_apply());
            review.undo();
            assert_eq!(review.guide(), Some(guide));
            review.undo();
            assert_eq!(review.plan, original);
            assert_eq!(arena.revision(), before);
        });
    }
}

#[test]
fn paired_keys_follow_the_available_space_and_keep_their_order() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let mut screen = Screen::new(cx.theme, 788., Density::Regular);
        review.change_tool(Tool::Match);
        for (height, stacked) in [(660., true), (210., false), (660., true)] {
            screen.height = height;
            let rects = screen.frame(&mut review, arena, vec![]);
            assert_eq!(rects.len(), 2);
            assert!(!rects[0].intersects(rects[1]));
            assert_eq!(rects[0].bottom() < rects[1].top(), stacked);
            assert_eq!(rects[0].right() < rects[1].left(), !stacked);
            let first = review.guide().unwrap().from;
            let before = review.guide().unwrap().to;
            let at = screen.map(&mut review, arena, true).screen(before);
            screen.gesture(&mut review, arena, at, at + vec2(12., 0.));
            assert_eq!(review.guide().unwrap().from, first);
            assert!(review.guide().unwrap().to[0] > before[0]);
        }
    });
}

#[test]
fn magnified_landmarks_drag_in_picture_pixels_and_fit_leaves_the_draft_unchanged() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let start = review.plan.clone();
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        review.change_tool(Tool::Match);
        for _ in 0..6 {
            review.zoom(1);
            screen.frame(&mut review, arena, vec![]);
        }
        let rect = screen.frame(&mut review, arena, vec![])[0];
        let at = rect.center();
        let dx = rect.width() * 8. / 80.;
        screen.gesture(&mut review, arena, at, at + vec2(dx, 0.));
        let moved = review.guide().unwrap();
        assert!(
            (moved.from[0] - start.regions[0].guides[0].from[0] - 1.).abs() < 0.05,
            "{moved:?}"
        );
        assert_eq!(moved.to, start.regions[0].guides[0].to);
        let empty = at - vec2(70., 0.);
        screen.gesture(&mut review, arena, empty, empty + vec2(42., 0.));
        assert_eq!(review.guide().unwrap(), moved);
        assert_eq!(review.history.len(), 1);
        review.zoom(0);
        assert!(!review.zoom_available(-1));
        assert_eq!(review.guide().unwrap(), moved);
        review.undo();
        assert_eq!(review.plan, start);
    });
}

#[test]
fn pan_includes_motion_before_the_drag_threshold_and_on_release() {
    for button in [PointerButton::Primary, PointerButton::Middle] {
        with_test_layers(vec![], |paint, cx, _| {
            let mut review = open(paint, cx);
            let arena = &cx.world.arena;
            let mut screen = Screen::new(cx.theme, 284., Density::Touch);
            review.change_tool(Tool::Match);
            let start = review.guide().unwrap();
            for _ in 0..6 {
                review.zoom(1);
            }
            let proof = screen.frame(&mut review, arena, vec![])[0];
            let at = proof.center() - vec2(70., 0.);
            let press = |pos, pressed| Event::PointerButton {
                pos,
                pressed,
                button,
                modifiers: Modifiers::NONE,
            };
            for event in [
                Event::PointerMoved(at),
                press(at, true),
                Event::PointerMoved(at + vec2(4., 0.)),
                Event::PointerMoved(at + vec2(10., 0.)),
                press(at + vec2(36., 0.), false),
            ] {
                screen.frame(&mut review, arena, vec![event]);
            }
            assert!(review.history.is_empty());
            assert_eq!(review.guide(), Some(start));
            let center = proof.center() + vec2(36., 0.);
            let dx = proof.width() * 8. / 80.;
            screen.gesture(&mut review, arena, center, center + vec2(dx, 0.));
            let moved = review.guide().unwrap();
            assert!(
                (moved.from[0] - start.from[0] - 1.).abs() < 0.05,
                "{button:?} {moved:?}"
            );
        });
    }
}

#[test]
fn a_touch_can_rest_on_a_landmark_before_moving_it() {
    use egui::{TouchDeviceId, TouchId, TouchPhase};
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        review.change_tool(Tool::Match);
        let start = review.guide().unwrap();
        let at = screen.map(&mut review, arena, false).screen(start.from);
        let touch = |pos, phase| Event::Touch {
            device_id: TouchDeviceId(7),
            id: TouchId(11),
            phase,
            pos,
            force: None,
        };
        let contact = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        screen.frame(
            &mut review,
            arena,
            vec![
                Event::PointerMoved(at),
                touch(at, TouchPhase::Start),
                contact(at, true),
            ],
        );
        // Cross the context-menu timeout with a little finger jitter.
        let resting = at + vec2(0.5, 1.);
        screen.tick += 55;
        screen.frame(
            &mut review,
            arena,
            vec![
                Event::PointerMoved(resting),
                touch(resting, TouchPhase::Move),
            ],
        );
        screen.frame(&mut review, arena, vec![]);
        assert_eq!(review.guide().unwrap(), start);
        let moved = at + vec2(12., 18.);
        screen.frame(
            &mut review,
            arena,
            vec![Event::PointerMoved(moved), touch(moved, TouchPhase::Move)],
        );
        let end = at + vec2(15., 22.);
        screen.frame(
            &mut review,
            arena,
            vec![
                touch(end, TouchPhase::End),
                Event::PointerMoved(end),
                contact(end, false),
                Event::PointerGone,
            ],
        );
        assert!(review.guide().unwrap().from[1] > start.from[1] + 3.);
        assert_eq!(review.guide().unwrap().to, start.to);
        assert_eq!(review.history.len(), 1);
        assert!(review.dragging.is_none());
        review.undo();
        assert_eq!(review.guide().unwrap(), start);
    });
}

#[test]
fn a_scale_change_while_dragging_cannot_move_a_stationary_finger() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        review.change_tool(Tool::Match);
        let start = review.guide().unwrap();
        let at = screen.map(&mut review, arena, false).screen(start.from);
        let held = at + vec2(12., 0.);
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        for event in [
            Event::PointerMoved(at),
            press(at, true),
            Event::PointerMoved(held),
        ] {
            screen.frame(&mut review, arena, vec![event]);
        }
        let before = review.guide().unwrap();
        assert_ne!(before, start);
        let scale = 0.9;
        screen.width /= scale;
        screen.height /= scale;
        screen.ctx.set_zoom_factor(screen.ctx.zoom_factor() * scale);
        let same_pixel = pos2(held.x / scale, held.y / scale);
        for event in [Event::PointerMoved(same_pixel), press(same_pixel, false)] {
            screen.frame(&mut review, arena, vec![event]);
        }
        let after = review.guide().unwrap();
        assert_eq!(before, after);
        assert_eq!(review.history.len(), 1);
        assert_eq!(after.to, start.to);
        assert!(review.dragging.is_none());
    });
}

#[test]
fn the_first_review_of_a_new_draft_shows_the_whole_canvas() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        screen.frame(&mut review, arena, vec![]);
        assert!(review.can_apply());
        review.change_tool(Tool::Match);
        for _ in 0..6 {
            review.zoom(1);
        }
        let mut guide = review.guide().unwrap();
        guide.from[0] += 1.;
        review.replace_guide(guide);
        review.change_tool(Tool::Preview);
        screen.frame(&mut review, arena, vec![]);
        assert!(review.can_apply());
        assert!(!review.zoom_available(-1));
        review.zoom(1);
        screen.frame(&mut review, arena, vec![]);
        assert!(review.can_apply());
        review.reviewed = None;
        screen.frame(&mut review, arena, vec![]);
        assert!(!review.can_apply());
        review.zoom(0);
        screen.frame(&mut review, arena, vec![]);
        assert!(review.can_apply());
    });
}

#[test]
fn a_failed_midpoint_keeps_bend_handles_available_for_correction() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        let mask = vec![[0., 0.], [8., 0.], [8., 8.], [0., 8.]];
        let guide = Guide {
            from: [4., 4.],
            to: [4., 4.],
            offset: [0., 0.],
        };
        review.add_region();
        *review.region_mut() = Region {
            first_mask: mask.clone(),
            last_mask: mask,
            guides: vec![guide],
            ..Region::default()
        };
        // Both masks cover transparent pixels only in this fixture.
        review.plan.validate(arena).unwrap();
        assert!(review.plan.bitmap(arena, 0.5, [80, 40]).is_err());
        review.change_tool(Tool::Bend);
        let at = screen.map(&mut review, arena, false).screen(guide.from);
        screen.gesture(&mut review, arena, at, at + vec2(16., 0.));
        assert_ne!(review.guide(), Some(guide));
        assert!(!review.can_apply());
        assert!(review.reviewed.is_none());
    });
}

#[test]
fn masks_keep_both_keys_editable_and_block_incomplete_drafts() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        review.change_tool(Tool::Masks);
        for last in [false, true] {
            review.selected.last = last;
            let map = screen.map(&mut review, arena, last);
            for point in [[6., 6.], [64., 6.], [64., 32.], [6., 32.]] {
                let at = map.screen(point);
                screen.gesture(&mut review, arena, at, at);
            }
            assert_eq!(review.mask(last).len(), 4);
            if !last {
                assert!(review.plan.validate(arena).is_err());
            }
        }
        review.plan.validate(arena).unwrap();
        let valid = review.plan.clone();
        review.add_region();
        review.change_tool(Tool::Preview);
        screen.frame(&mut review, arena, vec![]);
        assert!(!review.can_apply());
        review.undo();
        assert_eq!(review.plan, valid);
        review.change_tool(Tool::Preview);
        screen.frame(&mut review, arena, vec![]);
        assert!(review.can_apply());
    });
}

#[test]
fn generating_on_twos_keeps_keys_selects_the_preview_and_undoes_once() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let picture = review.picture;
        let before = cx.history.depth();
        let keys = |arena: &Arena| {
            let seq = anim::timeline(arena, picture).unwrap();
            anim::keys(&seq.tracks[0], seq.rate)
        };
        let initial = keys(&cx.world.arena);
        let mut screen = Screen::new(cx.theme, 788., Density::Regular);
        review.schedule.expose(2);
        review.schedule.timing = Timing::ALL[3];
        review.schedule.move_to(5);
        screen.frame(&mut review, &cx.world.arena, vec![]);
        assert!(review.can_apply());
        let expected = review
            .plan
            .bitmap(&cx.world.arena, review.schedule.fraction(), [80, 40])
            .unwrap();
        paint.dialog_ok(cx, Dialog::Between(Drawings::Raster(review)));
        let after = keys(&cx.world.arena);
        assert_eq!(after.len(), initial.len() + 3);
        assert!(initial.iter().all(|key| after.contains(key)));
        for frame in [3, 5, 7] {
            assert!(after.iter().any(|(f, cel)| *f == frame && cel.is_some()));
        }
        let doc = paint.doc().unwrap();
        assert_eq!(doc.frame, 5);
        let cel = doc.layer.unwrap();
        assert!(after.contains(&(5, Some(cel))));
        assert_eq!(
            doc::raster(&cx.world.arena, cel).unwrap().bytes().unwrap(),
            expected.rgba.as_slice()
        );
        assert_eq!(cx.history.depth(), before + 1);
        assert!(cx.undo(false).unwrap());
        assert_eq!(keys(&cx.world.arena), initial);
        assert!(cx.undo(true).unwrap());
        assert_eq!(keys(&cx.world.arena), after);
    });
}

#[test]
fn stale_raster_preview_reopens_the_draft_without_inserting_any_cel() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        screen.frame(&mut review, &cx.world.arena, vec![]);
        assert!(review.can_apply());
        assert!(SuePaint::apply(
            cx,
            sue_core::txn::Rename::new(review.plan.first, "Changed")
        ));
        let before = cx.history.depth();
        paint.dialog_ok(cx, Dialog::Between(Drawings::Raster(review)));
        assert_eq!(cx.history.depth(), before);
        assert!(matches!(
            &paint.dialog,
            Some(Dialog::Between(Drawings::Raster(_)))
        ));
    });
}

fn key_events(key: egui::Key, modifiers: Modifiers) -> Vec<Event> {
    let mut events = vec![Event::ModifiersChanged(modifiers)];
    events.extend([true, false].map(|pressed| Event::Key {
        key,
        pressed,
        physical_key: None,
        repeat: false,
        modifiers,
    }));
    events
}

#[test]
fn accepting_a_late_held_frame_selects_the_exposure_visible_on_threes() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let picture = review.picture;
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        review.schedule.expose(3);
        review.schedule.move_to(6);
        assert_eq!(review.schedule.frames(), [4, 7]);
        let depth = cx.history.depth();
        screen.frame(&mut review, &cx.world.arena, vec![]);
        assert!(review.can_apply());
        let expected = review
            .plan
            .bitmap(&cx.world.arena, review.schedule.fraction(), [80, 40])
            .unwrap();
        paint.dialog_ok(cx, Dialog::Between(Drawings::Raster(review)));
        let doc = paint.doc().unwrap();
        assert_eq!(doc.frame, 4);
        let cel = doc.layer.unwrap();
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        assert_eq!(anim::cel_at(&seq.tracks[0], seq.rate, 6), Some(cel));
        assert_ne!(anim::cel_at(&seq.tracks[0], seq.rate, 7), Some(cel));
        assert_eq!(
            doc::raster(&cx.world.arena, cel).unwrap().bytes().unwrap(),
            expected.rgba.as_slice()
        );
        assert_eq!(cx.history.depth(), depth + 1);
        assert!(cx.undo(false).unwrap());
        assert_eq!(cx.history.depth(), depth);
        assert!(cx.undo(true).unwrap());
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        assert_eq!(anim::cel_at(&seq.tracks[0], seq.rate, 6), Some(cel));
    });
}

#[test]
fn local_shortcuts_and_bounded_history_do_not_change_document_undo() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let before = (arena.revision(), cx.history.depth());
        let mut screen = Screen::new(cx.theme, 788., Density::Regular);
        review.change_tool(Tool::Bend);
        for i in 1..=40 {
            let mut g = review.guide().unwrap();
            g.offset = [i as f32, 0.];
            review.replace_guide(g);
        }
        assert_eq!(review.history.len(), 32);
        screen.frame(
            &mut review,
            arena,
            key_events(egui::Key::Z, Modifiers::COMMAND),
        );
        assert_eq!(review.guide().unwrap().offset[0], 39.);
        screen.frame(
            &mut review,
            arena,
            key_events(
                egui::Key::Z,
                Modifiers {
                    shift: true,
                    ..Modifiers::COMMAND
                },
            ),
        );
        assert_eq!(review.guide().unwrap().offset[0], 40.);
        for _ in 0..40 {
            review.undo();
        }
        assert_eq!(review.guide().unwrap().offset[0], 8.);
        assert_eq!(review.redo.len(), 32);
        screen.frame(
            &mut review,
            arena,
            key_events(egui::Key::Y, Modifiers::COMMAND),
        );
        assert_eq!(review.guide().unwrap().offset[0], 9.);
        review.start_pair();
        review.place_partner(false, [8., 8.]);
        screen.frame(
            &mut review,
            arena,
            key_events(egui::Key::Z, Modifiers::COMMAND),
        );
        assert!(review.pairing.is_none());
        assert_eq!(review.guide().unwrap().offset[0], 9.);
        assert_eq!(review.redo.len() + review.history.len(), 32);
        review.add_region();
        assert!(review.redo.is_empty());
        assert_eq!((arena.revision(), cx.history.depth()), before);
    });
}

#[test]
fn phone_portrait_and_short_landscape_keep_the_proof_and_history_on_screen() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (width, height) in [
        (284., 620.),
        (320., 568.),
        (568., 320.),
        (667., 350.),
        (740., 360.),
        (844., 390.),
    ] {
        with_test_layers(vec![], |paint, cx, _| {
            let mut review = open(paint, cx);
            let arena = &cx.world.arena;
            let revision = arena.revision();
            let body = Rect::from_min_size(pos2(17., 69.), vec2(width - 44., height - 138.));
            let mut screen = Screen::new(cx.theme, width, Density::Touch);
            screen.height = height;
            screen.body = Some(body);
            let proof = screen.frame(&mut review, arena, vec![]);
            assert!(review.can_apply(), "{body:?} {proof:?}");
            review.change_tool(Tool::Bend);
            let initial = review.guide().unwrap();
            let map = screen.map(&mut review, arena, false);
            assert!(
                body.expand(1.).contains_rect(map.rect),
                "{body:?} {:?}",
                map.rect
            );
            assert!(map.rect.height() >= 110. && map.rect.width() >= 210.);
            let start = map.screen(initial.point(0.5));
            let end = start + vec2(4., 19.);
            screen.gesture(&mut review, arena, start, end);
            assert_eq!(review.history.len(), 1);
            let bent = review.guide().unwrap();
            assert_ne!(initial, bent);
            for (action, expected) in [(0, initial), (1, bent)] {
                screen.frame(&mut review, arena, vec![]);
                let button = screen.actions[action].expect("history control");
                assert!(body.expand(1.).contains_rect(button));
                assert!(button.height() >= Density::Touch.control_height() - 1.);
                assert!(!button.intersects(map.rect));
                screen.gesture(&mut review, arena, button.center(), button.center());
                assert_eq!(review.guide().unwrap(), expected);
            }
            review.change_tool(Tool::Preview);
            screen.frame(&mut review, arena, vec![]);
            assert!(review.can_apply());
            assert_eq!(arena.revision(), revision);
        });
    }
}

#[test]
fn a_clipped_drawing_does_not_count_as_reviewed() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(screen.width, screen.height),
            )),
            time: Some(0.),
            ..Default::default()
        };
        screen
            .ctx
            .run_ui(raw, |ui| {
                screen.density.scope(ui, |ui| {
                    ui.set_clip_rect(Rect::from_min_size(Pos2::ZERO, vec2(30., screen.height)));
                    let _ = review.show(ui, screen.theme, arena);
                });
            })
            .drop_without_applying_deltas();
        assert!(!review.can_apply());
        screen.frame(&mut review, arena, vec![]);
        assert!(review.can_apply());
    });
}

#[test]
fn escape_cancels_only_the_live_drag_and_preserves_the_redo_branch() {
    with_test_layers(vec![], |paint, cx, _| {
        let mut review = open(paint, cx);
        let arena = &cx.world.arena;
        let mut screen = Screen::new(cx.theme, 284., Density::Touch);
        review.change_tool(Tool::Bend);
        let old = review.guide().unwrap();
        let mut saved = old;
        saved.offset = [0., 6.];
        review.replace_guide(saved);
        review.undo();
        let at = screen.map(&mut review, arena, false).screen(old.point(0.5));
        let to = at + vec2(12., 22.);
        screen.gesture_with(&mut review, arena, at, to, PointerButton::Secondary);
        assert_eq!(review.guide(), Some(old));
        assert_eq!(review.redo.len(), 1);
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        for event in [
            Event::PointerMoved(at),
            press(at, true),
            Event::PointerMoved(to),
        ] {
            screen.frame(&mut review, arena, vec![event]);
        }
        assert_ne!(review.guide(), Some(old));
        screen.frame(
            &mut review,
            arena,
            key_events(egui::Key::Escape, Modifiers::NONE),
        );
        screen.frame(&mut review, arena, vec![press(to, false)]);
        assert_eq!(review.guide(), Some(old));
        assert!(review.history.is_empty());
        review.redo();
        assert_eq!(review.guide(), Some(saved));
    });
}

#[test]
fn numeric_input_and_pairing_handle_escape_before_the_dialog_host() {
    for size in [vec2(320., 568.), vec2(667., 350.), vec2(1040., 780.)] {
        with_test_layers(vec![], |paint, cx, _| {
            let review = open(paint, cx);
            let depth = cx.history.depth();
            let revision = cx.world.arena.revision();
            let ctx = egui::Context::default();
            let theme = cx.theme;
            theme.apply(&ctx, None, None);
            let draw = |paint: &mut SuePaint, cx: &mut AppletContext<'_>, events| {
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                };
                ctx.run_ui(raw, |ui| paint.dialog_ui(ui.ctx(), cx, theme))
                    .drop_without_applying_deltas();
            };
            paint.dialog = Some(Dialog::Between(Drawings::Raster(review)));
            for _ in 0..3 {
                draw(paint, cx, vec![]);
            }
            for key in [egui::Key::Enter, egui::Key::Escape] {
                let Some(Dialog::Between(Drawings::Raster(r))) = &mut paint.dialog else {
                    panic!("draft lost")
                };
                assert!(r.can_apply(), "{size:?}");
                // At the start of the key pass egui may already have
                // released a number editor's focus.
                r.editing = true;
                draw(paint, cx, key_events(key, Modifiers::NONE));
                assert!(paint.dialog.is_some());
                assert_eq!(cx.history.depth(), depth);
            }
            let Some(Dialog::Between(Drawings::Raster(r))) = &mut paint.dialog else {
                panic!("draft lost")
            };
            r.start_pair();
            r.place_partner(false, [17., 11.]);
            draw(paint, cx, vec![]);
            draw(paint, cx, key_events(egui::Key::Escape, Modifiers::NONE));
            let Some(Dialog::Between(Drawings::Raster(r))) = &paint.dialog else {
                panic!("pair cancel closed review")
            };
            assert!(r.pairing.is_none());
            assert_eq!(r.region().guides.len(), 1);
            draw(paint, cx, key_events(egui::Key::Escape, Modifiers::NONE));
            assert!(paint.dialog.is_none());
            assert_eq!(cx.history.depth(), depth);
            assert_eq!(cx.world.arena.revision(), revision);
        });
    }
}
