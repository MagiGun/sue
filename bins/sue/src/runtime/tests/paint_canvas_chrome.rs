//! Sue Paint's canvas chrome (P4-1f), through the whole runtime: the tab
//! strip, a canvas in a window of its own (gap CT-16, on P3-20's views),
//! New Window as a tab of its own (CC-6), pictures dropped on the canvas
//! (X-7, H-7), the status strip and the scroll bars.

use std::sync::Arc;

use super::*;
use sue_platform::WindowSupport;

fn paint_id() -> AppletId {
    AppletId::new(sue_paint::ID).unwrap()
}

/// A file dropped on Sue's window, as the system hands it over.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// One frame of Sue's main window with `events` and the files `dropped`;
/// the whole of what it drew. The driver's texts follow it.
fn main_frame(
    driver: &mut PaintDriver,
    events: Vec<egui::Event>,
    dropped: &[PathBuf],
) -> egui::FullOutput {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
        events,
        dropped_files: dropped
            .iter()
            .map(|path| Arc::new(Dropped(path.clone())) as egui::DroppedFileHandle)
            .collect(),
        time: Some(driver.ctx.input(|input| input.time) + 0.016),
        ..egui::RawInput::default()
    };
    driver.now += Duration::from_millis(16);
    let (runtime, now) = (&mut driver.runtime, driver.now);
    let mut output = driver
        .ctx
        .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
    output.textures_delta.clear();
    driver.texts = text_rects(&output);
    output
}

/// One frame of the window of the view named `key`, 960 by 640 points,
/// with `events`, as the desktop host draws it; what it drew.
fn view_frame(driver: &mut PaintDriver, key: &str, events: Vec<egui::Event>) -> egui::FullOutput {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(960.0, 640.0))),
        events,
        // The window's own clock, which goes on while only it is drawn.
        time: Some(
            driver
                .ctx
                .input_for(sue_platform::windows::viewport_of(key), |input| input.time)
                .max(driver.ctx.input(|input| input.time))
                + 0.016,
        ),
        ..egui::RawInput::default()
    };
    driver.now += Duration::from_millis(16);
    let (runtime, now) = (&mut driver.runtime, driver.now);
    let mut output = sue_platform::windows::window_pass(&driver.ctx, key, raw, |ui| {
        runtime.window_ui(key, ui, &mut NoTextures, now);
    });
    output.textures_delta.clear();
    output
}

/// A click at `at` in the window of view `key`.
fn click_in_view(driver: &mut PaintDriver, key: &str, at: Pos2) {
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    view_frame(driver, key, vec![egui::Event::PointerMoved(at)]);
    view_frame(driver, key, vec![press(true)]);
    view_frame(driver, key, vec![press(false)]);
    view_frame(driver, key, Vec::new());
}

/// The pictures drawn as pictures this frame: without textures (as in
/// these tests) the view fills the picture's quad with one light gray
/// (faded with what it is drawn in), so each such quad is a canvas on
/// screen. Their rects.
fn pictures_drawn(output: &egui::FullOutput) -> Vec<egui::Rect> {
    fn walk(shape: &egui::Shape, found: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, found);
                }
            }
            egui::Shape::Path(path)
                if path.closed && path.points.len() == 4 && is_ground(path.fill) =>
            {
                found.push(egui::Rect::from_points(&path.points));
            }
            _ => {}
        }
    }
    /// The light gray of a picture without its texture, at any opacity.
    fn is_ground(fill: egui::Color32) -> bool {
        let [r, g, b, a] = fill.to_array();
        let gray = f32::from(r) * 255.0 / f32::from(a.max(1));
        a > 0 && r == g && g == b && (gray - 235.0).abs() < 2.5
    }
    let mut found = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut found);
    }
    found
}

/// The canvas Sue Paint works on now.
fn current(driver: &PaintDriver) -> sue_core::EntityId {
    driver
        .runtime
        .applets
        .get(&paint_id())
        .and_then(|applet| applet.focus())
        .expect("a canvas is current")
}

/// The name of picture `id`, as its tab reads it.
fn name_of(driver: &PaintDriver, id: sue_core::EntityId) -> String {
    driver
        .runtime
        .engine
        .world
        .arena
        .get_by_id(id)
        .unwrap()
        .name()
        .to_owned()
}

/// The tabs that read `name` (with a star while it has changes not
/// saved), left to right: the texts named so in the strip over the
/// canvas (the topmost row of them).
fn tabs_named(driver: &PaintDriver, name: &str) -> Vec<egui::Rect> {
    let starred = format!("{name}*");
    let mut found: Vec<egui::Rect> = driver
        .texts
        .iter()
        .filter(|(text, _)| text == name || *text == starred)
        .map(|(_, rect)| *rect)
        .collect();
    let Some(top) = found.iter().map(|rect| rect.top()).reduce(f32::min) else {
        return found;
    };
    found.retain(|rect| (rect.top() - top).abs() < 2.0);
    found.sort_by(|a, b| a.left().total_cmp(&b.left()));
    found
}

/// The window title Sue Paint asks for now (with the zoom in it).
fn title(driver: &PaintDriver) -> String {
    driver
        .runtime
        .applets
        .get(&paint_id())
        .and_then(|applet| applet.window_title(&driver.runtime.engine.world.arena))
        .unwrap_or_default()
}

/// A second canvas, made with Ctrl+N; it is current. Its id.
fn second_canvas(driver: &mut PaintDriver) -> sue_core::EntityId {
    let first = current(driver);
    driver.step(vec![key(egui::Key::N, egui::Modifiers::COMMAND)]);
    driver.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    driver.settle(30);
    let second = current(driver);
    assert_ne!(first, second, "Ctrl+N made a second canvas");
    second
}

/// The keys of the canvas views open now.
fn canvas_views(driver: &PaintDriver) -> Vec<String> {
    driver
        .runtime
        .shell
        .views()
        .into_iter()
        .filter(|key| key.contains("canvas:"))
        .collect()
}

