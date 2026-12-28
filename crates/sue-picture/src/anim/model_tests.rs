//! The animation model's edits, each with its undo pair (done, undone to
//! the arena as before with every id, redone to the arena as after), and
//! what they show when composited.

use sue_core::{
    Arena, Color, ComponentKind, EntityId, Rate, ReversibleTransaction, Time, UndoStack,
};
use sue_model::{Animation, Sequence};

use super::editing::{self, Selection};
use super::motion::{self, Ease};
use super::setup::{self, OutputFrame, Overflow, Playback, Settings};
use super::*;
use crate::composite::{RenderOptions, flatten_view};
use crate::doc::{NewPicture, create};

/// Everything an edit can change, in an order that does not depend on
/// where entities sit in the arena: each entity (id, name, class,
/// properties, pixels, timeline and keyframes) and each relation.
fn state(arena: &Arena) -> (Vec<String>, Vec<String>) {
    let mut entities: Vec<String> = arena
        .iter()
        .map(|(_, entity)| {
            let mut properties: Vec<String> = entity
                .properties()
                .iter()
                .map(|(key, value)| format!("{key}={value:?}"))
                .collect();
            properties.sort();
            let pixels = entity
                .component(ComponentKind::RasterTile2D)
                .and_then(|component| component.as_raster())
                .map(|raster| {
                    (
                        raster.width(),
                        raster.height(),
                        raster.bytes().map(<[u8]>::to_vec),
                    )
                });
            format!(
                "{:?} {} {} {properties:?} {pixels:?} {:?} {:?}",
                entity.id(),
                entity.name(),
                entity.class(),
                entity.ext::<Sequence>(),
                entity.ext::<Animation>(),
            )
        })
        .collect();
    entities.sort();
    let mut relations: Vec<String> = arena
        .relations()
        .iter()
        .map(|relation| {
            format!(
                "{:?} {} {:?} {:?}",
                relation.from, relation.kind, relation.to, relation.order
            )
        })
        .collect();
    relations.sort();
    (entities, relations)
}

/// Applies `edit`, then checks its undo pair.
fn undo_pair(arena: &mut Arena, history: &mut UndoStack<Arena>, edit: Edit) {
    let before = state(arena);
    history.apply(arena, edit).unwrap();
    let after = state(arena);
    assert_ne!(before, after, "the edit changes something");
    history.undo(arena).unwrap();
    assert_eq!(state(arena), before, "undo is exact");
    history.redo(arena).unwrap();
    assert_eq!(state(arena), after, "redo is exact");
}

/// A white `size` picture with a timeline of `length` frames at 10 a
/// second and one animation folder.
fn animated(size: u32, length: u32) -> (Arena, UndoStack<Arena>, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut made, picture) = create(&NewPicture {
        width: size,
        height: size,
        paper: Some(Color::srgb8(255, 255, 255)),
        ..NewPicture::default()
    })
    .unwrap();
    made.apply(&mut arena).unwrap();
    let mut timeline = new_timeline(&arena, picture, 10, length);
    timeline.apply(&mut arena).unwrap();
    let folder = track_folder(&super::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    (arena, UndoStack::new(), picture, folder)
}

/// Paints all of `layer` in `rgba`.
fn fill(arena: &mut Arena, layer: EntityId, rgba: [u8; 4]) {
    let raster = crate::doc::raster_mut(arena, layer).unwrap();
    for pixel in raster.bytes_mut().unwrap().as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&rgba);
    }
}

/// Paints the `[x0, y0, x1, y1]` square of `layer` in `rgba`.
fn square(arena: &mut Arena, layer: EntityId, [x0, y0, x1, y1]: [u32; 4], rgba: [u8; 4]) {
    let raster = crate::doc::raster_mut(arena, layer).unwrap();
    let width = raster.width();
    let bytes = raster.bytes_mut().unwrap();
    for y in y0..y1 {
        for x in x0..x1 {
            let at = ((y * width + x) * 4) as usize;
            bytes[at..at + 4].copy_from_slice(&rgba);
        }
    }
}

/// The color at `(x, y)` of `picture` as frame `frame` shows it.
fn seen(arena: &Arena, picture: EntityId, frame: u32, [x, y]: [u32; 2]) -> [u8; 3] {
    let view = frame_view(arena, picture, frame, None, None).unwrap();
    let options = RenderOptions {
        paper: true,
        drafts: false,
    };
    let flat = flatten_view(arena, picture, options, Some(&view)).unwrap();
    let at = ((y * flat.width() + x) * 4) as usize;
    let bytes = flat.bytes().unwrap();
    [bytes[at], bytes[at + 1], bytes[at + 2]]
}

#[test]
fn new_cels_preserve_keys_split_holds_and_stop_at_the_last_frame() {
    let (mut arena, mut history, picture, folder) = animated(4, 6);
    let mut created = Vec::new();
    for (from, target) in [(0, 0), (0, 1), (0, 2), (5, 5), (4, 4)] {
        let (edit, cel, frame) = cels::new_cel_with_frame(&arena, picture, folder, from).unwrap();
        assert_eq!(frame, target);
        undo_pair(&mut arena, &mut history, edit);
        created.push(cel);
    }
    let row = timeline(&arena, picture).unwrap();
    assert_eq!(
        keys(&row.tracks[0], row.rate),
        [
            (0, Some(created[0])),
            (1, Some(created[1])),
            (2, Some(created[2])),
            (4, Some(created[4])),
            (5, Some(created[3]))
        ]
    );
    assert_eq!(arena.get_by_id(created[4]).unwrap().name(), "3a");
    for from in [4, 5, 6] {
        assert!(new_cel(&arena, picture, folder, from).is_err());
    }
    let blank = assign(row, 0, 3, None, picture, 6);
    history
        .apply(&mut arena, set(picture, blank, "Blank"))
        .unwrap();
    assert!(
        new_cel(&arena, picture, folder, 2).is_err(),
        "advancing respects an intentional blank"
    );
    let (edit, _, frame) = cels::new_cel_with_frame(&arena, picture, folder, 3).unwrap();
    assert_eq!(frame, 3, "select a blank to fill it");
    undo_pair(&mut arena, &mut history, edit);
}

#[test]
fn deleting_a_cel_hands_its_exposures_to_one_same_named_sibling_on_every_timeline() {
    use crate::{doc, figure, three};

    let (mut arena, mut history, picture, folder) = animated(16, 8);
    let (edit, blank) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let row = timeline(&arena, picture).unwrap();
    let gap = assign(row, 0, 2, None, picture, 8);
    let mut repeats = assign(&gap, 0, 5, Some(blank), picture, 8);
    repeats.tracks[0].clips_mut()[2]
        .properties
        .set("test.note", "Loop");
    history
        .apply(&mut arena, set(picture, repeats, "Repeat"))
        .unwrap();
    let label = setup::set_label(&arena, picture, 5, Some("Return")).unwrap();
    history.apply(&mut arena, label).unwrap();
    let edit = setup::create_timeline(&arena, picture, 12, 8, &Settings::named("Take 2"));
    history.apply(&mut arena, edit).unwrap();
    let aside = setup::timelines(&arena, picture)[0].aside.unwrap();
    let row = timeline(&arena, picture).unwrap();
    let track = track_of(row, folder).unwrap();
    let keyed = assign(row, track, 0, Some(blank), picture, 8);
    history
        .apply(&mut arena, set(picture, keyed, "Expose"))
        .unwrap();

    let model = figure::new_model("Actor");
    let (edit, actor) = three::new_layer(&arena, picture, Some(blank), "Pose", model).unwrap();
    history.apply(&mut arena, edit).unwrap();
    history
        .apply(&mut arena, sue_core::txn::Rename::new(actor, "1"))
        .unwrap();
    let mut expected = timeline(&arena, aside).unwrap().clone();
    expected.tracks[0].clips_mut()[0].source = actor;
    expected.tracks[0].clips_mut()[2].source = actor;
    let delete = doc::delete_layers(&arena, picture, &[blank]).unwrap();
    let (edit, next) = cels::without_layers(&arena, picture, &[blank], delete);
    assert_eq!(next, Some(actor));
    undo_pair(&mut arena, &mut history, edit);
    assert!(arena.get_by_id(blank).is_err());
    assert_eq!(timeline(&arena, aside), Some(&expected));
    assert_eq!(setup::labels(&arena, aside)[0].name, "Return");
    assert!(cels::shows_at(
        timeline(&arena, picture).unwrap(),
        folder,
        actor,
        7
    ));
    let (edit, next) = new_cel(&arena, picture, folder, 0).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert!(three::is_3d(&arena, next));
}

