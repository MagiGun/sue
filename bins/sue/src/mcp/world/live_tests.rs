//! The world tool can address the root by an editable child. A cel
//! remains a different kind of source and must never be redirected.

use super::tests::{call, scene};
use super::*;
use sue_core::{ReversibleTransaction, UndoStack, txn::SetProperty};

#[test]
fn folder_child_targets_the_root_and_detach_undo_restores_both() {
    let mut arena = Arena::new();
    let page = scene(&mut arena);
    let camera = id(&call(&mut arena, page, json!({"action":"list"})), "camera").unwrap();
    let (mut spawn, child) = doc::add_vector_layer(&arena, page, None, "Ink".into()).unwrap();
    spawn.apply(&mut arena).unwrap();
    let (mut group, root) = doc::new_folder(&arena, page, Some(child), true);
    group.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, page, 12, 12, &setup::Settings::named("Intro"))
        .apply(&mut arena)
        .unwrap();
    let root_id = root.to_string();
    let ink = child.to_string();
    call(
        &mut arena,
        page,
        json!({"action":"attach","member":root_id}),
    );
    assert_eq!(world::owner(&arena, child), Some(camera));
    let initial = call(&mut arena, page, json!({"action":"list"}));
    assert_eq!(initial["members"].as_array().unwrap().len(), 1);
    assert_eq!(initial["members"][0]["source_kind"], "folder");
    assert_eq!(initial["members"][0]["live_source"], true);
    assert_eq!(initial["members"][0]["kind"], "plane");

    let changed = call(
        &mut arena,
        page,
        json!({"action":"place","member":ink,"x":2,"yaw":12}),
    );
    assert_eq!(changed["requested_layer"], ink);
    assert_eq!(changed["member"], root_id);
    call(
        &mut arena,
        page,
        json!({"action":"facing","member":ink,"facing":"camera"}),
    );
    assert_eq!(world::plane_facing(&arena, root), Some(true));
    assert_eq!(world::plane_facing(&arena, child), None);
    for (frame, x) in [(0, 2), (10, 4)] {
        call(
            &mut arena,
            page,
            json!({"action":"key_placement","member":ink,
            "frame":frame,"x":x,"ease":"linear"}),
        );
    }
    let at = call(&mut arena, page, json!({"action":"list","frame":5}));
    assert_eq!(at["members"][0]["placement"]["x"], 3.0);
    assert!(motion::placement_keyed(&arena, root));
    assert!(!motion::placement_keyed(&arena, child));

    let animation = arena
        .get_by_id(root)
        .unwrap()
        .ext::<sue_model::Animation>()
        .unwrap()
        .clone();
    let detach = json!({"action":"detach","member":ink});
    let (edit, reply) = plan(&arena, page, &detach).unwrap();
    assert_eq!(reply["member"], root_id);
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit.unwrap()).unwrap();
    assert_eq!(world::owner(&arena, child), None);
    assert_eq!(doc::folder_of(&arena, child), Some(root));
    assert!(sue_paint::vector::is_vector(&arena, child));
    assert!(!motion::placement_keyed(&arena, root));
    assert_eq!(
        arena.get_by_id(root).unwrap().ext::<sue_model::Animation>(),
        Some(&animation)
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(
        call(&mut arena, page, json!({"action":"list","frame":5})),
        at
    );
    history.redo(&mut arena).unwrap();
    assert_eq!(world::owner(&arena, root), None);
}

