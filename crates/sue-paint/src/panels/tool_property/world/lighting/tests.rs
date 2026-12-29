//! Exercise the same requests as the inspector and the camera stage.

use super::*;
use crate::canvas::with_test_layers;
use crate::panels::tool_property::world::Action;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, accesskit::Role, pos2, vec2};
use sue_wm::{AppletContext, ui::Density};

fn current(paint: &SuePaint, cx: &AppletContext<'_>) -> State {
    State::of(paint, &cx.world.arena, paint.layer().unwrap()).unwrap()
}

fn act(paint: &mut SuePaint, cx: &mut AppletContext<'_>, change: Change) {
    let request = current(paint, cx).request(change);
    paint.world_action(cx, Action::Lighting(request));
}

fn create(paint: &mut SuePaint, cx: &mut AppletContext<'_>, timeline: bool) -> EntityId {
    paint.new_world(cx);
    let camera = paint.layer().unwrap();
    if timeline {
        let edit = anim::setup::create_timeline(
            &cx.world.arena,
            paint.picture().unwrap(),
            24,
            24,
            &anim::setup::Settings::named("Scene"),
        );
        assert!(SuePaint::apply(cx, edit));
        paint.timeline_on = true;
    }
    assert!(!current(paint, cx).value.enabled);
    act(paint, cx, Change::Enabled(true));
    assert!(current(paint, cx).value.enabled);
    camera
}

#[test]
fn world_light_drag_previews_then_commits_once_and_local_keeps_the_setup() {
    with_test_layers(vec![], |paint, cx, _| {
        let camera = create(paint, cx, false);
        let before = current(paint, cx);
        let depth = cx.history.depth();
        let mut light = Light {
            angle: -22.,
            intensity: 1.25,
            ambient: 0.125,
            follow: 0.5,
            opacity: 0.625,
            softness: 0.25,
            tint: [0.25, 0.5, 0.875],
            ..before.value
        };
        for height in [10., 20., 32.] {
            light.elevation = height;
            assert!(
                paint
                    .extras
                    .world
                    .lighting
                    .stage(before, light, false)
                    .is_none()
            );
            let preview = paint.static_world_view(&cx.world.arena).unwrap();
            assert_eq!(preview.world_lights, [(camera, light)]);
            assert_eq!(current(paint, cx).value, before.value);
            assert_eq!(cx.history.depth(), depth);
        }
        let request = paint
            .extras
            .world
            .lighting
            .stage(before, light, true)
            .unwrap();
        assert_eq!(request.change, Change::Static(light));
        paint.world_action(cx, Action::Lighting(request));
        assert_eq!(paint.world_light_preview(&cx.world.arena), None);
        assert_eq!(cx.history.depth(), depth + 1);
        assert_eq!(current(paint, cx).value, light);
        act(paint, cx, Change::Enabled(false));
        assert_eq!(
            current(paint, cx).value,
            Light {
                enabled: false,
                ..light
            }
        );
        assert!(cx.history.undo(cx.world).unwrap());
        assert_eq!(current(paint, cx).value, light);
        assert!(cx.history.undo(cx.world).unwrap());
        assert_eq!(current(paint, cx).value, before.value);
    });
}

