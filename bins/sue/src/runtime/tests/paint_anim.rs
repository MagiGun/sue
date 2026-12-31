//! Sue Paint: cels, the Timeline, the light table, timelapse.

use super::*;

mod cut;
mod cuts;
mod graph;
mod mixer;
mod motion_presets;
mod nodes;
mod pins;
mod repeat;
mod sound;
mod storyboard;

#[test]
fn sue_paint_animates_cels_on_a_timeline_and_exports_them() {
    let (mut runtime, root) = runtime("paint-anim");
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut now = start;
    runtime.request(
        ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
        &mut NoTextures,
        now,
    );
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), now, |_| Vec::new());
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let mut step = |runtime: &mut Runtime, events: Vec<egui::Event>| {
        frame_with(runtime, &ctx, now, events);
        now += Duration::from_millis(8);
    };
    step(
        &mut runtime,
        vec![key(egui::Key::N, egui::Modifiers::COMMAND)],
    );
    step(
        &mut runtime,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    step(&mut runtime, Vec::new());
    let command = |runtime: &mut Runtime, name: &str| {
        runtime.request(
            ShellRequest::AppletCommand {
                applet: paint.clone(),
                command: name.to_owned(),
            },
            &mut NoTextures,
            start,
        );
    };
    let picture = runtime
        .applets
        .get(&paint)
        .and_then(|applet| applet.focus())
        .unwrap();
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let middle = paint_middle(&runtime);
    let mut stroke = |runtime: &mut Runtime, y: f32| {
        let (from, to) = (middle + vec2(-60.0, y), middle + vec2(60.0, y));
        step(
            runtime,
            vec![egui::Event::PointerMoved(from), press(from, true)],
        );
        step(
            runtime,
            vec![
                egui::Event::PointerMoved(middle + vec2(0.0, y)),
                egui::Event::PointerMoved(to),
            ],
        );
        step(runtime, vec![press(to, false)]);
    };

    // A cel at frame 1 drawn high, another from frame 4 drawn low.
    command(&mut runtime, "anim.cel.new");
    stroke(&mut runtime, -40.0);
    for _ in 0..3 {
        command(&mut runtime, "anim.next");
    }
    command(&mut runtime, "anim.cel.new");
    stroke(&mut runtime, 40.0);
    let arena = &runtime.engine.world.arena;
    let sequence = sue_paint::anim::timeline(arena, picture).expect("a timeline");
    let keys = sue_paint::anim::keys(&sequence.tracks[0], sequence.rate);
    assert_eq!(
        keys.iter().map(|(frame, _)| *frame).collect::<Vec<_>>(),
        vec![0, 3]
    );

    // Onion skin and undo.
    command(&mut runtime, "anim.onion");
    let depth = runtime.engine.history.depth();
    command(&mut runtime, "anim.cel.new");
    assert_eq!(
        runtime.engine.history.depth(),
        depth + 1,
        "a cel is one step"
    );
    step(
        &mut runtime,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert_eq!(runtime.engine.history.depth(), depth);

    // File, Import, Audio: a sound on an audio track, from the frame
    // shown; playing the animation plays it, stopping stops it.
    std::fs::create_dir_all(&root).unwrap();
    let tone = sue_core::PCMFloat1D::new(8_000, 1, vec![0.2; 8_000]).unwrap();
    std::fs::write(root.join("Tone.wav"), sue_io::encode_wav(&tone)).unwrap();
    runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(paint.clone()), "anim-audio", "Import Audio"),
            path: root.join("Tone.wav"),
        },
        &mut NoTextures,
        start,
    );
    let sequence = sue_paint::anim::timeline(&runtime.engine.world.arena, picture).unwrap();
    assert_eq!(
        sue_paint::anim::audio_tracks(sequence).len(),
        1,
        "an audio track"
    );
    command(&mut runtime, "anim.first");
    command(&mut runtime, "anim.play");
    step(&mut runtime, Vec::new());
    assert!(
        runtime.transport.is_playing_for("sue-paint"),
        "the sound plays with it"
    );
    command(&mut runtime, "anim.play");
    step(&mut runtime, Vec::new());
    assert!(
        !runtime.transport.is_playing_for("sue-paint"),
        "and stops with it"
    );
    // Back to the second cel's frame for what follows.
    command(&mut runtime, "anim.first");
    for _ in 0..3 {
        command(&mut runtime, "anim.next");
    }

    // Onion Skin Settings keeps its settings on the picture.
    command(&mut runtime, "anim.onion_settings");
    step(&mut runtime, Vec::new());
    step(
        &mut runtime,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    let arena = &runtime.engine.world.arena;
    assert!(
        arena
            .get_by_id(picture)
            .unwrap()
            .property(sue_paint::anim::ONION)
            .is_some()
    );
    assert_eq!(
        sue_paint::anim::Onion::of(arena, picture),
        sue_paint::anim::Onion::default()
    );

    // The light table: the cel being drawn cannot trace itself; the
    // first cel, picked in the Layer palette, goes on its light table.
    let (first, second) = (keys[0].1.unwrap(), keys[1].1.unwrap());
    command(&mut runtime, "anim.light_table.register");
    assert!(sue_paint::anim::light_table(&runtime.engine.world.arena, second).is_empty());
    command(&mut runtime, "layer.select_below");
    command(&mut runtime, "anim.light_table.register");
    assert_eq!(
        sue_paint::anim::light_table(&runtime.engine.world.arena, second),
        vec![first]
    );
    step(
        &mut runtime,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert!(sue_paint::anim::light_table(&runtime.engine.world.arena, second).is_empty());

    // The image sequence shows one cel per frame.
    std::fs::create_dir_all(&root).unwrap();
    runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(
                Some(paint.clone()),
                "anim-sequence",
                "Export Animation",
                "Walk.png",
            ),
            path: root.join("Walk.png"),
        },
        &mut NoTextures,
        start,
    );
    // The export runs in the background; the window draws meanwhile.
    until_exports_end(&mut runtime, |runtime| step(runtime, Vec::new()));
    let ink = |frame: u32, upper: bool| {
        let bytes = std::fs::read(root.join(format!("Walk-{frame:04}.png"))).unwrap();
        let tile = sue_io::decode_png(&bytes).unwrap().tile;
        let (width, height) = (tile.width(), tile.height());
        let pixels = tile.bytes().unwrap();
        let rows = if upper {
            0..height / 2
        } else {
            height / 2..height
        };
        rows.flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|(x, y)| pixels[((y * width + x) * 4) as usize] < 100)
            .count()
    };
    assert!(
        ink(2, true) > 50 && ink(2, false) == 0,
        "frame 2 shows the first cel"
    );
    assert!(
        ink(5, false) > 50 && ink(5, true) == 0,
        "frame 5 shows the second cel"
    );
    assert!(root.join("Walk-0024.png").exists(), "every frame");
    runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(
                Some(paint.clone()),
                "anim-gif",
                "Export Animation",
                "Walk.gif",
            ),
            path: root.join("Walk.gif"),
        },
        &mut NoTextures,
        start,
    );
    until_exports_end(&mut runtime, |runtime| step(runtime, Vec::new()));
    assert!(
        std::fs::read(root.join("Walk.gif"))
            .unwrap()
            .starts_with(b"GIF8")
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sue_paint_light_table_moves_registers_files_and_shows_on_every_cel() {
    let (mut runtime, root) = runtime("paint-light-table");
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut now = start;
    runtime.request(
        ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
        &mut NoTextures,
        now,
    );
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), now, |_| Vec::new());
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let mut step = |runtime: &mut Runtime, events: Vec<egui::Event>| {
        frame_with(runtime, &ctx, now, events);
        now += Duration::from_millis(16);
    };
    let plain = egui::Modifiers::NONE;
    step(
        &mut runtime,
        vec![key(egui::Key::N, egui::Modifiers::COMMAND)],
    );
    step(&mut runtime, vec![key(egui::Key::Enter, plain)]);
    step(&mut runtime, Vec::new());
    let command = |runtime: &mut Runtime, name: &str| {
        runtime.request(
            ShellRequest::AppletCommand {
                applet: paint.clone(),
                command: name.to_owned(),
            },
            &mut NoTextures,
            start,
        );
    };
    let picture = runtime
        .applets
        .get(&paint)
        .and_then(|applet| applet.focus())
        .unwrap();
    // A reference layer, then a timeline with a cel to draw.
    command(&mut runtime, "layer.new");
    let reference = sue_paint::doc::layers(&runtime.engine.world.arena, picture)
        .last()
        .unwrap()
        .id;
    command(&mut runtime, "anim.layer.folder");
    command(&mut runtime, "anim.cel.new");
    step(&mut runtime, Vec::new());
    // The reference layer on the general light table. The cel sits in
    // its animation folder, on top of the stack.
    let arena = &runtime.engine.world.arena;
    let cel = sue_paint::doc::layers(arena, picture)
        .into_iter()
        .rev()
        .find(|info| sue_paint::anim::cel_folder(arena, info.id).is_some())
        .unwrap()
        .id;
    assert_ne!(cel, reference);
    command(&mut runtime, "layer.select_below");
    command(&mut runtime, "anim.light_table.register_general");
    step(&mut runtime, Vec::new());
    assert_eq!(
        sue_paint::anim::general_light_table(&runtime.engine.world.arena, picture),
        vec![reference]
    );
    // The Light table tool moves it, as one step; Reset puts it back.
    command(&mut runtime, "anim.light_table.tool");
    let middle = paint_middle(&runtime);
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: plain,
    };
    let depth = runtime.engine.history.depth();
    step(
        &mut runtime,
        vec![egui::Event::PointerMoved(middle), press(middle, true)],
    );
    for part in 1..=5 {
        step(
            &mut runtime,
            vec![egui::Event::PointerMoved(
                middle + vec2(part as f32 * 10.0, 0.0),
            )],
        );
    }
    step(&mut runtime, vec![press(middle + vec2(50.0, 0.0), false)]);
    let place = |runtime: &Runtime| {
        sue_paint::anim::place_of(runtime.engine.world.arena.get_by_id(reference).unwrap())
    };
    assert!(place(&runtime)[0] > 5.0, "moved: {:?}", place(&runtime));
    assert_eq!(runtime.engine.history.depth(), depth + 1, "one undo step");
    command(&mut runtime, "anim.light_table.reset");
    assert_eq!(place(&runtime), [0.0; 3], "back where it was");
    command(&mut runtime, "anim.light_table.tool");
    // Select and register file: a picture on the cel's light table
    // only, hidden in the picture itself.
    let file = root.join("trace.png");
    std::fs::create_dir_all(&root).unwrap();
    let tile = sue_core::RasterTile2D::from_bytes(
        8,
        8,
        sue_core::PixelFormat::Rgba8,
        [10, 20, 30, 255].repeat(64),
    )
    .unwrap();
    std::fs::write(&file, sue_io::encode_png(&tile).unwrap()).unwrap();
    command(&mut runtime, "layer.select_above");
    command(&mut runtime, "anim.light_table.file");
    let _ = runtime.answer_pick(&file, &mut NoTextures, start);
    step(&mut runtime, Vec::new());
    let arena = &runtime.engine.world.arena;
    let on_cel = sue_paint::anim::light_table(arena, cel);
    assert_eq!(on_cel.len(), 1, "the file is on the cel's light table");
    let entity = arena.get_by_id(on_cel[0]).unwrap();
    assert_eq!(
        entity
            .property(sue_paint::anim::ONLY)
            .and_then(sue_core::Value::as_bool),
        Some(true)
    );
    assert_eq!(
        entity
            .property(sue_model::picture::VISIBLE)
            .and_then(sue_core::Value::as_bool),
        Some(false),
        "never shown in the picture itself"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sue_paint_exposure_sheet_goes_out_and_back_as_csv() {
    let (mut runtime, root) = runtime("paint-xsheet");
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut now = start;
    runtime.request(
        ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
        &mut NoTextures,
        now,
    );
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), now, |_| Vec::new());
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let mut step = |runtime: &mut Runtime, events: Vec<egui::Event>| {
        frame_with(runtime, &ctx, now, events);
        now += Duration::from_millis(16);
    };
    let plain = egui::Modifiers::NONE;
    step(
        &mut runtime,
        vec![key(egui::Key::N, egui::Modifiers::COMMAND)],
    );
    step(&mut runtime, vec![key(egui::Key::Enter, plain)]);
    step(&mut runtime, Vec::new());
    let command = |runtime: &mut Runtime, name: &str| {
        runtime.request(
            ShellRequest::AppletCommand {
                applet: paint.clone(),
                command: name.to_owned(),
            },
            &mut NoTextures,
            start,
        );
    };
    // Cel 1 on frame 1, cel 2 on frame 3.
    for name in [
        "anim.layer.folder",
        "anim.cel.new",
        "anim.next",
        "anim.next",
        "anim.cel.new",
    ] {
        command(&mut runtime, name);
    }
    let sheet = root.join("sheet.csv");
    command(&mut runtime, "file.export.exposure_sheet");
    let _ = runtime.answer_pick(&sheet, &mut NoTextures, start);
    step(&mut runtime, Vec::new());
    let text = std::fs::read_to_string(&sheet).expect("written");
    let rows: Vec<&str> = text.lines().collect();
    assert!(rows[0].starts_with("Frame,"), "{text}");
    assert_eq!(rows.len(), 25, "a header and 24 frames");
    assert_eq!((rows[1], rows[2], rows[3]), ("1,1", "2,", "3,2"));
    // Swapped in the file and read back: cel 2 first, then cel 1.
    let swapped = text
        .replacen(
            "1,1
", "1,2
", 1,
        )
        .replacen(
            "3,2
", "3,1
", 1,
        );
    std::fs::write(&sheet, swapped).unwrap();
    command(&mut runtime, "file.import.exposure_sheet");
    let _ = runtime.answer_pick(&sheet, &mut NoTextures, start);
    step(&mut runtime, Vec::new());
    command(&mut runtime, "file.export.exposure_sheet");
    let again = root.join("again.csv");
    let _ = runtime.answer_pick(&again, &mut NoTextures, start);
    let text = std::fs::read_to_string(&again).expect("written again");
    let rows: Vec<&str> = text.lines().collect();
    assert_eq!((rows[1], rows[3]), ("1,2", "3,1"));
    // Digital sheet uses the native dialog path as well, including
    // choosing a format on devices without extension filters.
    let digital = root.join("timing.xdts");
    command(&mut runtime, "file.export.xdts");
    let pick = runtime.pending_pick().expect("choose digital sheet");
    assert!(
        pick.save_as
            .as_ref()
            .is_some_and(|name| name.ends_with(".xdts"))
    );
    let _ = runtime.answer_pick(&digital, &mut NoTextures, start);
    step(&mut runtime, Vec::new());
    let data = std::fs::read_to_string(&digital).expect("written digital sheet");
    let (head, body) = data.split_once('\n').unwrap();
    assert_eq!(head.trim_end(), "exchangeDigitalTimeSheet Save Data");
    let tree: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(tree["timeTables"][0]["duration"], 24);
    command(&mut runtime, "anim.first");
    command(&mut runtime, "anim.cel.show.blank");
    step(&mut runtime, Vec::new());
    let depth = runtime.engine.history.depth();
    command(&mut runtime, "file.import.exposure_sheet");
    let _ = runtime.answer_pick(&digital, &mut NoTextures, start);
    step(&mut runtime, Vec::new());
    assert_eq!(runtime.engine.history.depth(), depth + 1);
    command(&mut runtime, "file.export.exposure_sheet");
    let restored = root.join("restored.csv");
    let _ = runtime.answer_pick(&restored, &mut NoTextures, start);
    assert_eq!(std::fs::read_to_string(&restored).unwrap(), text);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sue_paint_records_a_timelapse_and_exports_it_as_a_video() {
    let (mut runtime, root) = runtime("paint-timelapse");
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut now = start;
    runtime.request(
        ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
        &mut NoTextures,
        now,
    );
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), now, |_| Vec::new());
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let mut step = |runtime: &mut Runtime, events: Vec<egui::Event>| {
        frame_with(runtime, &ctx, now, events);
        now += Duration::from_millis(8);
    };
    let plain = egui::Modifiers::NONE;
    step(
        &mut runtime,
        vec![key(egui::Key::N, egui::Modifiers::COMMAND)],
    );
    step(&mut runtime, vec![key(egui::Key::Enter, plain)]);
    step(&mut runtime, Vec::new());
    let picture = runtime
        .applets
        .get(&paint)
        .and_then(|applet| applet.focus())
        .unwrap();
    let command = |runtime: &mut Runtime, command: &str| {
        runtime.request(
            ShellRequest::AppletCommand {
                applet: paint.clone(),
                command: command.to_owned(),
            },
            &mut NoTextures,
            start,
        );
    };
    // File, Timelapse, Record Timelapse: the picture keeps that, and a
    // frame goes in for the canvas as it is and after each stroke.
    command(&mut runtime, "file.timelapse.record");
    for _ in 0..3 {
        step(&mut runtime, Vec::new());
    }
    let dir = sue_paint::timelapse::folder(&runtime.engine.catalog.folders["paint"], picture);
    assert_eq!(sue_paint::timelapse::frames(&dir).len(), 1);
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let middle = runtime.shell.page_rect().center();
    step(&mut runtime, vec![key(egui::Key::P, plain)]);
    for y in [-40.0, 40.0] {
        let (a, b) = (middle + vec2(-80.0, y), middle + vec2(80.0, y));
        step(
            &mut runtime,
            vec![egui::Event::PointerMoved(a), press(a, true)],
        );
        step(
            &mut runtime,
            vec![
                egui::Event::PointerMoved(middle + vec2(0.0, y)),
                egui::Event::PointerMoved(b),
            ],
        );
        step(&mut runtime, vec![press(b, false)]);
        for _ in 0..3 {
            step(&mut runtime, Vec::new());
        }
    }
    assert_eq!(sue_paint::timelapse::frames(&dir).len(), 3, "one a stroke");
    // Export Timelapse writes a video of them.
    std::fs::create_dir_all(&root).unwrap();
    runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(
                Some(paint.clone()),
                "timelapse",
                "Export Timelapse",
                "Drawing.avi",
            ),
            path: root.join("Drawing.avi"),
        },
        &mut NoTextures,
        start,
    );
    until_exports_end(&mut runtime, |runtime| step(runtime, Vec::new()));
    let video = std::fs::read(root.join("Drawing.avi")).unwrap();
    assert_eq!(&video[..4], b"RIFF");
    assert_eq!(&video[8..12], b"AVI ");
    // Stopping keeps the frames but adds no more.
    command(&mut runtime, "file.timelapse.record");
    let a = middle + vec2(-80.0, 80.0);
    step(
        &mut runtime,
        vec![egui::Event::PointerMoved(a), press(a, true)],
    );
    step(
        &mut runtime,
        vec![egui::Event::PointerMoved(a + vec2(60.0, 0.0))],
    );
    step(&mut runtime, vec![press(a + vec2(60.0, 0.0), false)]);
    for _ in 0..3 {
        step(&mut runtime, Vec::new());
    }
    assert_eq!(sue_paint::timelapse::frames(&dir).len(), 3);
    let _ = std::fs::remove_dir_all(&dir);

    // Edit, Register Material, Image keeps the drawing in the Material
    // palette; pasting it makes a new layer with it in the middle.
    let materials = runtime.engine.catalog.folders["paint"].join("materials");
    let _ = std::fs::remove_dir_all(&materials);
    command(&mut runtime, "edit.material.image");
    step(&mut runtime, Vec::new());
    step(&mut runtime, vec![key(egui::Key::Enter, plain)]);
    assert_eq!(
        std::fs::read_dir(&materials).unwrap().count(),
        1,
        "one material file"
    );
    let before = sue_paint::doc::layers(&runtime.engine.world.arena, picture).len();
    command(&mut runtime, "edit.material.paste");
    let stack = sue_paint::doc::layers(&runtime.engine.world.arena, picture);
    assert_eq!(stack.len(), before + 1);
    let pasted =
        sue_paint::doc::raster(&runtime.engine.world.arena, stack.last().unwrap().id).unwrap();
    assert!(
        pasted.bytes().unwrap().chunks(4).any(|pixel| pixel[3] > 0),
        "with the drawing on it"
    );
    let _ = std::fs::remove_dir_all(&materials);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sue_paint_timeline_zooms_and_pans_with_the_wheel_and_the_middle_button() {
    let mut paint = PaintDriver::new("paint-timeline-nav");
    // New Timeline asks for its settings; Enter keeps them.
    paint.command("anim.timeline.new");
    paint.settle(2);
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(2);
    // The timeline makes no folder by itself (TR-15): one is made here.
    paint.command("anim.layer.folder");
    let texts = paint.settle(30);
    // The Timeline sits under the canvas: its frames' numbers along
    // its ruler, one at each division line (every 6 frames).
    let frames = egui::Rect::from_min_max(Pos2::new(380.0, 600.0), Pos2::new(1100.0, 900.0));
    let label = |texts: &[(String, egui::Rect)], name: &str| {
        text_in(texts, name, frames).unwrap_or_else(|| {
            panic!("frame {name} is numbered on the Timeline's ruler: {texts:?}")
        })
    };
    let (seven, thirteen) = (label(&texts, "7"), label(&texts, "13"));
    assert!((seven.top() - thirteen.top()).abs() < 0.5, "one ruler");
    let spacing = thirteen.left() - seven.left();
    assert!(spacing > 10.0, "{spacing}");
    let wheel = |delta: egui::Vec2, modifiers| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers,
    };

    // The wheel up over frame 7 zooms in around it.
    let over = seven.left_center() + vec2(1.0, 0.0);
    paint.step(vec![egui::Event::PointerMoved(over)]);
    paint.step(vec![wheel(vec2(0.0, 60.0), egui::Modifiers::NONE)]);
    let texts = paint.settle(30);
    let (seven_now, thirteen_now) = (label(&texts, "7"), label(&texts, "13"));
    let zoomed = thirteen_now.left() - seven_now.left();
    assert!(
        zoomed > spacing * 1.15,
        "frames are wider: {spacing} then {zoomed}"
    );
    assert!(
        (seven_now.left() - seven.left()).abs() < 3.0,
        "frame 7 stays under the pointer: {seven:?} then {seven_now:?}"
    );

    // Shift and the wheel pan sideways: later frames come in, the
    // zoom stays.
    let ten = label(&texts, "13");
    paint.step(vec![
        egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
        wheel(vec2(0.0, -60.0), egui::Modifiers::SHIFT),
    ]);
    let texts = paint.settle(30);
    paint.step(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
    let texts_after = paint.settle(2);
    let ten_now = label(&texts_after, "13");
    let nineteen_now = label(&texts, "19");
    assert!(
        (ten_now.left() - (ten.left() - 60.0)).abs() < 3.0,
        "frame 13 moved 60 points left: {ten:?} then {ten_now:?}"
    );
    assert!(
        ((nineteen_now.left() - ten_now.left()) - zoomed).abs() < 1.0,
        "the zoom stays"
    );

    // A middle-button drag pans the frames with the pointer.
    let from = ten_now.center() + vec2(0.0, 40.0);
    let texts = paint.drag(from, from + vec2(45.0, 0.0), egui::PointerButton::Middle);
    let ten_dragged = label(&texts, "13");
    assert!(
        (ten_dragged.left() - (ten_now.left() + 45.0)).abs() < 3.0,
        "frame 13 followed the middle button: {ten_now:?} then {ten_dragged:?}"
    );

    // The eye beside the animation folder hides and shows the folder
    // itself, the one the Layer palette lists.
    let folder_shown = |paint: &PaintDriver| {
        paint
            .runtime
            .engine
            .world
            .arena
            .iter()
            .filter(|(_, entity)| animation_folder(entity))
            .map(|(_, entity)| sue_model::picture::LayerStyle::of(entity).visible)
            .collect::<Vec<bool>>()
    };
    assert_eq!(folder_shown(&paint), [true]);
    let name = texts
        .iter()
        .find(|(text, rect)| {
            text.starts_with("Folder") && rect.top() > ten_dragged.bottom() && rect.left() < 530.0
        })
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("the animation folder's name beside its track: {texts:?}"));
    let eye = Pos2::new(name.left() - 34.0, name.center().y);
    let click = |paint: &mut PaintDriver| {
        let press = |pressed| egui::Event::PointerButton {
            pos: eye,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        paint.step(vec![egui::Event::PointerMoved(eye)]);
        paint.step(vec![press(true)]);
        paint.step(vec![press(false)]);
        paint.settle(3);
    };
    click(&mut paint);
    assert_eq!(folder_shown(&paint), [false], "the eye hid the folder");
    click(&mut paint);
    assert_eq!(folder_shown(&paint), [true], "and showed it again");
    assert!(
        paint
            .runtime
            .shell
            .message()
            .is_none_or(|(_, error)| !error),
        "{:?}",
        paint.runtime.shell.message()
    );
}

