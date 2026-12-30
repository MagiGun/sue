//! How one picture is split into inks. The proof, the plates and every
//! CMYK file go through here, so what is shown is what is written.
//!
//! A pixel's color alone decides its inks: an exact color of the picture
//! has the inks it was picked with, a pure gray has black ink only, a
//! blend between two exact colors (or one and white or black) has the
//! inks between theirs, and the profile splits everything else. Undo,
//! merging, filters and saving therefore need no rule of their own.

use std::sync::Arc;

use sue_core::Depth;

use super::{PressDepth, PressError, PressProfile};

/// Ink amounts, 0 to 65535: cyan, magenta, yellow, black.
pub type Inks = [u16; 4];

/// Full ink.
const FULL: u16 = u16::MAX;
/// Black ink alone.
pub const BLACK: Inks = [0, 0, 0, FULL];
/// Bare paper.
const PAPER: Inks = [0; 4];

/// A color of a picture and the inks it prints with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactColor {
    /// The color in the picture.
    pub rgb: [u8; 3],
    /// Its inks.
    pub inks: Inks,
}

/// What a proof shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Plate {
    /// All the inks, as they print.
    #[default]
    All,
    /// One ink alone, dark where it prints: 0 to 3 for C, M, Y and K.
    One(u8),
    /// The print in gray, in red where the inks add up to more than this
    /// many percent.
    Over(u16),
}

/// How dark a tone the ink between two colors gives, straightened: the
/// share of the second color's inks for each step from the first color.
type Tone = Vec<f32>;

