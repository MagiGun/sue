use super::*;
use crate::{
    anim::{self, setup},
    clip_io, doc,
};
use sue_core::{Arena, EntityId, ReversibleTransaction, txn::Rename};
use sue_io::{
    clip::{self, ClipContent, ClipTable, ClipTimeline},
    sqlite::Value,
};

fn table(name: &str, fields: &[(&str, i64)]) -> ClipTable {
    ClipTable {
        name: name.to_string(),
        sql: String::new(),
        columns: fields.iter().map(|(name, _)| name.to_string()).collect(),
        rows: vec![(1, fields.iter().map(|(_, n)| Value::Integer(*n)).collect())],
    }
}

fn tiny() -> ClipDocument {
    let mut doc = ClipDocument::new(17, 12, 72.);
    doc.timeline = Some(ClipTimeline {
        name: "Run".into(),
        fps: 24.,
        frames: 12,
        playback: [0, 11],
        tracks: vec![],
        audio: vec![],
    });
    doc.foreign.tables = vec![
        table(
            "AnimationCutBank",
            &[
                ("MainId", 2),
                ("FirstTimeLine", 1),
                ("CurrentIndex", 0),
                ("Enable", 1),
            ],
        ),
        table(
            "TimeLine",
            &[
                ("MainId", 1),
                ("BankId", 2),
                ("NextTimeLine", 0),
                ("SceneIndexForName", 25),
                ("CutIndexForName", 9),
                ("GuidelineFrameRate", 4),
            ],
        ),
    ];
    doc.canvas_columns = [
        ("CropFrameUnitKind", 0),
        ("CropFrameShow", 1),
        ("CropFrameWidth", 17),
        ("CropFrameHeight", 12),
        ("CropFrameInnerOffsetBasePosition", 4),
        ("CropFrameInnerOffsetX", 0),
        ("CropFrameInnerOffsetY", 0),
        ("CropFrameCropOffsetX", 0),
        ("CropFrameCropOffsetY", 0),
        ("CropFrameDitch", 0),
        ("CropFrameMergeDitch", 0),
        ("SafeFrameShow", 0),
        ("CropFrameDesignationType", 0),
        ("CropFrameInnerWidth", 14),
        ("CropFrameInnerHeight", 8),
    ]
    .into_iter()
    .map(|(key, v)| (key.to_string(), Value::Integer(v)))
    .collect();
    doc
}

fn opened(doc: &ClipDocument) -> (Arena, EntityId) {
    let (mut open, picture, _) = clip_io::new_picture(doc, "Scene", "Open").unwrap();
    let mut arena = Arena::new();
    open.apply(&mut arena).unwrap();
    (arena, picture)
}

#[test]
fn only_one_active_native_scene_may_supply_output_guides() {
    let mut source = tiny();
    let (arena, picture) = opened(&source);
    let settings = setup::Settings::of(&arena, picture);
    assert_eq!(
        [settings.scene, settings.shot, settings.division],
        [25, 9, 4]
    );
    let frame = setup::OutputFrame::of(&arena, picture).unwrap();
    assert_eq!(frame.blank, [2, 2, 1, 2]);
    assert_eq!(frame.rect(), [1, 2, 14, 8]);
    assert!(!guides::unmatched(&source, &arena, picture, &settings));
    for (i, n) in [(0, 1), (1, 0), (5, -3), (13, 18), (14, 0)] {
        let mut unusual = source.clone();
        unusual.canvas_columns[i].1 = Value::Integer(n);
        let (a, p) = opened(&unusual);
        assert_eq!(setup::OutputFrame::of(&a, p), None);
    }
    let extra = source.foreign.tables[1].clone();
    source.foreign.tables.push(extra);
    assert_eq!(source.native_scene(), None);
    assert!(!source.set_native_scene([1, 2, 3]));
    let (a, p) = opened(&source);
    assert_eq!(setup::OutputFrame::of(&a, p), None);
    source.foreign.tables.clear();
    let (a, p) = opened(&source);
    assert_eq!(setup::OutputFrame::of(&a, p), None);
}

