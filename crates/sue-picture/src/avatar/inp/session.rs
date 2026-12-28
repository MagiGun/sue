//! Player-specific options. Each part keeps its original mesh and UVs.
//! Smaller textures reduce the player's GPU upload without resizing art.
use super::super::{Rig, Studio, build, skin::Texture};

/// Settings for exporting an Inochi Session puppet.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Largest side of each texture in pixels. Zero preserves the source.
    pub texture_edge: u32,
    /// Add expressions that can be performed over live tracking.
    pub live_expressions: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            texture_edge: 0,
            live_expressions: true,
        }
    }
}

/// Actual decoded art, excluding the 256 px preview and player mipmaps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Textures {
    /// Number of parts that use a smaller texture.
    pub reduced: usize,
    /// Longest side of the largest resulting texture.
    pub longest: u32,
    /// Sum of the individual cropped texture areas, in pixels.
    pub pixels: u64,
}

impl Options {
    /// Dimensions of a particular cropped part on the player's GPU.
    pub(super) fn size(self, source: [u32; 2]) -> [u32; 2] {
        if self.texture_edge == 0 {
            source
        } else {
            build::fit(source, self.texture_edge)
        }
    }

    /// Exact player clip names, in the same order as the Session panel.
    #[must_use]
    pub fn clips(self, rig: &Rig) -> Vec<String> {
        super::clips::names(Session { rig, options: self })
    }

    /// Count the extra expression clips that can run during live speech.
    #[must_use]
    pub fn live_count(self, rig: &Rig) -> usize {
        if !self.live_expressions {
            return 0;
        }
        rig.expressions
            .iter()
            .filter(|(_, pose)| super::clips::live_pose(*pose).is_some())
            .count()
    }

    /// Estimate actual texture memory without encoding any of the artwork.
    #[must_use]
    pub fn textures(self, studio: &Studio) -> Textures {
        let mut result = Textures::default();
        for image in &studio.textures {
            let [w, h] = self.size(image.size);
            result.reduced += usize::from([w, h] != image.size);
            result.longest = result.longest.max(w.max(h));
            result.pixels += u64::from(w) * u64::from(h);
        }
        result
    }

    pub(super) fn png(self, image: &Texture, scratch: &mut Vec<u8>) -> Result<Vec<u8>, String> {
        let size = self.size(image.size);
        if size == image.size {
            scratch.clear();
            scratch.extend_from_slice(&image.rgba);
            super::premultiplied(size, scratch)
        } else {
            // The shared filter weights paint by alpha. Only convert to
            // the player's premultiplied convention after filtering.
            let mut resized = crate::doc::resize_rgba(&image.rgba, image.size, size);
            super::premultiplied(size, &mut resized)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Session<'a> {
    pub rig: &'a Rig,
    pub options: Options,
}
