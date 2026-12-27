//! The shell's polish left by Phase 3 (P4-19): notices that stay few,
//! never cover a modal dialog and keep to a small band on a phone.

use super::*;

/// One frame `seconds` after the last one, with no input.
fn later(runtime: &mut Runtime, ctx: &egui::Context, size: egui::Vec2, seconds: f64) {
    let time = ctx.input(|input| input.time) + seconds;
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)),
        time: Some(time),
        ..egui::RawInput::default()
    };
    ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, Instant::now()))
        .drop_without_applying_deltas();
}

#[test]
fn notices_stay_few_and_a_newer_one_sends_the_oldest_away() {
    let (mut runtime, root) = runtime("polish-few");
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
    for n in 0..5 {
        runtime.shell.notify(format!("Notice {n}"), false);
    }
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 3, "the newest three show");
    let area = runtime.shell.notices_area().expect("they show");
    let page = runtime.shell.page_rect();
    assert!(page.contains_rect(area));
    assert!(
        area.height() < page.height() / 2.0,
        "the stack keeps to the bottom: {area:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn notices_never_cover_a_modal_dialog_and_wait_for_it_to_close() {
    let (mut runtime, root) = runtime("polish-modal");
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
    runtime.request(ShellRequest::OpenSettings(None), &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    let modal = ctx
        .memory(|memory| memory.top_modal_layer())
        .expect("Settings is a modal dialog");
    runtime.shell.notify("Saved", false);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    let layer = runtime.shell.notices_layer().expect("the notice is drawn");
    assert!(
        layer.order < modal.order,
        "the notice ({layer:?}) is under the dialog ({modal:?})"
    );
    // Long past a notice's time, it is still there: its clock stands
    // while the dialog is open.
    for _ in 0..3 {
        later(&mut runtime, &ctx, size, 5.0);
    }
    assert_eq!(runtime.shell.notices(), 1, "it waits");
    // The dialog closes: the notice comes over everything again.
    runtime.shell.dismiss_overlays();
    runtime.shell.close_window();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.window(), None);
    assert_eq!(
        runtime.shell.notices_layer().map(|layer| layer.order),
        Some(egui::Order::Foreground)
    );
    assert_eq!(runtime.shell.notices(), 1);
    for _ in 0..3 {
        later(&mut runtime, &ctx, size, 5.0);
    }
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 0, "then it leaves on its time");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn on_a_phone_one_notice_shows_in_a_small_band() {
    let (mut runtime, root) = runtime("polish-phone");
    runtime
        .engine
        .world
        .rice
        .set(
            "display.show_notifications",
            sue_rice::RiceValue::Bool(true),
        )
        .unwrap();
    runtime
        .engine
        .world
        .rice
        .set(
            sue_wm::INTERFACE_KEY,
            sue_rice::RiceValue::Text("phone".to_owned()),
        )
        .unwrap();
    let ctx = egui::Context::default();
    let phone = vec2(430.0, 932.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, phone, start, |_| Vec::new());
    for text in [
        "Sue uses the Tablet interface",
        "Sue uses the Desktop interface",
        "Saved Picture.png",
        "no.such.command is not available",
    ] {
        runtime.shell.notify(text, false);
    }
    frames(&mut runtime, &ctx, phone, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 1, "only the newest shows");
    let area = runtime.shell.notices_area().expect("it shows");
    let page = runtime.shell.page_rect();
    assert!(
        area.height() < page.height() / 5.0,
        "a small band: {area:?} of {page:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
