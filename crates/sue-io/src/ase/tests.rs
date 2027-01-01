use super::testkit::{self as kit, COLORS, Head};
use super::*;

fn head(depth: u16, flags: u32) -> Head {
    Head {
        size: [4, 4],
        depth,
        flags,
        speed: 0,
        clear: 0,
    }
}

/// The pixel of `cel` at a place of the picture.
fn pixel(ase: &Ase, cel: &Cel, [x, y]: [i32; 2]) -> Option<[u8; 4]> {
    let drawing = &ase.drawings[cel.drawing];
    let (x, y) = (x - cel.at[0], y - cel.at[1]);
    let inside = (0..drawing.width as i32).contains(&x) && (0..drawing.height as i32).contains(&y);
    inside
        .then(|| drawing.rgba.as_chunks::<4>().0[y as usize * drawing.width as usize + x as usize])
}

#[test]
fn every_part_of_a_file_is_read_in_each_color_depth() {
    for depth in [32, 16, 8] {
        let bytes = kit::sprite(depth);
        assert!(sniff(&bytes), "{depth}");
        let ase = read(&bytes).unwrap();
        assert_eq!((ase.width, ase.height), (8, 8));
        assert_eq!(ase.mode.bits(), depth);
        assert_eq!(ase.grid, [0, 0, 16, 16]);
        let layers: Vec<_> = ase
            .layers
            .iter()
            .map(|l| (l.name.as_str(), l.group, l.depth, l.opacity, l.editable))
            .collect();
        assert_eq!(
            layers,
            [
                ("Background", false, 0, 255, true),
                ("Hero", true, 0, 255, true),
                ("Body", false, 1, 255, true),
                ("Cape", false, 1, 128, false),
            ]
        );
        assert!(ase.layers[0].background && ase.layers[0].still);
        assert_eq!(ase.layers[1].blend, BlendMode::Through, "flag 2 is off");
        assert_eq!(ase.layers[3].blend, BlendMode::Multiply);
        assert_eq!(ase.layers[2].note.text, "keep it round");
        assert_eq!(ase.layers[2].note.color, Some([92, 178, 96, 255]));
        let times: Vec<u16> = ase.frames.iter().map(|frame| frame.ms).collect();
        assert_eq!(times, [100, 100, 50, 250]);
        // The body, raw in the first frame, is the same drawing in the
        // second and another in the third, where it leaves the canvas.
        let body = |frame: usize| ase.frames[frame].cels.iter().find(|cel| cel.layer == 2);
        assert_eq!(body(0).unwrap().drawing, body(1).unwrap().drawing);
        assert_ne!(body(0).unwrap().drawing, body(2).unwrap().drawing);
        assert_eq!(body(2).unwrap().at, [5, -1]);
        assert!(body(3).is_none());
        let skin = |rgba: [u8; 4]| {
            let [_, g, _, a] = rgba;
            if depth == 16 { [g, g, g, a] } else { rgba }
        };
        assert_eq!(
            pixel(&ase, body(0).unwrap(), [1, 2]),
            Some(skin(COLORS[2].0))
        );
        assert_eq!(pixel(&ase, body(0).unwrap(), [1, 3]), Some([0; 4]), "clear");
        assert_eq!(
            pixel(&ase, body(0).unwrap(), [2, 4]),
            Some(skin(COLORS[3].0))
        );
        let cape = ase.frames[2]
            .cels
            .iter()
            .find(|cel| cel.layer == 3)
            .unwrap();
        assert_eq!((cape.opacity, cape.at), (200, [0, 4]));
        assert_eq!(pixel(&ase, cape, [0, 4]), Some(skin(COLORS[1].0)));
        let tags: Vec<_> = ase
            .tags
            .iter()
            .map(|t| {
                (
                    t.name.as_str(),
                    t.from,
                    t.to,
                    t.play,
                    t.repeat,
                    t.note.color,
                )
            })
            .collect();
        assert_eq!(
            tags,
            [
                ("Idle", 0, 1, Play::Forward, 0, Some([226, 76, 76, 255])),
                ("Walk", 2, 3, Play::PingPong, 3, Some([74, 132, 220, 255])),
            ]
        );
        let palette: Vec<_> = ase
            .palette
            .iter()
            .map(|s| (s.rgba, s.name.as_str()))
            .collect();
        assert_eq!(palette, COLORS);
        assert_eq!(
            ase.slices,
            [
                kit::slice("Head", [1, 2, 3, 4]),
                kit::user_data("hit box", None)
            ]
            .concat()
        );
        assert_eq!(ase.lost, Lost::default());
    }
}

