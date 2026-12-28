use super::*;
use crate::doc;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use std::collections::HashMap;
use sue_core::ReversibleTransaction;

fn shot() -> (Arena, Form) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 48,
        height: 32,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 12, 20)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    let (mut add, layer) = anim::new_cel(&arena, picture, folder, 0).unwrap();
    add.apply(&mut arena).unwrap();
    let pixels = doc::raster_mut(&mut arena, layer)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for y in 8..22 {
        pixels.as_chunks_mut::<4>().0[y * 48 + 11..y * 48 + 22].fill([245, 202, 35, 255]);
    }
    let form = Form::open(&arena, picture, layer, 0).unwrap();
    (arena, form)
}

#[test]
fn native_controls_add_bypass_scrub_and_delete_without_writing_the_artwork() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let (arena, mut form) = shot();
    let clean = form.view(&arena).unwrap();
    let revision = arena.revision();
    let ctx = egui::Context::default();
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    theme.apply(&ctx, None, None);
    ctx.enable_accesskit();
    let mut tick = 0;
    let mut frame = |form: &mut Form, events: Vec<Event>| {
        tick += 1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(560., 960.))),
            time: Some(tick as f64 / 60.),
            events,
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            assert_eq!(form.ui(ui, &theme, &arena), Outcome::Open);
        });
        let mut controls = HashMap::new();
        for (_, node) in &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
        {
            if let (Some(name), Some(rect)) = (node.label(), node.bounds()) {
                let center = pos2(
                    (rect.x0 + rect.x1) as f32 * 0.5,
                    (rect.y0 + rect.y1) as f32 * 0.5,
                );
                controls.insert(name.to_owned(), center);
            }
        }
        output.drop_without_applying_deltas();
        controls
    };
    let mut click = |form: &mut Form, name: String| {
        frame(form, vec![]);
        let at = frame(form, vec![])[&name];
        assert!((0.0..560.).contains(&at.x) && (0.0..960.).contains(&at.y));
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(form, vec![Event::PointerMoved(at)]);
        frame(form, vec![press(true)]);
        frame(form, vec![press(false)]);
        frame(form, vec![]);
    };
    click(&mut form, tr!("timeline-fx-add"));
    assert_eq!(form.draft.stages()[0].kind(), Kind::Glow);
    let shown = form.view(&arena).unwrap();
    assert_ne!(shown, clean);
    click(&mut form, tr!("timeline-fx-compare"));
    assert_eq!(form.view(&arena).unwrap(), clean);
    click(&mut form, tr!("timeline-fx-compare"));
    form.frame = 6;
    click(&mut form, tr!("add-keyframe"));
    assert_eq!(form.draft.stages()[0].times().len(), 2);
    click(&mut form, tr!("timeline-fx-previous"));
    assert_eq!(form.frame, 0);
    click(&mut form, tr!("timeline-fx-next"));
    assert_eq!(form.frame, 6);
    click(&mut form, tr!("delete-keyframe"));
    assert_eq!(form.draft.stages()[0].times(), [Time::ZERO]);
    click(&mut form, tr!("remove"));
    assert!(form.draft.stages().is_empty());
    assert_eq!(arena.revision(), revision);
}

#[test]
fn touch_settings_keep_the_complete_frame_and_key_controls_visible() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    for (w, h) in [(320., 640.), (390., 844.), (740., 360.), (667., 350.)] {
        let ctx = egui::Context::default();
        theme.apply(&ctx, None, None);
        ctx.enable_accesskit();
        let (arena, mut form) = shot();
        form.draft.add(Kind::Glow, Time::ZERO);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        let body = Rect::from_min_size(pos2(17., 69.), vec2((w - 44.).min(580.), h - 138.));
        for stack in [false, true, false] {
            form.stack_open = stack;
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    wm::Density::Touch.scope(ui, |ui| {
                        let mut host = ui.new_child(egui::UiBuilder::new().max_rect(body));
                        host.set_clip_rect(body);
                        let shown = egui::ScrollArea::both()
                            .min_scrolled_width(0.)
                            .min_scrolled_height(0.)
                            .auto_shrink([false, false])
                            .max_height(body.height())
                            .show(&mut host, |ui| {
                                ui.spacing_mut().item_spacing =
                                    vec2(theme.space(wm::Space::P8), theme.form_row_gap());
                                form.ui(ui, &theme, &arena)
                            });
                        assert_eq!(shown.inner, Outcome::Open);
                        assert!(
                            shown.content_size.y <= body.height() + 1.,
                            "{w} {h}: {:?}",
                            shown.content_size
                        );
                        assert!(
                            shown.content_size.x <= body.width() + 1.,
                            "{w} {h}: {:?}",
                            shown.content_size
                        );
                    });
                },
            );
            for label in [
                tr!("timeline-fx-proof"),
                tr!("timeline-fx-compare"),
                tr!("timeline-fx-next"),
                tr!("timeline-fx-previous"),
            ] {
                let b = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .find_map(|(_, n)| (n.label() == Some(&label)).then(|| n.bounds()).flatten())
                    .unwrap();
                assert!(
                    b.x0 as f32 >= body.left() - 1.
                        && b.x1 as f32 <= body.right() + 1.
                        && b.y0 as f32 >= body.top() - 1.
                        && b.y1 as f32 <= body.bottom() + 1.,
                    "{w} by {h}: {label}: {b:?}"
                );
            }
            output.drop_without_applying_deltas();
        }
    }
}

#[test]
fn comparing_is_temporary_and_a_new_lock_invalidates_the_edit() {
    let (mut arena, mut form) = shot();
    let untouched = form.view(&arena).unwrap();
    form.draft.add(Kind::Shadow, Time::ZERO);
    let review = form.view(&arena).unwrap();
    form.compare = true;
    assert_eq!(form.view(&arena).unwrap(), untouched);
    let mut edit = form
        .draft
        .edit(&arena, form.picture, form.layer, "FX".into())
        .unwrap();
    let mut lock = doc::set(form.layer, sue_model::picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(!form.current(&arena));
    assert!(Form::open(&arena, form.picture, form.layer, 0).is_err());
    assert!(
        form.draft
            .edit(&arena, form.picture, form.layer, "FX".into())
            .is_none()
    );
    lock.revert(&mut arena).unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(
        anim::frame_view(&arena, form.picture, 0, None, None).unwrap(),
        review
    );
}
