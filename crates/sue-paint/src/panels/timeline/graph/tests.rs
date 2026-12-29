use super::*;
use sue_core::ReversibleTransaction;

fn source(arena: &Arena, layer: EntityId) -> Source<'_> {
    let entity = arena.get_by_id(layer).unwrap();
    Source {
        arena,
        entity,
        rate: Rate::new(12, 1),
        length: 24,
        frame: 3,
        size: [64, 64],
        camera: false,
        world: three::world::owner(arena, layer),
        lighting: motion::light::keyed(entity).then(|| motion::light::editable(arena, layer)),
        locked: false,
        channel: 0,
        joint: None,
    }
}

fn channel<'a>(arena: &'a Arena, layer: EntityId, key: &str) -> Source<'a> {
    let mut source = source(arena, layer);
    source.channel = source
        .channels()
        .iter()
        .position(|&name| name == key)
        .unwrap();
    source
}

#[test]
fn a_camera_only_curve_opens_selected_and_can_be_retimed_and_removed() {
    let mut arena = Arena::new();
    let layer = Entity::empty("Cube", three::CLASS).with_property(three::PAN_Y, -0.25);
    let id = layer.id();
    arena.insert(layer);
    let pan = channel(&arena, id, three::PAN_Y);
    assert_eq!(pan.current(), -0.25);
    assert_eq!(pan.suffix(), "");
    assert_eq!(&pan.channels()[7..], &motion::VALUES);
    let mut action = Action::default();
    let pick = pan.add([3., pan.current()], &mut action).unwrap();
    action.edit.unwrap().apply(&mut arena).unwrap();
    let mut chosen = source(&arena, id);
    chosen.channel = chosen.first_keyed();
    assert_eq!(chosen.name(), three::PAN_Y);
    assert_eq!(chosen.keys().len(), 1);
    let time = chosen.time(8);
    let drag = chosen.propose(pick, [8., 0.75]).unwrap();
    let mut edit = Action::default();
    Graph::default().commit(chosen, drag, &mut edit);
    edit.edit.unwrap().apply(&mut arena).unwrap();
    assert_eq!(motion::key_times(&arena, id), [time]);
    assert_eq!(motion::camera_at(&arena, id, time).unwrap().pan, [0., 0.75]);
    let mut delete = channel(&arena, id, three::PAN_Y).delete(&[time]).unwrap();
    delete.apply(&mut arena).unwrap();
    assert_eq!(motion::camera_at(&arena, id, time), None);
    delete.revert(&mut arena).unwrap();
    assert_eq!(motion::camera_at(&arena, id, time).unwrap().pan, [0., 0.75]);
}

#[test]
fn graph_camera_values_use_degrees_model_units_and_percent_alongside_2d_keys() {
    let mut arena = Arena::new();
    let layer = Entity::empty("Model", three::CLASS);
    let id = layer.id();
    arena.insert(layer);
    for (name, suffix, value) in [
        (three::YAW, "°", 450.),
        (three::PITCH, "°", -95.),
        (three::PAN_X, "", 0.125),
        (three::PAN_Y, "", -0.25),
        (three::DISTANCE, "", -1.),
        (three::FOV, "°", 175.),
        (three::MANGA, "%", 25.),
        (motion::POSITION_X, "px", 12.),
    ] {
        let field = channel(&arena, id, name);
        assert_eq!(field.suffix(), suffix);
        let mut action = Action::default();
        field.add([3., value], &mut action).unwrap();
        action.edit.unwrap().apply(&mut arena).unwrap();
    }
    let time = source(&arena, id).time(3);
    assert_eq!(
        motion::camera_at(&arena, id, time),
        Some(three::View3D {
            yaw: 450.,
            pitch: -89.,
            pan: [0.125, -0.25],
            distance: 0.5,
            fov: 150.,
            manga: 0.25,
            ..Default::default()
        })
    );
    assert_eq!(
        motion::pose(&arena, id, time, [64, 64]).unwrap().position,
        [12., 0.]
    );
    let flat = Entity::empty("Drawing", "sue.layer");
    let id = flat.id();
    arena.insert(flat);
    let flat = source(&arena, id);
    assert_eq!(flat.channels(), &motion::VALUES);
    assert_eq!(
        (Source {
            camera: true,
            ..flat
        })
        .channels(),
        &camera::VALUES
    );
}

