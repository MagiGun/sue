//! Crisp parts against the ordinary compositor: a picture as many times
//! as large, its vector lines painted that large and everything else with
//! every pixel that much wider, composites to the very same pixels.

use std::sync::Arc;

use sue_brush::input::Device;
use sue_brush::math::chance;
use sue_core::{Arena, Color, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction as _};
use sue_model::Response;
use sue_model::picture;

use super::super::{Compositor, FrameView, RenderOptions, render};
use super::*;
use crate::brush::engine::line_brush;
use crate::brush::{Finish, SAME, Sample, Tip};
use crate::doc::{self, NewPicture};
use crate::effects;
use crate::vector::{EngineLine, Line, PenPart, relined};

const SIZE: [u32; 2] = [150, 110];

/// A pen line through `points`, 40 samples between each two.
fn line(points: &[[f32; 2]], size: f32, color: [f32; 3]) -> Line {
    let brush = Arc::new(line_brush(
        &Tip {
            size,
            ..Tip::default()
        },
        None,
    ));
    let samples: Vec<Sample> = points
        .windows(2)
        .flat_map(|pair| {
            (0..40).map(|step| {
                let t = step as f32 / 40.0;
                [0, 1].map(|axis| pair[0][axis] + (pair[1][axis] - pair[0][axis]) * t)
            })
        })
        .map(|at| Sample {
            at,
            pressure: 0.8,
            speed: 0.0,
            tilt: 0.0,
            lean: [0.0; 2],
            width: 1.0,
            alpha: 1.0,
        })
        .collect();
    let pen = (0..samples.len())
        .map(|at| PenPart {
            time: at as f32 * 0.004,
            pressure: Some(0.8),
            tilt: None,
            twist: None,
        })
        .collect();
    Line {
        samples,
        tip: Tip::default(),
        colors: [color, [1.0; 3]],
        finish: Finish::default(),
        copies: vec![SAME],
        marks: Vec::new(),
        engine: Some(EngineLine {
            engine: sue_brush::replay::ENGINE,
            seed: 7,
            brush_hash: brush.hash(),
            brush: Some(brush),
            device: Device::Pen,
            scale: 1.0,
            curve: Response::LINEAR,
            pen,
        }),
    }
}

/// The lines of vector layer `which`.
fn ink(which: usize) -> Vec<Line> {
    let at = which as f32 * 9.0;
    vec![
        line(
            &[[8.0, 12.0 + at], [120.0, 88.0 - at], [140.0, 20.0 + at]],
            5.0 + which as f32 * 3.0,
            [
                [0.05, 0.05, 0.1],
                [0.8, 0.3, 0.1],
                [0.1, 0.5, 0.3],
                [0.9, 0.8, 0.2],
            ][which % 4],
        ),
        line(
            &[[20.0 + at, 100.0], [70.0, 10.0 + at]],
            2.0,
            [0.2, 0.1, 0.6],
        ),
    ]
}

/// Pixels of every color and paint, `scale` wide each.
fn noise(scale: u32, seed: u64) -> RasterTile2D {
    let [width, height] = SIZE.map(|side| side * scale);
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (x, y) = (x / scale, y / scale);
            let index = u64::from(y / 3 * 1000 + x / 3);
            let value = |stream| (chance(seed, index, stream) * 255.0) as u8;
            let paint = if (x / 24 + y / 24) % 3 == 0 {
                0
            } else {
                value(4)
            };
            out.extend([value(1), value(2), value(3), paint]);
        }
    }
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, out).unwrap()
}

/// A picture under construction, `scale` times as large.
struct Scene<'a> {
    arena: Arena,
    picture: EntityId,
    scale: u32,
    /// The vector layers' own pixels, larger; the vector layers themselves
    /// at once their size.
    large: &'a [RasterTile2D],
    inks: Vec<EntityId>,
}

