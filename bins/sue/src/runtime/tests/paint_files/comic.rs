//! Story import through the real File picker and its asynchronous work.
use super::*;
use sue_paint::{doc, story};

fn wait_for_comic(app: &mut PaintDriver) {
    let start = sue_core::clock::Instant::now();
    loop {
        app.step(Vec::new());
        if story::story_of(&app.runtime.engine.world.arena, canvas(&app.runtime)).is_some() {
            app.settle(5);
            break;
        }
        if let Some((why, true)) = app.runtime.shell.message() {
            panic!("Cannot open story: {why:?}");
        }
        assert!(
            start.elapsed().as_secs() < 100,
            "comic import did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn pages(app: &PaintDriver) -> Vec<sue_core::EntityId> {
    let arena = &app.runtime.engine.world.arena;
    story::pages(arena, story::story_of(arena, canvas(&app.runtime)).unwrap())
}

fn sample(name: &str) -> Vec<u8> {
    use sue_io::clip::{
        ClipAlign, ClipBitmap, ClipContent, ClipDocument, ClipLayer, ClipText, ClipTextRun,
    };
    let mut source = ClipDocument::new(300, 200, 72.);
    let mut letter = ClipLayer::raster(name, 0, 0, ClipBitmap::color(300, 200, &[]));
    letter.content = Some(ClipContent::Text(ClipText {
        runs: vec![ClipTextRun {
            text: name.to_owned(),
            font: "Tahoma".to_owned(),
            size: 20.,
            color: [0, 0, 0, 255],
            bold: true,
            italic: false,
            underline: false,
            strike: false,
        }],
        at: [10., 10.],
        frame: None,
        vertical: false,
        align: ClipAlign::Start,
        line_spacing: 1.,
    }));
    source.root.children = vec![letter];
    sue_io::clip::write(&source).unwrap()
}

#[test]
fn selected_clip_pages_keep_dialog_order_labels_and_report_on_a_new_launch() {
    let mut app = PaintDriver::fresh("paint-comic-picker");
    std::fs::create_dir_all(&app.root).unwrap();
    let first = app.root.join("Z.clip");
    let second = app.root.join("A.clip");
    std::fs::write(&first, sample("Title")).unwrap();
    std::fs::write(&second, sample("Ending")).unwrap();
    app.command("file.comic_pages");
    let picker = app.runtime.pending_pick.as_mut().unwrap();
    assert!(picker.many);
    assert!(picker.extensions.iter().any(|s| s == "cmc"));
    picker.also.push(second);
    assert!(app.runtime.answer_pick(&first, &mut NoTextures, app.now));
    wait_for_comic(&mut app);
    let ordered = pages(&app);
    assert_eq!(ordered.len(), 2);
    let arena = &app.runtime.engine.world.arena;
    for (page, name) in ordered.iter().zip(["Z", "A"]) {
        assert_eq!(arena.get_by_id(*page).unwrap().name(), name);
        let layer = doc::layers(arena, *page)[0].id;
        let text = arena.get_by_id(layer).unwrap();
        assert_eq!(text.class(), doc::TEXT);
        assert_eq!(
            text.property("text.bold")
                .and_then(sue_core::Value::as_bool),
            Some(true)
        );
    }
    assert!(app.rect_of("Page Manager").is_some());
    app.command("story.next");
    app.settle(4);
    assert_eq!(canvas(&app.runtime), ordered[1]);
    let visible = |app: &PaintDriver| {
        let arena = &app.runtime.engine.world.arena;
        for page in &ordered {
            let layer = doc::layers(arena, *page)[0].id;
            assert!(
                doc::raster(arena, layer)
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] != 0)
            );
        }
    };
    visible(&app);
    let saved = app.root.join("Page 1.sue");
    app.runtime.save_project_to(&saved).unwrap();
    let mut other = PaintDriver::fresh("paint-comic-again");
    paint_open(&mut other, &saved);
    assert_eq!(canvas(&other.runtime), ordered[1]);
    assert_eq!(pages(&other), ordered);
    visible(&other);
    other.command("file.import_report");
    other.settle(5);
    assert!(other.rect_of("Ending").is_some());
    assert!(other.rect_of("Copy report").is_some());
    other.click_text("Show pages");
    assert!(other.rect_of("Page Manager").is_some());
}

