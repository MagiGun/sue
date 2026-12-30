//! Pictures of 16 bits a channel in files: everything a format can hold
//! comes back, and a picture of 8 bits is written as it always was.

use sue_core::{PixelFormat, RasterTile2D};
use sue_io::psd::{Psd, PsdLayer, PsdMask, decode_psd, encode_psd};

/// Every step of 16 bits somewhere, at many opacities.
fn picture(width: u32, height: u32) -> (RasterTile2D, Vec<u16>) {
    let samples: Vec<u16> = (0..width * height)
        .flat_map(|at| {
            let value = (at * 37) as u16;
            let alpha = if at % 5 == 0 {
                at as u16
            } else {
                u16::MAX - at as u16
            };
            [value, value ^ 0x1234, u16::MAX - value, alpha]
        })
        .collect();
    let tile = RasterTile2D::from_samples16(width, height, PixelFormat::Rgba8, &samples).unwrap();
    // One value in 65536 is kept a step short of what it was.
    let kept = tile.samples16().unwrap();
    (tile, kept)
}

fn read(bytes: &[u8], extension: &str) -> RasterTile2D {
    sue_io::picture_ops::read_picture(&std::path::Path::new("a").with_extension(extension), bytes)
        .unwrap()
}

fn split(samples: &[u16]) -> (Vec<u8>, Vec<i8>) {
    samples
        .iter()
        .map(|value| sue_core::split16(*value))
        .unzip()
}

#[test]
fn png_tiff_and_jpeg_xl_keep_every_sample_of_16_bits() {
    // Sizes on both sides of what JPEG XL writes in 9 and in 13 bits.
    for (width, height) in [(131, 77), (600, 3), (2, 9000)] {
        let (tile, samples) = picture(width, height);
        for extension in ["png", "tif", "tiff", "jxl"] {
            let bytes = sue_io::encode_as(&tile, extension, 95, 1).unwrap();
            if extension == "png" {
                assert_eq!(bytes[24], 16, "the header says 16 bits");
            }
            let back = read(&bytes, extension);
            assert!(back.is_deep(), "{extension}");
            assert!(back.samples16().unwrap() == samples, "{extension}");
            assert_eq!(back.bytes(), tile.bytes(), "{extension}");
        }
    }
}

#[test]
fn a_ppm_keeps_the_colors_of_16_bits() {
    // Opaque, for a PPM has no opacity.
    let samples: Vec<u16> = (0..64_u32 * 1024)
        .flat_map(|at| {
            let value = 26_214 + (at % 1024) as u16 * 3;
            [value, value, value, u16::MAX]
        })
        .collect();
    let tile = RasterTile2D::from_samples16(1024, 64, PixelFormat::Rgba8, &samples).unwrap();
    let bytes = sue_io::encode_as(&tile, "ppm", 95, 1).unwrap();
    let back = read(&bytes, "ppm");
    assert!(back.is_deep());
    assert!(back.samples16() == tile.samples16());
}

#[test]
fn a_picture_of_8_bits_is_written_as_before() {
    let (_, mut samples) = picture(40, 30);
    // Opaque: some of these formats lay the picture over white first.
    for pixel in samples.as_chunks_mut::<4>().0 {
        pixel[3] = u16::MAX;
    }
    let deep = RasterTile2D::from_samples16(40, 30, PixelFormat::Rgba8, &samples).unwrap();
    let mut plain = deep.clone();
    plain.set_deep(false);
    assert!(!plain.is_deep());
    let png = sue_io::encode_as(&plain, "png", 95, 1).unwrap();
    assert_eq!(png[24], 8);
    assert!(!read(&png, "png").is_deep());
    // What holds 8 bits only gets the rounded look.
    for extension in ["jpg", "bmp", "webp", "qoi", "tga"] {
        assert_eq!(
            sue_io::encode_as(&deep, extension, 95, 1).unwrap(),
            sue_io::encode_as(&plain, extension, 95, 1).unwrap(),
            "{extension}"
        );
    }
}

#[test]
fn photoshop_files_keep_16_bits_in_layers_masks_and_the_merged_picture() {
    let (width, height) = (90, 53);
    let (_, samples) = picture(width, height);
    let (pixels, fine) = split(&samples);
    let cover: Vec<u16> = (0..40_u32 * 30).map(|at| (at * 53) as u16).collect();
    let (mask, mask_fine) = split(&cover);
    let opaque: Vec<u16> = samples
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[r, g, b, _]| [*r, *g, *b, u16::MAX])
        .collect();
    let (merged, merged_fine) = split(&opaque);
    let layer = PsdLayer {
        fine: fine.clone(),
        mask: Some(PsdMask {
            left: 7,
            top: 5,
            width: 40,
            height: 30,
            pixels: mask.clone(),
            fine: mask_fine.clone(),
            outside: 0,
            enabled: true,
            linked: true,
        }),
        ..PsdLayer::pixels("Fine", -3, 4, width, height, pixels.clone())
    };
    let psd = Psd {
        width,
        height,
        layers: vec![layer],
        merged,
        merged_fine,
        deep: true,
        inks: None,
    };
    for big in [false, true] {
        let bytes = encode_psd(&psd, big).unwrap();
        assert_eq!(&bytes[22..24], &[0, 16], "16 bits a channel");
        let back = decode_psd(&bytes).unwrap();
        assert!(back.deep);
        let layer = &back.layers[0];
        assert_eq!((layer.left, layer.top), (-3, 4));
        assert!(layer.pixels == pixels && layer.fine == fine, "big {big}");
        let shown = layer.mask.as_ref().unwrap();
        assert!(shown.pixels == mask && shown.fine == mask_fine);
        assert!(back.merged == psd.merged && back.merged_fine == psd.merged_fine);
    }
    // The same document in 8 bits stays one of 8.
    let plain = Psd {
        deep: false,
        layers: vec![PsdLayer::pixels("Plain", 0, 0, width, height, pixels)],
        merged: psd.merged.clone(),
        merged_fine: Vec::new(),
        width,
        height,
        inks: None,
    };
    let bytes = encode_psd(&plain, false).unwrap();
    assert_eq!(&bytes[22..24], &[0, 8]);
    let back = decode_psd(&bytes).unwrap();
    assert!(!back.deep && back.layers[0].fine.is_empty());
}
