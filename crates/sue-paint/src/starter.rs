//! Editable examples for catalog clients. Each preview and its separate named
//! layers come from the same drawing. Opening creates a new canvas with
//! no recent entry or save path.

mod evening;
mod painting;

use sue_core::{EntityId, PixelFormat, RasterTile2D};
use sue_wm::{AppletContext, StartSample, files::Thumb};

use crate::{doc, studio::SuePaint};

/// The first entry is the default. Queries only translate the titles.
/// No preview or editable layer is allocated until requested.
pub(super) struct Example {
    key: &'static str,
    title: fn() -> String,
    preview: fn() -> Option<Thumb>,
    create: fn(String) -> Result<(doc::Edit, EntityId), String>,
}

pub(super) static EXAMPLES: [Example; 2] = [
    Example {
        key: "sample.evening",
        title: || tr!("starter-evening"),
        preview: || EVENING.preview(),
        create: |title| EVENING.painting(title),
    },
    Example {
        key: "sample.sailing",
        title: || tr!("starter-crossing"),
        preview: || SAILING.preview(),
        create: |title| SAILING.painting(title),
    },
];

pub(super) fn example(key: &str) -> Option<&'static Example> {
    EXAMPLES.iter().find(|item| item.key == key)
}

impl Example {
    pub(super) fn sample(&self) -> StartSample {
        StartSample {
            key: self.key,
            title: (self.title)(),
            preview: self.preview,
        }
    }

    pub(super) fn open(&self, paint: &mut SuePaint, cx: &mut AppletContext<'_>) -> bool {
        match (self.create)((self.title)()) {
            Ok((edit, picture)) => {
                if !SuePaint::apply(cx, edit) {
                    return false;
                }
                paint.activate_new_drawing(&cx.world.arena, picture);
                true
            }
            Err(error) => {
                cx.fail(error);
                false
            }
        }
    }
}

/// Keep the plate count and layer names in agreement at compile time.
struct Drawing<P, const N: usize> {
    size: [u32; 2],
    cover: [u32; 2],
    new: fn([u32; 2]) -> Option<P>,
    pixels: fn(P) -> Vec<u8>,
    plates: [fn(&mut P); N],
    names: fn() -> [String; N],
}

const EVENING: Drawing<evening::Print, 8> = Drawing {
    size: evening::SIZE,
    cover: evening::PREVIEW,
    new: evening::Print::new,
    pixels: evening::Print::pixels,
    plates: evening::PLATES,
    names: || {
        [
            tr!("starter-evening-sky"),
            tr!("starter-evening-harbor"),
            tr!("starter-evening-platform"),
            tr!("starter-evening-hair"),
            tr!("starter-evening-skin"),
            tr!("starter-evening-eyes"),
            tr!("starter-evening-coat"),
            tr!("starter-evening-fringe"),
        ]
    },
};

const SAILING: Drawing<painting::Print, 5> = Drawing {
    size: painting::SIZE,
    cover: painting::PREVIEW,
    new: painting::Print::new,
    pixels: painting::Print::pixels,
    plates: painting::PLATES,
    names: || {
        [
            tr!("starter-sunset"),
            tr!("starter-mountains"),
            tr!("starter-water"),
            tr!("starter-shore"),
            tr!("starter-sailboat"),
        ]
    },
};

impl<P, const N: usize> Drawing<P, N> {
    fn preview(&self) -> Option<Thumb> {
        let mut drawing = (self.new)(self.cover)?;
        for ink in self.plates {
            ink(&mut drawing);
        }
        Some(Thumb {
            size: self.cover,
            pixels: (self.pixels)(drawing),
            source: Some(self.size),
        })
    }