#[test]
fn a_tab_dragged_out_of_the_strip_opens_its_canvas_in_a_window_of_its_own() {
    let mut driver = PaintDriver::new("chrome-tear");
    driver.runtime.shell.set_window_support(WindowSupport::Many);
    let first = current(&driver);
    let second = second_canvas(&mut driver);
    let name = name_of(&driver, second);
    driver.settle(2);
    let tabs = tabs_named(&driver, &name);
    assert!(!tabs.is_empty(), "the tab of {name:?}: {:?}", driver.texts);
    let tab = *tabs.last().unwrap();
    // Down out of the strip and onto the canvas: torn off.
    driver.drag(
        tab.center(),
        tab.center() + vec2(0.0, 240.0),
        egui::PointerButton::Primary,
    );
    let specs = driver.runtime.windows();
    assert_eq!(specs.len(), 1, "one window of its own: {specs:?}");
    let view = specs[0].key.clone();
    assert!(view.ends_with("canvas:0"), "{view}");
    assert_eq!(specs[0].title, name, "the window is named as its canvas");
    // The window draws its canvas; the column draws the other one.
    let mut drawn = Vec::new();
    for _ in 0..3 {
        drawn = pictures_drawn(&view_frame(&mut driver, &view, Vec::new()));
    }
    assert_eq!(drawn.len(), 1, "the window shows its canvas");
    let in_window = drawn[0];
    let main = main_frame(&mut driver, Vec::new(), &[]);
    assert_eq!(
        pictures_drawn(&main).len(),
        1,
        "the column shows one canvas"
    );
    // The torn canvas has no tab any more: one tab is left.
    let left = name_of(&driver, first);
    let all: usize = if left == name {
        tabs_named(&driver, &name).len()
    } else {
        tabs_named(&driver, &left).len() + tabs_named(&driver, &name).len()
    };
    assert_eq!(all, 1, "{:?}", driver.texts);
    // A press in the window makes its canvas current; a press in the
    // column, the column's.
    assert_eq!(current(&driver), second, "the torn canvas stays current");
    let column = pictures_drawn(&main)[0];
    driver.step(vec![egui::Event::PointerMoved(column.center())]);
    driver.step(vec![egui::Event::PointerButton {
        pos: column.center(),
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    }]);
    driver.step(vec![egui::Event::PointerButton {
        pos: column.center(),
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    driver.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    driver.settle(2);
    assert_eq!(current(&driver), first, "a press in the column");
    click_in_view(&mut driver, &view, in_window.center());
    assert_eq!(current(&driver), second, "a press in the window");
    // Closing the window (the system's close button) puts the canvas
    // back in the tabs, current.
    driver
        .runtime
        .window_closed(&view, &mut NoTextures, driver.now);
    driver.settle(3);
    assert!(driver.runtime.windows().is_empty());
    assert!(canvas_views(&driver).is_empty());
    assert_eq!(current(&driver), second);
    let tabs = if left == name {
        tabs_named(&driver, &name).len()
    } else {
        tabs_named(&driver, &left).len() + tabs_named(&driver, &name).len()
    };
    assert_eq!(tabs, 2, "both canvases are tabs again");
    let main = main_frame(&mut driver, Vec::new(), &[]);
    assert_eq!(pictures_drawn(&main).len(), 1);
}

#[test]
fn where_sue_has_one_window_a_torn_canvas_floats_over_the_page() {
    let mut driver = PaintDriver::new("chrome-float");
    assert_eq!(driver.runtime.shell.window_support(), WindowSupport::One);
    let second = second_canvas(&mut driver);
    // Window, Canvas, Canvas in Its Own Window: the same as tearing.
    driver.command("window.float");
    driver.settle(4);
    let views = canvas_views(&driver);
    assert_eq!(views.len(), 1, "{views:?}");
    assert!(driver.runtime.windows().is_empty(), "no system window");
    let (frame, _) = driver.runtime.shell.view_rects(&views[0]).unwrap();
    assert!(driver.runtime.shell.page_rect().contains_rect(frame));
    // The page shows both: the column's canvas and the floating one.
    let drawn = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]));
    assert_eq!(drawn.len(), 2, "{drawn:?}");
    assert!(drawn.iter().any(|rect| frame.intersects(*rect)));
    // Run again, the command puts it back.
    assert_eq!(current(&driver), second);
    driver.command("window.float");
    driver.settle(4);
    assert!(canvas_views(&driver).is_empty());
    assert_eq!(current(&driver), second);
    assert_eq!(
        pictures_drawn(&main_frame(&mut driver, Vec::new(), &[])).len(),
        1
    );
}

