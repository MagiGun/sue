use super::*;
use crate::ase::testkit;

fn color(rgb: [u8; 3], name: &str) -> Cell {
    Some((rgb, name.to_owned()))
}

fn bare(colors: &[[u8; 3]]) -> Vec<Cell> {
    plain(colors.iter().copied())
}

fn text(name: &str) -> Vec<u8> {
    name.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

#[test]
fn lists_of_text_read_however_they_are_written() {
    let hex = read("hex", b"c8283c\r\n1E1E32\n\nffffff\n").unwrap();
    assert_eq!(
        hex.cells,
        bare(&[[200, 40, 60], [30, 30, 50], [255, 255, 255]])
    );
    let net = read(
        "txt",
        b"; paint.net Palette File\nFFC8283C\n#abc\n#01020380\n",
    )
    .unwrap();
    assert_eq!(
        net.cells,
        bare(&[[200, 40, 60], [170, 187, 204], [1, 2, 3]])
    );
    let gimp = b"GIMP Palette\nName: Night\nColumns: 4\n#\n200  40  60\tCape one\n30 30 50 Untitled\n# Sue: empty cell\n  1 2 3\t#010203\n";
    let gimp = read("gpl", gimp).unwrap();
    assert_eq!(gimp.name.as_deref(), Some("Night"));
    assert_eq!(
        gimp.cells,
        [
            color([200, 40, 60], "Cape one"),
            color([30, 30, 50], ""),
            None,
            color([1, 2, 3], "")
        ]
    );
    let jasc = b"\xef\xbb\xbfJASC-PAL\r\n0100\r\n3\r\n200 40 60\r\n0 0 0 0\r\n30 30 50 255\r\n";
    let jasc = read("pal", jasc).unwrap();
    assert_eq!(
        jasc.cells,
        [color([200, 40, 60], ""), None, color([30, 30, 50], "")]
    );
    assert!(read("pal", b"JASC-PAL\r\n0100\r\n").is_err());
    assert!(read("gpl", b"nothing here").unwrap().cells.is_empty());
}

#[test]
fn a_windows_palette_reads_past_other_chunks() {
    let mut file = b"RIFF\0\0\0\0PAL offl\x03\0\0\0abc\0data\x0c\0\0\0\0\x03\x02\0".to_vec();
    file.extend([200, 40, 60, 0, 30, 30, 50, 4]);
    let riff = read("pal", &file).unwrap();
    assert_eq!(riff.cells, bare(&[[200, 40, 60], [30, 30, 50]]));
    assert!(read("pal", &file[..file.len() - 1]).is_err());
    // A chunk that claims to be as long as can be.
    file[16..20].copy_from_slice(&[255; 4]);
    assert!(read("pal", &file).is_err());
}

#[test]
fn a_color_table_has_its_count_and_its_clear_place() {
    let mut file = vec![0; 768];
    file[..9].copy_from_slice(&[255, 0, 255, 200, 40, 60, 30, 30, 50]);
    // Without a count the black at the end is only filling, but one of it
    // may be a color.
    assert_eq!(
        read("act", &file).unwrap().cells,
        bare(&[[255, 0, 255], [200, 40, 60], [30, 30, 50], [0, 0, 0]])
    );
    file.extend([0, 3, 0, 0]);
    assert_eq!(
        read("ACT", &file).unwrap().cells,
        [None, color([200, 40, 60], ""), color([30, 30, 50], "")]
    );
    assert!(read("act", &file[..700]).is_err());
}

/// Adobe's own description: blocks of a kind, a length and a body.
#[test]
fn swatches_of_every_color_model_read() {
    let swatch = |name: &str, model: &[u8; 4], values: &[f32]| {
        let mut body = (name.len() as u16 + 1).to_be_bytes().to_vec();
        body.extend(text(name));
        body.extend([0, 0]);
        body.extend(model);
        body.extend(values.iter().flat_map(|value| value.to_be_bytes()));
        body.extend([0, 2]);
        let mut out = vec![0, 1];
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
        out
    };
    let mut file = b"ASEF\0\x01\0\0\0\0\0\x07".to_vec();
    file.extend([0xC0, 1, 0, 0, 0, 12, 0, 5]);
    file.extend(text("Warm\0"));
    file.extend(swatch("Cape", b"RGB ", &[1.0, 0.5, 0.0]));
    file.extend(swatch("Ink", b"CMYK", &[0.0, 1.0, 1.0, 0.5]));
    file.extend(swatch("Fog", b"Gray", &[0.5]));
    file.extend(swatch("Snow", b"LAB ", &[1.0, 0.0, 0.0]));
    file.extend(swatch("Red", b"LAB ", &[0.542_9, 80.8, 69.9]));
    file.extend([0xC0, 2, 0, 0, 0, 0]);
    let read_in = read("ase", &file).unwrap();
    assert_eq!(read_in.name.as_deref(), Some("Warm"));
    assert_eq!(
        read_in.cells[..4],
        [
            color([255, 128, 0], "Cape"),
            color([128, 0, 0], "Ink"),
            color([128, 128, 128], "Fog"),
            color([255, 255, 255], "Snow"),
        ]
    );
    // The red of sRGB, as Lab under 5000 K.
    let Some(([r, g, b], _)) = read_in.cells[4] else {
        panic!("no red")
    };
    assert!(r >= 253 && g <= 6 && b <= 6, "{r} {g} {b}");
    for cut in 0..file.len() {
        let _ = read("ase", &file[..cut]);
    }
    // The 3D format of that name is a text, and not this one.
    assert!(
        read("ase", b"*3DSMAX_ASCIIEXPORT\t200\n")
            .unwrap()
            .cells
            .is_empty()
    );
}

#[test]
fn photoshop_swatches_take_the_names_of_the_second_part() {
    let mut file = vec![0, 1, 0, 2];
    file.extend([0, 0, 200, 200, 40, 40, 60, 60, 0, 0]);
    file.extend([0, 1, 0, 0, 255, 255, 255, 255, 0, 0]);
    let old = read("aco", &file).unwrap();
    assert_eq!(old.cells, bare(&[[200, 40, 60], [255, 0, 0]]));
    file.extend([0, 2, 0, 2]);
    file.extend([0, 0, 200, 200, 40, 40, 60, 60, 0, 0, 0, 0, 0, 5]);
    file.extend(text("Cape\0"));
    // Cyan as ink, where 0 is all of it.
    file.extend([0, 2, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0, 1, 0, 0]);
    let new = read("aco", &file).unwrap();
    assert_eq!(
        new.cells,
        [color([200, 40, 60], "Cape"), color([0, 255, 255], "")]
    );
    for cut in 0..file.len() {
        let _ = read("aco", &file[..cut]);
    }
    assert!(read("aco", b"\0\x09\0\x01").is_err());
}

#[test]
fn pictures_and_aseprite_files_give_their_palettes() {
    let ase = read("aseprite", &testkit::sprite(8)).unwrap();
    assert_eq!(ase.cells[0], None, "the clear place");
    assert_eq!(ase.cells[1], color([200, 40, 60], "Cape"));
    assert_eq!(ase.cells.len(), 4);

    let [red, blue] = [[200, 40, 60, 255], [30, 30, 50, 255]];
    let rgba: Vec<u8> = [red, blue, [0; 4], red].concat();
    let tile = sue_core::RasterTile2D::from_bytes(2, 2, sue_core::PixelFormat::Rgba8, rgba);
    let tile = tile.unwrap();
    for extension in ["png", "gif"] {
        let file = crate::encode_as(&tile, extension, 90, 7).unwrap();
        let mut cells = read(extension, &file).unwrap().cells;
        // The fourth place of a GIF's table is black, a color or not.
        cells.retain(|cell| cell.as_ref().is_some_and(|(rgb, _)| *rgb != [0; 3]));
        cells.sort();
        assert_eq!(cells, bare(&[[30, 30, 50], [200, 40, 60]]), "{extension}");
    }
    // A PNG of full colors has none.
    let many: Vec<u8> = (0..40_u32 * 40)
        .flat_map(|at| [at as u8, (at >> 8) as u8, 7, 255])
        .collect();
    let tile = sue_core::RasterTile2D::from_bytes(40, 40, sue_core::PixelFormat::Rgba8, many);
    let file = crate::encode_as(&tile.unwrap(), "png", 90, 7).unwrap();
    assert_eq!(read("png", &file).unwrap_err(), NO_PALETTE);
}

#[test]
fn every_kind_written_reads_back() {
    let cells = vec![
        color([200, 40, 60], "Cape"),
        color([30, 30, 50], ""),
        None,
        color([255, 255, 255], "Sn\u{f6}w \u{1f98a}"),
        color([0, 0, 0], ""),
    ];
    for kind in Kind::ALL {
        let file = write(kind, "Hero", &cells).unwrap();
        let again = read(kind.extension(), &file).unwrap();
        let names = matches!(kind, Kind::Gimp | Kind::Exchange | Kind::Photoshop);
        let places = matches!(kind, Kind::Gimp | Kind::Table);
        let want: Vec<Cell> = cells
            .iter()
            .filter(|cell| places || cell.is_some())
            .map(|cell| {
                cell.clone()
                    .map(|(rgb, name)| (rgb, if names { name } else { String::new() }))
            })
            .collect();
        assert_eq!(again.cells, want, "{kind:?}");
        let called = matches!(kind, Kind::Gimp | Kind::Exchange);
        assert_eq!(again.name.as_deref(), called.then_some("Hero"), "{kind:?}");
    }
    let many = vec![color([1, 2, 3], ""); 257];
    assert!(write(Kind::Table, "Many", &many).is_err());
    assert!(write(Kind::Hex, "Many", &many).is_ok());
}

/// The bytes that the descriptions of the formats ask for.
#[test]
fn the_files_are_laid_out_as_their_descriptions_say() {
    let one = [color([200, 40, 60], "A")];
    assert_eq!(write(Kind::Hex, "", &one).unwrap(), b"c8283c\n");
    assert_eq!(
        write(Kind::Jasc, "", &one).unwrap(),
        b"JASC-PAL\r\n0100\r\n1\r\n200 40 60\r\n"
    );
    let riff = b"RIFF\x14\0\0\0PAL data\x08\0\0\0\0\x03\x01\0\xc8\x28\x3c\0";
    assert_eq!(write(Kind::Riff, "", &one).unwrap(), riff);
    let table = write(Kind::Table, "", &one).unwrap();
    assert_eq!(table.len(), 772);
    assert_eq!(table[768..], [0, 1, 255, 255]);
    let photoshop = write(Kind::Photoshop, "", &one).unwrap();
    assert_eq!(
        photoshop,
        [
            0, 1, 0, 1, 0, 0, 200, 200, 40, 40, 60, 60, 0, 0, // as old ones read it
            0, 2, 0, 1, 0, 0, 200, 200, 40, 40, 60, 60, 0, 0, 0, 0, 0, 2, 0, b'A', 0, 0,
        ]
    );
    let exchange = write(Kind::Exchange, "B", &one).unwrap();
    assert_eq!(exchange[..12], *b"ASEF\0\x01\0\0\0\0\0\x03");
    assert_eq!(exchange[12..24], [0xC0, 1, 0, 0, 0, 6, 0, 2, 0, b'B', 0, 0]);
    assert_eq!(exchange[24..30], [0, 1, 0, 0, 0, 24]);
    assert_eq!(exchange[36..40], *b"RGB ");
    assert_eq!(exchange[exchange.len() - 6..], [0xC0, 2, 0, 0, 0, 0]);
}

/// Thousands of damaged copies: an error or some colors, and quickly.
#[test]
fn damaged_palettes_never_crash() {
    let cells = vec![color([200, 40, 60], "Cape"); 20];
    let mut files: Vec<(&str, Vec<u8>)> = Kind::ALL
        .into_iter()
        .map(|kind| (kind.extension(), write(kind, "Hero", &cells).unwrap()))
        .collect();
    files.push(("aseprite", testkit::sprite(8)));
    let mut state = 0x2545_f491_u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize
    };
    for (extension, file) in files {
        for _ in 0..1500 {
            let mut copy = file.clone();
            for _ in 0..=next() % 4 {
                let at = next() % copy.len();
                copy[at] = next() as u8;
            }
            copy.truncate(copy.len() - next() % 3 * (next() % copy.len()) / 2);
            if let Ok(palette) = read(extension, &copy) {
                assert!(palette.cells.len() <= MOST);
            }
        }
    }
}
