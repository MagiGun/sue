use super::*;
use crate::anim::setup;
use crate::three::{self, world};
use crate::{composite, doc};
use sue_core::txn::SetProperty;
use sue_core::{Rate, ReversibleTransaction, SueFile, Time, UndoStack};
use sue_model::picture;

fn scene() -> (Arena, EntityId, EntityId, [EntityId; 3]) {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: 96,
        height: 64,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let (mut make, world) = world::create(&arena, picture, None).unwrap();
    make.apply(&mut arena).unwrap();
    let planes = std::array::from_fn(|_| {
        let (mut make, id) = world::add_plane(&arena, picture, world).unwrap();
        make.apply(&mut arena).unwrap();
        id
    });
    (arena, picture, world, planes)
}

fn origin(member: EntityId) -> Parent {
    Parent {
        member,
        joint: None,
    }
}

fn set(arena: &mut Arena, world: EntityId, id: EntityId, at: Placement) {
    world::place(arena, world, id, &at)
        .unwrap()
        .apply(arena)
        .unwrap();
}

fn reopened(arena: &Arena) -> Arena {
    let mut file = SueFile::new();
    file.set_arena(arena);
    SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap()
}

fn close(a: Point, b: Point) {
    assert!(
        a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 0.0002),
        "{a:?} vs {b:?}"
    );
}

fn same(a: Placement, b: Placement) {
    for p in [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
        close(a.apply(p), b.apply(p));
    }
}

fn tilted() -> Placement {
    Placement {
        position: [0.3, -0.18, 0.12],
        turn: [36., -50., 23.],
        scale: 1.25,
    }
}

