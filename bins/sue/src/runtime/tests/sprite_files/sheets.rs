//! Sprite sheets and animated pictures of pixel art, out and in.

use super::*;
use sue_io::picture_ops::read_picture;

/// Exports the canvas in front as a sheet at `path`, with `lines` set in
/// its dialog, and reads both files.
fn export(
    files: &mut Files,
    path: &std::path::Path,
    set: impl FnOnce(&mut PaintDriver),
) -> (Vec<[u8; 4]>, usize, serde_json::Value) {
    files.command("file.export.sprite_sheet");
    set(&mut files.paint);
    files.paint.settle(3);
    files.paint.click_text("Export");
    files.pick(path);
    files.paint.finish_exports();
    let sheet = read_picture(path, &std::fs::read(path).unwrap()).unwrap();
    let data = std::fs::read(path.with_extension("json")).unwrap();
    (
        sheet.bytes().unwrap().as_chunks::<4>().0.to_vec(),
        sheet.width() as usize,
        serde_json::from_slice(&data).unwrap(),
    )
}

fn numbers(value: &serde_json::Value, keys: &[&str]) -> Vec<usize> {
    let number = |key: &&str| value[*key].as_u64().unwrap() as usize;
    keys.iter().map(number).collect()
}

/// The pixels of the frame in `data` whose box is `frame`, as large as the
/// canvas and with what was trimmed put back.
fn cell(sheet: &[[u8; 4]], across: usize, frame: &serde_json::Value) -> Vec<[u8; 4]> {
    let on = numbers(&frame["frame"], &["x", "y", "w", "h"]);
    let lies = numbers(&frame["spriteSourceSize"], &["x", "y", "w", "h"]);
    let whole = numbers(&frame["sourceSize"], &["w", "h"]);
    assert_eq!(on[2..], lies[2..]);
    assert!(lies[0] + lies[2] <= whole[0] && lies[1] + lies[3] <= whole[1]);
    assert!(on[0] + on[2] <= across && (on[1] + on[3]) * across <= sheet.len());
    let mut out = vec![[0; 4]; whole[0] * whole[1]];
    for y in 0..on[3] {
        for x in 0..on[2] {
            out[(lies[1] + y) * whole[0] + lies[0] + x] = sheet[(on[1] + y) * across + on[0] + x];
        }
    }
    out
}

/// What the canvas shows on a frame, without its paper.
fn clear(files: &Files, frame: u32) -> Vec<[u8; 4]> {
    let (arena, picture) = (files.arena(), files.picture());
    let view = anim::frame_view(arena, picture, frame, None, None);
    let options = composite::RenderOptions {
        paper: false,
        drafts: false,
    };
    let flat = composite::flatten_view(arena, picture, options, view.as_ref()).unwrap();
    flat.bytes().unwrap().as_chunks::<4>().0.to_vec()
}

/// Each pixel as a block of `scale` by `scale`.
fn larger(pixels: &[[u8; 4]], across: usize, scale: usize) -> Vec<[u8; 4]> {
    let mut out = Vec::new();
    for row in pixels.chunks(across) {
        for _ in 0..scale {
            out.extend(row.iter().flat_map(|pixel| vec![*pixel; scale]));
        }
    }
    out
}

