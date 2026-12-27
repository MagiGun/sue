use super::*;
use crate::clip::{self, ClipBitmap, ClipChunk};
use crate::sqlite::Value::{Blob, Integer, Text};

mod retiming;

// A two-key CMT fixture made from scratch. The child order is deliberately
// the opposite of the exposure order. Include a raster and a folder cel.
const STRINGS: &[&str] = &[
    "null",
    "Byte",
    "Double",
    "Int32",
    "Double[]",
    "Single[]",
    "String[]",
    "Byte[]",
    "document",
    "General",
    "ActionNodeClip",
    "TimeClip",
    "MotionClip",
    "Start",
    "End",
    "Rate",
    "TimeInfo",
    "MotionBlend",
    "ShiftBlend",
    "NextBlend",
    "BlendEnable",
    "AnimInfo",
    "Param",
    "Name",
    "ImageCelName",
    "Tag",
    "FCurve",
    "Type",
    "Frame",
    "Value",
    "LeftSlope",
    "RightSlope",
    "Interp",
    "Constant",
    "ReviseConstant",
    "A",
    "B",
];

fn word(n: usize) -> [u8; 4] {
    (n as u32).to_le_bytes()
}

fn index(text: &str) -> [u8; 4] {
    word(STRINGS.iter().position(|&s| s == text).unwrap())
}

fn binary(wide: bool, second: f64) -> Vec<u8> {
    binary_at(wide, second, 60.)
}

fn binary_at(wide: bool, second: f64, rate: f64) -> Vec<u8> {
    document(wide, second, rate, "document", 1)
}

fn document(wide: bool, second: f64, rate: f64, root: &str, branches: usize) -> Vec<u8> {
    let node = |name, ty, payload: Vec<u8>, attrs: &[(&str, &str)], children: Vec<Vec<u8>>| {
        let mut data = Vec::new();
        if wide {
            let fields = 20 + payload.len();
            data.extend(word(16));
            data.extend(word(fields));
            data.extend(word(fields + 4 + 8 * attrs.len()));
        }
        data.extend(index(name));
        data.extend(index(ty));
        data.extend(payload);
        data.extend(word(attrs.len()));
        for (k, v) in attrs {
            data.extend(index(k));
            data.extend(index(v));
        }
        data.extend(word(children.len()));
        data.extend(children.concat());
        data
    };
    let group = |name, children| node(name, "null", vec![], &[], children);
    let number = |name, n: f64| node(name, "Double", n.to_le_bytes().to_vec(), &[], vec![]);
    let range = |name| {
        group(
            name,
            vec![
                number("Start", 0.),
                number("End", 90.),
                number("Rate", rate),
            ],
        )
    };
    let numbers = |name, second: f64| {
        let mut data = word(2).to_vec();
        for n in [0., second] {
            if wide {
                data.extend(n.to_le_bytes());
            } else {
                data.extend((n as f32).to_le_bytes());
            }
        }
        node(
            name,
            if wide { "Double[]" } else { "Single[]" },
            data,
            &[],
            vec![],
        )
    };
    let strings = |name, a, b| {
        node(
            name,
            "String[]",
            [word(2), index(a), index(b)].concat(),
            &[],
            vec![],
        )
    };
    let curve = node(
        "FCurve",
        "null",
        vec![],
        &[("Type", "ImageCelName")],
        vec![
            numbers("Frame", second),
            numbers("Value", 1.),
            numbers("LeftSlope", 0.),
            numbers("RightSlope", 0.),
            strings("Interp", "Constant", "Constant"),
            node(
                "ReviseConstant",
                "Byte[]",
                vec![2, 0, 0, 0, 1, 1],
                &[],
                vec![],
            ),
            strings("Tag", "B", "A"),
        ],
    );
    let param = node(
        "Param",
        "Int32",
        word(0).to_vec(),
        &[("Name", "ImageCelName"), ("Tag", "B")],
        vec![],
    );
    let action = group(
        "ActionNodeClip",
        vec![
            range("TimeClip"),
            range("MotionClip"),
            group(
                "MotionBlend",
                vec![
                    number("ShiftBlend", 0.),
                    number("NextBlend", 0.),
                    node("BlendEnable", "Byte", vec![0], &[], vec![]),
                ],
            ),
            group("TimeInfo", vec![number("Rate", rate)]),
            group("AnimInfo", vec![param, curve]),
        ],
    );
    let mut body = word(STRINGS.len()).to_vec();
    for s in STRINGS {
        let s = if *s == "document" { root } else { *s };
        body.push(s.len() as u8);
        body.extend(s.as_bytes());
    }
    body.extend(group(
        "document",
        vec![group("General", vec![action]); branches],
    ));
    let mut data = if wide {
        b"cmt 0110binc"
    } else {
        b"cmt 0100binc"
    }
    .to_vec();
    data.extend(sue_core::codec::crc32(&body).to_le_bytes());
    data.extend(body);
    data
}

