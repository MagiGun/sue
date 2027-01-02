//! The scenes of the snapshot tour, one file per area of Sue, so that two
//! pieces of work on different areas never edit the same file.
//!
//! [`run`] is the order of the tour. A scene starts where the one before
//! it left Sue, so a new scene goes into its area's file and is called
//! from here at the point where Sue is in the state it needs. A scene
//! that changes something for its picture puts it back before it returns.
//! What scenes cannot be trusted to put back is reset here: notices go
//! after every picture (`Tour::shoot`), and Sue Paint's palettes are put
//! at rest ([`paint_at_rest`]) where a run of scenes moved them.

mod brushes;
mod canvas_feedback;
mod conveniences;
mod crisp;
mod dials;
mod endless;
mod fills;
mod fit;
mod flight;
mod gallery;
mod gauntlet;
mod gauntlet_3d;
mod gpu_compare;
mod hub;
mod icons;
mod menus;
mod p6_brush_rows;
mod p6_tools_a;
mod p6_tools_b;
mod p81_bugs;
mod p81_figures;
mod p82_figures;
mod paint_3d;
mod paint_assets;
mod paint_busy;
mod paint_canvas;
mod paint_canvas_chrome;
mod paint_color;
mod paint_comic;
mod paint_comics;
mod paint_command_bar;
mod paint_cut;
mod paint_cuts;
mod paint_dialogs;
mod paint_dock;
mod paint_engine;
mod paint_export;
mod paint_extras;
mod paint_figure;
mod paint_fill;
mod paint_filters;
mod paint_frames;
mod paint_gradient;
mod paint_handles;
mod paint_jobs;
mod paint_layers;
mod paint_mixer;
mod paint_modifiers;
mod paint_nodes;
mod paint_palettes;
mod paint_polish;
mod paint_print;
mod paint_ramp;
mod paint_redesign_b;
mod paint_saving;
mod paint_start;
mod paint_timeline;
mod paint_tools;
mod paint_touch;
mod paint_vector;
mod paint_view;
mod pixel_art;
mod pixel_files;
mod place;
mod readme;
mod readme_art;
mod scanner;
mod settings;
mod shell;
mod shell_polish;
mod stamps;
mod studio_touch;
mod team;
mod touch_actions;
mod ui_buttons;
mod ui_dialogs;
mod ui_export;
mod ui_inputs;

use sue_core::ReversibleTransaction;
use sue_rice::RiceValue;
use sue_wm::ShellRequest;

use super::Tour;

