use std::collections::HashSet;

use sue_core::txn::SetExtension;
use sue_core::{Rate, ReversibleTransaction, Time};
use sue_model::{Clip, Sequence, Track};

use super::*;
use crate::composite::{Compositor, FrameView, RenderOptions, flatten};
use crate::doc::{self, NewPicture};
use crate::story;

const ANN: By<'static> = By {
    author: "Ann",
    date: "2026-12-29",
};
const BOB: By<'static> = By {
    author: "Bob",
    date: "2026-12-30",
};

fn still(width: u32, height: u32) -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&NewPicture {
        name: "Page".to_owned(),
        width,
        height,
        ..NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, picture)
}

fn colored(width: u32, height: u32, value: u8) -> RasterTile2D {
    let pixels = [value, 40, 200, 255].repeat((width * height) as usize);
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).unwrap()
}

/// A timeline of one folder whose cels hold `holds` frames each.
fn animated(holds: &[u32]) -> (Arena, EntityId, Vec<EntityId>) {
    let (mut arena, picture) = still(32, 16);
    let frames = holds.iter().enumerate().flat_map(|(cel, hold)| {
        let flat = colored(32, 16, cel as u8 * 20 + 1);
        (0..*hold).map(move |_| Ok((cel.to_string(), flat.clone())))
    });
    let timing = anim::SequenceTiming {
        new_fps: Rate::new(24, 1),
        hold_identical: true,
        retained_bytes: None,
    };
    let (mut edit, track) =
        anim::import_sequence_at_rate(&arena, picture, None, "Walk", frames, timing, "").unwrap();
    edit.apply(&mut arena).unwrap();
    let sequence = anim::timeline(&arena, picture).unwrap();
    let cels = anim::keys(&sequence.tracks[track], sequence.rate)
        .into_iter()
        .filter_map(|(_, cel)| cel)
        .collect();
    (arena, picture, cels)
}

/// Times the cels of the one folder again: `(frame, cel)`.
fn retime(arena: &mut Arena, picture: EntityId, keys: &[(u32, EntityId)], length: u32) {
    let mut sequence = anim::timeline(arena, picture).unwrap().clone();
    let track = anim::folders(&sequence)[0];
    let rate = sequence.rate;
    let mut fresh = Track::new("Walk", old_kind(&sequence, track));
    fresh.properties = sequence.tracks[track].properties.clone();
    for (index, (frame, cel)) in keys.iter().enumerate() {
        let end = keys.get(index + 1).map_or(length, |next| next.0);
        fresh.insert(Clip::new(
            *cel,
            Time::from_frames(i64::from(*frame), rate),
            Time::from_frames(i64::from(end - frame), rate),
        ));
    }
    sequence.tracks[track] = fresh;
    SetExtension::set(picture, sequence).apply(arena).unwrap();
    SetProperty::new(picture, anim::LENGTH, i64::from(length))
        .apply(arena)
        .unwrap();
}

fn old_kind(sequence: &Sequence, track: usize) -> String {
    sequence.tracks[track].kind.clone()
}

fn write(arena: &mut Arena, picture: EntityId, frame: u32, text: &str) -> EntityId {
    let (mut edit, id) = add(arena, picture, frame, None, ANN, text);
    edit.apply(arena).unwrap();
    id
}

/// Draws a block of `rgba` on the note's sheet, as the pen would.
fn mark(arena: &mut Arena, picture: EntityId, id: EntityId, at: [u32; 4], rgba: [u8; 4]) {
    let (mut open, sheet) = open_sheet(arena, picture, id).unwrap();
    open.apply(arena).unwrap();
    let raster = doc::raster_mut(arena, sheet).unwrap();
    let stride = raster.width() as usize * 4;
    let bytes = raster.bytes_mut().unwrap();
    for y in at[1]..at[3] {
        for x in at[0]..at[2] {
            let at = y as usize * stride + x as usize * 4;
            bytes[at..at + 4].copy_from_slice(&rgba);
        }
    }
    if let Some(mut close) = close_sheet(arena, id) {
        close.apply(arena).unwrap();
    }
}

