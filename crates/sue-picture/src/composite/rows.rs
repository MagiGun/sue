//! Compositing pixels: one pixel through the layer stack, the fast path
//! that reads plain layers along a row, and rows shared out over the
//! cores.

use sue_core::{PixelFormat, RasterTile2D};

use super::gather::{Correction, Layer, Source};
use super::workers_now;
use crate::doc::cover;

/// The composited color of one pixel.
pub(super) fn pixel(layers: &[Layer<'_>], x: u32, y: u32) -> [f32; 4] {
    let mut state = Stack::EMPTY;
    fold(layers, x, y, &mut state);
    state.color
}

/// Where compositing a pixel stands after some layers: the color so far,
/// and the alpha and visibility of the layer the next clipped ones clip
/// to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stack {
    pub(super) color: [f32; 4],
    pub(super) base_alpha: f32,
    pub(super) base_visible: bool,
}

impl Stack {
    /// Before any layer.
    pub(super) const EMPTY: Self = Self {
        color: [0.0; 4],
        base_alpha: 1.0,
        base_visible: true,
    };
}

/// A correction layer over `color`: everything below, corrected and mixed
/// in by the layer's blend mode, as strongly as its opacity and masks say.
/// The alpha below stays as it is.
fn correct(color: &mut [f32; 4], correction: &Correction, layer: &Layer<'_>, strength: f32) {
    if !layer.style.visible || color[3] <= 0.0 || strength <= 0.0 {
        return;
    }
    let rgb = [color[0], color[1], color[2]];
    let fixed = layer.style.blend.mix(rgb, correction.apply(rgb));
    for channel in 0..3 {
        color[channel] += (fixed[channel] - color[channel]) * strength;
    }
}

/// How much the masks of the folders a layer passes through show at
/// `(x, y)`.
fn outer_cover(layer: &Layer<'_>, x: u32, y: u32) -> f32 {
    layer.outer.iter().fold(1.0, |shown, (mask, at)| {
        shown * cover(mask, i64::from(x) - at[0], i64::from(y) - at[1])
    })
}

/// How much a layer's own mask shows at `(x, y)` (seen through its
/// camera).
fn own_cover(layer: &Layer<'_>, x: u32, y: u32) -> f32 {
    layer.mask.map_or(1.0, |mask| {
        layer.seen(x, y).map_or(0.0, |(sx, sy)| {
            cover(
                mask,
                i64::from(sx) - layer.mask_offset[0],
                i64::from(sy) - layer.mask_offset[1],
            )
        })
    })
}