// ----- The timeline's interface (P4-7) ---------------------------------------

/// The arena as bytes (entities, ids, relations), to compare before and
/// after an undo.
pub(super) fn arena_bytes(paint: &PaintDriver) -> Vec<u8> {
    let mut out = sue_core::codec::Writer::new();
    paint.runtime.engine.world.arena.encode(&mut out);
    out.into_bytes()
}

/// The picture open in Sue Paint.
pub(super) fn open_picture(paint: &PaintDriver) -> sue_core::EntityId {
    paint
        .runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|applet| applet.focus())
        .expect("a canvas")
}

/// The picture's timeline, cloned.
fn timeline_of(paint: &PaintDriver) -> sue_model::Sequence {
    sue_paint::anim::timeline(&paint.runtime.engine.world.arena, open_picture(paint))
        .expect("a timeline")
        .clone()
}

#[test]
fn drawing_roles_navigate_and_do_not_copy_the_source_mark() {
    use sue_paint::anim::{self, cels::drawing::Role};
    let mut paint = PaintDriver::new("drawing-roles");
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    paint.command("anim.drawing.key");
    let role = |paint: &PaintDriver, frame| {
        let sequence = timeline_of(paint);
        let id = anim::cel_at(&sequence.tracks[0], sequence.rate, frame).unwrap();
        Role::of(paint.runtime.engine.world.arena.get_by_id(id).unwrap())
    };
    assert_eq!(role(&paint, 0), Some(Role::Key));
    paint.command("anim.cel.duplicate");
    assert_eq!(role(&paint, 1), None);
    paint.command("anim.drawing.breakdown");
    paint.command("anim.cel.duplicate");
    paint.command("anim.drawing.key");
    assert_eq!(role(&paint, 1), Some(Role::Breakdown));
    assert_eq!(role(&paint, 2), Some(Role::Key));
    paint.command("anim.drawing.prev");
    paint.command("anim.drawing.between");
    assert_eq!(role(&paint, 0), Some(Role::Between));
    paint.command("anim.drawing.next");
    paint.command("anim.drawing.clear");
    assert_eq!(role(&paint, 2), None);
    paint.command("edit.undo");
    assert_eq!(role(&paint, 2), Some(Role::Key));
    assert_eq!(role(&paint, 1), Some(Role::Breakdown));
}