/// Runs every scene, in the order of the tour.
pub(super) fn run(tour: &mut Tour<'_>) -> Result<(), String> {
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-models") {
        return gauntlet_3d::models(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-3d") {
        return gauntlet_3d::run(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-world") {
        return gauntlet_3d::world_space(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-place") {
        return place::run(tour);
    }
    // `SUE_SNAPSHOT_ONLY=team` runs the scenes of working together.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("team") {
        return team::scenes(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-studio-touch") {
        return studio_touch::run(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-touch-actions") {
        return touch_actions::run(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-touch") {
        return paint_touch::inspection(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("phone-layout") {
        return paint_touch::on_a_computer(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("brushes") {
        return brushes::run(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-stamps") {
        return stamps::run(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-artwork") {
        return flight::run(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-publishing") {
        return gauntlet::publishing(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet-tools") {
        return gauntlet::tools(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gauntlet") {
        return gauntlet::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=scanner` runs the Hand Scanner's and Packages'
    // scenes alone, on a sample canvas, for a quick look at them; they
    // also end the whole tour.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("scanner") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        open_paint(tour);
        tour.settle();
        return scanner::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=mixer` runs the Audio Mixer's scenes alone.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("mixer") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        return paint_mixer::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=export` runs the export dialogs' scenes alone,
    // `export-sequence` the Image Sequence dialog.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("export") {
        return paint_export::scenes(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("export-sequence") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 800, 600)
            });
        open_paint(tour);
        return paint_export::sequence(tour);
    }
    // `SUE_SNAPSHOT_ONLY=nodes` runs the Node Compositor's scenes alone.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("nodes") {
        return paint_nodes::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=conveniences` runs the small conveniences' scenes
    // alone, on a sample canvas.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("conveniences") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        return conveniences::scenes(tour);
    }
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("fills") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        return fills::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=cuts` runs the Cut List's scenes alone.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("cuts") {
        return paint_cuts::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=cut` runs the edit lists' scenes alone.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("cut") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        return paint_cut::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=print` runs the scenes of the plates and CMYK
    // files alone.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("print") {
        return paint_print::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=ramp` runs the Shading Ramp palette's and the
    // Shading dialog's scenes alone.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("ramp") {
        return paint_ramp::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=busy` runs the window about a long edit alone.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("busy") {
        return paint_busy::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=comics` runs the scenes of a comic's pages going
    // out alone.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("comics") {
        return paint_comics::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=frames` shoots the frame border and balloon tools.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("frames") {
        return paint_frames::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=pixel` shoots the pixel art tools.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("pixel") {
        return pixel_art::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=files-pixel` shoots what opens, saves and exports
    // pixel art.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("files-pixel") {
        return pixel_files::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=crisp` shoots vector lines close by, as pixels
    // and as sharp as the screen.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("crisp") {
        return crisp::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=endless` shoots an endless canvas at four depths.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("endless") {
        return endless::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=endless-brushes` paints on one with many brushes
    // and looks at the paint from close by.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("endless-brushes") {
        return endless::brushes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=gpu` compares the canvas composited on the
    // graphics card with the processor's, on the README's pictures.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gpu") {
        return gpu_compare::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=bugs` runs the scenes of the bugs reported
    // against 0.0.8 alone (`bugs-comic`, `bugs-subtool` and `bugs-new`
    // one part of them).
    if let Ok(only) = std::env::var("SUE_SNAPSHOT_ONLY")
        && only.starts_with("bugs")
    {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        open_paint(tour);
        tour.settle();
        return p81_bugs::scenes(tour, &only);
    }
    // `SUE_SNAPSHOT_ONLY=canvas-feedback` shoots the brush size and
    // opacity readouts, the eyedropper's loupe and a lit transform
    // handle in the middle of their gestures, on a sample canvas.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("canvas-feedback") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        open_paint(tour);
        tour.settle();
        return canvas_feedback::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=fit` runs how the interface fits the common
    // window sizes and scales alone (`fit-1366x768@100` one size), on a
    // sample canvas.
    if let Ok(only) = std::env::var("SUE_SNAPSHOT_ONLY")
        && only.starts_with("fit")
    {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        return fit::sizes(tour, &only);
    }
    // `SUE_SNAPSHOT_ONLY=palettes` shoots Sue Paint's palettes with
    // several tools chosen, per size and preset (`palettes-<size>` one
    // size), on a sample canvas.
    if let Ok(only) = std::env::var("SUE_SNAPSHOT_ONLY")
        && only.starts_with("palettes")
    {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        return paint_palettes::scenes(tour, &only);
    }
    // `SUE_SNAPSHOT_ONLY=dialogs` runs Sue Paint's dialogs and the
    // palettes of the redesign's part B alone (`dialogs-1920x1080@100`
    // one size), on a sample canvas.
    if let Ok(only) = std::env::var("SUE_SNAPSHOT_ONLY")
        && only.starts_with("dialogs")
    {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        return paint_redesign_b::sizes(tour, &only);
    }
    // `SUE_SNAPSHOT_ONLY=figures` runs the 3D drawing figures' scenes
    // alone, on a sample canvas.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("figures") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        open_paint(tour);
        tour.settle();
        p81_figures::figures(tour)?;
        return p82_figures::figures(tour);
    }
    // `SUE_SNAPSHOT_ONLY=timeline` runs the timeline's scenes and the
    // exports' alone, on a sample canvas.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("timeline") {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        open_paint(tour);
        tour.settle();
        paint_timeline::timeline(tour)?;
        return paint_jobs::exports(tour);
    }
    // `SUE_SNAPSHOT_ONLY=readme` shoots the README's pictures alone, at
    // 1920 by 1080, with the sample artwork made in code.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("readme") {
        return readme::scenes(tour);
    }
    // `SUE_SNAPSHOT_ONLY=gallery` runs the pictures of the shared widgets
    // alone: their review sheets and dialogs in each built-in preset
    // (named `<scene>-<preset>`), then the gallery page.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("gallery") {
        return widgets_in_every_preset(tour);
    }
    // `SUE_SNAPSHOT_ONLY=shell` runs Sue START, the menu bar, the command
    // palette, Settings, notices and the quit question alone, in three
    // sizes and both presets (`shell-start`, `shell-overlays` a part), on
    // a sample canvas for the quit question.
    if let Ok(only) = std::env::var("SUE_SNAPSHOT_ONLY")
        && only.starts_with("shell")
    {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, 1600, 1200)
            });
        return shell::only(tour, &only);
    }
    // `SUE_SNAPSHOT_ONLY=dials` runs the zoom and rotation dials'
    // scenes alone, on a sample canvas.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("dials") {
        return dials::only(tour);
    }
    // `SUE_SNAPSHOT_ONLY=start` runs Sue START's scenes alone, at 1366 by
    // 768 and 1920 by 1080.
    if std::env::var("SUE_SNAPSHOT_ONLY").as_deref() == Ok("start") {
        return hub::only(tour);
    }
    // 00 to 03. Sue START and what the shell lays over it.
    hub::opening(tour)?;
    // 00n to 00q. Notices: folded, unfolded, under a dialog, on a phone.
    shell_polish::notices(tour)?;
    shell::sue_menu(tour)?;
    shell::command_palette(tour)?;

    // 04 and 05. Settings in a computer's window.
    settings::desktop(tour)?;

    // 08a and 08b. Sue Paint with no canvas open.
    paint_start::desktop(tour)?;

    // 08 to 11. Sue Paint with a sample illustration.
    paint_canvas::sample(tour)?;
    paint_tools::tabs(tour)?;
    paint_layers::history(tour)?;
    paint_tools::first_tab(tour);
    paint_layers::first_tab(tour);
    paint_canvas::launchers(tour)?;
    paint_handles::scenes(tour)?;
    paint_dialogs::galleries(tour)?;
    // Before 08o, whose own steps then replace this scene's undone ones
    // in History, so the scenes after see what they saw before it.
    paint_figure::tool(tour)?;
    paint_canvas::figure(tour)?;
    paint_fill::shrink_selection(tour)?;
    paint_gradient::scenes(tour)?;
    paint_layers::rows(tour)?;
    paint_3d::tool_property(tour)?;
    p81_figures::figures(tour)?;
    p82_figures::figures(tour)?;
    shell::sue_menu_in_paint(tour)?;
    paint_dialogs::menu_and_dialogs(tour)?;
    paint_dialogs::families(tour)?;
    paint_dialogs::pages(tour)?;
    paint_modifiers::scenes(tour)?;
    paint_comic::pages(tour)?;
    paint_comic::frames(tour)?;
    paint_filters::dialogs(tour)?;
    paint_timeline::timeline(tour)?;
    // 11j1 to 11j4. Exports in the background, the render queue, and
    // Export Timelapse.
    paint_jobs::exports(tour)?;
    // 11p1. The default layout with the Timeline docked under the canvas.
    paint_polish::timeline_docked(tour)?;
    paint_view::marks(tour)?;
    paint_canvas_chrome::window(tour)?;
    paint_layers::property(tour)?;
    paint_at_rest(tour);
    paint_color::scenes(tour)?;
    paint_dock::scenes(tour)?;
    // The floating Color Set palette, rolled up, goes back in the dock.
    paint_at_rest(tour);
    paint_command_bar::scenes(tour)?;
    paint_extras::scenes(tour)?;
    paint_assets::scenes(tour)?;
    paint_tools::palettes(tour)?;
    p6_brush_rows::rows(tour)?;
    paint_at_rest(tour);
    // 37a to 37n. Tool Property of the view, pick and move tools, the
    // transform's settings and Change Canvas Size's box on the canvas.
    p6_tools_a::scenes(tour)?;
    // 36p1 to 36p11. Tool Property of the comic, figure, text, ruler and
    // Correct Line sub tools (Phase 6).
    p6_tools_b::tool_rows(tour)?;

    // 12 and 13. Back to the Hub, then into Sue Paint again.
    shell::entering(tour)?;

    // 19b and 31f. Sue START with work on it, languages and the
    // Layout menu.
    hub::lists(tour)?;
    shell::languages(tour)?;
    shell::layouts(tour)?;
    // 19l and 19m. Notices, and the question when quitting.
    shell::overlays(tour)?;

    // 20 to 23. The touch layouts: Sue START and Sue Paint on a phone
    // and on a tablet.
    for (interface, size, prefix) in [
        ("phone", [430_u32, 932_u32], "20-phone"),
        ("tablet", [1180, 820], "22-tablet"),
    ] {
        tour.set("display.interface", RiceValue::Text(interface.to_owned()));
        tour.camera.size = size;
        hub::touch(tour, prefix)?;
        paint_touch::touch(tour, prefix)?;
    }

    // 24 to 26. Settings shaped to each screen. The desktop window's
    // size comes back after its last, small window.
    settings::screens(tour)?;
    tour.camera.size = tour.desktop;

    // 27. The icons: the reference sheet, then every icon.
    icons::contact_sheets(tour)?;

    // 28a and 28b. The buttons and the choices of the design system.
    ui_buttons::sheets(tour)?;
    // 28c to 28g. The inputs and sliders of the component library.
    ui_inputs::sheets(tour)?;
    // 28s and 28t. The dials.
    dials::sheets(tour)?;
    // 29a to 29e. Menus walked with the keyboard, a menu taller than the
    // window, the note of a row and tooltips.
    menus::scenes(tour)?;
    // 28h to 28m. The dialog host, the sheet and the toast stack.
    ui_dialogs::gallery(tour)?;
    // 30. The gallery of the design system: per preset, at 1.5 and 2.0
    // pixels per point and per density, with the focus ring showing.
    gallery::scenes(tour)?;
    // 35a and 35b. Save's question on a canvas from a .clip and from a
    // PNG, Sue Paint's palettes at rest again after the touch layouts.
    paint_at_rest(tour);
    paint_saving::questions(tour)?;
    // 36a to 36d. Sue Paint's export settings, Batch Convert Pictures
    // and Export Animation, Audio.
    paint_export::scenes(tour)?;
    // 28n to 28r. The export settings dialog and the batch list.
    ui_export::scenes(tour)?;
    // 36a and 36b. Picked vector lines and Vector magnet, last, since
    // their steps stay in Sue Paint's history.
    paint_vector::scenes(tour)?;
    // 08s. A pen line painted by the brush engine, after everything.
    paint_engine::pen_stroke(tour)?;
    // 08x. A line of each family of brushes, after 08s.
    paint_engine::brush_strokes(tour)?;
    // 81a to 81e. The Hand Scanner and Packages, after everything: they
    // put their own center over the packages folder.
    paint_at_rest(tour);
    scanner::scenes(tour)?;
    Ok(())
}

/// The review sheets, dialogs, menus and tooltips of the shared widgets
/// in each built-in preset, then the gallery page (which shows every
/// preset itself).
fn widgets_in_every_preset(tour: &mut Tour<'_>) -> Result<(), String> {
    for preset in sue_rice::builtin_presets() {
        {
            let rice = &mut tour.runtime.engine.world.rice;
            preset
                .transaction(rice)
                .apply(rice)
                .map_err(|error| error.to_string())?;
        }
        tour.settle();
        let from = tour.written.len();
        ui_buttons::sheets(tour)?;
        ui_inputs::sheets(tour)?;
        dials::sheets(tour)?;
        ui_dialogs::gallery(tour)?;
        menus::scenes(tour)?;
        for path in &mut tour.written[from..] {
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_owned();
            let named = path.with_file_name(format!("{stem}-{}.png", preset.id));
            std::fs::rename(&*path, &named).map_err(|error| error.to_string())?;
            *path = named;
        }
    }
    gallery::scenes(tour)
}

/// Puts Sue Paint's palettes at rest: the workspace of the layout style
/// (no palette floating, rolled up or brought out by an earlier scene,
/// the Timeline closed), no dialog, menu or popover, and its palettes on
/// the tabs they open with. Sue Paint comes to the front.
fn paint_at_rest(tour: &mut Tour<'_>) {
    tour.paint_go(&["dialog/close", "bar/close", "dock/menu"]);
    tour.paint_command("window.workspace.reset");
    tour.paint_go(&["tab/tool/1", "tab/layer/0"]);
    tour.settle();
}

/// Goes back to Sue START.
fn to_the_hub(tour: &mut Tour<'_>) {
    tour.request(ShellRequest::Hub);
}

/// Opens Sue Paint.
fn open_paint(tour: &mut Tour<'_>) {
    tour.request(ShellRequest::Open(tour.paint.clone()));
}
