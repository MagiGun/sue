//! CMYK TIFF files of 8 and 16 bits a channel: written for a printer with
//! the profile their inks are made for, and read back through it.

use std::borrow::Cow;
use std::io::Cursor;

use sue_core::{Depth, PixelFormat, RasterTile2D};
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::encoder::colortype::{CMYK8, CMYK16, ColorType as Written};
use tiff::encoder::{Compression, Predictor, Rational, TiffEncoder, TiffValue};
use tiff::tags::{ResolutionUnit, Tag, Type};
use tiff::{ColorType, TiffError};

use super::{DecodedRaster, Managed, photo};
use crate::press::{MAX_PROFILE_BYTES, Opening, PressDepth, Separation, on_white};

/// The tag that says which inks the channels are.
const INK_SET: Tag = Tag::Unknown(332);

fn why(error: TiffError) -> String {
    error.to_string()
}

/// A profile as its tag holds it: bytes of no other meaning.
struct Icc<'a>(&'a [u8]);

impl TiffValue for Icc<'_> {
    const BYTE_LEN: u8 = 1;
    const FIELD_TYPE: Type = Type::UNDEFINED;

    fn count(&self) -> usize {
        self.0.len()
    }

    fn data(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self.0)
    }
}

/// How a picture is written for a press.
#[derive(Clone, Debug)]
pub struct ForPress {
    /// Its inks.
    pub inks: Separation,
    /// Pixels per inch.
    pub dpi: f64,
}

/// Writes `tile` over white paper as a CMYK TIFF with the profile of the
/// press: of 16 bits a channel when the picture has them.
///
/// # Errors
/// Pixels that are not RGBA, or the encoder's message.
pub fn encode_press_tiff(tile: &RasterTile2D, press: &ForPress) -> Result<Vec<u8>, String> {
    if tile.is_deep() {
        write::<CMYK16>(tile, press)
    } else {
        write::<CMYK8>(tile, press)
    }
}

fn write<C: Written>(
    tile: &RasterTile2D,
    ForPress { inks: press, dpi }: &ForPress,
) -> Result<Vec<u8>, String>
where
    C::Inner: PressDepth,
    [C::Inner]: TiffValue,
{
    let rgba = C::Inner::read(tile)
        .filter(|_| tile.format() == PixelFormat::Rgba8)
        .ok_or("the picture has no pixels")?;
    let mut rgb = vec![C::Inner::ZERO; rgba.len() / 4 * 3];
    on_white(&rgba, &mut rgb);
    let mut inks = vec![C::Inner::ZERO; rgba.len()];
    drop(rgba);
    press
        .separate_into(&rgb, &mut inks)
        .map_err(|_| "the picture does not convert to CMYK")?;
    drop(rgb);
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
    let tags = image.encoder();
    tags.write_tag(INK_SET, 1_u16).map_err(why)?;
    tags.write_tag(Tag::IccProfile, Icc(press.press().bytes()))
        .map_err(why)?;
    image.write_data(&inks).map_err(why)?;
    Ok(out.into_inner())
}

/// Reads `bytes` if they are a CMYK TIFF; `None` for any other file.
pub(super) fn decode(bytes: &[u8]) -> Option<Result<DecodedRaster, String>> {
    if !matches!(bytes.get(..2), Some(b"II" | b"MM")) {
        return None;
    }
    let mut limits = Limits::default();
    limits.decoding_buffer_size = 1 << 30;
    limits.ifd_value_size = MAX_PROFILE_BYTES;
    let mut file = Decoder::new(Cursor::new(bytes)).ok()?.with_limits(limits);
    matches!(
        file.colortype(),
        Ok(ColorType::CMYK(8 | 16) | ColorType::CMYKA(8 | 16))
    )
    .then(|| read(bytes, &mut file))
}

fn read(bytes: &[u8], file: &mut Decoder<Cursor<&[u8]>>) -> Result<DecodedRaster, String> {
    let (width, height) = file.dimensions().map_err(why)?;
    let profile = file.get_tag_u8_vec(Tag::IccProfile).ok();
    // Any other extra channel is a spot color or a saved selection.
    let alpha = file
        .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)
        .map_err(why)?
        .and_then(|extra| match extra.first() {
            Some(1) => Some(Alpha::Multiplied),
            Some(2) => Some(Alpha::Straight),
            _ => None,
        });
    let mut samples = DecodingResult::U8(Vec::new());
    let layout = file.read_image_to_buffer(&mut samples).map_err(why)?;
    let picture = Picture {
        size: [width as usize, height as usize],
        apart: layout.planes > 1,
        alpha,
        opening: Opening::new(profile.as_deref()),
        metadata: photo::tiff(bytes),
    };
    match samples {
        DecodingResult::U8(samples) => picture.finish(&samples, 8),
        DecodingResult::U16(samples) => picture.finish(&samples, 16),
        _ => Err("the decoder gave samples of an unknown kind".to_owned()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Alpha {
    Straight,
    Multiplied,
}

struct Picture {
    size: [usize; 2],
    /// Each channel lies by itself.
    apart: bool,
    alpha: Option<Alpha>,
    opening: Opening,
    metadata: photo::Metadata,
}

impl Picture {
    fn finish<S: PressDepth + Managed>(
        mut self,
        samples: &[S],
        bits: u32,
    ) -> Result<DecodedRaster, String> {
        let [width, height] = self.size;
        let count = width * height;
        let channels = samples.len() / count.max(1);
        if channels < 4 + usize::from(self.alpha.is_some()) {
            return Err("the CMYK picture is cut short".to_owned());
        }
        let (apart, alpha) = (self.apart, self.alpha);
        let at = |index: usize, channel: usize| {
            samples[if apart {
                channel * count + index
            } else {
                index * channels + channel
            }]
        };
        let pixel = |index: usize| {
            let share = alpha.map_or(S::FULL, |_| at(index, 4));
            let inks = std::array::from_fn(|ink| {
                let ink = at(index, ink);
                if alpha == Some(Alpha::Multiplied) && share != S::ZERO {
                    S::of_unit(ink.unit() / share.unit())
                } else {
                    ink
                }
            });
            (inks, share)
        };
        self.opening.look(self.size, pixel);
        self.opening.settle();
        let rgba = self.opening.rgba(count, pixel)?;
        let inks = self.opening.finish();
        self.metadata.converted(inks.is_some());
        let model = if alpha.is_some() {
            "CMYK + alpha"
        } else {
            "CMYK"
        };
        let mut read = self.metadata.finish(width, height, rgba, model, bits)?;
        read.photo.inks = inks;
        Ok(read)
    }
}
