//! The shell: Sue's menu, files in and out, keys, Settings, languages.

use super::*;

#[test]
fn saved_files_say_where_they_went_in_a_notice_that_shows_the_file() {
    let (mut runtime, root) = runtime("saved");
    runtime
        .engine
        .world
        .rice
        .set(
            "display.show_notifications",
            sue_rice::RiceValue::Bool(true),
        )
        .unwrap();
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("out.jxl");
    std::fs::write(&path, b"jxl").unwrap();
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 0, "nothing to say yet");
    runtime.request(
        ShellRequest::Saved {
            path: path.clone(),
            note: "JPEG XL".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    let (text, error) = runtime.shell.message().unwrap();
    assert!(!error);
    assert!(text.contains("out.jxl") && text.contains(&root.display().to_string()));
    assert!(
        !text.contains("Click"),
        "the notice's button says it: {text}"
    );
    assert_eq!(runtime.shell.message_path(), Some(path.as_path()));

    // It shows on the toast stack, over the page and so above the status
    // bar, with a button that shows the file; news said after it leaves
    // that button alone.
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 1);
    runtime.shell.notify("Nothing to undo", false);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 2);
    let rects = runtime
        .shell
        .saved_notice_rects()
        .expect("the notice shows");
    let page = runtime.shell.page_rect();
    assert!(page.contains_rect(rects.toast), "{rects:?} in {page:?}");
    let button = rects.action.expect("Show in Folder");
    // Headless, showing the file names it instead of opening Explorer.
    frames(&mut runtime, &ctx, size, start, click_at(button.center()));
    let shown = runtime.shell.message().unwrap().0;
    assert!(
        shown.starts_with("File: ") && shown.contains("out.jxl"),
        "{shown}"
    );
    assert_eq!(runtime.shell.message_path(), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn notices_stack_as_toasts_and_twins_do_not_pile_up() {
    let (mut runtime, root) = runtime("notices");
    runtime
        .engine
        .world
        .rice
        .set(
            "display.show_notifications",
            sue_rice::RiceValue::Bool(true),
        )
        .unwrap();
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.shell.notify("One", false);
    runtime.shell.notify("Two", true);
    runtime.shell.notify("Two", true);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 2, "the same words twice are one");
    assert_eq!(runtime.shell.message(), Some(("Two", true)));
    // A phone holds only the newest.
    runtime
        .engine
        .world
        .rice
        .set(
            sue_wm::INTERFACE_KEY,
            sue_rice::RiceValue::Text("phone".to_owned()),
        )
        .unwrap();
    let phone = vec2(393.0, 851.0);
    frames(&mut runtime, &ctx, phone, start, |_| Vec::new());
    runtime.shell.notify("Three", false);
    frames(&mut runtime, &ctx, phone, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 1, "a phone holds the newest");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn quitting_asks_about_unsaved_work_in_the_dialog_host() {
    let (mut runtime, root) = runtime("quit");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    // A new picture in Sue Paint, with a stroke on it: work not saved.
    runtime.request(
        ShellRequest::Create {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    let middle = paint_middle(&runtime);
    let drag = move |frame: usize| match frame {
        0 => vec![egui::Event::PointerMoved(middle)],
        1 => vec![egui::Event::PointerButton {
            pos: middle,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
        2..=6 => vec![egui::Event::PointerMoved(
            middle + vec2(frame as f32 * 12.0, frame as f32 * 6.0),
        )],
        7 => vec![egui::Event::PointerButton {
            pos: middle + vec2(72.0, 36.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        _ => Vec::new(),
    };
    frames(&mut runtime, &ctx, size, start, drag);
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let unsaved = |runtime: &Runtime| {
        runtime
            .applets
            .get(&paint)
            .map(|applet| applet.unsaved(&runtime.engine.world.arena))
            .unwrap_or_default()
    };
    assert_eq!(unsaved(&runtime).len(), 1, "the stroke left work to save");

    // Quitting asks first (headless runs quit at once, so the question
    // is started as a window's close button starts it).
    let ask = |runtime: &mut Runtime| {
        runtime.shell.begin_quit();
        frames(runtime, &ctx, size, start, |_| Vec::new());
        assert!(runtime.shell.quitting(), "Sue asks");
    };
    // Escape is Cancel: Sue stays open.
    ask(&mut runtime);
    frames(&mut runtime, &ctx, size, start, |frame| {
        if frame == 1 {
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)]
        } else {
            Vec::new()
        }
    });
    assert!(!runtime.shell.quitting(), "Cancel keeps Sue open");
    assert!(!runtime.wants_exit());
    assert_eq!(unsaved(&runtime).len(), 1);

    // A second picture with a stroke: two pieces of work not saved, and
    // one question about both.
    runtime.request(
        ShellRequest::Create {
            applet: paint.clone(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    frames(&mut runtime, &ctx, size, start, drag);
    assert_eq!(unsaved(&runtime).len(), 2, "two pictures to save");

    // Do Not Save, one Tab from Save All (which holds focus first), lets
    // both go at once, and Sue quits.
    ask(&mut runtime);
    frames(&mut runtime, &ctx, size, start, |frame| match frame {
        1 => vec![key(egui::Key::Tab, egui::Modifiers::NONE)],
        3 => vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        _ => Vec::new(),
    });
    assert!(!runtime.shell.quitting());
    assert!(runtime.wants_exit(), "nothing more to ask about");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn files_open_through_the_system_dialog_in_the_studio_or_tool_that_takes_them() {
    let (mut runtime, root) = runtime("pick");
    std::fs::create_dir_all(&root).unwrap();
    let picture = root.join("photo.png");
    let pixels = [255_u8, 0, 0, 255].repeat(16);
    std::fs::write(&picture, sue_io::encode_png_rgba(4, 4, &pixels).unwrap()).unwrap();
    let ctx = egui::Context::default();
    let start = Instant::now();
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), start, |_| {
        Vec::new()
    });
    let pictures = |runtime: &Runtime| {
        runtime
            .engine
            .world
            .arena
            .iter()
            .filter(|(_, entity)| sue_model::picture::is_picture(entity))
            .count()
    };

    // Sue Paint asks; the system's dialog answers (headless, the
    // script does).
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let pick = FilePick::open(Some(paint.clone()), "open", "Open Picture").extensions(&["png"]);
    runtime.request(ShellRequest::PickFile(pick.clone()), &mut NoTextures, start);
    assert_eq!(runtime.pending_pick(), Some(&pick), "the dialog was asked");
    assert_eq!(runtime.shell.window(), None, "no window of Sue's own");
    let before = pictures(&runtime);
    assert!(runtime.answer_pick(&picture, &mut NoTextures, start));
    assert_eq!(pictures(&runtime), before + 1, "Sue Paint opened it");
    assert_eq!(runtime.shell.page(), Some(&paint));
    assert!(!runtime.answer_pick(&picture, &mut NoTextures, start));

    // Open File (Ctrl+O on Sue START) puts a picture in Sue Paint, as a new
    // canvas that says which file it came from.
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), start, |frame| {
        if frame == 1 {
            vec![key(egui::Key::O, egui::Modifiers::COMMAND)]
        } else {
            Vec::new()
        }
    });
    assert_eq!(runtime.shell.page(), None, "on Sue START");
    let asked = runtime.pending_pick().cloned().expect("Ctrl+O asked");
    assert_eq!((asked.requester, asked.title.as_str()), (None, "Open File"));
    let before = pictures(&runtime);
    assert!(runtime.answer_pick(&picture, &mut NoTextures, start));
    assert_eq!(runtime.shell.page(), Some(&paint));
    assert_eq!(pictures(&runtime), before + 1, "a new canvas");
    let shown = runtime
        .applets
        .get(&paint)
        .and_then(|applet| applet.focus());
    assert_eq!(
        shown
            .and_then(|id| runtime.engine.world.arena.get_by_id(id).ok())
            .and_then(|entity| entity.meta(sue_io::meta::SOURCE)),
        Some(picture.display().to_string().as_str()),
        "Sue Paint shows the file"
    );
    // Text has no workspace while Sue Writer waits to be folded into
    // Sue: nothing takes it over, and the workspace stays.
    let notes = root.join("notes.md");
    std::fs::write(&notes, "# Hello\n\nSome *words*.\n").unwrap();
    runtime.open_path(&notes, &mut NoTextures, start);
    assert_eq!(runtime.shell.page(), Some(&paint));

    // Nothing opens an unknown file, and it does not stay behind.
    let data = root.join("data.bin");
    std::fs::write(&data, [0_u8, 1, 2, 3, 255, 254, 0, 7].repeat(64)).unwrap();
    let entities = runtime.engine.world.arena.len();
    runtime.open_path(&data, &mut NoTextures, start);
    assert_eq!(runtime.engine.world.arena.len(), entities);
    let (message, error) = runtime.shell.message().unwrap();
    assert!(error && message.contains("data.bin"), "{message}");

    // A folder is asked for as a folder (Sue Paint's batch import).
    runtime.request(
        ShellRequest::AppletCommand {
            applet: paint.clone(),
            command: "file.import.batch".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    assert!(runtime.pending_pick().is_some_and(|pick| pick.folders));
    assert_eq!(runtime.shell.page(), Some(&paint));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn studios_keep_the_keys_they_reserve() {
    let (mut runtime, root) = runtime("reserved-keys");
    let ctx = egui::Context::default();
    let start = Instant::now();
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), start, |_| {
        Vec::new()
    });
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), start, |_| {
        Vec::new()
    });
    // On Sue START, Tab opens the command palette.
    frame_with(
        &mut runtime,
        &ctx,
        start,
        vec![key(egui::Key::Tab, egui::Modifiers::NONE)],
    );
    assert!(runtime.shell.palette_open());
    runtime.shell.dismiss_overlays();
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), start, |_| {
        Vec::new()
    });
    // The Sue menu shows Ctrl+Enter beside Command Palette, the key that
    // works everywhere.
    let palette_key = |runtime: &mut Runtime| {
        runtime.request(ShellRequest::SueMenu, &mut NoTextures, start);
        let key = runtime.shell.sue_menu_key(&["Command Palette"]);
        runtime.shell.dismiss_overlays();
        key.expect("Command Palette is in the Sue menu")
    };
    assert_eq!(palette_key(&mut runtime), "Ctrl+Enter");
    // In Sue Paint, Tab hides the palettes, as in Clip Studio Paint.
    runtime.request(
        ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), start, |_| {
        Vec::new()
    });
    assert!(!runtime.shell.hub_open());
    frame_with(
        &mut runtime,
        &ctx,
        start,
        vec![key(egui::Key::Tab, egui::Modifiers::NONE)],
    );
    assert!(!runtime.shell.palette_open(), "Tab stayed with Sue Paint");
    // Ctrl+Enter opens the palette there too, and the menu still shows it
    // (not Tab, nor / for the Zoom tool, which Sue Paint keeps).
    frame_with(
        &mut runtime,
        &ctx,
        start,
        vec![key(egui::Key::Enter, egui::Modifiers::COMMAND)],
    );
    assert!(runtime.shell.palette_open(), "Ctrl+Enter opens the palette");
    runtime.shell.dismiss_overlays();
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), start, |_| {
        Vec::new()
    });
    assert_eq!(palette_key(&mut runtime), "Ctrl+Enter");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_sue_menu_follows_the_context() {
    let (mut runtime, root) = runtime("sue-menu");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());

    // The Sue button sits in the window's top left corner; a click
    // opens the Sue menu, which on Sue START holds five things.
    let button = runtime.shell.sue_button();
    assert_eq!(button.min, egui::Pos2::ZERO);
    frames(&mut runtime, &ctx, size, start, click_at(button.center()));
    assert!(runtime.shell.sue_menu_open());
    assert_eq!(
        runtime.shell.sue_menu_labels(&[]),
        [
            "Command Palette",
            "Check for Updates",
            "Settings",
            "About Sue",
            "Quit Sue"
        ]
    );
    // The palette's key stands in the key column, as Settings' and
    // Quit's do.
    assert_eq!(
        runtime.shell.sue_menu_key(&["Command Palette"]).as_deref(),
        Some("Ctrl+Enter")
    );
    assert_eq!(
        runtime.shell.sue_menu_key(&["Settings"]).as_deref(),
        Some("Ctrl+,")
    );
    assert_eq!(
        runtime.shell.sue_menu_key(&["Quit Sue"]).as_deref(),
        Some("Ctrl+Q")
    );
    runtime.shell.dismiss_overlays();

    // In the workspace: Sue START and the four. Opening
    // and saving are Sue Paint's own File menu's, nothing pins, and there
    // are no studios to send to.
    let paint = AppletId::new(sue_paint::ID).unwrap();
    runtime.request(
        ShellRequest::Create {
            applet: paint.clone(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.page(), Some(&paint));
    runtime.request(ShellRequest::SueMenu, &mut NoTextures, start);
    let inside = runtime.shell.sue_menu_labels(&[]);
    for gone in [
        "File",
        "Project",
        "Language",
        "Interface",
        "Studios",
        "Tools",
        "New",
        "Send To",
    ] {
        assert!(
            !inside.iter().any(|label| label == gone),
            "{gone} in {inside:?}"
        );
    }
    assert!(
        !inside.iter().any(|label| label.ends_with("at Launch")),
        "{inside:?}"
    );
    assert_eq!(inside.first().map(String::as_str), Some("Sue START"));
    for kept in ["Command Palette", "Settings", "Quit Sue"] {
        assert!(
            inside.iter().any(|label| label == kept),
            "{kept} in {inside:?}"
        );
    }
    let home_picked = runtime.with_shell(&mut NoTextures, start, |shell, io, now| {
        shell.sue_menu_pick(&["Sue START"], io, now)
    });
    assert!(home_picked && runtime.shell.hub_open());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn reloading_a_saved_auto_scale_keeps_other_settings_edits() {
    let (mut runtime, root) = runtime("reload-scale");
    let path = runtime.engine.rice_path();
    for (saved, expected, layout) in [("125", "125", "desktop"), ("auto", "100", "tablet")] {
        let source = format!(
            "[display]\nui_scale = \"{saved}\" # {{auto|100|125|150|175|200}}\ninterface = \"{layout}\" # {{auto|desktop|tablet|phone}}\n"
        );
        write_atomic(&path, source.as_bytes()).unwrap();
        runtime.reload_rice();
        assert_eq!(runtime.engine.config.ui_scale.as_rice(), expected);
        assert_eq!(runtime.engine.config.interface, layout);
    }
    runtime.persist().unwrap().unwrap();
    let rice = RiceSchema::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(rice.get_str(sue_wm::scale::UI_SCALE_KEY), Some("100"));
    assert_eq!(rice.get_str(sue_wm::INTERFACE_KEY), Some("tablet"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_interface_setting_switches_start_and_sue_paint_and_stays() {
    let (host, root) = temp_host("layout");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    let mut runtime = Runtime::new(Engine::boot(&host).unwrap()).unwrap();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.form_factor(), FormFactor::Desktop);
    let desktop_top = runtime.shell.page_rect().top();
    let pick = |runtime: &mut Runtime, layout: &str| {
        runtime
            .engine
            .world
            .rice
            .set(
                sue_wm::INTERFACE_KEY,
                sue_rice::RiceValue::Text(layout.to_owned()),
            )
            .unwrap();
        frames(runtime, &ctx, size, start, |_| Vec::new());
    };

    // Phone: Sue START and Sue Paint draw the phone layout, with the
    // phone's taller bar, in the same window.
    pick(&mut runtime, "phone");
    assert_eq!(runtime.shell.form_factor(), FormFactor::Mobile);
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    assert!(runtime.shell.page_rect().top() > desktop_top);
    assert_eq!(runtime.shell.page_rect().width(), size.x);
    runtime.request(
        ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    assert_eq!(runtime.shell.form_factor(), FormFactor::Mobile);

    // Tablet, then back to the desktop the system detects.
    pick(&mut runtime, "tablet");
    assert_eq!(runtime.shell.form_factor(), FormFactor::Tablet);
    pick(&mut runtime, "phone");
    // The rice file keeps it, so it survives a restart.
    let rice = std::fs::read_to_string(runtime.engine.rice_path()).unwrap();
    assert!(rice.contains("interface = \"phone\""), "{rice}");
    let mut again = Runtime::new(Engine::boot(&host).unwrap()).unwrap();
    frames(&mut again, &ctx, size, start, |_| Vec::new());
    assert_eq!(again.shell.form_factor(), FormFactor::Mobile);
    pick(&mut again, "auto");
    assert_eq!(again.shell.form_factor(), FormFactor::Desktop);
    assert_eq!(again.shell.page_rect().top(), desktop_top);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn settings_fits_each_screen_and_how_it_is_held() {
    let (mut runtime, root) = runtime("settings-sheets");
    let ctx = egui::Context::default();
    let start = Instant::now();
    let sheet = |runtime: &mut Runtime, interface: &str, w: f32, h: f32| {
        runtime
            .engine
            .world
            .rice
            .set(
                sue_wm::INTERFACE_KEY,
                sue_rice::RiceValue::Text(interface.to_owned()),
            )
            .unwrap();
        frames(runtime, &ctx, vec2(w, h), start, |_| Vec::new());
        runtime.request(ShellRequest::OpenSettings(None), &mut NoTextures, start);
        frames(runtime, &ctx, vec2(w, h), start, |_| Vec::new());
        runtime.shell.window_rect().expect("Settings is open")
    };
    // A phone's fills the screen, upright and on its side.
    for (w, h) in [(393.0, 851.0), (851.0, 393.0)] {
        let rect = sheet(&mut runtime, "phone", w, h);
        assert_eq!(rect.size(), vec2(w, h), "{rect:?}");
    }
    // A tablet's: nearly the whole width upright, the whole height on
    // its side, and never past the screen.
    let upright = sheet(&mut runtime, "tablet", 800.0, 1280.0);
    assert!(upright.width() > 700.0 && upright.height() < 1280.0 * 0.9);
    let side = sheet(&mut runtime, "tablet", 1280.0, 800.0);
    assert!(side.height() > 700.0 && side.width() < 1280.0 * 0.9);
    // A desktop's keeps a largest size, 880 by 620 by the spec, and fits
    // a small window with a margin round it.
    let big = sheet(&mut runtime, "desktop", 1920.0, 1080.0);
    // The edges lie on whole pixels, which may add part of one.
    let fits = |rect: egui::Rect, size: egui::Vec2| {
        (rect.size() - size).abs().max_elem() <= 1.0 / ctx.pixels_per_point()
    };
    assert!(fits(big, vec2(880.0, 620.0)), "{big:?}");
    let small = sheet(&mut runtime, "desktop", 600.0, 420.0);
    let window = egui::Rect::from_min_size(Pos2::ZERO, vec2(600.0, 420.0));
    assert!(window.contains_rect(small), "{small:?}");
    assert!(fits(small, vec2(600.0 - 48.0, 420.0 - 64.0)), "{small:?}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_sue_menu_speaks_sues_language_and_a_tool_can_keep_its_own() {
    let (mut runtime, root) = runtime("language");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    // On Sue START, Sue's own history is the one in front.
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());

    // Headless runs start in English. The language is chosen in
    // Settings, as an undoable rice edit, and the Sue menu speaks it.
    let depth = runtime.engine.history.depth();
    runtime.request(
        ShellRequest::Language("ja".to_owned()),
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(
        runtime.engine.world.rice.get_str(sue_wm::LANGUAGE_KEY),
        Some("ja")
    );
    assert_eq!(runtime.engine.history.depth(), depth + 1, "one undo step");
    runtime.with_shell(&mut NoTextures, start, |shell, io, _| {
        shell.open_sue_menu(io)
    });
    let labels = runtime.shell.sue_menu_labels(&[]);
    let settings = {
        let _ja = sue_lang::scope("ja");
        sue_lang::text("wm", "settings")
    };
    assert_ne!(settings, "Settings");
    assert!(labels.contains(&settings), "{labels:?}");
    runtime.shell.dismiss_overlays();

    // Sue Paint set apart in Spanish: what it says is Spanish, while
    // Sue's own menu stays Japanese.
    let writer = AppletId::new(sue_paint::ID).unwrap();
    runtime
        .engine
        .world
        .rice
        .set(
            &sue_wm::language_key(&writer),
            sue_rice::RiceValue::Text("es".to_owned()),
        )
        .unwrap();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.request(
        ShellRequest::AppletCommand {
            applet: writer,
            command: "no.such.command".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    let spanish = {
        let _es = sue_lang::scope("es");
        sue_lang::tr!("wm", "is-not-available", command = "no.such.command")
    };
    assert_eq!(
        runtime.shell.message().map(|(text, _)| text),
        Some(spanish.as_str())
    );
    runtime.with_shell(&mut NoTextures, start, |shell, io, _| {
        shell.open_sue_menu(io)
    });
    assert!(runtime.shell.sue_menu_labels(&[]).contains(&settings));

    // English again: the menu reads English.
    let _ = runtime.engine.world.rice.set(
        sue_wm::LANGUAGE_KEY,
        sue_rice::RiceValue::Text(sue_lang::ENGLISH.to_owned()),
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.with_shell(&mut NoTextures, start, |shell, io, _| {
        shell.open_sue_menu(io)
    });
    assert!(
        runtime
            .shell
            .sue_menu_labels(&[])
            .contains(&"Settings".to_owned())
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn routine_notifications_start_off_and_the_switch_works_without_a_restart() {
    let (mut runtime, root) = runtime("quiet-saves");
    let ctx = egui::Context::default();
    let size = vec2(1440., 900.);
    let now = Instant::now();
    let apply = |runtime: &mut Runtime| frames(runtime, &ctx, size, now, |_| Vec::new());
    let toggle = |runtime: &mut Runtime, on| {
        runtime
            .engine
            .world
            .rice
            .set("display.show_notifications", sue_rice::RiceValue::Bool(on))
            .unwrap();
        apply(runtime);
        assert_eq!(runtime.shell.config().show_notifications, on);
    };
    apply(&mut runtime);
    let path = root.join("Panel.sue");
    for name in ["Kelp", "Swell", "Sea star"] {
        runtime
            .shell
            .notify(format!("{name} is in the Material palette"), false);
    }
    runtime.request(
        ShellRequest::Saved {
            path: path.clone(),
            note: String::new(),
        },
        &mut NoTextures,
        now,
    );
    apply(&mut runtime);
    assert!(
        runtime
            .shell
            .message()
            .is_some_and(|(msg, error)| !error && msg.contains("Panel.sue"))
    );
    assert!(runtime.shell.saved_notice_rects().is_none());
    assert!(runtime.shell.notices_area().is_none());
    assert_eq!(runtime.shell.notices(), 0);
    toggle(&mut runtime, true);
    assert_eq!(runtime.shell.notices(), 0, "no backlog when enabled");
    runtime.shell.notify_saved(&path, "");
    runtime.shell.notify("Color added", false);
    runtime.shell.notify("Disk full", true);
    apply(&mut runtime);
    assert_eq!(runtime.shell.notices(), 3);
    toggle(&mut runtime, false);
    assert_eq!(runtime.shell.notices(), 1);
    assert!(runtime.shell.saved_notice_rects().is_none());
    runtime.shell.notify("Copied", false);
    runtime.shell.notify_saved(&path, "");
    apply(&mut runtime);
    assert_eq!(runtime.shell.notices(), 1);
    assert_eq!(runtime.shell.last_error().1, "Disk full");
    runtime.shell.clear_notices();
    runtime.shell.notify("Cannot write", true);
    apply(&mut runtime);
    assert_eq!(runtime.shell.notices(), 1);
    assert!(runtime.shell.notices_area().is_some());
    let _ = std::fs::remove_dir_all(&root);
}
