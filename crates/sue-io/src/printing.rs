//! Finished pages for a printer: in color, in gray or in black ink
//! alone, as PNG and TIFF pictures that say how many dots an inch they
//! have. A file without that opens at the wrong size in a printer's
//! program.

use std::io::Cursor;

use sue_core::{PixelFormat, RasterTile2D};
use tiff::encoder::colortype::{ColorType as Written, Gray8, RGB8};
use tiff::encoder::{Compression, Predictor, Rational, TiffEncoder, TiffValue};
use tiff::tags::ResolutionUnit;

use crate::pictures::crc32;
use crate::press::on_white;

/// What a page is printed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ink {
    /// Every color.
    #[default]
    Color,
    /// Grays of one ink.
    Gray,
    /// One ink, there or not: nothing between black and white.
    Black,
}

/// The gray of each pixel of `rgb`, three samples a pixel; with
/// [`Ink::Black`] only 0 and 255.
pub(crate) fn grays(rgb: &[u8], ink: Ink) -> Vec<u8> {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .map(|[r, g, b]| {
            let [r, g, b] = [r, g, b].map(|value| u32::from(*value));
            // The weights of sRGB in 1/65536; white stays white.
            let gray = ((r * 13_933 + g * 46_871 + b * 4_732 + 32_768) >> 16).min(255) as u8;
            match ink {
                Ink::Black if gray < 128 => 0,
                Ink::Black => 255,
                _ => gray,
            }
        })
        .collect()
}

/// `grays` of 0 and 255 packed to one bit a pixel, each row of `width`
/// starting a new byte; white is 1.
pub(crate) fn packed(grays: &[u8], width: usize) -> Vec<u8> {
    grays
        .chunks(width.max(1))
        .flat_map(|row| {
            row.chunks(8).map(|bits| {
                bits.iter().enumerate().fold(0_u8, |byte, (at, gray)| {
                    byte | (u8::from(*gray >= 128) << (7 - at))
                })
            })
        })
        .collect()
}

/// The pixels of `tile` over white paper, three samples a pixel.
fn opaque(tile: &RasterTile2D) -> Result<Vec<u8>, String> {
    let rgba = tile
        .bytes()
        .filter(|_| tile.format() == PixelFormat::Rgba8)
        .ok_or("the picture has no pixels")?;
    let mut rgb = vec![0; rgba.len() / 4 * 3];
    on_white(rgba, &mut rgb);
    Ok(rgb)
}

/// Writes `tile` over white paper as a PNG of `dpi` pixels an inch: three
/// colors, one gray, or one bit a pixel, as `ink` says.
///
/// # Errors
/// Pixels that are not RGBA.
pub fn encode_print_png(tile: &RasterTile2D, ink: Ink, dpi: f64) -> Result<Vec<u8>, String> {
    let (width, height) = (tile.width(), tile.height());
    let rgb = opaque(tile)?;
    // The kind of color and the bits of a sample, then the rows.
    let (color, depth, step, samples) = match ink {
        Ink::Color => (2_u8, 8_u8, 3, rgb),
        Ink::Gray => (0, 8, 1, grays(&rgb, ink)),
        Ink::Black => (0, 1, 1, packed(&grays(&rgb, ink), width as usize)),
    };
    let stride = match ink {
        Ink::Black => (width as usize).div_ceil(8),
        _ => width as usize * step,
    };
    // Every row against the one above it, which suits flat areas and
    // tones; a row of bits as it is.
    let mut rows = Vec::with_capacity(samples.len() + height as usize);
    let mut above: Option<&[u8]> = None;
    for row in samples.chunks(stride.max(1)) {
        match above.filter(|_| ink != Ink::Black) {
            Some(above) => {
                rows.push(2);
                rows.extend(row.iter().zip(above).map(|(a, b)| a.wrapping_sub(*b)));
            }
            None => {
                rows.push(0);
                rows.extend_from_slice(row);
            }
        }
        above = Some(row);
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc32(kind, data).to_be_bytes());
    };
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[depth, color, 0, 0, 0]);
    chunk(b"IHDR", &header);
    if ink == Ink::Color {
        chunk(b"sRGB", &[0]);
    }
    let meter = (dpi.clamp(1.0, 65_535.0) / 0.0254).round() as u32;
    let mut density = Vec::with_capacity(9);
    density.extend_from_slice(&meter.to_be_bytes());
    density.extend_from_slice(&meter.to_be_bytes());
    density.push(1);
    chunk(b"pHYs", &density);
    chunk(
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6),
    );
    chunk(b"IEND", &[]);
    Ok(out)
}

