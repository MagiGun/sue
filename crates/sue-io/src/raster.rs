//! PNG and JPEG: decoding with `zune-png` / `zune-jpeg`, and PNG encoding.
//! Decoded images are `Rgba8` arena rasters, like JPEG XL ones.

mod cmyk;
mod photo;

pub use cmyk::{ForPress, encode_press_tiff};
pub use photo::PhotoInfo;
pub(crate) use photo::{Managed, ToSrgb};

use std::collections::HashMap;

use crate::pictures::put_chunk;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ColorType, ImageEncoder};
use sue_core::{Depth, PixelFormat, PixelStorage, RasterTile2D};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_core::result::DecodingResult;

/// Facts about a decoded raster. Dimensions reflect display orientation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RasterInfo {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Color model of the file, e.g. `RGB + alpha`.
    pub color_model: &'static str,
    /// Bits per sample in the file.
    pub bits_per_sample: u32,
}

/// A decoded image.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedRaster {
    /// `Rgba8` pixels, with their fine part from a file of 16 bits a
    /// channel.
    pub tile: RasterTile2D,
    /// What the file said.
    pub info: RasterInfo,
    /// Physical print resolution and provenance of the color conversion.
    pub photo: PhotoInfo,
}

/// The 16-bit samples of a tile that keeps them.
pub(crate) fn samples16(tile: &RasterTile2D) -> Option<Vec<u16>> {
    tile.is_deep().then(|| tile.samples16())?
}

fn color_model(colorspace: ColorSpace) -> &'static str {
    match colorspace {
        ColorSpace::Luma => "Gray",
        ColorSpace::LumaA => "Gray + alpha",
        ColorSpace::RGBA | ColorSpace::BGRA | ColorSpace::ARGB => "RGB + alpha",
        ColorSpace::CMYK => "CMYK",
        ColorSpace::YCCK => "YCCK",
        _ => "RGB",
    }
}

/// Widens 1- to 4-channel samples to RGBA.
fn to_rgba<S: Depth>(samples: Vec<S>, channels: usize) -> Result<Vec<S>, String> {
    if channels == 4 {
        return Ok(samples);
    }
    if !(1..=4).contains(&channels) {
        return Err(format!("unsupported channel count {channels}"));
    }
    Ok(samples
        .chunks_exact(channels)
        .flat_map(|chunk| match *chunk {
            [gray] => [gray, gray, gray, S::FULL],
            [gray, alpha] => [gray, gray, gray, alpha],
            [r, g, b] => [r, g, b, S::FULL],
            _ => [S::ZERO; 4],
        })
        .collect())
}

/// Decodes a PNG into `Rgba8`, a 16-bit one at its full depth.
///
/// # Errors
/// A message from the decoder.
pub fn decode_png(bytes: &[u8]) -> Result<DecodedRaster, String> {
    let mut decoder = zune_png::PngDecoder::new(ZCursor::new(bytes));
    decoder
        .decode_headers()
        .map_err(|error| error.to_string())?;
    let (width, height) = decoder
        .dimensions()
        .ok_or_else(|| "the PNG has no header".to_owned())?;
    let colorspace = decoder.colorspace().unwrap_or(ColorSpace::RGB);
    let channels = colorspace.num_components();
    let model = color_model(colorspace);
    let metadata = photo::png(bytes);
    match decoder.decode().map_err(|error| error.to_string())? {
        DecodingResult::U8(pixels) => {
            metadata.finish(width, height, to_rgba(pixels, channels)?, model, 8)
        }
        DecodingResult::U16(pixels) => {
            metadata.finish(width, height, to_rgba(pixels, channels)?, model, 16)
        }
        _ => Err("the decoder gave samples of an unknown kind".to_owned()),
    }
}

