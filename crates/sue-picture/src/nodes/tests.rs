use std::cell::Cell;

use sue_core::{Arena, Color, Depth, EntityId, PixelFormat, RasterTile2D, Rate, Time, UndoStack};
use sue_model::BlendMode;
use sue_model::picture::{self, LayerStyle};

use super::*;
use crate::anim::motion::Ease;
use crate::composite::flatten_view;
use crate::three::{Placement, world};

const PLAIN: RenderOptions = RenderOptions {
    paper: true,
    drafts: false,
};

struct Scene {
    arena: Arena,
    history: UndoStack<Arena>,
    picture: EntityId,
    size: [u32; 2],
}

impl Scene {
    fn new(size: [u32; 2], paper: Option<Color>, deep: bool) -> Self {
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        let (edit, picture) = doc::create(&doc::NewPicture {
            width: size[0],
            height: size[1],
            paper,
            deep,
            ..Default::default()
        })
        .unwrap();
        history.apply(&mut arena, edit).unwrap();
        Self {
            arena,
            history,
            picture,
            size,
        }
    }

    fn apply(&mut self, edit: Edit) {
        self.history.apply(&mut self.arena, edit).unwrap();
    }

    /// A layer of colors of 0 to 1.
    fn layer(&mut self, name: &str, color: impl Fn(u32, u32) -> [f32; 4]) -> EntityId {
        let [w, h] = self.size;
        let samples: Vec<u16> = (0..w * h)
            .flat_map(|at| color(at % w, at / w).map(u16::of_unit))
            .collect();
        let tile = RasterTile2D::from_samples16(w, h, PixelFormat::Rgba8, &samples).unwrap();
        let tile = crate::depth::fitting(&self.arena, self.picture, tile);
        let name = name.to_owned();
        let (add, id) = doc::add_layer_pixels(&self.arena, self.picture, None, name, tile).unwrap();
        self.history.apply(&mut self.arena, add).unwrap();
        id
    }

    fn nodes(&self) -> Nodes<'_> {
        Nodes::of(&self.arena, self.picture)
    }

    fn add(&mut self, kind: Kind, what: Option<EntityId>) -> NodeKey {
        let (edit, key) = self.nodes().add(kind, [0.; 2], what);
        self.apply(edit);
        key
    }

    fn set(&mut self, key: NodeKey, values: &[(&str, f64)]) {
        let edit = self.nodes().set(key, values, None, Ease::Linear);
        self.apply(edit);
    }

    /// `from` into `input` of `to`, and `to` into the Output.
    fn link(&mut self, from: NodeKey, to: NodeKey, input: &str) {
        let edit = self.nodes().link(from, to, input).unwrap();
        self.apply(edit);
    }

    fn show(&mut self, key: NodeKey) {
        let output = self.nodes().output().unwrap();
        self.link(key, output, "image");
    }

    fn view(&self, key: NodeKey) -> FrameView {
        FrameView {
            graph: self.nodes().plan(key, None).map(std::sync::Arc::new),
            ..FrameView::default()
        }
    }

    /// What a node shows, in float.
    fn seen(&self, key: NodeKey) -> Vec<[f32; 4]> {
        let mut renderer = Renderer::new(&self.arena, self.picture, PLAIN);
        let tile = renderer.float(&self.view(key)).unwrap();
        tile.f32_samples().unwrap().as_chunks::<4>().0.to_vec()
    }

    fn flat(&self) -> RasterTile2D {
        flatten(&self.arena, self.picture, PLAIN, None).unwrap()
    }
}

fn close(a: &[[f32; 4]], b: &[[f32; 4]], within: f32, what: &str) {
    assert_eq!(a.len(), b.len());
    for (at, (a, b)) in a.iter().zip(b).enumerate() {
        // The color of a clear pixel is nobody's business.
        let visible = |p: &[f32; 4]| [p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]];
        for (x, y) in visible(a).into_iter().zip(visible(b)) {
            assert!((x - y).abs() <= within, "{what}, pixel {at}: {a:?} {b:?}");
        }
    }
}

fn units(tile: &RasterTile2D) -> Vec<[f32; 4]> {
    let samples = crate::depth::Samples::of(tile).unwrap();
    let values: Vec<f32> = match &samples {
        crate::depth::Samples::Bytes(all) => all.iter().map(|sample| sample.unit()).collect(),
        crate::depth::Samples::Deep(all) => all.iter().map(|sample| sample.unit()).collect(),
    };
    values.as_chunks::<4>().0.to_vec()
}

/// Colors and alphas that go through all of their values.
fn ramp(x: u32, y: u32) -> [f32; 4] {
    let wave = |by: u32| ((x * by + y * 7) % 97) as f32 / 96.;
    [wave(3), wave(5), wave(11), wave(13)]
}

#[test]
fn without_a_graph_or_with_it_off_every_export_keeps_its_bytes() {
    for deep in [false, true] {
        let mut scene = Scene::new([90, 70], Some(Color::srgb8(240, 230, 220)), deep);
        scene.layer("Under", |x, y| ramp(y, x));
        let top = scene.layer("Top", ramp);
        scene.apply(doc::set(top, picture::BLEND, "overlay"));
        let encode = |scene: &Scene| {
            let export = crate::exr::Export::default();
            crate::exr::encode(&scene.arena, scene.picture, &export).unwrap()
        };
        let before = flatten_view(&scene.arena, scene.picture, PLAIN, None).unwrap();
        let file = encode(&scene);
        assert!(!active(&scene.arena, scene.picture));
        assert_eq!(scene.flat(), before);

        // Canvas to Output is the canvas, also through the float path.
        let canvas = scene.nodes().graph().nodes().next().unwrap().0;
        let through = Renderer::new(&scene.arena, scene.picture, PLAIN)
            .flatten(&scene.view(canvas))
            .unwrap();
        assert_eq!(through, before, "deep: {deep}");

        let blur = scene.add(Kind::Blur, None);
        assert_eq!(scene.flat(), before, "nothing leads to the Output yet");
        scene.link(canvas, blur, "image");
        scene.show(blur);
        assert!(active(&scene.arena, scene.picture));
        assert_ne!(scene.flat(), before);
        assert_ne!(encode(&scene), file);
        let edit = scene.nodes().turn(false);
        scene.apply(edit);
        assert!(!scene.nodes().on());
        assert_eq!(scene.flat(), before);
        assert!(encode(&scene) == file);
        // The canvas and what is drawn on it never see it.
        let edit = scene.nodes().turn(true);
        scene.apply(edit);
        let canvas = flatten_view(&scene.arena, scene.picture, PLAIN, None).unwrap();
        assert_eq!(canvas, before);
    }
}

