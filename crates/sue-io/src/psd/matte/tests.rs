use std::io::Cursor;

use crate::psd::{
    Psd, PsdLayer, PsdMask, Reader, decode_psd, decode_psd_with_features, encode_psd_at,
    merged_preview, read_merged,
};

fn number(n: usize, big: bool) -> Vec<u8> {
    if big {
        (n as u64).to_be_bytes().to_vec()
    } else {
        (n as u32).to_be_bytes().to_vec()
    }
}

// Independent RGB file with four planes, optionally a single empty layer.
// Changing the sign of the count alone changes the fourth plane's meaning.
fn external(big: bool, count: Option<i16>, zip: bool, rgba: [u8; 4]) -> Vec<u8> {
    let mut data = b"8BPS".to_vec();
    data.extend(if big { 2_u16 } else { 1 }.to_be_bytes());
    data.extend([0; 6]);
    data.extend(4_u16.to_be_bytes());
    data.extend(1_u32.to_be_bytes());
    data.extend(1_u32.to_be_bytes());
    data.extend(8_u16.to_be_bytes());
    data.extend(3_u16.to_be_bytes());
    data.extend([0; 8]);
    let mut section = vec![];
    if let Some(n) = count {
        let mut info = n.to_be_bytes().to_vec();
        if n != 0 {
            info.extend([0; 18]); // Empty bounds, no layer channels.
            info.extend(b"8BIMnorm");
            info.extend([255, 0, 8, 0]);
            info.extend(12_u32.to_be_bytes());
            info.extend([0; 12]); // No mask, ranges or name.
        }
        section.extend(number(info.len(), big));
        section.extend(info);
        section.extend([0; 4]);
    }
    data.extend(number(section.len(), big));
    data.extend(section);
    if zip {
        data.extend(2_u16.to_be_bytes());
        data.extend(miniz_oxide::deflate::compress_to_vec_zlib(&rgba, 3));
    } else {
        data.extend(0_u16.to_be_bytes());
        data.extend(rgba);
    }
    data
}

fn preview(bytes: &[u8]) -> Vec<u8> {
    let (image, _) = merged_preview(&mut Cursor::new(bytes), 512, || false).unwrap();
    image.bytes().unwrap().to_vec()
}

#[test]
fn transparency_uses_the_signed_count_and_saved_selections_stay_opaque() {
    for big in [false, true] {
        for zip in [false, true] {
            for (count, expected) in [
                (Some(-1), [185, 136, 1, 171]),
                (Some(1), [208, 175, 85, 255]),
                (Some(0), [208, 175, 85, 255]),
                (None, [208, 175, 85, 255]),
            ] {
                let bytes = external(big, count, zip, [208, 175, 85, 171]);
                let (doc, features) = decode_psd_with_features(&bytes).unwrap();
                assert_eq!(doc.merged, expected);
                assert_eq!(features.other, count != Some(-1));
                assert_eq!(preview(&bytes), expected);
            }
        }
    }
}

#[test]
fn cut_short_layer_tables_do_not_read_into_the_composite() {
    for big in [false, true] {
        let mut bytes = external(big, Some(-1), false, [255, 255, 255, 0]);
        let (start, _) = offsets(&bytes, big);
        let width = if big { 8 } else { 4 };
        for length in [1, usize::MAX] {
            bytes[start..start + width].copy_from_slice(&number(length, big));
            assert!(decode_psd(&bytes).is_err());
            // The preview can still seek directly to the composite.
            assert_eq!(preview(&bytes).len(), 4);
        }
    }
}

fn example(rgba: [u8; 4]) -> Psd {
    let mut layer = PsdLayer::pixels("Ink", 0, 0, 1, 1, rgba.to_vec());
    layer.mask = Some(PsdMask {
        left: 0,
        top: 0,
        width: 1,
        height: 1,
        pixels: vec![119],
        outside: 0,
        enabled: false,
        linked: true,
        fine: Vec::new(),
    });
    Psd {
        width: 1,
        height: 1,
        layers: vec![layer],
        merged: rgba.to_vec(),
        ..Psd::default()
    }
}