#[test]
fn a_tabs_menu_moves_its_canvas_into_a_window_and_closing_the_canvas_closes_it() {
    let mut driver = PaintDriver::new("chrome-tab-menu");
    driver.runtime.shell.set_window_support(WindowSupport::Many);
    let second = second_canvas(&mut driver);
    let name = name_of(&driver, second);
    driver.settle(2);
    let tab = *tabs_named(&driver, &name).last().unwrap();
    let press = |pressed| egui::Event::PointerButton {
        pos: tab.center(),
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    driver.step(vec![egui::Event::PointerMoved(tab.center())]);
    driver.step(vec![press(true)]);
    driver.step(vec![press(false)]);
    driver.settle(3);
    for item in ["Save", "Close", "Canvas in Its Own Window"] {
        assert!(driver.rect_of(item).is_some(), "{item}: {:?}", driver.texts);
    }
    driver.click_text("Canvas in Its Own Window");
    assert_eq!(driver.runtime.windows().len(), 1);
    // Its window has a button that puts it back in the tabs.
    let view = driver.runtime.windows()[0].key.clone();
    let texts = text_rects(&view_frame(&mut driver, &view, Vec::new()));
    assert!(
        texts.iter().any(|(text, _)| text == "%"),
        "the zoom: {texts:?}"
    );
    // File, Close on the windowed canvas closes its window too.
    assert_eq!(current(&driver), second);
    driver.command("file.close");
    driver.settle(6);
    if let Some(dont) = driver.rect_of("Don't Save") {
        let _ = dont;
        driver.click_text("Don't Save");
    }
    driver.settle(4);
    assert!(
        driver.runtime.windows().is_empty(),
        "its window closed with it"
    );
}

#[test]
fn new_window_adds_a_tab_and_leaves_tiling_alone() {
    let mut driver = PaintDriver::new("chrome-new-window");
    let picture = current(&driver);
    let name = name_of(&driver, picture);
    let alone = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    driver.command("window.new");
    driver.settle(4);
    let drawn = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]));
    assert_eq!(
        tabs_named(&driver, &name).len(),
        2,
        "two tabs of one picture"
    );
    // Neither of them changed anything: no star on either.
    assert!(
        driver
            .texts
            .iter()
            .all(|(text, _)| *text != format!("{name}*")),
        "{:?}",
        driver.texts
    );
    // The newly visible tab strip shifts the center down by half a row.
    // Both views still span the same column until Tile.
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert!(
        (drawn[0].center().x - alone.center().x).abs() < 1.0
            && (0.0..=24.0).contains(&(drawn[0].center().y - alone.center().y)),
        "{drawn:?}"
    );
    // Tile still tiles them: the current one moves into its cell.
    driver.command("window.tile");
    driver.settle(4);
    let tiled = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]));
    assert!(
        tiled
            .iter()
            .all(|rect| (rect.center().x - alone.center().x).abs() > 40.0),
        "tiled: {tiled:?}"
    );
}

/// A 4 by 4 picture file in `dir`, named `name`.
fn picture_file(dir: &std::path::Path, name: &str) -> PathBuf {
    let pixels: Vec<u8> = (0..16).flat_map(|_| [200, 40, 40, 255]).collect();
    let png = sue_io::encode_png_rgba(4, 4, &pixels).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, png).unwrap();
    path
}

/// With no canvas open the canvas area says the keys of the way in, and
/// a picture dropped there opens as a canvas.
#[test]
fn the_empty_canvas_says_its_keys_and_takes_a_dropped_picture() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = PaintDriver::new("chrome-empty-drop");
    driver.command("file.close");
    driver.settle(10);
    main_frame(&mut driver, Vec::new(), &[]);
    let said = "Ctrl+N new, Ctrl+O open, or drop a picture here";
    assert!(driver.rect_of(said).is_some(), "{:?}", driver.texts);
    let empty = driver
        .rect_of("No canvas is open")
        .expect("the empty canvas");
    let file = picture_file(&driver.root, "dropped-on-empty.png");
    main_frame(
        &mut driver,
        vec![egui::Event::PointerMoved(empty.center())],
        &[],
    );
    main_frame(&mut driver, Vec::new(), std::slice::from_ref(&file));
    driver.settle(10);
    main_frame(&mut driver, Vec::new(), &[]);
    assert!(
        driver.rect_of("No canvas is open").is_none(),
        "a canvas opened: {:?}",
        driver.texts
    );
    assert!(
        driver
            .runtime
            .engine
            .world
            .arena
            .iter()
            .any(|(_, entity)| sue_model::picture::is_picture(entity)),
        "the dropped picture is a canvas"
    );
}

#[test]
fn world_space_canvas_drop_places_a_drawing_in_the_current_shot_and_undoes_in_one() {
    use super::paint_anim::arena_bytes;
    use sue_paint::anim;
    use sue_paint::three::{Placement, View3D, world};

    let mut driver = PaintDriver::new("chrome-world-drop");
    driver.new_timeline();
    driver.command("layer.new.world");
    driver.settle(7);
    let picture = current(&driver);
    let arena = &driver.runtime.engine.world.arena;
    let camera = sue_model::picture::layers(arena, picture)
        .into_iter()
        .find(|&id| world::is_world(arena, id))
        .unwrap();
    let [width, height] = sue_model::picture::size(arena.get_by_id(picture).unwrap()).unwrap();
    let center = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0].center();
    driver.drag(
        center,
        center + vec2(62., 25.),
        egui::PointerButton::Primary,
    );
    let view = View3D::of(driver.runtime.engine.world.arena.get_by_id(camera).unwrap());
    assert_ne!(view.yaw, 0., "orbited the empty scene");
    let canvas = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    let point = canvas.center() + vec2(47., -24.);
    let file = picture_file(&driver.root, "world-art.png");
    main_frame(&mut driver, vec![egui::Event::PointerMoved(point)], &[]);
    let before = arena_bytes(&driver);
    let history = driver.runtime.engine.history.depth();
    main_frame(&mut driver, Vec::new(), &[file]);
    driver.settle(6);

    let arena = &driver.runtime.engine.world.arena;
    let members = world::members(arena, picture, camera);
    assert_eq!(members.len(), 1);
    let id = members[0];
    let tile = sue_paint::doc::raster(arena, id).unwrap();
    assert_eq!((tile.width(), tile.height()), (4, 4));
    assert_eq!(tile.bytes().unwrap(), [200_u8, 40, 40, 255].repeat(16));
    let placement = Placement::of(arena.get_by_id(id).unwrap());
    assert_eq!(placement.turn, world::plane_in_view(&view).turn);
    let [x, y] = world::render::drawing(arena, camera, id, &view, None)
        .unwrap()
        .center()
        .unwrap();
    let expected_x = (point.x - canvas.left()) * width as f32 / canvas.width();
    let expected_y = (point.y - canvas.top()) * height as f32 / canvas.height();
    assert!(
        (x - expected_x).abs() < 1.,
        "projected x {x}, expected {expected_x}"
    );
    assert!(
        (y - expected_y).abs() < 1.,
        "projected y {y}, expected {expected_y}"
    );
    let sequence = anim::timeline(arena, picture).unwrap();
    assert!(anim::setup::track_of_layer(sequence, id).is_some());
    assert_eq!(driver.runtime.engine.history.depth(), history + 1);
    let placed = arena_bytes(&driver);
    driver.command("edit.undo");
    driver.settle(4);
    assert!(arena_bytes(&driver) == before);
    driver.command("edit.redo");
    driver.settle(4);
    assert!(arena_bytes(&driver) == placed);
}

