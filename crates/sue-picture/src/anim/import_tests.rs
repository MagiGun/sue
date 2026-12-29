//! Keep the sequence small while exercising the actual import, timeline
//! and compositor, including the lifetime of each decoded raster.

use super::*;
use crate::composite::{RenderOptions, flatten_view};
use crate::doc::{NewPicture, create, layers, members};
use sue_core::{PixelFormat, RasterTile2D, ReversibleTransaction, UndoStack};

fn canvas() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut made, picture) = create(&NewPicture {
        width: 2,
        height: 2,
        paper: None,
        ..NewPicture::default()
    })
    .unwrap();
    made.apply(&mut arena).unwrap();
    (arena, picture)
}

fn color(index: u8) -> [u8; 4] {
    let channel = |bit: u8| if index & bit == 0 { 0 } else { 255 };
    [channel(1), channel(2), channel(4), 255]
}

fn frame(index: u8) -> RasterTile2D {
    RasterTile2D::from_bytes(2, 2, PixelFormat::Rgba8, color(index).repeat(4)).unwrap()
}

const HOLD: SequenceTiming = SequenceTiming {
    new_fps: 24.0,
    hold_identical: true,
    retained_bytes: None,
};

#[test]
fn movie_import_uses_the_exact_clock_once_and_preserves_existing_timing() {
    for rate in [
        Rate::FPS_23_976,
        Rate::FPS_29_97,
        Rate::FPS_59_94,
        Rate::new(2997, 100),
        Rate::new(25, 2),
        Rate::FPS_24,
    ] {
        let (mut arena, picture) = canvas();
        let frames = [frame(1), frame(2), frame(3)];
        let (edit, row) =
            import_frames_at_rate(&arena, picture, None, "Clip", &frames, rate).unwrap();
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        let initial = timeline(&arena, picture).unwrap().clone();
        assert_eq!(initial.rate, rate);
        assert_eq!(length(&arena, picture), 3);
        for (i, clip) in initial.tracks[row].clips().iter().enumerate() {
            assert_eq!(clip.start, Time::from_frames(i as i64, rate));
            assert_eq!(clip.end(), Time::from_frames(i as i64 + 1, rate));
        }
        let (second, _) =
            import_frames_at_rate(&arena, picture, None, "Other", &frames, Rate::FPS_50).unwrap();
        history.apply(&mut arena, second).unwrap();
        let imported = timeline(&arena, picture).unwrap();
        assert_eq!(imported.rate, rate);
        assert_eq!(imported.tracks[row], initial.tracks[row]);
        history.undo(&mut arena).unwrap();
        assert_eq!(timeline(&arena, picture), Some(&initial));
        history.undo(&mut arena).unwrap();
        assert!(timeline(&arena, picture).is_none());
        history.redo(&mut arena).unwrap();
        assert_eq!(timeline(&arena, picture), Some(&initial));
    }
}

#[test]
fn decimal_movie_callers_and_held_sequences_keep_fractional_rates() {
    for (fps, expected) in [
        (23.976, Rate::FPS_23_976),
        (29.97, Rate::FPS_29_97),
        (59.94, Rate::FPS_59_94),
        (12.5, Rate::new(25, 2)),
        (8.0, Rate::new(8, 1)),
    ] {
        let (mut arena, picture) = canvas();
        let mut edit = import_frames(&arena, picture, None, "Clip", &[frame(0)], fps)
            .unwrap()
            .0;
        edit.apply(&mut arena).unwrap();
        assert_eq!(timeline(&arena, picture).unwrap().rate, expected);
        edit.revert(&mut arena).unwrap();
        let files = [1, 1, 2, 2].map(|v| Ok(("A".to_owned(), frame(v))));
        let timing = SequenceTiming {
            new_fps: expected.as_f64(),
            ..HOLD
        };
        let (mut edit, row) =
            import_sequence(&arena, picture, None, "Cut", files, timing, "Import").unwrap();
        edit.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, picture).unwrap();
        assert_eq!(sequence.rate, expected);
        let clips = sequence.tracks[row].clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].end(), Time::from_frames(2, expected));
        assert_eq!(clips[1].end(), Time::from_frames(4, expected));
    }
}