#[test]
fn centered_changes_update_existing_scalars_and_offset_changes_require_a_copy() {
    let mut source = tiny();
    let (mut arena, picture) = opened(&source);
    let mut settings = setup::Settings::of(&arena, picture);
    settings.scene = 13;
    settings.shot = 10;
    settings.division = 5;
    let mut crop = setup::OutputFrame {
        blank: [1, 1, 2, 2],
        ..setup::OutputFrame::filling([13, 10])
    };
    settings
        .apply(picture)
        .then(crop.apply(picture))
        .apply(&mut arena)
        .unwrap();
    guides::update(&mut source, &arena, picture);
    assert_eq!(source.native_scene(), Some([13, 10, 5]));
    assert!(!guides::unmatched(&source, &arena, picture, &settings));
    let (a, p) = opened(&source);
    assert_eq!(setup::OutputFrame::of(&a, p), Some(crop));
    crop.blank = [0, 2, 2, 2];
    crop.apply(picture).apply(&mut arena).unwrap();
    guides::update(&mut source, &arena, picture);
    assert!(guides::unmatched(&source, &arena, picture, &settings));
    let (a, p) = opened(&source);
    assert_ne!(setup::OutputFrame::of(&a, p), Some(crop));
}

fn tutorial() -> (Arena, EntityId, usize, EntityId, EntityId) {
    let bytes = std::fs::read(std::env::var_os("SUE_CLIP_TUTORIAL").unwrap()).unwrap();
    let (arena, picture) = clip_io::picture_arena(&bytes).unwrap();
    let track = anim::timeline(&arena, picture).unwrap();
    let index = anim::folders(track)
        .into_iter()
        .find(|&i| track.tracks[i].name == "A")
        .unwrap();
    let folder = anim::track_folder(&track.tracks[index]).unwrap();
    let cel = anim::cel_at(&track.tracks[index], track.rate, 12).unwrap();
    (arena, picture, index, folder, cel)
}

#[test]
#[ignore = "set SUE_CLIP_TUTORIAL to the 24 fps CSP animation"]
fn tutorial_retimes_in_the_editor_then_reopens_from_native_rows_alone() {
    let (mut arena, picture, index, folder, cel) = tutorial();
    let output = setup::OutputFrame::of(&arena, picture).unwrap();
    assert_eq!(output.rect(), [164, 265, 2005, 1128]);
    assert_eq!(output.canvas_size(), [2334, 1658]);
    let onion = anim::Onion::of(&arena, picture);
    assert_eq!(
        onion,
        anim::Onion {
            before: 10,
            after: 10,
            ..anim::Onion::default()
        }
    );
    let (original, report) = clip_io::document(&arena, picture).unwrap();
    assert_eq!(report.native_timing, Some(NativeTiming::Identical));
    assert!(!report.timing_copy(), "{}", report.summary());
    let moved = anim::unassign(anim::timeline(&arena, picture).unwrap(), index, 12, 72);
    let moved = anim::assign(&moved, index, 11, Some(cel), folder, 72);
    let mut edit = anim::set(picture, moved, "Earlier")
        .then(doc::set(picture, setup::SCENE, 3_i64))
        .then(doc::set(picture, setup::SHOT, 17_i64))
        .then(doc::set(picture, setup::DIVISION, 8_i64));
    edit.apply(&mut arena).unwrap();
    let (bytes, exported) = clip_io::encode_with_report(&arena, picture).unwrap();
    assert_eq!(exported.native_timing, Some(NativeTiming::Changed));
    assert!(!exported.timing_copy(), "{}", exported.summary());
    let mut bare = clip::read(&bytes).unwrap();
    bare.timeline = None;
    bare.annotations = None;
    for row in &mut bare.root.children {
        if matches!(row.content, Some(ClipContent::AnimationFolder(_))) {
            row.content = None;
        }
    }
    assert!(bare.import_native_timeline());
    assert_eq!(bare.native_scene(), Some([3, 17, 8]));
    let mut count = 0;
    for row in bare.layers() {
        if let Some(ClipContent::AnimationFolder(track)) = &row.content {
            let numbers: Vec<_> = track
                .cels
                .iter()
                .filter(|cel| cel.child.is_some())
                .map(|cel| cel.frame)
                .collect();
            count += numbers.len();
            if row.name == "A" {
                assert_eq!(numbers, [0, 11, 17, 23]);
            } else {
                assert_eq!(numbers, [0, 6, 9, 12, 15, 17, 20, 23]);
            }
        }
    }
    assert_eq!(count, 28);
    edit.revert(&mut arena).unwrap();
    let (undone, report) = clip_io::document(&arena, picture).unwrap();
    assert_eq!(report.native_timing, Some(NativeTiming::Identical));
    assert_eq!(undone.foreign.chunks, original.foreign.chunks);
    assert_eq!(undone.native_scene(), Some([1, 1, 6]));
}

