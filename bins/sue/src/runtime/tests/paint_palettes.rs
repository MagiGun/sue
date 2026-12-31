//! Sue Paint: the strip, palettes, docks and workspaces.

use super::*;

mod branches;

/// Clicking an icon in the strip at the canvas edge opens its palette
/// next to the strip, and clicking it again closes it; dragging an icon
/// still floats its palette. The strip's drag grip only senses drags and
/// has to sit below the icon button: egui throws the click away when a
/// drag-only widget is on top (`hit_test_on_close`), and that once made
/// every strip icon ignore clicks.
#[test]
fn sue_paint_strip_icons_toggle_and_float_their_palettes() {
    let mut paint = PaintDriver::new("paint-strip");
    let page = paint.runtime.shell.page_rect();
    let strip_left = page.right() - sue_wm::dock::STRIP;
    // Icon centres: 26 point icons inset 4 from the strip's left edge,
    // stacked 32 apart, starting below the 38 point command bar row and
    // the column bar.
    let first_y = page.top() + 38.0 + sue_wm::dock::COLUMN_BAR + 19.0;
    let icon_at = |slot: usize| Pos2::new(strip_left + 17.0, first_y + 32.0 * slot as f32);
    // An opened palette draws its title clearly left of the strip, where
    // an icon's tooltip (drawn inside the strip) cannot be.
    let opened = |paint: &PaintDriver, title: &str| {
        paint
            .texts
            .iter()
            .any(|(text, rect)| text == title && rect.left() < strip_left - 40.0)
    };
    let click = |paint: &mut PaintDriver, at: Pos2| {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        paint.step(vec![egui::Event::PointerMoved(at)]);
        paint.step(vec![button(true)]);
        paint.step(vec![button(false)]);
        paint.settle(4);
    };
    paint.settle(5);
    for (slot, title) in [(0, "Material"), (3, "History")] {
        let at = icon_at(slot);
        assert!(!opened(&paint, title), "{title} starts closed");
        click(&mut paint, at);
        assert!(
            opened(&paint, title),
            "a click on the icon at {at:?} opens {title}"
        );
        click(&mut paint, at);
        assert!(!opened(&paint, title), "a second click closes {title}");
    }
    // Dragging the Info icon onto the canvas floats its palette there.
    let middle = page.center();
    paint.drag(icon_at(7), middle, egui::PointerButton::Primary);
    assert!(
        opened(&paint, "Information"),
        "the dragged Info icon left its palette floating over the canvas"
    );
}

