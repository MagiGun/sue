use super::*;
use crate::doc;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, accesskit::Role, pos2, vec2};
use proof::Map;
use sue_core::ReversibleTransaction;
use sue_wm::ui::{Density, Space};

const SIZE: [u32; 2] = [160, 144];
const REST: [Point; 3] = [[30., 44.], [70., 44.], [110., 44.]];

fn scene() -> (Arena, Review) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let upper = doc::layers(&arena, picture).last().unwrap().id;
    let (mut layer, _) =
        doc::add_raster_layer(&arena, picture, None, "Forearm".into(), None).unwrap();
    layer.apply(&mut arena).unwrap();
    let review = Review::new(&arena, picture, upper, 12).unwrap();
    (arena, review)
}

fn near(a: Point, b: Point) {
    assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 0.01, "{a:?} != {b:?}");
}

fn fitted(area: Rect, theme: &Theme) -> Map {
    let area = area.shrink(theme.space(Space::P8));
    let size = vec2(SIZE[0] as f32, SIZE[1] as f32);
    let scale = (area.width() / size.x).min(area.height() / size.y);
    Map {
        canvas: Rect::from_center_size(area.center(), size * scale),
        scale,
        inverse: [1., 0., 0., 1., 0., 0.],
    }
}

#[test]
fn parent_and_camera_transform_round_trip_in_a_zoomed_preview() {
    let map = Map {
        canvas: Rect::from_min_size(pos2(-38., 9.), vec2(740., 500.)),
        scale: 3.5,
        inverse: [0., 0.5, -0.5, 0., 36., 152.],
    };
    for point in REST {
        near(map.parent(map.screen(point)), point);
    }
    near(map.parent(pos2(-38., 9.)), [36., 152.]);
}

#[test]
fn held_limb_drag_keys_the_upper_tick_without_retiming_the_forearm() {
    use anim::{cadence, motion, setup};

    let (mut arena, initial) = scene();
    let picture = initial.draft.rig.picture();
    let parts = initial.draft.rig.parts();
    setup::create_timeline(&arena, picture, 60, 20, &setup::Settings::named("Reach"))
        .apply(&mut arena)
        .unwrap();
    let row = setup::track_of_layer(anim::timeline(&arena, picture).unwrap(), parts.upper).unwrap();
    cadence::plan(
        &arena,
        picture,
        &cadence::Request {
            tracks: vec![row],
            frames: 0..10,
            drawings: None,
            motion: Some(12),
            respace: false,
        },
    )
    .unwrap()
    .edit
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    let at = |frame| Time::from_frames(frame, Rate::new(60, 1));
    for (frame, x) in [(5, 1.), (7, 9.)] {
        motion::key(
            &arena,
            parts.lower,
            at(frame),
            &[(motion::POSITION_X, x)],
            Ease::Hold,
        )
        .apply(&mut arena)
        .unwrap();
    }

    let mut rig = Rig::open(&arena, picture, parts.upper).unwrap();
    // Swapping the upper part during binding also swaps the posing clock.
    rig.assign(
        &arena,
        Parts {
            upper: parts.lower,
            lower: parts.upper,
            end: None,
        },
    )
    .unwrap();
    assert_eq!(rig.movement_frame(7), 7);
    rig.assign(&arena, parts).unwrap();
    assert_eq!(rig.movement_frame(7), 5);
    assert_eq!(rig.movement_frame(11), 11);
    for (i, point) in REST.into_iter().enumerate() {
        assert!(rig.bind(i, point));
    }
    let raw = [41., 107.];
    let held = [90., 57.];
    let target = |goal| Targets {
        goal,
        ..Targets::neutral(REST)
    };
    assert!(rig.key(at(5), target(held), Ease::Hold));
    assert!(rig.key(at(7), target(raw), Ease::Linear));
    rig.edit(&arena)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();

    // The shot holds at 5 and 6, but a full-rate forearm moves at 7.
    let mut cache = crate::panels::timeline::pins::PoseSource::default();
    let mut source = |frame| cache.frame(&arena, picture, frame, rig.movement_frame(frame));
    let five = source(5);
    assert!(Arc::ptr_eq(&five, &source(6)));
    assert!(!Arc::ptr_eq(&five, &source(7)));

    // Reopen from the follower. Its own transform stays at frame 7.
    let mut review = Review::new(&arena, picture, parts.lower, 7).unwrap();
    assert_eq!(review.time(), at(5));
    assert_eq!(review.ease(), Ease::Hold);
    near(review.targets().goal, held);
    let moved = [70., 84.];
    review.position(2, moved, false, true);
    review.grouping = false;
    assert_eq!(review.draft.frame, 7);
    near(review.draft.rig.targets(at(5)).goal, moved);
    near(review.draft.rig.targets(at(7)).goal, raw);
    review.remove_key();
    assert_eq!(&*review.frames(), &[0, 7]);
    review.recall(false);
    assert_eq!(&*review.frames(), &[0, 5, 7]);

    let rig = &review.draft.rig;
    let mut preview = anim::frame_view(&arena, picture, 7, None, None).unwrap();
    rig.preview(&arena, &mut preview, at(7), false);
    rig.edit(&arena)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let rendered = anim::frame_view(&arena, picture, 7, None, None).unwrap();
    let tick = anim::frame_view(&arena, picture, 5, None, None).unwrap();
    for id in [parts.upper, parts.lower] {
        assert_eq!(preview.warp(&arena, id), rendered.warp(&arena, id));
    }
    assert_eq!(
        rendered.warp(&arena, parts.upper),
        tick.warp(&arena, parts.upper)
    );
    assert_ne!(
        rendered.warp(&arena, parts.lower),
        tick.warp(&arena, parts.lower)
    );
}

