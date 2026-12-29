//! Scenes of Sue START: the page of recent projects.

use sue_wm::ShellRequest;

use super::super::Tour;
use super::to_the_hub;

/// Lets Sue START's pictures finish, so the cards show them.
pub(super) fn thumbnails(tour: &mut Tour<'_>) {
    for _ in 0..200 {
        tour.settle();
        if !tour.runtime.shell.hub_working() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    tour.settle();
}

/// Applies the built-in preset `id`, as one step of the history.
pub(super) fn wear(tour: &mut Tour<'_>, id: &str) -> Result<(), String> {
    let preset = sue_rice::builtin_presets()
        .into_iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| format!("no {id} preset"))?;
    let txn = preset.transaction(&tour.runtime.engine.world.rice);
    tour.runtime
        .engine
        .history
        .apply(&mut tour.runtime.engine.world, sue_wm::RiceEdit(txn))
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Takes the last preset off again.
pub(super) fn unwear(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .engine
        .history
        .undo(&mut tour.runtime.engine.world)
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Scene 00. Sue START with nothing recent yet.
pub(super) fn opening(tour: &mut Tour<'_>) -> Result<(), String> {
    to_the_hub(tour);
    tour.shoot("00-start-empty")
}

/// Puts work on Sue START's list: a project saved, a picture opened in
/// Sue Paint, a project whose file is gone, and a picture another run
/// kept unsaved.
fn recents(tour: &mut Tour<'_>) -> Result<(), String> {
    let project = tour.home.join("Story Board.sue");
    tour.runtime.save_project_to(&project)?;
    let bytes = std::fs::read(&project).map_err(|error| error.to_string())?;
    let mut other = sue_wm::WorkList::open(tour.runtime.engine.paths.data_dir.join("work"));
    other
        .keep(
            &bytes,
            None,
            "Illustration",
            Some(tour.paint.clone()),
            sue_wm::unix_now().saturating_sub(300),
        )
        .map_err(|error| error.to_string())?;
    // A project that was moved away since: its card stays, greyed.
    tour.request(ShellRequest::Remember {
        path: tour.home.join("Moved Away.sue"),
        saved: true,
    });
    // A picture opened in Sue Paint; Sue START reads its list again when
    // it comes back.
    tour.request(ShellRequest::OpenFile(tour.home.join("photo.png")));
    tour.settle();
    to_the_hub(tour);
    thumbnails(tour);
    Ok(())
}

/// 19b and 31f. Sue START with work on it, in the default theme (Gray)
/// and in Dark Gray.
pub(super) fn lists(tour: &mut Tour<'_>) -> Result<(), String> {
    recents(tour)?;
    tour.shoot("19b-start-recents")?;
    wear(tour, "dark-gray")?;
    tour.shoot("31f-start-recents-dark-gray")?;
    unwear(tour)
}

/// Sue START on a touch screen.
pub(super) fn touch(tour: &mut Tour<'_>, prefix: &str) -> Result<(), String> {
    to_the_hub(tour);
    thumbnails(tour);
    tour.shoot(&format!("{prefix}-start"))
}

/// `SUE_SNAPSHOT_ONLY=start`: Sue START with nothing recent, with recent
/// projects (one of them gone), and its Sue menu, at 1366 by 768 and
/// 1920 by 1080; then with recent projects in a window 540 wide, where
/// the side bar shows its icons alone.
pub(super) fn only(tour: &mut Tour<'_>) -> Result<(), String> {
    const SIZES: [[u32; 2]; 2] = [[1366, 768], [1920, 1080]];
    let name = |what: &str, [width, height]: [u32; 2]| format!("start-{what}-{width}x{height}");
    for size in SIZES {
        tour.camera.size = size;
        to_the_hub(tour);
        tour.shoot(&name("empty", size))?;
    }
    for (form, size) in [
        ("phone", [320, 568]),
        ("phone", [390, 844]),
        ("phone", [712, 320]),
        ("tablet", [768, 1024]),
        ("tablet", [1180, 820]),
        ("desktop", [1024, 640]),
    ] {
        tour.set(
            sue_wm::INTERFACE_KEY,
            sue_rice::RiceValue::Text(form.to_owned()),
        );
        tour.camera.size = size;
        to_the_hub(tour);
        tour.shoot(&name(form, size))?;
    }
    tour.set(
        sue_wm::INTERFACE_KEY,
        sue_rice::RiceValue::Text("auto".into()),
    );
    tour.camera.size = [1366, 768];
    recents(tour)?;
    for size in SIZES {
        tour.camera.size = size;
        to_the_hub(tour);
        thumbnails(tour);
        // The notice of the project saved above is the tour's, not the
        // page's.
        tour.runtime.shell.clear_notices();
        tour.shoot(&name("recents", size))?;
        let at = tour.runtime.shell.sue_button().center();
        tour.camera.click(at);
        tour.shoot(&name("sue-menu", size))?;
        tour.runtime.shell.dismiss_overlays();
    }
    // A narrow window: the side bar folds to its icons.
    let narrow = [540, 900];
    tour.camera.size = narrow;
    to_the_hub(tour);
    thumbnails(tour);
    tour.shoot(&name("recents-narrow", narrow))?;
    for (form, size) in [
        ("phone", [320, 568]),
        ("phone", [390, 844]),
        ("phone", [712, 320]),
        ("tablet", [768, 1024]),
        ("tablet", [1180, 820]),
        ("desktop", [1024, 640]),
    ] {
        tour.set(
            sue_wm::INTERFACE_KEY,
            sue_rice::RiceValue::Text(form.to_owned()),
        );
        tour.camera.size = size;
        to_the_hub(tour);
        tour.shoot(&name(&format!("work-{form}"), size))?;
    }
    tour.set(
        sue_wm::INTERFACE_KEY,
        sue_rice::RiceValue::Text("desktop".into()),
    );
    tour.camera.size = [1366, 768];
    to_the_hub(tour);
    tour.settle();
    let search = tour
        .runtime
        .shell
        .start_search()
        .ok_or("Missing project search")?;
    tour.camera.click(search.center());
    tour.camera
        .input
        .push(vec![egui::Event::Text("photo".into())]);
    tour.shoot("start-search")?;
    let (_, illustration) = tour
        .runtime
        .shell
        .start_templates()
        .iter()
        .find(|(key, _)| key == "Illustration")
        .ok_or("Illustration canvas unavailable")?;
    tour.camera.click(illustration.center());
    tour.settle();
    if tour.runtime.shell.hub_open() {
        return Err("Click did not open the canvas".into());
    }
    tour.paint_command("view.fit");
    tour.shoot("start-draw")?;
    to_the_hub(tour);
    tour.shoot("start-continue")?;
    if let Some(dir) = std::env::var_os("SUE_START_FIXTURES").map(std::path::PathBuf::from) {
        for name in [
            "The bridge.sue",
            "Nasturtiums.sue",
            "Passage.sue",
            "Still water.sue",
        ] {
            let path = dir.join(name);
            if !path.is_file() {
                return Err(format!("Missing sample {}", path.display()));
            }
            if name == "Passage.sue" || name == "Nasturtiums.sue" {
                tour.request(ShellRequest::Labels(sue_wm::LabelEdit::Favorite {
                    path: path.clone(),
                    on: true,
                }));
                tour.request(ShellRequest::Labels(sue_wm::LabelEdit::ForFile {
                    path: path.clone(),
                    names: vec!["Studies".to_owned()],
                }));
            }
            tour.request(ShellRequest::Remember { path, saved: true });
        }
        tour.camera.size = [1440, 900];
        to_the_hub(tour);
        thumbnails(tour);
        tour.shoot("start-artwork")?;
        let favorite = tour
            .runtime
            .shell
            .start_library_control("favorites")
            .ok_or("No star")?;
        tour.camera.click(favorite.center());
        tour.shoot_entering("start-favorites", 9)?;
        tour.camera.click(favorite.center());
        tour.settle();
        for form in ["phone", "desktop"] {
            tour.set(
                sue_wm::INTERFACE_KEY,
                sue_rice::RiceValue::Text(form.into()),
            );
            tour.camera.size = if form == "phone" {
                [390, 844]
            } else {
                [1440, 900]
            };
            to_the_hub(tour);
            thumbnails(tour);
            if form == "desktop" {
                let toggle = tour
                    .runtime
                    .shell
                    .start_view_button()
                    .ok_or("Missing list toggle")?;
                tour.camera.click(toggle.center());
            }
            tour.shoot(&format!("start-{form}-list"))?;
            if form == "phone" {
                let labels = tour
                    .runtime
                    .shell
                    .start_library_control("labels")
                    .ok_or("No labels")?;
                tour.camera.click(labels.center());
                tour.shoot_entering("start-phone-tags", 9)?;
                let tag=tour.runtime.shell.hub_rows().iter().find_map(|(id,rect)| {
                    if matches!(id, sue_wm::HubRow::Labels(path) if path.ends_with("Passage.sue")) {Some(rect.center())}else{None}
                }).ok_or("No label action")?;
                tour.camera.click(tag);
                tour.shoot_entering("start-phone-edit", 12)?;
                let ok = tour
                    .runtime
                    .shell
                    .start_library_control("save")
                    .ok_or("No label confirmation")?;
                tour.camera.click(ok.center());
                tour.settle();
                tour.camera.click(labels.center());
                tour.settle();
            }
        }
    }
    tour.camera.size = tour.desktop;
    Ok(())
}