/// Writes `tile` over white paper as a TIFF of `dpi` pixels an inch: in
/// color or in gray, as `ink` says.
///
/// # Errors
/// Pixels that are not RGBA, or the encoder's message.
pub fn encode_print_tiff(tile: &RasterTile2D, ink: Ink, dpi: f64) -> Result<Vec<u8>, String> {
    let rgb = opaque(tile)?;
    if ink == Ink::Color {
        write_tiff::<RGB8>(tile, &rgb, dpi)
    } else {
        write_tiff::<Gray8>(tile, &grays(&rgb, ink), dpi)
    }
}

fn write_tiff<C: Written<Inner = u8>>(
    tile: &RasterTile2D,
    samples: &[u8],
    dpi: f64,
) -> Result<Vec<u8>, String>
where
    [C::Inner]: TiffValue,
{
    let why = |error: tiff::TiffError| error.to_string();
    let mut out = Cursor::new(Vec::new());
    let mut file = TiffEncoder::new(&mut out)
        .map_err(why)?
        .with_compression(Compression::Lzw)
        .with_predictor(Predictor::Horizontal);
    let mut image = file
        .new_image::<C>(tile.width(), tile.height())
        .map_err(why)?;
    let dots = Rational {
        n: (dpi.clamp(1.0, 65_535.0) * 1000.0).round() as u32,
        d: 1000,
    };
    image.resolution(ResolutionUnit::Inch, dots);
    image.write_data(samples).map_err(why)?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eleven pixels wide, so a row of bits does not end with a byte.
    fn picture() -> RasterTile2D {
        let pixels = (0..11 * 5_u32)
            .flat_map(|at| match at % 4 {
                0 => [255, 0, 0, 255],
                1 => [0, 0, 0, 255],
                2 => [200, 200, 200, 255],
                // Half black over white paper.
                _ => [0, 0, 0, 128],
            })
            .collect();
        RasterTile2D::from_bytes(11, 5, PixelFormat::Rgba8, pixels).unwrap()
    }

    fn read(bytes: &[u8], extension: &str) -> Vec<[u8; 3]> {
        let name = format!("page.{extension}");
        let tile = crate::picture_ops::read_picture(std::path::Path::new(&name), bytes).unwrap();
        assert_eq!((tile.width(), tile.height()), (11, 5));
        let samples = tile.bytes().unwrap();
        match tile.format() {
            PixelFormat::Gray8 => samples.iter().map(|gray| [*gray; 3]).collect(),
            _ => {
                let (pixels, _) = samples.as_chunks::<4>();
                pixels.iter().map(|[r, g, b, _]| [*r, *g, *b]).collect()
            }
        }
    }

    #[test]
    fn pages_come_back_in_the_ink_they_were_written_in() {
        let first = |ink| match ink {
            Ink::Color => [[255, 0, 0], [0; 3], [200; 3], [127; 3]],
            Ink::Gray => [[54; 3], [0; 3], [200; 3], [127; 3]],
            Ink::Black => [[0; 3], [0; 3], [255; 3], [0; 3]],
        };
        for ink in [Ink::Color, Ink::Gray, Ink::Black] {
            for (extension, bytes) in [
                ("png", encode_print_png(&picture(), ink, 600.0).unwrap()),
                ("tiff", encode_print_tiff(&picture(), ink, 600.0).unwrap()),
            ] {
                let pixels = read(&bytes, extension);
                for (at, pixel) in pixels.iter().enumerate() {
                    let wanted = first(ink)[at % 4];
                    let near = pixel.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 1);
                    assert!(near, "{ink:?} {extension} {at}: {pixel:?} for {wanted:?}");
                }
            }
        }
    }

    #[test]
    fn white_paper_stays_white_and_bits_fill_from_the_left() {
        assert_eq!(grays(&[255; 3], Ink::Gray), [255]);
        assert_eq!(grays(&[0; 3], Ink::Gray), [0]);
        assert_eq!(
            packed(&[0, 255, 0, 0, 0, 0, 0, 255, 255], 9),
            [0b0100_0001, 0b1000_0000]
        );
    }
}
