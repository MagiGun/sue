//! Synthetic RGB profiles in the image resources of tiny PSD and PSB files.

use std::io::Cursor;

use moxcms::ColorProfile;
use sue_io::psd::{
    Psd, PsdLayer, PsdMask, decode_psd, decode_psd_with_features, encode_psd_at, merged_preview,
    psd_info,
};

fn artwork(big: bool) -> Vec<u8> {
    let merged = vec![226, 70, 28, 255, 64, 128, 192, 128];
    let mut ink = PsdLayer::pixels("Ink", 0, 0, 2, 1, merged.clone());
    ink.mask = Some(PsdMask {
        left: 0,
        top: 0,
        width: 2,
        height: 1,
        pixels: vec![37, 139],
        outside: 0,
        enabled: false,
        linked: true,
        fine: Vec::new(),
    });
    let mut hidden = PsdLayer::pixels("Study", 1, 0, 1, 1, vec![35, 110, 219, 103]);
    hidden.visible = false;
    let document = Psd {
        width: 2,
        height: 1,
        layers: vec![ink, hidden],
        merged,
        ..Psd::default()
    };
    encode_psd_at(&document, big, Some(350.0)).unwrap()
}

// Put the profile after the existing resolution. Both versions use
// four-byte resource lengths and even padding for names and payloads.
fn embed(mut file: Vec<u8>, profile: &[u8]) -> Vec<u8> {
    assert_eq!(&file[26..30], &[0; 4]);
    let len = u32::from_be_bytes(file[30..34].try_into().unwrap());
    let mut resource = b"8BIM".to_vec();
    resource.extend(1039_u16.to_be_bytes());
    resource.extend(b"\x04Test\0");
    resource.extend((profile.len() as u32).to_be_bytes());
    resource.extend(profile);
    if profile.len() % 2 == 1 {
        resource.push(0);
    }
    let at = 34 + len as usize;
    file[30..34].copy_from_slice(&(len + resource.len() as u32).to_be_bytes());
    file.splice(at..at, resource);
    file
}

// Exchange red and blue primaries, as in the photo import tests.
fn swapped() -> Vec<u8> {
    let mut source = ColorProfile::new_srgb();
    // The test changes both primaries and tone curves. Keeping sRGB's
    // CICP tag would describe a different transfer function to the reader.
    source.cicp = None;
    let mut profile = source.encode().unwrap();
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
    profile
}

fn preview(bytes: &[u8]) -> Vec<u8> {
    let (tile, size) = merged_preview(&mut Cursor::new(bytes), 2, || false).unwrap();
    assert_eq!(size, [2, 1]);
    tile.bytes().unwrap().to_vec()
}

fn assert_swap(before: &[u8], after: &[u8]) {
    assert_eq!(before.len(), after.len());
    for (src, dst) in before
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.as_chunks::<4>().0)
    {
        assert_eq!(src[3], dst[3]);
        for i in 0..3 {
            assert!(src[2 - i].abs_diff(dst[i]) <= 3, "{src:?} to {dst:?}");
        }
    }
}

#[test]
fn profile_converts_hidden_and_visible_ink_and_the_merged_preview_once() {
    for big in [false, true] {
        let plain = artwork(big);
        let (original, flags) = decode_psd_with_features(&plain).unwrap();
        assert!(!flags.profile_converted && !flags.profile_ignored);
        assert_eq!(&original.merged[4..], &[64, 128, 191, 128]);
        let bytes = embed(plain, &swapped());
        assert_eq!(psd_info(&bytes).unwrap().dpi, Some(350.0));
        let (converted, flags) = decode_psd_with_features(&bytes).unwrap();
        assert!(flags.profile_converted && !flags.profile_ignored);
        assert_eq!(decode_psd(&bytes).unwrap(), converted);
        assert_eq!(converted.layers.len(), 2);
        for (mut source, dest) in original.layers.into_iter().zip(&converted.layers) {
            assert_swap(&source.pixels, &dest.pixels);
            source.pixels.clone_from(&dest.pixels);
            assert_eq!(
                &source, dest,
                "Only layer RGB may change, including in hidden art"
            );
        }
        assert_swap(&original.merged, &converted.merged);
        assert_eq!(preview(&bytes), converted.merged);
    }
}

#[test]
fn profile_conversion_follows_removal_of_the_white_matte() {
    // A primary swap alone commutes with matting. Use linear input
    // curves too, so converting the stored RGB over white would give
    // a visibly different result from converting straight colors.
    let mut profile = swapped();
    let start = profile.len().next_multiple_of(4);
    profile.resize(start, 0);
    // Parametric curve type 0 with exponent 1.0 in signed 16.16.
    profile.extend(b"para");
    profile.extend([0; 8]);
    profile.extend(65536_i32.to_be_bytes());
    profile[..4].copy_from_slice(&((start + 16) as u32).to_be_bytes());
    let count = u32::from_be_bytes(profile[128..132].try_into().unwrap()) as usize;
    for tag in profile[132..]
        .as_chunks_mut::<12>()
        .0
        .iter_mut()
        .take(count)
    {
        if matches!(&tag[..4], b"rTRC" | b"gTRC" | b"bTRC") {
            tag[4..8].copy_from_slice(&(start as u32).to_be_bytes());
            tag[8..12].copy_from_slice(&16_u32.to_be_bytes());
        }
    }
    let bytes = embed(artwork(false), &profile);
    let (converted, flags) = decode_psd_with_features(&bytes).unwrap();
    assert!(flags.profile_converted);
    // Linear [191, 128, 64] becomes [224, 188, 137] in sRGB.
    let pixel = &converted.merged[4..];
    for (value, expected) in pixel[..3].iter().zip([224, 188, 137]) {
        assert!(value.abs_diff(expected) <= 3, "{pixel:?}");
    }
    assert_eq!(pixel[3], 128);
    assert_eq!(preview(&bytes), converted.merged);
}

#[test]
fn invalid_unsupported_and_oversized_profiles_keep_untagged_colors() {
    let mut printer = swapped();
    printer[12..16].copy_from_slice(b"prtr");
    let mut oversized = swapped();
    let size = (1_u32 << 20) + 4;
    oversized.resize(size as usize, 0);
    oversized[..4].copy_from_slice(&size.to_be_bytes());
    for profile in [b"invalid".as_slice(), &printer, &oversized] {
        let plain = artwork(false);
        let original = decode_psd(&plain).unwrap();
        let file = embed(plain, profile);
        let (decoded, flags) = decode_psd_with_features(&file).unwrap();
        assert!(!flags.profile_converted && flags.profile_ignored);
        assert_eq!(decoded, original);
        assert_eq!(preview(&file), original.merged);
    }
}
