//! Flat image input shared by Open, Import, Place and Pattern from Image.

use std::path::Path;

use sue_core::{ComponentKind, PixelFormat, Properties, RasterTile2D};

pub(super) struct Photo {
    pub format: PixelFormat,
    pub rgba: RasterTile2D,
    pub metadata: sue_io::PhotoInfo,
}

pub(super) fn read(path: &Path, file: &str, bytes: &[u8], exposure: f32) -> Result<Photo, String> {
    // The registry also understands entire projects. Picking the first
    // raster in one can silently turn a layered work into a blank canvas.
    if sue_core::SueFile::sniff(bytes) || super::has_extension(path, &["sue"]) {
        return Err(tr!("project-is-not-layer"));
    }
    if sue_io::openexr::is_exr(bytes) {
        let rgba = super::openexr::flat(file, bytes, exposure)?;
        return Ok(Photo {
            format: rgba.format(),
            rgba,
            metadata: sue_io::PhotoInfo::default(),
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picker_format_comes_through_the_same_photo_reader() {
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
        for ext in [
            "png", "jpg", "jpeg", "jxl", "webp", "bmp", "tif", "tiff", "exr",
        ] {
            let file = format!("pattern.{ext}");
            let path = Path::new(&file);
            let encoded = sue_io::encode_as(&source, ext, 95, 1).unwrap();
            let original = sue_io::picture_ops::read_picture(path, &encoded).unwrap();
            let photo = read(path, &file, &encoded, 0.0).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(!photo.metadata.icc_ignored);
            assert_eq!((photo.rgba.width(), photo.rgba.height()), (4, 3));
            assert_eq!(photo.rgba.bytes(), original.bytes(), "{file}");
        }
        assert!(read(Path::new("bad.png"), "bad.png", b"not a picture", 0.0).is_err());
    }
}
