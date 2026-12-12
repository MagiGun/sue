//! Sue Paint without its launcher (owner note 11, D8): with no canvas it
//! shows its menus, palettes and an empty canvas area with New and Open;
//! File, Sue START and a phone's back button go to Sue START;
//! and what the launcher's popups held lives in the Help menu and
//! Settings.

use super::*;

/// Sue Paint's applet id.
fn paint_id() -> AppletId {
    AppletId::new(sue_paint::ID).unwrap()
}

/// Sends Sue Paint to `target` (a route of its `navigate`).
fn go(paint: &mut PaintDriver, target: &str) -> bool {
    paint
        .runtime
        .applets
        .get_mut(&paint_id())
        .is_some_and(|applet| applet.navigate(target))
}

/// The pictures in the arena.
fn pictures(paint: &PaintDriver) -> usize {
    paint
        .runtime
        .engine
        .world
        .arena
        .iter()
        .filter(|(_, entity)| sue_model::picture::is_picture(entity))
        .count()
}

/// The text of Sue's notice, if one shows.
fn notice(paint: &PaintDriver) -> String {
    paint
        .runtime
        .shell
        .message()
        .map(|(text, _)| text.to_owned())
        .unwrap_or_default()
}

/// Tutorial step B1: closing the last canvas leaves Sue Paint's
/// workspace: the menu bar, the palettes (the Window menu still opens
/// more) and, where the canvas was, New and Open.
#[test]
fn closing_the_last_canvas_leaves_the_palettes_menus_and_new_and_open() {
    let mut paint = PaintDriver::new("paint-no-canvas");
    assert_eq!(pictures(&paint), 1);
    paint.command("file.close");
    paint.settle(20);
    assert_eq!(
        paint.runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID),
        "Sue Paint stays"
    );
    for text in [
        "No canvas is open",
        "New...",
        "Open...",
        "File",
        "Window",
        "Help",
        "Layer",
        "Navigator",
        "Timeline",
    ] {
        assert!(paint.rect_of(text).is_some(), "{text}: {:?}", paint.texts);
    }
    // New and Open sit in the canvas area, between the palettes.
    let page = paint.runtime.shell.page_rect();
    let new = paint.rect_of("New...").unwrap();
    assert!(
        (new.center().x - page.center().x).abs() < 200.0,
        "{new:?} in {page:?}"
    );

    // The Window menu opens a palette that was not showing.
    assert!(paint.rect_of("Item Bank").is_none());
    let title = paint.rect_of("Window").expect("the Window menu");
    paint.click_text("Window");
    // Taller than the window, the menu scrolls to its last entries.
    assert!(
        paint.scroll_menu_to(title, "Hide All Palettes").is_some(),
        "Window opened"
    );
    paint.click_text("Item Bank");
    paint.settle(10);
    assert!(paint.rect_of("Hide All Palettes").is_none(), "it closed");
    assert!(
        paint.rect_of("Item Bank").is_some(),
        "the palette shows: {:?}",
        paint.texts
    );

    // New asks for the canvas; Open asks the system's dialog.
    paint.click_text("New...");
    assert!(
        paint.runtime.applets.captures_keys(),
        "the New dialog shows"
    );
    assert!(go(&mut paint, "dialog/close"));
    paint.settle(10);
    assert!(paint.runtime.pending_pick().is_none());
    paint.click_text("Open...");
    assert!(
        paint.runtime.pending_pick().is_some(),
        "Open asked for a file"
    );
    assert_eq!(pictures(&paint), 1, "the picture is closed, not deleted");
}

/// File, Sue START (and the palette's entry, under the name
/// shortcuts saved for the launcher's Start Page) go to Sue START; the
/// launcher's routes are gone.
#[test]
fn back_to_the_hub_replaces_the_start_page_and_its_routes_are_gone() {
    let mut paint = PaintDriver::new("paint-back-to-hub");
    paint.command("file.start_page");
    paint.settle(80);
    assert!(paint.runtime.shell.page().is_none(), "Sue START shows");
    assert!(
        paint
            .runtime
            .shell
            .message()
            .is_none_or(|(_, error)| !error)
    );
    assert_eq!(pictures(&paint), 1, "the canvas stays open in Sue Paint");
    // The palette offers it by its new name.
    paint
        .runtime
        .request(ShellRequest::Palette, &mut NoTextures, paint.now);
    for letter in ["s", "u", "e", " ", "s", "t", "a", "r", "t"] {
        paint.step(vec![egui::Event::Text(letter.to_owned())]);
    }
    paint.settle(4);
    // A row of the palette: the command's name, its group before it.
    // Sue's own Sue START is offered (Sue Paint's is not listed twice).
    let row = paint
        .rect_of("Sue START")
        .unwrap_or_else(|| panic!("{:?}", paint.texts));
    let group = |name: &str| {
        paint.texts.iter().any(|(text, rect)| {
            text == name
                && rect.right() <= row.left()
                && (rect.center().y - row.center().y).abs() < 4.0
        })
    };
    assert!(group("Sue") && !group("Sue Paint"), "{:?}", paint.texts);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    for gone in [
        "start/projects",
        "start/materials",
        "start/transfers",
        "start/help",
        "start/settings",
        "start/maintenance",
        "start/show",
        "start/new",
        "start/new/2",
    ] {
        assert!(!go(&mut paint, gone), "{gone} still answers");
    }
}

