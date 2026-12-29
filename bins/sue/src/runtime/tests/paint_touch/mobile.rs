//! Touch targets and real canvas bounds through rotation. Use the same
//! sizes as the mobile snapshot scenes and exercise both ends of a phone.

use super::*;

fn text(key: &str) -> String {
    sue_lang::text("paint", key)
}

fn canvas(driver: &TouchDriver) -> egui::Rect {
    driver
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .expect("the interactive canvas")
        .rect
}

fn targets(driver: &TouchDriver, keys: &[&str], min_height: f32) {
    let screen = egui::Rect::from_min_size(Pos2::ZERO, driver.size).expand(0.5);
    let mut seen = Vec::new();
    for key in keys {
        let rect = driver.rect(&text(key));
        assert!(
            screen.contains_rect(rect),
            "{key} outside {screen:?}: {rect:?}"
        );
        assert!(
            rect.width() >= 43.5 && rect.height() >= min_height - 0.5,
            "{key} is not a full touch target: {rect:?}"
        );
        for (other, previous) in &seen {
            assert!(
                !rect.shrink(0.5).intersects(*previous),
                "{key} {rect:?} overlaps {other} {previous:?}"
            );
        }
        seen.push((*key, rect));
    }
}

#[test]
fn phone_bars_keep_the_canvas_clear_and_image_edits_reachable_after_rotation() {
    let sizes = [
        vec2(320.0, 568.0),
        vec2(640.0, 320.0),
        vec2(360.0, 740.0),
        vec2(390.0, 844.0),
        vec2(844.0, 390.0),
    ];
    for mode in ["simple", "studio"] {
        let mut phone = TouchDriver::new(&format!("mobile-{mode}"), "phone", mode, sizes[0]);
        for size in sizes {
            phone.size = size;
            phone.settle(5);
            let mut keys = vec![
                "start-back",
                "undo",
                "redo",
                "save",
                "draw-with-fingers",
                "color-2",
                "layers-3",
            ];
            if mode == "simple" {
                keys.extend(["simple-more", "eraser"]);
                if size.x >= 420. {
                    keys.extend(["place-image-ellipsis", "scale-rotate-ellipsis"]);
                }
                let viewport = canvas(&phone);
                for i in 0..6 {
                    let target = phone.rect(&phone.paint_key(i));
                    assert!(
                        target.width() >= 50. && target.height() >= 56.,
                        "slot {i} is easy to touch at {size:?}"
                    );
                    assert!(
                        target.top() >= viewport.bottom() - 0.5,
                        "{target:?} vs {viewport:?}"
                    );
                }
            } else {
                keys.extend([
                    "simple-swap",
                    "simple-pens",
                    "place-image-ellipsis",
                    "scale-rotate-ellipsis",
                    "studio-fullscreen",
                    "menus-2",
                    "tool-settings",
                    "navigator",
                    "studio-lasso",
                    "studio-object",
                ]);
            }
            if size.x >= 360. {
                keys.push("fit-to-screen");
            }
            targets(&phone, &keys, 44.0);
            let viewport = canvas(&phone);
            for key in keys {
                let rect = phone.rect(&text(key));
                assert!(
                    !viewport.shrink(1.0).intersects(rect),
                    "{mode} at {size:?}: {key} {rect:?} in the drawing area {viewport:?}"
                );
            }
            let short = size.y < 500.0;
            // The phone header reserves 52 points. Simple uses a 60
            // point landscape band or 72 plus 56 for the two sliders.
            let limit = if mode == "studio" {
                106.
            } else if short {
                112.5
            } else {
                180.5
            };
            assert!(
                viewport.height() >= size.y - limit,
                "{mode} at {size:?}: {viewport:?}"
            );
        }
    }
}

#[test]
fn short_studio_fits_every_modifier_and_shortcut_even_when_pinned() {
    let mut phone = TouchDriver::new("mobile-edge", "phone", "studio", vec2(640.0, 320.0));
    let before = canvas(&phone);
    phone.tap(&text("edge-key-bar"));
    phone.tap(&text("edge-key-bar-pin"));
    let after = canvas(&phone);
    assert!(after.width() > before.width() * 0.4 && after.width() < before.width());
    assert_eq!(phone.on(&text("edge-key-bar-pin")), Some(true));
    targets(
        &phone,
        &[
            "edge-key-bar-pin",
            "edge-key-bar-hide",
            "edge-key-bar-choose",
            "studio-key-esc",
            "studio-key-ctrl",
            "studio-key-shift",
            "studio-key-alt",
            "studio-key-space",
        ],
        44.0,
    );
    for index in 1..=7 {
        let key = phone.rect(&format!("T{index}"));
        assert!(
            key.left() >= after.right() && key.bottom() <= before.bottom(),
            "{key:?}"
        );
    }
    phone.tap(&text("edge-key-bar-hide"));
    assert_eq!(canvas(&phone), before);
}

