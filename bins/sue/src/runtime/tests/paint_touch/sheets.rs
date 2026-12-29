//! Live touch sheets at phone and tablet sizes. Find controls from the
//! actual accessibility tree, including after rotating with a sheet open.

use super::*;

fn hit(driver: &TouchDriver, key: &str) -> egui::Rect {
    let name = sue_lang::text("paint", key);
    let rect = driver.rect(&name);
    let screen = egui::Rect::from_min_size(Pos2::ZERO, driver.size).expand(0.5);
    assert!(
        screen.contains_rect(rect),
        "{name} is on screen: {rect:?} in {screen:?}"
    );
    assert!(
        rect.width() >= 43.5 && rect.height() >= 43.5,
        "{name} is a finger-sized target: {rect:?}"
    );
    rect
}

fn tap(driver: &mut TouchDriver, key: &str) {
    hit(driver, key);
    driver.tap(&sue_lang::text("paint", key));
}

fn close(driver: &mut TouchDriver) {
    let name = sue_lang::text("wm", "dialog-close");
    let rect = driver.rect(&name);
    assert!(
        rect.width() >= 43.5 && rect.height() >= 43.5,
        "{name}: {rect:?}"
    );
    driver.tap(&name);
}

#[test]
fn mobile_sheet_small_pens_grid_and_brush_settings_are_tappable() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = TouchDriver::new("sheets-pens", "phone", "simple", vec2(320.0, 568.0));
    let layers = layer_count(&driver.runtime);
    driver.tap(&driver.paint_key(0));
    let pen = hit(&driver, "pen");
    let brush = hit(&driver, "brush");
    assert_eq!(pen.top(), brush.top(), "three tools fit the first row");
    assert!(pen.right() < brush.left());
    hit(&driver, "eraser");
    tap(&mut driver, "pen");
    driver.tap(&driver.paint_key(2));
    for key in [
        "phone-presets",
        "phone-settings",
        "phone-size",
        "phone-detail",
    ] {
        hit(&driver, key);
    }
    tap(&mut driver, "phone-settings");
    tap(&mut driver, "open-sub-tool-detail");
    hit(&driver, "phone-category");
    tap(&mut driver, "lock-sub-tool-settings");
    tap(&mut driver, "unlock-sub-tool-settings");
    tap(&mut driver, "phone-size");
    let size = driver.rect("Brush Size 5");
    assert!(size.width() >= 43.5 && size.height() >= 43.5, "{size:?}");
    driver.tap("Brush Size 5");
    close(&mut driver);
    assert!(
        driver
            .find(&sue_lang::text("paint", "phone-detail"))
            .is_none()
    );
    assert_eq!(layer_count(&driver.runtime), layers);
}

#[test]
fn mobile_sheet_landscape_layers_and_actions_survive_rotation() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = TouchDriver::new("sheets-layer", "phone", "studio", vec2(640.0, 320.0));
    let before = layer_count(&driver.runtime);
    driver.tap(&sue_lang::text("paint", "layers-3"));
    for key in [
        "phone-actions",
        "phone-properties",
        "phone-cels",
        "raster-layer-2",
        "search-layer",
    ] {
        hit(&driver, key);
    }
    tap(&mut driver, "duplicate-layer");
    assert_eq!(layer_count(&driver.runtime), before + 1);
    tap(&mut driver, "phone-actions");
    hit(&driver, "phone-move-up");
    hit(&driver, "phone-move-down");
    driver.size = vec2(320.0, 568.0);
    driver.settle(15);
    hit(&driver, "phone-actions");
    hit(&driver, "phone-move-down");
    close(&mut driver);
    assert!(
        driver
            .find(&sue_lang::text("paint", "phone-actions"))
            .is_none()
    );
    assert_eq!(layer_count(&driver.runtime), before + 1);
}

#[test]
fn mobile_sheet_menu_search_reaches_a_nested_command_once() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = TouchDriver::new("sheets-search", "phone", "studio", vec2(320.0, 568.0));
    let before = layer_count(&driver.runtime);
    driver.tap(&sue_lang::text("paint", "menus-2"));
    tap(&mut driver, "phone-search-menu");
    driver.step(vec![egui::Event::Text("duplicate layer".to_owned())]);
    driver.settle(5);
    tap(&mut driver, "duplicate-layer");
    assert_eq!(layer_count(&driver.runtime), before + 1);
    assert!(
        driver
            .find(&sue_lang::text("paint", "phone-search-menu"))
            .is_none()
    );
}

#[test]
fn mobile_sheet_color_pages_stay_in_bounds_on_tablets() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = TouchDriver::new("sheets-color", "tablet", "studio", vec2(820.0, 1180.0));
    driver.tap(&sue_lang::text("paint", "color-2"));
    for key in [
        "phone-wheel",
        "phone-sliders",
        "phone-swatches",
        "phone-mix",
        "phone-shades",
    ] {
        hit(&driver, key);
    }
    tap(&mut driver, "phone-swatches");
    hit(&driver, "color-set");
    driver.size = vec2(1180.0, 820.0);
    driver.settle(12);
    hit(&driver, "phone-swatches");
    tap(&mut driver, "phone-wheel");
    close(&mut driver);
    assert!(
        driver
            .find(&sue_lang::text("paint", "phone-swatches"))
            .is_none()
    );
}