#[test]
fn a_picture_dropped_on_the_canvas_becomes_a_layer_and_on_the_tabs_a_canvas() {
    let mut driver = PaintDriver::new("chrome-drop");
    second_canvas(&mut driver);
    let picture = current(&driver);
    let layers = |driver: &PaintDriver| {
        sue_paint::doc::layers(&driver.runtime.engine.world.arena, picture).len()
    };
    let before = layers(&driver);
    let file = picture_file(&driver.root, "dropped.png");
    let canvas = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    main_frame(
        &mut driver,
        vec![egui::Event::PointerMoved(canvas.center())],
        &[],
    );
    main_frame(&mut driver, Vec::new(), std::slice::from_ref(&file));
    driver.settle(6);
    assert_eq!(current(&driver), picture, "no canvas of its own");
    assert_eq!(layers(&driver), before + 1, "a new layer of the canvas");
    // Dropped on the tab strip, it opens as a canvas of its own.
    let name = name_of(&driver, picture);
    let tab = tabs_named(&driver, &name)[0];
    main_frame(
        &mut driver,
        vec![egui::Event::PointerMoved(tab.center())],
        &[],
    );
    main_frame(&mut driver, Vec::new(), std::slice::from_ref(&file));
    driver.settle(10);
    assert_ne!(current(&driver), picture, "a new canvas");
    assert_eq!(
        layers(&driver),
        before + 1,
        "the first canvas kept its layers"
    );
    // Opened from the Sue menu or the Hub, a picture still opens as a
    // canvas of its own: only a drop on the canvas makes a layer.
    let opened = current(&driver);
    driver.runtime.open_path(&file, &mut NoTextures, driver.now);
    driver.settle(10);
    assert_ne!(current(&driver), opened, "Open makes a canvas");
}

#[test]
fn photoshop_canvas_drop_places_one_image_while_tab_drop_preserves_masks_and_dpi() {
    use sue_io::psd::{Psd, PsdLayer, PsdMask, encode_psd_at};
    let mut driver = PaintDriver::new("chrome-drop-photoshop");
    second_canvas(&mut driver);
    let original = current(&driver);
    let dpi = |driver: &PaintDriver, page| {
        driver
            .runtime
            .engine
            .world
            .arena
            .get_by_id(page)
            .unwrap()
            .property(sue_model::picture::DPI)
            .and_then(sue_core::Value::as_f64)
    };
    let before = dpi(&driver, original);
    let count = sue_paint::doc::layers(&driver.runtime.engine.world.arena, original).len();
    let mut ink = PsdLayer::pixels("Dropped ink", -1, 1, 3, 1, [1, 2, 3, 255].repeat(3));
    ink.mask = Some(PsdMask {
        left: 0,
        top: 1,
        width: 2,
        height: 1,
        pixels: vec![72, 255],
        outside: 0,
        enabled: true,
        linked: true,
        fine: Vec::new(),
    });
    let document = Psd {
        width: 4,
        height: 3,
        layers: vec![ink],
        merged: [48, 24, 10, 255].repeat(12),
        ..Psd::default()
    };
    let file = driver.root.join("Dropped.psd");
    std::fs::create_dir_all(&driver.root).unwrap();
    std::fs::write(&file, encode_psd_at(&document, false, Some(600.0)).unwrap()).unwrap();
    let check = |driver: &PaintDriver| {
        let arena = &driver.runtime.engine.world.arena;
        let layers = sue_paint::doc::layers(arena, current(driver));
        let ink = layers
            .iter()
            .find(|layer| layer.name == "Dropped ink")
            .unwrap();
        assert_eq!(ink.style.offset, [-1, 0]);
        assert!(sue_paint::doc::mask_of(arena, ink.id).is_some());
        assert_eq!(sue_paint::doc::mask_offset(arena, ink.id), Some([0, 1]));
    };
    let canvas = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    main_frame(
        &mut driver,
        vec![egui::Event::PointerMoved(canvas.center())],
        &[],
    );
    main_frame(&mut driver, Vec::new(), std::slice::from_ref(&file));
    driver.settle(6);
    assert_eq!(current(&driver), original);
    assert_eq!(dpi(&driver, original), before);
    let arena = &driver.runtime.engine.world.arena;
    let layers = sue_paint::doc::layers(arena, original);
    assert_eq!(layers.len(), count + 1);
    let placed = layers.iter().find(|l| l.name == "Dropped").unwrap().id;
    assert_eq!(
        sue_paint::doc::raster(arena, placed)
            .unwrap()
            .bytes()
            .unwrap(),
        document.merged.as_slice()
    );
    driver.command("file.import.layers");
    assert!(
        driver
            .runtime
            .answer_pick(&file, &mut NoTextures, driver.now)
    );
    driver.settle(6);
    check(&driver);
    let name = name_of(&driver, original);
    let tab = tabs_named(&driver, &name)[0];
    main_frame(
        &mut driver,
        vec![egui::Event::PointerMoved(tab.center())],
        &[],
    );
    main_frame(&mut driver, Vec::new(), std::slice::from_ref(&file));
    driver.settle(10);
    assert_ne!(current(&driver), original);
    assert_eq!(dpi(&driver, current(&driver)), Some(600.0));
    check(&driver);
    driver.command("file.import_report");
    driver.settle(6);
    assert!(driver.rect_of("Dropped ink").is_some());
    assert!(driver.rect_of("Copy report").is_some());
}

