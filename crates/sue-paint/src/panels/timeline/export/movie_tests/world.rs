//! Snow Pass. A camera move through painted scenery with two model cabins.
//! The only moving drawing is the flurry, keyed on its own layer.

mod lanterns;

use super::{
    Arena, EntityId, MovieForm, Range, ReversibleTransaction, Steps, SueFile, Time, anim, doc,
    movie, write_movie,
};
use crate::three::{Placement, View3D, world};
use anim::motion::{self, Ease};
use sue_core::txn::{Rename, SetProperty};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Shader,
    SpreadMode, Transform,
};

const SIZE: [u32; 2] = [768, 432];
const INK: u32 = 0x182039;
const LIGHT: u32 = 0xfff1d8;

fn rgb(ink: u32) -> Color {
    let [_, r, g, b] = ink.to_be_bytes();
    Color::from_rgba8(r, g, b, 255)
}

struct Sheet {
    pixels: Pixmap,
    transform: Transform,
}

impl Sheet {
    // Keep drawing coordinates in the home view. Leave extra scenery
    // beyond the edges for the camera to reveal as it turns.
    fn new(bleed: f32) -> Self {
        let k = 1. / bleed;
        Self {
            pixels: Pixmap::new(SIZE[0], SIZE[1]).unwrap(),
            transform: Transform::from_row(k, 0., 0., k, 384. * (1. - k), 216. * (1. - k)),
        }
    }

