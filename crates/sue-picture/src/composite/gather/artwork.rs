//! The picture stack as a World plane. Keep the original rasters borrowed.
//! Only effects that read neighbors need an intermediate image. Evaluate
//! those in source coordinates, bounded across the whole shot.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use super::{Arena, EntityId, FrameView, Gathering, Layer, RenderOptions, Source, picture};
use crate::anim::motion::fx::Sample;
use crate::composite::rows;
use crate::three::world;
use sue_core::{PixelFormat, RasterTile2D};

mod bounds;
mod effects;

const SIDE: u32 = 64;
const TILES: usize = 8 * 1024 * 1024 / (4 * SIDE as usize * SIDE as usize);

/// One gathered drawing, with all masks, local movement and layer effects.
/// Its World blend mode is applied only after the plane meets other surfaces.
pub(crate) struct Artwork<'a> {
    root: EntityId,
    pub(crate) size: [u32; 2],
    content: Content<'a>,
}

enum Content<'a> {
    Direct(Vec<Layer<'a>>),
    Windows {
        layers: Mutex<Vec<Layer<'a>>>,
        fx: HashMap<EntityId, Sample>,
        cache: Arc<Mutex<Cache>>,
    },
}

impl<'a> Artwork<'a> {
    pub(crate) fn gather(
        arena: &'a Arena,
        picture: EntityId,
        camera: EntityId,
        view: Option<&FrameView>,
        drafts: bool,
    ) -> HashMap<EntityId, Arc<Self>> {
        let mut result = HashMap::new();
        let Ok(page) = arena.get_by_id(picture) else {
            return result;
        };
        let Some(size) = picture::size(page) else {
            return result;
        };
        let dpi = page.properties().f64(picture::DPI).unwrap_or(72.);
        let outside = crate::doc::folders_around(arena, camera);
        let members = world::members(arena, picture, camera);
        let cache = Arc::new(Mutex::new(Cache::default()));
        for (root, ids) in world::live_layers(arena, picture, &members) {
            let fx: HashMap<_, _> = ids
                .iter()
                .filter_map(|&id| Some((id, view?.effects_on(id)?)))
                .collect();
            let mut layers = super::stack(
                arena,
                ids,
                Gathering {
                    plane: Some(root),
                    outside: &outside,
                    deep: false,
                    options: RenderOptions {
                        paper: false,
                        drafts,
                    },
                    view,
                    dpi,
                },
            );
            // A Through root passes its masks and opacity to the children.
            // An isolated root or single drawing has its own composite row.
            for layer in &mut layers {
                if layer.id == Some(root) {
                    layer.style.blend = sue_model::BlendMode::Normal;
                    layer.style.clip = false;
                }
            }
            let content = if fx.is_empty() && !effects::neighbors(&layers) {
                Content::Direct(layers)
            } else {
                Content::Windows {
                    layers: Mutex::new(layers),
                    fx,
                    cache: Arc::clone(&cache),
                }
            };
            result.insert(
                root,
                Arc::new(Self {
                    root,
                    size,
                    content,
                }),
            );
        }
        result
    }

    // A plain full-size vector or text source already has exactly the
    // native texture. Reuse the raster sampler and sparse coverage grid.
    pub(crate) fn raster(&self) -> Option<&'a RasterTile2D> {
        let Content::Direct(layers) = &self.content else {
            return None;
        };
        let [layer] = layers.as_slice() else {
            return None;
        };
        let Source::Raster {
            raster: Cow::Borrowed(tile),
            offset: [0, 0],
        } = &layer.source
        else {
            return None;
        };
        (layer.id == Some(self.root)
            && layer.style.visible
            && layer.style.opacity == 1.
            && layer.effects.is_plain()
            && layer.mask.is_none()
            && layer.outer.is_empty()
            && layer.warp.is_none()
            && layer.bend.is_none()
            && layer.tint.is_none()
            && tile.format() == PixelFormat::Rgba8
            && [tile.width(), tile.height()] == self.size)
            .then_some(*tile)
    }

    pub(crate) fn texel(&self, x: i64, y: i64, local: &mut ArtworkSampler) -> [u8; 4] {
        if x < 0 || y < 0 || x >= i64::from(self.size[0]) || y >= i64::from(self.size[1]) {
            return [0; 4];
        }
        let (x, y) = (x as u32, y as u32);
        let (layers, fx, cache) = match &self.content {
            Content::Direct(layers) => return rows::pixel(layers, x, y).map(rows::to_byte),
            Content::Windows { layers, fx, cache } => (layers, fx, cache),
        };
        let region = Region::at(x, y, self.size);
        let key = Key::Plane(self.root, region);
        let index = region.index(x, y);
        if let Some((_, pixels)) = local.0.iter().rev().find(|(k, _)| *k == key) {
            return pixels[index];
        }
        // The cache also serializes effect scratch. No tile starts another
        // worker pool and the active memory does not grow per render worker.
        let mut cache = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let pixels = cache.tile(key, |cache| {
            let mut layers = layers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            effects::draw(&mut layers, region, self.size, fx, cache)
        });
        drop(cache);
        let color = pixels[index];
        if local.0.len() == 8 {
            local.0.pop_front();
        }
        local.0.push_back((key, pixels));
        color
    }
}