fn opened(file: &sue_core::SueFile) -> Arena {
    let bytes = file.to_bytes();
    sue_core::SueFile::from_bytes(&bytes)
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap()
}

fn sent(arena: &Arena, picture: EntityId) -> Arena {
    opened(&copy(arena, picture, Limits::default(), &mut |_, _| Ok(())).unwrap())
}

fn take(arena: &mut Arena, from: &Arena) -> Merged {
    let (mut edit, merged) = merge(arena, from).unwrap();
    edit.apply(arena).unwrap();
    merged
}

fn said(arena: &Arena, picture: EntityId) -> Vec<(String, bool, Vec<String>)> {
    notes(arena, picture)
        .into_iter()
        .map(|note| {
            let replies = note.replies.into_iter().map(|reply| reply.text).collect();
            (note.text, note.done, replies)
        })
        .collect()
}

#[test]
fn a_note_and_its_drawing_are_never_part_of_the_picture() {
    let (mut arena, picture) = still(40, 30);
    let before = flatten(&arena, picture, RenderOptions::default()).unwrap();
    let layers = doc::layers(&arena, picture).len();
    let id = write(&mut arena, picture, 0, "Move the hand");
    mark(&mut arena, picture, id, [5, 6, 15, 12], [255, 0, 0, 255]);
    assert_eq!(doc::layers(&arena, picture).len(), layers);
    let after = flatten(&arena, picture, RenderOptions::default()).unwrap();
    assert_eq!(before.bytes(), after.bytes());

    // The canvas shows it when asked to, and only then.
    let mut screen = Compositor::new(picture);
    screen.sync(&arena);
    let plain = screen.pixel(8, 8).unwrap();
    let sheet = sheet_of(&arena, id).unwrap();
    screen.set_view(Some(FrameView {
        review: Some(sheet),
        ..FrameView::default()
    }));
    screen.sync(&arena);
    assert_eq!(screen.pixel(8, 8).unwrap(), [255, 0, 0, 255]);
    assert_eq!(screen.pixel(30, 20).unwrap(), plain);
    // A flat picture made from the canvas's own view leaves it out too.
    let shown =
        crate::composite::flatten_view(&arena, picture, RenderOptions::default(), screen.view())
            .unwrap();
    assert_eq!(shown.bytes(), before.bytes());
    screen.set_view(None);
    screen.sync(&arena);
    assert_eq!(screen.pixel(8, 8).unwrap(), plain);
}

/// Colors that lie between the steps of 8 bits.
fn fine(width: u32, height: u32) -> RasterTile2D {
    let samples: Vec<u16> = (0..width * height)
        .flat_map(|at| [(at * 37 % 65_536) as u16, 20_000, 40_123, u16::MAX])
        .collect();
    RasterTile2D::from_samples16(width, height, PixelFormat::Rgba8, &samples).unwrap()
}

#[test]
fn a_picture_of_16_bits_keeps_its_notes_out_and_is_sent_in_8() {
    let (mut arena, picture) = still(60, 40);
    let mut deep = crate::depth::convert(&arena, picture, true).unwrap();
    deep.apply(&mut arena).unwrap();
    let layer = doc::layers(&arena, picture)
        .into_iter()
        .rev()
        .find(|layer| doc::raster(&arena, layer.id).is_some())
        .unwrap()
        .id;
    ReplaceComponent::new(layer, fine(60, 40), "paint")
        .apply(&mut arena)
        .unwrap();
    let rows = |arena: &Arena, view: Option<&FrameView>| {
        let mut out = Vec::new();
        let options = RenderOptions::default();
        crate::depth::float_rows(arena, picture, None, options, view, false, |_, row| {
            out.extend_from_slice(row);
        })
        .unwrap();
        out
    };
    let before = flatten(&arena, picture, RenderOptions::default()).unwrap();
    let floats = rows(&arena, None);
    assert!(before.fine().is_some());

    let id = write(&mut arena, picture, 0, "Warmer");
    mark(&mut arena, picture, id, [5, 6, 25, 20], [255, 0, 0, 255]);
    let sheet = sheet_of(&arena, id).unwrap();
    assert!(!doc::raster(&arena, sheet).unwrap().is_deep());
    // Not even the view of a canvas that shows the note brings it in.
    let view = FrameView {
        review: Some(sheet),
        ..FrameView::default()
    };
    for view in [None, Some(&view)] {
        let options = RenderOptions::default();
        let after = crate::composite::flatten_view(&arena, picture, options, view).unwrap();
        assert!(after == before);
        assert_eq!(rows(&arena, view), floats);
    }

    // The copy is for looking at. Its notes come back to all 16 bits.
    let mut there = sent(&arena, picture);
    let flat = doc::layers(&there, picture)[0].id;
    let flat = doc::raster(&there, flat).unwrap();
    assert!(!flat.is_deep() && !crate::depth::is_deep(&there, picture));
    assert_eq!(flat.bytes(), before.bytes());
    write(&mut there, picture, 0, "And softer");
    assert!(take(&mut arena, &there).new > 0);
    assert_eq!(notes(&arena, picture).len(), 2);
    assert!(doc::raster(&arena, layer).unwrap() == &fine(60, 40));
}

