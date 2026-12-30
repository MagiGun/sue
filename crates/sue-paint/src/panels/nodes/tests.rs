use super::*;

#[test]
fn zoom_keeps_the_point_under_the_pointer_and_stays_within_reach() {
    let view = TSTransform::new(vec2(30.0, -12.0), 0.8);
    let at = vec2(210.0, 90.0);
    let before = view.inverse() * at.to_pos2();
    for by in [1.3, 0.6, 100.0, 0.001] {
        let after = zoomed(view, by, at);
        assert!(ZOOM.contains(&after.scaling));
        assert!((after.inverse() * at.to_pos2()).distance(before) < 1e-2);
    }
}

#[test]
fn a_wire_is_hit_along_its_curve_and_not_beside_it() {
    let (from, to) = (pos2(0.0, 0.0), pos2(200.0, 100.0));
    let shape = wire(from, to, Stroke::NONE);
    for step in 0..=10 {
        let on = shape.sample(step as f32 / 10.0);
        assert!(distance(from, to, on) < 1.0);
    }
    assert!(distance(from, to, pos2(100.0, 0.0)) > 20.0);
}

#[test]
fn a_new_node_in_a_wire_moves_everything_behind_it() {
    let mut arena = Arena::new();
    let (edit, picture) = crate::doc::create(&crate::doc::NewPicture {
        width: 32,
        height: 32,
        ..Default::default()
    })
    .unwrap();
    let mut history = sue_core::UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let nodes = Nodes::of(&arena, picture);
    let output = nodes.output().unwrap();
    let place = pos2(300.0, 0.0);
    let moved = NodesUi::default().make_room(&nodes, place, output);
    let [x, y] = nodes.graph().node(output).unwrap().position;
    assert!(x < place.x + WIDTH + APART);
    assert_eq!(moved, [GraphOp::Move(output, [place.x + WIDTH + APART, y])]);
    // Nothing moves where there is room.
    assert!(
        NodesUi::default()
            .make_room(&nodes, pos2(-400.0, 0.0), output)
            .is_empty()
    );
}
