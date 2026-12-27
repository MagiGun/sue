//! Input color management for common RGB matrix/TRC profiles. The
//! source profile never becomes a proof or an output profile.

use moxcms::{ColorProfile, DataColorSpace, Layout, ParsingOptions, TransformOptions};

/// Enough for an RGB matrix and three 65,536-entry tone curves.
pub(crate) const LIMIT: usize = 1024 * 1024;

/// Bound table count, range and aliasing before handing the profile to
/// the color library. A printer or LUT profile cannot safely be treated
/// as just its matrix fallback. Unsupported inputs are reported to Paint.
fn input_profile(bytes: &[u8]) -> Option<ColorProfile> {
    if !(132..=LIMIT).contains(&bytes.len())
        || !matches!(bytes[8], 2 | 4)
        || &bytes[36..40] != b"acsp"
        || !matches!(&bytes[12..16], b"mntr" | b"scnr" | b"spac")
        || &bytes[16..24] != b"RGB XYZ "
    {
        return None;
    }
    let word = |at: usize| {
        u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
    };
    let count = word(128);
    if word(0) != bytes.len() || count > 256 || 132 + 12 * count > bytes.len() {
        return None;
    }
    let end = 132 + count * 12;
    let required = [b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC", b"bTRC"];
    let mut found = [false; 6];
    let mut budget = LIMIT * 4;
    for at in (132..end).step_by(12) {
        let tag = &bytes[at..at + 4];
        let offset = word(at + 4);
        let size = word(at + 8);
        if offset < end || size < 8 || size > bytes.len().checked_sub(offset)? {
            return None;
        }
        budget = budget.checked_sub(size)?;
        if matches!(&tag[..3], b"A2B" | b"B2A" | b"D2B" | b"B2D") {
            return None;
        }
        if let Some(index) = required.iter().position(|key| tag == *key) {
            if found[index] {
                return None;
            }
            found[index] = true;
        }
    }
    if !found.into_iter().all(|value| value) {
        return None;
    }
    let profile = ColorProfile::new_from_slice_with_options(
        bytes,
        ParsingOptions {
            max_profile_size: LIMIT + 1,
            ..ParsingOptions::default()
        },
    )
    .ok()?;
    (profile.color_space == DataColorSpace::Rgb && profile.pcs == DataColorSpace::Xyz)
        .then_some(profile)
}

/// Work in fixed strips. Alpha never enters the color transform. Failure
/// to prepare the transform leaves the original bytes intact. An error
/// during execution aborts the decode to prevent a partly converted image.
pub(super) fn to_srgb(bytes: &[u8], rgba: &mut [u8]) -> Result<bool, String> {
    profiles_to_srgb(bytes, std::iter::once(rgba))
}

/// Prepare the color transform once for all the layers in one image.
pub(crate) fn profiles_to_srgb<'a>(
    bytes: &[u8],
    planes: impl IntoIterator<Item = &'a mut [u8]>,
) -> Result<bool, String> {
    let Some(profile) = input_profile(bytes) else {
        return Ok(false);
    };
    let Ok(transform) = profile.create_transform_8bit(
        Layout::Rgb,
        &ColorProfile::new_srgb(),
        Layout::Rgb,
        TransformOptions::default(),
    ) else {
        return Ok(false);
    };
    const STRIP: usize = 1024;
    let mut input = [0u8; STRIP * 3];
    let mut output = [0u8; STRIP * 3];
    for strip in planes
        .into_iter()
        .flat_map(|rgba| rgba.chunks_mut(STRIP * 4))
    {
        let len = strip.len() / 4 * 3;
        for (rgb, pixel) in input
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(strip.as_chunks::<4>().0)
        {
            rgb.copy_from_slice(&pixel[..3]);
        }
        transform
            .transform(&input[..len], &mut output[..len])
            .map_err(|_| "photo color conversion failed")?;
        for (rgb, pixel) in output
            .as_chunks::<3>()
            .0
            .iter()
            .zip(strip.as_chunks_mut::<4>().0)
        {
            pixel[..3].copy_from_slice(rgb);
        }
    }
    Ok(true)
}