#[test]
fn a_merge_is_a_layer_and_a_color_is_a_correction_layer() {
    let mut scene = Scene::new([64, 48], None, true);
    let bottom = scene.layer("Bottom", |x, y| ramp(y + 3, x));
    let top = scene.layer("Top", ramp);
    scene.apply(doc::set(top, picture::OPACITY, 0.6));
    // The same drawing without the opacity, for the graph alone.
    let copy = scene.layer("Copy", ramp);
    scene.apply(doc::set(copy, picture::VISIBLE, false));
    let nodes = [bottom, copy].map(|layer| scene.add(Kind::Layer, Some(layer)));
    let merge = scene.add(Kind::Merge, None);
    scene.link(nodes[0], merge, "bottom");
    scene.link(nodes[1], merge, "top");
    scene.set(merge, &[("opacity", 60.)]);
    for blend in BlendMode::ALL {
        scene.apply(doc::set(top, picture::BLEND, blend.name()));
        let edit = scene.nodes().set_blend(merge, blend);
        scene.apply(edit);
        let layers = flatten_view(&scene.arena, scene.picture, PLAIN, None).unwrap();
        // Two of the steps 16 bits have. Hard Mix goes from none to all at
        // a sum of one, where a step decides.
        let (seen, layers) = (scene.seen(merge), units(&layers));
        let near = |at: &usize| {
            let far = |c: usize| (seen[*at][c] - layers[*at][c]).abs() > 0.01;
            !(blend == BlendMode::HardMix && (0..3).any(far))
        };
        let kept: Vec<usize> = (0..seen.len()).filter(near).collect();
        assert!(kept.len() + 8 > seen.len(), "{}", blend.name());
        let of = |all: &[[f32; 4]]| kept.iter().map(|at| all[*at]).collect::<Vec<_>>();
        close(&of(&seen), &of(&layers), 3.1e-5, blend.name());
    }

    let color = scene.add(Kind::Color, None);
    scene.link(nodes[0], color, "image");
    for text in [
        "hue:40,0.25,-0.1",
        "brightness:0.2,0.3",
        "levels:0.1,0.9,1.4,0,1",
        "balance:0.1,0,-0.2,0.3,0,0,0,0.1,0",
        "posterize:5",
        "binarize:0.4",
        "invert",
    ] {
        let filter = Filter::from_text(text).unwrap();
        let edit = scene.nodes().set_filter(color, &filter, None, Ease::Linear);
        scene.apply(edit);
        let mut wanted = scene.seen(nodes[0]);
        for pixel in &mut wanted {
            let [r, g, b, _] = filter.at_point(*pixel, 0, 0).map(|v| v.clamp(0., 1.));
            *pixel = [r, g, b, pixel[3]];
        }
        close(&scene.seen(color), &wanted, 1e-6, text);
    }
}

#[test]
fn soft_moved_and_large_pictures_have_no_seams() {
    // Wider than a tile, so every node is worked in two.
    let mut scene = Scene::new([1100, 40], None, true);
    let dots = scene.layer("Dots", |x, y| match (x % 37, y % 11) {
        (0..9, 0..5) => [1., 0.3, 0.1, 0.9],
        _ => [0.; 4],
    });
    let layer = scene.add(Kind::Layer, Some(dots));
    let blur = scene.add(Kind::Blur, None);
    scene.link(layer, blur, "image");
    scene.set(blur, &[("radius", 9.)]);
    let mut wanted = crate::depth::Samples::of(doc::raster(&scene.arena, dots).unwrap()).unwrap();
    let crate::depth::Samples::Deep(samples) = &mut wanted else {
        panic!("a layer of 16 bits")
    };
    Filter::GaussianBlur { radius: 9. }.apply(samples, 1100, 40, None, [0, 0]);
    let wanted = wanted.into_raster([1100, 40], PixelFormat::Rgba8).unwrap();
    close(&scene.seen(blur), &units(&wanted), 4e-5, "blur");

    // By whole pixels it is the same picture somewhere else.
    let moved = scene.add(Kind::Transform, None);
    scene.link(layer, moved, "image");
    scene.set(moved, &[("x", 30.), ("y", -4.)]);
    let before = scene.seen(layer);
    let shifted: Vec<[f32; 4]> = (0..1100 * 40)
        .map(|at| match (at % 1100, at / 1100 + 4) {
            (x, y) if x >= 30 && y < 40 => before[y * 1100 + x - 30],
            _ => [0.; 4],
        })
        .collect();
    close(&scene.seen(moved), &shifted, 1e-5, "move");

    // Turned, large and glowing: a part drawn alone is that part.
    let glow = scene.add(Kind::Glow, None);
    scene.link(moved, glow, "image");
    scene.set(moved, &[("turn", 31.), ("scale", 180.)]);
    scene.set(glow, &[("radius", 20.), ("strength", 140.)]);
    let whole = scene.seen(glow);
    let rect = [990, 5, 1060, 33];
    let part: Vec<f32> =
        Renderer::new(&scene.arena, scene.picture, PLAIN).draw(&scene.view(glow), rect);
    let there = (5..33).flat_map(|y| (990..1060).map(move |x| y * 1100 + x));
    let there: Vec<[f32; 4]> = there.map(|at| whole[at]).collect();
    close(part.as_chunks::<4>().0, &there, 1e-5, "seam");
    assert!(whole.iter().any(|pixel| pixel[3] > 0.2 && pixel[3] < 0.8));

    // Half as large, every pixel is the mean of the four it covers.
    let half = scene.add(Kind::Transform, None);
    scene.link(layer, half, "image");
    scene.set(half, &[("scale", 50.)]);
    let sum = |all: &[[f32; 4]]| all.iter().map(|p| f64::from(p[3])).sum::<f64>();
    let (now, was) = (sum(&scene.seen(half)), sum(&before));
    assert!((now * 4. / was - 1.).abs() < 1e-3, "{now} {was}");
}