/// Light, 0 to 1, of a level, 0 to 255.
fn light(level: f32) -> f32 {
    let value = level / 255.0;
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn between(from: [f32; 3], to: [f32; 3], at: f32) -> [f32; 3] {
    std::array::from_fn(|c| from[c] + (to[c] - from[c]) * at)
}

fn mixed(inks: [Inks; 2], share: f32) -> [f32; 4] {
    std::array::from_fn(|c| {
        let [from, to] = inks.map(|inks| f32::from(inks[c]));
        from + (to - from) * share
    })
}

/// How far `at` lies from `from` to `to`, 0 to 1. `None` if they are one.
fn along(from: [f32; 3], to: [f32; 3], at: [f32; 3]) -> Option<f32> {
    let (mut dot, mut length) = (0.0, 0.0);
    for c in 0..3 {
        let step = to[c] - from[c];
        dot += (at[c] - from[c]) * step;
        length += step * step;
    }
    (length > 1e-6).then(|| dot / length)
}

/// The tones between two colors. Half the ink prints darker than half
/// the light, so the share of ink is the one whose print lies as far
/// between the two prints as the color lies between the two colors.
fn tone(press: &PressProfile, colors: [[u8; 3]; 2], inks: [Inks; 2], steps: usize) -> Tone {
    const PRINTS: usize = 64;
    let straight = || (0..=steps).map(|i| i as f32 / steps as f32).collect();
    let patches: Vec<u16> = (0..=PRINTS)
        .flat_map(|i| mixed(inks, i as f32 / PRINTS as f32).map(|ink| (ink + 0.5) as u16))
        .collect();
    let mut prints = vec![0_u16; (PRINTS + 1) * 3];
    if press.develop_into(&patches, &mut prints).is_err() {
        return straight();
    }
    let prints: Vec<[f32; 3]> = prints
        .as_chunks::<3>()
        .0
        .iter()
        .map(|print| print.map(|v| light(v.level())))
        .collect();
    let [from, to] = colors.map(|color| color.map(f32::from));
    let ends = [from, to].map(|color| color.map(light));
    let mut reached = Vec::with_capacity(PRINTS + 1);
    let mut most = 0.0_f32;
    for print in &prints {
        let Some(at) = along(prints[0], prints[PRINTS], *print) else {
            return straight();
        };
        most = most.max(at.min(1.0));
        reached.push(most);
    }
    let mut out = Vec::with_capacity(steps + 1);
    let mut high = 1;
    for step in 0..=steps {
        let color = between(from, to, step as f32 / steps as f32).map(light);
        let Some(wanted) = along(ends[0], ends[1], color) else {
            return straight();
        };
        while high < PRINTS && reached[high] < wanted {
            high += 1;
        }
        let (low, top) = (reached[high - 1], reached[high]);
        let part = if top > low {
            ((wanted - low) / (top - low)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        out.push((high as f32 - 1.0 + part) / PRINTS as f32);
    }
    out[0] = 0.0;
    out[steps] = 1.0;
    out
}

/// The share at `at`, 0 to 1, of a tone.
fn share(tone: &Tone, at: f32) -> f32 {
    let steps = tone.len() - 1;
    let at = at.clamp(0.0, 1.0) * steps as f32;
    let low = (at as usize).min(steps - 1);
    tone[low] + (tone[low + 1] - tone[low]) * (at - low as f32)
}

/// Black ink for each of the 256 pure grays.
pub(super) fn gray_tone(press: &PressProfile) -> Tone {
    tone(press, [[0; 3], [255; 3]], [BLACK, PAPER], 255)
}

/// The straight line of colors between two known ones.
struct Blend {
    from: [f32; 3],
    to: [f32; 3],
    inks: [Inks; 2],
    tone: Tone,
}

/// A blend on 8 bits is rounded, so it lies up to a level off the line.
const OFF: f32 = 1.01;

impl Blend {
    /// Where on the line `color` lies and how far off it, if it does.
    fn find(&self, color: [f32; 3]) -> Option<(f32, f32)> {
        let at = along(self.from, self.to, color)?.clamp(0.0, 1.0);
        let line = between(self.from, self.to, at);
        let off = (0..3)
            .map(|c| (color[c] - line[c]).abs())
            .fold(0.0, f32::max);
        (off <= OFF).then_some((off, at))
    }
}

/// Blends are looked for between this many of a picture's first exact
/// colors. All of them blend with white and black.
const MIXED: usize = 32;
/// Cells of the color cube to a side: eight levels each.
const CELLS: usize = 32;

/// The exact colors of a picture and the lines between them, by the part
/// of the color cube they pass through.
struct Known {
    exact: Vec<ExactColor>,
    blends: Vec<Blend>,
    exact_in: Vec<Vec<u32>>,
    blends_in: Vec<Vec<u32>>,
}

fn cell(color: [u8; 3]) -> usize {
    let [r, g, b] = color.map(|v| usize::from(v >> 3));
    (r * CELLS + g) * CELLS + b
}

impl Known {
    fn new(press: &PressProfile, black_only: bool, exact: &[ExactColor]) -> Self {
        let mut known = Self {
            exact: exact.to_vec(),
            blends: Vec::new(),
            exact_in: vec![Vec::new(); CELLS.pow(3)],
            blends_in: vec![Vec::new(); CELLS.pow(3)],
        };
        let white = ExactColor {
            rgb: [255; 3],
            inks: PAPER,
        };
        let black = ExactColor {
            rgb: [0; 3],
            inks: BLACK,
        };
        for (index, &color) in exact.iter().enumerate() {
            known.exact_in[cell(color.rgb)].push(index as u32);
            known.join(press, color, white);
            if black_only {
                known.join(press, color, black);
            }
            for &other in &exact[..index.min(MIXED)] {
                if index < MIXED {
                    known.join(press, other, color);
                }
            }
        }
        known
    }

    fn join(&mut self, press: &PressProfile, from: ExactColor, to: ExactColor) {
        const STEPS: usize = 64;
        if from.rgb == to.rgb {
            return;
        }
        let inks = [from.inks, to.inks];
        let blend = Blend {
            from: from.rgb.map(f32::from),
            to: to.rgb.map(f32::from),
            inks,
            tone: tone(press, [from.rgb, to.rgb], inks, STEPS),
        };
        let index = self.blends.len() as u32;
        // Every cell a color within reach of the line can be in.
        for step in 0..=255_u8 {
            let at = between(blend.from, blend.to, f32::from(step) / 255.0);
            for corner in 0..8 {
                let near = std::array::from_fn(|c| {
                    let off = if corner >> c & 1 == 0 { -2.0 } else { 2.0 };
                    (at[c] + off) as u8
                });
                let list = &mut self.blends_in[cell(near)];
                if list.last() != Some(&index) {
                    list.push(index);
                }
            }
        }
        self.blends.push(blend);
    }

    /// The inks picked for exactly this color.
    fn exactly<S: Depth>(&self, color: [S; 3]) -> Option<Inks> {
        self.exact_in[cell(color.map(Depth::byte))]
            .iter()
            .map(|&index| self.exact[index as usize])
            .find(|exact| (0..3).all(|c| (color[c].level() - f32::from(exact.rgb[c])).abs() < 0.02))
            .map(|exact| exact.inks)
    }

    /// The inks between two exact colors, on the line that fits best.
    fn blended<S: Depth>(&self, color: [S; 3]) -> Option<[f32; 4]> {
        let levels = color.map(Depth::level);
        let mut best: Option<(f32, f32, &Blend)> = None;
        for &index in &self.blends_in[cell(color.map(Depth::byte))] {
            let blend = &self.blends[index as usize];
            if let Some((off, at)) = blend.find(levels)
                && best.is_none_or(|(least, ..)| off < least)
            {
                best = Some((off, at, blend));
            }
        }
        best.map(|(_, at, blend)| mixed(blend.inks, share(&blend.tone, at)))
    }
}

/// How a picture is split into inks on one press.
#[derive(Clone)]
pub struct Separation {
    press: PressProfile,
    black_only: bool,
    known: Option<Arc<Known>>,
}

impl std::fmt::Debug for Separation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Separation")
            .field("press", &self.press)
            .field("black_only", &self.black_only)
            .field("exact", &self.known.as_ref().map_or(0, |k| k.exact.len()))
            .finish()
    }
}

/// Lays straight RGBA over white paper.
pub(crate) fn on_white<S: Depth>(rgba: &[S], rgb: &mut [S]) {
    let full = u64::from(S::FULL.raw());
    for (p, out) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgb.as_chunks_mut::<3>().0)
    {
        let alpha = u64::from(p[3].raw());
        for c in 0..3 {
            let sum = u64::from(p[c].raw()) * alpha + full * (full - alpha);
            out[c] = S::of_raw((sum / full) as u32);
        }
    }
}