#[test]
fn a_sheet_keeps_only_what_was_drawn_and_opens_whole_again() {
    let (mut arena, picture) = still(400, 300);
    let id = write(&mut arena, picture, 0, "");
    mark(&mut arena, picture, id, [50, 60, 80, 70], [0, 0, 255, 255]);
    let sheet = sheet_of(&arena, id).unwrap();
    let raster = doc::raster(&arena, sheet).unwrap();
    assert_eq!([raster.width(), raster.height()], [30, 10]);
    mark(&mut arena, picture, id, [0, 0, 2, 2], [0, 255, 0, 255]);
    let raster = doc::raster(&arena, sheet).unwrap();
    assert_eq!([raster.width(), raster.height()], [80, 70]);
    let bytes = raster.bytes().unwrap();
    assert_eq!(bytes[..4], [0, 255, 0, 255]);
    let old = (60 * 80 + 50) * 4;
    assert_eq!(bytes[old..old + 4], [0, 0, 255, 255]);

    // Nothing drawn: no sheet stays behind.
    let empty = write(&mut arena, picture, 0, "");
    let (mut open, _) = open_sheet(&arena, picture, empty).unwrap();
    open.apply(&mut arena).unwrap();
    let mut close = close_sheet(&arena, empty).unwrap();
    close.apply(&mut arena).unwrap();
    assert_eq!(sheet_of(&arena, empty), None);
}

#[test]
fn a_note_stays_on_its_drawing_when_frames_are_retimed() {
    let (mut arena, picture, cels) = animated(&[2, 4, 3]);
    let id = write(&mut arena, picture, 3, "Eyes");
    assert_eq!(notes(&arena, picture)[0].frame, Some(3));
    // The first drawing holds six frames now.
    retime(
        &mut arena,
        picture,
        &[(0, cels[0]), (6, cels[1]), (10, cels[2])],
        13,
    );
    assert_eq!(frame_of(&arena, picture, id), 7);
    assert!(shows_at(&arena, picture, id, 6));
    assert!(shows_at(&arena, picture, id, 9));
    assert!(!shows_at(&arena, picture, id, 5));
    assert!(!shows_at(&arena, picture, id, 10));
    // Its drawing shorter than the note was into it.
    retime(
        &mut arena,
        picture,
        &[(0, cels[0]), (6, cels[1]), (7, cels[2])],
        13,
    );
    assert_eq!(frame_of(&arena, picture, id), 6);
    // The drawing used twice: the note stays on the use it was made on.
    retime(
        &mut arena,
        picture,
        &[(0, cels[1]), (2, cels[2]), (8, cels[1])],
        13,
    );
    assert_eq!(frame_of(&arena, picture, id), 1);
    let (mut edit, second) = add(&arena, picture, 9, None, ANN, "Again");
    edit.apply(&mut arena).unwrap();
    retime(
        &mut arena,
        picture,
        &[(0, cels[1]), (1, cels[2]), (4, cels[1])],
        13,
    );
    assert_eq!(frame_of(&arena, picture, second), 5);
    // Out of the timeline: the frame it was made on.
    retime(&mut arena, picture, &[(0, cels[2])], 13);
    assert_eq!(frame_of(&arena, picture, id), 3);
    retime(&mut arena, picture, &[(0, cels[2])], 2);
    assert_eq!(frame_of(&arena, picture, id), 1);
}