fn table(name: &str, row: Vec<(&str, Value)>) -> ClipTable {
    let (columns, values) = row.into_iter().map(|(k, v)| (k.to_owned(), v)).unzip();
    ClipTable {
        name: name.to_owned(),
        sql: String::new(),
        columns,
        rows: vec![(1, values)],
    }
}

fn sample(wide: bool, second: f64) -> ClipDocument {
    with_mixer(wide, &binary(wide, second))
}

fn with_mixer(wide: bool, data: &[u8]) -> ClipDocument {
    let mut doc = ClipDocument::new(8, 8, 72.);
    let mut folder = ClipLayer::folder("Ink");
    folder.uuid = "1111111111-1111-1111-1111-1111111111".into();
    folder.columns.push(("AnimationFolder".into(), Integer(1)));
    folder
        .children
        .push(ClipLayer::raster("A", 2, -1, ClipBitmap::empty(8, 8)));
    folder.children.push(ClipLayer::folder("B"));
    doc.root.children.push(folder);
    doc.foreign.tables.push(table(
        "AnimationCutBank",
        vec![
            ("MainId", Integer(2)),
            ("FirstTimeLine", Integer(1)),
            ("CurrentIndex", Integer(0)),
            ("Enable", Integer(1)),
        ],
    ));
    doc.foreign.tables.push(table(
        "TimeLine",
        vec![
            ("MainId", Integer(1)),
            ("BankId", Integer(2)),
            ("NextTimeLine", Integer(0)),
            ("TimeLineName", Text("Scene".into())),
            ("FirstTrack", Integer(8)),
            ("FrameRate", Integer(24)),
            ("StartFrame", Integer(2)),
            ("EndFrame", Integer(36)),
            ("BiggestEndFrame", Integer(72)),
        ],
    ));
    doc.foreign.tables.push(table(
        "Track",
        vec![
            ("MainId", Integer(8)),
            ("BankId", Integer(2)),
            ("ItemId", Integer(1)),
            ("TrackKind", Integer(2000)),
            ("LayerUuidWithTrack", Blob(vec![0x11; 16])),
            ("TrackNextIndex", Integer(0)),
        ],
    ));
    add_mixer(&mut doc, wide, data);
    doc
}

fn add_mixer(doc: &mut ClipDocument, wide: bool, data: &[u8]) {
    let id = format!("extrnlid{:032x}", doc.foreign.chunks.len() + 1);
    let key = if wide {
        "TrackActionMixer2"
    } else {
        "TrackActionMixer"
    };
    let table = &mut doc.foreign.tables[2];
    table.columns.extend([key.into(), format!("{key}Size")]);
    table.rows[0]
        .1
        .extend([Blob(id.as_bytes().to_vec()), Integer(data.len() as i64)]);
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(data, 3);
    let mut chunk = 40_u64.to_be_bytes().to_vec();
    chunk.extend(id.as_bytes());
    chunk.extend(((packed.len() + 4) as u64).to_be_bytes());
    chunk.extend(word(packed.len()));
    chunk.extend(packed);
    doc.foreign.chunks.push(ClipChunk {
        kind: *b"Exta",
        data: chunk,
    });
}

fn reject(mut doc: ClipDocument) {
    let original = doc.clone();
    assert!(!doc.import_native_timeline());
    assert_eq!(doc, original);
}

fn cels(layer: &ClipLayer) -> &[ClipCel] {
    let Some(ClipContent::AnimationFolder(folder)) = &layer.content else {
        panic!("expected an animation folder")
    };
    &folder.cels
}

#[test]
fn native_exposures_use_names_and_the_mixer_clock_and_keep_the_original_data() {
    for wide in [false, true] {
        let mut doc = sample(wide, 15.);
        let original = doc.clone();
        assert!(doc.import_native_timeline());
        let time = doc.timeline.as_ref().unwrap();
        assert_eq!((time.fps, time.frames, time.playback), (24., 72, [2, 35]));
        assert_eq!(
            cels(&doc.layers()[0]),
            [
                ClipCel {
                    frame: 0,
                    child: Some(1)
                },
                ClipCel {
                    frame: 6,
                    child: Some(0)
                },
                ClipCel {
                    frame: 36,
                    child: None
                },
            ]
        );
        assert!(!doc.import_native_timeline());
        doc.timeline = None;
        doc.root.children[0].content = None;
        assert_eq!(doc, original);
    }
}

#[test]
fn stale_or_ambiguous_native_assignments_never_replace_existing_data() {
    let doc = sample(true, 15.);
    let mut bad = doc.clone();
    bad.root.children[0].children[0].name = "B".into();
    reject(bad);
    let mut bad = doc.clone();
    bad.root.children[0].children.pop();
    reject(bad);
    let mut bad = doc.clone();
    bad.root.children.push(doc.layers()[0].clone());
    reject(bad);
    let mut bad = doc.clone();
    bad.foreign.tables[2].rows[0].1[5] = Integer(8);
    reject(bad);
    let mut bad = doc.clone();
    add_mixer(&mut bad, false, &binary(false, 30.));
    reject(bad);
    let mut bad = doc.clone();
    bad.timeline = Some(plan(&doc, false).unwrap().timeline);
    reject(bad);
    for second in [0., -5., 13., 90., f64::NAN] {
        reject(sample(true, second));
    }
}

