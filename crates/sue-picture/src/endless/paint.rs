//! Laying covered pixels onto a layer, and layers onto each other.

use std::sync::Arc;

use sue_core::EntityId;
use sue_model::BlendMode;
use sue_model::picture::LayerStyle;

use super::cover::{Cover, ROW, RUN, Rect, SIDE};
use super::line::Line;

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

/// Lays `line`, covering what `cover` says, onto the pixels of a layer.
pub(super) fn lay(pixels: &mut [Px], cover: &Cover, line: &Line) {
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
    /// What it covers for good.
    pub done: &'a Cover,
    /// And what may still change.
    pub tail: Option<&'a Cover>,
}

impl Wet<'_> {
    pub fn stain(&self, row: usize, from: usize, pixels: &mut [Px]) {
        let (ink, erases) = (ink(self.line), self.line.kind.erases());
        let here = row * ROW + from..row * ROW + from + pixels.len();
        let done = &self.done.px[here.clone()];
        let lay = |px: &mut Px, covered: f32| {
            if covered > 0.0 {
                *px = stain(*px, covered, ink, erases);
            }
        };
        match self.tail {
            Some(tail) => {
                let tail = &tail.px[here];
                for ((px, done), tail) in pixels.iter_mut().zip(done).zip(tail) {
                    lay(px, done.max(*tail));
                }
            }
            None => {
                for (px, done) in pixels.iter_mut().zip(done) {
                    lay(px, *done);
                }
            }
        }
    }
}

/// Lays the layers `sheets` over `under`, each with the lines of `wet`
/// that go to it, row by row over `rect`, and hands each row to `out`.
pub(super) fn stack(
    under: &Paint,
    sheets: &[Sheet],
    wet: &[Wet<'_>],
    rect: Rect,
    mut out: impl FnMut(usize, &[Px]),
) {
    if rect.is_empty() {
        return;
    }
    let wide = rect.x1 - rect.x0;
    let mut below = vec![CLEAR; wide];
    let mut here = vec![CLEAR; wide];
    // How much there is of the layer the clipped ones over it are held
    // to.
    let mut held = vec![0.0_f32; wide];
    for row in rect.y0..rect.y1 {
        under.read(row, rect.x0, &mut below);
        for sheet in sheets {
            sheet.paint.read(row, rect.x0, &mut here);
            for wet in wet.iter().filter(|wet| wet.layer == sheet.id) {
                wet.stain(row, rect.x0, &mut here);
            }
            let style = &sheet.style;
            if style.clip {
                for (px, held) in here.iter_mut().zip(&held) {
                    *px = px.map(|v| v * held);
                }
            } else {
                for (held, px) in held.iter_mut().zip(&here) {
                    *held = px[3];
                }
            }
            if matches!(style.blend, BlendMode::Normal | BlendMode::Through) {
                for (below, px) in below.iter_mut().zip(&here) {
                    let left = 1.0 - px[3] * style.opacity;
                    for (below, v) in below.iter_mut().zip(px) {
                        *below = *below * left + v * style.opacity;
                    }
                }
            } else {
                for (below, px) in below.iter_mut().zip(&here) {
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
        out(row, &below);
    }
}

/// A color without its alpha multiplied in.
pub(super) fn straight([r, g, b, a]: Px) -> Px {
    if a <= 0.0 {
        CLEAR
    } else {
        [r / a, g / a, b / a, a]
    }
}