#[test]
fn notes_go_with_a_deleted_page_and_come_back_with_undo() {
    let (mut arena, picture) = still(20, 20);
    let id = write(&mut arena, picture, 0, "Here");
    mark(&mut arena, picture, id, [1, 1, 3, 3], [9, 9, 9, 255]);
    reply(&arena, id, BOB, "Yes").apply(&mut arena).unwrap();
    let all: HashSet<EntityId> = arena.iter().map(|(_, entity)| entity.id()).collect();
    let mut gone = story::delete_page(&arena, picture);
    gone.apply(&mut arena).unwrap();
    assert!(arena.is_empty());
    gone.revert(&mut arena).unwrap();
    assert_eq!(
        all,
        arena
            .iter()
            .map(|(_, entity)| entity.id())
            .collect::<HashSet<_>>()
    );
    assert_eq!(
        said(&arena, picture),
        [("Here".to_owned(), false, vec!["Yes".to_owned()])]
    );
}

#[test]
fn drawings_follow_the_canvas_when_it_is_cut_turned_and_mirrored() {
    let (mut arena, picture) = still(40, 30);
    let id = write(&mut arena, picture, 0, "");
    mark(&mut arena, picture, id, [10, 5, 14, 7], [255, 0, 0, 255]);
    let sheet = sheet_of(&arena, id).unwrap();
    let place = |arena: &Arena| {
        let entity = arena.get_by_id(sheet).unwrap();
        let raster = doc::raster(arena, sheet).unwrap();
        (
            picture::LayerStyle::of(entity).offset,
            [raster.width(), raster.height()],
            drawn_on(entity).unwrap(),
        )
    };
    assert_eq!(place(&arena), ([10, 5], [4, 2], [40, 30]));
    doc::resize_canvas(&arena, picture, [50, 40], [3, 4])
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(place(&arena), ([13, 9], [4, 2], [50, 40]));
    doc::flip_canvas(&arena, picture, true, false, "")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(place(&arena), ([33, 9], [4, 2], [50, 40]));
    doc::rotate_canvas(&arena, picture, true)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(place(&arena), ([29, 33], [2, 4], [40, 50]));
    doc::rotate_canvas(&arena, picture, false)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(place(&arena), ([33, 9], [4, 2], [50, 40]));
}

#[test]
fn a_copy_for_review_holds_flat_pictures_and_the_notes_and_no_layers() {
    let (mut arena, picture) = still(3000, 1500);
    let layer = doc::layers(&arena, picture).last().unwrap().id;
    let secret = arena.get_by_id_mut(layer).unwrap();
    secret.set_name("Secret layer");
    let id = write(&mut arena, picture, 0, "Darker");
    mark(
        &mut arena,
        picture,
        id,
        [300, 300, 900, 600],
        [255, 0, 0, 255],
    );
    let file = copy(&arena, picture, Limits::default(), &mut |_, _| Ok(())).unwrap();
    assert_eq!(copied_pictures(&file.meta().unwrap()), [picture]);
    let there = opened(&file);
    assert!(is_copy(&there, picture));
    assert!(
        there
            .iter()
            .all(|(_, entity)| entity.name() != "Secret layer")
    );
    let layers = doc::layers(&there, picture);
    assert_eq!(layers.len(), 1);
    assert!(layers[0].locked);
    assert_eq!(
        picture::size(there.get_by_id(picture).unwrap()),
        Some([2400, 1200])
    );
    assert_eq!(said(&there, picture), said(&arena, picture));
    // The marks lie where they were, on the smaller picture.
    let mut screen = Compositor::new(picture);
    screen.set_view(Some(FrameView {
        review: sheet_of(&there, id),
        ..FrameView::default()
    }));
    screen.sync(&there);
    assert_eq!(screen.pixel(400, 300).unwrap(), [255, 0, 0, 255]);
    assert_ne!(screen.pixel(200, 200).unwrap(), [255, 0, 0, 255]);
    assert_ne!(screen.pixel(760, 300).unwrap(), [255, 0, 0, 255]);
}