#[test]
fn the_background_shows_the_color_of_the_clear_place() {
    let colors = [([9, 8, 7, 0], ""), ([1, 2, 3, 255], "")];
    let frame = vec![
        kit::palette(&colors),
        kit::layer("Ground", 1 | 2 | 8, 0, 0, 0, 255),
        kit::layer("Ink", 3, 0, 0, 0, 255),
        kit::raw_cel(0, [0, 0], 255, [2, 1], &[0, 1]),
        kit::raw_cel(1, [0, 0], 255, [3, 1], &[0, 1, 9]),
    ];
    let ase = read(&kit::file(head(8, 1), &[(0, frame)])).unwrap();
    assert_eq!(ase.drawings[0].rgba[..], [9, 8, 7, 255, 1, 2, 3, 255]);
    assert_eq!(
        ase.drawings[1].rgba[..],
        [0, 0, 0, 0, 1, 2, 3, 255, 0, 0, 0, 0],
        "a place past the palette is clear"
    );
    assert_eq!(ase.frames[0].ms, 100, "no time given anywhere");
    // And back to the same places.
    let back = read(&ase.write().unwrap()).unwrap();
    assert_eq!(back, ase);
}

#[test]
fn older_palettes_times_and_opacities_are_understood() {
    // Two to pass over, then two colors, and one after one more.
    let old = [
        &[2, 0][..],
        &[2, 2, 10, 20, 30, 40, 50, 60],
        &[1, 1, 7, 8, 9],
    ]
    .concat();
    let frame = |kind: u16| {
        vec![
            kit::chunk(kind, &old),
            // Without the header's first flag its opacity says nothing.
            kit::layer("Ink", 3, 0, 0, 0, 17),
            kit::raw_cel(0, [0, 0], 255, [3, 1], &[2, 3, 5]),
        ]
    };
    let mut plain = head(8, 0);
    plain.speed = 70;
    let ase = read(&kit::file(plain, &[(0, frame(0x0004)), (30, vec![])])).unwrap();
    assert_eq!(
        ase.drawings[0].rgba[..],
        [10, 20, 30, 255, 40, 50, 60, 255, 7, 8, 9, 255]
    );
    assert_eq!(ase.layers[0].opacity, 255);
    assert_eq!([ase.frames[0].ms, ase.frames[1].ms], [70, 30]);
    // 0 to 63 in the oldest kind.
    let ase = read(&kit::file(plain, &[(0, frame(0x0011))])).unwrap();
    assert_eq!(ase.palette[2].rgba, [40, 80, 121, 255]);
    // The newer palette wins, whatever order they stand in.
    let mut both = frame(0x0004);
    both.push(kit::palette(&[([1, 1, 1, 255], ""); 6]));
    let ase = read(&kit::file(plain, &[(0, both)])).unwrap();
    assert_eq!(ase.drawings[0].rgba[..], [1, 1, 1, 255].repeat(3));
}

#[test]
fn tiles_become_pixels_turned_as_they_were() {
    // Tile 1 is a corner: a b / c d; tile 0 is empty.
    let [a, b, c, d] = [
        [1, 0, 0, 255],
        [2, 0, 0, 255],
        [3, 0, 0, 255],
        [4, 0, 0, 255],
    ];
    let pixels = [[[0; 4]; 4].concat(), [a, b, c, d].concat()].concat();
    let frame = |set: u32| {
        vec![
            kit::tileset(5, [2, 2], 2, &pixels),
            kit::tile_layer("Map", set),
            kit::tile_cel(
                0,
                [1, 0],
                [3, 2],
                &[1, 0, 1 | 1 << 29, 1 | 1 << 30, 1 | 1 << 31, 9],
            ),
        ]
    };
    let ase = read(&kit::file(head(32, 1), &[(10, frame(5))])).unwrap();
    assert!(ase.lost.tiles && !ase.lost.tiles_elsewhere);
    let cel = &ase.frames[0].cels[0];
    let drawing = &ase.drawings[cel.drawing];
    assert_eq!((drawing.width, drawing.height, cel.at), (6, 4, [1, 0]));
    let red: Vec<u8> = drawing.rgba.iter().step_by(4).copied().collect();
    assert_eq!(
        red,
        [
            1, 2, 0, 0, 2, 1, //
            3, 4, 0, 0, 4, 3, //
            3, 4, 1, 3, 0, 0, //
            1, 2, 2, 4, 0, 0,
        ]
    );
    // A layer whose tiles are in another file shows nothing, and says so.
    let ase = read(&kit::file(head(32, 1), &[(10, frame(6))])).unwrap();
    assert!(ase.lost.tiles_elsewhere && ase.frames[0].cels.is_empty());
}

