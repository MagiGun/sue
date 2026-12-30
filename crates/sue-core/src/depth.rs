//! Samples of 8 or 16 bits, so one tool works on both.
//!
//! Float samples of 0 to 1 are one more, for work that goes through many
//! steps and is rounded once, at its end.
//!
//! A tool's arithmetic counts in levels, 0 to 255, whatever the picture
//! holds: a [`Depth`] of 8 bits is a whole level, one of 16 bits lies
//! between them. On 8 bits every formula therefore gives exactly the
//! bytes it always gave, and on 16 it keeps what the rounding would drop.

use std::borrow::Cow;

use crate::component::{PixelFormat, RasterTile2D};
use crate::error::CoreError;

/// One channel of one pixel, of 8 or 16 bits or float.
pub trait Depth: Copy + Default + PartialEq + PartialOrd + Send + Sync + 'static {
    /// The largest value: opaque, or full light.
    const FULL: Self;
    /// The smallest.
    const ZERO: Self;

    /// The sample in levels, 0 to 255.
    fn level(self) -> f32;
    /// The sample as 0 to 1, looked up where that is quicker for a loop
    /// that takes pixels here and there.
    fn fraction(self) -> f32;
    /// The sample as a whole number, 0 to [`Self::FULL`].
    fn raw(self) -> u32;
    /// The sample of that whole number.
    fn of_raw(raw: u32) -> Self;
    /// The samples of `raster` at this depth, row by row; `None` for float
    /// pixels, and for bytes read as float.
    fn read(raster: &RasterTile2D) -> Option<Cow<'_, [Self]>>;
    /// A raster of `samples`, which keeps 16 bits when they have them.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if `format` is not of 8-bit samples (of
    /// float ones for float) or the length is wrong.
    fn raster(
        width: u32,
        height: u32,
        format: PixelFormat,
        samples: Vec<Self>,
    ) -> Result<RasterTile2D, CoreError>;
    /// Runs `work`, which knows only 8 bits, on straight RGBA samples. On
    /// 16 bits a pixel it leaves alone keeps all it holds.
    fn on_bytes(pixels: &mut [Self], work: impl FnOnce(&mut [u8]));
    /// The sample nearest to `level`, which may lie outside 0 to 255.
    fn round(level: f32) -> Self;
    /// [`Self::round`] for a level that is not negative, without the
    /// library's rounding (a half goes up).
    fn near(level: f32) -> Self;
    /// `level` cut down to a whole level on 8 bits, as a cast does; the
    /// nearest sample on 16, where nothing need be cut.
    fn cut(level: f32) -> Self;
    /// The sample of a whole level.
    fn of_byte(byte: u8) -> Self;
    /// The sample rounded to a whole level.
    fn byte(self) -> u8;

    /// The sample as 0 to 1.
    #[inline]
    fn unit(self) -> f32 {
        self.level() / 255.0
    }

    /// The sample nearest to `value`, 0 to 1.
    #[inline]
    fn of_unit(value: f32) -> Self {
        Self::round(value.clamp(0.0, 1.0) * 255.0)
    }
}

impl Depth for u8 {
    const FULL: Self = u8::MAX;
    const ZERO: Self = 0;

    #[inline]
    fn level(self) -> f32 {
        f32::from(self)
    }

    #[inline]
    fn fraction(self) -> f32 {
        const TABLE: [f32; 256] = {
            let mut table = [0.0; 256];
            let mut value = 0;
            while value < 256 {
                table[value] = value as f32 / 255.0;
                value += 1;
            }
            table
        };
        TABLE[usize::from(self)]
    }

    #[inline]
    fn raw(self) -> u32 {
        u32::from(self)
    }

    #[inline]
    fn of_raw(raw: u32) -> Self {
        raw as Self
    }

    fn read(raster: &RasterTile2D) -> Option<Cow<'_, [Self]>> {
        raster.bytes().map(Cow::Borrowed)
    }

    fn raster(
        width: u32,
        height: u32,
        format: PixelFormat,
        samples: Vec<Self>,
    ) -> Result<RasterTile2D, CoreError> {
        if format == PixelFormat::RgbaF32 {
            return Err(CoreError::InvalidBuffer("float pixels are not bytes"));
        }
        RasterTile2D::from_bytes(width, height, format, samples)
    }

    fn on_bytes(pixels: &mut [Self], work: impl FnOnce(&mut [u8])) {
        work(pixels);
    }

    #[inline]
    fn round(level: f32) -> Self {
        // As `f32::round` does (halves away from 0), with a cast, which a
        // pixel loop does far faster. Exact: a level and the whole one
        // below it lie within a step of each other. The cast stops at 0
        // and at 255.
        let whole = level as Self;
        whole.saturating_add(Self::from(level - f32::from(whole) >= 0.5))
    }

    #[inline]
    fn near(level: f32) -> Self {
        (level + 0.5) as Self
    }

    #[inline]
    fn cut(level: f32) -> Self {
        level as Self
    }

    #[inline]
    fn of_byte(byte: u8) -> Self {
        byte
    }

    #[inline]
    fn byte(self) -> u8 {
        self
    }
}

