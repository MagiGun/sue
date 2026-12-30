//! CMYK TIFF and Photoshop files: the inks in them are the ones Sue
//! promises, and they open again with the same inks.

use std::io::Cursor;

use sue_core::{Depth, PixelFormat, RasterTile2D};
use sue_io::press::{BLACK, ExactColor, Inks, Plate, PressProfile, Separation};
use sue_io::psd::{
    Psd, PsdLayer, PsdMask, decode_psd_with_features, encode_psd_for, merged_preview,
};
use sue_io::{DecodedRaster, ForPress, encode_as, encode_for, encode_press_tiff};
use tiff::decoder::{Decoder, DecodingResult};
use tiff::tags::Tag;

const MAGENTA: Inks = [0, u16::MAX, 0, 0];
const TEAL: Inks = [52_428, 0, 26_214, 13_107];

const WIDTH: u32 = 64;
/// Rows of one color.
const BAND: u32 = 4;

fn press() -> PressProfile {
    PressProfile::from_icc(include_bytes!("../src/press/test-press.icc").to_vec()).unwrap()
}

fn separation() -> Separation {
    let press = press();
    let mut exact: Vec<ExactColor> = Vec::new();
    for inks in [MAGENTA, TEAL] {
        let rgb = press.color_for(true, &exact, inks);
        exact.push(ExactColor { rgb, inks });
    }
    Separation::new(press, true, &exact)
}

/// Bands of magenta, teal, black, gray, a color the profile splits,
/// magenta at half strength and nothing.
fn colors(separation: &Separation) -> [[u8; 4]; 7] {
    let [magenta, teal] = [MAGENTA, TEAL].map(|inks| separation.color_for(&[], inks));
    let with = |[r, g, b]: [u8; 3], alpha| [r, g, b, alpha];
    [
        with(magenta, 255),
        with(teal, 255),
        [0, 0, 0, 255],
        [128, 128, 128, 255],
        [200, 120, 40, 255],
        with(magenta, 128),
        [0; 4],
    ]
}

fn bands<S: Depth>(colors: &[[S; 4]]) -> Vec<S> {
    colors
        .iter()
        .flat_map(|color| color.repeat((WIDTH * BAND) as usize))
        .collect()
}

/// The sample in the middle of a band.
fn inside(band: usize, channels: usize, channel: usize) -> usize {
    ((band as u32 * BAND + 1) * WIDTH + 9) as usize * channels + channel
}

fn picture<S: Depth>(colors: &[[S; 4]]) -> RasterTile2D {
    let height = colors.len() as u32 * BAND;
    S::raster(WIDTH, height, PixelFormat::Rgba8, bands(colors)).unwrap()
}

#[test]
fn a_tiff_holds_the_promised_inks_and_opens_with_them() {
    let inks = separation();
    let colors = colors(&inks);
    let for_press = ForPress {
        inks: inks.clone(),
        dpi: 350.0,
    };
    let tile = picture(&colors);
    let bytes = encode_for(&tile, "tif", 90, 7, Some(&for_press)).unwrap();
    assert_eq!(bytes, encode_press_tiff(&tile, &for_press).unwrap());
    // The setting is the CMYK one: any other file is as before.
    assert_eq!(
        encode_for(&tile, "png", 90, 7, Some(&for_press)).unwrap(),
        encode_as(&tile, "png", 90, 7).unwrap()
    );
    assert_eq!(
        encode_for(&tile, "tiff", 90, 7, None).unwrap(),
        encode_as(&tile, "tiff", 90, 7).unwrap()
    );

    let mut file = Decoder::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(file.colortype().unwrap(), tiff::ColorType::CMYK(8));
    assert_eq!(
        file.get_tag_u8_vec(Tag::IccProfile).unwrap(),
        inks.press().bytes()
    );
    let DecodingResult::U8(samples) = file.read_image().unwrap() else {
        panic!("8 bits stay 8");
    };
    let written = |band| std::array::from_fn(|ink| samples[inside(band, 4, ink)]);
    assert_eq!(written(0), [0, 255, 0, 0]);
    assert_eq!(written(1), [204, 0, 102, 51]);
    assert_eq!(written(2), [0, 0, 0, 255]);
    let [c, m, y, gray] = written(3);
    assert_eq!([c, m, y], [0; 3]);
    assert!((140..=190).contains(&gray), "{gray}");
    let mut by_profile = [0; 4];
    let color = [200, 120, 40];
    inks.press().separate_into(&color, &mut by_profile).unwrap();
    assert_eq!(written(4), by_profile);
    let [c, m, y, k] = written(5);
    assert!([c, y, k] == [0; 3] && (64..192).contains(&m), "{m}");
    assert_eq!(written(6), [0; 4], "bare paper");

    let read = DecodedRaster::decode_picture(&bytes, None).unwrap();
    assert_eq!(read.info.color_model, "CMYK");
    assert_eq!(read.photo.dpi, Some(350.0));
    assert!(!read.photo.icc_ignored);
    let found = read.photo.inks.unwrap();
    assert_eq!(found.profile, inks.press().bytes());
    let again = Separation::new(press(), true, &found.exact);
    let pixels = read.tile.bytes().unwrap();
    for band in 0..7 {
        let rgb = std::array::from_fn(|c| pixels[inside(band, 4, c)]);
        let inks = again.inks_of(rgb).map(|ink| (u32::from(ink) / 257) as u8);
        assert_eq!(inks, written(band), "band {band} painted {rgb:?}");
    }
    assert_eq!(pixels[inside(2, 4, 0)], 0, "black is black");

    // Without its profile it opens as plain ink on paper, and says so.
    let at = bytes.windows(4).position(|part| part == b"acsp").unwrap();
    let mut broken = bytes;
    broken[at] = 0;
    let read = DecodedRaster::decode_picture(&broken, None).unwrap();
    assert!(read.photo.icc_ignored && read.photo.inks.is_none());
    let pixels = read.tile.bytes().unwrap();
    assert_eq!(pixels[inside(0, 4, 0)..][..4], [255, 0, 255, 255]);
}

