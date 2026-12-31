//! Capture the exact desktop panels on a phone and the live dock on a
//! tablet. Exercise actual Window commands rather than only layout math.
use super::Tour;
use sue_rice::RiceValue;

pub(super) fn run(tour: &mut Tour<'_>) -> Result<(), String> {
    super::stamps::create(tour)?;
    tour.set("display.interface", RiceValue::Text("phone".to_owned()));
    tour.set(
        sue_paint::simple::MODE_KEY,
        RiceValue::Text("studio".to_owned()),
    );
    tour.camera.size = [320, 568];
    super::open_paint(tour);
    tour.settle();
    tour.paint_command("tool.pick.brush");
    tour.paint_command("view.fit");
    tour.runtime.shell.clear_notices();
    for (name, size) in [("small", [320, 568]), ("short", [640, 320])] {
        tour.camera.size = size;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
        tour.shoot_entering(&format!("{name}-home"), 12)?;
        tour.paint_go(&["sheet/palettes"]);
        tour.shoot_entering(&format!("{name}-panels"), 10)?;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
        for (command, panel) in [
            ("window.command_bar", "command_bar"),
            ("window.quick_access", "quick_access"),
            ("window.tool", "tool"),
            ("window.sub_tool", "sub_tool"),
            ("window.tool_property", "tool_property"),
            ("window.brush_size", "brush_size"),
            ("window.color_wheel", "color"),
            ("window.color_set", "color_set"),
            ("window.navigator", "navigator"),
            ("window.layer", "layer"),
            ("window.timeline", "timeline"),
            ("window.brush_grid", "brush_grid"),
            ("window.color_slider", "color_slider"),
            ("window.intermediate", "intermediate_color"),
            ("window.approximate", "approximate_color"),
            ("window.shading_ramp", "shading_ramp"),
            ("window.color_history", "color_history"),
            ("window.sub_tool_detail", "sub_tool_detail"),
            ("window.material", "material"),
            ("window.sub_view", "sub_view"),
            ("window.layer_property", "layer_property"),
            ("window.history", "history"),
            ("window.cels", "animation_cels"),
            ("window.auto_actions", "auto_action"),
            ("window.item_bank", "item_bank"),
            ("window.info", "info"),
            ("window.audio_mixer", "audio_mixer"),
            ("window.nodes", "node_compositor"),
            ("window.cuts", "cut_list"),
        ] {
            tour.paint_command(command);
            tour.shoot_entering(&format!("{name}-{panel}"), 10)?;
            if sue_paint::palette_place(&tour.camera.ctx, panel).is_none() {
                return Err(format!("Missing {panel} on {name}"));
            }
            tour.paint_go(&["sheet/close"]);
            tour.settle();
        }
        tour.paint_command("file.command_bar");
        tour.shoot_entering(&format!("{name}-buttons"), 12)?;
        if name == "small" {
            use super::paint_dialogs::click;
            click(tour, "Add")?;
            tour.shoot_entering("small-buttons-add", 12)?;
            click(tour, "Options")?;
            tour.shoot_entering("small-buttons-options", 12)?;
            click(tour, "Buttons")?;
            tour.settle();
        }
        tour.paint_go(&["dialog/close"]);
        tour.settle();
    }
    tour.set("display.interface", RiceValue::Text("tablet".to_owned()));
    for (name, size) in [
        ("tall", [820, 1180]),
        ("wide", [1180, 820]),
        ("split", [744, 568]),
    ] {
        tour.camera.size = size;
        tour.settle();
        tour.paint_command("view.fit");
        tour.shoot_entering(&format!("{name}-home"), 12)?;
        tour.paint_go(&["keys/right", "keys/open"]);
        tour.shoot_entering(&format!("{name}-keys"), 10)?;
        tour.paint_go(&["sheet/close", "sheet/color"]);
        tour.shoot_entering(&format!("{name}-colors"), 10)?;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
    }
    tour.camera.size = [1180, 820];
    tour.settle();
    tour.paint_command("window.history");
    tour.shoot_entering("wide-history", 10)?;
    tour.paint_command("window.sub_tool_detail");
    tour.shoot_entering("wide-detail", 10)?;
    Ok(())
}