#[test]
fn shared_world_light_keys_follow_the_playhead_and_survive_local_and_paused_modes() {
    with_test_layers(vec![], |paint, cx, _| {
        let camera = create(paint, cx, true);
        paint.doc_mut().unwrap().frame = 3;
        let first = current(paint, cx);
        let t = first.target.time.unwrap();
        act(paint, cx, Change::Key(t, first.value));
        let entity = cx.world.arena.get_by_id(camera).unwrap();
        assert!(lighting::has_key(entity, Time::ZERO) && lighting::has_key(entity, t));
        paint.doc_mut().unwrap().frame = 7;
        let next = current(paint, cx);
        let time = next.target.time.unwrap();
        assert!(!next.here);
        let light = Light {
            follow: 1.,
            angle: 17.,
            tint: [0.5, 0.25, 0.],
            ..next.value
        };
        let change = next.adjustment(light).unwrap();
        assert_eq!(change, Change::Key(time, light));
        act(paint, cx, change);
        assert_eq!(current(paint, cx).value, light);
        act(paint, cx, Change::Ease(time, Ease::Hold));
        assert_eq!(current(paint, cx).ease, Some(Ease::Hold));
        act(paint, cx, Change::Enabled(false));
        let local = current(paint, cx);
        assert!(local.keyed && local.here && !local.can_adjust());
        act(paint, cx, Change::Enabled(true));
        assert_eq!(current(paint, cx).value, light);

        assert!(SuePaint::apply(cx, motion::enable_keyframes(camera, false)));
        let paused = current(paint, cx);
        assert!(paused.paused && paused.keyed && !paused.can_adjust());
        assert!(paused.adjustment(light).is_none());
        assert!(SuePaint::apply(cx, motion::enable_keyframes(camera, true)));
        paint.timeline_on = false;
        assert!(!current(paint, cx).can_adjust());
        paint.timeline_on = true;
        assert_eq!(current(paint, cx).value, light);

        act(paint, cx, Change::Reset(time));
        assert_eq!(current(paint, cx).value, first.value);
        act(paint, cx, Change::Remove(time));
        let entity = cx.world.arena.get_by_id(camera).unwrap();
        assert!(!lighting::has_key(entity, time));
        assert!(lighting::has_key(entity, t));
        assert!(cx.history.undo(cx.world).unwrap());
        assert!(current(paint, cx).here);
    });
}

#[test]
fn world_light_draft_cannot_leak_across_seeks_revisions_or_cameras() {
    with_test_layers(vec![], |paint, cx, _| {
        let camera = create(paint, cx, true);
        let state = current(paint, cx);
        let next = Light {
            elevation: -20.,
            ..state.value
        };
        let request = state.request(state.adjustment(next).unwrap());
        assert!(
            paint
                .extras
                .world
                .lighting
                .stage(state, next, false)
                .is_none()
        );
        assert_eq!(
            paint.world_light_preview(&cx.world.arena),
            Some((camera, next))
        );
        let depth = cx.history.depth();
        paint.doc_mut().unwrap().frame = 2;
        assert_eq!(paint.world_light_preview(&cx.world.arena), None);
        paint.world_action(cx, Action::Lighting(request));
        assert_eq!(cx.history.depth(), depth);
        paint.doc_mut().unwrap().frame = 0;
        act(paint, cx, Change::Enabled(false));
        assert_eq!(paint.world_light_preview(&cx.world.arena), None);
        paint.world_action(cx, Action::Lighting(request));
        assert_eq!(cx.history.depth(), depth + 1);
        paint.new_world(cx);
        assert_ne!(paint.layer(), Some(camera));
        let depth = cx.history.depth();
        paint.world_action(cx, Action::Lighting(request));
        assert_eq!(cx.history.depth(), depth);
        assert!(!current(paint, cx).value.enabled);
    });
}