    fn fill(&mut self, path: PathBuilder, shader: Shader<'_>) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        self.pixels.fill_path(
            &path.finish().unwrap(),
            &paint,
            FillRule::Winding,
            self.transform,
            None,
        );
    }

    fn polygon(xy: &[i16]) -> PathBuilder {
        let (points, tail) = xy.as_chunks::<2>();
        assert!(tail.is_empty());
        let mut path = PathBuilder::new();
        path.move_to(points[0][0].into(), points[0][1].into());
        for &[x, y] in &points[1..] {
            path.line_to(x.into(), y.into());
        }
        path.close();
        path
    }

    fn cut(&mut self, color: u32, xy: &[i16]) {
        self.fill(Self::polygon(xy), Shader::SolidColor(rgb(color)));
    }

    fn wash(&mut self, y: f32, end: f32, colors: [u32; 3], xy: &[i16]) {
        let stops = colors
            .into_iter()
            .zip([0., 0.55, 1.])
            .map(|(ink, t)| GradientStop::new(t, rgb(ink)))
            .collect();
        self.fill(
            Self::polygon(xy),
            LinearGradient::new(
                Point::from_xy(0., y),
                Point::from_xy(0., end),
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            )
            .unwrap(),
        );
    }

    fn dot(&mut self, color: u32, x: f32, y: f32, radius: f32) {
        let mut path = PathBuilder::new();
        path.push_circle(x, y, radius);
        self.fill(path, Shader::SolidColor(rgb(color)));
    }

    fn sky(&mut self) {
        self.wash(
            -10.,
            230.,
            [0x454f88, 0xf28e90, 0xffd793],
            &[-150, -90, 920, -90, 920, 520, -150, 520],
        );
        self.dot(0xffe8ac, 388., 153., 70.);
        self.dot(0xfff4ce, 388., 153., 66.);
        for (x, y, w, h) in [
            (53, 73, 122, 5),
            (214, 108, 134, 8),
            (287, 120, 88, 3),
            (445, 94, 144, 5),
            (392, 173, 203, 6),
            (622, 64, 134, 4),
        ] {
            self.cut(
                0xffc09c,
                &[
                    x,
                    y,
                    x + w / 3,
                    y - h / 2,
                    x + w / 2,
                    y - h,
                    x + 3 * w / 4,
                    y - 2,
                    x + w,
                    y,
                    x + w / 3,
                    y + 1,
                ],
            );
        }
        // Three geese turning over the pass.
        for (x, y, w) in [(375, 116, 13), (350, 104, 9), (334, 95, 6)] {
            self.cut(
                0x493758,
                &[
                    x - w,
                    y - 3,
                    x - w / 2,
                    y - 3,
                    x,
                    y,
                    x + w / 2,
                    y - 5,
                    x + w,
                    y - 6,
                    x,
                    y + 3,
                ],
            );
        }
    }

    fn peaks(&mut self) {
        self.wash(
            92.,
            269.,
            [0xa05f82, 0xe38b90, 0xffcf9e],
            &[
                -150, 60, 210, 160, 270, 127, 285, 137, 295, 134, 344, 179, 378, 164, 405, 188,
                474, 126, 487, 132, 534, 91, 646, 140, 920, 44, 920, 330, -150, 330,
            ],
        );
        self.cut(
            0xffcdab,
            &[
                474, 126, 487, 132, 534, 91, 502, 140, 505, 126, 461, 162, 477, 137, 438, 161,
            ],
        );
        self.cut(
            0xffd2af,
            &[
                270, 127, 285, 137, 295, 134, 344, 179, 301, 157, 300, 166, 285, 146, 286, 155,
            ],
        );
        self.wash(
            70.,
            278.,
            [0x433963, 0x86608a, 0xf5938a],
            &[
                -150, 92, 60, 137, 145, 54, 164, 70, 179, 73, 217, 110, 237, 113, 294, 168, 324,
                174, 395, 224, 471, 182, 484, 183, 545, 137, 561, 140, 644, 76, 672, 94, 700, 90,
                765, 142, 920, 116, 920, 320, -150, 320,
            ],
        );
        self.cut(
            0xffb59b,
            &[
                145, 54, 164, 70, 179, 73, 217, 110, 237, 113, 294, 168, 224, 131, 229, 141, 178,
                99, 187, 120, 146, 82, 122, 111,
            ],
        );
        self.cut(
            0xe98285,
            &[145, 54, 170, 90, 161, 86, 187, 120, 146, 82, 122, 111],
        );
        self.cut(
            0xffccab,
            &[
                644, 76, 612, 135, 616, 116, 576, 169, 582, 145, 545, 185, 562, 146, 502, 181, 545,
                137, 561, 140,
            ],
        );
        self.cut(0x9e6388, &[644, 76, 656, 122, 651, 115, 663, 141, 627, 123]);
    }

    fn fir(&mut self, x: i16, base: i16, h: i16, shade: u32, snow: u32) {
        let top = base - h;
        let t = (h / 60).max(1);
        self.cut(shade, &[x - t, base, x, top, x + t, base]);
        for i in 1..=6 {
            let y = top + h * (i + 1) / 8;
            let w = (h * (i + 1) / 40).max(1);
            let b = y - h / 4;
            self.cut(
                shade,
                &[
                    x,
                    b,
                    x + w / 2,
                    y - h / 11,
                    x + w,
                    y,
                    x + w / 3,
                    y - h / 52,
                    x + w / 2,
                    y + h / 47,
                    x,
                    y - h / 40,
                    x - w,
                    y + 2,
                    x - w / 2,
                    y - h / 12,
                ],
            );
            if h > 44 {
                self.cut(
                    snow,
                    &[
                        x,
                        b,
                        x - w / 5,
                        y - h / 8,
                        x - w * 2 / 3,
                        y - h / 16,
                        x - w / 2,
                        y - h / 20,
                        x - w,
                        y + 2,
                        x - w / 2,
                        y - h / 12,
                    ],
                );
            }
        }
    }

    fn woods(&mut self) {
        for (level, clr) in [(0, 0x74547c), (1, 0x4a4469)] {
            for i in 0..105 {
                let x: i16 = i * 10 - 144;
                let slope = (x - 378).abs() / 5;
                let y = 288 + level * 14 - slope;
                self.cut(
                    clr,
                    &[x - 10, y - 6, x + 10, y - 6, x + 10, 336, x - 10, 336],
                );
                self.fir(x, y, 13 + (i * 31 + level * 13) % 23 + slope / 6, clr, clr);
            }
        }
        for (x, y, h) in [
            (86, 292, 158),
            (124, 290, 98),
            (153, 284, 67),
            (454, 289, 54),
            (564, 281, 107),
            (684, 280, 130),
            (710, 282, 186),
            (750, 295, 140),
        ] {
            self.fir(x, y, h, 0x323457, 0x967a9f);
        }
        self.cut(
            0xb993b5,
            &[
                -150, 255, 177, 276, 328, 269, 401, 280, 562, 268, 920, 269, 920, 520, -150, 520,
            ],
        );
    }

    fn drifts(&mut self) {
        self.wash(
            269.,
            428.,
            [0xffe1ca, 0xd2c4da, 0x897fa8],
            &[
                -150, 279, 62, 259, 196, 284, 300, 287, 440, 277, 554, 282, 695, 275, 920, 251,
                920, 520, -150, 520,
            ],
        );
        self.cut(
            0xd3a9bc,
            &[
                431, 287, 479, 280, 535, 282, 570, 291, 604, 286, 673, 278, 738, 292, 575, 296,
            ],
        );
        self.cut(
            0xffebcd,
            &[
                173, 292, 413, 284, 377, 289, 532, 285, 420, 297, 363, 301, 503, 299, 300, 316,
                263, 311, 347, 295,
            ],
        );
        self.cut(
            0xb2a2c3,
            &[-150, 271, 56, 276, 205, 296, 136, 297, 235, 313, -150, 337],
        );
        self.cut(
            0xb9abc9,
            &[920, 264, 677, 286, 503, 317, 566, 316, 477, 332, 920, 313],
        );
        self.cut(
            0xf5d5cf,
            &[
                303, 321, 524, 301, 434, 315, 499, 315, 388, 342, 317, 340, 399, 320,
            ],
        );
        self.cut(
            0xf6dad3,
            &[
                -35, 365, 232, 332, 401, 333, 349, 341, 596, 326, 468, 345, 552, 343, 283, 380,
                374, 358,
            ],
        );
        self.cut(
            0x9589b3,
            &[440, 381, 696, 321, 920, 304, 920, 431, 622, 376, 664, 355],
        );
        self.cut(
            0x706da0,
            &[
                -150, 338, 109, 364, 194, 375, 151, 377, 291, 408, 84, 391, -150, 398,
            ],
        );
        for (x, y) in [(202, 357), (178, 363), (154, 373), (121, 381), (96, 393)] {
            self.cut(0x84779f, &[x - 9, y, x + 4, y - 3, x + 9, y, x - 4, y + 2]);
        }
    }

    fn traveler(&mut self) {
        // Long shadow, two gaiters and the little wedge of snow over each boot.
        self.cut(
            0x756990,
            &[130, 373, 223, 344, 272, 340, 295, 344, 194, 365, 202, 359],
        );
        self.cut(
            INK,
            &[
                222, 284, 265, 285, 268, 306, 265, 332, 276, 337, 278, 343, 254, 343, 251, 318,
                246, 304, 234, 324, 231, 338, 240, 342, 240, 347, 216, 347, 221, 323, 225, 309,
            ],
        );
        self.cut(0x515075, &[225, 300, 247, 296, 231, 323, 220, 324]);
        self.cut(0x485275, &[253, 304, 264, 309, 262, 324, 254, 324]);
        self.cut(
            LIGHT,
            &[
                201, 349, 227, 344, 246, 347, 259, 343, 290, 341, 272, 346, 236, 350,
            ],
        );

        // A windblown scarf behind the pack.
        let mut ribbon = PathBuilder::new();
        ribbon.move_to(249., 237.);
        ribbon.cubic_to(198., 241., 201., 197., 158., 212.);
        ribbon.quad_to(143., 219., 130., 209.);
        ribbon.line_to(138., 224.);
        ribbon.cubic_to(190., 207., 188., 250., 243., 247.);
        self.fill(ribbon, Shader::SolidColor(rgb(0xf23f40)));
        self.cut(
            0xab2042,
            &[
                231, 234, 189, 229, 162, 239, 154, 237, 156, 246, 189, 235, 225, 244,
            ],
        );

        // Ear flap, profile, cap, pompom and turned brim.
        self.dot(INK, 250., 220., 19.);
        self.cut(
            0xffb17a,
            &[
                251, 209, 266, 210, 270, 220, 275, 224, 269, 225, 266, 233, 253, 234,
            ],
        );
        self.cut(INK, &[242, 206, 261, 211, 253, 224, 254, 234, 236, 228]);
        self.dot(INK, 265., 219., 1.7);
        self.dot(0xe6604a, 260., 225., 2.8);
        let mut cap = PathBuilder::new();
        cap.move_to(230., 211.);
        cap.cubic_to(230., 185., 262., 181., 268., 207.);
        self.fill(cap, Shader::SolidColor(rgb(0xfcaf38)));
        self.cut(
            0xe45a23,
            &[230, 208, 236, 196, 238, 202, 253, 209, 256, 214, 231, 218],
        );
        self.cut(
            0xffd05c,
            &[227, 208, 244, 209, 268, 204, 271, 212, 239, 217, 228, 216],
        );
        self.dot(LIGHT, 244., 187., 6.);

        // Parka, rucksack with a rolled blanket, and walking pole.
        self.cut(
            0xf68126,
            &[
                230, 237, 257, 235, 267, 244, 266, 275, 273, 293, 252, 299, 207, 296, 220, 254,
            ],
        );
        self.cut(
            0xb43736,
            &[
                212, 273, 239, 252, 243, 283, 259, 287, 234, 290, 257, 296, 210, 296,
            ],
        );
        self.cut(
            0xffce4a,
            &[254, 242, 263, 242, 271, 287, 265, 287, 260, 269],
        );
        self.cut(
            INK,
            &[
                202, 252, 211, 238, 232, 239, 241, 253, 233, 283, 221, 287, 197, 282,
            ],
        );
        self.cut(0x266079, &[202, 258, 222, 261, 218, 282, 199, 278]);
        self.cut(0x4a9a96, &[205, 242, 226, 247, 223, 259, 201, 256]);
        self.dot(0xffbf6d, 213., 258., 2.);
        self.cut(
            0x437590,
            &[209, 233, 233, 236, 235, 243, 228, 248, 206, 243],
        );
        self.dot(INK, 208., 238., 6.);
        self.dot(0x61adb0, 208., 238., 3.);
        self.cut(INK, &[298, 235, 301, 235, 290, 345, 287, 345]);
        self.dot(INK, 299., 236., 3.);
        self.cut(
            0xe15b26,
            &[
                246, 244, 257, 250, 273, 267, 291, 258, 296, 272, 269, 283, 244, 264,
            ],
        );
        self.cut(
            0xffb939,
            &[256, 244, 275, 262, 291, 258, 293, 267, 270, 274, 245, 253],
        );
        self.dot(INK, 296., 262., 7.);
        self.cut(
            0xcd2339,
            &[230, 225, 247, 232, 271, 227, 268, 239, 254, 246, 231, 237],
        );
        self.cut(
            0xff5540,
            &[229, 224, 254, 232, 271, 227, 269, 234, 247, 239, 230, 232],
        );
    }

    fn near(&mut self) {
        for (x, y, h) in [
            (-66, 384, 260),
            (18, 394, 359),
            (87, 405, 192),
            (648, 435, 119),
            (721, 416, 216),
            (807, 439, 395),
        ] {
            self.fir(x, y, h, INK, 0x54537b);
        }
        self.cut(
            0x434975,
            &[
                -150, 290, 49, 361, 92, 388, 278, 421, 372, 434, 559, 408, 691, 361, 920, 301, 920,
                520, -150, 520,
            ],
        );
        self.cut(
            INK,
            &[
                -150, 307, 56, 382, 243, 426, 393, 444, 563, 420, 615, 399, 688, 392, 769, 345,
                920, 326, 920, 520, -150, 520,
            ],
        );
    }

    fn snow(&mut self) {
        let mut seed = 47_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as f32 / 65536.
        };
        for _ in 0..172 {
            let x = next() * 988. - 110.;
            let y = next() * 550. - 59.;
            self.dot(LIGHT, x, y, 0.6 + next().powi(3) * 1.6);
        }
    }
}

