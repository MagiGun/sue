//! The small pictures of the Cut List. They are made on a worker, only
//! for the rows on screen, and kept until their page changes. That of a
//! cut in another file is the preview the file holds.

use std::collections::HashMap;

use sue_core::{Arena, EntityId, JobHandle, JobPool, PixelFormat, RasterTile2D};
use sue_platform::TextureUpload;

use crate::anim;
use crate::composite::{self, RenderOptions};
use crate::cuts::Elsewhere;

/// The longer side of a small picture, in pixels.
const SIDE: u32 = 128;
/// It is sampled this many times larger and averaged down, so that thin
/// lines are not lost between two samples.
const FINER: u32 = 4;

/// A page's small picture and the state of the page it shows.
struct Thumb {
    version: u64,
    tile: Option<RasterTile2D>,
}

/// What the worker hands back.
type Made = Vec<(EntityId, u64, Option<RasterTile2D>)>;

#[derive(Default)]
pub(super) struct Thumbs {
    kept: HashMap<EntityId, Thumb>,
    /// The state of each page asked for, and the revision of the project
    /// it was read at.
    seen: HashMap<EntityId, (u64, u64)>,
    pool: Option<JobPool>,
    job: Option<JobHandle<Made>>,
    /// The rows on screen without an up to date picture.
    wanted: Vec<(EntityId, u64)>,
    /// The same of the cuts in other files.
    files: Vec<(EntityId, Elsewhere)>,
}

impl std::fmt::Debug for Thumbs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Thumbs")
            .field("kept", &self.kept.len())
            .finish_non_exhaustive()
    }
}

impl Thumbs {
    /// Whether pictures are still being made.
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Takes in what the worker made.
    pub(super) fn poll(&mut self) {
        self.wanted.clear();
        self.files.clear();
        let Some(job) = &mut self.job else {
            return;
        };
        if let Some(made) = job.try_take() {
            self.job = None;
            for (page, version, tile) in made.unwrap_or_default() {
                self.kept.insert(page, Thumb { version, tile });
            }
        }
    }

    /// `page`'s picture, the last one made while a newer one is on its
    /// way. `still` holds the newer one back, during a stroke.
    pub(super) fn show(
        &mut self,
        arena: &Arena,
        page: EntityId,
        still: bool,
        textures: &mut dyn TextureUpload,
    ) -> Option<(egui::TextureId, [u32; 2])> {
        let kept = self.kept.get(&page);
        if !still || kept.is_none() {
            let now = arena.revision();
            let version = match self.seen.get(&page) {
                Some((at, version)) if *at == now => *version,
                _ => {
                    let version = version(arena, page);
                    self.seen.insert(page, (now, version));
                    version
                }
            };
            if kept.is_none_or(|thumb| thumb.version != version) {
                self.wanted.push((page, version));
            }
        }
        kept?.texture(page, textures)
    }

    /// The picture of the cut `cut` in `file`, as [`Self::show`].
    pub(super) fn show_file(
        &mut self,
        cut: EntityId,
        file: &Elsewhere,
        textures: &mut dyn TextureUpload,
    ) -> Option<(egui::TextureId, [u32; 2])> {
        let kept = self.kept.get(&cut);
        if kept.is_none_or(|thumb| thumb.version != file.state) {
            self.files.push((cut, file.clone()));
        }
        kept?.texture(cut, textures)
    }

    /// Sends the worker after the pictures the rows drawn asked for.
    pub(super) fn make(&mut self, arena: &Arena) {
        if self.job.is_some() || self.wanted.is_empty() && self.files.is_empty() {
            return;
        }
        let pool = self.pool.get_or_insert_with(|| JobPool::new(1));
        // Without a worker (a browser) they are made here, one a frame.
        let most = if pool.threads() == 0 { 1 } else { usize::MAX };
        let wanted: Vec<_> = self.wanted.drain(..).take(most).collect();
        let files = std::mem::take(&mut self.files);
        let arena = arena.clone();
        self.job = Some(pool.spawn("cuts", move |job| {
            let made = wanted.into_iter().map(|(page, version)| {
                let tile = draw(&arena, page, || job.is_cancelled());
                (page, version, tile)
            });
            let read = files.into_iter().map(|(cut, file)| {
                let tile = preview(&file).filter(|_| !job.is_cancelled());
                (cut, file.state, tile)
            });
            Ok(made.chain(read).collect())
        }));
    }
}

