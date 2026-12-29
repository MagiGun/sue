//! Exercise the physical key that winit delivers to the native activity.
use super::*;
use egui::{Event, Key, Modifiers};
use sue_platform::OsFamily;

fn press(d: &mut TouchDriver) {
    let back = |pressed| Event::Key {
        key: Key::BrowserBack,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    d.step(vec![back(true), back(false)]);
    d.settle(6);
}

#[test]
fn system_back_closes_one_surface_before_changing_the_launcher_tab() {
    let mut d = TouchDriver::launcher("back-start", "phone", "simple", vec2(390., 844.));
    d.runtime.engine.os = OsFamily::Android;
    d.runtime.request(ShellRequest::Hub, &mut NoTextures, d.now);
    d.settle(6);
    let home = |d: &TouchDriver| !d.runtime.shell.start_templates().is_empty();
    d.tap("More");
    assert!(!home(&d));
    d.runtime.shell.open_about();
    d.settle(6);
    assert!(d.runtime.shell.about_open());
    press(&mut d);
    assert!(!d.runtime.shell.about_open());
    assert!(!home(&d), "About consumed Back");
    press(&mut d);
    assert!(home(&d));
    d.tap("Projects");
    d.runtime.shell.open_palette();
    d.settle(6);
    assert!(d.runtime.shell.palette_open());
    press(&mut d);
    assert!(!d.runtime.shell.palette_open());
    assert!(!home(&d), "the palette consumed Back");
    press(&mut d);
    assert!(home(&d));
    assert!(!d.runtime.wants_exit());
}

#[test]
fn system_back_clears_a_project_search_before_leaving_projects() {
    let mut d = TouchDriver::launcher("back-search", "tablet", "studio", vec2(768., 1024.));
    d.runtime.engine.os = OsFamily::Android;
    std::fs::create_dir_all(&d.root).unwrap();
    let path = d.root.join("Cedar.png");
    std::fs::write(&path, sue_io::encode_png_rgba(4, 4, &[210; 64]).unwrap()).unwrap();
    d.runtime.request(
        ShellRequest::Remember {
            path: path.clone(),
            saved: true,
        },
        &mut NoTextures,
        d.now,
    );
    d.runtime.request(ShellRequest::Hub, &mut NoTextures, d.now);
    d.settle(6);
    d.tap("Projects");
    let recent = sue_wm::HubRow::Open(path);
    assert!(hub_row(&d.runtime, &recent).is_some());
    let search = d.runtime.shell.start_search().unwrap().center();
    d.finger(5, search, search);
    d.step(vec![Event::Text("nothing-matches-this".into())]);
    d.settle(5);
    assert!(hub_row(&d.runtime, &recent).is_none());
    press(&mut d);
    assert!(!d.ctx.text_edit_focused());
    assert!(hub_row(&d.runtime, &recent).is_some());
    assert!(d.runtime.shell.start_templates().is_empty());
    press(&mut d);
    assert!(!d.runtime.shell.start_templates().is_empty());
    assert!(!d.runtime.wants_exit());
}

#[test]
fn system_back_dismisses_more_and_new_canvas_then_preserves_the_drawing() {
    let mut d = TouchDriver::new("back-sheet", "phone", "simple", vec2(390., 844.));
    d.runtime.engine.os = OsFamily::Android;
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let current = |d: &TouchDriver| d.runtime.applets.get(&paint).unwrap().focus().unwrap();
    let picture = current(&d);
    let before = layer_bytes(&d.runtime);
    let text = |key: &str| sue_lang::text("paint", key);
    d.tap(&text("simple-more"));
    assert!(d.find(&text("simple-to-studio")).is_some());
    press(&mut d);
    assert!(d.find(&text("simple-to-studio")).is_none());
    assert_eq!(d.runtime.shell.page(), Some(&paint));
    d.tap(&text("simple-more"));
    d.tap(&text("start-new-canvas"));
    assert!(d.find(&text("mobile-create")).is_some());
    press(&mut d);
    assert!(d.find(&text("mobile-create")).is_none());
    assert_eq!(d.runtime.shell.page(), Some(&paint));
    press(&mut d);
    assert!(d.runtime.shell.hub_open());
    assert!(!d.runtime.wants_exit());
    d.tap("Draw");
    assert_eq!(current(&d), picture);
    assert_eq!(layer_bytes(&d.runtime), before);
}

#[test]
fn system_back_from_home_asks_before_quitting_and_back_cancels_the_question() {
    let mut d = TouchDriver::new("back-quit", "phone", "studio", vec2(390., 844.));
    d.runtime.engine.os = OsFamily::Android;
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let mid = paint_middle(&d.runtime);
    d.finger(23, mid, mid + vec2(52., 12.));
    let bytes = layer_bytes(&d.runtime);
    let dirty = |d: &TouchDriver| {
        d.runtime
            .applets
            .get(&paint)
            .unwrap()
            .unsaved(&d.runtime.engine.world.arena)
    };
    assert_eq!(dirty(&d).len(), 1);
    // Headless shutdown normally bypasses the interactive question.
    // Test only that path, without enabling native pickers or autosave.
    d.runtime.interactive = true;
    press(&mut d);
    assert!(d.runtime.shell.hub_open());
    assert!(!d.runtime.shell.quitting() && !d.runtime.wants_exit());
    press(&mut d);
    assert!(d.runtime.shell.quitting());
    assert!(!d.runtime.wants_exit());
    press(&mut d);
    assert!(!d.runtime.shell.quitting() && !d.runtime.wants_exit());
    assert_eq!(dirty(&d).len(), 1);
    d.tap("Draw");
    assert_eq!(layer_bytes(&d.runtime), bytes);
}

#[test]
fn system_back_ignores_a_held_finger_but_works_after_a_cancelled_edge_swipe() {
    let mut d = TouchDriver::launcher("back-cancel", "phone", "simple", vec2(390., 844.));
    d.runtime.engine.os = OsFamily::Android;
    d.runtime.request(ShellRequest::Hub, &mut NoTextures, d.now);
    d.settle(6);
    d.tap("Projects");
    let point = pos2(3., 484.);
    d.step(touch_down(99, point, None));
    press(&mut d);
    assert!(d.runtime.shell.start_templates().is_empty());
    d.step(vec![
        touch(99, egui::TouchPhase::Cancel, point, None),
        Event::PointerGone,
    ]);
    press(&mut d);
    assert!(!d.runtime.shell.start_templates().is_empty());
    assert!(!d.runtime.wants_exit());
}
