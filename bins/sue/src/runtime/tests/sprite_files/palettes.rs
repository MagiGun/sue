//! Palette files as Color Sets.

use super::*;
use sue_io::palettes::{Cell, Kind, read, write};

fn sets(files: &Files) -> String {
    paint_color::sets_file(&files.paint)
}

#[test]
fn a_palette_file_of_any_kind_opens_as_a_color_set() {
    let mut files = Files::new("palette-open");
    let canvas = files.picture();
    let cells: Vec<Cell> = [[200, 40, 60], [30, 30, 50]]
        .map(|rgb| Some((rgb, String::new())))
        .to_vec();
    for (at, kind) in Kind::ALL.into_iter().enumerate() {
        // The Adobe swatches too, which end as an Aseprite file does.
        let name = format!("colors{at}");
        let file = format!("{name}.{}", kind.extension());
        let path = files.put(&file, &write(kind, &name, &cells).unwrap());
        files.open(&path);
        let all = sets(&files);
        let line = all.lines().find(|line| line.starts_with(&name));
        let line = line.unwrap_or_else(|| panic!("{file} in {all}"));
        assert!(line.ends_with("#c8283c #1e1e32"), "{line}");
    }
    assert_eq!(files.picture(), canvas, "no canvas was opened");
}

#[test]
fn a_color_set_is_exported_as_the_kind_its_name_ends_in() {
    let mut files = Files::new("palette-export");
    let path = files.put("warm.hex", b"c8283c\n1e1e32\n");
    files.open(&path);
    for kind in Kind::ALL {
        let out = files.paint.root.join(format!("out.{}", kind.extension()));
        let applet = AppletId::new(sue_paint::ID).unwrap();
        let now = files.paint.now;
        files.paint.runtime.request(
            ShellRequest::Picked {
                pick: FilePick::save(Some(applet), "colorset-export", "Export", "out.gpl"),
                path: out.clone(),
            },
            &mut NoTextures,
            now,
        );
        files.paint.settle(4);
        let bytes = std::fs::read(&out).unwrap();
        let palette = read(kind.extension(), &bytes).unwrap();
        let colors: Vec<[u8; 3]> = palette.cells.iter().flatten().map(|c| c.0).collect();
        assert_eq!(colors, [[200, 40, 60], [30, 30, 50]], "{kind:?}");
    }
}