#[test]
fn deleting_a_cel_never_guesses_between_siblings_or_across_folders() {
    use crate::doc;

    let (mut arena, mut history, picture, folder) = animated(4, 6);
    let (edit, first) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, other, _) = add_folder(&arena, picture, Some(folder));
    history.apply(&mut arena, edit).unwrap();
    let (edit, outside) = new_cel(&arena, picture, other, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    for matches in [0, 2] {
        for _ in 0..matches {
            let (spawn, _) =
                doc::add_raster_layer(&arena, picture, Some(folder), "1".into(), None).unwrap();
            history.apply(&mut arena, spawn).unwrap();
        }
        let delete = doc::delete_layers(&arena, picture, &[first]).unwrap();
        let (edit, next) = cels::without_layers(&arena, picture, &[first], delete);
        assert_eq!(next, None);
        undo_pair(&mut arena, &mut history, edit);
        let row = timeline(&arena, picture).unwrap();
        assert_eq!(keys(&row.tracks[0], row.rate), [(0, None)]);
        assert_eq!(row.tracks[0].clips()[0].source, picture);
        assert!(cels::shows_at(row, other, outside, 0));
        history.undo(&mut arena).unwrap();
    }
}

#[test]
fn new_cels_continue_the_exposed_3d_pose_and_can_be_posed_independently() {
    use crate::{doc, figure, three};
    use cels::drawing::{self, Role};

    let (mut arena, mut history, picture, folder) = animated(32, 8);
    let walk = figure::preset(2);
    let model = figure::new_model("Actor").with_property(figure::POSE, walk.to_text());
    let original = model.id();
    let (edit, first) = three::new_layer(&arena, picture, Some(folder), "1", model).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let row = timeline(&arena, picture).unwrap();
    let keyed = assign(row, 0, 0, Some(first), picture, 8);
    history
        .apply(&mut arena, set(picture, keyed, "Expose"))
        .unwrap();
    let mark = drawing::mark(&arena, picture, 0, 0, Some(Role::Key)).unwrap();
    history.apply(&mut arena, mark).unwrap();

    let (edit, second, frame) = cels::new_cel_with_frame(&arena, picture, folder, 0).unwrap();
    assert_eq!(frame, 1);
    undo_pair(&mut arena, &mut history, edit);
    let copy = figure::of_layer(&arena, second).unwrap();
    assert_ne!(copy, original);
    assert!(three::is_3d(&arena, second));
    assert_eq!(cels(&arena, picture, folder), [first, second]);
    assert_eq!(arena.get_by_id(second).unwrap().name(), "2");
    assert_eq!(Role::of(arena.get_by_id(second).unwrap()), None);
    let pose = |arena: &Arena, id| figure::Pose::of(arena.get_by_id(id).unwrap());
    assert_eq!(pose(&arena, copy), walk);
    let pixels = |id| doc::raster(&arena, id).unwrap().bytes().unwrap().as_ptr();
    assert_eq!(pixels(first), pixels(second), "the drawing starts shared");

    let run = figure::preset(3);
    let edit = figure::set_pose(&arena, second, &run, "Run").unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(pose(&arena, original), walk);
    assert_eq!(pose(&arena, copy), run);

    // Continue a hold in place, using the pose from the second cel.
    let (edit, third, frame) = cels::new_cel_with_frame(&arena, picture, folder, 4).unwrap();
    assert_eq!(frame, 4);
    undo_pair(&mut arena, &mut history, edit);
    let held = figure::of_layer(&arena, third).unwrap();
    assert_ne!(held, copy);
    assert_eq!(pose(&arena, held), run);
    let row = timeline(&arena, picture).unwrap();
    assert_eq!(
        keys(&row.tracks[0], row.rate),
        [(0, Some(first)), (1, Some(second)), (4, Some(third))]
    );

    // Advance past the second key, but start with the selected pose.
    let (edit, between, frame) = cels::new_cel_with_frame(&arena, picture, folder, 0).unwrap();
    assert_eq!(frame, 2);
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(
        cels(&arena, picture, folder),
        [first, second, between, third]
    );
    assert_eq!(arena.get_by_id(between).unwrap().name(), "2a");
    assert_eq!(
        pose(&arena, figure::of_layer(&arena, between).unwrap()),
        walk
    );
}

#[test]
fn new_cels_freeze_the_shown_actor_and_camera_but_duplicate_keeps_the_motion() {
    use crate::{figure, three};
    use motion::figure as actor;
    let (mut arena, mut history, picture, folder) = animated(64, 10);
    let model = figure::new_model("Model");
    let (make, first) = three::new_layer(&arena, picture, Some(folder), "1", model).unwrap();
    history.apply(&mut arena, make).unwrap();
    let sequence = timeline(&arena, picture).unwrap();
    let at = |index| Time::from_frames(index, Rate::new(10, 1));
    let row = assign(sequence, 0, 2, Some(first), picture, 10);
    history
        .apply(&mut arena, set(picture, row, "Expose"))
        .unwrap();

    // The first exposure is between keys. Pressing New Cel there
    // advances to frame index 3, but it must sample frame index 2.
    for (frame, preset, x, yaw) in [(0, 2, -0.12, -20.), (6, 3, 0.12, 40.)] {
        let mut pose = actor::current(&arena, first, at(frame)).unwrap();
        pose.pose = figure::preset(preset);
        pose.place.position[0] = x;
        pose.place.turn[1] = yaw / 2.;
        let key = actor::key(&arena, first, at(frame), &pose, Ease::Linear).unwrap();
        history.apply(&mut arena, key).unwrap();
        let mut view = three::View3D::of(arena.get_by_id(first).unwrap());
        view.yaw = yaw;
        view.pan[0] = x;
        let key = motion::key_camera(&arena, first, at(frame), &view, Ease::Linear);
        history.apply(&mut arena, key).unwrap();
    }
    let draw = |arena: &Arena, frame| {
        let view = frame_view(arena, picture, frame, None, None).unwrap();
        let flat = flatten_view(arena, picture, RenderOptions::default(), Some(&view)).unwrap();
        flat.bytes().unwrap().to_vec()
    };
    let pose = actor::sample(&arena, first, at(2)).unwrap();
    let camera = motion::camera_at(&arena, first, at(2)).unwrap();
    let expected = draw(&arena, 2);
    assert_ne!(pose, actor::sample(&arena, first, at(3)).unwrap());
    assert_ne!(camera, motion::camera_at(&arena, first, at(3)).unwrap());
    assert_ne!(expected, draw(&arena, 6));
    let original = arena.get_by_id(first).unwrap().clone();

    let (edit, identical, target) = cels::duplicate_cel(&arena, picture, folder, 2).unwrap();
    assert_eq!(target, 3);
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(
        arena.get_by_id(identical).unwrap().ext::<Animation>(),
        original.ext::<Animation>()
    );
    assert_ne!(expected, draw(&arena, 6));
    history.undo(&mut arena).unwrap();

    let (edit, next, target) = cels::new_cel_with_frame(&arena, picture, folder, 2).unwrap();
    assert_eq!(target, 3);
    undo_pair(&mut arena, &mut history, edit);
    let check = |arena: &Arena| {
        let layer = arena.get_by_id(next).unwrap();
        assert!(layer.ext::<Animation>().is_none());
        assert!(!motion::keyframes_on(layer));
        assert_ne!(
            figure::of_layer(arena, next),
            figure::of_layer(arena, first)
        );
        assert_eq!(three::View3D::of(layer), camera);
        assert_eq!(actor::current(arena, next, at(8)).unwrap(), pose);
        assert_eq!(
            arena.get_by_id(first).unwrap().ext::<Animation>(),
            original.ext::<Animation>()
        );
        assert_eq!(draw(arena, 3), expected);
        assert_eq!(draw(arena, 8), expected);
    };
    check(&arena);
    let mut file = sue_core::SueFile::new();
    file.set_arena(&arena);
    let loaded = sue_core::SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    check(&loaded);

    let edit = figure::set_pose(&arena, next, &figure::preset(1), "Pose").unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_ne!(draw(&arena, 8), expected);
    assert_eq!(draw(&arena, 2), expected);
    history.undo(&mut arena).unwrap();
    check(&arena);
    history.undo(&mut arena).unwrap();

    // A separately keyed slide and fade must stay visible too.
    for (frame, x, alpha) in [(0, 0., 0.2), (6, 9., 0.8)] {
        let key = motion::key(
            &arena,
            first,
            at(frame),
            &[(motion::POSITION_X, x), (motion::OPACITY, alpha)],
            Ease::Linear,
        );
        history.apply(&mut arena, key).unwrap();
    }
    let expected = draw(&arena, 2);
    let (edit, next, _) = cels::new_cel_with_frame(&arena, picture, folder, 2).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(motion::key_times(&arena, next), [at(3)]);
    assert_eq!(draw(&arena, 3), expected);
    assert_eq!(draw(&arena, 8), expected);
}

