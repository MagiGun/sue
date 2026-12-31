//! Exercise every palette through its actual Window command.
//! The same script works with a pen, Android touch or a desktop override.

use super::*;

const PANELS: [(&str, &str); 26] = [
    ("window.command_bar", "command_bar"),
    ("window.quick_access", "quick_access"),
    ("window.tool", "tool"),
    ("window.sub_tool", "sub_tool"),
    ("window.tool_property", "tool_property"),
    ("window.brush_size", "brush_size"),
    ("window.color_wheel", "color"),
    ("window.color_set", "color_set"),
    ("window.navigator", "navigator"),
    ("window.layer", "layer"),
    ("window.timeline", "timeline"),
    ("window.brush_grid", "brush_grid"),
    ("window.color_slider", "color_slider"),
    ("window.intermediate", "intermediate_color"),
    ("window.approximate", "approximate_color"),
    ("window.shading_ramp", "shading_ramp"),
    ("window.color_history", "color_history"),
    ("window.sub_tool_detail", "sub_tool_detail"),
    ("window.material", "material"),
    ("window.sub_view", "sub_view"),
    ("window.layer_property", "layer_property"),
    ("window.history", "history"),
    ("window.cels", "animation_cels"),
    ("window.auto_actions", "auto_action"),
    ("window.item_bank", "item_bank"),
    ("window.info", "info"),
];

fn command(d: &mut TouchDriver, name: &str) {
    d.runtime.request(
        ShellRequest::AppletCommand {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            command: name.to_owned(),
        },
        &mut NoTextures,
        d.now,
    );
    d.settle(5);
}

fn expect_panel(d: &TouchDriver, key: &str) -> egui::Rect {
    let frame = sue_paint::palette_place(&d.ctx, key)
        .unwrap_or_else(|| panic!("no visible {key} palette at {:?}", d.size));
    let bounds = egui::Rect::from_min_size(Pos2::ZERO, d.size);
    assert!(
        frame.is_positive() && bounds.expand(1.).contains_rect(frame),
        "{key} is outside {bounds:?}: {frame:?}"
    );
    frame
}

#[test]
fn a_phone_can_open_every_desktop_palette_in_both_orientations() {
    let mut d = TouchDriver::new("phone-all-panels", "phone", "studio", vec2(320., 568.));
    let pixels = layer_bytes(&d.runtime);
    let depth = d.runtime.engine.history.depth();
    for (command_id, key) in PANELS {
        d.size = vec2(320., 568.);
        command(&mut d, command_id);
        expect_panel(&d, key);
        d.size = vec2(640., 320.);
        d.settle(5);
        expect_panel(&d, key);
        command(&mut d, command_id);
        assert!(
            sue_paint::palette_place(&d.ctx, key).is_none(),
            "{key} did not close"
        );
    }
    assert_eq!(d.runtime.engine.history.depth(), depth);
    assert_eq!(layer_bytes(&d.runtime), pixels);
}

#[test]
fn tablet_studio_reveals_hidden_and_grouped_palette_tabs_without_losing_the_layout() {
    let mut d = TouchDriver::new("tablet-all-panels", "tablet", "studio", vec2(1180., 820.));
    for (command_id, key) in PANELS {
        if sue_paint::palette_place(&d.ctx, key).is_none() {
            command(&mut d, command_id);
        }
        expect_panel(&d, key);
    }
    command(&mut d, "window.history");
    if sue_paint::palette_place(&d.ctx, "history").is_none() {
        command(&mut d, "window.history");
    }
    expect_panel(&d, "history");
    for frame in [vec2(390., 844.), vec2(1180., 820.)] {
        d.size = frame;
        d.settle(8);
    }
    expect_panel(&d, "history");
    expect_panel(&d, "tool");
    assert!(sue_wm::dock::tab_place(&d.ctx, "layer").is_some());
}

#[test]
fn desktop_and_compact_can_be_chosen_explicitly_and_switched_back_to_auto() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut d = TouchDriver::new(
        "studio-layout-choice",
        "tablet",
        "studio",
        vec2(1180., 820.),
    );
    let t = |k| sue_lang::text("paint", k);
    let before = expect_panel(&d, "layer");
    d.tap(&t("menus-2"));
    d.tap(&t("studio-layout-compact"));
    assert!(sue_paint::palette_place(&d.ctx, "layer").is_none());
    d.tap(&t("studio-all-palettes"));
    d.rect(&t("studio-search-palettes"));
    d.tap(&t("command-bar"));
    expect_panel(&d, "command_bar");
    d.tap(&sue_lang::text("wm", "dialog-close"));
    d.tap(&t("menus-2"));
    d.tap(&t("studio-layout-auto"));
    assert_eq!(expect_panel(&d, "layer"), before);
    d.size = vec2(390., 844.);
    d.settle(10);
    d.tap(&t("menus-2"));
    d.tap(&t("studio-layout-desktop"));
    expect_panel(&d, "tool");
    d.tap(&t("menus-2"));
    d.tap(&t("studio-layout-auto"));
    assert!(sue_paint::palette_place(&d.ctx, "tool").is_none());
}

