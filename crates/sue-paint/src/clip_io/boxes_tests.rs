//! A Clip Studio text layer with several boxes: each box is a text layer
//! in Sue, and all of them are one layer in the file again.

use super::{Report, encode_with_report, open};
use crate::anim::{self, setup};
use crate::composite::{RenderOptions, flatten};
use crate::doc;
use crate::effects;
use crate::lettering::{Lettering, retext};
use sue_core::{Arena, EntityId, ReversibleTransaction, SueFile, Time};
use sue_io::clip::native::boxes;
use sue_io::clip::{
    ClipAlign, ClipBitmap, ClipContent, ClipDocument, ClipEffects, ClipLayer, ClipMask, ClipText,
    ClipTextRun, ClipTimeline, column, native, read, write,
};
use sue_io::sqlite::Value as Sql;
use sue_model::{Clip, picture};

const SIZE: [u32; 2] = [200, 120];

fn text(words: &str, y: f32) -> ClipText {
    ClipText {
        runs: vec![ClipTextRun {
            text: words.to_owned(),
            font: "Tahoma".to_owned(),
            size: 14.0,
            color: [10, 20, 30, 255],
            bold: false,
            italic: false,
            underline: false,
            strike: false,
        }],
        at: [12.0, y],
        frame: None,
        vertical: false,
        align: ClipAlign::Start,
        line_spacing: 1.0,
    }
}

/// A layer as Clip Studio keeps one: no pixels, the first box in the
/// columns of a text layer and the others in the arrays, the short lists
/// one after another in the column of the first.
fn lettering(words: &[&str]) -> ClipLayer {
    let mut layer = ClipLayer::generated(
        "Lettering",
        ClipContent::Text(text(words[0], 5.0)),
        0,
        0,
        ClipBitmap::empty(1, 1),
    );
    layer.pixels = None;
    layer.layer_type = native::DRAWN;
    layer.opacity = 128;
    let mut arrays = [Vec::new(), Vec::new()];
    let mut short = Vec::new();
    for (i, words) in words.iter().enumerate() {
        let blobs = native::text_blobs(&text(words, 5.0 + 30.0 * i as f32), 72.0);
        short.extend(blobs.add);
        let items = [blobs.string, blobs.attributes];
        for ((key, item), array) in ["String", "Attributes"]
            .into_iter()
            .zip(items)
            .zip(&mut arrays)
        {
            if i == 0 {
                layer
                    .columns
                    .push((format!("TextLayer{key}"), Sql::Blob(item)));
            } else {
                array.extend(u32::try_from(item.len()).unwrap().to_le_bytes());
                array.extend(item);
            }
        }
    }
    layer
        .columns
        .push(("TextLayerAddAttributesV01".into(), Sql::Blob(short)));
    for (key, array) in ["String", "Attributes"].into_iter().zip(arrays) {
        layer
            .columns
            .push((format!("TextLayer{key}Array"), Sql::Blob(array)));
    }
    layer
        .columns
        .push(("LayerFromTheFuture".into(), Sql::Integer(7)));
    layer
}

fn page(layer: ClipLayer) -> ClipDocument {
    let mut doc = ClipDocument::new(SIZE[0], SIZE[1], 72.0);
    let ink = ClipLayer::raster("Ink", 0, 0, ClipBitmap::color(SIZE[0], SIZE[1], &[]));
    doc.root.children = vec![ink.clone(), layer, ink];
    read(&write(&doc).unwrap()).unwrap()
}

fn opened(doc: &ClipDocument) -> (Arena, EntityId, Report) {
    let (mut edit, picture, report) = open(&write(doc).unwrap(), "Page", "Open").unwrap();
    let mut arena = Arena::new();
    edit.apply(&mut arena).unwrap();
    (arena, picture, report)
}

fn saved(arena: &Arena, picture: EntityId) -> (ClipDocument, Report) {
    let (bytes, report) = encode_with_report(arena, picture).unwrap();
    (read(&bytes).unwrap(), report)
}

fn texts(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    doc::layers(arena, picture)
        .into_iter()
        .map(|info| info.id)
        .filter(|id| arena.get_by_id(*id).unwrap().class() == doc::TEXT)
        .collect()
}

fn words(arena: &Arena, id: EntityId) -> Lettering {
    Lettering::of(arena.get_by_id(id).unwrap()).unwrap()
}

fn retype(arena: &mut Arena, id: EntityId, from: &str, to: &str) {
    let mut lettering = words(arena, id);
    lettering.replace_words(from, to);
    retext(arena, id, &lettering, SIZE[0], SIZE[1])
        .unwrap()
        .apply(arena)
        .unwrap();
}