#[test]
fn light_axes_appear_only_after_keying_and_keep_their_limits_in_world_space() {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 32,
        height: 32,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let (mut create, camera) = three::world::create(&arena, picture, None).unwrap();
    create.apply(&mut arena).unwrap();
    let (mut create, model) = three::world::add_object(&arena, picture, camera, 0).unwrap();
    create.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 12, 24)
        .apply(&mut arena)
        .unwrap();
    let time = source(&arena, model).time(3);
    let still = three::View3D::of(arena.get_by_id(model).unwrap());
    assert!(!source(&arena, model).channels().contains(&three::FOG));
    motion::light::key(&arena, model, Time::ZERO, &still, motion::Ease::Linear)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(!source(&arena, camera).channels().contains(&three::FOG));
    for (axis, value, unit) in [
        (three::LIGHT, 80., "°"),
        (three::LIGHT_HEIGHT, 130., "°"),
        (three::INTENSITY, 250., "%"),
        (three::AMBIENT, 50., "%"),
        (three::FOG, 75., "%"),
        (three::FOG_HEIGHT, -20., "%"),
    ] {
        let field = channel(&arena, model, axis);
        assert_eq!(field.suffix(), unit);
        let mut action = Action::default();
        field.add([3., value], &mut action).unwrap();
        action.edit.unwrap().apply(&mut arena).unwrap();
    }
    let actual = motion::light::view_at(&arena, model, time).unwrap();
    assert_eq!(
        actual,
        three::View3D {
            light: 80.,
            light_height: 89.,
            intensity: 2.,
            ambient: 0.5,
            fog: 0.75,
            fog_height: 0.,
            ..still
        }
    );
    assert!(motion::camera_at(&arena, model, time).is_none());
}

#[test]
fn a_world_member_edits_one_axis_at_a_time_with_its_own_units_and_baseline() {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 32,
        height: 32,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let (mut create, camera) = three::world::create(&arena, picture, None).unwrap();
    create.apply(&mut arena).unwrap();
    let (mut create, plane) = three::world::add_plane(&arena, picture, camera).unwrap();
    create.apply(&mut arena).unwrap();
    let (mut create, model) = three::world::add_object(&arena, picture, camera, 0).unwrap();
    create.apply(&mut arena).unwrap();
    let base = three::Placement {
        position: [1., 2., -3.],
        turn: [45., 30., 15.],
        scale: 1.5,
    };
    for layer in [plane, model] {
        three::world::place(&arena, camera, layer, &base)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let field = channel(&arena, layer, three::OBJECT_Z);
        assert_eq!(&field.channels()[..7], &motion::PLACEMENT_VALUES);
        assert_eq!(&field.channels()[7..], &motion::VALUES);
        assert_eq!(field.current(), -3.);
        assert_eq!(field.suffix(), "");
        assert_eq!(field.step(), 0.1);
        let mut action = Action::default();
        let pick = field.add([4., 1.], &mut action).unwrap();
        action.edit.unwrap().apply(&mut arena).unwrap();
        let field = channel(&arena, layer, three::OBJECT_Z);
        assert_eq!(field.first_keyed(), field.channel);
        assert_eq!(field.keys().len(), 2);
        assert_eq!(field.keys()[0].value, -3.);
        let drag = field.propose(pick, [8., 7.]).unwrap();
        let mut action = Action::default();
        Graph::default().commit(field, drag, &mut action);
        action.edit.unwrap().apply(&mut arena).unwrap();
        let time = source(&arena, layer).time(8);
        for (name, suffix, value) in [
            (three::OBJECT_X, "", -1.),
            (three::OBJECT_Y, "", 0.25),
            (three::OBJECT_YAW, "°", 540.),
            (three::OBJECT_PITCH, "°", -175.),
            (three::OBJECT_ROLL, "°", 181.),
            (three::OBJECT_SCALE, "%", 350.),
        ] {
            let field = channel(&arena, layer, name);
            assert_eq!(field.suffix(), suffix);
            let mut action = Action::default();
            field.add([8., value], &mut action).unwrap();
            action.edit.unwrap().apply(&mut arena).unwrap();
        }
        assert_eq!(motion::placement_at(&arena, layer, Time::ZERO), Some(base));
        assert_eq!(
            motion::placement_at(&arena, layer, time),
            Some(three::Placement {
                position: [-1., 0.25, 7.],
                turn: [540., -175., 181.],
                scale: 3.5,
            })
        );
        assert_eq!(motion::camera_at(&arena, layer, time), None);
        let scale = channel(&arena, layer, three::OBJECT_SCALE);
        assert_eq!(
            scale.bounded(100.),
            f64::from(*three::Placement::SCALES.end())
        );
        assert_eq!(
            scale.bounded(0.),
            f64::from(*three::Placement::SCALES.start())
        );
    }
    let camera = source(&arena, camera);
    assert!(camera.channels().contains(&three::TRAVEL));
    assert!(!camera.channels().contains(&three::OBJECT_Z));
}

