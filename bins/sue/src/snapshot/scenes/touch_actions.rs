//! Real mobile context-button interactions, including a settings
//! sheet kept open while the phone rotates.
use super::Tour;
use sue_rice::RiceValue;

fn press(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let shown = sue_paint::shown_buttons(&tour.camera.ctx);
    let at = shown
        .iter()
        .find(|(id, _)| id == name)
        .map(|(_, rect)| rect.center())
        .ok_or_else(|| format!("No {name} in {shown:?}"))?;
    tour.camera.click(at);
    Ok(())
}

pub(super) fn run(tour: &mut Tour<'_>) -> Result<(), String> {
    super::stamps::create(tour)?;
    tour.set("display.interface", RiceValue::Text("phone".to_owned()));
    tour.set(
        sue_paint::simple::MODE_KEY,
        RiceValue::Text("studio".to_owned()),
    );
    tour.camera.size = [390, 844];
    super::open_paint(tour);
    tour.settle();
    tour.paint_command("tool.pick.brush");
    tour.paint_command("view.fit");
    tour.runtime.shell.clear_notices();
    for (name, size) in [
        ("portrait", [390, 844]),
        ("small", [320, 568]),
        ("short", [640, 320]),
        ("landscape", [844, 390]),
    ] {
        tour.camera.size = size;
        tour.paint_go(&["keys/right", "keys/open"]);
        tour.shoot_entering(&format!("{name}-keys"), 12)?;
        tour.paint_go(&["sheet/close"]);
        tour.paint_command("select.all");
        tour.shoot_entering(&format!("{name}-actions"), 12)?;
        tour.paint_command("select.none");
    }
    tour.camera.size = [390, 844];
    super::place::fish(tour)?;
    tour.request(sue_wm::ShellRequest::Picked {
        pick: sue_wm::FilePick::open(Some(tour.paint.clone()), "place-image", "Place Image"),
        path: tour.dir.join("Vermilion koi.png"),
    });
    tour.runtime.shell.clear_notices();
    tour.shoot_entering("portrait-placed", 10)?;
    press(tour, "launcher.place.transform")?;
    tour.shoot_entering("portrait-transform", 8)?;
    press(tour, "launcher.transform.settings")?;
    tour.shoot_entering("portrait-details", 14)?;
    tour.camera.size = [640, 320];
    tour.shoot_entering("short-details", 10)?;
    tour.paint_command("edit.transform.cancel");
    tour.shoot_entering("short-back", 8)?;
    tour.camera.size = [320, 568];
    tour.paint_command("select.all");
    tour.shoot_entering("small-selection", 8)?;
    press(tour, "launcher.more")?;
    tour.shoot_entering("small-overflow", 14)?;
    press(tour, "menu.launcher.settings")?;
    tour.shoot_entering("small-configure", 16)?;
    tour.camera.size = [640, 320];
    tour.shoot_entering("short-configure", 14)?;
    Ok(())
}
