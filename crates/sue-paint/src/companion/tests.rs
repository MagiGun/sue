use super::*;

#[test]
fn companion_only_accepts_remote_buttons_and_six_digit_rgb() {
    for text in [
        "",
        "app.exit",
        "file.save",
        "open",
        "edit.undo",
        "Undo",
        "undo ",
        "copy",
        "color=#888",
        "color=#ff00ffee",
        "color=#abefä",
        "color=#gg0000",
        "undo\nredo",
    ] {
        assert_eq!(parse(text), None, "{text}");
    }
    assert_eq!(parse("color=#2C004d"), Some(Press::Color([44, 0, 77])));
    let markup = session::page();
    for action in [
        "pen",
        "pencil",
        "brush",
        "eraser",
        "fill",
        "blend",
        "undo",
        "redo",
        "size_up",
        "size_down",
        "fit",
        "zoom_in",
        "zoom_out",
        "flip",
        "previous",
        "next",
        "play",
    ] {
        let press = parse(action).unwrap();
        assert!(markup.contains(&format!("\"{action}\"")), "{action}");
        if let Press::Command(command) = press {
            assert!(crate::registry().label(command).is_some(), "{command}");
        }
    }
}

#[test]
fn companion_uses_the_local_tools_without_editing_the_document() {
    crate::canvas::with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let before = cx.history.len();
        paint.transparent = true;
        for (word, tool) in [
            ("pencil", Tool::Pencil),
            ("brush", Tool::Brush),
            ("eraser", Tool::Eraser),
            ("fill", Tool::Fill),
            ("blend", Tool::Blend),
            ("pen", Tool::Pen),
        ] {
            paint.pad_press(parse(word).unwrap(), cx);
            assert_eq!(paint.toolbox.tool(), tool);
        }
        paint.pad_press(parse("color=#249163").unwrap(), cx);
        assert_eq!(paint.drawing_color(), [36, 145, 99]);
        assert!(!paint.transparent);
        assert_eq!(cx.history.len(), before);
        paint.run("window.companion", cx);
        assert!(matches!(paint.dialog, Some(Dialog::Companion)));
        assert!(paint.companion.host.is_none());
        paint.companion_dismiss();
        assert_eq!(paint.companion.bound, None);
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn companion_close_releases_unapproved_invitation() {
    crate::canvas::with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, _, _| {
        paint.companion_open();
        let host = Host::start(Ipv4Addr::LOCALHOST, &session::page()).unwrap();
        let url = host.url();
        assert!(!url.contains(&format!("#{}", host.code())));
        paint.companion.host = Some(host);
        paint.companion_dismiss();
        assert!(paint.companion.host.is_none());
    });
}

#[test]
fn companion_gates_phone_new_canvas_touch_menu_and_shell_modal() {
    let mut paint = SuePaint {
        ready: true,
        ..Default::default()
    };
    paint.companion.choices.push(Ipv4Addr::LOCALHOST);
    let context = egui::Context::default();
    context
        .run_ui(Default::default(), |ui| {
            assert!(paint.companion_available(ui));
            paint.new_canvas.category = Some(0);
            assert!(!paint.companion_available(ui));
            paint.new_canvas.category = None;
            paint.touches.push((0, egui::Pos2::ZERO));
            assert!(!paint.companion_available(ui));
            paint.touches.clear();
            paint.menubar.open_dropdown();
            assert!(!paint.companion_available(ui));
            paint.menubar.close();
            assert!(paint.companion_available(ui));
            ui.ctx()
                .memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
        })
        .drop_without_applying_deltas();
    context
        .run_ui(Default::default(), |ui| {
            assert!(!paint.companion_available(ui));
        })
        .drop_without_applying_deltas();
}

#[test]
fn companion_respects_mixed_slots_and_locked_brushes() {
    crate::canvas::with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let before = cx.history.len();
        paint.toolbox.pick(Tool::Pen);
        let pen = paint.toolbox.current_slot();
        paint.toolbox.pick(Tool::Eraser);
        let eraser = paint.toolbox.current_slot();
        assert!(paint.toolbox.move_sub(eraser, 0, pen, 0, 0));
        paint.toolbox.pick(Tool::Pen);
        paint.toolbox.pick_sub(Tool::Pen, 0);
        assert_eq!(paint.toolbox.tool(), Tool::Eraser);
        paint.pad_press(Press::Pick(Tool::Pen), cx);
        assert_eq!(paint.toolbox.tool(), Tool::Pen);
        paint.toolbox.lock_settings(true);
        let first = paint.toolbox.current().clone();
        for cmd in ["size_up", "size_down"] {
            paint.pad_press(parse(cmd).unwrap(), cx);
            assert_eq!(paint.toolbox.current(), &first);
        }
        paint.toolbox.lock_settings(false);
        paint.pad_press(parse("size_up").unwrap(), cx);
        assert!(paint.toolbox.current().tip.size > first.tip.size);
        assert_eq!(cx.history.len(), before);
    });
}