/// A sheet of the size of the canvas that far behind it, so large that its
/// pixels still lie on those of the canvas.
fn sheet(
    scene: &mut Scene,
    camera: EntityId,
    back: f32,
    color: impl Fn(u32) -> [f32; 4],
) -> EntityId {
    let (add, id) = world::add_plane(&scene.arena, scene.picture, camera).unwrap();
    scene.apply(add);
    let [w, h] = scene.size;
    let bytes = (0..w * h).flat_map(|at| color(at % w).map(u8::of_unit));
    let tile = RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, bytes.collect()).unwrap();
    *doc::raster_mut(&mut scene.arena, id).unwrap() = tile;
    let place = Placement {
        position: [0., 0., -back],
        turn: [0.; 3],
        scale: (4. + back) / 4.,
    };
    let place = world::place(&scene.arena, camera, id, &place).unwrap();
    scene.apply(place);
    id
}

#[test]
fn the_passes_of_a_world_merged_are_its_layer() {
    let mut scene = Scene::new([96, 72], None, false);
    let (make, camera) = world::create(&scene.arena, scene.picture, None).unwrap();
    scene.apply(make);
    sheet(&mut scene, camera, 0.8, |x| [0.8, x as f32 / 96., 0.3, 1.]);
    let (add, cube) = world::add_object(&scene.arena, scene.picture, camera, 0).unwrap();
    scene.apply(add);
    let view = crate::three::View3D {
        style: 2,
        line_width: 2.5,
        line_color: [20, 40, 160],
        line_opacity: 0.8,
        fog: 0.3,
        shadows: true,
        floor: true,
        ..Default::default()
    };
    for (name, value) in view.values() {
        scene.apply(doc::set(cube, name, value));
    }
    let place = Placement {
        position: [0.1, 0., 0.2],
        turn: [15., 25., 0.],
        scale: 0.5,
    };
    let place = world::place(&scene.arena, camera, cube, &place).unwrap();
    scene.apply(place);
    let light = world::lighting::Light {
        enabled: true,
        ambient: 0.2,
        ..Default::default()
    };
    let light = world::lighting::set(&scene.arena, camera, &light).unwrap();
    scene.apply(light);

    let layer = flatten_view(&scene.arena, scene.picture, PLAIN, None).unwrap();
    let mut under = None;
    let mut shown = Vec::new();
    for pass in &Pass::ALL[..4] {
        let node = scene.add(Kind::World, Some(camera));
        let edit = scene.nodes().set_pass(node, *pass);
        scene.apply(edit);
        shown.push(scene.seen(node));
        under = Some(match under {
            None => node,
            Some(under) => {
                let merge = scene.add(Kind::Merge, None);
                scene.link(under, merge, "bottom");
                scene.link(node, merge, "top");
                merge
            }
        });
    }
    close(
        &scene.seen(under.unwrap()),
        &units(&layer),
        1.5 / 255.,
        "the passes together",
    );
    // Each pass has something of its own.
    for (pass, pixels) in Pass::ALL.iter().zip(&shown) {
        assert!(pixels.iter().any(|pixel| pixel[3] > 0.05), "{pass:?}");
    }
}

/// Three box blurs of premultiplied pixels with the edges drawn out, the
/// plain way.
fn soft(pixels: &[[f32; 4]], [w, h]: [i64; 2], radius: i64) -> Vec<[f32; 4]> {
    let mut now: Vec<[f64; 4]> = pixels
        .iter()
        .map(|&[r, g, b, a]| [r * a, g * a, b * a, a].map(f64::from))
        .collect();
    for (dx, dy) in [(1, 0), (0, 1)].repeat(3) {
        now = (0..w * h)
            .map(|at| {
                let mut sum = [0.; 4];
                for by in -radius..=radius {
                    let x = (at % w + dx * by).clamp(0, w - 1);
                    let y = (at / w + dy * by).clamp(0, h - 1);
                    for (sum, value) in sum.iter_mut().zip(now[(y * w + x) as usize]) {
                        *sum += value / (2 * radius + 1) as f64;
                    }
                }
                sum
            })
            .collect();
    }
    now.into_iter()
        .map(|[r, g, b, a]| match a > 1e-9 {
            true => [r / a, g / a, b / a, a].map(|value| value as f32),
            false => [0.; 4],
        })
        .collect()
}

