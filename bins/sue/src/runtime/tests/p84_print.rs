//! Sue Paint 0.0.84: what a printer asks for. Colors picked by their
//! inks are drawn, undone, merged, changed, saved and opened again, and
//! each file written has the inks the sliders showed. The files stay in
//! `SUE_TEST_PRINT_OUT` when it is set, for another program to read.

use std::path::{Path, PathBuf};
use std::time::Duration;

use egui::{Event, Modifiers, PointerButton};
use sue_core::EntityId;
use sue_core::clock::Instant;
use sue_io::press::{BLACK, ExactColor, Inks};

use super::paint_3d::{picture, step_named};
use super::*;

const MAGENTA: Inks = [0, u16::MAX, 0, 0];
const TEAL: Inks = [52_428, 0, 26_214, 13_107];

fn exact(paint: &PaintDriver) -> Vec<ExactColor> {
    sue_paint::inks::exact(&paint.runtime.engine.world.arena, picture(paint))
}

fn known(paint: &PaintDriver) -> Vec<Inks> {
    exact(paint).iter().map(|color| color.inks).collect()
}

fn me() -> Option<AppletId> {
    Some(AppletId::new(sue_paint::ID).unwrap())
}

fn picked(paint: &mut PaintDriver, pick: sue_wm::FilePick, path: &Path) {
    paint.runtime.request(
        ShellRequest::Picked {
            pick,
            path: path.to_path_buf(),
        },
        &mut NoTextures,
        paint.now,
    );
    let start = Instant::now();
    while !path.exists() || paint.runtime.transfers.poll() {
        assert!(start.elapsed() < Duration::from_secs(120), "{path:?}");
        paint.step(Vec::new());
    }
    paint.settle(12);
}

fn click(paint: &mut PaintDriver, at: Pos2) {
    paint.drag(at, at, PointerButton::Primary);
}

/// View, Color Profile, Preview Settings: loads the test press, unless
/// one is there `already`, and writes files in CMYK.
fn write_cmyk(paint: &mut PaintDriver, already: bool) {
    paint.command("view.profile_settings");
    paint.settle(8);
    if !already {
        std::fs::create_dir_all(&paint.root).unwrap();
        let path = paint.root.join("press.icc");
        let icc = include_bytes!("../../../../../crates/sue-io/src/press/test-press.icc");
        std::fs::write(&path, icc).unwrap();
        let pick = sue_wm::FilePick::open(me(), "press-profile", "CMYK");
        picked(paint, pick, &path);
    }
    paint.click_text("Use CMYK for Print, PDF, TIFF and Photoshop files");
    paint.click_text("OK");
    paint.settle(4);
}

/// Where the control `name` nearest the middle of the window is: a
/// dialog's, when a palette has one named alike.
fn control(paint: &mut PaintDriver, name: &str) -> Pos2 {
    let middle = Pos2::new(720.0, 450.0);
    step_named(paint, Vec::new())
        .into_iter()
        .filter(|(label, _)| label == name)
        .map(|(_, rect)| rect.center())
        .min_by(|a, b| a.distance(middle).total_cmp(&b.distance(middle)))
        .unwrap_or_else(|| panic!("nothing is named {name:?}"))
}

/// Color Settings: the drawing color by its inks in percent.
fn pick_inks(paint: &mut PaintDriver, percent: [u8; 4]) {
    let chip = control(paint, "Edit drawing color");
    click(paint, chip);
    for (name, ink) in ["C", "M", "Y", "K"].into_iter().zip(percent) {
        let field = control(paint, name);
        click(paint, field);
        paint.step(vec![key(egui::Key::A, Modifiers::COMMAND)]);
        paint.step(vec![Event::Text(ink.to_string())]);
        paint.step(vec![key(egui::Key::Tab, Modifiers::NONE)]);
        paint.settle(3);
    }
    paint.click_text("OK");
    paint.settle(4);
}

/// A line with the pen, `down` points under the middle.
fn line(paint: &mut PaintDriver, down: f32) {
    paint.command("tool.pick.pen");
    paint.settle(4);
    let middle = paint_middle(&paint.runtime) + vec2(0.0, down);
    paint.drag(
        middle - vec2(130.0, 12.0),
        middle + vec2(130.0, 12.0),
        PointerButton::Primary,
    );
    paint.settle(20);
}