/// On a phone, Sue Paint with no canvas shows its canvas area with New
/// and Open; New opens the New canvas page, and the back button goes to
/// Sue START.
#[test]
fn on_a_phone_new_opens_the_new_canvas_page_and_back_opens_the_hub() {
    let (mut runtime, root) = runtime("paint-phone-flow");
    let ctx = egui::Context::default();
    let size = vec2(430.0, 932.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime
        .engine
        .world
        .rice
        .set(
            sue_wm::INTERFACE_KEY,
            sue_rice::RiceValue::Text("phone".to_owned()),
        )
        .unwrap();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.form_factor(), FormFactor::Mobile);
    runtime.request(ShellRequest::Open(paint_id()), &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    let draw = |runtime: &mut Runtime, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)),
            events,
            time: Some(ctx.input(|input| input.time) + 0.016),
            ..egui::RawInput::default()
        };
        let output = ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, start));
        let texts = text_rects(&output);
        output.drop_without_applying_deltas();
        texts
    };
    let mut texts = Vec::new();
    for _ in 0..30 {
        texts = draw(&mut runtime, Vec::new());
    }
    let find = |texts: &[(String, egui::Rect)], name: &str| {
        texts
            .iter()
            .find(|(text, _)| text == name)
            .map(|(_, rect)| *rect)
    };
    assert!(find(&texts, "No canvas is open").is_some(), "{texts:?}");
    let new = find(&texts, "New...").expect("New in the canvas area");
    assert!(find(&texts, "Open...").is_some());
    for event in [
        vec![egui::Event::PointerMoved(new.center())],
        vec![egui::Event::PointerButton {
            pos: new.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
        vec![egui::Event::PointerButton {
            pos: new.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    ] {
        draw(&mut runtime, event);
    }
    for _ in 0..6 {
        texts = draw(&mut runtime, Vec::new());
    }
    assert!(find(&texts, "New canvas").is_some(), "{texts:?}");
    assert!(find(&texts, "Advanced Settings").is_some());
    assert!(!runtime.applets.captures_keys(), "no dialog on a phone");
    // The phone's back button runs Sue START.
    runtime
        .applets
        .get_mut(&paint_id())
        .unwrap()
        .navigate("new-canvas/close");
    runtime.request(
        ShellRequest::AppletCommand {
            applet: paint_id(),
            command: "file.start_page".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(
        runtime.shell.hub_open(),
        "Sue START shows: {:?} {:?}",
        runtime.shell.page(),
        runtime.shell.message()
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// What the launcher's Help popup held is in Sue Paint's Help menu: the
/// tips, the guide online, frequently asked questions, contact and feedback,
/// each opening its page.
#[test]
fn the_help_menu_opens_what_the_launchers_help_popup_held() {
    let mut paint = PaintDriver::new("paint-help-links");
    paint.click_text("Help");
    paint.click_text("Frequently Asked Questions");
    assert!(
        notice(&paint).contains("issues?q=label%3Aquestion"),
        "{}",
        notice(&paint)
    );
    for (command, page) in [
        ("help.tips", "magigun.github.io/sue"),
        ("help.online_guide", "HUMANS.md#sue-paint"),
        ("help.contact", "issues/new/choose"),
        ("help.feedback", "template=feature.yml"),
    ] {
        paint.command(command);
        paint.settle(2);
        assert!(
            notice(&paint).contains(page),
            "{command}: {}",
            notice(&paint)
        );
    }
}

/// What the launcher's Settings popup held is in Settings, Sue Paint:
/// the colors (its Dark mode), where the materials are, and the pen
/// pressure curve (File, Pen Pressure Settings draws it).
#[test]
fn the_launchers_settings_are_rows_of_sue_paints_settings() {
    let (runtime, root) = runtime("paint-settings-rows");
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let rice = &runtime.engine.world.rice;
    let pages = crate::settings::all_pages(&runtime.engine.catalog, rice);
    // Each key is a setting Sue knows, and Settings shows it on Sue
    // Paint's own page (by the key itself or by its section).
    let groups: Vec<&sue_wm::SettingsGroup> = pages
        .iter()
        .filter(|page| page.id == sue_paint::ID)
        .flat_map(|page| &page.groups)
        .collect();
    assert!(!groups.is_empty(), "Settings has a Sue Paint page");
    for key in [
        "sue_paint.theme",
        "sue_paint.materials_dir",
        "sue_paint.pen_pressure",
    ] {
        let entry = rice
            .entry(key)
            .unwrap_or_else(|| panic!("{key} is a setting"));
        assert!(
            groups
                .iter()
                .flat_map(|group| &group.items)
                .any(|item| match item {
                    sue_wm::SettingsItem::Param(path) => path == key,
                    sue_wm::SettingsItem::Section(section) => section == entry.section(),
                    _ => false,
                }),
            "{key} is a row of Settings, Sue Paint"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}
