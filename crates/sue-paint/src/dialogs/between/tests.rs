use super::*;
use crate::{
    brush::Tip,
    doc,
    vector::{Line, figure_line},
};
use egui::{Pos2, Rect, pos2, vec2};
use guides::{Map, Sample, pick};
use sue_core::ReversibleTransaction;
use sue_picture::anim::between::{Anchor, Timing};

fn line(points: &[[f32; 2]]) -> Line {
    figure_line(
        points,
        Tip {
            size: 2.,
            ..Tip::default()
        },
        [[0.; 3], [1.; 3]],
        false,
    )
}

fn scene(closed: bool) -> (Arena, Review) {
    with_lines([104, 64], |x| {
        let stroke = if closed {
            line(&[[x, 10.], [x + 30., 10.], [x + 30., 30.], [x, 30.], [x, 10.]])
        } else {
            line(&[[x, 10.], [x + 36., 10.]])
        };
        vec![stroke, line(&[[x, 39.], [x + 20., 39.]])]
    })
}

fn with_lines([width, height]: [u32; 2], draw: impl Fn(f32) -> Vec<Line>) -> (Arena, Review) {
    let mut arena = Arena::new();
    let (mut setup, picture) = doc::create(&doc::NewPicture {
        width,
        height,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    setup.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 12, 24)
        .apply(&mut arena)
        .unwrap();
    let mut timeline = anim::timeline(&arena, picture).unwrap().clone();
    let folder = anim::track_folder(&timeline.tracks[0]).unwrap();
    for (frame, x) in [(1, 10.), (9, 30.)] {
        let lines = draw(x);
        let (mut add, cel) =
            doc::add_vector_lines(&arena, picture, Some(folder), frame.to_string(), &lines)
                .unwrap();
        add.apply(&mut arena).unwrap();
        timeline = anim::assign(&timeline, 0, frame, Some(cel), picture, 24);
    }
    anim::set(picture, timeline, "Keys")
        .apply(&mut arena)
        .unwrap();
    let review = Review::new(&arena, picture, folder, 2, 12.).unwrap();
    (arena, review)
}

#[test]
fn timing_includes_both_key_poses_and_holds_while_scrubbing() {
    let mut play = Schedule::new(2, 10, 7, 12.);
    play.expose(3);
    assert_eq!(play.frames(), [5, 8]);
    play.move_to(2);
    assert_eq!(play.fraction(), 0.);
    play.timing = Timing::EaseIn;
    play.play(4.);
    play.advance(4.51);
    assert_eq!(play.frame, 8);
    assert_eq!(play.fraction(), 0.5625);
    play.move_to(9);
    assert!(!play.playing());
    assert_eq!(play.fraction(), 0.5625);
    play.move_to(10);
    assert_eq!(play.fraction(), 1.);
    play.play(6.);
    play.advance(6.1);
    assert_eq!(play.frame, 2);
    let mut large = Schedule::new(0, 100_001, 4, 24.);
    assert!(large.valid());
    assert_eq!(large.frames().len(), 4);
    large.expose(1);
    assert!(!large.valid() && large.frames().is_empty());
    let mut short = Schedule::new(3, 5, 1, 12.);
    short.expose(2);
    assert!(!short.valid());
    short.expose(1);
    assert_eq!(short.frames(), [4]);
}

#[test]
fn preview_changes_do_not_touch_ink_and_badges_follow_swaps() {
    let (arena, mut review) = scene(false);
    let before = review.plan.pairs.clone();
    let revision = arena.revision();
    assert!(review.add_at(0.45));
    let mut anchor = review.pair().anchors[0];
    anchor.to = 0.7;
    anchor.offset = [3., 5.];
    review.adjust(0, anchor, true);
    let partner = review.plan.pairs[1].to;
    review.match_to(partner);
    assert_eq!(review.pair().to, partner);
    assert!(review.pair().anchors.is_empty());
    review.recall();
    assert_eq!(review.pair().anchors, [anchor]);
    review.reverse();
    assert_ne!(review.pair().reverse, before[0].reverse);
    review.recall();
    review.recall();
    review.recall();
    assert_eq!(review.plan.pairs, before);
    assert_eq!(arena.revision(), revision);
}

#[test]
fn paired_seam_handles_cannot_pull_a_closed_stroke_apart() {
    let (arena, mut review) = scene(true);
    assert!(review.plan.loop_pair(0));
    assert!(review.add_at(0.));
    assert_eq!(review.pair().anchors.len(), 2);
    review.adjust(
        0,
        Anchor {
            offset: [3., 6.],
            ..Default::default()
        },
        true,
    );
    assert_eq!(review.pair().mapped(0.).1, review.pair().mapped(1.).1);
    assert!(review.plan.preview(&arena, 0.5).is_ok());
    review.remove(1);
    assert!(review.pair().anchors.is_empty());
    assert!(review.add_at(0.5));
    let mut anchor = review.pair().anchors[0];
    anchor.from = 0.;
    review.adjust(0, anchor, true);
    assert!(review.pair().anchors[0].from > 0.);
}

#[test]
fn point_controls_keep_their_order_and_remain_within_the_two_strokes() {
    let (arena, mut review) = scene(false);
    for u in [0.55, 0.2, 0.8] {
        assert!(review.add_at(u));
    }
    assert!(review.pair().anchors.is_sorted_by(|a, b| a.from < b.from));
    let anchor = Anchor {
        from: 1.,
        to: 0.,
        offset: [100_000., 0.],
    };
    review.adjust(1, anchor, true);
    let points = &review.pair().anchors;
    assert!(points.is_sorted_by(|a, b| a.from < b.from && a.to < b.to));
    assert_eq!(points[1].offset[0], between::MAX_OFFSET);
    review.recall();
    assert!(review.plan.preview(&arena, 0.45).is_ok());
    let repeated = review.add_at(0.55);
    assert!(!repeated);
    assert_eq!(review.anchor, Some(1));
}

#[test]
fn hit_testing_uses_the_fitted_preview_including_its_padding() {
    let map = Map {
        rect: Rect::from_min_size(pos2(10., 20.), vec2(240., 120.)),
        bounds: [-20., -10., 100., 50.],
    };
    let points = [
        Sample {
            u: 0.,
            point: [0., 5.],
        },
        Sample {
            u: 1.,
            point: [70., 5.],
        },
    ];
    let where_ = map.screen([35., 5.]);
    assert_eq!(where_, pos2(120., 50.));
    assert_eq!(map.picture(where_), [35., 5.]);
    assert_eq!(
        pick(&points, map, where_ + vec2(0., 4.), 5.),
        Some((16., 0.5))
    );
    assert!(pick(&points, map, where_ + vec2(0., 14.), 5.).is_none());
}

#[test]
fn tiny_canvas_handles_keep_a_single_scale_across_both_kinds_of_margin() {
    let (arena, mut review) = with_lines([5, 3], |_| vec![line(&[[2.5, 1.5]])]);
    assert!(review.add_at(0.5));
    for (size, offset) in [
        ([101, 173], [0., 4.]),
        ([241, 67], [5., 0.]),
        ([16, 3], [5., 0.]),
    ] {
        let [w, h] = size.map(|n| n as f32);
        let rect = Rect::from_min_size(pos2(13., 29.), vec2(w, h));
        let start = review.plan.bitmap(&arena, 0., size).unwrap();
        let map = Map {
            rect,
            bounds: start.bounds,
        };
        let center = map.screen([2.5, 1.5]);
        assert!(center.distance(rect.center()) < 0.001);
        let i = (size[1] / 2 * size[0] + size[0] / 2) as usize;
        assert!(start.rgba[4 * i + 3] > 0);
        if size == [16, 3] {
            // The odd number of spare columns puts the handle between pixels.
            assert_eq!(start.rgba[4 * i - 1], start.rgba[4 * i + 3]);
        }
        let anchor = Anchor {
            from: 0.5,
            to: 0.5,
            offset,
        };
        review.adjust(0, anchor, true);
        let proof = review.plan.bitmap(&arena, 0.5, size).unwrap();
        assert_eq!(proof.bounds, start.bounds);
        assert!(proof.rgba.iter().all(|v| *v == 0));
        let point = review.traces(&arena).unwrap().handles[0];
        let at = map.screen(point);
        let expected = center + vec2(offset[0], offset[1]) * (w / 5.).min(h / 3.);
        assert!(at.distance(expected) < 0.001);
        assert!(rect.contains(at) && !map.area([0., 0., 5., 3.]).contains(at));
        let back = map.picture(at);
        assert!((point[0] - back[0]).hypot(point[1] - back[1]) < 0.001);
    }
}

#[test]
fn phone_and_desktop_can_pair_strokes_and_adjust_a_midpoint_without_editing_the_document() {
    use egui::{Event, Modifiers, PointerButton, RawInput, accesskit::Role};
    use sue_wm::ui::Density;
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = sue_wm::Theme::from_rice(&rice);
    for (width, density) in [(284., Density::Touch), (788., Density::Regular)] {
        let ctx = egui::Context::default();
        theme.apply(&ctx, None, None);
        ctx.enable_accesskit();
        let (arena, mut review) = scene(false);
        let revision = arena.revision();
        review.mode = Mode::Bend;
        let mut tick = 0;
        let mut step = |review: &mut Review, events: Vec<_>| {
            tick += 1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 710.))),
                time: Some(tick as f64 / 60.),
                events,
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                density.scope(ui, |ui| {
                    assert_eq!(review.show(ui, &theme, &arena), Outcome::Open);
                });
            });
            let image = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, n)| {
                    n.role() == Role::Image && n.label() == Some(tr!("between-proof").as_str())
                })
                .and_then(|(_, n)| n.bounds())
                .unwrap();
            output.drop_without_applying_deltas();
            Rect::from_min_max(
                pos2(image.x0 as f32, image.y0 as f32),
                pos2(image.x1 as f32, image.y1 as f32),
            )
        };
        step(&mut review, vec![]);
        let rect = step(&mut review, vec![]);
        assert!(
            rect.is_positive() && rect.right() <= width + 1.,
            "proof {rect:?} escaped the {width} point dialog"
        );
        let proof = review
            .plan
            .bitmap(
                &arena,
                0.5,
                [rect.width().round() as u32, rect.height().round() as u32],
            )
            .unwrap();
        let map = Map {
            rect,
            bounds: proof.bounds,
        };
        let at = map.screen(
            review
                .base_at(
                    &arena,
                    &Anchor {
                        from: 0.5,
                        to: 0.5,
                        offset: [0., 0.],
                    },
                )
                .unwrap(),
        );
        let next = at + vec2(6., 24.);
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![Event::PointerMoved(at)],
            vec![press(at, true)],
            vec![Event::PointerMoved(next)],
            vec![press(next, false)],
        ] {
            step(&mut review, events);
        }
        assert_eq!(review.pair().anchors.len(), 1);
        let offset = review.pair().anchors[0].offset;
        assert!(offset[1] > offset[0] && offset[0] > 0.);
        assert_eq!(review.undo.len(), 1);
        review.recall();
        assert!(review.pair().anchors.is_empty());
        review.mode = Mode::Match;
        review.last = false;
        let original = review.plan.pairs.clone();
        let mut tap = |review: &mut Review, stroke: usize, last: bool| {
            let rect = step(review, vec![]);
            let size = [rect.width().round() as u32, rect.height().round() as u32];
            let proof = review.plan.bitmap(&arena, review.fraction(), size).unwrap();
            let map = Map {
                rect,
                bounds: proof.bounds,
            };
            let point = map.screen(review.plan.point(&arena, stroke, last, 0.5).unwrap());
            for events in [
                vec![Event::PointerMoved(point)],
                vec![press(point, true)],
                vec![press(point, false)],
            ] {
                step(review, events);
            }
        };
        tap(&mut review, 1, false);
        assert_eq!(review.selected, 1);
        assert!(review.last);
        tap(&mut review, 0, true);
        assert_eq!(review.pair().to, original[0].to);
        assert_eq!(review.plan.pairs[0].to, original[1].to);
        review.recall();
        assert_eq!(review.plan.pairs, original);
        assert_eq!(arena.revision(), revision);
    }
}