impl Separation {
    /// Splits with `press`: pure grays in black ink alone if `black_only`,
    /// and the `exact` colors in the inks they name.
    #[must_use]
    pub fn new(press: PressProfile, black_only: bool, exact: &[ExactColor]) -> Self {
        let known = (!exact.is_empty()).then(|| Arc::new(Known::new(&press, black_only, exact)));
        Self {
            press,
            black_only,
            known,
        }
    }

    /// The press.
    #[must_use]
    pub const fn press(&self) -> &PressProfile {
        &self.press
    }

    /// The inks the picture has for exactly this color.
    #[must_use]
    pub fn exact_of(&self, rgb: [u8; 3]) -> Option<Inks> {
        self.known.as_deref()?.exactly(rgb)
    }

    /// The color to paint `inks` with, apart from the picture's exact
    /// colors and the `taken` ones (see [`PressProfile::color_for`]).
    #[must_use]
    pub fn color_for(&self, taken: &[ExactColor], inks: Inks) -> [u8; 3] {
        let mut known = self
            .known
            .as_ref()
            .map_or_else(Vec::new, |known| known.exact.clone());
        known.extend_from_slice(taken);
        self.press.color_for(self.black_only, &known, inks)
    }

    /// Splits RGB triplets into four inks a pixel.
    ///
    /// # Errors
    /// [`PressError::Pixels`] if the slices do not describe the same
    /// number of pixels or the transform cannot run.
    pub fn separate_into<S: PressDepth>(
        &self,
        rgb: &[S],
        cmyk: &mut [S],
    ) -> Result<(), PressError> {
        self.press.separate_into(rgb, cmyk)?;
        if !self.black_only && self.known.is_none() {
            return Ok(());
        }
        // Flat areas repeat one color.
        let mut last: Option<([S; 3], Option<[S; 4]>)> = None;
        for (color, inks) in rgb
            .as_chunks::<3>()
            .0
            .iter()
            .zip(cmyk.as_chunks_mut::<4>().0)
        {
            let own = match last {
                Some((seen, own)) if seen == *color => own,
                _ => self.own_inks(*color),
            };
            last = Some((*color, own));
            if let Some(own) = own {
                *inks = own;
            }
        }
        Ok(())
    }