#[test]
fn redirects_check_source_and_camera_and_never_convert_a_live_stack() {
    let mut arena = Arena::new();
    let page = scene(&mut arena);
    let (mut spawn, child) = doc::add_vector_layer(&arena, page, None, "Native".into()).unwrap();
    spawn.apply(&mut arena).unwrap();
    let (mut group, root) = doc::new_folder(&arena, page, Some(child), true);
    group.apply(&mut arena).unwrap();
    let attached = call(
        &mut arena,
        page,
        json!({"action":"attach","member":root.to_string()}),
    );
    let camera = id(&attached, "camera").unwrap();
    let ink = child.to_string();
    let change = json!({"action":"place","member":ink,"x":2});
    for layer in [camera, root, child, page] {
        let mut lock = SetProperty::new(layer, picture::LOCKED, true);
        lock.apply(&mut arena).unwrap();
        assert!(plan(&arena, page, &change).is_err());
        assert!(plan(&arena, page, &json!({"action":"detach","member":ink})).is_err());
        lock.revert(&mut arena).unwrap();
    }
    for args in [
        json!({"action":"animate_plane","member":root.to_string()}),
        json!({"action":"animate_plane","member":ink}),
        json!({"action":"duplicate_cel","member":root.to_string(),"frame":0}),
        json!({"action":"attach","member":ink}),
        json!({"action":"detach","member":ink,"frame":0}),
    ] {
        assert!(plan(&arena, page, &args).is_err(), "{args}");
    }
    let other = call(&mut arena, page, json!({"action":"new_camera"}));
    let before = arena.revision();
    assert!(
        plan(
            &arena,
            page,
            &json!({"action":"detach","member":ink,"camera":other["camera"]})
        )
        .is_err()
    );
    assert_eq!(arena.revision(), before);
    assert!(anim::timeline(&arena, page).is_none());
    assert_eq!(world::owner(&arena, child), Some(camera));
}

#[test]
fn an_existing_actor_attaches_by_folder_and_never_redirects_a_cel_command() {
    let mut arena = Arena::new();
    let page = scene(&mut arena);
    let camera = id(&call(&mut arena, page, json!({"action":"list"})), "camera").unwrap();
    anim::new_timeline(&arena, page, 12, 120)
        .apply(&mut arena)
        .unwrap();
    let mut sequence = anim::timeline(&arena, page).unwrap().clone();
    let folder = anim::track_folder(&sequence.tracks[0]).unwrap();
    let [first, last] = [(0, [255, 0, 0, 255]), (60, [0, 0, 255, 255])].map(|(frame, color)| {
        let (mut add, id) =
            doc::add_raster_layer(&arena, page, Some(folder), frame.to_string(), Some(color))
                .unwrap();
        add.apply(&mut arena).unwrap();
        sequence = anim::assign(&sequence, 0, frame, Some(id), page, 120);
        id
    });
    let sequence = anim::assign(&sequence, 0, 91, None, page, 120);
    anim::set(page, sequence.clone(), "Keys")
        .apply(&mut arena)
        .unwrap();
    let member = folder.to_string();
    for cel in [first, last] {
        assert!(
            plan(
                &arena,
                page,
                &json!({"action":"attach","member":cel.to_string()})
            )
            .is_err()
        );
    }
    let mut history = UndoStack::new();
    let (edit, reply) = plan(&arena, page, &json!({"action":"attach","member":member})).unwrap();
    assert_eq!(reply["member"], member);
    history.apply(&mut arena, edit.unwrap()).unwrap();
    assert_eq!(world::members(&arena, page, camera), [folder]);
    assert_eq!(anim::timeline(&arena, page), Some(&sequence));
    for (frame, cel) in [
        (12, Some(first)),
        (60, Some(last)),
        (91, None),
        (12, Some(first)),
    ] {
        let listed = call(&mut arena, page, json!({"action":"list","frame":frame}));
        let shot = &listed["members"][0];
        assert_eq!(shot["source_kind"], "animation");
        assert_eq!(shot["kind"], "animated_plane");
        assert_eq!(shot["live_source"], false);
        assert_eq!(shot["held_cel"], json!(cel.map(|id| id.to_string())));
    }
    let revision = arena.revision();
    for edit in [
        json!({"action":"detach","member":first.to_string()}),
        json!({"action":"place","member":last.to_string(),"x":2}),
        json!({"action":"key_placement","member":first.to_string(),"frame":12,"x":1}),
        json!({"action":"facing","member":last.to_string(),"facing":"camera"}),
        json!({"action":"animate_plane","member":member}),
    ] {
        assert!(plan(&arena, page, &edit).is_err());
    }
    assert_eq!(arena.revision(), revision);
    let (edit, _) = plan(&arena, page, &json!({"action":"detach","member":member})).unwrap();
    history.apply(&mut arena, edit.unwrap()).unwrap();
    assert_eq!(world::owner(&arena, first), None);
    assert_eq!(anim::timeline(&arena, page), Some(&sequence));
    history.undo(&mut arena).unwrap();
    assert_eq!(world::owner(&arena, last), Some(camera));
    history.undo(&mut arena).unwrap();
    assert_eq!(world::owner(&arena, last), None);
    assert_eq!(anim::timeline(&arena, page), Some(&sequence));
}
