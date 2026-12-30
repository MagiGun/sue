//! A CMYK file as a picture: its inks become the colors they print as,
//! and its flat colors keep their inks.

use std::collections::HashMap;

use sue_core::Depth;

use super::{ExactColor, Inks, PressDepth, PressProfile};

/// What a CMYK file says about its inks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileInks {
    /// Its ICC profile.
    pub profile: Vec<u8>,
    /// Its flat colors with the inks the file has for them, the most used
    /// first.
    pub exact: Vec<ExactColor>,
}

/// A color is flat where this many pixels in a row have the same inks as
/// each other and as the row above, so no soft shade counts...
const RUN: usize = 8;
/// ...and that many pixels of a file do.
const FLAT: usize = 64;
/// The most flat colors taken from one file.
const MOST: usize = 256;
/// Pixels converted at a time.
const STRIP: usize = 1024;

/// Reads the pictures of one file. A pixel is asked for by its index: its
/// inks, 0 for none, and its alpha.
pub(crate) struct Opening {
    press: Option<PressProfile>,
    flat: HashMap<Inks, usize>,
    exact: Vec<ExactColor>,
}

/// Ink amounts at 16 bits.
fn whole<S: Depth>(inks: [S; 4]) -> Inks {
    inks.map(|ink| (ink.raw() * (u32::from(u16::MAX) / S::FULL.raw())) as u16)
}

impl Opening {
    /// Through the ICC `profile` of the file. Without one Sue can use the
    /// inks are simply taken off white, and none are kept.
    pub(crate) fn new(profile: Option<&[u8]>) -> Self {
        Self {
            press: profile.and_then(|bytes| PressProfile::from_icc(bytes.to_vec()).ok()),
            flat: HashMap::new(),
            exact: Vec::new(),
        }
    }

    /// Looks for flat colors in a picture `width` by `height`.
    pub(crate) fn look<S: Depth>(
        &mut self,
        [width, height]: [usize; 2],
        pixel: impl Fn(usize) -> ([S; 4], S),
    ) {
        if self.press.is_none() {
            return;
        }
        let shown = |index| {
            let (inks, alpha) = pixel(index);
            (alpha != S::ZERO).then_some(inks)
        };
        for y in 1..height {
            let mut run: (Option<[S; 4]>, usize) = (None, 0);
            for index in y * width..=(y + 1) * width {
                let inks = (index < (y + 1) * width)
                    .then(|| shown(index).filter(|inks| shown(index - width) == Some(*inks)))
                    .flatten();
                if inks == run.0 {
                    run.1 += 1;
                    continue;
                }
                if let (Some(inks), RUN..) = run {
                    *self.flat.entry(whole(inks)).or_default() += run.1;
                }
                run = (inks, 1);
            }
        }
    }

    /// Gives the flat colors found the colors they open as. Bare paper is
    /// white anyway.
    pub(crate) fn settle(&mut self) {
        let Some(press) = &self.press else {
            return;
        };
        let mut flat: Vec<(Inks, usize)> = self
            .flat
            .drain()
            .filter(|(inks, count)| *count >= FLAT && *inks != [0; 4])
            .collect();
        flat.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (inks, _) in flat.into_iter().take(MOST) {
            let rgb = press.color_for(true, &self.exact, inks);
            if self.exact.iter().all(|color| color.rgb != rgb) {
                self.exact.push(ExactColor { rgb, inks });
            }
        }
    }

    /// A picture of `count` pixels as straight RGBA.
    ///
    /// # Errors
    /// If the profile cannot convert it.
    pub(crate) fn rgba<S: PressDepth>(
        &self,
        count: usize,
        pixel: impl Fn(usize) -> ([S; 4], S),
    ) -> Result<Vec<S>, String> {
        let own: HashMap<Inks, [u8; 3]> = self
            .exact
            .iter()
            .map(|color| (color.inks, color.rgb))
            .collect();
        let mut out = Vec::with_capacity(count * 4);
        let mut inks = [S::ZERO; STRIP * 4];
        let mut rgb = [S::ZERO; STRIP * 3];
        for start in (0..count).step_by(STRIP) {
            let strip = start..(start + STRIP).min(count);
            let inks = &mut inks[..strip.len() * 4];
            let rgb = &mut rgb[..strip.len() * 3];
            for (index, inks) in strip.clone().zip(inks.as_chunks_mut::<4>().0) {
                *inks = pixel(index).0;
            }
            if let Some(press) = &self.press {
                press
                    .develop_into(inks, rgb)
                    .map_err(|_| "the CMYK colors do not convert")?;
            }
            let mut last: Option<([S; 4], [S; 3])> = None;
            for ((index, inks), shown) in strip
                .zip(inks.as_chunks::<4>().0)
                .zip(rgb.as_chunks::<3>().0)
            {
                let color = match last {
                    Some((seen, color)) if seen == *inks => color,
                    _ => self.color(&own, *inks, *shown),
                };
                last = Some((*inks, color));
                let [r, g, b] = color;
                out.extend([r, g, b, pixel(index).1]);
            }
        }
        Ok(out)
    }

    /// The color of `inks` that print as `shown`.
    fn color<S: Depth>(&self, own: &HashMap<Inks, [u8; 3]>, inks: [S; 4], shown: [S; 3]) -> [S; 3] {
        let [c, m, y, k] = inks;
        let Some(press) = &self.press else {
            let left = |ink: S| (1.0 - ink.unit()) * (1.0 - k.unit());
            return [c, m, y].map(|ink| S::of_unit(left(ink)));
        };
        if let Some(rgb) = own.get(&whole(inks)) {
            return rgb.map(S::of_byte);
        }
        // Black ink alone is what a pure gray prints with.
        if [c, m, y] == [S::ZERO; 3] {
            return [S::of_unit(press.gray_of(k.unit())); 3];
        }
        shown
    }

    /// What the file says about its inks, when its profile was used.
    pub(crate) fn finish(self) -> Option<FileInks> {
        let press = self.press?;
        Some(FileInks {
            profile: press.bytes().to_vec(),
            exact: self.exact,
        })
    }
}