/// A neon street: a corner in front, a wall behind it and the night at the
/// end of the street, two signs that glow and fog that thickens with the
/// distance. Everything is worked out by hand and compared.
#[test]
fn a_neon_street_is_what_it_is_by_hand() {
    let size = [120, 80];
    let mut scene = Scene::new(size, None, true);
    let (make, camera) = world::create(&scene.arena, scene.picture, None).unwrap();
    scene.apply(make);
    let (night, wall, corner) = ([0.05, 0.06, 0.2], [0.25, 0.2, 0.3], [0.1, 0.1, 0.12]);
    let solid = |[r, g, b]: [f32; 3]| [r, g, b, 1.];
    sheet(&mut scene, camera, 6., |_| solid(night));
    sheet(&mut scene, camera, 2., |x| match x < 80 {
        true => solid(wall),
        false => [0.; 4],
    });
    sheet(&mut scene, camera, 0., |x| match x < 40 {
        true => solid(corner),
        false => [0.; 4],
    });
    let sign = |x: u32, y: u32| match (x, y) {
        (50..62, 20..26) => [1., 0.1, 0.6, 1.],
        (20..26, 40..60) => [0.1, 0.9, 1., 1.],
        _ => [0.; 4],
    };
    let lights = scene.layer("Lights", sign);
    // The fog is only for the graph, so its eye is off.
    let gray = [0.5, 0.55, 0.7, 1.];
    let fog = scene.layer("Fog", |_, _| gray);
    scene.apply(doc::set(fog, picture::VISIBLE, false));

    // Fog on the canvas by depth, then the glow of the lights.
    let canvas = scene.nodes().graph().nodes().next().unwrap().0;
    let distance = scene.add(Kind::World, Some(camera));
    let edit = scene.nodes().set_pass(distance, Pass::Depth);
    scene.apply(edit);
    let mask = scene.add(Kind::Mask, None);
    assert_eq!(scene.nodes().problem(mask), Some(Problem::NoInput));
    scene.link(canvas, mask, "image");
    assert_eq!(scene.nodes().problem(mask), Some(Problem::NoDepth));
    scene.link(distance, mask, "image");
    assert_eq!(scene.nodes().problem(mask), None);
    let range = scene.nodes().distances(camera, None).unwrap();
    assert!((range[0] - 4.).abs() < 1e-4 && (range[1] - 10.).abs() < 1e-4);
    scene.set(mask, &[("near", 4.), ("far", 10.)]);
    let haze = scene.add(Kind::Layer, Some(fog));
    let foggy = scene.add(Kind::Merge, None);
    scene.link(canvas, foggy, "bottom");
    scene.link(haze, foggy, "top");
    scene.link(mask, foggy, "mask");
    scene.set(foggy, &[("opacity", 60.)]);
    let signs = scene.add(Kind::Layer, Some(lights));
    let glow = scene.add(Kind::Glow, None);
    scene.link(signs, glow, "image");
    scene.set(glow, &[("radius", 6.), ("strength", 80.)]);
    let street = scene.add(Kind::Merge, None);
    scene.link(foggy, street, "bottom");
    scene.link(glow, street, "top");
    let edit = scene.nodes().set_blend(street, BlendMode::Screen);
    scene.apply(edit);
    scene.show(street);

    let [w, h] = size;
    let lit: Vec<[f32; 4]> = (0..w * h).map(|at| sign(at % w, at / w)).collect();
    // How much light leaves a pixel is how bright its brightest color is.
    let light: Vec<[f32; 4]> = lit
        .iter()
        .map(|&[r, g, b, a]| [r, g, b, a * r.max(g).max(b)])
        .collect();
    // sqrt(6 * 6 * 4 / 3 + 1) / 2 is 3.5, a box of nine pixels.
    let light = soft(&light, [w.into(), h.into()], 4);
    let wanted: Vec<[f32; 4]> = (0..w * h)
        .map(|at| {
            let (x, index) = (at % w, at as usize);
            let (behind, cover) = match x {
                0..40 => (corner, 0.),
                40..80 => (wall, 1. / 3.),
                _ => (night, 1.),
            };
            // Bytes in the sheets, 16 bits in the rest.
            let behind = behind.map(|value| u8::of_unit(value).unit());
            let sign = lit[index];
            let street = if sign[3] > 0. {
                [sign[0], sign[1], sign[2]]
            } else {
                behind
            };
            let cover = cover * 0.6;
            let foggy: [f32; 3] =
                std::array::from_fn(|c| street[c] * (1. - cover) + gray[c] * cover);
            // The glow over the sign, colors added by their strength.
            let halo = light[index];
            let strength = (halo[3] * 0.8).min(1.);
            let alpha = strength + sign[3] * (1. - strength);
            let glow: [f32; 3] = std::array::from_fn(|c| {
                let sum = (sign[c] + halo[c] * strength).min(1.);
                let all = strength * (1. - sign[3]) * halo[c] + sign[3] * sum;
                if alpha > 0. {
                    (all / alpha).min(1.)
                } else {
                    0.
                }
            });
            let shown: [f32; 3] = std::array::from_fn(|c| {
                let screen = foggy[c] + glow[c] - foggy[c] * glow[c];
                foggy[c] * (1. - alpha) + screen * alpha
            });
            [shown[0], shown[1], shown[2], 1.]
        })
        .collect();
    close(&scene.seen(street), &wanted, 2e-4, "in float");
    // And the file has it in 16 bits.
    let file = scene.flat();
    assert!(file.is_deep());
    close(&units(&file), &wanted, 2e-4, "in the file");
    // Away from the signs nothing glows.
    let alone = scene.seen(foggy);
    let there = scene.seen(street);
    assert_eq!(
        alone[(70 * w + 110) as usize],
        there[(70 * w + 110) as usize]
    );
    assert_ne!(alone[(23 * w + 65) as usize], there[(23 * w + 65) as usize]);
}

