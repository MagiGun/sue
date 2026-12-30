use super::*;

fn app(marker: u8, data: &[u8]) -> Vec<u8> {
    let mut part = vec![255, marker];
    part.extend(((data.len() + 2) as u16).to_be_bytes());
    part.extend(data);
    part
}

#[test]
fn jfif_honors_inches_and_centimeters_but_not_aspect_ratio_or_absurd_values() {
    for (unit, value, expected) in [
        (0, 300u16, None),
        (1, 300, Some(300.)),
        (2, 100, Some(254.)),
        (1, 65535, None),
        (1, 0, None),
    ] {
        let mut body = b"JFIF\0\x01\x02".to_vec();
        body.push(unit);
        body.extend(value.to_be_bytes().repeat(2));
        body.extend([0; 2]);
        let mut bytes = vec![255, 216];
        bytes.extend(app(0xe0, &body));
        bytes.extend(app(0xe1, b"Exif\0\0II\x2a\0\xff\xff\xff\xff"));
        assert_eq!(jpeg(&bytes).density, [expected; 2]);
    }
}

#[test]
fn png_rejects_bad_crc_and_bounded_inflation_stops_oversized_profiles() {
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&vec![0; icc::LIMIT + 1], 1);
    let mut body = b"RGB\0\0".to_vec();
    body.extend(packed);
    let mut bytes = vec![0; 8];
    bytes.extend((body.len() as u32).to_be_bytes());
    bytes.extend(b"iCCP");
    bytes.extend(&body);
    bytes.extend(crate::pictures::crc32(b"iCCP", &body).to_be_bytes());
    let result = png(&bytes)
        .finish(1, 1, vec![1_u8, 2, 3, 4], "RGB", 8)
        .unwrap();
    assert!(result.photo.icc_ignored);
    assert!(result.photo.source_icc.is_none());
    assert_eq!(result.tile.bytes().unwrap(), &[1, 2, 3, 4]);
    let mut bytes = vec![0; 8];
    bytes.extend(9u32.to_be_bytes());
    bytes.extend(b"pHYs");
    bytes.extend(11811u32.to_be_bytes().repeat(2));
    bytes.push(1);
    bytes.extend([0; 4]);
    assert_eq!(png(&bytes).density, [None; 2]);
}

#[test]
fn split_profile_tables_reject_missing_duplicate_and_over_limit_data() {
    let part = |index, count, len| {
        let mut data = b"ICC_PROFILE\0".to_vec();
        data.extend([index, count]);
        data.extend(vec![0; len]);
        app(0xe2, &data)
    };
    for parts in [
        vec![part(1, 2, 8)],
        vec![part(1, 1, 8), part(1, 1, 8)],
        vec![part(0, 1, 8)],
        vec![part(1, 2, 8), part(2, 3, 8)],
        (1..=17).map(|i| part(i, 17, 65_000)).collect(),
    ] {
        let mut bytes = vec![0xff, 0xd8];
        bytes.extend(parts.into_iter().flatten());
        assert_eq!(jpeg(&bytes).profile, Some(Err(())));
    }
}

#[test]
fn exif_offsets_and_chunk_sizes_do_not_walk_past_the_input() {
    let directory = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut web = b"RIFF\x26\0\0\0WEBPEXIF".to_vec();
    web.extend((directory.len() as u32).to_le_bytes());
    web.extend(directory);
    assert_eq!(tiff(directory).orientation, 6);
    assert_eq!(webp(&web).orientation, 6);
    for bytes in [
        web.as_slice(),
        directory.as_slice(),
        b"MM\0\x2a\xff\xff\xff\xff",
        b"II\x2a\0\x08\0\0\0\xff\xff",
        b"12345678\xff\xff\xff\xffeXIf",
    ] {
        for end in 0..=bytes.len() {
            let fragment = &bytes[..end];
            let _ = tiff(fragment);
            let _ = jpeg(fragment);
            let _ = png(fragment);
            let _ = webp(fragment);
        }
    }
    assert!(
        Metadata::default()
            .finish::<u8>(usize::MAX, 2, vec![], "RGB", 8)
            .is_err()
    );
}

#[test]
fn transparent_colors_and_quarter_turns_are_stable_for_one_pixel_axes_and_long_cycles() {
    for (w, h) in [(1, 5), (8, 1), (23, 37), (7, 7)] {
        let original: Vec<_> = (0..w * h)
            .flat_map(|i: usize| [i as u8, (i >> 8) as u8, 10, 0])
            .collect();
        for (forward, back) in [
            (2, 2),
            (3, 3),
            (4, 4),
            (5, 5),
            (6, 8),
            (7, 7),
            (8, 6),
            (23, 23),
        ] {
            let mut rgba = original.clone();
            orient(&mut rgba, w, h, forward).unwrap();
            let (width, height) = if (5..=8).contains(&forward) {
                (h, w)
            } else {
                (w, h)
            };
            orient(&mut rgba, width, height, back).unwrap();
            assert_eq!(rgba, original);
        }
    }
}