#[test]
fn a_group_stops_at_value_limits_and_keeps_the_shape_it_had() {
    use crate::anim::motion::batch::Op;
    use group::Grip;
    let mut arena = Arena::new();
    let layer = Entity::empty("Drawing", "sue.layer");
    let id = layer.id();
    arena.insert(layer);
    let time = |frame| Time::from_frames(frame, Rate::new(12, 1));
    for (frame, value) in [(2, 0.25), (6, 0.75), (10, 0.5)] {
        motion::key(
            &arena,
            id,
            time(frame),
            &[(motion::OPACITY, value)],
            Ease::Linear,
        )
        .apply(&mut arena)
        .unwrap();
    }
    let field = channel(&arena, id, motion::OPACITY);
    let two = [time(2), time(6)];
    // Shown in percent: up by 80 stops with the higher key on 100.
    let up = field
        .group_op(&two, Grip::Key(two[0]), [9.0, 80.0])
        .unwrap();
    assert_eq!(
        up,
        Op::Move {
            frames: 3,
            value: 0.25
        }
    );
    let taller = field.group_op(&two, Grip::High, [0.0, 900.0]).unwrap();
    assert_eq!(
        taller,
        Op::Scale {
            pivot: 0.25,
            factor: 1.5
        }
    );
    let wider = field.group_op(&two, Grip::First, [-7.0, 0.0]).unwrap();
    assert_eq!(wider, Op::Retime { first: 0, last: 6 });

    let mut graph = Graph::default();
    graph.toggle(time(6));
    assert!(graph.group.times.is_empty() && graph.selected == Some(Pick::key(time(6))));
    graph.toggle(time(2));
    assert_eq!(graph.group.times, two);
    let mut action = Action::default();
    graph.commit_group(field, Grip::Key(time(6)), up, &mut action);
    assert_eq!((action.frame, action.shown.is_some()), (Some(9), true));
    assert_eq!(graph.group.times, [time(5), time(9)]);
    action.edit.unwrap().apply(&mut arena).unwrap();
    let field = channel(&arena, id, motion::OPACITY);
    let keys: Vec<_> = field.keys().iter().map(|k| (k.time, k.value)).collect();
    assert_eq!(keys, [(time(5), 0.5), (time(9), 1.0), (time(10), 0.5)]);
    // A key that is gone leaves the group, and one key is no group.
    graph.refresh_group(&field.keys()[1..]);
    assert!(graph.group.times.is_empty());
    assert!(graph.selected == Some(Pick::key(time(9))));
}