/// Decodes a baseline or progressive JPEG into `Rgba8`.
///
/// # Errors
/// A message from the decoder.
pub fn decode_jpeg(bytes: &[u8]) -> Result<DecodedRaster, String> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|error| error.to_string())?;
    let source = decoder.input_colorspace().unwrap_or(ColorSpace::RGB);
    let pixels = decoder.decode().map_err(|error| error.to_string())?;
    let info = decoder
        .info()
        .ok_or_else(|| "the JPEG has no header".to_owned())?;
    let (width, height) = (usize::from(info.width), usize::from(info.height));
    let channels = pixels.len() / (width * height).max(1);
    let rgba = to_rgba(pixels, channels)?;
    photo::jpeg(bytes).finish(width, height, rgba, color_model(source), 8)
}

impl DecodedRaster {
    /// Decode an additional picture format with its source metadata.
    /// TIFF and WebP share the color and orientation path used for photos.
    /// A CMYK TIFF is read through its profile.
    ///
    /// # Errors
    /// If the format is not supported, decoding or color conversion fails.
    pub fn decode_picture(
        bytes: &[u8],
        hint: Option<crate::PictureFormat>,
    ) -> Result<Self, String> {
        if let Some(read) = cmyk::decode(bytes) {
            return read;
        }
        let (format, picture) = crate::pictures::read_image(bytes, hint)?;
        let rgb = matches!(
            picture.color(),
            image::ColorType::Rgb8
                | image::ColorType::Rgba8
                | image::ColorType::Rgb16
                | image::ColorType::Rgba16
                | image::ColorType::Rgb32F
                | image::ColorType::Rgba32F
        );
        let bits = picture.color().bits_per_pixel() / u16::from(picture.color().channel_count());
        let color_model = match (rgb, picture.color().has_alpha()) {
            (true, false) => "RGB",
            (true, true) => "RGB + alpha",
            (false, false) => "Gray",
            (false, true) => "Gray + alpha",
        };
        let metadata = match format {
            image::ImageFormat::Tiff => photo::tiff(bytes),
            image::ImageFormat::WebP => photo::webp(bytes),
            _ => photo::Metadata::default(),
        };
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let bits = u32::from(bits);
        if bits > 8 {
            let pixels = picture.into_rgba16().into_raw();
            metadata.finish(width, height, pixels, color_model, bits)
        } else {
            let pixels = picture.into_rgba8().into_raw();
            metadata.finish(width, height, pixels, color_model, bits)
        }
    }
}

/// Encodes a raster as a compressed PNG (`Gray8` stays gray; everything
/// else becomes RGBA), of 16 bits a channel when the raster is deep and 8
/// otherwise.
///
/// # Errors
/// A message from the encoder.
pub fn encode_png(tile: &RasterTile2D) -> Result<Vec<u8>, String> {
    if let Some(samples) = samples16(tile) {
        let color = match tile.format() {
            PixelFormat::Gray8 => ColorType::L16,
            _ => ColorType::Rgba16,
        };
        // The encoder takes samples as this computer keeps them.
        let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_ne_bytes()).collect();
        return encode_png_pixels(tile.width(), tile.height(), color, &bytes);
    }
    let (colorspace, pixels): (ColorType, std::borrow::Cow<'_, [u8]>) = match tile.pixels() {
        PixelStorage::U8(bytes) if tile.format() == PixelFormat::Gray8 => {
            (ColorType::L8, bytes.into())
        }
        PixelStorage::U8(bytes) => (ColorType::Rgba8, bytes.into()),
        PixelStorage::F32(samples) => (
            ColorType::Rgba8,
            samples
                .iter()
                .map(|&sample| (sample.clamp(0.0, 1.0) * 255.0).round() as u8)
                .collect::<Vec<u8>>()
                .into(),
        ),
    };
    encode_png_pixels(tile.width(), tile.height(), colorspace, &pixels)
}

