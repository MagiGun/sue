//! Laying covered pixels onto a layer, and layers onto each other.

use std::sync::Arc;

use sue_brush::paint::lay::Lay;
use sue_core::EntityId;
use sue_model::BlendMode;
use sue_model::picture::LayerStyle;

use super::cover::{Cover, ROW, RUN, Rect, SIDE};
use super::line::Line;
use super::print::joined;

/// A color with its alpha multiplied in, 0 to 1.
pub(super) type Px = [f32; 4];

pub(super) const CLEAR: Px = [0.0; 4];

/// What a layer is over one tile.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    /// One color all over (alpha multiplied in, 0 to 1).
    Flat([f32; 4]),
    /// [`super::tile::SIDE`] rows of as many pixels, alpha multiplied in.
    Pixels(Arc<Vec<[u8; 4]>>),
}

impl Paint {
    pub(super) const NONE: Self = Self::Flat(CLEAR);

    pub(super) fn is_none(&self) -> bool {
        matches!(self, Self::Flat([_, _, _, alpha]) if *alpha <= 0.0)
    }

    /// The pixels `from..to` of `row`.
    fn read(&self, row: usize, from: usize, out: &mut [Px]) {
        match self {
            Self::Flat(color) => out.fill(*color),
            Self::Pixels(pixels) => {
                let at = row * SIDE + from;
                for (out, px) in out.iter_mut().zip(&pixels[at..]) {
                    *out = px.map(|v| f32::from(v) * (1.0 / 255.0));
                }
            }
        }
    }

    /// How much memory it holds.
    #[must_use]
    pub fn bytes(&self) -> usize {
        match self {
            Self::Flat(_) => 0,
            Self::Pixels(pixels) => pixels.len() * 4,
        }
    }
}

/// What a line does to one pixel it covers by `cover`.
#[inline]
pub(super) fn stain(px: Px, cover: f32, ink: Px, erases: bool) -> Px {
    let alpha = cover * ink[3];
    let left = 1.0 - alpha;
    if erases {
        px.map(|v| v * left)
    } else {
        [
            px[0] * left + ink[0] * alpha,
            px[1] * left + ink[1] * alpha,
            px[2] * left + ink[2] * alpha,
            px[3] * left + alpha,
        ]
    }
}

/// The color a line lays, its opacity beside it (not multiplied in).
pub(super) fn ink(line: &Line) -> Px {
    let [r, g, b] = line.color;
    [r, g, b, line.opacity]
}

/// The brush of `line` has a blend mode of its own, or its paint goes
/// behind what is there.
pub(super) fn blend(line: &Line) -> Option<Lay> {
    let brushed = line.brushed.as_ref().filter(|_| !line.kind.erases())?;
    brushed.brush.lay()
}

/// What a line does to the pixels it covers, its colors and its way to
/// meet them taken in.
struct Look<'a> {
    ink: Px,
    erases: bool,
    blend: Option<Lay>,
    tint: Option<&'a [[u8; 3]]>,
}

impl<'a> Look<'a> {
    /// That of `line` from the pixel `at` of `cover` on; `None` when it is
    /// no more than an even ink.
    fn of(line: &Line, cover: &'a Cover, at: usize) -> Option<Self> {
        let out = Self {
            ink: ink(line),
            erases: line.kind.erases(),
            blend: blend(line),
            tint: cover.tint.as_deref().map(|tint| &tint[at..]),
        };
        (out.blend.is_some() || out.tint.is_some() && !out.erases).then_some(out)
    }

    /// Its ink at the pixel `at` of them.
    #[inline]
    fn ink_at(&self, at: usize) -> Px {
        let mut ink = self.ink;
        if let Some(tint) = self.tint {
            for (ink, v) in ink.iter_mut().zip(tint[at]) {
                *ink = f32::from(v) * (1.0 / 255.0);
            }
        }
        ink
    }

    /// What it does to the pixel `px`, the one `at` of them, which it
    /// covers by `cover`.
    fn stain(&self, px: Px, at: usize, cover: f32) -> Px {
        let ink = self.ink_at(at);
        let Some(blend) = self.blend else {
            return stain(px, cover, ink, self.erases);
        };
        let [r, g, b, opacity] = ink;
        let [r, g, b, a] = blend.pixel(straight(px), cover * opacity, [r, g, b], false);
        [r * a, g * a, b * a, a]
    }
}

