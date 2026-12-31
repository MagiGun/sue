//! A long filter over a large canvas and the window that says so once
//! something waits for it. `SUE_SNAPSHOT_ONLY=busy` shoots it.

use std::time::Duration;

use sue_core::ReversibleTransaction;
use sue_paint::{Patience, doc};

use super::super::Tour;

const SIDE: u32 = 7000;

fn key(key: egui::Key) -> Vec<egui::Event> {
    vec![egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]
}

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    let result = tour
        .runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let (mut edit, page) = doc::create(&doc::NewPicture {
                name: "Poster".to_owned(),
                width: SIDE,
                height: SIDE,
                ..doc::NewPicture::default()
            })?;
            let arena = &mut cx.world.arena;
            edit.apply(arena).map_err(|error| error.to_string())?;
            let layer = *sue_model::picture::layers(arena, page)
                .last()
                .ok_or("a layer")?;
            let pixels = doc::raster_mut(arena, layer)
                .and_then(sue_core::RasterTile2D::bytes_mut)
                .ok_or("pixels")?;
            for (at, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (at as u32 % SIDE, at as u32 / SIDE);
                let light = (x / 700 + y / 700) % 2 == 0;
                *pixel = if light {
                    [236, 214, 190, 255]
                } else {
                    [92, 128, 172, 255]
                };
            }
            Ok::<_, String>(page)
        });
    let page = result?;
    tour.request(sue_wm::ShellRequest::OpenIn {
        applet: tour.paint.clone(),
        entity: page,
    });
    tour.settle();
    tour.paint_command("view.fit");
    tour.settle();
    sue_paint::wait_for_edits(Patience::Moment);
    tour.paint_command("filter.radial_blur");
    tour.settle();
    tour.camera.input.push(key(egui::Key::Enter));
    tour.camera.input.push(key(egui::Key::F20));
    let path = tour.dir.join("busy.png");
    tour.camera.shoot_after(&mut tour.runtime, &path, 40)?;
    tour.taken(path);
    // Esc gives the filter up, and the canvas is as it was.
    tour.camera.input.push(key(egui::Key::Escape));
    std::thread::sleep(Duration::from_millis(50));
    tour.shoot("busy-canceled")?;
    sue_paint::wait_for_edits(Patience::NextFrame);
    Ok(())
}
