//! Scenes of the shell: the Sue menu, the command palette, entering a
//! studio, languages and the Interface menu.

use sue_rice::RiceValue;
use sue_wm::ShellRequest;

use super::super::Tour;
use super::{open_paint, to_the_hub};

/// Clicks the Sue button over the next frames.
fn click_the_sue_button(tour: &mut Tour<'_>) {
    let at = tour.runtime.shell.sue_button().center();
    tour.camera.click(at);
}

/// Scene 02. The Sue menu under the Sue button.
pub(super) fn sue_menu(tour: &mut Tour<'_>) -> Result<(), String> {
    click_the_sue_button(tour);
    tour.shoot("02-sue-menu")?;
    tour.runtime.shell.dismiss_overlays();
    Ok(())
}

/// Scene 03. The command palette.
pub(super) fn command_palette(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime.shell.open_palette();
    tour.runtime.shell.palette_query("open");
    tour.shoot("03-command-palette")?;
    tour.runtime.shell.dismiss_overlays();
    Ok(())
}

/// Scene 09. The Sue menu over Sue Paint.
pub(super) fn sue_menu_in_paint(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.request(ShellRequest::SueMenu);
    tour.shoot("09-sue-menu-in-paint")?;
    tour.runtime.shell.dismiss_overlays();
    tour.settle();
    Ok(())
}

/// Scene 12. Sue START, then into Sue Paint again: the page covers Sue
/// START with its palettes at once.
pub(super) fn entering(tour: &mut Tour<'_>) -> Result<(), String> {
    to_the_hub(tour);
    tour.settle();
    open_paint(tour);
    tour.shoot_entering("12-entering", 6)?;
    tour.settle();
    Ok(())
}

/// 19d. Sue in Japanese (chosen in Settings) in the Sue menu;
/// 19e. Sue Paint set apart in Spanish while Sue stays Japanese.
pub(super) fn languages(tour: &mut Tour<'_>) -> Result<(), String> {
    to_the_hub(tour);
    tour.request(ShellRequest::Language("ja".to_owned()));
    tour.settle();
    click_the_sue_button(tour);
    tour.shoot("19d-sue-menu-japanese")?;
    tour.runtime.shell.dismiss_overlays();
    tour.set("sue_paint.language", RiceValue::Text("es".to_owned()));
    open_paint(tour);
    click_the_sue_button(tour);
    tour.shoot("19e-sue-paint-spanish-in-japanese-sue")?;
    tour.runtime.shell.dismiss_overlays();
    for (key, value) in [
        (sue_wm::LANGUAGE_KEY, sue_lang::SYSTEM),
        ("sue_paint.language", sue_lang::FOLLOW),
    ] {
        tour.set(key, RiceValue::Text(value.to_owned()));
    }
    Ok(())
}

/// Sets the interface as Settings does.
fn layout(tour: &mut Tour<'_>, value: &str) {
    tour.set(sue_wm::INTERFACE_KEY, RiceValue::Text(value.to_owned()));
    tour.settle();
}

/// 19g to 19k. The Interface setting in a computer's window: the phone
/// layout, the tablet layout, and back.
pub(super) fn layouts(tour: &mut Tour<'_>) -> Result<(), String> {
    layout(tour, "phone");
    to_the_hub(tour);
    tour.shoot("19g-desktop-as-phone-start")?;
    open_paint(tour);
    tour.shoot("19h-desktop-as-phone-sue-paint")?;
    layout(tour, "tablet");
    tour.shoot("19j-desktop-as-tablet-sue-paint")?;
    layout(tour, "auto");
    to_the_hub(tour);
    tour.shoot("19k-desktop-again-start")?;
    Ok(())
}