    fn painting(&self, name: String) -> Result<(doc::Edit, EntityId), String> {
        let [width, height] = self.size;
        let mut layers = Vec::with_capacity(N);
        for (title, plate) in (self.names)().into_iter().zip(self.plates) {
            let mut sheet = (self.new)(self.size).ok_or_else(|| tr!("starter-memory"))?;
            plate(&mut sheet);
            let tile =
                RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, (self.pixels)(sheet))
                    .map_err(|error| error.to_string())?;
            layers.push((title, tile));
        }
        doc::create_with_layers(
            &doc::NewPicture {
                name,
                width,
                height,
                paper: None,
                ..doc::NewPicture::default()
            },
            layers,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composite::{RenderOptions, flatten};
    use sue_core::{Arena, ReversibleTransaction};
    use sue_wm::SueApplet;

    fn painting() -> Result<(doc::Edit, EntityId), String> {
        let item = example("sample.sailing").unwrap();
        (item.create)((item.title)())
    }

    #[test]
    fn starter_list_and_legacy_default_agree_and_only_registered_keys_open() {
        let paint = SuePaint::default();
        let offered = paint.start_samples();
        assert_eq!(
            offered.iter().map(|item| item.key).collect::<Vec<_>>(),
            ["sample.evening", "sample.sailing"]
        );
        assert_eq!(paint.start_sample().unwrap().key, offered[0].key);
        assert_eq!(offered[0].title, tr!("starter-evening"));
        assert_eq!(offered[1].title, tr!("starter-crossing"));
        for other in ["", "world", "animation", "sample", "sample.other", "custom"] {
            assert!(example(other).is_none());
        }
    }

    #[test]
    fn evening_starter_has_all_eight_editable_layers_in_the_artist_order() {
        let item = example("sample.evening").unwrap();
        let sample = item.sample();
        let cover = (sample.preview)().unwrap();
        assert_eq!(cover.source, Some(evening::SIZE));
        assert_eq!(cover.size, evening::PREVIEW);
        assert_eq!(
            cover.pixels.len(),
            (cover.size[0] * cover.size[1] * 4) as usize
        );
        let (mut edit, id) = (item.create)(sample.title.clone()).unwrap();
        let mut arena = Arena::new();
        edit.apply(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(id).unwrap().name(), sample.title);
        let layers = doc::layers(&arena, id);
        assert_eq!(layers.len(), 8);
        for (layer, name) in layers.iter().zip((EVENING.names)()) {
            assert_eq!(layer.name, name);
            let tile = doc::raster(&arena, layer.id).unwrap();
            assert_eq!([tile.width(), tile.height()], evening::SIZE);
            assert!(
                tile.bytes()
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] > 0)
            );
        }
        compare_cover(&arena, id, &cover);
        edit.revert(&mut arena).unwrap();
        assert!(arena.get_by_id(id).is_err());
        assert!(layers.iter().all(|l| arena.get_by_id(l.id).is_err()));
    }

    #[test]
    fn starter_has_separate_plates_and_undo_removes_only_its_own_copy() {
        let mut arena = Arena::new();
        let (mut first, kept) = painting().unwrap();
        first.apply(&mut arena).unwrap();
        let (mut second, id) = painting().unwrap();
        second.apply(&mut arena).unwrap();
        assert_ne!(kept, id);
        let layers = doc::layers(&arena, id);
        assert_eq!(layers.len(), 5);
        assert_eq!(layers[4].name, tr!("starter-sailboat"));
        assert!(
            layers
                .iter()
                .all(|layer| doc::raster(&arena, layer.id).is_some())
        );
        let sample = example("sample.sailing").unwrap().sample();
        let cover = (sample.preview)().unwrap();
        assert_eq!(cover.source, Some(painting::SIZE));
        compare_cover(&arena, id, &cover);
        second.revert(&mut arena).unwrap();
        assert!(arena.get_by_id(id).is_err());
        assert_eq!(doc::layers(&arena, kept).len(), 5);
        assert!(layers.iter().all(|l| arena.get_by_id(l.id).is_err()));
    }

    fn compare_cover(arena: &Arena, id: EntityId, cover: &Thumb) {
        let tile = flatten(
            arena,
            id,
            RenderOptions {
                paper: false,
                drafts: false,
            },
        )
        .unwrap();
        let [width, height] = [tile.width(), tile.height()];
        assert_eq!(cover.source, Some([width, height]));
        let [w, h] = cover.size;
        let rgba = tile.bytes().unwrap();
        let mut deviation = 0_u64;
        for (index, pixel) in cover
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .step_by(59)
        {
            assert_eq!(pixel[3], 255);
            let x = index as u32 % w * width / w;
            let y = index as u32 / w * height / h;
            let off = ((y * width + x) * 4) as usize;
            for i in 0..3 {
                deviation += u64::from(pixel[i].abs_diff(rgba[off + i]));
            }
        }
        let mean = deviation as f64 / (f64::from(w * h) * 3. / 59.);
        assert!(mean < 8., "average channel deviation {mean}");
    }

    #[test]
    fn starter_rejects_mismatched_plates_before_inserting_a_canvas() {
        let spec = doc::NewPicture {
            width: 4,
            height: 3,
            ..Default::default()
        };
        for (w, kind) in [(5, PixelFormat::Rgba8), (4, PixelFormat::RgbaF32)] {
            let tile = RasterTile2D::blank(w, 3, kind).unwrap();
            assert!(doc::create_with_layers(&spec, vec![("Sun".into(), tile)]).is_err());
        }
    }

    #[test]
    #[ignore = "writes the full-size starter art to a fresh SUE_START_ART file"]
    fn starter_art_sheet() {
        let path = std::env::var_os("SUE_START_ART").unwrap();
        let mut arena = Arena::new();
        let (mut edit, picture) = painting().unwrap();
        edit.apply(&mut arena).unwrap();
        let tile = flatten(
            &arena,
            picture,
            RenderOptions {
                paper: false,
                drafts: false,
            },
        )
        .unwrap();
        let bytes = sue_io::encode_png(&tile).unwrap();
        use std::io::Write;
        std::fs::File::create_new(path)
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    }
}
