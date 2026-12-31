//! Sue Paint's palettes one by one, for the review of their layout:
//! `SUE_SNAPSHOT_ONLY=palettes` shoots the workspace with each of several
//! tools chosen (so every part of Tool Property is seen), then the
//! palettes that share a tab or float, at 1366 by 768 and 1920 by 1080
//! at 100 percent and 2560 by 1440 at 125 percent, in each built-in
//! preset. `palettes-<size>` (such as `palettes-1920x1080@100`) shoots
//! one size. The pictures are named
//! `palettes-<size>-<preset>-<what>`. Last come the Tool palette's
//! places in the dock (`tool-palette-<place>`), which
//! `palettes-tool-places` shoots alone at 1920 by 1080.
//!
//! `palettes-pie` shoots, at 1366 by 768 and 1920 by 1080 in the preset
//! asked for: the room Brush Size gives away with tools that have no
//! brush size (`room-<tool>`, the color chips under the tools in each),
//! and Quick Access at the pointer held open by Q, at rest, with an
//! entry pointed at, and near the bottom left corner (`pie-<what>`).

use egui::{Event, Modifiers, Pos2, vec2};
use sue_core::ReversibleTransaction;

use super::super::Tour;

/// The sizes in pixels and their scales.
const SIZES: &[([u32; 2], f32)] = &[
    ([1366, 768], 1.0),
    ([1920, 1080], 1.0),
    ([2560, 1440], 1.25),
];

/// The tools chosen in turn, by their commands, and the name each
/// picture gets.
const TOOLS: &[(&str, &str)] = &[
    ("tool.pick.pen", "pen"),
    ("tool.eraser", "eraser"),
    ("tool.pick.airbrush", "airbrush"),
    ("tool.pick.fill", "fill"),
    ("tool.pick.gradient", "gradient"),
    ("tool.selection", "selection"),
    ("tool.auto_select", "auto-select"),
    ("tool.pick.text", "text"),
    ("tool.pick.figure", "figure"),
    ("tool.pick.ruler", "ruler"),
    ("tool.pick.frame", "frame"),
    ("tool.correct_line", "correct-line"),
    ("tool.operation", "operation"),
    ("tool.eyedropper", "eyedropper"),
    ("tool.blend", "blend"),
    ("tool.move_layer", "move-layer"),
    ("tool.hand", "hand"),
];

/// Palettes brought out on their own: their keys.
const ALONE: &[&str] = &[
    "color_slider",
    "color_set",
    "intermediate_color",
    "approximate_color",
    "shading_ramp",
    "color_history",
    "sub_view",
    "info",
    "quick_access",
    "item_bank",
    "brush_grid",
    "layer_property",
    "sub_tool_detail",
];

/// Every size and preset, or the one size `only` names.
pub(super) fn scenes(tour: &mut Tour<'_>, only: &str) -> Result<(), String> {
    let (size, scale) = (tour.camera.size, tour.camera.scale);
    if only == "palettes-pie" {
        for pixels in [[1366, 768], [1920, 1080]] {
            tour.camera.size = pixels;
            pie_scenes(tour, &format!("{}x{}", pixels[0], pixels[1]))?;
        }
        tour.camera.size = size;
        return Ok(());
    }
    for &(pixels, at) in SIZES {
        let name = format!("{}x{}@{}", pixels[0], pixels[1], (at * 100.0).round());
        let places_only = only == "palettes-tool-places";
        if only != "palettes"
            && only != format!("palettes-{name}")
            && !(places_only && pixels == [1920, 1080])
        {
            continue;
        }
        tour.camera.scale = at;
        tour.camera.size = pixels.map(|side| (side as f32 / at).round() as u32);
        for preset in sue_rice::builtin_presets() {
            {
                let rice = &mut tour.runtime.engine.world.rice;
                preset
                    .transaction(rice)
                    .apply(rice)
                    .map_err(|error| error.to_string())?;
            }
            one_size(tour, &format!("palettes-{name}-{}", preset.id), places_only)?;
        }
    }
    tour.camera.size = size;
    tour.camera.scale = scale;
    Ok(())
}