#[test]
fn new_cels_include_keyed_prop_views_without_carrying_a_hidden_or_redundant_track() {
    use crate::{doc, three};
    let (mut arena, mut history, picture, folder) = animated(40, 7);
    let cube = sue_core::Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
    let (make, first) = three::new_layer(&arena, picture, Some(folder), "1", cube).unwrap();
    history.apply(&mut arena, make).unwrap();
    let sequence = timeline(&arena, picture).unwrap();
    let rate = sequence.rate;
    let at = |frame| Time::from_frames(frame, rate);
    let row = assign(sequence, 0, 0, Some(first), picture, 7);
    history
        .apply(&mut arena, set(picture, row, "Expose"))
        .unwrap();
    let base = three::View3D::of(arena.get_by_id(first).unwrap());
    let still = motion::Pose::still([40; 2]);
    let start = motion::key_pose(&arena, first, at(0), &still, Ease::Linear);
    history.apply(&mut arena, start).unwrap();
    let end = three::View3D {
        yaw: -10.,
        pitch: -15.,
        pan: [0.1, 0.2],
        ..base
    };
    let key = motion::key_camera(&arena, first, at(6), &end, Ease::Linear);
    history.apply(&mut arena, key).unwrap();
    let seen = motion::camera_at(&arena, first, at(3)).unwrap();
    assert_ne!(seen, base);

    for enabled in [true, false] {
        if !enabled {
            history
                .apply(&mut arena, motion::enable_keyframes(first, false))
                .unwrap();
        }
        let (edit, next, frame) = cels::new_cel_with_frame(&arena, picture, folder, 3).unwrap();
        assert_eq!(frame, 3);
        undo_pair(&mut arena, &mut history, edit);
        let copy = arena.get_by_id(next).unwrap();
        assert_eq!(three::View3D::of(copy), if enabled { seen } else { base });
        assert!(!motion::keyframes_on(copy));
        assert!(motion::key_times(&arena, next).is_empty());
        assert_eq!(motion::key_times(&arena, first), [at(0), at(6)]);
        let bytes = |id| doc::raster(&arena, id).unwrap().bytes().unwrap();
        assert_eq!(bytes(first) != bytes(next), enabled);
        history.undo(&mut arena).unwrap();
    }
}

#[test]
fn new_cels_never_pick_a_3d_layer_through_a_blank_or_before_its_first_key() {
    use crate::{figure, three};

    let (mut arena, mut history, picture, folder) = animated(8, 6);
    let model = figure::new_model("Actor");
    let (edit, actor) = three::new_layer(&arena, picture, Some(folder), "1", model).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let row = timeline(&arena, picture).unwrap();
    let keyed = assign(row, 0, 2, Some(actor), picture, 6);
    let blank = assign(&keyed, 0, 4, None, picture, 6);
    history
        .apply(&mut arena, set(picture, blank, "Blank"))
        .unwrap();
    for at in [0, 4, 5] {
        let (edit, cel, frame) = cels::new_cel_with_frame(&arena, picture, folder, at).unwrap();
        assert_eq!(frame, at);
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(
            arena.get_by_id(cel).unwrap().class(),
            sue_model::class::LAYER
        );
        assert_eq!(seen(&arena, picture, frame, [1, 1]), [255; 3]);
        history.undo(&mut arena).unwrap();
    }
}

#[test]
fn duplicate_cel_reads_the_original_before_advancing_and_splits_holds() {
    let (mut arena, mut history, picture, folder) = animated(8, 8);
    let (edit, first) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    fill(&mut arena, first, [206, 30, 70, 255]);
    let (edit, second) = new_cel(&arena, picture, folder, 1).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(
        seen(&arena, picture, 1, [1, 1]),
        [255; 3],
        "new raster cels start clear"
    );
    fill(&mut arena, second, [19, 50, 242, 255]);
    let row = timeline(&arena, picture).unwrap();
    let later = assign(row, 0, 7, Some(first), picture, 8);
    history
        .apply(&mut arena, set(picture, later, "Reuse"))
        .unwrap();

    let (edit, copy, frame) = cels::duplicate_cel(&arena, picture, folder, 0).unwrap();
    assert_eq!(frame, 2);
    undo_pair(&mut arena, &mut history, edit);
    assert_ne!(copy, first);
    assert_eq!(seen(&arena, picture, 1, [1, 1]), [19, 50, 242]);
    assert_eq!(seen(&arena, picture, 2, [1, 1]), [206, 30, 70]);
    assert_eq!(arena.get_by_id(copy).unwrap().name(), "2a");
    fill(&mut arena, copy, [40, 210, 160, 255]);
    let (edit, in_hold, frame) = cels::duplicate_cel(&arena, picture, folder, 5).unwrap();
    assert_eq!(frame, 5);
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(seen(&arena, picture, 5, [1, 1]), [40, 210, 160]);
    fill(&mut arena, in_hold, [22, 31, 48, 255]);
    assert_eq!(seen(&arena, picture, 4, [1, 1]), [40, 210, 160]);
    assert_eq!(seen(&arena, picture, 6, [1, 1]), [22, 31, 48]);
    for f in [0, 7] {
        assert_eq!(seen(&arena, picture, f, [1, 1]), [206, 30, 70]);
    }
    let sequence = timeline(&arena, picture).unwrap();
    assert_eq!(
        keys(&sequence.tracks[0], sequence.rate),
        [
            (0, Some(first)),
            (1, Some(second)),
            (2, Some(copy)),
            (5, Some(in_hold)),
            (7, Some(first))
        ]
    );
    assert!(cels::duplicate_cel(&arena, picture, folder, 7).is_err());
}

#[test]
fn duplicate_cel_preserves_folder_art_and_gives_it_its_own_mask() {
    use crate::doc;
    let (mut arena, mut history, picture, folder) = animated(8, 6);
    let (edit, ink) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, cel) = doc::new_folder(&arena, picture, Some(ink), true);
    history.apply(&mut arena, edit).unwrap();
    let (edit, inner) = doc::new_folder(&arena, picture, Some(ink), false);
    history.apply(&mut arena, edit).unwrap();
    let (spawn, shade) =
        doc::add_raster_layer(&arena, picture, Some(inner), "Shade".into(), None).unwrap();
    history
        .apply(&mut arena, Edit::new("Shade").then(spawn))
        .unwrap();
    fill(&mut arena, ink, [51, 90, 140, 255]);
    fill(&mut arena, shade, [132, 40, 20, 255]);
    let (edit, mask) = doc::new_mask(&arena, shade, |x, _| if x < 4 { 1. } else { 0. }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let row = timeline(&arena, picture).unwrap();
    let sequence = assign(row, 0, 0, Some(cel), picture, 6);
    history
        .apply(&mut arena, set(picture, sequence, "Specify"))
        .unwrap();
    let (edit, copy, frame) = cels::duplicate_cel(&arena, picture, folder, 2).unwrap();
    assert_eq!(frame, 2);
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(cel_folder(&arena, copy), Some(folder));
    let copies = doc::members(&arena, picture, copy);
    assert_eq!(copies.len(), 3);
    let copied = *copies
        .iter()
        .find(|&&id| arena.get_by_id(id).unwrap().name() == "Shade")
        .unwrap();
    assert_ne!(copied, shade);
    assert_ne!(doc::mask_of(&arena, copied).unwrap(), mask);
    let sub = doc::folder_of(&arena, copied).unwrap();
    assert_ne!(sub, inner);
    assert_eq!(doc::folder_of(&arena, sub), Some(copy));
    for f in [0, 2] {
        assert_eq!(seen(&arena, picture, f, [1, 1]), [132, 40, 20]);
        assert_eq!(seen(&arena, picture, f, [6, 1]), [51, 90, 140]);
    }
    fill(&mut arena, copied, [110, 160, 210, 255]);
    assert_eq!(seen(&arena, picture, 2, [1, 1]), [110, 160, 210]);
    assert_eq!(seen(&arena, picture, 0, [1, 1]), [132, 40, 20]);
}

#[test]
fn duplicate_cel_respects_blank_frames_and_track_locks() {
    let (mut arena, mut history, picture, folder) = animated(4, 5);
    let (edit, _) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let row = timeline(&arena, picture).unwrap();
    let blank = assign(row, 0, 2, None, picture, 5);
    history
        .apply(&mut arena, set(picture, blank.clone(), "Blank"))
        .unwrap();
    for frame in [2, 3] {
        assert!(cels::duplicate_cel(&arena, picture, folder, frame).is_err());
    }
    let mut locked = blank;
    locked.tracks[0].locked = true;
    history
        .apply(&mut arena, set(picture, locked, "Lock"))
        .unwrap();
    assert!(cels::duplicate_cel(&arena, picture, folder, 1).is_err());
}

