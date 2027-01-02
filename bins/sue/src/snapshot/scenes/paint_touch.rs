//! Scenes of Sue Paint on a phone and on a tablet.

use sue_rice::RiceValue;
use sue_wm::ShellRequest;

use super::super::Tour;
use super::open_paint;

/// Sue Paint on a touch screen: with no canvas, Simple Mode and Studio
/// Mode. `prefix` starts every picture's name (`20-phone`, `22-tablet`).
pub(super) fn touch(tour: &mut Tour<'_>, prefix: &str) -> Result<(), String> {
    open_paint(tour);
    tour.shoot(&format!("{prefix}-sue-paint"))?;
    // The New canvas page (Illustration and Comic).
    for (targets, name) in [
        (&["new-canvas"][..], "paint-new-canvas"),
        (&["new-canvas/2"], "paint-new-comic"),
    ] {
        tour.paint_go(targets);
        tour.shoot(&format!("{prefix}-{name}"))?;
    }
    tour.paint_go(&["new-canvas/close"]);
    // Simple Mode: the canvas, then its "..." menu.
    tour.shoot(&format!("{prefix}-paint-simple"))?;
    tour.paint_go(&["sheet/more"]);
    tour.shoot(&format!("{prefix}-paint-simple-more"))?;
    tour.paint_go(&["sheet/close", "sheet/pens"]);
    tour.shoot(&format!("{prefix}-paint-simple-pens"))?;
    tour.paint_go(&["sheet/close"]);
    // Studio Mode: the canvas, its modifier key bar and its Menu.
    tour.set(
        sue_paint::simple::MODE_KEY,
        RiceValue::Text("studio".to_owned()),
    );
    tour.shoot(&format!("{prefix}-paint-studio"))?;
    // The edge key bar pinned, temporary, then pinned at the left;
    // the Menu, Tools and Layers sheets.
    for (targets, name) in [
        (&["keys/right", "keys/open"][..], "paint-studio-keys"),
        (&["keys/peek"], "paint-studio-keys-peek"),
        (&["keys/left", "keys/open"], "paint-studio-keys-left"),
        (&["keys/right", "sheet/menu"], "paint-studio-menu"),
        (&["sheet/tools"], "paint-studio-tools"),
        (&["sheet/layers"], "paint-studio-layers"),
    ] {
        tour.paint_go(&["sheet/close"]);
        tour.paint_go(targets);
        tour.shoot(&format!("{prefix}-{name}"))?;
    }
    tour.paint_go(&["sheet/close"]);
    tour.set(
        sue_paint::simple::MODE_KEY,
        RiceValue::Text("simple".to_owned()),
    );
    Ok(())
}

/// Where a computer chooses the phone layout: Window, Interface, and the
/// same choice in Settings.
pub(super) fn on_a_computer(tour: &mut Tour<'_>) -> Result<(), String> {
    open_paint(tour);
    tour.settle();
    for name in ["window", "interface"] {
        super::paint_dialogs::click(tour, &sue_lang::text("paint", name))?;
        tour.settle();
    }
    tour.shoot("window-interface")?;
    tour.request(ShellRequest::OpenSettings(Some("display".to_owned())));
    tour.settle();
    tour.shoot("settings-interface")
}

/// Compare real painted content and palette fit across rotation and
/// interface changes, including short screens and narrow split views.
pub(super) fn inspection(tour: &mut Tour<'_>) -> Result<(), String> {
    super::stamps::create(tour)?;
    tour.set("display.interface", RiceValue::Text("phone".to_owned()));
    tour.camera.size = [390, 844];
    open_paint(tour);
    tour.settle();
    tour.paint_command("tool.pick.brush");
    for (interface, size, name) in [
        ("phone", [390, 844], "portrait"),
        // What a computer's window becomes: 9 to 16, for upright videos.
        ("phone", [709, 1260], "recording"),
        ("phone", [844, 390], "landscape"),
        ("phone", [320, 568], "small"),
        ("phone", [640, 320], "short"),
        ("tablet", [820, 1180], "tablet-tall"),
        ("tablet", [1180, 820], "tablet"),
    ] {
        tour.set("display.interface", RiceValue::Text(interface.to_owned()));
        tour.camera.size = size;
        for mode in ["simple", "studio"] {
            tour.set(
                sue_paint::simple::MODE_KEY,
                RiceValue::Text(mode.to_owned()),
            );
            tour.paint_go(&["sheet/close"]);
            tour.settle();
            tour.paint_command("view.fit");
            tour.runtime.shell.clear_notices();
            tour.shoot_entering(&format!("{name}-{mode}"), 10)?;
            let sheets: &[&str] = if mode == "simple" {
                &["more", "pens"]
            } else {
                &["tools", "layers", "menu", "color", "tool-settings"]
            };
            for sheet in sheets {
                tour.paint_go(&[&format!("sheet/{sheet}")]);
                tour.shoot_entering(&format!("{name}-{sheet}"), 8)?;
                tour.paint_go(&["sheet/close"]);
                tour.settle();
            }
            if mode == "simple" {
                tour.paint_go(&["new-canvas"]);
                tour.shoot_entering(&format!("{name}-new"), 8)?;
                tour.paint_go(&["new-canvas/close"]);
            }
        }
    }
    Ok(())
}