#[test]
fn sue_paint_palettes_drag_by_their_title_bars() {
    let (mut runtime, root) = runtime("paint-dock-drag");
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut now = start;
    runtime.request(
        ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
        &mut NoTextures,
        now,
    );
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), now, |_| Vec::new());
    let mut step = |runtime: &mut Runtime, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
            events,
            time: Some(ctx.input(|input| input.time) + 0.016),
            ..egui::RawInput::default()
        };
        now += Duration::from_millis(16);
        let output = ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
        let texts = texts_of(&output);
        output.drop_without_applying_deltas();
        texts
    };
    let plain = egui::Modifiers::NONE;
    step(
        &mut runtime,
        vec![key(egui::Key::N, egui::Modifiers::COMMAND)],
    );
    step(&mut runtime, vec![key(egui::Key::Enter, plain)]);
    let mut texts = Vec::new();
    for _ in 0..60 {
        texts = step(&mut runtime, Vec::new());
    }
    let layers_at = |texts: &[(String, Pos2)]| {
        texts
            .iter()
            .find(|(text, _)| text == "Layer 1")
            .map(|(_, at)| *at)
    };
    let before = layers_at(&texts).expect("the Layer palette lists Layer 1");
    assert!(before.x > 1000.0, "the Layer palette starts at the right");
    // The Layer palette's title, dragged into the left column.
    let title = texts
        .iter()
        .find(|(text, at)| text == "Layer" && at.x > 1000.0 && at.y > 300.0)
        .map(|(_, at)| *at + vec2(12.0, 6.0))
        .expect("the Layer palette's title");
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: plain,
    };
    step(&mut runtime, vec![egui::Event::PointerMoved(title)]);
    step(&mut runtime, vec![press(title, true)]);
    let to = Pos2::new(150.0, 640.0);
    for index in 1..=20 {
        let at = title + (to - title) * (index as f32 / 20.0);
        step(&mut runtime, vec![egui::Event::PointerMoved(at)]);
    }
    step(&mut runtime, vec![press(to, false)]);
    for _ in 0..10 {
        texts = step(&mut runtime, Vec::new());
    }
    // The palette is short in the crowded left column, and rows out of
    // sight are not drawn, so its place is read from its title and its
    // blend mode row.
    let after = texts
        .iter()
        .find(|(text, at)| text == "Layer" && at.y > 300.0)
        .map(|(_, at)| *at)
        .expect("the Layer palette is still shown");
    assert!(
        texts
            .iter()
            .any(|(text, at)| text == "Normal" && at.x < 400.0 && at.y > after.y),
        "the Layer palette's own rows came with it"
    );
    assert!(
        after.x < 400.0,
        "the Layer palette moved to the left column: {before:?} then {after:?}"
    );
    // Every other palette drags by its tab too, to the other side: by
    // its name or, where the names do not fit, by its icon.
    let mut stuck = Vec::new();
    for (name, key) in [
        ("Tool Property", "tool_property"),
        ("Color Wheel", "color"),
        ("Color Set", "color_set"),
        ("Navigator", "navigator"),
        ("Color Slider", "color_slider"),
    ] {
        let Some(from) = sue_wm::dock::tab_place(&ctx, key).map(|place| place.center()) else {
            stuck.push(format!("{name}: no tab drawn"));
            continue;
        };
        let to = if from.x < 720.0 {
            Pos2::new(1300.0, 700.0)
        } else {
            Pos2::new(150.0, 700.0)
        };
        step(&mut runtime, vec![egui::Event::PointerMoved(from)]);
        step(&mut runtime, vec![press(from, true)]);
        for index in 1..=20 {
            let at = from + (to - from) * (index as f32 / 20.0);
            step(&mut runtime, vec![egui::Event::PointerMoved(at)]);
        }
        step(&mut runtime, vec![press(to, false)]);
        for _ in 0..10 {
            texts = step(&mut runtime, Vec::new());
        }
        let moved = sue_wm::dock::tab_place(&ctx, key).map(|place| place.center());
        if moved.is_none_or(|at| (at.x < 720.0) == (from.x < 720.0)) {
            stuck.push(format!("{name}: {from:?} then {moved:?}"));
        }
    }
    assert!(
        stuck.is_empty(),
        "palettes that did not move:\n{}",
        stuck.join("\n")
    );
    // A pen under Windows Ink arrives as touches with the pointer
    // events egui makes of them; it drags a palette the same way.
    let touch = |phase, pos| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase,
        pos,
        force: Some(0.5),
    };
    let from = texts
        .iter()
        .find(|(text, at)| text == "Layer" && at.y > 40.0)
        .map(|(_, at)| *at + vec2(10.0, 6.0))
        .expect("the Layer palette's title");
    let to = if from.x < 720.0 {
        Pos2::new(1300.0, 700.0)
    } else {
        Pos2::new(150.0, 700.0)
    };
    step(
        &mut runtime,
        vec![
            touch(egui::TouchPhase::Start, from),
            egui::Event::PointerMoved(from),
            press(from, true),
        ],
    );
    for index in 1..=20 {
        let at = from + (to - from) * (index as f32 / 20.0);
        step(
            &mut runtime,
            vec![
                touch(egui::TouchPhase::Move, at),
                egui::Event::PointerMoved(at),
            ],
        );
    }
    step(
        &mut runtime,
        vec![
            touch(egui::TouchPhase::End, to),
            press(to, false),
            egui::Event::PointerGone,
        ],
    );
    for _ in 0..10 {
        texts = step(&mut runtime, Vec::new());
    }
    let moved = layers_at(&texts).expect("Layer 1 is still listed");
    assert!(
        (moved.x < 720.0) != (from.x < 720.0),
        "a pen drags the Layer palette too: {from:?} then {moved:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sue_paint_docks_at_the_top_keeps_a_default_workspace_and_resets_to_it() {
    let mut paint = PaintDriver::new("paint-dock-top");
    let texts = paint.settle(1);
    let top = paint.page_top();
    let whole = egui::Rect::from_min_max(Pos2::new(0.0, top + 1.0), Pos2::new(1440.0, 900.0));
    let title = |texts: &[(String, egui::Rect)]| {
        texts
            .iter()
            .filter(|(text, rect)| text == "Layer" && whole.contains(rect.center()))
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .expect("the Layer palette's title")
    };
    let before = title(&texts);
    assert!(
        before.left() > 1000.0 && before.top() > top + 200.0,
        "{before:?}"
    );
    // The Layer palette's title dragged to the top edge of the canvas:
    // it docks in the top row, beside the command bar.
    let to = Pos2::new(720.0, top + 38.0 + 14.0);
    let texts = paint.drag(before.center(), to, egui::PointerButton::Primary);
    let docked = title(&texts);
    assert!(
        docked.top() < top + 38.0 + 30.0 && docked.top() > top,
        "the Layer palette went into the top row: {before:?} then {docked:?}"
    );

    // Use Current Workspace as Default, then move it away.
    paint.command("window.workspace.default");
    paint.settle(2);
    assert!(
        paint
            .runtime
            .shell
            .message()
            .is_none_or(|(_, error)| !error),
        "{:?}",
        paint.runtime.shell.message()
    );
    assert!(paint.root.join("data").exists() || paint.root.exists());
    let texts = paint.drag(
        docked.center(),
        Pos2::new(150.0, 640.0),
        egui::PointerButton::Primary,
    );
    let moved = title(&texts);
    assert!(
        moved.left() < 400.0 && moved.top() > top + 200.0,
        "{moved:?}"
    );

    // Reset to Default: back as the default says, in the top row.
    paint.command("window.workspace.reset");
    let reset = title(&paint.settle(10));
    assert!(
        reset.top() < top + 38.0 + 30.0,
        "back to the default workspace: {moved:?} then {reset:?}"
    );
    // Reset again, already there: Sue Paint's own default layout.
    paint.command("window.workspace.reset");
    let factory = title(&paint.settle(10));
    assert!(
        factory.left() > 1000.0 && factory.top() > top + 200.0,
        "back to Sue Paint's own layout: {factory:?}"
    );
}

