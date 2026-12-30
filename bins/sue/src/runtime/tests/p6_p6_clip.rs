//! A `.clip` in Clip Studio's own storage, through the real Sue Paint:
//! a file Clip Studio saved (no Sue tables in it, no pixels stored for
//! its text and vector layers) opens with its fill, text and vector
//! layers live and drawn, and Save, Export to the .clip writes them back
//! in Clip Studio's own storage.

use super::*;
use sue_io::clip::{
    ClipAlign, ClipBitmap, ClipContent, ClipDocument, ClipFill, ClipLayer, ClipLine, ClipPoint,
    ClipText, ClipTextRun, ClipVector, column,
};
use sue_io::sqlite::Value;

fn paint() -> AppletId {
    AppletId::new(sue_paint::ID).unwrap()
}

/// A `.clip` as Clip Studio saves one: a fill, a text and a vector layer
/// written only in Clip Studio's own storage, with no pixels stored for
/// the text and the lines.
fn saved_by_clip_studio(width: u32, height: u32) -> Vec<u8> {
    let mut doc = ClipDocument::new(width, height, 72.0);
    let text = ClipContent::Text(ClipText {
        runs: vec![ClipTextRun {
            text: "Hello".to_owned(),
            font: "Tahoma".to_owned(),
            size: 30.0,
            color: [255, 0x32, 0x64, 255],
            bold: false,
            italic: false,
            underline: false,
            strike: false,
        }],
        at: [40.0, 30.0],
        frame: None,
        vertical: false,
        align: ClipAlign::Start,
        line_spacing: 1.0,
    });
    let line = ClipLine {
        points: (0..6)
            .map(|i| ClipPoint {
                at: [20.0 + 30.0 * i as f32, 120.0 - 10.0 * i as f32],
                pressure: 1.0,
                width: [0.0, 0.6, 1.0, 1.0, 0.6, 0.0][i],
                opacity: 1.0,
                corner: false,
            })
            .collect(),
        width: 5.0,
        color: [0, 0, 0, 255],
        brush: String::new(),
        closed: false,
    };
    for (name, content) in [
        (
            "Fill 1",
            ClipContent::Fill(ClipFill {
                color: [230, 240, 255, 255],
            }),
        ),
        ("Hello", text),
        (
            "Layer 3",
            ClipContent::Vector(ClipVector { lines: vec![line] }),
        ),
    ] {
        let mut layer = ClipLayer::generated(name, content, 0, 0, ClipBitmap::empty(width, height));
        layer.pixels = Some(ClipBitmap::empty(width, height));
        doc.root.children.push(layer);
    }
    // Written once with Sue's parts, then as Clip Studio keeps it: its
    // own columns only.
    let mut kept = sue_io::clip::read(&sue_io::clip::write(&doc).unwrap()).unwrap();
    for layer in &mut kept.root.children {
        layer.content = None;
    }
    sue_io::clip::write(&kept).unwrap()
}

/// Three lines of lettering on one text layer, as Clip Studio keeps
/// them: the first in the layer's own columns, the others in arrays.
fn three_lines(width: u32, height: u32) -> Vec<u8> {
    let mut doc = ClipDocument::new(width, height, 72.0);
    let mut layer = ClipLayer::raster("Lettering", 0, 0, ClipBitmap::empty(1, 1));
    (layer.pixels, layer.layer_type) = (None, sue_io::clip::native::DRAWN);
    let keys = ["TextLayerString", "TextLayerAttributes"];
    let mut arrays = [Vec::new(), Vec::new()];
    for (i, words) in ["Who goes there?", "It is me!", "Come in."]
        .iter()
        .enumerate()
    {
        let text = ClipText {
            runs: vec![ClipTextRun {
                text: (*words).to_owned(),
                font: "Tahoma".to_owned(),
                size: 36.0,
                color: [0, 0, 0, 255],
                bold: false,
                italic: false,
                underline: false,
                strike: false,
            }],
            at: [40.0, 30.0 + 130.0 * i as f32],
            frame: None,
            vertical: false,
            align: ClipAlign::Start,
            line_spacing: 1.0,
        };
        let blobs = sue_io::clip::native::text_blobs(&text, 72.0);
        for ((key, item), array) in keys
            .iter()
            .zip([blobs.string, blobs.attributes])
            .zip(&mut arrays)
        {
            if i == 0 {
                layer.columns.push(((*key).to_owned(), Value::Blob(item)));
            } else {
                array.extend((item.len() as u32).to_le_bytes());
                array.extend(item);
            }
        }
    }
    for (key, array) in keys.iter().zip(arrays) {
        layer
            .columns
            .push((format!("{key}Array"), Value::Blob(array)));
    }
    doc.root
        .children
        .push(ClipLayer::paper("Paper", [255; 3], width, height));
    doc.root.children.push(layer);
    sue_io::clip::write(&doc).unwrap()
}

/// Every text layer of the open picture: its id, its words and the middle
/// of them in picture pixels.
fn lettered(driver: &PaintDriver) -> Vec<(sue_core::EntityId, String, [f32; 2])> {
    let picture = driver
        .runtime
        .applets
        .get(&paint())
        .and_then(|applet| applet.focus())
        .expect("a canvas is open");
    let arena = &driver.runtime.engine.world.arena;
    sue_paint::doc::layers(arena, picture)
        .into_iter()
        .filter_map(|info| {
            let entity = arena.get_by_id(info.id).ok()?;
            let read = |key| {
                let value = entity.property(key).and_then(sue_core::Value::as_str);
                value.map(str::to_owned)
            };
            let words = read("text.content")?;
            let area: Vec<f32> = read("text.box")?
                .split(',')
                .filter_map(|side| side.parse().ok())
                .collect();
            let [x0, y0, x1, y1] = area[..] else {
                return None;
            };
            Some((info.id, words, [(x0 + x1) / 2.0, (y0 + y1) / 2.0]))
        })
        .collect()
}