#[test]
fn a_renamed_layer_track_steps_aside_inside_a_folder_cel() {
    let (mut arena, mut history, picture, folder) = animated(4, 6);
    let layer = crate::doc::layers(&arena, picture)
        .into_iter()
        .find(|info| info.kind == sue_model::picture::LayerKind::Raster)
        .unwrap()
        .id;
    let edit = setup::give_every_layer_a_track(&arena, picture).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, first) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, cel) = crate::doc::new_folder(&arena, picture, Some(first), true);
    history.apply(&mut arena, edit).unwrap();
    let sequence = timeline(&arena, picture).unwrap();
    let row = setup::track_of_layer(sequence, layer).unwrap();
    let keyed = assign(sequence, 0, 0, Some(cel), picture, 6);
    let short = editing::set_last_displayed(&keyed, row, 1, 6, picture).unwrap();
    history
        .apply(&mut arena, set(picture, short, "Trim"))
        .unwrap();
    undo_pair(
        &mut arena,
        &mut history,
        Edit::new("Rename").then(sue_core::txn::Rename::new(layer, "LO_Template")),
    );
    let sequence = timeline(&arena, picture).unwrap();
    assert_eq!(track_name(&arena, &sequence.tracks[row]), "LO_Template");
    let hidden = |arena: &Arena| {
        frame_view(arena, picture, 4, None, None)
            .unwrap()
            .hidden
            .contains(&layer)
    };
    assert!(hidden(&arena));
    let edit = drop_layer(&arena, picture, layer, cel).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert!(!setup::standalone_layer(&arena, layer));
    assert_eq!(
        track_for_layer(&arena, timeline(&arena, picture).unwrap(), layer),
        Some(0)
    );
    assert!(!hidden(&arena), "the cel governs visibility");
    let edit = set_folder(&arena, layer, None).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert!(setup::standalone_layer(&arena, layer));
    assert_eq!(
        track_for_layer(&arena, timeline(&arena, picture).unwrap(), layer),
        None
    );
    assert!(
        hidden(&arena),
        "the standalone clip keeps its original trim"
    );
}

#[test]
fn a_folder_cel_shows_on_its_frames_only_and_as_a_whole() {
    let (mut arena, mut history, picture, folder) = animated(8, 6);
    // A plain cel on frame 0, a folder cel of two layers on frame 3.
    let (edit, plain) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    fill(&mut arena, plain, [255, 0, 0, 255]);
    let (made, cel) = crate::doc::new_folder(&arena, picture, Some(plain), false);
    history.apply(&mut arena, made).unwrap();
    assert_eq!(
        cel_folder(&arena, cel),
        Some(folder),
        "a folder in an animation folder is a cel"
    );
    let (spawn, line) =
        crate::doc::add_raster_layer(&arena, picture, Some(cel), "Line".into(), None).unwrap();
    history
        .apply(&mut arena, Edit::new("Line").then(spawn))
        .unwrap();
    let (spawn, color) =
        crate::doc::add_raster_layer(&arena, picture, Some(cel), "Color".into(), None).unwrap();
    history
        .apply(&mut arena, Edit::new("Color").then(spawn))
        .unwrap();
    assert_eq!(crate::doc::folder_of(&arena, line), Some(cel));
    square(&mut arena, line, [0, 0, 4, 8], [0, 0, 255, 255]);
    square(&mut arena, color, [4, 0, 8, 8], [0, 255, 0, 255]);
    assert_eq!(
        cels(&arena, picture, folder),
        vec![plain, cel],
        "listed with the cels"
    );
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let shown = assign(&sequence, 0, 3, Some(cel), picture, 6);
    history
        .apply(&mut arena, set(picture, shown, "Specify cels"))
        .unwrap();
    for frame in 0..3 {
        assert_eq!(
            seen(&arena, picture, frame, [1, 1]),
            [255, 0, 0],
            "frame {frame}: the plain cel"
        );
        assert_eq!(seen(&arena, picture, frame, [6, 1]), [255, 0, 0]);
    }
    for frame in 3..6 {
        assert_eq!(
            seen(&arena, picture, frame, [1, 1]),
            [0, 0, 255],
            "frame {frame}: the folder cel"
        );
        assert_eq!(seen(&arena, picture, frame, [6, 1]), [0, 255, 0]);
    }
    // Onion skin shows the folder cel faintly as a whole on frame 0.
    let onion = Onion {
        before: 0,
        after: 1,
        mode: 0,
        opacity: Some((0.5, 0.0)),
        ..Onion::default()
    };
    let view = frame_view(&arena, picture, 0, Some(&onion), None).unwrap();
    for layer in [line, color] {
        assert!(view.hidden.contains(&layer) && view.onion.iter().any(|skin| skin.cel == layer));
    }
}

#[test]
fn onion_skin_shows_a_folder_inside_a_folder_cel() {
    let (mut arena, mut history, picture, folder) = animated(8, 6);
    // An empty cel on frame 0; on frame 3 a folder cel holding a Normal
    // folder that holds a blue layer.
    let (edit, plain) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (made, cel) = crate::doc::new_folder(&arena, picture, Some(plain), false);
    history.apply(&mut arena, made).unwrap();
    let (spawn, inside) =
        crate::doc::add_raster_layer(&arena, picture, Some(cel), "Inner".into(), None).unwrap();
    history
        .apply(&mut arena, Edit::new("Inner").then(spawn))
        .unwrap();
    let (made, inner) = crate::doc::new_folder(&arena, picture, Some(inside), true);
    history.apply(&mut arena, made).unwrap();
    history
        .apply(
            &mut arena,
            Edit::new("Normal").then(sue_core::txn::SetProperty::new(
                inner,
                sue_model::picture::BLEND,
                "normal",
            )),
        )
        .unwrap();
    assert_eq!(crate::doc::folder_of(&arena, inside), Some(inner));
    assert_eq!(crate::doc::folder_of(&arena, inner), Some(cel));
    fill(&mut arena, inside, [0, 0, 255, 255]);
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let shown = assign(&sequence, 0, 3, Some(cel), picture, 6);
    history
        .apply(&mut arena, set(picture, shown, "Specify cels"))
        .unwrap();
    assert_eq!(seen(&arena, picture, 0, [1, 1]), [255, 255, 255]);
    assert_eq!(seen(&arena, picture, 3, [1, 1]), [0, 0, 255]);
    let onion = Onion {
        before: 0,
        after: 3,
        mode: 0,
        opacity: Some((0.5, 0.0)),
        ..Onion::default()
    };
    // The frame view, and the cels' own view as the canvas takes it.
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    for view in [
        frame_view(&arena, picture, 0, Some(&onion), None).unwrap(),
        view_in(&arena, picture, &sequence, 0, Some(&onion)),
    ] {
        assert!(!view.hidden.contains(&inner), "the inner folder stays");
        let flat = flatten_view(
            &arena,
            picture,
            RenderOptions {
                paper: true,
                drafts: false,
            },
            Some(&view),
        )
        .unwrap();
        let pixel = &flat.bytes().unwrap()[(8 + 1) * 4..(8 + 1) * 4 + 3];
        assert_ne!(
            pixel,
            [255, 255, 255],
            "the folder cel's inner folder shows faintly"
        );
    }
}

#[test]
fn a_new_cel_after_a_folder_cel_copies_its_folders_and_layers_empty() {
    let (mut arena, mut history, picture, folder) = animated(8, 6);
    let (edit, first) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    // Make the first cel a folder cel: a folder holding "Line" and an
    // inner folder holding "Shade".
    let (made, cel) = crate::doc::new_folder(&arena, picture, Some(first), true);
    history.apply(&mut arena, made).unwrap();
    history
        .apply(
            &mut arena,
            Edit::new("Name").then(sue_core::txn::Rename::new(first, "Line")),
        )
        .unwrap();
    let (made, inner) = crate::doc::new_folder(&arena, picture, Some(first), false);
    history.apply(&mut arena, made).unwrap();
    let (spawn, shade) =
        crate::doc::add_raster_layer(&arena, picture, Some(inner), "Shade".into(), None).unwrap();
    history
        .apply(&mut arena, Edit::new("Shade").then(spawn))
        .unwrap();
    fill(&mut arena, first, [9, 9, 9, 255]);
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let keyed = assign(&sequence, 0, 0, Some(cel), picture, 6);
    history
        .apply(&mut arena, set(picture, keyed, "Specify cels"))
        .unwrap();
    assert_eq!(crate::doc::folder_of(&arena, shade), Some(inner));

    let (edit, copy) = new_cel(&arena, picture, folder, 2).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert!(crate::doc::is_folder(&arena, copy), "a folder cel too");
    assert_eq!(cel_folder(&arena, copy), Some(folder));
    assert_eq!(arena.get_by_id(copy).unwrap().name(), "2");
    let names: Vec<(String, bool)> = crate::doc::members(&arena, picture, copy)
        .into_iter()
        .map(|id| {
            let empty = crate::doc::raster(&arena, id)
                .is_none_or(|raster| raster.bytes().unwrap().iter().all(|byte| *byte == 0));
            (arena.get_by_id(id).unwrap().name().to_owned(), empty)
        })
        .collect();
    let mut original: Vec<String> = crate::doc::members(&arena, picture, cel)
        .into_iter()
        .map(|id| arena.get_by_id(id).unwrap().name().to_owned())
        .collect();
    let mut copied: Vec<String> = names.iter().map(|(name, _)| name.clone()).collect();
    original.sort();
    copied.sort();
    assert_eq!(copied, original, "the same structure");
    assert!(names.iter().all(|(_, empty)| *empty), "nothing drawn");
    let sequence = super::timeline(&arena, picture).unwrap();
    assert_eq!(cel_at(&sequence.tracks[0], sequence.rate, 2), Some(copy));
}