#[test]
fn keys_move_the_values_and_go_with_the_timeline() {
    let mut scene = Scene::new([40, 30], None, false);
    scene.layer("Ball", |x, y| match (x, y) {
        (10..20, 10..20) => [1., 0.5, 0., 1.],
        _ => [0.; 4],
    });
    let timeline = anim::new_timeline(&scene.arena, scene.picture, 10, 12);
    scene.apply(timeline);
    let rate = Rate::new(10, 1);
    let at = |frame: i64| Some(Time::from_frames(frame, rate));
    let canvas = scene.nodes().graph().nodes().next().unwrap().0;
    let color = scene.add(Kind::Color, None);
    let blur = scene.add(Kind::Blur, None);
    scene.link(canvas, color, "image");
    scene.link(color, blur, "image");
    scene.show(blur);
    let radius = Kind::Blur.knobs()[0];

    // The first key takes what is there, the next change makes one more.
    let edit = scene.nodes().key_here(blur, at(2).unwrap(), Ease::Linear);
    scene.apply(edit);
    let edit = scene
        .nodes()
        .set(blur, &[("radius", 28.)], at(6), Ease::Linear);
    scene.apply(edit);
    let edit = scene.nodes().key_here(color, at(2).unwrap(), Ease::Linear);
    scene.apply(edit);
    let warm = Filter::from_text("hue:60,0.5,0").unwrap();
    let edit = scene.nodes().set_filter(color, &warm, at(6), Ease::Linear);
    scene.apply(edit);
    let value = |scene: &Scene, frame| scene.nodes().value(blur, &radius, at(frame));
    assert_eq!(
        [0, 2, 4, 6, 9].map(|f| value(&scene, f)),
        [8., 8., 18., 28., 28.]
    );
    let between = scene.nodes().filter(color, at(4)).to_text().unwrap();
    assert_eq!(between, "hue:30,0.25,0");
    assert_eq!(scene.nodes().keys(blur), [at(2).unwrap(), at(6).unwrap()]);

    // The views of two frames differ by it, those of a held value do not.
    let view = |scene: &Scene, frame: u32| {
        let (arena, picture) = (&scene.arena, scene.picture);
        let mut view = anim::frame_view(arena, picture, frame, None, Some(true)).unwrap();
        finish(arena, picture, at(frame.into()), &mut view);
        view
    };
    assert_ne!(view(&scene, 3), view(&scene, 4));
    assert_eq!(view(&scene, 7), view(&scene, 8));
    let mut render = FrameView::export_renderer(&scene.arena, scene.picture, PLAIN);
    let frames = [2, 4].map(|frame| render(&view(&scene, frame)).unwrap());
    assert_ne!(frames[0], frames[1]);
    drop(render);

    // Two frames more after frame 3, then twice the rate.
    let edit = anim::editing::insert_frames(&scene.arena, scene.picture, 3, 2, None).unwrap();
    scene.apply(edit);
    assert_eq!(scene.nodes().keys(blur), [at(2).unwrap(), at(8).unwrap()]);
    let edit = anim::edit_timeline(&scene.arena, scene.picture, 20, 14).unwrap();
    scene.apply(edit);
    let fast = |frame| Time::from_frames(frame, Rate::new(20, 1));
    assert_eq!(scene.nodes().keys(blur), [fast(2), fast(8)]);

    // Without its keys a node stays as it was at the last of them.
    let edit = scene.nodes().unkey(blur, fast(2)).unwrap();
    scene.apply(edit);
    let edit = scene.nodes().unkey(blur, fast(8)).unwrap();
    scene.apply(edit);
    assert!(scene.nodes().keys(blur).is_empty());
    assert_eq!(scene.nodes().value(blur, &radius, None), 28.);
    let gone = scene.nodes().remove(color).unwrap();
    scene.apply(gone);
    assert!(scene.nodes().keys(color).is_empty());
    assert_eq!(
        scene
            .nodes()
            .graph()
            .input_link(blur, "image")
            .unwrap()
            .from,
        canvas
    );
}

#[test]
fn the_file_of_a_node_is_exchanged_and_everything_else_stays() {
    let mut scene = Scene::new([32, 32], Some(Color::srgb8(255, 255, 255)), false);
    let plain = |ink: [u8; 4]| {
        let bytes = ink.repeat(32 * 32);
        RasterTile2D::from_bytes(32, 32, PixelFormat::Rgba8, bytes).unwrap()
    };
    let (edit, node) = scene
        .nodes()
        .add_file([40., 60.], "moon.png", plain([9, 9, 9, 255]));
    scene.apply(edit);
    scene.show(node);
    let (moon, entities) = (scene.flat(), scene.arena.iter().count());
    let old = scene.nodes().file(node).unwrap();
    let place = |scene: &Scene| scene.nodes().graph().node(node).unwrap().position;

    let edit = scene
        .nodes()
        .set_file(node, "sun.png", plain([250, 200, 0, 255]));
    scene.apply(edit);
    assert_eq!(scene.nodes().name(node), "sun.png");
    assert_eq!(place(&scene), [40., 60.]);
    assert_eq!(scene.flat().bytes().unwrap()[..4], [250, 200, 0, 255]);
    // The picture it had is not left in the document.
    assert!(scene.arena.get_by_id(old).is_err());
    assert_eq!(scene.arena.iter().count(), entities);

    scene.history.undo(&mut scene.arena).unwrap();
    assert_eq!(scene.nodes().name(node), "moon.png");
    assert_eq!(scene.nodes().file(node), Some(old));
    assert_eq!(scene.flat(), moon);
    scene.history.redo(&mut scene.arena).unwrap();
    assert_eq!(scene.nodes().name(node), "sun.png");
    // One whose picture is gone takes another too.
    let gone = scene.nodes().file(node).unwrap();
    scene.apply(Edit::new("Delete").then(DespawnEntity::new(gone)));
    assert!(scene.nodes().problem(node).is_some());
    let edit = scene
        .nodes()
        .set_file(node, "moon.png", plain([9, 9, 9, 255]));
    scene.apply(edit);
    assert_eq!(scene.nodes().problem(node), None);
    assert_eq!(scene.flat(), moon);
}

