use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use std::collections::HashMap;
use sue_core::ReversibleTransaction;

fn shot() -> (Arena, Form) {
    let mut arena = Arena::new();
    let (mut create, picture) = crate::doc::create(&crate::doc::NewPicture {
        width: 32,
        height: 18,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::setup::create_timeline(
        &arena,
        picture,
        60,
        60,
        &anim::setup::Settings::named("Dusk"),
    )
    .apply(&mut arena)
    .unwrap();
    let (mut edit, folder, row) = anim::add_folder(&arena, picture, None);
    edit.apply(&mut arena).unwrap();
    for frame in [4, 5, 6] {
        let (mut edit, _) = anim::cels::new_cel_at(&arena, picture, folder, frame).unwrap();
        edit.apply(&mut arena).unwrap();
    }
    let form = Form::open(&arena, picture, Selection::dragged(vec![row], 4, 20)).unwrap();
    (arena, form)
}

#[test]
fn timing_controls_preview_without_editing_the_shot() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let (arena, mut form) = shot();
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
            form.ui(ui, &theme, &arena);
        });
        let mut controls: HashMap<String, Vec<Pos2>> = HashMap::new();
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
                controls.entry(name.to_owned()).or_default().push(center);
            }
        }
        output.drop_without_applying_deltas();
        controls
    };
    let mut click = |form: &mut Form, name: String, lane: usize| {
        frame(form, vec![]);
        let mut controls = frame(form, vec![]);
        let buttons = controls.get_mut(&name).unwrap();
        buttons.sort_by(|a, b| a.y.total_cmp(&b.y));
        let at = buttons[lane];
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
    assert_eq!(form.request().frames, 4..21);
    assert_eq!(
        (form.request().drawings, form.request().motion),
        (None, None)
    );
    click(&mut form, 12.to_string(), 0);
    assert_eq!(form.request().drawings, Some(12));
    assert_eq!(form.request().motion, None);
    click(&mut form, tr!("actor-timing-respace"), 0);
    let summary = form.cached.as_ref().unwrap().1.as_ref().unwrap();
    assert_eq!(summary.examples, vec![(6, 10), (7, 15)]);
    click(&mut form, tr!("actor-timing-whole"), 0);
    assert_eq!(form.request().frames, 0..60);
    click(&mut form, tr!("actor-timing-selection"), 0);
    assert_eq!(form.request().frames, 4..21);
    // Pick the movement row even when the access tree is not in screen order.
    click(&mut form, 24.to_string(), 1);
    assert_eq!(form.request().motion, Some(24));
    click(&mut form, tr!("actor-timing-full", fps = "60"), 1);
    assert_eq!(form.request().motion, Some(0));
    assert_eq!(arena.revision(), revision);
}
#[test]
fn reopens_the_timed_section_and_checks_collisions_before_ok() {
    let (mut arena, mut form) = shot();
    form.grid = Choice::Local(12);
    form.respace = true;
    form.last = 12;
    form.review(&arena);
    assert!(!form.can_apply());
    form.last = 21;
    form.grid = Choice::Custom(13);
    form.review(&arena);
    assert!(form.can_apply());
    let req = form.request();
    cadence::plan(&arena, form.picture, &req)
        .unwrap()
        .edit
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut next = Form::open(&arena, form.picture, Selection::dragged(req.tracks, 8, 8)).unwrap();
    assert_eq!((next.first, next.last), (5, 21));
    assert_eq!(next.inspect(&arena, Lane::Drawings), "13");
    assert_eq!(next.grid, Choice::Keep);
    assert!(!next.can_apply());
    next.grid = Choice::Master;
    next.review(&arena);
    assert!(next.can_apply());
}
#[test]
fn changing_the_grid_does_not_reanchor_existing_movement() {
    let (mut arena, mut form) = shot();
    form.first = 1;
    form.last = 60;
    form.grid = Choice::Local(12);
    form.motion = Choice::Local(30);
    let req = form.request();
    cadence::plan(&arena, form.picture, &req)
        .unwrap()
        .edit
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let row = req.tracks[0];
    let mut sub = Form::open(&arena, form.picture, Selection::dragged(vec![row], 3, 26)).unwrap();
    assert_eq!(sub.motion, Choice::Keep);
    sub.grid = Choice::Master;
    let sub_req = sub.request();
    assert_eq!(sub_req.motion, None);
    cadence::plan(&arena, form.picture, &sub_req)
        .unwrap()
        .edit
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let seq = anim::timeline(&arena, form.picture).unwrap();
    let track = &seq.tracks[row];
    for i in 0..60 {
        assert_eq!(cadence::sample(track, Lane::Motion, seq.rate, i), i / 2 * 2);
    }
    let mixed = Form::open(&arena, form.picture, Selection::dragged(vec![row], 0, 59)).unwrap();
    assert_eq!(mixed.grid, Choice::Keep);
    assert!(!mixed.can_apply());
}

#[test]
fn timing_panel_scrolls_vertically_on_small_touch_layouts() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    for (w, h) in [
        (320., 640.),
        (390., 844.),
        (740., 360.),
        (667., 350.),
        (1032., 769.),
    ] {
        let ctx = egui::Context::default();
        theme.apply(&ctx, None, None);
        let (arena, mut form) = shot();
        form.grid = Choice::Custom(13);
        form.motion = Choice::Local(24);
        form.expanded = [true; 2];
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        let body = Rect::from_min_size(pos2(17., 69.), vec2((w - 44.).min(502.), h - 138.));
        for _ in 0..3 {
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    wm::Density::Touch.scope(ui, |ui| {
                        let mut host = ui.new_child(egui::UiBuilder::new().max_rect(body));
                        host.set_clip_rect(body);
                        host.spacing_mut().item_spacing =
                            vec2(theme.space(wm::Space::P8), theme.form_row_gap());
                        assert_eq!(form.ui(&mut host, &theme, &arena), Outcome::Open);
                        assert!(
                            host.min_rect().right() <= body.right() + 1.,
                            "{w} {h}: {:?}",
                            host.min_rect()
                        );
                        assert!(
                            host.min_rect().bottom() <= body.bottom() + 1.,
                            "{w} {h}: {:?}",
                            host.min_rect()
                        );
                    });
                },
            );
            output.drop_without_applying_deltas();
        }
    }
}
