//! Exercise the Object tool against actual border folders and masks.
use super::*;

pub(super) fn nearest(driver: &PaintDriver, prefix: &str, p: Pos2) -> Pos2 {
    let marks = sue_paint::shown_buttons(&driver.ctx);
    marks
        .iter()
        .filter(|(id, _)| id.starts_with(prefix))
        .map(|(_, r)| r.center())
        .min_by(|a, b| a.distance_sq(p).total_cmp(&b.distance_sq(p)))
        .unwrap_or_else(|| panic!("missing {prefix}"))
}

fn split(driver: &mut PaintDriver, shared: bool) -> Pos2 {
    test_gutters(driver, 12, 37);
    driver.command("layer.new.frame");
    driver.settle(4);
    driver.click_text("OK");
    driver.command(if shared {
        "subtool.frame_border.Frame_Border_Division"
    } else {
        "subtool.frame_border.Divide_Frame_Folder"
    });
    driver.settle(4);
    let mid = paint_middle(&driver.runtime);
    driver.drag(
        mid - vec2(0., 60.),
        mid + vec2(0., 60.),
        egui::PointerButton::Primary,
    );
    assert_eq!(frame_panels(driver).unwrap().1.len(), 2);
    driver.step(vec![key(egui::Key::O, egui::Modifiers::NONE)]);
    press_at(driver, mid - vec2(100., 0.), egui::PointerButton::Primary);
    mid
}

fn masks(driver: &PaintDriver) -> Vec<Vec<u8>> {
    use sue_paint::doc;
    let arena = &driver.runtime.engine.world.arena;
    doc::layers(arena, shown_page(driver).unwrap())
        .into_iter()
        .filter_map(|info| doc::mask_of(arena, info.id))
        .map(|id| doc::raster(arena, id).unwrap().bytes().unwrap().to_vec())
        .collect()
}

fn ranges(driver: &PaintDriver) -> Vec<[f32; 4]> {
    let mut all = frame_panels(driver)
        .unwrap()
        .1
        .iter()
        .map(|v| panel_box(v))
        .collect::<Vec<_>>();
    all.sort_by(|a, b| a[0].total_cmp(&b[0]));
    all
}

#[test]
fn moving_one_border_changes_two_masks_and_undo_restores_both() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for shared in [true, false] {
        let mut driver = PaintDriver::new(if shared {
            "frame-edge-shared"
        } else {
            "frame-edge-separate"
        });
        let mid = split(&mut driver, shared);
        let original = ranges(&driver);
        let before = masks(&driver);
        assert_eq!(before.len(), if shared { 1 } else { 2 });
        let edge = nearest(&driver, "mark.frame-edge-", mid);
        assert!(edge.distance(mid) < 20.);
        driver.drag(edge, edge + vec2(40., 11.), egui::PointerButton::Primary);
        let moved = ranges(&driver);
        assert!(moved[0][2] > original[0][2]);
        assert!((moved[1][0] - moved[0][2] - 12.).abs() < 0.5);
        assert_eq!(moved[0][0], original[0][0]);
        assert_eq!(moved[1][2], original[1][2]);
        let after = masks(&driver);
        assert!(after.iter().zip(&before).all(|(a, b)| a != b));
        driver.command("edit.undo");
        driver.settle(3);
        assert_eq!(ranges(&driver), original);
        assert_eq!(masks(&driver), before);
        driver.command("edit.redo");
        driver.settle(3);
        assert_eq!(ranges(&driver), moved);
        assert_eq!(masks(&driver), after);
    }
}

#[test]
fn frame_triangle_only_extends_the_picked_panel() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut driver = PaintDriver::new("frame-close-gap");
    let mid = split(&mut driver, false);
    let original = ranges(&driver);
    let arrow = nearest(&driver, "mark.frame-extend-", mid);
    press_at(&mut driver, arrow, egui::PointerButton::Primary);
    let moved = ranges(&driver);
    assert_eq!(moved[1], original[1]);
    assert!((moved[0][2] - moved[1][0]).abs() < 0.1);
    driver.command("edit.undo");
    driver.settle(3);
    assert_eq!(ranges(&driver), original);
}
