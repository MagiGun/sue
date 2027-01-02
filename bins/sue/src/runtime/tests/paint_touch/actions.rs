//! Run complete touch + pointer sequences against the painted buttons.
//! A tap may open an editor, but it must never start a stroke, change
//! the zoom or commit the edit before OK.

use super::*;

fn view(d: &TouchDriver) -> egui::Rect {
    d.ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .unwrap()
        .rect
}

fn command(d: &mut TouchDriver, name: &str) {
    d.runtime.request(
        ShellRequest::AppletCommand {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            command: name.to_owned(),
        },
        &mut NoTextures,
        d.now,
    );
    d.settle(4);
}

fn locate(d: &TouchDriver, name: &str) -> egui::Rect {
    let shown = sue_paint::shown_buttons(&d.ctx);
    let rect = shown
        .iter()
        .find(|(id, _)| id == name)
        .unwrap_or_else(|| panic!("missing {name} among {shown:?}"))
        .1;
    assert!(
        egui::Rect::from_min_size(Pos2::ZERO, d.size)
            .expand(0.5)
            .contains_rect(rect),
        "{name}: {rect:?}"
    );
    if !name.starts_with("menu.") {
        assert!(
            rect.width() >= 43.5 && rect.height() >= 43.5,
            "{name} too small: {rect:?}"
        );
        assert!(
            rect.top() >= view(d).bottom() && !rect.intersects(view(d)),
            "button {name} at {rect:?} must sit below canvas {:?}",
            view(d)
        );
    }
    rect
}

fn press(d: &mut TouchDriver, at: Pos2) {
    d.step(touch_down(14, at, None));
    d.step(touch_up(14, at));
    d.settle(5);
}

fn tap(d: &mut TouchDriver, name: &str) {
    let at = locate(d, name).center();
    press(d, at);
}

fn close(d: &mut TouchDriver) {
    let at = d.rect(&sue_lang::text("wm", "dialog-close")).center();
    press(d, at);
    d.settle(6);
}

fn image(d: &mut TouchDriver) {
    let path = d.root.join("carp.png");
    let pixels = [255_u8, 95, 60, 255].repeat(32 * 19);
    let png = sue_io::encode_png_rgba(32, 19, &pixels).unwrap();
    sue_platform::fs::write_new(&path, &png).unwrap();
    let before = layer_count(&d.runtime);
    d.runtime.request(
        ShellRequest::Picked {
            pick: sue_wm::FilePick::open(
                Some(AppletId::new(sue_paint::ID).unwrap()),
                "place-image",
                "Place Image",
            ),
            path,
        },
        &mut NoTextures,
        d.now,
    );
    d.settle(8);
    assert_eq!(layer_count(&d.runtime), before + 1);
}

#[test]
fn mobile_sheet_text_launcher_owns_the_strip_until_the_edit_ends() {
    for mode in ["simple", "studio"] {
        let mut d = TouchDriver::new(
            &format!("text-launcher-{mode}"),
            "phone",
            mode,
            vec2(320., 568.),
        );
        let blank = layer_bytes(&d.runtime);
        let count = layer_count(&d.runtime);
        command(&mut d, "select.all");
        command(&mut d, "tool.pick.text");
        let start = d.runtime.engine.history.depth();
        let at = view(&d).center();
        press(&mut d, at);
        d.step(vec![egui::Event::Text("One".into())]);
        d.settle(4);
        for size in [vec2(320., 568.), vec2(640., 320.), vec2(390., 844.)] {
            d.size = size;
            d.settle(6);
            let detail = locate(&d, "launcher.text.detail");
            let ok = locate(&d, "launcher.text.ok");
            let cancel = locate(&d, "launcher.text.cancel");
            assert!(detail.right() <= ok.left() && ok.right() <= cancel.left());
            assert!(
                !sue_paint::shown_buttons(&d.ctx)
                    .iter()
                    .any(|(id, _)| id == "select.none")
            );
            assert_eq!(layer_count(&d.runtime), count);
        }
        tap(&mut d, "launcher.text.detail");
        assert!(sue_paint::palette_place(&d.ctx, "sub_tool_detail").is_some());
        assert!(!d.ctx.text_edit_focused());
        close(&mut d);
        assert!(d.ctx.text_edit_focused());
        tap(&mut d, "launcher.text.cancel");
        assert_eq!(layer_bytes(&d.runtime), blank);
        assert_eq!(layer_count(&d.runtime), count);
        assert_eq!(d.runtime.engine.history.depth(), start);
        // The selection and its actions return without another command.
        tap(&mut d, "select.none");
        let start = d.runtime.engine.history.depth();
        let at = view(&d).center();
        press(&mut d, at);
        d.step(vec![egui::Event::Text("Two".into())]);
        d.settle(4);
        tap(&mut d, "launcher.text.ok");
        assert_eq!(layer_count(&d.runtime), count + 1);
        assert_eq!(d.runtime.engine.history.depth(), start + 1);
        command(&mut d, "edit.undo");
        assert_eq!(layer_count(&d.runtime), count);
        assert_eq!(layer_bytes(&d.runtime), blank);
    }
}

