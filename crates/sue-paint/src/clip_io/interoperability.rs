//! Generated documents exercising the editor as well as the file codec.

use super::{Outcome, Report, encode_with_report, open};
use crate::anim::{self, setup};
use crate::doc;
use crate::effects;
use crate::filters::Filter;
use crate::lettering::Lettering;
use crate::rulers;
use sue_core::{Arena, EntityId, ReversibleTransaction, Time, UndoStack, Value};
use sue_io::clip::{
    ClipAlign, ClipBitmap, ClipContent, ClipCorrection, ClipDocument, ClipLayer, ClipText,
    ClipTextRun, ClipTimeline, column, read, write,
};
use sue_io::sqlite::Value as Sql;
use sue_model::{Clip, picture};

fn raster(name: &str) -> ClipLayer {
    ClipLayer::raster(name, 0, 0, ClipBitmap::color(64, 32, &[]))
}

fn file(layers: Vec<ClipLayer>) -> ClipDocument {
    let mut doc = ClipDocument::new(64, 32, 72.0);
    doc.root.children = layers;
    doc
}

fn opened(doc: &ClipDocument) -> (Arena, EntityId, Report) {
    let (mut edit, picture, report) = open(&write(doc).unwrap(), "Test", "Open").unwrap();
    let mut arena = Arena::new();
    edit.apply(&mut arena).unwrap();
    (arena, picture, report)
}

fn saved(arena: &Arena, picture: EntityId) -> (ClipDocument, Report) {
    let (bytes, report) = encode_with_report(arena, picture).unwrap();
    (read(&bytes).unwrap(), report)
}

fn id(arena: &Arena, picture: EntityId, name: &str) -> EntityId {
    doc::layers(arena, picture)
        .into_iter()
        .find(|layer| layer.name == name)
        .unwrap()
        .id
}

