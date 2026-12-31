//! Scenes of the exports that run in the background: the notice of one
//! running, with its progress and Cancel, the notice when it is done,
//! the render queue, and Export Timelapse with its preview (CTV-7).

use sue_wm::{FilePick, ShellRequest};

use super::super::Tour;

/// 11j1. An animated GIF exporting in the background: its notice, with
/// the progress and Cancel. 11j2. Done: where it went, and Show in
/// Folder. 11j4. The render queue. 11j3. Export Timelapse: the preview
/// playing the drawing in the video's shape, here 16:9. Sue is left as it
/// was found.
pub(super) fn exports(tour: &mut Tour<'_>) -> Result<(), String> {
    let folder = tour.home.join("exports");
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let gif = folder.join("Walk.gif");
    // Held before it writes, so the picture shows it running.
    sue_paint::hold_exports_to(&folder, true);
    tour.request(ShellRequest::Picked {
        pick: FilePick::save(Some(tour.paint.clone()), "anim-gif", "Export", "x"),
        path: gif.clone(),
    });
    // How far it got: the desktop's timer reads it; here the tour does.
    let start = sue_core::clock::Instant::now();
    while tour
        .runtime
        .transfers
        .list()
        .first()
        .is_some_and(|transfer| !matches!(transfer.state, sue_wm::TransferState::Running(fraction) if fraction > 0.5))
        && start.elapsed() < std::time::Duration::from_secs(30)
    {
        tour.runtime.transfers.poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    tour.shoot("11j1-sue-paint-export-running")?;
    sue_paint::hold_exports_to(&folder, false);
    while tour.runtime.transfers.poll() && start.elapsed() < std::time::Duration::from_secs(60) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    tour.shoot("11j2-sue-paint-export-done")?;
    tour.runtime.shell.clear_notices();
    queue(tour, &folder)?;
    let _ = std::fs::remove_dir_all(&folder);

    // A recorded timelapse, and its export dialog in a wide shape. The
    // frames are kept as recording keeps them, without the switch, so
    // History stays as it was.
    let picture = tour
        .runtime
        .applets
        .get(&tour.paint)
        .and_then(|applet| applet.focus())
        .ok_or("a canvas is open")?;
    let frames =
        sue_paint::timelapse::folder(&tour.runtime.engine.catalog.folders["paint"], picture);
    let flat = sue_paint::composite::flatten(
        &tour.runtime.engine.world.arena,
        picture,
        sue_paint::composite::RenderOptions::default(),
    )
    .ok_or("the canvas flattens")?;
    for index in 0..3 {
        sue_paint::timelapse::capture(
            &frames,
            index,
            flat.bytes().unwrap_or_default(),
            [flat.width(), flat.height()],
        )?;
    }
    tour.paint_command("file.timelapse.export");
    tour.paint_go(&["dialog/timelapse-wide"]);
    tour.shoot("11j3-sue-paint-export-timelapse")?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    let _ = std::fs::remove_dir_all(&frames);
    Ok(())
}

/// 11j4. The render queue with one export that found another file in its
/// place, one that is done, one that runs and one that waits.
fn queue(tour: &mut Tour<'_>, folder: &std::path::Path) -> Result<(), String> {
    let add = |tour: &mut Tour<'_>, purpose: &str, name: &str| {
        tour.paint_go(&["dialog/add-to-queue"]);
        tour.request(ShellRequest::Picked {
            pick: FilePick::save(Some(tour.paint.clone()), purpose, "Export", "x"),
            path: folder.join(name),
        });
    };
    // The tour's clock barely moves while real time goes by, so it looks
    // again and again until the work is as far as the picture needs.
    let wait = |tour: &mut Tour<'_>, done: &dyn Fn() -> bool| {
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            tour.settle();
            if done() {
                break;
            }
        }
        tour.settle();
    };
    let (changed, running) = (folder.join("Teaser.gif"), folder.join("Walk.webp"));
    let kept = tour.home.with_file_name("data").join("work/queue");
    let begun = || {
        std::fs::read_dir(&kept)
            .is_ok_and(|jobs| jobs.flatten().any(|job| job.path().join("tries").exists()))
    };
    sue_paint::hold_export_starts(&changed, true);
    add(tour, "anim-gif", "Teaser.gif");
    wait(tour, &begun);
    std::fs::write(&changed, "another").map_err(|error| error.to_string())?;
    sue_paint::hold_export_starts(&changed, false);
    sue_paint::hold_exports_to(&running, true);
    let small = folder.join("Walk small.gif");
    add(tour, "anim-gif", "Walk small.gif");
    add(tour, "anim-gif", "Walk.webp");
    add(tour, "anim-sequence", "Walk.png");
    wait(tour, &|| small.exists());
    wait(tour, &begun);
    tour.runtime.shell.clear_notices();
    tour.shoot("11j4-sue-paint-render-queue")?;
    sue_paint::hold_exports_to(&running, false);
    wait(tour, &|| running.exists());
    tour.runtime.shell.clear_notices();
    // The queue is a window: the scenes after it are without.
    tour.camera.input.push(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    tour.settle();
    Ok(())
}