fn text_columns(layer: &ClipLayer) -> Vec<(&str, &Sql)> {
    let mut columns: Vec<_> = layer
        .columns
        .iter()
        .filter(|(name, value)| name.starts_with("TextLayer") && *value != Sql::Null)
        .map(|(name, value)| (name.as_str(), value))
        .collect();
    columns.sort_by_key(|(name, _)| *name);
    columns
}

fn inks(arena: &Arena, id: EntityId) -> bool {
    doc::raster(arena, id)
        .and_then(|raster| raster.bytes())
        .is_some_and(|bytes| bytes.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0))
}

#[test]
fn every_box_is_a_text_of_its_own_and_an_untouched_layer_goes_back_whole() {
    let source = page(lettering(&["First line", "Second", "Third"]));
    let (arena, picture, report) = opened(&source);
    assert!(report.exact(), "{}", report.summary());
    let lines = texts(&arena, picture);
    let found: Vec<String> = lines.iter().map(|id| words(&arena, *id).content).collect();
    assert_eq!(found, ["First line", "Second", "Third"]);
    assert!(lines.iter().all(|id| inks(&arena, *id)));
    assert_eq!(words(&arena, lines[2]).at, [12.0, 65.0]);
    let folder = doc::folder_of(&arena, lines[0]).unwrap();
    assert!(
        lines
            .iter()
            .all(|id| doc::folder_of(&arena, *id) == Some(folder))
    );
    let entity = arena.get_by_id(folder).unwrap();
    assert_eq!(entity.name(), "Lettering");
    assert!(!doc::is_open(&arena, folder));
    let opacity = entity
        .property(picture::OPACITY)
        .and_then(sue_core::Value::as_f64);
    assert_eq!(opacity, Some(0.5));
    // Through a project file as well.
    let mut project = SueFile::new();
    project.set_arena(&arena);
    let arena = SueFile::from_bytes(&project.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let (back, report) = saved(&arena, picture);
    assert!(report.exact(), "{}", report.summary());
    assert_eq!(back.layers().len(), 3);
    assert_eq!(back.layers()[1], source.layers()[1]);
}

#[test]
fn an_edited_box_goes_back_beside_the_ones_nobody_touched() {
    let source = page(lettering(&["First line", "Second", "Third"]));
    let (mut arena, picture, _) = opened(&source);
    let second = texts(&arena, picture)[1];
    retype(&mut arena, second, "Second", "A longer second");
    let (back, report) = saved(&arena, picture);
    assert!(!report.lines.iter().any(|line| line.approximated));
    let layer = &back.layers()[1];
    assert!(!layer.is_folder());
    assert_eq!((layer.name.as_str(), layer.opacity), ("Lettering", 128));
    assert_eq!(
        column(&layer.columns, "LayerFromTheFuture"),
        Some(&Sql::Integer(7))
    );
    // What Clip Studio shows until it draws the text again.
    assert!(layer.pixels.is_some());
    assert_eq!(layer.pixels_at(), [0, 0]);
    let (was, now) = (
        boxes::split(&source.layers()[1]).unwrap().lines,
        boxes::split(layer).unwrap().lines,
    );
    assert_eq!(now[0].columns, was[0].columns);
    assert_eq!(now[2].columns, was[2].columns);
    let Some(ClipContent::Text(text)) = &now[1].content else {
        panic!("a text");
    };
    assert_eq!(
        (text.plain().as_str(), text.at),
        ("A longer second", [12.0, 35.0])
    );
    // The words typed first can go too: the next ones take their place.
    let first = texts(&arena, picture)[0];
    doc::delete(first).apply(&mut arena).unwrap();
    let (back, _) = saved(&arena, picture);
    let layer = &back.layers()[1];
    assert_eq!(
        column(&layer.columns, "TextLayerString").and_then(Sql::bytes),
        Some(&b"A longer second"[..])
    );
    assert_eq!(boxes::split(layer).unwrap().lines.len(), 2);
}

#[test]
fn the_look_of_the_layer_stays_on_it() {
    let mut layer = lettering(&["First line", "Second"]);
    layer.effects = Some(ClipEffects {
        border: Some((3.0, [255, 255, 255, 255])),
        ..ClipEffects::default()
    });
    layer.mask = Some(ClipMask {
        offset: [3, 4],
        offscreen_offset: [0, 0],
        bitmap: ClipBitmap::gray(2, 2, &[0, 170, 191, 255], true),
    });
    layer.set_mask_enabled(true);
    let source = page(layer);
    let (mut arena, picture, _) = opened(&source);
    let lines = texts(&arena, picture);
    let folder = doc::folder_of(&arena, lines[0]).unwrap();
    // An outline is drawn around the words, so it is on them.
    for id in &lines {
        let outlined = arena.get_by_id(*id).unwrap().property(effects::BORDER);
        assert_eq!(outlined.and_then(sue_core::Value::as_bool), Some(true));
    }
    let (back, _) = saved(&arena, picture);
    assert_eq!(back.layers()[1], source.layers()[1]);
    // The folder's own settings are the layer's.
    doc::set(folder, picture::OPACITY, 1.0)
        .apply(&mut arena)
        .unwrap();
    let mask = doc::mask_of(&arena, folder).unwrap();
    doc::raster_mut(&mut arena, mask)
        .unwrap()
        .bytes_mut()
        .unwrap()[0] = 21;
    let (back, _) = saved(&arena, picture);
    let layer = &back.layers()[1];
    assert!(!layer.is_folder());
    assert_eq!(layer.opacity, 256);
    assert_eq!(layer.effects, source.layers()[1].effects);
    assert_eq!(text_columns(layer), text_columns(&source.layers()[1]));
    assert_eq!(
        layer.mask.as_ref().unwrap().bitmap.decode().unwrap().data[0],
        21
    );
}

#[test]
fn a_line_with_its_own_time_on_the_timeline_keeps_it() {
    let mut source = page(lettering(&["First line", "Second"]));
    source.timeline = Some(ClipTimeline {
        name: "Scene".into(),
        fps: 12.0,
        frames: 12,
        playback: [0, 11],
        tracks: vec![],
        audio: vec![],
    });
    let source = read(&write(&source).unwrap()).unwrap();
    let (mut arena, picture, _) = opened(&source);
    // Beside a timeline every layer gets a track over all of it.
    setup::give_every_layer_a_track(&arena, picture)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let (back, report) = saved(&arena, picture);
    assert_eq!(back.layers()[1], source.layers()[1]);
    assert!(report.exact(), "{}", report.summary());
    let second = texts(&arena, picture)[1];
    let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
    let track = setup::track_of_layer(&sequence, second).unwrap();
    let rate = sequence.rate;
    let at = |frame| Time::from_frames(frame, rate);
    let track = &mut sequence.tracks[track];
    track.clips_mut().clear();
    track.insert(Clip::new(second, at(3), at(4)));
    anim::set(picture, sequence, "Track")
        .apply(&mut arena)
        .unwrap();
    let (back, _) = saved(&arena, picture);
    assert!(back.layers()[1].is_folder());
    let shown = &back.timeline.as_ref().unwrap().tracks;
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].layer.0, [1, 1]);
}

