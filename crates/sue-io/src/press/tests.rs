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
        black_only().separate_into(&[1, 2], &mut [0; 4]),
        Err(PressError::Pixels)
    );
    assert_eq!(
        black_only().proof_into(&[0; 8], &mut [0; 4]),
        Err(PressError::Pixels)
    );
}

#[test]
fn the_proof_preserves_alpha_and_leaves_the_original_alone() {
    let press = black_only();
    assert!(!press.relative());
    let original = [255, 0, 0, 33, 0, 0, 0, 128, 255, 255, 255, 255].repeat(401);
    let mut proofed = vec![0; original.len()];
    press.proof_into(&original, &mut proofed).unwrap();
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
    let pdf = picture_pdf_with_profile(&book, Some(press)).unwrap();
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
    assert_eq!(picture_pdf_with_profile(&book, None).unwrap(), rgb);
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
    let borrowed = write_pdf_with_pages(&doc, &[page], None).unwrap();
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
    let pdf = write_pdf_with_profile(&doc, Some(press)).unwrap();
    assert!(pdf.len() > 16_384, "exercise repeated compressor writes");
    assert_eq!(pdf_stream(&pdf, b"/Subtype /Image"), expected);
    doc.images[0].width = u32::MAX;
    assert!(write_pdf_with_profile(&doc, Some(press)).is_err());
}

#[test]
#[ignore = "set SUE_TEST_CMYK_ICC to a local printer profile"]
fn local_print_profile_proves_and_separates_a_color_chart() {
    let path = std::env::var_os("SUE_TEST_CMYK_ICC").expect("a local CMYK output ICC file");
    let press = PressProfile::from_icc(std::fs::read(path).unwrap()).unwrap();
    let chart = [
        [255, 255, 255],
        [0, 0, 0],
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
    ];
    let mut inks = [0; 20];
    press
        .separate_into(chart.as_flattened(), &mut inks)
        .unwrap();
    let coverage = |p: &[u8]| p.iter().copied().map(u32::from).sum::<u32>();
    assert!(coverage(&inks[..4]) < coverage(&inks[4..8]));
    assert!(
        inks[8..]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3].iter().any(|&c| c > 0))
    );
    let rgba = chart.map(|[r, g, b]| [r, g, b, 173]);
    let mut soft = [0; 20];
    press.proof_into(rgba.as_flattened(), &mut soft).unwrap();
    assert!(soft.as_chunks::<4>().0.iter().all(|p| p[3] == 173));
    assert!(soft[0] > soft[4]);
    assert_ne!(soft, rgba.as_flattened());
    println!("CMYK {inks:?}, proof {soft:?}");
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
    let size = write_pdf_from(&doc, 3, &trims, None, |i| Ok(picture(i)), &mut pdf).unwrap();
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
        write_pdf_from(&doc, 3, &trims, None, load, &mut Vec::new()).unwrap_err(),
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
        None,
        |_| panic!("input requested"),
        &mut Full,
    )
    .unwrap_err();
    assert_eq!(error, "full");
}