type Pixels = Arc<[[u8; 4]]>;

/// One per render band. Most rays read the same source tiles as their
/// neighbors, including both sides of a bilinear sampling boundary.
#[derive(Default)]
pub(crate) struct ArtworkSampler(VecDeque<(Key, Pixels)>);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Plane(EntityId, Region),
    Filter(EntityId, usize, Region),
}

#[derive(Default)]
struct Cache {
    tiles: HashMap<Key, Pixels>,
    order: VecDeque<Key>,
}

impl Cache {
    fn tile(&mut self, key: Key, build: impl FnOnce(&mut Self) -> Pixels) -> Pixels {
        if let Some(pixels) = self.tiles.get(&key) {
            return Arc::clone(pixels);
        }
        let pixels = build(self);
        if self.tiles.len() == TILES
            && let Some(old) = self.order.pop_front()
        {
            self.tiles.remove(&old);
        }
        self.order.push_back(key);
        self.tiles.insert(key, Arc::clone(&pixels));
        pixels
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Region([u32; 4]);

impl Region {
    fn at(x: u32, y: u32, [w, h]: [u32; 2]) -> Self {
        let left = x / SIDE * SIDE;
        let top = y / SIDE * SIDE;
        Self([left, top, (left + SIDE).min(w), (top + SIDE).min(h)])
    }

    fn index(self, x: u32, y: u32) -> usize {
        let [left, top, right, _] = self.0;
        ((y - top) * (right - left) + x - left) as usize
    }

    fn len(self) -> usize {
        let [left, top, right, bottom] = self.0;
        ((right - left) * (bottom - top)) as usize
    }

    fn each(self, mut visit: impl FnMut(u32, u32, usize)) {
        let [left, top, right, bottom] = self.0;
        for y in top..bottom {
            for x in left..right {
                visit(x, y, self.index(x, y));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::motion::{Ease, fx};
    use sue_core::{Entity, Time};

    #[test]
    fn effect_stage_windows_preserve_order_and_bound_the_widest_halo() {
        let mut draft = fx::Draft::default();
        let stages: [(fx::Kind, &[f64]); 4] = [
            (fx::Kind::Blur, &[64.]),
            (fx::Kind::Shadow, &[85., -128., 120., 64., 12., 23., 60.]),
            (fx::Kind::Color, &[32., -20., 4.]),
            (fx::Kind::Glow, &[60., 64., 20., 180., 255.]),
        ];
        for (kind, settings) in stages {
            let index = draft.add(kind, Time::ZERO);
            draft
                .stage_mut(index)
                .unwrap()
                .key(Time::ZERO, settings, Ease::Hold);
        }
        let full = draft.sample(Time::ZERO).unwrap();
        assert_eq!(full.padding(), 521);
        let mut previous = Some(full);
        let mut parts = Vec::new();
        while let Some(stack) = previous {
            let (index, earlier, last) = stack.split_last();
            assert_eq!(index, 3 - parts.len());
            assert!(SIDE + 2 * last.padding() <= 582);
            parts.push(last);
            previous = earlier;
        }
        let mut expected = vec![0_u8; 53 * 31 * 4];
        expected.as_chunks_mut::<4>().0[205..370].fill([200, 98, 40, 255]);
        let mut actual = expected.clone();
        full.apply(&mut expected, 53, 31);
        crate::composite::one_worker(|| {
            assert_eq!(crate::composite::workers(), 1);
            for stage in parts.into_iter().rev() {
                stage.apply(&mut actual, 53, 31);
            }
        });
        assert_eq!(expected, actual);
    }

    #[test]
    fn one_cache_limits_final_and_nested_tiles_together() {
        let mut cache = Cache::default();
        let id = Entity::empty("Sheet", sue_model::class::FOLDER).id();
        let key = |i: usize| {
            let x = (i % 100) as u32 * SIDE;
            let y = (i / 100) as u32 * SIDE;
            let region = Region::at(x, y, [6400, 6400]);
            if i.is_multiple_of(2) {
                Key::Plane(id, region)
            } else {
                Key::Filter(id, 0, region)
            }
        };
        let pixels: Pixels = vec![[250, 100, 40, 128]; (SIDE * SIDE) as usize].into();
        for i in 0..=TILES {
            cache.tile(key(i), |_| Arc::clone(&pixels));
        }
        assert_eq!(cache.tiles.len(), TILES);
        assert_eq!(cache.order.len(), TILES);
        assert!(!cache.tiles.contains_key(&key(0)));
        assert!(cache.tiles.contains_key(&key(TILES)));
        assert!(TILES * pixels.len() * 4 <= 8 * 1024 * 1024);
    }
}
