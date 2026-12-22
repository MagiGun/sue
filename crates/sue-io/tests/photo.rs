//! Generated in memory. No camera photos, proprietary profiles or file access.
use moxcms::ColorProfile;
use sue_core::{Arena, ComponentKind, PixelFormat, Properties, RasterTile2D, SueFile, Value};
use sue_io::{
    IngestOptions, IngestView, NativeJxlPipeline, PhotoInfo, decode_jpeg, decode_png, encode_jpeg,
    encode_png, formats, ingest_bytes,
};
use sue_model::picture;

fn sample() -> RasterTile2D {
    RasterTile2D::from_bytes(
        3,
        2,
        PixelFormat::Rgba8,
        vec![
            255, 0, 0, 0, 0, 255, 0, 1, 0, 0, 255, 127, 0, 255, 255, 128, 255, 0, 255, 203, 255,
            255, 0, 255,
        ],
    )
    .unwrap()
}

fn exif(orientation: u16, little: bool) -> Vec<u8> {
    let short = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let long = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let mut bytes = if little {
        b"II".to_vec()
    } else {
        b"MM".to_vec()
    };
    bytes.extend(short(42));
    bytes.extend(long(8));
    bytes.extend(short(4));
    for (tag, kind, n) in [
        (274, 3, u32::from(orientation)),
        (282, 5, 62),
        (283, 5, 70),
        (296, 3, 2),
    ] {
        bytes.extend(short(tag));
        bytes.extend(short(kind));
        bytes.extend(long(1));
        if kind == 3 {
            bytes.extend(short(n as u16));
            bytes.extend([0, 0]);
        } else {
            bytes.extend(long(n));
        }
    }
    bytes.extend(long(0));
    for n in [240, 1, 300, 1] {
        bytes.extend(long(n));
    }
    bytes
}

fn app(marker: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0xff, marker];
    out.extend(((body.len() + 2) as u16).to_be_bytes());
    out.extend(body);
    out
}

fn tagged_jpeg(parts: &[Vec<u8>]) -> Vec<u8> {
    let jpg = encode_jpeg(&sample(), 95).unwrap();
    let mut out = jpg[..2].to_vec();
    for part in parts {
        out.extend(part);
    }
    out.extend(&jpg[2..]);
    out
}

fn pixels(tile: &RasterTile2D) -> &[[u8; 4]] {
    tile.bytes().unwrap().as_chunks::<4>().0
}

#[test]
fn exif_orients_ordinary_jpeg_imports_once_in_both_byte_orders() {
    let original = decode_jpeg(&tagged_jpeg(&[])).unwrap().tile;
    for (i, indices) in [
        [0, 1, 2, 3, 4, 5],
        [2, 1, 0, 5, 4, 3],
        [5, 4, 3, 2, 1, 0],
        [3, 4, 5, 0, 1, 2],
        [0, 3, 1, 4, 2, 5],
        [3, 0, 4, 1, 5, 2],
        [5, 2, 4, 1, 3, 0],
        [2, 5, 1, 4, 0, 3],
    ]
    .into_iter()
    .enumerate()
    {
        let mut data = b"Exif\0\0".to_vec();
        data.extend(exif((i + 1) as u16, i % 2 == 0));
        let bytes = tagged_jpeg(&[app(0xe1, &data)]);
        let decoded = decode_jpeg(&bytes).unwrap();
        assert_eq!(pixels(&decoded.tile), indices.map(|j| pixels(&original)[j]));
        assert_eq!(
            (decoded.info.width, decoded.info.height),
            if i < 4 { (3, 2) } else { (2, 3) }
        );
        assert_eq!(decoded.photo.dpi, Some(if i < 4 { 240. } else { 300. }));
        let bundle = formats(sue_model::registry())
            .import(&bytes, "portrait.jpg", &Properties::new())
            .unwrap();
        let entity = &bundle.entities[0];
        assert_eq!(entity.properties().f64(picture::DPI), decoded.photo.dpi);
        assert_eq!(
            entity
                .component(ComponentKind::RasterTile2D)
                .unwrap()
                .as_raster(),
            Some(&decoded.tile)
        );
    }
}

fn profile_part(profile: &[u8], index: u8, count: u8) -> Vec<u8> {
    let mut part = b"ICC_PROFILE\0".to_vec();
    part.extend([index, count]);
    part.extend(profile);
    app(0xe2, &part)
}