#[test]
fn a_cel_made_between_two_is_named_after_the_one_before_and_sits_above_it() {
    let (mut arena, mut history, picture, folder) = animated(4, 8);
    let (edit, one) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, two) = new_cel(&arena, picture, folder, 4).unwrap();
    history.apply(&mut arena, edit).unwrap();
    // At frame 2, between 1 and 2.
    let (edit, between) = new_cel(&arena, picture, folder, 2).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(arena.get_by_id(between).unwrap().name(), "1a");
    assert_eq!(
        cels(&arena, picture, folder),
        vec![one, between, two],
        "right above 1"
    );
    // Again between 1a and 2: 1b.
    let (edit, next) = new_cel(&arena, picture, folder, 3).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(arena.get_by_id(next).unwrap().name(), "1b");
    let taken: std::collections::HashSet<String> = ["1a".to_owned()].into();
    assert_eq!(cels::in_between_name("1", &taken), "1b");
    assert_eq!(cels::in_between_name("Walk", &taken), "Walka");

    // Rename in timeline order: 1, 1a, 1b, 2 become 1, 2, 3, 4.
    let edit = rename_in_timeline_order(&arena, picture, folder).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let name = |id: EntityId| arena.get_by_id(id).unwrap().name().to_owned();
    assert_eq!(
        [name(one), name(between), name(next), name(two)],
        ["1", "2", "3", "4"]
    );
    assert!(
        rename_in_timeline_order(&arena, picture, folder).is_none(),
        "in order already"
    );
    // In layer order (bottom up): 1, 1a, 2, 1b... the stack is one,
    // between, next, two, so the names are the same here.
    assert!(rename_in_layer_order(&arena, picture, folder).is_none());
    let first = cels::first_frame_of(super::timeline(&arena, picture).unwrap(), 0, next);
    assert_eq!(first, Some(3));
}

#[test]
fn a_tween_renders_the_expected_place_at_the_middle_frame_for_each_ease() {
    for (ease, expected) in [(Ease::Hold, 0), (Ease::Linear, 8), (Ease::Smooth, 8)] {
        let mut arena = Arena::new();
        let (mut made, picture) = create(&NewPicture {
            width: 32,
            height: 8,
            paper: Some(Color::srgb8(255, 255, 255)),
            ..NewPicture::default()
        })
        .unwrap();
        made.apply(&mut arena).unwrap();
        let mut timeline =
            setup::create_timeline(&arena, picture, 10, 9, &Settings::named("Timeline 1"));
        timeline.apply(&mut arena).unwrap();
        let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
        // A black bar two pixels wide at the left.
        square(&mut arena, layer, [0, 0, 2, 8], [0, 0, 0, 255]);
        let rate = super::timeline(&arena, picture).unwrap().rate;
        let at = |frame: i64| Time::from_frames(frame, rate);
        let mut history = UndoStack::new();
        let first = motion::key(&arena, layer, at(0), &[(motion::POSITION_X, 0.0)], ease);
        undo_pair(&mut arena, &mut history, first);
        let second = motion::key(&arena, layer, at(8), &[(motion::POSITION_X, 16.0)], ease);
        undo_pair(&mut arena, &mut history, second);
        // At frame 4 the bar is at `expected`.
        assert_eq!(
            seen(&arena, picture, 4, [expected, 4]),
            [0, 0, 0],
            "{ease:?}"
        );
        assert_eq!(
            seen(&arena, picture, 4, [expected + 1, 4]),
            [0, 0, 0],
            "{ease:?}"
        );
        let gone = if expected == 0 { 8 } else { 0 };
        assert_eq!(
            seen(&arena, picture, 4, [gone, 4]),
            [255, 255, 255],
            "{ease:?}"
        );
        // The ends are where the keys put them, whatever the ease.
        assert_eq!(seen(&arena, picture, 8, [16, 4]), [0, 0, 0], "{ease:?}");
    }
}

#[test]
fn keyed_opacity_fades_a_layer_through_its_folder() {
    let mut arena = Arena::new();
    let (mut made, picture) = create(&NewPicture {
        width: 4,
        height: 4,
        paper: Some(Color::srgb8(255, 255, 255)),
        ..NewPicture::default()
    })
    .unwrap();
    made.apply(&mut arena).unwrap();
    let mut timeline =
        setup::create_timeline(&arena, picture, 10, 11, &Settings::named("Timeline 1"));
    timeline.apply(&mut arena).unwrap();
    let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
    fill(&mut arena, layer, [0, 0, 0, 255]);
    let (mut folder_made, folder) = crate::doc::new_folder(&arena, picture, Some(layer), true);
    folder_made.apply(&mut arena).unwrap();
    let rate = super::timeline(&arena, picture).unwrap().rate;
    let at = |frame: i64| Time::from_frames(frame, rate);
    for (frame, opacity) in [(0, 1.0), (10, 0.0)] {
        let mut edit = motion::key(
            &arena,
            folder,
            at(frame),
            &[(motion::OPACITY, opacity)],
            Ease::Linear,
        );
        edit.apply(&mut arena).unwrap();
    }
    let gray = seen(&arena, picture, 5, [1, 1])[0];
    assert!((126..=129).contains(&gray), "half way: {gray}");
    assert_eq!(seen(&arena, picture, 0, [1, 1]), [0, 0, 0]);
}

#[test]
fn layers_hide_outside_their_clips_and_clips_trim_split_and_merge() {
    let mut arena = Arena::new();
    let (mut made, picture) = create(&NewPicture {
        width: 4,
        height: 4,
        paper: Some(Color::srgb8(255, 255, 255)),
        ..NewPicture::default()
    })
    .unwrap();
    made.apply(&mut arena).unwrap();
    let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
    fill(&mut arena, layer, [0, 0, 0, 255]);
    let mut history = UndoStack::new();
    let edit = setup::create_timeline(&arena, picture, 12, 8, &Settings::named("Timeline 1"));
    undo_pair(&mut arena, &mut history, edit);
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    assert!(
        folders(&sequence).is_empty(),
        "New timeline makes no animation folder"
    );
    assert_eq!(
        setup::layer_tracks(&sequence).len(),
        2,
        "the layer and the paper"
    );
    let track = setup::track_of_layer(&sequence, layer).unwrap();
    // The clip from frame 2 on: hidden before.
    let trimmed = editing::set_first_displayed(&sequence, track, 2, 8, picture).unwrap();
    undo_pair(
        &mut arena,
        &mut history,
        set(picture, trimmed, "First displayed frame"),
    );
    assert_eq!(seen(&arena, picture, 1, [0, 0]), [255, 255, 255]);
    assert_eq!(seen(&arena, picture, 2, [0, 0]), [0, 0, 0]);
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let ended = editing::set_last_displayed(&sequence, track, 5, 8, picture).unwrap();
    assert_eq!(setup::off_clip(&ended, 6), vec![layer]);
    let split = editing::split_clip(&ended, track, 4, 8).unwrap();
    assert_eq!(split.tracks[track].clips().len(), 2);
    assert_eq!(setup::off_clip(&split, 4), Vec::<EntityId>::new());
    let merged = editing::merge_clips(&split, track, 2, 6, 8, picture).unwrap();
    assert_eq!(merged.tracks[track].clips(), ended.tracks[track].clips());
    // A second timeline, then back to the first; undo each.
    let mut settings = Settings::named("Timeline 2");
    settings.scene = 3;
    settings.shot = 7;
    let edit = setup::create_timeline(&arena, picture, 24, 4, &settings);
    undo_pair(&mut arena, &mut history, edit);
    let names: Vec<String> = setup::timelines(&arena, picture)
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["Timeline 1", "Timeline 2"]);
    assert_eq!(Settings::of(&arena, picture).scene, 3);
    assert_eq!(length(&arena, picture), 4);
    let aside = setup::timelines(&arena, picture)[0].aside.unwrap();
    let edit = setup::switch_timeline(&arena, picture, aside).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(length(&arena, picture), 8);
    assert_eq!(Settings::of(&arena, picture).name, "Timeline 1");
    let names: Vec<String> = setup::timelines(&arena, picture)
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(
        names,
        ["Timeline 1", "Timeline 2"],
        "the picker keeps its order"
    );
    assert_eq!(
        seen(&arena, picture, 1, [0, 0]),
        [255, 255, 255],
        "its clip came back"
    );
}