#[test]
fn a_story_is_sent_with_all_its_pages_in_order() {
    let spec = NewPicture {
        width: 60,
        height: 80,
        ..NewPicture::default()
    };
    let mut arena = Arena::new();
    let (mut edit, story, _) = story::create(&spec, 3, "Tale", false).unwrap();
    edit.apply(&mut arena).unwrap();
    let pages = story::pages(&arena, story);
    write(&mut arena, pages[2], 0, "Last");
    let there = sent(&arena, pages[1]);
    assert_eq!(story::pages(&there, story), pages);
    assert_eq!(notes(&there, pages[2])[0].text, "Last");
}

#[test]
fn an_animation_keeps_its_timing_and_notes_find_their_drawing_again() {
    let (mut arena, picture, cels) = animated(&[2, 4, 3]);
    let first = write(&mut arena, picture, 1, "Mine");
    let mut there = sent(&arena, picture);
    assert_eq!(anim::length(&there, picture), 9);
    let sequence = anim::timeline(&there, picture).unwrap();
    assert_eq!(sequence.rate, Rate::new(24, 1));
    let track = anim::folders(sequence)[0];
    let starts: Vec<u32> = anim::keys(&sequence.tracks[track], sequence.rate)
        .into_iter()
        .map(|(frame, _)| frame)
        .collect();
    assert_eq!(starts, [0, 2, 6]);
    assert_eq!(frame_of(&there, picture, first), 1);
    // A note made on the copy knows the drawing in the project.
    let (mut edit, theirs) = add(&there, picture, 4, None, BOB, "Yours");
    edit.apply(&mut there).unwrap();
    assert_eq!(frame_of(&there, picture, theirs), 4);
    // Meanwhile the artist timed it anew.
    retime(
        &mut arena,
        picture,
        &[(0, cels[0]), (5, cels[1]), (9, cels[2])],
        12,
    );
    assert_eq!(take(&mut arena, &there), Merged { new: 1, changed: 0 });
    assert_eq!(frame_of(&arena, picture, theirs), 7);
    assert_eq!(frame_of(&arena, picture, first), 1);
}

#[test]
fn a_copy_too_large_is_made_smaller_and_one_far_too_large_refused() {
    let (arena, picture, _) = animated(&[1; 6]);
    let tight = Limits {
        still: 32,
        moving: 32,
        bytes: 6 * 32 * 16 * 4,
    };
    assert!(copy(&arena, picture, tight, &mut |_, _| Ok(())).is_ok());
    let none = Limits {
        bytes: 100,
        ..tight
    };
    assert!(copy(&arena, picture, none, &mut |_, _| Ok(())).is_err());
    // Asked to stop, it stops.
    let stopped = copy(&arena, picture, tight, &mut |done, _| {
        if done > 2 {
            Err("stop".to_owned())
        } else {
            Ok(())
        }
    });
    assert_eq!(stopped.err().as_deref(), Some("stop"));
}

#[test]
fn a_returned_copy_merges_by_id_and_twice_changes_nothing() {
    let (mut arena, picture) = still(40, 30);
    let old = write(&mut arena, picture, 0, "Old");
    let mut there = sent(&arena, picture);
    reply(&there, old, BOB, "Seen").apply(&mut there).unwrap();
    set_done(&there, old, true).apply(&mut there).unwrap();
    let (mut edit, fresh) = add(&there, picture, 0, None, BOB, "New");
    edit.apply(&mut there).unwrap();
    mark(&mut there, picture, fresh, [1, 1, 5, 5], [255, 0, 0, 255]);

    let untouched = arena.clone();
    let (mut edit, merged) = merge(&arena, &there).unwrap();
    assert_eq!(merged, Merged { new: 1, changed: 1 });
    edit.apply(&mut arena).unwrap();
    let after = [
        ("Old".to_owned(), true, vec!["Seen".to_owned()]),
        ("New".to_owned(), false, vec![]),
    ];
    assert_eq!(said(&arena, picture), after);
    assert!(sheet_of(&arena, fresh).is_some());
    // One step: undone, the project is as it was.
    edit.revert(&mut arena).unwrap();
    assert_eq!(said(&arena, picture), said(&untouched, picture));
    assert_eq!(arena.len(), untouched.len());
    edit.apply(&mut arena).unwrap();
    // The same file again: nothing.
    let (again, merged) = merge(&arena, &there).unwrap();
    assert_eq!(merged, Merged::default());
    assert!(again.is_empty());
    assert_eq!(said(&arena, picture), after);
}

