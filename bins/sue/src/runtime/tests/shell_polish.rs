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
fn notices_stay_few_and_the_older_ones_fold_behind_the_newest() {
    let (mut runtime, root) = runtime("polish-few");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    for n in 0..5 {
        runtime.shell.notify(format!("Notice {n}"), false);
    }
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(runtime.shell.notices(), 5, "none is lost");
    assert_eq!(runtime.shell.notices_folded(), 2, "three show");
    let area = runtime.shell.notices_area().expect("they show");
    let page = runtime.shell.page_rect();
    assert!(page.contains_rect(area));
    assert!(
        area.height() < page.height() / 2.0,
        "the stack keeps to the bottom: {area:?}"
    );
    // Its button unfolds them all.
    let more = runtime.shell.notices_fold_rect().expect("2 more");
    frames(&mut runtime, &ctx, size, start, click_at(more.center()));
    assert_eq!(runtime.shell.notices_folded(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn notices_never_cover_a_modal_dialog_and_wait_for_it_to_close() {
    let (mut runtime, root) = runtime("polish-modal");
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
    assert_eq!(runtime.shell.notices(), 4);
    assert_eq!(runtime.shell.notices_folded(), 3, "only the newest shows");
    let area = runtime.shell.notices_area().expect("it shows");
    let page = runtime.shell.page_rect();
    assert!(
        area.height() < page.height() / 5.0,
        "a small band: {area:?} of {page:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