impl Thumb {
    fn texture(
        &self,
        cut: EntityId,
        textures: &mut dyn TextureUpload,
    ) -> Option<(egui::TextureId, [u32; 2])> {
        let tile = self.tile.as_ref()?;
        let size = [tile.width(), tile.height()];
        let key = crate::studio::texture_key(cut, 0x4355_5453);
        let texture = textures.texture(key, self.version, size, 4, tile.bytes()?, false)?;
        Some((texture, size))
    }
}

/// The preview `file` holds.
fn preview(file: &Elsewhere) -> Option<RasterTile2D> {
    let input = sue_platform::fs::open(&file.path).ok()?;
    let mut input = std::io::BufReader::new(input);
    let thumb = sue_wm::files::thumbs::preview_from(&mut input, SIDE)?;
    let [width, height] = thumb.size;
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, thumb.pixels).ok()
}

/// A number that changes with everything `page` shows.
fn version(arena: &Arena, page: EntityId) -> u64 {
    composite::signature(arena, page).iter().fold(
        0xcbf2_9ce4_8422_2325_u64,
        |hash, (id, revision)| {
            (hash ^ (id.to_u128() as u64) ^ revision).wrapping_mul(0x0100_0000_01b3)
        },
    )
}

/// The first frame played of `page`, or the page as it is without a
/// timeline.
fn draw(arena: &Arena, page: EntityId, cancelled: impl Fn() -> bool) -> Option<RasterTile2D> {
    let options = RenderOptions {
        paper: true,
        drafts: true,
    };
    let (first, _) = anim::setup::Settings::of(arena, page).range(anim::length(arena, page));
    let view = anim::frame_view(arena, page, first, None, Some(true));
    let side = SIDE * FINER;
    let large = composite::sampled_view(arena, page, side, options, view.as_ref(), cancelled)?;
    smaller(&large)
}

/// `tile` (straight RGBA) made [`FINER`] times smaller, each pixel the
/// mean of those under it.
fn smaller(tile: &RasterTile2D) -> Option<RasterTile2D> {
    let (width, height) = (tile.width(), tile.height());
    let from = tile.bytes()?;
    let [out_w, out_h] = [width, height].map(|side| side.div_ceil(FINER));
    let mut out = RasterTile2D::new(out_w, out_h, PixelFormat::Rgba8).ok()?;
    let to = out.bytes_mut()?;
    for (index, pixel) in to.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (index as u32 % out_w * FINER, index as u32 / out_w * FINER);
        let (mut sum, mut alpha, mut count) = ([0_u32; 3], 0_u32, 0_u32);
        for row in y..(y + FINER).min(height) {
            for column in x..(x + FINER).min(width) {
                let at = (row * width + column) as usize * 4;
                let cover = u32::from(from[at + 3]);
                for (sum, value) in sum.iter_mut().zip(&from[at..at + 3]) {
                    *sum += u32::from(*value) * cover;
                }
                alpha += cover;
                count += 1;
            }
        }
        for (value, sum) in pixel.iter_mut().zip(sum) {
            *value = (sum + alpha / 2).checked_div(alpha).unwrap_or(0) as u8;
        }
        pixel[3] = (alpha / count) as u8;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thin_line_is_grey_in_the_small_picture_and_not_lost() {
        let mut large = RasterTile2D::new(8, 4, PixelFormat::Rgba8).unwrap();
        let bytes = large.bytes_mut().unwrap();
        bytes.fill(255);
        for row in 0..4 {
            bytes[(row * 8 + 5) * 4..][..3].fill(0);
        }
        let small = smaller(&large).unwrap();
        assert_eq!((small.width(), small.height()), (2, 1));
        let bytes = small.bytes().unwrap();
        assert_eq!(bytes[..4], [255; 4]);
        assert_eq!(bytes[4..], [191, 191, 191, 255]);
    }
}