#[test]
fn thirty_six_source_frames_hold_eight_cels_through_undo_and_redo() {
    let (mut arena, picture) = canvas();
    let initial_layers = layers(&arena, picture).len();
    let runs = [6, 3, 3, 3, 2, 3, 3, 13];
    let expected: Vec<_> = runs
        .iter()
        .enumerate()
        .flat_map(|(i, &length)| std::iter::repeat_n(i as u8, length))
        .collect();
    let mut decoded: Vec<RasterTile2D> = Vec::new();
    let files = expected.iter().enumerate().map(|(i, &index)| {
        // The test holds a reference solely to check when the importer
        // drops its own. A collect-then-deduplicate path fails here.
        if i >= 2 && expected[i - 1] == expected[i - 2] {
            assert!(!decoded[i - 1].is_shared(), "retained duplicate {i}");
        }
        let pixels = frame(index);
        decoded.push(pixels.clone());
        Ok((format!("Shot{:02}", i + 1), pixels))
    });
    let (edit, row) =
        import_sequence(&arena, picture, None, "Shot", files, HOLD, "Import").unwrap();
    assert_eq!(decoded.len(), 36);
    assert_eq!(decoded.iter().filter(|tile| tile.is_shared()).count(), 8);
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let check = |arena: &Arena| {
        let seq = timeline(arena, picture).unwrap();
        assert_eq!(seq.rate, Rate::new(24, 1));
        assert_eq!(length(arena, picture), 36);
        let track = &seq.tracks[row];
        let folder = track_folder(track).unwrap();
        assert_eq!(members(arena, picture, folder).len(), 8);
        assert_eq!(layers(arena, picture).len(), initial_layers + 9);
        assert_eq!(track.clips().len(), 8);
        let mut start = 0;
        for (clip, span) in track.clips().iter().zip(runs) {
            assert_eq!(clip.start.frame(seq.rate), start);
            assert_eq!(clip.duration.frame(seq.rate), span as i64);
            assert_eq!(
                arena.get_by_id(clip.source).unwrap().name(),
                format!("Shot{:02}", start + 1)
            );
            start += span as i64;
        }
        for (i, &index) in expected.iter().enumerate() {
            let shown = cel_at(track, seq.rate, i as u32);
            assert_eq!(shown, Some(track.clips()[index as usize].source));
            let view = frame_view(arena, picture, i as u32, None, None).unwrap();
            let options = RenderOptions {
                paper: false,
                drafts: false,
            };
            let rendered = flatten_view(arena, picture, options, Some(&view)).unwrap();
            assert_eq!(rendered.bytes(), decoded[i].bytes(), "frame {i}");
        }
        keys(track, seq.rate)
    };
    let imported = check(&arena);
    history.undo(&mut arena).unwrap();
    assert!(timeline(&arena, picture).is_none());
    assert_eq!(layers(&arena, picture).len(), initial_layers);
    history.redo(&mut arena).unwrap();
    assert_eq!(check(&arena), imported);
}

#[test]
fn reappearing_drawings_are_new_cels_and_existing_tracks_and_rate_survive() {
    for original in [2, 9] {
        let (mut arena, picture) = canvas();
        new_timeline(&arena, picture, 23, original)
            .apply(&mut arena)
            .unwrap();
        let before = timeline(&arena, picture).unwrap().clone();
        // Boundaries 4 and 5 round down to the preceding flick at 23 fps.
        let files = [1, 1, 1, 1, 2, 1, 1]
            .into_iter()
            .map(|i| Ok((i.to_string(), frame(i))));
        let (mut edit, row) =
            import_sequence(&arena, picture, None, "Shot", files, HOLD, "Import").unwrap();
        edit.apply(&mut arena).unwrap();
        let seq = timeline(&arena, picture).unwrap();
        assert_eq!(row, 1);
        assert_eq!(seq.rate, before.rate);
        assert_eq!(seq.tracks[0], before.tracks[0]);
        let end = original.max(7);
        assert_eq!(length(&arena, picture), end);
        let track = &seq.tracks[row];
        let clips = track.clips();
        assert_eq!(clips.len(), 3);
        assert_ne!(clips[0].source, clips[2].source);
        assert_eq!(clips[2].end(), Time::from_frames(i64::from(end), seq.rate));
        for i in 0..end {
            let cel = match i {
                0..=3 => 0,
                4 => 1,
                _ => 2,
            };
            assert_eq!(cel_at(track, seq.rate, i), Some(clips[cel].source));
        }
        let changed = retimed(seq, Rate::new(30, 1), end);
        assert_eq!(
            keys(&changed.tracks[row], changed.rate),
            keys(track, seq.rate)
        );
    }
}

