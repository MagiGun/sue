//! Settings driven through real frames: pages opened by their deep
//! links, rows found where a frame drew them, never by a fixed position.

use super::*;

impl PaintDriver {
    /// Opens Settings at the page `id`.
    fn settings(&mut self, id: &str) -> Vec<(String, egui::Rect)> {
        self.runtime.request(
            ShellRequest::OpenSettings(Some(id.to_owned())),
            &mut NoTextures,
            self.now,
        );
        self.settle(8)
    }

    /// Types `text` into the Settings filter, which holds `was` (empty
    /// for none), in its place.
    fn filter(&mut self, was: &str, text: &str) -> Vec<(String, egui::Rect)> {
        let hint = sue_lang::text("settings", "filter-settings-ellipsis");
        let shown = if was.is_empty() { hint.as_str() } else { was };
        // The field: where its words are drawn, left of anything else
        // that says the same.
        let at = self
            .texts
            .iter()
            .filter(|(found, _)| found == shown)
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("the filter field shows {shown:?}: {:?}", self.texts))
            .center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.step(vec![egui::Event::PointerMoved(at)]);
        self.step(vec![press(true)]);
        self.step(vec![press(false)]);
        self.step(vec![key(egui::Key::A, egui::Modifiers::COMMAND)]);
        self.step(vec![key(egui::Key::Backspace, egui::Modifiers::NONE)]);
        self.step(vec![egui::Event::Text(text.to_owned())]);
        self.settle(6)
    }

    fn shows(&self, text: &str) -> bool {
        self.texts.iter().any(|(found, _)| found == text)
    }

    /// Turns the mouse wheel over the middle of Settings' page.
    fn scroll_settings(&mut self, by: f32) -> Vec<(String, egui::Rect)> {
        let at = self
            .runtime
            .shell
            .window_rect()
            .expect("Settings is open")
            .center()
            + vec2(150.0, 0.0);
        self.step(vec![egui::Event::PointerMoved(at)]);
        self.step(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -by),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        }]);
        self.settle(30)
    }
}

/// H-5: a key two commands hold is marked on both rows, with an offer to
/// take it from the other; once taken, the key runs the command it was
/// given to.
#[test]
fn a_key_held_twice_warns_and_works_once_taken_from_the_other() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("settings-keys");
    assert!(paint.shows("10.0\npx"), "the brush starts at 10 px");
    let texts = paint.settings("keymaps");
    assert!(
        texts.iter().any(|(text, _)| text == "Keyboard Shortcuts"),
        "{texts:?}"
    );
    // Bigger Brush, found by its name, gets R in place of ].
    paint.filter("", "Bigger Brush");
    assert!(paint.shows("Bigger Brush"), "{:?}", paint.texts);
    paint.click_text("]");
    assert!(paint.shows("Press keys..."), "{:?}", paint.texts);
    paint.step(vec![key(egui::Key::R, egui::Modifiers::NONE)]);
    paint.settle(6);
    // Recording the key did not also pick the Rotate tool.
    assert!(paint.shows("G-pen"), "{:?}", paint.texts);
    let held = "R also runs Rotate Tool; a press runs only one of them.";
    assert!(paint.shows(held), "{:?}", paint.texts);
    // The information line says so at once, with no window over it.
    assert!(
        paint
            .texts
            .iter()
            .any(|(text, _)| text.starts_with("R is now a key of Bigger Brush")),
        "{:?}",
        paint.texts
    );
    // The other row is marked too.
    paint.filter("Bigger Brush", "Rotate Tool");
    assert!(
        paint.shows("R also runs Bigger Brush; a press runs only one of them."),
        "{:?}",
        paint.texts
    );
    // Take R from Rotate Tool: the marks go.
    paint.filter("Rotate Tool", "Bigger Brush");
    paint.click_text("Take R from Rotate Tool");
    paint.settle(4);
    assert!(!paint.shows(held), "{:?}", paint.texts);
    let rice = &paint.runtime.engine.world.rice;
    assert_eq!(
        rice.get_keybind("sue_paint_keys.tool_rotate")
            .map(|chords| chords.to_string()),
        Some(String::new())
    );
    // On the canvas, R makes the brush bigger and the pen stays.
    paint.runtime.shell.close_window();
    paint.settle(4);
    paint.step(vec![key(egui::Key::R, egui::Modifiers::NONE)]);
    paint.settle(6);
    assert!(paint.shows("12.0\npx"), "{:?}", paint.texts);
    assert!(paint.shows("G-pen"), "{:?}", paint.texts);
}

