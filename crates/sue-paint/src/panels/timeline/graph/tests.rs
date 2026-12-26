use super::*;
use sue_core::ReversibleTransaction;

fn source(arena: &Arena, layer: EntityId) -> Source<'_> {
    Source {
        arena,
        entity: arena.get_by_id(layer).unwrap(),
        rate: Rate::new(12, 1),
        length: 24,
        frame: 3,
        size: [64, 64],
        camera: false,
        locked: false,
        channel: 0,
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
    let mut delete = channel(&arena, id, three::PAN_Y)
        .delete(Pick::key(time))
        .unwrap();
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