#[test]
fn timeline_settings_labels_playback_and_output_frame_keep_and_undo() {
    let (mut arena, mut history, picture, _) = animated(4, 24);
    let mut settings = Settings::of(&arena, picture);
    assert_eq!(settings.range(24), (0, 23));
    settings.name = "Walk".into();
    settings.division = 8;
    settings.start = 2;
    settings.end = Some(20);
    undo_pair(&mut arena, &mut history, settings.apply(picture));
    assert_eq!(Settings::of(&arena, picture), settings);
    assert_eq!(
        Settings::of(&arena, picture).range(12),
        (2, 11),
        "kept inside the timeline"
    );
    // Labels.
    let edit = setup::set_label(&arena, picture, 6, Some("Jump")).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let edit = setup::set_label(&arena, picture, 1, Some("Start: run")).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let names: Vec<(u32, String)> = setup::labels(&arena, picture)
        .into_iter()
        .map(|label| (label.frame, label.name))
        .collect();
    assert_eq!(
        names,
        [(1, "Start: run".to_owned()), (6, "Jump".to_owned())]
    );
    let edit = setup::set_label(&arena, picture, 6, None).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert!(
        setup::set_label(&arena, picture, 6, None).is_none(),
        "no label there"
    );
    // Playback settings.
    assert_eq!(Playback::of(&arena, picture), Playback::default());
    let playback = Playback {
        real_time: false,
        render_first: true,
        prefer_quality: true,
        preview_divisor: 4,
        render_camera: false,
    };
    undo_pair(&mut arena, &mut history, playback.apply(picture));
    assert_eq!(Playback::of(&arena, picture), playback);
    for bad in ["0", "3", "-1", "4294967296", ""] {
        assert_eq!(
            Playback::from_text(&format!("preview_divisor={bad}")).preview_divisor,
            1
        );
    }
    assert_eq!(
        Playback::from_text("render_first=1,preview_divisor=2").preview_divisor,
        2
    );
    assert_eq!(
        Playback::from_text("camera=0,later=1"),
        Playback {
            render_camera: false,
            ..Playback::default()
        }
    );
    // The output frame.
    let frame = OutputFrame {
        size: [1920, 1080],
        blank: [10, 20, 30, 40],
        title_safe: true,
        overflow: None,
    };
    assert_eq!(frame.canvas_size(), [1990, 1110]);
    assert_eq!(frame.rect(), [30, 10, 1920, 1080]);
    let wide = OutputFrame {
        overflow: Some(Overflow {
            size: [2334, 1658],
            anchor: 4,
            offset: [0, 8],
        }),
        ..frame
    };
    assert_eq!(wide.canvas_size(), [2334, 1658]);
    assert_eq!(wide.rect(), [207, 297, 1920, 1080]);
    for frame in [frame, wide, OutputFrame::filling([640, 480])] {
        assert_eq!(OutputFrame::from_text(&frame.to_text()), Some(frame));
    }
    undo_pair(&mut arena, &mut history, wide.apply(picture));
    assert_eq!(OutputFrame::of(&arena, picture), Some(wide));
    // All of it saves with the picture.
    let mut file = sue_core::SueFile::new();
    file.set_arena(&arena);
    let loaded = sue_core::SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(Settings::of(&loaded, picture), settings);
    assert_eq!(Playback::of(&loaded, picture), playback);
    assert_eq!(OutputFrame::of(&loaded, picture), Some(wide));
    assert_eq!(
        setup::labels(&loaded, picture),
        setup::labels(&arena, picture)
    );
}

#[test]
fn timeline_edits_undo_exactly() {
    let (mut arena, mut history, picture, folder) = animated(4, 8);
    let mut made = Vec::new();
    for frame in [0, 2, 4] {
        let (edit, cel) = new_cel(&arena, picture, folder, frame).unwrap();
        history.apply(&mut arena, edit).unwrap();
        made.push(cel);
    }
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let picked = Selection::dragged(vec![0], 2, 3);
    // Cut, paste, move: each a timeline the picture is set to.
    let (cut, clipboard) = editing::cut(&sequence, &picked, 8, picture);
    undo_pair(&mut arena, &mut history, set(picture, cut, "Cut"));
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let (pasted, _) = editing::paste(&sequence, &clipboard, &[0], 6, 8, picture, |track, cel| {
        may_show(&arena, &sequence, track, cel)
    });
    undo_pair(&mut arena, &mut history, set(picture, pasted, "Paste"));
    let sequence = super::timeline(&arena, picture).unwrap();
    assert_eq!(
        cel_at(&sequence.tracks[0], sequence.rate, 6),
        Some(made[1]),
        "the same cel again"
    );
    assert_eq!(cels(&arena, picture, folder).len(), 3, "no new layer");
    // Insert two frames on the folder's track only: the timeline keeps
    // its length; then on every track, with a layer's keyframes.
    let layer = crate::doc::layers(&arena, picture)[1].id;
    let rate = super::timeline(&arena, picture).unwrap().rate;
    let at = |frame: i64| Time::from_frames(frame, rate);
    let key = motion::key(
        &arena,
        layer,
        at(5),
        &[(motion::ROTATION, 10.0)],
        Ease::Linear,
    );
    history.apply(&mut arena, key).unwrap();
    let edit = editing::insert_frames(&arena, picture, 1, 2, Some(&[0])).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(length(&arena, picture), 8);
    assert_eq!(
        motion::key_times(&arena, layer),
        vec![at(5)],
        "not on a picked track"
    );
    let edit = editing::insert_frames(&arena, picture, 1, 2, None).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(length(&arena, picture), 10);
    assert_eq!(motion::key_times(&arena, layer), vec![at(7)]);
    let edit = editing::insert_frames(&arena, picture, 1, -2, None).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(length(&arena, picture), 8);
    // A track label and a volume, each a timeline set.
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let labelled = editing::with_track_label(&sequence, 0, 3, Some(editing::TrackLabel::InBetween));
    undo_pair(
        &mut arena,
        &mut history,
        set(picture, labelled, "Track label"),
    );
}

#[test]
fn audio_clips_play_at_their_volume() {
    let (mut arena, mut history, picture, _) = animated(4, 24);
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let tone = sue_core::PCMFloat1D::new(MIX_RATE, 1, vec![0.4; MIX_RATE as usize]).unwrap();
    let (edit, _) = add_audio(picture, &sequence, "Tone", tone, 0);
    history.apply(&mut arena, edit).unwrap();
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let track = audio_tracks(&sequence)[0];
    let quiet = with_volume(&sequence, track, 0.5);
    undo_pair(
        &mut arena,
        &mut history,
        set(picture, quiet.clone(), "Volume"),
    );
    let mixed = mix(&arena, &quiet).unwrap();
    assert!((mixed.samples()[1000] - 0.2).abs() < 1e-4, "half as loud");
    assert_eq!(
        with_volume(&quiet, track, 1.0),
        sequence,
        "1 leaves no property"
    );
    // Scrubbing at frame 2 hears one frame of it.
    let heard = scrub(&arena, &quiet, 2).unwrap();
    assert_eq!(heard.frames(), (MIX_RATE / 10) as usize);
    let from = (MIX_RATE / 5) as usize * 2;
    assert_eq!(
        heard.samples(),
        &mixed.samples()[from..from + heard.samples().len()],
        "the same samples the whole mix has there"
    );
    assert!(scrub(&arena, &quiet, 20).is_none(), "the tone is over");
}

#[test]
fn onion_settings_read_and_write_the_same() {
    // As Sue writes them, and the defaults.
    let old = "2,3,1,ff0080,0080ff,1,0.6,0.2";
    let onion = Onion::from_text(old).unwrap();
    assert_eq!(
        onion,
        Onion {
            before: 2,
            after: 3,
            mode: 1,
            before_color: [255, 0, 128],
            after_color: [0, 128, 255],
            opacity: Some((0.6, 0.2)),
        }
    );
    assert_eq!(onion.to_text(), old, "written back the same");
    assert_eq!(Onion::MODES, ["Color", "Half color", "Monochrome"]);
    let default = Onion::default();
    assert_eq!((default.before, default.after, default.mode), (1, 1, 2));
    assert_eq!(
        (default.before_color, default.after_color),
        ([0, 0, 255], [0, 255, 0])
    );
}