/// What a line does to each pixel of a tile, one at a time.
pub(super) struct Laid<'a> {
    look: Look<'a>,
    cover: &'a Cover,
    /// What the parts of the same stroke cover that are under it already.
    under: Option<&'a Cover>,
    adds: bool,
}

impl<'a> Laid<'a> {
    pub fn of(line: &Line, cover: &'a Cover, under: Option<&'a Cover>) -> Self {
        Self {
            look: Look {
                ink: ink(line),
                erases: line.kind.erases(),
                blend: blend(line),
                tint: cover.tint.as_deref(),
            },
            cover,
            under,
            adds: (line.brushed.as_ref()).is_some_and(|of| of.brush.adds_up()),
        }
    }

    /// The runs of each row it covers any of.
    pub fn runs(&self) -> &[u64] {
        &self.cover.runs
    }

    pub fn erases(&self) -> bool {
        self.look.erases
    }

    /// How strong it is at `at`, and its ink there; `None` where it is
    /// not.
    #[inline]
    pub fn at(&self, at: usize) -> Option<(f32, Px)> {
        let mut share = self.cover.px[at];
        if share <= 0.0 {
            return None;
        }
        if let Some(under) = self.under {
            // What is missing of what they lay together.
            let under = under.px[at];
            share = joined(share, under, self.adds);
            if share <= under {
                return None;
            }
            share = (share - under) / (1.0 - under * self.look.ink[3]).max(1e-6);
        }
        Some((share, self.look.ink_at(at)))
    }

    /// What is `under` it at `at` and what it makes of that, when it does
    /// not meet colors as ink does.
    #[inline]
    pub fn blended(&self, under: Option<Px>, at: usize, share: f32) -> Option<(Px, Px)> {
        self.look.blend?;
        let under = under.unwrap_or(CLEAR);
        Some((under, self.look.stain(under, at, share)))
    }
}

/// Lays `line`, covering what `cover` says, onto the pixels of a layer.
pub(super) fn lay(pixels: &mut [Px], cover: &Cover, line: &Line) {
    if let Some(look) = Look::of(line, cover, 0) {
        for (row, runs) in cover.runs.iter().enumerate() {
            let mut left = *runs;
            while left != 0 {
                let at = row * ROW + left.trailing_zeros() as usize * RUN;
                left &= left - 1;
                for at in (at..at + RUN).filter(|at| cover.px[*at] > 0.0) {
                    pixels[at] = look.stain(pixels[at], at, cover.px[at]);
                }
            }
        }
        return;
    }
    let (ink, erases) = (ink(line), line.kind.erases());
    for (row, runs) in cover.runs.iter().enumerate() {
        let mut left = *runs;
        while left != 0 {
            let run = left.trailing_zeros() as usize;
            left &= left - 1;
            let at = row * ROW + run * RUN;
            let px = &mut pixels[at..at + RUN];
            let covered = &cover.px[at..at + RUN];
            for (px, covered) in px.iter_mut().zip(covered) {
                *px = stain(*px, *covered, ink, erases);
            }
        }
    }
}

/// The pixels of a layer as they are kept.
pub(super) fn kept(pixels: &[Px]) -> Paint {
    let mut out = Vec::with_capacity(SIDE * SIDE);
    for row in pixels.as_chunks::<ROW>().0.iter().take(SIDE) {
        out.extend(row[..SIDE].iter().map(|px| px.map(byte)));
    }
    Paint::Pixels(Arc::new(out))
}

#[inline]
pub(super) fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}

/// One layer over a tile, with how it is laid over the ones below.
#[derive(Clone, Debug)]
pub struct Sheet {
    /// The layer.
    pub id: EntityId,
    /// Its look.
    pub style: LayerStyle,
    /// What is on it.
    pub paint: Paint,
}

/// What is being drawn on one of the layers and is not in it yet.
#[derive(Clone, Copy)]
pub(super) struct Wet<'a> {
    pub layer: EntityId,
    pub line: &'a Line,
    /// What it covers.
    pub cover: &'a Cover,
    /// What the parts of the same stroke cover that are under it already.
    pub under: Option<&'a Cover>,
}