#[test]
fn sue_paint_tears_a_tab_off_into_a_palette_of_its_own() {
    let mut paint = PaintDriver::new("paint-dock-tear");
    let texts = paint.settle(1);
    let left = egui::Rect::from_min_max(Pos2::new(0.0, 40.0), Pos2::new(400.0, 900.0));
    let right = egui::Rect::from_min_max(Pos2::new(720.0, 40.0), Pos2::new(1440.0, 900.0));
    // The color wheel palette's second tab, Color Slider: its name, or
    // its icon where the names do not fit.
    let tab = sue_wm::dock::tab_place(&paint.ctx, "color_slider")
        .expect("the Color Slider tab")
        .center();
    assert!(left.contains(tab), "{tab:?}");
    assert!(text_in(&texts, "Color Slider", right).is_none());
    let texts = paint.drag(tab, Pos2::new(1300.0, 700.0), egui::PointerButton::Primary);
    assert!(
        text_in(&texts, "Color Slider", right).is_some(),
        "Color Slider is a palette of its own at the right"
    );
    assert!(
        text_in(&texts, "Color Slider", left).is_none(),
        "and no longer a tab at the left"
    );
    let wheel = sue_wm::dock::tab_place(&paint.ctx, "color").expect("the Color Wheel tab");
    assert!(
        left.contains(wheel.center()),
        "the color wheel stays where it was"
    );
}

/// The leftmost place `text` is drawn at or below `top`.
fn below(paint: &PaintDriver, text: &str, top: f32) -> Option<egui::Rect> {
    paint
        .texts
        .iter()
        .filter(|(found, rect)| found == text && rect.top() >= top)
        .map(|(_, rect)| *rect)
        .min_by(|a, b| a.left().total_cmp(&b.left()))
}

#[test]
fn sue_paint_starts_in_the_clip_studio_style() {
    let mut paint = PaintDriver::fresh("paint-style-default");
    let top = paint.page_top() + 40.0;
    // The pointer over the canvas, so no tooltip shows.
    paint.step(vec![egui::Event::PointerMoved(egui::pos2(720.0, 400.0))]);
    paint.settle(30);
    // Sub Tool, Tool Property and Brush Size stacked at the left, over the
    // six color palettes as tabs.
    let sub = below(&paint, "Sub Tool", top).expect("Sub Tool");
    let property = below(&paint, "Tool Property", top).expect("Tool Property");
    let size = below(&paint, "Brush Size", top).expect("Brush Size");
    assert!(sub.top() < property.top() && property.top() < size.top());
    for key in [
        "color",
        "color_slider",
        "color_set",
        "intermediate_color",
        "approximate_color",
        "color_history",
    ] {
        let tab = sue_wm::dock::tab_place(&paint.ctx, key).expect(key);
        assert!(
            tab.left() < 400.0 && tab.top() > size.bottom(),
            "{key} at the left: {tab:?}"
        );
    }
    // Navigator, Layer Property and Layer at the right; the Timeline
    // folded to an icon under the canvas (no palette shows its name).
    for name in ["Navigator", "Layer Property", "Layer"] {
        let at = below(&paint, name, top).expect(name);
        assert!(at.left() > 1000.0, "{name} at the right: {at:?}");
    }
    assert!(
        below(&paint, "Timeline", top).is_none(),
        "{:?}",
        paint.texts
    );
    // Picking a sub tool leaves the list where it is: Tool Property shows
    // beside it, no tab switches.
    paint.click_text("Grainy G-pen");
    assert!(paint.rect_of("Mapping pen").is_some(), "the list stays");
    assert!(paint.rect_of("Tool Property").is_some());
    // Window, Layout Style, directly above Workspace; the style not built
    // yet does nothing when asked for.
    paint.click_text("Window");
    let style = paint.rect_of("Layout Style").expect("Window, Layout Style");
    let workspace = paint.rect_of("Workspace").expect("Window, Workspace");
    assert!(style.bottom() <= workspace.top() + 1.0);
    paint.command("window.layout_style.sue_paint");
    paint.settle(4);
    assert_eq!(
        paint
            .runtime
            .engine
            .world
            .rice
            .get_str("sue_paint.layout_style"),
        Some("classic"),
        "the grayed style is never chosen"
    );
}

#[test]
fn sue_paint_hides_every_palette_and_shows_them_back_as_they_were() {
    let mut paint = PaintDriver::fresh("paint-hide-all");
    let top = paint.page_top() + 40.0;
    paint.settle(4);
    let before: Vec<String> = paint
        .texts
        .iter()
        .filter(|(_, rect)| rect.top() >= top)
        .map(|(text, _)| text.clone())
        .collect();
    assert!(before.iter().any(|text| text == "Layer"));
    paint.command("window.hide_all");
    paint.settle(6);
    for name in [
        "Layer",
        "Sub Tool",
        "Tool Property",
        "Navigator",
        "Color Wheel",
    ] {
        assert!(below(&paint, name, top).is_none(), "{name} hidden");
    }
    let title = paint.rect_of("Window").expect("the Window menu");
    paint.click_text("Window");
    // Taller than the window, the menu scrolls to its last entries.
    assert!(
        paint.scroll_menu_to(title, "Show All Palettes").is_some(),
        "{:?}",
        paint.texts
    );
    paint.click_text("Show All Palettes");
    paint.settle(6);
    let after: Vec<String> = paint
        .texts
        .iter()
        .filter(|(_, rect)| rect.top() >= top)
        .map(|(text, _)| text.clone())
        .collect();
    for name in [
        "Layer",
        "Sub Tool",
        "Tool Property",
        "Navigator",
        "Color Wheel",
    ] {
        assert!(after.iter().any(|text| text == name), "{name} back");
    }
    paint.click_text("Window");
    assert!(paint.scroll_menu_to(title, "Hide All Palettes").is_some());
}