#[test]
fn the_newer_words_win_and_words_changed_on_both_sides_are_both_kept() {
    let (mut arena, picture) = still(40, 30);
    let one = write(&mut arena, picture, 0, "One");
    let two = write(&mut arena, picture, 0, "Two");
    let three = write(&mut arena, picture, 0, "Three");
    let mut there = sent(&arena, picture);
    let say = |arena: &mut Arena, id, text: &str| {
        set_text(arena, id, text).unwrap().apply(arena).unwrap();
    };
    say(&mut there, one, "One, theirs");
    say(&mut arena, two, "Two, ours");
    say(&mut there, three, "Three, theirs");
    say(&mut arena, three, "Three, ours");
    take(&mut arena, &there);
    let after = [
        ("One, theirs".to_owned(), false, vec![]),
        ("Two, ours".to_owned(), false, vec![]),
        (
            "Three, ours".to_owned(),
            false,
            vec!["Three, theirs".to_owned()],
        ),
    ];
    assert_eq!(said(&arena, picture), after);
    assert_eq!(take(&mut arena, &there), Merged::default());
    // They write on in the same file and send it again: no false parting.
    say(&mut there, one, "One, theirs again");
    take(&mut arena, &there);
    assert_eq!(said(&arena, picture)[0].0, "One, theirs again");
    assert!(said(&arena, picture)[0].2.is_empty());
    // An old file opened late does not take newer words back.
    let late = there.clone();
    say(&mut arena, one, "One, ours last");
    assert_eq!(take(&mut arena, &late), Merged::default());
    assert_eq!(said(&arena, picture)[0].0, "One, ours last");
}

#[test]
fn two_drawings_of_one_note_are_both_kept() {
    let (mut arena, picture) = still(40, 30);
    let id = write(&mut arena, picture, 0, "Shape");
    mark(&mut arena, picture, id, [0, 0, 4, 4], [1, 2, 3, 255]);
    let mut there = sent(&arena, picture);
    // Only they draw on: theirs.
    mark(&mut there, picture, id, [10, 0, 14, 4], [4, 5, 6, 255]);
    take(&mut arena, &there);
    assert_eq!(sheet_stamp(&arena, id), sheet_stamp(&there, id));
    // Both draw on: both.
    mark(&mut there, picture, id, [20, 0, 24, 4], [7, 8, 9, 255]);
    mark(&mut arena, picture, id, [0, 20, 4, 24], [10, 11, 12, 255]);
    take(&mut arena, &there);
    let sheet = sheet_of(&arena, id).unwrap();
    let whole = spread(&arena, sheet, [40, 30]).unwrap();
    let at = |x: usize, y: usize| whole.bytes().unwrap()[(y * 40 + x) * 4];
    assert_eq!([at(1, 1), at(11, 1), at(21, 1), at(1, 21)], [1, 4, 7, 10]);
    assert_eq!(take(&mut arena, &there), Merged::default());
}

#[test]
fn a_note_taken_away_stays_away() {
    let (mut arena, picture) = still(40, 30);
    let ours = write(&mut arena, picture, 0, "Ours");
    let theirs = write(&mut arena, picture, 0, "Theirs");
    let mut there = sent(&arena, picture);
    remove(&arena, picture, ours).apply(&mut arena).unwrap();
    remove(&there, picture, theirs).apply(&mut there).unwrap();
    let merged = take(&mut arena, &there);
    assert_eq!(merged, Merged { new: 0, changed: 1 });
    assert!(notes(&arena, picture).is_empty());
    assert_eq!(take(&mut arena, &there), Merged::default());
}

#[test]
fn a_copy_of_another_project_has_nothing_to_bring() {
    let (arena, _) = still(40, 30);
    let (other, picture) = still(40, 30);
    assert!(merge(&arena, &sent(&other, picture)).is_none());
}