#[test]
fn simple_sliders_can_give_their_space_back_to_the_canvas() {
    let mut phone = TouchDriver::new("mobile-fold", "phone", "simple", vec2(320.0, 568.0));
    let original = canvas(&phone);
    phone.tap(&text("simple-more"));
    phone.tap(&text("simple-hide-sliders"));
    assert!(canvas(&phone).height() >= original.height() + 44.0);
    phone.tap(&text("simple-more"));
    phone.tap(&text("simple-show-sliders"));
    assert_eq!(canvas(&phone), original);
}

#[test]
fn compact_studio_moves_extra_palettes_to_the_menu() {
    let mut phone = TouchDriver::new("mobile-overflow", "phone", "studio", vec2(320.0, 568.0));
    assert!(phone.find(&text("studio-layer-property")).is_none());
    phone.tap(&text("menus-2"));
    targets(&phone, &["studio-layer-property", "timeline"], 44.0);
}

#[test]
fn tablet_studio_keeps_the_desktop_docks_and_a_larger_fullscreen_canvas() {
    let mut tablet = TouchDriver::new("mobile-tablet", "tablet", "studio", vec2(1180.0, 820.0));
    for size in [vec2(1180.0, 820.0), vec2(820.0, 1180.0)] {
        tablet.size = size;
        tablet.settle(5);
        targets(
            &tablet,
            &[
                "menus-2",
                "studio-all-palettes",
                "edge-key-bar",
                "studio-fullscreen",
                "record-timelapse-2",
            ],
            44.0,
        );
        assert!(sue_paint::palette_place(&tablet.ctx, "tool").is_some());
        assert!(sue_wm::dock::tab_place(&tablet.ctx, "layer").is_some());
        let before = canvas(&tablet);
        tablet.tap(&text("studio-fullscreen"));
        let full = canvas(&tablet);
        assert!(full.height() > before.height() && full.width() > before.width());
        assert!(sue_paint::palette_place(&tablet.ctx, "tool").is_none());
        tablet.tap(&text("studio-leave-fullscreen"));
        assert_eq!(canvas(&tablet), before);
    }
}

#[test]
fn custom_dimensions_and_transparent_paper_survive_rotation_and_a_category_change() {
    let mut phone = TouchDriver::new("mobile-create", "phone", "simple", vec2(320.0, 568.0));
    phone.tap(&text("simple-more"));
    phone.tap(&text("start-new-canvas"));
    let controls = [
        "start-back",
        "start-import",
        "start-advanced-settings",
        "width-2",
        "height-2",
        "swap-width-and-height",
        "mobile-transparent",
        "mobile-create",
        "template-screen-size",
    ];
    targets(&phone, &controls, 44.0);
    assert!(phone.find(&text("eraser")).is_none());
    phone.tap(&text("swap-width-and-height"));
    phone.tap(&text("mobile-transparent"));
    phone.tap(&text("comic"));
    assert!(phone.find(&text("template-a4-color")).is_some());
    phone.tap(&text("illustration"));
    phone.size = vec2(640.0, 320.0);
    phone.settle(6);
    targets(&phone, &controls, 44.0);
    phone.tap(&text("mobile-create"));
    let arena = &phone.runtime.engine.world.arena;
    let default = sue_paint::doc::NewPicture::default();
    let picture = arena
        .iter()
        .find(|(_, entity)| {
            sue_model::picture::size(entity) == Some([default.height, default.width])
        })
        .map(|(_, entity)| entity.id())
        .expect("created the swapped dimensions");
    assert_eq!(
        sue_paint::doc::layers(arena, picture).len(),
        1,
        "no paper layer"
    );
    assert!(phone.find(&text("eraser")).is_some());
}

#[test]
fn mobile_canvas_aspect_shapes_keep_the_long_edge_across_rotation() {
    let mut phone = TouchDriver::new("mobile-shape", "phone", "simple", vec2(320., 568.));
    phone.tap(&text("simple-more"));
    phone.tap(&text("start-new-canvas"));
    for label in ["1:1", "16:9", "9:16", "4:5"] {
        let rect = phone.rect(label);
        assert!(rect.width() >= 43.5 && rect.height() >= 43.5);
        phone.tap(label);
        assert_eq!(phone.on(label), Some(true));
    }
    phone.size = vec2(640., 320.);
    phone.settle(7);
    phone.tap(&text("mobile-create"));
    let base = sue_paint::doc::NewPicture::default();
    let long = base.width.max(base.height);
    assert!(
        phone
            .runtime
            .engine
            .world
            .arena
            .iter()
            .any(|(_, e)| sue_model::picture::size(e) == Some([long * 4 / 5, long]))
    );
}
