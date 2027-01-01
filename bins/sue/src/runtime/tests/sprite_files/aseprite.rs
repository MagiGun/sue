//! Aseprite files: opened, drawn on, undone, saved and opened again.

use super::*;
use sue_io::ase::Play;
use sue_paint::anim::tags;

/// Every frame of the canvas, each once as long as it holds.
fn frames(files: &Files) -> Vec<Vec<[u8; 4]>> {
    let (arena, picture) = (files.arena(), files.picture());
    let length = anim::length(arena, picture).max(1);
    (0..length).map(|at| shown(arena, picture, at)).collect()
}

fn read(path: &std::path::Path) -> Ase {
    ase::read(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn an_aseprite_file_opens_with_its_layers_times_tags_and_palette() {
    let mut files = Files::new("ase-open");
    let path = files.put("hero.aseprite", &testkit::sprite(8));
    files.open(&path);
    assert_eq!(files.names(), ["Background", "Body", "Cape", "Hero"]);
    let (arena, picture) = (files.arena(), files.picture());
    let page = arena.get_by_id(picture).unwrap();
    assert_eq!(sue_model::picture::size(page), Some([8, 8]));
    // 100, 100, 50 and 250 ms are 2, 2, 1 and 5 frames of 20 a second.
    let sequence = anim::timeline(arena, picture).expect("a timeline");
    assert!((sequence.rate.as_f64() - 20.0).abs() < 1e-9);
    assert_eq!(anim::length(arena, picture), 10);
    let found = tags::tags(arena, picture);
    let told: Vec<_> = found
        .iter()
        .map(|tag| (tag.name.as_str(), tag.from, tag.to, tag.play, tag.repeat))
        .collect();
    assert_eq!(
        told,
        [
            ("Idle", 0, 3, Play::Forward, 0),
            ("Walk", 4, 9, Play::PingPong, 3)
        ]
    );
    assert!(files.paint.rect_of("Walk").is_some(), "on the Timeline");
    let sets = paint_color::sets_file(&files.paint);
    assert!(sets.contains("hero"), "{sets}");
    assert!(sets.to_lowercase().contains("c8283c"), "{sets}");
    assert_eq!(files.unsaved(), 0, "nothing was changed yet");
    assert!(files.paint.rect_of("Pixel pen").is_some(), "in hand");
}

#[test]
fn a_still_file_opens_as_a_picture_and_as_layers_of_one() {
    let mut files = Files::new("ase-still");
    let red: Vec<u8> = [200, 40, 60, 255].repeat(4);
    let head = testkit::Head {
        size: [4, 4],
        depth: 32,
        flags: 1,
        speed: 100,
        clear: 0,
    };
    let frame = vec![
        testkit::layer("Dot", 3, 0, 0, 0, 255),
        testkit::raw_cel(0, [1, 1], 255, [2, 2], &red),
    ];
    let bytes = testkit::file(head, &[(100, frame)]);
    let path = files.put("dot.ase", &bytes);
    files.open(&path);
    assert_eq!(files.names(), ["Dot"]);
    assert!(anim::timeline(files.arena(), files.picture()).is_none());
    let flat = shown(files.arena(), files.picture(), 0);
    let filled = flat.iter().filter(|p| **p == [200, 40, 60, 255]).count();
    assert_eq!(filled, 4);
    // Into another canvas as layers.
    files.command("layer.new.raster_top");
    let before = files.names().len();
    files.command("file.import.layers");
    let walk = files.put("walk.aseprite", &testkit::sprite(32));
    files.pick(&walk);
    let names = files.names();
    assert!(names.len() >= before + 4, "{names:?}");
    assert!(names.iter().any(|name| name == "Cape"), "{names:?}");
    files.command("edit.undo");
    assert_eq!(files.names().len(), before, "one step takes them away");
}

#[test]
fn a_broken_aseprite_file_says_so_and_opens_nothing() {
    let mut files = Files::new("ase-broken");
    let before = files.picture();
    let whole = testkit::sprite(32);
    let path = files.put("cut.aseprite", &whole[..150]);
    files.paint.runtime.shell.clear_notices();
    files.open(&path);
    assert_eq!(files.picture(), before);
    assert_eq!(files.paint.runtime.shell.notices(), 1);
}

/// The names, times, tags and palette of a file.
fn shape(file: &Ase) -> (Vec<String>, Vec<u16>, Vec<ase::Tag>, Vec<[u8; 4]>) {
    (
        file.layers.iter().map(|l| l.name.clone()).collect(),
        file.frames.iter().map(|frame| frame.ms).collect(),
        file.tags.clone(),
        file.palette.iter().map(|swatch| swatch.rgba).collect(),
    )
}

#[test]
fn save_writes_an_aseprite_file_back_with_what_was_drawn() {
    for depth in [32, 16, 8] {
        let mut files = Files::new(&format!("ase-save-{depth}"));
        let path = files.put("hero.aseprite", &testkit::sprite(depth));
        let first = read(&path);
        files.open(&path);
        let opened = frames(&files);
        // Save without a change: the same file again.
        files.command("file.save");
        let again = read(&path);
        assert_eq!(shape(&again), shape(&first), "{depth} bits");
        assert_eq!(again.mode, first.mode, "{depth} bits");
        for at in 0..first.frames.len() {
            let (old, new) = (first.still(at), again.still(at));
            for (old, new) in old.layers.iter().zip(&new.layers) {
                assert_eq!(old.pixels, new.pixels, "{depth} bits, frame {at}");
            }
        }
        // A stroke on the drawing in front, undone and done again.
        super::paint_anim::line_on_canvas(&mut files.paint, 0.0);
        files.paint.settle(4);
        let drawn = frames(&files);
        assert_ne!(drawn, opened, "{depth} bits: a stroke");
        assert_eq!(files.unsaved(), 1);
        files.command("edit.undo");
        assert_eq!(frames(&files), opened);
        files.command("edit.redo");
        assert_eq!(frames(&files), drawn);
        files.command("file.save");
        // Black is not in the palette of the indexed file, which is asked
        // about once.
        assert_eq!(files.unsaved(), usize::from(depth == 8), "{depth} bits");
        if depth == 8 {
            files.paint.click_text("Save");
            files.paint.settle(12);
        }
        assert_eq!(files.unsaved(), 0, "{depth} bits: saved");
        let layers = files.names();
        assert_eq!(read(&path).layers.len(), first.layers.len());
        files.open(&path);
        assert_eq!(files.names(), layers);
        assert_eq!(frames(&files), drawn, "{depth} bits: as it was saved");
    }
}

#[test]
fn what_an_aseprite_file_cannot_hold_is_asked_about_once() {
    let mut files = Files::new("ase-ask");
    let path = files.put("hero.aseprite", &testkit::sprite(32));
    files.open(&path);
    let before = std::fs::read(&path).unwrap();
    files.command("layer.toggle.clip");
    files.command("file.save");
    assert_eq!(std::fs::read(&path).unwrap(), before, "asked first");
    assert!(files.paint.rect_of("Save").is_some());
    files.paint.click_text("Save");
    files.paint.settle(12);
    let asked = std::fs::read(&path).unwrap();
    assert_ne!(asked, before, "written after the answer");
    assert_eq!(files.unsaved(), 0);
}

#[test]
fn save_as_makes_an_aseprite_file_of_a_new_canvas() {
    let mut files = Files::new("ase-save-as");
    files.command("layer.new.raster_top");
    let path = files.paint.root.join("made.aseprite");
    let applet = AppletId::new(sue_paint::ID).unwrap();
    let now = files.paint.now;
    files.paint.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(Some(applet), "save-as", "Save As", "made.aseprite"),
            path: path.clone(),
        },
        &mut NoTextures,
        now,
    );
    files.paint.settle(12);
    let made = read(&path);
    assert_eq!(made.frames.len(), 1);
    assert_eq!(made.layers.len(), files.names().len());
    let shown = frames(&files);
    files.open(&path);
    assert_eq!(frames(&files), shown);
}