fn offsets(bytes: &[u8], big: bool) -> (usize, usize) {
    let mut r = Reader { bytes, at: 26, big };
    for _ in 0..2 {
        let len = r.u32().unwrap() as usize;
        r.take(len).unwrap();
    }
    let len = r.length().unwrap();
    (r.at, r.at + len)
}

#[test]
fn only_merged_rgb_is_matted_even_when_the_layer_and_preview_share_values() {
    for big in [false, true] {
        let mut doc = example([34, 61, 113, 124]);
        for flat in [false, true] {
            if flat {
                doc.layers.clear();
            }
            let bytes = encode_psd_at(&doc, big, None).unwrap();
            let (_, at) = offsets(&bytes, big);
            let mut r = Reader {
                bytes: &bytes,
                at,
                big,
            };
            // Inspect the actual merged planes before removing white.
            assert_eq!(
                read_merged(&mut r, 1, 1, 4, 8, 4).unwrap().0,
                [148, 161, 186, 124]
            );
            let (decoded, features) = decode_psd_with_features(&bytes).unwrap();
            assert_eq!(decoded.layers, doc.layers);
            assert_eq!(decoded.merged, [35, 62, 113, 124]);
            assert!(!features.other);
            assert_eq!(preview(&bytes), decoded.merged);
        }
    }
}

#[test]
fn earlier_straight_exports_remain_straight_even_for_pale_colors() {
    for big in [false, true] {
        for dpi in [None, Some(350.0)] {
            for rgba in [[230, 211, 190, 170], [4, 5, 6, 7]] {
                let doc = example(rgba);
                let mut bytes = encode_psd_at(&doc, big, dpi).unwrap();
                let (start, end) = offsets(&bytes, big);
                // The earlier writer ended right after the global mask,
                // followed by one PackBits row for each straight channel.
                let width = if big { 8 } else { 4 };
                let old_end = end - 8 - width;
                assert_eq!(&bytes[old_end..old_end + 8], b"8BIMMtrn");
                bytes.truncate(old_end);
                bytes[start - width..start].copy_from_slice(&number(old_end - start, big));
                bytes.extend(1_u16.to_be_bytes());
                for _ in 0..4 {
                    if big {
                        bytes.extend(2_u32.to_be_bytes());
                    } else {
                        bytes.extend(2_u16.to_be_bytes());
                    }
                }
                for c in rgba {
                    bytes.extend([0, c]);
                }
                assert_eq!(decode_psd(&bytes).unwrap(), doc);
                assert_eq!(preview(&bytes), rgba);
            }
        }
    }
}

#[test]
fn low_alpha_quantization_preserves_the_visible_color() {
    for a in 0..=255_u8 {
        for c in 0..=255_u8 {
            let stored = super::over_white(c, a);
            let mut rgba = [stored, stored, stored, a];
            super::Alpha::White.restore(&mut rgba, &mut []);
            assert_eq!(rgba[3], a);
            assert_eq!(super::over_white(rgba[0], a), stored);
            // Once composited, the round trip costs less than one
            // RGB level, even if a tiny alpha made straight RGB coarse.
            assert!(u16::from(c.abs_diff(rgba[0])) * u16::from(a) < 255);
        }
    }
}

#[test]
#[ignore = "set SUE_PSD_FIXTURES to the public PSD test data folder"]
fn external_vector_mask_composite_loses_the_white_fringe() {
    let root = std::env::var_os("SUE_PSD_FIXTURES").unwrap();
    let bytes = std::fs::read(std::path::Path::new(&root).join("sources/vector_mask.psd")).unwrap();
    let doc = decode_psd(&bytes).unwrap();
    assert_eq!([doc.width, doc.height], [128, 128]);
    let at = 4 * (23 * 128 + 71);
    assert_eq!(&doc.layers[0].pixels[at..at + 4], &[185, 135, 2, 255]);
    assert_eq!(&doc.merged[at..at + 4], &[185, 136, 1, 171]);
    assert_eq!(preview(&bytes), doc.merged);
}
