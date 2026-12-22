use super::*;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use sue_core::ReversibleTransaction;
use sue_core::codec::Writer;
use sue_wm::ui::Density;

fn scene() -> (Arena, Inspector) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 96,
        height: 72,
        ..doc::NewPicture::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let model = sue_core::Entity::empty("Shape", sue_model::class::MODEL).with_ext(three::shape(0));
    let (mut add, layer) = three::new_layer(&arena, picture, None, "Shape", model).unwrap();
    add.apply(&mut arena).unwrap();
    let target = Target::of(&arena, layer).unwrap();
    let input = RenderSource::capture(&arena, arena.get_by_id(target.model).unwrap()).unwrap();
    let mut inspector = Inspector::new(target, None);
    inspector.prepared(Arc::new(input.prepare().unwrap()));
    (arena, inspector)
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut out = Writer::new();
    arena.encode(&mut out);
    out.into_bytes()
}

#[test]
fn preview_and_cancel_do_not_edit_and_use_camera_is_one_undo() {
    let (mut arena, mut inspector) = scene();
    let before = bytes(&arena);
    let target = inspector.target;
    let camera = inspector.panes[2].view;
    assert_eq!(camera.yaw, 90.);
    assert_eq!(camera.light, target.original.light);
    assert!(target.valid(&arena, Some(target.picture), Some(target.layer)));
    assert!(!target.valid(&arena, Some(target.picture), None));
    let source = inspector.source.as_ref().unwrap();
    let drawn = source.render(&camera, target.size).unwrap();
    let small = source.render(&camera, [32, 24]).unwrap();
    assert!(target.edit(camera, small).is_none());
    assert!(target.edit(target.original, drawn.clone()).is_none());
    inspector.chosen = 2;
    assert!(
        inspector.footer().accept.is_none(),
        "an unseen frame cannot be applied"
    );
    drop(inspector);
    assert!(before == bytes(&arena));
    let mut edit = target.edit(camera, drawn).unwrap();
    edit.apply(&mut arena).unwrap();
    let now = View3D::of(arena.get_by_id(target.layer).unwrap());
    assert_eq!(now, camera);
    let expected = three::buffers_of(&arena, target.layer, &now, target.size)
        .and_then(|buffers| three::draw(&buffers, &now))
        .unwrap();
    assert!(doc::raster(&arena, target.layer).unwrap().bytes() == expected.bytes());
    assert!(!target.valid(&arena, Some(target.picture), Some(target.layer)));
    edit.revert(&mut arena).unwrap();
    assert!(before == bytes(&arena));
    doc::set(target.layer, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    let locked = Target::of(&arena, target.layer).unwrap();
    assert!(!locked.valid(&arena, Some(target.picture), Some(target.layer)));
}

#[test]
fn touch_room_keeps_eight_buttons_and_four_disjoint_views() {
    for room in [
        vec2(252., 362.),
        vec2(322., 550.),
        vec2(568., 128.),
        vec2(768., 190.),
        vec2(788., 548.),
    ] {
        for status in [false, true] {
            let bounds = Rect::from_min_size(pos2(12., 37.), room);
            let layout = layout::Layout::new(bounds, 44., status);
            for i in 0..8 {
                let hit = layout.button(i);
                assert!(bounds.expand(0.1).contains_rect(hit));
                assert!(
                    hit.width() >= 43.99 && hit.height() >= 43.99,
                    "{room:?} {hit:?}"
                );
                for j in 0..i {
                    assert!(!hit.shrink(0.1).intersects(layout.button(j)));
                }
            }
            for i in 0..4 {
                let pane = layout.pane(i, false);
                assert!(bounds.expand(0.1).contains_rect(pane));
                assert!(
                    pane.width() > 68. && pane.height() > 65.,
                    "{room:?} {pane:?}"
                );
                assert!(!pane.intersects(layout.bar));
                for j in 0..i {
                    assert!(!pane.intersects(layout.pane(j, false)));
                }
                let big = layout.pane(i, true);
                assert!(big.width() > pane.width());
                let fitted = layout::image(big, [320, 960]);
                assert!((fitted.width() * 3. - fitted.height()).abs() < 0.01);
            }
        }
    }
}

#[test]
fn preview_cache_refines_a_drag_then_sleeps_without_work() {
    let (_, mut inspector) = scene();
    for index in 0..4 {
        inspector.panes[index].shown = inspector.next_frame(false);
    }
    assert!(inspector.next_frame(false).is_none());
    inspector.chosen = 2;
    inspector.panes[2].view.yaw += 8.;
    inspector.panes[2].shown = inspector.next_frame(true);
    assert!(inspector.next_frame(true).is_none());
    assert!(!inspector.panes[2].ready());
    inspector.panes[2].shown = inspector.next_frame(false);
    assert!(inspector.panes[2].ready());
    inspector.expanded = true;
    inspector.panes[2].shown = inspector.next_frame(false);
    inspector.expanded = false;
    assert!(inspector.next_frame(false).is_none());
    assert_eq!(render::preview_size([4096, 2048], false, true), [160, 80]);
    assert_eq!(render::preview_size([1024, 2048], true, false), [260, 520]);
}

#[test]
fn touching_a_view_orbiting_and_resetting_leave_the_other_cameras_alone() {
    let (_, mut inspector) = scene();
    let original = inspector.panes.each_ref().map(|pane| pane.view);
    let ctx = egui::Context::default();
    let mut rice = sue_rice::RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    theme.apply(&ctx, None, None);
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(268., 386.));
    let mut tick = 0;
    let mut frame = |inspector: &mut Inspector, events: Vec<Event>| {
        tick += 1;
        let input = RawInput {
            screen_rect: Some(screen),
            time: Some(tick as f64 / 60.),
            events,
            ..RawInput::default()
        };
        let mut layout = None;
        ctx.run_ui(input, |ui| {
            Density::Touch.scope(ui, |ui| {
                layout = Some(layout::Layout::new(
                    ui.available_rect_before_wrap(),
                    44.,
                    false,
                ));
                inspector.controls(ui, &theme);
            });
        })
        .drop_without_applying_deltas();
        layout.unwrap()
    };
    let layout = frame(&mut inspector, vec![]);
    let start = layout.pane(3, false).center();
    let end = start + vec2(36., -15.);
    let press = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    };
    frame(&mut inspector, vec![Event::PointerMoved(start)]);
    frame(&mut inspector, vec![press(start, true)]);
    frame(
        &mut inspector,
        vec![Event::PointerMoved(start + vec2(14., -8.))],
    );
    frame(&mut inspector, vec![Event::PointerMoved(end)]);
    frame(&mut inspector, vec![press(end, false)]);
    assert_eq!(inspector.chosen, 3);
    assert_ne!(inspector.panes[3].view.yaw, original[3].yaw);
    let reset = layout.button(6).center();
    frame(&mut inspector, vec![Event::PointerMoved(reset)]);
    frame(&mut inspector, vec![press(reset, true)]);
    frame(&mut inspector, vec![press(reset, false)]);
    assert_eq!(inspector.panes.each_ref().map(|pane| pane.view), original);
    frame(
        &mut inspector,
        vec![Event::Key {
            key: Key::Num2,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert_eq!(inspector.chosen, 1);
    let swap = layout.button(5).center();
    frame(&mut inspector, vec![Event::PointerMoved(swap)]);
    frame(&mut inspector, vec![press(swap, true)]);
    frame(&mut inspector, vec![press(swap, false)]);
    assert_eq!(inspector.panes[1].view.yaw, 180.);
    // A pinch remains on the panel where it began. The synthetic
    // pointer that a touchscreen also sends cannot orbit that panel.
    let center = layout.pane(2, false).center();
    let fingers = |phase: egui::TouchPhase, distance: f32| {
        let mut events = vec![Event::PointerMoved(center)];
        for (id, dx) in [(1, -distance), (2, distance)] {
            events.push(Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(id),
                phase,
                pos: center + vec2(dx, 0.),
                force: None,
            });
        }
        events
    };
    frame(&mut inspector, fingers(egui::TouchPhase::Start, 14.));
    frame(&mut inspector, fingers(egui::TouchPhase::Move, 22.));
    frame(&mut inspector, fingers(egui::TouchPhase::End, 22.));
    assert_eq!(inspector.chosen, 2);
    assert!(inspector.panes[2].view.distance < original[2].distance);
    assert_eq!(inspector.panes[2].view.yaw, original[2].yaw);
}

#[test]
fn only_a_settled_nonempty_frame_enables_the_final_render() {
    let (_, mut inspector) = scene();
    let ctx = egui::Context::default();
    let finish = |inspector: &mut Inspector| {
        let start = sue_core::clock::Instant::now();
        while inspector.work.is_some() {
            inspector.poll(&ctx);
            if inspector.work.is_some() {
                assert!(start.elapsed() < std::time::Duration::from_secs(10));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        assert_eq!(inspector.error, None);
    };
    inspector.chosen = 1;
    inspector.schedule(true);
    finish(&mut inspector);
    assert!(!inspector.can_apply());
    inspector.schedule(false);
    finish(&mut inspector);
    assert!(inspector.can_apply());
    let view = inspector.panes[1].view;
    inspector.panes[1].view.pan[1] += 100.;
    assert!(!inspector.can_apply());
    inspector.schedule(false);
    finish(&mut inspector);
    assert!(!inspector.can_apply());
    assert!(inspector.panes[1].texture.is_none());
    inspector.panes[1].view = view;
    inspector.schedule(false);
    finish(&mut inspector);
    assert!(inspector.footer().accept.is_some());
    inspector.applying = true;
    inspector.work = Some(Work::camera(
        inspector.source.clone().unwrap(),
        view,
        inspector.target.size,
    ));
    assert!(!inspector.can_apply());
    finish(&mut inspector);
    let image = inspector.result.unwrap();
    assert_eq!([image.width(), image.height()], inspector.target.size);
}