#[test]
fn jpeg_reassembles_out_of_order_profile_parts_and_saves_source_in_sue_only() {
    let profile = ColorProfile::new_srgb().encode().unwrap();
    let (a, b) = profile.split_at(profile.len() / 2);
    let jpeg = tagged_jpeg(&[profile_part(b, 2, 2), profile_part(a, 1, 2)]);
    let mut entity = formats(sue_model::registry())
        .import(&jpeg, "split.jpg", &Properties::new())
        .unwrap()
        .entities
        .remove(0);
    let facts = PhotoInfo::take_from_import(&mut entity);
    assert_eq!(facts.source_icc.as_deref(), Some(profile.as_slice()));
    assert!(!facts.icc_ignored);
    assert!(entity.property(picture::SOURCE_ICC).is_none());
    facts.attach(&mut entity);
    let id = entity.id();
    let mut arena = Arena::new();
    arena.insert_keep_id(entity).unwrap();
    let mut project = SueFile::new();
    project.set_arena(&arena);
    let reopened = SueFile::from_bytes(&project.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let image = reopened.get_by_id(id).unwrap();
    assert_eq!(
        image.property(picture::SOURCE_ICC),
        Some(&Value::Bytes(profile))
    );
    let flat = encode_png(
        image
            .component(ComponentKind::RasterTile2D)
            .unwrap()
            .as_raster()
            .unwrap(),
    )
    .unwrap();
    assert!(decode_png(&flat).unwrap().photo.source_icc.is_none());
}

#[test]
fn broken_input_profile_never_tags_pixels_or_blocks_the_photo() {
    let profile = ColorProfile::new_srgb().encode().unwrap();
    let mut wrong = profile.clone();
    wrong[16..20].copy_from_slice(b"CMYK");
    let mut bad_range = profile.clone();
    bad_range[136..140].copy_from_slice(&u32::MAX.to_be_bytes());
    let original = decode_jpeg(&tagged_jpeg(&[])).unwrap().tile;
    for parts in [
        vec![profile_part(&profile, 1, 2)],
        vec![profile_part(&profile, 1, 1), profile_part(&profile, 1, 1)],
        vec![profile_part(&wrong, 1, 1)],
        vec![profile_part(&bad_range, 1, 1)],
    ] {
        let jpeg = tagged_jpeg(&parts);
        let decoded = decode_jpeg(&jpeg).unwrap();
        assert_eq!(decoded.tile, original);
        assert_eq!(decoded.photo.source_icc, None);
        assert!(decoded.photo.icc_ignored);
    }
}

fn png_chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut chunk = (body.len() as u32).to_be_bytes().to_vec();
    chunk.extend(name);
    chunk.extend(body);
    let crc = chunk[4..].iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |n, _| {
            (n >> 1) ^ if n & 1 != 0 { 0xedb88320 } else { 0 }
        })
    });
    chunk.extend((!crc).to_be_bytes());
    chunk
}

fn png_with(chunks: &[Vec<u8>]) -> Vec<u8> {
    let png = encode_png(&sample()).unwrap();
    let mut out = png[..33].to_vec();
    for chunk in chunks {
        out.extend(chunk);
    }
    out.extend(&png[33..]);
    out
}

#[test]
fn png_physical_resolution_takes_precedence_and_orientation_preserves_straight_alpha() {
    let mut density = 11811_u32.to_be_bytes().repeat(2);
    density.push(1);
    let png = png_with(&[
        png_chunk(b"pHYs", &density),
        png_chunk(b"eXIf", &exif(8, true)),
    ]);
    let decoded = decode_png(&png).unwrap();
    let source = sample();
    assert_eq!(decoded.photo.dpi, Some(300.));
    assert_eq!(
        pixels(&decoded.tile),
        [2, 5, 1, 4, 0, 3].map(|i| pixels(&source)[i])
    );
    let mut arena = Arena::new();
    let ingested = ingest_bytes(
        &mut arena,
        "scan.png",
        png,
        &NativeJxlPipeline,
        IngestOptions {
            byte_map_width: 64,
            clock: || std::time::Duration::ZERO,
        },
    )
    .unwrap();
    assert_eq!(ingested.view, IngestView::Raster);
    let image = arena.get(ingested.handle).unwrap();
    assert_eq!(image.properties().f64(picture::DPI), Some(300.));
    assert_eq!(image.meta(sue_io::meta::WIDTH), Some("2"));
    assert_eq!(image.meta(sue_io::meta::HEIGHT), Some("3"));
}

#[test]
fn png_profile_converts_the_rgb_values_but_never_the_alpha_channel() {
    // Synthetic profile whose red primary is blue and vice versa.
    let mut profile = ColorProfile::new_srgb().encode().unwrap();
    let count = u32::from_be_bytes(profile[128..132].try_into().unwrap()) as usize;
    for tag in profile[132..]
        .as_chunks_mut::<12>()
        .0
        .iter_mut()
        .take(count)
    {
        if &tag[..4] == b"rXYZ" {
            tag[0] = b'b';
        } else if &tag[..4] == b"bXYZ" {
            tag[0] = b'r';
        }
    }
    let mut data = b"Test RGB\0\0".to_vec();
    data.extend(miniz_oxide::deflate::compress_to_vec_zlib(&profile, 6));
    let png = png_with(&[png_chunk(b"iCCP", &data)]);
    let decoded = decode_png(&png).unwrap();
    assert!(!decoded.photo.icc_ignored);
    assert_eq!(decoded.photo.source_icc, Some(profile));
    for (src, dst) in pixels(&sample()).iter().zip(pixels(&decoded.tile)) {
        assert_eq!(src[3], dst[3]);
        assert!(
            src[0].abs_diff(dst[2]) <= 3
                && src[2].abs_diff(dst[0]) <= 3
                && src[1].abs_diff(dst[1]) <= 3,
            "{src:?} to {dst:?}"
        );
    }
}