#[test]
fn edit_and_alpha_locks_survive_folders_pixels_and_unknown_flags() {
    let mut folder = ClipLayer::folder("Folder");
    folder.lock = 1;
    let mut ink = raster("Ink");
    ink.lock = 16 | 64;
    ink.columns
        .push(("UnknownTool".into(), Sql::Blob(vec![8, 7, 6])));
    folder.children.push(ink);
    let (mut arena, picture, report) = opened(&file(vec![folder]));
    let folder = id(&arena, picture, "Folder");
    let ink = id(&arena, picture, "Ink");
    assert!(picture::is_locked(arena.get_by_id(folder).unwrap()));
    assert!(!picture::is_locked(arena.get_by_id(ink).unwrap()));
    assert!(picture::is_alpha_locked(arena.get_by_id(ink).unwrap()));
    assert!(report.exact(), "{}", report.summary());
    doc::set(folder, picture::LOCKED, false)
        .apply(&mut arena)
        .unwrap();
    doc::set(ink, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    let (doc, report) = saved(&arena, picture);
    assert!(report.exact(), "{}", report.summary());
    assert_eq!(doc.layers()[0].lock, 0);
    let child = &doc.layers()[0].children[0];
    assert_eq!(child.lock, 17 | 64);
    assert_eq!(
        column(&child.columns, "UnknownTool"),
        Some(&Sql::Blob(vec![8, 7, 6]))
    );
    doc::set(ink, picture::ALPHA_LOCKED, false)
        .apply(&mut arena)
        .unwrap();
    doc::raster_mut(&mut arena, ink)
        .unwrap()
        .bytes_mut()
        .unwrap()[..4]
        .copy_from_slice(&[20, 30, 40, 255]);
    let (again, _) = saved(&arena, picture);
    let child = &again.layers()[0].children[0];
    assert_eq!(child.lock, 1 | 64);
    assert_eq!(
        &child.pixels.as_ref().unwrap().decode().unwrap().data[..4],
        &[20, 30, 40, 255]
    );
}

#[test]
fn native_filter_survives_a_rename_but_edited_levels_replace_it() {
    let mut layer = raster("Light");
    layer.layer_type = 4098;
    let record = Sql::Blob(
        [1_i32, 8, -20, 50]
            .into_iter()
            .flat_map(i32::to_be_bytes)
            .collect(),
    );
    layer
        .columns
        .push(("FilterLayerInfo".into(), record.clone()));
    let (mut arena, picture, report) = opened(&file(vec![layer]));
    let light = id(&arena, picture, "Light");
    assert!(report.lines[0].approximated);
    let entity = arena.get_by_id_mut(light).unwrap();
    assert_eq!(entity.class(), doc::CORRECTION);
    assert_eq!(
        entity
            .property(doc::CORRECTION_FILTER)
            .and_then(Value::as_str),
        Some("brightness:-0.2,0.5")
    );
    entity.set_name("Highlights");
    doc::set(light, picture::OPACITY, 0.5)
        .apply(&mut arena)
        .unwrap();
    let (doc, report) = saved(&arena, picture);
    let layer = &doc.layers()[0];
    assert!(report.exact(), "{}", report.summary());
    assert_eq!(layer.name, "Highlights");
    assert_eq!(layer.opacity, 128);
    assert_eq!(column(&layer.columns, "FilterLayerInfo"), Some(&record));

    let mut sets = [crate::filters::LEVELS_SAME; 4];
    sets[3] = [0.1, 0.9, 0.8, 0.1, 0.7];
    let filter = Filter::ChannelLevels { sets, channel: 0 };
    let text = filter.to_text().unwrap();
    doc::set(light, doc::CORRECTION_FILTER, text.clone())
        .apply(&mut arena)
        .unwrap();
    let (doc, report) = saved(&arena, picture);
    assert_eq!(report.names(Outcome::SueOnly), ["Highlights"]);
    let layer = &doc.layers()[0];
    assert!(
        column(&layer.columns, "FilterLayerInfo")
            .and_then(Sql::bytes)
            .is_none()
    );
    assert_eq!(
        layer.content,
        Some(ClipContent::Correction(ClipCorrection::ChannelLevels {
            sets
        }))
    );
    let (back, again, _) = opened(&doc);
    let light = id(&back, again, "Highlights");
    assert_eq!(
        back.get_by_id(light)
            .unwrap()
            .property(doc::CORRECTION_FILTER)
            .and_then(Value::as_str),
        Some(text.as_str())
    );
}

fn add_outline(layer: &mut ClipLayer) -> Sql {
    let mut edge: Vec<u8> = [56_u32, 2, 10]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
    edge.extend("EffectEdge".encode_utf16().flat_map(u16::to_be_bytes));
    edge.extend(1_u32.to_be_bytes());
    edge.extend(3.5_f64.to_be_bytes());
    edge.extend([0xff; 12]);
    let blob = Sql::Blob(edge);
    layer
        .columns
        .push(("LayerEffectAttached".into(), Sql::Integer(1)));
    layer.columns.push(("LayerEffectInfo".into(), blob.clone()));
    blob
}

#[test]
fn outline_becomes_editable_without_losing_the_native_blob_on_a_visibility_change() {
    let mut layer = raster("Ink");
    let blob = add_outline(&mut layer);
    let (mut arena, picture, report) = opened(&file(vec![layer]));
    let ink = id(&arena, picture, "Ink");
    let entity = arena.get_by_id(ink).unwrap();
    assert_eq!(
        entity.property(effects::BORDER).and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        entity
            .property(effects::BORDER_WIDTH)
            .and_then(Value::as_f64),
        Some(3.5)
    );
    assert!(report.lines[0].approximated);
    doc::set(ink, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    let (doc, _) = saved(&arena, picture);
    assert!(!doc.layers()[0].visible());
    assert_eq!(
        column(&doc.layers()[0].columns, "LayerEffectInfo"),
        Some(&blob)
    );
}

fn words() -> ClipText {
    ClipText {
        runs: vec![ClipTextRun {
            text: "Hello".into(),
            font: "Tahoma".into(),
            size: 12.0,
            color: [10, 20, 30, 255],
            bold: true,
            italic: true,
            underline: false,
            strike: false,
        }],
        at: [2.0, 3.0],
        frame: None,
        vertical: false,
        align: ClipAlign::Start,
        line_spacing: 1.0,
    }
}

#[test]
fn text_emphasis_is_live_and_other_languages_stay_private() {
    let mut layer = raster("Dialog");
    layer.content = Some(ClipContent::Text(words()));
    let (mut arena, picture, report) = opened(&file(vec![layer]));
    let dialog = id(&arena, picture, "Dialog");
    let lettering = Lettering::of(arena.get_by_id(dialog).unwrap()).unwrap();
    assert!(lettering.style.bold && lettering.style.italic);
    assert!(report.exact(), "{}", report.summary());
    let hidden = "private-unused-translation";
    doc::set(dialog, "sue.paint.script.draft.de", hidden)
        .apply(&mut arena)
        .unwrap();
    let (bytes, report) = encode_with_report(&arena, picture).unwrap();
    assert!(report.lines[0].approximated);
    assert!(
        !bytes
            .windows(hidden.len())
            .any(|bytes| bytes == hidden.as_bytes())
    );
    let doc = read(&bytes).unwrap();
    let Some(ClipContent::Text(text)) = &doc.layers()[0].content else {
        panic!("editable text");
    };
    assert!(text.runs[0].bold && text.runs[0].italic);
    assert_eq!(text.plain(), "Hello");
    let (again, picture, _) = opened(&doc);
    let entity = again.get_by_id(id(&again, picture, "Dialog")).unwrap();
    assert!(entity.property("sue.paint.script.draft.de").is_none());
    assert!(Lettering::of(entity).unwrap().style.italic);

    let mut mixed = words();
    let mut plain = mixed.runs[0].clone();
    plain.bold = false;
    mixed.runs.push(plain);
    let mut layer = raster("Mixed");
    layer.content = Some(ClipContent::Text(mixed));
    let (_, _, report) = opened(&file(vec![layer]));
    assert!(report.exact(), "{}", report.summary());
}

fn mixed_words() -> ClipText {
    let mut mixed = words();
    mixed.runs = [
        ("Hi ", true, false),
        ("red", false, false),
        ("!", false, true),
    ]
    .map(|(text, bold, italic)| ClipTextRun {
        text: text.into(),
        bold,
        italic,
        underline: false,
        strike: false,
        ..mixed.runs[0].clone()
    })
    .into();
    mixed
}

#[test]
fn edited_mixed_dialogue_survives_native_only_reopen_and_undo_redo() {
    let mut layer = raster("Speech");
    layer.content = Some(ClipContent::Text(mixed_words()));
    // Start with just the native records, then exercise real editor
    // replacement, project storage, export and a second native read.
    let mut source = read(&write(&file(vec![layer])).unwrap()).unwrap();
    source.root.children[0].content = None;
    let (mut arena, picture, _) = opened(&source);
    let speech = id(&arena, picture, "Speech");
    let before = Lettering::of(arena.get_by_id(speech).unwrap()).unwrap();
    assert_eq!(before.content, "Hi red!");
    assert!(before.style.bold);
    let mut edited = before.clone();
    edited.replace_words("red", "blue");
    let prior = edited.content.clone();
    edited.content.insert(0, '\u{1f642}');
    edited.follow_edit(&prior);
    let mut history = UndoStack::new();
    let change = crate::lettering::retext(&arena, speech, &edited, 64, 32).unwrap();
    history.apply(&mut arena, change).unwrap();
    let mut project = sue_core::SueFile::new();
    project.set_arena(&arena);
    let restored = sue_core::SueFile::from_bytes(&project.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(
        Lettering::of(restored.get_by_id(speech).unwrap()).unwrap(),
        edited
    );
    let (mut exported, report) = saved(&restored, picture);
    assert_eq!(report.names(Outcome::Native), ["Speech"]);
    assert!(!report.lines[0].approximated);
    let mut expected = mixed_words();
    expected.runs[0].text = "\u{1f642}Hi ".into();
    expected.runs[1].text = "blue".into();
    let layer = &mut exported.root.children[0];
    let blob = |key| column(&layer.columns, key).and_then(Sql::bytes).unwrap();
    assert_eq!(blob("TextLayerString"), expected.plain().as_bytes());
    assert_eq!(
        sue_io::clip::native::text_of(blob("TextLayerString"), blob("TextLayerAttributes")),
        Some(expected.clone())
    );
    assert_eq!(layer.content, Some(ClipContent::Text(expected)));
    layer.content = None;
    let (again, page, _) = opened(&exported);
    let back = id(&again, page, "Speech");
    assert_eq!(
        Lettering::of(again.get_by_id(back).unwrap()).unwrap(),
        edited
    );
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(
        Lettering::of(arena.get_by_id(speech).unwrap()).unwrap(),
        before
    );
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(
        Lettering::of(arena.get_by_id(speech).unwrap()).unwrap(),
        edited
    );
}

#[test]
fn edited_run_colors_sizes_and_families_stay_in_the_text_part() {
    let mut mixed = mixed_words();
    mixed.frame = Some([55.0, 30.0]);
    mixed.align = ClipAlign::Justify;
    mixed.runs[1].font = "Another Family".into();
    mixed.runs[1].size = 18.0;
    mixed.runs[1].color = [200, 110, 30, 255];
    let mut layer = raster("Styled");
    layer.content = Some(ClipContent::Text(mixed.clone()));
    let (mut arena, picture, report) = opened(&file(vec![layer]));
    assert!(report.lines[0].approximated);
    let speech = id(&arena, picture, "Styled");
    let mut edited = Lettering::of(arena.get_by_id(speech).unwrap()).unwrap();
    edited.replace_words("red", "ink");
    crate::lettering::retext(&arena, speech, &edited, 64, 32)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    mixed.runs[1].text = "ink".into();
    let (back, report) = saved(&arena, picture);
    assert!(report.lines[0].approximated);
    assert_eq!(back.layers()[0].content, Some(ClipContent::Text(mixed)));
}

#[test]
fn effect_only_edits_preserve_unmapped_native_text_attributes() {
    let mut source = raster("Caption");
    source.content = Some(ClipContent::Text(words()));
    let mut doc = read(&write(&file(vec![source])).unwrap()).unwrap();
    let before = &mut doc.root.children[0];
    let (_, Sql::Blob(attributes)) = before
        .columns
        .iter_mut()
        .find(|(key, _)| key == "TextLayerAttributes")
        .unwrap()
    else {
        panic!("missing native text records");
    };
    attributes.extend(990_u32.to_le_bytes());
    attributes.extend(3_u32.to_le_bytes());
    attributes.extend([3, 4, 5]);
    let (mut arena, picture, _) = opened(&doc);
    let caption = id(&arena, picture, "Caption");
    doc::set(caption, effects::BORDER, true)
        .apply(&mut arena)
        .unwrap();
    let (back, _) = saved(&arena, picture);
    let after = &back.layers()[0];
    assert!(after.effects.as_ref().unwrap().border.is_some());
    for name in [
        "TextLayerAttributes",
        "TextLayerAddAttributesV01",
        "MaterialContentType",
    ] {
        assert_eq!(
            column(&after.columns, name),
            column(&doc.layers()[0].columns, name)
        );
    }
}

#[test]
fn retyping_preserves_native_mask_outline_and_extra_text_boxes_until_edited() {
    use sue_io::clip::ClipMask;
    let mut layer = raster("Caption");
    layer.content = Some(ClipContent::Text(words()));
    let edge = add_outline(&mut layer);
    let extra = Sql::Blob(vec![8, 9, 10]);
    layer
        .columns
        .push(("TextLayerStringArray".into(), extra.clone()));
    layer.mask = Some(ClipMask {
        offset: [3, 4],
        offscreen_offset: [2, -1],
        bitmap: ClipBitmap::gray(2, 2, &[0, 170, 191, 255], true),
    });
    layer.set_mask_enabled(true);
    let original = read(&write(&file(vec![layer])).unwrap()).unwrap();
    let (mut arena, picture, _) = opened(&original);
    let caption = id(&arena, picture, "Caption");
    let mut text = Lettering::of(arena.get_by_id(caption).unwrap()).unwrap();
    text.replace_words("Hello", "Hi");
    crate::lettering::retext(&arena, caption, &text, 64, 32)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let (back, _) = saved(&arena, picture);
    let layer = &back.layers()[0];
    assert_eq!(
        column(&layer.columns, "TextLayerString").and_then(Sql::bytes),
        Some(b"Hi".as_slice())
    );
    assert_eq!(column(&layer.columns, "TextLayerStringArray"), Some(&extra));
    assert_eq!(column(&layer.columns, "LayerEffectInfo"), Some(&edge));
    assert!(layer.mask_enabled());
    assert_eq!(layer.mask, original.layers()[0].mask);
    assert_eq!(layer.mask_at(), Some([5, 3]));
    // Changing the padding or turning off an effect must take priority
    // over the preserved original. No old outline may come back.
    doc::set(caption, effects::BORDER, false)
        .apply(&mut arena)
        .unwrap();
    let mask = doc::mask_of(&arena, caption).unwrap();
    doc::raster_mut(&mut arena, mask)
        .unwrap()
        .bytes_mut()
        .unwrap()[0] = 21;
    let (back, _) = saved(&arena, picture);
    let layer = &back.layers()[0];
    assert!(
        column(&layer.columns, "LayerEffectInfo")
            .and_then(Sql::bytes)
            .is_none()
    );
    assert!(layer.effects.is_none());
    assert_eq!(layer.mask_at(), Some([0, 0]));
    let values = layer.mask.as_ref().unwrap().bitmap.decode().unwrap();
    assert_eq!(values.data[0], 21);
    assert_eq!(values.data[3 * 64 + 5], 0);
    assert_eq!(values.data[3 * 64 + 6], 170);
}

fn animated() -> ClipDocument {
    let mut doc = file(vec![raster("Ink")]);
    doc.timeline = Some(ClipTimeline {
        name: "Scene".into(),
        fps: 12.0,
        frames: 12,
        playback: [0, 11],
        tracks: vec![],
        audio: vec![],
    });
    doc
}

#[test]
fn guide_and_scene_changes_are_reported_even_if_the_encoded_parts_do_not_change() {
    let (mut arena, picture, _) = opened(&animated());
    let (_, report) = saved(&arena, picture);
    assert!(report.exact(), "{}", report.summary());
    doc::set(picture, rulers::GUIDES, "v:10")
        .apply(&mut arena)
        .unwrap();
    doc::set(picture, setup::SCENE, 12_i64)
        .apply(&mut arena)
        .unwrap();
    let (_, report) = saved(&arena, picture);
    assert!(
        report
            .names(Outcome::LeftOut)
            .contains(&tr!("clip-report-rulers").as_str())
    );
    assert!(
        report
            .parts
            .iter()
            .any(|line| line.name == tr!("clip-report-timeline") && line.approximated)
    );
    doc::set(picture, rulers::LINEAR, "2,2,34,2")
        .apply(&mut arena)
        .unwrap();
    doc::set(picture, rulers::LINEAR_SCALE, "4")
        .apply(&mut arena)
        .unwrap();
    let (doc, report) = saved(&arena, picture);
    assert_eq!(doc.layers()[0].rulers.len(), 1);
    assert!(
        report
            .parts
            .iter()
            .any(|line| line.name == tr!("clip-report-rulers") && line.approximated)
    );
}

#[test]
fn overlapping_and_partial_clips_keep_the_same_visible_frames() {
    let (mut arena, picture, _) = opened(&animated());
    let ink = id(&arena, picture, "Ink");
    let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
    let track = setup::track_of_layer(&sequence, ink).unwrap();
    let rate = sequence.rate;
    let at = |frame| Time::from_frames(frame, rate);
    let track = &mut sequence.tracks[track];
    track.clips_mut().clear();
    track.insert(Clip::new(ink, at(1), at(5)));
    track.insert(Clip::new(ink, at(2), at(2)));
    track.insert(Clip::new(ink, at(8) + Time::from_samples(1, 24), at(2)));
    anim::set(picture, sequence.clone(), "Track")
        .apply(&mut arena)
        .unwrap();
    let (doc, report) = saved(&arena, picture);
    assert!(report.parts.iter().any(|line| line.approximated));
    let (back, again, _) = opened(&doc);
    let restored = anim::timeline(&back, again).unwrap();
    for frame in 0..12 {
        assert_eq!(
            setup::off_clip(&sequence, frame).is_empty(),
            setup::off_clip(restored, frame).is_empty(),
            "frame {frame}"
        );
    }
}

#[test]
#[ignore = "SUE_COMIC_DIR points to two original .clip pages, read only. All edits stay in memory."]
fn local_edited_comic_reopens_with_native_lettering() {
    use sue_core::UndoStack;
    let dir = std::path::PathBuf::from(std::env::var_os("SUE_COMIC_DIR").unwrap());
    for (number, count, bold) in [(1, 6, 3), (2, 4, 0)] {
        let path = dir.join(format!("page{number:04}.clip"));
        let bytes = std::fs::read(&path).unwrap();
        let (mut load, page, _) = open(&bytes, "Local sample", "Open").unwrap();
        let mut arena = Arena::new();
        load.apply(&mut arena).unwrap();
        drop(load);
        let collect = |arena: &Arena, page| {
            let mut words: Vec<_> = doc::layers(arena, page)
                .into_iter()
                .filter_map(|l| {
                    let text = Lettering::of(arena.get_by_id(l.id).ok()?)?;
                    Some((text.content, text.style.bold, text.style.italic))
                })
                .collect();
            words.sort();
            words
        };
        let original = collect(&arena, page);
        assert_eq!(original.len(), count);
        assert_eq!(original.iter().filter(|(_, b, _)| *b).count(), bold);
        let (id, mut edited) = doc::layers(&arena, page)
            .into_iter()
            .find_map(|l| {
                let text = Lettering::of(arena.get_by_id(l.id).ok()?)?;
                (text.style.bold == (number == 1)).then_some((l.id, text))
            })
            .unwrap();
        let prior = edited.content.clone();
        edited.content.push_str(" A");
        edited.follow_edit(&prior);
        let change = crate::lettering::retext(&arena, id, &edited, 1600, 10000).unwrap();
        let mut stack = UndoStack::new();
        stack.apply(&mut arena, change).unwrap();
        let expected = collect(&arena, page);
        assert_ne!(expected, original);
        assert!(stack.undo(&mut arena).unwrap());
        assert_eq!(collect(&arena, page), original);
        assert!(stack.redo(&mut arena).unwrap());
        let (exported, report) = encode_with_report(&arena, page).unwrap();
        eprintln!("Edited page {number}. {}", report.summary());
        drop(stack);
        drop(arena);
        // Read native CSP columns independently of Sue's extra text data.
        let parsed = read(&exported).unwrap();
        let mut native = Vec::new();
        fn extract(layer: &ClipLayer, all: &mut Vec<(String, bool, bool)>) {
            let blob = |key| column(&layer.columns, key).and_then(Sql::bytes);
            if let (Some(words), Some(style)) =
                (blob("TextLayerString"), blob("TextLayerAttributes"))
                && let Some(text) = sue_io::clip::native::text_of(words, style)
            {
                let first = &text.runs[0];
                all.push((text.plain(), first.bold, first.italic));
            }
            for child in &layer.children {
                extract(child, all);
            }
        }
        extract(&parsed.root, &mut native);
        native.sort();
        assert_eq!(native, expected);
        drop(parsed);
        let (mut again, fresh, _) = open(&exported, "Reopened", "Open").unwrap();
        let mut reopened = Arena::new();
        again.apply(&mut reopened).unwrap();
        assert_eq!(collect(&reopened, fresh), expected);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}