#[test]
fn what_sue_has_no_place_for_is_named() {
    let mut frame = vec![
        kit::profile(1),
        kit::layer("Photo", 3 | 64, 0, 0, 0, 255),
        kit::raw_cel(0, [0, 0], 255, [1, 1], &[1, 2, 3, 4]),
        // Placed between pixels.
        kit::chunk(0x2006, &[&1_u32.to_le_bytes()[..], &[0; 32]].concat()),
    ];
    // A property an extension keeps: one map with one yes or no.
    let map = [
        &4_u32.to_le_bytes()[..],
        &23_u32.to_le_bytes(),
        &1_u32.to_le_bytes(),
        &0_u32.to_le_bytes(),
        &1_u32.to_le_bytes(),
        &[2, 0, b'o', b'n', 1, 0, 1],
    ]
    .concat();
    frame.push(kit::chunk(0x2020, &map));
    let ase = read(&kit::file(head(32, 1), &[(10, frame)])).unwrap();
    assert!(ase.layers[0].reference);
    assert!(ase.lost.scaled && ase.lost.properties);
    assert!(!ase.lost.tiles && !ase.lost.order && !ase.lost.palettes);
    // A palette that changes later: the colors follow it.
    let first = vec![
        kit::palette(&[([0; 4], ""), ([10, 0, 0, 255], "")]),
        kit::layer("Ink", 3, 0, 0, 0, 255),
        kit::raw_cel(0, [0, 0], 255, [1, 1], &[1]),
    ];
    let second = vec![
        kit::palette(&[([0; 4], ""), ([0, 10, 0, 255], "")]),
        kit::raw_cel(0, [0, 0], 255, [1, 1], &[1]),
    ];
    let ase = read(&kit::file(head(8, 1), &[(10, first), (10, second)])).unwrap();
    assert!(ase.lost.palettes);
    assert_eq!(ase.palette[1].rgba, [10, 0, 0, 255]);
    assert_eq!(ase.drawings[1].rgba[..], [0, 10, 0, 255]);
}

#[test]
fn a_file_written_again_reads_the_same() {
    for depth in [32, 16, 8] {
        let ase = read(&kit::sprite(depth)).unwrap();
        let bytes = ase.write().unwrap();
        assert!(sniff(&bytes));
        assert_eq!(read(&bytes).unwrap(), ase, "{depth}");
    }
    // A color the palette lacks cannot be written by its place.
    let mut ase = read(&kit::sprite(8)).unwrap();
    assert!(ase.fits_palette());
    let drawing = ase.add(1, 1, vec![1, 2, 3, 255]);
    ase.frames[3].cels.push(Cel {
        layer: 2,
        drawing,
        at: [0, 0],
        opacity: 255,
        note: Note::default(),
    });
    assert!(!ase.fits_palette());
    assert!(ase.write().is_err());
    ase.mode = Mode::Rgba;
    assert_eq!(read(&ase.write().unwrap()).unwrap(), ase);
}

/// Every field of a written file, at the place the description gives it,
/// read without the reader.
#[test]
fn a_written_file_follows_the_description_field_by_field() {
    let ase = read(&kit::sprite(32)).unwrap();
    let bytes = ase.write().unwrap();
    let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let dword = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!(dword(0) as usize, bytes.len(), "file size");
    assert_eq!(word(4), 0xA5E0, "magic number");
    assert_eq!([word(6), word(8), word(10), word(12)], [4, 8, 8, 32]);
    assert_eq!(dword(14), 1, "layer opacity has a valid value");
    assert_eq!(word(18), 100, "speed");
    assert_eq!([dword(20), dword(24)], [0, 0]);
    assert_eq!(bytes[28..32], [0; 4]);
    assert_eq!(word(32), 4, "number of colors");
    assert_eq!(bytes[34..36], [1, 1], "pixel width and height");
    assert_eq!([word(36), word(38), word(40), word(42)], [0, 0, 16, 16]);
    assert!(bytes[44..128].iter().all(|byte| *byte == 0));
    let mut at = 128;
    let mut kinds = Vec::new();
    for ms in [100, 100, 50, 250] {
        let size = dword(at) as usize;
        assert_eq!(word(at + 4), 0xF1FA, "frame's magic number");
        assert_eq!(word(at + 8), ms);
        assert_eq!(word(at + 10), 0);
        let count = dword(at + 12);
        assert_eq!(u32::from(word(at + 6)), count);
        let end = at + size;
        at += 16;
        for _ in 0..count {
            kinds.push(word(at + 4));
            let data = at + 6;
            match word(at + 4) {
                0x2007 => assert_eq!([word(data), word(data + 2), word(data + 4)], [1, 0, 0]),
                0x2019 => {
                    assert_eq!([dword(data), dword(data + 4), dword(data + 8)], [4, 0, 3]);
                    // The second color has a name: flag, color, text.
                    let second = data + 20 + 6;
                    assert_eq!(word(second), 1);
                    assert_eq!(bytes[second + 2..second + 6], [200, 40, 60, 255]);
                    assert_eq!(word(second + 6), 4);
                    assert_eq!(&bytes[second + 8..second + 12], b"Cape");
                }
                0x2005 if word(data + 7) == 1 => {
                    assert_eq!(word(data + 16), 0, "linked to the first frame");
                    assert_eq!(dword(at), 6 + 18);
                }
                0x2005 => {
                    assert_eq!(word(data + 7), 2, "packed");
                    assert_eq!(bytes[data + 9..data + 16], [0; 7], "order and for future");
                    let pixels = usize::from(word(data + 16)) * usize::from(word(data + 18));
                    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(
                        &bytes[data + 20..at + dword(at) as usize],
                    )
                    .unwrap();
                    assert_eq!(raw.len(), pixels * 4);
                }
                _ => {}
            }
            at += dword(at) as usize;
        }
        assert_eq!(at, end, "bytes in this frame");
    }
    assert_eq!(at, bytes.len());
    assert_eq!(
        kinds,
        [
            0x2007, 0x2019, 0x2004, 0x2004, 0x2004, 0x2020, 0x2004, 0x2018, 0x2020, 0x2020, 0x2005,
            0x2005, 0x2022, 0x2020, // the first frame
            0x2005, 0x2005, 0x2005, 0x2005, 0x2005, 0x2005,
        ]
    );
}