#[test]
fn only_document_roots_with_one_general_branch_are_mixer_trees() {
    for wide in [false, true] {
        for name in ["document", "studiodocument"] {
            let data = document(wide, 15., 60., name, 1);
            assert_eq!(tree::parse(&data, wide).unwrap().name, name);
            let mut doc = with_mixer(wide, &data);
            assert!(doc.import_native_timeline());
            let Some(ClipContent::AnimationFolder(folder)) = &mut doc.root.children[0].content
            else {
                panic!("missing folder");
            };
            folder.cels[1].frame = 11;
            assert_eq!(doc.sync_native_timing(), NativeTiming::Changed);
            let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(
                &doc.foreign.chunks[0].data[60..],
                8192,
            )
            .unwrap();
            assert_eq!(raw, document(wide, 27.5, 60., name, 1));
        }
        for name in [
            "",
            "drawing",
            "documentary",
            "Document",
            "a2document",
            "StudioDocument",
            "doc-document",
            "abc\0document",
            "édocument",
            "documentdocument",
            "toolongdocument",
        ] {
            let data = document(wide, 15., 60., name, 1);
            assert!(tree::parse(&data, wide).is_none(), "{name:?}");
            reject(with_mixer(wide, &data));
        }
        for count in [0, 2] {
            let data = document(wide, 15., 60., "document", count);
            assert!(tree::parse(&data, wide).is_none());
            reject(with_mixer(wide, &data));
        }
    }
}

#[test]
fn broken_lengths_checksums_types_and_offsets_do_not_produce_a_timeline() {
    let doc = sample(true, 15.);
    let mut too_big = doc.clone();
    too_big.foreign.tables[2].rows[0].1[7] = Integer(i64::MAX);
    reject(too_big);
    for offset in [48, 56, 60] {
        let mut bad = doc.clone();
        bad.foreign.chunks[0].data[offset] ^= 0x40;
        reject(bad);
    }
    let mut duplicate = doc.clone();
    duplicate.foreign.chunks.push(doc.foreign.chunks[0].clone());
    reject(duplicate);
    let data = binary(true, 15.);
    for end in 0..data.len() {
        assert!(tree::parse(&data[..end], true).is_none());
    }
    let start = 20 + STRINGS.iter().map(|s| s.len() + 1).sum::<usize>();
    for offset in [16, start, start + 4, start + 8, start + 12, start + 16] {
        let mut bad = data.clone();
        bad[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let crc = sue_core::codec::crc32(&bad[16..]);
        bad[12..16].copy_from_slice(&crc.to_le_bytes());
        assert!(tree::parse(&bad, true).is_none());
    }
}

/// Only a local copy of the tutorial is needed. The test writes no files.
#[test]
#[ignore = "set SUE_CLIP_TUTORIAL to CSP tutorial.clip"]
fn tutorial_native_tracks_recover_all_twenty_eight_exposures() {
    let Some(path) = std::env::var_os("SUE_CLIP_TUTORIAL") else {
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let mut doc = clip::read(&bytes).unwrap();
    assert!(doc.timeline.is_none());
    let neutral = clip::write(&doc).unwrap();
    assert!(doc.import_native_timeline());
    let time = doc.timeline.as_ref().unwrap();
    assert_eq!(
        (time.name.as_str(), time.fps, time.frames, time.playback),
        ("Timeline 1", 24., 72, [0, 35])
    );
    let mut total = 0;
    for (name, frames) in [
        ("A", &[0, 12, 17, 23][..]),
        ("A_clean", &[0, 6, 9, 12, 15, 17, 20, 23]),
        ("A_clean Copy", &[0, 6, 9, 12, 15, 17, 20, 23]),
        ("A_clean Copy 2", &[0, 6, 9, 12, 15, 17, 20, 23]),
    ] {
        let folder = doc.layers().iter().find(|l| l.name == name).unwrap();
        let keys = cels(folder);
        assert_eq!(keys.len(), frames.len() + usize::from(name != "A"));
        for (i, frame) in frames.iter().enumerate() {
            assert_eq!(keys[i].frame, *frame);
            let layer = &folder.children[keys[i].child.unwrap() as usize];
            assert_eq!(layer.name, (i + 1).to_string());
            if layer.id == 116 {
                assert_eq!(layer.offset, [1005, 84]);
                assert_eq!(layer.render_offset, [-1005, -84]);
            }
            total += 1;
        }
        if name != "A" {
            assert_eq!(
                keys.last(),
                Some(&ClipCel {
                    frame: 36,
                    child: None
                })
            );
        }
    }
    assert_eq!(total, 28);
    // No synthesized parts in a plain read/write. The retained native
    // records still describe the same assignments after the rewrite.
    let mut again = clip::read(&neutral).unwrap();
    assert!(again.timeline.is_none());
    assert!(again.import_native_timeline());
    assert_eq!(again.timeline, doc.timeline);
    for (left, right) in doc.layers().iter().zip(again.layers()) {
        assert_eq!(left.content, right.content);
    }
}