#[test]
fn world_shadows_narrow_touch_can_set_both_switches_while_local() {
    with_test_layers(vec![], |paint, cx, _| {
        paint.new_world(cx);
        let camera = paint.layer().unwrap();
        paint.world_action(cx, Action::AddPlane);
        let plane = paint.layer().unwrap();
        paint.focus_world(&cx.world.arena, camera, Some(plane));
        let depth = cx.history.depth();
        assert!(!lighting::casts(&cx.world.arena, plane));
        assert!(lighting::receives(&cx.world.arena, plane));
        let context = egui::Context::default();
        cx.theme.apply(&context, None, None);
        context.enable_accesskit();
        let mut tick = 0;
        for name in [
            tr!("world-light-member-cast"),
            tr!("world-light-member-receive"),
        ] {
            let state = current(paint, cx);
            assert!(!state.value.enabled);
            let mut frame = |events: Vec<Event>| {
                tick += 1;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(144., 400.))),
                    time: Some(f64::from(tick) / 60.),
                    events,
                    ..Default::default()
                };
                let mut action = None;
                let output = context.run_ui(input, |ui| {
                    Density::Touch.scope(ui, |ui| {
                        if let Some(request) =
                            state.member_controls(ui, cx.theme, &cx.world.arena, plane)
                        {
                            action = Some(request);
                        }
                    });
                });
                let mut at = None;
                for (_, node) in &output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                {
                    if node.role() != Role::CheckBox {
                        continue;
                    }
                    let rect = node.bounds().unwrap();
                    assert!(rect.x0 >= -0.5 && rect.x1 <= 144.5);
                    assert!(rect.y1 - rect.y0 >= f64::from(Density::Touch.min_hit()) - 0.5);
                    if node.label() == Some(name.as_str()) {
                        at = Some(pos2(
                            ((rect.x0 + rect.x1) * 0.5) as f32,
                            ((rect.y0 + rect.y1) * 0.5) as f32,
                        ));
                    }
                }
                output.drop_without_applying_deltas();
                (at, action)
            };
            let point = frame(vec![]).0.unwrap_or_else(|| panic!("{name}"));
            let press = |pressed| Event::PointerButton {
                pos: point,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(vec![Event::PointerMoved(point), press(true)]);
            let request = frame(vec![press(false)])
                .1
                .unwrap_or_else(|| panic!("{name}"));
            paint.world_action(cx, Action::Lighting(request));
        }
        assert_eq!(cx.history.depth(), depth + 2);
        assert!(lighting::casts(&cx.world.arena, plane));
        assert!(!lighting::receives(&cx.world.arena, plane));
        assert!(!current(paint, cx).value.enabled);
        assert!(cx.history.undo(cx.world).unwrap());
        assert!(lighting::receives(&cx.world.arena, plane));
        assert!(cx.history.undo(cx.world).unwrap());
        assert!(!lighting::casts(&cx.world.arena, plane));
    });
}

#[test]
fn world_shadows_target_the_linked_folder_and_reject_stale_member_edits() {
    use crate::doc;
    use member::Member;

    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let camera = create(paint, cx, false);
        let (spawn, ink) =
            doc::add_vector_layer(&cx.world.arena, picture, None, "Ink".to_owned()).unwrap();
        assert!(SuePaint::apply(cx, spawn));
        let (edit, folder) = doc::new_folder(&cx.world.arena, picture, Some(ink), true);
        assert!(SuePaint::apply(cx, edit));
        paint.world_action(cx, Action::Attach(folder));
        let member = Member::of(&cx.world.arena, camera, ink).unwrap();
        assert_eq!(member.id, folder);
        let before = cx.world.arena.get_by_id(ink).unwrap().revision();
        let state = current(paint, cx);
        let depth = cx.history.depth();
        let request = state.request(Change::Casts(member, true));
        paint.extras.world.selected = None;
        paint.world_action(cx, Action::Lighting(request));
        assert_eq!(cx.history.depth(), depth);
        paint.extras.world.selected = Some(ink);
        paint.world_action(cx, Action::Lighting(request));
        assert_eq!(cx.history.depth(), depth + 1);
        assert!(lighting::casts(&cx.world.arena, folder));
        assert!(lighting::casts(&cx.world.arena, ink));
        assert_eq!(cx.world.arena.get_by_id(ink).unwrap().revision(), before);
        paint.world_action(
            cx,
            Action::Lighting(state.request(Change::Receives(member, false))),
        );
        assert_eq!(cx.history.depth(), depth + 1);
        assert!(lighting::receives(&cx.world.arena, folder));
    });
}

