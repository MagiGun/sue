use super::*;
use crate::publish::{PictureBook, picture_pdf, picture_pdf_with_profile};
use moxcms::{LutDataType, LutStore, LutType, Matrix3d};
use sue_core::{PixelFormat, RasterTile2D};

/// A synthetic, black-only press with two grid points per input channel.
/// L* decreases with K. The other three ink amounts are always zero.
/// Nothing here comes from a vendor's print profile.
fn test_profile() -> ColorProfile {
    fn table(inputs: u8, outputs: u8, values: Vec<u16>) -> LutWarehouse {
        let curves = |n| LutStore::Store16([0, u16::MAX].repeat(n));
        LutWarehouse::Lut(LutDataType {
            num_input_channels: inputs,
            num_output_channels: outputs,
            num_clut_grid_points: 2,
            matrix: Matrix3d::IDENTITY,
            num_input_table_entries: 2,
            num_output_table_entries: 2,
            input_table: curves(usize::from(inputs)),
            output_table: curves(usize::from(outputs)),
            clut_table: LutStore::Store16(values),
            lut_type: LutType::Lut16,
        })
    }
    let mut profile = ColorProfile::default();
    profile.profile_class = ProfileClass::OutputDevice;
    profile.color_space = DataColorSpace::Cmyk;
    profile.pcs = DataColorSpace::Lab;
    profile.white_point = ColorProfile::new_srgb().white_point;
    profile.media_white_point = Some(profile.white_point);
    profile.lut_a_to_b_perceptual = Some(table(
        4,
        3,
        (0..16)
            .flat_map(|k| [if k % 2 == 0 { 65535 } else { 0 }, 32896, 32896])
            .collect(),
    ));
    profile.lut_b_to_a_perceptual = Some(table(
        3,
        4,
        (0..8)
            .flat_map(|l| [0, 0, 0, if l < 4 { 65535 } else { 0 }])
            .collect(),
    ));
    profile
}

fn black_only() -> &'static PressProfile {
    static PROFILE: std::sync::OnceLock<PressProfile> = std::sync::OnceLock::new();
    PROFILE.get_or_init(|| PressProfile::from_icc(test_profile().encode().unwrap()).unwrap())
}

/// Four inks with dot gain; made by `test-press.py` beside it.
fn four_inks() -> &'static PressProfile {
    static PROFILE: std::sync::OnceLock<PressProfile> = std::sync::OnceLock::new();
    PROFILE
        .get_or_init(|| PressProfile::from_icc(include_bytes!("test-press.icc").to_vec()).unwrap())
}

/// Ink amounts in percent.
fn percent(inks: [u8; 4]) -> Inks {
    inks.map(|ink| (u32::from(ink) * 65535 / 100) as u16)
}

fn split(press: &Separation, rgb: &[[u8; 3]]) -> Vec<[u8; 4]> {
    let mut inks = vec![0; rgb.len() * 4];
    press.separate_into(rgb.as_flattened(), &mut inks).unwrap();
    inks.as_chunks::<4>().0.to_vec()
}

fn split16(press: &Separation, rgb: &[[u16; 3]]) -> Vec<Inks> {
    let mut inks = vec![0; rgb.len() * 4];
    press.separate_into(rgb.as_flattened(), &mut inks).unwrap();
    inks.as_chunks::<4>().0.to_vec()
}

fn shown(rgba: &[u8], press: &Separation, plate: Plate) -> Vec<u8> {
    let mut out = vec![0; rgba.len()];
    press.proof_into(rgba, &mut out, plate).unwrap();
    out
}