#[test]
fn duplicate_cel_shortcut_assigns_and_selects_an_independent_drawing() {
    use sue_paint::anim;
    let mut paint = PaintDriver::new("duplicate-cel");
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    paint.settle(4);
    line_on_canvas(&mut paint, -35.);
    paint.settle(5);
    let shown = |paint: &PaintDriver, frame| {
        let sequence = timeline_of(paint);
        anim::cel_at(&sequence.tracks[0], sequence.rate, frame).unwrap()
    };
    let ink = |paint: &PaintDriver, layer| {
        sue_paint::doc::raster(&paint.runtime.engine.world.arena, layer)
            .unwrap()
            .bytes()
            .unwrap()
            .to_vec()
    };
    let first = shown(&paint, 0);
    let original = ink(&paint, first);
    assert!(original.iter().any(|&v| v != 0));
    let rice = &mut paint.runtime.engine.world.rice;
    let (setting, value) = sue_wm::shortcuts::bind(
        rice,
        "sue_paint_keys",
        "anim.cel.duplicate",
        &"F6".parse().unwrap(),
    );
    rice.set(&setting, value).unwrap();
    let before = paint.runtime.engine.history.depth();
    press(&mut paint, egui::Key::F6);
    paint.settle(5);
    assert_eq!(paint.runtime.engine.history.depth(), before + 1);
    let copy = shown(&paint, 1);
    assert_ne!(copy, first);
    assert!(ink(&paint, copy) == original);
    line_on_canvas(&mut paint, 35.);
    paint.settle(5);
    assert!(ink(&paint, copy) != original);
    assert!(ink(&paint, first) == original);
    paint.command("edit.undo");
    paint.command("edit.undo");
    paint.settle(4);
    assert_eq!(shown(&paint, 1), first);
    assert!(paint.runtime.engine.world.arena.get_by_id(copy).is_err());
    paint.command("edit.redo");
    paint.settle(4);
    assert_eq!(shown(&paint, 1), copy);
    assert!(ink(&paint, copy) == original);
}

/// Whether `entity` carries the animation folder flag set to on.
fn animation_folder(entity: &sue_core::Entity) -> bool {
    entity
        .property("folder.animation")
        .is_some_and(|flag| flag.as_bool() == Some(true))
}

/// One press of `key` with no modifier.
pub(super) fn press(paint: &mut PaintDriver, key_name: egui::Key) {
    paint.step(vec![key(key_name, egui::Modifiers::NONE)]);
    paint.settle(2);
}

/// The control on the row of the label `label`, right of it: what a
/// dialog's form draws there, found by where the label was drawn.
pub(super) fn right_of(paint: &PaintDriver, label: &str) -> egui::Rect {
    // The text list also includes the timeline under the dialog. A form
    // draws each label before its control, so ignore earlier layers.
    let row = paint
        .texts
        .iter()
        .rposition(|(text, _)| text == label)
        .unwrap_or_else(|| panic!("{label:?} is on screen: {:?}", paint.texts));
    let at = paint.texts[row].1;
    paint.texts[row + 1..]
        .iter()
        .filter(|(_, rect)| {
            (rect.center().y - at.center().y).abs() < 8.0 && rect.left() > at.right()
        })
        .map(|(_, rect)| *rect)
        .min_by(|a, b| a.left().total_cmp(&b.left()))
        .unwrap_or_else(|| panic!("a field beside {label:?}: {:?}", paint.texts))
}

/// Clicks the field at `rect`, types `text` over what it holds and ends
/// typing with Tab.
pub(super) fn type_into(paint: &mut PaintDriver, rect: egui::Rect, text: &str) {
    let at = rect.center();
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![button(true)]);
    paint.step(vec![button(false)]);
    paint.settle(2);
    paint.step(vec![key(egui::Key::A, egui::Modifiers::COMMAND)]);
    paint.step(vec![egui::Event::Text(text.to_owned())]);
    paint.step(vec![key(egui::Key::Tab, egui::Modifiers::NONE)]);
    paint.settle(2);
}

/// Types `text` into the field beside the label `label`.
pub(super) fn fill(paint: &mut PaintDriver, label: &str, text: &str) {
    let rect = right_of(paint, label);
    type_into(paint, rect, text);
}

/// Hands Sue Paint the file a save dialog for `purpose` would pick.
fn picked(paint: &mut PaintDriver, purpose: &str, path: &std::path::Path) {
    let applet = AppletId::new(sue_paint::ID).unwrap();
    paint.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(Some(applet), purpose, "Export", "x"),
            path: path.to_path_buf(),
        },
        &mut NoTextures,
        paint.now,
    );
    paint.settle(2);
    // An export runs in the background: wait until it has said how it
    // went.
    paint.finish_exports();
}

/// Draws a short line across the canvas `dy` points from its middle.
pub(super) fn line_on_canvas(paint: &mut PaintDriver, dy: f32) {
    let middle = paint_middle(&paint.runtime);
    paint.drag(
        middle + vec2(-80.0, dy),
        middle + vec2(80.0, dy),
        egui::PointerButton::Primary,
    );
}

/// An animation folder with a drawn cel on frame 1 and another on frame
/// 4, and a 2 second tone on the timeline.
pub(super) fn walk(paint: &mut PaintDriver) {
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    paint.settle(2);
    line_on_canvas(paint, -40.0);
    for _ in 0..3 {
        paint.command("anim.next");
    }
    paint.command("anim.cel.new");
    paint.settle(2);
    line_on_canvas(paint, 40.0);
    std::fs::create_dir_all(&paint.root).unwrap();
    let tone: Vec<f32> = (0..96_000)
        .map(|index| (index as f32 * 0.05).sin() * 0.5)
        .collect();
    let tone = sue_core::PCMFloat1D::new(48_000, 1, tone).unwrap();
    let path = paint.root.join("Tone.wav");
    std::fs::write(&path, sue_io::encode_wav(&tone)).unwrap();
    paint.command("anim.first");
    let applet = AppletId::new(sue_paint::ID).unwrap();
    paint.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(applet), "anim-audio", "Import Audio"),
            path,
        },
        &mut NoTextures,
        paint.now,
    );
    paint.settle(4);
}

#[test]
fn sue_paint_new_timeline_asks_first_and_gives_every_layer_a_track() {
    // TR-15, AB-7, ABV-2: New Timeline is a dialog; it makes no folder,
    // and every layer, the paper included, gets a track.
    let mut paint = PaintDriver::new("paint-timeline-new");
    let picture = open_picture(&paint);
    let before = arena_bytes(&paint);
    paint.command("anim.timeline.new");
    paint.settle(3);
    assert!(
        paint.rect_of("Timeline name").is_some(),
        "{:?}",
        paint.texts
    );
    fill(&mut paint, "Timeline name", "Walk cycle");
    fill(&mut paint, "Playback time", "48");
    press(&mut paint, egui::Key::Enter);
    let arena = &paint.runtime.engine.world.arena;
    let sequence = sue_paint::anim::timeline(arena, picture).expect("a timeline");
    assert!(
        sue_paint::anim::folders(sequence).is_empty(),
        "no folder made"
    );
    let layers = sue_paint::doc::layers(arena, picture).len();
    assert_eq!(sequence.tracks.len(), layers, "a track a layer");
    assert_eq!(sue_paint::anim::length(arena, picture), 48);
    assert_eq!(
        sue_paint::anim::setup::Settings::of(arena, picture).name,
        "Walk cycle"
    );
    let after = arena_bytes(&paint);
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    assert!(arena_bytes(&paint) == before, "one undo takes it all back");
    paint
        .runtime
        .engine
        .history
        .redo(&mut paint.runtime.engine.world)
        .unwrap();
    assert!(arena_bytes(&paint) == after, "redo");
    // A second timeline keeps the first one pick away (ABV-4).
    paint.command("anim.timeline.new");
    paint.settle(3);
    press(&mut paint, egui::Key::Enter);
    let arena = &paint.runtime.engine.world.arena;
    assert_eq!(sue_paint::anim::setup::timelines(arena, picture).len(), 2);
    let texts = paint.settle(4);
    assert!(
        texts.iter().any(|(text, _)| text == "Timeline 2"),
        "the picker names the timeline shown"
    );
}

