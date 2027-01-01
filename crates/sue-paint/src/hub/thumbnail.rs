//! Card-sized pictures for Sue START. Prefer embedded previews, then a
//! sample of the painting. A background card should not flatten a book.

use std::path::Path;

use sue_core::{
    Arena, EntityId, JobContext, PixelFormat, Properties, RasterTile2D, ReversibleTransaction,
};
use sue_io::clip;
use sue_model::picture;
use sue_wm::files::thumbs::{PHOTO_PIXELS, SIDE, Thumb, ThumbnailInput, read_bytes, shrink};

pub(super) fn make(
    path: &Path,
    input: &mut dyn ThumbnailInput,
    side: u32,
    job: &JobContext,
) -> Option<Thumb> {
    if job.is_cancelled() {
        return None;
    }
    let side = side.clamp(1, SIDE);
    let mut head = [0; 8];
    input.read_exact(&mut head).ok()?;
    job.set_progress(0.2);
    if sue_core::SueFile::sniff(&head) {
        let arena = project(input, job)?;
        let id = arena
            .iter()
            .find(|(_, entity)| picture::is_picture(entity))?
            .1
            .id();
        return card(&arena, id, side, job);
    }
    if head.starts_with(b"8BPS") {
        let (raster, size) = sue_io::psd::merged_preview(input, side * 2, || job.is_cancelled())?;
        return Some(sized(&raster, side, size));
    }
    if clip::sniff(&head) {
        if let Some((saved, size)) = clip::canvas_preview(input, || job.is_cancelled())
            && let Some(thumb) = from_clip(saved, side, size)
        {
            return Some(thumb);
        }
        return clip_card(input, side, job);
    }
    let bytes = read_bytes(input, job)?;
    if sue_io::ase::sniff(&bytes) {
        return sprite(&bytes, side, job);
    }
    if !sue_io::picture_ops::thumbnail_fits(path, &bytes, PHOTO_PIXELS) || job.is_cancelled() {
        return None;
    }
    let raster = if let Ok(tile) = sue_io::picture_ops::read_picture(path, &bytes) {
        tile
    } else {
        if job.is_cancelled() || bytes.len() > 8 << 20 {
            return None;
        }
        let file = path.file_name()?.to_string_lossy();
        let bundle = sue_io::formats(sue_model::registry())
            .import(&bytes, &file, &Properties::new())
            .ok()?;
        bundle
            .entities
            .iter()
            .find_map(|entity| {
                entity
                    .component(sue_core::ComponentKind::RasterTile2D)?
                    .as_raster()
            })?
            .clone()
    };
    drop(bytes);
    job.set_progress(0.8);
    (!job.is_cancelled()).then(|| shrink(&raster, side))
}

fn sized(tile: &RasterTile2D, side: u32, source: [u32; 2]) -> Thumb {
    Thumb {
        source: Some(source),
        ..shrink(tile, side)
    }
}

/// Sue START has already tried THMB. The rest of the file can hold
/// kept source bytes, unrelated chunks or even a damaged preview.
fn project(mut input: &mut dyn ThumbnailInput, job: &JobContext) -> Option<Arena> {
    use sue_core::file::{ARENA, Directory, PIXELS};
    let index = sue_core::SueFile::scan(&mut input).ok()?;
    let mut file = sue_core::SueFile::new();
    let mut remaining = 32_u64 << 20;
    for tag in [ARENA, PIXELS] {
        if let Some(entry) = index.chunk(tag) {
            remaining = remaining.checked_sub(entry.len)?;
            if job.is_cancelled() {
                return None;
            }
            file.set(Directory::read(&mut input, entry).ok()?);
        }
    }
    if job.is_cancelled() {
        return None;
    }
    file.arena_with_pixel_limit(&sue_model::registry(), 96 << 20)
        .ok()
}

fn from_clip(saved: clip::ClipPicture, side: u32, size: [u32; 2]) -> Option<Thumb> {
    let tile =
        RasterTile2D::from_bytes(saved.width, saved.height, PixelFormat::Rgba8, saved.rgba).ok()?;
    Some(sized(&tile, side, size))
}

fn clip_card(input: &mut dyn ThumbnailInput, side: u32, job: &JobContext) -> Option<Thumb> {
    let mut doc = clip::read(&read_bytes(input, job)?).ok()?;
    let size = [doc.width, doc.height];
    if let Some(saved) = doc.preview.take()
        && let Some(thumb) = from_clip(saved, side, size)
    {
        return Some(thumb);
    }
    // A highly compressed blank bitmap can still expand to gigabytes.
    // Check the canvas, layer extents and masks before converting them.
    let mut remaining = PHOTO_PIXELS.checked_sub(u64::from(doc.width) * u64::from(doc.height))?;
    let mut layers: Vec<_> = doc.root.children.iter().collect();
    while let Some(layer) = layers.pop() {
        layers.extend(&layer.children);
        for bitmap in layer
            .pixels
            .iter()
            .chain(layer.mask.iter().map(|mask| &mask.bitmap))
        {
            if let Some([w, h]) = bitmap.size() {
                remaining = remaining.checked_sub(u64::from(w) * u64::from(h))?;
            }
        }
    }
    if job.is_cancelled() {
        return None;
    }
    let mut arena = Arena::new();
    let (mut edit, id, _) = crate::clip_io::new_picture(&doc, "", "").ok()?;
    drop(doc);
    edit.apply(&mut arena).ok()?;
    drop(edit);
    card(&arena, id, side, job)
}

