//! `SUE_SNAPSHOT_ONLY=comics`: a comic's pages on their way out: Export
//! All Pages, Fanzine Printing Data, Change Canvas Height and a tone.

use super::super::Tour;
use super::paint_dialogs::click;

/// Every scene, on a small book of its own.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1200, 1700)
        });
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    // Eight pages, the second and third combined, the first with two
    // layer comps.
    let arena = &mut tour.runtime.engine.world.arena;
    let page = arena
        .iter()
        .find(|(_, entity)| entity.class() == sue_model::class::IMAGE)
        .ok_or("No picture")?
        .1
        .id();
    if let Ok(entity) = arena.get_by_id_mut(page) {
        let comps = "sue.layer_comps 2\nDay\t\nNight\t";
        entity.properties_mut().set("picture.layer_comps", comps);
    }
    for _ in 0..7 {
        tour.paint_command("story.add");
        tour.settle();
    }
    tour.paint_command("story.first");
    tour.paint_command("story.next");
    tour.settle();
    tour.paint_command("story.combine");
    tour.settle();
    tour.paint_command("story.manager");
    tour.settle();
    tour.shoot("comics-pages")?;
    tour.paint_command("file.export.batch");
    tour.settle();
    tour.shoot("comics-export")?;
    click(tour, "Some")?;
    click(tour, "As shown now")?;
    click(tour, "Every layer comp")?;
    tour.shoot("comics-export-comps")?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    // For a printer: every page is looked at a little each frame.
    tour.paint_command("file.export.fanzine");
    for _ in 0..4 {
        tour.settle();
    }
    tour.shoot("comics-fanzine")?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    // The canvas's height, cutting into the drawing of the first page.
    tour.paint_command("story.first");
    tour.settle();
    tour.paint_command("edit.canvas_height");
    tour.settle();
    click(tour, "1,700")?;
    let all = egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    tour.camera.input.push(vec![all]);
    let height = egui::Event::Text("1200".to_owned());
    tour.camera.input.push(vec![height]);
    tour.settle();
    tour.shoot("comics-height")?;
    click(tour, "A line")?;
    tour.settle();
    tour.shoot("comics-height-line")?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    // A tone in a selection.
    tour.paint_command("select.all");
    tour.paint_command("layer.new.tone");
    tour.settle();
    tour.shoot("comics-tone")?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    Ok(())
}