#[test]
fn sue_paint_exports_an_mp4_with_its_sound_and_falls_back_to_avi() {
    // A25-12, D22: the movie dialog offers MP4 (H.264) first where Windows
    // has an encoder; the movie carries the timeline's sound.
    let mut paint = PaintDriver::new("paint-movie");
    walk(&mut paint);
    paint.command("file.export.movie");
    let texts = paint.settle(3);
    let mp4 = sue_platform::movie::mp4_available();
    if mp4 {
        assert!(
            texts.iter().any(|(text, _)| text == "MP4 (H.264)"),
            "MP4 first: {texts:?}"
        );
    }
    assert!(paint.rect_of("Apply 2D camera effects").is_some());
    fill(&mut paint, "Width", "320");
    press(&mut paint, egui::Key::Enter);
    let file = paint.root.join(if mp4 { "Walk.mp4" } else { "Walk.avi" });
    picked(&mut paint, "anim-movie", &file);
    let bytes = std::fs::read(&file).expect("the movie is written");
    if mp4 {
        assert_eq!(&bytes[4..8], b"ftyp", "an MP4");
        assert!(
            bytes.windows(4).any(|window| window == b"mp4a"),
            "with its sound"
        );
        // Kept for a person to play and look at (the package report).
        if let Ok(keep) = std::env::var("SUE_KEEP_MOVIE") {
            std::fs::write(keep, &bytes).unwrap();
        }
    } else {
        assert_eq!(&bytes[..4], b"RIFF");
        assert!(
            bytes.windows(4).any(|tag| tag == b"auds"),
            "the fallback also includes audio"
        );
    }
    // Where the system has no H.264 encoder, the AVI is offered, and one
    // line says what brings MP4.
    sue_platform::movie::pretend_no_mp4_encoder(true);
    paint.command("file.export.movie");
    let texts = paint.settle(3);
    let says = if cfg!(windows) {
        "Media Feature Pack"
    } else if sue_platform::movie::MP4_NEEDS_FFMPEG {
        "Install ffmpeg"
    } else {
        "H.264 export is unavailable"
    };
    assert!(
        texts.iter().any(|(text, _)| text.contains(says)),
        "{texts:?}"
    );
    assert!(!texts.iter().any(|(text, _)| text == "MP4 (H.264)"));
    press(&mut paint, egui::Key::Enter);
    let avi = paint.root.join("Walk.avi");
    picked(&mut paint, "anim-movie", &avi);
    sue_platform::movie::pretend_no_mp4_encoder(false);
    assert_eq!(&std::fs::read(&avi).unwrap()[..4], b"RIFF");
}

#[test]
fn sue_paint_audio_clip_settings_fade_out_ends_in_silence_and_undo_restores_it() {
    // A fade affects playback and export while the original stays intact.
    let mut paint = PaintDriver::new("paint-audio-clip");
    walk(&mut paint);
    let source = |paint: &PaintDriver| {
        let sequence = timeline_of(paint);
        let track = sue_paint::anim::audio_tracks(&sequence)[0];
        let source = sequence.tracks[track].clips()[0].source;
        let entity = paint.runtime.engine.world.arena.get_by_id(source).unwrap();
        (source, entity.revision())
    };
    let sound = |paint: &PaintDriver| {
        sue_paint::anim::mix(&paint.runtime.engine.world.arena, &timeline_of(paint)).unwrap()
    };
    let original = source(&paint);
    let loud = sound(&paint);
    let before = arena_bytes(&paint);
    paint.command("anim.audio.settings");
    paint.settle(3);
    fill(&mut paint, "Fade out", "1");
    // Tab out of the number now focuses the lip cue picker. Click
    // the dialog's own OK to commit instead of opening that list.
    paint.click_text("OK");
    paint.settle(3);
    let timeline = timeline_of(&paint);
    let index = sue_paint::anim::audio_tracks(&timeline)[0];
    assert_eq!(
        sue_paint::anim::audio::fades(&timeline.tracks[index].clips()[0]),
        [0.0, 1.0]
    );
    let faded = sound(&paint);
    assert_eq!(source(&paint), original, "no source edit or replacement");
    assert_eq!(faded.frames(), loud.frames(), "a fade keeps the length");
    let tail = &faded.samples()[faded.samples().len() - 200..];
    assert!(
        tail.iter().all(|sample| sample.abs() < 0.01),
        "silence at the end"
    );
    let early = &faded.samples()[1000..2000];
    assert!(
        early.iter().any(|sample| sample.abs() > 0.3),
        "loud before the fade"
    );
    let after = arena_bytes(&paint);
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    assert_eq!(sound(&paint), loud, "undo restores the sound");
    assert!(arena_bytes(&paint) == before, "and nothing else changed");
    paint
        .runtime
        .engine
        .history
        .redo(&mut paint.runtime.engine.world)
        .unwrap();
    assert!(arena_bytes(&paint) == after, "redo");
    // Reopening retains the fade. A cut changes the clip's source window.
    paint.command("anim.audio.settings");
    paint.settle(3);
    fill(&mut paint, "Cut from the start", "0.5");
    fill(&mut paint, "Volume", "-6");
    press(&mut paint, egui::Key::Enter);
    let sequence = timeline_of(&paint);
    let track = sue_paint::anim::audio_tracks(&sequence)[0];
    let clip = &sequence.tracks[track].clips()[0];
    assert!(
        (clip.duration.seconds() - 1.5).abs() < 0.01,
        "{}",
        clip.duration.seconds()
    );
    assert!((sue_paint::anim::volume_of(clip) - 0.501).abs() < 0.01);
    assert!((clip.source_in.seconds() - 0.5).abs() < 0.001);
    assert_eq!(sue_paint::anim::audio::fades(clip), [0.0, 1.0]);
    assert_eq!(source(&paint), original);
    assert_eq!(sound(&paint).frames(), 72_000);
    // Zeroing the fields retrieves the head and tail without using Undo.
    paint.command("anim.audio.settings");
    paint.settle(3);
    fill(&mut paint, "Cut from the start", "0");
    fill(&mut paint, "Fade out", "0");
    fill(&mut paint, "Volume", "0");
    press(&mut paint, egui::Key::Enter);
    assert_eq!(source(&paint), original);
    assert!(sound(&paint) == loud);
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn sue_paint_exports_sequences_cels_animated_pictures_and_sound_with_their_settings() {
    let mut paint = PaintDriver::new("paint-export-settings");
    walk(&mut paint);
    let root = paint.root.clone();
    // A25-11: Image Sequence: a prefix, a first number and a range.
    paint.command("file.export.sequence");
    paint.settle(3);
    let prefix = right_of(&paint, "File name prefix");
    type_into(&mut paint, prefix, "take_");
    fill(&mut paint, "First number", "10");
    fill(&mut paint, "Digits", "2");
    let range = right_of(&paint, "Frames");
    paint.step(vec![egui::Event::PointerMoved(range.center())]);
    paint.click_text("Every frame");
    paint.click_text("These frames");
    fill(&mut paint, "From frame", "3");
    fill(&mut paint, "To frame", "5");
    assert!(
        paint
            .texts
            .iter()
            .any(|(text, _)| text.starts_with("3 images,")),
        "frames 3 through 5 at the timeline rate: {:?}",
        paint.texts
    );
    press(&mut paint, egui::Key::Enter);
    picked(&mut paint, "anim-sequence", &root.join("Walk.png"));
    for number in 10..13 {
        assert!(root.join(format!("take_{number}.png")).exists(), "{number}");
    }
    assert!(!root.join("take_13.png").exists(), "frames 3 to 5 only");
    // Check the cut as well as the count. Walk changes cels on frame 4.
    let image = |number| {
        let bytes = std::fs::read(root.join(format!("take_{number}.png"))).unwrap();
        sue_io::decode_png(&bytes).unwrap().tile
    };
    let second = image(11);
    assert!(
        image(10).bytes().unwrap() != second.bytes().unwrap(),
        "frame 4 starts the second cel"
    );
    assert!(
        image(12).bytes().unwrap() == second.bytes().unwrap(),
        "frame 5 holds the second cel"
    );
    // A25-10: the cels, a folder for each animation folder, so cel "1" of
    // two folders never overwrites the other.
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    paint.settle(2);
    paint.command("file.export.cels");
    paint.settle(3);
    press(&mut paint, egui::Key::Enter);
    picked(&mut paint, "anim-cels", &root.join("Cels.png"));
    let cel_files: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter(|entry| entry.path().join("1.png").exists())
        .collect();
    assert_eq!(cel_files.len(), 2, "two folders, each with its cel 1");
    // AB-12: an animated GIF that loops three times.
    paint.command("file.export.gif");
    paint.settle(3);
    fill(&mut paint, "Loop count", "3");
    // Tab left the keys on the next control, which Enter would press:
    // OK is clicked.
    paint.click_text("Export");
    picked(&mut paint, "anim-gif", &root.join("Walk.gif"));
    let gif = std::fs::read(root.join("Walk.gif")).unwrap();
    let at = gif
        .windows(11)
        .position(|window| window == b"NETSCAPE2.0")
        .unwrap();
    assert_eq!(u16::from_le_bytes([gif[at + 13], gif[at + 14]]), 3);
    // File, Export Animation, Audio: the timeline's sound through the
    // export dialog's sound page.
    paint.command("anim.export.audio");
    paint.settle(3);
    assert!(paint.rect_of("Export").is_some(), "{:?}", paint.texts);
    paint.click_text("Export");
    picked(&mut paint, "anim-sound", &root.join("Walk.wav"));
    let wav = std::fs::read(root.join("Walk.wav")).unwrap();
    assert_eq!(&wav[..4], b"RIFF");
    let read = sue_io::decode_audio(wav, Some("wav")).unwrap().0;
    assert!(read.pcm.frames() > 40_000, "the whole sound");
}

#[test]
fn sue_paint_timeline_picks_moves_copies_and_pastes_frames_by_drag() {
    // AB-3, TR-4, TR-5, A25-2, ABV-12, A25V-13.
    let mut paint = PaintDriver::new("paint-timeline-drag");
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    let texts = paint.settle(10);
    // Where frames sit: the ruler's numbers; where the track sits: its
    // name.
    let number = |name: &str| {
        texts
            .iter()
            // The Timeline under the canvas, not the Layer palette's cels.
            .filter(|(text, rect)| text == name && rect.top() > 700.0 && rect.left() < 1150.0)
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("frame {name} on the ruler: {texts:?}"))
    };
    let row = texts
        .iter()
        // The timeline's track, not the Layer palette's row (P4-5 names
        // the cel a folder shows there too).
        .find(|(text, rect)| {
            text.starts_with("Folder")
                && text.contains(':')
                && rect.top() > 700.0
                && rect.left() < 1100.0
        })
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("the track's name: {texts:?}"));
    // The ruler numbers every division line, six frames apart.
    let step = (number("7").left() - number("1").left()) / 6.0;
    let cell = |frame: u32| {
        Pos2::new(
            number("1").left() + step * (frame as f32 - 1.0) + step / 2.0,
            row.center().y + 4.0,
        )
    };
    // Start in a hold and drag back to the key to pick frames 1 to 3.
    paint.drag(cell(3), cell(1), egui::PointerButton::Primary);
    paint.command("anim.edit.copy");
    paint.settle(2);
    for _ in 0..9 {
        paint.command("anim.next");
    }
    paint.settle(2);
    // Paste lands at the frame shown: a click on the ruler goes there.
    paint.click_text("10");
    let before = arena_bytes(&paint);
    paint.command("anim.edit.paste");
    paint.settle(2);
    let sequence = timeline_of(&paint);
    let keys = sue_paint::anim::keys(&sequence.tracks[0], sequence.rate);
    let cel = keys[0].1.expect("cel 1");
    assert!(
        sue_paint::anim::cel_at(&sequence.tracks[0], sequence.rate, 9) == Some(cel),
        "pasted at frame 10: {keys:?}"
    );
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    assert!(arena_bytes(&paint) == before, "paste undoes");
    // Pick frame 1 alone, then drag it to frame 6: it moves there.
    paint.command("anim.first");
    paint.settle(2);
    // A click on its cel picks it (nothing else is picked).
    let press = |pressed| egui::Event::PointerButton {
        pos: cell(1),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(cell(1))]);
    paint.step(vec![press(true)]);
    paint.step(vec![press(false)]);
    paint.settle(2);
    paint.drag(cell(1), cell(6), egui::PointerButton::Primary);
    let sequence = timeline_of(&paint);
    assert!(
        sue_paint::anim::cel_at(&sequence.tracks[0], sequence.rate, 5) == Some(cel),
        "moved to frame 6: {:?}",
        sue_paint::anim::keys(&sequence.tracks[0], sequence.rate)
    );
    assert!(
        sue_paint::anim::cel_at(&sequence.tracks[0], sequence.rate, 0) != Some(cel),
        "frame 1 is left blank: {:?}",
        sue_paint::anim::keys(&sequence.tracks[0], sequence.rate)
    );
    // A right click names the folder's cels and offers the commands of
    // that frame (A25-23, TR-16, ABV-13).
    let at = cell(2);
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    }]);
    paint.step(vec![egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    let texts = paint.settle(3);
    for name in [
        "1",
        "New Animation Cel",
        "Duplicate Animation Cel",
        "Split Clip",
        "Paste Frames",
        "Track Label",
    ] {
        assert!(
            texts.iter().any(|(text, _)| text == name),
            "{name}: {texts:?}"
        );
    }
}

/// A press and a release of the primary button at `at` with `modifiers`
/// held.
fn click_with(paint: &mut PaintDriver, at: Pos2, modifiers: egui::Modifiers) {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    };
    paint.step(vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::PointerMoved(at),
    ]);
    paint.step(vec![egui::Event::ModifiersChanged(modifiers), button(true)]);
    paint.step(vec![
        egui::Event::ModifiersChanged(modifiers),
        button(false),
    ]);
    paint.step(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
    paint.settle(2);
}