/// Lays `layers` over `state` at pixel `(x, y)`. A folder that is not
/// Through is composited on its own first, from nothing, and the result
/// laid over `state` as one layer.
pub(super) fn fold(layers: &[Layer<'_>], x: u32, y: u32, state: &mut Stack) {
    for layer in layers {
        if let Source::Correction(correction) = &layer.source {
            let strength = layer.style.opacity * own_cover(layer, x, y) * outer_cover(layer, x, y);
            correct(&mut state.color, correction, layer, strength);
            continue;
        }
        if layer.empty_at(x, y) {
            // What a clear pixel does: the layers clipped to this one
            // show nothing over it.
            if !layer.style.clip {
                state.base_visible = layer.style.visible;
                state.base_alpha = 0.0;
            }
            continue;
        }
        lay(layer, x, y, state, |members| {
            let mut inner = Stack::EMPTY;
            fold(members, x, y, &mut inner);
            inner.color
        });
    }
}

/// [`fold`] for the layers a tile's [`Pick`]s kept: the same steps for
/// each of them, the layers that show nothing in the tile passed over.
pub(super) fn fold_picked(layers: &[Layer<'_>], picks: &[Pick], x: u32, y: u32) -> [f32; 4] {
    let mut state = Stack::EMPTY;
    for pick in picks {
        let layer = &layers[pick.index];
        if let Source::Correction(correction) = &layer.source {
            let strength = layer.style.opacity * own_cover(layer, x, y) * outer_cover(layer, x, y);
            correct(&mut state.color, correction, layer, strength);
            continue;
        }
        lay(layer, x, y, &mut state, |members| {
            fold_picked(members, &pick.members, x, y)
        });
    }
    state.color
}

/// The base is already isolated. Interpolate its straight RGB toward
/// Multiply (or the light's own color, a Normal one) by the light's own
/// coverage only. Keep the base alpha for compositing the result over the
/// backdrop and for later clips.
#[inline]
pub(crate) fn shade(
    color: &mut [f32; 4],
    light: [f32; 4],
    blend: sue_model::BlendMode,
    opacity: f32,
) {
    let strength = light[3] * opacity;
    for channel in 0..3 {
        let mixed = if blend == sue_model::BlendMode::Normal {
            light[channel]
        } else {
            color[channel] * light[channel]
        };
        color[channel] += (mixed - color[channel]) * strength;
    }
}

/// One layer of [`fold`] that is neither a correction nor known to be
/// empty at `(x, y)`, laid over `state`; `group` composites a folder's
/// members.
#[inline]
pub(super) fn lay(
    layer: &Layer<'_>,
    x: u32,
    y: u32,
    state: &mut Stack,
    group: impl FnOnce(&[Layer<'_>]) -> [f32; 4],
) {
    if layer.shade {
        if layer.style.visible && state.color[3] > 0.0 {
            let light = unblended(layer, x, y, group);
            shade(
                &mut state.color,
                light,
                layer.style.blend,
                layer.effects.laid_opacity(layer.style.opacity),
            );
        }
    } else if let Some(source) = laid(layer, x, y, state, group) {
        state.color = layer.style.blend.composite(state.color, source);
    }
}

/// What [`lay`] lays of `layer` at `(x, y)`: its straight color with
/// every mask, effect, opacity and clipping applied, `None` when it shows
/// nothing at all (hidden, or clipped to a hidden layer). `state` takes
/// the layer as the base the next clipped layers clip to; its color is
/// left to the caller.
#[inline]
pub(super) fn laid(
    layer: &Layer<'_>,
    x: u32,
    y: u32,
    state: &mut Stack,
    group: impl FnOnce(&[Layer<'_>]) -> [f32; 4],
) -> Option<[f32; 4]> {
    if !layer.style.clip {
        state.base_visible = layer.style.visible;
    }
    if !layer.style.visible || (layer.style.clip && !state.base_visible) {
        if !layer.style.clip {
            state.base_alpha = 0.0;
        }
        return None;
    }
    let mut source = unblended(layer, x, y, group);
    source[3] *= layer.effects.laid_opacity(layer.style.opacity);
    if layer.style.clip {
        source[3] *= state.base_alpha;
    } else {
        state.base_alpha = source[3];
    }
    Some(source)
}

/// What [`laid`] lays of a shown `layer` at `(x, y)` before its opacity
/// and clipping: its straight color with every mask and effect applied.
/// It reads nothing under the layer, so the GPU can have it baked (see
/// `gpu.rs`).
#[inline]
pub(super) fn unblended(
    layer: &Layer<'_>,
    x: u32,
    y: u32,
    group: impl FnOnce(&[Layer<'_>]) -> [f32; 4],
) -> [f32; 4] {
    let mut source = match &layer.source {
        Source::Group(members) => group(members),
        _ => layer.sample(x, y),
    };
    source[3] *= own_cover(layer, x, y);
    if !layer.outer.is_empty() {
        source[3] *= outer_cover(layer, x, y);
    }
    if let Some((color, amount)) = layer.tint {
        for channel in 0..3 {
            source[channel] += (color[channel] - source[channel]) * amount;
        }
    }
    if let Some(lines) = &layer.lines {
        // Extract line: the layer as its lines, in black.
        source = [0.0, 0.0, 0.0, lines.at(x, y)];
    }
    if let (Some(rim), Some((_, darkness))) = (&layer.rim, layer.effects.watercolor)
        && source[3] > 0.0
    {
        // Watercolor edge: the paint darker where it stops.
        let near = rim.at(x, y);
        for channel in &mut source[..3] {
            *channel *= 1.0 - darkness * near * 0.85;
        }
    }
    if !layer.effects.is_plain() {
        source = layer.effects.apply(source, x, y);
    }
    if let (Some(edge), Some((_, rim))) = (&layer.edge, layer.effects.border) {
        // The border, under the layer.
        let cover = layer.effects.border_cover(edge.at(x, y));
        let alpha = source[3] + cover * (1.0 - source[3]);
        if alpha > 0.0 {
            for channel in 0..3 {
                source[channel] = (source[channel] * source[3]
                    + rim[channel] * cover * (1.0 - source[3]))
                    / alpha;
            }
        }
        source[3] = alpha;
    }
    source
}

/// A layer a tile composites, by its place among `layers`, and for a
/// folder composited on its own the members the tile composites. The
/// layers left out show nothing anywhere in the tile (see [`picks`]).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Pick {
    pub(super) index: usize,
    pub(super) members: Vec<Pick>,
}

/// The layers of `layers` that can show anything in the 64 pixel tile of
/// picture pixel `(x, y)`, bottom first. Left out are the layers [`fold`]
/// passes over at every pixel of the tile, or lays on with no alpha
/// (which changes nothing under any blending mode): a hidden layer, one
/// with no pixel in the tile, and a layer clipped to either. What is
/// kept composites to exactly what all of `layers` do.
pub(super) fn picks(layers: &[Layer<'_>], x: u32, y: u32) -> Vec<Pick> {
    select(layers, &|layer| layer.empty_at(x, y))
}

/// A single plan for a straight-alpha render of any rectangle. Visibility
/// and clipping are constant across it. An empty tile cannot rule out a
/// layer elsewhere in the rectangle.
pub(super) fn visible_picks(layers: &[Layer<'_>]) -> Vec<Pick> {
    select(layers, &|_| false)
}

/// The layers that can show anything where `empty` does not know that a
/// layer has nothing.
pub(super) fn select(layers: &[Layer<'_>], empty: &dyn Fn(&Layer<'_>) -> bool) -> Vec<Pick> {
    let mut out = Vec::new();
    // Whether the layer the next clipped ones clip to shows anything
    // here; clipped layers at the very bottom show as they are.
    let mut base = true;
    for (index, layer) in layers.iter().enumerate() {
        if matches!(layer.source, Source::Correction(_)) {
            if layer.style.visible {
                out.push(Pick {
                    index,
                    members: Vec::new(),
                });
            }
            continue;
        }
        let shows = layer.style.visible && !empty(layer);
        if !layer.style.clip {
            base = shows;
        }
        if !shows || !base {
            continue;
        }
        let members = match &layer.source {
            Source::Group(members) => select(members, empty),
            _ => Vec::new(),
        };
        out.push(Pick { index, members });
    }
    out
}

/// `true` when every layer `picks` keeps is plain (see [`Layer::plain`];
/// of a folder, its kept members).
pub(super) fn picks_plain(layers: &[Layer<'_>], picks: &[Pick]) -> bool {
    picks.iter().all(|pick| {
        let layer = &layers[pick.index];
        match &layer.source {
            Source::Group(members) => {
                layer.plain_but_members() && picks_plain(members, &pick.members)
            }
            _ => layer.plain(),
        }
    })
}

/// Whether `layer` is plain (see [`Layer::plain`]) but for a stroke held
/// still over it that can be laid on its rows (see
/// [`super::LiveStroke::lay_row`]).
fn plain_when_laid(layer: &Layer<'_>) -> bool {
    layer.live.as_ref().is_some_and(|live| live.lays_rows())
        && layer.plain_without_live()
        && matches!(&layer.source, Source::Raster { raster, .. }
            if raster.fine().is_none() && !raster.is_deep())
        && layer.mask.is_none_or(|mask| mask.fine().is_none())
}

/// [`picks_plain`], taking also a layer with a stroke held still over it.
pub(super) fn picks_laid(layers: &[Layer<'_>], picks: &[Pick]) -> bool {
    picks.iter().all(|pick| {
        let layer = &layers[pick.index];
        match &layer.source {
            Source::Group(members) => {
                layer.plain_but_members() && picks_laid(members, &pick.members)
            }
            _ => layer.plain() || plain_when_laid(layer),
        }
    })
}

/// [`pick_rows`] for picture pixels `x0..x1`, with the stroke being
/// painted laid on its layer's row (see [`picks_laid`]).
pub(super) fn pick_laid<'a>(
    layers: &'a [Layer<'_>],
    picks: &[Pick],
    y: u32,
    [x0, x1]: [u32; 2],
) -> Vec<RowSource<'a>> {
    picks
        .iter()
        .map(|pick| {
            let layer = &layers[pick.index];
            if let Source::Group(members) = &layer.source {
                return RowSource::Group(pick_laid(members, &pick.members, y, [x0, x1]));
            }
            let row = layer.row(y);
            let (Some(live), Source::Raster { raster, offset }) = (&layer.live, &layer.source)
            else {
                return row;
            };
            let RowSource::Pixels { bytes, left, mask } = row else {
                return row;
            };
            // The layer's own pixels of the span; past its edges there are
            // none to paint on.
            let from = i64::from(x0).max(left);
            let to = i64::from(x1).min(left + bytes.len() as i64 / 4);
            if from >= to {
                return row;
            }
            let at = |x: i64| (x - left) as usize * 4;
            // Where nothing was ever painted there is nothing to read.
            let row = (i64::from(y) - offset[1]) as u32;
            let blank =
                raster.is_blank_over([(from - left) as u32, row, (to - left) as u32, row + 1]);
            let mut own = if blank {
                vec![0; at(to) - at(from)]
            } else {
                bytes[at(from)..at(to)].to_vec()
            };
            live.lay_row(from - offset[0], i64::from(y) - offset[1], &mut own);
            RowSource::Laid {
                bytes: own,
                left: from,
                mask,
            }
        })
        .collect()
}

/// The layers `picks` keeps along picture row `y`, as [`Layer::row`]
/// gives each.
pub(super) fn pick_rows<'a>(layers: &'a [Layer<'_>], picks: &[Pick], y: u32) -> Vec<RowSource<'a>> {
    picks
        .iter()
        .map(|pick| {
            let layer = &layers[pick.index];
            match &layer.source {
                Source::Group(members) => RowSource::Group(pick_rows(members, &pick.members, y)),
                _ => layer.row(y),
            }
        })
        .collect()
}

/// Bytes to 0 to 1, as `f32::from(byte) / 255.0` gives them.
pub(super) fn unit(byte: u8) -> f32 {
    const TABLE: [f32; 256] = {
        let mut table = [0.0; 256];
        let mut byte = 0;
        while byte < 256 {
            table[byte] = byte as f32 / 255.0;
            byte += 1;
        }
        table
    };
    TABLE[byte as usize]
}

/// A byte and its fine part (see [`sue_core::split16`]) as 0 to 1: what
/// [`unit`] gives for a fine part of 0.
#[inline]
pub(super) fn unit16(byte: u8, fine: i8) -> f32 {
    f32::from(sue_core::join16(byte, fine)) / 65535.0
}

/// One row of a mask as the fast path reads it: its bytes, the picture x
/// of its first pixel, and the bytes a pixel takes (4 for `Rgba8`, whose
/// last byte is the cover; 1 for `Gray8`).
#[derive(Clone, Copy)]
pub(super) struct MaskRow<'a> {
    bytes: &'a [u8],
    left: i64,
    step: usize,
}

impl MaskRow<'_> {
    /// How much shows at picture x `x`.
    fn at(&self, x: u32) -> f32 {
        let mx = i64::from(x) - self.left;
        if mx >= 0 && (mx as usize) * self.step < self.bytes.len() {
            unit(self.bytes[mx as usize * self.step + self.step - 1])
        } else {
            0.0
        }
    }

    /// [`Self::at`] with the mask's fine part.
    fn at_deep(&self, x: u32, fine: Option<&[i8]>) -> f32 {
        let Some(fine) = fine else {
            return self.at(x);
        };
        let mx = i64::from(x) - self.left;
        if mx >= 0 && (mx as usize) * self.step < self.bytes.len() {
            let at = mx as usize * self.step + self.step - 1;
            unit16(self.bytes[at], fine[at])
        } else {
            0.0
        }
    }
}

/// A layer as the fast path reads it along one row: the row's pixels and
/// mask, found once instead of per pixel.
pub(super) enum RowSource<'a> {
    Paper([f32; 3]),
    Correction(&'a Correction),
    Pixels {
        /// The layer's row (empty when the row misses the layer).
        bytes: &'a [u8],
        /// The picture x of the row's first pixel.
        left: i64,
        mask: Option<MaskRow<'a>>,
    },
    /// [`Self::Pixels`] of a layer that keeps 16-bit samples, or whose
    /// mask does.
    Deep {
        /// The layer's row, and its fine part when it has one.
        bytes: &'a [u8],
        fine: Option<&'a [i8]>,
        left: i64,
        mask: Option<(MaskRow<'a>, Option<&'a [i8]>)>,
    },
    /// [`Self::Pixels`] of a part of the row, with the stroke being
    /// painted laid on it.
    Laid {
        bytes: Vec<u8>,
        left: i64,
        mask: Option<MaskRow<'a>>,
    },
    /// A folder composited on its own: its members' rows.
    Group(Vec<RowSource<'a>>),
}

/// The straight RGBA of picture pixel `x` in a row of 8-bit pixels that
/// starts at `left`; `None` when it is clear.
#[inline]
fn texel(bytes: &[u8], left: i64, mask: Option<&MaskRow<'_>>, x: u32) -> Option<[f32; 4]> {
    let lx = i64::from(x) - left;
    let mut source = if lx >= 0 && (lx as usize) * 4 < bytes.len() {
        let p = &bytes[lx as usize * 4..lx as usize * 4 + 4];
        if p[3] == 0 {
            return None;
        }
        [unit(p[0]), unit(p[1]), unit(p[2]), unit(p[3])]
    } else {
        [0.0; 4]
    };
    if let Some(mask) = mask {
        source[3] *= mask.at(x);
    }
    Some(source)
}

/// The straight RGBA of picture pixel `x` in a row of 16-bit samples that
/// starts at `left`; `None` when it is clear.
fn deep_texel(bytes: &[u8], fine: Option<&[i8]>, left: i64, x: u32) -> Option<[f32; 4]> {
    let at = usize::try_from(i64::from(x) - left).ok()? * 4;
    let p = bytes.get(at..at + 4)?;
    let fine = fine.map_or([0; 4], |fine| {
        [fine[at], fine[at + 1], fine[at + 2], fine[at + 3]]
    });
    (p[3] != 0 || fine[3] > 0).then(|| [0, 1, 2, 3].map(|c| unit16(p[c], fine[c])))
}

impl Layer<'_> {
    /// `true` for what the fast path handles: plain 8-bit pixels, paper, a
    /// correction or a folder of such layers, with no camera, tint,
    /// effect, border or folder mask, and a mask only on pixels.
    pub(super) fn plain(&self) -> bool {
        match &self.source {
            Source::Group(members) => self.plain_but_members() && members.iter().all(Layer::plain),
            _ => self.plain_but_members(),
        }
    }

    /// [`Self::plain`] without looking at a folder's members.
    pub(super) fn plain_but_members(&self) -> bool {
        self.live.is_none() && self.plain_without_live()
    }

    /// [`Self::plain_but_members`] but for a stroke being painted on it.
    fn plain_without_live(&self) -> bool {
        let source = match &self.source {
            Source::Paper(_) | Source::Correction(_) => self.mask.is_none(),
            Source::Raster { raster, .. } => {
                raster.format() == PixelFormat::Rgba8
                    && raster.bytes().is_some()
                    && self.mask.is_none_or(|mask| {
                        matches!(mask.format(), PixelFormat::Rgba8 | PixelFormat::Gray8)
                            && mask.bytes().is_some()
                    })
            }
            Source::Group(_) => self.mask.is_none(),
            // Drawn from their settings pixel by pixel.
            Source::Solid(_) | Source::Gradient(_) | Source::Material { .. } => false,
        };
        source
            && self.outer.is_empty()
            && self.warp.is_none()
            && self.tint.is_none()
            && self.effects.is_plain()
            && self.edge.is_none()
            && self.rim.is_none()
            && self.lines.is_none()
    }

    /// The layer along picture row `y`.
    pub(super) fn row(&self, y: u32) -> RowSource<'_> {
        match &self.source {
            Source::Paper(rgb) => RowSource::Paper(*rgb),
            Source::Correction(correction) => RowSource::Correction(correction),
            Source::Raster { raster, offset } => {
                let (bytes, left) = raster_row(raster, *offset, y);
                let mask = self.mask.map(|mask| {
                    let (bytes, left) = raster_row(mask, self.mask_offset, y);
                    MaskRow {
                        bytes,
                        left,
                        step: if mask.format() == PixelFormat::Gray8 {
                            1
                        } else {
                            4
                        },
                    }
                });
                let fine = raster.fine();
                let mask_fine = self.mask.and_then(RasterTile2D::fine);
                if fine.is_none() && mask_fine.is_none() {
                    return RowSource::Pixels { bytes, left, mask };
                }
                RowSource::Deep {
                    bytes,
                    fine: fine.map(|fine| fine_row(raster, fine, *offset, y)),
                    left,
                    mask: mask.map(|row| {
                        let fine = self.mask.zip(mask_fine);
                        (
                            row,
                            fine.map(|(mask, fine)| fine_row(mask, fine, self.mask_offset, y)),
                        )
                    }),
                }
            }
            Source::Group(members) => {
                RowSource::Group(members.iter().map(|member| member.row(y)).collect())
            }
            // Never plain (see `plain`): no row of their own to read.
            Source::Solid(_) | Source::Gradient(_) | Source::Material { .. } => RowSource::Pixels {
                bytes: &[],
                left: 0,
                mask: None,
            },
        }
    }
}

/// Row `y` of the picture in `raster` placed at `offset`: its pixels (empty
/// when the row misses it) and the picture x of the first.
fn raster_row(raster: &RasterTile2D, offset: [i64; 2], y: u32) -> (&[u8], i64) {
    // A row entirely to the left must not wrap its byte index back into
    // the image when the layer or mask offset is large.
    let ly = i64::from(y).saturating_sub(offset[1]);
    let bytes = raster.bytes().unwrap_or_default();
    if offset[0] <= -i64::from(raster.width()) || ly < 0 || ly >= i64::from(raster.height()) {
        return (&[], 0);
    }
    let stride = raster.width() as usize * raster.format().bytes_per_pixel();
    let start = ly as usize * stride;
    (
        bytes.get(start..start + stride).unwrap_or_default(),
        offset[0],
    )
}

/// The fine part of the row [`raster_row`] gives.
fn fine_row<'a>(raster: &RasterTile2D, fine: &'a [i8], offset: [i64; 2], y: u32) -> &'a [i8] {
    let ly = i64::from(y).saturating_sub(offset[1]);
    if offset[0] <= -i64::from(raster.width()) || ly < 0 || ly >= i64::from(raster.height()) {
        return &[];
    }
    let stride = raster.width() as usize * raster.format().channels();
    let start = ly as usize * stride;
    fine.get(start..start + stride).unwrap_or_default()
}

/// [`pixel`] for plain layers (see [`Layer::plain`]), reading each from
/// its row: the same steps and the same arithmetic, without looking up the
/// layer's format, size and mask for every pixel.
pub(super) fn pixel_plain(
    layers: &[Layer<'_>],
    rows: &[RowSource<'_>],
    x: u32,
    y: u32,
) -> [f32; 4] {
    let mut stack = Stack::EMPTY;
    fold_plain(layers, rows, x, y, &mut stack);
    stack.color
}

/// [`fold`] for plain layers (see [`Layer::plain`]), reading each from its
/// row, as [`pixel_plain`] does.
pub(super) fn fold_plain(
    layers: &[Layer<'_>],
    rows: &[RowSource<'_>],
    x: u32,
    y: u32,
    state: &mut Stack,
) {
    for (layer, row) in layers.iter().zip(rows) {
        if let RowSource::Correction(correction) = row {
            correct(&mut state.color, correction, layer, layer.style.opacity);
            continue;
        }
        if layer.empty_at(x, y) {
            // What a clear pixel does: the layers clipped to this one
            // show nothing over it.
            if !layer.style.clip {
                state.base_visible = layer.style.visible;
                state.base_alpha = 0.0;
            }
            continue;
        }
        lay_plain(layer, row, x, state, |members, rows| {
            let mut inner = Stack::EMPTY;
            fold_plain(members, rows, x, y, &mut inner);
            inner.color
        });
    }
}

/// [`fold_picked`] for plain layers, each read from its row (`rows`, one
/// for each of `picks`, see [`pick_rows`]).
pub(super) fn fold_plain_picked(
    layers: &[Layer<'_>],
    picks: &[Pick],
    rows: &[RowSource<'_>],
    x: u32,
) -> [f32; 4] {
    let mut state = Stack::EMPTY;
    for (pick, row) in picks.iter().zip(rows) {
        let layer = &layers[pick.index];
        if let RowSource::Correction(correction) = row {
            correct(&mut state.color, correction, layer, layer.style.opacity);
            continue;
        }
        lay_plain(layer, row, x, &mut state, |members, rows| {
            fold_plain_picked(members, &pick.members, rows, x)
        });
    }
    state.color
}

/// One layer of [`fold_plain`] that is neither a correction nor known to
/// be empty at `x`, laid over `state`; `group` composites a folder's
/// members from their rows.
#[inline]
fn lay_plain(
    layer: &Layer<'_>,
    row: &RowSource<'_>,
    x: u32,
    state: &mut Stack,
    group: impl FnOnce(&[Layer<'_>], &[RowSource<'_>]) -> [f32; 4],
) {
    if !layer.style.clip {
        state.base_visible = layer.style.visible;
    }
    if !layer.style.visible || (layer.style.clip && !state.base_visible) {
        if !layer.style.clip {
            state.base_alpha = 0.0;
        }
        return;
    }
    let mut source = match row {
        RowSource::Paper(rgb) => [rgb[0], rgb[1], rgb[2], 1.0],
        RowSource::Correction(_) => [0.0; 4],
        RowSource::Pixels { .. } | RowSource::Laid { .. } => {
            let source = match row {
                RowSource::Pixels { bytes, left, mask } => texel(bytes, *left, mask.as_ref(), x),
                RowSource::Laid { bytes, left, mask } => texel(bytes, *left, mask.as_ref(), x),
                _ => None,
            };
            let Some(source) = source else {
                // A clear pixel, as most of a drawing's are: its alpha
                // stays 0 through mask, opacity and clipping, and laying
                // it on changes nothing.
                if !layer.style.clip {
                    state.base_alpha = 0.0;
                }
                return;
            };
            source
        }
        RowSource::Deep {
            bytes,
            fine,
            left,
            mask,
        } => {
            let Some(mut source) = deep_texel(bytes, *fine, *left, x) else {
                if !layer.style.clip {
                    state.base_alpha = 0.0;
                }
                return;
            };
            if let Some((mask, fine)) = mask {
                source[3] *= mask.at_deep(x, *fine);
            }
            source
        }
        RowSource::Group(rows) => {
            let Source::Group(members) = &layer.source else {
                return;
            };
            group(members, rows)
        }
    };
    if layer.shade {
        if state.color[3] > 0.0 {
            shade(
                &mut state.color,
                source,
                layer.style.blend,
                layer.style.opacity,
            );
        }
        return;
    }
    source[3] *= layer.style.opacity;
    if layer.style.clip {
        source[3] *= state.base_alpha;
    } else {
        state.base_alpha = source[3];
    }
    state.color = layer.style.blend.composite(state.color, source);
}

/// `color` (straight RGBA) as the screen shows it at `(x, y)`: over the
/// checkerboard, opaque.
pub(super) fn shown(color: [f32; 4], x: u32, y: u32) -> [u8; 4] {
    let under = checker(x, y);
    let alpha = color[3];
    let mut out = [255; 4];
    for (slot, value) in out.iter_mut().zip(color).take(3) {
        *slot = to_byte(value * alpha + under * (1.0 - alpha));
    }
    out
}

/// Whether the `picks` of `layers` are only paper, fills and corrections
/// of them: every pixel shows the same.
pub(super) fn even(layers: &[Layer<'_>], picks: &[Pick]) -> bool {
    picks.iter().all(|pick| {
        let layer = &layers[pick.index];
        let source = match &layer.source {
            Source::Paper(_) | Source::Solid(_) | Source::Correction(_) => true,
            Source::Group(members) => even(members, &pick.members),
            _ => false,
        };
        source
            && layer.mask.is_none()
            && layer.outer.is_empty()
            && layer.live.is_none()
            && layer.effects.is_plain()
    })
}

/// What a tile that shows only paper, fills and corrections of them (the
/// `picks` of `layers`) shows, on the light and on the dark squares of
/// the checkerboard; `None` when anything in it may differ from pixel to
/// pixel.
pub(super) fn flat(layers: &[Layer<'_>], picks: &[Pick]) -> Option<[[u8; 4]; 2]> {
    if !even(layers, picks) {
        return None;
    }
    let color = fold_picked(layers, picks, 0, 0);
    Some([shown(color, 0, 0), shown(color, 8, 0)])
}

/// Composites pixels `x0..x1` of row `y` into `row` (the whole row of the
/// screen image), over the checkerboard.
pub(super) fn composite_span(layers: &[Layer<'_>], y: u32, x0: u32, x1: u32, row: &mut [u8]) {
    let plain = layers.iter().all(Layer::plain);
    let rows: Vec<RowSource<'_>> = if plain {
        layers.iter().map(|layer| layer.row(y)).collect()
    } else {
        Vec::new()
    };
    let span = &mut row[x0 as usize * 4..x1 as usize * 4];
    for (x, slot) in (x0..x1).zip(span.as_chunks_mut::<4>().0) {
        let color = if plain {
            pixel_plain(layers, &rows, x, y)
        } else {
            pixel(layers, x, y)
        };
        let under = checker(x, y);
        let alpha = color[3];
        for (channel, value) in slot.iter_mut().zip(color) {
            *channel = to_byte(value * alpha + under * (1.0 - alpha));
        }
        slot[3] = 255;
    }
}

/// Runs `work(y, row)` for each `stride`-long row of `buffer` (row `y0`
/// first), spread over the cores when the area is large.
pub(super) fn rows<T: Send>(
    buffer: &mut [T],
    stride: usize,
    y0: u32,
    pixels: usize,
    work: impl Fn(u32, &mut [T]) + Sync,
) {
    if stride == 0 {
        return;
    }
    let count = buffer.len() / stride;
    let threads = if pixels < 1 << 16 {
        1
    } else {
        workers_now().clamp(1, 32)
    };
    if threads <= 1 || count < 2 {
        for (index, row) in buffer.chunks_mut(stride).enumerate() {
            work(y0 + index as u32, row);
        }
        return;
    }
    let per = count.div_ceil(threads);
    std::thread::scope(|scope| {
        for (band, chunk) in buffer.chunks_mut(per * stride).enumerate() {
            let work = &work;
            scope.spawn(move || {
                for (index, row) in chunk.chunks_mut(stride).enumerate() {
                    work(y0 + (band * per + index) as u32, row);
                }
            });
        }
    });
}

/// The gray of the transparency checkerboard at a pixel.
pub(crate) fn checker(x: u32, y: u32) -> f32 {
    if ((x / 8) + (y / 8)).is_multiple_of(2) {
        1.0
    } else {
        0.8
    }
}

/// 0 to 1 to a byte, rounded to the nearest (without the library rounding,
/// slow in a pixel loop).
pub(super) fn to_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}
