//! Small conveniences in places artists already use: the order of the
//! Material palette, the characters of a font under the Text tool's
//! Symbols, what a workspace keeps and a short graph in the Node
//! Compositor, on a desktop, a tablet and a phone.

use sue_core::{PixelFormat, RasterTile2D};
use sue_paint::nodes::{Kind, Nodes};
use sue_rice::RiceValue;

use super::Tour;
use super::paint_dialogs::{click, texts};
use super::paint_nodes::{change, seen, wheel};

/// `SUE_SNAPSHOT_ONLY=conveniences`, on a sample canvas.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1600, 1000];
    super::open_paint(tour);
    tour.settle();
    tour.paint_command("view.fit");
    materials(tour, "desktop")?;
    words(tour, "desktop")?;
    workspace(tour, "desktop")?;
    graph(tour)?;
    tour.paint_command("anim.nodes");
    seen(tour, "nodes-desktop")?;
    tour.paint_command("window.nodes");
    tour.settle();
    let mode = |name: &str| RiceValue::Text(name.to_owned());
    tour.set(sue_paint::simple::MODE_KEY, mode("studio"));
    for (name, size) in [("tablet", [1180, 820]), ("phone", [390, 844])] {
        tour.set("display.interface", mode(name));
        tour.camera.size = size;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
        tour.paint_command("view.fit");
        materials(tour, name)?;
        tour.paint_go(&["sheet/close"]);
        words(tour, name)?;
        tour.paint_go(&["sheet/close"]);
        workspace(tour, name)?;
        tour.paint_command("anim.nodes");
        seen(tour, &format!("nodes-{name}"))?;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
    }
    Ok(())
}

/// Register Workspace, with its tick.
fn workspace(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    tour.paint_command("window.workspace.save");
    tour.settle();
    click(tour, "Keep the order of tools and sub tools")?;
    tour.shoot(&format!("workspace-{name}"))?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    Ok(())
}

/// A picture from a file over the canvas: two nodes after another.
fn graph(tour: &mut Tour<'_>) -> Result<(), String> {
    let focus = tour.runtime.applets.get(&tour.paint);
    let picture = focus.and_then(|applet| applet.focus()).ok_or("no canvas")?;
    let sky = [80, 140, 230, 255].repeat(400 * 300);
    let sky = RasterTile2D::from_bytes(400, 300, PixelFormat::Rgba8, sky);
    let sky = sky.map_err(|error| error.to_string())?;
    let file = change(tour, |arena| {
        Ok(Nodes::of(arena, picture).add_file([0.0, 160.0], "evening-sky.png", sky))
    })?;
    let merge = change(tour, |arena| {
        Ok(Nodes::of(arena, picture).add(Kind::Merge, [260.0, 0.0], None))
    })?;
    for (from, to, input) in [
        (1, merge, "bottom"),
        (file, merge, "top"),
        (merge, 2, "image"),
    ] {
        change(tour, |arena| {
            Ok((Nodes::of(arena, picture).link(from, to, input)?, ()))
        })?;
    }
    change(tour, |arena| {
        let to = sue_model::GraphOp::Move(2, [520.0, 0.0]);
        let nodes = Nodes::of(arena, picture);
        Ok((nodes.change("Move Output".to_owned(), vec![to]), ()))
    })
}

/// The sheet with a palette, which its Window command opens and closes.
fn show(tour: &mut Tour<'_>, key: &str) {
    for _ in 0..2 {
        tour.paint_command(&format!("window.{key}"));
        tour.settle();
        if sue_paint::palette_place(&tour.camera.ctx, key).is_some() {
            return;
        }
    }
}

/// The Material palette in the order of use, and its menu's Sorting.
fn materials(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let desk = name == "desktop";
    if desk {
        tour.paint_go(&["dock/put/material/above/layer"]);
    } else {
        show(tour, "material");
    }
    tour.settle();
    tour.paint_command("material.sort_frequency");
    tour.runtime.shell.clear_notices();
    tour.shoot(&format!("materials-{name}"))?;
    if name == "tablet" {
        // Popped out of its icon there: its own menu button, tapped.
        let place = sue_paint::palette_place(&tour.camera.ctx, "material");
        let place = place.ok_or("no Material palette")?;
        tour.camera.click(place.left_top() + egui::vec2(12.0, 12.0));
    } else {
        tour.paint_go(&["dock/menu/material"]);
    }
    tour.settle();
    click(tour, "Sorting")?;
    tour.shoot(&format!("materials-{name}-sorting"))?;
    tour.paint_go(&["dock/menu"]);
    tour.settle();
    Ok(())
}

/// Words being typed, with every character of the font open.
fn words(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    tour.paint_command("tool.pick.text");
    if name == "tablet" {
        show(tour, "tool_property");
    }
    tour.settle();
    let [w, h] = tour.camera.size;
    let on_canvas = match name {
        "phone" => egui::pos2(w as f32 * 0.4, h as f32 * 0.41),
        _ => egui::pos2(w as f32 * 0.45, h as f32 * 0.4),
    };
    tour.camera.click(on_canvas);
    tour.settle();
    tour.camera
        .input
        .push(vec![egui::Event::Text("Hello".to_owned())]);
    tour.settle();
    if name == "phone" {
        // A tap beside the sheet closes it and a command ends the words,
        // so the button of the tool's settings opens it after them.
        tour.paint_go(&["sheet/tool-settings"]);
        tour.settle();
        click(tour, "Settings")?;
    }
    // The row lies at the end of the palette.
    let all = "All of This Font";
    let place = match name {
        "phone" => egui::Rect::from_min_max(
            egui::pos2(0.0, h as f32 * 0.6),
            egui::pos2(w as f32, h as f32),
        ),
        _ => {
            sue_paint::palette_place(&tour.camera.ctx, "tool_property").ok_or("no Tool Property")?
        }
    };
    for _ in 0..24 {
        let row = texts(tour).into_iter().find(|(text, _)| text == all);
        if row.is_some_and(|(_, row)| row.bottom() < place.bottom() - 8.0) {
            break;
        }
        wheel(tour, place.center(), -40.0);
    }
    tour.shoot(&format!("words-{name}"))?;
    click(tour, all)?;
    tour.shoot(&format!("words-{name}-all"))?;
    if name != "desktop" {
        // The keyboard waits for a tap there.
        click(tour, "Character or code, like U+2764")?;
    }
    let code = egui::Event::Text("U+2665".to_owned());
    tour.camera.input.push(vec![code]);
    tour.settle();
    tour.shoot(&format!("words-{name}-found"))?;
    tour.paint_command("edit.undo");
    tour.settle();
    Ok(())
}
