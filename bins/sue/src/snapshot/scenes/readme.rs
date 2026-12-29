//! Pictures for the README: `SUE_SNAPSHOT_ONLY=readme` shoots Sue at 1920
//! by 1080 with the sample artwork of `readme_art` open. `docs/media` keeps
//! `paint`, `comic`, `animation`, `layout` and `start` under these names.
//! `workspace` and `figure-3d` are for other pages about Sue. The banner,
//! `depth` and `devices` were made by hand from a project drawn in Sue.

use egui::{Pos2, pos2};
use sue_core::{EntityId, PixelFormat, RasterTile2D};
use sue_wm::{AppletContext, ArenaEdit};

use super::super::Tour;
use super::readme_art;

/// Runs `make` on Sue's arena and history.
fn make<R>(tour: &mut Tour<'_>, make: impl FnOnce(&mut AppletContext<'_>) -> R) -> R {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, make)
}

/// Drags the pointer from `from` to `to` with the primary button.
fn drag(tour: &mut Tour<'_>, from: Pos2, to: Pos2) {
    let button = |at, pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let input = &mut tour.camera.input;
    input.push(vec![egui::Event::PointerMoved(from)]);
    input.push(vec![button(from, true)]);
    for step in 1..=24 {
        let t = step as f32 / 24.0;
        input.push(vec![egui::Event::PointerMoved(from + (to - from) * t)]);
    }
    input.push(vec![button(to, false)]);
    tour.settle();
}

/// Moves the pointer off the window, so nothing shows under it.
fn pointer_away(tour: &mut Tour<'_>) {
    tour.camera.input.push(vec![egui::Event::PointerGone]);
    tour.settle();
}

/// Writes `raster` into the home folder as `name`.png and puts it on
/// Sue START's list, opened `ago` seconds before now.
fn remember(
    tour: &mut Tour<'_>,
    raster: &RasterTile2D,
    name: &str,
    ago: u64,
) -> Result<(), String> {
    let path = tour.home.join(format!("{name}.png"));
    std::fs::write(&path, sue_io::encode_png(raster)?).map_err(|error| error.to_string())?;
    let mut work = sue_wm::WorkList::open(tour.runtime.engine.paths.data_dir.join("work"));
    work.remember(
        &path,
        true,
        Some(tour.paint.clone()),
        sue_wm::unix_now().saturating_sub(ago),
    )
    .map_err(|error| error.to_string())
}

/// `picture` flattened.
fn flat(tour: &Tour<'_>, picture: EntityId) -> Result<RasterTile2D, String> {
    readme_art::flattened(&tour.runtime.engine.world.arena, picture)
        .ok_or_else(|| "a picture could not be flattened".to_owned())
}

/// `raster` with every pixel changed by `change` (straight RGB, 0 to 1).
fn recolored(
    raster: &RasterTile2D,
    change: impl Fn([f32; 3]) -> [f32; 3],
) -> Result<RasterTile2D, String> {
    let bytes = raster.bytes().ok_or("no pixels")?;
    let out: Vec<u8> = bytes
        .chunks(4)
        .flat_map(|pixel| {
            let rgb = [pixel[0], pixel[1], pixel[2]].map(|value| f32::from(value) / 255.0);
            let [r, g, b] = change(rgb).map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
            [r, g, b, pixel[3]]
        })
        .collect();
    RasterTile2D::from_bytes(raster.width(), raster.height(), PixelFormat::Rgba8, out)
        .map_err(|error| error.to_string())
}

/// The part `[x, y, width, height]` of `raster`.
fn cropped(
    raster: &RasterTile2D,
    [x0, y0, width, height]: [u32; 4],
) -> Result<RasterTile2D, String> {
    let bytes = raster.bytes().ok_or("no pixels")?;
    let row = raster.width() as usize * 4;
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in y0..y0 + height {
        let at = y as usize * row + x0 as usize * 4;
        out.extend_from_slice(&bytes[at..at + width as usize * 4]);
    }
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, out)
        .map_err(|error| error.to_string())
}