#[test]
fn a_deep_tiff_keeps_the_ink_between_two_bytes() {
    let inks = separation();
    let colors = colors(&inks).map(|color| color.map(u16::of_byte));
    // Under the bands a gray shade, each row 3 lighter than the last.
    const ROWS: u32 = 40;
    let shade = (0..ROWS).flat_map(|row| {
        let gray = 30_000 + 3 * row as u16;
        [gray, gray, gray, u16::MAX].repeat(WIDTH as usize)
    });
    let samples = bands(&colors).into_iter().chain(shade).collect();
    let height = colors.len() as u32 * BAND + ROWS;
    let tile = u16::raster(WIDTH, height, PixelFormat::Rgba8, samples).unwrap();
    let for_press = ForPress {
        inks: inks.clone(),
        dpi: 600.0,
    };
    let bytes = encode_press_tiff(&tile, &for_press).unwrap();
    let mut file = Decoder::new(Cursor::new(&bytes)).unwrap();
    let DecodingResult::U16(samples) = file.read_image().unwrap() else {
        panic!("16 bits stay 16");
    };
    let written = |band| std::array::from_fn(|ink| samples[inside(band, 4, ink)]);
    assert_eq!(written(0), MAGENTA);
    assert_eq!(written(1), TEAL);
    assert_eq!(written(2), BLACK);
    let row = |row: u32| ((7 * BAND + row) * WIDTH + 9) as usize * 4;
    let blacks: Vec<u16> = (0..ROWS)
        .map(|at| {
            let inks = &samples[row(at)..][..4];
            assert_eq!(inks[..3], [0; 3]);
            inks[3]
        })
        .collect();
    assert!(blacks.is_sorted_by(|a, b| a > b), "{blacks:?}");

    let read = DecodedRaster::decode_picture(&bytes, None).unwrap();
    assert!(read.tile.is_deep());
    let back = read.tile.samples16().unwrap();
    for at in 0..ROWS {
        let gray = 30_000 + 3 * at as u16;
        assert!(back[row(at)].abs_diff(gray) <= 2, "{}", back[row(at)]);
    }
    // The bands are flat, the shade is not.
    assert_eq!(read.photo.inks.unwrap().exact.len(), 6);
}

#[test]
fn photoshop_files_hold_the_promised_inks_and_open_with_them() {
    let inks = separation();
    let colors = colors(&inks);
    for (big, deep) in [(false, false), (true, false), (false, true), (true, true)] {
        let split = |pixels: &[u8]| -> (Vec<u8>, Vec<i8>) {
            let fine = if deep { pixels.len() } else { 0 };
            (pixels.to_vec(), vec![0; fine])
        };
        let height = colors.len() as u32 * BAND;
        let mut art = PsdLayer::pixels("Art", 0, 0, WIDTH, height, Vec::new());
        (art.pixels, art.fine) = split(&bands(&colors));
        art.mask = Some(PsdMask {
            left: 0,
            top: 0,
            width: WIDTH,
            height,
            pixels: vec![200; (WIDTH * height) as usize],
            fine: Vec::new(),
            outside: 0,
            enabled: true,
            linked: true,
        });
        let (merged, merged_fine) = split(&art.pixels);
        let document = Psd {
            width: WIDTH,
            height,
            layers: vec![art],
            merged,
            merged_fine,
            deep,
            inks: None,
        };
        let bytes = encode_psd_for(&document, big, Some(350.0), Some(&inks)).unwrap();
        assert_eq!(bytes[12..14], [0, 5], "four inks and alpha");
        assert_eq!(bytes[24..26], [0, 4], "CMYK");

        let (read, features) = decode_psd_with_features(&bytes).unwrap();
        assert!(features.profile_converted && !features.profile_ignored && !features.other);
        assert_eq!(read.deep, deep);
        assert_eq!(read.layers[0].mask.as_ref().unwrap().pixels[7], 200);
        let found = read.inks.unwrap();
        assert_eq!(found.profile, inks.press().bytes());
        for wanted in [MAGENTA, TEAL, BLACK] {
            let ink = found.exact.iter().find(|color| color.inks == wanted);
            assert!(ink.is_some(), "{wanted:?} in {:?}", found.exact);
        }
        let again = Separation::new(press(), true, &found.exact);
        for pixels in [&read.layers[0].pixels, &read.merged] {
            for (band, color) in colors.iter().enumerate() {
                let alpha = pixels[inside(band, 4, 3)];
                assert_eq!(alpha, color[3]);
                if alpha == 0 {
                    continue;
                }
                let rgb = std::array::from_fn(|c| pixels[inside(band, 4, c)]);
                let [now, before] = [(&again, rgb), (&inks, [color[0], color[1], color[2]])]
                    .map(|(inks, rgb)| inks.inks_of(rgb));
                for (now, before) in now.into_iter().zip(before) {
                    // A color of the profile goes through it both ways.
                    let off = if band == 4 { 1500 } else { 130 };
                    assert!(now.abs_diff(before) <= off, "band {band}: {now} {before}");
                }
            }
        }
        let (small, size) = merged_preview(&mut Cursor::new(&bytes), 28, || false).unwrap();
        assert_eq!(size, [WIDTH, height]);
        let [r, g, b, a] = small.bytes().unwrap()[..4] else {
            unreachable!()
        };
        assert!(
            r > 180 && g < 60 && b > 90 && a == 255,
            "{:?}",
            [r, g, b, a]
        );
    }
}

