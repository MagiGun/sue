//! CMYK documents. Their samples count light, not ink: 0 is full ink.

use sue_core::{Depth, join16, split16};

use super::{Psd, PsdLayer, Writer, deep, matte, profile::Profile};
use crate::press::{FileInks, Opening, PressDepth, Separation};

/// Samples a pixel while a document is read: its four inks, then alpha.
pub(super) const STEP: usize = 5;

fn sample(pixels: &[u8], fine: &[i8], at: usize) -> u32 {
    fine.get(at).map_or_else(
        || pixels[at].into(),
        |&fine| join16(pixels[at], fine).into(),
    )
}

/// The inks and alpha of each pixel of [`STEP`] samples, taken off white
/// paper when they lie over it.
fn pixel<S: Depth>(
    pixels: &[u8],
    fine: &[i8],
    over_white: bool,
) -> impl Fn(usize) -> ([S; 4], S) + Copy {
    let full = u64::from(S::FULL.raw());
    move |index| {
        let at = |slot| u64::from(sample(pixels, fine, index * STEP + slot));
        let alpha = at(4);
        let inks = std::array::from_fn(|slot| {
            let ink = full - at(slot);
            S::of_raw(if over_white && alpha > 0 {
                ((ink * full + alpha / 2) / alpha).min(full) as u32
            } else {
                ink as u32
            })
        });
        (inks, S::of_raw(alpha as u32))
    }
}

/// Whether some pixel has more ink than its alpha leaves over white: then
/// the picture was not laid over it.
fn straight(pixels: &[u8]) -> bool {
    pixels
        .as_chunks::<STEP>()
        .0
        .iter()
        .any(|&[c, m, y, k, a]| a != 0 && c.min(m).min(y).min(k) < 255 - a)
}

fn look(opening: &mut Opening, width: u32, pixels: &[u8], fine: &[i8], over_white: bool) {
    let width = width as usize;
    let size = [width, pixels.len() / STEP / width.max(1)];
    if fine.is_empty() {
        opening.look(size, pixel::<u8>(pixels, fine, over_white));
    } else {
        opening.look(size, pixel::<u16>(pixels, fine, over_white));
    }
}

fn develop(
    opening: &Opening,
    pixels: &mut Vec<u8>,
    fine: &mut Vec<i8>,
    over_white: bool,
) -> Result<(), String> {
    let count = pixels.len() / STEP;
    if fine.is_empty() {
        *pixels = opening.rgba(count, pixel::<u8>(pixels, fine, over_white))?;
    } else {
        let rgba = opening.rgba(count, pixel::<u16>(pixels, fine, over_white))?;
        (*pixels, *fine) = rgba.into_iter().map(split16).unzip();
    }
    Ok(())
}

/// Turns the layers and the merged picture, of [`STEP`] samples a pixel,
/// into RGBA through the document's profile. `None` if Sue cannot use it.
/// Its flat colors are those of its layers when it has any.
pub(super) fn open(
    profile: &Profile,
    width: u32,
    layers: &mut [PsdLayer],
    merged: (&mut Vec<u8>, &mut Vec<i8>),
    alpha: matte::Alpha,
) -> Result<Option<FileInks>, String> {
    let (merged, merged_fine) = merged;
    let over_white = alpha == matte::Alpha::White && !straight(merged);
    if alpha == matte::Alpha::Opaque {
        for pixel in merged.as_chunks_mut::<STEP>().0 {
            pixel[4] = 255;
        }
        for pixel in merged_fine.as_chunks_mut::<STEP>().0 {
            pixel[4] = 0;
        }
    }
    let mut opening = Opening::new(profile.bytes());
    for layer in &*layers {
        look(&mut opening, layer.width, &layer.pixels, &layer.fine, false);
    }
    if layers.is_empty() {
        look(&mut opening, width, merged, merged_fine, over_white);
    }
    opening.settle();
    for layer in layers {
        develop(&opening, &mut layer.pixels, &mut layer.fine, false)?;
    }
    develop(&opening, merged, merged_fine, over_white)?;
    Ok(opening.finish())
}

/// The four ink channels of RGBA pixels, as a document stores them.
pub(super) fn stored(
    press: &Separation,
    pixels: &[u8],
    fine: &[i8],
) -> Result<deep::Plane, String> {
    fn split<S: PressDepth>(
        press: &Separation,
        pixels: &[u8],
        fine: &[i8],
    ) -> Result<Vec<S>, String> {
        const STRIP: usize = 1024;
        let mut out = vec![S::ZERO; pixels.len()];
        let mut rgb = [S::ZERO; STRIP * 3];
        for (strip, inks) in out.chunks_mut(STRIP * 4).enumerate() {
            let rgb = &mut rgb[..inks.len() / 4 * 3];
            for (index, color) in rgb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let at = (strip * STRIP + index) * 4;
                *color = std::array::from_fn(|c| S::of_raw(sample(pixels, fine, at + c)));
            }
            press
                .separate_into(rgb, inks)
                .map_err(|_| "the picture does not convert to CMYK")?;
            for ink in inks {
                *ink = S::of_raw(S::FULL.raw() - ink.raw());
            }
        }
        Ok(out)
    }
    if fine.is_empty() {
        Ok((split::<u8>(press, pixels, fine)?, Vec::new()))
    } else {
        let inks = split::<u16>(press, pixels, fine)?;
        Ok(inks.into_iter().map(split16).unzip())
    }
}

/// The image resource block with an ICC profile.
pub(super) fn profile_block(profile: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(profile.len() + 13);
    out.extend_from_slice(b"8BIM");
    out.extend_from_slice(&1039_u16.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&(profile.len() as u32).to_be_bytes());
    out.extend_from_slice(profile);
    out.resize(out.len().next_multiple_of(2), 0);
    out
}

impl Writer {
    /// The merged picture of a CMYK document, RLE, planar: the inks over
    /// white, then alpha.
    pub(super) fn merged_inks(&mut self, psd: &Psd, press: &Separation) -> Result<(), String> {
        let (inks, inks_fine) = stored(press, &psd.merged, &psd.merged_fine)?;
        let part = |fine: &[i8], at: usize| fine.get(at).copied().unwrap_or(0);
        let mut table = self.row_table(psd.height as usize * STEP);
        let stride = psd.width as usize * 4;
        let mut row = Vec::with_capacity(stride / 2);
        for slot in 0..STEP {
            for y in 0..psd.height as usize {
                row.clear();
                for at in (y * stride..(y + 1) * stride).step_by(4) {
                    let alpha = psd.merged[at + 3];
                    if psd.deep {
                        let alpha = join16(alpha, part(&psd.merged_fine, at + 3));
                        let sample = if slot == 4 {
                            alpha
                        } else {
                            let ink = join16(inks[at + slot], part(&inks_fine, at + slot));
                            deep::over_white(ink, alpha)
                        };
                        row.extend_from_slice(&sample.to_be_bytes());
                    } else if slot == 4 {
                        row.push(alpha);
                    } else {
                        row.push(matte::over_white(inks[at + slot], alpha));
                    }
                }
                self.packed_row(&mut table, &row)?;
            }
        }
        Ok(())
    }
}
