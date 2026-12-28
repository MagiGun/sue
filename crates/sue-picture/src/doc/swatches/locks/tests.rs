use super::FillLocks;
use crate::{
    anim::{self, setup},
    doc::{
        self,
        swatches::{
            self,
            animation::{self as keys, ColorKey, Transition},
        },
    },
};
use sue_core::{Arena, CHILD, Color, EntityId, ReversibleTransaction, Time, UndoStack};
use sue_model::picture;

fn new_page(arena: &mut Arena) -> EntityId {
    let (mut edit, id) = doc::create(&doc::NewPicture {
        width: 2,
        height: 2,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    edit.apply(arena).unwrap();
    id
}

fn palette(arena: &mut Arena) -> [EntityId; 2] {
    let (mut edit, ids) = swatches::add(
        arena,
        &[
            ("Coat".into(), Color::srgb8(30, 60, 90)),
            ("Collar".into(), Color::srgb8(200, 210, 220)),
        ],
    )
    .unwrap();
    edit.apply(arena).unwrap();
    ids.try_into().unwrap()
}

fn fill(arena: &mut Arena, picture: EntityId, swatch: EntityId) -> EntityId {
    let (mut edit, layer) = swatches::new_fill(arena, picture, None, swatch).unwrap();
    edit.apply(arena).unwrap();
    layer
}

#[test]
fn swatch_locked_hidden_fill_blocks_a_whole_look_and_both_history_directions() {
    let mut arena = Arena::new();
    let [one, two] = palette(&mut arena);
    let front = new_page(&mut arena);
    let back = new_page(&mut arena);
    fill(&mut arena, front, one);
    let other = fill(&mut arena, back, two);
    let (mut add, parent) = doc::new_folder(&arena, back, None, false);
    add.apply(&mut arena).unwrap();
    doc::set_folder(&arena, other, Some(parent))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    doc::set(other, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    keys::save_look(&arena, &[one, two], "Dusk", Time::ZERO)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let make = |arena: &Arena| {
        keys::apply_look(arena, "Dusk", Time::ZERO, Transition::Linear, false).unwrap()
    };
    // The lock comes after the edit was prepared. A failed apply must not
    // even touch the first, unlocked swatch before finding the second.
    let ready = make(&arena);
    let mut lock = doc::set(parent, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    let before = arena.revision();
    let mut history = UndoStack::new();
    assert!(history.apply(&mut arena, ready).is_err());
    assert_eq!(arena.revision(), before);
    assert_eq!(keys::times(&arena, one).len(), 0);
    assert_eq!(keys::times(&arena, two).len(), 0);
    assert!(
        swatches::recolor(&arena, two, Color::srgb8(3, 4, 5))
            .unwrap()
            .apply(&mut arena)
            .is_err()
    );
    swatches::rename(&arena, two, "Scarf")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    lock.revert(&mut arena).unwrap();
    let apply = make(&arena);
    let saved = history.apply(&mut arena, apply).unwrap();
    lock.apply(&mut arena).unwrap();
    assert!(history.undo(&mut arena).is_err());
    assert_eq!(history.cursor(), saved);
    assert_eq!(keys::times(&arena, one).len(), 1);
    assert_eq!(keys::times(&arena, two).len(), 1);
    lock.revert(&mut arena).unwrap();
    assert!(history.undo(&mut arena).unwrap());
    let undone = history.cursor();
    lock.apply(&mut arena).unwrap();
    assert!(history.redo(&mut arena).is_err());
    assert_eq!(history.cursor(), undone);
    assert_eq!(keys::times(&arena, one).len(), 0);
    lock.revert(&mut arena).unwrap();
    assert!(history.redo(&mut arena).unwrap());
}

#[test]
fn swatch_locks_follow_parked_cel_rows_and_never_a_blank_placeholder() {
    let mut arena = Arena::new();
    let [one, two] = palette(&mut arena);
    let page = new_page(&mut arena);
    let coat = fill(&mut arena, page, one);
    let collar = fill(&mut arena, page, two);
    let key = ColorKey {
        color: Color::srgb8(12, 34, 56),
        transition: Transition::Hold,
    };
    keys::put(&arena, one, Time::ZERO, key)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let (mut add, wrapper) = doc::new_folder(&arena, page, None, false);
    add.apply(&mut arena).unwrap();
    doc::set_folder(&arena, coat, Some(wrapper))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    // A legacy row can expose a drawing by ID without a linked folder.
    let seq = setup::new_sequence(&arena, page, 12, 12);
    let row = seq.tracks.len();
    let seq = anim::with_folder(&seq, "Legacy");
    let seq = anim::assign(&seq, row, 0, Some(wrapper), page, 12);
    let mut seq = anim::assign(&seq, row, 7, None, collar, 12);
    seq.tracks[row].locked = true;
    anim::set(page, seq, "Locked row")
        .apply(&mut arena)
        .unwrap();
    setup::create_timeline(&arena, page, 12, 12, &setup::Settings::named("New"))
        .apply(&mut arena)
        .unwrap();
    let mut locks = FillLocks::new(&arena);
    assert!(locks.locked(coat));
    assert!(!locks.locked(collar));
    let at = sue_core::Time::from_frames(2, sue_core::Rate::FPS_24);
    for mut change in [
        keys::remove(&arena, one, Time::ZERO).unwrap(),
        keys::retime(&arena, one, Time::ZERO, at, false).unwrap(),
        keys::retime(&arena, one, Time::ZERO, at, true).unwrap(),
        keys::put(&arena, one, at, key).unwrap(),
    ] {
        assert!(change.apply(&mut arena).is_err());
    }
    keys::put(&arena, two, Time::ZERO, key)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(keys::exact(&arena, one, Time::ZERO), Some(key));
    assert!(keys::exact(&arena, one, at).is_none());
}

#[test]
fn swatch_palette_and_entry_locks_protect_metadata_add_and_remove() {
    let mut arena = Arena::new();
    let [one, two] = palette(&mut arena);
    let parent = arena.relations().parent(two, CHILD).unwrap();
    keys::save_look(&arena, &[one, two], "Day", Time::ZERO)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    for target in [two, parent] {
        let mut lock = doc::set(target, picture::LOCKED, true);
        lock.apply(&mut arena).unwrap();
        let before = arena.revision();
        for mut change in [
            swatches::remove(&arena, two).unwrap(),
            swatches::rename(&arena, two, "Scarf").unwrap(),
            keys::save_look(&arena, &[one, two], "Night", Time::ZERO).unwrap(),
            keys::forget_look(&arena, "Day").unwrap(),
        ] {
            assert!(change.apply(&mut arena).is_err());
        }
        if target == parent {
            let (mut extra, _) =
                swatches::add(&arena, &[("Shoes".into(), Color::srgb8(1, 2, 3))]).unwrap();
            assert!(extra.apply(&mut arena).is_err());
        }
        assert_eq!(arena.revision(), before);
        lock.revert(&mut arena).unwrap();
    }
}

#[test]
fn swatch_imported_partial_or_mixed_keys_block_a_whole_look_and_base_reset() {
    use sue_core::{Rate, txn::SetExtension};
    use sue_model::{Animation, Interpolation, Key};

    let mut arena = Arena::new();
    let [first, second] = palette(&mut arena);
    keys::save_look(&arena, &[first, second], "Day", Time::ZERO)
        .unwrap()
        .apply(&mut arena)
        .unwrap();

    let at = Time::from_frames(3, Rate::FPS_24);
    let key = ColorKey {
        color: Color::srgb8(40, 80, 120),
        transition: Transition::Hold,
    };
    let mut imported = Animation::new();
    imported.channel_mut("swatch.color.alpha").insert(Key {
        time: at,
        value: 0.35,
        interpolation: Interpolation::Constant,
    });
    for mixed in [false, true] {
        if mixed {
            for name in [
                "swatch.color.red",
                "swatch.color.green",
                "swatch.color.blue",
            ] {
                imported.channel_mut(name).insert(Key {
                    time: at,
                    value: 0.75,
                    interpolation: Interpolation::Linear,
                });
            }
        }
        SetExtension::set(second, imported.clone())
            .apply(&mut arena)
            .unwrap();
        let before = arena.revision();
        assert_eq!(keys::times(&arena, second).collect::<Vec<_>>(), [at]);
        assert!(keys::unsupported(&arena, second, at));
        assert!(keys::put(&arena, second, at, key).is_none());
        for base in [false, true] {
            assert!(keys::apply_look(&arena, "Day", at, Transition::Hold, base).is_none());
        }
        assert_eq!(arena.revision(), before);
        assert!(!keys::occupied(&arena, first, at));
        assert_eq!(
            arena.get_by_id(second).unwrap().ext::<Animation>(),
            Some(&imported)
        );
        // Protect only the affected instant. A different frame is safe.
        keys::put(&arena, second, Time::ZERO, key)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert!(keys::unsupported(&arena, second, at));
        assert_eq!(
            keys::times(&arena, second).rev().collect::<Vec<_>>(),
            [at, Time::ZERO]
        );
        assert!(keys::retime(&arena, second, Time::ZERO, at, true).is_none());
    }
}