/// 19l. Notices on the toast stack over Sue Paint: a saved file, with
/// its button that shows the file, and a command that is not there.
/// 19m. Quitting with Sue Paint's work not saved: the question in the
/// dialog host. Escape answers Cancel, so the tour goes on.
pub(super) fn overlays(tour: &mut Tour<'_>) -> Result<(), String> {
    open_paint(tour);
    tour.settle();
    let home = tour.runtime.engine.catalog.folders["home"].clone();
    tour.request(ShellRequest::Saved {
        path: home.join("Picture.png"),
        note: "PNG".to_owned(),
    });
    tour.request(ShellRequest::AppletCommand {
        applet: tour.paint.clone(),
        command: "no.such.command".to_owned(),
    });
    tour.shoot("19l-notices")?;
    // An untouched canvas closes without a question.
    tour.paint_command("layer.new");
    let unsaved = tour
        .runtime
        .applets
        .get(&tour.paint)
        .map(|applet| applet.unsaved(&tour.runtime.engine.world.arena))
        .unwrap_or_default();
    if unsaved.is_empty() {
        return Err("Sue Paint has no work to ask about".to_owned());
    }
    tour.runtime.shell.begin_quit();
    tour.shoot("19m-quit-question")?;
    tour.camera.input.push(Vec::new());
    tour.camera.input.push(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    tour.settle();
    if tour.runtime.shell.quitting() {
        return Err("Escape did not answer the quit question".to_owned());
    }
    Ok(())
}

/// The window sizes in pixels and the scales of `SUE_SNAPSHOT_ONLY=shell`.
const SHELL_SIZES: [([u32; 2], f32); 3] = [
    ([1280, 720], 1.0),
    ([1920, 1080], 1.0),
    ([2560, 1440], 1.25),
];

/// The presets of `SUE_SNAPSHOT_ONLY=shell`: the default (Gray) and Dark
/// Gray. Each is put on before its pictures (taking one off again by Undo
/// would undo whatever was done last), and Gray is put back at the end.
const SHELL_PRESETS: [&str; 2] = ["gray", "dark-gray"];

/// A picture `width` by `height` for Sue START's cards: a soft gradient
/// with a dark disc, so the cards look like real work.
fn sample_png(width: u32, height: u32, shade: u8) -> Result<Vec<u8>, String> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    let (cx, cy) = (width as f32 * 0.62, height as f32 * 0.42);
    let radius = width.min(height) as f32 * 0.22;
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let inside = dx * dx + dy * dy < radius * radius;
            let t = (x + y) as f32 / (width + height) as f32;
            let base = (f32::from(shade) * (1.0 - t) + 236.0 * t) as u8;
            let value = if inside { 60 } else { base };
            pixels.extend([value, value, value.saturating_add(8), 255]);
        }
    }
    sue_io::encode_png_rgba(width, height, &pixels)
}

