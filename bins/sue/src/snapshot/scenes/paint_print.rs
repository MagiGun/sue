//! `SUE_SNAPSHOT_ONLY=print`: what a printer asks for, with a small press
//! profile of Sue's own loaded: Color Profile Preview Settings, the menu,
//! the plates, the ink over the limit, the C, M, Y and K sliders and a
//! TIFF exported in CMYK.

use sue_wm::{FilePick, ShellRequest};

use super::super::Tour;
use super::paint_dialogs::click;

/// Every scene, on a sample canvas of its own.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1600, 1200)
        });
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    let path = tour.home.join("Test press.icc");
    let icc = include_bytes!("../../../../../crates/sue-io/src/press/test-press.icc");
    std::fs::write(&path, icc).map_err(|error| error.to_string())?;
    tour.paint_command("view.profile_settings");
    tour.settle();
    tour.request(ShellRequest::Picked {
        pick: FilePick::open(Some(tour.paint.clone()), "press-profile", "CMYK"),
        path,
    });
    tour.settle();
    click(tour, "Use CMYK for Print, PDF, TIFF and Photoshop files")?;
    tour.shoot("print-settings")?;
    click(tour, "OK")?;
    tour.paint_go(&["menu/View"]);
    tour.settle();
    click(tour, "Color Profile")?;
    tour.shoot("print-menu")?;
    tour.paint_go(&["dialog/close"]);
    for plate in ["magenta", "black", "over"] {
        tour.paint_command(&format!("view.plate.{plate}"));
        tour.shoot(&format!("print-plate-{plate}"))?;
    }
    tour.paint_command("view.plate.over");
    tour.shoot("print-proof")?;
    tour.paint_command("view.profile_preview");
    tour.paint_go(&["tab/color/1"]);
    tour.settle();
    click(tour, "CMYK")?;
    tour.shoot("print-sliders")?;
    tour.paint_command("file.export.tif");
    tour.shoot("print-export")?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    Ok(())
}
