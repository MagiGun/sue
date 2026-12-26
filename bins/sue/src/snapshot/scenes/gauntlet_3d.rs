//! Offscreen 3D checks on a clean sheet, with a real movable figure.
//! Keep these out of the ordinary snapshot sweep and its undo history.

use super::{Tour, paint_handles};
use egui::{Event, Key, Modifiers, vec2};
use std::time::Duration;
use sue_core::clock::Instant;
use sue_paint::{doc, three};
use sue_rice::RiceValue;
use sue_wm::ArenaEdit;

fn frame(tour: &mut Tour<'_>) -> egui::FullOutput {
    let mut out = tour.camera.frame(&mut tour.runtime);
    tour.camera
        .painter
        .apply_textures(std::mem::take(&mut out.textures_delta));
    out
}

fn escape(tour: &mut Tour<'_>) {
    for pressed in [true, false] {
        tour.camera.input.push(vec![Event::Key {
            key: Key::Escape,
            physical_key: Some(Key::Escape),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }
    tour.settle();
}

fn wait(tour: &mut Tour<'_>, label: &str) -> Result<(), String> {
    let start = Instant::now();
    loop {
        if super::paint_3d::drawn_at(&frame(tour), label).is_some() {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(12) {
            tour.shoot_entering("pose-wait", 1)?;
            return Err(format!("No {label} in the pose library"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let Some(at) = paint_handles::shown(tour, name) else {
        tour.shoot_entering("pose-missing", 1)?;
        return Err(format!("Missing {name}"));
    };
    tour.camera.click(at);
    for _ in 0..5 {
        frame(tour);
    }
    Ok(())
}

fn ready(tour: &mut Tour<'_>, marker: &str) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(15);
    for _ in 0..5 {
        frame(tour);
    }
    while paint_handles::shown(tour, marker).is_none() {
        if Instant::now() > until {
            tour.shoot_entering("preview-wait", 1)?;
            return Err(format!("Preview did not finish: {marker}"));
        }
        frame(tour);
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

pub(super) fn run(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1440, 900];
    let (picture, _, _) = tour
        .runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            super::readme_art::new_picture(cx, "Gesture study", 896, 1024)
        })
        .ok_or("No page")?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("view.fit");
    tour.paint_command("layer.new.figure");
    tour.settle();
    let layer = *three::scene::layers(&tour.runtime.engine.world.arena, picture)
        .first()
        .ok_or("No drawing figure")?;
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let mut camera = three::View3D::of(cx.world.arena.get_by_id(layer).ok()?);
            camera.yaw = 24.;
            camera.pitch = 7.;
            camera.distance = 3.55;
            camera.light_height = 48.;
            camera.floor = true;
            let view = three::set_view(&cx.world.arena, layer, &camera, "Studio view")?;
            cx.apply(ArenaEdit(view)).ok()
        })
        .ok_or("No 3D camera")?;
    tour.paint_go(&["tab/tool/1"]);
    tour.paint_command("figure.preset.24");
    tour.runtime.shell.clear_notices();
    tour.settle();
    tour.shoot_entering("pose-canvas", 10)?;
    let path = tour.dir.join("Gesture study.sue");
    if path.exists() {
        return Err("Existing figure study".to_owned());
    }
    tour.runtime.save_project_to(&path)?;
    tour.runtime.shell.clear_notices();
    tour.paint_command("figure.preset.0");
    tour.settle();
    click(tour, "mark.figure.left-hand")?;
    tour.shoot_entering("pose-grip", 10)?;
    let before = paint_handles::shown(tour, "mark.figure.left-hand").ok_or("Missing wrist")?;
    click(tour, "mark.figure.focus-hand")?;
    tour.shoot_entering("pose-hand-detail", 10)?;
    let detail =
        paint_handles::shown(tour, "mark.figure.left-hand").ok_or("Missing focused wrist")?;
    if before.distance(detail) < 10. {
        return Err("Hand focus did not reframe the wrist".to_owned());
    }
    click(tour, "mark.figure.restore-view")?;
    let after =
        paint_handles::shown(tour, "mark.figure.left-hand").ok_or("Missing restored wrist")?;
    if before.distance(after) > 0.5 {
        return Err("Restoring the canvas moved the wrist".to_owned());
    }
    if let Some(hand) = paint_handles::shown(tour, "mark.figure.left-hand") {
        paint_handles::drag(tour, hand, hand + vec2(36., -82.));
        tour.shoot_entering("pose-reach", 10)?;
    }
    tour.paint_command("figure.library");
    for _ in 0..10 {
        frame(tour);
    }
    click(tour, "mark.poses.entry.3")?;
    wait(tour, "Apply pose")?;
    // Only visible thumbnails request work. Allow them to arrive in
    // order on a slow processor before capturing the gallery.
    ready(tour, "mark.poses.ready")?;
    tour.shoot_entering("pose-library", 5)?;
    escape(tour);
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/sue-picture/tests/fixtures/gesture.bvh");
    if fixture.is_file() {
        tour.paint_command("figure.motion");
        if !tour
            .runtime
            .answer_pick(&fixture, &mut tour.camera.painter, tour.camera.now)
        {
            return Err("BVH did not request a file".to_owned());
        }
        wait(tour, "gesture.bvh")?;
        tour.runtime.shell.clear_notices();
        for _ in 0..6 {
            frame(tour);
        }
        for _ in 0..12 {
            click(tour, "mark.poses.forward")?;
        }
        wait(tour, "Apply pose")?;
        ready(tour, "mark.poses.ready")?;
        tour.shoot_entering("pose-motion", 5)?;
        escape(tour);
    }
    tour.paint_command("figure.views");
    let start = Instant::now();
    while paint_handles::shown(tour, "mark.views.ready").is_none() {
        frame(tour);
        if start.elapsed() > Duration::from_secs(12) {
            tour.shoot_entering("posed-views-wait", 3)?;
            return Err("All Sides View did not finish".to_owned());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    for pressed in [true, false] {
        tour.camera.input.push(vec![Event::Key {
            key: Key::Num3,
            physical_key: Some(Key::Num3),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }
    wait(tour, "Use as Camera")?;
    tour.shoot_entering("pose-views", 6)?;
    escape(tour);
    tour.paint_command("figure.lines_tones");
    tour.shoot_entering("pose-ink", 10)?;
    escape(tour);
    tour.paint_command("figure.camera.ruler");
    tour.shoot_entering("pose-ruler", 8)?;
    tour.paint_command("edit.undo");
    tour.runtime.shell.clear_notices();
    tour.set("display.interface", RiceValue::Text("tablet".to_owned()));
    tour.set(
        sue_paint::simple::MODE_KEY,
        RiceValue::Text("studio".to_owned()),
    );
    tour.camera.size = [1180, 820];
    tour.paint_command("view.fit");
    tour.shoot_entering("pose-tablet", 12)?;
    tour.set("display.interface", RiceValue::Text("phone".to_owned()));
    tour.camera.size = [390, 844];
    tour.paint_go(&["sheet/close"]);
    tour.paint_command("view.fit");
    tour.shoot_entering("pose-phone", 12)?;
    tour.paint_command("figure.library");
    ready(tour, "mark.poses.ready")?;
    tour.shoot_entering("pose-library-phone", 5)?;
    click(tour, "mark.poses.entry.3")?;
    ready(tour, "mark.poses.ready")?;
    tour.shoot_entering("pose-choice-phone", 5)?;
    for (size, name) in [
        ([320, 568], "pose-library-small"),
        ([640, 320], "pose-library-wide"),
    ] {
        tour.camera.size = size;
        ready(tour, "mark.poses.ready")?;
        tour.shoot_entering(name, 6)?;
    }
    escape(tour);
    tour.camera.size = [390, 844];
    tour.paint_command("figure.views");
    ready(tour, "mark.views.ready")?;
    tour.shoot_entering("pose-views-phone", 5)?;
    tour.camera.size = [640, 320];
    ready(tour, "mark.views.ready")?;
    tour.shoot_entering("pose-views-wide", 5)?;
    escape(tour);
    if !doc::layers(&tour.runtime.engine.world.arena, picture)
        .iter()
        .any(|entry| entry.id == layer)
    {
        return Err("Lost drawing figure".to_owned());
    }
    Ok(())
}

/// A real Open response, so these checks use the same import, material
/// registration and save paths as a file chosen by an artist.
pub(super) fn models(tour: &mut Tour<'_>) -> Result<(), String> {
    let path = std::env::var_os("SUE_3D_FIXTURE")
        .map(std::path::PathBuf::from)
        .ok_or("Set SUE_3D_FIXTURE")?;
    let name = path.file_stem().and_then(|s| s.to_str()).ok_or("No name")?;
    let vrm = path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("vrm"));
    let brush = name == "Kingfisher Teapot - Studio";
    let [w, h] = if vrm { [760, 940] } else { [1152, 896] };
    tour.camera.size = [1540, 980];
    let (picture, _, _) = tour
        .runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            super::readme_art::new_picture(cx, name, w, h)
        })
        .ok_or("No picture")?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("view.fit");
    tour.paint_command("file.import.3d");
    tour.settle();
    if !tour
        .runtime
        .answer_pick(&path, &mut tour.camera.painter, tour.camera.now)
    {
        return Err("No model file requested".to_owned());
    }
    tour.settle();
    let Some(&layer) = three::scene::layers(&tour.runtime.engine.world.arena, picture).first()
    else {
        tour.shoot_entering("model-import-failed", 5)?;
        return Err(format!("No model imported from {name}"));
    };
    tour.runtime.shell.clear_notices();
    tour.paint_go(&["tab/tool/1"]);
    tour.paint_command("view.fit");
    tour.settle();
    tour.shoot_entering("model-open", 6)?;
    if vrm {
        tour.paint_command("figure.library");
        ready(tour, "mark.poses.ready")?;
        click(tour, "mark.poses.entry.3")?;
        ready(tour, "mark.poses.ready")?;
        wait(tour, "Apply pose")?;
        tour.shoot_entering("model-pose", 5)?;
        let at = super::paint_3d::drawn_at(&frame(tour), "Apply pose")
            .ok_or("No pose acceptance")?
            .center();
        let depth = tour.runtime.engine.history.depth();
        tour.camera.click(at);
        tour.settle();
        if tour.runtime.engine.history.depth() != depth + 1 {
            return Err("Pose did not commit once".to_owned());
        }
    }
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let mut camera = three::View3D::of(cx.world.arena.get_by_id(layer).ok()?);
            camera.yaw = if vrm {
                28.
            } else if brush {
                41.
            } else {
                35.
            };
            camera.pitch = if vrm {
                7.
            } else if brush {
                13.
            } else {
                20.
            };
            camera.distance = if vrm { 3.75 } else { 3.5 };
            camera.light_height = 49.;
            camera.floor = true;
            camera.follow_light = true;
            camera.ambient = 0.42;
            camera.style = 0;
            let view = three::set_view(&cx.world.arena, layer, &camera, "Studio light")?;
            cx.apply(ArenaEdit(view)).ok()
        })
        .ok_or("No view")?;
    tour.settle();
    let save = tour.dir.join(format!("{name}.sue"));
    if save.exists() {
        return Err("Existing study".to_owned());
    }
    tour.runtime.save_project_to(&save)?;
    tour.runtime.shell.clear_notices();
    tour.shoot_entering("model-camera", 8)?;
    tour.paint_command("figure.views");
    ready(tour, "mark.views.ready")?;
    tour.shoot_entering("model-views", 4)?;
    escape(tour);
    if !vrm {
        tour.paint_command("figure.lines_tones");
        tour.shoot_entering("model-lines", 18)?;
        escape(tour);
        let mut chosen = None;
        for _ in 0..6 {
            if let Some(at) = super::paint_3d::drawn_at(&frame(tour), "Paint on model") {
                chosen = Some(at.center());
            }
        }
        if let Some(at) = chosen {
            tour.camera.click(at);
            tour.settle();
            tour.shoot_entering("model-brush", 6)?;
            if brush {
                let center = tour
                    .runtime
                    .applets
                    .get(&sue_wm::AppletId::new(sue_paint::ID).expect("a valid id"))
                    .and_then(|applet| applet.notice_room())
                    .ok_or("No canvas")?
                    .center();
                let depth = tour.runtime.engine.history.depth();
                paint_handles::drag(tour, center + vec2(-50., 48.), center + vec2(54., 14.));
                tour.shoot_entering("model-painted", 8)?;
                let arena = &tour.runtime.engine.world.arena;
                let model = three::model_of(arena, layer).ok_or("Lost material")?;
                if !three::paint::has_paint(arena, model)
                    || tour.runtime.engine.history.depth() != depth + 1
                {
                    return Err("Surface stroke did not paint a material in one step".to_owned());
                }
                tour.paint_command("edit.undo");
                tour.settle();
                if three::paint::has_paint(&tour.runtime.engine.world.arena, model) {
                    return Err("Undo left paint behind".to_owned());
                }
            }
        } else if brush {
            return Err("No paint toggle on the teapot".to_owned());
        }
    }
    let picture = &tour.runtime.engine.world.arena;
    let bytes = doc::raster(picture, layer)
        .and_then(|r| r.bytes())
        .ok_or("No model image")?
        .to_vec();
    let file = std::fs::read(&save).map_err(|e| e.to_string())?;
    tour.runtime.open_project(&save, &file)?;
    tour.settle();
    let reopened = &tour.runtime.engine.world.arena;
    if three::model_of(reopened, layer).is_none()
        || doc::raster(reopened, layer)
            .and_then(|r| r.bytes())
            .is_none_or(|b| b != bytes.as_slice())
    {
        return Err("Reopened 3D reference failed the image check".to_owned());
    }
    Ok(())
}

pub(super) fn world_space(tour: &mut Tour<'_>) -> Result<(), String> {
    let folder = std::env::var_os("SUE_WORLD_TRIAL").ok_or("Missing SUE_WORLD_TRIAL")?;
    let path = std::path::Path::new(&folder).join("Snow Pass.sue");
    let file = std::fs::read(&path).map_err(|e| e.to_string())?;
    tour.camera.size = [1440, 900];
    tour.runtime.open_project(&path, &file)?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("layer.world.return");
    tour.paint_command("view.fit");
    tour.runtime.shell.clear_notices();
    tour.shoot_entering("world-canvas", 12)?;
    let button =
        super::paint_3d::drawn_at(&frame(tour), "New plane").ok_or("New plane is not visible")?;
    tour.camera.click(button.center());
    tour.shoot_entering("world-drawing", 10)?;
    let back = super::paint_3d::drawn_at(&frame(tour), "Back to World Space")
        .ok_or("No return button on the drawing")?;
    tour.camera.click(back.center());
    tour.settle();
    tour.paint_command("edit.undo");
    tour.settle();
    tour.set("display.interface", RiceValue::Text("tablet".to_owned()));
    tour.set(
        sue_paint::simple::MODE_KEY,
        RiceValue::Text("studio".to_owned()),
    );
    tour.camera.size = [1180, 820];
    tour.paint_command("view.fit");
    tour.shoot_entering("world-tablet", 10)?;
    tour.set("display.interface", RiceValue::Text("phone".to_owned()));
    tour.camera.size = [390, 844];
    tour.paint_go(&["sheet/close"]);
    tour.paint_command("view.fit");
    tour.shoot_entering("world-phone", 12)?;
    tour.paint_command("layer.world.return");
    tour.shoot_entering("world-phone-tools", 10)
}