    /// The inks of a color the profile does not decide.
    fn own_inks<S: Depth>(&self, color: [S; 3]) -> Option<[S; 4]> {
        let known = self.known.as_deref();
        if let Some(inks) = known.and_then(|known| known.exactly(color)) {
            return Some(inks.map(|ink| S::round(ink.level())));
        }
        if self.black_only && color[0] == color[1] && color[1] == color[2] {
            let black = 1.0 - share(&self.press.gray, color[0].unit());
            return Some([S::ZERO, S::ZERO, S::ZERO, S::of_unit(black)]);
        }
        let inks = known?.blended(color)?;
        Some(inks.map(|ink| S::round(ink / 257.0)))
    }

    /// The inks one color of the picture prints with.
    #[must_use]
    pub fn inks_of(&self, rgb: [u8; 3]) -> Inks {
        let mut inks = PAPER;
        // One whole pixel always has the right shape.
        let _ = self.separate_into(&rgb.map(u16::of_byte), &mut inks);
        inks
    }

    /// Proofs straight sRGBA8 into a display buffer, showing `plate`. The
    /// whole print keeps the picture's alpha; a plate shows the ink on
    /// paper, as the files hold it.
    ///
    /// # Errors
    /// [`PressError::Pixels`] for incomplete or unequal buffers, or when a
    /// transform cannot run.
    pub fn proof_into(
        &self,
        rgba: &[u8],
        display: &mut [u8],
        plate: Plate,
    ) -> Result<(), PressError> {
        if rgba.len() != display.len() || !rgba.len().is_multiple_of(4) {
            return Err(PressError::Pixels);
        }
        const STRIP: usize = 1024;
        let mut rgb = [0_u8; 3 * STRIP];
        let mut inks = [0_u8; 4 * STRIP];
        for (source, target) in rgba.chunks(STRIP * 4).zip(display.chunks_mut(STRIP * 4)) {
            let rgb = &mut rgb[..source.len() / 4 * 3];
            let inks = &mut inks[..source.len()];
            if plate == Plate::All {
                for (p, c) in source
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(rgb.as_chunks_mut::<3>().0)
                {
                    c.copy_from_slice(&p[..3]);
                }
            } else {
                on_white(source, rgb);
            }
            self.separate_into(rgb, inks)?;
            self.press.develop_into(inks, rgb)?;
            for (((p, d), c), ink) in source
                .as_chunks::<4>()
                .0
                .iter()
                .zip(target.as_chunks_mut::<4>().0)
                .zip(rgb.as_chunks::<3>().0)
                .zip(inks.as_chunks::<4>().0)
            {
                *d = match plate {
                    Plate::All => [c[0], c[1], c[2], p[3]],
                    Plate::One(ink_index) => {
                        let v = 255 - ink[usize::from(ink_index.min(3))];
                        [v, v, v, 255]
                    }
                    Plate::Over(limit) if over(*ink, limit) => [255, 0, 0, 255],
                    Plate::Over(_) => {
                        let gray = (c.iter().map(|&v| u16::from(v)).sum::<u16>() / 3) as u8;
                        [gray, gray, gray, 255]
                    }
                };
            }
        }
        Ok(())
    }
}

/// Whether inks add up to more than `limit` percent.
fn over(inks: [u8; 4], limit: u16) -> bool {
    inks.iter().map(|&ink| u32::from(ink)).sum::<u32>() * 100 > u32::from(limit) * 255
}