#[test]
fn sue_paint_palette_menu_sits_top_left_and_hides_its_palette() {
    let mut paint = PaintDriver::fresh("paint-palette-menu");
    let top = paint.page_top() + 40.0;
    paint.settle(4);
    let title = below(&paint, "Layer Property", top).expect("Layer Property");
    // The menu button, left of the tab, at the header's left end.
    let tab = sue_wm::dock::tab_place(&paint.ctx, "layer_property").expect("its tab");
    let button = egui::pos2(tab.left() - 14.0, tab.center().y);
    let press = |pressed| egui::Event::PointerButton {
        pos: button,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(button)]);
    paint.step(vec![press(true)]);
    paint.step(vec![press(false)]);
    paint.settle(4);
    let hide = paint
        .rect_of("Hide Layer Property Palette")
        .unwrap_or_else(|| panic!("the menu opened: {:?}", paint.texts));
    assert!(paint.rect_of("Float in a Window").is_some());
    assert!(hide.left() < title.left(), "it opens from the left");
    paint.click_text("Hide Layer Property Palette");
    paint.settle(4);
    assert!(below(&paint, "Layer Property", top).is_none(), "hidden");
    // The Window menu shows it again where it was.
    paint.click_text("Window");
    paint.click_text("Layer Property");
    paint.settle(4);
    let back = below(&paint, "Layer Property", top).expect("shown again");
    assert!(back.left() > 1000.0, "at the right again: {back:?}");
}

/// Every palette that can show in Sue Paint's dock, by key and name.
const PALETTES: [(&str, &str); 22] = [
    ("sub_tool", "Sub Tool"),
    ("tool_property", "Tool Property"),
    ("brush_grid", "Brush Size"),
    ("brush_size", "Tool Sliders"),
    ("color", "Color Wheel"),
    ("color_slider", "Color Slider"),
    ("color_set", "Color Set"),
    ("intermediate_color", "Intermediate Color"),
    ("approximate_color", "Approximate Color"),
    ("shading_ramp", "Shading Ramp"),
    ("color_history", "Color History"),
    ("navigator", "Navigator"),
    ("sub_view", "Sub View"),
    ("item_bank", "Item Bank"),
    ("info", "Information"),
    ("layer_property", "Layer Property"),
    ("layer", "Layer"),
    ("history", "History"),
    ("auto_action", "Auto Action"),
    ("animation_cels", "Animation Cels"),
    ("material", "Material"),
    ("timeline", "Timeline"),
];

/// What is wrong with the palettes' names in the dock as `paint` drew
/// them last: a palette named twice (its tab and a title of its own), a
/// tab whose name is cut short or runs out of its tab.
fn name_faults(paint: &PaintDriver) -> Vec<String> {
    let top = paint.page_top() + 40.0;
    let mut faults = Vec::new();
    for (key, name) in PALETTES {
        let Some(tab) = sue_wm::dock::tab_place(&paint.ctx, key) else {
            continue;
        };
        // Named more than once around its header: the dock's tab and a
        // title of the palette's own.
        let drawn: Vec<egui::Rect> = paint
            .texts
            .iter()
            .filter(|(text, rect)| {
                text == name
                    && rect.top() >= top
                    && (rect.center().y - tab.center().y).abs() < tab.height() * 1.5
                    && (rect.center().x - tab.center().x).abs() < 400.0
            })
            .map(|(_, rect)| *rect)
            .collect();
        if drawn.len() > 1 {
            faults.push(format!("{name} is named {} times: {drawn:?}", drawn.len()));
        }
        // What the tab shows: its whole name inside it, or its icon alone;
        // never its name cut short.
        for (text, rect) in &paint.texts {
            if !tab.contains(rect.center()) {
                continue;
            }
            let cut = text.ends_with('\u{2026}')
                || (text != name && !text.is_empty() && name.starts_with(text.as_str()));
            if cut {
                faults.push(format!("the {name} tab shows {text:?}"));
            } else if text == name
                && (rect.left() < tab.left() - 0.5 || rect.right() > tab.right() + 0.5)
            {
                faults.push(format!("{name} runs out of its tab: {rect:?} in {tab:?}"));
            }
        }
    }
    faults
}

