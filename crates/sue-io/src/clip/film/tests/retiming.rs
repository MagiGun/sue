use super::*;
use NativeTiming::{Changed, Identical, NoNative, Unsupported};

fn promoted() -> ClipDocument {
    let mut doc = sample(true, 15.);
    add_mixer(&mut doc, false, &binary(false, 15.));
    assert!(doc.import_native_timeline());
    doc
}

fn sequence(layer: &mut ClipLayer) -> &mut Vec<ClipCel> {
    let Some(ClipContent::AnimationFolder(folder)) = &mut layer.content else {
        panic!("missing animation folder");
    };
    &mut folder.cels
}

fn move_second(doc: &mut ClipDocument) {
    sequence(&mut doc.root.children[0])[1].frame = 11;
}

fn unchanged(mut doc: ClipDocument, expected: NativeTiming) {
    let before = doc.clone();
    assert_eq!(doc.sync_native_timing(), expected);
    assert_eq!(doc, before);
}

// Write only the native timing. Sue's own parts cannot rescue a stale
// mixer or conceal a broken link after the file has been serialized.
fn native_only(mut doc: ClipDocument) -> ClipDocument {
    doc.timeline = None;
    for layer in &mut doc.root.children {
        if matches!(layer.content, Some(ClipContent::AnimationFolder(_))) {
            layer.content = None;
        }
    }
    let bytes = clip::write(&doc).unwrap();
    let mut reopened = clip::read(&bytes).unwrap();
    assert!(reopened.timeline.is_none());
    assert!(reopened.import_native_timeline());
    reopened
}

#[test]
fn both_native_mixer_precisions_change_only_the_frame_and_checksum() {
    let mut doc = promoted();
    // The in-memory test fixture normally has no need of CREATE statements.
    for table in &mut doc.foreign.tables {
        table.sql = format!("CREATE TABLE {}({})", table.name, table.columns.join(", "));
    }
    let extra = ClipChunk {
        kind: *b"Note",
        data: vec![19, 13, 7],
    };
    doc.foreign.chunks.push(extra.clone());
    unchanged(doc.clone(), Identical);
    let before = doc.clone();
    move_second(&mut doc);
    assert_eq!(doc.sync_native_timing(), Changed);
    assert_eq!(doc.foreign.tables, before.foreign.tables);
    assert_eq!(doc.foreign.chunks[2], extra);
    for (index, wide) in [true, false].into_iter().enumerate() {
        let data = &doc.foreign.chunks[index].data;
        assert_eq!(&data[..48], &before.foreign.chunks[index].data[..48]);
        assert_eq!(&data[48..56], &((data.len() - 56) as u64).to_be_bytes());
        assert_eq!(&data[56..60], &word(data.len() - 60));
        let raw =
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data[60..], 8192).unwrap();
        // Native clock is 60 ticks/s. This independent fixture includes
        // identical initial zeros in Frame, Value, LeftSlope and RightSlope.
        assert_eq!(raw, binary(wide, 27.5));
    }
    unchanged(doc.clone(), Identical);
    let expected = doc.timeline.clone();
    let reopened = native_only(doc);
    assert_eq!(reopened.timeline, expected);
    assert_eq!(
        cels(&reopened.layers()[0]),
        [
            ClipCel {
                frame: 0,
                child: Some(1)
            },
            ClipCel {
                frame: 11,
                child: Some(0)
            },
            ClipCel {
                frame: 36,
                child: None
            },
        ]
    );
}

#[test]
fn one_native_precision_is_enough_and_an_empty_bank_is_not_a_timeline() {
    let plain = ClipDocument::new(8, 8, 72.);
    let saved = clip::read(&clip::write(&plain).unwrap()).unwrap();
    unchanged(plain, NoNative);
    unchanged(saved, NoNative);
    for wide in [true, false] {
        let mut doc = sample(wide, 15.);
        assert!(doc.import_native_timeline());
        move_second(&mut doc);
        assert_eq!(doc.sync_native_timing(), Changed);
        assert_eq!(doc.sync_native_timing(), Identical);
    }
}

#[test]
fn do_not_change_the_order_names_count_endpoints_or_settings() {
    let mut base = promoted();
    move_second(&mut base);
    for (index, frame) in [(0, 1), (1, 0), (1, 36), (1, u32::MAX), (2, 37)] {
        let mut doc = base.clone();
        sequence(&mut doc.root.children[0])[index].frame = frame;
        unchanged(doc, Unsupported);
    }
    let mut doc = base.clone();
    sequence(&mut doc.root.children[0])[1].child = Some(1);
    unchanged(doc, Unsupported);
    let mut doc = base.clone();
    sequence(&mut doc.root.children[0])[1].child = None;
    unchanged(doc, Unsupported);
    let mut doc = base.clone();
    sequence(&mut doc.root.children[0]).pop();
    unchanged(doc, Unsupported);
    let mut doc = base.clone();
    doc.root.children[0].children[0].name = "Other".into();
    unchanged(doc, Unsupported);
    let mut doc = base.clone();
    doc.root.children[0].columns.clear();
    unchanged(doc, Unsupported);
    let mut doc = base.clone();
    doc.root.children[0].uuid.clear();
    unchanged(doc, Unsupported);
    let mut doc = base.clone();
    doc.root.children[0].content = None;
    unchanged(doc, Unsupported);
    let mut doc = base.clone();
    doc.timeline.as_mut().unwrap().fps = 30.;
    unchanged(doc, Unsupported);
    let mut doc = base.clone();
    doc.timeline.as_mut().unwrap().playback = [0, 35];
    unchanged(doc, Unsupported);
    base.timeline = None;
    unchanged(base, Unsupported);
}