#[test]
fn mobile_sheet_context_actions_stay_outside_canvas_through_rotation() {
    for mode in ["simple", "studio"] {
        let mut d = TouchDriver::new(
            &format!("action-bar-{mode}"),
            "phone",
            mode,
            vec2(320., 568.),
        );
        let whole = view(&d);
        let blank = layer_bytes(&d.runtime);
        let count = layer_count(&d.runtime);
        command(&mut d, "select.all");
        assert!(view(&d).height() < whole.height());
        let history = d.runtime.engine.history.depth();
        for size in [vec2(320., 568.), vec2(640., 320.), vec2(390., 844.)] {
            d.size = size;
            d.settle(6);
            let current = view(&d);
            let shown = sue_paint::shown_buttons(&d.ctx);
            let mut last = 0.;
            for (name, _) in &shown {
                if name.starts_with("mark.") {
                    continue;
                }
                let hit = locate(&d, name);
                assert!(hit.left() >= last - 0.5, "{shown:?}");
                last = hit.right();
            }
            tap(&mut d, "launcher.more");
            d.settle(5);
            locate(&d, "menu.launcher.settings");
            close(&mut d);
            assert_eq!(view(&d), current);
            assert_eq!(layer_bytes(&d.runtime), blank);
            assert_eq!(d.runtime.engine.history.depth(), history);
            assert_eq!(layer_count(&d.runtime), count);
        }
        tap(&mut d, "select.none");
        assert!(
            sue_paint::shown_buttons(&d.ctx)
                .iter()
                .all(|(id, _)| id != "select.none")
        );
        assert_eq!(layer_bytes(&d.runtime), blank);
    }
}

#[test]
fn mobile_sheet_launcher_customize_and_cancel_leave_artwork_untouched() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut d = TouchDriver::new("action-settings", "phone", "studio", vec2(320., 568.));
    command(&mut d, "select.all");
    let blank = layer_bytes(&d.runtime);
    let history = d.runtime.engine.history.depth();
    tap(&mut d, "launcher.more");
    d.settle(8);
    tap(&mut d, "menu.launcher.settings");
    d.settle(9);
    let name = |k| sue_lang::text("paint", k);
    d.tap(&name("launcher-to-add"));
    d.rect(&name("add-a-command"));
    d.size = vec2(640., 320.);
    d.settle(7);
    d.tap(&name("launcher-on-it"));
    close(&mut d);
    tap(&mut d, "select.none");
    assert_eq!(layer_bytes(&d.runtime), blank);
    assert!(d.runtime.engine.history.depth() <= history + 1);
}