/// How many pixels of the RGBA `pixels` are opaque and print `inks`.
fn count(pixels: &[u8], exact: &[ExactColor], inks: Inks) -> usize {
    let Some(color) = exact.iter().find(|color| color.inks == inks) else {
        return 0;
    };
    let [r, g, b] = color.rgb;
    let (pixels, _) = pixels.as_chunks::<4>();
    pixels
        .iter()
        .filter(|pixel| **pixel == [r, g, b, 255])
        .count()
}

/// Where the files stay: the driver's folder, or the one asked for.
fn out(paint: &PaintDriver) -> PathBuf {
    let dir = std::env::var_os("SUE_TEST_PRINT_OUT").map_or(paint.root.join("out"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn written(paint: &mut PaintDriver, name: &str) -> PathBuf {
    let path = out(paint).join(name);
    let _ = std::fs::remove_file(&path);
    let purpose = if name.ends_with("pdf") {
        "book-pdf"
    } else {
        "save-as"
    };
    let pick = sue_wm::FilePick::save(me(), purpose, "Save As", name);
    picked(paint, pick, &path);
    paint.finish_exports();
    path
}

fn read_tiff(path: &Path) -> sue_io::DecodedRaster {
    let read = sue_io::DecodedRaster::decode_picture(&std::fs::read(path).unwrap(), None).unwrap();
    assert_eq!(read.info.color_model, "CMYK", "{path:?}");
    read
}

#[test]
fn p84_colors_picked_by_their_inks_print_them_through_every_edit() {
    let mut paint = PaintDriver::new("p84-print");
    write_cmyk(&mut paint, false);
    assert!(exact(&paint).is_empty());
    pick_inks(&mut paint, [0, 100, 0, 0]);
    assert!(exact(&paint).is_empty(), "nothing is drawn yet");
    let steps = paint.runtime.engine.history.depth();
    line(&mut paint, -90.0);
    assert_eq!(known(&paint), [MAGENTA]);
    assert_eq!(
        paint.runtime.engine.history.depth(),
        steps + 1,
        "the inks are part of the line's step"
    );
    paint.command("edit.undo");
    paint.settle(4);
    assert!(exact(&paint).is_empty(), "undo takes them back");
    paint.command("edit.redo");
    paint.settle(4);
    assert_eq!(known(&paint), [MAGENTA]);

    // Another on a new layer, and a line of black ink.
    paint.command("layer.new");
    paint.settle(6);
    pick_inks(&mut paint, [80, 0, 40, 20]);
    line(&mut paint, 0.0);
    pick_inks(&mut paint, [0, 0, 0, 100]);
    line(&mut paint, 90.0);
    assert_eq!(known(&paint)[..2], [MAGENTA, TEAL]);

    let tiff = written(&mut paint, "drawn.tif");
    let first = read_tiff(&tiff);
    let inks = first.photo.inks.expect("exact inks");
    for wanted in [MAGENTA, TEAL, BLACK] {
        let found = count(first.tile.bytes().unwrap(), &inks.exact, wanted);
        assert!(
            found > 200,
            "{wanted:?}: {found} pixels of {:?}",
            inks.exact
        );
    }
    for name in ["drawn.psd", "drawn.psb", "drawn.pdf"] {
        let path = written(&mut paint, name);
        assert!(path.exists());
    }

    // Merged into one layer, each pixel is what it was.
    paint.command("layer.flatten");
    paint.settle(8);
    let merged = std::fs::read(written(&mut paint, "merged.tif")).unwrap();
    assert!(
        merged == std::fs::read(&tiff).unwrap(),
        "merging changes no ink"
    );

    // Saved, and opened in another session without the profile loaded.
    let project = paint.root.join("print.sue");
    let mut pick = sue_wm::FilePick::save(None, "save-project", "Save", "");
    pick.project_document = Some(picture(&paint));
    picked(&mut paint, pick, &project);
    let (mut runtime, root) = runtime("p84-print-again");
    runtime
        .open_project(&project, &std::fs::read(&project).unwrap())
        .expect("the file opens");
    let mut again = PaintDriver::with(runtime, root);
    let kept = sue_paint::inks::exact(&again.runtime.engine.world.arena, picture(&paint));
    assert_eq!(kept, exact(&paint));
    // The driver has a new canvas in front; the file's own is asked for.
    show(&mut again, picture(&paint));
    write_cmyk(&mut again, false);
    let reopened = written(&mut again, "reopened.tif");
    assert!(
        std::fs::read(&reopened).unwrap() == merged,
        "the same inks after opening"
    );

    // A filter over it: what it changed prints through the profile.
    paint.command("filter.invert");
    paint.settle(8);
    let inverted = read_tiff(&written(&mut paint, "inverted.tif"));
    let found = inverted.photo.inks.map_or(0, |inks| {
        count(inverted.tile.bytes().unwrap(), &inks.exact, MAGENTA)
    });
    assert_eq!(found, 0, "no magenta is left to print");
}

/// Brings the canvas of `picture` to the front.
fn show(paint: &mut PaintDriver, picture: EntityId) {
    for _ in 0..8 {
        if super::paint_3d::picture(paint) == picture {
            return;
        }
        paint.command("window.next_tab");
        paint.settle(6);
    }
    panic!("the canvas is open");
}

#[test]
fn p84_a_cmyk_tiff_opens_with_its_inks_and_saves_no_rgb_over_them() {
    let mut paint = PaintDriver::new("p84-print-open");
    write_cmyk(&mut paint, false);
    pick_inks(&mut paint, [0, 100, 0, 0]);
    line(&mut paint, 0.0);
    let path = written(&mut paint, "open.tif");
    let before = std::fs::read(&path).unwrap();

    // A session that knows no profile takes the file's own.
    let mut other = PaintDriver::new("p84-print-opened");
    let pick = sue_wm::FilePick::open(me(), "open", "Open");
    picked(&mut other, pick, &path);
    assert!(known(&other).contains(&MAGENTA), "{:?}", exact(&other));
    write_cmyk(&mut other, true);
    let again = written(&mut other, "opened.tif");
    let [old, new] = [&path, &again].map(|path| {
        let read = read_tiff(path);
        let inks = read.photo.inks.unwrap();
        count(read.tile.bytes().unwrap(), &inks.exact, MAGENTA)
    });
    assert!(old > 200 && old == new, "{old} {new}");
    // Save goes elsewhere: the inks in the file stay.
    line(&mut other, 60.0);
    other.command("file.save");
    other.settle(20);
    assert!(std::fs::read(&path).unwrap() == before);
}

#[test]
fn p84_a_picture_of_16_bits_is_written_with_the_same_inks() {
    let mut paint = PaintDriver::new("p84-print-deep");
    paint.command("edit.canvas_properties");
    paint.settle(6);
    paint.click_text("16 bit");
    paint.click_text("OK");
    paint.settle(6);
    write_cmyk(&mut paint, false);
    pick_inks(&mut paint, [80, 0, 40, 20]);
    line(&mut paint, -90.0);
    pick_inks(&mut paint, [0, 0, 0, 100]);
    line(&mut paint, 90.0);
    let read = read_tiff(&written(&mut paint, "deep.tif"));
    assert!(read.tile.is_deep());
    let inks = read.photo.inks.expect("exact inks");
    for wanted in [TEAL, BLACK] {
        let found = count(read.tile.bytes().unwrap(), &inks.exact, wanted);
        assert!(found > 200, "{wanted:?}: {found} pixels");
    }
    for name in ["deep.psd", "deep.psb", "deep.pdf"] {
        written(&mut paint, name);
    }
}

#[test]
fn p84_save_leaves_a_tiff_written_in_cmyk_alone() {
    let mut paint = PaintDriver::new("p84-print-save");
    line(&mut paint, 0.0);
    let path = written(&mut paint, "save.tif");
    // An RGB TIFF opened from disk is what Save writes.
    let mut other = PaintDriver::new("p84-print-saved");
    let pick = sue_wm::FilePick::open(me(), "open", "Open");
    picked(&mut other, pick, &path);
    let rgb = std::fs::read(&path).unwrap();
    let save = |paint: &mut PaintDriver| {
        paint.command("file.save");
        paint.settle(20);
    };
    line(&mut other, 60.0);
    save(&mut other);
    other.click_text("Save as TIF");
    other.settle(20);
    let saved = std::fs::read(&path).unwrap();
    assert!(saved != rgb, "Save writes the RGB file");
    // Written over in CMYK it is a file for the printer.
    write_cmyk(&mut other, false);
    let pick = sue_wm::FilePick::save(me(), "save-as", "Save As", "save.tif");
    picked(&mut other, pick, &path);
    let inks = std::fs::read(&path).unwrap();
    read_tiff(&path);
    line(&mut other, -60.0);
    save(&mut other);
    assert!(std::fs::read(&path).unwrap() == inks, "Save leaves it");
}
