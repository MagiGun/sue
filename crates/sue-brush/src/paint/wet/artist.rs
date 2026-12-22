//! A small, reversible artist's color wheel. Wet paint still uses three
//! premultiplied coordinates and alpha. Only the boundary between the
//! canvas and a wet stroke needs a change of coordinates.

use sue_model::BrushPreset;

use super::unit;
use crate::paint::field;

const ARTIST: &[u8] = b"ryb";

/// How the colors of a wet brush, its pickup and the underlying paint mix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MixingSpace {
    /// The original RGB mixing behavior, also used for unmarked strokes.
    #[default]
    Classic,
    /// Approximate an artist's red, yellow and blue palette. This is a
    /// color wheel approximation with no spectral or pigment measurements.
    Pigment,
}

impl MixingSpace {
    #[must_use]
    pub fn of_preset(preset: &BrushPreset) -> Self {
        if preset.extra(field::MIXING_SPACE) == Some(ARTIST) {
            Self::Pigment
        } else {
            Self::Classic
        }
    }

    /// Leave older presets byte-for-byte alone and preserve an unknown
    /// future choice until the artist explicitly selects a different mode.
    pub fn write(self, preset: &mut BrushPreset) {
        if self == Self::Classic {
            preset
                .extra
                .retain(|(key, value)| key != field::MIXING_SPACE || value.as_slice() != ARTIST);
        } else if let Some((_, value)) = preset
            .extra
            .iter_mut()
            .find(|(key, _)| key == field::MIXING_SPACE)
        {
            *value = ARTIST.to_vec();
        } else {
            preset
                .extra
                .push((field::MIXING_SPACE.to_owned(), ARTIST.to_vec()));
        }
    }

    #[inline]
    pub(super) fn to_paint(self, rgb: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Classic => rgb,
            Self::Pigment => encode(rgb),
        }
    }

    /// Convert straight coordinates before applying selection and paper.
    #[inline]
    pub(super) fn to_display(self, pixel: [f32; 4]) -> [f32; 4] {
        if self == Self::Classic {
            return pixel;
        }
        let [r, y, b, alpha] = pixel;
        let alpha = unit(alpha);
        if alpha == 0.0 {
            return [0.0; 4];
        }
        let [red, green, blue] = decode([r, y, b]);
        [red, green, blue, alpha]
    }
}

// Coordinates of saturated secondary colors in the red/yellow/blue wheel.
// Choosing the strength of each pair lets blue and yellow yield a deeper
// green than pure screen green. Cyan has its own node between green and
// blue so a saturated cyan can still be picked up and returned unchanged.
const GREEN: f32 = 0.72;
const VIOLET: f32 = 0.76;
const CYAN_Y: f32 = 0.32;
const CYAN_B: f32 = 0.90;

/// Keep the shared neutral component unchanged. The remaining color has
/// at most two nonzero channels, so each sector is a linear combination
/// of adjacent colors. There is no division by saturation near gray.
fn encode(rgb: [f32; 3]) -> [f32; 3] {
    let rgb = rgb.map(unit);
    let white = rgb[0].min(rgb[1]).min(rgb[2]);
    let [r, g, b] = rgb.map(|c| c - white);
    let paint = if b == 0.0 && r >= g {
        // Red to yellow via equal parts red and yellow at orange.
        [r - g, g, 0.0]
    } else if b == 0.0 {
        let green = GREEN * (g - r);
        [0.0, r + green, green]
    } else if g == 0.0 {
        let violet = r.min(b);
        [
            r - violet + VIOLET * violet,
            0.0,
            b - violet + VIOLET * violet,
        ]
    } else {
        let cyan = g.min(b);
        let green = GREEN * (g - cyan);
        [
            0.0,
            green + CYAN_Y * cyan,
            green + CYAN_B * cyan + (b - cyan),
        ]
    };
    paint.map(|c| unit(white + c))
}

/// Invert the corresponding sector after mixing. A mixture can fall a
/// little outside the display gamut, so only clamp at the color boundary.
fn decode(paint: [f32; 3]) -> [f32; 3] {
    let paint = paint.map(unit);
    let white = paint[0].min(paint[1]).min(paint[2]);
    let [r, y, b] = paint.map(|c| c - white);
    let rgb = if b == 0.0 {
        [r + y, y, 0.0]
    } else if y == 0.0 {
        let violet = r.min(b);
        [
            r - violet + violet / VIOLET,
            0.0,
            b - violet + violet / VIOLET,
        ]
    } else if y >= b {
        let yellow = y - b;
        [yellow, yellow + b / GREEN, 0.0]
    } else if b * CYAN_Y >= y * CYAN_B {
        let cyan = y / CYAN_Y;
        [0.0, cyan, b + (1.0 - CYAN_B) * cyan]
    } else {
        let cyan = (b - y) / (CYAN_B - CYAN_Y);
        [0.0, (y - CYAN_Y * cyan) / GREEN + cyan, cyan]
    };
    rgb.map(|c| unit(white + c))
}

#[cfg(test)]
mod tests;