#[test]
fn mobile_sheet_placed_layer_repeated_taps_rotate_and_cancel_are_safe() {
    for (mode, action) in [
        ("simple", "launcher.place.fit"),
        ("studio", "launcher.place.mesh"),
        ("studio", "launcher.place.pins"),
    ] {
        let mut d = TouchDriver::new(&format!("action-{action}"), "phone", mode, vec2(320., 568.));
        image(&mut d);
        let original = layer_bytes(&d.runtime);
        let depth = d.runtime.engine.history.depth();
        let view_placed = view(&d);
        tap(&mut d, action);
        assert_eq!(view(&d), view_placed);
        for size in [vec2(320., 568.), vec2(640., 320.), vec2(390., 844.)] {
            d.size = size;
            d.settle(7);
            let apply = locate(&d, "launcher.transform.ok");
            let keys = locate(&d, "launcher.transform.settings");
            let whole = view(&d);
            press(&mut d, keys.center());
            d.settle(8);
            let preview = view(&d);
            assert!(preview.width() >= 92. && preview.height() >= 92.);
            assert!(
                preview.area() < whole.area(),
                "preview {preview:?} and {whole:?}"
            );
            let close_at = d.rect(&sue_lang::text("wm", "dialog-close"));
            assert!(!preview.intersects(close_at), "sheet covers live edit");
            close(&mut d);
            assert_eq!(view(&d), whole);
            assert_eq!(locate(&d, "launcher.transform.ok"), apply);
            assert_eq!(locate(&d, "launcher.transform.settings"), keys);
        }
        tap(&mut d, "launcher.transform.cancel");
        assert_eq!(d.runtime.engine.history.depth(), depth);
        assert_eq!(layer_bytes(&d.runtime), original);
        assert!(
            sue_paint::shown_buttons(&d.ctx)
                .iter()
                .all(|(id, _)| !id.starts_with("launcher."))
        );
    }
}

#[test]
fn mobile_sheet_key_strip_is_docked_and_releases_latched_keys() {
    let mut d = TouchDriver::new("action-keys", "phone", "studio", vec2(320., 568.));
    let name = |k| sue_lang::text("paint", k);
    let blank = layer_bytes(&d.runtime);
    let canvas = view(&d);
    let keyboard = d.rect(&name("edge-key-bar"));
    assert!(!keyboard.intersects(canvas));
    press(&mut d, keyboard.center());
    let smaller = view(&d);
    assert!(smaller.height() < canvas.height() && smaller.width() == canvas.width());
    for label in (1..=7).map(|index| format!("T{index}")).chain(
        ["shift", "ctrl", "alt", "space", "esc"]
            .map(|key| sue_lang::text("paint", &format!("studio-key-{key}"))),
    ) {
        let r = d.rect(&label);
        assert!(
            r.width() >= 43.5 && r.height() >= 43.5 && !r.intersects(smaller),
            "{label}:{r:?}"
        );
    }
    d.tap(&name("studio-key-shift"));
    assert_eq!(d.on(&name("studio-key-shift")), Some(true));
    d.tap(&name("edge-key-bar-hide"));
    assert_eq!(view(&d), canvas);
    press(&mut d, keyboard.center());
    assert_eq!(d.on(&name("studio-key-shift")), Some(false));
    d.tap("T3");
    assert!(
        d.find("T3").is_none(),
        "a temporary key strip closes after a shortcut"
    );
    tap(&mut d, "select.none");
    assert_eq!(view(&d), canvas);
    assert_eq!(layer_bytes(&d.runtime), blank);
}

#[test]
fn mobile_sheet_done_applies_once_and_undo_brings_back_the_import() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut d = TouchDriver::new("action-done", "phone", "studio", vec2(390., 844.));
    image(&mut d);
    let before = layer_bytes(&d.runtime);
    let depth = d.runtime.engine.history.depth();
    tap(&mut d, "launcher.place.fit");
    tap(&mut d, "launcher.transform.settings");
    d.settle(8);
    let name = sue_lang::text("paint", "done");
    for size in [vec2(320., 568.), vec2(640., 320.)] {
        d.size = size;
        d.settle(8);
        let yes = d.rect(&name);
        assert!(yes.height() >= 43.5 && yes.bottom() <= size.y);
        assert!(!view(&d).intersects(yes));
    }
    let at = d.rect(&name).center();
    press(&mut d, at);
    d.settle(8);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    assert_ne!(layer_bytes(&d.runtime), before);
    assert!(d.find(&name).is_none());
    command(&mut d, "edit.undo");
    assert_eq!(layer_bytes(&d.runtime), before);
}

