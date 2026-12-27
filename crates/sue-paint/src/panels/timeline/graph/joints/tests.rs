use super::*;
use motion::figure as actor;
use sue_core::ReversibleTransaction;

fn time(frame: i64) -> Time {
    Time::from_frames(frame, Rate::new(12, 1))
}

fn scene(
    world: bool,
    test: impl FnOnce(&mut SuePaint, &mut AppletContext<'_>, EntityId, EntityId),
) {
    crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let arena = &mut cx.world.arena;
        let (mut edit, layer) =
            three::new_layer(arena, picture, None, "Actor", figure::new_model("Figure")).unwrap();
        edit.apply(arena).unwrap();
        let primary = if world {
            let (mut edit, camera) = three::world::create(arena, picture, None).unwrap();
            edit.apply(arena).unwrap();
            three::world::attach(arena, picture, camera, layer)
                .unwrap()
                .apply(arena)
                .unwrap();
            paint.extras.world.selected = Some(layer);
            let place = three::Placement {
                position: [1., 2., -1.],
                ..Default::default()
            };
            motion::key_placement(arena, layer, time(0), &place, Ease::Linear)
                .apply(arena)
                .unwrap();
            camera
        } else {
            layer
        };
        anim::new_timeline(arena, picture, 12, 24)
            .apply(arena)
            .unwrap();
        paint.timeline_on = true;
        paint.doc_mut().unwrap().layer = Some(primary);
        assert_eq!(paint.active_figure(arena), Some(layer));
        assert_eq!(paint.key_target_layer(arena), Some(primary));
        motion::key_camera(
            arena,
            primary,
            time(0),
            &three::View3D::default(),
            Ease::Linear,
        )
        .apply(arena)
        .unwrap();
        let mut picker = Picker::default();
        assert!(picker.sync(arena, primary, Some(layer), None).is_none());
        let mut pose = actor::current(arena, layer, time(0)).unwrap();
        pose.place.position[0] = 0.25;
        for (frame, angle) in [(0, -30.), (12, -70.)] {
            pose.pose.0[6][0] = angle;
            let edit = actor::key(arena, layer, time(frame), &pose, Ease::Smooth).unwrap();
            anim::setup::with_layer_track(arena, picture, layer, edit)
                .apply(arena)
                .unwrap();
        }
        test(paint, cx, primary, layer);
    });
}

fn curve<'a>(arena: &'a Arena, rig: &'a Rig, axis: usize) -> Source<'a> {
    let picture = picture::picture_of(arena, rig.stamp.layer).unwrap();
    let sequence = anim::timeline(arena, picture).unwrap();
    Source::for_graph(
        arena,
        sequence,
        picture,
        rig.stamp.primary,
        12,
        axis,
        rig.joint(6, true),
    )
    .unwrap()
}

#[test]
fn joint_picker_follows_canvas_selection_and_edits_one_axis_and_undo() {
    scene(false, |_, cx, primary, layer| {
        let mut picker = Picker::default();
        let arena = &cx.world.arena;
        let rig = picker.sync(arena, primary, Some(layer), None).unwrap();
        assert_eq!(picker.selected, Some(6));
        assert!(
            rig.labels
                .iter()
                .all(|label| !label.contains("figure.pose."))
        );
        assert!(picker.sync(arena, primary, Some(layer), Some(9)).is_some());
        assert_eq!(picker.selected, Some(9));
        let field = curve(arena, &rig, 0);
        assert_eq!(field.channels().len(), 3);
        assert_eq!(field.first_keyed(), 0);
        assert_eq!(field.suffix(), "°");
        assert_eq!(field.current(), -70.);
        let mut expected = actor::sample(arena, layer, time(12)).unwrap();
        let before = expected.clone();
        let camera = motion::camera_at(arena, layer, time(12)).unwrap();
        let pick = Pick::key(time(12));
        assert_eq!(field.point(field.keys(), pick), Some([12., -70.]));
        let drag = field.propose(pick, [12., -82.5]).unwrap();
        let preview = graph::preview(field.entity, field.name(), drag).unwrap();
        assert_eq!(preview.sample(time(12)), Some(-82.5));
        assert_eq!(actor::sample(arena, layer, time(12)).unwrap(), before);
        let mut action = Action::default();
        Graph::default().commit(field, drag, &mut action);
        let depth = cx.history.depth();
        assert!(SuePaint::apply(cx, action.edit.unwrap()));
        assert_eq!(cx.history.depth(), depth + 1);
        expected.pose.0[6][0] = -82.5;
        assert_eq!(
            actor::sample(&cx.world.arena, layer, time(12)).unwrap(),
            expected
        );
        assert_eq!(
            motion::camera_at(&cx.world.arena, layer, time(12)),
            Some(camera)
        );
        assert!(cx.undo(false).unwrap());
        assert_eq!(
            actor::sample(&cx.world.arena, layer, time(12)).unwrap(),
            before
        );
    });
}

