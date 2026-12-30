//! Scenes of Sue Paint's files: the export settings dialog over the
//! canvas, Batch Convert Pictures with a folder in it, and Export
//! Animation, Audio.

use sue_rice::RiceValue;
use sue_wm::{FilePick, ShellRequest};

use super::super::Tour;

/// Shoots `name` once the dialog in front has faded in, then closes it.
fn shoot_dialog(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    let path = tour.dir.join(format!("{name}.png"));
    tour.camera.shoot_after(&mut tour.runtime, &path, 40)?;
    tour.taken(path);
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    Ok(())
}

/// 36a. File, Export (Single Layer), .jpg: the export settings dialog
/// over a canvas. 36b. Save Duplicate, .ico: the note on the icon's
/// largest side. 36c. File, Batch Convert Pictures with a folder of
/// three pictures waiting. 36d. File, Export Animation, Audio on a
/// timeline with a sound. 36e. An OpenEXR render with light above white:
/// its exposure. 36f. Two of them as an image sequence. 36g. File, Export
/// Animation, Image Sequence as OpenEXR over a World Space.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    let size = tour.camera.size;
    tour.camera.size = [1440, 900];
    tour.set("display.interface", RiceValue::Text("auto".to_owned()));
    super::open_paint(tour);
    let dir = tour.home.join("Documents").join("Scans");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let page = |shade: u8| -> Result<Vec<u8>, String> {
        let tile = sue_core::RasterTile2D::from_bytes(
            120,
            160,
            sue_core::PixelFormat::Rgba8,
            [shade, shade, shade.saturating_sub(20), 255].repeat(120 * 160),
        )
        .map_err(|error| error.to_string())?;
        sue_io::encode_png(&tile)
    };
    for (name, shade) in [
        ("Page 1.png", 230),
        ("Page 2.png", 215),
        ("Page 3.png", 200),
    ] {
        std::fs::write(dir.join(name), page(shade)?).map_err(|error| error.to_string())?;
    }
    let paint = tour.paint.clone();
    tour.request(ShellRequest::Picked {
        pick: FilePick::open(Some(paint.clone()), "open", "Open"),
        path: dir.join("Page 1.png"),
    });
    tour.settle();

    tour.paint_command("file.export.jpg");
    tour.settle();
    shoot_dialog(tour, "36a-sue-paint-export-settings")?;
    tour.paint_command("file.duplicate.ico");
    tour.settle();
    shoot_dialog(tour, "36b-sue-paint-save-duplicate-icon")?;

    tour.paint_command("file.batch_convert");
    tour.request(ShellRequest::Picked {
        pick: FilePick::open(Some(paint.clone()), "batch-add", "Batch Convert Pictures"),
        path: dir.clone(),
    });
    tour.settle();
    shoot_dialog(tour, "36c-sue-paint-batch-convert")?;

    tour.paint_command("anim.timeline.new");
    tour.settle();
    let samples: Vec<f32> = (0..24_000)
        .map(|at| (at as f32 * 0.06).sin() * 0.4)
        .collect();
    let sound = sue_core::PCMFloat1D::new(24_000, 1, samples).map_err(|error| error.to_string())?;
    let wav = dir.join("Voice.wav");
    std::fs::write(&wav, sue_io::encode_wav(&sound)).map_err(|error| error.to_string())?;
    tour.request(ShellRequest::OpenFile(wav));
    tour.settle();
    tour.paint_command("file.export.audio");
    tour.settle();
    shoot_dialog(tour, "36d-sue-paint-export-audio")?;

    let runs = ["Render.0001.exr", "Render.0002.exr"].map(|name| dir.join(name));
    for path in &runs {
        std::fs::write(path, render()?).map_err(|error| error.to_string())?;
    }
    tour.request(ShellRequest::Picked {
        pick: FilePick::open(Some(paint.clone()), "open", "Open"),
        path: runs[0].clone(),
    });
    tour.settle();
    shoot_dialog(tour, "36e-sue-paint-openexr-exposure")?;
    let [first, second] = runs;
    let mut pick = FilePick::open(Some(paint.clone()), "layer", "Import");
    pick.also = vec![second];
    tour.request(ShellRequest::Picked { pick, path: first });
    tour.settle();
    shoot_dialog(tour, "36f-sue-paint-openexr-sequence")?;
    sequence(tour)?;
    tour.camera.size = size;
    Ok(())
}

/// The Image Sequence dialog as OpenEXR, over a World Space.
pub(super) fn sequence(tour: &mut Tour<'_>) -> Result<(), String> {
    super::paint_mixer::timeline(tour)?;
    tour.paint_command("layer.new.world");
    tour.settle();
    tour.paint_command("file.export.sequence");
    tour.settle();
    super::p6_tools_b::click_text(tour, "PNG picture (.png)")?;
    super::p6_tools_b::click_text(tour, "OpenEXR picture (.exr)")?;
    shoot_dialog(tour, "36g-sue-paint-export-openexr-sequence")
}

/// A ball under a lamp, the way a 3D program writes it: linear light, far
/// above white where it shines.
fn render() -> Result<Vec<u8>, String> {
    use sue_io::openexr::{File, Part, Window, color, write};
    let (width, height) = (480_u32, 300_u32);
    let window = Window::of(width, height);
    let pixels: Vec<[f32; 4]> = (0..width * height)
        .map(|index| {
            let x = ((index % width) as f32 - 240.0) / 110.0;
            let y = ((index / width) as f32 - 150.0) / 110.0;
            let round = 1.0 - x * x - y * y;
            if round <= 0.0 {
                return [0.02, 0.03, 0.05, 1.0];
            }
            let light = (0.8 * round.sqrt() - 0.4 * x - 0.45 * y).max(0.0);
            let shine = light.powi(24) * 9.0;
            [
                light * 1.6 + shine,
                light * 0.5 + shine,
                light * 0.2 + shine,
                1.0,
            ]
        })
        .collect();
    write(&File {
        window,
        parts: vec![Part {
            window,
            channels: color("", &pixels),
            ..Part::default()
        }],
        ..File::default()
    })
}