#[test]
fn compare_source_dimensions_and_every_channel_before_fitting() {
    let (mut arena, picture) = canvas();
    let clear = |w, h| RasterTile2D::new(w, h, PixelFormat::Rgba8).unwrap();
    let mut tinted = clear(2, 1);
    tinted.bytes_mut().unwrap()[6] = 1;
    let files = [clear(1, 2), clear(2, 1), tinted.clone(), tinted]
        .into_iter()
        .map(|tile| Ok((String::new(), tile)));
    let (mut edit, row) =
        import_sequence(&arena, picture, None, "Shot", files, HOLD, "Import").unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(length(&arena, picture), 4);
    let seq = timeline(&arena, picture).unwrap();
    assert_eq!(seq.tracks[row].clips().len(), 3);
    let blank = |v| RasterTile2D::from_f32(1, 1, vec![v; 4]).unwrap();
    assert!(!same_frame(&blank(-0.0), &blank(0.0)));
    assert!(same_frame(&blank(f32::NAN), &blank(f32::NAN)));
}

#[test]
fn separate_cels_by_default_and_no_partial_edit_on_decode_error() {
    let (mut arena, picture) = canvas();
    let mut files = (0..5).map(|i| {
        if i == 2 {
            Err("broken frame".to_owned())
        } else {
            Ok((i.to_string(), frame(0)))
        }
    });
    let result = import_sequence(&arena, picture, None, "Shot", &mut files, HOLD, "Import");
    assert_eq!(result.err().as_deref(), Some("broken frame"));
    assert_eq!(files.len(), 2);
    assert!(timeline(&arena, picture).is_none());
    let files = (0..5).map(|i| Ok((i.to_string(), frame(0))));
    let timing = SequenceTiming::default();
    let (mut edit, row) =
        import_sequence(&arena, picture, None, "Shot", files, timing, "Import").unwrap();
    edit.apply(&mut arena).unwrap();
    let seq = timeline(&arena, picture).unwrap();
    assert_eq!(seq.rate, Rate::new(12, 1));
    assert_eq!(seq.tracks[row].clips().len(), 5);
}

#[test]
fn file_exchange_pixel_budget_counts_fitted_drawings_once() {
    let (mut arena, picture) = canvas();
    let options = SequenceTiming {
        retained_bytes: Some(16),
        ..HOLD
    };
    let files = |n| {
        [0, 0, n].map(|v| {
            Ok((
                "f".into(),
                RasterTile2D::from_bytes(1, 1, PixelFormat::Rgba8, color(v).to_vec()).unwrap(),
            ))
        })
    };
    assert!(import_sequence(&arena, picture, None, "Shot", files(1), options, "Import").is_err());
    assert!(timeline(&arena, picture).is_none());
    let (mut edit, row) =
        import_sequence(&arena, picture, None, "Shot", files(0), options, "Import").unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(
        timeline(&arena, picture).unwrap().tracks[row].clips().len(),
        1
    );
    assert_eq!(length(&arena, picture), 3);
}

#[test]
fn file_exchange_unsorted_exposures_use_the_last_assignment_and_exact_hold_ends() {
    let rate = Rate::new(23, 1);
    let folder = EntityId::new();
    let (first, second) = (EntityId::new(), EntityId::new());
    let row = exposure_track(
        "Cel",
        folder,
        rate,
        11,
        vec![
            (5, Some(second)),
            (1, Some(first)),
            (4, Some(first)),
            (4, None),
            (12, Some(first)),
        ],
    );
    assert_eq!(track_folder(&row), Some(folder));
    assert_eq!(
        keys(&row, rate),
        [(1, Some(first)), (4, None), (5, Some(second))]
    );
    for (i, end) in [4, 5, 11].into_iter().enumerate() {
        assert_eq!(row.clips()[i].end(), Time::from_frames(end, rate));
    }
    assert_eq!(cel_at(&row, rate, 0), None);
    assert_eq!(cel_at(&row, rate, 4), None);
    assert_eq!(cel_at(&row, rate, 10), Some(second));
}