#[test]
fn phone_studio_timeline_expands_and_returns_to_the_same_dock_after_rotation() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = TouchDriver::new("phone-timeline-dock", "phone", "studio", vec2(390., 844.));
    driver.runtime.request(
        ShellRequest::AppletCommand {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            command: "anim.timeline.new".to_owned(),
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(6);
    driver.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    driver.settle(12);
    let expand = sue_lang::text("paint", "timeline-expand");
    if driver.find(&expand).is_none() {
        tap(&mut driver, "timeline");
    }
    for size in [vec2(390., 844.), vec2(568., 320.), vec2(320., 568.)] {
        driver.size = size;
        driver.settle(10);
        let play = hit(&driver, "play-stop");
        assert!(play.left() >= 200. || play.top() >= 200., "{play:?}");
        tap(&mut driver, "go-to-next-frame");
        tap(&mut driver, "go-to-previous-frame");
        let before = hit(&driver, "timeline-expand");
        // The opening click must never paint a track twice across layers.
        tap(&mut driver, "timeline-expand");
        assert!(driver.find(&expand).is_none());
        hit(&driver, "play-stop");
        close(&mut driver);
        assert_eq!(hit(&driver, "timeline-expand"), before);
    }
    tap(&mut driver, "timeline");
    assert!(driver.find(&expand).is_none());
    assert!(driver.find(&sue_lang::text("paint", "play-stop")).is_none());
}

#[test]
fn mobile_sheet_simple_layer_header_taps_and_drags_survive_rotation() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut d = TouchDriver::new("simple-sheet-layers", "phone", "simple", vec2(320., 568.));
    let layers = layer_count(&d.runtime);
    let depth = d.runtime.engine.history.depth();
    let expand = sue_lang::text("wm", "sheet-enlarge");
    let reduce = sue_lang::text("wm", "sheet-reduce");
    let dismiss = sue_lang::text("wm", "dialog-close");
    let open = hit(&d, "layers-3").center();
    d.finger(1, open, open);
    let compact = d.rect(&expand);
    let exit = d.rect(&dismiss);
    assert!(compact.width() >= 60. && compact.height() >= 47.5);
    assert!(exit.width() >= 47.5 && compact.right() <= exit.left() + 0.01);
    let page = hit(&d, "phone-actions");
    let duplicate = hit(&d, "duplicate-layer");
    assert!(page.height() >= 51.5 && duplicate.height() >= 51.5);
    assert!(duplicate.left() > hit(&d, "raster-layer-2").right());
    assert!(duplicate.right() < hit(&d, "search-layer").left());

    // The broad title target changes size without needing the small grip.
    let title = pos2(compact.left() * 0.5, compact.center().y);
    d.finger(2, title, title);
    let large = d.rect(&reduce);
    assert!(large.top() < compact.top() - 60.);
    let handle = pos2(large.left() * 0.5, large.center().y);
    d.finger(3, handle, handle + vec2(0., 78.));
    assert!((d.rect(&expand).top() - compact.top()).abs() < 1.);
    assert_eq!(d.runtime.engine.history.depth(), depth);

    let find = hit(&d, "search-layer").center();
    d.step(touch_down(8, find, None));
    let mut lift = touch_up(8, find);
    lift.push(egui::Event::PointerGone);
    d.step(lift);
    assert!(
        d.ime.is_some_and(|target| target.contains(find)),
        "the keyboard needs a target at lift, before the browser closes the gesture"
    );
    d.settle(6);
    assert!(d.ime.is_some_and(|target| !target.contains(find)));
    hit(&d, "phone-filter-layers");
    assert!(
        d.ctx.text_edit_focused(),
        "one Find tap puts typing in the layer filter"
    );
    d.step(vec![egui::Event::Text(
        "unmatched-review-needle".to_owned(),
    )]);
    d.settle(4);
    assert!(
        d.find(&sue_lang::text("wm", "field-clear")).is_some(),
        "typing reached the filter"
    );
    let done = hit(&d, "search-layer").center();
    d.finger(9, done, done);
    assert!(
        d.find(&sue_lang::text("paint", "phone-filter-layers"))
            .is_none()
    );
    assert_eq!(d.runtime.engine.history.depth(), depth);

    let at = hit(&d, "duplicate-layer").center();
    d.finger(4, at, at);
    assert_eq!(layer_count(&d.runtime), layers + 1);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
    let actions = hit(&d, "phone-actions").center();
    d.finger(5, actions, actions);
    hit(&d, "phone-move-up");
    d.size = vec2(568., 320.);
    d.settle(15);
    hit(&d, "phone-move-down");
    let enlarge = d.rect(&expand).center();
    d.finger(6, enlarge, enlarge);
    assert!(d.find(&reduce).is_some());
    hit(&d, "phone-properties");
    let close = d.rect(&dismiss).center();
    d.finger(7, close, close);
    assert!(d.find(&reduce).is_none());
    assert_eq!(layer_count(&d.runtime), layers + 1);
    assert_eq!(d.runtime.engine.history.depth(), depth + 1);
}