#[test]
fn sue_paint_timeline_holds_runs_double_clicks_and_thumbnails_by_hand() {
    // TR-5, A25V-13 (a picked cel's start dragged: the holds around it
    // change, with a line and the frame it lands on), ABV-12 (Shift and a
    // click picks a run), AB-25 (a double click on a cell shows the layer
    // picked there), A25-21 (Thumbnails: None makes the rows one line),
    // A25-23 (Delete at the top of the right-click menu).
    let mut paint = PaintDriver::new("paint-timeline-holds");
    paint.command("anim.timeline.new");
    paint.settle(2);
    press(&mut paint, egui::Key::Enter);
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    for _ in 0..3 {
        paint.command("anim.next");
    }
    paint.command("anim.cel.new");
    let texts = paint.settle(10);
    let header = timeline_header(&texts);
    // Inside the Timeline (the Layer palette beside it numbers its cels
    // too).
    let timeline = sue_wm::dock::bottom_row(&paint.ctx).expect("the Timeline is docked");
    let number = |texts: &[(String, egui::Rect)], name: &str| {
        texts
            .iter()
            .filter(|(text, rect)| {
                text == name
                    && rect.top() > header.bottom()
                    && rect.left() > 530.0
                    && timeline.contains(rect.center())
            })
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("frame {name} on the ruler: {texts:?}"))
    };
    let track_name = |texts: &[(String, egui::Rect)], start: &str| {
        texts
            .iter()
            .find(|(text, rect)| {
                text.starts_with(start) && rect.top() > header.bottom() && rect.left() < 530.0
            })
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{start}'s track: {texts:?}"))
    };
    let row = track_name(&texts, "Folder 1");
    let (one, seven) = (number(&texts, "1"), number(&texts, "7"));
    let step = (seven.left() - one.left()) / 6.0;
    let cell = |frame: u32| {
        Pos2::new(
            one.left() + step * (frame as f32 - 1.0) + step / 2.0,
            row.center().y + 4.0,
        )
    };
    let shown = |paint: &PaintDriver| {
        let sequence = timeline_of(paint);
        let track = sue_paint::anim::folders(&sequence)[0];
        (0..10)
            .map(|frame| sue_paint::anim::cel_at(&sequence.tracks[track], sequence.rate, frame))
            .collect::<Vec<_>>()
    };
    let start = shown(&paint);
    let (first, second) = (start[0].expect("cel 1"), start[3].expect("cel 2"));
    assert_eq!(
        start[..4],
        [Some(first), Some(first), Some(first), Some(second)]
    );

    // TR-5: drag cel 2's start directly, without selecting it first.
    // Cel 1 holds up to frame 6, as the line showed.
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let from = cell(4);
    let to = cell(7);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(from)]);
    paint.step(vec![button(from, true)]);
    let mut label = false;
    for index in 1..=20 {
        let at = from + (to - from) * (index as f32 / 20.0);
        let texts = paint.step(vec![egui::Event::PointerMoved(at)]);
        // The frame it lands on, under the ruler while dragging.
        label |= index == 20
            && texts
                .iter()
                .any(|(text, rect)| text == "7" && rect.top() > one.bottom());
    }
    paint.step(vec![button(to, false)]);
    paint.settle(4);
    assert!(label, "the frame it lands on is named while dragging");
    let held = shown(&paint);
    assert_eq!(
        held[..8],
        [
            Some(first),
            Some(first),
            Some(first),
            Some(first),
            Some(first),
            Some(first),
            Some(second),
            Some(second)
        ],
        "cel 1 holds to frame 6, cel 2 starts at 7"
    );
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1, "one step");
    // Dragged back past cel 1's start, it stops on frame 2.
    paint.drag(cell(7), cell(1), egui::PointerButton::Primary);
    let shorter = shown(&paint);
    assert_eq!(shorter[..3], [Some(first), Some(second), Some(second)]);
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.settle(2);
    assert!(arena_bytes(&paint) == before, "both drags undo");

    // ABV-12: from frame 1, Shift and a click on frame 3 picks frames 1
    // to 3; Delete Frames then empties those three.
    paint.command("anim.first");
    paint.settle(2);
    click_at(&mut paint, cell(1));
    click_with(&mut paint, cell(3), egui::Modifiers::SHIFT);
    let before = arena_bytes(&paint);
    paint.command("anim.edit.delete");
    paint.settle(2);
    let emptied = shown(&paint);
    assert_eq!(
        emptied[..4],
        [None, None, None, Some(second)],
        "{emptied:?}"
    );
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.settle(2);
    assert!(arena_bytes(&paint) == before, "Delete Frames undoes");

    // AB-25: cel 1 picked (a click on frame 1), a double click on frame 9
    // (cel 2 held there) shows cel 1 from there.
    click_at(&mut paint, cell(1));
    // Long enough apart that the next click is a click of its own.
    paint.settle(40);
    let at = cell(9);
    let press_at = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![press_at(true)]);
    paint.step(vec![press_at(false)]);
    paint.step(vec![press_at(true)]);
    paint.step(vec![press_at(false)]);
    paint.settle(3);
    let sequence = timeline_of(&paint);
    let track = sue_paint::anim::folders(&sequence)[0];
    assert!(
        sue_paint::anim::keys(&sequence.tracks[track], sequence.rate).contains(&(8, Some(first))),
        "a key at frame 9: {:?}",
        sue_paint::anim::keys(&sequence.tracks[track], sequence.rate)
    );

    // A25-23: Delete Frames heads the right-click menu of a frame.
    let at = cell(2);
    let right = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![right(true)]);
    paint.step(vec![right(false)]);
    let texts = paint.settle(3);
    assert!(
        texts.iter().any(|(text, _)| text == "Delete Frames"),
        "{texts:?}"
    );
    press(&mut paint, egui::Key::Escape);

    // A25-21: with no thumbnails the rows are one line, so the next
    // track's name comes up closer (with pictures it may be scrolled out of
    // sight altogether).
    let gap = |texts: &[(String, egui::Rect)]| {
        let folder = track_name(texts, "Folder 1").top();
        texts
            .iter()
            .find(|(text, rect)| {
                text.starts_with("Layer 1") && rect.top() > folder && rect.left() < 530.0
            })
            .map(|(_, rect)| rect.top() - folder)
    };
    let tall = gap(&paint.settle(3));
    paint.command("anim.thumbnails.none");
    let short = gap(&paint.settle(4)).expect("Layer 1's track in sight");
    assert!(
        tall.is_none_or(|tall| short < tall * 0.75),
        "rows shrink without thumbnails: {tall:?} then {short}"
    );
    assert!(short < 40.0, "one line a row: {short}");
}

#[test]
fn sue_paint_timeline_plays_its_range_reads_in_seconds_and_keeps_labels_and_keys() {
    // AB-13, A25-20, A25V-11, A25-21, TR-6, A25-16, TR-3, AB-1, AB-2.
    let mut paint = PaintDriver::new("paint-timeline-range");
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    paint.settle(4);
    let picture = open_picture(&paint);
    paint.command("anim.next");
    paint.command("anim.next");
    paint.command("anim.play_range.start");
    for _ in 0..3 {
        paint.command("anim.next");
    }
    paint.command("anim.play_range.end");
    let settings = sue_paint::anim::setup::Settings::of(&paint.runtime.engine.world.arena, picture);
    assert_eq!((settings.start, settings.end), (2, Some(5)));
    // Playback stays in the range: the bar reads the frame shown first.
    paint.command("anim.play");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..60 {
        let texts = paint.step(Vec::new());
        if let Some((readout, _)) = texts.iter().find(|(text, _)| text.contains(" to ")) {
            let frame: u32 = readout
                .split_whitespace()
                .last()
                .map(|_| readout.split_whitespace().next().unwrap_or("0"))
                .and_then(|first| first.parse().ok())
                .unwrap_or(0);
            if frame > 0 {
                seen.insert(frame);
            }
        }
    }
    paint.command("anim.play");
    paint.settle(2);
    assert!(
        !seen.is_empty() && seen.iter().all(|frame| (3..=6).contains(frame)),
        "played frames 3 to 6 only: {seen:?}"
    );
    assert!(seen.len() >= 3, "and played them: {seen:?}");
    // Seconds and frames on the bar: frame 3 reads "0+03".
    paint.command("anim.time_unit.seconds");
    paint.command("anim.first");
    paint.command("anim.next");
    paint.command("anim.next");
    let texts_seconds = paint.settle(3);
    assert!(
        texts_seconds
            .iter()
            .any(|(text, _)| text.starts_with("0+03")),
        "{texts_seconds:?}"
    );
    // A label, named in its dialog, over its frame.
    paint.command("anim.label");
    paint.settle(3);
    fill(&mut paint, "Label at frame 3", "Contact");
    press(&mut paint, egui::Key::Enter);
    let texts = paint.settle(3);
    assert!(texts.iter().any(|(text, _)| text == "Contact"), "{texts:?}");
    // A track label for an in-between.
    paint.command("anim.track_label.inbetween");
    let sequence = timeline_of(&paint);
    assert_eq!(
        sue_paint::anim::editing::track_labels(&sequence.tracks[0]),
        vec![(2, sue_paint::anim::editing::TrackLabel::InBetween)]
    );
    // No thumbnails: the cels' rows shrink to one line.
    paint.command("anim.thumbnails.none");
    paint.settle(2);
    // A layer keyed at frame 3, Hold; undone with one step.
    paint.command("layer.new");
    // The new layer, wherever it went (inside the folder picked or not).
    let layer = paint
        .runtime
        .engine
        .world
        .arena
        .iter()
        .find(|(_, entity)| entity.name() == "Layer 2")
        .map(|(_, entity)| entity.id())
        .expect("Layer 2 was made");
    let before = arena_bytes(&paint);
    paint.command("anim.key.layer");
    paint.command("anim.key.ease.hold");
    let arena = &paint.runtime.engine.world.arena;
    let time = sue_core::Time::from_frames(2, timeline_of(&paint).rate);
    assert_eq!(
        sue_paint::anim::motion::ease_at(arena, layer, time),
        Some(sue_paint::anim::motion::Ease::Hold)
    );
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    assert!(arena_bytes(&paint) == before, "keying undoes");
}