#[test]
fn damaged_or_disagreeing_second_mixer_and_external_alias_fail_atomically() {
    let mut doc = promoted();
    move_second(&mut doc);
    let mut broken = doc.clone();
    broken.foreign.chunks[1].data[61] ^= 1;
    unchanged(broken, Unsupported);

    let mut stale = doc.clone();
    let mut other = sample(true, 15.);
    add_mixer(&mut other, false, &binary(false, 20.));
    stale.foreign.chunks[1] = other.foreign.chunks.pop().unwrap();
    unchanged(stale, Unsupported);

    let mut tail = doc.clone();
    let data = &mut tail.foreign.chunks[1].data;
    data.push(42);
    let len = data.len();
    data[48..56].copy_from_slice(&((len - 56) as u64).to_be_bytes());
    data[56..60].copy_from_slice(&word(len - 60));
    unchanged(tail, Unsupported);

    let alias = Blob(doc.foreign.chunks[0].data[8..48].to_vec());
    doc.foreign
        .tables
        .push(table("Unrelated", vec![("ExternalData", alias)]));
    unchanged(doc, Unsupported);
}

#[test]
fn sample_positions_use_the_full_native_clock_precision() {
    let fps = 24.0000005;
    let mut doc = sample(true, 15.);
    doc.foreign.tables[1].rows[0].1[5] = Value::Real(fps);
    assert!(doc.import_native_timeline());
    move_second(&mut doc);
    assert_eq!(doc.sync_native_timing(), Changed);
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(
        &doc.foreign.chunks[0].data[60..],
        8192,
    )
    .unwrap();
    assert_eq!(raw, binary(true, 11. * 60. / fps));
}

#[test]
fn a_rounding_failure_in_the_single_array_cancels_the_double_array_too() {
    let mut doc = with_mixer(true, &binary_at(true, 15., 1.5));
    let time = &mut doc.foreign.tables[1].rows[0].1;
    time[5] = Integer(1000); // FrameRate
    time[8] = Integer(72_000); // BiggestEndFrame
    add_mixer(&mut doc, false, &binary_at(false, 15., 1.5));
    assert!(doc.import_native_timeline());
    // 82.5015 ticks becomes frame 55001.00199 in Single precision,
    // beyond the 0.001 frame tolerance of the import path.
    sequence(&mut doc.root.children[0])[1].frame = 55_001;
    unchanged(doc.clone(), Unsupported);
    sequence(&mut doc.root.children[0])[1].frame = 55_000;
    assert_eq!(doc.sync_native_timing(), Changed);
    assert_eq!(doc.sync_native_timing(), Identical);
}

#[test]
fn a_later_invalid_track_cancels_all_prior_replacements() {
    let mut doc = promoted();
    move_second(&mut doc);
    let mut later = doc.layers()[0].clone();
    later.uuid = "2222222222-2222-2222-2222-2222222222".into();
    doc.root.children.push(later);
    let track = &mut doc.foreign.tables[2];
    let mut second = track.rows[0].1.clone();
    second[0] = Integer(12);
    second[4] = Blob(vec![0x22; 16]);
    track.rows[0].1[5] = Integer(12);
    track.rows.push((2, second));
    // Both tracks resolve, but the chunks are shared.
    unchanged(doc.clone(), Unsupported);
    doc.foreign.tables[2].rows[1].1[4] = Blob(vec![0x33; 16]);
    unchanged(doc, Unsupported);
}

#[test]
#[ignore = "set SUE_CLIP_TUTORIAL to CSP tutorial.clip"]
fn tutorial_retimed_keys_reopen_from_native_mixers_without_sue_parts() {
    let path = std::env::var_os("SUE_CLIP_TUTORIAL").unwrap();
    let bytes = std::fs::read(path).unwrap();
    let mut doc = clip::read(&bytes).unwrap();
    assert!(doc.import_native_timeline());
    assert_eq!(doc.sync_native_timing(), Identical);
    let mut expected = Vec::new();
    for layer in &mut doc.root.children {
        let frame = match layer.name.as_str() {
            "A" => 11,
            "A_clean" => 7,
            _ => continue,
        };
        sequence(layer)[1].frame = frame;
        expected.push((layer.name.clone(), cels(layer).to_vec()));
    }
    assert_eq!(expected.len(), 2);
    // All four animation folders and their original mixer data must
    // survive a failed save with one invalid late edit.
    let last = doc
        .root
        .children
        .iter_mut()
        .find(|layer| layer.name == "A_clean Copy 2")
        .unwrap();
    sequence(last)[1].frame = 0;
    // Compare all retained chunks without a second copy of any bitmap.
    let signatures = |doc: &ClipDocument| {
        doc.foreign
            .chunks
            .iter()
            .map(|chunk| {
                (
                    chunk.kind,
                    chunk.data.len(),
                    sue_core::codec::crc32(&chunk.data),
                )
            })
            .collect::<Vec<_>>()
    };
    let chunks = signatures(&doc);
    assert_eq!(doc.sync_native_timing(), Unsupported);
    assert_eq!(signatures(&doc), chunks);
    let last = doc
        .root
        .children
        .iter_mut()
        .find(|layer| layer.name == "A_clean Copy 2")
        .unwrap();
    sequence(last)[1].frame = 6;
    assert_eq!(doc.sync_native_timing(), Changed);
    assert_eq!(
        signatures(&doc)
            .iter()
            .zip(&chunks)
            .filter(|(a, b)| a != b)
            .count(),
        4
    );
    assert_eq!(doc.sync_native_timing(), Identical);
    let reopened = native_only(doc);
    for (name, keys) in expected {
        let row = reopened
            .layers()
            .iter()
            .find(|layer| layer.name == name)
            .unwrap();
        assert_eq!(cels(row), keys.as_slice());
    }
}
