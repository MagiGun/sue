//! Shading ramps: the palette where it docks, floats, in a narrow column
//! and on a phone, the Shading dialog giving each color its own shadows,
//! and grays colored by the ramp. `SUE_SNAPSHOT_ONLY=ramp` shoots them.

use sue_core::ReversibleTransaction;
use sue_paint::doc;
use sue_rice::RiceValue;

use super::super::Tour;
use super::paint_dialogs::{click, click_named};

const SIZE: [u32; 2] = [900, 640];

/// What the drawing holds at `(x, y)`, on nothing.
type Paint = fn(f32, f32) -> Option<[u8; 3]>;

/// Whether `(x, y)` lies in the oval `[middle x, middle y, half width,
/// half height]`.
fn oval(x: f32, y: f32, [cx, cy, w, h]: [f32; 4]) -> bool {
    ((x - cx) / w).powi(2) + ((y - cy) / h).powi(2) <= 1.0
}

/// A bust in flat colors: hair, face, neck, shirt and two leaves.
fn flats(x: f32, y: f32) -> Option<[u8; 3]> {
    let (hair, skin, shirt, leaf) = (
        [122, 66, 48],
        [245, 203, 167],
        [96, 148, 206],
        [104, 166, 70],
    );
    if oval(x, y, [250.0, 470.0, 44.0, 120.0]) || oval(x, y, [662.0, 480.0, 40.0, 108.0]) {
        Some(leaf)
    } else if oval(x, y, [450.0, 292.0, 98.0, 126.0]) && y > 214.0 {
        Some(skin)
    } else if oval(x, y, [450.0, 250.0, 146.0, 168.0]) && y < 372.0 {
        Some(hair)
    } else if (x - 450.0).abs() < 44.0 && (372.0..470.0).contains(&y) {
        Some(skin)
    } else if oval(x, y, [450.0, 640.0, 190.0, 200.0]) {
        Some(shirt)
    } else {
        None
    }
}

/// Two balls painted in grays.
fn grays(x: f32, y: f32) -> Option<[u8; 3]> {
    [[270.0, 330.0], [630.0, 330.0]]
        .into_iter()
        .find_map(|[cx, cy]| sue_paint::ramp::ball((x - cx) / 150.0, (y - cy) / 150.0))
        .map(|light| [(light * 255.0).round() as u8; 3])
}

fn picture(tour: &mut Tour<'_>, name: &str, paint: Paint) -> Result<(), String> {
    let result = tour
        .runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let (mut edit, page) = doc::create(&doc::NewPicture {
                name: name.to_owned(),
                width: SIZE[0],
                height: SIZE[1],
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
                let (x, y) = (at as u32 % SIZE[0], at as u32 / SIZE[0]);
                if let Some([r, g, b]) = paint(x as f32 + 0.5, y as f32 + 0.5) {
                    *pixel = [r, g, b, 255];
                }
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
    Ok(())
}

/// Types `code` into the Color Wheel's field.
fn draw_with(tour: &mut Tour<'_>, code: &str) -> Result<(), String> {
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    click_named(tour, "Drawing color code")?;
    for event in [
        key(egui::Key::A, egui::Modifiers::COMMAND),
        egui::Event::Text(code.to_owned()),
        key(egui::Key::Enter, egui::Modifiers::NONE),
    ] {
        tour.camera.input.push(vec![event]);
    }
    tour.settle();
    Ok(())
}

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    for preset in sue_rice::builtin_presets() {
        let rice = &mut tour.runtime.engine.world.rice;
        preset
            .transaction(rice)
            .apply(rice)
            .map_err(|error| error.to_string())?;
        let shot = |name: &str| format!("ramp-{}-{name}", preset.id);
        picture(tour, "Bust", flats)?;
        super::paint_at_rest(tour);
        // The last scene of another preset may have left it open.
        if sue_paint::palette_place(&tour.camera.ctx, "shading_ramp").is_some() {
            tour.paint_command("window.shading_ramp");
        }
        tour.paint_go(&["tab/color/0"]);
        draw_with(tour, "#f5cba7")?;
        tour.paint_go(&["tab/color/4"]);
        tour.settle();
        tour.shoot(&shot("docked"))?;
        tour.paint_go(&["dock/float/shading_ramp"]);
        tour.settle();
        tour.shoot(&shot("floating"))?;
        tour.paint_go(&["dock/put/shading_ramp/left-wide"]);
        tour.settle();
        tour.shoot(&shot("narrow"))?;
        super::paint_at_rest(tour);

        tour.paint_command("edit.shading");
        tour.settle();
        tour.shoot(&shot("dialog-one-color"))?;
        click(tour, "One color")?;
        click(tour, "From each color")?;
        tour.shoot(&shot("dialog-each-color"))?;
        let size = tour.camera.size;
        tour.camera.size = [1366, 768];
        tour.settle();
        tour.shoot(&shot("dialog-small-screen"))?;
        tour.camera.size = size;
        tour.settle();
        click(tour, "Add shadow layer")?;
        tour.settle();
        tour.shoot(&shot("shaded"))?;

        picture(tour, "Grays", grays)?;
        tour.paint_go(&["dock/float/shading_ramp"]);
        tour.settle();
        tour.shoot(&shot("grays"))?;
        click_named(tour, "Color Grays")?;
        tour.settle();
        tour.shoot(&shot("grays-colored"))?;
        super::paint_at_rest(tour);
    }
    tour.set("display.interface", RiceValue::Text("phone".to_owned()));
    tour.set(
        sue_paint::simple::MODE_KEY,
        RiceValue::Text("studio".to_owned()),
    );
    for (name, size) in [("small", [320, 568]), ("phone", [390, 844])] {
        tour.camera.size = size;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
        tour.paint_go(&["sheet/color"]);
        tour.settle();
        click_named(tour, "Shades")?;
        tour.shoot(&format!("ramp-{name}-nearby"))?;
        click_named(tour, "Ramp")?;
        tour.shoot(&format!("ramp-{name}"))?;
    }
    Ok(())
}