#[test]
fn a_deleted_or_renamed_layer_breaks_nothing() {
    let mut scene = Scene::new([32, 32], Some(Color::srgb8(255, 255, 255)), false);
    let lamp = scene.layer("Lamp", |_, _| [1., 0., 0., 0.5]);
    let before = scene.arena.clone();
    let node = scene.add(Kind::Layer, Some(lamp));
    let blur = scene.add(Kind::Blur, None);
    scene.link(node, blur, "image");
    let stranger = RasterTile2D::from_bytes(2, 1, PixelFormat::Rgba8, vec![255; 8]).unwrap();
    let (edit, file) = scene.nodes().add_file([0.; 2], "moon.png", stranger);
    scene.apply(edit);
    let merge = scene.add(Kind::Merge, None);
    scene.link(blur, merge, "bottom");
    scene.link(file, merge, "top");
    scene.show(merge);
    let whole = scene.flat();
    let red = |tile: &RasterTile2D, at: usize| tile.bytes().unwrap()[at * 4..at * 4 + 4].to_vec();
    assert_eq!(red(&whole, 40), [255, 0, 0, 128]);
    // In the middle, as large as it is.
    assert_eq!(red(&whole, 15 * 32 + 15), [255; 4]);
    assert_eq!(red(&whole, 15 * 32 + 17), [255, 0, 0, 128]);

    scene.apply(Edit::new("Rename").then(sue_core::txn::Rename::new(lamp, "Lantern")));
    assert_eq!(scene.nodes().name(node), "Lantern");
    assert_eq!(scene.flat(), whole);
    // Its own eye and that of its folder are for the canvas.
    scene.apply(doc::set(lamp, picture::VISIBLE, false));
    assert_eq!(scene.flat(), whole);
    let (folder, id) = doc::new_folder(&scene.arena, scene.picture, Some(lamp), true);
    scene.apply(folder);
    scene.apply(doc::set(id, picture::VISIBLE, false));
    assert_eq!(scene.flat(), whole);
    let edit = scene.nodes().set_layer(node, id);
    scene.apply(edit);
    assert_eq!(scene.nodes().problem(node), None);
    let edit = scene.nodes().set_layer(node, lamp);
    scene.apply(edit);

    scene.apply(Edit::new("Delete").then(doc::delete(lamp)));
    let gone = Some(Problem::NoLayer("Lantern".to_owned()));
    assert_eq!(scene.nodes().problem(node), gone);
    assert_eq!(scene.nodes().name(node), "Lantern");
    let without = scene.flat();
    assert_eq!(red(&without, 40)[3], 0, "the rest goes on");
    assert_eq!(red(&without, 15 * 32 + 15), [255; 4]);
    scene.history.undo(&mut scene.arena).unwrap();
    assert_eq!(scene.nodes().problem(node), None);
    assert_eq!(scene.flat(), whole);
    scene.history.redo(&mut scene.arena).unwrap();
    assert_eq!(scene.flat(), without);

    // Every step back, the document is as it was before.
    while scene.nodes().id().is_some() {
        scene.history.undo(&mut scene.arena).unwrap();
    }
    assert_eq!(scene.arena.iter().count(), before.iter().count());
    for (_, entity) in before.iter() {
        let now = scene.arena.get_by_id(entity.id()).unwrap();
        assert_eq!(
            (now.name(), now.properties()),
            (entity.name(), entity.properties())
        );
        assert_eq!(LayerStyle::of(now), LayerStyle::of(entity));
    }
}

#[test]
fn wires_never_run_in_a_circle() {
    let mut scene = Scene::new([16, 16], None, false);
    let canvas = scene.nodes().graph().nodes().next().unwrap().0;
    let output = scene.nodes().output().unwrap();
    let [first, second] = [(); 2].map(|()| scene.add(Kind::Blur, None));
    scene.link(canvas, first, "image");
    scene.link(first, second, "image");
    let edits = scene.history.depth();
    for (from, to, input) in [
        (second, first, "image"),
        (first, first, "image"),
        (output, first, "image"),
        (canvas, first, "top"),
    ] {
        assert!(scene.nodes().link(from, to, input).is_err(), "{from} {to}");
    }
    assert_eq!(scene.history.depth(), edits);
    // One wire goes in, any number come out.
    scene.link(canvas, second, "image");
    assert_eq!(
        scene
            .nodes()
            .graph()
            .input_link(second, "image")
            .unwrap()
            .from,
        canvas
    );
    assert!(scene.nodes().remove(output).is_none());
    let off = scene.nodes().unlink(output, "image").unwrap();
    scene.apply(off);
    assert_eq!(scene.nodes().problem(output), Some(Problem::NoInput));
    assert!(
        !active(&scene.arena, scene.picture),
        "then it is the canvas"
    );
}

