//! Flat image input shared by Open, Import, Place and Pattern from Image.

use std::path::Path;

use sue_core::{ComponentKind, PixelFormat, Properties, RasterTile2D};

pub(super) struct Photo {
    pub format: PixelFormat,
    pub rgba: RasterTile2D,
    pub metadata: sue_io::PhotoInfo,
}

pub(super) fn read(path: &Path, file: &str, bytes: &[u8]) -> Result<Photo, String> {
    // The registry also understands entire projects. Picking the first
    // raster in one can silently turn a layered work into a blank canvas.
    if sue_core::SueFile::sniff(bytes) || super::has_extension(path, &["sue"]) {
        return Err(tr!("project-is-not-layer"));
    }
    let formats = sue_io::formats(sue_model::registry());
    let mut imported = formats.import(bytes, file, &Properties::new());
    if let Ok(bundle) = &mut imported {
        for entity in &mut bundle.entities {
            if let Some(raster) = entity
                .component(ComponentKind::RasterTile2D)
                .and_then(|c| c.as_raster())
            {
                // A normal RGBA8 raster shares its pixel storage. Float and
                // gray rasters require an editable copy. Keep the original
                // format so Save can still protect high-depth sources.
                let format = raster.format();
                let rgba = if format == PixelFormat::Rgba8 {
                    raster.clone()
                } else {
                    super::super::to_rgba(raster)
                };
                return Ok(Photo {
                    format,
                    rgba,
                    metadata: sue_io::PhotoInfo::take_from_import(entity),
                });
            }
        }
    }
    // Some files (WebP, TIFF, GIF) come through the registry as opaque
    // originals. Drop that copy before decoding. TGA needs the extension.
    let error = imported.err();
    let hint = path
        .extension()
        .and_then(|extension| extension.to_str())
        .and_then(sue_io::PictureFormat::from_extension);
    let decoded = sue_io::DecodedRaster::decode_picture(bytes, hint).map_err(|_| match error {
        Some(error) => tr!("cannot-open", file = file, error = crate::why(&error)),
        None => tr!("has-no-pixels-sue-paint-can", file = file),
    })?;
    Ok(Photo {
        format: decoded.tile.format(),
        rgba: decoded.tile,
        metadata: decoded.photo,
    })
}

pub(super) fn pattern(
    path: &Path,
    bytes: &[u8],
    size: [u32; 2],
) -> Result<(RasterTile2D, bool), String> {
    let photo = read(path, &super::file_name(path), bytes)?;
    let tile = crate::materials::tiled(&photo.rgba, size)
        .ok_or_else(|| tr!("the-picture-has-no-pixels"))?;
    Ok((tile, photo.metadata.icc_ignored))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_tiles_every_picker_format_through_the_same_photo_reader() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let source = RasterTile2D::from_bytes(
            4,
            3,
            PixelFormat::Rgba8,
            [
                255, 63, 17, 0, 22, 89, 190, 78, 0, 0, 255, 128, 121, 1, 45, 255,
            ]
            .repeat(3),
        )
        .unwrap();
        for ext in ["png", "jpg", "jpeg", "jxl", "webp", "bmp", "tif", "tiff"] {
            let file = format!("pattern.{ext}");
            let path = Path::new(&file);
            let encoded = sue_io::encode_as(&source, ext, 95, 1).unwrap();
            let original = sue_io::picture_ops::read_picture(path, &encoded).unwrap();
            let (tile, ignored) =
                pattern(path, &encoded, [9, 7]).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(!ignored);
            assert_eq!((tile.width(), tile.height()), (9, 7));
            for (index, pixel) in tile.bytes().unwrap().as_chunks::<4>().0.iter().enumerate() {
                let offset = ((index / 9 % 3) * 4 + (index % 9 % 4)) * 4;
                assert_eq!(
                    pixel,
                    &original.bytes().unwrap()[offset..offset + 4],
                    "{file}"
                );
            }
        }
        assert!(pattern(Path::new("bad.png"), b"not a pattern", [10, 10]).is_err());
    }
}