#[test]
fn pure_grays_print_in_black_alone_and_only_when_asked() {
    let press = four_inks();
    let grays: Vec<[u8; 3]> = (0..=255).map(|v| [v; 3]).collect();
    let black = split(&Separation::new(press.clone(), true, &[]), &grays);
    assert!(black.iter().all(|inks| inks[..3] == [0; 3]));
    assert_eq!((black[0][3], black[255][3]), (255, 0));
    assert!(black.is_sorted_by(|a, b| a[3] >= b[3]));
    // The tone holds: the print of a gray is as light as the gray, with
    // the press's own black for black.
    let mut print = vec![0; grays.len() * 3];
    press
        .develop_into(black.as_flattened(), &mut print)
        .unwrap();
    for (gray, print) in print.as_chunks::<3>().0.iter().enumerate().skip(128) {
        assert!(
            print[1].abs_diff(gray as u8) <= 8,
            "{gray} prints {print:?}"
        );
    }
    // On 16 bits the steps between those grays stay apart.
    let fine: Vec<[u16; 3]> = (30_000..30_400).map(|v| [v; 3]).collect();
    let fine = split16(&Separation::new(press.clone(), true, &[]), &fine);
    assert!(fine.iter().all(|inks| inks[..3] == [0; 3]));
    assert!(fine.is_sorted_by(|a, b| a[3] >= b[3]));
    assert!(fine[0][3] > fine[100][3] && fine[100][3] > fine[399][3]);
    // One level off gray is a color, and with the box off the profile
    // splits everything, byte for byte.
    let near = [[120, 121, 120], [1, 0, 0]];
    let mut plain = vec![0; 8];
    press
        .separate_into(near.as_flattened(), &mut plain)
        .unwrap();
    let on = split(&Separation::new(press.clone(), true, &[]), &near);
    assert_eq!(on.as_flattened(), plain);
    assert!(on[1][..3].iter().any(|&ink| ink > 0));
    let mut plain = vec![0; grays.len() * 4];
    press
        .separate_into(grays.as_flattened(), &mut plain)
        .unwrap();
    let off = split(&Separation::new(press.clone(), false, &[]), &grays);
    assert_eq!(off.as_flattened(), plain);
    assert!(off[0][..3].iter().any(|&ink| ink > 0));
}

#[test]
fn sixteen_bits_split_finer_than_eight() {
    let press = four_inks();
    let ramp: Vec<[u16; 3]> = (0..257).map(|v| [40_000 + v, 20_000, 9_000]).collect();
    let mut inks = vec![0_u16; ramp.len() * 4];
    press.separate_into(ramp.as_flattened(), &mut inks).unwrap();
    let cyan: std::collections::BTreeSet<u16> =
        inks.as_chunks::<4>().0.iter().map(|inks| inks[0]).collect();
    assert!(cyan.len() > 20, "{} steps in one level", cyan.len());
    // Both depths are one conversion.
    let colors = [[0, 0, 0], [40, 90, 200], [236, 0, 140], [255, 255, 255]];
    let mut coarse = [0_u8; 16];
    press
        .separate_into(colors.as_flattened(), &mut coarse)
        .unwrap();
    let mut fine = [0_u16; 16];
    press
        .separate_into(
            colors.map(|c| c.map(u16::of_byte)).as_flattened(),
            &mut fine,
        )
        .unwrap();
    for (coarse, fine) in coarse.iter().zip(fine) {
        assert!(
            (f32::from(*coarse) - fine.level()).abs() < 1.6,
            "{coarse} {fine}"
        );
    }
}