#[test]
fn p6_clip_a_click_on_a_line_of_a_layer_with_several_edits_that_line() {
    let mut driver = PaintDriver::new("p6-clip-lines");
    std::fs::create_dir_all(&driver.root).unwrap();
    let path = driver.root.join("Lettering.clip");
    let bytes = three_lines(480, 420);
    std::fs::write(&path, &bytes).unwrap();
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(paint()), "open", "Open"),
            path: path.clone(),
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(20);
    let lines = lettered(&driver);
    let words: Vec<&str> = lines.iter().map(|(_, words, _)| words.as_str()).collect();
    assert_eq!(words, ["Who goes there?", "It is me!", "Come in."]);
    // The layer looks like one until its folder is opened.
    assert!(driver.rect_of("Lettering").is_some());
    assert!(driver.rect_of("Come in.").is_none());
    driver.command("tool.text");
    driver.settle(2);
    // The canvas is fitted, so its middle is the picture's.
    let middle = paint_middle(&driver.runtime);
    let click = |driver: &mut PaintDriver, [x, y]: [f32; 2]| {
        let zoom = p6_brush_engine::zoom(driver);
        let at = middle + vec2(x - 240.0, y - 210.0) * zoom;
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        driver.step(vec![egui::Event::PointerMoved(at), press(true)]);
        driver.step(vec![press(false)]);
        driver.settle(2);
    };
    click(&mut driver, lines[1].2);
    driver.step(vec![key(egui::Key::End, egui::Modifiers::NONE)]);
    driver.step(vec![egui::Event::Text(" Open up.".to_owned())]);
    driver.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    driver.settle(2);
    let after = lettered(&driver);
    assert_eq!(after.len(), 3);
    assert_eq!(after[1].0, lines[1].0);
    assert_eq!(after[1].1, "It is me! Open up.");
    assert_eq!((&after[0], &after[2]), (&lines[0], &lines[2]));
    driver.step(vec![key(egui::Key::S, egui::Modifiers::COMMAND)]);
    driver.settle(6);
    driver.click_text("Export to the .clip");
    let [before, written] = [bytes, std::fs::read(&path).unwrap()]
        .map(|bytes| sue_io::clip::read(&bytes).unwrap().root.children.remove(1));
    assert!(!written.is_folder());
    let split = |layer| sue_io::clip::native::boxes::split(layer).unwrap().lines;
    let (before, written) = (split(&before), split(&written));
    assert_eq!(written[0].columns, before[0].columns);
    assert_eq!(written[2].columns, before[2].columns);
    let Some(ClipContent::Text(text)) = &written[1].content else {
        panic!("a text");
    };
    assert_eq!(text.plain(), "It is me! Open up.");
}

#[test]
fn p6_clip_a_file_clip_studio_saved_opens_live_and_exports_back_in_its_storage() {
    let mut driver = PaintDriver::new("p6-clip");
    std::fs::create_dir_all(&driver.root).unwrap();
    let path = driver.root.join("From Clip Studio.clip");
    std::fs::write(&path, saved_by_clip_studio(240, 160)).unwrap();
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(paint()), "open", "Open"),
            path: path.clone(),
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(20);
    // The Layer palette lists the three layers.
    for name in ["Fill 1", "Hello", "Layer 3"] {
        assert!(driver.rect_of(name).is_some(), "{name} is listed");
    }
    let picture = driver
        .runtime
        .applets
        .get(&paint())
        .and_then(|applet| applet.focus())
        .expect("a canvas is open");
    let arena = &driver.runtime.engine.world.arena;
    let layer = |name: &str| {
        sue_paint::doc::layers(arena, picture)
            .into_iter()
            .find(|info| info.name == name)
            .unwrap_or_else(|| panic!("a layer named {name}"))
            .id
    };
    let class = |name: &str| arena.get_by_id(layer(name)).unwrap().class().to_owned();
    assert_eq!(class("Fill 1"), sue_paint::doc::FILL_LAYER);
    assert_eq!(class("Hello"), sue_paint::doc::TEXT);
    assert_eq!(class("Layer 3"), sue_paint::vector::CLASS);
    // Clip Studio stored no pixels for the words and the line: Sue drew
    // them.
    for name in ["Hello", "Layer 3"] {
        let shows = sue_paint::doc::raster(arena, layer(name))
            .and_then(|raster| raster.bytes().map(<[u8]>::to_vec))
            .is_some_and(|bytes| bytes.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        assert!(shows, "{name} is drawn");
    }
    // Save asks, then exports back to the .clip, in Clip Studio's own
    // storage.
    driver.step(vec![key(egui::Key::S, egui::Modifiers::COMMAND)]);
    driver.settle(6);
    driver.click_text("Export to the .clip");
    let written = sue_io::clip::read(&std::fs::read(&path).unwrap()).unwrap();
    let find = |name: &str| {
        written
            .all_layers()
            .into_iter()
            .find(|layer| layer.name == name)
            .unwrap()
            .clone()
    };
    let has = |name: &str, key: &str| {
        column(&find(name).columns, key).is_some_and(|value| *value != Value::Null)
    };
    assert!(has("Fill 1", "GradationFillInfo"));
    assert!(has("Hello", "TextLayerAttributes"));
    assert!(has("Layer 3", "VectorNormalStrokeIndex"));
    assert!(matches!(
        find("Layer 3").content,
        Some(ClipContent::Vector(_))
    ));
}