#[test]
fn every_layer_gets_a_track_once_and_new_folders_are_named_folder_n() {
    let (mut arena, mut history, picture, folder) = animated(4, 6);
    assert_eq!(arena.get_by_id(folder).unwrap().name(), "Folder 1");
    let (edit, second, _) = add_folder(&arena, picture, None);
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(arena.get_by_id(second).unwrap().name(), "Folder 2");
    let edit = setup::give_every_layer_a_track(&arena, picture).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert!(
        setup::give_every_layer_a_track(&arena, picture).is_none(),
        "once is enough"
    );
    let sequence = super::timeline(&arena, picture).unwrap();
    for info in crate::doc::layers(&arena, picture) {
        let has = setup::track_of_layer(sequence, info.id).is_some()
            || track_of(sequence, info.id).is_some();
        assert!(has, "{} has a track", info.name);
    }
    let rate = Rate::new(10, 1);
    assert_eq!(sequence.rate, rate);
}

/// A sheet of animation frames for a person to look at: a row each, a
/// frame each column, every pixel shown as a 3 by 3 block.
#[test]
#[ignore = "writes a picture for a person to look at"]
fn animation_sheet() {
    const SIDE: u32 = 40;
    const FRAMES: u32 = 9;
    const ZOOM: u32 = 3;
    let fresh = || {
        let mut arena = Arena::new();
        let (mut made, picture) = create(&NewPicture {
            width: SIDE,
            height: SIDE,
            paper: Some(Color::srgb8(255, 255, 255)),
            ..NewPicture::default()
        })
        .unwrap();
        made.apply(&mut arena).unwrap();
        let mut timeline =
            setup::create_timeline(&arena, picture, 8, FRAMES, &Settings::named("Timeline 1"));
        timeline.apply(&mut arena).unwrap();
        let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
        (arena, picture, layer)
    };
    let mut rows: Vec<Vec<Vec<u8>>> = Vec::new();
    let frames = |arena: &Arena, picture: EntityId, onion: Option<&Onion>| {
        (0..FRAMES)
            .map(|frame| {
                let view = frame_view(arena, picture, frame, onion, None).unwrap();
                let options = RenderOptions {
                    paper: true,
                    drafts: false,
                };
                flatten_view(arena, picture, options, Some(&view))
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .to_vec()
            })
            .collect::<Vec<_>>()
    };
    // Rows 1 to 3: a square moved across and turned by two keys, Hold,
    // Linear and Smooth.
    for ease in [Ease::Hold, Ease::Linear, Ease::Smooth] {
        let (mut arena, picture, layer) = fresh();
        square(&mut arena, layer, [4, 14, 16, 26], [20, 20, 20, 255]);
        let rate = super::timeline(&arena, picture).unwrap().rate;
        for (frame, x, turn) in [(0, 0.0, 0.0), (8, 20.0, 90.0)] {
            let mut key = motion::key(
                &arena,
                layer,
                Time::from_frames(frame, rate),
                &[
                    (motion::POSITION_X, x),
                    (motion::ROTATION, turn),
                    (motion::CENTER_X, 10.0),
                    (motion::CENTER_Y, 20.0),
                ],
                ease,
            );
            key.apply(&mut arena).unwrap();
        }
        rows.push(frames(&arena, picture, None));
    }
    // Row 4: an animation folder; a red cel on frames 0 to 2, a folder cel
    // (blue left half, green right half) from frame 3, a blank from 6.
    // Row 5: the same with onion skin (one before, one after).
    {
        let mut arena = Arena::new();
        let (mut made, picture) = create(&NewPicture {
            width: SIDE,
            height: SIDE,
            paper: Some(Color::srgb8(255, 255, 255)),
            ..NewPicture::default()
        })
        .unwrap();
        made.apply(&mut arena).unwrap();
        let mut timeline = new_timeline(&arena, picture, 8, FRAMES);
        timeline.apply(&mut arena).unwrap();
        let folder = track_folder(&super::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
        let (mut edit, plain) = new_cel(&arena, picture, folder, 0).unwrap();
        edit.apply(&mut arena).unwrap();
        square(&mut arena, plain, [8, 8, 32, 32], [220, 40, 40, 255]);
        let (mut made, cel) = crate::doc::new_folder(&arena, picture, Some(plain), false);
        made.apply(&mut arena).unwrap();
        for (name, rect, rgba) in [
            ("Line", [6, 12, 20, 28], [40, 60, 220, 255]),
            ("Color", [20, 12, 34, 28], [40, 180, 60, 255]),
        ] {
            let (spawn, layer) =
                crate::doc::add_raster_layer(&arena, picture, Some(cel), name.into(), None)
                    .unwrap();
            let mut spawn = Edit::new(name).then(spawn);
            spawn.apply(&mut arena).unwrap();
            square(&mut arena, layer, rect, rgba);
        }
        let sequence = super::timeline(&arena, picture).unwrap().clone();
        let sequence = assign(&sequence, 0, 3, Some(cel), picture, FRAMES);
        let sequence = assign(&sequence, 0, 6, None, picture, FRAMES);
        let mut keyed = set(picture, sequence, "Specify cels");
        keyed.apply(&mut arena).unwrap();
        rows.push(frames(&arena, picture, None));
        let onion = Onion {
            mode: 0,
            opacity: Some((0.4, 0.1)),
            ..Onion::default()
        };
        rows.push(frames(&arena, picture, Some(&onion)));
    }
    let gap = 6;
    let cell = SIDE * ZOOM;
    let width = FRAMES * (cell + gap) + gap;
    let height = rows.len() as u32 * (cell + gap) + gap;
    let mut sheet = vec![200_u8; (width * height * 4) as usize];
    for (row, frames) in rows.iter().enumerate() {
        for (column, pixels) in frames.iter().enumerate() {
            let (left, top) = (
                gap + column as u32 * (cell + gap),
                gap + row as u32 * (cell + gap),
            );
            for y in 0..cell {
                for x in 0..cell {
                    let from = (((y / ZOOM) * SIDE + x / ZOOM) * 4) as usize;
                    let to = (((top + y) * width + left + x) * 4) as usize;
                    sheet[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
                }
            }
        }
    }
    let png = sue_io::encode_png_rgba(width, height, &sheet).unwrap();
    let folder = std::env::var("SUE_SHOTS").expect("SUE_SHOTS names the folder to write in");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(std::path::Path::new(&folder).join("animation.png"), png).unwrap();
}

#[test]
fn a_light_table_entry_keeps_its_own_eye_opacity_and_mode_on_its_link() {
    let (mut arena, mut history, picture, folder) = animated(8, 6);
    let (edit, cel) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, other) = new_cel(&arena, picture, folder, 3).unwrap();
    history.apply(&mut arena, edit).unwrap();
    history.apply(&mut arena, register(cel, other)).unwrap();
    history
        .apply(&mut arena, register_general(picture, other))
        .unwrap();
    // A new entry shows whole, in the table's mode.
    assert_eq!(
        entry(&arena, cel, LIGHT_TABLE, other),
        LightEntry::default()
    );
    let order = |arena: &Arena| {
        arena
            .relations()
            .get(cel, LIGHT_TABLE, other)
            .map(|link| link.order)
    };
    let placed = order(&arena);
    let changed = LightEntry {
        shown: false,
        opacity: 0.25,
        mode: EntryMode::Tinted,
    };
    let edit = set_entry(&arena, cel, LIGHT_TABLE, other, changed).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(entry(&arena, cel, LIGHT_TABLE, other), changed);
    assert_eq!(order(&arena), placed, "it keeps its place on the table");
    // The general table's entry of the same layer is its own.
    assert_eq!(
        entry(&arena, picture, GENERAL_LIGHT_TABLE, other),
        LightEntry::default()
    );
    // Hidden, it is left out of what the table shows.
    assert!(traced_on(&arena, cel, LIGHT_TABLE, [8, 8]).is_empty());
    assert_eq!(
        traced_on(&arena, picture, GENERAL_LIGHT_TABLE, [8, 8]).len(),
        1
    );
    // Undo and redo are exact.
    history.undo(&mut arena).unwrap();
    assert_eq!(
        entry(&arena, cel, LIGHT_TABLE, other),
        LightEntry::default()
    );
    assert_eq!(order(&arena), placed);
    history.redo(&mut arena).unwrap();
    assert_eq!(entry(&arena, cel, LIGHT_TABLE, other), changed);
    // The same settings again change nothing; a layer not on the table
    // has none to change.
    assert!(set_entry(&arena, cel, LIGHT_TABLE, other, changed).is_none());
    assert!(set_entry(&arena, other, LIGHT_TABLE, cel, changed).is_none());
    // Shown at a quarter and tinted, the skin says so.
    let shown = LightEntry {
        shown: true,
        ..changed
    };
    let edit = set_entry(&arena, cel, LIGHT_TABLE, other, shown).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let traced = traced_on(&arena, cel, LIGHT_TABLE, [8, 8]);
    let view = FrameView::default().with_light_table(&traced, 0.5, None);
    let skin = view.onion.iter().find(|skin| skin.cel == other).unwrap();
    assert!((skin.opacity - 0.125).abs() < 1e-6);
    assert_eq!(skin.color, LIGHT_TABLE_TINT);
    assert!((skin.tint - 1.0).abs() < 1e-6);
    // In its own colors it is never tinted, whatever the table says.
    assert_eq!(EntryMode::Own.tint(Some([1.0, 0.0, 0.0])), None);
    assert_eq!(EntryMode::Table.tint(None), None);
    for mode in EntryMode::ALL {
        assert_eq!(EntryMode::from_name(mode.name()), mode);
    }
}

#[test]
fn reversing_a_light_table_keeps_each_entrys_eye_opacity_and_mode() {
    let (mut arena, mut history, picture, folder) = animated(8, 6);
    let (edit, cel) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, first) = new_cel(&arena, picture, folder, 2).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, second) = new_cel(&arena, picture, folder, 4).unwrap();
    history.apply(&mut arena, edit).unwrap();
    history.apply(&mut arena, register(cel, first)).unwrap();
    history.apply(&mut arena, register(cel, second)).unwrap();
    let faint = LightEntry {
        shown: false,
        opacity: 0.3,
        mode: EntryMode::Own,
    };
    let edit = set_entry(&arena, cel, LIGHT_TABLE, first, faint).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let before = light_table(&arena, cel);
    let edit = reversed(&arena, cel);
    undo_pair(&mut arena, &mut history, edit);
    let mut turned = before.clone();
    turned.reverse();
    assert_eq!(light_table(&arena, cel), turned, "turned round");
    assert_eq!(
        entry(&arena, cel, LIGHT_TABLE, first),
        faint,
        "settings kept"
    );
    assert_eq!(
        entry(&arena, cel, LIGHT_TABLE, second),
        LightEntry::default()
    );
    // Twice is the table as it was.
    let edit = reversed(&arena, cel);
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(light_table(&arena, cel), before);
    assert_eq!(entry(&arena, cel, LIGHT_TABLE, first), faint);
}