#[test]
fn groups_with_an_opacity_of_their_own_say_so_in_the_header() {
    let mut ase = read(&kit::sprite(32)).unwrap();
    ase.layers[1].blend = BlendMode::Normal;
    ase.layers[1].opacity = 90;
    let bytes = ase.write().unwrap();
    assert_eq!(bytes[14], 3);
    assert_eq!(read(&bytes).unwrap(), ase);
}

#[test]
fn other_files_with_the_extension_are_told_apart() {
    assert!(!sniff(b"ASEF\0\x01\0\0\0\0\0\0\0\0\0\0"));
    assert!(!sniff(b"*3DSMAX_ASCIIEXPORT 200\n"));
    assert!(!sniff(&kit::sprite(8)[..5]));
    assert!(read(b"ASEF\0\x01\0\0").is_err());
    let formats = crate::formats(sue_model::registry());
    let bytes = kit::sprite(32);
    let info = formats
        .importer_for(&bytes, "hero.ase")
        .map(|format| format.info().id);
    assert_eq!(info, Some("aseprite"));
}

/// Cut short and changed files: an error or a picture, never more.
#[test]
fn damaged_files_never_hang_or_take_much_memory() {
    let start = sue_core::clock::Instant::now();
    let pixels: Vec<u8> = (0..32).collect();
    let tiles = kit::file(
        head(32, 7),
        &[(
            10,
            vec![
                kit::tileset(0, [2, 2], 2, &pixels),
                kit::tile_layer("Map", 0),
                kit::tile_cel(0, [0, 0], [2, 1], &[1, 0]),
            ],
        )],
    );
    let samples = [kit::sprite(32), kit::sprite(16), kit::sprite(8), tiles];
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below.max(1) as u64) as usize
    };
    let mut opened = 0;
    for bytes in &samples {
        for end in 0..bytes.len() {
            assert!(read(&bytes[..end]).is_err(), "cut at {end}");
        }
        for _ in 0..4000 {
            let mut copy = bytes.clone();
            for _ in 0..=next(4) {
                let at = next(copy.len());
                match next(4) {
                    0 => copy[at] = [0, 1, 127, 128, 255][next(5)],
                    1 => copy[at] ^= 1 << next(8),
                    2 => {
                        copy.remove(at);
                    }
                    _ => {
                        let end = (at + 4).min(copy.len());
                        copy[at..end].fill([0, 255][next(2)]);
                    }
                }
            }
            if let Ok(ase) = read(&copy) {
                opened += 1;
                let size: usize = ase.drawings.iter().map(|drawing| drawing.rgba.len()).sum();
                assert!(size <= MOST_BYTES);
                let _ = ase.still(0);
                let _ = ase.write();
            }
        }
    }
    assert!(opened > 1000, "{opened}");
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

#[test]
fn sizes_are_refused_before_memory_is_taken() {
    // A cel that says it has 65535 by 65535 pixels.
    let frame = vec![
        kit::layer("Ink", 3, 0, 0, 0, 255),
        kit::packed_cel(0, [0, 0], 255, [u16::MAX, u16::MAX], &[0; 64]),
    ];
    let error = read(&kit::file(head(32, 1), &[(1, frame)])).unwrap_err();
    assert!(error.contains("1 GB"), "{error}");
    // A palette of four billion colors.
    let data = [&u32::MAX.to_le_bytes()[..], &[0; 4], &[0; 4], &[0; 8]].concat();
    let frame = vec![kit::chunk(0x2019, &data)];
    assert!(read(&kit::file(head(8, 1), &[(1, frame)])).is_err());
}