/// File, Preferences opens Settings on Sue Paint's page, in named groups;
/// Clip Studio's name for an option finds it.
#[test]
fn preferences_open_sue_paints_page_of_settings() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("settings-preferences");
    paint.command("file.preferences");
    paint.settle(8);
    for title in ["Sue Paint", "Layout", "Saving", "Save format"] {
        assert!(paint.shows(title), "{title}: {:?}", paint.texts);
    }
    // The New dialog remembers the last canvas: no size settings.
    assert!(!paint.shows("New Canvas"), "{:?}", paint.texts);
    // The rows of Sue's shared controls are taller: the next group waits
    // a little further down.
    paint.scroll_settings(300.0);
    assert!(paint.shows("Pen and Tools"), "{:?}", paint.texts);
    // Clip Studio's name for the cursor option finds Sue's.
    paint.filter("", "Brush-type cursor");
    assert!(paint.shows("Brush cursor"), "{:?}", paint.texts);
    assert!(!paint.shows("Rotation step"), "{:?}", paint.texts);
    paint.runtime.shell.close_window();
}

/// Rows most people never need wait under a closed title, which opens on
/// a click.
#[test]
fn advanced_groups_start_closed_and_open_on_a_click() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("settings-advanced");
    paint.settings("appearance");
    paint.scroll_settings(3000.0);
    assert!(paint.shows("Colors"), "{:?}", paint.texts);
    assert!(
        !paint.shows("Grid lines in curve editors"),
        "{:?}",
        paint.texts
    );
    paint.click_text("Colors");
    // It opens at the page's foot: its rows are further down.
    paint.scroll_settings(3000.0);
    assert!(
        paint.shows("Grid lines in curve editors"),
        "{:?}",
        paint.texts
    );
    paint.runtime.shell.close_window();
}

#[test]
fn settings_on_start_lists_saved_actions_before_the_studio_opens() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let (mut runtime, root) = runtime("start-action-keys");
    write_atomic(
        &root.join("data/paint/auto_actions.txt"),
        b"sue-auto-actions 1\nset Mine\n[Cleanup]\nid old-name\nstep layer.new\n",
    )
    .unwrap();
    let ctx = egui::Context::default();
    let now = Instant::now();
    runtime.request(
        ShellRequest::OpenSettings(Some("keymaps".into())),
        &mut NoTextures,
        now,
    );
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), now, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    let map = runtime.engine.catalog.keymap(sue_paint::ID).unwrap();
    assert_eq!(
        map.find("auto.run.old-name").unwrap().label,
        "Mine: Cleanup"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn shortcut_editor_lists_new_actions_and_keeps_their_keys_after_a_rename() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::fresh("action-keys");
    let id = AppletId::new(sue_paint::ID).unwrap();
    assert!(
        paint
            .runtime
            .applets
            .get_mut(&id)
            .unwrap()
            .navigate("extras/show/auto_action")
    );
    paint.settle(6);
    paint.command("auto.new_set");
    paint.command("auto.new");
    paint.settle(6);
    paint.step(vec![egui::Event::Text("Cleanup".into())]);
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(6);
    let custom = "sue_paint_keys.custom";
    paint
        .runtime
        .engine
        .world
        .rice
        .set(custom, sue_rice::RiceValue::Text("future.action=F8".into()))
        .unwrap();
    paint.settings("keymaps");
    paint.click_text("Search by action or key...");
    paint.step(vec![egui::Event::Text("cleanup".into())]);
    paint.settle(6);
    assert!(paint.shows("Set 2: Cleanup"), "{:?}", paint.texts);
    paint.click_text("Add");
    paint.step(vec![key(egui::Key::R, egui::Modifiers::NONE)]);
    paint.settle(6);
    paint.click_text("Take R from Rotate Tool");
    paint.click_text("Apply");
    let expected = "future.action=F8 auto.run.auto-action-1=R";
    assert_eq!(
        paint.runtime.engine.world.rice.get_str(custom),
        Some(expected)
    );
    paint.runtime.shell.close_window();
    paint.settle(6);
    paint.command("auto.rename");
    paint.settle(6);
    paint.step(vec![egui::Event::Text("Finish".into())]);
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(6);
    paint.settings("keymaps");
    paint.click_text("Search by action or key...");
    paint.step(vec![egui::Event::Text("auto.run.auto-action-1".into())]);
    paint.settle(6);
    assert!(paint.shows("Set 2: Finish"), "{:?}", paint.texts);
    assert!(paint.shows("R"));
    assert_eq!(
        paint.runtime.engine.world.rice.get_str(custom),
        Some(expected)
    );
    paint.runtime.shell.close_window();
}