#[test]
#[ignore = "set SUE_CLIP_TUTORIAL to the 24 fps CSP animation"]
fn tutorial_renaming_or_adding_an_assignment_warns_without_touching_mixer_bytes() {
    let (mut arena, picture, index, folder, cel) = tutorial();
    let (unmodified, _) = clip_io::document(&arena, picture).unwrap();
    let mut rename = Rename::new(cel, "New name");
    rename.apply(&mut arena).unwrap();
    let (changed, report) = clip_io::document(&arena, picture).unwrap();
    assert!(report.timing_copy() && !report.exact());
    assert_eq!(report.native_timing, Some(NativeTiming::Unsupported));
    assert_eq!(changed.foreign.chunks, unmodified.foreign.chunks);
    rename.revert(&mut arena).unwrap();
    let added = anim::assign(
        anim::timeline(&arena, picture).unwrap(),
        index,
        3,
        Some(cel),
        folder,
        72,
    );
    anim::set(picture, added, "Add").apply(&mut arena).unwrap();
    let (changed, report) = clip_io::document(&arena, picture).unwrap();
    assert!(report.timing_copy());
    assert_eq!(report.native_timing, Some(NativeTiming::Unsupported));
    assert_eq!(changed.foreign.chunks, unmodified.foreign.chunks);
    let (a, p) = opened(&changed);
    let seq = anim::timeline(&a, p).unwrap();
    assert!(
        anim::keys(&seq.tracks[index], seq.rate)
            .iter()
            .any(|key| key.0 == 3)
    );
}

#[test]
#[ignore = "set SUE_CLIP_TUTORIAL to the 24 fps CSP animation"]
fn tutorial_conflicting_native_edits_survive_open_and_export() {
    let bytes = std::fs::read(std::env::var_os("SUE_CLIP_TUTORIAL").unwrap()).unwrap();
    let mut doc = clip_io::read_for_editing(&bytes).unwrap();
    let at = doc
        .root
        .children
        .iter()
        .position(|c| c.name == "A")
        .unwrap();
    let old = doc.root.children[at].content.clone();
    let Some(ClipContent::AnimationFolder(row)) = &mut doc.root.children[at].content else {
        panic!()
    };
    row.cels[1].frame = 11;
    assert_eq!(doc.sync_native_timing(), NativeTiming::Changed);
    doc.root.children[at].content = old;
    let wire = clip::write(&doc).unwrap();
    let source = clip_io::read_for_editing(&wire).unwrap();
    assert_eq!(source.native_timing_state(), NativeTiming::Changed);
    let (mut open, pic, read) = clip_io::open(&wire, "External", "Open").unwrap();
    assert!(read.timing_conflict);
    let mut arena = Arena::new();
    open.apply(&mut arena).unwrap();
    let (copy, report) = clip_io::document(&arena, pic).unwrap();
    assert!(!report.exact() && report.timing_conflict && report.timing_copy());
    assert_eq!(copy.foreign.chunks, source.foreign.chunks);
    assert_eq!(
        copy.root.children[at].content,
        source.root.children[at].content
    );
    assert_eq!(copy.native_timing_state(), NativeTiming::Changed);
}