#[test]
fn joint_graph_in_world_preserves_the_camera_and_member_while_shaping_handles() {
    scene(true, |paint, cx, primary, layer| {
        let arena = &mut cx.world.arena;
        let mut picker = Picker::default();
        let rig = picker
            .sync(arena, primary, paint.active_figure(arena), Some(6))
            .unwrap();
        let camera = motion::camera_at(arena, primary, time(6)).unwrap();
        let place = motion::placement_at(arena, layer, time(6)).unwrap();
        let before = actor::sample(arena, layer, time(6)).unwrap();
        let field = curve(arena, &rig, 0);
        assert_eq!(field.entity.id(), layer);
        assert_eq!(field.world, Some(primary));
        assert!(!field.read_only());
        let name = field.name().to_owned();
        let handle = Pick {
            time: time(0),
            side: Some(Side::Out),
        };
        let drag = field.propose(handle, [3., -100.]).unwrap();
        let mut action = Action::default();
        Graph::default().commit(field, drag, &mut action);
        let mut edit = action.edit.unwrap();
        edit.apply(arena).unwrap();
        assert!(graph::manual(
            arena.get_by_id(layer).unwrap(),
            &name,
            time(0)
        ));
        let after = actor::sample(arena, layer, time(6)).unwrap();
        assert_ne!(after.pose.0[6][0], before.pose.0[6][0]);
        assert_eq!(after.place, before.place);
        assert_eq!(motion::camera_at(arena, primary, time(6)), Some(camera));
        assert_eq!(motion::placement_at(arena, layer, time(6)), Some(place));
        let mut ease = graph::set_ease(arena, layer, &name, time(0), Ease::Hold).unwrap();
        ease.apply(arena).unwrap();
        assert_eq!(
            actor::sample(arena, layer, time(6)).unwrap().pose.0[6][0],
            -30.
        );
        ease.revert(arena).unwrap();
        assert_eq!(actor::sample(arena, layer, time(6)).unwrap(), after);
        edit.revert(arena).unwrap();
        assert_eq!(actor::sample(arena, layer, time(6)).unwrap(), before);
        let picture = paint.picture().unwrap();
        let sequence = anim::timeline(arena, picture).unwrap();
        let native = Source::for_graph(arena, sequence, picture, primary, 6, 0, None).unwrap();
        assert_eq!(native.entity.id(), primary);
        assert_eq!(native.name(), three::YAW);
    });
}

#[test]
fn joint_graph_keeps_a_playable_rig_when_deleting_and_adding_axis_keys() {
    scene(false, |_, cx, primary, layer| {
        let arena = &mut cx.world.arena;
        let mut picker = Picker::default();
        let rig = picker.sync(arena, primary, Some(layer), Some(6)).unwrap();
        let field = curve(arena, &rig, 0);
        field
            .delete(Pick::key(time(12)))
            .unwrap()
            .apply(arena)
            .unwrap();
        let field = curve(arena, &rig, 0);
        assert!(!field.can_delete());
        assert!(field.delete(Pick::key(time(0))).is_none());
        assert_eq!(curve(arena, &rig, 1).keys().len(), 2);
        assert!(actor::keyed(arena, layer));
        let mut action = Action::default();
        field.add([6., -91.], &mut action).unwrap();
        action.edit.unwrap().apply(arena).unwrap();
        let at = actor::sample(arena, layer, time(6)).unwrap();
        assert_eq!(at.pose.0[6][0], -91.);
        assert_eq!(at.place.position[0], 0.25);
        assert_eq!(curve(arena, &rig, 1).keys().len(), 2);
    });
}

