//! An effect reads the transformed alpha and color of one layer or isolated
//! folder. Its neighbors, blend mode, clipping and opacity remain outside
//! that pass. Camera, GPU, CPU and export gathers all use these pixels.

use super::*;
use crate::anim::motion::fx::Sample;
use crate::composite::{rows, tiles};
use crate::depth::Depth;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

// A single recent result per source, bounded across the whole picture.
const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub(in crate::composite) struct Cache {
    held: HashMap<EntityId, Arc<Kept>>,
    bytes: usize,
}

#[derive(Debug)]
struct Kept {
    source: u64,
    fx: Sample,
    pixels: RasterTile2D,
}

struct Frame<'a> {
    arena: &'a Arena,
    /// In a picture of 16 bits a channel.
    deep: bool,
    size: [u32; 2],
    view: &'a FrameView,
    live: Option<&'a Arc<dyn LiveStroke>>,
}

impl Cache {
    pub(in crate::composite) fn bake(
        &mut self,
        arena: &Arena,
        picture: EntityId,
        view: &FrameView,
        layers: &mut [Layer<'_>],
        live: Option<&Arc<dyn LiveStroke>>,
        previous: &mut Self,
    ) {
        let Some(size) = arena.get_by_id(picture).ok().and_then(picture::size) else {
            return;
        };
        let frame = Frame {
            arena,
            deep: crate::depth::is_deep(arena, picture),
            size,
            view,
            live: live.filter(|ink| ink.projected_revision().is_none()),
        };
        self.visit(&frame, layers, previous);
    }

    fn visit(&mut self, frame: &Frame<'_>, layers: &mut [Layer<'_>], previous: &mut Self) {
        for layer in layers {
            let Some(id) = layer.id else {
                continue;
            };
            if !layer.style.visible
                || matches!(layer.source, Source::Paper(_) | Source::Correction(_))
            {
                continue;
            }
            if let Source::Group(children) = &mut layer.source {
                self.visit(frame, children, previous);
            } else if let Some(live) = frame.live.filter(|ink| ink.layer() == id) {
                layer.live = Some(Arc::clone(live));
            }
            let Some(fx) = frame.view.effects_on(id) else {
                continue;
            };
            // The filter sees the root's own mask and transformed pixels.
            // Its opacity, blend, clip and Through-parent masks are applied
            // afterward. Keep every child's style in the input signature.
            let outer = std::mem::take(&mut layer.outer);
            let mut style = layer.style;
            layer.style = LayerStyle {
                opacity: 1.,
                blend: sue_model::BlendMode::Normal,
                clip: false,
                ..style
            };
            let mut hasher = DefaultHasher::new();
            (frame.size, frame.deep).hash(&mut hasher);
            let cacheable = stamp(frame.arena, layer, &mut hasher);
            layer.style = style;
            let source = hasher.finish();
            let saved = previous
                .held
                .remove(&id)
                .filter(|old| cacheable && old.source == source && old.fx == fx);
            let result = if let Some(held) = saved {
                held
            } else if let Some(pixels) = render(layer, fx, frame.size, frame.deep) {
                Arc::new(Kept { source, fx, pixels })
            } else {
                layer.outer = outer;
                continue;
            };
            style.opacity = layer.effects.laid_opacity(style.opacity);
            style.offset = [0, 0];
            let image = Source::Raster {
                raster: Cow::Owned(result.pixels.clone()),
                offset: [0, 0],
            };
            *layer = Layer {
                id: Some(id),
                filtered: true,
                outer,
                ..Layer::new(image, style)
            };
            let bytes = result.pixels.bytes().map_or(0, <[u8]>::len);
            if cacheable && bytes <= LIMIT.saturating_sub(self.bytes) {
                self.bytes += bytes;
                self.held.insert(id, result);
            }
        }
    }
}

/// Include the rendered child pixels, camera transforms, animated opacity,
/// masks and active fill colors. Pending brush strokes do not have stable
/// tile revisions and may change within the same document revision.
fn stamp(arena: &Arena, layer: &Layer<'_>, hasher: &mut DefaultHasher) -> bool {
    if layer.live.is_some() {
        return false;
    }
    tiles::own_key(arena, layer).hash(hasher);
    if let Source::Group(children) = &layer.source {
        children.len().hash(hasher);
        return children.iter().all(|child| stamp(arena, child, hasher));
    }
    true
}

