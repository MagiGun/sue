//! Cut each referenced drawing out once. The on-screen rig reuses the
//! textures during playback and while moving vertices and pivots.
use super::{
    Channel, Pose, Rig, Setup,
    model::{Parameter, Part, Puppet},
    motion,
    skin::{self, Texture},
};
use crate::{composite, doc};
use std::collections::HashMap;
use sue_core::{Arena, EntityId};
use sue_model::{
    BlendMode,
    picture::{self, LayerStyle},
};

const MAX_PIXELS: u64 = 16 * 1024 * 1024;
pub(super) const MAX_CROPS: u64 = 32 * 1024 * 1024;

/// One visible mesh. Coordinates are in source picture pixels.
pub struct PartInfo {
    /// Corresponding drawing layer.
    pub layer: EntityId,
    /// Bounds of the texture, exclusive at the far edges.
    pub bounds: [u32; 4],
    /// Pivot after applying any manual override.
    pub pivot: [f32; 2],
    /// Layer or folder blend mode cannot be represented by all players.
    pub normal_only: bool,
}

/// Cached texture and mesh data for a single source picture.
pub struct Studio {
    pub(super) puppet: Puppet,
    pub(super) textures: Vec<Texture>,
    info: Vec<PartInfo>,
    empty: Vec<EntityId>,
    head: [f32; 4],
    source: EntityId,
    revision: u64,
}

fn area([w, h]: [u32; 2]) -> u64 {
    u64::from(w) * u64::from(h)
}
pub(super) fn fit([w, h]: [u32; 2], edge: u32) -> [u32; 2] {
    let longest = w.max(h);
    if longest <= edge {
        return [w, h];
    }
    [w, h].map(|n| {
        ((u64::from(n) * u64::from(edge) + u64::from(longest / 2)) / u64::from(longest)).max(1)
            as u32
    })
}

// No full-frame intermediate buffer on ordinary RGBA8 drawings. Include a
// clear texel on each side for bilinear sampling around an ink silhouette.
fn visible(bytes: &[u8], [w, h]: [u32; 2]) -> Option<[u32; 4]> {
    let mut bounds = [w, h, 0, 0];
    for (y, row) in bytes.chunks_exact(w as usize * 4).enumerate() {
        let mut pixels = row.as_chunks::<4>().0.iter();
        let Some(a) = pixels.position(|p| p[3] > 0) else {
            continue;
        };
        let b = pixels
            .rev()
            .position(|p| p[3] > 0)
            .map_or(a + 1, |n| w as usize - n);
        bounds[0] = bounds[0].min(a as u32);
        bounds[1] = bounds[1].min(y as u32);
        bounds[2] = bounds[2].max(b as u32);
        bounds[3] = y as u32 + 1;
    }
    let [l, t, r, b] = bounds;
    (r > l).then(|| {
        [
            l.saturating_sub(1),
            t.saturating_sub(1),
            (r + 1).min(w),
            (b + 1).min(h),
        ]
    })
}

fn cut(bytes: &[u8], w: u32, [l, t, r, b]: [u32; 4], budget: &mut u64) -> Result<Texture, String> {
    let size = [r - l, b - t];
    *budget = budget
        .checked_sub(area(size))
        .ok_or_else(|| tr!("avatar-budget"))?;
    let mut rgba = Vec::with_capacity(area(size) as usize * 4);
    let stride = (r - l) as usize * 4;
    for y in t..b {
        let start = (y * w + l) as usize * 4;
        rgba.extend_from_slice(&bytes[start..start + stride]);
    }
    Ok(Texture::new(size, rgba))
}

fn parameter(channel: Channel) -> Parameter {
    Parameter {
        id: channel.id().to_owned(),
        name: channel.export_name().to_owned(),
        axis: channel.axis().to_vec(),
        default: 0.,
    }
}

fn part_style(arena: &Arena, layer: EntityId) -> (f32, bool) {
    let mut opacity = 1.;
    let mut non_normal = false;
    for id in std::iter::once(layer).chain(doc::folders_around(arena, layer)) {
        if let Ok(entity) = arena.get_by_id(id) {
            let style = LayerStyle::of(entity);
            opacity *= style.opacity;
            non_normal |= !matches!(style.blend, BlendMode::Normal | BlendMode::Through);
        }
    }
    (opacity.clamp(0., 1.), non_normal)
}