#[test]
fn a_cel_wrapped_in_a_folder_hands_the_folder_its_keys_and_keeps_the_track() {
    let (mut arena, mut history, picture, folder) = animated(8, 6);
    let (edit, first) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, second) = new_cel(&arena, picture, folder, 3).unwrap();
    history.apply(&mut arena, edit).unwrap();
    // The track hidden and locked: wrapping a cel keeps both.
    let mut sequence = super::timeline(&arena, picture).unwrap().clone();
    sequence.tracks[0].muted = true;
    sequence.tracks[0].locked = true;
    history
        .apply(&mut arena, set(picture, sequence, "Hide"))
        .unwrap();
    let (mut edit, wrapper) = crate::doc::new_folder(&arena, picture, Some(first), true);
    // Reads the arena before the folder exists, as Create Folder and
    // Insert Layer does.
    // An interactive request cannot wrap a locked drawing. Exercise the
    // underlying identity substitution separately to verify that metadata
    // survives even when a stored track is both muted and locked.
    assert!(cels::wrap_cel(&arena, picture, first, wrapper).is_none());
    edit = edit.then(cels::wrap_cels(&arena, picture, &[(first, wrapper)]).unwrap());
    undo_pair(&mut arena, &mut history, edit);
    let sequence = super::timeline(&arena, picture).unwrap();
    let track = &sequence.tracks[0];
    assert!(track.muted && track.locked, "the track as it was");
    assert_eq!(cel_at(track, sequence.rate, 0), Some(wrapper));
    assert_eq!(cel_at(track, sequence.rate, 3), Some(second));
    assert_eq!(arena.get_by_id(wrapper).unwrap().name(), "1");
    assert_eq!(crate::doc::folder_of(&arena, first), Some(wrapper));
    // A layer of no animation folder is no cel.
    assert!(cels::wrap_cel(&arena, picture, folder, wrapper).is_none());
}

#[test]
fn assign_multiple_cels_names_cels_to_come_and_create_all_supported_cels_makes_them() {
    let (mut arena, mut history, picture, folder) = animated(8, 12);
    let (edit, one) = new_cel(&arena, picture, folder, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    // "1-3" on twos from frame 0: cel 1 is the folder's, 2 and 3 are not
    // drawn yet.
    let names = editing::cel_list("1-3", &[]);
    assert_eq!(names, ["1", "2", "3"]);
    assert_eq!(
        editing::cel_list("b, a 4-2,x", &[]),
        ["b", "a", "4", "3", "2", "x"]
    );
    // A cel whose name holds a space stays one name.
    let known = ["Walk 2".to_owned()];
    assert_eq!(
        editing::cel_list("1, Walk 2, a b", &known),
        ["1", "Walk 2", "a", "b"]
    );
    let picks: Vec<editing::CelPick> = names
        .iter()
        .map(|name| {
            if name == "1" {
                editing::CelPick::Cel(one)
            } else {
                editing::CelPick::Wanted(name.clone())
            }
        })
        .collect();
    let sequence = super::timeline(&arena, picture).unwrap().clone();
    let assigned = editing::assign_many(&sequence, 0, (0, 2, 2), &picks, picture, 12);
    let rate = assigned.rate;
    assert_eq!(
        editing::wanted_cels(&assigned.tracks[0], rate),
        vec![
            (2, "2".to_owned()),
            (4, "3".to_owned()),
            (8, "2".to_owned()),
            (10, "3".to_owned())
        ]
    );
    assert_eq!(
        cel_at(&assigned.tracks[0], rate, 7),
        Some(one),
        "twice over"
    );
    assert_eq!(cel_at(&assigned.tracks[0], rate, 3), None, "not drawn yet");
    undo_pair(
        &mut arena,
        &mut history,
        Edit::new("Assign").then(sue_core::txn::SetExtension::set(picture, assigned)),
    );
    // Create All Supported Cels: cels 2 and 3, once each, on top of the
    // folder's cels, shown on every frame that named them.
    let edit = cels::create_supported_cels(&arena, picture)
        .unwrap()
        .unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let made = cels(&arena, picture, folder);
    let names: Vec<String> = made
        .iter()
        .map(|cel| arena.get_by_id(*cel).unwrap().name().to_owned())
        .collect();
    assert_eq!(made.len(), 3, "{names:?}");
    let sequence = super::timeline(&arena, picture).unwrap();
    let track = &sequence.tracks[0];
    let shown = |frame| {
        cel_at(track, rate, frame).map(|cel| arena.get_by_id(cel).unwrap().name().to_owned())
    };
    assert_eq!(
        (0..12).map(shown).collect::<Vec<_>>(),
        ["1", "1", "2", "2", "3", "3", "1", "1", "2", "2", "3", "3"]
            .map(|name| Some(name.to_owned()))
            .to_vec()
    );
    assert!(editing::wanted_cels(track, rate).is_empty());
    assert!(
        cels::create_supported_cels(&arena, picture)
            .unwrap()
            .is_none(),
        "nothing left to make"
    );
}

#[test]
fn long_timeline_seeks_all_100000_frames_and_draws_only_the_visible_holds() {
    let rate = Rate::FPS_29_97;
    let mut track = Track::new("Ink", CELS);
    let cels = [EntityId::new(), EntityId::new(), EntityId::new()];
    let expected = |key: usize| (key % 5 != 4).then_some(cels[key % 3]);
    for key in 0..50_000 {
        let start = Time::from_frames((2 * key) as i64, rate);
        let mut clip = Clip::new(cels[key % 3], start, Time::from_frames(2, rate));
        if expected(key).is_none() {
            clip.properties.set(BLANK, true);
            clip.properties.set(editing::WANTED_CEL, "Inbetween");
        }
        track.insert(clip);
    }
    for frame in 0..100_000 {
        assert_eq!(cel_at(&track, rate, frame), expected(frame as usize / 2));
    }
    let keys: Vec<_> = visible_keys(&track, rate, 99_991..100_000).collect();
    assert_eq!(keys.len(), 5);
    assert_eq!(keys[0], (99_990, expected(49_995), None));
    assert_eq!(keys[4], (99_998, None, Some("Inbetween")));
    assert_eq!(visible_keys(&track, rate, 99_991..99_992).len(), 1);
    assert_eq!(visible_keys(&track, rate, 99_992..99_994).len(), 1);
    assert_eq!(visible_keys(&track, rate, 99_993..99_993).len(), 0);

    // When keys coincide the last one wins, even if it is a blank.
    let start = Time::from_frames(99_996, rate);
    let mut blank = Clip::new(cels[0], start, Time::from_frames(1, rate));
    blank.properties.set(BLANK, true);
    track.insert(blank);
    assert_eq!(cel_at(&track, rate, 99_997), None);
    assert_eq!(
        visible_keys(&track, rate, 99_997..99_998).next(),
        Some((99_996, None, None))
    );
}