#[test]
fn a_photo_in_cmyk_names_no_exact_colors() {
    // No two pixels side by side have the same inks.
    let noise: Vec<u8> = (0..WIDTH * 28)
        .flat_map(|i| {
            let v = (i.wrapping_mul(2_654_435_761) >> 24) as u8;
            [v, v.wrapping_add(i as u8), 255 - v, 255]
        })
        .collect();
    let tile = RasterTile2D::from_bytes(WIDTH, 28, PixelFormat::Rgba8, noise).unwrap();
    let for_press = ForPress {
        inks: separation(),
        dpi: 72.0,
    };
    let bytes = encode_press_tiff(&tile, &for_press).unwrap();
    let read = DecodedRaster::decode_picture(&bytes, None).unwrap();
    assert!(read.photo.inks.unwrap().exact.is_empty());
}

/// The plates and the marks of the preview are the numbers of the file.
/// Both stay in `SUE_TEST_PRINT_OUT` when it is set, for another program
/// to compare.
#[test]
fn the_plates_and_the_marks_show_what_the_file_holds() {
    let out = std::env::var_os("SUE_TEST_PRINT_OUT").map(std::path::PathBuf::from);
    let keep = |name: &str, bytes: &[u8]| {
        if let Some(out) = &out {
            std::fs::write(out.join(name), bytes).unwrap();
        }
    };
    // Every eighth step of the color cube.
    let cube: Vec<u8> = (0..32_768_u32)
        .flat_map(|at| [at >> 10, at >> 5 & 31, at & 31].map(|v| (v * 255 / 31) as u8))
        .collect();
    let (colors, _) = cube.as_chunks::<3>();
    let rgba: Vec<u8> = colors
        .iter()
        .flat_map(|&[r, g, b]| [r, g, b, 255])
        .collect();
    let tile = RasterTile2D::from_bytes(256, 128, PixelFormat::Rgba8, rgba.clone()).unwrap();
    keep("cube-rgb.png", &encode_as(&tile, "png", 90, 7).unwrap());
    let for_press = ForPress {
        inks: Separation::new(press(), false, &[]),
        dpi: 72.0,
    };
    let bytes = encode_press_tiff(&tile, &for_press).unwrap();
    keep("cube.tif", &bytes);
    let mut file = Decoder::new(Cursor::new(&bytes)).unwrap();
    let DecodingResult::U8(samples) = file.read_image().unwrap() else {
        panic!("8 bits stay 8");
    };
    let (inks, _) = samples.as_chunks::<4>();
    let mut shown = vec![0; rgba.len()];
    let mut preview = |name: &str, plate| {
        for_press.inks.proof_into(&rgba, &mut shown, plate).unwrap();
        let tile = RasterTile2D::from_bytes(256, 128, PixelFormat::Rgba8, shown.clone()).unwrap();
        keep(name, &encode_as(&tile, "png", 90, 7).unwrap());
        shown.as_chunks::<4>().0.to_vec()
    };
    for ink in 0..4_u8 {
        let plate = preview(&format!("cube-plate-{ink}.png"), Plate::One(ink));
        for (shown, inks) in plate.iter().zip(inks) {
            let v = 255 - inks[usize::from(ink)];
            assert_eq!(*shown, [v, v, v, 255]);
        }
    }
    let marks = preview("cube-over-300.png", Plate::Over(300));
    let mut marked = 0;
    for (shown, inks) in marks.iter().zip(inks) {
        let total: u32 = inks.iter().map(|&ink| u32::from(ink)).sum();
        assert_eq!(*shown == [255, 0, 0, 255], total * 100 > 300 * 255);
        marked += usize::from(total > 765);
    }
    assert!(marked > 0 && marked < colors.len() / 2, "{marked}");
}
