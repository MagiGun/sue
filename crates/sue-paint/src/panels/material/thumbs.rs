//! The materials' pictures in the palette, drawn beside the interface: a
//! figure or a room takes a moment each, and a folder shows dozens.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use egui::Context;
use sue_core::{JobHandle, JobPool, PixelFormat, RasterTile2D};

use crate::materials::{Material, Placement};

/// Half the computer at most: people draw on meanwhile.
fn pool() -> &'static JobPool {
    static POOL: OnceLock<JobPool> = OnceLock::new();
    POOL.get_or_init(|| JobPool::new((sue_core::cores().saturating_sub(1) / 2).clamp(1, 4)))
}

/// The pictures there are, and the ones still being drawn, by the hash of
/// their material and size.
#[derive(Default)]
pub(crate) struct Thumbs {
    ready: HashMap<u64, Vec<u8>>,
    waiting: HashMap<u64, JobHandle<Vec<u8>>>,
}

impl std::fmt::Debug for Thumbs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Thumbs")
            .field("ready", &self.ready.len())
            .field("waiting", &self.waiting.len())
            .finish()
    }
}

impl Thumbs {
    /// The picture of `material` as RGBA, `side` pixels square, once it is
    /// drawn; asking for it has it drawn.
    pub(super) fn get(
        &mut self,
        key: u64,
        material: &Material,
        side: u32,
        ctx: &Context,
    ) -> Option<&Vec<u8>> {
        if !self.ready.contains_key(&key) {
            let mut job = self.waiting.remove(&key).unwrap_or_else(|| {
                let material = material.clone();
                pool().spawn("material-thumbnail", move |_| Ok(draw(&material, side)))
            });
            // A test or a picture of Sue has it in this very frame.
            while crate::studio::later::hurried() && !job.finishes_within(Duration::from_secs(1)) {}
            if let Some(done) = job.try_take() {
                let blank = || vec![255; (side * side * 4) as usize];
                self.ready.insert(key, done.unwrap_or_else(|_| blank()));
            } else {
                self.waiting.insert(key, job);
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
        self.ready.get(&key)
    }
}

/// `material`'s picture, `side` square, over white.
pub(super) fn draw(material: &Material, side: u32) -> Vec<u8> {
    let picture = |times: u32| crate::materials::picture(material, [side * times; 2], [0; 3]);
    let tile = match material.placement {
        Placement::Cover | Placement::Layers => picture(1),
        // What stands by itself fills the picture, however little of the
        // canvas it takes.
        Placement::Fit => picture(2).map(|tile| alone(tile, side)),
        // Drawn larger and brought down: the lines have a width in pixels
        // and are found between neighbors, so at the size of a thumbnail
        // they would black out a room.
        Placement::Pose | Placement::Model => picture(4).map(|tile| alone(tile, side)),
    };
    // A page or a picture keeps its own shape.
    let tile = tile.and_then(|tile| crate::doc::fitted(&tile, [side; 2]));
    let mut out = vec![255_u8; (side * side * 4) as usize];
    if let Some(bytes) = tile.as_ref().and_then(RasterTile2D::bytes) {
        for (into, from) in out.chunks_mut(4).zip(bytes.chunks(4)) {
            let alpha = u32::from(from[3]);
            for channel in 0..3 {
                into[channel] =
                    ((u32::from(from[channel]) * alpha + 255 * (255 - alpha)) / 255) as u8;
            }
        }
    }
    out
}

/// `tile` cut to what it covers, with a little room round it for a picture
/// `side` large; as it is when it covers all of itself.
fn alone(tile: RasterTile2D, side: u32) -> RasterTile2D {
    let Some((_, [w, h], pixels)) = crate::materials::cut(&tile) else {
        return tile;
    };
    if [w, h] == [tile.width(), tile.height()] {
        return tile;
    }
    // As much room as makes a sixteenth of the picture on each side.
    let room = (w.max(h) / 14).max(w.max(h).div_ceil(side.max(1)));
    let size = [w + room * 2, h + room * 2];
    let mut out = vec![0_u8; (size[0] * size[1] * 4) as usize];
    let row = (w * 4) as usize;
    for (index, from) in pixels.chunks_exact(row).enumerate() {
        let at = (((index as u32 + room) * size[0] + room) * 4) as usize;
        out[at..at + row].copy_from_slice(from);
    }
    RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, out).unwrap_or(tile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::materials::{BACKGROUND, MaterialKinds, POSE, TEMPLATE};

    /// How bright each pixel is.
    fn grays(material: &Material, side: u32) -> Vec<u8> {
        let pixels = draw(material, side);
        assert_eq!(pixels.len(), (side * side * 4) as usize);
        pixels.chunks(4).map(|pixel| pixel[0]).collect()
    }

    #[test]
    fn a_thumbnail_shows_its_material() {
        const SIDE: u32 = 60;
        let all = MaterialKinds::builtin().scan(None);
        let first = |kind: &str| {
            all.iter()
                .find(|one| one.kind == kind)
                .expect("there is one")
        };
        // A page stands upright: the lines at its sides run straight down,
        // one pixel below the other.
        let page = grays(first(TEMPLATE), SIDE);
        let row = |y: u32| &page[(y * SIDE) as usize..((y + 1) * SIDE) as usize];
        assert!(row(SIDE / 2).iter().any(|gray| *gray < 128), "its sides");
        for y in SIDE / 3..SIDE / 2 {
            assert_eq!(row(y), row(SIDE / 2), "row {y}");
        }
        // Looked into, a room is no black square.
        let room = grays(first(BACKGROUND), SIDE);
        let dark = room.iter().filter(|gray| **gray < 40).count();
        assert!(dark * 6 < room.len(), "{dark} of {}", room.len());
        // A figure takes the height there is.
        let pose = grays(first(POSE), SIDE);
        let tall = pose
            .chunks(SIDE as usize)
            .filter(|row| row.iter().any(|gray| *gray < 230))
            .count();
        assert!(tall * 10 > SIDE as usize * 8, "{tall} of {SIDE}");
    }
}
