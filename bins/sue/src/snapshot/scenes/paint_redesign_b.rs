//! Scenes of Sue Paint's dialogs, the Layer palette, History, Auto
//! Action, the Timeline and the Material palette, for the review of the
//! redesign. `SUE_SNAPSHOT_ONLY=dialogs` runs them alone at 1366 by 768
//! and 1920 by 1080 at 100 percent and 2560 by 1440 at 125 percent;
//! `dialogs-<size>` (such as `dialogs-1920x1080@100`) one size. Run it
//! with `--preset dark-gray` for the other preset.

use super::super::Tour;

/// The window sizes in pixels and the scales.
const SIZES: &[([u32; 2], f32)] = &[
    ([1366, 768], 1.0),
    ([1920, 1080], 1.0),
    ([2560, 1440], 1.25),
];

/// The dialogs, each by the command that opens it, and its name.
const DIALOGS: &[(&str, &str)] = &[
    ("edit.canvas_properties", "canvas-properties"),
    ("edit.canvas_size", "canvas-size"),
    ("edit.resolution", "resolution"),
    ("edit.advanced_fill", "advanced-fill"),
    ("edit.colorize", "colorize"),
    ("edit.material.image", "register-material"),
    ("edit.material.template", "register-template"),
    ("select.gamut", "gamut"),
    ("view.grid_settings", "grid-settings"),
    ("view.profile_settings", "proof"),
    ("view.webtoon_display", "webtoon-display"),
    ("file.export.png", "export"),
    ("file.export.webtoon", "export-webtoon"),
    ("file.timelapse.export", "timelapse"),
    ("file.print_settings", "print-settings"),
    ("file.modifiers", "modifiers"),
    ("file.command_bar", "command-bar"),
    ("window.quick_access.settings", "quick-access"),
    ("file.pressure", "pressure"),
    ("file.shortcuts", "shortcuts"),
    ("window.workspace.save", "workspace"),
    ("window.workspace.manage", "workspaces"),
    ("layer.new.tone", "simple-tone"),
    ("layer.new.text", "text"),
    ("layer.new.frame", "frame"),
    ("layer.new.3d", "new-3d"),
    ("layer.convert", "convert-layer"),
    ("layer.comps", "comps"),
    ("filter.lines_tones", "lines-tones"),
    ("filter.gaussian", "filter-gaussian"),
    ("filter.levels", "filter-levels"),
    ("filter.curve", "filter-curve"),
    ("filter.hue", "filter-hue"),
    ("filter.quick.layer", "quick-filters"),
    ("color.settings", "color-settings"),
    ("color.edit_sets", "edit-color-sets"),
    ("story.info", "story-info"),
    ("story.page_settings", "page-settings"),
    ("anim.onion_settings", "onion"),
];

/// Every size, or only the one `only` names (`dialogs-1920x1080@100`).
pub(super) fn sizes(tour: &mut Tour<'_>, only: &str) -> Result<(), String> {
    let (size, scale) = (tour.camera.size, tour.camera.scale);
    for &(pixels, at) in SIZES {
        let name = format!("{}x{}@{}", pixels[0], pixels[1], (at * 100.0).round());
        if only != "dialogs" && only != format!("dialogs-{name}") {
            continue;
        }
        tour.camera.scale = at;
        tour.camera.size = pixels.map(|side| (side as f32 / at).round() as u32);
        one_size(tour, &name)?;
    }
    tour.camera.size = size;
    tour.camera.scale = scale;
    Ok(())
}

fn one_size(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    // New, for each kind of work, and with More open.
    tour.paint_go(&["dialog/new"]);
    tour.settle();
    tour.shoot(&format!("dlg-{name}-new"))?;
    for kind in ["Comic", "Animation"] {
        if super::paint_dialogs::click(tour, kind).is_ok() {
            tour.shoot(&format!("dlg-{name}-new-{}", kind.to_lowercase()))?;
        }
    }
    let _ = super::paint_dialogs::click(tour, "Illustration");
    if super::paint_dialogs::click(tour, "More").is_ok() {
        tour.shoot(&format!("dlg-{name}-new-more"))?;
    }
    tour.paint_go(&["dialog/close"]);
    tour.paint_command("select.all");
    tour.paint_command("select.expand");
    tour.shoot(&format!("dlg-{name}-expand"))?;
    tour.paint_go(&["dialog/close"]);
    tour.paint_command("select.none");
    for (command, dialog) in DIALOGS {
        tour.paint_go(&["dialog/close"]);
        tour.paint_command(command);
        tour.settle();
        tour.shoot(&format!("dlg-{name}-{dialog}"))?;
        tour.paint_go(&["dialog/close"]);
        tour.runtime.shell.close_window();
        tour.settle();
    }
    palettes(tour, name)
}

/// The Layer palette with twelve layers and folders of every kind, its
/// History, Auto Action, the Timeline with cels and the Material
/// palette. Every step is undone after.
fn palettes(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let depth = tour.runtime.engine.history.depth();
    for command in [
        "layer.new",
        "layer.palette_color.blue",
        "layer.toggle.draft",
        "layer.new.vector",
        "layer.mask.outside",
        "layer.new.folder",
        "layer.new",
        "layer.toggle.clip",
        "layer.new",
        "layer.toggle.lock",
        "layer.new.folder",
        "layer.palette_color.red",
        "layer.new",
        "layer.new.vector",
        "layer.new",
    ] {
        tour.paint_command(command);
    }
    tour.paint_command("window.layer");
    tour.paint_command("window.layer");
    tour.shoot(&format!("pal-{name}-layer"))?;
    tour.paint_go(&["tab/layer/2"]);
    tour.shoot(&format!("pal-{name}-history"))?;
    tour.paint_go(&["tab/layer/0"]);
    tour.paint_command("window.auto_actions");
    tour.paint_command("window.auto_actions");
    tour.shoot(&format!("pal-{name}-auto-action"))?;
    tour.paint_command("window.material");
    tour.shoot(&format!("pal-{name}-material"))?;
    while tour.runtime.engine.history.depth() > depth {
        tour.paint_command("edit.undo");
    }
    super::paint_at_rest(tour);
    for command in [
        "window.timeline",
        "anim.cel.new",
        "anim.next",
        "anim.next",
        "anim.cel.new",
        "anim.next",
        "anim.cel.new",
    ] {
        tour.paint_command(command);
    }
    tour.shoot(&format!("pal-{name}-timeline"))?;
    tour.paint_go(&["tab/layer/3"]);
    tour.shoot(&format!("pal-{name}-cels"))?;
    while tour.runtime.engine.history.depth() > depth {
        tour.paint_command("edit.undo");
    }
    super::paint_at_rest(tour);
    Ok(())
}
