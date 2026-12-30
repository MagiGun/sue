//! Edit lists: the storyboard's buttons, the export form and what a
//! revised cut would change, at the sizes they are used in.

use sue_paint::anim::{self, storyboard::Board};
use sue_rice::RiceValue;

use super::Tour;

/// A list as an editing program sends it back: the shots turned around,
/// one trimmed, one new, a gap and a title on its own track.
fn revised(tour: &mut Tour<'_>) -> Result<std::path::PathBuf, String> {
    let path = tour.dir.join("Film v2.otio");
    let text = tour
        .runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let arena = &cx.world.arena;
            let picture = arena
                .iter()
                .find(|(_, entity)| anim::timeline(arena, entity.id()).is_some())
                .map(|(_, entity)| entity.id())
                .ok_or("no timeline")?;
            let board = Board::of_film(arena, picture)?;
            let mut cut = board.to_cut(arena, "Film v2")?.cut;
            cut.shots.swap(0, 2);
            for shot in &mut cut.shots {
                shot.overlap = 0;
            }
            cut.shots[1].length = 9;
            cut.shots[2].first = 3.0;
            cut.shots[2].length = 20;
            let mut new = cut.shots[0].clone();
            new.id.clear();
            new.origin = None;
            new.name = "Studio logo".to_owned();
            cut.shots.push(new);
            Ok::<String, String>(sue_io::cut::write_otio(&cut))
        })?;
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    Ok(path)
}

fn review(tour: &mut Tour<'_>, path: &std::path::Path) {
    let applet = sue_wm::AppletId::new(sue_paint::ID).expect("valid applet id");
    let now = tour.camera.now;
    tour.runtime.request(
        sue_wm::ShellRequest::Picked {
            pick: sue_wm::FilePick::open(Some(applet), "anim-cut-read", ""),
            path: path.to_path_buf(),
        },
        &mut tour.camera.painter,
        now,
    );
}

/// `SUE_SNAPSHOT_ONLY=cut`.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1600, 1000];
    super::open_paint(tour);
    tour.settle();
    super::paint_mixer::timeline(tour)?;
    super::paint_mixer::sounds(tour)?;
    tour.paint_command("anim.storyboard.export");
    tour.shoot_entering("cut-1-timeline", 12)?;
    tour.paint_go(&["dialog/close"]);
    for (frame, title) in [(1, "Harbour"), (25, "The boat comes near"), (61, "Mira")] {
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                let arena = &cx.world.arena;
                let picture = arena
                    .iter()
                    .find(|(_, entity)| anim::timeline(arena, entity.id()).is_some())
                    .map(|(_, entity)| entity.id())
                    .ok_or("no timeline")?;
                let mut board = Board::open(arena, picture)?;
                let panel = board.add(0, frame - 1, frame + 22, title.to_owned())?;
                board.panels[panel].overlap = if panel > 0 { 6 } else { 0 };
                let edit = board.edit(arena, None)?.ok_or("no edit")?;
                cx.apply(sue_wm::ArenaEdit(edit))
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            })?;
    }
    tour.runtime.shell.clear_notices();
    tour.paint_command("anim.storyboard");
    tour.shoot_entering("cut-2-board", 14)?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    tour.paint_command("anim.storyboard.export");
    tour.shoot_entering("cut-3-export", 12)?;
    tour.paint_go(&["dialog/close"]);
    let path = revised(tour)?;
    review(tour, &path);
    tour.shoot_entering("cut-4-review", 12)?;
    tour.camera.size = [1024, 600];
    tour.settle();
    tour.shoot_entering("cut-5-review-small", 12)?;
    tour.set("display.interface", RiceValue::Text("tablet".to_owned()));
    tour.camera.size = [820, 1180];
    tour.settle();
    tour.shoot_entering("cut-6-review-tablet", 12)?;
    tour.paint_go(&["dialog/close"]);
    tour.set("display.interface", RiceValue::Text("phone".to_owned()));
    tour.camera.size = [360, 740];
    tour.settle();
    tour.paint_command("anim.storyboard.export");
    tour.shoot_entering("cut-7-export-phone", 12)
}