#[test]
fn a_sprite_sheet_has_every_drawing_and_says_where() {
    let mut files = Files::new("sheet-plain");
    let path = files.put("hero.aseprite", &testkit::sprite(32));
    files.open(&path);
    let out = files.paint.root.join("hero.png");
    let (sheet, across, data) = export(&mut files, &out, |_| {});
    let frames = data["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 4, "a drawing that is held is one frame");
    assert_eq!((across, sheet.len()), (32, 32 * 8), "one row");
    for (frame, at) in frames.iter().zip([0, 2, 4, 5]) {
        assert_eq!(cell(&sheet, across, frame), clear(&files, at), "frame {at}");
    }
    let times: Vec<u64> = frames
        .iter()
        .map(|frame| frame["duration"].as_u64().unwrap())
        .collect();
    assert_eq!(times, [100, 100, 50, 250]);
    let meta = &data["meta"];
    assert_eq!(meta["image"], "hero.png");
    assert_eq!(numbers(&meta["size"], &["w", "h"]), [32, 8]);
    let tags = meta["frameTags"].as_array().unwrap();
    assert_eq!(tags.len(), 2);
    assert_eq!(tags[1]["name"], "Walk");
    assert_eq!(numbers(&tags[1], &["from", "to"]), [2, 3]);
    assert_eq!(tags[1]["direction"], "pingpong");
}

#[test]
fn a_tag_goes_on_a_sheet_larger_trimmed_and_with_a_row_for_each_layer() {
    let mut files = Files::new("sheet-tag");
    let path = files.put("hero.aseprite", &testkit::sprite(32));
    files.open(&path);
    let out = files.paint.root.join("walk.png");
    let (sheet, across, data) = export(&mut files, &out, |paint| {
        super::paint_anim::fill(paint, "Scale", "3");
        super::paint_anim::fill(paint, "Space Around", "2");
        super::paint_anim::fill(paint, "Space Between", "1");
        for tick in ["Trim clear edges", "A row for each layer"] {
            paint.click_text(tick);
            paint.settle(2);
        }
        paint.click_text("Every frame");
        paint.settle(3);
        paint.click_text("Tag Walk");
        paint.settle(3);
    });
    let frames = data["frames"].as_array().unwrap();
    let layers = data["meta"]["layers"].as_array().unwrap();
    let names: Vec<&str> = layers.iter().filter_map(|l| l["name"].as_str()).collect();
    assert_eq!(names, ["Cape", "Body", "Background"]);
    assert_eq!(frames.len(), 6, "the two frames of Walk, for three layers");
    let first = ase::read(&testkit::sprite(32)).unwrap();
    for (row, layer) in [3, 2, 0].into_iter().enumerate() {
        for column in 0..2 {
            let want = first.cel_over(layer, 2 + column);
            let want = want.unwrap_or_else(|| vec![0; 8 * 8 * 4]);
            let want = larger(want.as_chunks::<4>().0, 8, 3);
            let frame = &frames[row * 2 + column];
            assert_eq!(cell(&sheet, across, frame), want, "{row} {column}");
        }
    }
    let tags = data["meta"]["frameTags"].as_array().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(numbers(&tags[0], &["from", "to"]), [0, 1]);
}

/// A sheet made by Sue, cut into its frames again.
#[test]
fn a_sprite_sheet_is_cut_into_a_new_animation() {
    let mut files = Files::new("sheet-in");
    // Five places of 8 by 8, the third of them empty.
    let (width, height) = (40, 8);
    let mut rgba = vec![0; width * height * 4];
    for place in [0, 1, 3, 4] {
        for y in 1..7 {
            for x in 1..=place + 2 {
                let at = (y * width + place * 8 + x) * 4;
                rgba[at..at + 4].copy_from_slice(&[200, 40, 60, 255]);
            }
        }
    }
    let png = sue_io::encode_png_small(width as u32, height as u32, &rgba).unwrap();
    let path = files.put("walk.png", &png);
    files.command("file.import.sprite_sheet");
    files.pick(&path);
    let texts = files.paint.texts.clone();
    assert!(
        texts
            .iter()
            .any(|(text, _)| text.starts_with("4 frames of 8 x 8 px")),
        "{texts:?}"
    );
    let before = files.picture();
    files.paint.click_text("OK");
    files.paint.settle(8);
    let (arena, picture) = (files.arena(), files.picture());
    assert_ne!(picture, before, "a canvas of its own");
    let page = arena.get_by_id(picture).unwrap();
    assert_eq!(sue_model::picture::size(page), Some([8, 8]));
    assert_eq!(page.name(), "walk");
    let sequence = anim::timeline(arena, picture).unwrap();
    assert!((sequence.rate.as_f64() - 10.0).abs() < 1e-9, "100 ms each");
    assert_eq!(anim::length(arena, picture), 4);
    for (frame, place) in [0, 1, 3, 4].into_iter().enumerate() {
        let want: Vec<[u8; 4]> = (0..8)
            .flat_map(|y| (0..8).map(move |x| (y * width + place * 8 + x) * 4))
            .map(|at| [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]])
            .collect();
        assert_eq!(clear(&files, frame as u32), want, "frame {frame}");
    }
    assert_eq!(files.unsaved(), 1, "it is in no file yet");
    files.command("edit.undo");
    assert!(files.arena().get_by_id(picture).is_err(), "one step");
}

#[test]
fn a_gif_of_pixel_art_is_larger_by_whole_pixels_and_keeps_its_colors() {
    let mut files = Files::new("sheet-gif");
    let path = files.put("hero.aseprite", &testkit::sprite(32));
    files.open(&path);
    files.command("file.export.gif");
    super::paint_anim::fill(&mut files.paint, "Scale", "4");
    files.paint.settle(3);
    let out = files.paint.root.join("hero.gif");
    files.paint.click_text("Export");
    files.pick(&out);
    files.paint.finish_exports();
    let bytes = std::fs::read(&out).unwrap();
    // What is held is one picture: the first two frames of the file look
    // alike. All three take half a second.
    let (movie, rate) = sue_io::decode_frames_at_rate(&bytes).unwrap();
    assert!((rate.as_f64() - 6.0).abs() < 1e-9, "{rate:?}");
    assert_eq!(movie.len(), 3);
    for (tile, frame) in movie.iter().zip([0, 4, 5]) {
        let canvas = larger(&shown(files.arena(), files.picture(), frame), 8, 4);
        assert_eq!(tile.bytes().unwrap().as_chunks::<4>().0, canvas, "{frame}");
    }
    let (arena, picture) = (files.arena(), files.picture());
    let first = shown(arena, picture, 0);
    for frame in 1..4 {
        assert_eq!(shown(arena, picture, frame), first, "frame {frame} is held");
    }
}