impl<'a> Scene<'a> {
    fn new(scale: u32, large: &'a [RasterTile2D], paper: bool, deep: bool) -> Self {
        let mut arena = Arena::new();
        let (mut edit, picture) = doc::create(&NewPicture {
            width: SIZE[0] * scale,
            height: SIZE[1] * scale,
            paper: paper.then(|| Color::srgb8(250, 240, 220)),
            deep,
            ..NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        Self {
            arena,
            picture,
            scale,
            large,
            inks: Vec::new(),
        }
    }

    fn top(&self) -> Option<EntityId> {
        doc::layers(&self.arena, self.picture)
            .last()
            .map(|info| info.id)
    }

    fn raster(&mut self, seed: u64) -> EntityId {
        let (mut spawn, id) = doc::add_layer_pixels(
            &self.arena,
            self.picture,
            self.top(),
            "Raster".to_owned(),
            noise(self.scale, seed),
        )
        .unwrap();
        spawn.apply(&mut self.arena).unwrap();
        id
    }

    fn vector(&mut self) -> EntityId {
        let which = self.inks.len();
        let id = if self.scale == 1 {
            let (mut spawn, id) =
                doc::add_vector_layer(&self.arena, self.picture, self.top(), "Ink".to_owned())
                    .unwrap();
            spawn.apply(&mut self.arena).unwrap();
            let _ = relined(&mut self.arena, id, "Draw", |_| Some(ink(which))).expect("drawn");
            id
        } else {
            let (mut spawn, id) = doc::add_layer_pixels(
                &self.arena,
                self.picture,
                self.top(),
                "Ink".to_owned(),
                self.large[which].clone(),
            )
            .unwrap();
            spawn.apply(&mut self.arena).unwrap();
            id
        };
        self.inks.push(id);
        id
    }

    fn set(&mut self, id: EntityId, key: &str, value: impl Into<sue_core::Value>) {
        doc::set(id, key, value).apply(&mut self.arena).unwrap();
    }

    fn mask(&mut self, id: EntityId) {
        let scale = i64::from(self.scale);
        let (mut edit, _) = doc::new_mask(&self.arena, id, |x, y| {
            let (x, y) = (x.div_euclid(scale), y.div_euclid(scale));
            ((x + y) % 40) as f32 / 40.0
        })
        .unwrap();
        edit.apply(&mut self.arena).unwrap();
    }

    fn folder(&mut self, around: EntityId, mode: &str) -> EntityId {
        let (mut edit, folder) = doc::new_folder(&self.arena, self.picture, Some(around), true);
        edit.apply(&mut self.arena).unwrap();
        self.set(folder, picture::BLEND, mode);
        folder
    }

    fn correction(&mut self, filter: crate::filters::Filter) -> EntityId {
        let (mut edit, id) = doc::new_correction(
            &self.arena,
            self.picture,
            self.top(),
            "Correction",
            &filter.to_text().unwrap(),
        );
        edit.apply(&mut self.arena).unwrap();
        id
    }
}

/// What puts a scene together.
type Make = fn(&mut Scene<'_>);

/// The pictures tried, by name.
const SCENES: [(&str, bool, Make); 9] = [
    ("lines on paper", true, |scene| {
        scene.vector();
    }),
    ("lines on nothing", false, |scene| {
        let id = scene.vector();
        scene.set(id, picture::OPACITY, 0.6);
    }),
    ("blend modes", true, |scene| {
        scene.raster(3);
        for mode in ["multiply", "screen", "overlay"] {
            let id = scene.vector();
            scene.set(id, picture::BLEND, mode);
            scene.set(id, picture::OPACITY, 0.8);
        }
        let over = scene.raster(5);
        scene.set(over, picture::BLEND, "hard-light");
        scene.set(over, picture::OPACITY, 0.4);
    }),
    ("clipped to lines and lines clipped", true, |scene| {
        scene.vector();
        let clipped = scene.raster(8);
        scene.set(clipped, picture::CLIP, true);
        let clipped = scene.vector();
        scene.set(clipped, picture::CLIP, true);
        scene.raster(9);
        let clipped = scene.vector();
        scene.set(clipped, picture::CLIP, true);
        scene.set(clipped, picture::BLEND, "add");
    }),
    ("masks", false, |scene| {
        let below = scene.raster(1);
        scene.mask(below);
        let id = scene.vector();
        scene.mask(id);
        scene.vector();
    }),
    ("a folder of its own", true, |scene| {
        scene.raster(2);
        let first = scene.vector();
        let folder = scene.folder(first, "multiply");
        scene.set(folder, picture::OPACITY, 0.7);
        scene.mask(folder);
        scene.vector();
    }),
    ("a folder that is through", true, |scene| {
        scene.raster(2);
        let first = scene.vector();
        let folder = scene.folder(first, "through");
        scene.set(folder, picture::OPACITY, 0.5);
        scene.mask(folder);
    }),
    ("corrections", true, |scene| {
        scene.raster(4);
        scene.vector();
        scene.correction(crate::filters::Filter::Posterize { levels: 4 });
        let id = scene.correction(crate::filters::Filter::HueSaturation {
            hue: 80.0,
            saturation: 0.2,
            luminosity: 0.0,
        });
        scene.set(id, picture::OPACITY, 0.5);
        scene.vector();
    }),
    ("layer color and a moved layer", true, |scene| {
        let id = scene.vector();
        scene.set(id, effects::COLOR, true);
        let id = scene.vector();
        let scale = i64::from(scene.scale);
        scene.set(id, picture::X, 23 * scale);
        scene.set(id, picture::Y, -14 * scale);
        let hidden = scene.vector();
        scene.set(hidden, picture::VISIBLE, false);
        let clipped = scene.raster(6);
        scene.set(clipped, picture::CLIP, true);
    }),
];

/// The parts of the picture `layers` shows, tile by tile.
fn parts(layers: &CrispLayers<'_>, scale: u32) -> Vec<Crisp> {
    let side = 60;
    let mut out = Vec::new();
    for y in (0..SIZE[1]).step_by(side) {
        for x in (0..SIZE[0]).step_by(side) {
            let core = [
                x,
                y,
                (x + side as u32).min(SIZE[0]),
                (y + side as u32).min(SIZE[1]),
            ];
            if let Some(part) = layers.hold(core, scale) {
                let crisp = part.render(&|| false).expect("nobody said to stop");
                assert_eq!((crisp.core(), crisp.scale()), (core, scale));
                if !crisp.is_empty() {
                    out.push(crisp);
                }
            }
        }
    }
    out
}

fn screen(arena: &Arena, picture: EntityId) -> Compositor {
    let mut compositor = Compositor::new(picture);
    compositor.sync(arena);
    compositor
}

/// Checks `crisp` against what the screen shows: the pixels it stands in
/// for are those, and seen as small it is about them. How far off a
/// channel is at most and on the mean, 0 to 255.
fn stands_in(crisp: &Crisp, compositor: &Compositor, name: &str) -> (f32, f32) {
    let [x0, y0, x1, y1] = crisp.rect();
    let scale = crisp.scale();
    let (mut most, mut sum, mut count) = (0.0_f32, 0.0, 0);
    for y in y0..y1 {
        for x in x0..x1 {
            let [color, block] = crisp.cells()[((y - y0) * (x1 - x0) + x - x0) as usize];
            let [r, g, b, _] = color.to_le_bytes();
            let shown = compositor.pixel(x, y).unwrap();
            assert_eq!([r, g, b, 255], shown, "{name}: {x}, {y}");
            if block == 0 {
                continue;
            }
            assert_eq!(color >> 24, 255, "{name}: drawn");
            let mut mean = [0.0_f32; 3];
            for row in 0..scale {
                for column in 0..scale {
                    let pixel = crisp.pixel([x, y], [column, row]).unwrap();
                    assert_eq!(pixel[3], 255);
                    for (sum, value) in mean.iter_mut().zip(pixel) {
                        *sum += f32::from(value) / (scale * scale) as f32;
                    }
                }
            }
            for (mean, shown) in mean.iter().zip(shown) {
                let off = (mean - f32::from(shown)).abs();
                most = most.max(off);
                sum += off;
                count += 1;
            }
        }
    }
    (most, sum / count.max(1) as f32)
}

#[test]
fn a_crisp_part_is_the_picture_painted_as_large() {
    for (name, paper, make) in SCENES {
        for (scale, deep) in [(2, false), (5, false), (4, true)] {
            let mut scene = Scene::new(1, &[], paper, deep);
            make(&mut scene);
            let mut compositor = screen(&scene.arena, scene.picture);
            let layers = compositor.crisp(&scene.arena).expect("vector layers show");
            let parts = parts(&layers, scale);
            assert!(!parts.is_empty(), "{name}: something is finer");
            let large: Vec<RasterTile2D> = scene
                .inks
                .iter()
                .map(|id| {
                    Sharp::of(&scene.arena, *id, [0, 0, 150, 110], scale)
                        .and_then(|sharp| sharp.render())
                        .expect("the lines are the layer")
                })
                .collect();
            let mut stand_in = Scene::new(scale, &large, paper, deep);
            make(&mut stand_in);
            let whole = [0, 0, SIZE[0] * scale, SIZE[1] * scale];
            let want = render(
                &stand_in.arena,
                stand_in.picture,
                whole,
                RenderOptions::default(),
            );
            let want = want.as_chunks::<4>().0;
            for crisp in &parts {
                stands_in(crisp, &compositor, name);
                let [x0, y0, x1, y1] = crisp.rect();
                for y in y0 * scale..y1 * scale {
                    for x in x0 * scale..x1 * scale {
                        let cell = [x / scale, y / scale];
                        let got = crisp.pixel(cell, [x % scale, y % scale]).unwrap();
                        let color = want[(y * whole[2] + x) as usize];
                        let want = shown(color.map(|v| f32::from(v) / 255.0), cell[0], cell[1]);
                        // The stand-in is rounded once more on the way.
                        let near = got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1);
                        assert!(near, "{name} x{scale}: {x}, {y}: {got:?}, not {want:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_crisp_part_seen_as_small_is_the_picture() {
    let mut scene = Scene::new(1, &[], true, false);
    scene.raster(3);
    let ink = scene.vector();
    scene.set(ink, picture::BLEND, "multiply");
    let mut compositor = screen(&scene.arena, scene.picture);
    for scale in [2, 4, 8, 16] {
        let layers = compositor.crisp(&scene.arena).expect("a vector layer");
        for crisp in parts(&layers, scale) {
            let (most, mean) = stands_in(&crisp, &compositor, "multiplied");
            // The rims alone: a finer one is not as soft.
            assert!(most < 32.0 && mean < 6.0, "x{scale}: {most}, {mean} off");
        }
    }
}

/// Layers with effects that look at neighbors, seen through a camera or
/// of other kinds are held right: what a part stands in for is what the
/// screen shows, to the bit.
#[test]
fn what_is_held_for_a_part_is_what_the_screen_shows() {
    let mut scene = Scene::new(1, &[], false, false);
    for (seed, key) in [
        (1, effects::BORDER),
        (2, effects::WATERCOLOR),
        (3, effects::EXTRACT),
        (4, effects::TONE),
    ] {
        let id = scene.raster(seed);
        scene.set(id, key, true);
        scene.set(id, picture::OPACITY, 0.6);
    }
    let moved = scene.raster(9);
    let ink = scene.vector();
    // Drawn in whole pixels: these lines stay as they are.
    let dots = scene.vector();
    scene.set(dots, effects::TONE, true);
    let edged = scene.vector();
    scene.set(edged, effects::BORDER, true);
    let mut compositor = Compositor::new(scene.picture);
    compositor.set_view(Some(FrameView {
        moves: vec![(moved, [0.8, 0.1, -0.1, 0.9, 6.0, -4.0])],
        ..FrameView::default()
    }));
    compositor.sync(&scene.arena);
    let layers = compositor.crisp(&scene.arena).expect("vector layers show");
    let found = parts(&layers, 3);
    assert!(!found.is_empty());
    for crisp in &found {
        stands_in(crisp, &compositor, "every effect");
    }
    // Without the one layer that may be crisp there is none.
    scene.set(ink, picture::VISIBLE, false);
    compositor.sync(&scene.arena);
    assert!(compositor.crisp(&scene.arena).is_none());
}

#[test]
fn a_stamp_changes_with_what_a_part_shows_and_no_other() {
    let mut scene = Scene::new(1, &[], true, false);
    let below = scene.raster(1);
    let ink = scene.vector();
    let mut compositor = screen(&scene.arena, scene.picture);
    let core = [0, 0, 64, 64];
    let mut stamp = |scene: &Scene<'_>| {
        compositor.sync(&scene.arena);
        compositor.crisp(&scene.arena).expect("lines").stamp(core)
    };
    let first = stamp(&scene);
    assert_eq!(stamp(&scene), first);
    scene.set(ink, picture::OPACITY, 0.5);
    let faded = stamp(&scene);
    assert_ne!(faded, first);
    doc::raster_mut(&mut scene.arena, below)
        .unwrap()
        .bytes_mut()
        .unwrap()[3] = 9;
    let painted = stamp(&scene);
    assert_ne!(painted, faded);
    scene
        .arena
        .get_by_id_mut(ink)
        .unwrap()
        .set_name("Renamed".to_owned());
    assert_eq!(stamp(&scene), painted);
}

#[test]
fn a_part_without_lines_is_not_held_and_a_stopped_one_not_made() {
    fn sent<T: Send + 'static>(_: &T) {}
    let mut scene = Scene::new(1, &[], true, false);
    scene.raster(1);
    let ink = scene.vector();
    let mut compositor = screen(&scene.arena, scene.picture);
    let layers = compositor.crisp(&scene.arena).expect("lines");
    assert!(layers.hold([0, 60, 20, 80], 4).is_none(), "no line there");
    let part = layers.hold([40, 20, 104, 84], 4).expect("lines");
    sent(&part);
    assert!(part.render(&|| true).is_none());
    let done = std::thread::spawn(move || part.render(&|| false))
        .join()
        .unwrap()
        .unwrap();
    assert!(!done.is_empty() && done.bytes() > 1000);
    // Something painted on the layer that no line made: its pixels show.
    let raster = doc::raster_mut(&mut scene.arena, ink).unwrap();
    for byte in &mut raster.bytes_mut().unwrap()[(40 * 150 + 60) * 4..][..40] {
        *byte = 200;
    }
    compositor.sync(&scene.arena);
    let layers = compositor.crisp(&scene.arena).expect("lines");
    let part = layers.hold([40, 20, 104, 84], 4).expect("lines");
    assert!(part.render(&|| false).unwrap().is_empty());
}
