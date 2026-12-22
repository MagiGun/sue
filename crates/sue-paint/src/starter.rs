//! The editable example in Sue START. Its preview and its five named
//! layers come from the same drawing. No recent entry or save path is
//! attached to the new canvas.

mod painting;

use painting::{PLATES, PREVIEW, Print, SIZE};
use sue_core::{EntityId, PixelFormat, RasterTile2D};
use sue_wm::{AppletContext, StartSample, files::Thumb};

use crate::{doc, studio::SuePaint};

pub(super) const KEY: &str = "sample.sailing";

pub(super) fn sample() -> StartSample {
    StartSample {
        key: KEY,
        title: tr!("starter-crossing"),
        preview,
    }
}

fn preview() -> Option<Thumb> {
    let mut drawing = Print::new(PREVIEW)?;
    for ink in PLATES {
        ink(&mut drawing);
    }
    Some(Thumb {
        size: PREVIEW,
        pixels: drawing.pixels(),
        source: Some(SIZE),
    })
}

fn painting() -> Result<(doc::Edit, EntityId), String> {
    let [width, height] = SIZE;
    let names = [
        tr!("starter-sunset"),
        tr!("starter-mountains"),
        tr!("starter-water"),
        tr!("starter-shore"),
        tr!("starter-sailboat"),
    ];
    let mut layers = Vec::with_capacity(PLATES.len());
    for (name, plate) in names.into_iter().zip(PLATES) {
        let mut sheet = Print::new(SIZE).ok_or_else(|| tr!("starter-memory"))?;
        plate(&mut sheet);
        let tile = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, sheet.pixels())
            .map_err(|error| error.to_string())?;
        layers.push((name, tile));
    }
    doc::create_with_layers(
        &doc::NewPicture {
            name: sample().title,
            width,
            height,
            paper: None,
            ..doc::NewPicture::default()
        },
        layers,
    )
}

pub(super) fn open(paint: &mut SuePaint, cx: &mut AppletContext<'_>) -> bool {
    match painting() {
        Ok((edit, picture)) => {
            if !SuePaint::apply(cx, edit) {
                return false;
            }
            paint.activate(&cx.world.arena, picture);
            true
        }
        Err(error) => {
            cx.fail(error);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composite::{RenderOptions, flatten};
    use sue_core::{Arena, ReversibleTransaction};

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
        let tile = flatten(
            &arena,
            id,
            RenderOptions {
                paper: false,
                drafts: false,
            },
        )
        .unwrap();
        let cover = preview().unwrap();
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
            let x = index as u32 % w * SIZE[0] / w;
            let y = index as u32 / w * SIZE[1] / h;
            let off = ((y * SIZE[0] + x) * 4) as usize;
            for i in 0..3 {
                deviation += u64::from(pixel[i].abs_diff(rgba[off + i]));
            }
        }
        let mean = deviation as f64 / (f64::from(w * h) * 3. / 59.);
        assert!(mean < 8., "average channel deviation {mean}");
        second.revert(&mut arena).unwrap();
        assert!(arena.get_by_id(id).is_err());
        assert!(doc::layers(&arena, kept).len() == 5);
        assert!(layers.iter().all(|l| arena.get_by_id(l.id).is_err()));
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