/// Phase 3 left every palette named twice (the dock's tab strip and the
/// palette's own header) and the color tabs cut mid-word in a narrow
/// column ("Color Wh"). Each palette is named once now, by its tab, and
/// a tab with no room for its name shows its icon, its name on hover.
#[test]
fn sue_paint_names_each_palette_once_and_never_cuts_a_name() {
    for fresh in [true, false] {
        let mut paint = if fresh {
            PaintDriver::fresh("paint-names-once")
        } else {
            PaintDriver::new("paint-names-once-kept")
        };
        paint.step(vec![egui::Event::PointerMoved(egui::pos2(720.0, 400.0))]);
        paint.settle(4);
        let faults = name_faults(&paint);
        assert!(faults.is_empty(), "fresh {fresh}:\n{}", faults.join("\n"));
        // Every palette of the left column's color group has a tab there.
        for key in ["color", "color_slider", "color_set"] {
            let tab = sue_wm::dock::tab_place(&paint.ctx, key)
                .unwrap_or_else(|| panic!("fresh {fresh}: no {key} tab"));
            assert!(tab.right() < 400.0, "fresh {fresh}: {key} at {tab:?}");
        }
    }
    // A tab showing its icon alone names its palette on hover.
    let mut paint = PaintDriver::fresh("paint-names-hover");
    paint.settle(2);
    let (tab, name) = PALETTES
        .iter()
        .find_map(|(key, name)| {
            let tab = sue_wm::dock::tab_place(&paint.ctx, key)?;
            let named = paint
                .texts
                .iter()
                .any(|(text, rect)| text == name && tab.contains(rect.center()));
            (!named).then_some((tab, *name))
        })
        .expect("a narrow column folds some tabs to their icons");
    paint.step(vec![egui::Event::PointerMoved(tab.center())]);
    paint.settle(60);
    assert!(
        paint
            .texts
            .iter()
            .any(|(text, rect)| text == name && !tab.contains(rect.center())),
        "hovering the {name} icon shows its name: {:?}",
        paint.texts
    );
}

/// A tab dragged along its header takes another place among the tabs;
/// the palette that showed still does.
#[test]
fn sue_paint_drags_a_tab_to_another_place_in_its_header() {
    let mut paint = PaintDriver::fresh("paint-tab-order");
    paint.settle(2);
    let place = |paint: &PaintDriver, key| {
        sue_wm::dock::tab_place(&paint.ctx, key).unwrap_or_else(|| panic!("the {key} tab"))
    };
    let wheel = place(&paint, "color");
    let set = place(&paint, "color_set");
    assert!(wheel.left() < set.left(), "Color Wheel comes first");
    // Along the header, to the left of the first tab.
    let to = egui::pos2(wheel.left() + 2.0, wheel.center().y);
    paint.drag(set.center(), to, egui::PointerButton::Primary);
    let wheel = place(&paint, "color");
    let set = place(&paint, "color_set");
    assert!(
        set.left() < wheel.left(),
        "Color Set comes first now: {set:?} {wheel:?}"
    );
    assert!(set.right() < 400.0, "in the same header");
    assert!(
        text_in(&paint.texts, "Color Wheel", wheel.expand(2.0)).is_some(),
        "the Color Wheel still shows"
    );
}

#[test]
fn sue_paint_drops_inside_the_color_tabs_at_the_end_of_the_visible_strip() {
    let mut paint = PaintDriver::fresh("paint-tab-overflow-drop");
    let tab = |paint: &PaintDriver, key: &str| {
        sue_wm::dock::tab_place(&paint.ctx, key).unwrap_or_else(|| panic!("the {key} tab"))
    };
    // Four of the six color tabs fit beside the overflow button.
    let column = sue_paint::palette_place(&paint.ctx, "sub_tool").unwrap();
    let edge = column.right_center();
    let width = 258.0 + sue_wm::dock::TAB_STRIP;
    paint.drag(
        edge,
        egui::pos2(column.left() + width, edge.y),
        egui::PointerButton::Primary,
    );
    let last = tab(&paint, "intermediate_color");
    assert!(sue_wm::dock::tab_place(&paint.ctx, "approximate_color").is_none());
    let drop = last.right_center() - vec2(4.0, 0.0);
    paint.drag(
        tab(&paint, "history").center(),
        drop,
        egui::PointerButton::Primary,
    );
    let active = sue_paint::palette_place(&paint.ctx, "history").unwrap();
    assert!(active.contains(drop), "History joined the color group");
    let previous = tab(&paint, "intermediate_color");
    let moved = tab(&paint, "history");
    let next = tab(&paint, "approximate_color");
    assert_eq!(previous.right_center(), moved.left_center());
    assert_eq!(moved.right_center(), next.left_center());
    click(&mut paint, next.center());
    assert_eq!(
        sue_paint::palette_place(&paint.ctx, "approximate_color"),
        Some(active)
    );
}

#[test]
fn sue_paint_drops_after_the_last_visible_floating_tab() {
    let mut paint = PaintDriver::fresh("paint-floating-overflow-drop");
    let applet = paint
        .runtime
        .applets
        .get_mut(&AppletId::new(sue_paint::ID).unwrap())
        .unwrap();
    assert!(applet.navigate("dock/float/color"));
    for key in [
        "color_slider",
        "color_set",
        "intermediate_color",
        "approximate_color",
        "color_history",
    ] {
        assert!(applet.navigate(&format!("dock/put/{key}/tab/color")));
    }
    // Choose the first tab without changing the stack order.
    assert!(applet.navigate("dock/menu/color"));
    assert!(applet.navigate("dock/menu"));
    paint.settle(5);
    let tab = |paint: &PaintDriver, key: &str| sue_wm::dock::tab_place(&paint.ctx, key);
    assert!(tab(&paint, "color_set").is_none());
    let edge = tab(&paint, "color_slider").unwrap().right_center();
    let drop = edge - vec2(4.0, 0.0);
    paint.drag(
        tab(&paint, "history").unwrap().center(),
        drop,
        egui::PointerButton::Primary,
    );
    assert!(
        sue_paint::palette_place(&paint.ctx, "history")
            .unwrap()
            .contains(drop)
    );
    let previous =
        tab(&paint, "color_slider").expect("the visible neighbour stayed beside History");
    let history = tab(&paint, "history").unwrap();
    assert_eq!(previous.right_center(), history.left_center());
}

