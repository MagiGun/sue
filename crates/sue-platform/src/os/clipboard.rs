//! Windows image paste. A drawing program may offer several versions of
//! its selection, including an unreadable PNG alongside a valid bitmap.

use sue_core::RasterTile2D;

#[derive(Clone, Copy)]
enum Format {
    Png,
    MimePng,
    DibV5,
    Dib,
    Bitmap,
}

fn first_image(mut read: impl FnMut(Format) -> Option<Vec<u8>>) -> Option<RasterTile2D> {
    use Format::{Bitmap, Dib, DibV5, MimePng, Png};
    [Png, MimePng, DibV5, Dib, Bitmap]
        .into_iter()
        .find_map(|format| {
            let bytes = read(format)?;
            match format {
                Png | MimePng => sue_io::decode_png(&bytes).ok().map(|decoded| decoded.tile),
                DibV5 | Dib => sue_io::decode_dib(bytes).ok(),
                Bitmap => sue_io::decode_picture(&bytes, Some(sue_io::PictureFormat::Bmp)).ok(),
            }
        })
}

#[cfg(target_os = "windows")]
pub(super) fn windows_image() -> Option<RasterTile2D> {
    use clipboard_win::{Clipboard, formats, is_format_avail, raw, register_format};

    let _open = Clipboard::new_attempts(10).ok()?;
    first_image(|format| {
        let id = match format {
            Format::Png => register_format("PNG")?.get(),
            Format::MimePng => register_format("image/png")?.get(),
            Format::DibV5 => formats::CF_DIBV5,
            Format::Dib => formats::CF_DIB,
            Format::Bitmap => formats::CF_BITMAP,
        };
        if !is_format_avail(id) {
            return None;
        }
        let mut bytes = Vec::new();
        if id == formats::CF_BITMAP {
            // A GDI handle, not a block of bytes. The library converts
            // it to a complete BMP, including the file header.
            raw::get_bitmap(&mut bytes).ok()?;
        } else {
            bytes.try_reserve_exact(raw::size(id)?.get()).ok()?;
            raw::get_vec(id, &mut bytes).ok()?;
        }
        Some(bytes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::PixelFormat;

    #[test]
    fn clipboard_falls_back_after_malformed_png_and_dibv5() {
        let tile =
            RasterTile2D::from_bytes(1, 1, PixelFormat::Rgba8, vec![10, 20, 30, 255]).unwrap();
        let bmp = sue_io::encode_picture(&tile, sue_io::PictureFormat::Bmp).unwrap();
        for handle_only in [false, true] {
            let result = first_image(|format| match format {
                Format::Png | Format::DibV5 => Some(vec![0, 1, 2]),
                Format::Dib if !handle_only => Some(bmp[14..].to_vec()),
                Format::Bitmap if handle_only => Some(bmp.clone()),
                _ => None,
            })
            .unwrap();
            assert_eq!(result.bytes(), tile.bytes());
        }
        assert!(first_image(|_| None).is_none());
    }

    #[test]
    fn clipboard_respects_transparent_png_in_either_registered_format() {
        let png = sue_io::encode_png_rgba(1, 1, &[20, 30, 40, 0]).unwrap();
        for mime in [false, true] {
            let result = first_image(|format| match format {
                Format::Png if mime => None,
                Format::Png | Format::MimePng => Some(png.clone()),
                _ => panic!("a valid transparent PNG must win over a bitmap"),
            })
            .unwrap();
            assert_eq!(result.bytes().unwrap()[3], 0);
        }
    }
}