/// 16-bit steps in a level.
const STEPS: f32 = 257.0;

impl Depth for u16 {
    const FULL: Self = u16::MAX;
    const ZERO: Self = 0;

    #[inline]
    fn level(self) -> f32 {
        f32::from(self) / STEPS
    }

    #[inline]
    fn fraction(self) -> f32 {
        self.unit()
    }

    #[inline]
    fn raw(self) -> u32 {
        u32::from(self)
    }

    #[inline]
    fn of_raw(raw: u32) -> Self {
        raw as Self
    }

    fn read(raster: &RasterTile2D) -> Option<Cow<'_, [Self]>> {
        raster.samples16().map(Cow::Owned)
    }

    fn raster(
        width: u32,
        height: u32,
        format: PixelFormat,
        samples: Vec<Self>,
    ) -> Result<RasterTile2D, CoreError> {
        RasterTile2D::from_samples16(width, height, format, &samples)
    }

    fn on_bytes(pixels: &mut [Self], work: impl FnOnce(&mut [u8])) {
        let mut bytes: Vec<u8> = pixels.iter().map(|sample| sample.byte()).collect();
        work(&mut bytes);
        for (pixel, new) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(bytes.as_chunks::<4>().0)
        {
            if pixel.map(Depth::byte) != *new {
                *pixel = new.map(Depth::of_byte);
            }
        }
    }

    #[inline]
    fn round(level: f32) -> Self {
        // A cast of a float stops at 0 and at the largest value.
        (level * STEPS + 0.5) as Self
    }

    #[inline]
    fn near(level: f32) -> Self {
        Self::round(level)
    }

    #[inline]
    fn cut(level: f32) -> Self {
        Self::round(level)
    }

    #[inline]
    fn of_byte(byte: u8) -> Self {
        Self::from(byte) * 257
    }

    #[inline]
    fn byte(self) -> u8 {
        crate::split16(self).0
    }
}

impl Depth for f32 {
    const FULL: Self = 1.0;
    const ZERO: Self = 0.0;

    #[inline]
    fn level(self) -> f32 {
        self * 255.0
    }

    #[inline]
    fn fraction(self) -> f32 {
        self
    }

    #[inline]
    fn raw(self) -> u32 {
        u32::from(u16::round(self.level()))
    }

    #[inline]
    fn of_raw(raw: u32) -> Self {
        raw as Self / 65535.0
    }

    fn read(raster: &RasterTile2D) -> Option<Cow<'_, [Self]>> {
        raster.f32_samples().map(Cow::Borrowed)
    }

    fn raster(
        width: u32,
        height: u32,
        format: PixelFormat,
        samples: Vec<Self>,
    ) -> Result<RasterTile2D, CoreError> {
        if format != PixelFormat::RgbaF32 {
            return Err(CoreError::InvalidBuffer("bytes are not float pixels"));
        }
        RasterTile2D::from_f32(width, height, samples)
    }

    fn on_bytes(pixels: &mut [Self], work: impl FnOnce(&mut [u8])) {
        let mut bytes: Vec<u8> = pixels.iter().map(|sample| sample.byte()).collect();
        work(&mut bytes);
        for (pixel, new) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(bytes.as_chunks::<4>().0)
        {
            if pixel.map(Depth::byte) != *new {
                *pixel = new.map(Depth::of_byte);
            }
        }
    }

    #[inline]
    fn round(level: f32) -> Self {
        (level / 255.0).clamp(0.0, 1.0)
    }

    #[inline]
    fn near(level: f32) -> Self {
        Self::round(level)
    }

    #[inline]
    fn cut(level: f32) -> Self {
        Self::round(level)
    }

    #[inline]
    fn of_byte(byte: u8) -> Self {
        Self::from(byte) / 255.0
    }

    #[inline]
    fn byte(self) -> u8 {
        u8::round(self.level())
    }

    #[inline]
    fn unit(self) -> f32 {
        self
    }

    #[inline]
    fn of_unit(value: f32) -> Self {
        value.clamp(0.0, 1.0)
    }
}