/// Hovers along the line `y` from `from` to `to` (in steps of 6 points)
/// and notes each tooltip that comes up with where it came up first: how
/// buttons drawn as icons alone are found by name, never by a fixed
/// place.
pub(super) fn tips_along(
    paint: &mut PaintDriver,
    y: f32,
    from: f32,
    to: f32,
) -> Vec<(String, Pos2)> {
    paint.step(vec![egui::Event::PointerMoved(Pos2::new(from, y - 300.0))]);
    let quiet: std::collections::HashSet<String> =
        paint.settle(3).into_iter().map(|(text, _)| text).collect();
    let mut found: Vec<(String, Pos2)> = Vec::new();
    let mut x = from;
    let mut first = true;
    while x < to {
        let at = Pos2::new(x, y);
        paint.step(vec![egui::Event::PointerMoved(at)]);
        let texts = paint.settle(if first { 45 } else { 8 });
        for (text, _) in texts {
            if !quiet.contains(&text) && !found.iter().any(|(known, _)| *known == text) {
                found.push((text, at));
                first = false;
            }
        }
        x += 6.0;
    }
    found
}

/// Where the tooltip holding `name` came up.
pub(super) fn tip(found: &[(String, Pos2)], name: &str) -> Pos2 {
    found
        .iter()
        .find(|(text, _)| text.contains(name))
        .map(|(_, at)| *at + vec2(3.0, 0.0))
        .unwrap_or_else(|| panic!("a button named {name:?}: {found:?}"))
}

/// A press and a release of the primary button at `at`.
pub(super) fn click_at(paint: &mut PaintDriver, at: Pos2) -> Vec<(String, egui::Rect)> {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![button(true)]);
    paint.step(vec![button(false)]);
    paint.settle(4)
}

/// Every file under `dir`.
pub(super) fn walk_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk_files(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// The Timeline palette's header tab, under the canvas.
fn timeline_header(texts: &[(String, egui::Rect)]) -> egui::Rect {
    texts
        .iter()
        .find(|(text, rect)| text == "Timeline" && rect.top() > 600.0)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("the Timeline palette under the canvas: {texts:?}"))
}

#[test]
fn sue_paint_timeline_bar_ruler_and_names_read_as_they_should() {
    // X-5, AB-25, AB-14, TR-17, ABV-5, TRV-2, ABV-3, TRV-6, TRV-5,
    // A25V-19, ABV-23.
    let mut paint = PaintDriver::new("paint-timeline-bar");
    let texts = paint.settle(2);
    let header = timeline_header(&texts);
    // The bar's buttons, found by their tooltips: each has its name.
    let bar_y = header.bottom() + 24.0;
    let found = tips_along(&mut paint, bar_y, header.left() - 60.0, 1000.0);
    // X-5: New Animation Folder works before any timeline exists.
    let folder = tip(&found, "Animation Folder");
    click_at(&mut paint, folder);
    let made = paint
        .runtime
        .engine
        .world
        .arena
        .iter()
        .filter(|(_, entity)| animation_folder(entity))
        .count();
    assert_eq!(made, 1, "the button made an animation folder: {found:?}");
    let picture = open_picture(&paint);
    assert!(sue_paint::anim::timeline(&paint.runtime.engine.world.arena, picture).is_some());
    // AB-25: New Animation Cel is never grayed on a folder's track; it
    // makes cel 1, and a second cel at frame 4.
    let found = tips_along(&mut paint, bar_y, header.left() - 60.0, 1000.0);
    let new_cel = tip(&found, "New Animation Cel");
    click_at(&mut paint, new_cel);
    for _ in 0..3 {
        paint.command("anim.next");
    }
    click_at(&mut paint, new_cel);
    let sequence = timeline_of(&paint);
    assert_eq!(
        sue_paint::anim::keys(&sequence.tracks[0], sequence.rate).len(),
        2,
        "two cels keyed"
    );
    // The minus button deletes the key on the frame shown, and says so.
    assert!(
        found
            .iter()
            .any(|(text, _)| text.contains("Delete Keyframe")),
        "{found:?}"
    );
    // ABV-5, TRV-2: the track's header names the folder and the cel
    // showing: "Folder 1 : 2" at frame 4.
    let texts = paint.settle(3);
    assert!(
        texts.iter().any(|(text, _)| text == "Folder 1 : 2"),
        "{texts:?}"
    );
    // AB-14, TR-17: Specify Cels opens the list of the folder's cels.
    let specify = tip(&found, "Specify cels");
    let before_list = paint.settle(2);
    let texts = click_at(&mut paint, specify);
    assert!(
        texts.iter().any(|(text, _)| text == "Blank from here"),
        "the cel list: {texts:?}"
    );
    // Picking cel 1 there (the "1" the list drew) shows it from frame 4.
    let one = texts
        .iter()
        .filter(|(text, rect)| text == "1" && !before_list.iter().any(|(_, was)| was == rect))
        .map(|(_, rect)| rect.center())
        .next()
        .unwrap_or_else(|| panic!("cel 1 in the list: {texts:?}"));
    click_at(&mut paint, one);
    let sequence = timeline_of(&paint);
    let cel_one = sue_paint::anim::keys(&sequence.tracks[0], sequence.rate)[0].1;
    assert_eq!(
        sue_paint::anim::cel_at(&sequence.tracks[0], sequence.rate, 3),
        cel_one,
        "cel 1 shows from frame 4"
    );
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.settle(2);

    // ABV-3, TRV-6: seconds over the frames, numbers past the end in a
    // fainter ink, and the frame shown in the playhead (frame 4).
    let texts = paint.settle(3);
    let ruler: Vec<&String> = texts
        .iter()
        .filter(|(_, rect)| rect.top() > header.bottom() && rect.left() > 530.0)
        .map(|(text, _)| text)
        .collect();
    for name in ["0s", "1s", "25", "4"] {
        assert!(ruler.iter().any(|text| *text == name), "{name}: {ruler:?}");
    }
    // Zoomed in, every frame is numbered.
    for _ in 0..4 {
        paint.command("anim.zoom_in");
    }
    paint.command("anim.first");
    let texts = paint.settle(4);
    let numbered = |texts: &[(String, egui::Rect)], name: &str| {
        texts
            .iter()
            .find(|(text, rect)| {
                text == name && rect.top() > header.bottom() + 30.0 && rect.left() > 530.0
            })
            .map(|(_, rect)| *rect)
    };
    for name in ["2", "3", "5"] {
        assert!(
            numbered(&texts, name).is_some(),
            "frame {name} numbered when zoomed in: {texts:?}"
        );
    }
    // TRV-5: the frame under the pointer, over the ruler.
    let three = numbered(&texts, "3").unwrap().center();
    paint.step(vec![egui::Event::PointerMoved(three)]);
    let texts = paint.settle(45);
    assert!(texts.iter().any(|(text, _)| text == "Frame 3"), "{texts:?}");
    // A25V-19: while it plays, the bar reads the frames a second.
    paint.command("anim.play");
    let mut fps = false;
    for _ in 0..90 {
        let texts = paint.step(Vec::new());
        fps |= texts
            .iter()
            .any(|(text, _)| text.ends_with(" fps") && text.contains(" to "));
    }
    paint.command("anim.play");
    assert!(fps, "a frame rate on the bar while playing");
    // ABV-23: a sound's track and clip carry its file's name.
    std::fs::create_dir_all(&paint.root).unwrap();
    let tone: Vec<f32> = (0..48_000)
        .map(|index| (index as f32 * 0.05).sin() * 0.5)
        .collect();
    let tone = sue_core::PCMFloat1D::new(48_000, 1, tone).unwrap();
    let path = paint.root.join("Tone.wav");
    std::fs::write(&path, sue_io::encode_wav(&tone)).unwrap();
    let applet = AppletId::new(sue_paint::ID).unwrap();
    paint.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(applet), "anim-audio", "Import Audio"),
            path,
        },
        &mut NoTextures,
        paint.now,
    );
    // The rows one line tall, scrolled down (Alt and the wheel) to the
    // sound's, the last.
    paint.command("anim.thumbnails.none");
    paint.settle(2);
    let over = Pos2::new(header.left() + 300.0, header.bottom() + 100.0);
    paint.step(vec![egui::Event::PointerMoved(over)]);
    for _ in 0..4 {
        paint.step(vec![
            egui::Event::ModifiersChanged(egui::Modifiers::ALT),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -60.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::ALT,
            },
        ]);
    }
    paint.step(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
    let texts = paint.settle(6);
    assert!(
        texts
            .iter()
            .filter(|(text, rect)| text.starts_with("Tone") && rect.top() > header.bottom())
            .count()
            >= 2,
        "the track and its clip: {texts:?}"
    );
}