/// The first frame of an Aseprite file.
fn sprite(bytes: &[u8], side: u32, job: &JobContext) -> Option<Thumb> {
    use sue_core::ReversibleTransaction;
    let word = |at: usize| {
        Some(u64::from(u16::from_le_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
        ])))
    };
    if word(8)? * word(10)? > PHOTO_PIXELS {
        return None;
    }
    let mut ase = sue_io::ase::read(bytes).ok()?;
    if job.is_cancelled() {
        return None;
    }
    // Nothing of the other frames is shown.
    ase.frames.truncate(1);
    let mut arena = Arena::new();
    let mut opened = crate::ase_io::open(&ase, "", "").ok()?;
    opened.edit.apply(&mut arena).ok()?;
    card(&arena, opened.picture, side, job)
}

fn card(arena: &Arena, id: EntityId, side: u32, job: &JobContext) -> Option<Thumb> {
    let size = picture::size(arena.get_by_id(id).ok()?)?;
    let options = crate::composite::RenderOptions {
        paper: true,
        drafts: false,
    };
    job.set_progress(0.7);
    if job.is_cancelled() {
        return None;
    }
    // Keep the full effects render for small pictures. Larger pages use
    // a double-size navigator sample, filtered down over white.
    let raster = if u64::from(size[0]) * u64::from(size[1]) <= 1024 * 1024 {
        crate::composite::flatten(arena, id, options)?
    } else {
        crate::composite::sampled(arena, id, side * 2, options, || job.is_cancelled())?
    };
    (!job.is_cancelled()).then(|| sized(&raster, side, size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::JobPool;

    fn render(bytes: Vec<u8>) -> Thumb {
        JobPool::inline()
            .spawn("card", move |job| {
                crate::hub::thumbnailer()
                    .make(Path::new("art"), &bytes, 32, job)
                    .ok_or_else(|| "missing preview".to_owned())
            })
            .wait()
            .unwrap()
    }

    #[test]
    fn clip_uses_the_saved_picture_without_touching_layer_chunks() {
        let mut doc = clip::ClipDocument::new(20, 12, 96.0);
        doc.root.children.push(clip::ClipLayer::raster(
            "Ink",
            0,
            0,
            clip::ClipBitmap::color(20, 12, &[37, 91, 12, 255].repeat(20 * 12)),
        ));
        let fallback = render(clip::write(&doc).unwrap());
        assert_eq!(fallback.size, [20, 12]);
        assert_eq!(&fallback.pixels[..4], &[37, 91, 12, 255]);
        doc.preview = Some(clip::ClipPicture {
            width: 5,
            height: 3,
            rgba: [28, 14, 114, 255].repeat(15),
        });
        let mut bytes = clip::write(&doc).unwrap();
        let at = bytes
            .windows(8)
            .position(|part| part == b"CHNKExta")
            .unwrap();
        bytes[at] = 0;
        assert!(clip::read(&bytes).is_err());
        let preview = render(bytes);
        assert_eq!(preview.source, Some([20, 12]));
        assert_eq!(preview.size, [5, 3]);
        assert_eq!(&preview.pixels[..4], &[28, 14, 114, 255]);
    }

    #[test]
    fn a_damaged_embedded_preview_does_not_hide_a_readable_project() {
        let mut arena = Arena::new();
        let (mut edit, picture) = crate::doc::create(&crate::doc::NewPicture {
            name: "Paper".to_owned(),
            width: 1600,
            height: 800,
            ..crate::doc::NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        let mut file = sue_core::SueFile::new();
        file.set_arena(&arena);
        file.set(sue_core::file::Chunk {
            tag: sue_core::file::THUMBNAIL,
            version: 1,
            payload: vec![0xab; 20],
        });
        let mut bytes = file.to_bytes();
        let directory = sue_core::SueFile::scan(&mut std::io::Cursor::new(&bytes)).unwrap();
        bytes[directory.chunk(sue_core::file::THUMBNAIL).unwrap().offset as usize] ^= 1;
        assert!(sue_core::SueFile::from_bytes(&bytes).is_err());
        let preview = render(bytes);
        assert_eq!(preview.size, [32, 16]);
        assert_eq!(preview.source, Some([1600, 800]));
        assert!(preview.pixels.iter().all(|channel| *channel == 255));
        let calls = std::cell::Cell::new(0);
        assert!(
            crate::composite::sampled(
                &arena,
                picture,
                32,
                crate::composite::RenderOptions::default(),
                || {
                    calls.set(calls.get() + 1);
                    calls.get() > 2
                }
            )
            .is_none()
        );
    }
}
