//! A picture read piece by piece.
//!
//! [`render_view`](super::render_view) gathers the layers for each
//! rectangle it is asked for. A [`Reader`] gathers them once and then
//! gives any rectangle, from as many threads as there are, and tells where
//! a rectangle is one color without looking at a pixel. What reads a
//! picture only where it has to (a fill, a selection by color) costs what
//! it looks at, whatever the size of the canvas.

use sue_core::{Arena, EntityId};

use super::gather::{Layer, Source, gather_view, prepare};
use super::rows::{
    Pick, even, fold_picked, fold_plain_picked, pick_rows, picks_plain, select, visible_picks,
};
use super::{FrameView, RenderOptions};
use crate::depth::Depth;

/// The layers of a picture as one frame shows them, ready to be read.
pub struct Reader<'a> {
    layers: Vec<Layer<'a>>,
    /// Whether an effect of one of them looks at the pixels round each: it
    /// is worked out anew for every rectangle.
    near: bool,
}

impl std::fmt::Debug for Reader<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("layers", &self.layers.len())
            .field("near", &self.near)
            .finish()
    }
}

/// Whether an effect on any of `layers` looks at the pixels round each.
fn looks_round(layers: &[Layer<'_>]) -> bool {
    layers.iter().any(|layer| match &layer.source {
        Source::Group(members) => looks_round(members),
        _ => layer.effects.needs_area(),
    })
}

/// Whether `layer` has nothing in the picture's pixels `rect`, known
/// without reading it: it was never painted on there.
fn blank(layer: &Layer<'_>, rect: [u32; 4]) -> bool {
    match &layer.source {
        Source::Group(members) => members.iter().all(|member| blank(member, rect)),
        Source::Raster { raster, offset } => {
            let size = [raster.width(), raster.height()];
            let on_layer = [0, 1, 2, 3].map(|i| {
                (i64::from(rect[i]) - offset[i % 2]).clamp(0, i64::from(size[i % 2])) as u32
            });
            layer.live.is_none()
                && layer.warp.is_none()
                && layer.effects.is_plain()
                && raster.is_blank_over(on_layer)
        }
        _ => false,
    }
}

impl<'a> Reader<'a> {
    /// The layers of `picture` as `view` shows them.
    #[must_use]
    pub fn new(
        arena: &'a Arena,
        picture: EntityId,
        options: RenderOptions,
        view: Option<&FrameView>,
    ) -> Self {
        let layers = gather_view(arena, picture, options, view);
        let near = looks_round(&layers);
        Self { layers, near }
    }

    fn picks(&self, rect: [u32; 4]) -> Vec<Pick> {
        select(&self.layers, &|layer| blank(layer, rect))
    }

    /// The color of every pixel of `rect` where that is known to be one,
    /// as straight RGBA8.
    #[must_use]
    pub fn even(&self, rect: [u32; 4]) -> Option<[u8; 4]> {
        let picks = self.picks(rect);
        even(&self.layers, &picks)
            .then(|| fold_picked(&self.layers, &picks, rect[0], rect[1]).map(u8::of_unit))
    }

    /// The pixels of `rect` (`[x0, y0, x1, y1]`, in the picture) as
    /// straight RGBA8, row by row: what [`render_view`](super::render_view)
    /// gives for it.
    #[must_use]
    pub fn read(&self, rect: [u32; 4]) -> Vec<u8> {
        if self.near {
            let mut layers = self.layers.clone();
            prepare(&mut layers, rect);
            return composited(&layers, &visible_picks(&layers), rect);
        }
        composited(&self.layers, &self.picks(rect), rect)
    }
}

/// `rect` of what `picks` of `layers` show, on this thread.
fn composited(layers: &[Layer<'_>], picks: &[Pick], rect: [u32; 4]) -> Vec<u8> {
    let [x0, y0, x1, y1] = rect;
    let (across, down) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut out = vec![0; across as usize * down as usize * 4];
    if out.is_empty() || picks.is_empty() {
        return out;
    }
    let plain = picks_plain(layers, picks);
    for (y, row) in (y0..y1).zip(out.chunks_mut(across as usize * 4)) {
        let span = (x0..x1).zip(row.as_chunks_mut::<4>().0);
        if plain {
            let sources = pick_rows(layers, picks, y);
            for (x, slot) in span {
                *slot = fold_plain_picked(layers, picks, &sources, x).map(u8::of_unit);
            }
        } else {
            for (x, slot) in span {
                *slot = fold_picked(layers, picks, x, y).map(u8::of_unit);
            }
        }
    }
    out
}