#[test]
fn an_exact_color_prints_its_numbers_and_blends_in_ink() {
    let press = four_inks();
    let magenta = percent([0, 100, 0, 0]);
    let green = percent([80, 0, 90, 10]);
    let exact = [magenta, green].map(|inks| ExactColor {
        rgb: press.color_of(inks),
        inks,
    });
    // The profile alone would not give those numbers.
    let plain = Separation::new(press.clone(), true, &[]);
    assert_ne!(split(&plain, &[exact[0].rgb])[0], [0, 255, 0, 0]);
    let own = Separation::new(press.clone(), true, &exact);
    assert_eq!(
        split(&own, &exact.map(|color| color.rgb)),
        [[0, 255, 0, 0], magenta_free(green)]
    );
    assert_eq!(own.inks_of(exact[1].rgb), green);
    let wide = exact.map(|color| color.rgb.map(u16::of_byte));
    assert_eq!(split16(&own, &wide), [magenta, green]);

    // Edges against white, black and each other use only those inks, go
    // from one to the other without a step back, and look like the blend
    // on the canvas.
    let ends = |a: [u8; 3], b: [u8; 3]| -> Vec<[u8; 3]> {
        (0..=64_u16)
            .map(|i| {
                std::array::from_fn(|c| {
                    let (a, b) = (u16::from(a[c]), u16::from(b[c]));
                    ((a * (64 - i) + b * i + 32) / 64) as u8
                })
            })
            .collect()
    };
    let edge = split(&own, &ends(exact[0].rgb, [255; 3]));
    assert!(
        edge.iter()
            .all(|inks| [inks[0], inks[2], inks[3]] == [0; 3])
    );
    assert!(edge.is_sorted_by(|a, b| a[1] >= b[1]));
    assert_eq!((edge[0][1], edge[64][1]), (255, 0));
    let line = ends(exact[0].rgb, [0; 3]);
    let edge = split(&own, &line);
    assert!(edge.iter().all(|inks| [inks[0], inks[2]] == [0; 2]));
    assert_eq!(edge[64], [0, 0, 0, 255]);
    let line = ends(exact[0].rgb, exact[1].rgb);
    let edge = split(&own, &line);
    assert!(edge.is_sorted_by(|a, b| a[1] >= b[1] && a[0] <= b[0]));
    // A color off those lines is the profile's.
    let other = [[30, 90, 200]];
    assert_eq!(split(&own, &other), split(&plain, &other));
    // Without the black box, black is not one of the ends.
    let off = Separation::new(press.clone(), false, &exact);
    let dark = [ends(exact[0].rgb, [0; 3])[32]];
    assert_eq!(
        split(&off, &dark),
        split(&Separation::new(press.clone(), false, &[]), &dark)
    );
}

/// `inks` on 8 bits.
fn magenta_free(inks: Inks) -> [u8; 4] {
    assert_eq!(inks[1], 0);
    inks.map(Depth::byte)
}

#[test]
fn black_ink_is_painted_as_the_gray_that_prints_it() {
    let press = four_inks();
    let own = Separation::new(press.clone(), true, &[]);
    assert_eq!(press.color_of(BLACK), [0; 3]);
    assert_eq!(press.color_of([0; 4]), [255; 3]);
    for black in 0..=100_u8 {
        let inks = percent([0, 0, 0, black]);
        let color = press.color_of(inks);
        assert!(color[0] == color[1] && color[1] == color[2]);
        assert!(own.inks_of(color)[3].abs_diff(inks[3]) < 700, "{black} %");
    }
}

#[test]
fn every_pick_gets_a_color_of_its_own_and_keeps_off_the_grays() {
    let press = four_inks();
    let mut known: Vec<ExactColor> = Vec::new();
    // Shades that look alike on the screen, and all steps of black.
    let picks = (0..=20_u16)
        .map(|step| [65_535, 65_535, 40_000 + step * 40, 65_535])
        .chain((0..=100).map(|k| [0, 0, 0, (k * 65_535 / 100) as u16]));
    for inks in picks {
        let rgb = press.color_for(true, &known, inks);
        assert!(known.iter().all(|color| color.rgb != rgb), "{inks:?}");
        let gray = rgb[0] == rgb[1] && rgb[1] == rgb[2];
        assert_eq!(gray, inks[..3] == [0; 3], "{inks:?} {rgb:?}");
        known.push(ExactColor { rgb, inks });
        assert_eq!(press.color_for(true, &known, inks), rgb, "picked again");
    }
    let own = Separation::new(press.clone(), true, &known);
    for color in &known {
        assert_eq!(own.inks_of(color.rgb), color.inks);
    }
    assert_eq!(press.color_for(true, &[], BLACK), [0; 3]);
    // Where grays print in four inks, black alone is a color as well.
    assert_ne!(press.color_for(false, &[], BLACK), [0; 3]);
}