#[test]
fn a_picture_dropped_on_a_floating_canvas_becomes_one_layer_of_that_canvas() {
    let mut driver = PaintDriver::new("chrome-drop-float");
    let first = current(&driver);
    let second = second_canvas(&mut driver);
    let layers = |driver: &PaintDriver, picture| {
        sue_paint::doc::layers(&driver.runtime.engine.world.arena, picture).len()
    };
    let (first_before, second_before) = (layers(&driver, first), layers(&driver, second));
    // The second canvas floats over the page (Sue has one window here).
    driver.command("window.float");
    driver.settle(4);
    let views = canvas_views(&driver);
    assert_eq!(views.len(), 1, "{views:?}");
    let (frame, _) = driver.runtime.shell.view_rects(&views[0]).unwrap();
    let file = picture_file(&driver.root, "on-the-window.png");
    main_frame(
        &mut driver,
        vec![egui::Event::PointerMoved(frame.center())],
        &[],
    );
    main_frame(&mut driver, Vec::new(), std::slice::from_ref(&file));
    driver.settle(6);
    assert_eq!(
        layers(&driver, second),
        second_before + 1,
        "one new layer of the floating canvas"
    );
    assert_eq!(
        layers(&driver, first),
        first_before,
        "the column's canvas kept its layers"
    );
    assert_eq!(current(&driver), second, "the floating canvas is current");
}

#[test]
fn a_canvas_windows_button_puts_it_back_in_the_tabs() {
    let mut driver = PaintDriver::new("chrome-back");
    driver.runtime.shell.set_window_support(WindowSupport::Many);
    let second = second_canvas(&mut driver);
    driver.command("window.float");
    driver.settle(3);
    let view = driver.runtime.windows()[0].key.clone();
    view_frame(&mut driver, &view, Vec::new());
    // The button at the end of the window's status strip, which says it
    // puts the canvas back.
    let output = view_frame(&mut driver, &view, Vec::new());
    let strip = text_rects(&output)
        .into_iter()
        .find(|(text, _)| text == "%")
        .map(|(_, rect)| rect)
        .expect("the window's status strip");
    let button = egui::pos2(960.0 - 14.0, strip.center().y);
    view_frame(&mut driver, &view, vec![egui::Event::PointerMoved(button)]);
    let mut tip = Vec::new();
    for _ in 0..60 {
        tip = text_rects(&view_frame(&mut driver, &view, Vec::new()));
        if tip.iter().any(|(text, _)| text == "Back to the Tabs") {
            break;
        }
    }
    assert!(
        tip.iter().any(|(text, _)| text == "Back to the Tabs"),
        "its tooltip: {tip:?}"
    );
    click_in_view(&mut driver, &view, button);
    driver.settle(3);
    assert!(driver.runtime.windows().is_empty(), "the window closed");
    assert!(canvas_views(&driver).is_empty());
    assert_eq!(current(&driver), second, "back in the tabs, current");
}

/// Where the last frame of the main window laid the scroll bar `salt`.
fn bar_rect(driver: &PaintDriver, salt: &str) -> egui::Rect {
    driver
        .ctx
        .read_response(egui::Id::unique(salt))
        .unwrap_or_else(|| panic!("{salt} was drawn"))
        .rect
}

#[test]
fn the_status_strip_follows_the_zoom_and_the_scroll_bars_scroll() {
    let mut driver = PaintDriver::new("chrome-status");
    driver.settle(2);
    let zoom_before = title(&driver);
    let canvas = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    // The zoom field reads its number with a % after it, in the strip
    // along the window's bottom under the canvas (the Color palette's
    // rows at its side have a % too).
    let field = |driver: &PaintDriver| {
        let unit = driver
            .texts
            .iter()
            .filter(|(text, rect)| text == "%" && rect.top() > canvas.bottom())
            .min_by(|a, b| {
                let off = |rect: &egui::Rect| (rect.center().x - canvas.center().x).abs();
                off(&a.1).total_cmp(&off(&b.1))
            })
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("the zoom field: {:?}", driver.texts));
        driver
            .texts
            .iter()
            .filter(|(_, rect)| (rect.center().y - unit.center().y).abs() < 2.0)
            .filter(|(_, rect)| rect.right() <= unit.left() + 1.0)
            .max_by(|a, b| a.1.right().total_cmp(&b.1.right()))
            .map(|(text, _)| text.clone())
            .unwrap()
    };
    let shown = field(&driver);
    assert!(zoom_before.contains(&shown), "{zoom_before} shows {shown}");
    // Zoom In (its keys): the field and the title follow.
    driver.command("view.zoom_in");
    driver.settle(3);
    main_frame(&mut driver, Vec::new(), &[]);
    let zoomed = field(&driver);
    assert_ne!(zoomed, shown, "the field follows the zoom");
    assert!(
        title(&driver).contains(&zoomed),
        "{} shows {zoomed}",
        title(&driver)
    );
    // The horizontal scroll bar in the status strip moves the picture
    // sideways; the vertical one at the right of the view, up and down.
    let before = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    let across = bar_rect(&driver, "sue-paint-scroll-h");
    assert!(across.top() > before.bottom() - 1.0 || across.top() > canvas.bottom());
    driver.drag(
        across.center(),
        across.center() - vec2(across.width() / 4.0, 0.0),
        egui::PointerButton::Primary,
    );
    let after = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    assert!(
        (after.center().x - before.center().x).abs() > 4.0,
        "sideways: {before:?} then {after:?}"
    );
    assert!((after.center().y - before.center().y).abs() < 1.0);
    let down = bar_rect(&driver, "sue-paint-scroll-v");
    assert!(down.height() > down.width(), "{down:?}");
    driver.drag(
        down.center(),
        down.center() + vec2(0.0, down.height() / 4.0),
        egui::PointerButton::Primary,
    );
    let moved = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    assert!(
        (moved.center().y - after.center().y).abs() > 4.0,
        "up and down: {after:?} then {moved:?}"
    );
    assert!((moved.center().x - after.center().x).abs() < 1.0);
}