/// Filter at native resolution before any preview or output-frame crop.
/// For large images, bound the temporary floating-point buffers by
/// processing windows with the combined support of every stage.
fn render(layer: &mut Layer<'_>, fx: Sample, size: [u32; 2], deep: bool) -> Option<RasterTile2D> {
    let [w, h] = size;
    if deep {
        let samples = samples::<u16>(layer, fx, size)?;
        return RasterTile2D::from_samples16(w, h, PixelFormat::Rgba8, &samples).ok();
    }
    RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, samples::<u8>(layer, fx, size)?).ok()
}

fn samples<S: Depth>(layer: &mut Layer<'_>, fx: Sample, [w, h]: [u32; 2]) -> Option<Vec<S>> {
    let count = (w as usize).checked_mul(h as usize)?;
    if count == 0 {
        return None;
    }
    if count <= 2_100_000 {
        window(layer, fx, [0, 0, w, h])
    } else {
        tiled(layer, fx, [w, h], 1024)
    }
}

fn tiled<S: Depth>(
    layer: &mut Layer<'_>,
    fx: Sample,
    [w, h]: [u32; 2],
    step: u32,
) -> Option<Vec<S>> {
    let count = (w as usize).checked_mul(h as usize)?;
    let mut output = allocate(count)?;
    let padding = fx.padding();
    for y in (0..h).step_by(step as usize) {
        for x in (0..w).step_by(step as usize) {
            let end_x = x.saturating_add(step).min(w);
            let end_y = y.saturating_add(step).min(h);
            let left = x.saturating_sub(padding);
            let top = y.saturating_sub(padding);
            let right = end_x.saturating_add(padding).min(w);
            let bottom = end_y.saturating_add(padding).min(h);
            let region = window(layer, fx, [left, top, right, bottom])?;
            let stride = (right - left) as usize * 4;
            let span = (end_x - x) as usize * 4;
            for row in y..end_y {
                let from = (row - top) as usize * stride + (x - left) as usize * 4;
                let to = (row as usize * w as usize + x as usize) * 4;
                output[to..to + span].copy_from_slice(&region[from..from + span]);
            }
        }
    }
    Some(output)
}

fn allocate<S: Depth>(pixels: usize) -> Option<Vec<S>> {
    let samples = pixels.checked_mul(4)?;
    let mut data = Vec::new();
    data.try_reserve_exact(samples).ok()?;
    data.resize(samples, S::ZERO);
    Some(data)
}

fn window<S: Depth>(layer: &mut Layer<'_>, fx: Sample, rect: [u32; 4]) -> Option<Vec<S>> {
    let [left, top, right, bottom] = rect;
    let (w, h) = (right - left, bottom - top);
    let count = (w as usize).checked_mul(h as usize)?;
    let mut pixels = allocate::<S>(count)?;
    prepare(std::slice::from_mut(layer), rect);
    rows::rows(&mut pixels, w as usize * 4, top, count, |y, row| {
        for (x, rgba) in (left..right).zip(row.as_chunks_mut::<4>().0) {
            *rgba = rows::unblended(layer, x, y, |children| rows::pixel(children, x, y))
                .map(|value| S::near(value.clamp(0.0, 1.0) * 255.0));
        }
    });
    fx.apply(&mut pixels, w, h);
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::motion::{
        Ease,
        fx::{Draft, Kind},
    };
    use sue_core::Time;

    #[test]
    fn a_shifted_blur_reads_across_working_tiles_in_both_directions() {
        let (w, h) = (139_u32, 93_u32);
        let mut original = vec![0; (w * h * 4) as usize];
        for y in 28..35 {
            original.as_chunks_mut::<4>().0[y * 139 + 26..y * 139 + 33].fill([250, 180, 30, 255]);
        }
        let raster = RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, original).unwrap();
        let mut layer = Layer::new(
            Source::Raster {
                raster: Cow::Borrowed(&raster),
                offset: [0, 0],
            },
            LayerStyle::default(),
        );
        let mut draft = Draft::default();
        draft.add(Kind::Shadow, Time::ZERO);
        draft
            .stage_mut(0)
            .unwrap()
            .key(Time::ZERO, &[100., 42., -9., 2., 2., 4., 64.], Ease::Hold);
        draft.add(Kind::Blur, Time::ZERO);
        let fx = draft.sample(Time::ZERO).unwrap();
        let expected = window(&mut layer, fx, [0, 0, w, h]).unwrap();
        let pieces: Vec<u8> = tiled(&mut layer, fx, [w, h], 32).unwrap();
        assert!(pieces[(22 * 139 + 71) * 4 + 3] > 0);
        for (a, b) in pieces
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected.as_chunks::<4>().0)
        {
            assert!(a[3].abs_diff(b[3]) <= 1);
            if a[3] > 1 {
                assert!(a.iter().zip(b).all(|(l, r)| l.abs_diff(*r) <= 1));
            }
        }
    }
}
