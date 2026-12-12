//! Sue Paint's palettes one by one, for the review of their layout:
//! `SUE_SNAPSHOT_ONLY=palettes` shoots the workspace with each of several
//! tools chosen (so every part of Tool Property is seen), then the
//! palettes that share a tab or float, at 1366 by 768 and 1920 by 1080
//! at 100 percent and 2560 by 1440 at 125 percent, in each built-in
//! preset. `palettes-<size>` (such as `palettes-1920x1080@100`) shoots
//! one size. The pictures are named
//! `palettes-<size>-<preset>-<what>`.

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
    for &(pixels, at) in SIZES {
        let name = format!("{}x{}@{}", pixels[0], pixels[1], (at * 100.0).round());
        if only != "palettes" && only != format!("palettes-{name}") {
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
            one_size(tour, &format!("palettes-{name}-{}", preset.id))?;
        }
    }
    tour.camera.size = size;
    tour.camera.scale = scale;
    Ok(())
}

fn one_size(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    for (command, tool) in TOOLS {
        tour.paint_command(command);
        tour.settle();
        tour.shoot(&format!("{name}-{tool}"))?;
    }
    tour.paint_command("tool.pick.pen");
    for palette in ALONE {
        super::paint_at_rest(tour);
        tour.paint_go(&[&format!("dock/float/{palette}")]);
        tour.settle();
        tour.shoot(&format!("{name}-{palette}"))?;
    }
    super::paint_at_rest(tour);
    Ok(())
}