#[test]
fn a_tab_dragged_along_the_strip_changes_the_order_of_the_canvases() {
    let mut driver = PaintDriver::new("chrome-reorder");
    let first = current(&driver);
    let second = second_canvas(&mut driver);
    driver.settle(2);
    let name = name_of(&driver, first);
    let mut tabs = tabs_named(&driver, &name);
    if name != name_of(&driver, second) {
        tabs.extend(tabs_named(&driver, &name_of(&driver, second)));
        tabs.sort_by(|a, b| a.left().total_cmp(&b.left()));
    }
    assert_eq!(tabs.len(), 2, "{:?}", driver.texts);
    // The first tab, along the strip past the middle of the second.
    let to = egui::pos2(tabs[1].right() + 12.0, tabs[0].center().y);
    driver.drag(tabs[0].center(), to, egui::PointerButton::Primary);
    assert!(driver.runtime.windows().is_empty());
    assert!(canvas_views(&driver).is_empty(), "moved, not torn off");
    // Window, Canvas, 1 is now the canvas that was second.
    driver.command("window.canvas.0");
    driver.settle(2);
    assert_eq!(current(&driver), second);
    driver.command("window.canvas.1");
    driver.settle(2);
    assert_eq!(current(&driver), first);
}

/// Drop through the shell. Check layer coordinates in picture pixels,
/// independently of the UI's canvas offset and zoom.
#[test]
fn placed_picture_follows_drop_position_and_is_one_undoable_layer() {
    let mut driver = PaintDriver::new("place-at-pointer");
    let id = current(&driver);
    let [w, h] =
        sue_model::picture::size(driver.runtime.engine.world.arena.get_by_id(id).unwrap()).unwrap();
    let files = [picture_file(&driver.root, "leaf.png")];
    let canvas = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    let at = canvas.min + canvas.size() * vec2(0.32, 0.68);
    main_frame(&mut driver, vec![egui::Event::PointerMoved(at)], &files);
    driver.settle(5);
    let layers =
        |driver: &PaintDriver| sue_paint::doc::layers(&driver.runtime.engine.world.arena, id);
    let layer = layers(&driver)
        .into_iter()
        .find(|l| l.name == "leaf")
        .expect("new layer named from the file");
    let [x, y] = layer.style.offset;
    assert!((x as f32 + 2.0 - w as f32 * 0.32).abs() < 1.1, "{x} at {w}");
    assert!((y as f32 + 2.0 - h as f32 * 0.68).abs() < 1.1, "{y} at {h}");
    let raster = sue_paint::doc::raster(&driver.runtime.engine.world.arena, layer.id).unwrap();
    assert_eq!(
        [raster.width(), raster.height()],
        [4, 4],
        "keep the source resolution"
    );
    assert!(driver.texts.iter().any(|(s, _)| s == "Transform"));
    driver.command("edit.undo");
    driver.settle(5);
    assert!(layers(&driver).iter().all(|l| l.id != layer.id));
    driver.command("edit.redo");
    driver.settle(4);
    assert!(
        layers(&driver)
            .iter()
            .any(|l| l.id == layer.id && l.style.offset == [x, y])
    );
}

#[test]
fn placed_picture_belongs_to_the_tile_under_the_pointer() {
    let mut driver = PaintDriver::new("place-on-tile");
    let first = current(&driver);
    let before = pictures_drawn(&main_frame(&mut driver, Vec::new(), &[]))[0];
    // The center of the left tile, independent of the zoom the active
    // view keeps when the column splits.
    let destination = before.center() - vec2(before.width() / 4., 0.);
    let second = second_canvas(&mut driver);
    driver.command("window.tile");
    driver.settle(6);
    let files = [picture_file(&driver.root, "sky.png")];
    main_frame(
        &mut driver,
        vec![egui::Event::PointerMoved(destination)],
        &files,
    );
    driver.settle(6);
    let arena = &driver.runtime.engine.world.arena;
    assert_eq!(
        current(&driver),
        first,
        "the tile at {destination:?} becomes active, first view {before:?}"
    );
    assert!(
        sue_paint::doc::layers(arena, first)
            .iter()
            .any(|l| l.name == "sky")
    );
    assert!(
        !sue_paint::doc::layers(arena, second)
            .iter()
            .any(|l| l.name == "sky")
    );
}

fn placed_card(driver: &mut PaintDriver) -> sue_core::EntityId {
    let id = current(driver);
    let card = driver.root.join("card.png");
    let png = sue_io::encode_png_rgba(320, 200, &[172, 43, 30, 255].repeat(320 * 200)).unwrap();
    std::fs::write(&card, png).expect("card");
    let canvas = pictures_drawn(&main_frame(driver, Vec::new(), &[]))[0];
    main_frame(
        driver,
        vec![egui::Event::PointerMoved(canvas.center())],
        &[card],
    );
    driver.settle(6);
    sue_paint::doc::layers(&driver.runtime.engine.world.arena, id)
        .into_iter()
        .find(|l| l.name == "card")
        .unwrap()
        .id
}

fn placed_bounds(driver: &PaintDriver, layer: sue_core::EntityId) -> [i64; 4] {
    let arena = &driver.runtime.engine.world.arena;
    let info = sue_paint::doc::layers(arena, current(driver))
        .into_iter()
        .find(|l| l.id == layer)
        .unwrap();
    let raster = sue_paint::doc::raster(arena, layer).unwrap();
    let [x, y] = info.style.offset;
    let [x0, y0, x1, y1] =
        sue_paint::warp::bounds(raster.bytes().unwrap(), raster.width(), raster.height())
            .unwrap()
            .map(i64::from);
    [x + x0, y + y0, x + x1, y + y1]
}