/// A shortcut-only search, a cancelled trial and a reassignment. The
/// studio and the global Settings search only see the applied bindings.
#[test]
fn shortcut_editor_rehearses_conflicts_and_applies_only_on_request() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("shortcut-editor");
    paint.command("file.shortcuts");
    paint.settle(8);
    paint.click_text("Search by action or key...");
    paint.step(vec![egui::Event::Text("brush.bigger".into())]);
    paint.settle(6);
    assert!(paint.shows("Bigger Brush"), "{:?}", paint.texts);
    assert!(!paint.shows("Rotate Tool"));
    paint.click_text("Bigger Brush");
    for label in ["Add", "Edit", "Remove", "Reset", "Apply", "Cancel"] {
        assert!(paint.shows(label), "{label}: {:?}", paint.texts);
    }
    let live = |paint: &PaintDriver, command: &str| {
        paint
            .runtime
            .engine
            .world
            .rice
            .get_keybind(&format!("sue_paint_keys.{command}"))
            .unwrap()
            .to_string()
    };
    paint.click_text("Remove");
    assert!(paint.shows("None"), "{:?}", paint.texts);
    assert_eq!(live(&paint, "brush_bigger"), "]");
    paint.click_text("Cancel");
    assert!(paint.shows("]"));
    paint.click_text("]");
    paint.step(vec![key(egui::Key::R, egui::Modifiers::NONE)]);
    paint.settle(6);
    paint.click_text("Take R from Rotate Tool");
    assert_eq!(live(&paint, "tool_rotate"), "R");
    assert_eq!(live(&paint, "brush_bigger"), "]");
    paint.click_text("Apply");
    assert_eq!(live(&paint, "tool_rotate"), "");
    assert_eq!(live(&paint, "brush_bigger"), "R");
    paint.click_text("Reset");
    paint.click_text("Apply");
    assert_eq!(live(&paint, "brush_bigger"), "]");
    assert_eq!(live(&paint, "tool_rotate"), "");
    paint.runtime.shell.close_window();
}

#[test]
fn narrowing_settings_keeps_the_shortcut_draft_and_cancel_in_reach() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("shortcut-resize");
    // Enter from the sidebar without a link to the shortcuts page.
    paint
        .runtime
        .request(ShellRequest::OpenSettings(None), &mut NoTextures, paint.now);
    paint.settle(8);
    paint.click_text("Keyboard Shortcuts");
    paint.click_text("Search by action or key...");
    paint.step(vec![egui::Event::Text("brush.bigger".into())]);
    paint.settle(6);
    paint.click_text("]");
    paint.step(vec![key(egui::Key::R, egui::Modifiers::NONE)]);
    paint.settle(6);
    assert!(paint.shows("Take R from Rotate Tool"));

    let mut narrow = |events| {
        let mut raw = next_frame_input(&paint.ctx, events);
        raw.screen_rect = Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(600.0, 900.0)));
        paint.now += Duration::from_millis(16);
        let output = paint
            .ctx
            .run_ui(raw, |ui| paint.runtime.ui(ui, &mut NoTextures, paint.now));
        let texts = text_rects(&output);
        output.drop_without_applying_deltas();
        texts
    };
    for _ in 0..4 {
        narrow(Vec::new());
    }
    let shown = narrow(Vec::new());
    for label in ["All settings", "Apply", "Cancel", "Take R from Rotate Tool"] {
        assert!(
            shown.iter().any(|(text, _)| text == label),
            "{label}: {shown:?}"
        );
    }
    let cancel = shown
        .iter()
        .find(|(text, _)| text == "Cancel")
        .unwrap()
        .1
        .center();
    let mut click = click_at(cancel);
    for frame in 0..4 {
        narrow(click(frame));
    }
    let after = narrow(Vec::new());
    assert!(after.iter().any(|(text, _)| text == "]"), "{after:?}");
    assert!(
        !after
            .iter()
            .any(|(text, _)| text == "Take R from Rotate Tool")
    );
    paint.runtime.shell.close_window();
}

#[test]
fn app_icons_can_be_found_by_name_and_switched_from_settings() {
    use sue_wm::brand::AppIcon;
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("settings-app-icons");
    paint.settings("appearance");
    paint.filter("", "Nocturne");
    assert!(
        paint.shows("App icon"),
        "no icon picker in search {:?}",
        paint.texts
    );
    assert_eq!(
        AppIcon::from_rice(&paint.runtime.engine.world.rice),
        AppIcon::Plume
    );
    // A search term matching a whole button label would itself be
    // the first occurrence of that label in the UI driver.
    paint.filter("Nocturne", "logo");
    assert!(paint.shows("App icon"));
    for (name, icon) in [
        ("Single Turn", AppIcon::SingleTurn),
        ("Nocturne", AppIcon::Nocturne),
        ("Daybreak", AppIcon::Daybreak),
        ("Plume", AppIcon::Plume),
    ] {
        assert!(paint.shows(name), "{name} missing {:?}", paint.texts);
        paint.click_text(name);
        paint.settle(4);
        assert_eq!(AppIcon::from_rice(&paint.runtime.engine.world.rice), icon);
        if let Some(write) = paint.runtime.persist() {
            write.unwrap();
        }
        let source = std::fs::read_to_string(paint.runtime.engine.rice_path()).unwrap();
        let saved = sue_rice::RiceSchema::parse(&source).unwrap();
        assert_eq!(AppIcon::from_rice(&saved), icon);
    }
    paint.runtime.shell.close_window();
}