#[test]
fn planted_feet_and_whole_arm_drags_are_each_a_single_undo_step() {
    let (arena, mut review) = scene();
    for (i, point) in REST.into_iter().enumerate() {
        review.position(i, point, true, false);
    }
    review.mode(Mode::Pose);
    let undo = review.undo.len();
    for i in 1..=30 {
        review.position(0, [30. + f64::from(i), 44.], false, true);
    }
    assert_eq!(review.undo.len(), undo + 1);
    near(review.targets().goal, REST[2]);
    near(review.targets().root, [60., 44.]);
    review.recall(false);
    near(review.targets().root, REST[0]);
    assert!(!review.draft.rig.has_keys());
    review.recall(true);
    near(review.targets().root, [60., 44.]);
    review.position(0, [60., 74.], true, false);
    near(review.targets().goal, [110., 74.]);
    review.flip();
    assert!(review.targets().flip);
    review.remove_key();
    assert_eq!(review.draft.rig.times(), [Time::ZERO]);
    assert!(anim::timeline(&arena, review.draft.rig.picture()).is_none());
}

#[test]
fn phone_and_desktop_bind_pose_and_retime_by_pointer_without_touching_the_document() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    for (width, height, density) in [
        (284., 740., Density::Touch),
        (802., 740., Density::Regular),
        (667., 350., Density::Touch),
        (740., 360., Density::Touch),
        (844., 390., Density::Touch),
    ] {
        // Mimic the short embedded dialog's actual body inside the outer
        // scroll host. A proof-sized screen without chrome hides clipping.
        let short = height < 400.;
        let body = Rect::from_min_size(pos2(17., 69.), vec2(width - 44., height - 138.));
        let ctx = egui::Context::default();
        theme.apply(&ctx, None, None);
        ctx.enable_accesskit();
        let (arena, mut review) = scene();
        let revision = arena.revision();
        let mut tick = 0;
        let mut step = |review: &mut Review, events: Vec<Event>| {
            tick += 1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                time: Some(tick as f64 / 60.),
                events,
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                density.scope(ui, |ui| {
                    if short {
                        let mut host = ui.new_child(egui::UiBuilder::new().max_rect(body));
                        host.set_clip_rect(body);
                        let shown = egui::ScrollArea::both()
                            .min_scrolled_width(0.)
                            .min_scrolled_height(0.)
                            .max_height(body.height())
                            .auto_shrink([false, false])
                            .show(&mut host, |ui| review.show(ui, &theme, &arena));
                        assert!(shown.content_size.x <= body.width() + 1.);
                        assert!(shown.content_size.y <= body.height() + 1.);
                        assert_eq!(shown.state.clamped_offset(), egui::Vec2::ZERO);
                    } else {
                        let _ = review.show(ui, &theme, &arena);
                    }
                    assert!(review.error.is_none(), "{:?}", review.error);
                });
            });
            let bounds = |role, label: String| {
                let b = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .find(|(_, n)| n.role() == role && n.label() == Some(label.as_str()))
                    .and_then(|(_, n)| n.bounds())
                    .unwrap();
                Rect::from_min_max(
                    pos2(b.x0 as f32, b.y0 as f32),
                    pos2(b.x1 as f32, b.y1 as f32),
                )
            };
            let proof = bounds(Role::Image, tr!("limb-proof"));
            let strip = bounds(Role::Canvas, tr!("limb-strip"));
            if short {
                assert!(body.expand(1.).contains_rect(proof), "{width}: {proof:?}");
                assert!(body.expand(1.).contains_rect(strip), "{width}: {strip:?}");
                assert!(proof.height() >= body.height() - 52.);
                assert!(proof.width() >= 250. && strip.width() >= 200.);
                assert!(strip.height() >= density.control_height() - 1.);
                assert!(strip.top() >= proof.bottom());
            }
            assert!(
                proof.is_positive() && proof.right() <= width + 1.,
                "{width}, {proof:?}"
            );
            assert!(
                strip.is_positive() && strip.right() <= width + 1.,
                "{width}, {strip:?}"
            );
            output.drop_without_applying_deltas();
            (fitted(proof, &theme), strip)
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        assert!(!review.can_apply());
        step(&mut review, vec![]);
        for point in REST {
            let (map, _) = step(&mut review, vec![]);
            let pos = map.screen(point);
            for events in [
                vec![Event::PointerMoved(pos)],
                vec![press(pos, true)],
                vec![press(pos, false)],
            ] {
                step(&mut review, events);
            }
        }
        assert_eq!(review.draft.mode, Mode::Pose);
        assert!(review.can_apply());
        for (found, want) in review.draft.rig.rest().into_iter().zip(REST) {
            near(found, want);
        }
        let (map, _) = step(&mut review, vec![]);
        let wrist = map.screen(REST[2]);
        let goal = map.screen([70., 84.]);
        let undo = review.undo.len();
        for events in [
            vec![Event::PointerMoved(wrist)],
            vec![press(wrist, true)],
            vec![Event::PointerMoved(wrist.lerp(goal, 0.5))],
            vec![Event::PointerMoved(goal)],
            vec![press(goal, false)],
        ] {
            step(&mut review, events);
        }
        near(review.targets().goal, [70., 84.]);
        assert_eq!(review.undo.len(), undo + 1);
        assert_eq!(&*review.frames(), &[0, 12]);
        let (_, strip) = step(&mut review, vec![]);
        let bar = strip.shrink(2. * theme.space(Space::P4));
        let marker = |frame: f32| pos2(bar.left() + bar.width() * frame / 47., bar.center().y);
        for events in [
            vec![Event::PointerMoved(marker(12.))],
            vec![press(marker(12.), true)],
            vec![Event::PointerMoved(marker(16.))],
            vec![Event::PointerMoved(marker(20.))],
            vec![press(marker(20.), false)],
        ] {
            step(&mut review, events);
        }
        assert_eq!(&*review.frames(), &[0, 20]);
        assert_eq!(review.undo.len(), undo + 2);
        review.recall(false);
        assert_eq!(&*review.frames(), &[0, 12]);
        review.mode(Mode::Preview);
        step(&mut review, vec![]);
        assert!(review.can_apply());
        assert_eq!(arena.revision(), revision);
    }
}