/// Encodes tightly packed 8-bit RGBA pixels as a compressed PNG.
///
/// # Errors
/// If the buffer is not `width * height * 4` bytes, or the encoder fails.
pub fn encode_png_rgba(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, String> {
    encode_png_pixels(width, height, ColorType::Rgba8, pixels)
}

/// The colors of straight RGBA `pixels`, each once, and the place of every
/// pixel's among them; `None` for more than 256. All clear pixels are one.
pub(crate) fn few_colors(pixels: &[u8]) -> Option<(Vec<[u8; 4]>, Vec<u8>)> {
    let mut known: HashMap<[u8; 4], u8> = HashMap::new();
    let mut colors: Vec<[u8; 4]> = Vec::new();
    let mut places = Vec::with_capacity(pixels.len() / 4);
    let mut last = None;
    for pixel in pixels.as_chunks::<4>().0 {
        let pixel = if pixel[3] == 0 { [0; 4] } else { *pixel };
        if let Some((color, place)) = last
            && color == pixel
        {
            places.push(place);
            continue;
        }
        let place = if let Some(place) = known.get(&pixel) {
            *place
        } else {
            let place = u8::try_from(colors.len()).ok()?;
            colors.push(pixel);
            known.insert(pixel, place);
            place
        };
        last = Some((pixel, place));
        places.push(place);
    }
    Some((colors, places))
}

/// Encodes straight RGBA as a PNG with a palette when it has at most 256
/// colors, and as [`encode_png_rgba`] does otherwise. Every color and
/// alpha comes back as it was; clear pixels come back black.
///
/// # Errors
/// If the buffer is not `width * height * 4` bytes, or the encoder fails.
pub fn encode_png_small(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, String> {
    let whole = (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4));
    let few = (whole == Some(pixels.len()) && width > 0 && height > 0)
        .then(|| few_colors(pixels))
        .flatten();
    let Some((mut colors, mut places)) = few else {
        return encode_png_rgba(width, height, pixels);
    };
    // Those that are not solid go first: only they need an alpha each.
    let mut order: Vec<usize> = (0..colors.len()).collect();
    order.sort_by_key(|at| colors[*at][3] == 255);
    let mut moved = vec![0; colors.len()];
    for (new, old) in order.iter().enumerate() {
        moved[*old] = new as u8;
    }
    colors = order.iter().map(|at| colors[*at]).collect();
    for place in &mut places {
        *place = moved[usize::from(*place)];
    }
    let bits = match colors.len() {
        0..=2 => 1,
        3..=4 => 2,
        5..=16 => 4,
        _ => 8_u8,
    };
    let each = 8 / usize::from(bits);
    let mut raw = Vec::with_capacity(places.len() / each + height as usize * 2);
    for row in places.chunks_exact(width as usize) {
        raw.push(0);
        raw.extend(row.chunks(each).map(|group| {
            let packed = group
                .iter()
                .fold(0_u32, |all, at| all << bits | u32::from(*at));
            (packed << (bits as usize * (each - group.len()))) as u8
        }));
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::from(width.to_be_bytes());
    head.extend(height.to_be_bytes());
    head.extend([bits, 3, 0, 0, 0]);
    put_chunk(&mut out, b"IHDR", &head);
    let rgb: Vec<u8> = colors
        .iter()
        .flat_map(|[r, g, b, _]| [*r, *g, *b])
        .collect();
    put_chunk(&mut out, b"PLTE", &rgb);
    let alphas: Vec<u8> = colors
        .iter()
        .map(|color| color[3])
        .take_while(|alpha| *alpha < 255)
        .collect();
    if !alphas.is_empty() {
        put_chunk(&mut out, b"tRNS", &alphas);
    }
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    put_chunk(&mut out, b"IDAT", &packed);
    put_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

/// Encodes an 8-bit raster as baseline JPEG at `quality` (1 to 100).
///
/// # Errors
/// Float rasters, sides over 65535 pixels, or encoder failures.
pub fn encode_jpeg(tile: &RasterTile2D, quality: u8) -> Result<Vec<u8>, String> {
    let bytes = tile.bytes().ok_or("only 8-bit pictures encode as JPEG")?;
    let side =
        |value: u32| u16::try_from(value).map_err(|_| "JPEG sides stop at 65535 pixels".to_owned());
    let color = match tile.format() {
        PixelFormat::Gray8 => jpeg_encoder::ColorType::Luma,
        _ => jpeg_encoder::ColorType::Rgba,
    };
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 100))
        .encode(bytes, side(tile.width())?, side(tile.height())?, color)
        .map_err(|error| format!("JPEG encoder: {error}"))?;
    Ok(out)
}

fn encode_png_pixels(
    width: u32,
    height: u32,
    color: ColorType,
    pixels: &[u8],
) -> Result<Vec<u8>, String> {
    // ImageEncoder requires exact lengths and may panic on a bad buffer.
    // Check before passing bytes from the window or an external caller.
    if width == 0
        || height == 0
        || (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(usize::from(color.bytes_per_pixel())))
            != Some(pixels.len())
    {
        return Err("PNG encoder: invalid dimensions or pixel buffer length".into());
    }
    let mut out = Vec::new();
    // Adjacent pixels in ink and flats often repeat. Sub turns those runs
    // into zeros without trying every filter on every row of an animation.
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub)
        .write_image(pixels, width, height, color.into())
        .map_err(|error| format!("PNG encoder: {error}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> RasterTile2D {
        let pixels: Vec<u8> = (0..16_u32 * 9)
            .flat_map(|index| {
                let (x, y) = (index % 16, index / 16);
                [
                    (x * 16) as u8,
                    (y * 28) as u8,
                    200,
                    if x == 0 { 128 } else { 255 },
                ]
            })
            .collect();
        RasterTile2D::from_bytes(16, 9, PixelFormat::Rgba8, pixels).unwrap()
    }

    #[test]
    fn png_round_trips_losslessly() {
        let tile = card();
        let png = encode_png(&tile).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = decode_png(&png).unwrap();
        assert_eq!(decoded.tile, tile);
        assert_eq!(decoded.info.width, 16);
        assert_eq!(decoded.info.color_model, "RGB + alpha");
        let gray = RasterTile2D::from_bytes(4, 2, PixelFormat::Gray8, vec![7; 8]).unwrap();
        let decoded = decode_png(&encode_png(&gray).unwrap()).unwrap();
        assert_eq!(decoded.info.color_model, "Gray");
        assert_eq!(decoded.tile.bytes().unwrap()[..4], [7, 7, 7, 255]);
    }

    #[test]
    fn repeated_flat_ink_compresses_and_invisible_rgb_survives() {
        let mut pixels = Vec::new();
        for y in 0..144 {
            for x in 0..256 {
                let dx = x - 120;
                let dy = y - 74;
                let color = if dx * dx + dy * dy < 43 * 43 {
                    [19, 45, 86, 255]
                } else if x < 112 {
                    [234, 108, 82, 121]
                } else {
                    [17, 114, 198, 0]
                };
                pixels.extend_from_slice(&color);
            }
        }
        let png = encode_png_rgba(256, 144, &pixels).unwrap();
        assert!(png.len() < pixels.len() / 4);
        let rgba = RasterTile2D::from_bytes(256, 144, PixelFormat::Rgba8, pixels).unwrap();
        assert_eq!(encode_png(&rgba).unwrap(), png);
        assert_eq!(decode_png(&png).unwrap().tile, rgba);
    }

    #[test]
    fn invalid_capture_sizes_are_errors_even_on_a_narrow_target() {
        for (w, h, buf) in [
            (0, 5, &[][..]),
            (5, 0, &[][..]),
            (u32::MAX, u32::MAX, &[0u8; 4][..]),
            (2, 2, &[2u8; 17][..]),
        ] {
            assert!(encode_png_rgba(w, h, buf).is_err());
        }
    }

    #[test]
    fn broken_files_are_errors() {
        assert!(decode_png(b"\x89PNG\r\n\x1a\nnope").is_err());
        assert!(decode_jpeg(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 2]).is_err());
        assert!(encode_png_rgba(2, 2, &[0; 3]).is_err());
    }
}