#[test]
fn joint_graph_respects_fixed_axes_limits_and_protected_actor_targets() {
    scene(true, |paint, cx, primary, layer| {
        use sue_core::txn::SetProperty;
        let picture = paint.picture().unwrap();
        let arena = &mut cx.world.arena;
        let mut picker = Picker::default();
        let rig = picker.sync(arena, primary, Some(layer), Some(6)).unwrap();
        let fixed = curve(arena, &rig, 2);
        assert!(fixed.read_only());
        assert!(!rig.joint(6, false).unwrap().fixed(2));
        assert_eq!(curve(arena, &rig, 0).bounded(10.), 0.);
        let mut sequence = anim::timeline(arena, picture).unwrap().clone();
        let track = anim::setup::track_of_layer(&sequence, layer).unwrap();
        sequence.tracks[track].locked = true;
        assert!(
            Source::for_graph(arena, &sequence, picture, primary, 0, 0, rig.joint(6, true))
                .unwrap()
                .read_only()
        );
        for id in [primary, picture, layer, rig.stamp.model] {
            let mut lock = SetProperty::new(id, picture::LOCKED, true);
            lock.apply(arena).unwrap();
            let rig = picker.sync(arena, primary, Some(layer), Some(6)).unwrap();
            let field = curve(arena, &rig, 0);
            assert!(field.read_only());
            let pick = Pick::key(time(12));
            assert!(field.propose(pick, [12., -90.]).is_none());
            assert!(field.delete(pick).is_none());
            assert!(field.add([4., -40.], &mut Action::default()).is_none());
            lock.revert(arena).unwrap();
        }
    });
}

#[test]
fn joint_picker_ignores_a_previous_skeleton_or_incomplete_pose_tracks() {
    scene(false, |_, cx, primary, layer| {
        let arena = &mut cx.world.arena;
        let mut picker = Picker::default();
        let rig = picker.sync(arena, primary, Some(layer), Some(6)).unwrap();
        let mut replace = sue_core::txn::SetProperty::new(
            rig.stamp.model,
            figure::KIND,
            figure::Kind::Hand.key(),
        );
        replace.apply(arena).unwrap();
        assert!(curve(arena, &rig, 0).read_only());
        assert!(picker.sync(arena, primary, Some(layer), Some(6)).is_none());
        replace.revert(arena).unwrap();
        let restored = picker.sync(arena, primary, Some(layer), Some(6)).unwrap();
        let name = curve(arena, &restored, 0).name().to_owned();
        // Removing a curve's final key keeps the remaining poses playable.
        for frame in [0, 12] {
            motion::delete_key(arena, layer, time(frame), Some(&name))
                .unwrap()
                .apply(arena)
                .unwrap();
        }
        assert!(actor::sample(arena, layer, time(6)).is_some());
        assert!(picker.sync(arena, primary, Some(layer), Some(6)).is_some());
        // Incomplete channels from an external file cannot drive the graph.
        let mut damaged = arena
            .get_by_id(layer)
            .unwrap()
            .ext::<Animation>()
            .unwrap()
            .clone();
        damaged.remove_channel(&name).unwrap();
        sue_core::txn::SetExtension::set(layer, damaged)
            .apply(arena)
            .unwrap();
        assert!(actor::sample(arena, layer, time(6)).is_none());
        assert!(picker.sync(arena, primary, Some(layer), Some(6)).is_none());
    });
}

fn follow_joint(paint: &mut SuePaint, arena: &Arena, primary: EntityId, layer: EntityId) {
    let picture = paint.picture().unwrap();
    let model = figure::of_layer(arena, layer).unwrap();
    let graph = &mut paint.anim_ui.graph;
    graph.set_open(true);
    graph.target = Some(Target {
        picture,
        primary,
        layer,
        rate: anim::timeline(arena, picture).unwrap().rate,
        length: anim::length(arena, picture),
        world: three::world::owner(arena, layer),
        joint: Some((model, arena.get_by_id(model).unwrap().revision(), 6)),
    });
}