/// Every picture of the README, in the order of its sections.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1920, 1080];
    tour.camera.scale = 1.0;
    let (dusk, _highlights, _ink) =
        make(tour, readme_art::dusk).ok_or("the landscape could not be made")?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("view.fit");
    tour.paint_command("tool.pick.pen");
    pointer_away(tour);
    tour.shoot("workspace")?;

    // Painting, up close: the trees, the sun and the water, a
    // color taken from the sky, the watercolor brush on Highlights.
    tour.paint_command("view.zoom_in");
    tour.paint_command("view.zoom_in");
    tour.paint_command("tool.hand");
    tour.settle();
    drag(tour, pos2(900.0, 500.0), pos2(1085.0, 447.0));
    tour.paint_command("tool.eyedropper");
    tour.settle();
    tour.camera.click(pos2(1230.0, 520.0));
    tour.settle();
    tour.paint_command("tool.pick.brush");
    pointer_away(tour);
    tour.shoot("paint")?;

    // The comic page, with the Text tool on its caption.
    let page = make(tour, readme_art::comic).ok_or("the comic page could not be made")?;
    tour.settle();
    tour.paint_command("view.fit");
    // Black, taken from Pip's ink.
    tour.paint_command("tool.eyedropper");
    tour.settle();
    tour.camera.click(pos2(1050.0, 566.0));
    tour.settle();
    tour.paint_command("tool.pick.text");
    for _ in 0..3 {
        tour.paint_command("layer.select_below");
    }
    pointer_away(tour);
    tour.shoot("comic")?;

    // The animation, on the timeline with onion skin.
    let ball = make(tour, |cx| {
        let ball = readme_art::bounce(cx)?;
        let onion = sue_paint::anim::Onion {
            before: 2,
            after: 2,
            mode: 1,
            before_color: [70, 110, 235],
            after_color: [40, 170, 95],
            opacity: Some((0.5, 0.2)),
        };
        let edit = sue_paint::doc::set(ball, sue_paint::anim::ONION, onion.to_text());
        cx.apply(ArenaEdit(edit)).ok()?;
        Some(ball)
    })
    .ok_or("the animation could not be made")?;
    tour.settle();
    tour.paint_command("window.timeline");
    tour.paint_command("anim.onion");
    tour.paint_command("anim.first");
    for _ in 0..6 {
        tour.paint_command("anim.next");
    }
    tour.paint_command("view.fit");
    tour.paint_command("tool.pick.pencil");
    pointer_away(tour);
    tour.shoot("animation")?;
    super::paint_at_rest(tour);

    // A 3D figure posed on the canvas, with construction lines over it.
    let pose = make(tour, readme_art::pose_study).ok_or("the study could not be made")?;
    tour.settle();
    tour.paint_command("layer.new.figure");
    tour.paint_command("figure.preset.3");
    let figure = sue_paint::doc::layers(&tour.runtime.engine.world.arena, pose)
        .last()
        .map(|info| info.id)
        .ok_or("the figure has no layer")?;
    tour.settle();
    make(tour, |cx| readme_art::sketch_over(cx, pose, figure));
    tour.settle();
    // The figure picked, its pose and Tool Property in sight.
    tour.paint_command("tool.operation");
    tour.paint_go(&["tab/tool/1"]);
    tour.paint_command("view.fit");
    tour.paint_command("view.zoom_in");
    pointer_away(tour);
    tour.shoot("figure-3d")?;

    // The landscape again, the palettes moved.
    tour.paint_command("window.canvas.0");
    super::paint_at_rest(tour);
    tour.paint_go(&[
        "dock/put/tool/top",
        "dock/put/tool_property/tab/sub_tool",
        "dock/put/brush_size/tab/color",
    ]);
    tour.settle();
    tour.paint_command("view.fit");
    tour.paint_command("tool.pick.pen");
    pointer_away(tour);
    tour.shoot("layout")?;
    super::paint_at_rest(tour);

    // Sue START with these works on it, and a few versions of them.
    let dusk_flat = flat(tour, dusk)?;
    let night = recolored(&dusk_flat, |[r, g, b]| {
        let light = 0.3 * r + 0.5 * g + 0.2 * b;
        [
            light * 0.45 + r * 0.1,
            light * 0.55 + g * 0.12,
            light * 0.9 + b * 0.25,
        ]
    })?;
    let pines = recolored(&cropped(&dusk_flat, [0, 420, 1200, 900])?, |[r, g, b]| {
        let light = (0.3 * r + 0.55 * g + 0.15 * b).powf(0.8);
        [light * 1.02, light, light * 0.95]
    })?;
    let morning = recolored(&dusk_flat, |[r, g, b]| {
        [0.25 + r * 0.7, 0.3 + g * 0.7, 0.35 + b * 0.65]
    })?;
    let works = [
        (dusk_flat, "Dusk at the Lake"),
        (flat(tour, page)?, "The Kite"),
        (flat(tour, ball)?, "Bouncing Ball"),
        (flat(tour, pose)?, "Pose Study"),
        (night, "Lake at Night"),
        (pines, "Pines, Ink Study"),
        (morning, "Morning Haze"),
    ];
    for (index, (raster, name)) in works.iter().enumerate() {
        let ago = 240 + 3_600 * index as u64 * (index as u64 + 1);
        remember(tour, raster, name, ago)?;
    }
    super::open_paint(tour);
    tour.settle();
    super::to_the_hub(tour);
    super::hub::thumbnails(tour);
    tour.runtime.shell.clear_notices();
    pointer_away(tour);
    tour.shoot("start")
}