#[test]
fn tool_search_and_renaming_work_without_desktop_windows() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let t = |id| sue_lang::text("paint", id);
    let mut d = TouchDriver::new("phone-lookup", "phone", "studio", vec2(320., 568.));
    let history = d.runtime.engine.history.depth();
    command(&mut d, "sub_tool.find");
    d.rect(&t("find-tool-hint"));
    d.step(vec![egui::Event::Text("smoothing".into())]);
    d.settle(5);
    d.step(vec![egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    d.settle(8);
    expect_panel(&d, "sub_tool_detail");
    assert!(d.find(&t("find-tool-hint")).is_none());
    command(&mut d, "sub_tool.duplicate");
    d.rect(&t("name"));
    assert!(sue_paint::palette_place(&d.ctx, "sub_tool_detail").is_none());
    d.tap(&sue_lang::text("wm", "cancel"));
    assert!(d.find(&t("name")).is_none());
    assert_eq!(d.runtime.engine.history.depth(), history);
}

#[test]
fn a_desktop_preset_chosen_from_compact_studio_reveals_its_workspace() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut d = TouchDriver::new("studio-preset", "tablet", "studio", vec2(1180., 820.));
    let t = |k| sue_lang::text("paint", k);
    d.tap(&t("menus-2"));
    d.tap(&t("studio-layout-compact"));
    assert!(sue_paint::palette_place(&d.ctx, "tool").is_none());
    command(&mut d, "window.workspace.preset.animation");
    expect_panel(&d, "timeline");
    expect_panel(&d, "tool");
    d.tap(&t("menus-2"));
    d.tap(&t("studio-layout-auto"));
    expect_panel(&d, "timeline");
    d.size = vec2(390., 844.);
    d.settle(6);
    assert!(sue_paint::palette_place(&d.ctx, "tool").is_none());
    d.size = vec2(1180., 820.);
    d.settle(6);
    expect_panel(&d, "timeline");
}

#[test]
fn forced_desktop_keeps_history_keys_and_undisplayable_rows_reachable_on_a_phone() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut d = TouchDriver::new("small-desktop", "phone", "studio", vec2(390., 844.));
    let t = |k| sue_lang::text("paint", k);
    let view = |d: &TouchDriver| {
        d.ctx
            .read_response(egui::Id::unique("sue-paint-canvas"))
            .unwrap()
            .rect
    };
    d.tap(&t("menus-2"));
    d.tap(&t("studio-layout-desktop"));
    d.size = vec2(320., 568.);
    d.settle(8);
    let before = view(&d);
    let depth = d.runtime.engine.history.depth();
    let ink = layer_bytes(&d.runtime).0;
    let mut last = Vec::new();
    for key in [
        "menus-2",
        "undo",
        "redo",
        "studio-all-palettes",
        "studio-fullscreen",
        "edge-key-bar",
    ] {
        let target = d.rect(&t(key));
        assert!(
            target.width() >= 43.5 && target.height() >= 43.5,
            "{key}: {target:?}"
        );
        assert!(target.left() >= 0. && target.right() <= d.size.x + 0.5);
        assert!(last.iter().all(|r| !target.shrink(0.5).intersects(*r)));
        last.push(target);
    }
    d.tap(&t("edge-key-bar"));
    let smaller = view(&d);
    assert_eq!(smaller.width(), before.width());
    assert!(smaller.height() < before.height());
    for k in ["T1", "T7", &t("studio-key-ctrl"), &t("studio-key-alt")] {
        let rect = d.rect(k);
        assert!(
            rect.width() >= 43.5 && rect.top() >= smaller.bottom(),
            "{k}: {rect:?}"
        );
    }
    d.tap(&t("edge-key-bar"));
    assert_eq!(view(&d), before);
    // The bottom row does not fit, so the actual timeline is on a
    // sheet. A second Window command closes it, just like a dock tab.
    command(&mut d, "window.timeline");
    expect_panel(&d, "timeline");
    d.rect(&sue_lang::text("wm", "dialog-close"));
    command(&mut d, "window.timeline");
    assert!(sue_paint::palette_place(&d.ctx, "timeline").is_none());
    d.size = vec2(640., 320.);
    d.settle(6);
    command(&mut d, "window.timeline");
    expect_panel(&d, "timeline");
    d.size = vec2(1180., 820.);
    d.settle(8);
    let row = expect_panel(&d, "timeline");
    assert!(row.top() >= view(&d).bottom());
    assert_eq!(d.runtime.engine.history.depth(), depth);
    assert_eq!(layer_bytes(&d.runtime).0, ink);
}