#[test]
fn nested_links_keep_world_points_across_reparent_release_reopen_and_undo() {
    let (mut arena, _, world, [root, middle, prop]) = scene();
    set(&mut arena, world, root, tilted());
    let start = Placement {
        position: [-0.37, 0.4, 0.9],
        turn: [84., 107., -23.],
        scale: 0.32,
    };
    set(&mut arena, world, prop, start);
    bind(&arena, world, middle, origin(root), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut stack = UndoStack::new();
    let attach = bind(&arena, world, prop, origin(middle), None).unwrap();
    stack.apply(&mut arena, attach).unwrap();
    same(resolved(&arena, world, prop, None).unwrap(), start);
    stack.undo(&mut arena).unwrap();
    assert_eq!(parent(&arena, prop), None);
    assert_eq!(Placement::of(arena.get_by_id(prop).unwrap()), start);
    stack.redo(&mut arena).unwrap();
    let mut arena = reopened(&arena);
    assert_eq!(children(&arena, middle), [prop]);
    assert!(parent_valid(&arena, prop));
    let step = Placement {
        position: [1., 0.7, -0.33],
        turn: [18., 0., 90.],
        scale: 2.,
    };
    set(&mut arena, world, root, step);
    let local = |id| Placement::of(arena.get_by_id(id).unwrap());
    let now = resolved(&arena, world, prop, None).unwrap();
    for p in [[0.; 3], [0.13, -0.17, 0.8]] {
        close(
            now.apply(p),
            step.apply(local(middle).apply(local(prop).apply(p))),
        );
    }
    bind(&arena, world, prop, origin(root), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    same(resolved(&arena, world, prop, None).unwrap(), now);
    let mut release = release(&arena, world, prop, None).unwrap();
    release.apply(&mut arena).unwrap();
    assert_eq!(parent(&arena, prop), None);
    same(Placement::of(arena.get_by_id(prop).unwrap()), now);
    release.revert(&mut arena).unwrap();
    assert_eq!(parent(&arena, prop), Some(origin(root)));
    same(resolved(&arena, world, prop, None).unwrap(), now);
}

#[test]
fn inverse_gestures_round_trip_poles_turns_and_live_ancestors() {
    let (mut arena, _, world, [root, prop, _]) = scene();
    bind(&arena, world, prop, origin(root), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let preview = FrameView {
        world_place: Some((root, tilted())),
        ..Default::default()
    };
    for pitch in [-90., 90., 125., 89.999, -270.] {
        let local = Placement {
            turn: [726., pitch, -419.],
            scale: 0.65,
            ..tilted()
        };
        set(&mut arena, world, prop, local);
        let world_at = resolved(&arena, world, prop, Some(&preview)).unwrap();
        let point = [0.32, 0.1, -0.4];
        close(world_at.apply(point), tilted().apply(local.apply(point)));
        let shifted = Placement {
            position: [0.7, 0.9, 1.1],
            ..world_at
        };
        let saved = to_local(&arena, world, prop, shifted, Some(&preview)).unwrap();
        assert_eq!(saved.turn, local.turn);
        assert_eq!(saved.scale, local.scale);
        close(tilted().apply(saved.position), shifted.position);
        let spun = Placement {
            turn: [14., pitch, 35.],
            ..world_at
        };
        let saved = to_local(&arena, world, prop, spun, Some(&preview)).unwrap();
        close(tilted().apply(saved.apply(point)), spun.apply(point));
    }
    let extremes = Placement {
        turn: [-217., 90., 32.],
        ..tilted()
    };
    for pitch in [-90., 90., 270., -270.] {
        let test = Placement {
            turn: [12., pitch, 61.],
            ..extremes
        };
        same(test, Transform::of(test).placement([107., 13., -246.]));
    }
}

#[test]
fn animated_hidden_parent_and_keyed_child_keep_their_spaces() {
    let (mut arena, picture, world, [root, prop, _]) = scene();
    setup::create_timeline(&arena, picture, 12, 24, &setup::Settings::named("Stage"))
        .apply(&mut arena)
        .unwrap();
    let time = Time::from_frames(8, Rate::new(12, 1));
    motion::key_placement(&arena, root, time, &tilted(), motion::Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    let view = |arena: &Arena, frame| anim::frame_view(arena, picture, frame, None, None).unwrap();
    let middle = view(&arena, 4);
    let attach = bind(&arena, world, prop, origin(root), Some(&middle)).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, attach).unwrap();
    same(
        resolved(&arena, world, prop, Some(&middle)).unwrap(),
        Placement::default(),
    );
    let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
    let row = setup::track_of_layer(&sequence, root).unwrap();
    sequence.tracks[row].clips_mut().clear();
    anim::set(picture, sequence, "Hide the controller")
        .apply(&mut arena)
        .unwrap();
    let last = view(&arena, 8);
    assert!(last.hidden.contains(&root));
    assert_eq!(last.world_placement(root), Some(tilted()));
    let end = resolved(&arena, world, prop, Some(&last)).unwrap();
    close(
        end.position,
        tilted().apply(Placement::of(arena.get_by_id(prop).unwrap()).position),
    );
    let mut clear = release(&arena, world, prop, Some(&last)).unwrap();
    clear.apply(&mut arena).unwrap();
    same(Placement::of(arena.get_by_id(prop).unwrap()), end);
    clear.revert(&mut arena).unwrap();
    motion::key_placement(&arena, prop, time, &tilted(), motion::Ease::Hold)
        .apply(&mut arena)
        .unwrap();
    let keyed = view(&arena, 8);
    close(
        resolved(&arena, world, prop, Some(&keyed))
            .unwrap()
            .position,
        tilted().apply(tilted().position),
    );
    assert!(release(&arena, world, prop, Some(&keyed)).is_err());
    motion::enable_keyframes(prop, false)
        .apply(&mut arena)
        .unwrap();
    assert!(bind(&arena, world, prop, origin(root), None).is_err());
    assert!(release(&arena, world, prop, None).is_err());
}

#[test]
fn guard_locks_camera_membership_cycles_and_unrepresentable_scales() {
    let (mut arena, picture, world, [root, child, extra]) = scene();
    let (mut make, other) = world::create(&arena, picture, None).unwrap();
    make.apply(&mut arena).unwrap();
    let (mut make, foreign) = world::add_plane(&arena, picture, other).unwrap();
    make.apply(&mut arena).unwrap();
    for invalid in [world, child, foreign, other] {
        assert!(bind(&arena, world, child, origin(invalid), None).is_err());
    }
    let bad_joint = Parent {
        member: root,
        joint: Some(0),
    };
    assert!(snap(&arena, world, child, bad_joint, None).is_err());
    for id in [world, root, child] {
        let mut lock = SetProperty::new(id, picture::LOCKED, true);
        lock.apply(&mut arena).unwrap();
        assert!(bind(&arena, world, child, origin(root), None).is_err());
        lock.revert(&mut arena).unwrap();
    }
    set(
        &mut arena,
        world,
        root,
        Placement {
            scale: 20.,
            ..Default::default()
        },
    );
    set(
        &mut arena,
        world,
        child,
        Placement {
            scale: 0.05,
            ..Default::default()
        },
    );
    assert!(bind(&arena, world, child, origin(root), None).is_err());
    set(&mut arena, world, child, Placement::default());
    bind(&arena, world, child, origin(root), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    bind(&arena, world, extra, origin(child), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(bind(&arena, world, root, origin(extra), None).is_err());
    assert!(world::detach(&arena, world, root).is_err());
    assert!(world::detach(&arena, world, extra).is_err());
    set(
        &mut arena,
        world,
        child,
        Placement {
            scale: 3.,
            ..Default::default()
        },
    );
    assert_eq!(resolved(&arena, world, child, None).unwrap().scale, 60.);
    assert!(release(&arena, world, child, None).is_err());
    // Simulate damaged input. No infinite traversal, partial composition
    // or silent choice of one edge from a member with two parents.
    arena.relate(Relation::new(root, LINK, extra)).unwrap();
    assert!(!parent_valid(&arena, extra));
    assert_eq!(resolved(&arena, world, root, None).unwrap().scale, 20.);
    assert!(socket(&arena, world, origin(child), None).is_none());
    release(&arena, world, root, None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(parent_valid(&arena, extra));
    arena.relate(Relation::new(extra, LINK, root)).unwrap();
    assert!(!parent_valid(&arena, extra));
    release(&arena, world, extra, None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(arena.relations().targets(extra, LINK).is_empty());
}

#[test]
fn a_snapped_prop_follows_the_placed_wrist_and_can_leave_a_replaced_rig() {
    let (mut arena, picture, world, [prop, hat, _]) = scene();
    let model = figure::new_model("Actor");
    let model_id = model.id();
    let (mut insert, layer) = three::new_layer(&arena, picture, None, "Actor", model).unwrap();
    insert.apply(&mut arena).unwrap();
    world::attach(&arena, picture, world, layer)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let intrinsic = Placement {
        position: [-0.15, 0.42, -0.6],
        turn: [42., 65., -37.],
        scale: 0.75,
    };
    for mut edit in intrinsic.edits(model_id) {
        edit.apply(&mut arena).unwrap();
    }
    set(&mut arena, world, layer, tilted());
    let wrist = Parent {
        member: layer,
        joint: Some(7),
    };
    let skull = Parent {
        member: layer,
        joint: Some(4),
    };
    snap(&arena, world, prop, wrist, None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    snap(&arena, world, hat, skull, None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut arena = reopened(&arena);
    assert_eq!(parent(&arena, prop), Some(wrist));
    assert!(parent_valid(&arena, prop));
    let pivot = socket(&arena, world, wrist, None).unwrap();
    same(
        resolved(&arena, world, prop, None).unwrap(),
        Placement {
            position: pivot.position,
            ..Default::default()
        },
    );
    let offset = Placement {
        position: [0.07, 0.03, 0.12],
        ..Default::default()
    };
    set(&mut arena, world, prop, offset);
    let body = figure::Body::of(arena.get_by_id(model_id).unwrap());
    let mut pose = figure::Pose::of(arena.get_by_id(model_id).unwrap());
    pose.0[6] = [-95., 13., 0.];
    pose.0[7] = [32., -18., 11.];
    pose.0[4] = [14., 17., -12.];
    SetProperty::new(model_id, figure::POSE, pose.to_text())
        .apply(&mut arena)
        .unwrap();
    let frames = figure::solve(&pose, &body);
    let (point, axes) = frames[7];
    let expected =
        [0, 1, 2].map(|i| point[i] + three::dot(axes[i], offset.position) * intrinsic.scale);
    let moved = resolved(&arena, world, prop, None).unwrap();
    close(moved.position, tilted().apply(expected));
    assert!((moved.scale - tilted().scale * intrinsic.scale).abs() < 1e-5);
    close(
        resolved(&arena, world, hat, None).unwrap().position,
        tilted().apply(frames[4].0),
    );
    // Index seven is also in a head rig. It must not silently become a new socket.
    SetProperty::new(model_id, figure::KIND, figure::Kind::Head.key())
        .apply(&mut arena)
        .unwrap();
    assert!(!parent_valid(&arena, prop));
    assert_eq!(resolved(&arena, world, prop, None), Some(offset));
    release(&arena, world, prop, None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(parent(&arena, prop), None);
    assert_eq!(Placement::of(arena.get_by_id(prop).unwrap()), offset);
}

#[test]
fn cel_conversion_redirects_both_ends_of_links_and_undo_restores_them() {
    let (mut arena, picture, world, [root, middle, prop]) = scene();
    bind(&arena, world, middle, origin(root), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    bind(&arena, world, prop, origin(middle), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    set(&mut arena, world, root, tilted());
    let (mut convert, folder, _) = world::cels::convert(&arena, picture, world, middle).unwrap();
    convert.apply(&mut arena).unwrap();
    assert_eq!(parent(&arena, prop), Some(origin(folder)));
    assert_eq!(children(&arena, root), [folder]);
    assert_eq!(parent(&arena, middle), Some(origin(root)));
    same(resolved(&arena, world, prop, None).unwrap(), tilted());
    convert.revert(&mut arena).unwrap();
    assert_eq!(parent(&arena, prop), Some(origin(middle)));
    assert_eq!(children(&arena, root), [middle]);
    same(resolved(&arena, world, prop, None).unwrap(), tilted());
}

#[test]
fn relation_only_edits_refresh_retained_pixels_picking_and_projected_ink() {
    let (mut arena, picture, world, [root, prop, _]) = scene();
    set(
        &mut arena,
        world,
        root,
        Placement {
            position: [0.75, 0., 0.],
            ..Default::default()
        },
    );
    let red = [231, 31, 42, 255];
    doc::raster_mut(&mut arena, prop)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0[32 * 96 + 48] = red;
    let mut screen = composite::Compositor::new(picture);
    let pixel = |screen: &composite::Compositor, x: usize| {
        screen.display().0.as_chunks::<4>().0[32 * 96 + x]
    };
    assert!(screen.sync(&arena));
    assert_eq!(pixel(&screen, 48), red);
    let mut link = Relate::new(Relation::new(prop, LINK, root));
    link.apply(&mut arena).unwrap();
    assert!(screen.sync(&arena));
    assert_eq!(pixel(&screen, 64), red);
    assert_ne!(pixel(&screen, 48), red);
    let view = world::home();
    let point = [64.5, 32.5];
    let pick = world::render::pick(&arena, picture, world, &view, point, None, true).unwrap();
    assert_eq!(pick.id, prop);
    assert!(!pick.blank);
    let plane = world::render::drawing(&arena, world, prop, &view, None).unwrap();
    let p = plane.to_plane(point).unwrap();
    assert!((p[0] - 48.5).abs() < 0.001 && (p[1] - 32.5).abs() < 0.001);
    let q = plane.to_canvas(p).unwrap();
    assert!((q[0] - point[0]).abs() < 0.001 && (q[1] - point[1]).abs() < 0.001);
    link.revert(&mut arena).unwrap();
    assert!(screen.sync(&arena));
    assert_eq!(pixel(&screen, 48), red);
}