#[test]
fn bad_second_comic_page_does_not_add_the_first_page() {
    let mut app = PaintDriver::fresh("paint-comic-failed");
    std::fs::create_dir_all(&app.root).unwrap();
    let first = app.root.join("a.clip");
    std::fs::write(&first, sample("First")).unwrap();
    let before = app.runtime.engine.world.arena.revision();
    app.command("file.comic_pages");
    let picker = app.runtime.pending_pick.as_mut().unwrap();
    picker.also.push(app.root.join("missing.clip"));
    assert!(app.runtime.answer_pick(&first, &mut NoTextures, app.now));
    let start = sue_core::clock::Instant::now();
    while app.runtime.shell.message().is_none_or(|(_, error)| !error) {
        app.step(Vec::new());
        assert!(start.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(app.runtime.engine.world.arena.revision(), before);
    assert_eq!(canvases(&app.runtime), 1);
}

#[test]
#[ignore = "SUE_CMC_SAMPLE is a two-page local story. Opens only, writes only to the isolated test profile."]
fn local_comic_pages_are_live() {
    let source = std::path::PathBuf::from(std::env::var_os("SUE_CMC_SAMPLE").unwrap());
    let mut app = PaintDriver::fresh("paint-comic-real");
    paint_open(&mut app, &source);
    wait_for_comic(&mut app);
    let order = pages(&app);
    assert_eq!(order.len(), 2);
    let arena = &app.runtime.engine.world.arena;
    for (i, &id) in order.iter().enumerate() {
        let page = arena.get_by_id(id).unwrap();
        assert_eq!(page.name(), format!("page{:04}", i + 1));
        let layers = doc::layers(arena, id);
        let letters = layers
            .iter()
            .filter_map(|l| arena.get_by_id(l.id).ok())
            .filter(|e| e.class() == doc::TEXT)
            .collect::<Vec<_>>();
        let emphasis = letters
            .iter()
            .filter(|e| e.property("text.bold").and_then(sue_core::Value::as_bool) == Some(true))
            .count();
        eprintln!(
            "Page {i}: {} layers, {} editable text, {emphasis} bold",
            layers.len(),
            letters.len()
        );
        assert_eq!(letters.len(), [6, 4][i]);
        assert_eq!(emphasis, [3, 0][i]);
        for text in letters {
            assert!(
                doc::raster(arena, text.id())
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|c| c[3] > 0)
            );
        }
        assert!(page.property("sue.paint.clip_import").is_some());
    }
}

#[test]
fn placing_a_layered_clip_is_one_undoable_image_and_separate_import_keeps_text() {
    let mut app = PaintDriver::fresh("paint-clip-place");
    std::fs::create_dir_all(&app.root).unwrap();
    let file = app.root.join("Placed.clip");
    let mut source = sue_io::clip::read(&sample("First")).unwrap();
    source.root.children.push(sue_io::clip::ClipLayer::raster(
        "Ink",
        0,
        0,
        sue_io::clip::ClipBitmap::color(2, 1, &[45, 56, 76, 255, 39, 28, 57, 255]),
    ));
    std::fs::write(&file, sue_io::clip::write(&source).unwrap()).unwrap();
    let page = canvas(&app.runtime);
    let layers = |app: &PaintDriver| {
        doc::layers(&app.runtime.engine.world.arena, page)
            .iter()
            .map(|l| l.id)
            .collect::<Vec<_>>()
    };
    let before = layers(&app);
    app.command("file.place_image");
    assert!(app.runtime.answer_pick(&file, &mut NoTextures, app.now));
    app.settle(6);
    assert_eq!(canvas(&app.runtime), page);
    let now = layers(&app);
    assert_eq!(now.len(), before.len() + 1);
    let new = *now.iter().find(|id| !before.contains(id)).unwrap();
    let arena = &app.runtime.engine.world.arena;
    assert_eq!(arena.get_by_id(new).unwrap().name(), "Placed");
    assert!(
        doc::raster(arena, new)
            .unwrap()
            .bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|c| c[3] > 0)
    );
    app.command("edit.undo");
    app.settle(5);
    assert_eq!(layers(&app), before);
    app.command("file.import.layers");
    assert!(app.runtime.answer_pick(&file, &mut NoTextures, app.now));
    app.settle(6);
    let after = layers(&app);
    assert_eq!(after.len(), before.len() + 2);
    assert!(after.iter().any(|id| {
        app.runtime
            .engine
            .world
            .arena
            .get_by_id(*id)
            .unwrap()
            .class()
            == doc::TEXT
    }));
}

#[test]
#[ignore = "SUE_COMIC_DIR supplies the local source pages and matching flattened exports"]
fn local_comic_placement_keeps_exactly_one_new_layer_and_restores_the_original() {
    let dir = std::path::PathBuf::from(std::env::var_os("SUE_COMIC_DIR").unwrap());
    let mut count = 0;
    for path in std::fs::read_dir(&dir).unwrap().map(|p| p.unwrap().path()) {
        let n = match path.extension().and_then(|s| s.to_str()) {
            Some("psd") => 1,
            Some("png") => 2,
            _ => continue,
        };
        let mut app = PaintDriver::fresh(&format!("paint-local-place-{n}"));
        paint_open(&mut app, &dir.join(format!("page{n:04}.clip")));
        let id = canvas(&app.runtime);
        let arena = &app.runtime.engine.world.arena;
        for layer in doc::layers(arena, id) {
            let entity = arena.get_by_id(layer.id).unwrap();
            if entity.class() != doc::TEXT {
                continue;
            }
            let raster = doc::raster(arena, layer.id).unwrap();
            let mut bounds = [raster.width(), raster.height(), 0, 0];
            for (i, p) in raster
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
            {
                if p[3] == 0 {
                    continue;
                }
                let (x, y) = (i as u32 % raster.width(), i as u32 / raster.width());
                bounds[0] = bounds[0].min(x);
                bounds[1] = bounds[1].min(y);
                bounds[2] = bounds[2].max(x);
                bounds[3] = bounds[3].max(y);
            }
            eprintln!(
                "Page {n} text bounds {bounds:?}, offset {:?}",
                layer.style.offset
            );
        }
        let layers =
            |app: &PaintDriver| sue_model::picture::layers(&app.runtime.engine.world.arena, id);
        let before = layers(&app);
        assert!(!before.is_empty());
        app.command("file.place_image");
        assert!(app.runtime.answer_pick(&path, &mut NoTextures, app.now));
        app.settle(5);
        assert_eq!(canvas(&app.runtime), id);
        let placed = layers(&app);
        assert_eq!(placed.len(), before.len() + 1);
        let layer = *placed.iter().find(|layer| !before.contains(layer)).unwrap();
        let raster = doc::raster(&app.runtime.engine.world.arena, layer).unwrap();
        assert_eq!([raster.width(), raster.height()], [1600, 10000]);
        assert!(
            raster
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] != 0 && p[..3] != [255; 3])
        );
        app.command("edit.undo");
        app.settle(6);
        assert_eq!(layers(&app), before);
        count += 1;
    }
    assert_eq!(count, 2);
}
