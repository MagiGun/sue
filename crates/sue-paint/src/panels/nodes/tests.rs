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
    let moved = NodesUi::default().make_room(&nodes, place.x + WIDTH, &[output]);
    let [x, y] = nodes.graph().node(output).unwrap().position;
    assert!(x < place.x + WIDTH + APART);
    assert_eq!(moved, [GraphOp::Move(output, [place.x + WIDTH + APART, y])]);
    // Nothing moves where there is room.
    assert!(
        NodesUi::default()
            .make_room(&nodes, WIDTH - 400.0, &[output])
            .is_empty()
    );
}

#[test]
fn a_node_that_grew_moves_into_the_pane_by_its_start() {
    let pane = vec2(400.0, 300.0);
    let at = |x: f32, y: f32, w: f32| Rect::from_min_size(pos2(x, y), vec2(w, 100.0));
    assert_eq!(inwards(at(20.0, 20.0, 200.0), pane), Vec2::ZERO);
    assert_eq!(inwards(at(300.0, 250.0, 200.0), pane), vec2(-100.0, -50.0));
    assert_eq!(inwards(at(-30.0, 20.0, 200.0), pane), vec2(30.0, 0.0));
    // Wider than the pane: from its left edge on.
    assert_eq!(inwards(at(100.0, 20.0, 900.0), pane), vec2(-100.0, 0.0));
}

#[test]
fn a_large_graph_opens_large_enough_to_read_at_its_output() {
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
    let far = nodes.change(
        "Move".to_owned(),
        vec![GraphOp::Move(output, [3000.0, 40.0])],
    );
    history.apply(&mut arena, far).unwrap();
    let nodes = Nodes::of(&arena, picture);
    let pane = Rect::from_min_size(pos2(50.0, 50.0), vec2(700.0, 400.0));
    let inside = Rect::from_min_size(Pos2::ZERO, pane.size());
    let mut own = NodesUi::default();
    own.fit(&nodes, pane, READ[0], PART[0]);
    let view = own.view.unwrap();
    assert_eq!(view.scaling, PART[0]);
    assert!(inside.contains_rect(view * own.rect(&nodes, output)));
    // The button shows all of it.
    own.fit(&nodes, pane, *ZOOM.start(), *ZOOM.start());
    let view = own.view.unwrap();
    assert!(view.scaling < READ[0]);
    assert!(inside.contains_rect(view * own.bounds(&nodes).shrink(1.0)));
}

#[test]
fn a_graph_of_three_nodes_opens_whole_on_a_phone() {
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
    let wide = |x: f32| nodes.change("Move".to_owned(), vec![GraphOp::Move(output, [x, 0.0])]);
    let mut edits = vec![wide(520.0), wide(1040.0)];
    let phone = Rect::from_min_size(Pos2::ZERO, vec2(336.0, 190.0));
    let mut own = NodesUi {
        touch: true,
        ..Default::default()
    };
    history.apply(&mut arena, edits.remove(0)).unwrap();
    let nodes = Nodes::of(&arena, picture);
    own.fit(&nodes, phone, READ[1], PART[1]);
    let view = own.view.unwrap();
    assert!((READ[1]..PART[1]).contains(&view.scaling), "{view:?}");
    assert!(phone.contains_rect(view * own.bounds(&nodes).shrink(1.0)));
    // A longer one would be too small to read: a part of it, as large as
    // fingers need it.
    history.apply(&mut arena, edits.remove(0)).unwrap();
    let nodes = Nodes::of(&arena, picture);
    own.fit(&nodes, phone, READ[1], PART[1]);
    let view = own.view.unwrap();
    assert_eq!(view.scaling, PART[1]);
    assert!(phone.contains_rect(view * own.rect(&nodes, output)));
}