#[test]
fn sue_paint_timeline_menus_insert_frames_and_timelapse_ask_first() {
    // AB-11, TR-8, ABV-6, ABV-7, TRV-1, FG-37, AB-4, TR-18, ABV-19,
    // ABV-14, A25V-12.
    let mut paint = PaintDriver::new("paint-timeline-menus");
    // New Timeline (every layer gets a track), then a folder.
    paint.command("anim.timeline.new");
    paint.settle(2);
    press(&mut paint, egui::Key::Enter);
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    let texts = paint.settle(4);
    let header = timeline_header(&texts);
    // The palette's menu, at the left of its header: its own commands.
    let found = tips_along(
        &mut paint,
        header.center().y,
        header.left() - 70.0,
        header.left(),
    );
    let menu = tip(&found, "Timeline");
    let texts = click_at(&mut paint, menu);
    // ABV-6: the whole list, in Clip Studio Paint's order, top to bottom.
    let mut above = f32::MIN;
    for name in [
        "New Animation Layer",
        "New Animation Cel",
        "Duplicate Animation Cel",
        "Edit Track",
        "Play/Stop",
        "Playback Settings",
        "Move Frame",
        "Label",
        "Timeline",
        "Show Animation Cels",
        "Light Table",
        "Thumbnail Size",
        "Time Unit",
        "Audio",
        "Hide Timeline Palette",
    ] {
        let at = texts
            .iter()
            .filter(|(text, rect)| text == name && rect.top() > above)
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("{name} in the palette's menu, below the last: {texts:?}"));
        above = at.top();
    }
    // Each submenu opens on the pointer and holds its commands.
    for (submenu, names) in [
        (
            "Timeline",
            &[
                "New Timeline...",
                "Change Settings...",
                "Go to Previous Timeline",
            ][..],
        ),
        ("Thumbnail Size", &["Thumbnails: None"][..]),
        ("Time Unit", &["Show Time in Seconds and Frames"][..]),
        ("Label", &["Timeline Label..."][..]),
        (
            "Playback Settings",
            &["Playback Starts Here", "Audio Scrubbing", "Loop"][..],
        ),
    ] {
        let row = paint
            .texts
            .iter()
            .filter(|(text, rect)| text == submenu && rect.top() < header.top())
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("{submenu}: {:?}", paint.texts));
        paint.step(vec![egui::Event::PointerMoved(row.center())]);
        let texts = paint.settle(30);
        for name in names {
            assert!(
                texts.iter().any(|(text, _)| text == name),
                "{name} under {submenu}: {texts:?}"
            );
        }
    }
    // Picking one runs it: the cels' pictures go.
    let row = paint
        .texts
        .iter()
        .find(|(text, rect)| text == "Thumbnail Size" && rect.top() < header.top())
        .map(|(_, rect)| *rect)
        .expect("Thumbnail Size");
    paint.step(vec![egui::Event::PointerMoved(row.center())]);
    paint.settle(30);
    paint.click_text("Thumbnails: None");
    paint.settle(2);
    let texts = click_at(&mut paint, menu);
    let row = texts
        .iter()
        .find(|(text, rect)| text == "Thumbnail Size" && rect.top() < header.top())
        .map(|(_, rect)| *rect)
        .expect("Thumbnail Size again");
    paint.step(vec![egui::Event::PointerMoved(row.center())]);
    paint.settle(30);
    paint.click_text("Thumbnails: Medium");
    paint.settle(2);
    press(&mut paint, egui::Key::Escape);
    // ABV-7: Change Settings is its own dialog, apart from the frame rate.
    paint.command("anim.timeline.settings");
    let texts = paint.settle(3);
    for name in [
        "Timeline name",
        "Division line every",
        "Scene number",
        "Shot number",
    ] {
        assert!(
            texts.iter().any(|(text, _)| text == name),
            "{name}: {texts:?}"
        );
    }
    press(&mut paint, egui::Key::Escape);
    paint.command("anim.timeline.edit");
    let texts = paint.settle(3);
    assert!(
        texts.iter().any(|(text, _)| text == "Frame rate"),
        "{texts:?}"
    );
    assert!(!texts.iter().any(|(text, _)| text == "Division line every"));
    press(&mut paint, egui::Key::Escape);

    // TRV-1: Insert Frame asks how many; 3 frames after frame 1, split.
    let picture = open_picture(&paint);
    let length = sue_paint::anim::length(&paint.runtime.engine.world.arena, picture);
    let before = arena_bytes(&paint);
    paint.command("anim.frame.insert");
    let texts = paint.settle(3);
    assert!(
        texts.iter().any(|(text, _)| text == "Number of frames"),
        "{texts:?}"
    );
    fill(&mut paint, "Number of frames", "3");
    paint.click_text("Split clip");
    paint.click_text("OK");
    let arena = &paint.runtime.engine.world.arena;
    assert_eq!(sue_paint::anim::length(arena, picture), length + 3);
    let sequence = timeline_of(&paint);
    let track = &sequence.tracks[sue_paint::anim::folders(&sequence)[0]];
    let cel = sue_paint::anim::cel_at(track, sequence.rate, 0);
    assert!(cel.is_some());
    assert_eq!(
        sue_paint::anim::cel_at(track, sequence.rate, 1),
        None,
        "split: the new frames are blank"
    );
    assert_eq!(
        sue_paint::anim::cel_at(track, sequence.rate, 4),
        cel,
        "then the cel again"
    );
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.settle(2);
    assert!(arena_bytes(&paint) == before, "Insert Frame undoes");

    // A25V-12, ABV-14: the right click on a frame, and on a layer's row
    // its keyframe commands (the rows one line tall, so all show).
    paint.command("anim.thumbnails.none");
    let texts = paint.settle(4);
    let layer_row = texts
        .iter()
        .find(|(text, rect)| {
            text.starts_with("Layer 1") && rect.top() > header.bottom() && rect.left() < 530.0
        })
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("Layer 1's track: {texts:?}"));
    let one = texts
        .iter()
        .find(|(text, rect)| text == "1" && rect.top() > header.bottom() && rect.left() > 530.0)
        .map(|(_, rect)| *rect)
        .expect("frame 1 on the ruler");
    let at = Pos2::new(one.center().x, layer_row.center().y);
    let right = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![right(true)]);
    paint.step(vec![right(false)]);
    let texts = paint.settle(3);
    for name in [
        "Add Keyframe to Layer",
        "Keyframe Interpolation",
        "Cut Frames",
        "Copy Frames",
        "Paste Frames",
        "Delete Frames",
        "Split Clip",
        "Merge Clips",
        "Set as First Displayed Frame",
        "Set as Last Displayed Frame",
    ] {
        assert!(
            texts.iter().any(|(text, _)| text == name),
            "{name}: {texts:?}"
        );
    }
    press(&mut paint, egui::Key::Escape);

    // AB-4, TR-18, ABV-19: the menu reads "2D Camera Folder"; the folder
    // is "Camera 1", empty, and its track is the top row.
    assert_eq!(
        sue_paint::registry().label("anim.layer.camera").as_deref(),
        Some("2D Camera Folder")
    );
    assert!(
        sue_paint::menus()
            .iter()
            .flat_map(|menu| &menu.items)
            .flat_map(sue_wm::MenuItem::commands)
            .any(|command| command == "anim.layer.camera"),
        "in the Animation menu"
    );
    paint.command("anim.layer.camera");
    paint.settle(2);
    paint.click_text("OK");
    let texts = paint.settle(4);
    let row = |name: &str| {
        texts
            .iter()
            .filter(|(text, rect)| {
                text.starts_with(name) && rect.top() > header.bottom() + 20.0 && rect.left() < 530.0
            })
            .map(|(_, rect)| rect.top())
            .next()
            .unwrap_or_else(|| panic!("{name}'s track: {texts:?}"))
    };
    assert!(
        row("Camera 1") < row("Folder 1"),
        "the camera's track first"
    );
    let arena = &paint.runtime.engine.world.arena;
    let camera = arena
        .iter()
        .find(|(_, entity)| entity.name() == "Camera 1")
        .map(|(_, entity)| entity.id())
        .expect("Camera 1");
    assert!(arena.relations().children(camera).is_empty(), "made empty");

    // FG-37: stopping the timelapse asks first; Delete takes the frames.
    paint.command("file.timelapse.record");
    paint.settle(2);
    paint.command("layer.new");
    line_on_canvas(&mut paint, 0.0);
    paint.settle(20);
    line_on_canvas(&mut paint, 30.0);
    paint.settle(20);
    let root = paint.root.clone();
    let kept = || {
        walk_files(&root)
            .into_iter()
            .filter(|path| {
                path.to_string_lossy().contains("timelapse")
                    && path.extension().is_some_and(|ext| ext == "jpg")
            })
            .count()
    };
    assert!(kept() > 0, "frames recorded");
    paint.command("file.timelapse.record");
    let texts = paint.settle(3);
    assert!(texts.iter().any(|(text, _)| text == "Keep"), "{texts:?}");
    let recording = |paint: &PaintDriver| {
        paint
            .runtime
            .engine
            .world
            .arena
            .get_by_id(picture)
            .ok()
            .and_then(|entity| entity.property("timelapse.record"))
            .and_then(sue_core::Value::as_bool)
            .unwrap_or(false)
    };
    assert!(recording(&paint), "still recording while it asks");
    paint.click_text("Delete");
    assert!(!recording(&paint), "stopped");
    assert_eq!(kept(), 0, "the recording was deleted");
}

/// The bar's readout: the frame shown, as it reads first.
fn frame_read(texts: &[(String, egui::Rect)]) -> String {
    texts
        .iter()
        .find(|(text, _)| text.contains(" to ") && text.contains("   "))
        .map(|(text, _)| text.split_whitespace().next().unwrap_or("").to_owned())
        .unwrap_or_else(|| panic!("the bar's readout: {texts:?}"))
}

/// Where the timeline's names column drew a name starting with `name`.
fn track_name(
    texts: &[(String, egui::Rect)],
    header: egui::Rect,
    name: &str,
) -> Option<egui::Rect> {
    texts
        .iter()
        .filter(|(text, rect)| {
            text.starts_with(name) && rect.top() > header.bottom() + 20.0 && rect.left() < 530.0
        })
        .map(|(_, rect)| *rect)
        .next()
}

