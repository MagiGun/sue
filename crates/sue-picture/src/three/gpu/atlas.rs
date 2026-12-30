//! The preview has a single R32Float table. Imported meshes have no
//! raised hand relief, so they can use it for repeating material images.
//! An integer up to 24 bits is exactly representable by one f32.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::three::Texture;

const SIDE: u32 = 2048;
const LIMIT: u64 = SIDE as u64 * SIDE as u64;

pub(super) struct Atlas {
    pub size: [u32; 2],
    pub pixels: Arc<Vec<f32>>,
    pub maps: Vec<[f32; 4]>,
}

struct Cached {
    sources: Vec<Weak<Texture>>,
    atlas: Arc<Atlas>,
}

impl Atlas {
    /// Retain only the last conversion. Camera and lighting drags, pose
    /// changes, and tweaks to a factor all reuse the same packed images.
    pub fn of(textures: &[Arc<Texture>]) -> Option<Arc<Self>> {
        static LAST: Mutex<Option<Cached>> = Mutex::new(None);
        if textures.is_empty() || textures.len() > super::PARAMS - super::AXES {
            return None;
        }
        let sources: Vec<_> = textures.iter().map(Arc::downgrade).collect();
        if let Some(last) = LAST.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
            && last.sources.len() == sources.len()
            && last.sources.iter().zip(&sources).all(|(a, b)| a.ptr_eq(b))
        {
            return Some(last.atlas.clone());
        }
        for texture in textures {
            let [w, h] = texture.size;
            if w == 0 || h == 0 || u64::from(w) * u64::from(h) > (texture.rgba.len() / 4) as u64 {
                return None;
            }
        }
        // Few pictures have clear parts. How clear is kept apart, so the
        // colors of the others take no more room.
        let clear: Vec<usize> = (0..textures.len())
            .filter(|&i| {
                textures[i]
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] < 255)
            })
            .collect();
        // Fit even sets of several large maps in one bounded upload.
        let count = |step| {
            textures
                .iter()
                .chain(clear.iter().map(|&i| &textures[i]))
                .map(|t| {
                    let [w, h] = t.size.map(|v| u64::from(v.div_ceil(step)));
                    w * h
                })
                .sum::<u64>()
        };
        let mut step = 1;
        while count(step) > LIMIT {
            step *= 2;
        }
        let n = count(step) as u32;
        let width = n.min(SIDE);
        let height = n.div_ceil(width);
        let mut pixels = Vec::with_capacity((width * height) as usize);
        let mut maps = Vec::with_capacity(textures.len());
        let mut pack = |texture: &Texture, value: fn(&[u8]) -> f32| {
            let start = pixels.len() as f32;
            let [w, h] = texture.size.map(|v| v.div_ceil(step));
            for y in 0..h {
                for x in 0..w {
                    let scaled = |p: u32, size: u32| (f64::from(p) + 0.5) * f64::from(size);
                    let col = (scaled(x, texture.size[0]) / f64::from(w)) as usize;
                    let row = (scaled(y, texture.size[1]) / f64::from(h)) as usize;
                    let at = (row * texture.size[0] as usize + col) * 4;
                    pixels.push(value(&texture.rgba[at..at + 4]));
                }
            }
            [start, w as f32, h as f32, 0.]
        };
        for texture in textures {
            maps.push(pack(texture, |p| {
                u32::from_le_bytes([p[0], p[1], p[2], 0]) as f32
            }));
        }
        // Behind all the colors, so where one starts is never zero.
        for &i in &clear {
            maps[i][3] = pack(&textures[i], |p| f32::from(p[3]) / 255.)[0];
        }
        pixels.resize((width * height) as usize, 0.);
        let atlas = Arc::new(Self {
            size: [width, height],
            pixels: Arc::new(pixels),
            maps,
        });
        *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(Cached {
            sources,
            atlas: atlas.clone(),
        });
        Some(atlas)
    }

    /// Three six-bit, one-based map indices. Zero means no texture.
    pub fn indices(&self, base: u32, metal_rough: u32, occlusion: u32) -> u32 {
        let id = |i: u32| {
            if (i as usize) < self.maps.len() {
                i + 1
            } else {
                0
            }
        };
        id(base) | (id(metal_rough) << 6) | (id(occlusion) << 12)
    }
}