#[test]
fn file_exchange_moving_cels_keeps_frame_indices_at_every_import_rate() {
    use super::editing::{Selection, copy, key_moves, move_key, shift_tracks};
    let folder = EntityId::new();
    let ids = [
        EntityId::new(),
        EntityId::new(),
        EntityId::new(),
        EntityId::new(),
    ];
    let original: Vec<_> = ids
        .into_iter()
        .enumerate()
        .map(|(frame, id)| (frame as u32, Some(id)))
        .collect();
    for fps in 1..=120 {
        let rate = Rate::new(fps, 1);
        let mut seq = Sequence::new(rate, MIX_RATE);
        seq.tracks
            .push(exposure_track("Row", folder, rate, 9, original.clone()));
        assert_eq!(key_moves(&seq, 0, 0, 9), Some(0..=0), "{fps}");
        assert_eq!(key_moves(&seq, 0, 1, 9), Some(1..=1), "{fps}");
        assert!(move_key(&seq, 0, 0, 1, 9).is_none());
        let moved = move_key(&seq, 0, 3, 6, 9).unwrap();
        assert_eq!(cel_at(&moved.tracks[0], rate, 5), Some(ids[2]), "{fps}");
        assert_eq!(cel_at(&moved.tracks[0], rate, 6), Some(ids[3]));
        let inserted = shift_tracks(&seq, 0, 2, 11, None);
        assert_eq!(
            keys(&inserted.tracks[0], rate)
                .iter()
                .map(|(at, _)| *at)
                .collect::<Vec<_>>(),
            [0, 3, 4, 5],
            "{fps}"
        );
        let round = shift_tracks(&inserted, 0, -2, 9, None);
        assert_eq!(keys(&round.tracks[0], rate), original);
        let copied = copy(&seq, &Selection::dragged(vec![0], 0, 3));
        assert_eq!(copied.rows[0], original, "{fps}");
    }
}

#[test]
fn long_tracks_keep_compact_order_and_one_parent_per_drawing() {
    let (mut arena, picture) = canvas();
    let base = layers(&arena, picture).last().unwrap().id;
    let (mut make, outer) = crate::doc::new_folder(&arena, picture, Some(base), true);
    make.apply(&mut arena).unwrap();
    let images = |count| (0..count).map(|i| Ok((i.to_string(), frame((i % 8) as u8))));
    let (mut first, track) =
        import_sequence(&arena, picture, Some(base), "A", images(2_u32), HOLD, "A").unwrap();
    first.apply(&mut arena).unwrap();
    let a = track_folder(&timeline(&arena, picture).unwrap().tracks[track]).unwrap();
    assert_eq!(arena.relations().sources(a, MEMBER), [outer]);
    let cel = members(&arena, picture, a)[0];
    let (mut second, row) =
        import_sequence(&arena, picture, Some(cel), "B", images(4096), HOLD, "B").unwrap();
    second.apply(&mut arena).unwrap();
    let b = track_folder(&timeline(&arena, picture).unwrap().tracks[row]).unwrap();
    let check = |arena: &Arena| {
        assert_eq!(arena.relations().sources(b, MEMBER), [outer]);
        let stack = layers(arena, picture);
        let pos = |id| stack.iter().position(|l| l.id == id).unwrap();
        assert_eq!(pos(a) + 4097, pos(b));
        assert_eq!(pos(b) + 1, pos(outer));
        assert!(stack.windows(2).all(|p| p[0].order < p[1].order));
        for l in &stack[pos(a) + 1..pos(b)] {
            assert!(l.order.as_str().len() < 16);
            assert_eq!(arena.relations().sources(l.id, MEMBER), [b]);
        }
    };
    check(&arena);
    second.revert(&mut arena).unwrap();
    assert!(arena.get_by_id(b).is_err());
    assert_eq!(members(&arena, picture, a).len(), 2);
    second.apply(&mut arena).unwrap();
    check(&arena);
}
