use super::super::{
    apply, result_for,
    tests::{pin, scene},
};
use super::*;
use crate::anim::{
    color_pins::{Mark, settings::PROPERTY},
    setup,
};
use std::ops::RangeInclusive;
use sue_core::{
    Color, Entity, Relation, SueFile, UndoStack,
    txn::{Relate, Rename, SpawnEntity},
};

struct Shot {
    arena: Arena,
    page: EntityId,
    folder: EntityId,
    a: EntityId,
    b: EntityId,
    swatch: EntityId,
}

impl Shot {
    fn new() -> Self {
        let (mut arena, page, folder, [a, b]) = scene();
        let (mut add, colors) =
            swatches::add(&arena, &[("Sky".into(), Color::srgb8(0, 0, 255))]).unwrap();
        add.apply(&mut arena).unwrap();
        let swatch = colors[0];
        let mut pins = Pins::default();
        let anchor = Mark {
            ink: a,
            at: [2., 2.],
        };
        let id = pins
            .add(anchor, pin(a, 1).color, Some(swatch), false)
            .unwrap();
        assert_eq!(id, 1);
        let other = pins
            .add(
                Mark {
                    ink: a,
                    at: [2., 7.],
                },
                pin(a, 2).color,
                None,
                false,
            )
            .unwrap();
        doc::set(folder, PROPERTY, pins.encode())
            .apply(&mut arena)
            .unwrap();
        let [first, second] = [a, b].map(|ink| {
            let mut fill = pin(ink, id);
            fill.swatch = Some(swatch);
            fill
        });
        let mut eye = pin(a, other);
        eye.spans = vec![[7, 2, 4]];
        apply(&arena, page, &[first, second, eye])
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        Self {
            arena,
            page,
            folder,
            a,
            b,
            swatch,
        }
    }

    fn review(&self, frames: RangeInclusive<u32>) -> Result<Review, String> {
        Review::new(
            &self.arena,
            self.page,
            self.folder,
            frames,
            true,
            Pins::read(&self.arena, self.folder).unwrap(),
        )
    }

    fn all(&self) -> Result<(Edit, usize), String> {
        self.review(0..=7)?.clear_generated_fills(&self.arena, 1)
    }

    fn reject(&mut self, mut edit: impl ReversibleTransaction<Arena>) {
        edit.apply(&mut self.arena).unwrap();
        let revision = self.arena.revision();
        assert!(self.all().is_err(), "accepted {}", edit.label());
        assert_eq!(revision, self.arena.revision());
        edit.revert(&mut self.arena).unwrap();
        assert_eq!(self.all().unwrap().1, 2);
    }
}

#[test]
fn a_held_drawing_clears_once_after_reload_and_undo_restores_the_exact_layer_and_mask() {
    let mut s = Shot::new();
    let (mut add, ink_mask) = doc::new_mask(&s.arena, s.a, |_, _| 1.).unwrap();
    add.apply(&mut s.arena).unwrap();
    let mut file = SueFile::new();
    file.set_arena(&s.arena);
    s.arena = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let green = Color::srgb8(0, 255, 0);
    swatches::recolor(&s.arena, s.swatch, green)
        .unwrap()
        .apply(&mut s.arena)
        .unwrap();

    let layer = result_for(&s.arena, s.b, 1).unwrap();
    let mask = doc::mask_of(&s.arena, layer).unwrap();
    let cel = doc::folder_of(&s.arena, s.b).unwrap();
    let kept = result_for(&s.arena, s.a, 1).unwrap();
    let eye = result_for(&s.arena, s.a, 2).unwrap();
    let eye_mask = doc::mask_of(&s.arena, eye).unwrap();
    let before = picture::layers(&s.arena, s.page);
    let timing = anim::timeline(&s.arena, s.page).unwrap().clone();
    let pins = Pins::read(&s.arena, s.folder).unwrap();
    let handles = [layer, mask].map(|id| s.arena.handle_of(id).unwrap());
    let review = s.review(4..=4).unwrap();
    assert!(!review.ready());
    let (clear, count) = review.clear_generated_fills(&s.arena, 1).unwrap();
    assert_eq!(count, 1);
    let mut history = UndoStack::new();
    history.apply(&mut s.arena, clear).unwrap();
    assert_eq!(doc::members(&s.arena, s.page, cel), [s.b]);
    assert_eq!(doc::folder_of(&s.arena, cel), Some(s.folder));
    assert!(s.arena.get_by_id(layer).is_err() && s.arena.get_by_id(mask).is_err());
    assert_eq!(result_for(&s.arena, s.a, 1), Some(kept));
    assert_eq!(result_for(&s.arena, s.a, 2), Some(eye));
    assert_eq!(doc::mask_of(&s.arena, eye), Some(eye_mask));
    assert_eq!(doc::mask_of(&s.arena, s.a), Some(ink_mask));
    assert_eq!(anim::timeline(&s.arena, s.page), Some(&timing));
    assert_eq!(Pins::read(&s.arena, s.folder), Some(pins));
    assert_eq!(swatches::color(&s.arena, s.swatch), Some(green));
    assert!(
        s.review(3..=4)
            .unwrap()
            .clear_generated_fills(&s.arena, 1)
            .is_err()
    );
    assert!(history.undo(&mut s.arena).unwrap());
    assert_eq!(picture::layers(&s.arena, s.page), before);
    assert_eq!(
        [layer, mask].map(|id| s.arena.handle_of(id).unwrap()),
        handles
    );
    assert_eq!(doc::mask_of(&s.arena, layer), Some(mask));
    assert!(history.redo(&mut s.arena).unwrap());
    assert_eq!(result_for(&s.arena, s.b, 1), None);
}