fn one_size(tour: &mut Tour<'_>, name: &str, places_only: bool) -> Result<(), String> {
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    let (tools, alone) = if places_only {
        (&[][..], &[][..])
    } else {
        (TOOLS, ALONE)
    };
    for (command, tool) in tools {
        tour.paint_command(command);
        tour.settle();
        tour.shoot(&format!("{name}-{tool}"))?;
    }
    tour.paint_command("tool.pick.pen");
    for palette in alone {
        super::paint_at_rest(tour);
        tour.paint_go(&[&format!("dock/float/{palette}")]);
        tour.settle();
        tour.shoot(&format!("{name}-{palette}"))?;
    }
    // The Tool palette docked each way it can be.
    for (place, moves) in TOOL_PLACES {
        super::paint_at_rest(tour);
        tour.paint_go(moves);
        tour.settle();
        tour.shoot(&format!("{name}-tool-palette-{place}"))?;
    }
    // The command bar docked as a column at a side.
    super::paint_at_rest(tour);
    tour.paint_go(&["dock/put/command_bar/left"]);
    tour.settle();
    tour.shoot(&format!("{name}-command-bar-left"))?;
    super::paint_at_rest(tour);
    Ok(())
}

/// The Tool palette's places: a name and the moves that put it there.
const TOOL_PLACES: &[(&str, &[&str])] = &[
    ("two-columns", &["dock/put/tool/left-wide"]),
    ("top-row", &["dock/put/tool/top"]),
    ("tab-with-sub-tool", &["dock/put/tool/tab/sub_tool"]),
    ("above-sub-tool", &["dock/put/tool/above/sub_tool"]),
    ("bottom-row", &["dock/put/tool/bottom"]),
];

/// The tools whose Brush Size room is shot: one with a brush size, then
/// tools without.
const ROOM_TOOLS: &[(&str, &str)] = &[
    ("tool.pick.pen", "pen"),
    ("tool.operation", "operation"),
    ("tool.pick.text", "text"),
    ("tool.hand", "hand"),
    ("tool.eyedropper", "eyedropper"),
];

/// A press or release of `key` alone.
fn key(key: egui::Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

/// Runs the frames queued so far and writes the picture `name` from the
/// next one, without waiting for the shell to rest: the pie while its
/// key is still held.
fn shoot_now(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let path = tour.dir.join(format!("{name}.png"));
    let frames = tour.camera.input.len();
    tour.camera.shoot_after(&mut tour.runtime, &path, frames)?;
    tour.taken(path);
    Ok(())
}

/// Holds Q with the pointer at `at`, then moves it by `toward` in a few
/// steps, and shoots `name` with Q still down.
fn held_pie(tour: &mut Tour<'_>, at: Pos2, toward: egui::Vec2, name: &str) -> Result<(), String> {
    tour.camera.input.push(vec![Event::PointerMoved(at)]);
    tour.camera.input.push(vec![key(egui::Key::Q, true)]);
    tour.camera.input.push(Vec::new());
    for step in 1..=4 {
        let moved = at + toward * (step as f32 / 4.0);
        tour.camera.input.push(vec![Event::PointerMoved(moved)]);
    }
    shoot_now(tour, name)
}

/// The scenes of `palettes-pie` at one size.
fn pie_scenes(tour: &mut Tour<'_>, size: &str) -> Result<(), String> {
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    for (command, tool) in ROOM_TOOLS {
        tour.paint_command(command);
        tour.settle();
        tour.shoot(&format!("palettes-pie-{size}-room-{tool}"))?;
    }
    tour.paint_command("tool.pick.pen");
    tour.settle();
    let middle = tour.runtime.shell.page_rect().center();
    // Open at rest, the pointer in the dead zone.
    held_pie(
        tour,
        middle,
        vec2(0.0, 0.0),
        &format!("palettes-pie-{size}-open"),
    )?;
    // Let go in the middle: it closes and nothing runs.
    tour.camera.input.push(vec![key(egui::Key::Q, false)]);
    tour.settle();
    // An entry pointed at: the third, at the right.
    held_pie(
        tour,
        middle,
        vec2(80.0, 0.0),
        &format!("palettes-pie-{size}-hovered"),
    )?;
    tour.camera.input.push(vec![key(egui::Key::Escape, true)]);
    tour.camera.input.push(vec![key(egui::Key::Q, false)]);
    tour.settle();
    // Near the bottom left corner: the ring moves in to show whole.
    let page = tour.runtime.shell.page_rect();
    let corner = egui::pos2(page.left() + 6.0, page.bottom() - 6.0);
    held_pie(
        tour,
        corner,
        vec2(0.0, -30.0),
        &format!("palettes-pie-{size}-edge"),
    )?;
    tour.camera.input.push(vec![key(egui::Key::Escape, true)]);
    tour.camera.input.push(vec![key(egui::Key::Q, false)]);
    tour.settle();
    super::paint_at_rest(tour);
    Ok(())
}
