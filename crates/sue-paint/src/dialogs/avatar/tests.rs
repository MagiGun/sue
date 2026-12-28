use super::*;
use crate::doc;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use sue_core::{PixelFormat, RasterTile2D, ReversibleTransaction};
use sue_wm::ui::Density;

pub(super) fn scene() -> (Arena, Review) {
    let mut a = Arena::new();
    let mut head = RasterTile2D::new(96, 108, PixelFormat::Rgba8).unwrap();
    for p in head.bytes_mut().unwrap().as_chunks_mut::<4>().0 {
        *p = [204, 140, 119, 255];
    }
    let (mut make, p) = doc::create_with_layers(
        &doc::NewPicture {
            width: 96,
            height: 108,
            paper: None,
            ..Default::default()
        },
        vec![("Back hair".into(), head.clone()), ("Face".into(), head)],
    )
    .unwrap();
    make.apply(&mut a).unwrap();
    let id = doc::layers(&a, p)[1].id;
    let review = Review::new(&a, p, Some(id)).unwrap();
    (a, review)
}

fn pointer(p: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(p),
        Event::PointerButton {
            pos: p,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        },
    ]
}

#[test]
fn portrait_retains_pointer_priority_through_pose_pick_pin_and_history() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    for (w, h, density) in [
        (320., 680., Density::Touch),
        (390., 844., Density::Touch),
        (652., 360., Density::Touch),
        (960., 760., Density::Regular),
        (1060., 816., Density::Touch),
    ] {
        let (a, mut review) = scene();
        let revision = a.revision();
        let ctx = egui::Context::default();
        theme.apply(&ctx, None, None);
        ctx.enable_accesskit();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        let body = Rect::from_min_size(pos2(18., 68.), vec2(w - 44., h - 134.));
        let mut tick = 0;
        let mut step = |review: &mut Review, events: Vec<Event>| {
            tick += 1;
            let input = RawInput {
                screen_rect: Some(screen),
                time: Some(f64::from(tick) / 60.),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                density.scope(ui, |ui| {
                    let mut host = ui.new_child(egui::UiBuilder::new().max_rect(body));
                    host.set_clip_rect(body);
                    egui::ScrollArea::both()
                        .min_scrolled_height(0.)
                        .min_scrolled_width(0.)
                        .max_height(body.height())
                        .auto_shrink([false, false])
                        .show(&mut host, |ui| {
                            let old = Arc::clone(&review.rig);
                            review.layout(ui, &theme, &a, 0.);
                            review.remember(ui, old, &a);
                        });
                })
            });
            out.textures_delta.clear();
            let name = tr!("avatar-proof");
            let nodes = out.platform_output.accesskit_update.unwrap().nodes;
            if review.page == Page::Export {
                let caption = tr!("avatar-write", extension = "inp");
                let rect = nodes
                    .iter()
                    .find_map(|(_, node)| {
                        (node.label() == Some(caption.as_str()))
                            .then(|| node.bounds())
                            .flatten()
                    })
                    .expect("visible export action");
                let button = Rect::from_min_max(
                    pos2(rect.x0 as f32, rect.y0 as f32),
                    pos2(rect.x1 as f32, rect.y1 as f32),
                );
                assert!(
                    body.expand(1.).contains_rect(button)
                        && button.height() + 1. >= density.control_height(),
                    "{w} x {h}, export {button:?}, body {body:?}"
                );
            }
            let b = nodes
                .into_iter()
                .find_map(|(_, n)| {
                    (n.label() == Some(name.as_str()))
                        .then(|| n.bounds())
                        .flatten()
                })
                .expect("accessible proof");
            let area = Rect::from_min_max(
                pos2(b.x0 as f32, b.y0 as f32),
                pos2(b.x1 as f32, b.y1 as f32),
            );
            assert!(
                body.expand(1.).contains_rect(area) && area.height() >= 112.,
                "{w} x {h}, stage {area:?}, body {body:?}"
            );
            area.center()
        };
        step(&mut review, vec![]);
        let start = step(&mut review, vec![]);
        let end = start + vec2(22., -13.);
        step(&mut review, pointer(start, true));
        step(
            &mut review,
            vec![Event::PointerMoved(start + vec2(12., -6.))],
        );
        step(&mut review, vec![Event::PointerMoved(end)]);
        step(&mut review, pointer(end, false));
        assert!(
            review.rig.pose.get(Channel::HeadYaw) > 0.
                && review.rig.pose.get(Channel::HeadPitch) < 0.,
            "{w}"
        );
        assert_eq!(review.undo.len(), 1);
        review.recall(false);
        step(&mut review, vec![]);
        assert_eq!(review.rig.pose, Pose::default());
        review.go(Page::Parts);
        step(&mut review, vec![]);
        for index in [1, 0, 1] {
            step(&mut review, pointer(start, true));
            step(&mut review, pointer(start, false));
            assert_eq!(review.selected, index, "{w}");
        }
        review.go(Page::Warp);
        step(&mut review, vec![]);
        step(&mut review, pointer(start, true));
        step(&mut review, vec![Event::PointerMoved(end)]);
        step(&mut review, pointer(end, false));
        assert_eq!(review.current().pins.len(), 1, "{w}");
        assert!(review.current().pins[0].shift[0] > 0.);
        review.recall(false);
        step(&mut review, vec![]);
        assert!(review.current().pins.is_empty());
        review.recall(true);
        step(&mut review, vec![]);
        assert_eq!(review.current().pins.len(), 1);
        review.go(Page::Motion);
        step(&mut review, vec![]);
        let history = review.undo.len();
        let base = review.rig.pose;
        review.step_frame(false);
        let last = review.rig.take.frames();
        assert_eq!(review.motion.current(), last);
        step(&mut review, pointer(start, true));
        step(&mut review, vec![Event::PointerMoved(end)]);
        step(&mut review, pointer(end, false));
        let after = review.rig.take.key(last).unwrap().0;
        assert!(after.get(Channel::HeadYaw) > 0., "{w}");
        assert_eq!(review.rig.pose, base);
        assert_eq!(review.undo.len(), history + 1);
        review.recall(false);
        step(&mut review, vec![]);
        assert!(review.rig.take.is_empty());
        review.recall(true);
        step(&mut review, vec![]);
        assert_eq!(review.rig.take.key(last).unwrap().0, after);
        review.toggle_take(2.);
        review.motion.tick(2.1, &review.rig.take);
        assert_eq!(review.motion.current(), 1);
        step(&mut review, vec![]);
        assert_eq!(review.undo.len(), history + 1);
        review.go(Page::Export);
        assert!(!review.motion.playing());
        step(&mut review, vec![]);
        assert!(review.can_apply());
        assert_eq!(a.revision(), revision);
    }
}