/// Where the button `index` of a floating palette's header is (roll up,
/// dock again, close), as the last frame drew it.
fn float_button(paint: &PaintDriver, key: &str, index: usize) -> Pos2 {
    paint
        .ctx
        .data(|data| {
            data.get_temp::<egui::Rect>(egui::Id::unique(("sue-paint-float-button", key, index)))
        })
        .expect("the header's buttons")
        .center()
}

/// A click at `at`, and the frames after.
fn click(paint: &mut PaintDriver, at: Pos2) {
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    paint.step(vec![egui::Event::PointerMoved(at)]);
    paint.step(vec![press(true)]);
    paint.step(vec![press(false)]);
    paint.settle(4);
}

#[test]
fn sue_paint_switches_away_from_tools_in_a_floating_stack() {
    let mut paint = PaintDriver::fresh("paint-tools-floating-tabs");
    let applet = paint
        .runtime
        .applets
        .get_mut(&AppletId::new(sue_paint::ID).unwrap())
        .unwrap();
    assert!(applet.navigate("dock/float/sub_tool"));
    assert!(applet.navigate("dock/put/tool/tab/sub_tool"));
    paint.settle(5);
    let tabs = |paint: &PaintDriver, active: &str| {
        let sub = sue_wm::dock::tab_place(&paint.ctx, "sub_tool").expect("Sub Tool tab");
        let tool = sue_wm::dock::tab_place(&paint.ctx, "tool").expect("Tool tab");
        let roll = float_button(paint, active, 0);
        assert!(sub.is_positive() && tool.is_positive());
        assert_eq!(sub.right_center(), tool.left_center());
        assert!(tool.right() <= roll.x - sue_wm::ui::Density::Compact.icon_button() / 2.0);
        (sub, tool, roll)
    };
    let place = |paint: &PaintDriver, key: &str| sue_paint::palette_place(&paint.ctx, key);
    let (sub, tool, _) = tabs(&paint, "tool");
    let window = place(&paint, "tool").unwrap();
    assert!(window.contains_rect(sub.union(tool)));
    click(&mut paint, sub.center());
    assert_eq!(place(&paint, "sub_tool"), Some(window));
    assert!(place(&paint, "tool").is_none());

    // Hide Sub Tool, then bring it back. A lone tool strip has no tab.
    paint.command("window.sub_tool");
    paint.settle(4);
    assert!(place(&paint, "tool").is_some());
    assert!(sue_wm::dock::tab_place(&paint.ctx, "tool").is_none());
    paint.command("window.sub_tool");
    paint.settle(4);
    let (_, tool, _) = tabs(&paint, "sub_tool");
    click(&mut paint, tool.center());
    assert_eq!(place(&paint, "tool"), Some(window));

    // In a rolled-up window the menu and roll button must also stay
    // clear of both tabs. Switch back before opening the window.
    let (_, _, roll) = tabs(&paint, "tool");
    click(&mut paint, roll);
    assert!(place(&paint, "tool").is_none());
    let (sub, _, _) = tabs(&paint, "tool");
    click(&mut paint, sub.center());
    let (_, _, roll) = tabs(&paint, "sub_tool");
    click(&mut paint, roll);
    assert_eq!(place(&paint, "sub_tool"), Some(window));
}

