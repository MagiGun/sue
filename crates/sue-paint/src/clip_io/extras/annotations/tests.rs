//! Through the file, the import transaction and the cached export path.

use super::*;
use crate::{clip_io, doc};
use sue_core::ReversibleTransaction;
use sue_io::clip::{
    ClipAnimationFolder, ClipBitmap, ClipCel, ClipDocument, ClipLayer, ClipTimeline, read, write,
};
use sue_model::picture;

fn ink(name: &str) -> ClipLayer {
    ClipLayer::raster(name, 0, 0, ClipBitmap::color(8, 8, &[]))
}

fn sheet() -> ClipDocument {
    let mut doc = ClipDocument::new(8, 8, 72.0);
    doc.timeline = Some(ClipTimeline {
        name: "Test".into(),
        fps: 12.0,
        frames: 12,
        playback: [0, 11],
        tracks: Vec::new(),
        audio: Vec::new(),
    });
    doc.root.children.push(ink("Background"));
    for name in ["First", "Second"] {
        let mut folder = ClipLayer::folder("Action");
        let mut cel = ClipLayer::folder(name);
        cel.children.push(ink("Line"));
        folder.children = vec![cel, ink("Unused")];
        folder.content = Some(ClipContent::AnimationFolder(ClipAnimationFolder {
            cels: vec![
                ClipCel {
                    frame: 0,
                    child: Some(0),
                },
                ClipCel {
                    frame: 4,
                    child: None,
                },
                ClipCel {
                    frame: 8,
                    child: Some(0),
                },
            ],
        }));
        doc.root.children.push(folder);
    }
    doc
}

fn open(file: &ClipDocument) -> (Arena, EntityId, clip_io::Report) {
    let (mut edit, picture, report) = clip_io::open(&write(file).unwrap(), "Test", "Open").unwrap();
    let mut arena = Arena::new();
    edit.apply(&mut arena).unwrap();
    (arena, picture, report)
}

fn layer(arena: &Arena, picture: EntityId, name: &str) -> EntityId {
    doc::layers(arena, picture)
        .into_iter()
        .find(|layer| layer.name == name)
        .unwrap()
        .id
}

#[test]
fn editing_annotations_survives_a_real_file_and_an_unrelated_layer_change() {
    let (mut arena, picture, _) = open(&sheet());
    let cel = layer(&arena, picture, "First");
    let folder = anim::cel_folder(&arena, cel).unwrap();
    let bg = layer(&arena, picture, "Background");
    let sequence = anim::timeline(&arena, picture).unwrap();
    let row = anim::track_of(sequence, folder).unwrap();
    let background = setup::track_of_layer(sequence, bg).unwrap();
    let sequence = editing::assign_many(
        sequence,
        row,
        (4, 1, 1),
        &[editing::CelPick::Wanted("A 3".into())],
        folder,
        12,
    );
    let sequence = editing::with_track_note(&sequence, row, 4, Some(("腕: turn", 3)));
    let sequence = editing::with_track_note(&sequence, background, 2, Some(("Pan", 6)));
    let sequence = editing::with_track_label(&sequence, row, 4, Some(TrackLabel::InBetween));
    anim::set(picture, sequence, "Notes")
        .apply(&mut arena)
        .unwrap();
    drawing::mark(&arena, picture, row, 8, Some(drawing::Role::Key))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    setup::set_label(&arena, picture, 3, Some("Cut: 01"))
        .unwrap()
        .apply(&mut arena)
        .unwrap();

    let (bytes, report) = clip_io::encode_with_report(&arena, picture).unwrap();
    let first = read(&bytes).unwrap();
    assert_eq!(first.annotations.as_ref().unwrap().entries().len(), 6);
    assert!(
        report
            .parts
            .iter()
            .any(|line| line.name == tr!("clip-report-annotations"))
    );
    let (mut back, picture, _) = open(&first);
    let bg = layer(&back, picture, "Background");
    doc::set(bg, picture::OPACITY, 0.5)
        .apply(&mut back)
        .unwrap();
    let again = read(&clip_io::encode(&back, picture).unwrap()).unwrap();
    assert_eq!(again.annotations, first.annotations);
    assert_eq!(again.timeline, first.timeline);

    let (mut back, picture, _) = open(&again);
    let sequence = anim::timeline(&back, picture).unwrap();
    let cel = layer(&back, picture, "First");
    let row = anim::track_of(sequence, anim::cel_folder(&back, cel).unwrap()).unwrap();
    let track = &sequence.tracks[row];
    assert_eq!(editing::track_labels(track), [(4, TrackLabel::InBetween)]);
    assert_eq!(
        editing::track_notes(track),
        [editing::TrackNote {
            frame: 4,
            range: 3,
            name: "腕: turn".into(),
        }]
    );
    assert_eq!(
        editing::wanted_cels(track, sequence.rate),
        [(4, "A 3".to_owned())]
    );
    assert_eq!(anim::cel_at(track, sequence.rate, 6), None);
    assert_eq!(anim::cel_at(track, sequence.rate, 9), Some(cel));
    assert_eq!(
        drawing::Role::of(back.get_by_id(cel).unwrap()),
        Some(drawing::Role::Key)
    );
    assert_eq!(setup::labels(&back, picture)[0].name, "Cut: 01");
    let other = layer(&back, picture, "Second");
    assert_eq!(drawing::Role::of(back.get_by_id(other).unwrap()), None);
    let other = anim::track_of(sequence, anim::cel_folder(&back, other).unwrap()).unwrap();
    assert!(editing::track_notes(&sequence.tracks[other]).is_empty());
    let bg = setup::track_of_layer(sequence, layer(&back, picture, "Background")).unwrap();
    assert_eq!(editing::track_notes(&sequence.tracks[bg])[0].range, 6);

    // A label-only edit must invalidate the parts fingerprint.
    let mut remove = setup::set_label(&back, picture, 3, None).unwrap();
    remove.apply(&mut back).unwrap();
    let changed = read(&clip_io::encode(&back, picture).unwrap()).unwrap();
    assert_eq!(changed.annotations.unwrap().entries().len(), 5);
    remove.revert(&mut back).unwrap();
    let restored = read(&clip_io::encode(&back, picture).unwrap()).unwrap();
    assert_eq!(restored.annotations, first.annotations);
}