#[test]
fn mobile_sheet_3d_camera_buttons_fit_and_take_drags_without_moving_the_model() {
    use sue_paint::three::{self, Placement, View3D};

    for (interface, mode, portrait, landscape) in [
        ("phone", "simple", vec2(320., 568.), vec2(640., 320.)),
        ("phone", "studio", vec2(320., 568.), vec2(640., 320.)),
        ("tablet", "studio", vec2(768., 1024.), vec2(1024., 768.)),
    ] {
        let mut d = TouchDriver::new(
            &format!("camera-{interface}-{mode}"),
            interface,
            mode,
            portrait,
        );
        if interface == "tablet" {
            let path = d.root.join("Static.gltf");
            let model = sue_paint::model3d::sample::painted_gltf(false);
            sue_platform::fs::write_new(&path, &model).unwrap();
            d.runtime.request(
                ShellRequest::Picked {
                    pick: sue_wm::FilePick::open(
                        Some(AppletId::new(sue_paint::ID).unwrap()),
                        "model3d",
                        "Import 3D",
                    ),
                    path,
                },
                &mut NoTextures,
                d.now,
            );
        } else {
            command(&mut d, "layer.new.3d");
            d.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
        }
        d.settle(8);
        let arena = &d.runtime.engine.world.arena;
        let layer = arena
            .iter()
            .find(|(_, e)| three::is_3d(arena, e.id()))
            .expect("3D shape or static model")
            .1
            .id();
        let model = three::model_of(arena, layer).unwrap();
        let place = Placement::of(arena.get_by_id(model).unwrap());
        let camera =
            |d: &TouchDriver| View3D::of(d.runtime.engine.world.arena.get_by_id(layer).unwrap());
        let home = camera(&d);
        let depth = d.runtime.engine.history.depth();
        for size in [landscape, portrait] {
            d.size = size;
            d.settle(6);
            let mut right = 0.;
            for name in ["orbit", "pan", "dolly", "camera-reset"] {
                let hit = locate(&d, &format!("launcher.figure.{name}"));
                assert!(hit.left() >= right - 0.5);
                right = hit.right();
            }
            assert!(
                sue_paint::shown_buttons(&d.ctx)
                    .iter()
                    .any(|(id, _)| id == "edit.transform.scale" || id == "launcher.more"),
                "object commands remain available"
            );
        }
        tap(&mut d, "launcher.figure.pan");
        assert_eq!(camera(&d), home);
        assert_eq!(d.runtime.engine.history.depth(), depth);
        let at = view(&d).center();
        d.finger(15, at, at + vec2(25., 10.));
        let moved = camera(&d);
        assert_ne!(moved.pan, home.pan);
        assert_eq!(moved.yaw, home.yaw);
        let from = locate(&d, "launcher.figure.orbit").center();
        d.finger(16, from, from + vec2(32., -47.));
        let turned = camera(&d);
        assert_ne!(turned.yaw, home.yaw);
        assert_eq!(turned.pan, moved.pan);
        let from = locate(&d, "launcher.figure.dolly").center();
        d.finger(17, from, from - vec2(0., 56.));
        let zoomed = camera(&d);
        assert!(zoomed.distance < turned.distance);
        assert_eq!(zoomed.pan, moved.pan);
        assert_eq!(zoomed.yaw, turned.yaw);
        tap(&mut d, "launcher.figure.camera-reset");
        assert_eq!(camera(&d), home);
        assert_eq!(d.runtime.engine.history.depth(), depth + 4);
        assert_eq!(
            Placement::of(d.runtime.engine.world.arena.get_by_id(model).unwrap()),
            place
        );
        command(&mut d, "edit.undo");
        assert_eq!(camera(&d), zoomed);
        command(&mut d, "layer.toggle.lock");
        assert!(
            sue_paint::shown_buttons(&d.ctx)
                .iter()
                .all(|(name, _)| !name.starts_with("launcher.figure."))
        );
    }
}

