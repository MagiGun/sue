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
    driver.tap(&sue_lang::text("paint", "simple-pens"));
    let pen = hit(&driver, "pen");
    let brush = hit(&driver, "brush");
    assert_eq!(pen.top(), brush.top(), "three tools fit the first row");
    assert!(pen.right() < brush.left());
    hit(&driver, "eraser");
    tap(&mut driver, "pen");
    driver.tap(&sue_lang::text("paint", "simple-brushes"));
    for key in [
        "phone-presets",
        "phone-settings",
        "phone-size",
        "phone-detail",
    ] {
        hit(&driver, key);
    }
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