#[test]
fn placed_picture_mesh_can_reach_past_all_four_image_edges_and_undo() {
    let mut driver = PaintDriver::new("placed-mesh");
    let layer = placed_card(&mut driver);
    let before = placed_bounds(&driver, layer);
    driver.click_text("Mesh");
    driver.settle(4);
    let point = |driver: &PaintDriver, n| {
        let name = format!("mark.transform.point.{n}");
        sue_paint::shown_buttons(&driver.ctx)
            .into_iter()
            .find(|(key, _)| key == &name)
            .expect("mesh handle")
            .1
            .center()
    };
    for (index, delta) in [(0, vec2(-42., -38.)), (15, vec2(33., 46.))] {
        let p = point(&driver, index);
        driver.drag(p, p + delta, egui::PointerButton::Primary);
        driver.settle(3);
    }
    driver.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    driver.settle(3);
    let after = placed_bounds(&driver, layer);
    assert!(
        after[0] + 10 < before[0]
            && after[1] + 10 < before[1]
            && after[2] > before[2] + 10
            && after[3] > before[3] + 10,
        "preserve the stretched edges {before:?} -> {after:?}"
    );
    driver.command("edit.undo");
    driver.settle(3);
    assert_eq!(placed_bounds(&driver, layer), before);
    driver.command("edit.redo");
    driver.settle(3);
    assert_eq!(placed_bounds(&driver, layer), after);
}

#[test]
fn placed_picture_fit_scales_to_the_page_and_can_be_cancelled() {
    let mut driver = PaintDriver::new("placed-fit");
    let layer = placed_card(&mut driver);
    let before = placed_bounds(&driver, layer);
    driver.click_text("Fit");
    driver.settle(4);
    let [w, h] = sue_model::picture::size(
        driver
            .runtime
            .engine
            .world
            .arena
            .get_by_id(current(&driver))
            .unwrap(),
    )
    .unwrap();
    let width = (w as f32).min(h as f32 * 1.6);
    let at = |index| {
        sue_paint::shown_buttons(&driver.ctx)
            .into_iter()
            .find(|(key, _)| key == &format!("mark.transform.corner.{index}"))
            .expect("corner")
            .1
            .center()
    };
    let extent = (at(2) - at(0)).x;
    let page = pictures_drawn(&main_frame(&mut driver, vec![], &[]))[0];
    assert!(
        (extent - page.width() * width / w as f32).abs() < 1.2,
        "shown width {extent}"
    );
    driver.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    driver.settle(4);
    assert_eq!(placed_bounds(&driver, layer), before);
}

#[test]
fn placed_picture_pin_moves_the_whole_card_past_its_edge_without_losing_ink() {
    let mut driver = PaintDriver::new("placed-pin");
    let layer = placed_card(&mut driver);
    let before = placed_bounds(&driver, layer);
    driver.click_text("Pins");
    driver.settle(5);
    let at = pictures_drawn(&main_frame(&mut driver, vec![], &[]))[0].center();
    driver.step(vec![egui::Event::PointerMoved(at)]);
    driver.step(vec![primary(at, true)]);
    driver.step(vec![primary(at, false)]);
    driver.settle(3);
    driver.drag(at, at + vec2(77., 43.), egui::PointerButton::Primary);
    driver.settle(4);
    driver.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    driver.settle(5);
    let after = placed_bounds(&driver, layer);
    assert!(
        after[0] > before[0] + 35 && after[1] > before[1] + 20,
        "{before:?} -> {after:?}"
    );
    assert!(
        ((after[2] - after[0]) - 320).abs() <= 2 && ((after[3] - after[1]) - 200).abs() <= 2,
        "{after:?}"
    );
    driver.command("edit.undo");
    driver.settle(4);
    assert_eq!(before, placed_bounds(&driver, layer));
    driver.command("edit.redo");
    driver.settle(4);
    assert_eq!(after, placed_bounds(&driver, layer));
}

#[test]
fn start_drop_opens_one_new_canvas_and_keeps_the_one_already_open() {
    let mut driver = PaintDriver::new("start-open-drop");
    let first = current(&driver);
    let count = |driver: &PaintDriver| {
        driver
            .runtime
            .engine
            .world
            .arena
            .iter()
            .filter(|(_, e)| sue_model::picture::is_picture(e))
            .count()
    };
    let before = count(&driver);
    driver.command("file.start_page");
    driver.settle(5);
    assert!(driver.runtime.shell.hub_open());
    let file = picture_file(&driver.root, "start-dropped.png");
    main_frame(
        &mut driver,
        vec![egui::Event::PointerMoved(egui::pos2(700., 240.))],
        &[file],
    );
    driver.settle(6);
    assert!(!driver.runtime.shell.hub_open());
    assert_eq!(count(&driver), before + 1);
    assert_ne!(first, current(&driver));
    assert!(driver.runtime.engine.world.arena.get_by_id(first).is_ok());
}

