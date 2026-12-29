//! Prepare one local layer at a time. Groups retain only the compositing
//! state for this tile. Keyed filters read their complete native support
//! across tile edges and put the root opacity and outer masks back afterward.

use super::{Cache, EntityId, HashMap, Key, Layer, Pixels, Region, SIDE, Sample, Source, rows};

pub(super) fn neighbors(layers: &[Layer<'_>]) -> bool {
    layers.iter().any(|layer| {
        layer.style.visible
            && (layer.effects.needs_area()
                || matches!(&layer.source, Source::Group(members) if neighbors(members)))
    })
}

pub(super) fn draw(
    layers: &mut [Layer<'_>],
    region: Region,
    size: [u32; 2],
    fx: &HashMap<EntityId, Sample>,
    cache: &mut Cache,
) -> Pixels {
    let mut work = Work { size, fx, cache };
    work.compose(layers, region)
        .into_iter()
        .map(|state| state.color.map(rows::to_byte))
        .collect()
}

struct Work<'a> {
    size: [u32; 2],
    fx: &'a HashMap<EntityId, Sample>,
    cache: &'a mut Cache,
}

impl Work<'_> {
    fn compose(&mut self, layers: &mut [Layer<'_>], region: Region) -> Vec<rows::Stack> {
        let mut states = vec![rows::Stack::EMPTY; region.len()];
        for layer in layers {
            if !layer.style.visible || matches!(layer.source, Source::Correction(_)) {
                region.each(|x, y, i| {
                    rows::fold(std::slice::from_ref(layer), x, y, &mut states[i]);
                });
                continue;
            }
            if let Some(id) = layer.id
                && let Some(&filter) = self.fx.get(&id)
            {
                let output = self.filtered(layer, id, region, filter);
                let mut style = layer.style;
                style.opacity = layer.effects.laid_opacity(style.opacity);
                // As in the flat FX pass the filtered source has already
                // consumed its own mask, local motion and layer effects.
                let mut filtered = Layer::new(Source::Group(Vec::new()), style);
                filtered.outer = std::mem::take(&mut layer.outer);
                region.each(|x, y, i| {
                    rows::lay(&filtered, x, y, &mut states[i], |_| {
                        output[i].map(rows::unit)
                    });
                });
                layer.outer = filtered.outer;
            } else if let Source::Group(children) = &mut layer.source {
                let inner = self.compose(children, region);
                region.each(|x, y, i| {
                    rows::lay(layer, x, y, &mut states[i], |_| inner[i].color);
                });
            } else {
                prepared(layer, region, |leaf| {
                    region.each(|x, y, i| {
                        rows::fold(std::slice::from_ref(leaf), x, y, &mut states[i]);
                    });
                });
            }
        }
        states
    }

    fn filtered(
        &mut self,
        layer: &mut Layer<'_>,
        id: EntityId,
        region: Region,
        stack: Sample,
    ) -> Pixels {
        let (index, prior, filter) = stack.split_last();
        let (size, fx) = (self.size, self.fx);
        self.cache.tile(Key::Filter(id, index, region), |cache| {
            Work { size, fx, cache }.filter(layer, region, filter, prior.map(|fx| (id, fx)))
        })
    }

    fn filter(
        &mut self,
        layer: &mut Layer<'_>,
        region: Region,
        filter: Sample,
        prior: Option<(EntityId, Sample)>,
    ) -> Pixels {
        let [left, top, right, bottom] = region.0;
        let padding = filter.padding();
        let [w, h] = self.size;
        let l = left.saturating_sub(padding);
        let t = top.saturating_sub(padding);
        let r = (right + padding).min(w);
        let b = (bottom + padding).min(h);
        let padded = Region([l, t, r, b]);
        let mut input = vec![[0u8; 4]; padded.len()];
        let outer = std::mem::take(&mut layer.outer);
        // Align child tiles to the global grid. Adjacent filter windows
        // can then share completed children, even with different padding.
        for y in (t / SIDE * SIDE..b).step_by(SIDE as usize) {
            for x in (l / SIDE * SIDE..r).step_by(SIDE as usize) {
                let block = Region::at(x, y, self.size);
                if let Some((id, earlier)) = prior {
                    let source = self.filtered(layer, id, block, earlier);
                    block.each(|px, py, i| {
                        if px >= l && py >= t && px < r && py < b {
                            input[padded.index(px, py)] = source[i];
                        }
                    });
                    continue;
                }
                let mut read = |source: &Layer<'_>, child: &[rows::Stack]| {
                    block.each(|px, py, i| {
                        if px >= l && py >= t && px < r && py < b {
                            let color = rows::unblended(source, px, py, |_| child[i].color);
                            input[padded.index(px, py)] = color.map(rows::to_byte);
                        }
                    });
                };
                if let Source::Group(children) = &mut layer.source {
                    let inner = self.compose(children, block);
                    read(layer, &inner);
                } else {
                    prepared(layer, block, |leaf| read(leaf, &[]));
                }
            }
        }
        layer.outer = outer;
        crate::composite::one_worker(|| filter.apply(input.as_flattened_mut(), r - l, b - t));
        let mut output = Vec::with_capacity(region.len());
        region.each(|x, y, _| output.push(input[padded.index(x, y)]));
        output.into()
    }
}

fn prepared(layer: &mut Layer<'_>, region: Region, read: impl FnOnce(&Layer<'_>)) {
    // The property slider stops at 50 px. A malformed file must not turn a
    // single tile into an unbounded distance transform.
    if let Some((width, _)) = &mut layer.effects.border {
        *width = width.min(512.);
    }
    super::super::prepare(std::slice::from_mut(layer), region.0);
    read(layer);
    layer.edge = None;
    layer.lines = None;
    layer.rim = None;
}