impl Studio {
    /// Capture the selected raster layers, including hidden alternatives.
    ///
    /// # Errors
    /// Reports invalid or oversized rigs, missing pixels and empty sources.
    pub fn capture(arena: &Arena, picture: EntityId, rig: &Rig) -> Result<Self, String> {
        rig.check(arena, picture)?;
        let page = arena
            .get_by_id(picture)
            .map_err(|_| tr!("avatar-picture"))?;
        let size = picture::size(page).ok_or_else(|| tr!("avatar-picture"))?;
        if size.contains(&0) || area(size) > MAX_PIXELS || size.iter().any(|n| *n > 8192) {
            return Err(tr!("avatar-size"));
        }
        let mut puppet = Puppet {
            name: page.name().to_owned(),
            size,
            parameters: Channel::ALL.map(parameter).into(),
            parts: Vec::new(),
        };
        let mut info = Vec::new();
        let mut textures = Vec::new();
        let mut empty = Vec::new();
        let mut budget = MAX_CROPS;
        let mut sources = HashMap::new();
        // Several unpainted layers can share the exact same backing store.
        // Check that allocation for alpha only once during this capture.
        let mut blank_tiles: Vec<&[u8]> = Vec::new();
        let mut setups = Vec::new();
        for part in rig.order() {
            let layer = part.layer;
            let entity = arena.get_by_id(layer).map_err(|_| tr!("avatar-stale"))?;
            let bytes = composite::FrameView::avatar_pixels(arena, page, layer)
                .ok_or_else(|| tr!("avatar-stale"))?;
            let shared = match &bytes {
                std::borrow::Cow::Borrowed(slice) => Some(*slice),
                std::borrow::Cow::Owned(_) => None,
            };
            if shared.is_some_and(|data| blank_tiles.iter().any(|tile| std::ptr::eq(*tile, data))) {
                empty.push(layer);
                continue;
            }
            let Some(bounds) = visible(&bytes, size) else {
                if let Some(data) = shared {
                    blank_tiles.push(data);
                }
                empty.push(layer);
                continue;
            };
            let clip_to = if let Some(base) = part.clip {
                Some(*sources.get(&base).ok_or_else(|| tr!("avatar-clip-empty"))?)
            } else {
                None
            };
            let (opacity, normal_only) = part_style(arena, layer);
            let tex = cut(&bytes, size[0], bounds, &mut budget)?;
            sources.insert(layer, info.len());
            textures.push(tex);
            info.push(PartInfo {
                layer,
                bounds,
                pivot: [0.; 2],
                normal_only,
            });
            puppet.parts.push(Part {
                name: entity.name().to_owned(),
                clip_to,
                opacity,
                png: Vec::new(),
                vertices: Vec::new(),
                uvs: Vec::new(),
                triangles: Vec::new(),
                bindings: Vec::new(),
            });
            setups.push(part);
        }
        if info.is_empty() {
            return Err(tr!("avatar-empty"));
        }
        let mut studio = Self {
            puppet,
            textures,
            info,
            empty,
            head: [0.; 4],
            source: picture,
            revision: arena.revision(),
        };
        studio.meshes(&setups, rig.head);
        Ok(studio)
    }
    fn meshes(&mut self, setups: &[&Setup], head: Option<[f32; 4]>) {
        let face = motion::Face::new(self.size(), head, &self.info, setups);
        self.head = face.head;
        for ((info, part), setup) in self.info.iter_mut().zip(&mut self.puppet.parts).zip(setups) {
            info.pivot = face.bind(setup, info.bounds, part);
        }
    }
    /// Rebuild the meshes after an editable parameter target, role, pivot or
    /// head outline changes. Returns false if textures must be captured again.
    #[must_use]
    pub fn rebind(&mut self, arena: &Arena, picture: EntityId, rig: &Rig) -> bool {
        if picture != self.source
            || arena.revision() != self.revision
            || rig.check(arena, picture).is_err()
        {
            return false;
        }
        let mut setups = Vec::new();
        let mut blank = Vec::new();
        for part in rig.order() {
            if self.empty.contains(&part.layer) {
                blank.push(part.layer);
            } else {
                setups.push(part);
            }
        }
        if blank != self.empty || setups.len() != self.info.len() {
            return false;
        }
        for (index, part) in setups.iter().enumerate() {
            if self.info[index].layer != part.layer
                || self.puppet.parts[index].clip_to.map(|i| self.info[i].layer) != part.clip
            {
                return false;
            }
        }
        self.meshes(&setups, rig.head);
        true
    }
    /// Retained bytes for the pixel, reduced texture, compressed image and mesh buffers.
    /// Callers can drop large caches after an operation.
    #[must_use]
    pub fn buffer_bytes(&self) -> usize {
        fn bytes<T>(buf: &Vec<T>) -> usize {
            buf.capacity() * std::mem::size_of::<T>()
        }
        let mut total = bytes(&self.textures)
            + self
                .textures
                .iter()
                .map(Texture::buffer_bytes)
                .sum::<usize>();
        for part in &self.puppet.parts {
            total += part.png.capacity()
                + bytes(&part.vertices)
                + bytes(&part.uvs)
                + bytes(&part.triangles)
                + bytes(&part.bindings);
            for binding in &part.bindings {
                total += bytes(&binding.forms);
                for form in &binding.forms {
                    total += bytes(&form.deltas);
                }
            }
        }
        total
    }
    /// Dimensions of the picture used by the rig.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.puppet.size
    }
    /// Render dimensions with a common longest edge. Never scales up.
    #[must_use]
    pub fn fitted(&self, edge: u32) -> [u32; 2] {
        fit(self.size(), edge.max(1))
    }
    /// Meshes in draw order, back to front.
    #[must_use]
    pub fn parts(&self) -> &[PartInfo] {
        &self.info
    }
    /// Suggest iris masks for matching painted eyes. A candidate must
    /// overlap, lie behind the iris and accept clipping without nesting.
    /// Existing assignments, even unusual ones, belong to the artist.
    #[must_use]
    pub fn eye_clips(&self, rig: &Rig) -> Vec<(EntityId, EntityId)> {
        use super::Role;
        let mut suggestions = Vec::new();
        for (i, item) in self.info.iter().enumerate() {
            let Some(iris) = rig.part(item.layer) else {
                continue;
            };
            let needed = match iris.role {
                Role::IrisL => Role::EyeL,
                Role::IrisR => Role::EyeR,
                _ => continue,
            };
            if iris.clip.is_some() || self.puppet.parts.iter().any(|p| p.clip_to == Some(i)) {
                continue;
            }
            let [l, t, r, b] = item.bounds;
            let center = [(l + r) / 2, (t + b) / 2];
            if let Some(base) = self.info[..i].iter().rev().find(|candidate| {
                let [left, top, right, bottom] = candidate.bounds;
                (left..right).contains(&center[0])
                    && (top..bottom).contains(&center[1])
                    && rig
                        .part(candidate.layer)
                        .is_some_and(|p| p.role == needed && p.clip.is_none())
            }) {
                suggestions.push((item.layer, base.layer));
            }
        }
        suggestions
    }
    /// The head rectangle as [left, top, right, bottom] in pixels.
    #[must_use]
    pub fn head(&self) -> [f32; 4] {
        self.head
    }
    /// Skipped layers with no visible pixels.
    #[must_use]
    pub fn empty(&self) -> &[EntityId] {
        &self.empty
    }
    /// Get the mesh and parameter bindings without encoding the textures.
    #[must_use]
    pub fn mesh(&self, i: usize) -> Option<&Part> {
        self.puppet.parts.get(i)
    }
    /// Vertices in picture coordinates and alpha after deformation.
    #[must_use]
    pub fn posed(&self, i: usize, pose: Pose) -> Option<(Vec<[f32; 2]>, f32)> {
        Some(skin::pose_part(self.mesh(i)?, pose))
    }
    /// Preview this pose on transparency. Returns straight RGBA bytes.
    ///
    /// # Errors
    /// Returns an error on invalid dimensions or when out of texture budget.
    pub fn render(&self, pose: Pose, size: [u32; 2]) -> Result<Vec<u8>, String> {
        skin::render(&self.puppet, &self.textures, pose, size)
    }
    /// Encode textures only for players that need them. Reuse them on repeat export.
    ///
    /// # Errors
    /// Reports a PNG encoding failure.
    pub fn encoded(&mut self) -> Result<&Puppet, String> {
        for (part, tex) in self.puppet.parts.iter_mut().zip(&self.textures) {
            if part.png.is_empty() {
                part.png = sue_io::encode_png_rgba(tex.size[0], tex.size[1], &tex.rgba)?;
            }
        }
        Ok(&self.puppet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn padded_transparent_crop_includes_the_only_pixel_and_rightmost_pixel() {
        let mut bytes = [0; 7 * 3 * 4];
        bytes[(7 + 4) * 4 + 3] = 1;
        assert_eq!(visible(&bytes, [7, 3]), Some([3, 0, 6, 3]));
        bytes[(7 + 6) * 4 + 3] = 1;
        assert_eq!(visible(&bytes, [7, 3]), Some([3, 0, 7, 3]));
        bytes[3] = 255;
        assert_eq!(visible(&bytes, [7, 3]), Some([0, 0, 7, 3]));
        assert_eq!(visible(&[0; 7 * 3 * 4], [7, 3]), None);
    }
}
