//! `SUE_SNAPSHOT_ONLY=files-pixel`: files of pixel art: an Aseprite file
//! opened with its tags, the questions about saving and exporting it, and
//! a sprite sheet cut into an animation.

use sue_io::ase::{Ase, Cel, Frame, Layer, Note, Play, Swatch, Tag};
use sue_wm::{AppletId, FilePick, ShellRequest};

use super::super::Tour;

const SIDE: u32 = 32;
const INK: [u8; 4] = [34, 32, 52, 255];
const SKIN: [u8; 4] = [238, 195, 154, 255];
const COAT: [u8; 4] = [91, 110, 225, 255];
const SHADE: [u8; 4] = [63, 63, 116, 255];
const GROUND: [u8; 4] = [106, 190, 48, 255];

/// Boxes of `[left, top, right, bottom]`, the later over the earlier.
fn boxes(parts: &[([i32; 4], [u8; 4])]) -> Vec<u8> {
    let mut out = vec![0; (SIDE * SIDE * 4) as usize];
    for ([left, top, right, bottom], color) in parts {
        for y in *top..*bottom {
            for x in *left..*right {
                let at = ((y * SIDE as i32 + x) * 4) as usize;
                out[at..at + 4].copy_from_slice(color);
            }
        }
    }
    out
}

/// A figure that stands for two frames and walks for four.
fn walk() -> Ase {
    let layer = |name: &str| Layer {
        name: name.to_owned(),
        ..Layer::default()
    };
    let mut ase = Ase {
        width: SIDE,
        height: SIDE,
        layers: vec![layer("Ground"), layer("Legs"), layer("Body")],
        ..Ase::default()
    };
    let ground = ase.add(SIDE, SIDE, boxes(&[([0, 28, 32, 32], GROUND)]));
    for (step, ms) in [(0, 400), (0, 400), (2, 100), (0, 100), (-2, 100), (0, 100)] {
        let lift = i32::from(step != 0);
        let legs = boxes(&[
            ([13 - step, 22, 16 - step, 28], INK),
            ([17 + step, 22, 20 + step, 28 - lift], SHADE),
        ]);
        let bob = i32::from(ms == 400 && ase.frames.len() == 1) + lift;
        let body = boxes(&[
            ([12, 4 + bob, 21, 7 + bob], INK),
            ([12, 7 + bob, 21, 12 + bob], SKIN),
            ([18, 8 + bob, 19, 10 + bob], INK),
            ([11, 12 + bob, 22, 23], COAT),
            ([11, 20, 22, 23], SHADE),
            ([15 - step, 14 + bob, 18 - step, 20 + bob], SKIN),
        ]);
        let drawings = [ground, ase.add(SIDE, SIDE, legs), ase.add(SIDE, SIDE, body)];
        let cels = drawings.into_iter().enumerate();
        ase.frames.push(Frame {
            ms,
            cels: cels
                .map(|(layer, drawing)| Cel {
                    layer,
                    drawing,
                    at: [0, 0],
                    opacity: 255,
                    note: Note::default(),
                })
                .collect(),
        });
    }
    let tag = |name: &str, from, to, play, color: [u8; 3]| Tag {
        name: name.to_owned(),
        from,
        to,
        play,
        note: Note {
            color: Some([color[0], color[1], color[2], 255]),
            ..Note::default()
        },
        ..Tag::default()
    };
    ase.tags = vec![
        tag("Idle", 0, 1, Play::PingPong, [91, 110, 225]),
        tag("Walk", 2, 5, Play::Forward, [106, 190, 48]),
    ];
    ase.palette = [INK, SKIN, COAT, SHADE, GROUND]
        .map(|rgba| Swatch {
            rgba,
            name: String::new(),
        })
        .to_vec();
    ase
}

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    let write = |name: &str, bytes: &[u8]| {
        let path = tour.home.join(name);
        std::fs::write(&path, bytes).map(|()| path)
    };
    let why = |error: std::io::Error| error.to_string();
    let file = write("Walker.aseprite", &walk().write()?).map_err(why)?;
    super::open_paint(tour);
    tour.request(ShellRequest::OpenFile(file));
    tour.settle();
    tour.paint_command("view.fit");
    tour.settle();
    tour.shoot("files-pixel-open")?;

    tour.paint_command("anim.tag");
    tour.settle();
    tour.shoot("files-pixel-tag")?;
    close(tour);

    tour.paint_command("file.export.sprite_sheet");
    tour.settle();
    tour.shoot("files-pixel-sheet")?;
    close(tour);

    tour.paint_command("file.export.gif");
    tour.settle();
    tour.shoot("files-pixel-gif")?;
    close(tour);

    // A sheet with a gap between its frames, cut again.
    let (sheet, width, height) = sheet()?;
    let png = sue_io::encode_png_small(width, height, &sheet)?;
    let path = tour.home.join("Walker sheet.png");
    std::fs::write(&path, &png).map_err(why)?;
    std::fs::copy(&path, tour.dir.join("files-pixel-made-sheet.png")).map_err(why)?;
    tour.request(ShellRequest::Picked {
        pick: FilePick::open(
            Some(AppletId::new(sue_paint::ID).expect("a valid id")),
            "sprite-sheet-in",
            "Import Sprite Sheet",
        ),
        path,
    });
    tour.settle();
    tour.shoot("files-pixel-cells")?;
    close(tour);

    // What the format cannot hold is asked about.
    tour.paint_command("layer.toggle.clip");
    tour.paint_command("file.save");
    tour.settle();
    tour.shoot("files-pixel-save")?;
    close(tour);
    Ok(())
}

/// The walk as a grid of three, three times as large.
fn sheet() -> Result<(Vec<u8>, u32, u32), String> {
    use sue_io::sheet::{Layout, Maker, Settings};
    let ase = walk();
    let mut maker = Maker::new(Settings {
        layout: Layout::Grid(3),
        scale: 3,
        ..Settings::default()
    });
    let trouble = |trouble| format!("{trouble:?}");
    for frame in 0..ase.frames.len() {
        let mut whole = vec![0; (SIDE * SIDE * 4) as usize];
        for layer in 0..ase.layers.len() {
            let over = ase.cel_over(layer, frame).unwrap_or_default();
            let pixels = whole.as_chunks_mut::<4>().0.iter_mut();
            for (pixel, over) in pixels.zip(over.as_chunks::<4>().0) {
                if over[3] > 0 {
                    *pixel = *over;
                }
            }
        }
        maker.add(0, [SIDE, SIDE], &whole).map_err(trouble)?;
    }
    let sheet = maker.finish().map_err(trouble)?;
    Ok((sheet.rgba, sheet.size[0], sheet.size[1]))
}

/// Presses Escape, which closes the dialog in front.
fn close(tour: &mut Tour<'_>) {
    for pressed in [true, false] {
        tour.camera.input.push(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    tour.settle();
}