#[test]
fn camera_and_sound_notes_resolve_to_distinct_tracks() {
    use sue_io::clip::{ClipAudio, ClipCamera};

    let mut file = sheet();
    let mut camera = ClipLayer::folder("Action");
    camera.content = Some(ClipContent::Camera(ClipCamera {
        center: [4.0, 4.0],
        scale: 1.0,
        angle: 0.0,
    }));
    file.root.children.push(camera);
    let pcm = sue_core::PCMFloat1D::silence(48_000, 1, 4800).unwrap();
    file.timeline.as_mut().unwrap().audio.push(ClipAudio {
        name: "Action".into(),
        file: sue_io::encode_wav_as(&pcm, sue_io::SampleDepth::Float32),
        start: 0,
        volume: 1.0,
        muted: false,
    });
    file.annotations = Some(
        ClipAnnotations::try_from(vec![
            Entry::Note(Target::Camera(ClipLayerPath(vec![3])), 4, 3, "Zoom".into()),
            Entry::Note(Target::Audio(0), 4, 1, "Beat".into()),
        ])
        .unwrap(),
    );
    let (arena, picture, _) = open(&file);
    let sequence = anim::timeline(&arena, picture).unwrap();
    for (kind, name) in [(setup::CAMERA, "Zoom"), (anim::AUDIO, "Beat")] {
        let row = sequence.tracks.iter().find(|row| row.kind == kind).unwrap();
        assert_eq!(editing::track_notes(row)[0].name, name);
    }
    let saved = read(&clip_io::encode(&arena, picture).unwrap()).unwrap();
    assert_eq!(saved.annotations, file.annotations);
}

#[test]
fn stale_targets_skip_only_the_bad_marks_without_creating_keys() {
    let mut file = sheet();
    let folder = ClipLayerPath(vec![1]);
    file.annotations = Some(
        ClipAnnotations::try_from(vec![
            Entry::Label(12, "Past end".into()),
            Entry::Note(Target::Layer(folder.clone()), 2, 1, "Wrong kind".into()),
            Entry::Tick(Target::Cels(ClipLayerPath(vec![9])), 0, Tick::InBetweenDone),
            Entry::Wanted(folder.clone(), 0, "Drawing".into()),
            Entry::Wanted(folder.clone(), 5, "Hold".into()),
            Entry::Wanted(folder, 4, "Correct".into()),
            Entry::Drawing(ClipLayerPath(vec![1, 0, 0]), Role::Key),
            Entry::Drawing(ClipLayerPath(vec![1, 1]), Role::Breakdown),
        ])
        .unwrap(),
    );
    let (arena, picture, report) = open(&file);
    assert!(
        report
            .parts
            .iter()
            .any(|line| line.name == tr!("clip-report-annotations") && line.approximated)
    );
    assert!(setup::labels(&arena, picture).is_empty());
    let sequence = anim::timeline(&arena, picture).unwrap();
    let cel = layer(&arena, picture, "First");
    let row = anim::track_of(sequence, anim::cel_folder(&arena, cel).unwrap()).unwrap();
    let track = &sequence.tracks[row];
    assert_eq!(track.clips().len(), 3);
    assert_eq!(
        editing::wanted_cels(track, sequence.rate),
        [(4, "Correct".to_owned())]
    );
    assert!(editing::track_labels(track).is_empty());
    assert!(editing::track_notes(track).is_empty());
    let saved = read(&clip_io::encode(&arena, picture).unwrap()).unwrap();
    assert_eq!(
        saved.annotations.unwrap().entries(),
        &[
            Entry::Wanted(ClipLayerPath(vec![1]), 4, "Correct".into()),
            Entry::Drawing(ClipLayerPath(vec![1, 1]), Role::Breakdown),
        ]
    );
}