/// Puts the pictures `names` on Sue START's list: pictures in the home
/// folder, written for it, each opened a while before the last.
fn remember_pictures(tour: &mut Tour<'_>, names: &[(&str, [u32; 2])]) -> Result<(), String> {
    let mut work = sue_wm::WorkList::open(tour.runtime.engine.paths.data_dir.join("work"));
    let now = sue_wm::unix_now();
    for (index, (name, [width, height])) in names.iter().enumerate() {
        let path = tour.home.join(name);
        let shade = 120 + (index as u8 * 23) % 100;
        std::fs::write(&path, sample_png(*width, *height, shade)?)
            .map_err(|error| error.to_string())?;
        let at = now.saturating_sub(3_600 * (index as u64 + 2) + 600 * index as u64);
        work.remember(&path, true, Some(tour.paint.clone()), at)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Three on the list: a picture, a project whose file is gone and work
/// Sue kept that was never saved.
fn three_recents(tour: &mut Tour<'_>) -> Result<(), String> {
    // The bytes of a project, kept as work that was never saved; the
    // project itself goes off the list and off the disk again.
    let project = tour.home.join("Story Board.sue");
    tour.runtime.save_project_to(&project)?;
    let bytes = std::fs::read(&project).map_err(|error| error.to_string())?;
    tour.request(ShellRequest::Forget(project.clone()));
    let _ = std::fs::remove_file(&project);
    remember_pictures(tour, &[("Morning Sketch.png", [1600, 1200])])?;
    let mut work = sue_wm::WorkList::open(tour.runtime.engine.paths.data_dir.join("work"));
    let now = sue_wm::unix_now();
    work.remember(
        &tour.home.join("Moved Away.sue"),
        true,
        Some(tour.paint.clone()),
        now.saturating_sub(86_400 * 3),
    )
    .map_err(|error| error.to_string())?;
    work.keep(
        &bytes,
        None,
        "Illustration",
        Some(tour.paint.clone()),
        now.saturating_sub(300),
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

/// Nine more: twelve on the list.
fn twelve_recents(tour: &mut Tour<'_>) -> Result<(), String> {
    remember_pictures(
        tour,
        &[
            ("Portrait Study.png", [900, 1200]),
            ("Harbour at Dusk.png", [1920, 1080]),
            (
                "Character Sheet with a Very Long Name for a File.png",
                [1200, 1200],
            ),
            ("Panorama.png", [2000, 700]),
            ("Thumbnails 03.png", [1024, 768]),
            ("Cover Draft.png", [1000, 1400]),
            ("Tiny Icon.png", [64, 64]),
            ("Background Plate.png", [1600, 900]),
            ("Lineart.png", [1240, 1754]),
        ],
    )
}

/// Moves the pointer off the window, so nothing shows under it.
fn pointer_away(tour: &mut Tour<'_>) {
    tour.camera.input.push(vec![egui::Event::PointerGone]);
    tour.settle();
}

/// Sue START, fresh, in every size and preset.
fn shoot_start(tour: &mut Tour<'_>, what: &str) -> Result<(), String> {
    for preset in SHELL_PRESETS {
        super::hub::wear(tour, preset)?;
        for (pixels, scale) in SHELL_SIZES {
            tour.camera.scale = scale;
            tour.camera.size = pixels.map(|side| (side as f32 / scale).round() as u32);
            // Sue START reads its list again when it comes back.
            open_paint(tour);
            tour.settle();
            to_the_hub(tour);
            super::hub::thumbnails(tour);
            tour.runtime.shell.clear_notices();
            pointer_away(tour);
            let name = format!("{}x{}@{}", pixels[0], pixels[1], (scale * 100.0).round());
            tour.shoot(&format!("shell-{name}-{preset}-start-{what}"))?;
        }
    }
    Ok(())
}

/// A short line across the middle of the view, so Sue Paint has work
/// not saved to ask about.
fn scribble(tour: &mut Tour<'_>) {
    let [width, height] = tour.camera.size;
    let middle = egui::pos2(width as f32 / 2.0, height as f32 / 2.0);
    let button = |at, pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let path: Vec<egui::Pos2> = (0..=20)
        .map(|step| middle + egui::vec2(step as f32 * 6.0 - 60.0, 0.0))
        .collect();
    let input = &mut tour.camera.input;
    input.push(vec![egui::Event::PointerMoved(path[0])]);
    input.push(vec![button(path[0], true)]);
    for at in &path[1..] {
        input.push(vec![egui::Event::PointerMoved(*at)]);
    }
    input.push(vec![button(path[20], false)]);
    input.push(vec![egui::Event::PointerMoved(
        path[20] + egui::vec2(0.0, 300.0),
    )]);
}

/// Everything over Sue START with twelve on the list, in one size and
/// preset: the Sue menu, a card's menu, the command palette, every page
/// of Settings, a notice and the quit question.
fn shoot_overlays(tour: &mut Tour<'_>, prefix: &str) -> Result<(), String> {
    open_paint(tour);
    tour.settle();
    to_the_hub(tour);
    super::hub::thumbnails(tour);
    tour.runtime.shell.clear_notices();
    pointer_away(tour);
    // The Sue menu.
    click_the_sue_button(tour);
    tour.shoot(&format!("{prefix}-sue-menu"))?;
    tour.runtime.shell.dismiss_overlays();
    pointer_away(tour);
    // A card's right-click menu, on the second card.
    if let Some(card) = tour
        .runtime
        .shell
        .hub_rows()
        .iter()
        .filter(|(row, _)| matches!(row, sue_wm::HubRow::Open(_) | sue_wm::HubRow::Recover(_)))
        .map(|(_, rect)| *rect)
        .nth(1)
    {
        let at = card.center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        tour.camera.input.push(vec![egui::Event::PointerMoved(at)]);
        tour.camera.input.push(vec![button(true)]);
        tour.camera.input.push(vec![button(false)]);
        tour.shoot(&format!("{prefix}-card-menu"))?;
        tour.runtime.shell.dismiss_overlays();
        tour.camera.input.push(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        pointer_away(tour);
    }
    // The command palette with a query.
    tour.runtime.shell.open_palette();
    tour.runtime.shell.palette_query("open");
    tour.shoot(&format!("{prefix}-palette"))?;
    tour.runtime.shell.dismiss_overlays();
    tour.settle();
    // Every page of Settings.
    let pages: Vec<String> = crate::settings::all_pages(
        &tour.runtime.engine.catalog,
        &tour.runtime.engine.world.rice,
    )
    .into_iter()
    .map(|page| page.id)
    .collect();
    for page in pages {
        tour.request(ShellRequest::OpenSettings(Some(page.clone())));
        tour.settle();
        pointer_away(tour);
        tour.shoot(&format!("{prefix}-settings-{page}"))?;
    }
    tour.runtime.shell.close_window();
    tour.settle();
    shoot_about(tour, prefix)?;
    // A notice: a file saved, with its button.
    tour.request(ShellRequest::Saved {
        path: tour.home.join("Harbour at Dusk.png"),
        note: "PNG".to_owned(),
    });
    tour.shoot(&format!("{prefix}-notice"))?;
    tour.runtime.shell.clear_notices();
    // The quit question, over Sue Paint's work not saved.
    open_paint(tour);
    tour.settle();
    scribble(tour);
    tour.settle();
    tour.runtime.shell.begin_quit();
    tour.shoot(&format!("{prefix}-quit"))?;
    tour.camera.input.push(Vec::new());
    tour.camera.input.push(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    tour.settle();
    if tour.runtime.shell.quitting() {
        return Err("Escape did not answer the quit question".to_owned());
    }
    to_the_hub(tour);
    Ok(())
}

/// The About Sue dialog over Sue START, then its license page.
fn shoot_about(tour: &mut Tour<'_>, prefix: &str) -> Result<(), String> {
    tour.request(ShellRequest::About);
    pointer_away(tour);
    tour.shoot(&format!("{prefix}-about"))?;
    tour.runtime.shell.open_about_license();
    tour.settle();
    tour.shoot(&format!("{prefix}-about-license"))?;
    tour.runtime.shell.close_about();
    tour.settle();
    Ok(())
}

/// `SUE_SNAPSHOT_ONLY=shell` (or `shell-<what>` for one part: `start`,
/// `overlays`, `about`): Sue START with nothing, three and twelve on its list (one
/// file gone, one piece of work not saved), and over it the Sue menu, a
/// card's menu, the command palette, every page of Settings, a notice
/// and the quit question; at 1280 by 720 and 1920 by 1080 at 100 percent
/// and 2560 by 1440 at 125, in Gray and Dark Gray.
pub(super) fn only(tour: &mut Tour<'_>, only: &str) -> Result<(), String> {
    let (size, scale) = (tour.camera.size, tour.camera.scale);
    let starts = only == "shell" || only == "shell-start";
    let overlays = only == "shell" || only == "shell-overlays";
    // `shell-about`: the About Sue dialog alone, at 1920 by 1080 at 100
    // percent, in Gray and Dark Gray.
    if only == "shell-about" {
        tour.camera.scale = 1.0;
        tour.camera.size = [1920, 1080];
        for preset in SHELL_PRESETS {
            super::hub::wear(tour, preset)?;
            to_the_hub(tour);
            tour.settle();
            shoot_about(tour, &format!("shell-1920x1080@100-{preset}"))?;
        }
        super::hub::wear(tour, "gray")?;
        tour.camera.size = size;
        tour.camera.scale = scale;
        return Ok(());
    }
    if starts {
        shoot_start(tour, "0")?;
    }
    three_recents(tour)?;
    if starts {
        shoot_start(tour, "3")?;
    }
    twelve_recents(tour)?;
    if starts {
        shoot_start(tour, "12")?;
    }
    if overlays {
        for preset in SHELL_PRESETS {
            super::hub::wear(tour, preset)?;
            for (pixels, at) in SHELL_SIZES {
                tour.camera.scale = at;
                tour.camera.size = pixels.map(|side| (side as f32 / at).round() as u32);
                let name = format!("{}x{}@{}", pixels[0], pixels[1], (at * 100.0).round());
                shoot_overlays(tour, &format!("shell-{name}-{preset}"))?;
            }
        }
    }
    super::hub::wear(tour, "gray")?;
    tour.camera.size = size;
    tour.camera.scale = scale;
    Ok(())
}