#[test]
fn a_reused_cel_counts_once_and_an_old_confirmation_never_removes_a_new_edit() {
    let mut s = Shot::new();
    let review = s.review(0..=7).unwrap();
    assert!(review.clear_generated_fills(&s.arena, 99).is_err());
    let (mut clear, count) = s.all().unwrap();
    assert_eq!(count, 2);
    let id = result_for(&s.arena, s.a, 1).unwrap();
    let mut rename = Rename::new(id, "My shadow");
    rename.apply(&mut s.arena).unwrap();
    assert!(review.clear_generated_fills(&s.arena, 1).is_err());
    assert!(clear.apply(&mut s.arena).is_err());
    rename.revert(&mut s.arena).unwrap();
    // Restoring the same names does not make a stale confirmation current.
    assert!(clear.apply(&mut s.arena).is_err());
    let (mut fresh, _) = s.all().unwrap();
    fresh.apply(&mut s.arena).unwrap();
    fresh.revert(&mut s.arena).unwrap();
    rename.apply(&mut s.arena).unwrap();
    assert!(fresh.apply(&mut s.arena).is_err());
    assert_eq!(result_for(&s.arena, s.a, 1), Some(id));
}

#[test]
fn a_single_retouch_custom_style_or_locked_parent_protects_the_whole_range() {
    let mut s = Shot::new();
    let layer = result_for(&s.arena, s.b, 1).unwrap();
    let mask = doc::mask_of(&s.arena, layer).unwrap();
    let parent = doc::folder_of(&s.arena, s.b).unwrap();
    for id in [s.page, s.folder, parent, s.b, layer, mask] {
        s.reject(doc::set(id, picture::LOCKED, true));
    }
    for edit in [
        doc::set(layer, picture::OPACITY, 0.5_f64),
        doc::set(layer, picture::BLEND, "multiply"),
        doc::set(layer, TAG, Value::List(vec![Value::Int(99)])),
        doc::set(layer, picture::ALPHA_LOCKED, true),
        doc::set(layer, doc::MASK_LINKED, false),
        doc::set(layer, doc::MASK_ON, false),
        doc::set(layer, doc::FILL_COLOR, Color::srgb8(1, 2, 3)),
        doc::set(layer, swatches::LINK, s.a),
        doc::set(mask, picture::X, 6_i64),
        doc::set(mask, picture::ALPHA_LOCKED, true),
        doc::set(mask, "custom.effect", true),
    ] {
        s.reject(edit);
    }
    s.reject(Rename::new(layer, "Personal shadows"));
    let retouch = doc::rewrite(&s.arena, mask, "Retouch", |pixels, _, _| pixels[3] = 128)
        .unwrap()
        .unwrap();
    s.reject(retouch);
}

#[test]
fn copied_tags_other_parents_shared_masks_and_custom_references_are_never_swept_up() {
    let mut s = Shot::new();
    let layer = result_for(&s.arena, s.b, 1).unwrap();
    let mask = doc::mask_of(&s.arena, layer).unwrap();
    let parent = doc::folder_of(&s.arena, s.a).unwrap();
    let copy = Entity::empty("Copy", doc::FILL_LAYER).with_property(
        TAG,
        s.arena
            .get_by_id(layer)
            .unwrap()
            .property(TAG)
            .unwrap()
            .clone(),
    );
    let id = copy.id();
    s.reject(SpawnEntity::new(copy).with_relation(Relation::new(s.page, CHILD, id)));
    let moved = doc::set_folder(&s.arena, layer, Some(parent)).unwrap();
    s.reject(moved);
    s.reject(Relate::new(Relation::new(s.a, doc::MASK, mask)));
    s.reject(Relate::new(Relation::new(s.a, sue_core::REF, layer)));
    s.reject(doc::set(
        s.a,
        "artist.anchor",
        Value::List(vec![Value::Entity(mask)]),
    ));
    let mut sequence = anim::timeline(&s.arena, s.page).unwrap().clone();
    let candidate = anim::assign(&sequence, 0, 7, Some(layer), s.page, 8);
    s.reject(anim::set(s.page, candidate, "Shared drawing"));
    sequence.tracks[0].properties.set("artist.layer", layer);
    s.reject(anim::set(s.page, sequence, "Linked layer"));
}

#[test]
fn an_inactive_locked_timeline_or_missing_saved_pin_prevents_deletion() {
    let mut s = Shot::new();
    let active = anim::timeline(&s.arena, s.page).unwrap().clone();
    setup::create_timeline(&s.arena, s.page, 12, 8, &setup::Settings::named("Aside"))
        .apply(&mut s.arena)
        .unwrap();
    anim::set(s.page, active, "Timing")
        .apply(&mut s.arena)
        .unwrap();
    let other = setup::timelines(&s.arena, s.page)
        .into_iter()
        .find_map(|e| e.aside)
        .unwrap();
    let mut locked = anim::timeline(&s.arena, other).unwrap().clone();
    locked.tracks[0].locked = true;
    s.reject(anim::set(other, locked, "Protected track"));
    let pins = Pins::read(&s.arena, s.folder).unwrap();
    doc::set(s.folder, PROPERTY, Pins::default().encode())
        .apply(&mut s.arena)
        .unwrap();
    let draft = Review::new(&s.arena, s.page, s.folder, 0..=7, false, pins).unwrap();
    assert!(draft.clear_generated_fills(&s.arena, 1).is_err());
}