#[test]
fn a_line_that_is_more_than_words_makes_the_folder_a_folder() {
    let source = page(lettering(&["First line", "Second"]));
    let (mut arena, picture, _) = opened(&source);
    let lines = texts(&arena, picture);
    doc::set(lines[1], picture::OPACITY, 0.25)
        .apply(&mut arena)
        .unwrap();
    let (back, _) = saved(&arena, picture);
    let folder = &back.layers()[1];
    assert!(folder.is_folder() && !boxes::held(folder));
    assert_eq!(folder.children.len(), 2);
    let was = boxes::split(&source.layers()[1]).unwrap().lines;
    for (line, was) in folder.children.iter().zip(&was) {
        assert_eq!(line.content, was.content);
        assert_eq!(text_columns(line), text_columns(was));
    }
    // It opens the same way again.
    let (again, page, _) = opened(&back);
    let lines = texts(&again, page);
    assert_eq!(lines.len(), 2);
    assert_eq!(words(&again, lines[1]).content, "Second");
}

/// Opens the file `SUE_CLIP_LOOK` names (read only) and says what each
/// text of it holds; writes how it looks beside `SUE_CLIP_LOOK_OUT`.
#[test]
#[ignore = "reads a .clip file a person names"]
fn a_real_file_opens_with_its_texts() {
    let Some(path) = std::env::var_os("SUE_CLIP_LOOK") else {
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let (mut edit, picture, _) = open(&bytes, "Look", "Open").unwrap();
    let mut arena = Arena::new();
    edit.apply(&mut arena).unwrap();
    for id in texts(&arena, picture) {
        let text = words(&arena, id);
        println!(
            "{:?} at {:?} size {} {:?} {:?} marks {}",
            text.content,
            text.corner(),
            text.size,
            text.font,
            text.style,
            text.runs().len()
        );
    }
    let (again, _) = saved(&arena, picture);
    let before = read(&bytes).unwrap();
    assert_eq!(again.root.children.len(), before.root.children.len());
    if let Some(out) = std::env::var_os("SUE_CLIP_LOOK_OUT") {
        let options = RenderOptions {
            paper: true,
            drafts: false,
        };
        let raster = flatten(&arena, picture, options).unwrap();
        std::fs::write(out, sue_io::encode_png(&raster).unwrap()).unwrap();
    }
}