#[test]
fn world_space_first_save_asks_then_a_native_drop_restores_the_scene() {
    use sue_paint::{anim, three::world};

    let mut author = PaintDriver::new("world-first-save");
    let first = current(&author);
    let previous = author.root.join("previous.sue");
    author.runtime.save_project_to(&previous).unwrap();
    let original = std::fs::read(&previous).unwrap();
    author.command("file.start_page");
    author.settle(4);
    author.runtime.request(
        ShellRequest::Create {
            applet: paint_id(),
            key: "world".to_owned(),
        },
        &mut NoTextures,
        author.now,
    );
    author.settle(8);
    let scene = current(&author);
    assert_ne!(scene, first);
    let arena = &author.runtime.engine.world.arena;
    assert!(arena.get_by_id(first).is_ok());
    let layers = sue_model::picture::layers(arena, scene);
    let camera = layers
        .iter()
        .copied()
        .find(|&id| world::is_world(arena, id))
        .unwrap();
    let members = world::members(arena, scene, camera);
    assert_eq!(members.len(), 1);
    let camera_controls = |driver: &mut PaintDriver| {
        super::paint_3d::step_named(driver, Vec::new())
            .iter()
            .any(|(label, _)| label == "New plane")
            || driver.rect_of("New plane").is_some()
    };
    assert!(camera_controls(&mut author));

    let path = author.root.join("scene.SUE");
    author.step(vec![key(egui::Key::S, egui::Modifiers::COMMAND)]);
    author.settle(4);
    let pick = author
        .runtime
        .pending_pick()
        .expect("choose the scene's native file");
    assert_eq!(pick.extensions, ["sue"]);
    assert_eq!(pick.project_document, Some(scene));
    assert!(
        author
            .runtime
            .answer_pick(&path, &mut NoTextures, author.now)
    );
    assert_eq!(author.runtime.project(), Some(path.as_path()));
    assert_eq!(std::fs::read(&previous).unwrap(), original);

    // With no recovery store a drop cannot silently replace dirty art.
    let mut reader = PaintDriver::new("world-native-drop");
    let other = current(&reader);
    reader.command("layer.new");
    reader.settle(6);
    let before = sue_model::picture::layers(&reader.runtime.engine.world.arena, other);
    let depth = reader.runtime.engine.history.depth();
    let canvas = pictures_drawn(&main_frame(&mut reader, Vec::new(), &[]))[0];
    let drop_on_canvas = |driver: &mut PaintDriver, file: &PathBuf| {
        main_frame(
            driver,
            vec![egui::Event::PointerMoved(canvas.center())],
            &[],
        );
        main_frame(driver, Vec::new(), std::slice::from_ref(file));
        driver.settle(6);
    };
    drop_on_canvas(&mut reader, &path);
    assert!(
        reader
            .runtime
            .shell
            .message()
            .is_some_and(|(_, error)| error)
    );
    assert_eq!(current(&reader), other);
    assert_eq!(reader.runtime.engine.history.depth(), depth);
    assert_eq!(
        sue_model::picture::layers(&reader.runtime.engine.world.arena, other),
        before
    );

    reader
        .runtime
        .save_project_to(&reader.root.join("other.sue"))
        .unwrap();
    let fake = picture_file(&reader.root, "wrong.sue");
    drop_on_canvas(&mut reader, &fake);
    assert_eq!(current(&reader), other);
    assert_eq!(
        sue_model::picture::layers(&reader.runtime.engine.world.arena, other),
        before
    );
    drop_on_canvas(&mut reader, &path);
    assert_eq!(current(&reader), scene);
    assert_eq!(reader.runtime.project(), Some(path.as_path()));
    let arena = &reader.runtime.engine.world.arena;
    assert!(arena.get_by_id(other).is_err());
    assert!(arena.get_by_id(first).is_ok());
    assert_eq!(sue_model::picture::layers(arena, scene), layers);
    assert_eq!(world::members(arena, scene, camera), members);
    assert_eq!(anim::length(arena, scene), 96);
    assert!(
        reader
            .runtime
            .applets
            .get(&paint_id())
            .unwrap()
            .unsaved(arena)
            .is_empty()
    );
    assert!(camera_controls(&mut reader));
}

#[test]
fn world_space_start_drop_keeps_current_edits_in_recovery() {
    let mut author = PaintDriver::new("world-drop-start-source");
    author.command("layer.new.world");
    author.settle(4);
    let scene = current(&author);
    let path = author.root.join("scene.sue");
    author.runtime.save_project_to(&path).unwrap();

    let (runtime, root) = runtime("world-drop-start");
    let mut reader = PaintDriver::with(runtime.remembering(true), root);
    reader.command("layer.new");
    reader.settle(4);
    let other = current(&reader);
    let before = sue_model::picture::layers(&reader.runtime.engine.world.arena, other);
    reader.command("file.start_page");
    reader.settle(4);
    assert!(reader.runtime.shell.hub_open());
    main_frame(&mut reader, Vec::new(), &[path]);
    reader.settle(6);
    assert_eq!(current(&reader), scene);
    let arena = &reader.runtime.engine.world.arena;
    assert!(
        sue_model::picture::layers(arena, scene)
            .into_iter()
            .any(|id| sue_paint::three::world::is_world(arena, id))
    );
    let kept = reader
        .runtime
        .work()
        .unsaved()
        .next()
        .expect("previous work");
    let recovered = kept.load().unwrap().arena(&sue_model::registry()).unwrap();
    assert_eq!(sue_model::picture::layers(&recovered, other), before);
}

#[test]
fn start_launch_checkbox_is_a_setting_and_its_undo_leaves_painting_alone() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = PaintDriver::new("start-launch-option");
    let before = current(&driver);
    driver.command("file.start_page");
    driver.settle(5);
    let goes_straight_to_paint =
        |d: &PaintDriver| sue_wm::opens_in_workspace(&d.runtime.engine.world.rice);
    assert!(!goes_straight_to_paint(&driver));
    driver.click_text("Show Sue START at launch");
    assert!(goes_straight_to_paint(&driver));
    driver.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    driver.settle(4);
    assert!(!goes_straight_to_paint(&driver));
    assert!(driver.runtime.engine.world.arena.get_by_id(before).is_ok());
}

#[test]
fn single_view_reclaims_the_tab_row_and_keeps_the_dirty_title() {
    let mut driver = PaintDriver::new("single-view");
    let first = current(&driver);
    let name = name_of(&driver, first);
    driver.settle(4);
    assert!(tabs_named(&driver, &name).is_empty());
    driver.command("layer.new");
    driver.settle(6);
    assert!(title(&driver).contains('*'), "{}", title(&driver));
    second_canvas(&mut driver);
    assert!(!tabs_named(&driver, &name).is_empty());
}

#[test]
fn closing_a_dirty_canvas_requires_a_choice_for_that_document() {
    let mut driver = PaintDriver::new("choose-before-close");
    let first = current(&driver);
    let second = second_canvas(&mut driver);
    driver.command("layer.new");
    driver.settle(6);
    assert!(title(&driver).contains('*'), "{}", title(&driver));
    driver.command("file.close");
    driver.settle(4);
    assert_eq!(current(&driver), second);
    assert!(driver.rect_of("Save").is_some());
    driver.click_text("Cancel");
    driver.settle(3);
    assert_eq!(current(&driver), second);
    driver.step(vec![key(egui::Key::W, egui::Modifiers::COMMAND)]);
    driver.settle(4);
    driver.click_text("Don't Save");
    driver.settle(4);
    assert_eq!(current(&driver), first);
}