#[test]
fn world_light_touch_and_desktop_can_switch_pages_and_return_to_local() {
    for (width, density) in [(284., Density::Touch), (428., Density::Regular)] {
        with_test_layers(vec![], |paint, cx, _| {
            let _camera = create(paint, cx, true);
            let state = current(paint, cx);
            let context = egui::Context::default();
            cx.theme.apply(&context, None, None);
            context.enable_accesskit();
            let editor = &mut paint.extras.world.lighting;
            editor.open = true;
            let mut tick = 0;
            let mut frame = |events: Vec<Event>| {
                tick += 1;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1200.))),
                    time: Some(f64::from(tick) / 60.),
                    events,
                    ..Default::default()
                };
                let mut action = None;
                let output = context.run_ui(input, |ui| {
                    density.scope(ui, |ui| {
                        if let Some(request) = editor.show(ui, cx.theme, Some(state)) {
                            action = Some(request.change);
                        }
                    });
                });
                let nodes = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        let label = node.label()?;
                        let rect = node.bounds()?;
                        if matches!(node.role(), Role::Slider | Role::RadioButton) {
                            assert!(
                                rect.x0 >= -0.5 && rect.x1 <= f64::from(width) + 0.5,
                                "{label}"
                            );
                        }
                        Some((
                            label.to_owned(),
                            pos2(
                                ((rect.x0 + rect.x1) * 0.5) as f32,
                                ((rect.y0 + rect.y1) * 0.5) as f32,
                            ),
                        ))
                    })
                    .collect::<Vec<_>>();
                output.drop_without_applying_deltas();
                (nodes, action)
            };
            let mut click = |button: String, visible: String| {
                let (nodes, _) = frame(vec![]);
                assert!(nodes.iter().any(|(name, _)| *name == visible), "{visible}");
                let point = nodes
                    .iter()
                    .find(|(name, _)| *name == button)
                    .unwrap_or_else(|| panic!("{button}"))
                    .1;
                let press = |pressed| Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                frame(vec![Event::PointerMoved(point), press(true)]);
                frame(vec![press(false)]).1
            };
            assert_eq!(
                click(tr!("light-key-add"), tr!("world-light-follow")),
                Some(Change::Key(state.target.time.unwrap(), state.value))
            );
            assert_eq!(
                click(tr!("world-light-shadows"), tr!("world-light-follow")),
                None
            );
            assert_eq!(
                click(tr!("world-light-local"), tr!("shadow-softness")),
                Some(Change::Enabled(false))
            );
        });
    }
}

#[test]
fn opening_world_lighting_brings_its_controls_into_a_short_palette() {
    with_test_layers(vec![], |paint, cx, _| {
        create(paint, cx, false);
        let state = current(paint, cx);
        let context = egui::Context::default();
        cx.theme.apply(&context, None, None);
        let editor = &mut paint.extras.world.lighting;
        let mut tick = 0;
        // The button's place under rows that fill the view, and the view.
        let mut frame = |events: Vec<Event>| {
            tick += 1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300., 200.))),
                time: Some(f64::from(tick) / 60.),
                events,
                ..Default::default()
            };
            let mut at = Pos2::ZERO;
            context
                .run_ui(input, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add_space(150.);
                        at = ui.cursor().min;
                        editor.show(ui, cx.theme, Some(state));
                    });
                })
                .drop_without_applying_deltas();
            (at, editor.open)
        };
        let (closed, open) = frame(vec![]);
        assert!(!open && closed.y >= 150.);
        let point = closed + vec2(40., 10.);
        let press = |pressed| Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(point), press(true)]);
        assert!(frame(vec![press(false)]).1, "a click opens it");
        let (shown, _) = (0..3).map(|_| frame(vec![])).last().unwrap();
        assert!(shown.y.abs() < 12., "its button is at the top: {shown:?}");
        // Only opening moves the page: a later frame leaves it alone.
        assert_eq!(frame(vec![]).0, shown);
    });
}