#[test]
fn a_live_divider_drag_is_restored_on_rotation_and_on_native_cancel() {
    use egui::TouchPhase::Cancel;
    let wide = vec2(1180., 820.);
    let mut d = TouchDriver::new("touch-divider-interruption", "tablet", "studio", wide);
    let tools = expect_panel(&d, "tool");
    let before = layer_bytes(&d.runtime).0;
    let depth = d.runtime.engine.history.depth();
    // Start in the extra reach beside the visible hairline.
    let down = tools.right_top() + vec2(5., 84.);
    let drag = down + vec2(36., 0.);
    for id in [6004, 6005] {
        d.step(touch_down(id, down, None));
        d.step(touch_move(id, drag, None));
        d.settle(3);
        assert!(expect_panel(&d, "tool").width() > tools.width() + 20.);
        if id == 6004 {
            d.step(vec![touch(id, Cancel, drag, None), button(drag, false)]);
        } else {
            d.size = vec2(390., 844.);
            d.settle(3);
            d.step(touch_up(id, drag));
            d.size = wide;
        }
        d.settle(8);
        assert_eq!(expect_panel(&d, "tool"), tools);
    }
    assert_eq!(layer_bytes(&d.runtime).0, before);
    assert_eq!(d.runtime.engine.history.depth(), depth);
}

#[test]
fn escape_on_the_key_strip_discards_a_transform_before_clearing_the_selection() {
    let mut d = TouchDriver::new(
        "touch-transform-escape",
        "phone",
        "studio",
        vec2(390., 844.),
    );
    let key = |id| sue_lang::text("paint", id);
    d.tap(&key("edge-key-bar"));
    command(&mut d, "select.all");
    let before = layer_bytes(&d.runtime);
    let depth = d.runtime.engine.history.depth();
    command(&mut d, "edit.transform.scale");
    let shown = |d: &TouchDriver, name: &str| {
        sue_paint::shown_buttons(&d.ctx)
            .iter()
            .any(|(id, _)| id == name)
    };
    assert!(shown(&d, "launcher.transform.ok"));
    let mid = paint_middle(&d.runtime);
    d.finger(71, mid, mid + vec2(24., 18.));
    d.tap(&key("studio-key-esc"));
    assert!(!shown(&d, "launcher.transform.ok"));
    assert!(shown(&d, "select.none"));
    assert_eq!(layer_bytes(&d.runtime), before);
    assert_eq!(d.runtime.engine.history.depth(), depth);
    d.tap(&key("studio-key-esc"));
    assert!(!shown(&d, "select.none"));
}

#[test]
fn phone_bar_buttons_are_reachable_and_reorder_without_modifier_keys() {
    let mut d = TouchDriver::new("compact-bar-setup", "phone", "studio", vec2(320., 568.));
    command(&mut d, "file.command_bar");
    d.settle(12);
    let on_screen = |d: &TouchDriver, name: &str| {
        // Entries in the scrolling command list can have the same name
        // as the icon control. Check the action row, even if it is disabled.
        let rect = if name == "Close" {
            d.rect(name)
        } else {
            d.told
                .iter()
                .find(|(caption, rect, _)| {
                    caption == name
                        && rect.width() <= 60.
                        && rect.width() >= 43.5
                        && rect.height() >= 43.5
                })
                .unwrap_or_else(|| {
                    panic!(
                        "Missing touch button {name}: {:?}",
                        d.told
                            .iter()
                            .filter(|(label, _, _)| label == name)
                            .collect::<Vec<_>>()
                    )
                })
                .1
        };
        assert!(
            egui::Rect::from_min_size(Pos2::ZERO, d.size)
                .expand(1.)
                .contains_rect(rect),
            "{name} {rect:?} outside {:?}",
            d.size
        );
    };
    for name in ["Move Up", "Move Down", "Delete", "Close"] {
        on_screen(&d, name);
    }
    d.tap("Open Picture");
    d.tap("Move Up");
    assert!(d.rect("Open Picture").top() < d.rect("New").top());
    d.size = vec2(640., 320.);
    d.settle(15);
    for name in ["Move Up", "Move Down", "Delete", "Close"] {
        on_screen(&d, name);
    }
    d.tap("Move Down");
    assert!(d.rect("Open Picture").top() > d.rect("New").top());
}