/// A floating palette's header is its title bar: its name once, its
/// menu, and buttons to roll it up, dock it again and close it. Dragged
/// by its header over the canvas, its window moves.
#[test]
fn sue_paint_floating_palette_moves_rolls_up_and_docks_again() {
    let mut paint = PaintDriver::fresh("paint-float-header");
    paint.settle(2);
    let top = paint.page_top() + 40.0;
    // Color Set shown, then its menu (left of its header), then Float in
    // a Window.
    let tab = sue_wm::dock::tab_place(&paint.ctx, "color_set").expect("the Color Set tab");
    click(&mut paint, tab.center());
    let first = sue_wm::dock::tab_place(&paint.ctx, "color").expect("the Color Wheel tab");
    let tab = sue_wm::dock::tab_place(&paint.ctx, "color_set").expect("the Color Set tab");
    click(
        &mut paint,
        egui::pos2(first.left().min(tab.left()) - 14.0, tab.center().y),
    );
    paint.click_text("Float in a Window");
    paint.settle(4);
    // It floats where it was, its header buttons drawn.
    let title = below(&paint, "Color Set", top).expect("the floating Color Set");
    let _ = float_button(&paint, "color_set", 2);
    let faults = name_faults(&paint);
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    // Dragged by its header over the canvas, the window moves with the
    // pointer.
    let by = egui::pos2(720.0, 400.0) - title.center();
    paint.drag(
        title.center(),
        title.center() + by,
        egui::PointerButton::Primary,
    );
    let moved = below(&paint, "Color Set", top).expect("still floating");
    assert!(
        (moved.center() - (title.center() + by)).length() < 6.0,
        "{title:?} moved by {by:?} to {moved:?}"
    );
    // Rolled up: only its header shows; unrolled: the palette again.
    assert!(paint.rect_of("Default").is_some(), "the palette shows");
    let close = float_button(&paint, "color_set", 2);
    let at = float_button(&paint, "color_set", 0);
    click(&mut paint, at);
    assert!(
        paint.rect_of("Default").is_none(),
        "rolled up to its header"
    );
    // As wide as it was: its buttons stay where they were.
    let rolled_close = float_button(&paint, "color_set", 2);
    assert!(
        (rolled_close - close).length() < 1.0,
        "{close:?} then {rolled_close:?}"
    );
    let rolled = below(&paint, "Color Set", top).expect("its header stays");
    assert!(
        (rolled.center() - moved.center()).length() < 2.0,
        "{moved:?} then {rolled:?}"
    );
    let at = float_button(&paint, "color_set", 0);
    click(&mut paint, at);
    assert!(paint.rect_of("Default").is_some(), "unrolled");
    // Docked again, in the column on the side it is nearer.
    let at = float_button(&paint, "color_set", 1);
    click(&mut paint, at);
    let docked = sue_wm::dock::tab_place(&paint.ctx, "color_set").expect("docked");
    assert!(
        docked.right() < 400.0 || docked.left() > 1000.0,
        "docked in a column: {docked:?}"
    );
    // Floated again and closed by its X: hidden until the Window menu
    // shows it again.
    if let Some(applet) = paint
        .runtime
        .applets
        .get_mut(&AppletId::new(sue_paint::ID).unwrap())
    {
        applet.navigate("dock/float/color_set");
    }
    paint.settle(4);
    assert!(below(&paint, "Color Set", top).is_some(), "floating again");
    let at = float_button(&paint, "color_set", 2);
    click(&mut paint, at);
    assert!(below(&paint, "Color Set", top).is_none(), "closed");
    paint.click_text("Window");
    paint.click_text("Color Set");
    paint.settle(2);
    assert!(below(&paint, "Color Set", top).is_some(), "shown again");
}

/// Where the dock's chrome button `name` (such as `close-side-left`) was
/// drawn by the last frame.
fn chrome_button(paint: &PaintDriver, name: &str) -> egui::Rect {
    paint
        .ctx
        .data(|data| {
            data.get_temp::<(u64, egui::Rect)>(egui::Id::unique(("sue-paint-chrome-place", name)))
        })
        .unwrap_or_else(|| panic!("the {name} button"))
        .1
}

/// The buttons at the top of a side are the shared icon buttons: each
/// names itself on hover, and hiding the side and showing it again
/// brings its palettes back where they were.
#[test]
fn sue_paint_side_buttons_name_themselves_and_hide_and_show_a_side() {
    let mut paint = PaintDriver::fresh("paint-side-buttons");
    paint.settle(2);
    let top = paint.page_top() + 40.0;
    let before = below(&paint, "Sub Tool", top).expect("Sub Tool at the left");
    assert!(before.right() < 400.0, "{before:?}");
    let hide = chrome_button(&paint, "close-side-left");
    paint.step(vec![egui::Event::PointerMoved(hide.center())]);
    paint.settle(60);
    assert!(
        paint.rect_of("Hide palettes").is_some(),
        "its name on hover: {:?}",
        paint.texts
    );
    click(&mut paint, hide.center());
    assert!(
        below(&paint, "Sub Tool", top).is_none(),
        "the left side is hidden"
    );
    let open = chrome_button(&paint, "open-side-left");
    click(&mut paint, open.center());
    let after = below(&paint, "Sub Tool", top).expect("shown again");
    assert!(
        (after.center() - before.center()).length() < 2.0,
        "{before:?} then {after:?}"
    );
}

/// Brush Size has nothing for the Operation tool: it keeps only its
/// header, and Tool Property above it takes the rest of its height;
/// picking the pen gives both their room back. The color chips under the
/// tools are big enough to hit.
#[test]
fn sue_paint_brush_size_gives_its_room_away_while_the_tool_has_none() {
    let mut paint = PaintDriver::fresh("paint-room-away");
    paint.command("tool.pick.pen");
    paint.settle(4);
    let place = |paint: &PaintDriver, key: &str| {
        sue_paint::palette_place(&paint.ctx, key).unwrap_or_else(|| panic!("{key} is docked"))
    };
    let (size, property) = (place(&paint, "brush_grid"), place(&paint, "tool_property"));
    assert!(size.height() > 60.0, "{size:?}");
    paint.command("tool.operation");
    paint.settle(4);
    let (shut, grown) = (place(&paint, "brush_grid"), place(&paint, "tool_property"));
    let strip = sue_wm::dock::TAB_STRIP;
    assert!(
        (shut.height() - strip).abs() < 0.5,
        "only its header: {shut:?}"
    );
    assert!(
        (grown.height() - (property.height() + size.height() - strip)).abs() < 0.5,
        "Tool Property took the room: {property:?} to {grown:?}"
    );
    assert!(
        paint.rect_of("This tool has no brush size").is_none(),
        "no line says so"
    );
    paint.command("tool.pick.pen");
    paint.settle(4);
    assert_eq!(place(&paint, "brush_grid"), size, "the room comes back");
    assert_eq!(place(&paint, "tool_property"), property);
}