#[test]
fn joint_graph_layer_edits_follow_the_actor_in_world_and_respect_track_locks() {
    scene(true, |paint, cx, primary, layer| {
        let picture = paint.picture().unwrap();
        let arena = &mut cx.world.arena;
        follow_joint(paint, arena, primary, layer);
        let mut sequence = anim::timeline(arena, picture).unwrap().clone();
        let row = anim::setup::track_of_layer(&sequence, layer).unwrap();
        let camera = arena.get_by_id(primary).unwrap().clone();
        let actor = arena.get_by_id(layer).unwrap().clone();
        assert_eq!(paint.timeline_selection(arena, &sequence).tracks, vec![row]);
        assert_eq!(paint.writable_key_layer(arena), Some(layer));
        paint.extras.world.selected = None;
        assert!(paint.writable_key_layer(arena).is_none());
        assert!(paint.timeline_selection(arena, &sequence).tracks.is_empty());
        paint.extras.world.selected = Some(layer);
        sequence.tracks[row].locked = true;
        let mut lock = sue_core::txn::SetExtension::set(picture, sequence);
        lock.apply(arena).unwrap();
        assert!(paint.writable_key_layer(arena).is_none());
        for action in [
            "anim.key.ease.hold",
            "anim.key.layer_delete",
            "anim.key.delete_all",
            "anim.keyframes",
            "anim.edit.delete",
        ] {
            paint.run(action, cx);
            assert_eq!(&actor, cx.world.arena.get_by_id(layer).unwrap(), "{action}");
            assert_eq!(
                &camera,
                cx.world.arena.get_by_id(primary).unwrap(),
                "{action}"
            );
        }
        lock.revert(&mut cx.world.arena).unwrap();
        paint.run("anim.key.ease.hold", cx);
        assert_eq!(
            actor::timing(&cx.world.arena, layer, time(0)).unwrap().here,
            Some(Ease::Hold)
        );
        paint.timeline_clipboard(cx, "delete");
        assert_eq!(
            actor::timing(&cx.world.arena, layer, time(0)).unwrap().here,
            None
        );
        assert_eq!(&camera, cx.world.arena.get_by_id(primary).unwrap());
        paint.anim_ui.graph.set_open(false);
        assert_eq!(paint.writable_key_layer(&cx.world.arena), Some(primary));
    });
}

#[test]
fn joint_graph_never_bakes_a_stale_or_invalid_pose_on_release() {
    scene(true, |paint, cx, _, layer| {
        let arena = &cx.world.arena;
        let model = figure::of_layer(arena, layer).unwrap();
        let base = actor::sample(arena, layer, time(0)).unwrap();
        let mut pose = base.pose.clone();
        pose.0[6][0] = -85.;
        let original = arena.get_by_id(layer).unwrap().clone();
        let still = arena.get_by_id(model).unwrap().clone();
        paint.preview_pose(cx, layer, &pose, None);
        assert!(paint.preview_figure(&cx.world.arena).is_some());
        paint.extras.world.selected = None;
        assert!(paint.preview_figure(&cx.world.arena).is_none());
        paint.finish_pose(cx, layer, &base.pose, &[], None);
        assert_eq!(cx.world.arena.get_by_id(layer).unwrap(), &original);
        paint.extras.world.selected = Some(layer);
        paint.doc_mut().unwrap().frame = 12;
        let name = actor::channels(&cx.world.arena, layer)[18].clone();
        let mut broken = original.ext::<Animation>().unwrap().clone();
        broken.channel_mut(&name).insert(Key {
            time: time(12),
            value: 1e40,
            interpolation: Interpolation::Linear,
        });
        sue_core::txn::SetExtension::set(layer, broken)
            .apply(&mut cx.world.arena)
            .unwrap();
        let before = cx.world.arena.get_by_id(layer).unwrap().clone();
        assert!(actor::keyed(&cx.world.arena, layer));
        assert!(paint.figure_now(&cx.world.arena, layer).is_none());
        paint.preview_pose(cx, layer, &pose, None);
        assert!(paint.preview_figure(&cx.world.arena).is_none());
        paint.finish_pose(cx, layer, &base.pose, &[], None);
        assert_eq!(cx.world.arena.get_by_id(model).unwrap(), &still);
        assert_eq!(cx.world.arena.get_by_id(layer).unwrap(), &before);
    });
}