impl Wet<'_> {
    /// Lays it onto `pixels`, those of `row` from `from` on.
    pub fn stain(&self, row: usize, from: usize, pixels: &mut [Px]) {
        let (ink, erases) = (ink(self.line), self.line.kind.erases());
        let adds = (self.line.brushed.as_ref()).is_some_and(|of| of.brush.adds_up());
        let at = row * ROW + from;
        let cover = &self.cover.px[at..][..pixels.len()];
        if let Some(look) = Look::of(self.line, self.cover, at) {
            let under = self.under.map(|under| &under.px[at..][..pixels.len()]);
            for (x, (px, covered)) in pixels.iter_mut().zip(cover).enumerate() {
                let under = under.map_or(0.0, |under| under[x]);
                let covered = joined(*covered, under, adds);
                if covered > under {
                    let left = 1.0 - under * ink[3];
                    *px = look.stain(*px, x, (covered - under) / left.max(1e-6));
                }
            }
            return;
        }
        if let Some(under) = self.under {
            let under = &under.px[at..][..pixels.len()];
            for ((px, covered), under) in pixels.iter_mut().zip(cover).zip(under) {
                // What is missing of what they lay together.
                let covered = joined(*covered, *under, adds);
                if covered > *under {
                    let left = 1.0 - under * ink[3];
                    *px = stain(*px, (covered - under) / left.max(1e-6), ink, erases);
                }
            }
            return;
        }
        for (px, covered) in pixels.iter_mut().zip(cover) {
            if *covered > 0.0 {
                *px = stain(*px, *covered, ink, erases);
            }
        }
    }
}

/// Layers laid over each other, a stretch of a row at a time.
#[derive(Default)]
pub(super) struct Stack {
    below: Vec<Px>,
    here: Vec<Px>,
    /// How much there is of the layer the clipped ones over it are held
    /// to.
    held: Vec<f32>,
}

impl Stack {
    /// The layers `sheets` over `under`, each with the lines of `wet` that
    /// go to it, for the pixels `from..to` of `row`.
    pub fn span(
        &mut self,
        under: &Paint,
        sheets: &[Sheet],
        wet: &[Wet<'_>],
        row: usize,
        [from, to]: [usize; 2],
    ) -> &[Px] {
        let Self { below, here, held } = self;
        let wide = to - from;
        below.resize(wide, CLEAR);
        here.resize(wide, CLEAR);
        held.clear();
        held.resize(wide, 0.0);
        under.read(row, from, below);
        for sheet in sheets {
            sheet.paint.read(row, from, here);
            for wet in wet.iter().filter(|wet| wet.layer == sheet.id) {
                wet.stain(row, from, here);
            }
            let style = &sheet.style;
            if style.clip {
                for (px, held) in here.iter_mut().zip(held.iter()) {
                    *px = px.map(|v| v * held);
                }
            } else {
                for (held, px) in held.iter_mut().zip(here.iter()) {
                    *held = px[3];
                }
            }
            if matches!(style.blend, BlendMode::Normal | BlendMode::Through) {
                for (below, px) in below.iter_mut().zip(here.iter()) {
                    let left = 1.0 - px[3] * style.opacity;
                    for (below, v) in below.iter_mut().zip(px) {
                        *below = *below * left + v * style.opacity;
                    }
                }
            } else {
                for (below, px) in below.iter_mut().zip(here.iter()) {
                    if px[3] <= 0.0 {
                        continue;
                    }
                    let mut source = straight(*px);
                    source[3] *= style.opacity;
                    let [r, g, b, a] = style.blend.composite(straight(*below), source);
                    *below = [r * a, g * a, b * a, a];
                }
            }
        }
        below
    }
}

/// Lays the layers `sheets` over `under` in `rect` and hands each row to
/// `out`.
pub(super) fn stack(under: &Paint, sheets: &[Sheet], rect: Rect, mut out: impl FnMut(&[Px])) {
    if rect.x0 >= rect.x1 {
        return;
    }
    let mut stack = Stack::default();
    for row in rect.y0..rect.y1 {
        out(stack.span(under, sheets, &[], row, [rect.x0, rect.x1]));
    }
}

/// A color as it is on the screen: straight, in bytes.
#[inline]
pub(super) fn shown(px: Px) -> [u8; 4] {
    // Over a paper, which is the usual, alpha is full.
    let px = if px[3] >= 1.0 { px } else { straight(px) };
    px.map(byte)
}

/// A color without its alpha multiplied in.
pub(super) fn straight([r, g, b, a]: Px) -> Px {
    if a <= 0.0 {
        CLEAR
    } else {
        [r / a, g / a, b / a, a]
    }
}
