use sue_core::{Color, PixelFormat, RasterTile2D, ReversibleTransaction, Time};

use super::*;
use crate::anim::motion;
use crate::three::{Placement, View3D};

struct Scene {
    arena: Arena,
    picture: EntityId,
    size: [u32; 2],
}

impl Scene {
    fn new(size: [u32; 2], paper: Option<Color>) -> Self {
        let (mut edit, picture) = doc::create_with_layers(
            &doc::NewPicture {
                width: size[0],
                height: size[1],
                paper,
                ..doc::NewPicture::default()
            },
            vec![("Base".to_owned(), tile(size, |_, _| [0; 4]))],
        )
        .unwrap();
        let mut arena = Arena::new();
        edit.apply(&mut arena).unwrap();
        Self {
            arena,
            picture,
            size,
        }
    }

    fn apply(&mut self, mut edit: impl ReversibleTransaction<Arena>) {
        edit.apply(&mut self.arena).unwrap();
    }

    fn set(&mut self, id: EntityId, key: &str, value: impl Into<sue_core::Value>) {
        self.apply(doc::set(id, key, value));
    }

    fn layer(&mut self, name: &str, color: impl Fn(u32, u32) -> [u8; 4]) -> EntityId {
        let tile = tile(self.size, color);
        let (add, id) =
            doc::add_layer_pixels(&self.arena, self.picture, None, name.to_owned(), tile).unwrap();
        self.apply(add);
        id
    }

    /// A camera with a colored sheet and a clay cube with everything on.
    fn world(&mut self) -> [EntityId; 3] {
        let (make, camera) = world::create(&self.arena, self.picture, None).unwrap();
        self.apply(make);
        let (add, sheet) = world::add_plane(&self.arena, self.picture, camera).unwrap();
        self.apply(add);
        let size = self.size;
        let art = tile(size, |x, y| [200, (x * 2) as u8, (y * 2) as u8, 255]);
        *doc::raster_mut(&mut self.arena, sheet).unwrap() = art;
        let (add, cube) = world::add_object(&self.arena, self.picture, camera, 0).unwrap();
        self.apply(add);
        let view = View3D {
            style: 2,
            line_width: 2.5,
            line_color: [20, 40, 160],
            line_opacity: 0.8,
            fog: 0.3,
            fog_height: 0.8,
            shadows: true,
            floor: true,
            light_height: 30.,
            ..View3D::default()
        };
        for (name, value) in view.values() {
            self.set(cube, name, value);
        }
        for (id, position, scale) in [(sheet, [0., 0., -0.8], 0.8), (cube, [0.1, 0., 0.2], 0.5)] {
            let place = Placement {
                position,
                turn: [15., 25., 0.],
                scale,
            };
            let place = world::place(&self.arena, camera, id, &place).unwrap();
            self.apply(place);
        }
        let light = world::lighting::Light {
            enabled: true,
            ambient: 0.2,
            ..Default::default()
        };
        let light = world::lighting::set(&self.arena, camera, &light).unwrap();
        self.apply(light);
        [camera, sheet, cube]
    }

    fn file(&self, export: Export) -> File {
        openexr::read(&encode(&self.arena, self.picture, &export).unwrap()).unwrap()
    }

    /// What Sue itself shows, as an OpenEXR file would have it.
    fn flat(&self, view: Option<&FrameView>) -> Vec<[f32; 4]> {
        let options = RenderOptions {
            paper: true,
            drafts: false,
        };
        openexr::pixels(&flatten_view(&self.arena, self.picture, options, view).unwrap()).unwrap()
    }
}

fn tile([width, height]: [u32; 2], color: impl Fn(u32, u32) -> [u8; 4]) -> RasterTile2D {
    let bytes = (0..width * height).flat_map(|index| color(index % width, index / width));
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, bytes.collect()).unwrap()
}

fn channel<'a>(file: &'a File, name: &str) -> &'a Samples {
    let mut channels = file.parts[0].channels.iter();
    let found = channels.find(|channel| channel.name == name);
    &found.unwrap_or_else(|| panic!("no channel {name}")).samples
}