#[test]
fn a_preview_is_small_keeps_its_sources_and_stops_when_told() {
    let mut scene = Scene::new([400, 300], None, false);
    let ball = scene.layer("Ball", |x, y| match (x, y) {
        (100..300, 100..200) => [0.2, 0.6, 1., 1.],
        _ => [0.; 4],
    });
    let layer = scene.add(Kind::Layer, Some(ball));
    let blur = scene.add(Kind::Blur, None);
    scene.link(layer, blur, "image");
    scene.set(blur, &[("radius", 16.)]);
    let look = |scene: &Scene, kept: &mut Kept, stop: &dyn Fn() -> bool| {
        let view = scene.view(blur);
        Renderer::new(&scene.arena, scene.picture, PLAIN).preview(&view, 4, 1., kept, stop)
    };
    let mut kept = Kept::default();
    let (small, size) = look(&scene, &mut kept, &|| false).unwrap();
    assert_eq!(size, [100, 75]);
    // As blurred as the export, only smaller.
    let whole = scene.seen(blur);
    for (x, y) in [(50, 37), (24, 37), (50, 23), (77, 50)] {
        let at = (y * 100 + x) as usize * 4;
        let [_, _, b, a] = whole[(y * 4 + 2) as usize * 400 + x as usize * 4 + 2];
        let under = crate::composite::checker(x, y);
        let wanted = b * a + under * (1. - a);
        let there = f32::from(small[at + 2]) / 255.;
        assert!((wanted - there).abs() < 0.05, "{x} {y}: {wanted} {there}");
    }
    // A slider further down draws no layer again.
    assert_eq!(kept.sources(), 1);
    let first = kept.first();
    scene.set(blur, &[("radius", 30.)]);
    let (softer, _) = look(&scene, &mut kept, &|| false).unwrap();
    assert_ne!(softer, small);
    assert!(std::ptr::eq(first, kept.first()));
    // A stroke does.
    for pixel in doc::raster_mut(&mut scene.arena, ball)
        .unwrap()
        .bytes_mut()
        .unwrap()[..400 * 40 * 4]
        .as_chunks_mut::<4>()
        .0
    {
        *pixel = [255, 0, 0, 255];
    }
    let drawn = look(&scene, &mut kept, &|| false).unwrap().0;
    assert!(drawn != softer, "a stroke shows");

    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        asked.get() > 1
    };
    assert!(look(&scene, &mut Kept::default(), &stop).is_none());
    assert_eq!(asked.get(), 2, "it stops at once");
}

#[test]
fn a_copy_of_a_page_has_a_graph_of_its_own() {
    let mut scene = Scene::new([20, 20], None, false);
    let (make, story) = crate::story::begin(&scene.arena, scene.picture);
    scene.apply(make);
    let ink = scene.layer("Ink", |_, _| [0., 0., 0., 1.]);
    let node = scene.add(Kind::Layer, Some(ink));
    scene.show(node);
    let (edit, copy) = crate::story::duplicate_page(&scene.arena, story, scene.picture).unwrap();
    scene.apply(edit);
    let theirs = Nodes::of(&scene.arena, copy);
    assert_ne!(theirs.id(), scene.nodes().id());
    assert_eq!(theirs.problem(node), None);
    assert_ne!(theirs.layer(node), Some(ink));
    assert_eq!(
        flatten(&scene.arena, copy, PLAIN, None).unwrap(),
        scene.flat()
    );
}

#[test]
fn a_graph_goes_to_another_shot_and_finds_its_layers_by_name() {
    let mut scene = Scene::new([32, 32], Some(Color::srgb8(20, 30, 60)), false);
    let sign = scene.layer("Sign", |x, _| [1., 0.2, 0.6, if x < 9 { 1. } else { 0. }]);
    let rain = scene.layer("Rain", |x, y| [1., 1., 1., f32::from((x + y) % 7 == 0)]);
    let timeline = anim::new_timeline(&scene.arena, scene.picture, 10, 12);
    scene.apply(timeline);
    assert!(scene.nodes().setup().is_none(), "nothing to take along yet");

    let lit = scene.add(Kind::Layer, Some(sign));
    let glow = scene.add(Kind::Glow, None);
    let wet = scene.add(Kind::Layer, Some(rain));
    let merge = scene.add(Kind::Merge, None);
    scene.link(lit, glow, "image");
    scene.link(glow, merge, "bottom");
    let picture = RasterTile2D::from_bytes(2, 1, PixelFormat::Rgba8, vec![255; 8]).unwrap();
    let (edit, file) = scene.nodes().add_file([0.; 2], "moon.png", picture);
    scene.apply(edit);
    scene.link(file, merge, "top");
    scene.show(merge);
    let at = |frame| Time::from_frames(frame, Rate::new(10, 1));
    let edit = scene.nodes().key_here(glow, at(2), Ease::Linear);
    scene.apply(edit);
    let radius = Kind::Glow.knobs()[1];
    let edit = scene
        .nodes()
        .set(glow, &[(radius.name, 30.)], Some(at(6)), Ease::Linear);
    scene.apply(edit);
    scene.apply(Edit::new("Rename").then(sue_core::txn::Rename::new(sign, "Neon")));
    let setup = scene.nodes().setup().unwrap();
    let first = scene.picture;
    let own = scene.flat();

    // The other shot has the sign and no rain, and a graph to lose.
    let (edit, second) = doc::create(&doc::NewPicture {
        width: 32,
        height: 32,
        ..Default::default()
    })
    .unwrap();
    scene.apply(edit);
    scene.picture = second;
    let neon = scene.layer("Neon", |_, y| [0.2, 1., 0.4, if y < 9 { 1. } else { 0. }]);
    scene.add(Kind::Blur, None);
    let stranger = RasterTile2D::from_bytes(1, 1, PixelFormat::Rgba8, vec![9; 4]).unwrap();
    let (edit, _) = scene.nodes().add_file([0.; 2], "old.png", stranger);
    scene.apply(edit);
    let gone = entities(&scene.arena, second);
    let before = scene.arena.clone();

    let edit = scene.nodes().replace(&setup);
    scene.apply(edit);
    let nodes = scene.nodes();
    assert_eq!(nodes.layer(lit), Some(neon));
    assert_eq!(nodes.problem(lit), None);
    assert_eq!(nodes.layer(wet), None);
    assert_eq!(nodes.name(wet), "Rain");
    assert!(nodes.problem(wet).is_some());
    assert_eq!(nodes.problem(file), None);
    assert_ne!(nodes.file(file), Nodes::of(&scene.arena, first).file(file));
    assert_eq!(nodes.keys(glow), [at(2), at(6)]);
    assert_eq!(nodes.value(glow, &radius, Some(at(6))), 30.);
    assert!(gone.iter().all(|id| scene.arena.get_by_id(*id).is_err()));
    assert_ne!(scene.flat(), own);

    // Neither changes with the other, and one Undo brings the old one back.
    scene.set(glow, &[("strength", 0.)]);
    assert_eq!(flatten(&scene.arena, first, PLAIN, None).unwrap(), own);
    scene.history.undo(&mut scene.arena).unwrap();
    scene.history.undo(&mut scene.arena).unwrap();
    for id in entities(&before, second) {
        let now = scene.arena.get_by_id(id).unwrap();
        assert_eq!(now.ext::<NodeGraph>(), before.get_by_id(id).unwrap().ext());
    }

    // It is there after the shot it came from is gone.
    let edit = scene.nodes().replace(&setup);
    scene.apply(edit);
    assert_eq!(scene.nodes().problem(file), None);
}