fn snow_pass() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut canvas, picture) = doc::create(&doc::NewPicture {
        name: "Snow Pass".into(),
        width: SIZE[0],
        height: SIZE[1],
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    canvas.apply(&mut arena).unwrap();
    let sky = doc::layers(&arena, picture)[0].id;
    let (mut create, camera) = world::create(&arena, picture, Some(sky)).unwrap();
    create.apply(&mut arena).unwrap();
    world::set_facing(&arena, camera, true)
        .unwrap()
        .apply(&mut arena)
        .unwrap();

    // Use the existing blank for the sky. The others start as new drawing
    // planes. Compensate for distance so all seven line up at home.
    let mut first = Some(sky);
    let mut plane = |ar: &mut Arena, name: &str, z: f32, bleed: f32, draw: fn(&mut Sheet)| {
        let (add, layer) = match first.take() {
            Some(id) => (world::attach(ar, picture, camera, id).unwrap(), id),
            None => world::add_plane(ar, picture, camera).unwrap(),
        };
        add.then(Rename::new(layer, name)).apply(ar).unwrap();
        let at = Placement {
            position: [0., 0., z],
            scale: bleed * (4. - z) / 4.,
            ..Placement::default()
        };
        world::place(ar, camera, layer, &at)
            .unwrap()
            .apply(ar)
            .unwrap();
        let mut sheet = Sheet::new(bleed);
        draw(&mut sheet);
        let target = doc::raster_mut(ar, layer).unwrap().bytes_mut().unwrap();
        for (out, src) in target
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(sheet.pixels.pixels())
        {
            let p = src.demultiply();
            *out = [p.red(), p.green(), p.blue(), p.alpha()];
        }
        layer
    };
    plane(&mut arena, "Afterglow", -4.4, 1.18, Sheet::sky);
    plane(&mut arena, "Alpenglow", -2.1, 1.15, Sheet::peaks);
    plane(&mut arena, "Tree line", -1., 1.12, Sheet::woods);

    // Each cabin is a separate solid. The snow in front covers its plinth.
    for (x, y, z, unit, yaw) in [(506., 288., -0.42, 49., 6.), (617., 294., -0.04, 64., -45.)] {
        let (mut add, layer) = world::add_object(&arena, picture, camera, 7).unwrap();
        add.apply(&mut arena).unwrap();
        let per_pixel = (4. - z) * 3. / (4. * SIZE[1] as f32);
        let at = Placement {
            position: [
                (x - 384.) * per_pixel,
                (216. - y + 0.8 * unit) * per_pixel,
                z,
            ],
            turn: [yaw, 0., 0.],
            scale: unit * per_pixel,
        };
        let mut place = world::place(&arena, camera, layer, &at).unwrap();
        let light = View3D {
            line_color: [53, 45, 75],
            line_width: 1.2,
            light: -56.,
            ambient: 0.23,
            ..View3D::default()
        };
        for edit in light.edits(layer) {
            place = place.then(edit);
        }
        // A two-color layer treatment ties the lit walls and the shaded
        // eaves to the same evening palette as the painted hills.
        place = place
            .then(SetProperty::new(layer, crate::effects::COLOR, true))
            .then(SetProperty::new(
                layer,
                crate::effects::COLOR_VALUE,
                sue_core::Color::srgb8(36, 30, 74),
            ))
            .then(SetProperty::new(
                layer,
                crate::effects::COLOR_SUB,
                sue_core::Color::srgb8(255, 216, 164),
            ));
        place.apply(&mut arena).unwrap();
    }
    plane(&mut arena, "Snowfields", 0.53, 1.13, Sheet::drifts);
    plane(&mut arena, "Traveler", 0.94, 1., Sheet::traveler);
    plane(&mut arena, "Firs", 1.68, 1.32, Sheet::near);
    let snow = plane(&mut arena, "Flurry", 1.22, 1.32, Sheet::snow);

    anim::setup::create_timeline(
        &arena,
        picture,
        24,
        36,
        &anim::setup::Settings::named("Snow Pass"),
    )
    .apply(&mut arena)
    .unwrap();
    let rate = anim::timeline(&arena, picture).unwrap().rate;
    for (frame, yaw, pitch, distance, pan, position) in [
        (0, -6., -0.9, 4.1, 0.055, [11., -12.]),
        (35, 7., 1., 3.8, -0.08, [-11., 12.]),
    ] {
        let t = Time::from_frames(frame, rate);
        let view = View3D {
            yaw,
            pitch,
            distance,
            pan: [pan, 0.],
            ..world::home()
        };
        motion::key_camera(&arena, camera, t, &view, Ease::Smooth)
            .apply(&mut arena)
            .unwrap();
        let drift = motion::Pose {
            position,
            ..motion::Pose::still(SIZE)
        };
        motion::key_transform(&arena, snow, t, &drift, Ease::Linear)
            .apply(&mut arena)
            .unwrap();
    }

    (arena, picture, camera)
}

#[test]
#[ignore = "writes a World Space scene and silent H.264 to SUE_WORLD_TRIAL"]
fn write_world_trial() {
    let Some(folder) = std::env::var_os("SUE_WORLD_TRIAL") else {
        return;
    };
    let dir = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let (arena, picture, camera) = snow_pass();

    // Export the reopened document, including all world links and keys.
    let path = dir.join("Snow Pass.sue");
    let mut file = SueFile::new();
    file.set_arena(&arena);
    std::fs::write(&path, file.to_bytes()).unwrap();
    let loaded = SueFile::from_bytes(&std::fs::read(path).unwrap())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert!(world::facing(&loaded, camera));
    assert_eq!(world::members(&loaded, picture, camera).len(), 9);
    let frames = movie(loaded, picture);
    let [start, middle, end] = [0, 18, 35].map(|index| frames.render(index).unwrap());
    // Check the camera independently from the moving snow and make sure
    // even the widest view stays inside the painted sky.
    let [left, right] = [0, 35].map(|i| {
        motion::camera_at(
            &frames.arena,
            camera,
            Time::from_frames(i, frames.sequence.rate),
        )
        .unwrap()
    });
    assert!(left.yaw < 0. && right.yaw > 0.);
    for tile in [&start, &middle, &end] {
        assert!(
            tile.bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255)
        );
    }
    assert!(start != middle && middle != end && start != end);
    let still = crate::studio::SuePaint::picture_at_frame(
        &frames.arena,
        picture,
        crate::composite::RenderOptions {
            paper: true,
            drafts: false,
        },
        18,
    )
    .unwrap();
    assert!(
        still == middle,
        "a single image must show the same keyed shot as the movie"
    );
    assert!(middle == movie(arena, picture).render(18).unwrap());
    let form = MovieForm {
        formats: sue_platform::movie::formats(),
        format: 0,
        size: SIZE,
        source: SIZE,
        keep_shape: true,
        source_rate: sue_core::Rate::FPS_24,
        rate: sue_core::Rate::FPS_24,
        quality: sue_io::MovieQuality::High,
        camera: true,
        sound: false,
        has_sound: false,
        range: Range::Frames(1, 36),
    };
    assert_eq!(form.chosen(), sue_io::MovieFormat::Mp4H264);
    let done = write_movie(&dir.join("Snow Pass.mp4"), &frames, &form, Steps::NOW).unwrap();
    assert_eq!(done.frames, 36);
    assert!(done.bytes > 0);
}
