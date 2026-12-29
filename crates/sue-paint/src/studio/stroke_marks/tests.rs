use super::*;
use crate::{composite::FrameView, doc, studio::Doc};
use std::path::Path;
use sue_core::{NodeId, UndoStack, txn::Rename};

struct Sheet {
    arena: Arena,
    paint: SuePaint,
    history: UndoStack<Arena>,
    picture: EntityId,
    layer: EntityId,
}

fn make(arena: &mut Arena) -> EntityId {
    let (mut step, picture) = doc::create(&doc::NewPicture {
        width: 8,
        height: 8,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    step.apply(arena).unwrap();
    picture
}

impl Sheet {
    fn new() -> Self {
        let mut arena = Arena::new();
        let picture = make(&mut arena);
        let mut paint = SuePaint::default();
        paint.activate(&arena, picture);
        let layer = paint.layer().unwrap();
        paint.stroke_marks.saved_now(picture, &arena);
        let mut result = Self {
            arena,
            paint,
            history: UndoStack::new(),
            picture,
            layer,
        };
        result.check(false);
        result
    }

    fn stroke(&mut self, red: u8) -> NodeId {
        let mut edit = doc::rewrite(&self.arena, self.layer, "Brush", |bytes, _, _| {
            bytes[..4].copy_from_slice(&[red, 6, 7, 255]);
        })
        .unwrap()
        .unwrap();
        let before = self.arena.revision();
        edit.apply(&mut self.arena).unwrap();
        let after = self.arena.revision();
        assert_eq!(after, before + 1);
        let step = self
            .paint
            .stroke_marks
            .record(self.picture, before, after, edit);
        self.history.record(step)
    }

    fn check(&mut self, dirty: bool) {
        self.paint.docs[0].compositor.sync(&self.arena);
        self.paint.settle_stroke_mark(&self.arena);
        assert_eq!(self.paint.modified(0), dirty);
        assert_eq!(!self.paint.unsaved(&self.arena).is_empty(), dirty);
        assert_eq!(
            self.paint.window_title(&self.arena).unwrap().contains('*'),
            dirty
        );
    }

    fn begin_save(&mut self) {
        let at = self.history.cursor();
        self.paint
            .project_saving(&self.arena, Some(self.picture), &|_| at);
    }

    fn finish(&mut self, success: bool) {
        let at = self.history.cursor();
        let path = success.then_some(Path::new("drawing.sue"));
        self.paint.project_save_finished(&self.arena, path, &|_| at);
    }
}

#[test]
fn repainting_the_initial_canvas_after_undo_restores_the_clean_mark() {
    let mut s = Sheet::new();
    let first = s.paint.docs[0].compositor.display().2;
    s.stroke(51);
    s.check(true);
    s.history.undo(&mut s.arena).unwrap();
    assert!(
        s.paint.modified(0),
        "pending until the restored pixels catch up"
    );
    s.check(false);
    assert_ne!(s.paint.docs[0].compositor.display().2, first);
    s.history.redo(&mut s.arena).unwrap();
    assert!(!s.paint.unsaved(&s.arena).is_empty(), "redo before repaint");
    s.check(true);
    s.history.undo(&mut s.arena).unwrap();
    s.check(false);
}

#[test]
fn saving_the_middle_state_survives_branch_checkout_and_reused_history_depths() {
    let mut s = Sheet::new();
    let saved = s.stroke(11);
    s.check(true);
    s.begin_save();
    s.finish(true);
    s.check(false);
    let right = s.stroke(33);
    s.check(true);
    s.history.checkout(&mut s.arena, NodeId::ROOT).unwrap();
    s.check(true);
    let left = s.stroke(55);
    assert_ne!(left, saved);
    s.check(true);
    s.history.checkout(&mut s.arena, saved).unwrap();
    s.check(false);
    s.history.checkout(&mut s.arena, right).unwrap();
    s.check(true);
    s.history.undo(&mut s.arena).unwrap();
    s.check(false);
    s.history = UndoStack::new();
    let new = s.stroke(77);
    assert_eq!(new, saved, "the undo tree reused its node number");
    s.check(true);
    s.history.undo(&mut s.arena).unwrap();
    s.check(false);
}

#[test]
fn only_a_successful_snapshot_moves_the_saved_point() {
    let mut s = Sheet::new();
    s.stroke(22);
    s.check(true);
    s.begin_save();
    s.stroke(33);
    s.finish(true);
    s.check(true);
    s.begin_save();
    s.finish(false);
    s.check(true);
    s.history.undo(&mut s.arena).unwrap();
    s.check(false);
    s.history.redo(&mut s.arena).unwrap();
    s.check(true);
    s.begin_save();
    s.stroke(44);
    s.history.undo(&mut s.arena).unwrap();
    s.check(true);
    s.finish(true);
    s.check(false);
}

#[test]
fn invisible_metadata_edit_breaks_the_chain_even_when_the_pixels_come_back() {
    let mut s = Sheet::new();
    s.stroke(51);
    Rename::new(s.layer, "Keep this name")
        .apply(&mut s.arena)
        .unwrap();
    s.history.undo(&mut s.arena).unwrap();
    s.check(true);
    assert!(
        doc::raster(&s.arena, s.layer)
            .unwrap()
            .bytes()
            .unwrap()
            .iter()
            .all(|&b| b == 0)
    );
    assert_eq!(s.arena.get_by_id(s.layer).unwrap().name(), "Keep this name");
    s.history.redo(&mut s.arena).unwrap();
    s.history.undo(&mut s.arena).unwrap();
    s.check(true);
}

#[test]
fn another_pictures_linked_source_cannot_be_cleaned_by_this_undo() {
    let mut s = Sheet::new();
    let other = make(&mut s.arena);
    let source = doc::layers(&s.arena, other)[0].id;
    let (mut link, _) = doc::linked::paste(&s.arena, s.picture, None, source).unwrap();
    link.apply(&mut s.arena).unwrap();
    s.paint.docs[0].compositor.sync(&s.arena);
    s.begin_save();
    s.finish(true);
    s.check(false);
    s.stroke(104);
    let mut remote = doc::rewrite(&s.arena, source, "Linked", |data, _, _| data[..4].fill(255))
        .unwrap()
        .unwrap();
    remote.apply(&mut s.arena).unwrap();
    s.history.undo(&mut s.arena).unwrap();
    s.check(true);
    assert_eq!(
        doc::raster(&s.arena, source).unwrap().bytes().unwrap()[3],
        255
    );
}

#[test]
fn a_preview_cannot_rebase_the_display_and_two_views_share_one_prompt() {
    let mut s = Sheet::new();
    let mut other = Doc::new(s.picture);
    other.secondary = true;
    s.paint.docs.push(other);
    s.stroke(16);
    assert_eq!(s.paint.unsaved(&s.arena).len(), 1);
    s.check(true);
    s.history.undo(&mut s.arena).unwrap();
    let view = FrameView {
        blend_preview: Some((s.layer, sue_model::BlendMode::Multiply)),
        ..FrameView::default()
    };
    s.paint.docs[0].compositor.set_view(Some(view));
    s.check(true);
    assert!(s.paint.modified(1));
    s.paint.docs[0].compositor.set_view(None);
    s.check(false);
    assert!(!s.paint.modified(1));
}

#[test]
fn swapping_a_parked_view_back_cannot_hide_a_stroke_during_a_save() {
    let mut s = Sheet::new();
    let mut other = Doc::new(s.picture);
    other.secondary = true;
    s.paint.docs.push(other);
    s.paint.active = 1;
    s.paint.docs[1].compositor.sync(&s.arena);
    s.begin_save();
    // The edit and save completion can straddle a tab drag, before
    // either the hidden view or the new tab order has been repainted.
    s.stroke(82);
    s.paint.docs[1].compositor.sync(&s.arena);
    s.paint.settle_stroke_mark(&s.arena);
    assert!(s.paint.modified(1));
    s.paint.docs.swap(0, 1);
    s.paint.active = 0;
    s.finish(true);
    s.paint.docs.swap(0, 1);
    s.paint.active = 1;
    assert!(s.paint.modified(1), "the first view predates the stroke");
    assert!(s.paint.window_title(&s.arena).unwrap().contains('*'));
    assert_eq!(s.paint.unsaved(&s.arena).len(), 1);
}

#[test]
fn new_window_keeps_the_saved_mark_in_step_with_edits_in_the_second_view() {
    let mut s = Sheet::new();
    let mut other = Doc::new(s.picture);
    other.secondary = true;
    s.paint.docs.push(other);
    s.paint.active = 1;
    s.stroke(17);
    let inspect = |s: &mut Sheet, dirty| {
        s.paint.sync_docs(&s.arena);
        s.paint.docs[1].compositor.sync(&s.arena);
        s.paint.settle_stroke_mark(&s.arena);
        assert_eq!(s.paint.active, 1);
        assert_eq!(s.paint.modified(0), dirty);
        assert_eq!(s.paint.modified(1), dirty);
        assert_eq!(!s.paint.unsaved(&s.arena).is_empty(), dirty);
    };
    inspect(&mut s, true);
    s.history.undo(&mut s.arena).unwrap();
    inspect(&mut s, false);
    s.history.redo(&mut s.arena).unwrap();
    inspect(&mut s, true);
    s.begin_save();
    s.finish(true);
    inspect(&mut s, false);
    s.paint.docs.swap(0, 1);
    s.paint.active = 0;
    assert!(!s.paint.modified(0));
    assert!(!s.paint.modified(1));
    assert!(s.paint.unsaved(&s.arena).is_empty());
    assert!(!s.paint.window_title(&s.arena).unwrap().contains('*'));
    s.paint.docs.swap(0, 1);
    s.paint.active = 1;
    // A change without a brush transaction must still dirty this picture.
    let mut edit = doc::rewrite(&s.arena, s.layer, "Fill", |pixels, _, _| {
        pixels[4..8].copy_from_slice(&[9, 31, 7, 255]);
    })
    .unwrap()
    .unwrap();
    edit.apply(&mut s.arena).unwrap();
    inspect(&mut s, true);
}

#[test]
fn reopening_the_same_ids_disconnects_previous_project_transactions() {
    let mut s = Sheet::new();
    s.stroke(22);
    s.check(true);
    s.paint
        .project_replaced(&s.arena, Some(Path::new("other.sue")));
    s.paint.activate(&s.arena, s.picture);
    s.check(false);
    s.history.undo(&mut s.arena).unwrap();
    assert!(!s.paint.stroke_marks.pending(s.picture));
    s.check(true);
}

#[test]
fn imported_content_without_a_trusted_baseline_stays_dirty() {
    let mut s = Sheet::new();
    s.paint.stroke_marks = StrokeMarks::default();
    s.paint.clean.insert(s.picture, u64::MAX);
    s.stroke(23);
    s.history.undo(&mut s.arena).unwrap();
    s.check(true);
}