#[test]
fn mobile_sheet_3d_camera_cancel_discards_preview_before_the_next_pen_release() {
    use egui::{Event, TouchPhase};
    let mut d = TouchDriver::new("camera-cancel", "phone", "studio", vec2(390., 844.));
    command(&mut d, "layer.new.3d");
    d.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    d.settle(8);
    let bytes = |d: &TouchDriver| {
        let mut writer = sue_core::codec::Writer::new();
        d.runtime.engine.world.arena.encode(&mut writer);
        writer.into_bytes()
    };
    let saved = bytes(&d);
    let depth = d.runtime.engine.history.depth();
    for (id, handle) in [
        (201, "orbit"),
        (202, "pan"),
        (203, "dolly"),
        (204, "orbit"),
        (205, "pan"),
    ] {
        let from = locate(&d, &format!("launcher.figure.{handle}")).center();
        let to = from + vec2(28., -60.);
        if id == 202 {
            // Some hosts deliver only a primary pointer.
            d.step(vec![Event::PointerMoved(from), button(from, true)]);
            d.step(vec![Event::PointerMoved(to)]);
        } else {
            d.step(touch_down(id, from, None));
            d.step(touch_move(id, to, None));
        }
        assert!(d.runtime.applets.holds_preview(), "{handle} must be live");
        assert!(bytes(&d) != saved);
        match id {
            201 => d.step(vec![
                touch(id, TouchPhase::Cancel, to, None),
                Event::PointerGone,
            ]),
            202 => d.step(vec![Event::PointerGone]),
            203 => d.step(vec![
                touch(id, TouchPhase::Cancel, to, None),
                button(to, false),
            ]),
            204 => {
                d.step(vec![Event::WindowFocused(false)]);
                d.step(vec![Event::WindowFocused(true)]);
            }
            _ => {
                d.size = vec2(844., 390.);
                d.settle(4);
            }
        }
        assert!(!d.runtime.applets.holds_preview(), "lost {handle} contact");
        assert!(bytes(&d) == saved);
        let pen = view(&d).center();
        d.step(vec![Event::PointerMoved(pen), button(pen, false)]);
        if id >= 204 {
            d.step(vec![touch(id, TouchPhase::End, to, None)]);
        }
        d.settle(4);
        assert_eq!(d.runtime.engine.history.depth(), depth);
        assert!(bytes(&d) == saved);
    }
    // An unrelated cancellation leaves a live handle alone. A normal
    // lift followed by PointerGone commits the movement exactly once.
    let from = locate(&d, "launcher.figure.orbit").center();
    let to = from + vec2(30., -52.);
    d.step(touch_down(206, from, None));
    d.step(touch_move(206, to, None));
    d.step(vec![
        touch(207, TouchPhase::Start, from, None),
        touch(207, TouchPhase::Cancel, from, None),
    ]);
    assert!(d.runtime.applets.holds_preview());
    let mut lift = touch_up(206, to);
    lift.push(Event::PointerGone);
    d.step(lift);
    d.settle(4);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    assert!(bytes(&d) != saved);
    command(&mut d, "edit.undo");
    assert!(bytes(&d) == saved);
}

#[test]
fn mobile_sheet_figure_controls_do_not_feed_the_pose_or_camera() {
    let mut d = TouchDriver::new("phone-figure", "phone", "studio", vec2(390., 844.));
    let bytes = |d: &TouchDriver| {
        let mut writer = sue_core::codec::Writer::new();
        d.runtime.engine.world.arena.encode(&mut writer);
        writer.into_bytes()
    };
    command(&mut d, "layer.new.figure");
    d.settle(8);
    let original = bytes(&d);
    let depth = d.runtime.engine.history.depth();
    for size in [vec2(390., 844.), vec2(640., 320.), vec2(320., 568.)] {
        d.size = size;
        d.settle(6);
        let viewport = view(&d);
        tap(&mut d, "launcher.figure.camera");
        tap(&mut d, "launcher.figure.pan");
        tap(&mut d, "launcher.figure.orbit");
        tap(&mut d, "launcher.figure.pose");
        assert_eq!(view(&d), viewport);
        assert!(bytes(&d) == original);
        assert_eq!(d.runtime.engine.history.depth(), depth);
    }
    d.size = vec2(390., 844.);
    d.settle(7);
    tap(&mut d, "launcher.figure.library");
    d.settle(6);
    // The title is painted text. The interactive cards and sliders
    // have individual accessibility nodes and must be reachable.
    assert!(d.find("Strength").is_some(), "{:?}", d.told);
    let run = d.rect("Run");
    assert!(run.bottom() < d.rect("Cancel").top(), "{:?}", d.told);
    press(&mut d, run.center());
    d.settle(4);
    assert!(bytes(&d) == original);
    assert_eq!(d.runtime.engine.history.depth(), depth);
    d.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    d.settle(8);
    locate(&d, "launcher.figure.pose");
    assert!(bytes(&d) == original);
    // A real finger on the wrist picks it without moving the arm.
    let hand = sue_paint::shown_buttons(&d.ctx)
        .into_iter()
        .find(|(name, _)| name == "mark.figure.left-hand")
        .expect("wrist")
        .1
        .center();
    press(&mut d, hand);
    tap(&mut d, "launcher.figure.pin");
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    command(&mut d, "edit.undo");
    assert!(bytes(&d) == original);
}