#[test]
fn plates_show_the_inks_and_the_limit_marks_what_exceeds_it() {
    let press = four_inks();
    let inks = [percent([100, 100, 100, 0]), percent([100, 100, 100, 10])];
    let exact = inks.map(|inks| ExactColor {
        rgb: press.color_of(inks),
        inks,
    });
    assert_ne!(exact[0].rgb, exact[1].rgb);
    let own = Separation::new(press.clone(), true, &exact);
    let picture: Vec<u8> = exact
        .iter()
        .flat_map(|c| [c.rgb[0], c.rgb[1], c.rgb[2], 255])
        .chain([0, 0, 0, 255, 0, 0, 0, 0])
        .collect();
    let plate = |plate| shown(&picture, &own, plate);
    assert_eq!(plate(Plate::One(0))[..8], [0, 0, 0, 255, 0, 0, 0, 255]);
    let black = plate(Plate::One(3));
    assert_eq!(black[..4], [255; 4]);
    assert_eq!(black[4..8], [230, 230, 230, 255]);
    // Black prints; a transparent pixel is bare paper.
    assert_eq!(black[8..], [0, 0, 0, 255, 255, 255, 255, 255]);
    const RED: [u8; 4] = [255, 0, 0, 255];
    let marks = |limit| -> Vec<bool> {
        let marked = plate(Plate::Over(limit));
        marked
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| *p == RED)
            .collect()
    };
    assert_eq!(marks(300), [false, true, false, false]);
    assert_eq!(marks(299), [true, true, false, false]);
    assert_eq!(marks(99), [true, true, true, false]);
    assert_eq!(marks(400), [false; 4]);
}

/// [`black_only`] with nothing but the profile's own split.
fn plain() -> Separation {
    Separation::new(black_only().clone(), false, &[])
}

#[test]
fn a_press_must_describe_both_directions() {
    let open = |bytes| PressProfile::from_icc(bytes).unwrap_err();
    assert_eq!(open(vec![0; 132]), PressError::Invalid);
    assert_eq!(
        open(ColorProfile::new_srgb().encode().unwrap()),
        PressError::NotPress
    );
    let mut profile = test_profile();
    profile.lut_b_to_a_perceptual = None;
    assert_eq!(open(profile.encode().unwrap()), PressError::Unsupported);
    let mut short = test_profile().encode().unwrap();
    short.pop();
    assert_eq!(open(short), PressError::Invalid);
    let mut bad_offset = test_profile().encode().unwrap();
    bad_offset[136..140].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(open(bad_offset), PressError::Invalid);
    assert_eq!(
        black_only().separate_into(&[1_u8, 2], &mut [0; 4]),
        Err(PressError::Pixels)
    );
    assert_eq!(
        plain().proof_into(&[0; 8], &mut [0; 4], Plate::All),
        Err(PressError::Pixels)
    );
}

#[test]
fn the_proof_preserves_alpha_and_leaves_the_original_alone() {
    let press = black_only();
    assert!(!press.relative());
    let original = [255, 0, 0, 33, 0, 0, 0, 128, 255, 255, 255, 255].repeat(401);
    let mut proofed = vec![0; original.len()];
    plain()
        .proof_into(&original, &mut proofed, Plate::All)
        .unwrap();
    for row in proofed.as_chunks::<12>().0 {
        assert_eq!([row[3], row[7], row[11]], [33, 128, 255]);
        assert!(
            row[0].abs_diff(row[1]) <= 5 && row[1].abs_diff(row[2]) <= 5,
            "{row:?}"
        );
        assert!(row[4] < 20 && row[8] > 235, "{row:?}");
    }
    assert_eq!(original[..4], [255, 0, 0, 33]);
}