/// One frame with `key` pressed or let go alone.
fn key_edge(key: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Quick Access at the pointer: Q held over the canvas opens the first
/// eight buttons of Quick Access's first set around the pointer (Undo at
/// the top, Delete at the right); moving 80 points right and letting go
/// of Q runs Delete. Letting go in the middle, Esc, or a press away from
/// the ring close it and run nothing; a press while it is open never
/// draws.
#[test]
fn sue_paint_quick_access_opens_at_the_pointer_and_runs_what_is_let_go_over() {
    let mut paint = PaintDriver::new("paint-quick-pie");
    paint.command("tool.pick.pen");
    paint.settle(4);
    let middle = paint.runtime.shell.page_rect().center();
    // Something on the layer for Delete to take.
    paint.drag(
        middle - vec2(60.0, 40.0),
        middle + vec2(-20.0, -40.0),
        egui::PointerButton::Primary,
    );
    let depth = paint.runtime.engine.history.depth();
    // Q held: the pie, with the set's first buttons by name.
    paint.step(vec![egui::Event::PointerMoved(middle)]);
    paint.step(vec![key_edge(egui::Key::Q, true)]);
    let texts = paint.settle(2);
    for name in ["Undo", "Redo", "Delete", "Cut", "Copy", "Paste"] {
        assert!(
            texts
                .iter()
                .any(|(text, rect)| text == name && (rect.center() - middle).length() < 130.0),
            "{name} around the pointer: {texts:?}"
        );
    }
    // Let go in the middle: closed, nothing ran.
    paint.step(vec![key_edge(egui::Key::Q, false)]);
    paint.settle(2);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    assert!(paint.rect_of("Paste").is_none(), "the pie closed");
    // Esc closes it as well.
    paint.step(vec![key_edge(egui::Key::Q, true)]);
    paint.settle(2);
    paint.step(vec![key_edge(egui::Key::Escape, true)]);
    paint.step(vec![key_edge(egui::Key::Q, false)]);
    paint.settle(2);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    // A press while it is open closes it and draws nothing.
    paint.step(vec![key_edge(egui::Key::Q, true)]);
    paint.settle(2);
    let far = middle + vec2(0.0, 200.0);
    paint.drag(far, far + vec2(80.0, 0.0), egui::PointerButton::Primary);
    paint.step(vec![key_edge(egui::Key::Q, false)]);
    paint.settle(2);
    assert_eq!(
        paint.runtime.engine.history.depth(),
        depth,
        "the press closed the pie and drew no stroke"
    );
    // Held again, moved 80 points right and let go: Delete ran.
    paint.step(vec![egui::Event::PointerMoved(middle)]);
    paint.step(vec![key_edge(egui::Key::Q, true)]);
    paint.settle(2);
    for step in 1..=4 {
        let at = middle + vec2(20.0 * step as f32, 0.0);
        paint.step(vec![egui::Event::PointerMoved(at)]);
    }
    paint.step(vec![key_edge(egui::Key::Q, false)]);
    paint.settle(4);
    assert_eq!(
        paint.runtime.engine.history.depth(),
        depth + 1,
        "Delete ran: one step"
    );
    assert!(paint.rect_of("Paste").is_none(), "the pie closed");
}

/// Make two different layers with the same command, then a nested fork.
/// Choosing any branch by its row restores the exact layers and sets the
/// path Redo follows. Looking around the picker changes nothing.
#[test]
fn sue_paint_history_restores_branches_and_their_redo_paths() {
    let mut paint = PaintDriver::fresh("paint-history-branches");
    let ids = |paint: &PaintDriver| {
        let mut ids: Vec<_> = paint
            .runtime
            .engine
            .world
            .arena
            .iter()
            .map(|(_, e)| e.id())
            .collect();
        ids.sort_unstable();
        ids
    };
    let run = |paint: &mut PaintDriver, command: &str| {
        paint.command(command);
        paint.settle(4);
    };
    run(&mut paint, "layer.new");
    let original = ids(&paint);
    run(&mut paint, "edit.undo");
    run(&mut paint, "layer.new");
    let fork = ids(&paint);
    assert_ne!(original, fork);
    run(&mut paint, "layer.new.vector");
    let second = ids(&paint);
    run(&mut paint, "edit.undo");
    run(&mut paint, "layer.new");
    let third = ids(&paint);
    assert_ne!(second, third);
    let count = paint.runtime.engine.history.len();
    paint.click_text("History");
    assert!(paint.rect_of("2 branches").is_some());
    paint.click_text("View branches");
    paint.click_text("Back to steps");
    assert_eq!(ids(&paint), third);
    for (name, expected) in [
        ("Branch 1", original),
        ("Branch 2", second),
        ("Branch 3", third),
    ] {
        paint.click_text("View branches");
        paint.click_text(name);
        assert_eq!(ids(&paint), expected, "{name}");
        run(&mut paint, "edit.undo");
        if name != "Branch 1" {
            assert_eq!(ids(&paint), fork);
        }
        assert!(paint.rect_of("Undone").is_some());
        run(&mut paint, "edit.redo");
        assert_eq!(ids(&paint), expected, "Redo on {name}");
        assert_eq!(paint.runtime.engine.history.len(), count);
    }
    run(&mut paint, "edit.clear_history");
    assert!(paint.rect_of("View branches").is_none());
}