#[test]
fn sue_paint_narrow_timeline_bar_keeps_every_button_under_more() {
    // AB-25: nothing is dropped from a narrow bar; Specify Cels is a
    // submenu there. TRV-1: Insert Frame previews on the timeline.
    // ABV-19: the key buttons are named.
    let mut paint = PaintDriver::new("paint-timeline-more");
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    // The Animation Cels column narrows the canvas and the timeline.
    paint.command("window.cels");
    let texts = paint.settle(6);
    let header = timeline_header(&texts);
    let bar_y = header.bottom() + 24.0;
    let found = tips_along(
        &mut paint,
        bar_y,
        header.left() - 60.0,
        header.left() + 600.0,
    );
    let more = tip(&found, "More buttons");
    let texts = click_at(&mut paint, more);
    // Each button is on the bar or under More: none is dropped.
    let specify_name = "Specify cels: pick a cel of this folder";
    for name in [
        "Insert Frame",
        "Delete Frame",
        "Add Keyframe to Layer",
        "Enable Keyframes on This Layer",
        "Enable Onion Skin",
        specify_name,
    ] {
        assert!(
            texts.iter().any(|(text, _)| text == name)
                || found.iter().any(|(text, _)| text.starts_with(name)),
            "{name} on the bar or under More: {texts:?} {found:?}"
        );
    }
    // The bar ends in More: what follows the room is under it.
    assert!(
        texts.iter().any(|(text, _)| text == "Enable Onion Skin"),
        "Enable Onion Skin under More: {texts:?}"
    );
    // Specify Cels opens the folder's cels (a submenu under More, a
    // button's list on the bar); Blank from here blanks the frame shown,
    // as one step.
    let texts = if texts.iter().any(|(text, _)| text == specify_name) {
        let specify = paint.rect_of(specify_name).expect("Specify Cels");
        paint.step(vec![egui::Event::PointerMoved(specify.center())]);
        paint.settle(30)
    } else {
        paint.step(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        paint.settle(4);
        click_at(&mut paint, tip(&found, specify_name))
    };
    assert!(
        texts.iter().any(|(text, _)| text == "Blank from here"),
        "the folder's cels and a blank: {texts:?}"
    );
    let depth = paint.runtime.engine.history.depth();
    paint.click_text("Blank from here");
    let sequence = timeline_of(&paint);
    let track = &sequence.tracks[sue_paint::anim::folders(&sequence)[0]];
    assert_eq!(
        sue_paint::anim::cel_at(track, sequence.rate, 0),
        None,
        "frame 1 is blank"
    );
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    paint.command("edit.undo");
    paint.settle(2);

    // Insert Frame from More: the dialog, with Preview on; with Split
    // clip ticked the timeline already shows the blank key after frame 1
    // (an "x" on the folder's row) before OK.
    let texts = click_at(&mut paint, more);
    let insert = texts
        .iter()
        .find(|(text, _)| text == "Insert Frame")
        .map(|(_, rect)| rect.center())
        .expect("Insert Frame under More");
    click_at(&mut paint, insert);
    let texts = paint.settle(3);
    assert!(
        texts
            .iter()
            .any(|(text, _)| text == "Preview on the timeline"),
        "{texts:?}"
    );
    let blank_keys = |texts: &[(String, egui::Rect)]| {
        texts
            .iter()
            .filter(|(text, rect)| text == "x" && rect.top() > header.bottom())
            .count()
    };
    assert_eq!(blank_keys(&texts), 0, "no blank key yet");
    let before = arena_bytes(&paint);
    paint.click_text("Split clip");
    let texts = paint.settle(3);
    assert_eq!(blank_keys(&texts), 1, "previewed: {texts:?}");
    assert!(arena_bytes(&paint) == before, "a preview changes nothing");
    // Without Preview the timeline shows what is.
    paint.click_text("Preview on the timeline");
    let texts = paint.settle(3);
    assert_eq!(blank_keys(&texts), 0, "no preview");
    paint.click_text("Cancel");
    let texts = paint.settle(3);
    assert_eq!(blank_keys(&texts), 0, "cancelled: nothing changed");
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn sue_paint_timeline_nests_folders_and_shows_folder_keys_over_the_cels() {
    // ABV-24: a folder holding an animation folder is its parent row.
    // ABV-19: a folder's keys in a band over its cels, each named on
    // hover.
    let mut paint = PaintDriver::new("paint-timeline-nest");
    // An animation folder, wrapped in a folder of its own, then a new
    // timeline that gives each its row.
    paint.command("anim.layer.folder");
    paint.settle(2);
    let arena = &paint.runtime.engine.world.arena;
    let animation = arena
        .iter()
        .find(|(_, entity)| animation_folder(entity))
        .map(|(_, entity)| entity.id())
        .expect("the animation folder");
    paint.command("layer.folder_insert");
    paint.settle(2);
    let arena = &paint.runtime.engine.world.arena;
    let parent = sue_paint::doc::folder_of(arena, animation).expect("wrapped in a folder");
    let parent_name = arena.get_by_id(parent).unwrap().name().to_owned();
    paint.new_timeline();
    paint.command("anim.thumbnails.none");
    let texts = paint.settle(4);
    let header = timeline_header(&texts);
    let parent_row = track_name(&texts, header, &parent_name)
        .unwrap_or_else(|| panic!("{parent_name}: {texts:?}"));
    let child_row =
        track_name(&texts, header, "Folder 1").unwrap_or_else(|| panic!("Folder 1: {texts:?}"));
    assert!(
        child_row.top() > parent_row.top() && child_row.left() > parent_row.left() + 8.0,
        "indented under its parent: {parent_row:?} {child_row:?}"
    );
    // The parent's fold arrow folds its rows, as the Layer palette's.
    let found = tips_along(
        &mut paint,
        parent_row.center().y,
        header.left() - 60.0,
        parent_row.left(),
    );
    let fold = tip(&found, "Fold or Unfold the Folder");
    let depth = paint.runtime.engine.history.depth();
    let texts = click_at(&mut paint, fold);
    assert!(
        track_name(&texts, header, "Folder 1").is_none(),
        "folded: {texts:?}"
    );
    assert!(!sue_paint::doc::is_open(
        &paint.runtime.engine.world.arena,
        parent
    ));
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    paint.command("edit.undo");
    let texts = paint.settle(3);
    let child_row = track_name(&texts, header, "Folder 1").expect("open again");

    // The animation folder picked by its row (its frames are blank):
    // keyframes on, a key on frame 1, then a cel. The cel's name moves
    // under the band of keys, and the key is named on hover.
    click_at(&mut paint, child_row.center());
    paint.command("anim.keyframes");
    paint.command("anim.key.layer");
    paint.command("anim.cel.new");
    let texts = paint.settle(6);
    let title = track_name(&texts, header, "Folder 1").expect("the folder's row");
    let cel = texts
        .iter()
        .filter(|(text, rect)| {
            text == "1"
                && rect.left() > 530.0
                && rect.top() >= title.top()
                && rect.top() < title.top() + 60.0
        })
        .map(|(_, rect)| *rect)
        .next()
        .unwrap_or_else(|| panic!("cel 1 on its row: {texts:?}"));
    assert!(
        cel.center().y > title.center().y + 8.0,
        "the cel under the band of keys: {title:?} {cel:?}"
    );
    let found = tips_along(
        &mut paint,
        title.center().y,
        cel.left() - 6.0,
        cel.left() + 40.0,
    );
    assert!(
        found
            .iter()
            .any(|(text, _)| text.starts_with("Keyframe at frame 1:")),
        "the key named on hover: {found:?}"
    );
}

#[test]
fn sue_paint_timeline_frames_take_the_keyboard_and_scrub_their_sound() {
    // Focus rings on the frame cells: a click gives the row's frames the
    // keyboard; the arrows, Home and End move the frame shown.
    // ABV-9, A25V-16: Audio Scrubbing plays each frame reached by hand.
    let mut paint = PaintDriver::new("paint-timeline-keys");
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    let texts = paint.settle(4);
    let header = timeline_header(&texts);
    let one = texts
        .iter()
        .find(|(text, rect)| text == "1" && rect.top() > header.bottom() && rect.left() > 530.0)
        .map(|(_, rect)| *rect)
        .expect("frame 1 on the ruler");
    let folder = track_name(&texts, header, "Folder 1").expect("the folder's row");
    click_at(&mut paint, Pos2::new(one.center().x, folder.center().y));
    assert!(
        paint.ctx.memory(|memory| memory.focused()).is_some(),
        "the frames hold the keyboard"
    );
    assert_eq!(frame_read(&paint.settle(2)), "1");
    press(&mut paint, egui::Key::ArrowRight);
    press(&mut paint, egui::Key::ArrowRight);
    assert_eq!(frame_read(&paint.settle(2)), "3", "two frames on");
    press(&mut paint, egui::Key::ArrowLeft);
    assert_eq!(frame_read(&paint.settle(2)), "2");
    press(&mut paint, egui::Key::End);
    assert_eq!(frame_read(&paint.settle(2)), "24", "the last");
    press(&mut paint, egui::Key::Home);
    assert_eq!(frame_read(&paint.settle(2)), "1", "the first");

    // A sound, then Audio Scrubbing: each frame stepped to plays its own
    // sound, one frame long (a twelfth of a second at the least).
    std::fs::create_dir_all(&paint.root).unwrap();
    let tone = sue_core::PCMFloat1D::new(48_000, 1, vec![0.2; 96_000]).unwrap();
    let path = paint.root.join("Tone.wav");
    std::fs::write(&path, sue_io::encode_wav(&tone)).unwrap();
    paint.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(
                Some(AppletId::new(sue_paint::ID).unwrap()),
                "anim-audio",
                "Import Audio",
            ),
            path,
        },
        &mut NoTextures,
        paint.now,
    );
    paint.settle(2);
    let loaded = |paint: &PaintDriver| {
        paint
            .runtime
            .transport
            .clip()
            .filter(|clip| clip.owner == "sue-paint")
            .map(|clip| (clip.start, clip.end))
    };
    paint.command("anim.next");
    paint.settle(2);
    assert_eq!(loaded(&paint), None, "no scrubbing until it is on");
    paint.command("anim.audio.scrub");
    paint.command("anim.next");
    paint.settle(2);
    // Frame 3 at 24 a second: 2 / 24 s into the 48 kHz mix.
    assert_eq!(loaded(&paint), Some((4_000, 8_000)), "frame 3's sound");
    assert!(paint.runtime.transport.is_playing_for("sue-paint"));
    paint.command("anim.next");
    paint.settle(2);
    assert_eq!(loaded(&paint), Some((6_000, 10_000)), "frame 4's sound");
    // Dragged along the ruler, the frame reached plays its sound.
    let texts = paint.settle(2);
    let seven = texts
        .iter()
        .find(|(text, rect)| text == "7" && (rect.center().y - one.center().y).abs() < 2.0)
        .map(|(_, rect)| *rect)
        .expect("frame 7 on the ruler");
    paint.drag(one.center(), seven.center(), egui::PointerButton::Primary);
    let reached: usize = frame_read(&paint.settle(2)).parse().expect("a frame");
    assert!(reached > 4, "the drag moved the frame: {reached}");
    let start = (reached - 1) * 2_000;
    assert_eq!(
        loaded(&paint),
        Some((start, start + 4_000)),
        "frame {reached}'s sound"
    );
    // Off again: stepping plays nothing new.
    paint.command("anim.audio.scrub");
    paint.command("anim.next");
    paint.settle(2);
    assert_eq!(loaded(&paint), Some((start, start + 4_000)), "nothing new");
}

#[test]
fn sue_paint_steps_between_timelines_from_the_menu() {
    // ABV-4, ABV-6: Go to Previous and Next Timeline, grayed past the
    // ends, each one undo step.
    let mut paint = PaintDriver::new("paint-timeline-steps");
    paint.new_timeline();
    paint.new_timeline();
    let picture = open_picture(&paint);
    let shown = |paint: &PaintDriver| {
        sue_paint::anim::setup::timelines(&paint.runtime.engine.world.arena, picture)
            .iter()
            .position(|entry| entry.aside.is_none())
    };
    assert_eq!(shown(&paint), Some(1), "the second shows");
    let depth = paint.runtime.engine.history.depth();
    paint.command("anim.timeline.next");
    paint.settle(2);
    assert_eq!(shown(&paint), Some(1), "none after the last");
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    paint.command("anim.timeline.prev");
    paint.settle(2);
    assert_eq!(shown(&paint), Some(0), "the first");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    paint.command("edit.undo");
    paint.settle(2);
    assert_eq!(shown(&paint), Some(1), "undone");
    paint.command("edit.redo");
    paint.settle(2);
    assert_eq!(shown(&paint), Some(0), "redone");
    paint.command("anim.timeline.next");
    paint.settle(2);
    assert_eq!(shown(&paint), Some(1), "back to the second");
}

#[test]
fn camera_orbit_on_a_keyed_3d_layer_undo_restores_the_view() {
    let mut paint = PaintDriver::new("camera-orbit-keys");
    let picture = open_picture(&paint);
    paint.command("anim.timeline.new");
    paint.settle(3);
    press(&mut paint, egui::Key::Enter);
    let layer = super::paint_3d::new_3d(&mut paint, "layer.new.3d");
    let frame = |paint: &PaintDriver, index| {
        let arena = &paint.runtime.engine.world.arena;
        let view = sue_paint::anim::frame_view(arena, picture, index, None, Some(true)).unwrap();
        sue_paint::composite::flatten_view(arena, picture, Default::default(), Some(&view)).unwrap()
    };
    paint.command("anim.key.layer");
    paint.settle(2);
    paint.command("anim.next");
    paint.settle(3);
    paint.command("anim.key.layer");
    paint.settle(4);
    let arena = &paint.runtime.engine.world.arena;
    assert_eq!(sue_paint::anim::motion::key_times(arena, layer).len(), 2);
    let first = frame(&paint, 0);
    let last = frame(&paint, 1);
    super::paint_3d::drag_control(&mut paint, "Orbit", vec2(50.0, 0.0));
    paint.settle(6);
    let turned = frame(&paint, 1);
    assert!(turned.bytes() != last.bytes(), "orbit changes the view");
    let earlier = frame(&paint, 0);
    assert!(
        earlier.bytes() == first.bytes(),
        "orbiting the second key must preserve frame one"
    );
    assert!(earlier.bytes() != turned.bytes());
    paint.command("anim.first");
    paint.settle(4);
    assert!(frame(&paint, 0).bytes() == first.bytes());
    paint.command("anim.next");
    paint.settle(4);
    assert!(frame(&paint, 1).bytes() == turned.bytes());
    paint.command("edit.undo");
    paint.settle(4);
    assert!(frame(&paint, 0).bytes() == first.bytes());
    assert!(frame(&paint, 1).bytes() == last.bytes());
    paint.command("edit.redo");
    paint.settle(4);
    assert!(frame(&paint, 0).bytes() == first.bytes());
    assert!(frame(&paint, 1).bytes() == turned.bytes());
    let mut saved = sue_core::SueFile::new();
    saved.set_arena(&paint.runtime.engine.world.arena);
    let loaded = sue_core::SueFile::from_bytes(&saved.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    for (index, expected) in [(0, first), (1, turned)] {
        let view = sue_paint::anim::frame_view(&loaded, picture, index, None, Some(true)).unwrap();
        let tile =
            sue_paint::composite::flatten_view(&loaded, picture, Default::default(), Some(&view))
                .unwrap();
        assert!(tile.bytes() == expected.bytes(), "key {index} after reopen");
    }
}