fn pdf_stream(pdf: &[u8], marker: &[u8]) -> Vec<u8> {
    let find =
        |bytes: &[u8], what: &[u8]| bytes.windows(what.len()).position(|w| w == what).unwrap();
    let object = &pdf[find(pdf, marker)..];
    let at = find(object, b"stream\n");
    let dict = std::str::from_utf8(&object[..at]).unwrap();
    let length: usize = dict
        .split("/Length ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    miniz_oxide::inflate::decompress_to_vec_zlib(&object[at + 7..at + 7 + length]).unwrap()
}

#[test]
fn a_book_embeds_the_press_once_and_stores_real_four_ink_pages() {
    let press = black_only();
    // Cross a strip boundary and include black at zero, half and full
    // opacity so a mistaken use of alpha as K is visible.
    let rgba = [0, 0, 0, 0, 0, 0, 0, 127, 0, 0, 0, 255].repeat(1400);
    let page = RasterTile2D::from_bytes(4200, 1, PixelFormat::Rgba8, rgba.clone()).unwrap();
    let book = PictureBook {
        pages: vec![page.clone(), page],
        dpi: 300.0,
        ..PictureBook::default()
    };
    let rgb = picture_pdf(&book).unwrap();
    let pdf = picture_pdf_with_profile(&book, &[plain()]).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/ColorSpace [/ICCBased ").count(), 2);
    assert_eq!(text.matches("/N 4 /Alternate /DeviceCMYK").count(), 1);
    assert!(!text.contains("/DeviceRGB"));
    assert_eq!(pdf_stream(&pdf, b"/N 4 /Alternate"), press.bytes());
    let inks = pdf_stream(&pdf, b"/Subtype /Image");
    assert_eq!(inks.len(), 4 * 4200);
    for row in inks.as_chunks::<12>().0 {
        assert!(
            row[3] < 8 && row[7] > 60 && row[7] < 200 && row[11] > 245,
            "{row:?}"
        );
        assert!(row.as_chunks::<4>().0.iter().all(|p| p[..3] == [0; 3]));
    }
    assert_eq!(book.pages[0].bytes().unwrap(), rgba);
    assert_eq!(picture_pdf_with_profile(&book, &[]).unwrap(), rgb);
    assert!(String::from_utf8_lossy(&rgb).contains("/ColorSpace /DeviceRGB"));
}

#[test]
fn borrowed_pages_match_precomposited_rgb_pdf_bytes() {
    use crate::pdf::{PdfDocument, PdfImage, PdfItem, PdfPage, write_pdf, write_pdf_with_pages};
    let raw = vec![255, 0, 0, 0, 0, 0, 0, 127, 0, 0, 255, 255];
    let page = RasterTile2D::from_bytes(3, 1, PixelFormat::Rgba8, raw).unwrap();
    let mut doc = PdfDocument {
        pages: vec![PdfPage {
            size: [3., 1.],
            items: vec![PdfItem::Image {
                image: 0,
                rect: [0., 0., 3., 1.],
            }],
        }],
        ..PdfDocument::default()
    };
    let borrowed = write_pdf_with_pages(&doc, &[page], &[]).unwrap();
    doc.images.push(PdfImage {
        width: 3,
        height: 1,
        rgb: vec![255, 255, 255, 128, 128, 128, 0, 0, 255],
    });
    assert_eq!(borrowed, write_pdf(&doc).unwrap());
}

#[test]
fn multiple_pdf_output_buffers_keep_every_pixel_and_validate_the_image_size() {
    use crate::pdf::{PdfDocument, PdfImage, write_pdf_with_profile};
    let press = black_only();
    let mut state = 7_u32;
    let rgb = (0..257 * 258 * 3)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect::<Vec<_>>();
    let mut expected = vec![0; 257 * 258 * 4];
    press.separate_into(&rgb, &mut expected).unwrap();
    let mut doc = PdfDocument {
        images: vec![PdfImage {
            width: 257,
            height: 258,
            rgb,
        }],
        ..PdfDocument::default()
    };
    let pdf = write_pdf_with_profile(&doc, &[plain()]).unwrap();
    assert!(pdf.len() > 16_384, "exercise repeated compressor writes");
    assert_eq!(pdf_stream(&pdf, b"/Subtype /Image"), expected);
    doc.images[0].width = u32::MAX;
    assert!(write_pdf_with_profile(&doc, &[plain()]).is_err());
}

#[test]
fn pages_of_a_book_print_their_own_exact_colors() {
    let press = four_inks();
    let color = press.color_of(percent([0, 100, 0, 0]));
    let page = RasterTile2D::from_bytes(
        1,
        1,
        PixelFormat::Rgba8,
        vec![color[0], color[1], color[2], 255],
    )
    .unwrap();
    let book = PictureBook {
        pages: vec![page.clone(), page],
        dpi: 300.0,
        ..PictureBook::default()
    };
    let exact = [ExactColor {
        rgb: color,
        inks: percent([0, 100, 0, 0]),
    }];
    let pages = [&exact[..], &[]].map(|exact| Separation::new(press.clone(), true, exact));
    let pdf = picture_pdf_with_profile(&book, &pages).unwrap();
    let marker = b"/Subtype /Image";
    let first = pdf.windows(marker.len()).position(|w| w == marker).unwrap();
    assert_eq!(pdf_stream(&pdf, marker), [0, 255, 0, 0]);
    let second = pdf_stream(&pdf[first + marker.len()..], marker);
    assert_eq!(second, split(&pages[1], &[color])[0]);
    assert_ne!(second, [0, 255, 0, 0]);
}

#[test]
fn streamed_books_respect_page_boundaries_and_stop_at_the_first_failure() {
    use crate::pdf::{PdfDocument, PdfItem, PdfPage, write_pdf_from};
    use crate::publish::picture_epub_from;
    let picture = |n: usize| {
        RasterTile2D::from_bytes(4, 8, PixelFormat::Rgba8, [n as u8, 73, 40, 255].repeat(32))
            .unwrap()
    };
    let doc = PdfDocument {
        pages: (0..3)
            .map(|image| PdfPage {
                size: [50.0, 100.0],
                items: vec![PdfItem::Image {
                    image,
                    rect: [0., 0., 50., 100.],
                }],
            })
            .collect(),
        ..PdfDocument::default()
    };
    let trims = [Some([4.0, 3.0, 45.0, 91.0]), None, None];
    let mut pdf = Vec::new();
    let size = write_pdf_from(&doc, 3, &trims, &[], |i| Ok(picture(i)), &mut pdf).unwrap();
    assert_eq!(size, pdf.len());
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains("/TrimBox [4 9 45 97] /BleedBox [0 0 50 100]"),
        "{text}"
    );
    assert_eq!(text.matches("/TrimBox").count(), 1);
    for n in 0..3 {
        assert_eq!(
            text.matches(&format!("/Im{n} ")).count(),
            1,
            "one resource per page"
        );
    }
    let xref: usize = text
        .rsplit_once("startxref\n")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(&pdf[xref..xref + 4], b"xref");
    let load = |i| {
        if i == 1 {
            Err("bad page 2".to_owned())
        } else {
            assert_eq!(i, 0);
            Ok(picture(i))
        }
    };
    assert_eq!(
        write_pdf_from(&doc, 3, &trims, &[], load, &mut Vec::new()).unwrap_err(),
        "bad page 2"
    );
    assert_eq!(
        picture_epub_from(&PictureBook::default(), 90, 3, load, &mut Vec::new()).unwrap_err(),
        "bad page 2"
    );
    let mut epub = Vec::new();
    let size = picture_epub_from(
        &PictureBook::default(),
        90,
        3,
        |i| Ok(picture(i)),
        &mut epub,
    )
    .unwrap();
    assert_eq!(size, epub.len());
    let entries = crate::zip::read_zip(&epub).unwrap();
    assert_eq!(entries[0].0, "mimetype");
    for n in 1..=3 {
        let page = format!("OEBPS/images/page-{n:04}.jpg");
        assert!(
            entries
                .iter()
                .any(|(name, image)| *name == page && image.starts_with(&[0xff, 0xd8]))
        );
    }
}

#[test]
fn a_broken_destination_does_not_fetch_more_pages() {
    use crate::pdf::{PdfDocument, write_pdf_from};
    use std::io;
    struct Full;
    impl io::Write for Full {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("full"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let error = write_pdf_from(
        &PdfDocument::default(),
        3,
        &[],
        &[],
        |_| panic!("input requested"),
        &mut Full,
    )
    .unwrap_err();
    assert_eq!(error, "full");
}