#[test]
fn a_skipped_node_gives_on_what_went_into_it() {
    let mut scene = Scene::new([64, 48], None, true);
    let bottom = scene.layer("Bottom", |x, y| ramp(y + 3, x));
    let top = scene.layer("Top", ramp);
    let [under, over] = [bottom, top].map(|layer| scene.add(Kind::Layer, Some(layer)));
    let [merge, blur, mask] = [Kind::Merge, Kind::Blur, Kind::Mask].map(|kind| {
        let key = scene.add(kind, None);
        assert!(scene.nodes().can_skip(key) && !scene.nodes().skipped(key));
        key
    });
    let output = scene.nodes().output().unwrap();
    scene.link(under, merge, "bottom");
    scene.link(over, merge, "top");
    scene.link(merge, blur, "image");
    scene.show(blur);
    let before = scene.nodes().graph().clone();
    let [plain, merged, all] = [under, merge, output].map(|key| scene.seen(key));

    // The one, then both. Everything after them goes on.
    let skip = |scene: &mut Scene, keys: &[NodeKey], skip: bool| {
        let edit = scene.nodes().skip(keys, skip, "Look");
        scene.apply(edit);
    };
    skip(&mut scene, &[blur], true);
    assert!(scene.nodes().skipped(blur));
    assert_eq!(scene.seen(output), merged);
    assert_eq!(scene.seen(blur), merged, "its preview shows what goes on");
    skip(&mut scene, &[merge, output], true);
    assert!(!scene.nodes().skipped(output), "the Output always works");
    assert_eq!(scene.seen(output), plain);
    skip(&mut scene, &[blur], false);
    assert_ne!(scene.seen(output), plain);
    assert_ne!(scene.seen(output), all);
    skip(&mut scene, &[merge], false);
    assert_eq!(scene.seen(output), all);
    assert_eq!(*scene.nodes().graph(), before, "nothing is left behind");

    // A mask that is skipped hides nothing, a layer that is shows nothing.
    let edit = scene.nodes().set_by_alpha(mask, true);
    scene.apply(edit);
    scene.link(under, mask, "image");
    scene.link(mask, merge, "mask");
    assert_ne!(scene.seen(merge), merged);
    skip(&mut scene, &[mask], true);
    assert_eq!(scene.seen(merge), merged);
    skip(&mut scene, &[over], true);
    close(&scene.seen(merge), &plain, 1e-6, "only the bottom");
    assert!(scene.nodes().plan(over, None).is_none());

    // With everything skipped down to the canvas an export is the canvas.
    let canvas = scene.nodes().graph().nodes().next().unwrap().0;
    scene.link(canvas, blur, "image");
    assert!(active(&scene.arena, scene.picture));
    skip(&mut scene, &[blur], true);
    assert!(!active(&scene.arena, scene.picture));
}

#[test]
fn a_group_changes_no_picture_and_goes_along_with_the_graph() {
    let mut scene = Scene::new([64, 48], None, false);
    scene.layer("Drawing", ramp);
    let blur = scene.add(Kind::Blur, None);
    let canvas = scene.nodes().graph().nodes().next().unwrap().0;
    scene.link(canvas, blur, "image");
    scene.show(blur);
    let parts = |scene: &Scene| {
        let nodes = scene.nodes();
        let all = nodes.graph().nodes().map(|(key, node)| (key, node.clone()));
        let links = nodes.graph().links().cloned();
        (all.collect::<Vec<_>>(), links.collect::<Vec<_>>())
    };
    let before = (scene.flat(), parts(&scene));

    let (edit, group) = scene.nodes().add_group([-20., 10.], [300., 200.]);
    scene.apply(edit);
    let nodes = scene.nodes();
    assert!(nodes.is_group(group) && !nodes.is_group(blur));
    assert!(!nodes.can_skip(group) && nodes.problem(group).is_none());
    assert_eq!(nodes.group_size(group), Some([300., 200.]));
    assert_eq!(nodes.group_size(blur), None);
    assert_eq!(nodes.name(group), "Group");
    assert!(nodes.rename_group(blur, "Fog").is_none());
    let edit = nodes.rename_group(group, " Fog ").unwrap();
    scene.apply(edit);
    assert_eq!(scene.nodes().name(group), "Fog");
    assert!(scene.nodes().rename_group(group, "Fog").is_none());
    let ops = Nodes::group_at(group, [5., 6.], [400., 1.]);
    let edit = scene.nodes().change("Resize".to_owned(), ops);
    scene.apply(edit);
    assert_eq!(scene.nodes().group_size(group), Some([400., 40.]));
    assert_eq!(scene.flat(), before.0);
    // An empty name is the name every group has.
    let edit = scene.nodes().rename_group(group, "  ").unwrap();
    scene.apply(edit);
    assert_eq!(scene.nodes().name(group), "Group");

    // It is in the copy for another shot.
    let setup = scene.nodes().setup().unwrap();
    let edit = scene.nodes().replace(&setup);
    scene.apply(edit);
    assert_eq!(scene.nodes().group_size(group), Some([400., 40.]));

    // Deleted, the nodes in it stay as they are.
    let edit = scene.nodes().remove(group).unwrap();
    scene.apply(edit);
    assert_eq!(parts(&scene), before.1);
}