fn color(file: &File, layer: &str) -> Vec<[f32; 4]> {
    let names = ["R", "G", "B", "A"].map(|end| match layer {
        "" => end.to_owned(),
        layer => format!("{layer}.{end}"),
    });
    let channels = names.map(|name| channel(file, &name));
    let count = file.window.width as usize * file.window.height as usize;
    (0..count)
        .map(|index| channels.map(|samples| samples.get(index)))
        .collect()
}

/// The names of the layers in the file.
fn names(file: &File) -> Vec<&str> {
    let mut names: Vec<&str> = file.parts[0]
        .channels
        .iter()
        .map(|channel| channel.name.rsplit_once('.').map_or("", |(name, _)| name))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The largest difference, as a part of the larger value.
fn close(a: &[[f32; 4]], b: &[[f32; 4]], within: f32) {
    assert_eq!(a.len(), b.len());
    for (index, (a, b)) in a.iter().zip(b).enumerate() {
        for (a, b) in a.iter().zip(b) {
            let near = (a - b).abs() <= within * a.abs().max(b.abs()).max(1e-3);
            assert!(near, "pixel {index}: {a} and {b}");
        }
    }
}

const HALF: f32 = 1.0 / 2048.0;

#[test]
fn layers_stand_beside_the_finished_picture() {
    let mut scene = Scene::new([6, 4], Some(Color::srgb8(255, 255, 255)));
    let base = scene.layer("In.k", |x, _| [200, 0, 0, if x < 3 { 255 } else { 102 }]);
    scene.set(base, picture::OPACITY, 0.5);
    let clipped = scene.layer("Shade", |_, _| [0, 90, 200, 255]);
    scene.set(clipped, picture::CLIP, true);
    scene.set(clipped, picture::BLEND, "multiply");
    let hidden = scene.layer("Hidden", |_, _| [9, 9, 9, 255]);
    scene.set(hidden, picture::VISIBLE, false);
    let draft = scene.layer("Rough", |_, _| [9, 9, 9, 255]);
    scene.set(draft, picture::DRAFT, true);
    let inner = scene.layer("Inner", |x, y| [30, 160, 60, if x == y { 255 } else { 0 }]);
    let (edit, folder) = doc::new_folder(&scene.arena, scene.picture, Some(inner), true);
    scene.apply(edit);
    scene.arena.get_by_id_mut(folder).unwrap().set_name("In.k");
    let (edit, _) = doc::new_correction(
        &scene.arena,
        scene.picture,
        Some(folder),
        "Invert",
        "invert",
    );
    scene.apply(edit);

    let file = scene.file(Export::default());
    assert_eq!(names(&file), [""]);
    assert_eq!(file.colors, Some(REC709));
    assert_eq!((file.rate, file.frame), (None, None));
    close(&color(&file, ""), &scene.flat(None), HALF);

    let export = Export {
        layers: true,
        ..Export::default()
    };
    let file = scene.file(export);
    let paper = doc::layers(&scene.arena, scene.picture)[0].name.clone();
    let mut wanted = vec!["", "Base", "In_k", "In_k 2", "Shade", paper.as_str()];
    wanted.sort_unstable();
    assert_eq!(names(&file), wanted);
    close(&color(&file, ""), &scene.flat(None), HALF);
    let red = openexr::linear([200.0 / 255.0, 0.0, 0.0, 1.0])[0];
    let shown = color(&file, "In_k");
    close(&shown[..1], &[[red * 0.5, 0.0, 0.0, 0.5]], 0.01);
    close(&shown[4..5], &[[red * 0.2, 0.0, 0.0, 0.2]], 0.01);
    // In its own colors, no larger than what it is clipped to.
    let [r, g, b, a] = color(&file, "Shade")[4];
    let [_, green, blue, _] = openexr::linear([0.0, 90.0 / 255.0, 200.0 / 255.0, 1.0]);
    close(
        &[[r, g, b, a]],
        &[[0.0, green * 0.2, blue * 0.2, 0.2]],
        0.01,
    );
    let inner = color(&file, "In_k 2");
    assert_eq!((inner[0][3], inner[1]), (1.0, [0.0; 4]));

    // A program that works in linear light lays them over a gray.
    let over: Vec<f32> = shown
        .iter()
        .map(|[r, .., a]| r + 0.18 * (1.0 - a))
        .collect();
    assert!((over[0] - (red * 0.5 + 0.09)).abs() < 1e-3);
    assert!((over[4] - (red * 0.2 + 0.144)).abs() < 1e-3);

    // Sue reads its own file with the layers where they were.
    let back = file.picture("Picture", 0.0).unwrap();
    let layers: Vec<(&str, bool)> = back
        .layers
        .iter()
        .map(|layer| (layer.name.as_str(), layer.visible))
        .collect();
    assert_eq!(
        layers,
        [
            ("Picture", true),
            (paper.as_str(), false),
            ("Base", false),
            ("In_k", false),
            ("Shade", false),
            ("In_k 2", false),
        ]
    );
    assert_eq!(back.layers[3].tile.bytes().unwrap()[..4], [200, 0, 0, 128]);
}

#[test]
fn the_lights_of_a_world_add_up_to_its_layer() {
    let mut scene = Scene::new([96, 80], None);
    let [camera, sheet, cube] = scene.world();
    let export = Export {
        layers: true,
        world: true,
        ..Export::default()
    };
    let check = |scene: &Scene, alone: bool| {
        let file = scene.file(export);
        let layer = color(&file, "World Space");
        let mut sum = vec![[0.0; 4]; layer.len()];
        for name in LIGHTS {
            let pass = color(&file, name);
            // Everything has a part in this picture.
            let strong = pass
                .iter()
                .filter(|p| p[..3].iter().any(|v| v.abs() > 0.05));
            assert!(strong.count() > 20, "{name}");
            for (sum, value) in sum.iter_mut().zip(pass) {
                *sum = std::array::from_fn(|index| sum[index] + value[index]);
            }
        }
        // Each of the four parts is rounded once.
        for (a, b) in sum.as_flattened().iter().zip(layer.as_flattened()) {
            assert!((a - b).abs() <= 2.5 * HALF, "{a} {b}");
        }
        if alone {
            close(&layer, &color(&file, ""), HALF);
        }
        file
    };
    let file = check(&scene, true);
    assert_eq!(channel(&file, "Z").get(0), FAR);
    assert!(matches!(channel(&file, "Z"), Samples::Float(_)));
    let ids = crypto::names(&scene.arena, scene.picture, camera);
    assert_eq!(
        ids.iter().map(|(id, ..)| *id).collect::<Vec<_>>(),
        [sheet, cube]
    );
    let codes = channel(&file, "CryptoObject00.R");
    let covers = channel(&file, "CryptoObject00.G");
    let (mut seen, mut most) = (HashSet::new(), 0.0_f32);
    for index in 0..96 * 80 {
        most = most.max(covers.get(index));
        if covers.get(index) > 0.0 {
            seen.insert(codes.get(index).to_bits());
        }
    }
    assert_eq!(seen, ids.iter().map(|(_, _, id)| *id).collect());
    assert_eq!(most, 1.0);
    assert!(file.texts.iter().any(|(key, value)| {
        key == "cryptomatte/3ae39a5/manifest" && value.contains(&format!("{:08x}", ids[0].2))
    }));

    // The same with all a layer can do to what the camera sees.
    scene.set(camera, picture::OPACITY, 0.6);
    scene.set(camera, picture::BLEND, "multiply");
    let (mask, _) = doc::new_mask(&scene.arena, camera, |x, _| x as f32 / 96.0).unwrap();
    scene.apply(mask);
    scene.layer("Over", |x, _| [0, 0, 0, if x > 70 { 255 } else { 0 }]);
    let file = check(&scene, false);
    let covers = channel(&file, "CryptoObject00.G");
    let index = 40 * 96 + 48;
    assert!((covers.get(index) - 0.3).abs() < 0.01);
    assert!((color(&file, "World Space")[index][3] - 0.3).abs() < 0.01);
}

#[test]
fn frames_have_the_same_channels_and_their_own_motion() {
    let mut scene = Scene::new([64, 64], None);
    let [_, sheet, _] = scene.world();
    let timeline = anim::new_timeline(&scene.arena, scene.picture, 24, 3);
    scene.apply(timeline);
    let rate = anim::timeline(&scene.arena, scene.picture).unwrap().rate;
    for (frame, x) in [(0, 0.0), (2, 1.0)] {
        let place = Placement {
            position: [x, 0., -0.8],
            ..Placement::default()
        };
        let time = Time::from_frames(frame, rate);
        let key = motion::key_placement(&scene.arena, sheet, time, &place, motion::Ease::Linear);
        scene.apply(key);
    }
    let files = [0, 1, 2].map(|frame| {
        scene.file(Export {
            frame: Some(frame),
            layers: true,
            world: true,
            ..Export::default()
        })
    });
    let retimed = scene.file(Export {
        frame: Some(0),
        rate: Some(sue_core::Rate::FPS_29_97),
        ..Export::default()
    });
    assert_eq!(retimed.rate, Some([30_000, 1001]));
    let index = 5 * 64 + 40;
    for (number, file) in files.iter().enumerate() {
        assert_eq!(names(file), names(&files[0]));
        assert_eq!(file.rate, Some([24, 1]));
        assert_eq!(file.frame, Some(number as i32 + 1));
        let view = anim::frame_view(
            &scene.arena,
            scene.picture,
            number as u32,
            None,
            Some(false),
        );
        close(&color(file, ""), &scene.flat(view.as_ref()), HALF);
        let [x, y] = ["X", "Y"].map(|axis| channel(file, &format!("{MOTION}.{axis}")).get(index));
        // Half a unit. The canvas is three wide four units away, and the
        // sheet is 0.8 behind that.
        let wide = if number < 2 {
            64.0 / 6.0 * 4.0 / 4.8
        } else {
            0.0
        };
        assert!(
            (x - wide).abs() < 0.01 && y.abs() < 0.01,
            "{number}: {x} {y}"
        );
    }
    assert!(
        encode(
            &Scene::new([8, 8], None).arena,
            scene.picture,
            &Export::default()
        )
        .is_err()
    );
}

#[test]
fn a_part_of_the_canvas_at_another_size() {
    let mut scene = Scene::new([8, 6], None);
    scene.layer("Dots", |x, y| {
        [255, 255, 255, if (x + y) % 2 == 0 { 255 } else { 0 }]
    });
    let file = scene.file(Export {
        area: Some([4, 2, 6, 4]),
        ..Export::default()
    });
    assert_eq!(file.window, Window::of(6, 4));
    let (whole, part) = (scene.flat(None), color(&file, ""));
    assert_eq!(part[..4], whole[2 * 8 + 4..2 * 8 + 8]);
    assert_eq!(part[4..6], [[0.0; 4]; 2], "past the canvas");
    let small = scene.file(Export {
        scale: 50,
        ..Export::default()
    });
    assert_eq!(small.window, Window::of(4, 3));
    close(&color(&small, ""), &[[0.5; 4]; 12], HALF);
    let large = scene.file(Export {
        scale: 200,
        ..Export::default()
    });
    assert_eq!(large.window, Window::of(16, 12));
    assert_eq!(
        color(&large, "")[..4],
        [[1.0; 4], [1.0; 4], [0.0; 4], [0.0; 4]]
    );
}

#[test]
fn more_than_a_file_holds_is_refused_before_it_is_drawn() {
    let mut scene = Scene::new([4, 4], None);
    for index in 0..260 {
        scene.layer(&format!("{index}"), |_, _| [0; 4]);
    }
    let export = Export {
        layers: true,
        ..Export::default()
    };
    let error = encode(&scene.arena, scene.picture, &export).unwrap_err();
    assert_eq!(error, "the OpenEXR file is too large");
    assert!(encode(&scene.arena, scene.picture, &Export::default()).is_ok());
}
